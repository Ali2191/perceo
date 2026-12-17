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

/// `window.out` for `<p id=out>`: the first element in the page with that id.
/// An element's `name` does not count here, as it does in browsers for forms,
/// images and frames.
fn element_named<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    _args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let name = key.to_rust_string_lossy(scope);
    let Some(cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let element = {
        // A lookup while the document is being changed finds nothing.
        let Ok(document) = cx.realm.document.try_borrow() else {
            return v8::Intercepted::kNo;
        };
        document.element_by_id(document.root(), &name)
    };
    match element.and_then(|element| cx.realm.wrap(cx.scope, element)) {
        Some(wrapper) => {
            rv.set(wrapper.into());
            v8::Intercepted::kYes
        }
        None => v8::Intercepted::kNo,
    }
}

/// Makes element ids readable as global variables. Anything else with the
/// name, such as a variable of the page, comes first.
pub(crate) fn install_named_elements(global: v8::Local<'_, v8::ObjectTemplate>) {
    let handler = v8::NamedPropertyHandlerConfiguration::new()
        .getter(element_named)
        .flags(v8::PropertyHandlerFlags::ONLY_INTERCEPT_STRINGS | v8::PropertyHandlerFlags::NON_MASKING);
    global.set_named_property_handler(handler);
}
