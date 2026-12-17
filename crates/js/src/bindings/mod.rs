//! The bindings between JavaScript and the engine.
//!
//! * `generated` is written at build time by `perceo-webidl-codegen` from
//!   the specifications' WebIDL and `manifest.txt`: one V8 callback per
//!   exposed member, and the function that builds the interface templates.
//!   It contains no `unsafe`.
//! * [`support`] is what those callbacks are written against.
//! * `impls` holds the behaviour: one safe function per member, working on
//!   the arena document and the page's [`Realm`](crate::realm::Realm).

pub(crate) mod host;
mod impls;
pub(crate) use impls::window::install_named_elements;
pub(crate) mod support;

/// Generated code: see the module documentation. Its callback names join
/// the interface and the member with two underscores. Every callback has the
/// same shape whether or not it reads its arguments or adds members, so
/// unused bindings are allowed here and nowhere else.
#[allow(non_snake_case, dead_code, unused_variables, unused_mut, clippy::all)]
mod generated {
    use perceo_dom::NodeId;

    use super::impls;
    use super::support::*;

    include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
}

pub(crate) use generated::{build_templates, install_namespaces, InterfaceId, GLOBAL_INTERFACE};

/// What implementations import.
pub(crate) mod prelude {
    pub(crate) use perceo_dom::{Namespace, NodeId, NodeKind};

    pub(crate) use super::support::{
        new_object, node_of, set_state, state_of, throw, Cx, FromJs, Global, NullToEmpty, TemplateBuilder, Throw,
    };
    pub(crate) use super::InterfaceId;
    pub(crate) use crate::realm::Realm;
}

/// The interface of an HTML element, by its tag name (the HTML Standard's
/// element index). Names with a hyphen are custom elements; names the
/// standard does not know are `HTMLUnknownElement`.
pub(crate) fn html_interface(tag: &str) -> InterfaceId {
    use InterfaceId as I;
    match tag {
        "a" => I::HTMLAnchorElement,
        "area" => I::HTMLAreaElement,
        "audio" => I::HTMLAudioElement,
        "base" => I::HTMLBaseElement,
        "blockquote" | "q" => I::HTMLQuoteElement,
        "body" => I::HTMLBodyElement,
        "br" => I::HTMLBRElement,
        "button" => I::HTMLButtonElement,
        "canvas" => I::HTMLCanvasElement,
        "caption" => I::HTMLTableCaptionElement,
        "col" | "colgroup" => I::HTMLTableColElement,
        "data" => I::HTMLDataElement,
        "datalist" => I::HTMLDataListElement,
        "del" | "ins" => I::HTMLModElement,
        "details" => I::HTMLDetailsElement,
        "dialog" => I::HTMLDialogElement,
        "div" => I::HTMLDivElement,
        "dl" => I::HTMLDListElement,
        "embed" => I::HTMLEmbedElement,
        "fieldset" => I::HTMLFieldSetElement,
        "form" => I::HTMLFormElement,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => I::HTMLHeadingElement,
        "head" => I::HTMLHeadElement,
        "hr" => I::HTMLHRElement,
        "html" => I::HTMLHtmlElement,
        "iframe" => I::HTMLIFrameElement,
        "img" => I::HTMLImageElement,
        "input" => I::HTMLInputElement,
        "label" => I::HTMLLabelElement,
        "legend" => I::HTMLLegendElement,
        "li" => I::HTMLLIElement,
        "link" => I::HTMLLinkElement,
        "map" => I::HTMLMapElement,
        "menu" => I::HTMLMenuElement,
        "meta" => I::HTMLMetaElement,
        "meter" => I::HTMLMeterElement,
        "object" => I::HTMLObjectElement,
        "ol" => I::HTMLOListElement,
        "optgroup" => I::HTMLOptGroupElement,
        "option" => I::HTMLOptionElement,
        "output" => I::HTMLOutputElement,
        "p" => I::HTMLParagraphElement,
        "picture" => I::HTMLPictureElement,
        "pre" | "listing" | "xmp" => I::HTMLPreElement,
        "script" => I::HTMLScriptElement,
        "select" => I::HTMLSelectElement,
        "slot" => I::HTMLSlotElement,
        "source" => I::HTMLSourceElement,
        "span" => I::HTMLSpanElement,
        "style" => I::HTMLStyleElement,
        "table" => I::HTMLTableElement,
        "tbody" | "thead" | "tfoot" => I::HTMLTableSectionElement,
        "td" | "th" => I::HTMLTableCellElement,
        "template" => I::HTMLTemplateElement,
        "textarea" => I::HTMLTextAreaElement,
        "time" => I::HTMLTimeElement,
        "title" => I::HTMLTitleElement,
        "tr" => I::HTMLTableRowElement,
        "track" => I::HTMLTrackElement,
        "ul" => I::HTMLUListElement,
        "video" => I::HTMLVideoElement,
        // The progress element's interface is one of the two definitions the
        // WebIDL parser cannot read, so it is a plain HTMLElement for now.
        "progress" => I::HTMLElement,
        "abbr" | "address" | "article" | "aside" | "b" | "bdi" | "bdo" | "cite" | "code" | "dd" | "dfn" | "dt"
        | "em" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "i" | "kbd" | "main" | "mark" | "nav"
        | "noscript" | "rp" | "rt" | "ruby" | "s" | "samp" | "search" | "section" | "small" | "strong" | "sub"
        | "summary" | "sup" | "u" | "var" | "wbr" | "center" | "big" | "tt" | "strike" | "nobr" | "acronym" => {
            I::HTMLElement
        }
        custom if custom.contains('-') => I::HTMLElement,
        _ => I::HTMLUnknownElement,
    }
}

/// The interface of an SVG element, by its tag name (SVG 2's element
/// index; html5ever gives SVG tags their camel case). Elements SVG 2 does
/// not give an interface of their own are `SVGElement`.
pub(crate) fn svg_interface(tag: &str) -> InterfaceId {
    use InterfaceId as I;
    match tag {
        "a" => I::SVGAElement,
        "circle" => I::SVGCircleElement,
        "defs" => I::SVGDefsElement,
        "desc" => I::SVGDescElement,
        "ellipse" => I::SVGEllipseElement,
        "foreignObject" => I::SVGForeignObjectElement,
        "g" => I::SVGGElement,
        "image" => I::SVGImageElement,
        "line" => I::SVGLineElement,
        "linearGradient" => I::SVGLinearGradientElement,
        "marker" => I::SVGMarkerElement,
        "metadata" => I::SVGMetadataElement,
        "path" => I::SVGPathElement,
        "pattern" => I::SVGPatternElement,
        "polygon" => I::SVGPolygonElement,
        "polyline" => I::SVGPolylineElement,
        "radialGradient" => I::SVGRadialGradientElement,
        "rect" => I::SVGRectElement,
        "script" => I::SVGScriptElement,
        "stop" => I::SVGStopElement,
        "style" => I::SVGStyleElement,
        "svg" => I::SVGSVGElement,
        "switch" => I::SVGSwitchElement,
        "symbol" => I::SVGSymbolElement,
        "text" => I::SVGTextElement,
        "textPath" => I::SVGTextPathElement,
        "title" => I::SVGTitleElement,
        "tspan" => I::SVGTSpanElement,
        "use" => I::SVGUseElement,
        "view" => I::SVGViewElement,
        _ => I::SVGElement,
    }
}

/// Creates an event of type `kind` and dispatches it at `target`. Returns
/// false if a listener cancelled it.
pub(crate) fn fire<'s>(
    cx: &mut support::Cx<'_, 's, '_>,
    target: v8::Local<'s, v8::Object>,
    kind: &str,
    bubbles: bool,
    cancelable: bool,
) -> Result<bool, support::Throw> {
    let event = impls::event::create(cx, kind, bubbles, cancelable)?;
    impls::event_target::dispatch(cx, target, event)
}

/// As [`fire`], for a keyboard event (`keydown`, `keypress`, `keyup`): it
/// bubbles, can be cancelled, and says which key it is.
pub(crate) fn fire_key<'s>(
    cx: &mut support::Cx<'_, 's, '_>,
    target: v8::Local<'s, v8::Object>,
    kind: &str,
    key: &crate::Key,
) -> Result<bool, support::Throw> {
    let event = impls::event::create(cx, kind, true, true)?;
    let global = cx.scope.get_current_context().global(cx.scope);
    // `event instanceof KeyboardEvent`, unless the page replaced the class.
    let prototype = cx
        .get(global, "KeyboardEvent")
        .and_then(|class| v8::Local::<v8::Object>::try_from(class).ok())
        .and_then(|class| cx.get(class, "prototype"))
        .filter(|prototype| prototype.is_object());
    if let Some(prototype) = prototype {
        let _ = event.set_prototype(cx.scope, prototype);
    }
    // A keypress carries the character, the other two the key.
    let character = match key.key.as_str() {
        "Enter" => 13,
        text => text.chars().next().map_or(0, u32::from),
    };
    let (code, char_code) = match kind {
        "keypress" => (character, character),
        _ => (key.key_code, 0),
    };
    for (name, text) in [("key", &key.key), ("code", &key.code)] {
        let text = cx.string(text);
        cx.set(event, name, text.into());
    }
    for (name, number) in [("keyCode", code), ("which", code), ("charCode", char_code)] {
        let number = v8::Integer::new_from_unsigned(cx.scope, number);
        cx.set(event, name, number.into());
    }
    for name in ["repeat", "ctrlKey", "shiftKey", "altKey", "metaKey"] {
        let no = v8::Boolean::new(cx.scope, false);
        cx.set(event, name, no.into());
    }
    impls::event_target::dispatch(cx, target, event)
}
