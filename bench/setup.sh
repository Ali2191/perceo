#!/usr/bin/env bash
# Fetches everything the benchmarks need into bench/.cache (gitignored):
#   - Obscura's benchmark suite at a pinned commit
#   - the official Obscura release binaries for this platform (sha256 verified)
#   - Chrome for Testing at a pinned version (sha256 verified)
#   - a Python virtualenv with the harness dependencies
#   - the `timev` peak-memory helper
#
# Nothing is installed system-wide. Safe to re-run: finished steps are skipped.
# Written for the bash 3.2 that macOS ships.
set -euo pipefail

main() {
  local bench_dir cache
  bench_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  cache="$bench_dir/.cache"
  # shellcheck source=versions.env
  . "$bench_dir/versions.env"

  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  if [ "$os" != "Darwin" ] || [ "$arch" != "arm64" ]; then
    echo "setup: pins in versions.env are for macOS on Apple Silicon; this host is $os $arch." >&2
    echo "setup: add the matching Obscura and Chrome assets to versions.env first." >&2
    exit 1
  fi

  local tool
  for tool in git curl shasum tar unzip python3 cargo; do
    command -v "$tool" >/dev/null 2>&1 || { echo "setup: missing required tool: $tool" >&2; exit 1; }
  done

  mkdir -p "$cache/downloads"
  fetch_suite "$cache"
  fetch_obscura "$cache" no-render "$OBSCURA_NO_RENDER_ASSET" "$OBSCURA_NO_RENDER_SHA256"
  fetch_obscura "$cache" default "$OBSCURA_DEFAULT_ASSET" "$OBSCURA_DEFAULT_SHA256"
  fetch_chrome "$cache"
  make_venv "$bench_dir"
  build_timev "$bench_dir"

  echo "setup: done"
  echo "  suite:   $cache/obscura-benchmark @ $OBSCURA_BENCH_COMMIT"
  echo "  obscura: $cache/obscura/$OBSCURA_TAG/{no-render,default}/obscura"
  echo "  chrome:  $(chrome_binary "$cache")"
}

# download <url> <dest> <sha256>: downloads to a temp file, verifies, then moves
# into place, so an interrupted or tampered download never looks complete.
download() {
  local url="$1" dest="$2" want="$3" tmp got
  if [ -f "$dest" ]; then
    got="$(shasum -a 256 "$dest" | awk '{print $1}')"
    [ "$got" = "$want" ] && return 0
    echo "setup: $dest has the wrong checksum, downloading again" >&2
    rm -f "$dest"
  fi
  tmp="$dest.part"
  echo "setup: downloading $url"
  # A stalled transfer (under 1 KB/s for 30 s) is aborted and resumed from where
  # it stopped, at most 8 times; the checksum below guards the joined result.
  local attempt=1
  until curl --fail --location --silent --show-error --connect-timeout 20 \
    --speed-limit 1024 --speed-time 30 --continue-at - --output "$tmp" "$url"; do
    if [ "$attempt" -ge 8 ]; then
      echo "setup: giving up on $url after $attempt attempts" >&2
      exit 1
    fi
    attempt=$((attempt + 1))
    echo "setup: transfer interrupted, resuming (attempt $attempt of 8)" >&2
  done
  got="$(shasum -a 256 "$tmp" | awk '{print $1}')"
  if [ -z "$want" ]; then
    rm -f "$tmp"
    echo "setup: no sha256 pinned for $url (downloaded file hashes to $got)." >&2
    echo "setup: check that value against the publisher, add it to versions.env and re-run." >&2
    exit 1
  fi
  if [ "$got" != "$want" ]; then
    rm -f "$tmp"
    echo "setup: checksum mismatch for $url" >&2
    echo "  expected $want" >&2
    echo "  got      $got" >&2
    exit 1
  fi
  mv "$tmp" "$dest"
}

fetch_suite() {
  local cache="$1" dir="$1/obscura-benchmark" head=""
  if [ -d "$dir/.git" ]; then
    head="$(git -C "$dir" rev-parse HEAD 2>/dev/null || true)"
  fi
  if [ "$head" = "$OBSCURA_BENCH_COMMIT" ]; then
    return 0
  fi
  echo "setup: fetching obscura-benchmark @ $OBSCURA_BENCH_COMMIT"
  rm -rf "$dir"
  mkdir -p "$dir"
  git -C "$dir" init --quiet
  git -C "$dir" remote add origin "$OBSCURA_BENCH_REPO"
  git -C "$dir" fetch --quiet --depth 1 origin "$OBSCURA_BENCH_COMMIT"
  git -C "$dir" -c advice.detachedHead=false checkout --quiet FETCH_HEAD
}

fetch_obscura() {
  local cache="$1" variant="$2" asset="$3" sha="$4"
  local dir="$cache/obscura/$OBSCURA_TAG/$variant"
  if [ -x "$dir/obscura" ] && [ -f "$dir/.sha256" ] && [ "$(cat "$dir/.sha256")" = "$sha" ]; then
    return 0
  fi
  download "https://github.com/h4ckf0r0day/obscura/releases/download/$OBSCURA_TAG/$asset" \
    "$cache/downloads/$OBSCURA_TAG-$asset" "$sha"
  rm -rf "$dir"
  mkdir -p "$dir"
  tar -xzf "$cache/downloads/$OBSCURA_TAG-$asset" -C "$dir"
  if [ ! -x "$dir/obscura" ]; then
    # Some archives wrap the binaries in a top-level directory.
    local found
    found="$(find "$dir" -type f -name obscura -perm -u+x | head -n 1)"
    [ -n "$found" ] || { echo "setup: no obscura binary inside $asset" >&2; exit 1; }
    mv "$(dirname "$found")"/* "$dir"/
  fi
  printf '%s' "$sha" >"$dir/.sha256"
}

chrome_binary() {
  echo "$1/chrome/$CHROME_VERSION/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
}

fetch_chrome() {
  local cache="$1" dir="$1/chrome/$CHROME_VERSION"
  if [ -x "$(chrome_binary "$cache")" ]; then
    return 0
  fi
  download "https://storage.googleapis.com/chrome-for-testing-public/$CHROME_VERSION/mac-arm64/$CHROME_ASSET" \
    "$cache/downloads/$CHROME_VERSION-$CHROME_ASSET" "$CHROME_SHA256"
  rm -rf "$dir"
  mkdir -p "$dir"
  unzip -q "$cache/downloads/$CHROME_VERSION-$CHROME_ASSET" -d "$dir"
  [ -x "$(chrome_binary "$cache")" ] || { echo "setup: Chrome binary missing after unzip" >&2; exit 1; }
}

make_venv() {
  local bench_dir="$1" venv="$1/.venv"
  if [ ! -x "$venv/bin/python" ]; then
    echo "setup: creating $venv"
    python3 -m venv "$venv"
  fi
  # `python -m pip` guarantees the venv's own pip (see ~/.claude/LESSONS.md, 2026-10-27).
  "$venv/bin/python" -m pip install --quiet --disable-pip-version-check \
    --requirement "$bench_dir/requirements.txt"
}

build_timev() {
  local bench_dir="$1"
  echo "setup: building timev"
  cargo build --quiet --release --manifest-path "$bench_dir/../Cargo.toml" -p perceo-bench-timev
}

main "$@"
