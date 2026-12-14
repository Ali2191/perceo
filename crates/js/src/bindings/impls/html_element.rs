//! `HTMLElement`: what is not a plain reflected attribute.

use super::event;
use crate::bindings::prelude::*;

pub(crate) fn hidden<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Value>, Throw> {
    let value = cx.realm.document.borrow().attribute(this, "hidden").map(str::to_owned);
    Ok(match value.as_deref() {
        None => v8::Boolean::new(cx.scope, false).into(),
        Some(text) if text.eq_ignore_ascii_case("until-found") => cx.string("until-found").into(),
        Some(_) => v8::Boolean::new(cx.scope, true).into(),
    })
}

pub(crate) fn set_hidden<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    if value.is_string() && value.to_rust_string_lossy(cx.scope).eq_ignore_ascii_case("until-found") {
        return cx.realm.set_attribute(this, "hidden", "until-found");
    }
    // The empty string counts as false here, unlike for other boolean attributes.
    let hide = if value.is_string() {
        !value.to_rust_string_lossy(cx.scope).is_empty()
    } else {
        value.boolean_value(cx.scope)
    };
    if hide {
        cx.realm.set_attribute(this, "hidden", "")
    } else {
        cx.realm.remove_attribute(this, "hidden")
    }
}

pub(crate) fn inner_text(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    // Without layout this is the text content: the rendered text's line
    // breaks and hidden parts are not worked out for scripts.
    Ok(cx.realm.document.borrow().text_content(this))
}

pub(crate) fn set_inner_text(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: NullToEmpty) -> Result<(), Throw> {
    super::node::set_text_content(cx, this, Some(value.0))
}

pub(crate) fn click(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<(), Throw> {
    let Some(target) = cx.realm.wrap(cx.scope, this) else {
        return Err(Throw::Pending);
    };
    let click = event::create(cx, "click", true, true)?;
    super::event_target::dispatch(cx, target, click)?;
    Ok(())
}
