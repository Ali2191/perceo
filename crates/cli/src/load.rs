//! What every page-loading command shares: turning the arguments into a
//! client, loading the page, and reporting what the load cost.

use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_dom::NodeId;
use perceo_net::{Client, ClientConfig, Proxy, RequestOutcome, RequestRecord, Url, UserAgent};
use perceo_runtime::{LoadOptions, Page, ScriptOptions};
use perceo_snapshot::resolve_reference;
use serde_json::{json, Value};

use crate::args::LoadArgs;

/// The environment variable that supplies the proxy when `--proxy` is not given.
const PROXY_VARIABLE: &str = "PERCEO_PROXY";

/// What a run produced: text for stdout, and whether it succeeded.
pub(crate) struct Outcome {
    pub(crate) stdout: String,
    /// A message for stderr; set on failure, and on success for a warning.
    pub(crate) stderr: Option<String>,
    pub(crate) success: bool,
}

/// A loaded page and the client that fetched it.
pub(crate) struct Loaded {
    pub(crate) client: Arc<Client>,
    pub(crate) page: Page,
    pub(crate) url: Url,
    pub(crate) started: Instant,
}

/// Accepts `example.com/path` for `https://example.com/path`.
pub(crate) fn parse_url(given: &str) -> Result<Url, String> {
    perceo_runtime::page_address(given)
}

pub(crate) fn client_config(args: &LoadArgs) -> Result<ClientConfig, String> {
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

/// A failure: the message on stderr and, with `--json`, a report on stdout
/// that still says what was transferred before things went wrong.
pub(crate) fn failure(json_output: bool, mut report: Value, message: String) -> Outcome {
    let stdout = if json_output {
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

/// Loads the page `args` names and hands it to `then`, on the I/O runtime.
/// Every way the load can fail becomes an [`Outcome`] here.
pub(crate) fn with_page(args: &LoadArgs, json_output: bool, then: impl AsyncFnOnce(&Loaded) -> Outcome) -> Outcome {
    let unloaded = |message: String| failure(json_output, json!({ "requested_url": args.url }), message);
    let url = match parse_url(&args.url) {
        Ok(url) => url,
        Err(message) => return unloaded(message),
    };
    if args.wait_for_every_site && !args.javascript {
        return unloaded(String::from("--wait-for-every-site needs --javascript"));
    }
    let config = match client_config(args) {
        Ok(config) => config,
        Err(message) => return unloaded(message),
    };
    let run = async {
        let started = Instant::now();
        let client = match Client::new(config) {
            Ok(client) => Arc::new(client),
            Err(err) => return unloaded(err.to_string()),
        };
        match load_page(args, &client, &url, args.javascript).await {
            Ok(page) => {
                then(&Loaded {
                    client,
                    page,
                    url,
                    started,
                })
                .await
            }
            Err(message) => failure(json_output, report(args, &url, &client, started), message),
        }
    };
    match perceo_runtime::block_on(run) {
        Ok(outcome) => outcome,
        Err(err) => unloaded(format!("cannot start the I/O runtime: {err}")),
    }
}

/// Loads `url` once, with or without its scripts, within the time allowed for a load.
async fn load_page(args: &LoadArgs, client: &Arc<Client>, url: &Url, with_scripts: bool) -> Result<Page, String> {
    let options = LoadOptions {
        stylesheets: args.stylesheets,
        javascript: with_scripts.then(|| ScriptOptions {
            user_agent: client.config().user_agent.header(),
            wait_for_every_site: args.wait_for_every_site,
            ..ScriptOptions::default()
        }),
        ..LoadOptions::default()
    };
    let limit = Duration::from_secs(args.timeout_seconds);
    match tokio::time::timeout(limit, perceo_runtime::load(client, url, &options)).await {
        Ok(loaded) => loaded.map_err(|err| err.to_string()),
        Err(_) => Err(format!("the page did not load within {} s", args.timeout_seconds)),
    }
}

impl Loaded {
    /// Loads the page again with its scripts. A failure leaves this reading as it is.
    pub(crate) async fn read_with_scripts(&self, args: &LoadArgs) -> Result<Page, String> {
        load_page(args, &self.client, &self.url, true).await
    }

    /// The load report for this page (see [`report`]).
    pub(crate) fn report(&self, args: &LoadArgs) -> Value {
        let mut report = report(args, &self.url, &self.client, self.started);
        report["url"] = json!(self.page.url.as_str());
        report["status"] = json!(self.page.status);
        if let Some(scripts) = &self.page.scripts {
            report["scripts"] = json!({
                "scripts_run": scripts.scripts_run,
                "modules_run": scripts.modules_run,
                "scripts_failed": scripts.scripts_failed,
                "requests": scripts.requests,
                "timers_run": scripts.timers_run,
                "mutations": scripts.mutations,
                "virtual_ms": round(scripts.virtual_ms),
                "elapsed_ms": round(scripts.elapsed_ms),
                "settled": scripts.settled,
                "pending": scripts.pending,
                "errors": scripts.errors,
                "console": scripts.console,
                "script_fetch_ms": round(scripts.script_fetch_ms),
                "script_fetches": scripts.script_fetches.iter().map(|(url, took, arrived)| json!({
                    "url": url, "ms": took.map(round), "arrived": arrived,
                })).collect::<Vec<_>>(),
                "waiting_own_sites_ms": round(scripts.waiting_own_sites_ms),
                "waiting_other_sites_ms": round(scripts.waiting_other_sites_ms),
                "not_waited_for": scripts.not_waited_for,
                "server_words": scripts.server_words,
                "still_rendering_words": scripts.still_rendering_words,
                "request_log": scripts.traces.iter().map(|trace| json!({
                    "url": trace.url,
                    "third_party": trace.third_party,
                    "sent_ms": round(trace.sent_ms),
                    "answered_ms": trace.answered_ms.map(round),
                    "changed_document": trace.changed_document,
                })).collect::<Vec<_>>(),
            });
        }
        report
    }

    /// The element a `--region` reference names.
    pub(crate) fn region(&self, reference: Option<&str>) -> Result<Option<NodeId>, String> {
        region_of(&self.page, reference)
    }

    /// A warning for stderr when the server did not answer 2xx.
    pub(crate) fn status_warning(&self) -> Option<String> {
        (!(200..300).contains(&self.page.status))
            .then(|| format!("warning: the server answered HTTP {}", self.page.status))
    }
}

/// The element of `page` a `--region` reference names.
pub(crate) fn region_of(page: &Page, reference: Option<&str>) -> Result<Option<NodeId>, String> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    resolve_reference(&page.document, reference)
        .filter(|id| page.document.is_element(*id))
        .map(Some)
        .ok_or_else(|| format!("no element has the reference {reference:?} on this page"))
}

pub(crate) fn round(milliseconds: f64) -> f64 {
    (milliseconds * 10.0).round() / 10.0
}

/// What is known whether or not the page loaded: bytes, connections, requests.
pub(crate) fn report(args: &LoadArgs, url: &Url, client: &Client, started: Instant) -> Value {
    let transferred = client.transferred();
    let requests: Vec<Value> = client.records().iter().map(request_report).collect();
    json!({
        "requested_url": url.as_str(),
        "user_agent": client.config().user_agent.header(),
        "javascript": args.javascript,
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
