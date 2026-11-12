//! Serializing a subtree back to HTML, as `innerHTML` and `outerHTML` read it.

use perceo_dom::{Document, Namespace, NodeId, NodeKind};

/// Elements that have no end tag and no content.
fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Elements whose text content is written as it is, not escaped.
fn is_raw_text(tag: &str) -> bool {
    matches!(
        tag,
        "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext" | "noscript"
    )
}

fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '"' if attribute => out.push_str("&quot;"),
            '<' if !attribute => out.push_str("&lt;"),
            '>' if !attribute => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
}

fn open_tag(document: &Document, id: NodeId, tag: &str, out: &mut String) {
    out.push('<');
    out.push_str(tag);
    for (name, value) in document.attributes(id) {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape(value, true, out);
        out.push('"');
    }
    out.push('>');
}

/// Writes `id` and its subtree. Iterative: a deep tree must not overflow the stack.
fn write(document: &Document, root: NodeId, include_root: bool, out: &mut String) {
    // (node, whether its end tag is what remains to be written)
    let mut stack: Vec<(NodeId, bool)> = Vec::new();
    if include_root {
        stack.push((root, false));
    } else {
        let children: Vec<NodeId> = document.children(root).collect();
        stack.extend(children.into_iter().rev().map(|child| (child, false)));
    }
    while let Some((id, closing)) = stack.pop() {
        let Ok(kind) = document.kind(id) else { continue };
        match kind {
            NodeKind::Element(tag) if closing => {
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            NodeKind::Element(tag) => {
                open_tag(document, id, tag, out);
                let html = document.namespace(id) == Some(Namespace::Html);
                if html && is_void(tag) {
                    continue;
                }
                stack.push((id, true));
                let children: Vec<NodeId> = document.children(id).collect();
                stack.extend(children.into_iter().rev().map(|child| (child, false)));
            }
            NodeKind::Text(data) => {
                let raw = document
                    .parent(id)
                    .filter(|parent| document.namespace(*parent) == Some(Namespace::Html))
                    .and_then(|parent| document.tag(parent))
                    .is_some_and(is_raw_text);
                if raw {
                    out.push_str(data);
                } else {
                    escape(data, false, out);
                }
            }
            NodeKind::Comment(data) => {
                out.push_str("<!--");
                out.push_str(data);
                out.push_str("-->");
            }
            NodeKind::Document | NodeKind::Fragment => {
                let children: Vec<NodeId> = document.children(id).collect();
                stack.extend(children.into_iter().rev().map(|child| (child, false)));
            }
        }
    }
}

/// The markup of a node's children: what `innerHTML` returns.
pub fn serialize_children(document: &Document, id: NodeId) -> String {
    let mut out = String::new();
    write(document, id, false, &mut out);
    out
}

/// The markup of a node with its subtree: what `outerHTML` returns.
pub fn serialize_node(document: &Document, id: NodeId) -> String {
    let mut out = String::new();
    write(document, id, true, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_fragment, parse_str};

    #[test]
    fn a_tree_serializes_to_markup_that_parses_back_to_it() {
        let source =
            "<div id=\"a\" title=\"x &amp; &quot;y&quot;\"><p>1 &lt; 2 &amp; 3&nbsp;4</p><br><img src=\"i.png\">\
<!-- note --><script>if (a < b && c) {}</script><svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"></path></svg></div>";
        let parsed = parse_str(&format!("<!doctype html><body>{source}</body>")).unwrap();
        let document = &parsed.document;
        let body = document
            .descendants(document.root())
            .find(|id| document.tag(*id) == Some("body"))
            .unwrap();
        assert_eq!(serialize_children(document, body), source);
        let div = document.first_child(body).unwrap();
        assert_eq!(serialize_node(document, div), source);
        let p = document.first_child(div).unwrap();
        assert_eq!(serialize_children(document, p), "1 &lt; 2 &amp; 3&nbsp;4");
        assert_eq!(serialize_children(document, document.first_child(p).unwrap()), "");
    }

    #[test]
    fn a_fragment_is_parsed_in_the_context_of_its_parent() {
        let markup = |html: &str, context: &str| {
            let fragment = parse_fragment(html, context).unwrap();
            serialize_children(&fragment.document, fragment.container)
        };
        assert_eq!(markup("<b>bold</b> text<p>para", "div"), "<b>bold</b> text<p>para</p>");
        // A row only exists inside table content.
        assert_eq!(markup("<tr><td>1</td></tr>", "tbody"), "<tr><td>1</td></tr>");
        assert_eq!(markup("<tr><td>1</td></tr>", "div"), "1");
        // In a textarea, markup is text.
        assert_eq!(markup("<b>not bold</b>", "textarea"), "&lt;b&gt;not bold&lt;/b&gt;");
        assert_eq!(markup("", "div"), "");
        assert_eq!(markup("<li>a<li>b", "UL"), "<li>a</li><li>b</li>");
    }
}
