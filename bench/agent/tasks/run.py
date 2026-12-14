"""Scripted agent tasks through each engine's MCP server: success, tokens and time.

No model is involved (no LLM key, no model-graded checks). Each engine runs
the same fixed policy, built from its own tools, for each task in tasks.json:

    answer  ours:     open (level 0), find the question; if the answer is not
                      there, find the keywords
            Obscura:  browser_navigate, browser_snapshot; if the answer is not
                      there, browser_search the keywords
    follow  ours:     open at level 1; the link whose label matches (else a
                      level 1 snapshot without budget); click it
            Obscura:  browser_navigate, browser_snapshot (else without a
                      character cut); browser_click; browser_snapshot
    form    ours:     open at level 1; fill each field found by label (true
                      for check boxes and radios); click the submit button; if
                      the expected values are not all in the answer, a level 2
                      snapshot
            Obscura:  the same with browser_fill (browser_click for check boxes
                      and radios), browser_click and browser_snapshot, then
                      browser_markdown

Obscura forgets its references after an action and answers "unknown ref ...;
call browser_snapshot first": its policy then takes a snapshot and retries
once, as an agent told so would (added 15 Dec 2026 after the first smoke run,
where one Obscura form task failed on it; the only change made after a run,
and it can only help Obscura).

Labels are matched as the engine prints them: the first quoted string of an
element's line (case, spaces and a final colon ignored), or for Obscura also
the `name` attribute it prints.

A task succeeds when every expected string (any one of them for answer tasks)
is in what the tools returned: for forms, only what came back after the
submit click, so values echoed while filling do not count. Tokens are those
of everything the tools returned (cl100k_base); the tool definitions are
counted once per engine, apart. Time is wall time.

Cold: a new server process for each task (its start-up counted). Warm: one
server for every task of the pass. `--runs` passes of each; medians and p95.

Usage:
    bench/.venv/bin/python bench/agent/tasks/run.py [--runs 5] [--engine all|ours|obscura]
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
from pathlib import Path
from typing import Any, Callable, Optional, Protocol

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))

from agent.mcp_client import McpClient, McpError  # noqa: E402
from agent.readers import OURS_USER_AGENT, ObscuraMcp, ReaderError  # noqa: E402
from agent.refs import OBSCURA_REF, Pairs, marked_pairs, ours_pairs  # noqa: E402
from agent.tokens.run import count_tokens, squash  # noqa: E402
from harness.common import (  # noqa: E402
    RESULTS_DIR,
    SetupError,
    load_average,
    load_versions,
    log,
    machine_info,
    median,
    now_iso,
    obscura_bin,
    ours_bin,
    ours_info,
    p95,
    read_json,
    today,
    write_json,
)

ENGINES = ("ours", "obscura")
UNLIMITED = 100_000_000
QUOTED = re.compile(r'"([^"]*)"')
NAME_ATTRIBUTE = re.compile(r'\bname="([^"]*)"')


class TaskFailed(RuntimeError):
    """The policy could not go on (no element with that label, a tool error)."""


def label(text: str) -> str:
    return " ".join(text.split()).lower().rstrip(":").strip()


def find_ref(pairs: Pairs, labels: list[str], want: Callable[[str], bool]) -> Optional[str]:
    """The first reference whose element matches `want` and is named by one of `labels`."""
    wanted = {label(name) for name in labels}
    for reference, description in pairs:
        if not want(description):
            continue
        names = QUOTED.findall(description)[:1] + NAME_ATTRIBUTE.findall(description)
        if any(label(name) in wanted for name in names):
            return reference
    return None


def is_link(description: str) -> bool:
    return description.startswith("link ") or description.startswith("a ") or "role=link" in description


def is_button(description: str) -> bool:
    return description.startswith("button ") or "role=button" in description or 'type="submit"' in description


def is_field(description: str) -> bool:
    return not is_link(description) and not is_button(description)


class Session(Protocol):
    outputs: list[str]

    def answer(self, task: dict[str, Any]) -> list[str]: ...
    def follow(self, task: dict[str, Any]) -> list[str]: ...
    def form(self, task: dict[str, Any]) -> list[str]: ...
    def close(self) -> None: ...


class Ours:
    """`perceo mcp`, driven by the fixed policy."""

    def __init__(self) -> None:
        self.client = McpClient([str(ours_bin()), "mcp", "--user-agent", OURS_USER_AGENT])
        self.outputs: list[str] = []

    def call(self, tool: str, **arguments: Any) -> str:
        try:
            result = self.client.call(tool, **arguments)
        except McpError as err:
            raise TaskFailed(f"{tool}: {err}") from err
        self.outputs.append(result.text)
        if result.is_error:
            raise TaskFailed(f"{tool} reported an error: {result.text[:200]}")
        return result.text

    def answer(self, task: dict[str, Any]) -> list[str]:
        self.call("open", url=task["url"])
        found = [self.call("find", query=task["question"])]
        if not any(squash(answer) in squash(found[0]) for answer in task["expect"]):
            found.append(self.call("find", query=task["keywords"]))
        return found

    def _ref(self, opened: str, labels: list[str], want: Callable[[str], bool]) -> str:
        reference = find_ref(ours_pairs(opened), labels, want)
        if reference is None:
            reference = find_ref(ours_pairs(self.call("snapshot", level=1, budget=UNLIMITED)), labels, want)
        if reference is None:
            raise TaskFailed(f"no element labelled {labels}")
        return reference

    def follow(self, task: dict[str, Any]) -> list[str]:
        opened = self.call("open", url=task["url"], level=1)
        return [self.call("click", ref=self._ref(opened, task["link"], is_link))]

    def form(self, task: dict[str, Any]) -> list[str]:
        opened = self.call("open", url=task["url"], level=1)
        for field in task["fields"]:
            self.call("fill", ref=self._ref(opened, field["labels"], is_field), value=field["value"])
        after = [self.call("click", ref=self._ref(opened, task["submit"], is_button))]
        if not all(squash(value) in squash(after[0]) for value in task["expect"]):
            after.append(self.call("snapshot", level=2))
        return after

    def close(self) -> None:
        self.client.close()


class Obscura:
    """`obscura mcp`, driven by the same policy with its own tools."""

    def __init__(self) -> None:
        self.mcp = ObscuraMcp(obscura_bin("no-render")).__enter__()
        self.outputs: list[str] = []

    def call(self, tool: str, **arguments: Any) -> str:
        try:
            text = self.mcp.call_tool(tool, arguments)
        except ReaderError as err:
            raise TaskFailed(f"{tool}: {err}") from err
        self.outputs.append(text)
        return text

    def answer(self, task: dict[str, Any]) -> list[str]:
        self.call("browser_navigate", url=task["url"])
        found = [self.call("browser_snapshot")]
        if not any(squash(answer) in squash(found[0]) for answer in task["expect"]):
            found.append(self.call("browser_search", query=task["keywords"]))
        return found

    def _ref(self, snapshot: str, labels: list[str], want: Callable[[str], bool]) -> str:
        reference = find_ref(marked_pairs(snapshot, OBSCURA_REF), labels, want)
        if reference is None:
            full = self.call("browser_snapshot", max_chars=UNLIMITED)
            reference = find_ref(marked_pairs(full, OBSCURA_REF), labels, want)
        if reference is None:
            raise TaskFailed(f"no element labelled {labels}")
        return reference

    def act(self, tool: str, snapshot: str, labels: list[str], want: Callable[[str], bool], **arguments: Any) -> str:
        """A tool call on the element with that label. Obscura forgets its references after an action
        and says "call browser_snapshot first"; an agent would, so this does once and retries."""
        try:
            return self.call(tool, ref=self._ref(snapshot, labels, want), **arguments)
        except TaskFailed as err:
            if "unknown ref" not in str(err):
                raise
        return self.call(tool, ref=self._ref(self.call("browser_snapshot"), labels, want), **arguments)

    def follow(self, task: dict[str, Any]) -> list[str]:
        self.call("browser_navigate", url=task["url"])
        snapshot = self.call("browser_snapshot")
        clicked = self.act("browser_click", snapshot, task["link"], is_link)
        return [clicked, self.call("browser_snapshot")]

    def form(self, task: dict[str, Any]) -> list[str]:
        self.call("browser_navigate", url=task["url"])
        snapshot = self.call("browser_snapshot")
        for field in task["fields"]:
            if field.get("check"):
                self.act("browser_click", snapshot, field["labels"], is_field)
            else:
                self.act("browser_fill", snapshot, field["labels"], is_field, value=field["value"])
        after = [self.act("browser_click", snapshot, task["submit"], is_button)]
        after.append(self.call("browser_snapshot"))
        if not all(squash(value) in squash("\n".join(after)) for value in task["expect"]):
            after.append(self.call("browser_markdown"))
        return after

    def close(self) -> None:
        self.mcp.__exit__(None, None, None)


SESSIONS: dict[str, Callable[[], Session]] = {"ours": Ours, "obscura": Obscura}


def succeeded(task: dict[str, Any], judged: list[str]) -> bool:
    text = squash("\n".join(judged))
    present = [squash(value) in text for value in task["expect"]]
    return any(present) if task["kind"] == "answer" else all(present)


def run_task(session: Session, task: dict[str, Any]) -> dict[str, Any]:
    """One task in an open session; the session's outputs are reset first."""
    session.outputs = []
    started = time.monotonic()
    error = None
    judged: list[str] = []
    try:
        judged = getattr(session, task["kind"])(task)
    except TaskFailed as err:
        error = str(err)
    seconds = time.monotonic() - started
    return {
        "id": task["id"],
        "ok": error is None and succeeded(task, judged),
        "error": error,
        "seconds": round(seconds, 3),
        "calls": len(session.outputs),
        "tokens": sum(count_tokens(text) for text in session.outputs),
    }


def run_pass(engine: str, tasks: list[dict[str, Any]], warm: bool) -> list[dict[str, Any]]:
    results = []
    if warm:
        session = SESSIONS[engine]()
        try:
            for task in tasks:
                results.append(run_task(session, task))
        finally:
            session.close()
        return results
    for task in tasks:
        started = time.monotonic()
        try:
            session = SESSIONS[engine]()
        except (McpError, ReaderError) as err:
            results.append({"id": task["id"], "ok": False, "error": f"server did not start: {err}",
                            "seconds": round(time.monotonic() - started, 3), "calls": 0, "tokens": 0})
            continue
        try:
            result = run_task(session, task)
        finally:
            session.close()
        result["seconds"] = round(time.monotonic() - started, 3)  # start-up included when cold
        results.append(result)
    return results


def tool_definition_tokens(engine: str) -> int:
    session = SESSIONS[engine]()
    try:
        tools = session.client.tools() if isinstance(session, Ours) else session.mcp.tool_definitions()
    finally:
        session.close()
    return count_tokens(json.dumps(tools, separators=(",", ":")))


def summarize(tasks: list[dict[str, Any]], passes: list[list[dict[str, Any]]]) -> dict[str, Any]:
    """Per task: succeeded in a majority of passes, median tokens and time; overall medians and p95."""
    per_task = []
    for index, task in enumerate(tasks):
        runs = [results[index] for results in passes]
        per_task.append({
            "id": task["id"],
            "kind": task["kind"],
            "ok": sum(run["ok"] for run in runs) * 2 > len(runs),
            "ok_runs": sum(run["ok"] for run in runs),
            "tokens_median": median((run["tokens"] for run in runs), 0),
            "seconds_median": median((run["seconds"] for run in runs), 3),
            "errors": sorted({run["error"] for run in runs if run["error"]}),
        })
    all_runs = [run for results in passes for run in results]
    return {
        "tasks": len(tasks),
        "succeeded": sum(task["ok"] for task in per_task),
        "succeeded_by_kind": {
            kind: f"{sum(t['ok'] for t in per_task if t['kind'] == kind)}/{sum(t['kind'] == kind for t in per_task)}"
            for kind in ("answer", "follow", "form")
        },
        "tokens_per_task_median": median((run["tokens"] for run in all_runs), 0),
        "tokens_per_task_p95": p95((run["tokens"] for run in all_runs), 0),
        "tokens_all_tasks_median_pass": median((sum(run["tokens"] for run in results) for results in passes), 0),
        "seconds_per_task_median": median((run["seconds"] for run in all_runs), 3),
        "seconds_per_task_p95": p95((run["seconds"] for run in all_runs), 3),
        "seconds_all_tasks_median_pass": median((sum(run["seconds"] for run in results) for results in passes), 1),
        "per_task": per_task,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="passes, each cold and warm (default 5)")
    parser.add_argument("--engine", choices=("all", *ENGINES), default="all")
    parser.add_argument("--limit", type=int, help="only the first N tasks (for a quick check)")
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"agent-tasks-{today()}.json")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be at least 1")
    engines = ENGINES if args.engine == "all" else (args.engine,)
    try:
        tasks = read_json(HERE / "tasks.json")["tasks"][: args.limit]
        document: dict[str, Any] = {
            "schema": 1,
            "generated_by": "bench/agent/tasks/run.py",
            "date": today(),
            "started_at": now_iso(),
            "machine": machine_info(),
            "pins": load_versions(),
            "perceo": {**ours_info(), "user_agent": OURS_USER_AGENT},
            "engines": list(engines),
            "method": (__doc__ or "").strip().split("\n\nUsage:")[0],
            "runs": args.runs,
            "tasks": tasks,
            "load_before": load_average(),
            "tool_definition_tokens": {engine: tool_definition_tokens(engine) for engine in engines},
        }
        raw: dict[str, dict[str, list[list[dict[str, Any]]]]] = {
            engine: {"cold": [], "warm": []} for engine in engines
        }
        for index in range(args.runs):
            for engine in engines:
                for mode in ("cold", "warm"):
                    log(f"tasks: pass {index + 1} of {args.runs}, {engine}, {mode}")
                    raw[engine][mode].append(run_pass(engine, tasks, warm=mode == "warm"))
                    document["summary"] = {
                        e: {m: summarize(tasks, passes) for m, passes in modes.items() if passes}
                        for e, modes in raw.items()
                    }
                    document["passes"] = raw
                    write_json(args.out, document)
        document.update(finished_at=now_iso(), load_after=load_average())
        write_json(args.out, document)
        log(f"tasks: written to {args.out}")
    except SetupError as err:
        print(f"tasks: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
