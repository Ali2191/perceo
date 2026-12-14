//! `ParentNode`: element children, bulk insertion and selectors.

use super::{insert, node_from_values, node_list, remove_children, select};
use crate::bindings::prelude::*;

pub(crate) fn children<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(cx, InterfaceId::HTMLCollection, node_list::Source::Children, this, "")
}

pub(crate) fn first_element_child(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    let document = cx.realm.document.borrow();
    let first = document.children(this).find(|id| document.is_element(*id));
    Ok(first)
}

pub(crate) fn last_element_child(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    let document = cx.realm.document.borrow();
    let mut current = document.last_child(this);
    while let Some(node) = current {
        if document.is_element(node) {
            return Ok(Some(node));
        }
        current = document.prev_sibling(node);
    }
    Ok(None)
}

pub(crate) fn child_element_count(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<u32, Throw> {
    let document = cx.realm.document.borrow();
    Ok(document.children(this).filter(|id| document.is_element(*id)).count() as u32)
}

pub(crate) fn prepend<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let node = node_from_values(cx, &nodes)?;
    let first = cx.realm.document.borrow().first_child(this);
    insert(cx, this, node, first)
}

pub(crate) fn append<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let node = node_from_values(cx, &nodes)?;
    insert(cx, this, node, None)
}

pub(crate) fn replace_children<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let node = node_from_values(cx, &nodes)?;
    remove_children(cx, this)?;
    insert(cx, this, node, None)
}

pub(crate) fn query_selector(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    selectors: String,
) -> Result<Option<NodeId>, Throw> {
    Ok(select(cx, this, &selectors, true)?.first().copied())
}

pub(crate) fn query_selector_all<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    selectors: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let found = select(cx, this, &selectors, false)?;
    node_list::fixed(cx, InterfaceId::NodeList, &found)
}
