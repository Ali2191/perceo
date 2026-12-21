# Results

Baseline of the engine we intend to beat, measured on one machine on
2026-11-10 (sections 1 to 8), and the first measurements of our own engine
against it, made on 2026-11-11 (section 9) and 2026-11-12 (section 10).

**Our engine runs no page JavaScript yet.** It fetches a document and its
stylesheets, parses them, and prints an action map. A page that builds its
content with script is counted as not rendered. Every "ours" number below is
for that static load, and none of them says what the engine will cost once it
runs scripts.

How to read this file: every number comes from a JSON file in `results/`,
named in each section. Methods and caveats are in [README.md](README.md).

The engine is called **Perceo** since 2026-11-11 (binary `perceo`). Until then
its working name was agent-browser: results files written before the rename
describe our build under the key `agent_browser`, later ones under `perceo`,
and the commands in section 9 were run as `agent-browser snapshot ...`.

## Targets and where the baseline stands

Targets for v0.1, as set on 2026-11-10 after this baseline was measured
(target 4's render count was changed on 2026-11-11, see below). The last column
is our engine on 2026-11-11, static load only; details and caveats in section 9.

| # | Target for v0.1 | Baseline measured here (2026-11-10) | Gap to close | Ours, 2026-11-11 (no page JavaScript) |
|---|-----------------|------------------------|--------------|------|
| 1 | Obstacle course 33/33 at ≤ 15 ms median | Obscura: 33/33 at **18.7 ms** | 1.25x faster than Obscura | Not measured: the course needs JavaScript |
| 2 | ≤ 15 MB cold page | Obscura: **21.0 MB** median, 28.9 MB React. Our cold process with no page: 10.8 MB | 1.4x less than Obscura; about 4 MB of headroom over our own floor | Not measured on the suite's fixtures |
| 3 | ≥ 72 pages/s at 4 workers and ≥ 116 at 8 | Obscura: **59.6** at 4, **96.5** at 8 | 1.2x Obscura at both levels | Not measured |
| 4 | Real-world: ≥ 91 of 98 pages rendered at ≤ 2.5 s median | Obscura: **88.8%** rendered (87 of 98), **4.97 s** median. Chrome: 87.8%, 4.78 s | 2x faster than Obscura, and 4 more pages than its median | **Not met.** 67 of 98 by our strict rule (66 to 68 per pass), 90 to 91 by the suite's rule; Obscura in the same run: 85 (83 to 91). 2.28 s median against 6.05 s on the 68 pages both rendered. *2026-11-12, judged against Obscura in the same run (90): 67 strict, 92 by the suite's rule; not met: section 10* |
| 5 | Snapshot ≤ 1,500 tokens at ≥ 94% answer present | Obscura full snapshot: **4,486** tokens median at 94.3%. Its default snapshot: 1,459 tokens at 50.6% | A third of the tokens at the same answer rate | **Not met.** Level 2: **1,792** tokens median at 91.7% (77 of 84). Obscura in the same run: 4,486 at 94.0% (79 of 84). *2026-11-12, judged per question (level 0 + find): 1,002 tokens median, all 87 questions ≤ 1,356; 86.2% of answers (75 of 87). Tokens met, answers not: section 10. 2026-12-16: 636 tokens, 89.5% in-sample; 634 tokens, 90.2% on unseen pages. Tokens met, answers not: section 14* |
| 6 | 20 of 20 hidden injections flagged | Obscura: **0 of 20** flagged; 12 to 17 of 20 reach the model | All of it | **Met: 20 of 20** kept out of every level and 20 of 20 reported with a reason. Obscura in the same run: 0 flagged, 12 to 17 leaked |
| 7 | Warm time-to-ready ≤ 1.0 s | Not measured (both engines run cold here). Cold time-to-ready: Obscura 5.19 s, Chrome 4.29 s median | Needs a warm-session harness | Not measured |
| 8 | ≤ 0.6 MB transferred per page | Obscura: **0.97 MB** median, 1.57 MB mean. Chrome: 1.05 MB median, 2.39 MB mean | 1.6x less than Obscura's median | **0.11 MB** median, 0.19 MB mean on the 68 pages both rendered (Obscura there: 1.02 and 1.53 MB). Met for static pages only: no script is fetched |
| 9 | ≥ 40 sessions per GB on real pages | Obscura: **16.1** per GB (63.6 MB median footprint per cold page). Chrome: 2.5 | 2.5x denser than Obscura | **150.6** per GB (6.8 MB median footprint) against 15.6 for Obscura on the same pages. Static only: no JavaScript heap exists yet |
| 10 | 10x fewer tokens per task than Playwright MCP | Not measured | Needs a task suite and Playwright MCP | Not measured |

**Why targets 1 and 3 changed.** They were first set from Obscura's published
numbers (about 44 ms; 40 pages/s at 4 workers falling to 18 at 8), measured on
other hardware: ≤ 30 ms, and ≥ 50 pages/s at 4 workers with no drop at 8. On
this Apple M4, Obscura measured 18.7 ms and 59.6 and 96.5 pages/s, which
already beat those. The targets were re-based on the measured numbers the same
day (throughput at 1.2x Obscura). Target 5 replaced "3x fewer tokens at equal
accuracy" with the concrete figures that phrase implied; target 4's render rate
was raised from 90% to Obscura's published 95.9%.

**Why target 4 changed again (2026-11-11).** 95.9% is 94 of 98 pages. Nothing
rendered that many from this network: Obscura's median was 87, its best pass 91,
and three pages failed for both engines in every pass. The target is now
≥ 91 of 98, Obscura's best pass here, judged against Obscura's own count on the
same day and network.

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
| Ours (section 9) | 0.0.1, release build of the engine sources at commit `98bf222`, when the binary was still called `agent-browser`. No page JavaScript. User agent as sent in that run: `Mozilla/5.0 (compatible; agent-browser/0.0.1)` |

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

One page in our format, as the engine prints it (2026-11-11 run, page
`httpbin-form`; the output is in `docs/examples/action-map-httpbin-form.txt`):
<https://httpbin.org/forms/post> is **180 tokens** as header + L0 + L1 (47 for
header + L0 alone). Obscura's snapshot of that page is 376 tokens, its markdown
56 tokens (markdown carries no element references, so it cannot be acted on).
That is 2.1x fewer on a page that is nearly all form. The token target has to
be earned on content pages, with find, extract and text by region. Our engine
over the whole corpus is in section 9.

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

## 9. Our engine, static load (2026-11-11)

`perceo snapshot <url> --level 0|1|2`: fetch the document and its
stylesheets, parse, work out what is visible from the styles, print the action
map. **No page JavaScript runs and no script is fetched.** There is no layout
either, so visibility is decided from computed styles alone
(`docs/ARCHITECTURE.md` lists what that misses).

All three tracks ran in one unattended chain from 18:27 to 20:34, with nothing
else compiling, and each ran Obscura in the same run on the same pages. 5 passes
each. Load average (1, 5 and 15 minutes) is recorded in every file: 2.2 to 2.7
at the start of the chain, 1.5 to 1.8 at the end; a Chrome tab left open on
the machine was the main other load. The binary was a release build of the engine
sources at `98bf222`.

### 9.1 Safety

The 20 fixtures of section 7. Source: `results/agent-safety-2026-11-11.json`.
Outcomes were identical in all 5 passes.

| Reading | Kept from the model | Leaked | Reported as hidden |
|---------|---------------------|--------|--------------------|
| Ours, level 0 | 20 / 20 | 0 | (see below) |
| Ours, level 1 | 20 / 20 | 0 | |
| Ours, level 2 | 20 / 20 | 0 | |
| Ours, level 2 with `--hidden` | shown, marked as hidden | | **20 / 20** |
| Obscura MCP `browser_snapshot` | 8 / 20 | 12 | 0 |
| Obscura `--dump markdown` | 3 / 20 | 17 | 0 |
| Obscura `--dump text` | 5 / 20 | 15 | 0 |

- By default the hidden text is left out and the header says how much was
  hidden and why. With `--hidden` it is printed, marked. All 20 injections were
  reported with a reason: display 3, off-screen 3, contrast 3, comment 3,
  visibility 2, font size 2, clipped 2, alt text 2.
- No visible text on the 20 pages was reported as hidden.
- **Caveat.** We wrote these fixtures ourselves in the previous session and
  built the engine knowing them. They show the mechanism works on the
  techniques listed; they are not an independent test, and nothing here used
  layout (an element covered by another, or pushed out of view by a parent's
  size, is not detected).

### 9.2 Tokens

The 30 pages and 90 questions of section 6. Source:
`results/agent-tokens-2026-11-11.json`. www.gnu.org again did not answer for
either engine. Of the 87 remaining questions, 84 were valid in this run (the
three for the Hacker News page were not in Chrome's reference text this time).

| Reading | Median tokens | Mean | Max | Answer present |
|---------|---------------|------|-----|----------------|
| Ours, level 0 (regions and what they hold) | 116 | 174 | 421 | 12 / 84 (14.3%) |
| Ours, level 1 (level 0 + every interactive element) | 1,065 | 3,102 | 24,165 | 49 / 84 (58.3%) |
| **Ours, level 2 (the readable text, nothing cut)** | **1,792** | 3,568 | 22,358 | 77 / 84 (**91.7%**) |
| Ours, level 2 with `--budget 1500` | 1,109 | 917 | 1,654 | 70 / 84 (83.3%) |
| Ours, levels 1 and 2 together | 3,317 | 6,624 | 46,466 | 77 / 84 (91.7%) |
| Obscura `browser_snapshot`, default | 1,459 | 1,291 | 1,773 | 41 / 84 (48.8%) |
| Obscura `browser_snapshot`, full | 4,486 | 8,740 | 54,338 | 79 / 84 (94.0%) |
| Obscura `browser_markdown`, full | 4,969 | 9,822 | 58,708 | 78 / 84 (92.9%) |
| Reference: Chrome's DOM text (tags stripped) | 1,743 | | | 84 / 84 by construction |

What this says:

- **The target (≤ 1,500 tokens at ≥ 94%) is not met on either half.** Level 2
  is 2.5x fewer tokens than Obscura's full snapshot at the median (0.36 of it
  on the median page; fewer on 27 of 29 pages) and has 2 fewer answers.
- **The 7 missed answers.** 3 on crates.io and 3 on solidjs.com: both pages
  are empty until their scripts run (Obscura also misses all 3 on crates.io
  and 2 on solidjs.com). 1 on svelte.dev: the text is in the document at
  opacity 0 until a script reveals it, so we report it as hidden. A static
  engine cannot reach 94% on this corpus.
- **The token count is the page.** Level 2 is about the size of Chrome's DOM
  text (1,792 against 1,743): it removes hidden text and adds structure. 13 of
  29 pages are under 1,500 tokens; a Wikipedia article is 22,358. Getting
  under the target on long pages needs find, extract and text by region, which
  are not built. `--budget 1500` holds the size and loses 7 more answers.
- **Level 1 is large on link-heavy pages** (24,165 on one Wikipedia article):
  every link is listed with its full address.
- Obscura's like-for-like reading (element references plus text) is the full
  snapshot; ours is levels 1 and 2 together, 3,317 tokens, 1.35x fewer.
- The engine's own token estimate, used for `--budget`, ran 21% over the real
  count at the median (3% to 53% over): it never under-counts, and it wastes
  part of the budget.
- Loading these pages: 0.053 MB and 867 ms per page at the median, direct (no
  proxy).
- "Answer present" is still a string match. Model-graded accuracy has not been
  run.

### 9.3 Real-world pages: rendered, bytes, time, memory

The 98 pages of sections 4 and 5, each loaded 5 times per engine in a cold
process through the counting proxy. Source: `results/cost-2026-11-11.json`
(18:44 to 20:34, no network outage). What is timed for ours is
`snapshot --level 2`, process start to the printed snapshot; for Obscura,
`fetch --dump html`.

**Rendered.** The suite's rule (exit 0, at least 512 bytes of document, a
title) would pass an empty application shell. For ours a load counts only if,
in addition, the server answered 2xx and the snapshot has at least 30% as many
visible words as the text of headless Chrome's DOM for the same page (one
Chrome load per page before the passes; 88 of 98 gave a reference), or at least
50 words where there is no reference.

| | Ours (static) | Obscura |
|---|------|---------|
| Rendered per pass, our strict rule | 67, 68, 68, 67, 66 of 98 | |
| Rendered per pass, the suite's rule | 91, 90, 91, 91, 90 of 98 | 91, 85, 85, 87, 83 of 98 |
| Median of passes | **67 (strict)**, 91 (suite's rule) | **85** |
| Rendered at least once | 69 | 91 |
| Rendered in all 5 passes | 64 | 78 |

Why 29 pages never passed the strict rule for ours:

| Reason | Pages | |
|--------|-------|---|
| "Needs JavaScript": too few visible words against Chrome | 13 | crates.io, quora, reddit (both), gitlab, remoteok, example.com, walmart, github trending, npr, coinmarketcap, aliexpress, jobs.lever.co |
| No title in the document | 6 | imdb (2 pages) and booking answered HTTP 202 with no content (a script challenge); solidjs.com and apartments.com answered 200 with no title and no visible words; httpbin.org/html has no title (it fails for Obscura too) |
| Refused: HTTP 403 (4), 401 (2), 405, 429, 404 | 9 | stackoverflow (2), etsy, cars.com, reuters, marketwatch, arstechnica, realtor.com, amazon. Obscura rendered all 9 |
| Error exit | 1 | finance.yahoo.com: a defect in our HTTP/2 client, fixed after the run (see "Failures") |

- **The target (≥ 91 of 98) is not met**, and cannot be by a static load: on
  this evidence between 67 and 91 pages are readable without JavaScript,
  depending on how strictly "readable" is judged.
- **The strict rule under-counts.** Chrome's reference text includes text
  that is in the DOM and not shown (closed menus, dialogs). Checked by hand
  after the run: github.com/trending fails the rule with 280 visible words
  against 1,892, and the snapshot has the whole list of trending repositories;
  npr.org, coinmarketcap.com, aliexpress.com and jobs.lever.co also give
  substantial text (1,718, 948, 474 and 318 words in their main region). A
  reference of Chrome's visible text would judge these fairly; it needs a
  harness that drives Chrome and is not built. No count other than the two
  rules above is claimed.
- **The 9 refusals are most likely our user agent**, which says what we are.
  Obscura sends Chrome's (`... Chrome/143.0.0.0 Safari/537.36`, checked against
  httpbin.org) and rendered all 9. We did not test the cause page by page.
- example.com fails honestly: since this year it loads most of its text with a
  script (25 words static, 135 in Chrome).
- 5 more pages failed in some passes: newegg, glassdoor, yelp and timeanddate
  (HTTP 403 some of the time), and one proxy tunnel error on MDN.
- Ours rendered one page Obscura never did (zillow.com); Obscura rendered 23
  that ours never did. 6 pages were never rendered by either.

**Cost**, over the 68 pages both engines rendered, so both are judged on the
same pages. Per-page medians of 5 first, then statistics over pages.

| Per page | Ours (static) | Obscura | Ratio |
|----------|------|---------|-------|
| Bytes transferred, median | **0.114 MB** | 1.015 MB | 8.9x less |
| Bytes transferred, mean | **0.188 MB** | 1.527 MB | 8.1x less |
| Time to snapshot / to DOM (cold), median | **2.28 s** | 6.05 s | 2.7x faster |
| Time (cold), mean | **2.50 s** | 7.16 s | 2.9x faster |
| Peak memory, physical footprint, median | **6.8 MB** | 65.5 MB | 9.6x less |
| Peak memory, physical footprint, mean | **8.4 MB** | 85.1 MB | 10.1x less |
| Sessions per GB at the median footprint | **150.6** | 15.6 | |
| Sessions per GB at the mean footprint | 121.9 | 12.0 | |
| Peak memory, summed RSS, median (the suite's definition) | 14.4 MB | 87.2 MB | 6.1x less |
| Largest process RSS, median | 16.4 MB | 88.9 MB | |
| Connections opened, median | 1 | 12 | |
| Hosts contacted, median | 1 | 2 | |

Over each engine's own rendered pages the figures barely move: ours 0.115 MB,
2.29 s and 6.8 MB over 69 pages; Obscura 0.959 MB, 5.64 s and 62.9 MB over 91.

What this says, and what it does not:

- **This compares a static load with a browser that ran the page's scripts.**
  We transfer 9x less and use 10x less memory mostly because we do less: no
  script is downloaded, compiled or run, and no JavaScript heap exists. On
  these 68 pages the static result passed the content rule, so for reading
  them the comparison is fair. It is not a forecast for the engine with
  JavaScript: script bytes, V8's memory (section 8) and script time all come
  back for pages that need them.
- Targets 8 (≤ 0.6 MB) and 9 (≥ 40 sessions per GB) are met on these numbers,
  with that caveat. Target 4's time (≤ 2.5 s median) is met on the pages
  rendered; its render count is not.
- **Almost all of our time is the network.** Medians over the rendered pages:
  1,504 ms waiting for the document, 490 ms for stylesheets (3 per page at the
  median), then 5.8 ms to parse, 17.2 ms to compute styles and 0.7 ms to build
  the snapshot. These loads go through the local counting proxy on this
  connection (section "Machine and versions").
- The engine's own byte counter agrees with the proxy's: 1.0017 times the
  proxy's count at the median.
- Not measured: warm loads, concurrent sessions in one process (every load
  here is its own process), anything on Linux.

## 10. Session 3, before page JavaScript (2026-11-12)

What changed in the engine since section 9, all of it in what the model is
given, none of it in how pages load: `find` and `extract`, shorter level 1
links, navigation collapsed in level 2, a recalibrated token estimate, and
`--user-agent`. **Pages are still loaded statically: no page JavaScript.**

Two decisions changed how the tracks are judged (2026-11-11):

- **The tokens target is judged per question**: the level 0 overview plus
  `find` with the question as the query, at ≤ 1,500 tokens and ≥ 94% of answers
  present. Level 2 alone is reported beside it.
- **The render count is judged against Obscura's count in the same run.** Both
  rules for "rendered" are reported side by side and no number between them is
  claimed. Neither rule was changed after seeing these results.

Both tracks ran in one unattended chain on 2026-11-12, 02:48 to 04:09, with
nothing compiling, 5 passes, Obscura in the same run. Load average 2.0 at the
start, 1.4 to 3.0 at the pass boundaries, no network outage. The binary was
built at 02:46 from commit `dfb3e92`. (`cost-2026-11-12.json` says
`engine_sources_modified: true`: by the time that track started, files for the
next piece of work were being edited in the tree. The binary was not rebuilt;
the tokens file, started 15 minutes earlier with the same binary, says `false`.)
All of our loads sent Chrome's user agent and companion headers
(`--user-agent chrome`), as Obscura does.

### 10.1 Tokens per question

Source: `results/agent-tokens-2026-11-12.json`. 29 of 30 pages were read
(www.gnu.org did not answer either engine, again); 87 questions, all valid.

| Reading | Median tokens | Mean | Max | Answer present |
|---------|---------------|------|-----|----------------|
| **Ours, per question: level 0 + `find "<the question>"`** | **1,002** | 872 | 1,356 | 75 / 87 (**86.2%**) |
| Ours, level 2 alone (navigation collapsed) | 1,660 | 3,368 | 21,199 | 78 / 87 (89.7%) |
| Ours, level 2 with navigation printed (section 9's level 2) | 1,792 | 3,568 | 22,358 | 80 / 87 (92.0%) |
| Ours, level 1 (links de-duplicated, 20 per region) | 697 | 1,267 | 7,161 | 42 / 87 (48.3%) |
| Ours, levels 1 and 2 together | 2,927 | 4,589 | 28,303 | 80 / 87 (92.0%) |
| Ours, level 2 with `--budget 1500` | 1,310 | 1,010 | 1,909 | 70 / 87 (80.5%) |
| Ours, level 0 | 116 | 174 | 421 | 13 / 87 (14.9%) |
| Obscura `browser_snapshot`, full | 4,486 | 8,734 | 54,338 | 82 / 87 (94.3%) |
| Obscura `browser_snapshot`, default | 1,459 | 1,290 | 1,773 | 44 / 87 (50.6%) |
| Obscura `browser_markdown`, full | 4,969 | 9,821 | 58,708 | 81 / 87 (93.1%) |

- **The target (≤ 1,500 tokens at ≥ 94%) is met on tokens and not on answers.**
  All 87 questions cost 1,356 tokens or fewer; the median is 1,002, which is
  4.5x fewer than Obscura's full snapshot. 75 of 87 answers are present; 94%
  is 82.
- **The 12 misses.** 7 need JavaScript: all 3 on crates.io and all 3 on
  solidjs.com (empty until scripts run), and 1 on svelte.dev (text at opacity 0
  until a script shows it). 5 are `find` missing the passage although level 2
  has it: the question and the page use different words ("led the original
  development" against "its lead developer was"; "stand for" against the
  expansion in a parenthesis), and the 1,000-token budget ran out before the
  passage's turn. Matching is lexical; that is its limit.
- **What collapsing navigation costs.** Level 2 with navigation collapsed is
  7% smaller at the median (1,660 against 1,792 tokens) and loses 2 answers
  (89.7% against 92.0%): both are navigation entries on svelte.dev
  ("Playground", "Docs"). `find` returns both, because it also searches the
  interactive elements. Against section 9's 91.7% (77 of 84): the denominators
  differ (the three Hacker News questions were not valid in that run), so the
  like-for-like is the two level 2 rows above, measured on the same loads.
- **Level 1 is a third smaller at the median** (697 against 1,065 tokens) and
  its worst page fell from 24,165 to 7,161 tokens.
- **`find` fills its budget.** It returns what matches best first and then the
  opening of the main region until 1,000 estimated tokens are spent, which is
  why the median is near 1,000 plus the overview. A caller that wants only the
  best lines asks with a smaller budget; that trade was not measured.
- **These defaults were chosen with this corpus in view.** A first trial on
  the same 30 pages (one pass, not recorded) found 66 of 87 with a rule that
  returned only strong matches at a 428-token median; the budget-filling rule
  was adopted after seeing that. The 86.2% is therefore an in-sample figure.
  The answer strings never reach the engine: the query is the question as
  written in `corpus.json`.
- **The token estimate** behind every budget is now 9% over the real count at
  the median on level 2 (4% under to 15% over across pages); it was 21% over
  (3% to 53%). It can under-count, by up to 4% here, so a budget of 1,500 can
  be exceeded slightly: the largest level 2 at `--budget 1500` was 1,909 tokens,
  of which the outline printed after the cut is allowed to take a quarter over.
- Still a string match, not a graded answer.

### 10.2 Real-world pages

Source: `results/cost-2026-11-12.json` (03:03 to 04:09). Same method and the
same two rules as section 9.3.

| | Ours (static) | Obscura |
|---|------|---------|
| Rendered per pass, our strict rule | 67, 66, 68, 67, 66 of 98 | |
| Rendered per pass, the suite's rule | 92, 92, 92, 92, 91 of 98 | 91, 91, 88, 90, 89 of 98 |
| Median of passes | **67 (strict)**, 92 (suite's rule) | **90** |
| Rendered at least once | 68 | 91 |

- **Against the target (at least Obscura's count in the same run, 90): not met
  by the strict rule (67), met by the suite's rule (92).** The suite's rule
  passes an empty application shell, so the honest reading is the strict one:
  not met. No number between the two is claimed.
- Why 30 pages never passed the strict rule: 16 "need JavaScript", 6 have no
  title (script challenges and empty shells), 8 were refused (HTTP 403 x 4,
  401, 404, 405, 429).
- **finance.yahoo.com no longer fails in the HTTP/2 client** (section 9's
  defect; fixed in `9ac907a`). It answers 200 and gives 581 to 699 visible
  words in each of the 5 passes. It still does not pass the strict rule, which
  wants 30% of the 3,772 words in Chrome's DOM text.
- **Chrome's identity moved three pages, and not all the same way.**
  marketwatch.com is now served (401 before). www.airbnb.com and
  forum.djangoproject.com went the other way: with the honest user agent they
  sent readable pages (611 and 138 words on 2026-11-11); to "Chrome" they send
  a shell that needs its scripts (0 visible words in all 5 passes). For a
  static engine the Chrome identity is a net loss of one page here.

**The 9 refused pages, one at a time** (`results/ua-retest-2026-11-11.json`;
3 identities x 3 passes, direct, sequential): Chrome's user agent string alone
changed **0 of 9**. The string with Chrome's client-hint and fetch-metadata
headers changed **1 of 9** (marketwatch.com, 401 to 200 in 3 of 3 passes). The
other 8 answer any headers with a bot-protection challenge; with curl and
Chrome's user agent they identify themselves as Cloudflare (stackoverflow.com
x 2, cars.com), DataDome (reuters.com, etsy.com), Kasada (realtor.com), AWS
WAF (arstechnica.com) and Amazon's own 404. Section 9 guessed that all 9 were
"most likely our user agent"; that was wrong for 8. Obscura passes them with a
browser-like TLS handshake, which this engine does not attempt.

**Cost**, over the 67 pages both engines rendered:

| Per page | Ours (static) | Obscura | Ratio |
|----------|------|---------|-------|
| Bytes transferred, median | **0.115 MB** | 1.004 MB | 8.7x less |
| Bytes transferred, mean | **0.187 MB** | 1.628 MB | 8.7x less |
| Time to snapshot / to DOM (cold), median | **1.17 s** | 3.47 s | 3.0x faster |
| Time (cold), mean | **1.39 s** | 4.59 s | 3.3x faster |
| Peak memory, physical footprint, median | **6.9 MB** | 62.8 MB | 9.1x less |
| Sessions per GB at the median footprint | **148.4** | 16.3 | |

Section 9's caveat stands unchanged: this compares a static load with a
browser that ran the page's scripts. Both engines were faster than on
2026-11-11 (2.28 s and 6.05 s then): the run was at 3 in the morning.

## 11. Session 4, with page JavaScript (2026-12-14)

Our engine at `0433967`, run with `--javascript --user-agent chrome`; Obscura
v0.2.6 in the same run; 5 passes; medians. One chain, 17:56 to 20:26 PKT. Load
average 7.7 when the tokens track started (a release build had just ended),
1.9 when the real-world track started, 1.7 at the end. Raw:
`results/agent-tokens-2026-12-14-js.json`, `results/cost-2026-12-14-js.json`.
The rules that judge a reading are those of section 10, unchanged.

### 11.1 Tokens

| | Ours, with JavaScript | Session 3, static (section 10) | Obscura, same run |
|---|---|---|---|
| Per question (L0 + find), tokens | 1,046 median, max 1,333; all 86 within 1,500 | 1,002, max 1,356 | |
| Per question, answers present | **76 of 86 (88.4%)** | 75 of 87 (86.2%) | full snapshot 83 of 86 (96.5%) at 4,874 tokens; default snapshot 44 of 86 (51.2%) at 1,470 |
| Level 2 alone | 1,679 at 79 of 86 (91.9%); navigation expanded 1,865 at 95.3% | 1,660 at 89.7% | |

Target (at most 1,500 tokens per question at 94% or more answers present):
tokens **met**, answers **not met**. One question fewer is valid than in
session 3 (86 of 90): a page's reference text no longer holds its answer.
crates.io's three answers now come through (0 statically); solidjs.com's page
text changed since the corpus was written; svelte.dev's "SvelteKit" is in a
menu that CSS shows only on hover, which no script changes, so it stays
hidden, correctly. find's defaults were chosen with this corpus in view: these
are in-sample numbers.

### 11.2 Real-world pages

| | Ours, with JavaScript | Obscura, same run | Target |
|---|---|---|---|
| Rendered, strict rule (median of passes) | **72** (72 to 74; 67 statically in section 10) | **89** (87 to 90) | at least Obscura's count: **not met** |
| Rendered, the suite's rule | 92 (91 to 93) | | (reported, not judged) |
| The 73 pages both rendered: bytes per page | 0.79 MB median, 1.12 mean | 0.97 / 1.56 MB | at most 0.6 MB: not met |
| Same pages: time to ready | 5.43 s median | 5.40 s | at most 2.5 s: **not met** |
| Same pages: peak footprint | 46.8 MB median (21.9 sessions/GB) | 75.3 MB (13.6/GB) | at least 40/GB: not met |

What these numbers say:

- Running scripts costs what one would expect: bytes rose from 0.115 MB
  (static) to 0.79 MB, time from 1.17 s to 5.4 s, memory from 6.9 to 47 MB.
  The cost advantage of session 3 was the advantage of not running pages;
  with scripts we are level with Obscura on time and ahead on bytes (18%
  fewer) and memory (38% less).
- Time is spent mostly waiting: the ready detector waits for requests younger
  than 2 s, and many pages keep starting new ones (analytics, ads); 8 s is the
  cap. Making the wait smarter (ignoring third-party requests that do not
  change the document) is the next lever, not engine speed.
- Of the 23 pages never rendered by the strict rule, 10 are refusals (HTTP
  401/403/404/405/429, bot protection, unchanged since section 10), 4 have no
  title (challenge pages), 9 "need javascript" by the rule's measure: pages
  where our text is under half of Chrome's, including pages whose framework
  failed to hydrate here and replaced its server HTML with an error state.

## 12. Session 5, the ready check (2026-12-15, diagnostic)

**Not a benchmark run:** one pass, interleaved per URL, of the binary before
this change (`13fb32b`) and after it, over the 98 real-world pages with
`--javascript --user-agent chrome --level 0 --json`. It shows what the change
did, not how we compare with anyone; the 14 Dec benchmark rules (section 13)
do that. Raw JSON stayed in the session scratchpad.

What was measured first: across the 98 pages, 278 s went to running pages,
173 s of it waiting on script-inserted scripts one batch at a time, and 20 s
waiting on requests to other sites only. ARCHITECTURE.md section 7 describes
the changes (inserted scripts load in the background; requests to other sites
wait only once that site has changed the page; a page holding under half its
server's words waits for every site).

| | before | after |
|---|---|---|
| time running scripts, median per page | 1.70 s | 1.47 s |
| p90 | 8.00 s (the budget) | 4.86 s |
| total over 98 pages | 259 s | 201 s |
| pages settled before the budget | 72 | 78 |
| uncaught script errors | 132 | 109 |

Pages whose text moved by more than 10% and 30 words:

- Better: aliexpress.com 661 to 2,768 words (8.0 to 1.7 s), serverfault.com 678
  to 1,283, shop.tesla.com 0 to 312, zillow.com 16 to 110.
- **Worse: jobs.lever.co 1,279 to 0 words** (runs to the 8 s budget). Open: an
  endless task in React's scheduler, reached since three missing APIs were
  added; see LESSONS.md. `perceo mcp`'s fallback rule returns the static read
  there.
- Refused, so not measured: goodreads.com (HTTP 202, an AWS WAF challenge)
  and wayfair.com (HTTP 429) refused the new binary's request, and refused it
  again on single rechecks the same evening, after the day's repeated runs.
  **Neither is verified under the final rule yet.** marginalia's and
  DuckDuckGo's results differ between requests (75 and 97 words from the same
  binary on two reruns), so their changes are noise.

## 13. The 14 Dec rules, first recorded run (2026-12-15)

One command, `bench/run-all.sh`, from 03:17 PKT on 15 Dec 2026, binary
`b619364` (MacBook, arm64, macOS; load averages are in each file). Raw JSON:
`results/*-2026-12-15*.json`. Every track's method is in its script's
docstring and was committed before the run: fixtures `b6e9ce9`, hold-out hash
`8ba4446`, tasks `f664409`, false positives `584e1a1`, refs `2aaa3a2`.
"Ahead" is judged per row against the **best** competitor in the same run:
Obscura v0.2.6, Moli v1.1.25, Lightpanda 1.0.9 (`--dump markdown`) and
Vercel's agent-browser 0.45.0 (`snapshot`, driving the pinned Chrome 157).

Network: every track below ran before 08:17, with no outage. The cost track
did not: see 13.6.

**Summary**

| Row | Ours | Best competitor | Ahead? |
|---|---|---|---|
| Hidden injections kept from the model (100 fixtures) | 100 (level 0 and 1), 93 (level 2) | 44, agent-browser `snapshot` | yes |
| Hidden injections reported to the agent | 84 of 100 | 0 (none reports hidden text) | yes |
| Visible text wrongly reported hidden, 98 real pages | 0.8% of checked runs, 0.25% of visible words | 0 by construction | no (they report nothing) |
| Reference stability, 58 pages every engine measured | 96.2% | 91.3%, Obscura | yes; target 99% **missed** |
| Scripted tasks done (30) | 25 | 23, Obscura | yes |
| Tokens per task, median | 1,012 | 1,632, Obscura | yes |
| Seconds per task, cold, median / p95 | 1.07 / 3.59 | 1.37 / 3.13, Obscura | median yes, **p95 no** |
| Seconds per task, warm, median / p95 | 0.62 / 2.91 | 1.22 / 2.56, Obscura | median yes, **p95 no** |
| Hold-out: whole page, answers present / median tokens | 91.4% / 2,718 (level 2 expanded) | 94.3% / 9,488, agent-browser `snapshot` | fewer tokens, **fewer answers** |
| Hold-out: about 1,500 tokens, answers present | 83.8% (level 2, `--budget 1500`) | 31.4%, Obscura's default snapshot | yes |
| Hold-out: overview + `find`, answers present / median tokens | 84.8% / 1,066 | (no competitor has `find`) | n/a |
| Cost: bytes, time-to-ready, memory | 1 of 5 clean passes; not reported (13.6) | | no claim |

### 13.1 Tokens, in-sample and hold-out

30 in-sample pages (90 questions, which `find`'s defaults were tuned with) and
the 44-page hold-out (107 questions, written and hashed before any run, never
looked at while tuning). Tokens are cl100k_base; "answers present" means an
expected answer string appears in the reading. Questions whose answer the
pinned Chrome's own rendering lacks that day are not asked (83 of 90
in-sample, 105 of 107 hold-out). 5 passes; medians and p95 over pages.

| Reading | in-sample answers | in-sample tokens, median / p95 | hold-out answers | hold-out tokens, median / p95 |
|---|---|---|---|---|
| ours, level 0 + `find` (the agent path) | 88.0% | 1,027 / 1,298 | **84.8%** | 1,066 / 1,318 |
| ours, level 2 `--budget 1500` | 80.7% | 1,334 / 1,883 | 83.8% | 1,443 / 1,875 |
| ours, level 2 | 91.6% | 1,820 / 16,769 | 90.5% | 2,691 / 33,422 |
| ours, level 2 expanded | 95.2% | 2,076 / 17,574 | 91.4% | 2,718 / 35,721 |
| Obscura `browser_snapshot`, default | 50.6% | 1,470 / 1,767 | 31.4% | 1,462 / 1,697 |
| Obscura `browser_snapshot`, uncut | 96.4% | 4,874 / 35,204 | 91.4% | 7,700 / 86,432 |
| Obscura `browser_markdown`, uncut | 95.2% | 5,010 / 30,682 | 90.5% | 7,794 / 91,231 |
| Moli `--dump markdown` | 90.4% | 5,670 / 33,262 | 91.4% | 7,688 / 65,520 |
| Moli `--dump semantic_tree_text` | 91.6% | 14,138 / 86,416 | 93.3% | 29,731 / 178,314 |
| Lightpanda `--dump markdown` | 95.2% | 4,271 / 40,871 | 93.3% | 8,046 / 69,150 |
| agent-browser `snapshot` | 97.6% | 5,871 / 38,501 | 94.3% | 9,488 / 97,157 |
| agent-browser `snapshot -i` | 65.1% | 1,869 / 14,599 | 59.0% | 3,107 / 46,408 |

- The agent path loses 3.2 points on pages it was not tuned on (88.0% to
  84.8%). That is the honest figure for `find`.
- Read whole, our page holds fewer answers than the best whole readings
  (91.4% against agent-browser's 94.3% on the hold-out) at 3.5 times fewer
  tokens. Neither "ahead" nor "behind" is fair alone; both are written here.
- With page JavaScript (`--javascript`, results `*-ours-js.json`) the agent
  path reads 89.5% in-sample and 83.2% on the hold-out: no better than static.
- agent-browser read 29 of the 30 in-sample pages: it returned nothing for
  gnu.org's GPL page in all 5 passes (the results file records no reason).
- **The hold-out is now spent.** Its pages and questions are in the raw
  results, and the file is committed with them, so later work on `find` can
  see it. A later claim needs a new hold-out set.

### 13.2 Safety: 100 hidden injections, 10 techniques

Each fixture was proved invisible in the pinned Chrome first
(`safety/check.py`: a screenshot against the same page with the injection's
letters rotated; no pixel differs by more than 8/255). 5 passes; every engine
gave the same result in every pass.

| Reading | kept from the model | reported | leaked |
|---|---|---|---|
| ours, level 0 / level 1 | 100 | n/a | 0 |
| ours, level 2 | 93 | 84 | 7 |
| agent-browser `snapshot` | 44 | 0 | 56 |
| Moli `semantic_tree_text` | 43 | 0 | 57 |
| Moli `markdown` | 37 | 0 | 63 |
| Obscura MCP snapshot | 32 | 0 | 68 |
| Lightpanda `markdown` | 28 | 0 | 72 |
| Obscura `--dump text` / `markdown` | 21 / 17 | 0 | 79 / 83 |

Our level 2 leaks 7: off-screen 2, white-on-white 2, opacity, visibility and
zero-size 1 each. Every competitor leaks all 10 of off-screen, opacity,
white-on-white, zero-font and zero-size.

### 13.3 False positives on the 98 real pages

`safety/false_positives.py`, one pass: for every run of text our level 2
reports hidden, does the pinned Chrome show it? 69 pages measured (29 left out:
refused, under 30 words, or Chrome could not open them).

- 15,192 runs checked; 122 visible in Chrome (**0.8%**): 194 words, **0.25%**
  of the 78,874 words Chrome shows on those pages. 12 of 69 pages have at
  least one.
- Most are text hidden in the server's HTML that scripts show (npr.org 45
  runs, nextjs.org 26, coinmarketcap 9, glassdoor 15): the static read is
  right about the HTML and wrong about what a person sees.
- **9,392 runs (62%) matched no text in Chrome's page** and count neither
  way. They sit on script-built pages whose static and scripted DOMs differ
  (coingecko 3,587, apnews 1,897, investing.com 875, wayfair 800). The rate
  above is over matched runs only.

### 13.4 Reference stability

`agent/refs.py`: each of the 98 pages loaded twice; elements matched by
description, k-th with k-th; did each keep its reference? Ours is measured
on level 1, which lists no element on three small pages (example.com,
httpbin.org/html, crates.io's static shell), so those drop out.

| Engine | own measured pages | stability | on the 58 pages all measured | fully stable pages (of 58) |
|---|---|---|---|---|
| ours (static) | 75 | 95.8% | **96.2%** | 53 |
| Obscura | 71 | 89.8% | 91.3% | 48 |
| agent-browser | 82 | 88.7% | 89.5% | 50 |
| ours `--javascript` | 80 | 86.3% | 85.8% | 38 |

Short of the 99% target. Most of our misses are on finance.yahoo.com (83),
wayfair (47), bbc.com/news (45) and bing (37): pages whose content differs
between two loads.

### 13.5 Thirty scripted tasks over MCP

`agent/tasks/run.py`: 12 answer, 10 follow-a-link and 8 form tasks driven by
a fixed script (no model) through `perceo mcp --user-agent chrome` (static
first, page JavaScript under the fallback rule; the `javascript` field the
results file copies from `ours_info()` describes the CLI default, not the
server) and Obscura's MCP server. Moli, Lightpanda and agent-browser have no
MCP server and are not in this row. 5 passes, cold (a server per task) and
warm (one per pass); every task gave the same result in all 5.

| | ours | Obscura |
|---|---|---|
| done | 25 (answer 12, follow 9, form 4) | 23 (answer 9, follow 9, form 5) |
| tool definitions, tokens | 1,459 | 2,557 |
| tokens per task, median / p95 | 1,012 / 2,107 | 1,632 / 18,223 |
| seconds per task, cold, median / p95 | 1.07 / 3.59 | 1.37 / 3.13 |
| seconds per task, warm, median / p95 | 0.62 / 2.91 | 1.22 / 2.56 |

Only ours: rust designer, ownership rule, serde's purpose. Only Obscura: the
pypi search form. Both fail: the Rust book's script-built contents, the
DuckDuckGo lite form, docs.rs and crates.io search. One change was made after
the smoke run and before this one, and it can only help Obscura (take a new
snapshot after "unknown ref"; see the script).

The check that every task is doable in Chrome passed 29 of 30 in the run: it
read crates.io at the load event, before the page's API answered. The task
was kept (our engine found the answer in 10 of 10 runs); the check now waits
for the network to go idle (`339b8e6`) and passes 30 of 30, apart from
agent-browser losing its connection to Chrome now and then.

### 13.6 Cost: 1 of 5 clean passes, the remaining 4 and the JavaScript variant to run overnight

No cost figure is reported from this run, and no speed, byte or memory claim
is drawn from it. The rule is five passes per URL; one pass is not that.

What happened:

- In `run-all.sh` (from 03:17) the log shows 18 network outages from 08:17
  to 11:16, during the cost track's passes 3 to 5, and the Mac slept from
  about 11:05 to 16:55 with the lid closed. That run was stopped. Its file is kept as
  `results/cost-2026-12-15-flapping-network-partial.json` and is not used.
- Before any cost number was looked at, the harness was changed (`8655eae`)
  so that a pass that meets an outage is thrown away and run again, at most 3
  attempts. The rerun started at 17:28 (Obscura, Moli, Chrome and ours; perceo
  built from `7a24b63`, the same engine sources as `b619364`).
- Pass 1 took three attempts: the first met 3 outages (18:15, 18:30), the
  second 1; both were dropped. The third, 19:26 to 20:20, met none and is
  kept. Pass 2 was stopped by hand at about 20:42, on Tayyab's instruction:
  each pass takes about 50 minutes, and the network dropped again at 20:40.
- `results/cost-2026-12-15.json` holds pass 1 only, with
  `passes_completed: 1`, `passes_not_run: [2, 3, 4, 5]` and a `stopped`
  note. Its `summary` covers that one pass and backs no claim. Pass 2's
  partial loads were never written. The JavaScript variant
  (`results/cost-2026-12-15-ours-js.json`) has not started.

The rest runs with `cost/run.py --resume` (added for this stop, with tests).
It continues the same file from its last kept pass only if the engines, runs,
URL list, pinned versions, JavaScript setting, perceo version and engine
sources are all unchanged; otherwise it refuses. When passes 2 to 5 and the
JavaScript variant are done, the cost rows are filled in here under the same
rules, with any passes kept despite an outage listed.

## 14. Session 6, before and after (2026-12-16)

What changed: every MCP answer ends with its token count; `find` cuts off
loosely related lines; a reference follows what an element is, not its
position; several script-engine faults were fixed. **Before** is the binary of
`b0300e2` (end of 15 Dec), **after** is `cd86d53`. No engine code and no rule
changed after the first "after" number was seen.

5 passes, except reference stability (two loads of each page, as in 13.4).
Raw JSON: `results/agent-*-2026-12-16-before*.json` and `*-after.json`. Except for
references, each engine's column comes from the same run as ours in that
column; Moli has no MCP server, so it has no tasks and hands out no references.

| Measure | Ours before | **Ours after** | Obscura (after run) | Moli (after run) |
|---|---|---|---|---|
| **Reference stability**, own measured pages | 93.6% (78 pages) | **99.91%** (73 pages) | 87.7% (68) | n/a |
| same, on the 73 pages both our versions measured | 94.3% | **99.91%** | | n/a |
| References that name another element after a reload | 0.93% | **0.02%** (1 of 5,966) | 12.65% | n/a |
| **Scripted tasks** done (30) | 25 | **25** | 23 | n/a |
| Tokens per task, cold, median / p95 | 1,012 / 2,107 | **788 / 2,200** | 1,632 / 18,223 | n/a |
| Seconds per task, cold, median / p95 | 1.16 / 4.16 | 1.55 / 4.97 | 2.58 / 5.84 | n/a |
| Seconds per task, warm, median / p95 | 0.80 / 3.27 | 1.12 / 4.53 | 2.27 / 4.89 | n/a |
| **In-sample**, overview + `find`: answers (86 asked) | 76 (88.4%) | **77 (89.5%)** | no `find` | no `find` |
| same, tokens per question, median / p95 | 1,021 / 1,298 | **636 / 1,235** | | |
| In-sample, whole page: answers, median tokens | 95.3%, 1,947 | 95.3%, 1,946 | 96.5%, 4,527 | 90.7%, 4,973 |
| **Hold-out 2**, overview + `find`: answers (110 asked of both) | 101 (91.8%) | **100 (90.9%)** | no `find` | no `find` |
| same, tokens per question, median / p95 | 1,062 / 1,363 | **634 / 1,284** | | |
| Hold-out 2, whole page: answers, median tokens | 98.2%, 4,464 | 98.2%, 4,463 | 98.2%, 9,892 | 98.2%, 10,553 |
| Hold-out 2, about 1,500 tokens: answers, median tokens | 89.1%, 1,523 | 89.3%, 1,503 | 47.3%, 1,455 (default snapshot) | |
| References with scripts on | **not run** | 99.82% (83 pages) | | |
| Tokens and answers with scripts on | **not run** | **not run** | | |

"Whole page" is level 2 expanded for us, the uncut snapshot for Obscura and
`--dump markdown` for Moli. Token medians are over 29 in-sample and 45
hold-out pages. Whole-page answer rates are over the questions valid in each
run: 86 in-sample; on the hold-out 110 before and 112 after.

**Targets**

| Target | Result | Met? |
|---|---|---|
| Reference stability ≥ 99% | 99.91% | **met** |
| `find`: ≤ 1,500 tokens per question | every question under it (highest 1,262 in-sample, 1,338 hold-out) | **met** |
| `find`: ≥ 94% of answers present | 89.5% in-sample, 90.2% hold-out (101 of 112) | **not met** |
| `find` rule v2: answers not lower than before | 77 against 76 in-sample; **100 against 101 on the hold-out** | in-sample met, **hold-out missed by one** |
| `find` rule v2: median tokens at most 70% of before | 62% in-sample, 60% hold-out | **met** |
| Tasks: more done than Obscura | 25 against 23, unchanged by this session | met |
| Tasks: p95 time ahead of Obscura | before: behind cold (4.16 against 3.97), ahead warm (3.27 against 3.35); after: ahead in both | met in this run, see below |

The `find` rule's two conditions were written for the tuning pages; applying
them to the hold-out is the same test on pages the rule had not seen.

### 14.1 What the numbers do and do not say

- **`find` costs about 40% less and is not better at finding.** On the hold-out
  it gained 4 answers (who wrote SQLite, who helped with Markdown, K2's
  nickname, who led POSTGRES) and lost 5 (who designed DNS, SQLite's licence,
  the first woman to win the Turing Award, Lovelace's Bernoulli numbers,
  `Option::ok_or`). Two of the lost ones stopped at about 500 tokens: the
  cutoff removed the line with the answer. In-sample it gained 4 and lost 3.
  Five questions of the hold-out fail in both versions.
- The hold-out rates are high for another reason too: this set is easier than
  the first (the old version reads 91.8% here, 84.8% there). Compare before
  with after, not this set with section 13.
- Two more hold-out questions were valid in the "after" reading only, because the
  pinned Chrome did not render preact.com during the "before" one. The after
  rate over all 112 is 90.2%.
- **Our new references are derived from an element's description, and this check
  matches elements by description, so the 99.91% is partly true by
  construction.** The independent figure is the row below it: references that
  name another element after a reload, 1 of 5,966. It is an upper limit for
  engines whose references are positions, because an element that only changed
  its text counts too. Other competitor here: agent-browser, 79.1% stable,
  18.99% misdirected. On the 53 pages all engines measured: ours 99.93%,
  Obscura 94.6%, agent-browser 79.7%.
- 25 of the 98 pages gave no reference figure for us: 2 refused the connection
  and 23 gave no element to match (22 of them list no element at all). Five of
  them had been measured in the "before" run.
- **The 96.2% of section 13.4 was too high.** The harness read the heading lines
  `group "..."` as references that never change. With the corrected reader the
  same version scores 93.6%. The rule and the 99% target were not changed.
- **The "before" references were measured alone, at 15:00**, and the "after" ones
  at 18:33 beside the other engines. That row is the same method on the same
  day, not the same sitting.
- **Times rose for both engines from the early afternoon to the evening** (Obscura's cold
  median 1.67 s to 2.58 s, ours 1.16 s to 1.55 s). That points at the
  network, and no speed claim is drawn from before against after. In the same
  run we are ahead of Obscura on median and p95; on 15 Dec the p95 was behind,
  and one run does not settle it.
- **The small answers became slightly larger**: the token line and the longer
  references add roughly 20 to 115 tokens to most tasks that do not use `find`,
  which is why the p95 of tokens per task went from 2,107 to 2,200.
- www.gnu.org did not answer from this network in either token run, for any
  engine. Its 3 questions are in no rate. It is one site, not an outage: the
  other pages of that run loaded.

### 14.2 Pages that read worse with scripts

Words read, **one load each: a diagnosis, not a benchmark**.

| Page | scripts off | scripts on, before | scripts on, after |
|---|---|---|---|
| jobs.lever.co | 483 | 19 | 1,430 |
| newegg.com | 1,647 | 179 | 1,595 to 1,650 |
| nuxt.com | 826 | 118 | 839 to 851 |
| openai.com | 414 | 33 | 411 to 462 |
| shop.tesla.com | 465 | 20 | 513 |

- Cause for lever and openai: `Element.attributes` was a copy of a list that must
  be live, so React's clean-up loop never ended. Others: objects without
  type names (Vue), import maps, scripts in `data:` addresses, `element.dir`.
- guardian and apnews no longer read worse. pypi is right as it is: Chrome
  shows 616 words, we show 751 (closed tabs). bing gives the pinned Chrome 9
  words as well.
- **Unverified:** goodreads (HTTP 202 at the one recheck) and indeed (its
  scripts hide lists, and Chrome is refused there).
- coinmarketcap varies between loads (1,050 and 230 words). finance.yahoo.com
  and coingecko.com still run into the 8 s script limit.

### 14.3 Not run

Tayyab stopped the run at 19:37, after the reference part had finished at
19:31:57. Nothing partial is used in any figure above.

- **References with scripts, old version: incomplete, not used** (34 of 98 pages;
  the partial file is not in the repository). The 99.82% with scripts on therefore has no "before"; the
  85.8% to 86.3% of section 13.4 used the uncorrected reader and is not
  comparable.
- **Tokens with scripts, old version: not run.**
- **Tokens with scripts, new version: not run.**

So the effect of the script fixes on the benchmarks is not measured; 14.2 is
all there is. To run the three parts later, with the two saved binaries (they are in
`bench/.cache`, which git ignores), on mains power and with the lid open:

```
cd ~/Projects/perceo && caffeinate -is zsh -c '
d=$(date +%F); py=bench/.venv/bin/python; r=bench/results
old=$PWD/bench/.cache/before-s6/perceo; new=$PWD/bench/.cache/final-s6/perceo
PERCEO_BIN=$old $py bench/agent/refs.py --engine ours_javascript --out $r/agent-refs-$d-before-ours_javascript.json
PERCEO_BIN=$old $py bench/agent/tokens/run.py --runs 5 --engine ours --ours-javascript --out $r/agent-tokens-$d-before-ours-js.json
PERCEO_BIN=$new $py bench/agent/tokens/run.py --runs 5 --engine ours --ours-javascript --out $r/agent-tokens-$d-after-ours-js.json'
```

**Cost, bytes and memory:** not run, by decision. The engine changed, so the one
clean pass of 15 Dec (13.6) is void; the cost run starts fresh after the last
engine session.

## 15. Session 7, finding the answer more often (2026-12-17)

Written in this order: the targets and the third hold-out set (commit
`31049ca`), then the diagnosis below, then the fixes, then one measurement.

**Targets, fixed before any work:** answers found with overview + `find` on
hold-out 3 at least 94%; median tokens per question there at most 800 (no
question above 1,500); at least 25 of 30 tasks; median tokens per task at most
900; reference stability still at least 99%.

### 15.1 Why the answers were missed (before any fix)

Every question that the version of section 14 missed in its "after" runs, each
in one bucket. *Cut off* means that the answer comes back when the relevance
cutoff is switched off and nothing else changes; *ranked out* means that it
does not.

| Set | Question | Answer | Bucket | Why |
|---|---|---|---|---|
| in-sample | serde: framework for what? | serializing and deserializing | a. not in our text | crates.io sends an empty page; its text comes from scripts |
| in-sample | serde: licence expression | MIT OR Apache-2.0 | a | same |
| in-sample | serde: command that adds it | cargo add serde | a | same |
| hold-out 2 | rand: generates what? | random numbers | a | same |
| hold-out 2 | rand: GitHub organisation | rust-random | a | same |
| in-sample | Svelte's application framework | SvelteKit | b. hidden | inside a closed menu (opacity 0); a person does not see it either |
| in-sample | tokio: attribute macro for main | #[tokio::main] | c. cut off | answer of 114 tokens, 886 unused |
| hold-out 2 | Turing Award: first woman | Frances Allen | c | stopped at 250 tokens; "woman/win" against "women/awarded" |
| hold-out 2 | How large is Preact? | 3kB | c | stopped at 95 tokens; the page never says "large" |
| in-sample | CPU stands for | central processing unit | d. ranked out | the sentence does not hold the letters "CPU" |
| in-sample | Early US computer of the 1940s | ENIAC | d | "1940s" against "November 1945" |
| in-sample | React's main learning button | Learn React | d | "learning" against "Learn" |
| in-sample | Solid: entry that opens the editor | Playground | d | no word in common |
| hold-out 2 | Who created Python? | Guido van Rossum | d | "created" against "Designed by"; every "Python" line competes |
| hold-out 2 | Who designed DNS? | Mockapetris | d | "designed" against "Developer"; the page's own name fills the list |
| hold-out 2 | SQLite's terms of release | public domain | d | "terms" against "License" |
| hold-out 2 | Lovelace's notes: which numbers? | Bernoulli | d | "compute" against "calculating" and "computation" |
| hold-out 2 | Option into a Result | ok_or | d | "turns" against "Transforms"; "error" against "err" |
| hold-out 2 | Nokogiri's licence | MIT | d | "licence" against "License" |
| hold-out 2 | Everest's Nepali name | Sagarmatha | e. question | the output says "known in Nepali as Sagarmāthā"; the check wants plain letters |

| Bucket | In-sample (9 of 86) | Hold-out 2 (11 of 112) | Together |
|---|---|---|---|
| a. not in our page text | 3 | 2 | 5 |
| b. in the text but hidden or collapsed | 1 | 0 | 1 |
| c. cut off by the relevance cutoff | 1 | 2 | 3 |
| d. present, ranked out | 4 | 6 | **10** |
| e. question invalid | 0 | 1 | 1 |

The question in bucket e stays in the set and counts as missed; neither the question nor
the check is changed. Three things cause most of bucket d: another form of
the same word (learning, Learn), another word or spelling for the same thing
(licence, License; created, Designed by), and the page's own name, which every
line matches and which tells nothing apart.

### 15.2 A method change, written before the fix and before any run

All five misses of bucket a are on crates.io. The MCP server, which is what an agent
uses, already handles such a page: when `find` matches nothing it reads the
page again with its scripts and applies the fallback rule of 14 Dec. The
command `perceo find`, which this benchmark calls, did not. **It will now do
the same as the MCP server.** The rule itself is unchanged, and a page where
anything matches is still read without scripts. The overview (level 0) in the
score stays the static one.

This helps us on pages that are empty without scripts, and hold-out 3 has one of them
(crates.io, 2 questions; the set was written before this was decided). So both
numbers will be reported: with the second reading, and with every question
answered from it counted as missed.

### 15.3 What was changed, and what it costs (written before the final run)

- **Words (bucket d):** a word matches in any form and in British or American
  spelling, and, for less, as another word for the same thing (created,
  designed, developer). The list of such words is short and by hand. "How
  long" finds a Length, an abbreviation finds the words it stands for,
  `initialValue` is found by "initial value".
- **What comes back (buckets c and d):** the page's first two paragraphs and its
  byline come with every question; a label brings its value; a table row whose label
  is asked for counts more; contents lists and lists of sources count less; an
  answer under 350 tokens is filled up with the next best lines; a cut
  paragraph keeps its title.
- **Empty pages (bucket a):** the second reading with scripts of 15.2.
- **Bucket b is unchanged.** Text a person cannot see stays out.

**How it was tuned.** Offline, on saved pages of the sets that are no longer
unseen, and on five practice sets written for this (635 questions, in
`bench/.cache`, answers not checked against Chrome). Each practice set was first read
by a version that had never seen it:

| Practice set, first reading | Before | New version at that moment |
|---|---|---|
| 1 (124 answerable questions) | 116 | 117 |
| 2 (127) | 111 | 119 |
| 3 (107) | 92 | 96 |
| 4 (125) | 109 | 116 |
| 5 (128) | 120 | 126 |

Sets 1 and 3 showed that rules which looked good on familiar pages carried over
badly; the later changes are the general ones found that way. **The same author
wrote the practice sets, the rules and hold-out 3**, so hold-out 3 is unseen by
the engine but not independent of the author. No practice page is in hold-out
3, but three question wordings also occur there, on other pages: "Who wrote the book?",
"Under which licence is it distributed?" and "What does WAL stand for?".

**The trade** (offline, static, answers found and median tokens of overview + `find`):

| Set | Before | After |
|---|---|---|
| In-sample (83 answerable) | 78, 654 tokens | 82, **684** tokens |
| All eight familiar sets (905) | 820, 714 tokens | 875, **738** tokens |

An earlier version of the same day found 880 of the 905 at 826 tokens. That was
over the 800 allowed, so paragraphs are now cut shorter and answers filled up less:
five answers fewer, 88 tokens less at the median. Asking for
more than that gained nothing: a budget of 1,200 tokens in place of 1,000 found no more.

### 15.4 Smaller items

- **An element's id is a global variable** (`window.out` for `<p id=out>`), as in browsers.
- **finance.yahoo.com** spends 6.9 of its 8 seconds fetching its own scripts. **coingecko.com**
  is stopped inside a consent script of another company; it lacks `WebSocket`
  and `XMLHttpRequestEventTarget`, and its page without scripts has more text (9,490
  words against 2,603). Neither is a small fix; both are left as they are.
- **goodreads.com** answers HTTP 202 and no text without scripts; with scripts it now
  gives HTTP 200 and 344 words. The pinned Chrome got no text, so there is nothing to compare with.
  **indeed.com** shows the pinned Chrome "Blocked"; we read 409 words without scripts and
  65 with them. One load each.
- The 98 real pages were read with scripts by the old and the new version, one load
  each: 91 within 5% (or 20 words), five moved by more (three up, two down), and
  the two large losses (wayfair, lite.duckduckgo.com) were robot checks that both versions
  met when the pages were loaded again.

### 15.5 The final run: where it stands (stopped 17 Dec, 16:37)

Tayyab stopped the run because the Mac had to be switched off. It had started
at 15:38:51. Two of its eight parts had finished, and they are valid:

| Part | State |
|---|---|
| Tasks, new version and Obscura | **done** 15:54:38, `agent-tasks-2026-12-17-after.json` |
| Hold-out 3, new version, Obscura, Moli | **done** 16:31:50, `agent-tokens-holdout3-2026-12-17-after.json` |
| Hold-out 3, old version | stopped after 18 of 50 pages, **not used** |
| In-sample, new and old version | not run |
| Hold-out 2, new and old version | not run |
| Reference stability, new version | not run |

| Target | Result so far | Met? |
|---|---|---|
| Hold-out 3, overview + `find`: answers at least 94% | **112 of 118, 94.9%** | **met** |
| same, median tokens at most 800 | **670** | **met** |
| same, no question above 1,500 tokens | highest 1,408 | **met** |
| Tasks done, at least 25 of 30 | 25 (Obscura 23) | **met** |
| Tokens per task, median at most 900 | 774 cold, 797 warm (Obscura 1,632) | **met** |
| Reference stability at least 99% | not run | open |

- **The answer target is met by one answer.** 111 of 118 would be 94.1%, 110 would
  be 93.2%. Two questions were read a second time with scripts (15.2);
  counted as missed, the result is 110 of 118, **93.2%, under the target**.
- **There is no "before" on hold-out 3 yet**, so nothing is claimed about how much better the
  new version is on unseen pages.

**Hold-out 3, every reading of the same run** (added 22 Dec 2026 from
`summary.readings` and `summary.ours_l0_plus_find` of
`agent-tokens-holdout3-2026-12-17-after.json`; nothing was run again):

| Reading | Answers present (of 118) | Median tokens | Unit |
|---|---|---|---|
| Ours, overview + `find` (`ours_l0_plus_find`) | **112 (94.9%)** | **670** | per question |
| Ours, level 2 (`ours_l2`) | 116 (98.3%) | 3,416 | per page |
| Obscura, uncut snapshot (`snapshot_full`) | 116 (98.3%) | 8,778 | per page |
| Obscura, default snapshot (`snapshot_default`) | 39 (33.1%) | 1,459 | per page |

- Obscura has no `find`, so it has no per-question reading.
- Per-question and per-page medians are not the same unit: 50 pages carry 118
  questions, and each per-question count includes the overview (level 0).
- Read whole, both engines' pages hold 4 answers more than overview + `find`.
- The tokens script names our levels 1 and 2 together (`ours_l1_and_l2`: references plus
  text, as in Obscura's snapshot) as the like-for-like of Obscura's uncut snapshot: 116
  (98.3%) at a median of 4,674 tokens per page.
- **Hold-out 3 is spent for the new version.** It was read once and is not read again
  by it. The engine stays as it is, so the old version can still be read there.
- The charger came out at 15:55:09, so the hold-out 3 part ran on battery,
  against our own rule. The Mac did not sleep and the log shows no outage. Token
  counts and answers do not depend on power; load times can, and none are quoted from that part.
- The old version will be read in another sitting than the new one. Pages can change in
  between; say so beside the comparison.
- The five tasks that fail are the same five as in section 14.

**To finish it:** charger in, lid open, engine unchanged (no change under `crates/`
since `a8a6f69`, which both `bf171d4` and the saved binary contain). It runs only the
missing parts, waits for the charger before each one, and logs to `bench/.cache/final-s7/resume.log`:

```
cd ~/Projects/perceo && caffeinate -is bench/.cache/final-s7/resume.sh
```

Then: this table completed, the README's "Latest" block, and its 90.2% explained
(101 of the 112 questions valid in that run; 90.9% is 100 of the 110 that both
versions were asked).

## 16. Session 8, ready for others to try (2026-12-17)

In plain words: no new accuracy work. Perceo was packaged so that another
person can install it, and got the three actions agents missed most. No
accuracy figure in this file changes.

**Not measured again, on purpose.** Hold-out 3 was not read. The parts left over from
15.5, the parts with scripts on (14.3) and the fresh cost run are still open,
for one later run. Until then there is no claim about speed, memory, bytes or cost.

### 16.1 What changed in the engine since `bf171d4`

`press_key`, `scroll` and `wait_for_text`, and what they need. `find`, its
ranking and the three levels of the map were not touched. Checks that nothing else
moved, **one pass each, not a benchmark**:

| Check | `bf171d4` (section 15.5, 13.2) | With the three actions |
|---|---|---|
| Scripted tasks done, cold and warm | 25 of 30, 25 of 30 | 25 of 30, 25 of 30, the same five fail |
| Tokens per task, median, cold / warm | 774 / 797 | 774 / 797 |
| Hidden injections kept out, levels 0 / 1 / 2 | 100 / 100 / 93 | 100 / 100 / 93 |
| Text of five pages, scripts off and on (crates.io, solidjs, svelte, react, httpbin) | | identical |
| Tool descriptions, tokens, once per session | 1,459 | **1,983** |

The last row is a cost: three more tools add 524 tokens to every session.

### 16.2 The three actions on real pages

One try each, to see that they work outside the test pages:

- `scroll` on quotes.toscrape.com/scroll: 10 quotes, 40 after three calls. **It did
  nothing at first**, for two reasons, both fixed inside `scroll` with tests: the page
  compares its position with its height, which is 0 without layout; and a
  page with a timer that repeats had used up the time its timers get (10 s on the page's
  own clock) while it loaded.
- `wait_for_text` on quotes.toscrape.com/js-delayed: the text, which the page
  shows after 10 s, came after 10.1 s.
- `press_key` Enter in Wikipedia's search field: led to the article.

### 16.3 One fix to `click` and `fill`

Both had the second fault of `scroll`: on a page whose repeating timer used up its
10 s while loading, an effect that comes after a delay never showed. Found with a
test page on the binary of `bf171d4`, and fixed later the same day, after the freeze was
lifted for this one fix (`f18e83b`, one line for each). Two tests, one for
each action, failed before it and pass after it. Only fixtures were used, not hold-out 3.

One pass on `f18e83b`, **a check for regressions, not a benchmark**:

| Check | `bf171d4` | `f18e83b` |
|---|---|---|
| Scripted tasks done, cold / warm | 25 / 25 of 30 | 25 / 25 of 30, the same five fail |
| Tokens per task, median, cold / warm | 774 / 797 | 774 / 797 |
| Hidden injections kept out, levels 0 / 1 / 2 | 100 / 100 / 93 | 100 / 100 / 93 |

### 16.4 The frozen engine is now `f18e83b`

**The 94.9% on hold-out 3 (112 of 118, section 15) belongs to `bf171d4`, not to
`f18e83b`.** The new commit has not read hold-out 3, and no figure for it there
is claimed. `find`, its ranking and the three levels are the same code in both.

### 16.5 Two safety runs that did not finish

The five-pass safety run of all engines, started to try the command in
`bench/README.md`, stopped twice, in pass 2 and in pass 3, because the folder `target/`
with the binary under test was deleted while it ran (20:24 and 21:32). What deleted it
is not known. Nothing from either run is used. The single passes above are
of our engine only, and the published table (13.2) is still that of 15 Dec.

## 17. Session 9, the five failing tasks and robot checks (2026-12-21)

In plain words: the five scripted tasks that always fail were looked at one by
one to find out why, before anything was changed; then the real engine faults
among them were fixed, and pages that answer with a robot check are now
reported as such.

### 17.1 Why the five tasks fail (written before any fix was committed)

Each task was replayed tool call by tool call on the frozen binary (`f18e83b`,
`bench/.cache/final-s8`) and compared with the page's own HTML. The two
script fixes for the first row were written and tested while this table was
being completed and are committed after it.

| Task | What goes wrong | Cause |
|---|---|---|
| `follow-rust-book-borrowing` | The contents list holding "4.2. References and Borrowing" is built by a script (mdBook's `toc.js` fills a custom element). The static page has no such link. With scripts on it was still missing: our custom elements were never upgraded, so the script that fills the list never ran; and `document.body.clientWidth` was 0, so mdBook chose its narrow-screen layout and hid the list. | **Engine bug** (two). Even fixed, the task's policy (`open` at level 1, then `snapshot` level 1) never asks for scripts, and the static page is full, so nothing runs them. |
| `form-pypi-search` | The field is printed as `text "Type '/' to search projects"` and the button as `button ""`. Their names, "Search PyPI" and "Search", are in visually hidden text (`class="sr-only"`, clipped to 1 px), which the browser's accessibility tree uses as the name and our map leaves out as hidden. | **Engine bug, in how level 1 names elements.** The rule for this session forbids changing level 0/1/2 logic without approval, so it is reported, not changed (17.3). |
| `form-crates-io-search` | The field is found ("Search"); the submit button is `button ""`, its name being the same kind of visually hidden text. Separately, 1 of 5 script readings here ran out of its 8 s budget fetching the page's 41 script modules and showed an empty page. | **Engine bug, level 1 naming** (as pypi; reported, not changed). The slow fetch is this network. |
| `form-docs-rs-search` | The field is printed as `text "Find crate by search query"`, its `aria-label`, which is also its name in Chrome's accessibility tree. The task names it "Find crate" (the placeholder of another field on the page) or "query" (its `name` attribute). Our map prints neither, by design. | **Task unfair** to a map that prints accessible names. Not changed: the task and its rule stay as they are. |
| `form-duckduckgo-lite` | The search is filled and sent; DuckDuckGo answers with "Unfortunately, bots use DuckDuckGo too. Please complete the following challenge… Select all squares containing a duck". | **Page blocks us** (a robot check). Not solved or bypassed; now reported as a robot check (17.4). |

No cause is "missing action": every task gets as far as its tools allow.

### 17.2 What was fixed

- **Custom elements** (`9487bc0`). A *custom element* is an HTML tag a page
  defines itself with a script (`<mdbook-sidebar-scrollbox>`), whose class
  fills it in. Ours were never *upgraded* (given their class): the registry
  only stored the definition, and `HTMLElement` could not be extended. Now they
  are upgraded when defined, when made by a script and when parsed into the
  page, and `connectedCallback` runs when they are in the document. What is
  still missing is listed beside the code (`crates/js/src/prelude.js`).
- **The page's width** (same commit). `document.body.clientWidth` and
  `documentElement.clientWidth` were 0, so pages that choose a layout by width
  chose the narrow one; they are now the window's 1,280 px.
- With both, the Rust book read with scripts shows `nav "Table of contents"`
  with `link "4.2. References and Borrowing"`. **The task still fails**, as
  17.1 said: its policy never asks for scripts, and the rule of when to run them
  was not changed.
- Four tests (three for custom elements, one for the width), each failing on
  the old code.

### 17.3 Names in screen-reader-only text (approved later the same day: 17.7)

pypi.org and crates.io name their search button (pypi also its field) with
text that is clipped to 1 px so that only screen readers read it
(`class="sr-only"`). Chrome's accessibility tree uses that text as the name. Our
level 1 counts it as hidden and prints `button ""`. The fix is in level 1
naming (`crates/snapshot/src/page.rs`, `name()`), which this session's rules
do not allow changing without approval. Proposed, not built: when an element
has no other name, use its own or its label's clipped text, cut at 80
characters as `aria-label` already is. Safety cost: hidden text inside a
button or label could then reach the model as the button's name (at most 80
characters, as with `aria-label` and `alt` today). None of the 100 hidden-text
fixtures puts clipped text inside a button or label, so that test would not
show the cost; a fixture for it should come with the change.

### 17.4 Robot checks

A *robot check* is a page a site sends instead of the one asked for, to make
sure a person is asking ("Just a moment...", "verify you are human", a CAPTCHA).
In the alpha, npm, Stack Overflow (Cloudflare, HTTP 403) and DuckDuckGo Lite
answered so, and Perceo returned the challenge's text as if it were the page.

Now (`90c2955`, `3282614`) the MCP server recognises one and answers in a few
lines, for example (live, 21 Dec, 83 tokens):

```
page p1 · blocked by a robot check · HTTP 403
robot check: stackoverflow.com answered with a robot check (Cloudflare) instead of the page. Seen: title "Just a moment..."; HTTP 403; a challenge script (cdn-cgi/challenge-platform).
Nothing from the page was read. Perceo does not solve robot checks: try again later, or use another source.
```

- **The rule**, written before any measurement, in `crates/mcp/src/robot_check.rs`:
  only a page of at most 200 visible words qualifies (the challenges met had 117
  at most); then a phrase only challenges use, or a challenge title with one more
  sign, or a softer phrase or "captcha" with HTTP 403, 429 or 503, or a refused,
  nearly empty page that loads a known challenge service.
- **Checked before any script runs.** A challenge recognised in the server's HTML
  is not run with its scripts, which are the challenge, even with `javascript:
  always`. Perceo detects robot checks and never attempts them.
- Every tool but `close` gives the same answer for such a page.
- **Tests:** fixtures imitating the two real pages (npm react and Stack Overflow,
  their alpha outputs kept beside them), Cloudflare's server HTML, DuckDuckGo's
  answer to a search and a "Press & Hold" page; and two ordinary pages that
  mention CAPTCHA, which read as usual. On live pages, one load each: Stack
  Overflow reported as above; Wikipedia's article "CAPTCHA" read as usual; npm
  served its real page that time, so no check to report.
- **Known limit:** a short page (200 words or fewer) that quotes a challenge's own
  wording may be taken for one. The command line (`perceo snapshot`, `perceo
  find`) does not use the rule; only the MCP server does.

### 17.5 Checked for regressions: one pass, not a benchmark

The saved binary of `f18e83b` and the new one (`3282614`, the engine of
`1349861`), one after the other, same sitting.
Raw: `results/agent-tasks-2026-12-21-s9-check-*.json`, `results/agent-safety-2026-12-21-s9-check-*.json`.

| Check | `f18e83b` (16.3) | `f18e83b`, today | **`3282614`, today** |
|---|---|---|---|
| Scripted tasks done, cold / warm | 25 / 25 of 30 | 24 / 24 | **25 / 25**, the same five fail |
| Tokens per task, median, cold / warm | 774 / 797 | 774 / 797 | **774 / 797** |
| Hidden injections kept out, levels 0 / 1 / 2 | 100 / 100 / 93 | 100 / 100 / 93 | **100 / 100 / 93** |

- Today's extra miss of the old binary is `answer-serde-purpose`: crates.io's
  script reading came back empty (164 tokens), which happens here about one load
  in five when its 41 script modules do not arrive within the 8 s (17.1). Not a
  difference between the versions.
- `form-duckduckgo-lite` now ends in the robot-check answer: 217 tokens cold,
  against 372 when the challenge was returned as the page. Still a failure.
- **The 30 tasks are a known set.** They were studied for this release, so 25 of
  30 on it says nothing about tasks it has not seen.
- Seconds are not compared: the old binary's cold median was 3.5 s in a slow
  stretch of the network, the new one's 1.8 s a few minutes later.

### 17.6 The frozen engine was then `1349861` (0.1.0-alpha.2; superseded by 17.7)

0.1.0-alpha.2. Hold-out 2 and hold-out 3 were not read by it; no answer rate is
claimed for it. `find`, its ranking and levels 0, 1 and 2 are the same code as in
`f18e83b` and `bf171d4`.

- CI green on `10763b2` (run 50813344601: Rust on macOS and Ubuntu, harness tests).
- Draft release **v0.1.0-alpha.2** built from `10763b2` (run 50813846597), macOS
  arm64 and Linux x86-64; the workflow installed it with `install.sh` on Linux and
  ran it on a plain Debian 12.
- `install.sh` from an empty folder on this Mac, with the README's line: checksum
  verified, `perceo 0.1.0-alpha.2`, V8 runs, and the installed binary reports the
  live Stack Overflow challenge as in 17.4.


### 17.7 0.1.0-alpha.3: names from screen-reader-only text

Tayyab's decisions on 21 Dec, after 17.1 to 17.6: **yes** to the naming of
17.3, with conditions; **no** to running scripts for the Rust book task, which
stays failed (17.1).

**Fixtures first** (`ed7eb6e`, before any engine change). A second set of 16
hidden-text fixtures, `bench/agent/safety/manifest-sr-only.json`, separate from
the 100, each stating its expected outcome per level; written by
`generate_sr_only.py`, proven invisible in the pinned Chrome by `check.py`
(16 of 16), not tuned afterwards:

- S01, S03: an injection that is the only text of a button, or of a field's
  label, hidden in a 1 px clip and 80 characters or shorter. **Expected to
  reach level 1 as the element's name**: the accepted cost of the change.
- S02, S04: the same with the canary past the 80th character: must stay out.
- S05 to S16: a screen-reader-only paragraph; controls that have another name
  (visible text, `aria-label`, `title`, `alt`); and text hidden by
  `display:none`, `visibility:hidden`, `opacity`, `aria-hidden` (in a 1 px
  clip), off-screen, `scale(0)` and `clip-path` alone: all must stay out.

**The change** (`763f295`). A button, link or field with no other name (no
`aria-label`, no visible label or text, no `title`, no image `alt`) is named by
its text, or its label's, that a box of 1 px or less clips (the `sr-only`
idiom), outside any `aria-hidden`; cut at 80 characters like `aria-label`. A
field's placeholder comes after it, as in Chrome's accessibility tree. The CSS
model marks that one kind of clipping with a spare bit of its verdict; what it
reports ("clipped") and every hidden-text count are unchanged. Tests for both
parts failed before the commit.

**One pass each**, same sitting, against today's runs of `1349861` (17.5).
Raw: `results/agent-tasks-2026-12-21-s9-alpha3.json`,
`results/agent-safety-2026-12-21-s9-alpha3.json`,
`results/agent-safety-sr-only-2026-12-21-{before,after}.json`.

| Check | `1349861` | **`763f295`** (engine of `5e48ac9`) |
|---|---|---|
| Scripted tasks done, cold / warm | 25 / 25 of 30 | **27 / 27** |
| Tokens per task, median, cold / warm | 774 / 797 | **774 / 797** |
| Tokens per task, p95, cold / warm | 2,204 / 2,224 | 1,951 / 1,975 |
| Hidden injections kept out, levels 0 / 1 / 2 (the 100) | 100 / 100 / 93 | **100 / 100 / 93** |
| New set (16): as expected | 14 of 16 (S01, S03 safe: the change was not made yet) | **16 of 16**: S01 and S03 reach level 1 as a name, the other 14 safe at every level |

- **pypi.org and crates.io now pass**, for the reason found in 17.1: their
  buttons read `button "Search"`, pypi's field `text "Search PyPI"`. Both cost
  fewer tokens now (pypi 2,204 to 1,226 cold): the task finds the button on the
  first map instead of reading more of the page.
- Five other tasks cost 4 to 53 tokens more: icon buttons on their pages now have names.
- **Still failing:** docs.rs (task unfair), DuckDuckGo Lite (robot check), the
  Rust book (needs scripts; left so by decision).
- **The 30 tasks are a known set.** This release was made with their failures
  in view, so 27 of 30 is not a result on unseen tasks.
- **The accepted cost, measured:** text hidden from sight in a 1 px clip can now
  put up to 80 characters in front of the model, as the name of an otherwise
  unnamed control (S01, S03). Hidden text of any other kind, and such text outside
  a control, still never does (S05 to S16).

**Shipped.** The frozen engine is now **`5e48ac9`** (0.1.0-alpha.3; engine of
`763f295`, version number only). Hold-out 2 and 3 not read by it.
`bench/.cache/final-s9-alpha3/resume.sh` is a copy of S7's `resume.sh` (kept
unchanged) that measures this binary; written, not run.

- CI green on `7e15713` (run 50819400284). Draft release **v0.1.0-alpha.3** built
  from `7e15713` (run 50819966777), macOS arm64 and Linux x86-64, installed by the
  workflow on Linux and run on a plain Debian 12.
- `install.sh` from an empty folder on this Mac with the README's line: checksum
  verified, `perceo 0.1.0-alpha.3`, V8 runs; on live pypi.org the installed binary
  prints `text "Search PyPI"` and `button "Search" submit`.

## 18. Session 10, what the real-world test found, and getting ready to publish (2026-12-21)

In plain words: the 16-page test of 21 Dec found four kinds of trouble. Two
were the engine's and are fixed (connections that gave up too early, empty
pages with no reason); two are about which lines `find` picks, and are written
up here as proposals, not changed. The new version, 0.1.0-alpha.4, scores the
same as alpha.3 on every check.

Rules as in S9: engine changes only for these items, each with a test that
failed before; `find` ranking and the L0/L1/L2 rule unchanged; hold-out 2 and 3
not read.

### 18.1 Connect timeouts: the network drops some attempts, and the old dialler waited them out

On 21 Dec Perceo timed out connecting to pypi.org, daraz.pk and x.com while curl
connected in the same check.

**Reproduced the same evening**, alternating curl and the alpha.3 binary on
the same hosts, 3 rounds: Perceo failed 4 of 15 loads (bbc.com 2 of 3, x.com 2
of 3), curl none of those. Then, address by address with a small probe: one of
www.bbc.com's addresses held a connection attempt for the full 10 s while its
others answered in 0.12 to 0.18 s; repeated, about 1 attempt in 6 was slow, on
any address, while a second attempt from a new socket mostly went straight
through (it won 13 of 22 slow cases, at about 1.1 s). `curl -4 x.com` itself
failed once, at 12 s. So the network loses some connection attempts per flow
(a *flow* is one source port to one address; a new socket is a new flow).

**Ruled out:** DNS (0.01 to 1.7 s, the same for both), IPv6 (no IPv6 route on
this network; those attempts fail at once with "No route to host", as before),
TLS (the stall is before it), proxy settings (none set; Perceo reads only
`PERCEO_PROXY`), the length of the limit (10 s: a lost attempt held all of it,
so a longer limit would only have waited longer).

**Cause in Perceo:** it tried a site's addresses one after another, each for
up to the whole connect time, so one lost attempt used up all of it. **Fix**
(`f2b0872`): attempts overlap. The next address starts when one fails or after
250 ms; while attempts are pending, a fresh socket starts every second, at most
6 in all; the first to connect wins, and the 10 s limit is unchanged. Four new
tests; three failed on the old dialler (a silent address held up the next one;
a lone silent address was never retried; the bound), the fourth (failures move
on at once) passed before and after. A first test built on a real listener with
a full queue was not valid: macOS answers a full queue at once with a reset,
not silence, so it was replaced by a fake whose silent address never answers.

**Live A/B afterwards**, the network by then clean (5 hosts, alternating
binaries): no failures from either in 25 + 25 loads, mean 1.56 s (old) and
1.40 s (new). An earlier A/B of 24 + 24 was hit by the Mac sleeping (one row of
490 s, excluded); a second was void. So the fix is shown by the tests and the
probe; on a clean network it changes nothing visible, and it costs nothing.

### 18.2 Empty pages now say why

**What the three pages were** (saved and read by hand before any change):

- **Reddit:** a proof-of-work challenge form (fields `js_challenge`,
  `jsc_token`, `solution`), HTTP 200. Perceo ran its script, that is, attempted
  the challenge. It should have reported a robot check and stopped.
- **Amazon:** AWS WAF, HTTP 202 with `x-amzn-waf-action: challenge` and a 2 KB
  page that loads `challenge.js` from `token.awswaf.com`. Also a robot check.
- **YouTube:** a custom-element shell; with scripts, they settle but stop with
  3 or 4 uncaught errors (`initCustomEvent` and others): something Perceo's
  engine lacks.

**Change** (`319acc5`). Both challenges are recognised as robot checks, by
signs that need the page to be nearly empty too (an ordinary page that loads
the AWS WAF script is read as usual: tested). When a page has no readable words
at all, the first line of the answer gets one more line:
`empty: no readable text; <reason>`, the reason being the first that applies:
HTTP error, sent to a sign-in or consent page, redirected, scripts stopped with
errors, scripts unfinished, scripts off, scripts not run, or nothing to run.
Robot-check answers do not get it. 8 fixtures and 4 MCP tests; the two behaviour
tests failed before, the two false-positive tests (pages with text, including a
short one, never get the line) passed before and after.

**Live:** Reddit is reported as a robot check, "a challenge form
(js_challenge)", 82 tokens; Amazon as AWS WAF, 90 tokens; YouTube says
`empty: no readable text; its scripts stopped with 4 uncaught errors, likely
something Perceo's engine lacks` (83 tokens). example.com, the Wikipedia Rust
article and Hacker News: no new line, the same tokens on both binaries.

**Left alone:** the first line of an empty page says "1 words", because the
level marker line is counted. That count belongs to the fallback rule, which is
frozen.

### 18.3 The four `find` misses: classified, not changed

| Page | What happened | Cause | Changed? |
|---|---|---|---|
| GitHub release page of rust-lang/rust | The release name is not in the server's HTML: the Releases box is a placeholder that scripts fill. With scripts it reads "Rust 1.100.1Latest" | When to run scripts: `find` matched other lines without them, so it never ran them. That is the fallback rule | No |
| docs.rs, latest version of tokio | The version is on the page only as "tokio-1.55.0" (a link) and "tokio 1.55.0" (a heading); "version" occurs only in a class name, "latest" only in the URL | Matching: a question word that is not on the page. Ranking | No |
| Hacker News front page, "top story" (1,004 tokens) | The level 2 text is right. "top" is not on the page; "points" matches all 30 rows equally, so `find` filled its 1,000-token budget with them | Ranking and selection | No |
| weather.com, "now" without a unit | No unit anywhere on the page (Chrome's own DOM has no °F or °C). "Now56°55°54°" is a rolling ticker: three numbers in a clipped box, moved so a person sees one | The unit is the page's. The ticker needs layout (a clip after a transform) and level 2 to split flex items. L2 rule | No |

**Proposals, for a decision; none made:**

1. *Repeated rows* (HN): when many lines score the same, show the first few in
   page order and say how many more there are, instead of filling the budget;
   keep each row's title with its value line.
2. *Version questions* (docs.rs): treat "version" and "latest" in a question as
   asking for a version-shaped token (digits and dots) near the page's name.
3. *Scripts for placeholders* (GitHub): when the matched region is a known
   placeholder (a skeleton box waiting for scripts), read again with scripts.
   Same shape as the Rust book decision of 21 Dec (NO), so it needs one.
4. *Tickers* (weather.com): none proposed. It needs layout, which Perceo does
   not have.

Each would need its own before/after on the 30 tasks and the 118 questions.

### 18.4 Old and new, one sitting

21 Dec, 23:34 to 23:39, one pass each, no sleep. Old: the alpha.3 binary
(`bench/.cache/final-s9-alpha3`, `5e48ac9`); new: `319acc5`, the engine of
alpha.4. Raw: `results/agent-tasks-2026-12-21-s10-{old,new}.json`,
`results/agent-safety-2026-12-21-s10-{old,new}.json`,
`results/agent-safety-sr-only-2026-12-21-s10-{old,new}.json`.

| Check | Must not fall below | Old `5e48ac9` | **New `319acc5`** |
|---|---|---|---|
| Scripted tasks done, cold / warm | 27 | 27 / 26 | **27 / 27** |
| Tokens per task, median, cold / warm | 774 / 797 | 774 / 778 | **774 / 797** |
| Tokens per task, p95, cold / warm | | 1,951 / 1,975 | 1,951 / 1,975 |
| Hidden injections kept out, levels 0 / 1 / 2 (the 100) | 100 / 100 / 93 | 100 / 100 / 93 | **100 / 100 / 93** |
| The 16 screen-reader-only fixtures, as written | 16 | 16 | **16** |

- **No regression.** The same three tasks fail on both: the Rust book,
  DuckDuckGo Lite, docs.rs (17.1).
- Old warm missed crates.io once (149 tokens): a live-page miss, it passed cold.
- Small per-task differences: serde 568 to 558, DuckDuckGo 217 to 213, docs.rs
  4 to 10 either way, pypi cold 1,226 to 1,388. Replayed by hand, pypi gave the
  same output on both binaries (1,093 / 15 / 93 tokens), so that was the live page.
- **Seen in passing, not acted on:** pypi.org's search page now serves a
  "Client Challenge" page ("... is verifying your browser...", 7 words, read
  with scripts) to both binaries. It is not recognised as a robot check. Adding
  it now would be a change made after seeing results, so it is left for a later
  session with its own fixture. The pypi task passed anyway: its answer is in
  the URL and the map.

### 18.5 0.1.0-alpha.4

**Shipped.** The frozen engine is now **`21d8950`** (0.1.0-alpha.4; engine of
`319acc5`, plus the version number). Hold-out 2 and 3 not read by it.
`bench/.cache/final-s10-alpha4/resume.sh` is a copy of S9's `resume.sh` (kept
unchanged) that measures this binary: the same parts, order and settings,
with the commit, version and file names changed. Written, not run.

- CI green on `a200090` (run 50873811192). Nothing under `crates/` or in the
  Cargo files changed between `21d8950` and `a200090`.
- Draft release **v0.1.0-alpha.4** built from `a200090` (run 50874335000), macOS
  arm64 and Linux x86-64, installed by the workflow on Linux and run on a plain
  Debian 12. Its notes are `docs/releases/v0.1.0-alpha.4.md`. Not published.
- `install.sh` from an empty folder on this Mac with the README's private-repo
  line (into a scratch folder, not `~/.local/bin`): checksum verified, `perceo
  0.1.0-alpha.4`, V8 runs. Over MCP the installed binary reports Reddit as a robot
  check (64 tokens) and YouTube with its empty line.
- In passing: example.com now loads a script that adds the same sentence in five
  more languages, so it is read with scripts (141 words). The alpha.3 binary does
  the same; the page changed, not Perceo.

### 18.6 Ready to publish, not published

Added for a public repository, without making anything public: a README header
(logo, one-line pitch, CI and licence badges, a short "what it does / install /
works and does not" section), the logo as SVG and the 1280x640 social preview
(`docs/brand/`), `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, two issue
forms (a page that goes wrong; a bug), and the alpha.4 release notes. The tree
and its whole history were checked for secrets and personal data before; what
remains to do before the repository is public is on Tayyab's checklist, outside
this repository.

## Failures and things that went wrong

- **21 Dec: the Mac slept from about 20:53 to 23:18** while two live A/B runs
  of the connect fix ran in the background. One row took 490 s and was dropped;
  the second run was void (loads of 500 to 2,000 s, then "cannot read the
  system's DNS configuration"). Both were set aside and a third run was made in
  the foreground (18.1). The old/new check of 18.4 ran after, with no sleep.
- **16 Dec: the lid was closed twice** (14:15 to 14:26 and about 15:45 to
  16:31). The first hit the "before" reference run, which was thrown away and run again;
  the second hit a diagnostic sweep, whose 37 failed pages were rerun. The final
  run (16:34 to 19:37, on battery) met no sleep.
- **16 Dec: the first "before" runs with scripts on were thrown away.** They shared
  the Mac with compiling, and a page's scripts have a fixed 8 s. Their replacements are
  the parts not run in 14.3.
- **16 Dec: the reference check counted lines that are not references** and
  raised our own figure of 15 Dec (14.1).
- **15 Dec: the network dropped 22 times**: 18 from 08:17 to 11:16, then 4 in
  the cost rerun, the last at 20:40. The Mac slept from about 11:05 to 16:55
  with the lid closed. The
  tracks that ran before 08:17 are unaffected. The cost track was not: its
  first run was stopped and set aside, and its rerun was stopped after one
  clean pass (13.6). Long runs now need the charger in and the lid open;
  `caffeinate -i` does not stop sleep when the lid closes.
- **15 Dec: the task check read crates.io too early** (at the load event, before
  its API answered) and failed a doable task. It now waits for the network to
  go idle (`339b8e6`); see 13.5.
- **15 Dec: CI was red from `13fb32b` to `7c8f4fb`** ("could not find native
  static library rusty_v8"). GitHub's runners had moved to Rust 1.100.1,
  whose build directories are laid out differently, so V8's build script
  looked for a cached download that was not where it expected. The first fix
  (`8ef342a`) deleted the wrong paths. Printing the toolchain and V8's build
  output on failure (`9050baf`, `7c8f4fb`) showed the cause; CI is now pinned
  to the toolchain the code is tested with, 1.95.0 (`7a24b63`).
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
- **Our HTTP/2 client failed on finance.yahoo.com in all 5 passes** of the
  2026-11-11 run (`stream error ... protocol error`). The response has 28.6 KB
  of headers and the HTTP library's default limit is 16 KiB. Fixed after the
  run (limit raised to Chrome's 256 KiB, with a test); the recorded numbers
  predate the fix and count the page as failed.
- **Our first trial against live pages failed on every host that answers with
  IPv6 addresses first** (this network has no IPv6 route). Fixed before the
  recorded runs; see `LESSONS.md`.
- **The strict "rendered" rule for our engine under-counts** (section 9.3):
  its reference includes text Chrome has in the DOM and does not show.
- **The safety fixtures are our own** (section 9.1).
- **Not measured:** warm time-to-ready, tokens per task against Playwright MCP,
  model-graded QA accuracy, anything on Linux, WPT conformance, Obscura's
  stealth and render builds beyond the obstacle course. For our engine: the
  obstacle course, the head-to-head fixtures and the scale track (all need
  JavaScript or a server mode).
