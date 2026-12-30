//! The cascade for the tracked properties, and the verdict: would a human see
//! the text of this element?
//!
//! This is a deliberately small model of CSS. It has no layout: sizes and
//! positions are only known where a stylesheet states them as lengths. So it
//! recognises the ways text is hidden on purpose (the hiding idioms all state
//! their numbers outright) and stays silent where it cannot tell. The rules:
//!
//! | Reason | Hidden when |
//! |--------|-------------|
//! | `display` | `display:none`, the `hidden` attribute, a closed `<details>` or `<dialog>` |
//! | `visibility` | `visibility:hidden` or `collapse`, unless a descendant turns it back on; everything inside `content-visibility:hidden` |
//! | `opacity` | the product of the ancestors' opacities is under 0.1 |
//! | `offscreen` | positioned, or pulled by a margin, a transform or `text-indent`, at least 500 px up or left |
//! | `clipped` | clipping overflow with a width or height of 1 px or less; an empty `clip` or `clip-path`; scaled to zero |
//! | `font-size` | a computed font size under 2 px |
//! | `contrast` | text colour within a contrast ratio of 1.1 of a known solid background, or nearly transparent |
//!
//! Text clipped by a box of 1 px or less (the screen-reader-only idiom) is
//! `clipped` like the rest, and is also marked, so that level 1 may use it to
//! name a control that has no other name ([`crate::Visibility::clipped_by_tiny_box`]).
//!
//! Known gaps, all of which need real layout (Stylo and Taffy, later): boxes
//! covered by other boxes, boxes clipped by an ancestor of ordinary size, text
//! over images, and anything sized by content. Where a background is an image
//! or a gradient, or the element is positioned over unknown content, the
//! contrast rule does not fire at all rather than guess.
//!
//! One rule leans the other way: `content-visibility:hidden` has no effect on
//! an inline box, but whether a box is inline can depend on its parent's
//! layout (a flex item is not), so it counts as hidden on every element.

use std::collections::HashMap;

use cssparser::Parser;
use perceo_dom::{Document, Namespace, NodeId};

use crate::media::{self, Viewport};
use crate::selector::Matcher;
use crate::sheet::{style_attribute, Block, Rules};
use crate::values::{Background, Declaration, FontSize, Length, Paint, Rgba, Shift, OFFSCREEN_PX};
use crate::{HiddenReason, Visibility};

/// Text smaller than this cannot be read.
const MIN_FONT_PX: f32 = 2.0;
/// Below this contrast ratio text cannot be told from its background.
const MIN_CONTRAST: f32 = 1.1;
/// Below this opacity (or colour alpha) nothing can be made out.
const MIN_OPACITY: f32 = 0.1;
/// A clipping box at most this wide or tall shows no text.
const CLIPPED_BOX_PX: f32 = 1.0;
/// Total stylesheet text parsed for one page.
const MAX_CSS_BYTES: usize = 16 << 20;

/// A `<link rel="stylesheet">` the page asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StylesheetLink {
    /// The `link` element.
    pub element: NodeId,
    /// Its `href`, as written (resolve it against the document's base URL).
    pub href: String,
}

/// The external stylesheets of a page that apply to the engine's environment:
/// `link` elements with `rel=stylesheet` (not alternate, not disabled) whose
/// `media` matches, in document order.
pub fn stylesheet_links(document: &Document, viewport: Viewport) -> Vec<StylesheetLink> {
    document
        .descendants(document.root())
        .filter(|id| document.tag(*id) == Some("link") && document.namespace(*id) == Some(Namespace::Html))
        .filter_map(|id| {
            let rel = document.attribute(id, "rel")?;
            let has = |word: &str| {
                rel.split_ascii_whitespace()
                    .any(|token| token.eq_ignore_ascii_case(word))
            };
            let href = document.attribute(id, "href")?.trim();
            let usable = has("stylesheet")
                && !has("alternate")
                && !href.is_empty()
                && document.attribute(id, "disabled").is_none()
                && media::matches(document.attribute(id, "media").unwrap_or(""), viewport)
                && !inside(document, id, "template");
            usable.then(|| StylesheetLink {
                element: id,
                href: href.to_owned(),
            })
        })
        .collect()
}

fn inside(document: &Document, id: NodeId, tag: &str) -> bool {
    let mut cursor = document.parent(id);
    while let Some(ancestor) = cursor {
        if document.tag(ancestor) == Some(tag) {
            return true;
        }
        cursor = document.parent(ancestor);
    }
    false
}

/// What an element passes down to its children.
#[derive(Debug, Clone, Copy)]
struct Inherited {
    /// Set when an ancestor hides its whole subtree.
    subtree: Option<HiddenReason>,
    visibility_hidden: bool,
    indent_hidden: bool,
    font_size: f32,
    /// The text colour; `None` when it cannot be resolved.
    color: Option<Rgba>,
    /// The solid colour behind the text; `None` when it is not a known solid colour.
    background: Option<Rgba>,
    opacity: f32,
    /// Set when the subtree is hidden by a box of 1 px or less that clips it.
    tiny_box: bool,
}

impl Inherited {
    /// The canvas: black on white at 16 px.
    const ROOT: Self = Self {
        subtree: None,
        visibility_hidden: false,
        indent_hidden: false,
        font_size: 16.0,
        color: Some(Rgba::BLACK),
        background: Some(Rgba::WHITE),
        opacity: 1.0,
        tiny_box: false,
    };
}

/// The winning declaration of each tracked property for one element.
#[derive(Debug, Default, Clone, Copy)]
struct Specified {
    display_none: Option<bool>,
    visibility: Option<Option<bool>>,
    contents_skipped: Option<bool>,
    opacity: Option<f32>,
    font_size: Option<FontSize>,
    color: Option<Paint>,
    background: Option<Background>,
    positioned: Option<bool>,
    left: Option<Length>,
    top: Option<Length>,
    margin_left: Option<Length>,
    margin_top: Option<Length>,
    text_indent: Option<Option<Length>>,
    clips: Option<bool>,
    width: Option<Length>,
    height: Option<Length>,
    max_width: Option<Length>,
    max_height: Option<Length>,
    clip_empty: Option<bool>,
    clip_path_empty: Option<bool>,
    transform: Option<Shift>,
    text_not_painted_with_color: Option<bool>,
}

impl Specified {
    fn apply(&mut self, declaration: &Declaration) {
        match *declaration {
            Declaration::Display(none) => self.display_none = Some(none),
            Declaration::Visibility(value) => self.visibility = Some(value),
            Declaration::ContentsSkipped(value) => self.contents_skipped = Some(value),
            Declaration::Opacity(value) => self.opacity = Some(value),
            Declaration::FontSize(value) => self.font_size = Some(value),
            Declaration::Color(value) => self.color = Some(value),
            Declaration::Background(value) => self.background = Some(value),
            Declaration::Positioned(value) => self.positioned = Some(value),
            Declaration::Left(value) => self.left = value,
            Declaration::Top(value) => self.top = value,
            Declaration::MarginLeft(value) => self.margin_left = value,
            Declaration::MarginTop(value) => self.margin_top = value,
            Declaration::TextIndent(value) => self.text_indent = Some(value),
            Declaration::Clips(value) => self.clips = Some(value),
            Declaration::Width(value) => self.width = value,
            Declaration::Height(value) => self.height = value,
            Declaration::MaxWidth(value) => self.max_width = value,
            Declaration::MaxHeight(value) => self.max_height = value,
            Declaration::ClipEmpty(value) => self.clip_empty = Some(value),
            Declaration::ClipPathEmpty(value) => self.clip_path_empty = Some(value),
            Declaration::Transform(value) => self.transform = Some(value),
            Declaration::TextNotPaintedWithColor(value) => self.text_not_painted_with_color = Some(value),
        }
    }
}

/// Elements that produce no box at all, by the browser's own stylesheet.
fn is_never_rendered(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "title"
            | "meta"
            | "link"
            | "base"
            | "style"
            | "script"
            | "noscript"
            | "template"
            | "datalist"
            | "param"
            | "source"
            | "track"
            | "area"
            | "rp"
    )
}

/// `c` painted over the opaque colour `under`.
fn blend(c: Rgba, under: Rgba) -> Rgba {
    let mix = |over: u8, below: u8| (f32::from(over) * c.alpha + f32::from(below) * (1.0 - c.alpha)).round() as u8;
    Rgba::opaque(
        mix(c.red, under.red),
        mix(c.green, under.green),
        mix(c.blue, under.blue),
    )
}

/// WCAG relative luminance of an opaque sRGB colour.
fn luminance(color: Rgba) -> f32 {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

/// WCAG contrast ratio of two opaque colours: 1 (identical) to 21 (black on white).
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (first, second) = (luminance(a), luminance(b));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// A legacy colour attribute (`bgcolor`, `text`, `<font color>`): a CSS
/// colour, or six hex digits without the `#`.
fn legacy_color(value: &str) -> Option<Rgba> {
    let value = value.trim();
    let candidates = [value.to_owned(), format!("#{value}")];
    candidates.iter().find_map(|candidate| {
        let mut declarations = Vec::with_capacity(1);
        crate::values::parse_value("color", &mut Parser::new(candidate), &mut declarations);
        match declarations.first() {
            Some(Declaration::Color(Paint::Color(color))) => Some(*color),
            _ => None,
        }
    })
}

struct Cascade<'a> {
    document: &'a Document,
    rules: Rules,
    matcher: Matcher<'a>,
    viewport: Viewport,
    /// The root element's font size, for `rem`.
    root_font_size: f32,
    // Scratch space reused for every element.
    candidates: Vec<u32>,
    matched: Vec<(u32, u32)>,
}

impl Cascade<'_> {
    fn px(&self, length: Option<Length>, font_size: f32, percent_of: f32) -> Option<f32> {
        Some(match length? {
            Length::Px(value) => value,
            Length::Em(value) => value * font_size,
            Length::Rem(value) => value * self.root_font_size,
            Length::Vw(value) => value / 100.0 * self.viewport.width,
            Length::Vh(value) => value / 100.0 * self.viewport.height,
            Length::Percent(fraction) => fraction * percent_of,
        })
    }

    /// The browser's defaults that matter here, and attributes that act as style.
    fn defaults(&self, id: NodeId, tag: &str, specified: &mut Specified) {
        let document = self.document;
        match tag {
            // Form controls do not inherit the surrounding text's font or colours.
            "input" | "button" | "select" | "textarea" => {
                specified.font_size = Some(FontSize::Length(Length::Px(13.333)));
                specified.color = Some(Paint::Color(Rgba::BLACK));
                specified.background = Some(Background::Color(Rgba::WHITE));
            }
            "a" if document.attribute(id, "href").is_some() => {
                specified.color = Some(Paint::Color(Rgba::opaque(0, 0, 238)));
            }
            "mark" => {
                specified.color = Some(Paint::Color(Rgba::BLACK));
                specified.background = Some(Background::Color(Rgba::opaque(255, 255, 0)));
            }
            "body" => {
                if let Some(color) = document.attribute(id, "text").and_then(legacy_color) {
                    specified.color = Some(Paint::Color(color));
                }
            }
            "font" => {
                if let Some(color) = document.attribute(id, "color").and_then(legacy_color) {
                    specified.color = Some(Paint::Color(color));
                }
            }
            _ => {}
        }
        if matches!(tag, "body" | "table" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot") {
            if let Some(color) = document.attribute(id, "bgcolor").and_then(legacy_color) {
                specified.background = Some(Background::Color(color));
            }
        }
        if document.attribute(id, "hidden").is_some() {
            specified.display_none = Some(true);
        }
    }

    /// Runs the cascade for one element: defaults, then author rules by
    /// specificity and order, then the style attribute, then the same again
    /// for `!important`.
    fn specified(&mut self, id: NodeId, tag: &str, is_html: bool) -> Specified {
        let document = self.document;
        let mut specified = Specified::default();
        if is_html {
            self.defaults(id, tag, &mut specified);
        }

        self.candidates.clear();
        self.matched.clear();
        self.rules.candidates(
            tag,
            document.attribute(id, "id"),
            document.attribute(id, "class"),
            &mut self.candidates,
        );
        for &index in &self.candidates {
            let rule = &self.rules.rules[index as usize];
            if self.matcher.matches(&rule.selector, id) {
                self.matched.push((rule.selector.specificity(), index));
            }
        }
        // Rule indexes are in source order, so this is (specificity, order).
        self.matched.sort_unstable();
        self.matched.dedup();

        let inline: Option<Block> = document.attribute(id, "style").map(style_attribute);
        for (_, index) in &self.matched {
            let block = &self.rules.blocks[self.rules.rules[*index as usize].block as usize];
            block.normal.iter().for_each(|declaration| specified.apply(declaration));
        }
        if let Some(block) = &inline {
            block.normal.iter().for_each(|declaration| specified.apply(declaration));
        }
        for (_, index) in &self.matched {
            let block = &self.rules.blocks[self.rules.rules[*index as usize].block as usize];
            block
                .important
                .iter()
                .for_each(|declaration| specified.apply(declaration));
        }
        if let Some(block) = &inline {
            block
                .important
                .iter()
                .for_each(|declaration| specified.apply(declaration));
        }
        specified
    }

    /// Computes one element from its parent's state: what it passes on, and
    /// whether its own text is hidden.
    fn element(&mut self, id: NodeId, parent: Inherited) -> (Inherited, Option<HiddenReason>) {
        if let Some(reason) = parent.subtree {
            return (parent, Some(reason)); // nothing inside can bring it back
        }
        let document = self.document;
        let tag = document.tag(id).unwrap_or_default();
        let is_html = document.namespace(id) == Some(Namespace::Html);
        let hide_subtree = |reason: HiddenReason| {
            let state = Inherited {
                subtree: Some(reason),
                ..parent
            };
            (state, Some(reason))
        };

        if is_html && (is_never_rendered(tag) || (tag == "input" && attribute_is(document, id, "type", "hidden"))) {
            return hide_subtree(HiddenReason::NotRendered);
        }
        if is_html && tag == "dialog" && document.attribute(id, "open").is_none() {
            return hide_subtree(HiddenReason::Display);
        }
        if is_collapsed_details_content(document, id, tag) {
            return hide_subtree(HiddenReason::Display);
        }

        let specified = self.specified(id, tag, is_html);
        let font_size = match specified.font_size {
            Some(FontSize::Length(length)) => self
                .px(Some(length), parent.font_size, parent.font_size)
                .unwrap_or(parent.font_size)
                .max(0.0),
            Some(FontSize::Scale(factor)) => parent.font_size * factor,
            Some(FontSize::Inherit) | None => parent.font_size,
        };
        if document.parent(id) == Some(document.root()) {
            self.root_font_size = font_size;
        }

        if specified.display_none == Some(true) {
            return hide_subtree(HiddenReason::Display);
        }
        if specified.contents_skipped == Some(true) {
            return hide_subtree(HiddenReason::Visibility);
        }
        let opacity = parent.opacity * specified.opacity.unwrap_or(1.0);
        if opacity < MIN_OPACITY {
            return hide_subtree(HiddenReason::Opacity);
        }

        let positioned = specified.positioned == Some(true);
        let (width, height) = (self.viewport.width, self.viewport.height);
        let tiny = |length: Option<Length>| {
            self.px(length, font_size, f32::NAN)
                .is_some_and(|px| px <= CLIPPED_BOX_PX)
        };
        let clipped_box = specified.clips == Some(true)
            && (tiny(specified.width)
                || tiny(specified.height)
                || tiny(specified.max_width)
                || tiny(specified.max_height));
        if clipped_box {
            let state = Inherited {
                subtree: Some(HiddenReason::Clipped),
                tiny_box: true,
                ..parent
            };
            return (state, Some(HiddenReason::Clipped));
        }
        if (positioned && specified.clip_empty == Some(true))
            || specified.clip_path_empty == Some(true)
            || specified.transform == Some(Shift::Collapsed)
        {
            return hide_subtree(HiddenReason::Clipped);
        }

        let far = |length: Option<Length>, percent_of: f32| {
            self.px(length, font_size, percent_of)
                .is_some_and(|px| px <= -OFFSCREEN_PX)
        };
        if (positioned && (far(specified.left, width) || far(specified.top, height)))
            || far(specified.margin_left, width)
            || far(specified.margin_top, width)
            || specified.transform == Some(Shift::Away)
        {
            return hide_subtree(HiddenReason::Offscreen);
        }

        let visibility_hidden = match specified.visibility {
            Some(Some(hidden)) => hidden,
            Some(None) | None => parent.visibility_hidden,
        };
        let indent_hidden = match specified.text_indent {
            Some(Some(indent)) => far(Some(indent), width),
            Some(None) | None => parent.indent_hidden,
        };
        let color = if specified.text_not_painted_with_color == Some(true) {
            None
        } else {
            match specified.color {
                Some(Paint::Color(color)) => Some(color),
                Some(Paint::Unknown) => None,
                Some(Paint::Inherit) | None => parent.color,
            }
        };
        let background = match specified.background {
            Some(Background::Color(own)) if own.alpha >= 0.999 => Some(Rgba::opaque(own.red, own.green, own.blue)),
            Some(Background::Color(own)) => parent.background.map(|under| blend(own, under)),
            Some(Background::Unknown) => None,
            // Nothing of its own: the parent shows through, unless the box is
            // taken out of the flow and may sit over anything.
            Some(Background::None) | None if positioned => None,
            Some(Background::None) | None => parent.background,
        };

        let state = Inherited {
            subtree: None,
            visibility_hidden,
            indent_hidden,
            font_size,
            color,
            background,
            opacity,
            tiny_box: false,
        };
        let verdict = if visibility_hidden {
            Some(HiddenReason::Visibility)
        } else if indent_hidden {
            Some(HiddenReason::Offscreen)
        } else if font_size < MIN_FONT_PX {
            Some(HiddenReason::FontSize)
        } else {
            match (color, background) {
                (Some(ink), _) if ink.alpha < MIN_OPACITY => Some(HiddenReason::Contrast),
                (Some(ink), Some(paper)) if contrast(blend(ink, paper), paper) < MIN_CONTRAST => {
                    Some(HiddenReason::Contrast)
                }
                _ => None,
            }
        };
        (state, verdict)
    }
}

fn attribute_is(document: &Document, id: NodeId, name: &str, expected: &str) -> bool {
    document
        .attribute(id, name)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(expected))
}

/// True for the content of a `<details>` that is not open: everything but its first `<summary>`.
fn is_collapsed_details_content(document: &Document, id: NodeId, tag: &str) -> bool {
    let Some(parent) = document.parent(id) else {
        return false;
    };
    if document.tag(parent) != Some("details") || document.attribute(parent, "open").is_some() {
        return false;
    }
    let first_summary = document
        .children(parent)
        .find(|child| document.tag(*child) == Some("summary"));
    !(tag == "summary" && first_summary == Some(id))
}

/// Visibility from the page's own CSS, without layout: see the module docs for
/// exactly what it recognises. Computed once for a document; it does not
/// follow later changes to the tree.
#[derive(Debug, Clone)]
pub struct StaticStyle {
    /// One code per node, indexed by node id: 0 visible, else a [`HiddenReason`],
    /// with [`TINY_BOX`] added when a box of 1 px or less clips it.
    verdicts: Vec<u8>,
}

impl StaticStyle {
    /// Runs the cascade over `document`.
    ///
    /// The author stylesheets are the page's `<style>` elements plus
    /// `external`: the text of fetched stylesheets, keyed by their `link`
    /// element (see [`stylesheet_links`]). A link that is missing from the
    /// map simply contributes no rules.
    pub fn compute(document: &Document, external: &HashMap<NodeId, String>, viewport: Viewport) -> Self {
        let mut rules = Rules::default();
        let mut budget = MAX_CSS_BYTES;
        for id in document.descendants(document.root()) {
            if document.namespace(id) != Some(Namespace::Html) {
                continue;
            }
            let css = match document.tag(id) {
                Some("style") => {
                    let css_type = document.attribute(id, "type").unwrap_or("").trim();
                    let is_css = css_type.is_empty() || css_type.eq_ignore_ascii_case("text/css");
                    if !is_css || inside(document, id, "template") {
                        continue;
                    }
                    document.text_content(id)
                }
                Some("link") => match external.get(&id) {
                    Some(css) => css.clone(),
                    None => continue,
                },
                _ => continue,
            };
            if !media::matches(document.attribute(id, "media").unwrap_or(""), viewport) || css.len() > budget {
                continue;
            }
            budget -= css.len();
            rules.add_stylesheet(&css, viewport);
        }

        let mut cascade = Cascade {
            document,
            rules,
            matcher: Matcher::new(document),
            viewport,
            root_font_size: 16.0,
            candidates: Vec::new(),
            matched: Vec::new(),
        };
        let mut verdicts = vec![0_u8; document.node_count()];
        let mut ancestors: Vec<(NodeId, Inherited)> = Vec::new();
        for id in document.descendants(document.root()) {
            if !document.is_element(id) {
                continue;
            }
            let parent = document.parent(id);
            while ancestors.last().is_some_and(|(open, _)| Some(*open) != parent) {
                ancestors.pop();
            }
            let inherited = ancestors.last().map_or(Inherited::ROOT, |(_, state)| *state);
            let (state, verdict) = cascade.element(id, inherited);
            let tiny_box = if state.tiny_box { TINY_BOX } else { 0 };
            verdicts[id.get() as usize - 1] = verdict.map_or(0, |reason| reason.code() | tiny_box);
            ancestors.push((id, state));
        }
        Self { verdicts }
    }
}

/// The bit of a verdict that marks text clipped by a box of 1 px or less.
const TINY_BOX: u8 = 0x80;

impl Visibility for StaticStyle {
    fn hidden(&self, element: NodeId) -> Option<HiddenReason> {
        HiddenReason::from_code(self.verdicts.get(element.get() as usize - 1).copied()? & !TINY_BOX)
    }

    fn clipped_by_tiny_box(&self, element: NodeId) -> bool {
        self.verdicts
            .get(element.get() as usize - 1)
            .is_some_and(|verdict| verdict & TINY_BOX != 0)
    }
}
