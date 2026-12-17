"""Shared helpers for the benchmark harness: paths, pins, machine facts, JSON."""

from __future__ import annotations

import datetime as dt
import json
import math
import hashlib
import os
import platform
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any, Iterable, Mapping, Optional, Sequence

BENCH_DIR = Path(__file__).resolve().parent.parent
REPO_DIR = BENCH_DIR.parent
CACHE_DIR = BENCH_DIR / ".cache"
RESULTS_DIR = BENCH_DIR / "results"
SUITE_DIR = CACHE_DIR / "obscura-benchmark"
TIMEV_BIN = REPO_DIR / "target" / "release" / "timev"
# PERCEO_BIN measures another build, such as one kept from before a change, so that engine work can
# go on while a long run uses it.
OURS_BIN = Path(os.environ.get("PERCEO_BIN") or REPO_DIR / "target" / "release" / "perceo")

OBSCURA_VARIANTS = ("no-render", "default")


class SetupError(RuntimeError):
    """Raised when something bench/setup.sh should have provided is missing."""


def load_versions() -> dict[str, str]:
    """Parses bench/versions.env (KEY=value lines, `#` comments)."""
    versions: dict[str, str] = {}
    for raw in (BENCH_DIR / "versions.env").read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        key, sep, value = line.partition("=")
        if not sep:
            raise SetupError(f"versions.env: not a KEY=value line: {raw!r}")
        versions[key.strip()] = value.strip()
    return versions


def _require_executable(path: Path, what: str) -> Path:
    if not (path.is_file() and os.access(path, os.X_OK)):
        raise SetupError(f"{what} not found at {path}; run bench/setup.sh first")
    return path


def obscura_bin(variant: str = "no-render") -> Path:
    """Path of the pinned official Obscura binary for `variant`."""
    if variant not in OBSCURA_VARIANTS:
        raise ValueError(f"unknown Obscura variant {variant!r}; expected one of {OBSCURA_VARIANTS}")
    tag = load_versions()["OBSCURA_TAG"]
    return _require_executable(CACHE_DIR / "obscura" / tag / variant / "obscura", f"Obscura ({variant})")


def chrome_bin() -> Path:
    """Path of the pinned Chrome for Testing binary."""
    version = load_versions()["CHROME_VERSION"]
    app = "Google Chrome for Testing"
    path = CACHE_DIR / "chrome" / version / "chrome-mac-arm64" / f"{app}.app" / "Contents" / "MacOS" / app
    return _require_executable(path, "Chrome for Testing")


def moli_bin() -> Path:
    """Path of the pinned Moli release binary."""
    tag = load_versions()["MOLI_TAG"]
    return _require_executable(CACHE_DIR / "moli" / tag / "moli", "Moli")


def lightpanda_bin() -> Path:
    """Path of the pinned Lightpanda release binary."""
    tag = load_versions()["LIGHTPANDA_TAG"]
    return _require_executable(CACHE_DIR / "lightpanda" / tag / "lightpanda", "Lightpanda")


def agent_browser_bin() -> Path:
    """Path of the pinned agent-browser native binary, installed project-local by setup.sh."""
    path = CACHE_DIR / "agent-browser" / "node_modules" / "@agent-browser" / "cli-darwin-arm64" / "bin" / "agent-browser"
    return _require_executable(path, "agent-browser")


def agent_browser_home() -> Path:
    """The HOME agent-browser runs with, so its daemon state stays inside bench/.cache."""
    path = CACHE_DIR / "agent-browser-home"
    path.mkdir(parents=True, exist_ok=True)
    return path


def ours_bin() -> Path:
    """Path of our own engine's release binary (`cargo build --release -p perceo-cli`)."""
    if not (OURS_BIN.is_file() and os.access(OURS_BIN, os.X_OK)):
        raise SetupError(f"perceo not found at {OURS_BIN}; run: cargo build --release -p perceo-cli")
    return OURS_BIN


# `find` reads a page a second time, with its scripts, only since 17 Dec 2026
# (RESULTS.md 15.2); each tokens result says how many questions that touched.
OURS_JAVASCRIPT = "none, except that `find` reads a page again with its scripts when a question matches nothing on it"


def ours_info() -> dict[str, str]:
    """Which build of our engine is measured: its version line and the commit it was built from."""
    kept = OURS_BIN.with_suffix(".commit")  # beside a kept binary (PERCEO_BIN): the commit it was built from
    if kept.is_file():
        return {
            "version": _command_output([str(OURS_BIN), "--version"]),
            "binary_sha256": hashlib.sha256(ours_bin().read_bytes()).hexdigest(),
            "commit": kept.read_text().strip(),
            "engine_sources_modified": False,
            "javascript": OURS_JAVASCRIPT,
        }
    status = _command_output(["git", "-C", str(REPO_DIR), "status", "--porcelain", "--", "crates", "Cargo.toml", "Cargo.lock"])
    return {
        "version": _command_output([str(OURS_BIN), "--version"]),
        "binary_sha256": hashlib.sha256(ours_bin().read_bytes()).hexdigest(),
        "commit": _command_output(["git", "-C", str(REPO_DIR), "rev-parse", "HEAD"]),
        # _command_output reports empty output as "unavailable: exit 0": a clean tree.
        "engine_sources_modified": not status.startswith("unavailable: exit 0"),
        "javascript": OURS_JAVASCRIPT,
    }


def timev_bin() -> Path:
    """Path of the peak-memory helper built from bench/timev."""
    return _require_executable(TIMEV_BIN, "timev")


def suite_script(relative: str) -> Path:
    """Path of a script inside the pinned obscura-benchmark checkout."""
    path = SUITE_DIR / relative
    if not path.is_file():
        raise SetupError(f"suite script {relative} not found; run bench/setup.sh first")
    return path


def _command_output(argv: Sequence[str]) -> str:
    """First line a command prints, or "unavailable: <reason>" (never raises)."""
    try:
        done = subprocess.run(argv, capture_output=True, text=True, timeout=20, check=False)
    except (OSError, subprocess.TimeoutExpired) as err:
        return f"unavailable: {err}"
    text = (done.stdout or done.stderr).strip()
    return text.splitlines()[0].strip() if text else f"unavailable: exit {done.returncode}"


def _sysctl(name: str) -> str:
    return _command_output(["sysctl", "-n", name])


def load_average() -> list[float]:
    """1, 5 and 15 minute load averages, rounded."""
    return [round(value, 2) for value in os.getloadavg()]


def machine_info() -> dict[str, Any]:
    """Hardware, OS and tool versions for the results header."""
    versions = load_versions()
    info: dict[str, Any] = {
        "os": f"{_command_output(['sw_vers', '-productName'])} {_command_output(['sw_vers', '-productVersion'])}"
        f" ({_command_output(['sw_vers', '-buildVersion'])})",
        "kernel": platform.release(),
        "arch": platform.machine(),
        "cpu": _sysctl("machdep.cpu.brand_string"),
        "cores_total": int(_sysctl("hw.ncpu")),
        "cores_performance": int(_sysctl("hw.perflevel0.physicalcpu")),
        "cores_efficiency": int(_sysctl("hw.perflevel1.physicalcpu")),
        "memory_gb": round(int(_sysctl("hw.memsize")) / 2**30, 1),
        "python": platform.python_version(),
        "rustc": _command_output(["rustc", "--version"]),
        "obscura_tag": versions["OBSCURA_TAG"],
        "obscura_tag_commit": versions["OBSCURA_TAG_COMMIT"],
        "obscura_bench_commit": versions["OBSCURA_BENCH_COMMIT"],
        "chrome_for_testing": versions["CHROME_VERSION"],
    }
    for variant in OBSCURA_VARIANTS:
        try:
            info[f"obscura_{variant.replace('-', '_')}_version"] = _command_output(
                [str(obscura_bin(variant)), "--version"]
            )
        except SetupError as err:
            info[f"obscura_{variant.replace('-', '_')}_version"] = f"unavailable: {err}"
    return info


def now_iso() -> str:
    """Current local time with UTC offset, to the second."""
    return dt.datetime.now().astimezone().isoformat(timespec="seconds")


def today() -> str:
    """Local date as YYYY-MM-DD (used in results file names)."""
    return dt.date.today().isoformat()


def median(values: Iterable[Optional[float]], digits: int = 1) -> Optional[float]:
    """Median of the non-None values, rounded; None when there are none."""
    present = [value for value in values if value is not None]
    return round(statistics.median(present), digits) if present else None


def p95(values: Iterable[Optional[float]], digits: int = 1) -> Optional[float]:
    """95th percentile of the non-None values by the nearest-rank method (an observed value,
    never interpolated), rounded; None when there are none."""
    present = sorted(value for value in values if value is not None)
    if not present:
        return None
    rank = math.ceil(0.95 * len(present))
    return round(present[rank - 1], digits)


def read_json(path: Path) -> Any:
    """Reads a JSON file."""
    with path.open(encoding="utf-8") as handle:
        return json.load(handle)


def write_json(path: Path, payload: Mapping[str, Any]) -> None:
    """Writes JSON atomically: a crash never leaves a half-written results file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", dir=path.parent, prefix=path.name, suffix=".part", delete=False
    )
    try:
        with handle:
            json.dump(payload, handle, indent=2, sort_keys=False)
            handle.write("\n")
        os.replace(handle.name, path)
    except BaseException:
        os.unlink(handle.name)
        raise


def log(message: str) -> None:
    """Progress line on stderr, flushed so background runs can be followed."""
    print(f"[{dt.datetime.now().strftime('%H:%M:%S')}] {message}", file=sys.stderr, flush=True)
