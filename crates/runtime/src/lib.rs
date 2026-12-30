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

pub mod actions;
pub mod keys;
pub mod scripts;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_css::{stylesheet_links, StaticStyle, Viewport};
use perceo_dom::{Document, Namespace, NodeId};
use perceo_net::{Client, NetError, PageRequest, ResourceKind, Url};
pub use scripts::{has_scripts, same_site, LivePage, RequestTrace, ScriptError, ScriptOptions, ScriptReport};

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
    sheets: SheetCache,
    options: LoadOptions,
}

impl Page {
    /// Recomputes visibility after the document changed (an agent opened a
    /// `<details>`), fetching any stylesheet not fetched before.
    pub async fn restyle(&mut self, client: &Arc<Client>) {
        let document = &self.document;
        let styled = style_document(client, || document, &self.url, &self.options, &mut self.sheets).await;
        self.style = styled.style;
    }
}

fn milliseconds(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The address of a page an agent or a person typed: `example.com/path`
/// means `https://example.com/path`; only `http` and `https` load.
///
/// # Errors
///
/// Fails for text that is not a URL and for any other scheme.
pub fn page_address(given: &str) -> Result<Url, String> {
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

/// A request for a document: what an address, a link or a form asks the
/// browser to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigation {
    /// Where.
    pub url: Url,
    /// `GET` or `POST`.
    pub method: String,
    /// The body of a `POST`, with its media type.
    pub body: Option<(String, Vec<u8>)>,
}

impl Navigation {
    /// A plain `GET` of `url`.
    pub fn get(url: Url) -> Self {
        Self {
            url,
            method: String::from("GET"),
            body: None,
        }
    }
}

/// Loads `url` through `client`: statically, or running its scripts when
/// [`LoadOptions::javascript`] is set.
///
/// # Errors
///
/// Fails if the document cannot be fetched or is not text. A stylesheet that
/// fails only reduces what the visibility analysis knows.
pub async fn load(client: &Arc<Client>, url: &Url, options: &LoadOptions) -> Result<Page, LoadError> {
    navigate(client, &Navigation::get(url.clone()), options).await
}

/// Like [`load`], for any [`Navigation`] (a form's `POST` too).
///
/// # Errors
///
/// As [`load`].
pub async fn navigate(client: &Arc<Client>, navigation: &Navigation, options: &LoadOptions) -> Result<Page, LoadError> {
    let mut fetched = fetch_document(client, navigation).await?;
    let started = Instant::now();
    let document = std::mem::take(&mut fetched.document);
    let (document, scripts) = match &options.javascript {
        Some(script_options) => {
            let (document, report) =
                scripts::run(client, document, &fetched.url, &fetched.base, script_options).await?;
            (document, Some(report))
        }
        None => (document, None),
    };
    let scripts_ms = milliseconds(started);
    let mut sheets = SheetCache::new();
    let styled = style_document(client, || &document, &fetched.url, options, &mut sheets).await;
    Ok(fetched.page(document, styled, scripts, scripts_ms, sheets, options))
}

/// Loads `url` with its scripts and also reads the same answer without them:
/// one request for the document, two readings. The caller decides which to use.
///
/// The reading without scripts goes to `without_scripts` as soon as it is
/// ready, so a caller that gives up on the scripts (a time limit around this
/// call) still has it. It is prepared while the scripts load, and the
/// stylesheets it needs serve the reading with scripts too.
///
/// # Errors
///
/// As [`load`], and if the JavaScript engine cannot start.
pub async fn load_both(
    client: &Arc<Client>,
    url: &Url,
    options: &LoadOptions,
    without_scripts: &mut Option<Page>,
) -> Result<Page, LoadError> {
    let mut fetched = fetch_document(client, &Navigation::get(url.clone())).await?;
    let script_options = options.javascript.clone().unwrap_or_default();
    let as_sent = fetched.document.clone();
    let for_scripts = std::mem::take(&mut fetched.document);
    let started = Instant::now();
    let read_as_sent = async {
        let as_sent = as_sent; // moved in, and into the page
        let mut sheets = SheetCache::new();
        let styled = style_document(client, || &as_sent, &fetched.url, options, &mut sheets).await;
        *without_scripts = Some(fetched.page(as_sent, styled, None, 0.0, sheets.clone(), options));
        sheets
    };
    let run_scripts = async {
        let run = scripts::run(client, for_scripts, &fetched.url, &fetched.base, &script_options).await;
        (run, milliseconds(started))
    };
    let (mut sheets, (run, scripts_ms)) = tokio::join!(read_as_sent, run_scripts);
    let (document, report) = run?;
    let styled = style_document(client, || &document, &fetched.url, options, &mut sheets).await;
    Ok(fetched.page(document, styled, Some(report), scripts_ms, sheets, options))
}

/// A page loaded with its scripts, which stay alive so that an agent can
/// act on it: fire events, let it run, read it again.
#[derive(Debug)]
pub struct LiveLoad {
    /// The URL that answered, after redirects.
    pub url: Url,
    /// The document's HTTP status.
    pub status: u16,
    /// The encoding the document was decoded with.
    pub encoding: &'static str,
    /// True if the parser's work budget cut the document short.
    pub truncated: bool,
    /// Bytes of the decoded document.
    pub document_bytes: usize,
    /// Where the time of the load went.
    pub timing: Timing,
    /// The running page.
    pub scripts: scripts::LivePage,
    /// Which of its text a human would see, as of the last [`LiveLoad::restyle`].
    pub style: StaticStyle,
    sheets: SheetCache,
    options: LoadOptions,
}

impl LiveLoad {
    /// Recomputes visibility after the document changed, fetching any
    /// stylesheet not fetched before.
    pub async fn restyle(&mut self, client: &Arc<Client>) {
        let scripts = &self.scripts;
        let styled = style_document(
            client,
            || scripts.document(),
            &self.url,
            &self.options,
            &mut self.sheets,
        )
        .await;
        self.style = styled.style;
    }
}

/// Loads a page with its scripts and keeps them running (see [`LiveLoad`]).
/// `options.javascript` gives the limits; when it is `None` the defaults are used.
///
/// # Errors
///
/// As [`load`], and if the JavaScript engine cannot start.
pub async fn load_live(
    client: &Arc<Client>,
    navigation: &Navigation,
    options: &LoadOptions,
) -> Result<LiveLoad, LoadError> {
    let fetched = fetch_document(client, navigation).await?;
    let script_options = options.javascript.clone().unwrap_or_default();
    let started = Instant::now();
    let live = scripts::start(client, fetched.document, &fetched.url, &fetched.base, &script_options).await?;
    let scripts_ms = milliseconds(started);
    let mut sheets = SheetCache::new();
    let styled = style_document(client, || live.document(), &fetched.url, options, &mut sheets).await;
    Ok(LiveLoad {
        url: fetched.url,
        status: fetched.status,
        encoding: fetched.encoding,
        truncated: fetched.truncated,
        document_bytes: fetched.document_bytes,
        timing: Timing {
            document_ms: fetched.document_ms,
            parse_ms: fetched.parse_ms,
            scripts_ms,
            stylesheets_ms: styled.stylesheets_ms,
            style_ms: styled.style_ms,
        },
        scripts: live,
        style: styled.style,
        sheets,
        options: options.clone(),
    })
}

/// A fetched and parsed document, before scripts and style.
struct Fetched {
    url: Url,
    status: u16,
    document: Document,
    base: Url,
    encoding: &'static str,
    truncated: bool,
    document_bytes: usize,
    document_ms: f64,
    parse_ms: f64,
}

impl Fetched {
    /// The page this document became: `document` as it is read, with what else is known about it.
    fn page(
        &self,
        document: Document,
        styled: Styled,
        scripts: Option<ScriptReport>,
        scripts_ms: f64,
        sheets: SheetCache,
        options: &LoadOptions,
    ) -> Page {
        Page {
            url: self.url.clone(),
            status: self.status,
            document,
            style: styled.style,
            encoding: self.encoding,
            truncated: self.truncated,
            document_bytes: self.document_bytes,
            stylesheets_wanted: styled.wanted,
            stylesheets_loaded: styled.loaded,
            scripts,
            timing: Timing {
                document_ms: self.document_ms,
                parse_ms: self.parse_ms,
                scripts_ms,
                stylesheets_ms: styled.stylesheets_ms,
                style_ms: styled.style_ms,
            },
            sheets,
            options: options.clone(),
        }
    }
}

async fn fetch_document(client: &Arc<Client>, navigation: &Navigation) -> Result<Fetched, LoadError> {
    let started = Instant::now();
    let response = match &navigation.body {
        None if navigation.method.eq_ignore_ascii_case("GET") => {
            client.fetch(&navigation.url, ResourceKind::Document).await?
        }
        body => {
            let (headers, body) = match body {
                Some((media_type, bytes)) => (
                    vec![(String::from("content-type"), media_type.clone())],
                    Some(bytes.clone()),
                ),
                None => (Vec::new(), None),
            };
            let request = PageRequest {
                method: navigation.method.to_ascii_uppercase(),
                headers,
                body,
            };
            client
                .fetch_request(&navigation.url, ResourceKind::Document, &request)
                .await?
        }
    };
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
    let base = base_url(&parsed.document, &response.url);
    Ok(Fetched {
        url: response.url,
        status: response.status,
        document: parsed.document,
        base,
        encoding: parsed.encoding,
        truncated: parsed.truncated,
        document_bytes: response.body.len(),
        document_ms,
        parse_ms: milliseconds(started),
    })
}

/// Stylesheets fetched for a page, by address: `None` for one that failed.
type SheetCache = HashMap<Url, Option<String>>;

/// A document's visibility and what computing it cost.
struct Styled {
    style: StaticStyle,
    wanted: usize,
    loaded: usize,
    stylesheets_ms: f64,
    style_ms: f64,
}

/// Fetches the stylesheets the document links (those not in `sheets` yet)
/// and computes which of its text a human would see. `document` gives the
/// document; it is borrowed before and after the fetches, never across them.
async fn style_document<D: std::ops::Deref<Target = Document>>(
    client: &Arc<Client>,
    document: impl Fn() -> D,
    page_url: &Url,
    options: &LoadOptions,
    sheets: &mut SheetCache,
) -> Styled {
    let started = Instant::now();
    let wanted: Vec<(NodeId, Url)> = {
        let document = document();
        let links = if options.stylesheets {
            stylesheet_links(&document, options.viewport)
        } else {
            Vec::new()
        };
        // A script may have changed <base href>.
        let base = base_url(&document, page_url);
        links
            .iter()
            .take(options.max_stylesheets)
            .filter_map(|link| Some((link.element, base.join(&link.href).ok()?)))
            .collect()
    };
    let missing: Vec<Url> = wanted
        .iter()
        .map(|(_, url)| url.clone())
        .filter(|url| !sheets.contains_key(url))
        .collect();
    let fetched = fetch_stylesheets(client, missing.clone(), options.stylesheet_deadline).await;
    for url in missing {
        let css = fetched.get(&url).cloned();
        sheets.insert(url, css);
    }
    let external: HashMap<NodeId, String> = wanted
        .iter()
        .filter_map(|(element, url)| Some((*element, sheets.get(url)?.clone()?)))
        .collect();
    let stylesheets_ms = milliseconds(started);

    let started = Instant::now();
    let style = StaticStyle::compute(&document(), &external, options.viewport);
    Styled {
        style,
        wanted: wanted.len(),
        loaded: external.len(),
        stylesheets_ms,
        style_ms: milliseconds(started),
    }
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
pub fn document_base(document: &Document, page: &Url) -> Url {
    base_url(document, page)
}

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
async fn fetch_stylesheets(client: &Arc<Client>, wanted: Vec<Url>, deadline: Duration) -> HashMap<Url, String> {
    let mut fetches = tokio::task::JoinSet::new();
    for url in wanted {
        let client = Arc::clone(client);
        fetches.spawn(async move {
            let response = client.fetch(&url, ResourceKind::Stylesheet).await.ok()?;
            let is_css = response.media_type().is_none_or(|media_type| media_type == "text/css");
            (response.is_success() && is_css).then(|| (url, String::from_utf8_lossy(&response.body).into_owned()))
        });
    }
    let mut external = HashMap::new();
    let collect = async {
        while let Some(finished) = fetches.join_next().await {
            if let Ok(Some((url, css))) = finished {
                external.insert(url, css);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_may_omit_the_scheme_but_only_web_pages_load() {
        assert_eq!(
            page_address("https://example.com/a?b#c").unwrap().as_str(),
            "https://example.com/a?b#c"
        );
        assert_eq!(
            page_address("example.com/docs").unwrap().as_str(),
            "https://example.com/docs"
        );
        assert_eq!(
            page_address("http://127.0.0.1:8080").unwrap().as_str(),
            "http://127.0.0.1:8080/"
        );
        assert!(page_address("file:///etc/passwd")
            .unwrap_err()
            .contains("only http and https"));
        assert!(page_address("javascript:alert(1)")
            .unwrap_err()
            .contains("only http and https"));
        assert!(page_address("").unwrap_err().contains("is not a URL"));
        assert!(page_address("http://").unwrap_err().contains("is not a URL"));
    }
}
