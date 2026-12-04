use core::ffi::CStr;
use core::sync::atomic::Ordering;

use crate::records::conformance_debugger_state::CONFORMANCE_DEBUGGER_STATE;
use luaur_vm::functions::lua_checkstack::lua_checkstack;
use luaur_vm::functions::lua_getargument::lua_getargument;
use luaur_vm::functions::lua_getinfo::lua_getinfo;
use luaur_vm::functions::lua_getlocal::lua_getlocal;
use luaur_vm::functions::lua_getupvalue::lua_getupvalue;
use luaur_vm::functions::lua_resume::lua_resume;
use luaur_vm::macros::lua_isnil::lua_isnil;
use luaur_vm::macros::lua_minstack::LUA_MINSTACK;
use luaur_vm::macros::lua_pop::lua_pop;
use luaur_vm::macros::lua_tointeger::lua_tointeger;
use luaur_vm::records::lua_debug::LuaDebug;
use luaur_vm::records::lua_state::lua_State;

pub unsafe extern "C" fn conformance_debugger_yield(l: *mut lua_State) -> bool {
    let breakhits = CONFORMANCE_DEBUGGER_STATE.breakhits.load(Ordering::SeqCst);

    assert_eq!(breakhits % 2, 1);
    lua_checkstack(l, LUA_MINSTACK);

    // These carry the expected value in the panic message: a bare `assert_eq!`
    // reports only the macro's own line, which says nothing about which
    // breakpoint diverged. The numbers below are the reference expectations.
    macro_rules! assert_stack_integer {
        ($value:expr) => {{
            let actual = lua_tointeger!(l, -1);
            assert_eq!(
                actual, $value,
                "stack top at breakhit {}: expected {}, got {}",
                breakhits, $value, actual
            );
            lua_pop(l, 1);
        }};
        ($value:expr, $what:expr) => {{
            let actual = lua_tointeger!(l, -1);
            assert_eq!(
                actual, $value,
                "{} at breakhit {}: expected {}, got {}",
                $what, breakhits, $value, actual
            );
            lua_pop(l, 1);
        }};
    }

    // The C++ test helper `findLocal` (tests/Conformance.test.cpp:2271) walks
    // the locals of a level until the name matches: the slot a named local
    // occupies is not fixed, because register reuse decides it. Callers here
    // must search by name rather than assume slot 1.
    macro_rules! find_local {
        ($level:expr, $name:expr) => {{
            let mut found = None;
            let mut slot = 1;
            loop {
                let local = lua_getlocal(l, $level, slot);
                if local.is_null() {
                    break;
                }
                let bytes = CStr::from_ptr(local).to_bytes();
                if bytes == $name {
                    found = Some(slot);
                    break;
                }
                lua_pop(l, 1);
                slot += 1;
            }
            found
        }};
    }

    macro_rules! assert_local {
        ($level:expr, $name:expr, $value:expr) => {{
            let slot = find_local!($level, $name);
            assert!(
                slot.is_some(),
                "no local named {:?} at breakhit {} (level={})",
                $name,
                breakhits,
                $level
            );
            assert_stack_integer!($value, core::concat!("local ", core::stringify!($name)));
        }};
    }

    if breakhits == 1 {
        assert_ne!(0, lua_getargument(l, 0, 1));
        assert_stack_integer!(50);

        assert_ne!(0, lua_getargument(l, 0, 2));
        assert_stack_integer!(42);

        assert_local!(0, b"b", 50);

        let mut ar: LuaDebug = core::mem::zeroed();
        lua_getinfo(l, 0, c"f".as_ptr(), &mut ar);

        let upvalue = lua_getupvalue(l, -1, 1);
        assert!(!upvalue.is_null());
        assert_eq!(CStr::from_ptr(upvalue).to_bytes(), b"a");
        assert_eq!(lua_tointeger!(l, -1), 5);
        lua_pop(l, 2);
    } else if breakhits == 3 {
        assert_local!(0, b"a", 6);
    } else if breakhits == 5 {
        assert_local!(1, b"a", 7);
    } else if breakhits == 7 {
        assert_local!(1, b"a", 8);
    } else if breakhits == 9 {
        assert_local!(1, b"a", 9);
    } else if breakhits == 13 {
        // `findLocal(L, 0, "a")` upstream: search by name, the slot is not fixed.
        let slot = find_local!(0, b"a");
        assert!(slot.is_some(), "no local named 'a' at breakhit 13");
        assert!(lua_isnil!(l, -1));
        lua_pop(l, 1);
    } else if breakhits == 15 {
        let x = lua_getlocal(l, 2, 1);
        assert!(!x.is_null());
        assert_eq!(CStr::from_ptr(x).to_bytes(), b"x");
        lua_pop(l, 1);

        let a1 = lua_getlocal(l, 2, 2);
        assert!(a1.is_null());
    }

    let interruptedthread = CONFORMANCE_DEBUGGER_STATE
        .interruptedthread
        .swap(core::ptr::null_mut(), Ordering::SeqCst);
    if !interruptedthread.is_null() {
        lua_resume(interruptedthread, core::ptr::null_mut(), 0);
    }

    false
}
