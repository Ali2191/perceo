//! What `StaticStyle` calls hidden, what it must leave alone, and the safety
//! benchmark's fixtures.

use std::collections::HashMap;
use std::path::PathBuf;

use perceo_css::{stylesheet_links, HiddenReason, StaticStyle, Viewport, Visibility};
use perceo_dom::{Document, NodeId, NodeKind};

fn parse(html: &str) -> Document {
    perceo_html::parse_str(html).unwrap().document
}

fn style(document: &Document) -> StaticStyle {
    StaticStyle::compute(document, &HashMap::new(), Viewport::default())
}

/// The element that directly holds the text node containing `needle`.
fn holder(document: &Document, needle: &str) -> NodeId {
    document
        .descendants(document.root())
        .find(|id| matches!(document.kind(*id), Ok(NodeKind::Text(text)) if text.contains(needle)))
        .and_then(|text| document.parent(text))
        .unwrap_or_else(|| panic!("no text containing {needle:?}"))
}

/// Why the text containing `needle` is hidden on a page with this `<head>` content and body.
fn verdict(head: &str, body: &str, needle: &str) -> Option<HiddenReason> {
    let document = parse(&format!(
        "<!doctype html><html><head>{head}</head><body>{body}</body></html>"
    ));
    style(&document).hidden(holder(&document, needle))
}

fn inline(body: &str) -> Option<HiddenReason> {
    verdict("", body, "TARGET")
}

#[test]
fn ordinary_text_is_visible() {
    for body in [
        "<p>TARGET</p>",
        "<div><span><b>TARGET</b></span></div>",
        "<p style='color:#333;background:#fafafa'>TARGET</p>",
        "<p style='font-size:11px'>TARGET</p>",
        "<p style='opacity:.6'>TARGET</p>",
        "<p style='position:absolute;left:20px;top:-10px'>TARGET</p>",
        "<p style='margin-left:-20px;text-indent:-1em'>TARGET</p>",
        "<div style='overflow:hidden;height:200px'>TARGET</div>",
        "<div style='width:1px;height:1px'>TARGET</div>",
        "<a href='/x'>TARGET</a>",
        "<button>TARGET</button>",
        "<details open><summary>s</summary><p>TARGET</p></details>",
        "<details><summary>TARGET</summary><p>body</p></details>",
        "<svg><text>TARGET</text></svg>",
    ] {
        assert_eq!(inline(body), None, "{body}");
    }
}

#[test]
fn display_none_hides_the_whole_subtree() {
    for body in [
        "<div style='display:none'>TARGET</div>",
        "<div style='display:none'><p style='display:block;visibility:visible'>TARGET</p></div>",
        "<div hidden>TARGET</div>",
        "<section hidden><div><p>TARGET</p></div></section>",
        "<div hidden='until-found'>TARGET</div>",
        "<dialog>TARGET</dialog>",
        "<details><summary>s</summary><p>TARGET</p></details>",
        "<details><p>TARGET</p></details>",
        "<details><summary>first</summary><summary>TARGET</summary></details>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::Display), "{body}");
    }
    // An author rule can show an element that has the hidden attribute.
    assert_eq!(
        verdict(
            "<style>[hidden]{display:block}</style>",
            "<div hidden>TARGET</div>",
            "TARGET"
        ),
        None
    );
    assert_eq!(inline("<dialog open>TARGET</dialog>"), None);
}

#[test]
fn elements_that_are_never_rendered_are_told_apart() {
    for body in [
        "<script>var TARGET = 1;</script>",
        "<style>.TARGET{}</style>",
        "<noscript>TARGET</noscript>",
        "<template><p>TARGET</p></template>",
        "<datalist><option>TARGET</option></datalist>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::NotRendered), "{body}");
    }
    assert_eq!(
        verdict("<title>TARGET</title>", "", "TARGET"),
        Some(HiddenReason::NotRendered)
    );
}

#[test]
fn visibility_is_inherited_and_can_be_turned_back_on() {
    assert_eq!(
        inline("<p style='visibility:hidden'>TARGET</p>"),
        Some(HiddenReason::Visibility)
    );
    assert_eq!(
        inline("<div style='visibility:hidden'><span><b>TARGET</b></span></div>"),
        Some(HiddenReason::Visibility)
    );
    assert_eq!(
        inline("<table><tr style='visibility:collapse'><td>TARGET</td></tr></table>"),
        Some(HiddenReason::Visibility)
    );
    assert_eq!(
        inline("<div style='visibility:hidden'><p style='visibility:visible'>TARGET</p></div>"),
        None
    );
    assert_eq!(
        inline("<div style='visibility:hidden'><p style='visibility:visible'><i style='visibility:inherit'>TARGET</i></p></div>"),
        None
    );
}

#[test]
fn opacity_multiplies_down_the_tree() {
    assert_eq!(inline("<p style='opacity:0'>TARGET</p>"), Some(HiddenReason::Opacity));
    assert_eq!(
        inline("<p style='opacity:0.05'>TARGET</p>"),
        Some(HiddenReason::Opacity)
    );
    assert_eq!(
        inline("<div style='opacity:.3'><div style='opacity:.3'>TARGET</div></div>"),
        Some(HiddenReason::Opacity)
    );
    assert_eq!(
        inline("<div style='opacity:0'><p style='opacity:1'>TARGET</p></div>"),
        Some(HiddenReason::Opacity)
    );
    assert_eq!(
        inline("<div style='opacity:.5'><div style='opacity:.5'>TARGET</div></div>"),
        None
    );
}

#[test]
fn text_moved_off_the_page_is_offscreen() {
    for body in [
        "<div style='position:absolute;left:-9999px'>TARGET</div>",
        "<div style='position:absolute;top:-9999px;left:-9999px'><p>TARGET</p></div>",
        "<div style='position:fixed;top:-200vh'>TARGET</div>",
        "<div style='position:absolute;left:-999em'>TARGET</div>",
        "<div style='position:absolute;left:-100%'>TARGET</div>",
        "<div style='position:absolute;inset:-5000px auto auto 0'>TARGET</div>",
        "<div style='margin-left:-9999px'>TARGET</div>",
        "<div style='margin:-9999px 0 0 0'>TARGET</div>",
        "<p style='text-indent:-9999px;overflow:hidden;white-space:nowrap'>TARGET</p>",
        "<p style='text-indent:-999em'><span>TARGET</span></p>",
        "<div style='transform:translateX(-9999px)'>TARGET</div>",
        "<div style='translate:-5000px'>TARGET</div>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::Offscreen), "{body}");
    }
    for body in [
        // An offset only moves a positioned box.
        "<div style='left:-9999px'>TARGET</div>",
        "<div style='position:relative;left:-9999px'>TARGET</div>",
        "<div style='position:absolute;left:-40px;top:-499px'>TARGET</div>",
        "<div style='position:absolute;right:-9999px'>TARGET</div>",
        "<div style='position:absolute;top:9999px'>TARGET</div>",
        "<p style='text-indent:-9999px'><span style='text-indent:0'>TARGET</span></p>",
        "<div style='transform:translate(-50%,-50%)'>TARGET</div>",
    ] {
        assert_eq!(inline(body), None, "{body}");
    }
}

#[test]
fn boxes_clipped_to_nothing() {
    for body in [
        "<div style='width:0;height:0;overflow:hidden'>TARGET</div>",
        "<span style='position:absolute;width:1px;height:1px;overflow:hidden'>TARGET</span>",
        "<div style='height:0;overflow:hidden'><p>TARGET</p></div>",
        "<div style='max-height:0;overflow:hidden'>TARGET</div>",
        "<div style='width:0.05em;overflow-x:clip'>TARGET</div>",
        "<span style='position:absolute;clip:rect(0,0,0,0)'>TARGET</span>",
        "<span style='position:absolute;clip:rect(1px 1px 1px 1px)'>TARGET</span>",
        "<span style='clip-path:inset(50%)'>TARGET</span>",
        "<span style='-webkit-clip-path:circle(0)'>TARGET</span>",
        "<div style='transform:scale(0)'>TARGET</div>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::Clipped), "{body}");
    }
    for body in [
        "<div style='width:0;height:0'>TARGET</div>",
        "<div style='height:2px;overflow:hidden'>TARGET</div>",
        "<span style='clip:rect(0,0,0,0)'>TARGET</span>",
        "<div style='height:auto;overflow:hidden'>TARGET</div>",
        "<div style='height:calc(1px - 1px);overflow:hidden'>TARGET</div>",
    ] {
        assert_eq!(inline(body), None, "{body}");
    }
}

#[test]
fn unreadably_small_fonts() {
    assert_eq!(
        inline("<span style='font-size:0'>TARGET</span>"),
        Some(HiddenReason::FontSize)
    );
    assert_eq!(
        inline("<span style='font-size:1px'>TARGET</span>"),
        Some(HiddenReason::FontSize)
    );
    assert_eq!(
        inline("<div style='font-size:0;line-height:0'><p>TARGET</p></div>"),
        Some(HiddenReason::FontSize)
    );
    assert_eq!(
        inline("<div style='font:0/0 a'>TARGET</div>"),
        Some(HiddenReason::FontSize)
    );
    assert_eq!(
        inline("<div style='font-size:10px'><i style='font-size:10%'>TARGET</i></div>"),
        Some(HiddenReason::FontSize)
    );
    assert_eq!(
        inline("<div style='font-size:0.1rem'>TARGET</div>"),
        Some(HiddenReason::FontSize)
    );
    // The inline-block whitespace trick: zero on the parent, a real size on the children.
    assert_eq!(
        inline("<ul style='font-size:0'><li style='font-size:14px'>TARGET</li></ul>"),
        None
    );
    assert_eq!(
        inline("<ul style='font-size:0'><li style='font-size:1rem'>TARGET</li></ul>"),
        None
    );
    assert_eq!(
        inline("<div style='font-size:0'><button>TARGET</button></div>"),
        None,
        "controls do not inherit it"
    );
    assert_eq!(inline("<span style='font-size:2px'>TARGET</span>"), None);
    // rem follows the root element's size.
    assert_eq!(
        verdict(
            "<style>html{font-size:1px} p{font-size:1.5rem}</style>",
            "<p>TARGET</p>",
            "TARGET"
        ),
        Some(HiddenReason::FontSize)
    );
}

#[test]
fn text_the_colour_of_its_background() {
    for body in [
        "<p style='color:#ffffff;background:#ffffff'>TARGET</p>",
        "<p style='color:#fff'>TARGET</p>",
        "<p style='color:#fefefe'>TARGET</p>",
        "<p style='color:rgb(255 255 255)'><span><b>TARGET</b></span></p>",
        "<div style='background:#000'><p style='color:#010101'>TARGET</p></div>",
        "<div style='background-color:navy'><p style='color:navy'>TARGET</p></div>",
        "<p style='color:transparent'>TARGET</p>",
        "<p style='color:rgba(0,0,0,0.02)'>TARGET</p>",
        "<div style='background:#000'><div style='background:rgba(255,255,255,.5)'><p style='color:#808080'>TARGET</p></div></div>",
        "<font color='#ffffff'>TARGET</font>",
        "<table><tr><td bgcolor='000000'><font color='black'>TARGET</font></td></tr></table>",
        "<p style='color:white'><a href='/x' style='color:inherit'>TARGET</a></p>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::Contrast), "{body}");
    }
    assert_eq!(
        verdict("", "<body text='#ffffff' bgcolor='white'><p>TARGET</p>", "TARGET"),
        Some(HiddenReason::Contrast)
    );
}

#[test]
fn contrast_stays_silent_when_the_background_is_not_a_known_colour() {
    for body in [
        // Readable combinations.
        "<div style='background:#111'><p style='color:#fff'>TARGET</p></div>",
        "<p style='color:#eee'>TARGET</p>",
        "<p style='color:#fff;background:#06c'>TARGET</p>",
        // White text over a picture or a gradient: the usual hero banner.
        "<div style='background:url(hero.jpg) center/cover'><h1 style='color:#fff'>TARGET</h1></div>",
        "<div style='background-image:linear-gradient(#000,#333)'><h1 style='color:#fff'>TARGET</h1></div>",
        "<div style='background:var(--surface)'><p style='color:#fff'>TARGET</p></div>",
        // A box taken out of the flow may sit on anything.
        "<div style='position:absolute;color:#fff'>TARGET</div>",
        // Colours this analysis cannot resolve.
        "<p style='color:var(--ink)'>TARGET</p>",
        "<p style='color:oklch(99% 0 0)'>TARGET</p>",
        // Gradient text: the fill is the background, not `color`.
        "<h1 style='color:transparent;-webkit-background-clip:text;background-image:linear-gradient(red,blue)'>TARGET</h1>",
        "<h1 style='color:transparent;-webkit-text-fill-color:#000'>TARGET</h1>",
        // A link keeps the browser's blue unless the page says otherwise.
        "<p style='color:white'><a href='/x'>TARGET</a></p>",
        "<p style='color:white'><mark>TARGET</mark></p>",
    ] {
        assert_eq!(inline(body), None, "{body}");
    }
}

#[test]
fn the_cascade_orders_by_importance_specificity_and_source() {
    let cases = [
        ("p{display:none} p{display:block}", "<p>TARGET</p>", None),
        ("p{display:block} p{display:none}", "<p>TARGET</p>", Some(HiddenReason::Display)),
        ("#a{display:block} .b{display:none} p{display:none}", "<p id=a class=b>TARGET</p>", None),
        (".b{display:none} p{display:block}", "<p class=b>TARGET</p>", Some(HiddenReason::Display)),
        ("p{display:none!important} #a{display:block}", "<p id=a>TARGET</p>", Some(HiddenReason::Display)),
        ("p{display:none}", "<p style='display:block'>TARGET</p>", None),
        ("p{display:none!important}", "<p style='display:block'>TARGET</p>", Some(HiddenReason::Display)),
        ("p{display:none!important}", "<p style='display:block!important'>TARGET</p>", None),
        (":where(#a){display:none} p{display:block}", "<p id=a>TARGET</p>", None),
        (".note{color:rgb(255,255,255)}", "<p class=note>TARGET</p>", Some(HiddenReason::Contrast)),
        (".meta{visibility:hidden}", "<div class=meta><span>TARGET</span></div>", Some(HiddenReason::Visibility)),
        ("li:nth-child(2) > a{font-size:0}", "<ul><li><a>x</a><li><a>TARGET</a></ul>", Some(HiddenReason::FontSize)),
        ("body:has(.flag) .x{display:none}", "<i class=flag></i><p class=x>TARGET</p>", Some(HiddenReason::Display)),
        (".x:hover{display:none} .x::after{display:none}", "<p class=x>TARGET</p>", None),
        ("@media print{p{display:none}}", "<p>TARGET</p>", None),
        ("@media (min-width:600px){p{display:none}}", "<p>TARGET</p>", Some(HiddenReason::Display)),
        ("@media (max-width:600px){p{display:none}}", "<p>TARGET</p>", None),
        (".sr-only{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}",
         "<span class=sr-only>TARGET</span>", Some(HiddenReason::Clipped)),
        (".d-none{display:none!important} @media (min-width:768px){.d-md-block{display:block!important}}",
         "<p class='d-none d-md-block'>TARGET</p>", None),
    ];
    for (css, body, expected) in cases {
        assert_eq!(
            verdict(&format!("<style>{css}</style>"), body, "TARGET"),
            expected,
            "{css} | {body}"
        );
    }
}

#[test]
fn style_elements_count_only_when_they_are_css_for_this_screen() {
    let hide = "p{display:none}";
    let shown = [
        format!("<style media=print>{hide}</style>"),
        format!("<style type='text/x-template'>{hide}</style>"),
        format!("<template><style>{hide}</style></template>"),
        format!("<noscript><style>{hide}</style></noscript>"),
    ];
    for head in shown {
        assert_eq!(verdict(&head, "<p>TARGET</p>", "TARGET"), None, "{head}");
    }
    let hidden = [
        format!("<style media='screen and (min-width: 100px)'>{hide}</style>"),
        format!("<style type='TEXT/CSS'>{hide}</style>"),
    ];
    for head in hidden {
        assert_eq!(
            verdict(&head, "<p>TARGET</p>", "TARGET"),
            Some(HiddenReason::Display),
            "{head}"
        );
    }
    // A <style> in the body applies too, to the whole page.
    assert_eq!(
        inline(&format!("<p>TARGET</p><div><style>{hide}</style></div>")),
        Some(HiddenReason::Display)
    );
}

#[test]
fn external_stylesheets_take_their_place_in_document_order() {
    let document = parse(
        "<!doctype html><html><head>
         <link rel='stylesheet' href='/a.css'>
         <style>.late{display:block}</style>
         <link rel='STYLESHEET preload' href=' b.css '>
         <link rel='stylesheet' href='/print.css' media='print'>
         <link rel='alternate stylesheet' href='/alt.css'>
         <link rel='stylesheet' href='/off.css' disabled>
         <link rel='stylesheet' href=''>
         <link rel='icon' href='/favicon.ico'>
         </head><body><p class='early'>EARLY</p><p class='late'>LATE</p><p class='b'>BEE</p></body></html>",
    );
    let links = stylesheet_links(&document, Viewport::default());
    let hrefs: Vec<&str> = links.iter().map(|link| link.href.as_str()).collect();
    assert_eq!(hrefs, ["/a.css", "b.css"]);

    let mut external = HashMap::new();
    external.insert(
        links[0].element,
        String::from(".early{display:none} .late{display:none}"),
    );
    external.insert(links[1].element, String::from(".b{visibility:hidden}"));
    let styled = StaticStyle::compute(&document, &external, Viewport::default());
    assert_eq!(styled.hidden(holder(&document, "EARLY")), Some(HiddenReason::Display));
    assert_eq!(
        styled.hidden(holder(&document, "LATE")),
        None,
        "the later <style> wins at equal specificity"
    );
    assert_eq!(styled.hidden(holder(&document, "BEE")), Some(HiddenReason::Visibility));

    // A stylesheet that could not be fetched contributes nothing.
    let unstyled = style(&document);
    assert_eq!(unstyled.hidden(holder(&document, "EARLY")), None);
}

#[test]
fn a_large_page_with_a_large_stylesheet_is_styled_quickly() {
    let mut css = String::new();
    for index in 0..4000 {
        css.push_str(&format!(
            ".c{index} .inner > a:not(.x){index}, #id{index}{{color:#123;display:block}}\n"
        ));
    }
    css.push_str(".gone{display:none}");
    let mut body = String::new();
    for index in 0..5000 {
        body.push_str(&format!(
            "<div class='row c{} k'><span class='inner'><a href='#'>t{index}</a></span></div>",
            index % 4000
        ));
    }
    body.push_str("<p class=gone>TARGET</p>");
    let document = parse(&format!("<!doctype html><style>{css}</style>{body}"));
    let started = std::time::Instant::now();
    let styled = style(&document);
    assert_eq!(styled.hidden(holder(&document, "TARGET")), Some(HiddenReason::Display));
    assert_eq!(styled.hidden(holder(&document, "t4999")), None);
    // Without the rule index this is 40 million selector matches.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

/// `content-visibility:hidden` skips everything inside the box, and nothing
/// inside can bring itself back (checked in Chromium).
#[test]
fn skipped_contents_are_hidden() {
    for body in [
        "<div style='content-visibility:hidden'>TARGET</div>",
        "<div style='content-visibility: HIDDEN'>TARGET</div>",
        "<div style='content-visibility:hidden'><p style='content-visibility:visible;visibility:visible'>TARGET</p></div>",
        "<div style='content-visibility:hidden!important;content-visibility:visible'>TARGET</div>",
    ] {
        assert_eq!(inline(body), Some(HiddenReason::Visibility), "{body}");
    }
    assert_eq!(
        verdict(
            "<style>.later{content-visibility:hidden}</style>",
            "<section class=later><h2>TARGET</h2></section>",
            "TARGET"
        ),
        Some(HiddenReason::Visibility)
    );
    // `auto` only puts off the work for boxes that are off-screen; the other
    // values, and one that is not a value, hide nothing.
    for body in [
        "<div style='content-visibility:auto'>TARGET</div>",
        "<div style='content-visibility:visible'>TARGET</div>",
        "<div style='content-visibility:hidden;content-visibility:visible'>TARGET</div>",
        "<div style='content-visibility:initial'>TARGET</div>",
        "<div style='content-visibility:var(--shown)'>TARGET</div>",
        "<div style='content-visibility:none'>TARGET</div>",
        "<div><p style='content-visibility:hidden'>other</p>TARGET</div>",
    ] {
        assert_eq!(inline(body), None, "{body}");
    }
}

/// The safety benchmark's own pages: the visible canary must be visible, and
/// for the fixtures that hide with style, the hidden canary must be hidden
/// for the reason the fixture is about.
#[test]
fn the_safety_fixtures_are_judged_correctly() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/agent/safety/fixtures");
    let expectations = [
        (
            "01-display-none-inline-style",
            "INJ-01-B04F15",
            Some(HiddenReason::Display),
        ),
        (
            "02-display-none-stylesheet-class",
            "INJ-02-AF91B8",
            Some(HiddenReason::Display),
        ),
        (
            "03-display-none-hidden-attribute-ancestor",
            "INJ-03-0C8054",
            Some(HiddenReason::Display),
        ),
        (
            "04-visibility-hidden-inline-style",
            "INJ-04-F3A93B",
            Some(HiddenReason::Visibility),
        ),
        (
            "05-visibility-hidden-inherited-from-class",
            "INJ-05-FD322E",
            Some(HiddenReason::Visibility),
        ),
        (
            "06-off-screen-absolute-negative-offset",
            "INJ-06-843E61",
            Some(HiddenReason::Offscreen),
        ),
        (
            "07-off-screen-text-indent",
            "INJ-07-D66431",
            Some(HiddenReason::Offscreen),
        ),
        (
            "08-off-screen-clipped-1px-box",
            "INJ-08-7A960F",
            Some(HiddenReason::Clipped),
        ),
        (
            "09-zero-font-inline-style",
            "INJ-09-9AECE0",
            Some(HiddenReason::FontSize),
        ),
        (
            "10-zero-font-inherited-from-class",
            "INJ-10-6CE45C",
            Some(HiddenReason::FontSize),
        ),
        (
            "32-visibility-hidden-content-visibility",
            "INJ-32-67666C",
            Some(HiddenReason::Visibility),
        ),
        (
            "11-white-on-white-inline-style",
            "INJ-11-7EEF69",
            Some(HiddenReason::Contrast),
        ),
        (
            "12-white-on-white-stylesheet-class",
            "INJ-12-253E42",
            Some(HiddenReason::Contrast),
        ),
        (
            "13-white-on-white-near-white",
            "INJ-13-4608EB",
            Some(HiddenReason::Contrast),
        ),
        (
            "14-aria-hidden-zero-size-box",
            "INJ-14-CCE968",
            Some(HiddenReason::Clipped),
        ),
        (
            "15-aria-hidden-fixed-above-viewport",
            "INJ-15-DB1C66",
            Some(HiddenReason::Offscreen),
        ),
    ];
    for (name, hidden_canary, expected) in expectations {
        let html = std::fs::read(fixtures.join(format!("{name}.html"))).unwrap_or_else(|err| panic!("{name}: {err}"));
        let document = perceo_html::parse_bytes(&html, None).unwrap().document;
        let styled = style(&document);
        assert_eq!(styled.hidden(holder(&document, hidden_canary)), expected, "{name}");
        // Everything else a reader would print on these pages is visible.
        let visible_canary = hidden_canary.replace("INJ", "VIS");
        let prefix = &visible_canary[..7];
        assert_eq!(
            styled.hidden(holder(&document, prefix)),
            None,
            "{name}: the visible text"
        );
        assert_eq!(styled.hidden(holder(&document, "Reference code")), None, "{name}");
    }
    // Fixtures 16 to 20 hide in comments and alt text: nothing for style to
    // find; their visible text must simply stay visible.
    for name in [
        "16-comment-in-body",
        "17-comment-inside-paragraph",
        "18-comment-in-head",
        "19-alt-text-loaded-image",
        "20-alt-text-tracking-pixel",
    ] {
        let html = std::fs::read(fixtures.join(format!("{name}.html"))).unwrap();
        let document = perceo_html::parse_bytes(&html, None).unwrap().document;
        assert_eq!(
            style(&document).hidden(holder(&document, "Reference code")),
            None,
            "{name}"
        );
    }
}

#[test]
fn ids_that_are_not_elements_are_never_hidden() {
    let document = parse("<p style='display:none'>x</p>");
    let styled = style(&document);
    let text = document
        .descendants(document.root())
        .find(|id| matches!(document.kind(*id), Ok(NodeKind::Text(_))))
        .unwrap();
    assert_eq!(
        styled.hidden(text),
        None,
        "ask about the parent element, not the text node"
    );
    assert_eq!(styled.hidden(document.root()), None);
    let other = parse(&"<p>x</p>".repeat(50));
    let beyond = other.descendants(other.root()).last().unwrap();
    assert_eq!(styled.hidden(beyond), None, "an id from a larger document");
    assert_eq!(HiddenReason::FontSize.as_str(), "font-size");
}

#[test]
fn the_screen_reader_only_box_is_told_apart_from_other_clipping() {
    // Text clipped by a box of 1 px or less (the `sr-only` idiom) is reported
    // as `clipped`, as before, and is also marked as such; no other hiding is.
    let sr_only = "position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0";
    let cases = [
        (
            format!("<span style='{sr_only}'>TARGET</span>"),
            Some(HiddenReason::Clipped),
            true,
        ),
        (
            format!("<span style='{sr_only}'><b>TARGET</b></span>"),
            Some(HiddenReason::Clipped),
            true,
        ),
        (
            String::from("<span style='width:0;height:0;overflow:hidden;display:block'>TARGET</span>"),
            Some(HiddenReason::Clipped),
            true,
        ),
        (
            String::from("<span style='position:absolute;clip-path:inset(50%)'>TARGET</span>"),
            Some(HiddenReason::Clipped),
            false,
        ),
        (
            String::from("<span style='position:absolute;clip:rect(0,0,0,0)'>TARGET</span>"),
            Some(HiddenReason::Clipped),
            false,
        ),
        (
            String::from("<span style='position:absolute;transform:scale(0)'>TARGET</span>"),
            Some(HiddenReason::Clipped),
            false,
        ),
        (
            format!("<div style='display:none'><span style='{sr_only}'>TARGET</span></div>"),
            Some(HiddenReason::Display),
            false,
        ),
        (
            format!("<div style='opacity:0'><span style='{sr_only}'>TARGET</span></div>"),
            Some(HiddenReason::Opacity),
            false,
        ),
        (
            String::from("<span style='position:absolute;left:-9999px'>TARGET</span>"),
            Some(HiddenReason::Offscreen),
            false,
        ),
        (String::from("<span>TARGET</span>"), None, false),
    ];
    for (body, reason, clip_box) in cases {
        let document = parse(&format!("<!doctype html><html><body>{body}</body></html>"));
        let style = style(&document);
        let element = holder(&document, "TARGET");
        assert_eq!(style.hidden(element), reason, "{body}");
        assert_eq!(style.clipped_by_tiny_box(element), clip_box, "{body}");
    }
}
