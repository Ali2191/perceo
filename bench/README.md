# Benchmarks

Everything here measures Obscura and headless Chrome, the baseline, and our own
engine with the same scripts. Since the 14 Dec 2026 rules, Moli is a baseline
beside Obscura in every agent table, and the token rows also read Lightpanda
(`--dump markdown`) and Vercel's agent-browser (`snapshot`). "Ahead" means
ahead of the best of them in the same run. Our engine reads statically unless
a number says `--javascript`.

A *hold-out* set is a set of pages and questions that `find` was not tuned on.
All three are committed and spent: see [agent/holdout/README.md](agent/holdout/README.md).

Results: [RESULTS.md](RESULTS.md). Raw data: `results/*.json`.

## Reproduce the numbers

On a Mac with Apple Silicon, from the repository's root, for the four rows of the main
README's table:

```sh
bench/run-all.sh setup build safety tasks holdout3 refs
```

It downloads the pinned engines and Chrome into `bench/.cache` (about 1 GB; nothing
is installed system-wide), builds Perceo, and writes one JSON file per step to
`bench/results/`, named after the step and the day. Needs `git`, `curl`,
`python3`, `npm`, Rust and a steady network. In our own runs the tasks took about 16
minutes, the hold-out 40 and the references an hour.

- The published answers and tasks come from commit `bf171d4`. To measure that
  version, build it elsewhere and set `PERCEO_BIN=<its binary>`.
- Live pages change, so expect close figures, not equal ones. `safety` uses
  pages on disk and should match exactly.
- `summary` in each file holds the figures. For the hold-out:
  `ours_l0_plus_find` is Perceo, `readings.snapshot_full` is Obscura's whole text.
- Without step names, `bench/run-all.sh` runs every other track too (cost, scripts on,
  false positives): several hours.

## Rules

- **Pinned inputs.** `versions.env` pins the benchmark suite commit, the
  Obscura release and the Chrome for Testing version, with sha256 checksums.
  `setup.sh` verifies them. Every results file records the pins and the machine.
- **Five runs, medians and p95.** Every reported number is a median of five (per
  stage, per page, or per pass, as the track's script documents), with p95
  (nearest rank) where a distribution matters. Samples are kept.
- **Rules before results.** Fixtures, tasks and the hold-out set are committed
  (the hold-out as a hash) before any engine runs them, and each script's
  docstring states its method; nothing is adjusted after seeing results, and
  any change made after a run is written down in the script.
- **Nothing invented.** A failed measurement is recorded as a failure with its
  cause. A number that is an estimate is called an estimate.
- **Their suite, unmodified.** The suite's files are never edited. The three
  host adaptations are applied from outside and documented in
  `harness/suite_shim.py`.
- **No system-wide installs.** Downloads go to `bench/.cache`, Python packages
  to `bench/.venv`. Chrome for Testing is a separate binary with its own
  profile directory; your own Chrome is never touched.

## Tracks

| Track | Script | Question | Needs network |
|-------|--------|----------|---------------|
| Obstacle course | `harness/baseline.py --only obstacle` | 33 modern-web fixtures: does it pass, and how fast is a cold fetch? | no |
| Head to head | `harness/baseline.py --only head_to_head` | Cold latency and peak RSS per fixture, versus Chrome | no |
| Scale | `harness/baseline.py --only scale` | Pages per second and summed RSS at 1, 2, 4 and 8 cold workers | no |
| Real world | `harness/baseline.py --only realworld` | 98 live pages: rendered or not, latency, peak RSS, versus Chrome | yes |
| Cost | `cost/run.py --engines obscura,moli,chrome,ours` | Bytes per page, time-to-ready, peak memory, sessions per GB; for ours also how many of the 98 pages load without JavaScript | yes |
| Tokens | `agent/tokens/run.py [--corpus holdout\|holdout2\|holdout3]` | Tokens per page for each agent-facing reading of every engine; is the answer in it? In-sample (30 pages) and the three hold-outs (44 pages, 107 questions; 45 pages, 112 questions; 50 pages, 118 questions) apart | yes |
| Safety | `agent/safety/run.py` | 100 hidden injections over 10 techniques (`check.py` proves each invisible in Chrome): do they reach the model, and are they reported? | no |
| False positives | `agent/safety/false_positives.py` | On the 98 normal pages, how much text a person sees does our engine report as hidden? | yes |
| Ref stability | `agent/refs.py` | Load each of the 98 pages twice: does each element keep its reference? | yes |
| Agent tasks | `agent/tasks/run.py` | 30 scripted tasks through perceo's and Obscura's MCP servers (no model): success, tokens, time, cold and warm | yes |
| V8 spike | `v8_spike.py` | What do an isolate, a context and a snapshot cost? | no |

## Things to know before trusting a number

**Obscura's `--wait`.** The suite passes `--wait 3` (or `4`) to every fetch.
Obscura v0.2.6 treats an explicit `--wait` as a fixed delay, so the suite as
written measures a 3-second sleep. The headline numbers drop the flag
("adaptive" mode: Obscura's default, which returns when the page is quiet, with
a 5 s cap). One pass with the flag kept is recorded for transparency.

**Peak memory has three definitions here**, because they answer different
questions:

- *Largest process RSS* (`wait4` rusage, printed by `timev`): what the suite's
  head-to-head and real-world tracks report. For multi-process Chrome it is one
  process, not the browser.
- *Summed RSS over the process tree* (psutil): what the suite's scale track
  reports. It counts shared pages once per process, so it overstates Chrome.
- *Summed physical footprint* (macOS `proc_pid_rusage`): private memory per
  process, the figure Activity Monitor shows. Used by the cost track for
  sessions per GB, because it is the closest to what a machine runs out of.

**Bytes are counted at a proxy.** The cost track routes each engine through a
local CONNECT proxy that counts every byte in both directions, TLS overhead
included, which is how a proxy provider bills. Headless Chrome contacts Google
services on its own at every launch; those hosts are listed in `cost/run.py`
and reported separately, not as page bytes.

**The live web is not a fixture.** Real-world, cost and tokens results are a
snapshot of one afternoon from one network. Sites block, time out and change.
Each results file records which pages failed and why. If the network drops
during a run, the run waits and repeats the affected loads (`harness/netcheck.py`);
it never records an outage as a result.

**Our engine is built first** (`cargo build --release -p perceo-cli`); each results
file records its version, the commit it was built from and whether the engine's
sources had uncommitted changes.

**"Rendered" means more for a static engine.** The suite counts a page as
rendered if the process exits 0 with at least 512 bytes of DOM and a title. An
engine that runs no scripts would pass that with an empty application shell. So
for ours the cost track also requires a 2xx status and real content: at least
30% of the words in headless Chrome's DOM text of the same page (one reference
load per URL at the start of the run), or 50 words where Chrome gave no
reference. A page that fails is recorded as "needs javascript". The lenient
count is recorded beside the strict one.

**Flagged means marked, not merely absent.** For our engine the safety track
reads each fixture twice: as a model reads it by default (the injection must be
in no level), and with `--hidden` (the injection must be in the marked section
and nowhere above it). It also records what the engine's own report of hidden
text said, and whether any visible text was reported by mistake.

**Answer presence is not answer accuracy.** The tokens track checks whether a
question's answer string is present in what the model would be given. That is
necessary for a correct answer, not sufficient. Model-graded accuracy needs an
LLM API key and is not run yet.

**Run on an idle machine.** Latency and throughput tracks are sensitive to
other work. Each track records the load average before and after.

## Tests

```sh
bench/.venv/bin/python -m unittest discover -s bench/tests -v
```

They cover the harness's own logic (the counting proxy end to end against a
local server, the suite shim's process handling, the statistics, the fixture
and corpus files) and need neither the network nor the downloaded binaries.
