#!/usr/bin/env python3
"""Check that AVX emit helpers pass VEX *field* values, not raw opcode bytes.

Upstream `placeAvx` takes `mode` (the VEX mmmmm field: AVX_0F/AXV_0F38/AVX_0F3A
== 1/2/3) and `prefix` (the VEX pp field: AVX_NP/AVX_66/AVX_F3/AVX_F2 == 0/1/2/3).
The port's `place_vex` accepts the raw x86 bytes (0x0F/0x38/0x3A, 0x66/0xF3/0xF2)
and maps them down, so a correct call site may pass EITHER form.

What is NOT acceptable is a value that normalizes to nothing, because it then
overflows the 5-bit / 2-bit field and corrupts the byte. The port did exactly
that for the three-operand `placeAvx(..., code, setW, mode, prefix)` helpers,
which take no immediate: `vcmpltss` passed the opcode 0xc2 as `mode` and the map
byte 0x0f as `prefix`, and `vfmadd213ps`/`vfmadd213pd` passed the 0F38 map byte
0x38 in the prefix slot. Every such instruction was malformed.

Two-operand helpers are excluded: their `placeAvx(name, dst, src, code0, code1,
setW, mode, prefix)` overload takes two opcodes, so a small first byte there is
legitimate.
"""
import os
import re
import sys

SRC = "crates/luaur-code-gen/src/methods"

MODE = {0x0F: 1, 0x38: 2, 0x3A: 3}
PREFIX = {0x66: 1, 0xF3: 2, 0xF2: 3}

THREE_OPERAND = re.compile(
    r"pub fn (\w+)\(.*?place_avx_c_char_operand_x_64_operand_x_64_operand_x_64_u8_bool_u8_u8\("
    r".*?,\s*(0x[0-9A-Fa-f]+),\s*(?:true|false),\s*(0x[0-9A-Fa-f]+),\s*(0x[0-9A-Fa-f]+),\s*\)",
    re.S,
)


def norm(v, table):
    return table.get(v, v)


def main():
    bad = []
    seen = 0
    for name in sorted(os.listdir(SRC)):
        if not name.startswith("assembly_builder_x_64_"):
            continue
        text = open(os.path.join(SRC, name)).read()
        for m in THREE_OPERAND.finditer(text):
            seen += 1
            fn, mode, prefix = m.group(1), int(m.group(3), 16), int(m.group(4), 16)
            mm, pp = norm(mode, MODE), norm(prefix, PREFIX)
            if mm > 0b11111 or pp > 0b11:
                bad.append((name, fn, hex(mode), hex(prefix), mm, pp))

    if bad:
        print("FAIL: AVX helpers pass values that overflow the VEX fields:")
        for name, fn, mode, prefix, mm, pp in bad:
            print("  %s: %s() mode=%s prefix=%s -> %d,%d" % (name, fn, mode, prefix, mm, pp))
        return 1

    print("OK: %d three-operand AVX helpers encode valid VEX mode/prefix fields" % seen)
    return 0


if __name__ == "__main__":
    sys.exit(main())
