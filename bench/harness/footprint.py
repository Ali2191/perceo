"""Physical memory footprint of a process on macOS.

Summing RSS over a multi-process browser counts every shared page once per
process (frameworks, the browser binary itself), which overstates what the
browser really costs. macOS keeps a per-process "physical footprint": memory
that belongs to that process alone (dirty and compressed pages, plus its share
of some shared categories). It is the number Activity Monitor shows as
"Memory", and summing it over a process tree is meaningful.

`proc_pid_rusage(2)` reports it for any process of the same user without
special privileges. On other systems `phys_footprint` returns None.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import sys
from typing import Optional

_RUSAGE_INFO_V2 = 2


class _RusageInfoV2(ctypes.Structure):
    """`struct rusage_info_v2` from <sys/resource.h>."""

    _fields_ = [
        ("ri_uuid", ctypes.c_uint8 * 16),
        ("ri_user_time", ctypes.c_uint64),
        ("ri_system_time", ctypes.c_uint64),
        ("ri_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_interrupt_wkups", ctypes.c_uint64),
        ("ri_pageins", ctypes.c_uint64),
        ("ri_wired_size", ctypes.c_uint64),
        ("ri_resident_size", ctypes.c_uint64),
        ("ri_phys_footprint", ctypes.c_uint64),
        ("ri_proc_start_abstime", ctypes.c_uint64),
        ("ri_proc_exit_abstime", ctypes.c_uint64),
        ("ri_child_user_time", ctypes.c_uint64),
        ("ri_child_system_time", ctypes.c_uint64),
        ("ri_child_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_child_interrupt_wkups", ctypes.c_uint64),
        ("ri_child_pageins", ctypes.c_uint64),
        ("ri_child_elapsed_abstime", ctypes.c_uint64),
        ("ri_diskio_bytesread", ctypes.c_uint64),
        ("ri_diskio_byteswritten", ctypes.c_uint64),
    ]


def _load_proc_pid_rusage():
    if sys.platform != "darwin":
        return None
    path = ctypes.util.find_library("proc")
    if not path:
        return None
    function = ctypes.CDLL(path, use_errno=True).proc_pid_rusage
    function.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.POINTER(_RusageInfoV2)]
    function.restype = ctypes.c_int
    return function


_proc_pid_rusage = _load_proc_pid_rusage()


def phys_footprint(pid: int) -> Optional[int]:
    """Physical footprint of `pid` in bytes; None if unavailable or the process is gone."""
    if _proc_pid_rusage is None:
        return None
    info = _RusageInfoV2()
    if _proc_pid_rusage(pid, _RUSAGE_INFO_V2, ctypes.byref(info)) != 0:
        return None
    return int(info.ri_phys_footprint)
