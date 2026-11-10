# agent-browser (working name)

A headless browser whose user is an AI model, written in Rust.

Most headless browsers are a human's browser with the window removed. This one
is designed from the cost of an agent task backwards: what the model has to
read, what has to be downloaded, how long the agent waits, and how many
sessions fit in a gigabyte.

**Status: early.** It cannot load a web page yet. What exists is the design, a
measured baseline of the engine we intend to beat, the V8 embedding and the DOM
data structure. See [what works](#what-works-and-what-does-not).

## Goals

Lowest cost per agent task and per page, highest performance, in this order of
priority (the order of what an agent task is billed for):

1. **Tokens.** A three-level page map (landmarks, interactive elements, text)
   with stable element references, server-side find and extraction, and
   per-step diffs, so the model reads a few hundred tokens per step instead of
   thousands.
2. **Bytes.** No images, fonts or media by default; tracker blocking; a shared
   HTTP cache; one download for concurrent identical requests.
3. **Waiting.** The engine knows exactly what a page is waiting for, and
   fast-forwards the page clock through idle timers instead of sleeping.
4. **Memory.** One V8 isolate per agent session (not one process), an arena DOM
   freed in one step, idle sessions hibernated to a replay log.
5. **CPU.** No rendering. Style and layout only for the nodes a snapshot needs.
6. **Hardware.** ARM64 first; shards that can run on spot instances.

And one safety goal: text a human cannot see (hidden prompt injections) is kept
out of what the model reads, and reported.

The full design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## How we will know

The competitor is [Obscura](https://github.com/h4ckf0r0day/obscura) (Rust, V8,
Apache-2.0). We measure against it with **its own benchmark suite**, unmodified,
plus two tracks of our own (cost per page, and tokens and safety for agents),
all on the same machine. Numbers, method and raw data are in
[bench/RESULTS.md](bench/RESULTS.md). Targets are at the top of that file, next
to the baseline they have to beat. No number in this repository is estimated
without being labelled an estimate.

## What works and what does not

| Area | State |
|------|-------|
| Benchmark harness: Obscura's suite on macOS, cost track, tokens track, safety track | **Works.** Baseline recorded for Obscura v0.2.6 and Chrome 157 |
| V8 embedding (`crates/js`): start-up snapshot, one isolate per session, one context per frame, warm pool, script evaluation, heap statistics | **Works**, tested. No DOM bindings, no modules, no event loop, no timers, no resource limits |
| Arena DOM (`crates/dom`): 32-byte nodes, `u32` ids, interned names, insert, move, detach, traversal | **Works**, tested. No namespaces, no attribute or text mutation, no mutation records |
| `agent-browser eval <script>` | **Works.** It is the only thing the CLI does |
| Networking (`crates/net`) | Not started. Empty crate |
| HTML parsing (`crates/html`) | Not started. Empty crate |
| Computed style and layout (`crates/css`, `crates/layout`) | Not started. Empty crates |
| WebIDL binding generator (`crates/webidl-codegen`) | Not started. Empty crate |
| Action Map snapshots, find, extract, diffs, trust layer (`crates/snapshot`) | Designed, with a worked example. Not started. Empty crate |
| Event loop, ready detector, virtual time, replay, hibernation (`crates/runtime`) | Designed. Not started. Empty crate |
| MCP, CDP, WebDriver BiDi | Not started |
| Loading any web page | **Does not work** |
| Linux | CI builds and tests on Linux x86-64; nothing has been benchmarked there |

## Try what exists

Requirements: Rust (stable, installed through rustup) and, for the benchmarks,
Python 3.9 or newer. The first build downloads a prebuilt V8 library (about
40 MB).

```sh
cargo test --workspace                       # all Rust tests
cargo run -p ab-cli -- eval "[1,2,3].map(n => n * n).join(' ')"    # prints: 1 4 9
cargo run --release -p ab-js --example v8_spike -- timing          # isolate, context and snapshot costs
```

Run the baselines (macOS on Apple Silicon; needs about 1 GB of disk and a
network connection; nothing is installed system-wide):

```sh
bench/setup.sh                                               # pinned suite, Obscura, Chrome for Testing, venv
bench/.venv/bin/python -m unittest discover -s bench/tests   # harness tests, offline
bench/.venv/bin/python bench/harness/baseline.py             # Obscura's own suite (hours: 98 live pages x 5)
bench/.venv/bin/python bench/cost/run.py                     # bytes, time-to-ready, memory per page
bench/.venv/bin/python bench/agent/tokens/run.py             # tokens per page, 30 pages
bench/.venv/bin/python bench/agent/safety/run.py             # hidden prompt injections, 20 fixtures
bench/.venv/bin/python bench/v8_spike.py                     # V8 spike, both pointer modes
```

Each script writes `bench/results/<track>-<date>.json`. See
[bench/README.md](bench/README.md) for what each track measures and how.

## Repository layout

```
crates/
  js/               V8 embedding (built)
  dom/              arena DOM (core built)
  net/ html/ css/ layout/ webidl-codegen/ snapshot/ runtime/    empty, documented
  cli/              the agent-browser binary
bench/
  harness/          runs Obscura's suite on this host; shared helpers
  cost/             cost track and its counting proxy
  agent/tokens/     tokens track: 30 pages, 90 questions
  agent/safety/     safety track: 20 fixtures with hidden injections
  timev/            peak-memory helper (GNU `time -v` stand-in for macOS)
  results/          raw results, one JSON file per track and date
  RESULTS.md        the numbers and how to read them
docs/
  ARCHITECTURE.md   the design, with what is built, measured or planned
LESSONS.md          problems hit and their root causes
```

## Licence and credits

Apache-2.0, see [LICENSE](LICENSE). Copyright 2026 the agent-browser authors.

The baselines use [obscura-benchmark](https://github.com/h4ckf0r0day/obscura-benchmark)
(Apache-2.0), fetched at a pinned commit and run unmodified. Obscura's source
was read to understand its design; no code was copied from it. The engine
builds on [rusty_v8](https://github.com/denoland/rusty_v8) (MIT).
