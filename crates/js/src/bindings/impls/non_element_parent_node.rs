//! `getElementById`.

use crate::bindings::prelude::*;

pub(crate) fn get_element_by_id(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    element_id: String,
) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().element_by_id(this, &element_id))
}
