//! What can go wrong with a request.

use crate::decode::DecodeError;
use crate::policy::BlockReason;

/// Why a request produced no response. Messages never contain credentials.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    /// The URL cannot be requested (no host, or not a URL hyper accepts).
    #[error("cannot request {url}: {message}")]
    InvalidUrl {
        /// The URL as given.
        url: String,
        /// What is wrong with it.
        message: String,
    },
    /// The resource policy refused the request; nothing was sent.
    #[error("blocked by the resource policy: {0}")]
    Blocked(BlockReason),
    /// The host name did not resolve.
    #[error("cannot resolve {host}: {message}")]
    Dns {
        /// The host that was looked up.
        host: String,
        /// The resolver's message.
        message: String,
    },
    /// The host resolves only to private, loopback or link-local addresses,
    /// and the client was not told to allow those.
    #[error("{host} is on a private network; refused (allow it explicitly for local targets)")]
    PrivateAddress {
        /// The host that was refused.
        host: String,
    },
    /// No TCP connection could be opened.
    #[error("cannot connect to {host}: {message}")]
    Connect {
        /// The host that was dialled.
        host: String,
        /// The operating system's message.
        message: String,
    },
    /// The TLS handshake failed (bad certificate, protocol mismatch).
    #[error("TLS handshake with {host} failed: {message}")]
    Tls {
        /// The host that was being verified.
        host: String,
        /// rustls's message.
        message: String,
    },
    /// The configured proxy refused or mangled the request.
    #[error("proxy error: {0}")]
    Proxy(String),
    /// A phase took longer than its limit.
    #[error("{phase} timed out after {seconds} s")]
    Timeout {
        /// Which phase: `"connect"` or `"request"`.
        phase: &'static str,
        /// The limit that was exceeded.
        seconds: u64,
    },
    /// More redirects than the client follows.
    #[error("more than {0} redirects")]
    TooManyRedirects(u8),
    /// A redirect without a usable `Location`.
    #[error("bad redirect: {0}")]
    BadRedirect(String),
    /// The exchange failed at the HTTP level (connection reset, protocol error).
    #[error("HTTP error: {0}")]
    Http(String),
    /// The body is larger than the client accepts on the wire.
    #[error("the response body is larger than {0} bytes")]
    BodyTooLarge(usize),
    /// The body could not be decoded.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// The client could not be set up (TLS roots, resolver configuration, proxy URL).
    #[error("cannot set up the network client: {0}")]
    Setup(String),
}
