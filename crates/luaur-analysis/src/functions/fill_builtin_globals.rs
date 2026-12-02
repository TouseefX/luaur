use crate::type_aliases::scope_ptr_type::ScopePtr;
use luaur_ast::records::ast_name_table::AstNameTable;

/// Owned storage for the deprecation replacements published through
/// `Global::deprecated`.
///
/// The C++ `LintContext::Global` holds `std::optional<const char*>` pointing
/// into the *caller's* `Binding`, which outlives the lint run there. In this
/// port the `Binding` is passed by value and dropped when this function
/// returns, so publishing `binding.deprecated_suggestion.as_ptr()` handed the
/// linter a dangling pointer: the warning text came out as the suggestion
/// followed by freed heap (`"waitw\u{7f}"`). Keep one allocation per
/// replacement alive for the life of the process instead. Lint runs are
/// short-lived and the set of deprecated globals is small and bounded, so this
/// leaks only a handful of bytes per distinct suggestion.
fn intern_replacement(text: &str) -> *const core::ffi::c_char {
    use std::sync::{Mutex, OnceLock};

    static INTERNED: OnceLock<Mutex<Vec<alloc::ffi::CString>>> = OnceLock::new();

    let mut interned = INTERNED
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(existing) = interned
        .iter()
        .find(|candidate| candidate.as_bytes() == text.as_bytes())
    {
        return existing.as_ptr();
    }

    let owned = alloc::ffi::CString::new(text).unwrap();
    let pointer = owned.as_ptr();
    interned.push(owned);
    pointer
}

/// C++ `static void fillBuiltinGlobals(LintContext& context, const AstNameTable& names, const ScopePtr& env)`.
pub fn fill_builtin_globals(
    context: &mut crate::records::lint_context::LintContext,
    names: &AstNameTable,
    env: &ScopePtr,
) {
    let mut current = env.clone();
    loop {
        for (symbol, binding) in &current.bindings {
            let name = names.get(symbol.c_str());

            if name.value.is_null() {
                continue;
            }

            let global = context.builtin_globals.get_or_insert(name);
            global.r#type = binding.type_id;

            if binding.deprecated {
                global.deprecated = if binding.deprecated_suggestion.is_empty() {
                    Some(core::ptr::null())
                } else {
                    Some(intern_replacement(binding.deprecated_suggestion.as_str()))
                };
            }
        }

        if let Some(ref parent) = current.parent {
            current = parent.clone();
        } else {
            break;
        }
    }
}
