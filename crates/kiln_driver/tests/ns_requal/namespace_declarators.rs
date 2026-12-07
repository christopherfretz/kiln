//! Apply namespace declarator forms at kept source sites in both edit views.

use super::*;
use kiln_ast::written_refs::QualLink;
use kiln_driver::{
    LanguageLinkage, LinkageLang, UnchangedDeclarator, respell_namespace_declarator_admissible,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
};

const PREFIX: &str = "template<class T> struct Box { int value; };
struct Record { int value; };
using Argument = int;
namespace types { struct Tag {}; template<class T> using Ptr = Box<T>; }
namespace legacy {}
namespace legacy::route {
  Box<int> f();
  types::Ptr<types::Tag> qualified(Argument, types::Tag);
  Record record();
  void signals(Argument, const types::Tag&, int (*)(int));
  extern int counter;
}
namespace mason::route {}
namespace plan { using namespace ::mason; }
using namespace legacy;
using namespace mason;
";

const DEFINITIONS: &str = "Box<int> legacy::route::f() { return {7}; }
types::Ptr<types::Tag>
legacy::route::qualified(Argument a, types::Tag) { return {a}; }
Record legacy::route::record() { return {17}; }
void ::legacy::route::signals(Argument a, const types::Tag&, int (*operation)(int)) {
  if (operation(a) != 9) __builtin_trap();
}
int legacy::route::counter = 21;
";

const CALLS: &str = "int main() {
  OWNER::route::signals(8, {}, +[](int n) { return n + 1; });
  return !(OWNER::route::f().value == 7 && OWNER::route::qualified(11, {}).value == 11
           && OWNER::route::record().value == 17 && OWNER::route::counter == 21);
}
";

const IDS: [&str; 5] = [
    "legacy::route::f",
    "legacy::route::qualified",
    "legacy::route::record",
    "::legacy::route::signals",
    "legacy::route::counter",
];

fn terminal(fe: &FrontEnd<'_, '_>, (file, text): (&Path, &str), written: &str) -> WrittenRefId {
    let begin = text.find(written).unwrap();
    let offset = begin + written.rfind("::").unwrap() + 2;
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != RefRole::Redecl {
                return None;
            }
            let (buffer, lo) = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo))?;
            (Path::new(fe.sm.file_name(buffer)) == file && lo as usize == offset).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing declarator {written} in {}", file.display()))
}

fn selected(fe: &FrontEnd<'_, '_>) -> (DeclId, kiln_source::Span) {
    let ast = fe.ast;
    let opening = ast
        .namespace_defs()
        .find(|d| {
            d.component_index == 0
                && d.component_count == 2
                && ast.decls.get(d.decl).name() == name(ast, "legacy")
        })
        .unwrap();
    (opening.decl, opening.name.unwrap())
}

fn prefix_len(written: &str) -> usize {
    written.rfind("::").unwrap() + 2
}

fn form_for_variable(form: MemberDeclaratorForm, id: &str) -> MemberDeclaratorForm {
    if id.ends_with("::counter") && form == TrailingReturn { ParenthesizedRooted } else { form }
}

#[test]
fn namespace_declarator_staying_candidate_applies_each_form_at_the_written_site() {
    let scratch = Scratch::new();
    let source = format!("{PREFIX}{DEFINITIONS}{}", CALLS.replace("OWNER", "legacy"));
    let file = scratch.write("main.cpp", &source);
    for compat in [19, 22] {
        parse_at_compat(&file, &source, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy", "route"]));
            let tu = NsRef::Real(ast.tu);
            let donor = ast
                .members(ns(ast, &["plan"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let paste = source.find(DEFINITIONS).unwrap();
            let placement = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
            let cf = NsCounterfactual { add: &[(tu, donor)], ..NsCounterfactual::NONE };
            let places = [(donor, placement)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert_staying_boundaries(fe, &session, &file, &source, legacy);
            let id = terminal(fe, (&file, &source), IDS[0]);
            assert_eq!(
                respell_namespace_declarator_admissible(&session, id, 2, legacy, Unrooted),
                Err(RequalReason::NoEvidence),
            );
            assert_eq!(
                respell_namespace_declarator_admissible(
                    &session,
                    id,
                    2,
                    legacy,
                    ParenthesizedRooted,
                ),
                Err(RequalReason::NoEvidence),
            );
        });

        // Use the actual added directive in this unit for the independent
        // form proofs, including the unrooted path.
        let source =
            source.replacen(DEFINITIONS, &format!("using namespace ::mason;\n{DEFINITIONS}"), 1);
        let path = scratch.write("with-directive.cpp", &source);
        let edits = parse_at_compat(&path, &source, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy", "route"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                let mut edits = Vec::new();
                for written in IDS {
                    let id = terminal(fe, (&path, &source), written);
                    let form = form_for_variable(form, written);
                    let edit =
                        respell_namespace_declarator_admissible(&session, id, 2, legacy, form)
                            .unwrap_or_else(|reason| {
                                panic!("{compat} {written} {form:?}: {reason:?}")
                            });
                    edits.extend(spelling_edits_after(
                        fe,
                        &source,
                        &edit,
                        form,
                        written,
                        prefix_len(written),
                    ));
                }
                apply_edits(&source, edits)
            })
        });
        for (index, edited) in edits.iter().enumerate() {
            clang_compile_and_check(&scratch, &format!("staying-{index}"), edited, compat, None);
        }
        let glues = source.replace("Box<int> legacy::route::f()", "Box<int> ::legacy::route::f()");
        clang_compile_and_check(&scratch, "staying-glues", &glues, compat, Some("no member named"));
        let ambiguous = source.replace("Box<int> legacy::route::f()", "Box<int> route::f()");
        clang_compile_and_check(&scratch, "staying-short", &ambiguous, compat, Some("ambiguous"));
    }
}

fn assert_staying_boundaries(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    path: &Path,
    src: &str,
    target: NsRef,
) {
    use RequalReason as R;
    let id = terminal(fe, (path, src), IDS[0]);
    let tu = NsRef::Real(fe.ast.tu);
    let first = row(fe, src.find(IDS[0]).unwrap(), RefRole::Nns);
    assert_eq!(requal_admissible(session, id, target, true), Err(R::DeclarativeRow));
    assert_eq!(requal_admissible(session, first, tu, true), Err(R::QualifierGlues));
    assert_eq!(respell_admissible(session, id, 2, target, true), Err(R::QualifierGlues));
    assert_eq!(
        respell_namespace_declarator_admissible(session, id, 1, tu, Unrooted),
        Err(R::NoEvidence)
    );
    let base = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    assert_eq!(
        respell_namespace_declarator_admissible(&base, id, 1, tu, Unrooted),
        Err(R::QualifierUnstable)
    );
    let variable = terminal(fe, (path, src), IDS[4]);
    assert_eq!(
        respell_namespace_declarator_admissible(session, variable, 2, target, TrailingReturn),
        Err(R::TrailingReturnForm)
    );
    assert_eq!(
        respell_namespace_declarator_admissible(
            &base,
            terminal(fe, (path, src), IDS[3]),
            0,
            tu,
            Unrooted,
        )
        .unwrap()
        .namespace_prefix,
        Vec::<Symbol>::new(),
    );
}

#[test]
fn namespace_declarator_forms_apply_to_an_included_definition_after_renaming_its_openings() {
    let scratch = Scratch::new();
    let definitions = scratch.write("written.hpp", DEFINITIONS);
    let main = format!("{PREFIX}#include \"written.hpp\"\n{}", CALLS.replace("OWNER", "legacy"));
    let file = scratch.write("main.cpp", &main);
    for compat in [19, 22] {
        let variants = parse_at_compat(&file, &main, compat, |fe, _, _| {
            let ast = fe.ast;
            let root = ast.symbols().intern("changed");
            let (opening, name_span) = selected(fe);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = terminal(fe, (&definitions, DEFINITIONS), IDS[0]);
            assert_eq!(
                respell_out_of_line_in_place(&session, id, &[opening], root),
                Err(RequalReason::QualifierGlues)
            );
            let QualLink::Entry(qualifier) = ast.written_refs.get(id).qualifier.link() else {
                panic!("expected the written namespace qualifier");
            };
            assert_eq!(
                respell_out_of_line_in_place(&session, qualifier, &[opening], root),
                Err(RequalReason::DeclarativeRow)
            );
            let variable = terminal(fe, (&definitions, DEFINITIONS), IDS[4]);
            assert_eq!(
                respell_namespace_declarator_in_place(
                    &session,
                    variable,
                    &[opening],
                    root,
                    TrailingReturn
                ),
                Err(RequalReason::TrailingReturnForm)
            );
            let renamed = apply_edits(&main, vec![(offsets(fe, name_span), "changed".to_owned())]);
            [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                let mut edits = Vec::new();
                for written in IDS {
                    let id = terminal(fe, (&definitions, DEFINITIONS), written);
                    let form = form_for_variable(form, written);
                    let edit =
                        respell_namespace_declarator_in_place(&session, id, &[opening], root, form)
                            .unwrap_or_else(|reason| {
                                panic!("{compat} {written} {form:?}: {reason:?}")
                            });
                    assert_eq!(offsets(fe, edit.replace_namespace).len(), prefix_len(written));
                    edits.extend(spelling_edits_after(
                        fe,
                        DEFINITIONS,
                        &edit.declarator,
                        form,
                        written,
                        prefix_len(written),
                    ));
                }
                (
                    renamed
                        .replace("legacy::route::", "changed::route::")
                        .replace("\"written.hpp\"", "\"edited.hpp\""),
                    apply_edits(DEFINITIONS, edits),
                )
            })
        });
        for (index, (main, edited)) in variants.iter().enumerate() {
            scratch.write("edited.hpp", edited);
            clang_compile_and_check(&scratch, &format!("in-place-{index}"), main, compat, None);
        }
    }
}

#[test]
fn namespace_declarator_refuses_a_macro_boundary_and_a_changed_trailing_binding() {
    let forms = [Unrooted, ParenthesizedRooted, TrailingReturn];
    let scratch = Scratch::new();
    let shadow = "template<class T> struct Box {};
namespace legacy::route {
  template<class T> struct Box {};
  ::Box<int> f();
}
Box<int> legacy::route::f() { return {}; }
int main() {}
";
    let macro_case = "using Result = int;
namespace legacy::route { Result f(); }
#define Result(...) bad_macro
Result legacy::route::f() { return 7; }
int main() { return legacy::route::f() != 7; }
";
    for (scenario, source) in [("shadow", shadow), ("macro", macro_case)] {
        let file = scratch.write(&format!("{scenario}.cpp"), source);
        for compat in [19, 22] {
            parse_at_compat(&file, source, compat, |fe, _, _| {
                let ast = fe.ast;
                let target = NsRef::Real(ns(ast, &["legacy", "route"]));
                let id = terminal(fe, (&file, source), IDS[0]);
                let (opening, _) = selected(fe);
                let fresh = ast.symbols().intern("fresh");
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let refusal = match scenario {
                    "macro" => RequalReason::QualifierIsMacro(ast.symbols().intern("Result")),
                    _ => RequalReason::TrailingReturnLookup,
                };
                let expected = if scenario == "macro" {
                    [Ok(()), Err(refusal), Err(refusal)]
                } else {
                    [Ok(()), Ok(()), Err(refusal)]
                };
                for (form, expected) in forms.into_iter().zip(expected) {
                    assert_eq!(
                        respell_namespace_declarator_admissible(&session, id, 2, target, form)
                            .map(|_| ()),
                        expected,
                        "{scenario} {form:?}",
                    );
                    assert_eq!(
                        respell_namespace_declarator_in_place(
                            &session,
                            id,
                            &[opening],
                            fresh,
                            form
                        )
                        .map(|_| ()),
                        expected,
                        "{scenario} {form:?}",
                    );
                }
            });
        }
    }
    for compat in [19, 22] {
        let after =
            shadow.replace("Box<int> legacy::route::f()", "auto ::legacy::route::f() -> Box<int>");
        clang_compile_and_check(&scratch, "trailing-shadow", &after, compat, Some("return type"));
        let after =
            macro_case.replace("Result legacy::route::f()", "Result (::legacy::route::f)()");
        clang_compile_and_check(&scratch, "parentheses-macro", &after, compat, Some("bad_macro"));
    }
}

#[test]
fn namespace_declarator_in_place_distinguishes_an_unrooted_shadow() {
    let scratch = Scratch::new();
    let source = "namespace preexisting { namespace fresh {} }
using namespace preexisting;
namespace legacy::route { int f(); }
int legacy::route::f() { return 17; }
int main() { return legacy::route::f() != 17; }
";
    let path = scratch.write("root-shadow.cpp", source);
    for compat in [19, 22] {
        let applied = parse_at_compat(&path, source, compat, |fe, _, _| {
            let (opening, name_span) = selected(fe);
            let fresh = fe.interner.intern("fresh");
            let id = terminal(fe, (&path, source), IDS[0]);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_namespace_declarator_in_place(&session, id, &[opening], fresh, Unrooted),
                Err(RequalReason::QualifierUnstable)
            );
            let edit = respell_namespace_declarator_in_place(
                &session,
                id,
                &[opening],
                fresh,
                ParenthesizedRooted,
            )
            .unwrap();
            let mut edits = spelling_edits_after(
                fe,
                source,
                &edit.declarator,
                ParenthesizedRooted,
                IDS[0],
                prefix_len(IDS[0]),
            );
            edits.push((offsets(fe, name_span), "fresh".to_owned()));
            apply_edits(source, edits)
                .replace("return legacy::route::f()", "return ::fresh::route::f()")
        });
        clang_compile_and_check(&scratch, "root-shadow-applied", &applied, compat, None);
        let after = applied.replace("(::fresh::route::f)()", "fresh::route::f()");
        clang_compile_and_check(&scratch, "unrooted-shadow", &after, compat, Some("ambiguous"));
    }
}

#[test]
fn namespace_declarator_in_place_refuses_a_trailing_qualifier_into_the_renamed_opening() {
    let scratch = Scratch::new();
    let source = "namespace legacy { template<class T> struct Box {}; }
namespace legacy::route { legacy::Box<int> f(); }
legacy::Box<int> legacy::route::f() { return {}; }
int main() {}
";
    let file = scratch.write("renamed-return.cpp", source);
    for compat in [19, 22] {
        parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let chosen = ast
                .namespace_defs()
                .filter(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .map(|d| d.decl)
                .collect::<Vec<_>>();
            assert_eq!(chosen.len(), 2);
            let id = terminal(fe, (&file, source), IDS[0]);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_namespace_declarator_in_place(
                    &session,
                    id,
                    &chosen,
                    fe.interner.intern("fresh"),
                    TrailingReturn
                ),
                Err(RequalReason::TrailingReturnLookup),
            );
        });
        let after = source.replace("namespace legacy", "namespace fresh").replace(
            "legacy::Box<int> legacy::route::f()",
            "auto ::fresh::route::f() -> legacy::Box<int>",
        );
        let after = after.replace("route { legacy::Box<int>", "route { fresh::Box<int>");
        clang_compile_and_check(
            &scratch,
            "changed-return-namespace",
            &after,
            compat,
            Some("legacy"),
        );
    }
}

fn unqualified_redecl(
    fe: &FrontEnd<'_, '_>,
    file: &Path,
    source: &str,
    needle: &str,
    name_in_needle: &str,
) -> WrittenRefId {
    let base = source.rfind(needle).unwrap_or_else(|| panic!("missing {needle}"));
    let offset = base + needle.find(name_in_needle).unwrap();
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != RefRole::Redecl {
                return None;
            }
            let (buffer, lo) = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo))?;
            (Path::new(fe.sm.file_name(buffer)) == file && lo as usize == offset).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing unqualified Redecl {name_in_needle} in {needle}"))
}

fn legacy_decl_named(fe: &FrontEnd<'_, '_>, ident: &str) -> DeclId {
    let ast = fe.ast;
    let legacy_ns = ns(ast, &["legacy"]);
    ast.lookup_local(legacy_ns, name(ast, ident))
        .iter()
        .next()
        .unwrap_or_else(|| panic!("missing legacy::{ident}"))
}

/// WP-4731: all five positive C-language-linkage repros certify as
/// `"unchanged: C language linkage"` with a verbatim `LanguageLinkageRecord`
/// across all declarator forms (`Unrooted`, `ParenthesizedRooted`,
/// `TrailingReturn`), keep-as-written `respell_admissible`, and
/// `respell_namespace_declarator_in_place`, with `clang++-19` and `clang++-22`
/// compile+run oracles on the edited TUs.
#[test]
fn c_language_linkage_positive_repros_certify_unchanged_across_forms_and_oracles() {
    let cases = [
        (
            "anon-fn",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             namespace { extern \"C\" int c_fn(int x) { return x; } }\n\
             int main() { return legacy::c_fn(7) == 7 ? 0 : 1; }\n",
            "int c_fn(int x) { return x; }",
            "c_fn",
            true,
        ),
        (
            "nested-c",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             extern \"C\" { extern \"C\" { int c_fn(int x) { return x; } } }\n\
             int main() { return legacy::c_fn(7) == 7 ? 0 : 1; }\n",
            "int c_fn(int x) { return x; }",
            "c_fn",
            false,
        ),
        (
            "cxx-then-c",
            "namespace legacy { extern \"C\" int c_fn(int); }\n\
             extern \"C++\" { extern \"C\" int c_fn(int) { return 0; } }\n\
             int main() { return legacy::c_fn(7); }\n",
            "int c_fn(int) { return 0; }",
            "c_fn",
            true,
        ),
        (
            "file-hook",
            "namespace legacy { extern \"C\" int c_hook(); }\n\
             extern \"C\" int c_hook() { return 0; }\n\
             int main() { return legacy::c_hook(); }\n",
            "int c_hook() { return 0; }",
            "c_hook",
            true,
        ),
        (
            "braced-var",
            "namespace legacy { extern \"C\" { extern int c_var; } }\n\
             extern \"C\" { int c_var = 1; }\n\
             int main() { return legacy::c_var == 1 ? 0 : 1; }\n",
            "int c_var = 1;",
            "c_var",
            false,
        ),
    ];

    let scratch = Scratch::new();
    for (label, source, needle, ident, expected_braceless) in cases {
        assert_positive_c_linkage_case(&scratch, label, source, needle, ident, expected_braceless);
    }
}

fn assert_positive_c_linkage_case(
    scratch: &Scratch,
    label: &str,
    source: &str,
    needle: &str,
    ident: &str,
    expected_braceless: bool,
) {
    let file = scratch.write(&format!("c-link-{label}.cpp"), source);
    for compat in [19, 22] {
        parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let legacy_decl = legacy_decl_named(fe, ident);
            let acme_sym = ast.symbols().intern("acme");
            let new_ns = [NewNs { parent: tu, name: acme_sym, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let id = unqualified_redecl(fe, &file, source, needle, ident);
            let kept_decl = ast.written_refs.declared(id).unwrap();
            let expected_record = session.language_linkage_record(kept_decl);
            assert_eq!(expected_record, ast.language_linkage_record(kept_decl), "{label}");
            assert_eq!(expected_record.linkage, LanguageLinkage::C, "{label}");
            assert_eq!(expected_record.lexical_spec, Some(LinkageLang::C), "{label}");
            assert!(expected_record.linkage_spec.is_some(), "{label}");
            assert_eq!(expected_record.braceless, expected_braceless, "{label}");
            assert!(expected_record.all_redecls_c_linkage, "{label}");

            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let edit =
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form)
                        .unwrap_or_else(|e| panic!("{label} c{compat} {form:?}: {e:?}"));
                assert!(edit.is_unchanged(), "{label} {form:?}");
                assert!(edit.namespace_prefix.is_empty(), "{label} {form:?}");
                assert_eq!(edit.trailing_return, None, "{label} {form:?}");
                assert_eq!(edit.declarator_id, ast.written_refs.get(id).range, "{label}");
                let cert = edit.unchanged.expect("typed unchanged certificate");
                assert_eq!(cert, UnchangedDeclarator::CLanguageLinkage(expected_record));
                assert_eq!(cert.label(), "unchanged: C language linkage");
                assert_eq!(cert.to_string(), "unchanged: C language linkage");
                assert_eq!(cert.linkage_record(), expected_record);
            }

            assert_eq!(
                respell_namespace_declarator_admissible(&session, id, 1, NsRef::New(0), Unrooted),
                Err(RequalReason::UnsupportedForm),
                "{label}"
            );
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]), "{label}");
            assert!(respell_admissible(&session, id, 0, NsRef::New(0), true).is_err(), "{label}");

            let opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let in_place =
                    respell_namespace_declarator_in_place(&base, id, &[opening], acme_sym, form)
                        .unwrap_or_else(|e| panic!("in_place {label} c{compat} {form:?}: {e:?}"));
                assert_eq!(
                    in_place.declarator.unchanged,
                    Some(UnchangedDeclarator::CLanguageLinkage(expected_record)),
                    "{label} {form:?}"
                );
                assert_eq!(in_place.replace_namespace.lo, in_place.replace_namespace.hi, "{label}");
            }
        });

        let edited =
            source.replacen("namespace legacy", "namespace acme", 1).replace("legacy::", "acme::");
        clang_compile_and_check(scratch, &format!("c-link-{label}"), &edited, compat, None);
    }
}

/// WP-4731: inner `extern "C++"` blocks and class members inside `extern "C"`
/// (`[dcl.link]/4`) must never certify as `"unchanged: C language linkage"`.
#[test]
fn c_language_linkage_refuses_inner_cxx_and_class_member() {
    let scratch = Scratch::new();

    let inner_cxx = "namespace legacy { extern \"C\" { extern \"C++\" { int f(int x); } } }\n\
                     namespace legacy { extern \"C\" { extern \"C++\" { int f(int x) { return x; } } } }\n\
                     int main() { return legacy::f(0); }\n";
    let file = scratch.write("neg-inner-cxx.cpp", inner_cxx);
    for compat in [19, 22] {
        parse_at_compat(&file, inner_cxx, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let id = unqualified_redecl(fe, &file, inner_cxx, "int f(int x) { return x; }", "f");
            let decl = ast.written_refs.declared(id).unwrap();
            let first = ast.first(decl);
            let acme = ast.symbols().intern("acme");
            let new_ns = [NewNs { parent: tu, name: acme, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), first)],
                remove: &[(legacy_ns, first)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let rec = session.language_linkage_record(decl);
            assert_eq!(rec.linkage, LanguageLinkage::Cxx);
            assert_eq!(rec.lexical_spec, Some(LinkageLang::Cxx));
            assert!(!rec.all_redecls_c_linkage);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert!(
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form)
                        .is_err(),
                    "inner extern \"C++\" must refuse ({form:?})"
                );
            }
        });
        let bad = inner_cxx
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::f", "acme::f");
        clang_compile_and_check(&scratch, "neg-inner-cxx-broken", &bad, compat, Some("undefined"));
    }

    let member_in_c = "extern \"C\" {\n\
                       namespace legacy { struct S { int m(int x); }; }\n\
                       int legacy::S::m(int x) { return x; }\n\
                       }\n\
                       int main() { legacy::S s; return s.m(0); }\n";
    let file = scratch.write("neg-member-in-c.cpp", member_in_c);
    for compat in [19, 22] {
        parse_at_compat(&file, member_in_c, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let id = unqualified_redecl(fe, &file, member_in_c, "legacy::S::m(int x)", "m");
            let decl = ast.written_refs.declared(id).unwrap();
            let rec = ast.language_linkage_record(decl);
            assert_eq!(rec.linkage, LanguageLinkage::Cxx);
            assert_eq!(rec.lexical_spec, Some(LinkageLang::C));
            assert!(!rec.all_redecls_c_linkage);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert!(
                    respell_namespace_declarator_admissible(&session, id, 0, tu, form).is_err(),
                    "member inside extern \"C\" must refuse ({form:?})"
                );
            }
        });
    }
}

/// WP-4731: `static` / internal-linkage unnamed-namespace variables
/// (`[dcl.link]/4, /6`) must never certify unchanged.
#[test]
fn c_language_linkage_refuses_internal_linkage_vars() {
    let scratch = Scratch::new();
    let cases = [
        (
            "static-in-c",
            "extern \"C\" { static int s_var = 1; extern int s_var; }\n\
             int main() { return s_var - 1; }\n",
            "extern int s_var;",
            "s_var",
        ),
        (
            "static-fn-in-c",
            "extern \"C\" { static int s_fn(int); static int s_fn(int x) { return x; } }\n\
             int main() { return s_fn(0); }\n",
            "static int s_fn(int x) { return x; }",
            "s_fn",
        ),
        (
            "anon-plain-var",
            "namespace { extern int a_var; int a_var = 1; }\n\
             int main() { return a_var - 1; }\n",
            "int a_var = 1;",
            "a_var",
        ),
        (
            "anon-const-in-c",
            "namespace { extern \"C\" { const int c_const = 1; extern const int c_const; } }\n\
             int main() { return c_const - 1; }\n",
            "extern const int c_const;",
            "c_const",
        ),
    ];
    for (label, src, needle, ident) in cases {
        let file = scratch.write(&format!("neg-{label}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let id = unqualified_redecl(fe, &file, src, needle, ident);
                let decl = ast.written_refs.declared(id).unwrap();
                let rec = ast.language_linkage_record(decl);
                assert!(!rec.all_redecls_c_linkage, "{label}: {rec:?}");
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    assert!(
                        respell_namespace_declarator_admissible(&session, id, 0, tu, form).is_err(),
                        "{label} must refuse ({form:?})"
                    );
                }
            });
        }
    }
    let anon_const_cross = "namespace acme { extern \"C\" { extern const int c_const; } }\n\
                            namespace { extern \"C\" { const int c_const = 1; } }\n\
                            int main() { return acme::c_const - 1; }\n";
    for compat in [19, 22] {
        clang_compile_and_check(
            &scratch,
            "neg-anon-const-cross",
            anon_const_cross,
            compat,
            Some("undefined"),
        );
    }
}

/// WP-4731: templates and explicit specializations declared under
/// `extern "C" { extern "C++" { ... } }` (`[dcl.link]/4`) reach the template
/// and specialization exclusions in `decl_has_own_c_language_linkage` and
/// never certify unchanged.
#[test]
fn c_language_linkage_refuses_templates_and_explicit_specializations() {
    let scratch = Scratch::new();
    let cases = [
        (
            "template-fn",
            "namespace legacy { extern \"C\" { extern \"C++\" { template<class T> T tpl(T x); } } }\n\
             namespace legacy { extern \"C\" { extern \"C++\" { template<class T> T tpl(T x) { return x; } } } }\n\
             int main() { return legacy::tpl(0); }\n",
            "T tpl(T x) { return x; }",
            "tpl",
            false,
        ),
        (
            "template-explicit-spec",
            "namespace legacy {\n\
               extern \"C\" {\n\
                 extern \"C++\" {\n\
                   template<class T> T tpl(T x);\n\
                   template<> int tpl<int>(int x);\n\
                   template<> int tpl<int>(int x) { return x; }\n\
                 }\n\
               }\n\
             }\n\
             int main() { return legacy::tpl<int>(0); }\n",
            "int tpl<int>(int x) { return x; }",
            "tpl",
            true,
        ),
    ];
    for (label, src, needle, ident, is_spec) in cases {
        let file = scratch.write(&format!("neg-{label}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let id = if is_spec {
                    let offset = src.rfind(needle).unwrap() + needle.find(ident).unwrap();
                    row(fe, offset, RefRole::SpecTarget)
                } else {
                    unqualified_redecl(fe, &file, src, needle, ident)
                };
                let decl = ast.written_refs.declared(id).unwrap();
                if is_spec {
                    assert!(ast.spec_info(decl).is_some(), "{label} must reach spec_info check");
                } else {
                    assert!(
                        ast.described_template(decl).is_some(),
                        "{label} must reach described_template check"
                    );
                }
                assert!(!ast.decl_has_own_c_language_linkage(decl), "{label}");
                assert!(!ast.language_linkage_record(decl).all_redecls_c_linkage, "{label}");
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    assert!(
                        respell_namespace_declarator_admissible(&session, id, 0, tu, form).is_err(),
                        "{label} must refuse ({form:?})"
                    );
                }
            });
        }
    }
}

/// WP-4731: a redeclaration chain where even one declaration lacks its own
/// `extern "C"` context must refuse certification.
#[test]
fn c_language_linkage_refuses_mixed_linkage_redecl_chain() {
    let scratch = Scratch::new();
    let mixed = "namespace legacy { extern \"C\" int c_mix(int x); }\n\
                 namespace legacy { int c_mix(int x) { return x; } }\n\
                 int main() { return legacy::c_mix(0); }\n";
    let file = scratch.write("neg-mixed.cpp", mixed);
    for compat in [19, 22] {
        parse_at_compat(&file, mixed, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let id =
                unqualified_redecl(fe, &file, mixed, "int c_mix(int x) { return x; }", "c_mix");
            let decl = ast.written_refs.declared(id).unwrap();
            let first = ast.first(decl);
            let acme = ast.symbols().intern("acme");
            let new_ns = [NewNs { parent: tu, name: acme, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), first)],
                remove: &[(legacy_ns, first)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(!session.language_linkage_record(first).all_redecls_c_linkage);
            assert!(!session.language_linkage_record(decl).all_redecls_c_linkage);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert!(
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form)
                        .is_err(),
                    "mixed-linkage redecl chain must refuse ({form:?})"
                );
            }
            let first_opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert!(
                respell_namespace_declarator_in_place(&base, id, &[first_opening], acme, Unrooted)
                    .is_err(),
                "in-place mixed-linkage redecl chain must refuse"
            );
        });
        let broken = mixed
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::c_mix", "acme::c_mix");
        clang_compile_and_check(&scratch, "neg-mixed-broken", &broken, compat, Some("undefined"));
    }
}

/// WP-4731: counterfactual conflict check — moving a C-linkage declaration
/// into a target namespace holding a same-name C++-linkage function, overload,
/// or variable MUST refuse with `QualifierUnstable`.
#[test]
fn c_language_linkage_refuses_target_namespace_cxx_conflicts() {
    let scratch = Scratch::new();
    let target_conflicts = [
        (
            "cxx-void-same-param",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             namespace acme { void c_fn(int); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             int main() { return legacy::c_fn(0); }\n",
            "int c_fn(int x) { return x; }",
            "c_fn",
            Some("cannot be overloaded"),
        ),
        (
            "cxx-same-sig",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             namespace acme { extern \"C++\" int c_fn(int); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             int main() { return legacy::c_fn(0); }\n",
            "int c_fn(int x) { return x; }",
            "c_fn",
            Some("different language linkage"),
        ),
        (
            "cxx-overload-after",
            "namespace legacy { extern \"C\" int c_fn(int x); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             namespace acme { int c_fn(double); }\n\
             int main() { return legacy::c_fn(0); }\n",
            "int c_fn(int x) { return x; }",
            "c_fn",
            None,
        ),
        (
            "cxx-var-conflict",
            "namespace acme { int c_var = 2; }\n\
             namespace legacy { extern \"C\" { extern int c_var; } }\n\
             extern \"C\" { int c_var = 1; }\n\
             int main() { return legacy::c_var - 1; }\n",
            "int c_var = 1;",
            "c_var",
            Some("different language linkage"),
        ),
    ];

    for (label, source, needle, ident, expected_clang_err) in target_conflicts {
        let file = scratch.write(&format!("conflict-{label}.cpp"), source);
        for compat in [19, 22] {
            parse_at_compat(&file, source, compat, |fe, _, _| {
                let ast = fe.ast;
                let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
                let acme_ns = NsRef::Real(ns(ast, &["acme"]));
                let legacy_decl = legacy_decl_named(fe, ident);
                let cf = NsCounterfactual {
                    add: &[(acme_ns, legacy_decl)],
                    remove: &[(legacy_ns, legacy_decl)],
                    ..NsCounterfactual::NONE
                };
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let id = unqualified_redecl(fe, &file, source, needle, ident);
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    assert_eq!(
                        respell_namespace_declarator_admissible(&session, id, 0, acme_ns, form),
                        Err(RequalReason::QualifierUnstable),
                        "{label} c{compat} {form:?}"
                    );
                }
                assert_eq!(
                    respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} keep-as-written"
                );
            });
            if let Some(err) = expected_clang_err {
                let edited = source
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::", "acme::");
                clang_compile_and_check(
                    &scratch,
                    &format!("conflict-{label}"),
                    &edited,
                    compat,
                    Some(err),
                );
            }
        }
    }
}

/// WP-4731: a global-scope C++-linkage function makes an unnamed-namespace
/// `extern "C"` function ambiguous and must refuse with `QualifierUnstable`.
#[test]
fn c_language_linkage_refuses_global_cxx_ambiguity_with_anon_c_fn() {
    let scratch = Scratch::new();
    let anon_global_conflict = "int c_fn(int);\n\
                                namespace legacy { extern \"C\" int c_fn(int x); }\n\
                                namespace { extern \"C\" int c_fn(int x) { return x; } }\n\
                                int main() { return legacy::c_fn(0); }\n";
    let file = scratch.write("conflict-anon-global.cpp", anon_global_conflict);
    for compat in [19, 22] {
        parse_at_compat(&file, anon_global_conflict, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let legacy_decl = legacy_decl_named(fe, "c_fn");
            let acme = ast.symbols().intern("acme");
            let new_ns = [NewNs { parent: tu, name: acme, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let id = unqualified_redecl(
                fe,
                &file,
                anon_global_conflict,
                "int c_fn(int x) { return x; }",
                "c_fn",
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 0, NsRef::New(0), form),
                    Err(RequalReason::QualifierUnstable),
                    "anon-global c{compat} {form:?}"
                );
            }
        });
        let ambig = anon_global_conflict
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::c_fn(0)", "c_fn(0)");
        clang_compile_and_check(
            &scratch,
            "conflict-anon-global",
            &ambig,
            compat,
            Some("ambiguous"),
        );
    }
}

/// WP-4731: `respell_namespace_declarator_in_place` certifies only definitions,
/// refusing non-defining unqualified C-linkage redeclarations with
/// `UnsupportedForm`.
#[test]
fn c_language_linkage_in_place_refuses_non_defining_redecl() {
    let scratch = Scratch::new();
    let src = "namespace legacy { extern \"C\" int c_fn(int x); }\n\
               extern \"C\" int c_fn(int x);\n\
               extern \"C\" int c_fn(int x) { return x; }\n\
               int main() { return legacy::c_fn(0); }\n";
    let file = scratch.write("in-place-non-def.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let acme_sym = ast.symbols().intern("acme");
            let opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let non_def_id =
                unqualified_redecl(fe, &file, src, "extern \"C\" int c_fn(int x);", "c_fn");
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &base,
                        non_def_id,
                        &[opening],
                        acme_sym,
                        form,
                    ),
                    Err(RequalReason::UnsupportedForm),
                    "non-defining redecl c{compat} {form:?}"
                );
            }
        });
    }
}

/// WP-4731: merging C-language-linkage function declarations from distinct
/// original scopes that both carry default arguments (`[dcl.fct.default]/4`)
/// MUST refuse across all declarator forms, keep-as-written `respell_admissible`,
/// and call-site `respell_admissible` (`partial_move`), while clang++-19 and
/// clang++-22 accept the original TU and reject the edited TU.
#[test]
fn c_language_linkage_refuses_default_arg_scope_merge() {
    let scratch = Scratch::new();
    let both_defaults = "namespace acme { extern \"C\" int c_fn(int x = 1); }\n\
                         namespace legacy { extern \"C\" int c_fn(int x = 2); }\n\
                         extern \"C\" int c_fn(int x) { return x; }\n\
                         int main() { return legacy::c_fn() + acme::c_fn() - 3; }\n";
    let file = scratch.write("merge-both-defaults.cpp", both_defaults);
    for compat in [19, 22] {
        clang_compile_and_check(&scratch, "merge-both-defaults-orig", both_defaults, compat, None);
        let edited = both_defaults
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::", "acme::");
        clang_compile_and_check(
            &scratch,
            "merge-both-defaults-edited",
            &edited,
            compat,
            Some("redefinition of default argument"),
        );

        parse_at_compat(&file, both_defaults, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let acme_ns = NsRef::Real(ns(ast, &["acme"]));
            let legacy_decl = legacy_decl_named(fe, "c_fn");
            let cf = NsCounterfactual {
                add: &[(acme_ns, legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let def_id = unqualified_redecl(
                fe,
                &file,
                both_defaults,
                "int c_fn(int x) { return x; }",
                "c_fn",
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, def_id, 0, acme_ns, form),
                    Err(RequalReason::QualifierUnstable),
                    "both-defaults c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "both-defaults c{compat} keep-as-written"
            );
            // Counterfactual lookup on the call site `legacy::c_fn()` also refuses
            // because `partial_move` rejects merging distinct default-arg scopes.
            let call_id = row(
                fe,
                both_defaults.find("legacy::c_fn()").unwrap() + "legacy::".len(),
                RefRole::Expr,
            );
            assert!(
                respell_admissible(&session, call_id, 1, acme_ns, false).is_err(),
                "both-defaults c{compat} call site must refuse"
            );
        });
    }
}

/// WP-4731: single-side default-argument merges and inline-namespace
/// transparent merges into `acme` refuse across all declarator forms and
/// keep-as-written `respell_admissible`.
#[test]
fn c_language_linkage_refuses_single_and_inline_default_arg_merges() {
    let scratch = Scratch::new();
    let single_and_inline = [
        (
            "moved-has-default",
            "namespace acme { extern \"C\" int c_fn(int x); }\n\
             namespace legacy { extern \"C\" int c_fn(int x = 2); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             int main() { return legacy::c_fn() + acme::c_fn(1) - 3; }\n",
        ),
        (
            "dest-has-default",
            "namespace acme { extern \"C\" int c_fn(int x = 1); }\n\
             namespace legacy { extern \"C\" int c_fn(int x); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             int main() { return legacy::c_fn(2) + acme::c_fn() - 3; }\n",
        ),
        (
            "inline-dest-default",
            "namespace acme { inline namespace v1 { extern \"C\" int c_fn(int x = 1); } }\n\
             namespace legacy { extern \"C\" int c_fn(int x = 2); }\n\
             extern \"C\" int c_fn(int x) { return x; }\n\
             int main() { return legacy::c_fn() + acme::c_fn() - 3; }\n",
        ),
    ];
    for (label, source) in single_and_inline {
        let file = scratch.write(&format!("merge-{label}.cpp"), source);
        for compat in [19, 22] {
            parse_at_compat(&file, source, compat, |fe, _, _| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
                let acme_ns = NsRef::Real(ns(ast, &["acme"]));
                let legacy_decl = legacy_decl_named(fe, "c_fn");
                let cf = NsCounterfactual {
                    add: &[(acme_ns, legacy_decl)],
                    remove: &[(legacy_ns, legacy_decl)],
                    ..NsCounterfactual::NONE
                };
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let def_id =
                    unqualified_redecl(fe, &file, source, "int c_fn(int x) { return x; }", "c_fn");
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    assert_eq!(
                        respell_namespace_declarator_admissible(&session, def_id, 0, acme_ns, form),
                        Err(RequalReason::QualifierUnstable),
                        "{label} c{compat} {form:?}"
                    );
                }
                assert_eq!(
                    respell_admissible(&session, def_id, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} keep-as-written"
                );
            });
        }
    }
}

/// WP-4731: moving two C-linkage declarations with default arguments from
/// distinct original scopes into one fresh destination namespace refuses.
#[test]
fn c_language_linkage_refuses_two_moved_default_arg_merge() {
    let scratch = Scratch::new();
    let two_moved = "namespace legacy1 { extern \"C\" int c_fn(int x = 1); }\n\
                     namespace legacy2 { extern \"C\" int c_fn(int x = 2); }\n\
                     extern \"C\" int c_fn(int x) { return x; }\n\
                     int main() { return legacy1::c_fn() + legacy2::c_fn() - 3; }\n";
    let file = scratch.write("merge-two-moved.cpp", two_moved);
    for compat in [19, 22] {
        parse_at_compat(&file, two_moved, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let l1_ns = ns(ast, &["legacy1"]);
            let l2_ns = ns(ast, &["legacy2"]);
            let d1 = ast.lookup_local(l1_ns, name(ast, "c_fn")).iter().next().unwrap();
            let d2 = ast.lookup_local(l2_ns, name(ast, "c_fn")).iter().next().unwrap();
            let acme_sym = ast.symbols().intern("acme");
            let new_ns = [NewNs { parent: tu, name: acme_sym, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), d1), (NsRef::New(0), d2)],
                remove: &[(NsRef::Real(l1_ns), d1), (NsRef::Real(l2_ns), d2)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let def_id =
                unqualified_redecl(fe, &file, two_moved, "int c_fn(int x) { return x; }", "c_fn");
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(
                        &session,
                        def_id,
                        0,
                        NsRef::New(0),
                        form
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "two-moved c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "two-moved c{compat} keep-as-written"
            );
        });
    }
}

/// WP-4731: merging same-entity C-linkage declarations with NO default
/// arguments in either merged scope certifies unchanged and runs cleanly under
/// both clang++-19 and clang++-22.
#[test]
fn c_language_linkage_allows_no_default_arg_scope_merge() {
    let scratch = Scratch::new();
    let no_defaults = "namespace acme { extern \"C\" int c_fn(int x); }\n\
                       namespace legacy { extern \"C\" int c_fn(int x); }\n\
                       extern \"C\" int c_fn(int x) { return x; }\n\
                       int main() { return legacy::c_fn(1) + acme::c_fn(2) - 3; }\n";
    let file = scratch.write("merge-no-defaults.cpp", no_defaults);
    for compat in [19, 22] {
        parse_at_compat(&file, no_defaults, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let acme_ns = NsRef::Real(ns(ast, &["acme"]));
            let legacy_decl = legacy_decl_named(fe, "c_fn");
            let cf = NsCounterfactual {
                add: &[(acme_ns, legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let def_id =
                unqualified_redecl(fe, &file, no_defaults, "int c_fn(int x) { return x; }", "c_fn");
            let kept_decl = ast.written_refs.declared(def_id).unwrap();
            let expected_record = session.language_linkage_record(kept_decl);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let edit =
                    respell_namespace_declarator_admissible(&session, def_id, 0, acme_ns, form)
                        .unwrap_or_else(|e| panic!("no-defaults c{compat} {form:?}: {e:?}"));
                assert_eq!(
                    edit.unchanged,
                    Some(UnchangedDeclarator::CLanguageLinkage(expected_record)),
                    "no-defaults c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&session, def_id, 0, tu, false),
                Ok(vec![]),
                "no-defaults c{compat} keep-as-written"
            );
        });
        let edited = no_defaults
            .replacen("namespace legacy", "namespace acme", 1)
            .replace("legacy::", "acme::");
        clang_compile_and_check(&scratch, "merge-no-defaults-edited", &edited, compat, None);
    }
}

/// WP-4731: splitting a C-language-linkage function whose redeclarations
/// accumulate default arguments in one namespace (`[dcl.fct.default]/4`) MUST
/// refuse across all paths — counterfactual partial move, `with_retained_openings`,
/// `respell_namespace_declarator_in_place`, and keep-as-written `respell_admissible`.
#[test]
fn c_language_linkage_refuses_split_same_scope_default_args() {
    let scratch = Scratch::new();
    let src = "namespace legacy { extern \"C\" int c_fn(int a, int b = 3); }\n\
               namespace legacy { extern \"C\" int c_fn(int a = 2, int b) { return a + b; } }\n\
               int main() { return legacy::c_fn() == 5 ? 0 : 1; }\n";
    let file = scratch.write("split-same-scope-defaults.cpp", src);

    for compat in [19, 22] {
        clang_compile_and_check(&scratch, "split-same-scope-defaults-orig", src, compat, None);
        let edited = src.replacen("namespace legacy", "namespace acme", 1);
        clang_compile_and_check(
            &scratch,
            "split-same-scope-defaults-edited",
            &edited,
            compat,
            Some("missing default argument"),
        );

        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let acme_sym = ast.symbols().intern("acme");
            let pp = fe.pp.record().unwrap();
            let first_opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let def_id = unqualified_redecl(
                fe,
                &file,
                src,
                "int c_fn(int a = 2, int b) { return a + b; }",
                "c_fn",
            );
            let first_decl = ast.first(ast.written_refs.declared(def_id).unwrap());
            let call_id =
                row(fe, src.find("legacy::c_fn()").unwrap() + "legacy::".len(), RefRole::Expr);

            // (a) Counterfactual partial move of the first declaration into new `acme`.
            let new_ns = [NewNs { parent: tu, name: acme_sym, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), first_decl)],
                remove: &[(legacy_ns, first_decl)],
                ..NsCounterfactual::NONE
            };
            let cf_session = RequalSession::new(ast, fe.sm, pp, &cf);
            // (b) `RequalSession::with_retained_openings` renaming only `first_opening` to `acme`.
            let split_session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[first_opening],
                acme_sym,
                &[],
            )
            .unwrap();
            for (label, session) in [("F4(a)", &cf_session), ("F4(b)", &split_session)] {
                for target in [NsRef::New(0), legacy_ns] {
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert_eq!(
                            respell_namespace_declarator_admissible(
                                session, def_id, 0, target, form
                            ),
                            Err(RequalReason::QualifierUnstable),
                            "{label} c{compat} {target:?} {form:?}"
                        );
                    }
                }
                assert_eq!(
                    respell_admissible(session, def_id, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} keep-as-written"
                );
            }
            assert_eq!(
                respell_admissible(&split_session, call_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "F4(b) c{compat} call site must refuse"
            );

            // (c) `respell_namespace_declarator_in_place` renaming `first_opening` to `acme`.
            let base = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &base,
                        def_id,
                        &[first_opening],
                        acme_sym,
                        form,
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "F4(c) in_place c{compat} {form:?}"
                );
            }
        });
    }
}

/// WP-4731: even a whole-opening, single-scope move of a C-language-linkage
/// function whose entity carries a default argument refuses consistently under
/// the coarse fail-closed rule.
#[test]
fn c_language_linkage_refuses_whole_opening_default_arg() {
    let scratch = Scratch::new();
    let whole_default = "namespace legacy {\n\
                           extern \"C\" int c_fn(int x = 1);\n\
                           extern \"C\" int c_fn(int x) { return x; }\n\
                         }\n\
                         int main() { return legacy::c_fn() == 1 ? 0 : 1; }\n";
    let whole_file = scratch.write("whole-opening-default.cpp", whole_default);

    for compat in [19, 22] {
        parse_at_compat(&whole_file, whole_default, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme_sym = ast.symbols().intern("acme");
            let pp = fe.pp.record().unwrap();
            let opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let def_id = unqualified_redecl(
                fe,
                &whole_file,
                whole_default,
                "int c_fn(int x) { return x; }",
                "c_fn",
            );
            let split_session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme_sym, &[])
                    .unwrap();
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(
                        &split_session,
                        def_id,
                        0,
                        NsRef::New(0),
                        form
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "whole-opening default c{compat} split {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&split_session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "whole-opening default c{compat} split keep-as-written"
            );
            let base = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &base,
                        def_id,
                        &[opening],
                        acme_sym,
                        form,
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "whole-opening default c{compat} in_place {form:?}"
                );
            }
        });
    }
}

/// WP-4731: moving a C-language-linkage function declaration with a default
/// argument into a namespace that holds `using ::c_fn;` (whose target carries
/// a default argument) MUST refuse across all declarator forms, keep-as-written
/// `respell_admissible`, and call-site `respell_admissible` (`partial_move`).
#[test]
fn c_language_linkage_refuses_using_decl_with_default_args() {
    let scratch = Scratch::new();
    let src = "extern \"C\" int c_fn(int x = 1);\n\
               namespace acme { using ::c_fn; }\n\
               namespace legacy { extern \"C\" int c_fn(int x = 2); }\n\
               extern \"C\" int c_fn(int x) { return x; }\n\
               int main() { return acme::c_fn() == 1 ? 0 : 1; }\n";
    let file = scratch.write("using-decl-defaults.cpp", src);
    for compat in [19, 22] {
        // Original TU returns 1 (`rc == 0`). Moving `legacy`'s declaration into
        // `acme` silently overrides `using ::c_fn`'s default argument from 1 to 2
        // (checked by asserting the edited program now satisfies `== 2`).
        clang_compile_and_check(&scratch, "using-decl-defaults-orig", src, compat, None);
        let edited_silently_changed =
            src.replacen("namespace legacy", "namespace acme", 1).replace("== 1", "== 2");
        clang_compile_and_check(
            &scratch,
            "using-decl-defaults-edited-changed",
            &edited_silently_changed,
            compat,
            None,
        );

        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let acme_ns = NsRef::Real(ns(ast, &["acme"]));
            let legacy_decl = legacy_decl_named(fe, "c_fn");
            let cf = NsCounterfactual {
                add: &[(acme_ns, legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let def_id =
                unqualified_redecl(fe, &file, src, "int c_fn(int x) { return x; }", "c_fn");
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, def_id, 0, acme_ns, form),
                    Err(RequalReason::QualifierUnstable),
                    "F5 using-decl defaults c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "F5 using-decl defaults c{compat} keep-as-written"
            );
            let call_id =
                row(fe, src.find("acme::c_fn()").unwrap() + "acme::".len(), RefRole::Expr);
            assert!(
                respell_admissible(&session, call_id, 0, tu, false).is_err(),
                "F5 using-decl defaults c{compat} call site must refuse"
            );
        });
    }
}

/// WP-4731: even with NO default arguments anywhere on the entity, a
/// using-declaration naming the C-language-linkage entity in any edited holder
/// or target scope refuses the C-linkage certificate (`QualifierUnstable`)
/// across counterfactual, `with_retained_openings`, and `in_place` paths.
#[test]
fn c_language_linkage_refuses_using_decl_without_default_args() {
    let scratch = Scratch::new();
    let cf_src = "extern \"C\" int c_fn(int x);\n\
                  namespace acme { using ::c_fn; }\n\
                  namespace legacy { extern \"C\" int c_fn(int x); }\n\
                  extern \"C\" int c_fn(int x) { return x; }\n\
                  int main() { return acme::c_fn(1) == 1 ? 0 : 1; }\n";
    let cf_file = scratch.write("using-decl-no-defaults-cf.cpp", cf_src);

    let split_src = "extern \"C\" int c_fn(int x);\n\
                     namespace legacy { using ::c_fn; extern \"C\" int c_fn(int x); }\n\
                     extern \"C\" int c_fn(int x) { return x; }\n\
                     int main() { return legacy::c_fn(1) == 1 ? 0 : 1; }\n";
    let split_file = scratch.write("using-decl-no-defaults-split.cpp", split_src);

    for compat in [19, 22] {
        parse_at_compat(&cf_file, cf_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let acme_ns = NsRef::Real(ns(ast, &["acme"]));
            let legacy_decl = legacy_decl_named(fe, "c_fn");
            let cf = NsCounterfactual {
                add: &[(acme_ns, legacy_decl)],
                remove: &[(legacy_ns, legacy_decl)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let def_id =
                unqualified_redecl(fe, &cf_file, cf_src, "int c_fn(int x) { return x; }", "c_fn");
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, def_id, 0, acme_ns, form),
                    Err(RequalReason::QualifierUnstable),
                    "using-decl no-defaults cf c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "using-decl no-defaults cf c{compat} keep-as-written"
            );
        });

        parse_at_compat(&split_file, split_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme_sym = ast.symbols().intern("acme");
            let pp = fe.pp.record().unwrap();
            let opening = ast
                .namespace_defs()
                .find(|d| ast.decls.get(d.decl).name() == name(ast, "legacy"))
                .unwrap()
                .decl;
            let def_id = unqualified_redecl(
                fe,
                &split_file,
                split_src,
                "int c_fn(int x) { return x; }",
                "c_fn",
            );
            let split_session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme_sym, &[])
                    .unwrap();
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(
                        &split_session,
                        def_id,
                        0,
                        NsRef::New(0),
                        form,
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "using-decl no-defaults split c{compat} {form:?}"
                );
            }
            assert_eq!(
                respell_admissible(&split_session, def_id, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "using-decl no-defaults split c{compat} keep-as-written"
            );
            let base = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &base,
                        def_id,
                        &[opening],
                        acme_sym,
                        form,
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "using-decl no-defaults in_place c{compat} {form:?}"
                );
            }
        });
    }
}
