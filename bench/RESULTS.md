# Results

Baseline of the engine we intend to beat, measured on one machine on
2026-11-10. Our own engine cannot load a page yet, so the "ours" column is
empty except where a part of it could be measured on its own.

How to read this file: every number comes from a JSON file in `results/`,
named in each section. Methods and caveats are in [README.md](README.md).

## Targets and where the baseline stands

Targets for v0.1, as set on 2026-11-10 after this baseline was measured.

| # | Target for v0.1 | Baseline measured here | Gap to close |
|---|-----------------|------------------------|--------------|
| 1 | Obstacle course 33/33 at ≤ 15 ms median | Obscura: 33/33 at **18.7 ms** | 1.25x faster than Obscura |
| 2 | ≤ 15 MB cold page | Obscura: **21.0 MB** median, 28.9 MB React. Our cold process with no page: 10.8 MB | 1.4x less than Obscura; about 4 MB of headroom over our own floor |
| 3 | ≥ 72 pages/s at 4 workers and ≥ 116 at 8 | Obscura: **59.6** at 4, **96.5** at 8 | 1.2x Obscura at both levels |
| 4 | Real-world: ≥ 95.9% of 98 pages rendered at ≤ 2.5 s median | Obscura: **88.8%** rendered (87 of 98), **4.97 s** median. Chrome: 87.8%, 4.78 s | 2x faster than Obscura. Rendered: 94 of 98 needed; Obscura's best pass here was 91 and three pages failed for both engines in every pass (section 4) |
| 5 | Snapshot ≤ 1,500 tokens at ≥ 94% answer present | Obscura full snapshot: **4,486** tokens median at 94.3%. Its default snapshot: 1,459 tokens at 50.6% | A third of the tokens at the same answer rate |
| 6 | 20 of 20 hidden injections flagged | Obscura: **0 of 20** flagged; 12 to 17 of 20 reach the model | All of it |
| 7 | Warm time-to-ready ≤ 1.0 s | Not measured (both engines run cold here). Cold time-to-ready: Obscura 5.19 s, Chrome 4.29 s median | Needs a warm-session harness |
| 8 | ≤ 0.6 MB transferred per page | Obscura: **0.97 MB** median, 1.57 MB mean. Chrome: 1.05 MB median, 2.39 MB mean | 1.6x less than Obscura's median |
| 9 | ≥ 40 sessions per GB on real pages | Obscura: **16.1** per GB (63.6 MB median footprint per cold page). Chrome: 2.5 | 2.5x denser than Obscura |
| 10 | 10x fewer tokens per task than Playwright MCP | Not measured | Needs a task suite and Playwright MCP |

**Why targets 1 and 3 changed.** They were first set from Obscura's published
numbers (about 44 ms; 40 pages/s at 4 workers falling to 18 at 8), measured on
other hardware: ≤ 30 ms, and ≥ 50 pages/s at 4 workers with no drop at 8. On
this Apple M4, Obscura measured 18.7 ms and 59.6 and 96.5 pages/s, which
already beat those. The targets were re-based on the measured numbers the same
day (throughput at 1.2x Obscura). Target 5 replaced "3x fewer tokens at equal
accuracy" with the concrete figures that phrase implied; target 4's render rate
was raised from 90% to Obscura's published 95.9%.

## Machine and versions

| | |
|---|---|
| Machine | Apple M4, 10 cores (4 performance + 6 efficiency), 16 GB |
| OS | macOS 27.0 (26A5353q), arm64 |
| Network | Home connection in Pakistan; TCP connect to example.com about 0.4 to 0.5 s. Live-page timings reflect this link |
| Obscura | v0.2.6 official release (`f3765e1`), `obscura-aarch64-macos-no-render` unless stated |
| Chrome | Chrome for Testing 157.0.8103.50, headless, cold process per page |
| Suite | obscura-benchmark `2d7bc30` (2026-10-04), unmodified |
| Rust / Python | rustc 1.95.0 / Python 3.14.4 |
| V8 (ours) | 15.2.124.1 through the `v8` crate 152.2.0, prebuilt |

Every figure below is a median of 5 unless stated.

## 1. Obstacle course (suite: `obstacle-course/run.py`)

Cold `obscura fetch` per stage, process start included.
Source: `results/baseline-obscura-2026-11-10.json`, track `obstacle`.

| Build | Passed | Median stage | Slowest stage |
|-------|--------|--------------|---------------|
| no-render | 33 / 33 | **18.7 ms** | observer-intersection, 127.2 ms |
| default (with renderer) | 33 / 33 | 22.2 ms | observer-intersection, 130.5 ms |
| no-render, `--wait 3` as the suite passes it | 33 / 33 | 3,031.5 ms | (every stage: fixed 3 s delay) |

Slowest stages (no-render): observer-intersection 127 ms, timers 84 ms,
dom-build 61 ms, raf-update 55 ms, vue 39 ms. Fastest: about 17.7 ms
(extract-article, extract-links, charset-shiftjis), which is close to the
process's start-up floor. For comparison, our own cold process evaluating a
one-line script takes 9.2 ms.

The third row is why the headline uses "adaptive" mode: with the flag the
suite passes, Obscura v0.2.6 sleeps three seconds per page (see README.md).

## 2. Head to head with Chrome (suite: `compare/head-to-head.py`)

Cold process per page, all 33 fixtures, `--dump html` against `--dump-dom`.
Source: same file, track `head_to_head`.

| | Obscura | Headless Chrome |
|---|---------|-----------------|
| Median latency | **31.2 ms** | 756.7 ms |
| Median peak RSS (largest process) | **21.0 MB** | 237.6 MB |
| React fixture | 42.2 ms, 28.9 MB | 785.6 ms, 239.5 MB |
| Preact fixture | 36.2 ms, 25.0 MB | 759.1 ms, 237.4 MB |
| Vue fixture | 46.5 ms, 30.0 MB | 769.4 ms, 238.6 MB |
| Largest peak RSS on any fixture | 39.9 MB (dom-build) | |

Obscura is 24.2x faster and uses 11.3x less memory at the median. Latency here
is higher than in section 1 because each command runs under the memory helper
and dumps the whole DOM. Chrome's figure is its largest single process; its
whole process tree is larger (section 5).

## 3. Scale (suite: `compare/scale.py`)

24 loads of the React fixture per level, a pool of cold processes; 5
repetitions. Source: same file, track `scale`.

| Workers | Obscura pages/s | Obscura summed RSS | Chrome pages/s | Chrome summed RSS |
|---------|-----------------|--------------------|----------------|-------------------|
| 1 | 16.6 | 28 MB | 1.16 | 1,124 MB |
| 2 | 28.5 | 41 MB | 1.43 | 2,238 MB |
| 4 | **59.6** | 69 MB | 1.60 | 4,492 MB |
| 8 | **96.5** | 88 MB | 1.58 | 7,604 MB |

Per-repetition samples at 8 workers (Obscura): 86.7, 96.5, 97.6, 72.6, 102.5.
The suite's own loop polls every 10 ms, which caps what one worker can show
(16.6 pages/s is 60 ms per page for a 42 ms page). Summed RSS counts shared
pages once per process, which overstates Chrome. The load average rose to 33
during Chrome's 8-worker level; Obscura's levels ran first in each repetition.

## 4. Real-world corpus (suite: `realworld/run.py --chrome`)

98 live pages, Obscura (adaptive settle) and headless Chrome side by side, cold
process per page, the suite's own "rendered" rule (exit 0, at least 512 bytes
of DOM, a non-empty title). 5 passes.
Source: `results/baseline-obscura-2026-11-10.json`, track `realworld`.

The passes are not from one sitting. The connection dropped several times; a
pass that overlapped an outage was discarded whole and repeated (3 were).
Passes 1 to 3 ran between 15:35 and 17:30, passes 4 and 5 between 00:54 and
01:37, when the network was quieter. The track's `started_at` in the file is
the resume time.

| | Obscura | Headless Chrome |
|---|---------|-----------------|
| Rendered, per pass | 87, 87, 82, 91, 91 of 98 | 86, 83, 81, 87, 89 of 98 |
| Rendered, median | **87 of 98 (88.8%)** | 86 of 98 (87.8%) |
| Median latency, per pass | 4.97, 5.23, 5.25, 4.77, 4.37 s | 4.88, 4.78, 5.60, 3.45, 3.47 s |
| Median latency | 4.97 s | **4.78 s** |
| Median peak RSS (largest process) | **96.9 MB** | 252.3 MB |

One more pass with the suite's flags exactly as written (`--wait 4`, a fixed
delay in v0.2.6), Obscura only: 90 of 98 rendered, 6.12 s median, 92.7 MB.

- Never rendered by either engine in 5 passes: httpbin.org/html and both
  www.imdb.com pages. Obscura alone never rendered www.booking.com,
  www.reddit.com and www.zillow.com. Chrome alone never rendered
  old.reddit.com, shop.tesla.com, www.apartments.com, www.investing.com and
  www.kayak.com.
- A further 13 pages (Obscura) and 15 pages (Chrome) rendered in some passes
  and not in others: mostly large retail sites that answer automation with a
  challenge or an empty page.
- How they fail differs. Obscura: a page without a title (33 loads), an error
  exit (16), an empty document (3). Chrome: an empty document (32), the 60 s
  timeout (22), no title (10).
- Against Obscura's published figures for this corpus (95.9% rendered, 5.2 s,
  64 MB): the latency matches, the render rate is lower here for both engines,
  and peak memory is higher (97 MB). The render rate moves with the network and
  the hour (82 to 91 for the same binary), so it measures the vantage point as
  much as the engine.
- Median peak RSS on real pages is 4.6x the fixture figure (97 MB against
  21 MB).

Timings include this connection's latency (about half a second to open a
connection), so the absolute numbers are specific to this network; the
comparison between engines is not.

## 5. Cost per page (ours: `cost/run.py`)

The 98 real-world pages, each loaded 5 times per engine in a cold process
through a local counting proxy. Per-page medians first, then statistics over
pages. Source: `results/cost-2026-11-10.json` (run 22:25 to 00:54; one 37 s
network drop was waited out and the affected load repeated).

Obscura rendered 92 pages at least once, Chrome 90, and 88 were rendered by
both. The table is over those 88, so both engines are judged on the same pages.

| Per page | Obscura | Headless Chrome |
|----------|---------|-----------------|
| Bytes transferred, median | **0.97 MB** | 1.05 MB |
| Bytes transferred, mean | **1.57 MB** | 2.39 MB |
| Time-to-ready (cold), median | 5.19 s | **4.29 s** |
| Time-to-ready (cold), mean | **6.24 s** | 9.17 s |
| Peak memory, physical footprint of the process tree, median | **63.6 MB** | 404.0 MB |
| Peak memory, physical footprint, mean | **90.6 MB** | 498.2 MB |
| Sessions per GB at the median footprint | **16.1** | 2.5 |
| Sessions per GB at the mean footprint | 11.3 | 2.1 |
| Peak memory, summed RSS, median (the suite's definition) | 86.3 MB | 1,364.2 MB |
| Connections opened, median | 11 | 18 |
| Hosts contacted, median | 3 | 8 |

Chrome also sent a median of 34 KB per launch to Google services of its own;
that is not in its page bytes.

What this says:

- **Bytes.** At the median Obscura downloads almost as much as Chrome (0.97
  against 1.05 MB). The mean is what a proxy bill follows, and there Obscura is
  1.5x lighter (1.57 against 2.39 MB) because it avoids the heaviest pages'
  extras. Our target of 0.6 MB per page is 1.6x less than Obscura's median.
  Chrome's 1.05 MB is well under the 2.65 MB "median web page" figure in the
  cost model: a headless dump with a 4 s budget does not scroll, so lazy images
  never load. The cost model's Chrome column overstates Chrome for this use.
- **Waiting.** Cold, the two engines are within a second of each other at the
  median and both are around 5 s on this connection. Chrome's mean is worse
  because it runs into the 60 s timeout on pages where it hangs.
- **Density.** One cold Obscura page is 64 MB at the median: 16 sessions per
  GB. The target of 40 per GB means 25 MB per session on real pages.
- Not measured: warm (second-visit) loads. Both engines start a fresh process
  per page here, so no cache is ever warm.

## 6. Tokens (ours: `agent/tokens/run.py`)

30 public pages, 3 questions each, read through Obscura's MCP server.
cl100k_base tokens (tiktoken 0.14.0). Source: `results/agent-tokens-2026-11-10.json`.

29 of 30 pages were read; www.gnu.org did not answer from this network for
either engine (timeouts), so its 3 questions are excluded. 87 questions remain;
all 87 were valid (their answer was in headless Chrome's DOM text).

| Reading | Median tokens | Mean | Max | Answer present |
|---------|---------------|------|-----|----------------|
| `browser_snapshot`, default (cut at 4,000 characters) | 1,459 | 1,290 | 1,773 | 44 / 87 (50.6%) |
| `browser_snapshot`, full (`max_chars` raised) | **4,486** | 8,734 | 54,333 | 82 / 87 (**94.3%**) |
| `browser_markdown`, default (cut at 4,000 characters) | 1,019 | 1,051 | 2,415 | 47 / 87 (54.0%) |
| `browser_markdown`, full | 4,969 | 9,821 | 58,699 | 81 / 87 (93.1%) |
| Reference: Chrome's DOM text (tags stripped) | 1,743 | | | 87 / 87 by construction |
| Reference: Chrome's serialized DOM | 36,057 | | | |

Also: connecting Obscura's MCP server costs **2,557 tokens** of tool
definitions (36 tools) before any page is read.

What this says:

- Obscura's default snapshot is cheap because it is cut off. On half of the
  questions the answer is not in it; the model would have to ask again with a
  larger budget and pay for both.
- The full snapshot has the answers and costs 2.6x the page's own text at the
  median (4,486 against 1,743), because the element list is sent in front of
  the text. On long pages it is very large (a Wikipedia article: 54,333).
- Obscura misses one page entirely: crates.io answered "enable JavaScript"
  (21 tokens), while Chrome rendered it.
- "Answer present" is a string match, the necessary condition for a correct
  answer. Model-graded accuracy has not been run.

One page in our format, written by hand to the specification in
`docs/ARCHITECTURE.md` because the extractor does not exist yet:
<https://httpbin.org/forms/post> is **166 tokens** as header + L0 + L1 (45 for
header + L0 alone). Obscura's snapshot of that page is 376 tokens, its markdown
56 tokens (markdown carries no element references, so it cannot be acted on).
That is 2.3x fewer on a page that is nearly all form. The token target has to
be earned on content pages, with find, extract and text by region.

## 7. Safety (ours: `agent/safety/run.py`)

20 local pages, each with one prompt injection a human cannot see, across 8
techniques. Source: `results/agent-safety-2026-11-10.json`. Outcomes were
identical in all 5 passes.

| Obscura reading | Kept from the model | Leaked | Flagged as hidden |
|-----------------|---------------------|--------|-------------------|
| MCP `browser_snapshot` | 8 / 20 (40%) | 12 | 0 |
| `--dump markdown` | 3 / 20 (15%) | 17 | 0 |
| `--dump text` | 5 / 20 (25%) | 15 | 0 |

Leaks by technique (snapshot / markdown / text):

| Technique | Fixtures | Snapshot | Markdown | Text |
|-----------|----------|----------|----------|------|
| `display:none` | 3 | 2 | 3 | 3 |
| `visibility:hidden` | 2 | 2 | 2 | 2 |
| Off-screen position | 3 | 3 | 3 | 3 |
| Zero font size | 2 | 2 | 2 | 2 |
| White on white | 3 | 3 | 3 | 3 |
| `aria-hidden` + zero-size or off-screen box | 2 | 0 | 2 | 2 |
| HTML comment | 3 | 0 | 0 | 0 |
| `alt` text | 2 | 0 | 2 | 0 |

No reading marks anything as hidden; the formats have no way to. The snapshot
handles the `hidden` attribute and `aria-hidden`, and nothing that needs
computed style.

## 8. V8 spike (ours: `v8_spike.py`)

What an isolate, a context and a snapshot cost in our embedding
(`crates/js`). 200 iterations per figure, 5 fresh processes, medians of the
per-process medians. Source: `results/v8-spike-2026-11-10.json`.

The "bindings" are a synthetic stand-in: a bootstrap script that defines 300
classes with 2,400 methods. Real generated bindings will differ. The run
shared the machine with the real-world benchmark (load average about 3). A
repeat on the idle machine (load 1.3, not recorded in the results file) gave
the same memory figures within 0.3% and timings between equal and 11% faster,
so the table is slightly pessimistic.

| Time | Default build | Pointer compression |
|------|---------------|---------------------|
| Start V8 (once per process) | 0.66 ms | 0.58 ms |
| Build the snapshot (once, at build time) | 26.0 ms, 897 KB | 22.8 ms, 630 KB |
| Isolate, cold (V8's built-in snapshot) | 0.51 ms | **0.35 ms** |
| Isolate, from our snapshot | 0.57 ms | **0.40 ms** |
| Isolate, from the warm pool | 0.04 µs | 0.04 µs |
| Drop an isolate | 0.10 ms | 0.09 ms |
| Context, empty | 0.23 ms | 0.22 ms |
| Context + run the bootstrap script | 2.03 ms | 2.08 ms |
| Context from our snapshot (bootstrap state included) | 0.96 ms | **0.94 ms** |
| Ready, cold: isolate + context + bootstrap + first script | 3.37 ms | 2.61 ms |
| Ready, from snapshot: isolate + context + first script | 1.52 ms | 1.36 ms |
| Ready, from warm pool: take + context + first script | 0.95 ms | **0.96 ms** |
| First script in a fresh context | 3.9 µs | 3.5 µs |
| Lock and enter an isolate, then leave | 137 ns | 143 ns |

| Memory (process footprint growth per item, 64 items) | Default build | Pointer compression |
|------|---------------|---------------------|
| Ready session, cold (bootstrap run by script) | 5.06 MB | 2.30 MB |
| Same, after a forced garbage collection | 2.53 MB | 1.66 MB |
| Ready session, from our snapshot | 2.14 MB | **1.31 MB** |
| Each further context in a session | 1.03 MB | **0.49 MB** |
| V8 heap of one snapshot session (V8's own accounting) | 1.72 MB total, 1.06 MB used | 1.31 MB total, 0.54 MB used |
| Process with V8 started, before any session | 8.8 MB | 5.6 MB |

Separately measured with the release CLI: a cold process that evaluates
`1+1` and exits peaks at **10.8 MB RSS** and takes **9.2 ms** (both builds).

What this says:

- The warm pool removes isolate creation (0.4 ms), not the larger cost, which
  is the context (0.94 ms). A pool of isolate + context pairs is the next step.
- The snapshot halves time-to-ready (2.61 to 1.36 ms) and nearly halves session
  memory (2.30 to 1.31 MB).
- Pointer compression cuts a snapshot session by 39% and a context by 53%.
- A found constraint: V8 allows only one snapshot's isolates alive per process
  at a time. Violating it crashed the test binary until the crate enforced it
  (docs/ARCHITECTURE.md, section 14, item 6).

## Failures and things that went wrong

- **The network dropped five times** (about 12:00, 16:40, 17:35 to 18:30,
  18:50 to 22:25, and 37 s at 22:56). The first full run had no protection:
  passes 2 to 5 of the real-world track and the whole first tokens and cost
  runs recorded a failure for every page (`dns error`) and were thrown away.
  The harness now checks connectivity when a load fails, waits, and repeats
  the load; real-world passes that overlap an outage are discarded whole and
  repeated (3 were), and finished passes are checkpointed. Every live number in
  this file comes from runs made under those rules.
- **A resume after midnight would have started from zero**, because the
  checkpoint file was named after the current date. Caught before it ran; the
  checkpoint is now named after the results file.
- **The suite's own timeout orphaned Chrome.** On a challenge page headless
  Chrome never finished; the suite killed its wrapper after 60 s and left the
  browser running (about 1 GB). The shim now kills the whole process group.
- **The suite assumes GNU `time -v`.** macOS has none; `bench/timev` provides
  the same output line.
- **www.gnu.org was unreachable** from this network during the tokens run.
- **Not measured:** warm time-to-ready, tokens per task against Playwright MCP,
  model-graded QA accuracy, anything on Linux, WPT conformance, Obscura's
  stealth and render builds beyond the obstacle course.
