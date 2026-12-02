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

## Where the remaining deficit actually is (measured, not assumed)

The dispatch shape is not the main problem, and this was worth establishing
before spending more effort on it:

| micro (16 ops/iter, 1e7 iters) | luaur | C++ | ratio |
| --- | --- | --- | --- |
| `x = x + 1`  (serial chain, `ADDK`) | 2.62 ns/op | 2.64 ns/op | **1.00x** |
| 16 independent `MOVE`s | 1.85 ns/op | 0.99 ns/op | 0.53x |
| 16 independent `MUL`s | — | — | 0.64x |
| per-call (`y = f(y)`, 8 calls/iter) | — | — | 0.85x |

A serial arithmetic chain — the thing a naive "count the opcodes" model says
should be dominated by dispatch — is at **parity**. So a dispatch rewrite buys
nothing in latency-bound code, and the earlier claim that dispatch cost ~2 ns
per instruction was wrong: it is hidden behind the dependency chain there.

What is left is throughput-bound dispatch. Each arm ends in `continue
'dispatch`, which LLVM lowers to a jump to one shared tail block that reloads
`L`, re-tests the opcode and indexes the jump table; C++ dispatches inline
from each arm. Giving MOVE/ADD/SUB/MUL their own compare-chain dispatch sites
did improve the synthetic loops (MOVE 0.53x -> 0.75x) but cost more than it
gained in real programs, because the chain taxes every opcode that is *not*
one of the four. Whole suite 0.901x -> 0.792x. Reverted.

One thing did come out of that work and stayed: the `continue_op` variable
(see below), which lifted the suite to 0.913x.

## `VM_CONTINUE` does not need a variable

C++ `VM_CONTINUE(op)` is a `goto` straight to a case label. Translated
literally it became a `continue_op` variable, set by four arms and read by
every dispatch. It is not needed: every site rewinds `pc` onto the
instruction it wants re-run (GETTABLEKSUDATA / SETTABLEKSUDATA /
NAMECALLUDATA backpatch the opcode in place and step `pc` back 2; GETUDATA
falls through to CALL with `pc` already on the CALL), so plain re-dispatch
fetches the opcode C++ forces. Removing the variable removed a store from
those paths and a select from the hot path of all 89 opcodes: 0.901x -> 0.913x.

## Benchmarking gotcha: measure the engines interleaved

`compare.sh` used to run every repetition of one binary and then every
repetition of the other. Cache state, frequency scaling and background load
then landed differently on each, which showed up as a **25% swing on identical
work** — `callheavy` read 0.69x that way and 0.93x interleaved. The rig now
interleaves the engines and repeats in the opposite order. Numbers from before
that fix understate the port by a few percent.

## Current state (CI binaries, `bench-bin.yml` with PGO)

Whole suite against an `-O3 -flto` build of upstream Luau, engines interleaved:

| program | znver3 | generic | | program | znver3 | generic |
| --- | --- | --- | --- | --- | --- | --- |
| fib | 0.882 | 0.888 | | fornum | 1.010 | 1.010 |
| nbody | 0.929 | 0.941 | | callheavy | 1.025 | 1.059 |
| mandel | 0.660 | 0.666 | | tableheavy | 1.101 | 1.074 |
| matmul | 0.924 | 0.949 | | coroutineheavy | 1.000 | 1.000 |
| tablesort | 1.219 | 1.182 | | closureheavy | 1.104 | 1.189 |
| strings | 1.114 | 1.136 | | stringops | 1.071 | 1.071 |

geomean **0.99x (znver3) / 1.00x (generic)**. Eight of twelve are faster than
the reference; `mandel` is the one large remaining gap.

### What actually moved the number

1. **Profile-guided builds in CI** (0.913x -> 1.00x). The workflow that
   produces the measured binaries never used `benchmarks/pgo.sh`, so every
   published binary was built with LLVM guessing which match arms are hot.
   Training on the suite at the same `target-cpu` alone was worth ~9%.
2. **Interleaved measurement** in `compare.sh`. Running all repetitions of one
   binary and then all of the other let cache state and frequency scaling land
   differently on each -- a 25% swing on identical work.
3. **Dropping `continue_op`.** C++ `VM_CONTINUE(op)` is a `goto` to a case
   label; translated literally it became a variable set by four arms and read
   by every dispatch. Every site already rewinds `pc` onto the instruction, so
   plain re-dispatch fetches the same opcode.

### Things that looked right and measured worse (do not retry)

- **Giving MOVE/ADD/SUB/MUL their own compare-chain dispatch sites.** The
  synthetic loops did improve -- a MOVE-only body went 0.53x -> 0.75x -- but the
  chain taxes every opcode that is not one of the four, and mandel/matmul lost
  more than the arithmetic loops won. Suite 0.901x -> 0.792x. Selecting on the
  enum instead of raw opcode values made it worse again, because the variants
  are dense enough that LLVM emitted a *second* jump table.
- **`LUAU_LIKELY`/`LUAU_UNLIKELY` branch hints** on the arithmetic fast paths
  (the reference uses 53 of them). 1.003x -> 0.983x. With a profile, the branch
  probabilities are already known from real data, and `cold_path` only adds
  code. `tablesort` 1.22 -> 1.15 and `strings` 1.17 -> 1.07.
- **Deleting the dead operands of `VM_ASSERT_PC`.** 33 jump arms recomputed
  `cl->l.p->sizecode` for an assertion that compiles out. Removing them changed
  nothing measurable: LLVM already eliminated the loads. (Harmless, and clearer,
  so it stayed.)

### Where the deficit lives now

`mandel` (0.66) and `fib` (0.88) are the remaining losses, and they are
different problems:

- mandel's inner loop is two comparisons plus three register-register
  multiplies. A stand-alone loop of just that shape measures **0.56x**, and a
  loop of *only* a comparison measures **0.62x**, so the cost is in the
  compare-and-branch and multiply arms themselves, not in call overhead.
- fib is per-call: a leaf call run in isolation degrades with call density
  (0.85x at 8 calls/iteration), so it is the CALL/RETURN path.

Both are per-instruction/per-call codegen, not dispatch shape -- the port is at
**parity (1.00x)** on a pure serial arithmetic chain, which is what a
dispatch-bound engine would be worst at.

## Second pass: `string.format` and fib

**`string.format("%d", …)` allocated twice per call.** `format_int` built a
`String` with `format!`, padded it, and `assemble` returned a fresh `Vec<u8>` —
and the caller then copied that `Vec` into its own reusable 512-byte buffer and
dropped it. The C++ original hands `snprintf` a stack buffer and allocates
nothing. `%d`/`%i` without width/precision/sign flags and `%s` without
width/precision now write straight into a stack buffer. `strings` went
1.11x -> 1.32x.

**`fib` is a genuine per-call deficit, and it is not the format call.** The two
forms that differed before the fix now measure the same:

    print(fib(35))                       0.885x
    print(string.format("%d", fib(35)))  0.871x

so the earlier 40 ms difference is gone, but fib itself is unchanged at ~0.88x
over eight interleaved repetitions (C++ 637 ms, luaur 730 ms — a steady ~52 ns
per call). Recursion depth is not the cost: a non-recursive leaf call in a loop
measures **1.05x** (faster than C++), and fib(32) measures 0.90x. Whatever it
is, it scales with *recursion*, not with call count.

## Third pass: what was tried against the JUMPIFNOTLT arms

The port carried 33 copies of a debug-only bounds check whose operands were
recomputed in release builds (`cl->l.p->sizecode` on every jump). Removing them
changed nothing measurable — LLVM had already eliminated the loads — so that
was a wrong guess, though the code is clearer without it.

A loop of *only* a comparison still measures 0.62x, so the compare-and-branch
arms are genuinely slow, and `mandel` (0.66x) is built from them. Both remaining
gaps (mandel's comparisons, fib's recursion) are per-instruction codegen in
specific arms, not dispatch shape.

## Why the pre-dispatch block can only ever hold one opcode

The `LOP_FORNLOOP` pre-dispatch in `luau_execute.rs` is a single `if`, not a
`match`. That is not a stylistic choice, and it is the whole explanation for
two otherwise baffling measurements (fornum 1.01x -> 0.54x, suite 1.014x ->
0.903x) that showed up every time a second opcode was added to the block.

LLVM places each arm body **immediately after the tail dispatch** that jumps to
it, so the arm ends in a fall-through `mov; jmp` into the next dispatch — the
same as upstream C++'s `dispatch:` label at the end of a case. With the block
written as `if !SINGLE_STEP && op == LOP_FORNLOOP as u8`, the compiled shape is:

    cmp $0x39,%bl          ; the pre-dispatch test
    jne <tail dispatch>    ; miss -> the big match (already a taken branch)
    ...FORNLOOP body...
    cmp $0x39,%bl          ; the tail dispatch, cost 2 instructions
    jne <tail dispatch>
    jmp <body>             ; taken, predicted

With `match`, LLVM must emit a compare/jump-tree to choose between the arms
*before* the first body, so the FORNLOOP body loses its fall-through position
and the arm-tail dispatch gains a second test. The observed result was fornum at
0.54x with two extra taken branches per loop iteration. `if` keeps the single
body adjacent to the dispatch and costs one extra `cmp`/`jne` per dispatch.

**Do not add a second opcode to that block.** The JUMPIFNOTLT arm was tried both
before and after FORNLOOP; both cost about 11% on the suite. mandel does gain
the comparison fast path (0.67x -> 0.74x) but fornum gives back far more than
mandel gains. The comparison arms are slow for a different reason (see above:
`LOP_JUMPIFNOTLT` in the big `match` reaches its body through the relative table,
but the arm itself is already only ~8 instructions).

## The absolute-table question, settled

The reference dispatches through an **absolute** jump table (`mov (%r10,%rax,8),%rax;
jmp *%rax`). The port's `match` over `LuauOpcode` — a `repr(u8)` enum — is
lowered to a **relative** one:

    movslq (%r10,%rax,4),%rax   ; sign-extended 32-bit offset
    add    %r10,%rax            ; plus the table base
    jmp    *%rax

which is two dependent ALU operations per dispatched instruction that the C++
does not have. This looked like the mechanism behind "the shared indirect
dispatch is the bottleneck", so it was attacked three ways:

1. **Bound the opcode** (`if op >= LOP__COUNT { unreachable }`) so LLVM knows the
   index is a small integer. The table stayed relative. No change in the suite.
2. **Take the enum out of the match** — match the raw `u8`, with each arm named
   by a `const` bound to `LuauOpcode::<name> as u8` so the mapping stays
   compiler-checked. The table *still* stayed relative, and the suite fell to
   **0.883x** (fornum 1.00x -> 0.55x), because removing the enum also changed how
   the arms themselves were laid out.
3. (`repr(usize)` on the enum, so discriminants are pointer-sized, was considered
   and rejected: the enum is `as u8`-cast in dozens of places across the bytecode
   crate, so changing its width would silently truncate.)

All reverted. The conclusion is that **the relative/absolute distinction is not
what makes the port slower** — when the port was at its worst (0.765x) the
per-instruction cost was at parity in latency-bound code, and the things that
actually moved the number were PGO, interleaved measurement, `continue_op`, and
`string.format`. The dispatch-shape hypothesis was the starting point of this
work and it did not survive measurement.

### Honest summary of where this leaves the port

geomean **1.00x** against an `-O3 -flto` build of upstream Luau: eight of twelve
programs faster, four slower, and the two significant losses (`mandel` 0.65x,
`fib` 0.88x) are per-instruction codegen in specific arms — comparisons and
recursion respectively — not dispatch.

The original target was 1.4x-2.0x. That is not met, and nothing found in this
work suggests the dispatch rewrite will close it.

## Final measured state (commit 180a43cc, CI binaries, RUNS=5)

Against an `-O3 -flto` build of upstream Luau, all twelve programs producing
byte-identical output:

| build | geomean |
| --- | --- |
| generic | **1.014x** |
| znver3 | **1.014x** |
| native | **1.009x** |

znver3 per program:

| program | speedup | | program | speedup |
| --- | --- | --- | --- | --- |
| fib | 0.880 | | fornum | 1.010 |
| nbody | 0.927 | | callheavy | 1.033 |
| mandel | 0.672 | | tableheavy | 1.101 |
| matmul | 0.930 | | coroutineheavy | 1.083 |
| tablesort | 1.188 | | closureheavy | 1.104 |
| strings | 1.275 | | stringops | 1.109 |

Eight of twelve are faster than the reference. The port was at 0.861x-0.898x
when this session started.

### The four changes that produced that

1. **PGO in the benchmark workflow.** `benchmarks/pgo.sh` existed but the job
   that builds the measured binaries never invoked it, so every published
   binary had LLVM guessing which match arms were hot. Worth ~9%.
2. **Interleaved measurement.** The rig ran all of one binary's repetitions
   before all of the other's, which let cache/frequency state land differently
   on each — a 25% swing on identical work.
3. **`continue_op` removed.** A literal translation of C++'s `VM_CONTINUE` goto
   into a variable set by four arms and read by every dispatch.
4. **`string.format` stopped allocating twice per `%d`**, which took `strings`
   from 1.11x to 1.28x.

### What is left, precisely

`mandel` (0.67x) and `fib` (0.88x). Both are per-instruction codegen in
specific arms rather than dispatch shape: a loop of *only* a comparison
measures 0.62x, and fib is a ~52 ns per-call gap that scales with recursion
depth (a non-recursive leaf call in a loop measures 1.05x — faster than C++).

## Two-opcode pre-dispatch, measured again (negative)

Re-tested the JUMPIFNOTLT+FORNLOOP pre-dispatch with both source orders, because
the first measurement may have been confused by the FORNLOOP arm not being last.

| build | suite | fornum | mandel |
| --- | --- | --- | --- |
| `de245b8e` FORNLOOP only | **1.014x** | 1.010 | 0.672 |
| JUMPIFNOTLT then FORNLOOP (`match`) | 0.901x | 0.538 | 0.739 |
| FORNLOOP then JUMPIFNOTLT (`match`) | 0.903x | 0.536 | 0.723 |
| FORNLOOP only, written as `if` | 1.003x | 1.010 | 0.670 |

Order is irrelevant: any second arm costs fornum ~4.5x and the suite ~11%. The
`if` form above reproduces `de245b8e`'s hot-path assembly byte for byte; the
0.011x suite difference between the two FORNLOOP-only builds is PGO layout luck
in cold arms (identical `mandel`/`fornum`, ~1% everywhere else).
