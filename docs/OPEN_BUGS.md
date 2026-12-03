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

## 3. `attrib` codegen: release passes, debug trips a compiled-out assert

**Status: release-green, debug-red, root cause narrowed to one contradiction.**

`tests::conformance_attrib::conformance_attrib` runs `attrib.luau` with
`CODEGEN = true` under a 512 MB thread. It has been red in CI since `b2e46717`
made `luau_codegen_supported()` return true on x86_64; before that the whole
native lowering path was unreachable dead code, so nothing executed it.

### Fixed along the way (commit `ee5b21f1`)

1. **`IrLoweringA64::ir_lowering_a_64_int_op` / `..._uint_op` called
   themselves.** Upstream is `return function.intOp(op);`
   (`IrLoweringA64.cpp:4617`). Every lowering that read an integer constant
   recursed until the stack overflowed. This was the actual cause of the
   "unbounded recursion" that the earlier depth guards never caught, and it
   is why the `wrapping_mul` panic looked like a recursion.
2. **`CODEGEN_ASSERT` was unconditional.** Upstream picks the macro body with
   the preprocessor and `LUAU_ASSERTENABLED` is only defined when `!NDEBUG`
   (`Common.h:69`); in release it expands to `(void)sizeof(!!(expr))` and
   never evaluates `expr`. Now gated the same way, including the hand-written
   `assert!`s in `assembly_builder_a_64_place_i_12`.
3. Wrapped the `int * sizeof(TValue)` products in the two const-prop sites and
   in `GET_ARR_ADDR` lowering: C++ multiplies plain `int`s, where overflow is
   UB and wraps in release, while Rust would panic first.

Result: **`attrib` passes with codegen in a release build** (`cargo test
--release … --test cg_attrib` → `ok. 1 passed`).

### What still fails (debug only)

CI runs `cargo nextest` in a **debug** profile, so
`LUAU_ASSERTENABLED == true` and `CODEGEN_ASSERT` *is* live. `attrib.luau`
line 88–93 indexes a table with `2^31` and `-2^31`:

```lua
a[2^31] = 10; a[2^31+1] = 11; a[-2^31] = 12
assert(a[2^31] == 10 and a[-2^31] == 12)
```

`TRY_NUM_TO_INDEX` legitimately folds `-2^31` to `i32::MIN` (C++ does the same:
`value >= INT_MIN && value <= INT_MAX`), `SUB_INT -1` then wraps to
`i32::MAX`, and `GET_ARR_ADDR` feeds that into
`LOAD_DOUBLE ... offset 12`. Lowering takes the `intOp * sizeof(TValue) <=
kMaxImmediate` branch, truncates to `u16` = 65520, and
`CODEGEN_ASSERT(src2 >= 0 && src2 < (1 << 12))` in `placeI12` fires. C++ has
the identical assert (`AssemblyBuilderA64.cpp:1430`).

**The contradiction that is still open:** a C++ **debug** build with asserts
enabled runs the same file with `--codegen` and succeeds:

```
/tmp/lm3/build/debug/luau --codegen attrib.luau   →  runs, rc=0
```

and `IrLoweringA64::tempAddr` (upstream) asserts
`offset >= 0 && unsigned(offset / 4) <= kMaxImmediate`, so upstream cannot be
reaching that `ADD` with a 128 MB offset. Since the fold is identical, the
divergence must be in what const-prop does to `GET_ARR_ADDR`'s operand between
translation and lowering — most likely the `checkArraySize` /
`getCombinedArrayLoadOffsetOp` path in `OptimizeConstProp.cpp` (around 1222 and
2615), which the port's
`const_prop_state_get_combined_array_load_offset_op.rs` implements but which
has not yet been traced for this specific shape.

**Next step:** dump the IR (`luaur-compile` has a `codegenir` mode, and
`getAssembly` with `include_ir`) for `a[-2^31] = 12` in *both* builds and diff
the instruction stream around `GET_ARR_ADDR`/`LOAD_DOUBLE`. That will show
which pass rewrites the operand in C++ and not in the port. Do not re-gate the
assert to "fix" it — that hides a real divergence and makes debug less strict
than upstream.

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
