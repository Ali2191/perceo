//! `perceo snapshot <url>`: load a page statically and print its Action Map.

use std::time::Instant;

use perceo_runtime::Page;
use perceo_snapshot::{Level, Options, Snapshot};
use serde_json::{json, Value};

use crate::args::SnapshotArgs;
use crate::load::{failure, round, with_page, Loaded, Outcome};

/// Runs the command to completion.
pub(crate) fn run(args: &SnapshotArgs) -> Outcome {
    with_page(&args.load, args.json, async |loaded| render(args, loaded))
}

fn render(args: &SnapshotArgs, loaded: &Loaded) -> Outcome {
    let page = &loaded.page;
    let region = match loaded.region(args.region.as_deref()) {
        Ok(region) => region,
        Err(message) => return failure(args.json, loaded.report(&args.load), message),
    };
    let defaults = Options::default();
    let take_with = |level: Level, expand_navigation: bool| {
        perceo_snapshot::snapshot(
            &page.document,
            &page.style,
            page.url.as_str(),
            &Options {
                level,
                budget: args.budget,
                show_hidden: args.hidden,
                region,
                max_links: args.links.unwrap_or(defaults.max_links),
                expand_navigation,
            },
        )
    };
    let take = |level: Level| take_with(level, args.expand_navigation);
    let snapshot_started = Instant::now();
    let snapshot = take(args.level);
    let snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.0;

    let stdout = if args.json {
        let mut report = loaded.report(&args.load);
        let object = report.as_object_mut().expect("the load report is an object");
        object.extend(
            page_report(page, &snapshot, args.level, snapshot_ms)
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        if args.all_levels {
            let texts = [Level::Landmarks, Level::Interactive, Level::Text].map(|level| take(level).text);
            // Level 2 with navigation printed, so a harness can see what collapsing it costs.
            let expanded = take_with(Level::Text, true).text;
            object.insert(
                String::from("levels"),
                json!({ "0": texts[0], "1": texts[1], "2": texts[2], "2_expanded": expanded }),
            );
        }
        format!("{report}\n")
    } else {
        snapshot.text
    };
    Outcome {
        stdout,
        stderr: loaded.status_warning(),
        success: true,
    }
}

fn page_report(page: &Page, snapshot: &Snapshot, level: Level, snapshot_ms: f64) -> Value {
    let hidden: Vec<Value> = snapshot
        .hidden
        .iter()
        .map(|run| json!({ "ref": run.reference, "reason": run.reason, "text": run.text }))
        .collect();
    let stats = snapshot.stats;
    json!({
        "title": snapshot.title,
        "level": match level { Level::Landmarks => 0, Level::Interactive => 1, Level::Text => 2 },
        "text": snapshot.text,
        "hidden": hidden,
        "stats": {
            "landmarks": stats.landmarks,
            "links": stats.links,
            "fields": stats.fields,
            "buttons": stats.buttons,
            "words": stats.words,
            "hidden_runs": stats.hidden_runs,
            "estimated_tokens": stats.estimated_tokens,
            "cut": stats.cut,
        },
        "page": {
            "encoding": page.encoding,
            "truncated": page.truncated,
            "document_bytes": page.document_bytes,
            "nodes": page.document.node_count(),
            "dom_bytes": page.document.memory_bytes(),
            "stylesheets_wanted": page.stylesheets_wanted,
            "stylesheets_loaded": page.stylesheets_loaded,
        },
        "timing_ms": {
            "document": round(page.timing.document_ms),
            "parse": round(page.timing.parse_ms),
            "scripts": round(page.timing.scripts_ms),
            "stylesheets": round(page.timing.stylesheets_ms),
            "style": round(page.timing.style_ms),
            "snapshot": round(snapshot_ms),
        },
    })
}
