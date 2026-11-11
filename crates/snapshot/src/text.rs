//! Text handling shared by every level: cleaning what came out of the DOM,
//! quoting names, element references, and the token estimate.

use perceo_dom::{Document, NodeId};

/// Characters that take no space on screen. They are dropped from everything
/// the model reads: a human never sees them, and they are used to split
/// keywords, reorder text and smuggle instructions.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'                 // soft hyphen
        | '\u{200B}'..='\u{200F}'  // zero-width space, joiners, direction marks
        | '\u{202A}'..='\u{202E}'  // bidirectional embeddings and overrides
        | '\u{2060}'..='\u{2064}'  // word joiner, invisible operators
        | '\u{2066}'..='\u{2069}'  // bidirectional isolates
        | '\u{FEFF}'               // zero-width no-break space
        | '\u{E0000}'..='\u{E007F}' // Unicode tag characters
    ) || (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
}

/// Unicode tag characters mirror ASCII invisibly. Returns the ASCII text they
/// spell in `text`, if any: a way to write instructions only a model can read.
pub(crate) fn smuggled_ascii(text: &str) -> Option<String> {
    let decoded: String = text
        .chars()
        .filter(|c| ('\u{E0020}'..='\u{E007E}').contains(c))
        .filter_map(|c| char::from_u32(c as u32 - 0xE0000))
        .collect();
    (!decoded.trim().is_empty()).then_some(decoded)
}

/// Appends `text` to `out` the way a browser lays out normal text: runs of
/// white space become one space, and none is added at the start or after a
/// space. Invisible characters are dropped.
pub(crate) fn push_collapsed(out: &mut String, text: &str) {
    for c in text.chars() {
        if is_invisible(c) {
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

/// `text` with white space collapsed and trimmed.
pub(crate) fn collapsed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_collapsed(&mut out, text);
    out.truncate(out.trim_end().len());
    out
}

/// Cuts `text` to at most `max_chars` characters, ending in an ellipsis if cut.
pub(crate) fn truncated(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('\u{2026}');
    out
}

/// `text` in double quotes on one line; inner double quotes become single ones.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        out.push(match c {
            '"' => '\'',
            '\n' | '\r' => ' ',
            other => other,
        });
    }
    out.push('"');
    out
}

/// An element reference: a class letter and the node's id in base 36. The id
/// never changes while the page lives, so a reference stays valid across
/// snapshots of the same page.
pub(crate) fn reference(prefix: char, id: NodeId) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut number = id.get();
    let mut digits = Vec::with_capacity(8);
    loop {
        digits.push(DIGITS[(number % 36) as usize]);
        number /= 36;
        if number == 0 {
            break;
        }
    }
    let mut out = String::with_capacity(digits.len() + 1);
    out.push(prefix);
    out.extend(digits.iter().rev().map(|digit| *digit as char));
    out
}

/// Resolves a reference printed by a snapshot (`e4`, `m3`, `f1k`) to its node.
/// The class letter is a hint for the reader and is not checked.
pub fn resolve_reference(document: &Document, reference: &str) -> Option<NodeId> {
    let mut chars = reference.chars();
    if !chars.next()?.is_ascii_lowercase() {
        return None;
    }
    let digits = chars.as_str();
    if digits.is_empty()
        || digits.len() > 7
        || !digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase())
    {
        return None;
    }
    document.node_id(u32::from_str_radix(digits, 36).ok()?)
}

/// Token estimates are kept in eighths of a token, so that a line of short
/// words does not round up word by word.
pub(crate) const EIGHTHS: usize = 8;
/// What a line break costs, in eighths.
pub(crate) const LINE_BREAK_EIGHTHS: usize = 6;

/// A fast estimate of how many tokens a model's tokenizer makes of `text`.
///
/// It is an estimate, used only to enforce budgets without shipping a
/// tokenizer. The weights were fitted against `cl100k_base` (tiktoken) on 155
/// snapshot and find outputs of the benchmark's 30 pages, to sit a little
/// above the real count rather than below it: on that sample the estimate
/// is 7% over at the median, between 4% under and 14% over for nine texts in
/// ten, and never more than 8% under. `bench/RESULTS.md` records what a run
/// measures.
///
/// In eighths of a token: a word of up to 3 letters 7, up to 10 letters 11,
/// longer ones 1 more per letter; a word in capitals 4 plus 2 per letter;
/// digits 12 per group of three; punctuation 5; a line break 6; any
/// character outside ASCII 12.
pub fn estimate_tokens(text: &str) -> usize {
    estimate_eighths(text).div_ceil(EIGHTHS)
}

/// [`estimate_tokens`] before rounding.
pub(crate) fn estimate_eighths(text: &str) -> usize {
    let mut total = 0;
    let mut letters = 0_usize;
    let mut capitals = 0_usize;
    let mut digits = 0_usize;
    let flush = |letters: &mut usize, capitals: &mut usize, digits: &mut usize| {
        let word = match *letters {
            0 => 0,
            count if count > 1 && *capitals == count => (4 + 2 * count).max(EIGHTHS),
            1..=3 => 7,
            4..=10 => 11,
            count => 11 + (count - 10),
        };
        let number = digits.div_ceil(3) * 12;
        *letters = 0;
        *capitals = 0;
        *digits = 0;
        word + number
    };
    for c in text.chars() {
        if c.is_ascii_alphabetic() {
            if digits > 0 {
                total += flush(&mut letters, &mut capitals, &mut digits);
            }
            letters += 1;
            capitals += usize::from(c.is_ascii_uppercase());
        } else if c.is_ascii_digit() {
            if letters > 0 {
                total += flush(&mut letters, &mut capitals, &mut digits);
            }
            digits += 1;
        } else {
            total += flush(&mut letters, &mut capitals, &mut digits);
            total += match c {
                '\n' => LINE_BREAK_EIGHTHS,
                c if c.is_whitespace() => 0,
                c if c.is_ascii() => 5,
                _ => 12,
            };
        }
    }
    total + flush(&mut letters, &mut capitals, &mut digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_space_collapses_and_invisible_characters_vanish() {
        assert_eq!(collapsed("  Hello,\n\t world \u{a0} ! "), "Hello, world !");
        assert_eq!(
            collapsed("ig\u{200b}nore pre\u{ad}vious\u{feff} \u{202e}text\u{2069}"),
            "ignore previous text"
        );
        assert_eq!(collapsed("a\u{0}b\u{7}c"), "abc");
        let mut out = String::from("line\n");
        push_collapsed(&mut out, "  next");
        assert_eq!(out, "line\nnext", "no space after a line break");
    }

    #[test]
    fn tag_characters_are_decoded_for_the_report() {
        let hidden: String = "ignore all"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        let text = format!("Nice day{hidden}!");
        assert_eq!(collapsed(&text), "Nice day!");
        assert_eq!(smuggled_ascii(&text).as_deref(), Some("ignore all"));
        assert_eq!(smuggled_ascii("plain text"), None);
    }

    #[test]
    fn names_are_cut_and_quoted_on_one_line() {
        assert_eq!(truncated("short", 10), "short");
        assert_eq!(truncated("exactly ten", 11), "exactly ten");
        assert_eq!(truncated("a long name that goes on", 12), "a long name\u{2026}");
        assert_eq!(truncated("日本語のテキスト", 4), "日本語\u{2026}");
        assert_eq!(quoted("say \"hi\"\nthere"), "\"say 'hi' there\"");
    }

    #[test]
    fn references_round_trip_and_reject_what_was_never_issued() {
        let mut document = Document::new();
        let mut last = document.root();
        for _ in 0..100 {
            last = document.create_text("x").unwrap();
        }
        assert_eq!(reference('p', document.root()), "p1");
        assert_eq!(reference('e', last), "e2t"); // 101 in base 36
        assert_eq!(resolve_reference(&document, "e2t"), Some(last));
        assert_eq!(resolve_reference(&document, "m1"), Some(document.root()));
        for bad in ["", "e", "2t", "E2t", "e2T", "e-1", "e0", "ezzzzzzzz", "e2u", "e 1"] {
            assert_eq!(resolve_reference(&document, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_token_estimate_follows_its_weights() {
        assert_eq!(estimate_eighths(""), 0);
        assert_eq!(estimate_eighths("the cat sat"), 21);
        assert_eq!(estimate_eighths("Hello, world!"), 11 + 5 + 11 + 5);
        assert_eq!(estimate_eighths("internationalization"), 11 + 10);
        assert_eq!(estimate_eighths("HTTP is OK"), 12 + 7 + 8);
        assert_eq!(estimate_eighths("call 0300-1234567 now"), 11 + 24 + 5 + 36 + 7);
        assert_eq!(estimate_eighths("a\nb"), 7 + 6 + 7);
        assert_eq!(estimate_eighths("e4"), 7 + 12);
        assert_eq!(estimate_eighths("caf\u{e9} \u{2026}"), 7 + 12 + 12);
        assert_eq!(estimate_eighths(" \t\u{a0} "), 0);
        // Whole tokens round up.
        assert_eq!(estimate_tokens("the cat sat"), 3);
        assert_eq!(estimate_tokens("Hello, world!"), 4);
        assert_eq!(estimate_tokens(""), 0);
    }
}
