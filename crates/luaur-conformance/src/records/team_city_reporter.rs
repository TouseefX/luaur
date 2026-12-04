//! TeamCity reporter shim.
//!
//! Upstream `tests/TeamCityReporter.*` hooks doctest's reporter API to emit
//! TeamCity service messages. This port has no doctest dependency: the tests are
//! plain Rust `#[test]` functions, and nothing constructs a `TeamCityReporter`.
//! The type exists so the surrounding generated skeletons have something to
//! reference.
//!
//! The previous version of this file declared its helpers in an `extern "Rust"`
//! block with no definitions anywhere in the crate. That is an undefined-symbol
//! reference by construction, so it linked on ELF (which permits undefined weak
//! refs until they are actually called) but failed on Windows/MSVC with
//! `LNK2019: unresolved external symbol get_doctest_field_str`. Nothing called
//! them, so there was no behaviour to preserve — they are implemented as the
//! no-ops they always were at runtime.

extern crate alloc;

use alloc::string::String;
use core::ffi::c_void;

#[repr(C)]
#[derive(Debug, Clone)]
pub struct TeamCityReporter {
    pub(crate) current_test: *const c_void,
}

impl TeamCityReporter {
    pub fn team_city_reporter(&mut self) {}

    pub fn report_query(&mut self, _query: &c_void) {}

    pub fn test_run_start(&mut self) {}

    pub fn test_run_end(&mut self, _stats: &c_void) {}

    pub fn test_case_start(&mut self, in_data: &c_void) {
        self.current_test = in_data as *const c_void;
    }

    // called when a test case is reentered because of unfinished subcases
    pub fn test_case_reenter(&mut self, _in_data: &c_void) {}

    pub fn test_case_end(&mut self, _in_data: &c_void) {}

    pub fn test_case_exception(&mut self, _in_data: &c_void) {}

    pub fn subcase_start(&mut self, _in_data: &c_void) {}

    pub fn subcase_end(&mut self) {}

    pub fn log_assert(&mut self, _ad: &c_void) {}

    pub fn log_message(&mut self, _md: &c_void) {}

    pub fn test_case_skipped(&mut self, _in_data: &c_void) {}
}

/// Field accessors and stdio helpers used by the reporter hook above.
///
/// These stay out of the public surface but keep real definitions so the module
/// is self-contained regardless of whether a future change starts calling them.
#[allow(dead_code)]
mod crate_external {
    use super::*;

    pub(crate) fn get_doctest_field_str(_base: *const c_void, _field: &str) -> String {
        String::new()
    }

    pub(crate) fn get_doctest_field_i32(_base: *const c_void, _field: &str) -> i32 {
        0
    }

    pub(crate) fn get_doctest_field_f64(_base: *const c_void, _field: &str) -> f64 {
        0.0
    }

    pub(crate) fn get_doctest_field_bool(_base: *const c_void, _field: &str) -> bool {
        false
    }

    pub(crate) fn get_doctest_field_cstr(_base: *const c_void, _field: &str) -> String {
        String::new()
    }

    // Each signature needs a unique Rust name; `c_printf` cannot be overloaded.
    pub(crate) fn c_printf_2(_fmt: &str, _a0: &String, _a1: &String) -> i32 {
        0
    }

    pub(crate) fn c_printf_3_i32(_fmt: &str, _a0: &String, _a1: &String, _a2: &i32) -> i32 {
        0
    }

    pub(crate) fn c_printf_3_f64(_fmt: &str, _a0: &String, _a1: &String, _a2: &f64) -> i32 {
        0
    }

    pub(crate) fn c_printf_3_str(_fmt: &str, _a0: &String, _a1: &String, _a2: &String) -> i32 {
        0
    }

    pub(crate) fn c_fflush_stdout() -> i32 {
        0
    }
}
