#!/bin/sh
# Installs Perceo: downloads the binary for this machine, checks its SHA-256,
# puts it in ~/.local/bin and prints how to add it to Claude.
#
#   curl -fsSL https://raw.githubusercontent.com/Ali2191/perceo/main/install.sh | sh
#
# While the repository is private, use a GitHub login that may read it:
#
#   gh api -H 'Accept: application/vnd.github.raw' repos/Ali2191/perceo/contents/install.sh | sh
#
# Settings (environment variables):
#   PERCEO_VERSION       the release to install (default: the one below)
#   PERCEO_INSTALL_DIR   where the binary goes (default: ~/.local/bin)
#   PERCEO_DOWNLOAD_URL  a directory with the release's files, instead of GitHub
#
# It changes nothing else: no shell profile, no Claude configuration, no sudo.
set -eu

REPO="Ali2191/perceo"
DEFAULT_VERSION="v0.1.0-alpha.2"

say() { printf '%s\n' "$*"; }
fail() {
  printf 'perceo install: %s\n' "$*" >&2
  exit 1
}

# The release's name for this machine.
target() {
  system=$(uname -s)
  machine=$(uname -m)
  # A shell under Rosetta says x86_64 on an Apple Silicon Mac.
  if [ "$system" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
    machine=arm64
  fi
  case "$system-$machine" in
    Darwin-arm64) say aarch64-apple-darwin ;;
    Linux-x86_64) say x86_64-unknown-linux-gnu ;;
    *) fail "there is no binary for $system $machine yet (only macOS on Apple Silicon and Linux x86-64); build it from source, see the README" ;;
  esac
}

# download <file> <destination>: from GitHub as anyone, or with the GitHub
# CLI's login when the repository is private.
download() {
  if [ -n "${PERCEO_DOWNLOAD_URL:-}" ]; then
    curl -fsSL --connect-timeout 20 --max-time 900 -o "$2" "$PERCEO_DOWNLOAD_URL/$1" ||
      fail "cannot download $PERCEO_DOWNLOAD_URL/$1"
    return
  fi
  if curl -fsSL --proto '=https' --connect-timeout 20 --max-time 900 -o "$2" \
    "https://github.com/$REPO/releases/download/$version/$1" 2>/dev/null; then
    return
  fi
  if command -v gh >/dev/null 2>&1 &&
    gh release download "$version" --repo "$REPO" --pattern "$1" --output "$2" --clobber </dev/null; then
    return
  fi
  fail "cannot download $1 of $version. If the repository is still private you need access to it and the GitHub CLI, logged in (https://cli.github.com, then: gh auth login)"
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    fail "neither sha256sum nor shasum is installed, so the download cannot be checked"
  fi
}

main() {
  for tool in curl tar; do
    command -v "$tool" >/dev/null 2>&1 || fail "$tool is needed and not installed"
  done
  version=${PERCEO_VERSION:-$DEFAULT_VERSION}
  directory=${PERCEO_INSTALL_DIR:-${HOME:?HOME is not set}/.local/bin}
  # In its own command, so that a failure inside it ends the script.
  name=$(target)
  name="perceo-$version-$name"
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  trap 'exit 130' INT TERM

  say "Downloading $name"
  download "$name.tar.gz" "$work/$name.tar.gz"
  download SHA256SUMS "$work/SHA256SUMS"
  expected=$(awk -v file="$name.tar.gz" '$2 == file { print $1 }' "$work/SHA256SUMS")
  actual=$(sha256 "$work/$name.tar.gz")
  [ -n "$expected" ] || fail "SHA256SUMS does not list $name.tar.gz; nothing was installed"
  [ "$expected" = "$actual" ] ||
    fail "the checksum does not match (expected $expected, got $actual); nothing was installed"
  say "Checksum verified: $actual"

  tar -xzf "$work/$name.tar.gz" -C "$work"
  # Run it once before it replaces anything.
  installed=$("$work/$name/perceo" --version) ||
    fail "the binary does not run on this system (macOS 11 or newer, or Linux with glibc 2.35 or newer, is needed); nothing was installed"
  mkdir -p "$directory"
  directory=$(cd "$directory" && pwd)
  # Copied beside its place and renamed, so a running Perceo is never half overwritten.
  cp "$work/$name/perceo" "$directory/.perceo.new"
  chmod 755 "$directory/.perceo.new"
  mv -f "$directory/.perceo.new" "$directory/perceo"

  say "Installed $installed"
  say "       at $directory/perceo"
  say ""
  say "Claude Code, run once:"
  say ""
  say "  claude mcp add --scope user perceo -- \"$directory/perceo\" mcp"
  say ""
  say "Claude Desktop: Settings > Developer > Edit Config, add this, then restart it:"
  say ""
  say "  {"
  say "    \"mcpServers\": {"
  say "      \"perceo\": { \"command\": \"$directory/perceo\", \"args\": [\"mcp\"] }"
  say "    }"
  say "  }"
  say ""
  say "Then ask, for example: \"With perceo, open https://example.com and tell me what it says.\""
  say "To remove it: rm \"$directory/perceo\" and: claude mcp remove --scope user perceo"
}

main "$@"
