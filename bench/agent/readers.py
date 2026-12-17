"""Ways an agent can read a page, as used by the agent tracks.

Through Obscura, three "readers", each returning the text a model would be given:

    snapshot   MCP `browser_navigate` + `browser_snapshot` (obscura mcp, stdio)
    markdown   `obscura fetch --dump markdown`
    text       `obscura fetch --dump text`

The MCP client below speaks just enough JSON-RPC over stdio for those two tool
calls; it has no dependencies.

Baselines added by the 14 Dec 2026 rules, each as it ships, with its defaults:

    moli markdown / semantic_tree_text   `moli fetch --dump <format>` (waits for "done")
    lightpanda markdown                  `lightpanda fetch --dump markdown` (telemetry off)
    agent-browser snapshot               `agent-browser open` then `snapshot` (and `snapshot -i`),
                                         driving the pinned Chrome for Testing

Through our own engine, one reader: `perceo snapshot <url> --json`,
whose report carries the snapshot text, the text it kept from the model with
the reason for each run, and what the load cost (`ours_snapshot`).
"""

from __future__ import annotations

import json
import os
import queue
import subprocess
import threading
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Optional, Sequence

FETCH_TIMEOUT_S = 60
OURS_TIMEOUT_S = 30
# Benchmarks send Chrome's identity, as Obscura does, so that servers answer both engines alike.
OURS_USER_AGENT = "chrome"
MCP_CALL_TIMEOUT_S = 60
MCP_PROTOCOL_VERSION = "2025-06-18"


# Extra arguments every `perceo` reading gets; `use_javascript()` adds
# `--javascript`. Mutated in place, so every module that imported it sees it.
OURS_EXTRA_ARGUMENTS: list[str] = []


def use_javascript() -> None:
    """Makes every following `perceo` reading run the page's scripts."""
    if "--javascript" not in OURS_EXTRA_ARGUMENTS:
        OURS_EXTRA_ARGUMENTS.append("--javascript")


class ReaderError(RuntimeError):
    """The engine did not return a usable reading of the page."""


def obscura_fetch(obscura: Path, url: str, dump: str, allow_private_network: bool = False) -> str:
    """`obscura fetch <url> --dump <dump>` with Obscura's default (adaptive) settle."""
    command = [str(obscura), "fetch", url, "--quiet", "--timeout", "30", "--dump", dump]
    if allow_private_network:
        command.append("--allow-private-network")
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=FETCH_TIMEOUT_S, check=False)
    except subprocess.TimeoutExpired as err:
        raise ReaderError(f"obscura fetch --dump {dump} timed out after {FETCH_TIMEOUT_S} s") from err
    if done.returncode != 0:
        raise ReaderError(f"obscura fetch --dump {dump} exited {done.returncode}: {done.stderr.strip()[-300:]}")
    return done.stdout


def _run_reader(name: str, command: Sequence[str], env: Optional[dict[str, str]] = None) -> str:
    """Runs one reader process to completion and returns its standard output."""
    try:
        done = subprocess.run(
            list(command), capture_output=True, text=True, timeout=FETCH_TIMEOUT_S, check=False, env=env
        )
    except subprocess.TimeoutExpired as err:
        raise ReaderError(f"{name} timed out after {FETCH_TIMEOUT_S} s") from err
    if done.returncode != 0:
        raise ReaderError(f"{name} exited {done.returncode}: {done.stderr.strip()[-300:]}")
    return done.stdout


def moli_fetch(moli: Path, url: str, dump: str) -> str:
    """`moli fetch --dump <dump> <url>` with Moli's default wait ("done")."""
    return _run_reader(f"moli fetch --dump {dump}", [str(moli), "fetch", "--dump", dump, url])


def lightpanda_fetch(lightpanda: Path, url: str) -> str:
    """`lightpanda fetch --dump markdown <url>` with Lightpanda's default wait, telemetry off."""
    env = {**os.environ, "LIGHTPANDA_DISABLE_TELEMETRY": "true"}
    return _run_reader(
        "lightpanda fetch --dump markdown", [str(lightpanda), "fetch", "--dump", "markdown", url], env=env
    )


class AgentBrowser:
    """One agent-browser session (its daemon drives a Chrome). Use as a context manager: closes the browser."""

    def __init__(self, binary: Path, chrome: Path, home: Path, session: str = "bench") -> None:
        self.binary = binary
        self.session = session
        # HOME keeps its daemon sockets, settings and state inside bench/.cache.
        self.env = {**os.environ, "HOME": str(home), "AGENT_BROWSER_EXECUTABLE_PATH": str(chrome)}

    def run(self, *arguments: str) -> str:
        """One agent-browser command in this session; its standard output."""
        command = [str(self.binary), "--session", self.session, *arguments]
        return _run_reader(f"agent-browser {arguments[0]}", command, env=self.env)

    def open(self, url: str) -> None:
        self.run("open", url)

    def snapshot(self, interactive: bool = False) -> str:
        return self.run("snapshot", "-i") if interactive else self.run("snapshot")

    def __enter__(self) -> "AgentBrowser":
        return self

    def __exit__(self, *_exc: object) -> None:
        try:
            self.run("close")
        except ReaderError:
            pass  # nothing was running, or the daemon already exited


class ObscuraMcp:
    """One `obscura mcp` process driven over stdio. Use as a context manager."""

    def __init__(self, obscura: Path, allow_private_network: bool = False) -> None:
        command = [str(obscura), "mcp"]
        if allow_private_network:
            command.append("--allow-private-network")
        self._process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
        )
        self._messages: "queue.Queue[Optional[dict[str, Any]]]" = queue.Queue()
        self._next_id = 0
        threading.Thread(target=self._read_stdout, daemon=True).start()

    def __enter__(self) -> "ObscuraMcp":
        self._request(
            "initialize",
            {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "perceo-bench", "version": "0.0.1"},
            },
        )
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        return self

    def __exit__(self, *_: object) -> None:
        if self._process.stdin:
            self._process.stdin.close()
        try:
            self._process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self._process.kill()
            self._process.wait()

    def _read_stdout(self) -> None:
        assert self._process.stdout is not None
        for line in self._process.stdout:
            line = line.strip()
            if not line:
                continue
            try:
                self._messages.put(json.loads(line))
            except json.JSONDecodeError:
                continue  # a stray log line on stdout is not a protocol message
        self._messages.put(None)  # end of stream

    def _send(self, message: dict[str, Any]) -> None:
        assert self._process.stdin is not None
        try:
            self._process.stdin.write(json.dumps(message) + "\n")
            self._process.stdin.flush()
        except (BrokenPipeError, OSError) as err:
            raise ReaderError("obscura mcp closed its input") from err

    def _request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        self._next_id += 1
        request_id = self._next_id
        self._send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        while True:
            try:
                message = self._messages.get(timeout=MCP_CALL_TIMEOUT_S)
            except queue.Empty as err:
                raise ReaderError(f"obscura mcp: no reply to {method} within {MCP_CALL_TIMEOUT_S} s") from err
            if message is None:
                raise ReaderError(f"obscura mcp exited before replying to {method}")
            if message.get("id") != request_id:
                continue  # a notification or a reply to something older
            if "error" in message:
                raise ReaderError(f"obscura mcp: {method} failed: {message['error']}")
            return message.get("result", {})

    def call_tool(self, name: str, arguments: dict[str, Any]) -> str:
        """Calls an MCP tool and returns its text content joined together."""
        result = self._request("tools/call", {"name": name, "arguments": arguments})
        text = "\n".join(part.get("text", "") for part in result.get("content", []) if part.get("type") == "text")
        if result.get("isError"):
            raise ReaderError(f"obscura mcp: tool {name} reported an error: {text[:300]}")
        return text

    def tool_definitions(self) -> list[dict[str, Any]]:
        """The tool list the server advertises (what an agent pays for in its prompt)."""
        return self._request("tools/list", {}).get("tools", [])

    def snapshot(self, url: str) -> str:
        """Navigates to `url` and returns the `browser_snapshot` text."""
        self.call_tool("browser_navigate", {"url": url})
        return self.call_tool("browser_snapshot", {})


def ours_command(
    binary: Path,
    url: str,
    *,
    level: int = 1,
    hidden: bool = False,
    budget: Optional[int] = None,
    all_levels: bool = False,
    allow_private_network: bool = False,
    proxy_port: Optional[int] = None,
    user_agent: str = OURS_USER_AGENT,
) -> list[str]:
    """The `perceo snapshot` command line for one reading."""
    command = [str(binary), "snapshot", url, "--json", "--level", str(level), "--timeout", str(OURS_TIMEOUT_S)]
    command += ["--user-agent", user_agent]
    if hidden:
        command.append("--hidden")
    if budget is not None:
        command += ["--budget", str(budget)]
    if all_levels:
        command.append("--all-levels")
    if allow_private_network:
        command.append("--allow-private-network")
    if proxy_port is not None:
        command += ["--proxy", f"http://127.0.0.1:{proxy_port}"]
    return command + OURS_EXTRA_ARGUMENTS


@dataclass(frozen=True)
class OursFind:
    """What `perceo find` printed for one query."""

    text: str
    # The static page had no match and the page was read again with its scripts
    # (RESULTS.md 15.2). Always False from engines built before 17 Dec 2026.
    with_scripts: bool


def ours_find(
    binary: Path, url: str, queries: Sequence[str], *, user_agent: str = OURS_USER_AGENT
) -> list[OursFind]:
    """Loads `url` in a fresh `perceo` process and returns what `find` gave each query, in order.

    Raises ReaderError when no page was loaded.
    """
    command = [str(binary), "find", url, *queries, "--json", "--timeout", str(OURS_TIMEOUT_S)]
    command += ["--user-agent", user_agent, *OURS_EXTRA_ARGUMENTS]
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=FETCH_TIMEOUT_S, check=False)
    except subprocess.TimeoutExpired as err:
        raise ReaderError(f"perceo find timed out after {FETCH_TIMEOUT_S} s") from err
    report = parse_ours_report(done.stdout)
    if done.returncode != 0 or "error" in report:
        raise ReaderError(f"perceo find failed: {report.get('error', done.stderr.strip()[-300:])}")
    finds = report.get("finds", [])
    if len(finds) != len(queries):
        raise ReaderError(f"perceo find answered {len(finds)} of {len(queries)} queries")
    return [OursFind(found["text"], bool(found.get("with_scripts", False))) for found in finds]


def parse_ours_report(stdout: str) -> dict[str, Any]:
    """The JSON object `perceo snapshot --json` printed; raises ReaderError if there is none."""
    try:
        report = json.loads(stdout)
    except json.JSONDecodeError as err:
        raise ReaderError(f"perceo printed no JSON report: {stdout[:200]!r}") from err
    if not isinstance(report, dict):
        raise ReaderError("perceo's report is not a JSON object")
    return report


def ours_snapshot(binary: Path, url: str, **options: Any) -> dict[str, Any]:
    """Loads `url` in a fresh `perceo` process and returns its report.

    Raises ReaderError when no page was loaded (the report's `error` says why).
    """
    command = ours_command(binary, url, **options)
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=FETCH_TIMEOUT_S, check=False)
    except subprocess.TimeoutExpired as err:
        raise ReaderError(f"perceo snapshot timed out after {FETCH_TIMEOUT_S} s") from err
    report = parse_ours_report(done.stdout)
    if done.returncode != 0 or "error" in report:
        raise ReaderError(f"perceo snapshot failed: {report.get('error', done.stderr.strip()[-300:])}")
    return report


def ours_content_and_hidden(report: dict[str, Any]) -> tuple[str, str]:
    """Splits a `--hidden` snapshot into what the model reads as content and the marked hidden section."""
    content, marker, hidden = report["text"].partition("\nhidden (")
    return content, (marker + hidden if marker else "")
