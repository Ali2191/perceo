//! References: the short names (`e482913`, `m105`) a snapshot gives to
//! elements and an agent gives back.
//!
//! A reference is a class letter and a number. The number is derived from **what the element is**, not from where it sits in the
//! document, so that a page loaded twice, or a page whose scripts ran in
//! between, gives the same element the same reference even when a banner, an
//! advertisement or one more headline was inserted before it. (Until 16 Dec
//! 2026 the number was the node's position in the arena, and one inserted
//! node renamed everything after it.)
//!
//! * **Identity** is the tag, the attributes that name an element (`role`,
//!   `aria-label`, `type`, `placeholder`, `alt`, the label it points to, the
//!   parts of `name` without digits), where a link leads (host and path) and,
//!   for links, buttons, headings and text, the first characters of the text. Regions are known by tag, role, label and name
//!   only: their text is what changes.
//! * **Look-alikes** (four "Read more" links) are told apart by what is
//!   around them: the query of the address, the region they are in and the
//!   heading above them in that region; a region by its first words. What is still equal is numbered in the order the
//!   nodes were created: the parser's in document order, then whatever scripts
//!   added, so that a script adding a fifth does not rename the four.
//! * **A number is given once.** It stays with its node for the life of the
//!   document ([`Labels`]), whatever scripts later do to the
//!   element's text or attributes; only new nodes get new numbers.
//!
//! Six decimal digits rather than fewer, denser characters: common tokenizers
//! read digits three at a time, so `e482913` is three tokens, and with 900,000
//! numbers two elements of one page rarely want the same one (about one
//! element in 900 on a page of 1,000; the later one takes another number).
//! Regions have three digits, one token: there are few of them, they are
//! printed often, and a region is read, not clicked.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use perceo_dom::{Document, Labels, Namespace, NodeId, NodeKind};

use crate::page::is_tracking_parameter;

/// Numbers run from 100,000 to 999,999.
const FIRST: u64 = 100_000;
const COUNT: u64 = 900_000;
/// Regions' numbers run from 100 to 999. A region that finds so many of its
/// choices taken gets a number from the range above.
const FIRST_REGION: u64 = 100;
const REGION_COUNT: u64 = 900;
const REGION_CHOICES: u64 = 8;
/// How much of an element's text is part of its identity.
const TEXT_CHARS: usize = 48;
/// How many nodes are looked at for that text.
const TEXT_NODES: usize = 64;
/// How many look-alikes among the rarely named elements are told apart by
/// order alone.
const LOOK_ALIKES: u64 = 16;
/// Attributes that say what an element is.
const NAMING_ATTRIBUTES: [&str; 5] = ["role", "aria-label", "type", "placeholder", "alt"];

/// FNV-1a: the same on every platform and in every release, which the
/// standard library's hasher does not promise.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        // FNV mixes its low bits poorly for short inputs; finish with a
        // full avalanche (the MurmurHash3 finalizer).
        let mut hash = self.0;
        hash = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash = (hash ^ (hash >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        hash ^ (hash >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

fn hash_of(parts: impl Hash) -> u64 {
    let mut hasher = Fnv::default();
    parts.hash(&mut hasher);
    hasher.finish()
}

fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Regions and other containers: never known by their text.
fn is_container(document: &Document, id: NodeId, tag: &str) -> bool {
    matches!(
        tag,
        "main" | "nav" | "form" | "aside" | "search" | "dialog" | "header" | "footer" | "section" | "article" | "body"
    ) || document.attribute(id, "role").is_some_and(|role| {
        matches!(
            role.trim(),
            "main"
                | "navigation"
                | "form"
                | "banner"
                | "contentinfo"
                | "complementary"
                | "search"
                | "dialog"
                | "region"
        )
    })
}

/// True for elements a snapshot can name: something to act on, a region, or
/// an element that holds text of its own.
fn can_be_named(document: &Document, id: NodeId, tag: &str) -> bool {
    matches!(
        tag,
        "a" | "button" | "input" | "select" | "textarea" | "summary" | "img" | "p" | "li" | "tr" | "td" | "th" | "dt" | "dd"
    ) || is_heading(tag)
        || is_container(document, id, tag)
        || ["role", "onclick", "contenteditable"]
            .iter()
            .any(|name| document.attribute(id, name).is_some())
        || document.children(id).any(|child| {
            matches!(document.kind(child), Ok(NodeKind::Text(text)) if text.chars().any(|c| !c.is_whitespace()))
        })
}

/// The first characters of the text inside `root`, without white space.
fn opening_text(document: &Document, root: NodeId) -> String {
    let mut out = String::new();
    let mut length = 0;
    for id in document.descendants(root).take(TEXT_NODES) {
        let Ok(NodeKind::Text(text)) = document.kind(id) else {
            continue;
        };
        let in_code = document
            .parent(id)
            .and_then(|parent| document.tag(parent))
            .is_some_and(|tag| matches!(tag, "script" | "style" | "noscript" | "template"));
        if in_code {
            continue;
        }
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            out.push(c);
            length += 1;
            if length == TEXT_CHARS {
                return out;
            }
        }
    }
    out
}

/// A link's address in two parts: where it leads, and its query without
/// tracking parameters. Relative addresses stay as written.
fn address_parts(href: &str) -> (&str, String) {
    let href = href.trim();
    if href.starts_with('#')
        || href
            .get(..11)
            .is_some_and(|start| start.eq_ignore_ascii_case("javascript:"))
    {
        return (href, String::new());
    }
    let without_fragment = href.split('#').next().unwrap_or(href);
    let (place, query) = without_fragment.split_once('?').unwrap_or((without_fragment, ""));
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| !is_tracking_parameter(pair.split('=').next().unwrap_or("")))
        .collect();
    (place, kept.join("&"))
}

/// A field's `name` without the parts a server makes up for every load
/// (`variant-7feb3b-P0-1` is `variant`): those that contain a digit.
fn lasting_name(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty() && !part.contains(|c: char| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join("-")
}

/// What an element is, whatever surrounds it. `by_id` finds the elements that
/// `aria-labelledby` names.
fn identity(document: &Document, id: NodeId, tag: &str, by_id: &HashMap<&str, NodeId>) -> u64 {
    let label = document
        .attribute(id, "aria-labelledby")
        .and_then(|ids| ids.split_whitespace().find_map(|label| by_id.get(label)))
        .map(|label| opening_text(document, *label));
    let name = document.attribute(id, "name").map(lasting_name);
    // Where a form is sent, and which of its choices a box stands for.
    let action = document.attribute(id, "action").map(|action| address_parts(action).0);
    let value = matches!(
        document.attribute(id, "type"),
        Some("radio" | "checkbox" | "submit" | "button")
    )
    .then(|| document.attribute(id, "value"))
    .flatten();
    let names: Vec<Option<&str>> = NAMING_ATTRIBUTES
        .iter()
        .map(|name| document.attribute(id, name).map(str::trim))
        .collect();
    let place = document.attribute(id, "href").map(|href| address_parts(href).0);
    let text = if is_container(document, id, tag) {
        String::new()
    } else {
        opening_text(document, id)
    };
    hash_of((tag, names, place, text, (label, name, action, value)))
}

/// What tells an element from others with the same identity.
fn surroundings(document: &Document, id: NodeId, tag: &str, around: &Around) -> u64 {
    if is_container(document, id, tag) {
        return hash_of((around.region, opening_text(document, id)));
    }
    let query = document.attribute(id, "href").map(|href| address_parts(href).1);
    hash_of((query, around.region, around.heading))
}

/// The region an element is in and the last heading before it in that region.
/// A heading of another region says nothing: the menu after a list of news
/// is not about the last story.
#[derive(Clone, Copy, Default)]
struct Around {
    region: u64,
    heading: u64,
}

/// The number that is the `attempt`-th choice for `key`.
fn choice(region: bool, key: u64, attempt: u64) -> u32 {
    let hash = hash_of((key, attempt));
    let number = if region && attempt < REGION_CHOICES {
        FIRST_REGION + hash % REGION_COUNT
    } else {
        FIRST + hash % COUNT
    };
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// The first free number for `key`, from its `attempt`-th choice on.
fn take(labels: &mut Labels, id: NodeId, region: bool, key: u64, attempt: &mut u64) -> u32 {
    loop {
        let number = choice(region, key, *attempt);
        *attempt += 1;
        // A page with more elements than numbers would never find one: past
        // half of them, numbers above the six-digit range are used.
        if labels.len() as u64 > COUNT / 2 {
            let number = (FIRST + COUNT) as u32 + id.get();
            labels.insert(id, number);
            return number;
        }
        if labels.insert(id, number) {
            return number;
        }
    }
}

/// Gives every element of the page that a snapshot can name its number.
/// Elements that have one keep it. Does nothing if no node was created since
/// the last time.
fn number_all(document: &Document) {
    let mut labels = document.labels().borrow_mut();
    if labels.nodes_seen() == document.node_count() {
        return;
    }
    let mut found: Vec<(NodeId, u64, u64)> = Vec::new();
    let mut by_id: HashMap<&str, NodeId> = HashMap::new();
    for id in document.descendants(document.root()) {
        if let Some(name) = document.attribute(id, "id") {
            by_id.entry(name).or_insert(id);
        }
    }
    // The region every element is in: an index in `regions`.
    let mut regions = vec![Around::default()];
    let mut region_of: HashMap<NodeId, usize> = HashMap::new();
    for id in document.descendants(document.root()) {
        let Some(tag) = document.tag(id) else { continue };
        let outer = document
            .parent(id)
            .and_then(|parent| region_of.get(&parent).copied())
            .unwrap_or(0);
        let around = regions[outer];
        if is_container(document, id, tag) {
            regions.push(Around {
                region: hash_of((around.region, identity(document, id, tag, &by_id))),
                heading: 0,
            });
            region_of.insert(id, regions.len() - 1);
        } else {
            region_of.insert(id, outer);
        }
        if document.namespace(id) != Some(Namespace::Html) || !can_be_named(document, id, tag) {
            continue;
        }
        if labels.get(id).is_none() {
            found.push((
                id,
                identity(document, id, tag, &by_id),
                surroundings(document, id, tag, &around),
            ));
        }
        if is_heading(tag) {
            regions[outer].heading = hash_of(opening_text(document, id));
        }
    }
    found.sort_by_key(|(id, _, _)| id.get());
    let mut alike: HashMap<u64, usize> = HashMap::new();
    for (_, identity, _) in &found {
        *alike.entry(*identity).or_default() += 1;
    }
    let mut attempts: HashMap<u64, u64> = HashMap::new();
    let mut plain_taken: HashSet<u64> = HashSet::new();
    for (id, identity, surroundings) in found {
        let tag = document.tag(id).unwrap_or("");
        let first = plain_taken.insert(identity);
        let region = is_container(document, id, tag);
        // The first of several equal regions has the number a single one would
        // have, and keeps it when a second appears. Not so for what can be
        // clicked: a new element must never take an old one's number.
        let key = if alike[&identity] == 1 || (first && region) {
            identity
        } else {
            hash_of((identity, surroundings))
        };
        take(&mut labels, id, region, key, attempts.entry(key).or_default());
    }
    labels.set_nodes_seen(document.node_count());
}

/// The number of a node, given now if it has none yet.
pub(crate) fn number(document: &Document, id: NodeId) -> u32 {
    let known = document.labels().borrow().get(id);
    known.unwrap_or_else(|| {
        number_all(document);
        let mut labels = document.labels().borrow_mut();
        let known = labels.get(id);
        // Not among the elements named above: a `div` around links, the
        // holder of a comment. Those that look alike and find each other's
        // numbers taken fall back to their position.
        known.unwrap_or_else(|| {
            // The document node stands for the part of a page outside every region.
            let region = document.tag(id).is_none();
            let key = hash_of((
                "other",
                identity(document, id, document.tag(id).unwrap_or(""), &HashMap::new()),
            ));
            for attempt in 0..LOOK_ALIKES {
                let number = choice(region, key, attempt);
                if labels.insert(id, number) {
                    return number;
                }
            }
            take(&mut labels, id, region, hash_of((key, id.get())), &mut 0)
        })
    })
}

/// The reference of a node: a class letter and its number.
pub(crate) fn reference(document: &Document, prefix: char, id: NodeId) -> String {
    format!("{prefix}{}", number(document, id))
}

/// Resolves a reference printed by a snapshot (`e482913`) to its node. The
/// class letter is a hint for the reader and is not checked.
pub fn resolve_reference(document: &Document, reference: &str) -> Option<NodeId> {
    let mut chars = reference.chars();
    if !chars.next()?.is_ascii_lowercase() {
        return None;
    }
    let digits = chars.as_str();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    number_all(document);
    document.labels().borrow().node(digits.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str) -> Document {
        perceo_html::parse_str(&format!("<!doctype html><body>{body}"))
            .unwrap()
            .document
    }

    /// The number of the first element with this `id` attribute.
    fn of(document: &Document, id: &str) -> u32 {
        let node = document
            .descendants(document.root())
            .find(|node| document.attribute(*node, "id") == Some(id))
            .unwrap();
        number(document, node)
    }

    const LINKS: &str = "<nav><a id=home href=/>Home</a><a id=docs href=/docs?utm_source=x>Docs</a></nav>\
        <main><h2>Kettles</h2><p id=text>Blue kettles ship today.</p><a id=more1 href=/k>Read more</a>\
        <h2>Pans</h2><a id=more2 href=/k>Read more</a><form action=/s><input id=q name=q></form></main>";

    #[test]
    fn what_is_inserted_before_an_element_does_not_rename_it() {
        let first = page(LINKS);
        let second = page(&format!(
            "<div><a href=/sale>Sale today</a><p>Only until Friday</p></div>{}",
            LINKS.replace("utm_source=x", "utm_source=y")
        ));
        for id in ["home", "docs", "text", "more1", "more2", "q"] {
            assert_eq!(of(&first, id), of(&second, id), "{id}");
        }
    }

    #[test]
    fn look_alikes_get_their_own_numbers_and_keep_them_when_one_is_added_elsewhere() {
        let first = page(LINKS);
        assert_ne!(of(&first, "more1"), of(&first, "more2"));
        let second = page(&format!("<h2>New</h2><a href=/k>Read more</a>{LINKS}"));
        assert_eq!(of(&first, "more1"), of(&second, "more1"));
        assert_eq!(of(&first, "more2"), of(&second, "more2"));
    }

    #[test]
    fn identical_elements_are_numbered_in_order_and_resolve() {
        let document = page(&"<button>Add</button>".repeat(3000));
        let buttons: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|id| document.tag(*id) == Some("button"))
            .collect();
        let numbers: std::collections::HashSet<u32> = buttons.iter().map(|id| number(&document, *id)).collect();
        assert_eq!(numbers.len(), 3000);
        for id in buttons {
            let reference = reference(&document, 'e', id);
            assert_eq!(reference.len(), 7, "{reference}");
            assert_eq!(resolve_reference(&document, &reference), Some(id));
        }
    }

    #[test]
    fn an_element_keeps_its_number_when_scripts_change_it() {
        let mut document = page(LINKS);
        let before = of(&document, "more1");
        let link = resolve_reference(&document, &format!("e{before}")).unwrap();
        document.set_attribute(link, "aria-label", "Opened").unwrap();
        let text = document.first_child(link).unwrap();
        document.set_data(text, "Less").unwrap();
        let added = document.create_element("button", &[]).unwrap();
        document.append_child(document.root(), added).unwrap();
        assert_eq!(of(&document, "more1"), before);
        assert!(number(&document, added) >= 100_000);
    }

    #[test]
    fn what_a_server_makes_up_for_every_load_is_not_part_of_a_reference() {
        let radios = |code: &str| {
            page(&format!(
                "<span id=tn-{code}>Oak</span><span id=tm-{code}>Pine</span>\
                 <input id=a type=radio name=group-{code}-P0 aria-labelledby=tn-{code}>\
                 <input id=b type=radio name=group-{code}-P0 aria-labelledby=tm-{code}>"
            ))
        };
        let (first, second) = (radios("7feb3b"), radios("72bd3e"));
        for id in ["a", "b"] {
            assert_eq!(of(&first, id), of(&second, id), "{id}");
        }
        assert_ne!(of(&first, "a"), of(&first, "b"));
    }

    #[test]
    fn a_menu_is_not_renamed_by_the_story_above_it() {
        let news = |story: &str| {
            page(&format!(
                "<header><nav><a id=top href=/>News</a></nav></header><main><h2>{story}</h2></main>\
                 <footer><a id=bottom href=/>News</a></footer>"
            ))
        };
        let (first, second) = (news("Boats win"), news("Rain stops play"));
        assert_eq!(of(&first, "top"), of(&second, "top"));
        assert_eq!(of(&first, "bottom"), of(&second, "bottom"));
        assert_ne!(of(&first, "top"), of(&first, "bottom"));
    }

    #[test]
    fn a_button_alone_and_the_first_of_two_do_not_share_a_number() {
        let one = page("<main><h2>Ana</h2><button id=x>Delete</button></main>");
        let two = page("<main><h2>Ben</h2><button id=y>Delete</button><h2>Ana</h2><button id=x>Delete</button></main>");
        assert_ne!(of(&one, "x"), of(&two, "y"));
    }

    #[test]
    fn regions_have_short_numbers_and_many_regions_still_have_their_own() {
        let document = page(&"<section><p>x</p></section>".repeat(2000));
        let regions: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|id| document.tag(*id) == Some("section"))
            .collect();
        let numbers: std::collections::HashSet<u32> = regions.iter().map(|id| number(&document, *id)).collect();
        assert_eq!(numbers.len(), 2000);
        assert!(numbers.iter().filter(|number| **number < 1000).count() > 5);
        let small = page("<main><p>x</p></main>");
        let main = small
            .descendants(small.root())
            .find(|id| small.tag(*id) == Some("main"));
        assert!(number(&small, main.unwrap()) < 1000);
        assert!(number(&small, small.root()) < 1000);
    }

    #[test]
    fn text_that_is_not_a_reference_resolves_to_nothing() {
        let document = page(LINKS);
        for bad in [
            "",
            "e",
            "123456",
            "E123456",
            "e12x",
            "e-1",
            "e0",
            "e1",
            "e99999999999",
            "e 1",
        ] {
            assert_eq!(resolve_reference(&document, bad), None, "{bad:?}");
        }
    }
}
