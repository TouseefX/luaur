//! C++ `extern const luau_FastFunction luauF_table[256]` (lbuiltins.h:9).
//! Source: `VM/src/lbuiltins.cpp:2495-2508` — the dispatch table itself.
//!
//! Each entry implements one builtin inline for `FASTCALL*`. Entries left as
//! `luau_f_missing` always return `-1`, which sends the interpreter down the
//! ordinary call path; that is correct but pays for setting up and unwinding a
//! real call, so the entries that matter for typical code are filled in.
use crate::functions::luau_f_missing::luau_f_missing;
use crate::type_aliases::luau_fast_function::luau_FastFunction;

#[allow(non_upper_case_globals)]
#[export_name = "luaur_luauF_table"]
pub static luauF_table: [luau_FastFunction; 256] = {
    // `LuauBuiltinFunction` discriminants (see luaur-common). The enum is
    // `#[repr(u8)]` with an implicit counter, so these are its declaration order.
    const I_ASSERT: usize = 1;
    const I_MATH_ABS: usize = 2;
    const I_MATH_FLOOR: usize = 12;
    const I_MATH_MAX: usize = 18;
    const I_MATH_MIN: usize = 19;
    const I_MATH_SQRT: usize = 25;
    const I_STRING_BYTE: usize = 41;
    const I_STRING_LEN: usize = 43;
    const I_TYPE: usize = 40;
    const I_TYPEOF: usize = 44;
    const I_STRING_SUB: usize = 45;
    const I_RAWGET: usize = 50;
    const I_RAWSET: usize = 49;
    const I_RAWEQUAL: usize = 51;
    const I_VECTOR: usize = 54;
    const I_RAWLEN: usize = 58;
    const I_GETMETATABLE: usize = 60;
    const I_SETMETATABLE: usize = 61;
    const I_TONUMBER: usize = 62;
    const I_TOSTRING: usize = 63;
    // Upstream appends new builtins at the end of `LuauBuiltinFunction` and at the
    // matching position in `luauF_table`, "when adding builtins, add them above
    // this line" — the 64 dummy entries after it keep older runtimes working.
    const I_TABLE_CREATE: usize = 133;
    const I_TABLE_CLEAR: usize = 134;

    let mut t: [luau_FastFunction; 256] = [Some(luau_f_missing); 256];

    t[I_MATH_ABS] = Some(crate::functions::luau_f_fast::luau_f_abs);
    t[I_MATH_FLOOR] = Some(crate::functions::luau_f_fast::luau_f_floor);
    t[I_MATH_MAX] = Some(crate::functions::luau_f_fast::luau_f_max);
    t[I_MATH_MIN] = Some(crate::functions::luau_f_fast::luau_f_min);
    t[I_MATH_SQRT] = Some(crate::functions::luau_f_fast::luau_f_sqrt);
    t[I_STRING_BYTE] = Some(crate::functions::luau_f_fast::luau_f_byte);
    t[I_STRING_LEN] = Some(crate::functions::luau_f_fast::luau_f_len);
    t[I_STRING_SUB] = Some(crate::functions::luau_f_fast::luau_f_sub);
    t[I_RAWEQUAL] = Some(crate::functions::luau_f_fast::luau_f_rawequal);
    t[I_RAWLEN] = Some(crate::functions::luau_f_fast::luau_f_rawlen);
    t[I_VECTOR] = Some(crate::functions::luau_f_vector::luau_f_vector);
    t[I_TYPE] = Some(crate::functions::luau_f_type::luau_f_type);
    t[I_TYPEOF] = Some(crate::functions::luau_f_typeof::luau_f_typeof);
    t[I_RAWGET] = Some(crate::functions::luau_f_rawget::luau_f_rawget);
    t[I_RAWSET] = Some(crate::functions::luau_f_rawset::luau_f_rawset);
    t[I_GETMETATABLE] = Some(crate::functions::luau_f_getmetatable::luau_f_getmetatable);
    t[I_SETMETATABLE] = Some(crate::functions::luau_f_setmetatable::luau_f_setmetatable);
    t[I_TONUMBER] = Some(crate::functions::luau_f_tonumber::luau_f_tonumber);
    t[I_TOSTRING] = Some(crate::functions::luau_f_tostring::luau_f_tostring);
    t[I_ASSERT] = Some(crate::functions::luau_f_assert::luau_f_assert);

    t[I_TABLE_CREATE] = Some(crate::functions::luau_f_tablecreate::luau_f_tablecreate);
    t[I_TABLE_CLEAR] = Some(crate::functions::luau_f_tableclear::luau_f_tableclear);

    t
};
