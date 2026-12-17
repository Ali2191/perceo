"""Tokens track: how many tokens does a page cost an agent, and is the answer in them?

Two engines can be measured, on the same pages in the same run.

Obscura: for each of the 30 pages in corpus.json a fresh `obscura mcp` session
navigates to the page once and four agent-facing readings are taken from it:

    snapshot_default   browser_snapshot as an agent gets it by default: URL,
                       title, element refs and visible text under a shared
                       budget of 4000 characters (the rest is cut off with a
                       "truncated, N more chars" note)
    snapshot_full      browser_snapshot with max_chars raised so nothing is cut
    markdown_default   browser_markdown, default 4000-character cut
    markdown_full      browser_markdown with max_chars raised

The two settings matter together: the default is cheap but drops most of a long
page, the full reading has the content but costs what the page costs.

Ours: a fresh `perceo snapshot --json --all-levels` process per reading
of a page, sending Chrome's user agent as Obscura does, giving:

    ours_l0              header + L0: regions and what they hold
    ours_l1              header + L0 + L1: interactive elements with references
                         (links de-duplicated and capped at 20 per region)
    ours_l2              header + L2: the readable text, navigation collapsed
    ours_l2_expanded     the same with navigation printed: the difference in
                         answers is what collapsing navigation costs
    ours_l1_and_l2       L1 and L2 together with the header counted once: the
                         like-for-like of Obscura's full snapshot, which is also
                         element references plus text
    ours_l2_budget_1500  L2 with `--budget 1500` (a second process)

and, per question, the reading the tokens target is judged on:

    ours_l0_plus_find    the L0 overview plus `perceo find <url> "<question>"`
                         (a third process answers the page's three questions).
                         The query is the question exactly as written in
                         corpus.json; the answer strings are never given to
                         the engine. Tokens are those of both texts together.
                         Since 17 Dec 2026 `perceo find`, like the MCP server,
                         reads a page again with its scripts when a question
                         matches nothing on it (RESULTS.md 15.2). Answers are
                         therefore counted twice: as printed, and with the text
                         of every such second reading left out.

Baselines (14 Dec 2026 rules), each as it ships, with its own defaults:

    moli_markdown, moli_semantic_tree_text   `moli fetch --dump ...` (Moli v1.1.25)
    lightpanda_markdown                      `lightpanda fetch --dump markdown`
    agent_browser_snapshot                   Vercel's agent-browser: `open`, then
    agent_browser_snapshot_interactive       `snapshot` and `snapshot -i`, on the
                                             pinned Chrome for Testing

`--corpus holdout` reads the hold-out set (bench/agent/holdout/README.md)
instead of corpus.json; the file must match its committed sha256. Answers
present are reported for each set separately, never pooled.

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
    bench/.venv/bin/python bench/agent/tokens/run.py [--runs 5] [--limit N] [--engine all|ours,obscura,...]
"""

from __future__ import annotations

import argparse
import functools
import hashlib
import html
import json
import os
import re
import signal
import statistics
import subprocess
import sys
from pathlib import Path
from typing import Any, Optional, Sequence

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))

from agent.readers import (  # noqa: E402
    OURS_USER_AGENT,
    AgentBrowser,
    ObscuraMcp,
    OursFind,
    ReaderError,
    lightpanda_fetch,
    moli_fetch,
    ours_find,
    ours_snapshot,
    use_javascript,
)
from harness.netcheck import NetworkDown, online, wait_until_online  # noqa: E402
from harness.common import (  # noqa: E402
    CACHE_DIR,
    RESULTS_DIR,
    SetupError,
    agent_browser_bin,
    agent_browser_home,
    chrome_bin,
    lightpanda_bin,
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
OURS_READINGS = ("ours_l0", "ours_l1", "ours_l2", "ours_l2_expanded", "ours_l1_and_l2", "ours_l2_budget_1500")
OURS_BUDGET = 1500
PER_QUESTION = "ours_l0_plus_find"
PER_QUESTION_TARGET_TOKENS = 1500
HEADER_LINES = 3  # map, title, trust: the same on every level of one page
# The 14 Dec 2026 baselines: each engine's readings, as the tool ships them.
BASELINE_READINGS: dict[str, tuple[str, ...]] = {
    "moli": ("moli_markdown", "moli_semantic_tree_text"),
    "lightpanda": ("lightpanda_markdown",),
    "agent_browser": ("agent_browser_snapshot", "agent_browser_snapshot_interactive"),
}
ENGINES = ("obscura", "ours", *BASELINE_READINGS)
HOLDOUT_FILE = HERE.parent / "holdout" / "corpus.json"  # committed after its first run (15 Dec 2026)
HOLDOUT2_FILE = HERE.parent / "holdout" / "corpus2.json"  # committed after its one run (16 Dec 2026)
HOLDOUT3_FILE = HERE.parent / "holdout" / "corpus3.json"  # committed before any tuning (17 Dec 2026)
HOLDOUT_README = HERE.parent / "holdout" / "README.md"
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


def join_levels(level1: str, level2: str) -> str:
    """L1 followed by L2, with the header both start with kept once."""
    return level1 + "".join(level2.splitlines(keepends=True)[HEADER_LINES:])


def read_page_ours(
    url: str, questions: Sequence[str]
) -> tuple[dict[str, Optional[str]], dict[str, Any], Optional[list[OursFind]]]:
    """Our engine's readings of `url` (three cold processes), what the first load cost, and
    what `find` gave each question (None if that process failed)."""
    readings: dict[str, Optional[str]] = dict.fromkeys(OURS_READINGS)
    cost: dict[str, Any] = {}
    finds: Optional[list[OursFind]] = None
    try:
        report = ours_snapshot(ours_bin(), url, level=2, all_levels=True)
        levels = report["levels"]
        readings.update(
            ours_l0=levels["0"],
            ours_l1=levels["1"],
            ours_l2=levels["2"],
            ours_l2_expanded=levels["2_expanded"],
            ours_l1_and_l2=join_levels(levels["1"], levels["2"]),
        )
        cost = {
            "status": report["status"],
            "bytes": report["transfer"]["bytes_total"],
            "ms": report["total_ms"],
            "l2_estimated_tokens": report["stats"]["estimated_tokens"],
            "hidden_runs": report["stats"]["hidden_runs"],
        }
        readings["ours_l2_budget_1500"] = ours_snapshot(ours_bin(), url, level=2, budget=OURS_BUDGET)["text"]
        finds = ours_find(ours_bin(), url, questions)
    except ReaderError as err:
        log(f"tokens: perceo failed on {url}: {err}")
    return readings, cost, finds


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


def read_page_baseline(engine: str, url: str) -> dict[str, Optional[str]]:
    """One baseline engine's readings of `url`, each from a fresh process or session.
    A failed reading is None."""
    readings: dict[str, Optional[str]] = dict.fromkeys(BASELINE_READINGS[engine])
    try:
        if engine == "moli":
            for name, dump in (("moli_markdown", "markdown"), ("moli_semantic_tree_text", "semantic_tree_text")):
                try:
                    readings[name] = moli_fetch(moli_bin(), url, dump)
                except ReaderError as err:
                    log(f"tokens: {name} failed on {url}: {err}")
        elif engine == "lightpanda":
            readings["lightpanda_markdown"] = lightpanda_fetch(lightpanda_bin(), url)
        elif engine == "agent_browser":
            with AgentBrowser(agent_browser_bin(), chrome_bin(), agent_browser_home()) as browser:
                browser.open(url)
                readings["agent_browser_snapshot"] = browser.snapshot()
                readings["agent_browser_snapshot_interactive"] = browser.snapshot(interactive=True)
        else:
            raise ValueError(f"not a baseline engine: {engine}")
    except ReaderError as err:
        log(f"tokens: {engine} failed on {url}: {err}")
    return readings


def tool_definition_tokens() -> dict[str, Any]:
    """Tokens of the MCP tool list: the fixed cost of having the server connected."""
    with ObscuraMcp(obscura_bin("no-render")) as mcp:
        tools = mcp.tool_definitions()
    return {"tools": len(tools), "tokens": count_tokens(json.dumps(tools, separators=(",", ":")))}


def reading_names(engines: Sequence[str]) -> list[str]:
    """The readings taken for these engines, in report order."""
    names: list[str] = []
    if "obscura" in engines:
        names += list(READINGS)
    if "ours" in engines:
        names += list(OURS_READINGS)
    for engine, readings in BASELINE_READINGS.items():
        if engine in engines:
            names += list(readings)
    return names


def measure_page(page: dict[str, Any], runs: int, engines: Sequence[str] = ("obscura",)) -> dict[str, Any]:
    """Reference rendering, question validity and `runs` readings of one page."""
    dom = chrome_reference(page["url"])
    if dom is None and not online():
        wait_until_online()
        dom = chrome_reference(page["url"])
    reference_text = dom_text(dom) if dom else ""
    squashed_reference = squash(reference_text)
    valid = [answer_present(question["a"], squashed_reference) for question in page["questions"]]

    names = reading_names(engines)
    samples: dict[str, list[dict[str, Any]]] = {name: [] for name in names}
    ours_costs: list[dict[str, Any]] = []
    questions = [question["q"] for question in page["questions"]]
    # Per run: for each question, the tokens of L0 + find and whether the answer is in them.
    per_question_runs: list[list[dict[str, Any]]] = []
    for _ in range(runs):
        readings: dict[str, Optional[str]] = {}
        if "obscura" in engines:
            obscura = read_page(page["url"])
            if not any(obscura.values()) and not online():
                # Nothing could be read because the network is down: wait and read again.
                wait_until_online()
                obscura = read_page(page["url"])
            readings.update(obscura)
        if "ours" in engines:
            ours, cost, finds = read_page_ours(page["url"], questions)
            if (not any(ours.values()) or finds is None) and not online():
                wait_until_online()
                ours, cost, finds = read_page_ours(page["url"], questions)
            readings.update(ours)
            overview = ours["ours_l0"]
            if overview is not None and finds is not None:
                per_question_runs.append(
                    [
                        {
                            "tokens": count_tokens(overview) + count_tokens(found.text),
                            "find_tokens": count_tokens(found.text),
                            "answer": answer_present(question["a"], squash(overview + "\n" + found.text)),
                            "answer_static": answer_present(
                                question["a"], squash(overview if found.with_scripts else overview + "\n" + found.text)
                            ),
                            "with_scripts": found.with_scripts,
                        }
                        for question, found in zip(page["questions"], finds)
                    ]
                )
            if cost:
                cost["l2_tokens"] = count_tokens(ours["ours_l2"] or "")
                ours_costs.append(cost)
        for engine in BASELINE_READINGS:
            if engine not in engines:
                continue
            baseline = read_page_baseline(engine, page["url"])
            if not any(baseline.values()) and not online():
                wait_until_online()
                baseline = read_page_baseline(engine, page["url"])
            readings.update(baseline)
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

    readings_summary = {}
    for name, runs_of_reading in samples.items():
        ok = [sample for sample in runs_of_reading if sample["ok"]]
        readings_summary[name] = {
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
    result = {
        "id": page["id"],
        "url": page["url"],
        "category": page["category"],
        "reference_ok": dom is not None,
        "reference_dom_tokens": count_tokens(dom) if dom else None,
        "reference_text_tokens": count_tokens(reference_text) if dom else None,
        "questions_valid": valid,
        "readings": readings_summary,
    }
    if "ours" in engines:
        result[PER_QUESTION] = {
            "ok_runs": len(per_question_runs),
            "questions": [
                {
                    "tokens": median((run[index]["tokens"] for run in per_question_runs), 0),
                    "find_tokens": median((run[index]["find_tokens"] for run in per_question_runs), 0),
                    # Answerable if the answer was there in a majority of the runs.
                    "answer": sum(run[index]["answer"] for run in per_question_runs) * 2 > len(per_question_runs),
                    # The same without the text of second readings, made with scripts.
                    "answer_static": sum(run[index]["answer_static"] for run in per_question_runs) * 2
                    > len(per_question_runs),
                    "runs_with_scripts": sum(run[index]["with_scripts"] for run in per_question_runs),
                    "tokens_per_run": [run[index]["tokens"] for run in per_question_runs],
                }
                for index in range(len(page["questions"]))
            ]
            if per_question_runs
            else [],
        }
        result["ours_load"] = {
            "loads": len(ours_costs),
            "status": median((cost["status"] for cost in ours_costs), 0),
            "bytes": median((cost["bytes"] for cost in ours_costs), 0),
            "ms": median(cost["ms"] for cost in ours_costs),
            "hidden_runs": median((cost["hidden_runs"] for cost in ours_costs), 0),
            # How far the engine's own token estimate (used for --budget) is from cl100k.
            "l2_estimate_over_actual": median(
                (cost["l2_estimated_tokens"] / cost["l2_tokens"] for cost in ours_costs if cost["l2_tokens"]), 3
            ),
        }
    return result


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
    for name in pages[0]["readings"] if pages else ():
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
            "tokens_p95": p95(tokens, 0),
            "tokens_mean": round(statistics.fmean(tokens), 0) if tokens else None,
            "tokens_min": min(tokens, default=None),
            "tokens_max": max(tokens, default=None),
            "tokens_total": sum(tokens),
            "answers_present": answerable,
            "answers_asked": asked,
            "answers_present_pct": round(100 * answerable / asked, 1) if asked else None,
        }
    if any(PER_QUESTION in page for page in pages):
        # Over valid questions; a question on a page that could not be read counts as not answered.
        asked = answered = answered_static = second_readings = 0
        tokens = []
        for page in pages:
            measured = page.get(PER_QUESTION, {}).get("questions", [])
            for index, is_valid in enumerate(page["questions_valid"]):
                if not is_valid:
                    continue
                asked += 1
                if index < len(measured):
                    answered += bool(measured[index]["answer"])
                    answered_static += bool(measured[index]["answer_static"])
                    second_readings += bool(measured[index]["runs_with_scripts"])
                    tokens.append(measured[index]["tokens"])
        summary[PER_QUESTION] = {
            "questions_asked": asked,
            "questions_read": len(tokens),
            "answers_present": answered,
            "answers_present_pct": round(100 * answered / asked, 1) if asked else None,
            # Every answer that came from a second reading, with scripts, counted as missed.
            "answers_present_static": answered_static,
            "answers_present_static_pct": round(100 * answered_static / asked, 1) if asked else None,
            "questions_read_with_scripts": second_readings,
            "tokens_median": median(tokens, 0),
            "tokens_p95": p95(tokens, 0),
            "tokens_mean": round(statistics.fmean(tokens), 0) if tokens else None,
            "tokens_min": min(tokens, default=None),
            "tokens_max": max(tokens, default=None),
            "target_tokens": PER_QUESTION_TARGET_TOKENS,
            "questions_within_target_tokens": sum(1 for count in tokens if count <= PER_QUESTION_TARGET_TOKENS),
        }
    with_load = [page["ours_load"] for page in pages if page.get("ours_load", {}).get("loads")]
    if with_load:
        megabyte = 2**20
        summary["ours_load"] = {
            "pages_loaded": len(with_load),
            "bytes_per_page_median_mb": round(statistics.median(load["bytes"] for load in with_load) / megabyte, 3),
            "bytes_per_page_mean_mb": round(statistics.fmean(load["bytes"] for load in with_load) / megabyte, 3),
            "ms_per_page_median": median(load["ms"] for load in with_load),
            "l2_estimate_over_actual_median": median((load["l2_estimate_over_actual"] for load in with_load), 3),
            "l2_estimate_over_actual_range": [
                min(load["l2_estimate_over_actual"] for load in with_load),
                max(load["l2_estimate_over_actual"] for load in with_load),
            ],
        }
    return summary


def holdout_hash(name: str = "holdout") -> str:
    """A hold-out file's sha256 as committed in bench/agent/holdout/README.md."""
    label = "corpus.json" if name == "holdout" else f"{name}/corpus.json"
    pattern = rf"^([0-9a-f]{{64}})  {re.escape(label)}$"
    found = re.findall(pattern, HOLDOUT_README.read_text(), flags=re.MULTILINE)
    if len(found) != 1:
        raise SetupError(f"{HOLDOUT_README} must hold exactly one sha256 line for {label}")
    return found[0]


def engine_list(text: str) -> tuple[str, ...]:
    """`--engine`: "all", or engine names separated by commas, in ENGINES' order."""
    if text == "all":
        return ENGINES
    names = set(text.split(","))
    if unknown := names - set(ENGINES):
        raise argparse.ArgumentTypeError(f"unknown engine {sorted(unknown)}; choose from {', '.join(ENGINES)}")
    return tuple(engine for engine in ENGINES if engine in names)


def load_corpus(name: str) -> tuple[list[dict[str, Any]], str]:
    """The pages of the in-sample or hold-out corpus and the file's sha256. The hold-out file
    must match the hash committed before its first run."""
    path = {"holdout": HOLDOUT_FILE, "holdout2": HOLDOUT2_FILE, "holdout3": HOLDOUT3_FILE}.get(
        name, HERE / "corpus.json"
    )
    if not path.is_file():
        raise SetupError(f"{path} not found (the hold-out file is kept outside the repository)")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if name != "in-sample" and digest != holdout_hash(name):
        raise SetupError(f"{path} has sha256 {digest}, not the committed {holdout_hash(name)}: refusing to run")
    return read_json(path)["pages"], digest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="readings per page (default 5)")
    parser.add_argument("--limit", type=int, help="only the first N pages (for a quick check)")
    parser.add_argument(
        "--engine", type=engine_list, default=ENGINES, help=f"all (default), or a comma list of {', '.join(ENGINES)}"
    )
    parser.add_argument("--out", type=Path, help="results file (default: results/agent-tokens[-holdout]-<date>.json)")
    parser.add_argument(
        "--corpus", choices=("in-sample", "holdout", "holdout2", "holdout3"), default="in-sample", help="which question set to read"
    )
    parser.add_argument("--ours-javascript", action="store_true", help="run our engine with --javascript")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")
    if args.ours_javascript:
        use_javascript()

    engines = args.engine
    if args.out is None:
        suffix = "" if args.corpus == "in-sample" else f"-{args.corpus}"
        args.out = RESULTS_DIR / f"agent-tokens{suffix}-{today()}.json"
    try:
        corpus, corpus_sha256 = load_corpus(args.corpus)
        corpus = corpus[: args.limit]
        document: dict[str, Any] = {
            "schema": 5,
            "generated_by": "bench/agent/tokens/run.py",
            "engines": list(engines),
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
            "encoding": "cl100k_base",
            "tiktoken": tiktoken.__version__,
            "runs_per_page": args.runs,
            "corpus": {"name": args.corpus, "sha256": corpus_sha256, "pages": len(corpus)},
            "load_before": load_average(),
        }
        if "obscura" in engines:
            document["mcp_tool_definitions"] = tool_definition_tokens()
        if "ours" in engines:
            document["perceo"] = ours_info()
            document["perceo"]["user_agent"] = OURS_USER_AGENT
            document["perceo"]["javascript"] = args.ours_javascript
        pages = []
        for index, page in enumerate(corpus, start=1):
            log(f"tokens: page {index} of {len(corpus)}: {page['id']}")
            pages.append(measure_page(page, args.runs, engines))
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
