#!/bin/bash
# =============================================================================
# Snapshot a healthy build environment into .arena/dist/ so a future session
# (or a reset sandbox) can restore it with .arena/setup.sh and no network.
#
# Run this whenever /tmp/tc and /tmp/vendor are known-good -- after a
# successful .arena/build.sh, for example.
#
#   bash .arena/make-dist.sh            # -> .arena/dist/{tc,vendor}.tgz
#   ARENA_DIST=/somewhere bash .arena/make-dist.sh
#
# Sizes (compressed): tc.tgz ~183 MB, vendor.tgz ~37 MB. Both are far over any
# sane git-commit limit, so .arena/dist/ is git-ignored on purpose: LFS would
# also be wrong here, because the archive is a build artefact, not source.
# Keep the .tgz files on whatever durable storage you have.
# =============================================================================
set -euo pipefail

REPO=/home/user/luaur
DIST="${ARENA_DIST:-$REPO/.arena/dist}"
mkdir -p "$DIST"

[ -x /tmp/tc/bin/rustc ] || { echo "ERROR: /tmp/tc/bin/rustc missing" >&2; exit 1; }
[ -d /tmp/vendor ]       || { echo "ERROR: /tmp/vendor missing" >&2; exit 1; }

echo "== verifying the toolchain works before snapshotting it"
LD_LIBRARY_PATH=/tmp/tc/lib /tmp/tc/bin/rustc --version

echo "== archiving the toolchain (/tmp/tc -> $DIST/tc.tgz)"
rm -f "$DIST/tc.tgz"
tar czf "$DIST/tc.tgz" -C /tmp tc

echo "== archiving the vendored crates (/tmp/vendor -> $DIST/vendor.tgz)"
rm -f "$DIST/vendor.tgz"
tar czf "$DIST/vendor.tgz" -C /tmp vendor

echo "== archiving the cargo config"
cp /tmp/cargo/config.toml "$DIST/cargo-config.toml"

echo "== verifying the archives are readable"
tar tzf "$DIST/tc.tgz"     >/dev/null && echo "   tc.tgz OK"
tar tzf "$DIST/vendor.tgz" >/dev/null && echo "   vendor.tgz OK"

echo
ls -lh "$DIST"
echo
echo "Restore with:  bash $REPO/.arena/setup.sh"
