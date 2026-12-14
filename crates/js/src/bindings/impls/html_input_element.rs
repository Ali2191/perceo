//! `HTMLInputElement`: the value and the checked state.
//!
//! Both are kept in the content attributes for now (`value`, `checked`), so
//! that a snapshot, which reads attributes, shows what a script set. A real
//! browser keeps the current value apart from the default one.

use crate::bindings::prelude::*;

pub(crate) fn value(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(cx
        .realm
        .document
        .borrow()
        .attribute(this, "value")
        .unwrap_or("")
        .to_owned())
}

pub(crate) fn set_value(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: NullToEmpty) -> Result<(), Throw> {
    cx.realm.set_attribute(this, "value", &value.0)
}

pub(crate) fn checked(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<bool, Throw> {
    Ok(cx.realm.document.borrow().attribute(this, "checked").is_some())
}

pub(crate) fn set_checked(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: bool) -> Result<(), Throw> {
    if value {
        cx.realm.set_attribute(this, "checked", "")
    } else {
        cx.realm.remove_attribute(this, "checked")
    }
}
