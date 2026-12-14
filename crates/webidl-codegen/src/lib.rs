//! WebIDL bindings generator: official WebIDL in, V8 glue in Rust out.
//!
//! The DOM's API surface is thousands of members. Writing the glue between
//! JavaScript and Rust by hand for each of them is where engines lose
//! correctness, so it is generated from the WebIDL the specifications
//! publish (vendored in `idl/`, see `idl/SOURCE.txt`), and a member's
//! behaviour is one safe Rust function that never sees a V8 callback.
//!
//! ```text
//! idl/*.idl ──split──▶ one definition at a time ──weedle2──▶ model (model.rs)
//!                                                               │
//! manifest (which members are implemented) ─────────────────────┤
//!                                                               ▼
//!                                              Rust source (emit.rs), compiled into perceo-js
//! ```
//!
//! * **Input.** Every `.idl` file is cut into its top-level definitions and
//!   each is parsed on its own, so a definition the parser cannot read (the
//!   specifications use constructs newer than the parser) costs that
//!   definition and nothing else. It is an error only if the manifest needs it.
//! * **The manifest** names the interfaces to expose and, for each, the
//!   members that have an implementation. A member that is not listed is not
//!   exposed at all, so a page can feature-detect honestly.
//! * **Reflection is generated outright.** The HTML specification marks the
//!   attributes that merely mirror a content attribute with `[Reflect]`;
//!   for those the generator writes the whole accessor and no implementation
//!   is needed. That covers every `HTML*Element` interface.
//! * **Output.** For each member a V8 callback that checks the argument
//!   count, converts each argument with the conversion its WebIDL type calls
//!   for, calls `impls::<interface>::<member>` and converts the result; and
//!   one function that builds the interface templates with their prototype
//!   chain. The receiver check is V8's own (a template signature).
//!
//! The generated code contains no `unsafe`: the `v8` crate's callback
//! adapters are safe functions. The contract between generated code and the
//! hand-written side is written at the top of the output.

mod emit;
mod manifest;
mod model;

use std::fmt;
use std::path::Path;

pub use manifest::Manifest;
pub use model::Model;

/// Why generation failed.
#[derive(Debug)]
pub enum Error {
    /// A file could not be read.
    Io(String),
    /// The manifest is malformed; the text says where.
    Manifest(String),
    /// The manifest names something the WebIDL does not define, or defines
    /// in a way the generator cannot bind.
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "{message}"),
            Self::Manifest(message) => write!(f, "manifest: {message}"),
            Self::Unsupported(message) => write!(f, "cannot bind: {message}"),
        }
    }
}

impl std::error::Error for Error {}

/// What a run produced.
#[derive(Debug)]
pub struct Generated {
    /// The Rust source to compile into the bindings crate.
    pub source: String,
    /// Names of the definitions the WebIDL parser could not read. None of
    /// them is needed by the manifest (that would have been an error).
    pub unparsed: Vec<String>,
    /// How many interfaces are exposed.
    pub interfaces: usize,
    /// How many callbacks were written.
    pub callbacks: usize,
    /// Of those, how many are reflected attributes that need no implementation.
    pub reflected: usize,
}

/// Reads every `.idl` file of `idl_dir` (in name order) and the manifest, and
/// generates the bindings.
///
/// # Errors
///
/// Fails if a file cannot be read, the manifest is malformed, or it names an
/// interface or member the WebIDL does not have.
pub fn generate(idl_dir: &Path, manifest_path: &Path) -> Result<Generated, Error> {
    let mut files: Vec<_> = std::fs::read_dir(idl_dir)
        .map_err(|err| Error::Io(format!("cannot list {}: {err}", idl_dir.display())))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "idl"))
        .collect();
    files.sort();
    let mut model = Model::default();
    for file in &files {
        let text =
            std::fs::read_to_string(file).map_err(|err| Error::Io(format!("cannot read {}: {err}", file.display())))?;
        model.add_source(&text);
    }
    let manifest_text = std::fs::read_to_string(manifest_path)
        .map_err(|err| Error::Io(format!("cannot read {}: {err}", manifest_path.display())))?;
    let manifest = Manifest::parse(&manifest_text)?;
    generate_from(&model, &manifest)
}

/// Generates the bindings from an already loaded model and manifest.
///
/// # Errors
///
/// See [`generate`].
pub fn generate_from(model: &Model, manifest: &Manifest) -> Result<Generated, Error> {
    emit::emit(model, manifest)
}

/// `appendChild` to `append_child`, `innerHTML` to `inner_html`, `URL` to
/// `url`, `getElementsByTagNameNS` to `get_elements_by_tag_name_ns`. A Rust
/// keyword gets a trailing underscore.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (index, c) in chars.iter().copied().enumerate() {
        if c.is_ascii_uppercase() {
            let previous = index.checked_sub(1).map(|at| chars[at]);
            let next = chars.get(index + 1).copied();
            let after_lower = previous.is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit());
            let starts_word =
                previous.is_some_and(|p| p.is_ascii_uppercase()) && next.is_some_and(|n| n.is_ascii_lowercase());
            if index > 0 && (after_lower || starts_word) && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else if c == '-' {
            out.push('_');
        } else {
            out.push(c);
        }
    }
    const KEYWORDS: [&str; 21] = [
        "as", "async", "await", "break", "continue", "default", "else", "for", "if", "in", "loop", "match", "move",
        "ref", "return", "self", "static", "type", "use", "where", "while",
    ];
    if KEYWORDS.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_rust_names() {
        for (idl, rust) in [
            ("appendChild", "append_child"),
            ("innerHTML", "inner_html"),
            ("URL", "url"),
            ("getElementsByTagNameNS", "get_elements_by_tag_name_ns"),
            ("HTMLElement", "html_element"),
            ("XMLHttpRequest", "xml_http_request"),
            ("nodeType", "node_type"),
            ("type", "type_"),
            ("async", "async_"),
            ("ELEMENT_NODE", "element_node"),
            ("webkitMatchesSelector", "webkit_matches_selector"),
            ("a", "a"),
            ("TextDecoder", "text_decoder"),
            ("baseURI", "base_uri"),
            ("hr-time", "hr_time"),
        ] {
            assert_eq!(snake(idl), rust, "{idl}");
        }
    }

    /// The vendored WebIDL: which definitions the parser cannot read. A
    /// change here means the files or the parser changed.
    #[test]
    fn the_vendored_webidl_parses_except_for_a_known_few() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("idl");
        let mut model = Model::default();
        let mut files: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "idl"))
            .collect();
        files.sort();
        assert_eq!(files.len(), 10);
        for file in files {
            model.add_source(&std::fs::read_to_string(file).unwrap());
        }
        assert_eq!(
            model.unparsed,
            [
                "partial interface mixin DocumentOrShadowRoot",
                "interface HTMLProgressElement"
            ]
        );
        assert_eq!((model.interfaces.len(), model.mixins.len()), (290, 54));
        for needed in [
            "EventTarget",
            "Event",
            "Node",
            "Element",
            "Document",
            "HTMLElement",
            "Window",
            "Location",
            "URL",
            "TextEncoder",
            "TextDecoder",
            "XMLHttpRequest",
            "MutationObserver",
            "DOMTokenList",
            "Storage",
            "Headers",
            "Response",
            "Performance",
            "NodeList",
            "CharacterData",
            "Text",
            "DocumentFragment",
            "HTMLTemplateElement",
            "SVGElement",
            "SVGAElement",
            "SVGSVGElement",
        ] {
            assert!(
                model.interfaces.get(needed).is_some_and(|interface| interface.defined),
                "{needed} did not parse"
            );
        }
        assert!(model.namespaces.contains_key("console"));
        assert!(model.mixins.contains_key("ParentNode") && model.mixins.contains_key("WindowOrWorkerGlobalScope"));
    }
}
