//! Command-line parsing. Small enough to do by hand, with errors that say
//! what was wrong and no dependency to audit.

use perceo_snapshot::Level;

pub(crate) const USAGE: &str = "\
perceo: a headless browser for AI agents (early development)

Usage:
  perceo snapshot <url> [options]            Load a page and print what a model should read
  perceo read [-j <n>] <url>... [options]    Load many pages and print the text of each
  perceo find <url> <query>... [options]     Load a page and print only what matches each query
  perceo extract <url> --schema <json|@file> Load a page and fill a JSON schema from it
  perceo mcp [options]                       Serve the browser to an AI agent over MCP (stdio)
  perceo eval <script>                       Run a script in a fresh V8 context and print its value
  perceo --version                           Print the version and the V8 version
  perceo --help                              Print this help

Snapshot options:
  --level 0|1|2            0 landmarks; 1 landmarks and interactive elements (default); 2 text
  --budget <tokens>        Stop at about this many tokens (estimated) and say what was left out
  --hidden                 Also print text a human would not see, marked, in its own section
  --region <ref>           Only the region or element with this reference (from an earlier snapshot),
                           in full: every link, navigation expanded
  --links <n|all>          Level 1 prints at most n links per region and counts the rest (default 20)
  --expand-nav             Level 2 prints the text of navigation regions (default: one line each)
  --json                   Print one JSON object: the snapshot, counts, bytes, timings, requests
  --all-levels             With --json: also include the text of all three levels, and of level 2
                           with navigation expanded (one fetch)

Read options:
  -j, --jobs <n>           Load at most n pages at a time (default 4, at most 64)
  --urls-file <file|->     Also read the URLs in this file (- for standard input), one per line; blank
                           lines and lines that start with # are skipped
  --budget, --hidden, --expand-nav   As for snapshot, for each page
  --json                   Print one JSON object per line and page: that of `snapshot --level 2 --json`,
                           with `index`; a page that failed has `error`
  Each page is printed as `snapshot --level 2` prints it, in the order given, after a line
  `===== page 2 of 5: <url>`, or `===== page 2 of 5 failed: <url>` and the reason. A page that fails
  does not stop the others; the exit status is 1 if any failed.

Find options:
  --budget <tokens>        Stop at about this many tokens per query (default 1000)
  --region <ref>           Search only inside this region or element
  --static-only            Never run the page's scripts. Without it, when a query matches nothing the
                           page is read again with its scripts, and that reading answers the query
                           if it kept the page's text (the same rule as `perceo mcp`)
  --json                   Print one JSON object: per query the text and the hits, plus the load report

Extract options:
  --schema <json|@file>    The schema: an object with properties; each property may give a type,
                           a CSS `selector`, an `attribute`, a `description`, and `items` for arrays
  --json                   Wrap the result in the load report (bytes, timings, requests)

MCP options (`perceo mcp`): --proxy, --allow-private-network, --user-agent and --timeout below.
  Pages are read statically first; a page's scripts run only when an answer is missing.

Options for every command that loads a page:
  --proxy <url>            Send everything through this HTTP proxy (http://[user:pass@]host:port);
                           or set PERCEO_PROXY, which keeps credentials out of the process list
  --allow-private-network  Allow private, loopback and link-local addresses (refused by default)
  --no-stylesheets         Do not fetch external stylesheets (saves bytes; text they hide reads as visible)
  --timeout <seconds>      Give up on the whole load after this long (default 30)
  --user-agent <which>     honest (default: says it is perceo), chrome (Chrome's user agent and the
                           headers Chrome sends with it), or any other string to send as given
  --javascript             Run the page's scripts before reading it (classic scripts, modules,
                           fetch, timers on a virtual clock, at most 8 s); off by default.
                           If they remove most of the page's text, or do not finish in time, the
                           page is printed as the server sent it, which may include text a visitor
                           would not see because the scripts took it away. stderr says so (for
                           read, a `note:` line under the page's own)
  --wait-for-every-site    With --javascript, also wait for requests and scripts to other sites
                           that have not changed the page (by default the page waits only for its
                           own sites and for other sites once they change it)

Without --javascript pages are loaded statically (but see --static-only). Images, fonts, media and known trackers
are never fetched. See README.md for what works.";

/// How to load the page, whatever is done with it afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadArgs {
    pub(crate) url: String,
    pub(crate) proxy: Option<String>,
    pub(crate) allow_private_network: bool,
    pub(crate) stylesheets: bool,
    pub(crate) timeout_seconds: u64,
    pub(crate) user_agent: Option<String>,
    pub(crate) javascript: bool,
    pub(crate) wait_for_every_site: bool,
}

impl Default for LoadArgs {
    fn default() -> Self {
        Self {
            url: String::new(),
            proxy: None,
            allow_private_network: false,
            stylesheets: true,
            timeout_seconds: 30,
            user_agent: None,
            javascript: false,
            wait_for_every_site: false,
        }
    }
}

/// What `snapshot` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnapshotArgs {
    pub(crate) load: LoadArgs,
    pub(crate) level: Level,
    pub(crate) budget: Option<usize>,
    pub(crate) hidden: bool,
    pub(crate) region: Option<String>,
    /// `None`: the default cap; `Some(None)`: every link; `Some(Some(n))`: n per region.
    pub(crate) links: Option<Option<usize>>,
    pub(crate) expand_navigation: bool,
    pub(crate) json: bool,
    pub(crate) all_levels: bool,
}

/// What `read` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadArgs {
    /// How to load each page; its URL is unused.
    pub(crate) load: LoadArgs,
    pub(crate) urls: Vec<String>,
    /// A file with more URLs, `-` for standard input.
    pub(crate) urls_file: Option<String>,
    /// How many pages load at a time.
    pub(crate) jobs: usize,
    pub(crate) budget: Option<usize>,
    pub(crate) hidden: bool,
    pub(crate) expand_navigation: bool,
    pub(crate) json: bool,
}

/// What `find` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FindArgs {
    pub(crate) load: LoadArgs,
    pub(crate) queries: Vec<String>,
    pub(crate) budget: Option<usize>,
    pub(crate) region: Option<String>,
    /// Do not read the page again with its scripts when a query matches nothing.
    pub(crate) static_only: bool,
    pub(crate) json: bool,
}

/// What `extract` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtractArgs {
    pub(crate) load: LoadArgs,
    /// The schema as JSON text, or `@path` of a file holding it.
    pub(crate) schema: String,
    pub(crate) json: bool,
}

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    Version,
    Eval(String),
    Snapshot(SnapshotArgs),
    Read(ReadArgs),
    Find(FindArgs),
    Extract(ExtractArgs),
    /// Serve MCP over stdio; the URL of the load options is unused.
    Mcp(LoadArgs),
}

/// Parses the arguments after the program name.
pub(crate) fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        [] => Ok(Command::Help),
        [flag] if flag == "--help" || flag == "-h" => Ok(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Ok(Command::Version),
        [command, script] if command == "eval" => Ok(Command::Eval(script.clone())),
        [command] if command == "eval" => Err(String::from("eval needs a script argument")),
        [command, ..] if command == "eval" => Err(String::from("eval takes exactly one script argument")),
        [command, rest @ ..] if command == "snapshot" => parse_snapshot(rest).map(Command::Snapshot),
        [command, rest @ ..] if command == "read" => parse_read(rest).map(Command::Read),
        [command, rest @ ..] if command == "find" => parse_find(rest).map(Command::Find),
        [command, rest @ ..] if command == "extract" => parse_extract(rest).map(Command::Extract),
        [command, rest @ ..] if command == "mcp" => parse_mcp(rest).map(Command::Mcp),
        [other, ..] => Err(format!("unknown command or option: {other}")),
    }
}

type Rest<'a> = std::slice::Iter<'a, String>;

fn value_of(option: &str, what: &str, rest: &mut Rest<'_>) -> Result<String, String> {
    rest.next().cloned().ok_or_else(|| format!("{option} needs {what}"))
}

fn budget_of(option: &str, rest: &mut Rest<'_>) -> Result<usize, String> {
    let given = value_of(option, "a number of tokens", rest)?;
    let tokens: usize = given
        .parse()
        .map_err(|_| format!("--budget must be a number of tokens, not {given:?}"))?;
    if tokens == 0 {
        return Err(String::from("--budget must be at least 1"));
    }
    Ok(tokens)
}

/// Handles an option every page-loading command takes. `Ok(false)`: not one of them.
fn load_option(option: &str, rest: &mut Rest<'_>, load: &mut LoadArgs) -> Result<bool, String> {
    match option {
        "--timeout" => {
            let given = value_of(option, "a number of seconds", rest)?;
            load.timeout_seconds = given
                .parse()
                .ok()
                .filter(|seconds| (1..=600).contains(seconds))
                .ok_or_else(|| format!("--timeout must be 1 to 600 seconds, not {given:?}"))?;
        }
        "--proxy" => load.proxy = Some(value_of(option, "a proxy URL", rest)?),
        "--user-agent" => load.user_agent = Some(value_of(option, "honest, chrome or a string", rest)?),
        "--allow-private-network" => load.allow_private_network = true,
        "--no-stylesheets" => load.stylesheets = false,
        "--javascript" => load.javascript = true,
        "--wait-for-every-site" => load.wait_for_every_site = true,
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_snapshot(args: &[String]) -> Result<SnapshotArgs, String> {
    let mut parsed = SnapshotArgs {
        load: LoadArgs::default(),
        level: Level::Interactive,
        budget: None,
        hidden: false,
        region: None,
        links: None,
        expand_navigation: false,
        json: false,
        all_levels: false,
    };
    let mut url = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if load_option(arg, &mut rest, &mut parsed.load)? {
            continue;
        }
        match arg.as_str() {
            "--level" => {
                let given = value_of(arg, "a level: 0, 1 or 2", &mut rest)?;
                parsed.level = given
                    .parse()
                    .ok()
                    .and_then(Level::from_number)
                    .ok_or_else(|| format!("--level must be 0, 1 or 2, not {given:?}"))?;
            }
            "--budget" => parsed.budget = Some(budget_of(arg, &mut rest)?),
            "--links" => {
                let given = value_of(arg, "a number of links or `all`", &mut rest)?;
                parsed.links = Some(match given.as_str() {
                    "all" => None,
                    number => Some(
                        number
                            .parse()
                            .map_err(|_| format!("--links must be a number or `all`, not {given:?}"))?,
                    ),
                });
            }
            "--region" => parsed.region = Some(value_of(arg, "a reference such as m3", &mut rest)?),
            "--hidden" => parsed.hidden = true,
            "--expand-nav" => parsed.expand_navigation = true,
            "--json" => parsed.json = true,
            "--all-levels" => parsed.all_levels = true,
            option if option.starts_with('-') => return Err(format!("unknown snapshot option: {option}")),
            _ if url.is_some() => return Err(format!("snapshot takes one URL; unexpected argument {arg:?}")),
            _ => url = Some(arg.clone()),
        }
    }
    parsed.load.url = url.ok_or_else(|| String::from("snapshot needs a URL"))?;
    if parsed.all_levels && !parsed.json {
        return Err(String::from("--all-levels only makes sense with --json"));
    }
    Ok(parsed)
}

/// The most pages `read` loads at a time.
const MAX_JOBS: usize = 64;

fn parse_read(args: &[String]) -> Result<ReadArgs, String> {
    let mut parsed = ReadArgs {
        load: LoadArgs::default(),
        urls: Vec::new(),
        urls_file: None,
        jobs: 4,
        budget: None,
        hidden: false,
        expand_navigation: false,
        json: false,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if load_option(arg, &mut rest, &mut parsed.load)? {
            continue;
        }
        match arg.as_str() {
            "-j" | "--jobs" => {
                let given = value_of(arg, "a number of pages", &mut rest)?;
                parsed.jobs = given
                    .parse()
                    .ok()
                    .filter(|jobs| (1..=MAX_JOBS).contains(jobs))
                    .ok_or_else(|| format!("{arg} must be 1 to {MAX_JOBS} pages at a time, not {given:?}"))?;
            }
            "--urls-file" if parsed.urls_file.is_some() => {
                return Err(String::from("--urls-file can be given once"));
            }
            "--urls-file" => parsed.urls_file = Some(value_of(arg, "a file, or - for standard input", &mut rest)?),
            "--budget" => parsed.budget = Some(budget_of(arg, &mut rest)?),
            "--hidden" => parsed.hidden = true,
            "--expand-nav" => parsed.expand_navigation = true,
            "--json" => parsed.json = true,
            // Everything after it is a URL, whatever it looks like.
            "--" => parsed.urls.extend(rest.by_ref().cloned()),
            option if option.starts_with('-') => return Err(format!("unknown read option: {option}")),
            _ => parsed.urls.push(arg.clone()),
        }
    }
    if parsed.urls.is_empty() && parsed.urls_file.is_none() {
        return Err(String::from("read needs a URL, or --urls-file"));
    }
    if parsed.load.wait_for_every_site && !parsed.load.javascript {
        return Err(String::from("--wait-for-every-site needs --javascript"));
    }
    Ok(parsed)
}

fn parse_find(args: &[String]) -> Result<FindArgs, String> {
    let mut parsed = FindArgs {
        load: LoadArgs::default(),
        queries: Vec::new(),
        budget: None,
        region: None,
        static_only: false,
        json: false,
    };
    let mut url = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if load_option(arg, &mut rest, &mut parsed.load)? {
            continue;
        }
        match arg.as_str() {
            "--budget" => parsed.budget = Some(budget_of(arg, &mut rest)?),
            "--region" => parsed.region = Some(value_of(arg, "a reference such as m3", &mut rest)?),
            "--static-only" => parsed.static_only = true,
            "--json" => parsed.json = true,
            option if option.starts_with("--") => return Err(format!("unknown find option: {option}")),
            _ if url.is_none() => url = Some(arg.clone()),
            _ if arg.trim().is_empty() => return Err(String::from("a find query must not be empty")),
            _ => parsed.queries.push(arg.clone()),
        }
    }
    parsed.load.url = url.ok_or_else(|| String::from("find needs a URL and a query"))?;
    if parsed.queries.is_empty() {
        return Err(String::from("find needs at least one query after the URL"));
    }
    if parsed.static_only && parsed.load.javascript {
        return Err(String::from("--static-only and --javascript contradict each other"));
    }
    Ok(parsed)
}

fn parse_extract(args: &[String]) -> Result<ExtractArgs, String> {
    let mut load = LoadArgs::default();
    let mut schema = None;
    let mut json = false;
    let mut url = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if load_option(arg, &mut rest, &mut load)? {
            continue;
        }
        match arg.as_str() {
            "--schema" => schema = Some(value_of(arg, "a JSON schema or @file", &mut rest)?),
            "--json" => json = true,
            option if option.starts_with('-') => return Err(format!("unknown extract option: {option}")),
            _ if url.is_some() => return Err(format!("extract takes one URL; unexpected argument {arg:?}")),
            _ => url = Some(arg.clone()),
        }
    }
    load.url = url.ok_or_else(|| String::from("extract needs a URL"))?;
    let schema = schema.ok_or_else(|| String::from("extract needs --schema"))?;
    Ok(ExtractArgs { load, schema, json })
}

fn parse_mcp(args: &[String]) -> Result<LoadArgs, String> {
    let mut load = LoadArgs::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--javascript" | "--no-stylesheets" | "--wait-for-every-site" => {
                return Err(format!(
                    "{arg} is not an mcp option: the server decides per page (see the open tool's javascript parameter)"
                ))
            }
            option if load_option(option, &mut rest, &mut load)? => {}
            other => return Err(format!("unknown mcp option or argument: {other}")),
        }
    }
    Ok(load)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn snapshot(list: &[&str]) -> Result<SnapshotArgs, String> {
        let mut full = vec!["snapshot"];
        full.extend_from_slice(list);
        match parse(&args(&full))? {
            Command::Snapshot(parsed) => Ok(parsed),
            other => panic!("not a snapshot command: {other:?}"),
        }
    }

    #[test]
    fn parses_the_supported_commands() {
        assert_eq!(parse(&args(&[])), Ok(Command::Help));
        assert_eq!(parse(&args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["-V"])), Ok(Command::Version));
        assert_eq!(parse(&args(&["eval", "1+1"])), Ok(Command::Eval(String::from("1+1"))));
    }

    #[test]
    fn mcp_takes_the_network_options_only() {
        let Ok(Command::Mcp(load)) = parse(&args(&[
            "mcp",
            "--allow-private-network",
            "--user-agent",
            "chrome",
            "--timeout",
            "45",
        ])) else {
            panic!("not an mcp command");
        };
        assert!(load.allow_private_network);
        assert_eq!(load.user_agent.as_deref(), Some("chrome"));
        assert_eq!(load.timeout_seconds, 45);
        assert_eq!(parse(&args(&["mcp"])), Ok(Command::Mcp(LoadArgs::default())));
        assert!(parse(&args(&["mcp", "--javascript"]))
            .unwrap_err()
            .contains("not an mcp option"));
        assert!(parse(&args(&["mcp", "https://example.com"]))
            .unwrap_err()
            .contains("unknown mcp option"));
    }

    #[test]
    fn rejects_everything_else_with_a_reason() {
        assert!(parse(&args(&["eval"])).unwrap_err().contains("needs a script"));
        assert!(parse(&args(&["eval", "1", "2"])).unwrap_err().contains("exactly one"));
        assert!(parse(&args(&["fetch", "https://example.com"]))
            .unwrap_err()
            .contains("unknown command"));
    }

    #[test]
    fn snapshot_defaults_are_level_1_with_the_cost_first_policy() {
        let parsed = snapshot(&["https://example.com/"]).unwrap();
        assert_eq!(parsed.load.url, "https://example.com/");
        assert_eq!(parsed.level, Level::Interactive);
        assert_eq!(
            (parsed.budget, parsed.hidden, parsed.json, parsed.region.as_deref()),
            (None, false, false, None)
        );
        assert_eq!(
            (
                parsed.load.allow_private_network,
                parsed.load.stylesheets,
                parsed.load.timeout_seconds
            ),
            (false, true, 30)
        );
        assert_eq!((parsed.load.proxy, parsed.load.user_agent), (None, None));
        assert_eq!((parsed.links, parsed.expand_navigation), (None, false));
    }

    #[test]
    fn snapshot_options_can_come_in_any_order() {
        let parsed = snapshot(&[
            "--level",
            "2",
            "--budget",
            "1500",
            "https://example.com/",
            "--hidden",
            "--json",
            "--region",
            "m3",
            "--proxy",
            "http://127.0.0.1:8080",
            "--allow-private-network",
            "--no-stylesheets",
            "--timeout",
            "5",
            "--user-agent",
            "probe/1",
            "--javascript",
        ])
        .unwrap();
        assert!(parsed.load.javascript);
        assert_eq!((parsed.level, parsed.budget), (Level::Text, Some(1500)));
        assert!(parsed.hidden && parsed.json && parsed.load.allow_private_network && !parsed.load.stylesheets);
        assert_eq!(parsed.region.as_deref(), Some("m3"));
        assert_eq!(parsed.load.proxy.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(
            (parsed.load.timeout_seconds, parsed.load.user_agent.as_deref()),
            (5, Some("probe/1"))
        );
        assert_eq!(snapshot(&["--level", "0", "x"]).unwrap().level, Level::Landmarks);
        assert!(snapshot(&["x", "--json", "--all-levels"]).unwrap().all_levels);
    }

    #[test]
    fn snapshot_mistakes_are_explained() {
        for (given, expected) in [
            (&[][..], "needs a URL"),
            (&["--level", "2"], "needs a URL"),
            (&["a", "b"], "takes one URL"),
            (&["a", "--level"], "--level needs a level"),
            (&["a", "--level", "3"], "must be 0, 1 or 2"),
            (&["a", "--level", "two"], "must be 0, 1 or 2"),
            (&["a", "--budget", "0"], "at least 1"),
            (&["a", "--budget", "-5"], "must be a number of tokens"),
            (&["a", "--timeout", "0"], "1 to 600 seconds"),
            (&["a", "--timeout", "9999"], "1 to 600 seconds"),
            (&["a", "--frobnicate"], "unknown snapshot option: --frobnicate"),
            (&["a", "--proxy"], "--proxy needs a proxy URL"),
            (&["a", "--all-levels"], "only makes sense with --json"),
        ] {
            let message = snapshot(given).unwrap_err();
            assert!(message.contains(expected), "{given:?}: {message}");
        }
    }

    #[test]
    fn read_takes_urls_and_options_in_any_order() {
        let read = |list: &[&str]| match parse(&args(&[&["read"], list].concat())) {
            Ok(Command::Read(parsed)) => Ok(parsed),
            Ok(other) => panic!("not a read command: {other:?}"),
            Err(message) => Err(message),
        };
        let parsed = read(&["a.test"]).unwrap();
        assert_eq!(
            (parsed.jobs, parsed.urls.as_slice()),
            (4, &[String::from("a.test")][..])
        );
        assert!(!parsed.load.javascript && !parsed.hidden && !parsed.json);
        let parsed = read(&[
            "a.test",
            "-j",
            "8",
            "b.test",
            "--javascript",
            "--json",
            "--budget",
            "500",
            "--urls-file",
            "list.txt",
            "--",
            "-c",
        ])
        .unwrap();
        assert_eq!(parsed.urls, ["a.test", "b.test", "-c"]);
        assert_eq!((parsed.jobs, parsed.budget), (8, Some(500)));
        assert_eq!(parsed.urls_file.as_deref(), Some("list.txt"));
        assert!(parsed.load.javascript && parsed.json);
        for (given, expected) in [
            (&[][..], "read needs a URL"),
            (&["a", "-j", "65"], "1 to 64"),
            (&["a", "--jobs", "two"], "1 to 64"),
            (&["a", "--level", "1"], "unknown read option: --level"),
            (&["a", "--urls-file"], "--urls-file needs a file"),
            (&["--urls-file", "x", "--urls-file", "y"], "can be given once"),
        ] {
            let message = read(given).unwrap_err();
            assert!(message.contains(expected), "{given:?}: {message}");
        }
    }

    #[test]
    fn links_and_navigation_can_be_opened_up() {
        assert_eq!(snapshot(&["x", "--links", "all"]).unwrap().links, Some(None));
        assert_eq!(snapshot(&["x", "--links", "5"]).unwrap().links, Some(Some(5)));
        assert!(snapshot(&["x", "--expand-nav"]).unwrap().expand_navigation);
        assert!(snapshot(&["x", "--links", "few"])
            .unwrap_err()
            .contains("a number or `all`"));
    }

    #[test]
    fn find_takes_a_url_then_queries() {
        let Command::Find(parsed) = parse(&args(&[
            "find",
            "example.com",
            "delivery time",
            "--budget",
            "300",
            "who wrote it",
            "--json",
            "--user-agent",
            "chrome",
        ]))
        .unwrap() else {
            panic!("not a find command");
        };
        assert_eq!(parsed.load.url, "example.com");
        assert_eq!(parsed.queries, ["delivery time", "who wrote it"]);
        assert_eq!((parsed.budget, parsed.json), (Some(300), true));
        assert_eq!(parsed.load.user_agent.as_deref(), Some("chrome"));
        for (given, expected) in [
            (&["find"][..], "needs a URL"),
            (&["find", "example.com"], "at least one query"),
            (&["find", "example.com", " "], "must not be empty"),
            (&["find", "example.com", "q", "--level", "2"], "unknown find option"),
        ] {
            let message = parse(&args(given)).unwrap_err();
            assert!(message.contains(expected), "{given:?}: {message}");
        }
    }

    #[test]
    fn extract_takes_a_url_and_a_schema() {
        let Command::Extract(parsed) =
            parse(&args(&["extract", "example.com", "--schema", "{}", "--timeout", "9"])).unwrap()
        else {
            panic!("not an extract command");
        };
        assert_eq!(
            (parsed.load.url.as_str(), parsed.schema.as_str()),
            ("example.com", "{}")
        );
        assert_eq!((parsed.load.timeout_seconds, parsed.json), (9, false));
        for (given, expected) in [
            (&["extract", "example.com"][..], "needs --schema"),
            (&["extract", "--schema", "{}"], "needs a URL"),
            (&["extract", "a", "b", "--schema", "{}"], "takes one URL"),
            (&["extract", "a", "--schema"], "--schema needs"),
        ] {
            let message = parse(&args(given)).unwrap_err();
            assert!(message.contains(expected), "{given:?}: {message}");
        }
    }
}
