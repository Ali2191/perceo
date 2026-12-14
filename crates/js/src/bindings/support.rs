//! What the generated callbacks are written against: the call context, the
//! conversions between JavaScript values and Rust values, the template
//! builder, and the helpers for reflected attributes.
//!
//! Nothing here is specific to one interface. The contract is spelled out
//! at the top of the generated file.

use std::rc::Rc;

use perceo_dom::{DomError, NodeId};

use super::InterfaceId;
use crate::realm::Realm;

/// Every wrapper object has this many internal fields.
pub(crate) const INTERNAL_FIELDS: usize = 3;
/// Field 0: for a node, its arena id.
pub(crate) const FIELD_NODE: usize = 0;
/// Field 1: the interface the object was created as (`InterfaceId + 1`).
pub(crate) const FIELD_BRAND: usize = 1;
/// Field 2: for interfaces whose state is JavaScript values (an event's
/// fields, a URL's text), that state. It lives and dies with the object, so
/// nothing on the Rust side has to be told when the object is collected.
pub(crate) const FIELD_STATE: usize = 2;

/// The receiver of members of the global interface: the realm itself.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Global;

/// A string argument marked `[LegacyNullToEmptyString]`: `null` is `""`.
#[derive(Debug, Clone)]
pub(crate) struct NullToEmpty(pub(crate) String);

/// What a callback works with: V8's scope and the page's state.
pub(crate) struct Cx<'a, 's, 'i> {
    pub(crate) scope: &'a mut v8::PinScope<'s, 'i>,
    pub(crate) realm: Rc<Realm>,
}

impl<'a, 's, 'i> Cx<'a, 's, 'i> {
    /// The context of a callback, or `None` if the page it belonged to is gone.
    pub(crate) fn enter(scope: &'a mut v8::PinScope<'s, 'i>) -> Option<Self> {
        let realm = scope.get_current_context().get_slot::<Realm>()?;
        Some(Self { scope, realm })
    }

    /// A JavaScript string. Text too long for V8 becomes the empty string.
    pub(crate) fn string(&mut self, text: &str) -> v8::Local<'s, v8::String> {
        v8::String::new(self.scope, text).unwrap_or_else(|| v8::String::empty(self.scope))
    }

    /// The wrapper of a node as a value; `null` if V8 could not create one.
    pub(crate) fn node(&mut self, id: NodeId) -> v8::Local<'s, v8::Value> {
        match self.realm.wrap(self.scope, id) {
            Some(wrapper) => wrapper.into(),
            None => v8::null(self.scope).into(),
        }
    }

    /// Reads a property of an object; `None` if reading threw.
    pub(crate) fn get(&mut self, object: v8::Local<'s, v8::Object>, key: &str) -> Option<v8::Local<'s, v8::Value>> {
        let key = self.string(key);
        object.get(self.scope, key.into())
    }

    /// Sets a property of an object.
    pub(crate) fn set(&mut self, object: v8::Local<'s, v8::Object>, key: &str, value: v8::Local<'s, v8::Value>) {
        let key = self.string(key);
        let _ = object.set(self.scope, key.into(), value);
    }
}

/// An exception for the calling script.
#[derive(Debug)]
pub(crate) enum Throw {
    /// `TypeError`.
    Type(String),
    /// `RangeError`.
    Range(String),
    /// `SyntaxError`.
    Syntax(String),
    /// A `DOMException`-style error: an `Error` whose `name` is the given one.
    Dom(&'static str, String),
    /// V8 already has an exception pending (a conversion or a callback threw).
    Pending,
}

impl From<DomError> for Throw {
    fn from(err: DomError) -> Self {
        let name = match err {
            DomError::ReferenceNotAChild | DomError::UnknownNode(_) => "NotFoundError",
            DomError::TooLarge(_) => "QuotaExceededError",
            DomError::NotAContainer
            | DomError::DocumentAsChild
            | DomError::WouldCreateCycle
            | DomError::WrongKind => "HierarchyRequestError",
        };
        Self::Dom(name, err.to_string())
    }
}

/// Throws `error` in the calling script.
pub(crate) fn throw(cx: &mut Cx<'_, '_, '_>, error: Throw) {
    let (constructor, name, message): (fn(&v8::PinScope<'_, '_>, v8::Local<'_, v8::String>) -> v8::Local<'_, v8::Value>, _, _) =
        match error {
            Throw::Pending => return,
            Throw::Type(message) => (type_error, None, message),
            Throw::Range(message) => (range_error, None, message),
            Throw::Syntax(message) => (syntax_error, None, message),
            Throw::Dom(name, message) => (plain_error, Some(name), message),
        };
    let message = cx.string(&message);
    let exception = constructor(cx.scope, message);
    if let (Some(name), Ok(object)) = (name, v8::Local::<v8::Object>::try_from(exception)) {
        let value = cx.string(name);
        cx.set(object, "name", value.into());
    }
    cx.scope.throw_exception(exception);
}

fn type_error<'s>(scope: &v8::PinScope<'s, '_>, message: v8::Local<'_, v8::String>) -> v8::Local<'s, v8::Value> {
    v8::Exception::type_error(scope, message)
}

fn range_error<'s>(scope: &v8::PinScope<'s, '_>, message: v8::Local<'_, v8::String>) -> v8::Local<'s, v8::Value> {
    v8::Exception::range_error(scope, message)
}

fn syntax_error<'s>(scope: &v8::PinScope<'s, '_>, message: v8::Local<'_, v8::String>) -> v8::Local<'s, v8::Value> {
    v8::Exception::syntax_error(scope, message)
}

fn plain_error<'s>(scope: &v8::PinScope<'s, '_>, message: v8::Local<'_, v8::String>) -> v8::Local<'s, v8::Value> {
    v8::Exception::error(scope, message)
}

/// The node a wrapper object stands for, if `value` is a node wrapper of this page.
pub(crate) fn node_of(cx: &mut Cx<'_, '_, '_>, value: v8::Local<'_, v8::Value>) -> Option<NodeId> {
    let object = v8::Local::<v8::Object>::try_from(value).ok()?;
    let interface = brand_of(cx, object)?;
    if !interface.is_node() {
        return None;
    }
    let field = object.get_internal_field(cx.scope, FIELD_NODE)?;
    let number = v8::Local::<v8::Value>::try_from(field).ok()?.uint32_value(cx.scope)?;
    cx.realm.document.borrow().node_id(number)
}

/// The interface an object was created as, if it is one of ours.
pub(crate) fn brand_of(cx: &mut Cx<'_, '_, '_>, object: v8::Local<'_, v8::Object>) -> Option<InterfaceId> {
    if object.internal_field_count() < INTERNAL_FIELDS {
        return None;
    }
    let field = object.get_internal_field(cx.scope, FIELD_BRAND)?;
    let value = v8::Local::<v8::Value>::try_from(field).ok()?;
    if !value.is_uint32() {
        return None;
    }
    let brand = value.uint32_value(cx.scope)? as usize;
    InterfaceId::ALL.get(brand.checked_sub(1)?).copied()
}

/// True if `interface` is `ancestor` or inherits from it.
pub(crate) fn inherits(interface: InterfaceId, ancestor: InterfaceId) -> bool {
    let mut current = Some(interface);
    while let Some(found) = current {
        if found == ancestor {
            return true;
        }
        current = found.parent();
    }
    false
}

/// The JavaScript state of a value-like object (see [`FIELD_STATE`]).
pub(crate) fn state_of<'s>(cx: &mut Cx<'_, 's, '_>, object: v8::Local<'s, v8::Object>) -> Option<v8::Local<'s, v8::Value>> {
    if object.internal_field_count() < INTERNAL_FIELDS {
        return None;
    }
    let field = object.get_internal_field(cx.scope, FIELD_STATE)?;
    v8::Local::<v8::Value>::try_from(field).ok()
}

/// Stores the JavaScript state of a value-like object.
pub(crate) fn set_state(object: v8::Local<'_, v8::Object>, state: v8::Local<'_, v8::Value>) {
    object.set_internal_field(FIELD_STATE, state.into());
}

/// Creates an object of `interface` (not a node: nodes come from [`Realm::wrap`]).
pub(crate) fn new_object<'s>(cx: &mut Cx<'_, 's, '_>, interface: InterfaceId) -> Result<v8::Local<'s, v8::Object>, Throw> {
    cx.realm.instantiate(cx.scope, interface).ok_or(Throw::Pending)
}

/// How a callback obtains the node it was called on.
pub(crate) trait Receiver<'s>: Sized {
    /// The receiver, or `None` after throwing.
    fn receiver(cx: &mut Cx<'_, 's, '_>, args: &v8::FunctionCallbackArguments<'s>) -> Option<Self>;
}

impl<'s> Receiver<'s> for NodeId {
    fn receiver(cx: &mut Cx<'_, 's, '_>, args: &v8::FunctionCallbackArguments<'s>) -> Option<Self> {
        let found = node_of(cx, args.this().into());
        if found.is_none() {
            throw(cx, Throw::Type(String::from("Illegal invocation")));
        }
        found
    }
}

/// A Rust value made from a JavaScript value, by the WebIDL conversion for its type.
pub(crate) trait FromJs<'s>: Sized {
    /// Converts, or says what to throw.
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw>;
}

impl<'s> FromJs<'s> for bool {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        Ok(value.boolean_value(cx.scope))
    }
}

impl<'s> FromJs<'s> for i32 {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        value.int32_value(cx.scope).ok_or(Throw::Pending)
    }
}

impl<'s> FromJs<'s> for u32 {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        value.uint32_value(cx.scope).ok_or(Throw::Pending)
    }
}

impl<'s> FromJs<'s> for f64 {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        value.number_value(cx.scope).ok_or(Throw::Pending)
    }
}

impl<'s> FromJs<'s> for String {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        let text = value.to_string(cx.scope).ok_or(Throw::Pending)?;
        Ok(text.to_rust_string_lossy(cx.scope))
    }
}

impl<'s> FromJs<'s> for NullToEmpty {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        if value.is_null() {
            return Ok(Self(String::new()));
        }
        String::from_js(cx, value).map(Self)
    }
}

impl<'s> FromJs<'s> for NodeId {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        node_of(cx, value).ok_or_else(|| Throw::Type(String::from("is not a Node of this document")))
    }
}

impl<'s> FromJs<'s> for v8::Local<'s, v8::Value> {
    fn from_js(_: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        Ok(value)
    }
}

impl<'s> FromJs<'s> for v8::Local<'s, v8::Object> {
    fn from_js(_: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        v8::Local::<v8::Object>::try_from(value).map_err(|_| Throw::Type(String::from("is not an object")))
    }
}

impl<'s, T: FromJs<'s>> FromJs<'s> for Option<T> {
    fn from_js(cx: &mut Cx<'_, 's, '_>, value: v8::Local<'s, v8::Value>) -> Result<Self, Throw> {
        if value.is_null_or_undefined() {
            Ok(None)
        } else {
            T::from_js(cx, value).map(Some)
        }
    }
}

/// A JavaScript value made from what an implementation returned.
pub(crate) trait IntoJs<'s> {
    /// Converts.
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value>;
}

impl<'s> IntoJs<'s> for () {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        v8::undefined(cx.scope).into()
    }
}

impl<'s> IntoJs<'s> for bool {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        v8::Boolean::new(cx.scope, self).into()
    }
}

impl<'s> IntoJs<'s> for i32 {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        v8::Integer::new(cx.scope, self).into()
    }
}

impl<'s> IntoJs<'s> for u32 {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        v8::Integer::new_from_unsigned(cx.scope, self).into()
    }
}

impl<'s> IntoJs<'s> for f64 {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        v8::Number::new(cx.scope, self).into()
    }
}

impl<'s> IntoJs<'s> for String {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        cx.string(&self).into()
    }
}

impl<'s> IntoJs<'s> for &str {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        cx.string(self).into()
    }
}

impl<'s> IntoJs<'s> for NodeId {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        cx.node(self)
    }
}

impl<'s> IntoJs<'s> for v8::Local<'s, v8::Value> {
    fn into_js(self, _: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        self
    }
}

impl<'s> IntoJs<'s> for v8::Local<'s, v8::Object> {
    fn into_js(self, _: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        self.into()
    }
}

impl<'s, T: IntoJs<'s>> IntoJs<'s> for Option<T> {
    fn into_js(self, cx: &mut Cx<'_, 's, '_>) -> v8::Local<'s, v8::Value> {
        match self {
            Some(value) => value.into_js(cx),
            None => v8::null(cx.scope).into(),
        }
    }
}

/// Throws a `TypeError` and returns false if fewer than `required` arguments were passed.
pub(crate) fn arity(cx: &mut Cx<'_, '_, '_>, args: &v8::FunctionCallbackArguments<'_>, required: i32, what: &str) -> bool {
    if args.length() >= required {
        return true;
    }
    let plural = if required == 1 { "" } else { "s" };
    let message = format!(
        "{what}: {required} argument{plural} required, but only {} present",
        args.length()
    );
    throw(cx, Throw::Type(message));
    false
}

/// Throws a `TypeError` and returns false unless the constructor was called with `new`.
pub(crate) fn construct_call(cx: &mut Cx<'_, '_, '_>, args: &v8::FunctionCallbackArguments<'_>, name: &str) -> bool {
    if args.is_construct_call() {
        return true;
    }
    throw(
        cx,
        Throw::Type(format!("{name} constructor: 'new' is required")),
    );
    false
}

fn conversion_failed(cx: &mut Cx<'_, '_, '_>, error: Throw, index: i32, what: &str) {
    let error = match error {
        Throw::Type(message) => Throw::Type(format!("{what}: argument {} {message}", index + 1)),
        other => other,
    };
    throw(cx, error);
}

/// Converts a required argument; `None` after throwing.
pub(crate) fn arg<'s, T: FromJs<'s>>(
    cx: &mut Cx<'_, 's, '_>,
    args: &v8::FunctionCallbackArguments<'s>,
    index: i32,
    what: &str,
) -> Option<T> {
    match T::from_js(cx, args.get(index)) {
        Ok(value) => Some(value),
        Err(error) => {
            conversion_failed(cx, error, index, what);
            None
        }
    }
}

/// Converts an optional argument: `Some(None)` if it is absent or `undefined`.
pub(crate) fn opt_arg<'s, T: FromJs<'s>>(
    cx: &mut Cx<'_, 's, '_>,
    args: &v8::FunctionCallbackArguments<'s>,
    index: i32,
    what: &str,
) -> Option<Option<T>> {
    if index >= args.length() || args.get(index).is_undefined() {
        return Some(None);
    }
    arg(cx, args, index, what).map(Some)
}

/// Converts the arguments from `from` on.
pub(crate) fn rest_args<'s, T: FromJs<'s>>(
    cx: &mut Cx<'_, 's, '_>,
    args: &v8::FunctionCallbackArguments<'s>,
    from: i32,
    what: &str,
) -> Option<Vec<T>> {
    (from..args.length())
        .map(|index| arg(cx, args, index, what))
        .collect()
}

/// Hands an implementation's result to the script: the value, or the exception.
pub(crate) fn finish<'s, T: IntoJs<'s>>(cx: &mut Cx<'_, 's, '_>, rv: &mut v8::ReturnValue<'s, v8::Value>, result: Result<T, Throw>) {
    match result {
        Ok(value) => {
            let value = value.into_js(cx);
            rv.set(value);
        }
        Err(error) => throw(cx, error),
    }
}

/// The constructor of an interface that scripts cannot construct.
pub(crate) fn illegal_constructor<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    _: v8::FunctionCallbackArguments<'s>,
    _: v8::ReturnValue<'s, v8::Value>,
) {
    if let Some(mut cx) = Cx::enter(scope) {
        throw(&mut cx, Throw::Type(String::from("Illegal constructor")));
    }
}

/// Builds one interface's template: its constructor, prototype chain,
/// methods, accessors and constants.
pub(crate) struct TemplateBuilder<'a, 's, 'i> {
    pub(crate) scope: &'a mut v8::PinScope<'s, 'i, ()>,
    pub(crate) template: v8::Local<'s, v8::FunctionTemplate>,
    prototype: v8::Local<'s, v8::ObjectTemplate>,
    signature: v8::Local<'s, v8::Signature>,
}

impl<'a, 's, 'i> TemplateBuilder<'a, 's, 'i> {
    pub(crate) fn new(
        scope: &'a mut v8::PinScope<'s, 'i, ()>,
        name: &str,
        constructor: impl v8::MapFnTo<v8::FunctionCallback>,
        length: i32,
        parent: Option<v8::Local<'s, v8::FunctionTemplate>>,
    ) -> Self {
        let template = v8::FunctionTemplate::builder(constructor)
            .length(length)
            .build(scope);
        let class_name = v8::String::new(scope, name).unwrap_or_else(|| v8::String::empty(scope));
        template.set_class_name(class_name);
        if let Some(parent) = parent {
            template.inherit(parent);
        }
        template
            .instance_template(scope)
            .set_internal_field_count(INTERNAL_FIELDS);
        let prototype = template.prototype_template(scope);
        // Every method and accessor is only callable on objects made from this
        // template or one that inherits from it: V8 checks, and throws otherwise.
        let signature = v8::Signature::new(scope, template);
        Self {
            scope,
            template,
            prototype,
            signature,
        }
    }

    fn key(&mut self, name: &str) -> v8::Local<'s, v8::Name> {
        v8::String::new(self.scope, name)
            .unwrap_or_else(|| v8::String::empty(self.scope))
            .into()
    }

    fn function(
        &mut self,
        callback: impl v8::MapFnTo<v8::FunctionCallback>,
        length: i32,
        checked: bool,
    ) -> v8::Local<'s, v8::FunctionTemplate> {
        let builder = v8::FunctionTemplate::builder(callback)
            .length(length)
            .constructor_behavior(v8::ConstructorBehavior::Throw);
        if checked {
            builder.signature(self.signature).build(self.scope)
        } else {
            builder.build(self.scope)
        }
    }

    /// An operation on the prototype.
    pub(crate) fn method(&mut self, name: &str, callback: impl v8::MapFnTo<v8::FunctionCallback>, length: i32) {
        let function = self.function(callback, length, true);
        let key = self.key(name);
        self.prototype.set(key, function.into());
    }

    /// A static operation, on the constructor.
    pub(crate) fn static_method(&mut self, name: &str, callback: impl v8::MapFnTo<v8::FunctionCallback>, length: i32) {
        let function = self.function(callback, length, false);
        let key = self.key(name);
        self.template.set(key, function.into());
    }

    /// A read-only attribute.
    pub(crate) fn getter(&mut self, name: &str, getter: impl v8::MapFnTo<v8::FunctionCallback>) {
        let getter = self.function(getter, 0, true);
        let key = self.key(name);
        self.prototype
            .set_accessor_property(key, Some(getter), None, v8::PropertyAttribute::NONE);
    }

    /// A read-write attribute.
    pub(crate) fn accessor(
        &mut self,
        name: &str,
        getter: impl v8::MapFnTo<v8::FunctionCallback>,
        setter: impl v8::MapFnTo<v8::FunctionCallback>,
    ) {
        let getter = self.function(getter, 0, true);
        let setter = self.function(setter, 1, true);
        let key = self.key(name);
        self.prototype
            .set_accessor_property(key, Some(getter), Some(setter), v8::PropertyAttribute::NONE);
    }

    /// A static read-only attribute, on the constructor.
    pub(crate) fn static_getter(&mut self, name: &str, getter: impl v8::MapFnTo<v8::FunctionCallback>) {
        let getter = self.function(getter, 0, false);
        let key = self.key(name);
        self.template
            .set_accessor_property(key, Some(getter), None, v8::PropertyAttribute::NONE);
    }

    /// A static read-write attribute, on the constructor.
    pub(crate) fn static_accessor(
        &mut self,
        name: &str,
        getter: impl v8::MapFnTo<v8::FunctionCallback>,
        setter: impl v8::MapFnTo<v8::FunctionCallback>,
    ) {
        let getter = self.function(getter, 0, false);
        let setter = self.function(setter, 1, false);
        let key = self.key(name);
        self.template
            .set_accessor_property(key, Some(getter), Some(setter), v8::PropertyAttribute::NONE);
    }

    /// A constant, on the constructor and on the prototype.
    pub(crate) fn constant(&mut self, name: &str, value: f64) {
        let key = self.key(name);
        let value = v8::Number::new(self.scope, value);
        let fixed = v8::PropertyAttribute::READ_ONLY | v8::PropertyAttribute::DONT_DELETE;
        self.template.set_with_attr(key, value.into(), fixed);
        self.prototype.set_with_attr(key, value.into(), fixed);
    }

    /// The instance template, for hand-installed indexed and named properties.
    pub(crate) fn instance(&mut self) -> v8::Local<'s, v8::ObjectTemplate> {
        self.template.instance_template(self.scope)
    }

    pub(crate) fn finish(self) -> v8::Local<'s, v8::FunctionTemplate> {
        self.template
    }
}

/// A fresh object to hold a namespace's functions.
pub(crate) fn namespace_object<'s>(scope: &mut v8::PinScope<'s, '_>) -> v8::Local<'s, v8::Object> {
    v8::Object::new(scope)
}

/// Adds a function to a namespace object.
pub(crate) fn namespace_function<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    object: v8::Local<'s, v8::Object>,
    name: &str,
    callback: impl v8::MapFnTo<v8::FunctionCallback>,
    length: i32,
) {
    let function = v8::Function::builder(callback)
        .length(length)
        .constructor_behavior(v8::ConstructorBehavior::Throw)
        .build(scope);
    let key = v8::String::new(scope, name);
    if let (Some(function), Some(key)) = (function, key) {
        function.set_name(key);
        let _ = object.set(scope, key.into(), function.into());
    }
}

/// Puts a namespace object on the global object.
pub(crate) fn namespace_install<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    global: v8::Local<'s, v8::Object>,
    name: &str,
    object: v8::Local<'s, v8::Object>,
) {
    if let Some(key) = v8::String::new(scope, name) {
        let _ = global.set(scope, key.into(), object.into());
    }
}

/// Attributes that mirror a content attribute. The generated accessors of
/// every `[Reflect]` attribute in the HTML Standard end here.
pub(crate) mod reflect {
    use perceo_dom::NodeId;

    use super::{Cx, NullToEmpty, Throw};

    fn get(cx: &Cx<'_, '_, '_>, this: NodeId, attribute: &str) -> Option<String> {
        cx.realm
            .document
            .borrow()
            .attribute(this, attribute)
            .map(str::to_owned)
    }

    fn set(cx: &Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: &str) -> Result<(), Throw> {
        cx.realm.set_attribute(this, attribute, value)
    }

    pub(crate) fn string(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str) -> Result<String, Throw> {
        Ok(get(cx, this, attribute).unwrap_or_default())
    }

    /// A value that can be written as a string attribute.
    pub(crate) trait Text {
        fn text(&self) -> &str;
    }

    impl Text for String {
        fn text(&self) -> &str {
            self
        }
    }

    impl Text for NullToEmpty {
        fn text(&self) -> &str {
            &self.0
        }
    }

    pub(crate) fn set_string(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: impl Text) -> Result<(), Throw> {
        set(cx, this, attribute, value.text())
    }

    pub(crate) fn nullable_string(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str) -> Result<Option<String>, Throw> {
        Ok(get(cx, this, attribute))
    }

    pub(crate) fn set_nullable_string(
        cx: &mut Cx<'_, '_, '_>,
        this: NodeId,
        attribute: &str,
        value: Option<String>,
    ) -> Result<(), Throw> {
        match value {
            Some(value) => set(cx, this, attribute, &value),
            None => cx.realm.remove_attribute(this, attribute),
        }
    }

    /// The attribute's value resolved against the document's address.
    pub(crate) fn url(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str) -> Result<String, Throw> {
        let Some(value) = get(cx, this, attribute) else {
            return Ok(String::new());
        };
        let resolved = cx.realm.url.borrow().join(value.trim()).map(String::from);
        Ok(resolved.unwrap_or(value))
    }

    pub(crate) fn boolean(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str) -> Result<bool, Throw> {
        Ok(get(cx, this, attribute).is_some())
    }

    pub(crate) fn set_boolean(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: bool) -> Result<(), Throw> {
        if value {
            set(cx, this, attribute, "")
        } else {
            cx.realm.remove_attribute(this, attribute)
        }
    }

    pub(crate) fn long(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, default: i32) -> Result<i32, Throw> {
        Ok(get(cx, this, attribute)
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(default))
    }

    pub(crate) fn set_long(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: i32) -> Result<(), Throw> {
        set(cx, this, attribute, &value.to_string())
    }

    pub(crate) fn unsigned_long(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, default: u32) -> Result<u32, Throw> {
        Ok(get(cx, this, attribute)
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(default))
    }

    pub(crate) fn set_unsigned_long(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: u32) -> Result<(), Throw> {
        set(cx, this, attribute, &value.to_string())
    }

    pub(crate) fn double(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, default: f64) -> Result<f64, Throw> {
        Ok(get(cx, this, attribute)
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(default))
    }

    pub(crate) fn set_double(cx: &mut Cx<'_, '_, '_>, this: NodeId, attribute: &str, value: f64) -> Result<(), Throw> {
        set(cx, this, attribute, &value.to_string())
    }
}

/// The node a helper object (a node list, a token list, a style object)
/// belongs to. Such objects keep their owner's id where a node keeps its own.
pub(crate) fn owner_of(cx: &mut Cx<'_, '_, '_>, object: v8::Local<'_, v8::Object>) -> Option<NodeId> {
    if object.internal_field_count() < INTERNAL_FIELDS {
        return None;
    }
    let field = object.get_internal_field(cx.scope, FIELD_NODE)?;
    let number = v8::Local::<v8::Value>::try_from(field).ok()?.uint32_value(cx.scope)?;
    cx.realm.document.borrow().node_id(number)
}

/// Creates a helper object of `interface` that belongs to `owner`, with
/// `state` as its JavaScript state.
pub(crate) fn new_owned<'s>(
    cx: &mut Cx<'_, 's, '_>,
    interface: InterfaceId,
    owner: NodeId,
    state: v8::Local<'s, v8::Value>,
) -> Result<v8::Local<'s, v8::Object>, Throw> {
    let object = new_object(cx, interface)?;
    let number = v8::Integer::new_from_unsigned(cx.scope, owner.get());
    object.set_internal_field(FIELD_NODE, number.into());
    set_state(object, state);
    Ok(object)
}

/// The holder of an indexed or named property access, as the object and its owner.
pub(crate) fn property_owner<'s>(
    cx: &mut Cx<'_, 's, '_>,
    args: &v8::PropertyCallbackArguments<'s>,
) -> Option<(v8::Local<'s, v8::Object>, NodeId)> {
    let holder = args.holder();
    let owner = owner_of(cx, holder)?;
    Some((holder, owner))
}
