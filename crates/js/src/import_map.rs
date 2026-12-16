//! Import maps: the table a page declares (`<script type="importmap">`) for
//! what its modules call the files they import, and the resolution of an
//! import specifier against it (HTML, "resolve a module specifier").

use std::collections::BTreeMap;

use serde_json::Value;
use url::Url;

/// What a page's import maps say, merged.
#[derive(Debug, Default)]
pub(crate) struct ImportMap {
    imports: Entries,
    /// Entries that only hold for importing scripts under an address.
    scopes: BTreeMap<String, Entries>,
}

/// Specifier to address. `None` blocks the specifier: the map gives it
/// `null`, or an address that is not one.
type Entries = BTreeMap<String, Option<Url>>;

impl ImportMap {
    /// Adds the map in `json`, whose relative addresses are relative to
    /// `base`. What an earlier map of the page said stays.
    pub(crate) fn add(&mut self, json: &str, base: &Url) -> Result<(), String> {
        let parsed: Value =
            serde_json::from_str(json).map_err(|err| format!("the import map is not valid JSON: {err}"))?;
        let Value::Object(map) = parsed else {
            return Err(String::from("the import map is not a JSON object"));
        };
        // Read all of it before keeping any: a malformed map adds nothing.
        let imports = map.get("imports").map(|given| entries(given, base)).transpose()?;
        let mut scopes = Vec::new();
        match map.get("scopes") {
            None => {}
            Some(Value::Object(given)) => {
                for (prefix, inner) in given {
                    let inner = entries(inner, base)?;
                    if let Ok(prefix) = base.join(prefix) {
                        scopes.push((prefix.to_string(), inner));
                    }
                }
            }
            Some(_) => return Err(String::from("the import map's \"scopes\" is not an object")),
        }
        merge(&mut self.imports, imports.unwrap_or_default());
        for (prefix, inner) in scopes {
            merge(self.scopes.entry(prefix).or_default(), inner);
        }
        Ok(())
    }

    /// The URL `specifier` names, imported from a script at `referrer`.
    pub(crate) fn resolve(&self, specifier: &str, referrer: &Url) -> Result<Url, String> {
        let address = url_like(specifier, referrer);
        let name = address.as_ref().map_or(specifier, Url::as_str);
        // The most specific scope wins: the longest prefix sorts last among
        // the prefixes of one address.
        for (prefix, entries) in self.scopes.iter().rev() {
            let applies =
                prefix == referrer.as_str() || (prefix.ends_with('/') && referrer.as_str().starts_with(prefix));
            if applies {
                if let Some(found) = lookup(entries, name, address.as_ref()) {
                    return found;
                }
            }
        }
        if let Some(found) = lookup(&self.imports, name, address.as_ref()) {
            return found;
        }
        address.ok_or_else(|| {
            format!("cannot resolve the bare specifier '{specifier}' from {referrer}: the page's import maps do not name it")
        })
    }
}

/// `specifier` as an address, if it is written as one: a URL, or a path
/// starting with `/`, `./` or `../`.
fn url_like(specifier: &str, base: &Url) -> Option<Url> {
    if specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../") {
        base.join(specifier).ok()
    } else {
        Url::parse(specifier).ok()
    }
}

fn entries(given: &Value, base: &Url) -> Result<Entries, String> {
    let Value::Object(given) = given else {
        return Err(String::from("the import map's entries are not an object"));
    };
    let mut entries = Entries::new();
    for (specifier, address) in given {
        if specifier.is_empty() {
            continue;
        }
        let name = url_like(specifier, base).map_or_else(|| specifier.clone(), String::from);
        let address = address
            .as_str()
            .and_then(|address| url_like(address, base))
            // A name for a folder needs the address of a folder.
            .filter(|address| !specifier.ends_with('/') || address.as_str().ends_with('/'));
        entries.insert(name, address);
    }
    Ok(entries)
}

fn merge(into: &mut Entries, from: Entries) {
    for (specifier, address) in from {
        into.entry(specifier).or_insert(address);
    }
}

/// What `entries` say about `name`, whose address is `address` if it is
/// written as one; `None` if they say nothing.
fn lookup(entries: &Entries, name: &str, address: Option<&Url>) -> Option<Result<Url, String>> {
    let blocked = || format!("the page's import map blocks '{name}'");
    if let Some(found) = entries.get(name) {
        return Some(found.clone().ok_or_else(blocked));
    }
    // A prefix of an address applies only to the schemes that have paths.
    if address.is_some_and(Url::cannot_be_a_base) {
        return None;
    }
    let (prefix, folder) = entries
        .iter()
        .rev()
        .find(|(prefix, _)| prefix.ends_with('/') && name.starts_with(prefix.as_str()))?;
    let Some(folder) = folder else {
        return Some(Err(blocked()));
    };
    let found = folder
        .join(&name[prefix.len()..])
        .ok()
        // `../` may not climb out of the folder the map names.
        .filter(|found| found.as_str().starts_with(folder.as_str()));
    Some(found.ok_or_else(blocked))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a valid URL")
    }

    fn map(json: &str) -> ImportMap {
        let mut map = ImportMap::default();
        map.add(json, &url("https://a.test/app/page.html"))
            .expect("a valid map");
        map
    }

    fn resolve(map: &ImportMap, specifier: &str) -> Result<String, String> {
        map.resolve(specifier, &url("https://a.test/app/main.js"))
            .map(String::from)
    }

    #[test]
    fn without_a_map_specifiers_are_addresses() {
        let none = ImportMap::default();
        assert_eq!(resolve(&none, "./x.js").unwrap(), "https://a.test/app/x.js");
        assert_eq!(resolve(&none, "../y.js").unwrap(), "https://a.test/y.js");
        assert_eq!(resolve(&none, "/z.js?v=1").unwrap(), "https://a.test/z.js?v=1");
        assert_eq!(
            resolve(&none, "https://cdn.test/m.js").unwrap(),
            "https://cdn.test/m.js"
        );
        assert!(resolve(&none, "react").unwrap_err().contains("import maps"));
        assert!(
            resolve(&none, "x.js").is_err(),
            "a bare file name is a bare specifier too"
        );
    }

    #[test]
    fn names_folders_and_addresses_are_mapped() {
        let map = map(
            r##"{"imports": {"#entry": "/_nuxt/entry.js", "lib/": "./lib/", "lib/special/": "https://cdn.test/s/",
                "https://a.test/app/old.js": "./new.js", "off": null, "bad": "bare", "dir/": "/file.js"}}"##,
        );
        assert_eq!(resolve(&map, "#entry").unwrap(), "https://a.test/_nuxt/entry.js");
        assert_eq!(resolve(&map, "lib/a/b.js").unwrap(), "https://a.test/app/lib/a/b.js");
        assert_eq!(resolve(&map, "lib/special/c.js").unwrap(), "https://cdn.test/s/c.js");
        assert_eq!(resolve(&map, "./old.js").unwrap(), "https://a.test/app/new.js");
        assert_eq!(resolve(&map, "./other.js").unwrap(), "https://a.test/app/other.js");
        for blocked in ["off", "bad", "dir/x.js", "lib/../../secret.js"] {
            assert!(resolve(&map, blocked).unwrap_err().contains("blocks"), "{blocked}");
        }
        assert!(resolve(&map, "lib").is_err());
    }

    #[test]
    fn the_narrowest_scope_wins_and_then_the_top_level() {
        let map = map(r#"{"imports": {"a": "/a1.js", "b": "/b1.js"},
                "scopes": {"/app/": {"a": "/a2.js"}, "/app/deep/": {"a": "/a3.js"}, "/app/one.js": {"b": "/b2.js"}}}"#);
        let from = |referrer: &str, name: &str| map.resolve(name, &url(referrer)).map(String::from).unwrap();
        assert_eq!(from("https://a.test/x.js", "a"), "https://a.test/a1.js");
        assert_eq!(from("https://a.test/app/x.js", "a"), "https://a.test/a2.js");
        assert_eq!(from("https://a.test/app/deep/x.js", "a"), "https://a.test/a3.js");
        assert_eq!(from("https://a.test/app/deep/x.js", "b"), "https://a.test/b1.js");
        assert_eq!(from("https://a.test/app/one.js", "b"), "https://a.test/b2.js");
    }

    #[test]
    fn a_later_map_adds_and_a_broken_one_changes_nothing() {
        let mut map = map(r#"{"imports": {"a": "/a1.js"}}"#);
        let base = url("https://a.test/");
        map.add(r#"{"imports": {"a": "/a2.js", "b": "/b.js"}, "integrity": {}}"#, &base)
            .unwrap();
        assert_eq!(resolve(&map, "a").unwrap(), "https://a.test/a1.js");
        assert_eq!(resolve(&map, "b").unwrap(), "https://a.test/b.js");
        for broken in [
            "",
            "[]",
            r#"{"imports": []}"#,
            r#"{"imports": {"c": "/c.js"}, "scopes": 1}"#,
        ] {
            assert!(map.add(broken, &base).is_err(), "{broken}");
        }
        assert!(resolve(&map, "c").is_err());
    }
}
