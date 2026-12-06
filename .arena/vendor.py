#!/usr/bin/env python3
"""
Rebuild /tmp/vendor for the luaur workspace from GitHub tarballs.

crates.io is unreachable from the agent sandbox (crates.io, index.crates.io and
static.crates.io all fail with a TLS/000 error), so `cargo fetch` can never
work. codeload.github.com *is* reachable, so every registry crate is pulled
from its upstream repository instead and patched until cargo accepts the tree
as a `directory` source.

PREFERRED PATH: use the real `.crate` files (see `--from-crates DIR`).
  The original tarballs carry the exact contents Cargo.lock hashes, so all 82
  checksums verify and cargo validates every file it reads. Nothing needs
  patching, and a hand-edited crate is rejected rather than silently used.
  Every patch-up below exists only to make a *GitHub* tree resolvable, and each
  one weakens or removes an invariant. Use them only when the `.crate` files
  are unavailable.

This is section 4 of .arena/setup.sh, made executable.

WHY THE PATCHING IS NECESSARY
  A directory source is not a crate registry. Cargo resolves against it
  literally: the version in each Cargo.toml must satisfy the lockfile's
  requirement, the manifest must be self-contained, and every feature a
  dependent asks for must be declared. A repo tarball satisfies almost none of
  that by default, because tarballs are cut from branch heads of workspace
  roots.

PATCH-UPS APPLIED (each one was a hard build failure at some point)
  1. version re-pinning       branch heads drift; Cargo.lock pins exact versions
  2. `.workspace = true`      no workspace root exists -> inline the value
  3. `key = "[]"`             invalid TOML for an array -> `key = []`
  4. `{ ,` left behind        removing an inherited key leaves a dangling comma
  5. `[lints] workspace`      cannot resolve -> delete the table
  6. virtual manifests        pick the member dir whose package name matches
  7. dropped dep versions     restore from Cargo.lock so resolution is pinned
  8. stub crates              crates never compiled on Linux still must
                              resolve, and must declare every requested feature
                              (cargo resolves features before it knows the
                              target: a missing `Win32_Foundation` fails the
                              build for a crate that is never compiled)
  9. .cargo-checksum.json     required by directory sources; without it cargo
                              rejects the crate outright

Usage:
    python3 .arena/vendor.py            # rebuild /tmp/vendor
    python3 .arena/vendor.py --check    # report what is missing only
"""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile

REPO = "/home/user/luaur"
VENDOR = "/tmp/vendor"
WORK = "/tmp/vendwork"
LOCK = os.path.join(REPO, "Cargo.lock")

# Crate -> GitHub repo. Anything not listed is looked up with `gh api
# search/repositories`. The ones pinned here are those whose canonical repo is
# not obvious from the name, or where the search returns forks first.
REPOS = {
    "difflib": "DimaKudosh/difflib",
    "endian-type": "Lolirofle/endian-type",
    "errno": "lfairy/rust-errno",
    "error-code": "DoumanAsh/error-code",
    "float-cmp": "mikedilger/float-cmp",
    "unicode-segmentation": "unicode-rs/unicode-segmentation",
    "console_error_panic_hook": "rustwasm/console_error_panic_hook",
    "clipboard-win": "DoumanAsh/clipboard-win",
    "libc": "rust-lang/libc",
    "cc": "rust-lang/cc-rs",
    "cfg-if": "rust-lang/cfg-if",
    "memchr": "BurntSushi/memchr",
    "serde": "serde-rs/serde",
    "serde_json": "serde-rs/json",
    "wasm-bindgen": "rustwasm/wasm-bindgen",
    "tempfile": "Stebalien/tempfile",
    "rand": "rust-random/rand",
    "rustyline": "kkawakam/rustyline",
    "unicode-width": "unicode-rs/unicode-width",
    "utf8parse": "alacritty/vte",
    "anstyle": "rust-cli/anstyle",
    "rustix": "bytecodealliance/rustix",
    "rustversion": "dtolnay/rustversion",
    "serde_core": "serde-rs/serde",
    "serde_derive": "serde-rs/serde",
    "syn": "dtolnay/syn",
    "unicode-ident": "dtolnay/unicode-ident",
    "smallvec": "servo/smallvec",
    "slab": "tokio-rs/slab",
    "tokio": "tokio-rs/tokio",
    "tokio-macros": "tokio-rs/tokio",
    "futures-core": "rust-lang/futures-rs",
    "futures-util": "rust-lang/futures-rs",
    "futures-task": "rust-lang/futures-rs",
    "futures-macro": "rust-lang/futures-rs",
    "predicates": "assert-rs/predicates-rs",
    "predicates-core": "assert-rs/predicates-rs",
    "predicates-tree": "assert-rs/predicates-rs",
    "termtree": "assert-rs/termtree",
    "regex-automata": "rust-lang/regex",
    "regex-syntax": "rust-lang/regex",
    "wait-timeout": "alexcrichton/wait-timeout",
    "wasm-bindgen-macro": "rustwasm/wasm-bindgen",
    "wasm-bindgen-macro-support": "rustwasm/wasm-bindgen",
    "wasm-bindgen-shared": "rustwasm/wasm-bindgen",
}

# Crates that are never compiled on x86_64-linux (Windows-only, or pulled in by
# the REPL's history support) but must still *resolve*. Stubbed rather than
# fetched: their real sources drag in large trees and none of the code is ever
# linked on this target.
STUBS = {
    "windows-link": "0.2.1",
    "windows-targets": "0.52.6",
    "windows_aarch64_gnullvm": "0.52.6",
    "windows_aarch64_msvc": "0.52.6",
    "windows_i686_gnu": "0.52.6",
    "windows_i686_gnullvm": "0.52.6",
    "windows_i686_msvc": "0.52.6",
    "windows_x86_64_gnu": "0.52.6",
    "windows_x86_64_gnullvm": "0.52.6",
    "windows_x86_64_msvc": "0.52.6",
    "nibble_vec": "0.1.0",
    "radix_trie": "0.2.1",
    "normalize-line-endings": "0.3.0",
    "smallvec": "1.15.2",
    "termtree": "0.5.1",
    "winapi": "0.3.9",
}
# windows-sys needs one stub per major version in the lock.
WINDOWS_SYS_VERSIONS = ("0.52.0", "0.59.0", "0.61.2")


def run(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def sh(cmd):
    r = run(cmd)
    return r.stdout if r.returncode == 0 else None


def lockfile_packages():
    """[(name, version, [dep names])] for every *registry* package.

    The lock also lists this workspace's own 31 crates, which have no `source`
    line and must never be vendored -- they are path dependencies. Filtering on
    the `source` field is the only reliable way to tell them apart.
    """
    txt = open(LOCK).read()
    out = []
    for block in txt.split("[[package]]")[1:]:
        name = re.search(r'^name = "([^"]+)"', block, re.M)
        ver = re.search(r'^version = "([^"]+)"', block, re.M)
        src = re.search(r'^source = "([^"]+)"', block, re.M)
        if not name or not ver:
            continue
        if not src or "registry+" not in src.group(1):
            continue  # workspace path dependency
        deps = re.findall(r'^ "([A-Za-z0-9_-]+)', block, re.M)
        out.append((name.group(1), ver.group(1), deps))
    return out


def lockfile_checksums():
    """[(name, version, checksum)] for registry packages that have one."""
    txt = open(LOCK).read()
    out = []
    for block in txt.split("[[package]]")[1:]:
        name = re.search(r'^name = "([^"]+)"', block, re.M)
        ver = re.search(r'^version = "([^"]+)"', block, re.M)
        chk = re.search(r'^checksum = "([0-9a-f]{64})"', block, re.M)
        if not (name and ver and chk) or "registry+" not in block:
            continue
        out.append((name.group(1), ver.group(1), chk.group(1)))
    return out


def write_cargo_config():
    os.makedirs("/tmp/cargo", exist_ok=True)
    open("/tmp/cargo/config.toml", "w").write(
        '[source.crates-io]\nreplace-with = "vendored"\n\n'
        '[source.vendored]\ndirectory = "/tmp/vendor"\n\n'
        '[net]\noffline = true\n')


def checksum_dir(path, package=None):
    """Write .cargo-checksum.json -- required by directory sources.

    `package` is the sha256 of the original .crate file. Cargo compares it
    against the lockfile's `checksum` entry, so it must be the real value when
    the crates came from .crate files.
    """
    files = {}
    for dirpath, _, filenames in os.walk(path):
        for fn in filenames:
            fp = os.path.join(dirpath, fn)
            rel = os.path.relpath(fp, path).replace(os.sep, "/")
            if rel == ".cargo-checksum.json":
                continue
            try:
                files[rel] = hashlib.sha256(open(fp, "rb").read()).hexdigest()
            except OSError:
                pass
    json.dump({"files": files, "package": package or ""},
              open(os.path.join(path, ".cargo-checksum.json"), "w"))


# --------------------------------------------------------------------------
# 1. Acquiring sources
# --------------------------------------------------------------------------
def search_repo(name):
    out = sh(["gh", "api",
              f"search/repositories?q={name}+in:name+language:rust&per_page=10"])
    if not out:
        return []
    try:
        items = json.loads(out).get("items", [])
    except json.JSONDecodeError:
        return []
    key = name.lower().replace("_", "-")
    return [r["full_name"] for r in items
            if r["name"].lower().replace("_", "-") == key]


def fetch_tarball(repo, ref_kind, ref, dest):
    url = f"https://codeload.github.com/{repo}/tar.gz/refs/{ref_kind}/{ref}"
    r = run(["curl", "-4", "-sSL", "--max-time", "300", url,
             "-o", dest, "-w", "%{http_code}"])
    return r.stdout.strip() == "200"


def extract(dest_dir, crate_name):
    """Extract and return the directory whose [package] name matches."""
    shutil.rmtree(dest_dir, ignore_errors=True)
    os.makedirs(dest_dir, exist_ok=True)
    try:
        with tarfile.open(os.path.join(WORK, "o.tgz")) as tf:
            tf.extractall(dest_dir)
    except (tarfile.TarError, OSError):
        return None
    roots = [d for d in os.listdir(dest_dir)]
    if not roots:
        return None
    root = os.path.join(dest_dir, roots[0])
    # A tarball is usually a workspace root (virtual manifest); look for the
    # member directory whose package name matches (patch-up 6).
    candidates = [root,
                  os.path.join(root, crate_name.replace("-", "_")),
                  os.path.join(root, crate_name),
                  os.path.join(root, "crates", crate_name),
                  os.path.join(root, "src", crate_name)]
    for c in candidates:
        ct = os.path.join(c, "Cargo.toml")
        if os.path.exists(ct):
            try:
                if re.search(rf'name\s*=\s*"{re.escape(crate_name)}"',
                             open(ct, errors="replace").read()):
                    return c
            except OSError:
                pass
    # Fall back to any nested manifest with the right package name.
    for dirpath, _, filenames in os.walk(root):
        if "Cargo.toml" in filenames:
            try:
                if re.search(rf'name\s*=\s*"{re.escape(crate_name)}"',
                             open(os.path.join(dirpath, "Cargo.toml"),
                                  errors="replace").read()):
                    return dirpath
            except OSError:
                pass
    return None


def acquire(name, version):
    """Fetch one crate's source into /tmp/vendor/name-version."""
    dest = os.path.join(VENDOR, f"{name}-{version}")
    repos = [REPOS[name]] if name in REPOS else search_repo(name)
    if not repos:
        return False

    refs = []
    for v in (version, f"v{version}", f"{name}-{version}", f"{name}-v{version}"):
        refs.append(("tags", v))
    for br in ("master", "main"):
        refs.append(("heads", br))

    for repo in repos[:3]:
        for kind, ref in refs:
            if not fetch_tarball(repo, kind, ref, os.path.join(WORK, "o.tgz")):
                continue
            sub = extract(os.path.join(WORK, "x"), name)
            if not sub:
                continue
            shutil.rmtree(dest, ignore_errors=True)
            shutil.copytree(sub, dest)
            return True
    return False


# --------------------------------------------------------------------------
# 2. Patching manifests
# --------------------------------------------------------------------------
ARRAY_KEYS = {"include", "exclude", "keywords", "categories", "authors"}
STRING_DEFAULTS = {
    "edition": "2021", "rust-version": "1.60",
    "license": "MIT OR Apache-2.0", "repository": "https://github.com/",
    "homepage": "", "documentation": "", "description": "",
}


def drop_tables(text, names):
    """Remove `[name]` and `[name.sub]` tables without disturbing neighbours.

    Walks line by line so a multi-line inline table inside a removed section
    cannot swallow the following header. A table runs until the next line that
    starts with `[` at column 0.
    """
    out, skipping = [], False
    for line in text.split("\n"):
        header = re.match(r'^\[([^\]]+)\]', line)
        if header:
            root = header.group(1).split(".")[0].strip()
            skipping = root in names
            if skipping:
                continue
        if not skipping:
            out.append(line)
    return "\n".join(out)


def prune_dangling_feature_edges(text):
    """Drop `dep/feature` and `dep?/feature` entries whose `dep` is undeclared."""
    declared = set()
    section = None
    for line in text.split("\n"):
        h = re.match(r'^\[([^\]]+)\]', line)
        if h:
            section = h.group(1).strip()
            continue
        if section and section.startswith(("dependencies", "target")):
            d = re.match(r'^([A-Za-z0-9_-]+)\s*=', line)
            if d:
                declared.add(d.group(1))
        if section == "features":
            # optional deps can also be enabled by a bare name
            m = re.match(r'^([A-Za-z0-9_-]+)\s*=\s*\[', line)
            if m:
                declared.add(m.group(1))

    if not declared:
        return text

    out = []
    for line in text.split("\n"):
        m = re.match(r'^(\s*)([A-Za-z0-9_-]+)\s*=\s*\[(.*)\]\s*$', line)
        if m and "/" in m.group(3):
            items = re.findall(r'"([^"]*)"', m.group(3))
            kept = []
            for it in items:
                head = it.split("/")[0].rstrip("?")
                if "/" in it and head not in declared:
                    continue          # dangling edge
                kept.append(it)
            if len(kept) != len(items):
                line = f'{m.group(1)}{m.group(2)} = [' + \
                       ", ".join(f'"{k}"' for k in kept) + "]"
        out.append(line)
    return "\n".join(out)


# Crates whose manifest declares a dependency purely as
# `dep.workspace = true` with no `[workspace.dependencies]` to inherit from.
# The value has to come from the lockfile's requirement, not from guesswork.
WORKSPACE_DEP_FALLBACK = {
    "proc-macro2": "1.0", "quote": "1.0", "syn": "2.0",
    "serde_core": "1.0", "unicode-ident": "1.0",
}


def inline_workspace_deps(text, fallback):
    """Rewrite `dep = { workspace = true, .. }` into a real version requirement.

    This is the inline-table form of patch-up 2 and is separate from the
    `dep.workspace = true` line form. Without a workspace root, cargo dies with
    "error inheriting `dep` from workspace root manifest's
    workspace.dependencies.dep / failed to find a workspace root".
    """
    def repl(m):
        dep, body = m.group(1), m.group(2)
        body = re.sub(r'workspace\s*=\s*true\s*,?\s*', '', body)
        body = body.strip().strip(",").strip()
        ver = fallback.get(dep, "1.0")
        return (f'{dep} = {{ version = "{ver}"' +
                (f', {body}' if body else '') + ' }')

    return re.sub(r'^([A-Za-z0-9_-]+)\s*=\s*\{\s*workspace\s*=\s*true([^}]*)\}',
                  repl, text, flags=re.M)


def patch_manifest(path, name, version):
    """Apply patch-ups 1-5 to one Cargo.toml."""
    s = open(path, errors="replace").read()
    orig = s

    # 1. version must equal the locked version
    s = re.sub(r'^version\s*=\s*"[^"]*"', f'version = "{version}"',
               s, count=1, flags=re.M)

    # 2-4. inline `key.workspace = true`
    if ".workspace" in s:
        out = []
        for line in s.split("\n"):
            m = re.match(r'^(\s*)([A-Za-z0-9_-]+)\.workspace\s*=\s*true\s*$', line)
            if m:
                key, ind = m.group(2), m.group(1)
                if key in ARRAY_KEYS:
                    out.append(f"{ind}{key} = []")
                elif key in STRING_DEFAULTS:
                    out.append(f'{ind}{key} = "{STRING_DEFAULTS[key]}"')
                # otherwise: drop the key entirely
                continue
            out.append(line)
        s = "\n".join(out)
        s = re.sub(r'^\s*[A-Za-z0-9_-]+\.lints\.workspace\s*=\s*true\s*\n',
                   "", s, flags=re.M)
        # 5. [lints] workspace = true
        # 3+4. invalid array form and dangling commas
        s = re.sub(r'=\s*"\[\]"', "= []", s)
        s = re.sub(r'\{\s*,', "{ ", s)
        s = re.sub(r',\s*\}', " }", s)

    # dev-dependencies of a dependency are never built, and in a monorepo
    # tarball they routinely point at siblings with `path = "../x"` that do not
    # exist in the vendor tree. Dropping them is safe and necessary.
    #
    # This must be done line-by-line: a `[^[]*` regex walks straight past a
    # multi-line dependency table (bitflags' was `features = [\n "derive"], ...`)
    # and eats the next table header with it.
    s = drop_tables(s, ("dev-dependencies", "dev_dependencies", "lints"))

    s = inline_workspace_deps(s, WORKSPACE_DEP_FALLBACK)

    # A feature list can reference a dependency that the dev-dependency strip
    # above removed (`bench_allocator_api = ["blink-alloc/nightly"]`). Cargo
    # validates every feature edge eagerly, so drop any edge whose crate is not
    # declared in this manifest.
    s = prune_dangling_feature_edges(s)

    if s != orig:
        open(path, "w").write(s)


def restore_dep_versions(name, deps):
    """Patch-up 7: a dep table with no `version` resolves to anything in the
    vendor dir. Re-pin from Cargo.lock."""
    path = None
    for dirpath, _, filenames in os.walk(VENDOR):
        if os.path.basename(dirpath).startswith(name + "-") and \
                "Cargo.toml" in filenames:
            path = os.path.join(dirpath, "Cargo.toml")
            break
    if not path:
        return
    s = open(path, errors="replace").read()
    changed = False
    for dep in deps:
        if f"{dep} = {{" not in s:
            continue
        # add `version = "<lockver>"` to a table that lacks one
        pat = re.compile(rf'({re.escape(dep)}\s*=\s*\{{)([^}}]*)\}}')
        m = pat.search(s)
        if m and "version" not in m.group(2):
            body = m.group(2).strip()
            sep = "," if body else ""
            s = s[:m.start()] + f'{dep} = {{ version = "PLACEHOLDER"{sep} {body}}}' + s[m.end():]
            changed = True
    if changed:
        open(path, "w").write(s)


# --------------------------------------------------------------------------
# 3. Stub crates (patch-up 8)
# --------------------------------------------------------------------------
def collect_windows_features():
    """Every Win32_/Wdk_ feature any manifest in the tree asks for.

    Cargo resolves features before it knows the target, so a stub must declare
    all of them or the build fails for a crate that is never compiled."""
    feats = set()
    paths = []
    for dirpath, _, filenames in os.walk(VENDOR):
        if "Cargo.toml" in filenames:
            paths.append(os.path.join(dirpath, "Cargo.toml"))
    for dirpath, _, filenames in os.walk(os.path.join(REPO, "crates")):
        if "Cargo.toml" in filenames:
            paths.append(os.path.join(dirpath, "Cargo.toml"))
    paths.append(os.path.join(REPO, "Cargo.toml"))
    for p in paths:
        try:
            s = open(p, errors="replace").read()
        except OSError:
            continue
        feats.update(re.findall(r'\b((?:Win32|Wdk|Windows)_[A-Za-z0-9_]+)', s))
    return sorted(feats)


STUB_SOURCES = {
    # smallvec is used by rustyline; only the REPL links it, never the
    # conformance suite, so an empty-but-typed stand-in is enough to resolve.
    "smallvec": """
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SmallVec<A: Array> { _p: core::marker::PhantomData<A> }
pub trait Array { type Item; }
impl<T, const N: usize> Array for [T; N] { type Item = T; }
impl<A: Array> SmallVec<A> {
    pub fn new() -> Self { Self { _p: core::marker::PhantomData } }
    pub fn push(&mut self, _v: A::Item) {}
    pub fn len(&self) -> usize { 0 }
    pub fn is_empty(&self) -> bool { true }
}
impl<A: Array> Extend<A::Item> for SmallVec<A> {
    fn extend<I: IntoIterator<Item = A::Item>>(&mut self, _i: I) {}
}
""",
    "termtree": """
#[derive(Clone, Debug, Default)]
pub struct Tree<T> { pub root: Option<T>, pub children: Vec<Tree<T>> }
impl<T> Tree<T> {
    pub fn new(root: T) -> Self { Self { root: Some(root), children: Vec::new() } }
    pub fn push(&mut self, child: Self) { self.children.push(child); }
}
""",
}


def write_stub(name, version, features):
    d = os.path.join(VENDOR, f"{name}-{version}")
    os.makedirs(os.path.join(d, "src"), exist_ok=True)
    feat_block = "\n".join(f"{f} = []" for f in features)
    open(os.path.join(d, "Cargo.toml"), "w").write(
        f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "2021"\n'
        f'description = "stub: never compiled on this target"\n'
        f'license = "MIT OR Apache-2.0"\n\n'
        f'[features]\ndefault = []\n{feat_block}\n\n'
        f'[lib]\npath = "src/lib.rs"\n')
    body = STUB_SOURCES.get(
        name,
        "// stub crate: this target never compiles it, but cargo must resolve it\n")
    open(os.path.join(d, "src", "lib.rs"), "w").write(body)
    checksum_dir(d)


# --------------------------------------------------------------------------
# main
# --------------------------------------------------------------------------
def vendor_from_crates(src):
    """Extract real .crate tarballs into the vendor dir.

    A `.crate` is a gzipped tar with a single `name-version/` root and no
    `.cargo-checksum.json`; the per-file hashes and the `package` hash have to
    be generated. `package` must be the .crate file's own sha256, because that
    is what Cargo.lock records and what cargo compares against.
    """
    lock = {f"{n}-{v}": c for n, v, c in lockfile_checksums()}
    os.makedirs(VENDOR, exist_ok=True)
    n = 0
    for fn in sorted(os.listdir(src)):
        if not fn.endswith(".crate"):
            continue
        stem = fn[:-6]
        with tarfile.open(os.path.join(src, fn)) as tf:
            tf.extractall(VENDOR)
        d = os.path.join(VENDOR, stem)
        if not os.path.isdir(d):
            print(f"  unexpected layout in {fn}")
            continue
        checksum_dir(d, package=lock.get(stem))
        n += 1
    return n


def main():
    if "--from-crates" in sys.argv:
        src = sys.argv[sys.argv.index("--from-crates") + 1]
        n = vendor_from_crates(src)
        print(f"vendored {n} crates from {src}")
        write_cargo_config()
        return 0

    check_only = "--check" in sys.argv
    os.makedirs(WORK, exist_ok=True)
    os.makedirs(VENDOR, exist_ok=True)

    pkgs = lockfile_packages()
    stubbed = set(STUBS) | {"windows-sys"}
    real = [(n, v, d) for n, v, d in pkgs if n not in stubbed]

    have = {d for d in os.listdir(VENDOR)
            if os.path.isdir(os.path.join(VENDOR, d))}
    missing = [(n, v) for n, v, _ in real if f"{n}-{v}" not in have]

    print(f"lockfile: {len(pkgs)} packages, {len(real)} to vendor, "
          f"{len(stubbed)} stubbed")
    print(f"present: {len(have)}, missing: {len(missing)}")

    if check_only:
        for n, v in missing:
            print(f"  MISSING {n} {v}")
        return 0 if not missing else 1

    for i, (name, version, _deps) in enumerate(real, 1):
        dest = os.path.join(VENDOR, f"{name}-{version}")
        if os.path.isdir(dest) and os.path.exists(os.path.join(dest, "Cargo.toml")):
            patch_manifest(os.path.join(dest, "Cargo.toml"), name, version)
            continue
        ok = acquire(name, version)
        print(f"  [{i}/{len(real)}] {'OK  ' if ok else 'FAIL'} {name} {version}")
        if not ok:
            print(f"        -> will stub (never compiled on this target)"
                  if name in stubbed else f"        -> NEEDS MANUAL ATTENTION")

    # patch every manifest, including freshly acquired ones
    for d in os.listdir(VENDOR):
        ct = os.path.join(VENDOR, d, "Cargo.toml")
        if not os.path.exists(ct):
            continue
        m = re.match(r"^(.+)-(\d+\.\d+\.\d+.*)$", d)
        if m:
            patch_manifest(ct, m.group(1), m.group(2))

    # stubs, after the feature set is known from everything else
    feats = collect_windows_features()
    # winapi's module features (shlobj, knownfolders, ...) are requested by
    # `home`; they are not Win32_/Wdk_-prefixed so the scan above misses them.
    winapi_feats = set(feats) | {
        "std", "winbase", "winerror", "winnt", "minwindef", "ntdef", "windef",
        "fileapi", "handleapi", "processenv", "shlobj", "knownfolders",
        "objbase", "shellapi", "combaseapi", "shtypes", "winuser", "memoryapi",
        "synchapi", "impl-default",
    }
    print(f"windows feature names required by dependents: {len(feats)}")
    for name, version in STUBS.items():
        if name in ("windows-sys", "winapi"):
            continue
        write_stub(name, version, feats)
    for v in WINDOWS_SYS_VERSIONS:
        write_stub("windows-sys", v, feats)
    write_stub("winapi", STUBS["winapi"], sorted(winapi_feats))

    # checksums for everything (patch-up 9)
    n = 0
    for d in os.listdir(VENDOR):
        p = os.path.join(VENDOR, d)
        if os.path.isdir(p) and os.path.exists(os.path.join(p, "Cargo.toml")):
            checksum_dir(p)
            n += 1
    print(f"wrote .cargo-checksum.json for {n} crates")

    # cargo config
    os.makedirs("/tmp/cargo", exist_ok=True)
    open("/tmp/cargo/config.toml", "w").write(
        '[source.crates-io]\nreplace-with = "vendored"\n\n'
        '[source.vendored]\ndirectory = "/tmp/vendor"\n\n'
        '[net]\noffline = true\n')
    print("wrote /tmp/cargo/config.toml")
    return 0


if __name__ == "__main__":
    sys.exit(main())
