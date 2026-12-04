# Conformance scope

This document states exactly what equivalence has been demonstrated, against which
upstream version, and what is explicitly out of scope. A scoped, falsifiable claim is
worth more than a blanket "perfect port."

## Upstream baseline

- **Source:** [luau-lang/luau](https://github.com/luau-lang/luau) at commit `8f33df9`.

  > **Fixture drift (live).** The conformance scripts in this tree are *not*
  > the 0.746 ones. Measured against tag `0.746`: 20 of 54 files differ, always
  > in the same direction (upstream larger), and 273 upstream assertions are
  > absent -- 126 in `classes.luau`, 46 in `coroutine.luau`, 29 in
  > `integers.luau`. Five fixtures (`coroutinehost`, `iflocal`, `jit_inliner`,
  > `promotion`, `whilelocal`) are not present at all.
  >
  > Adopting the real 0.746 set is blocked on the class VM: `classes.luau`
  > needs `LOP_NEWCLASS`/`CONSTRUCT`/`FINCONSTRUCT`, five of six class opcodes
  > that the port does not implement (see bug 1a in `OPEN_BUGS.md`). The
  > "293/293" below therefore means 293 tests against the *older* fixture set,
  > not against 0.746.
- **Translated subsystems:** `Ast`, `Compiler`, `Bytecode`, `CodeGen`, `VM`, `Analysis`,
  `Common`, `Config`, `Require`, and the `CLI` tools — ~205k lines of C++17 (excluding tests).

## What passes

| Oracle | Result |
|---|---|
| Ported unit suite (Luau's own doctest tests, translated to `#[test]`) | **5,347 pass / 0 fail** |
| Upstream conformance scripts (`tests/conformance/*.luau`) on the Rust VM | **293 / 293** |
| Byte-exact bytecode differential (C++-compiled bytecode run on the Rust VM) | identical results |

The two oracles are independent: the unit suite checks each subsystem's behavior in
isolation; the conformance + bytecode differential checks the integrated compiler→VM
pipeline end-to-end against the reference implementation.

## What is out of scope (and why)

- **Native code generation (JIT) execution.** `luaur-code-gen` translates the A64 and X64
  instruction builders, assemblers and IR lowering, and these are tested at the
  encoder/assembler level (byte-exact instruction encoding). End-to-end execution of
  JIT-compiled native code is **not** part of the differential run — the bytecode
  interpreter is the execution oracle. The `--codegen` CLI flag wires the codegen entry
  points but cannot thread two upstream `CompilationOptions` (`CodeGen_ColdFunctions`,
  perf-log) because the current public codegen API does not expose the options-bearing
  compile overload.
- **The new constraint-based type solver.** Luau is mid-migration from the old type
  solver to a new constraint solver; both exist in the source. The **old solver is the
  validated path**. New-solver internals are ported where they have a concrete upstream
  body, but new-solver-only behaviors are gated behind a test guard
  (`DOES_NOT_PASS_NEW_SOLVER_GUARD`) and are not part of the green bar. This mirrors
  upstream, where the new solver is itself work-in-progress.
- **Line editor.** The interactive REPL uses the [`rustyline`](https://crates.io/crates/rustyline)
  crate rather than a translation of Luau's vendored `isocline` C library — the idiomatic
  Rust analog of an external dependency. REPL semantics (completion, multi-line input,
  history) are preserved.
- **Profiling / external tooling.** `TimeTrace` instrumentation and valgrind/callgrind
  client hooks are faithful no-ops outside their respective environments, exactly as the
  C++ macros compile to no-ops in standard builds.

## Out of scope by construction: the ergonomic API

The `luaur-rt` crate (the mlua-style `Lua`/`Value`/`UserData` API) has **no upstream C++
counterpart** — Luau exposes only a C API. There is therefore nothing in *Luau* to
"conform" to; it is a Rust-native addition. What it *is* measured against is
[`mlua`](https://github.com/mlua-rs/mlua): mlua's own test suite was ported file-by-file,
import-swap only. **235 mlua tests pass — 225 of them byte-for-byte**, and **10** are pinned
tests that document a genuine Lua-vs-Luau deviation (no tagged error value; a panicking Rust
callback becomes a *catchable* Lua error rather than a re-raised unwind, because the VM uses
panic-based longjmp emulation; no heap object enumeration by type; the `{:#?}` table-dump and
traceback formats). A set of mlua behaviors are intentionally not ported because Luau is
Lua-5.x-incompatible by design (Lua-5.x debug hooks — only the VM interrupt exists — native
`i64`, `collectgarbage`/`loadstring` in the base library, the 5.4 `warn` system, LuaJIT
`cdata`), several of which mlua itself gates off for its `luau` feature. The figures are
reproducible:

```sh
cargo nextest run -p luaur-rt                                # default
cargo nextest run -p luaur-rt --features async,serde,macros  # opt-in surface
cargo nextest run -p luaur-rt --features send                # Send/Sync handles
```

The conformance claims in the rest of this document are about the translated *engine* only.

## Known gaps

- **Documented C++-isms:** a small number of C++ special-member functions (copy/move
  constructors, copy-assignment), template-generic helpers superseded by monomorphized
  Rust callers, and one `_DEPRECATED` function have no Rust call site. Rather than leave
  bare `todo!()`s that read as unfinished work, each is an `unreachable!()`/`unimplemented!()`
  carrying a one-line reason. They are unreachable by construction, which is why the full
  suite is green.

## Reproducing

```sh
cargo nextest run --workspace      # 5,347 + 293 + CLI integration, all green
```
