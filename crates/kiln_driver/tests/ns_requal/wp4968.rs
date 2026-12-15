//! WP-4968: rooted declarator-id respelling when ptr-operators of the
//! return type stand before a namespace declarator-id (`[dcl.ptr]`,
//! `[dcl.ref]`, `[dcl.meaning.general]`, `[dcl.fct]`, `[namespace.udir]`).
//! `Big &(::legacy::detail::f)(...)` keeps the ptr-operators outside the
//! parentheses; `auto ::legacy::detail::f(...) -> Big &` moves them, with
//! their cv-qualifiers and attributes, into the trailing return type.

use std::ops::Range;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
    respell_namespace_declarator_in_place,
};

use super::wp4963::{apply_edits, clang, detail_member, entity, offsets};
use super::{Scratch, ns, parse, parse_at_compat, row, spell};

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

const LEGACY: [&str; 2] = ["legacy", "detail"];

/// Reduced from real code: reference-returning compound assignments
/// defined through `detail::` under using-directives.
const REPRO: &str = "namespace legacy { namespace detail {
struct Big { long v; };
Big &operator+=(Big &A, long B);
Big &operator-=(Big &A, long B);
Big &operator*=(Big &A, long B);
Big &operator/=(Big &A, long B);
Big &operator%=(Big &A, long B);
} }
using namespace legacy;
using namespace detail;
Big &detail::operator+=(Big &A, long B) { A.v += B; return A; }
Big &detail::operator-=(Big &A, long B) { A.v -= B; return A; }
Big &detail::operator*=(Big &A, long B) { A.v *= B; return A; }
Big &detail::operator/=(Big &A, long B) { A.v /= B; return A; }
Big &detail::operator%=(Big &A, long B) { A.v %= B; return A; }
int main() {
  Big x{7};
  x += 5; x -= 2; x *= 3; x /= 4; x %= 4;
  return &(x += 0) == &x && x.v == 3 ? 0 : 1;
}
";

const COMPOUND: [(&str, OverloadedOperator); 5] = [
    ("detail::operator+=", OverloadedOperator::PlusEqual),
    ("detail::operator-=", OverloadedOperator::MinusEqual),
    ("detail::operator*=", OverloadedOperator::StarEqual),
    ("detail::operator/=", OverloadedOperator::SlashEqual),
    ("detail::operator%=", OverloadedOperator::PercentEqual),
];

/// A second namespace named `detail`, as in wp4963.rs.
const ACME: &str = "namespace acme { namespace detail { } } using namespace acme;\n";

/// Identifier declarators under an ambiguous `detail`: the counterfactual
/// adds `using namespace acme;` at `/*P*/`, before every definition.
const IDENTIFIERS: &str = "struct Big { long v; };
namespace legacy { int dep_anchor(); namespace detail {
  Big &f(Big &a);
  Big *g(Big &a);
  Big &&h(Big &a);
  Big const &k(Big &a);
  const Big &kc(Big &a);
  Big *const m(Big &a);
  Big &n(Big &a);
  Big *const volatile q(Big &a);
  template<class T> Big &pick(T &a);
  extern Big *p;
} }
namespace acme { namespace detail { } }
namespace holder { using namespace acme; }
using namespace legacy;
/*P*/Big &detail::f(Big &a) { return a; }
Big *detail::g(Big &a) { return &a; }
Big &&detail::h(Big &a) { return static_cast<Big &&>(a); }
Big const &detail::k(Big &a) { return a; }
const Big &detail::kc(Big &a) { return a; }
Big *const detail::m(Big &a) { return &a; }
Big &[[clang::annotate_type(\"ref\")]] detail::n(Big &a) { return a; }
Big *[[clang::annotate_type(\"ptr\")]] const volatile detail::q(Big &a) { return &a; }
template<class T> Big &detail::pick(T &a) { return a; }
Big *detail::p = nullptr;
int main() {
  using namespace legacy::detail;
  Big b{1};
  p = g(b);
  return &f(b) == &b && p == &b && h(b).v == 1 && &k(b) == &b && &kc(b) == &b
      && m(b) == &b && &n(b) == &b && q(b) == &b && &pick(b) == &b ? 0 : 1;
}
";

/// `(written declarator-id, moved return type; None for the variable)`.
const DECLARATORS: [(&str, Option<&str>); 10] = [
    ("detail::f", Some("Big &")),
    ("detail::g", Some("Big *")),
    ("detail::h", Some("Big &&")),
    ("detail::k", Some("Big const &")),
    ("detail::kc", Some("const Big &")),
    ("detail::m", Some("Big *const")),
    ("detail::n", Some("Big &[[clang::annotate_type(\"ref\")]]")),
    ("detail::q", Some("Big *[[clang::annotate_type(\"ptr\")]] const volatile")),
    ("detail::pick", Some("Big &")),
    ("detail::p", None),
];

/// Expected edited lines per form, indexed by [`FORMS`].
const IDENTIFIER_LINES: [&[&str]; 3] = [
    &[
        "/*P*/Big &legacy::detail::f(Big &a) {",
        "\nBig *legacy::detail::g(Big &a) {",
        "\nBig *[[clang::annotate_type(\"ptr\")]] const volatile legacy::detail::q(Big &a) {",
        "\nBig *legacy::detail::p = nullptr;",
    ],
    &[
        "/*P*/Big &(::legacy::detail::f)(Big &a) {",
        "\nBig *(::legacy::detail::g)(Big &a) {",
        "\nBig &&(::legacy::detail::h)(Big &a) {",
        "\nBig const &(::legacy::detail::k)(Big &a) {",
        "\nconst Big &(::legacy::detail::kc)(Big &a) {",
        "\nBig *const (::legacy::detail::m)(Big &a) {",
        "\nBig &[[clang::annotate_type(\"ref\")]] (::legacy::detail::n)(Big &a) {",
        "\nBig *[[clang::annotate_type(\"ptr\")]] const volatile (::legacy::detail::q)(Big &a) {",
        "\ntemplate<class T> Big &(::legacy::detail::pick)(T &a) {",
        "\nBig *(::legacy::detail::p) = nullptr;",
    ],
    &[
        "/*P*/auto ::legacy::detail::f(Big &a) -> Big & {",
        "\nauto ::legacy::detail::g(Big &a) -> Big * {",
        "\nauto ::legacy::detail::h(Big &a) -> Big && {",
        "\nauto ::legacy::detail::k(Big &a) -> Big const & {",
        "\nauto ::legacy::detail::kc(Big &a) -> const Big & {",
        "\nauto ::legacy::detail::m(Big &a) -> Big *const {",
        "\nauto ::legacy::detail::n(Big &a) -> Big &[[clang::annotate_type(\"ref\")]] {",
        "\nauto ::legacy::detail::q(Big &a) -> Big *[[clang::annotate_type(\"ptr\")]] const volatile {",
        "\ntemplate<class T> auto ::legacy::detail::pick(T &a) -> Big & {",
        // A variable has no trailing return: it keeps the unrooted form.
        "\nBig *legacy::detail::p = nullptr;",
    ],
];

/// The declared name of a written declarator-id: an operator, or an
/// identifier.
fn declared_name(ast: &Ast, written: &str, operator: Option<OverloadedOperator>) -> DeclName {
    match operator {
        Some(op) => DeclName::operator(op),
        None => DeclName::ident(ast.symbols().intern(&written[written.rfind("::").unwrap() + 2..])),
    }
}

/// The text edits for one certified form. Only the qualified declarator-id
/// and, for a trailing return, the return type change: the certified prefix
/// `path` replaces the written qualifier and the name stays verbatim. When
/// the moved ptr-operators touched the declarator-id, `auto` takes a space.
fn form_edits(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    edit: &MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    (written, path): (&str, [&str; 2]),
) -> Vec<(Range<usize>, String)> {
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&source[id.clone()], written);
    assert!(edit.unchanged.is_none());
    let path = path.map(|part| fe.ast.symbols().intern(part));
    assert_eq!(edit.namespace_prefix, path);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != Unrooted);
    let name = &written[written.rfind("::").unwrap() + 2..];
    let mut qualified = format!("{prefix}{name}");
    if form == ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id.clone(), qualified)];
    if let Some((returning, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let returning = offsets(fe, returning);
        assert!(returning.end <= id.start);
        assert!(source[returning.end..id.start].chars().all(char::is_whitespace));
        let insert = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        assert!(source[..insert].ends_with(')') || source[..insert].ends_with("noexcept"));
        edits.push((insert..insert, format!(" -> {}", &source[returning.clone()])));
        let auto = if returning.end == id.start { "auto " } else { "auto" };
        edits.push((returning, auto.to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }
    edits
}

/// Parses an edited unit with kiln at `compat` and checks that each written
/// definition still redeclares the original entity, now a member of `path`.
fn reparses(
    scratch: &Scratch,
    label: &str,
    edited: &str,
    compat: u8,
    defs: &[(&str, Option<OverloadedOperator>)],
    path: [&str; 2],
) {
    let file = scratch.write(&format!("kiln-{label}-{compat}.cpp"), edited);
    parse_at_compat(&file, edited, compat, |fe, _, _| {
        let ast = fe.ast;
        for &(written, operator) in defs {
            let name = declared_name(ast, written, operator);
            // The last whole-word occurrence: `detail::k` is not `detail::kc`.
            let (start, _) = edited
                .rmatch_indices(written)
                .find(|&(at, _)| {
                    edited[at + written.len()..]
                        .starts_with(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                })
                .unwrap();
            let at = start + written.rfind("::").unwrap() + 2;
            let id = row(fe, at, RefRole::Redecl);
            let declared = ast.written_refs.declared(id).unwrap();
            assert_eq!(ast.decls.get(declared).name(), name);
            assert_eq!(
                entity(ast, declared),
                detail_member(ast, path, name),
                "{label} {written}\n{edited}"
            );
        }
    });
}

#[test]
fn repro_reference_returning_compound_assignments_take_rooted_forms() {
    // [over.oper], [dcl.ref], [dcl.meaning.general], [namespace.udir].
    let scratch = Scratch::new();
    let file = scratch.write("repro.cpp", REPRO);
    let defs = COMPOUND.map(|(written, op)| (written, Some(op)));
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, REPRO, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &LEGACY));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let mut edits = FORMS.map(|_| Vec::new());
            for (written, op) in COMPOUND {
                let id = row(fe, REPRO.find(written).unwrap() + "detail::".len(), RefRole::Redecl);
                let declared = ast.written_refs.declared(id).unwrap();
                assert_eq!(
                    entity(ast, declared),
                    detail_member(ast, LEGACY, DeclName::operator(op))
                );
                // Unlike `Big ::legacy::...` (WP-4963), `&` separates the
                // plain rooted spelling from the return type.
                let path = LEGACY.map(|part| ast.symbols().intern(part));
                assert_eq!(respell_admissible(&session, id, 1, target, true), Ok(path.to_vec()));
                for (form, edits) in FORMS.into_iter().zip(&mut edits) {
                    let edit =
                        respell_namespace_declarator_admissible(&session, id, 1, target, form)
                            .unwrap_or_else(|r| panic!("{compat} {written} {form:?}: {r:?}"));
                    if let Some((returning, _)) = edit.trailing_return {
                        assert_eq!(&REPRO[offsets(fe, returning)], "Big &");
                    }
                    edits.extend(form_edits(fe, REPRO, &edit, form, (written, LEGACY)));
                }
            }
            edits.map(|edits| apply_edits(REPRO, edits))
        });
        let [unrooted, parenthesized, trailing] = &edited;
        for (written, _) in COMPOUND {
            let op = &written["detail::".len()..];
            assert!(unrooted.contains(&format!("\nBig &legacy::detail::{op}(Big &A, long B) {{")));
            assert!(
                parenthesized
                    .contains(&format!("\nBig &(::legacy::detail::{op})(Big &A, long B) {{"))
            );
            assert!(
                trailing.contains(&format!(
                    "\nauto ::legacy::detail::{op}(Big &A, long B) -> Big & {{"
                ))
            );
        }
        // Nothing outside the edited declarators changed.
        for text in &edited {
            fn unchanged(text: &str) -> Vec<&str> {
                text.lines().filter(|line| !line.contains("::operator")).collect()
            }
            assert_eq!(unchanged(text), unchanged(REPRO));
        }
        for (index, text) in edited.iter().enumerate() {
            let label = format!("repro-{index}");
            clang(&scratch, &label, text, compat, true);
            reparses(&scratch, &label, text, compat, &defs, LEGACY);
        }
        // Once `acme::detail` is nominated too, the written `detail::` is
        // ambiguous. Both rooted forms, and here the plain rooted spelling,
        // keep compiling and redeclaring.
        let ambiguous = |text: &str| {
            let at = text.find("\nBig &").or_else(|| text.find("\nauto ")).unwrap() + 1;
            let mut text = text.to_owned();
            text.insert_str(at, ACME);
            text
        };
        clang(&scratch, "repro-ambiguous-original", &ambiguous(REPRO), compat, false);
        let plain_rooted = REPRO.replace("&detail::operator", "&::legacy::detail::operator");
        for (index, text) in [parenthesized, trailing, &plain_rooted].into_iter().enumerate() {
            let label = format!("repro-ambiguous-rooted-{index}");
            clang(&scratch, &label, &ambiguous(text), compat, true);
            reparses(&scratch, &label, &ambiguous(text), compat, &defs, LEGACY);
        }
    }
}

#[test]
fn ptr_operator_identifier_declarators_take_rooted_forms() {
    // [dcl.ptr], [dcl.ref], [dcl.attr.grammar], [temp.fct], [namespace.udir].
    let scratch = Scratch::new();
    let file = scratch.write("identifiers.cpp", IDENTIFIERS);
    let paste = IDENTIFIERS.find("/*P*/").unwrap();
    let defs = DECLARATORS.map(|(written, _)| (written, None));
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, IDENTIFIERS, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &LEGACY));
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let placement = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let places = [(donor, placement)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let mut edits =
                FORMS.map(|_| vec![(paste..paste, "using namespace acme;\n".to_owned())]);
            for (written, returning) in DECLARATORS {
                let at = IDENTIFIERS
                    .find(&format!("{written}("))
                    .or_else(|| IDENTIFIERS.find(&format!("{written} =")));
                let id = row(fe, at.unwrap() + "detail::".len(), RefRole::Redecl);
                let declared = ast.written_refs.declared(id).unwrap();
                let name = declared_name(ast, written, None);
                assert_eq!(entity(ast, declared), detail_member(ast, LEGACY, name));
                // The written `detail::` now names two namespaces.
                assert_eq!(
                    respell_admissible(&session, id, 0, target, false),
                    Err(RequalReason::QualifierUnstable),
                    "{compat} {written}"
                );
                for (form, edits) in FORMS.into_iter().zip(&mut edits) {
                    let result =
                        respell_namespace_declarator_admissible(&session, id, 1, target, form);
                    let (form, edit) = match (form, returning, result) {
                        (TrailingReturn, None, result) => {
                            assert_eq!(result, Err(RequalReason::TrailingReturnForm));
                            let unrooted = respell_namespace_declarator_admissible(
                                &session, id, 1, target, Unrooted,
                            );
                            (Unrooted, unrooted)
                        }
                        (form, _, result) => (form, result),
                    };
                    let edit =
                        edit.unwrap_or_else(|r| panic!("{compat} {written} {form:?}: {r:?}"));
                    if let Some((span, _)) = edit.trailing_return {
                        assert_eq!(Some(&IDENTIFIERS[offsets(fe, span)]), returning);
                    }
                    edits.extend(form_edits(fe, IDENTIFIERS, &edit, form, (written, LEGACY)));
                }
            }
            edits.map(|edits| apply_edits(IDENTIFIERS, edits))
        });
        for (text, lines) in edited.iter().zip(IDENTIFIER_LINES) {
            for line in lines {
                assert!(text.contains(line), "{line}\n{text}");
            }
        }
        for (index, text) in edited.iter().enumerate() {
            let label = format!("identifiers-{index}");
            clang(&scratch, &label, text, compat, true);
            reparses(&scratch, &label, text, compat, &defs, LEGACY);
        }
        // The unedited definitions do not compile once `acme` is nominated.
        let original = IDENTIFIERS.replacen("/*P*/", "using namespace acme;\n", 1);
        clang(&scratch, "identifiers-original", &original, compat, false);
    }
}

#[test]
fn ptr_operator_declarators_refuse_parentheses_members_and_rebinding() {
    // [dcl.decl.general], [dcl.mptr], [dcl.fct], [dcl.array], [class.mfct],
    // [basic.scope.param], [lex.phases].
    let src = concat!(
        "struct Big { long v; };\n",
        "constexpr int Tag = 1;\n",
        "namespace N {\n",
        "  struct Holder { int m; Big &get(Big &a); static Big *s; };\n",
        "  int (*fp())(int); int (&arr())[3]; int Holder::*mp(); Big &paren(Big &a);\n",
        "  Big &alt(Big &a); Big &trivia(Big &a); Big &expand(Big &a);\n",
        "  Big *named(Big &a, int Tag); Big &shadow(int Big);\n",
        "  template<class T> T &tref(T &a); template<class T> T tval(T a);\n",
        "}\n",
        "int one(int x) { return x; }\n",
        "int table[3];\n",
        "int (*N::fp())(int) { return one; }\n",
        "int (&N::arr())[3] { return table; }\n",
        "int N::Holder::*N::mp() { return &Holder::m; }\n",
        "Big &(N::paren)(Big &a) { return a; }\n",
        "Big bitand N::alt(Big &a) { return a; }\n",
        "Big & /* keep */ N::trivia(Big &a) { return a; }\n",
        "#define REF &\n",
        "Big REF N::expand(Big &a) { return a; }\n",
        "Big *[[clang::annotate_type(\"tag\", Tag)]] N::named(Big &a, int Tag) { return &a; }\n",
        "Big &N::shadow(int Big) { static ::Big b{Big}; return b; }\n",
        "template<class T> T &N::tref(T &a) { return a; }\n",
        "template<class T> T N::tval(T a) { return a; }\n",
        "Big &N::Holder::get(Big &a) { return a; }\n",
        "Big *N::Holder::s = nullptr;\n",
        "int main() { return 0; }\n",
    );
    let scratch = Scratch::new();
    for compat in [19, 22] {
        clang(&scratch, "refusals", src, compat, true);
        // Moving the attribute after the parameters rebinds `Tag` to the
        // parameter, which is not a constant expression.
        let moved = src.replacen(
            "Big *[[clang::annotate_type(\"tag\", Tag)]] N::named(Big &a, int Tag)",
            "auto ::N::named(Big &a, int Tag) -> Big *[[clang::annotate_type(\"tag\", Tag)]]",
            1,
        );
        clang(&scratch, "refusals-moved-attribute", &moved, compat, false);
        let parenthesized = src.replacen("N::named(", "(::N::named)(", 1);
        clang(&scratch, "refusals-parenthesized-attribute", &parenthesized, compat, true);
    }
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(ast, &["N"]));
        let rooted = [ParenthesizedRooted, TrailingReturn];
        for (written, reasons) in [
            // A function returning a pointer to function or a reference to
            // an array has a parenthesized declarator.
            ("N::fp", [const { RequalReason::UnsupportedForm }; 2]),
            ("N::arr", [const { RequalReason::UnsupportedForm }; 2]),
            ("N::mp", [const { RequalReason::UnsupportedForm }; 2]),
            ("N::paren", [const { RequalReason::UnsupportedForm }; 2]),
            ("N::alt", [const { RequalReason::UnsupportedForm }; 2]),
            ("N::trivia", [const { RequalReason::TriviaInExtent }; 2]),
            ("N::expand", [const { RequalReason::InsideMacroInvocation }; 2]),
        ] {
            let id = row(fe, src.rfind(written).unwrap() + "N::".len(), RefRole::Redecl);
            for (form, reason) in rooted.into_iter().zip(reasons) {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 1, target, form),
                    Err(reason),
                    "{written} {form:?}"
                );
            }
        }
        // The attribute and the shadowed return type stay in place in the
        // parenthesized form, but would rebind after the parameters. A
        // template parameter in the return type is refused with or without
        // a ptr-operator.
        for written in ["N::named", "N::shadow", "N::tref", "N::tval"] {
            let id = row(fe, src.rfind(written).unwrap() + "N::".len(), RefRole::Redecl);
            let edit = respell_namespace_declarator_admissible(
                &session,
                id,
                1,
                target,
                ParenthesizedRooted,
            )
            .unwrap_or_else(|r| panic!("{written}: {r:?}"));
            assert_eq!(edit.trailing_return, None);
            assert_eq!(
                respell_namespace_declarator_admissible(&session, id, 1, target, TrailingReturn),
                Err(RequalReason::TrailingReturnLookup),
                "{written}"
            );
        }
        // A class member keeps the unrooted member form only.
        for written in ["Holder::get", "Holder::s"] {
            let id = row(fe, src.rfind(written).unwrap() + "Holder::".len(), RefRole::Redecl);
            assert!(
                respell_member_declarator_admissible(&session, id, 1, target, Unrooted).is_ok()
            );
            for form in rooted {
                assert_eq!(
                    respell_member_declarator_admissible(&session, id, 1, target, form),
                    Err(RequalReason::UnsupportedForm),
                    "{written} {form:?}"
                );
            }
        }
    });
}

#[test]
fn in_place_rename_certifies_ptr_operator_declarators() {
    // [dcl.ref], [dcl.ptr], [namespace.def], [dcl.meaning.general].
    let src = "struct Big { long v; };
namespace legacy { namespace detail {
  Big &operator+=(Big &a, long b);
  Big *address(Big &a);
} }
Big &legacy::detail::operator+=(Big &a, long b) { a.v += b; return a; }
Big *legacy::detail::address(Big &a) { return &a; }
int main() {
  using namespace legacy::detail;
  Big x{1};
  return address(x += 2) == &x && x.v == 3 ? 0 : 1;
}
";
    let defs = [
        ("legacy::detail::operator+=", Some(OverloadedOperator::PlusEqual)),
        ("legacy::detail::address", None),
    ];
    let scratch = Scratch::new();
    let file = scratch.write("in-place.cpp", src);
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let opening = ast
                .namespace_defs()
                .find(|d| {
                    ast.decls.get(d.decl).name().as_ident() == Some(ast.symbols().intern("legacy"))
                })
                .unwrap()
                .decl;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            FORMS.map(|form| {
                let mut edits = Vec::new();
                for (written, _) in defs {
                    let at = src.find(written).unwrap() + written.rfind("::").unwrap() + 2;
                    let id = row(fe, at, RefRole::Redecl);
                    let fix =
                        respell_namespace_declarator_in_place(&session, id, &[opening], acme, form)
                            .unwrap_or_else(|r| panic!("{compat} {written} {form:?}: {r:?}"));
                    assert_eq!(&src[offsets(fe, fix.replace_namespace)], "legacy::detail::");
                    edits.extend(form_edits(
                        fe,
                        src,
                        &fix.declarator,
                        form,
                        (written, ["acme", "detail"]),
                    ));
                }
                apply_edits(src, edits)
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("using namespace legacy::", "using namespace acme::")
            })
        });
        assert!(edited[1].contains("\nBig &(::acme::detail::operator+=)(Big &a, long b) {"));
        assert!(edited[1].contains("\nBig *(::acme::detail::address)(Big &a) {"));
        assert!(edited[2].contains("\nauto ::acme::detail::operator+=(Big &a, long b) -> Big & {"));
        assert!(edited[2].contains("\nauto ::acme::detail::address(Big &a) -> Big * {"));
        let renamed = defs.map(|(written, name)| (&written["legacy::".len()..], name));
        for (index, text) in edited.iter().enumerate() {
            let label = format!("in-place-{index}");
            clang(&scratch, &label, text, compat, true);
            reparses(&scratch, &label, text, compat, &renamed, ["acme", "detail"]);
        }
    }
}

/// The review probe of WP-4963 (finding F3): operator definitions of every
/// shape in `legacy::detail`, defined as `R detail::operator@(...)` after
/// `using namespace legacy;`, with a `main` that checks each value.
const PROBE: &str = "namespace legacy {
struct Big { long v; };
template<class T> struct Box { T v; };
namespace detail {
Big operator-(const Big &a);
bool operator!(const Big &a);
Big operator~(const Big &a);
Big operator++(Big &a, int);
Big &operator--(Big &a);
int operator<=>(const Big &a, const Big &b);
Big operator,(const Big &a, long b);
bool operator&&(const Big &a, bool b);
bool operator||(const Big &a, bool b);
Big operator co_await(const Big &a);
Big operator*(const Big &a, long b) noexcept;
[[nodiscard]] Big operator/(const Big &a, long b);
auto operator^(const Big &a, long b);
decltype(auto) operator|(Big &a, long b);
auto operator&(const Big &a, long b) -> Big;
template<class T> bool operator<(const Big &a, T b);
template<class T> Big operator%(const Big &a, T b);
Box<int> operator>>(const Big &a, int b);
const Big operator+(const Big &a, long b);
Big operator\"\" _sp(unsigned long long v);
template<char...> Big operator\"\"_t();
Big &operator+=(Big &a, long b);
bool operator==(const Big &a, long b);
Big operator-(const Big &a, const Big &b);
long operator->*(const Big &a, long Big::*m);
Big *operator<<(Big &a, int b);
} }
using namespace legacy;
Big detail::operator-(const Big &a) { return Big{-a.v}; }
bool detail::operator!(const Big &a) { return a.v == 0; }
Big detail::operator~(const Big &a) { return Big{~a.v}; }
Big detail::operator++(Big &a, int) { Big old = a; ++a.v; return old; }
Big &detail::operator--(Big &a) { --a.v; return a; }
int detail::operator<=>(const Big &a, const Big &b) { return int(a.v - b.v); }
Big detail::operator,(const Big &a, long b) { return Big{a.v + b}; }
bool detail::operator&&(const Big &a, bool b) { return a.v != 0 && b; }
bool detail::operator||(const Big &a, bool b) { return a.v != 0 || b; }
Big detail::operator co_await(const Big &a) { return a; }
Big detail::operator*(const Big &a, long b) noexcept { return Big{a.v * b}; }
[[nodiscard]] Big detail::operator/(const Big &a, long b) { return Big{a.v / b}; }
auto detail::operator^(const Big &a, long b) { return Big{a.v ^ b}; }
decltype(auto) detail::operator|(Big &a, long b) { a.v |= b; return (a); }
auto detail::operator&(const Big &a, long b) -> Big { return Big{a.v & b}; }
template<class T> bool detail::operator<(const Big &a, T b) { return a.v < b; }
template<> bool detail::operator< <int>(const Big &a, int b) { return a.v > b; }
template<class T> Big detail::operator%(const Big &a, T b) { return Big{a.v % b}; }
template<> Big detail::operator%<int>(const Big &a, int b) { return Big{-1 - 0 * b}; }
Box<int> detail::operator>>(const Big &a, int b) { return Box<int>{int(a.v >> b)}; }
const Big detail::operator+(const Big &a, long b) { return Big{a.v + b}; }
Big detail::operator\"\" _sp(unsigned long long v) { return Big{long(v)}; }
template<char... C> Big detail::operator\"\"_t() { return Big{long(sizeof...(C))}; }
Big &detail::operator+=(Big &a, long b) { a.v += b; return a; }
bool detail::operator==(const Big &a, long b) { return a.v == b; }
Big detail::operator-(const Big &a, const Big &b) { return Big{a.v - b.v}; }
long detail::operator->*(const Big &a, long Big::*m) { return a.*m; }
Big *detail::operator<<(Big &a, int b) { a.v <<= b; return &a; }
int main() {
  using namespace legacy::detail;
  Big x{6};
  long Big::*pv = &Big::v;
  bool ok = (-x).v == -6 && !Big{0} && (~x).v == ~6L;
  Big y = x++;
  ok = ok && y.v == 6 && x.v == 7 && (--x).v == 6 && (x <=> Big{7}) < 0;
  ok = ok && (x, 4L).v == 10 && (x && true) && !(Big{0} || false);
  ok = ok && operator co_await(x).v == 6 && (x * 2L).v == 12 && (x / 2L).v == 3;
  ok = ok && (x ^ 3L).v == 5 && &(x | 1L) == &x && x.v == 7 && (x & 3L).v == 3;
  ok = ok && (x < 8L) && !(x < 8) && (x % 4L).v == 3 && (x % 4).v == -1;
  ok = ok && (x >> 1).v == 3 && (x + 1L).v == 8 && (5_sp).v == 5 && (123_t).v == 3;
  ok = ok && &(x += 1L) == &x && x == 8L && (x - Big{3}).v == 5 && x->*pv == 8;
  ok = ok && (x << 1) == &x && x.v == 16;
  return ok ? 0 : 1;
}
";

/// `(key, [Unrooted, ParenthesizedRooted, TrailingReturn] refusal or None
/// when the form certifies)`. Each definition is on its own line, which
/// starts its declarator-id with the key.
const PROBE_DEFS: [(&str, [Option<RequalReason>; 3]); 28] = {
    use RequalReason::{DeclarativeRow, TrailingReturnForm};
    const OK: [Option<RequalReason>; 3] = [const { None }; 3];
    const NO_TRAILING: [Option<RequalReason>; 3] = [None, None, Some(TrailingReturnForm)];
    const SPECIALIZATION: [Option<RequalReason>; 3] = [const { Some(DeclarativeRow) }; 3];
    [
        ("detail::operator-(const Big &a) {", OK),
        ("detail::operator!", OK),
        ("detail::operator~", OK),
        ("detail::operator++", OK),
        ("detail::operator--", OK),
        ("detail::operator<=>", OK),
        ("detail::operator,", OK),
        ("detail::operator&&", OK),
        ("detail::operator||", OK),
        ("detail::operator co_await", OK),
        ("detail::operator*", OK),
        // The leading attribute stays before `auto`; it cannot be relocated.
        ("detail::operator/", NO_TRAILING),
        // A deduced or already-trailing return has no type to relocate.
        ("detail::operator^", NO_TRAILING),
        ("detail::operator|(", NO_TRAILING),
        ("detail::operator&(", NO_TRAILING),
        ("detail::operator<(", OK),
        // An explicit specialization is not a redeclaration row.
        ("detail::operator< <int>", SPECIALIZATION),
        ("detail::operator%(", OK),
        ("detail::operator%<int>", SPECIALIZATION),
        ("detail::operator>>", OK),
        ("detail::operator+(", OK),
        ("detail::operator\"\" _sp", OK),
        ("detail::operator\"\"_t", OK),
        ("detail::operator+=", OK),
        ("detail::operator==", OK),
        ("detail::operator-(const Big &a, const Big &b) {", OK),
        ("detail::operator->*", OK),
        ("detail::operator<<", OK),
    ]
};

/// The line of `PROBE` defining `key`, and the offset of its name.
fn probe_line(source: &str, key: &str) -> (usize, usize) {
    let mut offset = 0;
    for (index, line) in source.lines().enumerate() {
        if let Some(at) = line.find(key)
            && line.find("detail::") == Some(at)
        {
            return (index, offset + at + "detail::".len());
        }
        offset += line.len() + 1;
    }
    panic!("no definition line for {key}");
}

/// The written declarator-id of a probe definition: up to the `(` of its
/// parameters, or its template argument list.
fn probe_written(source: &str, key: &str) -> String {
    let (_, at) = probe_line(source, key);
    let start = at - "detail::".len();
    let rest = &source[at..];
    let name = if rest.starts_with("operator< <") || rest.starts_with("operator%<") {
        rest.find('>').unwrap() + 1
    } else {
        rest.find('(').unwrap()
    };
    source[start..at + name].to_owned()
}

#[test]
fn review_probe_operator_declarators_take_certified_forms() {
    // [over.oper], [over.unary], [over.binary], [over.inc], [over.literal],
    // [expr.await], [dcl.fct], [dcl.spec.auto], [temp.expl.spec].
    let scratch = Scratch::new();
    let file = scratch.write("probe.cpp", PROBE);
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, PROBE, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &LEGACY));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let mut edits = FORMS.map(|_| Vec::new());
            for (key, expected) in PROBE_DEFS {
                let (_, at) = probe_line(PROBE, key);
                let written = probe_written(PROBE, key);
                let role =
                    if expected[0].is_some() { RefRole::SpecTarget } else { RefRole::Redecl };
                let id = row(fe, at, role);
                for ((form, edits), expected) in FORMS.into_iter().zip(&mut edits).zip(expected) {
                    let result =
                        respell_namespace_declarator_admissible(&session, id, 1, target, form);
                    match (result, expected.clone()) {
                        (Ok(edit), None) => {
                            edits.extend(form_edits(fe, PROBE, &edit, form, (&written, LEGACY)));
                        }
                        (Err(reason), Some(expected)) if reason == expected => {}
                        (result, _) => {
                            panic!("{compat} {written} {form:?}: {result:?}, not {expected:?}")
                        }
                    }
                }
            }
            edits.map(|edits| apply_edits(PROBE, edits))
        });
        let [unrooted, parenthesized, trailing] = &edited;
        for line in [
            "\nBig legacy::detail::operator-(const Big &a) {",
            "\nBig *legacy::detail::operator<<(Big &a, int b) {",
            "\ntemplate<> bool detail::operator< <int>(const Big &a, int b) {",
        ] {
            assert!(unrooted.contains(line), "{line}");
        }
        for line in [
            "\nBig (::legacy::detail::operator co_await)(const Big &a) {",
            "\n[[nodiscard]] Big (::legacy::detail::operator/)(const Big &a, long b) {",
            "\nauto (::legacy::detail::operator^)(const Big &a, long b) {",
            "\ndecltype(auto) (::legacy::detail::operator|)(Big &a, long b) {",
            "\nauto (::legacy::detail::operator&)(const Big &a, long b) -> Big {",
            "\nBig (::legacy::detail::operator\"\" _sp)(unsigned long long v) {",
            "\nBig &(::legacy::detail::operator+=)(Big &a, long b) {",
            "\ntemplate<> Big detail::operator%<int>(const Big &a, int b) {",
        ] {
            assert!(parenthesized.contains(line), "{line}");
        }
        for line in [
            "\nauto ::legacy::detail::operator++(Big &a, int) -> Big {",
            "\nauto ::legacy::detail::operator<=>(const Big &a, const Big &b) -> int {",
            "\nauto ::legacy::detail::operator,(const Big &a, long b) -> Big {",
            "\nauto ::legacy::detail::operator&&(const Big &a, bool b) -> bool {",
            "\nauto ::legacy::detail::operator*(const Big &a, long b) noexcept -> Big {",
            "\n[[nodiscard]] Big detail::operator/(const Big &a, long b) {",
            "\ntemplate<class T> auto ::legacy::detail::operator<(const Big &a, T b) -> bool {",
            "\nauto ::legacy::detail::operator>>(const Big &a, int b) -> Box<int> {",
            "\nauto ::legacy::detail::operator+(const Big &a, long b) -> const Big {",
            "\ntemplate<char... C> auto ::legacy::detail::operator\"\"_t() -> Big {",
            "\nauto ::legacy::detail::operator+=(Big &a, long b) -> Big & {",
            "\nauto ::legacy::detail::operator<<(Big &a, int b) -> Big * {",
        ] {
            assert!(trailing.contains(line), "{line}");
        }
        for (index, text) in edited.iter().enumerate() {
            let label = format!("probe-{index}");
            clang(&scratch, &label, text, compat, true);
            let path = scratch.write(&format!("kiln-{label}-{compat}.cpp"), text);
            parse_at_compat(&path, text, compat, |fe, _, _| {
                let ast = fe.ast;
                let detail = ns(ast, &LEGACY);
                for (key, expected) in PROBE_DEFS {
                    if expected[0].is_some() {
                        continue;
                    }
                    // Edits add no lines: find the edited definition's name.
                    let (line, _) = probe_line(PROBE, key);
                    let start: usize = text.lines().take(line).map(|l| l.len() + 1).sum();
                    let at = start + text.lines().nth(line).unwrap().find("detail::").unwrap();
                    let id = row(fe, at + "detail::".len(), RefRole::Redecl);
                    let declared = ast.written_refs.declared(id).unwrap();
                    let first = entity(ast, declared);
                    assert_ne!(first, ast.described_template(declared).unwrap_or(declared));
                    assert_eq!(ast.decls.get(first).ctx(), Some(detail), "{label} {key}");
                }
            });
        }
    }
}
