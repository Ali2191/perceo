"""Is the internet reachable right now?

A benchmark over live pages silently records garbage when the network drops:
every load fails fast and looks like a blocked site. (It happened on the first
full run: a 30-minute outage turned three passes into zeros.) The live tracks
call `online()` when a load fails and `wait_until_online()` before retrying, so
an outage costs time, never data.
"""

from __future__ import annotations

import socket
import time

from harness.common import log

# One address that needs no DNS and two names that do: "online" needs both
# kinds, because a dead resolver with working routes is still an outage for a
# browser. All three are large anycast services.
_IP_ANCHORS = (("1.1.1.1", 443), ("8.8.8.8", 443))
_NAME_ANCHORS = (("example.com", 443), ("www.wikipedia.org", 443))
_CONNECT_TIMEOUT_S = 6.0


class NetworkDown(RuntimeError):
    """The network did not come back within the allowed wait."""


def _connects(host: str, port: int) -> bool:
    try:
        with socket.create_connection((host, port), timeout=_CONNECT_TIMEOUT_S):
            return True
    except OSError:
        return False


def online() -> bool:
    """True when a TCP connection works both by IP address and through DNS."""
    return any(_connects(*anchor) for anchor in _IP_ANCHORS) and any(
        _connects(*anchor) for anchor in _NAME_ANCHORS
    )


def wait_until_online(max_wait_s: float = 2 * 3600, poll_s: float = 15.0) -> float:
    """Blocks until the network is reachable; returns the seconds spent waiting.

    Requires two successful checks in a row, so a flapping link is not taken
    for a working one. Raises `NetworkDown` after `max_wait_s`.
    """
    started = time.monotonic()
    announced = False
    streak = 0
    while True:
        streak = streak + 1 if online() else 0
        waited = time.monotonic() - started
        if streak >= 2 or (streak == 1 and not announced):
            # Never went down (first check passed) or stayed up for two checks.
            if announced:
                log(f"network: back after {waited:.0f} s")
            return waited
        if not announced:
            log("network: unreachable, waiting for it to come back")
            announced = True
        if waited > max_wait_s:
            raise NetworkDown(f"network still unreachable after {waited:.0f} s")
        time.sleep(poll_s)
