"""Cost track: what a page costs to load, for Obscura and headless Chrome.

For every URL in the real-world corpus (the suite's realworld/sites.txt) and
each engine, one cold process loads the page through a local counting proxy:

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

A load counts as rendered by the suite's own rule: exit 0, at least 512 bytes
of DOM and a non-empty <title>. Each URL is loaded `--runs` times per engine
(default 5); per-URL medians come first, corpus statistics are taken over them.

A failed load triggers a connectivity check; if the network is down the run
waits for it and repeats that load, so an outage never becomes a data point.

Not measured here: warm (cached, second-visit) time-to-ready. Both engines run
a fresh process per page in this track, so every load is cold.

Usage:
    bench/.venv/bin/python bench/cost/run.py [--runs 5] [--limit N] [--sites FILE]
"""

from __future__ import annotations

import argparse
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
    now_iso,
    obscura_bin,
    timev_bin,
    today,
    write_json,
)

PAGE_TIMEOUT_S = 60
SAMPLE_INTERVAL_S = 0.03
TUNNEL_DRAIN_S = 0.25
MIN_DOC_BYTES = 512  # the suite's threshold for "rendered"
TOP_HOSTS_KEPT = 8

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
        "--no-sandbox",
        "--disable-gpu",
        "--disable-dev-shm-usage",
        "--virtual-time-budget=4000",
        *CHROME_QUIET_FLAGS,
        f"--proxy-server=http://127.0.0.1:{proxy_port}",
        "--dump-dom",
        url,
    ]


ENGINES: dict[str, Callable[[str, int], list[str]]] = {"obscura": obscura_command, "chrome": chrome_command}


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


def measure(engine: str, url: str, proxy: CountingProxy) -> dict[str, Any]:
    """Loads `url` once in a cold `engine` process and returns one sample."""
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
    title_match = _TITLE.search(html)
    title = re.sub(r"\s+", " ", title_match.group(1)).strip()[:80] if title_match else ""
    rss_match = _MAX_RSS.search(stderr.decode("utf-8", errors="replace"))
    ok = not timed_out and process.returncode == 0 and len(html) >= MIN_DOC_BYTES and bool(title)
    if ok:
        why = ""
    elif timed_out:
        why = "timeout"
    elif process.returncode != 0:
        why = f"exit {process.returncode}"
    elif len(html) < MIN_DOC_BYTES:
        why = "empty"
    else:
        why = "no title"

    down, up, service = split_bytes(snapshot, engine)
    top_hosts = sorted(snapshot.hosts.items(), key=lambda item: -(item[1].bytes_down + item[1].bytes_up))
    return {
        "ok": ok,
        "why": why,
        "ms": round(elapsed_ms, 1),
        "dom_bytes": len(html),
        "title": title,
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
    """Per-engine corpus statistics, over all rendered pages and over the pages both engines rendered."""
    medians = {
        engine: {page["url"]: per_url_medians(page["samples"][engine]) for page in pages} for engine in ENGINES
    }
    rendered = {engine: {url for url, row in rows.items() if row} for engine, rows in medians.items()}
    both = set.intersection(*rendered.values()) if rendered else set()
    summary: dict[str, Any] = {"pages_in_corpus": len(pages), "rendered_by_both": len(both), "engines": {}}
    for engine, rows in medians.items():
        service = [
            sample["browser_service_bytes"] for page in pages for sample in page["samples"][engine] if sample["ok"]
        ]
        summary["engines"][engine] = {
            "rendered_at_least_once": len(rendered[engine]),
            "over_own_rendered_pages": corpus_stats([rows[url] for url in sorted(rendered[engine])]),
            "over_pages_rendered_by_both": corpus_stats([rows[url] for url in sorted(both)]),
            "browser_service_bytes_per_load_median": median(service, 0),
            "never_rendered": sorted(set(rows) - rendered[engine]),
        }
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="loads per URL per engine (default 5)")
    parser.add_argument("--limit", type=int, help="only the first N URLs (for a quick check)")
    parser.add_argument("--sites", type=Path, default=SUITE_DIR / "realworld" / "sites.txt")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"cost-{today()}.json")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")

    try:
        sites = load_sites(args.sites)[: args.limit]
        document: dict[str, Any] = {
            "schema": 1,
            "generated_by": "bench/cost/run.py",
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "method": {
                "doc": (__doc__ or "").strip().split("\n\nUsage:")[0],
                "runs_per_url": args.runs,
                "page_timeout_s": PAGE_TIMEOUT_S,
                "commands": {name: build("<url>", 0) for name, build in ENGINES.items()},
                "chrome_service_hosts_excluded": sorted(CHROME_SERVICE_HOSTS),
            },
            "load_before": load_average(),
        }
        pages = [{"url": url, "samples": {engine: [] for engine in ENGINES}} for url in sites]
        outages = 0
        proxy = CountingProxy()
        proxy.start()
        try:
            for run in range(args.runs):
                log(f"cost: pass {run + 1} of {args.runs} over {len(sites)} pages")
                wait_until_online()
                for page in pages:
                    for engine in ENGINES:
                        sample = measure(engine, page["url"], proxy)
                        if not sample["ok"] and not online():
                            # The load failed because the network is down, not because of the
                            # page or the engine: wait, then take the sample again.
                            outages += 1
                            wait_until_online()
                            sample = measure(engine, page["url"], proxy)
                        page["samples"][engine].append(sample)
                document.update(
                    passes_completed=run + 1,
                    network_outages_waited_out=outages,
                    summary=summarize(pages),
                    pages=pages,
                )
                write_json(args.out, document)
        finally:
            proxy.stop()
        document.update(finished_at=now_iso(), load_after=load_average())
        write_json(args.out, document)
        log(f"cost: written to {args.out}")
    except (SetupError, NetworkDown) as err:
        print(f"cost: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
