//! End-to-end tests of the client against servers on the loopback interface.
//! Nothing here touches the internet.

use std::convert::Infallible;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use perceo_net::{
    BlockReason, CertificateDer, Client, ClientConfig, NetError, PageRequest, Proxy, RequestOutcome, ResourceKind, Url,
    UserAgent, MAX_PAGE_REQUEST_BODY,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

type Handler = Arc<dyn Fn(&Request<Incoming>) -> Response<Full<Bytes>> + Send + Sync>;

/// A local HTTP/1.1 server. Counts connections and remembers request heads.
struct TestServer {
    port: u16,
    connections: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<(String, hyper::HeaderMap)>>>,
}

impl TestServer {
    async fn start(handler: impl Fn(&Request<Incoming>) -> Response<Full<Bytes>> + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let (counted, seen) = (Arc::clone(&connections), Arc::clone(&requests));
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                counted.fetch_add(1, Ordering::SeqCst);
                let (handler, seen) = (Arc::clone(&handler), Arc::clone(&seen));
                tokio::spawn(async move {
                    let service = service_fn(move |request: Request<Incoming>| {
                        seen.lock()
                            .unwrap()
                            .push((request.uri().to_string(), request.headers().clone()));
                        let response = handler(&request);
                        async move { Ok::<_, Infallible>(response) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self {
            port,
            connections,
            requests,
        }
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://127.0.0.1:{}{path}", self.port)).unwrap()
    }

    fn header_of(&self, path: &str, name: &str) -> Option<String> {
        let requests = self.requests.lock().unwrap();
        let (_, headers) = requests.iter().rev().find(|(uri, _)| uri == path)?;
        headers.get(name).map(|value| value.to_str().unwrap().to_owned())
    }
}

fn respond(status: u16, headers: &[(&str, &str)], body: impl Into<Bytes>) -> Response<Full<Bytes>> {
    let mut response = Response::builder().status(status);
    for (name, value) in headers {
        response = response.header(*name, *value);
    }
    response.body(Full::new(body.into())).unwrap()
}

fn local_client(change: impl FnOnce(&mut ClientConfig)) -> Client {
    let mut config = ClientConfig {
        allow_private_network: true,
        ..ClientConfig::default()
    };
    change(&mut config);
    Client::new(config).unwrap()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

const PAGE: &[u8] = b"<!doctype html><title>Hello</title><p>Hello, world. Hello, world. Hello, world.</p>";

#[tokio::test]
async fn bodies_are_decoded_whatever_the_server_chose() {
    let server = TestServer::start(|request| {
        let (coding, body) = match request.uri().path() {
            "/gzip" => ("gzip", gzip(PAGE)),
            "/br" => {
                let mut out = Vec::new();
                brotli::CompressorWriter::new(&mut out, 4096, 5, 20)
                    .write_all(PAGE)
                    .unwrap();
                ("br", out)
            }
            "/zstd" => (
                "zstd",
                ruzstd::encoding::compress_to_vec(PAGE, ruzstd::encoding::CompressionLevel::Fastest),
            ),
            _ => ("identity", PAGE.to_vec()),
        };
        respond(
            200,
            &[
                ("content-encoding", coding),
                ("content-type", "text/html; charset=\"UTF-8\""),
            ],
            body,
        )
    })
    .await;
    let client = local_client(|_| {});
    for path in ["/gzip", "/br", "/zstd", "/plain"] {
        let response = client.fetch(&server.url(path), ResourceKind::Document).await.unwrap();
        assert_eq!(response.body, PAGE, "{path}");
        assert_eq!(response.status, 200);
        assert!(response.is_success() && !response.http2 && response.redirects.is_empty());
        assert_eq!(response.media_type().as_deref(), Some("text/html"));
        assert_eq!(response.charset().as_deref(), Some("UTF-8"));
        let coding = response.headers["content-encoding"].to_str().unwrap();
        assert_eq!(coding, if path == "/plain" { "identity" } else { &path[1..] });
    }
    // What the client offered, and how it introduced itself.
    assert_eq!(
        server.header_of("/gzip", "accept-encoding").as_deref(),
        Some("gzip, deflate, br, zstd")
    );
    let user_agent = server.header_of("/gzip", "user-agent").unwrap();
    assert!(user_agent.contains("perceo/"), "{user_agent}");
    assert!(server.header_of("/gzip", "accept").unwrap().starts_with("text/html"));
}

#[tokio::test]
async fn the_client_introduces_itself_as_configured() {
    let server = TestServer::start(|_| respond(200, &[("content-type", "text/html")], "ok")).await;
    let fetch = |user_agent: UserAgent, path: &'static str, kind: ResourceKind| {
        let server = &server;
        async move {
            let client = local_client(|config| config.user_agent = user_agent);
            client.fetch(&server.url(path), kind).await.unwrap();
        }
    };

    // Honest (the default): names the engine, sends nothing a browser would add.
    fetch(UserAgent::default(), "/honest", ResourceKind::Document).await;
    let honest = server.header_of("/honest", "user-agent").unwrap();
    assert!(honest.starts_with("Mozilla/5.0 (compatible; perceo/"), "{honest}");
    assert_eq!(server.header_of("/honest", "sec-ch-ua"), None);
    assert_eq!(server.header_of("/honest", "sec-fetch-mode"), None);

    // Chrome: its user agent and the headers Chrome sends with a navigation.
    fetch(UserAgent::Chrome, "/chrome", ResourceKind::Document).await;
    let chrome = server.header_of("/chrome", "user-agent").unwrap();
    assert!(
        chrome.contains("Chrome/143.0.0.0 Safari/537.36") && !chrome.contains("perceo"),
        "{chrome}"
    );
    assert!(server
        .header_of("/chrome", "sec-ch-ua")
        .unwrap()
        .contains("\"Chromium\";v=\"143\""));
    assert_eq!(
        server.header_of("/chrome", "sec-ch-ua-platform").as_deref(),
        Some("\"Windows\"")
    );
    assert_eq!(
        server.header_of("/chrome", "sec-fetch-mode").as_deref(),
        Some("navigate")
    );
    assert_eq!(
        server.header_of("/chrome", "sec-fetch-dest").as_deref(),
        Some("document")
    );
    assert_eq!(
        server.header_of("/chrome", "upgrade-insecure-requests").as_deref(),
        Some("1")
    );

    // A stylesheet is not a navigation: client hints only.
    fetch(UserAgent::Chrome, "/chrome.css", ResourceKind::Stylesheet).await;
    assert!(server.header_of("/chrome.css", "sec-ch-ua").is_some());
    assert_eq!(server.header_of("/chrome.css", "sec-fetch-mode"), None);
    assert_eq!(server.header_of("/chrome.css", "upgrade-insecure-requests"), None);

    // A literal string is sent as given, alone.
    fetch(UserAgent::parse("probe/1"), "/custom", ResourceKind::Document).await;
    assert_eq!(server.header_of("/custom", "user-agent").as_deref(), Some("probe/1"));
    assert_eq!(server.header_of("/custom", "sec-ch-ua"), None);

    assert_eq!(UserAgent::parse("honest"), UserAgent::Honest);
    assert_eq!(UserAgent::parse("chrome"), UserAgent::Chrome);
}

#[tokio::test]
async fn error_statuses_are_responses_not_errors() {
    let server = TestServer::start(|_| respond(404, &[], "not here")).await;
    let client = local_client(|_| {});
    let response = client
        .fetch(&server.url("/missing"), ResourceKind::Document)
        .await
        .unwrap();
    assert_eq!((response.status, response.is_success()), (404, false));
    assert_eq!(response.body, b"not here");
}

#[tokio::test]
async fn redirects_are_followed_and_cookies_travel_with_them() {
    let server = TestServer::start(|request| match request.uri().path() {
        "/start" => respond(
            302,
            &[("location", "/middle?x=1"), ("set-cookie", "sid=abc; Path=/")],
            "",
        ),
        "/middle" => respond(307, &[("location", "end"), ("set-cookie", "step=2; Path=/")], ""),
        "/end" => respond(200, &[], "arrived"),
        "/logout" => respond(200, &[("set-cookie", "sid=; Max-Age=0; Path=/")], "bye"),
        _ => respond(200, &[], "other"),
    })
    .await;
    let client = local_client(|_| {});
    let response = client
        .fetch(&server.url("/start#frag"), ResourceKind::Document)
        .await
        .unwrap();
    assert_eq!(response.body, b"arrived");
    assert_eq!(response.url, server.url("/end"));
    assert_eq!(
        response.redirects,
        [server.url("/start#frag"), server.url("/middle?x=1")]
    );
    assert_eq!(server.header_of("/start", "cookie"), None);
    assert_eq!(server.header_of("/middle?x=1", "cookie").as_deref(), Some("sid=abc"));
    assert_eq!(server.header_of("/end", "cookie").as_deref(), Some("sid=abc; step=2"));
    assert_eq!(client.cookie_count(), 2);

    client
        .fetch(&server.url("/logout"), ResourceKind::Document)
        .await
        .unwrap();
    client
        .fetch(&server.url("/after"), ResourceKind::Document)
        .await
        .unwrap();
    assert_eq!(server.header_of("/after", "cookie").as_deref(), Some("step=2"));

    let records = client.records();
    assert_eq!(records.len(), 3, "one record per fetch, not per hop");
    assert!(
        matches!(&records[0].outcome, RequestOutcome::Fetched { status: 200, final_url, .. } if final_url.ends_with("/end"))
    );
}

#[tokio::test]
async fn a_redirect_loop_ends_with_an_error() {
    let server = TestServer::start(|_| respond(302, &[("location", "/again")], "")).await;
    let client = local_client(|config| config.max_redirects = 4);
    let outcome = client.fetch(&server.url("/again"), ResourceKind::Document).await;
    assert_eq!(outcome.unwrap_err(), NetError::TooManyRedirects(4));
    assert_eq!(
        server.requests.lock().unwrap().len(),
        5,
        "the first request and four redirects"
    );
    assert!(matches!(&client.records()[0].outcome, RequestOutcome::Failed(message) if message.contains("redirects")));

    // A redirect to a scheme that is never fetched is refused by the policy.
    let server = TestServer::start(|_| respond(302, &[("location", "file:///etc/passwd")], "")).await;
    let outcome = local_client(|_| {})
        .fetch(&server.url("/"), ResourceKind::Document)
        .await;
    assert_eq!(outcome.unwrap_err(), NetError::Blocked(BlockReason::Scheme));
}

#[tokio::test]
async fn sequential_requests_reuse_one_connection() {
    let server = TestServer::start(|_| respond(200, &[], "ok")).await;
    let client = local_client(|_| {});
    for index in 0..5 {
        client
            .fetch(&server.url(&format!("/{index}")), ResourceKind::Document)
            .await
            .unwrap();
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    assert_eq!(client.transferred().connections, 1);
    assert_eq!(client.transferred().dns_lookups, 0, "a literal address needs no lookup");
}

#[tokio::test]
async fn the_byte_counters_match_the_socket_exactly() {
    // A raw server, so that the test knows every byte that crossed the socket.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(stream.read_u8().await.unwrap());
        }
        stream.write_all(reply).await.unwrap();
        stream.shutdown().await.unwrap();
        request.len() as u64
    });
    let client = local_client(|_| {});
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let response = client.fetch(&url, ResourceKind::Document).await.unwrap();
    assert_eq!(response.body, b"hello");
    let request_bytes = server.await.unwrap();
    let transferred = client.transferred();
    assert_eq!(transferred.sent, request_bytes);
    assert_eq!(transferred.received, reply.len() as u64);
    assert_eq!(transferred.total(), request_bytes + reply.len() as u64);
}

#[tokio::test]
async fn blocked_requests_never_reach_the_network() {
    let server = TestServer::start(|_| respond(200, &[], "ok")).await;
    let client = local_client(|_| {});
    for (kind, path) in [
        (ResourceKind::Image, "/a.png"),
        (ResourceKind::Font, "/a.woff2"),
        (ResourceKind::Media, "/a.mp4"),
    ] {
        let outcome = client.fetch(&server.url(path), kind).await;
        assert_eq!(outcome.unwrap_err(), NetError::Blocked(BlockReason::Kind(kind)));
    }
    let tracker = Url::parse("https://www.google-analytics.com/analytics.js").unwrap();
    let outcome = client.fetch(&tracker, ResourceKind::Script).await;
    assert_eq!(outcome.unwrap_err(), NetError::Blocked(BlockReason::Tracker));

    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
    let transferred = client.transferred();
    assert_eq!(
        (transferred.total(), transferred.connections, transferred.dns_lookups),
        (0, 0, 0)
    );
    let records = client.records();
    assert_eq!(records.len(), 4);
    assert_eq!(records[3].outcome, RequestOutcome::Blocked(BlockReason::Tracker));
    assert_eq!(records[0].kind, ResourceKind::Image);
}

#[tokio::test]
async fn private_addresses_are_refused_unless_allowed() {
    let server = TestServer::start(|_| respond(200, &[], "internal")).await;
    let client = Client::new(ClientConfig::default()).unwrap();
    let outcome = client.fetch(&server.url("/"), ResourceKind::Document).await;
    assert!(
        matches!(outcome, Err(NetError::PrivateAddress { ref host }) if host == "127.0.0.1"),
        "{outcome:?}"
    );
    // A name that resolves to the loopback address is refused as well: the
    // check is on the address dialled, not on the spelling of the URL.
    let by_name = Url::parse(&format!("http://localhost:{}/", server.port)).unwrap();
    let outcome = client.fetch(&by_name, ResourceKind::Document).await;
    assert!(
        matches!(outcome, Err(NetError::PrivateAddress { ref host }) if host == "localhost"),
        "{outcome:?}"
    );
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);

    // Every hop of a redirect goes through the same dial-time check. With
    // private addresses allowed the hop is followed (so the redirect does
    // reach the connector); without, it is refused. The target is a second
    // loopback server: a link-local target such as a cloud metadata address
    // answers on some hosts (GitHub's runners) and not on others.
    let target_port = server.port;
    let redirector = TestServer::start(move |_| {
        respond(
            302,
            &[("location", &format!("http://localhost:{target_port}/secret"))],
            "",
        )
    })
    .await;
    let permissive = local_client(|_| {});
    let followed = permissive
        .fetch(&redirector.url("/"), ResourceKind::Document)
        .await
        .unwrap();
    assert_eq!((followed.status, followed.body.as_slice()), (200, &b"internal"[..]));
    let connections_so_far = server.connections.load(Ordering::SeqCst);
    let strict = Client::new(ClientConfig::default()).unwrap();
    let outcome = strict.fetch(&redirector.url("/"), ResourceKind::Document).await;
    assert!(matches!(outcome, Err(NetError::PrivateAddress { .. })), "{outcome:?}");
    assert_eq!(server.connections.load(Ordering::SeqCst), connections_so_far);

    // The cloud metadata address is refused without being dialled.
    let metadata = Url::parse("http://169.254.169.254/latest/meta-data/").unwrap();
    assert!(matches!(
        strict.fetch(&metadata, ResourceKind::Fetch).await,
        Err(NetError::PrivateAddress { .. })
    ));
}

#[tokio::test]
async fn a_server_that_never_answers_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (_stream, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let client = local_client(|config| config.request_timeout = Duration::from_millis(300));
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let started = std::time::Instant::now();
    let outcome = client.fetch(&url, ResourceKind::Document).await;
    assert_eq!(
        outcome.unwrap_err(),
        NetError::Timeout {
            phase: "request",
            seconds: 0
        }
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn nothing_listening_is_a_connect_error() {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let outcome = local_client(|_| {}).fetch(&url, ResourceKind::Document).await;
    assert!(matches!(outcome, Err(NetError::Connect { .. })), "{outcome:?}");
}

#[tokio::test]
async fn oversized_and_exploding_bodies_are_refused() {
    let server = TestServer::start(|request| match request.uri().path() {
        "/big" => respond(200, &[], vec![b'x'; 200_000]),
        _ => respond(200, &[("content-encoding", "gzip")], gzip(&vec![0_u8; 4 << 20])),
    })
    .await;
    let client = local_client(|config| {
        config.max_wire_body = 100_000;
        config.max_decoded_body = 1 << 20;
    });
    let outcome = client.fetch(&server.url("/big"), ResourceKind::Document).await;
    assert_eq!(outcome.unwrap_err(), NetError::BodyTooLarge(100_000));
    let outcome = client.fetch(&server.url("/bomb"), ResourceKind::Document).await;
    assert!(matches!(outcome, Err(NetError::Decode(_))), "{outcome:?}");
}

/// Size of the one header `/large-headers` adds on the TLS server: more than
/// hyper's default limit for a response's headers (16 KiB), as real sites send.
const LARGE_HEADER_BYTES: usize = 48 * 1024;

/// A TLS server for `localhost` that speaks HTTP/2 or HTTP/1.1, whichever ALPN chose.
async fn tls_server(offer_h2: bool) -> (u16, CertificateDer<'static>) {
    let certified = rcgen::generate_simple_self_signed(vec![String::from("localhost")]).unwrap();
    let certificate = CertificateDer::from(certified.cert.der().to_vec());
    let key = rustls::pki_types::PrivateKeyDer::try_from(certified.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .unwrap();
    config.alpn_protocols = if offer_h2 {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    } else {
        vec![b"http/1.1".to_vec()]
    };
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(stream).await else { return };
                let is_h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
                let service = service_fn(|request: Request<Incoming>| async move {
                    let body = format!("secure {} {:?}", request.uri().path(), request.version());
                    let policy = "x".repeat(LARGE_HEADER_BYTES);
                    let mut headers = vec![("content-type", "text/plain")];
                    if request.uri().path() == "/large-headers" {
                        headers.push(("content-security-policy", &policy));
                    }
                    Ok::<_, Infallible>(respond(200, &headers, body))
                });
                if is_h2 {
                    let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(tls), service)
                        .await;
                } else {
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(tls), service)
                        .await;
                }
            });
        }
    });
    (port, certificate)
}

#[tokio::test]
async fn https_negotiates_http2_and_verifies_the_certificate() {
    let (port, certificate) = tls_server(true).await;
    let url = Url::parse(&format!("https://localhost:{port}/page")).unwrap();

    // Without the test authority the handshake must fail: verification is always on.
    let outcome = local_client(|_| {}).fetch(&url, ResourceKind::Document).await;
    assert!(
        matches!(outcome, Err(NetError::Tls { ref host, .. }) if host == "localhost"),
        "{outcome:?}"
    );

    let client = local_client(|config| config.extra_roots = vec![certificate.clone()]);
    let response = client.fetch(&url, ResourceKind::Document).await.unwrap();
    assert!(response.http2);
    assert_eq!(response.body, b"secure /page HTTP/2.0");
    // Several requests share the one HTTP/2 connection.
    let (a, b, c) = tokio::join!(
        client.fetch(&url, ResourceKind::Document),
        client.fetch(&url, ResourceKind::Stylesheet),
        client.fetch(&url, ResourceKind::Script)
    );
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    let transferred = client.transferred();
    assert_eq!(transferred.connections, 1);
    assert!(transferred.dns_lookups >= 1, "localhost went through the resolver");
    assert!(
        transferred.received > 500,
        "the TLS handshake is counted: {transferred:?}"
    );

    // The certificate is for localhost, not for the address.
    let by_address = Url::parse(&format!("https://127.0.0.1:{port}/")).unwrap();
    assert!(matches!(
        client.fetch(&by_address, ResourceKind::Document).await,
        Err(NetError::Tls { .. })
    ));
}

#[tokio::test]
async fn response_headers_larger_than_hypers_default_are_accepted() {
    for offer_h2 in [true, false] {
        let (port, certificate) = tls_server(offer_h2).await;
        let client = local_client(|config| config.extra_roots = vec![certificate.clone()]);
        let url = Url::parse(&format!("https://localhost:{port}/large-headers")).unwrap();
        let response = client.fetch(&url, ResourceKind::Document).await.unwrap();
        assert_eq!(response.http2, offer_h2);
        assert!(response.is_success());
        let policy = response.headers.get("content-security-policy").unwrap();
        assert_eq!(policy.len(), LARGE_HEADER_BYTES);
    }
}

#[tokio::test]
async fn https_falls_back_to_http1_when_the_server_has_no_http2() {
    let (port, certificate) = tls_server(false).await;
    let client = local_client(|config| config.extra_roots = vec![certificate]);
    let url = Url::parse(&format!("https://localhost:{port}/old")).unwrap();
    let response = client.fetch(&url, ResourceKind::Document).await.unwrap();
    assert!(!response.http2);
    assert_eq!(response.body, b"secure /old HTTP/1.1");
}

/// A minimal forward proxy: `CONNECT` tunnels and absolute-form requests.
/// Remembers the first line and the `Proxy-Authorization` header of each request.
async fn proxy_server() -> (u16, Arc<Mutex<Vec<(String, Option<String>)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut client, _)) = listener.accept().await else {
                return;
            };
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = client.read_u8().await else { return };
                    head.push(byte);
                }
                let head = String::from_utf8(head).unwrap();
                let first_line = head.lines().next().unwrap().to_owned();
                let authorization = head
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("proxy-authorization: ")
                            .or(line.strip_prefix("Proxy-Authorization: "))
                    })
                    .map(str::to_owned);
                log.lock().unwrap().push((first_line.clone(), authorization));
                let mut words = first_line.split(' ');
                let (method, target) = (words.next().unwrap(), words.next().unwrap());
                if method == "CONNECT" {
                    let Ok(mut upstream) = TcpStream::connect(target).await else {
                        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                        return;
                    };
                    client
                        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                        .await
                        .unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                } else {
                    let url = Url::parse(target).unwrap();
                    let address = format!("{}:{}", url.host_str().unwrap(), url.port().unwrap());
                    let mut upstream = TcpStream::connect(address).await.unwrap();
                    let rest = head.split_once("\r\n").unwrap().1;
                    let request = format!("{method} {} HTTP/1.1\r\n{rest}", url.path());
                    upstream.write_all(request.as_bytes()).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                }
            });
        }
    });
    (port, seen)
}

#[tokio::test]
async fn https_goes_through_a_proxy_tunnel_and_http_in_absolute_form() {
    let (proxy_port, seen) = proxy_server().await;
    let (tls_port, certificate) = tls_server(true).await;
    let plain = TestServer::start(|_| respond(200, &[], "plain via proxy")).await;
    let client = local_client(|config| {
        config.extra_roots = vec![certificate];
        config.proxy = Some(Proxy::parse(&format!("http://user:secret@127.0.0.1:{proxy_port}")).unwrap());
    });

    let secure = Url::parse(&format!("https://localhost:{tls_port}/tunnelled")).unwrap();
    let response = client.fetch(&secure, ResourceKind::Document).await.unwrap();
    assert_eq!(
        response.body, b"secure /tunnelled HTTP/2.0",
        "TLS and HTTP/2 end to end, inside the tunnel"
    );

    let response = client.fetch(&plain.url("/x"), ResourceKind::Document).await.unwrap();
    assert_eq!(response.body, b"plain via proxy");

    let seen = seen.lock().unwrap();
    let expected_login = Some(String::from("Basic dXNlcjpzZWNyZXQ=")); // user:secret
    assert_eq!(
        seen[0],
        (format!("CONNECT localhost:{tls_port} HTTP/1.1"), expected_login.clone())
    );
    assert_eq!(
        seen[1],
        (
            format!("GET http://127.0.0.1:{}/x HTTP/1.1", plain.port),
            expected_login.clone()
        )
    );
    assert_eq!(
        plain.header_of("/x", "proxy-authorization"),
        expected_login,
        "this test proxy forwards headers as they are"
    );
    assert!(!format!("{client:?}").contains("secret"), "credentials are not printed");
}

#[tokio::test]
async fn a_proxy_that_refuses_the_tunnel_is_reported_and_private_targets_stay_refused() {
    let (proxy_port, _) = proxy_server().await;
    let dead_port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client =
        local_client(|config| config.proxy = Some(Proxy::parse(&format!("http://127.0.0.1:{proxy_port}")).unwrap()));
    let url = Url::parse(&format!("https://localhost:{dead_port}/")).unwrap();
    let outcome = client.fetch(&url, ResourceKind::Document).await;
    assert!(
        matches!(outcome, Err(NetError::Proxy(ref message)) if message.contains("502")),
        "{outcome:?}"
    );

    let strict = Client::new(ClientConfig {
        proxy: Some(Proxy::parse(&format!("http://127.0.0.1:{proxy_port}")).unwrap()),
        ..ClientConfig::default()
    })
    .unwrap();
    let internal = Url::parse("https://10.0.0.1/").unwrap();
    assert!(matches!(
        strict.fetch(&internal, ResourceKind::Document).await,
        Err(NetError::PrivateAddress { .. })
    ));
}

#[tokio::test]
async fn page_requests_carry_their_method_headers_and_body_within_the_rules() {
    let server = TestServer::start(|request| match request.uri().path() {
        "/api" => respond(200, &[], format!("{} to /api", request.method())),
        "/moved" => respond(303, &[("location", "/result")], ""),
        "/kept" => respond(307, &[("location", "/api")], ""),
        _ => respond(200, &[], format!("{} to {}", request.method(), request.uri().path())),
    })
    .await;
    let client = local_client(|_| {});
    let post = PageRequest {
        method: String::from("post"),
        headers: vec![
            (String::from("Content-Type"), String::from("application/json")),
            (String::from("Accept"), String::from("application/json")),
            (String::from("X-Requested-With"), String::from("perceo")),
            (String::from("Cookie"), String::from("stolen=1")),
            (String::from("Host"), String::from("evil.test")),
            (String::from("Sec-Fetch-Site"), String::from("same-origin")),
            (String::from("Proxy-Authorization"), String::from("Basic x")),
        ],
        body: Some(br#"{"query":"kettles"}"#.to_vec()),
    };
    let response = client
        .fetch_request(&server.url("/api"), ResourceKind::Fetch, &post)
        .await
        .unwrap();
    assert_eq!(response.body, b"POST to /api");
    assert_eq!(
        server.header_of("/api", "content-type").as_deref(),
        Some("application/json")
    );
    assert_eq!(server.header_of("/api", "accept").as_deref(), Some("application/json"));
    assert_eq!(server.header_of("/api", "x-requested-with").as_deref(), Some("perceo"));
    assert_eq!(server.header_of("/api", "content-length").as_deref(), Some("19"));
    for forbidden in ["cookie", "sec-fetch-site", "proxy-authorization"] {
        assert_eq!(
            server.header_of("/api", forbidden),
            None,
            "{forbidden} is the client's to set"
        );
    }
    assert_eq!(
        server.header_of("/api", "host").as_deref(),
        Some(format!("127.0.0.1:{}", server.port).as_str())
    );

    let response = client
        .fetch_request(&server.url("/moved"), ResourceKind::Fetch, &post)
        .await
        .unwrap();
    assert_eq!(response.body, b"GET to /result", "303 turns a POST into a GET");
    assert_eq!(server.header_of("/result", "content-type"), None);
    let response = client
        .fetch_request(&server.url("/kept"), ResourceKind::Fetch, &post)
        .await
        .unwrap();
    assert_eq!(response.body, b"POST to /api", "307 keeps the method and body");

    for (method, body) in [
        ("CONNECT", None),
        ("GE T", None),
        ("PUT", Some(vec![0; MAX_PAGE_REQUEST_BODY + 1])),
    ] {
        let refused = PageRequest {
            method: String::from(method),
            headers: Vec::new(),
            body,
        };
        assert!(
            client
                .fetch_request(&server.url("/api"), ResourceKind::Fetch, &refused)
                .await
                .is_err(),
            "{method}"
        );
    }
}
