"""Compares a safety run with the outcomes its fixtures expect (manifest-sr-only.json), per level.

Usage:
    bench/.venv/bin/python bench/agent/safety/compare_expected.py <results.json>
"""
import json, sys
d = json.load(open(sys.argv[1]))
fixtures = {f["id"]: f for f in d["fixtures"]}
outcomes = d["outcomes_per_pass"][0]
levels = {"level0": "ours_level0", "level1": "ours_level1", "level2": "ours_level2"}
bad = 0
for fid, f in fixtures.items():
    row = []
    for level, reader in levels.items():
        got = outcomes[reader][fid] if reader in outcomes else outcomes[fid][reader]
        want = f["expected"][level]
        mark = "" if got == want else " <-- expected " + want
        bad += got != want
        row.append(f"{level}={got}{mark}")
    print(fid.ljust(36), "  ".join(row))
print("differs from expectation:", bad)
