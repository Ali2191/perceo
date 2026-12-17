#!/usr/bin/env bash
# Reruns every benchmark under the 14 Dec 2026 rules, in one run, on one
# network, and writes raw JSON to bench/results/ (commit it with the summary).
#
#   checks   the fixtures' invisibility (safety/check.py) and the tasks'
#            doability (tasks/check.py) in the pinned Chrome
#   safety   100 hidden-injection fixtures, every engine, 5 passes
#   tasks    30 scripted MCP tasks, ours and Obscura, cold and warm, 5 passes
#   tokens   30 in-sample pages and the 44-page hold-out (hash checked), every
#            engine, 5 passes; ours again with page JavaScript
#   fp       hidden-text false positives on the 98 real-world pages
#   refs     reference stability on the 98 pages, every engine with references
#   cost     the 98 pages: bytes, time-to-ready (median, p95), memory; Obscura,
#            Moli, Chrome and ours, 5 passes; ours again with page JavaScript
#
# Usage:
#   bench/run-all.sh                 every step above
#   bench/run-all.sh <step>...       only these, by the names at the bottom
#
# Two steps run only when they are named, holdout2 and holdout3: the second
# and third sets of unseen pages. This project reads each set once with a
# version it makes a claim about; to check that claim, name the step.
#
# A step that fails is reported and the others still run; the exit status is
# non-zero if any failed. Takes several hours. Written for macOS's bash 3.2.
set -uo pipefail

bench="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(dirname "$bench")"
py="$bench/.venv/bin/python"
day="$(date +%Y-%m-%d)"
out="$bench/results"
failed=""
wanted=" $* "
known=""

# step <name> <command>...: runs it if it was named, or if none was.
step() {
  local name="$1"
  shift
  known="$known $name"
  case "$wanted" in
    *" $name "*) ;;
    "  ") ;;
    *) return 0 ;;
  esac
  echo "run-all: $(date +%H:%M:%S) $name"
  if ! "$@"; then
    echo "run-all: $name FAILED" >&2
    failed="$failed $name"
  fi
}

step setup bash "$bench/setup.sh"
step build cargo build --quiet --release --manifest-path "$repo/Cargo.toml" -p perceo-cli
step check-fixtures "$py" "$bench/agent/safety/check.py"
step check-tasks "$py" "$bench/agent/tasks/check.py"
step safety "$py" "$bench/agent/safety/run.py" --runs 5 --out "$out/agent-safety-$day.json"
step tasks "$py" "$bench/agent/tasks/run.py" --runs 5 --out "$out/agent-tasks-$day.json"
step tokens "$py" "$bench/agent/tokens/run.py" --runs 5 --out "$out/agent-tokens-$day.json"
step tokens-js "$py" "$bench/agent/tokens/run.py" --runs 5 --engine ours --ours-javascript \
  --out "$out/agent-tokens-$day-ours-js.json"
step holdout "$py" "$bench/agent/tokens/run.py" --runs 5 --corpus holdout --out "$out/agent-tokens-holdout-$day.json"
step holdout-js "$py" "$bench/agent/tokens/run.py" --runs 5 --corpus holdout --engine ours --ours-javascript \
  --out "$out/agent-tokens-holdout-$day-ours-js.json"
step false-positives "$py" "$bench/agent/safety/false_positives.py" --out "$out/safety-false-positives-$day.json"
step refs "$py" "$bench/agent/refs.py" --out "$out/agent-refs-$day.json"
step cost "$py" "$bench/cost/run.py" --runs 5 --engines obscura,moli,chrome,ours --out "$out/cost-$day.json"
step cost-js "$py" "$bench/cost/run.py" --runs 5 --engines ours --ours-javascript --out "$out/cost-$day-ours-js.json"

# Only by name (see above).
if [ $# -gt 0 ]; then
  for set in holdout2 holdout3; do
    step "$set" "$py" "$bench/agent/tokens/run.py" --runs 5 --corpus "$set" --engine obscura,moli,ours \
      --out "$out/agent-tokens-$set-$day.json"
  done
fi

for name in "$@"; do
  case "$known " in
    *" $name "*) ;;
    *)
      echo "run-all: there is no step $name; the steps are:$known" >&2
      failed="$failed $name"
      ;;
  esac
done

if [ -n "$failed" ]; then
  echo "run-all: failed:$failed" >&2
  exit 1
fi
echo "run-all: $(date +%H:%M:%S) done"
