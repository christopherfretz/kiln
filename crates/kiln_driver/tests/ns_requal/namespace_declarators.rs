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
    let with_directive =
        source.replacen(DEFINITIONS, &format!("using namespace ::mason;\n{DEFINITIONS}"), 1);
    for compat in [19, 22] {
        let edits = parse_at_compat(&file, &source, compat, |fe, _, _| {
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
            [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                let mut edits = Vec::new();
                for written in IDS {
                    let id = terminal(fe, (&file, &source), written);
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
                edits.push((paste..paste, "using namespace ::mason;\n".to_owned()));
                apply_edits(&source, edits)
            })
        });
        for (index, edited) in edits.iter().enumerate() {
            clang_compile_and_check_cxx2c(
                &scratch,
                &format!("staying-{index}"),
                edited,
                compat,
                None,
            );
        }
        let glues =
            with_directive.replace("Box<int> legacy::route::f()", "Box<int> ::legacy::route::f()");
        clang_compile_and_check_cxx2c(
            &scratch,
            "staying-glues",
            &glues,
            compat,
            Some("no member named"),
        );
        let ambiguous =
            with_directive.replace("Box<int> legacy::route::f()", "Box<int> route::f()");
        clang_compile_and_check_cxx2c(
            &scratch,
            "staying-short",
            &ambiguous,
            compat,
            Some("ambiguous"),
        );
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
        Err(R::QualifierUnstable)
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
            session,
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
                    [Ok(()), Err(refusal.clone()), Err(refusal)]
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

fn clang_compile_and_check_cxx2c(
    scratch: &Scratch,
    label: &str,
    source: &str,
    compat: u8,
    expected_error: Option<&str>,
) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let executable = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++2c"])
        .arg(&path)
        .arg("-o")
        .arg(&executable)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {compiler} check for {label}: {e}");
            return;
        }
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    if let Some(expected) = expected_error {
        assert!(
            !output.status.success() && diagnostics.contains(expected),
            "{compiler} {label}: expected {expected:?}, got {diagnostics}\n{source}",
        );
        return;
    }
    assert!(output.status.success(), "{compiler} {label}: {diagnostics}\n{source}");
    let result = Command::new(executable).status().unwrap();
    assert!(result.success(), "{compiler} {label}: wrong result: {result}\n{source}");
}

fn first_using_directive(ast: &Ast, path: &[&str]) -> DeclId {
    ast.members(ns(ast, path))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
        .unwrap_or_else(|| panic!("missing using-directive in {path:?}"))
}

fn first_type_alias(ast: &Ast, path: &[&str]) -> DeclId {
    ast.members(ns(ast, path))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::TypeAlias)
        .unwrap_or_else(|| panic!("missing type alias in {path:?}"))
}

fn respell_id_edit(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    id: WrittenRefId,
    written_id: &str,
    prefix: &[Symbol],
    rooted: bool,
) -> (Range<usize>, String) {
    let decl = fe.ast.written_refs.declared(id).unwrap();
    let extent = fe.ast.decl_extent(decl).unwrap();
    let span = offsets(fe, extent.qualified_name());
    assert_eq!(&src[span.clone()], written_id);
    let skip = prefix_len(written_id);
    let spelled = spell(fe.ast, prefix, rooted);
    (span, format!("{spelled}{}", &written_id[skip..]))
}

#[expect(clippy::too_many_arguments, reason = "shared counterfactual declarator form checker")]
fn check_declarator_forms(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    (file, source): (&Path, &str),
    targets: &[(&str, bool)],
    replaced: u8,
    owner: NsRef,
    unrooted_ok: bool,
    base_edit: Option<&(Range<usize>, String)>,
    label: &str,
    outputs: &mut Vec<(String, String, Option<&'static str>)>,
) {
    for rooted in [false, true] {
        let mut edits: Vec<_> = base_edit.into_iter().cloned().collect();
        let mut certified = true;
        for &(written, _) in targets {
            let id = terminal(fe, (file, source), written);
            let res = respell_admissible(session, id, replaced, owner, rooted);
            if !rooted && !unrooted_ok {
                assert_eq!(
                    res,
                    Err(RequalReason::QualifierUnstable),
                    "{label} respell unrooted {written}"
                );
                certified = false;
            } else {
                let prefix = res
                    .unwrap_or_else(|r| panic!("{label} respell rooted={rooted} {written}: {r:?}"));
                edits.push(respell_id_edit(fe, source, id, written, &prefix, rooted));
            }
        }
        if certified {
            outputs.push((format!("{label}-plain-r{rooted}"), apply_edits(source, edits), None));
        }
    }

    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let mut edits: Vec<_> = base_edit.into_iter().cloned().collect();
        let mut certified = true;
        for &(written, is_var) in targets {
            let id = terminal(fe, (file, source), written);
            let use_form = if is_var && form == TrailingReturn {
                assert_eq!(
                    respell_namespace_declarator_admissible(
                        session,
                        id,
                        replaced,
                        owner,
                        TrailingReturn,
                    ),
                    Err(RequalReason::TrailingReturnForm),
                );
                ParenthesizedRooted
            } else {
                form
            };
            let res =
                respell_namespace_declarator_admissible(session, id, replaced, owner, use_form);
            if use_form == Unrooted && !unrooted_ok {
                assert_eq!(
                    res,
                    Err(RequalReason::QualifierUnstable),
                    "{label} {use_form:?} {written}"
                );
                certified = false;
            } else {
                let edit = res.unwrap_or_else(|r| panic!("{label} {use_form:?} {written}: {r:?}"));
                edits.extend(spelling_edits_after(
                    fe,
                    source,
                    &edit,
                    use_form,
                    written,
                    prefix_len(written),
                ));
            }
        }
        if certified {
            outputs.push((format!("{label}-{form:?}"), apply_edits(source, edits), None));
        }
    }
}

#[test]
fn namespace_declarator_counterfactual_tu_directive_donor() {
    let scratch = Scratch::new();
    let source = concat!(
        "namespace harmless { int other; }\n",
        "namespace donor_fn { void f(int); }\n",
        "namespace donor_var { int f; }\n",
        "namespace conflict { namespace N { void f(); extern int v; template<class T> void ft(T); } }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace plan_fn { using namespace ::donor_fn; }\n",
        "namespace plan_var { using namespace ::donor_var; }\n",
        "namespace plan_bad { using namespace ::conflict; }\n",
        "/* early-tu */\n",
        "namespace N {\n",
        "  void f();\n",
        "  extern int v;\n",
        "  template<class T> void ft(T);\n",
        "}\n",
        "/* mid-tu */\n",
        "void N::f() { v += 1; }\n",
        "int N::v = 40;\n",
        "template<class T> void N::ft(T x) { v += static_cast<int>(x); }\n",
        "int main() {\n",
        "  ::N::f();\n",
        "  ::N::ft(1);\n",
        "  return ::N::v != 42;\n",
        "}\n",
    );
    let file = scratch.write("tu-donor.cpp", source);
    let targets = [("N::f", false), ("N::v", true), ("N::ft", false)];
    let cases = [
        ("harmless-early", "plan_ok", "using namespace ::harmless;\n", "/* early-tu */", true),
        ("harmless-mid", "plan_ok", "using namespace ::harmless;\n", "/* mid-tu */", true),
        ("donor-fn", "plan_fn", "using namespace ::donor_fn;\n", "/* mid-tu */", true),
        ("donor-var", "plan_var", "using namespace ::donor_var;\n", "/* mid-tu */", true),
        ("conflict", "plan_bad", "using namespace ::conflict;\n", "/* mid-tu */", false),
    ];

    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let mut outputs = Vec::new();
            for (label, plan, text, marker, unrooted_ok) in cases {
                let donor = first_using_directive(ast, &[plan]);
                let paste = source.find(marker).unwrap();
                let placement = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
                let cf = NsCounterfactual { add: &[(tu, donor)], ..NsCounterfactual::NONE };
                let places = [(donor, placement)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap();
                let base_edit = (paste..paste, text.to_owned());
                check_declarator_forms(
                    fe,
                    &session,
                    (&file, source),
                    &targets,
                    1,
                    owner,
                    unrooted_ok,
                    Some(&base_edit),
                    &format!("tu-{label}"),
                    &mut outputs,
                );
                if !unrooted_ok {
                    let bad = apply_edits(source, vec![(paste..paste, text.to_owned())]);
                    outputs.push((format!("tu-{label}-unrooted-fail"), bad, Some("ambiguous")));
                }
            }
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, *expected_err);
        }
    }
}

const PARENT_DONOR_SRC: &str = concat!(
    "namespace donor_fn { void f(int); }\n",
    "namespace donor_var { int f; }\n",
    "namespace plan_fn { using namespace ::donor_fn; }\n",
    "namespace plan_var { using namespace ::donor_var; }\n",
    "namespace P {\n",
    "  namespace harmless { int other; }\n",
    "  namespace conflict { namespace N { void f(); extern int v; template<class T> void ft(T); } }\n",
    "  namespace plan_ok { using namespace harmless; }\n",
    "  namespace plan_bad { using namespace conflict; }\n",
    "  namespace N {\n",
    "    void f();\n",
    "    extern int v;\n",
    "    template<class T> void ft(T);\n",
    "  }\n",
    "  namespace N { /* paste-n */ }\n",
    "  /* paste-p */\n",
    "  void N::f() { v += 1; }\n",
    "  int N::v = 40;\n",
    "  template<class T> void N::ft(T x) { v += static_cast<int>(x); }\n",
    "}\n",
    "int main() {\n",
    "  ::P::N::f();\n",
    "  ::P::N::ft(1);\n",
    "  return ::P::N::v != 42;\n",
    "}\n",
);

#[test]
fn namespace_declarator_counterfactual_parent_and_owner_directive_donor() {
    let scratch = Scratch::new();
    let source = PARENT_DONOR_SRC;
    let file = scratch.write("parent-donor.cpp", source);
    let targets = [("N::f", false), ("N::v", true), ("N::ft", false)];

    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let parent = NsRef::Real(ns(ast, &["P"]));
            let owner = NsRef::Real(ns(ast, &["P", "N"]));
            let mut outputs = Vec::new();
            let cases = [
                (
                    "parent-harmless",
                    parent,
                    first_using_directive(ast, &["P", "plan_ok"]),
                    "/* paste-p */",
                    "using namespace harmless;\n",
                    true,
                ),
                (
                    "parent-conflict",
                    parent,
                    first_using_directive(ast, &["P", "plan_bad"]),
                    "/* paste-p */",
                    "using namespace conflict;\n",
                    false,
                ),
                (
                    "owner-donor-fn",
                    owner,
                    first_using_directive(ast, &["plan_fn"]),
                    "/* paste-n */",
                    "using namespace ::donor_fn; ",
                    true,
                ),
                (
                    "owner-donor-var",
                    owner,
                    first_using_directive(ast, &["plan_var"]),
                    "/* paste-n */",
                    "using namespace ::donor_var; ",
                    true,
                ),
            ];
            for (label, dest, donor, marker, text, keep_short_ok) in cases {
                let paste = source.find(marker).unwrap();
                let placement = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
                let cf = NsCounterfactual { add: &[(dest, donor)], ..NsCounterfactual::NONE };
                let places = [(donor, placement)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap();
                check_keep_short(
                    fe,
                    &session,
                    (&file, source),
                    &targets,
                    tu,
                    keep_short_ok,
                    (paste, text),
                    label,
                    &mut outputs,
                );
                let base_edit = (paste..paste, text.to_owned());
                check_declarator_forms(
                    fe,
                    &session,
                    (&file, source),
                    &targets,
                    1,
                    owner,
                    true,
                    Some(&base_edit),
                    label,
                    &mut outputs,
                );
            }
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, *expected_err);
        }
    }
    check_unowned_directive_refusal(&scratch);
}

#[expect(clippy::too_many_arguments, reason = "helper for short-qualifier check")]
fn check_keep_short(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    (file, source): (&Path, &str),
    targets: &[(&str, bool)],
    tu: NsRef,
    keep_short_ok: bool,
    (paste, text): (usize, &str),
    label: &str,
    outputs: &mut Vec<(String, String, Option<&'static str>)>,
) {
    for &(written, _) in targets {
        let id = terminal(fe, (file, source), written);
        let plain = respell_admissible(session, id, 0, tu, false);
        let shaped = respell_namespace_declarator_admissible(session, id, 0, tu, Unrooted);
        if keep_short_ok {
            assert_eq!(plain, Ok(Vec::new()), "{label} keep plain {written}");
            assert_eq!(shaped.unwrap().namespace_prefix, Vec::<Symbol>::new());
        } else {
            assert_eq!(plain, Err(RequalReason::QualifierUnstable), "{label} keep plain {written}");
            assert_eq!(shaped, Err(RequalReason::QualifierUnstable));
        }
    }
    outputs.push((
        format!("{label}-keep-short"),
        apply_edits(source, vec![(paste..paste, text.to_owned())]),
        (!keep_short_ok).then_some("ambiguous"),
    ));
}

fn check_unowned_directive_refusal(scratch: &Scratch) {
    let src = concat!(
        "namespace donor { void f(); }\n",
        "namespace plan { using namespace ::donor; }\n",
        "namespace empty { /* paste-empty */ }\n",
        "void donor::f() {}\n",
    );
    let file = scratch.write("unowned.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let empty = NsRef::Real(ns(ast, &["empty"]));
            let udir = first_using_directive(ast, &["plan"]);
            let paste = src.find("/* paste-empty */").unwrap();
            let placement = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
            let cf = NsCounterfactual { add: &[(empty, udir)], ..NsCounterfactual::NONE };
            let places = [(udir, placement)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let id = terminal(fe, (&file, src), "donor::f");
            assert_eq!(
                respell_admissible(&session, id, 1, empty, false),
                Err(RequalReason::QualifierUnstable),
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 1, empty, form),
                    Err(RequalReason::QualifierUnstable),
                );
            }
        });
    }
}

#[expect(clippy::too_many_arguments, reason = "helper for rehome declarator forms")]
fn apply_rehome_declarator_forms(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    (file, source): (&Path, &str),
    targets: &[(&str, bool)],
    owner: NsRef,
    transformed_base: &str,
    label: &str,
    outputs: &mut Vec<(String, String)>,
) {
    let ast = fe.ast;
    for rooted in [false, true] {
        let mut edited = transformed_base.to_owned();
        for &(written, _) in targets {
            let id = terminal(fe, (file, source), written);
            let prefix = respell_admissible(session, id, 2, owner, rooted)
                .unwrap_or_else(|r| panic!("{label} respell rooted={rooted} {written}: {r:?}"));
            let replacement =
                format!("{}{}", spell(ast, &prefix, rooted), &written[prefix_len(written)..]);
            edited = edited.replacen(written, &replacement, 1);
        }
        outputs.push((format!("rehome-{label}-plain-r{rooted}"), edited));
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let mut edited = transformed_base.to_owned();
        for &(written, is_var) in targets {
            let id = terminal(fe, (file, source), written);
            let use_form = if is_var && form == TrailingReturn {
                assert_eq!(
                    respell_namespace_declarator_admissible(session, id, 2, owner, TrailingReturn),
                    Err(RequalReason::TrailingReturnForm),
                );
                ParenthesizedRooted
            } else {
                form
            };
            let edit = respell_namespace_declarator_admissible(session, id, 2, owner, use_form)
                .unwrap_or_else(|r| panic!("{label} {use_form:?} {written}: {r:?}"));
            let decl_edits =
                spelling_edits_after(fe, source, &edit, use_form, written, prefix_len(written));
            let line_start =
                source[..source.find(written).unwrap()].rfind('\n').map_or(0, |i| i + 1);
            let line_end = source[line_start..].find('\n').map_or(source.len(), |i| line_start + i);
            let orig_line = &source[line_start..line_end];
            let shifted = decl_edits
                .into_iter()
                .map(|(r, s)| ((r.start - line_start)..(r.end - line_start), s))
                .collect();
            edited = edited.replacen(orig_line, &apply_edits(orig_line, shifted), 1);
        }
        outputs.push((format!("rehome-{label}-{form:?}"), edited));
    }
}

fn check_rehome_refusals(
    fe: &FrontEnd<'_, '_>,
    (file, source): (&Path, &str),
    targets: &[(&str, bool)],
    owner: NsRef,
    cases: &[(&str, DeclId, NsRef)],
) {
    for &(label, moved_ns, new_parent) in cases {
        let cf =
            NsCounterfactual { rehome_ns: &[(moved_ns, new_parent)], ..NsCounterfactual::NONE };
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
        for &(written, _) in targets {
            let id = terminal(fe, (file, source), written);
            assert_eq!(
                respell_admissible(&session, id, 2, owner, false),
                Err(RequalReason::NoEvidence),
                "{label} {written}"
            );
            for form in [Unrooted, ParenthesizedRooted] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, id, 2, owner, form),
                    Err(RequalReason::NoEvidence),
                    "{label} {form:?} {written}"
                );
            }
        }
    }
}

const REHOME_SRC: &str = concat!(
    "namespace dest {}\n",
    "namespace away { namespace mover { int m = 1; } }\n",
    "namespace collide_ns { namespace N { int x; } }\n",
    "namespace collide_fn { namespace f { int x; } }\n",
    "namespace P {\n",
    "  namespace sibling { int s = 1; }\n",
    "  namespace N {\n",
    "    namespace child { int c = 1; }\n",
    "    void f();\n",
    "    extern int v;\n",
    "    template<class T> void ft(T);\n",
    "  }\n",
    "}\n",
    "void P::N::f() { v += 1; }\n",
    "int P::N::v = 40;\n",
    "template<class T> void P::N::ft(T x) { v += static_cast<int>(x); }\n",
    "int main() {\n",
    "  P::N::f();\n",
    "  P::N::ft(1);\n",
    "  return P::N::v != 42;\n",
    "}\n",
);

fn rehome_safe_cases(ast: &Ast, source: &str) -> Vec<(&'static str, DeclId, NsRef, String)> {
    let tu = NsRef::Real(ast.tu);
    let dest = NsRef::Real(ns(ast, &["dest"]));
    let parent = NsRef::Real(ns(ast, &["P"]));
    let owner = NsRef::Real(ns(ast, &["P", "N"]));
    let mover = ns(ast, &["away", "mover"]);
    let rm_mover = |s: &str| {
        s.replace("namespace away { namespace mover { int m = 1; } }\n", "namespace away {}\n")
    };
    vec![
        (
            "sibling-out",
            ns(ast, &["P", "sibling"]),
            dest,
            source.replace("  namespace sibling { int s = 1; }\n", "").replace(
                "namespace dest {}",
                "namespace dest { namespace sibling { int s = 1; } }",
            ),
        ),
        (
            "child-out",
            ns(ast, &["P", "N", "child"]),
            dest,
            source
                .replace("    namespace child { int c = 1; }\n", "")
                .replace("namespace dest {}", "namespace dest { namespace child { int c = 1; } }"),
        ),
        (
            "into-tu",
            mover,
            tu,
            source.replace(
                "namespace away { namespace mover { int m = 1; } }\n",
                "namespace away {}\nnamespace mover { int m = 1; }\n",
            ),
        ),
        (
            "into-parent",
            mover,
            parent,
            rm_mover(source)
                .replace("namespace P {\n", "namespace P {\n  namespace mover { int m = 1; }\n"),
        ),
        (
            "into-owner",
            mover,
            owner,
            rm_mover(source).replace(
                "  namespace N {\n",
                "  namespace N {\n    namespace mover { int m = 1; }\n",
            ),
        ),
    ]
}

#[test]
fn namespace_declarator_counterfactual_rehome_ns() {
    let scratch = Scratch::new();
    let source = REHOME_SRC;
    let file = scratch.write("rehome.cpp", source);
    let targets = [("P::N::f", false), ("P::N::v", true), ("P::N::ft", false)];

    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let dest = NsRef::Real(ns(ast, &["dest"]));
            let parent = NsRef::Real(ns(ast, &["P"]));
            let owner = NsRef::Real(ns(ast, &["P", "N"]));
            let mut outputs = Vec::new();
            for (label, moved_ns, new_parent, transformed) in &rehome_safe_cases(ast, source) {
                let cf = NsCounterfactual {
                    rehome_ns: &[(*moved_ns, *new_parent)],
                    ..NsCounterfactual::NONE
                };
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                apply_rehome_declarator_forms(
                    fe,
                    &session,
                    (&file, source),
                    &targets,
                    owner,
                    transformed,
                    label,
                    &mut outputs,
                );
            }
            check_rehome_refusals(
                fe,
                (&file, source),
                &targets,
                owner,
                &[
                    ("rehome-owner", ns(ast, &["P", "N"]), dest),
                    ("rehome-parent", ns(ast, &["P"]), dest),
                    ("collide-n-in-p", ns(ast, &["collide_ns", "N"]), parent),
                    ("collide-f-in-n", ns(ast, &["collide_fn", "f"]), owner),
                ],
            );
            outputs
        });
        for (label, edited) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, None);
        }
    }
}

fn check_added_overload_refusal(
    fe: &FrontEnd<'_, '_>,
    from: DeclId,
    added: DeclId,
    owner: NsRef,
    at: kiln_source::Loc,
    id: WrittenRefId,
    expected: &RequalReason,
) {
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(from), added)],
        add: &[(owner, added)],
        ..NsCounterfactual::NONE
    };
    let places = [(added, at)];
    let session =
        RequalSession::with_placements(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
            .unwrap();
    for rooted in [false, true] {
        assert_eq!(respell_admissible(&session, id, 1, owner, rooted), Err(expected.clone()));
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_namespace_declarator_admissible(&session, id, 1, owner, form),
            Err(expected.clone())
        );
    }
}

fn check_late_overload_certifies(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    (from, added, owner, late, late_loc): (DeclId, DeclId, NsRef, usize, kiln_source::Loc),
    (id, written, needle, label): (WrittenRefId, &str, &str, &str),
    outputs: &mut Vec<(String, String)>,
) {
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(from), added)],
        add: &[(owner, added)],
        ..NsCounterfactual::NONE
    };
    let places = [(added, late_loc)];
    let session =
        RequalSession::with_placements(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
            .unwrap();
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(&session, id, 1, owner, form)
            .unwrap_or_else(|r| panic!("{label} {form:?}: {r:?}"));
        let mut edits = spelling_edits_after(fe, source, &edit, form, written, prefix_len(written));
        let cut_start = source.find(needle).unwrap();
        edits.push((cut_start..cut_start + needle.len(), String::new()));
        edits.push((late..late, format!("{needle} ")));
        outputs.push((format!("{label}-{form:?}"), apply_edits(source, edits)));
    }
}

const ADDED_OVERLOAD_SRC: &str = concat!(
    "namespace extra {\n",
    "  void f(int);\n",
    "  void ft(int);\n",
    "}\n",
    "namespace dup { void f(); }\n",
    "namespace conflict { int f; }\n",
    "namespace extra_tmpl { template<class T> void ft(T, int); }\n",
    "namespace N {\n",
    "  void f();\n",
    "  extern int v;\n",
    "  template<class T> void ft(T);\n",
    "}\n",
    "namespace N { /* early-n */ }\n",
    "void N::f() { v += 1; }\n",
    "int N::v = 40;\n",
    "template<class T> void N::ft(T x) { v += static_cast<int>(x); }\n",
    "namespace N { /* late-n */ }\n",
    "int main() {\n",
    "  N::f();\n",
    "  N::ft<int>(1);\n",
    "  return N::v != 42;\n",
    "}\n",
);

#[test]
fn namespace_declarator_counterfactual_added_overload() {
    let scratch = Scratch::new();
    let source = ADDED_OVERLOAD_SRC;
    let file = scratch.write("overload.cpp", source);

    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let extra = ns(ast, &["extra"]);
            let dup = ns(ast, &["dup"]);
            let conflict = ns(ast, &["conflict"]);
            let extra_tmpl = ns(ast, &["extra_tmpl"]);
            let overload_fn = lookup(ast, extra, "f");
            let overload_plain_ft = lookup(ast, extra, "ft");
            let extra_tmpl_decl = lookup(ast, extra_tmpl, "ft");
            let early = source.find("/* early-n */").unwrap();
            let late = source.find("/* late-n */").unwrap();
            let early_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(early).unwrap());
            let late_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(late).unwrap());
            let fn_id = terminal(fe, (&file, source), "N::f");
            let var_id = terminal(fe, (&file, source), "N::v");
            let tmpl_id = terminal(fe, (&file, source), "N::ft");
            let mut outputs = Vec::new();

            for (from, decl, id, expected) in [
                (dup, lookup(ast, dup, "f"), fn_id, RequalReason::NoEvidence),
                (conflict, lookup(ast, conflict, "f"), fn_id, RequalReason::NoEvidence),
                (extra_tmpl, extra_tmpl_decl, tmpl_id, RequalReason::NoEvidence),
            ] {
                check_added_overload_refusal(fe, from, decl, owner, early_loc, id, &expected);
                // WP-4726 (c): conflicting additions also refuse at earlier sites.
                check_added_overload_refusal(fe, from, decl, owner, late_loc, id, &expected);
            }
            // WP-4726 (a): non-matching added functions certify even before the declarator.
            check_late_overload_certifies(
                fe,
                source,
                (extra, overload_fn, owner, early, early_loc),
                (fn_id, "N::f", "void f(int);", "early-f-int"),
                &mut outputs,
            );
            check_late_overload_certifies(
                fe,
                source,
                (extra, overload_plain_ft, owner, early, early_loc),
                (tmpl_id, "N::ft", "void ft(int);", "early-ft-int"),
                &mut outputs,
            );
            let cf = NsCounterfactual {
                remove: &[(NsRef::Real(extra), overload_fn)],
                add: &[(owner, overload_fn)],
                ..NsCounterfactual::NONE
            };
            let places = [(overload_fn, early_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert!(respell_admissible(&session, var_id, 1, owner, false).is_ok());
            assert!(respell_admissible(&session, tmpl_id, 1, owner, false).is_ok());

            check_late_overload_certifies(
                fe,
                source,
                (extra, overload_fn, owner, late, late_loc),
                (fn_id, "N::f", "void f(int);", "late-f-int"),
                &mut outputs,
            );
            outputs
        });
        for (label, edited) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, None);
        }
    }
}

#[test]
fn namespace_declarator_counterfactual_existing_overloads_exact_front() {
    let scratch = Scratch::new();
    let multi = concat!(
        "template<class T> struct Box { T v; };\n",
        "namespace harmless { int other; }\n",
        "namespace bad_box { template<class T> struct Box { T v; }; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace plan_bad { using namespace ::bad_box; }\n",
        "/* before-n */\n",
        "namespace N {\n",
        "  Box<int> g();\n",
        "  Box<int> g(int);\n",
        "}\n",
        "/* after-n */\n",
        "Box<int> N::g() { return {42}; }\n",
        "int main() { return N::g().v != 42; }\n",
    );
    let multi_file = scratch.write("multi-overload.cpp", multi);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&multi_file, multi, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let id = terminal(fe, (&multi_file, multi), "N::g");
            let ok_udir = first_using_directive(ast, &["plan_ok"]);
            let bad_udir = first_using_directive(ast, &["plan_bad"]);
            let after_n = multi.find("/* after-n */").unwrap();
            let before_n = multi.find("/* before-n */").unwrap();
            let after_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(after_n).unwrap());
            let before_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(before_n).unwrap());

            let ok_cf = NsCounterfactual { add: &[(tu, ok_udir)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_udir, after_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let mut outputs = Vec::new();
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let edit = respell_namespace_declarator_admissible(&ok_session, id, 1, owner, form)
                    .unwrap_or_else(|r| panic!("{compat} multi-ok {form:?}: {r:?}"));
                let mut edits =
                    spelling_edits_after(fe, multi, &edit, form, "N::g", prefix_len("N::g"));
                edits.push((after_n..after_n, "using namespace ::harmless;\n".to_owned()));
                outputs.push((format!("multi-ok-{form:?}"), apply_edits(multi, edits)));
            }

            let bad_cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
            let bad_places = [(bad_udir, before_loc)];
            let bad_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &bad_cf,
                &bad_places,
            )
            .unwrap();
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&bad_session, id, 1, owner, form),
                    Err(RequalReason::NoEvidence),
                    "{compat} multi-bad {form:?}"
                );
            }
            outputs
        });
        for (label, edited) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, None);
        }
    }
}

fn assert_signature_unstable_all_forms(
    session: &RequalSession<'_, '_>,
    (tu, owner): (NsRef, NsRef),
    (id, nns_id): (WrittenRefId, Option<WrittenRefId>),
    replaced: u8,
    plain_rooted_glues: bool,
    label: &str,
) {
    assert_eq!(
        respell_admissible(session, id, 0, tu, false),
        Err(RequalReason::SignatureUnstable),
        "{label} plain keep"
    );
    assert_eq!(
        respell_admissible(session, id, replaced, owner, false),
        Err(RequalReason::SignatureUnstable),
        "{label} plain rooted=false"
    );
    let expected_rooted = if plain_rooted_glues {
        RequalReason::QualifierGlues
    } else {
        RequalReason::SignatureUnstable
    };
    assert_eq!(
        respell_admissible(session, id, replaced, owner, true),
        Err(expected_rooted),
        "{label} plain rooted=true"
    );
    if let Some(nns) = nns_id {
        assert_eq!(
            respell_admissible(session, nns, 0, tu, false),
            Err(RequalReason::SignatureUnstable),
            "{label} nns keep"
        );
        assert_eq!(
            respell_admissible(session, nns, 0, tu, true),
            Err(RequalReason::SignatureUnstable),
            "{label} nns rooted"
        );
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_namespace_declarator_admissible(session, id, replaced, owner, form),
            Err(RequalReason::SignatureUnstable),
            "{label} {form:?}"
        );
    }
}

/// Parameter-type lookup after a qualified namespace declarator-id re-enters
/// the named namespace (`[dcl.meaning.general]`, `[basic.lookup.general]`),
/// so an added declaration or `using`-directive in `N` can silently hide an
/// outer alias and retarget `N::f(T)` to another overload.
fn check_param_rebind_silent_hide(scratch: &Scratch) {
    let hide_src = concat!(
        "int g;\n",
        "using T = int;\n",
        "namespace N {\n",
        "  namespace D { using T = long; }\n",
        "  namespace plan_alias { using T = long; }\n",
        "  namespace plan_hide { using namespace D; }\n",
        "  void f(int);\n",
        "  void f(long);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::f(T x) { g = static_cast<int>(x); }\n",
        "int main() { N::f(5); return g != 5; }\n",
    );
    let hide_file = scratch.write("sig-param-hide.cpp", hide_src);
    for compat in [19, 22] {
        let bad_edits = parse_at_compat(&hide_file, hide_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = hide_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&hide_file, hide_src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };
            let alias_decl = first_type_alias(ast, &["N", "plan_alias"]);
            let alias_cf =
                NsCounterfactual { add: &[(owner, alias_decl)], ..NsCounterfactual::NONE };
            let alias_places = [(alias_decl, q_loc)];
            let alias_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &alias_cf,
                &alias_places,
            )
            .unwrap();
            assert_signature_unstable_all_forms(
                &alias_session,
                (tu, owner),
                (f_id, Some(f_nns)),
                1,
                false,
                "param-T-direct-alias",
            );

            let hide_udir = first_using_directive(ast, &["N", "plan_hide"]);
            let cf = NsCounterfactual { add: &[(owner, hide_udir)], ..NsCounterfactual::NONE };
            let places = [(hide_udir, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert_signature_unstable_all_forms(
                &session,
                (tu, owner),
                (f_id, Some(f_nns)),
                1,
                false,
                "param-T-silent-hide",
            );
            [
                (
                    "sig-param-alias-link",
                    apply_edits(hide_src, vec![(q..q, "using T = long; ".to_owned())]),
                ),
                (
                    "sig-param-hide-link",
                    apply_edits(hide_src, vec![(q..q, "using namespace D; ".to_owned())]),
                ),
            ]
        });
        for (label, bad_edited) in &bad_edits {
            clang_compile_and_check_cxx2c(
                scratch,
                label,
                bad_edited,
                compat,
                Some("undefined reference"),
            );
        }
    }
}

fn check_param_rebind_transitive_alias(scratch: &Scratch) {
    let alias_src = concat!(
        "using U = int;\n",
        "namespace D { using U = long; }\n",
        "namespace plan_bad { using namespace ::D; }\n",
        "/*P*/\n",
        "using T = U;\n",
        "namespace N { void f(int); void f(long); }\n",
        "void N::f(T x) { (void)x; }\n",
    );
    let alias_file = scratch.write("sig-transitive-alias.cpp", alias_src);
    for compat in [19, 22] {
        parse_at_compat(&alias_file, alias_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let p = alias_src.find("/*P*/").unwrap();
            let p_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(p).unwrap());
            let bad_udir = first_using_directive(ast, &["plan_bad"]);
            let cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
            let places = [(bad_udir, p_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let id = terminal(fe, (&alias_file, alias_src), "N::f");
            assert_signature_unstable_all_forms(
                &session,
                (tu, owner),
                (id, None),
                1,
                false,
                "transitive-alias-after-front",
            );
        });
    }
}

/// Checks parameter-type and member-qualified type rebinding under a
/// counterfactual (`[dcl.meaning.general]`, `[basic.lookup.general]`).
#[test]
fn namespace_declarator_counterfactual_own_signature_param_rebind() {
    let scratch = Scratch::new();
    let src = concat!(
        "int g;\n",
        "using T = int;\n",
        "struct S { using Inner = int; };\n",
        "namespace harmless { int other; }\n",
        "namespace D { using T = long; struct S { using Inner = long; }; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace plan_bad { using namespace ::D; }\n",
        "namespace N {\n",
        "  void f(int);\n",
        "  void f(long);\n",
        "  void h(int);\n",
        "  void h(long);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::f(T x) { g = static_cast<int>(x); }\n",
        "void N::h(S::Inner x) { g += static_cast<int>(x); }\n",
        "int main() { N::f(5); N::h(7); return g != 12; }\n",
    );
    let file = scratch.write("sig-param.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&file, src), "N::f");
            let h_id = terminal(fe, (&file, src), "N::h");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };

            let bad_udir = first_using_directive(ast, &["plan_bad"]);
            let bad_cf = NsCounterfactual { add: &[(owner, bad_udir)], ..NsCounterfactual::NONE };
            let bad_places = [(bad_udir, q_loc)];
            let bad_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &bad_cf,
                &bad_places,
            )
            .unwrap();
            assert_signature_unstable_all_forms(
                &bad_session,
                (tu, owner),
                (f_id, Some(f_nns)),
                1,
                false,
                "param-T-rebind",
            );
            assert_signature_unstable_all_forms(
                &bad_session,
                (tu, owner),
                (h_id, None),
                1,
                false,
                "param-S-Inner-rebind",
            );

            let ok_udir = first_using_directive(ast, &["plan_ok"]);
            let ok_cf = NsCounterfactual { add: &[(owner, ok_udir)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_udir, q_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let mut outputs = Vec::new();
            let base_edit = (q..q, "using namespace ::harmless; ".to_owned());
            check_declarator_forms(
                fe,
                &ok_session,
                (&file, src),
                &[("N::f", false), ("N::h", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "sig-param-ok",
                &mut outputs,
            );
            outputs.push((
                "sig-param-bad-ambig".to_owned(),
                apply_edits(src, vec![(q..q, "using namespace ::D; ".to_owned())]),
                Some("ambiguous"),
            ));
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, *expected_err);
        }
    }
    check_param_rebind_silent_hide(&scratch);
    check_param_rebind_transitive_alias(&scratch);
}

fn check_return_and_trailing_for_compat(
    fe: &FrontEnd<'_, '_>,
    (file, src): (&Path, &str),
    compat: u8,
) -> Vec<(String, String)> {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let owner = NsRef::Real(ns(ast, &["N"]));
    let q = src.find("/*Q*/").unwrap();
    let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
    let t = src.find("/*T*/").unwrap();
    let t_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(t).unwrap());
    let f_id = terminal(fe, (file, src), "N::f");
    let g_id = terminal(fe, (file, src), "N::g");
    let bad_udir = first_using_directive(ast, &["plan_bad"]);
    let ok_udir = first_using_directive(ast, &["plan_ok"]);

    let tu_bad_cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
    let tu_bad_places = [(bad_udir, t_loc)];
    let tu_bad_session = RequalSession::with_placements(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &tu_bad_cf,
        &tu_bad_places,
    )
    .unwrap();
    assert_signature_unstable_all_forms(
        &tu_bad_session,
        (tu, owner),
        (f_id, None),
        1,
        true,
        "leading-R-in-TU",
    );

    let n_bad_cf = NsCounterfactual { add: &[(owner, bad_udir)], ..NsCounterfactual::NONE };
    let n_bad_places = [(bad_udir, q_loc)];
    let n_bad_session = RequalSession::with_placements(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &n_bad_cf,
        &n_bad_places,
    )
    .unwrap();
    let mut outputs = Vec::new();
    for form in [Unrooted, ParenthesizedRooted] {
        let edit = respell_namespace_declarator_admissible(&n_bad_session, f_id, 1, owner, form)
            .unwrap_or_else(|r| panic!("{compat} leading-R-in-N {form:?}: {r:?}"));
        let mut edits = spelling_edits_after(fe, src, &edit, form, "N::f", prefix_len("N::f"));
        edits.push((q..q, "using namespace ::D; ".to_owned()));
        let edited = apply_edits(src, edits).replace("-> R", "-> ::R");
        outputs.push((format!("leading-R-in-N-{form:?}"), edited));
    }
    assert_eq!(
        respell_namespace_declarator_admissible(&n_bad_session, f_id, 1, owner, TrailingReturn),
        Err(RequalReason::TrailingReturnLookup),
    );
    assert_eq!(
        respell_admissible(&n_bad_session, g_id, 1, owner, false),
        Err(RequalReason::SignatureUnstable),
    );
    assert_eq!(
        respell_namespace_declarator_admissible(&n_bad_session, g_id, 1, owner, Unrooted),
        Err(RequalReason::SignatureUnstable),
    );

    let n_ok_cf = NsCounterfactual { add: &[(owner, ok_udir)], ..NsCounterfactual::NONE };
    let n_ok_places = [(ok_udir, q_loc)];
    let n_ok_session =
        RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &n_ok_cf, &n_ok_places)
            .unwrap();
    let g_edit =
        respell_namespace_declarator_admissible(&n_ok_session, g_id, 1, owner, Unrooted).unwrap();
    let mut edits = spelling_edits_after(fe, src, &g_edit, Unrooted, "N::g", prefix_len("N::g"));
    edits.push((q..q, "using namespace ::harmless; ".to_owned()));
    outputs.push(("trailing-R-harmless".to_owned(), apply_edits(src, edits)));
    outputs
}

/// Distinguishes leading return-type lookup (lexical scope) from trailing
/// return-type lookup (re-entered namespace `N`) under `[dcl.meaning.general]`
/// and `[basic.lookup.general]`.
#[test]
fn namespace_declarator_counterfactual_own_signature_return_and_trailing() {
    let scratch = Scratch::new();
    let src = concat!(
        "using R = int;\n",
        "namespace harmless { int other; }\n",
        "namespace D { using R = long; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace plan_bad { using namespace ::D; }\n",
        "namespace N {\n",
        "  int f();\n",
        "  int g();\n",
        "  /*Q*/\n",
        "}\n",
        "/*T*/\n",
        "R N::f() { return 11; }\n",
        "auto N::g() -> R { return 31; }\n",
        "int main() { return (N::f() + N::g()) != 42; }\n",
    );
    let file = scratch.write("sig-return.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            check_return_and_trailing_for_compat(fe, (&file, src), compat)
        });
        for (label, edited) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, None);
        }
    }
}

fn check_sig_extra_cases(
    fe: &FrontEnd<'_, '_>,
    (file, src): (&Path, &str),
) -> Vec<(String, String, Option<&'static str>)> {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let owner = NsRef::Real(ns(ast, &["N"]));
    let q = src.find("/*Q*/").unwrap();
    let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
    let t = src.find("/*T*/").unwrap();
    let t_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(t).unwrap());
    let bad_udir = first_using_directive(ast, &["plan_bad"]);
    let ok_udir = first_using_directive(ast, &["plan_ok"]);

    let ft_id = terminal(fe, (file, src), "N::ft");
    let nttp_id = terminal(fe, (file, src), "N::ft_nttp");
    let ne_id = terminal(fe, (file, src), "N::fn_ne");
    let req_id = terminal(fe, (file, src), "N::ft_req");
    let dt_id = terminal(fe, (file, src), "N::fn_decltype");

    let n_bad_cf = NsCounterfactual { add: &[(owner, bad_udir)], ..NsCounterfactual::NONE };
    let n_bad_places = [(bad_udir, q_loc)];
    let n_bad = RequalSession::with_placements(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &n_bad_cf,
        &n_bad_places,
    )
    .unwrap();
    assert_signature_unstable_all_forms(&n_bad, (tu, owner), (ft_id, None), 1, false, "ft-param-T");
    assert_signature_unstable_all_forms(
        &n_bad,
        (tu, owner),
        (ne_id, None),
        1,
        false,
        "fn-noexcept-flag",
    );
    assert_eq!(
        respell_admissible(&n_bad, req_id, 1, owner, false),
        Err(RequalReason::SignatureUnstable),
    );
    assert_eq!(
        respell_namespace_declarator_admissible(&n_bad, req_id, 1, owner, Unrooted),
        Err(RequalReason::SignatureUnstable),
    );

    let tu_bad_cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
    let tu_bad_places = [(bad_udir, t_loc)];
    let tu_bad = RequalSession::with_placements(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &tu_bad_cf,
        &tu_bad_places,
    )
    .unwrap();
    assert_signature_unstable_all_forms(
        &tu_bad,
        (tu, owner),
        (nttp_id, None),
        1,
        false,
        "ft-nttp-T",
    );

    let n_ok_cf = NsCounterfactual { add: &[(owner, ok_udir)], ..NsCounterfactual::NONE };
    let n_ok_places = [(ok_udir, q_loc)];
    let n_ok =
        RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &n_ok_cf, &n_ok_places)
            .unwrap();
    assert_signature_unstable_all_forms(
        &n_ok,
        (tu, owner),
        (dt_id, None),
        1,
        false,
        "fn-decltype-fail-closed",
    );
    let mut outputs = Vec::new();
    let base_edit = (q..q, "using namespace ::harmless; ".to_owned());
    check_declarator_forms(
        fe,
        &n_ok,
        (file, src),
        &[("N::ft", false), ("N::ft_nttp", false), ("N::fn_ne", false)],
        1,
        owner,
        true,
        Some(&base_edit),
        "sig-extra-ok",
        &mut outputs,
    );
    assert_eq!(
        respell_admissible(&n_ok, req_id, 1, owner, false),
        Err(RequalReason::SignatureUnstable),
    );
    assert_eq!(
        respell_admissible(&n_ok, req_id, 1, owner, true),
        Err(RequalReason::SignatureUnstable),
    );
    assert_eq!(
        respell_namespace_declarator_admissible(&n_ok, req_id, 1, owner, Unrooted),
        Err(RequalReason::SignatureUnstable),
    );
    outputs
}

/// Covers template heads, NTTPs, `noexcept(expr)`, `requires`-clauses, and
/// fail-closed `decltype(...)` in kept namespace function declarators
/// (`[dcl.meaning.general]`, `[basic.lookup.general]`).
#[test]
fn namespace_declarator_counterfactual_own_signature_templates_noexcept_requires() {
    let scratch = Scratch::new();
    let src = concat!(
        "int g_i = 10;\n",
        "using T = int;\n",
        "constexpr bool flag = true;\n",
        "template<class X> concept C = sizeof(X) > 0;\n",
        "namespace harmless { int other; }\n",
        "namespace D {\n",
        "  using T = long;\n",
        "  constexpr bool flag = false;\n",
        "  template<class X> concept C = sizeof(X) > 100;\n",
        "}\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace plan_bad { using namespace ::D; }\n",
        "namespace N {\n",
        "  template<class U> int ft(int, U);\n",
        "  template<class U> int ft(long, U);\n",
        "  template<int* P> int ft_nttp();\n",
        "  template<long* P> int ft_nttp();\n",
        "  int fn_ne() noexcept(true);\n",
        "  template<class U> int ft_req(U) requires C<U>;\n",
        "  int fn_decltype(int);\n",
        "  /*Q*/\n",
        "}\n",
        "/*T*/\n",
        "template<class U> int N::ft(T x, U y) { return x + static_cast<int>(y); }\n",
        "template<T* P> int N::ft_nttp() { return *P; }\n",
        "int N::fn_ne() noexcept(flag) { return 10; }\n",
        "template<class U> int N::ft_req(U x) requires C<U> { return static_cast<int>(x); }\n",
        "int N::fn_decltype(decltype(1) x) { return x; }\n",
        "int main() {\n",
        "  return (N::ft(10, 2) + N::ft_nttp<&g_i>() + N::fn_ne() + N::ft_req(10)) != 42;\n",
        "}\n",
    );
    let file = scratch.write("sig-extra.cpp", src);
    for compat in [19, 22] {
        let compiled =
            parse_at_compat(&file, src, compat, |fe, _, _| check_sig_extra_cases(fe, (&file, src)));
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, *expected_err);
        }
    }
}

fn check_param_rebind_in_parent(scratch: &Scratch) {
    let src = concat!(
        "int g;\n",
        "using T = int;\n",
        "namespace harmless { int other; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace P {\n",
        "  namespace D { using T = long; }\n",
        "  namespace plan_bad { using namespace D; }\n",
        "  namespace N {\n",
        "    void f(int);\n",
        "    void f(long);\n",
        "  }\n",
        "  /*Q*/\n",
        "  void N::f(T x) { g = static_cast<int>(x); }\n",
        "}\n",
        "int main() { P::N::f(5); return g != 5; }\n",
    );
    let file = scratch.write("sig-parent-p.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let parent = NsRef::Real(ns(ast, &["P"]));
            let owner = NsRef::Real(ns(ast, &["P", "N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&file, src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };

            let bad_udir = first_using_directive(ast, &["P", "plan_bad"]);
            let bad_cf = NsCounterfactual { add: &[(parent, bad_udir)], ..NsCounterfactual::NONE };
            let bad_places = [(bad_udir, q_loc)];
            let bad_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &bad_cf,
                &bad_places,
            )
            .unwrap();
            assert_signature_unstable_all_forms(
                &bad_session,
                (tu, owner),
                (f_id, None),
                1,
                false,
                "parent-P-param-T-rebind",
            );
            assert_eq!(
                respell_admissible(&bad_session, f_nns, 0, tu, false),
                Err(RequalReason::SignatureUnstable),
                "parent-P-param-T-rebind nns keep"
            );
            assert_eq!(
                respell_admissible(&bad_session, f_nns, 0, parent, true),
                Err(RequalReason::SignatureUnstable),
                "parent-P-param-T-rebind nns rooted"
            );

            let ok_udir = first_using_directive(ast, &["plan_ok"]);
            let ok_cf = NsCounterfactual { add: &[(parent, ok_udir)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_udir, q_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let mut outputs = Vec::new();
            let base_edit = (q..q, "using namespace ::harmless; ".to_owned());
            check_declarator_forms(
                fe,
                &ok_session,
                (&file, src),
                &[("N::f", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "sig-parent-ok",
                &mut outputs,
            );
            outputs.push((
                "sig-parent-bad-link".to_owned(),
                apply_edits(src, vec![(q..q, "using namespace D; ".to_owned())]),
                Some("undefined reference"),
            ));
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

fn assert_add_rebind_refused(
    fe: &FrontEnd<'_, '_>,
    (owner, donor, at): (NsRef, DeclId, kiln_source::Loc),
    (f_id, f_nns): (WrittenRefId, WrittenRefId),
    label: &str,
) {
    let cf = NsCounterfactual { add: &[(owner, donor)], ..NsCounterfactual::NONE };
    let places = [(donor, at)];
    let session =
        RequalSession::with_placements(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
            .unwrap();
    assert_signature_unstable_all_forms(
        &session,
        (NsRef::Real(fe.ast.tu), owner),
        (f_id, Some(f_nns)),
        1,
        false,
        label,
    );
}

fn check_param_rebind_single_overload(scratch: &Scratch) {
    let src = concat!(
        "int g;\n",
        "using T = int;\n",
        "namespace harmless { int other; }\n",
        "namespace plan_ok { using namespace ::harmless; }\n",
        "namespace N {\n",
        "  namespace D { using T = long; }\n",
        "  namespace plan_alias { using T = long; }\n",
        "  namespace plan_udir { using namespace D; }\n",
        "  void f(int);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::f(T x) { g = static_cast<int>(x); }\n",
        "int main() { N::f(5); return g != 5; }\n",
    );
    let file = scratch.write("sig-single-overload.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&file, src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };

            let alias_decl = first_type_alias(ast, &["N", "plan_alias"]);
            assert_add_rebind_refused(
                fe,
                (owner, alias_decl, q_loc),
                (f_id, f_nns),
                "single-overload-alias-T",
            );
            let bad_udir = first_using_directive(ast, &["N", "plan_udir"]);
            assert_add_rebind_refused(
                fe,
                (owner, bad_udir, q_loc),
                (f_id, f_nns),
                "single-overload-udir-D",
            );

            let ok_udir = first_using_directive(ast, &["plan_ok"]);
            let ok_cf = NsCounterfactual { add: &[(owner, ok_udir)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_udir, q_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let mut outputs = Vec::new();
            let base_edit = (q..q, "using namespace ::harmless; ".to_owned());
            check_declarator_forms(
                fe,
                &ok_session,
                (&file, src),
                &[("N::f", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "sig-single-ok",
                &mut outputs,
            );
            outputs.push((
                "sig-single-alias-err".to_owned(),
                apply_edits(src, vec![(q..q, "using T = long; ".to_owned())]),
                Some("does not match"),
            ));
            outputs.push((
                "sig-single-udir-err".to_owned(),
                apply_edits(src, vec![(q..q, "using namespace D; ".to_owned())]),
                Some("does not match"),
            ));
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

/// Covers parent-namespace rebind and single-overload mismatch under
/// `[dcl.meaning.general]` and `[basic.lookup.general]`.
#[test]
fn namespace_declarator_counterfactual_own_signature_parent_and_single_overload() {
    let scratch = Scratch::new();
    check_param_rebind_in_parent(&scratch);
    check_param_rebind_single_overload(&scratch);
}

fn first_fn_in(ast: &Ast, path: &[&str]) -> DeclId {
    ast.members(ns(ast, path))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Function)
        .unwrap_or_else(|| panic!("missing function in {path:?}"))
}

fn first_var_in(ast: &Ast, path: &[&str]) -> DeclId {
    ast.members(ns(ast, path))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Var)
        .unwrap_or_else(|| panic!("missing variable in {path:?}"))
}

fn check_adl_template_fail_closed_case(
    scratch: &Scratch,
    label: &str,
    src: &str,
    pasted_text: &str,
) {
    let file = scratch.write(&format!("{label}.cpp"), src);
    for compat in [19, 22] {
        let bad_edit = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&file, src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f in {label}");
            };
            let donor = first_fn_in(ast, &["plan_bad"]);
            assert_add_rebind_refused(fe, (owner, donor, q_loc), (f_id, f_nns), label);
            apply_edits(src, vec![(q..q, pasted_text.to_owned())])
        });
        clang_compile_and_check_cxx2c(
            scratch,
            &format!("{label}-link"),
            &bad_edit,
            compat,
            Some("undefined reference"),
        );
    }
}

fn check_explicit_class_template_positive_control(scratch: &Scratch) {
    let src = concat!(
        "int g;\n",
        "template<class X> int h(X);\n",
        "template<class X, class Y = decltype(h(X{}))> struct B {};\n",
        "template<class T> struct Box { T v; };\n",
        "namespace N {\n",
        "  struct S {};\n",
        "  void f(B<S, int>);\n",
        "  void f(B<S, long>);\n",
        "  Box<int> b();\n",
        "  /*Q*/\n",
        "}\n",
        "namespace plan_bad { long h(N::S); }\n",
        "void N::f(B<S, int> x) { (void)x; g = 1; }\n",
        "Box<int> N::b() { return {41}; }\n",
        "int main() { N::f(B<N::S, int>{}); return (g + N::b().v) != 42; }\n",
    );
    let file = scratch.write("sig-explicit-class-tmpl-ok.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let donor = first_fn_in(ast, &["plan_bad"]);
            let cf = NsCounterfactual { add: &[(owner, donor)], ..NsCounterfactual::NONE };
            let places = [(donor, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let base_edit = (q..q, "long h(N::S); ".to_owned());
            let mut outputs = Vec::new();
            check_declarator_forms(
                fe,
                &session,
                (&file, src),
                &[("N::f", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "explicit-B-S-int",
                &mut outputs,
            );
            let b_id = terminal(fe, (&file, src), "N::b");
            assert!(respell_admissible(&session, b_id, 1, owner, false).is_ok());
            assert_eq!(
                respell_admissible(&session, b_id, 1, owner, true),
                Err(RequalReason::QualifierGlues)
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                let edit = respell_namespace_declarator_admissible(&session, b_id, 1, owner, form)
                    .unwrap_or_else(|r| panic!("explicit-Box-int {form:?}: {r:?}"));
                let mut edits =
                    spelling_edits_after(fe, src, &edit, form, "N::b", prefix_len("N::b"));
                edits.push(base_edit.clone());
                outputs.push((format!("explicit-Box-int-{form:?}"), apply_edits(src, edits), None));
            }
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

/// Alias-template specializations and defaulted class-template arguments can
/// trigger instantiation-time ADL/operator lookup (`[temp.dep.candidate]`,
/// `[basic.lookup.argdep]`) in the re-entered namespace (`[dcl.meaning.general]`,
/// `[basic.lookup.general]`), retargeting `N::f(...)` to another overload when
/// a new `h(N::S)` or `operator+(N::S)` is pasted into `N`. Explicit-argument
/// unconstrained class-template specializations (`B<S, int>`, `Box<int>`) still
/// certify.
#[test]
fn namespace_declarator_counterfactual_own_signature_alias_and_defaulted_templates() {
    let scratch = Scratch::new();
    check_adl_template_fail_closed_case(
        &scratch,
        "sig-alias-adl-call",
        concat!(
            "int g;\n",
            "template<class X> int h(X);\n",
            "template<class X> using A = decltype(h(X{}));\n",
            "namespace N {\n",
            "  struct S {};\n",
            "  void f(int);\n",
            "  void f(long);\n",
            "  /*Q*/\n",
            "}\n",
            "namespace plan_bad { long h(N::S); }\n",
            "void N::f(A<S> x) { (void)x; g = 1; }\n",
            "int main() { N::f(0); return g != 1; }\n",
        ),
        "long h(N::S); ",
    );
    check_adl_template_fail_closed_case(
        &scratch,
        "sig-alias-adl-op",
        concat!(
            "int g;\n",
            "template<class X> int operator+(X);\n",
            "template<class X> using P = decltype(+X{});\n",
            "namespace N {\n",
            "  struct S {};\n",
            "  void f(int);\n",
            "  void f(long);\n",
            "  /*Q*/\n",
            "}\n",
            "namespace plan_bad { long operator+(N::S); }\n",
            "void N::f(P<S> x) { (void)x; g = 1; }\n",
            "int main() { N::f(0); return g != 1; }\n",
        ),
        "long operator+(N::S); ",
    );
    check_adl_template_fail_closed_case(
        &scratch,
        "sig-default-arg-adl-call",
        concat!(
            "int g;\n",
            "template<class X> int h(X);\n",
            "template<class X, class Y = decltype(h(X{}))> struct B {};\n",
            "namespace N {\n",
            "  struct S {};\n",
            "  void f(B<S, int>);\n",
            "  void f(B<S, long>);\n",
            "  /*Q*/\n",
            "}\n",
            "namespace plan_bad { long h(N::S); }\n",
            "void N::f(B<S> x) { (void)x; g = 1; }\n",
            "int main() { N::f(B<N::S, int>{}); return g != 1; }\n",
        ),
        "long h(N::S); ",
    );
    check_explicit_class_template_positive_control(&scratch);
}

/// Untouched `constexpr` constants declared after the edit front certify when
/// their type, initializer, and references stay stable, while shadowing `K` in
/// `N` or rebinding an initializer dependency refuses with `SignatureUnstable`
/// (`[dcl.meaning.general]`, `[basic.lookup.general]`).
#[test]
fn namespace_declarator_counterfactual_own_signature_constexpr_value_after_front() {
    let scratch = Scratch::new();
    let src = concat!(
        "int g;\n",
        "using T = int;\n",
        "namespace plan_ok { using U = long; }\n",
        "namespace plan_shadow { constexpr int K = 8; }\n",
        "namespace N {\n",
        "  void f(int (&)[4]);\n",
        "  void f(int (&)[8]);\n",
        "  /*Q*/\n",
        "}\n",
        "constexpr int K = 4;\n",
        "void N::f(int (&a)[K]) { g = a[0]; }\n",
        "int main() { int arr[4] = {7, 0, 0, 0}; N::f(arr); return g != 7; }\n",
    );
    let file = scratch.write("sig-constexpr-after-front.cpp", src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&file, src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };

            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            let ok_cf = NsCounterfactual { add: &[(owner, ok_alias)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_alias, q_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let base_edit = (q..q, "using U = long; ".to_owned());
            let mut outputs = Vec::new();
            check_declarator_forms(
                fe,
                &ok_session,
                (&file, src),
                &[("N::f", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "constexpr-K-untouched",
                &mut outputs,
            );

            let shadow_k = first_var_in(ast, &["plan_shadow"]);
            assert_add_rebind_refused(
                fe,
                (owner, shadow_k, q_loc),
                (f_id, f_nns),
                "constexpr-K-shadowed-in-N",
            );
            outputs.push((
                "constexpr-K-shadow-link".to_owned(),
                apply_edits(src, vec![(q..q, "constexpr int K = 8; ".to_owned())]),
                Some("undefined reference"),
            ));
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(&scratch, label, edited, compat, *expected_err);
        }
    }

    check_constexpr_indirect_rebind(&scratch);
}

fn check_constexpr_indirect_rebind(scratch: &Scratch) {
    let indirect_src = concat!(
        "int g;\n",
        "constexpr int M = 4;\n",
        "namespace D { constexpr int M = 8; }\n",
        "namespace plan_bad { using namespace ::D; }\n",
        "/*P*/\n",
        "constexpr int K = M;\n",
        "namespace N {\n",
        "  void f(int (&)[4]);\n",
        "  void f(int (&)[8]);\n",
        "}\n",
        "void N::f(int (&a)[K]) { g = a[0]; }\n",
        "int main() { int arr[4] = {7, 0, 0, 0}; N::f(arr); return g != 7; }\n",
    );
    let indirect_file = scratch.write("sig-constexpr-indirect.cpp", indirect_src);
    for compat in [19, 22] {
        parse_at_compat(&indirect_file, indirect_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let p = indirect_src.find("/*P*/").unwrap();
            let p_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(p).unwrap());
            let bad_udir = first_using_directive(ast, &["plan_bad"]);
            let cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
            let places = [(bad_udir, p_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let f_id = terminal(fe, (&indirect_file, indirect_src), "N::f");
            assert_signature_unstable_all_forms(
                &session,
                (tu, owner),
                (f_id, None),
                1,
                false,
                "constexpr-K-indirect-M-rebind",
            );
        });
    }
}

/// Deep DAG of post-front `constexpr` constants (`K0..K20` with 3x fan-out
/// `K_{i+1} = (K_i + K_i + K_i) / 3`) verifies in linear time via memoization
/// and indexed written-reference spans rather than `O(3^L * refs)` recursion,
/// while still refusing when `K0` depends on a rebound name.
#[test]
fn namespace_declarator_counterfactual_own_signature_constexpr_chain_memo() {
    use std::fmt::Write as _;

    let scratch = Scratch::new();
    let mut chain = String::new();
    for i in 1..=20 {
        let prev = i - 1;
        let _ = writeln!(chain, "constexpr int K{i} = (K{prev} + K{prev} + K{prev}) / 3;");
    }
    check_constexpr_chain_ok(&scratch, &chain);
    check_constexpr_chain_rebind(&scratch, &chain);
}

fn check_constexpr_chain_ok(scratch: &Scratch, chain: &str) {
    use std::time::{Duration, Instant};

    let ok_src = format!(
        concat!(
            "int g;\n",
            "namespace plan_ok {{ using U = long; }}\n",
            "namespace N {{\n",
            "  void f(int (&)[4]);\n",
            "  void f(int (&)[8]);\n",
            "  /*Q*/\n",
            "}}\n",
            "constexpr int K0 = 4;\n",
            "{chain}",
            "void N::f(int (&a)[K20]) {{ g = a[0]; }}\n",
            "int main() {{ int arr[4] = {{7, 0, 0, 0}}; N::f(arr); return g != 7; }}\n",
        ),
        chain = chain,
    );
    let ok_file = scratch.write("sig-constexpr-chain-ok.cpp", &ok_src);
    for compat in [19, 22] {
        let (compiled, elapsed) = parse_at_compat(&ok_file, &ok_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = ok_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            let ok_cf = NsCounterfactual { add: &[(owner, ok_alias)], ..NsCounterfactual::NONE };
            let ok_places = [(ok_alias, q_loc)];
            let ok_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &ok_cf,
                &ok_places,
            )
            .unwrap();
            let base_edit = (q..q, "using U = long; ".to_owned());
            let mut outputs = Vec::new();
            let started = Instant::now();
            check_declarator_forms(
                fe,
                &ok_session,
                (&ok_file, &ok_src),
                &[("N::f", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "constexpr-chain-K20-ok",
                &mut outputs,
            );
            (outputs, started.elapsed())
        });
        assert!(
            elapsed < Duration::from_secs(2),
            "K0..K20 certification took {elapsed:?} at compat {compat}"
        );
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

fn check_constexpr_chain_rebind(scratch: &Scratch, chain: &str) {
    use std::time::{Duration, Instant};

    let bad_src = format!(
        concat!(
            "int g;\n",
            "constexpr int M = 4;\n",
            "namespace D {{ constexpr int M = 8; }}\n",
            "namespace plan_bad {{ using namespace ::D; }}\n",
            "/*P*/\n",
            "constexpr int K0 = M;\n",
            "{chain}",
            "namespace N {{\n",
            "  void f(int (&)[4]);\n",
            "  void f(int (&)[8]);\n",
            "}}\n",
            "void N::f(int (&a)[K20]) {{ g = a[0]; }}\n",
            "int main() {{ int arr[4] = {{7, 0, 0, 0}}; N::f(arr); return g != 7; }}\n",
        ),
        chain = chain,
    );
    let bad_file = scratch.write("sig-constexpr-chain-bad.cpp", &bad_src);
    for compat in [19, 22] {
        let elapsed = parse_at_compat(&bad_file, &bad_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let p = bad_src.find("/*P*/").unwrap();
            let p_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(p).unwrap());
            let bad_udir = first_using_directive(ast, &["plan_bad"]);
            let cf = NsCounterfactual { add: &[(tu, bad_udir)], ..NsCounterfactual::NONE };
            let places = [(bad_udir, p_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let f_id = terminal(fe, (&bad_file, &bad_src), "N::f");
            let started = Instant::now();
            assert_signature_unstable_all_forms(
                &session,
                (tu, owner),
                (f_id, None),
                1,
                false,
                "constexpr-chain-K20-rebind",
            );
            started.elapsed()
        });
        assert!(
            elapsed < Duration::from_secs(2),
            "K0..K20 refusal took {elapsed:?} at compat {compat}"
        );
    }
}

/// Pre-front unconstrained class templates whose used default template
/// arguments are strictly identity-only (standard library containers
/// `std::vector<int>`, `std::unique_ptr<int>`, `std::map<int, int>` and user
/// `Al<X>` / identity-alias defaults) certify and compile/run cleanly, while
/// non-identity defaults (`decltype`, non-identity alias, non-type expression),
/// constrained class templates, and post-front defaulted class templates still
/// fail closed with `SignatureUnstable`.
#[test]
fn namespace_declarator_counterfactual_own_signature_identity_defaulted_templates() {
    let scratch = Scratch::new();
    check_std_defaulted_templates(&scratch);
    check_user_identity_defaulted_templates(&scratch);

    // Non-identity alias default (`A<X>` with `decltype(h(X{}))`) refuses.
    check_adl_template_fail_closed_case(
        &scratch,
        "sig-default-arg-non-identity-alias",
        concat!(
            "int g;\n",
            "template<class X> int h(X);\n",
            "template<class X> using A = decltype(h(X{}));\n",
            "template<class X, class Y = A<X>> struct B2 {};\n",
            "namespace N {\n",
            "  struct S {};\n",
            "  void f(B2<S, int>);\n",
            "  void f(B2<S, long>);\n",
            "  /*Q*/\n",
            "}\n",
            "namespace plan_bad { long h(N::S); }\n",
            "void N::f(B2<S> x) { (void)x; g = 1; }\n",
            "int main() { N::f(B2<N::S, int>{}); return g != 1; }\n",
        ),
        "long h(N::S); ",
    );

    // Non-type default expression (`sizeof(h(X{}))`) refuses.
    check_adl_template_fail_closed_case(
        &scratch,
        "sig-default-arg-nttp-expr",
        concat!(
            "int g;\n",
            "template<class X> char h(X);\n",
            "template<class X, unsigned long K = sizeof(h(X{}))> struct B3 {};\n",
            "namespace N {\n",
            "  struct S {};\n",
            "  void f(B3<S, sizeof(char)>);\n",
            "  void f(B3<S, sizeof(double)>);\n",
            "  /*Q*/\n",
            "}\n",
            "namespace plan_bad { double h(N::S); }\n",
            "void N::f(B3<S> x) { (void)x; g = 1; }\n",
            "int main() { N::f(B3<N::S, sizeof(char)>{}); return g != 1; }\n",
        ),
        "double h(N::S); ",
    );

    // Constrained class template and post-front defaulted class template refuse.
    check_constrained_and_post_front_defaulted_refusals(&scratch);
}

fn check_std_defaulted_templates(scratch: &Scratch) {
    let std_src = concat!(
        "#include <map>\n",
        "#include <memory>\n",
        "#include <vector>\n",
        "int g;\n",
        "namespace plan_ok { using U = long; }\n",
        "namespace N {\n",
        "  void fv(std::vector<int>);\n",
        "  void fu(std::unique_ptr<int>);\n",
        "  void fm(std::map<int, int>);\n",
        "  template<class T> void ft(std::vector<T>);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::fv(std::vector<int> v) { g += static_cast<int>(v.size()); }\n",
        "void N::fu(std::unique_ptr<int> p) { g += *p; }\n",
        "void N::fm(std::map<int, int> m) { g += m[1]; }\n",
        "template<class T> void N::ft(std::vector<T> v) { g += static_cast<int>(v[0]); }\n",
        "int main() {\n",
        "  N::fv(std::vector<int>{1, 2});\n",
        "  N::fu(std::make_unique<int>(10));\n",
        "  std::map<int, int> m; m[1] = 20; N::fm(m);\n",
        "  N::ft(std::vector<int>{10});\n",
        "  return g != 42;\n",
        "}\n",
    );
    let std_file = scratch.write("sig-std-defaulted.cpp", std_src);
    let std_targets = [("N::fv", false), ("N::fu", false), ("N::fm", false), ("N::ft", false)];
    for compat in [19, 22] {
        let compiled = parse_at_compat(&std_file, std_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = std_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            let cf = NsCounterfactual { add: &[(owner, ok_alias)], ..NsCounterfactual::NONE };
            let places = [(ok_alias, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let base_edit = (q..q, "using U = long; ".to_owned());
            let mut outputs = Vec::new();
            check_declarator_forms(
                fe,
                &session,
                (&std_file, std_src),
                &std_targets,
                1,
                owner,
                true,
                Some(&base_edit),
                "std-defaulted",
                &mut outputs,
            );
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

fn check_user_identity_defaulted_templates(scratch: &Scratch) {
    let user_src = concat!(
        "int g;\n",
        "template<class X> struct Al {};\n",
        "template<class X> using Id = Al<X>;\n",
        "template<class X, class Y = Al<X>> struct B { int v; };\n",
        "template<class X, class Y = Id<X>> struct BId { int v; };\n",
        "namespace plan_ok { using U = long; }\n",
        "namespace N {\n",
        "  struct S {};\n",
        "  void f1(B<S>);\n",
        "  void f2(BId<S>);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::f1(B<S> x) { g += x.v; }\n",
        "void N::f2(BId<S> x) { g += x.v; }\n",
        "int main() { N::f1(B<N::S>{20}); N::f2(BId<N::S>{22}); return g != 42; }\n",
    );
    let user_file = scratch.write("sig-user-identity-defaulted.cpp", user_src);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&user_file, user_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = user_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            let cf = NsCounterfactual { add: &[(owner, ok_alias)], ..NsCounterfactual::NONE };
            let places = [(ok_alias, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let base_edit = (q..q, "using U = long; ".to_owned());
            let mut outputs = Vec::new();
            check_declarator_forms(
                fe,
                &session,
                (&user_file, user_src),
                &[("N::f1", false), ("N::f2", false)],
                1,
                owner,
                true,
                Some(&base_edit),
                "user-identity-defaulted",
                &mut outputs,
            );
            outputs
        });
        for (label, edited, expected_err) in &compiled {
            clang_compile_and_check_cxx2c(scratch, label, edited, compat, *expected_err);
        }
    }
}

fn check_constrained_and_post_front_defaulted_refusals(scratch: &Scratch) {
    let constrained_src = concat!(
        "template<class X> struct Al {};\n",
        "template<class X, class Y = Al<X>> requires true struct Constrained {};\n",
        "namespace plan_ok { using U = long; }\n",
        "namespace N {\n",
        "  struct S {};\n",
        "  void f(Constrained<S>);\n",
        "  /*Q*/\n",
        "}\n",
        "void N::f(Constrained<S>) {}\n",
    );
    let constrained_file = scratch.write("sig-constrained-defaulted.cpp", constrained_src);
    for compat in [19, 22] {
        parse_at_compat(&constrained_file, constrained_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let owner = NsRef::Real(ns(ast, &["N"]));
            let q = constrained_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let f_id = terminal(fe, (&constrained_file, constrained_src), "N::f");
            let QualLink::Entry(f_nns) = ast.written_refs.get(f_id).qualifier.link() else {
                panic!("missing Nns for N::f");
            };
            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            assert_add_rebind_refused(
                fe,
                (owner, ok_alias, q_loc),
                (f_id, f_nns),
                "constrained-defaulted",
            );
        });
    }

    let post_front_src = concat!(
        "template<class X> struct Al {};\n",
        "namespace plan_ok { using U = long; }\n",
        "/*P*/\n",
        "template<class X, class Y = Al<X>> struct PostFront {};\n",
        "namespace N {\n",
        "  struct S {};\n",
        "  void f(PostFront<S>);\n",
        "}\n",
        "void N::f(PostFront<S>) {}\n",
    );
    let post_front_file = scratch.write("sig-post-front-defaulted.cpp", post_front_src);
    for compat in [19, 22] {
        parse_at_compat(&post_front_file, post_front_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let owner = NsRef::Real(ns(ast, &["N"]));
            let p = post_front_src.find("/*P*/").unwrap();
            let p_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(p).unwrap());
            let ok_alias = first_type_alias(ast, &["plan_ok"]);
            let cf = NsCounterfactual { add: &[(tu, ok_alias)], ..NsCounterfactual::NONE };
            let places = [(ok_alias, p_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let f_id = terminal(fe, (&post_front_file, post_front_src), "N::f");
            assert_signature_unstable_all_forms(
                &session,
                (tu, owner),
                (f_id, None),
                1,
                false,
                "post-front-defaulted",
            );
        });
    }
}

/// WP-4707 F7 ([dcl.meaning.general], [basic.lookup.general]): a post-front
/// `constexpr` variable (or the declarator itself) whose extent starts or ends
/// inside a macro expansion fails closed with `SignatureUnstable` instead of
/// collecting an empty written-ref span when `lo` and `hi` share one expansion
/// location. Covers function-like macros, object-like macros, macro-defined
/// function declarators, the plain non-macro control, and a benign
/// initializer-only macro whose variable extent stays in file locations.
const MACRO_EXTENT_REPROS: &[(&str, &str, &str)] = &[
    (
        "func-macro-post-front-var",
        concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define DEF(n, e) constexpr int n = e;\n",
            "namespace P {\n",
            "  namespace plan_bad { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  DEF(K, V)\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
        "constexpr int V = 8;",
    ),
    (
        "obj-macro-post-front-var",
        concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define KDEF constexpr int K = V;\n",
            "namespace P {\n",
            "  namespace plan_bad { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  KDEF\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
        "constexpr int V = 8;",
    ),
    (
        "plain-post-front-var-control",
        concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "namespace P {\n",
            "  namespace plan_bad { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr int K = V;\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
        "constexpr int V = 8;",
    ),
    (
        "macro-defined-declarator",
        concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define FNDEF void P::N::f(int (&a)[V]) { g = a[0]; }\n",
            "namespace P {\n",
            "  namespace plan_bad { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); /*Q*/ }\n",
            "}\n",
            "FNDEF\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
        "constexpr int V = 8;",
    ),
];

fn verify_macro_extent_repro_under_clang(scratch: &Scratch, label: &str, src: &str, paste: &str) {
    let edited = src.replacen("/*Q*/", paste, 1);
    for compiler in ["clang++-19", "clang++-22"] {
        let orig_out = scratch.0.join(format!("{label}-{compiler}-orig"));
        let orig_src = scratch.write(&format!("{label}-{compiler}-orig.cpp"), src);
        let status = Command::new(compiler)
            .args(["-std=c++20", "-o"])
            .arg(&orig_out)
            .arg(&orig_src)
            .status()
            .expect("run clang");
        assert!(status.success(), "{compiler} orig compile failed for {label}");
        let run_st = Command::new(&orig_out).status().expect("run orig");
        assert!(run_st.success(), "{compiler} orig run failed for {label}");

        let bad_out = scratch.0.join(format!("{label}-{compiler}-bad"));
        let bad_src = scratch.write(&format!("{label}-{compiler}-bad.cpp"), &edited);
        let bad_st = Command::new(compiler)
            .args(["-std=c++20", "-o"])
            .arg(&bad_out)
            .arg(&bad_src)
            .output()
            .expect("run clang bad");
        assert!(!bad_st.status.success(), "{compiler} edited unexpectedly linked for {label}");
    }
}

#[test]
fn namespace_declarator_counterfactual_own_signature_macro_extents() {
    let scratch = Scratch::new();

    for &(label, src, paste) in MACRO_EXTENT_REPROS {
        let file = scratch.write(&format!("sig-{label}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let outer_ns = NsRef::Real(ns(ast, &["P"]));
                let inner_ns = NsRef::Real(ns(ast, &["P", "N"]));
                let add_dest =
                    if label == "macro-defined-declarator" { inner_ns } else { outer_ns };
                let q = src.find("/*Q*/").unwrap();
                let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
                let bad_v = first_var_in(ast, &["P", "plan_bad"]);
                let cf = NsCounterfactual { add: &[(add_dest, bad_v)], ..NsCounterfactual::NONE };
                let places = [(bad_v, q_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap();
                let f_id = ast
                    .written_refs
                    .iter()
                    .find(|&(_, r)| {
                        r.role == RefRole::Redecl
                            && r.entity.is_some_and(|e| {
                                ast.decls
                                    .get(e)
                                    .name()
                                    .as_ident()
                                    .is_some_and(|s| ast.symbols().as_str(s) == "f")
                            })
                    })
                    .map(|(id, _)| id)
                    .expect("f declarator row");
                if label == "macro-defined-declarator" {
                    assert!(
                        respell_admissible(&session, f_id, 0, tu, false).is_err(),
                        "{label} plain keep"
                    );
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert!(
                            respell_namespace_declarator_admissible(
                                &session, f_id, 2, inner_ns, form
                            )
                            .is_err(),
                            "{label} {form:?}"
                        );
                    }
                } else {
                    assert_signature_unstable_all_forms(
                        &session,
                        (tu, inner_ns),
                        (f_id, None),
                        2,
                        false,
                        label,
                    );
                }
            });
        }
        verify_macro_extent_repro_under_clang(&scratch, label, src, paste);
    }

    // Benign initializer-only macro (lo=`constexpr`, hi=`;` are both file locs) still certifies.
    let benign_src = concat!(
        "int g;\n",
        "#define FOUR 4\n",
        "namespace P {\n",
        "  namespace plan_ok { using U = long; }\n",
        "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
        "  /*Q*/\n",
        "  constexpr int K = FOUR;\n",
        "}\n",
        "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
        "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
    );
    let benign_file = scratch.write("sig-benign-init-macro.cpp", benign_src);
    for compat in [19, 22] {
        parse_at_compat(&benign_file, benign_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let outer_ns = NsRef::Real(ns(ast, &["P"]));
            let q = benign_src.find("/*Q*/").unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
            let ok_alias = first_type_alias(ast, &["P", "plan_ok"]);
            let cf = NsCounterfactual { add: &[(outer_ns, ok_alias)], ..NsCounterfactual::NONE };
            let places = [(ok_alias, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let f_id = terminal(fe, (&benign_file, benign_src), "P::N::f");
            assert!(
                respell_admissible(&session, f_id, 0, tu, false).is_ok(),
                "compat {compat}: benign initializer macro should still certify",
            );
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MatrixPasteKind {
    Alias,
    Var,
    Fn,
    Directive,
    NsAlias,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MatrixDest {
    P,
    N,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MatrixExpect {
    Certify,
    /// Certify in keep, plain unrooted/rooted, `Unrooted`, and `ParenthesizedRooted`;
    /// `TrailingReturn` may refuse for macro-return rewrite (never `SignatureUnstable`).
    CertifyMacroPrefix,
    /// Preceding token is itself a macro (`VOID P::N::f`): keep, plain unrooted,
    /// and `Unrooted` certify; plain rooted (`QualifierGlues`), `ParenthesizedRooted`
    /// (`QualifierIsMacro`), and `TrailingReturn` (`InsideMacroInvocation`) refuse
    /// for macro-boundary reasons, never `SignatureUnstable`.
    CertifyMacroReturnToken,
    /// Body opening `{` or parameter suffix is macro-expanded: keep,
    /// plain unrooted, plain rooted, and `Unrooted` certify; `ParenthesizedRooted`
    /// and `TrailingReturn` refuse with `InsideMacroInvocation`, never
    /// `SignatureUnstable`.
    CertifyMacroBodyStart,
    /// Refuse in all five forms with `SignatureUnstable` (or macro refusal on
    /// macro-expanded declarator-id / trailing return).
    Refuse,
}

struct MatrixRow {
    label: &'static str,
    kind: MatrixPasteKind,
    dest: MatrixDest,
    expect: MatrixExpect,
    paste: &'static str,
    src: &'static str,
}

const OWN_SIG_COVERAGE_MATRIX: &[MatrixRow] = &[
    // --- M1: direct name rebind, directive variant, unrelated control ---
    MatrixRow {
        label: "m1_direct_alias_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "m1_direct_directive_refuse",
        kind: MatrixPasteKind::Directive,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "using namespace P::D;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace D { using T = long; }\n",
            "  namespace plan { using namespace P::D; }\n",
            "  namespace N { void f(int); void f(long); /*Q*/ }\n",
            "}\n",
            "void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "m1_unrelated_paste_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    // --- F1: alias-template, class-default, and variable-template ADL ---
    MatrixRow {
        label: "f1_alias_template_adl_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "long h(S);",
        src: concat!(
            "int g;\n",
            "template<class X> int h(X);\n",
            "template<class X> using Res = decltype(h(X{}));\n",
            "namespace P {\n",
            "  struct S {};\n",
            "  namespace plan { long h(S); }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(Res<P::S> x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f1_class_default_adl_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "long h(S);",
        src: concat!(
            "int g;\n",
            "template<class X> int h(X);\n",
            "template<class X, class R = decltype(h(X{}))> struct Box {};\n",
            "namespace P {\n",
            "  struct S {};\n",
            "  namespace plan { long h(S); }\n",
            "  namespace N { void f(Box<S, int>); void f(Box<S, long>); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(Box<P::S> x) { g = 1; }\n",
            "int main() { P::N::f(Box<P::S, int>{}); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f1_vartemplate_adl_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "int h(S);",
        src: concat!(
            "int g;\n",
            "template<class X> char h(X);\n",
            "template<class X> constexpr int vt = sizeof(h(X{}));\n",
            "namespace P {\n",
            "  struct S {};\n",
            "  namespace plan { int h(S); }\n",
            "  namespace N { void f(int (&)[1]); void f(int (&)[4]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[vt<P::S>]) { g = a[0]; }\n",
            "int main() { int arr[1] = {7}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    // --- F7: macro-defined post-front variables and declarator ---
    MatrixRow {
        label: "f7_def_k_v_refuse",
        kind: MatrixPasteKind::Var,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int V = 8;",
        src: concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define DEF(name, val) constexpr int name = val;\n",
            "namespace P {\n",
            "  namespace plan { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  DEF(K, V)\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f7_kdef_refuse",
        kind: MatrixPasteKind::Var,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int V = 8;",
        src: concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define KDEF constexpr int K = V;\n",
            "namespace P {\n",
            "  namespace plan { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  KDEF\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f7_macro_declarator_refuse",
        kind: MatrixPasteKind::Var,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int V = 8;",
        src: concat!(
            "int g;\n",
            "constexpr int V = 4;\n",
            "#define FNDEF void P::N::f(int (&a)[V]) { g = a[0]; }\n",
            "namespace P {\n",
            "  namespace plan { constexpr int V = 8; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); /*Q*/ }\n",
            "}\n",
            "FNDEF\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    // --- F8/F11: direct alias/typedef macro forms (refuse + benign certify) ---
    MatrixRow {
        label: "f8_alias_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ALIAS(n, t) using n = t;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  ALIAS(T2, T)\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_alias_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ALIAS(n, t) using n = t;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  ALIAS(T2, T)\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_td_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TD(t, n) typedef t n;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  TD(T, T2)\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_td_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TD(t, n) typedef t n;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  TD(T, T2)\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_objmacro_rhs_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = TT;\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_objmacro_rhs_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = TT;\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnmacro_rhs_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = ID(T);\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnmacro_rhs_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = ID(T);\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_plain_alias_control_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = T;\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_plain_alias_control_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using T2 = T;\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    // --- F8 through a post-front variable type (all four macro forms, refuse + benign) ---
    MatrixRow {
        label: "f8_var_alias_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ALIAS(n, t) using n = t;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  ALIAS(T2, T)\n",
            "  constexpr T2 K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_alias_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ALIAS(n, t) using n = t;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  ALIAS(T2, T)\n",
            "  constexpr T2 K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_td_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TD(t, n) typedef t n;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  TD(T, T2)\n",
            "  constexpr T2 K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_td_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TD(t, n) typedef t n;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  TD(T, T2)\n",
            "  constexpr T2 K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_objmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr TT K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_objmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr TT K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr ID(T) K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_var_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr ID(T) K = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    // --- F8 through a function-type typedef parameter (all four macro forms, refuse + benign) ---
    MatrixRow {
        label: "f8_fnty_alias_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define FALIAS(n, t) using n = void(t);\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  FALIAS(F, T)\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_alias_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define FALIAS(n, t) using n = void(t);\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  FALIAS(F, T)\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_td_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define FTD(t, n) typedef void n(t);\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  FTD(T, F)\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_td_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define FTD(t, n) typedef void n(t);\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  FTD(T, F)\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_objmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  using F = void(TT);\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_objmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define TT T\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  using F = void(TT);\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_fnmacro_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  using F = void(ID(T));\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f8_fnty_fnmacro_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(void (*)(int)); void f(void (*)(long)); }\n",
            "  /*Q*/\n",
            "  using F = void(ID(T));\n",
            "}\n",
            "void P::N::f(P::F *cb) { g = 1; }\n",
            "void cb_i(int) {}\n",
            "int main() { P::N::f(&cb_i); return g == 1 ? 0 : 1; }\n",
        ),
    },
    // --- F9: benign macro endpoints certify, rebinding paste refuses ---
    MatrixRow {
        label: "f9_noinl_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::CertifyMacroPrefix,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define NOINL __attribute__((noinline))\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "NOINL void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_noinl_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define NOINL __attribute__((noinline))\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "NOINL void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_macro_ret_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::CertifyMacroReturnToken,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define VOID void\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "VOID P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_macro_ret_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define VOID void\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "VOID P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_nomacro_control_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define NOINL __attribute__((noinline))\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_macro_body_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::CertifyMacroBodyStart,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define BODY { g = 1; }\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) BODY\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_macro_body_end_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define END }\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) { g = 1; END\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_macro_body_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define BODY { g = 1; }\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x) BODY\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_def_k_4_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "#define DEF(name, val) constexpr int name = val;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  DEF(K, 4)\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_def_k_4_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define DEF(name, val) constexpr int name = val;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int, int (&)[4]); void f(long, int (&)[4]); }\n",
            "  /*Q*/\n",
            "  DEF(K, 4)\n",
            "}\n",
            "void P::N::f(T x, int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(1, arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_dflt_arg_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::CertifyMacroBodyStart,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define DFLT 1\n",
            "namespace P {\n",
            "  constexpr int E = 2;\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int, int); void f(long, int); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x, int y = DFLT + P::E) { g = y; }\n",
            "int main() { P::N::f(5, 3); return g == 3 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f9_dflt_arg_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define DFLT 1\n",
            "namespace P {\n",
            "  constexpr int E = 2;\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int, int); void f(long, int); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(T x, int y = DFLT + P::E) { g = y; }\n",
            "int main() { P::N::f(5, 3); return g == 3 ? 0 : 1; }\n",
        ),
    },
    // --- F14: macro-written name directly in declarator signature ---
    MatrixRow {
        label: "f14_sig_id_t_benign_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::CertifyMacroBodyStart,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(ID(T) x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f14_sig_id_t_rebind_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "#define ID(t) t\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(ID(T) x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    // --- F10: content rule (sizeof, alignof, enum underlying, cast, var sizeof, pre-front controls, identity-only control) ---
    MatrixRow {
        label: "f10_sizeof_class_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::W)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_sizeof_class_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  struct W { T m; };\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::W)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_alignof_class_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "}\n",
            "void P::N::f(int (&a)[alignof(P::W)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_alignof_class_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  struct W { T m; };\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[alignof(P::W)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_sizeof_prefront_fwddecl_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  struct W;\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::W)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_sizeof_enum_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  enum E : T { e0 };\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::E)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_sizeof_enum_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  enum E : T { e0 };\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::E)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_cast_enum_content_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = unsigned;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = unsigned; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  enum E : T { e0 };\n",
            "}\n",
            "void P::N::f(int (&a)[(P::E)-1 < (P::E)0 ? 4 : 8]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_arith_op_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using U = long;",
        src: concat!(
            "int g;\n",
            "constexpr int A = 1;\n",
            "constexpr int B = 2;\n",
            "namespace P {\n",
            "  namespace plan { using U = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr int K = (A | B) + 1;\n",
            "}\n",
            "void P::N::f(int (&a)[P::K < 6 ? 4 : 8]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_var_sizeof_class_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "  constexpr int K = sizeof(W);\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_var_sizeof_class_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  struct W { T m; };\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr int K = sizeof(W);\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_member_typedef_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "template<class X> struct Box {};\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(Box<int>); void f(Box<long>); }\n",
            "  /*Q*/\n",
            "  struct W { using type = T; };\n",
            "}\n",
            "void P::N::f(Box<P::W::type> x) { g = 1; }\n",
            "int main() { P::N::f(Box<int>{}); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_value_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  struct W { enum : unsigned { sz = sizeof(T) }; };\n",
            "}\n",
            "void P::N::f(int (&a)[P::W::sz]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_identity_only_class_param_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "template<class X> struct Box {};\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "  namespace N { void f(W *, Box<W>); }\n",
            "}\n",
            "void P::N::f(P::W *p, Box<P::W> b) { g = 1; }\n",
            "int main() { P::N::f(nullptr, Box<P::W>{}); return g == 1 ? 0 : 1; }\n",
        ),
    },
    // --- F13: declarator groups ---
    MatrixRow {
        label: "group_typedef_t3_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  typedef T T2, T3;\n",
            "}\n",
            "void P::N::f(P::T3 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "group_var_k0_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr T J = 0, K0 = 0;\n",
            "}\n",
            "void P::N::f(int (&a)[sizeof(P::K0)]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    // --- Value/alias contexts: decltype, noexcept(expr), nsalias, using-decl, constexpr fn bound ---
    MatrixRow {
        label: "ctx_decltype_var_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "  using T2 = decltype(W::m);\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "ctx_noexcept_sizeof_class_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int) noexcept(true); }\n",
            "  /*Q*/\n",
            "  struct W { T m; };\n",
            "}\n",
            "void P::N::f(int x) noexcept(sizeof(P::W) == 4) { g = x; }\n",
            "int main() { P::N::f(5); return g == 5 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "ctx_noexcept_sizeof_class_prefront_certify",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Certify,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  struct W { T m; };\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int) noexcept(true); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int x) noexcept(sizeof(P::W) == 4) { g = x; }\n",
            "int main() { P::N::f(5); return g == 5 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "ctx_nsalias_post_front_refuse",
        kind: MatrixPasteKind::NsAlias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "namespace M = Other;",
        src: concat!(
            "int g;\n",
            "namespace M { using T = int; }\n",
            "namespace Other { using T = long; }\n",
            "namespace P {\n",
            "  namespace plan { namespace M = Other; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  namespace A = M;\n",
            "}\n",
            "void P::N::f(P::A::T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "ctx_usingdecl_post_front_refuse",
        kind: MatrixPasteKind::NsAlias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "namespace M = Other;",
        src: concat!(
            "int g;\n",
            "namespace M { using T = int; }\n",
            "namespace Other { using T = long; }\n",
            "namespace P {\n",
            "  namespace plan { namespace M = Other; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  using M::T;\n",
            "}\n",
            "void P::N::f(P::T x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "ctx_constexpr_fn_array_bound_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "  constexpr int get_sz() { return sizeof(T); }\n",
            "}\n",
            "void P::N::f(int (&a)[P::get_sz()]) { g = a[0]; }\n",
            "int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_op_overload_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int operator|(E, E) { return 4; }",
        src: concat!(
            "int g;\n",
            "namespace P {\n",
            "  enum E { A = 1, B = 2 };\n",
            "  namespace plan { constexpr int operator|(E, E) { return 4; } }\n",
            "  namespace N { void f(int (&)[3]); void f(int (&)[4]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[P::A | P::B]) { g = a[0]; }\n",
            "int main() { int arr[3] = {7, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_unary_op_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int operator+(E) { return 4; }",
        src: concat!(
            "int g;\n",
            "namespace P {\n",
            "  enum E { A = 3 };\n",
            "  namespace plan { constexpr int operator+(E) { return 4; } }\n",
            "  namespace N { void f(int (&)[3]); void f(int (&)[4]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[+P::A]) { g = a[0]; }\n",
            "int main() { int arr[3] = {7, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_cmp_op_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr bool operator<(E, E) { return true; }",
        src: concat!(
            "int g;\n",
            "namespace P {\n",
            "  enum E { A = 1, B = 2 };\n",
            "  namespace plan { constexpr bool operator<(E, E) { return true; } }\n",
            "  namespace N { void f(int (&)[4]); void f(int (&)[8]); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(int (&a)[P::B < P::A ? 4 : 8]) { g = a[0]; }\n",
            "int main() { int arr[8] = {7, 0, 0, 0, 0, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_op_var_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int operator|(E, E) { return 4; }",
        src: concat!(
            "int g;\n",
            "namespace P {\n",
            "  enum E { A = 1, B = 2 };\n",
            "  namespace plan { constexpr int operator|(E, E) { return 4; } }\n",
            "  namespace N { void f(int (&)[3]); void f(int (&)[4]); }\n",
            "  /*Q*/\n",
            "  constexpr int K = A | B;\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[3] = {7, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_nttp_enum_op_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int operator|(E, E) { return 4; }",
        src: concat!(
            "int g;\n",
            "template<int K> struct Box { int v; };\n",
            "namespace P {\n",
            "  enum E { A = 1, B = 2 };\n",
            "  namespace plan { constexpr int operator|(E, E) { return 4; } }\n",
            "  namespace N { void f(Box<3>); void f(Box<4>); }\n",
            "  /*Q*/\n",
            "}\n",
            "void P::N::f(Box<P::A | P::B> b) { g = b.v; }\n",
            "int main() { P::N::f(Box<3>{7}); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f10_enum_op_global_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "constexpr int operator|(::E, ::E) { return 4; }",
        src: concat!(
            "int g;\n",
            "enum E { A = 1, B = 2 };\n",
            "namespace P {\n",
            "  namespace plan { constexpr int operator|(::E, ::E) { return 4; } }\n",
            "  namespace N {\n",
            "    void f(int (&)[3]);\n",
            "    void f(int (&)[4]);\n",
            "    /*Q*/\n",
            "  }\n",
            "}\n",
            "void P::N::f(int (&a)[A | B]) { g = a[0]; }\n",
            "int main() { int arr[3] = {7, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f11_concept_value_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "void h(S);",
        src: concat!(
            "int g;\n",
            "template<class X> concept C = requires(X x) { h(x); };\n",
            "namespace P {\n",
            "  namespace N {\n",
            "    struct S {};\n",
            "    void f(int (&)[4]);\n",
            "    void f(int (&)[8]);\n",
            "    /*Q*/\n",
            "  }\n",
            "  namespace plan { void h(N::S); }\n",
            "}\n",
            "void P::N::f(int (&a)[C<P::N::S> ? 4 : 8]) { g = a[0]; }\n",
            "int main() { int arr[8] = {7, 0, 0, 0, 0, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f11_var_concept_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "void h(S);",
        src: concat!(
            "int g;\n",
            "template<class X> concept C = requires(X x) { h(x); };\n",
            "namespace P {\n",
            "  namespace N {\n",
            "    struct S {};\n",
            "    void f(int (&)[4]);\n",
            "    void f(int (&)[8]);\n",
            "    /*Q*/\n",
            "  }\n",
            "  namespace plan { void h(N::S); }\n",
            "  constexpr int K = C<N::S> ? 4 : 8;\n",
            "}\n",
            "void P::N::f(int (&a)[P::K]) { g = a[0]; }\n",
            "int main() { int arr[8] = {7, 0, 0, 0, 0, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f11_nttp_concept_refuse",
        kind: MatrixPasteKind::Fn,
        dest: MatrixDest::N,
        expect: MatrixExpect::Refuse,
        paste: "void h(S);",
        src: concat!(
            "int g;\n",
            "template<bool B> struct Box { int v; };\n",
            "template<class X> concept C = requires(X x) { h(x); };\n",
            "namespace P {\n",
            "  namespace N {\n",
            "    struct S {};\n",
            "    void f(Box<true>);\n",
            "    void f(Box<false>);\n",
            "    /*Q*/\n",
            "  }\n",
            "  namespace plan { void h(N::S); }\n",
            "}\n",
            "void P::N::f(Box<C<P::N::S>> b) { g = b.v; }\n",
            "int main() { P::N::f(Box<false>{7}); return g == 7 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f12_underlying_type_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  enum E : T {};\n",
            "}\n",
            "void P::N::f(__underlying_type(P::E) x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
    MatrixRow {
        label: "f12_alias_underlying_type_refuse",
        kind: MatrixPasteKind::Alias,
        dest: MatrixDest::P,
        expect: MatrixExpect::Refuse,
        paste: "using T = long;",
        src: concat!(
            "int g;\n",
            "using T = int;\n",
            "namespace P {\n",
            "  namespace plan { using T = long; }\n",
            "  namespace N { void f(int); void f(long); }\n",
            "  /*Q*/\n",
            "  enum E : T {};\n",
            "  using T2 = __underlying_type(E);\n",
            "}\n",
            "void P::N::f(P::T2 x) { g = 1; }\n",
            "int main() { P::N::f(5); return g == 1 ? 0 : 1; }\n",
        ),
    },
];

fn verify_matrix_row_under_clang(scratch: &Scratch, row: &MatrixRow) {
    let edited = row.src.replacen("/*Q*/", row.paste, 1);
    for compiler in ["clang++-19", "clang++-22"] {
        let orig_out = scratch.0.join(format!("mat-{}-{compiler}-orig", row.label));
        let orig_src = scratch.write(&format!("mat-{}-{compiler}-orig.cpp", row.label), row.src);
        let status = Command::new(compiler)
            .args(["-std=c++20", "-o"])
            .arg(&orig_out)
            .arg(&orig_src)
            .status()
            .expect("run clang orig");
        assert!(status.success(), "{compiler} orig compile failed for {}", row.label);
        let run_st = Command::new(&orig_out).status().expect("run orig");
        assert!(run_st.success(), "{compiler} orig run failed for {}", row.label);

        let edited_out = scratch.0.join(format!("mat-{}-{compiler}-edited", row.label));
        let edited_src =
            scratch.write(&format!("mat-{}-{compiler}-edited.cpp", row.label), &edited);
        let edited_build = Command::new(compiler)
            .args(["-std=c++20", "-o"])
            .arg(&edited_out)
            .arg(&edited_src)
            .output()
            .expect("run clang edited");
        match row.expect {
            MatrixExpect::Certify
            | MatrixExpect::CertifyMacroPrefix
            | MatrixExpect::CertifyMacroReturnToken
            | MatrixExpect::CertifyMacroBodyStart => {
                assert!(
                    edited_build.status.success(),
                    "{compiler} edited compile/link failed for certify row {}: {}",
                    row.label,
                    String::from_utf8_lossy(&edited_build.stderr),
                );
                let run_edited = Command::new(&edited_out).status().expect("run edited");
                assert!(
                    run_edited.success(),
                    "{compiler} edited run failed for certify row {}",
                    row.label
                );
            }
            MatrixExpect::Refuse => {
                let broke = !edited_build.status.success()
                    || !Command::new(&edited_out).status().expect("run edited").success();
                assert!(
                    broke,
                    "{compiler} edited unexpectedly compiled, linked, and passed for refuse row {}",
                    row.label
                );
            }
        }
    }
}

/// WP-4707 (`[dcl.meaning.general]`, `[basic.lookup.general]`, `[dcl.fct]/5`,
/// `[expr.sizeof]`, `[expr.alignof]`, `[dcl.enum]`, `[basic.fundamental]/14`,
/// `[over.match.oper]/3`, `[basic.lookup.argdep]`, `[temp.constr.atomic]`,
/// `[temp.dep.candidate]`, `[lex.phases]`, `[cpp.replace]`): end-to-end
/// own-signature coverage, proved exclusion, safe-list, and content-rule
/// matrix across all six declarator forms at compat 19 & 22 and clang 19 & 22.
#[test]
#[allow(clippy::too_many_lines)]
fn namespace_declarator_own_signature_coverage_matrix() {
    let scratch = Scratch::new();

    for row in OWN_SIG_COVERAGE_MATRIX {
        let file = scratch.write(&format!("mat-{}.cpp", row.label), row.src);
        for compat in [19, 22] {
            parse_at_compat(&file, row.src, compat, |fe, _, _| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let outer_ns = NsRef::Real(ns(ast, &["P"]));
                let inner_ns = NsRef::Real(ns(ast, &["P", "N"]));
                let add_dest = match row.dest {
                    MatrixDest::P => outer_ns,
                    MatrixDest::N => inner_ns,
                };
                let plan_ns = ns(ast, &["P", "plan"]);
                let added_decl = ast
                    .members(plan_ns)
                    .find(|&d| match row.kind {
                        MatrixPasteKind::Alias => {
                            matches!(
                                ast.decls.get(d).kind(),
                                DeclKind::TypeAlias | DeclKind::Typedef
                            )
                        }
                        MatrixPasteKind::Var => ast.decls.get(d).kind() == DeclKind::Var,
                        MatrixPasteKind::Fn => ast.decls.get(d).kind() == DeclKind::Function,
                        MatrixPasteKind::Directive => {
                            ast.decls.get(d).kind() == DeclKind::UsingDirective
                        }
                        MatrixPasteKind::NsAlias => {
                            ast.decls.get(d).kind() == DeclKind::NamespaceAlias
                        }
                    })
                    .unwrap_or_else(|| panic!("{}: missing {:?} in P::plan", row.label, row.kind));
                let q = row.src.find("/*Q*/").unwrap();
                let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q).unwrap());
                let cf =
                    NsCounterfactual { add: &[(add_dest, added_decl)], ..NsCounterfactual::NONE };
                let places = [(added_decl, q_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|e| panic!("{}: session error {e:?}", row.label));

                let f_id = ast
                    .written_refs
                    .iter()
                    .find(|&(_, r)| {
                        r.role == RefRole::Redecl
                            && r.entity.is_some_and(|e| {
                                ast.decls
                                    .get(e)
                                    .name()
                                    .as_ident()
                                    .is_some_and(|s| ast.symbols().as_str(s) == "f")
                            })
                    })
                    .map_or_else(
                        || panic!("{}: missing P::N::f declarator row", row.label),
                        |(id, _)| id,
                    );

                let keep = respell_admissible(&session, f_id, 0, tu, false);
                let plain_unrooted = respell_admissible(&session, f_id, 2, inner_ns, false);
                let plain_rooted = respell_admissible(&session, f_id, 2, inner_ns, true);
                let unrooted =
                    respell_namespace_declarator_admissible(&session, f_id, 2, inner_ns, Unrooted);
                let paren = respell_namespace_declarator_admissible(
                    &session,
                    f_id,
                    2,
                    inner_ns,
                    ParenthesizedRooted,
                );
                let trailing = respell_namespace_declarator_admissible(
                    &session,
                    f_id,
                    2,
                    inner_ns,
                    TrailingReturn,
                );

                match row.expect {
                    MatrixExpect::Certify => {
                        assert!(keep.is_ok(), "{}: compat {compat} keep: {keep:?}", row.label);
                        assert!(
                            plain_unrooted.is_ok(),
                            "{}: compat {compat} plain_unrooted: {plain_unrooted:?}",
                            row.label
                        );
                        assert!(
                            plain_rooted.is_ok(),
                            "{}: compat {compat} plain_rooted: {plain_rooted:?}",
                            row.label
                        );
                        assert!(
                            unrooted.is_ok(),
                            "{}: compat {compat} unrooted: {unrooted:?}",
                            row.label
                        );
                        assert!(paren.is_ok(), "{}: compat {compat} paren: {paren:?}", row.label);
                        assert!(
                            trailing.is_ok(),
                            "{}: compat {compat} trailing: {trailing:?}",
                            row.label
                        );
                    }
                    MatrixExpect::CertifyMacroPrefix => {
                        assert!(keep.is_ok(), "{}: compat {compat} keep: {keep:?}", row.label);
                        assert!(
                            plain_unrooted.is_ok(),
                            "{}: compat {compat} plain_unrooted: {plain_unrooted:?}",
                            row.label
                        );
                        assert!(
                            plain_rooted.is_ok(),
                            "{}: compat {compat} plain_rooted: {plain_rooted:?}",
                            row.label
                        );
                        assert!(
                            unrooted.is_ok(),
                            "{}: compat {compat} unrooted: {unrooted:?}",
                            row.label
                        );
                        assert!(paren.is_ok(), "{}: compat {compat} paren: {paren:?}", row.label);
                        assert_ne!(
                            trailing.err(),
                            Some(RequalReason::SignatureUnstable),
                            "{}: compat {compat} trailing must not refuse with SignatureUnstable",
                            row.label,
                        );
                    }
                    MatrixExpect::CertifyMacroReturnToken => {
                        assert!(keep.is_ok(), "{}: compat {compat} keep: {keep:?}", row.label);
                        assert!(
                            plain_unrooted.is_ok(),
                            "{}: compat {compat} plain_unrooted: {plain_unrooted:?}",
                            row.label
                        );
                        assert!(
                            unrooted.is_ok(),
                            "{}: compat {compat} unrooted: {unrooted:?}",
                            row.label
                        );
                        assert_eq!(
                            plain_rooted.err(),
                            Some(RequalReason::QualifierGlues),
                            "{}: compat {compat} plain_rooted expected QualifierGlues",
                            row.label,
                        );
                        assert!(
                            matches!(paren, Err(RequalReason::QualifierIsMacro(_))),
                            "{}: compat {compat} paren expected QualifierIsMacro, got {paren:?}",
                            row.label,
                        );
                        assert_ne!(
                            trailing.err(),
                            Some(RequalReason::SignatureUnstable),
                            "{}: compat {compat} trailing must not refuse with SignatureUnstable",
                            row.label,
                        );
                    }
                    MatrixExpect::CertifyMacroBodyStart => {
                        assert!(keep.is_ok(), "{}: compat {compat} keep: {keep:?}", row.label);
                        assert!(
                            plain_unrooted.is_ok(),
                            "{}: compat {compat} plain_unrooted: {plain_unrooted:?}",
                            row.label
                        );
                        assert!(
                            plain_rooted.is_ok(),
                            "{}: compat {compat} plain_rooted: {plain_rooted:?}",
                            row.label
                        );
                        assert!(
                            unrooted.is_ok(),
                            "{}: compat {compat} unrooted: {unrooted:?}",
                            row.label
                        );
                        assert_ne!(
                            paren.err(),
                            Some(RequalReason::SignatureUnstable),
                            "{}: compat {compat} paren must not refuse with SignatureUnstable",
                            row.label,
                        );
                        assert_ne!(
                            trailing.err(),
                            Some(RequalReason::SignatureUnstable),
                            "{}: compat {compat} trailing must not refuse with SignatureUnstable",
                            row.label,
                        );
                    }
                    MatrixExpect::Refuse => {
                        assert!(
                            keep.is_err(),
                            "{}: compat {compat} keep unexpectedly certified: {keep:?}",
                            row.label
                        );
                        assert!(
                            plain_unrooted.is_err(),
                            "{}: compat {compat} plain_unrooted unexpectedly certified: {plain_unrooted:?}",
                            row.label
                        );
                        assert!(
                            plain_rooted.is_err(),
                            "{}: compat {compat} plain_rooted unexpectedly certified: {plain_rooted:?}",
                            row.label
                        );
                        assert!(
                            unrooted.is_err(),
                            "{}: compat {compat} unrooted unexpectedly certified: {unrooted:?}",
                            row.label
                        );
                        assert!(
                            paren.is_err(),
                            "{}: compat {compat} paren unexpectedly certified: {paren:?}",
                            row.label
                        );
                        assert!(
                            trailing.is_err(),
                            "{}: compat {compat} trailing unexpectedly certified: {trailing:?}",
                            row.label
                        );
                        if !matches!(
                            row.label,
                            "f7_macro_declarator_refuse"
                                | "f9_macro_ret_rebind_refuse"
                                | "f9_macro_body_rebind_refuse"
                                | "f9_dflt_arg_rebind_refuse"
                                | "f14_sig_id_t_rebind_refuse"
                        ) {
                            assert_eq!(
                                keep,
                                Err(RequalReason::SignatureUnstable),
                                "{}: compat {compat} keep expected SignatureUnstable",
                                row.label
                            );
                            assert_eq!(
                                plain_unrooted,
                                Err(RequalReason::SignatureUnstable),
                                "{}: compat {compat} plain_unrooted expected SignatureUnstable",
                                row.label
                            );
                            assert_eq!(
                                unrooted.err(),
                                Some(RequalReason::SignatureUnstable),
                                "{}: compat {compat} unrooted expected SignatureUnstable",
                                row.label
                            );
                            assert_eq!(
                                paren.err(),
                                Some(RequalReason::SignatureUnstable),
                                "{}: compat {compat} paren expected SignatureUnstable",
                                row.label
                            );
                        } else if row.label != "f7_macro_declarator_refuse" {
                            assert_eq!(
                                keep,
                                Err(RequalReason::SignatureUnstable),
                                "{}: compat {compat} keep expected SignatureUnstable",
                                row.label
                            );
                            assert_eq!(
                                unrooted.err(),
                                Some(RequalReason::SignatureUnstable),
                                "{}: compat {compat} unrooted expected SignatureUnstable",
                                row.label
                            );
                        }
                    }
                }
            });
        }
        verify_matrix_row_under_clang(&scratch, row);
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
