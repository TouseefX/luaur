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

**What a correct fix needs.** Decide, against upstream semantics, what
`forwardTableStoreToLoad`/`invalidateTableStoreLocation` should do when
`writeOffsetOp.kind() == None` (upstream only reaches there with a constant
because of an invariant the port does not yet maintain), and make the
`GET_SLOT_NODE_ADDR`/`GET_ARR_ADDR` cache bookkeeping consistent with it.
This wants a runnable C++ oracle with assertions enabled
(`make config=debug` + `--codegen`) to compare IR dumps, which the reference
build here does not provide.

## 2. `conformance_attrib` hangs in release builds

Separately from (1): with no codegen enabled, `conformance_attrib` **never
finishes** in a `--profile hyper` (release) build — it is still running after
60 s and is the only test that does this. Debug builds panic in codegen
instead (bug 1). The pristine tree at `b2e46717` behaves identically, so this
predates the 745 work.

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

## 4. Compiler: the chunk scope is never popped, so top-level locals count forever

**Live parity bug.** A chunk with roughly 200 top-level `local function`
declarations fails to compile:

```
local function q0() return 0 end   -- x 200
```

| | 197 fns | 198 | 250 | 400 |
| --- | --- | --- | --- | --- |
| luaur | ok | ok | **fails** | **fails** |
| C++ Luau 0.746 | ok | ok | ok | ok |

C++ Luau compiles 1000 sequential `local foo{i} = ...` lines (its test
`NoLimitOnReusedLocals`). Detailed reproducer and the CI evidence are below.

### Root cause

Luau's limit is 200 live locals per function. Upstream enforces it in
`pushLocal` against `activeLocals`, which it decrements in `releaseLocal` and
in the `else` branch of `popLocals`. The port matches upstream's `popLocals`
`else` branch exactly, and `push_local`/`pop_locals` are the only two places
it allocates and releases — so a counter there would be perfectly balanced
and would change nothing.

The actual divergence is scope lifetime. A `local function` name local is
pushed in `compileStat` and released when the enclosing block is popped. The
port never pops the **chunk's** top-level block, so every top-level name
local stays live for the whole chunk. Upstream's effective limit with default
flags is `localStack.size() >= 200`, which is the same rule — but its stack
keeps shrinking as blocks are popped, and the port's does not.

A first attempt at this fix ("gate on `activeLocals`") was **wrong** and has
been reverted: with only `push_local`/`pop_locals` to bump it, the counter
tracks `local_stack.len()` exactly, so `f200` still failed.

### What a correct fix needs

Port `closeLocals`/`popLocals` at the chunk boundary so the top-level block's
locals are released, matching upstream. Upstream gates the per-statement
release (`popStatLocals`, via `LuauCompileReuseLocalRegs`) behind a fast flag
whose default could not be confirmed from source: it is declared
`LUAU_FASTFLAGVARIABLE` (default false), yet the reference binary compiles
1000+ sequential locals — so the flag's runtime value, or a second release
path, needs pinning down against a build with assertions enabled before
porting. That is the first step, not the edit.

### Fixed along the way (independent of the above)

`luau_compile` caught the `CompileError` panic payload and replaced it with
":0: compilation failed", discarding the real message. That is why this
divergence was invisible: every failure looked identical. It now reports the
underlying location and message (`CompileError::message()`).

