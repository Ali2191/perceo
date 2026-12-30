//! The state of one page that JavaScript can reach: its document, the
//! JavaScript objects that stand for its nodes, its listeners and timers,
//! and the requests it has asked the host to make.
//!
//! A callback finds its realm through [`Realm::current`]: a page's
//! JavaScript runs only while the host has entered the page ([`Realm::enter`]),
//! and a thread enters one page at a time. (V8 context slots and embedder
//! data would be the usual place, but the `v8` crate keeps both through a
//! weak handle, which isolates shared between threads do not support.) A
//! realm is reference counted and not `Send`: a page belongs to one thread
//! for its whole life.
//!
//! **Lifetimes.** The arena frees nothing until the page ends, and the
//! realm follows it. A node's wrapper object is held strongly from the
//! first time a script sees the node until the page ends, so `a === a`
//! holds and properties a script puts on a node stay there; in a browser,
//! too, a wrapper lives as long as its node. Timers are owned by the timer
//! table until they fire or are cleared. Nothing here needs to be told
//! when the garbage collector frees an object, which is why the engine can
//! use isolates that do not support weak handles. Event listeners are not
//! here at all: they are kept on the JavaScript object they listen on.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use perceo_dom::{Document, Namespace, NodeId, NodeKind};
use url::Url;

use crate::bindings::support::{Throw, FIELD_BRAND, FIELD_NODE};
use crate::bindings::InterfaceId;
use crate::import_map::ImportMap;

/// What kind of deferred call a timer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerKind {
    /// `setTimeout`.
    Timeout,
    /// `setInterval`.
    Interval,
    /// `requestAnimationFrame`.
    AnimationFrame,
}

pub(crate) struct Timer {
    pub(crate) id: u32,
    pub(crate) kind: TimerKind,
    pub(crate) callback: v8::Global<v8::Value>,
    pub(crate) arguments: Vec<v8::Global<v8::Value>>,
    /// For an interval, its period in milliseconds.
    pub(crate) period: f64,
    /// How often an interval has fired.
    pub(crate) fired: u32,
}

/// Pending timers, ordered by the virtual time they are due and then by
/// the order they were set.
#[derive(Default)]
pub(crate) struct Timers {
    next_id: u32,
    sequence: u64,
    /// (due time in microseconds, sequence) → timer.
    due: BTreeMap<(u64, u64), Timer>,
    /// The timer whose callback is running: it is out of `due` meanwhile.
    running: Option<u32>,
    /// True if the running timer was cleared by its own callback.
    running_cleared: bool,
}

impl Timers {
    fn key(&mut self, due_ms: f64) -> (u64, u64) {
        self.sequence += 1;
        ((due_ms.max(0.0) * 1000.0) as u64, self.sequence)
    }

    pub(crate) fn add(
        &mut self,
        kind: TimerKind,
        due_ms: f64,
        period: f64,
        callback: v8::Global<v8::Value>,
        arguments: Vec<v8::Global<v8::Value>>,
    ) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        let key = self.key(due_ms);
        self.due.insert(
            key,
            Timer {
                id,
                kind,
                callback,
                arguments,
                period,
                fired: 0,
            },
        );
        id
    }

    pub(crate) fn reschedule(&mut self, timer: Timer, due_ms: f64) {
        let key = self.key(due_ms);
        self.due.insert(key, timer);
    }

    pub(crate) fn clear(&mut self, id: u32) {
        if self.running == Some(id) {
            self.running_cleared = true;
        }
        self.due.retain(|_, timer| timer.id != id);
    }

    /// Marks `id` as running, so that clearing it from its own callback is seen.
    pub(crate) fn start_running(&mut self, id: u32) {
        self.running = Some(id);
        self.running_cleared = false;
    }

    /// Ends the running mark; true if the callback cleared its own timer.
    pub(crate) fn finish_running(&mut self) -> bool {
        self.running = None;
        std::mem::take(&mut self.running_cleared)
    }

    /// When the next timer is due, in virtual milliseconds, and what it is.
    pub(crate) fn next(&self) -> Option<(f64, TimerKind, u32)> {
        self.due
            .iter()
            .next()
            .map(|((due, _), timer)| (*due as f64 / 1000.0, timer.kind, timer.fired))
    }

    /// When the first one-shot timer (`setTimeout`) is due, if any.
    pub(crate) fn next_timeout(&self) -> Option<f64> {
        self.due
            .iter()
            .find(|(_, timer)| timer.kind == TimerKind::Timeout)
            .map(|((due, _), _)| *due as f64 / 1000.0)
    }

    /// Removes and returns the first timer due at or before `now_ms`.
    pub(crate) fn take_due(&mut self, now_ms: f64) -> Option<Timer> {
        let key = *self.due.keys().next()?;
        if key.0 as f64 / 1000.0 > now_ms {
            return None;
        }
        self.due.remove(&key)
    }

    pub(crate) fn len(&self) -> usize {
        self.due.len()
    }
}

/// A resource the page asked the host to fetch (`fetch`, `XMLHttpRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRequest {
    /// The id to answer with.
    pub id: u32,
    /// The absolute URL.
    pub url: String,
    /// The HTTP method, upper-case.
    pub method: String,
    /// Request headers set by the script.
    pub headers: Vec<(String, String)>,
    /// The request body, for methods that have one.
    pub body: Option<String>,
}

/// A module graph the page asked for with `import()`: the host loads it
/// (fetching and compiling each module) and then calls `Page::finish_import`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRequest {
    /// The id to answer with.
    pub id: u32,
    /// The absolute URL of the module.
    pub url: String,
}

/// What the host answers a [`HostRequest`] with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostResponse {
    /// The URL that answered, after redirects.
    pub url: String,
    /// The HTTP status.
    pub status: u16,
    /// The response headers, names lower-case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

/// One line a script wrote to the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleMessage {
    /// `log`, `warn`, `error`, ...
    pub level: &'static str,
    /// The arguments, converted to text and joined by spaces.
    pub text: String,
}

/// `document.readyState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyState {
    /// The document is being parsed and its scripts run.
    Loading,
    /// Parsing is done; deferred scripts have run.
    Interactive,
    /// Everything the page waits for has loaded.
    Complete,
}

impl ReadyState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Interactive => "interactive",
            Self::Complete => "complete",
        }
    }
}

thread_local! {
    /// The realm of the page this thread has entered, if any.
    static CURRENT: RefCell<Option<Rc<Realm>>> = const { RefCell::new(None) };
}

/// While alive, the thread has entered a page; dropping it restores what was
/// entered before.
pub(crate) struct Entered {
    previous: Option<Rc<Realm>>,
    /// The realm entered from outside any script: the start of a task.
    task: Option<Rc<Realm>>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        if let Some(realm) = self.task.take() {
            // The task's running time passes on the page's clock too.
            realm.clock.set(realm.now());
            realm.task_started.set(None);
        }
        let previous = self.previous.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

/// A compiled module and the URL it was compiled from.
type ModuleEntry = (v8::Global<v8::Module>, String);

/// The `<base>` elements a document has ever had. Nodes are never freed or
/// renumbered, so each is looked at once: resolving an address stays cheap on
/// a large page however often scripts change it.
#[derive(Default)]
struct Bases {
    nodes_seen: usize,
    elements: Vec<NodeId>,
}

/// See the module documentation.
pub struct Realm {
    pub(crate) document: RefCell<Document>,
    pub(crate) url: RefCell<Url>,
    /// The address the document was loaded from. Inline scripts carry it as
    /// their name, whatever `pushState` does to [`Realm::url`] later.
    pub(crate) loaded_from: Url,
    bases: RefCell<Bases>,
    wrappers: RefCell<HashMap<u32, v8::Global<v8::Object>>>,
    /// Objects there is one of per page (`location`, `performance`).
    singletons: RefCell<HashMap<InterfaceId, v8::Global<v8::Object>>>,
    templates: RefCell<Vec<v8::Global<v8::FunctionTemplate>>>,
    pub(crate) timers: RefCell<Timers>,
    /// Virtual milliseconds since the navigation started.
    pub(crate) clock: Cell<f64>,
    /// When the running task started, if one is running (see [`Realm::now`]).
    pub(crate) task_started: Cell<Option<std::time::Instant>>,
    /// Wall-clock milliseconds since the Unix epoch when the navigation started.
    pub(crate) time_origin: f64,
    pub(crate) requests: RefCell<Vec<HostRequest>>,
    /// The function each pending request settles with, by request id.
    pub(crate) waiters: RefCell<HashMap<u32, v8::Global<v8::Function>>>,
    next_request: Cell<u32>,
    /// What `navigator.userAgent` reports.
    pub(crate) user_agent: String,
    /// What the page's import maps call the modules it imports.
    pub(crate) import_map: RefCell<ImportMap>,
    /// Compiled modules by URL.
    modules: RefCell<HashMap<String, v8::Global<v8::Module>>>,
    /// The URL of each compiled module, by its identity hash (hashes can
    /// collide, so each holds a list).
    module_urls: RefCell<HashMap<i32, Vec<ModuleEntry>>>,
    /// `import()` calls waiting for the host to load their graph.
    pub(crate) imports: RefCell<Vec<ImportRequest>>,
    /// The promise of each pending `import()`, by request id.
    pub(crate) import_waiters: RefCell<HashMap<u32, v8::Global<v8::PromiseResolver>>>,
    next_import: Cell<u32>,
    /// How many times a script has changed the document.
    pub(crate) mutations: Cell<u64>,
    pub(crate) console: RefCell<Vec<ConsoleMessage>>,
    /// Uncaught exceptions and rejected module evaluations, as text.
    pub(crate) errors: RefCell<Vec<String>>,
    /// Promises rejected with no handler, and the text of their reason; one
    /// leaves the list when a handler is added after all.
    pub(crate) unhandled: RefCell<Vec<(v8::Global<v8::Promise>, String)>>,
    /// The fragment holding each `<template>`'s content, by the template's id.
    pub(crate) template_contents: RefCell<HashMap<u32, NodeId>>,
    pub(crate) current_script: Cell<Option<NodeId>>,
    pub(crate) ready_state: Cell<ReadyState>,
    /// `<script>` elements a script put into the document, waiting for the
    /// host to load and run them.
    pub(crate) inserted_scripts: RefCell<Vec<NodeId>>,
    /// Script-created `<script>` elements whose "force async" flag is still
    /// set (HTML: it starts set and a write to `async` clears it), by id.
    pub(crate) force_async: RefCell<HashSet<u32>>,
    /// `<link>` elements that load something (a stylesheet, a preload) a
    /// script put into the document: the host fires their `load` event.
    pub(crate) inserted_links: RefCell<Vec<NodeId>>,
    /// Scripts and links that have been handed to the host or run: each once.
    pub(crate) started_scripts: RefCell<HashSet<u32>>,
    /// The address a script asked to navigate to, if any.
    pub(crate) navigation_request: RefCell<Option<String>>,
    /// What the page is running (a script's address, a timer callback's
    /// definition): named when the watchdog stops it.
    pub(crate) running: RefCell<String>,
}

impl Realm {
    /// Makes `realm` the one callbacks on this thread find, until the guard drops.
    pub(crate) fn enter(realm: &Rc<Self>) -> Entered {
        let previous = CURRENT.with(|current| current.borrow_mut().replace(Rc::clone(realm)));
        let task = (previous.is_none() && realm.task_started.get().is_none()).then(|| {
            realm.task_started.set(Some(std::time::Instant::now()));
            Rc::clone(realm)
        });
        Entered { previous, task }
    }

    /// The page's time: its clock, plus the wall time the running task has
    /// taken so far. Time passes while a script runs, as in a browser: a
    /// scheduler that yields after a few milliseconds (React's) or a loop
    /// that waits for a moment to pass ends.
    pub(crate) fn now(&self) -> f64 {
        let running = self
            .task_started
            .get()
            .map_or(0.0, |started| started.elapsed().as_secs_f64() * 1000.0);
        self.clock.get() + running
    }

    /// The URL relative addresses resolve against (HTML: the document base
    /// URL): the first `<base>` with an `href`, itself relative to the page's
    /// address, or that address when there is none or it is no use as a base.
    pub(crate) fn base_url(&self) -> Url {
        let page = self.url.borrow();
        let document = self.document.borrow();
        let mut bases = self.bases.borrow_mut();
        let Bases { nodes_seen, elements } = &mut *bases;
        let is_base =
            |id: &NodeId| document.tag(*id) == Some("base") && document.namespace(*id) == Some(Namespace::Html);
        elements.extend(
            (*nodes_seen..document.node_count())
                .filter_map(|index| document.node_id(u32::try_from(index + 1).ok()?))
                .filter(is_base),
        );
        *nodes_seen = document.node_count();

        let counts = |id: &NodeId| document.is_connected(*id) && document.attribute(*id, "href").is_some();
        let mut candidates = elements.iter().copied().filter(counts);
        let first = match (candidates.next(), candidates.next()) {
            (None, _) => None,
            (only, None) => only,
            // Several: the first in the tree, wherever it was made.
            _ => document
                .descendants(document.root())
                .find(|id| is_base(id) && counts(id)),
        };
        first
            .and_then(|id| document.attribute(id, "href"))
            .and_then(|href| page.join(href.trim()).ok())
            .filter(|base| !matches!(base.scheme(), "data" | "javascript"))
            .unwrap_or_else(|| page.clone())
    }

    /// The realm of the page this thread has entered.
    pub(crate) fn current() -> Option<Rc<Self>> {
        CURRENT.with(|current| current.borrow().clone())
    }

    pub(crate) fn new(document: Document, url: Url, user_agent: String, time_origin: f64) -> Self {
        Self {
            document: RefCell::new(document),
            loaded_from: url.clone(),
            url: RefCell::new(url),
            bases: RefCell::default(),
            wrappers: RefCell::new(HashMap::new()),
            singletons: RefCell::new(HashMap::new()),
            templates: RefCell::new(Vec::new()),
            timers: RefCell::new(Timers::default()),
            clock: Cell::new(0.0),
            task_started: Cell::new(None),
            time_origin,
            requests: RefCell::new(Vec::new()),
            waiters: RefCell::new(HashMap::new()),
            next_request: Cell::new(0),
            user_agent,
            import_map: RefCell::new(ImportMap::default()),
            modules: RefCell::new(HashMap::new()),
            module_urls: RefCell::new(HashMap::new()),
            imports: RefCell::new(Vec::new()),
            import_waiters: RefCell::new(HashMap::new()),
            next_import: Cell::new(0),
            mutations: Cell::new(0),
            console: RefCell::new(Vec::new()),
            errors: RefCell::new(Vec::new()),
            unhandled: RefCell::new(Vec::new()),
            template_contents: RefCell::new(HashMap::new()),
            current_script: Cell::new(None),
            ready_state: Cell::new(ReadyState::Loading),
            inserted_scripts: RefCell::new(Vec::new()),
            force_async: RefCell::new(HashSet::new()),
            inserted_links: RefCell::new(Vec::new()),
            started_scripts: RefCell::new(HashSet::new()),
            navigation_request: RefCell::new(None),
            running: RefCell::new(String::new()),
        }
    }

    pub(crate) fn set_templates(&self, templates: Vec<v8::Global<v8::FunctionTemplate>>) {
        *self.templates.borrow_mut() = templates;
    }

    /// The template of an interface, in the current scope.
    pub(crate) fn template<'s>(
        &self,
        scope: &mut v8::PinScope<'s, '_>,
        interface: InterfaceId,
    ) -> Option<v8::Local<'s, v8::FunctionTemplate>> {
        let templates = self.templates.borrow();
        templates
            .get(interface as usize)
            .map(|template| v8::Local::new(scope, template))
    }

    /// A new object of `interface`, branded so that callbacks recognise it.
    pub(crate) fn instantiate<'s>(
        &self,
        scope: &mut v8::PinScope<'s, '_>,
        interface: InterfaceId,
    ) -> Option<v8::Local<'s, v8::Object>> {
        let template = self.template(scope, interface)?;
        let object = template.instance_template(scope).new_instance(scope)?;
        Self::brand(scope, object, interface);
        Some(object)
    }

    /// Marks `object` (created by V8 from an interface's template, for
    /// example by `new Event()`) as an object of `interface`.
    pub(crate) fn brand(scope: &mut v8::PinScope<'_, '_>, object: v8::Local<'_, v8::Object>, interface: InterfaceId) {
        let brand = v8::Integer::new_from_unsigned(scope, interface as u32 + 1);
        object.set_internal_field(FIELD_BRAND, brand.into());
    }

    /// The interface a node's wrapper is created as.
    pub(crate) fn interface_of(&self, id: NodeId) -> InterfaceId {
        let document = self.document.borrow();
        match document.kind(id) {
            Ok(NodeKind::Document) => InterfaceId::Document,
            Ok(NodeKind::Fragment) => InterfaceId::DocumentFragment,
            Ok(NodeKind::Text(_)) => InterfaceId::Text,
            Ok(NodeKind::Comment(_)) => InterfaceId::Comment,
            Ok(NodeKind::Element(tag)) if document.namespace(id) == Some(Namespace::Html) => {
                crate::bindings::html_interface(tag)
            }
            Ok(NodeKind::Element(tag)) if document.namespace(id) == Some(Namespace::Svg) => {
                crate::bindings::svg_interface(tag)
            }
            Ok(NodeKind::Element(_)) | Err(_) => InterfaceId::Element,
        }
    }

    /// The JavaScript object that stands for a node: the one made the first
    /// time the node was asked for, and the same one every time after.
    pub(crate) fn wrap<'s>(&self, scope: &mut v8::PinScope<'s, '_>, id: NodeId) -> Option<v8::Local<'s, v8::Object>> {
        if let Some(wrapper) = self.wrappers.borrow().get(&id.get()) {
            return Some(v8::Local::new(scope, wrapper));
        }
        let interface = self.interface_of(id);
        let object = self.instantiate(scope, interface)?;
        self.adopt(scope, id, object);
        Some(object)
    }

    /// The page's one object of `interface`, made the first time it is asked for.
    pub(crate) fn singleton<'s>(
        &self,
        scope: &mut v8::PinScope<'s, '_>,
        interface: InterfaceId,
    ) -> Option<v8::Local<'s, v8::Object>> {
        if let Some(object) = self.singletons.borrow().get(&interface) {
            return Some(v8::Local::new(scope, object));
        }
        let object = self.instantiate(scope, interface)?;
        self.singletons
            .borrow_mut()
            .insert(interface, v8::Global::new(scope, object));
        Some(object)
    }

    /// Makes `object` the wrapper of `id` (for `new Text()` and the like,
    /// where V8 created the object before the node existed).
    pub(crate) fn adopt(&self, scope: &mut v8::PinScope<'_, '_>, id: NodeId, object: v8::Local<'_, v8::Object>) {
        let number = v8::Integer::new_from_unsigned(scope, id.get());
        object.set_internal_field(FIELD_NODE, number.into());
        let interface = self.interface_of(id);
        Self::brand(scope, object, interface);
        self.wrappers
            .borrow_mut()
            .insert(id.get(), v8::Global::new(scope, object));
    }

    /// The wrapper of a node, if a script has seen the node.
    pub(crate) fn existing_wrapper<'s>(
        &self,
        scope: &mut v8::PinScope<'s, '_>,
        id: NodeId,
    ) -> Option<v8::Local<'s, v8::Object>> {
        self.wrappers
            .borrow()
            .get(&id.get())
            .map(|wrapper| v8::Local::new(scope, wrapper))
    }

    /// Notes the `<script>` elements among nodes a script just inserted, if
    /// they are now in the document and have not run, and the `<link>`
    /// elements that load something: the host loads the scripts and fires
    /// the links' `load` events. Each element is handed over once.
    pub(crate) fn note_inserted(&self, inserted: &[NodeId]) {
        let document = self.document.borrow();
        let html =
            |id: NodeId, tag: &str| document.tag(id) == Some(tag) && document.namespace(id) == Some(Namespace::Html);
        let is_script = |id: NodeId| html(id, "script");
        let is_loading_link = |id: NodeId| {
            html(id, "link")
                && document
                    .attribute(id, "href")
                    .is_some_and(|href| !href.trim().is_empty())
                && document.attribute(id, "rel").is_some_and(|rel| {
                    rel.split_ascii_whitespace().any(|token| {
                        ["stylesheet", "preload", "modulepreload", "prefetch"]
                            .iter()
                            .any(|kind| token.eq_ignore_ascii_case(kind))
                    })
                })
        };
        for root in inserted {
            if !document.is_connected(*root) {
                continue;
            }
            // Most insertions are a text node or a childless element: no walk needed.
            let candidates: Vec<NodeId> = if document.first_child(*root).is_none() {
                vec![*root]
            } else {
                document.descendants(*root).collect()
            };
            for id in candidates {
                if is_script(id) && self.started_scripts.borrow_mut().insert(id.get()) {
                    self.inserted_scripts.borrow_mut().push(id);
                } else if is_loading_link(id) && self.started_scripts.borrow_mut().insert(id.get()) {
                    self.inserted_links.borrow_mut().push(id);
                }
            }
        }
    }

    /// Records the exception a `TryCatch` holds as an uncaught error of the page.
    pub(crate) fn report_exception(&self, tc: &mut v8::PinnedRef<'_, v8::TryCatch<'_, '_, v8::HandleScope<'_>>>) {
        let text = match tc.message() {
            Some(message) => {
                let what = message.get(tc).to_rust_string_lossy(tc);
                let line = message.get_line_number(tc).unwrap_or(0);
                let resource = message
                    .get_script_resource_name(tc)
                    .filter(|name| !name.is_undefined())
                    .map(|name| name.to_rust_string_lossy(tc))
                    .unwrap_or_default();
                if resource.is_empty() {
                    what
                } else {
                    format!("{what} ({resource}:{line})")
                }
            }
            None => {
                let running = self.running.borrow();
                if running.is_empty() {
                    String::from("script was terminated")
                } else {
                    format!("script was terminated while running {running}")
                }
            }
        };
        tc.reset();
        self.record_error(text);
    }

    /// How many nodes have a wrapper.
    pub(crate) fn wrapper_count(&self) -> usize {
        self.wrappers.borrow().len()
    }

    /// Records that a script changed the document.
    pub(crate) fn mutated(&self) {
        self.mutations.set(self.mutations.get() + 1);
    }

    pub(crate) fn set_attribute(&self, id: NodeId, name: &str, value: &str) -> Result<(), Throw> {
        self.document.borrow_mut().set_attribute(id, name, value)?;
        self.mutated();
        Ok(())
    }

    pub(crate) fn remove_attribute(&self, id: NodeId, name: &str) -> Result<(), Throw> {
        if self.document.borrow_mut().remove_attribute(id, name)? {
            self.mutated();
        }
        Ok(())
    }

    /// Adds a compiled module to the module map.
    pub(crate) fn add_module(&self, scope: &mut v8::PinScope<'_, '_>, url: &str, module: v8::Local<'_, v8::Module>) {
        let global = v8::Global::new(scope, module);
        self.modules.borrow_mut().insert(url.to_owned(), global.clone());
        self.module_urls
            .borrow_mut()
            .entry(module.get_identity_hash().get())
            .or_default()
            .push((global, url.to_owned()));
    }

    /// The module compiled from `url`, if any.
    pub(crate) fn module<'s>(&self, scope: &mut v8::PinScope<'s, '_>, url: &str) -> Option<v8::Local<'s, v8::Module>> {
        self.modules
            .borrow()
            .get(url)
            .map(|module| v8::Local::new(scope, module))
    }

    /// True if a module was compiled from `url`.
    pub(crate) fn has_module(&self, url: &str) -> bool {
        self.modules.borrow().contains_key(url)
    }

    /// The URL `module` was compiled from.
    pub(crate) fn module_url(
        &self,
        scope: &mut v8::PinScope<'_, '_>,
        module: v8::Local<'_, v8::Module>,
    ) -> Option<Url> {
        let urls = self.module_urls.borrow();
        let candidates = urls.get(&module.get_identity_hash().get())?;
        candidates
            .iter()
            .find(|(candidate, _)| v8::Local::new(scope, candidate) == module)
            .and_then(|(_, url)| Url::parse(url).ok())
    }

    /// A fresh id for an `import()` request.
    pub(crate) fn next_import_id(&self) -> u32 {
        let id = self.next_import.get() + 1;
        self.next_import.set(id);
        id
    }

    /// Records an uncaught error of the page.
    pub(crate) fn record_error(&self, text: String) {
        let mut errors = self.errors.borrow_mut();
        // A page in an error loop must not grow the list without bound.
        if errors.len() < 200 {
            errors.push(text);
        }
    }

    /// Queues a request for the host and returns its id.
    pub(crate) fn request(
        &self,
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<String>,
        settle: v8::Global<v8::Function>,
    ) -> u32 {
        let id = self.next_request.get() + 1;
        self.next_request.set(id);
        self.requests.borrow_mut().push(HostRequest {
            id,
            url,
            method,
            headers,
            body,
        });
        self.waiters.borrow_mut().insert(id, settle);
        id
    }

    /// Drops every handle into V8. Called before the isolate goes away.
    pub(crate) fn release(&self) {
        self.wrappers.borrow_mut().clear();
        self.singletons.borrow_mut().clear();
        self.templates.borrow_mut().clear();
        *self.timers.borrow_mut() = Timers::default();
        self.waiters.borrow_mut().clear();
        self.unhandled.borrow_mut().clear();
        self.modules.borrow_mut().clear();
        self.module_urls.borrow_mut().clear();
        self.import_waiters.borrow_mut().clear();
    }
}
