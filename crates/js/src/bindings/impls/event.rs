//! `Event`. Its fields are JavaScript values kept in the event object's
//! state slot, so an event costs nothing on the Rust side.

use crate::bindings::prelude::*;

fn state<'s>(cx: &mut Cx<'_, 's, '_>, event: v8::Local<'s, v8::Object>) -> Result<v8::Local<'s, v8::Object>, Throw> {
    state_of(cx, event)
        .and_then(|state| v8::Local::<v8::Object>::try_from(state).ok())
        .ok_or_else(|| Throw::Type(String::from("Illegal invocation")))
}

fn flag<'s>(cx: &mut Cx<'_, 's, '_>, event: v8::Local<'s, v8::Object>, key: &str) -> Result<bool, Throw> {
    let state = state(cx, event)?;
    Ok(cx.get(state, key).is_some_and(|value| value.boolean_value(cx.scope)))
}

fn set_flag<'s>(
    cx: &mut Cx<'_, 's, '_>,
    event: v8::Local<'s, v8::Object>,
    key: &str,
    value: bool,
) -> Result<(), Throw> {
    let state = state(cx, event)?;
    let value = v8::Boolean::new(cx.scope, value);
    cx.set(state, key, value.into());
    Ok(())
}

fn value<'s>(
    cx: &mut Cx<'_, 's, '_>,
    event: v8::Local<'s, v8::Object>,
    key: &str,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    let state = state(cx, event)?;
    cx.get(state, key).ok_or(Throw::Pending)
}

/// Gives `event` its state: the type and what the init dictionary says.
pub(crate) fn initialize<'s>(
    cx: &mut Cx<'_, 's, '_>,
    event: v8::Local<'s, v8::Object>,
    interface: InterfaceId,
    kind: &str,
    init: Option<v8::Local<'s, v8::Value>>,
    trusted: bool,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    Realm::brand(cx.scope, event, interface);
    let state = v8::Object::new(cx.scope);
    let dictionary = init.and_then(|init| v8::Local::<v8::Object>::try_from(init).ok());
    let kind = cx.string(kind);
    cx.set(state, "type", kind.into());
    for key in ["bubbles", "cancelable", "composed"] {
        let given = match dictionary {
            Some(dictionary) => cx.get(dictionary, key).ok_or(Throw::Pending)?.boolean_value(cx.scope),
            None => false,
        };
        let given = v8::Boolean::new(cx.scope, given);
        cx.set(state, key, given.into());
    }
    let nothing: v8::Local<'s, v8::Value> = v8::null(cx.scope).into();
    cx.set(state, "target", nothing);
    cx.set(state, "currentTarget", nothing);
    let zero = v8::Integer::new(cx.scope, 0);
    cx.set(state, "phase", zero.into());
    let trusted = v8::Boolean::new(cx.scope, trusted);
    cx.set(state, "trusted", trusted.into());
    let time = v8::Number::new(cx.scope, cx.realm.clock.get());
    cx.set(state, "time", time.into());
    set_state(event, state.into());
    Ok(state)
}

/// Creates an event the engine itself dispatches (`load`, `DOMContentLoaded`).
pub(crate) fn create<'s>(
    cx: &mut Cx<'_, 's, '_>,
    kind: &str,
    bubbles: bool,
    cancelable: bool,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let event = new_object(cx, InterfaceId::Event)?;
    let state = initialize(cx, event, InterfaceId::Event, kind, None, true)?;
    let bubbles = v8::Boolean::new(cx.scope, bubbles);
    cx.set(state, "bubbles", bubbles.into());
    let cancelable = v8::Boolean::new(cx.scope, cancelable);
    cx.set(state, "cancelable", cancelable.into());
    Ok(event)
}

pub(crate) fn constructor<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    kind: String,
    init: Option<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    initialize(cx, this, InterfaceId::Event, &kind, init, false).map(|_| ())
}

pub(crate) fn type_<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "type")
}

pub(crate) fn target<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "target")
}

pub(crate) fn src_element<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "target")
}

pub(crate) fn current_target<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "currentTarget")
}

pub(crate) fn event_phase<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "phase")
}

pub(crate) fn bubbles<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "bubbles")
}

pub(crate) fn cancelable<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "cancelable")
}

pub(crate) fn composed<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "composed")
}

pub(crate) fn default_prevented<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "canceled")
}

pub(crate) fn is_trusted<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "trusted")
}

pub(crate) fn time_stamp<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    value(cx, this, "time")
}

pub(crate) fn cancel_bubble<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    flag(cx, this, "stop")
}

pub(crate) fn set_cancel_bubble<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    value: bool,
) -> Result<(), Throw> {
    if value {
        set_flag(cx, this, "stop", true)?;
    }
    Ok(())
}

pub(crate) fn return_value<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<bool, Throw> {
    Ok(!flag(cx, this, "canceled")?)
}

pub(crate) fn set_return_value<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    value: bool,
) -> Result<(), Throw> {
    if !value {
        prevent_default(cx, this)?;
    }
    Ok(())
}

pub(crate) fn stop_propagation<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<(), Throw> {
    set_flag(cx, this, "stop", true)
}

pub(crate) fn stop_immediate_propagation<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<(), Throw> {
    set_flag(cx, this, "stop", true)?;
    set_flag(cx, this, "stopNow", true)
}

pub(crate) fn prevent_default<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<(), Throw> {
    if flag(cx, this, "cancelable")? {
        set_flag(cx, this, "canceled", true)?;
    }
    Ok(())
}

pub(crate) fn composed_path<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    // The target alone: enough for code that asks whether a click was inside an element.
    let target = value(cx, this, "target")?;
    let path = if target.is_null_or_undefined() {
        v8::Array::new(cx.scope, 0)
    } else {
        v8::Array::new_with_elements(cx.scope, &[target])
    };
    Ok(path.into())
}

pub(crate) fn init_event<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    kind: String,
    bubbles: Option<bool>,
    cancelable: Option<bool>,
) -> Result<(), Throw> {
    let state = state(cx, this)?;
    let kind = cx.string(&kind);
    cx.set(state, "type", kind.into());
    set_flag(cx, this, "bubbles", bubbles.unwrap_or(false))?;
    set_flag(cx, this, "cancelable", cancelable.unwrap_or(false))
}
