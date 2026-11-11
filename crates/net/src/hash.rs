// Shared by the build script (which hashes the vendored blocklist) and the
// crate (which hashes the host of a request): both must agree bit for bit.

/// FNV-1a (64-bit) of a host name, ASCII letters folded to lower case.
pub(crate) fn host_hash(host: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in host.bytes() {
        hash ^= u64::from(byte.to_ascii_lowercase());
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
