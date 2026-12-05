#!/usr/bin/env python3
"""Check that AVX emit helpers pass VEX *field* values, not raw opcode bytes.

Upstream `placeAvx` takes `mode` (the VEX mmmmm field: AVX_0F / AVX_0F38 /
AVX_0F3A == 1/2/3) and `prefix` (the VEX pp field: AVX_NP / AVX_66 / AVX_F3 /
AVX_F2 == 0/1/2/3). Those are always the LAST TWO arguments of a place_avx
call, for both the immediate-taking and the plain overloads.

The port's `place_vex` accepts either the raw x86 byte (0x0F/0x38/0x3A and
0x66/0xF3/0xF2) or the already-narrowed field value, and folds the raw form
down. Either spelling of a valid field is therefore fine. A value that folds
to nothing overflows the 5-bit / 2-bit VEX field and corrupts the byte, and
that is the defect this checker catches.

The port shipped that defect three times:
  vcmpltss     mode=0xc2 (the opcode!)  prefix=0x0f (the map byte)
  vfmadd213ps  prefix=0x38 (the 0F38 map byte, in the pp slot)
  vfmadd213pd  prefix=0x38 (same)
  vblendvps    mode=0x4a (the opcode!)
Each of those instructions was emitted with a corrupt VEX prefix.
"""
import os
import re
import sys

SRC = "crates/luaur-code-gen/src/methods"

MODE = {0x0F: 1, 0x38: 2, 0x3A: 3}
PREFIX = {0x66: 1, 0xF3: 2, 0xF2: 3}

FUNC = re.compile(r"pub fn (\w+)\(")
CALL = re.compile(r"\bplace_avx_[a-z0-9_]+\(")
HEX = re.compile(r"0x[0-9A-Fa-f]+")


def split_args(text, open_paren):
    """Split the argument list starting at text[open_paren] == '(' on top-level commas."""
    depth = 0
    args, cur = [], []
    for i in range(open_paren, len(text)):
        ch = text[i]
        if ch in "([{":
            depth += 1
            if depth == 1:
                continue
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                # Rust allows a trailing comma; do not let it become an argument.
                if cur and "".join(cur).strip():
                    args.append("".join(cur))
                return args
        elif ch == "," and depth == 1:
            args.append("".join(cur))
            cur = []
            continue
        cur.append(ch)
    return None


def main():
    bad, seen = [], 0
    for name in sorted(os.listdir(SRC)):
        if not name.startswith("assembly_builder_x_64_"):
            continue
        text = open(os.path.join(SRC, name)).read()
        for cm in CALL.finditer(text):
            args = split_args(text, cm.end() - 1)
            if not args or len(args) < 6:
                continue
            mode_s, prefix_s = args[-2].strip(), args[-1].strip()
            if not (HEX.fullmatch(mode_s) and HEX.fullmatch(prefix_s)):
                continue
            # Identify the enclosing helper for a readable message.
            fm = [f for f in FUNC.finditer(text) if f.start() < cm.start()]
            fn = fm[-1].group(1) if fm else name
            seen += 1
            mode, prefix = int(mode_s, 16), int(prefix_s, 16)
            mm, pp = MODE.get(mode, mode), PREFIX.get(prefix, prefix)
            if mm > 0b11111 or pp > 0b11:
                bad.append((name, fn, mode_s, prefix_s, mm, pp))

    if bad:
        print("FAIL: AVX helpers pass values that overflow the VEX fields:")
        for name, fn, mode, prefix, mm, pp in bad:
            print("  %s: %s() mode=%s prefix=%s -> %d,%d" % (name, fn, mode, prefix, mm, pp))
        return 1

    if seen < 10:
        print("FAIL: only %d AVX helper(s) parsed -- the checker is not seeing the "
              "code it claims to check" % seen)
        return 1

    print("OK: %d AVX helpers encode valid VEX mode/prefix fields" % seen)
    return 0


if __name__ == "__main__":
    sys.exit(main())
