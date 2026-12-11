//! Names recorded after something parsed past them keep the entry they
//! had when the parser finished them (spec/ast.md §18.2.1, WP-4973): an
//! operator- or literal-operator template-id in an expression is
//! recorded once its template argument list is parsed, a
//! using-declarator once its attributes are, a `delete[]` once its
//! operand is, and an operator once its right operand is. A long tail
//! leaves each entry exact, covering exactly the written name.

use kiln_ast::written_refs::{REF_INEXACT, RefRole};
use kiln_source::Span;

use super::with_ast;

/// More tokens than the parser's recent-token window (32) holds.
const LONG: &str = "(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)";

const PRELUDE: &str = r#"#define OPX operator^
namespace d {
struct Big { long v; };
template<class T> Big operator^(const Big &, T) { return {}; }
template<char...> Big operator""_t() { return {}; }
struct S {
  template<class T> int operator()(T) const { return 0; }
  template<class T> int call(T) const;
};
struct B { int operator/(int) const; };
struct A { static void operator delete[](void *); };
struct V { int operator[](long) const; };
struct W { int operator->*(long) const; };
}
"#;

/// `(source, the text the entry starts at, its role, its text)`. In the
/// source, `@` is an expression, `$` a GNU attribute list and `%` a
/// template argument list of characters, each short or past the window.
const CASES: &[(&str, &str, RefRole, &str)] = &[
    (
        "void e1() { d::Big a{}; (void)d::operator^<decltype(1L+@)>(a, 1L); }",
        "operator^",
        RefRole::Expr,
        "operator^",
    ),
    ("void e2() { (void)d::operator\"\"_t<%>(); }", "operator", RefRole::Expr, "operator\"\"_t"),
    (
        "void e3(d::S s) { (void)s.operator()<decltype(1L+@)>(1L); }",
        "operator",
        RefRole::Member,
        "operator()",
    ),
    (
        "void e4(d::S *p) { (void)p->template operator()<decltype(1L+@)>(1L); }",
        "operator",
        RefRole::Template,
        "operator()",
    ),
    (
        "void e5() { auto p = &d::operator^<decltype(1L+@)>; (void)p; }",
        "operator",
        RefRole::Expr,
        "operator^",
    ),
    (
        "void e6() { d::Big a{}; (void)::d::operator^<decltype(1L+@)>(a, 1L); }",
        "operator",
        RefRole::Expr,
        "operator^",
    ),
    (
        "void e7() { auto f = [](auto x) { return x; }; (void)f.template operator()<decltype(1L+@)>(1L); }",
        "operator",
        RefRole::Template,
        "operator()",
    ),
    (
        "template<class T> int d::S::call(T t) const { return operator()<decltype(1L+@)>(t); }",
        "operator()<",
        RefRole::Expr,
        "operator()",
    ),
    (
        "void e9() { d::Big a{}; (void)d:: /*c*/ operator /*c*/ ^ /*c*/ <decltype(1L+@)>(a, 1L); }",
        "operator",
        RefRole::Expr,
        "operator /*c*/ ^",
    ),
    (
        "void e10() { d::Big a{}; (void)d::OPX<decltype(1L+@)>(a, 1L); }",
        "OPX",
        RefRole::Expr,
        "operator^",
    ),
    (
        "struct U1 : d::B { using d::B::operator/ __attribute__(($)); };",
        "operator",
        RefRole::UsingDecl,
        "operator/",
    ),
    (
        "template<class T> struct U3 : T { using T::operator/ __attribute__(($)); };",
        "operator",
        RefRole::UsingDecl,
        "operator/",
    ),
    ("void e14(d::A *p) { delete[] (@ ? p : p); }", "delete", RefRole::Operator, "delete[]"),
    (
        "void e15(d::A *p) { delete /*c*/ [ ] (@ ? p : p); }",
        "delete",
        RefRole::Operator,
        "delete /*c*/ [ ]",
    ),
    ("void e16(d::A *p) { ::delete[] (@ ? p : p); }", "delete", RefRole::Operator, "delete[]"),
    (
        "template<class T, class M> auto e17(T &t, M m) { return t .* (@ ? m : m); }",
        ".*",
        RefRole::Operator,
        ".*",
    ),
    ("void e18(d::V v) { (void)v<:@:>; }", "<:", RefRole::Operator, "<:"),
    ("void e19(d::W w) { (void)(w->*@); }", "->*", RefRole::Operator, "->*"),
];

/// The entries of `src` whose range starts (where expanded) at byte
/// `at`: role, the text the range covers where it is spelled, and
/// whether it is inexact.
fn rows_at(src: &str, at: usize) -> Vec<(RefRole, String, bool)> {
    let mut rows = Vec::new();
    with_ast(src, |ast, sm| {
        for (_, r) in ast.written_refs.iter() {
            let lo = sm.offset_of(sm.expansion_loc(r.range.lo)).expect("a file location").1;
            if lo as usize != at {
                continue;
            }
            let spelled = Span::new(sm.spelling_loc(r.range.lo), sm.spelling_loc(r.range.hi));
            let text = sm.span_text(spelled).expect("the entry's text").to_owned();
            rows.push((r.role, text, r.flags & REF_INEXACT != 0));
        }
    });
    rows
}

fn expand(case: &str, long: bool) -> String {
    let (expr, attrs, chars) = if long {
        (LONG.to_owned(), format!("{}unused", "unused, ".repeat(26)), ["'1'"; 20].join(","))
    } else {
        ("(1)".to_owned(), "unused".to_owned(), "'1'".to_owned())
    };
    case.replace('@', &expr).replace('$', &attrs).replace('%', &chars)
}

/// Each name's entry is exact and covers exactly its written name,
/// whatever follows it, and is the same with a short and a long tail
/// (WP-4973; before, a tail past the window left `operator` or `delete`
/// alone, or `.*` and `<:` measured as one character, inexact).
#[test]
fn entries_recorded_after_a_tail_do_not_depend_on_it() {
    for &(case, anchor, role, name) in CASES {
        let rows = [false, true].map(|long| {
            let body = expand(case, long);
            let src = format!("{PRELUDE}{body}\n");
            let at = PRELUDE.len() + body.find(anchor).expect("the anchor");
            rows_at(&src, at)
        });
        let [short, long] = &rows;
        assert_eq!(long, &[(role, name.to_owned(), false)], "{case}");
        assert_eq!(short, long, "{case}");
    }
}
