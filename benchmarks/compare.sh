#!/usr/bin/env bash
# Direct luaur-vs-upstream-C++-Luau wall-clock comparison on benchmarks/programs.
#
#   ./compare.sh                     # all programs, best-of-3
#   ./compare.sh fib nbody           # a subset
#   RUNS=5 ./compare.sh              # more repetitions
#   LUAUR=/path/to/luaur CPP=/path/to/luau ./compare.sh
#
# Prints per-program: luaur ms, C++ Luau ms, speedup (C++/luaur, >1 = luaur faster)
# and a geometric-mean speedup across the set. Both engines' checksums must agree.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
PROGDIR="$HERE/programs"
[ -n "${LUAUR:-}" ] || LUAUR="$HERE/../target/hyper/run_luau"
[ -x "$LUAUR" ] || LUAUR="$HERE/../target/release/run_luau"
CPP="${CPP:-/tmp/luau-cpp/luau}"
RUNS="${RUNS:-3}"
PROGS=("$@")
if [ ${#PROGS[@]} -eq 0 ]; then
  PROGS=(fib nbody mandel matmul tablesort strings fornum callheavy tableheavy coroutineheavy closureheavy stringops)
fi
now() { date +%s%N; }
ms() { echo $(( ($1) / 1000000 )); }
printf '%-15s %10s %10s %9s\n' program luaur_ms cpp_ms speedup
ratios=()
for p in "${PROGS[@]}"; do
  f="$PROGDIR/$p.lua"
  [ -f "$f" ] || { echo "skip $p (no file)"; continue; }
  outa=$("$LUAUR" "$f" 2>&1); outb=$("$CPP" "$f" 2>&1)
  if [ "$outa" != "$outb" ]; then
    printf '%-15s CHECKSUM MISMATCH: luaur=%q cpp=%q\n' "$p" "$outa" "$outb"
    continue
  fi
  # Interleave the two engines and take each one's best. Measuring all runs of
  # one binary and then all runs of the other lets cache state, frequency scaling
  # and background load land differently on each, which showed up here as a ~25%
  # swing on identical work. Interleaving makes both see the same conditions.
  ba=999999999; bb=999999999
  for i in $(seq "$RUNS"); do
    s=$(now); "$LUAUR" "$f" >/dev/null 2>&1; e=$(now); t=$(ms $((e-s))); [ "$t" -lt "$ba" ] && ba=$t
    s=$(now); "$CPP" "$f" >/dev/null 2>&1; e=$(now); t=$(ms $((e-s))); [ "$t" -lt "$bb" ] && bb=$t
    # second interleaved pass in the opposite order removes residual ordering bias
    s=$(now); "$CPP" "$f" >/dev/null 2>&1; e=$(now); t=$(ms $((e-s))); [ "$t" -lt "$bb" ] && bb=$t
    s=$(now); "$LUAUR" "$f" >/dev/null 2>&1; e=$(now); t=$(ms $((e-s))); [ "$t" -lt "$ba" ] && ba=$t
  done
  [ "$ba" -lt 1 ] && ba=1
  r=$(python3 -c "print(f'{ $bb/$ba:.3f}')")
  ratios+=("$r")
  printf '%-15s %10s %10s %9s\n' "$p" "$ba" "$bb" "$r"
done
python3 - "$@" <<PY
import math
r = [float(x) for x in "${ratios[*]}".split()]
if r:
    gm = math.exp(sum(math.log(x) for x in r)/len(r))
    print(f"\ngeometric-mean speedup vs C++ Luau: {gm:.3f}x  (>1 = luaur faster)")
PY
