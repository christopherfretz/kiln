//! WP-5560: respelling the operand of a `^^`. The operand has the entry of
//! the same name without `^^`, marked; the queries read the mark, since
//! `^^` looks a name up otherwise than a nested-name-specifier does and
//! does not see through a using-declaration ([expr.reflect]/5).

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{RequalReason, RequalSession, respell_admissible};

use super::{Scratch, lookup, ns, options, row, spell};

/// Parses `src` as C++26 with reflection; `Err` is its first error.
fn reflect<T: Send>(
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> Result<T, String> {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    let args =
        ["-std=c++26", "-freflection", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, options(), check).unwrap();
    if report.errors > 0 {
        return Err(format!("{:?}", report.first_error));
    }
    Ok(report.value.expect("no translation unit"))
}

fn accepts(src: &str) -> bool {
    reflect(src, |_| {}).is_ok()
}

/// Asks to replace the one-component qualifier of the name at `at` (an
/// offset in `src`) with `target`; the answer is the spelled qualifier.
fn requalify(src: &str, at: usize, role: RefRole, target: &[&str]) -> Result<String, RequalReason> {
    reflect(src, |fe| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(fe.ast, target));
        respell_admissible(&session, row(fe, at, role), 1, target, true)
            .map(|path| spell(fe.ast, &path, true))
    })
    .unwrap()
}

/// The offset of the name after `q::` in the one `lead` + `q::`.
fn after_q(src: &str, lead: &str) -> usize {
    let lead = format!("{lead}q::");
    assert_eq!(src.matches(&lead).count(), 1, "{lead}");
    src.find(&lead).unwrap() + lead.len()
}

/// Asks to respell into `p` the operand of `^^q::name` and the `q::name` in
/// `control` (at its `@`, else at its end), both after `decls`; `want` is
/// whether each certifies. A certified edit is compiled, the operand's as
/// the same reflection before and after. The last name of a namespace
/// alias's target has a role of its own.
#[track_caller]
fn check(decls: &str, name: &str, role: RefRole, control: &str, want: (bool, bool)) {
    let (control, tail) = control.split_once('@').unwrap_or((control, ""));
    let src = format!("{decls}constexpr auto r = ^^q::{name};\n{control}q::{name}{tail};\n");
    let edit = |lead: &str, role: RefRole| {
        let answer = requalify(&src, after_q(&src, lead), role, &["p"]);
        if let Ok(path) = &answer {
            assert_eq!(path, "::p::");
        }
        (answer.is_ok(), answer)
    };
    let control_role = if role == RefRole::Nns { RefRole::NamespaceAlias } else { role };
    let (operand, plain) = (edit("^^", role), edit(control, control_role));
    assert_eq!((operand.0, plain.0), want, "{:?} {:?}\n{src}", operand.1, plain.1);
    // The certificate is right: the edited operand is the same reflection.
    let same = format!("{decls}static_assert(^^q::{name} == ^^::p::{name});\n");
    if want.0 {
        assert!(accepts(&same), "{same}");
    }
    if want.1 {
        let edited = src.replace(&format!("{control}q::"), &format!("{control}::p::"));
        assert!(accepts(&edited), "{edited}");
    }
}

#[test]
fn an_operand_reached_through_a_directive_certifies_beside_its_control() {
    let q = "namespace q { int f(); int v; namespace n { int x; } struct S {}; \
             template<class T> struct C {}; template<class T> concept K = true; }\n\
             namespace p { using namespace q; }\n";
    check(q, "f", RefRole::Expr, "int (*c)() = ", (true, true));
    check(q, "v", RefRole::Expr, "int &c = ", (true, true));
    check(q, "n", RefRole::Nns, "namespace c = ", (true, true));
    check(q, "S", RefRole::Type, "using c = ", (true, true));
    check(q, "K", RefRole::Concept, "bool c = @<int>", (true, true));
}

/// `namespace q { namespace n {} int n(); }`-style hiding: a qualifier is
/// looked up among namespaces only, a `^^` operand is not.
#[test]
fn a_function_hides_the_namespace_of_an_operand_only() {
    let hidden = "namespace q { namespace n { int x; } }\n\
                  namespace p { using namespace q; int n(); }\n";
    check(hidden, "n", RefRole::Nns, "namespace c = ", (false, true));
    let variable = "namespace q { namespace n { int x; } }\n\
                    namespace p { using namespace q; int n; }\n";
    check(variable, "n", RefRole::Nns, "namespace c = ", (false, true));
    // What the naive edit does.
    assert!(accepts(&format!("{hidden}static_assert(^^q::n != ^^p::n);\n")));
}

/// Two aliases of one namespace are two declarations, so another one is
/// refused with and without `^^`; for `^^` they are two reflections too.
#[test]
fn another_alias_is_another_reflection() {
    let aliases = "namespace m { int x; }\nnamespace q { namespace a = ::m; }\n\
                   namespace p { namespace a = ::m; }\n";
    check(aliases, "a", RefRole::Nns, "namespace c = ", (false, false));
    assert!(accepts(&format!("{aliases}static_assert(^^q::a != ^^p::a);\n")));
    let one = "namespace m { int x; }\nnamespace q { namespace a = ::m; }\n\
               namespace p { using namespace q; }\n";
    check(one, "a", RefRole::Nns, "namespace c = ", (true, true));
}

/// [expr.reflect]/5: an id-expression that finds a using-declaration is
/// ill-formed after `^^`.
#[test]
fn a_using_declaration_is_not_reflected() {
    let using = "namespace q { int f(); int v; }\nnamespace p { using q::f; using q::v; }\n";
    let src = format!("{using}constexpr auto r = ^^q::f;\nconstexpr auto s = ^^q::v;\n");
    for name in ["f", "v"] {
        let at = after_q(&src, if name == "f" { "r = ^^" } else { "s = ^^" });
        assert_eq!(
            requalify(&src, at, RefRole::Expr, &["p"]),
            Err(RequalReason::QualifierUnstable),
            "{name}"
        );
        assert!(!accepts(&format!("{using}constexpr auto r = ^^p::{name};\n")), "{name}");
    }
}

/// `^^` names one function: another overload at the new spelling makes the
/// edited operand ill-formed.
#[test]
fn an_added_overload_refuses() {
    let src = "namespace q { int f(); }\nnamespace p { using namespace q; }\n\
               namespace o { int f(long); }\nnamespace p { using namespace o; }\n\
               constexpr auto r = ^^q::f;\n";
    let at = after_q(src, "^^");
    assert!(requalify(src, at, RefRole::Expr, &["p"]).is_err());
    assert!(!accepts(&src.replace("^^q::f", "^^::p::f")));
}

/// A class member's operand answers as the member's name does without `^^`.
#[test]
fn a_member_operand_answers_as_its_control() {
    let src = "namespace q { struct S { int m; void g(); }; }\n\
               constexpr auto r = ^^q::S::m;\nint q::S::*c = &q::S::m;\n";
    reflect(src, |fe| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let q = NsRef::Real(ns(fe.ast, &["q"]));
        let ask = |lead: &str| {
            let at = src.find(lead).unwrap() + lead.len();
            let r = row(fe, at, RefRole::Expr);
            [0, 1, 2].map(|n| respell_admissible(&session, r, n, q, true))
        };
        assert_eq!(ask("^^q::S::"), ask("&q::S::"));
    })
    .unwrap();
}

/// Every marked entry is the operand's own name: neither its qualifier nor
/// a template argument, nor the same name without `^^`, is marked.
#[test]
fn the_mark_is_on_the_operands_name_alone() {
    let src = "namespace q { int f(); struct S {}; template<class T> struct C { int m; }; \
               namespace n { int x; } namespace a = n; }\n\
               constexpr auto r1 = ^^q::f; constexpr auto r2 = ^^q::S;\n\
               constexpr auto r3 = ^^q::C<q::S>; constexpr auto r4 = ^^q::C<q::S>::m;\n\
               constexpr auto r5 = ^^q::n; constexpr auto r6 = ^^q::a;\n\
               constexpr auto r7 = ^^q::S const *; constexpr auto r8 = ^^q::C;\n\
               int (*c)() = &q::f; q::S s; namespace c1 = q::n;\n";
    let marked = reflect(src, |fe| {
        assert!(lookup(fe.ast, fe.ast.tu, "r1").index() > 0);
        let refs = &fe.ast.written_refs;
        let mut names = Vec::new();
        for &id in refs.reflect_operands() {
            let (_, at) = fe.sm.offset_of(refs.get(id).range.lo).unwrap();
            let line = src[..at as usize].rsplit("^^").next().unwrap();
            names.push(format!("{line}{}", fe.sm.span_text(refs.get(id).range).unwrap()));
        }
        names
    })
    .unwrap();
    assert_eq!(marked, ["q::f", "q::S", "q::C", "q::C<q::S>::m", "q::n", "q::a", "q::S", "q::C"]);
}
