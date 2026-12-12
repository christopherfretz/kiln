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

/// The spelling is unchanged, or the callee comes from a macro whose other
/// uses the respelling would change: keep the refusal.
#[test]
fn an_unqualified_or_macro_spelled_adl_call_keeps_the_refusal() {
    parse(REPRO, |fe, _, _| {
        let s = session(fe);
        let r = call(fe, REPRO, "is_separator");
        let tu = NsRef::Real(fe.ast.tu);
        assert_eq!(respell_admissible(&s, r, 0, tu, false), Err(RequalReason::HiddenEntity));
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
