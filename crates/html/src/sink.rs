//! The tree sink: html5ever's tree builder calls these methods, and each one
//! is a few arena operations.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{ns, Attribute, LocalName, Namespace, QualName};
use perceo_dom::{Document, DomError, NodeId};

use crate::HtmlError;

/// An element's expanded name, as the tree builder wants to see it.
///
/// It owns its two atoms (clones of interned strings: a copy for every
/// standard name, a reference count for the rest), so it borrows nothing from
/// the sink and the tree builder may hold it across other sink calls.
#[derive(Debug)]
pub(crate) struct Name {
    ns: Namespace,
    local: LocalName,
}

impl ElemName for Name {
    fn ns(&self) -> &Namespace {
        &self.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.local
    }
}

/// Builds an [`perceo_dom::Document`] from tree-builder callbacks.
pub(crate) struct ArenaSink {
    document: RefCell<Document>,
    /// html5ever's atom for each of the document's own atoms that names an
    /// element, indexed by `perceo_dom::Atom::index`. The tree builder asks for
    /// element names constantly; this answers without hashing a string.
    local_names: RefCell<Vec<Option<LocalName>>>,
    /// The first arena limit hit, if any. A sink method cannot fail, so the
    /// parse runs on (dropping what no longer fits) and `finish` reports it.
    error: Cell<Option<DomError>>,
    /// Depth of each node below the document node, indexed like the arena.
    depths: RefCell<Vec<u16>>,
    /// Counts element-name lookups, the tree builder's unit of work: shared
    /// with the driver, which stops feeding input when a page is too costly.
    work: Rc<Cell<u64>>,
}

/// Nodes nested deeper than this are attached as siblings of their would-be
/// parent instead (text excepted), as browsers do (Chrome and Firefox cap the tree
/// at 512 levels). It keeps every later walk up the ancestors short. Subtrees
/// the parser moves afterwards (misnested formatting) can exceed it slightly.
pub(crate) const MAX_DEPTH: u16 = 512;

impl ArenaSink {
    pub(crate) fn new(work: Rc<Cell<u64>>) -> Self {
        Self {
            document: RefCell::new(Document::new()),
            local_names: RefCell::new(Vec::new()),
            error: Cell::new(None),
            depths: RefCell::new(vec![0]),
            work,
        }
    }

    fn depth(&self, id: NodeId) -> u16 {
        let index = id.get() as usize - 1;
        self.depths.borrow().get(index).copied().unwrap_or(0)
    }

    fn set_depth(&self, id: NodeId, depth: u16) {
        let index = id.get() as usize - 1;
        let mut depths = self.depths.borrow_mut();
        if depths.len() <= index {
            depths.resize(index + 1, 0);
        }
        depths[index] = depth;
    }

    /// Where a child meant for `parent` really goes: `parent`, or its own
    /// parent when `parent` already sits at the depth cap.
    fn capped_parent(&self, parent: NodeId) -> NodeId {
        if self.depth(parent) < MAX_DEPTH {
            return parent;
        }
        self.document.borrow().parent(parent).unwrap_or(parent)
    }

    fn check(&self, outcome: Result<(), DomError>) {
        if let Err(err) = outcome {
            self.note(err);
        }
    }

    fn note(&self, err: DomError) {
        if self.error.get().is_none() {
            self.error.set(Some(err));
        }
    }

    /// A node to hand back when one could not be created: the parse must go
    /// on, and the document node always exists.
    fn placeholder(&self, err: DomError) -> NodeId {
        self.note(err);
        self.document.borrow().root()
    }
}

fn dom_namespace(ns: &Namespace) -> perceo_dom::Namespace {
    if *ns == ns!(html) {
        perceo_dom::Namespace::Html
    } else if *ns == ns!(svg) {
        perceo_dom::Namespace::Svg
    } else if *ns == ns!(mathml) {
        perceo_dom::Namespace::MathMl
    } else {
        perceo_dom::Namespace::Other
    }
}

fn html5ever_namespace(ns: perceo_dom::Namespace) -> Namespace {
    match ns {
        perceo_dom::Namespace::Html => ns!(html),
        perceo_dom::Namespace::Svg => ns!(svg),
        perceo_dom::Namespace::MathMl => ns!(mathml),
        perceo_dom::Namespace::Other => ns!(),
    }
}

/// An attribute's name as stored in the arena: `prefix:local` for the few
/// namespaced attributes of foreign content (`xlink:href`), else the local name.
fn attribute_name(name: &QualName) -> Cow<'_, str> {
    match &name.prefix {
        Some(prefix) if !prefix.is_empty() => Cow::Owned(format!("{prefix}:{}", name.local)),
        _ => Cow::Borrowed(&name.local),
    }
}

fn attribute_pairs(attrs: &[Attribute]) -> Vec<(Cow<'_, str>, &str)> {
    attrs
        .iter()
        .map(|attr| (attribute_name(&attr.name), &*attr.value))
        .collect()
}

impl TreeSink for ArenaSink {
    type Handle = NodeId;
    type Output = Result<Document, HtmlError>;
    type ElemName<'a> = Name;

    fn finish(self) -> Self::Output {
        match self.error.get() {
            Some(err) => Err(HtmlError::Dom(err)),
            None => Ok(self.document.into_inner()),
        }
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {
        // Parse errors are recovered from, as in a browser; nobody reads them.
    }

    fn get_document(&self) -> NodeId {
        self.document.borrow().root()
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Name {
        self.work.set(self.work.get() + 1);
        let document = self.document.borrow();
        let local = document
            .tag_atom(*target)
            .and_then(|atom| self.local_names.borrow().get(atom.index()).cloned().flatten());
        Name {
            ns: html5ever_namespace(document.namespace(*target).unwrap_or(perceo_dom::Namespace::Other)),
            // Only elements are ever asked about; anything else gets the empty name.
            local: local.unwrap_or_default(),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _flags: ElementFlags) -> NodeId {
        let pairs = attribute_pairs(&attrs);
        let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(attr, value)| (&**attr, *value)).collect();
        let mut document = self.document.borrow_mut();
        match document.create_element_ns(dom_namespace(&name.ns), &name.local, &borrowed) {
            Ok(id) => {
                if let Some(atom) = document.tag_atom(id) {
                    let mut local_names = self.local_names.borrow_mut();
                    if local_names.len() <= atom.index() {
                        local_names.resize(atom.index() + 1, None);
                    }
                    local_names[atom.index()].get_or_insert(name.local);
                }
                id
            }
            Err(err) => {
                drop(document);
                self.placeholder(err)
            }
        }
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        let created = self.document.borrow_mut().create_comment(&text);
        created.unwrap_or_else(|err| self.placeholder(err))
    }

    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> NodeId {
        // The HTML parser turns `<?...>` into a comment itself; this is only
        // reachable from an XML parser, and a comment is the closest node we have.
        self.create_comment(data)
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        let outcome = match child {
            NodeOrText::AppendNode(node) => {
                let parent = self.capped_parent(*parent);
                self.set_depth(node, self.depth(parent) + 1);
                self.document.borrow_mut().append_child(parent, node)
            }
            // Text never deepens the element tree, so it stays where it belongs.
            NodeOrText::AppendText(text) => self.document.borrow_mut().append_text(*parent, &text),
        };
        self.check(outcome);
    }

    fn append_based_on_parent_node(&self, element: &NodeId, prev_element: &NodeId, child: NodeOrText<NodeId>) {
        let has_parent = self.document.borrow().parent(*element).is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {
        // Not stored: all that the rest of the engine needs is the quirks mode.
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        // Template content is kept under the template element (see the crate docs).
        *target
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.document.borrow_mut().set_quirks_mode(match mode {
            QuirksMode::Quirks => perceo_dom::QuirksMode::Quirks,
            QuirksMode::LimitedQuirks => perceo_dom::QuirksMode::LimitedQuirks,
            QuirksMode::NoQuirks => perceo_dom::QuirksMode::NoQuirks,
        });
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let outcome = match new_node {
            NodeOrText::AppendNode(node) => {
                self.set_depth(node, self.depth(*sibling));
                let mut document = self.document.borrow_mut();
                match document.parent(*sibling) {
                    Some(parent) => document.insert_before(parent, node, Some(*sibling)),
                    None => Err(DomError::ReferenceNotAChild),
                }
            }
            NodeOrText::AppendText(text) => self.document.borrow_mut().insert_text_before(*sibling, &text),
        };
        self.check(outcome);
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        let pairs = attribute_pairs(&attrs);
        let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(attr, value)| (&**attr, *value)).collect();
        let outcome = self.document.borrow_mut().add_attributes_if_missing(*target, &borrowed);
        self.check(outcome);
    }

    fn remove_from_parent(&self, target: &NodeId) {
        let outcome = self.document.borrow_mut().detach(*target);
        self.check(outcome);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let outcome = self.document.borrow_mut().reparent_children(*node, *new_parent);
        self.check(outcome);
    }
}
