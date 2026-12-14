//! The parsed WebIDL, reduced to what binding generation needs.

use std::collections::{BTreeMap, BTreeSet};

use weedle::argument::Argument;
use weedle::attribute::{ExtendedAttribute, ExtendedAttributeList, IdentifierOrString};
use weedle::interface::{InterfaceMember, StringifierOrInheritOrStatic, StringifierOrStatic};
use weedle::literal::ConstValue;
use weedle::mixin::MixinMember;
use weedle::namespace::NamespaceMember;
use weedle::types::{
    AttributedType, FloatingPointType, IntegerType, NonAnyType, ReturnType, SingleType, Type as IdlType,
};
use weedle::{Definition, Parse};

/// A WebIDL type, as far as conversion code cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `undefined` (only as a return type).
    Undefined,
    /// `boolean`.
    Bool,
    /// `byte`, `short`, `long`.
    I32,
    /// `octet`, `unsigned short`, `unsigned long`.
    U32,
    /// `float`, `double`, and the 64-bit integers (which JavaScript holds in a double).
    F64,
    /// `DOMString`, `USVString`, `ByteString`, and enumerations.
    String,
    /// A named type: an interface, or something to be resolved (typedef,
    /// dictionary, callback).
    Named(String),
    /// Everything passed through as a JavaScript value: `any`, `object`,
    /// unions, sequences, promises, dictionaries, callbacks, buffers.
    Any,
}

/// A type with its modifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    /// What it is.
    pub kind: Kind,
    /// `T?`.
    pub nullable: bool,
    /// `[LegacyNullToEmptyString]`: `null` converts to `""`, not `"null"`.
    pub null_to_empty: bool,
}

impl Type {
    fn of(kind: Kind) -> Self {
        Self {
            kind,
            nullable: false,
            null_to_empty: false,
        }
    }
}

/// One argument of an operation or constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    /// Its name in the WebIDL.
    pub name: String,
    /// Its type.
    pub ty: Type,
    /// `optional T name`.
    pub optional: bool,
    /// `T... name`.
    pub variadic: bool,
}

/// How an attribute mirrors a content attribute (`[Reflect]` and its variants).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reflect {
    /// The content attribute's name.
    pub attribute: String,
    /// `[ReflectURL]`: the getter resolves the value against the document's address.
    pub url: bool,
    /// `[ReflectDefault=n]`, as written.
    pub default: Option<String>,
}

/// A member of an interface, mixin or namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Member {
    /// `const unsigned short ELEMENT_NODE = 1;`
    Const {
        /// Its name.
        name: String,
        /// Its value as a Rust `f64` literal.
        value: String,
    },
    /// `[readonly] attribute T name;`
    Attribute {
        /// Its name.
        name: String,
        /// Its type.
        ty: Type,
        /// No setter.
        readonly: bool,
        /// `static attribute`.
        is_static: bool,
        /// `stringifier attribute`: `toString()` returns it.
        stringifier: bool,
        /// Set when the attribute only mirrors a content attribute.
        reflect: Option<Reflect>,
    },
    /// `T name(args);`
    Operation {
        /// Its name.
        name: String,
        /// Its arguments.
        args: Vec<Arg>,
        /// Its return type.
        ret: Type,
        /// `static T name(...)`.
        is_static: bool,
    },
    /// `constructor(args);`
    Constructor {
        /// Its arguments.
        args: Vec<Arg>,
    },
    /// A bare `stringifier;`.
    Stringifier,
}

impl Member {
    /// The member's name as the manifest refers to it.
    pub fn name(&self) -> &str {
        match self {
            Self::Const { name, .. } | Self::Attribute { name, .. } | Self::Operation { name, .. } => name,
            Self::Constructor { .. } => "constructor",
            Self::Stringifier => "stringifier",
        }
    }
}

/// An interface with its partials merged in (mixins are kept apart).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interface {
    /// The interface it inherits from.
    pub parent: Option<String>,
    /// Its own members, in source order.
    pub members: Vec<Member>,
    /// The mixins it includes.
    pub includes: Vec<String>,
    /// True once the interface itself (not only a partial) was seen.
    pub defined: bool,
}

/// Everything read from the WebIDL files.
#[derive(Debug, Default)]
pub struct Model {
    /// Interfaces by name.
    pub interfaces: BTreeMap<String, Interface>,
    /// Interface mixins by name.
    pub mixins: BTreeMap<String, Vec<Member>>,
    /// Namespaces by name (`console`).
    pub namespaces: BTreeMap<String, Vec<Member>>,
    /// Names of enumerations (they convert as strings).
    pub enums: BTreeSet<String>,
    /// Typedefs, resolved one level.
    pub typedefs: BTreeMap<String, Type>,
    /// Names of the definitions that could not be parsed.
    pub unparsed: Vec<String>,
}

/// Removes `//` and `/* */` comments, leaving string literals alone.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            in_string = byte != b'"';
        } else if byte == b'"' {
            in_string = true;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            out.push(' ');
            continue;
        }
        // Comments and strings are ASCII-delimited, so cutting on bytes keeps UTF-8 whole.
        let end = (index + 1..=bytes.len())
            .find(|end| text.is_char_boundary(*end))
            .unwrap_or(bytes.len());
        out.push_str(&text[index..end]);
        index = end;
    }
    out
}

/// Cuts WebIDL into its top-level definitions: each ends at a `;` outside
/// every bracket.
fn split_definitions(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0_i32;
    let mut start = 0;
    let mut in_string = false;
    for (index, c) in text.char_indices() {
        if in_string {
            in_string = c != '"';
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            ';' if depth == 0 => {
                let definition = text[start..=index].trim();
                if !definition.is_empty() {
                    out.push(definition);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    out
}

/// A guess at what an unparsed definition defines, for the report.
fn definition_name(text: &str) -> String {
    let after_attributes = match text.strip_prefix('[') {
        Some(_) => {
            let mut depth = 0;
            let mut end = 0;
            for (index, c) in text.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = index + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            &text[end..]
        }
        None => text,
    };
    let head: Vec<&str> = after_attributes
        .split(['{', '=', ';', ':', '('])
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    head.join(" ")
}

fn has(attributes: &Option<ExtendedAttributeList<'_>>, wanted: &str) -> bool {
    value_of(attributes, wanted).is_some()
}

/// The value of an extended attribute: `Some("")` for a bare `[Name]`, the
/// identifier or string for `[Name=value]`.
fn value_of(attributes: &Option<ExtendedAttributeList<'_>>, wanted: &str) -> Option<String> {
    attributes
        .as_ref()?
        .body
        .list
        .iter()
        .find_map(|attribute| match attribute {
            ExtendedAttribute::NoArgs(no_args) if no_args.0 .0 == wanted => Some(String::new()),
            ExtendedAttribute::Ident(ident) if ident.lhs_identifier.0 == wanted => Some(match ident.rhs {
                IdentifierOrString::Identifier(identifier) => identifier.0.to_owned(),
                IdentifierOrString::String(string) => string.0.to_owned(),
            }),
            ExtendedAttribute::ArgList(list) if list.identifier.0 == wanted => Some(String::new()),
            ExtendedAttribute::IdentList(list) if list.identifier.0 == wanted => Some(String::new()),
            _ => None,
        })
}

fn non_any(ty: &NonAnyType<'_>) -> Type {
    let (kind, nullable) = match ty {
        NonAnyType::Integer(integer) => (
            match integer.type_ {
                IntegerType::LongLong(_) => Kind::F64,
                IntegerType::Long(long) if long.unsigned.is_some() => Kind::U32,
                IntegerType::Short(short) if short.unsigned.is_some() => Kind::U32,
                IntegerType::Long(_) | IntegerType::Short(_) => Kind::I32,
            },
            integer.q_mark.is_some(),
        ),
        NonAnyType::FloatingPoint(float) => (
            match float.type_ {
                FloatingPointType::Float(_) | FloatingPointType::Double(_) => Kind::F64,
            },
            float.q_mark.is_some(),
        ),
        NonAnyType::Boolean(boolean) => (Kind::Bool, boolean.q_mark.is_some()),
        NonAnyType::Byte(byte) => (Kind::I32, byte.q_mark.is_some()),
        NonAnyType::Octet(octet) => (Kind::U32, octet.q_mark.is_some()),
        NonAnyType::ByteString(string) => (Kind::String, string.q_mark.is_some()),
        NonAnyType::DOMString(string) => (Kind::String, string.q_mark.is_some()),
        NonAnyType::USVString(string) => (Kind::String, string.q_mark.is_some()),
        NonAnyType::Identifier(identifier) => (Kind::Named(identifier.type_.0.to_owned()), identifier.q_mark.is_some()),
        _ => (Kind::Any, false),
    };
    Type {
        kind,
        nullable,
        null_to_empty: false,
    }
}

fn plain_type(ty: &IdlType<'_>) -> Type {
    match ty {
        IdlType::Single(SingleType::NonAny(ty)) => non_any(ty),
        IdlType::Single(SingleType::Any(_)) | IdlType::Union(_) => Type::of(Kind::Any),
    }
}

fn attributed_type(ty: &AttributedType<'_>) -> Type {
    Type {
        null_to_empty: has(&ty.attributes, "LegacyNullToEmptyString"),
        ..plain_type(&ty.type_)
    }
}

fn return_type(ty: &ReturnType<'_>) -> Type {
    match ty {
        ReturnType::Undefined(_) => Type::of(Kind::Undefined),
        ReturnType::Type(ty) => plain_type(ty),
    }
}

fn arguments(list: &[Argument<'_>]) -> Vec<Arg> {
    list.iter()
        .map(|argument| match argument {
            Argument::Single(single) => Arg {
                name: single.identifier.0.to_owned(),
                // An extended attribute written before a required argument's
                // type is parsed as the argument's, not the type's.
                ty: {
                    let mut ty = attributed_type(&single.type_);
                    ty.null_to_empty |= has(&single.attributes, "LegacyNullToEmptyString");
                    ty
                },
                optional: single.optional.is_some(),
                variadic: false,
            },
            Argument::Variadic(variadic) => Arg {
                name: variadic.identifier.0.to_owned(),
                ty: plain_type(&variadic.type_),
                optional: false,
                variadic: true,
            },
        })
        .collect()
}

fn const_value(value: &ConstValue<'_>) -> String {
    match value {
        ConstValue::Boolean(boolean) => String::from(if boolean.0 { "1.0" } else { "0.0" }),
        ConstValue::Integer(integer) => {
            let text = match integer {
                weedle::literal::IntegerLit::Dec(dec) => dec.0.to_owned(),
                weedle::literal::IntegerLit::Hex(hex) => {
                    let digits = hex.0.trim_start_matches("0x").trim_start_matches("0X");
                    i64::from_str_radix(digits, 16).unwrap_or(0).to_string()
                }
                weedle::literal::IntegerLit::Oct(oct) => i64::from_str_radix(oct.0, 8).unwrap_or(0).to_string(),
            };
            format!("{text}.0")
        }
        ConstValue::Float(_) | ConstValue::Null(_) => String::from("0.0"),
    }
}

fn reflection(attributes: &Option<ExtendedAttributeList<'_>>, name: &str) -> Option<Reflect> {
    // `[ReflectSetter]` has a getter with behaviour of its own, so it is not
    // a plain mirror and needs an implementation like any other attribute.
    let named = [
        "Reflect",
        "ReflectURL",
        "ReflectNonNegative",
        "ReflectPositive",
        "ReflectPositiveWithFallback",
    ]
    .iter()
    .find_map(|variant| value_of(attributes, variant).map(|value| (*variant, value)))?;
    let attribute = if named.1.is_empty() {
        name.to_ascii_lowercase()
    } else {
        named.1
    };
    Some(Reflect {
        attribute,
        url: named.0 == "ReflectURL",
        default: value_of(attributes, "ReflectDefault").filter(|value| !value.is_empty()),
    })
}

/// The type and read-only flag of an attribute as bound. A read-only
/// attribute marked `[PutForwards=name]` (`location`, `classList`, `style`)
/// gets a setter that assigns to the named attribute of the object it
/// returns; that attribute is a string in every specification we bind
/// (`href`, `value`, `cssText`, `mediaText`), so the setter takes a string.
/// Reflected ones keep the reflection helpers' handling.
fn forwarding(
    attributes: &Option<ExtendedAttributeList<'_>>,
    reflected: bool,
    ty: Type,
    readonly: bool,
) -> (Type, bool) {
    if readonly && !reflected && has(attributes, "PutForwards") {
        (Type::of(Kind::String), false)
    } else {
        (ty, readonly)
    }
}

fn interface_members(members: &[InterfaceMember<'_>]) -> Vec<Member> {
    members
        .iter()
        .filter_map(|member| match member {
            InterfaceMember::Const(constant) => Some(Member::Const {
                name: constant.identifier.0.to_owned(),
                value: const_value(&constant.const_value),
            }),
            InterfaceMember::Attribute(attribute) => {
                let reflect = reflection(&attribute.attributes, attribute.identifier.0);
                let (ty, readonly) = forwarding(
                    &attribute.attributes,
                    reflect.is_some(),
                    attributed_type(&attribute.type_),
                    attribute.readonly.is_some(),
                );
                Some(Member::Attribute {
                    name: attribute.identifier.0.to_owned(),
                    ty,
                    readonly,
                    is_static: matches!(attribute.modifier, Some(StringifierOrInheritOrStatic::Static(_))),
                    stringifier: matches!(attribute.modifier, Some(StringifierOrInheritOrStatic::Stringifier(_))),
                    reflect,
                })
            }
            InterfaceMember::Constructor(constructor) => Some(Member::Constructor {
                args: arguments(&constructor.args.body.list),
            }),
            // Getters, setters and deleters without a name are installed by hand.
            InterfaceMember::Operation(operation) => operation.identifier.map(|identifier| Member::Operation {
                name: identifier.0.to_owned(),
                args: arguments(&operation.args.body.list),
                ret: return_type(&operation.return_type),
                is_static: matches!(operation.modifier, Some(StringifierOrStatic::Static(_))),
            }),
            InterfaceMember::Stringifier(_) => Some(Member::Stringifier),
            InterfaceMember::Iterable(_)
            | InterfaceMember::AsyncIterable(_)
            | InterfaceMember::Maplike(_)
            | InterfaceMember::Setlike(_) => None,
        })
        .collect()
}

fn mixin_members(members: &[MixinMember<'_>]) -> Vec<Member> {
    members
        .iter()
        .filter_map(|member| match member {
            MixinMember::Const(constant) => Some(Member::Const {
                name: constant.identifier.0.to_owned(),
                value: const_value(&constant.const_value),
            }),
            MixinMember::Attribute(attribute) => {
                let reflect = reflection(&attribute.attributes, attribute.identifier.0);
                let (ty, readonly) = forwarding(
                    &attribute.attributes,
                    reflect.is_some(),
                    attributed_type(&attribute.type_),
                    attribute.readonly.is_some(),
                );
                Some(Member::Attribute {
                    name: attribute.identifier.0.to_owned(),
                    ty,
                    readonly,
                    is_static: false,
                    stringifier: attribute.stringifier.is_some(),
                    reflect,
                })
            }
            MixinMember::Operation(operation) => operation.identifier.map(|identifier| Member::Operation {
                name: identifier.0.to_owned(),
                args: arguments(&operation.args.body.list),
                ret: return_type(&operation.return_type),
                is_static: false,
            }),
            MixinMember::Stringifier(_) => Some(Member::Stringifier),
        })
        .collect()
}

fn namespace_members(members: &[NamespaceMember<'_>]) -> Vec<Member> {
    members
        .iter()
        .filter_map(|member| match member {
            NamespaceMember::Operation(operation) => operation.identifier.map(|identifier| Member::Operation {
                name: identifier.0.to_owned(),
                args: arguments(&operation.args.body.list),
                ret: return_type(&operation.return_type),
                is_static: false,
            }),
            NamespaceMember::Attribute(attribute) => Some(Member::Attribute {
                name: attribute.identifier.0.to_owned(),
                ty: attributed_type(&attribute.type_),
                readonly: true,
                is_static: false,
                stringifier: false,
                reflect: None,
            }),
        })
        .collect()
}

impl Model {
    /// Adds the definitions of one WebIDL file.
    pub fn add_source(&mut self, text: &str) {
        // `[Exposed=*]` is newer than the parser. Where an interface is exposed
        // is not used here (the manifest decides), so the wildcard is rewritten
        // to a name the parser accepts.
        let text = strip_comments(text).replace("Exposed=*", "Exposed=Window");
        for definition in split_definitions(&text) {
            match Definition::parse(definition) {
                Ok((rest, parsed)) if rest.trim().is_empty() => self.add(parsed),
                _ => self.unparsed.push(definition_name(definition)),
            }
        }
    }

    fn add(&mut self, definition: Definition<'_>) {
        match definition {
            Definition::Interface(interface) => {
                let entry = self.interfaces.entry(interface.identifier.0.to_owned()).or_default();
                entry.defined = true;
                entry.parent = interface
                    .inheritance
                    .map(|inheritance| inheritance.identifier.0.to_owned());
                // The interface's own members come before those of partials seen earlier.
                let mut members = interface_members(&interface.members.body);
                members.append(&mut entry.members);
                entry.members = members;
            }
            Definition::PartialInterface(partial) => {
                let entry = self.interfaces.entry(partial.identifier.0.to_owned()).or_default();
                entry.members.extend(interface_members(&partial.members.body));
            }
            Definition::InterfaceMixin(mixin) => {
                self.mixins
                    .entry(mixin.identifier.0.to_owned())
                    .or_default()
                    .extend(mixin_members(&mixin.members.body));
            }
            Definition::PartialInterfaceMixin(partial) => {
                self.mixins
                    .entry(partial.identifier.0.to_owned())
                    .or_default()
                    .extend(mixin_members(&partial.members.body));
            }
            Definition::IncludesStatement(includes) => {
                self.interfaces
                    .entry(includes.lhs_identifier.0.to_owned())
                    .or_default()
                    .includes
                    .push(includes.rhs_identifier.0.to_owned());
            }
            Definition::Namespace(namespace) => {
                self.namespaces
                    .entry(namespace.identifier.0.to_owned())
                    .or_default()
                    .extend(namespace_members(&namespace.members.body));
            }
            Definition::PartialNamespace(partial) => {
                self.namespaces
                    .entry(partial.identifier.0.to_owned())
                    .or_default()
                    .extend(namespace_members(&partial.members.body));
            }
            Definition::Enum(enumeration) => {
                self.enums.insert(enumeration.identifier.0.to_owned());
            }
            Definition::Typedef(typedef) => {
                self.typedefs
                    .insert(typedef.identifier.0.to_owned(), attributed_type(&typedef.type_));
            }
            Definition::Callback(_)
            | Definition::CallbackInterface(_)
            | Definition::Dictionary(_)
            | Definition::PartialDictionary(_)
            | Definition::Implements(_) => {}
        }
    }

    /// `ty` with enumerations turned into strings, typedefs followed, and
    /// every name that is not an interface turned into a pass-through value.
    pub fn resolve(&self, ty: &Type) -> Type {
        let mut resolved = ty.clone();
        for _ in 0..4 {
            let Kind::Named(name) = &resolved.kind else { break };
            // CSSOM leaves the choice between DOMString and USVString to the
            // implementation and declares no typedef for it.
            if self.enums.contains(name) || name == "CSSOMString" {
                resolved.kind = Kind::String;
            } else if let Some(target) = self.typedefs.get(name) {
                resolved.kind = target.kind.clone();
                resolved.nullable |= target.nullable;
            } else if self.interfaces.get(name).is_some_and(|interface| interface.defined) {
                break;
            } else {
                // A dictionary, a callback, or something not loaded.
                resolved.kind = Kind::Any;
            }
        }
        resolved
    }

    /// True if `name` is `ancestor` or inherits from it.
    pub fn inherits(&self, name: &str, ancestor: &str) -> bool {
        let mut current = Some(name);
        for _ in 0..32 {
            match current {
                Some(found) if found == ancestor => return true,
                Some(found) => {
                    current = self
                        .interfaces
                        .get(found)
                        .and_then(|interface| interface.parent.as_deref())
                }
                None => return false,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDL: &str = r#"
// A comment with a ; in it and a "quote
[Exposed=Window]
interface Node : EventTarget {
  const unsigned short ELEMENT_NODE = 1;
  const unsigned short MASK = 0x20;
  readonly attribute unsigned short nodeType;
  [CEReactions] attribute DOMString? textContent;
  [CEReactions] Node appendChild(Node node);
  [NewObject] Node cloneNode(optional boolean subtree = false);
  boolean contains(Node? other);
  getter Node? item(unsigned long index);
  getter DOMString (DOMString name);
};
[Exposed=*] interface EventTarget { constructor(); undefined addEventListener(DOMString type, EventListener? callback, optional (AddEventListenerOptions or boolean) options = {}); };
interface mixin ParentNode {
  [CEReactions, Unscopable] undefined append((Node or DOMString)... nodes);
  Element? querySelector(DOMString selectors);
};
Node includes ParentNode;
partial interface Node { [CEReactions, Reflect="accesskey"] attribute DOMString accessKey; [CEReactions, ReflectURL] attribute USVString src; [CEReactions, Reflect] attribute [LegacyNullToEmptyString] DOMString bgColor; };
enum Mode { "open", "closed" };
typedef double DOMHighResTimeStamp;
typedef (sequence<sequence<ByteString>> or record<ByteString, ByteString>) HeadersInit;
callback EventListener = undefined (Event event);
dictionary Options { boolean capture = false; };
interface Weird { something the parser { cannot read } ; };
namespace console { undefined log(any... data); };
interface Element : Node { stringifier attribute USVString href; static boolean supports(Mode mode, DOMHighResTimeStamp at, Options options, Element? other); };
"#;

    fn model() -> Model {
        let mut model = Model::default();
        model.add_source(IDL);
        model
    }

    #[test]
    fn definitions_are_read_one_at_a_time() {
        let model = model();
        assert_eq!(model.unparsed, ["interface Weird"]);
        let node = &model.interfaces["Node"];
        assert_eq!(node.parent.as_deref(), Some("EventTarget"));
        assert_eq!(node.includes, ["ParentNode"]);
        let names: Vec<&str> = node.members.iter().map(Member::name).collect();
        assert_eq!(
            names,
            [
                "ELEMENT_NODE",
                "MASK",
                "nodeType",
                "textContent",
                "appendChild",
                "cloneNode",
                "contains",
                "item",
                "accessKey",
                "src",
                "bgColor"
            ],
            "the unnamed getter is left out; partial members follow"
        );
        assert!(model.namespaces.contains_key("console") && model.mixins.contains_key("ParentNode"));
    }

    #[test]
    fn members_carry_what_conversion_needs() {
        let model = model();
        let node = &model.interfaces["Node"];
        let member = |name: &str| node.members.iter().find(|member| member.name() == name).unwrap();
        assert_eq!(
            member("MASK"),
            &Member::Const {
                name: String::from("MASK"),
                value: String::from("32.0")
            }
        );
        let Member::Attribute { ty, readonly, .. } = member("textContent") else {
            panic!()
        };
        assert_eq!((&ty.kind, ty.nullable, *readonly), (&Kind::String, true, false));
        let Member::Operation { args, ret, .. } = member("cloneNode") else {
            panic!()
        };
        assert_eq!(ret.kind, Kind::Named(String::from("Node")));
        assert!(args[0].optional && args[0].ty.kind == Kind::Bool);
        let Member::Operation { args, .. } = member("contains") else {
            panic!()
        };
        assert!(args[0].ty.nullable && !args[0].optional);

        let reflect = |name: &str| match member(name) {
            Member::Attribute { reflect, ty, .. } => (reflect.clone().unwrap(), ty.null_to_empty),
            _ => panic!(),
        };
        assert_eq!(reflect("accessKey").0.attribute, "accesskey");
        assert!(reflect("src").0.url && reflect("src").0.attribute == "src");
        assert!(reflect("bgColor").1, "null becomes the empty string");

        let append = &model.mixins["ParentNode"][0];
        let Member::Operation { args, ret, .. } = append else {
            panic!()
        };
        assert!(args[0].variadic && args[0].ty.kind == Kind::Any && ret.kind == Kind::Undefined);
    }

    #[test]
    fn names_resolve_to_what_they_convert_as() {
        let model = model();
        let element = &model.interfaces["Element"];
        let Member::Operation { args, is_static, .. } = &element.members[1] else {
            panic!()
        };
        assert!(*is_static);
        let kinds: Vec<Kind> = args.iter().map(|arg| model.resolve(&arg.ty).kind).collect();
        assert_eq!(
            kinds,
            [Kind::String, Kind::F64, Kind::Any, Kind::Named(String::from("Element"))]
        );
        assert!(matches!(
            &element.members[0],
            Member::Attribute { stringifier: true, .. }
        ));
        assert!(model.inherits("Element", "EventTarget") && !model.inherits("EventTarget", "Node"));
    }

    #[test]
    fn null_to_empty_is_read_before_the_argument_and_on_its_type() {
        let mut model = Model::default();
        model.add_source(
            r#"interface S { undefined setProperty(DOMString property, [LegacyNullToEmptyString] DOMString value, optional [LegacyNullToEmptyString] DOMString priority = ""); };"#,
        );
        let Member::Operation { args, .. } = &model.interfaces["S"].members[0] else {
            panic!()
        };
        let flags: Vec<bool> = args.iter().map(|arg| arg.ty.null_to_empty).collect();
        assert_eq!(flags, [false, true, true]);
    }

    #[test]
    fn put_forwards_gives_a_string_setter() {
        let mut model = Model::default();
        model.add_source(
            "interface W { [PutForwards=href, LegacyUnforgeable] readonly attribute Location location; [SameObject, PutForwards=value, Reflect=\"rel\"] readonly attribute DOMTokenList relList; };",
        );
        let members = &model.interfaces["W"].members;
        let Member::Attribute { ty, readonly, .. } = &members[0] else {
            panic!()
        };
        assert_eq!((&ty.kind, *readonly), (&Kind::String, false));
        let Member::Attribute { readonly, .. } = &members[1] else {
            panic!()
        };
        assert!(*readonly, "a reflected attribute keeps the reflection's handling");
    }

    #[test]
    fn comments_go_and_strings_stay() {
        assert_eq!(strip_comments("a // b\nc /* d */ e \"//f\""), "a \nc   e \"//f\"");
        assert_eq!(split_definitions("a { b; c(d;) }; e;"), ["a { b; c(d;) };", "e;"]);
        assert_eq!(
            definition_name("[Exposed=(Window,Worker)] partial interface X { };"),
            "partial interface X"
        );
    }
}
