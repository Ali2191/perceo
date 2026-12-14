//! `Window`: the global object.

use super::{css_style_declaration, document_node, location};
use crate::bindings::prelude::*;

fn global<'s>(cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Object> {
    cx.scope.get_current_context().global(cx.scope)
}

pub(crate) fn window<'s>(cx: &mut Cx<'_, 's, '_>, _this: Global) -> Result<v8::Local<'s, v8::Object>, Throw> {
    Ok(global(cx))
}

pub(crate) fn self_<'s>(cx: &mut Cx<'_, 's, '_>, _this: Global) -> Result<v8::Local<'s, v8::Object>, Throw> {
    Ok(global(cx))
}

pub(crate) fn document(cx: &mut Cx<'_, '_, '_>, _this: Global) -> Result<NodeId, Throw> {
    Ok(document_node(cx))
}

pub(crate) fn location<'s>(cx: &mut Cx<'_, 's, '_>, _this: Global) -> Result<v8::Local<'s, v8::Object>, Throw> {
    location::object(cx)
}

pub(crate) fn set_location<'s>(cx: &mut Cx<'_, 's, '_>, _this: Global, value: String) -> Result<(), Throw> {
    location::navigate(cx, &value)
}

pub(crate) fn get_computed_style<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: Global,
    element: NodeId,
    _pseudo: Option<String>,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    // Without a style engine behind scripts, the computed style is the
    // element's own inline style: enough for code that reads back what it set.
    css_style_declaration::of(cx, element)
}
