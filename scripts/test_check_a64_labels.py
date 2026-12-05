#!/usr/bin/env python3
"""Mutation tests for scripts/check_a64_labels.py.

A static checker that passes on a clean tree proves nothing -- it must be shown
to FAIL on each real defect it claims to catch. Every case here is a bug that
actually shipped in this repo, plus a control that must stay green.

Run: python3 scripts/test_check_a64_labels.py
"""
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
A64 = "crates/luaur-code-gen/src/methods/ir_lowering_a_64_lower_inst.rs"
X64 = "crates/luaur-code-gen/src/methods/ir_lowering_x_64_lower_inst.rs"


def build(tmp, a64_mut=None, x64_mut=None):
    os.makedirs(os.path.join(tmp, "crates/luaur-code-gen/src/methods"))
    os.makedirs(os.path.join(tmp, "scripts"))
    for src, mut in ((A64, a64_mut), (X64, x64_mut)):
        lines = open(os.path.join(ROOT, src)).read().split("\n")
        if mut:
            lines = mut(lines)
        dst = os.path.join(tmp, "crates/luaur-code-gen/src/methods", os.path.basename(src))
        open(dst, "w").write("\n".join(lines))
    shutil.copy(os.path.join(HERE, "check_a64_labels.py"), os.path.join(tmp, "scripts"))


def run(tmp):
    r = subprocess.run(
        [sys.executable, "scripts/check_a64_labels.py"], cwd=tmp, capture_output=True, text=True
    )
    return r.returncode


def comment_out_third_negative(lines):
    idx = [k for k, l in enumerate(lines) if "set_label_label(&mut negative)" in l]
    lines[idx[2]] = "// " + lines[idx[2]]
    return lines


def drop_set_label_outofrange(lines):
    k = next(k for k, l in enumerate(lines) if "set_label_label(&mut outOfRangePositive)" in l)
    lines[k] = lines[k].replace("(*self.build).set_label_label(&mut outOfRangePositive);", "")
    return lines


def drop_emit_abort(lines):
    k = next(k for k, l in enumerate(lines) if "emit_abort(&mut *self.build, &mut abort)" in l)
    lines[k] = lines[k].replace("emit_abort(&mut *self.build, &mut abort);", "")
    return lines


def stray_optbtmp_alloc(lines):
    k = next(
        k for k, l in enumerate(lines)
        if "let mut bReg = RegisterX64::noreg;" in l and "optBTmp" in "\n".join(lines[k - 6:k])
    )
    lines.insert(k, "                        optBTmp.alloc(SizeX64::dword);")
    return lines


def double_alloc_optbtmp(lines):
    k = next(k for k, l in enumerate(lines) if "optBTmp.alloc(SizeX64::xmmword)" in l)
    lines.insert(k + 1, "                            optBTmp.alloc(SizeX64::xmmword);")
    return lines


def drop_emit_abort_definer(lines):
    """Emulate the shipped bug: emit_abort no longer defines its label."""
    k = next(k for k, l in enumerate(lines) if "emit_abort(" in l and "fn " not in l)
    lines[k] = "// " + lines[k]
    return lines


CASES = [
    ("A64: historical setLabel(negative) commented out", comment_out_third_negative, None, 1),
    ("A64: setLabel(outOfRangePositive) deleted", drop_set_label_outofrange, None, 1),
    ("A64: emit_abort(abort) deleted", drop_emit_abort, None, 1),
    ("X64: historical stray optBTmp alloc", None, stray_optbtmp_alloc, 1),
    ("X64: same-block double alloc", None, double_alloc_optbtmp, 1),
    ("CONTROL: unmodified tree must stay green", None, None, 0),
]


def main():
    failed = 0
    for name, a64, x64, expect in CASES:
        tmp = tempfile.mkdtemp()
        try:
            build(tmp, a64, x64)
            rc = run(tmp)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        ok = rc == expect
        failed += 0 if ok else 1
        print("%-50s exit=%d  %s" % (name, rc, "PASS" if ok else "*** FAIL ***"))
    print("\n%s" % ("ALL PASS" if not failed else "%d FAILURE(S)" % failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
