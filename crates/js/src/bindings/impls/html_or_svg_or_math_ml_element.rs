//! What HTML, SVG and MathML elements share: `dataset`, focus.

use super::dom_string_map;
use crate::bindings::prelude::*;

pub(crate) fn dataset<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    dom_string_map::of(cx, this)
}

pub(crate) fn focus<'s>(
    _cx: &mut Cx<'_, 's, '_>,
    _this: NodeId,
    _options: Option<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    // There is no focus yet: nothing is typed into the page.
    Ok(())
}

pub(crate) fn blur(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<(), Throw> {
    Ok(())
}
