//! Which character encoding is this byte stream in?
//!
//! The order follows the HTML standard's encoding sniffing algorithm, reduced
//! to the steps that apply to a document fetched once and parsed whole:
//!
//! 1. a byte order mark,
//! 2. the transport layer (`charset` in the `Content-Type` header),
//! 3. a `<meta>` declaration in the first 1024 bytes (the "prescan"),
//! 4. otherwise UTF-8 if the bytes are valid UTF-8, else windows-1252.
//!
//! Step 4 is simpler than a browser's: browsers run a statistical detector
//! over undeclared legacy pages, we only tell UTF-8 from "something else".

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252, X_USER_DEFINED};

/// How many leading bytes the prescan looks at, as in the standard.
const PRESCAN_BYTES: usize = 1024;

/// What decided the encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingSource {
    /// A byte order mark at the start of the stream.
    ByteOrderMark,
    /// The `charset` parameter of the `Content-Type` header.
    Transport,
    /// A `<meta charset>` or `<meta http-equiv="Content-Type">` near the start.
    Meta,
    /// The input was text already (no bytes were decoded).
    Text,
    /// Nothing declared it; the bytes are valid UTF-8.
    ValidUtf8,
    /// Nothing declared it and the bytes are not UTF-8: windows-1252.
    Fallback,
}

/// Decides the encoding of an HTML byte stream.
///
/// `transport_label` is the `charset` from the HTTP `Content-Type` header, if any.
pub fn sniff(bytes: &[u8], transport_label: Option<&str>) -> (&'static Encoding, EncodingSource) {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return (encoding, EncodingSource::ByteOrderMark);
    }
    if let Some(encoding) = transport_label.and_then(|label| Encoding::for_label(label.trim().as_bytes())) {
        return (encoding, EncodingSource::Transport);
    }
    if let Some(encoding) = prescan(&bytes[..bytes.len().min(PRESCAN_BYTES)]) {
        return (encoding, EncodingSource::Meta);
    }
    if std::str::from_utf8(bytes).is_ok() {
        (UTF_8, EncodingSource::ValidUtf8)
    } else {
        (WINDOWS_1252, EncodingSource::Fallback)
    }
}

/// Looks for an encoding declaration in `<meta>` tags, skipping comments and other tags.
fn prescan(head: &[u8]) -> Option<&'static Encoding> {
    let mut at = 0;
    while let Some(offset) = head[at..].iter().position(|&byte| byte == b'<') {
        at += offset;
        let rest = &head[at..];
        if rest.starts_with(b"<!--") {
            at += find(&rest[2..], b"-->")? + 2 + 3;
        } else if starts_with_ignore_case(rest, b"<meta")
            && rest.get(5).is_some_and(|byte| is_space(*byte) || *byte == b'/')
        {
            let (encoding, consumed) = meta_declaration(&rest[5..]);
            if encoding.is_some() {
                return encoding;
            }
            at += 5 + consumed;
        } else {
            at += 1;
        }
    }
    None
}

/// Reads the attributes of one `<meta` tag. Returns the declared encoding, if
/// the tag declares a usable one, and how many bytes were consumed.
fn meta_declaration(tag: &[u8]) -> (Option<&'static Encoding>, usize) {
    let mut at = 0;
    let mut charset: Option<&[u8]> = None;
    let mut content: Option<&[u8]> = None;
    let mut is_content_type = false;
    while let Some((name, value, consumed)) = attribute(&tag[at..]) {
        at += consumed;
        if name.eq_ignore_ascii_case(b"charset") {
            charset.get_or_insert(value);
        } else if name.eq_ignore_ascii_case(b"http-equiv") {
            is_content_type |= value.eq_ignore_ascii_case(b"content-type");
        } else if name.eq_ignore_ascii_case(b"content") {
            content.get_or_insert(value);
        }
    }
    let label = charset.or_else(|| content.filter(|_| is_content_type).and_then(charset_in_content));
    let encoding = label.and_then(Encoding::for_label).map(|encoding| {
        // The declaration itself was readable as ASCII, so it cannot be UTF-16.
        if encoding == UTF_16BE || encoding == UTF_16LE {
            UTF_8
        } else if encoding == X_USER_DEFINED {
            WINDOWS_1252
        } else {
            encoding
        }
    });
    (encoding, at)
}

/// The standard's "get an attribute": `(name, value, bytes consumed)`, or
/// `None` at the end of the tag.
fn attribute(input: &[u8]) -> Option<(&[u8], &[u8], usize)> {
    let mut at = input.iter().position(|&byte| !is_space(byte) && byte != b'/')?;
    if input[at] == b'>' {
        return None;
    }
    let name_start = at;
    while at < input.len() && !matches!(input[at], b'=' | b'>' | b'/') && !is_space(input[at]) {
        at += 1;
    }
    let name = &input[name_start..at];
    while at < input.len() && is_space(input[at]) {
        at += 1;
    }
    if input.get(at) != Some(&b'=') {
        return Some((name, b"", at));
    }
    at += 1;
    while at < input.len() && is_space(input[at]) {
        at += 1;
    }
    match input.get(at) {
        Some(&quote @ (b'"' | b'\'')) => {
            let value_start = at + 1;
            let length = input[value_start..].iter().position(|&byte| byte == quote)?;
            Some((
                name,
                &input[value_start..value_start + length],
                value_start + length + 1,
            ))
        }
        Some(_) => {
            let value_start = at;
            while at < input.len() && !is_space(input[at]) && input[at] != b'>' {
                at += 1;
            }
            Some((name, &input[value_start..at], at))
        }
        None => None,
    }
}

/// Extracts the label from `text/html; charset=...` (a `content` attribute value).
fn charset_in_content(content: &[u8]) -> Option<&[u8]> {
    let mut rest = content;
    loop {
        let found = rest
            .windows(7)
            .position(|window| window.eq_ignore_ascii_case(b"charset"))?;
        rest = &rest[found + 7..];
        let after_spaces = &rest[rest.iter().position(|&byte| !is_space(byte))?..];
        let Some(value) = after_spaces.strip_prefix(b"=") else {
            continue; // "charset" without "=": keep looking
        };
        let value = &value[value.iter().position(|&byte| !is_space(byte))?..];
        return match value.first()? {
            &quote @ (b'"' | b'\'') => {
                let length = value[1..].iter().position(|&byte| byte == quote)?;
                Some(&value[1..1 + length])
            }
            _ => {
                let length = value
                    .iter()
                    .position(|&byte| is_space(byte) || byte == b';')
                    .unwrap_or(value.len());
                Some(&value[..length])
            }
        };
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

fn starts_with_ignore_case(haystack: &[u8], prefix: &[u8]) -> bool {
    haystack.len() >= prefix.len() && haystack[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{EUC_KR, SHIFT_JIS, WINDOWS_1251};

    fn name(bytes: &[u8], transport: Option<&str>) -> (&'static str, EncodingSource) {
        let (encoding, source) = sniff(bytes, transport);
        (encoding.name(), source)
    }

    #[test]
    fn a_byte_order_mark_wins_over_everything() {
        let bytes = b"\xEF\xBB\xBF<meta charset=shift_jis>";
        assert_eq!(
            name(bytes, Some("windows-1251")),
            ("UTF-8", EncodingSource::ByteOrderMark)
        );
        assert_eq!(name(b"\xFF\xFE<\0", None), ("UTF-16LE", EncodingSource::ByteOrderMark));
    }

    #[test]
    fn the_transport_charset_wins_over_meta() {
        let bytes = b"<meta charset=shift_jis>";
        assert_eq!(
            name(bytes, Some(" Windows-1251 ")),
            (WINDOWS_1251.name(), EncodingSource::Transport)
        );
        // An unknown label is ignored and sniffing carries on.
        assert_eq!(
            name(bytes, Some("no-such-charset")),
            (SHIFT_JIS.name(), EncodingSource::Meta)
        );
    }

    #[test]
    fn meta_declarations_are_found_in_all_their_spellings() {
        for html in [
            &b"<!doctype html><html><head><meta charset=\"Shift_JIS\">"[..],
            b"<META CHARSET='shift_jis'>",
            b"<meta charset = shift_jis >",
            b"<meta name=x content=y><meta/charset=shift_jis>",
            b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=Shift_JIS\">",
            b"<meta content='text/html;charset = \"shift_jis\"' http-equiv=content-type>",
            b"<!-- <meta charset=euc-kr> --><meta charset=shift_jis>",
            b"<p title='<meta'><meta charset=shift_jis>",
        ] {
            assert_eq!(
                name(html, None),
                (SHIFT_JIS.name(), EncodingSource::Meta),
                "{}",
                String::from_utf8_lossy(html)
            );
        }
        assert_eq!(name(b"<meta charset=euc-kr>", None).0, EUC_KR.name());
    }

    #[test]
    fn declarations_that_do_not_count_are_ignored() {
        // `content` without http-equiv=content-type, an unknown label, <metadata>, an unclosed comment.
        for html in [
            &b"<meta name=description content='charset=shift_jis'>"[..],
            b"<meta charset=klingon>",
            b"<metadata charset=shift_jis>",
            b"<!-- <meta charset=shift_jis>",
            b"<meta charset",
        ] {
            assert_eq!(
                name(html, None),
                ("UTF-8", EncodingSource::ValidUtf8),
                "{}",
                String::from_utf8_lossy(html)
            );
        }
    }

    #[test]
    fn a_meta_that_claims_utf16_means_utf8() {
        assert_eq!(name(b"<meta charset=utf-16le>", None), ("UTF-8", EncodingSource::Meta));
        assert_eq!(name(b"<meta charset=x-user-defined>", None).0, "windows-1252");
    }

    #[test]
    fn the_prescan_stops_after_1024_bytes() {
        let mut html = vec![b' '; 1024];
        html.extend_from_slice(b"<meta charset=shift_jis>");
        assert_eq!(name(&html, None), ("UTF-8", EncodingSource::ValidUtf8));
    }

    #[test]
    fn undeclared_bytes_are_utf8_if_valid_and_windows_1252_otherwise() {
        assert_eq!(
            name("<p>caf\u{e9}</p>".as_bytes(), None),
            ("UTF-8", EncodingSource::ValidUtf8)
        );
        assert_eq!(
            name(b"<p>caf\xE9</p>", None),
            ("windows-1252", EncodingSource::Fallback)
        );
    }
}
