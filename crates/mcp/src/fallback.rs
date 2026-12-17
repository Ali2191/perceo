//! The fallback rule: when a page has been read both statically and with
//! its scripts, which reading the agent gets.
//!
//! Decided on 14 Dec 2026, before results were seen, and never tuned after:
//! **the script run is used only if it keeps at least half of the static
//! page's text and has no uncaught script errors that replaced the server
//! HTML; otherwise the static reading is returned.**
//!
//! In code:
//!
//! * *kept* is the script reading's word count over the static reading's,
//!   capped at 1: the amount of text kept, which is what the 14 Dec sweeps
//!   that motivated the rule compared (crates.io 16 words statically, 489
//!   with scripts; a framework that failed to hydrate, a few words of error
//!   state). A static reading with no words keeps everything. Word overlap
//!   was tried first and dropped before any real page was measured: an
//!   empty shell's placeholder ("Loading") is replaced by its content, so
//!   by overlap every such page would have lost all its static text.
//! * *errors replaced the server HTML* means the run had at least one
//!   uncaught error (an exception or an unhandled rejection) **and** its
//!   reading has fewer words than the static one: the scripts failed and the
//!   page lost text, which is what a framework that fails to hydrate and
//!   shows its error state looks like. A run whose only errors come from,
//!   say, an analytics script, and whose page grew, is not penalised.

use perceo_css::StaticStyle;
use perceo_dom::Document;
use perceo_net::Url;
use perceo_snapshot::{Level, Options};

/// The least share of the static text a script reading must keep.
pub const KEEP_AT_LEAST: f64 = 0.5;

/// The comparison of two readings of one page and its verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    /// Share of the static reading's words the script reading keeps, 0 to 1.
    pub kept: f64,
    /// Words in the static reading.
    pub static_words: usize,
    /// Words in the script reading.
    pub script_words: usize,
    /// Uncaught errors in the script run.
    pub errors: usize,
    /// The verdict: true to use the script reading.
    pub use_scripts: bool,
}

impl Judgement {
    /// One phrase for the agent: which reading it gets and why.
    pub fn describe(&self) -> String {
        let percent = (self.kept * 100.0).round();
        if self.use_scripts {
            format!(
                "read with scripts ({} words; {percent}% of the {} static words kept)",
                self.script_words, self.static_words
            )
        } else if self.kept < KEEP_AT_LEAST {
            format!(
                "read statically: with scripts the page kept only {percent}% of its text, so the server's page is used"
            )
        } else {
            format!(
                "read statically: scripts failed with {} uncaught error(s) and the page lost text, so the server's page is used",
                self.errors
            )
        }
    }
}

/// How many words a reading has (runs of letters and digits).
fn word_count(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .count()
}

/// Applies the rule to the text of a static reading and of a script
/// reading, given the script run's uncaught errors.
pub fn judge(static_text: &str, script_text: &str, uncaught_errors: usize) -> Judgement {
    let static_words = word_count(static_text);
    let script_words = word_count(script_text);
    let kept = if static_words == 0 {
        1.0
    } else {
        (script_words as f64 / static_words as f64).min(1.0)
    };
    let errors_replaced_html = uncaught_errors > 0 && script_words < static_words;
    Judgement {
        kept,
        static_words,
        script_words,
        errors: uncaught_errors,
        use_scripts: kept >= KEEP_AT_LEAST && !errors_replaced_html,
    }
}

/// The whole visible text of a page, navigation included, without the
/// snapshot's header: what the fallback rule compares.
pub fn reading_text(document: &Document, style: &StaticStyle, url: &Url) -> String {
    let full = perceo_snapshot::snapshot(
        document,
        style,
        url.as_str(),
        &Options {
            level: Level::Text,
            budget: None,
            max_links: None,
            expand_navigation: true,
            ..Options::default()
        },
    );
    full.text.lines().skip(3).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_grows_with_scripts_uses_them() {
        let verdict = judge("Loading", "Loading done: serde 1.0.228, 500M downloads", 0);
        assert!(verdict.use_scripts);
        assert_eq!(verdict.kept, 1.0);
        assert!(verdict.describe().starts_with("read with scripts"));
    }

    #[test]
    fn an_empty_static_page_keeps_everything() {
        let verdict = judge("", "Hello", 3);
        assert_eq!(verdict.kept, 1.0);
        assert!(verdict.use_scripts, "nothing was lost, so errors do not count");
    }

    #[test]
    fn half_the_words_is_the_line() {
        // A shell whose placeholder is replaced keeps everything it needs.
        assert!(judge("Loading", "Widget app: the widget costs 17 dollars", 0).use_scripts);
        // 4 static words; 2 left is half.
        assert!(judge("a b c d", "x y", 0).use_scripts);
        let lost = judge("a b c d", "x", 0);
        assert!(!lost.use_scripts);
        assert_eq!(lost.kept, 0.25);
        assert!(lost.describe().contains("kept only 25%"));
        // Punctuation splits words.
        assert_eq!(judge("Price: $10", "price 10", 0).kept, 1.0);
    }

    #[test]
    fn uncaught_errors_count_only_when_the_page_lost_text() {
        let static_text = "Guardian news world politics sport culture opinion";
        // Hydration failed: an error page that keeps most words but is shorter.
        let replaced = judge(static_text, "Guardian news world politics sport", 2);
        assert!(replaced.kept >= KEEP_AT_LEAST);
        assert!(!replaced.use_scripts);
        assert!(replaced.describe().contains("2 uncaught error(s)"));
        // An analytics script threw, the page grew: scripts are used.
        let grew = judge(static_text, &format!("{static_text} live scores"), 1);
        assert!(grew.use_scripts);
        // Shorter but no errors: the share kept decides.
        assert!(judge(static_text, "Guardian news world politics sport", 0).use_scripts);
    }
}
