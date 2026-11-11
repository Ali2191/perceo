//! The tracker and ad-server blocklist.
//!
//! Source: Anudeep's Blacklist, `adservers.txt` (MIT licence; see `NOTICE` at
//! the repository root and `data/anudeep-adservers.LICENSE`). The build script
//! turns the list into a sorted table of host hashes; a lookup is a handful of
//! binary searches and allocates nothing.
//!
//! A host is blocked if it, or any parent domain of at least two labels, is on
//! the list: `stats.g.doubleclick.net` is caught by `doubleclick.net`. With
//! 64-bit hashes of about 42,500 hosts, the chance that an unlisted host
//! collides with a listed one is about 2 in 10^15 per lookup.

use crate::hash::host_hash;

static TABLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/trackers.bin"));

/// Number of hosts on the list.
pub fn len() -> usize {
    TABLE.len() / 8
}

fn entry(index: usize) -> u64 {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&TABLE[index * 8..index * 8 + 8]);
    u64::from_le_bytes(bytes)
}

fn contains(hash: u64) -> bool {
    let (mut low, mut high) = (0, len());
    while low < high {
        let middle = low + (high - low) / 2;
        match entry(middle).cmp(&hash) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    false
}

/// True if `host` or one of its parent domains is a known tracker or ad server.
pub fn is_tracker(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    let mut suffix = host;
    loop {
        if !suffix.contains('.') {
            return false; // a bare top-level label is never listed
        }
        if contains(host_hash(suffix)) {
            return true;
        }
        match suffix.split_once('.') {
            Some((_, parent)) => suffix = parent,
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_has_the_whole_list() {
        assert_eq!(TABLE.len() % 8, 0);
        assert!(len() > 40_000, "{} hosts", len());
        assert!((1..len()).all(|index| entry(index - 1) < entry(index)));
    }

    #[test]
    fn listed_hosts_and_their_subdomains_are_trackers() {
        for host in [
            "google-analytics.com",
            "www.google-analytics.com",
            "WWW.Google-Analytics.COM",
            "doubleclick.net",
            "stats.g.doubleclick.net",
            "www.googletagmanager.com.",
            "static.hotjar.com",
            "pagead2.googlesyndication.com",
        ] {
            assert!(is_tracker(host), "{host}");
        }
    }

    #[test]
    fn ordinary_hosts_are_not() {
        for host in [
            "example.com",
            "en.wikipedia.org",
            "fonts.googleapis.com",
            "cdnjs.cloudflare.com",
            "github.githubassets.com",
            "notdoubleclick.net",
            "com",
            "net",
            "",
            "localhost",
            "127.0.0.1",
        ] {
            assert!(!is_tracker(host), "{host}");
        }
    }
}
