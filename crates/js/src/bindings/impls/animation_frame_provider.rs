//! `requestAnimationFrame`: a timer for the next frame, 16 ms of virtual time away.

use crate::bindings::prelude::*;
use crate::realm::TimerKind;

/// One frame at 60 Hz, in milliseconds.
const FRAME_MS: f64 = 16.0;

pub(crate) fn request_animation_frame<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: Global,
    callback: v8::Local<'s, v8::Value>,
) -> Result<u32, Throw> {
    let due = cx.realm.clock.get() + FRAME_MS;
    let callback = v8::Global::new(cx.scope, callback);
    Ok(cx
        .realm
        .timers
        .borrow_mut()
        .add(TimerKind::AnimationFrame, due, 0.0, callback, Vec::new()))
}

pub(crate) fn cancel_animation_frame(cx: &mut Cx<'_, '_, '_>, _this: Global, handle: u32) -> Result<(), Throw> {
    cx.realm.timers.borrow_mut().clear(handle);
    Ok(())
}
