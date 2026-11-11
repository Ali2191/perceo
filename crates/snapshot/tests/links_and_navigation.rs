//! Level 1 treats links as choices, not addresses; level 2 treats navigation
//! as a region to open, not as content.

use std::collections::HashMap;

use perceo_css::{StaticStyle, Viewport};
use perceo_dom::Document;
use perceo_snapshot::{resolve_reference, snapshot, Level, Options, DEFAULT_MAX_LINKS};

const URL: &str = "https://news.example/world/";

fn parse(html: &str) -> Document {
    perceo_html::parse_str(html).unwrap().document
}

fn take(document: &Document, options: &Options) -> String {
    let style = StaticStyle::compute(document, &HashMap::new(), Viewport::default());
    snapshot(document, &style, URL, options).text
}

fn level(level: Level) -> Options {
    Options {
        level,
        ..Options::default()
    }
}

/// The lines after `marker`, each without its reference.
fn body(text: &str, marker: &str) -> String {
    let (_, after) = text.split_once(&format!("\n{marker}\n")).expect("the marker line");
    after
        .lines()
        .map(|line| {
            let indent = line.len() - line.trim_start().len();
            let rest = line.trim_start();
            let rest = rest.split_once(' ').map_or(rest, |(_, rest)| rest);
            format!("{}{rest}\n", &line[..indent])
        })
        .collect()
}

#[test]
fn targets_are_as_short_as_they_can_be_and_still_be_followed() {
    let document = parse(
        r#"<!doctype html><title>t</title><body>
        <a href="/world/africa">Same site</a>
        <a href="https://shop.example/kettles?utm_source=news&utm_medium=x&colour=red&fbclid=abc#reviews">Shop</a>
        <a href="https://partner.example/?utm_campaign=spring">Partner</a>
        <a href="http://old.example/page">Plain http</a>
        <a href="https://docs.example/a/b/">Trailing slash kept on a path</a>
        <a href="mailto:desk@news.example">Desk</a>
        <a href="javascript:void(0)">Script</a>
        </body>"#,
    );
    assert_eq!(
        body(&take(&document, &level(Level::Interactive)), "L1"),
        "\
page
 link \"Same site\"
 link \"Shop\" -> shop.example/kettles?colour=red
 link \"Partner\" -> partner.example
 link \"Plain http\" -> http://old.example/page
 link \"Trailing slash kept on a path\" -> docs.example/a/b/
 link \"Desk\" -> mailto:desk@news.example
 link \"Script\"
"
    );
}

#[test]
fn links_to_one_place_are_one_choice_per_region() {
    let document = parse(
        r##"<!doctype html><title>t</title><body>
        <main>
          <a href="/story/1"><img src="a.png" alt=""></a>
          <a href="/story/1">Flood warnings extended</a>
          <a href="/story/1#comments">12 comments</a>
          <a href="/story/1?utm_source=front">Read more</a>
          <a href="/story/2">Second story</a>
          <a href="#top">Back to top</a>
          <a href="#latest">Latest</a>
          <button>Subscribe</button>
        </main>
        <footer><a href="/story/1">Flood warnings extended</a></footer>
        </body>"##,
    );
    // The unnamed image link gives way to the named one; a fragment or a
    // tracking parameter does not make a new destination; same-page anchors
    // stay distinct; another region lists its own copy.
    assert_eq!(
        body(&take(&document, &level(Level::Interactive)), "L1"),
        "\
main
 link \"Flood warnings extended\"
 link \"Second story\"
 link \"Back to top\"
 link \"Latest\"
 button \"Subscribe\"
footer
 link \"Flood warnings extended\"
"
    );
    // Level 0 still counts what is on the page.
    assert!(take(&document, &level(Level::Landmarks)).contains("| 7 links 1 button"));
}

fn many_links() -> Document {
    let links: String = (1..=45)
        .map(|n| format!("<li><a href=\"/topic/{n}\">Topic {n}</a></li>"))
        .collect();
    parse(&format!(
        r#"<!doctype html><title>t</title><body>
        <nav aria-label="Topics"><ul>{links}</ul><button>More</button></nav>
        <main><h1>World</h1><p>Lead story text.</p><a href="/about">About</a></main>
        </body>"#
    ))
}

#[test]
fn a_region_lists_its_first_links_and_counts_the_rest() {
    let document = many_links();
    let text = take(&document, &level(Level::Interactive));
    assert_eq!(text.matches(" link \"Topic ").count(), DEFAULT_MAX_LINKS);
    assert!(text.contains(" link \"Topic 20\"\n") && !text.contains("\"Topic 21\""));
    // The button after the links is still printed, and the count comes last.
    let nav = text.split_once("L1\n").unwrap().1.split_once("\nm").unwrap().0;
    assert!(nav.ends_with(" button \"More\"\n \u{2026} +25 more links"), "{nav}");
    assert!(text.contains(" link \"About\"\n"), "other regions are unaffected");

    let all = take(
        &document,
        &Options {
            level: Level::Interactive,
            max_links: None,
            ..Options::default()
        },
    );
    assert_eq!(all.matches(" link \"Topic ").count(), 45);
    assert!(!all.contains("more link"));

    let few = take(
        &document,
        &Options {
            level: Level::Interactive,
            max_links: Some(1),
            ..Options::default()
        },
    );
    assert!(few.contains(" \u{2026} +44 more links\n") && !few.contains("+0"));

    // Asking for the region is asking for all of it.
    let nav_reference = text
        .lines()
        .find_map(|line| line.strip_suffix(" nav"))
        .expect("the nav marker line");
    let region = resolve_reference(&document, nav_reference);
    assert!(region.is_some());
    let whole = take(
        &document,
        &Options {
            level: Level::Interactive,
            region,
            ..Options::default()
        },
    );
    assert_eq!(whole.matches(" link \"Topic ").count(), 45);
}

#[test]
fn level_2_collapses_navigation_to_one_line_until_asked() {
    let document = many_links();
    let text = take(&document, &level(Level::Text));
    let lines: Vec<&str> = text.lines().skip_while(|line| *line != "L2").collect();
    assert_eq!(lines.len(), 6, "{text}");
    let (reference, rest) = lines[1].split_once(' ').unwrap();
    assert_eq!(rest, "nav \"Topics\" | 45 links 1 button 91 words | collapsed");
    assert!(lines[2].ends_with(" main"));
    assert_eq!(&lines[3..], ["# World", "Lead story text.", "About"]);
    assert!(!text.contains("Topic 7"));

    let expanded = take(
        &document,
        &Options {
            level: Level::Text,
            expand_navigation: true,
            ..Options::default()
        },
    );
    assert!(expanded.contains("- Topic 7\n") && !expanded.contains("collapsed"));

    // The reference on the collapsed line opens it.
    let region = resolve_reference(&document, reference);
    let opened = take(
        &document,
        &Options {
            level: Level::Text,
            region,
            ..Options::default()
        },
    );
    assert!(
        opened.contains("- Topic 45\n") && !opened.contains("collapsed"),
        "{opened}"
    );
}
