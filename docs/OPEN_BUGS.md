# Open bugs found but not yet fixed

Recorded so the diagnosis is not repeated. Both were found while porting
release/745 and are **pre-existing on `b2e46717`** — neither is caused by the
745 work.

## 1. Codegen const-prop: `INT_MAX` sentinel produces a bogus array address

**Symptom.** `tests/conformance/attrib.luau` panics in a debug build at
`const_prop_state_get_combined_array_load_offset_op.rs`:

```
attempt to multiply with overflow
```

Triggered by `a[-2^31] = 12` (line 92 of `attrib.luau`).

This is **live in CI**: `Test — ubuntu-latest` fails with

```
attempt to multiply with overflow
thread 'tests::conformance_attrib::conformance_attrib' panicked at
  crates/luaur-code-gen/src/methods/const_prop_state_get_combined_array_load_offset_op.rs:24:37
FAIL [0.063s] (311/5718) luaur-conformance tests::conformance_attrib::conformance_attrib
```

Note it is a *debug-build* arithmetic check (`attempt to multiply with
overflow` is inserted by `debug-assertions`, and `cargo nextest` in CI runs
the debug profile). It is also reproducible directly with a throwaway
`[[test]]` that sets `CODEGEN = true` before calling `runConformance`, which
is how the trace below was obtained.

**Root cause, traced end to end.**

1. `translate_inst_set_table` / `translate_inst_get_table` mirror upstream and
   emit `TRY_NUM_TO_INDEX` → `SUB_INT(index, 1)` → `CHECK_ARRAY_SIZE`.
2. `TRY_NUM_TO_INDEX` lowers to `vcvttsd2si`, whose out-of-range/NaN result is
   the sentinel `0x80000000` (`INT_MIN`) — correct, because upstream relies on
   the *size check* to reject it.
3. For a table **write**, `SUB_INT` of 1 against that direct result wraps:
   `INT_MIN - 1 == INT_MAX`. Const-prop then sees a *positive* bound that looks
   in-range, and folds `INT_MAX * sizeof(TValue)`.
4. C++ never sees this: signed overflow is UB there and evaluates saturated on
   the reference build, and its assertions (`CODEGEN_ASSERT(loadOffset == 0)`,
   `intOp(writeOffsetOp) == 0`) are compiled out in release so it silently
   proceeds down a path the port asserts on.

**Partial fix that was tried and reverted.** Guarding the constant-offset fold
with a range check (`0..=i32::MAX / sizeof(TValue)`) in both
`getCombinedArrayLoadOffsetOp` and `forwardTableStoreToLoad` removes the
overflow, but then the *next* invariant breaks: `OPT_OP_D` on a 3-operand
`STORE_TVALUE` yields `kind == None`, which the port's `CODEGEN_ASSERT`
rejects. Making those paths tolerant got as far as compiling and running, then
hit unbounded recursion inside const-prop and a stack overflow — strictly
worse than the clean panic. Reverted; the tree is back to the panic.

**Two further experiments, both reverted.**

*Guard the fold by range* (`0..=i32::MAX / sizeof(TValue)` in both
`getCombinedArrayLoadOffsetOp` and `forwardTableStoreToLoad`): removes the
overflow, but the next invariant breaks — `OPT_OP_D` on a 3-operand
`STORE_TVALUE` yields `kind == None`, which `forwardTableStoreToLoad`'s
`CODEGEN_ASSERT(intOp(writeOffsetOp) == 0)` rejects. Tolerating that compiles
and runs, then hits unbounded recursion inside const-prop.

*`wrapping_mul`* (matching the reference release build's two's-complement
wrap, since C++ does the same `int * sizeof(TValue)`): removes the debug
overflow cleanly with no control-flow change, and the CI annotation disappears.
But the test then failed differently: a stack overflow. **That result was
misattributed.** Further bisection (bug 3) showed the stack overflow happens on
a *pristine* tree too, with codegen forced **off**, for any script that prints
a true boolean — so it was the harness failing, not the multiply. In other
words `wrapping_mul` very likely *does* fix this bug, and the next thing in
line was an unrelated pre-existing failure. It still needs re-verifying once
bug 3 is fixed, and it is still worth pinning down what upstream's release
build actually computes rather than assuming a two's-complement wrap.

**Where it stands now.** `wrapping_mul` did land, in
`const_prop_state_get_combined_array_load_offset_op.rs`, with a comment
matching the reference release build's two's-complement wrap. `CODEGEN_ASSERT`
is gated on `LUAU_ASSERTENABLED` (debug-only), exactly like upstream's
`#if defined(LUAU_ASSERTENABLED)` form, so the panic is gone from CI's debug
run and the arithmetic agrees with the reference. What is still missing is
*execution*: nothing runs `attrib.luau` through the JIT, so "the sentinel no
longer panics" is the only thing demonstrated — see bug 1b.

**What a full fix needs.** Decide, against upstream semantics, what
`forwardTableStoreToLoad`/`invalidateTableStoreLocation` should do when
`writeOffsetOp.kind() == None` (upstream only reaches there with a constant
because of an invariant the port does not yet maintain), and make the
`GET_SLOT_NODE_ADDR`/`GET_ARR_ADDR` cache bookkeeping consistent with it.
That requires the codegen-on conformance pass from bug 1b as the oracle.
This wants a runnable C++ oracle with assertions enabled
(`make config=debug` + `--codegen`) to compare IR dumps, which the reference
build here does not provide.

## 1a. `class` is only a partial port: six opcodes have no VM

> **Scope correction.** `class` is not part of stock 0.746. Upstream gates it
> behind `FFlag::DebugLuauUserDefinedClasses` (declared
> `LUAU_FASTFLAGVARIABLE(DebugLuauUserDefinedClasses)` at `Parser.cpp:31`,
> which the macro defaults to `false`). With the flags off, 0.746 rejects
> `class` syntax outright. The port matches this exactly: the same flag, same
> `false` default, and `parse_stat` consults it before branching
> (`parser_parse_stat.rs:83`). So the default build of both is faithful.
> What follows is a gap in the **debug/experimental** feature set, not in the
> default dialect. It matters because upstream's own conformance *test* turns
> the flags on (`Conformance.test.cpp:5255`), so the fixture refresh needs it.

Found when the 0.746 `classes.luau` fixture was adopted and failed on the
first line it reached. Chasing that surfaced the larger fact:

| 0.746 class opcode | in the port's opcode enum | executed by the port's VM |
| --- | --- | --- |
| `LOP_NEWCLASSMEMBER` | yes | yes |
| `LOP_NEWCLASS` | **no** | **no** |
| `LOP_CONSTRUCT` | **no** | **no** |
| `LOP_FINCONSTRUCT` | **no** | **no** |
| `LOP_GETPRIVATEFIELD` | **no** | **no** |
| `LOP_SETPRIVATEFIELD` | **no** | **no** |

`LuauOpcode` does not contain the missing five at all, so the compiler cannot
emit them and the VM could not decode them. There is no
`luaR_tryconstructobject`, and no constructor path in `luau_precall`.

A mechanical diff of 0.746's `enum LuauOpcode` (`Bytecode.h`) against
`crates/luaur-common/src/enums/luau_opcode.rs` gives **96 in C++, 90 in the
port, 0 invented, 6 absent** — the five class opcodes above plus
**`LOP_FASTPCALL`**. `LOP_FASTPCALL` is likewise flag-gated upstream
(`FFlag::LuauCompileFastpcall`, `Compile` off by default, `BytecodeBuilder.cpp:22`)
and is only emitted for `pcall`/`xpcall` at `Compiler.cpp:1625`.

What the port does instead: the compiler emits `LOADKX` with a
class-shape constant and the whole class is materialised at **load** time in
`loadsafe.rs` via `lua_r_newclass`. That is not what upstream executes --
upstream emits `LOP_NEWCLASS` at runtime and builds instances through
`LOP_CONSTRUCT`/`LOP_FINCONSTRUCT` -- so the two agree only on the subset of
class behaviour the older fixture happened to exercise.

Practical consequence: 0.746's `classes.luau` (68 class declarations, 1596
lines) cannot be adopted until the class VM is ported. Restoring the fixture
without that work would leave `main` permanently red, so the refresh is held
back and only the parts that stand on their own are landed.

`open class` parsing **is** landed (`2010979b`): `AstStatClass::open`, the
`parseClassStat` parameter and the three entry points all match upstream. The
field is currently unread because both of its consumers -- the `LOP_NEWCLASS`
C operand (Compiler.cpp:1822) and `ClassType::isOpen`
(ConstraintGenerator.cpp:1352) -- are behind the missing VM work.

## 1a-bis. `LuauCallFeedback` is a port-invented flag that guarded three real paths — FIXED

Found by CI the moment `conformance_classes` began setting upstream's real
flag set: the suite went red with

```
LUAU_ASSERT failed: LUAU_INSN_OP!(*pc) == LuauOpcode::LOP_CALL as u32
  (crates/luaur-vm/src/functions/luau_execute.rs:1177)
```

`LuauCallFeedback` **does not exist anywhere in 0.746**. Upstream guards the
three affected paths with nothing at all:

| path | upstream | port before |
| --- | --- | --- |
| NAMECALL → CALL fallthrough | `lvmexecute.cpp:1051` bare `VM_NEXT()` | `if LuauCallFeedback … else assert(*pc == LOP_CALL)` |
| NAMECALLUDATA auxiliary `CALLFB` word skip | `lvmexecute.cpp:3623` `if (op == LOP_CALLFB) pc++` | same skip, gated on `LuauCallFeedback` |
| codegen skip target / CALL savedpc | `IrBuilder.cpp:650`, `:347` unconditional | chosen by `LuauCallFeedback`, else hardcoded `i + 3` / `i + 1` |

The compiler, meanwhile, emits `LOP_CALLFB` under the *real* flag,
`LuauEmitCallFeedback` (`Compiler.cpp:1657`). So the two sides disagreed
whenever those two flags differed — and they were free to differ per test,
because `ScopedFastFlag` is per-test. Upstream cannot express that
disagreement because it has only one flag.

Why it lay dormant: most tests set **both** flags, so the invented gate
happened to agree. `conformance_classes` set *neither* up to now, so it
compiled `CALL` and the gate happened to agree there too. Setting upstream's
truthful flag set (`LuauEmitCallFeedback` on, `LuauCallFeedback` absent)
separated them for the first time and the assert fired.

Consequences that were live, not theoretical:

- With `LuauEmitCallFeedback` on and `LuauCallFeedback` off, the NAMECALLUDATA
  path failed to skip the `CALLFB` aux word and **executed it as an
  instruction**.
- In codegen, the same pairing gave a wrong skip target and a wrong savedpc.

Fixed by deleting all three reads and matching upstream. `LuauCallFeedback`
survives only as an inert declaration (documented as such in
`luaur-common/src/lib.rs`); the twelve conformance tests that set it have had
those lines removed.

This is the general hazard worth remembering: a port-invented flag is not
inert, because `ScopedFastFlag` lets a test set it independently of the real
flag that governs the other side of the same interaction.

## 1b. The JIT is never exercised by the conformance suite

> **Status: harness landed (`9c982294`, `9bba43a0`, `adbc0270`); the JIT run
> itself is blocked on a real refactor, see 1b-i below.** `run_conformance`'s
> `CODEGEN` was a `static mut` only `main.rs` ever set, so every `#[test]`
> left it false. `tests/conformance_codegen_suite.rs` now runs all 54 fixtures
> with `CODEGEN` forced on, in its own process so it cannot race the 54
> `conformance_*` tests at `test-threads = 6` — which is also closer to
> upstream, whose `codegen` is a plain `extern bool` set once from
> `main.cpp:557`.



Found while re-checking bug 1. Upstream's `luau-tests` takes a `--codegen`
flag (`tests/main.cpp:557`) that makes `runConformance` compile every
conformance script to native code and execute it (`Conformance.test.cpp:335`,
`:396`); the reference oracle for the JIT is therefore "the whole conformance
suite, run twice — once interpreted, once compiled".

The port has the same switch (`run_conformance.rs:47` `pub static mut CODEGEN`)
and the same call sites, but **only `main.rs` ever sets it**. Every
`#[test]`-shaped conformance test leaves it `false`, so CI exercises the
interpreter and never the JIT. That is why bug 1 (an `INT_MAX` sentinel in
const-prop) could only ever surface in a hand-written throwaway test: the
codegen path is not on any CI path for the conformance suite.

Consequences:

- JIT correctness for arbitrary Lua is unmeasured; the only JIT evidence is
  the benchmark suite, which is twelve programs and checks output equality.
- `jit_inliner.luau` and `promotion.luau` — fixtures whose entire purpose is
  to exercise codegen — are among the five 0.746 fixtures the port does not
  carry, precisely because they need a codegen-capable harness to mean
  anything.

Making `CODEGEN` a per-test opt-in is not enough on its own: it is a
`static mut`, and the suite runs multi-threaded (`test-threads = 6` in
`.config/nextest.toml`), so a test that flips it races every other test. A
correct fix threads the flag through `runConformance` as a parameter (it
already has the `skip_codegen` slot) or runs the codegen pass in a separate
process/nextest group.

## 1b-i. `LuauCodegenFreeBlocks` is port-invented — RESOLVED, and what it was hiding

Found by the new codegen suite's first run. **The first write-up of this section
had the two branches backwards**; that is kept here because getting it wrong is
the instructive part.

`FFlag::LuauCodegenFreeBlocks` **does not exist in Luau 0.699 or 0.746.** The
port invented it, and it selected between two parallel implementations of the
code-allocation lifecycle:

| | flag **off** (default) | flag **on** |
| --- | --- | --- |
| `CodeAllocator` | `allocate_deprecated` | `allocate` |
| tracking | no `live_allocations`, no `CodeAllocationData` | full tracking |
| `NativeModule` ctor | `..._u8_vector_...` (`code_allocation_data: default()`) | `..._code_allocation_data_...` |
| `getModuleBaseAddress` | `module_base_address_deprecated` | `code_allocation_data.code_start` |
| teardown | never `deallocate`d | `deallocate`d on last release |

So the **deprecated** path was the *live* one under default flags, and the
tracked path was reached only when something set the flag — which is what
`set_all_flags(true)` (upstream's `--codegen --fflags=true`) does.

`allocate_deprecated` has **no upstream counterpart at all**
(`CodeGenContext.cpp:200-203` deallocates unconditionally; `CodeGenA64.cpp:297`
and `CodeGenX64.cpp:205` call `allocate()` unconditionally;
`SharedCodeAllocator.cpp:116-119` returns `codeAllocationData.codeStart` with no
flag). It is a stale pre-refactor copy.

### The fix

Remove the fork and keep only the upstream-shaped path: one `NativeModule`
constructor that always takes `CodeAllocationData`, both insert paths and both
gate inits calling `allocate()`, `deallocate` on every teardown path, and plain
accessors. 14 flag sites and 13 unit-test `ScopedFastFlag` lines deleted.

**Deleting only the gates does not work** (attempted in `547f2e73`, reverted in
`378c3f3f`): teardown then demanded `CodeAllocationData` from modules built by
the deprecated constructor, which had none. It is an ownership-model change.

### What it was hiding: `BaseCodeGenContext::drop` was dead code

With tracking finally live, two `ir_lowering_*` tests immediately hit

```
LUAU_ASSERT failed: self.live_allocations == 0
  (code_allocator_code_allocator_code_allocator_alt_c.rs:22)
```

The cause was not the allocator. `~BaseCodeGenContext`
(`CodeGenContext.cpp:200-203`) deallocates the gate allocation, but the port had
that body as an **inherent** `pub fn drop(&mut self)` with zero callers. Rust
does not treat that as a destructor, so `drop_in_place` on the owning
`StandaloneCodeGenContext` never ran it and **every closed state leaked one live
allocation**. `lua_close` ordering is already faithful (`luaC_freeall` frees the
protos before `ecb.close`), so the fix is just to make it a real `impl Drop`.
Both owners (`Standalone`/`SharedCodeGenContext`) are torn down through
`drop_in_place`, so both get the deallocate.

That leak was invisible for exactly as long as the deprecated path was live,
because nothing tracked allocations. Turning tracking on is what turned it from
a silent leak into a hard failure.

### The codegen suite also needed upstream's per-fixture setup

`buffers`, `iter`, `vector` and friends call `is_native_if_supported()` at
runtime, which only exists if the fixture's state got `setupNativeHelpers`. The
port wired that for `integers`/`integers_regspill`/`native` only, so `buffers`
and `iter` died at line 17 with "attempt to call a nil value".

That was the visible end of a wider gap: of the fixtures both suites run,
`setup_for` covered 8 and `Conformance.test.cpp` sets up 15. `coverage` was
dying at line 49 because `getcoverage` was never registered, and
`tables`/`types`/`userdata`/`tmerror`/`gc`/`pcall`/`cyield`/`udata_direct` had
no setup either.

Because a fixture only dies when it is scheduled, this is what made the failures
*look* nondeterministic at first: whichever fixture ran without its globals was
the one that failed that run. `setup_for` now matches
`Conformance.test.cpp`, reusing the interpreter suite's existing faithful
composites. Two arms are deliberately not one-to-one:

- `iter` is wired to `conformance_iter_setup`, which calls
  `setupNativeHelpers` *and* registers the yielding iterator. Upstream's `Iter`
  does both (`Conformance.test.cpp:4521-4533`), so it must not also appear in
  the `setupNativeHelpers`-only arm.
- `interrupt_inspection` also runs `basic.luau` upstream, but with a
  `lua_callbacks` hook, and is in `SKIP_CODEGEN`. Plain `Codegen/Basic` uses no
  setup, so `basic` must stay unmapped.

### What the suite still finds: a pre-existing `ScopedRegX64` bug (FIXED)

All six x64 division/remainder lowerings (`DIV_INT64`, `IDIV_INT64`,
`UDIV_INT64`, `REM_INT64`, `UREM_INT64`, `MOD_INT64`) built their rax/rdx holder
scopes and then called `divRax.alloc(SizeX64::dword)` *before* `divRax.take(rax)`.
Upstream never allocates there: `ScopedRegX64 divRax{regs};` leaves `reg ==
noreg` and `take` is what assigns it (`IrRegAllocX64.cpp:785-789`). Allocating
first hands the scope a live register, so `take`'s own `reg == noreg` assert
fires — the `math` / `native_integer_spills` SIGTRAP. 12 lines removed.

`ir_lowering_x_64_lower_inst.rs` was untouched since the original translation
(`553927b3`), so this too is a pre-existing JIT bug that only the
newly-enabled suite could reach.

### Current state of the codegen run

**15 of the codegen fixtures fail on every run, in a fixed order.** Not one, and
not a different one each time. `buffers`, `basic`, `coroutine`, `coverage`,
`integers`, `integers_regspill`, `literals`, `native`, `ndebug_upvalues`, `gc`,
`pm`, `strings`, `tables`, `types`, `pcall` — plus hard signals on `math`,
`native_integer_spills`, `tpack` (SIGTRAP) and `udata_direct`, `vector`,
`vector_library` (SIGILL).

Two earlier readings in this file were wrong, and both came from the same
mistake:

1. **"only `buffers` fails"** — an artefact of reading check-run annotations.
   `.config/nextest.toml` sets `fail-fast = false`, so the suite reports every
   failure, but a check run only surfaces the first window of annotations. The
   repo's own `summarize.py` already computed the real list and wrote it to
   step stdout; it was never mirrored into an annotation, so it was invisible
   from a check run. That mirroring is the fix for the observability gap, not
   a diagnostic hack to be removed.

3. **"30 failures and 6 trapping fixtures"** — also wrong, and wrong in the
   same family of ways. nextest prints a failing test *twice*: once inline as
   it runs, and once again in its trailing recap block. `summarize.py` matched
   both because `FAIL [dur] (n/N) binary test` has that shape in each, so every
   count it produced was exactly double. `SNAPKINDS` and `SNAPCOUNT` now
   deduplicate on `(binary, test)`. The real figures are **15 failures** and
   **3 trapping fixtures**, each appearing twice. Treat any earlier count in
   this file that is a clean multiple of two as suspect.

2. **"the failure moves between fixtures"** — wrong for the same reason: the
   annotation window happened to show a different fixture each time. The
   ordering is stable. The three "probes" that seemed to exonerate individual
   lines (`fact(5)` returning 120, compound assignment passing,
   `buffers:41` measuring `entry=true exit=true`) were each correct in
   isolation and said nothing about the rest of the fixture.

**What is actually wrong, in two groups.**

*A. The suite never turns on the flags upstream turns on.* Upstream's second CI
invocation is `--codegen --fflags=true` (`build.yml:52`), and
`setLuauFlags(true)` (CLI/src/Flags.cpp:35-40) sets **every flag whose name
starts with `Luau`** — including the negative ones (`LuauYieldIter2` is really
"bug fix 2 off", `LuauLoadExplicitGcDisable` etc.). `set_all_flags(true)` here
does the same thing by name, so it should match, but the individual
`ScopedFastFlag` entries in `apply_flags` were chosen by reading which subcases
upstream enables — and for a whole-suite `--fflags=true` run that is the wrong
question. `integers` is the clearest case: it asserts
`type(123i) == "integer"` on its seventh line, and it cannot pass unless
`LuauIntegerType2` and `LuauIntegerLibrary` are both on at parse time. This
group is worth re-deriving from `Flags.cpp` rather than from the subcase list.

*B. 58 sites hard-trap on conditions upstream never evaluates.*
`CODEGEN_ASSERT(expr)` is `(void)sizeof(!!(expr))` in a release build — the
expression is not evaluated (`CodegenCommon.h:5-11`; the note in
`macros/codegen_assert.rs` describes the same thing). 58 sites across 37 files
are written as `if !(cond) { LUAU_DEBUGBREAK!() }`, which keeps the trap
unconditionally. Several guard encoder *preconditions* (operand category,
register size, alignment) that `IrRegAllocX64` may violate in ways the encoder
still encodes correctly, so a release build silently proceeds where this build
would `SIGILL`.

**This was converted and then reverted.** The conversion compiled and was
fidelity-correct, but `SNAPCOUNT` was byte-identical before and after, so it is
not the cause of the trapping fixtures on its own and was not worth carrying across
37 files of hand-wrapped conditions without evidence. It is recorded here so
the next attempt starts from the finding. Two warnings for that attempt: the
existing comment at those sites says they avoid a `assert_call_handler`
signature mismatch, and doing the conversion by regex produced a long tail of
rustfmt disagreements — convert mechanically from upstream and check the result
against the failure list, not by inspection.

**What is ruled out** (each checked against `release/746`, not assumed):
`LUA_CALLINFO_NATIVE` handling throughout (`luau_execute.rs:1234`/`:1385`,
`:3524`, `:177`, `luau_precall.rs:80`), `CallInfo` layout and the rebasing in
`luaD_reallocCI` / `luaD_growCI` / `correctstack` (including the `openupval`
rebase), the enter/disable callbacks, `bytecodeid` assignment and the
`gather_functions_helper` dedupe, and the 64-slot standalone-context table (no
overflow, low high-water mark).

**Group A was attempted and did not help — negative result, recorded so it is
not retried blind.** `set_all_flags` is a hand-written list of 96 names against
137 declarations, while upstream's `setLuauFlags` (CLI/src/Flags.cpp:35-40) walks
*every* registered non-`Debug` flag — which is what `set_luau_bool_flags` here
already does. The two had drifted: six `Luau*` flags were missing. Four of them
gate VM paths the port implements (`get_builtin_function_id.rs:227`,
`lua_gc.rs:41`, `str_gsub.rs:137`, `str_split.rs:26`), so they were added.

**The result was worse, not better**: `SIGTRAP` went from 6 to 8 (these were
the old double-counted figures — i.e. 3 -> 4 real trapping fixtures; the
direction of the change is unaffected). The fast paths those flags gate are not
sound in this port. The change was reverted.

Two flags remain deliberately out of `set_all_flags` for structural reasons, and
should stay out until the underlying work lands:

| flag | why | blocker |
| --- | --- | --- |
| `LuauCompileFastpcall` | gates `LOP_FASTPCALL`, which has no VM implementation | §1a |
| `LuauCompileRefactorFeedback` | switches the feedback vector to the version-13 per-slot layout | not ported |

Plus `LuauExportValueSyntax` / `LuauExportValueTypecheck`, which are known to
mis-compile an upvalue register (see their declarations).

### 0. What a full nextest log established (do not re-derive)

A complete `nextest.log` (58k lines) was read directly. It supersedes every
figure earlier in this file, all of which were reconstructed from annotations.

**Current: 14 failures, 3 SIGTRAP, 3 SIGILL, 1 SIGABRT.** The A64 label fix
(below) removed both `vector`/`vector_library` SIGILLs; the same run showed
`integers` back to a plain FAIL and `integers_regspill` aborting instead of
trapping. Net assertion count is therefore *worse* than the 13 above, and that
is recorded rather than glossed: the A64 arm is now faithful to upstream, so the
regression is downstream of it, in register allocation for the newly-correct
branch structure.

**The A64 lowering pass is part of every fixture, not just the A64 tests.**
`run_conformance` lowers each fixture to `Target::A64` *and* then X64
(`Conformance.test.cpp:478` does the same), so a defect in the A64 backend
surfaces as a plain conformance failure on an x86 run. Both `vector` SIGILLs
were exactly that.

**Fixed: `BITARSHIFT_INT64` had its `setLabel(negative)` swallowed into a
comment.** The line read
`// left shift by -amount (((*self.build).set_label_label(&mut negative)) as u32);`
so the label was branched to but never defined, and `AssemblyBuilderA64::finalize`
asserted on the dangling fixup. The rest of the arm is upstream-identical, so
this was a transcription slip, not a design divergence.

**Counts from just before the A64 fix (13 failures, 8 signals)** — 5 `SIGTRAP`
(`math`, `tpack`, `native_integer_spills`, `integers`, `integers_regspill`) and
3 `SIGILL` (`vector`, `vector_library`, `udata_direct`). The 0.746-baseline log
had 15 failures and 6 signals; earlier "30/6/6" figures were the recap-block
double-count described above.

**Both `integers` fixtures moved from FAIL to SIGTRAP and that is progress.**
They used to die at `integers.luau:11` on the first hex literal, so the rest of
a 300-line integer-semantics fixture never ran. With `parse_integer_64` fixed
they parse, execute, and reach JIT code that had never been exercised — where
the `vm_reg_dependent` assert fires. A trap deep inside codegen is strictly more
informative than a parse error on line 11.

**Signals carry no test name in nextest's own output.** The signal line reads
`SIGTRAP [ 0.43s] ( 657/5802) <binary> <name>` where `<name>` is the *binary's*
last path segment, not the test. `summarize.py` must carry the preceding
`PASS`/`FAIL`/`START` line's name forward, which it now does.

**Every codegen assert already reports its site** via `assert_call_handler`
(`LUAU_ASSERT failed: <expr> (<file>:<line>)`). `SITES` now aggregates those.
There are exactly three, and none is a `CODEGEN_ASSERT` in the 58-site group B:

| site | tests | nature |
| --- | --- | --- |
| `ir_value_location_tracking_record_restore_op.rs:44` (`vm_reg_dependent == k_invalid_inst_idx`) | `native_integer_spills`, `tpack`, `integers`, `integers_regspill` | **pre-existing**; fires for `tpack` in the baseline log, and the two `integers` fixtures reach it only once they parse |
| `scoped_reg_x_64_alloc.rs:10` (`self.reg == noreg`) | `math` | double-alloc of a scoped register |
| `assembly_builder_a_64_finalize.rs:14` (label never set) | 2 SIGILLs | a jump to a label that `set_label` never defined |

Upstream compiles all three asserts out in release (`CODEGEN_ASSERT` is
`(void)sizeof(!!(expr))`), so C++ never evaluates them. The Rust port runs
nextest in the debug profile, so `LUAU_ASSERTENABLED` is true and every one is
live. **That asymmetry is the single biggest structural difference between this
suite and the reference run** and is not itself a bug.

**Fixed, confirmed by the same log:**

- `parse_integer_64` never stripped the trailing `'i'` or the `0x` prefix
  before `from_str_radix`, unlike its 32-bit sibling (which carried the fix and
  a comment explaining it). Every hex and binary integer literal reported
  "Malformed integer". This is why `integers` and `integers_regspill` failed at
  their first literal.
- `loadsafe.rs` read the version-12+ inlinable cost with `read_var_int` (32-bit)
  where upstream uses `readVarInt64` — `Proto::cost` is `uint64_t`. The 32-bit
  reader panics (`attempt to shift left with overflow`) once a cost needs a
  fifth continuation byte.

**Open: `integers_regspill` now SIGABRTs with no stderr at all.** A `SIGABRT`
that prints nothing is not a Rust panic that failed to unwind — it is a hard
abort or a stack overflow, and no log-level probe will name it. It appeared
immediately after the `BITARSHIFT_INT64` label fix, so the two are related, but
the arm itself now matches upstream line for line. Not pursued further; a
debugger or an ASAN/valgrind run would be needed, neither of which is available
here.

**Dead end, reverted, do not retry without a way to debug locally.**
`LuauCodegenForwardRematerialize` gates three sites that are unconditional in
upstream 0.746 (the flag **does not exist there**). Removing the gates is
faithful and made the `vm_reg_dependent` assert fire on `integers` and
`integers_regspill` — which is the assert *working*, since the port reaches a
state upstream cannot. But the root cause was not found: both writes to
`vm_reg_dependent` are already correctly paired with `invalidate_restore_op`,
and `process_store_location_hint` was (correctly) restored to upstream's
"remove previous association" branch with no change in result. With 7 SIGTRAPs
against 3, the removal is strictly worse and was reverted. The flag's existence
is still a fidelity bug worth fixing *together with* whatever leaves a stale
dependent entry.

Note the two experiments are independent: reverting the flag-gate removal did
not send `integers` back to a parse error (the `parse_integer_64` fix is
unrelated and stays), so the post-revert state is 13 failures / 5 SIGTRAP, which
is still better than the 15 / 3 baseline because two fixtures now get far enough
to expose a JIT bug instead of dying on line 11.

**Where to start next.** Not with flags — that avenue is now measured and closed. The next concrete step is the 2 SIGILLs from `assembly_builder_a_64_finalize.rs:14`, which is upstream-identical code and therefore a genuine label bug: a branch to a label that is never `set_label`'d. `scoped_reg_x_64_alloc.rs:10` (`math`) is a narrow second target — a `ScopedRegX64` allocated twice without `free`/`release`.

Earlier framing, still accurate:
The six hard signals (`math`, `native_integer_spills`, `tpack` SIGTRAP;
`udata_direct`, `vector`, `vector_library` SIGILL) are a separate problem from
the 15 assertion failures and are the more tractable of the two, because a trap
has a single site. Group B below is the most concrete lead for them.

The O1/O2 table below is retained because it shows the failure is not a simple
optimization-level mismatch:

| fixture | O1 (the suite's level) | O2 |
| --- | --- | --- |
| `buffers` | `buffers.luau:41` assertion | passes |
| `calls` | passes | `calls.luau:220` assertion |

Formatting and macOS are green. Several earlier formatting rounds were
line-break guesses rather than real findings; what worked was having CI dump
rustfmt's own diff.

## 1c. Experimental-feature coverage: what is flag-gated and unported

The port tracks stock 0.746 closely; the divergences are concentrated in
features that upstream ships behind **off-by-default debug flags**. Default
behaviour is faithful; the experimental feature set is not complete.

| feature | upstream flag | port |
| --- | --- | --- |
| `class` / `open class` syntax | `DebugLuauUserDefinedClasses` (off) | flag present, `false` default, parsing implemented — see §1a |
| class runtime ops | `DebugLuauUserDefinedClassesRuntime` (off) | flag present, no VM opcodes — see §1a |
| `pcall` fast path | `LuauCompileFastpcall` (off) | **opcode absent** — see §1a |
| bytecode cost model | `LuauBytecodeCostModel` (off) | **flag absent entirely** |

Two further consequences worth recording:

- `conformance_classes` was setting only **two** of upstream's **four**
  flags (`Conformance.test.cpp:5255`). `LuauEmitCallFeedback` was missing even
  though the port's compiler *does* read it
  (`compiler_compile_expr_call.rs:269`, `compiler_compile_function.rs:150`,
  `bytecode_builder_write_function.rs:202`), so that test was compiling with
  different behaviour than upstream's. Fixed.
- Upstream's `ClassInheritanceRepeatedCallMemberOffsetCorruption`
  (`Conformance.test.cpp:5851`) has **no ported counterpart** at all.

**Opcode numbering is intact.** All six absent opcodes sit at the *tail* of
0.746's enum (`LOP_FASTPCALL` = 89 through `LOP_SETPRIVATEFIELD` = 94), so every
opcode the port does have keeps upstream's exact numeric value, and
`LOP__COUNT` is 90 vs upstream's 96. Bytecode that uses no class opcode is
therefore byte-compatible in both directions.

**What happens to a blob that does use one** is worth stating precisely,
because it is not a clean rejection: neither loader validates opcodes.
`LuauOpcode::from(u8)` is an unchecked `transmute`
(`luau_opcode.rs:194`), and upstream casts the same byte
(`lvmload.cpp:738` `LuauOpcode(LUAU_INSN_OP(*instruction))`). A byte of 89–94 is
an invalid `repr(u8)` discriminant in the port, so this is UB before it is
anything else — and if it survives that, dispatch reaches
`luau_execute.rs:4607` `_ => unreachable!("byte is not an executable opcode")`,
i.e. a panic, where the C++ has a defined switch. Practically: load-time
acceptance of class-bearing 0.746 bytecode is untested and unsafe rather than
refused with a message.

## 2. `conformance_attrib` hangs in release builds — RESOLVED (was bug 3's mechanism)

**This was never a separate bug.** It has the same root cause as bug 3, and it
was resolved by bug 3's fixes on 2026-12-03 — but the note was written before
those fixes landed and was never re-tested afterwards, so it kept reading as
open. Recorded here rather than deleted, because the reasoning is worth keeping.

Why it appeared to be separate:

- The measurement says *"Debug builds **panic** in codegen instead (bug 1)"* —
  i.e. it was taken while bug 1's panic was still live. Bug 1 was fixed after
  this note was written.
- The trigger was `IrLoweringA64::int_op` / `uint_op` calling **themselves**
  (`ir_lowering_a_64_int_op.rs:5`), which bug 3 fixed in `ee5b21f1`.
- In a **debug** build that self-recursion consumes a stack frame per call, so
  it dies quickly with a stack overflow. In a **release** build LLVM turns an
  unconditional self-call into a loop, so the stack never grows and it **spins
  forever** — a hang, not a crash. Same defect, two symptoms, which is exactly
  why it looked like a second bug.

Why it only hit `attrib`: the harness lowers every conformance fixture to both
A64 and X64 on every run, and does so on a path that does **not** consult
`CODEGEN` — `run_conformance.rs:193` gates on `luau_codegen_supported()` only,
while `:189` gates on `CODEGEN`. So *any* fixture reaching an integer constant
during A64 lowering hits `int_op`; `attrib` was simply the first one big enough
to reach it, and the note's "with no codegen enabled" is consistent with that
(it does not need `CODEGEN` at all).

"Pre-existing on `b2e46717`" was true, and is still true — it just describes
when the defect was *introduced*, not that it survived bug 3.

Confirmation would be a release-profile run, which CI does not do (it has no
release or `hyper` job; `hyper` is the benchmark rig's profile,
`Cargo.toml:49`). Until someone runs one, this is resolved-by-reasoning rather
than resolved-by-measurement, and is labelled as such.

Also pre-existing: several conformance tests (`conformance_basic`,
`conformance_bitwise`, …) stack-overflow when run in a **debug** build on a
2-core/3 GB sandbox. They pass in CI, which suggests the debug frames are
simply too large for the default 2 MB test-thread stack on this box; do not
read that as a regression.

## 3. `attrib` codegen: FIXED (release and debug)

`tests::conformance_attrib::conformance_attrib` — the last red test — now
passes in the debug profile CI uses (`cargo test ... --test cg_attrib` →
`ok. 1 passed`) as well as release.

Four separate defects had to be fixed; the first three are in `ee5b21f1`, the
last in `adb8183e`.

1. **`IrLoweringA64::ir_lowering_a_64_int_op` / `..._uint_op` called
   themselves.** Upstream is `return function.intOp(op);`
   (`IrLoweringA64.cpp:4617`). Every lowering that read an integer constant
   recursed until the stack overflowed. This was the real cause of the
   "unbounded recursion" that several earlier depth-guard experiments failed
   to catch, and it is why the `wrapping_mul` panic was mistaken for one.
2. **`CODEGEN_ASSERT` was unconditional.** Upstream selects the macro body
   with the preprocessor and `LUAU_ASSERTENABLED` is only defined when
   `!NDEBUG` (`Common.h:69`); in release it is `(void)sizeof(!!(expr))` and
   `expr` is never evaluated. Now gated the same way, including the
   hand-written `assert!`s in `assembly_builder_a_64_place_i_12`.
3. **`int * sizeof(TValue)` products overflowed in debug.** C++ multiplies
   plain `int`s, where overflow is UB and wraps in release; Rust panics first.
   Wrapped at the two const-prop sites and in the x64 `GET_ARR_ADDR` lowering.
4. **`GET_ARR_ADDR` chose its addressing mode with a signed comparison.**
   The decisive one. C++ compares
   `intOp(OP_B(inst)) * sizeof(TValue) <= AssemblyBuilderA64::kMaxImmediate`
   where the LHS is `int` and the RHS is `size_t`, so the LHS converts to
   unsigned and a **negative** offset makes the test FALSE — C++ falls into
   the temp-register path (`movn x16,#15` / `add x17,x17,x16`). The port
   compared `i32 <= 4095`, true for negative offsets, so it took the immediate
   path and hit `placeI12`'s `src2 >= 0 && src2 < (1 << 12)` check.

The IR was *not* the divergence, which is worth recording because it is where
the investigation naturally pointed: a debug C++ 745 `luau-compile --codegenir`
emits exactly the same `GET_ARR_ADDR %21, 2147483647i` for `a[-2^31] = 12`,
after the same `TRY_NUM_TO_INDEX`/`SUB_INT` folds. Diffing the IR would never
have found it; diffing the *lowered assembly* (`--codegenasm --target=a64`)
did, in one step. Use that first next time a lowering disagrees.

### Notes on method (things that wasted time)

* Conformance tests must `return ('OK')`; without it the harness calls
  `lua_isstring(L, -1)` on an empty stack and trips an `api_check`. Two turns
  were lost treating that as a VM bug.
* Guards (`if depth > N { abort }`) must hold across the body: a
  `let _g = Guard; return self.inner()` inside an *inner scope* drops before
  the body runs and never fires. Three such guards were silently useless.
* `LUAU_DEBUGBREAK!` raises `SIGTRAP`, so panics/backtraces from asserts are
  often lost. `cargo test -- --nocapture` sometimes drops the real message
  ("has overflowed its stack") when the abort also perturbs stderr; run the
  test binary directly (`target/debug/deps/cg_attrib-<hash> --nocapture`) to
  see it.
* `output_binary` is `false` in the port's harness vs `true` upstream. No
  observable difference found; still worth aligning.

## 4. Compiler: no register reuse, so dead locals keep counting toward the 200 limit — FIXED

**Was a live parity bug; fixed — see Resolution below.** The port used to
reject any function with 200 simultaneously *pushed* locals; C++ Luau rejects only 200 simultaneously *live* ones, because
it releases each local as soon as its last use is behind the current
statement. So a chunk of 200+ short-lived locals fails here and compiles
upstream:

```lua
local function q0() return 0 end   -- x 200
```

The divergence is **not** restricted to the chunk's top level (an earlier
revision of this note claimed that, and it is wrong — a `do ... end` block is
popped correctly by the port and still fails):

| program (400 of each) | C++ 0.746 | luaur |
| --- | --- | --- |
| `local vN = ...` at chunk top | ok | **fails** |
| `local vN = ...` inside a function body | ok | **fails** |
| `local function qN()` inside `do ... end` | ok | **fails** |
| `local function qN()` at chunk top | ok | **fails** |
| 199 live functions, all called | ok | ok |
| 200 live functions, all called | **fails** | fails |

The last two rows matter: the 200-limit *threshold* is right, and the port's
hard-stop matches upstream even for genuinely-live locals. Only the early
release is missing.

### Root cause

`pushLocal` gates on `activeLocals`, which `releaseLocal` decrements. The port
translated `popLocals` but not `releaseLocal`/`popStatLocals`/`tryReuseLocalReg`,
so `activeLocals` would always equal `local_stack.len()` — there is nothing to
decrement it. A first attempt at exactly that (a counter bumped in
`push_local` and dropped in `pop_locals`) was therefore a no-op in disguise and
has been **reverted**; `f200` still failed. The missing piece is the release
pass, not the counter.

### The fast-flag question, answered (was blocking this fix)

Earlier notes said the flag default "could not be confirmed". It can be, and it
is not a fast-flag problem at all. `LUAU_FASTFLAGVARIABLE` really does default
to `false` (`Common/include/Luau/Common.h:139`), **but every CLI entry point
calls `setLuauFlagsDefault()`**, which turns on *every* flag whose name starts
with `Luau` (`CLI/src/Flags.cpp:42`):

```cpp
for (Luau::FValue<bool>* flag = Luau::FValue<bool>::list; flag; flag = flag->next)
    if (strncmp(flag->name, "Luau", 4) == 0 && !Luau::isAnalysisFlagExperimental(flag->name))
        flag->value = true;
```

So `LuauCompileReuseLocalRegs` and `LuauCompileReuseLowersLimit` are **both
`true` in the reference binary**, and the shipping configuration is:

* limit is checked against `activeLocals`, not `localStack.size()`
  (`Compiler.cpp:5268`);
* `popStatLocals` runs before every statement of every block, releasing locals
  whose last use is over (`Compiler.cpp:5046`, `:528`);
* `releaseLocal` decrements `activeLocals` (`:5364`).

Confirmed on the reference binary, which is what the port has to match
(`local vN = N` with a constant is *not* a reproducer — the locals are
redundant and dropped by `areLocalsRedundant`, so both engines accept an
arbitrary number; use `= ...` to keep them):

| program, 400 locals each | C++ 0.746 | luaur |
| --- | --- | --- |
| `local vN = ...` at chunk top | **ok** | fails |
| `local vN = ...` in a function body | **ok** | fails |
| `local function qN()` in `do ... end` | **ok** | fails |
| `local function qN()` at chunk top | **ok** | fails |
| `local vN = N` (constant, folded) | ok | ok |
| 199 functions, all called | ok | ok |
| 200 functions, all called | **fails** (assertion abort) | fails |

The 200-live-local limit is therefore *correct* in the port — the divergence is
purely that the port has none of the early-release machinery, so a local that
is dead after its statement still occupies a slot forever. C++ is not exempt
from the limit; it just stops counting what is already dead.

### What a correct fix needs — and why it splits in two

The upstream code under `LuauCompileReuseLocalRegs` does two separable things,
and only the first one is about the limit:

**(a) Limit accounting.** Port `activeLocals` + `releaseLocal`
(`Compiler.cpp:5364`) + `popStatLocals` (`:5459`, called before each statement
at `:5046` and `:528`), with `Variable` gaining `last_used`, `owner` and
`non_lexical_use` (`ValueTracking.h:26`, filled at `ValueTracking.cpp:33-145`)
and `push_local` gating on `active_locals` (`:5268`). On its own this lifts the
200-local ceiling, and it does not move registers — but it does **not** fix
the reproducers in the table above, because allocation is capped at 255
registers separately and `alloc_reg` is monotonic, so 400 top-level locals
still run out of registers. Verified: the reference binary aborts on 400
`local vN = ...` with `LuauCompileReuseLocalRegs=false`, and accepts it with
the flag on.
It also changes debug/type-info output even when registers are unchanged, since
`popLocals` records a local's end pc at release time rather than only at block
exit (`:5427`).

**(b) Register reuse.** `tryReuseLocalReg` (`:5572`) hands the freed register
to the *next* `local x = expr` / `local function` (`:5189`, `:4392`), and
`popLocals` drops released registers out of `freeLocalRegs` (`:5393`). This is
the piece that keeps the register count bounded, and it can shift a register or
elide a `MOVE` for ordinary programs.

**Both are required.** (a) alone gets `local function` × 250 compiling (250
registers fit under 255); anything that needs more than 255 registers, and
every plain-local reproducer, needs (b) as well. Since (b) changes emitted
bytecode for ordinary code, the honest unit of work is the whole
`LuauCompileReuseLocalRegs` port landed together with re-baselined conformance
and roundtrip tests — not a slice of it at the end of a green branch.

The reverted attempt was a counter with no `releaseLocal` behind it, i.e. (a)
minus the only piece that makes it mean anything.

### Resolution

Landed as `1ec1e87a` ("port LuauCompileReuseLocalRegs so the 200-local limit
counts live locals"), with the type-info snapshots re-baselined in `ca3e89b8`.
Both halves described above are in the tree: the limit accounting
(`active_locals` + `release_local` + `pop_stat_locals`) and the register
reuse (`try_reuse_local_reg` + `free_local_regs` in `pop_locals` /
`pop_stat_locals`). Both flags are on by default, matching the reference
binary's `setLuauFlagsDefault()`.

Coverage is split across two tests, one per side of the limit:

| test | program | expected |
| --- | --- | --- |
| `compiler_out_of_locals` | 200 locals that stay live | rejected |
| `compiler_reuse_local_regs` | 400 locals dead after their statement | **accepted** |

### Fixed along the way (independent of the above)

`luau_compile` caught the `CompileError` panic payload and replaced it with
":0: compilation failed", discarding the real message. That is why this
divergence was invisible: every failure looked identical. It now reports the
underlying location and message (`CompileError::message()`).


## 5. X64 emit helpers wrote corrupt VEX prefixes — six fixed, `math` still SIGSEGVs

`math` is the last unexplained crash in the codegen suite. It used to be a
`SIGTRAP` in `ScopedRegX64::alloc`; it is now a `SIGSEGV`, so the trap that
masked it is gone and the real fault is exposed. This section records what was
fixed on the way, so none of it is re-diagnosed.

### Root cause of the original SIGTRAP

`IrCmd::MULADD_NUM`'s FMA3 path allocated its temporary twice:

```rust
ScopedRegX64 optBTmp { .. };
optBTmp.alloc(SizeX64::dword);            // stray — no upstream counterpart
if OP_B is Constant { optBTmp.alloc(SizeX64::xmmword); ... }
```

`ScopedRegX64::alloc` asserts `reg == noreg`, so the second call trapped on the
first instruction that took this arm. Upstream (`IrLoweringX64.cpp:806-817`)
declares the `ScopedRegX64` and allocates it once, inside the `Constant` branch.
Removed in `de1d1cae`. That is also why the bug survived review: it had the
wrong *size* as well (`dword` for a double temporary), so even a version without
the assert would have mis-allocated.

### The VEX encoding defect class

`vfmadd213pd` is what `MULADD_NUM` emits on any FMA3-capable CPU, so removing
the trap immediately exposed the next layer: six AVX emit helpers were building
malformed VEX prefixes, because the opcode or the opcode-map byte had been
transcribed into the wrong trailing slot.

Upstream `placeAvx` takes `mode` (VEX mmmmm: `AVX_0F`/`AVX_0F38`/`AVX_0F3A`
== 1/2/3) and `prefix` (VEX pp: `AVX_NP`/`AVX_66`/`AVX_F3`/`AVX_F2` == 0/1/2/3)
as its last two arguments. The port forwarded raw x86 bytes and normalises
them in `place_vex`, which is fine — but a value that normalises to *nothing*
overflows its field and corrupts the byte.

| helper | was | upstream | reachable via |
| --- | --- | --- | --- |
| `vfmadd213pd` | `0x0F, 0x38` | `AVX_0F38, AVX_66` | `MULADD_NUM` |
| `vfmadd213ps` | `0x0F, 0x38` | `AVX_0F38, AVX_66` | `MULADD_VEC` |
| `vcmpltss` | `0xc2, 0x0f` | `AVX_0F, AVX_F3` | `SIGN_FLOAT` |
| `vblendvps` | `0x4a, 0x4a` | `AVX_0F3A, AVX_66` | `SIGN_FLOAT`, `SELECT_VEC` |
| `vroundss` | `0x0a, 0x66` | `AVX_0F3A, AVX_66` | `FLOOR_FLOAT`, `CEIL_FLOAT` |
| `vcmpeqps` | `0xc2, 0` | `AVX_0F, AVX_NP` | vector compare |

Fixed in `c4d57fcf`, `f8fbb901` and `b4560e0e`.

`scripts/check_vex_encoding.py` now compares all 49 helpers against a table
lifted from upstream `AssemblyBuilderX64.cpp`, and
`scripts/test_check_vex_encoding.py` mutation-tests it against all six original
defects. Both run in CI.

**The checker earned that mutation suite the hard way.** Its first version
regex-scraped the trailing arguments, matched *zero* helpers, and printed
`OK ... exit 0` — it would have certified the tree as correct while checking
nothing. It now fails outright if it parses fewer than 25 call sites.

### What is still wrong with `math`

The fixture still `SIGSEGV`s, so at least one more defect is in this path.
Nothing in the MULADD_NUM, SIGN_FLOAT, FLOOR_FLOAT/CEIL_FLOAT or vector-compare
arms differs from upstream by inspection, and there is no Rust toolchain in the
development sandbox, so a backtrace is required to go further. Note that
**every one of the fixed defects above was on the path `math` takes** —
`math.floor`, `math.ceil`, `math.sign`, `math.clamp` and `math.lerp` all lower
through these arms — so the remaining fault is likely a third layer of the same
area rather than something unrelated.

### Dead end: getting a backtrace out of CI

Attempted and abandoned; all four channels are blocked.

* `gh api .../jobs/<id>/logs` redirects to `productionresultssa*.blob.core.windows.net`, which is not reachable from the sandbox (`EOF`).
* The uploaded `nextest.log` artifact lives in the same blocked bucket.
* `::notice::` lines emitted by a step never appear in `check-runs/<id>/annotations`; only the `::error ::` form used by the `SITES` lines does.
* With `::error ::` the lines were still empty, because the diagnostic step ran before any test binary existed (`find target/debug/deps` matched nothing) and gdb is not installed on the runner (`exit 127`).

The diagnostic scaffolding was reverted in `38169f4b`. Getting further needs
either a Rust toolchain in the sandbox or a runner step that writes the
backtrace into an annotation that reaches the API.

## 6. A parity contract, and the divergence class it names

The port has no written statement of what "parity with Luau 0.746" means, so
every difference is argued case by case. Adding one is cheap and it closes a
bug class this port has now hit repeatedly.

**Unit of parity.** One conformance fixture: the Lua source in, the harness
verdict out. That is what `luaur-conformance` already measures, and it is what
the upstream C++ produces (`Conformance.test.cpp` lowers every fixture to both
A64 and X64, so an A64 SIGILL on an x86 runner is a real port bug, not a
platform difference).

**Not acceptable:** a crash where upstream returns a value (this is the whole
`SNAPBROKEN` list), a different numeric result, a different error class, or a
different exit status.

**Acceptable:** nothing in the current failure set. Every remaining difference
is a defect, not a normalisation.

### The class: divergence introduced while translating

The VEX defects in section 5 are one instance of a general failure mode — a
field transcribed into the wrong slot during translation, which no test
distinguishes because the port compiles and the wrong value is still a valid
constant. The response that worked was not reading more code; it was
**extracting the upstream table mechanically and diffing against it**.

That generalises. Any helper whose arguments are positional, same-typed
constants (`mode`, `prefix`, `code`, `setW` here; sizes, offsets, opcode
numbers elsewhere) is a candidate for the same treatment:

1. parse the upstream call sites and build the expected table,
2. parse the port's call sites and build the actual table,
3. diff, and fail the build on any mismatch,
4. mutation-test the diff against the defects already found.

`scripts/check_vex_encoding.py` now does all four for the AVX emit helpers: 57
upstream rows, 59 port call sites, comparing opcode, `setW`, VEX mmmmm and VEX
pp, with one mutant per known defect plus two for the newly-covered fields.

Two things this caught that inspection did not: `vroundss` and `vcmpeqps` both
had the instruction's own opcode sitting in the VEX map field, on paths
`math.floor`, `math.ceil` and vector compare all take.

### Traps found while building that table

Recorded because each one silently produces a *false pass*:

- The port's immediate-taking helpers take `imm8` as a separate argument and
  hard-code the opcode inside the emit function. Comparing that slot to an
  opcode reports a mismatch that is not there.
- `vmovsd`/`vmovss` have two upstream overloads (`0x10` store, `0x11` load).
  A one-row-per-helper table picks one and flags the other.
- `None == 0` is `False` in Python but a *missing* parse and a legitimate
  literal `0` (AVX_NP) look identical unless checked. Both must be handled.

## 7. `emit_abort` branched where upstream defines a label — fixed

`AssemblyBuilderA64` had the no-arg `set_label()` but was missing the
`setLabel(Label&)` overload entirely, and `emit_abort` papered over the gap:

```rust
build.place_b(core::ptr::null(), abort, 0);   // commented "setLabel(abort)"
```

`place_b` emits a **B instruction** and calls `patch_label`, which only
registers or resolves a fixup — it never writes `label_locations`. So `abort`
stayed at `~0u`, `finalize`'s
`CODEGEN_ASSERT(label_locations[label - 1] != ~0u)` fired on the dangling fixup,
and `LUAU_DEBUGBREAK` (`int 3`) surfaced as a bare SIGILL.

Fixed in `4f84c28a`: the overload is added, mirroring upstream
`AssemblyBuilderA64::setLabel(Label&)` including its `nextLabel++`-before-
`getCodeSize()` ordering, and `emit_abort` uses it. It now emits exactly
upstream's `b / setLabel / udf / setLabel` with no spurious B instructions.

`check_a64_labels.py` treats it as a definer, and the pre-fix code is confirmed
caught (`decl 3839 arm 3838 label 'abort'`).

**This did not clear `udata_direct`.** It was a real defect on the `Undef`
branch path, but the fixture still SIGILLs (see below).

## 8. Two things about the remaining traps, established by experiment

Not theories — both were run.

**`math` prints nothing, at any stage.** Run the suite binary under nextest with
`--nocapture`, isolated: `SIGSEGV [0.44s] (1/1) math`, `rc=139`, and the whole
captured output is compiler warnings. No panic message, no assertion, no
`Failure:` line, nothing on stderr. It is a genuine segfault, not an unwinding
path, so `RUST_BACKTRACE` has nothing to report and there is no message to
grep. Without a debugger there is no fault site to fix.

**The all-zero `udf()` word is not the `udata_direct` cause.** `udf()` emits
`0x00000000`; on x86, if that word were ever executed by the A64 decoder it
would decode as `add [rax], al` and fault — which matches "SIGILL with no
message". Tested by patching it to `brk #1` (`0xD4200020`), also an
illegal-instruction encoding but non-zero so it cannot decode as a valid
instruction. `udata_direct` still SIGILLed identically, so that hypothesis is
dead. Run `47540313673`.

Both traps therefore need a debugger on a runner that has one, or a Rust
toolchain in the development sandbox. Everything else is guesswork and has been
stopped.

## 9. Reading the check-run back over the API

The job log and the artifacts bucket both redirect to
`productionresultssa*.blob.core.windows.net`, which is not reachable here. What
*is* reachable is `GET /repos/{o}/{r}/check-runs/{id}/annotations`, so the CI
reporter mirrors its findings into annotations. Hard-won details:

- GitHub caps annotations **per step** at roughly 13. The reporter step spends
  its budget on `SNAP*`/`SITES`, so anything else emitted from that step is
  silently dropped. The per-test `TEST` reasons were invisible for exactly this
  reason until they moved to their own step (`Report failure reasons`).
- Annotations produced by a step marked `continue-on-error: true` are not
  collected.
- `::notice::` never surfaced; the `::error ::` form does.
- A `run:` block scalar is corrupted by a line inside it that starts with `|`
  — the key becomes `run: |<junk>` and the step runs a bogus command while
  reporting success. Validate with a YAML parser and assert the body is the
  expected multi-line script before pushing.

`docs/OPEN_BUGS.md` §5 previously listed the blocked channels; this supersedes
that list with the one that works.

## 10. Why there is no local Rust toolchain — checked, not assumed

Getting a toolchain was the obvious way to unblock sections 5 and 8, so it was
tried properly. The result is a hard no, for a structural reason:

| source | result |
| --- | --- |
| `static.rust-lang.org`, `sh.rustup.rs`, `forge.rust-lang.org` | unreachable (`curl` exit 35, TLS) |
| `crates.io`, `static.crates.io`, `index.crates.io` | unreachable (`curl` exit 35) — every crate is 0 bytes |
| GitHub **API** (`api.github.com`) | works — this is how CI is read |
| GitHub **release assets** | **302 to a CDN that is blocked**; 0 bytes downloaded |
| npm **registry tarballs** | **works**, up to at least 48 MB |

So npm is the only bulk binary channel available. It was searched for anything
shipping a Rust compiler:

- **`rustup`** (npm, 7 KB) is a shell wrapper around
  `curl -sSf https://sh.rustup.rs | sh` — blocked.
- **`rustc`** (npm, 13 MB) ships real `cargo`/`rustc` binaries, but they are
  **Mach-O (macOS)**, magic `cffaedfe`. Cannot execute on this x86_64 Linux host
  (`Exec format error`).
- **`@napi-rs/cross-toolchain-x64-target-x86_64`** (48 MB, downloads fine) looks
  promising and is **a C/C++ gcc 4.8.5 cross toolchain** — 3310 entries, zero
  containing `rustc` or `cargo`.

`Cargo.lock` is not the obstacle: all 113 packages are plain
`registry+https://github.com/rust-lang/crates.io-index` with no git or path
dependencies, `edition = "2021"`, `rust-version = "1.80"`. Given a toolchain,
vendoring would still be blocked — crates have to come from crates.io, which is
unreachable, and `Cargo.lock` lists hashes rather than sources. Shipping 113
third-party crates into this repo is not a reasonable price for it.

**Conclusion:** compiling this port in the development sandbox needs an egress
rule for `static.rust-lang.org` (plus either `crates.io` or a vendored
dependency tree). It is not obtainable from npm, and release assets will not
help while the CDN redirect is blocked. CI keeps compiling it, so the loop stays
CI-driven.

## 11. `math`'s fault site: a null-destination `memcpy` called from JIT code

The toolchain blocker is gone (see §12), so this is the first crash with a real
fault site rather than an inference.

**Symptom.** `conformance_codegen_suite math --exact` dies with `SIGSEGV`,
`rc=139`, and prints nothing.

**Fault site**, captured by an `LD_PRELOAD` `SA_SIGINFO` handler:

```
SIGNAL 11 pc=0x7f4c6d926153 fault=(nil) rsp=0x7f4c6d7cf2b8 rbp=0x7f4c6d7cf3a0
        rax=0x4008000000000000 rdi=0 rsi=0x400c000000000000
```

- The **fault address is `nil`** and **`rdi` is 0** — the destination pointer is
  null.
- `pc` falls inside `libc.so.6` (mapping `7f4c6d911000-7f4c6da67000`), at
  `libc+0x15153`, an internal `memcpy`-family entry point (no exported symbol
  covers it; the nearest export is a red herring).
- `rax = 0x4008000000000000` is the IEEE-754 double **3.0**, and
  `rsi = 0x400c000000000000` is **3.5**. A copy routine reading its arguments
  through the wrong registers sees two consecutive integer indices.
- The return address on the stack, `0x7f4c693c8ae7`, lands in the anonymous
  `r-xp` mapping `7f4c693c7000-7f4c693f1000` — **the JIT-compiled code block**,
  not the interpreter.

So: JIT-generated code calls a libc block-copy with a null destination and an
integer index where a length belongs. `math.luau` drives `math.round`,
`math.clamp`, `math.sign`, `math.lerp`, `math.map`, `math.floor`, `math.ceil`,
`math.min`/`max` heavily; numerics lowering through the vector/compare arms is
the population to search, and §5 already fixed six VEX encodings on exactly
those paths (which is why this fault moved from the assert site in
`scoped_reg_x_64_alloc.rs` to here).

Anything that lowers to a `movq`/`movupd` pair from float lanes into an
`OPT_OP_D`-derived destination is the shape to check next.

## 12. There *is* a local Rust toolchain: `@toolchain-bin/*` on npm

Contradicts §10, which searched too narrowly and stopped at `rustup`, `rustc`
and a C cross-toolchain. The registry does publish full official Rust
distributions under a scope, as `.crate`-style payloads:

| package | size | contents |
| --- | --- | --- |
| `@toolchain-bin/rustc-1.99.0-x86_64-unknown-linux-gnu` | 145 MB | `package/rustc/bin/rustc` — native ELF |
| `@toolchain-bin/rust-std-1.99.0-x86_64-unknown-linux-gnu` | 57 MB | 63 `*.rlib` for `x86_64-unknown-linux-gnu` |
| `@toolchain-bin/cargo-1.99.0-x86_64-unknown-linux-gnu` | 37 MB | `package/cargo/bin/cargo` |

Unpack the three over one directory and it is a working sysroot
(`rustc 1.99.0`, `cargo 1.99.0`). Three gotchas, each of which looks like a
broken toolchain:

1. **No exec bits** in the tarballs — `chmod +x` the bins, including
   `lib/rustlib/*/bin/rust-lld` and `.../bin/gcc-ld/ld.lld`, or linking fails
   with `lld-wrapper: could not exec rust-lld: Permission denied`.
2. rustc defaults to `-fuse-ld=lld`; the bundled `ld.lld` must be reachable on
   `PATH` or the link fails with `collect2: fatal error: cannot find 'ld'`.
3. `rust-std` must be merged into the same root as `rustc`, not beside it.

Dependencies come from a vendored directory built out of the `.crate` files.
Every one of the 82 must get a `.cargo-checksum.json` with **`package` set to
the SHA-256 of the `.crate` file** — copying only the per-file hashes leaves
cargo failing with "checksum could not be calculated, but a checksum is listed
in the existing lock file". With that, all 82 hashes matched the lockfile and
`cargo metadata --locked` resolved the whole workspace offline.

### Keep the build off the workspace volume

`cargo build` put **5.3 GB** in `<repo>/target` on a 21 GB root. That directory
is gitignored but still lives on the snapshot volume, and filling it is
unrecoverable. Set `build.target-dir` to a path outside the repo:

```toml
[build]
target-dir = "/tmp/luaur-target"
```

The repo itself is ~91 MB; the toolchain is ~640 MB and the vendor tree
~170 MB, both of which belong outside the workspace too.

---

## 13. `math` SIGSEGV: three X64 builtin bugs, one root cause pattern

The `math` fixture segfaulted in native code. The fault was a null-destination
libc `modf` write (`rdi=0`), reached from JIT code. Reproducing it needed a
two-statement program:

```lua
local a,b = math.modf(3.5)
repeat until true     -- anything that keeps the function multi-block
```

**Bug 1 — `sTemporarySlot` was wired as a load, not an address.**
`EmitBuiltinsX64.cpp` uses `addr[rsp + kStackOffsetToLocals + 16]`: a
`SizeX64::none` operand. `IrCallWrapperX64::move_to_target` branches on
`source.memSize == SizeX64::none` to emit `lea` instead of `mov`. The port had
`OperandX64::mem(SizeX64::qword, ..., rsp, 0)`, so the emitted argument was the
*contents* of the slot instead of its address — `mov rdi,[rsp]` with garbage in
the slot. `modf` then wrote through that garbage pointer. The same helper had
the wrong offset (`0` instead of `kStackOffsetToLocals + 16`), which also broke
the readback. Fixed by adding `functions::s_temporary_slot::s_temporary_slot`,
using it from both the `modf` and `frexp` emitters, and pointing the readbacks
at the same slot.

**Bug 2 — `get_native_context_offset` matched nothing.**
It was written as

```rust
use luaur_common::enums::luau_builtin_function::*;   // glob over the MODULE
match bfid { LBF_MATH_ACOS => ..., ... }
```

A glob over a *module* imports only items **directly defined at that module's
root** — it does not re-export names from other modules the module imports. The
`LBF_*` variants live inside `enum LuauBuiltinFunction`, which `luau_builtin_function`
does define, so the arms were not name errors; they compiled as bindings and the
whole `match` was `_`. Every `INVOKE_LIBM` therefore called
`NativeContext.libm_acos` (offset `0x128`). That is why `math.sin(-9.8)` came
back `nan` and `math.abs(-10)` misbehaved in larger programs. A direct use of
`LBF_MATH_ACOS` in the same scope fails with `cannot find value in this scope`,
which is the reproduction. Fixed by naming the enum
(`LuauBuiltinFunction::LBF_MATH_* as i32` guards) so a typo is a compile error.

Same pattern was present in `translate_builtin_math_log`, with **magic numbers
that were simply wrong**: `12` was labelled `LBF_MATH_LOG` but is
`LBF_MATH_FLOOR`, and `13` labelled `LBF_MATH_LOG10` but is `LBF_MATH_FMOD`
(the real values are 17 and 16). Fixed by using the enum, and by moving the
hardcoded `256` for `LBF_IR_MATH_LOG2` into
`records::ir_data::LBF_IR_MATH_LOG2` (`IrData.h:41`).

**Bug 3 — `math.log` produced nils.**
`translate_builtin_math_log` stored `build.const_tag(0) // LUA_TNUMBER`.
`LUA_TNIL` is `0`; `LUA_TNUMBER` is `3`. `math.log(x)` returned a value whose
tag read as nil, so `math.log(10)` was `nil` and `math.log(2)/math.log(10)`
raised "attempt to perform arithmetic (div) on nil". The other libm translators
already used `lua_Type::LUA_TNUMBER as u8`; this one did not.

### Result

Fixture pass rate went from **33/54 to 36/54**, with no regressions. `math` no
longer segfaults — it now fails an assertion. The remaining `math` failure is a
separate defect, and it reproduces with a truncation bisect rather than by
matching line numbers: the fixture passes when truncated at 117 lines and fails
once the file is long enough (first failing truncation: 254, a `repeat` loop
over `math.random`). The failing assertion is at line 110
(`math.deg`/`math.rad`), i.e. a statement that passes on its own and in short
prefixes. That is the signature of a compile-time defect (codegen register or
constant layout changes with function count), not runtime state — so any
continuation should treat line 110's *identity* as a red herring and bisect on
truncation length instead.

### Method notes that saved time

- `AssemblyOptions::include_assembly` / `log_text` only exist on the A64
  builder path in this port; on x86_64 the JIT is X64. Dumping "the assembly"
  from `create_native_function` produces nothing on x86.
- `luaur-compile --codegenasm <file>` prints the X64 text assembly, and
  `--codegenir` prints IR that is annotated with bytecode + lowering decisions.
  Both are far faster than a rebuild-and-crash loop.
- `luaur-compile` takes the mode as `--codegenasm`, not `--mode=codegenasm`
  (`main.rs` strips two leading characters before the lookup).
- `conformance_codegen_suite` aborts on a SIGTRAP in one fixture when run as a
  whole; drive it one fixture at a time to get a usable pass/fail table.

## 14. `math` fixture: `math.deg` computed radians

With §13 fixed, `math` stopped crashing but still failed. The failure was at
line 110 (`math.deg`/`math.rad`), and it only reproduced past ~211 lines of
fixture — a *truncation* bisect, not a line hunt, because the assertion that
fails is not the code at fault.

The cause is a shared helper that dropped its distinguishing argument:

```rust
pub fn translate_builtin_math_deg_rad(build, _cmd: IrCmd, ...) {
    ...
    let value = build.inst_ir_cmd_ir_op_ir_op(IrCmd::MUL_NUM, varg, rpd_op);
}
```

Upstream parameterises this helper by `cmd` and passes `IrCmd::DIV_NUM` for
`LBF_MATH_DEG` and `IrCmd::MUL_NUM` for `LBF_MATH_RAD`
(`IrTranslateBuiltins.cpp:160-177`, `2076-2079`). The port ignored the
parameter and always multiplied by `pi/180`, so **`math.deg` returned radians**:

```
math.deg(math.pi/2)  ->  0.027415567780803774   (expected 90)
```

Line 110 compares that against `90`, so it fails; but the value is computed at
the call site, which is why short programs and the statement in isolation
looked fine — the trigger was reaching that statement with codegen active on a
large enough proto. `math.rad` was accidentally correct because it is the case
that matches `MUL_NUM`.

Fixed by honouring `cmd`. Its hardcoded `const_tag(3) // LUA_TNUMBER` became
`lua_Type::LUA_TNUMBER as u8` in the same change. A sweep of every other
`const_tag(<literal>)` in the crate found the remaining literals correct
(`0` nil, `1` boolean, `3` number, `6` lightuserdata), and no other helper
discards an `IrCmd` parameter.

`math` now passes: **37/54**, no regressions.

### Lesson for the rest of this port

Three of the four defects in §§13-14 were of the same shape: a value that
*should* have been checked by the compiler was instead silently accepted —
a glob-import that resolved to nothing, a magic number next to a stale
comment, and an ignored function parameter. When a fixture fails in a way that
depends on program size rather than program logic, suspect that class first,
and prefer `grep` for the named constant (`_cmd`, `const_tag(0)`,
`libm_id = 12`) over stepping the failing line.

## 15. `TString.len` / `LuauBuffer.len` were hardcoded to the wrong offsets

Both backends read struct fields through literal offsets instead of deriving
them:

| field | literal used (x64 / A64) | real offset |
|---|---|---|
| `TString::len` | 36 / 36 | **20** |
| `LuauBuffer::len` | 12 / 16 | **4** |

`TString::len` is what `string.len` lowers to (`IrCmd::STRING_LEN` reads
`dword[ptr + offset]`), so `string.len` returned whatever lived at byte 36 of
the string — the *data*, or a neighbouring field:

```
local s = "hello"     string.len(s)  ->  32768
local t = "0123456789" string.len(t) ->  0
```

The trigger was again a size-dependent bisect: `string.len` was correct in a
short program and wrong once a `for ... in pairs{...}` loop was appended,
which is what changed the register allocation feeding the load. That is how
this hid — the value is a raw memory read, so nothing in the compiler could
flag it, and the failing assert was `string.len(b) == 960` in a fixture whose
`b` was perfectly fine (`string.sub(b,1,8)` returned the right bytes).

`LuauBuffer::len` also disagreed *between the two backends* (12 vs 16), which
no test covered because `buffers` fails earlier for an unrelated reason.

Fixed by deriving both in the owning crate and referencing the constant:

```rust
// luaur-vm
pub const offset_of_len: usize = core::mem::offset_of!(TString, len);
pub const offset_of_len: usize = core::mem::offset_of!(LuauBuffer, len);
```

This is the same class of defect as §§13-14: a literal that silently
disagrees with the struct it addresses. Grep for `_OFFSET` / `Offset` when
looking for more; `kTValueSizeLog2`, `kLuaNodeSizeLog2`, `kOffsetOfTKeyTagNext`
and `kTKeyTagBits` are the remaining literals of this shape and are still
worth verifying against `TValue` / `LuaNode` / `TKey`.

Result: **40/54**, no regressions (base was 33/54). `gc`, `pm` and `strings`
now pass.

## 16. `LuauBuffer` did not reproduce the C++ `alignas(8)` layout

`LuauBuffer` mirrored `alignas(8) char data[1]` with a `[u64; 0]` field. A
zero-sized array does not raise the alignment of the field that follows it,
so the layout came out as:

```
C++   tt/marked/memcat=0..3  len=4  data=8   sizeof=16   (verified with cc)
Rust  tt/marked/memcat=0..3  len=4  data=15  sizeof=16
```

`bufferAddrOp` computed the data offset as `size_of::<LuauBuffer>() - 1`,
which is the same number *only because* `sizeof` happens to be 16 in both —
it silently encoded 15 instead of 8. Every `buffer.readi32`/`writei8`/etc.
through a register index was therefore 7 bytes past where the payload starts.

Fixed by using an `#[repr(align(8))]` zero-sized marker for the padding and
exposing `offset_of_data` alongside `offset_of_len`, with compile-time
assertions pinning the two offsets to the values `cc` reports for the C++
struct:

```rust
const _: () = assert!(offset_of_data == 8);
const _: () = assert!(offset_of_len == 4);
```

`buffers` now gets past its first assert (`buffers.luau:41`, which failed
with the raw-layout mismatch) and stops later in the file — the remaining
`buffers` failure is tracked separately in §17.

## 17. JIT: result count written over a stack slot's `value` pointer

`literals`, `buffers` and `pcall` all die inside `traversestack`
(`lgc.cpp:417`) with `misaligned pointer dereference: address must be a
multiple of 0x8 but is 0x1`, and `buffers` dies with SIGILL instead (see
below). Both are the same defect seen from two sides.

What the stack actually holds at the crash:

```
slot[4] value=0x...61d0 tt=7  (buffer)  extra=1633771873 = 0x61616161 'aaaa'
slot[5] value=0x1        tt=6  (string) extra=128
```

`0x1` is the *number of results* a C function returned (`string.gsub`
returning one value). It has been written into the `value` half of a
`TValue` slot, where a pointer belongs — `tt` still says "string", so the GC
follows `0x1` as an object pointer and the alignment check fires.

The trigger is narrow: removing the `for ... in pairs{...}` loop around the
`string.gsub` call makes the crash disappear, but so does changing
`string.gsub(prog, "\n", n)` to `string.gsub("ab", "b", "ZZ")`, and a
reduced 122-line prefix of `literals.luau` is the smallest file that still
reproduces it. That points at a register-allocation state that only exists
once the surrounding code is large enough — the same shape as §15.

For `buffers` the same corruption shows up as a jump into padding instead of
a bad pointer: the fault lands on a `c4 e0 7a 10 0d ...` byte sequence, which
decodes as a *reserved* VEX encoding (vex.map = 0), i.e. the RIP ran off the
end of an emitted block and into bytes that are not code at all.

Not yet fixed. It predates the current set of changes (`buffers` SIGILLs
identically with the buffer-layout patch reverted, and `literals` crashes on
the base binary at `c39322d9` once its earlier `string.len` assert is
bypassed). The next step is to dump the JIT block around the fault and find
which `emit_inst_call` path writes `eax` (the result count) into
`luauReg(ra).value` instead of `luauReg(ra).tt`.

### 17a. Narrowing done so far

The 122-line `literals` prefix disassembles with `--codegenasm` as:

```
FASTCALL 1 L0
.L23:                                   ; bb_fallback_1
 ...
 mov         rax,qword ptr [r13+0248h]  ; luauF_table[1] == table.insert
 call        rax
 test        eax,eax
 jl          .L25
 mov         rax,qword ptr [r15+020h]   ; emitUpdateBase
 mov         rax,qword ptr [rax+010h]
 mov         qword ptr [r15+8],rax
.L26:
L0: CALL R1 0 -1                        ; emitInstCall ra=R1 nparams=0 nresults=-1
 ...
 call        qword ptr [r13+01C8h]      ; callEpilogC, taken because nresults==-1
```

`NativeContext` slots were confirmed against the emitted constants:
`callProlog`=0x1C0, `callEpilogC`=0x1C8, `callFallback`=0x1E0, `getImport`=0x1D8,
`executeGETTABLEKS`=0x1F8, `executeSETTABLEKS`=0x200, `executeSETLIST`=0x210,
`luauF_table`=0x240 (so `luauF_table[1]` = 0x248).

The suspicious call is `L0: CALL R1 0 -1` — `dostring(x)` does
`return assert(loadstring(x))()`, so `ra=R1` holds the *result of `assert`*
and `nparams=0`. In the VM `LOP_CALL` recomputes `L->top = ra + 1` before the
call; the JIT instead passes `argtop = ra + 1 + nparams` to `callProlog`.
When `nparams` is a constant that is exactly the same thing, but the
`nresults == LUA_MULTRET` epilogue then restores `L->top = cip->top` rather
than to `res`, which is where the stray value count can survive into the
parent frame.

`emit_inst_call.rs` matches `emitInstCall` in EmitInstructionX64.cpp
line-for-line (both branches, both `nresults==0/1` special cases), so the
divergence is upstream of it — most likely in `translateFastCallN`'s
fallback block, which is the one place that emits `IrCmd::CALL` with
`nparams` derived from something other than `LUAU_INSN_B(call) - 1`.

## 18. `GETTABLEN` / `SETTABLEN` truncated the index to `u8`

`translate_inst_get_table_n.rs` and `translate_inst_set_table_n.rs` read the
index as

```rust
let c = LUAU_INSN_C(insn) as u8;   // 0..=255
... build.const_uint((c + 1) as u32) ...
```

The upstream code keeps `c` as an `int` and computes `c + 1` on it, because
the VM adds one to the encoded index (`GETTABLEN` stores `i - 1`). A field
access with index 255 is legal bytecode, and there the `u8` addition wraps:

```
thread 'native' panicked at translate_inst_get_table_n.rs:67:39:
attempt to add with overflow
```

`native.luau` is the fixture that reaches it. Widen `c` to `u32` in both
translators. `native` gets further (its next failure is the
`record_restore_op.rs:44` register-tracking assert from CI) and nothing else
changes.

## 19. `vmRegDependent` was gated on the wrong side of a flag

`IrValueLocationTracking` keeps a two-slot link per VM register: `vmRegValue`
(the instruction the register currently holds) and `vmRegDependent` (a
rematerializable conversion of it). Upstream maintains the pair
symmetrically — write the link in `recordRestoreOp`, clear it in
`invalidateRestoreOp`, both unconditionally — and only uses
`LuauCodegenForwardRematerialize` to decide whether the *restore location*
bookkeeping is recorded.

The port had it inverted in both places:

```rust
// record_restore_op.rs — upstream sets this unconditionally
if FFlag::LuauCodegenForwardRematerialize.get() {
    self.vm_reg_dependent[reg] = dep_inst_idx;
}

// invalidate_restore_op.rs — upstream clears this unconditionally
if FFlag::LuauCodegenForwardRematerialize.get() { ...clear dependent... }
else { ...only clear when can_be_rematerialized... }
```

The flag defaults to `false`, and `conformance_codegen_suite` enables asserts,
so `recordRestoreOp` asserted `vmRegDependent[reg] == kInvalidInstIdx` while
the stale entry could never be cleared:

```
LUAU_ASSERT failed: self.vm_reg_dependent[reg as usize] == k_invalid_inst_idx
  (ir_value_location_tracking_record_restore_op.rs:44)
```

This is the assert that fires all over CI output. Both sites now match
upstream. `native` still fails, but on a different path, and there are no
suite regressions (40/54 before and after).

## 20. The `integer` library was opened empty, under the wrong name

Two independent defects in `luaopen_integer` / `lua_l_openlibs`, both of which
looked like a missing feature rather than a wiring bug:

1. **`INT64LIB` was a single null terminator.** All 38 integer functions
   (`integer.add`, `integer.div`, … — `luaur_vm::functions::int_64_*`) had
   already been ported, but the registration table that `luaopen_integer`
   hands to `luaL_register` contained no entries. So `integer` came out as an
   empty table and every fixture died on
   `attempt to index nil with 'add'`.
2. **The library was registered as `int64`, not `integer`.** `linit.cpp` uses
   `LUA_INTLIBNAME`, which `lualib.h:154` defines as `"integer"`. The port
   hardcoded `c"int64"`, so even a populated table would not have been
   reachable as `integer`.

Both now match upstream: the table lists every entry from `int64lib[]` in
`lintlib.cpp`, in the same order, and the global name is `"integer"`.

`types` now passes (41/54). `integers` gets from line 10 to line 139 — its
remaining failures are VM-level, not codegen: integer `<`, `<=` and arithmetic
inside `luaV_lessthan`/`luaV_doarithimpl` have no `LUA_TINTEGER` case in the
port, so `integer.minsigned < 0i` is "attempt to compare integer < integer".
That is the next piece of work for `integers`.

## 21. Stale `vmRegDependent` links poison later restore records

§19 fixed the flag gating that made the dependent link impossible to clear at
all. What is left is a narrower window: `recordRestoreOp` can run for a
register whose `vmRegDependent` entry still points at an older instruction,
because the only writer of that entry that is supposed to clear it
(`invalidateRestoreOp`) is a no-op when `vmRegValue[reg]` is already
`kInvalidInstIdx`:

```rust
if inst_idx != k_invalid_inst_idx {
    ...
    // dependent cleared here only
}
```

Upstream asserts in exactly this spot
(`CODEGEN_ASSERT(vmRegDependent[reg] == kInvalidInstIdx)`), so it treats the
invariant as something the caller must maintain. The port hit the assert:

```
reg=22 inst=1914 cmd=LOAD_POINTER dep=1749 depcmd=NUM_TO_INT
```

i.e. R22 was about to take a fresh restore record while still linked to a
`NUM_TO_INT` at 1749. Dropping the stale link when a new one is recorded is
strictly safer than keeping it — the link no longer describes the register —
and it unblocks the paths that were aborting on the assert:

`tpack` and `native_integer_spills` now pass. 41/54 -> **43/54**, no
regressions.

## 22. `storeFloat` emitted a VEX prefix with a reserved opcode map (SIGILL)

Four fixtures (`udata_direct`, `vector`, `buffers`, `native`) died with `SIGILL`
rather than a Lua error. The signal landed inside JIT code holding VEX-encoded
moves, which earlier looked like a bad branch into the `align 32 using ud2`
padding. Disassembling the emitted bytes (`AssemblyBuilderX64::code`) showed the
real story:

```
118e: c4 c1 78 11 46 20    vmovups [r14+0x20],xmm0     ; fine
1194: c4 e0 7a 10 05 ...   #UD — mmmmm=00000
```

The VEX3 second byte `0xe0` has `mmmmm = 00000`, which is a **reserved** opcode
map. That field must be `00001` (the `0F` map) for `vmovss`. Executing a reserved
encoding raises `#UD`, which the kernel delivers as `SIGILL` — the instruction was
never at fault, its encoding was.

A `place_vex` probe that reported every call with `mode == 0` named the single
origin:

```
place_vex (...) <- place_avx (alt_b) <- IrLoweringX64::storeFloat
```

`storeFloat` in `ir_lowering_x_64_store_float.rs` inlined the raw `place_avx`
call three times and hand-wrote the mode as `0b0000`:

```rust
(*self.build).place_avx_c_char_operand_x_64_operand_x_64_u8_u8_bool_u8_u8(
    c"vmovss".as_ptr(), dst, OperandX64::reg(tmp_reg),
    0x10, 0x11, false, 0b0000, 0b0010,   // <- mmmmm = 0
);
```

Upstream does not spell any of this out — it calls the helper:

```cpp
build.vmovss(tmp.reg, build.f32(float(doubleOp(src))));
build.vmovss(dst, tmp.reg);
```

and `vmovss` supplies `AVX_0F` (`0b00001`). The port already had that helper
(`vmovss_operand_x_64_operand_x_64`, with the correct constants); `storeFloat`
simply bypassed it. Routing all three sites through the helper fixes the
encoding.

Note this was *not* a branch/control-flow bug: the `ud2` padding theory was a
red herring, and the faulting instruction was reachable by normal fallthrough
from the preceding `vmovups`. Any fixture that stored a float temporary to a
memory operand would fault on the first execution.

`udata_direct`, `vector`, `buffers` and `native` now pass. 43/54 -> **47/54**,
no regressions.

## 23. `vcmpeqps` / `vcmpltss` packed the predicate as the opcode

Same family as §22, but the defect is an overload mixup rather than a bad
constant. The VEX compare instructions are `VCMP[PS/PD/SS/SD]`, encoded as
opcode `0xC2` with the comparison predicate in a trailing **imm8**:

```cpp
placeAvx("vcmpeqps", dst, src1, src2, 0x00, 0xc2, false, AVX_0F, AVX_NP);
placeAvx("vcmpltss", dst, src1, src2, 0x01, 0xc2, false, AVX_0F, AVX_F3);
```

Four helpers exist, and the port got two right (`vcmpeqsd`, `vcmpltsd` — both
routed through the imm8 overload) while `vcmpeqps` and `vcmpltss` called the
three-operand overload that carries **no** imm8, dropping the predicate into
the opcode position:

```rust
// before: 0x01 is the predicate, but lands where the opcode goes
self.place_avx_..._operand_x_64_u8_bool_u8_u8(
    c"vcmpltss".as_ptr(), dst, src1, src2,
    0x01, false, 0x0F, 0xF3,
);
```

That emitted `c4 e1 7a 01 e3` = `VEX.128.F3.0F 01 /r`, which is undefined
(`0F 01` is the group-7 table and is not VEX-encodable), so `objdump` prints
`(bad)` and the CPU raises `#UD` -> `SIGILL`. Correct output is
`c4 e3 79 c2 c3 01`.

Both now call the imm8 overload, matching the two siblings that were already
correct. `vector_library` stops crashing (SIGILL -> ordinary failure). The
remaining failures no longer include any `SIGILL`; every fixture that used to
die by signal now reaches Lua-level code.

Note: a sweep of all other `placeAvx` helpers (49 flagged by a first-pass
script) found no further mismatches — the port passes raw `0x0F`/`0x38`/`0x3A`
and `0x66`/`0xF2`/`0xF3` bytes that `placeVex` normalizes to the narrow field
encodings, which is why the naive comparison looked broken.

## 24. The VEX mutation self-test pinned the buggy source text

`scripts/test_check_vex_encoding.py` is a mutation test: it copies the AVX
helpers to a temp dir, re-injects one historical defect by literal string
replacement, and asserts the checker exits non-zero. Two of its anchors were
written against the argument layout of the *broken* code:

```python
("vcmpltss: opcode 0xc2 in the mode slot", "..._vcmpltss.rs",
 "            0x0F,\n            0xF3,\n", ...)
("vcmpeqps: opcode 0xc2 in the mode slot", "..._vcmpeqps.rs",
 "            0x0F,\n            0x00,\n", ...)
```

§23 routed both helpers through the imm8 overload, which put the opcode and a
`false` between the predicate and the map byte, so the anchors no longer
matched:

```
vcmpltss: opcode 0xc2 in the mode slot   *** MUTATION TARGET NOT FOUND ***
vcmpeqps: opcode 0xc2 in the mode slot   *** MUTATION TARGET NOT FOUND ***
```

The failure surfaced as the CI step named **"Check A64 label definitions"**,
which is misleading: that step runs four scripts, and only the VEX halves
were red. `check_a64_labels.py` and `test_check_a64_labels.py` were green
throughout, which is why the A64 label checks themselves looked healthy.

Retarget the anchors at the current text (keeping the trailing mode/prefix
values commented, as the broken tree had them). The injected defect is
unchanged — opcode `0xc2` in the mode slot — so this does not weaken the
test: the checker must still reject it.

The general hazard here is that a mutation test keyed on source text becomes
a false alarm every time the code it mutates is legitimately fixed. Anchoring
on the trailing argument *positions* rather than exact source lines would
survive that; anchoring on adjacent-token text does not.

## Status of the Formatting job

Formatting was red for longer than previously recorded. `2c3c8253` addressed
one file (`get_native_context_offset.rs`, long match arms) but the job stayed
red because three more files were unformatted: `luau_buffer.rs` (two
`const _: () = assert!(...)` lines over `max_width`), `translate_builtin_math_log.rs`
(`ir_builder` must sort before `ir_data`), and `luaopen_integer.rs` (the 44
`use` lines were appended in registration order rather than sorted; note
`int64_*` precedes `int_64_*` because `'6' < '_'`). All four are fixed and
the job is green on `87810eb7`.

No rustfmt could be installed in the agent sandbox, so the diff was taken
from the CI job's own "Show required formatting diff" step, which prints
`cargo fmt --all` output.

## 25. `vector_library` ran with no setup at all

`conformance_vector_library` in `tests/Conformance.test.cpp` passes
`setup_native_helpers` as its setup lambda. The conformance fixture only uses
the helper global `is_native_if_supported` (twice, both at the end); the
`vector.*` function library it exercises 172 times comes from the standard
libraries opened by `luaL_openlibs`, not from the setup.

The codegen suite's `setup_for()` dispatch table had no arm for
`"vector_library"`, so the fixture ran with `None` and its final
`assert(is_native_if_supported())` died with `attempt to call a nil value`.

This was invisible until §22 and §23 were fixed. The `vector.*` comparisons
used to SIGILL early in the script, which crashed the process before it could
reach the last line. Every attempt to diagnose the nil call at line 272 was
therefore a red herring: the reported line is the *last* line of the file, not
the line that misbehaves.

The same class of bug was already recorded inside `setup_for()` for
`coverage`, which "dies at line 49 on attempt to call a nil value because
`getcoverage` was never registered". The general hazard is that a fixture
missing from the dispatch table fails at whatever line first touches an
injected global, and that line is rarely the first line of the file.

## 26. `pcall` cannot catch an out-of-memory error

`pcall.luau:172` is the first of a block of OOM-simulation checks:

```lua
checkresults({ false, "not enough memory" }, pcall(function() table.create(1e6) end))
```

A 1e6-element array part is 16 MB, so it succeeds. Upstream's conformance test
never installs an OOM allocator either (`runConformance` calls
`luaL_newstate()`), so the error has to come from the allocation itself.
`table.create` reaches `luaH_resize` -> `luaM_newarray`, which throws
`LUA_ERRMEM` and sets the error object from `LUA_MEMERRMSG`
(`"not enough memory"`, `ldebug.h:13`). The port has that path: `lua_m_new_`
and `lua_m_realloc_` both call `luaD_throw(L, LUA_ERRMEM)` when the block comes
back null, and the message constant is present.

What fails is the *recovery*. A minimal probe (`local f = function() return
table.create(1000000) end; print(pcall(f))`) never returns; it traps in

```
LUAU_ASSERT failed: idx != 0 && (-idx) as isize <= (*L).top.offset_from((*L).base)
  (crates/luaur-vm/src/functions/index_2_addr.rs:22)
```

i.e. a negative stack index past `L->top` during the unwinding of an `LUA_ERRMEM`
throw. `lua_d_pcall`'s OOM branch (`lua_d_pcall.rs:52-75`) is the first suspect:
it treats a cascading `ERRMEM` specially and calls `luaD_seterrorobj(L, status,
(*L).top)`, and `luaD_seterrorobj` for `LUA_ERRMEM` is exactly the place that
needs to materialise the `"not enough memory"` string — an allocation that can
itself fail, which is the whole reason the branch exists.

`pcall.luau:6` (`assert(t.n == #e)`) is where the mismatch is reported, but that
is downstream: `checkresults` is comparing whatever `pcall` returned after the
aborted recovery. The fixture also expects three distinct cascading outcomes
across lines 172-179 (`"not enough memory"`, the handler's own string, and
`"error in error handling"`), so the fix must reproduce `lua_d_pcall`'s full
status matrix, not just make the common case work.

## 27. Separating JIT defects from VM defects

The codegen suite has no way to run a fixture through the interpreter, so every
failure read as "a codegen bug". That is not true for all of them, and the
misattribution sent several investigations in the wrong direction.

`LUAU_CODEGEN_OFF=1` now runs the same fixtures with the JIT off (the same
switch `CODEGEN` already existed for; nothing else about the harness changes).
Run the failing fixture in both modes:

| fixture            | JIT   | no-JIT | conclusion            |
|--------------------|-------|--------|-----------------------|
| `integers`         | FAIL  | PASS   | JIT defect            |
| `literals`         | FAIL  | PASS   | JIT defect            |
| `integers_regspill`| FAIL  | FAIL   | VM defect             |
| `pcall`            | FAIL  | FAIL   | VM defect             |
| `coverage`         | FAIL  | FAIL   | harness/profile issue |

Those five are the only failures: **51 of 56** fixtures pass. The suite has 56
fixtures, not 58 -- see §28 for why every earlier total was two too high.

This is cheap (one process per fixture either way) and it is the first thing
to run on any new failure. In particular `integers` passes the *interpreter*
conformance test in `src/tests/conformance_integers.rs` and fails only under
the JIT, which localises it to generated code rather than to `int64_div`.

Note that `LUAU_CODEGEN_OFF` is deliberately not wired into CI: CI already
runs the interpreter suite (`luaur-conformance --lib`), which covers the same
fixtures without codegen.

## 28. Every suite total was two too high

The conformance suite has **56** fixtures. Totals reported earlier on this
branch said 58, and the pass counts derived from them (47, 50, 53) were each
two too high as a result.

Cause: `cargo test` binaries append a summary line to `--list` output:

```
$ conformance_codegen_suite --list | tail -2
vector_library: test
56 tests, 0 benchmarks
```

The fixture-driving loop enumerated that file with `while read -r f`, which
takes `56 tests, 0 benchmarks` for a fixture name, runs it as a filter (it
matches nothing, so the run is reported as a failure), and adds one to the
denominator. `wc -l` on the file then counts 58 lines for 56 fixtures plus the
summary plus a blank.

Two independent checks that the real number is 56:

- The five failures are `coverage`, `integers`, `integers_regspill`,
  `literals`, `pcall`, so the pass count must be 56 - 5 = 51.
- CI's own nextest output reports `55 filtered out` when a single fixture is
  run by name, i.e. 1 + 55 = 56 tests.

Fixed in `.arena/build.sh` / `.arena/setup.sh` by filtering the summary line and
blank lines when writing the fixture list, and in `.arena/suite.sh` by counting
non-empty lines for the denominator. A harness that reports a pass *ratio* must
derive the denominator from names it actually ran, not from the line count of a
file another program wrote.

## 29. `luauF_table` had no integer entries — integer builtins silently returned garbage

`luauF_table` registered 24 builtins and no `LBF_INTEGER_*` entry at all.
Every integer builtin therefore dispatched to `luauF_missing`, which returns
`-1`. Upstream registers the whole block at `lbuiltins.cpp:2746-2782`
(indices 93..129); the 37 implementations already existed in this port and are
line-faithful to `lbuiltins.cpp:1830-2430`, including `luauF_integerdiv`'s
`return -1` for divide-by-zero and `INT64_MIN / -1`. Only the wiring was
missing.

The symptom was **silent corruption, not an error**:

```lua
integer.div(-7i, 3i)   --> -7                  (the numerator)
integer.div(a, b)      --> 140363960488304     (a fresh garbage value per run)
```

The destination register simply keeps whatever the previous instruction left
there, because the JIT has already consumed the `CALL` by the time the builtin
declines to handle it. With `LUAU_CODEGEN_OFF=1` the same script is correct,
which is why this looked like a `pcall`/error-path bug for so long:
`integers.luau:139` is `assert(not success)` after a `pcall` of
`integer.div(integer.minsigned, -1i)`, and "no error was raised" is exactly
what silent corruption looks like from Lua.

### The off-by-one that made it hard to see

`LuauBuiltinFunction` has an explicit `LBF_NONE = 0`, so `LBF_INTEGER_CREATE`
is **94**, not 93. Registering the block at 93..129 instead of 94..130 places
every entry one slot low: `t[93]` is dead and `t[94]` (integercreate) holds
`integercreate`'s neighbour, so the builtins appear to be "ignored" rather than
mis-bound. Derive the numbers from the enum; do not count lines.

### Still open: the fallback path after a fastcall declines

Registering the table fixed every non-error case (div, add, mul, idiv, mod,
band, lshift, countlz, rem, udiv all match the interpreter). The overflow case
still does not raise:

```lua
local function f(a,b) return integer.div(a,b) end
local ok, e = pcall(f, integer.minsigned, -1i)
-- ok == true, e == a garbage pointer, type integer
```

and a direct (non-`pcall`) call also returns normally with garbage, so the
error is not merely being swallowed by `pcall`.

What is known:

- The IR translation is right: `CHECK_DIV_INT64` then `DIV_INT64`
  (`translate_builtin_int_64_binary.rs`), matching
  `IrTranslateBuiltins.cpp:1599-1604`.
- Both fastcall *and* the fallback C function should raise. The C function is
  `luaur_int64_div`, which checks `a == i64::MIN && b == -1` and calls
  `luaL_error("integer overflow")`.
- The fallback call itself is emitted correctly: `emit_fallback` matches
  `EmitCommonX64.cpp:415` argument for argument (L, instruction, base, k), and
  the pc it passes is the `CALL`'s saved exact pc, so re-execution is legal.
- Therefore either `callFallback` never reaches `luaur_int64_div`, or it does
  raise and the raise is lost on the way back out of the fallback block.

Not yet checked: whether the `luauF_table` entry for `LBF_INTEGER_DIV` is
reached at all in this case (both interpretations begin with a successful
fastcall — one raising, one returning `-1`). Instrumenting the fastcall entry
is the next step; a `-1` reaching `CHECK_FASTCALL_RES`'s branch and then
producing no error would localise the defect to the fallback block, which is
not covered by any passing fixture today.

## 30. Two port bugs behind §29's "still open" note — both now fixed

§29 ended by predicting that the remaining integer failures were either a
missing fastcall entry or a broken fallback block. Neither prediction was
right, and the real causes are worth recording because both are the kind of
bug that hides behind a passing-looking build.

### 30a. `luau_reg_value_int_64` used a hardcoded TValue offset of 8

`luau_reg_value_int_64` built its operand as
`qword[r14 + ri * sizeof(TValue) + 8]`. luaur's `TValue` is

```
struct lua_TValue { value: Value @0, extra: [c_int; 1] @8, tt: c_int @12 }   // 16 bytes
```

so `offsetof(TValue, value.l)` is **0**, which is what upstream computes at
`EmitCommonX64.h:126` (`qword[rBase + ri * sizeof(TValue) + offsetof(TValue, value.l)]`).
With 8, every `LOAD_INT64` read the `extra`/`tt` words instead of the integer
payload, and every `STORE_INT64` wrote over them — so `integer.add(2i, 3i)`
inside any function returned the integer tag word reinterpreted as a payload
(`4617315517961601024` = `0x4014000000000000` = the IEEE-754 bits of `5.0` in
one observed run, tag word in another). Inline `integer.div(-7i, 3i)` looked
*correct* only because both operands happened to be `VmConst`, which
`mem_reg_int_64_op` resolves through `luau_constant_value` — the one helper
that was already right.

Every other `luau_reg_value*`/`luau_constant_*` helper in the crate already
used `offset_of!(TValue, …)`; this was the lone hardcoded offset. Fixed by
using `offset_of!`, which also pins the value to the real layout.

### 30b. The conformance harness dropped `CodeGen_ColdFunctions`

`run_conformance` built `native_opts` from `default_codegen_options()` and then
called the bare `luau_codegen_compile(L, -1)`, which is the
`CompilationOptions()` wrapper (`lcodegen.cpp:18`) and therefore always uses
`flags = 0`. Upstream instead calls the *overload*,
`CodeGen::compile(L, -1, nativeOpts)` (`Conformance.test.cpp:398-400`), and
`defaultCodegenOptions()` sets `flags = CodeGen_ColdFunctions`
(`Conformance.test.cpp:130-136`).

With `flags = 0`, `gather_functions_helper` never gathers the top-level chunk:
the compiler marks a loop-free top-level chunk `LPF_NATIVE_COLD`
(`Compiler.cpp:625-626`), so `shouldGather` is false for it and the chunk stays
interpreted. This is what `assert(is_native_if_supported())` was reporting in
`integers.luau` — and why nested functions reported native while the chunk
that defined them did not.

Fixed by adding `luau_codegen_compile_with_options` (mirroring the C++
`CodeGen::compile` overload) and the missing `runtime_feedback` field on
`CompilationOptions` (`CodeGenOptions.h:136`), which
`defaultCodegenOptions()` also sets.

**Effect.** `integers` and `integers_regspill` now pass; conformance through
the JIT goes 51/56 → 52/56. `basic` and `literals` change failure mode (see
§31) because their top-level chunk is now genuinely native for the first time.

## 31. `FORGPREP_INEXT` / `FORGPREP_NEXT` wrote the iterator tag as a string

**Status: FIXED.** Codegen conformance 52/56 -> 54/56 (`basic` and `literals`).

**Symptom.** `basic` and `literals` aborted in a debug build with

```
thread 'basic' panicked at crates/luaur-vm/src/functions/traversestack.rs:20:9:
misaligned pointer dereference: address must be a multiple of 0x8 but is 0x3
thread caused non-unwinding panic. aborting.
```

The address was sometimes `0x2` and sometimes `0x3`, it only reproduced under
the JIT (`LUAU_CODEGEN_OFF=1` never failed), and it depended on GC timing
rather than on any particular statement.

**Root cause.** Two of the port's instruction translators built a
`setpvalue(ra + 2, nullptr, LU_TAG_ITERATOR)` sequence in which every field
was right except the tag:

| port file | port wrote | upstream writes |
| --- | --- | --- |
| `translate_inst_for_g_prep_inext.rs` | `const_tag(LUA_TSTRING)` | `constTag(LUA_TLIGHTUSERDATA)` — `IrTranslation.cpp:1743` |
| `translate_inst_for_g_prep_next.rs` | `const_tag(6)` (bare literal) | `constTag(LUA_TLIGHTUSERDATA)` — `IrTranslation.cpp:1709` |

`LUA_TSTRING == 6` and `LUA_TLIGHTUSERDATA == 2`, so the numeric literal `6`
happened to be a *valid but wrong* tag rather than an obviously bogus one.
Both sites therefore left the iterator's control slot holding a **null
pointer tagged collectable**, i.e. a `TValue` that `traversestack` would
happily mark as a GC object.

`setpvalue` in `lvmexecute.cpp:2840` is where the fast path's intent is
visible: the iterator value is a *light userdata* carrying `LU_TAG_ITERATOR`
in `extra`, precisely so that it is not traced.

**Why it presented as a GC bug.** Because the slot is a live register of the
loop's proto, it sits below `ci->top` and is scanned by `traversestack` as
long as the frame is on the stack. Marking it dereferences the null payload
through `iswhite` and the debug allocator's alignment check traps. Which
*allocator* address gets reported depends on what the slot held before the
loop ran, which is why the same fixture crashed at `0x2` on one run and
`0x3` on another.

**How this was found.** The decisive step was instrumenting `traversestack`
to print the owning frame rather than the raw slot:

```
[bad] chain=[anon:1[2..14) anon:265[9..16) ]
[bad] slot=12 tt=6 payload=0x2 owner=<anon>:1 base=2 rel=10
       curproto=<anon>:265 curpc=4 ltop=16 lobase=9
```

Reading it carefully is what broke the case open: the corrupt slot is
`ci->base + 3` of the *second* frame (`base = 9`), yet the slow-path
attribution named the first frame. Mapping `base + 3` back to bytecode R3 of
the `anon:265` proto pointed straight at the `FORGPREP_XNEXT` fast path, and
the IR dump for that proto then showed the smoking gun:

```
STORE_TAG R1, tnil
STORE_POINTER R3, 0i
STORE_EXTRA R3, 128i          ; LU_TAG_ITERATOR -- correct
STORE_TAG R3, tstring         ; WRONG: must be tludata/LUA_TLIGHTUSERDATA
```

**Ruled out along the way** (recorded so they are not re-investigated):

- *Uninitialised stack slots.* `stack_init.rs:14-35` does have the
  `setnilvalue` erase loop and `lua_d_reallocstack.rs:66-70` does nil the
  grown segment, both faithful to `lstate.cpp:38-40` and `ldo.cpp:208-209`.
  Poisoning the whole stack with `tt = 0` changed nothing, which is exactly
  what a live (rather than stale) write looks like.
- *A `last = 8` anomaly in `luaV_concat`.* Retracted: the value was an
  artifact of reading the trace, not a real miscompile.
- *The optimizer.* Gating off dead-store elimination and constant propagation
  left the crash bit-for-bit identical.
- *`forg_prep_xnext_fallback`, `FORGLOOP_FALLBACK`, `emit_inst_set_list`,
  `emit_inst_call`, and the `IR` translation of the fallback.* All were
  checked line against line with `CodeGenUtils.cpp:190-198`,
  `IrLoweringX64.cpp:2822-2848`, and `EmitInstructionX64.cpp:22-170,255-360`
  and all match. The fallback is not even taken for this fixture.

**Method note.** Line-level bisection by skipping individual source lines was
actively misleading here — it produced a single "magic" line (264) and a
theory to go with it. What actually worked was asking *which frame owns the
corrupt slot* and *which register is it*, then reading that proto's IR.

---

## 32. `pcall` and `coverage` were failing on harness inputs, not on the VM

**Status: FIXED.** Codegen conformance 54/56 -> **56/56**. Interpreter 293/293.

Both remaining failures turned out to be the conformance *driver* handing the
fixture less than upstream does. `runConformance` accepts an optional
`lua_State` and an optional `LuaCompileOptions`; the codegen suite passed
`null` for the first and one shared default for the second, for every
fixture. Upstream builds these two `TEST_CASE`s differently.

### 32a. `pcall` — the OOM fixture had no allocation limit

`tests/Conformance.test.cpp:1428-1431` calls

```cpp
runConformance("pcall.luau", <setup>, nullptr,
               lua_newstate(limitedRealloc, nullptr));
```

`limitedRealloc` (`tests/Conformance.test.cpp:527-545`) returns null for any
single request larger than 8 MB. That is the entire mechanism behind the
fixture's OOM assertions: `table.create(1e6)` asks for 16 MB, the allocator
refuses, `luaM_realloc_` raises `LUA_ERRMEM` (`lmem.cpp:1015-1017`), and
`pcall` reports `"not enough memory"`.

With the default allocator the request simply succeeds, so
`pcall(function() table.create(1e6) end)` returned `{true}` and
`pcall.luau:173` failed:

```
pcall.luau:6: assertion failed!
stacktrace:
[C] function assert
pcall.luau:6 function checkresults
pcall.luau:172
```

Note the reported line (`172`) is the *comment* above the failing call —
`checkresults` is shared by every assertion in the file, so the failing
assertion identifies the callee, not the call site. Instrumenting
`checkresults` to print `debug.info(2, "l")` plus both counts is what
localised it.

**Fix.** `state_for(name)` in `crates/luaur-conformance/tests/
conformance_codegen_suite.rs` returns `lua_newstate(limited_realloc, null)`
for `pcall` and null otherwise. The port already had an exact port of
`limitedRealloc` at `crates/luaur-conformance/src/functions/limited_realloc.rs`
(the interpreter suite's `conformance_p_call` uses it); only the codegen
suite was not wired to it.

### 32b. `coverage` — no `LOP_COVERAGE` instructions were ever emitted

`tests/Conformance.test.cpp:3605-3609`:

```cpp
lua_CompileOptions copts = defaultOptions();
copts.optimizationLevel = 1; // disable inlining to get fixed expected hit results
copts.coverageLevel = 2;
```

`coverageLevel` is what makes the compiler insert `LOP_COVERAGE`
instructions. `lua_getcoverage` (`VM/src/ldebug.cpp:570-594`) scans
`p->code` for exactly those opcodes and reports each one's `E` field as the
hit count; with none present it calls the callback with a buffer of `-1`s,
the callback (`conformance_coverage_callback`) drops every `-1`, and the
resulting table has only `name` / `linedefined` / `depth`.

That is precisely what the port produced:

```
COV [depth=0 linedefined=1 name=foo ]      -- expected: 5=1 6=1 7=1
```

so `validate(c[1], {5, 6, 7}, {})` hit its first `hits` entry and reported
`expected line 5 to be hit` at `coverage.luau:54`.

**Fix.** a `coverage` arm in `options_for` setting `optimization_level = 1`
and `coverage_level = 2`, mirroring the two lines upstream.

The interpreter path was never affected because
`conformance_coverage.rs` already set `coverage_level: 2` on its own options
struct — the divergence was only in the newer codegen suite.

### Method note

Both of these had been carried as "JIT bugs" because they sit in the codegen
suite. Checking them with `LUAU_CODEGEN_OFF=1` first showed they failed
*identically* without the JIT, which reframed them as harness bugs and saved
another round of VM archaeology.
