//! WP-5135: qualifying a non-dependent unqualified call whose selection
//! argument-dependent lookup took part in ([basic.lookup.argdep],
//! [over.match], [namespace.memdef]/3). Reduced from real code a
//! refactoring client respells. The qualified call suppresses
//! argument-dependent lookup, so it is certified when the qualified lookup
//! set holds the selected function and only candidates the unqualified call
//! also had: overload resolution over it then selects the same function.

use super::*;

const REPRO: &str = concat!(
    "namespace llvm { struct Style {}; bool is_separator(char, Style); }\n",
    "void f(llvm::Style s) { is_separator('/', s); }\n",
);

fn session<'s, 'a>(fe: &'s FrontEnd<'a, '_>) -> RequalSession<'s, 'a> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

/// The call row of the unqualified callee written at the last `callee(`.
fn call(fe: &FrontEnd<'_, '_>, src: &str, callee: &str) -> WrittenRefId {
    let at = src.rfind(&format!("{callee}(")).unwrap_or_else(|| panic!("no call to {callee}"));
    row(fe, at, RefRole::Expr)
}

/// Inserts a rooted qualifier naming `target` before the last call to
/// `callee` at compat 19 and 22, which must agree, and returns the
/// qualifier to write.
fn qualify(src: &str, callee: &str, target: &[&str]) -> Result<String, RequalReason> {
    let verdicts: Vec<_> = [19, 22]
        .into_iter()
        .map(|compat| {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", src);
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let s = session(fe);
                let r = call(fe, src, callee);
                let target = NsRef::Real(ns(fe.ast, target));
                requal_admissible(&s, r, target, true).map(|p| spell(fe.ast, &p, true))
            })
        })
        .collect();
    assert_eq!(verdicts[0], verdicts[1], "compat 19 and 22 disagree:\n{src}");
    verdicts.into_iter().next().unwrap()
}

/// `src` with the certified qualifier written before the last call to `callee`.
fn edited(src: &str, callee: &str, qualifier: &str) -> String {
    let at = src.rfind(&format!("{callee}(")).unwrap();
    format!("{}{qualifier}{}", &src[..at], &src[at..])
}

/// The edited unit compiles at compat 19 and 22, and its `static_assert`s
/// still hold: the qualified call selects the same function.
fn check_edited(src: &str, callee: &str, qualifier: &str) {
    let edited = edited(src, callee, qualifier);
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", &edited);
        parse_at_compat(&path, &edited, compat, |_, _, _| {});
    }
}

/// The repro: the selected `llvm::is_separator` is found only by
/// argument-dependent lookup, and qualified lookup in `llvm` finds the same
/// single function.
#[test]
fn qualifying_an_adl_selected_call_is_admitted() {
    let qualifier = qualify(REPRO, "is_separator", &["llvm"]);
    assert_eq!(qualifier.as_deref(), Ok("::llvm::"));
    check_edited(REPRO, "is_separator", "::llvm::");
    let unrooted = parse(REPRO, |fe, _, _| {
        let llvm = NsRef::Real(ns(fe.ast, &["llvm"]));
        let r = call(fe, REPRO, "is_separator");
        requal_admissible(&session(fe), r, llvm, false).map(|p| spell(fe.ast, &p, false))
    });
    assert_eq!(unrooted.as_deref(), Ok("llvm::"));
    check_edited(REPRO, "is_separator", "llvm::");
}

/// Unqualified spelling follows the call candidates. A macro-spelled
/// callee still has no single-site certificate.
#[test]
fn an_unqualified_adl_call_keeps_its_spelling_except_from_a_macro() {
    parse(REPRO, |fe, _, _| {
        let s = session(fe);
        let r = call(fe, REPRO, "is_separator");
        let tu = NsRef::Real(fe.ast.tu);
        // WP-5162: nothing is edited, so the call keeps its candidates.
        assert_eq!(respell_admissible(&s, r, 0, tu, false), Ok(vec![]));
    });
    let src = concat!(
        "namespace llvm { struct Style {}; bool is_separator(char, Style); }\n",
        "#define SEP is_separator\n",
        "void f(llvm::Style s) { SEP('/', s); }\n",
    );
    parse(src, |fe, _, _| {
        let s = session(fe);
        let r = fe
            .ast
            .written_refs
            .iter()
            .find(|(_, r)| r.role == RefRole::Expr && !r.range.lo.is_file())
            .map(|(id, _)| id)
            .expect("the macro-spelled call");
        let llvm = NsRef::Real(ns(fe.ast, &["llvm"]));
        assert!(requal_admissible(&s, r, llvm, true).is_err());
        let tu = NsRef::Real(fe.ast.tu);
        assert_eq!(respell_admissible(&s, r, 0, tu, false), Err(RequalReason::HiddenEntity));
    });
}

/// Under a namespace rename, the respelling names the image of the
/// selected function's namespace.
#[test]
fn an_adl_selected_call_qualifies_into_the_renamed_namespace() {
    let proposal = parse(REPRO, |fe, _, _| {
        let llvm = ns(fe.ast, &["llvm"]);
        let target = [fe.ast.symbols().intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(llvm, &target)], ..NsCounterfactual::NONE };
        let s = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let r = call(fe, REPRO, "is_separator");
        let path = requal_admissible(&s, r, NsRef::Real(llvm), true).unwrap();
        spell(fe.ast, &path, true)
    });
    assert_eq!(proposal, "::mason::");
    let renamed = REPRO.replace("namespace llvm", "namespace mason").replace("llvm::", "mason::");
    check_edited(&renamed, "is_separator", &proposal);
}

/// A hidden friend ([namespace.memdef]/3) is found only by
/// argument-dependent lookup; qualified lookup cannot see it.
#[test]
fn a_hidden_friend_selection_is_refused() {
    let src = concat!(
        "namespace llvm { struct Style {\n",
        "  friend constexpr int is_separator(char, Style) { return 1; } }; }\n",
        "constexpr int f(llvm::Style s) { return is_separator('/', s); }\n",
        "static_assert(f({}) == 1);\n",
    );
    assert_eq!(qualify(src, "is_separator", &["llvm"]), Err(RequalReason::HiddenEntity));
    assert_rejected(&edited(src, "is_separator", "::llvm::"));
}

/// A hidden friend that lost: dropping it leaves the selected namespace
/// member the best viable function.
#[test]
fn a_losing_hidden_friend_does_not_block_the_qualification() {
    let src = concat!(
        "namespace llvm { struct Style {\n",
        "  friend constexpr int g(Style, long) { return 2; } };\n",
        "  constexpr int g(Style, int) { return 1; } }\n",
        "constexpr int f(llvm::Style s) { return g(s, 0); }\n",
        "static_assert(f({}) == 1);\n",
    );
    assert_eq!(qualify(src, "g", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(src, "g", "::llvm::");
}

/// Two associated namespaces, each with a viable overload.
const TWO_NAMESPACES: &str = concat!(
    "namespace a { struct A {}; }\n",
    "namespace b { struct B {}; }\n",
    "namespace a { constexpr int f(A, b::B, int) { return 1; } }\n",
    "namespace b { constexpr int f(a::A, B, long) { return 2; } }\n",
    "constexpr int call(a::A x, b::B y) { return f(x, y, 0); }\n",
    "static_assert(call({}, {}) == 1);\n",
);

/// The qualified set `{a::f}` drops the viable `b::f` and still selects
/// `a::f`.
#[test]
fn two_associated_namespaces_admit_when_the_qualified_set_keeps_the_winner() {
    assert_eq!(qualify(TWO_NAMESPACES, "f", &["a"]).as_deref(), Ok("::a::"));
    check_edited(TWO_NAMESPACES, "f", "::a::");
}

/// The qualified set `{b::f}` would select `b::f`.
#[test]
fn two_associated_namespaces_refuse_when_the_qualified_set_picks_another() {
    assert_eq!(qualify(TWO_NAMESPACES, "f", &["b"]), Err(RequalReason::QualifierUnstable));
    assert_rejected(&edited(TWO_NAMESPACES, "f", "::b::"));
}

/// A non-dependent call that ordinary lookup resolved while
/// argument-dependent lookup added a viable losing candidate.
#[test]
fn a_losing_adl_candidate_does_not_block_qualifying_the_ordinary_winner() {
    let src = concat!(
        "namespace assoc { struct Arg {}; constexpr long f(Arg, long) { return 2; } }\n",
        "constexpr int f(assoc::Arg, int) { return 1; }\n",
        "constexpr int original() { return f(assoc::Arg{}, 0); }\n",
        "static_assert(original() == 1);\n",
    );
    assert_eq!(qualify(src, "f", &[]).as_deref(), Ok("::"));
    check_edited(src, "f", "::");
    assert_eq!(qualify(src, "f", &["assoc"]), Err(RequalReason::QualifierUnstable));
}

/// An operator expression keeps its refusal, and so does an unqualified
/// operator-function-id written as a call.
#[test]
fn operator_calls_keep_the_refusal() {
    let src = concat!(
        "namespace llvm { struct V {}; constexpr int operator+(V, V) { return 1; } }\n",
        "constexpr int f(llvm::V a, llvm::V b) { return a + b; }\n",
        "constexpr int g(llvm::V a, llvm::V b) { return operator+(a, b); }\n",
    );
    parse(src, |fe, _, _| {
        let s = session(fe);
        let llvm = NsRef::Real(ns(fe.ast, &["llvm"]));
        let plus = row(fe, src.find("a + b").unwrap() + 2, RefRole::Operator);
        assert!(requal_admissible(&s, plus, llvm, true).is_err());
        let named = call(fe, src, "operator+");
        assert!(requal_admissible(&s, named, llvm, true).is_err());
    });
}

/// A using-declaration brings the function into the call's scope:
/// ordinary lookup and argument-dependent lookup both find it.
#[test]
fn a_using_declaration_in_the_calling_scope_admits_either_namespace() {
    let src = concat!(
        "namespace llvm { struct Style {}; constexpr int is_separator(char, Style) { return 1; } }\n",
        "namespace app { using llvm::is_separator;\n",
        "  constexpr int f(llvm::Style s) { return is_separator('/', s); } }\n",
        "static_assert(app::f({}) == 1);\n",
    );
    assert_eq!(qualify(src, "is_separator", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(src, "is_separator", "::llvm::");
    assert_eq!(qualify(src, "is_separator", &["app"]).as_deref(), Ok("::app::"));
    check_edited(src, "is_separator", "::app::");
}

/// A function template found by argument-dependent lookup.
#[test]
fn an_adl_selected_function_template_is_admitted() {
    let src = concat!(
        "namespace llvm { struct Style {};\n",
        "  template<class C> constexpr int is_separator(C, Style) { return 1; } }\n",
        "constexpr int f(llvm::Style s) { return is_separator('/', s); }\n",
        "static_assert(f({}) == 1);\n",
    );
    assert_eq!(qualify(src, "is_separator", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(src, "is_separator", "::llvm::");
}

/// Qualifying through a namespace whose using-directives reach templates
/// argument-dependent lookup never saw: a more specialized one would win
/// partial ordering ([temp.func.order]), so deduction over the qualified
/// set differs. With only the selected template's namespace nominated, the
/// qualified set is the same.
#[test]
fn a_qualifier_whose_directives_add_a_better_template_is_refused() {
    let src = concat!(
        "namespace impl { struct S {}; template<class T> constexpr int g(T, S) { return 1; } }\n",
        "namespace other { template<class T> constexpr int g(T *, impl::S) { return 2; } }\n",
        "namespace facade { using namespace impl; using namespace other; }\n",
        "namespace same { using namespace impl; }\n",
        "constexpr int h(impl::S s) { int *p = nullptr; return g(p, s); }\n",
        "static_assert(h({}) == 1);\n",
    );
    assert_eq!(qualify(src, "g", &["facade"]), Err(RequalReason::QualifierUnstable));
    assert_rejected(&edited(src, "g", "::facade::"));
    assert_eq!(qualify(src, "g", &["same"]).as_deref(), Ok("::same::"));
    check_edited(src, "g", "::same::");
    assert_eq!(qualify(src, "g", &["impl"]).as_deref(), Ok("::impl::"));
}

/// The selected function in an inline namespace, an explicit template
/// argument list, and an overload declared after the call (invisible at it
/// to both lookups; spelled `is_separator (` so the test helpers find the
/// call as the last `is_separator(`).
#[test]
fn inline_namespaces_template_ids_and_later_overloads_are_admitted() {
    let inline = concat!(
        "namespace llvm { inline namespace v1 { struct Style {};\n",
        "  constexpr int is_separator(char, Style) { return 1; } } }\n",
        "constexpr int f(llvm::Style s) { return is_separator('/', s); }\n",
        "static_assert(f({}) == 1);\n",
    );
    assert_eq!(qualify(inline, "is_separator", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(inline, "is_separator", "::llvm::");
    let template_id = concat!(
        "namespace llvm { struct T {}; template<int I> constexpr int get(T) { return I; } }\n",
        "constexpr int f(llvm::T t) { return get<3>(t); }\n",
        "static_assert(f({}) == 3);\n",
    );
    assert_eq!(qualify(template_id, "get<3>", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(template_id, "get<3>", "::llvm::");
    let later = concat!(
        "namespace llvm { struct Style {}; constexpr int is_separator(long, Style) { return 1; } }\n",
        "constexpr int f(llvm::Style s) { return is_separator('/', s); }\n",
        "namespace llvm { constexpr int is_separator (char, Style) { return 2; } }\n",
        "static_assert(f({}) == 1);\n",
    );
    assert_eq!(qualify(later, "is_separator", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(later, "is_separator", "::llvm::");
}

/// Round 2 (review F1): a function with C language linkage declared in two
/// namespaces, each with its own default argument ([dcl.fct.default]/4,
/// [over.match.best]/4, [dcl.link]/7). The call in `g` finds only `a`'s
/// declaration by argument-dependent lookup and uses the default 1.
const C_LINKAGE_ADL: &str = concat!(
    "namespace a { struct A {}; extern \"C\" constexpr int kf(A, int v = 1) { return v; } }\n",
    "namespace b { extern \"C\" constexpr int kf(a::A, int v = 2); }\n",
    "namespace c { using b::kf; }\n",
    "namespace d { using a::kf; }\n",
    "constexpr int g(a::A v) { return kf(v); }\n",
    "static_assert(g({}) == 1);\n",
);

/// `::b::kf(v)` and `::c::kf(v)` (a using-declaration of `b`'s declaration,
/// [dcl.fct.default]/9) would use the default 2: refused. `::a::kf(v)` and
/// `::d::kf(v)` reach `a`'s declaration and keep the default 1: admitted.
#[test]
fn a_c_linkage_redeclaration_with_another_default_argument_is_refused() {
    for target in ["b", "c"] {
        assert_eq!(
            qualify(C_LINKAGE_ADL, "kf", &[target]),
            Err(RequalReason::QualifierUnstable),
            "{target}"
        );
        assert_rejected(&edited(C_LINKAGE_ADL, "kf", &format!("::{target}::")));
    }
    for target in ["a", "d"] {
        let spelling = format!("::{target}::");
        assert_eq!(qualify(C_LINKAGE_ADL, "kf", &[target]).as_deref(), Ok(spelling.as_str()));
        check_edited(C_LINKAGE_ADL, "kf", &spelling);
    }
}

/// The same declarations where the call passes every argument: the rule
/// does not depend on the argument count, so `::b::` is still refused
/// (stricter than needed: no default argument is used), and `::a::` is
/// admitted.
#[test]
fn a_c_linkage_redeclaration_is_refused_even_without_a_default_argument() {
    let src = C_LINKAGE_ADL.replace("return kf(v);", "return kf(v, 1);");
    assert_eq!(qualify(&src, "kf", &["b"]), Err(RequalReason::QualifierUnstable));
    assert_eq!(qualify(&src, "kf", &["a"]).as_deref(), Ok("::a::"));
    check_edited(&src, "kf", "::a::");
}

/// Round 2 (review F3): the same hole on the ordinary, non-ADL path. The
/// unqualified call in `a` finds `a`'s declaration by ordinary lookup; the
/// found sets of `kf` and `::b::kf` hold the same entity, but `b`'s
/// declaration has another default argument ([dcl.fct.default]/4).
#[test]
fn an_ordinary_call_keeps_the_scope_of_its_default_arguments() {
    let src = concat!(
        "namespace a { extern \"C\" constexpr int kf(int, int v = 1) { return v; } }\n",
        "namespace b { extern \"C\" constexpr int kf(int, int v = 2); }\n",
        "namespace a { constexpr int g() { return kf(0); } }\n",
        "static_assert(a::g() == 1);\n",
    );
    assert_eq!(qualify(src, "kf", &["b"]), Err(RequalReason::QualifierUnstable));
    assert_rejected(&edited(src, "kf", "::b::"));
    assert_eq!(qualify(src, "kf", &["a"]).as_deref(), Ok("::a::"));
    check_edited(src, "kf", "::a::");
    // An existing qualifier respelled into the other namespace is refused too.
    let qualified = src.replace("return kf(0);", "return a::kf(0);");
    parse(&qualified, |fe, _, _| {
        let s = session(fe);
        let r = call(fe, &qualified, "kf");
        let b = NsRef::Real(ns(fe.ast, &["b"]));
        assert_eq!(respell_admissible(&s, r, 1, b, true), Err(RequalReason::QualifierUnstable));
    });
}

/// Calls inside a template ([temp.res], [temp.dep]). A call with a
/// dependent argument is looked up again at instantiation: refused as
/// dependent. A non-dependent call is bound at the definition
/// ([temp.res.general]/6), so a better overload declared after the template
/// is in neither lookup and the qualification is admitted.
#[test]
fn calls_inside_templates() {
    let dependent = concat!(
        "namespace llvm { struct Style {}; constexpr int sep(char, Style) { return 1; } }\n",
        "template<class T> constexpr int t(T s) { return sep('/', s); }\n",
        "static_assert(t(llvm::Style{}) == 1);\n",
    );
    assert_eq!(qualify(dependent, "sep", &["llvm"]), Err(RequalReason::DependentName));
    let bound = concat!(
        "namespace llvm { struct Style {}; constexpr int sep(long, Style) { return 1; } }\n",
        "template<class T> constexpr int t(T) { return sep('/', llvm::Style{}); }\n",
        "namespace llvm { constexpr int sep (char, Style) { return 2; } }\n",
        "static_assert(t(0) == 1);\n",
    );
    assert_eq!(qualify(bound, "sep", &["llvm"]).as_deref(), Ok("::llvm::"));
    check_edited(bound, "sep", "::llvm::");
}

/// Constraints ([temp.constr.order], [over.match.best]/2.6): the
/// constrained template declared after `facade`'s using-declaration wins.
/// `facade::g` sees only the unconstrained one, so it is refused; `a::g`
/// sees both and is admitted.
#[test]
fn a_more_constrained_template_outside_the_qualified_set_is_refused() {
    let src = concat!(
        "namespace a { struct A {}; template<class T> constexpr int g(T, A) { return 1; } }\n",
        "namespace facade { using a::g; }\n",
        "namespace a { template<class T> requires true constexpr int g(T, A) { return 2; } }\n",
        "constexpr int h(a::A x) { return g(0, x); }\n",
        "static_assert(h({}) == 2);\n",
    );
    assert_eq!(qualify(src, "g", &["facade"]), Err(RequalReason::QualifierUnstable));
    assert_rejected(&edited(src, "g", "::facade::"));
    assert_eq!(qualify(src, "g", &["a"]).as_deref(), Ok("::a::"));
    check_edited(src, "g", "::a::");
}

/// Round 3 (review F4): qualified lookup in `c` searches the namespaces its
/// using-directives nominate ([namespace.qual]/2) and so reaches both
/// declarations of `kf`, whose default arguments differ; a call using one
/// is ill-formed ([over.match.best]/4; g++ rejects the edit, clang accepts
/// it). The found set keeps one declaration per entity (here `a`'s, the
/// latest), so the check walks the lookup itself. Ordinary path.
const TWO_DIRECTIVES: &str = concat!(
    "namespace b { extern \"C\" int kf(int, int v = 2); }\n",
    "namespace a { extern \"C\" int kf(int, int v = 1) { return v; } }\n",
    "namespace c { using namespace b; using namespace a; }\n",
    "namespace a { int g() { return kf(0); } }\n",
    "int main() { return a::g(); }\n",
);

#[test]
fn two_using_directives_reaching_both_declarations_are_refused() {
    assert_eq!(qualify(TWO_DIRECTIVES, "kf", &["c"]), Err(RequalReason::QualifierUnstable));
    assert_eq!(qualify(TWO_DIRECTIVES, "kf", &["a"]).as_deref(), Ok("::a::"));
    // The control: the directives in the other order and `b`'s
    // declaration the latest. The found entry is `b`'s: refused as before.
    let control = concat!(
        "namespace a { extern \"C\" int kf(int, int v = 1) { return v; } }\n",
        "namespace b { extern \"C\" int kf(int, int v = 2); }\n",
        "namespace c { using namespace a; using namespace b; }\n",
        "namespace a { int g() { return kf(0); } }\n",
        "int main() { return a::g(); }\n",
    );
    assert_eq!(qualify(control, "kf", &["c"]), Err(RequalReason::QualifierUnstable));
    // One directive reaches `a`'s declarations only: admitted.
    let src = TWO_DIRECTIVES.replace(
        "namespace c { using namespace b; using namespace a; }",
        "namespace c { using namespace a; }",
    );
    assert_eq!(qualify(&src, "kf", &["c"]).as_deref(), Ok("::c::"));
    check_edited(&src, "kf", "::c::");
}

/// F4 on the argument-dependent path: the same two directives.
#[test]
fn two_using_directives_refuse_an_adl_selected_call() {
    let src = concat!(
        "namespace a { struct A {}; }\n",
        "namespace b { extern \"C\" int kf(a::A, int v = 2); }\n",
        "namespace a { extern \"C\" int kf(A, int v = 1) { return v; } }\n",
        "namespace c { using namespace b; using namespace a; }\n",
        "int g() { return kf(a::A{}); }\n",
    );
    assert_eq!(qualify(src, "kf", &["c"]), Err(RequalReason::QualifierUnstable));
    assert_eq!(qualify(src, "kf", &["a"]).as_deref(), Ok("::a::"));
    let control = concat!(
        "namespace a { struct A {}; extern \"C\" int kf(A, int v = 1) { return v; } }\n",
        "namespace b { extern \"C\" int kf(a::A, int v = 2); }\n",
        "namespace c { using namespace a; using namespace b; }\n",
        "int g() { return kf(a::A{}); }\n",
    );
    assert_eq!(qualify(control, "kf", &["c"]), Err(RequalReason::QualifierUnstable));
    // A using-declaration of `a`'s declaration in `c` stops the walk before
    // `b` ([namespace.qual]/2): admitted.
    let stopped = src.replace(
        "namespace c { using namespace b; using namespace a; }",
        "namespace c { using a::kf; using namespace b; }",
    );
    assert_eq!(qualify(&stopped, "kf", &["c"]).as_deref(), Ok("::c::"));
    check_edited(&stopped, "kf", "::c::");
}

/// F4 through an inline namespace ([namespace.def.general]/7): qualified
/// lookup in `a` searches `a` and its inline namespace `v`, reaching both
/// declarations. The call in `v` found `v`'s.
#[test]
fn a_namespace_and_its_inline_namespace_reaching_both_declarations_are_refused() {
    let src = concat!(
        "namespace a { extern \"C\" int kf(int, int v = 1);\n",
        "  inline namespace v { extern \"C\" int kf(int, int v = 2) { return v; }\n",
        "    int g() { return kf(0); } } }\n",
        "int main() { return a::g(); }\n",
    );
    assert_eq!(qualify(src, "kf", &["a"]), Err(RequalReason::QualifierUnstable));
    // The control: `a`'s declaration is the latest.
    let control = concat!(
        "namespace a { inline namespace v { extern \"C\" int kf(int, int v = 2); }\n",
        "  extern \"C\" int kf(int, int v = 1) { return v; }\n",
        "  inline namespace v { int g() { return kf(0); } } }\n",
        "int main() { return a::g(); }\n",
    );
    assert_eq!(qualify(control, "kf", &["a"]), Err(RequalReason::QualifierUnstable));
}

/// Round 3 (review F5): a block-scope redeclaration has its own default
/// arguments ([dcl.fct.default]/4), in a function body, a lambda body or a
/// function template body alike. The call found it; `::a::kf(0)` would pass
/// `a`'s default.
#[test]
fn block_scope_redeclarations_keep_their_default_arguments() {
    for body in [
        "  int g() { int kf(int, int v = 5); return kf(0); } }\nint main() { return a::g(); }\n",
        "  inline auto l = [] { int kf(int, int v = 5); return kf(0); }; }\nint main() { return a::l(); }\n",
        "  template<class T> int t() { int kf(int, int v = 5); return kf(0); } }\nint main() { return a::t<int>(); }\n",
    ] {
        let src = format!("namespace a {{ int kf(int, int v = 1) {{ return v; }}\n{body}");
        assert_eq!(qualify(&src, "kf", &["a"]), Err(RequalReason::QualifierUnstable), "{src}");
    }
}
