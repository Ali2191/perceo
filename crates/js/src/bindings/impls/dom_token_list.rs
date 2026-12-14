//! `DOMTokenList`: the space-separated tokens of an attribute (`classList`).

use crate::bindings::prelude::*;
use crate::bindings::support::{new_owned, owner_of, property_owner};

/// The token list over `attribute` of `owner`.
pub(crate) fn of<'s>(
    cx: &mut Cx<'_, 's, '_>,
    owner: NodeId,
    attribute: &str,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let state = cx.string(attribute);
    new_owned(cx, InterfaceId::DOMTokenList, owner, state.into())
}

fn target(cx: &mut Cx<'_, '_, '_>, list: v8::Local<'_, v8::Object>) -> Result<(NodeId, String), Throw> {
    let owner = owner_of(cx, list).ok_or_else(|| Throw::Type(String::from("Illegal invocation")))?;
    let attribute = state_of(cx, list)
        .map(|state| state.to_rust_string_lossy(cx.scope))
        .unwrap_or_else(|| String::from("class"));
    Ok((owner, attribute))
}

fn tokens(cx: &mut Cx<'_, '_, '_>, list: v8::Local<'_, v8::Object>) -> Result<Vec<String>, Throw> {
    let (owner, attribute) = target(cx, list)?;
    let document = cx.realm.document.borrow();
    let mut tokens: Vec<String> = Vec::new();
    for token in document
        .attribute(owner, &attribute)
        .unwrap_or("")
        .split_ascii_whitespace()
    {
        if !tokens.iter().any(|seen| seen == token) {
            tokens.push(token.to_owned());
        }
    }
    Ok(tokens)
}

fn store(cx: &mut Cx<'_, '_, '_>, list: v8::Local<'_, v8::Object>, tokens: &[String]) -> Result<(), Throw> {
    let (owner, attribute) = target(cx, list)?;
    cx.realm.set_attribute(owner, &attribute, &tokens.join(" "))
}

fn valid(token: &str) -> Result<(), Throw> {
    if token.is_empty() {
        return Err(Throw::Dom("SyntaxError", String::from("the token must not be empty")));
    }
    if token.contains(|c: char| c.is_ascii_whitespace()) {
        return Err(Throw::Dom(
            "InvalidCharacterError",
            String::from("the token must not contain white space"),
        ));
    }
    Ok(())
}

pub(crate) fn length<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<u32, Throw> {
    Ok(tokens(cx, this)?.len() as u32)
}

pub(crate) fn item<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    index: u32,
) -> Result<Option<String>, Throw> {
    Ok(tokens(cx, this)?.into_iter().nth(index as usize))
}

pub(crate) fn contains<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    token: String,
) -> Result<bool, Throw> {
    Ok(tokens(cx, this)?.contains(&token))
}

pub(crate) fn add<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    added: Vec<String>,
) -> Result<(), Throw> {
    let mut tokens = tokens(cx, this)?;
    for token in added {
        valid(&token)?;
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    store(cx, this, &tokens)
}

pub(crate) fn remove<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    removed: Vec<String>,
) -> Result<(), Throw> {
    let mut tokens = tokens(cx, this)?;
    for token in &removed {
        valid(token)?;
    }
    tokens.retain(|token| !removed.contains(token));
    store(cx, this, &tokens)
}

pub(crate) fn toggle<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    token: String,
    force: Option<bool>,
) -> Result<bool, Throw> {
    valid(&token)?;
    let mut tokens = tokens(cx, this)?;
    let present = tokens.contains(&token);
    let wanted = force.unwrap_or(!present);
    if wanted == present {
        return Ok(present);
    }
    if wanted {
        tokens.push(token);
    } else {
        tokens.retain(|own| *own != token);
    }
    store(cx, this, &tokens)?;
    Ok(wanted)
}

pub(crate) fn replace<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    token: String,
    new_token: String,
) -> Result<bool, Throw> {
    valid(&token)?;
    valid(&new_token)?;
    let mut tokens = tokens(cx, this)?;
    let Some(position) = tokens.iter().position(|own| *own == token) else {
        return Ok(false);
    };
    if tokens.contains(&new_token) {
        tokens.remove(position);
    } else {
        tokens[position] = new_token;
    }
    store(cx, this, &tokens)?;
    Ok(true)
}

pub(crate) fn value<'s>(cx: &mut Cx<'_, 's, '_>, this: v8::Local<'s, v8::Object>) -> Result<String, Throw> {
    let (owner, attribute) = target(cx, this)?;
    let document = cx.realm.document.borrow();
    Ok(document.attribute(owner, &attribute).unwrap_or("").to_owned())
}

pub(crate) fn set_value<'s>(
    cx: &mut Cx<'_, 's, '_>,
    this: v8::Local<'s, v8::Object>,
    value: String,
) -> Result<(), Throw> {
    let (owner, attribute) = target(cx, this)?;
    cx.realm.set_attribute(owner, &attribute, &value)
}

fn indexed<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    index: u32,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((holder, _)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    match tokens(&mut cx, holder)
        .ok()
        .and_then(|tokens| tokens.into_iter().nth(index as usize))
    {
        Some(token) => {
            let token = cx.string(&token);
            rv.set(token.into());
            v8::Intercepted::kYes
        }
        None => v8::Intercepted::kNo,
    }
}

/// Makes `list[0]` work.
pub(crate) fn install_special(t: &mut TemplateBuilder<'_, '_, '_>) {
    let handler = v8::IndexedPropertyHandlerConfiguration::new().getter(indexed);
    t.instance().set_indexed_property_handler(handler);
}
