# Benchmarks

Everything here measures other engines today (Obscura and headless Chrome), so
that there is an honest baseline before our own engine can load a page. The
same scripts will measure ours.

Results: [RESULTS.md](RESULTS.md). Raw data: `results/*.json`.

## Rules

- **Pinned inputs.** `versions.env` pins the benchmark suite commit, the
  Obscura release and the Chrome for Testing version, with sha256 checksums.
  `setup.sh` verifies them. Every results file records the pins and the machine.
- **Five runs, medians.** Every reported number is a median of five (per stage,
  per page, or per pass, as the track's script documents). Samples are kept.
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
| Cost | `cost/run.py` | Bytes per page, time-to-ready, peak memory, sessions per GB | yes |
| Tokens | `agent/tokens/run.py` | Tokens per page for each agent-facing reading; is the answer in it? | yes |
| Safety | `agent/safety/run.py` | Do hidden prompt injections reach the model? | no |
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
