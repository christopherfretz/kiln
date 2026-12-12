//! Declarator-id entries measured when the parser finishes the name, not
//! when the declaration records it (spec/ast.md §18.2.1, WP-4973): a
//! long body, parameter list, attribute, trailing return type,
//! requires-clause, exception specification or template argument list
//! after an operator-function-id, literal-operator-id or
//! conversion-function-id leaves its entry exact, covering exactly the
//! written name.

use kiln_ast::written_refs::{REF_INEXACT, RefRole};
use kiln_source::Span;

use super::with_ast;

/// More tokens than the parser's recent-token window (32) holds.
const LONG: &str = "(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)";

const PRELUDE: &str = r#"#define OPMAC operator+=
#define OPKW operator
#define CONV(t) operator t
namespace detail {
struct Big { long v; };
struct Aw { bool await_ready(); void await_suspend(void *); void await_resume(); };
template<class T> struct Box { T t; };
Big operator+(const Big &, long);
Big operator-(const Big &, long);
Big operator+=(Big &, long);
Big operator*=(Big &, long);
Big operator/=(Big &, long);
bool operator==(const Big &, long) noexcept;
int operator<=>(const Big &, long);
long operator&(const Big &, long);
Aw operator co_await(const Big &);
Big operator""_x(unsigned long long);
Big operator""_y(unsigned long long);
template<class T> Big operator<<(const Big &, T) requires (sizeof(T) + @ > 0);
template<class T> Big operator^(const Big &, T);
template<class T> Big operator^(const Big &, T) { return Big{}; }
template<char...> Big operator""_t();
template<class T> T tf(T);
struct C {
  C(); ~C();
  operator int() const;
  operator const Big *() const;
  operator Box<int>() const;
  operator unsigned() const;
  int operator()(int) const;
  int operator()(short, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int) const;
  int operator[](int) const;
  int operator->*(int) const;
  C *operator->();
  static void *operator new[](decltype(sizeof 0));
  static void operator delete(void *);
  int f(int) const;
  template<class T> int mt(T) const;
};
struct F;
Big operator%(const Big &, F &);
}
"#;

/// `(definition, the name its entry covers)`; `@` in a definition is
/// `(1)` in its short form and [`LONG`] in its long one.
const CASES: &[(&str, &str)] = &[
    // Bodies.
    (
        "detail::Big detail::operator+(const Big &a, long b) { return Big{a.v + b + @}; }",
        "operator+",
    ),
    ("int detail::operator<=>(const Big &a, long b) { return int(a.v - b) + @; }", "operator<=>"),
    (
        "detail::Aw detail::operator co_await(const Big &) { long x = @; (void)x; return Aw{}; }",
        "operator co_await",
    ),
    (
        "detail::Big detail::operator\"\"_x(unsigned long long n) { return Big{long(n) + @}; }",
        "operator\"\"_x",
    ),
    (
        "detail::Big detail::operator\"\" _y(unsigned long long n) { return Big{long(n) + @}; }",
        "operator\"\" _y",
    ),
    ("int detail::C::operator()(int a) const { return a + @; }", "operator()"),
    ("int detail::C::operator[](int a) const { return a + @; }", "operator[]"),
    ("int detail::C::operator->*(int a) const { return a + @; }", "operator->*"),
    ("detail::C *detail::C::operator->() { long x = @; (void)x; return this; }", "operator->"),
    (
        "void *detail::C::operator new[](decltype(sizeof 0) n) { return ::operator new(n + @); }",
        "operator new[]",
    ),
    (
        "void detail::C::operator delete(void *p) { ::operator delete(p); long x = @; (void)x; }",
        "operator delete",
    ),
    ("detail::C::operator int() const { return @; }", "operator int"),
    (
        "detail::C::operator const Big *() const { long x = @; (void)x; return nullptr; }",
        "operator const Big *",
    ),
    ("detail::C::operator Box<int>() const { return {@}; }", "operator Box<int>"),
    // Other tails: parameters, exception specification, trailing
    // return type, requires-clause, attributes after the name.
    (
        "int detail::C::operator()(short a, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int) const { return a; }",
        "operator()",
    ),
    ("detail::Big detail::operator-(const Big &a, decltype(1L + @) b);", "operator-"),
    (
        "bool detail::operator==(const Big &a, long b) noexcept(@ > 0) { return a.v == b; }",
        "operator==",
    ),
    (
        "auto detail::operator&(const Big &a, long b) -> decltype(1L + @) { return a.v & b; }",
        "operator&",
    ),
    (
        "template<class T> detail::Big detail::operator<<(const Big &a, T) requires (sizeof(T) + @ > 0) { return a; }",
        "operator<<",
    ),
    (
        "detail::Big detail::operator% [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] (const Big &a, F &) { return Big{a.v + @}; }",
        "operator%",
    ),
    // Template arguments after the name.
    (
        "template<> detail::Big detail::operator^<decltype(1L + @)>(const Big &a, long) { return a; }",
        "operator^",
    ),
    (
        "template detail::Big detail::operator^<decltype(1u + @)>(const Big &, unsigned);",
        "operator^",
    ),
    (
        "template<> detail::Big detail::operator\"\"_t<'1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1', '1'>() { return Big{@}; }",
        "operator\"\"_t",
    ),
    // One-token names were exact already.
    ("template<> long detail::tf<long>(long a) { return a + @; }", "tf"),
    ("detail::C::C() { long x = @; (void)x; }", "C"),
    ("detail::C::~C() { long x = @; (void)x; }", "C"),
    ("int detail::C::f(int a) const { return a + @; }", "f"),
    ("template<class T> int detail::C::mt(T t) const { return int(t) + @; }", "mt"),
    // Comments, a line splice and macros in the name: the long form
    // gets the short form's entry.
    (
        "detail::Big detail:: /*c*/ operator /*c*/ -(const Big &a, long) { return Big{a.v + @}; }",
        "operator /*c*/ -",
    ),
    (
        "detail::Big detail::operator\\\n+(const Big &a, long) { return Big{a.v + @}; }",
        "operator\\\n+",
    ),
    (
        "detail::Big detail::operator /*c*/ /= /*c*/ (Big &a, long) { return Big{a.v + @}; }",
        "operator /*c*/ /=",
    ),
    (
        "int detail::C::operator /**/ ( /**/ )(int a) const { return a + @; }",
        "operator /**/ ( /**/ )",
    ),
    // The whole name in a macro body keeps the body's range.
    ("detail::Big detail::OPMAC(Big &a, long) { return Big{a.v + @}; }", "operator+="),
    // `operator` from a macro, the rest in the file: the invocation on.
    ("detail::Big detail::OPKW *=(Big &a, long) { return Big{a.v + @}; }", "OPKW *="),
    ("detail::C::CONV(unsigned)() const { return @; }", "CONV(unsigned)"),
    // Rooted spellings.
    (
        "detail::Big (::detail::operator+)(const detail::Big &a, long b) { return detail::Big{a.v + b + @}; }",
        "operator+",
    ),
    (
        "auto ::detail::operator+(const Big &a, long b) -> Big { return Big{a.v + b + @}; }",
        "operator+",
    ),
];

/// The declarator-id entries of `src` after byte `from`: role, the text
/// its range covers where it is spelled, and whether it is inexact.
fn declarator_rows(src: &str, from: usize) -> Vec<(RefRole, String, bool)> {
    let mut rows = Vec::new();
    with_ast(src, |ast, sm| {
        for (_, r) in ast.written_refs.iter() {
            if !matches!(r.role, RefRole::Redecl | RefRole::SpecTarget | RefRole::Elaborated) {
                continue;
            }
            let at = sm.offset_of(sm.expansion_loc(r.range.lo)).expect("a file location").1;
            if (at as usize) < from {
                continue;
            }
            let spelled = Span::new(sm.spelling_loc(r.range.lo), sm.spelling_loc(r.range.hi));
            let text = sm.span_text(spelled).expect("the entry's text").to_owned();
            rows.push((r.role, text, r.flags & REF_INEXACT != 0));
        }
    });
    rows
}

/// Each declarator-id's entry is exact and covers exactly its written
/// name, whatever follows it, and is the same with a short and a long
/// tail (WP-4973; before, a tail past the window left `operator` alone,
/// inexact).
#[test]
fn declarator_id_entries_do_not_depend_on_the_tail() {
    for &(def, name) in CASES {
        let rows = [("(1)", "short"), (LONG, "long")].map(|(tail, label)| {
            let prelude = PRELUDE.replace('@', tail);
            let src = format!("{prelude}{}\n", def.replace('@', tail));
            let rows = declarator_rows(&src, prelude.len());
            assert_eq!(rows.len(), 1, "{label}: one declarator-id entry for\n{def}\n{rows:?}");
            rows
        });
        let [short, long] = &rows;
        let (_, text, inexact) = &long[0];
        assert!(!inexact, "long tail left the entry inexact: {def}");
        assert_eq!(text, name, "{def}");
        assert_eq!(short, long, "{def}");
    }
}

/// Not even a tail of several hundred tokens moves the entry.
#[test]
fn declarator_id_entry_after_a_very_long_body() {
    let body = "x += 1; ".repeat(200);
    let prelude = PRELUDE.replace('@', "(1)");
    let src = format!(
        "{prelude}detail::C::operator const Big *() const {{ long x = 0; {body}(void)x; return nullptr; }}\n"
    );
    let rows = declarator_rows(&src, prelude.len());
    assert_eq!(rows, [(RefRole::Redecl, "operator const Big *".to_owned(), false)]);
}
