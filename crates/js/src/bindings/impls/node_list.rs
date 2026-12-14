//! `NodeList` and, sharing everything, `HTMLCollection`: lists of nodes.
//!
//! A list from `querySelectorAll` is fixed. The others are live: they
//! describe where to look (the children of a node, the descendants with a
//! tag) and are read from the tree each time they are asked.

use super::is_element;
use crate::bindings::prelude::*;
use crate::bindings::support::{new_owned, owner_of, property_owner};

/// Where a live list looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// The children of the owner.
    ChildNodes = 1,
    /// The element children of the owner.
    Children = 2,
    /// The owner's descendant elements with a tag name (`*` for all).
    ByTag = 3,
    /// The owner's descendant elements that have every one of some classes.
    ByClass = 4,
    /// The owner's descendant elements with a `name` attribute.
    ByName = 5,
}

/// A live list of `interface` over `owner`.
pub(crate) fn live<'s>(
    cx: &mut Cx<'_, 's, '_>,
    interface: InterfaceId,
    source: Source,
    owner: NodeId,
    query: &str,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let state = v8::Array::new(cx.scope, 2);
    let code = v8::Integer::new(cx.scope, source as i32);
    let _ = state.set_index(cx.scope, 0, code.into());
    let query = cx.string(query);
    let _ = state.set_index(cx.scope, 1, query.into());
    new_owned(cx, interface, owner, state.into())
}

/// A fixed list of `interface` holding `nodes`.
pub(crate) fn fixed<'s>(
    cx: &mut Cx<'_, 's, '_>,
    interface: InterfaceId,
    nodes: &[NodeId],
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let state = v8::Array::new(cx.scope, nodes.len() as i32 + 1);
    let code = v8::Integer::new(cx.scope, 0);
    let _ = state.set_index(cx.scope, 0, code.into());
    for (index, node) in nodes.iter().enumerate() {
        let wrapper = cx.node(*node);
        let _ = state.set_index(cx.scope, index as u32 + 1, wrapper);
    }
    let owner = super::document_node(cx);
    new_owned(cx, interface, owner, state.into())
}

/// The nodes a list holds right now.
pub(crate) fn nodes(cx: &mut Cx<'_, '_, '_>, list: v8::Local<'_, v8::Object>) -> Vec<NodeId> {
    let Some(state) = state_of(cx, list).and_then(|state| v8::Local::<v8::Array>::try_from(state).ok()) else {
        return Vec::new();
    };
    let code = state
        .get_index(cx.scope, 0)
        .and_then(|code| code.int32_value(cx.scope))
        .unwrap_or(-1);
    if code == 0 {
        let mut nodes = Vec::with_capacity(state.length().saturating_sub(1) as usize);
        for index in 1..state.length() {
            if let Some(node) = state
                .get_index(cx.scope, index)
                .and_then(|wrapper| node_of(cx, wrapper))
            {
                nodes.push(node);
            }
        }
        return nodes;
    }
    let Some(owner) = owner_of(cx, list) else {
        return Vec::new();
    };
    let query = state
        .get_index(cx.scope, 1)
        .map(|query| query.to_rust_string_lossy(cx.scope))
        .unwrap_or_default();
    let document = cx.realm.document.borrow();
    let elements = || {
        document
            .descendants(owner)
            .skip(1)
            .filter(|id| document.is_element(*id))
    };
    match code {
        1 => document.children(owner).collect(),
        2 => document.children(owner).filter(|id| document.is_element(*id)).collect(),
        3 if query == "*" => elements().collect(),
        3 => {
            // HTML elements match case-insensitively; their names are stored lower-case.
            let lowered = query.to_ascii_lowercase();
            elements()
                .filter(|id| {
                    let tag = document.tag(*id).unwrap_or("");
                    match document.namespace(*id) {
                        Some(Namespace::Html) => tag == lowered,
                        _ => tag == query,
                    }
                })
                .collect()
        }
        4 => {
            let wanted: Vec<&str> = query.split_ascii_whitespace().collect();
            if wanted.is_empty() {
                return Vec::new();
            }
            elements()
                .filter(|id| {
                    let classes = document.attribute(*id, "class").unwrap_or("");
                    wanted
                        .iter()
                        .all(|class| classes.split_ascii_whitespace().any(|own| own == *class))
                })
                .collect()
        }
        5 => elements()
            .filter(|id| document.attribute(*id, "name") == Some(query.as_str()))
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn length<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<u32, Throw> {
    Ok(nodes(cx, this).len() as u32)
}

pub(crate) fn item<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    index: u32,
) -> Result<Option<NodeId>, Throw> {
    Ok(nodes(cx, this).get(index as usize).copied())
}

fn indexed<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    index: u32,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((holder, _)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    match nodes(&mut cx, holder).get(index as usize) {
        Some(node) => {
            let wrapper = cx.node(*node);
            rv.set(wrapper);
            v8::Intercepted::kYes
        }
        // Past the end reads as undefined, like an array.
        None => v8::Intercepted::kNo,
    }
}

/// Makes `list[0]` work.
pub(crate) fn install_special(t: &mut TemplateBuilder<'_, '_, '_>) {
    let handler = v8::IndexedPropertyHandlerConfiguration::new().getter(indexed);
    t.instance().set_indexed_property_handler(handler);
}

/// True if every node of the list is an element (used by tests of the list's source).
#[allow(dead_code)]
pub(crate) fn all_elements(cx: &mut Cx<'_, '_, '_>, list: v8::Local<'_, v8::Object>) -> bool {
    nodes(cx, list).into_iter().all(|node| is_element(cx, node))
}
