//! Apply namespace declarator forms at kept source sites in both edit views.

use super::*;
use kiln_ast::written_refs::QualLink;
use kiln_driver::{
    respell_namespace_declarator_admissible, respell_namespace_declarator_in_place,
    respell_out_of_line_in_place,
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
