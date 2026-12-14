//! `console`: what scripts log is kept, not printed.

use crate::bindings::prelude::*;
use crate::realm::ConsoleMessage;

/// The page's log holds at most this many messages; later ones are dropped.
const MAX_MESSAGES: usize = 1000;
/// One message is cut at this many bytes.
const MAX_MESSAGE_BYTES: usize = 4096;

fn record<'s>(cx: &mut Cx<'_, 's, '_>, level: &'static str, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    if cx.realm.console.borrow().len() >= MAX_MESSAGES {
        return Ok(());
    }
    let mut text = String::new();
    for value in data {
        if !text.is_empty() {
            text.push(' ');
        }
        // `to_detail_string` never runs page code, so logging cannot re-enter the page.
        match value.to_detail_string(cx.scope) {
            Some(part) => text.push_str(&part.to_rust_string_lossy(cx.scope)),
            None => text.push_str("[unprintable]"),
        }
        if text.len() > MAX_MESSAGE_BYTES {
            let mut cut = MAX_MESSAGE_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push('\u{2026}');
            break;
        }
    }
    cx.realm.console.borrow_mut().push(ConsoleMessage { level, text });
    Ok(())
}

pub(crate) fn log<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "log", data)
}

pub(crate) fn info<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "info", data)
}

pub(crate) fn warn<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "warn", data)
}

pub(crate) fn error<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "error", data)
}

pub(crate) fn debug<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "debug", data)
}

pub(crate) fn trace<'s>(cx: &mut Cx<'_, 's, '_>, data: Vec<v8::Local<'s, v8::Value>>) -> Result<(), Throw> {
    record(cx, "trace", data)
}
