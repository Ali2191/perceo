# Perceo

A headless browser whose user is an AI model, written in Rust.

Most headless browsers are a human's browser with the window removed. This one
is designed from the cost of an agent task backwards: what the model has to
read, what has to be downloaded, how long the agent waits, and how many
sessions fit in a gigabyte.

**Status: early.** It loads real pages: it fetches a page, parses it, works
out which text a human would see, and prints a compact map of the page for a
model. With `--javascript` it also **runs the page's scripts** first (classic
scripts, ES modules, `fetch`, timers on a virtual clock), so pages that build
their content in the browser can be read; without it, a page loads as its
server sent it. JavaScript is off by default while its compatibility is
measured. `perceo mcp` serves it to an AI agent over the Model Context
Protocol: open, snapshot, find, extract, click, fill and close, reading each
page statically first and with its scripts only when an answer is missing.
See [what works](#what-works-and-what-does-not).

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

### Latest: references, `find` and tasks (2026-12-16)

Static reading, 5 passes, same run as Obscura and Moli
([RESULTS.md](bench/RESULTS.md), section 14):

- The same element keeps its reference after a reload in 99.91% of cases
  (target 99%: **met**; Obscura 87.7%). The check is partly true by construction;
  the independent figure is 1 of 5,966 references naming another element.
- `find` answers a question with 634 tokens (median) on pages it was not tuned
  on (target 1,500: **met**), with the answer present 90.2% of the time (target
  94%: **not met**). It costs 40% less than the day before and found one
  answer fewer.
- 25 of 30 scripted tasks done at 788 tokens each (median); Obscura 23 at 1,632.

### With page JavaScript (2026-12-14)

Same method, same run as Obscura, 5 passes ([RESULTS.md](bench/RESULTS.md),
section 11): per question 1,046 tokens at 88.4% answers present (Obscura's
full snapshot: 4,874 at 96.5%); real-world pages rendered 72 of 98 by the
strict rule (Obscura 89); on the pages both rendered, 0.79 vs 0.97 MB, 5.4 vs
5.4 s, 47 vs 75 MB. The answer rate, the render count and the time target are
**not met**.

### First measurements (2026-11-11, static load, no page JavaScript)

Same machine, same run, 5 passes, against Obscura v0.2.6. The engine does not
run page scripts yet, so these are numbers for reading static pages only.

| | Ours | Obscura | Target |
|---|------|---------|--------|
| Hidden injections kept from the model (20 fixtures, our own) | **20 of 20**, all reported | 3 to 8 of 20, none reported | 20 of 20: met |
| Tokens to read a page (median of 29 pages), answers present | 1,792 at 91.7% | 4,486 at 94.0% | ≤ 1,500 at ≥ 94%: **not met** |
| Real-world pages rendered, of 98 | 67 (strict rule) to 91 (the suite's rule) | 85 | ≥ 91: **not met** |
| Bytes per page (median, the 68 pages both rendered) | 0.11 MB | 1.02 MB | ≤ 0.6 MB: met, static only |
| Time to snapshot, cold (same pages) | 2.28 s | 6.05 s | ≤ 2.5 s: met, static only |
| Peak memory per page (same pages) | 6.8 MB | 65.5 MB | |

The answer rate and the render count miss mainly for one reason: pages that are
empty until their scripts run (9 more pages refused our user agent, which says
what we are). The token count misses because level 2 is a page's
whole text; find and extract, which would cut it, are not built. The cost
figures compare a static load with a browser that ran the page, and will rise
when JavaScript is connected. Details and caveats:
[bench/RESULTS.md](bench/RESULTS.md), section 9.

## What works and what does not

| Area | State |
|------|-------|
| `perceo snapshot <url> --level 0\|1\|2` | **Works**; with `--javascript` also for many pages that build their content with scripts (see below). Level 0: regions; level 1: interactive elements with stable references; level 2: readable text. `--budget`, `--hidden`, `--region`, `--json`, `--proxy` |
| Networking (`crates/net`) | **Works**, tested. hyper 1.x, HTTP/1.1 and HTTP/2, rustls with aws-lc-rs, gzip/deflate/br/zstd, redirects, a basic cookie jar, cached DNS, pooled connections, HTTP proxy, byte counting at the socket. Images, fonts, media and known trackers are never fetched; private addresses are refused. No HTTP cache, no single-flight, no HTTP/3. Page loads use `GET`; page scripts may send any method |
| HTML parsing (`crates/html`) | **Works**, tested. html5ever into the arena, encoding sniffing, a depth cap and a work budget against hostile markup. Parsed whole, not streamed |
| Arena DOM (`crates/dom`) | **Works**, tested. 32-byte nodes, `u32` ids, interned names, namespaces. Scripts' writes: attributes, text, inserting and moving nodes, fragments, clones, `innerHTML` (html5ever's fragment parser). No mutation records |
| Selectors and visibility (`crates/css`) | **Works**, tested. Servo's `selectors` and `cssparser`; a small cascade over the properties that hide text, from `<style>`, `style` attributes and fetched stylesheets. **No layout**: it recognises the hiding idioms and stays silent where it would need geometry. Stylo and Taffy replace it later, behind the same trait |
| Action Map snapshots (`crates/snapshot`) | **Works**, tested: levels 0 to 2, token budget, hidden text reported by reason; `perceo find` (only what matches a question; the page is read again with its scripts when nothing matches) and `perceo extract` (a JSON schema filled from text and attributes). Per-step diffs are designed, not built |
| Trust layer | **Works for the static case**: 20 of 20 hidden-injection fixtures kept out of every level and reported. See the limits above (no layout) |
| V8 embedding (`crates/js`): start-up snapshot, one isolate per session, one context per frame, warm pool | **Works**, tested |
| Page JavaScript (`--javascript`): DOM bindings generated from the WebIDL, classic scripts, ES modules, import maps and `import()`, streams, `fetch` and `XMLHttpRequest` (any method; the headers scripts may not set are dropped), events, timers, storage in memory, history | **Works**, tested, off by default. Partial: no layout (every box is empty), MutationObserver delivers no records, Web Workers and WebSockets do not run, no Shadow DOM rendering, no IndexedDB; element ids are global variables, names of forms and images are not. Some pages still read worse with scripts than without (bench/RESULTS.md) |
| Event loop, ready detector, virtual time (`crates/runtime`) | **Works**: the clock jumps over idle timers; ready when nothing the page waits for is in flight and timers have gone quiet; 8 s wall budget with a watchdog for scripts that never return. Not built: freezing the clock between agent actions, real-time mode |
| `perceo eval <script>` | **Works** |
| Benchmark harness: Obscura's suite on macOS, cost, tokens and safety tracks | **Works.** Baseline recorded for Obscura v0.2.6 and Chrome 157; our engine measured in the cost, tokens and safety tracks |
| WebIDL binding generator (`crates/webidl-codegen`) | **Works**, tested: weedle2 over ten vendored IDL files, a manifest of what is implemented, reflected attributes with no hand-written code, no `unsafe` in its output |
| Layout (`crates/layout`) | Not started. Empty crate |
| MCP server (`perceo mcp`, `crates/mcp`) | **Works**, tested (stdio, rmcp 3.14). Tools: `open`, `snapshot` (level 0/1/2, region, budget, hidden), `find`, `extract`, `click` and `fill` by reference, `close`; up to 4 pages, one cookie jar. The last line of every answer is what it costs to read, counted with cl100k_base (`tokens 182 (cl100k)`). Static first; scripts run when `find` matches nothing, `extract` leaves a field empty, a click needs them, or the page is an empty shell; the fallback rule (keep at least half the static words, no uncaught errors with lost text) decides which reading the agent gets. Links, GET and POST forms, checkboxes, radio groups and `<details>` work without scripts; on a page with scripts, clicks and typing fire events. Not built: file uploads, keyboard keys, hover, scrolling, screenshots, per-step diffs |
| CDP, WebDriver BiDi | Not started |
| Linux | CI builds and tests on Linux x86-64; nothing has been benchmarked there |

## Try what exists

Requirements: Rust (stable, installed through rustup) and, for the benchmarks,
Python 3.9 or newer. The first build downloads a prebuilt V8 library (about
40 MB).

```sh
cargo test --workspace                       # all Rust tests (none needs the network)
cargo run --release -p perceo-cli -- snapshot https://httpbin.org/forms/post            # regions and form fields
cargo run --release -p perceo-cli -- snapshot https://en.wikipedia.org/wiki/Web_scraping --level 2 --budget 1500
cargo run --release -p perceo-cli -- snapshot https://example.com --level 2 --hidden --json
cargo run --release -p perceo-cli -- snapshot https://crates.io/crates/serde --level 2 --javascript   # a client-rendered page
cargo run -p perceo-cli -- eval "[1,2,3].map(n => n * n).join(' ')"    # prints: 1 4 9
cargo build --release -p perceo-cli
claude mcp add --scope user perceo -- "$PWD/target/release/perceo" mcp  # Claude Code: the browser as MCP tools
cargo run --release -p perceo-js --example v8_spike -- timing          # isolate, context and snapshot costs
```

Run the baselines (macOS on Apple Silicon; needs about 1 GB of disk and a
network connection; nothing is installed system-wide):

```sh
bench/setup.sh                                               # pinned suite, Obscura, Chrome for Testing, venv
bench/.venv/bin/python -m unittest discover -s bench/tests   # harness tests, offline
bench/.venv/bin/python bench/harness/baseline.py             # Obscura's own suite (hours: 98 live pages x 5)
cargo build --release -p perceo-cli -p perceo-bench-timev            # our engine and the memory helper
bench/.venv/bin/python bench/cost/run.py --engines ours,obscura   # bytes, time, memory per page (98 live pages x 5)
bench/.venv/bin/python bench/agent/tokens/run.py             # tokens per page, 30 pages, both engines
bench/.venv/bin/python bench/agent/safety/run.py             # hidden prompt injections, 20 fixtures, both engines
bench/.venv/bin/python bench/v8_spike.py                     # V8 spike, both pointer modes
```

Each script writes `bench/results/<track>-<date>.json`. See
[bench/README.md](bench/README.md) for what each track measures and how.

## Repository layout

```
crates/
  net/              HTTP client: policy, tracker blocking, byte counting (built)
  dom/              arena DOM (built)
  html/             html5ever into the arena, encoding sniffing (built)
  css/              selectors and the visibility analysis (built; no layout)
  snapshot/         Action Map levels 0 to 2 (built)
  runtime/          page load, script loading, event loop, ready detector (built)
  js/               V8 embedding, pages with generated DOM bindings, the prelude (built)
  webidl-codegen/   WebIDL to V8 bindings generator, vendored IDL (built)
  layout/           empty, documented
  mcp/              the MCP server: tools, the browser thread, the fallback rule (built)
  cli/              the perceo binary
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
NOTICE              third-party data shipped with the engine (the tracker blocklist)
```

## Licence and credits

Apache-2.0, see [LICENSE](LICENSE). Copyright 2026 the Perceo authors.

The baselines use [obscura-benchmark](https://github.com/h4ckf0r0day/obscura-benchmark)
(Apache-2.0), fetched at a pinned commit and run unmodified. Obscura's source
was read to understand its design; no code was copied from it. The engine
builds on [rusty_v8](https://github.com/denoland/rusty_v8) (MIT).
