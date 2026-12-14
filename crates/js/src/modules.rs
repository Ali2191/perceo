//! ES modules: the page's module map, resolution of import specifiers, and
//! the two callbacks V8 makes for modules (resolving a static import while
//! a graph is instantiated, and a dynamic `import()`).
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
