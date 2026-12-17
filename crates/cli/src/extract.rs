//! `perceo extract <url> --schema <json|@file>`: load a page and fill a schema from it.

use serde_json::{json, Value};

use crate::args::ExtractArgs;
use crate::load::{failure, with_page, Loaded, Outcome};

/// A schema file larger than this is refused rather than read.
const MAX_SCHEMA_BYTES: u64 = 1 << 20;

/// The schema as JSON: the argument itself, or the file `@path` names.
fn read_schema(given: &str) -> Result<Value, String> {
    let text = match given.strip_prefix('@') {
        None => given.to_owned(),
        Some(path) => {
            let size = std::fs::metadata(path)
                .map_err(|err| format!("cannot read the schema file {path:?}: {err}"))?
                .len();
            if size > MAX_SCHEMA_BYTES {
                return Err(format!("the schema file {path:?} is larger than 1 MiB"));
            }
            std::fs::read_to_string(path).map_err(|err| format!("cannot read the schema file {path:?}: {err}"))?
        }
    };
    serde_json::from_str(&text).map_err(|err| format!("the schema is not valid JSON: {err}"))
}

/// Runs the command to completion.
pub(crate) fn run(args: &ExtractArgs) -> Outcome {
    let schema = match read_schema(&args.schema) {
        Ok(schema) => schema,
        // Refused before anything is fetched.
        Err(message) => return failure(args.json, json!({ "requested_url": args.load.url }), message),
    };
    with_page(&args.load, args.json, async |loaded| fill(args, &schema, loaded))
}

fn fill(args: &ExtractArgs, schema: &Value, loaded: &Loaded) -> Outcome {
    let page = &loaded.page;
    let extraction = match perceo_snapshot::extract(&page.document, &page.style, page.url.as_str(), schema) {
        Ok(extraction) => extraction,
        Err(err) => return failure(args.json, loaded.report(&args.load), err.to_string()),
    };
    let result = json!({
        "data": extraction.data,
        "sources": extraction.sources,
        "missing": extraction.missing,
    });
    let stdout = if args.json {
        let mut report = loaded.report(&args.load);
        report["extraction"] = result;
        format!("{report}\n")
    } else {
        format!("{result}\n")
    };
    Outcome {
        stdout,
        stderr: loaded.status_warning(),
        success: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_is_json_inline_or_in_a_file() {
        assert_eq!(read_schema(r#"{"type":"object"}"#).unwrap()["type"], "object");
        assert!(read_schema("{").unwrap_err().contains("not valid JSON"));
        assert!(read_schema("@/nonexistent/schema.json")
            .unwrap_err()
            .contains("cannot read the schema file"));
        let path = std::env::temp_dir().join(format!("perceo-schema-test-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"properties":{"a":{}}}"#).unwrap();
        let read = read_schema(&format!("@{}", path.display()));
        std::fs::remove_file(&path).unwrap();
        assert!(read.unwrap()["properties"]["a"].is_object());
    }
}
