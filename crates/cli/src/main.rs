//! `perceo`: the command-line entry point.
//!
//! Three commands load a page (statically, or running its scripts with
//! `--javascript`): `snapshot` prints what a model should read, `find`
//! prints only what matches a query, and `extract` fills a JSON schema.
//! `read` prints the text of many pages.
//! `eval` runs a script in a bare V8 context. `mcp` serves the browser to an
//! agent over the Model Context Protocol on stdio.

use std::process::ExitCode;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod args;
mod extract;
mod find;
mod load;
mod mcp;
mod read;
mod snapshot;

use args::{parse, Command, USAGE};

fn main() -> ExitCode {
    // V8 starts on the main thread, before the I/O runtime or the DNS
    // resolver create threads (see `perceo_js::initialize`).
    perceo_js::initialize();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            let pointers = if perceo_js::pointer_compression() {
                "compressed"
            } else {
                "full"
            };
            println!(
                "perceo {} (V8 {}, {pointers} pointers)",
                env!("CARGO_PKG_VERSION"),
                perceo_js::v8_version()
            );
            ExitCode::SUCCESS
        }
        Ok(Command::Eval(script)) => {
            let outcome = perceo_js::Session::new(None).and_then(|mut session| {
                let context = session.create_context();
                session.eval(context, &script)
            });
            match outcome {
                Ok(value) => {
                    println!("{value}");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("perceo: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Ok(Command::Snapshot(arguments)) => finish(snapshot::run(&arguments)),
        Ok(Command::Read(arguments)) => read::run(&arguments),
        Ok(Command::Find(arguments)) => finish(find::run(&arguments)),
        Ok(Command::Extract(arguments)) => finish(extract::run(&arguments)),
        Ok(Command::Mcp(arguments)) => match mcp::run(&arguments) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("perceo mcp: {message}");
                ExitCode::FAILURE
            }
        },
        Err(message) => {
            eprintln!("perceo: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Prints what a page-loading command produced and turns it into an exit code.
fn finish(outcome: load::Outcome) -> ExitCode {
    // A closed pipe (`| head`) is not worth a panic.
    let _ = std::io::Write::write_all(&mut std::io::stdout().lock(), outcome.stdout.as_bytes());
    if let Some(message) = outcome.stderr {
        eprintln!("perceo: {message}");
    }
    if outcome.success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
