"""Ways an agent can read a page through Obscura, as used by the agent tracks.

Three "readers", each returning the text a model would be given:

    snapshot   MCP `browser_navigate` + `browser_snapshot` (obscura mcp, stdio)
    markdown   `obscura fetch --dump markdown`
    text       `obscura fetch --dump text`

The MCP client below speaks just enough JSON-RPC over stdio for those two tool
calls; it has no dependencies.
"""

from __future__ import annotations

import json
import queue
import subprocess
import threading
from pathlib import Path
from typing import Any, Optional

FETCH_TIMEOUT_S = 60
MCP_CALL_TIMEOUT_S = 60
MCP_PROTOCOL_VERSION = "2025-06-18"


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
                "clientInfo": {"name": "agent-browser-bench", "version": "0.0.1"},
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
