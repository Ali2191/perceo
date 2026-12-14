//! `Document`.

use super::{document_node, event, insert, location, node_list};
use crate::bindings::prelude::*;

pub(crate) fn constructor<'s>(_cx: &mut Cx<'_, 's, '_>, _this: v8::Local<'s, v8::Object>) -> Result<(), Throw> {
    Err(Throw::Dom(
        "NotSupportedError",
        String::from("a page has one document; creating another is not supported"),
    ))
}

pub(crate) fn url(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<String, Throw> {
    Ok(cx.realm.url.borrow().to_string())
}

pub(crate) fn document_uri(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    url(cx, this)
}

pub(crate) fn compat_mode(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    Ok(match cx.realm.document.borrow().quirks_mode() {
        perceo_dom::QuirksMode::Quirks => "BackCompat",
        _ => "CSS1Compat",
    })
}

pub(crate) fn character_set(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    // The document was decoded before parsing; scripts see text.
    Ok("UTF-8")
}

pub(crate) fn content_type(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    Ok("text/html")
}

fn child_element(cx: &Cx<'_, '_, '_>, parent: NodeId, tags: &[&str]) -> Option<NodeId> {
    let document = cx.realm.document.borrow();
    let found = document
        .children(parent)
        .find(|id| document.tag(*id).is_some_and(|tag| tags.contains(&tag)));
    found
}

pub(crate) fn document_element(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    let document = cx.realm.document.borrow();
    let first = document.children(this).find(|id| document.is_element(*id));
    Ok(first)
}

pub(crate) fn head(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(document_element(cx, this)?.and_then(|html| child_element(cx, html, &["head"])))
}

pub(crate) fn body(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(document_element(cx, this)?.and_then(|html| child_element(cx, html, &["body", "frameset"])))
}

pub(crate) fn set_body(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: Option<NodeId>) -> Result<(), Throw> {
    let (Some(new_body), Some(html)) = (value, document_element(cx, this)?) else {
        return Err(Throw::Dom(
            "HierarchyRequestError",
            String::from("the body must be a body element in a document that has a root element"),
        ));
    };
    if let Some(old) = body(cx, this)? {
        if old == new_body {
            return Ok(());
        }
        super::remove(cx, old)?;
    }
    insert(cx, html, new_body, None)
}

pub(crate) fn get_elements_by_tag_name<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    name: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(cx, InterfaceId::HTMLCollection, node_list::Source::ByTag, this, &name)
}

pub(crate) fn get_elements_by_class_name<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    names: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(
        cx,
        InterfaceId::HTMLCollection,
        node_list::Source::ByClass,
        this,
        &names,
    )
}

pub(crate) fn get_elements_by_name<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: NodeId,
    name: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    node_list::live(cx, InterfaceId::NodeList, node_list::Source::ByName, this, &name)
}

fn valid_name(name: &str) -> Result<(), Throw> {
    let bad =
        name.is_empty() || name.contains(|c: char| c.is_ascii_whitespace() || matches!(c, '<' | '>' | '/' | '\0'));
    if bad {
        return Err(Throw::Dom(
            "InvalidCharacterError",
            format!("'{name}' is not a valid element name"),
        ));
    }
    Ok(())
}

pub(crate) fn create_element<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: NodeId,
    local_name: String,
    _options: Option<v8::Local<'s, v8::Value>>,
) -> Result<NodeId, Throw> {
    valid_name(&local_name)?;
    // In an HTML document the name is lower-cased.
    let name = local_name.to_ascii_lowercase();
    let element = cx.realm.document.borrow_mut().create_element(&name, &[])?;
    if name == "script" {
        cx.realm.force_async.borrow_mut().insert(element.get());
    }
    Ok(element)
}

pub(crate) fn create_element_ns<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: NodeId,
    namespace: Option<String>,
    qualified_name: String,
    _options: Option<v8::Local<'s, v8::Value>>,
) -> Result<NodeId, Throw> {
    valid_name(&qualified_name)?;
    let namespace = match namespace.as_deref() {
        Some("http://www.w3.org/1999/xhtml") => Namespace::Html,
        Some("http://www.w3.org/2000/svg") => Namespace::Svg,
        Some("http://www.w3.org/1998/Math/MathML") => Namespace::MathMl,
        _ => Namespace::Other,
    };
    // The arena keeps local names; a prefix (`svg:rect`) is dropped.
    let local = qualified_name.rsplit(':').next().unwrap_or(&qualified_name);
    let html_script = namespace == Namespace::Html && local == "script";
    let element = cx
        .realm
        .document
        .borrow_mut()
        .create_element_ns(namespace, local, &[])?;
    if html_script {
        cx.realm.force_async.borrow_mut().insert(element.get());
    }
    Ok(element)
}

pub(crate) fn create_document_fragment(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<NodeId, Throw> {
    Ok(cx.realm.document.borrow_mut().create_fragment()?)
}

pub(crate) fn create_text_node(cx: &mut Cx<'_, '_, '_>, _this: NodeId, data: String) -> Result<NodeId, Throw> {
    Ok(cx.realm.document.borrow_mut().create_text(&data)?)
}

pub(crate) fn create_comment(cx: &mut Cx<'_, '_, '_>, _this: NodeId, data: String) -> Result<NodeId, Throw> {
    Ok(cx.realm.document.borrow_mut().create_comment(&data)?)
}

pub(crate) fn import_node<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: NodeId,
    node: NodeId,
    options: Option<v8::Local<'s, v8::Value>>,
) -> Result<NodeId, Throw> {
    // The option is a boolean (deep) or a dictionary whose `selfOnly` means shallow.
    let deep = match options {
        None => false,
        Some(options) => match v8::Local::<v8::Object>::try_from(options) {
            Ok(dictionary) => !cx
                .get(dictionary, "selfOnly")
                .is_some_and(|value| value.boolean_value(cx.scope)),
            Err(_) => options.boolean_value(cx.scope),
        },
    };
    super::node::clone_node(cx, node, Some(deep))
}

pub(crate) fn adopt_node(cx: &mut Cx<'_, '_, '_>, _this: NodeId, node: NodeId) -> Result<NodeId, Throw> {
    // There is one document: adopting is detaching.
    if node == document_node(cx) {
        return Err(Throw::Dom(
            "NotSupportedError",
            String::from("a document cannot be adopted"),
        ));
    }
    cx.realm.document.borrow_mut().detach(node)?;
    cx.realm.mutated();
    Ok(node)
}

pub(crate) fn create_event<'s>(
    cx: &mut Cx<'_, 's, '_>,
    _this: NodeId,
    interface: String,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let known = [
        "event",
        "events",
        "htmlevents",
        "customevent",
        "uievent",
        "uievents",
        "mouseevent",
        "mouseevents",
        "keyboardevent",
    ];
    if !known.contains(&interface.to_ascii_lowercase().as_str()) {
        return Err(Throw::Dom(
            "NotSupportedError",
            format!("'{interface}' is not an event interface this engine can create"),
        ));
    }
    // An uninitialised event: `initEvent` gives it its type.
    let created = event::create(cx, "", false, false)?;
    let state = state_of(cx, created).and_then(|state| v8::Local::<v8::Object>::try_from(state).ok());
    if let Some(state) = state {
        let untrusted = v8::Boolean::new(cx.scope, false);
        cx.set(state, "trusted", untrusted.into());
    }
    Ok(created)
}

pub(crate) fn location<'s>(cx: &mut Cx<'_, 's, '_>, _this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    location::object(cx)
}

pub(crate) fn set_location<'s>(cx: &mut Cx<'_, 's, '_>, _this: NodeId, value: String) -> Result<(), Throw> {
    location::navigate(cx, &value)
}

pub(crate) fn referrer(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    Ok("")
}

pub(crate) fn cookie(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    // Cookies stay in the network layer's jar; scripts do not read them yet.
    Ok("")
}

pub(crate) fn set_cookie(_cx: &mut Cx<'_, '_, '_>, _this: NodeId, _value: String) -> Result<(), Throw> {
    Ok(())
}

pub(crate) fn ready_state(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    Ok(cx.realm.ready_state.get().as_str())
}

fn title_element(cx: &Cx<'_, '_, '_>) -> Option<NodeId> {
    let document = cx.realm.document.borrow();
    let found = document
        .descendants(document.root())
        .find(|id| document.tag(*id) == Some("title") && document.namespace(*id) == Some(Namespace::Html));
    found
}

pub(crate) fn title(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<String, Throw> {
    let Some(element) = title_element(cx) else {
        return Ok(String::new());
    };
    let text = cx.realm.document.borrow().text_content(element);
    Ok(text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
}

pub(crate) fn set_title(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
    let element = match title_element(cx) {
        Some(element) => element,
        None => {
            let Some(head) = head(cx, this)? else {
                return Ok(());
            };
            let created = cx.realm.document.borrow_mut().create_element("title", &[])?;
            insert(cx, head, created, None)?;
            created
        }
    };
    super::node::set_text_content(cx, element, Some(value))
}

pub(crate) fn current_script(cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<Option<NodeId>, Throw> {
    Ok(cx.realm.current_script.get())
}

pub(crate) fn default_view<'s>(cx: &mut Cx<'_, 's, '_>, _this: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    Ok(cx.scope.get_current_context().global(cx.scope))
}

pub(crate) fn hidden(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<bool, Throw> {
    // The page is treated as the one being looked at.
    Ok(false)
}

pub(crate) fn visibility_state(_cx: &mut Cx<'_, '_, '_>, _this: NodeId) -> Result<&'static str, Throw> {
    Ok("visible")
}
