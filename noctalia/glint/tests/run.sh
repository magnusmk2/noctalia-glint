#!/bin/sh
# Plugin tests: pure-module unit tests, then widget and panel behaviour against stubs.
# Each behaviour run is one chunk: harness + glint.luau (inlined) + script + cases.
set -eu
dir=$(cd "$(dirname "$0")/.." && pwd)
cd "$dir"
luau tests/glint_test.luau
out=$(mktemp --suffix=.luau)
trap 'rm -f "$out"' EXIT
for pair in "widget.luau widget_cases.luau" "panel.luau panel_cases.luau"; do
  set -- $pair
  {
    cat tests/harness.luau
    echo 'local __T = (function()'
    grep -v '^--!strict' glint.luau | sed 's/^export type/type/'
    echo 'end)()'
    sed 's|^local T = require("./glint.luau")|local T = __T|' "$1"
    cat "tests/$2"
    echo 'if FAILS > 0 then error(FAILS .. " failure(s)") end'
    echo "print(\"$1: all passed\")"
  } > "$out"
  luau "$out"
done
