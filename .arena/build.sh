#!/bin/bash
# Build the codegen conformance suite binary.
#
# Always deletes target/ afterwards. A debug tree for this workspace is ~1.6 GB
# and a full rebuild can fill the sandbox disk, which wedges the whole VM --
# rebuilding is cheap, a full disk is not. Pass KEEP_TARGET=1 if you genuinely
# need the incremental cache for a tight edit/compile loop.
set -u
R=/home/user/luaur
RUSTFLAGS_EXTRA="${RUSTFLAGS_EXTRA:-}"

export LD_LIBRARY_PATH=/tmp/tc/lib
export PATH=/tmp/tc/bin:$PATH
export CARGO_HOME=/tmp/cargo
export RUST_MIN_STACK=67108864
[ -n "$RUSTFLAGS_EXTRA" ] && export RUSTFLAGS="$RUSTFLAGS_EXTRA"

if [ ! -x /tmp/tc/bin/rustc ]; then
    echo "toolchain missing; run .arena/setup.sh first" >&2
    exit 1
fi

# The vendor tree comes from the real .crate files, so the lockfile's checksums
# are genuine and cargo validates them. Only guard against the lock having been
# stripped to "" by an earlier run of the (now removed) stripping step.
if ! grep -q '^checksum = "[0-9a-f]' "$R/Cargo.lock"; then
    echo "Cargo.lock has no real checksums; restoring it" >&2
    ( cd "$R" && git update-index --no-skip-worktree Cargo.lock 2>/dev/null
      git checkout -- Cargo.lock
      git update-index --skip-worktree Cargo.lock 2>/dev/null )
fi

cd "$R" || exit 1
cargo build -p luaur-conformance --tests "$@"
rc=$?

BIN=$(ls -t target/debug/deps/conformance_codegen_suite-* 2>/dev/null | grep -v '\.d$' | head -1)
if [ -n "$BIN" ]; then
    # `--list` ends with "NN tests, 0 benchmarks"; keep only real names so the
    # suite runner's pass/total counter cannot be skewed by it.
    "$BIN" --list 2>/dev/null \
        | sed 's/: test//' \
        | grep -vE '^[0-9]+ tests?, [0-9]+ benchmarks?$' \
        | grep -v '^$' > /tmp/fixtures.txt
    echo "suite binary: $BIN"
    echo "fixtures:     $(wc -l < /tmp/fixtures.txt)"
fi

if [ "${KEEP_TARGET:-0}" != "1" ] && [ -d target ]; then
    echo "removing target/ ($(du -sh target 2>/dev/null | cut -f1) reclaimed)"
    rm -rf target
fi

exit $rc
