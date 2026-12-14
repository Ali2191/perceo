//! `CustomEvent`: an event that carries a value.

use super::event;
use crate::bindings::prelude::*;

pub(crate) fn constructor<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    kind: String,
    init: Option<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let state = event::initialize(cx, this, InterfaceId::CustomEvent, &kind, init, false)?;
    let dictionary = init.and_then(|init| v8::Local::<v8::Object>::try_from(init).ok());
    let detail = match dictionary {
        Some(dictionary) => cx.get(dictionary, "detail").ok_or(Throw::Pending)?,
        None => v8::null(cx.scope).into(),
    };
    let detail = if detail.is_undefined() {
        v8::null(cx.scope).into()
    } else {
        detail
    };
    cx.set(state, "detail", detail);
    Ok(())
}

pub(crate) fn detail<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    let state = state_of(cx, this)
        .and_then(|state| v8::Local::<v8::Object>::try_from(state).ok())
        .ok_or_else(|| Throw::Type(String::from("Illegal invocation")))?;
    cx.get(state, "detail").ok_or(Throw::Pending)
}
