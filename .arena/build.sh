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

# The vendored tree has stale checksums by construction; cargo compares the
# lock's expected checksums against it. Strip them (Cargo.lock is
# skip-worktree'd so this never lands in a commit).
python3 - <<'PY'
import re
p = '/home/user/luaur/Cargo.lock'
s = open(p).read()
s2 = re.sub(r'^checksum = "[0-9a-f]{64}"\n', '', s, flags=re.M)
if s2 != s:
    open(p, 'w').write(s2)
PY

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
