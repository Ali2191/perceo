//! `Performance`: the page's clock, which is virtual.

use crate::bindings::prelude::*;

pub(crate) fn now<'s>(cx: &mut Cx<'_, 's, '_>, _this: v8::Local<'s, v8::Object>) -> Result<f64, Throw> {
    Ok(cx.realm.clock.get())
}

pub(crate) fn time_origin<'s>(cx: &mut Cx<'_, 's, '_>, _this: v8::Local<'s, v8::Object>) -> Result<f64, Throw> {
    Ok(cx.realm.time_origin)
}
