//! Content decoding: `gzip`, `deflate`, `br` and `zstd`, with a hard cap on
//! the decoded size so that a small response cannot expand into gigabytes.
//!
//! All four decoders are pure Rust (`flate2` on `miniz_oxide`,
//! `brotli-decompressor`, `ruzstd`): slower than the C libraries, and with no
//! memory-unsafe code on a path that parses bytes chosen by a stranger.

use std::io::Read;

/// Why a body could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The `Content-Encoding` names a coding this client does not implement.
    #[error("unsupported content encoding {0:?}")]
    Unsupported(String),
    /// The decoded body would be larger than the limit.
    #[error("the decoded body is larger than {0} bytes")]
    TooLarge(usize),
    /// The bytes are not valid for the coding the server named.
    #[error("the body is not valid {coding}: {message}")]
    Corrupt {
        /// The coding that failed.
        coding: &'static str,
        /// The decoder's message.
        message: String,
    },
}

/// Decodes `body` according to a `Content-Encoding` header value (a
/// comma-separated list, applied by the server left to right and undone here
/// right to left). At most `limit` bytes are produced.
///
/// # Errors
///
/// Fails if a coding is unknown, the data is corrupt, or the result exceeds `limit`.
pub fn decode(content_encoding: &str, body: Vec<u8>, limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut data = body;
    for coding in content_encoding.rsplit(',') {
        let coding = coding.trim().to_ascii_lowercase();
        data = match coding.as_str() {
            "" | "identity" => data,
            "gzip" | "x-gzip" => read_all("gzip", flate2::read::MultiGzDecoder::new(&data[..]), limit)?,
            "deflate" => inflate(&data, limit)?,
            "br" => read_all("brotli", brotli_decompressor::Decompressor::new(&data[..], 4096), limit)?,
            "zstd" => {
                let decoder =
                    ruzstd::decoding::StreamingDecoder::new(&data[..]).map_err(|err| DecodeError::Corrupt {
                        coding: "zstd",
                        message: err.to_string(),
                    })?;
                read_all("zstd", decoder, limit)?
            }
            _ => return Err(DecodeError::Unsupported(coding)),
        };
    }
    if data.len() > limit {
        return Err(DecodeError::TooLarge(limit));
    }
    Ok(data)
}

/// `deflate` means zlib-wrapped data, but some servers send a raw deflate
/// stream. Try what the standard says first, then what those servers do.
fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    match read_all("deflate", flate2::read::ZlibDecoder::new(data), limit) {
        Err(DecodeError::Corrupt { .. }) => read_all("deflate", flate2::read::DeflateDecoder::new(data), limit),
        outcome => outcome,
    }
}

fn read_all(coding: &'static str, reader: impl Read, limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    // One byte past the limit tells "exactly at the limit" from "over it".
    let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    reader
        .take(cap)
        .read_to_end(&mut out)
        .map_err(|err| DecodeError::Corrupt {
            coding,
            message: err.to_string(),
        })?;
    if out.len() > limit {
        return Err(DecodeError::TooLarge(limit));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const TEXT: &[u8] = b"<p>The quick brown fox jumps over the lazy dog. The quick brown fox again.</p>";

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn raw_deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn brotli(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        brotli::CompressorWriter::new(&mut out, 4096, 5, 20)
            .write_all(data)
            .unwrap();
        out
    }

    fn zstd(data: &[u8]) -> Vec<u8> {
        ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
    }

    #[test]
    fn every_supported_coding_round_trips() {
        let cases: [(&str, Vec<u8>); 8] = [
            ("gzip", gzip(TEXT)),
            ("x-gzip", gzip(TEXT)),
            ("deflate", zlib(TEXT)),
            ("deflate", raw_deflate(TEXT)),
            ("br", brotli(TEXT)),
            ("zstd", zstd(TEXT)),
            ("identity", TEXT.to_vec()),
            ("", TEXT.to_vec()),
        ];
        for (coding, encoded) in cases {
            assert_eq!(decode(coding, encoded, 1 << 20).as_deref(), Ok(TEXT), "{coding}");
        }
    }

    #[test]
    fn stacked_codings_are_undone_in_reverse_order() {
        let stacked = brotli(&gzip(TEXT));
        assert_eq!(decode("gzip, br", stacked, 1 << 20).as_deref(), Ok(TEXT));
        assert_eq!(decode(" GZIP ", gzip(TEXT), 1 << 20).as_deref(), Ok(TEXT));
    }

    #[test]
    fn a_compression_bomb_is_stopped_at_the_limit() {
        let zeros = vec![0_u8; 8 << 20];
        for (coding, bomb) in [
            ("gzip", gzip(&zeros)),
            ("br", brotli(&zeros)),
            ("zstd", zstd(&zeros)),
            ("deflate", zlib(&zeros)),
        ] {
            assert!(bomb.len() < 64 << 10, "{coding}: {} bytes", bomb.len());
            assert_eq!(
                decode(coding, bomb, 1 << 20),
                Err(DecodeError::TooLarge(1 << 20)),
                "{coding}"
            );
        }
        // Exactly at the limit is fine; one byte over is not.
        assert_eq!(decode("gzip", gzip(TEXT), TEXT.len()).as_deref(), Ok(TEXT));
        assert_eq!(
            decode("gzip", gzip(TEXT), TEXT.len() - 1),
            Err(DecodeError::TooLarge(TEXT.len() - 1))
        );
        assert_eq!(decode("identity", TEXT.to_vec(), 4), Err(DecodeError::TooLarge(4)));
    }

    #[test]
    fn corrupt_data_and_unknown_codings_are_errors() {
        for coding in ["gzip", "br", "zstd", "deflate"] {
            let outcome = decode(coding, b"this is not compressed data at all".to_vec(), 1 << 20);
            assert!(
                matches!(outcome, Err(DecodeError::Corrupt { .. })),
                "{coding}: {outcome:?}"
            );
        }
        let mut truncated = gzip(TEXT);
        truncated.truncate(truncated.len() / 2);
        assert!(matches!(
            decode("gzip", truncated, 1 << 20),
            Err(DecodeError::Corrupt { .. })
        ));
        assert_eq!(
            decode("compress", TEXT.to_vec(), 1 << 20),
            Err(DecodeError::Unsupported(String::from("compress")))
        );
    }
}
