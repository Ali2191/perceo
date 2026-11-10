//! Network stack. **Status: not implemented; this crate is empty.**
//!
//! Planned scope (see `docs/ARCHITECTURE.md`, "Network and cache"):
//!
//! * hyper 1.x client over rustls (aws-lc-rs), HTTP/1.1 and HTTP/2, br and zstd.
//! * Per-shard connection pools and TLS session cache; hickory-resolver DNS cache.
//! * The resource policy: which sub-resources are fetched at all.
//! * A shared RFC 9111 HTTP cache for public, uncredentialed responses, with
//!   single-flight de-duplication of concurrent identical requests.
//! * SSRF protection: private and loopback addresses are refused by default.
