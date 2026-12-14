//! `Element`: names, attributes, selectors and markup.

use super::{
    dom_token_list, insert, is_template, node_list, parse_fragment, remove, remove_children, template_content,
};
use crate::bindings::prelude::*;

fn namespace_name(namespace: Namespace) -> &'static str {
    match namespace {
        Namespace::Html => "http://www.w3.org/1999/xhtml",
        Namespace::Svg => "http://www.w3.org/2000/svg",
        Namespace::MathMl => "http://www.w3.org/1998/Math/MathML",
        _ => "",
    }
}

/// An attribute name as it is stored: lower-case on HTML elements.
fn attribute_key(cx: &Cx<'_, '_, '_>, this: NodeId, name: &str) -> String {
    if cx.realm.document.borrow().namespace(this) == Some(Namespace::Html) {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    }
}

/// A "string or TrustedHTML" argument as text; `null` is the empty string.
fn markup<'s>(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<String, Throw> {
    if value.is_null() {
        Ok(String::new())
    } else {
        String::from_js(cx, value)
    }
}

pub(crate) fn namespace_uri(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<String>, Throw> {
    let namespace = cx.realm.document.borrow().namespace(this);
    Ok(namespace
        .map(namespace_name)
        .filter(|name| !name.is_empty())
        .map(str::to_owned))
}

pub(crate) fn prefix(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<Option<String>, Throw> {
    Ok(None)
}

pub(crate) fn local_name(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(cx.realm.document.borrow().tag(this).unwrap_or("").to_owned())
}

pub(crate) fn tag_name(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    super::node::node_name(cx, this)
}

pub(crate) fn id(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(cx
        .realm
        .document
        .borrow()
        .attribute(this, "id")
        .unwrap_or("")
        .to_owned())
}

pub(crate) fn set_id(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    cx.realm.set_attribute(this, "id", &value)
}

pub(crate) fn class_name(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(cx
        .realm
        .document
        .borrow()
        .attribute(this, "class")
        .unwrap_or("")
        .to_owned())
}

pub(crate) fn set_class_name(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    cx.realm.set_attribute(this, "class", &value)
}

pub(crate) fn class_list<'s>(cx: &mut Cx<'_, 's, '_>, this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    dom_token_list::of(cx, this, "class")
}

/// `element.classList = "a b"` sets the class attribute (`[PutForwards=value]`).
pub(crate) fn set_class_list(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    cx.realm.set_attribute(this, "class", &value)
}

pub(crate) fn has_attributes(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<bool, Throw> {
    Ok(cx.realm.document.borrow().attributes(this).next().is_some())
}

pub(crate) fn get_attribute_names<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
) -> Result<v8::Local<'s, v8::Value>, Throw> {
    let names: Vec<String> = cx
        .realm
        .document
        .borrow()
        .attributes(this)
        .map(|(name, _)| name.to_owned())
        .collect();
    let array = v8::Array::new(cx.scope, names.len() as i32);
    for (index, name) in names.iter().enumerate() {
        let name = cx.string(name);
        let _ = array.set_index(cx.scope, index as u32, name.into());
    }
    Ok(array.into())
}

pub(crate) fn get_attribute(cx: &mut Cx<'_, '_, '_>, this: NodeId, name: String) -> Result<Option<String>, Throw> {
    let key = attribute_key(cx, this, &name);
    Ok(cx.realm.document.borrow().attribute(this, &key).map(str::to_owned))
}

pub(crate) fn set_attribute<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    name: String,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    if name.is_empty() || name.contains(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '=' | '\0')) {
        return Err(Throw::Dom(
            "InvalidCharacterError",
            format!("'{name}' is not a valid attribute name"),
        ));
    }
    let value = String::from_js(cx, value)?;
    let key = attribute_key(cx, this, &name);
    cx.realm.set_attribute(this, &key, &value)
}

pub(crate) fn remove_attribute(cx: &mut Cx<'_, '_, '_>, this: NodeId, name: String) -> Result<(), Throw> {
    let key = attribute_key(cx, this, &name);
    cx.realm.remove_attribute(this, &key)
}

pub(crate) fn toggle_attribute(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    name: String,
    force: Option<bool>,
) -> Result<bool, Throw> {
    let key = attribute_key(cx, this, &name);
    let present = cx.realm.document.borrow().attribute(this, &key).is_some();
    let wanted = force.unwrap_or(!present);
    if wanted && !present {
        cx.realm.set_attribute(this, &key, "")?;
    } else if !wanted && present {
        cx.realm.remove_attribute(this, &key)?;
    }
    Ok(wanted)
}

pub(crate) fn has_attribute(cx: &mut Cx<'_, '_, '_>, this: NodeId, name: String) -> Result<bool, Throw> {
    let key = attribute_key(cx, this, &name);
    Ok(cx.realm.document.borrow().attribute(this, &key).is_some())
}

/// The arena stores attributes by qualified name; a namespaced lookup uses
/// the local name, with the prefix a page would have written for the two
/// namespaces that occur in practice.
fn namespaced(namespace: Option<&str>, local: &str) -> String {
    match namespace {
        Some("http://www.w3.org/1999/xlink") if !local.contains(':') => format!("xlink:{local}"),
        Some("http://www.w3.org/XML/1998/namespace") if !local.contains(':') => format!("xml:{local}"),
        _ => local.to_owned(),
    }
}

pub(crate) fn get_attribute_ns(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    namespace: Option<String>,
    local_name: String,
) -> Result<Option<String>, Throw> {
    let document = cx.realm.document.borrow();
    let prefixed = namespaced(namespace.as_deref(), &local_name);
    Ok(document
        .attribute(this, &prefixed)
        .or_else(|| document.attribute(this, &local_name))
        .map(str::to_owned))
}

pub(crate) fn set_attribute_ns<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    _namespace: Option<String>,
    qualified_name: String,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let value = String::from_js(cx, value)?;
    cx.realm.set_attribute(this, &qualified_name, &value)
}

pub(crate) fn remove_attribute_ns(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    namespace: Option<String>,
    local_name: String,
) -> Result<(), Throw> {
    let prefixed = namespaced(namespace.as_deref(), &local_name);
    cx.realm.remove_attribute(this, &prefixed)?;
    cx.realm.remove_attribute(this, &local_name)
}

pub(crate) fn has_attribute_ns(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    namespace: Option<String>,
    local_name: String,
) -> Result<bool, Throw> {
    Ok(get_attribute_ns(cx, this, namespace, local_name)?.is_some())
}

fn matches_selector(cx: &mut Cx<'_, '_, '_>, element: NodeId, selectors: &str) -> Result<bool, Throw> {
    let parsed = perceo_css::selector::parse(selectors)
        .map_err(|err| Throw::Dom("SyntaxError", format!("'{selectors}' is not a valid selector: {err}")))?;
    let document = cx.realm.document.borrow();
    let mut matcher = perceo_css::selector::Matcher::new(&document);
    Ok(parsed.slice().iter().any(|selector| matcher.matches(selector, element)))
}

pub(crate) fn closest(cx: &mut Cx<'_, '_, '_>, this: NodeId, selectors: String) -> Result<Option<NodeId>, Throw> {
    let parsed = perceo_css::selector::parse(&selectors)
        .map_err(|err| Throw::Dom("SyntaxError", format!("'{selectors}' is not a valid selector: {err}")))?;
    let document = cx.realm.document.borrow();
    let mut matcher = perceo_css::selector::Matcher::new(&document);
    let mut current = Some(this);
    while let Some(element) = current {
        if parsed.slice().iter().any(|selector| matcher.matches(selector, element)) {
            return Ok(Some(element));
        }
        current = document.parent(element).filter(|parent| document.is_element(*parent));
    }
    Ok(None)
}

pub(crate) fn matches(cx: &mut Cx<'_, '_, '_>, this: NodeId, selectors: String) -> Result<bool, Throw> {
    matches_selector(cx, this, &selectors)
}

pub(crate) fn webkit_matches_selector(cx: &mut Cx<'_, '_, '_>, this: NodeId, selectors: String) -> Result<bool, Throw> {
    matches_selector(cx, this, &selectors)
}

pub(crate) fn get_elements_by_tag_name<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    qualified_name: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(
        cx,
        InterfaceId::HTMLCollection,
        node_list::Source::ByTag,
        this,
        &qualified_name,
    )
}

pub(crate) fn get_elements_by_class_name<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    class_names: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(
        cx,
        InterfaceId::HTMLCollection,
        node_list::Source::ByClass,
        this,
        &class_names,
    )
}

/// Inserts `node` at one of the four positions around or inside `this`.
/// `Ok(false)` if the position needs a parent and there is none.
fn insert_adjacent(cx: &mut Cx<'_, '_, '_>, this: NodeId, position: &str, node: NodeId) -> Result<bool, Throw> {
    let (parent, next, first) = {
        let document = cx.realm.document.borrow();
        (
            document.parent(this),
            document.next_sibling(this),
            document.first_child(this),
        )
    };
    match position.to_ascii_lowercase().as_str() {
        "beforebegin" => match parent {
            Some(parent) => insert(cx, parent, node, Some(this))?,
            None => return Ok(false),
        },
        "afterend" => match parent {
            Some(parent) => insert(cx, parent, node, next)?,
            None => return Ok(false),
        },
        "afterbegin" => insert(cx, this, node, first)?,
        "beforeend" => insert(cx, this, node, None)?,
        other => {
            return Err(Throw::Dom(
                "SyntaxError",
                format!("'{other}' is not one of beforebegin, afterbegin, beforeend, afterend"),
            ))
        }
    }
    Ok(true)
}

pub(crate) fn insert_adjacent_element(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    position: String,
    element: NodeId,
) -> Result<Option<NodeId>, Throw> {
    Ok(insert_adjacent(cx, this, &position, element)?.then_some(element))
}

pub(crate) fn insert_adjacent_text(
    cx: &mut Cx<'_, '_, '_>,
    this: NodeId,
    position: String,
    data: String,
) -> Result<(), Throw> {
    let text = cx.realm.document.borrow_mut().create_text(&data)?;
    insert_adjacent(cx, this, &position, text)?;
    Ok(())
}

pub(crate) fn inner_html(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    let source = if is_template(cx, this) {
        template_content(cx, this)?
    } else {
        this
    };
    Ok(perceo_html::serialize_children(&cx.realm.document.borrow(), source))
}

pub(crate) fn set_inner_html<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let text = markup(cx, value)?;
    let fragment = parse_fragment(cx, this, &text)?;
    let target = if is_template(cx, this) {
        template_content(cx, this)?
    } else {
        this
    };
    remove_children(cx, target)?;
    insert(cx, target, fragment, None)
}

pub(crate) fn outer_html(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    Ok(perceo_html::serialize_node(&cx.realm.document.borrow(), this))
}

pub(crate) fn set_outer_html<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    value: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let text = markup(cx, value)?;
    let (parent, next) = {
        let document = cx.realm.document.borrow();
        (document.parent(this), document.next_sibling(this))
    };
    let Some(parent) = parent else { return Ok(()) };
    let context = if super::is_element(cx, parent) { parent } else { this };
    let fragment = parse_fragment(cx, context, &text)?;
    remove(cx, this)?;
    insert(cx, parent, fragment, next)
}

pub(crate) fn insert_adjacent_html<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    position: String,
    string: v8::Local<'s, v8::Value>,
) -> Result<(), Throw> {
    let text = markup(cx, string)?;
    let inside = matches!(position.to_ascii_lowercase().as_str(), "afterbegin" | "beforeend");
    let parent = cx.realm.document.borrow().parent(this);
    let context = match parent {
        Some(parent) if !inside && super::is_element(cx, parent) => parent,
        _ => this,
    };
    let fragment = parse_fragment(cx, context, &text)?;
    insert_adjacent(cx, this, &position, fragment)?;
    Ok(())
}
