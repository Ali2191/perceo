//! The engine's own native functions, for the prelude only.
//!
//! Some web APIs (`URL`, `TextEncoder`, `fetch`, `XMLHttpRequest`, storage,
//! `history`) are simpler and safer to write in JavaScript over a handful of
//! primitives than as generated bindings with hand-written state. Those
//! primitives are here. [`install`] puts them on the global object as
//! `__perceo`; the prelude takes them into its closure and deletes the
//! property before any page script runs, so pages never see them.
//!
//! Each function checks its arguments itself: the prelude is the only
//! caller, but a mistake there must throw, not misbehave.

use url::Url;

use super::support::{throw, Cx, Throw};

/// The name the primitives are installed under, until the prelude removes them.
pub(crate) const GLOBAL_NAME: &str = "__perceo";

/// Creates the primitives object on `global`.
pub(crate) fn install<'s>(scope: &mut v8::PinScope<'s, '_>, global: v8::Local<'s, v8::Object>) {
    use super::support::{namespace_function as function, namespace_install};
    let object = v8::Object::new(scope);
    function(scope, object, "userAgent", user_agent, 0);
    function(scope, object, "urlParse", url_parse, 2);
    function(scope, object, "urlSet", url_set, 3);
    function(scope, object, "utf8Encode", utf8_encode, 1);
    function(scope, object, "utf8Decode", utf8_decode, 2);
    function(scope, object, "request", request, 5);
    function(scope, object, "replaceUrl", replace_url, 1);
    function(scope, object, "randomBytes", random_bytes, 1);
    namespace_install(scope, global, GLOBAL_NAME, object);
}

type Args<'s> = v8::FunctionCallbackArguments<'s>;
type Rv<'s> = v8::ReturnValue<'s, v8::Value>;

fn string_arg(cx: &mut Cx<'_, '_, '_>, args: &Args<'_>, index: i32) -> Option<String> {
    let value = args.get(index);
    let text = value.to_string(cx.scope)?;
    Some(text.to_rust_string_lossy(cx.scope))
}

/// `userAgent()`: the user agent the page was fetched with.
fn user_agent<'s>(scope: &mut v8::PinScope<'s, '_>, _: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let text = cx.realm.user_agent.clone();
    let value = cx.string(&text);
    rv.set(value.into());
}

/// The components of a URL, in the order the prelude reads them.
fn components<'s>(cx: &mut Cx<'_, 's, '_>, url: &Url) -> v8::Local<'s, v8::Value> {
    use url::quirks;
    let parts = [
        quirks::href(url).to_owned(),
        quirks::origin(url),
        quirks::protocol(url).to_owned(),
        quirks::username(url).to_owned(),
        quirks::password(url).to_owned(),
        quirks::host(url).to_owned(),
        quirks::hostname(url).to_owned(),
        quirks::port(url).to_owned(),
        quirks::pathname(url).to_owned(),
        quirks::search(url).to_owned(),
        quirks::hash(url).to_owned(),
    ];
    let values: Vec<v8::Local<'s, v8::Value>> = parts.iter().map(|part| cx.string(part).into()).collect();
    v8::Array::new_with_elements(cx.scope, &values).into()
}

/// `urlParse(input, base?)`: the components of the parsed URL, or `null`.
fn url_parse<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some(input) = string_arg(&mut cx, &args, 0) else {
        return;
    };
    let base = if args.get(1).is_null_or_undefined() {
        None
    } else {
        let Some(base) = string_arg(&mut cx, &args, 1) else {
            return;
        };
        match Url::parse(&base) {
            Ok(base) => Some(base),
            Err(_) => {
                rv.set_null();
                return;
            }
        }
    };
    match Url::options().base_url(base.as_ref()).parse(&input) {
        Ok(url) => {
            let value = components(&mut cx, &url);
            rv.set(value);
        }
        Err(_) => rv.set_null(),
    }
}

/// `urlSet(href, component, value)`: the components after setting one; a
/// setter the URL Standard ignores leaves the URL as it was.
fn url_set<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    use url::quirks;
    let Some(mut cx) = Cx::enter(scope) else { return };
    let (Some(href), Some(component), Some(value)) = (
        string_arg(&mut cx, &args, 0),
        string_arg(&mut cx, &args, 1),
        string_arg(&mut cx, &args, 2),
    ) else {
        return;
    };
    let Ok(mut url) = Url::parse(&href) else {
        throw(&mut cx, Throw::Type(format!("'{href}' is not a valid URL")));
        return;
    };
    match component.as_str() {
        "href" => {
            if quirks::set_href(&mut url, &value).is_err() {
                throw(&mut cx, Throw::Type(format!("'{value}' is not a valid URL")));
                return;
            }
        }
        "protocol" => drop(quirks::set_protocol(&mut url, &value)),
        "username" => drop(quirks::set_username(&mut url, &value)),
        "password" => drop(quirks::set_password(&mut url, &value)),
        "host" => drop(quirks::set_host(&mut url, &value)),
        "hostname" => drop(quirks::set_hostname(&mut url, &value)),
        "port" => drop(quirks::set_port(&mut url, &value)),
        "pathname" => quirks::set_pathname(&mut url, &value),
        "search" => quirks::set_search(&mut url, &value),
        "hash" => quirks::set_hash(&mut url, &value),
        other => {
            throw(&mut cx, Throw::Type(format!("no URL component '{other}'")));
            return;
        }
    }
    let value = components(&mut cx, &url);
    rv.set(value);
}

/// The most bytes `crypto.getRandomValues` fills at once (Web Crypto's limit).
const MAX_RANDOM_BYTES: u32 = 65_536;

/// `randomBytes(n)`: a `Uint8Array` of `n` bytes from the operating
/// system's cryptographic source, for `crypto`.
fn random_bytes<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some(count) = args.get(0).uint32_value(cx.scope) else {
        return;
    };
    if count > MAX_RANDOM_BYTES {
        let message = format!("{count} bytes exceeds the {MAX_RANDOM_BYTES} that can be requested at once");
        throw(&mut cx, Throw::Dom("QuotaExceededError", message));
        return;
    }
    let mut bytes = vec![0; count as usize];
    if let Err(err) = getrandom::fill(&mut bytes) {
        throw(
            &mut cx,
            Throw::Dom("OperationError", format!("no random source: {err}")),
        );
        return;
    }
    let store = v8::ArrayBuffer::new_backing_store_from_vec(bytes).make_shared();
    let buffer = v8::ArrayBuffer::with_backing_store(cx.scope, &store);
    if let Some(array) = v8::Uint8Array::new(cx.scope, buffer, 0, count as usize) {
        rv.set(array.into());
    }
}

/// `utf8Encode(string)`: a `Uint8Array` of the string's UTF-8 bytes (lone
/// surrogates become U+FFFD, as `TextEncoder` does).
fn utf8_encode<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some(text) = string_arg(&mut cx, &args, 0) else {
        return;
    };
    let bytes = text.into_bytes();
    let length = bytes.len();
    let store = v8::ArrayBuffer::new_backing_store_from_vec(bytes).make_shared();
    let buffer = v8::ArrayBuffer::with_backing_store(cx.scope, &store);
    if let Some(array) = v8::Uint8Array::new(cx.scope, buffer, 0, length) {
        rv.set(array.into());
    }
}

/// The bytes of an `ArrayBuffer` or a view of one.
pub(crate) fn bytes_of(value: v8::Local<'_, v8::Value>) -> Option<Vec<u8>> {
    if let Ok(view) = v8::Local::<v8::ArrayBufferView>::try_from(value) {
        let mut bytes = vec![0; view.byte_length()];
        view.copy_contents(&mut bytes);
        return Some(bytes);
    }
    let buffer = v8::Local::<v8::ArrayBuffer>::try_from(value).ok()?;
    let length = buffer.byte_length();
    let mut bytes = vec![0; length];
    if length > 0 {
        let store = buffer.get_backing_store();
        for (target, cell) in bytes.iter_mut().zip(store.iter()) {
            *target = cell.get();
        }
    }
    Some(bytes)
}

/// `utf8Decode(bytes, fatal)`: the text; with `fatal`, invalid UTF-8 throws.
fn utf8_decode<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some(bytes) = bytes_of(args.get(0)) else {
        throw(
            &mut cx,
            Throw::Type(String::from("expected an ArrayBuffer or a view of one")),
        );
        return;
    };
    let fatal = args.get(1).boolean_value(cx.scope);
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) if fatal => {
            throw(&mut cx, Throw::Type(String::from("the data is not valid UTF-8")));
            return;
        }
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    let value = cx.string(&text);
    rv.set(value.into());
}

/// `request(method, url, headers, body, settle)`: asks the host for a
/// resource. `headers` is an array of `[name, value]` pairs; `body` is a
/// string or `null`. When the host answers, `settle` is called with
/// `(status, url, headers, bytes)`, or with `(0, message)` on a network
/// error. Returns the request's id.
fn request<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let (Some(method), Some(target)) = (string_arg(&mut cx, &args, 0), string_arg(&mut cx, &args, 1)) else {
        return;
    };
    let joined = cx.realm.url.borrow().join(&target);
    let resolved = match joined {
        Ok(url) => url.to_string(),
        Err(err) => {
            throw(&mut cx, Throw::Type(format!("'{target}' is not a valid URL: {err}")));
            return;
        }
    };
    let mut headers = Vec::new();
    if let Ok(list) = v8::Local::<v8::Array>::try_from(args.get(2)) {
        for index in 0..list.length() {
            let pair = list
                .get_index(cx.scope, index)
                .and_then(|pair| v8::Local::<v8::Array>::try_from(pair).ok());
            let Some(pair) = pair else { continue };
            let name = pair
                .get_index(cx.scope, 0)
                .map(|name| name.to_rust_string_lossy(cx.scope));
            let value = pair
                .get_index(cx.scope, 1)
                .map(|value| value.to_rust_string_lossy(cx.scope));
            if let (Some(name), Some(value)) = (name, value) {
                headers.push((name, value));
            }
        }
    }
    let body = if args.get(3).is_null_or_undefined() {
        None
    } else {
        let Some(body) = string_arg(&mut cx, &args, 3) else {
            return;
        };
        Some(body)
    };
    let Ok(settle) = v8::Local::<v8::Function>::try_from(args.get(4)) else {
        throw(&mut cx, Throw::Type(String::from("request: settle must be a function")));
        return;
    };
    let settle = v8::Global::new(cx.scope, settle);
    let id = cx
        .realm
        .request(resolved, method.to_ascii_uppercase(), headers, body, settle);
    rv.set_uint32(id);
}

/// `replaceUrl(url)`: `pushState`/`replaceState` changing the
/// document's address without a navigation. Only a same-origin address is
/// accepted, as the HTML Standard requires; returns false otherwise.
fn replace_url<'s>(scope: &mut v8::PinScope<'s, '_>, args: Args<'s>, mut rv: Rv<'s>) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some(target) = string_arg(&mut cx, &args, 0) else {
        return;
    };
    let resolved = cx.realm.url.borrow().join(&target);
    let accepted = match resolved {
        Ok(url) if url.origin() == cx.realm.url.borrow().origin() => {
            *cx.realm.url.borrow_mut() = url;
            true
        }
        _ => false,
    };
    rv.set_bool(accepted);
}
