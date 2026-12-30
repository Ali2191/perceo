//! `perceo read [-j N] <url>...`: the text of many pages in one run.
//!
//! Each page is read by a process of its own: this program again, as
//! `perceo snapshot <url> --level 2`. So a page reads exactly as it does
//! alone (what is hidden, what is fetched, which reading is used), pages share
//! no cookies, and one that crashes the engine, runs it out of memory or never
//! returns costs that page only: the release build aborts on a panic, and
//! V8 ends its process when a page exhausts the heap, so threads could not
//! promise that.
//!
//! The pages are printed in the order given, each as soon as those before it
//! are done, after a line no page text can imitate (see [`defuse`]).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::args::{LoadArgs, ReadArgs};
use crate::load::{client_config, parse_url, PROXY_VARIABLE};

/// What starts the line before each page. Never at the start of a line of page text.
const SEPARATOR: &str = "=====";

/// How long after its own time limit a page's process is stopped: the limit
/// ends the load, not work that never gives way to it.
const GRACE: Duration = Duration::from_secs(10);

/// What one page came to.
struct Reading {
    /// The page's text, or its report with `--json`; or why there is none.
    result: Result<String, String>,
    /// With `--json`, the report of a load that failed: what was asked for before it did.
    failed_report: Option<Value>,
    /// What a single read says on stderr: an error status, which reading was used.
    notes: Vec<String>,
}

/// Runs the command to completion, printing as it goes.
pub(crate) fn run(args: &ReadArgs) -> ExitCode {
    let ready = client_config(&args.load).and_then(|_| {
        urls(args).and_then(|urls| {
            std::env::current_exe()
                .map(|program| (urls, program))
                .map_err(|err| format!("cannot find this program to start it again: {err}"))
        })
    });
    let (urls, program) = match ready {
        Ok(ready) => ready,
        Err(message) => {
            eprintln!("perceo: {message}");
            return ExitCode::from(2);
        }
    };
    let next = AtomicUsize::new(0);
    let (send, finished) = mpsc::channel();
    let failed = std::thread::scope(|scope| {
        for _ in 0..args.jobs.min(urls.len()) {
            let send = send.clone();
            let (next, urls, program) = (&next, &urls, &program);
            scope.spawn(move || loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(url) = urls.get(index) else { return };
                let reading = read_page(program, url, args);
                if send.send((index, reading)).is_err() {
                    return;
                }
            });
        }
        drop(send);
        let printed = print_in_order(finished, &urls, args.json);
        if printed.is_none() {
            // Nobody reads the output any more: start no further page.
            next.store(urls.len(), Ordering::Relaxed);
        }
        printed
    });
    match failed {
        Some(0) => ExitCode::SUCCESS,
        Some(failed) => {
            eprintln!(
                "perceo: read {} of {} pages; {failed} failed",
                urls.len() - failed,
                urls.len()
            );
            ExitCode::FAILURE
        }
        None => ExitCode::FAILURE,
    }
}

/// Every URL asked for: those on the command line, then those of the file.
fn urls(args: &ReadArgs) -> Result<Vec<String>, String> {
    let mut urls = args.urls.clone();
    if let Some(file) = &args.urls_file {
        let mut list = String::new();
        let read = if file == "-" {
            std::io::stdin().read_to_string(&mut list)
        } else {
            std::fs::File::open(file).and_then(|mut file| file.read_to_string(&mut list))
        };
        read.map_err(|err| format!("cannot read {file}: {err}"))?;
        let before = urls.len();
        urls.extend(listed(&list));
        if urls.len() == before {
            return Err(format!("no URL in {file}"));
        }
    }
    Ok(urls)
}

/// One URL per line; blank lines and lines that start with `#` are skipped.
fn listed(list: &str) -> impl Iterator<Item = String> + '_ {
    list.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

/// Prints each page when all before it are printed. Returns how many failed,
/// or `None` if the output was closed.
fn print_in_order(finished: mpsc::Receiver<(usize, Reading)>, urls: &[String], json: bool) -> Option<usize> {
    let mut waiting = BTreeMap::new();
    let (mut printed, mut failed) = (0, 0);
    for (index, reading) in finished {
        waiting.insert(index, reading);
        while let Some(reading) = waiting.remove(&printed) {
            failed += usize::from(reading.result.is_err());
            let block = if json {
                json_line(printed, &urls[printed], reading)
            } else {
                text_block(printed, urls, &reading)
            };
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(block.as_bytes()).and_then(|()| stdout.flush()).ok()?;
            printed += 1;
        }
    }
    Some(failed)
}

fn text_block(index: usize, urls: &[String], reading: &Reading) -> String {
    let mut block = String::new();
    if index > 0 {
        block.push('\n');
    }
    let (outcome, body) = match &reading.result {
        Ok(text) => ("", text),
        Err(message) => (" failed", message),
    };
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (page, all, url) = (index + 1, urls.len(), one_line(&urls[index]));
    block.push_str(&format!("{SEPARATOR} page {page} of {all}{outcome}: {url}\n"));
    for note in &reading.notes {
        block.push_str(&format!("note: {}\n", one_line(note)));
    }
    block.push_str(&defuse(body));
    if !block.ends_with('\n') {
        block.push('\n');
    }
    block
}

fn json_line(index: usize, url: &str, reading: Reading) -> String {
    let mut report = reading
        .result
        .and_then(|report| parse_report(&report).ok_or_else(|| String::from("reading it gave no report")))
        .unwrap_or_else(|message| {
            reading
                .failed_report
                .unwrap_or_else(|| json!({ "requested_url": url, "error": message }))
        });
    report["index"] = json!(index + 1);
    format!("{report}\n")
}

fn parse_report(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok().filter(Value::is_object)
}

/// `text` with every line that would look like the line between two pages
/// spread out (`= = = = =`), so that a page cannot make the reader believe
/// that part of its text is another page. Counts as a new line whatever some
/// reader may take for one, and looks behind spaces and invisible characters.
fn defuse(text: &str) -> String {
    let breaks = |c: char| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    let blank = |c: char| {
        !breaks(c)
            && (c.is_whitespace()
                || c.is_control()
                || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
    };
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive(breaks) {
        let start = line.trim_start_matches(blank);
        match start.strip_prefix(SEPARATOR) {
            Some(rest) => {
                out.push_str(&line[..line.len() - start.len()]);
                out.push_str("= = = = =");
                out.push_str(rest);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// Reads one page in a process of its own.
fn read_page(program: &std::path::Path, given: &str, args: &ReadArgs) -> Reading {
    let failed = |message: String| Reading {
        result: Err(message),
        failed_report: None,
        notes: Vec::new(),
    };
    // The address as the engine writes it: it starts with http, so a line of
    // a file can never be taken for an option.
    let url = match parse_url(given) {
        Ok(url) => url,
        Err(message) => return failed(message),
    };
    let mut command = Command::new(program);
    command.args(["snapshot", url.as_str(), "--level", "2"]);
    command.args(load_options(&args.load));
    if let Some(budget) = args.budget {
        command.args(["--budget", &budget.to_string()]);
    }
    for (wanted, option) in [
        (args.hidden, "--hidden"),
        (args.expand_navigation, "--expand-nav"),
        (args.json, "--json"),
    ] {
        if wanted {
            command.arg(option);
        }
    }
    if let Some(proxy) = &args.load.proxy {
        // Not on the command line, which other users can see.
        command.env(PROXY_VARIABLE, proxy);
    }
    let limit = Duration::from_secs(args.load.timeout_seconds) + GRACE;
    let ended = match run_within(command, limit) {
        Ok(ended) => ended,
        Err(message) => return failed(message),
    };
    let messages = || {
        ended
            .stderr
            .lines()
            .map(|line| line.strip_prefix("perceo: ").unwrap_or(line).to_owned())
            .filter(|line| !line.trim().is_empty())
    };
    match ended.status {
        Some(status) if status.success() => Reading {
            result: Ok(ended.stdout),
            failed_report: None,
            notes: messages()
                .map(|line| {
                    let line = line.strip_prefix("warning: ").unwrap_or(&line);
                    line.strip_prefix("note: ").unwrap_or(line).to_owned()
                })
                .collect(),
        },
        // The command's own failure: the reason on stderr and, with --json, a report that says more.
        Some(status) if status.code() == Some(1) => {
            let message = messages().collect::<Vec<_>>().join("; ");
            Reading {
                result: Err(if message.is_empty() {
                    how_it_ended(status)
                } else {
                    message
                }),
                failed_report: parse_report(&ended.stdout).filter(|report| report.get("error").is_some()),
                notes: Vec::new(),
            }
        }
        Some(status) => failed(how_it_ended(status)),
        None => failed(format!(
            "the page did not load within {} s, and reading it was stopped",
            args.load.timeout_seconds
        )),
    }
}

/// `args` as the options that ask for the same. Not the proxy, whose address may hold a password.
fn load_options(args: &LoadArgs) -> Vec<String> {
    let mut options = vec![String::from("--timeout"), args.timeout_seconds.to_string()];
    if let Some(user_agent) = &args.user_agent {
        options.extend([String::from("--user-agent"), user_agent.clone()]);
    }
    for (wanted, option) in [
        (args.allow_private_network, "--allow-private-network"),
        (!args.stylesheets, "--no-stylesheets"),
        (args.javascript, "--javascript"),
        (args.wait_for_every_site, "--wait-for-every-site"),
    ] {
        if wanted {
            options.push(option.to_owned());
        }
    }
    options
}

/// A process that has ended, or was stopped at the limit (`status` is `None`).
struct Ended {
    status: Option<ExitStatus>,
    stdout: String,
    stderr: String,
}

fn run_within(mut command: Command, limit: Duration) -> Result<Ended, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("cannot start a process to read it: {err}"))?;
    let (send, done) = mpsc::channel();
    let collect = |pipe: Option<Box<dyn Read + Send>>, which: usize| {
        let send = send.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = send.send((which, String::from_utf8_lossy(&bytes).into_owned()));
        });
    };
    collect(child.stdout.take().map(|pipe| Box::new(pipe) as _), 0);
    collect(child.stderr.take().map(|pipe| Box::new(pipe) as _), 1);
    drop(send);
    // The pipes close when the process ends.
    let deadline = std::time::Instant::now() + limit;
    let mut output = [String::new(), String::new()];
    let mut stopped = false;
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match done.recv_timeout(left) {
            Ok((which, text)) => output[which] = text,
            Err(_) => {
                stopped = true;
                let _ = child.kill();
                break;
            }
        }
    }
    let status = child.wait().map_err(|err| format!("reading it failed: {err}"))?;
    let [stdout, stderr] = output;
    Ok(Ended {
        status: (!stopped).then_some(status),
        stdout,
        stderr,
    })
}

/// For a process that ended in a way the program never chooses: a crash.
fn how_it_ended(status: ExitStatus) -> String {
    format!("reading it ended unexpectedly ({status}); the other pages are not affected")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_list_is_one_url_per_line() {
        let list = "\u{feff}https://a.test/\r\n\n  b.test/x  \n# no\n#https://c.test\nhttps://d.test/#part\n";
        assert_eq!(
            listed(list).collect::<Vec<_>>(),
            ["https://a.test/", "b.test/x", "https://d.test/#part"]
        );
        assert_eq!(listed("\n# only notes\n").count(), 0);
    }

    #[test]
    fn page_text_never_looks_like_the_line_between_pages() {
        for (given, expected) in [
            ("a\n===== page 2", "a\n= = = = = page 2"),
            ("=======", "= = = = ==="),
            ("  \u{200b}===== x", "  \u{200b}= = = = = x"),
            ("a\r===== x", "a\r= = = = = x"),
            ("a\u{2028}===== x\n", "a\u{2028}= = = = = x\n"),
            ("a ===== b\n====\n", "a ===== b\n====\n"),
            ("", ""),
        ] {
            assert_eq!(defuse(given), expected, "{given:?}");
        }
    }

    #[test]
    fn a_process_that_crashes_or_hangs_is_reported_and_left_behind() {
        let ended = run_within(shell("echo out; echo err >&2; exit 3"), Duration::from_secs(10)).unwrap();
        assert_eq!((ended.stdout.as_str(), ended.stderr.as_str()), ("out\n", "err\n"));
        assert_eq!(ended.status.unwrap().code(), Some(3));

        let crashed = run_within(shell("kill -ABRT $$"), Duration::from_secs(10)).unwrap();
        let message = how_it_ended(crashed.status.expect("it ended by itself"));
        assert!(message.contains("signal"), "{message}");

        let started = std::time::Instant::now();
        let hung = run_within(shell("exec sleep 30"), Duration::from_millis(200)).unwrap();
        assert!(hung.status.is_none());
        assert!(started.elapsed() < Duration::from_secs(5));

        // More output than a pipe holds, on both, does not block.
        let much = run_within(
            shell("head -c 300000 /dev/zero | tr '\\0' x; head -c 300000 /dev/zero | tr '\\0' y >&2"),
            Duration::from_secs(20),
        )
        .unwrap();
        assert_eq!((much.stdout.len(), much.stderr.len()), (300_000, 300_000));
    }

    #[test]
    fn a_page_is_asked_for_with_the_options_given() {
        let mut args = LoadArgs::default();
        assert_eq!(load_options(&args), ["--timeout", "30"]);
        args.user_agent = Some(String::from("chrome"));
        args.stylesheets = false;
        args.javascript = true;
        args.wait_for_every_site = true;
        args.allow_private_network = true;
        args.proxy = Some(String::from("http://user:secret@127.0.0.1:1"));
        args.timeout_seconds = 5;
        assert_eq!(
            load_options(&args),
            [
                "--timeout",
                "5",
                "--user-agent",
                "chrome",
                "--allow-private-network",
                "--no-stylesheets",
                "--javascript",
                "--wait-for-every-site"
            ],
            "and never the proxy"
        );
    }
}
