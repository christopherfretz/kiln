//! The forms g++ writes otherwise than clang (spec/abi.md "Unit symbols"):
//! what kiln names for each g++ is a symbol of its object, byte for byte,
//! and what it leaves out is listed.

use super::{answers, compilers, declared_names, disagreements, level_of, nm, parse};
use kiln_abi::unit_symbols::{Compiler, Family, Reason, Role, unit_symbols};

mod cases;

/// A program, the names of declared functions it does not use, and the
/// symbols that answer a Reason for the g++ versions named.
struct Form {
    name: &'static str,
    src: &'static str,
    idle: &'static [&'static str],
    kept: &'static [(&'static [u32], &'static [&'static str])],
}

impl Form {
    fn kept_for(&self, version: u32) -> Vec<&'static str> {
        let of = self.kept.iter().filter(|(v, _)| v.contains(&version));
        of.flat_map(|(_, names)| names.iter().copied()).collect()
    }
}

/// Both ways, with each installed g++: an `Ok` name is a symbol, a symbol is
/// an `Ok` name or listed.
#[test]
fn the_forms_of_gnu_are_named_as_each_gnu_names_them() {
    let (real, missing) = compilers();
    let mut bad = Vec::new();
    for r in real.iter().filter(|r| r.compiler.family == Family::Gnu) {
        for form in cases::FORMS {
            let tu = parse(form.src, level_of(r.compiler));
            let rows = unit_symbols(&tu.ast, r.compiler);
            let who = format!("{} {}", r.command, form.name);
            let symbols = nm(r, form.name, form.src);
            let kept = form.kept_for(r.compiler.version);
            let must = declared_names(&tu.ast, &rows);
            disagreements(&who, &must, &rows, &symbols, form.idle, &kept, &mut bad);
        }
    }
    eprintln!("missing: {missing:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The answers for the declarations `of` form `name`, in their order: the
/// forms that keep a Reason beside those that are named.
#[test]
fn what_is_counted_or_written_otherwise_keeps_its_reason() {
    use Reason::{KnownDivergence, NotModelled};
    let ok = |n: &str| Ok(n.to_owned());
    let calls = |form: &str, of: &str, version: u32| -> Vec<Result<String, Reason>> {
        let form = cases::FORMS.iter().find(|f| f.name == form).expect("form");
        answers(&parse(form.src, 22).ast, Compiler::gnu(version), of)
            .into_iter()
            .filter(|(role, r)| *role == Role::Declaration && *r != Err(Reason::Dependent))
            .map(|(_, r)| r)
            .collect()
    };
    let known = Err(KnownDivergence);
    for version in [13, 14] {
        let got = calls("lambdas with a static call operator", "operator()", version);
        let named: Vec<_> = got.iter().filter_map(|r| r.as_ref().ok()).collect();
        let want = [
            "_ZNK1vMUlvE_clEv",
            "_ZNK1S1gMUlvE_clEv",
            "_ZZL4nonevENKUlvE_clEv",
            "_ZZL4nonevENKUliE_clEi",
            "_ZZL4nonevENKUlvE0_clEv",
        ];
        assert_eq!(named, want, "g++ {version}");
        assert!(got.iter().all(|r| r.is_ok() || *r == known), "g++ {version}: {got:?}");
    }
    for version in [13, 14, 16] {
        let got = calls("closures whose signatures name closure types", "operator()", version);
        assert_eq!(got, vec![known.clone(); 4], "g++ {version}");
        let form =
            "a closure of an explicit specialization of a static variable template of a namespace";
        assert_eq!(calls(form, "operator()", version), vec![known.clone(); 2], "g++ {version}");
        let got = calls("a closure of a variable with an abi tag", "operator()", version);
        assert_eq!(got, [Err(NotModelled)], "g++ {version}");
        for f in ["f", "g"] {
            let got = calls("a literal of a dependent type beside a scoped name", f, version);
            assert_eq!(got, std::slice::from_ref(&known), "{f} for g++ {version}");
        }
        let got = calls("a parameter converted to the type of another", "a0", version);
        assert_eq!(got, [Err(NotModelled)], "g++ {version}");
        let got = calls("specializations that differ in parentheses only", "p0", version);
        assert_eq!(got, [Err(NotModelled)], "g++ {version}");
    }
    let got = calls("a constrained parameter of a generic lambda", "operator()", 13);
    assert_eq!(got, [ok("_ZZL1hvENKUlTyT_E_clIiEEDaS_")]);
    let got = calls("a constrained friend template that a class defines", "g", 13);
    assert_eq!(got, [ok("_Z1gIiEv1XIiET_")]);
}
