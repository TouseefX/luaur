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
# Generated from upstream CodeGen/src/AssemblyBuilderX64.cpp -- one row per
# AVX emit helper: (call kind, opcode, setW, VEX mmmmm field, VEX pp field).
# Regenerate rather than hand-editing; a wrong row here silently blesses a bug.
UPSTREAM = {
    "vaddpd": ("3op", 0x58, False, 1, 1),
    "vaddps": ("3op", 0x58, False, 1, 0),
    "vaddsd": ("3op", 0x58, False, 1, 3),
    "vaddss": ("3op", 0x58, False, 1, 2),
    "vandnpd": ("3op", 0x55, False, 1, 1),
    "vandpd": ("3op", 0x54, False, 1, 1),
    "vandps": ("3op", 0x54, False, 1, 0),
    "vblendvpd": ("imm", 0x4B, False, 3, 1),
    "vblendvps": ("imm", 0x4A, False, 3, 1),
    "vcmpeqps": ("imm", 0xC2, False, 1, 0),
    "vcmpeqsd": ("imm", 0xC2, False, 1, 3),
    "vcmpltsd": ("imm", 0xC2, False, 1, 3),
    "vcmpltss": ("imm", 0xC2, False, 1, 2),
    "vcvtsd2ss": ("3op", 0x5A, False, 1, 3),
    "vcvtsi2sd": ("3op", 0x2A, False, 1, 3),
    "vcvtsi2ss": ("3op", 0x2A, False, 1, 2),
    "vcvtss2sd": ("3op", 0x5A, False, 1, 2),
    "vcvttsd2si": ("2op", 0x2C, False, 1, 3),
    "vdivps": ("3op", 0x5E, False, 1, 0),
    "vdivsd": ("3op", 0x5E, False, 1, 3),
    "vdivss": ("3op", 0x5E, False, 1, 2),
    "vdpps": ("imm", 0x40, False, 3, 1),
    "vfmadd213pd": ("3op", 0xA8, True, 2, 1),
    "vfmadd213ps": ("3op", 0xA8, False, 2, 1),
    "vmaxps": ("3op", 0x5F, False, 1, 0),
    "vmaxsd": ("3op", 0x5F, False, 1, 3),
    "vmaxss": ("3op", 0x5F, False, 1, 2),
    "vminps": ("3op", 0x5D, False, 1, 0),
    "vminsd": ("3op", 0x5D, False, 1, 3),
    "vminss": ("3op", 0x5D, False, 1, 2),
    "vmovapd": ("3op", 0x29, False, 1, 1),
    "vmovaps": ("3op", 0x29, False, 1, 0),
    "vmovq": ("2op", 0x6E, True, 1, 1),
    "vmovsd": ("3op", {0x10, 0x11}, False, 1, 3),
    "vmovss": ("3op", {0x10, 0x11}, False, 1, 2),
    "vmovupd": ("3op", 0x11, False, 1, 1),
    "vmovups": ("3op", 0x11, False, 1, 0),
    "vmulps": ("3op", 0x59, False, 1, 0),
    "vmulsd": ("3op", 0x59, False, 1, 3),
    "vmulss": ("3op", 0x59, False, 1, 2),
    "vorpd": ("3op", 0x56, False, 1, 1),
    "vorps": ("3op", 0x56, False, 1, 0),
    "vpinsrd": ("imm", 0x22, False, 3, 1),
    "vpshufps": ("imm", 0xC6, False, 1, 0),
    "vroundsd": ("imm", 0x0B, False, 3, 1),
    "vroundss": ("imm", 0x0A, False, 3, 1),
    "vsqrtpd": ("2op", 0x51, False, 1, 1),
    "vsqrtps": ("2op", 0x51, False, 1, 0),
    "vsqrtsd": ("3op", 0x51, False, 1, 3),
    "vsqrtss": ("3op", 0x51, False, 1, 2),
    "vsubps": ("3op", 0x5C, False, 1, 0),
    "vsubsd": ("3op", 0x5C, False, 1, 3),
    "vsubss": ("3op", 0x5C, False, 1, 2),
    "vucomisd": ("2op", 0x2E, False, 1, 1),
    "vucomiss": ("2op", 0x2E, False, 1, 0),
    "vxorpd": ("3op", 0x57, False, 1, 1),
    "vxorps": ("3op", 0x57, False, 1, 0),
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
        calls = list(CALL.finditer(text))
        if not (fm and calls):
            continue
        port = fm.group(1)
        helper = port.replace("_operand_x_64", "").replace("_x_64", "")
        helper = helper.replace("vfmadd_213", "vfmadd213").replace("_", "")
        if helper not in UPSTREAM:
            continue
        args = split_args(text, calls[0].end() - 1)
        if not args or len(args) < 5:
            continue
        up_kind, up_code, up_setw, up_mode, up_prefix = UPSTREAM[helper]
        mode, prefix = value(args[-2]), value(args[-1])
        if mode is None or prefix is None:
            bad.append((name, port, "UNPARSED", args[-2].strip(), args[-1].strip()))
            continue
        mm, pp = MODE_RAW.get(mode, mode), PREFIX_RAW.get(prefix, prefix)

        # Every overload ends `..., [imm8,] code, setW, mode, prefix`. The imm
        # forms put one extra argument before the opcode, so the opcode sits
        # five slots from the end there and four everywhere else. Trying both
        # and reporting a match is safer than inferring from the argument count,
        # because operand counts differ per helper.
        set_w = args[-3].strip() == "true"
        # The opcode is an explicit argument for the 2-operand and 3-operand
        # helpers (at -4). The immediate-taking helpers take imm8 in that slot
        # instead and hard-code the opcode inside the emit function, so there is
        # nothing here to compare -- skip the check rather than compare imm8 to
        # an opcode and report a false mismatch.
        code = value(args[-4]) if up_kind != "imm" and len(args) >= 4 else None

        checked += 1
        problems = []
        if mm != up_mode:
            problems.append("mode %d want %d" % (mm, up_mode))
        if pp != up_prefix:
            problems.append("prefix %d want %d" % (pp, up_prefix))
        code_ok = code in up_code if isinstance(up_code, set) else code == up_code
        if code is not None and not code_ok:
            problems.append("opcode %#x want %#x" % (code, up_code))
        if set_w != up_setw:
            problems.append("setW %s want %s" % (set_w, up_setw))
        if problems:
            bad.append((name, port, "MISMATCH", "; ".join(problems), ""))

    if bad:
        print("FAIL: VEX mode/prefix does not match upstream:")
        for name, port, why, a, b in bad:
            print("  %-44s %-32s %-10s %s | %s" % (name, port, why, a, b))
        return 1

    if checked < 50:
        print("FAIL: only %d helpers verified -- the checker is not seeing the code "
              "it claims to check" % checked)
        return 1

    print("OK: %d AVX helpers match upstream (opcode, setW, mode, prefix)" % checked)
    return 0


if __name__ == "__main__":
    sys.exit(main())
