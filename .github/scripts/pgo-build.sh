#!/usr/bin/env bash
# Build run_luau instrumented, train it on the benchmark suite, and merge the
# result into $PGO/merged.profdata. Never fails: a missing profile just means
# the caller builds without one.
#
# Usage: pgo-build.sh   (reads $PGO and $EXTRA from the environment)
set -uo pipefail

say() { echo "::notice title=pgo::$*"; }
# The profiler must match rustc's LLVM: a distro llvm-profdata is often an older
# major and then rejects the raw profiles outright, e.g.
#   raw profile format version = 11; expected version = 10
# so prefer the toolchain's own copy (rustup component llvm-tools).
SYSROOT="$(rustc --print sysroot)"
BINDIR="$SYSROOT/lib/rustlib/$(rustc -vV | sed -n 's/host: //p')/bin"
PROFDATA=""
for cand in "$BINDIR/llvm-profdata" "$(command -v llvm-profdata || true)"; do
  [ -n "$cand" ] && [ -x "$cand" ] && PROFDATA="$cand" && break
done
if [ -z "$PROFDATA" ]; then
  PROFDATA="$(ls /usr/bin/llvm-profdata* /usr/lib/llvm-*/bin/llvm-profdata 2>/dev/null | head -1 || true)"
fi
say "profdata=${PROFDATA:-NOT FOUND}"
[ -n "$PROFDATA" ] || exit 0

say "phase 1: instrumented build"
if ! RUSTFLAGS="$EXTRA -Cprofile-generate=$PGO/raw" \
     cargo build --profile hyper --bin run_luau --locked > "$PGO/train-build.log" 2>&1; then
  say "instrumented build FAILED"
  sed -r 's/\x1b\[[0-9;]*[mK]//g' "$PGO/train-build.log" | tail -c 1200 | tr '\n' ' '
  echo
  exit 0
fi

say "training run"
for prog in benchmarks/programs/*.lua; do
  LLVM_PROFILE_FILE="$PGO/raw/${prog##*/}.profraw" \
    target/hyper/run_luau "$prog" > /dev/null 2>&1
done
n=$(find "$PGO/raw" -name '*.profraw' | wc -l)
say "training produced ${n} profiles"
[ "$n" -gt 0 ] || exit 0

say "merge"
# shellcheck disable=SC2086
"$PROFDATA" merge -o "$PGO/merged.profdata" $(find "$PGO/raw" -name '*.profraw') \
  > "$PGO/merge.log" 2>&1
rc=$?
say "merge rc=${rc} size=$(stat -c%s "$PGO/merged.profdata" 2>/dev/null || echo none)"
if [ "$rc" != 0 ] || [ ! -s "$PGO/merged.profdata" ]; then
  sed -r 's/\x1b\[[0-9;]*[mK]//g' "$PGO/merge.log" | head -4
  rm -f "$PGO/merged.profdata"
fi
exit 0
