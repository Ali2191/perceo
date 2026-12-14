"""A minimal MCP client over stdio for driving `perceo mcp` in benchmarks.

JSON-RPC 2.0, one message per line. It speaks just enough of the protocol to
initialize, list tools and call them, with a timeout on every answer, and it
kills the server's whole process group when closed. Standard library only.
"""

from __future__ import annotations

import json
import os
import queue
import signal
import subprocess
import threading
import time
from dataclasses import dataclass
from typing import Any

PROTOCOL_VERSION = "2025-06-18"


class McpError(RuntimeError):
    """The server broke the protocol, stopped, or did not answer in time."""


@dataclass
class ToolResult:
    """What one tool call returned."""

    text: str
    is_error: bool
    seconds: float


class McpClient:
    """A running MCP server process and a connection to it."""

    def __init__(self, command: list[str], timeout: float = 90.0, env: dict[str, str] | None = None):
        self.timeout = timeout
        self._next_id = 1
        self._lines: queue.Queue[str | None] = queue.Queue()
        self.process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            start_new_session=True,
            env=env,
        )
        self.stderr_lines: list[str] = []
        threading.Thread(target=self._read_stdout, daemon=True).start()
        threading.Thread(target=self._read_stderr, daemon=True).start()
        self.server_info = self._initialize()

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            self._lines.put(line)
        self._lines.put(None)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        for line in self.process.stderr:
            self.stderr_lines.append(line.rstrip("\n"))

    def _send(self, message: dict[str, Any]) -> None:
        assert self.process.stdin is not None
        try:
            self.process.stdin.write(json.dumps(message) + "\n")
            self.process.stdin.flush()
        except (BrokenPipeError, OSError) as err:
            raise McpError(f"the server stopped: {err}; stderr: {self.stderr_lines[-5:]}") from err

    def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        """Sends a request and returns its result, raising on a protocol error."""
        request_id = self._next_id
        self._next_id += 1
        self._send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        deadline = time.monotonic() + self.timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise McpError(f"no answer to {method} within {self.timeout} s")
            try:
                line = self._lines.get(timeout=remaining)
            except queue.Empty as err:
                raise McpError(f"no answer to {method} within {self.timeout} s") from err
            if line is None:
                raise McpError(f"the server closed its output; stderr: {self.stderr_lines[-5:]}")
            try:
                message = json.loads(line)
            except json.JSONDecodeError as err:
                raise McpError(f"stdout carried a line that is not JSON: {line[:200]!r}") from err
            if message.get("id") != request_id:
                continue
            if "error" in message:
                raise McpError(f"{method} failed: {message['error']}")
            return message["result"]

    def _initialize(self) -> dict[str, Any]:
        result = self.request(
            "initialize",
            {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "perceo-bench", "version": "1"},
            },
        )
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        return result

    def tools(self) -> list[dict[str, Any]]:
        return self.request("tools/list", {})["tools"]

    def call(self, tool: str, **arguments: Any) -> ToolResult:
        started = time.monotonic()
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        text = "".join(block.get("text", "") for block in result.get("content", []) if block.get("type") == "text")
        return ToolResult(text=text, is_error=bool(result.get("isError")), seconds=time.monotonic() - started)

    def close(self) -> None:
        if self.process.poll() is None:
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        self.process.wait()

    def __enter__(self) -> "McpClient":
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()
