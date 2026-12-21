//! One walk over the document that sorts everything on the page into what the
//! levels print: landmarks, interactive elements, text blocks, and the text a
//! human would not see.

use std::collections::{HashMap, HashSet};

use perceo_css::{HiddenReason, Visibility};
use perceo_dom::{Document, Namespace, NodeId, NodeKind};
use url::Url;

use crate::text::{collapsed, is_invisible, push_collapsed, quoted, smuggled_ascii, truncated};

/// Accessible names are cut at this many characters. A name can come from
/// markup no human sees (`aria-label`, `alt`), so it must not be a channel
/// for paragraphs of text.
const MAX_NAME_CHARS: usize = 80;
const MAX_LABEL_CHARS: usize = 60;
const MAX_VALUE_CHARS: usize = 40;
const MAX_TARGET_CHARS: usize = 100;

/// A region of the page: `main`, `nav`, a form, or the page itself for
/// everything outside any region.
#[derive(Debug)]
pub(crate) struct Landmark {
    pub(crate) id: NodeId,
    pub(crate) role: &'static str,
    pub(crate) prefix: char,
    /// A quoted name, or for a form its method and action; may be empty.
    pub(crate) label: String,
    pub(crate) links: usize,
    pub(crate) fields: usize,
    pub(crate) buttons: usize,
    pub(crate) words: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemClass {
    Link,
    Field,
    Button,
}

/// An element an agent can act on.
#[derive(Debug)]
pub(crate) struct Item {
    pub(crate) id: NodeId,
    /// Position among items and blocks together, in document order.
    pub(crate) order: u32,
    pub(crate) landmark: usize,
    /// Indexes into [`Page::groups`], outermost first.
    pub(crate) groups: Vec<usize>,
    pub(crate) class: ItemClass,
    /// The line without its reference: kind, quoted name, state, constraints.
    pub(crate) line: String,
    /// The accessible name, as printed (cut, unquoted).
    pub(crate) name: String,
    /// For a link: where it goes, resolved, without a fragment unless the
    /// fragment is all that distinguishes it from this page. Two links of one
    /// region with the same destination are one choice for an agent.
    pub(crate) destination: Option<String>,
}

/// A run of readable text: a paragraph, a heading, a list item, a table row.
#[derive(Debug)]
pub(crate) struct Block {
    pub(crate) landmark: usize,
    /// Position among items and blocks together, in document order.
    pub(crate) order: u32,
    /// The element the block's first text sits in.
    pub(crate) anchor: NodeId,
    pub(crate) is_heading: bool,
    /// For text in a definition (`dd`): the index in [`Page::blocks`] of the
    /// term (`dt`) it defines.
    pub(crate) term: Option<usize>,
    pub(crate) text: String,
}

/// Text that is in the page but not in front of a human.
#[derive(Debug)]
pub(crate) struct HiddenRun {
    pub(crate) anchor: NodeId,
    pub(crate) reason: &'static str,
    pub(crate) text: String,
}

#[derive(Debug, Default)]
pub(crate) struct Page {
    pub(crate) title: String,
    pub(crate) landmarks: Vec<Landmark>,
    pub(crate) groups: Vec<String>,
    pub(crate) items: Vec<Item>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) hidden: Vec<HiddenRun>,
}

/// Elements that start and end a block of text.
fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "caption"
            | "center"
            | "dd"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "legend"
            | "li"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "search"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "tfoot"
            | "thead"
            | "tr"
            | "ul"
    )
}

/// Elements whose content is not page text: a control's own value or options
/// (reported with the control), or a fallback shown only when embedding fails.
fn holds_no_page_text(tag: &str) -> bool {
    matches!(
        tag,
        "select"
            | "textarea"
            | "iframe"
            | "canvas"
            | "video"
            | "audio"
            | "object"
            | "embed"
            | "map"
            | "progress"
            | "meter"
    )
}

fn heading_level(tag: &str) -> Option<u8> {
    match tag.as_bytes() {
        [b'h', level @ b'1'..=b'6'] => Some(level - b'0'),
        _ => None,
    }
}

/// An open `dl`.
struct DefinitionList {
    list: NodeId,
    term: Option<usize>,
    /// The open `dt` or `dd` of this list.
    open_term: Option<NodeId>,
    open_definition: Option<NodeId>,
}

struct Analyser<'a> {
    document: &'a Document,
    visibility: &'a dyn Visibility,
    base: Option<Url>,
    page_host: Option<String>,
    ids: HashMap<&'a str, NodeId>,
    labels_for: HashMap<&'a str, NodeId>,
    page: Page,

    landmark_stack: Vec<usize>,
    group_stack: Vec<(NodeId, usize)>,
    /// Set while inside an element whose content is skipped.
    skipping: Option<NodeId>,

    block: String,
    /// The element holding the first visible text of the open block.
    block_anchor: Option<NodeId>,
    block_is_preformatted: bool,
    heading: Option<(NodeId, u8)>,
    /// Open lists: the element, and the next number for an ordered one.
    lists: Vec<(NodeId, Option<i64>)>,
    item_marker: Option<String>,
    quotes: Vec<NodeId>,
    /// Open definition lists: the element, the block of its latest term, and
    /// the definition being read, if one is.
    definitions: Vec<DefinitionList>,
    preformatted: Option<NodeId>,
    /// A link or button boundary was crossed since the last text.
    at_boundary: bool,
    /// The hidden run that more hidden text may join: its index, reason and
    /// element. Text joins it if it is hidden for the same reason inside that element.
    open_hidden: Option<(usize, &'static str, NodeId)>,
    alts_used_as_names: HashSet<NodeId>,
    /// The next [`Item::order`] or [`Block::order`].
    next_order: u32,
}

/// Analyses the subtree at `root` (the document node for a whole page).
pub(crate) fn analyse(document: &Document, visibility: &dyn Visibility, url: Option<&Url>, root: NodeId) -> Page {
    let mut ids = HashMap::new();
    let mut labels_for = HashMap::new();
    let mut title = None;
    let mut base_href = None;
    let mut body = None;
    for id in document.descendants(document.root()) {
        if document.namespace(id) != Some(Namespace::Html) {
            continue;
        }
        if let Some(value) = document.attribute(id, "id") {
            ids.entry(value).or_insert(id);
        }
        match document.tag(id) {
            Some("label") => {
                if let Some(target) = document.attribute(id, "for") {
                    labels_for.entry(target).or_insert(id);
                }
            }
            Some("title") if title.is_none() => title = Some(collapsed(&document.text_content(id))),
            Some("base") if base_href.is_none() => base_href = document.attribute(id, "href"),
            Some("body") if body.is_none() => body = Some(id),
            _ => {}
        }
    }
    let base = url.map(|url| {
        base_href
            .and_then(|href| url.join(href).ok())
            .unwrap_or_else(|| url.clone())
    });
    let page_anchor = if root == document.root() {
        body.unwrap_or(root)
    } else {
        root
    };

    let mut analyser = Analyser {
        document,
        visibility,
        page_host: url.and_then(|url| url.host_str().map(str::to_ascii_lowercase)),
        base,
        ids,
        labels_for,
        page: Page {
            title: title.unwrap_or_default(),
            landmarks: vec![Landmark {
                id: page_anchor,
                role: "page",
                prefix: 'p',
                label: String::new(),
                links: 0,
                fields: 0,
                buttons: 0,
                words: 0,
            }],
            ..Page::default()
        },
        landmark_stack: vec![0],
        group_stack: Vec::new(),
        skipping: None,
        block: String::new(),
        block_anchor: None,
        block_is_preformatted: false,
        heading: None,
        lists: Vec::new(),
        item_marker: None,
        quotes: Vec::new(),
        definitions: Vec::new(),
        preformatted: None,
        at_boundary: false,
        open_hidden: None,
        alts_used_as_names: HashSet::new(),
        next_order: 0,
    };
    analyser.walk(root);
    analyser.flush_block();
    analyser.page
}

impl<'a> Analyser<'a> {
    /// Visits every node at or below `root` in document order, entering and
    /// leaving elements, without recursion.
    fn walk(&mut self, root: NodeId) {
        let document = self.document;
        let mut node = root;
        self.enter(node);
        loop {
            if let Some(child) = document.first_child(node) {
                node = child;
                self.enter(node);
                continue;
            }
            loop {
                self.leave(node);
                if node == root {
                    return;
                }
                if let Some(sibling) = document.next_sibling(node) {
                    node = sibling;
                    self.enter(node);
                    break;
                }
                match document.parent(node) {
                    Some(parent) => node = parent,
                    None => return,
                }
            }
        }
    }

    fn enter(&mut self, id: NodeId) {
        match self.document.kind(id) {
            Ok(NodeKind::Element(tag)) => self.enter_element(id, tag),
            Ok(NodeKind::Text(text)) => self.text(id, text),
            Ok(NodeKind::Comment(text)) => {
                let text = collapsed(text);
                if !text.is_empty() {
                    let anchor = self.document.parent(id).unwrap_or(id);
                    self.page.hidden.push(HiddenRun {
                        anchor,
                        reason: "comment",
                        text,
                    });
                    self.open_hidden = None;
                }
            }
            Ok(NodeKind::Document | NodeKind::Fragment) | Err(_) => {}
        }
    }

    fn take_order(&mut self) -> u32 {
        let order = self.next_order;
        self.next_order += 1;
        order
    }

    fn hidden(&self, element: NodeId) -> Option<HiddenReason> {
        self.visibility.hidden(element)
    }

    fn current_landmark(&mut self) -> &mut Landmark {
        let index = self.landmark_stack.last().copied().unwrap_or(0);
        &mut self.page.landmarks[index]
    }

    fn enter_element(&mut self, id: NodeId, tag: &'a str) {
        if self.skipping.is_some() {
            return;
        }
        let document = self.document;
        let verdict = self.hidden(id);
        if verdict == Some(HiddenReason::NotRendered) {
            self.skipping = Some(id);
            return;
        }
        if document.namespace(id) != Some(Namespace::Html) {
            // In SVG, <title> and <desc> are tooltips and descriptions, not drawn text.
            let undrawn = document.namespace(id) == Some(Namespace::Svg)
                && matches!(tag, "title" | "desc" | "defs" | "metadata" | "style" | "script");
            if undrawn {
                self.skipping = Some(id);
            }
            return;
        }
        let visible = verdict.is_none();

        if tag == "img" {
            self.image(id);
            return;
        }
        if is_block(tag) {
            self.flush_block();
        }
        match tag {
            "br" if !self.block.is_empty() => self.block.push('\n'),
            "ul" | "menu" => self.lists.push((id, None)),
            "ol" => {
                let start = document
                    .attribute(id, "start")
                    .and_then(|value| value.trim().parse().ok());
                self.lists.push((id, Some(start.unwrap_or(1))));
            }
            "li" => {
                let indent = " ".repeat(self.lists.len().saturating_sub(1));
                let marker = match self.lists.last_mut() {
                    Some((_, Some(number))) => {
                        let marker = format!("{indent}{number}. ");
                        *number += 1;
                        marker
                    }
                    _ => format!("{indent}- "),
                };
                self.item_marker = Some(marker);
            }
            "dl" => self.definitions.push(DefinitionList {
                list: id,
                term: None,
                open_term: None,
                open_definition: None,
            }),
            "dt" => {
                if let Some(list) = self.definitions.last_mut() {
                    list.open_term = Some(id);
                }
            }
            "dd" => {
                if let Some(list) = self.definitions.last_mut() {
                    list.open_definition = Some(id);
                }
            }
            "blockquote" => self.quotes.push(id),
            "pre" if self.preformatted.is_none() => self.preformatted = Some(id),
            "td" | "th" if !self.block.is_empty() => {
                self.block.truncate(self.block.trim_end().len());
                self.block.push_str(" | ");
            }
            "a" | "button" | "label" | "summary" => self.at_boundary = true,
            _ => {}
        }
        if let Some(level) = heading_level(tag) {
            if self.heading.is_none() {
                self.heading = Some((id, level));
            }
        }

        if visible {
            if let Some((role, prefix)) = self.landmark_role(id, tag) {
                let label = self.landmark_label(id, role);
                self.landmark_stack.push(self.page.landmarks.len());
                self.page.landmarks.push(Landmark {
                    id,
                    role,
                    prefix,
                    label,
                    links: 0,
                    fields: 0,
                    buttons: 0,
                    words: 0,
                });
            }
            if let Some(label) = self.group_label(id, tag) {
                self.group_stack.push((id, self.page.groups.len()));
                self.page.groups.push(label);
            }
            if let Some((class, kind)) = self.classify(id, tag) {
                let (line, name) = self.describe(id, tag, class, kind);
                let destination = (class == ItemClass::Link).then(|| self.link_destination(id)).flatten();
                let landmark = self.landmark_stack.last().copied().unwrap_or(0);
                let counts = &mut self.page.landmarks[landmark];
                match class {
                    ItemClass::Link => counts.links += 1,
                    ItemClass::Field => counts.fields += 1,
                    ItemClass::Button => counts.buttons += 1,
                }
                let order = self.take_order();
                self.page.items.push(Item {
                    id,
                    order,
                    landmark,
                    groups: self.group_stack.iter().map(|(_, group)| *group).collect(),
                    class,
                    line,
                    name,
                    destination,
                });
            }
        }
        if holds_no_page_text(tag) {
            self.skipping = Some(id);
        }
    }

    fn leave(&mut self, id: NodeId) {
        if self.skipping == Some(id) {
            self.skipping = None;
            return;
        }
        if self.skipping.is_some() {
            return;
        }
        let Some(tag) = self.document.tag(id) else {
            return;
        };
        if self.document.namespace(id) != Some(Namespace::Html) {
            return;
        }
        if is_block(tag) {
            self.flush_block();
        }
        if matches!(tag, "a" | "button" | "label" | "summary") {
            self.at_boundary = true;
        }
        if self.heading.is_some_and(|(open, _)| open == id) {
            self.heading = None;
        }
        if tag == "li" {
            // An item with no visible text must not lend its marker to what follows.
            self.item_marker = None;
        }
        if self.lists.last().is_some_and(|(open, _)| *open == id) {
            self.lists.pop();
        }
        if self.quotes.last() == Some(&id) {
            self.quotes.pop();
        }
        if let Some(list) = self.definitions.last_mut() {
            if list.open_term == Some(id) {
                list.open_term = None;
            }
            if list.open_definition == Some(id) {
                list.open_definition = None;
            }
            if list.list == id {
                self.definitions.pop();
            }
        }
        if self.preformatted == Some(id) {
            self.preformatted = None;
        }
        if self.group_stack.last().is_some_and(|(open, _)| *open == id) {
            self.group_stack.pop();
        }
        if self.landmark_stack.len() > 1 && self.current_landmark().id == id {
            self.landmark_stack.pop();
        }
    }

    fn text(&mut self, id: NodeId, text: &str) {
        if self.skipping.is_some() {
            return;
        }
        let parent = self
            .document
            .parent(id)
            .filter(|parent| self.document.is_element(*parent));
        match parent.and_then(|parent| self.hidden(parent)) {
            Some(HiddenReason::NotRendered) => {}
            Some(reason) => self.hidden_text(parent.unwrap_or(id), reason.as_str(), text),
            None => self.visible_text(parent.unwrap_or(id), text),
        }
    }

    fn visible_text(&mut self, anchor: NodeId, text: &str) {
        if let Some(smuggled) = smuggled_ascii(text) {
            // Invisible characters that spell ASCII: a message for the model only.
            self.page.hidden.push(HiddenRun {
                anchor,
                reason: "unicode-tags",
                text: collapsed(&smuggled),
            });
        }
        if self.preformatted.is_some() {
            self.block.extend(text.chars().filter(|c| !is_invisible(*c)));
            self.block_is_preformatted = true;
        } else {
            let first = text.chars().find(|c| !is_invisible(*c));
            let joins_words = self.at_boundary
                && first.is_some_and(char::is_alphanumeric)
                && self.block.chars().next_back().is_some_and(char::is_alphanumeric);
            if joins_words {
                // Adjacent links or buttons with no space in the markup are
                // separate things on screen (margins, flex gaps), not one word.
                self.block.push(' ');
            }
            push_collapsed(&mut self.block, text);
        }
        if text.chars().any(|c| !c.is_whitespace() && !is_invisible(c)) {
            self.at_boundary = false;
            self.open_hidden = None;
            self.block_anchor.get_or_insert(anchor);
        }
    }

    fn hidden_text(&mut self, anchor: NodeId, reason: &'static str, text: &str) {
        let text = collapsed(text);
        if text.is_empty() {
            return;
        }
        match self.open_hidden {
            Some((run, open_reason, open_anchor)) if open_reason == reason && self.is_within(anchor, open_anchor) => {
                let run = &mut self.page.hidden[run].text;
                run.push(' ');
                run.push_str(&text);
            }
            _ => {
                self.open_hidden = Some((self.page.hidden.len(), reason, anchor));
                self.page.hidden.push(HiddenRun { anchor, reason, text });
            }
        }
    }

    /// True if `node` is `ancestor` or below it.
    fn is_within(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut cursor = Some(node);
        while let Some(current) = cursor {
            if current == ancestor {
                return true;
            }
            cursor = self.document.parent(current);
        }
        false
    }

    /// An image is never loaded, and where it is, its `alt` is not shown: the
    /// text is reported as hidden unless it already served as a link's name.
    fn image(&mut self, id: NodeId) {
        let alt = collapsed(self.document.attribute(id, "alt").unwrap_or(""));
        if alt.is_empty() || self.alts_used_as_names.contains(&id) {
            return;
        }
        self.page.hidden.push(HiddenRun {
            anchor: id,
            reason: "alt",
            text: alt,
        });
        self.open_hidden = None;
    }

    fn flush_block(&mut self) {
        let preformatted = std::mem::take(&mut self.block_is_preformatted);
        let anchor = self.block_anchor.take();
        let text = if preformatted {
            self.block.trim_matches('\n').trim_end()
        } else {
            self.block.trim()
        };
        if text.is_empty() {
            self.block.clear();
            return;
        }
        let mut line = String::with_capacity(text.len() + 8);
        for _ in &self.quotes {
            line.push_str("> ");
        }
        let heading = self.heading.map(|(_, level)| level);
        let anchor = self
            .heading
            .map(|(element, _)| element)
            .or(anchor)
            .unwrap_or(self.page.landmarks[self.landmark_stack.last().copied().unwrap_or(0)].id);
        if let Some(level) = heading {
            for _ in 0..level {
                line.push('#');
            }
            line.push(' ');
        } else if let Some(marker) = self.item_marker.take() {
            line.push_str(&marker);
        }
        line.push_str(text);

        let words = text.split_whitespace().count();
        let label_candidate = heading
            .filter(|level| *level <= 3)
            .map(|_| truncated(text, MAX_LABEL_CHARS));
        let landmark_index = self.landmark_stack.last().copied().unwrap_or(0);
        let landmark = self.current_landmark();
        landmark.words += words;
        if let (Some(label), true, true) = (label_candidate, landmark.label.is_empty(), landmark.role != "form") {
            landmark.label = quoted(&label);
        }
        let order = self.take_order();
        let this_block = self.page.blocks.len();
        let mut term = None;
        if let Some(list) = self.definitions.last_mut() {
            if list.open_term.is_some() {
                list.term = Some(this_block);
            } else if list.open_definition.is_some() {
                term = list.term;
            }
        }
        self.page.blocks.push(Block {
            landmark: landmark_index,
            order,
            anchor,
            is_heading: heading.is_some(),
            term,
            text: line,
        });
        self.block.clear();
    }

    fn attribute(&self, id: NodeId, name: &str) -> Option<&'a str> {
        self.document.attribute(id, name)
    }

    /// The first token of the `role` attribute, lower-cased.
    fn role(&self, id: NodeId) -> Option<String> {
        self.attribute(id, "role")?
            .split_ascii_whitespace()
            .next()
            .map(str::to_ascii_lowercase)
    }

    fn has_ancestor(&self, id: NodeId, tags: &[&str]) -> bool {
        let mut cursor = self.document.parent(id);
        while let Some(ancestor) = cursor {
            if self.document.tag(ancestor).is_some_and(|tag| tags.contains(&tag)) {
                return true;
            }
            cursor = self.document.parent(ancestor);
        }
        false
    }

    fn is_labelled(&self, id: NodeId) -> bool {
        self.attribute(id, "aria-label")
            .is_some_and(|label| !label.trim().is_empty())
            || self.attribute(id, "aria-labelledby").is_some()
    }

    fn landmark_role(&self, id: NodeId, tag: &str) -> Option<(&'static str, char)> {
        if let Some(role) = self.role(id) {
            match role.as_str() {
                "main" => return Some(("main", 'm')),
                "navigation" => return Some(("nav", 'n')),
                "form" => return Some(("form", 'f')),
                "banner" => return Some(("header", 'r')),
                "contentinfo" => return Some(("footer", 'r')),
                "complementary" => return Some(("aside", 'r')),
                "search" => return Some(("search", 'r')),
                "dialog" | "alertdialog" => return Some(("dialog", 'r')),
                "region" if self.is_labelled(id) => return Some(("region", 'r')),
                "presentation" | "none" => return None,
                _ => {}
            }
        }
        const SECTIONING: [&str; 5] = ["article", "aside", "main", "nav", "section"];
        match tag {
            "main" => Some(("main", 'm')),
            "nav" => Some(("nav", 'n')),
            "form" => Some(("form", 'f')),
            "aside" => Some(("aside", 'r')),
            "search" => Some(("search", 'r')),
            "dialog" => Some(("dialog", 'r')),
            // A header or footer is the page's only at the top level; inside
            // an article it is that article's.
            "header" if !self.has_ancestor(id, &SECTIONING) => Some(("header", 'r')),
            "footer" if !self.has_ancestor(id, &SECTIONING) => Some(("footer", 'r')),
            "section" | "article" if self.is_labelled(id) => Some(("region", 'r')),
            _ => None,
        }
    }

    fn landmark_label(&mut self, id: NodeId, role: &str) -> String {
        if role == "form" && self.document.tag(id) == Some("form") {
            let method = self
                .attribute(id, "method")
                .unwrap_or("get")
                .trim()
                .to_ascii_uppercase();
            let method = if matches!(method.as_str(), "POST" | "DIALOG") {
                method
            } else {
                String::from("GET")
            };
            let action = truncated(self.attribute(id, "action").unwrap_or("").trim(), MAX_LABEL_CHARS);
            return if action.is_empty() {
                method
            } else {
                format!("{method} {action}")
            };
        }
        let label = self.aria_name(id);
        if label.is_empty() {
            String::new()
        } else {
            quoted(&truncated(&label, MAX_LABEL_CHARS))
        }
    }

    /// The name given by `aria-label` or `aria-labelledby`, if any.
    fn aria_name(&self, id: NodeId) -> String {
        if let Some(label) = self
            .attribute(id, "aria-label")
            .map(collapsed)
            .filter(|label| !label.is_empty())
        {
            return label;
        }
        let Some(references) = self.attribute(id, "aria-labelledby") else {
            return String::new();
        };
        let parts: Vec<String> = references
            .split_ascii_whitespace()
            .filter_map(|reference| self.ids.get(reference))
            .map(|target| self.visible_text_of(*target))
            .filter(|part| !part.is_empty())
            .collect();
        parts.join(" ")
    }

    /// The text a human sees inside `root`, collapsed. Stops once it is
    /// longer than any name that will be printed.
    fn visible_text_of(&self, root: NodeId) -> String {
        let document = self.document;
        let mut out = String::new();
        for id in document.descendants(root) {
            if let Ok(NodeKind::Text(text)) = document.kind(id) {
                let shown = document
                    .parent(id)
                    .is_none_or(|parent| !document.is_element(parent) || self.hidden(parent).is_none());
                if shown {
                    push_collapsed(&mut out, text);
                    if out.len() > 4 * MAX_NAME_CHARS {
                        break;
                    }
                }
            }
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// The text inside `root` that is hidden only by a clipping box of 1 px or
    /// less (the screen-reader-only idiom), outside any `aria-hidden` subtree,
    /// collapsed. Never text hidden in any other way.
    fn screen_reader_only_text_of(&self, root: NodeId) -> String {
        let document = self.document;
        let mut out = String::new();
        for id in document.descendants(root) {
            let Ok(NodeKind::Text(text)) = document.kind(id) else {
                continue;
            };
            let Some(parent) = document.parent(id).filter(|parent| document.is_element(*parent)) else {
                continue;
            };
            if self.hidden(parent) == Some(HiddenReason::Clipped)
                && self.visibility.clipped_by_tiny_box(parent)
                && !self.aria_hidden_up_to(parent, root)
            {
                push_collapsed(&mut out, text);
                if out.len() > 4 * MAX_NAME_CHARS {
                    break;
                }
            }
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// True if `node` or an ancestor of it, up to and including `root`, has `aria-hidden="true"`.
    fn aria_hidden_up_to(&self, node: NodeId, root: NodeId) -> bool {
        let mut cursor = Some(node);
        while let Some(current) = cursor {
            if self
                .attribute(current, "aria-hidden")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
            {
                return true;
            }
            if current == root {
                return false;
            }
            cursor = self.document.parent(current);
        }
        false
    }

    fn group_label(&self, id: NodeId, tag: &str) -> Option<String> {
        let label = if tag == "fieldset" {
            let legend = self
                .document
                .children(id)
                .find(|child| self.document.tag(*child) == Some("legend"));
            match self.aria_name(id) {
                name if !name.is_empty() => name,
                _ => legend.map(|legend| self.visible_text_of(legend)).unwrap_or_default(),
            }
        } else if matches!(self.role(id).as_deref(), Some("group" | "radiogroup")) {
            self.aria_name(id)
        } else {
            return None;
        };
        (!label.is_empty()).then(|| truncated(&label, MAX_LABEL_CHARS))
    }

    /// What kind of thing an agent can do with this element, if anything.
    fn classify(&self, id: NodeId, tag: &str) -> Option<(ItemClass, &'static str)> {
        use ItemClass::{Button, Field, Link};
        if let Some(role) = self.role(id) {
            match role.as_str() {
                "button" | "tab" | "menuitem" | "option" | "treeitem" => return Some((Button, "button")),
                "link" => return Some((Link, "link")),
                "checkbox" | "switch" | "menuitemcheckbox" => return Some((Field, "check")),
                "radio" | "menuitemradio" => return Some((Field, "radio")),
                "textbox" => return Some((Field, "text")),
                "searchbox" => return Some((Field, "search")),
                "combobox" | "listbox" => return Some((Field, "select")),
                "slider" | "spinbutton" => return Some((Field, "range")),
                _ => {}
            }
        }
        match tag {
            "a" if self.attribute(id, "href").is_some() => Some((Link, "link")),
            "button" => Some((Button, "button")),
            "summary" => Some((Button, "button")),
            "select" => Some((Field, "select")),
            "textarea" => Some((Field, "textarea")),
            "input" => {
                let input_type = self.attribute(id, "type").unwrap_or("text").trim().to_ascii_lowercase();
                Some(match input_type.as_str() {
                    "hidden" => return None,
                    "submit" | "button" | "reset" | "image" => (Button, "button"),
                    "checkbox" => (Field, "check"),
                    "radio" => (Field, "radio"),
                    "email" => (Field, "email"),
                    "tel" => (Field, "tel"),
                    "password" => (Field, "password"),
                    "search" => (Field, "search"),
                    "number" => (Field, "number"),
                    "date" | "datetime-local" | "month" | "week" => (Field, "date"),
                    "time" => (Field, "time"),
                    "file" => (Field, "file"),
                    "range" => (Field, "range"),
                    "url" => (Field, "url"),
                    "color" => (Field, "color"),
                    _ => (Field, "text"),
                })
            }
            _ if self
                .attribute(id, "contenteditable")
                .is_some_and(|value| !value.trim().eq_ignore_ascii_case("false")) =>
            {
                Some((Field, "textarea"))
            }
            _ if self.attribute(id, "onclick").is_some() => Some((Button, "button")),
            _ => None,
        }
    }

    /// The name a human would call the element by.
    fn name(&mut self, id: NodeId, tag: &str, class: ItemClass) -> String {
        let aria = self.aria_name(id);
        if !aria.is_empty() {
            return aria;
        }
        let document = self.document;
        if class == ItemClass::Field || tag == "input" {
            if tag == "input" && class == ItemClass::Button {
                // The button's face is its value; an image button has an alt.
                let face = self
                    .attribute(id, "value")
                    .or_else(|| self.attribute(id, "alt"))
                    .map(collapsed);
                let input_type = self.attribute(id, "type").unwrap_or("").trim().to_ascii_lowercase();
                return face.filter(|face| !face.is_empty()).unwrap_or_else(|| {
                    String::from(match input_type.as_str() {
                        "reset" => "Reset",
                        "submit" | "image" => "Submit",
                        _ => "",
                    })
                });
            }
            let by_for = self
                .attribute(id, "id")
                .and_then(|own_id| self.labels_for.get(own_id))
                .map(|label| self.visible_text_of(*label))
                .filter(|label| !label.is_empty());
            if let Some(label) = by_for {
                return label;
            }
            let mut cursor = document.parent(id);
            while let Some(ancestor) = cursor {
                if document.tag(ancestor) == Some("label") {
                    let label = self.visible_text_of(ancestor);
                    if !label.is_empty() {
                        return label;
                    }
                }
                cursor = document.parent(ancestor);
            }
            // A custom checkbox or radio (`role=checkbox`) is named by its own text.
            if !matches!(tag, "input" | "select" | "textarea")
                && matches!(self.role(id).as_deref(), Some(role) if role.contains("checkbox") || role.contains("radio") || role == "switch")
            {
                let text = self.visible_text_of(id);
                if !text.is_empty() {
                    return text;
                }
            }
            // A label that only screen readers read (pypi.org's search field),
            // unless the field has a title of its own. Approved 21 Dec 2026.
            if self
                .attribute(id, "title")
                .map(collapsed)
                .is_none_or(|title| title.is_empty())
            {
                let mut labels: Vec<NodeId> = self
                    .attribute(id, "id")
                    .and_then(|own_id| self.labels_for.get(own_id))
                    .copied()
                    .into_iter()
                    .collect();
                let mut cursor = document.parent(id);
                while let Some(ancestor) = cursor {
                    if document.tag(ancestor) == Some("label") {
                        labels.push(ancestor);
                    }
                    cursor = document.parent(ancestor);
                }
                if let Some(label) = labels
                    .into_iter()
                    .map(|label| self.screen_reader_only_text_of(label))
                    .find(|label| !label.is_empty())
                {
                    return label;
                }
            }
            for attribute in ["placeholder", "aria-placeholder", "title", "name"] {
                if let Some(value) = self
                    .attribute(id, attribute)
                    .map(collapsed)
                    .filter(|value| !value.is_empty())
                {
                    return value;
                }
            }
            return String::new();
        }

        let text = self.visible_text_of(id);
        if !text.is_empty() {
            return text;
        }
        // No text: an icon. Its image's alt, an SVG's <title>, or a tooltip names it.
        for descendant in document.descendants(id) {
            match document.tag(descendant) {
                Some("img") => {
                    let alt = collapsed(self.attribute(descendant, "alt").unwrap_or(""));
                    if !alt.is_empty() {
                        if alt.chars().count() <= MAX_NAME_CHARS {
                            // Used in full as a name: not also reported as hidden text.
                            self.alts_used_as_names.insert(descendant);
                        }
                        return alt;
                    }
                }
                Some("title") if document.namespace(descendant) == Some(Namespace::Svg) => {
                    let title = collapsed(&document.text_content(descendant));
                    if !title.is_empty() {
                        return title;
                    }
                }
                _ => {}
            }
        }
        let title = self.attribute(id, "title").map(collapsed).unwrap_or_default();
        if !title.is_empty() {
            return title;
        }
        // Last: text only screen readers read (an icon button's `sr-only`
        // label, as on pypi.org and crates.io). Approved 21 Dec 2026.
        self.screen_reader_only_text_of(id)
    }

    /// The printed line of an interactive element, without its reference, and
    /// the name in it.
    fn describe(&mut self, id: NodeId, tag: &str, class: ItemClass, kind: &'static str) -> (String, String) {
        let name = self.name(id, tag, class);
        // "Telephone:" names the field "Telephone".
        let name = truncated(name.trim_end_matches([':', ' ']), MAX_NAME_CHARS);
        let mut line = format!("{kind} {}", quoted(&name));
        let flag = |name: &str| self.attribute(id, name).is_some();
        let aria_true = |name: &str| {
            self.attribute(id, name)
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
        };

        // Value: never for passwords.
        let value = match (tag, kind) {
            (_, "password" | "check" | "radio" | "file" | "button" | "link") => None,
            ("input", _) => self.attribute(id, "value").map(collapsed),
            ("select", _) => {
                let options: Vec<NodeId> = self
                    .document
                    .descendants(id)
                    .filter(|option| self.document.tag(*option) == Some("option"))
                    .collect();
                let chosen = options
                    .iter()
                    .find(|option| self.attribute(**option, "selected").is_some())
                    .or(options.first());
                chosen.map(|option| collapsed(&self.document.text_content(*option)))
            }
            ("textarea", _) => Some(collapsed(&self.document.text_content(id))),
            // An editable region or custom text box holds its value as content.
            (_, "text" | "textarea" | "search") => Some(self.visible_text_of(id)),
            _ => None,
        };
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            line.push_str(" =");
            line.push_str(&truncated(&value, MAX_VALUE_CHARS));
        }

        if matches!(kind, "check" | "radio") && (flag("checked") || aria_true("aria-checked")) {
            line.push_str(" checked");
        }
        if aria_true("aria-pressed") {
            line.push_str(" pressed");
        }
        if aria_true("aria-selected") {
            line.push_str(" selected");
        }
        let in_open_details = tag == "summary"
            && self
                .document
                .parent(id)
                .is_some_and(|details| self.attribute(details, "open").is_some());
        if aria_true("aria-expanded") || in_open_details {
            line.push_str(" expanded");
        }
        if flag("disabled") || aria_true("aria-disabled") {
            line.push_str(" disabled");
        }
        if flag("readonly") {
            line.push_str(" readonly");
        }
        if flag("required") || aria_true("aria-required") {
            line.push_str(" required");
        }
        if aria_true("aria-invalid") {
            line.push_str(" invalid");
        }

        // Constraints.
        let bound = |name: &str| {
            self.attribute(id, name)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        match (bound("min"), bound("max")) {
            (None, None) => {}
            (min, max) => line.push_str(&format!(" {}..{}", min.unwrap_or(""), max.unwrap_or(""))),
        }
        if let Some(step) = bound("step") {
            let seconds = step.parse::<u64>().ok().filter(|_| kind == "time");
            match seconds {
                Some(seconds) if seconds >= 60 && seconds % 60 == 0 => {
                    line.push_str(&format!(" step {}m", seconds / 60))
                }
                Some(seconds) => line.push_str(&format!(" step {seconds}s")),
                None => line.push_str(&format!(" step {step}")),
            }
        }
        if tag == "select" {
            let options = self
                .document
                .descendants(id)
                .filter(|option| self.document.tag(*option) == Some("option"))
                .count();
            line.push_str(&format!(" {options} options"));
            if flag("multiple") {
                line.push_str(" multiple");
            }
        }
        if class == ItemClass::Button && self.has_ancestor(id, &["form"]) {
            let declared = self.attribute(id, "type").unwrap_or("").trim().to_ascii_lowercase();
            match (tag, declared.as_str()) {
                ("button", "" | "submit") | ("input", "submit" | "image") => line.push_str(" submit"),
                (_, "reset") => line.push_str(" reset"),
                _ => {}
            }
        }
        if class == ItemClass::Link {
            if let Some(target) = self.link_target(id) {
                line.push_str(" -> ");
                line.push_str(&target);
            }
        }
        (line, name)
    }

    fn resolve_href(&self, id: NodeId) -> Option<Url> {
        let href = self.attribute(id, "href")?.trim();
        match &self.base {
            Some(base) => base.join(href).ok(),
            None => Url::parse(href).ok(),
        }
    }

    /// The key two links share when they lead to the same place.
    fn link_destination(&self, id: NodeId) -> Option<String> {
        let mut resolved = self.resolve_href(id)?;
        if resolved.scheme() == "javascript" {
            return None;
        }
        strip_tracking(&mut resolved);
        let same_page = self.base.as_ref().is_some_and(|base| {
            base.host_str() == resolved.host_str() && base.path() == resolved.path() && base.query() == resolved.query()
        });
        if !same_page {
            resolved.set_fragment(None);
        }
        Some(resolved.into())
    }

    /// Where a link goes, when that is somewhere other than this site, in
    /// its shortest unambiguous form (see [`short_target`]). A link within
    /// the site prints no target: an agent follows it by its reference.
    fn link_target(&self, id: NodeId) -> Option<String> {
        let resolved = self.resolve_href(id)?;
        match resolved.scheme() {
            "http" | "https" => {
                let host = resolved.host_str()?.to_ascii_lowercase();
                if self.page_host.as_deref() == Some(host.as_str()) {
                    return None;
                }
                Some(truncated(&short_target(resolved), MAX_TARGET_CHARS))
            }
            "javascript" => None,
            _ => Some(truncated(resolved.as_str(), MAX_TARGET_CHARS)),
        }
    }
}

/// Query parameters that identify a campaign or a click, not a page. They are
/// removed from printed targets and ignored when comparing destinations.
pub(crate) fn is_tracking_parameter(name: &str) -> bool {
    const EXACT: [&str; 24] = [
        "fbclid",
        "gclid",
        "gclsrc",
        "gbraid",
        "wbraid",
        "dclid",
        "msclkid",
        "yclid",
        "twclid",
        "ttclid",
        "igshid",
        "mc_cid",
        "mc_eid",
        "_ga",
        "_gl",
        "_hsenc",
        "_hsmi",
        "mkt_tok",
        "li_fat_id",
        "s_kwcid",
        "vero_id",
        "oly_anon_id",
        "oly_enc_id",
        "ref_src",
    ];
    let name = name.to_ascii_lowercase();
    name.starts_with("utm_") || EXACT.contains(&name.as_str())
}

fn strip_tracking(url: &mut Url) {
    if url.query().is_none() {
        return;
    }
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| !is_tracking_parameter(name))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    if kept.len() == url.query_pairs().count() {
        return; // Nothing to remove: leave the query exactly as the page wrote it.
    }
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
}

/// An `http(s)` address as short as it can be and still be followed:
/// `https://` is implied (`http://` is kept, because it is the exception),
/// tracking parameters and the fragment are gone, and a bare host has no
/// trailing slash. `https://shop.example/kettles?utm_source=x#top` prints as
/// `shop.example/kettles`.
fn short_target(mut url: Url) -> String {
    url.set_fragment(None);
    strip_tracking(&mut url);
    let text = url.as_str();
    let text = text.strip_prefix("https://").unwrap_or(text);
    let text = if url.path() == "/" && url.query().is_none() {
        text.trim_end_matches('/')
    } else {
        text
    };
    text.to_owned()
}
