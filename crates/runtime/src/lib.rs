//! Loading a page.
//!
//! [`load`] fetches the document, parses it, runs its scripts when
//! [`LoadOptions::javascript`] is set (see [`scripts`]: script loading, the
//! event loop on the virtual clock, the ready detector), then fetches the
//! stylesheets the visibility analysis needs for the document as scripts
//! left it, and computes visibility. Without JavaScript, scripts are not even
//! fetched, and a page that builds its content with script loads as whatever
//! its server sent.
//!
//! Not built yet, though the design has them: the per-core shards, pausing
//! the clock between agent actions, replay and hibernation.

pub mod scripts;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_css::{stylesheet_links, StaticStyle, Viewport};
use perceo_dom::{Document, Namespace, NodeId};
use perceo_net::{Client, NetError, ResourceKind, Url};
pub use scripts::{ScriptError, ScriptOptions, ScriptReport};

/// How a page is loaded.
#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Fetch `<link rel="stylesheet">` sheets for the visibility analysis.
    /// Without them, text hidden by an external stylesheet reads as visible.
    pub stylesheets: bool,
    /// At most this many stylesheets are fetched (in document order).
    pub max_stylesheets: usize,
    /// All stylesheets must arrive within this long; the rest are given up on.
    pub stylesheet_deadline: Duration,
    /// The screen the page is styled for.
    pub viewport: Viewport,
    /// Run the page's scripts, with these limits; `None` loads it statically.
    pub javascript: Option<ScriptOptions>,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            stylesheets: true,
            max_stylesheets: 32,
            stylesheet_deadline: Duration::from_secs(10),
            viewport: Viewport::default(),
            javascript: None,
        }
    }
}

/// Why a page could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The document could not be fetched.
    #[error(transparent)]
    Net(#[from] NetError),
    /// The response is not something that can be read as a page.
    #[error("the response is {media_type}, not a document")]
    NotADocument {
        /// The response's media type.
        media_type: String,
    },
    /// The document outgrew the DOM's limits.
    #[error(transparent)]
    Html(#[from] perceo_html::HtmlError),
    /// The JavaScript engine could not start.
    #[error(transparent)]
    Script(#[from] ScriptError),
}

/// Where the time of a load went, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    /// Fetching the document: DNS, connection, TLS, redirects, body.
    pub document_ms: f64,
    /// Decoding and parsing it.
    pub parse_ms: f64,
    /// Running scripts, including what they fetched and their timers.
    pub scripts_ms: f64,
    /// Fetching stylesheets.
    pub stylesheets_ms: f64,
    /// The cascade and visibility analysis.
    pub style_ms: f64,
}

/// A loaded page.
#[derive(Debug)]
pub struct Page {
    /// The URL that answered, after redirects.
    pub url: Url,
    /// The document's HTTP status. An error page is still a page.
    pub status: u16,
    /// The tree.
    pub document: Document,
    /// Which of its text a human would see.
    pub style: StaticStyle,
    /// The encoding the document was decoded with.
    pub encoding: &'static str,
    /// True if the parser's work budget cut the document short.
    pub truncated: bool,
    /// Bytes of the decoded document.
    pub document_bytes: usize,
    /// Stylesheets the page links and the policy allowed.
    pub stylesheets_wanted: usize,
    /// Stylesheets that arrived and were used.
    pub stylesheets_loaded: usize,
    /// Where the time went.
    pub timing: Timing,
    /// What the page's scripts did, if they ran.
    pub scripts: Option<ScriptReport>,
}

fn milliseconds(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// Loads `url` as a static page through `client`.
///
/// # Errors
///
/// Fails if the document cannot be fetched or is not text. A stylesheet that
/// fails only reduces what the visibility analysis knows.
pub async fn load(client: &Arc<Client>, url: &Url, options: &LoadOptions) -> Result<Page, LoadError> {
    let started = Instant::now();
    let response = client.fetch(url, ResourceKind::Document).await?;
    let document_ms = milliseconds(started);

    let started = Instant::now();
    let media_type = response.media_type().unwrap_or_else(|| String::from("text/html"));
    let parsed = match media_type.as_str() {
        "text/html" | "application/xhtml+xml" => {
            perceo_html::parse_bytes(&response.body, response.charset().as_deref())?
        }
        // Text that is not HTML is shown as a browser shows it: preformatted.
        other if other.starts_with("text/") || other.ends_with("json") || other.ends_with("xml") => {
            plain_text_page(&response.body, response.charset().as_deref())?
        }
        _ => return Err(LoadError::NotADocument { media_type }),
    };
    let document = parsed.document;
    let parse_ms = milliseconds(started);
    let base = base_url(&document, &response.url);

    let started = Instant::now();
    let (document, scripts) = match &options.javascript {
        Some(script_options) => {
            let (document, report) = scripts::run(client, document, &response.url, &base, script_options).await?;
            (document, Some(report))
        }
        None => (document, None),
    };
    let scripts_ms = milliseconds(started);

    let started = Instant::now();
    let links = if options.stylesheets {
        stylesheet_links(&document, options.viewport)
    } else {
        Vec::new()
    };
    // A script may have changed <base href>.
    let base = base_url(&document, &response.url);
    let wanted: Vec<(NodeId, Url)> = links
        .iter()
        .take(options.max_stylesheets)
        .filter_map(|link| Some((link.element, base.join(&link.href).ok()?)))
        .collect();
    let stylesheets_wanted = wanted.len();
    let external = fetch_stylesheets(client, wanted, options.stylesheet_deadline).await;
    let stylesheets_ms = milliseconds(started);

    let started = Instant::now();
    let style = StaticStyle::compute(&document, &external, options.viewport);
    let style_ms = milliseconds(started);

    Ok(Page {
        url: response.url,
        status: response.status,
        document,
        style,
        encoding: parsed.encoding,
        truncated: parsed.truncated,
        document_bytes: response.body.len(),
        stylesheets_wanted,
        stylesheets_loaded: external.len(),
        scripts,
        timing: Timing {
            document_ms,
            parse_ms,
            scripts_ms,
            stylesheets_ms,
            style_ms,
        },
    })
}

/// A document that shows `body` as preformatted text.
fn plain_text_page(body: &[u8], charset: Option<&str>) -> Result<perceo_html::Parsed, perceo_html::HtmlError> {
    let (encoding, _) = perceo_html::encoding::sniff(body, charset);
    let (text, _) = encoding.decode_with_bom_removal(body);
    let mut html = String::with_capacity(text.len() + 32);
    html.push_str("<!doctype html><pre>");
    for c in text.chars() {
        match c {
            '<' => html.push_str("&lt;"),
            '&' => html.push_str("&amp;"),
            other => html.push(other),
        }
    }
    html.push_str("</pre>");
    perceo_html::parse_str(&html)
}

/// The URL relative links resolve against: the first `<base href>`, or the page's own.
fn base_url(document: &Document, page: &Url) -> Url {
    document
        .descendants(document.root())
        .filter(|id| document.tag(*id) == Some("base") && document.namespace(*id) == Some(Namespace::Html))
        .find_map(|id| document.attribute(id, "href"))
        .and_then(|href| page.join(href.trim()).ok())
        .unwrap_or_else(|| page.clone())
}

/// Fetches stylesheets concurrently. Returns the text of those that arrived
/// in time with a success status and a CSS (or unstated) media type.
async fn fetch_stylesheets(
    client: &Arc<Client>,
    wanted: Vec<(NodeId, Url)>,
    deadline: Duration,
) -> HashMap<NodeId, String> {
    let mut fetches = tokio::task::JoinSet::new();
    for (element, url) in wanted {
        let client = Arc::clone(client);
        fetches.spawn(async move {
            let response = client.fetch(&url, ResourceKind::Stylesheet).await.ok()?;
            let is_css = response.media_type().is_none_or(|media_type| media_type == "text/css");
            (response.is_success() && is_css).then(|| (element, String::from_utf8_lossy(&response.body).into_owned()))
        });
    }
    let mut external = HashMap::new();
    let collect = async {
        while let Some(finished) = fetches.join_next().await {
            if let Ok(Some((element, css))) = finished {
                external.insert(element, css);
            }
        }
    };
    // On the deadline the fetches still running are dropped with the set.
    let _ = tokio::time::timeout(deadline, collect).await;
    external
}

/// Runs a future to completion on a new single-threaded runtime: one page
/// load needs one core.
///
/// # Errors
///
/// Fails if the operating system refuses the runtime its I/O resources.
pub fn block_on<F: std::future::Future>(future: F) -> std::io::Result<F::Output> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    Ok(runtime.block_on(future))
}
