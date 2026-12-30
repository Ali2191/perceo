//! One page with its JavaScript: the document, a V8 context whose global
//! object is the page's `Window`, and the calls the event loop makes.
//!
//! This type does no I/O and keeps no time of its own. The host (the
//! `perceo-runtime` crate) runs the page's scripts, moves its clock, fires
//! its timers and answers its requests; everything here is a synchronous
//! call that returns when the JavaScript it started has finished, including
//! the microtasks that JavaScript queued.

use std::cell::Ref;
use std::rc::Rc;

use perceo_dom::{Document, NodeId};
use url::Url;

use crate::bindings::support::Cx;
use crate::bindings::{
    build_templates, host, install_named_elements, install_namespaces, InterfaceId, GLOBAL_INTERFACE,
};
use crate::error::JsError;
use crate::modules;
use crate::realm::{ConsoleMessage, HostRequest, HostResponse, ImportRequest, ReadyState, Realm, TimerKind};
use crate::session::Session;

/// The engine's prelude: web APIs written in JavaScript over the host
/// primitives (see `prelude.js` and `bindings/host.rs`).
const PRELUDE: &str = include_str!("prelude.js");

/// What a page is created with.
#[derive(Debug, Clone)]
pub struct PageOptions {
    /// What `navigator.userAgent` reports: the header the page was fetched with.
    pub user_agent: String,
    /// Milliseconds since the Unix epoch when the navigation started.
    pub time_origin_ms: f64,
}

/// Where an event the host fires is dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventTarget {
    /// The global object.
    Window,
    /// The document node.
    Document,
    /// A node.
    Node(NodeId),
}

/// A key of the keyboard, as `KeyboardEvent` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// `key`: `Enter`, `ArrowDown`, `a`.
    pub key: String,
    /// `code`: the physical key, `KeyA`; empty when it is not known.
    pub code: String,
    /// `keyCode`: the old number many pages still read; 0 when it is not known.
    pub key_code: u32,
}

/// The next timer of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NextTimer {
    /// When it is due, in virtual milliseconds since the navigation started.
    pub due_ms: f64,
    /// What it is.
    pub kind: TimerKind,
    /// For an interval, how often it has fired already.
    pub fired: u32,
}

/// Stops a page's running JavaScript from any thread: a script in an
/// endless loop never returns to the host, so only another thread can end
/// it. The script (and the microtasks after it) ends with an uncatchable
/// termination; the page stays usable afterwards.
#[derive(Clone)]
pub struct Interrupter(v8::IsolateHandle);

impl Interrupter {
    /// Stops whatever JavaScript the page is running now. Returns false if
    /// the page is gone.
    pub fn interrupt(&self) -> bool {
        self.0.terminate_execution()
    }
}

impl std::fmt::Debug for Interrupter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Interrupter")
    }
}

/// A page and its JavaScript context. Not `Send`: it stays on the thread
/// that created it.
pub struct Page {
    // Dropped in this order: `Drop` first releases the realm's handles
    // under the isolate's lock; then the context handle, then the isolate.
    realm: Rc<Realm>,
    context: v8::Global<v8::Context>,
    session: Session,
}

/// Enters the page's isolate and context: binds `$scope`.
macro_rules! enter {
    ($page:expr, $locker:ident, $scope:ident) => {
        let _entered = Realm::enter(&$page.realm);
        let mut $locker = $page.session.isolate.lock();
        v8::scope!(let handle_scope, &mut *$locker);
        let context = v8::Local::new(handle_scope, &$page.context);
        let $scope = &mut v8::ContextScope::new(handle_scope, context);
    };
}

impl Page {
    /// Creates the JavaScript side of a parsed document: a context whose
    /// global object is the page's `Window`, with the interfaces of the
    /// bindings on it. No script of the page has run yet.
    ///
    /// # Errors
    ///
    /// Fails if the isolate cannot be created (see [`Session::new`]).
    pub fn new(document: Document, url: Url, options: PageOptions) -> Result<Self, JsError> {
        let session = Session::new(None)?;
        let realm = Rc::new(Realm::new(document, url, options.user_agent, options.time_origin_ms));
        let context = {
            let mut locker = session.isolate.lock();
            // Microtasks run when the host says so: after each script and task.
            locker.set_microtasks_policy(v8::MicrotasksPolicy::Explicit);
            locker.set_host_import_module_dynamically_callback(modules::dynamic_import_callback);
            locker.set_promise_reject_callback(modules::promise_reject_callback);
            locker.add_message_listener(modules::message_callback);
            locker.set_host_initialize_import_meta_object_callback(modules::import_meta_callback);
            v8::scope!(let scope, &mut *locker);
            let templates = build_templates(scope);
            let global_template = templates[GLOBAL_INTERFACE as usize].instance_template(scope);
            install_named_elements(global_template);
            let context = v8::Context::new(
                scope,
                v8::ContextOptions {
                    global_template: Some(global_template),
                    ..v8::ContextOptions::default()
                },
            );
            realm.set_templates(
                templates
                    .iter()
                    .map(|template| v8::Global::new(scope, *template))
                    .collect(),
            );
            let scope = &mut v8::ContextScope::new(scope, context);
            let global = context.global(scope);
            for interface in InterfaceId::ALL {
                let constructor = templates[interface as usize].get_function(scope);
                let name = v8::String::new(scope, interface.name());
                if let (Some(constructor), Some(name)) = (constructor, name) {
                    // Interface objects are not enumerable, as in browsers.
                    let _ = global.define_own_property(
                        scope,
                        name.into(),
                        constructor.into(),
                        v8::PropertyAttribute::DONT_ENUM,
                    );
                }
            }
            install_namespaces(scope, global);
            host::install(scope, global);
            v8::Global::new(scope, context)
        };
        let mut page = Self {
            realm,
            context,
            session,
        };
        if let Err(message) = page.run_script(PRELUDE, "perceo:prelude.js", None) {
            return Err(JsError::Exception { message });
        }
        Ok(page)
    }

    /// Compiles and runs a classic script, then the microtasks it queued.
    /// `element` is the `<script>` element it came from, for
    /// `document.currentScript`.
    ///
    /// # Errors
    ///
    /// Returns the message of a compile error or an uncaught exception. The
    /// page stays usable: a script that throws does not stop the others.
    pub fn run_script(&mut self, source: &str, name: &str, element: Option<NodeId>) -> Result<(), String> {
        if let Some(element) = element {
            self.realm.started_scripts.borrow_mut().insert(element.get());
        }
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        realm.current_script.set(element);
        *realm.running.borrow_mut() = format!("the script {name}");
        let outcome = {
            v8::tc_scope!(let tc, scope);
            let compiled = v8::String::new(tc, source).and_then(|code| {
                let resource = v8::String::new(tc, name)?;
                let origin =
                    v8::ScriptOrigin::new(tc, resource.into(), 0, 0, false, 0, None, false, false, false, None);
                let mut source = v8::script_compiler::Source::new(code, Some(&origin));
                v8::script_compiler::compile(
                    tc,
                    &mut source,
                    v8::script_compiler::CompileOptions::NoCompileOptions,
                    v8::script_compiler::NoCacheReason::NoReason,
                )
            });
            match compiled.and_then(|script| script.run(tc)) {
                Some(_) => Ok(()),
                None => {
                    realm.report_exception(tc);
                    Err(last_error(&realm))
                }
            }
        };
        realm.current_script.set(None);
        scope.perform_microtask_checkpoint();
        outcome
    }

    /// Adds an import map (the text of a `<script type="importmap">`), whose
    /// relative addresses are relative to `base`. It holds for the modules
    /// compiled after it; what an earlier map said stays.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with a map that is not one; it adds nothing.
    pub fn add_import_map(&mut self, json: &str, base: &Url) -> Result<(), String> {
        let added = self.realm.import_map.borrow_mut().add(json, base);
        if let Err(message) = &added {
            self.realm.record_error(format!("Uncaught TypeError: {message}"));
        }
        added
    }

    /// Compiles an ES module fetched from `url` and adds it to the page's
    /// module map. Returns the absolute URLs of the modules it imports, for
    /// the host to load before [`Page::run_module`]. Compiling a URL twice
    /// returns the first compilation's imports.
    ///
    /// # Errors
    ///
    /// Returns the message of a syntax error, or of an import that cannot
    /// be resolved (a bare specifier no import map names).
    pub fn compile_module(&mut self, url: &str, source: &str) -> Result<Vec<String>, String> {
        let base = Url::parse(url).map_err(|err| format!("'{url}' is not a valid module URL: {err}"))?;
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        v8::tc_scope!(let tc, scope);
        compiled_imports(tc, &realm, url, &base, source)
    }

    /// True if a module was compiled from `url`.
    pub fn has_module(&self, url: &str) -> bool {
        self.realm.has_module(url)
    }

    /// Links and runs the module compiled from `url` (every module it
    /// imports, directly or not, must have been compiled), then the
    /// microtasks it queued.
    ///
    /// # Errors
    ///
    /// Returns the message of a link error or of an exception the module
    /// threw. Top-level `await` that rejects later is reported in
    /// [`Page::errors`] only.
    pub fn run_module(&mut self, url: &str) -> Result<(), String> {
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        let outcome = {
            v8::tc_scope!(let tc, scope);
            match realm.module(tc, url) {
                None => Err(format!("module {url} was not compiled")),
                Some(module) => evaluate(tc, &realm, module).map(|_| ()),
            }
        };
        scope.perform_microtask_checkpoint();
        outcome
    }

    /// The `import()` calls made since the last call: for each, the host
    /// loads the module graph and then calls [`Page::finish_import`].
    pub fn take_imports(&mut self) -> Vec<ImportRequest> {
        std::mem::take(&mut *self.realm.imports.borrow_mut())
    }

    /// Settles the promise of an `import()`: with the module's namespace
    /// once its graph has loaded (the module is linked and run here), or
    /// with a `TypeError` carrying `outcome`'s message.
    pub fn finish_import(&mut self, request: &ImportRequest, outcome: Result<(), String>) {
        let Some(resolver) = self.realm.import_waiters.borrow_mut().remove(&request.id) else {
            return;
        };
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        {
            v8::tc_scope!(let tc, scope);
            let resolver = v8::Local::new(tc, &resolver);
            let module = outcome.and_then(|()| {
                realm
                    .module(tc, &request.url)
                    .ok_or_else(|| format!("module {} was not compiled", request.url))
            });
            let settled = module.and_then(|module| {
                let evaluation = evaluate(tc, &realm, module)?;
                Ok((module.get_module_namespace(), evaluation))
            });
            match settled {
                Ok((namespace, Some(pending))) => {
                    // Top-level await: the import settles when evaluation does.
                    let pending = v8::Local::new(tc, &pending);
                    let chained = then_value(tc, pending, namespace);
                    match chained {
                        Some(chained) => drop(resolver.resolve(tc, chained.into())),
                        None => realm.report_exception(tc),
                    }
                }
                Ok((namespace, _)) => drop(resolver.resolve(tc, namespace)),
                Err(message) => {
                    let text = v8::String::new(tc, &message).unwrap_or_else(|| v8::String::empty(tc));
                    let exception = v8::Exception::type_error(tc, text);
                    let _ = resolver.reject(tc, exception);
                }
            }
        }
        scope.perform_microtask_checkpoint();
    }

    /// Answers a request from [`Page::take_requests`]: calls back into the
    /// `fetch` or `XMLHttpRequest` that made it, then runs microtasks. An
    /// `Err` is a network error, with its message.
    pub fn deliver(&mut self, id: u32, outcome: Result<HostResponse, String>) {
        let Some(settle) = self.realm.waiters.borrow_mut().remove(&id) else {
            return;
        };
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        {
            v8::tc_scope!(let tc, scope);
            let settle = v8::Local::new(tc, &settle);
            let arguments: Vec<v8::Local<'_, v8::Value>> = match outcome {
                Ok(response) => {
                    let status = v8::Integer::new(tc, i32::from(response.status)).into();
                    let url = js_string(tc, &response.url).into();
                    let pairs: Vec<v8::Local<'_, v8::Value>> = response
                        .headers
                        .iter()
                        .map(|(name, value)| {
                            let pair = [js_string(tc, name).into(), js_string(tc, value).into()];
                            v8::Array::new_with_elements(tc, &pair).into()
                        })
                        .collect();
                    let headers = v8::Array::new_with_elements(tc, &pairs).into();
                    let length = response.body.len();
                    let store = v8::ArrayBuffer::new_backing_store_from_vec(response.body).make_shared();
                    let buffer = v8::ArrayBuffer::with_backing_store(tc, &store);
                    let bytes = match v8::Uint8Array::new(tc, buffer, 0, length) {
                        Some(bytes) => bytes.into(),
                        None => v8::undefined(tc).into(),
                    };
                    vec![status, url, headers, bytes]
                }
                Err(message) => vec![v8::Integer::new(tc, 0).into(), js_string(tc, &message).into()],
            };
            let receiver = v8::undefined(tc).into();
            if settle.call(tc, receiver, &arguments).is_none() {
                realm.report_exception(tc);
            }
        }
        scope.perform_microtask_checkpoint();
    }

    /// True if the page has handed the host something not yet taken: a
    /// request, an `import()`, an inserted script or link.
    pub fn has_host_work(&self) -> bool {
        !self.realm.requests.borrow().is_empty()
            || !self.realm.imports.borrow().is_empty()
            || !self.realm.inserted_scripts.borrow().is_empty()
            || !self.realm.inserted_links.borrow().is_empty()
    }

    /// How many requests and imports the page is waiting on.
    pub fn pending_requests(&self) -> usize {
        self.realm.waiters.borrow().len() + self.realm.import_waiters.borrow().len()
    }

    /// A handle another thread can use to stop this page's JavaScript.
    pub fn interrupter(&self) -> Interrupter {
        Interrupter(self.session.isolate.thread_safe_handle())
    }

    /// Runs the microtasks that are queued (promise reactions, `queueMicrotask`).
    pub fn run_microtasks(&mut self) {
        enter!(self, locker, scope);
        scope.perform_microtask_checkpoint();
    }

    /// Dispatches an event the engine itself originates (`DOMContentLoaded`,
    /// `load`), then runs microtasks. Returns false if a listener cancelled it.
    pub fn fire_event(&mut self, target: EventTarget, kind: &str, bubbles: bool, cancelable: bool) -> bool {
        enter!(self, locker, scope);
        let not_cancelled = {
            let Some(mut cx) = Cx::enter(scope) else {
                return true;
            };
            let target_object = match target {
                EventTarget::Window => Some(cx.scope.get_current_context().global(cx.scope)),
                EventTarget::Document => {
                    let root = cx.realm.document.borrow().root();
                    cx.realm.wrap(cx.scope, root)
                }
                EventTarget::Node(node) => cx.realm.wrap(cx.scope, node),
            };
            let Some(target_object) = target_object else {
                return true;
            };
            let dispatched = crate::bindings::fire(&mut cx, target_object, kind, bubbles, cancelable);
            dispatched.unwrap_or(true)
        };
        scope.perform_microtask_checkpoint();
        not_cancelled
    }

    /// Dispatches a keyboard event (`keydown`, `keypress` or `keyup`) at a
    /// node, then runs microtasks. Returns false if a listener cancelled it.
    pub fn fire_key_event(&mut self, target: NodeId, kind: &str, key: &Key) -> bool {
        enter!(self, locker, scope);
        let not_cancelled = {
            let Some(mut cx) = Cx::enter(scope) else {
                return true;
            };
            let Some(target_object) = cx.realm.wrap(cx.scope, target) else {
                return true;
            };
            crate::bindings::fire_key(&mut cx, target_object, kind, key).unwrap_or(true)
        };
        scope.perform_microtask_checkpoint();
        not_cancelled
    }

    /// Sets `document.readyState` and fires `readystatechange` on the document.
    pub fn set_ready_state(&mut self, state: ReadyState) {
        if self.realm.ready_state.replace(state) != state {
            self.fire_event(EventTarget::Document, "readystatechange", false, false);
        }
    }

    /// The page's clock: virtual milliseconds since the navigation started.
    pub fn clock_ms(&self) -> f64 {
        self.realm.clock.get()
    }

    /// Moves the page's clock forward to `now_ms`. The clock never goes back.
    pub fn advance_clock_to(&self, now_ms: f64) {
        if now_ms > self.realm.clock.get() {
            self.realm.clock.set(now_ms);
        }
    }

    /// The timer that is due first, if any.
    pub fn next_timer(&self) -> Option<NextTimer> {
        self.realm
            .timers
            .borrow()
            .next()
            .map(|(due_ms, kind, fired)| NextTimer { due_ms, kind, fired })
    }

    /// When the first one-shot timer (`setTimeout`) is due, in virtual
    /// milliseconds, if any: unlike intervals and animation frames, one is
    /// work the page has said it will do.
    pub fn next_timeout_ms(&self) -> Option<f64> {
        self.realm.timers.borrow().next_timeout()
    }

    /// How many timers are pending.
    pub fn pending_timers(&self) -> usize {
        self.realm.timers.borrow().len()
    }

    /// Runs the first timer that is due at the page's clock, and the
    /// microtasks after it. Returns false if none was due.
    pub fn run_due_timer(&mut self) -> bool {
        let now = self.realm.clock.get();
        let Some(mut timer) = self.realm.timers.borrow_mut().take_due(now) else {
            return false;
        };
        self.realm.timers.borrow_mut().start_running(timer.id);
        enter!(self, locker, scope);
        let realm = Rc::clone(&self.realm);
        {
            v8::tc_scope!(let tc, scope);
            let callback = v8::Local::new(tc, &timer.callback);
            let receiver: v8::Local<'_, v8::Value> = tc.get_current_context().global(tc).into();
            if let Ok(function) = v8::Local::<v8::Function>::try_from(callback) {
                let origin = function
                    .get_script_origin(tc)
                    .resource_name()
                    .filter(|name| !name.is_undefined())
                    .map(|name| name.to_rust_string_lossy(tc))
                    .unwrap_or_default();
                let line = function.get_script_line_number().map_or(0, |line| line + 1);
                *realm.running.borrow_mut() = format!("a {:?} callback defined at {origin}:{line}", timer.kind);
                let arguments: Vec<v8::Local<'_, v8::Value>> = if timer.kind == TimerKind::AnimationFrame {
                    // A frame callback receives the time of the frame.
                    vec![v8::Number::new(tc, now).into()]
                } else {
                    timer
                        .arguments
                        .iter()
                        .map(|argument| v8::Local::new(tc, argument))
                        .collect()
                };
                if function.call(tc, receiver, &arguments).is_none() {
                    realm.report_exception(tc);
                }
            } else if callback.is_string() {
                // `setTimeout("code", n)`: the string is run as a script.
                let ran = v8::Local::<v8::String>::try_from(callback)
                    .ok()
                    .and_then(|code| v8::Script::compile(tc, code, None))
                    .and_then(|script| script.run(tc));
                if ran.is_none() {
                    realm.report_exception(tc);
                }
            }
        }
        let cleared = realm.timers.borrow_mut().finish_running();
        if timer.kind == TimerKind::Interval && !cleared {
            timer.fired += 1;
            let due = now + timer.period;
            realm.timers.borrow_mut().reschedule(timer, due);
        }
        scope.perform_microtask_checkpoint();
        true
    }

    /// The requests the page has made since the last call (`fetch`, `import()`).
    pub fn take_requests(&mut self) -> Vec<HostRequest> {
        std::mem::take(&mut *self.realm.requests.borrow_mut())
    }

    /// The `<script>` elements scripts have inserted since the last call,
    /// for the host to load and run.
    pub fn take_inserted_scripts(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut *self.realm.inserted_scripts.borrow_mut())
    }

    /// True if an inserted script runs as soon as it arrives; false if it
    /// runs in insertion order with the other such scripts (HTML: a
    /// script-inserted script with neither `async` nor "force async").
    pub fn script_is_async(&self, script: NodeId) -> bool {
        self.realm.force_async.borrow().contains(&script.get())
            || self.realm.document.borrow().attribute(script, "async").is_some()
    }

    /// The `<link>` elements scripts have inserted since the last call that
    /// load a stylesheet or preload a resource, for the host to fire their
    /// `load` (or `error`) event.
    pub fn take_inserted_links(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut *self.realm.inserted_links.borrow_mut())
    }

    /// How many times scripts have changed the document so far.
    pub fn mutations(&self) -> u64 {
        self.realm.mutations.get()
    }

    /// The document as it is now.
    pub fn document(&self) -> Ref<'_, Document> {
        self.realm.document.borrow()
    }

    /// The page's address (a script may have changed its fragment).
    pub fn url(&self) -> Url {
        self.realm.url.borrow().clone()
    }

    /// The URL the page's relative addresses resolve against, as its
    /// `<base>` elements are now.
    pub fn base_url(&self) -> Url {
        self.realm.base_url()
    }

    /// What scripts wrote to the console, oldest first.
    pub fn console(&self) -> Vec<ConsoleMessage> {
        self.realm.console.borrow().clone()
    }

    /// Uncaught exceptions, then promises rejected with no handler, oldest first.
    pub fn errors(&self) -> Vec<String> {
        let mut errors = self.realm.errors.borrow().clone();
        errors.extend(self.realm.unhandled.borrow().iter().map(|(_, text)| text.clone()));
        errors
    }

    /// The address a script asked to navigate to, if any (not followed yet).
    pub fn navigation_request(&self) -> Option<String> {
        self.realm.navigation_request.borrow().clone()
    }

    /// Takes the address a script asked to navigate to, so that the host
    /// can follow it once and a later request is seen as new.
    pub fn take_navigation_request(&mut self) -> Option<String> {
        self.realm.navigation_request.borrow_mut().take()
    }

    /// Changes the document from the host (an agent typing into a field),
    /// counted as a change to the document like a script's. Nothing runs:
    /// the host fires whatever events should follow.
    pub fn edit_document<R>(&mut self, edit: impl FnOnce(&mut Document) -> R) -> R {
        let result = edit(&mut self.realm.document.borrow_mut());
        self.realm.mutated();
        result
    }

    /// How many nodes have a JavaScript wrapper.
    pub fn wrapper_count(&self) -> usize {
        self.realm.wrapper_count()
    }

    /// V8's accounting of this page's isolate.
    pub fn heap_stats(&mut self) -> crate::HeapStats {
        self.session.heap_stats()
    }

    /// Ends the page and returns its document as scripts left it.
    pub fn into_document(self) -> Document {
        let document = std::mem::take(&mut *self.realm.document.borrow_mut());
        drop(self);
        document
    }
}

/// Compiles (once) the module at `url` and lists the URLs it imports.
fn compiled_imports(
    tc: &mut v8::PinnedRef<'_, v8::TryCatch<'_, '_, v8::HandleScope<'_>>>,
    realm: &Realm,
    url: &str,
    base: &Url,
    source: &str,
) -> Result<Vec<String>, String> {
    let module = match realm.module(tc, url) {
        Some(module) => module,
        None => {
            let compiled = v8::String::new(tc, source).and_then(|code| {
                let resource = v8::String::new(tc, url)?;
                let origin = v8::ScriptOrigin::new(tc, resource.into(), 0, 0, false, 0, None, false, false, true, None);
                let mut source = v8::script_compiler::Source::new(code, Some(&origin));
                v8::script_compiler::compile_module(tc, &mut source)
            });
            let Some(module) = compiled else {
                realm.report_exception(tc);
                return Err(last_error(realm));
            };
            realm.add_module(tc, url, module);
            module
        }
    };
    let requests = module.get_module_requests();
    let mut imports = Vec::with_capacity(requests.length());
    for index in 0..requests.length() {
        let request = requests
            .get(tc, index)
            .and_then(|data| v8::Local::<v8::ModuleRequest>::try_from(data).ok());
        let Some(request) = request else { continue };
        let specifier = request.get_specifier().to_rust_string_lossy(tc);
        let resolved = realm.import_map.borrow().resolve(&specifier, base)?;
        imports.push(resolved.to_string());
    }
    Ok(imports)
}

/// The last uncaught error the realm recorded, as the error of a call.
fn last_error(realm: &Realm) -> String {
    realm
        .errors
        .borrow()
        .last()
        .cloned()
        .unwrap_or_else(|| String::from("the script failed"))
}

fn js_string<'s>(scope: &mut v8::PinScope<'s, '_>, text: &str) -> v8::Local<'s, v8::String> {
    v8::String::new(scope, text).unwrap_or_else(|| v8::String::empty(scope))
}

/// Links (if needed) and evaluates `module`. Returns the promise of an
/// evaluation still pending (top-level `await`); a rejected one is an error.
fn evaluate(
    tc: &mut v8::PinnedRef<'_, v8::TryCatch<'_, '_, v8::HandleScope<'_>>>,
    realm: &Realm,
    module: v8::Local<'_, v8::Module>,
) -> Result<Option<v8::Global<v8::Promise>>, String> {
    if module.get_status() == v8::ModuleStatus::Uninstantiated
        && module.instantiate_module(tc, modules::resolve_callback).is_none()
    {
        realm.report_exception(tc);
        return Err(last_error(realm));
    }
    if module.get_status() == v8::ModuleStatus::Errored {
        let text = module.get_exception().to_rust_string_lossy(tc);
        return Err(text);
    }
    let Some(result) = module.evaluate(tc) else {
        realm.report_exception(tc);
        return Err(last_error(realm));
    };
    let Ok(promise) = v8::Local::<v8::Promise>::try_from(result) else {
        return Ok(None);
    };
    match promise.state() {
        v8::PromiseState::Rejected => {
            let text = promise.result(tc).to_rust_string_lossy(tc);
            realm.record_error(text.clone());
            Err(text)
        }
        v8::PromiseState::Pending => Ok(Some(v8::Global::new(tc, promise))),
        v8::PromiseState::Fulfilled => Ok(None),
    }
}

/// `promise.then(() => value)`.
fn then_value<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    promise: v8::Local<'s, v8::Promise>,
    value: v8::Local<'s, v8::Value>,
) -> Option<v8::Local<'s, v8::Promise>> {
    let code = v8::String::new(scope, "(promise, value) => promise.then(() => value)")?;
    let function = v8::Script::compile(scope, code, None)?.run(scope)?;
    let function = v8::Local::<v8::Function>::try_from(function).ok()?;
    let receiver = v8::undefined(scope).into();
    let result = function.call(scope, receiver, &[promise.into(), value])?;
    v8::Local::<v8::Promise>::try_from(result).ok()
}

impl Drop for Page {
    fn drop(&mut self) {
        // Release every handle into V8 while this thread holds the isolate.
        let _locker = self.session.isolate.lock();
        self.realm.release();
    }
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("url", &self.realm.url.borrow().as_str())
            .field("nodes", &self.realm.document.borrow().node_count())
            .field("wrappers", &self.realm.wrapper_count())
            .finish_non_exhaustive()
    }
}
