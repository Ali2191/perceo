//! `Node`: the tree.

use super::{document_node, insert, is_template, node_list, remove, remove_children, template_content};
use crate::bindings::prelude::*;

pub(crate) fn node_type(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<u32, Throw> {
    Ok(match cx.realm.document.borrow().kind(this)? {
        NodeKind::Element(_) => 1,
        NodeKind::Text(_) => 3,
        NodeKind::Comment(_) => 8,
        NodeKind::Document => 9,
        NodeKind::Fragment => 11,
    })
}

pub(crate) fn node_name(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    let document = cx.realm.document.borrow();
    Ok(match document.kind(this)? {
        // An HTML element's name is reported in upper case.
        NodeKind::Element(tag) if document.namespace(this) == Some(Namespace::Html) => tag.to_ascii_uppercase(),
        NodeKind::Element(tag) => tag.to_owned(),
        NodeKind::Text(_) => String::from("#text"),
        NodeKind::Comment(_) => String::from("#comment"),
        NodeKind::Document => String::from("#document"),
        NodeKind::Fragment => String::from("#document-fragment"),
    })
}

pub(crate) fn base_uri(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<String, Throw> {
    Ok(cx.realm.url.borrow().to_string())
}

pub(crate) fn is_connected(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<bool, Throw> {
    Ok(cx.realm.document.borrow().is_connected(this))
}

pub(crate) fn owner_document(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    let root = document_node(cx);
    Ok((this != root).then_some(root))
}

pub(crate) fn get_root_node<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    _options: Option<v8::Local<'s, v8::Value>>,
) -> Result<NodeId, Throw> {
    Ok(cx.realm.document.borrow().tree_root(this))
}

pub(crate) fn parent_node(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().parent(this))
}

pub(crate) fn parent_element(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    let document = cx.realm.document.borrow();
    Ok(document.parent(this).filter(|parent| document.is_element(*parent)))
}

pub(crate) fn has_child_nodes(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<bool, Throw> {
    Ok(cx.realm.document.borrow().first_child(this).is_some())
}

pub(crate) fn child_nodes<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(cx, InterfaceId::NodeList, node_list::Source::ChildNodes, this, "")
}

pub(crate) fn first_child(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().first_child(this))
}

pub(crate) fn last_child(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().last_child(this))
}

pub(crate) fn previous_sibling(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().prev_sibling(this))
}

pub(crate) fn next_sibling(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.document.borrow().next_sibling(this))
}

pub(crate) fn node_value(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<String>, Throw> {
    Ok(cx.realm.document.borrow().data(this).map(str::to_owned))
}

pub(crate) fn set_node_value(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: Option<String>) -> Result<(), Throw> {
    let mut document = cx.realm.document.borrow_mut();
    if document.data(this).is_some() {
        document.set_data(this, value.as_deref().unwrap_or(""))?;
        drop(document);
        cx.realm.mutated();
    }
    Ok(())
}

pub(crate) fn text_content(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<String>, Throw> {
    let document = cx.realm.document.borrow();
    Ok(match document.kind(this)? {
        NodeKind::Document => None,
        NodeKind::Text(data) | NodeKind::Comment(data) => Some(data.to_owned()),
        NodeKind::Element(_) | NodeKind::Fragment => Some(document.text_content(this)),
    })
}

pub(crate) fn set_text_content(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: Option<String>) -> Result<(), Throw> {
    let value = value.unwrap_or_default();
    let kind_is_data = cx.realm.document.borrow().data(this).is_some();
    if kind_is_data {
        cx.realm.document.borrow_mut().set_data(this, &value)?;
        cx.realm.mutated();
        return Ok(());
    }
    if this == document_node(cx) {
        return Ok(());
    }
    remove_children(cx, this)?;
    if !value.is_empty() {
        let mut document = cx.realm.document.borrow_mut();
        let text = document.create_text(&value)?;
        document.append_child(this, text)?;
    }
    Ok(())
}

pub(crate) fn normalize(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<(), Throw> {
    // Adjacent text nodes are left as they are: readers of the tree join them anyway.
    Ok(())
}

pub(crate) fn clone_node(cx: &mut Cx<'_, '_, '_>, this: NodeId, subtree: Option<bool>) -> Result<NodeId, Throw> {
    let deep = subtree.unwrap_or(false);
    if this == document_node(cx) {
        return Err(Throw::Dom(
            "NotSupportedError",
            String::from("cloning the document is not supported"),
        ));
    }
    let copy = cx.realm.document.borrow_mut().clone_node(this, deep)?;
    // A template's content lives in its own fragment, which a deep copy copies too.
    if deep && is_template(cx, this) {
        let existing = cx.realm.template_contents.borrow().get(&this.get()).copied();
        if let Some(content) = existing {
            let content_copy = cx.realm.document.borrow_mut().clone_node(content, true)?;
            cx.realm
                .template_contents
                .borrow_mut()
                .insert(copy.get(), content_copy);
        }
    }
    Ok(copy)
}

pub(crate) fn is_same_node(_cx: &mut Cx<'_, '_, '_>, this: NodeId, other: Option<NodeId>) -> Result<bool, Throw> {
    Ok(other == Some(this))
}

pub(crate) fn is_equal_node(cx: &mut Cx<'_, '_, '_>, this: NodeId, other: Option<NodeId>) -> Result<bool, Throw> {
    let Some(other) = other else { return Ok(false) };
    if other == this {
        return Ok(true);
    }
    // Two nodes are equal if they serialize alike: same names, attributes
    // in the same order, and equal children. (The standard ignores
    // attribute order; pages that compare nodes rarely depend on that.)
    let document = cx.realm.document.borrow();
    Ok(perceo_html::serialize_node(&document, this) == perceo_html::serialize_node(&document, other))
}

pub(crate) fn compare_document_position(cx: &mut Cx<'_, '_, '_>, this: NodeId, other: NodeId) -> Result<u32, Throw> {
    const DISCONNECTED: u32 = 1;
    const PRECEDING: u32 = 2;
    const FOLLOWING: u32 = 4;
    const CONTAINS: u32 = 8;
    const CONTAINED_BY: u32 = 16;
    const IMPLEMENTATION_SPECIFIC: u32 = 32;
    if this == other {
        return Ok(0);
    }
    let document = cx.realm.document.borrow();
    let chain = |mut node: NodeId| {
        let mut chain = vec![node];
        while let Some(parent) = document.parent(node) {
            chain.push(parent);
            node = parent;
        }
        chain.reverse();
        chain
    };
    let ours = chain(this);
    let theirs = chain(other);
    if ours[0] != theirs[0] {
        let order = if this.get() < other.get() { FOLLOWING } else { PRECEDING };
        return Ok(DISCONNECTED | IMPLEMENTATION_SPECIFIC | order);
    }
    let shared = ours.iter().zip(&theirs).take_while(|(a, b)| a == b).count();
    if shared == ours.len() {
        return Ok(CONTAINED_BY | FOLLOWING); // other is inside this
    }
    if shared == theirs.len() {
        return Ok(CONTAINS | PRECEDING); // other contains this
    }
    // Both branch off the same parent: whichever branch comes first decides.
    let parent = ours[shared - 1];
    let first = document
        .children(parent)
        .find(|child| *child == ours[shared] || *child == theirs[shared]);
    Ok(if first == Some(theirs[shared]) {
        PRECEDING
    } else {
        FOLLOWING
    })
}

pub(crate) fn contains(cx: &mut Cx<'_, '_, '_>, this: NodeId, other: Option<NodeId>) -> Result<bool, Throw> {
    let Some(mut node) = other else { return Ok(false) };
    let document = cx.realm.document.borrow();
    loop {
        if node == this {
            return Ok(true);
        }
        match document.parent(node) {
            Some(parent) => node = parent,
            None => return Ok(false),
        }
    }
}

/// Where children of `parent` really go: a template's children are its content.
fn container(cx: &mut Cx<'_, '_, '_>, parent: NodeId) -> Result<NodeId, Throw> {
    let has_content = cx.realm.template_contents.borrow().contains_key(&parent.get());
    if has_content {
        template_content(cx, parent)
    } else {
        Ok(parent)
    }
}

pub(crate) fn insert_before(cx: &mut Cx<'_, '_, '_>, this: NodeId, node: NodeId, child: Option<NodeId>) -> Result<NodeId, Throw> {
    let parent = container(cx, this)?;
    insert(cx, parent, node, child)?;
    Ok(node)
}

pub(crate) fn append_child(cx: &mut Cx<'_, '_, '_>, this: NodeId, node: NodeId) -> Result<NodeId, Throw> {
    let parent = container(cx, this)?;
    insert(cx, parent, node, None)?;
    Ok(node)
}

pub(crate) fn replace_child(cx: &mut Cx<'_, '_, '_>, this: NodeId, node: NodeId, child: NodeId) -> Result<NodeId, Throw> {
    let parent = cx.realm.document.borrow().parent(child);
    if parent != Some(this) {
        return Err(Throw::Dom(
            "NotFoundError",
            String::from("the node to be replaced is not a child of this node"),
        ));
    }
    if node == child {
        return Ok(child);
    }
    // The node may be the reference's own next sibling: take the reference after detaching it.
    let next = cx.realm.document.borrow().next_sibling(child);
    let before = if next == Some(node) {
        cx.realm.document.borrow().next_sibling(node)
    } else {
        next
    };
    remove(cx, child)?;
    insert(cx, this, node, before)?;
    Ok(child)
}

pub(crate) fn remove_child(cx: &mut Cx<'_, '_, '_>, this: NodeId, child: NodeId) -> Result<NodeId, Throw> {
    let parent = cx.realm.document.borrow().parent(child);
    if parent != Some(this) {
        return Err(Throw::Dom(
            "NotFoundError",
            String::from("the node to be removed is not a child of this node"),
        ));
    }
    remove(cx, child)?;
    Ok(child)
}
