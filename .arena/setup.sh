#!/bin/bash
# =============================================================================
# Rebuild the sandbox-only Rust build environment for luaur, from scratch.
#
# WHY THIS EXISTS
#   From this sandbox, every direct Rust distribution host is unreachable
#   (sh.rustup.rs -> SSL_ERROR_SYSCALL; static/forge.rust-lang.org -> timeout)
#   and so is crates.io (index/static.crates.io -> 000). The only reachable
#   hosts are github.com, registry.npmjs.org, pypi.org and api.github.com.
#
#   There are therefore exactly two viable routes, and this script tries both:
#     1. A local archive (fast, deterministic, no network):
#            .arena/dist/tc.tgz      prebuilt rustc+cargo+std sysroot
#            .arena/dist/vendor.tgz  all 82 registry crates, patched to resolve
#        Point ARENA_DIST at wherever you keep them.
#     2. Re-fetch the toolchain from npm packages that *bundle* binaries.
#        (The npm wrappers `rustup` and `rustc` are dead ends: their install
#        scripts just download from the blocked hosts.)
#
#   The vendored crates cannot be re-fetched from crates.io, but they CAN be
#   rebuilt from GitHub tarballs -- that is what section 4 documents, including
#   the patch-ups cargo needs before a hand-built tree is usable.
#
# USAGE
#   bash .arena/setup.sh            # restore, then build
#   bash .arena/setup.sh --no-build # restore only
#
# After this succeeds:
#   .arena/build.sh                 # cargo build -p luaur-conformance --tests
#   .arena/suite.sh                 # run the codegen conformance suite
#
# NOTE: this script always deletes target/ at the end of a build attempt.
#   A debug target tree for this workspace reaches ~1.6 GB and a full
#   incremental build can fill the sandbox disk, which wedges the whole VM.
#   Rebuilding is cheap; a full disk is not. Do not remove that deletion.
# =============================================================================
set -uo pipefail

REPO=/home/user/luaur
TC=/tmp/tc
VENDOR=/tmp/vendor
CARGO_HOME_DIR=/tmp/cargo
DIST="${ARENA_DIST:-$REPO/.arena/dist}"
DO_BUILD=1
[ "${1:-}" = "--no-build" ] && DO_BUILD=0

log() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
die() { printf '\033[31mERROR: %s\033[0m\n' "$*" >&2; exit 1; }

# -----------------------------------------------------------------------------
# 1. Toolchain
# -----------------------------------------------------------------------------
install_toolchain_from_archive() {
    [ -f "$DIST/tc.tgz" ] || return 1
    log "toolchain: extracting $DIST/tc.tgz"
    rm -rf "$TC"
    tar xzf "$DIST/tc.tgz" -C /tmp || return 1
    [ -x "$TC/bin/rustc" ] || return 1
    return 0
}

install_toolchain_from_npm() {
    log "toolchain: fetching bundled-binary packages from npm"
    command -v curl >/dev/null || die "curl is required"
    mkdir -p /tmp/rt
    # name, tarball (pinned to the versions this workspace was built with)
    local pkgs=(
      "rustc:https://registry.npmjs.org/@rustbin/rustc-1.88.0-x86_64-unknown-linux-gnu/-/rustc-1.88.0-x86_64-unknown-linux-gnu-1.88.0.tgz"
      "cargo:https://registry.npmjs.org/@rustbin/cargo-1.88.0-x86_64-unknown-linux-gnu/-/cargo-1.88.0-x86_64-unknown-linux-gnu-0.89.0.tgz"
      "std:https://registry.npmjs.org/@rustbin/rust-std-1.88.0-x86_64-unknown-linux-gnu/-/rust-std-1.88.0-x86_64-unknown-linux-gnu-1.88.0.tgz"
    )
    for entry in "${pkgs[@]}"; do
        local name="${entry%%:*}" url="${entry#*:}"
        local out="/tmp/rt/$name.tgz"
        if [ ! -s "$out" ]; then
            curl -4 -sSL --max-time 600 -o "$out" "$url" \
                || die "download failed: $url"
        fi
        local d="/tmp/rt/$name"
        rm -rf "$d" && mkdir -p "$d"
        tar xzf "$out" -C "$d" || die "extract failed: $out"
    done

    # The three packages do NOT share a layout (checked against the real
    # tarballs, not assumed):
    #   rustc:  package/rustc/{bin,lib,libexec,share}   -- one extra dir level
    #   cargo:  package/cargo/bin/cargo                 -- a bare executable
    #   std:    package/rust-std-<target>/lib/rustlib/  -- only rlibs
    local rustc_root
    rustc_root=$(find /tmp/rt/rustc -type f -name rustc -perm -u+x 2>/dev/null | head -1)
    [ -n "$rustc_root" ] || die "rustc binary not found in the npm package"
    rustc_root=$(dirname "$(dirname "$rustc_root")")   # .../rustc  -> its parent

    rm -rf "$TC" && mkdir -p "$TC"
    cp -a "$rustc_root"/. "$TC"/

    # cargo ships as a single binary, nested under package/cargo/bin/.
    mkdir -p "$TC/bin"
    local cargo_bin
    cargo_bin=$(find /tmp/rt/cargo -type f -name cargo -perm -u+x 2>/dev/null | head -1)
    [ -n "$cargo_bin" ] || die "cargo binary not found in the npm package"
    install -m755 "$cargo_bin" "$TC/bin/cargo"

    # rust-std supplies the target rlibs (libcore, libstd, ...) the sysroot
    # needs; without them every compile fails looking for libcore. Its `lib/`
    # holds only `rustlib/`, which merges into the rustc lib tree.
    local std_lib
    std_lib=$(find /tmp/rt/std -type d -name lib -path '*rust-std*' 2>/dev/null | head -1)
    [ -n "$std_lib" ] || die "rust-std lib directory not found in the npm package"
    mkdir -p "$TC/lib"
    cp -a "$std_lib"/. "$TC/lib"/

    [ -x "$TC/bin/rustc" ] || die "rustc missing after extraction"
}

if install_toolchain_from_archive; then
    :
else
    log "no toolchain archive at $DIST/tc.tgz -- falling back to npm"
    install_toolchain_from_npm
fi
export LD_LIBRARY_PATH="$TC/lib"
export PATH="$TC/bin:$PATH"
log "toolchain: $(rustc --version)"

# cargo must never try to reach the network: crates.io is unreachable and a
# half-open connection makes every command wait for the TCP timeout.
mkdir -p "$CARGO_HOME_DIR"
export CARGO_HOME="$CARGO_HOME_DIR"
if [ -f "$DIST/cargo-config.toml" ] && [ ! -d "$VENDOR" ]; then
    cp "$DIST/cargo-config.toml" "$CARGO_HOME_DIR/config.toml"
    mkdir -p "$VENDOR"
fi

# -----------------------------------------------------------------------------
# 2. Vendored crates
# -----------------------------------------------------------------------------
if [ ! -d "$VENDOR" ] || [ "$(ls -1 "$VENDOR" 2>/dev/null | wc -l)" -lt 10 ]; then
    if [ -f "$DIST/vendor.tgz" ]; then
        log "vendor: extracting $DIST/vendor.tgz"
        rm -rf "$VENDOR"
        tar xzf "$DIST/vendor.tgz" -C /tmp || die "vendor extraction failed"
    else
        die "no vendored crates at $DIST/vendor.tgz -- see section 4 of this script"
    fi
fi
log "vendor: $(ls -1 "$VENDOR" | wc -l) crates in $VENDOR"

cat > "$CARGO_HOME_DIR/config.toml" <<'TOML'
[source.crates-io]
replace-with = "vendored"

[source.vendored]
directory = "/tmp/vendor"

[net]
offline = true
TOML

# -----------------------------------------------------------------------------
# 3. Cargo.lock: strip registry checksums
# -----------------------------------------------------------------------------
# The vendored trees come from GitHub branch heads, not from the .crate files
# the lockfile was generated against, so their hashes cannot match. Cargo
# refuses to proceed ("checksum for `X` changed between lock files"). Removing
# the expected hashes is the supported way to point a directory source at a
# tree you built yourself.
#
# This edit must never be committed: the file is marked skip-worktree so it
# cannot be staged by accident.
cd "$REPO" || die "cannot cd $REPO"
# Restore the lockfile before touching it. Cargo rewrites Cargo.lock whenever it
# resolves against the vendor tree, dropping the packages it thinks are unused;
# a reset also clears the skip-worktree bit. Both are silent, so this has to
# happen unconditionally.
git checkout -- Cargo.lock 2>/dev/null || true
git update-index --skip-worktree Cargo.lock 2>/dev/null || true
python3 - <<'PY'
import re
p = '/home/user/luaur/Cargo.lock'
s = open(p).read()
s2 = re.sub(r'^checksum = "[0-9a-f]{64}"\n', '', s, flags=re.M)
if s2 != s:
    open(p, 'w').write(s2)
    print('stripped %d checksums from Cargo.lock' % (s.count('checksum = ') - s2.count('checksum = ')))
PY

# -----------------------------------------------------------------------------
# 4. Rebuilding the vendor tree from scratch (only if you have no archive)
# -----------------------------------------------------------------------------
# Cargo.lock lists 82 registry crates, 0 git dependencies.
#
# Fetch each one from codeload:
#   https://codeload.github.com/<owner>/<repo>/tar.gz/refs/tags/<tag>
#   https://codeload.github.com/<owner>/<repo>/tar.gz/refs/heads/<branch>
#   (refs/tags first. Tag naming is NOT predictable -- `<v>`, `v<v>` and
#    `<name>-<v>` all 404 for difflib/errno/error-code/float-cmp/
#    unicode-segmentation/console_error_panic_hook. Use `gh api
#    repos/<owner>/<repo>/tags`, or just fall back to the default branch head
#    and re-pin the version below.)
#
# Then, for every extracted crate:
#   a. Cargo.toml `version` must equal the version Cargo.lock pins. Branch heads
#      drift; rewrite the field to the locked version.
#   b. `key.workspace = true` lines cannot resolve with no workspace root.
#      Inline the value. Arrays (authors/keywords/categories/include/exclude)
#      need `= []`, not `= "[]"` -- that is invalid TOML and cargo rejects it.
#   c. After deleting an inherited key you can be left with `{ ,` -- fix it.
#   d. Delete `[lints] workspace = true`.
#   e. Repo tarballs are usually workspace roots (virtual manifests). Pick the
#      subdirectory whose `[package] name` matches, not the tarball root.
#   f. Deps whose `version` was dropped must be restored from Cargo.lock, or
#      cargo resolves to whatever the vendor tree happens to contain.
#   g. Write `.cargo-checksum.json` for every crate:
#          {"files": {"<relpath>": "<sha256>", ...}, "package": ""}
#      Without it a directory source is rejected outright.
#
# Crates that are never compiled on Linux still have to *resolve*. Ten of them
# (windows-sys, windows-targets, windows_{aarch64,i686,x86_64}_{gnu,gnullvm,msvc},
# windows-link) plus rustyline's radix_trie/nibble_vec were stubbed as empty
# crates. A stub must still declare every feature a dependent asks for --
# cargo resolves features before it knows the target, so a missing
# `Win32_Foundation` fails the build even though the crate is never built:
#
#   [features]
#   default = []
#   Win32_Foundation = []
#   ...
#
# The reliable way to get that list is to grep every manifest (including this
# workspace's own crates) for `Win32_*`/`Wdk_*` tokens and emit all of them.
# -----------------------------------------------------------------------------

# -----------------------------------------------------------------------------
# 5. Build
# -----------------------------------------------------------------------------
if [ "$DO_BUILD" = 1 ]; then
    log "building luaur-conformance tests"
    cd "$REPO" || die "cannot cd $REPO"
    export RUST_MIN_STACK=67108864
    if cargo build -p luaur-conformance --tests; then
        log "build OK"
        ls -t target/debug/deps/conformance_codegen_suite-* 2>/dev/null \
            | grep -v '\.d$' | head -1 | sed 's/^/suite binary: /'
    else
        log "BUILD FAILED"
    fi
    # Always reclaim the disk: see the header note.
    log "removing target/ ($(du -sh target 2>/dev/null | cut -f1) reclaimed)"
    rm -rf "$REPO/target"

    # Re-create fixtures list for .arena/suite.sh when a build is present.
    BIN=$(ls -t "$REPO"/target/debug/deps/conformance_codegen_suite-* 2>/dev/null | grep -v '\.d$' | head -1)
    [ -n "$BIN" ] && "$BIN" --list 2>/dev/null \
        | sed 's/: test//' \
        | grep -vE '^[0-9]+ tests?, [0-9]+ benchmarks?$' \
        | grep -v '^$' > /tmp/fixtures.txt
fi

log "done"
cat <<'EOF'

Environment for later commands in the same shell:
  export LD_LIBRARY_PATH=/tmp/tc/lib
  export PATH=/tmp/tc/bin:$PATH
  export CARGO_HOME=/tmp/cargo
  export RUST_MIN_STACK=67108864

Then:
  .arena/build.sh     # build (deletes target/ afterwards)
  .arena/suite.sh     # run the codegen conformance suite
EOF
