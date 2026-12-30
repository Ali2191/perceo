//! Selectors and visibility: which text on a page would a human actually see?
//!
//! A model treats everything it reads as possibly relevant, so text that a
//! page shows to no human (white on white, `display:none`, a zero font size)
//! is a way to give an agent instructions behind its user's back. The snapshot
//! layer keeps such text out of what the model reads and reports it. This
//! crate is how it knows.
//!
//! The answer comes through one trait, [`Visibility`], so that the engine
//! behind it can change:
//!
//! * **now**: [`StaticStyle`], a small cascade over the properties that hide
//!   text, read from `<style>` elements, `style` attributes and fetched
//!   stylesheets. Selector parsing and matching are Servo's (`selectors`,
//!   `cssparser`). No layout: see [`style`](StaticStyle) for what that misses.
//! * **later**: Stylo for computed style and Taffy for geometry, lazily, only
//!   for the nodes a snapshot is about to print.

mod media;
pub mod selector;
mod sheet;
mod style;
mod values;

use perceo_dom::NodeId;

pub use media::{matches as media_matches, Viewport};
pub use style::{stylesheet_links, StaticStyle, StylesheetLink};

/// Why the text of an element is not visible to a human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HiddenReason {
    /// The element is never rendered whatever its style: `script`, `style`,
    /// `template`, `head` and the like. Not hidden *text* in any useful sense;
    /// reported separately so that callers can leave it out without comment.
    NotRendered,
    /// `display:none`, the `hidden` attribute, or collapsed `<details>`.
    Display,
    /// `visibility:hidden`, or inside `content-visibility:hidden`.
    Visibility,
    /// Faded to nothing.
    Opacity,
    /// Moved outside the page.
    Offscreen,
    /// Clipped to nothing.
    Clipped,
    /// A font size too small to read.
    FontSize,
    /// The same colour as its background, or transparent.
    Contrast,
}

impl HiddenReason {
    /// A short lower-case name for reports (`display`, `offscreen`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotRendered => "not-rendered",
            Self::Display => "display",
            Self::Visibility => "visibility",
            Self::Opacity => "opacity",
            Self::Offscreen => "offscreen",
            Self::Clipped => "clipped",
            Self::FontSize => "font-size",
            Self::Contrast => "contrast",
        }
    }

    pub(crate) fn code(self) -> u8 {
        self as u8 + 1
    }

    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => Self::NotRendered,
            2 => Self::Display,
            3 => Self::Visibility,
            4 => Self::Opacity,
            5 => Self::Offscreen,
            6 => Self::Clipped,
            7 => Self::FontSize,
            8 => Self::Contrast,
            _ => return None,
        })
    }
}

/// Answers, for the elements of one document, whether a human would see them.
pub trait Visibility {
    /// `None` if text directly inside `element` is visible; otherwise why it
    /// is not. Also `None` for ids that are not elements of the document.
    fn hidden(&self, element: NodeId) -> Option<HiddenReason>;

    /// True if the text directly inside `element` is hidden because a box of
    /// 1 px or less with clipping overflow holds it: the screen-reader-only
    /// idiom (`sr-only`), whose text assistive technology reads. Its
    /// [`hidden`](Self::hidden) reason is [`HiddenReason::Clipped`]. False for
    /// every other way of hiding, including the other kinds of clipping.
    fn clipped_by_tiny_box(&self, _element: NodeId) -> bool {
        false
    }
}
