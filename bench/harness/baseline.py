"""Baseline: Obscura's own benchmark suite, run on this machine.

Runs four tracks from the pinned obscura-benchmark checkout against the pinned
official Obscura release and Chrome for Testing:

    obstacle       obstacle-course/run.py   33 capability stages, cold latency
    head_to_head   compare/head-to-head.py  cold latency + peak RSS vs Chrome
    scale          compare/scale.py         pages/s + RSS at 1/2/4/8 workers
    realworld      realworld/run.py         98 live pages vs Chrome

Every track is repeated so that each reported number is a median of 5
(`--runs`). Raw suite output is kept next to the medians in
bench/results/baseline-obscura-<date>.json. Tracks can be run one at a time
(`--only`); results merge into the same file.

Usage:
    bench/.venv/bin/python bench/harness/baseline.py [--only obstacle,scale] [--runs 5]
"""

from __future__ import annotations

import argparse
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from pathlib import Path
from typing import Any, Callable, Optional, Sequence

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from harness.common import (  # noqa: E402
    OBSCURA_VARIANTS,
    RESULTS_DIR,
    SetupError,
    chrome_bin,
    load_average,
    load_versions,
    log,
    machine_info,
    median,
    now_iso,
    obscura_bin,
    read_json,
    today,
    write_json,
)
from harness.netcheck import NetworkDown, online, wait_until_online  # noqa: E402

SHIM = Path(__file__).resolve().parent / "suite_shim.py"
SCALE_LEVELS = "1,2,4,8"
SCALE_PAGES = 24

METHOD_NOTES = {
    "suite": "Obscura's own benchmark scripts at the pinned commit, files unmodified.",
    "peak_rss": (
        "head_to_head and realworld read peak RSS from the suite's GNU `time -v` parser; on macOS the "
        "line is produced by bench/timev from wait4(2) rusage (largest single process in the tree, as "
        "with GNU time). scale sums RSS over the live process trees with psutil, as the suite does."
    ),
    "wait_mode_adaptive": (
        "The suite passes `--wait N` to obscura. Since Obscura v0.2.6 an explicit --wait is a fixed "
        "delay, so in `adaptive` mode the flag is dropped and Obscura uses its default settle "
        "(returns at quiescence, 5 s cap). This is the favourable-to-Obscura reading and the headline."
    ),
    "wait_mode_suite": "`suite` mode keeps the flag exactly as the suite passes it (recorded once, for transparency).",
    "chrome": "Chrome for Testing, cold process per page, flags exactly as the suite passes them.",
}


NETWORK_CHECK_INTERVAL_S = 30
REALWORLD_PASS_RETRIES = 5


class TrackError(RuntimeError):
    """A suite script did not produce the JSON it was asked for."""


class NetworkInterrupted(RuntimeError):
    """The network dropped while a live-page pass was running; the pass is void."""


def run_suite(
    script: str,
    wait_mode: str,
    script_args: Sequence[str],
    variant: str,
    timeout_s: int,
    needs_network: bool = False,
) -> dict[str, Any]:
    """Runs one suite script through the shim and returns its parsed JSON output.

    With `needs_network`, connectivity is checked every 30 s while the script
    runs; if it is lost the script is killed and `NetworkInterrupted` is raised,
    because a live-page pass that ran through an outage measures the outage.
    """
    env = dict(os.environ)
    env["OBSCURA_BIN"] = str(obscura_bin(variant))
    env["CHROME_BIN"] = str(chrome_bin())
    command = [sys.executable, str(SHIM), "--script", script, "--wait-mode", wait_mode, "--", *script_args]
    with tempfile.TemporaryFile("w+", encoding="utf-8") as stdout, tempfile.TemporaryFile(
        "w+", encoding="utf-8"
    ) as stderr:
        process = subprocess.Popen(command, env=env, stdout=stdout, stderr=stderr, start_new_session=True)
        started = last_check = time.monotonic()
        try:
            while process.poll() is None:
                time.sleep(0.5)
                now = time.monotonic()
                if now - started > timeout_s:
                    raise TrackError(f"{script} did not finish within {timeout_s} s")
                if needs_network and now - last_check >= NETWORK_CHECK_INTERVAL_S:
                    last_check = now
                    if not online() and not online():
                        raise NetworkInterrupted(f"network lost during {script}")
        finally:
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    process.kill()
                process.wait()
        if needs_network and not online():
            raise NetworkInterrupted(f"network down at the end of {script}")
        stdout.seek(0)
        stderr.seek(0)
        out, err = stdout.read(), stderr.read()
    try:
        output = json.loads(out)
    except json.JSONDecodeError as error:
        raise TrackError(f"{script} exited {process.returncode} without JSON output: {(err or out)[-800:]}") from error
    return {"exit_status": process.returncode, "output": output}


def summarize_obstacle(output: dict[str, Any]) -> dict[str, Any]:
    """Pass count and the suite's headline: median of the per-stage medians."""
    results = output["results"]
    return {
        "stages": output["stages"],
        "passed": output["passed"],
        "failed_stages": [r["name"] for r in results if not r["pass"]],
        "median_stage_ms": median(r["median_ms"] for r in results),
        "max_stage_ms": max(r["median_ms"] for r in results),
        "slowest_stage": max(results, key=lambda r: r["median_ms"])["name"],
    }


def track_obstacle(runs: int, _out: Path) -> dict[str, Any]:
    """Obstacle course: both release variants in adaptive mode, one pass in suite mode."""
    track: dict[str, Any] = {"runs_per_stage": runs, "variants": {}}
    for variant in OBSCURA_VARIANTS:
        log(f"obstacle: {variant}, adaptive wait, {runs} runs per stage")
        run = run_suite("obstacle-course/run.py", "adaptive", ["--json", "--runs", str(runs)], variant, 1800)
        track["variants"][variant] = {"summary": summarize_obstacle(run["output"]), "raw": run}
    log("obstacle: no-render, suite wait (fixed --wait 3), 1 run per stage")
    run = run_suite("obstacle-course/run.py", "suite", ["--json", "--runs", "1", "--warmup", "0"], "no-render", 1800)
    track["suite_wait_mode"] = {
        "variant": "no-render",
        "runs_per_stage": 1,
        "summary": summarize_obstacle(run["output"]),
        "raw": run,
    }
    return track


def track_head_to_head(runs: int, _out: Path) -> dict[str, Any]:
    """Cold latency and peak RSS per obstacle-course page, Obscura vs Chrome."""
    log(f"head_to_head: no-render vs Chrome, {runs} runs per page")
    run = run_suite("compare/head-to-head.py", "adaptive", ["--json", "--runs", str(runs)], "no-render", 3600)
    rows = run["output"]["results"]
    frameworks = {r["page"]: r for r in rows if r["page"] in ("react", "preact", "vue")}
    summary = {
        "pages": len(rows),
        "obscura_median_ms": median(r["obscura_ms"] for r in rows),
        "chrome_median_ms": median(r["chrome_ms"] for r in rows),
        "obscura_median_peak_rss_mb": median(r["obscura_mb"] for r in rows),
        "chrome_median_peak_rss_mb": median(r["chrome_mb"] for r in rows),
        "obscura_max_peak_rss_mb": max((r["obscura_mb"] for r in rows if r["obscura_mb"]), default=None),
        "median_speedup_vs_chrome": run["output"]["median_speedup_vs_chrome"],
        "median_memory_ratio_vs_chrome": run["output"]["median_memory_ratio_vs_chrome"],
        "frameworks": {
            name: {
                "obscura_ms": round(r["obscura_ms"], 1) if r["obscura_ms"] else None,
                "obscura_mb": round(r["obscura_mb"], 1) if r["obscura_mb"] else None,
                "chrome_ms": round(r["chrome_ms"], 1) if r["chrome_ms"] else None,
                "chrome_mb": round(r["chrome_mb"], 1) if r["chrome_mb"] else None,
            }
            for name, r in frameworks.items()
        },
        "pages_without_obscura_result": [r["page"] for r in rows if not r["obscura_ms"]],
        "pages_without_chrome_result": [r["page"] for r in rows if not r["chrome_ms"]],
    }
    return {"runs_per_page": runs, "summary": summary, "raw": run}


def track_scale(runs: int, _out: Path) -> dict[str, Any]:
    """Throughput and summed RSS at 1/2/4/8 cold workers; `runs` repetitions."""
    samples: dict[tuple[str, int], dict[str, list[float]]] = defaultdict(lambda: {"pps": [], "rss": []})
    raw = []
    for index in range(runs):
        log(f"scale: repetition {index + 1} of {runs} (levels {SCALE_LEVELS})")
        run = run_suite(
            "compare/scale.py",
            "adaptive",
            ["--json", "--pages", str(SCALE_PAGES), "--levels", SCALE_LEVELS],
            "no-render",
            3600,
        )
        raw.append(run)
        for row in run["output"]["results"]:
            bucket = samples[(row["engine"], row["workers"])]
            bucket["pps"].append(row["pages_per_sec"])
            bucket["rss"].append(row["peak_rss_mb"])
    summary = [
        {
            "engine": engine,
            "workers": workers,
            "pages_per_sec_median": median(bucket["pps"], 2),
            "pages_per_sec_samples": bucket["pps"],
            "peak_rss_mb_median": median(bucket["rss"]),
            "peak_rss_mb_samples": bucket["rss"],
        }
        for (engine, workers), bucket in sorted(samples.items())
    ]
    return {"repetitions": runs, "pages_per_level": SCALE_PAGES, "page": raw[0]["output"]["page"], "summary": summary, "raw": raw}


def summarize_realworld_runs(raw: Sequence[dict[str, Any]], engines: Sequence[str]) -> dict[str, Any]:
    """Cross-run medians of the suite's per-run summary, plus per-URL stability."""
    summary: dict[str, Any] = {"pages": raw[0]["output"]["pages"], "engines": {}}
    for engine in engines:
        per_run = [run["output"][engine] for run in raw]
        per_url_ok: dict[str, int] = defaultdict(int)
        per_url_why: dict[str, list[str]] = defaultdict(list)
        for run in raw:
            for row in run["output"]["results"]:
                entry = row[engine]
                per_url_ok[row["url"]] += 1 if entry["ok"] else 0
                if not entry["ok"]:
                    per_url_why[row["url"]].append(entry["why"])
        summary["engines"][engine] = {
            "rendered_median": median((r["rendered_ok"] for r in per_run), 0),
            "rendered_per_run": [r["rendered_ok"] for r in per_run],
            "success_rate_median_pct": median(r["success_rate"] for r in per_run),
            "median_latency_ms_median": median(r["median_latency_ms"] for r in per_run),
            "median_latency_ms_per_run": [r["median_latency_ms"] for r in per_run],
            "median_peak_rss_mb_median": median(r["median_rss_mb"] for r in per_run),
            "median_peak_rss_mb_per_run": [r["median_rss_mb"] for r in per_run],
            "never_rendered": sorted(url for url, ok in per_url_ok.items() if ok == 0),
            "sometimes_rendered": sorted(url for url, ok in per_url_ok.items() if 0 < ok < len(raw)),
            "failure_reasons": {url: reasons for url, reasons in sorted(per_url_why.items())},
        }
    return summary


def realworld_pass(wait_mode: str, script_args: Sequence[str], interruptions: list[str]) -> dict[str, Any]:
    """One pass over the live corpus; repeated from the start if the network drops during it."""
    for _ in range(REALWORLD_PASS_RETRIES):
        wait_until_online()
        try:
            return run_suite("realworld/run.py", wait_mode, script_args, "no-render", 3 * 3600, needs_network=True)
        except NetworkInterrupted as err:
            log(f"realworld: {err}; the pass is discarded and will be repeated")
            interruptions.append(f"{now_iso()} {err}")
    raise TrackError(f"realworld: the network dropped in {REALWORLD_PASS_RETRIES} attempts at one pass")


def track_realworld(runs: int, out: Path) -> dict[str, Any]:
    """The suite's 98 live pages, Obscura and Chrome side by side, `runs` passes.

    Finished passes are checkpointed, so a run that is stopped (or loses the
    network for good) resumes with the next pass instead of starting over. The
    checkpoint is named after the results file, not after today's date, so a
    run can be resumed after midnight by passing the same `--out`.
    """
    checkpoint = RESULTS_DIR / "tmp" / f"realworld-passes-{out.stem}.json"
    state = read_json(checkpoint) if checkpoint.exists() else {"raw": [], "interruptions": []}
    raw, interruptions = state["raw"], state["interruptions"]
    if raw:
        log(f"realworld: resuming after {len(raw)} finished pass(es) from {checkpoint}")
    while len(raw) < runs:
        log(f"realworld: pass {len(raw) + 1} of {runs} (Obscura adaptive wait + Chrome)")
        raw.append(realworld_pass("adaptive", ["--json", "--chrome"], interruptions))
        write_json(checkpoint, state)
    if "suite_mode" not in state:
        log("realworld: 1 pass with the suite's fixed --wait 4 (Obscura only)")
        state["suite_mode"] = realworld_pass("suite", ["--json"], interruptions)
        write_json(checkpoint, state)
    suite_mode = state["suite_mode"]
    return {
        "passes": runs,
        "passes_discarded_for_network_loss": interruptions,
        "summary": summarize_realworld_runs(raw[:runs], ("obscura", "chrome")),
        "suite_wait_mode": {"passes": 1, "summary": summarize_realworld_runs([suite_mode], ("obscura",)), "raw": suite_mode},
        "raw": raw[:runs],
    }


TRACKS: dict[str, Callable[[int, Path], dict[str, Any]]] = {
    "obstacle": track_obstacle,
    "head_to_head": track_head_to_head,
    "scale": track_scale,
    "realworld": track_realworld,
}


def load_or_start(path: Path) -> dict[str, Any]:
    """Existing results for today (so tracks can be run separately) or a new document."""
    if path.exists():
        return read_json(path)
    return {
        "schema": 1,
        "generated_by": "bench/harness/baseline.py",
        "date": today(),
        "machine": machine_info(),
        "pins": load_versions(),
        "method": METHOD_NOTES,
        "tracks": {},
    }


def parse_tracks(only: Optional[str]) -> list[str]:
    """Validates `--only` and returns track names in canonical order."""
    if not only:
        return list(TRACKS)
    wanted = [name.strip() for name in only.split(",") if name.strip()]
    unknown = sorted(set(wanted) - set(TRACKS))
    if unknown:
        raise SystemExit(f"unknown track(s) {unknown}; choose from {list(TRACKS)}")
    return [name for name in TRACKS if name in wanted]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--only", help=f"comma-separated subset of: {', '.join(TRACKS)}")
    parser.add_argument("--runs", type=int, default=5, help="repetitions behind every median (default 5)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"baseline-obscura-{today()}.json")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")

    try:
        document = load_or_start(args.out)
        failures = 0
        for name in parse_tracks(args.only):
            started, load_before = now_iso(), load_average()
            try:
                track = TRACKS[name](args.runs, args.out)
            except (TrackError, NetworkDown) as err:
                log(f"{name}: FAILED: {err}")
                track = {"error": str(err)}
                failures += 1
            track.update(started_at=started, finished_at=now_iso(), load_before=load_before, load_after=load_average())
            document["tracks"][name] = track
            write_json(args.out, document)
            log(f"{name}: written to {args.out}")
    except SetupError as err:
        print(f"baseline: {err}", file=sys.stderr)
        return 2
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
