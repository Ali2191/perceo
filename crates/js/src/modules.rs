//! ES modules and the isolate's other callbacks: resolution of import
//! specifiers, the callbacks V8 makes for modules (resolving a static import
//! while a graph is instantiated, a dynamic `import()`, `import.meta`), and
//! the two that report errors no `TryCatch` sees (rejected promises with no
//! handler, exceptions thrown in microtasks).
//!
//! Loading is the host's: it fetches a module's source, hands it to
//! [`Page::compile_module`](crate::Page::compile_module), which reports the
//! modules it imports, fetches those in turn, and finally asks the page to
//! run the graph. Every module of a graph is therefore compiled before the
//! graph is instantiated, and resolving an import is a lookup in the map.
//!
//! Specifiers are URLs, or paths starting with `/`, `./` or `../`. Bare
//! specifiers (`import "react"`) need an import map, which is not supported:
//! they fail to resolve, as they do in a browser without one.

use std::rc::Rc;

use url::Url;

use crate::realm::{ImportRequest, Realm};

/// The URL `specifier` names, imported from a module or script at `referrer`.
pub(crate) fn resolve(specifier: &str, referrer: &Url) -> Result<Url, String> {
    let relative = specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../");
    if relative {
        return referrer
            .join(specifier)
            .map_err(|err| format!("cannot resolve '{specifier}' from {referrer}: {err}"));
    }
    match Url::parse(specifier) {
        Ok(url) => Ok(url),
        Err(_) => Err(format!(
            "cannot resolve the bare specifier '{specifier}': import maps are not supported"
        )),
    }
}

/// The resolve callback of `Module::instantiate_module`: the module a static
/// import names, from the page's module map.
pub(crate) fn resolve_callback<'s>(
    context: v8::Local<'s, v8::Context>,
    specifier: v8::Local<'s, v8::String>,
    _attributes: v8::Local<'s, v8::FixedArray>,
    referrer: v8::Local<'s, v8::Module>,
) -> Option<v8::Local<'s, v8::Module>> {
    // SAFETY: V8 calls this function while instantiating a module, on the
    // thread that holds the isolate's lock and inside that context: the one
    // case `CallbackScope` exists for. The scope is created here, used only
    // within this call, and dropped before returning.
    v8::callback_scope!(unsafe let scope, context);
    let realm = Realm::current()?;
    let specifier = specifier.to_rust_string_lossy(scope);
    let resolved = realm
        .module_url(scope, referrer)
        .ok_or_else(|| String::from("the importing module is not in the module map"))
        .and_then(|referrer| resolve(&specifier, &referrer));
    let found = match resolved {
        Ok(url) => realm.module(scope, url.as_str()),
        Err(message) => {
            throw_type_error(scope, &message);
            return None;
        }
    };
    if found.is_none() {
        throw_type_error(scope, &format!("module '{specifier}' was not loaded"));
    }
    found
}

fn throw_type_error(scope: &mut v8::PinScope<'_, '_>, message: &str) {
    if let Some(message) = v8::String::new(scope, message) {
        let exception = v8::Exception::type_error(scope, message);
        scope.throw_exception(exception);
    }
}

/// The callback for `import(specifier)`: a promise, settled when the host
/// has loaded the module graph (see `Page::finish_import`).
pub(crate) fn dynamic_import_callback<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    _host_defined_options: v8::Local<'s, v8::Data>,
    resource_name: v8::Local<'s, v8::Value>,
    specifier: v8::Local<'s, v8::String>,
    _attributes: v8::Local<'s, v8::FixedArray>,
) -> Option<v8::Local<'s, v8::Promise>> {
    let resolver = v8::PromiseResolver::new(scope)?;
    let promise = resolver.get_promise(scope);
    let Some(realm) = Realm::current() else {
        return Some(promise);
    };
    let specifier = specifier.to_rust_string_lossy(scope);
    let referrer =
        Url::parse(&resource_name.to_rust_string_lossy(scope)).unwrap_or_else(|_| realm.url.borrow().clone());
    match resolve(&specifier, &referrer) {
        Ok(url) => {
            let resolver = v8::Global::new(scope, resolver);
            queue_import(&realm, url, resolver);
        }
        Err(message) => {
            if let Some(message) = v8::String::new(scope, &message) {
                let exception = v8::Exception::type_error(scope, message);
                let _ = resolver.reject(scope, exception);
            }
        }
    }
    Some(promise)
}

fn queue_import(realm: &Rc<Realm>, url: Url, resolver: v8::Global<v8::PromiseResolver>) {
    let id = realm.next_import_id();
    realm.imports.borrow_mut().push(ImportRequest {
        id,
        url: url.to_string(),
    });
    realm.import_waiters.borrow_mut().insert(id, resolver);
}

/// Fills `import.meta` the first time a module reads it: `url` is the
/// address the module was fetched from (bundlers build chunk addresses with
/// `new URL(path, import.meta.url)`).
pub(crate) extern "C" fn import_meta_callback(
    context: v8::Local<'_, v8::Context>,
    module: v8::Local<'_, v8::Module>,
    meta: v8::Local<'_, v8::Object>,
) {
    // SAFETY: V8 calls this function synchronously while a module of this
    // context first reads `import.meta`, on the thread that holds the
    // isolate's lock: the case `CallbackScope` exists for. The scope lives
    // only within this call.
    v8::callback_scope!(unsafe let scope, context);
    let Some(realm) = Realm::current() else { return };
    let Some(url) = realm.module_url(scope, module) else {
        return;
    };
    let (Some(key), Some(value)) = (v8::String::new(scope, "url"), v8::String::new(scope, url.as_str())) else {
        return;
    };
    let _ = meta.create_data_property(scope, key.into(), value.into());
}

/// The isolate's message listener: an exception no `TryCatch` caught (one
/// thrown in a microtask). Without a listener V8 prints it to standard
/// output, into the middle of what the engine prints.
pub(crate) extern "C" fn message_callback(message: v8::Local<'_, v8::Message>, exception: v8::Local<'_, v8::Value>) {
    // SAFETY: V8 calls this function synchronously while reporting an
    // exception, on the thread that holds the isolate's lock and inside the
    // context it was thrown in: the case `CallbackScope` exists for. The
    // scope lives only within this call.
    v8::callback_scope!(unsafe let scope, message);
    let Some(realm) = Realm::current() else { return };
    let what = describe(scope, exception);
    let resource = message
        .get_script_resource_name(scope)
        .filter(|name| !name.is_undefined())
        .map(|name| name.to_rust_string_lossy(scope))
        .unwrap_or_default();
    let line = message.get_line_number(scope).unwrap_or(0);
    let text = if resource.is_empty() || what.contains(&resource) {
        format!("Uncaught {what}")
    } else {
        format!("Uncaught {what} ({resource}:{line})")
    };
    realm.record_error(text);
}

/// The isolate's promise-reject callback: keeps the reasons of promises
/// rejected with no handler, for `Page::errors`.
pub(crate) extern "C" fn promise_reject_callback(message: v8::PromiseRejectMessage<'_>) {
    // SAFETY: V8 calls this function synchronously, on the thread that holds
    // the isolate's lock and inside the context of the rejected promise: the
    // case `CallbackScope` exists for. The scope lives only within this call.
    v8::callback_scope!(unsafe let scope, &message);
    let Some(realm) = Realm::current() else { return };
    let promise = message.get_promise();
    match message.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => {
            let reason = message
                .get_value()
                .map(|value| describe(scope, value))
                .unwrap_or_else(|| String::from("undefined"));
            let mut unhandled = realm.unhandled.borrow_mut();
            // A page in a rejection loop must not grow the list without bound.
            if unhandled.len() < 200 {
                unhandled.push((
                    v8::Global::new(scope, promise),
                    format!("Uncaught (in promise) {reason}"),
                ));
            }
        }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => {
            realm
                .unhandled
                .borrow_mut()
                .retain(|(rejected, _)| v8::Local::new(scope, rejected) != promise);
        }
        v8::PromiseRejectEvent::PromiseRejectAfterResolved | v8::PromiseRejectEvent::PromiseResolveAfterResolved => {}
    }
}

/// A thrown value as text: an error's stack (its first lines) if it has one.
fn describe(scope: &mut v8::PinScope<'_, '_>, value: v8::Local<'_, v8::Value>) -> String {
    let stack = v8::Local::<v8::Object>::try_from(value).ok().and_then(|object| {
        let key = v8::String::new(scope, "stack")?;
        object.get(scope, key.into()).filter(|stack| stack.is_string())
    });
    let text = stack.unwrap_or(value).to_rust_string_lossy(scope);
    text.lines().take(3).collect::<Vec<_>>().join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specifiers_resolve_as_browsers_resolve_them() {
        let referrer = Url::parse("https://a.test/app/main.js").unwrap();
        let resolved = |specifier: &str| resolve(specifier, &referrer).map(String::from);
        assert_eq!(resolved("./x.js").unwrap(), "https://a.test/app/x.js");
        assert_eq!(resolved("../y.js").unwrap(), "https://a.test/y.js");
        assert_eq!(resolved("/z.js?v=1").unwrap(), "https://a.test/z.js?v=1");
        assert_eq!(resolved("https://cdn.test/m.js").unwrap(), "https://cdn.test/m.js");
        assert!(resolved("react").unwrap_err().contains("import maps"));
        assert!(resolved("x.js").is_err(), "a bare file name is a bare specifier too");
    }
}
