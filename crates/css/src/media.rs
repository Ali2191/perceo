//! Media queries, evaluated once against the fixed environment the engine
//! presents: a 1280 x 720 screen, light colour scheme, a mouse, no printing.
//!
//! A query the evaluator does not understand does not match, which is what a
//! browser does with a query it cannot parse.

use cssparser::{Delimiter, Parser, Token};

/// The environment media queries are answered for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Width in CSS pixels.
    pub width: f32,
    /// Height in CSS pixels.
    pub height: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

/// True if the media query list in `text` (the value of a `media` attribute)
/// matches. An empty list matches.
pub fn matches(text: &str, viewport: Viewport) -> bool {
    query_list(&mut Parser::new(text), viewport)
}

/// Evaluates a comma-separated media query list, consuming `input`.
pub(crate) fn query_list(input: &mut Parser<'_>, viewport: Viewport) -> bool {
    if input.is_exhausted() {
        return true;
    }
    let mut any = false;
    loop {
        let matched = input
            .parse_until_before(Delimiter::Comma, |query| {
                let outcome = media_query(query, viewport);
                while query.next().is_ok() {} // whatever a failed parse left behind
                Ok::<_, cssparser::ParseError<()>>(outcome)
            })
            .unwrap_or(None);
        any |= matched == Some(true);
        if input.next().is_err() {
            return any; // no comma: end of the list
        }
    }
}

/// `[not|only]? <type> [and <condition>]*`, or a bare condition. `None` if not understood.
fn media_query(input: &mut Parser<'_>, viewport: Viewport) -> Option<bool> {
    let start = input.state();
    let first = match input.next() {
        Ok(Token::Ident(word)) => word.to_ascii_lowercase(),
        _ => {
            input.reset(&start);
            return condition(input, viewport);
        }
    };
    let (negated, media_type) = match first.as_str() {
        "not" | "only" => match input.next() {
            Ok(Token::Ident(word)) => (first == "not", word.to_ascii_lowercase()),
            // `not (condition)`: the negation belongs to the condition.
            _ if first == "not" => {
                input.reset(&start);
                return condition(input, viewport);
            }
            _ => return None,
        },
        _ => (false, first),
    };
    // print, speech and the deprecated types never match.
    let mut result = matches!(media_type.as_str(), "all" | "screen");
    if !input.is_exhausted() {
        input.expect_ident_matching("and").ok()?;
        result &= condition_without_or(input, viewport)?;
    }
    Some(result != negated)
}

/// `not <in-parens>` or `<in-parens> [and|or <in-parens>]*`.
fn condition(input: &mut Parser<'_>, viewport: Viewport) -> Option<bool> {
    if input.try_parse(|input| input.expect_ident_matching("not")).is_ok() {
        let inner = in_parens(input, viewport)?;
        return input.is_exhausted().then_some(!inner);
    }
    let mut result = in_parens(input, viewport)?;
    let mut joiner: Option<bool> = None; // Some(true) = and, Some(false) = or
    while !input.is_exhausted() {
        let is_and = match input.next() {
            Ok(Token::Ident(word)) if word.eq_ignore_ascii_case("and") => true,
            Ok(Token::Ident(word)) if word.eq_ignore_ascii_case("or") => false,
            _ => return None,
        };
        if joiner.is_some_and(|previous| previous != is_and) {
            return None; // `and` and `or` cannot be mixed at one level
        }
        joiner = Some(is_and);
        let next = in_parens(input, viewport)?;
        result = if is_and { result && next } else { result || next };
    }
    Some(result)
}

/// Like [`condition`] but after a media type, where `or` is not allowed.
fn condition_without_or(input: &mut Parser<'_>, viewport: Viewport) -> Option<bool> {
    let mut result = if input.try_parse(|input| input.expect_ident_matching("not")).is_ok() {
        !in_parens(input, viewport)?
    } else {
        in_parens(input, viewport)?
    };
    while !input.is_exhausted() {
        input.expect_ident_matching("and").ok()?;
        result &= in_parens(input, viewport)?;
    }
    Some(result)
}

/// `( <condition> )` or `( <feature> )`.
fn in_parens(input: &mut Parser<'_>, viewport: Viewport) -> Option<bool> {
    input.expect_parenthesis_block().ok()?;
    input
        .parse_nested_block(|block| {
            let start = block.state();
            let outcome = match feature(block, viewport) {
                Some(value) if block.is_exhausted() => Some(value),
                _ => {
                    block.reset(&start);
                    condition(block, viewport)
                }
            };
            while block.next().is_ok() {}
            Ok::<_, cssparser::ParseError<()>>(outcome)
        })
        .ok()
        .flatten()
}

/// A length in a media query, in CSS pixels (`em` and `rem` are 16 px there).
fn length_px(token: &Token<'_>) -> Option<f32> {
    match token {
        Token::Dimension { value, unit, .. } => {
            let scale = match unit.to_ascii_lowercase().as_str() {
                "px" => 1.0,
                "em" | "rem" => 16.0,
                "pt" => 4.0 / 3.0,
                "in" => 96.0,
                "cm" => 96.0 / 2.54,
                "mm" => 96.0 / 25.4,
                _ => return None,
            };
            Some(value * scale)
        }
        Token::Number { value, .. } if *value == 0.0 => Some(0.0),
        _ => None,
    }
}

/// One media feature: `name`, `name: value`, or the range form `name >= value`.
fn feature(input: &mut Parser<'_>, viewport: Viewport) -> Option<bool> {
    let first = input.next().ok()?.clone();
    let Token::Ident(name) = &first else {
        // `600px <= width`: the same comparison, mirrored.
        let value = length_px(&first)?;
        let operator = comparison(input)?;
        let name = input.expect_ident().ok()?.to_ascii_lowercase();
        let actual = dimension_of(&name, viewport)?;
        return Some(operator.mirrored().holds(actual, value));
    };
    let name = name.to_ascii_lowercase();
    if input.is_exhausted() {
        // Boolean context: true if the feature's value is not zero or `none`.
        return match name.as_str() {
            "width" | "height" | "color" | "hover" | "any-hover" | "pointer" | "any-pointer" | "resolution"
            | "aspect-ratio" | "orientation" | "update" | "scripting" => Some(true),
            "monochrome"
            | "grid"
            | "forced-colors"
            | "inverted-colors"
            | "prefers-reduced-motion"
            | "prefers-contrast"
            | "prefers-reduced-transparency"
            | "prefers-reduced-data" => Some(false),
            _ => None,
        };
    }
    if input.try_parse(Parser::expect_colon).is_err() {
        let operator = comparison(input)?;
        let value = length_px(input.next().ok()?)?;
        return Some(operator.holds(dimension_of(&name, viewport)?, value));
    }

    let (bound, base) = match name.as_str() {
        _ if name.starts_with("min-") => (Some(Comparison::AtLeast), &name[4..]),
        _ if name.starts_with("max-") => (Some(Comparison::AtMost), &name[4..]),
        _ => (None, name.as_str()),
    };
    if let Some(actual) = dimension_of(base, viewport) {
        let value = length_px(input.next().ok()?)?;
        return Some(bound.unwrap_or(Comparison::Equal).holds(actual, value));
    }
    if matches!(base, "resolution" | "-webkit-device-pixel-ratio" | "device-pixel-ratio") {
        // One device pixel per CSS pixel.
        let dppx = match input.next().ok()? {
            Token::Number { value, .. } => *value,
            Token::Dimension { value, unit, .. } => match unit.to_ascii_lowercase().as_str() {
                "dppx" | "x" => *value,
                "dpi" => value / 96.0,
                "dpcm" => value * 2.54 / 96.0,
                _ => return None,
            },
            _ => return None,
        };
        return Some(bound.unwrap_or(Comparison::Equal).holds(1.0, dppx));
    }
    if name.starts_with("-webkit-") && name.ends_with("device-pixel-ratio") {
        let Token::Number { value, .. } = input.next().ok()? else {
            return None;
        };
        let bound = if name.contains("min-") {
            Comparison::AtLeast
        } else {
            Comparison::AtMost
        };
        return Some(bound.holds(1.0, *value));
    }
    let value = input.expect_ident().ok()?.to_ascii_lowercase();
    let expected = match name.as_str() {
        "orientation" => {
            if viewport.width >= viewport.height {
                "landscape"
            } else {
                "portrait"
            }
        }
        "prefers-color-scheme" => "light",
        "prefers-reduced-motion" | "prefers-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data" => {
            "no-preference"
        }
        "hover" | "any-hover" => "hover",
        "pointer" | "any-pointer" => "fine",
        "scripting" => "enabled",
        "update" => "fast",
        "display-mode" => "browser",
        "forced-colors" | "inverted-colors" => "none",
        "dynamic-range" | "video-dynamic-range" => "standard",
        "color-gamut" => "srgb",
        "overflow-block" => "scroll",
        "overflow-inline" => "scroll",
        _ => return None,
    };
    Some(value == expected)
}

fn dimension_of(name: &str, viewport: Viewport) -> Option<f32> {
    match name {
        "width" | "device-width" => Some(viewport.width),
        "height" | "device-height" => Some(viewport.height),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Comparison {
    Less,
    AtMost,
    Equal,
    AtLeast,
    Greater,
}

impl Comparison {
    fn holds(self, actual: f32, value: f32) -> bool {
        match self {
            Self::Less => actual < value,
            Self::AtMost => actual <= value,
            Self::Equal => (actual - value).abs() < 0.01,
            Self::AtLeast => actual >= value,
            Self::Greater => actual > value,
        }
    }

    /// The operator with its sides swapped: `a < b` is `b > a`.
    fn mirrored(self) -> Self {
        match self {
            Self::Less => Self::Greater,
            Self::AtMost => Self::AtLeast,
            Self::Equal => Self::Equal,
            Self::AtLeast => Self::AtMost,
            Self::Greater => Self::Less,
        }
    }
}

/// `<`, `<=`, `=`, `>=` or `>`.
fn comparison(input: &mut Parser<'_>) -> Option<Comparison> {
    let first = match input.next().ok()? {
        Token::Delim(symbol) => *symbol,
        _ => return None,
    };
    let or_equal = first != '=' && input.try_parse(|input| input.expect_delim('=')).is_ok();
    Some(match (first, or_equal) {
        ('<', false) => Comparison::Less,
        ('<', true) => Comparison::AtMost,
        ('>', false) => Comparison::Greater,
        ('>', true) => Comparison::AtLeast,
        ('=', _) => Comparison::Equal,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_desktop(query: &str) -> bool {
        matches(query, Viewport::default())
    }

    #[test]
    fn media_types() {
        for query in [
            "",
            "all",
            "screen",
            "only screen",
            "SCREEN",
            "print, screen",
            "not print",
        ] {
            assert!(on_desktop(query), "{query:?}");
        }
        for query in [
            "print",
            "speech",
            "tty",
            "not screen",
            "not all",
            "only print",
            "print, speech",
        ] {
            assert!(!on_desktop(query), "{query:?}");
        }
    }

    #[test]
    fn width_and_height_in_all_their_forms() {
        for query in [
            "(min-width: 768px)",
            "(min-width:1280px)",
            "screen and (min-width: 48em)",
            "(max-width: 1280px)",
            "(width: 1280px)",
            "(width >= 1280px)",
            "(width > 1279px)",
            "(600px <= width)",
            "(min-height: 700px) and (max-height: 800px)",
            "screen and (min-width: 600px) and (max-width: 1400px)",
            "(max-width: 500px), (min-width: 1000px)",
            "(orientation: landscape)",
            "(width)",
            "not (max-width: 600px)",
            "(not (max-width: 600px))",
            "((min-width: 600px) and (hover: hover))",
            "(max-width: 600px) or (min-width: 900px)",
            "not screen and (max-width: 600px)",
        ] {
            assert!(on_desktop(query), "{query:?} should match a 1280 x 720 screen");
        }
        for query in [
            "(max-width: 767px)",
            "(min-width: 1281px)",
            "screen and (max-width: 47.9375em)",
            "(width < 1280px)",
            "(1281px <= width)",
            "(orientation: portrait)",
            "print and (min-width: 100px)",
            "(min-width: 600px) and (max-width: 900px)",
            "not (min-width: 600px)",
            "not screen and (min-width: 600px)",
        ] {
            assert!(!on_desktop(query), "{query:?} should not match");
        }
        assert!(matches(
            "(max-width: 600px)",
            Viewport {
                width: 390.0,
                height: 844.0
            }
        ));
    }

    #[test]
    fn preference_and_device_features() {
        for query in [
            "(prefers-color-scheme: light)",
            "(prefers-reduced-motion: no-preference)",
            "(hover: hover) and (pointer: fine)",
            "(hover)",
            "(max-resolution: 1dppx)",
            "(-webkit-max-device-pixel-ratio: 1.5)",
            "(scripting: enabled)",
        ] {
            assert!(on_desktop(query), "{query:?}");
        }
        for query in [
            "(prefers-color-scheme: dark)",
            "(prefers-reduced-motion: reduce)",
            "(prefers-reduced-motion)",
            "(hover: none)",
            "(pointer: coarse)",
            "(min-resolution: 2dppx)",
            "(min-resolution: 192dpi)",
            "(-webkit-min-device-pixel-ratio: 2)",
            "(forced-colors: active)",
            "(monochrome)",
        ] {
            assert!(!on_desktop(query), "{query:?}");
        }
    }

    #[test]
    fn what_is_not_understood_does_not_match() {
        for query in [
            "(min-width: calc(100px + 1em))",
            "(unknown-feature: 1)",
            "(min-width: 600)",
            "screen and",
            "(min-width: 600px) and (max-width: 900px) or (hover)",
            "screen or (hover)",
            "!!!",
            "(",
        ] {
            assert!(!on_desktop(query), "{query:?}");
        }
        // One bad query does not spoil the others in the list.
        assert!(on_desktop("(unknown-feature: 1), screen"));
        assert!(on_desktop("!!!, (min-width: 100px)"));
    }
}
