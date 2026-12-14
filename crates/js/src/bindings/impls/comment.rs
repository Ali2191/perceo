//! `Comment`.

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
        .create_comment(data.as_deref().unwrap_or(""))?;
    cx.realm.adopt(cx.scope, node, this);
    Ok(())
}
