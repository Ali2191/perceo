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

fn client_config(args: &LoadArgs) -> Result<ClientConfig, String> {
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
pub(crate) fn with_page(args: &LoadArgs, json_output: bool, then: impl FnOnce(&Loaded) -> Outcome) -> Outcome {
    let unloaded = |message: String| failure(json_output, json!({ "requested_url": args.url }), message);
    let url = match parse_url(&args.url) {
        Ok(url) => url,
        Err(message) => return unloaded(message),
    };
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
        let javascript = args.javascript.then(|| ScriptOptions {
            user_agent: client.config().user_agent.header(),
            ..ScriptOptions::default()
        });
        let options = LoadOptions {
            stylesheets: args.stylesheets,
            javascript,
            ..LoadOptions::default()
        };
        let limit = Duration::from_secs(args.timeout_seconds);
        let message = match tokio::time::timeout(limit, perceo_runtime::load(&client, &url, &options)).await {
            Ok(Ok(page)) => {
                return then(&Loaded {
                    client,
                    page,
                    url,
                    started,
                })
            }
            Ok(Err(err)) => err.to_string(),
            Err(_) => format!("the page did not load within {} s", args.timeout_seconds),
        };
        failure(json_output, report(args, &url, &client, started), message)
    };
    match perceo_runtime::block_on(run) {
        Ok(outcome) => outcome,
        Err(err) => unloaded(format!("cannot start the I/O runtime: {err}")),
    }
}

impl Loaded {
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
            });
        }
        report
    }

    /// The element a `--region` reference names.
    pub(crate) fn region(&self, reference: Option<&str>) -> Result<Option<NodeId>, String> {
        let Some(reference) = reference else {
            return Ok(None);
        };
        resolve_reference(&self.page.document, reference)
            .filter(|id| self.page.document.is_element(*id))
            .map(Some)
            .ok_or_else(|| format!("no element has the reference {reference:?} on this page"))
    }

    /// A warning for stderr when the server did not answer 2xx.
    pub(crate) fn status_warning(&self) -> Option<String> {
        (!(200..300).contains(&self.page.status))
            .then(|| format!("warning: the server answered HTTP {}", self.page.status))
    }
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
