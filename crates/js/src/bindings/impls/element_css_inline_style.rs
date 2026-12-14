//! `element.style`.

use super::css_style_declaration;
use crate::bindings::prelude::*;

pub(crate) fn style<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    css_style_declaration::of(cx, this)
}
