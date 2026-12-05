#!/usr/bin/env python3
"""Mutation tests for scripts/check_vex_encoding.py.

Each case restores a malformed encoding that actually shipped in this repo.
The checker is only useful if it fails on all of them and passes on the
repaired tree.
"""
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SRC = "crates/luaur-code-gen/src/methods"

CASES = [
    (
        "vcmpltss: opcode 0xc2 in the mode slot",
        "assembly_builder_x_64_vcmpltss.rs",
        "            0x0F, // AVX_0F\n            0xF3, // AVX_F3\n",
        "            0xc2,\n            0x0f,\n",
        1,
    ),
    (
        "vfmadd213pd: 0x38 map byte in the prefix slot",
        "assembly_builder_x_64_vfmadd_213_pd.rs",
        "            0x38,\n            0x66,\n",
        "            0x0F,\n            0x38,\n",
        1,
    ),
    (
        "vfmadd213ps: 0x38 map byte in the prefix slot",
        "assembly_builder_x_64_vfmadd_213_ps.rs",
        "            0x38,\n            0x66,\n",
        "            0x0F,\n            0x38,\n",
        1,
    ),
    (
        "vblendvps: opcode 0x4a in the mode slot",
        "assembly_builder_x_64_vblendvps.rs",
        "            0x3A,\n            0x66,\n",
        "            0x4a,\n            0x66,\n",
        1,
    ),
    (
        "vroundss: opcode 0x0a in the mode slot",
        "assembly_builder_x_64_vroundss.rs",
        "            0x3A,\n            0x66,\n",
        "            0x0a,\n            0x66,\n",
        1,
    ),
    (
        "vcmpeqps: opcode 0xc2 in the mode slot",
        "assembly_builder_x_64_vcmpeqps.rs",
        "            0x0F, // AVX_0F\n            0x00, // AVX_NP\n",
        "            0xc2,\n            0,\n",
        1,
    ),
    (
        "vfmadd213ps: setW dropped (wrong operand size)",
        "assembly_builder_x_64_vfmadd_213_ps.rs",
        "            0xA8,\n            false,\n",
        "            0xA8,\n            true,\n",
        1,
    ),
    (
        "vmulsd: opcode 0x5C (vsubsd)",
        "assembly_builder_x_64_vmulsd.rs",
        "            0x59,\n",
        "            0x5c,\n",
        1,
    ),
    ("CONTROL: unmodified tree must stay green", None, None, None, 0),
]


def main():
    failed = 0
    for label, fname, good, bad, expect in CASES:
        tmp = tempfile.mkdtemp()
        try:
            dst = os.path.join(tmp, SRC)
            os.makedirs(dst)
            for name in os.listdir(os.path.join(ROOT, SRC)):
                if name.startswith("assembly_builder_x_64_"):
                    shutil.copy(os.path.join(ROOT, SRC, name), dst)
            if fname:
                path = os.path.join(dst, fname)
                text = open(path).read()
                if good not in text:
                    print("%-52s *** MUTATION TARGET NOT FOUND ***" % label)
                    failed += 1
                    continue
                open(path, "w").write(text.replace(good, bad, 1))
            script = os.path.join(tmp, "scripts")
            os.makedirs(script)
            shutil.copy(os.path.join(HERE, "check_vex_encoding.py"), script)
            rc = subprocess.run(
                [sys.executable, "scripts/check_vex_encoding.py"],
                cwd=tmp, capture_output=True, text=True,
            ).returncode
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        ok = rc == expect
        failed += 0 if ok else 1
        print("%-52s exit=%d  %s" % (label, rc, "PASS" if ok else "*** FAIL ***"))
    print("\n%s" % ("ALL PASS" if not failed else "%d FAILURE(S)" % failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
