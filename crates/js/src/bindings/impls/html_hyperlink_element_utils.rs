//! `href` and `target` of `<a>` and `<area>`: reading `href` gives the
//! resolved URL (or the attribute as written if it does not parse);
//! writing sets the attribute as given.

use url::Url;

use crate::bindings::prelude::*;

/// The element's resolved `href`, if it has one that parses.
pub(crate) fn url_of(cx: &Cx<'_, '_, '_>, this: NodeId) -> Option<Url> {
    let href = cx.realm.document.borrow().attribute(this, "href").map(str::to_owned)?;
    cx.realm.url.borrow().join(href.trim()).ok()
}

pub(crate) fn href(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    if let Some(url) = url_of(cx, this) {
        return Ok(url.to_string());
    }
    Ok(cx
        .realm
        .document
        .borrow()
        .attribute(this, "href")
        .unwrap_or("")
        .to_owned())
}

pub(crate) fn set_href(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    cx.realm.set_attribute(this, "href", &value)
}
