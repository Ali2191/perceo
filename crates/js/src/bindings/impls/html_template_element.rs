//! `HTMLTemplateElement`.

use super::template_content;
use crate::bindings::prelude::*;

pub(crate) fn content(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<NodeId, Throw> {
    template_content(cx, this)
}
