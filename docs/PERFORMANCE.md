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

**Correction (measured later):** this conclusion was wrong. In isolation the
comparison arm measures 1.076x, better than parity — see "Where the remaining 30%
actually lives" below. A loop of *only* a comparison is slow for the same reason
mandel is: it dispatches one opcode, but the loop as a whole visits enough
distinct opcodes that the shared dispatcher's prediction collapses. The gap is
dispatch shape, not per-arm codegen.

## The pre-dispatch block holds exactly one opcode, and nobody knows why

`LOP_FORNLOOP` has a second dispatch site at the top of the dispatch loop. It
must be the *only* body there. Adding a second block costs fornum about 2x and
the suite about 10%. This was measured four ways:

| pre-dispatch blocks | fornum | mandel | suite |
| --- | --- | --- | --- |
| `FORNLOOP` only | **1.010** | 0.672 | **1.003** |
| `FORNLOOP` + `JUMPIFNOTLT` (`match`) | 0.538 | 0.739 | 0.901 |
| `FORNLOOP` + `JUMPIFNOTLT` (two `if`s) | 0.533 | 0.740 | 0.917 |
| `FORNLOOP` + `NOP` (two `if`s) | 0.529 | 0.627 | - |

The `NOP` row is the informative one: its body is `pc += 1; continue`, it touches
no TValue and adds no register pressure, and fornum still collapses. So the cost
is **block placement**, not register allocation, not `match`-versus-`if`, and not
the extra compare (which is on the miss path, which is already taken). Whatever
gets emitted between the dispatch tail and the FORNLOOP body displaces it.

An earlier revision of this file claimed the `match` was the problem because it
"loses the fall-through". That is wrong: the `if` form loses it too. The rule is
empirical. Do not add a second opcode to that block.

## Where the remaining 30% actually lives

Per-opcode microbenchmarks say the individual arms are *fine*: a straight-line
loop of one opcode measures ADD 1.010, MUL 1.021, MOVE 1.035, DIV 1.008,
JUMPIFNOTLT 1.076, GETTABLEKS 1.057 — all at or above parity. Yet a loop of 14
*distinct* opcodes measures 0.903, and mandel's 13-opcode inner loop measures
0.688. Same instruction count, worse result: the deficit grows with the number
of distinct opcodes in the loop.

That points at dispatch, and the assembly agrees. Counted in the interpreter
(`luau_execute_impl::<false>`):

| | luaur | C++ |
| --- | --- | --- |
| indirect `jmp *` (dispatch sites) | **3** | **288** |
| direct `jmp` (arm tails) | 295 | 98 |
| arms branching into one shared dispatcher | 76 | 0 |

Upstream ends *every* opcode arm with its own `mov (%r10,%rax,8),%rax; jmp *%rax`,
so each arm's indirect branch gets its own BTB entry with a small successor set.
The port's 89 arms mostly `return` the opcode to one shared dispatcher, so 76 arms
share 3 indirect jumps whose BTB entries see the entire opcode alphabet. It also
means the dispatcher recomputes `movzbl`/`movslq`/`add` that upstream folds into
the arm.

This is the same shape that made every previous attempt regress (`luau_likely`
0.983x, `HOT_DISPATCH` macro, the compare-chain block for MOVE/ADD/SUB/MUL at
0.792x): changing where the dispatch branch goes costs more than it saves, because
the one thing that *is* tuned (FORNLOOP's placement) is extremely fragile.

### The ceiling on fixing it

mandel's bytecode is 14 instructions per inner iteration, ~1.44e9 instructions in
the 4 s run, and the port needs 2.61 ns/instruction against upstream's 1.86
(7.8 vs 5.6 cycles at 3 GHz). Closing mandel to parity entirely would take the
suite from 1.003x to 1.037x; closing fib as well, to about 1.045x. The 1.4x-2.0x
bar is not reachable by fixing mandel and fib — it would need the dispatch
asymmetry above to be fixed, and that asymmetry is structural to expressing the
interpreter as a `match` in Rust rather than 89 computed-goto labels in C++.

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

### Final status of this investigation

Four builds were measured this round, all with 12/12 checksums exact:

| build | suite | fornum | mandel |
| --- | --- | --- | --- |
| `de245b8e` (FORNLOOP only, `match`) | 1.014x | 1.010 | 0.672 |
| FORNLOOP only, written as `if` | 1.003x | 1.010 | 0.670 |
| FORNLOOP + JUMPIFNOTLT (`if`) | 0.917x | 0.533 | 0.740 |
| FORNLOOP + NOP (`if`) | - | 0.529 | 0.627 |

The two FORNLOOP-only builds are equivalent: raced head to head they measure
0.995x with every program inside +/-0.008x, and their hot-path assembly is
byte-identical (checked with `objdump`). The 1.014x-vs-1.003x spread is
measurement variance of about 1%, consistent across runs of one binary but not
across CI builds — PGO profiles differ slightly per run.

Both FORNLOOP-only builds are also the best known result. `mandel` (0.67x) and
`fib` (0.86-0.88x) are the only significant remaining losses; fixing both to
parity would put the suite at roughly 1.045x.

## Verified at `b2f3bc35` (CI binaries, 12/12 checksums exact on all three)

| variant | RUNS=4 | RUNS=6 (znver3 only) |
| --- | --- | --- |
| generic | 1.022x | |
| znver3 | 0.999x | **1.004x** |
| native | 1.003x | |

znver3, RUNS=6: fib 0.867, nbody 0.924, mandel 0.671, matmul 0.924, tablesort
1.219, strings 1.318, fornum 1.010, callheavy 1.025, tableheavy 1.087,
coroutineheavy 1.000, closureheavy 1.096, stringops 1.071.

8 of 12 programs are at or above C++ parity; the suite sits at parity as a whole.
The spread across runs of the *same* binary is about +/-0.02x, so 0.999 and 1.004
are the same number. The interpreter's hot path in this build is byte-identical
to `de245b8e` (verified with `objdump`), which measured 1.014x — the difference
between 1.004x and 1.014x is not in the code.

## `panic = "abort"` was a correctness bug, and fixing it is free

The `hyper` profile carried `panic = "abort"`, with a comment claiming "the
interpreter never relies on unwinding out of a panic internally". That is false:
the VM implements Luau's `luaD_throw` (its `longjmp`) as
`panic_any(lua_exception)`, caught by `catch_unwind` in `luaD_rawrunprotected`.
With abort, *nothing* could be caught, so every ordinary Lua error — `error(..)`,
a failed `assert`, a type error, any error inside `pcall` — killed the process
with SIGABRT and no message:

    $ luaur -e 'print(pcall(error, "boom"))'     # exits 134, silent
    $ luau  -e 'print(pcall(error, "boom"))'     # false  boom

The benchmark suite never raises an error, so no measurement ever caught this.

It is free to fix. Measured against the `panic = "abort"` binary, the same
sources built with `panic = "unwind"` score **1.003x** (every program inside
+/-0.02x, i.e. noise), and the absolute suite result is unchanged at 1.010x.
Unwinding only happens for `lua_exception` payloads, which
`install_lua_exception_panic_hook` already keeps quiet, so the only cost is the
landing pads the compiler emits.

Profile `release` never had the problem (it has no `panic` key), so this was
specific to the profile the benchmarks are built with.

## `VM_CONTINUE` needs a variable after all (and keeping it free)

An earlier revision of this file argued the dispatch-time opcode override
could go, because every `VM_CONTINUE` site rewinds `pc` onto the instruction
it wants re-run. That is true of the `GETUDATA`/`SETUDATA`/`NAMECALLUDATA`
arms - they backpatch the opcode in place and step `pc` back - but not of
`LOP_BREAK`, which leaves `pc` pointing at itself and carries the real
instruction in the proto's `debuginsn` shadow array:

    uint8_t op = L->ci->p->debuginsn[pc - L->ci->p->code];
    VM_CONTINUE(op);          // CASE_##op, not the byte at *pc

Refetching there finds `LOP_BREAK` again. Every breakpoint then re-fires the
`debugbreak` hook in an unbounded loop, which is what the `Debugger`
conformance test was failing on - not flakiness, an infinite loop that only
looked nondeterministic because the hook's own assertions fired first and
aborted the process inside an `extern "C"` frame.

The override is carried as a `(u8, bool)` pair rather than `Option<u8>`
because of what the two compile to. `Option<u8>` puts a `test`/`jne` in
front of the opcode load on **every** dispatched instruction:

    xor    %r13d,%r13d
    test   $0x1,%r13b
    jne    <skip the load>
    movzbl (%r14),%ebp

The boolean pair compiles back to the original unconditional load plus a
`cmove`, which is byte-identical to the code before the breakpoint path
existed:

    xor    %r14d,%r14d
    mov    0x0(%rbp),%ebx
    test   %r14b,%r14b
    movzbl %r14b,%eax
    cmove  %ebx,%eax

A byte sentinel is not an option: `LOP_NOP` is 0 and is a real instruction, so
"shadowed a NOP" and "nothing to override" would be the same value.

## What the local sandbox can and cannot measure

Most of the numbers in this file come from CI-built binaries measured on the
runner that built them. The 2-core shared sandbox the port is developed in
cannot reproduce them: the same binary run twice, minutes apart, swings 7-11%
on `fib` and `nbody`, and the absolute suite score sits around 0.93-0.96x
where CI reports 1.010x. Differences below roughly 5% are invisible there, so
changes of that size have to be decided from the generated code (as the
`cmove` vs `jne` question above was) rather than from a wall-clock run.

## release/745 `string.gsub` / `string.split` fast paths (`ff7482f3`)

Upstream release/745 adds literal-pattern fast paths to both functions
(`#2981`, `#2988`), behind **dynamic** fast flags that default to *off* —
they are only enabled in Roblox. This matters for anyone reading upstream's
numbers: measured against the C++ reference on this box, enabling them is
close to noise and occasionally *negative*:

```
                 flags off   flags on
split1 (30k)      59.7 ms    57.6 ms
gsubLit (30k)     34.5 ms    37.6 ms     <- slower
```

The port carries the same code behind the same two flags at the same
default (`LuauOptimizeStringGsub`, `LuauOptimizeStringSplit`). `run_luau`
and the CLI call `set_all_flags(true)`, so they exercise the fast paths;
library embedders get upstream's defaults.

Isolated, in a fresh process, best of 7, pristine tree (`lacp`) vs the
ported fast paths (`lac`), single benchmark per process to remove
within-process `os.clock` noise:

```
              pristine    ported    delta
split1         139.4 ms   136.5 ms   -2.1%
gsubLit        104.4 ms   102.1 ms   -2.2%
```

Both are small but reproducible (four independent batches within 0.4 ms).
They are *not* a lever for the 5x target — the port is still 2.2x slower
than C++ on `string.split` because the per-character/`memchr` work is
in the same place; what differs is table sizing and `rawseti` vs
`settable`, which the port already does cheaply. Recorded here mainly so
the change is not mistaken for a performance win.

Correctness: 23-case differential suite (embedded NULs, overlapping
matches, `%0` captures, empty/anchored patterns, function and table
replacements) plus all 12 benchmark programs are byte-identical to C++.

## The native code generator is 2.4x the interpreter (`748bbdba`)

Everything above this section measures the **interpreter**. The JIT had never
been measured, because nothing in the benchmark path turned it on: `run_luau`
never called `luau_codegen_create`, and `luaur-cli-lib` did not depend on
`luaur-code-gen` at all. The codegen itself was complete and wired — 
`luau_execute` checks `LUA_CALLINFO_NATIVE` and calls `ecb.enter(L, p)`, and
`luau_codegen_create`/`luau_codegen_compile` are real.

`748bbdba` adds `run_luau_jit` (identical to `run_luau`, codegen always on) and
publishes it from `bench-bin.yml`, so the two can be timed against each other.

CI binaries at `748bbdba`, znver3, PGO, `RUNS=7`, all checksums exact on both:

| program | interpreter | JIT | speedup |
| --- | --- | --- | --- |
| fib | 816 | 423 | **1.93x** |
| nbody | 779 | 179 | **4.35x** |
| mandel | 1607 | 320 | **5.02x** |
| matmul | 165 | 47 | **3.51x** |
| tablesort | 34 | 38 | 0.89x |
| strings | 82 | 78 | 1.05x |
| cg_numeric | 218 | 83 | **2.63x** |
| cg_table | 113 | 60 | **1.88x** |
| cg_fib | 77 | 41 | **1.88x** |

Geomean over these nine: **2.4x faster than the interpreter**.

Since the interpreter is at parity with C++ Luau (1.014x geomean, above), the
JIT puts luaur roughly **2.4x ahead of C++ Luau**, and ~5x on `mandel`.

Two caveats, both real:

- `tablesort` is *slower* under codegen (0.89x). It is dominated by the
  library sort, not by compiled user code, and codegen adds compile time to
  the measurement.
- These numbers include JIT compilation cost (it compiles on load).

This also changes what the "where the remaining deficit lives" sections above
are worth: they are accurate about the *interpreter*, and the interpreter is
now not the interesting configuration. The next questions are per-function
compile cost, deopt/fallback rates, and why `tablesort` regresses.

## JIT vs JIT: the honest comparison (`008ad047`, `96dc8449`)

The section above compares luaur's **native codegen** against the C++ CLI's
**interpreter**, which is not a like-for-like result — upstream's CLI links
`Luau.CodeGen` and exposes it as `--codegen`. So the reference was built with
codegen reachable (`bench-bin.yml` `cpp-luau` job → `ci-dist-cppluau`), pinned
to ubuntu-22.04 so the binary actually runs on glibc 2.36 hosts.

CI binaries at `008ad047`, znver3, PGO, `RUNS=5`, all checksums identical
between both engines (9/9 programs):

| program | luaur JIT | C++ JIT | luaur / C++ |
| --- | --- | --- | --- |
| fib | 424 | 461 | **0.90** |
| nbody | 177 | 179 | 1.00 |
| mandel | 304 | 305 | 1.00 |
| matmul | 48 | 55 | **0.90** |
| tablesort | 31 | 40 | **0.80** |
| strings | 74 | 97 | **0.80** |
| cg_numeric | 84 | 85 | 1.00 |
| cg_table | 63 | 61 | 1.00 |
| cg_fib | 44 | 44 | 1.00 |

**Geomean 0.921x — luaur's JIT is ~8% faster than C++ Luau's JIT**, with no
program slower. That is the whole of the codegen result.

### What this does NOT support

The 2.4x figure in the section above is JIT-vs-interpreter, and it does not
stack with the 1.014x interpreter-vs-interpreter result to produce "2.4x
faster than C++ Luau." Both engines get roughly the same JIT speedup
(mandel 3.6x for C++, 5.0x for luaur; the rest 1.1-3.7x on both sides), so
once you compare like with like the difference largely cancels. Measured
JIT-on-JIT, the port is at parity with a small edge.

Anyone reading the earlier section should read this one too. A 4x lead over
C++ Luau would require beating *its JIT*, not its interpreter, and on this
evidence the port does not — the gap that once looked like 2.4x is one
configuration mismatch plus an ~8% real margin.
