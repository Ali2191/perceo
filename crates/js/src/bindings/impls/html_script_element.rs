//! `HTMLScriptElement`'s members that the HTML IDL does not mark as plain
//! reflections (`src` and `text` take Trusted Types values, `async` has a
//! "force async" flag). Without Trusted Types, a trusted value is its text.

use super::node;
use crate::bindings::prelude::*;
use crate::bindings::support::reflect;

pub(crate) fn src(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    reflect::url(cx, this, "src")
}

pub(crate) fn set_src<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId, value: v8::Local<'s, v8::Value>) -> Result<(), Throw> {
    let text = String::from_js(cx, value)?;
    cx.realm.set_attribute(this, "src", &text)
}

/// `async`: true if the content attribute is present or the element's
/// "force async" flag is set (a script made it and no script has written
/// `async` since).
pub(crate) fn async_(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<bool, Throw> {
    Ok(reflect::boolean(cx, this, "async")? || cx.realm.force_async.borrow().contains(&this.get()))
}

/// Writing `async` clears "force async", then sets or removes the attribute.
pub(crate) fn set_async(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: bool) -> Result<(), Throw> {
    cx.realm.force_async.borrow_mut().remove(&this.get());
    reflect::set_boolean(cx, this, "async", value)
}

/// `text`: the script's source, the data of its text children.
pub(crate) fn text(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(node::text_content(cx, this)?.unwrap_or_default())
}

pub(crate) fn set_text<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let text = String::from_js(cx, value)?;
    node::set_text_content(cx, this, Some(text))
}
