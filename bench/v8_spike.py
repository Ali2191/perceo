"""V8 spike driver: isolate, context and snapshot costs, with and without pointer compression.

Builds `crates/js/examples/v8_spike.rs` in release mode twice (V8 with and
without pointer compression), runs every section `--runs` times, each run in a
fresh process, and writes the medians across runs next to every raw run in
bench/results/v8-spike-<date>.json.

Usage:
    bench/.venv/bin/python bench/v8_spike.py [--runs 5]
"""

from __future__ import annotations

import argparse
import json
import statistics
import subprocess
import sys
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

from harness.common import REPO_DIR, RESULTS_DIR, load_average, log, machine_info, now_iso, today, write_json  # noqa: E402

SECTIONS = ("timing", "memory-cold", "memory-snapshot", "memory-contexts")
VARIANTS = {"default": [], "pointer_compression": ["--features", "pointer-compression"]}
EXAMPLE = REPO_DIR / "target" / "release" / "examples" / "v8_spike"


def build(feature_args: list[str]) -> None:
    """Builds the spike example in release mode with the given feature flags."""
    command = ["cargo", "build", "--quiet", "--release", "-p", "perceo-js", "--example", "v8_spike", *feature_args]
    subprocess.run(command, cwd=REPO_DIR, check=True)


def run_section(section: str) -> dict[str, Any]:
    """Runs one section of the spike in a fresh process and returns its report."""
    done = subprocess.run([str(EXAMPLE), section], capture_output=True, text=True, timeout=600, check=True)
    return json.loads(done.stdout)


def median_of_runs(values: list[Any]) -> Any:
    """Field-wise median across runs: numbers are reduced, objects recursed, the rest kept."""
    first = values[0]
    if isinstance(first, bool) or isinstance(first, str):
        return first
    if isinstance(first, (int, float)):
        return round(statistics.median(values), 3)
    if isinstance(first, dict):
        return {key: median_of_runs([value[key] for value in values]) for key in first}
    return first


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="fresh processes per section (default 5)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"v8-spike-{today()}.json")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")

    document: dict[str, Any] = {
        "schema": 1,
        "generated_by": "bench/v8_spike.py",
        "date": today(),
        "started_at": now_iso(),
        "machine": machine_info(),
        "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
        "runs_per_section": args.runs,
        "load_before": load_average(),
        "variants": {},
    }
    for variant, feature_args in VARIANTS.items():
        log(f"v8 spike: building {variant}")
        build(feature_args)
        sections: dict[str, Any] = {}
        for section in SECTIONS:
            log(f"v8 spike: {variant} / {section} x {args.runs}")
            runs = [run_section(section) for _ in range(args.runs)]
            sections[section] = {"median_of_runs": median_of_runs([run["result"] for run in runs]), "runs": runs}
        document["variants"][variant] = {
            "v8_version": runs[0]["v8_version"],
            "pointer_compression": runs[0]["pointer_compression"],
            "sections": sections,
        }
    document.update(finished_at=now_iso(), load_after=load_average())
    write_json(args.out, document)
    log(f"v8 spike: written to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
