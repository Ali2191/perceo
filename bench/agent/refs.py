"""Ref stability: does the same element get the same reference when a page is loaded again?

An agent reads a snapshot, then acts on a reference from it, often after the
page was loaded again (a new session, a retry, a page re-opened). The 14 Dec
2026 rules ask for this row with a target of at least 99%. Fixed on 15 Dec
2026, before any measurement:

- Each of the 98 real-world pages is loaded twice, back to back, each time in
  a fresh process or session, by every engine that hands out references:
    ours                 `perceo snapshot --level 1` (Chrome's user agent; static,
                         as `perceo mcp` reads first)
    ours_javascript      the same with `--javascript`
    obscura              MCP `browser_navigate` + `browser_snapshot` (no character cut)
    agent_browser        `open` + `snapshot`
- From each reading, every (reference, description) pair is taken: the
  description is the rest of the element's line with the reference removed.
- Elements are matched across the two loads by description, the k-th
  occurrence of a description in the first load with the k-th in the second.
  Elements whose description is only in one load (content that changed
  between loads, such as "3 hours ago") are not matched; their count is
  reported.
- Stability = matched elements with the same reference / matched elements.
  Reported per page and pooled over all matched elements, with the median.
  A page where either load failed, or with no matched element, is left out
  and listed.
- Added on 16 Dec 2026, before the new references were measured: our references
  are now derived from what an element is, and elements are matched here by
  their description, so the figure above is partly true by construction. The
  second figure is not: **misdirected** = references of the first load that
  exist in the second load and stand for an element with another description
  (an agent using one would act on the wrong element), as a share of the
  first load's references. References that no longer exist are harmless (the
  agent is told so) and are counted as **gone**. An element that stayed and
  only changed its text ("3 hours ago") is counted as misdirected too, which
  makes this an upper limit for references that are positions.
- Corrected on 16 Dec 2026: the lines `group "..."` in our output are headings
  without a reference, but were read as elements whose reference is "group",
  which never changes. That raised our own figure of 15 Dec (96.2%). The
  comparison of 16 Dec measures both versions with the corrected reader. The rule and the target
  above are unchanged.

Usage:
    bench/.venv/bin/python bench/agent/refs.py [--engine all|ours|...] [--limit N] [--out PATH]
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path
from typing import Any, Callable

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

from agent.readers import OURS_USER_AGENT, AgentBrowser, ObscuraMcp, ReaderError  # noqa: E402
from harness.common import (  # noqa: E402
    CACHE_DIR,
    RESULTS_DIR,
    SetupError,
    agent_browser_bin,
    agent_browser_home,
    chrome_bin,
    load_average,
    load_versions,
    log,
    machine_info,
    median,
    now_iso,
    obscura_bin,
    ours_bin,
    ours_info,
    today,
    write_json,
)

SITES = CACHE_DIR / "obscura-benchmark" / "realworld" / "sites.txt"
ENGINES = ("ours", "ours_javascript", "obscura", "agent_browser")
UNLIMITED_CHARS = 100_000_000
OURS_TIMEOUT_S = 60

Pairs = list[tuple[str, str]]

# ours, L1:  " e1v link "Skydive" -> openai.com/..."   (a reference, then the element)
# A line `group "Pizza Size"` is a heading without a reference.
OURS_LINE = re.compile(r"^\s*(?!group\s)([a-z][0-9a-z]*)\s+(\S.*)$")
# Obscura:   'ref=e1-12 a "Skydive" role=link'
OBSCURA_REF = re.compile(r"\bref=(\S+)")
# agent-browser: '- link "Skydive" [ref=e12]'
AGENT_BROWSER_REF = re.compile(r"\[ref=([^\]]+)\]")


def ours_pairs(text: str) -> Pairs:
    """Pairs from a level 1 snapshot: every line after `L1` that starts with a reference."""
    lines = text.splitlines()
    try:
        start = lines.index("L1") + 1
    except ValueError:
        return []
    pairs = []
    for line in lines[start:]:
        match = OURS_LINE.match(line)
        if match:
            pairs.append((match.group(1), " ".join(match.group(2).split())))
    return pairs


def marked_pairs(text: str, pattern: re.Pattern[str]) -> Pairs:
    """Pairs from lines carrying a `ref=` mark: the reference and the line without it."""
    pairs = []
    for line in text.splitlines():
        match = pattern.search(line)
        if match:
            description = pattern.sub("", line).strip().lstrip("- ").strip()
            pairs.append((match.group(1), " ".join(description.split())))
    return pairs


def stability(first: Pairs, second: Pairs) -> dict[str, int]:
    """Matched elements (by description, k-th with k-th) and how many kept their reference."""
    later: dict[str, list[str]] = defaultdict(list)
    for reference, description in second:
        later[description].append(reference)
    seen: dict[str, int] = defaultdict(int)
    matched = same = 0
    for reference, description in first:
        index = seen[description]
        seen[description] += 1
        if index < len(later[description]):
            matched += 1
            same += reference == later[description][index]
    now = dict(second)
    misdirected = sum(reference in now and now[reference] != description for reference, description in first)
    gone = sum(reference not in now for reference, _ in first)
    return {
        "elements_first": len(first),
        "elements_second": len(second),
        "matched": matched,
        "same": same,
        "misdirected": misdirected,
        "gone": gone,
    }


def read_ours(url: str, javascript: bool) -> str:
    command = [str(ours_bin()), "snapshot", url, "--level", "1", "--user-agent", OURS_USER_AGENT]
    if javascript:
        command.append("--javascript")
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=OURS_TIMEOUT_S, check=False)
    except subprocess.TimeoutExpired as err:
        raise ReaderError(f"perceo timed out after {OURS_TIMEOUT_S} s") from err
    if done.returncode != 0:
        raise ReaderError(f"perceo exited {done.returncode}: {done.stderr.strip()[-200:]}")
    return done.stdout


def read_obscura(url: str) -> str:
    with ObscuraMcp(obscura_bin("no-render")) as mcp:
        mcp.call_tool("browser_navigate", {"url": url})
        return mcp.call_tool("browser_snapshot", {"max_chars": UNLIMITED_CHARS})


def read_agent_browser(url: str) -> str:
    with AgentBrowser(agent_browser_bin(), chrome_bin(), agent_browser_home(), session="refs") as browser:
        browser.open(url)
        return browser.snapshot()


READERS: dict[str, tuple[Callable[[str], str], Callable[[str], Pairs]]] = {
    "ours": (lambda url: read_ours(url, False), ours_pairs),
    "ours_javascript": (lambda url: read_ours(url, True), ours_pairs),
    "obscura": (read_obscura, lambda text: marked_pairs(text, OBSCURA_REF)),
    "agent_browser": (read_agent_browser, lambda text: marked_pairs(text, AGENT_BROWSER_REF)),
}


def measure(engine: str, url: str) -> dict[str, Any]:
    read, parse = READERS[engine]
    loads: list[Pairs] = []
    for _ in range(2):
        try:
            loads.append(parse(read(url)))
        except ReaderError as err:
            return {"url": url, "excluded": f"load {len(loads) + 1} failed: {err}"}
    result: dict[str, Any] = {"url": url, **stability(loads[0], loads[1])}
    if result["matched"] == 0:
        result["excluded"] = "no element matched across the two loads"
    return result


def summarize(pages: list[dict[str, Any]]) -> dict[str, Any]:
    measured = [page for page in pages if "excluded" not in page]
    matched = sum(page["matched"] for page in measured)
    same = sum(page["same"] for page in measured)
    first = sum(page["elements_first"] for page in measured)
    misdirected = sum(page["misdirected"] for page in measured)
    per_page = [100 * page["same"] / page["matched"] for page in measured]
    return {
        "pages": len(pages),
        "pages_measured": len(measured),
        "pages_excluded": {page["url"]: page["excluded"] for page in pages if "excluded" in page},
        "elements_matched": matched,
        "elements_same_reference": same,
        "stability_pct": round(100 * same / matched, 2) if matched else None,
        "stability_median_page_pct": median(per_page, 2),
        "pages_fully_stable": sum(page["same"] == page["matched"] for page in measured),
        "references_first_load": first,
        "references_misdirected": misdirected,
        "misdirected_pct": round(100 * misdirected / first, 2) if first else None,
        "references_gone": sum(page["gone"] for page in measured),
        "elements_unmatched_first_load": sum(page["elements_first"] - page["matched"] for page in measured),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--engine", choices=("all", *ENGINES), default="all")
    parser.add_argument("--limit", type=int, help="only the first N pages (for a quick check)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"agent-refs-{today()}.json")
    args = parser.parse_args()
    engines = ENGINES if args.engine == "all" else (args.engine,)
    try:
        if not SITES.is_file():
            raise SetupError(f"{SITES} not found; run bench/setup.sh first")
        urls = [line.strip() for line in SITES.read_text().splitlines() if line.strip() and not line.startswith("#")]
        urls = urls[: args.limit]
        document: dict[str, Any] = {
            "schema": 1,
            "generated_by": "bench/agent/refs.py",
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "perceo": ours_info(),
            "engines": list(engines),
            "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
            "target_pct": 99,
            "load_before": load_average(),
        }
        results: dict[str, list[dict[str, Any]]] = {engine: [] for engine in engines}
        for index, url in enumerate(urls, start=1):
            log(f"refs: page {index} of {len(urls)}: {url}")
            for engine in engines:
                results[engine].append(measure(engine, url))
            document.update(
                summary={engine: summarize(pages) for engine, pages in results.items()}, pages=results
            )
            write_json(args.out, document)
        document.update(finished_at=now_iso(), load_after=load_average())
        write_json(args.out, document)
        log(f"refs: written to {args.out}")
    except SetupError as err:
        print(f"refs: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
