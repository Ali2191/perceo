"""Tokens track: how many tokens does a page cost an agent, and is the answer in them?

For each of the 30 pages in corpus.json a fresh `obscura mcp` session navigates
to the page once and four agent-facing readings are taken from it:

    snapshot_default   browser_snapshot as an agent gets it by default: URL,
                       title, element refs and visible text under a shared
                       budget of 4000 characters (the rest is cut off with a
                       "truncated, N more chars" note)
    snapshot_full      browser_snapshot with max_chars raised so nothing is cut
    markdown_default   browser_markdown, default 4000-character cut
    markdown_full      browser_markdown with max_chars raised

The two settings matter together: the default is cheap but drops most of a long
page, the full reading has the content but costs what the page costs.

Each reading is counted with tiktoken's cl100k_base encoding. Every page has 3
questions with short known answers; a question counts as answerable from a
reading when the answer string is present in it (case and whitespace ignored).
That is a necessary condition for a model to answer correctly, not proof that
it would: model-graded accuracy needs an LLM API and is not part of this run.

The reference for "is the question still valid today" is headless Chrome: its
serialized DOM with tags stripped. A question whose answer is not in that text
is reported as invalid and left out of the rates. The reference also gives two
upper bounds an agent might pay without a snapshot format: the raw DOM and the
DOM's text.

Each page is read `--runs` times (default 5); token counts are medians. When a
read fails and the network turns out to be down, the run waits and reads again.

Usage:
    bench/.venv/bin/python bench/agent/tokens/run.py [--runs 5] [--limit N]
"""

from __future__ import annotations

import argparse
import functools
import html
import json
import os
import re
import signal
import statistics
import subprocess
import sys
from pathlib import Path
from typing import Any, Optional

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))

from agent.readers import ObscuraMcp, ReaderError  # noqa: E402
from harness.netcheck import NetworkDown, online, wait_until_online  # noqa: E402
from harness.common import (  # noqa: E402
    CACHE_DIR,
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

# tiktoken downloads the encoding once; keep it with the other benchmark downloads.
os.environ.setdefault("TIKTOKEN_CACHE_DIR", str(CACHE_DIR / "tiktoken"))
import tiktoken  # noqa: E402

UNLIMITED_CHARS = 100_000_000
# reading name -> (MCP tool, arguments)
READINGS: dict[str, tuple[str, dict[str, Any]]] = {
    "snapshot_default": ("browser_snapshot", {}),
    "snapshot_full": ("browser_snapshot", {"max_chars": UNLIMITED_CHARS}),
    "markdown_default": ("browser_markdown", {}),
    "markdown_full": ("browser_markdown", {"max_chars": UNLIMITED_CHARS}),
}
REFERENCE_TIMEOUT_S = 60


@functools.cache
def _encoding() -> "tiktoken.Encoding":
    """cl100k_base, loaded on first use (tiktoken downloads it once, then caches it)."""
    return tiktoken.get_encoding("cl100k_base")


def count_tokens(text: str) -> int:
    """cl100k_base tokens in `text` (special-token strings are counted as plain text)."""
    return len(_encoding().encode(text, disallowed_special=()))


def squash(text: str) -> str:
    """Lower-case with all whitespace removed, for answer matching."""
    return re.sub(r"\s+", "", text).lower()


def answer_present(answers: list[str], squashed_text: str) -> bool:
    """True when any accepted answer occurs in the (already squashed) text."""
    return any(squash(answer) in squashed_text for answer in answers)


def dom_text(dom: str) -> str:
    """Text of a serialized DOM: scripts, styles, comments and tags removed."""
    dom = re.sub(r"(?is)<(script|style|noscript|template)\b.*?</\1>", " ", dom)
    dom = re.sub(r"(?s)<!--.*?-->", " ", dom)
    dom = re.sub(r"(?s)<[^>]+>", " ", dom)
    return re.sub(r"\s+", " ", html.unescape(dom)).strip()


def chrome_reference(url: str) -> Optional[str]:
    """Headless Chrome's serialized DOM for `url`; None if Chrome fails or times out."""
    command = [
        str(chrome_bin()),
        "--headless",
        "--no-sandbox",
        "--disable-gpu",
        "--disable-background-networking",
        "--disable-component-update",
        "--no-first-run",
        "--virtual-time-budget=4000",
        "--dump-dom",
        url,
    ]
    process = subprocess.Popen(
        command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, start_new_session=True
    )
    try:
        stdout, _ = process.communicate(timeout=REFERENCE_TIMEOUT_S)
    except subprocess.TimeoutExpired:
        stdout = b""
    finally:
        try:
            os.killpg(process.pid, signal.SIGKILL)  # no helper process outlives the read
        except (ProcessLookupError, PermissionError):
            pass
        process.wait()
    dom = stdout.decode("utf-8", errors="replace")
    return dom if process.returncode == 0 and len(dom) >= 512 else None


def read_page(url: str) -> dict[str, Optional[str]]:
    """One fresh MCP session: navigate once, take every reading. A failed reading is None."""
    readings: dict[str, Optional[str]] = dict.fromkeys(READINGS)
    try:
        with ObscuraMcp(obscura_bin("no-render")) as mcp:
            mcp.call_tool("browser_navigate", {"url": url})
            for name, (tool, arguments) in READINGS.items():
                try:
                    readings[name] = mcp.call_tool(tool, arguments)
                except ReaderError as err:
                    log(f"tokens: {tool} failed on {url}: {err}")
    except ReaderError as err:
        log(f"tokens: navigation failed on {url}: {err}")
    return readings


def tool_definition_tokens() -> dict[str, Any]:
    """Tokens of the MCP tool list: the fixed cost of having the server connected."""
    with ObscuraMcp(obscura_bin("no-render")) as mcp:
        tools = mcp.tool_definitions()
    return {"tools": len(tools), "tokens": count_tokens(json.dumps(tools, separators=(",", ":")))}


def measure_page(page: dict[str, Any], runs: int) -> dict[str, Any]:
    """Reference rendering, question validity and `runs` readings of one page."""
    dom = chrome_reference(page["url"])
    if dom is None and not online():
        wait_until_online()
        dom = chrome_reference(page["url"])
    reference_text = dom_text(dom) if dom else ""
    squashed_reference = squash(reference_text)
    valid = [answer_present(question["a"], squashed_reference) for question in page["questions"]]

    samples: dict[str, list[dict[str, Any]]] = {name: [] for name in READINGS}
    for _ in range(runs):
        readings = read_page(page["url"])
        if not any(readings.values()) and not online():
            # Nothing could be read because the network is down: wait and read again.
            wait_until_online()
            readings = read_page(page["url"])
        for name, text in readings.items():
            if text is None:
                samples[name].append({"ok": False})
                continue
            squashed = squash(text)
            samples[name].append(
                {
                    "ok": True,
                    "tokens": count_tokens(text),
                    "chars": len(text),
                    "answers": [answer_present(question["a"], squashed) for question in page["questions"]],
                }
            )

    readings = {}
    for name, runs_of_reading in samples.items():
        ok = [sample for sample in runs_of_reading if sample["ok"]]
        readings[name] = {
            "ok_runs": len(ok),
            "tokens": median((sample["tokens"] for sample in ok), 0),
            "chars": median((sample["chars"] for sample in ok), 0),
            # A question is answerable from this reading if it was in a majority of the runs.
            "answers": [
                sum(sample["answers"][index] for sample in ok) * 2 > len(ok) if ok else False
                for index in range(len(page["questions"]))
            ],
            "tokens_per_run": [sample.get("tokens") for sample in runs_of_reading],
        }
    return {
        "id": page["id"],
        "url": page["url"],
        "category": page["category"],
        "reference_ok": dom is not None,
        "reference_dom_tokens": count_tokens(dom) if dom else None,
        "reference_text_tokens": count_tokens(reference_text) if dom else None,
        "questions_valid": valid,
        "readings": readings,
    }


def summarize(pages: list[dict[str, Any]]) -> dict[str, Any]:
    """Per-reading token statistics and answer-presence rates over valid questions."""
    summary: dict[str, Any] = {
        "pages": len(pages),
        "pages_with_reference": sum(page["reference_ok"] for page in pages),
        "questions": sum(len(page["questions_valid"]) for page in pages),
        "questions_valid": sum(sum(page["questions_valid"]) for page in pages),
        "reference": {
            "dom_tokens_median": median((page["reference_dom_tokens"] for page in pages), 0),
            "text_tokens_median": median((page["reference_text_tokens"] for page in pages), 0),
        },
        "readings": {},
    }
    for name in READINGS:
        read = [page for page in pages if page["readings"][name]["ok_runs"]]
        tokens = [page["readings"][name]["tokens"] for page in read]
        answerable = asked = 0
        for page in pages:
            for index, is_valid in enumerate(page["questions_valid"]):
                if is_valid:
                    asked += 1
                    answerable += bool(page["readings"][name]["answers"][index])
        summary["readings"][name] = {
            "pages_read": len(read),
            "tokens_median": median(tokens, 0),
            "tokens_mean": round(statistics.fmean(tokens), 0) if tokens else None,
            "tokens_min": min(tokens, default=None),
            "tokens_max": max(tokens, default=None),
            "tokens_total": sum(tokens),
            "answers_present": answerable,
            "answers_asked": asked,
            "answers_present_pct": round(100 * answerable / asked, 1) if asked else None,
        }
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="readings per page (default 5)")
    parser.add_argument("--limit", type=int, help="only the first N pages (for a quick check)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"agent-tokens-{today()}.json")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")

    corpus = read_json(HERE / "corpus.json")["pages"][: args.limit]
    try:
        document: dict[str, Any] = {
            "schema": 1,
            "generated_by": "bench/agent/tokens/run.py",
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
            "encoding": "cl100k_base",
            "tiktoken": tiktoken.__version__,
            "runs_per_page": args.runs,
            "load_before": load_average(),
            "mcp_tool_definitions": tool_definition_tokens(),
        }
        pages = []
        for index, page in enumerate(corpus, start=1):
            log(f"tokens: page {index} of {len(corpus)}: {page['id']}")
            pages.append(measure_page(page, args.runs))
            document.update(summary=summarize(pages), pages=pages)
            write_json(args.out, document)
        document.update(finished_at=now_iso(), load_after=load_average())
        write_json(args.out, document)
        log(f"tokens: written to {args.out}")
    except (SetupError, NetworkDown) as err:
        print(f"tokens: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
