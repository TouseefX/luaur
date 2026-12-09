use crate::enums::lua_status::lua_Status;
use crate::functions::luau_execute::luau_execute;
use crate::functions::luau_finishop::luau_finishop;
use crate::functions::luau_poscall::luau_poscall;
use crate::macros::curr_func::curr_func;
use crate::macros::lua_callinfo_opyield::LUA_CALLINFO_OPYIELD;
use crate::macros::scheduled_reentry::SCHEDULED_REENTRY;
use crate::type_aliases::lua_state::lua_State;
use luaur_common::macros::luau_assert::LUAU_ASSERT;

#[allow(non_snake_case)]
pub unsafe fn resume_continue(L: *mut lua_State) {
    resume_continue_to(L, 0);
}

// An offset, not a CallInfo pointer: nested calls may reallocate the frames.
pub(crate) unsafe fn resume_continue_to(L: *mut lua_State, base_offset: isize) {
    // unroll Luau/C combined stack, processing continuations
    while ((*L).status == lua_Status::LUA_OK as u8 || (*L).status == SCHEDULED_REENTRY as u8)
        && (*L).ci > crate::macros::restoreci::restoreci!(L, base_offset)
    {
        LUAU_ASSERT!((*L).baseCcalls == (*L).nCcalls);

        (*L).status = lua_Status::LUA_OK as u8;

        let cl = curr_func!(L);

        if (*cl).isC != 0 {
            if (*(*L).ci).flags & crate::functions::luau_execute::FAST_PCALL_FRAME != 0 {
                crate::functions::luau_execute::fast_pcall_success(L);
                continue;
            }
            // C continuation; we expect this to be followed by Lua continuations
            let c = core::ptr::addr_of!((*cl).inner.c).cast::<crate::records::closure::CClosure>();
            let cont_opt = (*c).cont;
            LUAU_ASSERT!(cont_opt.is_some());

            if let Some(cont) = cont_opt {
                let n = cont(L, 0);

                // continuation can break or yield again
                if (*L).status == lua_Status::LUA_BREAK as u8
                    || (*L).status == lua_Status::LUA_YIELD as u8
                {
                    break;
                }

                if (*L).status == SCHEDULED_REENTRY as u8 {
                    continue;
                }
                luau_poscall(L, (*L).top.offset(-(n as isize)));
            }
        } else {
            if luaur_common::FFlag::LuauYieldIter2.get()
                && ((*(*L).ci).flags & LUA_CALLINFO_OPYIELD as u32) != 0
            {
                luau_finishop(L);
            }

            // Luau continuation; it terminates at the end of the stack or at another C continuation
            luau_execute(L);
        }
    }
}
