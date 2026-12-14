//! `Text`.

use crate::bindings::prelude::*;

pub(crate) fn constructor<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    data: Option<String>,
) -> Result<(), Throw> {
    let node = cx
        .realm
        .document
        .borrow_mut()
        .create_text(data.as_deref().unwrap_or(""))?;
    cx.realm.adopt(cx.scope, node, this);
    Ok(())
}

pub(crate) fn whole_text(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    let document = cx.realm.document.borrow();
    let is_text = |id: NodeId| matches!(document.kind(id), Ok(NodeKind::Text(_)));
    let mut first = this;
    while let Some(previous) = document.prev_sibling(first).filter(|id| is_text(*id)) {
        first = previous;
    }
    let mut out = String::new();
    let mut current = Some(first);
    while let Some(node) = current.filter(|id| is_text(*id)) {
        out.push_str(document.data(node).unwrap_or(""));
        current = document.next_sibling(node);
    }
    Ok(out)
}
