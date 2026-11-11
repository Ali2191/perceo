//! `perceo snapshot <url>`: load a page statically and print its Action Map.

use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_net::{Client, ClientConfig, Proxy, RequestOutcome, RequestRecord, Url, UserAgent};
use perceo_runtime::{LoadOptions, Page};
use perceo_snapshot::{resolve_reference, Level, Options, Snapshot};
use serde_json::{json, Value};

use crate::args::SnapshotArgs;

/// The environment variable that supplies the proxy when `--proxy` is not given.
const PROXY_VARIABLE: &str = "PERCEO_PROXY";

/// What a run produced: text for stdout, and whether it succeeded.
pub(crate) struct Outcome {
    pub(crate) stdout: String,
    /// A message for stderr; set on failure, and on success for a warning.
    pub(crate) stderr: Option<String>,
    pub(crate) success: bool,
}

/// Accepts `example.com/path` for `https://example.com/path`.
fn parse_url(given: &str) -> Result<Url, String> {
    let url = match Url::parse(given) {
        Ok(url) => url,
        Err(_) if !given.contains("://") => {
            Url::parse(&format!("https://{given}")).map_err(|err| format!("{given:?} is not a URL: {err}"))?
        }
        Err(err) => return Err(format!("{given:?} is not a URL: {err}")),
    };
    match url.scheme() {
        "http" | "https" => Ok(url),
        other => Err(format!("only http and https pages can be loaded, not {other}:")),
    }
}

fn client_config(args: &SnapshotArgs) -> Result<ClientConfig, String> {
    let mut config = ClientConfig {
        allow_private_network: args.allow_private_network,
        ..ClientConfig::default()
    };
    if let Some(user_agent) = &args.user_agent {
        if user_agent.trim().is_empty() {
            return Err(String::from("--user-agent must not be empty"));
        }
        config.user_agent = UserAgent::parse(user_agent);
    }
    let from_environment = std::env::var(PROXY_VARIABLE).ok().filter(|value| !value.is_empty());
    if let Some(proxy) = args.proxy.clone().or(from_environment) {
        config.proxy = Some(Proxy::parse(&proxy).map_err(|err| err.to_string())?);
    }
    Ok(config)
}

/// Runs the command to completion.
pub(crate) fn run(args: &SnapshotArgs) -> Outcome {
    let failure = |message: String| Outcome {
        stdout: if args.json {
            format!("{}\n", json!({ "error": message, "requested_url": args.url }))
        } else {
            String::new()
        },
        stderr: Some(message),
        success: false,
    };
    let url = match parse_url(&args.url) {
        Ok(url) => url,
        Err(message) => return failure(message),
    };
    let config = match client_config(args) {
        Ok(config) => config,
        Err(message) => return failure(message),
    };
    match perceo_runtime::block_on(load_and_render(args, url, config)) {
        Ok(outcome) => outcome,
        Err(err) => failure(format!("cannot start the I/O runtime: {err}")),
    }
}

async fn load_and_render(args: &SnapshotArgs, url: Url, config: ClientConfig) -> Outcome {
    let started = Instant::now();
    let client = match Client::new(config) {
        Ok(client) => Arc::new(client),
        Err(err) => return failed(args, &url, None, err.to_string(), started),
    };
    let options = LoadOptions {
        stylesheets: args.stylesheets,
        ..LoadOptions::default()
    };
    let limit = Duration::from_secs(args.timeout_seconds);
    let page = match tokio::time::timeout(limit, perceo_runtime::load(&client, &url, &options)).await {
        Ok(Ok(page)) => page,
        Ok(Err(err)) => return failed(args, &url, Some(&client), err.to_string(), started),
        Err(_) => {
            let message = format!("the page did not load within {} s", args.timeout_seconds);
            return failed(args, &url, Some(&client), message, started);
        }
    };

    let region = match &args.region {
        None => None,
        Some(reference) => {
            match resolve_reference(&page.document, reference).filter(|id| page.document.is_element(*id)) {
                Some(id) => Some(id),
                None => {
                    let message = format!("no element has the reference {reference:?} on this page");
                    return failed(args, &url, Some(&client), message, started);
                }
            }
        }
    };
    let take = |level: Level| {
        perceo_snapshot::snapshot(
            &page.document,
            &page.style,
            page.url.as_str(),
            &Options {
                level,
                budget: args.budget,
                show_hidden: args.hidden,
                region,
            },
        )
    };
    let snapshot_started = Instant::now();
    let snapshot = take(args.level);
    let snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.0;

    let warning =
        (!(200..300).contains(&page.status)).then(|| format!("warning: the server answered HTTP {}", page.status));
    let stdout = if args.json {
        let mut report = report(args, &url, &client, started);
        let object = report.as_object_mut().expect("report() builds an object");
        object.extend(
            page_report(&page, &snapshot, args.level, snapshot_ms)
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        if args.all_levels {
            let texts = [Level::Landmarks, Level::Interactive, Level::Text].map(|level| take(level).text);
            object.insert(
                String::from("levels"),
                json!({ "0": texts[0], "1": texts[1], "2": texts[2] }),
            );
        }
        format!("{report}\n")
    } else {
        snapshot.text
    };
    Outcome {
        stdout,
        stderr: warning,
        success: true,
    }
}

fn failed(args: &SnapshotArgs, url: &Url, client: Option<&Arc<Client>>, message: String, started: Instant) -> Outcome {
    let stdout = if args.json {
        let mut report = match client {
            Some(client) => report(args, url, client, started),
            None => json!({ "requested_url": url.as_str() }),
        };
        report["error"] = Value::String(message.clone());
        format!("{report}\n")
    } else {
        String::new()
    };
    Outcome {
        stdout,
        stderr: Some(message),
        success: false,
    }
}

fn round(milliseconds: f64) -> f64 {
    (milliseconds * 10.0).round() / 10.0
}

/// What is known whether or not the page loaded: bytes, connections, requests.
fn report(args: &SnapshotArgs, url: &Url, client: &Client, started: Instant) -> Value {
    let transferred = client.transferred();
    let requests: Vec<Value> = client.records().iter().map(request_report).collect();
    json!({
        "requested_url": url.as_str(),
        "user_agent": client.config().user_agent.header(),
        "javascript": false,
        "stylesheets_enabled": args.stylesheets,
        "transfer": {
            "bytes_sent": transferred.sent,
            "bytes_received": transferred.received,
            "bytes_total": transferred.total(),
            "connections": transferred.connections,
            "dns_lookups": transferred.dns_lookups,
        },
        "total_ms": round(started.elapsed().as_secs_f64() * 1000.0),
        "requests": requests,
    })
}

fn request_report(record: &RequestRecord) -> Value {
    let mut entry = json!({ "url": record.url, "kind": record.kind.as_str() });
    match &record.outcome {
        RequestOutcome::Fetched {
            status,
            final_url,
            wire_body_bytes,
            decoded_bytes,
            http2,
        } => {
            entry["outcome"] = json!("fetched");
            entry["status"] = json!(status);
            entry["final_url"] = json!(final_url);
            entry["wire_body_bytes"] = json!(wire_body_bytes);
            entry["decoded_bytes"] = json!(decoded_bytes);
            entry["http2"] = json!(http2);
        }
        RequestOutcome::Blocked(reason) => {
            entry["outcome"] = json!("blocked");
            entry["reason"] = json!(reason.to_string());
        }
        RequestOutcome::Failed(message) => {
            entry["outcome"] = json!("failed");
            entry["reason"] = json!(message);
        }
    }
    entry
}

fn page_report(page: &Page, snapshot: &Snapshot, level: Level, snapshot_ms: f64) -> Value {
    let hidden: Vec<Value> = snapshot
        .hidden
        .iter()
        .map(|run| json!({ "ref": run.reference, "reason": run.reason, "text": run.text }))
        .collect();
    let stats = snapshot.stats;
    json!({
        "url": page.url.as_str(),
        "status": page.status,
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
            "stylesheets": round(page.timing.stylesheets_ms),
            "style": round(page.timing.style_ms),
            "snapshot": round(snapshot_ms),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_may_omit_the_scheme_but_only_web_pages_load() {
        assert_eq!(
            parse_url("https://example.com/a?b#c").unwrap().as_str(),
            "https://example.com/a?b#c"
        );
        assert_eq!(
            parse_url("example.com/docs").unwrap().as_str(),
            "https://example.com/docs"
        );
        assert_eq!(
            parse_url("http://127.0.0.1:8080").unwrap().as_str(),
            "http://127.0.0.1:8080/"
        );
        assert!(parse_url("file:///etc/passwd")
            .unwrap_err()
            .contains("only http and https"));
        assert!(parse_url("javascript:alert(1)")
            .unwrap_err()
            .contains("only http and https"));
        assert!(parse_url("").unwrap_err().contains("is not a URL"));
        assert!(parse_url("http://").unwrap_err().contains("is not a URL"));
    }
}
