//! `CSSStyleDeclaration` over an element's `style` attribute.
//!
//! The declarations live in the attribute and nowhere else: a script that
//! writes `element.style.display = "none"` changes the attribute, and the
//! visibility analysis, which reads attributes, sees it.

use crate::bindings::prelude::*;
use crate::bindings::support::{new_owned, owner_of, property_owner};

/// The style object of `owner`.
pub(crate) fn of<'s>(cx: &mut Cx<'_, 's, '_>, owner: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let state = v8::undefined(cx.scope);
    new_owned(cx, InterfaceId::CSSStyleDeclaration, owner, state.into())
}

/// Splits a declaration block into `(property, value)` pairs. Semicolons
/// inside parentheses or quotes (`url(data:...;base64,...)`) do not separate.
fn declarations(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut depth = 0_u32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut pieces = Vec::new();
    for (index, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                pieces.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    pieces.push(&text[start..]);
    for piece in pieces {
        if let Some((property, value)) = piece.split_once(':') {
            let property = property.trim();
            let value = value.trim();
            if !property.is_empty() && !value.is_empty() {
                // Custom properties are case-sensitive; the others are not.
                let property = if property.starts_with("--") {
                    property.to_owned()
                } else {
                    property.to_ascii_lowercase()
                };
                out.retain(|(existing, _): &(String, String)| *existing != property);
                out.push((property, value.to_owned()));
            }
        }
    }
    out
}

fn serialize(declarations: &[(String, String)]) -> String {
    declarations
        .iter()
        .map(|(property, value)| format!("{property}: {value};"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `backgroundColor` to `background-color`; `cssFloat` to `float`. `None`
/// for names that cannot be a CSS property (methods, symbols' descriptions).
fn property_from_idl(name: &str) -> Option<String> {
    if name == "cssFloat" {
        return Some(String::from("float"));
    }
    if name.starts_with("--") {
        return Some(name.to_owned());
    }
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'-') {
        return None;
    }
    let mut out = String::with_capacity(name.len() + 2);
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    // `webkitTransform` is `-webkit-transform`.
    if out.starts_with("webkit-") || out.starts_with("moz-") || out.starts_with("ms-") {
        out.insert(0, '-');
    }
    Some(out)
}

fn read(cx: &Cx<'_, '_, '_>, owner: NodeId) -> Vec<(String, String)> {
    declarations(cx.realm.document.borrow().attribute(owner, "style").unwrap_or(""))
}

fn write(cx: &Cx<'_, '_, '_>, owner: NodeId, declarations: &[(String, String)]) -> Result<(), Throw> {
    if declarations.is_empty() {
        cx.realm.remove_attribute(owner, "style")
    } else {
        cx.realm.set_attribute(owner, "style", &serialize(declarations))
    }
}

fn owner<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<NodeId, Throw> {
    owner_of(cx, this).ok_or_else(|| Throw::Type(String::from("Illegal invocation")))
}

fn set(cx: &Cx<'_, '_, '_>, owner: NodeId, property: &str, value: &str) -> Result<(), Throw> {
    let mut all = read(cx, owner);
    all.retain(|(existing, _)| existing != property);
    let value = value.trim();
    if !value.is_empty() {
        all.push((property.to_owned(), value.to_owned()));
    }
    write(cx, owner, &all)
}

pub(crate) fn css_text<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<String, Throw> {
    let owner = owner(cx, this)?;
    Ok(serialize(&read(cx, owner)))
}

pub(crate) fn set_css_text<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    value: String,
) -> Result<(), Throw> {
    let owner = owner(cx, this)?;
    write(cx, owner, &declarations(&value))
}

/// Replaces the inline declarations of `owner` with those in `text`.
pub(crate) fn set_text_of(cx: &mut Cx<'_, '_, '_>, owner: NodeId, text: &str) -> Result<(), Throw> {
    write(cx, owner, &declarations(text))
}

pub(crate) fn length<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<u32, Throw> {
    let owner = owner(cx, this)?;
    Ok(read(cx, owner).len() as u32)
}

pub(crate) fn item<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>, index: u32) -> Result<String, Throw> {
    let owner = owner(cx, this)?;
    Ok(read(cx, owner)
        .into_iter()
        .nth(index as usize)
        .map(|(property, _)| property)
        .unwrap_or_default())
}

pub(crate) fn get_property_value<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    property: String,
) -> Result<String, Throw> {
    let owner = owner(cx, this)?;
    let wanted = if property.starts_with("--") {
        property
    } else {
        property.to_ascii_lowercase()
    };
    Ok(read(cx, owner)
        .into_iter()
        .find(|(existing, _)| *existing == wanted)
        .map(|(_, value)| value.trim_end_matches("!important").trim().to_owned())
        .unwrap_or_default())
}

pub(crate) fn set_property<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    property: String,
    value: NullToEmpty,
    priority: Option<NullToEmpty>,
) -> Result<(), Throw> {
    let owner = owner(cx, this)?;
    let property = if property.starts_with("--") {
        property
    } else {
        property.to_ascii_lowercase()
    };
    let important = priority.is_some_and(|priority| priority.0.eq_ignore_ascii_case("important"));
    let value = if important && !value.0.trim().is_empty() {
        format!("{} !important", value.0.trim())
    } else {
        value.0
    };
    set(cx, owner, &property, &value)
}

pub(crate) fn remove_property<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    property: String,
) -> Result<String, Throw> {
    let old = get_property_value(cx, this, property.clone())?;
    let owner = owner(cx, this)?;
    let property = if property.starts_with("--") {
        property
    } else {
        property.to_ascii_lowercase()
    };
    set(cx, owner, &property, "")?;
    Ok(old)
}

fn key_of(scope: &mut v8::PinScope<'_, '_>, key: v8::Local<'_, v8::Name>) -> Option<String> {
    key.is_string()
        .then(|| key.to_rust_string_lossy(scope))
        .as_deref()
        .and_then(property_from_idl)
}

fn getter<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let Some(property) = key_of(scope, key) else {
        return v8::Intercepted::kNo;
    };
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    // Every CSS property reads as a string: the empty one when it is not set.
    let value = read(&cx, owner)
        .into_iter()
        .find(|(existing, _)| *existing == property)
        .map(|(_, value)| value)
        .unwrap_or_default();
    let value = cx.string(&value);
    rv.set(value.into());
    v8::Intercepted::kYes
}

fn setter<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    value: v8::Local<'s, v8::Value>,
    args: v8::PropertyCallbackArguments<'s>,
    _rv: v8::ReturnValue<'_, v8::Boolean>,
) -> v8::Intercepted {
    let Some(property) = key_of(scope, key) else {
        return v8::Intercepted::kNo;
    };
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    let text = if value.is_null_or_undefined() {
        Ok(String::new())
    } else {
        String::from_js(&mut cx, value)
    };
    if let Err(error) = text.and_then(|text| set(&cx, owner, &property, &text)) {
        throw(&mut cx, error);
    }
    v8::Intercepted::kYes
}

/// `style[0]`: the name of the declaration's property at that index.
fn indexed<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    index: u32,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    match read(&cx, owner).into_iter().nth(index as usize) {
        Some((property, _)) => {
            let name = cx.string(&property);
            rv.set(name.into());
            v8::Intercepted::kYes
        }
        // Past the end reads as undefined, like an array.
        None => v8::Intercepted::kNo,
    }
}

/// Makes `style.backgroundColor` and `style["background-color"]` read and
/// write the declaration, and `style[0]` name its first property. Names on
/// the prototype (`setProperty`, `cssText`) are found there first and never
/// reach these handlers.
pub(crate) fn install_special(t: &mut TemplateBuilder<'_, '_, '_>) {
    let handler = v8::NamedPropertyHandlerConfiguration::new()
        .getter(getter)
        .setter(setter)
        .flags(v8::PropertyHandlerFlags::ONLY_INTERCEPT_STRINGS | v8::PropertyHandlerFlags::NON_MASKING);
    t.instance().set_named_property_handler(handler);
    t.instance()
        .set_indexed_property_handler(v8::IndexedPropertyHandlerConfiguration::new().getter(indexed));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declaration_blocks_parse_and_serialize() {
        let parsed = declarations(
            "color: red; Background-Image: url(data:image/png;base64,AAAA); color: blue ;; --Gap: 4px;font:",
        );
        assert_eq!(
            parsed,
            [
                (
                    String::from("background-image"),
                    String::from("url(data:image/png;base64,AAAA)")
                ),
                (String::from("color"), String::from("blue")),
                (String::from("--Gap"), String::from("4px")),
            ]
        );
        assert_eq!(
            serialize(&parsed),
            "background-image: url(data:image/png;base64,AAAA); color: blue; --Gap: 4px;"
        );
        assert!(declarations("").is_empty() && declarations(" ; ").is_empty());
        assert_eq!(declarations("content: \"a;b\"")[0].1, "\"a;b\"");
    }

    #[test]
    fn property_names_map_from_their_javascript_spelling() {
        assert_eq!(
            property_from_idl("backgroundColor").as_deref(),
            Some("background-color")
        );
        assert_eq!(property_from_idl("opacity").as_deref(), Some("opacity"));
        assert_eq!(property_from_idl("cssFloat").as_deref(), Some("float"));
        assert_eq!(
            property_from_idl("webkitTransform").as_deref(),
            Some("-webkit-transform")
        );
        assert_eq!(property_from_idl("--main-gap").as_deref(), Some("--main-gap"));
        assert_eq!(property_from_idl("0"), None);
        assert_eq!(property_from_idl(""), None);
    }
}
