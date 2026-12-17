//! Running a page's JavaScript: script loading, the event loop on the
//! virtual clock, and the ready detector.
//!
//! The document is parsed whole before any script runs (the parser does not
//! stream yet), so scripts see the complete tree, as a `defer` script would.
//! The order is otherwise the HTML Standard's:
//!
//! 1. classic scripts without `defer`, in document order (`async` ones too,
//!    after their fetch, instead of whenever they arrive);
//! 2. `readyState` becomes `interactive`;
//! 3. `defer` classic scripts and module scripts, in document order;
//! 4. `DOMContentLoaded`, then `readyState` `complete` and `load`;
//! 5. the event loop: scripts that scripts inserted, `import()`, `fetch` and
//!    `XMLHttpRequest`, and timers, until the page is ready.
//!
//! **Ready** means: no script or module is loading and no request younger
//! than [`ScriptOptions::long_request`] is in flight; no one-shot timer is
//! due within [`ScriptOptions::horizon_ms`] of virtual time of now and of
//! the last change to the document (so `setTimeout(render, 3000)` runs, and
//! a polling chain that changes nothing ends); and any repeating timer
//! (interval, animation frame) has run for [`ScriptOptions::quiet_ms`]
//! without the document changing. When nothing
//! is in flight the clock jumps to the next timer instead of waiting for it.
//! While requests are in flight it follows real time, so a page's own
//! timeouts around its requests still behave. Hard limits on wall time,
//! virtual time and timer runs end the wait whatever the page does, and the
//! report says what was still pending.
//!
//! Scripts are fetched as `ResourceKind::Script` and requests as
//! `ResourceKind::Fetch`, so the client's resource policy (tracker blocking,
//! private addresses) applies to everything a page asks for. A request's
//! method, headers and body are the script's, less the headers the Fetch
//! Standard forbids scripts to set.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_dom::{Document, Namespace, NodeId, NodeKind};
use perceo_js::{EventTarget, HostRequest, HostResponse, ImportRequest, Key, Page, PageOptions, ReadyState, TimerKind};
use perceo_net::{Client, PageRequest, ResourceKind, Url};
use tokio::task::JoinSet;

/// How a page's scripts run.
#[derive(Debug, Clone)]
pub struct ScriptOptions {
    /// Wall-clock time the whole script phase may take.
    pub budget: Duration,
    /// Virtual time after which no more timers run.
    pub virtual_limit_ms: f64,
    /// A one-shot timer due further ahead than this does not keep the page busy.
    pub horizon_ms: f64,
    /// Repeating timers stop keeping the page busy after this much virtual
    /// time without a change to the document.
    pub quiet_ms: f64,
    /// At most this many scripts and modules are fetched.
    pub max_scripts: usize,
    /// At most this many timer callbacks run.
    pub max_timer_runs: u32,
    /// A request in flight longer than this no longer keeps the page busy:
    /// it is a long-poll, a stream or a beacon. Its answer is still
    /// delivered if it arrives while the page runs.
    pub long_request: Duration,
    /// Wait for requests and script-inserted scripts to every site, as long
    /// as for the page's own. When false (the default), the page's own sites
    /// are the document's and those of the scripts in its HTML, and:
    /// * a request to another site is waited for only once that site's
    ///   answers or scripts have changed the document (trackers, beacons
    ///   and ad calls do not hold the page up);
    /// * a script-inserted script from another site is waited for while it
    ///   is young ([`ScriptOptions::long_request`]), one from the page's own
    ///   sites until it arrives;
    /// * a page whose document holds less than half the words its server
    ///   sent, or fewer than 30, is still rendering and waits for every site.
    pub wait_for_every_site: bool,
    /// What `navigator.userAgent` reports; should match the request header.
    pub user_agent: String,
}

impl Default for ScriptOptions {
    fn default() -> Self {
        Self {
            budget: Duration::from_secs(8),
            virtual_limit_ms: 10_000.0,
            horizon_ms: 5_000.0,
            quiet_ms: 1_000.0,
            max_scripts: 300,
            max_timer_runs: 2_000,
            long_request: Duration::from_secs(2),
            wait_for_every_site: false,
            user_agent: String::new(),
        }
    }
}

/// What running the scripts did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptReport {
    /// Classic scripts that ran to completion.
    pub scripts_run: u32,
    /// Module graphs that ran to completion (entry modules and `import()`).
    pub modules_run: u32,
    /// Scripts and modules that could not be fetched, failed to compile, or threw.
    pub scripts_failed: u32,
    /// `fetch` and `XMLHttpRequest` requests the page made.
    pub requests: u32,
    /// Timer callbacks that ran.
    pub timers_run: u32,
    /// The page's clock when the phase ended, in virtual milliseconds.
    pub virtual_ms: f64,
    /// Wall-clock milliseconds the phase took.
    pub elapsed_ms: f64,
    /// True if the page became ready; false if a limit ended the wait.
    pub settled: bool,
    /// What the page was still waiting for when a limit ended the wait.
    pub pending: Option<String>,
    /// The first uncaught errors, for diagnosis.
    pub errors: Vec<String>,
    /// The first lines scripts wrote with `console.error` or `console.warn`.
    pub console: Vec<String>,
    /// How many times scripts changed the document.
    pub mutations: u64,
    /// The first requests the page's scripts made (`fetch`, XHR), with
    /// their timing and effect: what the page waited for.
    pub traces: Vec<RequestTrace>,
    /// Wall milliseconds the page was blocked fetching the document's
    /// scripts and module graphs (script-inserted scripts load in the
    /// background and are not counted).
    pub script_fetch_ms: f64,
    /// The first scripts and modules fetched: address, wall milliseconds the
    /// fetch took (`None`: not done when the wait for it ended), and whether
    /// it arrived.
    pub script_fetches: Vec<(String, Option<f64>, bool)>,
    /// Wall milliseconds spent waiting with work from the page's own sites in flight.
    pub waiting_own_sites_ms: f64,
    /// Wall milliseconds spent waiting only for other sites (ones whose
    /// answers changed the document, or every site with
    /// [`ScriptOptions::wait_for_every_site`]).
    pub waiting_other_sites_ms: f64,
    /// Requests and scripts to other sites the page did not wait for.
    pub not_waited_for: u32,
    /// Words in the document the server sent (outside scripts and styles).
    pub server_words: usize,
    /// Words in the document when the page was found still rendering, if
    /// it was: from then on it waited for every site.
    pub still_rendering_words: Option<usize>,
}

/// One request a page's scripts made, for diagnosing what a page waits for.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestTrace {
    /// The address.
    pub url: String,
    /// True if it went to another site than the document's (see [`same_site`]).
    pub third_party: bool,
    /// Wall milliseconds after the scripts started when it was sent.
    pub sent_ms: f64,
    /// When its answer (or failure) was handed to the page; `None` if it
    /// was still in flight when the page stopped waiting.
    pub answered_ms: Option<f64>,
    /// True if handing the answer to the page changed the document (the
    /// promise reactions that followed it included).
    pub changed_document: bool,
}

/// At most this many requests are traced per page.
const MAX_TRACES: usize = 200;

/// At most this many errors are kept in the report.
const MAX_REPORTED_ERRORS: usize = 20;

/// Why the scripts could not run at all.
#[derive(Debug, thiserror::Error)]
#[error("cannot start JavaScript: {0}")]
pub struct ScriptError(#[from] perceo_js::JsError);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Classic,
    Module,
    /// Not run: it says what the page's modules call the files they import.
    ImportMap,
}

/// A `<script>` element the engine will run.
#[derive(Debug, Clone)]
struct Script {
    element: NodeId,
    kind: Kind,
    src: Option<Url>,
    defer: bool,
    text: String,
}

/// Script `type` values that mean classic JavaScript (the HTML Standard's
/// list of JavaScript MIME type essences).
const JAVASCRIPT_TYPES: [&str; 16] = [
    "application/ecmascript",
    "application/javascript",
    "application/x-ecmascript",
    "application/x-javascript",
    "text/ecmascript",
    "text/javascript",
    "text/javascript1.0",
    "text/javascript1.1",
    "text/javascript1.2",
    "text/javascript1.3",
    "text/javascript1.4",
    "text/javascript1.5",
    "text/jscript",
    "text/livescript",
    "text/x-ecmascript",
    "text/x-javascript",
];

/// What kind of script `element` is, or `None` if the engine ignores it (a
/// data block, a `nomodule` fallback).
fn script_kind(document: &Document, element: NodeId) -> Option<Kind> {
    let kind = match document.attribute(element, "type").map(str::trim) {
        None | Some("") => Kind::Classic,
        Some(given) => {
            let essence = given.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            if essence == "module" {
                Kind::Module
            } else if essence == "importmap" {
                Kind::ImportMap
            } else if JAVASCRIPT_TYPES.contains(&essence.as_str()) {
                Kind::Classic
            } else {
                return None;
            }
        }
    };
    if kind == Kind::Classic && document.attribute(element, "nomodule").is_some() {
        return None;
    }
    Some(kind)
}

fn script_of(document: &Document, element: NodeId, base: &Url) -> Option<Script> {
    let kind = script_kind(document, element)?;
    let src = document
        .attribute(element, "src")
        .map(str::trim)
        .filter(|src| !src.is_empty())
        .and_then(|src| base.join(src).ok());
    let defer = match kind {
        // A module is deferred unless async; an inline module too.
        Kind::Module => document.attribute(element, "async").is_none(),
        Kind::Classic => {
            src.is_some()
                && document.attribute(element, "defer").is_some()
                && document.attribute(element, "async").is_none()
        }
        Kind::ImportMap => false,
    };
    let text = if src.is_none() {
        document.text_content(element)
    } else {
        String::new()
    };
    Some(Script {
        element,
        kind,
        src,
        defer,
        text,
    })
}

/// True if `id` is inside a `<template>`: its content is inert.
fn in_template(document: &Document, id: NodeId) -> bool {
    let mut current = document.parent(id);
    while let Some(parent) = current {
        if document.tag(parent) == Some("template") {
            return true;
        }
        current = document.parent(parent);
    }
    false
}

/// The scripts of a parsed document, in document order.
fn collect(document: &Document, base: &Url) -> Vec<Script> {
    document
        .descendants(document.root())
        .filter(|id| document.tag(*id) == Some("script") && document.namespace(*id) == Some(Namespace::Html))
        .filter(|id| !in_template(document, *id))
        .filter_map(|id| script_of(document, id, base))
        .collect()
}

/// True if `document` has a script that a browser would run (data blocks,
/// import maps and `nomodule` fallbacks do not count).
pub fn has_scripts(document: &Document) -> bool {
    document
        .descendants(document.root())
        .filter(|id| document.tag(*id) == Some("script") && document.namespace(*id) == Some(Namespace::Html))
        .filter(|id| !in_template(document, *id))
        .any(|id| matches!(script_kind(document, id), Some(Kind::Classic | Kind::Module)))
}

/// True if `a` and `b` are the same site: the same scheme and registrable
/// domain (eTLD+1, from the Public Suffix List), or the same host when it
/// has none (an IP address, `localhost`).
pub fn same_site(a: &Url, b: &Url) -> bool {
    site_of(a).is_some() && site_of(a) == site_of(b)
}

/// The site of `url` as text (`https://example.co.uk`), or `None` for an
/// address with no host (`data:`, `blob:`).
fn site_of(url: &Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let registrable = match url.host()? {
        url::Host::Domain(_) => psl::domain_str(&host).map(str::to_owned),
        url::Host::Ipv4(_) | url::Host::Ipv6(_) => None,
    };
    Some(format!("{}://{}", url.scheme(), registrable.unwrap_or(host)))
}

/// A page whose document holds less than this share of the words its
/// server sent is still rendering: it has taken its content down to put it
/// back. The same share the MCP fallback rule uses (fixed, not tuned).
const MID_RENDER_SHARE: f64 = 0.5;

/// A document with fewer words than this is an empty shell still rendering
/// (the MCP server's threshold for an empty shell).
const SHELL_WORDS: usize = 30;

/// The number of words in the document's text, outside scripts, styles,
/// templates and `noscript`: a cheap measure of how much content it holds.
fn document_words(document: &Document) -> usize {
    let mut words = 0;
    let mut stack = vec![document.root()];
    while let Some(id) = stack.pop() {
        match document.kind(id) {
            Ok(NodeKind::Element("script" | "style" | "template" | "noscript")) => continue,
            Ok(NodeKind::Text(text)) => words += text.split_whitespace().count(),
            _ => {}
        }
        stack.extend(document.children(id));
    }
    words
}

/// The text of a script or module.
async fn fetch_source(client: Arc<Client>, url: Url) -> Result<String, String> {
    if url.scheme() == "data" {
        return data_source(&url);
    }
    match client.fetch(&url, ResourceKind::Script).await {
        Ok(response) if response.is_success() => Ok(String::from_utf8_lossy(&response.body).into_owned()),
        Ok(response) => Err(format!("{url} answered HTTP {}", response.status)),
        Err(err) => Err(format!("{url}: {err}")),
    }
}

/// The text of a script held in its own address (`data:text/javascript,...`).
fn data_source(url: &Url) -> Result<String, String> {
    let decoded = data_url::DataUrl::process(url.as_str())
        .map_err(|err| format!("{err:?}"))
        .and_then(|data| data.decode_to_vec().map_err(|err| format!("{err:?}")));
    match decoded {
        Ok((body, _)) => Ok(String::from_utf8_lossy(&body).into_owned()),
        Err(err) => Err(format!("a script's data: address cannot be read: {err}")),
    }
}

/// The answer to a page's request, by the request's id.
type Answer = (u32, Result<HostResponse, String>);

/// The next request answer or script fetch to finish; `Nothing` if neither
/// set has anything in flight.
async fn next_arrival(requests: &mut JoinSet<Answer>, scripts: &mut JoinSet<Loaded>) -> Arrival {
    tokio::select! {
        Some(Ok(answer)) = requests.join_next(), if !requests.is_empty() => Arrival::Answer(answer),
        Some(Ok(loaded)) = scripts.join_next(), if !scripts.is_empty() => Arrival::Script(loaded),
        else => Arrival::Nothing,
    }
}

async fn answer(client: Arc<Client>, request: HostRequest) -> Answer {
    let id = request.id;
    let result = match Url::parse(&request.url) {
        Err(err) => Err(format!("{}: {err}", request.url)),
        Ok(url) => {
            let head = request.method == "HEAD";
            let page_request = PageRequest {
                method: request.method,
                headers: request.headers,
                body: request.body.map(String::into_bytes),
            };
            match client.fetch_request(&url, ResourceKind::Fetch, &page_request).await {
                Ok(response) => Ok(HostResponse {
                    url: response.url.to_string(),
                    status: response.status,
                    headers: response
                        .headers
                        .iter()
                        .map(|(name, value)| {
                            (
                                name.as_str().to_owned(),
                                String::from_utf8_lossy(value.as_bytes()).into_owned(),
                            )
                        })
                        .collect(),
                    body: if head { Vec::new() } else { response.body },
                }),
                Err(err) => Err(err.to_string()),
            }
        }
    };
    (id, result)
}

/// Runs the scripts of `document`, loaded from `url` through `client`, and
/// returns the document as they left it.
///
/// # Errors
///
/// Fails only if the JavaScript engine cannot start; a page whose scripts
/// fail still yields its document, with the failures in the report.
pub async fn run(
    client: &Arc<Client>,
    document: Document,
    url: &Url,
    base: &Url,
    options: &ScriptOptions,
) -> Result<(Document, ScriptReport), ScriptError> {
    Ok(start(client, document, url, base, options).await?.finish())
}

/// Runs the scripts of `document` until the page is ready, and keeps the
/// page alive: an agent can then fire events at it ([`LivePage::dispatch`])
/// and let it run again ([`LivePage::settle`]).
///
/// # Errors
///
/// Fails only if the JavaScript engine cannot start.
pub async fn start(
    client: &Arc<Client>,
    document: Document,
    url: &Url,
    base: &Url,
    options: &ScriptOptions,
) -> Result<LivePage, ScriptError> {
    perceo_js::initialize();
    let started = Instant::now();
    let scripts = collect(&document, base);
    let server_words = document_words(&document);
    // The page's own sites: the document's, and those its HTML loads scripts
    // from (a publisher's CDN is often a site of its own).
    let own_sites: HashSet<String> = std::iter::once(url)
        .chain(scripts.iter().filter_map(|script| script.src.as_ref()))
        .filter_map(site_of)
        .collect();
    let time_origin_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
    let page = Page::new(
        document,
        url.clone(),
        PageOptions {
            user_agent: options.user_agent.clone(),
            time_origin_ms,
        },
    )?;
    let mut driver = Driver {
        page,
        client: Arc::clone(client),
        document_url: url.clone(),
        base: base.clone(),
        options: options.clone(),
        deadline: started + options.budget,
        in_flight: JoinSet::new(),
        request_started: HashMap::new(),
        fetched_scripts: 0,
        inline_modules: 0,
        report: ScriptReport {
            server_words,
            ..ScriptReport::default()
        },
        started,
        traced: HashMap::new(),
        own_sites,
        changed_sites: HashSet::new(),
        server_words,
        every_site: options.wait_for_every_site,
        script_loads: JoinSet::new(),
        loading: HashMap::new(),
        in_order: VecDeque::new(),
        next_load: 0,
        timers_from: (0.0, 0),
    };
    // A script in an endless loop never yields to this thread's timers, so
    // a watchdog thread stops it when the budget runs out.
    let watchdog = Watchdog::start(driver.page.interrupter(), options.budget);
    driver.run_document_scripts(scripts).await;
    let settled = driver.event_loop().await;
    let settled = watched(settled, watchdog.finish(), options.budget);
    Ok(LivePage {
        driver,
        active: started.elapsed(),
        settled,
    })
}

/// Says that the watchdog stopped a script, when it did.
fn watched(settled: Result<(), String>, interrupted: bool, budget: Duration) -> Result<(), String> {
    match settled {
        Err(pending) if interrupted => Err(format!("a script was stopped after running {budget:?}; {pending}")),
        other => other,
    }
}

/// A page whose scripts have run, kept alive for more events. Not `Send`:
/// it stays on the thread that created it.
pub struct LivePage {
    driver: Driver,
    /// Wall time spent running the page so far (loading and every settle).
    active: Duration,
    /// How the last run ended: ready, or what was pending when a limit hit.
    settled: Result<(), String>,
}

impl std::fmt::Debug for LivePage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePage")
            .field("url", &self.driver.document_url.as_str())
            .field("settled", &self.settled)
            .finish_non_exhaustive()
    }
}

impl LivePage {
    /// What the scripts have done so far.
    pub fn report(&self) -> ScriptReport {
        let page = &self.driver.page;
        let mut report = self.driver.report.clone();
        report.settled = self.settled.is_ok();
        report.pending = self.settled.clone().err();
        report.virtual_ms = page.clock_ms();
        report.mutations = page.mutations();
        report.errors = page.errors().into_iter().take(MAX_REPORTED_ERRORS).collect();
        report.console = page
            .console()
            .into_iter()
            .filter(|message| matches!(message.level, "error" | "warn"))
            .take(MAX_REPORTED_ERRORS)
            .map(|message| format!("{}: {}", message.level, message.text))
            .collect();
        report.elapsed_ms = self.active.as_secs_f64() * 1000.0;
        report
    }

    /// The document as scripts have left it so far.
    pub fn document(&self) -> std::cell::Ref<'_, Document> {
        self.driver.page.document()
    }

    /// Dispatches an event at `target` and runs the microtasks after it.
    /// Returns false if a listener cancelled it (`preventDefault`).
    pub fn dispatch(&mut self, target: NodeId, kind: &str, bubbles: bool, cancelable: bool) -> bool {
        self.driver
            .page
            .fire_event(EventTarget::Node(target), kind, bubbles, cancelable)
    }

    /// Dispatches a keyboard event at `target`, as [`LivePage::dispatch`] does other events.
    pub fn dispatch_key(&mut self, target: NodeId, kind: &str, key: &Key) -> bool {
        self.driver.page.fire_key_event(target, kind, key)
    }

    /// Changes the document from the host (see [`Page::edit_document`]).
    pub fn edit_document<R>(&mut self, edit: impl FnOnce(&mut Document) -> R) -> R {
        self.driver.page.edit_document(edit)
    }

    /// The address a script asked to navigate to since the last call, if any.
    pub fn take_navigation_request(&mut self) -> Option<String> {
        self.driver.page.take_navigation_request()
    }

    /// Runs the page until it is ready again, with a fresh budget, after
    /// the host fired events at it. Returns what was pending if a limit
    /// ended the wait.
    pub async fn settle(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let budget = self.driver.options.budget;
        self.driver.deadline = started + budget;
        let watchdog = Watchdog::start(self.driver.page.interrupter(), budget);
        let settled = self.driver.event_loop().await;
        self.settled = watched(settled, watchdog.finish(), budget);
        self.active += started.elapsed();
        self.settled.clone()
    }

    /// Runs the page for `time` in real time, ready or not: its timers run
    /// when they are due and answers are delivered as they arrive. Unlike
    /// [`LivePage::settle`] it skips no idle time, because what is waited
    /// for may depend on a server.
    pub async fn run_for(&mut self, time: Duration) {
        let started = Instant::now();
        let clock = self.driver.page.clock_ms();
        let timers = self.driver.report.timers_run;
        let budget = self.driver.options.budget;
        self.driver.deadline = started + budget;
        let watchdog = Watchdog::start(self.driver.page.interrupter(), budget);
        self.driver.run_until(started + time).await;
        watchdog.finish();
        // The time waited is on top of what the page may use by itself, or
        // a page waited for would have no timers left for the next action.
        self.driver.timers_from.0 += self.driver.page.clock_ms() - clock;
        self.driver.timers_from.1 += self.driver.report.timers_run - timers;
        self.active += started.elapsed();
    }

    /// Gives the page's timers their whole allowance again
    /// ([`ScriptOptions::virtual_limit_ms`], [`ScriptOptions::max_timer_runs`]),
    /// to react to an action: one with a repeating timer may have used it up
    /// while it loaded.
    pub fn renew_timers(&mut self) {
        self.driver.timers_from = (self.driver.page.clock_ms(), self.driver.report.timers_run);
    }

    /// Ends the page and returns its document and what its scripts did.
    pub fn finish(self) -> (Document, ScriptReport) {
        let report = self.report();
        let Self { driver, .. } = self;
        // Requests still in flight are dropped with the set.
        drop(driver.in_flight);
        (driver.page.into_document(), report)
    }
}

/// A thread that stops the page's JavaScript if the script phase outlives
/// its budget.
struct Watchdog {
    finished: std::sync::mpsc::Sender<()>,
    thread: std::thread::JoinHandle<bool>,
}

impl Watchdog {
    fn start(interrupter: perceo_js::Interrupter, budget: Duration) -> Self {
        let (finished, wait) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || match wait.recv_timeout(budget) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => interrupter.interrupt(),
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
        });
        Self { finished, thread }
    }

    /// Ends the watch; true if the watchdog had to stop a script.
    fn finish(self) -> bool {
        let _ = self.finished.send(());
        self.thread.join().unwrap_or(false)
    }
}

struct Driver {
    page: Page,
    client: Arc<Client>,
    document_url: Url,
    /// What relative script addresses resolve against (`<base href>`).
    base: Url,
    options: ScriptOptions,
    deadline: Instant,
    /// Page requests (`fetch`, XHR) being fetched.
    in_flight: JoinSet<Answer>,
    /// When each request in flight was started, and its site, by id.
    request_started: HashMap<u32, (Instant, Option<String>)>,
    fetched_scripts: usize,
    inline_modules: u32,
    report: ScriptReport,
    /// When the scripts started: the origin of the traces' times.
    started: Instant,
    /// The index in `report.traces` of each traced request, by id.
    traced: HashMap<u32, usize>,
    /// The sites the page always waits for (see [`ScriptOptions::wait_for_every_site`]).
    own_sites: HashSet<String>,
    /// Other sites one of whose answers or scripts changed the document:
    /// the page waits for them from then on.
    changed_sites: HashSet<String>,
    /// The words in the document the server sent.
    server_words: usize,
    /// The page waits for every site: asked for, or the page was found
    /// still rendering ([`Driver::still_rendering`]).
    every_site: bool,
    /// Script-inserted classic scripts being fetched, in the background.
    script_loads: JoinSet<Loaded>,
    /// Script-inserted classic scripts not yet run, by load number.
    loading: HashMap<u64, Loading>,
    /// The load numbers of the scripts that run in insertion order.
    in_order: VecDeque<u64>,
    next_load: u64,
    /// The page clock and the number of timer callbacks run that the limits
    /// on timers are counted from: the load, or the last action that renewed them.
    timers_from: (f64, u32),
}

/// A script-inserted classic script on its way.
struct Loading {
    script: Script,
    url: Url,
    /// Runs in insertion order (HTML: neither `async` nor "force async").
    in_order: bool,
    /// When its fetch started.
    started: Instant,
    /// The source, once the fetch has finished.
    source: Option<Result<String, String>>,
}

/// A finished fetch of a script-inserted script: its load number, the
/// source, and the wall milliseconds the fetch took.
type Loaded = (u64, Result<String, String>, f64);

/// What arrived while the page waited.
enum Arrival {
    Answer(Answer),
    Script(Loaded),
    Nothing,
}

impl Driver {
    fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Fetches script sources concurrently, within the budget. Each result
    /// is in the order of `urls`; one past the script cap is an error.
    async fn fetch_sources(&mut self, urls: &[Url]) -> Vec<Result<String, String>> {
        let mut results: Vec<Option<Result<String, String>>> = vec![None; urls.len()];
        let mut set = JoinSet::new();
        for (index, url) in urls.iter().enumerate() {
            if self.fetched_scripts >= self.options.max_scripts {
                results[index] = Some(Err(format!("{url}: more than {} scripts", self.options.max_scripts)));
                continue;
            }
            self.fetched_scripts += 1;
            let client = Arc::clone(&self.client);
            let url = url.clone();
            set.spawn(async move {
                let started = Instant::now();
                let source = fetch_source(client, url).await;
                (index, source, started.elapsed().as_secs_f64() * 1000.0)
            });
        }
        let mut took: Vec<Option<f64>> = vec![None; urls.len()];
        let collect = async {
            while let Some(finished) = set.join_next().await {
                if let Ok((index, result, milliseconds)) = finished {
                    results[index] = Some(result);
                    took[index] = Some(milliseconds);
                }
            }
        };
        let fetching = Instant::now();
        let _ = tokio::time::timeout(self.remaining(), collect).await;
        self.report.script_fetch_ms += fetching.elapsed().as_secs_f64() * 1000.0;
        for (index, url) in urls.iter().enumerate() {
            if self.report.script_fetches.len() < MAX_TRACES {
                let arrived = matches!(results[index], Some(Ok(_)));
                self.report.script_fetches.push((url.to_string(), took[index], arrived));
            }
        }
        results
            .into_iter()
            .zip(urls)
            .map(|(result, url)| result.unwrap_or_else(|| Err(format!("{url}: not fetched within the budget"))))
            .collect()
    }

    fn run_classic(&mut self, script: &Script, source: Result<String, String>) {
        let name = script.src.as_ref().unwrap_or(&self.document_url).to_string();
        let outcome = source.and_then(|source| self.page.run_script(&source, &name, Some(script.element)));
        match outcome {
            Ok(()) => self.report.scripts_run += 1,
            Err(_) => self.report.scripts_failed += 1,
        }
    }

    /// Loads a module graph whose entry is `url` (with `source` already in
    /// hand for an inline module): every module it imports, directly or not,
    /// is fetched and compiled, one level of the graph at a time.
    async fn load_graph(&mut self, url: &str, source: Option<String>) -> Result<(), String> {
        let mut level: Vec<String> = match source {
            Some(source) => self.page.compile_module(url, &source)?,
            None => vec![url.to_owned()],
        };
        let mut seen: HashSet<String> = level.iter().cloned().collect();
        seen.insert(url.to_owned());
        while !level.is_empty() {
            let missing: Vec<Url> = level
                .iter()
                .filter(|url| !self.page.has_module(url))
                .map(|url| Url::parse(url).map_err(|err| format!("{url}: {err}")))
                .collect::<Result<_, _>>()?;
            let mut sources = self.fetch_sources(&missing).await.into_iter();
            let mut next = Vec::new();
            for module in &level {
                // A module compiled before (by this graph or another) answers
                // with its imports and ignores the source.
                let source = if self.page.has_module(module) {
                    String::new()
                } else {
                    sources
                        .next()
                        .unwrap_or_else(|| Err(format!("{module}: not fetched")))?
                };
                for import in self.page.compile_module(module, &source)? {
                    if seen.insert(import.clone()) {
                        next.push(import);
                    }
                }
            }
            level = next;
        }
        Ok(())
    }

    async fn run_module_script(&mut self, script: &Script) {
        let (url, source) = match &script.src {
            Some(src) => (src.to_string(), None),
            None => {
                self.inline_modules += 1;
                let mut key = self.document_url.clone();
                key.set_fragment(Some(&format!("perceo-inline-module-{}", self.inline_modules)));
                (key.to_string(), Some(script.text.clone()))
            }
        };
        let outcome = match self.load_graph(&url, source).await {
            Ok(()) => self.page.run_module(&url),
            Err(message) => Err(message),
        };
        match outcome {
            Ok(()) => self.report.modules_run += 1,
            Err(_) => self.report.scripts_failed += 1,
        }
    }

    /// Adds an import map to the page. Only an inline one counts (HTML:
    /// `src` on an import map is an error).
    fn add_import_map(&mut self, script: &Script) {
        let added = match script.src {
            None => self.page.add_import_map(&script.text, &self.base),
            Some(_) => Err(String::from("an import map must be inline")),
        };
        if added.is_err() {
            self.report.scripts_failed += 1;
        }
    }

    async fn run_document_scripts(&mut self, scripts: Vec<Script>) {
        for script in scripts.iter().filter(|script| script.kind == Kind::ImportMap) {
            self.add_import_map(script);
        }
        // Fetch every external classic script at once, as a preload scanner would.
        let classic: Vec<&Script> = scripts.iter().filter(|script| script.kind == Kind::Classic).collect();
        let urls: Vec<Url> = classic.iter().filter_map(|script| script.src.clone()).collect();
        let mut sources = self.fetch_sources(&urls).await.into_iter();
        let mut fetched: Vec<(NodeId, Result<String, String>)> = Vec::new();
        for script in &classic {
            if script.src.is_some() {
                if let Some(source) = sources.next() {
                    fetched.push((script.element, source));
                }
            }
        }
        let source_of = |script: &Script, fetched: &mut Vec<(NodeId, Result<String, String>)>| {
            if script.src.is_none() {
                return Ok(script.text.clone());
            }
            let at = fetched.iter().position(|(element, _)| *element == script.element);
            at.map_or_else(|| Err(String::from("not fetched")), |at| fetched.swap_remove(at).1)
        };

        for script in scripts
            .iter()
            .filter(|script| script.kind == Kind::Classic && !script.defer)
        {
            let source = source_of(script, &mut fetched);
            self.run_classic(script, source);
        }
        self.page.set_ready_state(ReadyState::Interactive);
        for script in scripts
            .iter()
            .filter(|script| script.defer || script.kind == Kind::Module)
        {
            if Instant::now() >= self.deadline {
                break;
            }
            match script.kind {
                Kind::Classic => {
                    let source = source_of(script, &mut fetched);
                    self.run_classic(script, source);
                }
                Kind::Module => self.run_module_script(script).await,
                Kind::ImportMap => {}
            }
        }
        self.page
            .fire_event(EventTarget::Document, "DOMContentLoaded", true, false);
        self.page.set_ready_state(ReadyState::Complete);
        self.page.fire_event(EventTarget::Window, "load", false, false);
    }

    /// Starts the scripts that scripts inserted into the document. An
    /// inline script runs now; a module graph loads and runs now; an
    /// external classic script is fetched in the background while the page
    /// goes on, and runs when it arrives ([`Driver::script_arrived`]).
    async fn run_inserted_scripts(&mut self) {
        loop {
            let inserted = self.page.take_inserted_scripts();
            if inserted.is_empty() {
                return;
            }
            let base = self.base.clone();
            let scripts: Vec<Script> = {
                let document = self.page.document();
                inserted
                    .iter()
                    .filter_map(|element| script_of(&document, *element, &base))
                    .collect()
            };
            for script in scripts {
                if Instant::now() >= self.deadline {
                    return;
                }
                match (script.kind, script.src.clone()) {
                    (Kind::Module, _) => self.run_module_script(&script).await,
                    (Kind::ImportMap, _) => self.add_import_map(&script),
                    (Kind::Classic, None) => {
                        let source = Ok(script.text.clone());
                        self.run_classic(&script, source);
                    }
                    (Kind::Classic, Some(url)) => self.load_inserted(script, url),
                }
            }
        }
    }

    /// Starts fetching a script-inserted external classic script.
    fn load_inserted(&mut self, script: Script, url: Url) {
        if self.fetched_scripts >= self.options.max_scripts {
            let element = script.element;
            self.run_classic(
                &script,
                Err(format!("{url}: over the cap of {} scripts", self.options.max_scripts)),
            );
            self.page.fire_event(EventTarget::Node(element), "error", false, false);
            return;
        }
        self.fetched_scripts += 1;
        let number = self.next_load;
        self.next_load += 1;
        let in_order = !self.page.script_is_async(script.element);
        if in_order {
            self.in_order.push_back(number);
        }
        let client = Arc::clone(&self.client);
        let fetch_url = url.clone();
        self.script_loads.spawn(async move {
            let started = Instant::now();
            let source = fetch_source(client, fetch_url).await;
            (number, source, started.elapsed().as_secs_f64() * 1000.0)
        });
        self.loading.insert(
            number,
            Loading {
                script,
                url,
                in_order,
                started: Instant::now(),
                source: None,
            },
        );
    }

    /// Runs a script-inserted script whose fetch finished, if its turn has
    /// come, and any in-order scripts it was holding up. Each fires `load`
    /// or `error` at its element.
    fn script_arrived(&mut self, (number, source, milliseconds): Loaded) {
        let Some(loading) = self.loading.get_mut(&number) else {
            return;
        };
        if self.report.script_fetches.len() < MAX_TRACES {
            let arrived = source.is_ok();
            self.report
                .script_fetches
                .push((loading.url.to_string(), Some(milliseconds), arrived));
        }
        loading.source = Some(source);
        if !loading.in_order {
            self.run_loaded(number);
        }
        while let Some(&first) = self.in_order.front() {
            if self.loading.get(&first).is_some_and(|loading| loading.source.is_none()) {
                break;
            }
            self.in_order.pop_front();
            self.run_loaded(first);
        }
    }

    fn run_loaded(&mut self, number: u64) {
        let Some(Loading {
            script,
            url,
            source: Some(source),
            ..
        }) = self.loading.remove(&number)
        else {
            return;
        };
        let event = if source.is_ok() { "load" } else { "error" };
        let before = self.page.mutations();
        self.run_classic(&script, source);
        self.page
            .fire_event(EventTarget::Node(script.element), event, false, false);
        if self.page.mutations() != before {
            self.changed_sites.extend(site_of(&url));
        }
    }

    /// Fires `load` at the stylesheet and preload links scripts inserted.
    /// Nothing is fetched here: the visibility analysis fetches the
    /// stylesheets of the final document, and preloads only save time.
    fn finish_inserted_links(&mut self) {
        for link in self.page.take_inserted_links() {
            self.page.fire_event(EventTarget::Node(link), "load", false, false);
        }
    }

    async fn run_imports(&mut self) {
        loop {
            let imports: Vec<ImportRequest> = self.page.take_imports();
            if imports.is_empty() {
                return;
            }
            for import in imports {
                let outcome = self.load_graph(&import.url, None).await;
                if outcome.is_ok() {
                    self.report.modules_run += 1;
                } else {
                    self.report.scripts_failed += 1;
                }
                self.page.finish_import(&import, outcome);
            }
        }
    }

    fn since_start_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn start_requests(&mut self) {
        for request in self.page.take_requests() {
            self.report.requests += 1;
            let parsed = Url::parse(&request.url).ok();
            let site = parsed.as_ref().and_then(site_of);
            let third_party = parsed.is_none_or(|url| !same_site(&url, &self.document_url));
            self.request_started.insert(request.id, (Instant::now(), site));
            if self.report.traces.len() < MAX_TRACES {
                self.traced.insert(request.id, self.report.traces.len());
                let sent_ms = self.since_start_ms();
                self.report.traces.push(RequestTrace {
                    url: request.url.clone(),
                    third_party,
                    sent_ms,
                    answered_ms: None,
                    changed_document: false,
                });
            }
            let client = Arc::clone(&self.client);
            self.in_flight.spawn(answer(client, request));
        }
    }

    /// Hands a finished request to the page.
    fn deliver(&mut self, (id, result): Answer) {
        let site = self.request_started.remove(&id).and_then(|(_, site)| site);
        let before = self.page.mutations();
        self.page.deliver(id, result);
        let changed = self.page.mutations() != before;
        if changed {
            self.changed_sites.extend(site);
        }
        let answered_ms = self.since_start_ms();
        if let Some(trace) = self
            .traced
            .remove(&id)
            .and_then(|index| self.report.traces.get_mut(index))
        {
            trace.answered_ms = Some(answered_ms);
            trace.changed_document = changed;
        }
    }

    /// True if the page waits for a request or script to `site`.
    fn waits_for(&self, site: Option<&String>) -> bool {
        self.every_site || site.is_none_or(|site| self.own_sites.contains(site) || self.changed_sites.contains(site))
    }

    /// Until when the page waits for each script-inserted script still on
    /// its way, with the script: one from the page's own sites (or an
    /// in-order script holding one up; or any, when the page waits for
    /// every site) until it arrives or the budget ends; one from another
    /// site while it is young (see [`ScriptOptions::long_request`]), since
    /// a script that arrives soon may be what reveals the page (a consent
    /// tool, an ad library the page waits on).
    fn awaited_scripts(&self) -> impl Iterator<Item = (Instant, &Loading)> {
        let now = Instant::now();
        let fully = |loading: &Loading| {
            self.every_site || site_of(&loading.url).is_none_or(|site| self.own_sites.contains(&site))
        };
        let holds_up_awaited = self.loading.values().any(|loading| loading.in_order && fully(loading));
        self.loading.values().filter_map(move |loading| {
            if loading.source.is_some() {
                return None;
            }
            if (loading.in_order && holds_up_awaited) || fully(loading) {
                return Some((self.deadline, loading));
            }
            let young_until = loading.started + self.options.long_request;
            (young_until > now).then_some((young_until, loading))
        })
    }

    /// The requests in flight that still count as work: young, to a site
    /// the page waits for (see [`ScriptOptions::long_request`]).
    fn awaited_requests(&self) -> impl Iterator<Item = &(Instant, Option<String>)> {
        let now = Instant::now();
        self.request_started
            .values()
            .filter(move |(started, site)| *started + self.options.long_request > now && self.waits_for(site.as_ref()))
    }

    /// True if all the work in flight is for other sites than the page's own.
    fn waiting_only_for_other_sites(&self) -> bool {
        let own = |site: Option<&String>| site.is_none_or(|site| self.own_sites.contains(site));
        !self
            .awaited_scripts()
            .any(|(_, loading)| own(site_of(&loading.url).as_ref()))
            && !self.awaited_requests().any(|(_, site)| own(site.as_ref()))
    }

    /// When the youngest awaited request stops counting as work, if any still counts.
    fn young_requests_until(&self) -> Option<Instant> {
        self.awaited_requests()
            .map(|(started, _)| *started + self.options.long_request)
            .max()
    }

    /// Runs the page until it is ready (`Ok`) or a limit ends the wait
    /// (`Err` with what was pending).
    async fn event_loop(&mut self) -> Result<(), String> {
        let mut last_change = self.page.clock_ms();
        let mut mutations = self.page.mutations();
        loop {
            self.run_inserted_scripts().await;
            self.finish_inserted_links();
            self.run_imports().await;
            self.start_requests();
            while let Some(finished) = self.in_flight.try_join_next() {
                if let Ok(answer) = finished {
                    self.deliver(answer);
                }
            }
            if let Some(Ok(loaded)) = self.script_loads.try_join_next() {
                // One at a time: the script may insert more, which start first.
                self.script_arrived(loaded);
                continue;
            }
            if self.page.mutations() != mutations {
                mutations = self.page.mutations();
                last_change = self.page.clock_ms();
            }
            if self.page.has_host_work() {
                continue;
            }
            if Instant::now() >= self.deadline {
                return Err(self.pending(&format!("the {:?} budget ran out", self.options.budget)));
            }
            let now = self.page.clock_ms();
            let next = self.page.next_timer();
            // A script on its way is work until it arrives (or the budget
            // ends); a request is work while it is young.
            let work_until = self
                .awaited_scripts()
                .map(|(until, _)| until)
                .chain(self.young_requests_until())
                .max();
            if let Some(work_until) = work_until {
                // Work in flight: the clock follows real time, and a timer
                // that falls due meanwhile runs.
                let mut wait = work_until
                    .saturating_duration_since(Instant::now())
                    .min(self.remaining());
                if let Some(timer) = next {
                    wait = wait.min(Duration::from_secs_f64((timer.due_ms - now).max(0.0) / 1000.0));
                }
                let only_other_sites = self.waiting_only_for_other_sites();
                let waited_from = Instant::now();
                let arrived =
                    tokio::time::timeout(wait, next_arrival(&mut self.in_flight, &mut self.script_loads)).await;
                let waited_ms = waited_from.elapsed().as_secs_f64() * 1000.0;
                if only_other_sites {
                    self.report.waiting_other_sites_ms += waited_ms;
                } else {
                    self.report.waiting_own_sites_ms += waited_ms;
                }
                self.page.advance_clock_to(now + waited_ms);
                // An arrival that changes the document counts as a change
                // (at the top of the loop); one that changes nothing does not.
                match arrived {
                    Ok(Arrival::Answer(answer)) => self.deliver(answer),
                    Ok(Arrival::Script(loaded)) => self.script_arrived(loaded),
                    Ok(Arrival::Nothing) => {}
                    Err(_) => {
                        if next.is_some_and(|timer| timer.due_ms <= self.page.clock_ms()) {
                            self.run_timer()?;
                        }
                    }
                }
                continue;
            }
            // Nothing the page waits for is in flight (requests open longer
            // than `long_request` are long-polls, streams or beacons).
            let Some(timer) = next else {
                if self.still_rendering() {
                    continue;
                }
                self.count_not_waited_for();
                return Ok(());
            };
            let horizon = now + self.options.horizon_ms;
            // A one-shot timer is work while the page is still changing: one
            // due within the horizon of the last change to the document.
            let timeout_busy = self
                .page
                .next_timeout_ms()
                .is_some_and(|due| due <= horizon && due - last_change < self.options.horizon_ms);
            let repeating = matches!(timer.kind, TimerKind::Interval | TimerKind::AnimationFrame);
            let repeating_busy =
                repeating && timer.due_ms <= horizon && timer.due_ms - last_change < self.options.quiet_ms;
            if !timeout_busy && !repeating_busy {
                if self.still_rendering() {
                    continue;
                }
                self.count_not_waited_for();
                return Ok(());
            }
            if timer.due_ms > self.timers_from.0 + self.options.virtual_limit_ms {
                return Err(self.pending("the virtual time limit was reached"));
            }
            // Nothing in flight: jump the clock to the timer.
            self.page.advance_clock_to(timer.due_ms);
            self.run_timer()?;
        }
    }

    /// Runs the page until `until`, the clock following real time (see
    /// [`LivePage::run_for`]).
    async fn run_until(&mut self, until: Instant) {
        loop {
            self.run_inserted_scripts().await;
            self.finish_inserted_links();
            self.run_imports().await;
            self.start_requests();
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if self.page.has_host_work() {
                continue;
            }
            let now = self.page.clock_ms();
            let wait = self.page.next_timer().map_or(left, |timer| {
                left.min(Duration::from_secs_f64((timer.due_ms - now).max(0.0) / 1000.0))
            });
            let waited_from = Instant::now();
            let arrived = if self.in_flight.is_empty() && self.script_loads.is_empty() {
                tokio::time::sleep(wait).await;
                Arrival::Nothing
            } else {
                tokio::time::timeout(wait, next_arrival(&mut self.in_flight, &mut self.script_loads))
                    .await
                    .unwrap_or(Arrival::Nothing)
            };
            self.page
                .advance_clock_to(now + waited_from.elapsed().as_secs_f64() * 1000.0);
            match arrived {
                Arrival::Answer(answer) => self.deliver(answer),
                Arrival::Script(loaded) => self.script_arrived(loaded),
                Arrival::Nothing => {
                    // No cap on the callbacks: real time is the limit here.
                    if self.page.run_due_timer() {
                        self.report.timers_run += 1;
                    }
                }
            }
        }
    }

    /// Called when the page would be ready while requests or scripts to
    /// other sites are still in flight: if the document holds less than
    /// half the words its server sent, or is an empty shell, the page is
    /// still rendering (it took its content down to put it back, perhaps
    /// from another site's API), so from now on it waits for every site.
    /// True if that changed what the page waits for.
    fn still_rendering(&mut self) -> bool {
        if self.every_site {
            return false;
        }
        let not_waited =
            self.loading.values().any(|loading| loading.source.is_none()) || !self.request_started.is_empty();
        if !not_waited {
            return false;
        }
        let words = document_words(&self.page.document());
        #[allow(clippy::cast_precision_loss)] // word counts are far below 2^52
        let lost_text = (words as f64) < self.server_words as f64 * MID_RENDER_SHARE;
        if lost_text || words < SHELL_WORDS {
            self.every_site = true;
            self.report.still_rendering_words = Some(words);
            return true;
        }
        false
    }

    /// Records the requests and scripts still in flight to sites the page
    /// did not wait for, as it is declared ready.
    fn count_not_waited_for(&mut self) {
        let awaited = self.awaited_scripts().count();
        let scripts = self.loading.values().filter(|loading| loading.source.is_none()).count() - awaited;
        let requests = self
            .request_started
            .values()
            .filter(|(_, site)| !self.waits_for(site.as_ref()))
            .count();
        self.report.not_waited_for = u32::try_from(scripts + requests).unwrap_or(u32::MAX);
    }

    fn run_timer(&mut self) -> Result<(), String> {
        if self.report.timers_run - self.timers_from.1 >= self.options.max_timer_runs {
            return Err(self.pending(&format!("{} timer callbacks ran", self.options.max_timer_runs)));
        }
        if self.page.run_due_timer() {
            self.report.timers_run += 1;
        }
        Ok(())
    }

    /// Describes what the page was still waiting for.
    fn pending(&self, why: &str) -> String {
        let timers = self.page.pending_timers();
        let requests = self.page.pending_requests();
        let scripts = self.script_loads.len();
        format!("{why}: {requests} requests or imports, {scripts} scripts and {timers} timers pending")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripts(html: &str) -> Vec<(Kind, Option<String>, bool)> {
        let parsed = perceo_html::parse_str(html).unwrap();
        let base = Url::parse("https://a.test/dir/").unwrap();
        collect(&parsed.document, &base)
            .into_iter()
            .map(|script| (script.kind, script.src.map(String::from), script.defer))
            .collect()
    }

    #[test]
    fn sites_are_registrable_domains() {
        let url = |text: &str| Url::parse(text).unwrap();
        assert!(same_site(
            &url("https://www.bbc.com/news"),
            &url("https://static.bbc.com/x.js")
        ));
        assert!(!same_site(
            &url("https://www.bbc.com/"),
            &url("https://www.bbc.co.uk/userinfo")
        ));
        assert!(same_site(
            &url("https://www.bbc.co.uk/"),
            &url("https://api.bbc.co.uk/")
        ));
        // github.io is a public suffix: each user's pages are a site.
        assert!(!same_site(&url("https://a.github.io/"), &url("https://b.github.io/")));
        assert!(!same_site(&url("https://example.com/"), &url("http://example.com/")));
        assert!(same_site(
            &url("http://127.0.0.1:8000/"),
            &url("http://127.0.0.1:9000/api")
        ));
        assert!(!same_site(&url("http://127.0.0.1/"), &url("http://127.0.0.2/")));
        assert!(same_site(
            &url("https://WWW.Example.COM./"),
            &url("https://cdn.example.com/")
        ));
    }

    #[test]
    fn scripts_are_classified_as_the_html_standard_says() {
        let found = scripts(
            r#"<script>a()</script>
            <script src="x.js" defer></script>
            <script src="y.js" async defer></script>
            <script type="module" src="/m.js"></script>
            <script type="module" async>import "./n.js"</script>
            <script type="application/ld+json">{}</script>
            <script type="importmap">{}</script>
            <script nomodule src="legacy.js"></script>
            <script type="text/javascript; charset=utf-8">b()</script>
            <template><script>c()</script></template>"#,
        );
        assert_eq!(
            found,
            [
                (Kind::Classic, None, false),
                (Kind::Classic, Some(String::from("https://a.test/dir/x.js")), true),
                (Kind::Classic, Some(String::from("https://a.test/dir/y.js")), false),
                (Kind::Module, Some(String::from("https://a.test/m.js")), true),
                (Kind::Module, None, false),
                (Kind::ImportMap, None, false),
                (Kind::Classic, None, false),
            ]
        );
    }
}
