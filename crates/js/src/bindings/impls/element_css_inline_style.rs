//! `element.style`.

use super::css_style_declaration;
use crate::bindings::prelude::*;

pub(crate) fn style<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    css_style_declaration::of(cx, this)
}

/// `element.style = "color: red"` replaces the declarations (`[PutForwards=cssText]`).
pub(crate) fn set_style(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    css_style_declaration::set_text_of(cx, this, &value)
}
