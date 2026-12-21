//! Opening connections: DNS, the private-network guard, TCP, an optional HTTP
//! proxy, TLS with ALPN, and byte counting at the socket.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hickory_resolver::TokioResolver;
use http::Uri;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::error::NetError;

/// At most this many resolved addresses are tried for one connection.
const MAX_ADDRESSES_TRIED: usize = 4;
/// A proxy's reply to `CONNECT` must fit in this many bytes.
const MAX_PROXY_REPLY_BYTES: usize = 8192;

/// Bytes and connections of one client, counted where a proxy provider counts
/// them: at the TCP socket, in both directions, TLS and HTTP framing included.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    pub(crate) sent: AtomicU64,
    pub(crate) received: AtomicU64,
    pub(crate) connections: AtomicU64,
    pub(crate) dns_lookups: AtomicU64,
}

/// An HTTP proxy (`http://[user:password@]host:port`). HTTPS requests are
/// tunnelled with `CONNECT`; plain HTTP requests are sent to it in absolute form.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    pub(crate) host: String,
    pub(crate) port: u16,
    /// The ready-made `Proxy-Authorization` value, if the URL had credentials.
    pub(crate) authorization: Option<String>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let credentials = if self.authorization.is_some() {
            "<credentials>@"
        } else {
            ""
        };
        write!(formatter, "Proxy(http://{credentials}{}:{})", self.host, self.port)
    }
}

impl Proxy {
    /// Parses a proxy URL. Only `http://` proxies are supported.
    ///
    /// # Errors
    ///
    /// Fails if the URL is not `http://host[:port]`. The message never echoes the URL,
    /// which may contain a password.
    pub fn parse(proxy_url: &str) -> Result<Self, NetError> {
        let invalid = |message: &str| NetError::Setup(format!("invalid proxy URL: {message}"));
        let url = url::Url::parse(proxy_url).map_err(|_| invalid("not a URL"))?;
        if url.scheme() != "http" {
            return Err(invalid("only http:// proxies are supported"));
        }
        let host = url.host_str().ok_or_else(|| invalid("no host"))?;
        let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        let authorization = (!url.username().is_empty()).then(|| {
            let user = percent_decode(url.username());
            let password = percent_decode(url.password().unwrap_or(""));
            format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
        });
        Ok(Self {
            host,
            port: url.port().unwrap_or(80),
            authorization,
        })
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let group = u32::from(chunk[0]) << 16
            | u32::from(chunk.get(1).copied().unwrap_or(0)) << 8
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for position in 0..4 {
            if position <= chunk.len() {
                out.push(ALPHABET[(group >> (18 - 6 * position) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// True for addresses that only make sense inside a private network or on the
/// machine itself. A page must not be able to make the engine talk to them.
pub(crate) fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_private_v4(mapped);
            }
            let segments = v6.segments();
            // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
            if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return is_private_v4(Ipv4Addr::from((u32::from(segments[6]) << 16) | u32::from(segments[7])));
            }
            v6 == Ipv6Addr::LOCALHOST
                || v6.is_unspecified()
                || v6.is_multicast()
                || segments[0] & 0xfe00 == 0xfc00 // unique local fc00::/7
                || segments[0] & 0xffc0 == 0xfe80 // link-local fe80::/10
                || segments[0] & 0xffc0 == 0xfec0 // site-local (deprecated) fec0::/10
                || (segments[0] == 0x2001 && segments[1] == 0x0db8) // documentation
        }
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_documentation()
        || a == 0 // "this network"
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT 100.64/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments 192.0.0/24
        || (a == 198 && (b == 18 || b == 19)) // benchmarking 198.18/15
        || a >= 240 // reserved
}

/// Everything a connection attempt needs. Shared by all clones of the connector.
pub(crate) struct ConnectorState {
    /// `None` if the system resolver configuration could not be read; the
    /// reason is kept and reported on the first lookup that needs it.
    pub(crate) resolver: Result<TokioResolver, String>,
    pub(crate) tls: TlsConnector,
    pub(crate) counters: Arc<Counters>,
    pub(crate) connect_timeout: Duration,
    pub(crate) allow_private_network: bool,
    pub(crate) proxy: Option<Proxy>,
}

/// The connector hyper's pool calls when it needs a new connection.
#[derive(Clone)]
pub(crate) struct Connector {
    pub(crate) state: Arc<ConnectorState>,
}

impl tower_service::Service<Uri> for Connector {
    type Response = Conn;
    type Error = NetError;
    type Future = Pin<Box<dyn Future<Output = Result<Conn, NetError>> + Send>>;

    fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), NetError>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, destination: Uri) -> Self::Future {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let limit = state.connect_timeout;
            match tokio::time::timeout(limit, state.connect(destination)).await {
                Ok(outcome) => outcome,
                Err(_) => Err(NetError::Timeout {
                    phase: "connect",
                    seconds: limit.as_secs(),
                }),
            }
        })
    }
}

impl ConnectorState {
    async fn connect(&self, destination: Uri) -> Result<Conn, NetError> {
        let is_https = destination.scheme_str() == Some("https");
        let host = destination.host().unwrap_or_default();
        let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        let port = destination.port_u16().unwrap_or(if is_https { 443 } else { 80 });

        let (stream, proxied) = match &self.proxy {
            Some(proxy) => {
                // The proxy is configuration, not page input: it may be local.
                let mut stream = self.dial(&proxy.host, proxy.port, false).await?;
                if !self.allow_private_network && host.parse::<IpAddr>().is_ok_and(is_private) {
                    // The proxy resolves names, so only literal addresses can be checked here.
                    return Err(NetError::PrivateAddress { host });
                }
                if is_https {
                    open_tunnel(&mut stream, &host, port, proxy.authorization.as_deref()).await?;
                }
                (stream, !is_https)
            }
            None => (self.dial(&host, port, !self.allow_private_network).await?, false),
        };

        if !is_https {
            return Ok(Conn {
                io: TokioIo::new(Stream::Plain(stream)),
                is_h2: false,
                proxied,
            });
        }
        let name = ServerName::try_from(host.clone()).map_err(|err| NetError::Tls {
            host: host.clone(),
            message: err.to_string(),
        })?;
        let tls = self.tls.connect(name, stream).await.map_err(|err| NetError::Tls {
            host: host.clone(),
            message: err.to_string(),
        })?;
        let is_h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
        Ok(Conn {
            io: TokioIo::new(Stream::Tls(Box::new(tls))),
            is_h2,
            proxied: false,
        })
    }

    /// Resolves `host` and opens a TCP connection to the first address that accepts.
    async fn dial(&self, host: &str, port: u16, refuse_private: bool) -> Result<CountingStream, NetError> {
        let addresses = self.resolve(host).await?;
        let allowed: Vec<IpAddr> = addresses
            .into_iter()
            .filter(|address| !(refuse_private && is_private(*address)))
            .collect();
        let allowed = dial_order(&allowed);
        if allowed.is_empty() {
            // Checked on the addresses actually dialled, so a name that
            // resolves to a private address does not pass either.
            return Err(NetError::PrivateAddress { host: host.to_owned() });
        }
        let targets: Vec<SocketAddr> = allowed
            .into_iter()
            .map(|address| SocketAddr::new(address, port))
            .collect();
        match connect_first(&targets, PACING, TcpStream::connect).await {
            Ok(stream) => {
                // Small writes (TLS records, HTTP/2 frames) should not wait for Nagle.
                let _ = stream.set_nodelay(true);
                self.counters.connections.fetch_add(1, Ordering::Relaxed);
                Ok(CountingStream {
                    inner: stream,
                    counters: Arc::clone(&self.counters),
                })
            }
            Err(message) => Err(NetError::Connect {
                host: host.to_owned(),
                message,
            }),
        }
    }

    async fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, NetError> {
        if let Ok(address) = host.parse::<IpAddr>() {
            return Ok(vec![address]);
        }
        let dns_error = |message: String| NetError::Dns {
            host: host.to_owned(),
            message,
        };
        let resolver = self.resolver.as_ref().map_err(|reason| dns_error(reason.clone()))?;
        self.counters.dns_lookups.fetch_add(1, Ordering::Relaxed);
        let found = resolver
            .lookup_ip(host)
            .await
            .map_err(|err| dns_error(err.to_string()))?;
        let addresses: Vec<IpAddr> = found.iter().collect();
        if addresses.is_empty() {
            return Err(dns_error(String::from("no addresses")));
        }
        Ok(addresses)
    }
}

/// The addresses to try, in order: the two families alternate, starting with
/// the family the resolver put first, up to [`MAX_ADDRESSES_TRIED`]. A host
/// that publishes several IPv6 addresses is then still reached over IPv4 from
/// a network with no IPv6 route (and the other way round), where trying "the
/// first few" would have tried one family only.
fn dial_order(addresses: &[IpAddr]) -> Vec<IpAddr> {
    let first_is_v6 = addresses.first().is_some_and(IpAddr::is_ipv6);
    let mut preferred = addresses.iter().filter(|address| address.is_ipv6() == first_is_v6);
    let mut other = addresses.iter().filter(|address| address.is_ipv6() != first_is_v6);
    let mut order = Vec::with_capacity(MAX_ADDRESSES_TRIED);
    while order.len() < MAX_ADDRESSES_TRIED {
        match (preferred.next(), other.next()) {
            (None, None) => break,
            (first, second) => order.extend(first.into_iter().chain(second).copied()),
        }
    }
    order.truncate(MAX_ADDRESSES_TRIED);
    order
}

/// When to start further connection attempts while earlier ones have not answered.
#[derive(Debug, Clone, Copy)]
struct Pacing {
    /// Wait before trying the next address of the list, if the last attempt neither
    /// connected nor failed (RFC 8305's "connection attempt delay").
    next_address: Duration,
    /// Once every address has been tried and some attempt is still unanswered, wait
    /// this long before a fresh attempt on a new socket (about one SYN retransmission).
    repeat: Duration,
    /// Attempts in all, first ones and repeats.
    max_attempts: usize,
}

const PACING: Pacing = Pacing {
    next_address: Duration::from_millis(250),
    repeat: Duration::from_secs(1),
    max_attempts: 6,
};

/// Connects to the first of `targets` that answers, without letting one silent
/// attempt hold up the rest (a small Happy Eyeballs, RFC 8305).
///
/// The targets are tried in order; the next one starts when the last attempt fails, or
/// after `pacing.next_address` if it has not answered. Earlier attempts keep running, and
/// the first connection wins. If every target has been tried and an attempt is still
/// unanswered, a fresh attempt (a new socket, so a new source port) starts every
/// `pacing.repeat`, cycling through the targets: some networks drop a whole flow, and
/// a new flow then gets through where the kernel's own retransmissions of the old one
/// never would. An attempt that fails is an answer and is not repeated. Returns the last
/// error if nothing connects; the caller bounds the total time.
async fn connect_first<T, F, Fut>(targets: &[SocketAddr], pacing: Pacing, attempt: F) -> Result<T, String>
where
    F: Fn(SocketAddr) -> Fut,
    Fut: Future<Output = std::io::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    if targets.is_empty() {
        return Err(String::from("no address to connect to"));
    }
    let mut running = tokio::task::JoinSet::new();
    let mut started = 0;
    let mut failed: Vec<SocketAddr> = Vec::new();
    let mut last_error = String::new();
    let mut start_now = true;
    loop {
        let first_pass = started < targets.len();
        let next = if started >= pacing.max_attempts {
            None
        } else if first_pass {
            Some(targets[started])
        } else if running.is_empty() {
            // Every attempt has answered, with an error: repeating would only repeat it.
            None
        } else {
            (0..targets.len())
                .map(|offset| targets[(started + offset) % targets.len()])
                .find(|target| !failed.contains(target))
        };
        if let Some(target) = next.filter(|_| start_now || running.is_empty()) {
            let connecting = attempt(target);
            running.spawn(async move { (target, connecting.await) });
            started += 1;
            start_now = false;
            continue;
        }
        if running.is_empty() {
            return Err(last_error);
        }
        let wait = if first_pass { pacing.next_address } else { pacing.repeat };
        tokio::select! {
            Some(joined) = running.join_next() => match joined {
                Ok((_, Ok(connection))) => return Ok(connection),
                Ok((target, Err(err))) => {
                    last_error = format!("{target}: {err}");
                    failed.push(target);
                    start_now = true;
                }
                Err(err) => {
                    last_error = format!("a connection attempt failed: {err}");
                    start_now = true;
                }
            },
            () = tokio::time::sleep(wait), if next.is_some() => start_now = true,
        }
    }
}

/// Asks the proxy for a tunnel to `host:port` and consumes its reply.
async fn open_tunnel(
    stream: &mut CountingStream,
    host: &str,
    port: u16,
    authorization: Option<&str>,
) -> Result<(), NetError> {
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(value) = authorization {
        request.push_str(&format!("Proxy-Authorization: {value}\r\n"));
    }
    request.push_str("\r\n");
    let io_error = |err: std::io::Error| NetError::Proxy(format!("the connection to the proxy failed: {err}"));
    stream.write_all(request.as_bytes()).await.map_err(io_error)?;

    // Read byte by byte up to the blank line: nothing after it may be consumed,
    // because the next bytes belong to the TLS handshake.
    let mut reply = Vec::with_capacity(128);
    while !reply.ends_with(b"\r\n\r\n") {
        if reply.len() >= MAX_PROXY_REPLY_BYTES {
            return Err(NetError::Proxy(String::from(
                "the proxy's reply to CONNECT is too long",
            )));
        }
        reply.push(stream.read_u8().await.map_err(io_error)?);
    }
    let status_line = reply.split(|byte| *byte == b'\r').next().unwrap_or_default();
    let status_line = String::from_utf8_lossy(status_line);
    let status = status_line.split(' ').nth(1).unwrap_or_default();
    if status != "200" {
        return Err(NetError::Proxy(format!("the proxy refused the tunnel: {status_line}")));
    }
    Ok(())
}

/// A TCP stream that adds every byte read and written to the client's counters.
pub(crate) struct CountingStream {
    inner: TcpStream,
    counters: Arc<Counters>,
}

impl AsyncRead for CountingStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let outcome = Pin::new(&mut self.inner).poll_read(context, buffer);
        let read = buffer.filled().len() - before;
        self.counters.received.fetch_add(read as u64, Ordering::Relaxed);
        outcome
    }
}

impl AsyncWrite for CountingStream {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        let outcome = Pin::new(&mut self.inner).poll_write(context, data);
        if let Poll::Ready(Ok(written)) = &outcome {
            self.counters.sent.fetch_add(*written as u64, Ordering::Relaxed);
        }
        outcome
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        let outcome = Pin::new(&mut self.inner).poll_write_vectored(context, buffers);
        if let Poll::Ready(Ok(written)) = &outcome {
            self.counters.sent.fetch_add(*written as u64, Ordering::Relaxed);
        }
        outcome
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// A connection's byte stream: plain TCP, or TLS over it.
pub(crate) enum Stream {
    Plain(CountingStream),
    Tls(Box<TlsStream<CountingStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(context, buffer),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(context, data),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(context, data),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(context),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(context),
        }
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write_vectored(context, buffers),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write_vectored(context, buffers),
        }
    }

    fn is_write_vectored(&self) -> bool {
        match self {
            Self::Plain(stream) => stream.is_write_vectored(),
            Self::Tls(stream) => stream.is_write_vectored(),
        }
    }
}

/// What the connector hands to hyper: the stream plus what was negotiated.
pub(crate) struct Conn {
    io: TokioIo<Stream>,
    is_h2: bool,
    proxied: bool,
}

impl Connection for Conn {
    fn connected(&self) -> Connected {
        let connected = Connected::new().proxy(self.proxied);
        if self.is_h2 {
            connected.negotiated_h2()
        } else {
            connected
        }
    }
}

impl hyper::rt::Read for Conn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_read(context, buffer)
    }
}

impl hyper::rt::Write for Conn {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(context, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(context)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.io).poll_write_vectored(context, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_and_special_addresses_are_recognised() {
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "0.1.2.3",
            "255.255.255.255",
            "224.0.0.1",
            "198.18.0.1",
            "192.0.0.8",
            "192.0.2.1",
            "240.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12:3456::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2001:db8::1",
        ] {
            assert!(is_private(address.parse().unwrap()), "{address}");
        }
        for address in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
            "198.20.0.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
        ] {
            assert!(!is_private(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn both_address_families_get_a_turn() {
        let parse = |list: &[&str]| -> Vec<IpAddr> { list.iter().map(|address| address.parse().unwrap()).collect() };
        let order =
            |list: &[&str]| -> Vec<String> { dial_order(&parse(list)).iter().map(ToString::to_string).collect() };
        // Six IPv6 addresses ahead of two IPv4 ones: IPv4 is still tried second and fourth.
        assert_eq!(
            order(&["2001::1", "2001::2", "2001::3", "2001::4", "2001::5", "2001::6", "1.1.1.1", "1.0.0.1"]),
            ["2001::1", "1.1.1.1", "2001::2", "1.0.0.1"]
        );
        assert_eq!(
            order(&["1.1.1.1", "2001::1", "1.0.0.1"]),
            ["1.1.1.1", "2001::1", "1.0.0.1"]
        );
        assert_eq!(order(&["1.1.1.1", "1.1.1.2", "1.1.1.3", "1.1.1.4", "1.1.1.5"]).len(), 4);
        assert_eq!(order(&["2001::1"]), ["2001::1"]);
        assert!(order(&[]).is_empty());
    }

    const FAST: Pacing = Pacing {
        next_address: Duration::from_millis(100),
        repeat: Duration::from_millis(100),
        max_attempts: 6,
    };

    #[tokio::test]
    async fn a_silent_address_does_not_hold_up_the_next_one() {
        // The first address never answers (a dropped flow: a loopback listener cannot
        // imitate one, since a full queue answers with a reset); the second is a real listener.
        let working = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let working_address = working.local_addr().unwrap();
        let silent_address: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let attempt = move |target: SocketAddr| async move {
            if target == silent_address {
                std::future::pending::<()>().await;
            }
            TcpStream::connect(target).await
        };

        let outcome = tokio::time::timeout(
            Duration::from_secs(3),
            connect_first(&[silent_address, working_address], FAST, attempt),
        )
        .await
        .expect("waited on the silent address instead of trying the next one");
        assert_eq!(outcome.unwrap().peer_addr().unwrap(), working_address);
    }

    #[tokio::test]
    async fn a_lone_silent_attempt_is_repeated_on_a_fresh_socket() {
        // The first attempt is a flow the network dropped; the second gets through.
        let calls = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&calls);
        let attempt = move |_target: SocketAddr| {
            let call = counted.fetch_add(1, Ordering::SeqCst);
            async move {
                if call == 0 {
                    std::future::pending::<()>().await;
                }
                Ok::<u64, std::io::Error>(call)
            }
        };
        let target: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let outcome = tokio::time::timeout(Duration::from_secs(3), connect_first(&[target], FAST, attempt)).await;
        assert_eq!(outcome.expect("never tried again").unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failures_move_on_at_once_and_are_not_repeated() {
        let calls = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&calls);
        let attempt = move |target: SocketAddr| {
            counted.fetch_add(1, Ordering::SeqCst);
            async move {
                Err::<(), _>(std::io::Error::new(
                    std::io::ErrorKind::HostUnreachable,
                    format!("no route to {}", target.ip()),
                ))
            }
        };
        let targets: Vec<SocketAddr> = vec!["[2001:db8::1]:443".parse().unwrap(), "192.0.2.1:443".parse().unwrap()];
        let slow = Pacing {
            next_address: Duration::from_secs(30),
            repeat: Duration::from_secs(30),
            max_attempts: 6,
        };
        let outcome = tokio::time::timeout(Duration::from_secs(2), connect_first(&targets, slow, attempt))
            .await
            .expect("a failure must start the next address at once, not after the delay");
        let message = outcome.unwrap_err();
        assert!(message.starts_with("192.0.2.1:443: "), "{message}");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "an address that answered with an error is not tried again"
        );
    }

    #[tokio::test]
    async fn attempts_are_bounded() {
        let calls = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&calls);
        let attempt = move |_target: SocketAddr| {
            counted.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<std::io::Result<()>>()
        };
        let target: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let pacing = Pacing {
            next_address: Duration::from_millis(10),
            repeat: Duration::from_millis(10),
            max_attempts: 3,
        };
        let outcome = tokio::time::timeout(Duration::from_millis(500), connect_first(&[target], pacing, attempt)).await;
        assert!(
            outcome.is_err(),
            "nothing answers, so only the caller's time limit ends it"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn proxy_urls_are_parsed_and_credentials_never_printed() {
        let plain = Proxy::parse("http://127.0.0.1:8080").unwrap();
        assert_eq!(
            (plain.host.as_str(), plain.port, &plain.authorization),
            ("127.0.0.1", 8080, &None)
        );
        assert_eq!(Proxy::parse("http://proxy.example").unwrap().port, 80);
        assert_eq!(Proxy::parse("http://[::1]:3128").unwrap().host, "::1");

        let with_login = Proxy::parse("http://user%40corp:p%3Ass%20word@proxy.example:3128").unwrap();
        // base64("user@corp:p:ss word")
        assert_eq!(
            with_login.authorization.as_deref(),
            Some("Basic dXNlckBjb3JwOnA6c3Mgd29yZA==")
        );
        let printed = format!("{with_login:?}");
        assert_eq!(printed, "Proxy(http://<credentials>@proxy.example:3128)");

        for bad in [
            "https://proxy.example",
            "socks5://proxy.example:1080",
            "proxy.example:8080",
            "http://",
        ] {
            let message = Proxy::parse(bad).unwrap_err().to_string();
            assert!(message.contains("invalid proxy URL"), "{bad}: {message}");
        }
        let secret = Proxy::parse("ftp://user:hunter2@proxy.example")
            .unwrap_err()
            .to_string();
        assert!(!secret.contains("hunter2"), "{secret}");
    }

    #[test]
    fn base64_matches_the_rfc_test_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }
}
