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
                    if path.starts_with("/slow") {
                        tokio::time::sleep(Duration::from_millis(600)).await;
                    }
                    let (status, content_type, body) = routes
                        .iter()
                        .find(|(route, ..)| *route == path)
                        .map(|(_, status, content_type, body)| {
                            (*status, *content_type, body.replace("__PORT__", &port.to_string()))
                        })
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

#[test]
fn inserted_scripts_load_in_the_background_and_run_as_html_says() {
    // `a` (slow) and `b` are async, as script-made scripts are: b runs
    // first. `c` (slow) and `d` had `async` written false: they run in
    // insertion order. While the slow ones load, the page's request is
    // answered and its timer runs: loading a script does not stop the page.
    const PAGE: &str = r#"<body><p id=log></p><script>
        window.log = [];
        function add(src, ordered) {
            const s = document.createElement('script');
            s.src = src;
            if (ordered) s.async = false;
            s.onload = () => log.push('load ' + src);
            document.head.append(s);
        }
        log.push('async default ' + document.createElement('script').async);
        add('/slow-a.js'); add('/b.js'); add('/slow-c.js', true); add('/d.js', true);
        fetch('/data.txt').then(r => r.text()).then(t => log.push('fetched ' + t));
        setTimeout(() => log.push('timer'), 100);
        setTimeout(() => { document.getElementById('log').textContent = log.join(', '); }, 1500);
    </script>"#;
    let script = |name: &'static str| (format!("/{name}.js"), format!("log.push('ran {name}');"));
    block_on(async {
        let mut routes = vec![
            ("/", 200, "text/html", PAGE.to_owned()),
            ("/data.txt", 200, "text/plain", String::from("data")),
        ];
        for name in ["slow-a", "b", "slow-c", "d"] {
            let (path, body) = script(name);
            routes.push((Box::leak(path.into_boxed_str()), 200, "text/javascript", body));
        }
        let (port, _) = serve(routes).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let text = text(&page);
        let log: Vec<&str> = text
            .lines()
            .find(|line| line.starts_with("async default"))
            .unwrap_or_else(|| panic!("no log in {text}"))
            .split(", ")
            .collect();
        let at = |entry: &str| {
            log.iter()
                .position(|logged| *logged == entry)
                .unwrap_or_else(|| panic!("{entry} missing from {log:?}"))
        };
        assert_eq!(log[0], "async default true", "{log:?}");
        assert!(
            at("ran b") < at("ran slow-a"),
            "async scripts run as they arrive: {log:?}"
        );
        assert!(
            at("ran slow-c") < at("ran d"),
            "async=false scripts keep their order: {log:?}"
        );
        assert!(
            at("load /b.js") == at("ran b") + 1,
            "load fires after the script runs: {log:?}"
        );
        assert!(
            at("fetched data") < at("ran slow-a"),
            "the page ran on while scripts loaded: {log:?}"
        );
        assert!(
            at("timer") < at("ran slow-a"),
            "timers ran while scripts loaded: {log:?}"
        );
    })
    .unwrap();
}

/// Loads `page`, served at 127.0.0.1, where `localhost:__PORT__` (the same
/// server) is another site. Returns the text and the script report.
fn load_with_another_site(page: &str, wait_for_every_site: bool) -> (String, perceo_runtime::ScriptReport) {
    let page = page.to_owned();
    block_on(async move {
        let routes = vec![
            ("/", 200, "text/html", page),
            ("/slow-own.txt", 200, "text/plain", String::from("own")),
            ("/slow-other.txt", 200, "text/plain", String::from("other")),
            ("/fast-other.txt", 200, "text/plain", String::from("fast")),
            ("/lib.js", 200, "text/javascript", String::from("window.lib = 1;")),
            (
                "/slow-reveal.js",
                200,
                "text/javascript",
                String::from("document.getElementById('t').append(' revealed');"),
            ),
        ];
        let (port, _) = serve(routes).await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let mut options = with_javascript();
        if let Some(javascript) = options.javascript.as_mut() {
            javascript.wait_for_every_site = wait_for_every_site;
        }
        let page = load(&client(), &url, &options).await.unwrap();
        (text(&page), page.scripts.clone().unwrap())
    })
    .unwrap()
}

/// A page with enough server text not to be an empty shell (30 words).
const FETCH_OTHER: &str = r#"<body><p>One two three four five six seven eight nine ten eleven twelve
    thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two
    twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty.</p>
    <p id=t>start</p><script>
    fetch('http://localhost:__PORT__/slow-other.txt').then(r => r.text())
        .then(t => document.getElementById('t').append(' ' + t));
</script>"#;

#[test]
fn the_page_does_not_wait_for_other_sites_that_have_not_changed_it() {
    let (text, report) = load_with_another_site(FETCH_OTHER, false);
    assert!(text.contains("start") && !text.contains("other"), "{text}");
    assert!(report.settled && report.elapsed_ms < 500.0, "{report:?}");
    assert_eq!(report.not_waited_for, 1, "{report:?}");
    // With every site waited for, the answer is in.
    let (text, report) = load_with_another_site(FETCH_OTHER, true);
    assert!(text.contains("start other"), "{text}");
    assert!(report.settled && report.elapsed_ms >= 500.0, "{report:?}");
}

#[test]
fn a_site_the_html_loads_scripts_from_is_one_of_the_pages_own() {
    let page = format!(r#"<script src="http://localhost:__PORT__/lib.js"></script>{FETCH_OTHER}"#);
    let (text, report) = load_with_another_site(&page, false);
    assert!(text.contains("start other"), "{text}");
    assert_eq!(report.not_waited_for, 0, "{report:?}");
}

#[test]
fn another_site_is_waited_for_once_it_has_changed_the_page() {
    // While the page waits for its own slow request, the other site's fast
    // answer arrives and changes the page; the other site's later, slow
    // request is then waited for.
    const PAGE: &str = r#"<body><p>One two three four five six seven eight nine ten eleven twelve
        thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two
        twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine.</p>
        <p id=t>start</p><script>
        const t = document.getElementById('t');
        fetch('http://localhost:__PORT__/fast-other.txt').then(r => r.text()).then(x => t.append(' ' + x));
        fetch('/slow-own.txt').then(r => r.text()).then(x => {
            t.append(' ' + x);
            return fetch('http://localhost:__PORT__/slow-other.txt');
        }).then(r => r.text()).then(x => t.append(' ' + x));
    </script>"#;
    let (text, report) = load_with_another_site(PAGE, false);
    assert!(text.contains("start fast own other"), "{text} {report:?}");
    assert_eq!(report.not_waited_for, 0, "{report:?}");
}

#[test]
fn a_page_that_took_its_content_down_waits_for_every_site() {
    // Hydration that empties the server's content and refills it from
    // another site's API: the page is still rendering, so it waits.
    // 91 words from the server, 31 left: more than a shell, less than half.
    let sixty = "word ".repeat(60);
    let page = FETCH_OTHER
        .replace("<body>", &format!("<body><p id=gone>{sixty}</p>"))
        .replace("<script>", "<script>document.getElementById('gone').remove();");
    let (text, report) = load_with_another_site(&page, false);
    assert!(text.contains("start other"), "{text} {report:?}");
    assert_eq!(report.not_waited_for, 0, "{report:?}");
    // An empty shell (no server text) waits for every site too.
    let shell = r#"<body><div id=t></div><script>
        fetch('http://localhost:__PORT__/slow-other.txt').then(r => r.text())
            .then(t => document.getElementById('t').append('content from ' + t));
    </script>"#;
    let (text, _) = load_with_another_site(shell, false);
    assert!(text.contains("content from other"), "{text}");
}

#[test]
fn a_script_from_another_site_is_waited_for_while_young() {
    // A consent tool or an ad library on another site can be what reveals
    // the page: a script that arrives within 2 s runs; one that never
    // arrives holds the page 2 s at most.
    let insert = |path: &str| {
        FETCH_OTHER.replace(
            "<script>",
            &format!(
                "<script>const s = document.createElement('script'); \
                 s.src = 'http://localhost:__PORT__{path}'; document.head.append(s);"
            ),
        )
    };
    let (text, report) = load_with_another_site(&insert("/slow-reveal.js"), false);
    assert!(text.contains("revealed"), "{text} {report:?}");
    let (_, report) = load_with_another_site(&insert("/never"), false);
    assert!(report.settled, "{report:?}");
    assert!((1_900.0..4_000.0).contains(&report.elapsed_ms), "{report:?}");
    assert_eq!(report.not_waited_for, 1, "{report:?}");
}

#[test]
fn import_maps_name_modules_and_scripts_can_sit_in_their_own_address() {
    const PAGE: &str = r##"<body><p id=out></p>
        <script type="importmap">{"imports": {"#entry": "/entry.js", "lib/": "/lib/"}}</script>
        <script src="data:text/javascript,document.getElementById('out').append('plain%20')"></script>
        <script src="data:text/javascript;base64,ZG9jdW1lbnQuZ2V0RWxlbWVudEJ5SWQoJ291dCcpLmFwcGVuZCgnYmFzZTY0ICcp"></script>
        <script type="module">import "#entry"; const { b } = await import("lib/b.js"); document.getElementById("out").append(b);</script>
        <script>const s = document.createElement("script");
            s.src = "data:text/javascript,document.getElementById('out').dataset.late = document.currentScript.id";
            s.id = "late"; document.body.append(s);</script>"##;
    block_on(async {
        let javascript = "text/javascript";
        let (port, _) = serve(vec![
            ("/", 200, "text/html", PAGE.to_owned()),
            (
                "/entry.js",
                200,
                javascript,
                String::from("document.getElementById('out').append('entry ');"),
            ),
            ("/lib/b.js", 200, javascript, String::from("export const b = 'mapped';")),
        ])
        .await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let report = page.scripts.clone().unwrap();
        assert_eq!(report.scripts_failed, 0, "{report:?}");
        assert!(text(&page).contains("plain base64 entry mapped"), "{}", text(&page));
        let late = page
            .document
            .descendants(page.document.root())
            .find_map(|id| page.document.attribute(id, "data-late"));
        assert_eq!(late, Some("late"));
    })
    .unwrap();
}

/// Documentation sites built with Angular put `<base href="/">` on every page
/// and ask for their content by a relative address.
#[test]
fn a_page_with_a_base_loads_its_content_from_there() {
    block_on(async {
        let (port, seen) = serve(vec![
            (
                "/guide/overview",
                200,
                "text/html",
                String::from(
                    "<!doctype html><base href='/'><title>Docs</title><main>Loading</main>\
                     <script>\
                     const show = (text) => { const p = document.createElement('p'); p.textContent = text; document.querySelector('main').append(p); };\
                     fetch('generated/overview.json').then((r) => r.json()).then((d) => show(d.text)).catch(() => show('fetch failed'));\
                     const s = document.createElement('script'); s.src = document.baseURI + 'late.js'; document.head.append(s);\
                     import('./chunk.js').then((m) => show(m.text), () => show('import failed'));\
                     </script>\
                     <script type=module>import { text } from './chunk.js'; show('inline module: ' + text); show(new URL(import.meta.url).pathname);</script>",
                ),
            ),
            ("/generated/overview.json", 200, "application/json", String::from("{\"text\":\"Observables are lazy.\"}")),
            ("/late.js", 200, "text/javascript", String::from("show('late script ran')")),
            ("/chunk.js", 200, "text/javascript", String::from("export const text = 'chunk loaded';")),
        ])
        .await;
        let url = Url::parse(&format!("http://127.0.0.1:{port}/guide/overview")).unwrap();
        let page = load(&client(), &url, &with_javascript()).await.unwrap();
        let printed = text(&page);
        for expected in ["Observables are lazy.", "late script ran", "chunk loaded", "inline module: chunk loaded"] {
            assert!(printed.contains(expected), "{expected}: {printed}\n{:?}", seen.lock().unwrap());
        }
        assert!(
            !seen.lock().unwrap().iter().any(|path| path.starts_with("/guide/") && path != "/guide/overview"),
            "{:?}",
            seen.lock().unwrap()
        );
    })
    .unwrap();
}
