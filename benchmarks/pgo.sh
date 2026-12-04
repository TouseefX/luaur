#!/usr/bin/env bash
# Two-phase profile-guided build of `run_luau`.
#
# Phase 1 builds an instrumented binary and runs the benchmark suite through it,
# phase 2 rebuilds with the collected profile. PGO matters most for exactly what
# this port fights with: branch layout and block ordering in the interpreter's
# dispatch loop. Without it LLVM guesses which arm is hot and lays the loop out so
# that hot arms reach dispatch through a shared tail block.
#
# Usage: benchmarks/pgo.sh [profile]        (default: hyper)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE="${1:-hyper}"
OUT="${PGO_DIR:-$ROOT/target/pgo}"
RAW="$OUT/raw"
MERGED="$OUT/merged.profdata"

cd "$ROOT"
rm -rf "$RAW"; mkdir -p "$RAW"

echo "== phase 1: instrumented build ($PROFILE)"
RUSTFLAGS="-Cprofile-generate=$RAW" cargo build --profile "$PROFILE" --bin run_luau

BIN="${CARGO_TARGET_DIR:-$ROOT/target}/$PROFILE/run_luau"
[ -x "$BIN" ] || { echo "missing $BIN" >&2; exit 1; }

echo "== phase 1: training run"
for p in "$ROOT"/benchmarks/programs/*.lua; do
    LLVM_PROFILE_FILE="$RAW/%p-%m.profraw" "$BIN" "$p" >/dev/null 2>&1 || true
done

echo "== merging $(ls "$RAW" | wc -l) profiles"
PROFDATA="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/host: //p')/bin/llvm-profdata"
[ -x "$PROFDATA" ] || PROFDATA=llvm-profdata
"$PROFDATA" merge -o "$MERGED" "$RAW"/*.profraw

echo "== phase 2: optimised build"
RUSTFLAGS="-Cprofile-use=$MERGED" cargo build --profile "$PROFILE" --bin run_luau
echo "done: $BIN"
