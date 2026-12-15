"""Checks that every scripted task can be done in the pinned Chrome, before any engine runs it.

answer: an expected string is in the page's text (`innerText`, case and spaces ignored).
follow: a link whose text is one of the task's labels points to a URL containing the expectation.
form:   every field label names a control (by its label, aria-label, placeholder or name) and a
        submit control matches one of the submit labels.

Chrome reads the page once the network has been idle (at most SETTLE_MS after load), because
script-built pages such as crates.io fetch their text after the load event. A page that never
goes idle is read when the wait gives up. (Added 15 Dec 2026, after the recorded run's check read
crates.io/crates/serde before its API answered; the check scores no engine.)

Prints only "ok" or what is missing, never page text.

Usage:
    bench/.venv/bin/python bench/agent/tasks/check.py
"""

from __future__ import annotations

import base64
import json
import sys
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))

from agent.readers import AgentBrowser, ReaderError  # noqa: E402
from harness.common import agent_browser_bin, agent_browser_home, chrome_bin  # noqa: E402

SETTLE_MS = 15_000

PROBE = r"""
(() => {
  const task = TASK;
  const squash = (s) => (s || "").replace(/\s+/g, "").toLowerCase();
  const norm = (s) => (s || "").replace(/\s+/g, " ").trim().toLowerCase().replace(/:$/, "");
  if (task.kind === "answer") {
    const text = squash(document.body.innerText);
    return JSON.stringify({ ok: task.expect.some((a) => text.includes(squash(a))) });
  }
  if (task.kind === "follow") {
    const labels = task.link.map(norm);
    const ok = [...document.querySelectorAll("a[href]")].some(
      (a) => labels.includes(norm(a.innerText || a.textContent)) && task.expect.some((e) => a.href.includes(e)));
    return JSON.stringify({ ok });
  }
  const names = (el) => {
    const out = [el.getAttribute("aria-label"), el.getAttribute("placeholder"), el.getAttribute("name"), el.value && el.type === "submit" ? el.value : null];
    for (const label of el.labels || []) out.push(label.innerText);
    if (el.tagName === "BUTTON") out.push(el.innerText);
    return out.filter(Boolean).map(norm);
  };
  const controls = [...document.querySelectorAll("input, textarea, select, button")];
  const missing = task.fields.filter((f) => !controls.some((c) => names(c).some((n) => f.labels.map(norm).includes(n)))).map((f) => f.labels[0]);
  const submit = controls.some((c) => (c.type === "submit" || c.tagName === "BUTTON") && names(c).some((n) => task.submit.map(norm).includes(n)));
  return JSON.stringify({ ok: !missing.length && submit, missing, submit });
})()
"""


def check(task: dict[str, Any]) -> dict[str, Any]:
    script = PROBE.replace("TASK", json.dumps(task))
    with AgentBrowser(agent_browser_bin(), chrome_bin(), agent_browser_home(), session="tasks") as browser:
        browser.open(task["url"])
        try:
            browser.run("wait", "--load", "networkidle", "--timeout", str(SETTLE_MS))
        except ReaderError:
            pass  # never idle (polling, analytics): read what is there now
        output = json.loads(browser.run("eval", "-b", base64.b64encode(script.encode()).decode()).strip())
    return json.loads(output) if isinstance(output, str) else output


def main() -> int:
    tasks = json.loads((HERE / "tasks.json").read_text())["tasks"]
    failures = 0
    for task in tasks:
        try:
            result = check(task)
        except (ReaderError, json.JSONDecodeError) as err:
            result = {"ok": False, "error": str(err)[:200]}
        failures += not result["ok"]
        print(("ok      " if result["ok"] else "MISSING ") + task["id"] + ("" if result["ok"] else f" {result}"))
    print(f"{len(tasks) - failures} of {len(tasks)} tasks can be done in Chrome")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
