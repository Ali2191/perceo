//! The keys an agent may press, by name, and what pressing one does to a
//! page by itself (Enter sends a form, Space ticks a box).

use perceo_dom::{Document, NodeId};
use perceo_js::Key;
use perceo_net::Url;

use crate::actions::{self, ActionError, Activation};

/// The keys with a name: the names accepted, `key`, `code`, `keyCode`.
const NAMED: [(&[&str], &str, &str, u32); 14] = [
    (&["enter", "return"], "Enter", "Enter", 13),
    (&["escape", "esc"], "Escape", "Escape", 27),
    (&["tab"], "Tab", "Tab", 9),
    (&["space", "spacebar"], " ", "Space", 32),
    (&["backspace"], "Backspace", "Backspace", 8),
    (&["delete", "del"], "Delete", "Delete", 46),
    (&["arrowup", "up"], "ArrowUp", "ArrowUp", 38),
    (&["arrowdown", "down"], "ArrowDown", "ArrowDown", 40),
    (&["arrowleft", "left"], "ArrowLeft", "ArrowLeft", 37),
    (&["arrowright", "right"], "ArrowRight", "ArrowRight", 39),
    (&["home"], "Home", "Home", 36),
    (&["end"], "End", "End", 35),
    (&["pageup"], "PageUp", "PageUp", 33),
    (&["pagedown"], "PageDown", "PageDown", 34),
];

/// The key `name` names: one of the names above in any case, or one character.
///
/// # Errors
///
/// Fails for anything else, key combinations included, with what is accepted.
pub fn parse(name: &str) -> Result<Key, ActionError> {
    // A single space is the space bar, so it is looked at before trimming.
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        if character == ' ' {
            return parse("space");
        }
        if !character.is_control() && !character.is_whitespace() {
            return Ok(character_key(character));
        }
    }
    let wanted = name.trim().to_ascii_lowercase();
    NAMED
        .iter()
        .find(|(names, ..)| names.contains(&wanted.as_str()))
        .map(|(_, key, code, key_code)| Key {
            key: (*key).to_owned(),
            code: (*code).to_owned(),
            key_code: *key_code,
        })
        .ok_or_else(|| {
            ActionError(format!(
                "there is no key {name:?}: use Enter, Escape, Tab, Space, Backspace, Delete, ArrowUp, ArrowDown, \
                 ArrowLeft, ArrowRight, Home, End, PageUp, PageDown or one character; combinations such as Control+K \
                 are not supported"
            ))
        })
}

fn character_key(character: char) -> Key {
    let upper = character.to_ascii_uppercase();
    let (code, key_code) = match upper {
        'A'..='Z' => (format!("Key{upper}"), u32::from(upper)),
        '0'..='9' => (format!("Digit{upper}"), u32::from(upper)),
        '/' => (String::from("Slash"), 191),
        _ => (String::new(), 0),
    };
    Key {
        key: character.to_string(),
        code,
        key_code,
    }
}

/// True for the keys that put a character in a field: those that also fire
/// `keypress`, with Enter.
pub fn is_character(key: &Key) -> bool {
    key.key.chars().count() == 1
}

/// What a key does by itself, when no script stops it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// The same as a click on this element.
    Click(NodeId),
    /// Sends this form, which has no submit button.
    Submit(NodeId),
    /// Nothing unless a script listens.
    Nothing,
}

/// What pressing `key` on `element` does: Enter follows a link, presses a
/// button or sends the form a field is in (the HTML Standard's implicit
/// submission), and Space presses a button or ticks a box.
///
/// # Errors
///
/// Fails for a key that would edit the text of a field: `fill` does that.
pub fn action(document: &Document, element: NodeId, key: &Key, base: &Url) -> Result<KeyAction, ActionError> {
    let edits = is_character(key) || matches!(key.key.as_str(), "Backspace" | "Delete");
    if edits && actions::is_text_field(document, element) {
        return Err(ActionError(String::from(
            "press_key does not type into a field: use fill, which sets the field's whole text",
        )));
    }
    let presses = actions::is_button(document, element);
    match key.key.as_str() {
        "Enter" if presses => Ok(KeyAction::Click(element)),
        "Enter" if actions::is_field(document, element) => Ok(actions::implicit_submission(document, element)),
        "Enter" => Ok(match actions::activation(document, element, base)? {
            Activation::Nothing | Activation::Toggle(_) => KeyAction::Nothing,
            _ => KeyAction::Click(element),
        }),
        " " if presses => Ok(KeyAction::Click(element)),
        " " => Ok(match actions::activation(document, element, base) {
            Ok(Activation::Toggle(_) | Activation::Disclose(_)) => KeyAction::Click(element),
            _ => KeyAction::Nothing,
        }),
        _ => Ok(KeyAction::Nothing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(html: &str, key: &str) -> Result<KeyAction, ActionError> {
        let document = perceo_html::parse_str(html).unwrap().document;
        let target = by_id(&document, "x");
        action(
            &document,
            target,
            &parse(key).unwrap(),
            &Url::parse("https://a.test/").unwrap(),
        )
    }

    fn by_id(document: &Document, id: &str) -> NodeId {
        document
            .descendants(document.root())
            .find(|node| document.attribute(*node, "id") == Some(id))
            .unwrap()
    }

    /// The id attribute of what the key acts on, with the kind of action.
    fn outcome(html: &str, key: &str) -> String {
        let document = perceo_html::parse_str(html).unwrap().document;
        let id = |node| document.attribute(node, "id").unwrap_or("?").to_owned();
        match act(html, key).unwrap() {
            KeyAction::Click(node) => format!("click {}", id(node)),
            KeyAction::Submit(node) => format!("submit {}", id(node)),
            KeyAction::Nothing => String::from("nothing"),
        }
    }

    #[test]
    fn keys_are_named_in_any_case_and_characters_stand_for_themselves() {
        let enter = parse("Enter").unwrap();
        assert_eq!(
            (enter.key.as_str(), enter.code.as_str(), enter.key_code),
            ("Enter", "Enter", 13)
        );
        assert_eq!(parse(" return ").unwrap(), enter);
        assert_eq!(parse("esc").unwrap().key, "Escape");
        assert_eq!(parse("Down").unwrap().key, "ArrowDown");
        assert_eq!(parse(" ").unwrap(), parse("Space").unwrap());
        let letter = parse("k").unwrap();
        assert_eq!(
            (letter.key.as_str(), letter.code.as_str(), letter.key_code),
            ("k", "KeyK", 75)
        );
        assert_eq!(parse("/").unwrap().key_code, 191);
        assert_eq!(parse("é").unwrap().key, "é");
        for refused in ["", "Control+K", "F13", "\n"] {
            let message = parse(refused).unwrap_err().0;
            assert!(message.contains("use Enter, Escape"), "{refused:?}: {message}");
        }
    }

    #[test]
    fn enter_sends_the_form_as_a_browser_does() {
        // Through the first submit button, wherever the field is.
        assert_eq!(
            outcome(
                "<form id=f><input id=x><button type=button id=no>A</button><button id=b>Go</button><button id=c>Other</button></form>",
                "Enter"
            ),
            "click b"
        );
        // A disabled submit button stops it.
        assert_eq!(
            outcome("<form><input id=x><button disabled>Go</button></form>", "Enter"),
            "nothing"
        );
        // Without a button, a form with one text field is sent, one with two is not.
        assert_eq!(
            outcome(
                "<form id=f><input id=x><input type=hidden><input type=checkbox></form>",
                "Enter"
            ),
            "submit f"
        );
        assert_eq!(
            outcome("<form><input id=x><input type=email></form>", "Enter"),
            "nothing"
        );
        assert_eq!(outcome("<input id=x>", "Enter"), "nothing");
        // In a text area Enter is a new line, and in a select it chooses.
        assert_eq!(
            outcome("<form><textarea id=x></textarea><button>Go</button></form>", "Enter"),
            "nothing"
        );
        assert_eq!(
            outcome("<form><select id=x></select><button>Go</button></form>", "Enter"),
            "nothing"
        );
    }

    #[test]
    fn enter_and_space_press_what_they_are_on() {
        assert_eq!(outcome("<a id=x href=/y>Y</a>", "Enter"), "click x");
        assert_eq!(outcome("<a id=x href=/y>Y</a>", "Space"), "nothing");
        for key in ["Enter", "Space"] {
            assert_eq!(outcome("<button id=x type=button>B</button>", key), "click x");
            assert_eq!(outcome("<details><summary id=x>S</summary></details>", key), "click x");
            assert_eq!(outcome("<div id=x>D</div>", key), "nothing");
        }
        assert_eq!(outcome("<input id=x type=checkbox>", "Space"), "click x");
        assert_eq!(outcome("<input id=x type=checkbox>", "Enter"), "nothing");
        assert_eq!(outcome("<button id=x>B</button>", "ArrowDown"), "nothing");
    }

    #[test]
    fn keys_that_would_type_are_refused_in_a_field() {
        for key in ["a", "Space", "Backspace", "Delete"] {
            for field in [
                "<input id=x>",
                "<textarea id=x></textarea>",
                "<input id=x type=password>",
            ] {
                assert!(act(field, key).unwrap_err().0.contains("use fill"), "{key} in {field}");
            }
        }
        assert_eq!(outcome("<input id=x>", "ArrowDown"), "nothing");
        assert_eq!(outcome("<div id=x contenteditable>D</div>", "a"), "nothing");
    }
}
