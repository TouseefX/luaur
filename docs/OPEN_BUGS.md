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

## 3. Any script that *prints a true boolean* kills the conformance harness

Found while minimising bug 1. This is **not** a codegen bug and **not** a VM
bug — it is the conformance harness's own plumbing. Pre-existing on
`b2e46717`; it reproduces on a pristine tree with codegen off.

**Minimal reproducers, under `runConformance`:**

```lua
print(true)      -- stack overflow
print(1 == 1)    -- stack overflow
print(false)     -- fine
print(1 == 2)    -- fine
print("x")       -- fine
if 5 == 5 then print("t") end   -- fine (comparison used as a branch, not a value)
```

**What has been ruled out**, each measured:

* *Compiler*: `luaur-compile text` for `print(5 == 5)` emits exactly what
  the C++ `luau-compile` emits — `GETIMPORT / LOADB R1 1 / CALL`. Bytecode is
  identical, so this is not a miscompile.
* *VM*: `run_luau` (the interpreter runner, which uses the real `print`)
  executes `print(5 == 5)` and prints `true` correctly. C++ agrees both
  interpreted and with `--codegen`.
* *Codegen*: forcing `CODEGEN = true` and forcing it `false` produces the
  identical failure, and the pristine tree fails the same way, so nothing in
  the 745 work or the code-gen path is implicated.

**Where it actually is.** The harness replaces `print` with `lua_silence`,
and registers it like this (`run_conformance.rs`):

```rust
funcs.push(LuaLReg {
    name: c"print".as_ptr(),
    func: Some(core::mem::transmute(
        lua_silence as fn(*mut core::ffi::c_void) -> c_int,
    )),
});
```

`lua_silence` is a **safe** Rust function cast straight to a C function
pointer. Most tests never print at all, so it is never called; anything that
does print reaches it. The harness also touches the arguments in ways the
plain runner does not (`collectgarbage`, the `loadstring` shim, the
sandbox/sandboxthread ordering, then the `results: N` bookkeeping).

That combination is the remaining suspect: either the `transmute` to an
`extern "C"`-shaped callback (which must not unwind — a panic crossing it is
UB and shows up exactly as a stack overflow) or the argument handling around
it. **This needs the harness function audited against
`tests/Conformance.test.cpp`, not the VM.**

Practical impact: it is what makes `conformance_attrib` un-passable locally
and in CI, and it will bite any test that prints. It is worth fixing first —
it is far smaller than bug 1 and blocks validating it.
