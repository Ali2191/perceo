//! CSS selectors over the arena DOM, using Servo's `selectors` crate.
//!
//! The crate does the parsing, specificity and matching; this module tells it
//! what our strings, pseudo-classes and elements are.

use std::fmt;
use std::ptr::NonNull;

use cssparser::{serialize_identifier, ParseError, Parser, ToCss};
use perceo_dom::{Document, Namespace, NodeId, NodeKind, QuirksMode};
use precomputed_hash::PrecomputedHash;
use selectors::attr::{AttrSelectorOperation, CaseSensitivity, NamespaceConstraint};
use selectors::bloom::BloomFilter;
use selectors::context::{MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, SelectorCaches};
use selectors::matching::{matches_selector, ElementSelectorFlags};
use selectors::parser::{ParseRelative, SelectorImpl, SelectorList, SelectorParseErrorKind};
use selectors::OpaqueElement;

/// A string inside a selector (a tag, class, id, attribute name or value),
/// with its hash computed once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Name {
    text: Box<str>,
    hash: u32,
}

impl Name {
    /// The string.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Self {
        // FNV-1a, 32-bit. Only used for the selectors crate's optional filters.
        let hash = text.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        Self {
            text: text.into(),
            hash,
        }
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl std::borrow::Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.text
    }
}

impl PrecomputedHash for Name {
    fn precomputed_hash(&self) -> u32 {
        self.hash
    }
}

impl ToCss for Name {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        serialize_identifier(&self.text, dest)
    }
}

/// What a pseudo-class that is not about tree structure means for a page that
/// nobody is pointing at or typing into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PseudoClassKind {
    /// `:link`, `:any-link`: an anchor with an `href` (no link counts as visited).
    Link,
    /// `:checked`
    Checked,
    /// `:disabled`
    Disabled,
    /// `:enabled`
    Enabled,
    /// `:defined` and the like: true of every element here.
    Always,
    /// States that need a user, a history or a clock (`:hover`, `:focus`,
    /// `:visited`, `:target`, ...) and everything not modelled: never true.
    Never,
}

/// A non-tree-structural pseudo-class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PseudoClass {
    kind: PseudoClassKind,
    name: Box<str>,
}

impl ToCss for PseudoClass {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_char(':')?;
        serialize_identifier(&self.name, dest)
    }
}

impl selectors::parser::NonTSPseudoClass for PseudoClass {
    fn is_active_or_hover(&self) -> bool {
        matches!(&*self.name, "active" | "hover")
    }

    fn is_user_action_state(&self) -> bool {
        matches!(
            &*self.name,
            "active" | "hover" | "focus" | "focus-within" | "focus-visible"
        )
    }
}

/// A pseudo-element. Rules for pseudo-elements never apply to an element
/// itself; they are parsed so that the rest of a selector list stays valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PseudoElement {
    name: Box<str>,
}

impl ToCss for PseudoElement {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str("::")?;
        serialize_identifier(&self.name, dest)
    }
}

impl selectors::parser::PseudoElement for PseudoElement {}

/// The type-level description of our selectors for the `selectors` crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Simple;

impl SelectorImpl for Simple {
    type ExtraMatchingData<'a> = ();
    type AttrValue = Name;
    type Identifier = Name;
    type LocalName = Name;
    type NamespaceUrl = Name;
    type NamespacePrefix = Name;
    type BorrowedNamespaceUrl = str;
    type BorrowedLocalName = str;
    type NonTSPseudoClass = PseudoClass;
    type PseudoElement = PseudoElement;
}

/// A parsed selector list (`a, b > c`).
pub type Selectors = SelectorList<Simple>;
/// One parsed selector.
pub type Selector = selectors::parser::Selector<Simple>;

/// True for vendor prefixes a Chromium-family browser does not know. A rule
/// that uses one is invalid there as a whole, and we follow: accepting
/// `a:-moz-x, b { display: none }` for `b` would hide what users see.
fn is_foreign_vendor_prefix(name: &str) -> bool {
    ["-moz-", "-ms-", "-o-", "-khtml-"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

pub(crate) struct SelectorParser;

impl<'i> selectors::parser::Parser<'i> for SelectorParser {
    type Impl = Simple;
    type Error = SelectorParseErrorKind;

    fn parse_is_and_where(&self) -> bool {
        true
    }

    fn parse_has(&self) -> bool {
        true
    }

    fn parse_nth_child_of(&self) -> bool {
        true
    }

    fn is_is_alias(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("-webkit-any") || name.eq_ignore_ascii_case("matches")
    }

    fn parse_non_ts_pseudo_class(&self, name: &str) -> Result<PseudoClass, ParseError<Self::Error>> {
        let name = name.to_ascii_lowercase();
        if is_foreign_vendor_prefix(&name) {
            return Err(ParseError::custom(
                SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
            ));
        }
        let kind = match name.as_str() {
            "link" | "any-link" => PseudoClassKind::Link,
            "checked" => PseudoClassKind::Checked,
            "disabled" => PseudoClassKind::Disabled,
            "enabled" => PseudoClassKind::Enabled,
            "defined" => PseudoClassKind::Always,
            _ => PseudoClassKind::Never,
        };
        Ok(PseudoClass {
            kind,
            name: name.into(),
        })
    }

    fn parse_non_ts_functional_pseudo_class(
        &self,
        name: &str,
        arguments: &mut Parser<'i>,
        _after_part: bool,
    ) -> Result<PseudoClass, ParseError<Self::Error>> {
        let name = name.to_ascii_lowercase();
        if is_foreign_vendor_prefix(&name) {
            return Err(ParseError::custom(
                SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
            ));
        }
        // `:lang()`, `:dir()`, `:state()`: syntactically fine, not modelled.
        while arguments.next().is_ok() {}
        Ok(PseudoClass {
            kind: PseudoClassKind::Never,
            name: name.into(),
        })
    }

    fn parse_pseudo_element(&self, name: &str) -> Result<PseudoElement, ParseError<Self::Error>> {
        let name = name.to_ascii_lowercase();
        if is_foreign_vendor_prefix(&name) {
            return Err(ParseError::custom(
                SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
            ));
        }
        Ok(PseudoElement { name: name.into() })
    }

    fn parse_functional_pseudo_element(
        &self,
        name: &str,
        arguments: &mut Parser<'i>,
    ) -> Result<PseudoElement, ParseError<Self::Error>> {
        while arguments.next().is_ok() {}
        self.parse_pseudo_element(name)
    }
}

/// Parses a selector list from a parser positioned at its start.
pub(crate) fn parse_selectors<'i>(input: &mut Parser<'i>) -> Result<Selectors, ParseError<SelectorParseErrorKind>> {
    SelectorList::parse(&SelectorParser, input, ParseRelative::No)
}

/// Why a selector string was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectorError(String);

impl fmt::Display for SelectorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid selector: {}", self.0)
    }
}

impl std::error::Error for SelectorError {}

/// Parses a selector list such as `nav a[href], main > p:first-child`.
///
/// # Errors
///
/// Fails if the text is not a valid selector list.
pub fn parse(text: &str) -> Result<Selectors, SelectorError> {
    let mut parser = Parser::new(text);
    let selectors = parse_selectors(&mut parser).map_err(|err| SelectorError(format!("{:?}", err.kind)))?;
    parser
        .expect_exhausted()
        .map_err(|_| SelectorError(String::from("unexpected trailing input")))?;
    Ok(selectors)
}

/// An element of a document, as the `selectors` crate sees it.
#[derive(Clone, Copy)]
pub struct ElementRef<'a> {
    document: &'a Document,
    id: NodeId,
}

impl fmt::Debug for ElementRef<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "<{}>#{}",
            self.document.tag(self.id).unwrap_or("?"),
            self.id.get()
        )
    }
}

impl<'a> ElementRef<'a> {
    /// Wraps a node; `None` unless it is an element of `document`.
    pub fn new(document: &'a Document, id: NodeId) -> Option<Self> {
        document.is_element(id).then_some(Self { document, id })
    }

    /// The node id.
    pub fn id(self) -> NodeId {
        self.id
    }

    fn sibling_element(self, step: impl Fn(&Document, NodeId) -> Option<NodeId>) -> Option<Self> {
        let mut cursor = step(self.document, self.id);
        while let Some(id) = cursor {
            if self.document.is_element(id) {
                return Some(Self {
                    document: self.document,
                    id,
                });
            }
            cursor = step(self.document, id);
        }
        None
    }

    fn is_html(self) -> bool {
        self.document.namespace(self.id) == Some(Namespace::Html)
    }

    fn attribute(self, name: &str) -> Option<&'a str> {
        self.document.attribute(self.id, name)
    }

    /// Form controls that can be disabled, with the `disabled` attribute.
    fn is_disabled(self) -> bool {
        self.is_html()
            && matches!(
                self.document.tag(self.id),
                Some("button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset")
            )
            && self.attribute("disabled").is_some()
    }
}

fn namespace_url(ns: Namespace) -> &'static str {
    match ns {
        Namespace::Html => "http://www.w3.org/1999/xhtml",
        Namespace::Svg => "http://www.w3.org/2000/svg",
        Namespace::MathMl => "http://www.w3.org/1998/Math/MathML",
        Namespace::Other => "",
    }
}

impl selectors::Element for ElementRef<'_> {
    type Impl = Simple;

    fn opaque(&self) -> OpaqueElement {
        // Only compared for identity, never dereferenced: the node id is the address.
        let address = std::ptr::without_provenance_mut::<()>(self.id.get() as usize);
        OpaqueElement::from_ptr(NonNull::new(address).unwrap_or(NonNull::dangling()))
    }

    fn parent_element(&self) -> Option<Self> {
        let parent = self.document.parent(self.id)?;
        Self::new(self.document, parent)
    }

    fn parent_node_is_shadow_root(&self) -> bool {
        false
    }

    fn containing_shadow_host(&self) -> Option<Self> {
        None
    }

    fn is_pseudo_element(&self) -> bool {
        false
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.sibling_element(Document::prev_sibling)
    }

    fn next_sibling_element(&self) -> Option<Self> {
        self.sibling_element(Document::next_sibling)
    }

    fn first_element_child(&self) -> Option<Self> {
        let document = self.document;
        document.children(self.id).find_map(|child| Self::new(document, child))
    }

    fn is_html_element_in_html_document(&self) -> bool {
        self.is_html()
    }

    fn has_local_name(&self, local_name: &str) -> bool {
        self.document.tag(self.id) == Some(local_name)
    }

    fn has_namespace(&self, ns: &str) -> bool {
        self.document
            .namespace(self.id)
            .is_some_and(|own| namespace_url(own) == ns)
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.document.tag_atom(self.id) == other.document.tag_atom(other.id)
            && self.document.namespace(self.id) == other.document.namespace(other.id)
    }

    fn attr_matches(
        &self,
        ns: &NamespaceConstraint<&Name>,
        local_name: &Name,
        operation: &AttrSelectorOperation<&Name>,
    ) -> bool {
        // The arena stores attributes without namespaces; `[ns|attr]` for a
        // non-empty namespace can therefore not match anything.
        if matches!(ns, NamespaceConstraint::Specific(url) if !url.as_str().is_empty()) {
            return false;
        }
        self.document
            .attributes(self.id)
            .any(|(name, value)| name == local_name.as_str() && operation.eval_str(value))
    }

    fn match_non_ts_pseudo_class(&self, pseudo: &PseudoClass, _context: &mut MatchingContext<'_, Simple>) -> bool {
        match pseudo.kind {
            PseudoClassKind::Link => selectors::Element::is_link(self),
            PseudoClassKind::Checked => {
                self.is_html()
                    && match self.document.tag(self.id) {
                        Some("input") => self.attribute("checked").is_some(),
                        Some("option") => self.attribute("selected").is_some(),
                        _ => false,
                    }
            }
            PseudoClassKind::Disabled => self.is_disabled(),
            PseudoClassKind::Enabled => {
                self.is_html()
                    && matches!(
                        self.document.tag(self.id),
                        Some("button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset")
                    )
                    && !self.is_disabled()
            }
            PseudoClassKind::Always => true,
            PseudoClassKind::Never => false,
        }
    }

    fn match_pseudo_element(&self, _pseudo: &PseudoElement, _context: &mut MatchingContext<'_, Simple>) -> bool {
        false
    }

    fn apply_selector_flags(&self, _flags: ElementSelectorFlags) {}

    fn is_link(&self) -> bool {
        self.is_html() && matches!(self.document.tag(self.id), Some("a" | "area")) && self.attribute("href").is_some()
    }

    fn is_html_slot_element(&self) -> bool {
        false
    }

    fn has_id(&self, id: &Name, case_sensitivity: CaseSensitivity) -> bool {
        self.attribute("id")
            .is_some_and(|own| case_sensitivity.eq(own.as_bytes(), id.as_str().as_bytes()))
    }

    fn has_class(&self, name: &Name, case_sensitivity: CaseSensitivity) -> bool {
        self.attribute("class").is_some_and(|classes| {
            classes
                .split_ascii_whitespace()
                .any(|class| case_sensitivity.eq(class.as_bytes(), name.as_str().as_bytes()))
        })
    }

    fn has_custom_state(&self, _name: &Name) -> bool {
        false
    }

    fn imported_part(&self, _name: &Name) -> Option<Name> {
        None
    }

    fn is_part(&self, _name: &Name) -> bool {
        false
    }

    fn is_empty(&self) -> bool {
        self.document
            .children(self.id)
            .all(|child| match self.document.kind(child) {
                Ok(NodeKind::Element(_)) => false,
                Ok(NodeKind::Text(text)) => text.is_empty(),
                _ => true,
            })
    }

    fn is_root(&self) -> bool {
        self.document.parent(self.id) == Some(self.document.root())
    }

    fn add_element_unique_hashes(&self, _filter: &mut BloomFilter) -> bool {
        false
    }
}

/// Matches selectors against the elements of one document. Holds the caches
/// the `selectors` crate keeps between matches (for `:nth-child` and `:has`),
/// so it must not outlive a change to the tree.
pub struct Matcher<'a> {
    document: &'a Document,
    caches: SelectorCaches,
}

impl<'a> Matcher<'a> {
    /// A matcher for `document`.
    pub fn new(document: &'a Document) -> Self {
        Self {
            document,
            caches: SelectorCaches::default(),
        }
    }

    /// True if `element` matches `selector`. False for nodes that are not elements.
    pub fn matches(&mut self, selector: &Selector, element: NodeId) -> bool {
        let Some(element) = ElementRef::new(self.document, element) else {
            return false;
        };
        let quirks_mode = match self.document.quirks_mode() {
            QuirksMode::Quirks => selectors::context::QuirksMode::Quirks,
            QuirksMode::LimitedQuirks => selectors::context::QuirksMode::LimitedQuirks,
            QuirksMode::NoQuirks => selectors::context::QuirksMode::NoQuirks,
        };
        let mut context = MatchingContext::new(
            MatchingMode::Normal,
            None,
            &mut self.caches,
            quirks_mode,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );
        matches_selector(selector, 0, None, element, &mut context)
    }

    /// Every element at or below `root` that matches any selector of the
    /// list, in document order (`querySelectorAll`, with `root` included).
    pub fn select(&mut self, selectors: &Selectors, root: NodeId) -> Vec<NodeId> {
        let document = self.document;
        document
            .descendants(root)
            .filter(|id| document.is_element(*id))
            .filter(|id| selectors.slice().iter().any(|selector| self.matches(selector, *id)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Document {
        perceo_html::parse_str(
            r#"<!doctype html><html><body>
            <nav id="top" class="bar main"><a href="/a">A</a><a>no href</a><span>s</span></nav>
            <main><p class="lead">one</p><p>two</p><p lang="en-GB" data-x="AbC">three</p>
              <ul><li>1</li><li class="on">2</li><li>3</li><li>4</li></ul>
              <form><input type="checkbox" checked><input type="text" disabled><button>go</button></form>
              <div></div><svg viewBox="0 0 1 1"><circle r="1"></circle></svg>
            </main></body></html>"#,
        )
        .unwrap()
        .document
    }

    /// Tags (with text for leaves) of the elements a selector matches.
    fn select(document: &Document, selector: &str) -> Vec<String> {
        let selectors = parse(selector).unwrap_or_else(|err| panic!("{selector}: {err}"));
        Matcher::new(document)
            .select(&selectors, document.root())
            .into_iter()
            .map(|id| {
                let text = document.text_content(id);
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("{}:{text}", document.tag(id).unwrap())
            })
            .collect()
    }

    #[test]
    fn type_class_id_and_attribute_selectors() {
        let document = page();
        assert_eq!(select(&document, "p"), ["p:one", "p:two", "p:three"]);
        assert_eq!(select(&document, "p.lead, #top span"), ["span:s", "p:one"]);
        assert_eq!(select(&document, ".bar.main#top > a[href]"), ["a:A"]);
        assert_eq!(select(&document, "[lang|=en]"), ["p:three"]);
        assert_eq!(select(&document, "[data-x=abc i]"), ["p:three"]);
        assert_eq!(select(&document, "[data-x=abc]"), Vec::<String>::new());
        assert_eq!(select(&document, "[href^='/'], [type$=box]"), ["a:A", "input:"]);
        assert_eq!(
            select(&document, "P.lead"),
            ["p:one"],
            "HTML tag names match case-insensitively"
        );
        assert_eq!(
            select(&document, ".LEAD"),
            Vec::<String>::new(),
            "classes are case-sensitive in standards mode"
        );
    }

    #[test]
    fn combinators_and_structural_pseudo_classes() {
        let document = page();
        assert_eq!(select(&document, "main > p + p"), ["p:two", "p:three"]);
        assert_eq!(select(&document, "p.lead ~ p:last-of-type"), ["p:three"]);
        assert_eq!(select(&document, "li:nth-child(2n)"), ["li:2", "li:4"]);
        assert_eq!(
            select(&document, "li:nth-last-child(1), li:first-child"),
            ["li:1", "li:4"]
        );
        assert_eq!(select(&document, "li:not(.on):not(:first-child)"), ["li:3", "li:4"]);
        assert_eq!(select(&document, "ul:has(> li.on) > li:nth-child(1 of .on)"), ["li:2"]);
        assert_eq!(
            select(&document, ":is(nav, form) > :where(span, button)"),
            ["span:s", "button:go"]
        );
        assert_eq!(select(&document, "div:empty"), ["div:"]);
        assert_eq!(select(&document, ":root").len(), 1);
        assert_eq!(select(&document, "svg circle, svg > *"), ["circle:"]);
    }

    #[test]
    fn state_pseudo_classes_describe_a_page_nobody_touches() {
        let document = page();
        assert_eq!(select(&document, "a:link"), ["a:A"]);
        assert_eq!(select(&document, "a:any-link, a:visited"), ["a:A"]);
        assert_eq!(select(&document, "input:checked"), ["input:"]);
        assert_eq!(select(&document, ":disabled").len(), 1);
        assert_eq!(select(&document, "form > :enabled").len(), 2);
        for never in [
            "a:hover",
            "a:focus",
            "p:target",
            "input:focus-visible",
            "p:lang(en)",
            "a:active",
        ] {
            assert_eq!(select(&document, never), Vec::<String>::new(), "{never}");
        }
        assert_eq!(select(&document, "a[href]:not(:hover)"), ["a:A"]);
        // Pseudo-elements parse, and never match an element.
        assert_eq!(
            select(&document, "p::before, p::first-line, a::-webkit-scrollbar"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn invalid_selectors_are_errors() {
        for bad in [
            "",
            "p >",
            "p,,a",
            "p:nth-child(foo)",
            ":-moz-any-link",
            "a::-moz-focus-inner",
            "p { }",
            "svg|a",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should not parse");
        }
        assert!(parse("a:-webkit-any-link, ::-webkit-input-placeholder").is_ok());
        assert_eq!(
            parse("p >").unwrap_err().to_string().split(':').next(),
            Some("invalid selector")
        );
    }

    #[test]
    fn quirks_mode_matches_classes_and_ids_case_insensitively() {
        let document = perceo_html::parse_str("<p class='Lead' id='Intro'>x</p>")
            .unwrap()
            .document;
        assert_eq!(document.quirks_mode(), QuirksMode::Quirks);
        assert_eq!(select(&document, ".lead#intro"), ["p:x"]);
    }
}
