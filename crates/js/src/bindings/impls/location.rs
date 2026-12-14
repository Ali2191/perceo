//! `Location`: the page's address. Reading works; assigning records the
//! navigation a script asked for and does not perform it yet.

use url::Url;

use crate::bindings::prelude::*;

/// The location object: one per page, shared by `window` and `document`.
pub(crate) fn object<'s>(cx: &mut Cx<'_, 's, '_>) -> Result<v8::Local<'s, v8::Object>, Throw> {
    cx.realm
        .singleton(cx.scope, InterfaceId::Location)
        .ok_or(Throw::Pending)
}

/// A script asked to go to `target`.
pub(crate) fn navigate(cx: &mut Cx<'_, '_, '_>, target: &str) -> Result<(), Throw> {
    let resolved = cx
        .realm
        .url
        .borrow()
        .join(target)
        .map_err(|err| Throw::Dom("SyntaxError", format!("'{target}' is not a valid URL: {err}")))?;
    // A change of fragment alone is the same page.
    let mut current = cx.realm.url.borrow_mut();
    let same_page = {
        let mut a = current.clone();
        let mut b = resolved.clone();
        a.set_fragment(None);
        b.set_fragment(None);
        a == b
    };
    if same_page {
        *current = resolved;
    } else {
        drop(current);
        *cx.realm.navigation_request.borrow_mut() = Some(resolved.to_string());
    }
    Ok(())
}

fn with<T>(cx: &Cx<'_, '_, '_>, read: impl FnOnce(&Url) -> T) -> Result<T, Throw> {
    Ok(read(&cx.realm.url.borrow()))
}

type This<'s> = v8::Local<'s, v8::Object>;

pub(crate) fn href<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| url.to_string())
}

pub(crate) fn set_href<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    navigate(cx, &value)
}

pub(crate) fn origin<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| url.origin().ascii_serialization())
}

pub(crate) fn protocol<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| format!("{}:", url.scheme()))
}

pub(crate) fn host<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        (None, _) => String::new(),
    })
}

pub(crate) fn hostname<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| url.host_str().unwrap_or("").to_owned())
}

pub(crate) fn port<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| url.port().map(|port| port.to_string()).unwrap_or_default())
}

pub(crate) fn pathname<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| url.path().to_owned())
}

pub(crate) fn search<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| match url.query() {
        Some(query) if !query.is_empty() => format!("?{query}"),
        _ => String::new(),
    })
}

pub(crate) fn hash<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<String, Throw> {
    with(cx, |url| match url.fragment() {
        Some(fragment) if !fragment.is_empty() => format!("#{fragment}"),
        _ => String::new(),
    })
}

/// Setting a part of the address is a navigation to the address with that part changed.
fn set_part<'s>(cx: &mut Cx<'_, 's, '_>, change: impl FnOnce(&mut Url)) -> Result<(), Throw> {
    let mut target = cx.realm.url.borrow().clone();
    change(&mut target);
    navigate(cx, target.as_str())
}

pub(crate) fn set_protocol<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let _ = url.set_scheme(value.trim_end_matches(':'));
    })
}

pub(crate) fn set_host<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let (host, port) = match value.rsplit_once(':') {
            Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => (host, port.parse().ok()),
            _ => (value.as_str(), None),
        };
        let _ = url.set_host(Some(host));
        let _ = url.set_port(port);
    })
}

pub(crate) fn set_hostname<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let _ = url.set_host(Some(&value));
    })
}

pub(crate) fn set_port<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let _ = url.set_port(value.parse().ok());
    })
}

pub(crate) fn set_pathname<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| url.set_path(&value))
}

pub(crate) fn set_search<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let query = value.trim_start_matches('?');
        url.set_query((!query.is_empty()).then_some(query));
    })
}

pub(crate) fn set_hash<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, value: String) -> Result<(), Throw> {
    set_part(cx, |url| {
        let fragment = value.trim_start_matches('#');
        url.set_fragment((!fragment.is_empty()).then_some(fragment));
    })
}

pub(crate) fn assign<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, url: String) -> Result<(), Throw> {
    navigate(cx, &url)
}

pub(crate) fn replace<'s>(cx: &mut Cx<'_, 's, '_>, _this: This<'s>, url: String) -> Result<(), Throw> {
    navigate(cx, &url)
}

pub(crate) fn reload<'s>(_cx: &mut Cx<'_, 's, '_>, _this: This<'s>) -> Result<(), Throw> {
    Ok(())
}
