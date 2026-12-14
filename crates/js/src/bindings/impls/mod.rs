//! The behaviour behind the generated callbacks: one module per interface
//! or mixin, one function per member. The signatures are fixed by the
//! contract at the top of the generated file.

pub(crate) mod animation_frame_provider;
pub(crate) mod character_data;
pub(crate) mod child_node;
pub(crate) mod comment;
pub(crate) mod console;
pub(crate) mod css_style_declaration;
pub(crate) mod custom_event;
pub(crate) mod document;
pub(crate) mod document_fragment;
pub(crate) mod dom_string_map;
pub(crate) mod dom_token_list;
pub(crate) mod element;
pub(crate) mod element_css_inline_style;
pub(crate) mod event;
pub(crate) mod event_target;
pub(crate) mod html_collection;
pub(crate) mod html_element;
pub(crate) mod html_hyperlink_element_utils;
pub(crate) mod html_input_element;
pub(crate) mod html_or_svg_or_math_ml_element;
pub(crate) mod html_script_element;
pub(crate) mod html_template_element;
pub(crate) mod hyperlink_element_utils;
pub(crate) mod location;
pub(crate) mod node;
pub(crate) mod node_list;
pub(crate) mod non_document_type_child_node;
pub(crate) mod non_element_parent_node;
pub(crate) mod parent_node;
pub(crate) mod performance;
pub(crate) mod text;
pub(crate) mod window;
pub(crate) mod window_or_worker_global_scope;

use super::prelude::*;

/// The document node.
pub(crate) fn document_node(cx: &Cx<'_, '_, '_>) -> NodeId {
    cx.realm.document.borrow().root()
}

/// True if `id` is an element.
pub(crate) fn is_element(cx: &Cx<'_, '_, '_>, id: NodeId) -> bool {
    cx.realm.document.borrow().is_element(id)
}

/// Inserts `node` under `parent` before `before` (or last). A fragment is
/// not inserted itself: its children are moved, in order.
pub(crate) fn insert(
    cx: &mut Cx<'_, '_, '_>,
    parent: NodeId,
    node: NodeId,
    before: Option<NodeId>,
) -> Result<(), Throw> {
    let realm = &cx.realm;
    let moved: Vec<NodeId> = {
        let mut document = realm.document.borrow_mut();
        if document.kind(node)? == NodeKind::Fragment {
            let children: Vec<NodeId> = document.children(node).collect();
            for child in &children {
                document.insert_before(parent, *child, before)?;
            }
            children
        } else {
            document.insert_before(parent, node, before)?;
            vec![node]
        }
    };
    realm.mutated();
    realm.note_inserted(&moved);
    Ok(())
}

/// Detaches `node` from its parent.
pub(crate) fn remove(cx: &mut Cx<'_, '_, '_>, node: NodeId) -> Result<(), Throw> {
    cx.realm.document.borrow_mut().detach(node)?;
    cx.realm.mutated();
    Ok(())
}

/// Removes every child of `parent`.
pub(crate) fn remove_children(cx: &mut Cx<'_, '_, '_>, parent: NodeId) -> Result<(), Throw> {
    let mut document = cx.realm.document.borrow_mut();
    while let Some(child) = document.first_child(parent) {
        document.detach(child)?;
    }
    drop(document);
    cx.realm.mutated();
    Ok(())
}

/// One node for a list of "nodes or strings" (`append`, `before`, ...):
/// strings become text nodes, and several nodes are gathered in a fragment.
pub(crate) fn node_from_values<'s>(
    cx: &mut Cx<'_, 's, '_>,
    values: &[v8::Local<'s, v8::Value>],
) -> Result<NodeId, Throw> {
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        match node_of(cx, *value) {
            Some(node) => nodes.push(node),
            None => {
                let text = String::from_js(cx, *value)?;
                nodes.push(cx.realm.document.borrow_mut().create_text(&text)?);
            }
        }
    }
    if let [only] = nodes[..] {
        return Ok(only);
    }
    let mut document = cx.realm.document.borrow_mut();
    let fragment = document.create_fragment()?;
    for node in nodes {
        if document.kind(node)? == NodeKind::Fragment {
            document.reparent_children(node, fragment)?;
        } else {
            document.append_child(fragment, node)?;
        }
    }
    Ok(fragment)
}

/// The fragment that holds a `<template>`'s content. The parser leaves the
/// content as the template's children; the first time a script asks, it is
/// moved into a fragment of its own, where the standard has it.
pub(crate) fn template_content(cx: &mut Cx<'_, '_, '_>, template: NodeId) -> Result<NodeId, Throw> {
    if let Some(content) = cx.realm.template_contents.borrow().get(&template.get()) {
        return Ok(*content);
    }
    let mut document = cx.realm.document.borrow_mut();
    let fragment = document.create_fragment()?;
    document.reparent_children(template, fragment)?;
    drop(document);
    cx.realm.template_contents.borrow_mut().insert(template.get(), fragment);
    Ok(fragment)
}

/// True if `id` is an HTML `<template>` element.
pub(crate) fn is_template(cx: &Cx<'_, '_, '_>, id: NodeId) -> bool {
    let document = cx.realm.document.borrow();
    document.tag(id) == Some("template") && document.namespace(id) == Some(Namespace::Html)
}

/// Parses `markup` as the content of `context` and returns a fragment of
/// this document holding the result.
pub(crate) fn parse_fragment(cx: &mut Cx<'_, '_, '_>, context: NodeId, markup: &str) -> Result<NodeId, Throw> {
    let tag = {
        let document = cx.realm.document.borrow();
        match (document.tag(context), document.namespace(context)) {
            (Some(tag), Some(Namespace::Html)) => tag.to_owned(),
            _ => String::from("div"),
        }
    };
    let parsed =
        perceo_html::parse_fragment(markup, &tag).map_err(|err| Throw::Dom("QuotaExceededError", err.to_string()))?;
    let fragment = cx
        .realm
        .document
        .borrow_mut()
        .import_subtree(&parsed.document, parsed.container)?;
    // The container is an `html` element; what is wanted is its children.
    let mut document = cx.realm.document.borrow_mut();
    let holder = if document.kind(fragment)? == NodeKind::Fragment {
        fragment
    } else {
        let holder = document.create_fragment()?;
        document.reparent_children(fragment, holder)?;
        holder
    };
    // HTML: scripts parsed from a fragment (innerHTML, outerHTML,
    // insertAdjacentHTML) are marked "already started": they never run.
    let mut started = cx.realm.started_scripts.borrow_mut();
    for id in document.descendants(holder) {
        if document.tag(id) == Some("script") && document.namespace(id) == Some(Namespace::Html) {
            started.insert(id.get());
        }
    }
    Ok(holder)
}

/// Runs a selector over the descendants of `root`.
pub(crate) fn select(
    cx: &mut Cx<'_, '_, '_>,
    root: NodeId,
    selectors: &str,
    first_only: bool,
) -> Result<Vec<NodeId>, Throw> {
    let parsed = perceo_css::selector::parse(selectors)
        .map_err(|err| Throw::Dom("SyntaxError", format!("'{selectors}' is not a valid selector: {err}")))?;
    let document = cx.realm.document.borrow();
    let mut matcher = perceo_css::selector::Matcher::new(&document);
    let mut found = Vec::new();
    for id in document.descendants(root).skip(1) {
        if document.is_element(id) && parsed.slice().iter().any(|selector| matcher.matches(selector, id)) {
            found.push(id);
            if first_only {
                break;
            }
        }
    }
    Ok(found)
}
