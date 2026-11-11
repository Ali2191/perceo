//! `perceo find <url> <query>...`: load a page and print only what matches.

use perceo_snapshot::FindOptions;
use serde_json::{json, Value};

use crate::args::FindArgs;
use crate::load::{failure, with_page, Loaded, Outcome};

/// Runs the command to completion.
pub(crate) fn run(args: &FindArgs) -> Outcome {
    with_page(&args.load, args.json, |loaded| search(args, loaded))
}

fn search(args: &FindArgs, loaded: &Loaded) -> Outcome {
    let page = &loaded.page;
    let region = match loaded.region(args.region.as_deref()) {
        Ok(region) => region,
        Err(message) => return failure(args.json, loaded.report(&args.load), message),
    };
    let defaults = FindOptions::default();
    let options = FindOptions {
        budget: args.budget.unwrap_or(defaults.budget),
        region,
        ..defaults
    };
    let results: Vec<_> = args
        .queries
        .iter()
        .map(|query| perceo_snapshot::find(&page.document, &page.style, page.url.as_str(), query, &options))
        .collect();
    let stdout = if args.json {
        let finds: Vec<Value> = args
            .queries
            .iter()
            .zip(&results)
            .map(|(query, found)| {
                let hits: Vec<Value> = found
                    .hits
                    .iter()
                    .map(|hit| {
                        json!({
                            "ref": hit.reference,
                            "interactive": hit.interactive,
                            "score": (f64::from(hit.score) * 100.0).round() / 100.0,
                            "text": hit.text,
                        })
                    })
                    .collect();
                json!({
                    "query": query,
                    "text": found.text,
                    "hits": hits,
                    "matched": found.matched,
                    "estimated_tokens": found.estimated_tokens,
                })
            })
            .collect();
        let mut report = loaded.report(&args.load);
        report["finds"] = Value::Array(finds);
        format!("{report}\n")
    } else {
        // One block per query, a blank line between them.
        results
            .iter()
            .map(|found| found.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Outcome {
        stdout,
        stderr: loaded.status_warning(),
        success: true,
    }
}
