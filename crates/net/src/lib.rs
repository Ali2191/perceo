//! The engine's HTTP client stack.
//!
//! Bytes are the second-largest cost of an agent task (after tokens), so this
//! crate's first job is to not transfer them:
//!
//! * a **resource policy** ([`ResourcePolicy`]) that refuses images, fonts and
//!   media, and a **tracker blocklist** ([`trackers`]), both applied before DNS;
//! * `br`, `zstd` and `gzip` on every request, HTTP/2 where the server speaks
//!   it, and pooled connections that are reused;
//! * **byte counters** at the socket ([`Client::transferred`]), so that what a
//!   page cost is a measured number.
//!
//! Its second job is to be safe to point at hostile sites: private addresses
//! are refused after DNS resolution (on the address actually dialled),
//! certificates are always verified, every phase has a timeout, redirects are
//! bounded, and bodies are capped both on the wire and after decoding.
//!
//! Stack: hyper 1.x (HTTP/1.1 and HTTP/2) with hyper-util's connection pool,
//! rustls with the aws-lc-rs provider and Mozilla's root certificates,
//! hickory-resolver (system configuration, in-memory cache), pure-Rust
//! decoders.
//!
//! Not built yet, though the design has them: the shared RFC 9111 HTTP cache,
//! single-flight de-duplication of concurrent identical requests, HTTP/3,
//! request methods other than `GET`, and a public suffix list for cookies.

mod client;
mod connect;
pub mod cookies;
pub mod decode;
mod error;
mod hash;
pub mod policy;
pub mod trackers;

pub use client::{
    Client, ClientConfig, PageRequest, RequestOutcome, RequestRecord, Response, Transferred, UserAgent,
    MAX_PAGE_REQUEST_BODY,
};
pub use connect::Proxy;
pub use error::NetError;
pub use policy::{BlockReason, Decision, ResourceKind, ResourcePolicy};
pub use rustls::pki_types::CertificateDer;
pub use url::Url;
