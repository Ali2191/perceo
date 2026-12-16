//! What a tool result costs the model that reads it, printed under it.
//!
//! The count is made with `cl100k_base`, the encoding `bench/agent` counts
//! every engine's output with, so a number an agent sees and a number in
//! `bench/RESULTS.md` mean the same thing. Other models' tokenizers differ
//! by some percent; the line names its encoding for that reason.

use std::sync::LazyLock;

use tiktoken_rs::CoreBPE;

/// Building the encoder takes a noticeable moment, so it is built once, on
/// first use (the server does that on a thread of its own when it starts).
static ENCODING: LazyLock<Option<CoreBPE>> = LazyLock::new(|| tiktoken_rs::cl100k_base().ok());

/// Builds the encoder now, so that the first answer does not wait for it.
pub(crate) fn prepare() {
    LazyLock::force(&ENCODING);
}

/// `text` with a last line saying how many tokens the text above it is. The
/// line does not count itself.
pub(crate) fn with_count(mut text: String) -> String {
    // The vocabulary is compiled in, so this cannot fail in practice; if it
    // did, an answer without its count is better than no answer.
    let Some(encoding) = ENCODING.as_ref() else {
        return text;
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let count = encoding.encode_ordinary(&text).len();
    text.push_str(&format!("tokens {count} (cl100k)"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected counts are Python tiktoken's, which the benchmarks use.
    #[test]
    fn counts_match_the_benchmarks_tokenizer() {
        for (text, expected) in [
            ("hello world\n", 3),
            (
                "page p1 · read statically\n e22m link \"edit\" -> example.com/a?b=c\n",
                22,
            ),
            ("Zürich 東京 🦀 <|endoftext|>\n", 15),
        ] {
            let counted = with_count(text.to_owned());
            assert_eq!(counted, format!("{text}tokens {expected} (cl100k)"));
        }
    }

    #[test]
    fn the_count_starts_a_line_of_its_own() {
        assert_eq!(with_count(String::from("closed p1")).lines().count(), 2);
        assert_eq!(with_count(String::new()), "tokens 0 (cl100k)");
    }
}
