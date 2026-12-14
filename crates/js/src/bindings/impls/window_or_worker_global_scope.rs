//! Timers, microtasks and the clock.

use crate::bindings::prelude::*;
use crate::realm::TimerKind;

/// Nested timers are clamped to 4 ms in browsers; a zero delay here is zero,
/// because the clock is virtual and nothing is gained by pretending.
fn schedule<'s>(
    cx: &mut Cx<'_, 's, '_>,
    kind: TimerKind,
    handler: v8::Local<'s, v8::Value>,
    timeout: Option<i32>,
    arguments: Vec<v8::Local<'s, v8::Value>>,
) -> Result<i32, Throw> {
    let delay = f64::from(timeout.unwrap_or(0).max(0));
    // An interval of zero would never let the clock advance.
    let period = if kind == TimerKind::Interval {
        delay.max(1.0)
    } else {
        0.0
    };
    let due = cx.realm.clock.get() + if kind == TimerKind::Interval { period } else { delay };
    let callback = v8::Global::new(cx.scope, handler);
    let arguments = arguments
        .into_iter()
        .map(|argument| v8::Global::new(cx.scope, argument))
        .collect();
    let id = cx.realm.timers.borrow_mut().add(kind, due, period, callback, arguments);
    Ok(id as i32)
}

pub(crate) fn set_timeout<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: Global,
    handler: v8::Local<'s, v8::Value>,
    timeout: Option<i32>,
    arguments: Vec<v8::Local<'s, v8::Value>>,
) -> Result<i32, Throw> {
    schedule(cx, TimerKind::Timeout, handler, timeout, arguments)
}

pub(crate) fn set_interval<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: Global,
    handler: v8::Local<'s, v8::Value>,
    timeout: Option<i32>,
    arguments: Vec<v8::Local<'s, v8::Value>>,
) -> Result<i32, Throw> {
    schedule(cx, TimerKind::Interval, handler, timeout, arguments)
}

pub(crate) fn clear_timeout(cx: &mut Cx<'_, '_, '_>, _this: Global, id: Option<i32>) -> Result<(), Throw> {
    if let Some(id) = id.and_then(|id| u32::try_from(id).ok()) {
        cx.realm.timers.borrow_mut().clear(id);
    }
    Ok(())
}

pub(crate) fn clear_interval(cx: &mut Cx<'_, '_, '_>, this: Global, id: Option<i32>) -> Result<(), Throw> {
    clear_timeout(cx, this, id)
}

pub(crate) fn queue_microtask<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: Global,
    callback: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let function = v8::Local::<v8::Function>::try_from(callback)
        .map_err(|_| Throw::Type(String::from("queueMicrotask: argument 1 is not a function")))?;
    cx.scope.enqueue_microtask(function);
    Ok(())
}

pub(crate) fn performance<'s>(cx: &mut Cx<'_, 's, '_>, _this: Global) -> Result<v8::Local<'s, v8::Object>, Throw> {
    cx.realm
        .singleton(cx.scope, InterfaceId::Performance)
        .ok_or(Throw::Pending)
}
