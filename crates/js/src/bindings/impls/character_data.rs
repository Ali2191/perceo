//! `CharacterData`: text and comment nodes.

use crate::bindings::prelude::*;

pub(crate) fn data(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(cx.realm.document.borrow().data(this).unwrap_or("").to_owned())
}

pub(crate) fn set_data(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: NullToEmpty) -> Result<(), Throw> {
    cx.realm.document.borrow_mut().set_data(this, &value.0)?;
    cx.realm.mutated();
    Ok(())
}

pub(crate) fn length(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<u32, Throw> {
    // In UTF-16 code units, as JavaScript counts.
    let document = cx.realm.document.borrow();
    Ok(document.data(this).unwrap_or("").encode_utf16().count() as u32)
}

pub(crate) fn append_data(cx: &mut Cx<'_, '_, '_>, this: NodeId, data: String) -> Result<(), Throw> {
    let mut document = cx.realm.document.borrow_mut();
    let joined = format!("{}{data}", document.data(this).unwrap_or(""));
    document.set_data(this, &joined)?;
    drop(document);
    cx.realm.mutated();
    Ok(())
}
