//! The HTTP client: one per page load or session.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use http::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONTENT_ENCODING, CONTENT_LENGTH,
    CONTENT_TYPE, COOKIE, LOCATION, PROXY_AUTHORIZATION, SET_COOKIE, USER_AGENT,
};
use http::{Method, Request, StatusCode, Uri, Version};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioTimer};
use rustls::pki_types::CertificateDer;
use tokio_rustls::TlsConnector;
use url::Url;

use crate::connect::{Connector, ConnectorState, Counters, Proxy};
use crate::cookies::CookieJar;
use crate::decode::decode;
use crate::error::NetError;
use crate::policy::{BlockReason, Decision, ResourceKind, ResourcePolicy};

type HyperClient = hyper_util::client::legacy::Client<Connector, Full<Bytes>>;

/// The most bytes a page's script may send as a request body.
pub const MAX_PAGE_REQUEST_BODY: usize = 4 * 1024 * 1024;

/// What a page's script asks for beyond `GET <url>`: the method, headers
/// and body of `fetch()` or `XMLHttpRequest`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageRequest {
    /// The method, upper-case; `GET` if empty.
    pub method: String,
    /// Headers the script set. Those the Fetch Standard forbids scripts to
    /// set (`Host`, `Cookie`, `Origin`, `Sec-*`, `Proxy-*`, ...) are dropped.
    pub headers: Vec<(String, String)>,
    /// The body, for methods that have one.
    pub body: Option<Vec<u8>>,
}

/// Request headers a script may not set (the Fetch Standard's forbidden
/// request-header names); the client sets these itself or not at all.
fn forbidden_header(name: &str) -> bool {
    const FORBIDDEN: [&str; 20] = [
        "accept-charset",
        "accept-encoding",
        "access-control-request-headers",
        "access-control-request-method",
        "connection",
        "content-length",
        "cookie",
        "cookie2",
        "date",
        "dnt",
        "expect",
        "host",
        "keep-alive",
        "origin",
        "referer",
        "set-cookie",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    let name = name.to_ascii_lowercase();
    FORBIDDEN.contains(&name.as_str()) || name == "via" || name.starts_with("proxy-") || name.starts_with("sec-")
}

/// The method, extra headers and body of one exchange.
struct Outgoing {
    method: Method,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Bytes,
}

impl Outgoing {
    fn get() -> Self {
        Self {
            method: Method::GET,
            headers: Vec::new(),
            body: Bytes::new(),
        }
    }

    fn from_page(request: &PageRequest) -> Result<Self, NetError> {
        let method = if request.method.is_empty() {
            Method::GET
        } else {
            Method::from_bytes(request.method.to_ascii_uppercase().as_bytes())
                .map_err(|_| NetError::Setup(format!("{:?} is not an HTTP method", request.method)))?
        };
        if matches!(method.as_str(), "CONNECT" | "TRACE" | "TRACK") {
            return Err(NetError::Setup(format!("scripts may not send {method} requests")));
        }
        let body = request.body.clone().unwrap_or_default();
        if body.len() > MAX_PAGE_REQUEST_BODY {
            return Err(NetError::Setup(format!(
                "a request body of {} bytes is over the {MAX_PAGE_REQUEST_BODY}-byte limit",
                body.len()
            )));
        }
        let mut headers = Vec::new();
        for (name, value) in &request.headers {
            if forbidden_header(name) {
                continue;
            }
            let name = HeaderName::from_bytes(name.trim().as_bytes())
                .map_err(|_| NetError::Setup(format!("{name:?} is not a header name")))?;
            headers.push((name, header_value(value.trim())?));
        }
        Ok(Self {
            method,
            headers,
            body: Bytes::from(body),
        })
    }

    /// What a redirect with `status` turns this request into: 301 and 302
    /// turn a POST into a GET, 303 turns anything but HEAD into a GET (and
    /// drop the body and its headers); 307 and 308 keep everything.
    fn redirected(self, status: u16) -> Self {
        let becomes_get = (matches!(status, 301 | 302) && self.method == Method::POST)
            || (status == 303 && self.method != Method::HEAD && self.method != Method::GET);
        if !becomes_get {
            return self;
        }
        let headers = self
            .headers
            .into_iter()
            .filter(|(name, _)| !name.as_str().starts_with("content-"))
            .collect();
        Self {
            method: Method::GET,
            headers,
            body: Bytes::new(),
        }
    }
}

/// How a [`Client`] introduces itself to servers.
///
/// Some sites answer only clients that look like a mainstream browser. The
/// engine does not hide what it is by default; a caller can choose to send
/// Chrome's identity instead, and every report says which one was sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UserAgent {
    /// `Mozilla/5.0 (compatible; perceo/x.y)`: says what the engine is.
    #[default]
    Honest,
    /// Chrome's `User-Agent` string together with the client-hint and
    /// fetch-metadata headers Chrome sends with it. Only the HTTP headers:
    /// the TLS handshake is still rustls's, so this is compatibility, not
    /// stealth.
    Chrome,
    /// Exactly this `User-Agent` header, with no companion headers.
    Custom(String),
}

/// The `User-Agent` header of [`UserAgent::Chrome`]: the one Obscura v0.2.6
/// sends, so that both engines are answered alike in a comparison.
const CHROME_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const CHROME_BRANDS: &str = r#""Google Chrome";v="143", "Chromium";v="143", "Not A(Brand";v="24""#;

impl UserAgent {
    /// Reads a command-line value: `honest`, `chrome`, or a literal header.
    pub fn parse(given: &str) -> Self {
        match given {
            "honest" => Self::Honest,
            "chrome" => Self::Chrome,
            literal => Self::Custom(literal.to_owned()),
        }
    }

    /// The value of the `User-Agent` header.
    pub fn header(&self) -> String {
        match self {
            Self::Honest => format!("Mozilla/5.0 (compatible; perceo/{})", env!("CARGO_PKG_VERSION")),
            Self::Chrome => String::from(CHROME_USER_AGENT),
            Self::Custom(literal) => literal.clone(),
        }
    }

    /// The headers a browser of this identity sends besides `User-Agent`.
    fn companions(&self, kind: ResourceKind) -> &'static [(&'static str, &'static str)] {
        const EVERY_REQUEST: &[(&str, &str)] = &[
            ("sec-ch-ua", CHROME_BRANDS),
            ("sec-ch-ua-mobile", "?0"),
            ("sec-ch-ua-platform", "\"Windows\""),
        ];
        const NAVIGATION: &[(&str, &str)] = &[
            ("sec-ch-ua", CHROME_BRANDS),
            ("sec-ch-ua-mobile", "?0"),
            ("sec-ch-ua-platform", "\"Windows\""),
            ("upgrade-insecure-requests", "1"),
            ("sec-fetch-site", "none"),
            ("sec-fetch-mode", "navigate"),
            ("sec-fetch-user", "?1"),
            ("sec-fetch-dest", "document"),
        ];
        match (self, kind) {
            (Self::Chrome, ResourceKind::Document) => NAVIGATION,
            (Self::Chrome, _) => EVERY_REQUEST,
            _ => &[],
        }
    }
}

/// How a [`Client`] behaves. `Default` is the cost-first configuration.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// How the client introduces itself. The default names the engine
    /// honestly; it does not pretend to be a mainstream browser.
    pub user_agent: UserAgent,
    /// The `Accept-Language` header.
    pub accept_language: String,
    /// Which requests are made at all.
    pub policy: ResourcePolicy,
    /// Limit for DNS + TCP + proxy + TLS of one connection.
    pub connect_timeout: Duration,
    /// Limit for one request (one redirect hop): from sending it to the last body byte.
    pub request_timeout: Duration,
    /// Redirects followed before giving up.
    pub max_redirects: u8,
    /// Largest response body accepted on the wire (still encoded), in bytes.
    pub max_wire_body: usize,
    /// Largest response body after decoding, in bytes.
    pub max_decoded_body: usize,
    /// Allow connections to private, loopback and link-local addresses.
    /// Off by default: a page must not be able to reach the local network.
    pub allow_private_network: bool,
    /// Send everything through this HTTP proxy.
    pub proxy: Option<Proxy>,
    /// Certificate authorities trusted in addition to the built-in Mozilla set
    /// (for a corporate TLS-inspecting proxy, or a test server).
    pub extra_roots: Vec<CertificateDer<'static>>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            user_agent: UserAgent::Honest,
            accept_language: String::from("en-US,en;q=0.9"),
            policy: ResourcePolicy::default(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            max_redirects: 10,
            max_wire_body: 16 << 20,
            max_decoded_body: 32 << 20,
            allow_private_network: false,
            proxy: None,
            extra_roots: Vec::new(),
        }
    }
}

/// A response, after redirects and content decoding.
#[derive(Debug, Clone)]
pub struct Response {
    /// The URL that answered (differs from the requested one after redirects).
    pub url: Url,
    /// The HTTP status code. Error statuses are responses too, not errors.
    pub status: u16,
    /// The response headers.
    pub headers: HeaderMap,
    /// The body, decoded.
    pub body: Vec<u8>,
    /// Size of the body as it crossed the network (still encoded).
    pub wire_body_bytes: u64,
    /// The URLs that redirected, in order; empty if the first URL answered.
    pub redirects: Vec<Url>,
    /// True if the final response came over HTTP/2.
    pub http2: bool,
}

impl Response {
    /// True for a 2xx status.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The media type, lower-cased and without parameters (`text/html`).
    pub fn media_type(&self) -> Option<String> {
        let value = self.headers.get(CONTENT_TYPE)?.to_str().ok()?;
        let essence = value.split(';').next()?.trim().to_ascii_lowercase();
        (!essence.is_empty()).then_some(essence)
    }

    /// The `charset` parameter of the `Content-Type` header, if any.
    pub fn charset(&self) -> Option<String> {
        let value = self.headers.get(CONTENT_TYPE)?.to_str().ok()?;
        value.split(';').skip(1).find_map(|parameter| {
            let (name, charset) = parameter.split_once('=')?;
            name.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| charset.trim().trim_matches('"').to_owned())
        })
    }
}

/// What became of one request the client was asked to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestOutcome {
    /// A response arrived.
    Fetched {
        /// Its status code.
        status: u16,
        /// The URL that answered.
        final_url: String,
        /// Body bytes on the wire.
        wire_body_bytes: u64,
        /// Body bytes after decoding.
        decoded_bytes: u64,
        /// Whether it came over HTTP/2.
        http2: bool,
    },
    /// The resource policy refused it; nothing was sent.
    Blocked(BlockReason),
    /// It failed; the text is the error message.
    Failed(String),
}

/// One line of the client's request log: what was asked for and what happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRecord {
    /// The URL as requested.
    pub url: String,
    /// What it was requested for.
    pub kind: ResourceKind,
    /// What happened.
    pub outcome: RequestOutcome,
}

/// Bytes and connections of a client so far, counted at the TCP socket: TLS
/// handshakes and records, HTTP headers and framing are all included, as on a
/// proxy provider's bill. DNS queries are not (they do not cross the proxy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transferred {
    /// Bytes written to sockets.
    pub sent: u64,
    /// Bytes read from sockets.
    pub received: u64,
    /// TCP connections opened.
    pub connections: u64,
    /// Host names sent to the resolver (cache hits included).
    pub dns_lookups: u64,
}

impl Transferred {
    /// Bytes in both directions.
    pub fn total(&self) -> u64 {
        self.sent + self.received
    }
}

/// An HTTP client with a connection pool, a cookie jar, a resource policy and
/// byte counters. Must be created and used inside a tokio runtime.
pub struct Client {
    http: HyperClient,
    config: ClientConfig,
    counters: Arc<Counters>,
    cookies: Mutex<CookieJar>,
    records: Mutex<Vec<RequestRecord>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Client")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// What one hop of a request returned.
struct Exchange {
    status: StatusCode,
    version: Version,
    headers: HeaderMap,
    wire_body: Vec<u8>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while holding one of these locks leaves plain data behind, not a broken invariant.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Largest set of HTTP/2 response headers accepted, in bytes.
///
/// hyper's default is 16 KiB, and a response over the limit fails as a stream
/// "protocol error". Real sites exceed it (finance.yahoo.com sent 28.6 KB of
/// headers, mostly a content security policy), so this is Chrome's limit.
const MAX_RESPONSE_HEADER_BYTES: u32 = 256 * 1024;

impl Client {
    /// Builds a client.
    ///
    /// # Errors
    ///
    /// Fails if the TLS configuration cannot be built (for example an extra
    /// root certificate that is not a certificate).
    pub fn new(config: ClientConfig) -> Result<Self, NetError> {
        let counters = Arc::new(Counters::default());
        let state = ConnectorState {
            resolver: build_resolver(),
            tls: TlsConnector::from(Arc::new(tls_config(&config.extra_roots)?)),
            counters: Arc::clone(&counters),
            connect_timeout: config.connect_timeout,
            allow_private_network: config.allow_private_network,
            proxy: config.proxy.clone(),
        };
        let http = hyper_util::client::legacy::Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .http2_max_header_list_size(MAX_RESPONSE_HEADER_BYTES)
            .timer(TokioTimer::new())
            .pool_timer(TokioTimer::new())
            .build(Connector { state: Arc::new(state) });
        Ok(Self {
            http,
            config,
            counters,
            cookies: Mutex::new(CookieJar::new()),
            records: Mutex::new(Vec::new()),
        })
    }

    /// The configuration this client was built with.
    pub fn config(&self) -> &ClientConfig {
        &self.config
    }

    /// Bytes and connections so far.
    pub fn transferred(&self) -> Transferred {
        Transferred {
            sent: self.counters.sent.load(Ordering::Relaxed),
            received: self.counters.received.load(Ordering::Relaxed),
            connections: self.counters.connections.load(Ordering::Relaxed),
            dns_lookups: self.counters.dns_lookups.load(Ordering::Relaxed),
        }
    }

    /// Every request this client was asked to make, in the order they finished.
    pub fn records(&self) -> Vec<RequestRecord> {
        lock(&self.records).clone()
    }

    /// Takes the records kept so far, leaving none: a client that lives for
    /// many pages (a server's) keeps its memory bounded this way.
    pub fn take_records(&self) -> Vec<RequestRecord> {
        std::mem::take(&mut *lock(&self.records))
    }

    /// Number of cookies in the jar.
    pub fn cookie_count(&self) -> usize {
        lock(&self.cookies).len()
    }

    /// Requests `url` with `GET`, following redirects, and returns the decoded response.
    ///
    /// The resource policy is consulted for the URL and for every redirect
    /// target. The outcome, whatever it is, is added to [`Client::records`].
    ///
    /// # Errors
    ///
    /// See [`NetError`]. An HTTP error status is not an error: the response is returned.
    pub async fn fetch(&self, url: &Url, kind: ResourceKind) -> Result<Response, NetError> {
        self.fetch_recorded(url, kind, Ok(Outgoing::get())).await
    }

    /// Like [`Client::fetch`], with the method, headers and body a page's
    /// script asked for (see [`PageRequest`] for what is filtered).
    ///
    /// # Errors
    ///
    /// See [`NetError`]; also a method, header or body a script may not send.
    pub async fn fetch_request(
        &self,
        url: &Url,
        kind: ResourceKind,
        request: &PageRequest,
    ) -> Result<Response, NetError> {
        self.fetch_recorded(url, kind, Outgoing::from_page(request)).await
    }

    async fn fetch_recorded(
        &self,
        url: &Url,
        kind: ResourceKind,
        outgoing: Result<Outgoing, NetError>,
    ) -> Result<Response, NetError> {
        let outcome = match outgoing {
            Ok(outgoing) => self.fetch_following_redirects(url, kind, outgoing).await,
            Err(err) => Err(err),
        };
        let recorded = match &outcome {
            Ok(response) => RequestOutcome::Fetched {
                status: response.status,
                final_url: response.url.to_string(),
                wire_body_bytes: response.wire_body_bytes,
                decoded_bytes: response.body.len() as u64,
                http2: response.http2,
            },
            Err(NetError::Blocked(reason)) => RequestOutcome::Blocked(*reason),
            Err(err) => RequestOutcome::Failed(err.to_string()),
        };
        lock(&self.records).push(RequestRecord {
            url: url.to_string(),
            kind,
            outcome: recorded,
        });
        outcome
    }

    async fn fetch_following_redirects(
        &self,
        url: &Url,
        kind: ResourceKind,
        mut outgoing: Outgoing,
    ) -> Result<Response, NetError> {
        let mut current = url.clone();
        let mut redirects = Vec::new();
        loop {
            if let Decision::Block(reason) = self.config.policy.decide(kind, &current) {
                return Err(NetError::Blocked(reason));
            }
            let limit = self.config.request_timeout;
            let exchange = tokio::time::timeout(limit, self.exchange(&current, kind, &outgoing))
                .await
                .map_err(|_| NetError::Timeout {
                    phase: "request",
                    seconds: limit.as_secs(),
                })??;

            let now = SystemTime::now();
            {
                let mut jar = lock(&self.cookies);
                for value in exchange.headers.get_all(SET_COOKIE) {
                    if let Ok(text) = value.to_str() {
                        jar.store(&current, text, now);
                    }
                }
            }

            let is_redirect = matches!(exchange.status.as_u16(), 301 | 302 | 303 | 307 | 308);
            if let (true, Some(location)) = (is_redirect, exchange.headers.get(LOCATION)) {
                if redirects.len() >= usize::from(self.config.max_redirects) {
                    return Err(NetError::TooManyRedirects(self.config.max_redirects));
                }
                let location = String::from_utf8_lossy(location.as_bytes());
                let next = current
                    .join(location.trim())
                    .map_err(|err| NetError::BadRedirect(format!("{}: {err}", location.trim())))?;
                redirects.push(std::mem::replace(&mut current, next));
                outgoing = outgoing.redirected(exchange.status.as_u16());
                continue;
            }

            let wire_body_bytes = exchange.wire_body.len() as u64;
            let encoding = exchange
                .headers
                .get(CONTENT_ENCODING)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("");
            let body = decode(encoding, exchange.wire_body, self.config.max_decoded_body)?;
            return Ok(Response {
                url: current,
                status: exchange.status.as_u16(),
                headers: exchange.headers,
                body,
                wire_body_bytes,
                redirects,
                http2: exchange.version == Version::HTTP_2,
            });
        }
    }

    /// One request and its whole response body, no redirects.
    async fn exchange(&self, url: &Url, kind: ResourceKind, outgoing: &Outgoing) -> Result<Exchange, NetError> {
        let invalid = |message: String| NetError::InvalidUrl {
            url: url.to_string(),
            message,
        };
        if url.host_str().is_none_or(str::is_empty) {
            return Err(invalid(String::from("no host")));
        }
        let mut without_fragment = url.clone();
        without_fragment.set_fragment(None);
        let uri: Uri = without_fragment
            .as_str()
            .parse()
            .map_err(|err: http::uri::InvalidUri| invalid(err.to_string()))?;

        let accept = match kind {
            ResourceKind::Document => "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ResourceKind::Stylesheet => "text/css,*/*;q=0.1",
            _ => "*/*",
        };
        let mut request = Request::builder()
            .method(outgoing.method.clone())
            .uri(uri)
            .header(USER_AGENT, header_value(&self.config.user_agent.header())?)
            .header(ACCEPT, accept)
            .header(ACCEPT_ENCODING, "gzip, deflate, br, zstd")
            .header(ACCEPT_LANGUAGE, header_value(&self.config.accept_language)?);
        for (name, value) in self.config.user_agent.companions(kind) {
            request = request.header(*name, *value);
        }
        if let Some(cookies) = lock(&self.cookies).header(url, SystemTime::now()) {
            request = request.header(COOKIE, header_value(&cookies)?);
        }
        if let (Some(proxy), "http") = (&self.config.proxy, url.scheme()) {
            // HTTPS requests authenticate on CONNECT; plain HTTP ones on each request.
            if let Some(authorization) = &proxy.authorization {
                let mut value = header_value(authorization)?;
                value.set_sensitive(true);
                request = request.header(PROXY_AUTHORIZATION, value);
            }
        }
        // The script's headers last: its Accept or Content-Type wins.
        if let Some(headers) = request.headers_mut() {
            for (name, value) in &outgoing.headers {
                headers.insert(name.clone(), value.clone());
            }
        }
        let request = request
            .body(Full::new(outgoing.body.clone()))
            .map_err(|err| invalid(err.to_string()))?;

        let response = self.http.request(request).await.map_err(client_error)?;
        let (parts, mut body) = response.into_parts();
        let limit = self.config.max_wire_body;
        let declared = parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        if declared.is_some_and(|length| length > limit) {
            return Err(NetError::BodyTooLarge(limit));
        }
        let mut wire_body = Vec::with_capacity(declared.unwrap_or(0));
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|err| NetError::Http(error_chain(&err)))?;
            if let Ok(data) = frame.into_data() {
                if wire_body.len() + data.len() > limit {
                    return Err(NetError::BodyTooLarge(limit));
                }
                wire_body.extend_from_slice(&data);
            }
        }
        Ok(Exchange {
            status: parts.status,
            version: parts.version,
            headers: parts.headers,
            wire_body,
        })
    }
}

fn header_value(text: &str) -> Result<HeaderValue, NetError> {
    HeaderValue::from_str(text).map_err(|_| NetError::Setup(String::from("a header value contains control characters")))
}

/// The system's resolver (its name servers and hosts file) with an in-memory
/// cache. If the system configuration cannot be read, the reason is kept and
/// reported by the first request that needs a lookup; literal addresses and
/// proxied requests still work.
fn build_resolver() -> Result<hickory_resolver::TokioResolver, String> {
    let mut builder = hickory_resolver::TokioResolver::builder_tokio()
        .map_err(|err| format!("cannot read the system's DNS configuration: {err}"))?;
    let options = builder.options_mut();
    options.cache_size = 512;
    options.timeout = Duration::from_secs(5);
    options.attempts = 2;
    builder
        .build()
        .map_err(|err| format!("cannot start the DNS resolver: {err}"))
}

/// TLS 1.2 and 1.3 with the aws-lc-rs provider, Mozilla's roots (plus any
/// extra ones), certificate verification always on, ALPN offering HTTP/2 first.
fn tls_config(extra_roots: &[CertificateDer<'static>]) -> Result<rustls::ClientConfig, NetError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for root in extra_roots {
        roots
            .add(root.clone())
            .map_err(|err| NetError::Setup(format!("an extra root certificate was rejected: {err}")))?;
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| NetError::Setup(format!("TLS configuration: {err}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// Turns hyper's client error into ours, recovering the connector's own error
/// (DNS, private address, TLS, timeout) when that is what happened.
fn client_error(err: hyper_util::client::legacy::Error) -> NetError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(&err);
    while let Some(current) = source {
        if let Some(net) = current.downcast_ref::<NetError>() {
            return net.clone();
        }
        source = current.source();
    }
    NetError::Http(error_chain(&err))
}

/// An error and its causes on one line.
fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}
