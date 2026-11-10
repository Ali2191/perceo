//! `timev`: a stand-in for GNU `time -v` on hosts that do not ship it.
//!
//! Obscura's benchmark suite reads peak memory from GNU time's
//! `Maximum resident set size (kbytes): N` line. macOS ships BSD `time`, which
//! has no `-v`. This program runs a command, waits for it with `wait4(2)` and
//! prints that one line in GNU time's format, so the suite's parser works
//! unchanged. The kernel reports `ru_maxrss` in bytes on macOS and in
//! kilobytes on Linux; both are normalised to kilobytes here.
//!
//! Usage: `timev [-v] <command> [args...]`
//!
//! Exit status follows GNU time: the command's own status, 128 + signal if it
//! was killed, 127 if it was not found and 126 if it could not be run.

use std::io::{self, Write};
use std::process::{Command, ExitCode};

/// Peak resident set size in kilobytes from the kernel's `ru_maxrss` value.
fn max_rss_kbytes(ru_maxrss: libc::c_long) -> libc::c_long {
    if cfg!(target_os = "macos") {
        ru_maxrss / 1024
    } else {
        ru_maxrss
    }
}

/// Maps a `wait4` status word to the exit code GNU time would return.
fn exit_code_from_status(status: libc::c_int) -> u8 {
    if libc::WIFEXITED(status) {
        // WEXITSTATUS is already masked to 0..=255.
        u8::try_from(libc::WEXITSTATUS(status)).unwrap_or(u8::MAX)
    } else if libc::WIFSIGNALED(status) {
        u8::try_from(128 + libc::WTERMSIG(status)).unwrap_or(u8::MAX)
    } else {
        1
    }
}

/// Waits for `pid` and returns its status word and resource usage.
fn wait_for(pid: libc::pid_t) -> io::Result<(libc::c_int, libc::rusage)> {
    let mut status: libc::c_int = 0;
    // SAFETY: `rusage` is a plain C struct of integers; all-zero is a valid value.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: `status` and `usage` are valid, writable and live for the call;
        // `pid` is a child of this process that has not been reaped yet.
        let reaped = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
        if reaped == pid {
            return Ok((status, usage));
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

/// Why a command could not be measured.
#[derive(Debug)]
enum RunError {
    /// The command could not be started.
    Spawn(io::Error),
    /// The command started but could not be waited for.
    Wait(io::Error),
}

/// Starts `command` and waits for it; returns its status word and resource usage.
#[allow(
    clippy::zombie_processes,
    reason = "the child is reaped by wait4 in wait_for, which std cannot see"
)]
fn run_and_reap(command: &mut Command) -> Result<(libc::c_int, libc::rusage), RunError> {
    let child = command.spawn().map_err(RunError::Spawn)?;
    let pid = libc::pid_t::try_from(child.id())
        .map_err(|_| RunError::Wait(io::Error::other("child pid does not fit pid_t")))?;
    // `child` is never waited through std, so wait4 is the only reaper.
    wait_for(pid).map_err(RunError::Wait)
}

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "-v") {
        args.remove(0);
    }
    let Some((program, rest)) = args.split_first() else {
        eprintln!("usage: timev [-v] <command> [args...]");
        return ExitCode::from(2);
    };

    let (status, usage) = match run_and_reap(Command::new(program).args(rest)) {
        Ok(result) => result,
        Err(RunError::Spawn(err)) => {
            eprintln!("timev: cannot run {}: {err}", program.to_string_lossy());
            let code = if err.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            };
            return ExitCode::from(code);
        }
        Err(RunError::Wait(err)) => {
            eprintln!("timev: wait4 failed: {err}");
            return ExitCode::from(1);
        }
    };

    let kbytes = max_rss_kbytes(usage.ru_maxrss);
    // A closed stderr must not change the exit status of the measured command.
    let _ = writeln!(io::stderr(), "\tMaximum resident set size (kbytes): {kbytes}");
    ExitCode::from(exit_code_from_status(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_is_reported_in_kilobytes() {
        let kernel_value = 64 * 1024 * 1024;
        if cfg!(target_os = "macos") {
            assert_eq!(max_rss_kbytes(kernel_value), 64 * 1024);
        } else {
            assert_eq!(max_rss_kbytes(kernel_value), kernel_value);
        }
    }

    #[test]
    fn waits_for_a_real_child_and_reports_its_exit_code_and_memory() {
        let (status, usage) = run_and_reap(Command::new("sh").args(["-c", "exit 7"])).expect("sh runs");
        assert_eq!(exit_code_from_status(status), 7);
        assert!(max_rss_kbytes(usage.ru_maxrss) > 0, "a shell uses memory");
    }

    #[test]
    fn a_signalled_child_maps_to_128_plus_signal() {
        let (status, _) = run_and_reap(Command::new("sh").args(["-c", "kill -TERM $$"])).expect("sh runs");
        assert_eq!(exit_code_from_status(status), 128 + 15);
    }

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        assert!(matches!(
            run_and_reap(&mut Command::new("/nonexistent/program")),
            Err(RunError::Spawn(_))
        ));
    }
}
