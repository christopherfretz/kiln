use std::path::Path;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{LookupMark, QualLink, RefLookup, RefRole, WrittenRefId};
use kiln_diag::DiagId;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AdlUsingRoutes, OpenDefinitionLookup, UsingDeclarationBinding, UsingDeclarationRoutes,
    UsingRouteUnknown, spec_using_declaration_routes, using_declaration_routes,
};

use super::{at, chain, parse, scratch, selected};

const SOURCE: &str = include_str!("dependent.cpp");
const BOUNDARIES: &str = include_str!("boundaries.cpp");
const EXPORTED: &str = include_str!("export_members.inc");

fn definition(fe: &FrontEnd<'_, '_>, id: WrittenRefId, adl: bool) -> Vec<UsingDeclarationBinding> {
    let answer = using_declaration_routes(fe.ast, fe.sm, id, None);
    let UsingDeclarationRoutes::Definition { candidates, open } = answer else {
        panic!("{answer:?}")
    };
    assert_eq!(open, OpenDefinitionLookup { adl, dependent_base: false, unresolved_using: false });
    candidates.into_iter().map(Result::unwrap).collect()
}

fn specialization(fe: &FrontEnd<'_, '_>, id: WrittenRefId) -> UsingDeclarationRoutes {
    let mut rows = fe.ast.written_refs.specs_of(id);
    let (spec, _) = rows.next().expect("specialization row");
    assert!(rows.next().is_none());
    spec_using_declaration_routes(fe.ast, fe.sm, spec, None)
}

fn assert_direct_adl(adl: AdlUsingRoutes, ordinary: &UsingDeclarationBinding) {
    let AdlUsingRoutes::Known(routes) = adl else { panic!("{adl:?}") };
    assert_eq!(routes.len(), 1);
    let direct = &routes[0];
    assert_eq!(direct.how, RefLookup::Adl);
    assert_eq!(direct.found, direct.entity);
    assert_eq!(direct.entity_key, ordinary.entity_key);
    assert!(direct.chain.is_empty());
}

#[test]
fn dependent_calls_and_operator_report_their_using_declarations() {
    let dir = scratch("using-route-dependent");
    let path = dir.join("uses.cpp");
    std::fs::write(&path, SOURCE).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let call = at(fe, SOURCE, "map_iterator(r, f)", "map_iterator", RefRole::Expr);
            let candidates = definition(fe, call, true);
            assert_eq!(candidates.len(), 1);
            let (binding, adl) = selected(specialization(fe, call));
            assert_eq!(binding.found, candidates[0].found);
            assert_eq!(chain(fe, &binding), ["llvm"]);
            assert_eq!(adl, AdlUsingRoutes::NotUsed);

            let call = at(fe, SOURCE, "getSwappedBytes(v)", "getSwappedBytes", RefRole::Expr);
            let candidates = definition(fe, call, true);
            assert_eq!(candidates.len(), 2);
            for candidate in &candidates {
                assert_eq!(chain(fe, candidate), ["sys"]);
                assert_eq!(fe.ast.using_target(candidate.found), Some(candidate.entity));
            }
            assert_ne!(candidates[0].entity_key, candidates[1].entity_key);
            assert_ne!(candidates[0].found, candidates[1].found);
            assert_eq!(candidates[0].chain, candidates[1].chain);
            let (binding, adl) = selected(specialization(fe, call));
            assert!(candidates.contains(&binding));
            assert_eq!(adl, AdlUsingRoutes::NotUsed);

            let op = at(fe, SOURCE, "a * 2ul", "*", RefRole::Operator);
            let candidates = definition(fe, op, true);
            assert_eq!(candidates.len(), 1);
            let (ordinary, adl) = selected(specialization(fe, op));
            assert_eq!(ordinary.how, RefLookup::Both);
            assert_eq!(ordinary.found, candidates[0].found);
            assert_eq!(chain(fe, &ordinary), ["mason"]);
            assert_direct_adl(adl, &ordinary);
        });
    }
}

fn assert_forwarder_routes(fe: &FrontEnd<'_, '_>, id: WrittenRefId, qualified: bool) {
    let candidates = definition(fe, id, !qualified);
    let mut paths: Vec<_> = candidates.iter().map(|candidate| chain(fe, candidate)).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [vec!["leaf", "left"], vec!["leaf", "left"], vec!["right"], vec!["right"], vec!["right"]]
    );
    let UsingDeclarationRoutes::Several { bindings, adl } = specialization(fe, id) else {
        panic!("overload winner has two independent forwarders")
    };
    assert_eq!(bindings.len(), 2);
    assert_eq!(adl, AdlUsingRoutes::NotUsed);
    assert_eq!(bindings[0].entity, bindings[1].entity);
    assert!(bindings.iter().all(|b| candidates.contains(b)));
}

#[test]
fn definition_reports_all_forwarders_in_the_definition_context() {
    let dir = scratch("using-route-dependent-multiple");
    let path = dir.join("uses.cpp");
    std::fs::write(&path, SOURCE).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let ord = at(fe, SOURCE, "return combine(v)", "combine", RefRole::Expr);
            let qual =
                at(fe, SOURCE, "qualified_forwarders::combine(value)", "combine", RefRole::Expr);
            assert_forwarder_routes(fe, ord, false);
            assert_forwarder_routes(fe, qual, true);

            let id = at(fe, SOURCE, "a * 3ul", "*", RefRole::Operator);
            let definitions = definition(fe, id, true);
            let mut paths: Vec<_> =
                definitions.iter().map(|candidate| chain(fe, candidate)).collect();
            paths.sort_unstable();
            assert_eq!(paths, [vec!["extra_ops"], vec!["mason"]]);
            let UsingDeclarationRoutes::Several { bindings, adl } = specialization(fe, id) else {
                panic!("operator winner has two ordinary routes")
            };
            assert_eq!(bindings.len(), 2);
            assert_eq!(bindings[0].entity, bindings[1].entity);
            assert_direct_adl(adl, &bindings[0]);
        });
    }
}

fn assert_replaced_scope_routes(fe: &FrontEnd<'_, '_>, id: WrittenRefId, qualified: bool) {
    let candidates = definition(fe, id, !qualified);
    let mut paths: Vec<_> = candidates.iter().map(|binding| chain(fe, binding)).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            ["replaced_scope", "route_short"],
            ["replaced_scope", "route_wide"],
            ["replaced_scope", "route_wide"],
        ]
    );
    let short = candidates.iter().find(|b| chain(fe, b)[1] == "route_short").unwrap();
    let UsingDeclarationRoutes::Several { bindings, adl } = specialization(fe, id) else {
        panic!("the int overload has two independent origins");
    };
    assert_eq!(adl, AdlUsingRoutes::NotUsed);
    assert_eq!(bindings.len(), 2);
    assert_eq!(candidates.iter().filter(|b| b.entity == short.entity).count(), 2);
    for binding in bindings {
        assert_eq!(binding.entity, short.entity);
        assert!(candidates.contains(&binding));
        let ast = fe.ast;
        let (terminal, steps) = ast.using_terminal(binding.found);
        assert_eq!(ast.first(terminal), ast.first(binding.entity));
        let [step] = steps.as_slice() else { panic!("{steps:?}") };
        assert_eq!(ast.shadow_using(*step), Some(binding.chain[1].decl));
    }
}

#[test]
fn both_dependent_queries_recover_replaced_namespace_shadows() {
    let dir = scratch("using-route-replaced-shadow");
    let path = dir.join("uses.cpp");
    std::fs::write(&path, SOURCE).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, qualified) in [
                ("return replaced_pick(v)", false),
                ("return replaced_scope::replaced_pick(v)", true),
            ] {
                let id = at(fe, SOURCE, phrase, "replaced_pick", RefRole::Expr);
                assert_replaced_scope_routes(fe, id, qualified);
            }
        });
    }
}

fn assert_paths(fe: &FrontEnd<'_, '_>, bindings: &[UsingDeclarationBinding], expected: &[&[&str]]) {
    let mut paths: Vec<_> = bindings.iter().map(|binding| chain(fe, binding)).collect();
    paths.sort_unstable();
    assert_eq!(paths, expected.iter().map(|steps| steps.to_vec()).collect::<Vec<_>>());
}

fn assert_boundary_paths(
    fe: &FrontEnd<'_, '_>,
    id: WrittenRefId,
    qualified: bool,
    definitions: &[&[&str]],
    selected: &[&[&str]],
) {
    assert_paths(fe, &definition(fe, id, !qualified), definitions);
    let (bindings, adl) = match specialization(fe, id) {
        UsingDeclarationRoutes::Selected { binding, adl } => (vec![binding], adl),
        UsingDeclarationRoutes::Several { bindings, adl } => (bindings, adl),
        answer => panic!("{answer:?}"),
    };
    assert_eq!(adl, AdlUsingRoutes::NotUsed);
    assert_paths(fe, &bindings, selected);
}

#[test]
fn linkage_wrappers_preserve_namespace_using_routes() {
    let dir = scratch("using-route-linkage-scope");
    let path = dir.join("uses.cpp");
    std::fs::write(&path, BOUNDARIES).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, scope) in
                [("return block_pick(t)", "lsite"), ("return block_pick((t))", "msite")]
            {
                let id = at(fe, BOUNDARIES, phrase, "block_pick", RefRole::Expr);
                assert_boundary_paths(
                    fe,
                    id,
                    false,
                    &[&[scope, "B"], &[scope, "C"], &[scope, "C"]],
                    &[&[scope, "B"], &[scope, "C"]],
                );
            }
        });
    }
}

/// [namespace.udecl]: recovery applies to the first shadow and its opening.
/// [basic.lookup.argdep]: retain the recorded ADL origin.
#[test]
fn replaced_routes_stop_at_named_hops_other_openings_and_adl() {
    let dir = scratch("using-route-expansion-scope");
    let path = dir.join("uses.cpp");
    std::fs::write(&path, BOUNDARIES).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, qualified, definitions, selected) in [
                (
                    "return pick(t)",
                    false,
                    &[&["site2", "M", "C"][..], &["site2", "M", "C"]][..],
                    &[&["site2", "M", "C"][..]][..],
                ),
                (
                    "return M::pick(t)",
                    true,
                    &[&["M", "B"], &["M", "C"], &["M", "C"]],
                    &[&["M", "B"], &["M", "C"]],
                ),
                (
                    "return pick((t))",
                    false,
                    &[&["site3"], &["site3"], &["site3", "M", "C"], &["site3", "M", "C"]],
                    &[&["site3"], &["site3", "M", "C"]],
                ),
                (
                    "return pick(((t)))",
                    false,
                    &[&["first_hop", "P", "B"], &["first_hop", "Q", "C"], &["first_hop", "Q", "C"]],
                    &[&["first_hop", "P", "B"], &["first_hop", "Q", "C"]],
                ),
                (
                    "return pick(T(t))",
                    false,
                    &[&["reopened", "C"], &["reopened", "C"]],
                    &[&["reopened", "C"]],
                ),
            ] {
                let id = at(fe, BOUNDARIES, phrase, "pick", RefRole::Expr);
                assert_boundary_paths(fe, id, qualified, definitions, selected);
            }

            let id = at(fe, BOUNDARIES, "return h(t)", "h", RefRole::Expr);
            assert!(definition(fe, id, true).is_empty());
            let (binding, adl) = selected(specialization(fe, id));
            assert_eq!(binding.how, RefLookup::Adl);
            assert_eq!(chain(fe, &binding), ["Assoc", "C2"]);
            assert_eq!(adl, AdlUsingRoutes::Known(vec![binding]));
        });
    }
}

fn check_exported_routes(fe: &FrontEnd<'_, '_>, imported: bool) {
    let refs = &fe.ast.written_refs;
    let (id, _) = refs
        .iter()
        .find(|(_, row)| {
            row.role == RefRole::Expr && fe.sm.span_text(row.range) == Some("export_pick")
        })
        .unwrap();
    assert_eq!(refs.mark_of(id) == LookupMark::Imported, imported);
    assert_boundary_paths(
        fe,
        id,
        false,
        &[&["esite", "ExportNarrow"], &["esite", "ExportWide"], &["esite", "ExportWide"]],
        &[&["esite", "ExportNarrow"], &["esite", "ExportWide"]],
    );
}

#[test]
fn declaration_image_keeps_definition_routes_and_unknowns() {
    let dir = scratch("using-route-dependent-bmi");
    std::fs::write(
        dir.join("routes.cppm"),
        format!("export module routes;\nexport {{\n{SOURCE}}}\n{EXPORTED}"),
    )
    .unwrap();
    std::fs::write(dir.join("use.cpp"), "import routes;\n").unwrap();
    let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut plain = FrontEndOptions::default();
        plain.working_directory = Some(dir.clone());
        plain.written_refs = true;
        plain.written_ref_marks = true;
        let args = ["-std=c++20", compat, "-fsyntax-only", "routes.cppm"].map(str::to_owned);
        let report =
            run_front_end("kiln++", &args, plain, |fe| check_exported_routes(fe, false)).unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.diagnostics);
        assert!(report.value.is_some());
        let build = Command::new(&compiler)
            .args([
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-written-refs",
                "-fkiln-written-ref-marks",
                "--precompile",
                "routes.cppm",
                "-o",
                "routes.pcm",
            ])
            .current_dir(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success() && stderr.contains("with a declaration image"), "{stderr}");

        let mut options = FrontEndOptions::default();
        options.working_directory = Some(dir.clone());
        options.written_refs = true;
        options.written_ref_marks = true;
        let args = [
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=routes=routes.pcm",
            "use.cpp",
        ]
        .map(str::to_owned);
        let report = run_front_end("kiln++", &args, options, |fe| {
            let refs = &fe.ast.written_refs;
            check_exported_routes(fe, true);
            for qualified in [false, true] {
                let (id, _) = refs
                    .iter()
                    .find(|(_, row)| {
                        row.role == RefRole::Expr
                            && (row.qualifier.link() != QualLink::None) == qualified
                            && fe.sm.span_text(row.range) == Some("combine")
                    })
                    .unwrap();
                assert_eq!(refs.mark_of(id), LookupMark::Imported);
                assert_forwarder_routes(fe, id, qualified);
                let (replaced, _) = refs
                    .iter()
                    .find(|(_, row)| {
                        row.role == RefRole::Expr
                            && (row.qualifier.link() != QualLink::None) == qualified
                            && fe.sm.span_text(row.range) == Some("replaced_pick")
                    })
                    .unwrap();
                assert_eq!(refs.mark_of(replaced), LookupMark::Imported);
                assert_replaced_scope_routes(fe, replaced, qualified);
            }
            let unknown = refs
                .iter()
                .find(|(_, r)| {
                    r.role == RefRole::Expr && fe.sm.span_text(r.range) == Some("unknown")
                })
                .unwrap()
                .0;
            assert_eq!(refs.mark_of(unknown), LookupMark::Imported);
            assert_eq!(
                using_declaration_routes(fe.ast, fe.sm, unknown, None),
                UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding),
            );
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.diagnostics);
        assert!(report.value.is_some());
    }
}

#[test]
fn candidate_note_names_the_using_declaration() {
    let dir = scratch("using-route-diagnostic");
    let path = dir.join("uses.cpp");
    let src = "
namespace target { void take(int*); }
namespace via {
using target::take;
void take(double*);
template<class T> void call(T n) { take(n); }
void instantiate() { call(1); }
}
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        let mut options = FrontEndOptions::default();
        options.written_refs = true;
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, options, |fe| {
            let id = at(fe, src, "using target::take", "take", RefRole::UsingDecl);
            let using = fe.ast.written_refs.get(id).enclosing.unwrap();
            assert_eq!(fe.ast.decls.get(using).kind(), DeclKind::Using);
            assert_eq!(fe.ast.using_shadows(using).len(), 1);
            using.index()
        })
        .unwrap();
        assert_eq!(report.errors, 1, "{:?}", report.diagnostics);
        let using = report.value.unwrap();
        let notes: Vec<_> = report
            .diagnostics
            .iter()
            .flat_map(|diag| &diag.notes)
            .filter(|note| note.id == Some(DiagId::note_ovl_candidate_kind_not_viable))
            .map(|note| note.using_decl_id.map(std::num::NonZeroU32::get))
            .collect();
        assert_eq!(notes.len(), 2, "{:?}", report.diagnostics);
        assert!(notes.contains(&Some(using)));
        assert!(notes.contains(&None));
    }
}
