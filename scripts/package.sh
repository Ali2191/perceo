#!/bin/sh
# Packs target/release/perceo for a release, after checking that it works.
# Usage: scripts/package.sh <target triple> <version tag>   (writes dist/)
set -eu
cd "$(dirname "$0")/.."
target=${1:?a target triple is needed}
version=${2:?a version tag is needed}
binary=target/release/perceo
name="perceo-$version-$target"

case "$("$binary" --version)" in
  "perceo ${version#v} "*) ;;
  *) echo "package: $binary is $("$binary" --version), not $version" >&2; exit 1 ;;
esac
[ "$("$binary" eval '[1,2,3].map(n => n * n).join(" ")')" = "1 4 9" ] || { echo "package: V8 does not run" >&2; exit 1; }
# The MCP server answers a client: every tool is listed.
tools=$({
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"package","version":"0"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  sleep 2
} | "$binary" mcp)
for tool in open snapshot find extract click fill press_key scroll wait_for_text close; do
  case "$tools" in
    *"\"name\":\"$tool\""*) ;;
    *) echo "package: the MCP server does not list $tool" >&2; exit 1 ;;
  esac
done

rm -rf "dist/$name"
mkdir -p "dist/$name"
cp "$binary" LICENSE NOTICE README.md "dist/$name/"
python3 scripts/third_party_licences.py "$target" > "dist/$name/THIRD-PARTY-LICENCES.txt"
COPYFILE_DISABLE=1 tar -czf "dist/$name.tar.gz" -C dist "$name"
rm -rf "dist/${name:?}"
echo "dist/$name.tar.gz"
