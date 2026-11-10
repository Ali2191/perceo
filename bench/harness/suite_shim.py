"""Runs one script from Obscura's benchmark suite, unmodified, on this host.

The suite's scripts are loaded as modules and their own `main()` is called. Two
host adaptations are applied from the outside, so the suite's files stay
byte-identical to the pinned commit:

1. `GNU_TIME`: the suite hardcodes `/usr/bin/time -v` (GNU time). macOS ships
   BSD time, so the constant is pointed at our `timev` helper, which prints the
   same `Maximum resident set size (kbytes)` line.

2. `--wait` (only with `--wait-mode adaptive`): the suite passes `--wait <N>` to
   every `obscura fetch`. In the suite's published runs that was an upper bound;
   since Obscura v0.2.6 an explicit `--wait` is a fixed delay, which would turn
   a 30 ms page into a 3 s one. In adaptive mode the flag is dropped, so Obscura
   uses its default: return as soon as the page is quiescent, capped at 5 s.
   That is the mode a user gets by default and the one comparable to the
   published numbers. `--wait-mode suite` leaves the flag in place.

3. Timeouts kill the whole process tree. The suite runs engines under
   `time -v` with `subprocess.run(timeout=60)`; on a timeout Python kills only
   `time`, and the browser below it lives on as an orphan (seen with headless
   Chrome on a challenge page: still running minutes later, about 1 GB
   resident). Orphans would distort every later measurement, so each command
   gets its own process group, and the group is killed when the timeout fires.
   The timeout itself and what the suite records for it are unchanged.

Adaptations 2 and 3 are done by wrapping the module's `subprocess`, which costs
nothing per launched process (a wrapper executable would add its own start-up
time to every measurement).

Usage:
    python suite_shim.py --script obstacle-course/run.py --wait-mode adaptive -- --json
"""

from __future__ import annotations

import argparse
import importlib.util
import os
import signal
import subprocess
import sys
from pathlib import Path
from types import ModuleType
from typing import Any, Optional, Sequence

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from harness.common import SetupError, suite_script, timev_bin  # noqa: E402

WAIT_MODES = ("adaptive", "suite")


def drop_obscura_wait(argv: Sequence[Any], obscura_bin: str) -> list[Any]:
    """Returns `argv` without `--wait <value>` when it launches Obscura."""
    args = list(argv)
    if obscura_bin not in args:
        return args
    kept: list[Any] = []
    skip_value = False
    for arg in args:
        if skip_value:
            skip_value = False
            continue
        if arg == "--wait":
            skip_value = True
            continue
        kept.append(arg)
    return kept


def kill_process_group(process: subprocess.Popen) -> None:
    """Kills `process` and everything in its process group."""
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        process.kill()


class SuiteSubprocess:
    """Stands in for the `subprocess` module inside a suite script.

    Everything is delegated to the real module, except that `run` and `Popen`
    (a) drop `--wait` from Obscura command lines when `strip_wait` is set and
    (b) start each command in its own process group, which `run` kills as a
    whole when its timeout fires.
    """

    def __init__(self, obscura_bin: str, strip_wait: bool) -> None:
        self._obscura_bin = obscura_bin
        self._strip_wait = strip_wait

    def __getattr__(self, name: str) -> Any:
        return getattr(subprocess, name)

    def _argv(self, args: Sequence[Any]) -> list[Any]:
        return drop_obscura_wait(args, self._obscura_bin) if self._strip_wait else list(args)

    def Popen(self, args: Sequence[Any], *rest: Any, **kwargs: Any) -> Any:  # noqa: N802
        kwargs.setdefault("start_new_session", True)
        return subprocess.Popen(self._argv(args), *rest, **kwargs)

    def run(
        self,
        args: Sequence[Any],
        *,
        capture_output: bool = False,
        timeout: Optional[float] = None,
        **kwargs: Any,
    ) -> "subprocess.CompletedProcess[Any]":
        """`subprocess.run` for the keyword forms the suite uses, with tree kill on timeout."""
        if capture_output:
            kwargs["stdout"] = subprocess.PIPE
            kwargs["stderr"] = subprocess.PIPE
        argv = self._argv(args)
        with subprocess.Popen(argv, start_new_session=True, **kwargs) as process:
            try:
                stdout, stderr = process.communicate(timeout=timeout)
            except subprocess.TimeoutExpired:
                kill_process_group(process)
                process.communicate()
                raise
            except BaseException:
                kill_process_group(process)
                raise
            return subprocess.CompletedProcess(argv, process.returncode, stdout, stderr)


def load_suite_module(script: Path) -> ModuleType:
    """Imports a suite script by path without running its `main()`."""
    name = "obscura_suite_" + script.stem.replace("-", "_")
    spec = importlib.util.spec_from_file_location(name, script)
    if spec is None or spec.loader is None:
        raise SetupError(f"cannot import suite script {script}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_suite_script(relative: str, wait_mode: str, script_args: Sequence[str]) -> int:
    """Runs the suite script's `main()`; returns its exit status."""
    if wait_mode not in WAIT_MODES:
        raise ValueError(f"wait mode must be one of {WAIT_MODES}, got {wait_mode!r}")
    obscura = os.environ.get("OBSCURA_BIN")
    if not obscura:
        raise SetupError("OBSCURA_BIN must be set (the suite reads it at import time)")

    script = suite_script(relative)
    module = load_suite_module(script)
    if hasattr(module, "GNU_TIME"):
        module.GNU_TIME = str(timev_bin())
    module.subprocess = SuiteSubprocess(obscura, strip_wait=wait_mode == "adaptive")

    sys.argv = [str(script), *script_args]
    try:
        module.main()
    except SystemExit as stop:
        if stop.code is None:
            return 0
        return stop.code if isinstance(stop.code, int) else 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--script", required=True, help="path inside the suite, e.g. compare/scale.py")
    parser.add_argument("--wait-mode", choices=WAIT_MODES, default="adaptive")
    parser.add_argument("script_args", nargs="*", help="arguments for the suite script (after --)")
    args = parser.parse_args()
    try:
        return run_suite_script(args.script, args.wait_mode, args.script_args)
    except SetupError as err:
        print(f"suite_shim: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
