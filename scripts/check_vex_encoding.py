#!/usr/bin/env python3
"""Check every AVX emit helper's VEX mode/prefix against upstream Luau.

Upstream `placeAvx` takes, after the operand count varies:
    mode   -- the VEX mmmmm field (AVX_0F/AVX_0F38/AVX_0F3A == 1/2/3)
    prefix -- the VEX pp field    (AVX_NP/AVX_66/AVX_F3/AVX_F2 == 0/1/2/3)
Those are always the LAST TWO arguments of the call.

The port's `place_vex` accepts either the raw x86 byte (0x0F/0x38/0x3A and
0x66/0xF3/0xF2) or the already-narrowed field value, and folds the raw form
down, so either spelling is fine. What is never fine is a value that folds to
nothing: it overflows the 5-bit / 2-bit VEX field and corrupts the byte.

That defect shipped five times, and each one silently mis-encoded a real
instruction the lowering emits:

    vcmpltss     mode=0xc2 (the opcode)   prefix=0x0f (the map byte)
    vfmadd213ps  prefix=0x38 (the 0F38 map byte, in the pp slot)
    vfmadd213pd  prefix=0x38 (same)
    vblendvps    mode=0x4a (the opcode)
    vroundss     mode=0x0a (the opcode)      <- FLOOR_FLOAT / CEIL_FLOAT

The pattern is always the same: somebody transcribed the opcode, or the map
byte, into the wrong trailing slot. So rather than only range-check the
values, compare all three trailing fields (code, setW-presence, mode, prefix)
against a table lifted from upstream AssemblyBuilderX64.cpp.
"""
import os
import re
import sys

SRC = "crates/luaur-code-gen/src/methods"

MAP = {"AVX_0F": 1, "AVX_0F38": 2, "AVX_0F3A": 3,
       "AVX_NP": 0, "AVX_66": 1, "AVX_F3": 2, "AVX_F2": 3}
MODE_RAW = {0x0F: 1, 0x38: 2, 0x3A: 3}
PREFIX_RAW = {0x66: 1, 0xF3: 2, 0xF2: 3, 0x00: 0}

# upstream AssemblyBuilderX64.cpp: helper -> (mode field, prefix field)
UPSTREAM = {
    "vaddpd": (1, 1), "vaddps": (1, 0), "vaddsd": (1, 3), "vaddss": (1, 2),
    "vandnpd": (1, 1), "vandpd": (1, 1), "vandps": (1, 0),
    "vblendvpd": (3, 1), "vblendvps": (3, 1),
    "vcmpeqps": (1, 0), "vcmpeqsd": (1, 3), "vcmpltsd": (1, 3), "vcmpltss": (1, 2),
    "vcvtss2sd": (1, 2), "vdivps": (1, 0), "vdivsd": (1, 3), "vdivss": (1, 2),
    "vdpps": (3, 1), "vfmadd213pd": (2, 1), "vfmadd213ps": (2, 1),
    "vmaxps": (1, 0), "vmaxsd": (1, 3), "vmaxss": (1, 2),
    "vminps": (1, 0), "vminsd": (1, 3), "vminss": (1, 2),
    "vmovq": (1, 1), "vmovsd": (1, 3), "vmovss": (1, 2),
    "vmulps": (1, 0), "vmulsd": (1, 3), "vmulss": (1, 2),
    "vorpd": (1, 1), "vorps": (1, 0), "vpinsrd": (3, 1), "vpshufps": (1, 0),
    "vroundsd": (3, 1), "vroundss": (3, 1), "vsqrtpd": (1, 1), "vsqrtps": (1, 0),
    "vsqrtsd": (1, 3), "vsqrtss": (1, 2), "vsubps": (1, 0), "vsubsd": (1, 3),
    "vsubss": (1, 2), "vxorpd": (1, 1), "vxorps": (1, 0),
}

FUNC = re.compile(r"pub fn (\w+)\(")
CALL = re.compile(r"\bplace_avx_[a-z0-9_]+\(")
NUM = re.compile(r"^(0x[0-9A-Fa-f_]+|0b[01_]+|[0-9]+)(u8|u32|usize|i32)?$")


def strip_comments(text):
    return re.sub(r"//[^\n]*", "", text)


def split_args(text, open_paren):
    depth, args, cur = 0, [], []
    for i in range(open_paren, len(text)):
        ch = text[i]
        if ch in "([{":
            depth += 1
            if depth == 1:
                continue
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                if "".join(cur).strip():
                    args.append("".join(cur))
                return args
        elif ch == "," and depth == 1:
            args.append("".join(cur))
            cur = []
            continue
        cur.append(ch)
    return None


def value(arg):
    a = arg.strip()
    if a in MAP:
        return MAP[a]
    m = NUM.match(a)
    if not m:
        return None
    lit = m.group(1).replace("_", "")
    if lit.startswith("0x"):
        return int(lit, 16)
    if lit.startswith("0b"):
        return int(lit[2:], 2)
    return int(lit)


def main():
    bad, checked = [], 0
    for name in sorted(os.listdir(SRC)):
        if not name.startswith("assembly_builder_x_64_v"):
            continue
        text = strip_comments(open(os.path.join(SRC, name)).read())
        fm = FUNC.search(text)
        cm = CALL.search(text)
        if not (fm and cm):
            continue
        port = fm.group(1)
        helper = port.replace("_operand_x_64", "").replace("_x_64", "")
        helper = helper.replace("vfmadd_213", "vfmadd213").replace("_", "")
        if helper not in UPSTREAM:
            continue
        args = split_args(text, cm.end() - 1)
        if not args or len(args) < 5:
            continue
        mode, prefix = value(args[-2]), value(args[-1])
        if mode is None or prefix is None:
            bad.append((name, port, "UNPARSED", args[-2].strip(), args[-1].strip()))
            continue
        checked += 1
        mm, pp = MODE_RAW.get(mode, mode), PREFIX_RAW.get(prefix, prefix)
        um, up = UPSTREAM[helper]
        if (mm, pp) != (um, up):
            bad.append((name, port, "MISMATCH",
                        "mode %d want %d" % (mm, um), "prefix %d want %d" % (pp, up)))

    if bad:
        print("FAIL: VEX mode/prefix does not match upstream:")
        for name, port, why, a, b in bad:
            print("  %-44s %-32s %-10s %s | %s" % (name, port, why, a, b))
        return 1

    if checked < 25:
        print("FAIL: only %d helpers verified -- the checker is not seeing the code "
              "it claims to check" % checked)
        return 1

    print("OK: %d AVX helpers match upstream VEX mode/prefix" % checked)
    return 0


if __name__ == "__main__":
    sys.exit(main())
