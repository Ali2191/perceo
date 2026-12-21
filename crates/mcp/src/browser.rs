//! The browser behind the server: the pages an agent has open, and what
//! each tool does to them.
//!
//! **Static first.** Every page is read as its server sent it. Its scripts
//! are run only when the answer is missing from that reading:
//!
//! * `open` finds an empty shell: fewer than [`SHELL_WORDS`] visible words
//!   and at least one script (the page builds itself in the browser);
//! * `find` matches nothing;
//! * `extract` leaves a field missing;
//! * `click` hits an element that does nothing without scripts, and so do
//!   `press_key` and `scroll`;
//! * `wait_for_text` waits for text that is not there.
//!
//! The page is then loaded again with its scripts, and
//! [`fallback::judge`](crate::fallback::judge) decides which reading the
//! agent gets. Scripts are tried at most once per page, never for the
//! answer to a form's `POST` (that would send the form twice), and never
//! when the agent opened the page with `javascript: never`.
//!
//! **Robot checks.** A page that answers with a challenge ("Just a moment...",
//! a CAPTCHA) is recognised by [`robot_check`] and reported in place of the
//! page; every tool but `close` refuses it with that short answer. One
//! recognised in the server's HTML is never run with its scripts, which are
//! the challenge.
//!
//! A page read with scripts stays alive: `click` fires a click event and
//! lets the page run until it is ready again, and `fill` fires `input` and
//! `change`. A static page acts by itself: links are followed, forms
//! submitted, boxes ticked.

use std::sync::Arc;
use std::time::{Duration, Instant};

use perceo_css::StaticStyle;
use perceo_dom::{Document, NodeId};
use perceo_net::{Client, ClientConfig, Url};
use perceo_runtime::actions::{self, Activation, Filled};
use perceo_runtime::keys::{self, KeyAction};
use perceo_runtime::{document_base, has_scripts, LiveLoad, LoadOptions, Navigation, Page, ScriptOptions};
use perceo_snapshot::{FindOptions, Level, Options};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::empty::{self, Scripts};
use crate::fallback::{judge, reading_text};
use crate::robot_check::{self, RobotCheck};

/// A static page with fewer visible words than this, and a script, is an
/// empty shell: `open` tries its scripts at once. Fixed on 15 Dec 2026,
/// before any result was seen.
pub const SHELL_WORDS: usize = 30;

/// Snapshots stop at about this many tokens unless the agent asks otherwise.
pub const DEFAULT_BUDGET: usize = 4000;

/// At most this many pages stay open; opening one more closes the one
/// used least recently.
pub const DEFAULT_MAX_PAGES: usize = 4;

/// `wait_for_text` gives up after this many seconds unless the agent asks otherwise.
pub const DEFAULT_WAIT: f64 = 10.0;

/// The longest `wait_for_text` may take, in seconds. Loading the page with
/// its scripts may come on top (30 s at most), and MCP clients commonly
/// give up on a call after 60 s.
pub const MAX_WAIT: f64 = 30.0;

/// `wait_for_text` shows this many characters of the line it found.
const LINE_SHOWN: usize = 200;

/// Said when an action made the browser load a static page again.
const LOADED_AGAIN: &str = ", so the page was loaded again and its fields are as at first";

/// `wait_for_text` looks at the page this often, if it changed.
const WAIT_STEP: Duration = Duration::from_millis(100);

/// When to run a page's scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JavaScript {
    /// Static first; scripts only when the answer is missing.
    #[default]
    Auto,
    /// Read the page with its scripts too, at once (the fallback rule still
    /// decides which reading is used).
    Always,
    /// Never run this page's scripts.
    Never,
}

/// How the browser is set up.
#[derive(Debug, Clone)]
pub struct Config {
    /// The HTTP client: user agent, proxy, private-network policy.
    pub client: ClientConfig,
    /// A page load (with its scripts) is given up after this long.
    pub load_timeout: Duration,
    /// See [`DEFAULT_MAX_PAGES`].
    pub max_pages: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            client: ClientConfig::default(),
            load_timeout: Duration::from_secs(30),
            max_pages: DEFAULT_MAX_PAGES,
        }
    }
}

/// What an agent asks of the browser: one per tool.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Load a page in a new tab.
    Open {
        /// The address.
        url: String,
        /// The snapshot level printed after loading.
        level: u8,
        /// When to run its scripts.
        javascript: JavaScript,
    },
    /// Print a page's Action Map.
    Snapshot {
        /// The page (`p1`); the one used last when `None`.
        page: Option<String>,
        /// 0, 1 or 2.
        level: u8,
        /// Only this region or element.
        region: Option<String>,
        /// Stop at about this many tokens.
        budget: Option<usize>,
        /// Also print hidden text, marked.
        hidden: bool,
    },
    /// Print only what matches a question.
    Find {
        /// The page.
        page: Option<String>,
        /// What to look for.
        query: String,
        /// Only inside this region or element.
        region: Option<String>,
        /// Stop at about this many tokens.
        budget: Option<usize>,
    },
    /// Fill a JSON schema from the page.
    Extract {
        /// The page.
        page: Option<String>,
        /// The schema.
        schema: Map<String, Value>,
    },
    /// Click an element.
    Click {
        /// The page.
        page: Option<String>,
        /// The element's reference.
        reference: String,
    },
    /// Put a value into a form field.
    Fill {
        /// The page.
        page: Option<String>,
        /// The field's reference.
        reference: String,
        /// The value.
        value: String,
    },
    /// Press a key.
    PressKey {
        /// The page.
        page: Option<String>,
        /// The key's name (`Enter`) or a character.
        key: String,
        /// The element it is pressed on; the page itself when `None`.
        reference: Option<String>,
    },
    /// Scroll down, so that a page loads what it loads on scrolling.
    Scroll {
        /// The page.
        page: Option<String>,
        /// The element that scrolls; the page itself when `None`.
        reference: Option<String>,
    },
    /// Wait until a text can be read on the page.
    WaitForText {
        /// The page.
        page: Option<String>,
        /// The text.
        text: String,
        /// Give up after this many seconds.
        timeout: Option<f64>,
    },
    /// Close a page.
    Close {
        /// The page.
        page: Option<String>,
    },
}

/// A page as the agent sees it: read statically, or alive with its scripts.
enum View {
    Static(Box<Page>),
    Live(Box<LiveLoad>),
}

impl View {
    fn url(&self) -> &Url {
        match self {
            Self::Static(page) => &page.url,
            Self::Live(live) => &live.url,
        }
    }

    fn status(&self) -> u16 {
        match self {
            Self::Static(page) => page.status,
            Self::Live(live) => live.status,
        }
    }

    /// Calls `read` with the document, its visibility and its URL.
    fn read<R>(&self, read: impl FnOnce(&Document, &StaticStyle, &Url) -> R) -> R {
        match self {
            Self::Static(page) => read(&page.document, &page.style, &page.url),
            Self::Live(live) => read(&live.scripts.document(), &live.style, &live.url),
        }
    }
}

/// An open page.
struct Tab {
    id: u32,
    view: View,
    /// How the page was requested, to load it again with scripts.
    navigation: Navigation,
    javascript: JavaScript,
    /// True once its scripts have been tried (whatever the verdict).
    scripts_tried: bool,
    /// How the page was read, for the agent: "read statically", ...
    reading: String,
    /// Set when the page is a robot check rather than the page asked for.
    blocked: Option<RobotCheck>,
    /// How a script run ended whose reading the agent did not get (the
    /// static page was kept, or loading with scripts failed).
    scripts_outcome: Option<Scripts>,
}

impl Tab {
    fn name(&self) -> String {
        format!("p{}", self.id)
    }

    /// The first line of every answer about this page.
    fn header(&self) -> String {
        let status = self.view.status();
        let status = if (200..300).contains(&status) {
            String::new()
        } else {
            format!(" · HTTP {status}")
        };
        let empty = self.why_empty().map(|line| format!("{line}\n")).unwrap_or_default();
        format!("page {} · {}{status}\n{empty}", self.name(), self.reading)
    }

    /// One line on why the page shows nothing, if it shows nothing. A robot
    /// check is its own reason and gets none.
    fn why_empty(&self) -> Option<String> {
        if self.blocked.is_some() {
            return None;
        }
        let words = self.view.read(visible_words);
        if words > 0 {
            return None;
        }
        empty::why_empty(&empty::Facts {
            words,
            status: self.view.status(),
            requested: &self.navigation.url,
            url: self.view.url(),
            scripts: self.scripts(),
        })
    }

    /// What became of the page's scripts, for [`Tab::why_empty`].
    fn scripts(&self) -> Scripts {
        match &self.view {
            View::Live(live) => outcome(&live.scripts.report()),
            View::Static(page) => {
                if !has_scripts(&page.document) {
                    Scripts::None
                } else if self.javascript == JavaScript::Never {
                    Scripts::Off
                } else if let Some(outcome) = self.scripts_outcome {
                    outcome
                } else if !is_plain_get(&self.navigation) {
                    Scripts::NotForForm
                } else {
                    Scripts::NotRun
                }
            }
        }
    }

    /// True if the page may still be read again with its scripts: it has
    /// some, they have not been tried, and loading it again is harmless.
    fn may_try_scripts(&self) -> bool {
        !self.scripts_tried
            && self.javascript != JavaScript::Never
            && is_plain_get(&self.navigation)
            && matches!(&self.view, View::Static(page) if has_scripts(&page.document))
    }
}

/// How a script run ended: its errors first, then whether a limit ended it.
fn outcome(report: &perceo_runtime::ScriptReport) -> Scripts {
    if !report.errors.is_empty() {
        Scripts::Failed(report.errors.len())
    } else if !report.settled {
        Scripts::Unfinished
    } else {
        Scripts::Finished
    }
}

/// Why a page's scripts were not run for a click that needed them.
fn why_no_scripts(tab: &Tab) -> &'static str {
    if tab.javascript == JavaScript::Never {
        "; the page was opened with javascript: never"
    } else if !tab.view.read(|document, _, _| has_scripts(document)) {
        "; the page has no scripts"
    } else if !is_plain_get(&tab.navigation) {
        "; it is the answer to a form, which is not loaded again"
    } else {
        ""
    }
}

fn is_plain_get(navigation: &Navigation) -> bool {
    navigation.body.is_none() && navigation.method.eq_ignore_ascii_case("GET")
}

/// A page just loaded, and how.
struct Loaded {
    view: View,
    scripts_tried: bool,
    reading: String,
    blocked: Option<RobotCheck>,
    scripts_outcome: Option<Scripts>,
}

/// How a page that is a robot check was read.
const BLOCKED: &str = "blocked by a robot check";

/// The browser: one HTTP client (one cookie jar) and the open pages.
pub struct Browser {
    client: Arc<Client>,
    config: Config,
    /// Least recently used first.
    tabs: Vec<Tab>,
    next_id: u32,
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("pages", &self.tabs.iter().map(Tab::name).collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Browser {
    /// A browser with no page open. Must be called inside a Tokio runtime.
    ///
    /// # Errors
    ///
    /// Fails if the HTTP client cannot be built from `config`.
    pub fn new(config: Config) -> Result<Self, String> {
        let client =
            Client::new(config.client.clone()).map_err(|err| format!("cannot start the HTTP client: {err}"))?;
        Ok(Self {
            client: Arc::new(client),
            config,
            tabs: Vec::new(),
            next_id: 1,
        })
    }

    /// Carries out one command. `Ok` is what the agent reads; `Err` is a
    /// failure it reads, with what to do about it where there is something.
    pub async fn run(&mut self, command: Command) -> Result<String, String> {
        let result = match command {
            Command::Open { url, level, javascript } => self.open(&url, level, javascript).await,
            Command::Snapshot {
                page,
                level,
                region,
                budget,
                hidden,
            } => self.snapshot(page.as_deref(), level, region.as_deref(), budget, hidden),
            Command::Find {
                page,
                query,
                region,
                budget,
            } => self.find(page.as_deref(), &query, region.as_deref(), budget).await,
            Command::Extract { page, schema } => self.extract(page.as_deref(), schema).await,
            Command::Click { page, reference } => self.click(page.as_deref(), &reference).await,
            Command::Fill { page, reference, value } => self.fill(page.as_deref(), &reference, &value).await,
            Command::PressKey { page, key, reference } => {
                self.press_key(page.as_deref(), &key, reference.as_deref()).await
            }
            Command::Scroll { page, reference } => self.scroll(page.as_deref(), reference.as_deref()).await,
            Command::WaitForText { page, text, timeout } => self.wait_for_text(page.as_deref(), &text, timeout).await,
            Command::Close { page } => self.close(page.as_deref()),
        };
        // The client records every request; a server's client lives for
        // many pages, so the records are dropped.
        self.client.take_records();
        result
    }

    fn static_options() -> LoadOptions {
        LoadOptions::default()
    }

    fn script_options(&self) -> LoadOptions {
        LoadOptions {
            javascript: Some(ScriptOptions {
                user_agent: self.client.config().user_agent.header(),
                ..ScriptOptions::default()
            }),
            ..LoadOptions::default()
        }
    }

    async fn timed<T, E: std::fmt::Display>(
        &self,
        load: impl std::future::Future<Output = Result<T, E>>,
    ) -> Result<T, String> {
        match tokio::time::timeout(self.config.load_timeout, load).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(err.to_string()),
            Err(_) => Err(format!(
                "the page did not load within {} s",
                self.config.load_timeout.as_secs()
            )),
        }
    }

    /// Loads a page static first (see the module documentation).
    async fn load(&self, navigation: &Navigation, javascript: JavaScript) -> Result<Loaded, String> {
        let page = self
            .timed(perceo_runtime::navigate(
                &self.client,
                navigation,
                &Self::static_options(),
            ))
            .await
            .map_err(|message| format!("cannot load {}: {message}", navigation.url))?;
        // A challenge recognised in the server's HTML: its scripts are the
        // challenge, so they are not run, whatever the agent asked.
        if let Some(check) = robot_check::inspect(&page.document, &page.style, &page.url, page.status) {
            return Ok(Loaded {
                view: View::Static(Box::new(page)),
                scripts_tried: true,
                reading: BLOCKED.to_owned(),
                blocked: Some(check),
                scripts_outcome: None,
            });
        }
        let wanted = match javascript {
            JavaScript::Never => false,
            JavaScript::Always => true,
            JavaScript::Auto => is_shell(&page),
        };
        let reading = if javascript == JavaScript::Never {
            "read statically (scripts off for this page)"
        } else {
            "read statically"
        };
        if !wanted {
            return Ok(Loaded {
                view: View::Static(Box::new(page)),
                scripts_tried: false,
                reading: reading.to_owned(),
                blocked: None,
                scripts_outcome: None,
            });
        }
        if !is_plain_get(navigation) {
            return Ok(Loaded {
                view: View::Static(Box::new(page)),
                scripts_tried: true,
                reading: String::from(
                    "read statically: the answer to a form is not loaded again with scripts, which would send the form twice",
                ),
                blocked: None,
                scripts_outcome: Some(Scripts::NotForForm),
            });
        }
        Ok(self.with_scripts(navigation, page).await)
    }

    /// Loads the page again with its scripts and applies the fallback rule.
    async fn with_scripts(&self, navigation: &Navigation, page: Page) -> Loaded {
        let live = match self
            .timed(perceo_runtime::load_live(
                &self.client,
                navigation,
                &self.script_options(),
            ))
            .await
        {
            Ok(live) => live,
            Err(message) => {
                return Loaded {
                    view: View::Static(Box::new(page)),
                    scripts_tried: true,
                    reading: format!("read statically: loading it with scripts failed ({message})"),
                    blocked: None,
                    scripts_outcome: Some(Scripts::NotLoaded),
                }
            }
        };
        let static_text = reading_text(&page.document, &page.style, &page.url);
        let script_text = reading_text(&live.scripts.document(), &live.style, &live.url);
        let report = live.scripts.report();
        let verdict = judge(&static_text, &script_text, report.errors.len());
        let scripts_outcome = (!verdict.use_scripts).then(|| outcome(&report));
        let view = if verdict.use_scripts {
            View::Live(Box::new(live))
        } else {
            View::Static(Box::new(page))
        };
        // The scripts may have put up a challenge the server's HTML did not show.
        let blocked = view.read(|document, style, url| robot_check::inspect(document, style, url, view.status()));
        let reading = if blocked.is_some() {
            BLOCKED.to_owned()
        } else {
            verdict.describe()
        };
        Loaded {
            view,
            scripts_tried: true,
            reading,
            blocked,
            scripts_outcome,
        }
    }

    /// The index of the page `name` names (`p2` or `2`), or of the page used
    /// last; that page becomes the one used last.
    fn use_tab(&mut self, name: Option<&str>) -> Result<usize, String> {
        if self.tabs.is_empty() {
            return Err(String::from("no page is open: call open with a URL first"));
        }
        let index = match name {
            None => self.tabs.len() - 1,
            Some(name) => {
                let number = name.trim().trim_start_matches('p').parse::<u32>().ok();
                self.tabs
                    .iter()
                    .position(|tab| Some(tab.id) == number)
                    .ok_or_else(|| format!("no open page is called {name:?}; open pages: {}", self.open_pages()))?
            }
        };
        let tab = self.tabs.remove(index);
        self.tabs.push(tab);
        Ok(self.tabs.len() - 1)
    }

    /// The robot-check answer, if the page at `index` is one.
    fn refuse_blocked(&self, index: usize) -> Result<(), String> {
        let tab = &self.tabs[index];
        match &tab.blocked {
            Some(check) => Err(format!("{}{}", tab.header(), check.answer())),
            None => Ok(()),
        }
    }

    fn open_pages(&self) -> String {
        if self.tabs.is_empty() {
            return String::from("none");
        }
        self.tabs
            .iter()
            .map(|tab| format!("{} {}", tab.name(), tab.view.url()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    async fn open(&mut self, url: &str, level: u8, javascript: JavaScript) -> Result<String, String> {
        let level = level_of(level)?;
        let url = perceo_runtime::page_address(url.trim())?;
        let navigation = Navigation::get(url);
        let loaded = self.load(&navigation, javascript).await?;
        let mut closed = String::new();
        if self.tabs.len() >= self.config.max_pages.max(1) {
            let oldest = self.tabs.remove(0);
            closed = format!(
                "(closed {}, {}: at most {} pages stay open)\n",
                oldest.name(),
                oldest.view.url(),
                self.config.max_pages
            );
        }
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            view: loaded.view,
            navigation,
            javascript,
            scripts_tried: loaded.scripts_tried,
            reading: loaded.reading,
            blocked: loaded.blocked,
            scripts_outcome: loaded.scripts_outcome,
        });
        self.refuse_blocked(self.tabs.len() - 1)?;
        let tab = &self.tabs[self.tabs.len() - 1];
        let map = render(&tab.view, level, None, Some(DEFAULT_BUDGET), false)?;
        Ok(format!("{}{closed}{map}", tab.header()))
    }

    fn snapshot(
        &mut self,
        page: Option<&str>,
        level: u8,
        region: Option<&str>,
        budget: Option<usize>,
        hidden: bool,
    ) -> Result<String, String> {
        let level = level_of(level)?;
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let tab = &self.tabs[index];
        let map = render(&tab.view, level, region, Some(budget.unwrap_or(DEFAULT_BUDGET)), hidden)?;
        Ok(format!("{}{map}", tab.header()))
    }

    /// Reads the page at `index` again with its scripts if the answer was
    /// missing and that is allowed. Returns true if it was tried.
    async fn retry_with_scripts(&mut self, index: usize, why: &str) -> bool {
        if !self.tabs[index].may_try_scripts() {
            return false;
        }
        let mut tab = self.tabs.remove(index);
        let View::Static(page) = tab.view else {
            unreachable!("may_try_scripts checked that the page is static")
        };
        let loaded = self.with_scripts(&tab.navigation, *page).await;
        tab.view = loaded.view;
        tab.scripts_tried = true;
        tab.reading = if loaded.blocked.is_some() {
            loaded.reading
        } else {
            format!("{why}; {}", loaded.reading)
        };
        tab.blocked = loaded.blocked;
        tab.scripts_outcome = loaded.scripts_outcome;
        self.tabs.insert(index, tab);
        true
    }

    async fn find(
        &mut self,
        page: Option<&str>,
        query: &str,
        region: Option<&str>,
        budget: Option<usize>,
    ) -> Result<String, String> {
        if query.trim().is_empty() {
            return Err(String::from("the query is empty: say what to look for"));
        }
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let mut found = search(&self.tabs[index].view, query, region, budget)?;
        if found.matched == 0 && self.retry_with_scripts(index, "nothing matched statically").await {
            self.refuse_blocked(index)?;
            found = search(&self.tabs[index].view, query, region, budget)?;
        }
        Ok(format!("{}{}", self.tabs[index].header(), found.text))
    }

    async fn extract(&mut self, page: Option<&str>, schema: Map<String, Value>) -> Result<String, String> {
        let schema = Value::Object(schema);
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let mut extraction = fill_schema(&self.tabs[index].view, &schema)?;
        if !extraction.missing.is_empty() && self.retry_with_scripts(index, "fields were missing statically").await {
            self.refuse_blocked(index)?;
            extraction = fill_schema(&self.tabs[index].view, &schema)?;
        }
        let result = json!({
            "data": extraction.data,
            "sources": extraction.sources,
            "missing": extraction.missing,
        });
        Ok(format!("{}{result}\n", self.tabs[index].header()))
    }

    async fn click(&mut self, page: Option<&str>, reference: &str) -> Result<String, String> {
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let element = element_of(&self.tabs[index].view, reference)?;
        self.click_element(index, element, reference).await
    }

    /// Clicks `element`, which the agent named with `reference` (or which a
    /// key pressed there stands for).
    async fn click_element(&mut self, index: usize, element: NodeId, reference: &str) -> Result<String, String> {
        if matches!(self.tabs[index].view, View::Live(_)) {
            return self.click_live(index, element, reference).await;
        }
        let (activation, base, url) = self.tabs[index].view.read(|document, _, url| {
            let base = document_base(document, url);
            (actions::activation(document, element, &base), base, url.clone())
        });
        match activation.map_err(|err| format!("cannot click {reference}: {err}"))? {
            Activation::Follow(target) => {
                self.navigate_tab(
                    index,
                    Navigation::get(target),
                    &format!("followed the link {reference}"),
                )
                .await
            }
            Activation::Submit { form, submitter } => {
                let navigation = self.tabs[index]
                    .view
                    .read(|document, _, _| actions::submission(document, form, Some(submitter), &base, &url))
                    .map_err(|err| format!("cannot submit the form: {err}"))?;
                self.navigate_tab(index, navigation, &format!("submitted the form with {reference}"))
                    .await
            }
            Activation::Toggle(control) => {
                let View::Static(page) = &mut self.tabs[index].view else {
                    unreachable!("live pages are handled above")
                };
                actions::toggle(&mut page.document, control);
                let state = checked_word(&page.document, control);
                Ok(format!(
                    "{}clicked {reference}: it is now {state}\n",
                    self.tabs[index].header()
                ))
            }
            Activation::Disclose(details) => {
                let client = Arc::clone(&self.client);
                let View::Static(page) = &mut self.tabs[index].view else {
                    unreachable!("live pages are handled above")
                };
                actions::disclose(&mut page.document, details);
                page.restyle(&client).await;
                let tab = &self.tabs[index];
                let map = render(&tab.view, Level::Landmarks, None, Some(DEFAULT_BUDGET), false)?;
                Ok(format!(
                    "{}clicked {reference}: the section opened or closed\n{map}",
                    tab.header()
                ))
            }
            Activation::Nothing => {
                let element = self
                    .element_with_scripts(
                        index,
                        element,
                        reference,
                        "a click needed scripts",
                        "clicking",
                        ": it is not a link, a submit button, a checkbox or a summary",
                    )
                    .await?;
                self.click_live(index, element, reference).await
            }
        }
    }

    /// Reads the static page at `index` again with its scripts, for an
    /// action (`doing`) that does nothing without them, and returns the
    /// element `reference` names there.
    async fn element_with_scripts(
        &mut self,
        index: usize,
        element: NodeId,
        reference: &str,
        why: &str,
        doing: &str,
        because: &str,
    ) -> Result<NodeId, String> {
        let described = self.tabs[index].view.read(|document, _, _| describe(document, element));
        self.need_scripts(index, why, &format!("{doing} {reference} ({described})"), because)
            .await?;
        // The page was loaded and parsed again; the reference must
        // still name the same element (same tag, same text) to be acted on.
        self.tabs[index]
            .view
            .read(|document, _, _| {
                resolve(document, reference)
                    .ok()
                    .filter(|element| describe(document, *element) == described)
            })
            .ok_or_else(|| {
                format!(
                    "the page changed when it was loaded with its scripts, and {reference} is no longer {described}: take a new snapshot (level 1) and try again"
                )
            })
    }

    /// Makes the page at `index` one that runs its scripts, for an `action`
    /// that does nothing without them, or says why it cannot be.
    async fn need_scripts(&mut self, index: usize, why: &str, action: &str, because: &str) -> Result<(), String> {
        if matches!(self.tabs[index].view, View::Live(_)) {
            return Ok(());
        }
        if !self.retry_with_scripts(index, why).await {
            return Err(format!(
                "{action} does nothing without scripts{because}{}",
                why_no_scripts(&self.tabs[index])
            ));
        }
        self.refuse_blocked(index)?;
        if !matches!(self.tabs[index].view, View::Live(_)) {
            return Err(format!(
                "{action} does nothing without scripts, and the page's scripts could not be used: {}",
                self.tabs[index].reading
            ));
        }
        Ok(())
    }

    /// Clicks an element of a page that runs its scripts.
    async fn click_live(&mut self, index: usize, element: NodeId, reference: &str) -> Result<String, String> {
        let live = live_page(&mut self.tabs[index]);
        live.scripts.renew_timers();
        let before = live.scripts.report().mutations;
        let navigation = click_events(live, element, reference)?;
        self.finish_action(index, before, navigation, &format!("clicked {reference}"))
            .await
    }

    /// Lets a live page react to the events of an action (`done`), follows
    /// it if it leads to another page, and says what changed.
    async fn finish_action(
        &mut self,
        index: usize,
        before: u64,
        mut navigation: Option<Navigation>,
        done: &str,
    ) -> Result<String, String> {
        let client = Arc::clone(&self.client);
        let live = live_page(&mut self.tabs[index]);
        let settled = live.scripts.settle().await;
        if navigation.is_none() {
            navigation = requested_navigation(live);
        }
        if let Some(navigation) = navigation {
            return self
                .navigate_tab(index, navigation, &format!("{done}, which led to a new page"))
                .await;
        }
        live.restyle(&client).await;
        let changes = live.scripts.report().mutations.saturating_sub(before);
        let what = if changes == 0 {
            String::from("nothing on the page changed")
        } else {
            format!("the page changed ({changes} changes)")
        };
        let unsettled = match settled {
            Ok(()) => String::new(),
            Err(pending) => format!("; it was still busy when the wait ended ({pending})"),
        };
        let tab = &self.tabs[index];
        let map = render(&tab.view, Level::Landmarks, None, Some(DEFAULT_BUDGET), false)?;
        Ok(format!("{}{done}: {what}{unsettled}\n{map}", tab.header()))
    }

    /// Loads `navigation` in the tab at `index`, in place of its page.
    async fn navigate_tab(&mut self, index: usize, navigation: Navigation, what: &str) -> Result<String, String> {
        let javascript = self.tabs[index].javascript;
        let loaded = self.load(&navigation, javascript).await?;
        let tab = &mut self.tabs[index];
        tab.view = loaded.view;
        tab.navigation = navigation;
        tab.scripts_tried = loaded.scripts_tried;
        tab.reading = loaded.reading;
        tab.blocked = loaded.blocked;
        tab.scripts_outcome = loaded.scripts_outcome;
        self.refuse_blocked(index)?;
        let tab = &self.tabs[index];
        let map = render(&tab.view, Level::Landmarks, None, Some(DEFAULT_BUDGET), false)?;
        Ok(format!("{}{what}: now at {}\n{map}", tab.header(), tab.view.url()))
    }

    async fn fill(&mut self, page: Option<&str>, reference: &str, value: &str) -> Result<String, String> {
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let element = element_of(&self.tabs[index].view, reference)?;
        let client = Arc::clone(&self.client);
        let is_password = self.tabs[index].view.read(|document, _, _| {
            document
                .attribute(element, "type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("password"))
        });
        let (filled, changed) = match &mut self.tabs[index].view {
            View::Static(page) => (actions::fill(&mut page.document, element, value), None),
            View::Live(live) => {
                live.scripts.renew_timers();
                let before = live.scripts.report().mutations;
                let filled = live
                    .scripts
                    .edit_document(|document| actions::fill(document, element, value));
                if filled.is_ok() {
                    live.scripts.dispatch(element, "input", true, false);
                    live.scripts.dispatch(element, "change", true, false);
                    // Whatever the page does in answer (validation, suggestions).
                    let _ = live.scripts.settle().await;
                    live.restyle(&client).await;
                }
                // The fill itself is one change.
                let after = live.scripts.report().mutations;
                (filled, Some(after.saturating_sub(before).saturating_sub(1)))
            }
        };
        let filled = filled.map_err(|err| format!("cannot fill {reference}: {err}"))?;
        let what = match filled {
            Filled::Text(text) if is_password => format!("typed {} characters into {reference}", text.chars().count()),
            Filled::Text(text) => format!("{reference} now holds {text:?}"),
            Filled::Checked(true) => format!("{reference} is now checked"),
            Filled::Checked(false) => format!("{reference} is now unchecked"),
            Filled::Chosen(option) => format!("{reference} now has {option:?} chosen"),
        };
        let reaction = match changed {
            Some(0) | None => String::new(),
            Some(changes) => format!("; the page reacted ({changes} changes)"),
        };
        Ok(format!("{}{what}{reaction}\n", self.tabs[index].header()))
    }

    /// Presses a key on an element, or on the page itself. On a static page
    /// Enter and Space do what they do by themselves; any other key needs a
    /// script that listens.
    async fn press_key(&mut self, page: Option<&str>, name: &str, reference: Option<&str>) -> Result<String, String> {
        let key = keys::parse(name).map_err(|err| err.to_string())?;
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let mut target = reference
            .map(|reference| element_of(&self.tabs[index].view, reference))
            .transpose()?;
        let label = reference.unwrap_or("the page");
        let refused = |err: actions::ActionError| format!("cannot press {name:?} on {label}: {err}");
        if matches!(self.tabs[index].view, View::Static(_)) {
            let (action, base, url) = self.tabs[index].view.read(|document, _, url| {
                let base = document_base(document, url);
                let action = target.map_or(Ok(KeyAction::Nothing), |element| {
                    keys::action(document, element, &key, &base)
                });
                (action, base, url.clone())
            });
            match action.map_err(refused)? {
                KeyAction::Click(element) => return self.click_element(index, element, label).await,
                KeyAction::Submit(form) => {
                    let navigation = self.tabs[index]
                        .view
                        .read(|document, _, _| actions::submission(document, form, None, &base, &url))
                        .map_err(|err| format!("cannot submit the form: {err}"))?;
                    return self
                        .navigate_tab(index, navigation, &format!("submitted the form of {label}"))
                        .await;
                }
                KeyAction::Nothing => {
                    let why = format!("a key needed scripts{LOADED_AGAIN}");
                    let pressing = format!("pressing {name:?} on");
                    target = match target {
                        Some(element) => Some(
                            self.element_with_scripts(index, element, label, &why, &pressing, "")
                                .await?,
                        ),
                        None => {
                            self.need_scripts(index, &why, &format!("{pressing} {label}"), "")
                                .await?;
                            None
                        }
                    };
                }
            }
        }
        let live = live_page(&mut self.tabs[index]);
        live.scripts.renew_timers();
        let before = live.scripts.report().mutations;
        let (element, action, base) = {
            let document = live.scripts.document();
            let base = document_base(&document, &live.url);
            let action = target.map_or(Ok(KeyAction::Nothing), |element| {
                keys::action(&document, element, &key, &base)
            });
            // Without an element the key goes to the body, as in a page
            // where nothing has the focus.
            let body = || {
                document
                    .descendants(document.root())
                    .find(|id| document.tag(*id) == Some("body"))
            };
            (target.or_else(body).unwrap_or_else(|| document.root()), action, base)
        };
        let action = action.map_err(refused)?;
        let types = keys::is_character(&key) || key.key == "Enter";
        let goes_on = live.scripts.dispatch_key(element, "keydown", &key)
            && (!types || live.scripts.dispatch_key(element, "keypress", &key));
        let navigation = match action {
            KeyAction::Click(clicked) if goes_on => click_events(live, clicked, label)?,
            KeyAction::Submit(form) if goes_on => submit_events(live, form, None, &base)?,
            _ => None,
        };
        live.scripts.dispatch_key(element, "keyup", &key);
        self.finish_action(index, before, navigation, &format!("pressed {name:?} on {label}"))
            .await
    }

    /// Scrolls the page, or one element in it, one screen down. There is no
    /// layout: what happens is what the page's scripts do on scrolling.
    async fn scroll(&mut self, page: Option<&str>, reference: Option<&str>) -> Result<String, String> {
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let label = reference.unwrap_or("the page");
        let mut target = reference
            .map(|reference| element_of(&self.tabs[index].view, reference))
            .transpose()?;
        if matches!(self.tabs[index].view, View::Static(_)) {
            let why = format!("scrolling needed scripts{LOADED_AGAIN}");
            let because = " (all of its text can be read without scrolling: use find, or snapshot level 2)";
            match target {
                Some(element) => {
                    target = Some(
                        self.element_with_scripts(index, element, label, &why, "scrolling", because)
                            .await?,
                    );
                }
                None => self.need_scripts(index, &why, "scrolling the page", because).await?,
            }
        }
        let live = live_page(&mut self.tabs[index]);
        live.scripts.renew_timers();
        let before = live.scripts.report().mutations;
        // The document's scroll events bubble to the window; a box's do not.
        // Which box around an element scrolls only layout could say, so all
        // of them do.
        let root = live.scripts.document().root();
        let boxes = match target {
            Some(element) => boxes_around(&live.scripts.document(), element),
            None => vec![root],
        };
        for kind in ["scroll", "scrollend"] {
            for scrolled in &boxes {
                live.scripts.dispatch(*scrolled, kind, *scrolled == root, false);
            }
        }
        self.finish_action(index, before, None, &format!("scrolled {label} down"))
            .await
    }

    /// Waits until `text` can be read on the page: at once if it is there,
    /// else while the page runs its scripts, in real time.
    async fn wait_for_text(&mut self, page: Option<&str>, text: &str, timeout: Option<f64>) -> Result<String, String> {
        let wanted = squeeze(text);
        if wanted.is_empty() {
            return Err(String::from("the text is empty: say what to wait for"));
        }
        let timeout = timeout.unwrap_or(DEFAULT_WAIT);
        if !(0.0..=MAX_WAIT).contains(&timeout) {
            return Err(format!(
                "timeout must be between 0 and {MAX_WAIT} seconds, not {timeout}; call again to wait longer"
            ));
        }
        let index = self.use_tab(page)?;
        self.refuse_blocked(index)?;
        let client = Arc::clone(&self.client);
        // Set once the page runs: loading it has its own limit.
        let mut started = None;
        loop {
            if let Some(line) = line_with(&self.tabs[index].view, &wanted) {
                let waited = started.map_or(0.0, |started: Instant| started.elapsed().as_secs_f64());
                return Ok(format!(
                    "{}{text:?} is on the page (waited {waited:.1} s): {line}\n",
                    self.tabs[index].header()
                ));
            }
            if matches!(self.tabs[index].view, View::Static(_)) {
                self.need_scripts(
                    index,
                    &format!("the text was not there statically{LOADED_AGAIN}"),
                    &format!("{text:?} is not on the page, and waiting for it"),
                    " (open the page again to read it anew)",
                )
                .await?;
                continue;
            }
            let started = *started.get_or_insert_with(Instant::now);
            // The page runs until it changed, went somewhere or the time is up.
            let live = live_page(&mut self.tabs[index]);
            let before = live.scripts.report().mutations;
            let navigation = loop {
                let left = Duration::from_secs_f64(timeout).saturating_sub(started.elapsed());
                if left.is_zero() {
                    return Err(format!(
                        "{text:?} did not appear within {timeout} s; what the page shows now can be read with find or snapshot"
                    ));
                }
                live.scripts.run_for(left.min(WAIT_STEP)).await;
                let navigation = requested_navigation(live);
                if navigation.is_some() || live.scripts.report().mutations != before {
                    break navigation;
                }
            };
            live.restyle(&client).await;
            if let Some(navigation) = navigation {
                self.navigate_tab(index, navigation, "").await?;
            }
        }
    }

    fn close(&mut self, page: Option<&str>) -> Result<String, String> {
        let index = self.use_tab(page)?;
        let tab = self.tabs.remove(index);
        Ok(format!("closed {}; open pages: {}\n", tab.name(), self.open_pages()))
    }
}

/// The live page of a tab; only called once the page is known to be one.
fn live_page(tab: &mut Tab) -> &mut LiveLoad {
    match &mut tab.view {
        View::Live(live) => live,
        View::Static(_) => unreachable!("only called for live pages"),
    }
}

/// Where a script of the page asked to go since the last look, if anywhere.
fn requested_navigation(live: &mut LiveLoad) -> Option<Navigation> {
    let target = live.scripts.take_navigation_request()?;
    perceo_runtime::page_address(&target).ok().map(Navigation::get)
}

/// Sends the `submit` event and, unless a listener cancels it, returns the
/// request that sends the form.
fn submit_events(
    live: &mut LiveLoad,
    form: NodeId,
    submitter: Option<NodeId>,
    base: &Url,
) -> Result<Option<Navigation>, String> {
    if !live.scripts.dispatch(form, "submit", true, true) {
        return Ok(None);
    }
    actions::submission(&live.scripts.document(), form, submitter, base, &live.url)
        .map(Some)
        .map_err(|err| format!("cannot submit the form: {err}"))
}

/// Fires the events of a click on an element of a live page and does what
/// the click does by itself. Returns the page it leads to, if any.
fn click_events(live: &mut LiveLoad, element: NodeId, reference: &str) -> Result<Option<Navigation>, String> {
    let (activation, base) = {
        let document = live.scripts.document();
        let base = document_base(&document, &live.url);
        (actions::activation(&document, element, &base), base)
    };
    let activation = activation.map_err(|err| format!("cannot click {reference}: {err}"))?;
    let mut navigation = None;
    if let Activation::Toggle(control) = activation {
        // As a browser does: the box changes first, and changes back if
        // a listener cancels the click.
        let changed = live.scripts.edit_document(|document| {
            let changed = actions::toggle(document, control);
            changed
                .iter()
                .map(|id| (*id, document.attribute(*id, "checked").is_none()))
                .collect::<Vec<_>>()
        });
        if live.scripts.dispatch(element, "click", true, true) {
            live.scripts.dispatch(control, "input", true, false);
            live.scripts.dispatch(control, "change", true, false);
        } else {
            live.scripts.edit_document(|document| {
                for (id, was_checked) in changed {
                    if was_checked {
                        let _ = document.set_attribute(id, "checked", "");
                    } else {
                        let _ = document.remove_attribute(id, "checked");
                    }
                }
            });
        }
    } else if live.scripts.dispatch(element, "click", true, true) {
        match activation {
            Activation::Follow(target) => navigation = Some(Navigation::get(target)),
            Activation::Submit { form, submitter } => {
                navigation = submit_events(live, form, Some(submitter), &base)?;
            }
            Activation::Disclose(details) => {
                live.scripts
                    .edit_document(|document| actions::disclose(document, details));
            }
            Activation::Toggle(_) | Activation::Nothing => {}
        }
    }
    Ok(navigation)
}

/// An element and the elements around it, up to the body.
fn boxes_around(document: &Document, element: NodeId) -> Vec<NodeId> {
    std::iter::successors(Some(element), |current| document.parent(*current))
        .take_while(|id| document.is_element(*id) && !matches!(document.tag(*id), Some("body" | "html")))
        .collect()
}

/// Text as it is compared: lower case, one space between words.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The first line of the page's visible text that contains `wanted` (which
/// is [`squeeze`]d), cut to a readable length. Hidden text is not looked at.
fn line_with(view: &View, wanted: &str) -> Option<String> {
    let text = view.read(reading_text);
    text.lines()
        // A line that starts with a reference (`r12 region`) is the map's, not the page's.
        .filter(|line| {
            let first = line.split_whitespace().next().unwrap_or("");
            let digits = first.strip_prefix(|c: char| c.is_ascii_lowercase()).unwrap_or("");
            digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        .find(|line| squeeze(line).contains(wanted))
        .map(|line| {
            let line = line.trim();
            let cut: String = line.chars().take(LINE_SHOWN).collect();
            if cut.len() < line.len() {
                format!("{cut}…")
            } else {
                cut
            }
        })
}

fn level_of(level: u8) -> Result<Level, String> {
    Level::from_number(level).ok_or_else(|| format!("level must be 0, 1 or 2, not {level}"))
}

/// True if a static page is an empty shell (see [`SHELL_WORDS`]).
fn is_shell(page: &Page) -> bool {
    has_scripts(&page.document) && visible_words(&page.document, &page.style, &page.url) < SHELL_WORDS
}

/// The words a person sees on the page, as the level 0 map counts them.
fn visible_words(document: &Document, style: &StaticStyle, url: &Url) -> usize {
    perceo_snapshot::snapshot(
        document,
        style,
        url.as_str(),
        &Options {
            level: Level::Landmarks,
            ..Options::default()
        },
    )
    .stats
    .words
}

/// The node a reference names, if it is an element still in the page.
fn resolve(document: &Document, reference: &str) -> Result<NodeId, String> {
    let reference = reference.trim();
    let node = perceo_snapshot::resolve_reference(document, reference)
        .filter(|id| document.is_element(*id))
        .ok_or_else(|| {
            format!("no element has the reference {reference:?} on this page: take a new snapshot (level 1) and use a reference from it")
        })?;
    if !document.is_connected(node) {
        return Err(format!(
            "{reference} is no longer on the page (a script removed it): take a new snapshot"
        ));
    }
    Ok(node)
}

fn element_of(view: &View, reference: &str) -> Result<NodeId, String> {
    view.read(|document, _, _| resolve(document, reference))
}

fn render(
    view: &View,
    level: Level,
    region: Option<&str>,
    budget: Option<usize>,
    hidden: bool,
) -> Result<String, String> {
    view.read(|document, style, url| {
        let region = region.map(|reference| resolve(document, reference)).transpose()?;
        let snapshot = perceo_snapshot::snapshot(
            document,
            style,
            url.as_str(),
            &Options {
                level,
                budget,
                show_hidden: hidden,
                region,
                ..Options::default()
            },
        );
        Ok(snapshot.text)
    })
}

fn search(
    view: &View,
    query: &str,
    region: Option<&str>,
    budget: Option<usize>,
) -> Result<perceo_snapshot::Found, String> {
    view.read(|document, style, url| {
        let region = region.map(|reference| resolve(document, reference)).transpose()?;
        let defaults = FindOptions::default();
        let options = FindOptions {
            budget: budget.unwrap_or(defaults.budget),
            region,
            ..defaults
        };
        Ok(perceo_snapshot::find(document, style, url.as_str(), query, &options))
    })
}

fn fill_schema(view: &View, schema: &Value) -> Result<perceo_snapshot::Extraction, String> {
    view.read(|document, style, url| {
        perceo_snapshot::extract(document, style, url.as_str(), schema)
            .map_err(|err| format!("the schema cannot be used: {err}"))
    })
}

/// A short description of an element: its tag and the start of its text.
fn describe(document: &Document, element: NodeId) -> String {
    let tag = document.tag(element).unwrap_or("element");
    let text: String = document
        .text_content(element)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(40)
        .collect();
    if text.is_empty() {
        format!("<{tag}>")
    } else {
        format!("<{tag}> {text:?}")
    }
}

fn checked_word(document: &Document, control: NodeId) -> &'static str {
    if document.attribute(control, "checked").is_some() {
        "checked"
    } else {
        "unchecked"
    }
}
