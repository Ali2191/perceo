//! `DocumentFragment`.

use crate::bindings::prelude::*;

pub(crate) fn constructor<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<(), Throw> {
    let node = cx.realm.document.borrow_mut().create_fragment()?;
    cx.realm.adopt(cx.scope, node, this);
    Ok(())
}
