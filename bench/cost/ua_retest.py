#!/usr/bin/env python3
"""Which of the pages that refused us are refused because of how we introduce ourselves?

Nine of the 98 real-world pages answered our engine with HTTP 401, 403, 404,
405 or 429 in every pass of the 2026-11-11 cost run, while Obscura, which
sends Chrome's user agent, was served. This loads each of them, one at a time,
with three identities and records the status of each load:

    honest     `Mozilla/5.0 (compatible; perceo/x.y)` (the default)
    chrome-ua  Chrome's User-Agent string and nothing else
    chrome     `--user-agent chrome`: that string plus the client-hint and
               fetch-metadata headers Chrome sends with it

Loads are direct (no proxy), sequential, with a pause between them, and the
whole round is repeated `--passes` times so a page that flips is seen to flip.

    bench/.venv/bin/python bench/cost/ua_retest.py
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness.common import (  # noqa: E402
    RESULTS_DIR,
    load_average,
    log,
    machine_info,
    now_iso,
    ours_bin,
    ours_info,
    today,
    write_json,
)
from harness.netcheck import online, wait_until_online  # noqa: E402

REFUSED_ON_2026_11_11 = [
    "https://stackoverflow.com/questions/tagged/web-scraping",
    "https://stackoverflow.com/questions/2861/options-for-html-scraping",
    "https://arstechnica.com/",
    "https://www.reuters.com/",
    "https://www.amazon.com/dp/B08N5WRWNW",
    "https://www.etsy.com/c/jewelry",
    "https://www.realtor.com/",
    "https://www.cars.com/",
    "https://www.marketwatch.com/",
]

CHROME_UA = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/143.0.0.0 Safari/537.36"
)
IDENTITIES = {"honest": "honest", "chrome-ua": CHROME_UA, "chrome": "chrome"}
LOAD_TIMEOUT_S = 60
PAUSE_S = 2.0


def load(url: str, user_agent: str) -> dict:
    """One `perceo snapshot --json` load; the fields that say how the server answered."""
    command = [str(ours_bin()), "snapshot", url, "--level", "2", "--json", "--user-agent", user_agent]
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=LOAD_TIMEOUT_S, check=False)
    except subprocess.TimeoutExpired:
        return {"status": None, "error": f"timed out after {LOAD_TIMEOUT_S} s"}
    try:
        report = json.loads(done.stdout)
    except json.JSONDecodeError:
        return {"status": None, "error": done.stderr.strip()[-200:] or "no report"}
    if "error" in report:
        return {"status": report.get("status"), "error": report["error"][:200]}
    return {
        "status": report["status"],
        "title": report["title"][:80],
        "words": report["stats"]["words"],
        "user_agent_sent": report["user_agent"],
    }


def served(sample: dict) -> bool:
    status = sample.get("status")
    return status is not None and 200 <= status < 300


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--passes", type=int, default=3)
    parser.add_argument("--out", type=Path, default=RESULTS_DIR / f"ua-retest-{today()}.json")
    args = parser.parse_args()

    document = {
        "schema": 1,
        "generated_by": "bench/cost/ua_retest.py",
        "started_at": now_iso(),
        "machine": machine_info(),
        "perceo": ours_info(),
        "method": (
            "each page loaded directly, one at a time, once per identity per pass; "
            f"{args.passes} passes; {PAUSE_S} s between loads; served means a 2xx status"
        ),
        "identities": IDENTITIES,
        "load_before": load_average(),
        "pages": [],
    }
    pages = {url: {name: [] for name in IDENTITIES} for url in REFUSED_ON_2026_11_11}
    for number in range(1, args.passes + 1):
        for url in REFUSED_ON_2026_11_11:
            for name, user_agent in IDENTITIES.items():
                sample = load(url, user_agent)
                if sample.get("status") is None and not online():
                    # The network is down, not the site: wait it out and repeat the load.
                    wait_until_online()
                    sample = load(url, user_agent)
                pages[url][name].append(sample)
                log(f"ua-retest pass {number}: {name:9} {sample.get('status')} {url}")
                time.sleep(PAUSE_S)

    changed = []
    for url, by_identity in pages.items():
        statuses = {name: [sample.get("status") for sample in samples] for name, samples in by_identity.items()}
        served_all = {name: all(served(sample) for sample in samples) for name, samples in by_identity.items()}
        entry = {"url": url, "statuses": statuses, "served_every_pass": served_all, "samples": by_identity}
        document["pages"].append(entry)
        if not served_all["honest"] and (served_all["chrome-ua"] or served_all["chrome"]):
            changed.append(url)
    document["summary"] = {
        "pages": len(pages),
        "served_every_pass": {
            name: sum(1 for entry in document["pages"] if entry["served_every_pass"][name]) for name in IDENTITIES
        },
        "refused_honest_served_with_a_chrome_identity": changed,
    }
    document["finished_at"] = now_iso()
    document["load_after"] = load_average()
    write_json(args.out, document)
    log(f"ua-retest: wrote {args.out}")
    print(json.dumps(document["summary"], indent=1))
    for entry in document["pages"]:
        print(entry["url"], entry["statuses"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
