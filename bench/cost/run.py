"""Cost track: what a page costs to load, for Obscura, headless Chrome and our own engine.

For every URL in the real-world corpus (the suite's realworld/sites.txt) and
each chosen engine, one cold process loads the page through a local counting proxy:

    bytes transferred   every byte through the proxy, both directions, TLS
                        overhead included (what a proxy provider bills)
    time-to-ready       wall clock from process start to the serialized DOM
    peak memory         sampled every 30 ms over the engine's process tree:
                        (a) summed physical footprint (macOS's per-process
                        private memory, the figure Activity Monitor shows);
                        (b) summed RSS, as the suite's scale.py does, which
                        counts shared pages once per process;
                        (c) largest single process RSS, from wait4 rusage
    sessions per GB     1024 / median peak footprint, one page per session
                        (also given for summed RSS)

Moli (added 15 Dec 2026, a baseline under the 14 Dec rules) runs `moli fetch
--dump html` with its default wait, through the same proxy.

A load by Obscura, Moli or Chrome counts as rendered by the suite's own rule: exit 0,
at least 512 bytes of DOM and a non-empty <title>. Each URL is loaded `--runs`
times per engine (default 5); per-URL medians come first, corpus statistics are
taken over them.

Our engine (`ours`) loads pages statically: it runs no page JavaScript and does
not fetch scripts. It sends Chrome's user agent and companion headers, as
Obscura does (`--user-agent chrome`), so that servers answer both alike. What is timed is `perceo snapshot --level 2`: process
start to the printed snapshot. The suite's rule would count a page that is an
empty shell until its scripts run, so for `ours` a load counts as rendered only
if, in addition, the server answered 2xx and the snapshot has real content:

    visible words >= 30% of the words in headless Chrome's DOM text of the same
    page (one reference load per URL before the passes), or
    visible words >= 50 where Chrome gave no reference.

A page that fails this is recorded as "needs javascript" with both word counts.
The lenient count (the suite's rule alone) is recorded too. For `ours` the
engine's own byte counter is recorded next to the proxy's.

A failed load triggers a connectivity check; if the network is down the run
waits for it and repeats that load, so an outage never becomes a data point.
A pass during which the network went down is thrown away and run again (at
most MAX_PASS_ATTEMPTS times in all), because on a network that comes and goes
the loads that do succeed are slowed too; a pass that overlapped an outage on
every attempt is kept and listed in `passes_overlapping_an_outage`. (Added
15 Dec 2026 after the recorded run's passes 3 to 5 met about 15 outages.)

The file is written after every kept pass; `passes_not_run` lists the passes
still missing, and `finished_at` appears only when all of them ran. With
--resume, a run continues the --out file from its last kept pass, but only if
that file was made with the same engines, runs, URL list, pinned versions,
JavaScript setting, perceo version and engine sources; otherwise it refuses.
Kept passes and Chrome's reference word counts are reused as they are. A
finished file is left alone; a missing one is started. (Added 15 Dec 2026, when
the rerun was stopped after one clean pass.)

Not measured here: warm (cached, second-visit) time-to-ready. Both engines run
a fresh process per page in this track, so every load is cold.

Usage:
    bench/.venv/bin/python bench/cost/run.py [--runs 5] [--limit N] [--sites FILE] [--engines obscura,chrome,ours]
        [--ours-javascript] [--out FILE] [--resume]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any, Callable, Optional, Sequence

import psutil

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from agent.readers import OURS_USER_AGENT, ours_command, use_javascript  # noqa: E402
from agent.tokens.run import chrome_reference, dom_text  # noqa: E402
from cost.proxy import CountingProxy, Snapshot  # noqa: E402
from harness.footprint import phys_footprint  # noqa: E402
from harness.netcheck import NetworkDown, online, wait_until_online  # noqa: E402
from harness.common import (  # noqa: E402
    RESULTS_DIR,
    SUITE_DIR,
    SetupError,
    chrome_bin,
    load_average,
    load_versions,
    log,
    machine_info,
    median,
    moli_bin,
    now_iso,
    obscura_bin,
    ours_bin,
    ours_info,
    p95,
    timev_bin,
    today,
    write_json,
)

PAGE_TIMEOUT_S = 60
SAMPLE_INTERVAL_S = 0.03
TUNNEL_DRAIN_S = 0.25
MIN_DOC_BYTES = 512  # the suite's threshold for "rendered"
TOP_HOSTS_KEPT = 8
# The static-load rule for our engine (see the module docstring).
MIN_SHARE_OF_REFERENCE_WORDS = 0.3
MIN_WORDS_WITHOUT_REFERENCE = 50

_TITLE = re.compile(r"<title[^>]*>(.*?)</title>", re.S | re.I)
_MAX_RSS = re.compile(r"Maximum resident set size \(kbytes\): (\d+)")

# Hosts Chrome contacts for itself (updates, safe browsing, sign-in, field
# trials). For Chrome their bytes are reported separately and never counted as
# page bytes. www.google.com is on the list because headless Chrome opens about
# five connections to it on every launch, even for example.com and with the
# flags below (measured: 19-24 KB per launch). A page that really uses
# www.google.com (reCAPTCHA, for example) is therefore undercounted for Chrome;
# the error is in Chrome's favour. Obscura makes no such requests, so for
# Obscura every host counts.
CHROME_SERVICE_HOSTS = frozenset(
    {
        "accounts.google.com",
        "clients1.google.com",
        "clients2.google.com",
        "clientservices.googleapis.com",
        "content-autofill.googleapis.com",
        "edgedl.me.gvt1.com",
        "optimizationguide-pa.googleapis.com",
        "safebrowsing.googleapis.com",
        "update.googleapis.com",
        "www.google.com",
    }
)

# Chrome flags: the suite's own (first line) plus the proxy and switches that
# silence the browser's background traffic so that it is not billed to the page.
CHROME_QUIET_FLAGS = (
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--disable-default-apps",
    "--disable-domain-reliability",
    "--disable-client-side-phishing-detection",
    "--no-first-run",
    "--no-default-browser-check",
)


def obscura_command(url: str, proxy_port: int) -> list[str]:
    """Obscura's default fetch (adaptive settle, 5 s cap) through the proxy."""
    return [
        str(obscura_bin("no-render")),
        "--proxy",
        f"http://127.0.0.1:{proxy_port}",
        "fetch",
        url,
        "--quiet",
        "--timeout",
        "30",
        "--dump",
        "html",
    ]


def chrome_command(url: str, proxy_port: int) -> list[str]:
    """Headless Chrome as the suite's realworld track runs it, through the proxy."""
    return [
        str(chrome_bin()),
        "--headless",
        "--disable-gpu",
        "--disable-dev-shm-usage",
        "--virtual-time-budget=4000",
        *CHROME_QUIET_FLAGS,
        f"--proxy-server=http://127.0.0.1:{proxy_port}",
        "--dump-dom",
        url,
    ]


def moli_command(url: str, proxy_port: int) -> list[str]:
    """Moli's default fetch (waits for "done", 25 s cap) through the proxy, serialized HTML."""
    return [str(moli_bin()), "fetch", "--http-proxy", f"http://127.0.0.1:{proxy_port}", "--dump", "html", url]


def ours_engine_command(url: str, proxy_port: int) -> list[str]:
    """Our static load and level 2 snapshot, as JSON, through the proxy."""
    return ours_command(ours_bin(), url, level=2, proxy_port=proxy_port)


ENGINES: dict[str, Callable[[str, int], list[str]]] = {
    "obscura": obscura_command,
    "moli": moli_command,
    "chrome": chrome_command,
    "ours": ours_engine_command,
}
DEFAULT_ENGINES = ("obscura", "chrome")
MAX_PASS_ATTEMPTS = 3
MAX_LOAD_ATTEMPTS = 3


def judge_ours(
    returncode: Optional[int], timed_out: bool, stdout: str, reference_words: Optional[int]
) -> dict[str, Any]:
    """Applies the static-load rule to one `perceo snapshot --json` run.

    Returns `ok`, `why` (empty when ok), `suite_rule_ok` (the lenient count) and
    the fields read from the report.
    """
    try:
        report = json.loads(stdout)
    except json.JSONDecodeError:
        report = {}
    if not isinstance(report, dict):
        report = {}
    status = report.get("status")
    title = re.sub(r"\s+", " ", report.get("title") or "").strip()[:80]
    words = (report.get("stats") or {}).get("words") or 0
    document_bytes = (report.get("page") or {}).get("document_bytes") or 0
    suite_rule_ok = not timed_out and returncode == 0 and document_bytes >= MIN_DOC_BYTES and bool(title)
    if reference_words:
        enough_words = words > 0 and words >= MIN_SHARE_OF_REFERENCE_WORDS * reference_words
    else:
        enough_words = words >= MIN_WORDS_WITHOUT_REFERENCE
    if timed_out:
        why = "timeout"
    elif returncode != 0:
        why = f"exit {returncode}: {str(report.get('error', ''))[:120]}"
    elif not isinstance(status, int) or not 200 <= status < 300:
        why = f"http {status}"
    elif document_bytes < MIN_DOC_BYTES:
        why = "empty"
    elif not title:
        why = "no title"
    elif not enough_words:
        against = f"{reference_words} in Chrome" if reference_words else "no Chrome reference"
        why = f"needs javascript ({words} visible words; {against})"
    else:
        why = ""
    transfer = report.get("transfer") or {}
    return {
        "ok": not why,
        "why": why,
        "suite_rule_ok": suite_rule_ok,
        "status": status,
        "title": title,
        "words": words,
        "dom_bytes": document_bytes,
        "own_bytes": transfer.get("bytes_total"),
        "own_connections": transfer.get("connections"),
        "timing_ms": report.get("timing_ms"),
        "stylesheets_loaded": (report.get("page") or {}).get("stylesheets_loaded"),
        "hidden_runs": (report.get("stats") or {}).get("hidden_runs"),
    }


def reference_words(url: str) -> Optional[int]:
    """Words in headless Chrome's DOM text of `url`; None if Chrome did not render it."""
    dom = chrome_reference(url)
    if dom is None and not online():
        wait_until_online()
        dom = chrome_reference(url)
    return len(dom_text(dom).split()) if dom else None


def load_sites(path: Path) -> list[str]:
    """URLs from a sites file (blank lines and `#` comments ignored)."""
    lines = (line.strip() for line in path.read_text(encoding="utf-8").splitlines())
    return [line for line in lines if line and not line.startswith("#")]


class TreeMemorySampler:
    """Samples the summed RSS and physical footprint of a process's descendants until stopped."""

    def __init__(self, root_pid: int) -> None:
        self.peak_rss_bytes = 0
        self.peak_footprint_bytes = 0
        self.peak_processes = 0
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, args=(root_pid,), daemon=True)

    def __enter__(self) -> "TreeMemorySampler":
        self._thread.start()
        return self

    def __exit__(self, *_: object) -> None:
        self._stop.set()
        self._thread.join(timeout=2)

    def _run(self, root_pid: int) -> None:
        try:
            root = psutil.Process(root_pid)
        except psutil.NoSuchProcess:
            return
        while not self._stop.is_set():
            rss = footprint = count = 0
            try:
                # The root is `timev`; the engine is everything below it.
                for child in root.children(recursive=True):
                    try:
                        rss += child.memory_info().rss
                    except (psutil.NoSuchProcess, psutil.AccessDenied):
                        continue
                    footprint += phys_footprint(child.pid) or 0
                    count += 1
            except (psutil.NoSuchProcess, psutil.AccessDenied):
                return
            self.peak_rss_bytes = max(self.peak_rss_bytes, rss)
            self.peak_footprint_bytes = max(self.peak_footprint_bytes, footprint)
            self.peak_processes = max(self.peak_processes, count)
            self._stop.wait(SAMPLE_INTERVAL_S)


def kill_process_group(process: subprocess.Popen) -> None:
    """Kills the measured command and everything it started."""
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


def megabytes(byte_count: int) -> Optional[float]:
    """Bytes as MiB with one decimal; None for zero (nothing was sampled)."""
    return round(byte_count / 2**20, 1) if byte_count else None


def split_bytes(snapshot: Snapshot, engine: str) -> tuple[int, int, int]:
    """(page bytes down, page bytes up, browser-service bytes) from a proxy snapshot."""
    service_hosts = CHROME_SERVICE_HOSTS if engine == "chrome" else frozenset()
    down = up = service = 0
    for host, count in snapshot.hosts.items():
        if host in service_hosts:
            service += count.bytes_down + count.bytes_up
        else:
            down += count.bytes_down
            up += count.bytes_up
    return down, up, service


def measure(engine: str, url: str, proxy: CountingProxy, chrome_words: Optional[int] = None) -> dict[str, Any]:
    """Loads `url` once in a cold `engine` process and returns one sample.

    `chrome_words` is the reference word count used to judge our engine's loads.
    """
    command = [str(timev_bin()), *ENGINES[engine](url, proxy.port)]
    proxy.reset()
    started = time.monotonic()
    process = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,  # own process group, so a timeout can kill the whole tree
    )
    timed_out = False
    with TreeMemorySampler(process.pid) as sampler:
        try:
            stdout, stderr = process.communicate(timeout=PAGE_TIMEOUT_S)
        except subprocess.TimeoutExpired:
            timed_out = True
            kill_process_group(process)
            stdout, stderr = process.communicate()
    elapsed_ms = (time.monotonic() - started) * 1000.0
    kill_process_group(process)  # helpers that outlive the main process must not bleed into the next load
    time.sleep(TUNNEL_DRAIN_S)
    snapshot = proxy.snapshot()

    html = stdout.decode("utf-8", errors="replace")
    rss_match = _MAX_RSS.search(stderr.decode("utf-8", errors="replace"))
    extra: dict[str, Any] = {}
    if engine == "ours":
        verdict = judge_ours(process.returncode, timed_out, html, chrome_words)
        ok, why, title, dom_bytes = verdict["ok"], verdict["why"], verdict["title"], verdict["dom_bytes"]
        extra = {key: verdict[key] for key in verdict if key not in ("ok", "why", "title", "dom_bytes")}
    else:
        title_match = _TITLE.search(html)
        title = re.sub(r"\s+", " ", title_match.group(1)).strip()[:80] if title_match else ""
        dom_bytes = len(html)
        ok = not timed_out and process.returncode == 0 and dom_bytes >= MIN_DOC_BYTES and bool(title)
        if ok:
            why = ""
        elif timed_out:
            why = "timeout"
        elif process.returncode != 0:
            why = f"exit {process.returncode}"
        elif dom_bytes < MIN_DOC_BYTES:
            why = "empty"
        else:
            why = "no title"

    down, up, service = split_bytes(snapshot, engine)
    top_hosts = sorted(snapshot.hosts.items(), key=lambda item: -(item[1].bytes_down + item[1].bytes_up))
    return {
        "ok": ok,
        "why": why,
        "ms": round(elapsed_ms, 1),
        "dom_bytes": dom_bytes,
        "title": title,
        **extra,
        "bytes_down": down,
        "bytes_up": up,
        "browser_service_bytes": service,
        "connections": snapshot.connections,
        "hosts": len(snapshot.hosts),
        "failed_connects": snapshot.failed_connects,
        "peak_tree_footprint_mb": megabytes(sampler.peak_footprint_bytes),
        "peak_tree_rss_mb": megabytes(sampler.peak_rss_bytes),
        "peak_tree_processes": sampler.peak_processes,
        "max_process_rss_mb": round(int(rss_match.group(1)) / 1024, 1) if rss_match else None,
        "top_hosts": [
            {"host": host, "bytes": count.bytes_down + count.bytes_up}
            for host, count in top_hosts[:TOP_HOSTS_KEPT]
        ],
    }


def per_url_medians(samples: Sequence[dict[str, Any]]) -> Optional[dict[str, Any]]:
    """Medians over the rendered samples of one URL for one engine (None if never rendered)."""
    ok = [s for s in samples if s["ok"]]
    if not ok:
        return None
    return {
        "rendered": len(ok),
        "words": median((s.get("words") for s in ok), 0),
        "own_bytes": median((s.get("own_bytes") for s in ok), 0),
        "bytes": median((s["bytes_down"] + s["bytes_up"] for s in ok), 0),
        "ms": median(s["ms"] for s in ok),
        "peak_tree_footprint_mb": median(s["peak_tree_footprint_mb"] for s in ok),
        "peak_tree_rss_mb": median(s["peak_tree_rss_mb"] for s in ok),
        "max_process_rss_mb": median(s["max_process_rss_mb"] for s in ok),
        "connections": median((s["connections"] for s in ok), 0),
        "hosts": median((s["hosts"] for s in ok), 0),
    }


def corpus_stats(per_url: Sequence[dict[str, Any]]) -> dict[str, Any]:
    """Corpus-level statistics over per-URL medians."""
    if not per_url:
        return {"pages": 0}
    megabyte = 2**20
    page_bytes = [row["bytes"] for row in per_url]
    stats: dict[str, Any] = {
        "pages": len(per_url),
        "bytes_per_page_median_mb": round(statistics.median(page_bytes) / megabyte, 3),
        "bytes_per_page_mean_mb": round(statistics.fmean(page_bytes) / megabyte, 3),
        "bytes_total_mb": round(sum(page_bytes) / megabyte, 1),
        "time_to_ready_median_ms": median(row["ms"] for row in per_url),
        "time_to_ready_p95_ms": p95(row["ms"] for row in per_url),
        "time_to_ready_mean_ms": round(statistics.fmean(row["ms"] for row in per_url), 1),
        "max_process_rss_median_mb": median(row["max_process_rss_mb"] for row in per_url),
        "connections_per_page_median": median((row["connections"] for row in per_url), 0),
        "hosts_per_page_median": median((row["hosts"] for row in per_url), 0),
    }
    for key in ("footprint", "rss"):
        values = [row[f"peak_tree_{key}_mb"] for row in per_url if row[f"peak_tree_{key}_mb"]]
        middle = median(values)
        mean = round(statistics.fmean(values), 1) if values else None
        stats[f"peak_tree_{key}_median_mb"] = middle
        stats[f"peak_tree_{key}_mean_mb"] = mean
        stats[f"sessions_per_gb_at_median_{key}"] = round(1024 / middle, 1) if middle else None
        stats[f"sessions_per_gb_at_mean_{key}"] = round(1024 / mean, 1) if mean else None
    return stats


def summarize(pages: Sequence[dict[str, Any]]) -> dict[str, Any]:
    """Per-engine corpus statistics, over all rendered pages and over the pages every engine rendered."""
    engines = list(pages[0]["samples"]) if pages else []
    medians = {
        engine: {page["url"]: per_url_medians(page["samples"][engine]) for page in pages} for engine in engines
    }
    rendered = {engine: {url for url, row in rows.items() if row} for engine, rows in medians.items()}
    both = set.intersection(*rendered.values()) if rendered else set()
    passes = max((len(page["samples"][engine]) for page in pages for engine in engines), default=0)
    summary: dict[str, Any] = {"pages_in_corpus": len(pages), "rendered_by_all_engines": len(both), "engines": {}}
    for engine, rows in medians.items():
        service = [
            sample["browser_service_bytes"] for page in pages for sample in page["samples"][engine] if sample["ok"]
        ]
        # How many pages each pass rendered: the figure the real-world track reports.
        per_pass = [
            sum(1 for page in pages if len(page["samples"][engine]) > index and page["samples"][engine][index]["ok"])
            for index in range(passes)
        ]
        summary["engines"][engine] = {
            "rendered_at_least_once": len(rendered[engine]),
            "rendered_per_pass": per_pass,
            "rendered_median_of_passes": median(per_pass, 1),
            "over_own_rendered_pages": corpus_stats([rows[url] for url in sorted(rendered[engine])]),
            "over_pages_rendered_by_all_engines": corpus_stats([rows[url] for url in sorted(both)]),
            "browser_service_bytes_per_load_median": median(service, 0),
            "never_rendered": sorted(set(rows) - rendered[engine]),
        }
        if engine == "ours":
            lenient = [
                sum(
                    1
                    for page in pages
                    if len(page["samples"][engine]) > index and page["samples"][engine][index].get("suite_rule_ok")
                )
                for index in range(passes)
            ]
            reasons: dict[str, int] = {}
            for page in pages:
                # One reason per page that never rendered: that of its last load.
                samples = page["samples"][engine]
                if samples and not any(sample["ok"] for sample in samples):
                    reason = re.sub(r" \(.*\)$", "", samples[-1]["why"].split(":")[0])
                    reasons[reason] = reasons.get(reason, 0) + 1
            own = [rows[url]["own_bytes"] for url in sorted(rendered[engine]) if rows[url]["own_bytes"]]
            proxied = [rows[url]["bytes"] for url in sorted(rendered[engine]) if rows[url]["own_bytes"]]
            summary["engines"][engine].update(
                rendered_per_pass_by_the_suite_rule_alone=lenient,
                never_rendered_by_reason=dict(sorted(reasons.items())),
                own_counter_over_proxy_counter_median=(
                    median((a / b for a, b in zip(own, proxied) if b), 4) if own else None
                ),
            )
    return summary


def run_pass(pages: Sequence[dict[str, Any]], engines: Sequence[str], proxy: CountingProxy) -> int:
    """One sample per page and engine, appended to each page's samples. Returns the outages met.

    A load that fails while the network is down is taken again once the network is back (at most
    MAX_LOAD_ATTEMPTS loads in all); a failure with the network up is the page's or the engine's.
    """
    outages = 0
    for page in pages:
        for engine in engines:
            chrome_words = page.get("chrome_reference_words")
            sample = measure(engine, page["url"], proxy, chrome_words)
            for _ in range(MAX_LOAD_ATTEMPTS - 1):
                if sample["ok"] or online():
                    break
                outages += 1
                wait_until_online()
                sample = measure(engine, page["url"], proxy, chrome_words)
            page["samples"][engine].append(sample)
    return outages


def run_passes(
    pages: Sequence[dict[str, Any]],
    engines: Sequence[str],
    proxy: CountingProxy,
    runs: int,
    after_pass: Callable[[int, int, list[int], int], None],
    done: int = 0,
    outages: int = 0,
    dropped: int = 0,
    overlapping: Optional[list[int]] = None,
) -> None:
    """Passes done+1 to `runs`; a pass that met an outage is dropped and run again, up to MAX_PASS_ATTEMPTS.

    after_pass(passes done, outages so far, passes kept despite an outage, passes dropped) is
    called after every kept pass, so the caller can checkpoint. done, outages, dropped and
    overlapping carry over the counts of a resumed file.
    """
    overlapping = list(overlapping or [])
    for run in range(done, runs):
        for attempt in range(1, MAX_PASS_ATTEMPTS + 1):
            log(f"cost: pass {run + 1} of {runs} over {len(pages)} pages (attempt {attempt})")
            wait_until_online()
            met = run_pass(pages, engines, proxy)
            outages += met
            if not met:
                break
            if attempt == MAX_PASS_ATTEMPTS:
                log(f"cost: pass {run + 1} met {met} outages on every attempt; kept and listed")
                overlapping.append(run + 1)
                break
            log(f"cost: pass {run + 1} met {met} outages; dropping it and running it again")
            dropped += 1
            for page in pages:
                for engine in engines:
                    page["samples"][engine].pop()
        after_pass(run + 1, outages, overlapping, dropped)


def resume_mismatches(
    document: dict[str, Any],
    engines: Sequence[str],
    runs: int,
    urls: Sequence[str],
    pins: dict[str, Any],
    javascript: bool,
    perceo_version: Optional[str],
) -> list[str]:
    """Why `document` cannot be continued with these settings; empty when it can."""
    problems: list[str] = []
    if document.get("schema") != 2:
        problems.append(f"schema {document.get('schema')!r}, expected 2")
    if document.get("engines") != list(engines):
        problems.append(f"engines {document.get('engines')} in the file, {list(engines)} asked for")
    if document.get("method", {}).get("runs_per_url") != runs:
        problems.append(f"runs {document.get('method', {}).get('runs_per_url')} in the file, {runs} asked for")
    pages = document.get("pages", [])
    if [page.get("url") for page in pages] != list(urls):
        problems.append("the URL list differs")
    if document.get("pins") != pins:
        problems.append("the pinned versions differ")
    if "ours" in engines:
        recorded = document.get("perceo", {})
        if recorded.get("javascript") != javascript:
            problems.append(f"javascript {recorded.get('javascript')} in the file, {javascript} asked for")
        if recorded.get("version") != perceo_version:
            problems.append(f"perceo {recorded.get('version')!r} in the file, {perceo_version!r} now")
    done = document.get("passes_completed", 0)
    if not isinstance(done, int) or not 0 <= done <= runs:
        problems.append(f"passes_completed {done!r} is not between 0 and {runs}")
    elif any(len(page.get("samples", {}).get(engine, [])) != done for page in pages for engine in engines):
        problems.append(f"some page does not have exactly {done} samples per engine")
    return problems


def engine_sources_changed_since(commit: str) -> bool:
    """True if the engine's sources differ between `commit` and the working tree.

    Integration tests (crates/*/tests) are left out: they are not built into the binary.
    """
    sources = ["crates", ":(exclude,glob)crates/*/tests/**", "Cargo.toml", "Cargo.lock"]
    result = subprocess.run(
        ["git", "-C", str(Path(__file__).resolve().parents[2]), "diff", "--quiet", commit, "--", *sources],
        capture_output=True,
        timeout=30,
    )
    return result.returncode != 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="loads per URL per engine (default 5)")
    parser.add_argument("--limit", type=int, help="only the first N URLs (for a quick check)")
    parser.add_argument("--sites", type=Path, default=SUITE_DIR / "realworld" / "sites.txt")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"cost-{today()}.json")
    parser.add_argument(
        "--engines",
        default=",".join(DEFAULT_ENGINES),
        help=f"comma-separated, from: {', '.join(ENGINES)} (default: {','.join(DEFAULT_ENGINES)})",
    )
    parser.add_argument("--ours-javascript", action="store_true", help="run our engine with --javascript")
    parser.add_argument(
        "--resume",
        action="store_true",
        help="continue --out from its last kept pass if it was made with the same settings (start it if absent)",
    )
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")
    if args.ours_javascript:
        use_javascript()
    engines = [name.strip() for name in args.engines.split(",") if name.strip()]
    if not engines or any(name not in ENGINES for name in engines) or len(set(engines)) != len(engines):
        parser.error(f"--engines must name some of: {', '.join(ENGINES)}")

    try:
        sites = load_sites(args.sites)[: args.limit]
        if args.resume and args.out.exists():
            return resume(args, engines, sites)
        document: dict[str, Any] = {
            "schema": 2,
            "generated_by": "bench/cost/run.py",
            "engines": engines,
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "method": {
                "doc": (__doc__ or "").strip().split("\n\nUsage:")[0],
                "runs_per_url": args.runs,
                "page_timeout_s": PAGE_TIMEOUT_S,
                "commands": {name: ENGINES[name]("<url>", 0) for name in engines},
                "chrome_service_hosts_excluded": sorted(CHROME_SERVICE_HOSTS),
            },
            "load_before": load_average(),
        }
        pages: list[dict[str, Any]] = [{"url": url, "samples": {engine: [] for engine in engines}} for url in sites]
        document["passes_not_run"] = list(range(1, args.runs + 1))
        if "ours" in engines:
            document["perceo"] = ours_info()
            document["perceo"]["user_agent"] = OURS_USER_AGENT
            document["perceo"]["javascript"] = args.ours_javascript
            document["method"]["static_rule"] = {
                "min_share_of_chrome_reference_words": MIN_SHARE_OF_REFERENCE_WORDS,
                "min_words_without_reference": MIN_WORDS_WITHOUT_REFERENCE,
            }
            log(f"cost: Chrome reference word counts for {len(sites)} pages")
            wait_until_online()
            for page in pages:
                page["chrome_reference_words"] = reference_words(page["url"])
            document.update(reference_finished_at=now_iso(), load_after_reference=load_average())
        run_and_write(document, pages, engines, args.runs, args.out)
    except (SetupError, NetworkDown) as err:
        print(f"cost: {err}", file=sys.stderr)
        return 2
    return 0


def run_and_write(
    document: dict[str, Any], pages: list[dict[str, Any]], engines: Sequence[str], runs: int, out: Path
) -> None:
    """Runs the passes still missing from `document`, writing it after each kept pass and at the end."""
    proxy = CountingProxy()
    proxy.start()
    try:

        def checkpoint(done: int, outages: int, overlapping: list[int], dropped: int) -> None:
            document.setdefault("load_per_pass", []).append(load_average())
            document.update(
                passes_completed=done,
                passes_not_run=list(range(done + 1, runs + 1)),
                network_outages_waited_out=outages,
                passes_dropped_for_an_outage=dropped,
                passes_overlapping_an_outage=overlapping,
                summary=summarize(pages),
                pages=pages,
            )
            write_json(out, document)

        run_passes(
            pages,
            engines,
            proxy,
            runs,
            checkpoint,
            done=document.get("passes_completed", 0),
            outages=document.get("network_outages_waited_out", 0),
            dropped=document.get("passes_dropped_for_an_outage", 0),
            overlapping=document.get("passes_overlapping_an_outage", []),
        )
    finally:
        proxy.stop()
    document.update(finished_at=now_iso(), load_after=load_average())
    write_json(out, document)
    log(f"cost: written to {out}")


def resume(args: argparse.Namespace, engines: Sequence[str], sites: Sequence[str]) -> int:
    """Continues args.out from its last kept pass, or refuses if it was made with other settings."""
    document = json.loads(args.out.read_text(encoding="utf-8"))
    perceo = ours_info() if "ours" in engines else {}
    problems = resume_mismatches(
        document, engines, args.runs, sites, load_versions(), args.ours_javascript, perceo.get("version")
    )
    if "ours" in engines:
        recorded_commit = document.get("perceo", {}).get("commit", "")
        if perceo.get("engine_sources_modified") or engine_sources_changed_since(recorded_commit):
            problems.append(f"the engine's sources changed since {recorded_commit[:7]}, which the file measured")
    if problems:
        print(f"cost: will not resume {args.out}: " + "; ".join(problems), file=sys.stderr)
        return 2
    if "finished_at" in document:
        log(f"cost: {args.out} is already finished; nothing to resume")
        return 0
    done = document.get("passes_completed", 0)
    log(f"cost: resuming {args.out} after pass {done} of {args.runs}")
    document.setdefault("resumed", []).append(
        {"at": now_iso(), "after_pass": done, "commit": perceo.get("commit"), "load": load_average()}
    )
    run_and_write(document, document["pages"], engines, args.runs, args.out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
