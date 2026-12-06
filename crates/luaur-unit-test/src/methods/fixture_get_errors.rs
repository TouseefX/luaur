use crate::records::fixture::Fixture;
use alloc::string::String;
use luaur_analysis::functions::to_string_error::to_string_type_error;
use luaur_analysis::records::check_result::CheckResult;

impl Fixture {
    /// C++: `Fixture::getErrors` (tests/Fixture.cpp:673-678)
    ///
    /// ```cpp
    /// std::string Fixture::getErrors(const CheckResult& cr)
    /// {
    ///     std::stringstream ss;
    ///     dumpErrors(ss, cr.errors);
    ///     return ss.str();
    /// }
    /// ```
    ///
    /// `dumpErrors` writes one `toString(error)` per element, so the port
    /// concatenates `to_string_type_error` over `cr.errors`. The previous
    /// version built a `format_args!` for a stub sink and returned the still-
    /// empty `ss`, which both failed to compile and would have produced an
    /// empty message in every `REQUIRE_MESSAGE!(..., "{}", self.get_errors(r))`
    /// call site.
    pub fn get_errors(&mut self, cr: &CheckResult) -> String {
        let mut ss = String::new();
        for error in cr.errors.iter() {
            ss.push_str(&to_string_type_error(error));
            ss.push('\n');
        }
        ss
    }
}
