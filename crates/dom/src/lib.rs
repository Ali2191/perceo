//! Arena DOM: the document tree of one page in a handful of flat allocations.
//!
//! Design, in the order the cost model cares about it:
//!
//! * **One free per page.** A [`Document`] owns three vectors and one string
//!   buffer. Dropping it frees the whole page at once; no node is freed on its
//!   own and nothing is reference counted.
//! * **32 bytes per node.** A node is five `u32` links plus a small payload.
//!   Node ids are `u32` indexes ([`NodeId`]), so a link is 4 bytes, not 8.
//! * **Names are interned.** Tag and attribute names are stored once per
//!   document as [`Atom`]s; comparing two names is comparing two integers.
//! * **Ids are stable.** A node keeps its id for the life of the document,
//!   which is what lets a snapshot refer to nodes and send only what changed.
//!
//! What this crate does not do yet: namespaces, attribute mutation, text
//! mutation, mutation records, or reclaiming the space of detached nodes
//! before the page ends. Parsing lives in `ab-html`.

use std::collections::HashMap;
use std::num::NonZeroU32;

/// Identifies a node within one [`Document`]. Never reused while the document lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    fn from_index(index: usize) -> Option<Self> {
        let raw = u32::try_from(index).ok()?.checked_add(1)?;
        NonZeroU32::new(raw).map(Self)
    }

    fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    /// The id as a number, starting at 1 for the document node. Stable for the
    /// life of the document; this is what snapshot element references are built on.
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

/// An interned tag or attribute name. Two atoms of one document are equal
/// exactly when their names are equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Atom(u32);

/// A range of the document's text buffer.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: u32,
    len: u32,
}

#[derive(Debug, Clone, Copy)]
struct Attr {
    name: Atom,
    value: Span,
}

#[derive(Debug, Clone, Copy)]
enum Payload {
    Document,
    /// `attrs_start..attrs_start + attrs_len` indexes the document's attribute
    /// vector. The fields are kept flat (no nested struct) so that the 16-bit
    /// length shares a word with the enum tag and a node stays at 32 bytes.
    Element {
        name: Atom,
        attrs_start: u32,
        attrs_len: u16,
    },
    Text(Span),
    Comment(Span),
}

#[derive(Debug, Clone, Copy)]
struct Node {
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    prev_sibling: Option<NodeId>,
    next_sibling: Option<NodeId>,
    payload: Payload,
}

/// What kind of node an id names, with borrowed views of its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind<'a> {
    /// The document node: the root of the tree.
    Document,
    /// An element, with its tag name.
    Element(&'a str),
    /// A text node, with its character data.
    Text(&'a str),
    /// A comment, with its text.
    Comment(&'a str),
}

/// Why a tree operation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DomError {
    /// The id was not issued by this document.
    #[error("node id {0} does not belong to this document")]
    UnknownNode(u32),
    /// Only the document node and elements can have children.
    #[error("only the document and elements can have children")]
    NotAContainer,
    /// The document node cannot be given a parent.
    #[error("the document node cannot be inserted into another node")]
    DocumentAsChild,
    /// Inserting the node would make it its own ancestor.
    #[error("a node cannot be inserted into itself or one of its descendants")]
    WouldCreateCycle,
    /// The reference node of an insertion is not a child of the parent.
    #[error("the reference node is not a child of the parent")]
    ReferenceNotAChild,
    /// The document reached a size limit (node count, attribute count or text bytes).
    #[error("the document is too large: {0}")]
    TooLarge(&'static str),
}

/// The tree of one page.
#[derive(Debug)]
pub struct Document {
    nodes: Vec<Node>,
    attrs: Vec<Attr>,
    text: String,
    atom_names: Vec<Box<str>>,
    atom_ids: HashMap<Box<str>, Atom>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Creates a document that contains only its document node.
    pub fn new() -> Self {
        Self {
            nodes: vec![Node {
                parent: None,
                first_child: None,
                last_child: None,
                prev_sibling: None,
                next_sibling: None,
                payload: Payload::Document,
            }],
            attrs: Vec::new(),
            text: String::new(),
            atom_names: Vec::new(),
            atom_ids: HashMap::new(),
        }
    }

    /// The document node.
    pub fn root(&self) -> NodeId {
        NodeId(NonZeroU32::MIN)
    }

    /// Number of nodes ever created in this document, the document node included.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Bytes this document holds on the heap (capacity, not just length).
    pub fn memory_bytes(&self) -> usize {
        let atoms: usize = self.atom_names.iter().map(|name| name.len()).sum();
        self.nodes.capacity() * size_of::<Node>()
            + self.attrs.capacity() * size_of::<Attr>()
            + self.text.capacity()
            + self.atom_names.capacity() * size_of::<Box<str>>()
            // Each name is stored twice (id -> name and name -> id), plus the map's slots.
            + 2 * atoms
            + self.atom_ids.capacity() * (size_of::<Box<str>>() + size_of::<Atom>())
    }

    /// Interns `name` and returns its atom.
    ///
    /// # Errors
    ///
    /// Fails if the document already holds `u32::MAX` distinct names.
    pub fn atom(&mut self, name: &str) -> Result<Atom, DomError> {
        if let Some(&atom) = self.atom_ids.get(name) {
            return Ok(atom);
        }
        let id = u32::try_from(self.atom_names.len()).map_err(|_| DomError::TooLarge("names"))?;
        let atom = Atom(id);
        self.atom_names.push(name.into());
        self.atom_ids.insert(name.into(), atom);
        Ok(atom)
    }

    /// The atom of `name` if it has been interned in this document.
    pub fn find_atom(&self, name: &str) -> Option<Atom> {
        self.atom_ids.get(name).copied()
    }

    /// Creates a detached element with the given attributes, in the given order.
    ///
    /// # Errors
    ///
    /// Fails if a size limit is reached (2^32 nodes or text bytes, 65,535
    /// attributes on one element).
    pub fn create_element(&mut self, name: &str, attributes: &[(&str, &str)]) -> Result<NodeId, DomError> {
        let name = self.atom(name)?;
        let start = u32::try_from(self.attrs.len()).map_err(|_| DomError::TooLarge("attributes"))?;
        let len = u16::try_from(attributes.len()).map_err(|_| DomError::TooLarge("attributes on one element"))?;
        for (attr_name, value) in attributes {
            let attr = Attr {
                name: self.atom(attr_name)?,
                value: self.store_text(value)?,
            };
            self.attrs.push(attr);
        }
        self.push_node(Payload::Element {
            name,
            attrs_start: start,
            attrs_len: len,
        })
    }

    /// Creates a detached text node.
    ///
    /// # Errors
    ///
    /// Fails if a size limit is reached.
    pub fn create_text(&mut self, data: &str) -> Result<NodeId, DomError> {
        let span = self.store_text(data)?;
        self.push_node(Payload::Text(span))
    }

    /// Creates a detached comment node.
    ///
    /// # Errors
    ///
    /// Fails if a size limit is reached.
    pub fn create_comment(&mut self, data: &str) -> Result<NodeId, DomError> {
        let span = self.store_text(data)?;
        self.push_node(Payload::Comment(span))
    }

    fn store_text(&mut self, data: &str) -> Result<Span, DomError> {
        let start = u32::try_from(self.text.len()).map_err(|_| DomError::TooLarge("text"))?;
        let len = u32::try_from(data.len()).map_err(|_| DomError::TooLarge("text"))?;
        start.checked_add(len).ok_or(DomError::TooLarge("text"))?;
        self.text.push_str(data);
        Ok(Span { start, len })
    }

    fn push_node(&mut self, payload: Payload) -> Result<NodeId, DomError> {
        let id = NodeId::from_index(self.nodes.len()).ok_or(DomError::TooLarge("nodes"))?;
        self.nodes.push(Node {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            payload,
        });
        Ok(id)
    }

    fn node(&self, id: NodeId) -> Result<&Node, DomError> {
        self.nodes.get(id.index()).ok_or(DomError::UnknownNode(id.get()))
    }

    fn span(&self, span: Span) -> &str {
        let start = span.start as usize;
        &self.text[start..start + span.len as usize]
    }

    /// The kind of a node and its data.
    ///
    /// # Errors
    ///
    /// Fails if `id` was not issued by this document.
    pub fn kind(&self, id: NodeId) -> Result<NodeKind<'_>, DomError> {
        Ok(match self.node(id)?.payload {
            Payload::Document => NodeKind::Document,
            Payload::Element { name, .. } => NodeKind::Element(&self.atom_names[name.0 as usize]),
            Payload::Text(span) => NodeKind::Text(self.span(span)),
            Payload::Comment(span) => NodeKind::Comment(self.span(span)),
        })
    }

    /// The attributes of an element, in source order. Empty for other nodes.
    pub fn attributes(&self, id: NodeId) -> impl Iterator<Item = (&str, &str)> + '_ {
        let (start, len) = match self.nodes.get(id.index()).map(|node| node.payload) {
            Some(Payload::Element {
                attrs_start, attrs_len, ..
            }) => (attrs_start as usize, usize::from(attrs_len)),
            _ => (0, 0),
        };
        self.attrs[start..start + len]
            .iter()
            .map(|attr| (&*self.atom_names[attr.name.0 as usize], self.span(attr.value)))
    }

    /// The value of the first attribute called `name`, if the node is an element that has it.
    pub fn attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        self.attributes(id)
            .find(|(attr_name, _)| *attr_name == name)
            .map(|(_, value)| value)
    }

    /// The parent of a node, if it is attached.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.parent
    }

    /// The children of a node, in order.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            document: self,
            next: self.nodes.get(id.index()).and_then(|node| node.first_child),
        }
    }

    /// The node and everything below it, in document (pre-)order.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants {
            document: self,
            root: id,
            next: self.nodes.get(id.index()).map(|_| id),
        }
    }

    /// The concatenated text of all text nodes at or below `id`, in document order.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        for node in self.descendants(id) {
            if let Ok(NodeKind::Text(data)) = self.kind(node) {
                out.push_str(data);
            }
        }
        out
    }

    /// Makes `child` the last child of `parent`, detaching it from its old parent first.
    ///
    /// # Errors
    ///
    /// See [`Document::insert_before`].
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), DomError> {
        self.insert_before(parent, child, None)
    }

    /// Inserts `child` under `parent` before `reference`, or last if `reference`
    /// is `None`. A child that is attached elsewhere is moved.
    ///
    /// # Errors
    ///
    /// Fails without changing the tree if an id is unknown, `parent` is a text
    /// or comment node, `child` is the document node, `child` is `parent` or one
    /// of its ancestors, or `reference` is not a child of `parent`.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, reference: Option<NodeId>) -> Result<(), DomError> {
        match self.node(parent)?.payload {
            Payload::Document | Payload::Element { .. } => {}
            Payload::Text(_) | Payload::Comment(_) => return Err(DomError::NotAContainer),
        }
        if matches!(self.node(child)?.payload, Payload::Document) {
            return Err(DomError::DocumentAsChild);
        }
        let mut ancestor = Some(parent);
        while let Some(id) = ancestor {
            if id == child {
                return Err(DomError::WouldCreateCycle);
            }
            ancestor = self.nodes[id.index()].parent;
        }
        if let Some(reference) = reference {
            if self.node(reference)?.parent != Some(parent) {
                return Err(DomError::ReferenceNotAChild);
            }
            if reference == child {
                return Ok(()); // already exactly where it was asked to be
            }
        }

        self.unlink(child);
        let previous = match reference {
            Some(reference) => self.nodes[reference.index()].prev_sibling,
            None => self.nodes[parent.index()].last_child,
        };
        {
            let node = &mut self.nodes[child.index()];
            node.parent = Some(parent);
            node.prev_sibling = previous;
            node.next_sibling = reference;
        }
        match previous {
            Some(previous) => self.nodes[previous.index()].next_sibling = Some(child),
            None => self.nodes[parent.index()].first_child = Some(child),
        }
        match reference {
            Some(reference) => self.nodes[reference.index()].prev_sibling = Some(child),
            None => self.nodes[parent.index()].last_child = Some(child),
        }
        Ok(())
    }

    /// Removes a node (with its subtree) from its parent. The node stays valid
    /// and can be inserted again. Detaching a detached node does nothing.
    ///
    /// # Errors
    ///
    /// Fails if `id` was not issued by this document.
    pub fn detach(&mut self, id: NodeId) -> Result<(), DomError> {
        self.node(id)?;
        self.unlink(id);
        Ok(())
    }

    /// Unhooks a known node from its parent and siblings.
    fn unlink(&mut self, id: NodeId) {
        let Node {
            parent,
            prev_sibling,
            next_sibling,
            ..
        } = self.nodes[id.index()];
        let Some(parent) = parent else { return };
        match prev_sibling {
            Some(previous) => self.nodes[previous.index()].next_sibling = next_sibling,
            None => self.nodes[parent.index()].first_child = next_sibling,
        }
        match next_sibling {
            Some(next) => self.nodes[next.index()].prev_sibling = prev_sibling,
            None => self.nodes[parent.index()].last_child = prev_sibling,
        }
        let node = &mut self.nodes[id.index()];
        node.parent = None;
        node.prev_sibling = None;
        node.next_sibling = None;
    }
}

/// Iterator over the children of a node. See [`Document::children`].
#[derive(Debug)]
pub struct Children<'a> {
    document: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        self.next = self.document.nodes[current.index()].next_sibling;
        Some(current)
    }
}

/// Pre-order iterator over a subtree. See [`Document::descendants`].
///
/// It follows the links instead of recursing, so tree depth cannot overflow the stack.
#[derive(Debug)]
pub struct Descendants<'a> {
    document: &'a Document,
    root: NodeId,
    next: Option<NodeId>,
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        let nodes = &self.document.nodes;
        self.next = nodes[current.index()].first_child.or_else(|| {
            // No children: the next node is the next sibling of the nearest
            // ancestor-or-self that has one, without leaving the subtree.
            let mut cursor = current;
            loop {
                if cursor == self.root {
                    return None;
                }
                if let Some(sibling) = nodes[cursor.index()].next_sibling {
                    return Some(sibling);
                }
                cursor = nodes[cursor.index()].parent?;
            }
        });
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// html > body > (h1 "Title", p#intro.lead > ("Hello ", b "world", "!"), <!-- note -->)
    fn sample() -> (Document, NodeId, NodeId, NodeId) {
        let mut doc = Document::new();
        let html = doc.create_element("html", &[("lang", "en")]).unwrap();
        let body = doc.create_element("body", &[]).unwrap();
        let h1 = doc.create_element("h1", &[]).unwrap();
        let title = doc.create_text("Title").unwrap();
        let p = doc.create_element("p", &[("id", "intro"), ("class", "lead")]).unwrap();
        let hello = doc.create_text("Hello ").unwrap();
        let b = doc.create_element("b", &[]).unwrap();
        let world = doc.create_text("world").unwrap();
        let bang = doc.create_text("!").unwrap();
        let note = doc.create_comment(" note ").unwrap();
        let root = doc.root();
        doc.append_child(root, html).unwrap();
        doc.append_child(html, body).unwrap();
        doc.append_child(body, h1).unwrap();
        doc.append_child(h1, title).unwrap();
        doc.append_child(body, p).unwrap();
        doc.append_child(p, hello).unwrap();
        doc.append_child(p, b).unwrap();
        doc.append_child(b, world).unwrap();
        doc.append_child(p, bang).unwrap();
        doc.append_child(body, note).unwrap();
        (doc, body, h1, p)
    }

    fn tags(doc: &Document, ids: impl Iterator<Item = NodeId>) -> Vec<String> {
        ids.map(|id| match doc.kind(id).unwrap() {
            NodeKind::Document => "#document".to_owned(),
            NodeKind::Element(name) => name.to_owned(),
            NodeKind::Text(data) => format!("'{data}'"),
            NodeKind::Comment(data) => format!("<!--{data}-->"),
        })
        .collect()
    }

    #[test]
    fn a_node_is_32_bytes_and_an_optional_id_is_4() {
        assert_eq!(size_of::<Node>(), 32);
        assert_eq!(size_of::<Option<NodeId>>(), 4);
        assert_eq!(size_of::<Attr>(), 12);
    }

    #[test]
    fn builds_a_tree_and_walks_it_in_document_order() {
        let (doc, body, _, p) = sample();
        assert_eq!(tags(&doc, doc.children(body)), ["h1", "p", "<!-- note -->"]);
        assert_eq!(
            tags(&doc, doc.descendants(doc.root())),
            [
                "#document",
                "html",
                "body",
                "h1",
                "'Title'",
                "p",
                "'Hello '",
                "b",
                "'world'",
                "'!'",
                "<!-- note -->"
            ]
        );
        // A subtree walk stops at the subtree's end, not at the document's.
        assert_eq!(tags(&doc, doc.descendants(p)), ["p", "'Hello '", "b", "'world'", "'!'"]);
        assert_eq!(doc.text_content(p), "Hello world!");
        assert_eq!(doc.text_content(doc.root()), "TitleHello world!");
        assert_eq!(doc.node_count(), 11);
    }

    #[test]
    fn attributes_keep_source_order_and_names_are_interned() {
        let (mut doc, _, _, p) = sample();
        assert_eq!(
            doc.attributes(p).collect::<Vec<_>>(),
            [("id", "intro"), ("class", "lead")]
        );
        assert_eq!(doc.attribute(p, "class"), Some("lead"));
        assert_eq!(doc.attribute(p, "href"), None);
        assert_eq!(doc.attributes(doc.root()).count(), 0);
        let before = doc.find_atom("p").unwrap();
        let other = doc.create_element("p", &[]).unwrap();
        assert_eq!(doc.find_atom("p"), Some(before), "the same name is the same atom");
        assert_eq!(doc.kind(other).unwrap(), NodeKind::Element("p"));
        assert_eq!(doc.find_atom("section"), None);
    }

    #[test]
    fn insert_before_moves_nodes_and_keeps_links_consistent() {
        let (mut doc, body, h1, p) = sample();
        // Move <p> in front of <h1>.
        doc.insert_before(body, p, Some(h1)).unwrap();
        assert_eq!(tags(&doc, doc.children(body)), ["p", "h1", "<!-- note -->"]);
        // Inserting a node before itself changes nothing.
        doc.insert_before(body, p, Some(p)).unwrap();
        assert_eq!(tags(&doc, doc.children(body)), ["p", "h1", "<!-- note -->"]);
        // Appending an existing child moves it to the end.
        doc.append_child(body, p).unwrap();
        assert_eq!(tags(&doc, doc.children(body)), ["h1", "<!-- note -->", "p"]);
        assert_eq!(doc.parent(p), Some(body));
        // The moved subtree came along.
        assert_eq!(doc.text_content(body), "TitleHello world!");
    }

    #[test]
    fn detach_removes_a_subtree_and_allows_reinsertion() {
        let (mut doc, body, h1, p) = sample();
        doc.detach(p).unwrap();
        doc.detach(p).unwrap(); // idempotent
        assert_eq!(doc.parent(p), None);
        assert_eq!(tags(&doc, doc.children(body)), ["h1", "<!-- note -->"]);
        assert_eq!(doc.text_content(doc.root()), "Title");
        assert_eq!(doc.text_content(p), "Hello world!", "a detached subtree stays intact");
        doc.append_child(h1, p).unwrap();
        assert_eq!(doc.text_content(h1), "TitleHello world!");
    }

    #[test]
    fn invalid_insertions_are_refused_and_change_nothing() {
        let (mut doc, body, h1, p) = sample();
        let root = doc.root();
        let text = doc.children(h1).next().unwrap();
        let before = tags(&doc, doc.descendants(root));

        assert_eq!(doc.append_child(text, p), Err(DomError::NotAContainer));
        assert_eq!(doc.append_child(body, root), Err(DomError::DocumentAsChild));
        assert_eq!(doc.append_child(p, p), Err(DomError::WouldCreateCycle));
        let b = doc.children(p).nth(1).unwrap();
        assert_eq!(doc.append_child(b, body), Err(DomError::WouldCreateCycle));
        assert_eq!(doc.insert_before(body, h1, Some(b)), Err(DomError::ReferenceNotAChild));

        let foreign = Document::new().create_element("x", &[]).map(|_| ()).err();
        assert_eq!(foreign, None);
        let mut other = Document::new();
        for _ in 0..20 {
            other.create_text("x").unwrap();
        }
        let unknown = other.create_text("y").unwrap(); // id 22: beyond this document's 11 nodes
        assert_eq!(doc.append_child(body, unknown), Err(DomError::UnknownNode(22)));
        assert_eq!(doc.kind(unknown), Err(DomError::UnknownNode(22)));

        assert_eq!(tags(&doc, doc.descendants(root)), before);
    }

    #[test]
    fn a_very_deep_tree_is_walked_without_recursion() {
        let mut doc = Document::new();
        let mut parent = doc.root();
        // Deep enough to overflow the stack of a recursive walk in a debug build;
        // each insertion checks its ancestors, so building is quadratic in depth.
        for _ in 0..20_000 {
            let child = doc.create_element("div", &[]).unwrap();
            doc.append_child(parent, child).unwrap();
            parent = child;
        }
        let leaf = doc.create_text("deep").unwrap();
        doc.append_child(parent, leaf).unwrap();
        assert_eq!(doc.descendants(doc.root()).count(), 20_002);
        assert_eq!(doc.text_content(doc.root()), "deep");
    }

    #[test]
    fn memory_per_node_stays_within_budget() {
        // 10,000 elements with two attributes and a 20-byte text node each:
        // the shape of a large content page.
        let mut doc = Document::new();
        let root = doc.root();
        for index in 0..10_000 {
            let class = format!("item item-{index:05}");
            let element = doc
                .create_element("li", &[("class", &class), ("data-id", "0123456789")])
                .unwrap();
            let text = doc.create_text("twenty bytes of text").unwrap();
            doc.append_child(root, element).unwrap();
            doc.append_child(element, text).unwrap();
        }
        let per_node = doc.memory_bytes() as f64 / doc.node_count() as f64;
        // 32 (node) + attributes and text amortised over two nodes; vectors may
        // hold up to 2x capacity after growth.
        assert!(per_node < 128.0, "{per_node} bytes per node");
        assert!(doc.memory_bytes() < 3 * 1024 * 1024, "20,001 nodes fit in 3 MB");
    }
}
