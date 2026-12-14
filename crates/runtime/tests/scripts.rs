//! Pages whose content comes from their scripts, against a loopback
//! server: script order, modules, fetch, timers on the virtual clock, and
//! the readiness rules.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use perceo_net::{Client, ClientConfig, Url};
use perceo_runtime::{block_on, load, LoadOptions, Page, ScriptOptions};
use perceo_snapshot::{snapshot, Level, Options};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A tiny HTTP/1.1 server: `routes` maps a path to (status, content type, body).
/// Records every path requested.
async fn serve(routes: Vec<(&'static str, u16, &'static str, String)>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (routes, log) = (Arc::clone(&routes), Arc::clone(&log));
            tokio::spawn(async move {
                loop {
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        match stream.read_u8().await {
                            Ok(byte) => head.push(byte),
                            Err(_) => return,
                        }
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_owned();
                    log.lock().unwrap().push(path.clone());
                    if path == "/never" {
                        // A long-poll that never answers.
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                    }
                    let (status, content_type, body) = routes
                        .iter()
                        .find(|(route, ..)| *route == path)
                        .map(|(_, status, content_type, body)| (*status, *content_type, body.clone()))
                        .unwrap_or((
                            404,
                            "text/html",
                            String::from("<title>Not found</title><p>No such page.</p>"),
                        ));
                    let response = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if stream.write_all(response.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, seen)
}

fn client() -> Arc<Client> {
    Arc::new(
        Client::new(ClientConfig {
            allow_private_network: true,
            ..ClientConfig::default()
        })
        .unwrap(),
    )
}

fn with_javascript() -> LoadOptions {
    LoadOptions {
        javascript: Some(ScriptOptions {
            user_agent: String::from("perceo-test"),
            ..ScriptOptions::default()
        }),
        ..LoadOptions::default()
    }
}

fn text(page: &Page) -> String {
    snapshot(
        &page.document,
        &page.style,
        page.url.as_str(),
        &Options {
            level: Level::Text,
            ..Options::default()
        },
    )
    .text
}

const APP: &str = r#"<!doctype html><html><head><title>App</title>
<script>document.documentElement.dataset.order = "inline";</script>
<script src="/defer.js" defer></script>
<script type="module" src="/main.js"></script>
<script src="/sync.js"></script>
<script type="application/ld+json">{"not": "run"}</script>
</head><body><div id="app">Loading...</div></body></html>"#;

#[test]
fn a_client_rendered_page_reads_as_its_scripts_left_it() {
    block_on(async {
        let (port, seen) = serve(vec![
            ("/", 200, "text/html", APP.to_owned()),
            ("/sync.js", 200, "text/javascript", String::from("document.documentElement.dataset.order += ' sync';")),
            ("/defer.js", 200, "text/javascript", String::from("document.documentElement.dataset.order += ' defer';")),
            (
                "/main.js",
                200,
                "text/javascript",
                String::from("import { render } from './render.js'; document.documentElement.dataset.order += ' module'; render();"),
            ),
            (
                "/render.js",
                200,
                "text/javascript",
                String::from(
                    "export async function render() {
                       const response = await fetch('/api/items.json');
                       const items = await response.json();
                       await new Promise(resolve => setTimeout(resolve, 3000));
                       const app = document.getElementById('app');
                       app.innerHTML = '<h1>Kettles</h1><ul>' + items.map(i => `<li>${i.name}: ${i.price} euros</li>`).join('') + '</ul>';
                       const late = await import('./late.js');
                       app.append(late.note);
                     }",
                ),
            ),
            ("/late.js", 200, "text/javascript", String::from("export const note = document.createTextNode('Order before noon.');")),
            ("/api/items.json", 200, "application/json", String::from(r#"[{"name":"Brio","price":49},{"name":"Vapour","price":75}]"#)),
        ])
        .await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let report = page.scripts.clone().expect("scripts ran");

        let text = text(&page);
        assert!(text.contains("# Kettles"), "{text}");
        assert!(text.contains("Brio: 49 euros") && text.contains("Vapour: 75 euros"), "{text}");
        assert!(text.contains("Order before noon."), "{text}");
        assert!(!text.contains("Loading..."), "{text}");

        let root = page.document.root();
        let html = page.document.children(root).find(|id| page.document.tag(*id) == Some("html")).unwrap();
        let order = page.document.attribute(html, "data-order");
        assert_eq!(order, Some("inline sync defer module"), "classic, then deferred and modules in order");
        assert!(report.settled, "{report:?}");
        assert_eq!((report.scripts_run, report.scripts_failed), (3, 0), "{report:?}");
        assert_eq!(report.requests, 1);
        assert!(report.virtual_ms >= 3000.0, "the three-second timer ran on the virtual clock");
        assert!(report.elapsed_ms < 2000.0, "and took no real time: {report:?}");
        let requested = seen.lock().unwrap().clone();
        assert!(!requested.iter().any(|path| path.contains("ld+json")));
    })
    .unwrap();
}

#[test]
fn polling_and_animation_do_not_keep_a_page_from_being_ready() {
    const PAGE: &str = r#"<body><p id=t>0</p><script>
        let n = 0;
        setInterval(() => { n++; }, 100);
        (function frame() { requestAnimationFrame(frame); })();
        setTimeout(() => { document.getElementById('t').textContent = 'ready'; }, 2000);
        setTimeout(() => { document.body.append('too late'); }, 60000);
    </script>"#;
    block_on(async {
        let (port, _) = serve(vec![("/", 200, "text/html", PAGE.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let report = page.scripts.clone().unwrap();
        let text = text(&page);
        assert!(text.contains("ready") && !text.contains("too late"), "{text}");
        assert!(report.settled, "{report:?}");
        assert!(
            report.virtual_ms < 4000.0,
            "quiet repeating timers end the wait: {report:?}"
        );
    })
    .unwrap();
}

#[test]
fn a_page_that_never_settles_is_cut_off_and_says_why() {
    const PAGE: &str = r#"<body><script>
        let n = 0;
        setInterval(() => { document.body.textContent = String(n++); }, 50);
    </script>"#;
    block_on(async {
        let (port, _) = serve(vec![("/", 200, "text/html", PAGE.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let mut options = with_javascript();
        if let Some(scripts) = options.javascript.as_mut() {
            scripts.budget = Duration::from_secs(5);
        }
        let page = load(&client(), &url, &options).await.unwrap();
        let report = page.scripts.clone().unwrap();
        assert!(!report.settled, "{report:?}");
        let pending = report.pending.unwrap_or_default();
        assert!(pending.contains("virtual time limit"), "{pending}");
    })
    .unwrap();
}

#[test]
fn failing_scripts_are_counted_and_the_rest_still_run() {
    const PAGE: &str = r#"<body><script src="/missing.js"></script>
        <script>null.x;</script>
        <script type="module">import "react";</script>
        <script>document.body.append("survived");</script>"#;
    block_on(async {
        let (port, _) = serve(vec![("/", 200, "text/html", PAGE.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let report = page.scripts.clone().unwrap();
        assert!(text(&page).contains("survived"));
        assert_eq!((report.scripts_run, report.scripts_failed), (1, 3), "{report:?}");
        assert!(
            report.errors.iter().any(|error| error.contains("TypeError")),
            "{report:?}"
        );
    })
    .unwrap();
}

#[test]
fn without_javascript_scripts_are_not_fetched() {
    block_on(async {
        let (port, seen) = serve(vec![("/", 200, "text/html", APP.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &LoadOptions::default()).await.unwrap();
        assert!(page.scripts.is_none());
        assert_eq!(seen.lock().unwrap().clone(), ["/"]);
        assert!(text(&page).contains("Loading..."));
    })
    .unwrap();
}

#[test]
fn a_request_that_never_answers_does_not_hold_the_page_and_polling_ends() {
    const PAGE: &str = r#"<body><p id=t>waiting</p><script>
        fetch('/never').then(() => document.body.append('answered'));
        (function poll() { setTimeout(poll, 1000); })();
        setTimeout(() => { document.getElementById('t').textContent = 'rendered'; }, 3000);
    </script>"#;
    block_on(async {
        let (port, _) = serve(vec![("/", 200, "text/html", PAGE.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let report = page.scripts.clone().unwrap();
        let text = text(&page);
        assert!(text.contains("rendered") && !text.contains("answered"), "{text}");
        assert!(report.settled, "{report:?}");
        assert!(
            report.elapsed_ms < 4_000.0,
            "the open request stopped counting after 2 s: {report:?}"
        );
        assert!(
            (3_000.0..9_000.0).contains(&report.virtual_ms),
            "polling that changes nothing ends 5 s after the last change: {report:?}"
        );
    })
    .unwrap();
}

#[test]
fn a_script_that_never_returns_is_stopped_at_the_budget() {
    const PAGE: &str =
        r#"<body><p>server text</p><script>for (;;) {}</script><script>document.body.append('after');</script>"#;
    block_on(async {
        let (port, _) = serve(vec![("/", 200, "text/html", PAGE.to_owned())]).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let mut options = with_javascript();
        if let Some(scripts) = options.javascript.as_mut() {
            scripts.budget = Duration::from_secs(1);
        }
        let page = load(&client(), &url, &options).await.unwrap();
        let report = page.scripts.clone().unwrap();
        assert!(text(&page).contains("server text"));
        assert!(
            !report.settled && report.pending.as_deref().unwrap_or("").contains("stopped"),
            "{report:?}"
        );
        assert!(report.elapsed_ms < 3_000.0, "{report:?}");
    })
    .unwrap();
}
