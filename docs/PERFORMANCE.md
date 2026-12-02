# Performance notes

How this port is measured against upstream C++ Luau, and what the remaining gap is
made of. Numbers below are wall-clock, best-of-N, on the 12 programs in
`benchmarks/programs/`, against upstream built with `-O3 -DNDEBUG -flto`.

## Running the comparison

```sh
./benchmarks/pgo.sh hyper          # two-phase PGO build into target/hyper/
LUAUR=target/hyper/run_luau ./benchmarks/compare.sh
```

`compare.sh` refuses to compare programs whose printed output differs, so a
speedup number is only reported for programs that also agree with C++.

## Where the time goes

The port is a 1:1 translation, and the interpreter's dispatch loop is where the
translation is least like the original. In C++, each opcode arm ends with its own
copy of "fetch next, jump". LLVM cannot do that for the Rust version: all 89 arms
end in `continue 'dispatch`, and it merges those into a **single shared tail
block**, so a hot instruction reaches the next opcode through three taken
branches instead of one, and every opcode funnels through the same indirect jump.

That single structural fact explains almost the whole remaining gap. Two things
have moved it:

1. **Giving an opcode its own dispatch site** (see the `LOP_FORNLOOP` fast path in
   `luau_execute.rs`). Re-dispatching `FORNLOOP` from a small block in front of
   the big `match` makes the compiler emit the next-instruction test inline.
   `fornum` went 205ms → ~100ms, i.e. at parity with C++.

2. **PGO** (`benchmarks/pgo.sh`). Profile data fixes block layout and branch
   ordering directly, which is the same problem, so it helps broadly rather than
   one opcode at a time.

### Fragility warning

The per-opcode approach works only while the hot block stays tiny. LLVM picks
between a compare chain and a jump table based on the number of cases; add a
second or third opcode and it switches to a jump table, at which point the win
disappears **and** the extra compare is charged to every other opcode. Empirically:

- a one-opcode block (`FORNLOOP`) helps;
- adding `ADDK`, `JUMPBACK`, `JUMPIFLT`, `GETIMPORT`, … to the same block, or a
  second block, reliably regresses the geomean even when it helps its own
  benchmark (measured: `m_while` 307ms → 146ms while the suite went 0.941x → 0.873x).

So: **always score the whole suite, not the program you are optimising.** Several
plausible-looking dispatch changes here were locally good and globally bad.

## Things that were tried and did not help

- Splitting the interrupt check, cold-splitting slow paths, hoisting `continue_op`
  out of the dispatch head: noise.
- Per-arm `HOT_DISPATCH!` macro expansion: LLVM tail-merges the duplicated sites
  back into 4 indirect jumps.
- `if`/`else` ladders in place of `match`: flattened back into jump tables.

## Measuring honestly

The sandbox has 2 cores. A stray process (including a killed `cargo test` binary)
inflates every number and looks exactly like a codegen regression — check
`ps aux --sort=-%cpu` before trusting a bad result. Run-to-run variance on the
geomean is roughly ±0.02x, so treat differences smaller than that as noise.

## Status

12-program geometric mean vs C++ Luau: **0.93x** (as of the `luaL_sandbox` fix).
Already at or above parity: `strings`, `tablesort`, `tableheavy`, `closureheavy`,
`coroutineheavy`, `stringops`, `fornum`. Remaining outliers are the numeric
tight-loop programs (`mandel`, `nbody`, `fib`), which are dominated by the
multi-opcode dispatch shape described above.
