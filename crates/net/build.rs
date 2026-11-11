//! Compiles the vendored tracker blocklist into a sorted table of 64-bit host
//! hashes (`$OUT_DIR/trackers.bin`, 8 little-endian bytes per host), so the
//! binary carries about 340 KB of read-only data instead of 1.3 MB of text and
//! needs no work at start-up.

use std::path::PathBuf;

include!("src/hash.rs");

const LIST: &str = "data/anudeep-adservers.txt";

fn main() {
    println!("cargo:rerun-if-changed={LIST}");
    println!("cargo:rerun-if-changed=src/hash.rs");
    let text = std::fs::read_to_string(LIST).unwrap_or_else(|err| panic!("cannot read {LIST}: {err}"));
    let mut hashes = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Hosts-file format: an address, then one host name.
        let mut fields = line.split_ascii_whitespace();
        let host = match (fields.next(), fields.next(), fields.next()) {
            (Some("0.0.0.0" | "127.0.0.1"), Some(host), None) => host,
            _ => panic!("{LIST}:{}: not a hosts-file line: {line:?}", number + 1),
        };
        let valid = host.contains('.')
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'));
        assert!(valid, "{LIST}:{}: not a host name: {host:?}", number + 1);
        hashes.push(host_hash(host));
    }
    hashes.sort_unstable();
    hashes.dedup();
    assert!(hashes.len() > 10_000, "{LIST} looks truncated: {} hosts", hashes.len());
    let bytes: Vec<u8> = hashes.iter().flat_map(|hash| hash.to_le_bytes()).collect();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("trackers.bin");
    std::fs::write(&out, bytes).unwrap_or_else(|err| panic!("cannot write {}: {err}", out.display()));
}
