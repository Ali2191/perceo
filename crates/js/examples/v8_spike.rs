//! V8 spike: what does an isolate, a context and a snapshot cost?
//!
//! Prints one JSON object with timings (microseconds) or memory (bytes) for the
//! section named on the command line. Each memory section is meant to run in
//! its own process, so that one section's allocations cannot hide in another's
//! numbers; `bench/v8_spike.py` does that and repeats every section.
//!
//! ```text
//! cargo run --release -p perceo-js --example v8_spike -- timing
//! cargo run --release -p perceo-js --example v8_spike -- memory-cold
//! ```
//!
//! The bootstrap script is a stand-in for DOM bindings: it defines 300 classes
//! in inheritance chains with 8 methods and one accessor each (2,400 methods),
//! roughly the number of interfaces the DOM and HTML specifications define. The
//! real generated bindings will differ; these numbers bound the mechanism, not
//! the final product.

use std::hint::black_box;
use std::time::Instant;

use perceo_js::{Session, SessionPool, Snapshot};
use serde::Serialize;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Synthetic bindings: 300 interface-like classes, 2,400 methods, 300 accessors.
const BOOTSTRAP: &str = r"
(() => {
  let parent = Object;
  for (let i = 0; i < 300; i++) {
    const base = i % 10 === 0 ? Object : parent;
    const cls = class extends base {};
    Object.defineProperty(cls, 'name', { value: 'Interface' + i });
    const proto = cls.prototype;
    for (let m = 0; m < 8; m++) {
      Object.defineProperty(proto, 'method' + m, {
        value: function () { return i * 8 + m; },
        writable: true, configurable: true,
      });
    }
    Object.defineProperty(proto, 'attribute', {
      get() { return i; }, set(_) {}, configurable: true,
    });
    globalThis['Interface' + i] = cls;
    parent = cls;
  }
})();
";

/// A page-like script that uses the bootstrap state; its value is checked.
const PROBE: &str = "new Interface299().method7() + new Interface42().attribute";
const PROBE_RESULT: &str = "2441";

const ISOLATE_ITERATIONS: usize = 200;
const CONTEXT_ITERATIONS: usize = 200;
const TOUCH_ITERATIONS: usize = 200_000;
const MEMORY_SESSIONS: usize = 64;
const MEMORY_CONTEXTS: usize = 64;

/// Order statistics of a set of samples.
#[derive(Serialize)]
struct Stats {
    n: usize,
    min: f64,
    median: f64,
    p90: f64,
    max: f64,
}

fn stats(mut samples: Vec<f64>) -> Stats {
    assert!(!samples.is_empty(), "at least one sample");
    samples.sort_by(f64::total_cmp);
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    Stats {
        n: samples.len(),
        min: samples[0],
        median: at(0.5),
        p90: at(0.9),
        max: samples[samples.len() - 1],
    }
}

/// Runs `f` `n` times and returns each run's duration in microseconds.
fn time_each<T>(n: usize, mut f: impl FnMut() -> T) -> Vec<f64> {
    (0..n)
        .map(|_| {
            let start = Instant::now();
            let value = f();
            let micros = start.elapsed().as_secs_f64() * 1e6;
            drop(black_box(value));
            micros
        })
        .collect()
}

fn probe(session: &mut Session, context: perceo_js::ContextId) {
    let value = session
        .eval(context, PROBE)
        .expect("the probe runs in a bootstrapped context");
    assert_eq!(value, PROBE_RESULT, "bootstrap state is present and correct");
}

#[derive(Serialize)]
struct Timing {
    unit: &'static str,
    v8_initialize: f64,
    snapshot_build: f64,
    snapshot_bytes: usize,
    /// `Session::new(None)`: an isolate from V8's built-in snapshot.
    isolate_cold: Stats,
    /// `Session::new(Some(snapshot))`: an isolate from our snapshot.
    isolate_from_snapshot: Stats,
    /// `SessionPool::take()` on a filled pool.
    isolate_from_warm_pool: Stats,
    /// Dropping a session that had one context.
    isolate_drop: Stats,
    /// A new context in a cold isolate (no bootstrap state in it).
    context_plain: Stats,
    /// A new context in a cold isolate plus running the bootstrap script.
    context_plain_plus_bootstrap: Stats,
    /// A new context in a snapshot isolate (bootstrap state deserialized).
    context_from_snapshot: Stats,
    /// Cold: new isolate + context + bootstrap script + probe script.
    ready_cold: Stats,
    /// Snapshot: new isolate + context + probe script.
    ready_from_snapshot: Stats,
    /// Warm pool: take + context + probe script.
    ready_from_warm_pool: Stats,
    /// Running the probe script in a fresh bootstrapped context (compile + run).
    probe_script_first_run: Stats,
    /// Taking and releasing the isolate lock, in nanoseconds.
    lock_round_trip_nanos: Stats,
}

fn timing() -> Timing {
    let start = Instant::now();
    perceo_js::initialize();
    let v8_initialize = start.elapsed().as_secs_f64() * 1e6;

    // Phase 1: sessions from V8's built-in snapshot only. V8 allows one
    // snapshot's sessions per process at a time, so everything "cold" is
    // measured and dropped before our snapshot is built.
    let isolate_cold = time_each(ISOLATE_ITERATIONS, cold_session);
    let ready_cold = time_each(ISOLATE_ITERATIONS, || {
        let mut session = cold_session();
        let context = session.create_context();
        session.eval(context, BOOTSTRAP).expect("bootstrap runs");
        probe(&mut session, context);
        session
    });
    // Contexts are created and destroyed one at a time, so the isolate never
    // holds more than one and the cost of a growing heap is not measured here.
    let mut cold = cold_session();
    let context_plain = time_each(CONTEXT_ITERATIONS, || {
        let context = cold.create_context();
        cold.destroy_context(context).expect("context exists");
    });
    let context_plain_plus_bootstrap = time_each(CONTEXT_ITERATIONS, || {
        let context = cold.create_context();
        cold.eval(context, BOOTSTRAP).expect("bootstrap runs");
        cold.destroy_context(context).expect("context exists");
    });
    drop(cold);

    // Phase 2: our snapshot, built while no session is alive.
    let start = Instant::now();
    let snapshot = Snapshot::build(BOOTSTRAP).expect("the bootstrap script is valid");
    let snapshot_build = start.elapsed().as_secs_f64() * 1e6;
    let snapshot_session = || Session::new(Some(snapshot)).expect("only snapshot sessions are alive");

    let isolate_from_snapshot = time_each(ISOLATE_ITERATIONS, snapshot_session);

    let mut pool = SessionPool::new(Some(snapshot), ISOLATE_ITERATIONS);
    pool.fill().expect("only snapshot sessions are alive");
    // Each taken session is dropped straight away, as in the loops above.
    let isolate_from_warm_pool = time_each(ISOLATE_ITERATIONS, || pool.take().expect("the pool is filled"));

    let mut isolate_drop = Vec::with_capacity(ISOLATE_ITERATIONS);
    for _ in 0..ISOLATE_ITERATIONS {
        let mut session = snapshot_session();
        session.create_context();
        let start = Instant::now();
        drop(session);
        isolate_drop.push(start.elapsed().as_secs_f64() * 1e6);
    }

    let mut warm = snapshot_session();
    let context_from_snapshot = time_each(CONTEXT_ITERATIONS, || {
        let context = warm.create_context();
        warm.destroy_context(context).expect("context exists");
    });
    let mut probe_script_first_run = Vec::with_capacity(CONTEXT_ITERATIONS);
    for _ in 0..CONTEXT_ITERATIONS {
        let context = warm.create_context();
        let start = Instant::now();
        probe(&mut warm, context);
        probe_script_first_run.push(start.elapsed().as_secs_f64() * 1e6);
        warm.destroy_context(context).expect("context exists");
    }
    let lock_round_trip_nanos: Vec<f64> = (0..20)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..TOUCH_ITERATIONS / 20 {
                warm.touch();
            }
            start.elapsed().as_secs_f64() * 1e9 / (TOUCH_ITERATIONS / 20) as f64
        })
        .collect();
    drop(warm);

    let ready_from_snapshot = time_each(ISOLATE_ITERATIONS, || {
        let mut session = snapshot_session();
        let context = session.create_context();
        probe(&mut session, context);
        session
    });
    pool.fill().expect("only snapshot sessions are alive");
    let ready_from_warm_pool = time_each(ISOLATE_ITERATIONS, || {
        let mut session = pool.take().expect("the pool is filled");
        let context = session.create_context();
        probe(&mut session, context);
        session
    });

    Timing {
        unit: "microseconds unless the field name says nanos",
        v8_initialize,
        snapshot_build,
        snapshot_bytes: snapshot.len(),
        isolate_cold: stats(isolate_cold),
        isolate_from_snapshot: stats(isolate_from_snapshot),
        isolate_from_warm_pool: stats(isolate_from_warm_pool),
        isolate_drop: stats(isolate_drop),
        context_plain: stats(context_plain),
        context_plain_plus_bootstrap: stats(context_plain_plus_bootstrap),
        context_from_snapshot: stats(context_from_snapshot),
        ready_cold: stats(ready_cold),
        ready_from_snapshot: stats(ready_from_snapshot),
        ready_from_warm_pool: stats(ready_from_warm_pool),
        probe_script_first_run: stats(probe_script_first_run),
        lock_round_trip_nanos: stats(lock_round_trip_nanos),
    }
}

/// A session from V8's built-in snapshot; valid while no snapshot session is alive.
fn cold_session() -> Session {
    Session::new(None).expect("only cold sessions are alive")
}

/// Memory of this process as the operating system accounts for it.
#[derive(Clone, Copy)]
struct ProcessMemory {
    /// Memory charged to this process alone (macOS physical footprint; RSS elsewhere).
    footprint: u64,
    /// Resident set size.
    resident: u64,
}

#[cfg(target_os = "macos")]
fn process_memory() -> ProcessMemory {
    // SAFETY: `rusage_info_v2` is a plain C struct of integers, so all-zero is valid.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid, writable `rusage_info_v2`, which is the buffer
    // type `proc_pid_rusage` expects for flavor RUSAGE_INFO_V2; the pid is ours.
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            std::ptr::from_mut(&mut info).cast(),
        )
    };
    assert_eq!(status, 0, "proc_pid_rusage works on the calling process");
    ProcessMemory {
        footprint: info.ri_phys_footprint,
        resident: info.ri_resident_size,
    }
}

#[cfg(not(target_os = "macos"))]
fn process_memory() -> ProcessMemory {
    // /proc/self/statm: size resident shared ... in pages.
    let statm = std::fs::read_to_string("/proc/self/statm").expect("procfs is mounted");
    let pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .and_then(|field| field.parse().ok())
        .expect("statm has a resident field");
    // SAFETY: sysconf has no preconditions.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let resident = pages * u64::try_from(page_size).expect("page size is positive");
    ProcessMemory {
        footprint: resident,
        resident,
    }
}

#[derive(Serialize)]
struct HeapBytes {
    used_heap: usize,
    total_heap: usize,
    total_physical: usize,
    malloced: usize,
    external: usize,
}

fn heap_bytes(session: &mut Session) -> HeapBytes {
    let stats = session.heap_stats();
    HeapBytes {
        used_heap: stats.used_heap_bytes,
        total_heap: stats.total_heap_bytes,
        total_physical: stats.total_physical_bytes,
        malloced: stats.malloced_bytes,
        external: stats.external_bytes,
    }
}

#[derive(Serialize)]
struct MemoryReport {
    unit: &'static str,
    what: &'static str,
    count: usize,
    /// Process memory before anything in this section was created.
    process_footprint_before: u64,
    /// Growth of the process footprint divided by `count`.
    footprint_per_item: u64,
    /// Growth of the process RSS divided by `count`.
    resident_per_item: u64,
    /// V8's own accounting for the first item, right after creation.
    v8_heap_first_item: HeapBytes,
    /// Footprint per item after asking every isolate to collect garbage and trim.
    footprint_per_item_after_gc: u64,
}

/// Creates `MEMORY_SESSIONS` ready sessions (one bootstrapped context each)
/// and reports what one of them costs.
fn memory_sessions(from_snapshot: bool) -> MemoryReport {
    perceo_js::initialize();
    let snapshot = from_snapshot.then(|| Snapshot::build(BOOTSTRAP).expect("valid bootstrap"));
    // One throw-away session first: V8 allocates process-wide tables on first use.
    drop(make_ready_session(snapshot));

    let before = process_memory();
    let mut sessions: Vec<Session> = (0..MEMORY_SESSIONS).map(|_| make_ready_session(snapshot)).collect();
    let after = process_memory();
    let v8_heap_first_item = heap_bytes(&mut sessions[0]);
    for session in &mut sessions {
        session.collect_garbage();
    }
    let after_gc = process_memory();
    let count = MEMORY_SESSIONS as u64;
    MemoryReport {
        unit: "bytes",
        what: if from_snapshot {
            "session from our snapshot with one context (bootstrap state deserialized)"
        } else {
            "cold session with one context that ran the bootstrap script"
        },
        count: MEMORY_SESSIONS,
        process_footprint_before: before.footprint,
        footprint_per_item: after.footprint.saturating_sub(before.footprint) / count,
        resident_per_item: after.resident.saturating_sub(before.resident) / count,
        v8_heap_first_item,
        footprint_per_item_after_gc: after_gc.footprint.saturating_sub(before.footprint) / count,
    }
}

fn make_ready_session(snapshot: Option<Snapshot>) -> Session {
    let mut session = Session::new(snapshot).expect("all sessions of a section use one snapshot");
    let context = session.create_context();
    if snapshot.is_none() {
        session.eval(context, BOOTSTRAP).expect("bootstrap runs");
    }
    probe(&mut session, context);
    session
}

/// Adds `MEMORY_CONTEXTS` contexts to one snapshot session and reports what one costs.
fn memory_contexts() -> MemoryReport {
    perceo_js::initialize();
    let snapshot = Snapshot::build(BOOTSTRAP).expect("valid bootstrap");
    let mut session = Session::new(Some(snapshot)).expect("no other session is alive");
    let first = session.create_context();
    probe(&mut session, first);

    let before = process_memory();
    for _ in 0..MEMORY_CONTEXTS {
        let context = session.create_context();
        probe(&mut session, context);
    }
    let after = process_memory();
    let v8_heap_first_item = heap_bytes(&mut session);
    session.collect_garbage();
    let after_gc = process_memory();
    let count = MEMORY_CONTEXTS as u64;
    MemoryReport {
        unit: "bytes",
        what: "additional context in a snapshot session (v8_heap_first_item is the whole isolate with all contexts)",
        count: MEMORY_CONTEXTS,
        process_footprint_before: before.footprint,
        footprint_per_item: after.footprint.saturating_sub(before.footprint) / count,
        resident_per_item: after.resident.saturating_sub(before.resident) / count,
        v8_heap_first_item,
        footprint_per_item_after_gc: after_gc.footprint.saturating_sub(before.footprint) / count,
    }
}

#[derive(Serialize)]
struct Report<T: Serialize> {
    section: String,
    v8_version: &'static str,
    pointer_compression: bool,
    result: T,
}

fn print_report<T: Serialize>(section: &str, result: T) {
    let report = Report {
        section: section.to_owned(),
        v8_version: perceo_js::v8_version(),
        pointer_compression: perceo_js::pointer_compression(),
        result,
    };
    println!("{}", serde_json::to_string_pretty(&report).expect("reports serialize"));
}

fn main() -> std::process::ExitCode {
    let section = std::env::args().nth(1).unwrap_or_default();
    match section.as_str() {
        "timing" => print_report(&section, timing()),
        "memory-cold" => print_report(&section, memory_sessions(false)),
        "memory-snapshot" => print_report(&section, memory_sessions(true)),
        "memory-contexts" => print_report(&section, memory_contexts()),
        _ => {
            eprintln!("usage: v8_spike <timing | memory-cold | memory-snapshot | memory-contexts>");
            return std::process::ExitCode::from(2);
        }
    }
    std::process::ExitCode::SUCCESS
}
