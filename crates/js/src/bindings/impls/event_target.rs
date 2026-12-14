//! `EventTarget`: listeners and dispatch.
//!
//! A target's listeners are kept on its JavaScript object, under a private
//! key no script can see. They are then collected with the object and
//! nothing on the Rust side has to track them. A node that no script has
//! touched has no wrapper and therefore no listeners, so dispatch skips it
//! without creating one.

use crate::bindings::prelude::*;

/// The list of listeners on `target`: an array of `[type, callback, capture, once]`.
fn listeners<'s>(
    cx: &mut Cx<'_, 's, '_>,
    target: v8::Local<'s, v8::Object>,
    create: bool,
) -> Option<v8::Local<'s, v8::Array>> {
    let name = cx.string("perceo.listeners");
    let key = v8::Private::for_api(cx.scope, Some(name));
    let existing = target
        .get_private(cx.scope, key)
        .and_then(|value| v8::Local::<v8::Array>::try_from(value).ok());
    if existing.is_some() || !create {
        return existing;
    }
    let list = v8::Array::new(cx.scope, 0);
    target.set_private(cx.scope, key, list.into())?;
    Some(list)
}

/// The `capture` and `once` flags of an options argument (a boolean or a dictionary).
fn flags<'s>(cx: &mut Cx<'_, 's, '_>, options: Option<v8::Local<'s, v8::Value>>) -> (bool, bool) {
    let Some(options) = options else {
        return (false, false);
    };
    match v8::Local::<v8::Object>::try_from(options) {
        Ok(dictionary) => {
            let read = |cx: &mut Cx<'_, 's, '_>, key: &str| {
                cx.get(dictionary, key)
                    .is_some_and(|value| value.boolean_value(cx.scope))
            };
            (read(cx, "capture"), read(cx, "once"))
        }
        Err(_) => (options.boolean_value(cx.scope), false),
    }
}

struct Entry<'s> {
    kind: v8::Local<'s, v8::Value>,
    callback: v8::Local<'s, v8::Value>,
    capture: bool,
    once: bool,
}

fn entry<'s>(cx: &mut Cx<'_, 's, '_>, list: v8::Local<'s, v8::Array>, index: u32) -> Option<Entry<'s>> {
    let record = v8::Local::<v8::Array>::try_from(list.get_index(cx.scope, index)?).ok()?;
    Some(Entry {
        kind: record.get_index(cx.scope, 0)?,
        callback: record.get_index(cx.scope, 1)?,
        capture: record.get_index(cx.scope, 2)?.boolean_value(cx.scope),
        once: record.get_index(cx.scope, 3)?.boolean_value(cx.scope),
    })
}

pub(crate) fn constructor<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<(), Throw> {
    Realm::brand(cx.scope, this, InterfaceId::EventTarget);
    Ok(())
}

pub(crate) fn add_event_listener<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    kind: String,
    callback: v8::Local<'s, v8::Value>,
    options: Option<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    if callback.is_null_or_undefined() {
        return Ok(());
    }
    let (capture, once) = flags(cx, options);
    let list = listeners(cx, this, true).ok_or(Throw::Pending)?;
    let kind = cx.string(&kind);
    // The same callback for the same type and phase is registered once.
    for index in 0..list.length() {
        if let Some(existing) = entry(cx, list, index) {
            if existing.capture == capture
                && existing.callback.strict_equals(callback)
                && existing.kind.strict_equals(kind.into())
            {
                return Ok(());
            }
        }
    }
    let capture = v8::Boolean::new(cx.scope, capture);
    let once = v8::Boolean::new(cx.scope, once);
    let record = v8::Array::new_with_elements(cx.scope, &[kind.into(), callback, capture.into(), once.into()]);
    let _ = list.set_index(cx.scope, list.length(), record.into());
    Ok(())
}

/// Removes the listeners that `matches` selects, keeping the others in order.
fn retain<'s>(cx: &mut Cx<'_, 's, '_>, target: v8::Local<'s, v8::Object>, mut matches: impl FnMut(&Entry<'s>) -> bool) {
    let Some(list) = listeners(cx, target, false) else {
        return;
    };
    let kept = v8::Array::new(cx.scope, 0);
    for index in 0..list.length() {
        let Some(existing) = entry(cx, list, index) else {
            continue;
        };
        if !matches(&existing) {
            if let Some(record) = list.get_index(cx.scope, index) {
                let _ = kept.set_index(cx.scope, kept.length(), record);
            }
        }
    }
    let name = cx.string("perceo.listeners");
    let key = v8::Private::for_api(cx.scope, Some(name));
    let _ = target.set_private(cx.scope, key, kept.into());
}

pub(crate) fn remove_event_listener<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    kind: String,
    callback: v8::Local<'s, v8::Value>,
    options: Option<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let (capture, _) = flags(cx, options);
    let kind: v8::Local<'s, v8::Value> = cx.string(&kind).into();
    retain(cx, this, |existing| {
        existing.capture == capture && existing.callback.strict_equals(callback) && existing.kind.strict_equals(kind)
    });
    Ok(())
}

pub(crate) fn dispatch_event<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    event: v8::Local<'s, v8::Object>,
) -> Result<bool, Throw> {
    dispatch(cx, this, event)
}

/// The objects an event dispatched at `target` passes, from the target
/// outwards: the target, its ancestors that have wrappers, and the window
/// when the target is in the document.
fn path<'s>(cx: &mut Cx<'_, 's, '_>, target: v8::Local<'s, v8::Object>) -> Vec<v8::Local<'s, v8::Object>> {
    let mut path = vec![target];
    let Some(node) = node_of(cx, target.into()) else {
        return path;
    };
    let (ancestors, connected) = {
        let document = cx.realm.document.borrow();
        let mut ancestors = Vec::new();
        let mut current = document.parent(node);
        while let Some(ancestor) = current {
            ancestors.push(ancestor);
            current = document.parent(ancestor);
        }
        (ancestors, document.is_connected(node))
    };
    for ancestor in ancestors {
        if let Some(wrapper) = cx.realm.existing_wrapper(cx.scope, ancestor) {
            path.push(wrapper);
        }
    }
    if connected {
        let global = cx.scope.get_current_context().global(cx.scope);
        path.push(global);
    }
    path
}

/// Calls the listeners of `current` for this phase. Returns false if
/// propagation was stopped for the rest of the path.
fn invoke<'s>(
    cx: &mut Cx<'_, 's, '_>,
    current: v8::Local<'s, v8::Object>,
    event: v8::Local<'s, v8::Object>,
    state: v8::Local<'s, v8::Object>,
    kind: v8::Local<'s, v8::Value>,
    capturing: Option<bool>,
) -> bool {
    cx.set(state, "currentTarget", current.into());
    let mut calls: Vec<v8::Local<'s, v8::Value>> = Vec::new();
    let mut spent: Vec<v8::Local<'s, v8::Value>> = Vec::new();
    if let Some(list) = listeners(cx, current, false) {
        for index in 0..list.length() {
            let Some(existing) = entry(cx, list, index) else {
                continue;
            };
            let phase_matches = capturing.is_none_or(|capturing| capturing == existing.capture);
            if phase_matches && existing.kind.strict_equals(kind) {
                if existing.once {
                    spent.push(existing.callback);
                }
                calls.push(existing.callback);
            }
        }
    }
    if !spent.is_empty() {
        retain(cx, current, |existing| {
            existing.once
                && existing.kind.strict_equals(kind)
                && spent.iter().any(|callback| callback.strict_equals(existing.callback))
        });
    }
    // A handler assigned as a property (`element.onclick = f`) runs after the listeners.
    if capturing != Some(true) {
        let property = format!("on{}", kind.to_rust_string_lossy(cx.scope));
        if let Some(handler) = cx.get(current, &property).filter(|handler| handler.is_function()) {
            calls.push(handler);
        }
    }
    for callback in calls {
        call_listener(cx, callback, current, event);
        let stopped_now = cx
            .get(state, "stopNow")
            .is_some_and(|value| value.boolean_value(cx.scope));
        if stopped_now {
            break;
        }
    }
    !cx.get(state, "stop").is_some_and(|value| value.boolean_value(cx.scope))
}

/// Calls one listener: a function, or an object with `handleEvent`. An
/// exception it throws is recorded and does not stop the dispatch.
fn call_listener<'s>(
    cx: &mut Cx<'_, 's, '_>,
    callback: v8::Local<'s, v8::Value>,
    current: v8::Local<'s, v8::Object>,
    event: v8::Local<'s, v8::Object>,
) {
    let (function, receiver): (v8::Local<'s, v8::Value>, v8::Local<'s, v8::Value>) = if callback.is_function() {
        (callback, current.into())
    } else if let Ok(object) = v8::Local::<v8::Object>::try_from(callback) {
        match cx.get(object, "handleEvent") {
            Some(handler) => (handler, callback),
            None => return,
        }
    } else {
        return;
    };
    let Ok(function) = v8::Local::<v8::Function>::try_from(function) else {
        return;
    };
    let realm = cx.realm.clone();
    v8::tc_scope!(let tc, &mut *cx.scope);
    if function.call(tc, receiver, &[event.into()]).is_none() {
        realm.report_exception(tc);
    }
}

/// Dispatches `event` at `target`. Returns false if a listener cancelled it.
pub(crate) fn dispatch<'s>(
    cx: &mut Cx<'_, 's, '_>,
    target: v8::Local<'s, v8::Object>,
    event: v8::Local<'s, v8::Object>,
) -> Result<bool, Throw> {
    let Some(state) = state_of(cx, event).and_then(|state| v8::Local::<v8::Object>::try_from(state).ok()) else {
        return Err(Throw::Type(String::from("dispatchEvent: argument 1 is not an Event")));
    };
    let dispatching = cx
        .get(state, "dispatching")
        .is_some_and(|value| value.boolean_value(cx.scope));
    if dispatching {
        return Err(Throw::Dom(
            "InvalidStateError",
            String::from("the event is already being dispatched"),
        ));
    }
    let yes = v8::Boolean::new(cx.scope, true);
    let no = v8::Boolean::new(cx.scope, false);
    cx.set(state, "dispatching", yes.into());
    cx.set(state, "stop", no.into());
    cx.set(state, "stopNow", no.into());
    cx.set(state, "target", target.into());
    let kind = cx.get(state, "type").ok_or(Throw::Pending)?;
    let bubbles = cx
        .get(state, "bubbles")
        .is_some_and(|value| value.boolean_value(cx.scope));

    let path = path(cx, target);
    let mut going = true;
    let phase = |cx: &mut Cx<'_, 's, '_>, phase: i32| {
        let value = v8::Integer::new(cx.scope, phase);
        cx.set(state, "phase", value.into());
    };
    phase(cx, 1);
    for current in path.iter().skip(1).rev() {
        if !going {
            break;
        }
        going = invoke(cx, *current, event, state, kind, Some(true));
    }
    if going {
        phase(cx, 2);
        going = invoke(cx, target, event, state, kind, None);
    }
    if bubbles {
        phase(cx, 3);
        for current in path.iter().skip(1) {
            if !going {
                break;
            }
            going = invoke(cx, *current, event, state, kind, Some(false));
        }
    }
    phase(cx, 0);
    let nothing = v8::null(cx.scope);
    cx.set(state, "currentTarget", nothing.into());
    cx.set(state, "dispatching", no.into());
    let cancelled = cx
        .get(state, "canceled")
        .is_some_and(|value| value.boolean_value(cx.scope));
    Ok(!cancelled)
}
