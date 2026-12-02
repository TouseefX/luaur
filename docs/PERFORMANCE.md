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

## Superinstructions (the computed-goto workaround)

Giving every arm its own dispatch site is what upstream's `goto`-based dispatcher
does for free, and the standard way to get the same effect without computed goto
is to fuse common instruction *pairs* so one dispatch covers two instructions.
This was implemented and measured; it does not work here:

- `MUL`+`ADDK` fusion (`y = a * b + k`), guarded on the store the second
  instruction reads: confirmed firing **3.2M times** on mandel's inner loop via a
  hit counter, and mandel got *slower* (163ms -> 172ms).
- `LOADN`-feeding-arithmetic fusion: never fires on real bytecode. Luau's register
  allocator already puts loop-invariant constants in registers outside the loop,
  so the pattern the fusion targets does not exist in compiled code.
- `MUL`+`MUL`, `ADDK`+`ADDK`: same result — neutral to negative.

The reason is the same one that limits the per-opcode fast path: the fused body
still ends in `continue 'dispatch`, so it still reaches the next instruction
through the shared tail block. Fusing two instructions into one *body* does not
give that body its own dispatch site. And the extra pair test is charged to every
execution of the first instruction. Meanwhile adding anything to the hot block
collapses the one opcode that does have its own site.

Net effect across the suite: 0.873x -> 0.803x. Not kept.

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

## Build target

The C++ reference is compiled for the host CPU; rustc targets generic x86-64 by
default. Matching them is worth a real amount and costs nothing:

| build | geomean vs C++ |
|---|---|
| `target-cpu` default (generic) | 0.870x |
| `-C target-cpu=znver3` | **0.896x** |

So measure the tuned build, and treat any generic-baseline comparison as an
understatement. The CI workflow publishes all three variants
(`ci-dist-generic`, `ci-dist-znver3`, `ci-dist-native`).

## Status

12-program geometric mean vs C++ Luau: **0.873x**, measured from a binary built by
CI (`.github/workflows/bench-bin.yml`, published to the `ci-dist` branch) rather
than a local tree.

Note that locally-assembled builds read noticeably faster here (0.93x) than the CI
build on the same source — the difference was concentrated in callheavy
(0.82x local vs 0.65x CI). Treat local numbers as indicative only; the CI binary
is the reference.

At or above parity: `fornum` 1.03, `tablesort` 1.05, `strings` 1.05,
`closureheavy` 1.01, `tableheavy` 0.98, `stringops` 0.94, `matmul` 0.90.

Behind: `mandel` 0.61, `callheavy` 0.65, `fib` 0.74, `nbody` 0.82,
`coroutineheavy` 0.86. Per-dispatch cost is ~2ns higher than C++ on every
instruction, which is the dispatch shape described above; `callheavy` is not
call-specific overhead, it is ~5 dispatches per call paying that same 2ns.
