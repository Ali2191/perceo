//! What an agent's actions do to a page by themselves, without scripts:
//! following a link, submitting a form, ticking a box, typing into a field.
//!
//! These are the HTML Standard's activation behaviours and form submission,
//! reduced to what a page without layout needs. Field state is kept in the
//! content attributes (`value`, `checked`, `selected`), as the bindings keep
//! it, so that a snapshot and a page's scripts read what the agent set.
//!
//! Every function here is pure over the [`Document`]: the caller decides
//! when events fire and what a navigation loads.

use perceo_dom::{Document, Namespace, NodeId};
use perceo_net::Url;

use crate::keys::KeyAction;
use crate::Navigation;

/// What activating (clicking) an element does by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activation {
    /// A link: load this address.
    Follow(Url),
    /// A submit button: submit this form, sent by this button.
    Submit {
        /// The form.
        form: NodeId,
        /// The button that submits it.
        submitter: NodeId,
    },
    /// A checkbox or radio button: its checked state changes.
    Toggle(NodeId),
    /// A `<summary>`: its `<details>` opens or closes.
    Disclose(NodeId),
    /// Nothing happens unless a script listens.
    Nothing,
}

/// Why an action cannot be done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionError(pub String);

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ActionError {}

fn refuse<T>(message: impl Into<String>) -> Result<T, ActionError> {
    Err(ActionError(message.into()))
}

fn is_html(document: &Document, id: NodeId, tag: &str) -> bool {
    document.tag(id) == Some(tag) && document.namespace(id) == Some(Namespace::Html)
}

fn input_type(document: &Document, id: NodeId) -> String {
    document
        .attribute(id, "type")
        .map(|kind| kind.trim().to_ascii_lowercase())
        .filter(|kind| !kind.is_empty())
        .unwrap_or_else(|| String::from("text"))
}

/// True for a `<button>` that submits (its type is `submit`, missing or invalid).
fn is_submit_button(document: &Document, id: NodeId) -> bool {
    if is_html(document, id, "button") {
        let kind = document
            .attribute(id, "type")
            .map(|kind| kind.trim().to_ascii_lowercase());
        return !matches!(kind.as_deref(), Some("button" | "reset"));
    }
    is_html(document, id, "input") && matches!(input_type(document, id).as_str(), "submit" | "image")
}

/// The types of `<input>` that are buttons.
const BUTTON_TYPES: [&str; 4] = ["submit", "image", "button", "reset"];

/// The types of `<input>` without text to edit, buttons aside.
const TEXTLESS_TYPES: [&str; 6] = ["checkbox", "radio", "hidden", "file", "color", "range"];

/// True for a `<button>` and for an `<input>` that is one.
pub(crate) fn is_button(document: &Document, id: NodeId) -> bool {
    is_html(document, id, "button")
        || (is_html(document, id, "input") && BUTTON_TYPES.contains(&input_type(document, id).as_str()))
}

/// True for an `<input>`, a `<textarea>` or a `<select>`.
pub(crate) fn is_field(document: &Document, id: NodeId) -> bool {
    ["input", "textarea", "select"]
        .iter()
        .any(|tag| is_html(document, id, tag))
}

/// True for a field that holds typed text.
pub(crate) fn is_text_field(document: &Document, id: NodeId) -> bool {
    if is_html(document, id, "input") {
        let kind = input_type(document, id);
        return !BUTTON_TYPES.contains(&kind.as_str()) && !TEXTLESS_TYPES.contains(&kind.as_str());
    }
    is_html(document, id, "textarea")
}

/// What Enter in a field does: the HTML Standard's implicit submission. The
/// form is sent through its first submit button; one without a submit button
/// is sent if it has a single text field.
pub(crate) fn implicit_submission(document: &Document, field: NodeId) -> KeyAction {
    if !is_html(document, field, "input") || is_disabled(document, field) {
        return KeyAction::Nothing;
    }
    let Some(form) = form_owner(document, field) else {
        return KeyAction::Nothing;
    };
    let controls = form_controls(document, form);
    match controls.iter().find(|control| is_submit_button(document, **control)) {
        Some(button) if is_disabled(document, *button) => KeyAction::Nothing,
        Some(button) => KeyAction::Click(*button),
        None => {
            let text_fields = controls
                .iter()
                .filter(|control| is_html(document, **control, "input") && is_text_field(document, **control))
                .count();
            if text_fields > 1 {
                KeyAction::Nothing
            } else {
                KeyAction::Submit(form)
            }
        }
    }
}

/// True if `id` or a `<fieldset disabled>` around it disables it.
fn is_disabled(document: &Document, id: NodeId) -> bool {
    if document.attribute(id, "disabled").is_some() {
        return true;
    }
    let mut current = document.parent(id);
    while let Some(parent) = current {
        if is_html(document, parent, "fieldset") && document.attribute(parent, "disabled").is_some() {
            // The first <legend> of a disabled fieldset stays enabled.
            let first_legend = document
                .children(parent)
                .find(|child| is_html(document, *child, "legend"));
            let in_legend = first_legend.is_some_and(|legend| is_inclusive_ancestor(document, legend, id));
            if !in_legend {
                return true;
            }
        }
        current = document.parent(parent);
    }
    false
}

fn is_inclusive_ancestor(document: &Document, ancestor: NodeId, id: NodeId) -> bool {
    let mut current = Some(id);
    while let Some(node) = current {
        if node == ancestor {
            return true;
        }
        current = document.parent(node);
    }
    false
}

/// The element with this `id` attribute, in document order.
fn element_by_id(document: &Document, wanted: &str) -> Option<NodeId> {
    document
        .descendants(document.root())
        .find(|id| document.is_element(*id) && document.attribute(*id, "id") == Some(wanted))
}

/// The form a control belongs to: the one its `form` attribute names, or
/// the nearest `<form>` around it.
pub fn form_owner(document: &Document, control: NodeId) -> Option<NodeId> {
    if let Some(named) = document.attribute(control, "form") {
        return element_by_id(document, named).filter(|form| is_html(document, *form, "form"));
    }
    let mut current = document.parent(control);
    while let Some(parent) = current {
        if is_html(document, parent, "form") {
            return Some(parent);
        }
        current = document.parent(parent);
    }
    None
}

/// The control a `<label>` labels: the one its `for` names, or the first
/// labelable element inside it.
fn labelled_control(document: &Document, label: NodeId) -> Option<NodeId> {
    if let Some(target) = document.attribute(label, "for") {
        return element_by_id(document, target);
    }
    document.descendants(label).skip(1).find(|id| {
        ["input", "select", "textarea", "button"]
            .iter()
            .any(|tag| is_html(document, *id, tag))
    })
}

/// What clicking `element` does by default. A click on something inside a
/// link (a `<span>` in an `<a>`) follows the link, as in a browser.
///
/// # Errors
///
/// Fails for a disabled control and for a link whose address is not one
/// that can be loaded (`javascript:`, `mailto:`).
pub fn activation(document: &Document, element: NodeId, base: &Url) -> Result<Activation, ActionError> {
    let is_control = ["input", "button", "select", "textarea"]
        .iter()
        .any(|tag| is_html(document, element, tag));
    if is_control && is_disabled(document, element) {
        return refuse("the element is disabled");
    }
    if is_html(document, element, "input") {
        match input_type(document, element).as_str() {
            "checkbox" | "radio" => return Ok(Activation::Toggle(element)),
            "submit" | "image" => return submit_of(document, element),
            _ => return Ok(Activation::Nothing),
        }
    }
    if is_submit_button(document, element) {
        return submit_of(document, element);
    }
    // A button of type `button` or `reset` is what a click activates, even
    // inside a link; it does nothing by itself.
    if is_html(document, element, "button") {
        return Ok(Activation::Nothing);
    }
    if is_html(document, element, "label") {
        return match labelled_control(document, element) {
            Some(control) if control != element => activation(document, control, base),
            _ => Ok(Activation::Nothing),
        };
    }
    let mut current = Some(element);
    while let Some(node) = current {
        if (is_html(document, node, "a") || is_html(document, node, "area"))
            && document.attribute(node, "href").is_some()
        {
            return follow(document, node, base);
        }
        if is_html(document, node, "summary") {
            if let Some(details) = document
                .parent(node)
                .filter(|parent| is_html(document, *parent, "details"))
            {
                return Ok(Activation::Disclose(details));
            }
        }
        // Something inside a button activates the button.
        if is_html(document, node, "button") && node != element {
            return activation(document, node, base);
        }
        current = document.parent(node);
    }
    Ok(Activation::Nothing)
}

fn submit_of(document: &Document, submitter: NodeId) -> Result<Activation, ActionError> {
    match form_owner(document, submitter) {
        Some(form) => Ok(Activation::Submit { form, submitter }),
        None => Ok(Activation::Nothing),
    }
}

fn follow(document: &Document, link: NodeId, base: &Url) -> Result<Activation, ActionError> {
    let href = document.attribute(link, "href").unwrap_or("").trim();
    let url = base
        .join(href)
        .map_err(|err| ActionError(format!("the link's address {href:?} is not valid: {err}")))?;
    match url.scheme() {
        "http" | "https" => Ok(Activation::Follow(url)),
        other => refuse(format!(
            "the link leads to a {other}: address, which a browser cannot load"
        )),
    }
}

/// Changes the checked state as a click does: a checkbox flips, a radio
/// button is checked and the others of its group are unchecked. Returns
/// the elements whose state changed.
pub fn toggle(document: &mut Document, control: NodeId) -> Vec<NodeId> {
    let checked = document.attribute(control, "checked").is_some();
    if input_type(document, control) == "radio" {
        if checked {
            return Vec::new();
        }
        let mut changed = uncheck_group(document, control);
        set_checked(document, control, true);
        changed.push(control);
        return changed;
    }
    set_checked(document, control, !checked);
    vec![control]
}

fn set_checked(document: &mut Document, control: NodeId, checked: bool) {
    // Setting or removing an attribute on an element cannot fail.
    if checked {
        let _ = document.set_attribute(control, "checked", "");
    } else {
        let _ = document.remove_attribute(control, "checked");
    }
}

/// Unchecks the other radio buttons of `control`'s group (same name, same form).
fn uncheck_group(document: &mut Document, control: NodeId) -> Vec<NodeId> {
    let Some(name) = document.attribute(control, "name").map(str::to_owned) else {
        return Vec::new();
    };
    let owner = form_owner(document, control);
    let group: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|id| *id != control && is_html(document, *id, "input"))
        .filter(|id| input_type(document, *id) == "radio")
        .filter(|id| document.attribute(*id, "name") == Some(name.as_str()))
        .filter(|id| document.attribute(*id, "checked").is_some())
        .filter(|id| form_owner(document, *id) == owner)
        .collect();
    for id in &group {
        set_checked(document, *id, false);
    }
    group
}

/// Opens or closes a `<details>`.
pub fn disclose(document: &mut Document, details: NodeId) {
    let open = document.attribute(details, "open").is_some();
    if open {
        let _ = document.remove_attribute(details, "open");
    } else {
        let _ = document.set_attribute(details, "open", "");
    }
}

/// What [`fill`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filled {
    /// A text field now holds this value.
    Text(String),
    /// A checkbox or radio button is now checked or not.
    Checked(bool),
    /// A `<select>` now has this option chosen (its visible text).
    Chosen(String),
}

/// Words that check a box, and words that uncheck it.
const CHECKED_WORDS: [&str; 6] = ["true", "on", "yes", "1", "checked", "x"];
const UNCHECKED_WORDS: [&str; 6] = ["false", "off", "no", "0", "unchecked", ""];

/// Puts `value` into a form field, as a person typing or choosing would.
///
/// For a checkbox or radio button `value` says whether it is checked
/// (`true`, `on`, `yes`; `false`, `off`, `no`). For a `<select>` it is an
/// option's value or its visible text.
///
/// # Errors
///
/// Fails for anything that is not a fillable field, for a disabled or
/// read-only field, and for a choice the field does not offer.
pub fn fill(document: &mut Document, field: NodeId, value: &str) -> Result<Filled, ActionError> {
    let is_field = ["input", "select", "textarea"]
        .iter()
        .any(|tag| is_html(document, field, tag));
    if !is_field {
        let tag = document.tag(field).unwrap_or("node").to_owned();
        return refuse(format!(
            "a <{tag}> is not a form field; fill works on inputs, text areas and selects"
        ));
    }
    if is_disabled(document, field) {
        return refuse("the field is disabled");
    }
    if is_html(document, field, "select") {
        return choose(document, field, value);
    }
    if document.attribute(field, "readonly").is_some() {
        return refuse("the field is read-only");
    }
    if is_html(document, field, "textarea") {
        let children: Vec<NodeId> = document.children(field).collect();
        for child in children {
            let _ = document.detach(child);
        }
        if !value.is_empty() {
            document
                .append_text(field, value)
                .map_err(|err| ActionError(format!("cannot set the text: {err}")))?;
        }
        return Ok(Filled::Text(value.to_owned()));
    }
    match input_type(document, field).as_str() {
        "checkbox" | "radio" => {
            let wanted = value.trim().to_ascii_lowercase();
            let checked = if CHECKED_WORDS.contains(&wanted.as_str()) {
                true
            } else if UNCHECKED_WORDS.contains(&wanted.as_str()) {
                false
            } else {
                return refuse(format!("a checkbox or radio button takes true or false, not {value:?}"));
            };
            if checked != document.attribute(field, "checked").is_some() {
                if checked && input_type(document, field) == "radio" {
                    uncheck_group(document, field);
                }
                set_checked(document, field, checked);
            }
            Ok(Filled::Checked(checked))
        }
        kind @ ("submit" | "image" | "button" | "reset" | "file") => {
            refuse(format!("an input of type {kind} cannot be filled"))
        }
        _ => {
            // A value with line breaks in a one-line field loses them, as typed text would.
            let single_line: String = value.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            document
                .set_attribute(field, "value", &single_line)
                .map_err(|err| ActionError(format!("cannot set the value: {err}")))?;
            Ok(Filled::Text(single_line))
        }
    }
}

/// The options of a `<select>`, in order (inside `<optgroup>`s too).
fn options_of(document: &Document, select: NodeId) -> Vec<NodeId> {
    document
        .descendants(select)
        .filter(|id| is_html(document, *id, "option"))
        .collect()
}

/// An option's visible text, whitespace collapsed.
fn option_text(document: &Document, option: NodeId) -> String {
    document
        .text_content(option)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn option_value(document: &Document, option: NodeId) -> String {
    document
        .attribute(option, "value")
        .map_or_else(|| option_text(document, option), str::to_owned)
}

fn choose(document: &mut Document, select: NodeId, value: &str) -> Result<Filled, ActionError> {
    let options = options_of(document, select);
    let wanted = value.trim();
    let found = options
        .iter()
        .find(|option| option_value(document, **option) == wanted)
        .or_else(|| {
            options
                .iter()
                .find(|option| option_text(document, **option).eq_ignore_ascii_case(wanted))
        })
        .copied();
    let Some(chosen) = found else {
        let offered: Vec<String> = options
            .iter()
            .take(20)
            .map(|option| format!("{:?}", option_text(document, *option)))
            .collect();
        return refuse(format!(
            "the select has no option {wanted:?}; it offers {}{}",
            offered.join(", "),
            if options.len() > 20 { ", ..." } else { "" }
        ));
    };
    if document.attribute(chosen, "disabled").is_some() {
        return refuse(format!("the option {wanted:?} is disabled"));
    }
    for option in options {
        if option == chosen {
            let _ = document.set_attribute(option, "selected", "");
        } else {
            let _ = document.remove_attribute(option, "selected");
        }
    }
    Ok(Filled::Chosen(option_text(document, chosen)))
}

/// The value a `<select>` submits: its selected options, or else its first
/// enabled option (a one-choice select always has one chosen).
fn selected_values(document: &Document, select: NodeId) -> Vec<String> {
    let options = options_of(document, select);
    let selected: Vec<String> = options
        .iter()
        .filter(|option| document.attribute(**option, "selected").is_some())
        .filter(|option| document.attribute(**option, "disabled").is_none())
        .map(|option| option_value(document, *option))
        .collect();
    if !selected.is_empty() || document.attribute(select, "multiple").is_some() {
        return selected;
    }
    options
        .iter()
        .find(|option| document.attribute(**option, "disabled").is_none())
        .map(|option| vec![option_value(document, *option)])
        .unwrap_or_default()
}

/// The controls that belong to `form`, in document order.
fn form_controls(document: &Document, form: NodeId) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|id| {
            ["input", "select", "textarea", "button"]
                .iter()
                .any(|tag| is_html(document, *id, tag))
        })
        .filter(|id| form_owner(document, *id) == Some(form))
        .collect()
}

/// The name and value pairs a form submits (the HTML Standard's "entry
/// list"), without files.
pub fn entry_list(document: &Document, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for control in form_controls(document, form) {
        if is_disabled(document, control) {
            continue;
        }
        let is_button = is_html(document, control, "button")
            || (is_html(document, control, "input")
                && matches!(
                    input_type(document, control).as_str(),
                    "submit" | "image" | "button" | "reset"
                ));
        if is_button && Some(control) != submitter {
            continue;
        }
        let name = document.attribute(control, "name").unwrap_or("").to_owned();
        if is_html(document, control, "input") && input_type(document, control) == "image" {
            let prefix = if name.is_empty() {
                String::new()
            } else {
                format!("{name}.")
            };
            entries.push((format!("{prefix}x"), String::from("0")));
            entries.push((format!("{prefix}y"), String::from("0")));
            continue;
        }
        if name.is_empty() {
            continue;
        }
        if is_html(document, control, "select") {
            for value in selected_values(document, control) {
                entries.push((name.clone(), value));
            }
            continue;
        }
        if is_html(document, control, "textarea") {
            let text = document.text_content(control);
            // Line breaks are sent as CR LF.
            let normalised = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
            entries.push((name, normalised));
            continue;
        }
        let value = document.attribute(control, "value").unwrap_or("").to_owned();
        if is_html(document, control, "button") {
            entries.push((name, value));
            continue;
        }
        match input_type(document, control).as_str() {
            "checkbox" | "radio" => {
                if document.attribute(control, "checked").is_some() {
                    let value = document.attribute(control, "value").unwrap_or("on").to_owned();
                    entries.push((name, value));
                }
            }
            // No files are attached.
            "file" => {}
            "hidden" if name.eq_ignore_ascii_case("_charset_") => entries.push((name, String::from("UTF-8"))),
            _ => entries.push((name, value)),
        }
    }
    entries
}

/// The request that submitting `form` with `submitter` makes.
///
/// # Errors
///
/// Fails for a method or an action address that cannot be loaded
/// (`dialog`, `mailto:`, `javascript:`).
pub fn submission(
    document: &Document,
    form: NodeId,
    submitter: Option<NodeId>,
    base: &Url,
    page_url: &Url,
) -> Result<Navigation, ActionError> {
    let from_submitter = |name: &str| submitter.and_then(|button| document.attribute(button, name));
    let action = from_submitter("formaction")
        .or_else(|| document.attribute(form, "action"))
        .map(str::trim)
        .filter(|action| !action.is_empty());
    let mut url = match action {
        Some(action) => base
            .join(action)
            .map_err(|err| ActionError(format!("the form's action {action:?} is not valid: {err}")))?,
        None => page_url.clone(),
    };
    if !matches!(url.scheme(), "http" | "https") {
        return refuse(format!(
            "the form is sent to a {}: address, which a browser cannot load",
            url.scheme()
        ));
    }
    let method = from_submitter("formmethod")
        .or_else(|| document.attribute(form, "method"))
        .map(|method| method.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let enctype = from_submitter("formenctype")
        .or_else(|| document.attribute(form, "enctype"))
        .map(|kind| kind.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let entries = entry_list(document, form, submitter);
    match method.as_str() {
        "dialog" => refuse("the form closes a dialog; it sends nothing"),
        "post" => {
            let (media_type, body) = match enctype.as_str() {
                "multipart/form-data" => multipart(&entries),
                "text/plain" => (String::from("text/plain"), plain(&entries)),
                _ => (
                    String::from("application/x-www-form-urlencoded"),
                    urlencoded(&entries).into_bytes(),
                ),
            };
            Ok(Navigation {
                url,
                method: String::from("POST"),
                body: Some((media_type, body)),
            })
        }
        // `get` and anything invalid: the entries replace the query.
        _ => {
            url.set_query(Some(&urlencoded(&entries)));
            Ok(Navigation::get(url))
        }
    }
}

fn urlencoded(entries: &[(String, String)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(entries)
        .finish()
}

fn plain(entries: &[(String, String)]) -> Vec<u8> {
    entries
        .iter()
        .map(|(name, value)| format!("{name}={value}\r\n"))
        .collect::<String>()
        .into_bytes()
}

/// A `multipart/form-data` body. The boundary is fixed and long enough
/// that a field's text containing it is not a practical concern; one that
/// does is caught and the boundary lengthened.
fn multipart(entries: &[(String, String)]) -> (String, Vec<u8>) {
    let mut boundary = String::from("----perceo-form-boundary-7f3a9c2e5b1d");
    while entries
        .iter()
        .any(|(name, value)| name.contains(&boundary) || value.contains(&boundary))
    {
        boundary.push('x');
    }
    let escape = |name: &str| name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
    let mut body = String::new();
    for (name, value) in entries {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n",
            escape(name)
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    (format!("multipart/form-data; boundary={boundary}"), body.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Document {
        perceo_html::parse_str(html).unwrap().document
    }

    fn by_id(document: &Document, id: &str) -> NodeId {
        element_by_id(document, id).unwrap_or_else(|| panic!("no element #{id}"))
    }

    fn fill_id(document: &mut Document, id: &str, value: &str) -> Result<Filled, ActionError> {
        let field = by_id(document, id);
        fill(document, field, value)
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_click_inside_a_link_follows_it_and_other_schemes_are_refused() {
        let document = page(
            r##"<a id=a href="/docs?x=1"><span id=s>Docs</span></a>
            <a id=m href="mailto:a@b.test">mail</a><a id=n>no href</a>
            <a href="/x"><button id=b type=button>in link</button></a>
            <details id=d><summary id=su>More</summary>hidden</details>"##,
        );
        let base = url("https://a.test/dir/page");
        let expected = Activation::Follow(url("https://a.test/docs?x=1"));
        assert_eq!(activation(&document, by_id(&document, "a"), &base).unwrap(), expected);
        assert_eq!(activation(&document, by_id(&document, "s"), &base).unwrap(), expected);
        assert!(activation(&document, by_id(&document, "m"), &base)
            .unwrap_err()
            .0
            .contains("mailto"));
        assert_eq!(
            activation(&document, by_id(&document, "n"), &base).unwrap(),
            Activation::Nothing
        );
        assert_eq!(
            activation(&document, by_id(&document, "b"), &base).unwrap(),
            Activation::Nothing
        );
        assert_eq!(
            activation(&document, by_id(&document, "su"), &base).unwrap(),
            Activation::Disclose(by_id(&document, "d"))
        );
    }

    #[test]
    fn submit_buttons_find_their_form_and_disabled_ones_refuse() {
        let document = page(
            r#"<form id=f><button id=b>Go</button><button id=t type=button>No</button>
            <input id=i type=submit><fieldset disabled><button id=d>Off</button></fieldset></form>
            <button id=o form=f>Outside</button><button id=lone>Lone</button>
            <label id=l><input id=c type=checkbox> Agree</label>"#,
        );
        let base = url("https://a.test/");
        let form = by_id(&document, "f");
        for button in ["b", "i", "o"] {
            let submitter = by_id(&document, button);
            assert_eq!(
                activation(&document, submitter, &base).unwrap(),
                Activation::Submit { form, submitter },
                "{button}"
            );
        }
        assert_eq!(
            activation(&document, by_id(&document, "t"), &base).unwrap(),
            Activation::Nothing
        );
        assert_eq!(
            activation(&document, by_id(&document, "lone"), &base).unwrap(),
            Activation::Nothing
        );
        assert!(activation(&document, by_id(&document, "d"), &base)
            .unwrap_err()
            .0
            .contains("disabled"));
        assert_eq!(
            activation(&document, by_id(&document, "l"), &base).unwrap(),
            Activation::Toggle(by_id(&document, "c"))
        );
    }

    #[test]
    fn a_get_form_sends_its_entries_in_the_query() {
        let mut document = page(
            r#"<form id=f action="/search?old=1" method=get>
              <input name=q value="old"><input name=empty>
              <input type=checkbox name=c1 checked><input type=checkbox name=c2 value=v>
              <input type=radio name=r value=a checked><input id=rb type=radio name=r value=b>
              <select name=s><option>One</option><option value=2>Two</option></select>
              <select name=m multiple><option selected>A</option><option selected>B</option></select>
              <textarea name=t>line1
line2</textarea>
              <input name=d disabled value=x><input type=file name=f>
              <button id=go name=go value=1>Go</button><button name=other value=2>Other</button>
            </form>"#,
        );
        let form = by_id(&document, "f");
        let q = document
            .descendants(form)
            .find(|id| document.attribute(*id, "name") == Some("q"))
            .unwrap();
        assert_eq!(
            fill(&mut document, q, "rust & wasm").unwrap(),
            Filled::Text("rust & wasm".into())
        );
        assert_eq!(fill_id(&mut document, "rb", "true").unwrap(), Filled::Checked(true));
        let base = url("https://a.test/dir/");
        let navigation = submission(&document, form, Some(by_id(&document, "go")), &base, &base).unwrap();
        assert_eq!(navigation.method, "GET");
        assert_eq!(navigation.body, None);
        assert_eq!(
            navigation.url.as_str(),
            "https://a.test/search?q=rust+%26+wasm&empty=&c1=on&r=b&s=One&m=A&m=B&t=line1%0D%0Aline2&go=1"
        );
    }

    #[test]
    fn a_post_form_sends_a_body_and_the_submitter_can_override_the_form() {
        let document = page(
            r#"<form id=f action="/save" method=post><input name=a value="x y">
            <button id=b>Save</button>
            <button id=g formmethod=get formaction="/other">Elsewhere</button></form>
            <form id=mp method=post enctype=multipart/form-data><input name=n value=v></form>"#,
        );
        let base = url("https://a.test/");
        let form = by_id(&document, "f");
        let post = submission(&document, form, Some(by_id(&document, "b")), &base, &base).unwrap();
        assert_eq!(post.method, "POST");
        assert_eq!(post.url.as_str(), "https://a.test/save");
        assert_eq!(
            post.body,
            Some((String::from("application/x-www-form-urlencoded"), b"a=x+y".to_vec()))
        );
        let get = submission(&document, form, Some(by_id(&document, "g")), &base, &base).unwrap();
        assert_eq!(get.url.as_str(), "https://a.test/other?a=x+y");

        let page_url = url("https://a.test/form");
        let multipart = submission(&document, by_id(&document, "mp"), None, &base, &page_url).unwrap();
        assert_eq!(multipart.url, page_url);
        let (media_type, body) = multipart.body.unwrap();
        let boundary = media_type.strip_prefix("multipart/form-data; boundary=").unwrap();
        assert_eq!(
            String::from_utf8(body).unwrap(),
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"n\"\r\n\r\nv\r\n--{boundary}--\r\n")
        );
    }

    #[test]
    fn fill_types_chooses_and_ticks_and_refuses_what_it_cannot() {
        let mut document = page(
            r#"<input id=t><textarea id=ta>old</textarea>
            <select id=s><option value=us>United States</option><option value=pk>Pakistan</option>
            <option disabled>Gone</option></select>
            <input id=r1 type=radio name=g checked><input id=r2 type=radio name=g>
            <input id=ro readonly><input id=dis disabled><input id=sub type=submit><p id=p>text</p>"#,
        );
        assert_eq!(fill_id(&mut document, "t", "a\nb").unwrap(), Filled::Text("ab".into()));
        assert_eq!(document.attribute(by_id(&document, "t"), "value"), Some("ab"));
        fill_id(&mut document, "ta", "new\ntext").unwrap();
        assert_eq!(document.text_content(by_id(&document, "ta")), "new\ntext");
        assert_eq!(
            fill_id(&mut document, "s", "pakistan").unwrap(),
            Filled::Chosen("Pakistan".into())
        );
        assert_eq!(selected_values(&document, by_id(&document, "s")), ["pk"]);
        assert_eq!(
            fill_id(&mut document, "s", "us").unwrap(),
            Filled::Chosen("United States".into())
        );
        let missing = fill_id(&mut document, "s", "fr").unwrap_err().0;
        assert!(missing.contains("\"United States\", \"Pakistan\""), "{missing}");
        assert!(fill_id(&mut document, "s", "Gone").unwrap_err().0.contains("disabled"));
        fill_id(&mut document, "r2", "yes").unwrap();
        assert!(document.attribute(by_id(&document, "r1"), "checked").is_none());
        assert!(document.attribute(by_id(&document, "r2"), "checked").is_some());
        assert!(fill_id(&mut document, "r2", "maybe").is_err());
        assert!(fill_id(&mut document, "ro", "x").unwrap_err().0.contains("read-only"));
        assert!(fill_id(&mut document, "dis", "x").unwrap_err().0.contains("disabled"));
        assert!(fill_id(&mut document, "sub", "x").unwrap_err().0.contains("submit"));
        assert!(fill_id(&mut document, "p", "x")
            .unwrap_err()
            .0
            .contains("not a form field"));
    }

    #[test]
    fn toggling_a_radio_unchecks_its_group_only_within_its_form() {
        let mut document = page(
            r#"<form><input id=a type=radio name=g checked><input id=b type=radio name=g></form>
            <form><input id=c type=radio name=g checked></form>
            <input id=box type=checkbox>"#,
        );
        let b = by_id(&document, "b");
        let changed = toggle(&mut document, b);
        assert_eq!(changed, [by_id(&document, "a"), b]);
        assert!(document.attribute(by_id(&document, "c"), "checked").is_some());
        assert!(toggle(&mut document, b).is_empty(), "a checked radio stays checked");
        let checkbox = by_id(&document, "box");
        toggle(&mut document, checkbox);
        assert!(document.attribute(checkbox, "checked").is_some());
        toggle(&mut document, checkbox);
        assert!(document.attribute(checkbox, "checked").is_none());
    }
}
