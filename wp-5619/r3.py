def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:70],s.count(a)); open(p,'w').write(s.replace(a,b))
R='xtask/src/test/runner.rs'
sub(R,"""/// Everything a worker needs; shared read-only between threads.
""","""const VERIFY_HELD_VARS: &str = "KILN_VERIFY_HELD_VARS";

/// The environment of every kiln++ the harness runs: the LLVM tools under
/// test, and the held-variable check (spec/ast.md §5.1), whose faults are
/// errors, unless its variable is `set` in the harness's own environment,
/// which the compiler inherits.
fn kiln_env_with(c: &mut Command, llvm_dir: &Path, set: bool) {
    c.env("KILN_LLVM_DIR", llvm_dir);
    if !set {
        c.env(VERIFY_HELD_VARS, "1");
    }
}

/// [`kiln_env_with`], as the harness's environment has the variable.
pub(super) fn kiln_env(c: &mut Command, llvm_dir: &Path) {
    kiln_env_with(c, llvm_dir, std::env::var_os(VERIFY_HELD_VARS).is_some());
}

/// Everything a worker needs; shared read-only between threads.
""")
sub(R,"""    /// [`kiln_env`] of this run.
    pub(super) fn kiln_env(&self, c: &mut Command) {
        kiln_env(c, &self.cfg.llvm_dir, std::env::var_os(VERIFY_HELD_VARS).is_some());
    }
""","""    /// [`kiln_env`] with this run's LLVM tools.
    fn kiln_env(&self, c: &mut Command) {
        kiln_env(c, &self.cfg.llvm_dir);
    }
""")
sub('xtask/src/test/pch_diff.rs','''        c.env("KILN_LLVM_DIR", &self.cfg.llvm_dir);
''','''        self.kiln_env(&mut c);
''')
sub('xtask/src/test/external.rs','''        c.env("KILN_LLVM_DIR", crate::oracle::Oracle::from_env().unwrap_or_default().llvm_dir());
''','''        let llvm = crate::oracle::Oracle::from_env().unwrap_or_default().llvm_dir();
        super::runner::kiln_env(&mut c, &llvm);
''')
sub('spec/harness.md',"""## The held-variable check

Every kiln++ the harness runs has `KILN_VERIFY_HELD_VARS=1` in its
environment (WP-5619): at""","""## The held-variable check

Every kiln++ the harness runs, a `--pch-diff` producer and an `--external`
case included, has `KILN_VERIFY_HELD_VARS=1` in its environment
(`runner::kiln_env`; WP-5619): at""")
# F9 mutation
sub('crates/kiln_sema/Cargo.toml',"odr-verify-mutation = []\n","""odr-verify-mutation = []
# The mutation of the held-variable check's test: sema does not retire the
# variables of a function named `held_verify_kept` (spec/ast.md §5.1);
# kiln_driver's dev-dependencies enable it.
held-verify-mutation = []
""")
sub('crates/kiln_driver/Cargo.toml',"\n[lints]\n","""
[dev-dependencies]
kiln_sema = { workspace = true, features = ["held-verify-mutation"] }

[lints]
""")
sub('crates/kiln_sema/src/expansion.rs',"""    pub(crate) fn retire_vars(&mut self, vars: &[DeclId]) {
""","""    pub(crate) fn retire_vars(&mut self, vars: &[DeclId]) {
        #[cfg(feature = "held-verify-mutation")]
        if vars.first().is_some_and(|&v| self.held_mutation_keeps(v)) {
            return;
        }
""")
sub('crates/kiln_sema/src/expansion.rs',"""    /// The variables of function `f` declared since `first` (a
""","""    /// The mutation of the held-variable check's test (feature
    /// `held-verify-mutation`, which only `kiln_driver`'s tests enable):
    /// the variables of a function named `held_verify_kept` are not
    /// retired, and `KILN_VERIFY_HELD_VARS` must report them.
    #[cfg(feature = "held-verify-mutation")]
    fn held_mutation_keeps(&self, v: DeclId) -> bool {
        self.ast.decls.get(v).ctx().and_then(|f| self.ast.decls.get(f).name().as_ident())
            .is_some_and(|s| self.ast.symbols().as_str(s) == "held_verify_kept")
    }

    /// The variables of function `f` declared since `first` (a
""")
sub('spec/ast.md',"""     for every compile (`spec/harness.md` "The held-variable check").
""","""     for every compile (`spec/harness.md` "The held-variable check"). The
     `kiln_sema` feature `held-verify-mutation` (enabled only by
     `kiln_driver`'s tests) retires no variable of a function named
     `held_verify_kept`, so that a test sees both commands of the driver
     report one (`crates/kiln_driver/tests/retired_vars.rs`).
""")
sub('xtask/src/test/external.rs','''mod tests {
    use super::*;
''','''mod tests {
    use super::*;

    /// A kiln++ that compiles a case checks its variables
    /// (`spec/harness.md` "The held-variable check"); another compiler
    /// gets no such variable.
    #[test]
    fn an_external_case_runs_the_held_variable_check() {
        let var = |kind| {
            let c = command(Path::new("c++"), kind, Path::new("a.cpp"), &["-fsyntax-only"]);
            c.get_envs().find(|(k, _)| *k == "KILN_VERIFY_HELD_VARS").map(|(_, v)| v.is_some())
        };
        // Set by the harness's caller: the compiler inherits it.
        let inherited = std::env::var_os("KILN_VERIFY_HELD_VARS").is_some();
        assert_eq!(var(CompilerKind::Kiln), (!inherited).then_some(true));
        assert_eq!(var(CompilerKind::Clang), None);
    }
''')
