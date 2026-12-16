//! `extract`: fill a JSON schema from the page, so the model reads the answer
//! and not the page.
//!
//! The schema is a small subset of JSON Schema with two keywords of our own:
//!
//! ```json
//! { "type": "object", "properties": {
//!     "title":   { "type": "string", "selector": "h1" },
//!     "price":   { "type": "number", "description": "price in dollars" },
//!     "image":   { "selector": "meta[property='og:image']", "attribute": "content" },
//!     "authors": { "type": "array", "selector": ".byline a", "items": { "type": "string" } },
//!     "rows":    { "type": "array", "items": { "type": "object", "properties": {
//!                    "name": {}, "downloads": { "type": "integer" } } } }
//! } }
//! ```
//!
//! How a property gets its value:
//!
//! * **With `selector`** it comes from the first element the CSS selector
//!   matches (every match, for an array): the element's visible text, or the
//!   named `attribute`.
//! * **Without**, by its label. The page's labelled values are collected
//!   (definition lists, two-cell table rows, `Label: value` lines, the title
//!   and first heading) and the property takes the value whose label
//!   contains every word of its name, or failing that most of the words of
//!   its `description`.
//! * **An array of objects without a selector** is read from the table whose
//!   header matches the item's property names best, one object per row. With
//!   a selector, each match is a row and the item's properties are looked up
//!   inside it by their own selectors.
//! * **An array of strings or numbers without a selector** is the list that
//!   follows the heading matching its name.
//!
//! Values are converted to the declared `type`; what cannot be found or
//! converted is `null` and is named in [`Extraction::missing`]. Text comes
//! only from what a human would see. An attribute is returned whatever the
//! element's visibility, because the caller asked for that attribute by name.
//!
//! Matching is lexical. It does not understand the page; it finds what is
//! labelled.

use std::collections::HashSet;
use std::fmt;

use perceo_css::selector::{self, Matcher, Selectors};
use perceo_css::Visibility;
use perceo_dom::{Document, NodeId, NodeKind};
use serde_json::{Map, Number, Value};
use url::Url;

use crate::page::{self, Page};
use crate::references::reference;
use crate::text::{self, push_collapsed};

/// A string value is cut at this many characters.
const MAX_STRING_CHARS: usize = 2000;
/// An array holds at most this many items.
const MAX_ARRAY_ITEMS: usize = 200;
/// Schemas nest at most this deep.
const MAX_DEPTH: usize = 6;

/// Why a schema could not be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    /// The schema is not in the supported subset; the text says where.
    Schema(String),
    /// A `selector` is not a valid CSS selector.
    Selector {
        /// The path of the property (`rows.name`).
        property: String,
        /// What the parser said.
        message: String,
    },
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Schema(message) => write!(f, "unsupported schema: {message}"),
            Self::Selector { property, message } => write!(f, "the selector of {property:?} is invalid: {message}"),
        }
    }
}

impl std::error::Error for ExtractError {}

/// What [`extract`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Extraction {
    /// The data, in the shape of the schema. A value that was not found is `null`.
    pub data: Value,
    /// The same shape, holding for each value a reference to the element it
    /// came from (or `null`).
    pub sources: Value,
    /// The paths of the properties that are `null` (`price`, `rows[2].downloads`).
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    String,
    Number,
    Integer,
    Boolean,
    Array,
    Object,
}

/// A labelled value on the page.
struct Pair {
    label: Vec<String>,
    value: String,
    anchor: NodeId,
}

struct Extractor<'a> {
    document: &'a Document,
    visibility: &'a dyn Visibility,
    base: Option<Url>,
    page: Page,
    pairs: Vec<Pair>,
    matcher: Matcher<'a>,
    missing: Vec<String>,
}

/// Fills `schema` from the page. See the module documentation for the schema
/// subset and the rules.
///
/// # Errors
///
/// Fails if the schema is outside the subset or holds an invalid selector.
/// A value that is not on the page is not an error: it is `null`.
pub fn extract(
    document: &Document,
    visibility: &dyn Visibility,
    url: &str,
    schema: &Value,
) -> Result<Extraction, ExtractError> {
    let base = Url::parse(url).ok();
    let page = page::analyse(document, visibility, base.as_ref(), document.root());
    let mut extractor = Extractor {
        document,
        visibility,
        base,
        page,
        pairs: Vec::new(),
        matcher: Matcher::new(document),
        missing: Vec::new(),
    };
    extractor.pairs = extractor.collect_pairs();
    if kind_of(schema, "the schema")? != Kind::Object {
        return Err(ExtractError::Schema(String::from(
            "the top level must be an object with properties",
        )));
    }
    let (data, sources) = extractor.object(schema, "", None, 0)?;
    Ok(Extraction {
        data,
        sources,
        missing: extractor.missing,
    })
}

fn kind_of(schema: &Value, path: &str) -> Result<Kind, ExtractError> {
    let object = schema
        .as_object()
        .ok_or_else(|| ExtractError::Schema(format!("{path} must be a JSON object")))?;
    Ok(match object.get("type").map(|kind| kind.as_str().unwrap_or("")) {
        None if object.contains_key("properties") => Kind::Object,
        None if object.contains_key("items") => Kind::Array,
        None | Some("string") => Kind::String,
        Some("number") => Kind::Number,
        Some("integer") => Kind::Integer,
        Some("boolean") => Kind::Boolean,
        Some("array") => Kind::Array,
        Some("object") => Kind::Object,
        Some(other) => {
            return Err(ExtractError::Schema(format!(
                "{path} has the unsupported type {other:?}"
            )))
        }
    })
}

fn child_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}.{name}")
    }
}

/// The words of a property name (`downloadCount`, `download_count`) or label,
/// as stems.
fn words(text: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(text.len() + 4);
    let mut previous_lower = false;
    for c in text.chars() {
        if c.is_uppercase() && previous_lower {
            spaced.push(' ');
        }
        previous_lower = c.is_lowercase() || c.is_ascii_digit();
        spaced.push(if c.is_alphanumeric() { c } else { ' ' });
    }
    spaced
        .split_whitespace()
        .map(|word| {
            let mut stem = word.to_lowercase();
            if stem.len() > 3 && stem.ends_with('s') && !stem.ends_with("ss") {
                stem.pop();
            }
            stem
        })
        .collect()
}

/// The first number written in `text`: `"$1,299.50 each"` is 1299.5.
fn first_number(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(u8::is_ascii_digit)?;
    let negative = text[..start].trim_end().ends_with(['-', '\u{2212}']);
    let mut digits = String::new();
    let mut seen_point = false;
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        let next_is_digit = bytes.get(index + 1).is_some_and(u8::is_ascii_digit);
        match byte {
            b'0'..=b'9' => digits.push(byte as char),
            b',' if next_is_digit && !seen_point => {}
            b'.' if next_is_digit && !seen_point => {
                seen_point = true;
                digits.push('.');
            }
            _ => break,
        }
        index += 1;
    }
    let value: f64 = digits.parse().ok()?;
    Some(if negative { -value } else { value })
}

fn truthiness(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" | "1" | "y" | "enabled" | "available" | "in stock" => Some(true),
        "no" | "false" | "off" | "0" | "n" | "disabled" | "unavailable" | "out of stock" => Some(false),
        _ => None,
    }
}

fn convert(kind: Kind, text: &str) -> Option<Value> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    match kind {
        Kind::String => Some(Value::String(text::truncated(text, MAX_STRING_CHARS))),
        Kind::Number => first_number(text).and_then(Number::from_f64).map(Value::Number),
        Kind::Integer => first_number(text)
            .filter(|number| number.fract() == 0.0 && number.abs() < 9.0e15)
            .map(|number| Value::Number(Number::from(number as i64))),
        Kind::Boolean => truthiness(text).map(Value::Bool),
        Kind::Array | Kind::Object => None,
    }
}

impl<'a> Extractor<'a> {
    fn reference(&self, id: NodeId) -> Value {
        Value::String(reference(self.document, 't', id))
    }

    /// The text a human sees inside `root`, collapsed.
    fn visible_text(&self, root: NodeId) -> String {
        let document = self.document;
        let mut out = String::new();
        for id in document.descendants(root) {
            if let Ok(NodeKind::Text(run)) = document.kind(id) {
                let shown = document
                    .parent(id)
                    .is_none_or(|parent| !document.is_element(parent) || self.visibility.hidden(parent).is_none());
                if shown {
                    push_collapsed(&mut out, run);
                    if out.len() > 4 * MAX_STRING_CHARS {
                        break;
                    }
                }
            }
        }
        out.truncate(out.trim_end().len());
        out
    }

    fn element_children(&self, id: NodeId, tags: &[&str]) -> Vec<NodeId> {
        self.document
            .children(id)
            .filter(|child| self.document.tag(*child).is_some_and(|tag| tags.contains(&tag)))
            .collect()
    }

    /// Every labelled value on the page, in document order.
    fn collect_pairs(&self) -> Vec<Pair> {
        let document = self.document;
        let mut pairs = Vec::new();
        let mut add = |label: &str, value: String, anchor: NodeId| {
            let label = words(label.trim_end_matches([':', ' ']));
            if !label.is_empty() && label.len() <= 8 && !value.is_empty() {
                pairs.push(Pair { label, value, anchor });
            }
        };
        if !self.page.title.is_empty() {
            add("title", self.page.title.clone(), document.root());
        }
        if let Some(heading) = self.page.blocks.iter().find(|block| block.is_heading) {
            add(
                "heading",
                heading.text.trim_start_matches('#').trim().to_owned(),
                heading.anchor,
            );
        }
        for id in document.descendants(document.root()) {
            match document.tag(id) {
                Some("dt") => {
                    let mut sibling = document.next_sibling(id);
                    while let Some(next) = sibling {
                        match document.tag(next) {
                            Some("dd") => {
                                add(&self.visible_text(id), self.visible_text(next), next);
                                break;
                            }
                            Some("dt") => break,
                            _ => sibling = document.next_sibling(next),
                        }
                    }
                }
                Some("tr") => {
                    if let [label, value] = self.element_children(id, &["th", "td"])[..] {
                        add(&self.visible_text(label), self.visible_text(value), value);
                    }
                }
                _ => {}
            }
        }
        for block in &self.page.blocks {
            let line = block.text.trim_start_matches(['-', ' ']);
            if let Some((label, value)) = line.split_once(": ") {
                if !block.is_heading && label.chars().count() <= 40 {
                    add(label, value.trim().to_owned(), block.anchor);
                }
            }
        }
        pairs
    }

    /// The labelled value for a property: the pair whose label has every
    /// word of `name` (the shortest such label), else the one covering most
    /// of the `description`.
    fn labelled(&self, name: &str, description: Option<&str>) -> Option<&Pair> {
        let wanted = words(name);
        let covers = |pair: &Pair, wanted: &[String]| wanted.iter().filter(|word| pair.label.contains(word)).count();
        if !wanted.is_empty() {
            let by_name = self
                .pairs
                .iter()
                .filter(|pair| covers(pair, &wanted) == wanted.len())
                .min_by_key(|pair| pair.label.len());
            if by_name.is_some() {
                return by_name;
            }
        }
        let described: Vec<String> = {
            let mut seen = HashSet::new();
            words(description?)
                .into_iter()
                .filter(|word| word.len() > 2 && seen.insert(word.clone()))
                .collect()
        };
        if described.is_empty() {
            return None;
        }
        self.pairs
            .iter()
            .map(|pair| (covers(pair, &described), pair))
            .filter(|(covered, pair)| *covered * 2 >= pair.label.len().max(1) && *covered > 0)
            .max_by_key(|(covered, pair)| (*covered, std::cmp::Reverse(pair.label.len())))
            .map(|(_, pair)| pair)
    }

    fn selectors(&self, schema: &Map<String, Value>, path: &str) -> Result<Option<Selectors>, ExtractError> {
        let Some(given) = schema.get("selector") else {
            return Ok(None);
        };
        let given = given
            .as_str()
            .ok_or_else(|| ExtractError::Schema(format!("the selector of {path:?} must be a string")))?;
        selector::parse(given).map(Some).map_err(|err| ExtractError::Selector {
            property: path.to_owned(),
            message: err.to_string(),
        })
    }

    /// The text of `element`, or its `attribute`. Addresses are made absolute.
    fn read(&self, element: NodeId, attribute: Option<&str>) -> Option<String> {
        match attribute {
            None => Some(self.visible_text(element)).filter(|text| !text.is_empty()),
            Some(name) => {
                let value = self.document.attribute(element, name)?.trim();
                let is_address = matches!(name, "href" | "src" | "action" | "poster" | "cite" | "data");
                match (&self.base, is_address) {
                    (Some(base), true) => Some(base.join(value).map(String::from).unwrap_or_else(|_| value.to_owned())),
                    _ => Some(value.to_owned()),
                }
                .filter(|value| !value.is_empty())
            }
        }
    }

    fn attribute_of<'s>(schema: &'s Map<String, Value>, path: &str) -> Result<Option<&'s str>, ExtractError> {
        match schema.get("attribute") {
            None => Ok(None),
            Some(Value::String(name)) if schema.contains_key("selector") => Ok(Some(name.as_str())),
            Some(Value::String(_)) => Err(ExtractError::Schema(format!(
                "{path:?} names an attribute without a selector to say whose"
            ))),
            Some(_) => Err(ExtractError::Schema(format!(
                "the attribute of {path:?} must be a string"
            ))),
        }
    }

    fn null(&mut self, path: &str) -> (Value, Value) {
        self.missing.push(path.to_owned());
        (Value::Null, Value::Null)
    }

    /// One property. `scope` is the row a selector is looked up in (the whole
    /// document outside an array of rows).
    fn value(
        &mut self,
        schema: &Value,
        name: &str,
        path: &str,
        scope: Option<NodeId>,
        depth: usize,
    ) -> Result<(Value, Value), ExtractError> {
        if depth > MAX_DEPTH {
            return Err(ExtractError::Schema(format!(
                "{path:?} is nested deeper than {MAX_DEPTH} levels"
            )));
        }
        let kind = kind_of(schema, path)?;
        let object = schema.as_object().expect("kind_of checked that it is an object");
        match kind {
            Kind::Object => self.object(schema, path, scope, depth + 1),
            Kind::Array => self.array(object, name, path, scope, depth + 1),
            _ => {
                let attribute = Self::attribute_of(object, path)?;
                let found = match self.selectors(object, path)? {
                    Some(selectors) => {
                        let root = scope.unwrap_or_else(|| self.document.root());
                        let matches = self.matcher.select(&selectors, root);
                        matches.into_iter().find_map(|element| {
                            let checked = (kind == Kind::Boolean && attribute.is_none())
                                .then(|| self.checked_state(element))
                                .flatten();
                            match checked {
                                Some(state) => Some((Value::Bool(state), element)),
                                None => self
                                    .read(element, attribute)
                                    .and_then(|text| convert(kind, &text))
                                    .map(|value| (value, element)),
                            }
                        })
                    }
                    None if scope.is_some() => None,
                    None => {
                        let description = object.get("description").and_then(Value::as_str);
                        self.labelled(name, description)
                            .and_then(|pair| convert(kind, &pair.value).map(|value| (value, pair.anchor)))
                    }
                };
                Ok(match found {
                    Some((value, element)) => (value, self.reference(element)),
                    None => self.null(path),
                })
            }
        }
    }

    /// Whether a checkbox or radio button is ticked; `None` for other elements.
    fn checked_state(&self, element: NodeId) -> Option<bool> {
        let document = self.document;
        let is_toggle = document.tag(element) == Some("input")
            && document
                .attribute(element, "type")
                .is_some_and(|kind| matches!(kind.trim().to_ascii_lowercase().as_str(), "checkbox" | "radio"));
        is_toggle.then(|| document.attribute(element, "checked").is_some())
    }

    fn object(
        &mut self,
        schema: &Value,
        path: &str,
        scope: Option<NodeId>,
        depth: usize,
    ) -> Result<(Value, Value), ExtractError> {
        let properties = schema.get("properties").and_then(Value::as_object).ok_or_else(|| {
            let place = if path.is_empty() { "the schema" } else { path };
            ExtractError::Schema(format!("{place} is an object without properties"))
        })?;
        let mut data = Map::new();
        let mut sources = Map::new();
        for (name, property) in properties {
            let (value, source) = self.value(property, name, &child_path(path, name), scope, depth)?;
            data.insert(name.clone(), value);
            sources.insert(name.clone(), source);
        }
        Ok((Value::Object(data), Value::Object(sources)))
    }

    fn array(
        &mut self,
        schema: &Map<String, Value>,
        name: &str,
        path: &str,
        scope: Option<NodeId>,
        depth: usize,
    ) -> Result<(Value, Value), ExtractError> {
        let default_items = Value::Object(Map::new());
        let items = schema.get("items").unwrap_or(&default_items);
        let item_kind = kind_of(items, path)?;
        if item_kind == Kind::Array {
            return Err(ExtractError::Schema(format!(
                "{path:?} is an array of arrays, which is not supported"
            )));
        }
        let mut data = Vec::new();
        let mut sources = Vec::new();
        if let Some(selectors) = self.selectors(schema, path)? {
            let attribute = Self::attribute_of(schema, path)?;
            let root = scope.unwrap_or_else(|| self.document.root());
            let rows = self.matcher.select(&selectors, root);
            for (index, row) in rows.into_iter().take(MAX_ARRAY_ITEMS).enumerate() {
                if item_kind == Kind::Object {
                    let (value, source) = self.object(items, &format!("{path}[{index}]"), Some(row), depth)?;
                    data.push(value);
                    sources.push(source);
                } else if let Some(value) = self.read(row, attribute).and_then(|text| convert(item_kind, &text)) {
                    data.push(value);
                    sources.push(self.reference(row));
                }
            }
        } else if scope.is_some() {
            // Inside a row there is nothing to match a list by.
        } else if item_kind == Kind::Object {
            self.table(items, path, &mut data, &mut sources)?;
        } else {
            let description = schema.get("description").and_then(Value::as_str);
            self.list(name, description, item_kind, &mut data, &mut sources);
        }
        if data.is_empty() {
            self.missing.push(path.to_owned());
        }
        Ok((Value::Array(data), Value::Array(sources)))
    }

    /// Rows of the table whose header matches the item's property names best.
    fn table(
        &mut self,
        items: &Value,
        path: &str,
        data: &mut Vec<Value>,
        sources: &mut Vec<Value>,
    ) -> Result<(), ExtractError> {
        let Some(properties) = items.get("properties").and_then(Value::as_object) else {
            return Err(ExtractError::Schema(format!(
                "the items of {path:?} are objects without properties"
            )));
        };
        let document = self.document;
        // For every table: which column answers which property.
        let mut best: Option<(usize, NodeId, Vec<Option<usize>>)> = None;
        for table in document.descendants(document.root()) {
            if document.tag(table) != Some("table") || self.visibility.hidden(table).is_some() {
                continue;
            }
            let Some(header) = document.descendants(table).find(|row| document.tag(*row) == Some("tr")) else {
                continue;
            };
            let labels: Vec<Vec<String>> = self
                .element_children(header, &["th", "td"])
                .into_iter()
                .map(|cell| words(&self.visible_text(cell)))
                .collect();
            let columns: Vec<Option<usize>> = properties
                .iter()
                .map(|(name, property)| {
                    let wanted = words(name);
                    let described = property
                        .get("description")
                        .and_then(Value::as_str)
                        .map(words)
                        .unwrap_or_default();
                    labels
                        .iter()
                        .position(|label| !wanted.is_empty() && wanted.iter().all(|word| label.contains(word)))
                        .or_else(|| {
                            labels.iter().position(|label| {
                                !label.is_empty() && label.iter().all(|word| described.contains(word))
                            })
                        })
                })
                .collect();
            let matched = columns.iter().flatten().count();
            if matched > 0 && best.as_ref().is_none_or(|(most, _, _)| matched > *most) {
                best = Some((matched, table, columns));
            }
        }
        let Some((_, table, columns)) = best else {
            return Ok(());
        };
        let rows: Vec<NodeId> = document
            .descendants(table)
            .filter(|row| document.tag(*row) == Some("tr"))
            .skip(1)
            .take(MAX_ARRAY_ITEMS)
            .collect();
        for (index, row) in rows.into_iter().enumerate() {
            let cells = self.element_children(row, &["th", "td"]);
            if cells.is_empty() {
                continue;
            }
            let mut value = Map::new();
            let mut source = Map::new();
            for ((name, property), column) in properties.iter().zip(&columns) {
                let cell_path = format!("{path}[{index}].{name}");
                let kind = kind_of(property, &cell_path)?;
                let cell = column.and_then(|column| cells.get(column)).copied();
                let converted =
                    cell.and_then(|cell| convert(kind, &self.visible_text(cell)).map(|value| (value, cell)));
                match converted {
                    Some((converted, cell)) => {
                        value.insert(name.clone(), converted);
                        source.insert(name.clone(), self.reference(cell));
                    }
                    None => {
                        self.missing.push(cell_path);
                        value.insert(name.clone(), Value::Null);
                        source.insert(name.clone(), Value::Null);
                    }
                }
            }
            data.push(Value::Object(value));
            sources.push(Value::Object(source));
        }
        Ok(())
    }

    /// The list items that follow the heading matching `name`.
    fn list(
        &mut self,
        name: &str,
        description: Option<&str>,
        kind: Kind,
        data: &mut Vec<Value>,
        sources: &mut Vec<Value>,
    ) {
        let wanted = words(name);
        let described = description.map(words).unwrap_or_default();
        let blocks = &self.page.blocks;
        let heading = blocks.iter().position(|block| {
            if !block.is_heading {
                return false;
            }
            let label = words(&block.text);
            (!wanted.is_empty() && wanted.iter().all(|word| label.contains(word)))
                || (!label.is_empty() && label.iter().all(|word| described.contains(word)))
        });
        let Some(heading) = heading else {
            return;
        };
        for block in blocks[heading + 1..]
            .iter()
            .take_while(|block| !block.is_heading)
            .take(MAX_ARRAY_ITEMS)
        {
            let line = block.text.trim_start();
            let item = line.strip_prefix("- ").or_else(|| {
                let (number, rest) = line.split_once(". ")?;
                number.bytes().all(|byte| byte.is_ascii_digit()).then_some(rest)
            });
            if let Some(value) = item.and_then(|item| convert(kind, item)) {
                data.push(value);
                sources.push(self.reference(block.anchor));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_labels_become_comparable_words() {
        assert_eq!(words("downloadCount"), ["download", "count"]);
        assert_eq!(words("download_count"), ["download", "count"]);
        assert_eq!(words("Total downloads:"), ["total", "download"]);
        assert_eq!(words("HTTP2 status"), ["http2", "statu"]);
        assert!(words(" - ").is_empty());
    }

    #[test]
    fn numbers_are_read_out_of_prose() {
        assert_eq!(first_number("$1,299.50 each"), Some(1299.5));
        assert_eq!(first_number("about 42 items, 7 new"), Some(42.0));
        assert_eq!(first_number("-3 \u{b0}C"), Some(-3.0));
        assert_eq!(first_number("\u{2212}12.5%"), Some(-12.5));
        assert_eq!(first_number("version 1.2.3"), Some(1.2));
        assert_eq!(first_number("3."), Some(3.0));
        assert_eq!(first_number("none"), None);
    }

    #[test]
    fn values_are_converted_or_refused() {
        assert_eq!(convert(Kind::Integer, "1,024 stars"), Some(Value::from(1024)));
        assert_eq!(convert(Kind::Integer, "4.5 of 5"), None, "not an integer");
        assert_eq!(convert(Kind::Number, "4.5 of 5"), Some(Value::from(4.5)));
        assert_eq!(convert(Kind::Boolean, " In stock "), Some(Value::Bool(true)));
        assert_eq!(convert(Kind::Boolean, "maybe"), None);
        assert_eq!(convert(Kind::String, "  "), None);
        assert_eq!(convert(Kind::String, " kept "), Some(Value::from("kept")));
    }
}
