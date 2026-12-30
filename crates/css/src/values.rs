//! The handful of CSS declarations that can hide text, parsed into values the
//! cascade can work with. Everything else in a stylesheet is skipped.

use cssparser::{Parser, Token};
use cssparser_color::Color;

/// A length that has not been resolved against a font size or viewport yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Length {
    Px(f32),
    Em(f32),
    Rem(f32),
    /// Hundredths of the viewport width.
    Vw(f32),
    /// Hundredths of the viewport height.
    Vh(f32),
    /// A fraction (1.0 = 100%) of something the property defines.
    Percent(f32),
}

/// An sRGB colour with alpha in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rgba {
    pub(crate) red: u8,
    pub(crate) green: u8,
    pub(crate) blue: u8,
    pub(crate) alpha: f32,
}

impl Rgba {
    pub(crate) const BLACK: Self = Self::opaque(0, 0, 0);
    pub(crate) const WHITE: Self = Self::opaque(255, 255, 255);

    pub(crate) const fn opaque(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 1.0,
        }
    }
}

/// A text colour as written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Paint {
    Color(Rgba),
    /// `currentcolor`, `inherit`: whatever the parent has.
    Inherit,
    /// A value this analysis cannot resolve (`var()`, wide-gamut functions).
    Unknown,
}

/// What a `background` or `background-color` declaration paints behind text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Background {
    Color(Rgba),
    /// Transparent: the parent's background shows through.
    None,
    /// An image, a gradient, or a value that cannot be resolved.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FontSize {
    Length(Length),
    /// `smaller` / `larger`: a factor of the parent's size.
    Scale(f32),
    Inherit,
}

/// A tracked declaration. `None` lengths mean `auto` or "cannot tell".
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Declaration {
    /// `display`: is it `none`?
    Display(bool),
    /// `visibility`: `Some(true)` hidden or collapse, `Some(false)` visible, `None` inherit.
    Visibility(Option<bool>),
    /// `content-visibility`: are the contents skipped (`hidden`)?
    ContentsSkipped(bool),
    Opacity(f32),
    FontSize(FontSize),
    Color(Paint),
    Background(Background),
    /// `position`: is it `absolute` or `fixed`?
    Positioned(bool),
    Left(Option<Length>),
    Top(Option<Length>),
    MarginLeft(Option<Length>),
    MarginTop(Option<Length>),
    /// `text-indent`; `None` means inherit.
    TextIndent(Option<Length>),
    /// `overflow` (either axis): does it clip?
    Clips(bool),
    Width(Option<Length>),
    Height(Option<Length>),
    MaxWidth(Option<Length>),
    MaxHeight(Option<Length>),
    /// `clip`: is the rectangle empty?
    ClipEmpty(bool),
    /// `clip-path`: is the shape empty?
    ClipPathEmpty(bool),
    /// `transform`: does it move the box far up or left, or scale it to nothing?
    Transform(Shift),
    /// The text is not painted with `color` (`-webkit-text-fill-color`,
    /// `background-clip: text`), so `color` says nothing about what is seen.
    TextNotPaintedWithColor(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shift {
    None,
    /// Translated at least [`OFFSCREEN_PX`] up or to the left.
    Away,
    /// Scaled to zero in a dimension.
    Collapsed,
}

/// A box moved at least this far up or left of where it would be is treated
/// as off-screen. The hiding idioms use -9999px or -999em; ordinary layout
/// adjustments stay far below.
pub(crate) const OFFSCREEN_PX: f32 = 500.0;

/// True if `name` is a property this module parses.
pub(crate) fn is_tracked(name: &str) -> bool {
    matches!(
        name,
        "display"
            | "visibility"
            | "content-visibility"
            | "opacity"
            | "font-size"
            | "font"
            | "color"
            | "background"
            | "background-color"
            | "background-image"
            | "position"
            | "left"
            | "top"
            | "inset"
            | "inset-inline-start"
            | "inset-block-start"
            | "margin"
            | "margin-left"
            | "margin-top"
            | "margin-inline-start"
            | "margin-block-start"
            | "text-indent"
            | "overflow"
            | "overflow-x"
            | "overflow-y"
            | "width"
            | "height"
            | "max-width"
            | "max-height"
            | "clip"
            | "clip-path"
            | "-webkit-clip-path"
            | "transform"
            | "translate"
            | "scale"
            | "-webkit-text-fill-color"
            | "background-clip"
            | "-webkit-background-clip"
    )
}

/// Parses the value of a tracked property (the name lower-cased, the parser
/// positioned after the colon, `!important` already removed) and appends the
/// resulting declarations. A value that is invalid for the property appends
/// nothing, as a browser would drop the declaration.
pub(crate) fn parse_value(name: &str, input: &mut Parser<'_>, out: &mut Vec<Declaration>) {
    use Declaration as D;
    let start = input.state();
    let keyword = css_wide_keyword(input);
    input.reset(&start);
    let has_var = contains_var(input);
    input.reset(&start);

    if let Some(keyword) = keyword {
        // inherit / initial / unset / revert. For the inherited properties we
        // track, all but `initial` mean "as the parent"; for the others, all
        // of them mean "nothing special" closely enough.
        let inherits = keyword != "initial";
        match name {
            "display" => out.push(D::Display(false)),
            "visibility" => out.push(D::Visibility(if inherits { None } else { Some(false) })),
            "content-visibility" => out.push(D::ContentsSkipped(false)),
            "opacity" => out.push(D::Opacity(1.0)),
            "font-size" | "font" => out.push(D::FontSize(if inherits {
                FontSize::Inherit
            } else {
                FontSize::Length(Length::Px(16.0))
            })),
            "color" => out.push(D::Color(if inherits {
                Paint::Inherit
            } else {
                Paint::Color(Rgba::BLACK)
            })),
            "background" | "background-color" => out.push(D::Background(Background::None)),
            "position" => out.push(D::Positioned(false)),
            "left" | "inset-inline-start" => out.push(D::Left(None)),
            "top" | "inset-block-start" => out.push(D::Top(None)),
            "inset" => out.extend([D::Top(None), D::Left(None)]),
            "margin" => out.extend([D::MarginTop(None), D::MarginLeft(None)]),
            "margin-left" | "margin-inline-start" => out.push(D::MarginLeft(None)),
            "margin-top" | "margin-block-start" => out.push(D::MarginTop(None)),
            "text-indent" => out.push(D::TextIndent(if inherits { None } else { Some(Length::Px(0.0)) })),
            "overflow" | "overflow-x" | "overflow-y" => out.push(D::Clips(false)),
            "width" => out.push(D::Width(None)),
            "height" => out.push(D::Height(None)),
            "max-width" => out.push(D::MaxWidth(None)),
            "max-height" => out.push(D::MaxHeight(None)),
            "clip" => out.push(D::ClipEmpty(false)),
            "clip-path" | "-webkit-clip-path" => out.push(D::ClipPathEmpty(false)),
            "transform" | "translate" | "scale" => out.push(D::Transform(Shift::None)),
            "-webkit-text-fill-color" | "background-clip" | "-webkit-background-clip" => {
                out.push(D::TextNotPaintedWithColor(false));
            }
            _ => {}
        }
        return;
    }
    if has_var {
        // The value depends on a custom property. Assume the harmless reading
        // for everything that hides, and "unknown" for colours.
        match name {
            "display" => out.push(D::Display(false)),
            "visibility" => out.push(D::Visibility(Some(false))),
            "content-visibility" => out.push(D::ContentsSkipped(false)),
            "color" => out.push(D::Color(Paint::Unknown)),
            "background" | "background-color" | "background-image" => out.push(D::Background(Background::Unknown)),
            "-webkit-text-fill-color" => out.push(D::TextNotPaintedWithColor(true)),
            "left" | "inset-inline-start" => out.push(D::Left(None)),
            "top" | "inset-block-start" => out.push(D::Top(None)),
            "width" => out.push(D::Width(None)),
            "height" => out.push(D::Height(None)),
            "max-width" => out.push(D::MaxWidth(None)),
            "max-height" => out.push(D::MaxHeight(None)),
            "text-indent" => out.push(D::TextIndent(Some(Length::Px(0.0)))),
            "transform" | "translate" | "scale" => out.push(D::Transform(Shift::None)),
            "opacity" => out.push(D::Opacity(1.0)),
            "font-size" | "font" => out.push(D::FontSize(FontSize::Inherit)),
            _ => {}
        }
        return;
    }

    match name {
        "display" => {
            if let Ok(value) = input.expect_ident() {
                out.push(D::Display(value.eq_ignore_ascii_case("none")));
            }
        }
        "visibility" => {
            if let Ok(value) = input.expect_ident() {
                match value.to_ascii_lowercase().as_str() {
                    "hidden" | "collapse" => out.push(D::Visibility(Some(true))),
                    "visible" => out.push(D::Visibility(Some(false))),
                    _ => {}
                }
            }
        }
        "content-visibility" => {
            if let Ok(value) = input.expect_ident() {
                match value.to_ascii_lowercase().as_str() {
                    "hidden" => out.push(D::ContentsSkipped(true)),
                    // `auto` only puts off the work for boxes that are off-screen.
                    "visible" | "auto" => out.push(D::ContentsSkipped(false)),
                    _ => {}
                }
            }
        }
        "opacity" => match input.next() {
            Ok(Token::Number { value, .. }) => out.push(D::Opacity(value.clamp(0.0, 1.0))),
            Ok(Token::Percentage { unit_value, .. }) => out.push(D::Opacity(unit_value.clamp(0.0, 1.0))),
            _ => {}
        },
        "font-size" => {
            if let Some(size) = font_size(input) {
                out.push(D::FontSize(size));
            }
        }
        "font" => {
            if let Some(size) = font_shorthand_size(input) {
                out.push(D::FontSize(size));
            }
        }
        "color" => out.push(D::Color(paint(input))),
        "-webkit-text-fill-color" => out.push(D::TextNotPaintedWithColor(true)),
        "background-clip" | "-webkit-background-clip" => {
            out.push(D::TextNotPaintedWithColor(any_ident(input, &["text"])));
        }
        "background-color" => out.push(D::Background(match paint(input) {
            Paint::Color(color) if color.alpha <= 0.0 => Background::None,
            Paint::Color(color) => Background::Color(color),
            Paint::Inherit | Paint::Unknown => Background::Unknown,
        })),
        "background" => out.push(D::Background(background_shorthand(input))),
        // `background-image: none` says nothing about the colour: no declaration.
        "background-image" if !any_ident(input, &["none"]) => out.push(D::Background(Background::Unknown)),
        "position" => {
            if let Ok(value) = input.expect_ident() {
                out.push(D::Positioned(matches!(
                    value.to_ascii_lowercase().as_str(),
                    "absolute" | "fixed"
                )));
            }
        }
        "left" | "inset-inline-start" => out.push(D::Left(length(input))),
        "top" | "inset-block-start" => out.push(D::Top(length(input))),
        "inset" => {
            let [top, _, _, left] = four_sides(input);
            out.extend([D::Top(top), D::Left(left)]);
        }
        "margin" => {
            let [top, _, _, left] = four_sides(input);
            out.extend([D::MarginTop(top), D::MarginLeft(left)]);
        }
        "margin-left" | "margin-inline-start" => out.push(D::MarginLeft(length(input))),
        "margin-top" | "margin-block-start" => out.push(D::MarginTop(length(input))),
        "text-indent" => out.push(D::TextIndent(Some(length(input).unwrap_or(Length::Px(0.0))))),
        "overflow" | "overflow-x" | "overflow-y" => {
            // With no room, scroll bars show nothing either: every value but `visible` clips.
            out.push(D::Clips(any_ident(input, &["hidden", "clip", "scroll", "auto"])));
        }
        "width" => out.push(D::Width(length(input))),
        "height" => out.push(D::Height(length(input))),
        "max-width" => out.push(D::MaxWidth(length(input))),
        "max-height" => out.push(D::MaxHeight(length(input))),
        "clip" => out.push(D::ClipEmpty(clip_rect_is_empty(input))),
        "clip-path" | "-webkit-clip-path" => out.push(D::ClipPathEmpty(clip_path_is_empty(input))),
        "transform" => out.push(D::Transform(transform_shift(input))),
        "translate" => {
            let x = length(input);
            let y = length(input);
            out.push(D::Transform(if far_negative(x) || far_negative(y) {
                Shift::Away
            } else {
                Shift::None
            }));
        }
        "scale" => {
            let zero = matches!(input.next(), Ok(Token::Number { value, .. }) if *value == 0.0);
            out.push(D::Transform(if zero { Shift::Collapsed } else { Shift::None }));
        }
        _ => {}
    }
}

/// The value, if it is exactly one CSS-wide keyword.
fn css_wide_keyword(input: &mut Parser<'_>) -> Option<&'static str> {
    let keyword = match input.next() {
        Ok(Token::Ident(word)) => match word.to_ascii_lowercase().as_str() {
            "inherit" => "inherit",
            "initial" => "initial",
            "unset" => "unset",
            "revert" => "revert",
            "revert-layer" => "revert-layer",
            _ => return None,
        },
        _ => return None,
    };
    input.is_exhausted().then_some(keyword)
}

/// True if the value uses `var()` or `env()` anywhere, nested blocks included.
fn contains_var(input: &mut Parser<'_>) -> bool {
    let mut found = false;
    while let Ok(token) = input.next() {
        match token {
            Token::Function(name) if name.eq_ignore_ascii_case("var") || name.eq_ignore_ascii_case("env") => {
                found = true;
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let nested: Result<bool, cssparser::ParseError<()>> =
                    input.parse_nested_block(|block| Ok(contains_var(block)));
                found |= nested.unwrap_or(false);
            }
            _ => {}
        }
    }
    found
}

/// True if any top-level identifier of the value is one of `words`.
fn any_ident(input: &mut Parser<'_>, words: &[&str]) -> bool {
    let mut found = false;
    while let Ok(token) = input.next() {
        if let Token::Ident(word) = token {
            found |= words.iter().any(|candidate| word.eq_ignore_ascii_case(candidate));
        }
    }
    found
}

fn length_of(token: &Token<'_>) -> Option<Length> {
    match token {
        Token::Dimension { value, unit, .. } => {
            let value = *value;
            Some(match unit.to_ascii_lowercase().as_str() {
                "px" => Length::Px(value),
                "em" => Length::Em(value),
                "rem" => Length::Rem(value),
                "ex" | "ch" => Length::Em(value * 0.5),
                "vw" | "svw" | "lvw" | "dvw" | "vi" => Length::Vw(value),
                "vh" | "svh" | "lvh" | "dvh" | "vb" => Length::Vh(value),
                "vmin" => Length::Vh(value),
                "vmax" => Length::Vw(value),
                "pt" => Length::Px(value * 4.0 / 3.0),
                "pc" => Length::Px(value * 16.0),
                "in" => Length::Px(value * 96.0),
                "cm" => Length::Px(value * 96.0 / 2.54),
                "mm" => Length::Px(value * 96.0 / 25.4),
                "q" => Length::Px(value * 96.0 / 101.6),
                _ => return None,
            })
        }
        Token::Percentage { unit_value, .. } => Some(Length::Percent(*unit_value)),
        Token::Number { value, .. } if *value == 0.0 => Some(Length::Px(0.0)),
        _ => None,
    }
}

/// The next token as a length; `None` for `auto`, `calc()` and anything else.
fn length(input: &mut Parser<'_>) -> Option<Length> {
    length_of(input.next().ok()?)
}

/// A `margin`-style shorthand of one to four values, as top, right, bottom, left.
fn four_sides(input: &mut Parser<'_>) -> [Option<Length>; 4] {
    let mut values = Vec::with_capacity(4);
    while values.len() < 4 {
        match input.next() {
            Ok(token) => values.push(length_of(token)),
            Err(_) => break,
        }
    }
    match values[..] {
        [all] => [all; 4],
        [vertical, horizontal] => [vertical, horizontal, vertical, horizontal],
        [top, horizontal, bottom] => [top, horizontal, bottom, horizontal],
        [top, right, bottom, left] => [top, right, bottom, left],
        _ => [None; 4],
    }
}

fn font_size_keyword(word: &str) -> Option<FontSize> {
    Some(match word.to_ascii_lowercase().as_str() {
        "xx-small" => FontSize::Length(Length::Px(9.0)),
        "x-small" => FontSize::Length(Length::Px(10.0)),
        "small" => FontSize::Length(Length::Px(13.0)),
        "medium" => FontSize::Length(Length::Px(16.0)),
        "large" => FontSize::Length(Length::Px(18.0)),
        "x-large" => FontSize::Length(Length::Px(24.0)),
        "xx-large" => FontSize::Length(Length::Px(32.0)),
        "xxx-large" => FontSize::Length(Length::Px(48.0)),
        "smaller" => FontSize::Scale(1.0 / 1.2),
        "larger" => FontSize::Scale(1.2),
        _ => return None,
    })
}

fn font_size(input: &mut Parser<'_>) -> Option<FontSize> {
    match input.next().ok()? {
        Token::Ident(word) => font_size_keyword(word),
        // A percentage of the parent's size is an em.
        Token::Percentage { unit_value, .. } => Some(FontSize::Length(Length::Em(*unit_value))),
        token => length_of(token).map(FontSize::Length),
    }
}

/// The size in a `font` shorthand: the first length, percentage or size
/// keyword. A unitless `0` is a size (`font: 0/0 a` is a classic way to hide
/// text); other unitless numbers are weights.
fn font_shorthand_size(input: &mut Parser<'_>) -> Option<FontSize> {
    while let Ok(token) = input.next() {
        match token {
            Token::Ident(word) => {
                if let Some(size) = font_size_keyword(word) {
                    return Some(size);
                }
            }
            Token::Percentage { unit_value, .. } => return Some(FontSize::Length(Length::Em(*unit_value))),
            Token::Number { value, .. } if *value != 0.0 => {}
            token => {
                if let Some(size) = length_of(token) {
                    return Some(FontSize::Length(size));
                }
                return None;
            }
        }
    }
    None
}

fn rgba_of(color: Color) -> Paint {
    match color {
        Color::CurrentColor => Paint::Inherit,
        Color::Rgba(rgba) => Paint::Color(Rgba {
            red: rgba.red,
            green: rgba.green,
            blue: rgba.blue,
            alpha: rgba.alpha.clamp(0.0, 1.0),
        }),
        Color::Hsl(hsl) => {
            let hue = (hsl.hue.unwrap_or(0.0).rem_euclid(360.0)) / 360.0;
            let (red, green, blue) = cssparser_color::hsl_to_rgb(
                hue,
                hsl.saturation.unwrap_or(0.0).clamp(0.0, 1.0),
                hsl.lightness.unwrap_or(0.0).clamp(0.0, 1.0),
            );
            let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
            Paint::Color(Rgba {
                red: byte(red),
                green: byte(green),
                blue: byte(blue),
                alpha: hsl.alpha.unwrap_or(1.0).clamp(0.0, 1.0),
            })
        }
        // hwb(), lab(), lch(), oklab(), oklch(), color(): rare in practice; not converted.
        _ => Paint::Unknown,
    }
}

/// A `color` value. Anything that is not a colour this module resolves is `Unknown`.
fn paint(input: &mut Parser<'_>) -> Paint {
    match input.try_parse(Color::parse) {
        Ok(color) if input.is_exhausted() => rgba_of(color),
        _ => Paint::Unknown,
    }
}

/// What a `background` shorthand paints: any image or gradient makes it
/// unknown; otherwise the colour, if one is given.
fn background_shorthand(input: &mut Parser<'_>) -> Background {
    let mut color = Background::None;
    while !input.is_exhausted() {
        if let Ok(parsed) = input.try_parse(Color::parse) {
            color = match rgba_of(parsed) {
                Paint::Color(rgba) if rgba.alpha <= 0.0 => Background::None,
                Paint::Color(rgba) => Background::Color(rgba),
                Paint::Inherit | Paint::Unknown => Background::Unknown,
            };
            continue;
        }
        match input.next() {
            Ok(Token::UnquotedUrl(_)) => return Background::Unknown,
            Ok(Token::Function(name)) => {
                let name = name.to_ascii_lowercase();
                if name == "url" || name.ends_with("gradient") || name.contains("image") || name == "element" {
                    return Background::Unknown;
                }
                // Some other function (calc() in a position): step over it.
                let _: Result<(), cssparser::ParseError<()>> = input.parse_nested_block(|block| {
                    while block.next().is_ok() {}
                    Ok(())
                });
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    color
}

/// `clip: rect(top, right, bottom, left)` with no area (the old screen-reader-only idiom).
fn clip_rect_is_empty(input: &mut Parser<'_>) -> bool {
    let Ok(Token::Function(name)) = input.next() else {
        return false;
    };
    if !name.eq_ignore_ascii_case("rect") {
        return false;
    }
    let sides: Result<Vec<f32>, cssparser::ParseError<()>> = input.parse_nested_block(|block| {
        let mut sides = Vec::with_capacity(4);
        while let Ok(token) = block.next() {
            match token {
                Token::Comma => {}
                Token::Number { value, .. } | Token::Dimension { value, .. } => sides.push(*value),
                _ => sides.push(f32::NAN), // `auto`: an open side
            }
        }
        Ok(sides)
    });
    matches!(sides.as_deref(), Ok([top, right, bottom, left]) if right <= left || bottom <= top)
}

/// `clip-path` shapes that leave nothing: `inset(50%)` and more, `circle(0)`, `ellipse(0 0)`.
fn clip_path_is_empty(input: &mut Parser<'_>) -> bool {
    let Ok(Token::Function(name)) = input.next() else {
        return false;
    };
    let shape = name.to_ascii_lowercase();
    let first: Result<Option<Token<'_>>, cssparser::ParseError<()>> = input.parse_nested_block(|block| {
        let token = block.next().ok().cloned();
        while block.next().is_ok() {}
        Ok(token)
    });
    let Ok(Some(first)) = first else {
        return false;
    };
    match (shape.as_str(), first) {
        ("inset", Token::Percentage { unit_value, .. }) => unit_value >= 0.5,
        ("circle" | "ellipse", Token::Number { value, .. } | Token::Dimension { value, .. }) => value == 0.0,
        ("circle" | "ellipse", Token::Percentage { unit_value, .. }) => unit_value == 0.0,
        _ => false,
    }
}

/// True for a length that is certainly at least [`OFFSCREEN_PX`] negative
/// whatever the font size (em and rem are taken at 1 px: a lower bound).
fn far_negative(length: Option<Length>) -> bool {
    match length {
        Some(Length::Px(value) | Length::Em(value) | Length::Rem(value)) => value <= -OFFSCREEN_PX,
        Some(Length::Vw(value) | Length::Vh(value)) => value <= -100.0,
        _ => false,
    }
}

/// Looks through a `transform` list for a translation far up or left, or a scale to zero.
fn transform_shift(input: &mut Parser<'_>) -> Shift {
    let mut shift = Shift::None;
    while let Ok(token) = input.next() {
        let Token::Function(name) = token else {
            continue;
        };
        let function = name.to_ascii_lowercase();
        let arguments: Result<Vec<Token<'_>>, cssparser::ParseError<()>> = input.parse_nested_block(|block| {
            let mut arguments = Vec::new();
            while let Ok(token) = block.next() {
                if !matches!(token, Token::Comma) {
                    arguments.push(token.clone());
                }
            }
            Ok(arguments)
        });
        let Ok(arguments) = arguments else {
            continue;
        };
        let is_zero = |token: &Token<'_>| matches!(token, Token::Number { value, .. } if *value == 0.0);
        match function.as_str() {
            // The first two arguments are the x and y offsets; z comes third and is ignored.
            "translate" | "translate3d" | "translatex" | "translatey"
                if arguments.iter().take(2).any(|token| far_negative(length_of(token))) =>
            {
                shift = Shift::Away;
            }
            "scale" | "scale3d" | "scalex" | "scaley"
                if arguments.iter().take(2).any(is_zero) && shift == Shift::None =>
            {
                shift = Shift::Collapsed;
            }
            _ => {}
        }
    }
    shift
}

#[cfg(test)]
mod tests {
    use super::*;
    use Declaration as D;

    fn parse(name: &str, value: &str) -> Vec<Declaration> {
        let mut out = Vec::new();
        parse_value(name, &mut Parser::new(value), &mut out);
        out
    }

    fn one(name: &str, value: &str) -> Declaration {
        let parsed = parse(name, value);
        assert_eq!(parsed.len(), 1, "{name}: {value} -> {parsed:?}");
        parsed[0]
    }

    #[test]
    fn display_visibility_and_opacity() {
        assert_eq!(one("display", "none"), D::Display(true));
        assert_eq!(one("display", "NONE"), D::Display(true));
        assert_eq!(one("display", "inline-block"), D::Display(false));
        assert_eq!(one("display", "initial"), D::Display(false));
        assert_eq!(one("display", "var(--d)"), D::Display(false));
        assert_eq!(one("visibility", "hidden"), D::Visibility(Some(true)));
        assert_eq!(one("visibility", "collapse"), D::Visibility(Some(true)));
        assert_eq!(one("visibility", "visible"), D::Visibility(Some(false)));
        assert_eq!(one("visibility", "inherit"), D::Visibility(None));
        assert_eq!(one("visibility", "initial"), D::Visibility(Some(false)));
        assert_eq!(parse("visibility", "sideways"), []);
        assert_eq!(one("opacity", "0"), D::Opacity(0.0));
        assert_eq!(one("opacity", ".5"), D::Opacity(0.5));
        assert_eq!(one("opacity", "5%"), D::Opacity(0.05));
        assert_eq!(one("opacity", "7"), D::Opacity(1.0));
    }

    #[test]
    fn font_sizes() {
        assert_eq!(one("font-size", "0"), D::FontSize(FontSize::Length(Length::Px(0.0))));
        assert_eq!(one("font-size", "0px"), D::FontSize(FontSize::Length(Length::Px(0.0))));
        assert_eq!(
            one("font-size", "1.5em"),
            D::FontSize(FontSize::Length(Length::Em(1.5)))
        );
        assert_eq!(one("font-size", "80%"), D::FontSize(FontSize::Length(Length::Em(0.8))));
        assert_eq!(
            one("font-size", "12pt"),
            D::FontSize(FontSize::Length(Length::Px(16.0)))
        );
        assert_eq!(
            one("font-size", "small"),
            D::FontSize(FontSize::Length(Length::Px(13.0)))
        );
        assert_eq!(one("font-size", "larger"), D::FontSize(FontSize::Scale(1.2)));
        assert_eq!(one("font-size", "inherit"), D::FontSize(FontSize::Inherit));
        assert_eq!(parse("font-size", "12"), [], "a unitless size is invalid");
        assert_eq!(parse("font-size", "calc(1px + 1em)"), []);
        // The shorthand: the size is the first length; weights are skipped.
        assert_eq!(one("font", "0/0 a"), D::FontSize(FontSize::Length(Length::Px(0.0))));
        assert_eq!(
            one("font", "italic bold 12px/30px Georgia, serif"),
            D::FontSize(FontSize::Length(Length::Px(12.0)))
        );
        assert_eq!(
            one("font", "700 1.2rem system-ui"),
            D::FontSize(FontSize::Length(Length::Rem(1.2)))
        );
        assert_eq!(
            one("font", "small-caps x-large serif"),
            D::FontSize(FontSize::Length(Length::Px(24.0)))
        );
        assert_eq!(parse("font", "menu"), []);
    }

    #[test]
    fn colours_in_every_common_notation() {
        let white = D::Color(Paint::Color(Rgba::WHITE));
        for value in [
            "#fff",
            "#FFFFFF",
            "white",
            "rgb(255,255,255)",
            "rgb(255 255 255)",
            "rgba(255, 255, 255, 1)",
            "hsl(0, 0%, 100%)",
            "#ffffffff",
        ] {
            assert_eq!(one("color", value), white, "{value}");
        }
        assert_eq!(
            one("color", "#fefefe"),
            D::Color(Paint::Color(Rgba::opaque(254, 254, 254)))
        );
        assert_eq!(
            one("color", "hsl(120 100% 25%)"),
            D::Color(Paint::Color(Rgba::opaque(0, 128, 0)))
        );
        assert_eq!(
            one("color", "transparent"),
            D::Color(Paint::Color(Rgba {
                red: 0,
                green: 0,
                blue: 0,
                alpha: 0.0
            }))
        );
        assert_eq!(
            one("color", "rgba(0,0,0,.05)"),
            D::Color(Paint::Color(Rgba {
                red: 0,
                green: 0,
                blue: 0,
                alpha: 0.05
            }))
        );
        assert_eq!(one("color", "currentColor"), D::Color(Paint::Inherit));
        assert_eq!(one("color", "inherit"), D::Color(Paint::Inherit));
        assert_eq!(one("color", "initial"), D::Color(Paint::Color(Rgba::BLACK)));
        for unknown in [
            "var(--text)",
            "oklch(70% 0.1 200)",
            "color-mix(in srgb, red, blue)",
            "light-dark(#000, #fff)",
            "nonsense",
        ] {
            assert_eq!(one("color", unknown), D::Color(Paint::Unknown), "{unknown}");
        }
    }

    #[test]
    fn backgrounds_are_a_colour_nothing_or_unknown() {
        let white = D::Background(Background::Color(Rgba::WHITE));
        assert_eq!(one("background-color", "#ffffff"), white);
        assert_eq!(one("background", "#ffffff"), white);
        assert_eq!(one("background", "white none repeat scroll 0 0"), white);
        assert_eq!(one("background", "none"), D::Background(Background::None));
        assert_eq!(one("background", "transparent"), D::Background(Background::None));
        assert_eq!(one("background-color", "transparent"), D::Background(Background::None));
        assert_eq!(one("background", "unset"), D::Background(Background::None));
        for image in [
            "url(hero.jpg)",
            "url('hero.jpg') center / cover no-repeat #fff",
            "#fff url(x.png)",
            "linear-gradient(#000, #333)",
            "repeating-radial-gradient(red, blue 10px)",
            "image-set('a.png' 1x)",
            "var(--bg)",
        ] {
            assert_eq!(one("background", image), D::Background(Background::Unknown), "{image}");
        }
        assert_eq!(
            one("background-image", "url(x.png)"),
            D::Background(Background::Unknown)
        );
        assert_eq!(
            parse("background-image", "none"),
            [],
            "no image says nothing about the colour"
        );
        assert_eq!(
            one("background-color", "var(--surface)"),
            D::Background(Background::Unknown)
        );
    }

    #[test]
    fn positions_offsets_and_margins() {
        assert_eq!(one("position", "absolute"), D::Positioned(true));
        assert_eq!(one("position", "fixed"), D::Positioned(true));
        assert_eq!(one("position", "relative"), D::Positioned(false));
        assert_eq!(one("position", "sticky"), D::Positioned(false));
        assert_eq!(one("left", "-9999px"), D::Left(Some(Length::Px(-9999.0))));
        assert_eq!(one("top", "-200vh"), D::Top(Some(Length::Vh(-200.0))));
        assert_eq!(one("left", "-100%"), D::Left(Some(Length::Percent(-1.0))));
        assert_eq!(one("left", "auto"), D::Left(None));
        assert_eq!(one("left", "calc(50% - 10px)"), D::Left(None));
        assert_eq!(
            parse("inset", "-9999px auto auto -9999px"),
            [D::Top(Some(Length::Px(-9999.0))), D::Left(Some(Length::Px(-9999.0)))]
        );
        assert_eq!(
            parse("inset", "0"),
            [D::Top(Some(Length::Px(0.0))), D::Left(Some(Length::Px(0.0)))]
        );
        assert_eq!(
            parse("margin", "0 auto"),
            [D::MarginTop(Some(Length::Px(0.0))), D::MarginLeft(None)]
        );
        assert_eq!(
            parse("margin", "1px 2px 3px"),
            [
                D::MarginTop(Some(Length::Px(1.0))),
                D::MarginLeft(Some(Length::Px(2.0)))
            ]
        );
        assert_eq!(
            parse("margin", "2rem auto"),
            [D::MarginTop(Some(Length::Rem(2.0))), D::MarginLeft(None)]
        );
        assert_eq!(one("margin-left", "-999em"), D::MarginLeft(Some(Length::Em(-999.0))));
        assert_eq!(one("text-indent", "-9999px"), D::TextIndent(Some(Length::Px(-9999.0))));
        assert_eq!(one("text-indent", "100%"), D::TextIndent(Some(Length::Percent(1.0))));
        assert_eq!(one("text-indent", "inherit"), D::TextIndent(None));
    }

    #[test]
    fn sizes_overflow_and_clipping() {
        assert_eq!(one("width", "1px"), D::Width(Some(Length::Px(1.0))));
        assert_eq!(one("height", "0"), D::Height(Some(Length::Px(0.0))));
        assert_eq!(one("max-height", "0px"), D::MaxHeight(Some(Length::Px(0.0))));
        assert_eq!(one("width", "fit-content"), D::Width(None));
        assert_eq!(one("overflow", "hidden"), D::Clips(true));
        assert_eq!(one("overflow", "visible clip"), D::Clips(true));
        assert_eq!(one("overflow-y", "auto"), D::Clips(true));
        assert_eq!(one("overflow", "visible"), D::Clips(false));
        for empty in [
            "rect(0,0,0,0)",
            "rect(0 0 0 0)",
            "rect(1px, 1px, 1px, 1px)",
            "rect(1px 1px 1px 1px)",
            "RECT(0px,0px,0px,0px)",
        ] {
            assert_eq!(one("clip", empty), D::ClipEmpty(true), "{empty}");
        }
        for open in ["auto", "rect(0, 100px, 100px, 0)", "rect(auto, auto, auto, auto)"] {
            assert_eq!(one("clip", open), D::ClipEmpty(false), "{open}");
        }
        for empty in [
            "inset(50%)",
            "inset(100%)",
            "circle(0)",
            "circle(0px at 50% 50%)",
            "ellipse(0 0)",
        ] {
            assert_eq!(one("clip-path", empty), D::ClipPathEmpty(true), "{empty}");
        }
        for open in [
            "none",
            "inset(10%)",
            "inset(5px round 4px)",
            "circle(50%)",
            "polygon(0 0, 100% 0, 100% 100%)",
            "url(#mask)",
        ] {
            assert_eq!(one("clip-path", open), D::ClipPathEmpty(false), "{open}");
        }
    }

    #[test]
    fn transforms_that_move_or_collapse_a_box() {
        for away in [
            "translateX(-9999px)",
            "translate(-9999px, 0)",
            "translate3d(0, -5000px, 0)",
            "rotate(1deg) translateY(-200vh)",
            "translate(-999em)",
        ] {
            assert_eq!(one("transform", away), D::Transform(Shift::Away), "{away}");
        }
        for collapsed in ["scale(0)", "scaleX(0)", "scale(1, 0)", "scale3d(0, 1, 1)"] {
            assert_eq!(
                one("transform", collapsed),
                D::Transform(Shift::Collapsed),
                "{collapsed}"
            );
        }
        for ordinary in [
            "none",
            "translateX(-100%)",
            "translate(-50%, -50%)",
            "translateY(-4px)",
            "scale(.98)",
            "rotate(45deg)",
            "matrix(1,0,0,1,0,0)",
        ] {
            assert_eq!(one("transform", ordinary), D::Transform(Shift::None), "{ordinary}");
        }
        assert_eq!(one("translate", "-9999px"), D::Transform(Shift::Away));
        assert_eq!(one("translate", "10px 20px"), D::Transform(Shift::None));
        assert_eq!(one("scale", "0"), D::Transform(Shift::Collapsed));
    }

    #[test]
    fn text_that_is_not_painted_with_color() {
        assert_eq!(
            one("-webkit-text-fill-color", "transparent"),
            D::TextNotPaintedWithColor(true)
        );
        assert_eq!(one("background-clip", "text"), D::TextNotPaintedWithColor(true));
        assert_eq!(
            one("-webkit-background-clip", "padding-box, text"),
            D::TextNotPaintedWithColor(true)
        );
        assert_eq!(one("background-clip", "border-box"), D::TextNotPaintedWithColor(false));
    }

    #[test]
    fn untracked_properties_produce_nothing() {
        assert!(!is_tracked("border") && !is_tracked("line-height") && is_tracked("clip-path"));
        assert_eq!(parse("border", "1px solid red"), []);
        assert_eq!(parse("line-height", "0"), []);
    }
}
