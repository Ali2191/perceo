//! Command-line parsing. Small enough to do by hand, with errors that say
//! what was wrong and no dependency to audit.

use perceo_snapshot::Level;

pub(crate) const USAGE: &str = "\
perceo: a headless browser for AI agents (early development)

Usage:
  perceo snapshot <url> [options]   Load a page and print what a model should read
  perceo eval <script>              Run a script in a fresh V8 context and print its value
  perceo --version                  Print the version and the V8 version
  perceo --help                     Print this help

Snapshot options:
  --level 0|1|2            0 landmarks; 1 landmarks and interactive elements (default); 2 text
  --budget <tokens>        Stop at about this many tokens (estimated) and say what was left out
  --hidden                 Also print text a human would not see, marked, in its own section
  --region <ref>           Only the region or element with this reference (from an earlier snapshot)
  --json                   Print one JSON object: the snapshot, counts, bytes, timings, requests
  --all-levels             With --json: also include the text of all three levels (one fetch)
  --proxy <url>            Send everything through this HTTP proxy (http://[user:pass@]host:port);
                           or set PERCEO_PROXY, which keeps credentials out of the process list
  --allow-private-network  Allow private, loopback and link-local addresses (refused by default)
  --no-stylesheets         Do not fetch external stylesheets (saves bytes; text they hide reads as visible)
  --timeout <seconds>      Give up on the whole load after this long (default 30)
  --user-agent <which>     honest (default: says it is perceo), chrome (Chrome's user agent and the
                           headers Chrome sends with it), or any other string to send as given

Pages are loaded statically: no page JavaScript runs yet, and images, fonts, media and
known trackers are never fetched. See README.md for what works.";

/// What `snapshot` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnapshotArgs {
    pub(crate) url: String,
    pub(crate) level: Level,
    pub(crate) budget: Option<usize>,
    pub(crate) hidden: bool,
    pub(crate) region: Option<String>,
    pub(crate) json: bool,
    pub(crate) all_levels: bool,
    pub(crate) proxy: Option<String>,
    pub(crate) allow_private_network: bool,
    pub(crate) stylesheets: bool,
    pub(crate) timeout_seconds: u64,
    pub(crate) user_agent: Option<String>,
}

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    Version,
    Eval(String),
    Snapshot(SnapshotArgs),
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
        [other, ..] => Err(format!("unknown command or option: {other}")),
    }
}

fn parse_snapshot(args: &[String]) -> Result<SnapshotArgs, String> {
    let mut parsed = SnapshotArgs {
        url: String::new(),
        level: Level::Interactive,
        budget: None,
        hidden: false,
        region: None,
        json: false,
        all_levels: false,
        proxy: None,
        allow_private_network: false,
        stylesheets: true,
        timeout_seconds: 30,
        user_agent: None,
    };
    let mut url = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |what: &str| args.next().cloned().ok_or_else(|| format!("{arg} needs {what}"));
        match arg.as_str() {
            "--level" => {
                let given = value("a level: 0, 1 or 2")?;
                parsed.level = given
                    .parse()
                    .ok()
                    .and_then(Level::from_number)
                    .ok_or_else(|| format!("--level must be 0, 1 or 2, not {given:?}"))?;
            }
            "--budget" => {
                let given = value("a number of tokens")?;
                let tokens: usize = given
                    .parse()
                    .map_err(|_| format!("--budget must be a number of tokens, not {given:?}"))?;
                if tokens == 0 {
                    return Err(String::from("--budget must be at least 1"));
                }
                parsed.budget = Some(tokens);
            }
            "--timeout" => {
                let given = value("a number of seconds")?;
                parsed.timeout_seconds = given
                    .parse()
                    .ok()
                    .filter(|seconds| (1..=600).contains(seconds))
                    .ok_or_else(|| format!("--timeout must be 1 to 600 seconds, not {given:?}"))?;
            }
            "--region" => parsed.region = Some(value("a reference such as m3")?),
            "--proxy" => parsed.proxy = Some(value("a proxy URL")?),
            "--user-agent" => parsed.user_agent = Some(value("honest, chrome or a string")?),
            "--hidden" => parsed.hidden = true,
            "--json" => parsed.json = true,
            "--all-levels" => parsed.all_levels = true,
            "--allow-private-network" => parsed.allow_private_network = true,
            "--no-stylesheets" => parsed.stylesheets = false,
            option if option.starts_with('-') => return Err(format!("unknown snapshot option: {option}")),
            _ if url.is_some() => return Err(format!("snapshot takes one URL; unexpected argument {arg:?}")),
            _ => url = Some(arg.clone()),
        }
    }
    parsed.url = url.ok_or_else(|| String::from("snapshot needs a URL"))?;
    if parsed.all_levels && !parsed.json {
        return Err(String::from("--all-levels only makes sense with --json"));
    }
    Ok(parsed)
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
        assert_eq!(parsed.url, "https://example.com/");
        assert_eq!(parsed.level, Level::Interactive);
        assert_eq!(
            (parsed.budget, parsed.hidden, parsed.json, parsed.region.as_deref()),
            (None, false, false, None)
        );
        assert_eq!(
            (parsed.allow_private_network, parsed.stylesheets, parsed.timeout_seconds),
            (false, true, 30)
        );
        assert_eq!((parsed.proxy, parsed.user_agent), (None, None));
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
        ])
        .unwrap();
        assert_eq!((parsed.level, parsed.budget), (Level::Text, Some(1500)));
        assert!(parsed.hidden && parsed.json && parsed.allow_private_network && !parsed.stylesheets);
        assert_eq!(parsed.region.as_deref(), Some("m3"));
        assert_eq!(parsed.proxy.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(
            (parsed.timeout_seconds, parsed.user_agent.as_deref()),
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
}
