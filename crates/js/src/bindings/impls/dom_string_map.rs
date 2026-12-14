//! `DOMStringMap`: `element.dataset`, a view of the `data-*` attributes.

use crate::bindings::prelude::*;
use crate::bindings::support::{new_owned, property_owner};

/// The dataset of `owner`.
pub(crate) fn of<'s>(cx: &mut Cx<'_, 's, '_>, owner: NodeId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let state = v8::undefined(cx.scope);
    new_owned(cx, InterfaceId::DOMStringMap, owner, state.into())
}

/// `fooBar` to `data-foo-bar`; `None` for a name the mapping does not cover.
fn attribute_name(property: &str) -> Option<String> {
    let mut name = String::from("data-");
    for c in property.chars() {
        if c.is_ascii_uppercase() {
            name.push('-');
            name.push(c.to_ascii_lowercase());
        } else {
            name.push(c);
        }
    }
    (!property.is_empty()).then_some(name)
}

/// `data-foo-bar` to `fooBar`.
fn property_name(attribute: &str) -> Option<String> {
    let rest = attribute.strip_prefix("data-")?;
    let mut name = String::with_capacity(rest.len());
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('-', Some(next)) if next.is_ascii_lowercase() => {
                name.push(next.to_ascii_uppercase());
                chars.next();
            }
            _ => name.push(c),
        }
    }
    Some(name)
}

fn key_of(scope: &mut v8::PinScope<'_, '_>, key: v8::Local<'_, v8::Name>) -> Option<String> {
    // Symbols (`Symbol.toPrimitive` and the like) are not data attributes.
    key.is_string().then(|| key.to_rust_string_lossy(scope))
}

fn getter<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Value>,
) -> v8::Intercepted {
    let Some(name) = key_of(scope, key).as_deref().and_then(attribute_name) else {
        return v8::Intercepted::kNo;
    };
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    let value = cx.realm.document.borrow().attribute(owner, &name).map(str::to_owned);
    match value {
        Some(value) => {
            let value = cx.string(&value);
            rv.set(value.into());
            v8::Intercepted::kYes
        }
        None => v8::Intercepted::kNo,
    }
}

fn setter<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    value: v8::Local<'s, v8::Value>,
    args: v8::PropertyCallbackArguments<'s>,
    _rv: v8::ReturnValue<'_, v8::Boolean>,
) -> v8::Intercepted {
    let Some(name) = key_of(scope, key).as_deref().and_then(attribute_name) else {
        return v8::Intercepted::kNo;
    };
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    let outcome = String::from_js(&mut cx, value).and_then(|value| cx.realm.set_attribute(owner, &name, &value));
    if let Err(error) = outcome {
        throw(&mut cx, error);
    }
    v8::Intercepted::kYes
}

fn deleter<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    key: v8::Local<'s, v8::Name>,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Boolean>,
) -> v8::Intercepted {
    let Some(name) = key_of(scope, key).as_deref().and_then(attribute_name) else {
        return v8::Intercepted::kNo;
    };
    let Some(mut cx) = Cx::enter(scope) else {
        return v8::Intercepted::kNo;
    };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return v8::Intercepted::kNo;
    };
    if let Err(error) = cx.realm.remove_attribute(owner, &name) {
        throw(&mut cx, error);
    }
    rv.set_bool(true);
    v8::Intercepted::kYes
}

fn enumerator<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    args: v8::PropertyCallbackArguments<'s>,
    mut rv: v8::ReturnValue<'_, v8::Array>,
) {
    let Some(mut cx) = Cx::enter(scope) else { return };
    let Some((_, owner)) = property_owner(&mut cx, &args) else {
        return;
    };
    let names: Vec<String> = cx
        .realm
        .document
        .borrow()
        .attributes(owner)
        .filter_map(|(name, _)| property_name(name))
        .collect();
    let array = v8::Array::new(cx.scope, names.len() as i32);
    for (index, name) in names.iter().enumerate() {
        let name = cx.string(name);
        let _ = array.set_index(cx.scope, index as u32, name.into());
    }
    rv.set(array);
}

/// Makes `dataset.fooBar` read, write, delete and enumerate `data-foo-bar`.
pub(crate) fn install_special(t: &mut TemplateBuilder<'_, '_, '_>) {
    let handler = v8::NamedPropertyHandlerConfiguration::new()
        .getter(getter)
        .setter(setter)
        .deleter(deleter)
        .enumerator(enumerator)
        .flags(v8::PropertyHandlerFlags::ONLY_INTERCEPT_STRINGS);
    t.instance().set_named_property_handler(handler);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_both_ways() {
        assert_eq!(attribute_name("fooBar").as_deref(), Some("data-foo-bar"));
        assert_eq!(attribute_name("id").as_deref(), Some("data-id"));
        assert_eq!(attribute_name(""), None);
        assert_eq!(property_name("data-foo-bar").as_deref(), Some("fooBar"));
        assert_eq!(property_name("data-x-1").as_deref(), Some("x-1"));
        assert_eq!(property_name("class"), None);
    }
}
