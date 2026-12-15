//! WP-4963: rooted declarator-id respelling of a namespace-scope
//! operator-function-id or literal-operator-id (`[over.oper]`,
//! `[over.literal]`, `[dcl.meaning.general]`, `[namespace.udir]`).
//! `Big ::legacy::detail::operator+(...)` parses as `Big::legacy::...`, so a
//! rooted operator declarator takes the parenthesized
//! (`Big (::legacy::detail::operator+)(...)`) or trailing-return
//! (`auto ::legacy::detail::operator+(...) -> Big`) form, certified by the
//! same namespace and return-type checks as an identifier.

use std::ops::Range;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
    respell_namespace_declarator_in_place,
};
use kiln_source::Span;

use super::{Scratch, ns, parse, parse_at_compat, row, spell};

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

const LEGACY: [&str; 2] = ["legacy", "detail"];

/// The tooling client's repro, verbatim, with a `main` that checks the result.
const REPRO: &str = "namespace legacy { int dep_anchor(); namespace detail { struct Big { int v; }; Big operator+(const Big &a, long b); } }
using namespace legacy; using namespace detail;
Big detail::operator+(const Big &a, long b) { return Big{a.v + int(b)}; }
int main() { return (Big{1} + 2L).v == 3 ? 0 : 1; }
";

/// A second namespace named `detail`. Once it is nominated next to
/// `legacy::detail`, the written `detail::` qualifier is ambiguous.
const ACME: &str = "namespace acme { namespace detail { } } using namespace acme;\n";

/// Operators under an ambiguous `detail`: the counterfactual adds
/// `using namespace acme;` at `/*P*/`, before every definition. No
/// namespace-scope using-directive of the unit spells `detail`: the view
/// does not re-prove such a directive once `acme::detail` is nominated.
const AMBIGUOUS: &str = "struct Big { int v; };
namespace legacy { int dep_anchor(); namespace detail {
  Big operator+(const Big &a, long b);
  template<class T> Big operator-(const Big &a, T b);
  bool operator==(const Big &a, int b);
  Big &operator<<(Big &a, int b);
  Big operator\"\"_big(unsigned long long v);
} }
namespace acme { namespace detail { } }
namespace holder { using namespace acme; }
using namespace legacy;
/*P*/Big detail::operator+(const Big &a, long b) { return Big{a.v + int(b)}; }
template<class T> Big detail::operator-(const Big &a, T b) { return Big{a.v - int(b)}; }
bool detail::operator==(const Big &a, int b) { return a.v == b; }
Big &detail::operator<<(Big &a, int b) { a.v <<= b; return a; }
Big detail::operator\"\"_big(unsigned long long v) { return Big{int(v)}; }
int main() {
  using namespace legacy::detail;
  Big x = 1_big;
  x << 2;
  return ((x + 3L) - 2) == 5 ? 0 : 1;
}
";

/// `(written declarator-id, operator or literal suffix, relocated return)`.
/// `None` would mean only the unrooted form certifies. Since WP-4968 a
/// ptr-operator before the declarator-id (`Big &op`) moves with the return
/// type, written here with no space: `auto::legacy::...` (see wp4968.rs).
const OPERATORS: [(&str, Result<OverloadedOperator, &str>, Option<&str>); 5] = [
    ("detail::operator+", Ok(OverloadedOperator::Plus), Some("Big")),
    ("detail::operator-", Ok(OverloadedOperator::Minus), Some("Big")),
    ("detail::operator==", Ok(OverloadedOperator::EqualEqual), Some("bool")),
    ("detail::operator<<", Ok(OverloadedOperator::LessLess), Some("Big &")),
    ("detail::operator\"\"_big", Err("_big"), Some("Big")),
];

pub(super) fn offsets(fe: &FrontEnd<'_, '_>, span: Span) -> Range<usize> {
    let off = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    off(span.lo)..off(span.hi)
}

pub(super) fn apply_edits(source: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    let mut out = source.to_owned();
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

/// The text edits for one certified form. The certified prefix `path`
/// replaces the written `<root>detail::`; the operator tokens stay verbatim.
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
    let operator = written.find("operator").unwrap();
    let mut qualified = format!("{prefix}{}", &written[operator..]);
    if form == ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id, qualified)];
    if let Some((returning, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let returning = offsets(fe, returning);
        let insert = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        assert_eq!(&source[insert - 1..insert], ")");
        edits.push((insert..insert, format!(" -> {}", &source[returning.clone()])));
        edits.push((returning, "auto".to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }
    edits
}

/// Compiles and runs `source` with `clang++-<compat>` (skipped when absent),
/// or checks that clang rejects it.
pub(super) fn clang(scratch: &Scratch, label: &str, source: &str, compat: u8, accept: bool) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).arg("-std=c++20").arg(&path).arg("-o").arg(&exe).output() {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping {compiler} check for {label}: {e}");
                return;
            }
            Err(e) => panic!("{compiler} {label}: {e}"),
        };
    if !accept {
        assert!(!output.status.success(), "{compiler} {label} unexpectedly accepted:\n{source}");
        return;
    }
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} {label} returned {status}:\n{source}");
}

fn operator_name(ast: &Ast, name: Result<OverloadedOperator, &str>) -> DeclName {
    match name {
        Ok(op) => DeclName::operator(op),
        Err(suffix) => DeclName::literal_operator(ast.symbols().intern(suffix)),
    }
}

/// The first declaration of the entity `declared` redeclares (its template
/// for a function template's pattern).
pub(super) fn entity(ast: &Ast, declared: DeclId) -> DeclId {
    ast.first(ast.described_template(declared).unwrap_or(declared))
}

pub(super) fn detail_member(ast: &Ast, path: [&str; 2], name: DeclName) -> DeclId {
    let detail = ns(ast, &path);
    let found = ast.lookup_local(detail, name).single().unwrap_or_else(|| panic!("{name:?}"));
    ast.first(found)
}

/// Parses an edited unit with kiln at `compat` and checks that each written
/// definition still redeclares the original entity, now a member of `path`.
fn reelaborates(
    scratch: &Scratch,
    label: &str,
    edited: &str,
    compat: u8,
    defs: &[(&str, Result<OverloadedOperator, &str>)],
    path: [&str; 2],
) {
    let file = scratch.write(&format!("kiln-{label}-{compat}.cpp"), edited);
    parse_at_compat(&file, edited, compat, |fe, _, _| {
        let ast = fe.ast;
        for &(written, name) in defs {
            let name = operator_name(ast, name);
            let at = edited.rfind(written).unwrap() + written.find("operator").unwrap();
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
fn repro_operator_function_id_certifies_both_rooted_forms() {
    // [over.oper], [dcl.meaning.general], [namespace.udir], [basic.lookup.qual].
    let scratch = Scratch::new();
    let file = scratch.write("repro.cpp", REPRO);
    let written = "detail::operator+";
    let at = REPRO.find(written).unwrap() + "detail::".len();
    let defs = [(written, Ok(OverloadedOperator::Plus))];
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, REPRO, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy", "detail"]));
            let id = row(fe, at, RefRole::Redecl);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            // `Big ::legacy::detail::operator+` would parse as `Big::legacy::...`.
            assert_eq!(
                respell_admissible(&session, id, 1, target, true),
                Err(RequalReason::QualifierGlues)
            );
            FORMS.map(|form| {
                let edit = respell_namespace_declarator_admissible(&session, id, 1, target, form)
                    .unwrap_or_else(|reason| panic!("{compat} {form:?}: {reason:?}"));
                if let Some((returning, _)) = edit.trailing_return {
                    assert_eq!(&REPRO[offsets(fe, returning)], "Big");
                }
                apply_edits(REPRO, form_edits(fe, REPRO, &edit, form, (written, LEGACY)))
            })
        });
        let [unrooted, parenthesized, trailing] = &edited;
        assert!(unrooted.contains("\nBig legacy::detail::operator+(const Big &a, long b) {"));
        assert!(
            parenthesized.contains("\nBig (::legacy::detail::operator+)(const Big &a, long b) {")
        );
        assert!(
            trailing.contains("\nauto ::legacy::detail::operator+(const Big &a, long b) -> Big {")
        );
        for (index, text) in edited.iter().enumerate() {
            let label = format!("repro-{index}");
            clang(&scratch, &label, text, compat, true);
            reelaborates(&scratch, &label, text, compat, &defs, LEGACY);
        }
        // Once `acme::detail` is nominated too, the written `detail::` is
        // ambiguous and the plain rooted spelling misparses. Only the
        // parenthesized and trailing-return forms keep compiling.
        let ambiguous = |text: &str| {
            let at = text.find("\nBig ").or_else(|| text.find("\nauto ")).unwrap() + 1;
            let mut text = text.to_owned();
            text.insert_str(at, ACME);
            text
        };
        clang(&scratch, "repro-ambiguous-original", &ambiguous(REPRO), compat, false);
        let plain_rooted = REPRO.replacen(written, "::legacy::detail::operator+", 1);
        clang(&scratch, "repro-ambiguous-plain-rooted", &ambiguous(&plain_rooted), compat, false);
        for (index, text) in [parenthesized, trailing].into_iter().enumerate() {
            let label = format!("repro-ambiguous-rooted-{index}");
            clang(&scratch, &label, &ambiguous(text), compat, true);
            reelaborates(&scratch, &label, &ambiguous(text), compat, &defs, LEGACY);
        }
    }
}

#[test]
fn ambiguous_detail_operator_declarators_take_rooted_forms() {
    // [over.oper], [over.literal], [temp.fct], [namespace.udir], [basic.lookup.qual].
    let scratch = Scratch::new();
    let file = scratch.write("ambiguous.cpp", AMBIGUOUS);
    let paste = AMBIGUOUS.find("/*P*/").unwrap();
    let defs = OPERATORS.map(|(written, name, _)| (written, name));
    for compat in [19, 22] {
        let edited = parse_at_compat(&file, AMBIGUOUS, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy", "detail"]));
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
            for (written, name, returning) in OPERATORS {
                let id =
                    row(fe, AMBIGUOUS.find(written).unwrap() + "detail::".len(), RefRole::Redecl);
                let declared = ast.written_refs.declared(id).unwrap();
                assert_eq!(
                    entity(ast, declared),
                    detail_member(ast, LEGACY, operator_name(ast, name))
                );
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
                        (Unrooted, _, result) | (_, Some(_), result) => (form, result),
                        (_, None, result) => {
                            assert_eq!(result, Err(RequalReason::UnsupportedForm), "{form:?}");
                            let unrooted = respell_namespace_declarator_admissible(
                                &session, id, 1, target, Unrooted,
                            );
                            (Unrooted, unrooted)
                        }
                    };
                    let edit =
                        edit.unwrap_or_else(|r| panic!("{compat} {written} {form:?}: {r:?}"));
                    if let (Some((span, _)), Some(returning)) = (edit.trailing_return, returning) {
                        assert_eq!(&AMBIGUOUS[offsets(fe, span)], returning);
                    }
                    edits.extend(form_edits(fe, AMBIGUOUS, &edit, form, (written, LEGACY)));
                }
            }
            edits.map(|edits| apply_edits(AMBIGUOUS, edits))
        });
        assert!(
            edited[1].contains(
                "template<class T> Big (::legacy::detail::operator-)(const Big &a, T b) {"
            )
        );
        assert!(edited[2].contains(
            "template<class T> auto ::legacy::detail::operator-(const Big &a, T b) -> Big {"
        ));
        assert!(edited[2].contains("auto::legacy::detail::operator<<(Big &a, int b) -> Big & {"));
        assert!(
            edited[2]
                .contains("auto ::legacy::detail::operator\"\"_big(unsigned long long v) -> Big {")
        );
        for (index, text) in edited.iter().enumerate() {
            let label = format!("ambiguous-{index}");
            clang(&scratch, &label, text, compat, true);
            reelaborates(&scratch, &label, text, compat, &defs, LEGACY);
        }
        // The unedited definitions do not compile once `acme` is nominated.
        let original = AMBIGUOUS.replacen("/*P*/", "using namespace acme;\n", 1);
        clang(&scratch, "ambiguous-original", &original, compat, false);
    }
}

#[test]
fn rooted_operator_forms_refuse_trivia_expansion_and_class_members() {
    // [lex.phases], [over.oper], [class.mfct].
    let src = concat!(
        "namespace N {\n",
        "  struct T { T operator*(int) const; };\n",
        "  T operator+=(T &, int); T operator-=(T &, int);\n",
        "}\n",
        "#define SUBTRACT -=\n",
        "N::T N::operator /* keep */ +=(T &a, int) { return a; }\n",
        "N::T N::operator SUBTRACT(T &a, int) { return a; }\n",
        "N::T N::T::operator*(int) const { return *this; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(ast, &["N"]));
        for (spelling, reason) in [
            ("operator /* keep */", RequalReason::TriviaInExtent),
            ("operator SUBTRACT", RequalReason::InsideMacroInvocation),
        ] {
            let id = row(fe, src.rfind(spelling).unwrap(), RefRole::Redecl);
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 1, target, form),
                    Err(reason.clone()),
                    "{spelling} {form:?}"
                );
            }
        }
        // A class member's operator-function-id keeps the unrooted form only.
        let id = row(fe, src.rfind("operator*").unwrap(), RefRole::Redecl);
        assert!(respell_member_declarator_admissible(&session, id, 1, target, Unrooted).is_ok());
        for form in [ParenthesizedRooted, TrailingReturn] {
            assert_eq!(
                respell_member_declarator_admissible(&session, id, 1, target, form),
                Err(RequalReason::UnsupportedForm),
                "{form:?}"
            );
        }
    });
}

#[test]
fn in_place_rename_certifies_rooted_operator_declarators() {
    // [over.oper], [over.literal], [namespace.def], [dcl.meaning.general].
    let src = "struct Big { int v; };
namespace legacy { namespace detail {
  Big operator+(const Big &a, long b);
  Big operator\"\"_big(unsigned long long v);
} }
Big legacy::detail::operator+(const Big &a, long b) { return Big{a.v + int(b)}; }
Big legacy::detail::operator\"\"_big(unsigned long long v) { return Big{int(v)}; }
int main() {
  using namespace legacy::detail;
  return (1_big + 2L).v == 3 ? 0 : 1;
}
";
    let defs = [
        ("legacy::detail::operator+", Ok(OverloadedOperator::Plus)),
        ("legacy::detail::operator\"\"_big", Err("_big")),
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
                    let at = src.find(written).unwrap() + written.find("operator").unwrap();
                    let id = row(fe, at, RefRole::Redecl);
                    let fix =
                        respell_namespace_declarator_in_place(&session, id, &[opening], acme, form)
                            .unwrap_or_else(|r| panic!("{compat} {written} {form:?}: {r:?}"));
                    assert_eq!(&src[offsets(fe, fix.replace_namespace)], "legacy::detail::");
                    if let Some((returning, _)) = fix.declarator.trailing_return {
                        assert_eq!(&src[offsets(fe, returning)], "Big");
                    }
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
        assert!(edited[1].contains("\nBig (::acme::detail::operator+)(const Big &a, long b) {"));
        assert!(
            edited[2]
                .contains("\nauto ::acme::detail::operator\"\"_big(unsigned long long v) -> Big {")
        );
        let renamed = defs.map(|(written, name)| (&written["legacy::".len()..], name));
        for (index, text) in edited.iter().enumerate() {
            let label = format!("in-place-{index}");
            clang(&scratch, &label, text, compat, true);
            reelaborates(&scratch, &label, text, compat, &renamed, ["acme", "detail"]);
        }
    }
}
