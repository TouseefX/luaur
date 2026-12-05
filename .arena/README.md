# Sandbox build environment (`.arena/`)

Not part of the product. This directory exists because the agent sandbox cannot
reach the Rust distribution or crates.io, and a session reset wipes `/tmp`.

## Why it exists

Reachable hosts from this sandbox: `registry.npmjs.org`, `github.com`,
`codeload.github.com`, `api.github.com`, `pypi.org`.

Blocked: `sh.rustup.rs` (`SSL_ERROR_SYSCALL`), `static.rust-lang.org` /
`forge.rust-lang.org` (timeout), and all of crates.io (`crates.io`,
`index.crates.io`, `static.crates.io` → `000`).

So:

- **Toolchain** comes from npm packages that *bundle* prebuilt binaries:
  `@rustbin/rustc-<ver>-<target>`, `@rustbin/cargo-<ver>-<target>`,
  `@rustbin/rust-std-<ver>-<target>`. The npm wrappers `rustup` and `rustc` are
  dead ends — their install scripts only download from the blocked hosts.
- **Crates** come from `codeload.github.com` tarballs, patched to resolve.

## Scripts

| file | purpose |
|---|---|
| `setup.sh` | rebuild `/tmp/tc` + `/tmp/vendor` + `/tmp/cargo/config.toml`, then build. Falls back from the local archive to npm. |
| `build.sh` | `cargo build -p luaur-conformance --tests`; refreshes `/tmp/fixtures.txt` |
| `suite.sh` | run every fixture in its own process and print a pass/fail summary |
| `make-dist.sh` | snapshot a healthy `/tmp/tc` + `/tmp/vendor` into `dist/` |
| `dist/` | `tc.tgz` (~183 MB), `vendor.tgz` (~37 MB). **Not committed** — build artefacts, not source. |

## Restore after a reset

```bash
bash .arena/setup.sh          # then build
bash .arena/setup.sh --no-build
```

If `dist/` is missing, `setup.sh` re-fetches the toolchain from npm. The vendor
tree cannot be re-fetched from crates.io — section 4 of `setup.sh` documents how
to rebuild it from GitHub, including the seven patch-ups a hand-built tree needs
before cargo will accept it.

## Two rules

1. **Always delete `target/`.** A debug tree here is ~1.6 GB; a full rebuild can
   fill the disk and wedge the VM. `build.sh` and `setup.sh` remove it
   automatically. `KEEP_TARGET=1` opts out for a tight edit/compile loop.
2. **Never commit the `Cargo.lock` checksum stripping.** The vendored trees come
   from branch heads, so their hashes cannot match the lockfile; `setup.sh`
   deletes the expected checksums and marks `Cargo.lock` `skip-worktree`.

## Environment for raw cargo commands

```bash
export LD_LIBRARY_PATH=/tmp/tc/lib   # rustc's .so files; required
export PATH=/tmp/tc/bin:$PATH
export CARGO_HOME=/tmp/cargo         # offline config lives here
export RUST_MIN_STACK=67108864
```

Useful extras:

```bash
LUAU_CODEGEN_OFF=1 <suite> <fixture> --exact   # run interpreted, to split JIT vs VM bugs
LUAU_CONFORMANCE_SOURCE_DIR=/tmp/probe <suite> <fixture> --exact   # substitute a fixture
```
