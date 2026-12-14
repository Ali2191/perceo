//! Element siblings.

use crate::bindings::prelude::*;

fn step(cx: &mut Cx<'_, '_, '_>, this: NodeId, forward: bool) -> Option<NodeId> {
    let document = cx.realm.document.borrow();
    let next = |id: NodeId| {
        if forward {
            document.next_sibling(id)
        } else {
            document.prev_sibling(id)
        }
    };
    let mut current = next(this);
    while let Some(node) = current {
        if document.is_element(node) {
            return Some(node);
        }
        current = next(node);
    }
    None
}

pub(crate) fn previous_element_sibling(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(step(cx, this, false))
}

pub(crate) fn next_element_sibling(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(step(cx, this, true))
}
