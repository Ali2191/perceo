# Hold-out set (14 Dec 2026 rule 2)

44 pages and 107 questions in the format of `bench/agent/tokens/corpus.json`,
written on 15 Dec 2026 before any hold-out result was seen. They are for
measuring, never for tuning `find` or `extract`: answers-present is reported
for the in-sample corpus and for this set separately.

The file was kept out of the repository until its first recorded run (15 Dec
2026, `bench/RESULTS.md` section 13), so that work on `find` and `extract`
could not look at it. It is committed here since that run as `corpus.json`.
**It is now spent as a hold-out:** anyone tuning `find` or `extract` can see
it, so a later claim about pages it was not tuned on needs a new set. Its
sha256, committed before any run:

```
3fb0433c9ca3663c3600c6b314787356a0f913ace9ca9e2eebfcf68d9b6b32ef  corpus.json
```

How it was written: questions about stable facts on each page, none of the
pages in the in-sample corpus or the 98 real-world pages. Each answer was then
checked to be present in the pinned headless Chrome's rendering (the same
reference the tokens track uses) by a script that printed only present or
absent per answer. Five answers were missing and their questions were
replaced before hashing (npmjs.com served Chrome a challenge page, so it was
swapped for rubygems.org and pkg.go.dev; info.cern.ch did not load, so the
W3C archive copy of the same page is used).

The run checks the hash and refuses a file that does not match.
