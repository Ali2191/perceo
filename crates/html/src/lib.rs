//! HTML parsing: html5ever's tree builder writing straight into the arena DOM.
//!
//! html5ever implements the HTML standard's tokenizer and tree construction
//! (error recovery, implied tags, the adoption agency, foster parenting). This
//! crate is the [`TreeSink`](html5ever::tree_builder::TreeSink) it drives, so
//! a page is parsed into an [`perceo_dom::Document`] with no intermediate tree.
//!
//! Decisions that are visible in the resulting tree:
//!
//! * **Scripting is "enabled".** The engine is built to run page scripts, so
//!   `<noscript>` is parsed the way a scripting browser parses it: its content
//!   is one text node, never elements. That holds even before the JavaScript
//!   engine is wired to pages, so the tree does not change shape when it is.
//! * **A `<template>`'s content is kept as the template's children.** The
//!   standard puts it in a separate fragment that scripts reach through
//!   `.content`. Readers of the tree must treat `template` as not rendered.
//! * **Doctypes are not stored**, only the quirks mode they imply.
//! * **Nesting is capped at 512 levels**, as in browsers: deeper elements
//!   become siblings of their would-be parent.
//! * **Parsing has a work budget.** html5ever's scope checks walk the stack of
//!   open elements, so a page that nests tens of thousands of elements costs
//!   time quadratic in its depth (a quarter megabyte of `<div>` would take
//!   minutes). Past the budget the rest of the input is dropped and the result
//!   is marked [`Parsed::truncated`]. No page seen so far comes near it.
//! * **Input is decoded first** ([`encoding::sniff`]), then parsed whole. The
//!   streaming parse with a preload scanner in the design is not built yet.

pub mod encoding;
mod serialize;
mod sink;

use std::cell::Cell;
use std::rc::Rc;

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{local_name, ns, parse_document, LocalName, ParseOpts, QualName};
use perceo_dom::{Document, DomError, NodeId};

pub use encoding::EncodingSource;
pub use serialize::{serialize_children, serialize_node};

/// Why a page could not be parsed. Malformed markup is never an error (the
/// parser recovers as browsers do); only running into a size limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HtmlError {
    /// The document outgrew a limit of the arena (see [`DomError::TooLarge`]).
    #[error("the page does not fit in a document: {0}")]
    Dom(#[from] DomError),
}

/// A parsed page.
#[derive(Debug)]
pub struct Parsed {
    /// The tree.
    pub document: Document,
    /// True if the parse stopped early because the page exhausted the work
    /// budget (see the crate docs). The tree holds what was parsed until then.
    pub truncated: bool,
    /// The name of the encoding the bytes were decoded with (`"UTF-8"` for [`parse_str`]).
    pub encoding: &'static str,
    /// What decided that encoding.
    pub encoding_source: EncodingSource,
    /// True if some byte sequences were not valid in that encoding and were
    /// replaced with U+FFFD.
    pub had_decoding_errors: bool,
}

/// Input is fed to the parser in pieces of about this many bytes, with a
/// budget check between pieces.
const CHUNK_BYTES: usize = 4096;
/// Tree-builder work allowed for any page, in element-name lookups...
const WORK_BASE: u64 = 20_000_000;
/// ...plus this much per byte of input. Ordinary pages use well under 1 per byte.
const WORK_PER_BYTE: u64 = 32;

/// Parses an HTML document from text.
///
/// # Errors
///
/// Fails only if the document outgrows the arena's size limits.
pub fn parse_str(html: &str) -> Result<Parsed, HtmlError> {
    let options = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: true,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let work = Rc::new(Cell::new(0_u64));
    let budget = WORK_BASE.saturating_add(WORK_PER_BYTE.saturating_mul(html.len() as u64));
    let mut parser = parse_document(sink::ArenaSink::new(Rc::clone(&work)), options);
    let mut rest = html;
    let mut truncated = false;
    while !rest.is_empty() {
        if work.get() > budget {
            truncated = true;
            break;
        }
        let mut cut = rest.len().min(CHUNK_BYTES);
        while !rest.is_char_boundary(cut) {
            cut += 1;
        }
        let (chunk, tail) = rest.split_at(cut);
        parser.process(chunk.into());
        rest = tail;
    }
    Ok(Parsed {
        document: parser.finish()?,
        truncated,
        encoding: "UTF-8",
        encoding_source: EncodingSource::Text,
        had_decoding_errors: false,
    })
}

/// A parsed fragment: nodes in a document of their own, to be copied into
/// the page's document with [`Document::import_subtree`].
#[derive(Debug)]
pub struct Fragment {
    /// The document that holds the nodes.
    pub document: Document,
    /// The node whose children are the fragment's nodes.
    pub container: NodeId,
}

/// Parses markup the way `innerHTML` does: as the content of an element
/// called `context_tag` (in the HTML namespace), with that element's parsing
/// rules. A `<tr>` only parses inside table content, text inside `<textarea>`
/// is not markup, and so on.
///
/// # Errors
///
/// Fails only if the fragment outgrows the arena's size limits.
pub fn parse_fragment(html: &str, context_tag: &str) -> Result<Fragment, HtmlError> {
    let options = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: true,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let work = Rc::new(Cell::new(0_u64));
    let budget = WORK_BASE.saturating_add(WORK_PER_BYTE.saturating_mul(html.len() as u64));
    let context = QualName::new(None, ns!(html), LocalName::from(context_tag.to_ascii_lowercase()));
    let mut parser = html5ever::parse_fragment(
        sink::ArenaSink::new(Rc::clone(&work)),
        options,
        context,
        Vec::new(),
        true,
    );
    let mut rest = html;
    while !rest.is_empty() && work.get() <= budget {
        let mut cut = rest.len().min(CHUNK_BYTES);
        while !rest.is_char_boundary(cut) {
            cut += 1;
        }
        let (chunk, tail) = rest.split_at(cut);
        parser.process(chunk.into());
        rest = tail;
    }
    let document = parser.finish()?;
    // The fragment algorithm parses into an `html` element it creates as the
    // document's child; that element's children are the result.
    let container = document
        .children(document.root())
        .find(|child| document.tag(*child) == Some(&*local_name!("html")))
        .unwrap_or_else(|| document.root());
    Ok(Fragment { document, container })
}

/// Decodes and parses an HTML document from the bytes of a response.
///
/// `transport_charset` is the `charset` parameter of the `Content-Type`
/// header, if the response had one.
///
/// # Errors
///
/// Fails only if the document outgrows the arena's size limits.
pub fn parse_bytes(bytes: &[u8], transport_charset: Option<&str>) -> Result<Parsed, HtmlError> {
    let (encoding, encoding_source) = encoding::sniff(bytes, transport_charset);
    let (text, had_decoding_errors) = encoding.decode_with_bom_removal(bytes);
    Ok(Parsed {
        encoding: encoding.name(),
        encoding_source,
        had_decoding_errors,
        ..parse_str(&text)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use perceo_dom::{Namespace, NodeId, NodeKind, QuirksMode};

    /// The tree as an indented outline: one line per node.
    fn outline(doc: &Document) -> String {
        fn walk(doc: &Document, id: NodeId, depth: usize, out: &mut String) {
            let pad = "  ".repeat(depth);
            match doc.kind(id).unwrap() {
                NodeKind::Document | NodeKind::Fragment => {}
                NodeKind::Element(name) => {
                    out.push_str(&pad);
                    match doc.namespace(id) {
                        Some(Namespace::Svg) => out.push_str("svg:"),
                        Some(Namespace::MathMl) => out.push_str("math:"),
                        _ => {}
                    }
                    out.push_str(name);
                    for (attr, value) in doc.attributes(id) {
                        out.push_str(&format!(" {attr}={value:?}"));
                    }
                    out.push('\n');
                }
                NodeKind::Text(data) => out.push_str(&format!("{pad}{data:?}\n")),
                NodeKind::Comment(data) => out.push_str(&format!("{pad}<!--{data}-->\n")),
            }
            let child_depth = if id == doc.root() { 0 } else { depth + 1 };
            for child in doc.children(id) {
                walk(doc, child, child_depth, out);
            }
        }
        let mut out = String::new();
        walk(doc, doc.root(), 0, &mut out);
        out
    }

    fn parse(html: &str) -> Document {
        let parsed = parse_str(html).unwrap();
        assert!(!parsed.truncated);
        parsed.document
    }

    fn find(doc: &Document, tag: &str) -> NodeId {
        doc.descendants(doc.root())
            .find(|id| doc.tag(*id) == Some(tag))
            .unwrap_or_else(|| panic!("no <{tag}>"))
    }

    #[test]
    fn a_simple_page_becomes_the_expected_tree() {
        let doc = parse(
            "<!doctype html><html lang=en><head><title>T</title></head>\
             <body><h1 id=a class='x y'>Hi &amp; bye</h1><!-- c --><p>one<br>two</p></body></html>",
        );
        assert_eq!(
            outline(&doc),
            "html lang=\"en\"\n  head\n    title\n      \"T\"\n  body\n    h1 id=\"a\" class=\"x y\"\n      \"Hi & bye\"\n    <!-- c -->\n    p\n      \"one\"\n      br\n      \"two\"\n"
        );
        assert_eq!(doc.quirks_mode(), QuirksMode::NoQuirks);
    }

    #[test]
    fn missing_tags_are_implied_and_misnesting_is_repaired() {
        // No html/head/body, an unclosed <p>, and misnested formatting (adoption agency).
        let doc = parse("<title>x</title><p>one<p>two <b>bold <i>both</b> italic</i>");
        assert_eq!(
            outline(&doc),
            "html\n  head\n    title\n      \"x\"\n  body\n    p\n      \"one\"\n    p\n      \"two \"\n      b\n        \"bold \"\n        i\n          \"both\"\n      i\n        \" italic\"\n"
        );
        assert_eq!(doc.quirks_mode(), QuirksMode::Quirks, "no doctype means quirks mode");
    }

    #[test]
    fn text_in_a_table_is_foster_parented_in_front_of_it() {
        let doc = parse("<!doctype html><table>stray<tr><td>cell</td></tr></table>");
        let body = find(&doc, "body");
        let children: Vec<_> = doc.children(body).map(|id| doc.kind(id).unwrap()).collect();
        assert_eq!(children, [NodeKind::Text("stray"), NodeKind::Element("table")]);
        assert_eq!(doc.text_content(find(&doc, "td")), "cell");
        assert_eq!(
            doc.tag(doc.parent(find(&doc, "tr")).unwrap()),
            Some("tbody"),
            "tbody is implied"
        );
    }

    #[test]
    fn text_delivered_in_pieces_is_one_text_node() {
        // Character references and a NUL make the tokenizer emit the run in several pieces.
        let doc = parse("<!doctype html><p>a&lt;b&amp;c\u{0}d &#x263A; e</p>");
        let p = find(&doc, "p");
        assert_eq!(doc.children(p).count(), 1);
        assert_eq!(doc.text_content(p), "a<b&cd \u{263A} e");
    }

    #[test]
    fn repeated_html_and_body_tags_merge_their_attributes() {
        let doc = parse("<html lang=en><body class=a><html lang=fr dir=ltr><body class=b id=main>x");
        let html = find(&doc, "html");
        let body = find(&doc, "body");
        assert_eq!(
            doc.attributes(html).collect::<Vec<_>>(),
            [("lang", "en"), ("dir", "ltr")]
        );
        assert_eq!(
            doc.attributes(body).collect::<Vec<_>>(),
            [("class", "a"), ("id", "main")]
        );
    }

    #[test]
    fn svg_and_mathml_elements_keep_their_namespace_and_case() {
        let doc = parse(
            "<!doctype html><svg viewBox='0 0 1 1'><title>icon</title><foreignObject><p>html</p></foreignObject>\
             <a xlink:href='#x'></a></svg><math><mi>x</mi></math>",
        );
        assert_eq!(doc.namespace(find(&doc, "svg")), Some(Namespace::Svg));
        assert_eq!(doc.attribute(find(&doc, "svg"), "viewBox"), Some("0 0 1 1"));
        assert_eq!(doc.namespace(find(&doc, "foreignObject")), Some(Namespace::Svg));
        assert_eq!(
            doc.namespace(find(&doc, "p")),
            Some(Namespace::Html),
            "html inside foreignObject"
        );
        assert_eq!(doc.namespace(find(&doc, "mi")), Some(Namespace::MathMl));
        assert_eq!(doc.attribute(find(&doc, "a"), "xlink:href"), Some("#x"));
        // The <title> inside <svg> is an SVG element, not the document's title.
        let title = find(&doc, "title");
        assert_eq!(doc.namespace(title), Some(Namespace::Svg));
    }

    #[test]
    fn script_style_noscript_and_template_content_is_kept_but_inert() {
        let doc = parse(
            "<!doctype html><head><style>p{color:red}</style><script>if (a<b) document.write('<p>');</script>\
             <noscript><link rel=stylesheet href=x.css></noscript></head>\
             <body><noscript><p>enable js</p></noscript><template><p>later</p></template></body>",
        );
        assert_eq!(doc.text_content(find(&doc, "style")), "p{color:red}");
        assert_eq!(
            doc.text_content(find(&doc, "script")),
            "if (a<b) document.write('<p>');"
        );
        // Scripting is on: <noscript> holds text, not elements.
        for noscript in doc
            .descendants(doc.root())
            .filter(|id| doc.tag(*id) == Some("noscript"))
        {
            let children: Vec<_> = doc.children(noscript).collect();
            assert_eq!(children.len(), 1);
            assert!(matches!(doc.kind(children[0]).unwrap(), NodeKind::Text(_)));
        }
        // Template content hangs under the template element.
        let template = find(&doc, "template");
        assert_eq!(doc.text_content(template), "later");
    }

    #[test]
    fn bytes_are_decoded_with_the_sniffed_encoding() {
        // "日本語" in Shift_JIS, declared by <meta>.
        let mut bytes = b"<!doctype html><meta charset=shift_jis><title>".to_vec();
        bytes.extend_from_slice(&[0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA]);
        bytes.extend_from_slice(b"</title>");
        let parsed = parse_bytes(&bytes, None).unwrap();
        assert_eq!(parsed.encoding, "Shift_JIS");
        assert_eq!(parsed.encoding_source, EncodingSource::Meta);
        assert!(!parsed.had_decoding_errors);
        assert_eq!(parsed.document.text_content(find(&parsed.document, "title")), "日本語");

        // The header beats the document; a BOM is not part of the text.
        let parsed = parse_bytes(b"\xEF\xBB\xBF<title>caf\xC3\xA9</title>", Some("iso-8859-1")).unwrap();
        assert_eq!(parsed.encoding_source, EncodingSource::ByteOrderMark);
        assert_eq!(
            outline(&parsed.document),
            "html\n  head\n    title\n      \"caf\u{e9}\"\n  body\n"
        );

        let parsed = parse_bytes(b"<title>caf\xE9</title>", Some("utf-8")).unwrap();
        assert!(parsed.had_decoding_errors, "0xE9 alone is not UTF-8");
        assert_eq!(
            parsed.document.text_content(find(&parsed.document, "title")),
            "caf\u{fffd}"
        );
    }

    #[test]
    fn nesting_is_capped_like_a_browser() {
        let doc = parse(&("<div>".repeat(2000) + "deep"));
        let mut depth = 0;
        let mut deepest = find_text(&doc, "deep");
        while let Some(parent) = doc.parent(deepest) {
            depth += 1;
            deepest = parent;
        }
        // document > html > body > 510 divs, then every further div is a sibling.
        assert_eq!(depth, usize::from(sink::MAX_DEPTH) + 1);
        assert_eq!(
            doc.descendants(doc.root())
                .filter(|id| doc.tag(*id) == Some("div"))
                .count(),
            2000
        );
    }

    fn find_text(doc: &Document, text: &str) -> NodeId {
        doc.descendants(doc.root())
            .find(|id| doc.kind(*id) == Ok(NodeKind::Text(text)))
            .unwrap_or_else(|| panic!("no text {text:?}"))
    }

    #[test]
    fn a_page_built_to_exhaust_the_parser_is_cut_off_not_obeyed() {
        // 50,000 nested elements: without a budget the tree builder's scope
        // checks do over a billion steps here.
        let hostile = "<div>".repeat(50_000) + "the end";
        let started = std::time::Instant::now();
        let parsed = parse_str(&hostile).unwrap();
        assert!(parsed.truncated);
        assert!(
            parsed.document.node_count() > 1000,
            "what was parsed before the cut is kept"
        );
        assert!(!parsed.document.text_content(parsed.document.root()).contains("the end"));
        // Generous for an unoptimised build on a loaded machine; unbudgeted it takes minutes.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn large_ordinary_pages_stay_far_inside_the_budget() {
        let row = "<tr><td><a href=/x class=c>link</a></td><td><b>bold</b> and <i>italic</i></td></tr>";
        let page = format!("<!doctype html><table>{}</table>", row.repeat(20_000));
        let parsed = parse_str(&page).unwrap();
        assert!(!parsed.truncated);
        assert_eq!(
            parsed
                .document
                .descendants(parsed.document.root())
                .filter(|id| parsed.document.tag(*id) == Some("tr"))
                .count(),
            20_000
        );
    }

    #[test]
    fn garbage_does_not_crash() {
        let garbage =
            "<<<>>></p></table><td><tr><svg><p><math></svg></b></i><!---><!-- -- --!><?pi?><![CDATA[x]]>".repeat(200);
        assert!(parse(&garbage).node_count() > 200);
        assert!(
            parse("").node_count() >= 3,
            "an empty page still has html, head and body"
        );
        assert!(parse("\u{0}\u{fffd}<\u{0}p\u{0}>").node_count() >= 3);
    }
}
