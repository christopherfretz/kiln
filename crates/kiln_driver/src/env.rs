//! The environment variables the driver reads (spec/driver.md
//! "Environment variables"): the process's for the `kiln` executable, or
//! a fixed set a library entry is given ([`crate::front_end`]), so that
//! an entry never reads the process environment.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::sync::Arc;

/// Where the driver reads `KILN_*`, `PATH`, `SOURCE_DATE_EPOCH`, `HOME`
/// and `XDG_CACHE_HOME` from: the process environment (the default), or
/// a fixed set of variables. A fixed set is also the whole environment
/// of the programs the driver runs to locate its toolchain (the GCC
/// driver's `-print-search-dirs`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Environment(Option<Arc<BTreeMap<OsString, OsString>>>);

impl Environment {
    /// The process environment, read when a variable is needed.
    pub fn process() -> Environment {
        Environment(None)
    }

    /// Exactly `vars` (a later value of a name replaces an earlier one);
    /// every other variable is unset.
    pub fn fixed<K: Into<OsString>, V: Into<OsString>>(
        vars: impl IntoIterator<Item = (K, V)>,
    ) -> Environment {
        Environment(Some(Arc::new(vars.into_iter().map(|(k, v)| (k.into(), v.into())).collect())))
    }

    /// Whether this is the process environment.
    pub fn is_process(&self) -> bool {
        self.0.is_none()
    }

    /// The variable `name`, as [`std::env::var_os`].
    pub fn var_os(&self, name: &str) -> Option<OsString> {
        match &self.0 {
            None => std::env::var_os(name),
            Some(vars) => vars.get(OsStr::new(name)).cloned(),
        }
    }

    /// The variable `name` when it is set and valid Unicode, as
    /// [`std::env::var`]`(name).ok()`.
    pub fn var(&self, name: &str) -> Option<String> {
        self.var_os(name).and_then(|v| v.into_string().ok())
    }

    /// A command running `program` in this environment: the process's,
    /// or exactly the fixed set (`PATH` included, which also finds
    /// `program` when it names no directory).
    pub(crate) fn command(&self, program: impl AsRef<OsStr>) -> std::process::Command {
        let mut cmd = std::process::Command::new(program);
        if let Some(vars) = &self.0 {
            cmd.env_clear().envs(vars.iter());
        }
        cmd
    }
}

/// Whether `KILN_FN_NAMES_VERIFY=1` is set in `env`: the function-name
/// span table records and self-checks every record (spec/ast.md §24.7;
/// `cargo xtask test --fn-names-verify` sets it for every compile).
pub(crate) fn fn_names_verify(env: &Environment) -> bool {
    env.var_os("KILN_FN_NAMES_VERIFY").is_some_and(|v| v == "1")
}

/// Whether `KILN_DECL_ORDER_VERIFY=1` is set in `env`: the front end
/// records the declaration-extent table and checks the declaration-order
/// contract at the end of the unit (spec/ast.md §4.6; a corpus run with
/// it set checks every unit).
pub(crate) fn decl_order_verify(env: &Environment) -> bool {
    env.var_os("KILN_DECL_ORDER_VERIFY").is_some_and(|v| v == "1")
}

/// Whether `KILN_VERIFY_HELD_VARS=1` is set in `env`: at the end of a
/// unit without errors the front end checks that every initialized
/// block-scope variable is declared by a statement and that nothing names
/// one that sema made and no statement declares, a fault being an error
/// `drv_verify_held_vars` (spec/ast.md §5.1; `cargo xtask test` sets it
/// for every compile of a kiln++).
pub(crate) fn verify_held_vars(env: &Environment) -> bool {
    env.var_os("KILN_VERIFY_HELD_VARS").is_some_and(|v| v == "1")
}

/// Whether `KILN_STATIC_INIT_FACTS=1` is set in `env`: a compile to code
/// records the static-initialization facts and code generation reads
/// them, as `-fkiln-static-init-facts` (spec/ast.md §25.6; a corpus run
/// with it set checks that the IR does not change).
pub(crate) fn static_init_facts(env: &Environment) -> bool {
    env.var_os("KILN_STATIC_INIT_FACTS").is_some_and(|v| v == "1")
}

/// Whether `KILN_VERIFY_WRITTEN_REFS=1` is set in `env`: the
/// written-reference table records, and at the end of the unit every
/// entry's range is checked against the range contract, a fault being an
/// error (spec/ast.md §18.2.1, WP-3866; `KILN_VERIFY_WRITTEN_REFS=1
/// cargo xtask test <dirs>` runs a corpus under the check).
pub(crate) fn verify_written_refs(env: &Environment) -> bool {
    env.var_os("KILN_VERIFY_WRITTEN_REFS").is_some_and(|v| v == "1")
}

/// Whether `KILN_VERIFY_LEXICAL_LISTS=1` is set in `env`: at the end of the
/// unit every declaration is checked to be in one lexical list, or in none for
/// a reason of the table in spec/ast.md §6.1, a fault being an error
/// `drv_verify_lexical_lists` (`cargo xtask test` sets it for every compile).
pub(crate) fn verify_lexical_lists(env: &Environment) -> bool {
    env.var_os("KILN_VERIFY_LEXICAL_LISTS").is_some_and(|v| v == "1")
}

/// `KILN_FAULT_LEXICAL_LISTS=<name>` in `env`: every new class `<name>` is left
/// out of the overlay of the lexical lists, a fault the check above must find
/// (a test switch).
pub(crate) fn fault_lexical_lists(env: &Environment) -> Option<String> {
    env.var("KILN_FAULT_LEXICAL_LISTS").filter(|v| !v.is_empty())
}

/// Check the raw marks of instantiations that acquired symbols, without
/// enabling the optional odr-use records.
pub(crate) fn verify_use_marks(env: &Environment) -> bool {
    env.var_os("KILN_VERIFY_USE_MARKS").is_some_and(|v| v == "1")
}

/// Whether `KILN_VERIFY_ODR_USES=1` is set in `env`: the odr-use records
/// are recorded and checked against every definition of the unit (V1)
/// and, in a compile to code, against the module (V2), a fault being an
/// error `drv_verify_odr_uses` (spec/ast.md §29.6.10; a corpus run with
/// it set checks every unit).
pub(crate) fn verify_odr_uses(env: &Environment) -> bool {
    env.var_os("KILN_VERIFY_ODR_USES").is_some_and(|v| v == "1")
}

/// Whether `KILN_WREF_RAW` is set in `env`: the written-reference dump
/// prefixes each line with the name's raw location (a developer switch).
pub(crate) fn wref_raw(env: &Environment) -> bool {
    env.var_os("KILN_WREF_RAW").is_some()
}

/// The names only: values may be secrets.
impl std::fmt::Debug for Environment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            None => f.write_str("Environment::process()"),
            Some(vars) => f.debug_tuple("Environment::fixed").field(&vars.keys()).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_hides_the_process_environment() {
        let e = Environment::fixed([("KILN_X", "1"), ("PATH", "/nowhere"), ("KILN_X", "2")]);
        assert_eq!(e.var("KILN_X").as_deref(), Some("2"));
        assert_eq!(e.var("PATH").as_deref(), Some("/nowhere"));
        // `HOME` is set in any test environment kiln runs in, but not here.
        assert_eq!(e.var_os("HOME"), None);
        assert!(!e.is_process() && Environment::default().is_process());
        assert_eq!(format!("{e:?}"), r#"Environment::fixed(["KILN_X", "PATH"])"#);
    }
}
