#!/usr/bin/env python3
"""Static guards for the two silent codegen fault classes.

`AssemblyBuilderA64::finalize` asserts that every pending branch fixup targets a
label that `setLabel` actually defined. In a release C++ build that assert is
compiled out; here it traps, and the trap is a bare SIGILL with no message.

This catches the class statically. A label declared with `Label::default()` in
an `IrCmd` arm and branched to within that arm must be defined by one of:

  * `set_label_label(&mut NAME)`                        -- direct
  * `set_label_label_mut(&mut NAME)`                    -- direct (the
                                                          `setLabel(Label&)`
                                                          overload)
  * `emit_abort(&mut build, &mut NAME)`                 -- emits b/setLabel/udf
  * `finalize_target_label(..)` / `get_target_label(..)` -- emits and defines

plus the `fresh` convention: `fresh` is *meant* to be undefined until
`finalize_target_label` emits the abort for it.

Also handles aliasing: `let mismatch = &mut abort as *mut Label;` means a
`set_label_label(&mut *mismatch)` defines `abort`.

It also checks a second class in the X64 lowering: `ScopedRegX64::alloc`
asserts `reg == noreg`, so calling `alloc()` twice on the same scoped register
with no `free()`/`release()` between them traps.

Historical notes -- both of these shipped:
  * `BITARSHIFT_INT64`'s `setLabel(negative)` was swallowed into a line comment.
  * `MUL_ADD`-style FMA had a stray `optBTmp.alloc(SizeX64::dword)` before the
    real `alloc(SizeX64::xmmword)`, double-allocating the same scoped reg.
"""
import re
import sys

SRC = "crates/luaur-code-gen/src/methods/ir_lowering_a_64_lower_inst.rs"
SRC_X64 = "crates/luaur-code-gen/src/methods/ir_lowering_x_64_lower_inst.rs"
DEFINERS = (
    "set_label_label(",       # set_label_label(&mut X)
    "set_label_label_mut(",   # setLabel(Label&) overload
    "emit_abort(",
    "finalize_target_label(",
)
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


def check_double_alloc():
    """ScopedRegX64::alloc asserts reg == noreg, so a second alloc() on the SAME
    object with no free()/release() between them traps.

    Each `let x = ScopedRegX64 { .. };` is tracked individually from its own line
    to the end of its enclosing block. Nested blocks matter: `tmp1` is
    allocated once inside `if needsExtendedBoundsRegs { .. }` and once again
    inside an unrelated later block, and those never overlap. An event is only
    part of this declaration's linear life if it sits at the declaration's own
    brace depth -- anything deeper belongs to a nested block that the compiler
    enters and leaves as a unit.
    """
    lines = open(SRC_X64).read().split("\n")

    # Brace depth at the START of each line.
    depth_before, d = [], 0
    for l in lines:
        depth_before.append(d)
        d += brace_delta(l)

    ends, stack = {}, []
    for i, l in enumerate(lines):
        dd = brace_delta(l)
        if dd > 0:
            for _ in range(dd):
                stack.append(i)
        elif dd < 0:
            for _ in range(-dd):
                if stack:
                    ends[stack.pop()] = i

    ctor = re.compile(r"let (?:mut )?(\w+)\s*=\s*ScopedRegX64\s*\{")
    ev_re = {k: re.compile(r"\b(\w+)\.%s\(" % k) for k in ("alloc", "free", "release")}
    problems = []
    for i, l in enumerate(lines):
        m = ctor.search(l)
        if not m:
            continue
        name = m.group(1)
        # Innermost block that contains the whole declaration (must start
        # strictly before the `let`, else the struct literal itself wins).
        cands = [(s, e) for s, e in ends.items() if s < i < e]
        if not cands:
            continue
        s, e = min(cands, key=lambda se: se[1] - se[0])
        decl_depth = depth_before[i]
        code = strip_comments(lines[i:e + 1]).split("\n")
        held = False
        for k, bl in enumerate(code):
            line_no = i + k
            # A nested block (deeper) is still part of this declaration's life:
            # `optBTmp.alloc(xmmword)` lives inside `if (Constant) { .. }` one
            # level below the declaration. Only a line at this declaration's
            # own depth or shallower starts a fresh, independent life.
            if depth_before[line_no] < decl_depth:
                continue
            # A nested re-declaration of the same name starts a NEW object; the
            # first declaration's life ends here.
            if line_no != i and ctor.search(bl) and ctor.search(bl).group(1) == name:
                break
            for kind, rx in ev_re.items():
                mm = rx.search(bl)
                if mm and mm.group(1) == name:
                    if kind == "alloc":
                        if held:
                            problems.append((i + 1, name))
                        held = True
                    else:
                        held = False
    return problems


if __name__ == "__main__":
    rc = main()
    dbl = check_double_alloc()
    if dbl:
        print("Double ScopedRegX64 alloc (fault class: CODEGEN_ASSERT(reg == noreg)):")
        for ln, n in dbl:
            print("  arm %-6d label %r" % (ln, n))
        rc = 1
    elif rc == 0:
        print("OK: no ScopedRegX64 is allocated twice without a free/release")
    sys.exit(rc)
