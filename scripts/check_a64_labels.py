#!/usr/bin/env python3
"""Guard against undefined-label faults in the A64 lowering.

`AssemblyBuilderA64::finalize` asserts that every pending branch fixup targets a
label that `setLabel` actually defined. In a release C++ build that assert is
compiled out; here it traps, and the trap is a bare SIGILL with no message.

This catches the class statically. A label declared with `Label::default()` in
an `IrCmd` arm and branched to within that arm must be defined by one of:

  * `set_label_label(&mut NAME)`                        -- direct
  * `emit_abort(&mut build, &mut NAME)`                 -- emits b/setLabel/udf
  * `finalize_target_label(..)` / `get_target_label(..)` -- emits and defines

plus the `fresh` convention: `fresh` is *meant* to be undefined until
`finalize_target_label` emits the abort for it.

Also handles aliasing: `let mismatch = &mut abort as *mut Label;` means a
`set_label_label(&mut *mismatch)` defines `abort`.

Historical note: `BITARSHIFT_INT64` shipped with its `setLabel(negative)`
swallowed into a line comment, which is exactly the fault this checks for.
"""
import re
import sys

SRC = "crates/luaur-code-gen/src/methods/ir_lowering_a_64_lower_inst.rs"
DEFINERS = ("set_label_label(", "emit_abort(", "finalize_target_label(")
# Labels handed to a handler struct are defined later, by the trampoline that
# emits that handler's body -- not in the emitting arm. `self_`/`next` on an
# InterruptHandler are the only such pair today.
CROSS_SCOPE = {"self_"}
DECL_RE = re.compile(r"let (?:mut )?(\w+)\s*=\s*Label::default\(\)")
# `let mismatch = if .. { &mut abort as *mut Label } else { .. };` spans lines,
# so match the identifier pair without requiring them on one line.
ALIAS_RE = re.compile(
    r"let (?:mut )?(\w+)\s*=\s*(?:if\b[^;]*?\{\s*)?&mut\s+\*?(\w+)\s*as\s*\*mut\s+Label",
    re.S)
MUT_RE = re.compile(r"&mut\s+\*?(\w+)")


def strip_comments(chunk):
    out = []
    for raw in chunk:
        line, i, in_str = raw, 0, False
        while i < len(line):
            ch = line[i]
            if ch == '"' and (i == 0 or line[i - 1] != "\\"):
                in_str = not in_str
            elif not in_str and line.startswith("//", i):
                line = line[:i]
                break
            i += 1
        out.append(line)
    return "\n".join(out)


def brace_delta(s):
    s = re.sub(r"//.*$", "", s)
    s = re.sub(r'"[^"]*"', '""', s)
    return s.count("{") - s.count("}")


def main():
    lines = open(SRC).read().split("\n")

    ends, stack = {}, []
    for i, l in enumerate(lines):
        d = brace_delta(l)
        if d > 0:
            for _ in range(d):
                stack.append(i)
        elif d < 0:
            for _ in range(-d):
                if stack:
                    ends[stack.pop()] = i

    problems = []
    for i, l in enumerate(lines):
        m = DECL_RE.search(l)
        if not m:
            continue
        cands = [(s, e) for s, e in ends.items() if s <= i < e]
        if not cands:
            continue
        s, e = max(cands)
        # Strip line comments before scanning: a commented-out definition
        # (`// (*self.build).set_label_label(&mut negative);`) must NOT count,
        # which is precisely how the historical bug hid.
        body = strip_comments(lines[s:e + 1])

        names = {mm.group(1) for mm in DECL_RE.finditer(body)}
        # alias -> real label
        alias = {a: r for a, r in ALIAS_RE.findall(body)}
        # every label that appears in a `&mut NAME` position
        used = set(MUT_RE.findall(body))
        # every label that something actually defines
        defined = set()
        for d in DEFINERS:
            for chunk in body.split(d)[1:]:
                # Take until the closing paren of THIS call, then the LAST
                # `&mut X` in it: `emit_abort(&mut *self.build, &mut abort)`
                # starts with the builder, not the label.
                depth, end = 1, 0
                for k, ch in enumerate(chunk):
                    if ch == "(":
                        depth += 1
                    elif ch == ")":
                        depth -= 1
                        if depth == 0:
                            end = k
                            break
                args = chunk[:end]
                allm = MUT_RE.findall(args)
                if allm:
                    defined.add(allm[-1])

        for n in sorted(names):
            if n == "fresh":
                continue  # defined by finalize_target_label for the Undef target
            if n in CROSS_SCOPE:
                continue  # stored in a handler; defined by the trampoline
            if n not in used:
                continue  # declared but never referenced
            real = alias.get(n, n)
            if real in defined or n in defined:
                continue
            problems.append((i + 1, s + 1, n))

    if not problems:
        print("OK: every branched-to label in the A64 lowering is defined")
        return 0
    print("Undefined branch targets (fault class: SIGILL in finalize):")
    for ln, blk, n in problems:
        print("  decl %-6d arm %-6d label %r" % (ln, blk, n))
    return 1


if __name__ == "__main__":
    sys.exit(main())
