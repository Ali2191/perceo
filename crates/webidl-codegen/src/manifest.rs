//! The manifest: which interfaces are exposed, and which of their members
//! have an implementation.
//!
//! ```text
//! # A comment.
//! interface Node
//!     consts nodeType nodeName
//!     appendChild
//! interface Window global
//!     document setTimeout
//! interface NodeList special
//!     length item
//! mixin ParentNode
//!     querySelector
//! namespace console
//!     log
//! html-elements
//! svg-elements
//! ```
//!
//! A section starts at the left margin; its members are the indented words
//! that follow. Besides member names there are two words with a meaning:
//! `consts` exposes every constant of the interface, and `reflect` every
//! attribute the WebIDL marks as mirroring a content attribute. After an
//! interface's name, `global` makes it the global object and `special`
//! says the interface has indexed or named properties that hand-written
//! code installs. `html-elements` on its own exposes every interface that
//! inherits from `HTMLElement` and is not listed, with its reflected
//! attributes; `svg-elements` does the same for `SVGElement`.

use crate::Error;

/// What a section of the manifest describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// An interface.
    Interface,
    /// An interface mixin: its listed members are implemented once and
    /// appear on every exposed interface that includes it.
    Mixin,
    /// A namespace object such as `console`.
    Namespace,
}

/// One section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What it is.
    pub section: Section,
    /// The WebIDL name.
    pub name: String,
    /// The interface is the global object (`Window`).
    pub global: bool,
    /// Indexed or named properties are installed by `impls::<name>::install_special`.
    pub special: bool,
    /// Every constant is exposed.
    pub consts: bool,
    /// Every reflected attribute is exposed.
    pub reflect: bool,
    /// The members that have an implementation.
    pub members: Vec<String>,
}

/// The parsed manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    /// The sections, in file order.
    pub entries: Vec<Entry>,
    /// Expose every unlisted `HTMLElement` descendant with its reflected attributes.
    pub html_elements: bool,
    /// Expose every unlisted `SVGElement` descendant with its reflected attributes.
    pub svg_elements: bool,
}

impl Manifest {
    /// Parses the manifest text.
    ///
    /// # Errors
    ///
    /// Fails, naming the line, on an unknown directive, a member outside a
    /// section, or a section listed twice.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut manifest = Self::default();
        for (number, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("");
            if line.trim().is_empty() {
                continue;
            }
            let at = |message: String| Error::Manifest(format!("line {}: {message}", number + 1));
            let words: Vec<&str> = line.split_whitespace().collect();
            if line.starts_with([' ', '\t']) {
                let entry = manifest
                    .entries
                    .last_mut()
                    .ok_or_else(|| at(String::from("a member before any section")))?;
                for word in words {
                    match word {
                        "consts" => entry.consts = true,
                        "reflect" => entry.reflect = true,
                        member if entry.members.iter().any(|listed| listed == member) => {
                            return Err(at(format!("{member} is listed twice in {}", entry.name)));
                        }
                        member => entry.members.push(member.to_owned()),
                    }
                }
                continue;
            }
            let section = match words[0] {
                "interface" => Section::Interface,
                "mixin" => Section::Mixin,
                "namespace" => Section::Namespace,
                "html-elements" if words.len() == 1 => {
                    manifest.html_elements = true;
                    continue;
                }
                "svg-elements" if words.len() == 1 => {
                    manifest.svg_elements = true;
                    continue;
                }
                other => return Err(at(format!("unknown directive {other:?}"))),
            };
            let name = *words.get(1).ok_or_else(|| at(format!("{} needs a name", words[0])))?;
            if manifest.entries.iter().any(|entry| entry.name == name) {
                return Err(at(format!("{name} has two sections")));
            }
            let mut entry = Entry {
                section,
                name: name.to_owned(),
                global: false,
                special: false,
                consts: false,
                reflect: false,
                members: Vec::new(),
            };
            for option in &words[2..] {
                match (*option, section) {
                    ("global", Section::Interface) => entry.global = true,
                    ("special", Section::Interface) => entry.special = true,
                    (other, _) => return Err(at(format!("unknown option {other:?} for {name}"))),
                }
            }
            manifest.entries.push(entry);
        }
        Ok(manifest)
    }

    /// The section for `name`, if it has one.
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_list_their_members() {
        let manifest = Manifest::parse(
            "# bindings\ninterface Node\n    consts nodeType   # the type\n\tappendChild\n\ninterface Window global\n  document\ninterface NodeList special\nmixin ParentNode\n  reflect querySelector\nnamespace console\n  log\nhtml-elements\nsvg-elements\n",
        )
        .unwrap();
        assert!(manifest.html_elements && manifest.svg_elements);
        let node = manifest.entry("Node").unwrap();
        assert_eq!(
            (node.section, node.consts, node.reflect),
            (Section::Interface, true, false)
        );
        assert_eq!(node.members, ["nodeType", "appendChild"]);
        assert!(manifest.entry("Window").unwrap().global && manifest.entry("NodeList").unwrap().special);
        let mixin = manifest.entry("ParentNode").unwrap();
        assert_eq!((mixin.section, mixin.reflect), (Section::Mixin, true));
        assert_eq!(manifest.entry("console").unwrap().section, Section::Namespace);
        assert!(manifest.entry("Element").is_none());
    }

    #[test]
    fn mistakes_name_their_line() {
        for (text, expected) in [
            ("  nodeType\n", "line 1: a member before any section"),
            ("interface\n", "line 1: interface needs a name"),
            ("interface A\ninterface A\n", "line 2: A has two sections"),
            ("interface A\n  b b\n", "line 2: b is listed twice in A"),
            ("class A\n", "line 1: unknown directive \"class\""),
            ("mixin A global\n", "line 1: unknown option \"global\" for A"),
            ("html-elements all\n", "unknown directive"),
        ] {
            let message = Manifest::parse(text).unwrap_err().to_string();
            assert!(message.contains(expected), "{text:?}: {message}");
        }
    }
}
