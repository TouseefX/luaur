#!/bin/bash
# Run the full codegen conformance suite, one process per fixture (a trap in
# one fixture must not take the rest down), and print a pass/fail summary.
set -u
R=/home/user/luaur
cd "$R"
export LD_LIBRARY_PATH=/tmp/tc/lib PATH=/tmp/tc/bin:$PATH RUST_MIN_STACK=67108864
BIN=$(ls -t target/debug/deps/conformance_codegen_suite-* 2>/dev/null | grep -v '\.d$' | head -1)
[ -x "$BIN" ] || { echo "no suite binary; run .arena/build.sh" >&2; exit 1; }
[ -f /tmp/fixtures.txt ] || "$BIN" --list | sed 's/: test//' > /tmp/fixtures.txt
pass=0; failed=""
while read -r f; do
  [ -z "$f" ] && continue
  timeout 180 "$BIN" "$f" --exact >/dev/null 2>&1 && pass=$((pass+1)) || failed="$failed $f"
done < /tmp/fixtures.txt
echo "PASS=$pass/$(grep -c . /tmp/fixtures.txt)"
[ -n "$failed" ] && echo "FAILED:$failed"
