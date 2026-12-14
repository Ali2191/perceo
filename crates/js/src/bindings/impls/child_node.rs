//! `ChildNode`: a node placing things around itself, or leaving.

use super::{insert, node_from_values};
use crate::bindings::prelude::*;

/// The first following sibling that is not one of the nodes being moved.
fn stable_next<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId, moving: &[v8::Local<'s, v8::Value>]) -> Option<NodeId> {
    let moved: Vec<NodeId> = moving.iter().filter_map(|value| node_of(cx, *value)).collect();
    let document = cx.realm.document.borrow();
    let mut next = document.next_sibling(this);
    while let Some(node) = next.filter(|node| moved.contains(node)) {
        next = document.next_sibling(node);
    }
    next
}

pub(crate) fn before<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let Some(parent) = cx.realm.document.borrow().parent(this) else {
        return Ok(());
    };
    let node = node_from_values(cx, &nodes)?;
    // If `this` is among the nodes it is detached by now; then they go where it was.
    let reference = (cx.realm.document.borrow().parent(this) == Some(parent)).then_some(this);
    insert(cx, parent, node, reference)
}

pub(crate) fn after<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let Some(parent) = cx.realm.document.borrow().parent(this) else {
        return Ok(());
    };
    let next = stable_next(cx, this, &nodes);
    let node = node_from_values(cx, &nodes)?;
    insert(cx, parent, node, next)
}

pub(crate) fn replace_with<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    nodes: Vec<v8::Local<'s, v8::Value>>,
) -> Result<(), Throw> {
    let Some(parent) = cx.realm.document.borrow().parent(this) else {
        return Ok(());
    };
    let next = stable_next(cx, this, &nodes);
    let node = node_from_values(cx, &nodes)?;
    if cx.realm.document.borrow().parent(this) == Some(parent) {
        super::remove(cx, this)?;
    }
    insert(cx, parent, node, next)
}

pub(crate) fn remove(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<(), Throw> {
    super::remove(cx, this)
}
