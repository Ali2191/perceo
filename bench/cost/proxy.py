"""A local forward proxy that counts the bytes a browser moves, per host.

This is how a proxy provider meters traffic: every byte through the tunnel is
billed, TLS overhead included. The proxy never decrypts anything (HTTPS goes
through plain CONNECT tunnels), so the browser's TLS behaviour and what the
site sees are unchanged apart from one extra local hop.

It runs on its own thread with its own asyncio loop and listens on 127.0.0.1
only. `reset()` and `snapshot()` are safe to call from other threads.
"""

from __future__ import annotations

import asyncio
import threading
from dataclasses import dataclass, field
from typing import Optional
from urllib.parse import urlsplit

HEADER_LIMIT = 64 * 1024
CONNECT_TIMEOUT_S = 15.0
IDLE_TIMEOUT_S = 90.0
CHUNK = 64 * 1024


@dataclass
class HostCount:
    """Bytes and connections for one upstream host."""

    connections: int = 0
    bytes_up: int = 0
    bytes_down: int = 0


@dataclass
class Snapshot:
    """Totals since the last reset."""

    hosts: dict[str, HostCount] = field(default_factory=dict)
    failed_connects: int = 0

    @property
    def bytes_up(self) -> int:
        return sum(host.bytes_up for host in self.hosts.values())

    @property
    def bytes_down(self) -> int:
        return sum(host.bytes_down for host in self.hosts.values())

    @property
    def connections(self) -> int:
        return sum(host.connections for host in self.hosts.values())


class CountingProxy:
    """HTTP forward proxy (CONNECT tunnels and plain-HTTP requests) with byte counters."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._hosts: dict[str, HostCount] = {}
        self._failed_connects = 0
        self._loop: Optional[asyncio.AbstractEventLoop] = None
        self._server: Optional[asyncio.base_events.Server] = None
        self._thread: Optional[threading.Thread] = None
        self._ready = threading.Event()
        self._startup_error: Optional[BaseException] = None
        self.port = 0

    # ----- lifecycle -------------------------------------------------------

    def start(self) -> int:
        """Starts the proxy thread and returns the port it listens on."""
        self._thread = threading.Thread(target=self._run, name="counting-proxy", daemon=True)
        self._thread.start()
        if not self._ready.wait(timeout=10):
            raise RuntimeError("counting proxy did not start within 10 s")
        if self._startup_error is not None:
            raise RuntimeError(f"counting proxy failed to start: {self._startup_error}")
        return self.port

    def stop(self) -> None:
        """Stops accepting, cancels open tunnels and joins the thread."""
        loop, thread = self._loop, self._thread
        if loop is None or thread is None:
            return
        loop.call_soon_threadsafe(loop.stop)
        thread.join(timeout=10)

    def _run(self) -> None:
        loop = asyncio.new_event_loop()
        self._loop = loop
        try:
            self._server = loop.run_until_complete(
                asyncio.start_server(self._handle_client, host="127.0.0.1", port=0, limit=HEADER_LIMIT)
            )
            self.port = self._server.sockets[0].getsockname()[1]
        except BaseException as err:  # reported to the starting thread, which raises
            self._startup_error = err
            self._ready.set()
            loop.close()
            return
        self._ready.set()
        try:
            loop.run_forever()
        finally:
            self._server.close()
            for task in asyncio.all_tasks(loop):
                task.cancel()
            loop.run_until_complete(loop.shutdown_asyncgens())
            loop.close()

    # ----- counters --------------------------------------------------------

    def reset(self) -> None:
        """Zeroes all counters (call between page loads)."""
        with self._lock:
            self._hosts = {}
            self._failed_connects = 0

    def snapshot(self) -> Snapshot:
        """Copy of the counters since the last reset."""
        with self._lock:
            hosts = {name: HostCount(c.connections, c.bytes_up, c.bytes_down) for name, c in self._hosts.items()}
            return Snapshot(hosts=hosts, failed_connects=self._failed_connects)

    def _add(self, host: str, up: int = 0, down: int = 0, connections: int = 0) -> None:
        with self._lock:
            count = self._hosts.setdefault(host, HostCount())
            count.bytes_up += up
            count.bytes_down += down
            count.connections += connections

    def _connect_failed(self) -> None:
        with self._lock:
            self._failed_connects += 1

    # ----- proxying --------------------------------------------------------

    async def _handle_client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        upstream_writer: Optional[asyncio.StreamWriter] = None
        try:
            head = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), timeout=IDLE_TIMEOUT_S)
            request_line, _, header_block = head.partition(b"\r\n")
            parts = request_line.decode("latin-1").split(" ")
            if len(parts) != 3:
                await _reply(writer, 400, "Bad Request")
                return
            method, target, version = parts

            if method.upper() == "CONNECT":
                host, port = _split_host_port(target, default_port=443)
                first_bytes = b""
            else:
                url = urlsplit(target)
                if url.scheme != "http" or not url.hostname:
                    await _reply(writer, 400, "Bad Request")
                    return
                host, port = url.hostname, url.port or 80
                first_bytes = _origin_form_request(method, url, version, header_block)

            try:
                upstream_reader, upstream_writer = await asyncio.wait_for(
                    asyncio.open_connection(host, port), timeout=CONNECT_TIMEOUT_S
                )
            except (OSError, asyncio.TimeoutError):
                self._connect_failed()
                await _reply(writer, 502, "Bad Gateway")
                return

            self._add(host, connections=1)
            if method.upper() == "CONNECT":
                writer.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                await writer.drain()
            else:
                upstream_writer.write(first_bytes)
                await upstream_writer.drain()
                self._add(host, up=len(first_bytes))

            # When either side ends, the tunnel is over: closing both at once means no
            # late upstream bytes are counted against the next page load.
            pumps = [
                asyncio.ensure_future(self._pump(reader, upstream_writer, host, up=True)),
                asyncio.ensure_future(self._pump(upstream_reader, writer, host, up=False)),
            ]
            _, pending = await asyncio.wait(pumps, return_when=asyncio.FIRST_COMPLETED)
            for pump in pending:
                pump.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
        except (asyncio.IncompleteReadError, asyncio.LimitOverrunError, asyncio.TimeoutError, OSError, ValueError):
            # A client that hangs up, sends oversized headers or goes idle ends its own connection only.
            pass
        finally:
            for stream in (writer, upstream_writer):
                if stream is not None:
                    stream.close()

    async def _pump(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter, host: str, up: bool) -> None:
        """Copies one direction until EOF, an error or the idle timeout, counting bytes."""
        try:
            while True:
                chunk = await asyncio.wait_for(reader.read(CHUNK), timeout=IDLE_TIMEOUT_S)
                if not chunk:
                    return
                if up:
                    self._add(host, up=len(chunk))
                else:
                    self._add(host, down=len(chunk))
                writer.write(chunk)
                await writer.drain()
        except (asyncio.TimeoutError, OSError):
            return


def _split_host_port(target: str, default_port: int) -> tuple[str, int]:
    """Parses `host:port` (IPv6 literals in brackets) from a CONNECT target."""
    host, sep, port_text = target.rpartition(":")
    if not sep or not port_text.isdigit():
        return target.strip("[]"), default_port
    port = int(port_text)
    if not 0 < port < 65536:
        raise ValueError(f"port out of range in {target!r}")
    return host.strip("[]"), port


def _origin_form_request(method: str, url, version: str, header_block: bytes) -> bytes:
    """Rewrites an absolute-form proxy request into the origin form, one request per connection."""
    path = url.path or "/"
    if url.query:
        path += "?" + url.query
    kept = []
    for line in header_block.split(b"\r\n"):
        name = line.split(b":", 1)[0].strip().lower()
        if not line or name in (b"proxy-connection", b"connection", b"proxy-authorization"):
            continue
        kept.append(line)
    kept.append(b"Connection: close")
    return f"{method} {path} {version}\r\n".encode("latin-1") + b"\r\n".join(kept) + b"\r\n\r\n"


async def _reply(writer: asyncio.StreamWriter, status: int, reason: str) -> None:
    writer.write(f"HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".encode("latin-1"))
    try:
        await writer.drain()
    except OSError:
        pass
