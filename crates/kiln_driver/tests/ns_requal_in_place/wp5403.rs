//! Per-file batch certification for kept qualified written references under
//! post-edit namespace layouts and changed using-directives
//! (`[namespace.udir]`, `[basic.lookup.qual]`, `[namespace.def.inline]`,
//! `[namespace.alias]`, `[dcl.meaning]`, `[class.friend]`, `[temp.expl.spec]`;
//! WP-5403).

use std::collections::HashMap;
use std::path::Path;

use kiln_ast::ns_lookup::{NewNs, NsCounterfactual, NsRef};
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_driver::{
    AddedUsingDirective, KeptLookupCandidate, KeptQualifiedRefCheck, KeptQualifiedRefWitness,
    OpeningWrapSegment, RequalReason, RequalSession, SplitDirectivePair, SplitGuardedImport,
    SplitSide, respell_admissible,
};
use kiln_source::{FileId, Loc};

use super::member::clang;
use super::*;

const GUARD_1: u64 = 0x5403_0001;
const GUARD_2: u64 = 0x5403_0002;

fn loc_in(fe: &FrontEnd<'_, '_>, file: FileId, source: &str, spelling: &str, token: &str) -> Loc {
    let offset = source.rfind(spelling).unwrap_or_else(|| panic!("missing {spelling}"))
        + spelling.find(token).unwrap_or_else(|| panic!("missing {token} in {spelling}"));
    fe.sm.loc(file, u32::try_from(offset).unwrap())
}

fn loc_main(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> Loc {
    loc_in(fe, fe.main_file.unwrap(), source, spelling, token)
}

fn row_main(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    spelling: &str,
    token: &str,
    role: RefRole,
) -> WrittenRefId {
    let at = loc_main(fe, source, spelling, token);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.range.lo == at && r.role == role).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {token} in {spelling}"))
}

fn directive_main(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> DeclId {
    let id = row_main(fe, source, spelling, token, RefRole::UsingDirective);
    fe.ast.written_refs.get(id).enclosing.unwrap()
}

fn header_file_id(fe: &FrontEnd<'_, '_>, file_name: &str) -> FileId {
    fe.ast
        .namespace_defs()
        .find_map(|n| {
            let (file, _) = fe.sm.offset_of(fe.sm.expansion_loc(n.namespace_kw))?;
            Path::new(fe.sm.file_name(file))
                .file_name()
                .is_some_and(|f| f == file_name)
                .then_some(file)
        })
        .unwrap_or_else(|| panic!("missing namespace def in {file_name}"))
}

fn moved(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn lookup_decl(ast: &kiln_ast::Ast, scope: DeclId, name: &str) -> DeclId {
    let sym = ast.symbols().intern(name);
    ast.lookup_local(scope, kiln_ast::names::DeclName::ident(sym))
        .single()
        .unwrap_or_else(|| panic!("expected single {name} in {scope:?}"))
}

fn ns_by_path(ast: &kiln_ast::Ast, path: &[&str]) -> DeclId {
    path.iter().fold(ast.tu, |scope, part| ast.first(lookup_decl(ast, scope, part)))
}

/// Asserts that `session.check_kept_qualified_refs_in_file(file)` covers EVERY
/// qualified written ref in `file` (and no others) and agrees row-by-row with
/// `respell_admissible(session, row, 0, TU, false)`.
fn assert_batch_matches_row_by_row(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    file: FileId,
    label: &str,
) -> HashMap<WrittenRefId, KeptQualifiedRefCheck> {
    let tu = NsRef::Real(fe.ast.tu);
    let batch = session.check_kept_qualified_refs_in_file(file);
    let expected_rows: Vec<WrittenRefId> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.qualifier.link() != QualLink::None
                && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)).is_some_and(|(f, _)| f == file)
        })
        .map(|(id, _)| id)
        .collect();
    let actual_rows: Vec<WrittenRefId> = batch.iter().map(|c| c.row).collect();
    assert_eq!(actual_rows, expected_rows, "{label}: batch row set mismatch");
    for check in &batch {
        let single = respell_admissible(session, check.row, 0, tu, false).map(|_| ());
        let batch_reason = check.verdict.as_ref().copied().map_err(|r| r.reason);
        assert_eq!(
            batch_reason, single,
            "{label}: batch vs respell_admissible mismatch on {:?}",
            check.row
        );
    }
    batch.into_iter().map(|c| (c.row, c)).collect()
}

/// Main repro in BOTH exact split-directive shapes (`with_split_directive_pairs`
/// and `with_split_directive_pair` + `AddedUsingDirective`) plus the positive
/// unguarded/pre-guard twin and Clang 19/22 parity.
#[test]
#[allow(clippy::too_many_lines)]
fn main_repro_synthesized_detail_ambiguity_both_shapes_and_positive_twin() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          int f();\n\
          int helper() { return 0; }\n\
        }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { struct Moved {}; }\n\
        using namespace legacy;\n\
        int before_second() { return detail::helper(); }\n\
        using namespace detail;\n\
        int detail::f() { return 0; }\n\
        int main() { return before_second() + detail::f(); }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let detail_sym = sym("detail");
            let mason_sym = sym("mason");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let hdr_file = header_file_id(fe, "lookup.h");

            let op_moved = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, SRC, "using namespace legacy;", "legacy");
            let udir_detail = directive_main(fe, SRC, "using namespace detail;", "detail");
            let detail_ns = NsRef::Real(ns_by_path(fe.ast, &["legacy", "detail"]));

            let before_row = row_main(fe, SRC, "detail::helper()", "helper", RefRole::Expr);
            let def_row = row_main(fe, SRC, "int detail::f()", "f", RefRole::Redecl);
            let call_row = row_main(fe, SRC, "detail::f();", "f", RefRole::Expr);

            let ret1 = [legacy_sym];
            let guard1_target = [mason_sym];
            let ret2 = [legacy_sym, detail_sym];
            let guard2_target = [mason_sym, detail_sym];

            // Shape A: `with_split_directive_pairs` (both directives guarded).
            let pair1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "int before_second()", ""),
                    target: &guard1_target,
                    id: GUARD_1,
                }),
            };
            let pair2 = SplitDirectivePair {
                retained_directive: udir_detail,
                retained: &ret2,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "int detail::f()", ""),
                    target: &guard2_target,
                    id: GUARD_2,
                }),
            };
            let sess_pairs = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op_moved], &[moved(op_moved)]),
                mason_sym,
                &[],
                &[pair1, pair2],
            )
            .unwrap();

            // Shape B: `with_split_directive_pair` (pair2 guarded) + `AddedUsingDirective`
            // for `using namespace mason;`.
            let added_mason = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int before_second()", ""),
                written: &guard1_target,
                rooted: true,
                target: &guard1_target,
                at_boundary: None,
            }];
            let sess_single = RequalSession::with_split_directive_pair(
                fe.ast,
                fe.sm,
                pp,
                (&[op_moved], &[moved(op_moved)]),
                mason_sym,
                &added_mason,
                pair2,
            )
            .unwrap();

            for (shape, sess) in [("pairs", &sess_pairs), ("single_pair_plus_added", &sess_single)]
            {
                let map = assert_batch_matches_row_by_row(fe, sess, main_file, shape);
                // Header file query has ZERO main-file rows (and HDR itself has no qualified refs).
                assert!(sess.check_kept_qualified_refs_in_file(hdr_file).is_empty());

                // Before Pair 2's guard stub (`mason::detail` not yet declared): certifies!
                assert_eq!(
                    map[&before_row].verdict,
                    Ok(()),
                    "c{compat} {shape}: before_second should certify"
                );

                // After Pair 2's guard stub: BOTH `int detail::f()` and `detail::f()` refuse
                // with `QualifierUnstable` and an `AmbiguousQualifier` witness naming BOTH
                // `Real(legacy::detail)` and synthesized `New(mason::detail)`.
                for (row_label, target_row) in [("def", def_row), ("call", call_row)] {
                    let err = map[&target_row]
                        .verdict
                        .as_ref()
                        .expect_err(&format!("c{compat} {shape} {row_label}: expected refusal"));
                    assert_eq!(err.reason, RequalReason::QualifierUnstable);
                    let Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                        component_index,
                        component,
                        ref candidates,
                    }) = err.witness
                    else {
                        panic!(
                            "c{compat} {shape} {row_label}: expected AmbiguousQualifier, got {:?}",
                            err.witness
                        );
                    };
                    assert_eq!(component_index, 0);
                    assert_eq!(component, detail_sym);
                    assert_eq!(
                        candidates.len(),
                        2,
                        "c{compat} {shape} {row_label}: {candidates:?}"
                    );
                    let [
                        KeptLookupCandidate::Namespace(real_ns @ NsRef::Real(_)),
                        KeptLookupCandidate::Namespace(new_ns @ NsRef::New(_)),
                    ] = candidates.as_slice()
                    else {
                        panic!("expected [Real, New], got {candidates:?}");
                    };
                    assert_eq!(*real_ns, detail_ns);
                    let proj = sess.projected_namespace(*new_ns).unwrap();
                    assert_eq!(proj.name, Some(detail_sym));
                    assert_eq!(
                        sess.projected_namespace(proj.parent.unwrap()).unwrap().name,
                        Some(mason_sym)
                    );
                }
            }

            // Positive twin: unguarded pairs (no `mason::detail` stub synthesized) -> ALL certify!
            let pair1_unguarded = SplitDirectivePair { guard: None, ..pair1 };
            let pair2_unguarded = SplitDirectivePair { guard: None, ..pair2 };
            let sess_ok = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op_moved], &[moved(op_moved)]),
                mason_sym,
                &[],
                &[pair1_unguarded, pair2_unguarded],
            )
            .unwrap();
            let map_ok = assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "unguarded");
            assert_eq!(map_ok[&before_row].verdict, Ok(()));
            assert_eq!(map_ok[&def_row].verdict, Ok(()));
            assert_eq!(map_ok[&call_row].verdict, Ok(()));
        });

        // Clang 19 & 22 parity on original, ambiguous post-image, and positive post-image.
        clang(&sources, compat, SRC, None);
        let base_moved = SRC.replacen(
            "namespace legacy { struct Moved {}; }",
            "namespace mason { struct Moved {}; }",
            1,
        );
        let ambiguous_post = base_moved
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nusing namespace ::mason;",
            )
            .replace(
                "using namespace detail;",
                "using namespace ::legacy::detail;\n\
                 namespace mason { namespace detail {} }\n\
                 using namespace ::mason::detail;",
            );
        clang(&sources, compat, &ambiguous_post, Some("ambiguous"));

        let unique_post = base_moved
            .replace("using namespace legacy;", "using namespace ::legacy;")
            .replace("using namespace detail;", "using namespace ::legacy::detail;");
        clang(&sources, compat, &unique_post, None);
    }
}

/// Namespace scope vs block scope (enclosing namespace, sibling namespace,
/// block-scope `using namespace`, chained block directives, and closed sibling
/// block) with positive/negative twins and Clang 19/22 parity.
#[test]
#[allow(clippy::too_many_lines)]
fn namespace_scope_vs_block_scope_twins_and_clang_parity() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          namespace inner { int leaf() { return 0; } }\n\
          int f() { return 0; }\n\
        }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace detail { struct Moved {}; } }\n\
        namespace app {\n\
          using namespace legacy;\n\
          int in_ns() { return detail::f(); }\n\
        }\n\
        namespace unrelated {\n\
          int anchor = 0;\n\
        }\n\
        int in_block_direct() {\n\
          using namespace legacy;\n\
          return detail::f();\n\
        }\n\
        int in_nested_block() {\n\
          using namespace legacy;\n\
          { return detail::f(); }\n\
        }\n\
        int in_chained_block() {\n\
          using namespace legacy;\n\
          using namespace detail;\n\
          return inner::leaf();\n\
        }\n\
        int after_closed_block() {\n\
          { using namespace legacy; }\n\
          return legacy::detail::f();\n\
        }\n\
        int main() {\n\
          return app::in_ns() + in_block_direct() + in_nested_block()\n\
               + in_chained_block() + after_closed_block();\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let detail_sym = sym("detail");
            let mason_sym = sym("mason");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let op_moved = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(ns_by_path(fe.ast, &["legacy", "detail"]));

            let row_ns = row_main(fe, SRC, "in_ns() { return detail::f(); }", "f", RefRole::Expr);
            let row_block = row_main(
                fe,
                SRC,
                "using namespace legacy;\nreturn detail::f();",
                "f",
                RefRole::Expr,
            );
            let row_nested = row_main(fe, SRC, "{ return detail::f(); }", "f", RefRole::Expr);
            let row_chained = row_main(fe, SRC, "inner::leaf()", "leaf", RefRole::Expr);
            let row_closed = row_main(fe, SRC, "return legacy::detail::f();", "f", RefRole::Expr);

            let mason_path = [mason_sym];

            // Case 1: Add `using namespace ::mason;` inside `namespace app` only.
            // `app::in_ns()` becomes ambiguous; block-scope functions stay unique!
            let added_in_app = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int in_ns()", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_app = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[op_moved],
                &[moved(op_moved)],
                mason_sym,
                &added_in_app,
            )
            .unwrap();
            let map_app = assert_batch_matches_row_by_row(fe, &sess_app, main_file, "added_in_app");
            let err = map_app[&row_ns].verdict.as_ref().expect_err("app::in_ns must refuse");
            assert_eq!(err.reason, RequalReason::QualifierUnstable);
            match &err.witness {
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component,
                    candidates,
                }) => {
                    assert_eq!(*component, detail_sym);
                    assert_eq!(candidates.len(), 2);
                    assert!(candidates.contains(&KeptLookupCandidate::Namespace(detail_ns)));
                    assert!(
                        candidates
                            .iter()
                            .any(|c| matches!(c, KeptLookupCandidate::Namespace(NsRef::New(_))))
                    );
                }
                other => panic!("c{compat}: expected AmbiguousQualifier, got {other:?}"),
            }
            assert_eq!(
                map_app[&row_block].verdict,
                Ok(()),
                "c{compat}: block direct positive twin"
            );
            assert_eq!(
                map_app[&row_nested].verdict,
                Ok(()),
                "c{compat}: nested block positive twin"
            );
            assert_eq!(
                map_app[&row_chained].verdict,
                Ok(()),
                "c{compat}: chained block positive twin"
            );
            assert_eq!(
                map_app[&row_closed].verdict,
                Ok(()),
                "c{compat}: closed sibling block positive twin"
            );

            // Case 2: Add `using namespace ::mason;` inside sibling `namespace unrelated`.
            // Nothing in `app` or the block functions is affected -> ALL certify!
            let added_in_unrelated = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int anchor = 0;", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_unrel = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[op_moved],
                &[moved(op_moved)],
                mason_sym,
                &added_in_unrelated,
            )
            .unwrap();
            let map_unrel =
                assert_batch_matches_row_by_row(fe, &sess_unrel, main_file, "added_in_unrelated");
            assert_eq!(map_unrel[&row_ns].verdict, Ok(()));
            assert_eq!(map_unrel[&row_block].verdict, Ok(()));
            assert_eq!(map_unrel[&row_nested].verdict, Ok(()));
            assert_eq!(map_unrel[&row_chained].verdict, Ok(()));
            assert_eq!(map_unrel[&row_closed].verdict, Ok(()));

            // Case 3: Add `using namespace ::mason;` at TU scope BEFORE `in_block_direct()`.
            // Now block-scope `using namespace legacy;` + TU `using namespace ::mason;`
            // both inject into TU (`[namespace.udir]/2`), making `detail` ambiguous in
            // `in_block_direct()` and `in_nested_block()`, and making `using namespace detail;`
            // in `in_chained_block()` ambiguous (failing closed)!
            let added_tu = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int in_block_direct()", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_tu = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[op_moved],
                &[moved(op_moved)],
                mason_sym,
                &added_tu,
            )
            .unwrap();
            let map_tu = assert_batch_matches_row_by_row(fe, &sess_tu, main_file, "added_tu");
            // `app::in_ns()` precedes the TU directive -> still certifies!
            assert_eq!(map_tu[&row_ns].verdict, Ok(()));
            for (lbl, r) in [("block_direct", row_block), ("nested_block", row_nested)] {
                let err = map_tu[&r].verdict.as_ref().expect_err(lbl);
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "c{compat} {lbl}");
                assert!(
                    matches!(
                        &err.witness,
                        Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                            component_index: 0,
                            component,
                            candidates,
                        }) if *component == detail_sym && candidates.len() == 2
                    ),
                    "c{compat} {lbl}: {:?}",
                    err.witness
                );
            }
            // Chained block directive `using namespace detail;` itself became ambiguous -> fails closed!
            assert!(
                map_tu[&row_chained].verdict.is_err(),
                "c{compat}: chained block directive must fail closed"
            );
            // `legacy::detail::f()` after closed sibling block is explicitly qualified with `legacy::` -> Ok!
            assert_eq!(map_tu[&row_closed].verdict, Ok(()));
        });

        // Clang 19 & 22 parity.
        clang(&sources, compat, SRC, None);
        let moved_src = SRC.replacen(
            "namespace legacy { namespace detail { struct Moved {}; } }",
            "namespace mason { namespace detail { struct Moved {}; } }",
            1,
        );
        let in_app_ambig =
            moved_src.replace("int in_ns()", "using namespace ::mason;\n          int in_ns()");
        clang(&sources, compat, &in_app_ambig, Some("ambiguous"));

        let in_block_ambig = moved_src
            .replace("int in_block_direct()", "using namespace ::mason;\nint in_block_direct()");
        clang(&sources, compat, &in_block_ambig, Some("ambiguous"));

        let in_unrelated_ok =
            moved_src.replace("int anchor = 0;", "using namespace ::mason;\n  int anchor = 0;");
        clang(&sources, compat, &in_unrelated_ok, None);
    }
}

/// Kept qualifier hidden by a newly added declaration (both a non-namespace
/// struct and a namespace alias pasted into an enclosing scope) vs positive twin.
#[test]
fn hidden_by_new_declaration_and_positive_twin() {
    const HDR: &str = "namespace legacy { namespace detail { int f() { return 0; } } }\n\
        namespace alt { int f() { return 1; } }\n\
        namespace source { struct detail {}; }\n\
        namespace source_alias { namespace detail = ::alt; }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        using namespace legacy;\n\
        namespace app {\n\
          int before_paste = 0;\n\
          int use() { return detail::f(); }\n\
          int after_use = 0;\n\
        }\n\
        int main() { return app::use(); }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let detail_sym = ast.symbols().intern("detail");
            let app_ns = NsRef::Real(ns_by_path(ast, &["app"]));
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));
            let alt_ns = NsRef::Real(ns_by_path(ast, &["alt"]));
            let src_ns = ns_by_path(ast, &["source"]);
            let struct_detail = ast.first(lookup_decl(ast, src_ns, "detail"));
            let src_alias_ns = ns_by_path(ast, &["source_alias"]);
            let alias_detail = ast.first(lookup_decl(ast, src_alias_ns, "detail"));
            let use_row = row_main(fe, SRC, "return detail::f();", "f", RefRole::Expr);

            // Negative twin 1: paste `struct detail {};` into `app` BEFORE `use()`.
            let add_before = [(app_ns, struct_detail)];
            let cf_hide = NsCounterfactual { add: &add_before, ..NsCounterfactual::NONE };
            let paste_before = [(struct_detail, loc_main(fe, SRC, "int use()", ""))];
            let sess_hide =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_hide, &paste_before).unwrap();
            let map_hide =
                assert_batch_matches_row_by_row(fe, &sess_hide, main_file, "hidden_struct");
            let err = map_hide[&use_row].verdict.as_ref().expect_err("must refuse hidden detail");
            assert_eq!(err.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err.witness,
                Some(KeptQualifiedRefWitness::ReboundQualifier {
                    component_index: 0,
                    component: detail_sym,
                    expected: Some(KeptLookupCandidate::Namespace(detail_ns)),
                    actual: KeptLookupCandidate::Decl(struct_detail),
                })
            );

            // Negative twin 2: paste `namespace detail = ::alt;` into `app` BEFORE `use()`.
            let add_alias = [(app_ns, alias_detail)];
            let cf_alias = NsCounterfactual { add: &add_alias, ..NsCounterfactual::NONE };
            let paste_alias = [(alias_detail, loc_main(fe, SRC, "int use()", ""))];
            let sess_alias =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_alias, &paste_alias).unwrap();
            let map_alias =
                assert_batch_matches_row_by_row(fe, &sess_alias, main_file, "hidden_alias");
            let err2 = map_alias[&use_row].verdict.as_ref().expect_err("must refuse hiding alias");
            assert_eq!(err2.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err2.witness,
                Some(KeptQualifiedRefWitness::ReboundQualifier {
                    component_index: 0,
                    component: detail_sym,
                    expected: Some(KeptLookupCandidate::Namespace(detail_ns)),
                    actual: KeptLookupCandidate::Namespace(alt_ns),
                })
            );

            // Negative twin 3: unplaced `NewNs { parent: app, name: detail }` fails closed.
            let new_ns = [NewNs { parent: app_ns, name: detail_sym, inline: false }];
            let cf_new_ns = NsCounterfactual { new_ns: &new_ns, ..NsCounterfactual::NONE };
            let sess_new_ns = RequalSession::new(ast, fe.sm, pp, &cf_new_ns);
            let map_new_ns =
                assert_batch_matches_row_by_row(fe, &sess_new_ns, main_file, "hidden_new_ns");
            assert!(map_new_ns[&use_row].verdict.is_err());

            // Positive twin: paste `struct detail {};` into `app` AFTER `use()`.
            let paste_after = [(struct_detail, loc_main(fe, SRC, "int after_use = 0;", ""))];
            let sess_ok =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_hide, &paste_after).unwrap();
            let map_ok =
                assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "pasted_after_use");
            assert_eq!(map_ok[&use_row].verdict, Ok(()));
        });

        clang(&sources, compat, SRC, None);
        let hidden_struct = SRC.replace("int use()", "struct detail {};\n  int use()");
        clang(&sources, compat, &hidden_struct, Some("no member named 'f'"));
        let hidden_alias = SRC.replace("int use()", "namespace detail = ::alt;\n  int use()");
        // Compiles cleanly, but binds to `::alt::f` (returns 1 instead of 0!).
        clang_expect_exit(&sources, compat, &hidden_alias, 1);
        let hidden_after =
            SRC.replace("int after_use = 0;", "struct detail {};\n  int after_use = 0;");
        clang(&sources, compat, &hidden_after, None);
    }
}

/// Rooted qualifiers (`::legacy::detail::f` and `::global_fn`) certify when the
/// entity did not move (even when unrooted `detail::f` is ambiguous) and refuse
/// with exact witnesses when the entity or root namespace moved.
#[test]
fn rooted_qualifiers_certify_when_kept_and_refuse_when_moved() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          int stay() { return 0; }\n\
        }\n\
      }\n\
      int global_fn() { return 0; }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy {\n\
          namespace detail {\n\
            int mover() { return 0; }\n\
          }\n\
        }\n\
        using namespace legacy;\n\
        int main() {\n\
          return ::legacy::detail::stay() + ::legacy::detail::mover() + ::global_fn();\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let mason_sym = sym("mason");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));
            let op_hdr = opening(fe, "lookup.h", "legacy");
            let op_main = opening(fe, "main.cpp", "legacy");

            let stay_row = row_main(fe, SRC, "::legacy::detail::stay()", "stay", RefRole::Expr);
            let mover_row = row_main(fe, SRC, "::legacy::detail::mover()", "mover", RefRole::Expr);
            let global_row = row_main(fe, SRC, "::global_fn()", "global_fn", RefRole::Expr);

            // Split: `lookup.h` stays retained (`stay` stays), `main.cpp` moves (`mover` moves),
            // and `using namespace ::mason;` is added at TU scope.
            let mason_path = [mason_sym];
            let added = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int main()", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_partial = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &added,
            )
            .unwrap();
            let map_partial =
                assert_batch_matches_row_by_row(fe, &sess_partial, main_file, "rooted_partial");
            assert_eq!(map_partial[&stay_row].verdict, Ok(()), "c{compat}: kept rooted certifies");
            assert_eq!(
                map_partial[&global_row].verdict,
                Ok(()),
                "c{compat}: kept ::global_fn certifies"
            );
            let err_mover =
                map_partial[&mover_row].verdict.as_ref().expect_err("moved must refuse");
            assert_eq!(err_mover.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err_mover.witness,
                Some(KeptQualifiedRefWitness::MissingTerminal { namespace: detail_ns })
            );

            // Whole move: BOTH `lookup.h` and `main.cpp` openings move -> `::legacy` vanishes!
            let sess_all = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_hdr, op_main],
                &[moved(op_hdr), moved(op_main)],
                mason_sym,
                &[],
            )
            .unwrap();
            let map_all = assert_batch_matches_row_by_row(fe, &sess_all, main_file, "rooted_all");
            let err_stay = map_all[&stay_row].verdict.as_ref().expect_err("whole move must refuse");
            assert_eq!(err_stay.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err_stay.witness,
                Some(KeptQualifiedRefWitness::MissingQualifier {
                    component_index: 0,
                    component: legacy_sym,
                })
            );
            assert_eq!(map_all[&global_row].verdict, Ok(()));
        });

        clang(&sources, compat, SRC, None);
        let partial_moved = SRC
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace("int main()", "using namespace ::mason;\nint main()");
        clang(&sources, compat, &partial_moved, Some("no member named 'mover'"));
    }
}

/// Namespace aliases as qualifiers (`namespace m = legacy::detail; m::f()`,
/// `namespace d = detail; d::f()`, and competing alias brought by an added
/// using-directive) with positive/negative twins and Clang 19/22 parity.
#[test]
#[allow(clippy::too_many_lines)]
fn alias_qualifiers_certify_and_refuse_twins() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          int stay() { return 0; }\n\
        }\n\
        namespace alias_box = detail;\n\
      }\n\
      namespace rival {\n\
        namespace detail { int other() { return 1; } }\n\
        namespace alias_box = detail;\n\
      }\n\
      namespace udir_holder { using namespace ::rival; }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy {\n\
          namespace detail { int mover() { return 0; } }\n\
        }\n\
        using namespace legacy;\n\
        namespace m = legacy::detail;\n\
        namespace d = detail;\n\
        int main() {\n\
          return m::stay() + m::mover() + d::stay() + alias_box::stay();\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let mason_sym = sym("mason");
            let alias_sym = sym("alias_box");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let op_main = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));
            let rival_detail_ns = NsRef::Real(ns_by_path(ast, &["rival", "detail"]));

            let m_stay = row_main(fe, SRC, "m::stay()", "stay", RefRole::Expr);
            let m_mover = row_main(fe, SRC, "m::mover()", "mover", RefRole::Expr);
            let d_stay = row_main(fe, SRC, "d::stay()", "stay", RefRole::Expr);
            let box_stay = row_main(fe, SRC, "alias_box::stay()", "stay", RefRole::Expr);

            // Positive twin (no added `using namespace ::mason;`):
            // `m::stay()`, `d::stay()`, and `alias_box::stay()` certify; `m::mover()` refuses!
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &[],
            )
            .unwrap();
            let map_ok = assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "alias_ok");
            assert_eq!(map_ok[&m_stay].verdict, Ok(()));
            assert_eq!(map_ok[&d_stay].verdict, Ok(()));
            assert_eq!(map_ok[&box_stay].verdict, Ok(()));
            let err_mover = map_ok[&m_mover].verdict.as_ref().expect_err("m::mover must refuse");
            assert_eq!(err_mover.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err_mover.witness,
                Some(KeptQualifiedRefWitness::MissingTerminal { namespace: detail_ns })
            );

            // Negative twin 1: add `using namespace ::mason;` before `namespace d = detail;`.
            // - `m::stay()` (`namespace m = legacy::detail;`) STILL certifies!
            // - `d::stay()` refuses because `namespace d = detail;` became ambiguous!
            let mason_path = [mason_sym];
            let added = [AddedUsingDirective {
                at: loc_main(fe, SRC, "namespace d = detail;", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_ambig = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &added,
            )
            .unwrap();
            let map_ambig =
                assert_batch_matches_row_by_row(fe, &sess_ambig, main_file, "alias_ambig");
            assert_eq!(map_ambig[&m_stay].verdict, Ok(()));
            assert!(map_ambig[&d_stay].verdict.is_err(), "d::stay must refuse when d is broken");

            // Negative twin 2: paste `using namespace ::rival;` into TU before `main()`.
            // `alias_box::stay()` refuses with `AmbiguousQualifier` naming BOTH
            // `legacy::detail` (via `legacy::alias_box`) and `rival::detail` (via `rival::alias_box`)!
            let holder = ns_by_path(ast, &["udir_holder"]);
            let udir_rival = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::UsingDirective
                        && ast.decls.get(d).ctx() == Some(holder)
                })
                .expect("udir_holder using directive");
            let add_udir = [(NsRef::Real(ast.tu), udir_rival)];
            let cf_rival = NsCounterfactual { add: &add_udir, ..NsCounterfactual::NONE };
            let paste_rival = [(udir_rival, loc_main(fe, SRC, "int main()", ""))];
            let sess_rival =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_rival, &paste_rival).unwrap();
            let map_rival =
                assert_batch_matches_row_by_row(fe, &sess_rival, main_file, "alias_rival");
            assert_eq!(map_rival[&m_stay].verdict, Ok(()));
            assert_eq!(map_rival[&d_stay].verdict, Ok(()));
            let err_box =
                map_rival[&box_stay].verdict.as_ref().expect_err("alias_box::stay must refuse");
            assert_eq!(err_box.reason, RequalReason::QualifierUnstable);
            assert_eq!(
                err_box.witness,
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component: alias_sym,
                    candidates: {
                        let mut v = vec![
                            KeptLookupCandidate::Namespace(detail_ns),
                            KeptLookupCandidate::Namespace(rival_detail_ns),
                        ];
                        v.sort_unstable();
                        v
                    },
                })
            );
        });

        clang(&sources, compat, SRC, None);
        let ambig_alias = SRC
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace("namespace d = detail;", "using namespace ::mason;\nnamespace d = detail;")
            .replace(" + m::mover()", "");
        clang(&sources, compat, &ambig_alias, Some("ambiguous"));
        let ambig_rival = SRC.replace("int main()", "using namespace ::rival;\nint main()");
        clang(&sources, compat, &ambig_rival, Some("ambiguous"));
    }
}

/// Inline namespaces: kept qualified refs naming or crossing an inline
/// namespace certify when unique and refuse with `AmbiguousQualifier` when
/// colliding with a moved/synthesized inline namespace.
#[test]
#[allow(clippy::too_many_lines)]
fn inline_namespace_qualifiers_certify_and_refuse_twins() {
    const HDR: &str = "namespace legacy {\n\
        inline namespace v1 {\n\
          namespace detail { int f() { return 0; } }\n\
        }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy {\n\
          inline namespace v1 {\n\
            namespace detail { struct Moved {}; }\n\
          }\n\
        }\n\
        using namespace legacy;\n\
        int main() {\n\
          return detail::f() + v1::detail::f() + legacy::detail::f() + legacy::v1::detail::f();\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let mason_sym = sym("mason");
            let detail_sym = sym("detail");
            let v1_sym = sym("v1");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let op_main = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "v1", "detail"]));
            let v1_ns = NsRef::Real(ns_by_path(ast, &["legacy", "v1"]));

            let r_detail = row_main(fe, SRC, "return detail::f()", "f", RefRole::Expr);
            let r_v1_detail = row_main(fe, SRC, "+ v1::detail::f()", "f", RefRole::Expr);
            let r_leg_detail = row_main(fe, SRC, "+ legacy::detail::f()", "f", RefRole::Expr);
            let r_leg_v1_detail =
                row_main(fe, SRC, "+ legacy::v1::detail::f()", "f", RefRole::Expr);

            // Positive twin (no added `using namespace ::mason;`): all 4 certify!
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &[],
            )
            .unwrap();
            let map_ok = assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "inline_ok");
            assert_eq!(map_ok[&r_detail].verdict, Ok(()));
            assert_eq!(map_ok[&r_v1_detail].verdict, Ok(()));
            assert_eq!(map_ok[&r_leg_detail].verdict, Ok(()));
            assert_eq!(map_ok[&r_leg_v1_detail].verdict, Ok(()));

            // Negative twin: add `using namespace ::mason;` before `main()`.
            // `detail::f()` and `v1::detail::f()` become ambiguous; `legacy::detail::f()` and
            // `legacy::v1::detail::f()` stay unique and certify!
            let mason_path = [mason_sym];
            let added = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int main()", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_ambig = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &added,
            )
            .unwrap();
            let map_ambig =
                assert_batch_matches_row_by_row(fe, &sess_ambig, main_file, "inline_ambig");
            assert_eq!(map_ambig[&r_leg_detail].verdict, Ok(()));
            assert_eq!(map_ambig[&r_leg_v1_detail].verdict, Ok(()));

            let err_d = map_ambig[&r_detail].verdict.as_ref().expect_err("detail::f must refuse");
            assert_eq!(err_d.reason, RequalReason::QualifierUnstable);
            assert!(matches!(
                &err_d.witness,
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component,
                    candidates,
                }) if *component == detail_sym
                    && candidates.len() == 2
                    && candidates.contains(&KeptLookupCandidate::Namespace(detail_ns))
            ));

            let err_v1 =
                map_ambig[&r_v1_detail].verdict.as_ref().expect_err("v1::detail::f must refuse");
            assert_eq!(err_v1.reason, RequalReason::QualifierUnstable);
            assert!(matches!(
                &err_v1.witness,
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component,
                    candidates,
                }) if *component == v1_sym
                    && candidates.len() == 2
                    && candidates.contains(&KeptLookupCandidate::Namespace(v1_ns))
            ));
        });

        clang(&sources, compat, SRC, None);
        let moved_src = SRC.replacen("namespace legacy {", "namespace mason {", 1);
        clang(&sources, compat, &moved_src, None);
        let ambig_src = moved_src.replace("int main()", "using namespace ::mason;\nint main()");
        clang(&sources, compat, &ambig_src, Some("ambiguous"));
    }
}

/// Declarator-id qualifier (`int detail::f()`), friend declaration heads
/// (`friend int detail::f();`, `friend struct detail::S;`,
/// `template<class T> friend void detail::ft(T);`), and explicit
/// specialization heads (`template<> int detail::gt<int>(int) {}`,
/// `template<> struct detail::Box<int> {};`) — certifying and refusing twins
/// with Clang 19/22 parity.
#[test]
#[allow(clippy::too_many_lines)]
fn declarator_id_friend_and_explicit_specialization_heads_twins() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          int f();\n\
          struct S { int x = 0; };\n\
          template<class T> void ft(T) {}\n\
          template<class T> int gt(T) { return 1; }\n\
          template<class T> struct Box { int v = 1; };\n\
        }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace detail { struct Moved {}; } }\n\
        using namespace legacy;\n\
        int detail::f() { return 0; }\n\
        struct Host {\n\
          friend int detail::f();\n\
          friend struct detail::S;\n\
          template<class T> friend void detail::ft(T);\n\
        };\n\
        template<> int detail::gt<int>(int) { return 0; }\n\
        template<> struct detail::Box<int> { int v = 0; };\n\
        int main() {\n\
          detail::ft(0);\n\
          detail::Box<int> b;\n\
          return detail::f() + detail::gt<int>(0) + b.v;\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let mason_sym = sym("mason");
            let detail_sym = sym("detail");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let op_main = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));

            let decl_f = row_main(fe, SRC, "int detail::f() { return 0; }", "f", RefRole::Redecl);
            let friend_f = row_main(fe, SRC, "detail::f();", "f", RefRole::Elaborated);
            let friend_s = row_main(fe, SRC, "friend struct detail::S;", "S", RefRole::Elaborated);
            let friend_ft =
                row_main(fe, SRC, "friend void detail::ft(T);", "ft", RefRole::Elaborated);
            let spec_gt =
                row_main(fe, SRC, "template<> int detail::gt<int>", "gt", RefRole::SpecTarget);
            let spec_box =
                row_main(fe, SRC, "template<> struct detail::Box<int>", "Box", RefRole::SpecTarget);

            let heads = [
                ("decl_f", decl_f),
                ("friend_f", friend_f),
                ("friend_s", friend_s),
                ("friend_ft", friend_ft),
                ("spec_gt", spec_gt),
                ("spec_box", spec_box),
            ];

            // Positive twin (no added `using namespace ::mason;`): all 6 heads certify!
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &[],
            )
            .unwrap();
            let map_ok = assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "heads_ok");
            for (lbl, r) in heads {
                assert_eq!(map_ok[&r].verdict, Ok(()), "c{compat} {lbl}: expected Ok");
            }

            // Negative twin: add `using namespace ::mason;` before `int detail::f()`.
            // All 6 heads refuse with `QualifierUnstable` + `AmbiguousQualifier` naming BOTH
            // `Real(legacy::detail)` and `New(mason::detail)`!
            let mason_path = [mason_sym];
            let added = [AddedUsingDirective {
                at: loc_main(fe, SRC, "int detail::f() { return 0; }", ""),
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_ambig = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &added,
            )
            .unwrap();
            let map_ambig =
                assert_batch_matches_row_by_row(fe, &sess_ambig, main_file, "heads_ambig");
            for (lbl, r) in heads {
                let err = map_ambig[&r].verdict.as_ref().expect_err(lbl);
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "c{compat} {lbl}");
                assert!(
                    matches!(
                        &err.witness,
                        Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                            component_index: 0,
                            component,
                            candidates,
                        }) if *component == detail_sym
                            && candidates.len() == 2
                            && candidates.contains(&KeptLookupCandidate::Namespace(detail_ns))
                    ),
                    "c{compat} {lbl}: {:?}",
                    err.witness
                );
            }
        });

        clang(&sources, compat, SRC, None);
        let moved_src = SRC.replacen("namespace legacy {", "namespace mason {", 1);
        clang(&sources, compat, &moved_src, None);
        let ambig_src =
            moved_src.replace("int detail::f()", "using namespace ::mason;\nint detail::f()");
        clang(&sources, compat, &ambig_src, Some("ambiguous"));
    }
}

/// Second qualifier component ambiguity (`outer::detail::f()`), dependent
/// qualified refs (`T::type`, `detail::Trait<T>::value`, and closed qualified
/// call `detail::pick(t)`), and multi-file filtering completeness.
#[test]
#[allow(clippy::too_many_lines)]
fn second_component_ambiguity_dependent_refs_and_file_isolation() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          int f() { return 0; }\n\
          template<class T> struct Trait { static constexpr int value = 0; };\n\
          int pick(int) { return 0; }\n\
        }\n\
      }\n\
      namespace hdr_only { int g() { return legacy::detail::f(); } }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace detail { struct Moved {}; } }\n\
        namespace outer {\n\
          using namespace legacy;\n\
          int anchor = 0;\n\
        }\n\
        using namespace legacy;\n\
        template<class T> int dep_type() { typename T::type x = 0; return x; }\n\
        template<class T> int dep_trait() { return detail::Trait<T>::value; }\n\
        template<class T> int dep_call(T t) { return detail::pick(t); }\n\
        struct Wrap { using type = int; };\n\
        int main() {\n\
          return outer::detail::f() + dep_type<Wrap>() + dep_trait<int>() + dep_call(0);\n\
        }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let mason_sym = sym("mason");
            let detail_sym = sym("detail");
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let hdr_file = header_file_id(fe, "lookup.h");
            let op_main = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));

            let row_second = row_main(fe, SRC, "outer::detail::f()", "f", RefRole::Expr);
            let row_t_type = row_main(fe, SRC, "T::type", "type", RefRole::Type);
            let row_trait_val =
                row_main(fe, SRC, "detail::Trait<T>::value", "value", RefRole::Expr);
            let row_dep_call = row_main(fe, SRC, "detail::pick(t)", "pick", RefRole::Expr);
            let row_hdr_f = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    let (f, _) = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo))?;
                    (f == hdr_file
                        && r.role == RefRole::Expr
                        && r.qualifier.link() != QualLink::None)
                        .then_some(id)
                })
                .expect("header qualified ref");

            // Add `using namespace ::mason;` inside `namespace outer` AND at TU scope before `dep_call`.
            let mason_path = [mason_sym];
            let added = [
                AddedUsingDirective {
                    at: loc_main(fe, SRC, "int anchor = 0;", ""),
                    written: &mason_path,
                    rooted: true,
                    target: &mason_path,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: loc_main(fe, SRC, "template<class T> int dep_call", ""),
                    written: &mason_path,
                    rooted: true,
                    target: &mason_path,
                    at_boundary: None,
                },
            ];
            let sess = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &added,
            )
            .unwrap();

            // Main file batch: covers main.cpp qualified refs only, NOT header rows!
            let map_main = assert_batch_matches_row_by_row(fe, &sess, main_file, "main_batch");
            assert!(!map_main.contains_key(&row_hdr_f), "main batch must exclude header rows");

            // Header file batch: covers lookup.h qualified refs only, certifies `legacy::detail::f()`!
            let map_hdr = assert_batch_matches_row_by_row(fe, &sess, hdr_file, "hdr_batch");
            assert!(map_hdr.contains_key(&row_hdr_f));
            assert!(!map_hdr.contains_key(&row_second));
            assert_eq!(map_hdr[&row_hdr_f].verdict, Ok(()));

            // Second qualifier component (`detail` at index 1 in `outer::detail::f()`):
            let err_second =
                map_main[&row_second].verdict.as_ref().expect_err("outer::detail::f must refuse");
            assert_eq!(err_second.reason, RequalReason::QualifierUnstable);
            assert!(
                matches!(
                    &err_second.witness,
                    Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                        component_index: 1,
                        component,
                        candidates,
                    }) if *component == detail_sym
                        && candidates.len() == 2
                        && candidates.contains(&KeptLookupCandidate::Namespace(detail_ns))
                ),
                "c{compat}: expected AmbiguousQualifier at component_index 1, got {:?}",
                err_second.witness
            );

            // Dependent qualified refs fail closed with DependentName (matching respell_admissible):
            assert_eq!(
                map_main[&row_t_type].verdict.as_ref().unwrap_err().reason,
                RequalReason::DependentName
            );
            assert_eq!(
                map_main[&row_trait_val].verdict.as_ref().unwrap_err().reason,
                RequalReason::DependentName
            );

            // Closed qualified call `detail::pick(t)` refuses with AmbiguousQualifier when
            // `detail` is ambiguous, and certifies in the positive twin!
            let err_call =
                map_main[&row_dep_call].verdict.as_ref().expect_err("detail::pick(t) must refuse");
            assert_eq!(err_call.reason, RequalReason::QualifierUnstable);
            assert!(matches!(
                &err_call.witness,
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component,
                    candidates,
                }) if *component == detail_sym && candidates.len() == 2
            ));

            // Positive twin (no added directives): `outer::detail::f()` and `detail::pick(t)` certify!
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op_main],
                &[moved(op_main)],
                mason_sym,
                &[],
            )
            .unwrap();
            let map_ok = assert_batch_matches_row_by_row(fe, &sess_ok, main_file, "second_ok");
            assert_eq!(map_ok[&row_second].verdict, Ok(()));
            assert_eq!(map_ok[&row_dep_call].verdict, Ok(()));
        });

        clang(&sources, compat, SRC, None);
        let moved_src = SRC.replacen("namespace legacy {", "namespace mason {", 1);
        clang(&sources, compat, &moved_src, None);
        let ambig_outer =
            moved_src.replace("int anchor = 0;", "using namespace ::mason;\n  int anchor = 0;");
        clang(&sources, compat, &ambig_outer, Some("ambiguous"));
    }
}

/// Terminal-level witnesses (`AmbiguousTerminal` and `ReboundTerminal`) and
/// macro-expanded qualified written refs in the target file.
#[test]
fn terminal_ambiguity_rebound_and_macro_expanded_rows() {
    const HDR: &str = "namespace a { int v = 1; }\n\
        namespace b { int v = 2; }\n\
        namespace udir_b { using namespace ::b; }\n\
        namespace holder { using namespace ::a; }\n\
        namespace target {\n\
          int over(int) { return 0; }\n\
        }\n\
        namespace extra {\n\
          int over(long) { return 1; }\n\
        }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        int use_ambig() { return holder::v; }\n\
        int use_rebound() {\n\
          auto p = static_cast<int (*)(int)>(&target::over);\n\
          return p(0);\n\
        }\n\
        #define CALL_TARGET() target::over(0)\n\
        int use_macro() { return CALL_TARGET(); }\n\
        int main() { return (use_ambig() != 1) + use_rebound() + use_macro(); }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();

            let holder_ns = NsRef::Real(ns_by_path(ast, &["holder"]));
            let target_ns = NsRef::Real(ns_by_path(ast, &["target"]));
            let a_v = ast.first(lookup_decl(ast, ns_by_path(ast, &["a"]), "v"));
            let b_v = ast.first(lookup_decl(ast, ns_by_path(ast, &["b"]), "v"));
            let extra_over = ast.first(lookup_decl(ast, ns_by_path(ast, &["extra"]), "over"));
            let udir_b_ns = ns_by_path(ast, &["udir_b"]);
            let udir_b = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::UsingDirective
                        && ast.decls.get(d).ctx() == Some(udir_b_ns)
                })
                .expect("using namespace ::b");

            let row_ambig = row_main(fe, SRC, "holder::v;", "v", RefRole::Expr);
            let row_rebound = row_main(fe, SRC, "&target::over", "over", RefRole::Expr);

            // 1) AmbiguousTerminal: add `using namespace ::b;` to `holder` (which already
            //    has `using namespace ::a;`) so `holder::v` becomes ambiguous between `a::v` and `b::v`.
            let add_b = [(holder_ns, udir_b)];
            let cf_ambig = NsCounterfactual { add: &add_b, ..NsCounterfactual::NONE };
            let holder_op = opening(fe, "lookup.h", "holder");
            let holder_rbrace = ast.namespace_def(holder_op).unwrap().rbrace.unwrap();
            let paste_b = [(udir_b, holder_rbrace)];
            let sess_ambig =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_ambig, &paste_b).unwrap();
            let map_ambig =
                assert_batch_matches_row_by_row(fe, &sess_ambig, main_file, "ambig_terminal");
            let err_ambig =
                map_ambig[&row_ambig].verdict.as_ref().expect_err("holder::v ambiguous");
            assert_eq!(err_ambig.reason, RequalReason::QualifierUnstable);
            let mut expected_cands =
                vec![KeptLookupCandidate::Decl(a_v), KeptLookupCandidate::Decl(b_v)];
            expected_cands.sort_unstable();
            assert_eq!(
                err_ambig.witness,
                Some(KeptQualifiedRefWitness::AmbiguousTerminal { candidates: expected_cands })
            );

            // 2) ReboundTerminal: add `extra::over(long)` into `target` so taking `&target::over`
            //    gains an overload in `target` (`ReboundTerminal` naming both overloads).
            let add_over = [(target_ns, extra_over)];
            let cf_rebound = NsCounterfactual { add: &add_over, ..NsCounterfactual::NONE };
            let target_op = opening(fe, "lookup.h", "target");
            let target_rbrace = ast.namespace_def(target_op).unwrap().rbrace.unwrap();
            let paste_over = [(extra_over, target_rbrace)];
            let sess_rebound =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_rebound, &paste_over).unwrap();
            let map_rebound =
                assert_batch_matches_row_by_row(fe, &sess_rebound, main_file, "rebound_terminal");
            let err_reb = map_rebound[&row_rebound]
                .verdict
                .as_ref()
                .expect_err("&target::over gained overload");
            assert_eq!(err_reb.reason, RequalReason::QualifierUnstable);
            assert!(
                matches!(
                    &err_reb.witness,
                    Some(KeptQualifiedRefWitness::ReboundTerminal { namespace, found })
                        if *namespace == target_ns
                            && found.contains(&KeptLookupCandidate::Decl(extra_over))
                ),
                "c{compat}: expected ReboundTerminal, got {:?}",
                err_reb.witness
            );

            // 3) Macro-expanded qualified ref `CALL_TARGET()` in `main.cpp` IS included in
            //    `main_file`'s batch and agrees with `respell_admissible`.
            let macro_row = ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (!r.range.lo.is_file()
                        && r.role == RefRole::Expr
                        && r.qualifier.link() != QualLink::None)
                        .then_some(id)
                })
                .expect("macro-expanded qualified ref");
            assert!(map_rebound.contains_key(&macro_row));
        });
    }
}

fn clang_expect_exit(sources: &Sources, compat: &str, program: &str, expected_code: i32) {
    let path = sources.0.join("edited_exit.cpp");
    std::fs::write(&path, program).unwrap();
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match std::process::Command::new(&compiler)
        .arg("-std=c++2c")
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping oracle {compiler}: {err}");
            return;
        }
        Err(err) => panic!("could not run {compiler}: {err}"),
    };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler}: {diagnostics}\n{program}");
    let status = std::process::Command::new(exe).status().unwrap();
    assert_eq!(
        status.code(),
        Some(expected_code),
        "{compiler}: expected exit {expected_code}, got {status}\n{program}"
    );
}

/// Kept class-member, enumerator, nested-type, and template-id terminals
/// (`detail::S::x`, `detail::S::A`, `detail::S::T`, `detail::Col::Red`,
/// `detail::Box<int>::v`, `detail::S::Inner::y`, and unqualified `S::x`)
/// certify through their first non-namespace step when unchanged and report
/// `QualifierUnstable` + witness on every terminal row when that step or a
/// nested template argument becomes ambiguous; dependent member rows
/// (`detail::Box<T>::v`) still fail closed (`DependentName`).
/// (`[basic.lookup.qual]`, `[namespace.udir]`, `[temp.dep]`)
#[test]
#[allow(clippy::too_many_lines)]
fn class_enum_template_id_terminals_certify_through_first_non_namespace_step() {
    const HDR: &str = "\
        namespace legacy {\n\
          struct Top { static int k; };\n\
          struct Arg {};\n\
          constexpr int k(long) { return 0; }\n\
          constexpr int n = 0;\n\
          namespace detail {\n\
            struct S {\n\
              static int x;\n\
              enum E { A = 0 };\n\
              using T = int;\n\
              struct Inner { static int y; };\n\
            };\n\
            enum class Col { Red = 0 };\n\
            template <class T> struct Box { static int v; };\n\
            template <int N> struct B2 { static const int v = N; };\n\
            template <int N> struct B3 { static const int v = N; };\n\
          }\n\
        }\n\
        inline int legacy::Top::k = 0;\n\
        inline int legacy::detail::S::x = 0;\n\
        inline int legacy::detail::S::Inner::y = 0;\n\
        template <class T> int legacy::detail::Box<T>::v = 0;\n\
        namespace extra {\n\
          struct Top {};\n\
          struct Arg {};\n\
          constexpr int k(int) { return 1; }\n\
          constexpr int n = 1;\n\
        }\n";
    const SRC: &str = "\
        #include \"lookup.h\"\n\
        namespace legacy {\n\
          namespace detail {\n\
            struct Moved {};\n\
          }\n\
        }\n\
        using namespace legacy;\n\
        int a1() { return Top::k; }\n\
        int a2() { return detail::S::x; }\n\
        int a3() { return detail::S::A; }\n\
        int a4() { return detail::Box<int>::v; }\n\
        int a5() { return detail::Box<Arg>::v; }\n\
        int a6() { detail::S::T t = 0; return t; }\n\
        int a7() { return (int)detail::Col::Red; }\n\
        int a8() { return detail::S::Inner::y; }\n\
        int b5() { return detail::B2<k(0)>::v; }\n\
        int c3() { return detail::B3<n>::v; }\n\
        template <class T> int dep() { return detail::Box<T>::v; }\n\
        int main() { return a1() + a2() + a3() + a4() + a5() + a6() + a7() + a8() + b5() + c3() + dep<int>(); }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let mason = ast.symbols().intern("mason");
            let detail_sym = ast.symbols().intern("detail");
            let top_sym = ast.symbols().intern("Top");
            let legacy_detail_ns = NsRef::Real(ns_by_path(ast, &["legacy", "detail"]));
            let op = opening(fe, "main.cpp", "legacy");
            let moved_segs = [moved(op)];

            let r_top_k = row_main(fe, SRC, "Top::k", "k", RefRole::Expr);
            let r_s = row_main(fe, SRC, "detail::S::x", "S", RefRole::Nns);
            let r_x = row_main(fe, SRC, "detail::S::x", "x", RefRole::Expr);
            let r_a = row_main(fe, SRC, "detail::S::A", "A", RefRole::Expr);
            let r_box_int = row_main(fe, SRC, "detail::Box<int>::v", "Box", RefRole::Nns);
            let r_v_int = row_main(fe, SRC, "detail::Box<int>::v", "v", RefRole::Expr);
            let r_box_arg = row_main(fe, SRC, "detail::Box<Arg>::v", "Box", RefRole::Nns);
            let r_arg = row_main(fe, SRC, "detail::Box<Arg>::v", "Arg", RefRole::Type);
            let r_v_arg = row_main(fe, SRC, "detail::Box<Arg>::v", "v", RefRole::Expr);
            let r_t = row_main(fe, SRC, "detail::S::T t", "T", RefRole::Type);
            let r_col = row_main(fe, SRC, "detail::Col::Red", "Col", RefRole::Nns);
            let r_red = row_main(fe, SRC, "detail::Col::Red", "Red", RefRole::Expr);
            let r_inner = row_main(fe, SRC, "detail::S::Inner::y", "Inner", RefRole::Nns);
            let r_y = row_main(fe, SRC, "detail::S::Inner::y", "y", RefRole::Expr);
            let r_b2 = row_main(fe, SRC, "detail::B2<k(0)>::v", "B2", RefRole::Nns);
            let r_k = row_main(fe, SRC, "detail::B2<k(0)>::v", "k", RefRole::Expr);
            let r_b2_v = row_main(fe, SRC, "detail::B2<k(0)>::v", "v", RefRole::Expr);
            let r_b3 = row_main(fe, SRC, "detail::B3<n>::v", "B3", RefRole::Nns);
            let r_n = row_main(fe, SRC, "detail::B3<n>::v", "n", RefRole::Expr);
            let r_b3_v = row_main(fe, SRC, "detail::B3<n>::v", "v", RefRole::Expr);
            let r_dep_v = row_main(fe, SRC, "detail::Box<T>::v", "v", RefRole::Expr);

            // 1) Unchanged twin: no added using-directives. Every concrete Nns AND
            //    every concrete class/enum/template-id terminal certifies `Ok(())`;
            //    the dependent member row `detail::Box<T>::v` stays `DependentName`.
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op],
                &moved_segs,
                mason,
                &[],
            )
            .unwrap();
            let batch_ok: HashMap<_, _> = sess_ok
                .check_kept_qualified_refs_in_file(main_file)
                .into_iter()
                .map(|c| (c.row, c))
                .collect();
            for (name, r) in [
                ("Top::k", r_top_k),
                ("detail::S", r_s),
                ("detail::S::x", r_x),
                ("detail::S::A", r_a),
                ("detail::Box<int>", r_box_int),
                ("detail::Box<int>::v", r_v_int),
                ("detail::Box<Arg>", r_box_arg),
                ("detail::Box<Arg>::v", r_v_arg),
                ("detail::S::T", r_t),
                ("detail::Col", r_col),
                ("detail::Col::Red", r_red),
                ("detail::S::Inner", r_inner),
                ("detail::S::Inner::y", r_y),
                ("detail::B2<k(0)>", r_b2),
                ("detail::B2<k(0)>::v", r_b2_v),
                ("detail::B3<n>", r_b3),
                ("detail::B3<n>::v", r_b3_v),
            ] {
                assert_eq!(batch_ok[&r].verdict, Ok(()), "c{compat}: unchanged {name}");
            }
            let dep_err =
                batch_ok[&r_dep_v].verdict.as_ref().expect_err("dependent detail::Box<T>::v");
            assert_eq!(dep_err.reason, RequalReason::DependentName);

            // 2) Ambiguous twin: add `using namespace ::mason;` right after `using namespace legacy;`.
            //    `mason::detail` makes `detail` ambiguous, so EVERY Nns row AND EVERY terminal row
            //    (`x`, `A`, `T`, `Red`, `v`, `Inner`, `y`) refuses with `AmbiguousQualifier` naming
            //    both `legacy::detail` and `mason::detail`. `Top::k` remains unique (`Ok(())`).
            let mason_path = [mason];
            let add_loc = loc_main(fe, SRC, "int a1()", "");
            let added = [AddedUsingDirective {
                at: add_loc,
                written: &mason_path,
                rooted: true,
                target: &mason_path,
                at_boundary: None,
            }];
            let sess_ambig = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op],
                &moved_segs,
                mason,
                &added,
            )
            .unwrap();
            let batch_ambig: HashMap<_, _> = sess_ambig
                .check_kept_qualified_refs_in_file(main_file)
                .into_iter()
                .map(|c| (c.row, c))
                .collect();
            for (name, r) in [
                ("detail::S", r_s),
                ("detail::S::x", r_x),
                ("detail::S::A", r_a),
                ("detail::Box<int>", r_box_int),
                ("detail::Box<int>::v", r_v_int),
                ("detail::Box<Arg>", r_box_arg),
                ("detail::Box<Arg>::v", r_v_arg),
                ("detail::S::T", r_t),
                ("detail::Col", r_col),
                ("detail::Col::Red", r_red),
                ("detail::S::Inner", r_inner),
                ("detail::S::Inner::y", r_y),
                ("detail::B2<k(0)>", r_b2),
                ("detail::B2<k(0)>::v", r_b2_v),
                ("detail::B3<n>", r_b3),
                ("detail::B3<n>::v", r_b3_v),
            ] {
                let err = batch_ambig[&r]
                    .verdict
                    .as_ref()
                    .expect_err(&format!("c{compat}: {name} must refuse"));
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "c{compat}: {name}");
                assert!(
                    matches!(
                        &err.witness,
                        Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                            component_index: 0,
                            component,
                            candidates,
                        }) if *component == detail_sym
                            && candidates.len() == 2
                            && candidates.contains(&KeptLookupCandidate::Namespace(legacy_detail_ns))
                            && candidates
                                .iter()
                                .any(|c| matches!(c, KeptLookupCandidate::Namespace(NsRef::New(_))))
                    ),
                    "c{compat}: {name} witness = {:?}",
                    err.witness
                );
            }
            assert_eq!(batch_ambig[&r_top_k].verdict, Ok(()), "Top::k stays unique");

            // 3) Unqualified class qualifier (`Top::k`) and nested template arguments
            //    (type arg `detail::Box<Arg>::v`, non-type call arg `detail::B2<k(0)>::v`,
            //    non-type var arg `detail::B3<n>::v`) when `extra` (NO `detail`) is brought
            //    in via an added `using namespace ::extra;`:
            //    `detail::S::x`, `detail::Box<int>::v`, and the `Nns` rows `Box`/`B2`/`B3`
            //    stay `Ok(())`; `Top::k` refuses with `AmbiguousQualifier` on `Top`; and
            //    `detail::Box<Arg>::v`, `detail::B2<k(0)>::v`, `detail::B3<n>::v` all refuse
            //    with `QualifierUnstable` + `TemplateArgument { argument_row }` naming `Arg`,
            //    `k`, and `n` respectively (never a false `MissingQualifier`).
            let legacy_top = ast.first(lookup_decl(ast, ns_by_path(ast, &["legacy"]), "Top"));
            let extra_top = ast.first(lookup_decl(ast, ns_by_path(ast, &["extra"]), "Top"));
            let extra_sym = ast.symbols().intern("extra");
            let extra_path = [extra_sym];
            let added_extra_dir = [AddedUsingDirective {
                at: add_loc,
                written: &extra_path,
                rooted: true,
                target: &extra_path,
                at_boundary: None,
            }];
            let sess_args = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op],
                &moved_segs,
                mason,
                &added_extra_dir,
            )
            .unwrap();
            let batch_args: HashMap<_, _> = sess_args
                .check_kept_qualified_refs_in_file(main_file)
                .into_iter()
                .map(|c| (c.row, c))
                .collect();
            // `detail::S::x`, `detail::Box<int>::v`, and the `Nns` rows `Box`/`B2`/`B3` stay Ok.
            assert_eq!(batch_args[&r_x].verdict, Ok(()), "detail::S::x unaffected");
            assert_eq!(batch_args[&r_v_int].verdict, Ok(()), "detail::Box<int>::v unaffected");
            assert_eq!(batch_args[&r_box_arg].verdict, Ok(()), "detail::Box Nns unaffected");
            assert_eq!(batch_args[&r_b2].verdict, Ok(()), "detail::B2 Nns unaffected");
            assert_eq!(batch_args[&r_b3].verdict, Ok(()), "detail::B3 Nns unaffected");
            // `Top::k` refuses on unqualified `Top` with AmbiguousQualifier naming both structs.
            let err_top = batch_args[&r_top_k].verdict.as_ref().expect_err("Top::k ambiguous");
            assert_eq!(err_top.reason, RequalReason::QualifierUnstable);
            let mut expected_top_cands =
                vec![KeptLookupCandidate::Decl(legacy_top), KeptLookupCandidate::Decl(extra_top)];
            expected_top_cands.sort_unstable();
            assert_eq!(
                err_top.witness,
                Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: 0,
                    component: top_sym,
                    candidates: expected_top_cands,
                })
            );
            // Nested template arguments (type `Arg`, non-type call `k(0)`, non-type var `n`)
            // all refuse with `TemplateArgument { argument_row }` naming their argument row.
            for (label, term_row, arg_row) in [
                ("detail::Box<Arg>::v", r_v_arg, r_arg),
                ("detail::B2<k(0)>::v", r_b2_v, r_k),
                ("detail::B3<n>::v", r_b3_v, r_n),
            ] {
                let err = batch_args[&term_row]
                    .verdict
                    .as_ref()
                    .expect_err(&format!("c{compat}: {label} unstable"));
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "c{compat}: {label}");
                assert_eq!(
                    err.witness,
                    Some(KeptQualifiedRefWitness::TemplateArgument { argument_row: arg_row }),
                    "c{compat}: {label} witness"
                );
            }
        });

        let post_ok = SRC.replacen("namespace legacy {", "namespace mason {", 1);
        clang(&sources, compat, &post_ok, None);
        let post_ambig = post_ok.replace(
            "using namespace legacy;",
            "using namespace legacy;\nusing namespace ::mason;",
        );
        clang(&sources, compat, &post_ambig, Some("ambiguous"));
        let post_extra_n = post_ok
            .replace("using namespace legacy;", "using namespace legacy;\nusing namespace ::extra;")
            .replace("int a1() { return Top::k; }", "int a1() { return 0; }")
            .replace("int a5() { return detail::Box<Arg>::v; }", "int a5() { return 0; }");
        clang(&sources, compat, &post_extra_n, Some("ambiguous"));
        // `detail::B2<k(0)>::v` alone compiles with `using namespace ::extra;` but binds
        // `extra::k(int)` and returns 1 instead of 0!
        let post_extra_k_only =
            post_extra_n.replace("int c3() { return detail::B3<n>::v; }", "int c3() { return 0; }");
        clang_expect_exit(&sources, compat, &post_extra_k_only, 1);
    }
}

/// Stacked `using namespace legacy; using namespace legacy::vfs;` with a kept
/// nested type `detail::InMemoryDirectory::const_iterator I;` certifies every
/// qualified row when unchanged and refuses both the class `Nns` row and the
/// nested-type terminal row with `AmbiguousQualifier` when a synthesized
/// `mason::vfs::detail` is brought into scope (`[basic.lookup.qual]`,
/// `[namespace.udir]`).
#[test]
#[allow(clippy::too_many_lines)]
fn stacked_using_directives_nested_type_iterator_twins() {
    const HDR: &str = "\
        namespace legacy {\n\
          namespace vfs {\n\
            namespace detail {\n\
              struct InMemoryDirectory {\n\
                using const_iterator = const int*;\n\
              };\n\
            }\n\
          }\n\
        }\n";
    const SRC: &str = "\
        #include \"lookup.h\"\n\
        namespace legacy {\n\
          namespace vfs {\n\
            namespace detail {\n\
              struct MovedNode {};\n\
            }\n\
          }\n\
        }\n\
        using namespace legacy;\n\
        using namespace legacy::vfs;\n\
        int use_iter() {\n\
          detail::InMemoryDirectory::const_iterator I = nullptr;\n\
          return I == nullptr ? 0 : 1;\n\
        }\n\
        int main() { return use_iter(); }\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let main_file = fe.main_file.unwrap();
            let mason = ast.symbols().intern("mason");
            let vfs_sym = ast.symbols().intern("vfs");
            let detail_sym = ast.symbols().intern("detail");
            let legacy_detail_ns =
                NsRef::Real(ns_by_path(ast, &["legacy", "vfs", "detail"]));
            let op = opening(fe, "main.cpp", "legacy");
            let moved_segs = [moved(op)];

            let r_dir = row_main(fe, SRC, "detail::InMemoryDirectory::const_iterator", "InMemoryDirectory", RefRole::Nns);
            let r_iter = row_main(fe, SRC, "detail::InMemoryDirectory::const_iterator", "const_iterator", RefRole::Type);

            // Unchanged twin: both `InMemoryDirectory` and `const_iterator` certify.
            let sess_ok = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op],
                &moved_segs,
                mason,
                &[],
            )
            .unwrap();
            let batch_ok: HashMap<_, _> = sess_ok
                .check_kept_qualified_refs_in_file(main_file)
                .into_iter()
                .map(|c| (c.row, c))
                .collect();
            assert_eq!(batch_ok[&r_dir].verdict, Ok(()), "c{compat}: InMemoryDirectory ok");
            assert_eq!(batch_ok[&r_iter].verdict, Ok(()), "c{compat}: const_iterator ok");

            // Ambiguous twin: add `using namespace mason::vfs;` after `using namespace legacy::vfs;`.
            let mason_vfs_path = [mason, vfs_sym];
            let add_loc = loc_main(fe, SRC, "int use_iter()", "");
            let added = [AddedUsingDirective {
                at: add_loc,
                written: &mason_vfs_path,
                rooted: false,
                target: &mason_vfs_path,
                at_boundary: None,
            }];
            let sess_ambig = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[op],
                &moved_segs,
                mason,
                &added,
            )
            .unwrap();
            let batch_ambig: HashMap<_, _> = sess_ambig
                .check_kept_qualified_refs_in_file(main_file)
                .into_iter()
                .map(|c| (c.row, c))
                .collect();
            for (name, r) in [("InMemoryDirectory", r_dir), ("const_iterator", r_iter)] {
                let err = batch_ambig[&r].verdict.as_ref().expect_err("must refuse");
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "c{compat}: {name}");
                assert!(
                    matches!(
                        &err.witness,
                        Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                            component_index: 0,
                            component,
                            candidates,
                        }) if *component == detail_sym
                            && candidates.len() == 2
                            && candidates.contains(&KeptLookupCandidate::Namespace(legacy_detail_ns))
                            && candidates
                                .iter()
                                .any(|c| matches!(c, KeptLookupCandidate::Namespace(NsRef::New(_))))
                    ),
                    "c{compat}: {name} witness = {:?}",
                    err.witness
                );
            }
        });

        let post_ok = SRC.replacen("namespace legacy {", "namespace mason {", 1);
        clang(&sources, compat, &post_ok, None);
        let post_ambig = post_ok.replace(
            "using namespace legacy::vfs;",
            "using namespace legacy::vfs;\nusing namespace mason::vfs;",
        );
        clang(&sources, compat, &post_ambig, Some("ambiguous"));
    }
}
