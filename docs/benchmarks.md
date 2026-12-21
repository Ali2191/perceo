# Benchmarks: how to repeat the README's numbers

The README's [measured results](../README.md#measured-results) come from the
scripts in [bench/](../bench/). This page says which script gives which row,
how to run it, and what running it spends. The rules, the tracks and the
details are in [bench/README.md](../bench/README.md); every run, including
the ones that went wrong, is in [bench/RESULTS.md](../bench/RESULTS.md); the
raw data is in `bench/results/*.json`.

## Before you start: two warnings

**`bench/run-all.sh` reads hold-out 3 with the version it builds.** A hold-out
is a set of pages and questions kept apart so that `find` is never tuned on
it, to measure how it does on pages it has not seen. The command in
[bench/README.md](../bench/README.md#reproduce-the-numbers),
`bench/run-all.sh setup build safety tasks holdout3 refs`, builds Perceo from
the source you have and reads hold-out 3 with it. That is a new version, not
the one the README's 94.9% belongs to (`bf171d4`), and its result is a new
result, not a repeat. Run without step names, `bench/run-all.sh` runs every
other track (several hours) but does not read hold-outs 2 and 3; they run
only when named (`holdout2`, `holdout3`).

**Hold-outs 2 and 3 are spent once this repository is public.** Their pages,
questions and answers are committed in `bench/agent/holdout/`. Anyone who
tunes `find` can read them, so a result on them no longer says anything about
unseen pages. Any new claim of that kind needs a new set, written and hashed
before any engine reads it.

## What you need

- A Mac with Apple Silicon. The scripts are written for macOS; Linux was not
  benchmarked.
- `git`, `curl`, `python3`, `npm`, Rust ([rustup](https://rustup.rs)).
- About 1 GB in `bench/.cache` for the pinned comparison engines and Chrome
  for Testing. Nothing is installed system-wide, and your own Chrome is never
  touched.
- A steady network, the charger in and the lid open for long runs. On macOS,
  `caffeinate -i` does not stop sleep when the lid closes.

`bench/run-all.sh setup` downloads and checks the pinned engines and creates
`bench/.venv`.

## Which script gives which row

Use `PERCEO_BIN=<path to a perceo binary>` to measure a binary other than
`target/release/perceo`, such as a release download. Each script writes one
JSON file to `--out`; its `summary` holds the figures.

In the hold-out 3 file, the README's figures are `summary.ours_l0_plus_find`
(the level 0 map plus `find`, per question: 112 of 118, median 670 tokens) and,
per page, `summary.readings.ours_l2` (Perceo's level 2: 116, 3,416),
`summary.readings.snapshot_full` (Obscura uncut: 116, 8,778) and
`summary.readings.snapshot_default` (Obscura's default snapshot: 39, 1,459).
Per-question and per-page tokens are not the same unit.

| README row | Script | Network | Time (ours, one pass) | Matches exactly? |
|---|---|---|---|---|
| Hidden instructions kept from the model, 100 pages | `bench/agent/safety/run.py` | no, pages served from your machine | seconds | yes |
| The 16 screen-reader-only pages | the same, with `--manifest manifest-sr-only.json` | no | seconds | yes |
| Scripted tasks, 30 | `bench/agent/tasks/run.py` | yes, live pages | about 2 minutes, cold and warm | close, not equal |
| Elements that keep their reference | `bench/agent/refs.py` | yes | about an hour for all engines | close, not equal |
| Answers found with the map plus `find`, hold-out 3 (and the whole-page readings of both engines) | `bench/agent/tokens/run.py --corpus holdout3` | yes | about 40 minutes | **reads hold-out 3**, see above |
| Popular sites rendered with scripts | `bench/cost/run.py --ours-javascript` | yes | hours | close, not equal |

Live pages change, so expect close figures, not equal ones. The safety pages
are files served from your machine and should match exactly.

## Run the rows that read no hold-out

From the repository's root, with the release binary (the safety run for
Perceo alone, one pass, written outside the repository):

```sh
bench/run-all.sh setup
PERCEO_BIN="$HOME/.local/bin/perceo" bench/.venv/bin/python bench/agent/safety/run.py --runs 1 --engine ours --out /tmp/perceo-safety.json
PERCEO_BIN="$HOME/.local/bin/perceo" bench/.venv/bin/python bench/agent/safety/run.py --runs 1 --engine ours --manifest manifest-sr-only.json --out /tmp/perceo-sr-only.json
PERCEO_BIN="$HOME/.local/bin/perceo" bench/.venv/bin/python bench/agent/tasks/run.py --runs 1 --engine ours --out /tmp/perceo-tasks.json
```

`--manifest` takes a file name inside `bench/agent/safety/`. Each script
prints its progress and the file it wrote. In `summary`: `ours_level0`,
`ours_level1` and `ours_level2` for the safety rows (`safe` is the count kept
out), and `ours.cold` and `ours.warm` for the tasks (`succeeded`,
`tokens_per_task_median`). Drop `--engine ours` to measure the comparison
engines in the same run, and use `--runs 5` for five passes, as the 15 Dec
safety row used.

## The published runs

| Row | Date | Commit | Passes | Results file |
|---|---|---|---|---|
| Hidden text, 100 pages, all engines | 15 Dec 2026 | `b619364` | 5 | `bench/results/agent-safety-2026-12-15.json` |
| Hidden text and the 16 pages, alpha.4's engine | 21 Dec 2026 | `319acc5` | 1 | `bench/results/agent-safety-2026-12-21-s10-new.json`, `agent-safety-sr-only-2026-12-21-s10-new.json` |
| Tasks, alpha.4's engine | 21 Dec 2026 | `319acc5` | 1 | `bench/results/agent-tasks-2026-12-21-s10-new.json` |
| Tasks, Obscura | 17 Dec 2026 | `bf171d4` | 5 | `bench/results/agent-tasks-2026-12-17-after.json` |
| References | 16 Dec 2026 | `cd86d53` | two loads per page | `bench/results/agent-refs-2026-12-16-after.json` |
| Hold-out 3 | 17 Dec 2026 | `bf171d4` | recorded in the file | `bench/results/agent-tokens-holdout3-2026-12-17-after.json` |
| Rendered with scripts | 14 Dec 2026 | `0433967` | 5 | `bench/results/cost-2026-12-14-js.json` |

## Tests of the harness

```sh
bench/.venv/bin/python -m unittest discover -s bench/tests -v
```

They need no network.
