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
//! What this crate does not do yet: general attribute and text mutation (only
//! what an HTML parser needs: appending to a text node and adding missing
//! attributes), mutation records, or reclaiming the space of detached nodes
//! before the page ends. Parsing lives in `perceo-html`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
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

impl Atom {
    /// The atom as a dense index: atoms of one document are numbered from 0
    /// in the order their names were first seen.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// The namespace of an element. An HTML parser only ever produces the first three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Namespace {
    /// `http://www.w3.org/1999/xhtml`
    #[default]
    Html,
    /// `http://www.w3.org/2000/svg`
    Svg,
    /// `http://www.w3.org/1998/Math/MathML`
    MathMl,
    /// Any other namespace.
    Other,
}

/// How a document is laid out and matched, as decided by its doctype.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuirksMode {
    /// Standards mode.
    #[default]
    NoQuirks,
    /// Almost standards mode.
    LimitedQuirks,
    /// Quirks mode: among other things, class and id selectors match case-insensitively.
    Quirks,
}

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
    /// A `DocumentFragment`: a parentless container scripts build subtrees in.
    Fragment,
    /// `attrs_start..attrs_start + attrs_len` indexes the document's attribute
    /// vector. The fields are kept flat (no nested struct) so that the 16-bit
    /// length and the namespace share a word with the enum tag and a node
    /// stays at 32 bytes.
    Element {
        name: Atom,
        attrs_start: u32,
        attrs_len: u16,
        ns: Namespace,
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
    /// A document fragment: a container that is never part of the tree.
    Fragment,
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
    /// The document node and fragments cannot be given a parent.
    #[error("the document node and document fragments cannot be inserted into another node")]
    DocumentAsChild,
    /// The operation needs an element, or a text or comment node, and got another kind.
    #[error("the node is not of the kind this operation needs")]
    WrongKind,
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

/// The tree of one page. A clone is a second, independent tree with the same
/// ids and labels.
#[derive(Debug, Clone)]
pub struct Document {
    nodes: Vec<Node>,
    attrs: Vec<Attr>,
    text: String,
    atom_names: Vec<Box<str>>,
    atom_ids: HashMap<Box<str>, Atom>,
    /// Every value an `id` attribute has ever had in this document.
    ids_used: HashSet<Box<str>>,
    quirks_mode: QuirksMode,
    labels: RefCell<Labels>,
}

/// Numbers given to nodes by whoever names them to the outside (the snapshot's
/// references). They live with the document so that a node keeps its number
/// for as long as the page lives; the document itself does not use them.
#[derive(Debug, Default, Clone)]
pub struct Labels {
    numbers: HashMap<NodeId, u32>,
    nodes: HashMap<u32, NodeId>,
    nodes_seen: usize,
}

impl Labels {
    /// The number of a node, if it has one.
    pub fn get(&self, id: NodeId) -> Option<u32> {
        self.numbers.get(&id).copied()
    }

    /// The node with this number.
    pub fn node(&self, number: u32) -> Option<NodeId> {
        self.nodes.get(&number).copied()
    }

    /// Gives a node its number. Returns false, and changes nothing, if the
    /// node already has one or the number is taken.
    pub fn insert(&mut self, id: NodeId, number: u32) -> bool {
        if self.numbers.contains_key(&id) || self.nodes.contains_key(&number) {
            return false;
        }
        self.numbers.insert(id, number);
        self.nodes.insert(number, id);
        true
    }

    /// How many nodes have a number.
    pub fn len(&self) -> usize {
        self.numbers.len()
    }

    /// True if no node has a number.
    pub fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }

    /// The document's node count when its elements were last numbered.
    pub fn nodes_seen(&self) -> usize {
        self.nodes_seen
    }

    /// Records that every node up to this count was looked at.
    pub fn set_nodes_seen(&mut self, count: usize) {
        self.nodes_seen = count;
    }

    fn memory_bytes(&self) -> usize {
        (self.numbers.capacity() + self.nodes.capacity()) * (size_of::<(NodeId, u32)>() + 1)
    }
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
            ids_used: HashSet::new(),
            labels: RefCell::default(),
            quirks_mode: QuirksMode::NoQuirks,
        }
    }

    /// The document's quirks mode (standards mode unless a parser said otherwise).
    pub fn quirks_mode(&self) -> QuirksMode {
        self.quirks_mode
    }

    /// Records the quirks mode a parser derived from the doctype.
    pub fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.quirks_mode = mode;
    }

    /// The document node.
    pub fn root(&self) -> NodeId {
        NodeId(NonZeroU32::MIN)
    }

    /// The id with the given number (see [`NodeId::get`]), if this document issued it.
    pub fn node_id(&self, number: u32) -> Option<NodeId> {
        let id = NodeId(NonZeroU32::new(number)?);
        (id.index() < self.nodes.len()).then_some(id)
    }

    /// Number of nodes ever created in this document, the document node included.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The numbers given to nodes so far (see [`Labels`]). In a cell because
    /// naming a node does not change the document.
    pub fn labels(&self) -> &RefCell<Labels> {
        &self.labels
    }

    /// Bytes this document holds on the heap (capacity, not just length).
    pub fn memory_bytes(&self) -> usize {
        let atoms: usize = self.atom_names.iter().map(|name| name.len()).sum();
        self.labels.borrow().memory_bytes()
            + self.nodes.capacity() * size_of::<Node>()
            + self.attrs.capacity() * size_of::<Attr>()
            + self.text.capacity()
            + self.atom_names.capacity() * size_of::<Box<str>>()
            // Each name is stored twice (id -> name and name -> id), plus the map's slots.
            + 2 * atoms
            + self.atom_ids.capacity() * (size_of::<Box<str>>() + size_of::<Atom>())
            + self.ids_used.iter().map(|id| id.len()).sum::<usize>()
            + self.ids_used.capacity() * size_of::<Box<str>>()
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

    /// The name of an interned atom.
    ///
    /// # Panics
    ///
    /// Panics if the atom came from another document with more names than this one.
    pub fn atom_name(&self, atom: Atom) -> &str {
        &self.atom_names[atom.index()]
    }

    /// Creates a detached HTML element with the given attributes, in the given order.
    ///
    /// # Errors
    ///
    /// See [`Document::create_element_ns`].
    pub fn create_element(&mut self, name: &str, attributes: &[(&str, &str)]) -> Result<NodeId, DomError> {
        self.create_element_ns(Namespace::Html, name, attributes)
    }

    /// Creates a detached element in a namespace, with the given attributes in the given order.
    ///
    /// # Errors
    ///
    /// Fails if a size limit is reached (2^32 nodes or text bytes, 65,535
    /// attributes on one element).
    pub fn create_element_ns(
        &mut self,
        ns: Namespace,
        name: &str,
        attributes: &[(&str, &str)],
    ) -> Result<NodeId, DomError> {
        let name = self.atom(name)?;
        let start = u32::try_from(self.attrs.len()).map_err(|_| DomError::TooLarge("attributes"))?;
        let len = u16::try_from(attributes.len()).map_err(|_| DomError::TooLarge("attributes on one element"))?;
        for (attr_name, value) in attributes {
            self.note_id(attr_name, value);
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
            ns,
        })
    }

    /// Adds each attribute whose name the element does not have yet, keeping
    /// the existing ones (what an HTML parser does with a repeated `<html>` or
    /// `<body>` tag). Does nothing for nodes that are not elements.
    ///
    /// # Errors
    ///
    /// Fails if `id` is unknown or a size limit is reached; the element is unchanged then.
    pub fn add_attributes_if_missing(&mut self, id: NodeId, attributes: &[(&str, &str)]) -> Result<(), DomError> {
        let Payload::Element {
            name,
            attrs_start,
            attrs_len,
            ns,
        } = self.node(id)?.payload
        else {
            return Ok(());
        };
        let missing: Vec<(&str, &str)> = attributes
            .iter()
            .enumerate()
            .filter(|(index, (attr_name, _))| {
                self.attribute(id, attr_name).is_none()
                    && !attributes[..*index].iter().any(|(earlier, _)| earlier == attr_name)
            })
            .map(|(_, pair)| *pair)
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let old = attrs_start as usize..attrs_start as usize + usize::from(attrs_len);
        let new_len =
            u16::try_from(old.len() + missing.len()).map_err(|_| DomError::TooLarge("attributes on one element"))?;
        let mut merged: Vec<Attr> = self.attrs[old.clone()].to_vec();
        for (attr_name, value) in missing {
            self.note_id(attr_name, value);
            merged.push(Attr {
                name: self.atom(attr_name)?,
                value: self.store_text(value)?,
            });
        }
        // An element's attributes are one contiguous run. Unless the run is
        // already at the end of the vector it is copied there; the old run is
        // left behind until the page ends.
        let new_start = if old.end == self.attrs.len() {
            self.attrs.truncate(old.start);
            old.start
        } else {
            self.attrs.len()
        };
        let new_start = u32::try_from(new_start).map_err(|_| DomError::TooLarge("attributes"))?;
        self.attrs.extend(merged);
        self.nodes[id.index()].payload = Payload::Element {
            name,
            attrs_start: new_start,
            attrs_len: new_len,
            ns,
        };
        Ok(())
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

    /// Creates an empty document fragment: a container for building a subtree
    /// before its children are moved into the tree. It never has a parent.
    ///
    /// # Errors
    ///
    /// Fails if the document is full.
    pub fn create_fragment(&mut self) -> Result<NodeId, DomError> {
        self.push_node(Payload::Fragment)
    }

    /// Sets an attribute of an element, adding it if it is not there.
    ///
    /// The old value's bytes stay in the text buffer until the page ends, as
    /// everything in the arena does.
    ///
    /// # Errors
    ///
    /// Fails if `id` is unknown or not an element, or the document is full.
    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: &str) -> Result<(), DomError> {
        let Payload::Element {
            attrs_start, attrs_len, ..
        } = self.node(id)?.payload
        else {
            return Err(DomError::WrongKind);
        };
        let run = attrs_start as usize..attrs_start as usize + usize::from(attrs_len);
        let existing = self.attrs[run]
            .iter()
            .position(|attr| &*self.atom_names[attr.name.0 as usize] == name);
        match existing {
            Some(offset) => {
                self.note_id(name, value);
                let span = self.store_text(value)?;
                self.attrs[attrs_start as usize + offset].value = span;
                Ok(())
            }
            None => self.add_attributes_if_missing(id, &[(name, value)]),
        }
    }

    /// Removes an attribute of an element. Returns whether it was there.
    ///
    /// # Errors
    ///
    /// Fails if `id` is unknown. Nodes that are not elements have no attributes: `Ok(false)`.
    pub fn remove_attribute(&mut self, id: NodeId, name: &str) -> Result<bool, DomError> {
        let Payload::Element {
            name: tag,
            attrs_start,
            attrs_len,
            ns,
        } = self.node(id)?.payload
        else {
            return Ok(false);
        };
        let start = attrs_start as usize;
        let end = start + usize::from(attrs_len);
        let Some(offset) = self.attrs[start..end]
            .iter()
            .position(|attr| &*self.atom_names[attr.name.0 as usize] == name)
        else {
            return Ok(false);
        };
        // Close the gap inside the element's own run; the slot freed at its
        // end is left behind, like a moved run.
        self.attrs.copy_within(start + offset + 1..end, start + offset);
        self.nodes[id.index()].payload = Payload::Element {
            name: tag,
            attrs_start,
            attrs_len: attrs_len - 1,
            ns,
        };
        Ok(true)
    }

    /// Replaces the character data of a text or comment node.
    ///
    /// # Errors
    ///
    /// Fails if `id` is unknown or is not a text or comment node, or the document is full.
    pub fn set_data(&mut self, id: NodeId, data: &str) -> Result<(), DomError> {
        let is_text = match self.node(id)?.payload {
            Payload::Text(_) => true,
            Payload::Comment(_) => false,
            _ => return Err(DomError::WrongKind),
        };
        let span = self.store_text(data)?;
        self.nodes[id.index()].payload = if is_text {
            Payload::Text(span)
        } else {
            Payload::Comment(span)
        };
        Ok(())
    }

    /// The character data of a text or comment node; `None` for other nodes.
    pub fn data(&self, id: NodeId) -> Option<&str> {
        match self.nodes.get(id.index())?.payload {
            Payload::Text(span) | Payload::Comment(span) => Some(self.span(span)),
            _ => None,
        }
    }

    /// Copies a node, and with `deep` its whole subtree, into new detached nodes.
    /// The document node cannot be copied.
    ///
    /// # Errors
    ///
    /// Fails if `id` is unknown or the document node, or the document is full.
    pub fn clone_node(&mut self, id: NodeId, deep: bool) -> Result<NodeId, DomError> {
        let copy = self.copy_one(id)?;
        if !deep {
            return Ok(copy);
        }
        // Walk the source subtree without recursion, keeping the copy's cursor in step.
        let mut source = id;
        let mut target = copy;
        loop {
            if let Some(child) = self.nodes[source.index()].first_child {
                let child_copy = self.copy_one(child)?;
                self.append_child(target, child_copy)?;
                source = child;
                target = child_copy;
                continue;
            }
            loop {
                if source == id {
                    return Ok(copy);
                }
                if let Some(sibling) = self.nodes[source.index()].next_sibling {
                    let parent_copy = self.nodes[target.index()].parent.ok_or(DomError::ReferenceNotAChild)?;
                    let sibling_copy = self.copy_one(sibling)?;
                    self.append_child(parent_copy, sibling_copy)?;
                    source = sibling;
                    target = sibling_copy;
                    break;
                }
                source = self.nodes[source.index()].parent.ok_or(DomError::ReferenceNotAChild)?;
                target = self.nodes[target.index()].parent.ok_or(DomError::ReferenceNotAChild)?;
            }
        }
    }

    /// A detached copy of one node without its children. Text and attribute
    /// bytes are shared with the original: spans are immutable once stored.
    fn copy_one(&mut self, id: NodeId) -> Result<NodeId, DomError> {
        let payload = match self.node(id)?.payload {
            Payload::Document => return Err(DomError::DocumentAsChild),
            Payload::Element {
                name,
                attrs_start,
                attrs_len,
                ns,
            } => {
                // Each element owns its attribute run (it can grow or shrink), so the run is copied.
                let run = attrs_start as usize..attrs_start as usize + usize::from(attrs_len);
                let new_start = u32::try_from(self.attrs.len()).map_err(|_| DomError::TooLarge("attributes"))?;
                self.attrs.extend_from_within(run);
                Payload::Element {
                    name,
                    attrs_start: new_start,
                    attrs_len,
                    ns,
                }
            }
            other => other,
        };
        self.push_node(payload)
    }

    /// Copies `source_node` and its subtree from another document into new
    /// detached nodes of this one, and returns the copy's root. A document or
    /// fragment node is copied as a fragment.
    ///
    /// # Errors
    ///
    /// Fails if `source_node` is unknown in `source` or this document is full.
    pub fn import_subtree(&mut self, source: &Document, source_node: NodeId) -> Result<NodeId, DomError> {
        let copy = self.import_one(source, source_node)?;
        // (source node, its copy): children are appended in order.
        let mut pending = vec![(source_node, copy)];
        while let Some((from, to)) = pending.pop() {
            let children: Vec<NodeId> = source.children(from).collect();
            for child in children {
                let child_copy = self.import_one(source, child)?;
                self.append_child(to, child_copy)?;
                if source.first_child(child).is_some() {
                    pending.push((child, child_copy));
                }
            }
        }
        Ok(copy)
    }

    fn import_one(&mut self, source: &Document, id: NodeId) -> Result<NodeId, DomError> {
        match source.kind(id)? {
            NodeKind::Document | NodeKind::Fragment => self.create_fragment(),
            NodeKind::Text(data) => self.create_text(data),
            NodeKind::Comment(data) => self.create_comment(data),
            NodeKind::Element(tag) => {
                let attributes: Vec<(&str, &str)> = source.attributes(id).collect();
                let namespace = source.namespace(id).unwrap_or(Namespace::Html);
                self.create_element_ns(namespace, tag, &attributes)
            }
        }
    }

    /// The topmost ancestor of a node (the node itself if it has no parent).
    pub fn tree_root(&self, id: NodeId) -> NodeId {
        let mut current = id;
        while let Some(parent) = self.nodes.get(current.index()).and_then(|node| node.parent) {
            current = parent;
        }
        current
    }

    /// True if the node is in the document's tree (not detached, not in a fragment).
    pub fn is_connected(&self, id: NodeId) -> bool {
        self.tree_root(id) == self.root()
    }

    /// Appends character data under `parent`. If the last child is a text
    /// node the data is added to it (a parser delivers one run of text in
    /// several pieces); otherwise a new text node is appended.
    ///
    /// # Errors
    ///
    /// Fails if `parent` is unknown or cannot have children, or a size limit is reached.
    pub fn append_text(&mut self, parent: NodeId, data: &str) -> Result<(), DomError> {
        match self.node(parent)?.last_child {
            Some(last) if matches!(self.nodes[last.index()].payload, Payload::Text(_)) => self.extend_text(last, data),
            _ => {
                let text = self.create_text(data)?;
                self.append_child(parent, text)
            }
        }
    }

    /// Inserts character data just before `sibling`, merging it into a text
    /// node that already sits there.
    ///
    /// # Errors
    ///
    /// Fails if `sibling` is unknown or has no parent, or a size limit is reached.
    pub fn insert_text_before(&mut self, sibling: NodeId, data: &str) -> Result<(), DomError> {
        let node = *self.node(sibling)?;
        let parent = node.parent.ok_or(DomError::ReferenceNotAChild)?;
        match node.prev_sibling {
            Some(previous) if matches!(self.nodes[previous.index()].payload, Payload::Text(_)) => {
                self.extend_text(previous, data)
            }
            _ => {
                let text = self.create_text(data)?;
                self.insert_before(parent, text, Some(sibling))
            }
        }
    }

    /// Adds `data` to the end of a text node.
    fn extend_text(&mut self, text: NodeId, data: &str) -> Result<(), DomError> {
        let Payload::Text(span) = self.nodes[text.index()].payload else {
            return Err(DomError::NotAContainer);
        };
        let end = span.start as usize + span.len as usize;
        let merged = if end == self.text.len() {
            // The node's text is the newest in the buffer: grow it in place.
            let added = self.store_text(data)?;
            Span {
                start: span.start,
                len: span.len.checked_add(added.len).ok_or(DomError::TooLarge("text"))?,
            }
        } else {
            let mut joined = String::with_capacity(span.len as usize + data.len());
            joined.push_str(self.span(span));
            joined.push_str(data);
            self.store_text(&joined)?
        };
        self.nodes[text.index()].payload = Payload::Text(merged);
        Ok(())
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
            Payload::Fragment => NodeKind::Fragment,
            Payload::Element { name, .. } => NodeKind::Element(&self.atom_names[name.0 as usize]),
            Payload::Text(span) => NodeKind::Text(self.span(span)),
            Payload::Comment(span) => NodeKind::Comment(self.span(span)),
        })
    }

    /// The tag name of an element; `None` for other nodes and unknown ids.
    pub fn tag(&self, id: NodeId) -> Option<&str> {
        self.tag_atom(id).map(|atom| self.atom_name(atom))
    }

    /// The tag name of an element as an atom; `None` for other nodes and unknown ids.
    pub fn tag_atom(&self, id: NodeId) -> Option<Atom> {
        match self.nodes.get(id.index())?.payload {
            Payload::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The namespace of an element; `None` for other nodes and unknown ids.
    pub fn namespace(&self, id: NodeId) -> Option<Namespace> {
        match self.nodes.get(id.index())?.payload {
            Payload::Element { ns, .. } => Some(ns),
            _ => None,
        }
    }

    /// True if the node is an element.
    pub fn is_element(&self, id: NodeId) -> bool {
        self.tag_atom(id).is_some()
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

    fn note_id(&mut self, name: &str, value: &str) {
        if name == "id" && !value.is_empty() && !self.ids_used.contains(value) {
            self.ids_used.insert(value.into());
        }
    }

    /// The first element in tree order below `root` whose id is `wanted`.
    /// Asking for an id no element ever had does not walk the tree.
    pub fn element_by_id(&self, root: NodeId, wanted: &str) -> Option<NodeId> {
        if !self.ids_used.contains(wanted) {
            return None;
        }
        self.descendants(root)
            .skip(1)
            .find(|id| self.attribute(*id, "id") == Some(wanted))
    }

    /// The parent of a node, if it is attached.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.parent
    }

    /// The first child of a node.
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.first_child
    }

    /// The last child of a node.
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.last_child
    }

    /// The node before this one under the same parent.
    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.prev_sibling
    }

    /// The node after this one under the same parent.
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id.index())?.next_sibling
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
            Payload::Document | Payload::Fragment | Payload::Element { .. } => {}
            Payload::Text(_) | Payload::Comment(_) => return Err(DomError::NotAContainer),
        }
        if matches!(self.node(child)?.payload, Payload::Document | Payload::Fragment) {
            return Err(DomError::DocumentAsChild);
        }
        if child == parent {
            return Err(DomError::WouldCreateCycle);
        }
        // Only a node that has children can be an ancestor of `parent`. A
        // parser appends fresh, childless nodes, so its insertions skip the walk.
        if self.nodes[child.index()].first_child.is_some() {
            let mut ancestor = self.nodes[parent.index()].parent;
            while let Some(id) = ancestor {
                if id == child {
                    return Err(DomError::WouldCreateCycle);
                }
                ancestor = self.nodes[id.index()].parent;
            }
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

    /// Moves every child of `from` to the end of `to`, keeping their order.
    ///
    /// # Errors
    ///
    /// Fails like [`Document::insert_before`]; children moved before the failure stay moved.
    pub fn reparent_children(&mut self, from: NodeId, to: NodeId) -> Result<(), DomError> {
        self.node(from)?;
        while let Some(child) = self.nodes[from.index()].first_child {
            self.append_child(to, child)?;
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

    #[test]
    fn an_element_is_found_by_the_id_it_has_now() {
        let mut doc = Document::new();
        let root = doc.root();
        let first = doc.create_element("p", &[("id", "a")]).unwrap();
        let second = doc.create_element("p", &[]).unwrap();
        doc.append_child(root, first).unwrap();
        doc.append_child(root, second).unwrap();
        assert_eq!(doc.element_by_id(root, "a"), Some(first));
        assert_eq!(doc.element_by_id(root, "b"), None);
        doc.set_attribute(second, "id", "b").unwrap();
        assert_eq!(doc.element_by_id(root, "b"), Some(second));
        doc.set_attribute(first, "id", "b").unwrap();
        assert_eq!(doc.element_by_id(root, "a"), None, "the id was changed");
        assert_eq!(doc.element_by_id(root, "b"), Some(first), "the first in tree order");
        doc.remove_attribute(first, "id").unwrap();
        assert_eq!(doc.element_by_id(root, "b"), Some(second));
    }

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
            NodeKind::Fragment => "#fragment".to_owned(),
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
    fn text_is_appended_to_the_last_text_node_in_place_or_by_copy() {
        let mut doc = Document::new();
        let p = doc.create_element("p", &[]).unwrap();
        doc.append_child(doc.root(), p).unwrap();
        doc.append_text(p, "Hel").unwrap();
        doc.append_text(p, "lo").unwrap(); // newest text in the buffer: grows in place
        assert_eq!(doc.children(p).count(), 1);
        let other = doc.create_text("unrelated").unwrap(); // now the first run is no longer last
        doc.append_text(p, ", world").unwrap();
        assert_eq!(doc.children(p).count(), 1);
        assert_eq!(doc.text_content(p), "Hello, world");
        assert_eq!(doc.kind(other).unwrap(), NodeKind::Text("unrelated"));

        let b = doc.create_element("b", &[]).unwrap();
        doc.append_child(p, b).unwrap();
        doc.append_text(p, "after").unwrap(); // last child is an element: a new text node
        doc.insert_text_before(b, "!").unwrap(); // merges into the text before <b>
        doc.insert_text_before(p, "before").unwrap(); // nothing to merge with: a new node
        assert_eq!(tags(&doc, doc.children(p)), ["'Hello, world!'", "b", "'after'"]);
        assert_eq!(tags(&doc, doc.children(doc.root())), ["'before'", "p"]);
        assert_eq!(
            doc.insert_text_before(doc.root(), "x"),
            Err(DomError::ReferenceNotAChild)
        );
    }

    #[test]
    fn missing_attributes_are_added_and_existing_ones_kept() {
        let mut doc = Document::new();
        let html = doc.create_element("html", &[("lang", "en")]).unwrap();
        let body = doc.create_element("body", &[("class", "a")]).unwrap();
        doc.add_attributes_if_missing(html, &[("lang", "fr"), ("dir", "ltr"), ("dir", "rtl")])
            .unwrap();
        assert_eq!(
            doc.attributes(html).collect::<Vec<_>>(),
            [("lang", "en"), ("dir", "ltr")]
        );
        assert_eq!(
            doc.attributes(body).collect::<Vec<_>>(),
            [("class", "a")],
            "a neighbour's run is untouched"
        );
        doc.add_attributes_if_missing(body, &[("id", "b")]).unwrap(); // the run at the end grows in place
        doc.add_attributes_if_missing(body, &[("id", "c"), ("class", "z")])
            .unwrap(); // nothing missing
        assert_eq!(doc.attributes(body).collect::<Vec<_>>(), [("class", "a"), ("id", "b")]);
        let text = doc.create_text("t").unwrap();
        doc.add_attributes_if_missing(text, &[("a", "b")]).unwrap(); // not an element: ignored
    }

    #[test]
    fn elements_carry_a_namespace_and_expose_their_links() {
        let mut doc = Document::new();
        let div = doc.create_element("div", &[]).unwrap();
        let svg = doc.create_element_ns(Namespace::Svg, "svg", &[]).unwrap();
        let text = doc.create_text("t").unwrap();
        doc.append_child(doc.root(), div).unwrap();
        doc.append_child(div, svg).unwrap();
        doc.append_child(div, text).unwrap();
        assert_eq!(doc.namespace(div), Some(Namespace::Html));
        assert_eq!(doc.namespace(svg), Some(Namespace::Svg));
        assert_eq!(doc.namespace(text), None);
        assert_eq!(doc.tag(svg), Some("svg"));
        assert_eq!(doc.tag(text), None);
        assert!(doc.is_element(div) && !doc.is_element(text));
        assert_eq!((doc.first_child(div), doc.last_child(div)), (Some(svg), Some(text)));
        assert_eq!((doc.next_sibling(svg), doc.prev_sibling(text)), (Some(text), Some(svg)));
        assert_eq!(doc.atom_name(doc.tag_atom(div).unwrap()), "div");
        assert_eq!(doc.node_id(div.get()), Some(div));
        assert_eq!(
            (doc.node_id(0), doc.node_id(1), doc.node_id(99)),
            (None, Some(doc.root()), None)
        );
        assert_eq!(doc.quirks_mode(), QuirksMode::NoQuirks);
        doc.set_quirks_mode(QuirksMode::Quirks);
        assert_eq!(doc.quirks_mode(), QuirksMode::Quirks);

        let section = doc.create_element("section", &[]).unwrap();
        doc.append_child(doc.root(), section).unwrap();
        doc.reparent_children(div, section).unwrap();
        assert_eq!(doc.children(div).count(), 0);
        assert_eq!(tags(&doc, doc.children(section)), ["svg", "'t'"]);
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

    #[test]
    fn attributes_can_be_set_replaced_and_removed() {
        let mut doc = Document::new();
        let a = doc.create_element("a", &[("href", "/x"), ("class", "one")]).unwrap();
        let b = doc.create_element("b", &[("id", "b")]).unwrap();
        doc.set_attribute(a, "href", "/y").unwrap();
        doc.set_attribute(a, "title", "T").unwrap();
        assert_eq!(
            doc.attributes(a).collect::<Vec<_>>(),
            [("href", "/y"), ("class", "one"), ("title", "T")]
        );
        assert_eq!(doc.attribute(b, "id"), Some("b"), "a neighbour's run is untouched");
        assert_eq!(doc.remove_attribute(a, "class"), Ok(true));
        assert_eq!(doc.remove_attribute(a, "class"), Ok(false));
        assert_eq!(doc.attributes(a).collect::<Vec<_>>(), [("href", "/y"), ("title", "T")]);
        doc.set_attribute(a, "class", "two").unwrap();
        assert_eq!(doc.attribute(a, "class"), Some("two"));
        assert_eq!(doc.attribute(b, "id"), Some("b"));
        let text = doc.create_text("t").unwrap();
        assert_eq!(doc.set_attribute(text, "x", "y"), Err(DomError::WrongKind));
        assert_eq!(doc.remove_attribute(text, "x"), Ok(false));
    }

    #[test]
    fn character_data_can_be_replaced() {
        let mut doc = Document::new();
        let text = doc.create_text("old").unwrap();
        let comment = doc.create_comment("c").unwrap();
        let element = doc.create_element("p", &[]).unwrap();
        doc.set_data(text, "new text").unwrap();
        doc.set_data(comment, "").unwrap();
        assert_eq!(
            (doc.data(text), doc.data(comment), doc.data(element)),
            (Some("new text"), Some(""), None)
        );
        assert_eq!(doc.kind(text), Ok(NodeKind::Text("new text")));
        assert_eq!(doc.set_data(element, "x"), Err(DomError::WrongKind));
    }

    #[test]
    fn fragments_hold_children_and_never_have_a_parent() {
        let mut doc = Document::new();
        let fragment = doc.create_fragment().unwrap();
        let p = doc.create_element("p", &[]).unwrap();
        let body = doc.create_element("body", &[]).unwrap();
        doc.append_child(doc.root(), body).unwrap();
        doc.append_child(fragment, p).unwrap();
        assert_eq!(doc.kind(fragment), Ok(NodeKind::Fragment));
        assert_eq!(doc.children(fragment).collect::<Vec<_>>(), [p]);
        assert!(!doc.is_connected(p) && doc.tree_root(p) == fragment);
        assert_eq!(doc.append_child(body, fragment), Err(DomError::DocumentAsChild));
        doc.reparent_children(fragment, body).unwrap();
        assert!(doc.is_connected(p) && doc.first_child(fragment).is_none());
    }

    #[test]
    fn a_deep_clone_copies_the_subtree_and_nothing_else() {
        let mut doc = Document::new();
        let ul = doc.create_element("ul", &[("class", "list")]).unwrap();
        let after = doc.create_element("p", &[]).unwrap();
        let parent = doc.create_element("div", &[]).unwrap();
        doc.append_child(parent, ul).unwrap();
        doc.append_child(parent, after).unwrap();
        for label in ["one", "two"] {
            let li = doc.create_element("li", &[("data-x", label)]).unwrap();
            let text = doc.create_text(label).unwrap();
            doc.append_child(li, text).unwrap();
            doc.append_child(ul, li).unwrap();
        }
        let shallow = doc.clone_node(ul, false).unwrap();
        assert_eq!((doc.tag(shallow), doc.first_child(shallow)), (Some("ul"), None));
        let copy = doc.clone_node(ul, true).unwrap();
        assert!(doc.parent(copy).is_none() && copy != ul);
        assert_eq!(doc.attribute(copy, "class"), Some("list"));
        assert_eq!(doc.text_content(copy), "onetwo");
        let items: Vec<NodeId> = doc.children(copy).collect();
        assert_eq!(items.len(), 2);
        assert_eq!(doc.attribute(items[1], "data-x"), Some("two"));
        // The copy owns its attributes: changing it leaves the original alone.
        doc.set_attribute(items[0], "data-x", "changed").unwrap();
        let originals: Vec<NodeId> = doc.children(ul).collect();
        assert_eq!(doc.attribute(originals[0], "data-x"), Some("one"));
        assert_eq!(
            doc.text_content(parent),
            "onetwo",
            "the sibling after the source was not copied"
        );
        assert_eq!(doc.clone_node(doc.root(), true), Err(DomError::DocumentAsChild));
    }

    #[test]
    fn a_subtree_can_be_copied_in_from_another_document() {
        let mut other = Document::new();
        let svg = other
            .create_element_ns(Namespace::Svg, "svg", &[("viewBox", "0 0 1 1")])
            .unwrap();
        let div = other.create_element("div", &[("id", "x")]).unwrap();
        other.append_child(other.root(), div).unwrap();
        other.append_child(div, svg).unwrap();
        let text = other.create_text("hi").unwrap();
        other.append_child(div, text).unwrap();
        let comment = other.create_comment("c").unwrap();
        other.append_child(div, comment).unwrap();

        let mut doc = Document::new();
        let padding = doc.create_element("p", &[]).unwrap();
        let copy = doc.import_subtree(&other, div).unwrap();
        assert!(copy != padding && doc.parent(copy).is_none());
        assert_eq!((doc.tag(copy), doc.attribute(copy, "id")), (Some("div"), Some("x")));
        let children: Vec<NodeId> = doc.children(copy).collect();
        assert_eq!(doc.namespace(children[0]), Some(Namespace::Svg));
        assert_eq!(doc.attribute(children[0], "viewBox"), Some("0 0 1 1"));
        assert_eq!(doc.kind(children[1]), Ok(NodeKind::Text("hi")));
        assert_eq!(doc.kind(children[2]), Ok(NodeKind::Comment("c")));
        // The other document's root comes in as a fragment holding its children.
        let whole = doc.import_subtree(&other, other.root()).unwrap();
        assert_eq!(doc.kind(whole), Ok(NodeKind::Fragment));
        assert_eq!(doc.text_content(whole), "hi");
    }
}
