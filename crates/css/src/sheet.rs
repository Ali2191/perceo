//! Stylesheets reduced to what the visibility analysis needs: the rules that
//! carry a tracked declaration, indexed for fast candidate lookup.

use std::collections::HashMap;

use cssparser::{
    parse_important, AtRuleParser, BasicParseErrorKind, CowRcStr, DeclarationParser, Delimiter, ParseError, Parser,
    ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};
use selectors::parser::{Component, SelectorParseErrorKind};

use crate::media::{self, Viewport};
use crate::selector::{parse_selectors, Selector, Selectors};
use crate::values::{self, Declaration};

/// More selectors than any real site ships; a stylesheet built to exhaust us stops here.
const MAX_RULES: usize = 200_000;
/// `@media` inside `@supports` inside `@layer`...: real sheets nest two or three deep.
const MAX_NESTING: u8 = 16;

/// The tracked declarations of one `{ ... }` block or `style` attribute.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) normal: Vec<Declaration>,
    pub(crate) important: Vec<Declaration>,
}

impl Block {
    pub(crate) fn is_empty(&self) -> bool {
        self.normal.is_empty() && self.important.is_empty()
    }
}

pub(crate) struct Rule {
    pub(crate) selector: Selector,
    /// Index into [`Rules::blocks`].
    pub(crate) block: u32,
}

/// All style rules of a page, in cascade order (index = source order).
#[derive(Default)]
pub(crate) struct Rules {
    pub(crate) rules: Vec<Rule>,
    pub(crate) blocks: Vec<Block>,
    // A rule is filed under the most selective simple selector of its
    // rightmost compound, so an element only tests rules that could match it.
    by_id: HashMap<Box<str>, Vec<u32>>,
    by_class: HashMap<Box<str>, Vec<u32>>,
    by_tag: HashMap<Box<str>, Vec<u32>>,
    unfiled: Vec<u32>,
}

impl Rules {
    /// Parses a stylesheet and adds its rules after the ones already held.
    pub(crate) fn add_stylesheet(&mut self, css: &str, viewport: Viewport) {
        let mut parser = Parser::new(css);
        let mut sheet = SheetParser {
            rules: self,
            viewport,
            nesting: 0,
        };
        // Invalid rules are skipped, as in a browser; nothing to report.
        for _ in StyleSheetParser::new(&mut parser, &mut sheet) {}
    }

    fn add(&mut self, selectors: &Selectors, block: Block) {
        if block.is_empty() {
            return;
        }
        let Ok(block_index) = u32::try_from(self.blocks.len()) else {
            return;
        };
        self.blocks.push(block);
        for selector in selectors.slice() {
            if self.rules.len() >= MAX_RULES {
                return;
            }
            if selector.has_pseudo_element() {
                continue; // styles ::before and friends, never the element
            }
            let rule_index = self.rules.len() as u32;
            let mut id = None;
            let mut class = None;
            let mut tag = None;
            for component in selector.iter() {
                match component {
                    Component::ID(name) => id = Some(name.as_str().to_ascii_lowercase()),
                    Component::Class(name) => class = Some(name.as_str().to_ascii_lowercase()),
                    Component::LocalName(name) => tag = Some(name.lower_name.as_str().to_owned()),
                    _ => {}
                }
            }
            let bucket = if let Some(id) = id {
                self.by_id.entry(id.into()).or_default()
            } else if let Some(class) = class {
                self.by_class.entry(class.into()).or_default()
            } else if let Some(tag) = tag {
                self.by_tag.entry(tag.into()).or_default()
            } else {
                &mut self.unfiled
            };
            bucket.push(rule_index);
            self.rules.push(Rule {
                selector: selector.clone(),
                block: block_index,
            });
        }
    }

    /// Appends to `out` the indexes of every rule that could match an element
    /// with this tag, id and class attribute. Order is arbitrary.
    pub(crate) fn candidates(&self, tag: &str, id: Option<&str>, classes: Option<&str>, out: &mut Vec<u32>) {
        out.extend_from_slice(&self.unfiled);
        if let Some(rules) = self.by_tag.get(tag) {
            out.extend_from_slice(rules);
        }
        if let Some(rules) = id.and_then(|id| self.by_id.get(id.to_ascii_lowercase().as_str())) {
            out.extend_from_slice(rules);
        }
        if self.by_class.is_empty() {
            return;
        }
        for class in classes.unwrap_or("").split_ascii_whitespace() {
            let found = if class.bytes().any(|byte| byte.is_ascii_uppercase()) {
                self.by_class.get(class.to_ascii_lowercase().as_str())
            } else {
                self.by_class.get(class)
            };
            if let Some(rules) = found {
                out.extend_from_slice(rules);
            }
        }
    }
}

struct SheetParser<'a> {
    rules: &'a mut Rules,
    viewport: Viewport,
    nesting: u8,
}

impl<'i> AtRuleParser<'i> for SheetParser<'_> {
    /// Whether the rules inside the block apply.
    type Prelude = bool;
    type AtRule = ();
    type Error = SelectorParseErrorKind;

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> Result<bool, ParseError<Self::Error>> {
        let applies = match name.to_ascii_lowercase().as_str() {
            "media" => media::query_list(input, self.viewport),
            // A browser supports nearly everything a current stylesheet asks
            // about; `@supports not (...)` is the fallback branch.
            "supports" => input.try_parse(|input| input.expect_ident_matching("not")).is_err(),
            // Layers change precedence between rules; that is not modelled,
            // their rules are taken in source order.
            "layer" => true,
            // @container, @scope, @starting-style: conditions that cannot be
            // evaluated here. @font-face, @keyframes, @page, ...: no style rules.
            _ => return Err(ParseError::from_basic_kind(BasicParseErrorKind::AtRuleInvalid)),
        };
        while input.next().is_ok() {}
        Ok(applies)
    }

    fn rule_without_block(&mut self, _applies: bool, _start: &ParserState) -> Result<(), ()> {
        Ok(()) // `@layer a, b;`
    }

    fn parse_block(
        &mut self,
        applies: bool,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<Self::Error>> {
        if applies && self.nesting < MAX_NESTING {
            self.nesting += 1;
            for _ in StyleSheetParser::new(input, self) {}
            self.nesting -= 1;
        } else {
            while input.next().is_ok() {}
        }
        Ok(())
    }
}

impl<'i> QualifiedRuleParser<'i> for SheetParser<'_> {
    type Prelude = Selectors;
    type QualifiedRule = ();
    type Error = SelectorParseErrorKind;

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Selectors, ParseError<Self::Error>> {
        parse_selectors(input)
    }

    fn parse_block(
        &mut self,
        selectors: Selectors,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<Self::Error>> {
        let block = declaration_block(input);
        self.rules.add(&selectors, block);
        Ok(())
    }
}

/// Parses the declarations of a `style` attribute.
pub(crate) fn style_attribute(text: &str) -> Block {
    declaration_block(&mut Parser::new(text))
}

/// Parses a declaration list, keeping the tracked properties. Nested rules
/// (CSS nesting) are stepped over.
fn declaration_block(input: &mut Parser<'_>) -> Block {
    let mut block = Block::default();
    let mut body = BodyParser;
    for (declarations, important) in RuleBodyParser::new(input, &mut body).flatten() {
        if important {
            block.important.extend(declarations);
        } else {
            block.normal.extend(declarations);
        }
    }
    block
}

struct BodyParser;

/// The declarations one property expands to, and whether it was `!important`.
type Parsed = (Vec<Declaration>, bool);

impl<'i> DeclarationParser<'i> for BodyParser {
    type Declaration = Parsed;
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Parsed, ParseError<()>> {
        let name = name.to_ascii_lowercase();
        if !values::is_tracked(&name) {
            return Err(ParseError::custom(())); // skipped, like any declaration we do not keep
        }
        let mut declarations = Vec::new();
        input.parse_until_before(Delimiter::Bang, |value| {
            values::parse_value(&name, value, &mut declarations);
            while value.next().is_ok() {}
            Ok::<(), ParseError<()>>(())
        })?;
        let important = input.try_parse(parse_important).is_ok();
        input.expect_exhausted()?;
        Ok((declarations, important))
    }
}

impl<'i> AtRuleParser<'i> for BodyParser {
    type Prelude = ();
    type AtRule = Parsed;
    type Error = ();
}

/// CSS nesting: a rule inside a declaration block. Its declarations belong to
/// other elements and are not modelled; it is parsed only so that the
/// declarations after it are not lost with it.
impl<'i> QualifiedRuleParser<'i> for BodyParser {
    type Prelude = ();
    type QualifiedRule = Parsed;
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<(), ParseError<()>> {
        while input.next().is_ok() {}
        Ok(())
    }

    fn parse_block(
        &mut self,
        _prelude: (),
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Parsed, ParseError<()>> {
        while input.next().is_ok() {}
        Ok((Vec::new(), false))
    }
}

impl<'i> RuleBodyItemParser<'i, Parsed, ()> for BodyParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Background, Length};
    use cssparser::ToCss;
    use Declaration as D;

    fn rules(css: &str) -> Rules {
        let mut rules = Rules::default();
        rules.add_stylesheet(css, Viewport::default());
        rules
    }

    /// `selector => declarations` for each rule, in order.
    fn dump(rules: &Rules) -> Vec<String> {
        rules
            .rules
            .iter()
            .map(|rule| {
                let block = &rules.blocks[rule.block as usize];
                format!(
                    "{} => {:?} !{:?}",
                    rule.selector.to_css_string(),
                    block.normal,
                    block.important
                )
            })
            .collect()
    }

    #[test]
    fn only_rules_with_tracked_declarations_are_kept() {
        let rules = rules(
            "body{font-family:system-ui;margin:2rem auto;max-width:640px}
             .promo-note{display:none}
             h1{line-height:1.2;border:0}
             .a,.b>p{visibility:hidden!important;color:red}",
        );
        assert_eq!(
            dump(&rules),
            [
                "body => [MarginTop(Some(Rem(2.0))), MarginLeft(None), MaxWidth(Some(Px(640.0)))] ![]",
                ".promo-note => [Display(true)] ![]",
                ".a => [Color(Color(Rgba { red: 255, green: 0, blue: 0, alpha: 1.0 }))] ![Visibility(Some(true))]",
                ".b > p => [Color(Color(Rgba { red: 255, green: 0, blue: 0, alpha: 1.0 }))] ![Visibility(Some(true))]",
            ]
        );
    }

    #[test]
    fn at_rules_apply_when_their_condition_holds() {
        let rules = rules(
            "@media print { .a { display: none } }
             @media screen and (min-width: 600px) { .b { display: none } @media (max-width: 700px) { .c { display: none } } }
             @media (max-width: 600px) { .d { display: none } }
             @supports (display: grid) { .e { display: none } }
             @supports not (display: grid) { .f { display: none } }
             @layer base, theme;
             @layer base { .g { display: none } }
             @container (min-width: 1px) { .h { display: none } }
             @font-face { font-family: x; src: url(x.woff2) }
             @keyframes spin { from { opacity: 0 } to { opacity: 1 } }
             @import url(other.css);
             .z { display: none }",
        );
        let kept: Vec<String> = rules.rules.iter().map(|rule| rule.selector.to_css_string()).collect();
        assert_eq!(kept, [".b", ".e", ".g", ".z"]);
    }

    #[test]
    fn broken_css_loses_only_the_broken_part() {
        let rules = rules(
            ".ok1 { display: none }
             .bad { display: none
             .lost { display: none }
             }
             p:-moz-any-link, .dropped { display: none }
             ::selection, .kept-anyway::before, .real { color: #fff }
             .nested { color: #fff; & .inner { display: none } .other { display: none } top: -9999px }
             .ok2 { display: none; display }
             .ok3 { display: none !important; left: 5px ! IMPORTANT; top: 1px !wrong }",
        );
        let kept: Vec<String> = dump(&rules);
        assert_eq!(kept.len(), 6, "{kept:#?}");
        assert!(kept[0].starts_with(".ok1 =>"));
        assert!(
            kept[1].starts_with(".bad => [Display(true)]"),
            "the unclosed declaration swallowed .lost: {}",
            kept[1]
        );
        assert!(
            kept[2].starts_with(".real =>"),
            "pseudo-element selectors are not kept: {}",
            kept[2]
        );
        // Nested rules are skipped; the declarations around them are kept.
        assert_eq!(
            kept[3],
            ".nested => [Color(Color(Rgba { red: 255, green: 255, blue: 255, alpha: 1.0 })), Top(Some(Px(-9999.0)))] ![]"
        );
        assert_eq!(
            kept[4], ".ok2 => [Display(true)] ![]",
            "the valueless second declaration is dropped"
        );
        assert_eq!(kept[5], ".ok3 => [] ![Display(true), Left(Some(Px(5.0)))]");
        assert!(rules
            .rules
            .iter()
            .all(|rule| rule.selector.to_css_string() != ".dropped"));
    }

    #[test]
    fn candidates_come_from_the_tag_id_and_class_buckets() {
        let rules = rules(
            "p { display: none }  #Main { display: none }  .note.big { display: none }
             div > * { display: none }  a:not(.x) { display: none }  :is(h1, h2) { display: none }",
        );
        let lookup = |tag: &str, id: Option<&str>, classes: Option<&str>| {
            let mut found = Vec::new();
            rules.candidates(tag, id, classes, &mut found);
            let mut selectors: Vec<String> = found
                .iter()
                .map(|index| rules.rules[*index as usize].selector.to_css_string())
                .collect();
            selectors.sort();
            selectors
        };
        // Rules with no id, class or tag in the rightmost compound are always candidates.
        let always = [":is(h1, h2)", "div > *"];
        assert_eq!(lookup("span", None, None), always);
        assert_eq!(lookup("p", None, None), [":is(h1, h2)", "div > *", "p"]);
        assert_eq!(
            lookup("div", Some("main"), Some("big NOTE")),
            ["#Main", ".note.big", ":is(h1, h2)", "div > *"]
        );
        assert_eq!(
            lookup("a", None, Some("x")),
            [":is(h1, h2)", "a:not(.x)", "div > *"],
            "a candidate, not yet a match"
        );
    }

    #[test]
    fn style_attributes_parse_like_a_block() {
        assert_eq!(
            style_attribute("color:#ffffff;background:#ffffff"),
            Block {
                normal: vec![
                    D::Color(crate::values::Paint::Color(crate::values::Rgba::WHITE)),
                    D::Background(Background::Color(crate::values::Rgba::WHITE)),
                ],
                important: vec![],
            }
        );
        assert_eq!(
            style_attribute("position:absolute;left:-9999px !important; border: 1px"),
            Block {
                normal: vec![D::Positioned(true)],
                important: vec![D::Left(Some(Length::Px(-9999.0)))],
            }
        );
        assert!(style_attribute("").is_empty() && style_attribute(";;:;{}").is_empty());
    }
}
