//! WP-4973: an out-of-line operator-function-id, literal-operator-id or
//! conversion-function-id definition whose parameters and body run past
//! the parser's recent-token window keeps an exact written-reference
//! entry (spec/ast.md §18.2.1), so requalification certifies it exactly
//! as it does the same definition with a short body. Before, the entry
//! covered `operator` alone, inexact, and every form refused with
//! `NoEvidence`.

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{REF_INEXACT, RefRole};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
};
use kiln_source::Span;

use super::{Scratch, ns, parse_at_compat, row, spell};

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

/// More tokens than the parser's recent-token window (32) holds.
const LONG: &str = " + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)";

/// The tooling client's repro (the first definition, its body verbatim:
/// with its parameters already past the window) and more names of each
/// kind. `@` is empty in the short form and [`LONG`] in the long one.
const SOURCE: &str = r#"namespace legacy { int dep_anchor(); namespace detail {
struct Big { long v; };
template<class T> struct Box { T t; };
Big operator+(const Big &a, long b);
Big operator-(const Big &a, long b);
bool operator==(const Big &a, const Big &b);
int operator<=>(const Big &a, int b);
Big operator""_x(unsigned long long n);
Big operator"" _y(unsigned long long n);
struct C {
  operator int() const;
  operator const Big *() const;
  operator Box<int>() const;
  int operator()(int) const;
  int operator[](int) const;
  int operator->*(int) const;
  static void *operator new[](decltype(sizeof 0));
  static void operator delete(void *);
};
} }
using namespace legacy; using namespace detail;
Big detail::operator+(const Big &a, long b) { long x = a.v; x += 1; x += 1; return Big{x + b @}; }
Big detail::operator-(const Big &a, long b) { return Big{a.v - b @}; }
bool detail::operator==(const Big &a, const Big &b) { return a.v == b.v @; }
int detail::operator<=>(const Big &a, int b) { return int(a.v - b @); }
Big detail::operator""_x(unsigned long long n) { return Big{long(n) @}; }
Big detail::operator"" _y(unsigned long long n) { return Big{long(n) @}; }
detail::C::operator int() const { return 0 @; }
detail::C::operator const Big *() const { long x = 0 @; (void)x; return nullptr; }
detail::C::operator Box<int>() const { return {0 @}; }
int detail::C::operator()(int a) const { return a @; }
int detail::C::operator[](int a) const { return a @; }
int detail::C::operator->*(int a) const { return a @; }
void *detail::C::operator new[](decltype(sizeof 0) n) { return ::operator new(n @); }
void detail::C::operator delete(void *p) { ::operator delete(p); long x = 0 @; (void)x; }
int main() { return (Big{1} + 2L).v == 3 ? 0 : 1; }
"#;

/// `(written declarator-id, namespace member or class member)`.
const DEFINITIONS: [(&str, bool); 14] = [
    ("detail::operator+", false),
    ("detail::operator-", false),
    ("detail::operator==", false),
    ("detail::operator<=>", false),
    ("detail::operator\"\"_x", false),
    ("detail::operator\"\" _y", false),
    ("detail::C::operator int", true),
    ("detail::C::operator const Big *", true),
    ("detail::C::operator Box<int>", true),
    ("detail::C::operator()", true),
    ("detail::C::operator[]", true),
    ("detail::C::operator->*", true),
    ("detail::C::operator new[]", true),
    ("detail::C::operator delete", true),
];

fn text(fe: &FrontEnd<'_, '_>, src: &str, span: Span) -> String {
    let off = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    src[off(span.lo)..off(span.hi)].to_owned()
}

/// One form's verdict, with its spans as the text they cover so a short
/// and a long unit compare.
fn verdict(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    result: Result<MemberDeclaratorEdit, RequalReason>,
) -> Result<(String, String, Option<String>), RequalReason> {
    result.map(|edit| {
        let prefix = spell(fe.ast, &edit.namespace_prefix, false);
        let id = text(fe, src, edit.declarator_id);
        let returning = edit.trailing_return.map(|(span, _)| text(fe, src, span));
        (prefix, id, returning)
    })
}

type Verdicts = Vec<(
    Result<String, RequalReason>,
    Vec<Result<(String, String, Option<String>), RequalReason>>,
)>;

/// Every definition's entry text and exactness, and its verdicts: the
/// plain respelling and each declarator form, all replacing `detail`
/// with `legacy::detail`.
fn verdicts(scratch: &Scratch, label: &str, compat: u8, tail: &str) -> Verdicts {
    let src = SOURCE.replace('@', tail);
    let file = scratch.write(&format!("wp4973-{label}-{compat}.cpp"), &src);
    parse_at_compat(&file, &src, compat, |fe, _, _| {
        let ast = fe.ast;
        let target = NsRef::Real(ns(ast, &["legacy", "detail"]));
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        DEFINITIONS
            .iter()
            .map(|&(written, member)| {
                let at = src.rfind(written).unwrap();
                let name = at + written.find("operator").unwrap();
                let id = row(fe, name, RefRole::Redecl);
                let r = ast.written_refs.get(id);
                assert_eq!(r.flags & REF_INEXACT, 0, "{label} c{compat} {written}");
                assert_eq!(text(fe, &src, r.range), written[written.find("operator").unwrap()..]);
                let plain = respell_admissible(&session, id, 1, target, false)
                    .map(|path| spell(ast, &path, false));
                let forms = FORMS
                    .iter()
                    .map(|&form| {
                        let result = if member {
                            respell_member_declarator_admissible(&session, id, 1, target, form)
                        } else {
                            respell_namespace_declarator_admissible(&session, id, 1, target, form)
                        };
                        verdict(fe, &src, result)
                    })
                    .collect();
                (plain, forms)
            })
            .collect()
    })
}

/// The repro and every operator kind certify with a long body exactly as
/// with a short one: the plain respelling and the unrooted form to
/// `legacy::detail::`, over the whole written declarator-id; the rooted
/// forms reach the same verdict either way.
#[test]
fn long_bodies_certify_as_short_ones() {
    // [over.oper], [over.literal], [class.conv.fct], [dcl.meaning.general].
    let scratch = Scratch::new();
    for compat in [19, 22] {
        let short = verdicts(&scratch, "short", compat, "");
        let long = verdicts(&scratch, "long", compat, LONG);
        for (((written, _), short), long) in DEFINITIONS.iter().zip(&short).zip(&long) {
            assert_eq!(short, long, "c{compat} {written}");
            let (plain, forms) = long;
            assert_eq!(plain.as_deref(), Ok("legacy::detail::"), "c{compat} {written}");
            let unrooted = forms[0].as_ref().unwrap_or_else(|r| panic!("{written}: {r:?}"));
            assert_eq!(unrooted.0, "legacy::detail::", "c{compat} {written}");
            assert_eq!(unrooted.1, *written, "c{compat} {written}");
            for form in forms {
                assert_ne!(form.as_ref().err(), Some(&RequalReason::NoEvidence), "{written}");
            }
        }
    }
}

/// Names recorded after a template argument list, attributes or an
/// operand (spec/ast.md §18.2.1): `@` is an expression, `$` a GNU
/// attribute list and `%` a template argument list of characters, short
/// or past the window.
const EXPR_SOURCE: &str = r#"namespace legacy { int dep_anchor(); namespace detail {
struct Big { long v; };
template<class T> Big operator^(const Big &, T) { return {}; }
template<char...> Big operator""_t() { return {}; }
struct B { int operator/(int) const; };
} }
using namespace legacy; using namespace detail;
struct D : detail::B { using detail::B::operator/ __attribute__(($)); };
int main() {
  Big a{};
  (void)detail::operator^<decltype(1L + @)>(a, 1L);
  (void)detail::operator""_t<%>();
  auto p = &detail::operator^<decltype(2L + @)>; (void)p;
  return 0;
}
"#;

/// `(where the qualified name is written, its role, the entry's text)`.
const EXPR_NAMES: [(&str, RefRole, &str); 4] = [
    ("detail::B::operator/", RefRole::UsingDecl, "operator/"),
    ("detail::operator^<decltype(1L", RefRole::Expr, "operator^"),
    ("detail::operator\"\"_t", RefRole::Expr, "operator\"\"_t"),
    ("detail::operator^<decltype(2L", RefRole::Expr, "operator^"),
];

fn expr_source(long: bool) -> String {
    let (expr, attrs, chars) = if long {
        (LONG[3..].to_owned(), format!("{}unused", "unused, ".repeat(26)), ["'1'"; 20].join(","))
    } else {
        ("(1)".to_owned(), "unused".to_owned(), "'1'".to_owned())
    };
    EXPR_SOURCE.replace('@', &expr).replace('$', &attrs).replace('%', &chars)
}

/// Every name's entry text and exactness and its plain respelling,
/// replacing `detail` with `legacy::detail`.
fn expr_verdicts(
    scratch: &Scratch,
    label: &str,
    compat: u8,
    long: bool,
) -> Vec<(String, Result<String, RequalReason>)> {
    let src = expr_source(long);
    let file = scratch.write(&format!("wp4973-expr-{label}-{compat}.cpp"), &src);
    parse_at_compat(&file, &src, compat, |fe, _, _| {
        let ast = fe.ast;
        let target = NsRef::Real(ns(ast, &["legacy", "detail"]));
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        EXPR_NAMES
            .iter()
            .map(|&(written, role, _)| {
                let name = src.find(written).unwrap() + written.find("operator").unwrap();
                let id = row(fe, name, role);
                let r = ast.written_refs.get(id);
                assert_eq!(r.flags & REF_INEXACT, 0, "{label} c{compat} {written}");
                let plain = respell_admissible(&session, id, 1, target, false)
                    .map(|path| spell(ast, &path, false));
                (text(fe, &src, r.range), plain)
            })
            .collect()
    })
}

/// An operator- or literal-operator template-id in an expression and a
/// using-declarator get the same verdict with a template argument list
/// or attributes past the window as with short ones. Requalification
/// respells an operator-function-id only as a declarator-id, so each is
/// `UnsupportedForm`; before, the long ones' entries covered `operator`
/// alone, inexact, and refused with `NoEvidence` first.
#[test]
fn long_template_arguments_and_attributes_certify_as_short_ones() {
    // [temp.names]/1, [namespace.udecl]/1, [dcl.attr.grammar]/5.
    let scratch = Scratch::new();
    for compat in [19, 22] {
        let short = expr_verdicts(&scratch, "short", compat, false);
        let long = expr_verdicts(&scratch, "long", compat, true);
        for (((written, _, name), short), long) in EXPR_NAMES.iter().zip(&short).zip(&long) {
            assert_eq!(short, long, "c{compat} {written}");
            let (text, plain) = long;
            assert_eq!(text, name, "c{compat} {written}");
            assert_eq!(plain, &Err(RequalReason::UnsupportedForm), "c{compat} {written}");
        }
    }
}
