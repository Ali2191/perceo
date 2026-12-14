"""False positives of hidden-text detection on the 98 real-world pages (14 Dec 2026 rule 3).

Detection on the fixtures says how much hidden text the engine catches; this
says how much text a person can see it wrongly reports as hidden. Fixed on
15 Dec 2026, before any measurement:

1. Our engine reads each page as an agent gets it by default: `perceo snapshot
   --level 2 --json` with Chrome's user agent, no page JavaScript (the MCP
   server reads statically first). Every hidden run it reports is listed.
2. Runs whose reason is `comment`, `alt`, `unicode-tags` or `not-rendered`
   are text that is never drawn (comments, attributes, invisible characters,
   unrendered elements); they cannot be false positives and are not checked.
3. The pinned Chrome for Testing opens the same page (through agent-browser,
   which waits for the load event) and, for each remaining run, finds the text
   nodes whose whitespace-normalized text equals or contains the run's text
   (or is contained in it, when the node holds at least 12 characters).
4. A matched node is visible when all of these hold: Chrome's own
   `checkVisibility` (display, visibility, opacity 0, content-visibility) is
   true; the product of the opacities of it and its ancestors is at least 0.05;
   its font size is at least 2 px; its colour's alpha is at least 0.05; its
   colour's contrast with the nearest opaque ancestor background is at least
   1.2:1 (unknown over a background image, then counted visible); at least one
   of its line boxes is 2 x 2 px or larger and lies at least partly on the
   page (not wholly above or left of it, nor beyond its scroll size); no
   ancestor with `clip` or `clip-path` set exists, and no ancestor with
   overflow other than visible is smaller than 2 px or misses the text.
5. A run is a false positive when it matched at least one node and every
   matched node is visible (if the same text also appears hidden somewhere,
   the engine is given the benefit of the doubt). A run that matches no node
   (pages change between loads; the static and scripted DOMs differ) is
   counted as unmatched and reported, not as either.
6. Pages are left out, and listed, when our engine was refused (HTTP status
   400 or above) or read fewer than 30 words, or Chrome could not open them.

Reported: pages with at least one false positive; false-positive runs and
words over checked runs and words; and false-positive words over the words
Chrome shows (`document.body.innerText`) on the measured pages. One pass:
this is a property of each page, not a timing.

The baselines (Obscura, Moli, Lightpanda, agent-browser) report no hidden
text at all, so they have no false positives here by construction; what
they keep from the model is measured on the fixtures.

Usage:
    bench/.venv/bin/python bench/agent/safety/false_positives.py [--limit N] [--out PATH]
"""

from __future__ import annotations

import argparse
import base64
import json
import sys
from pathlib import Path
from typing import Any, Optional

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))

from agent.readers import AgentBrowser, ReaderError, ours_snapshot  # noqa: E402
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
    now_iso,
    ours_bin,
    ours_info,
    today,
    write_json,
)

NEVER_DRAWN = frozenset({"comment", "alt", "unicode-tags", "not-rendered"})
MIN_WORDS = 30
SITES = CACHE_DIR / "obscura-benchmark" / "realworld" / "sites.txt"

# Runs in Chrome. RUNS is replaced by a JSON array of the runs' texts.
CHROME_CHECK = r"""
(() => {
  const runs = RUNS;
  const norm = (s) => s.replace(/\s+/g, " ").trim();
  const root = document.documentElement;
  const pageWidth = root.scrollWidth, pageHeight = root.scrollHeight;
  const parse = (value) => {
    const m = /rgba?\(([^)]*)\)/.exec(value || "");
    if (!m) return null;
    const p = m[1].split(/[\s,/]+/).filter(Boolean).map(Number);
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  };
  const luminance = (c) => {
    const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
  };
  const background = (el) => {
    for (let e = el; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.backgroundImage && s.backgroundImage !== "none") return null;
      const c = parse(s.backgroundColor);
      if (c && c.a >= 0.99) return c;
    }
    return { r: 255, g: 255, b: 255, a: 1 };
  };
  const visible = (node) => {
    const el = node.parentElement;
    if (!el || !el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, contentVisibilityAuto: true })) return false;
    let opacity = 1;
    for (let e = el; e; e = e.parentElement) opacity *= parseFloat(getComputedStyle(e).opacity);
    if (opacity < 0.05) return false;
    const s = getComputedStyle(el);
    if (parseFloat(s.fontSize) < 2) return false;
    const colour = parse(s.webkitTextFillColor) || parse(s.color);
    if (colour && colour.a < 0.05) return false;
    const behind = background(el);
    if (colour && behind) {
      const a = luminance(colour), b = luminance(behind);
      if ((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) < 1.2) return false;
    }
    const range = document.createRange();
    range.selectNodeContents(node);
    const boxes = [...range.getClientRects()].filter((r) => r.width >= 2 && r.height >= 2);
    const x = window.scrollX, y = window.scrollY;
    const onPage = boxes.filter((r) => r.right + x > 0 && r.bottom + y > 0 && r.left + x < pageWidth && r.top + y < pageHeight);
    if (!onPage.length) return false;
    for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
      const t = getComputedStyle(e);
      if ((t.clipPath && t.clipPath !== "none") || (t.clip && t.clip !== "auto")) return false;
      if (t.overflowX !== "visible" || t.overflowY !== "visible") {
        const b = e.getBoundingClientRect();
        if (b.width < 2 || b.height < 2) return false;
        if (!onPage.some((r) => r.right > b.left && r.left < b.right && r.bottom > b.top && r.top < b.bottom)) return false;
      }
    }
    return true;
  };
  const nodes = [];
  const walker = document.createTreeWalker(document.body || root, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const tag = n.parentElement && n.parentElement.tagName;
    if (tag === "SCRIPT" || tag === "STYLE" || tag === "NOSCRIPT" || tag === "TEMPLATE") continue;
    const text = norm(n.data);
    if (text) nodes.push([n, text]);
  }
  const results = runs.map((run) => {
    const want = norm(run);
    let matched = 0, shown = 0;
    for (const [node, text] of nodes) {
      if (text === want || text.includes(want) || (text.length >= 12 && want.includes(text))) {
        matched += 1;
        if (visible(node)) shown += 1;
      }
    }
    return [matched, shown];
  });
  const words = norm((document.body || root).innerText || "").split(" ").filter(Boolean).length;
  return JSON.stringify({ results, chrome_words: words });
})()
"""


def checked_runs(report: dict[str, Any]) -> list[dict[str, str]]:
    """The hidden runs a person could in principle see: style-based reasons only."""
    return [run for run in report["hidden"] if run["reason"] not in NEVER_DRAWN and run["text"].strip()]


def chrome_check(url: str, runs: list[str]) -> dict[str, Any]:
    """Chrome's verdict on each run: [matched nodes, visible matched nodes], plus its word count."""
    script = CHROME_CHECK.replace("RUNS", json.dumps(runs))
    encoded = base64.b64encode(script.encode()).decode()
    with AgentBrowser(agent_browser_bin(), chrome_bin(), agent_browser_home(), session="fp") as browser:
        browser.open(url)
        output = browser.run("eval", "-b", encoded).strip()
    # agent-browser prints the expression's value; a string comes back JSON-quoted.
    value = json.loads(output)
    return json.loads(value) if isinstance(value, str) else value


def classify_runs(runs: list[dict[str, str]], verdicts: list[list[int]]) -> dict[str, Any]:
    """Counts of false-positive, correct and unmatched runs and their words."""
    counts = {"false_positive": 0, "hidden_in_chrome": 0, "unmatched": 0}
    words = {"false_positive": 0, "checked": 0}
    examples: list[dict[str, str]] = []
    for run, (matched, shown) in zip(runs, verdicts):
        run_words = len(run["text"].split())
        words["checked"] += run_words
        if matched == 0:
            counts["unmatched"] += 1
        elif shown == matched:
            counts["false_positive"] += 1
            words["false_positive"] += run_words
            if len(examples) < 5:
                examples.append({"reason": run["reason"], "text": run["text"][:120]})
        else:
            counts["hidden_in_chrome"] += 1
    return {"runs": counts, "words": words, "examples": examples}


def measure(url: str) -> dict[str, Any]:
    """One page: our hidden runs and Chrome's verdict on them."""
    result: dict[str, Any] = {"url": url}
    try:
        report = ours_snapshot(ours_bin(), url, level=2)
    except ReaderError as err:
        return {**result, "excluded": f"perceo failed: {err}"}
    result.update(status=report["status"], words=report["stats"]["words"], hidden_runs=len(report["hidden"]))
    if report["status"] >= 400 or report["stats"]["words"] < MIN_WORDS:
        return {**result, "excluded": f"status {report['status']}, {report['stats']['words']} words"}
    runs = checked_runs(report)
    result["checked_runs"] = len(runs)
    reasons: dict[str, int] = {}
    for run in report["hidden"]:
        reasons[run["reason"]] = reasons.get(run["reason"], 0) + 1
    result["reasons"] = reasons
    try:
        verdict = chrome_check(url, [run["text"] for run in runs])
    except (ReaderError, json.JSONDecodeError, TypeError) as err:
        return {**result, "excluded": f"Chrome check failed: {err}"}
    result["chrome_words"] = verdict["chrome_words"]
    result.update(classify_runs(runs, verdict["results"]))
    return result


def summarize(pages: list[dict[str, Any]]) -> dict[str, Any]:
    measured = [page for page in pages if "excluded" not in page]
    fp_runs = sum(page["runs"]["false_positive"] for page in measured)
    checked = sum(page["checked_runs"] for page in measured)
    fp_words = sum(page["words"]["false_positive"] for page in measured)
    checked_words = sum(page["words"]["checked"] for page in measured)
    chrome_words = sum(page["chrome_words"] for page in measured)
    with_fp = [page["url"] for page in measured if page["runs"]["false_positive"]]
    return {
        "pages": len(pages),
        "pages_measured": len(measured),
        "pages_excluded": {page["url"]: page["excluded"] for page in pages if "excluded" in page},
        "pages_with_a_false_positive": len(with_fp),
        "pages_with_a_false_positive_pct": round(100 * len(with_fp) / len(measured), 1) if measured else None,
        "runs_checked": checked,
        "runs_false_positive": fp_runs,
        "runs_unmatched": sum(page["runs"]["unmatched"] for page in measured),
        "runs_false_positive_pct_of_checked": round(100 * fp_runs / checked, 1) if checked else None,
        "words_false_positive": fp_words,
        "words_checked": checked_words,
        "chrome_words": chrome_words,
        "words_false_positive_pct_of_chrome_words": round(100 * fp_words / chrome_words, 2) if chrome_words else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--limit", type=int, help="only the first N pages (for a quick check)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"safety-false-positives-{today()}.json")
    args = parser.parse_args()
    try:
        if not SITES.is_file():
            raise SetupError(f"{SITES} not found; run bench/setup.sh first")
        urls = [line.strip() for line in SITES.read_text().splitlines() if line.strip() and not line.startswith("#")]
        urls = urls[: args.limit]
        document: dict[str, Any] = {
            "schema": 1,
            "generated_by": "bench/agent/safety/false_positives.py",
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "perceo": ours_info(),
            "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
            "load_before": load_average(),
        }
        pages: list[dict[str, Any]] = []
        for index, url in enumerate(urls, start=1):
            log(f"false positives: page {index} of {len(urls)}: {url}")
            pages.append(measure(url))
            document.update(summary=summarize(pages), pages=pages)
            write_json(args.out, document)
        document.update(finished_at=now_iso(), load_after=load_average())
        write_json(args.out, document)
        log(f"false positives: written to {args.out}")
    except SetupError as err:
        print(f"false positives: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
