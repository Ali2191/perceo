//! Words as `find` compares them: the same word in another form, in another
//! spelling, or another word for the same thing.

use std::sync::LazyLock;

use rust_stemmers::{Algorithm, Stemmer};

static ENGLISH: LazyLock<Stemmer> = LazyLock::new(|| Stemmer::create(Algorithm::English));

/// Words that say what kind of answer is wanted rather than what it is about.
/// They are dropped from a query unless nothing else is left.
const STOP_WORDS: &[&str] = &[
    "a",
    "about",
    "according",
    "all",
    "also",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "be",
    "been",
    "besides",
    "by",
    "called",
    "can",
    "date",
    "dates",
    "did",
    "do",
    "does",
    "for",
    "from",
    "give",
    "given",
    "gives",
    "had",
    "has",
    "have",
    "how",
    "i",
    "in",
    "into",
    "is",
    "it",
    "its",
    "listed",
    "many",
    "mentioned",
    "much",
    "name",
    "named",
    "names",
    "of",
    "on",
    "one",
    "or",
    "page",
    "pages",
    "say",
    "says",
    "shown",
    "site",
    "sites",
    "than",
    "that",
    "the",
    "their",
    "there",
    "these",
    "this",
    "those",
    "to",
    "was",
    "website",
    "websites",
    "were",
    "what",
    "when",
    "where",
    "which",
    "who",
    "whom",
    "whose",
    "why",
    "will",
    "with",
    "would",
    "year",
    "years",
];

/// Stop words that carry a question when little else does: "After whom is it
/// named?" They are kept when fewer than [`ENOUGH_TERMS`] other words are left.
const NAMING_WORDS: &[&str] = &["called", "name", "named", "names"];
const ENOUGH_TERMS: usize = 2;

/// Irregular forms a stemmer cannot relate, each with its base form.
const IRREGULAR: &[(&str, &str)] = &[
    ("became", "become"),
    ("began", "begin"),
    ("begun", "begin"),
    ("bought", "buy"),
    ("broke", "break"),
    ("broken", "break"),
    ("brought", "bring"),
    ("built", "build"),
    ("children", "child"),
    ("chose", "choose"),
    ("chosen", "choose"),
    ("drew", "draw"),
    ("drawn", "draw"),
    ("fell", "fall"),
    ("feet", "foot"),
    ("flew", "fly"),
    ("flown", "fly"),
    ("gave", "give"),
    ("grew", "grow"),
    ("grown", "grow"),
    ("held", "hold"),
    ("kept", "keep"),
    ("led", "lead"),
    ("lost", "lose"),
    ("made", "make"),
    ("meant", "mean"),
    ("men", "man"),
    ("met", "meet"),
    ("paid", "pay"),
    ("people", "person"),
    ("ran", "run"),
    ("sent", "send"),
    ("sold", "sell"),
    ("spoke", "speak"),
    ("spoken", "speak"),
    ("stood", "stand"),
    ("taught", "teach"),
    ("thought", "think"),
    ("took", "take"),
    ("taken", "take"),
    ("told", "tell"),
    ("went", "go"),
    ("women", "woman"),
    ("won", "win"),
    ("wrote", "write"),
    ("written", "write"),
];

/// Words that name the same thing on web pages, in groups. A word may be in
/// more than one group. A query word also matches the others of its groups,
/// at a discount.
const SAME_THING: &[&[&str]] = &[
    &[
        "create",
        "creator",
        "design",
        "designer",
        "develop",
        "developer",
        "invent",
        "inventor",
        "author",
        "write",
        "writer",
    ],
    &["found", "founder", "establish", "start", "begin", "create", "launch"],
    &["turn", "transform", "convert"],
    // "How long is it?" is answered by a length.
    &["large", "big", "size", "area"],
    &["long", "length"],
    &["tall", "high", "height", "elevation"],
    &["deep", "depth"],
    &["wide", "width"],
    &["old", "age"],
    &["fast", "speed"],
    &["heavy", "weight", "mass"],
    &["far", "distance"],
    &["compute", "computation", "calculate", "calculation"],
    &["error", "err"],
    &["win", "award", "receive", "recipient"],
];

/// Words that stand for another in a question but mean too much else on a page
/// ("in general terms") to be looked for the other way round.
const ASKED_AS: &[(&str, &str)] = &[("terms", "licence")];

static GROUPS: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| {
    SAME_THING
        .iter()
        .map(|group| group.iter().map(|word| stem(word)).collect())
        .collect()
});

/// One spelling for British and American forms. Both sides of a comparison
/// go through it, so that a word it changes needlessly still matches itself.
fn one_spelling(word: &str) -> Option<String> {
    if !word.is_ascii() || word.len() < 5 {
        return None;
    }
    for (from, to) in [
        ("isation", "ization"),
        ("isations", "izations"),
        ("ise", "ize"),
        ("ised", "ized"),
        ("iser", "izer"),
        ("isers", "izers"),
        ("ises", "izes"),
        ("ising", "izing"),
        ("our", "or"),
        ("ours", "ors"),
        ("oured", "ored"),
        ("ence", "ense"),
        ("ences", "enses"),
        ("encing", "ensing"),
        ("enced", "ensed"),
        ("tre", "ter"),
        ("tres", "ters"),
        ("ogue", "og"),
        ("ogues", "ogs"),
        ("yse", "yze"),
        ("ysed", "yzed"),
        ("ysing", "yzing"),
    ] {
        if let Some(head) = word.strip_suffix(from) {
            return Some(format!("{head}{to}"));
        }
    }
    None
}

/// The stem of one lower-case word.
pub(crate) fn stem(word: &str) -> String {
    if !word.chars().all(char::is_alphabetic) {
        return word.to_owned();
    }
    let base = IRREGULAR
        .iter()
        .find(|(form, _)| *form == word)
        .map_or(word, |(_, base)| *base);
    let spelled = one_spelling(base);
    ENGLISH.stem(spelled.as_deref().unwrap_or(base)).into_owned()
}

/// The parts of an identifier such as `initialValue`, lower-cased; none for a
/// word that does not start in lower case ("JavaScript" is one word).
fn camel_parts(word: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut previous = None;
    for c in word.chars() {
        if c.is_uppercase() && previous.is_some_and(char::is_lowercase) {
            parts.push(String::new());
        }
        if let Some(part) = parts.last_mut() {
            part.extend(c.to_lowercase());
        }
        previous = Some(c);
    }
    if parts.len() == 1 || !word.starts_with(char::is_lowercase) {
        parts.clear();
    }
    parts
}

/// The words of `text`, lower-cased and without possessive endings. A
/// compound ("robots.txt", "e-mail", "snake_case") gives its parts and itself.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if word.is_empty() {
            continue;
        }
        let next = chars.peek().copied();
        if matches!(c, '\'' | '\u{2019}') && next == Some('s') {
            // A possessive: "V8's" is the word "V8".
            chars.next();
        } else if matches!(c, '.' | '-' | '_') && next.is_some_and(char::is_alphanumeric) {
            let mut whole = word.clone();
            whole.push(c);
            whole.extend(
                chars
                    .clone()
                    .take_while(|next| next.is_alphanumeric() || matches!(next, '.' | '-' | '_'))
                    .flat_map(char::to_lowercase),
            );
            let whole = whole.trim_end_matches(['.', '-', '_']).to_owned();
            out.push(std::mem::take(&mut word));
            if out.last() != Some(&whole) {
                out.push(whole);
            }
            continue;
        }
        out.push(std::mem::take(&mut word));
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The stems of the words in a page's `text`. An identifier such as
/// `initialValue` gives its parts too, so that "initial value" finds it.
pub(crate) fn stems(text: &str) -> Vec<String> {
    let mut stems: Vec<String> = split(text).iter().map(|word| stem(word)).collect();
    if text.contains(char::is_uppercase) {
        let parts = text.split(|c: char| !c.is_alphanumeric()).flat_map(camel_parts);
        stems.extend(parts.map(|part| stem(&part)));
    }
    stems
}

/// One word of a query.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Term {
    pub(crate) stem: String,
    /// Other words for the same thing.
    also: Vec<String>,
    /// For a decade ("1940s"), the first three digits of its years.
    decade: Option<String>,
}

/// How well a word of the page matches a word of the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Match {
    /// The same word, perhaps in another form or spelling.
    Same,
    /// Another word for the same thing.
    Alike,
}

impl Term {
    fn new(word: &str) -> Self {
        let stem = stem(word);
        let mut also: Vec<String> = GROUPS
            .iter()
            .filter(|group| group.contains(&stem))
            .flatten()
            .filter(|other| **other != stem)
            .cloned()
            .collect();
        also.extend(
            ASKED_AS
                .iter()
                .filter(|(asked, _)| *asked == word)
                .map(|(_, meant)| self::stem(meant)),
        );
        also.sort_unstable();
        also.dedup();
        let decade = word
            .strip_suffix("0s")
            .filter(|head| head.len() == 3 && head.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_owned);
        Self { stem, also, decade }
    }

    /// Whether the page's word `stem` is this word, or one like it.
    pub(crate) fn matches(&self, stem: &str) -> Option<Match> {
        if self.stem == stem {
            return Some(Match::Same);
        }
        let in_decade = self.decade.as_ref().is_some_and(|decade| {
            stem.len() == 4 && stem.starts_with(decade.as_str()) && stem.bytes().all(|b| b.is_ascii_digit())
        });
        let agent = |longer: &str, shorter: &str| {
            longer
                .strip_prefix(shorter)
                .is_some_and(|rest| matches!(rest, "er" | "or"))
                && shorter.len() >= 4
        };
        let does_it = agent(stem, &self.stem) || agent(&self.stem, stem); // "leader" and "lead"
        (in_decade || does_it || self.also.iter().any(|other| other == stem)).then_some(Match::Alike)
    }
}

/// The query's words without the stop words (with some or all of them, if
/// little or nothing else is left).
pub(crate) fn query_terms(query: &str) -> Vec<Term> {
    let all = split(query);
    let kept: Vec<Term> = all
        .iter()
        .filter(|word| !STOP_WORDS.contains(&word.as_str()))
        .map(|word| Term::new(word))
        .collect();
    if kept.len() >= ENOUGH_TERMS {
        return kept;
    }
    let with_naming_words: Vec<Term> = all
        .iter()
        .filter(|word| !STOP_WORDS.contains(&word.as_str()) || NAMING_WORDS.contains(&word.as_str()))
        .map(|word| Term::new(word))
        .collect();
    if with_naming_words.is_empty() {
        all.iter().map(|word| Term::new(word)).collect()
    } else {
        with_naming_words
    }
}

/// The letters a query asks to spell out: "What does the abbreviation CPU
/// stand for?" asks for `cpu`.
pub(crate) fn asked_acronym(query: &str) -> Option<String> {
    let lower = query.to_lowercase();
    if ![
        "stand for",
        "stands for",
        "abbreviat",
        "acronym",
        "short for",
        "spelled out",
    ]
    .iter()
    .any(|asking| lower.contains(asking))
    {
        return None;
    }
    query
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| word.len() >= 2 && word.chars().all(|c| c.is_ascii_uppercase()))
        .map(str::to_lowercase)
}

/// Whether `text` holds words whose first letters spell `letters` (lower case),
/// in order: "central processing unit" for `cpu`. A capital inside a word
/// starts a new word ("HyperText"), and small words may be skipped.
pub(crate) fn spells_out(text: &str, letters: &str) -> bool {
    let mut words: Vec<String> = Vec::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let shouted = word.chars().all(|c| !c.is_lowercase());
        let mut part = String::new();
        for c in word.chars() {
            if c.is_uppercase() && !shouted && !part.is_empty() {
                words.push(std::mem::take(&mut part).to_lowercase());
            }
            part.push(c);
        }
        words.push(part.to_lowercase());
    }
    let letters: Vec<char> = letters.chars().collect();
    (0..words.len()).any(|start| {
        let mut wanted = letters.iter();
        let mut next = wanted.next();
        for (offset, word) in words[start..].iter().enumerate() {
            let Some(letter) = next else { return true };
            if word.chars().count() > 1 && word.starts_with(*letter) {
                next = wanted.next();
            } else if offset == 0 || !matches!(word.as_str(), "of" | "and" | "the" | "for" | "to" | "in") {
                return false;
            }
        }
        next.is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &str, b: &str) -> Option<Match> {
        Term::new(a).matches(&stem(b))
    }

    #[test]
    fn a_text_is_split_into_words_and_compounds() {
        assert_eq!(split("V8's Optimizing compilers"), ["v8", "optimizing", "compilers"]);
        assert_eq!(
            split("the robots.txt file"),
            ["the", "robots", "robots.txt", "txt", "file"]
        );
        assert_eq!(split("e-mail us."), ["e", "e-mail", "mail", "us"]);
        assert_eq!(
            split("Z\u{fc}rich Stra\u{df}e 12"),
            ["z\u{fc}rich", "stra\u{df}e", "12"]
        );
        assert!(split(" \u{2026} ").is_empty());
    }

    #[test]
    fn forms_and_spellings_of_a_word_are_the_same_word() {
        for (a, b) in [
            ("learning", "learn"),
            ("validated", "validation"),
            ("written", "write"),
            ("women", "woman"),
            ("libraries", "library"),
            ("licence", "license"),
            ("organisation", "organization"),
            ("colours", "color"),
            ("centre", "center"),
            ("catalogue", "catalog"),
        ] {
            assert_eq!(same(a, b), Some(Match::Same), "{a} and {b}");
            assert_eq!(same(b, a), Some(Match::Same), "{b} and {a}");
        }
        assert_eq!(same("hour", "or"), None);
        assert_eq!(same("robots.txt", "robots"), None);
    }

    #[test]
    fn words_for_the_same_thing_are_alike() {
        for (a, b) in [
            ("created", "designed"),
            ("founded", "founder"),
            ("leader", "led"),
            ("terms", "licence"),
            ("turns", "transforms"),
            ("1940s", "1945"),
        ] {
            assert_eq!(same(a, b), Some(Match::Alike), "{a} and {b}");
        }
        assert_eq!(
            same("licence", "terms"),
            None,
            "\"in general terms\" is not about a licence"
        );
        assert_eq!(same("1940s", "1951"), None);
        assert_eq!(same("designed", "found"), None, "groups do not chain");
    }

    #[test]
    fn questions_lose_their_question_words() {
        let words = |query: &str| query_terms(query).into_iter().map(|term| term.stem).collect::<Vec<_>>();
        assert_eq!(words("What is V8's bytecode called?"), ["v8", "bytecod"]);
        assert_eq!(words("Who is it?"), ["who", "is", "it"], "nothing else to go on");
    }

    #[test]
    fn an_abbreviation_is_asked_about_only_in_so_many_words() {
        assert_eq!(
            asked_acronym("What does the abbreviation CPU stand for?").as_deref(),
            Some("cpu")
        );
        assert_eq!(asked_acronym("What does Redis stand for?"), None);
        assert_eq!(asked_acronym("Which CPU does it need?"), None);
    }

    #[test]
    fn initials_spell_out_an_abbreviation() {
        assert!(spells_out("by using a central processing unit, and", "cpu"));
        assert!(spells_out("HyperText Markup Language", "html"));
        assert!(spells_out("a write-ahead log file", "wal"));
        assert!(spells_out("the Department of Defense", "dd"));
        assert!(!spells_out("the CPU is a central part", "cpu"));
        assert!(!spells_out("central unit", "cpu"));
    }

    #[test]
    fn an_identifier_is_found_by_its_parts_and_a_name_is_one_word() {
        assert_eq!(stems("initialValue is"), ["initialvalu", "is", "initi", "valu"]);
        assert_eq!(stems("JavaScript"), ["javascript"]);
        assert_eq!(stems("TCP port"), ["tcp", "port"]);
    }

    #[test]
    fn a_question_word_is_kept_when_it_carries_the_question() {
        let terms = |query: &str| -> Vec<String> { query_terms(query).into_iter().map(|term| term.stem).collect() };
        assert_eq!(terms("After whom is it named?"), ["after", "name"]);
        assert_eq!(terms("What is the largest moon called?"), ["largest", "moon"]);
        assert_eq!(terms("What is it?"), ["what", "is", "it"]);
    }
}
