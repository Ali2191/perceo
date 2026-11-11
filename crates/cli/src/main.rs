//! `agent-browser`: the command-line entry point.
//!
//! Two commands do real work: `snapshot` loads a page statically (no page
//! JavaScript yet) and prints what a model should read, and `eval` runs a
//! script in V8. The two are not connected yet, and there are no protocol
//! servers.

use std::process::ExitCode;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod args;
mod snapshot;

use args::{parse, Command, USAGE};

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
        Ok(Command::Snapshot(arguments)) => {
            let outcome = snapshot::run(&arguments);
            // A closed pipe (`| head`) is not worth a panic.
            let _ = std::io::Write::write_all(&mut std::io::stdout().lock(), outcome.stdout.as_bytes());
            if let Some(message) = outcome.stderr {
                eprintln!("agent-browser: {message}");
            }
            if outcome.success {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("agent-browser: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
