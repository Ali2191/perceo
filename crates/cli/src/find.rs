//! `perceo find <url> <query>...`: load a page and print only what matches.
//!
//! The page is read statically. When a query matches nothing, the page is read
//! again with its scripts, as `perceo mcp` does, and that reading answers the
//! query if the fallback rule accepts it (see [`perceo_mcp::fallback`]).

use perceo_mcp::fallback::{judge, reading_text};
use perceo_runtime::Page;
use perceo_snapshot::{FindOptions, Found};
use serde_json::{json, Value};

use crate::args::FindArgs;
use crate::load::{failure, region_of, with_page, Loaded, Outcome};

/// Runs the command to completion.
pub(crate) fn run(args: &FindArgs) -> Outcome {
    with_page(&args.load, args.json, async |loaded| search(args, loaded).await)
}

/// What one query got, and from which reading of the page.
struct Answer {
    found: Found,
    with_scripts: bool,
}

async fn search(args: &FindArgs, loaded: &Loaded) -> Outcome {
    let mut answers = match search_page(args, &loaded.page) {
        Ok(results) => results
            .into_iter()
            .map(|found| Answer {
                found,
                with_scripts: args.load.javascript,
            })
            .collect::<Vec<_>>(),
        Err(message) => return failure(args.json, loaded.report(&args.load), message),
    };
    let unanswered = answers.iter().any(|answer| answer.found.matched == 0);
    let reading = if unanswered && !args.static_only && may_try_scripts(args, &loaded.page) {
        Some(answer_with_scripts(args, loaded, &mut answers).await)
    } else {
        None
    };
    let stdout = if args.json {
        let mut report = loaded.report(&args.load);
        report["finds"] = args
            .queries
            .iter()
            .zip(&answers)
            .map(|(query, answer)| answer_report(query, answer))
            .collect();
        if let Some(reading) = &reading {
            report["read_again"] = json!(reading);
        }
        format!("{report}\n")
    } else {
        // One block per query, a blank line between them.
        answers
            .iter()
            .map(|answer| answer.found.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Outcome {
        stdout,
        stderr: loaded.status_warning(),
        success: true,
    }
}

fn may_try_scripts(args: &FindArgs, page: &Page) -> bool {
    !args.load.javascript && perceo_runtime::has_scripts(&page.document)
}

/// Every query's result on one reading of the page, in order.
fn search_page(args: &FindArgs, page: &Page) -> Result<Vec<Found>, String> {
    let defaults = FindOptions::default();
    let options = FindOptions {
        budget: args.budget.unwrap_or(defaults.budget),
        region: region_of(page, args.region.as_deref())?,
        ..defaults
    };
    Ok(args
        .queries
        .iter()
        .map(|query| perceo_snapshot::find(&page.document, &page.style, page.url.as_str(), query, &options))
        .collect())
}

/// Reads the page again with its scripts and lets that reading answer the
/// queries that matched nothing, if the fallback rule accepts it. Returns what
/// was decided, in words.
async fn answer_with_scripts(args: &FindArgs, loaded: &Loaded, answers: &mut [Answer]) -> String {
    let page = match loaded.read_with_scripts(&args.load).await {
        Ok(page) => page,
        Err(message) => return format!("read statically: loading it with scripts failed ({message})"),
    };
    let static_text = reading_text(&loaded.page.document, &loaded.page.style, &loaded.page.url);
    let script_text = reading_text(&page.document, &page.style, &page.url);
    let errors = page.scripts.as_ref().map_or(0, |scripts| scripts.errors.len());
    let verdict = judge(&static_text, &script_text, errors);
    if verdict.use_scripts {
        match search_page(args, &page) {
            Ok(results) => {
                for (answer, found) in answers.iter_mut().zip(results) {
                    if answer.found.matched == 0 {
                        *answer = Answer {
                            found,
                            with_scripts: true,
                        };
                    }
                }
            }
            Err(message) => return format!("read statically: with scripts, {message}"),
        }
    }
    verdict.describe()
}

fn answer_report(query: &str, answer: &Answer) -> Value {
    let hits: Vec<Value> = answer
        .found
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
        "text": answer.found.text,
        "hits": hits,
        "matched": answer.found.matched,
        "estimated_tokens": answer.found.estimated_tokens,
        "with_scripts": answer.with_scripts,
    })
}
