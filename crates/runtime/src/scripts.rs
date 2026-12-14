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

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_dom::{Document, Namespace, NodeId};
use perceo_js::{EventTarget, HostRequest, HostResponse, ImportRequest, Page, PageOptions, ReadyState, TimerKind};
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
}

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

/// What kind of script `element` is, or `None` if it is not run (a data
/// block, an import map, a `nomodule` fallback).
fn script_kind(document: &Document, element: NodeId) -> Option<Kind> {
    let kind = match document.attribute(element, "type").map(str::trim) {
        None | Some("") => Kind::Classic,
        Some(given) => {
            let essence = given.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            if essence == "module" {
                Kind::Module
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

/// True if `document` has a script that a browser would run (data blocks
/// and `nomodule` fallbacks do not count).
pub fn has_scripts(document: &Document) -> bool {
    document
        .descendants(document.root())
        .filter(|id| document.tag(*id) == Some("script") && document.namespace(*id) == Some(Namespace::Html))
        .filter(|id| !in_template(document, *id))
        .any(|id| script_kind(document, id).is_some())
}

/// The text of a script or module.
async fn fetch_source(client: Arc<Client>, url: Url) -> Result<String, String> {
    match client.fetch(&url, ResourceKind::Script).await {
        Ok(response) if response.is_success() => Ok(String::from_utf8_lossy(&response.body).into_owned()),
        Ok(response) => Err(format!("{url} answered HTTP {}", response.status)),
        Err(err) => Err(format!("{url}: {err}")),
    }
}

/// The answer to a page's request, by the request's id.
type Answer = (u32, Result<HostResponse, String>);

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
        report: ScriptReport::default(),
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
    /// When each request in flight was started, by id.
    request_started: HashMap<u32, Instant>,
    fetched_scripts: usize,
    inline_modules: u32,
    report: ScriptReport,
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
            set.spawn(async move { (index, fetch_source(client, url).await) });
        }
        let collect = async {
            while let Some(finished) = set.join_next().await {
                if let Ok((index, result)) = finished {
                    results[index] = Some(result);
                }
            }
        };
        let _ = tokio::time::timeout(self.remaining(), collect).await;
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

    async fn run_document_scripts(&mut self, scripts: Vec<Script>) {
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
            }
        }
        self.page
            .fire_event(EventTarget::Document, "DOMContentLoaded", true, false);
        self.page.set_ready_state(ReadyState::Complete);
        self.page.fire_event(EventTarget::Window, "load", false, false);
    }

    /// Runs scripts that scripts inserted into the document.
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
            // Fetch every inserted classic script at once (as a browser does),
            // then run each in the order it was inserted.
            let urls: Vec<Url> = scripts
                .iter()
                .filter(|script| script.kind == Kind::Classic)
                .filter_map(|script| script.src.clone())
                .collect();
            let mut sources = self.fetch_sources(&urls).await.into_iter();
            for script in scripts {
                if Instant::now() >= self.deadline {
                    return;
                }
                match script.kind {
                    Kind::Module => self.run_module_script(&script).await,
                    Kind::Classic => {
                        let source = match &script.src {
                            Some(_) => sources.next().unwrap_or_else(|| Err(String::from("not fetched"))),
                            None => Ok(script.text.clone()),
                        };
                        let ok = source.is_ok();
                        self.run_classic(&script, source);
                        // An inserted script fires load or error at its element.
                        let event = if ok { "load" } else { "error" };
                        self.page
                            .fire_event(EventTarget::Node(script.element), event, false, false);
                    }
                }
            }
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

    fn start_requests(&mut self) {
        for request in self.page.take_requests() {
            self.report.requests += 1;
            self.request_started.insert(request.id, Instant::now());
            let client = Arc::clone(&self.client);
            self.in_flight.spawn(answer(client, request));
        }
    }

    /// Hands a finished request to the page.
    fn deliver(&mut self, (id, result): Answer) {
        self.request_started.remove(&id);
        self.page.deliver(id, result);
    }

    /// When the youngest request in flight stops counting as work the page
    /// waits for (see [`ScriptOptions::long_request`]), if any still counts.
    fn young_requests_until(&self) -> Option<Instant> {
        self.request_started
            .values()
            .map(|started| *started + self.options.long_request)
            .filter(|until| *until > Instant::now())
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
                    last_change = self.page.clock_ms();
                }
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
            if let Some(young_until) = self.young_requests_until() {
                // Requests in flight: the clock follows real time, and a timer
                // that falls due meanwhile runs.
                let mut wait = young_until
                    .saturating_duration_since(Instant::now())
                    .min(self.remaining());
                if let Some(timer) = next {
                    wait = wait.min(Duration::from_secs_f64((timer.due_ms - now).max(0.0) / 1000.0));
                }
                let waited_from = Instant::now();
                let arrived = tokio::time::timeout(wait, self.in_flight.join_next()).await;
                self.page
                    .advance_clock_to(now + waited_from.elapsed().as_secs_f64() * 1000.0);
                match arrived {
                    Ok(Some(Ok(answer))) => {
                        self.deliver(answer);
                        last_change = self.page.clock_ms();
                    }
                    Ok(Some(Err(_)) | None) => {}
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
                return Ok(());
            }
            if timer.due_ms > self.options.virtual_limit_ms {
                return Err(self.pending("the virtual time limit was reached"));
            }
            // Nothing in flight: jump the clock to the timer.
            self.page.advance_clock_to(timer.due_ms);
            self.run_timer()?;
        }
    }

    fn run_timer(&mut self) -> Result<(), String> {
        if self.report.timers_run >= self.options.max_timer_runs {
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
        format!("{why}: {requests} requests or imports and {timers} timers pending")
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
                (Kind::Classic, None, false),
            ]
        );
    }
}
