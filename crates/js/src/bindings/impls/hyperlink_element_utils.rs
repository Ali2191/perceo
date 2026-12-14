//! The parts of a link's URL (`origin`, `host`, `pathname`, ...), read from
//! and written back to its resolved `href`, with the URL Standard's rules
//! (the `url` crate's `quirks` module implements exactly those setters).

use url::{quirks, Url};

use super::html_hyperlink_element_utils::url_of;
use crate::bindings::prelude::*;

fn part(cx: &Cx<'_, '_, '_>, this: NodeId, read: impl FnOnce(&Url) -> String) -> Result<String, Throw> {
    Ok(url_of(cx, this).map(|url| read(&url)).unwrap_or_default())
}

/// Changes the URL with `write` and stores it as the new `href`; a link
/// without a parsable `href` is left alone, as the URL Standard says.
fn update(cx: &mut Cx<'_, '_, '_>, this: NodeId, write: impl FnOnce(&mut Url)) -> Result<(), Throw> {
    let Some(mut url) = url_of(cx, this) else { return Ok(()) };
    write(&mut url);
    cx.realm.set_attribute(this, "href", url.as_str())
}

pub(crate) fn origin(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
    part(cx, this, quirks::origin)
}

macro_rules! component {
    ($get:ident, $set:ident, $quirks_get:path, $quirks_set:expr) => {
        pub(crate) fn $get(cx: &mut Cx<'_, '_, '_>, this: NodeId) -> Result<String, Throw> {
            part(cx, this, |url| $quirks_get(url).to_owned())
        }

        pub(crate) fn $set(cx: &mut Cx<'_, '_, '_>, this: NodeId, value: String) -> Result<(), Throw> {
            update(cx, this, |url| {
                // A value the URL Standard rejects leaves the URL unchanged.
                let _ = $quirks_set(url, &value);
            })
        }
    };
}

component!(protocol, set_protocol, quirks::protocol, quirks::set_protocol);
component!(username, set_username, quirks::username, quirks::set_username);
component!(password, set_password, quirks::password, quirks::set_password);
component!(host, set_host, quirks::host, quirks::set_host);
component!(hostname, set_hostname, quirks::hostname, quirks::set_hostname);
component!(port, set_port, quirks::port, quirks::set_port);
component!(
    pathname,
    set_pathname,
    quirks::pathname,
    |url: &mut Url, value: &str| {
        quirks::set_pathname(url, value);
        Ok::<(), ()>(())
    }
);
component!(search, set_search, quirks::search, |url: &mut Url, value: &str| {
    quirks::set_search(url, value);
    Ok::<(), ()>(())
});
component!(hash, set_hash, quirks::hash, |url: &mut Url, value: &str| {
    quirks::set_hash(url, value);
    Ok::<(), ()>(())
});
