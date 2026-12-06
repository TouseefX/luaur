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
    const I_INTEGER_CREATE: usize = 94;
    const I_INTEGER_TONUMBER: usize = 95;
    const I_INTEGER_NEG: usize = 96;
    const I_INTEGER_ADD: usize = 97;
    const I_INTEGER_SUB: usize = 98;
    const I_INTEGER_MUL: usize = 99;
    const I_INTEGER_DIV: usize = 100;
    const I_INTEGER_MIN: usize = 101;
    const I_INTEGER_MAX: usize = 102;
    const I_INTEGER_REM: usize = 103;
    const I_INTEGER_IDIV: usize = 104;
    const I_INTEGER_UDIV: usize = 105;
    const I_INTEGER_UREM: usize = 106;
    const I_INTEGER_MOD: usize = 107;
    const I_INTEGER_CLAMP: usize = 108;
    const I_INTEGER_BAND: usize = 109;
    const I_INTEGER_BOR: usize = 110;
    const I_INTEGER_BNOT: usize = 111;
    const I_INTEGER_BXOR: usize = 112;
    const I_INTEGER_LT: usize = 113;
    const I_INTEGER_LE: usize = 114;
    const I_INTEGER_ULT: usize = 115;
    const I_INTEGER_ULE: usize = 116;
    const I_INTEGER_GT: usize = 117;
    const I_INTEGER_GE: usize = 118;
    const I_INTEGER_UGT: usize = 119;
    const I_INTEGER_UGE: usize = 120;
    const I_INTEGER_LSHIFT: usize = 121;
    const I_INTEGER_RSHIFT: usize = 122;
    const I_INTEGER_ARSHIFT: usize = 123;
    const I_INTEGER_LROTATE: usize = 124;
    const I_INTEGER_RROTATE: usize = 125;
    const I_INTEGER_EXTRACT: usize = 126;
    const I_INTEGER_BTEST: usize = 127;
    const I_INTEGER_COUNTRZ: usize = 128;
    const I_INTEGER_COUNTLZ: usize = 129;
    const I_INTEGER_BSWAP: usize = 130;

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
    // Integer builtins. Upstream registers the whole LBF_INTEGER_* block
    // (lbuiltins.cpp:2746-2782, table indices 93..129). Without it every
    // integer fastcall falls through to luau_f_missing, which returns -1 and
    // hands over to the VM -- but the JIT has *already* consumed the call
    // instruction by then, so the result register is left holding whatever
    // the previous instruction left there (observed: an uninitialised TValue
    // that differs on every run). That is why integer.div under the JIT
    // returned garbage instead of either a value or a proper error.
    t[I_INTEGER_CREATE] = Some(crate::functions::luau_f_integercreate::luau_f_integercreate);
    t[I_INTEGER_TONUMBER] = Some(crate::functions::luau_f_integertonumber::luau_f_integertonumber);
    t[I_INTEGER_NEG] = Some(crate::functions::luau_f_integerneg::luau_f_integerneg);
    t[I_INTEGER_ADD] = Some(crate::functions::luau_f_integeradd::luau_f_integeradd);
    t[I_INTEGER_SUB] = Some(crate::functions::luau_f_integersub::luau_f_integersub);
    t[I_INTEGER_MUL] = Some(crate::functions::luau_f_integermul::luau_f_integermul);
    t[I_INTEGER_DIV] = Some(crate::functions::luau_f_integerdiv::luau_f_integerdiv);
    t[I_INTEGER_MIN] = Some(crate::functions::luau_f_integermin::luau_f_integermin);
    t[I_INTEGER_MAX] = Some(crate::functions::luau_f_integermax::luau_f_integermax);
    t[I_INTEGER_REM] = Some(crate::functions::luau_f_integerrem::luau_f_integerrem);
    t[I_INTEGER_IDIV] = Some(crate::functions::luau_f_integeridiv::luau_f_integeridiv);
    t[I_INTEGER_UDIV] = Some(crate::functions::luau_f_integerudiv::luau_f_integerudiv);
    t[I_INTEGER_UREM] = Some(crate::functions::luau_f_integerurem::luau_f_integerurem);
    t[I_INTEGER_MOD] = Some(crate::functions::luau_f_integermod::luau_f_integermod);
    t[I_INTEGER_CLAMP] = Some(crate::functions::luau_f_integerclamp::luau_f_integerclamp);
    t[I_INTEGER_BAND] = Some(crate::functions::luau_f_integerband::luau_f_integerband);
    t[I_INTEGER_BOR] = Some(crate::functions::luau_f_integerbor::luau_f_integerbor);
    t[I_INTEGER_BNOT] = Some(crate::functions::luau_f_integerbnot::luau_f_integerbnot);
    t[I_INTEGER_BXOR] = Some(crate::functions::luau_f_integerbxor::luau_f_integerbxor);
    t[I_INTEGER_LT] = Some(crate::functions::luau_f_integerlt::luau_f_integerlt);
    t[I_INTEGER_LE] = Some(crate::functions::luau_f_integerle::luau_f_integerle);
    t[I_INTEGER_ULT] = Some(crate::functions::luau_f_integerult::luau_f_integerult);
    t[I_INTEGER_ULE] = Some(crate::functions::luau_f_integerule::luau_f_integerule);
    t[I_INTEGER_GT] = Some(crate::functions::luau_f_integergt::luau_f_integergt);
    t[I_INTEGER_GE] = Some(crate::functions::luau_f_integerge::luau_f_integerge);
    t[I_INTEGER_UGT] = Some(crate::functions::luau_f_integerugt::luau_f_integerugt);
    t[I_INTEGER_UGE] = Some(crate::functions::luau_f_integeruge::luau_f_integeruge);
    t[I_INTEGER_LSHIFT] = Some(crate::functions::luau_f_integerlshift::luau_f_integerlshift);
    t[I_INTEGER_RSHIFT] = Some(crate::functions::luau_f_integerrshift::luau_f_integerrshift);
    t[I_INTEGER_ARSHIFT] = Some(crate::functions::luau_f_integerarshift::luau_f_integerarshift);
    t[I_INTEGER_LROTATE] = Some(crate::functions::luau_f_integerlrotate::luau_f_integerlrotate);
    t[I_INTEGER_RROTATE] = Some(crate::functions::luau_f_integerrrotate::luau_f_integerrrotate);
    t[I_INTEGER_EXTRACT] = Some(crate::functions::luau_f_integerextract::luau_f_integerextract);
    t[I_INTEGER_BTEST] = Some(crate::functions::luau_f_integerbtest::luau_f_integerbtest);
    t[I_INTEGER_COUNTRZ] = Some(crate::functions::luau_f_integercountrz::luau_f_integercountrz);
    t[I_INTEGER_COUNTLZ] = Some(crate::functions::luau_f_integercountlz::luau_f_integercountlz);
    t[I_INTEGER_BSWAP] = Some(crate::functions::luau_f_integerbswap::luau_f_integerbswap);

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
