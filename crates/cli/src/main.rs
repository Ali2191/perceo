//! `agent-browser`: the command-line entry point.
//!
//! Today it can do one real thing, which exercises the V8 embedding end to
//! end: evaluate a script and print its value. Page loading, snapshots and the
//! protocol servers are not implemented yet.

use std::process::ExitCode;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "\
agent-browser: a headless browser for AI agents (early development)

Usage:
  agent-browser eval <script>   Run a script in a fresh V8 context and print its value
  agent-browser --version       Print the version and the V8 version
  agent-browser --help          Print this help

Loading pages is not implemented yet. See README.md for what works.";

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Eval(String),
}

/// Parses the arguments after the program name.
fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        [] => Ok(Command::Help),
        [flag] if flag == "--help" || flag == "-h" => Ok(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Ok(Command::Version),
        [command, script] if command == "eval" => Ok(Command::Eval(script.clone())),
        [command] if command == "eval" => Err(String::from("eval needs a script argument")),
        [command, ..] if command == "eval" => Err(String::from("eval takes exactly one script argument")),
        [other, ..] => Err(format!("unknown command or option: {other}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            let pointers = if ab_js::pointer_compression() {
                "compressed"
            } else {
                "full"
            };
            println!(
                "agent-browser {} (V8 {}, {pointers} pointers)",
                env!("CARGO_PKG_VERSION"),
                ab_js::v8_version()
            );
            ExitCode::SUCCESS
        }
        Ok(Command::Eval(script)) => {
            let outcome = ab_js::Session::new(None).and_then(|mut session| {
                let context = session.create_context();
                session.eval(context, &script)
            });
            match outcome {
                Ok(value) => {
                    println!("{value}");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("agent-browser: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(message) => {
            eprintln!("agent-browser: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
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
}
