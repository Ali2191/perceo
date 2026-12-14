//! `getElementById`.

use crate::bindings::prelude::*;

pub(crate) fn get_element_by_id(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    element_id: String,
) -> Result<Option<NodeId>, Throw> {
    let document = cx.realm.document.borrow();
    let found = document
        .descendants(this)
        .skip(1)
        .find(|id| document.attribute(*id, "id") == Some(element_id.as_str()));
    Ok(found)
}
