//! Multi-pair split directive sessions: replaying retained written namespace
//! qualifiers under all of a file's rewritten using-directives
//! (`[namespace.udir]`, `[basic.lookup.qual]`, `[namespace.def.inline]`,
//! `[namespace.alias]`; WP-5398).

use std::path::Path;

use kiln_ast::ns_lookup::{SplitSegment, SplitUsingDirective};
use kiln_driver::{
    AddedUsingDirective, AssumedPasteProducts, OpeningWrapSegment, PlacementAssumptions,
    PlacementOptions, RetainedLookupOutcome, SplitDirectiveId, SplitDirectivePair,
    SplitDirectivePairConflict, SplitGuardedImport, SplitNomination, SplitNomineeEmptiness,
    SplitOpeningIndependence, SplitSide,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

const GUARD_1: u64 = 0x5398_0001;
const GUARD_2: u64 = 0x5398_0002;
const GUARD_3: u64 = 0x5398_0003;

fn loc_in(
    fe: &FrontEnd<'_, '_>,
    file: kiln_source::FileId,
    source: &str,
    spelling: &str,
    token: &str,
) -> Loc {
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

fn openings_in(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> Vec<DeclId> {
    fe.ast
        .namespace_defs()
        .filter(|n| {
            let Some((id, _)) = fe.sm.offset_of(n.namespace_kw) else { return false };
            Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .map(|n| n.decl)
        .collect()
}

fn moved(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn retained_seg(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Retained }
}

/// Reduced real-code shape: `using namespace legacy; using namespace detail;`
/// with an out-of-line definition `DynInt detail::floorDiv(...)` where
/// `legacy::detail` has a mover elsewhere (all openings in this TU retained)
/// or also has a moved opening in this TU.
/// Rewriting both directives with guarded stubs makes `detail` ambiguous
/// (`::legacy::detail` vs `::mason::detail`) after Pair 2's guard, stays
/// `Same` before Pair 2's guard, and is invariant to pair order.
#[test]
#[allow(clippy::too_many_lines)]
fn repro_shape_ambiguous_positional_and_order_independent() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          struct DynInt { int v; };\n\
          DynInt floorDiv(DynInt a, DynInt b);\n\
        }\n\
      }\n";
    const BASE_MAIN: &str = "#include \"lookup.h\"\n\
        using namespace legacy;\n\
        detail::DynInt before_second;\n\
        using namespace detail;\n\
        DynInt detail::floorDiv(DynInt a, DynInt b) { return {a.v / b.v}; }\n\
        int main() { return detail::floorDiv({6}, {2}).v != 3; }\n";
    const WITH_MOVED_MAIN: &str = "#include \"lookup.h\"\n\
        namespace legacy { struct Moved {}; }\n\
        using namespace legacy;\n\
        detail::DynInt before_second;\n\
        using namespace detail;\n\
        DynInt detail::floorDiv(DynInt a, DynInt b) { return {a.v / b.v}; }\n\
        int main() { return detail::floorDiv({6}, {2}).v != 3; }\n";

    for compat in ["19", "22"] {
        for (label, source, has_local_moved) in
            [("mover_elsewhere", BASE_MAIN, false), ("local_moved", WITH_MOVED_MAIN, true)]
        {
            let sources = Sources::new(HDR, source);
            sources.check(compat, |fe| {
                let sym = |s| fe.ast.symbols().intern(s);
                let legacy_sym = sym("legacy");
                let detail_sym = sym("detail");
                let mason_sym = sym("mason");
                let pp = fe.pp.record().unwrap();

                let udir_legacy = directive_main(fe, source, "using namespace legacy;", "legacy");
                let udir_detail = directive_main(fe, source, "using namespace detail;", "detail");
                let legacy_ns =
                    NsRef::Real(fe.ast.primary_context(fe.ast.using_target(udir_legacy).unwrap()));
                let detail_ns =
                    NsRef::Real(fe.ast.primary_context(fe.ast.using_target(udir_detail).unwrap()));
                let tu = NsRef::Real(fe.ast.tu);

                let (edited_ops, segs) = if has_local_moved {
                    let op = opening(fe, "main.cpp", "legacy");
                    (vec![op], vec![moved(op)])
                } else {
                    let op = opening(fe, "lookup.h", "legacy");
                    (vec![op], vec![retained_seg(op)])
                };

                let ret1 = [legacy_sym];
                let guard1_target = [mason_sym];
                let ret2 = [legacy_sym, detail_sym];
                let guard2_target = [mason_sym, detail_sym];
                let p1 = SplitDirectivePair {
                    retained_directive: udir_legacy,
                    retained: &ret1,
                    guard: Some(SplitGuardedImport {
                        at: loc_main(fe, source, "detail::DynInt before_second;", ""),
                        target: &guard1_target,
                        id: GUARD_1,
                    }),
                };
                let p2 = SplitDirectivePair {
                    retained_directive: udir_detail,
                    retained: &ret2,
                    guard: Some(SplitGuardedImport {
                        at: loc_main(fe, source, "DynInt detail::floorDiv", ""),
                        target: &guard2_target,
                        id: GUARD_2,
                    }),
                };

                let s12 = RequalSession::with_split_directive_pairs(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&edited_ops, &segs),
                    mason_sym,
                    &[],
                    &[p1, p2],
                )
                .unwrap_or_else(|e| panic!("c{compat}, {label} [p1, p2]: {e:?}"));
                let s21 = RequalSession::with_split_directive_pairs(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&edited_ops, &segs),
                    mason_sym,
                    &[],
                    &[p2, p1],
                )
                .unwrap_or_else(|e| panic!("c{compat}, {label} [p2, p1]: {e:?}"));

                let floor_redecl =
                    row_main(fe, source, "DynInt detail::floorDiv", "floorDiv", RefRole::Redecl);
                let floor_nns =
                    row_main(fe, source, "DynInt detail::floorDiv", "detail", RefRole::Nns);
                let call_nns =
                    row_main(fe, source, "return detail::floorDiv", "detail", RefRole::Nns);
                let before_nns =
                    row_main(fe, source, "detail::DynInt before_second;", "detail", RefRole::Nns);

                // Before Pair 2's guard stub, `::mason::detail` is not declared yet -> Same.
                let before_12 = s12.retained_namespace_lookup(before_nns).unwrap();
                let before_21 = s21.retained_namespace_lookup(before_nns).unwrap();
                assert_eq!(before_12, before_21, "c{compat}, {label}, before order");
                assert_eq!(
                    before_12.outcome,
                    RetainedLookupOutcome::Same(detail_ns),
                    "c{compat}, {label}"
                );
                assert_eq!(before_12.rooted_retained, Ok(vec![legacy_sym, detail_sym]));

                // After Pair 2's guard stub, `detail::floorDiv` is Ambiguous (`legacy::detail` vs `mason::detail`).
                let ans_12 = s12.retained_namespace_lookup(floor_redecl).unwrap();
                let ans_21 = s21.retained_namespace_lookup(floor_redecl).unwrap();
                assert_eq!(ans_12, ans_21, "c{compat}, {label}, order independence");
                assert_eq!(s12.retained_namespace_lookup(floor_nns).unwrap(), ans_12);
                // `DynInt ::legacy::detail::floorDiv` glues; replay still reports Ambiguous!
                assert_eq!(ans_12.rooted_retained, Err(RequalReason::QualifierGlues));
                let RetainedLookupOutcome::Ambiguous(ref cands) = ans_12.outcome else {
                    panic!("c{compat}, {label}: expected Ambiguous, got {:?}", ans_12.outcome);
                };
                let [cand_old @ NsRef::Real(_), cand_new @ NsRef::New(_)] = cands.as_slice() else {
                    panic!("c{compat}, {label}: expected [Real, New], got {cands:?}");
                };
                assert_eq!(*cand_old, detail_ns);
                let proj = s12.projected_namespace(*cand_new).unwrap();
                assert_eq!(proj.name, Some(detail_sym));
                let parent_proj = s12.projected_namespace(proj.parent.unwrap()).unwrap();
                assert_eq!(parent_proj.name, Some(mason_sym));
                assert_eq!(ans_12.components.len(), 1);
                assert!(ans_12.components[0].ambiguous);
                assert_eq!(
                    ans_12.components[0].nominations,
                    vec![
                        SplitNomination {
                            scope: tu,
                            directive: SplitDirectiveId::Written(udir_legacy),
                            target: legacy_ns,
                        },
                        SplitNomination {
                            scope: tu,
                            directive: SplitDirectiveId::Guarded(GUARD_1),
                            target: proj.parent.unwrap(),
                        },
                    ]
                );

                // In `main()`, `detail::floorDiv` is also Ambiguous and has a valid rooted replacement.
                let main_call_verdict = s12.retained_namespace_lookup(call_nns).unwrap();
                assert_eq!(main_call_verdict.outcome, ans_12.outcome);
                assert_eq!(main_call_verdict.rooted_retained, Ok(vec![legacy_sym, detail_sym]));
                assert_eq!(s21.retained_namespace_lookup(call_nns).unwrap(), main_call_verdict);
            });

            // Clang parity at compat 19 & 22.
            clang(&sources, compat, source, None);
            let mut rewritten = source.to_owned();
            if has_local_moved {
                rewritten = rewritten.replacen(
                    "namespace legacy { struct Moved {}; }",
                    "namespace mason { struct Moved {}; }",
                    1,
                );
            }
            rewritten = rewritten
                .replace(
                    "using namespace legacy;",
                    "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
                )
                .replace(
                    "using namespace detail;",
                    "using namespace ::legacy::detail;\n\
                     namespace mason { namespace detail {} }\n\
                     using namespace ::mason::detail;",
                );
            clang(&sources, compat, &rewritten, Some("reference to 'detail' is ambiguous"));
            let repaired = rewritten
                .replace("DynInt detail::floorDiv", "DynInt (::legacy::detail::floorDiv)")
                .replace("return detail::floorDiv", "return ::legacy::detail::floorDiv");
            // Note: `detail::DynInt before_second;` stays untouched and compiles cleanly!
            clang(&sources, compat, &repaired, None);
        }
    }
}

/// Single-import control (only `using namespace legacy;` -> `namespace mason {}
/// using namespace ::mason;`, no `mason::detail` stub) AND multi-pair unguarded
/// control (Pair 2 has `guard: None`): `detail::floorDiv` resolves `Same` and
/// clang compiles cleanly.
#[test]
#[allow(clippy::too_many_lines)]
fn single_import_and_unguarded_controls_resolve_same() {
    const HDR: &str = "namespace legacy {\n\
        namespace detail {\n\
          struct DynInt { int v; };\n\
          DynInt floorDiv(DynInt a, DynInt b);\n\
        }\n\
      }\n";
    const SINGLE_MAIN: &str = "#include \"lookup.h\"\n\
        using namespace legacy;\n\
        detail::DynInt detail::floorDiv(detail::DynInt a, detail::DynInt b) { return {a.v / b.v}; }\n\
        int main() { return detail::floorDiv({6}, {2}).v != 3; }\n";
    const TWO_DIR_MAIN: &str = "#include \"lookup.h\"\n\
        using namespace legacy;\n\
        using namespace detail;\n\
        DynInt detail::floorDiv(DynInt a, DynInt b) { return {a.v / b.v}; }\n\
        int main() { return detail::floorDiv({6}, {2}).v != 3; }\n";

    for compat in ["19", "22"] {
        // Control 1: single root directive pair only.
        let s1 = Sources::new(HDR, SINGLE_MAIN);
        s1.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let mason_sym = sym("mason");
            let op = opening(fe, "lookup.h", "legacy");
            let udir_legacy = directive_main(fe, SINGLE_MAIN, "using namespace legacy;", "legacy");
            let detail_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "detail")));
            let ret1 = [legacy_sym];
            let g1 = [mason_sym];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SINGLE_MAIN, "detail::DynInt detail::floorDiv", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let session = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[retained_seg(op)]),
                mason_sym,
                &[],
                &[p1],
            )
            .unwrap();
            let row = row_main(
                fe,
                SINGLE_MAIN,
                "detail::DynInt detail::floorDiv",
                "floorDiv",
                RefRole::Redecl,
            );
            let ans = session.retained_namespace_lookup(row).unwrap();
            assert_eq!(ans.outcome, RetainedLookupOutcome::Same(detail_ns), "c{compat}");
            assert!(!ans.components[0].ambiguous);
            assert_eq!(ans.components[0].nominees, [detail_ns]);
        });
        let single_rewritten = SINGLE_MAIN.replace(
            "using namespace legacy;",
            "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
        );
        clang(&s1, compat, SINGLE_MAIN, None);
        clang(&s1, compat, &single_rewritten, None);

        // Control 2: two directive pairs where Pair 2 is unguarded (`guard: None`).
        let s2 = Sources::new(HDR, TWO_DIR_MAIN);
        s2.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let detail_sym = sym("detail");
            let mason_sym = sym("mason");
            let op = opening(fe, "lookup.h", "legacy");
            let udir_legacy = directive_main(fe, TWO_DIR_MAIN, "using namespace legacy;", "legacy");
            let udir_detail = directive_main(fe, TWO_DIR_MAIN, "using namespace detail;", "detail");
            let detail_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "detail")));
            let ret1 = [legacy_sym];
            let g1 = [mason_sym];
            let ret2 = [legacy_sym, detail_sym];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, TWO_DIR_MAIN, "using namespace detail;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2 = SplitDirectivePair {
                retained_directive: udir_detail,
                retained: &ret2,
                guard: None,
            };
            let sess_12 = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[retained_seg(op)]),
                mason_sym,
                &[],
                &[p1, p2],
            )
            .unwrap();
            let sess_21 = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[retained_seg(op)]),
                mason_sym,
                &[],
                &[p2, p1],
            )
            .unwrap();
            let row =
                row_main(fe, TWO_DIR_MAIN, "DynInt detail::floorDiv", "floorDiv", RefRole::Redecl);
            let ans_12 = sess_12.retained_namespace_lookup(row).unwrap();
            let ans_21 = sess_21.retained_namespace_lookup(row).unwrap();
            assert_eq!(ans_12, ans_21, "c{compat}");
            assert_eq!(ans_12.outcome, RetainedLookupOutcome::Same(detail_ns), "c{compat}");
        });
        let two_rewritten = TWO_DIR_MAIN
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
            )
            .replace("using namespace detail;", "using namespace ::legacy::detail;");
        clang(&s2, compat, TWO_DIR_MAIN, None);
        clang(&s2, compat, &two_rewritten, None);
    }
}

/// Different-entity twins:
/// 1) Wholly moved nested namespace resolved unambiguously to `NsRef::New`
///    (`::mason::relocated`) instead of `NsRef::Real(::legacy::relocated)`.
/// 2) Silent hijack to a completely different real namespace (`::alt::tag`)
///    when `::legacy::tag` moves wholly and an enclosing `using namespace alt;`
///    captures the unqualified qualifier inside a retained `namespace legacy`.
#[test]
#[allow(clippy::too_many_lines)]
fn different_entity_twins_and_clang_parity() {
    // Twin A: post-edit resolves to `NsRef::New` (`::mason::relocated`).
    const HDR_A: &str = "namespace legacy { namespace keep { struct K {}; } }\n";
    const MAIN_A: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace relocated { struct Item {}; } }\n\
        using namespace legacy;\n\
        using namespace keep;\n\
        relocated::Item *ptr;\n\
        int main() { return ptr != nullptr; }\n";

    // Twin B: post-edit silently resolves to a different real namespace `::alt::tag`.
    const HDR_B: &str = "namespace alt { namespace tag { struct V { static constexpr int id = 1; }; } }\n\
        namespace legacy { namespace keep { struct K {}; } }\n";
    const MAIN_B: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace tag { struct V { static constexpr int id = 2; }; } }\n\
        using namespace alt;\n\
        using namespace legacy;\n\
        using namespace keep;\n\
        namespace legacy { tag::V *captured; }\n\
        int main() { return ::legacy::captured != nullptr; }\n";

    for compat in ["19", "22"] {
        // Twin A
        let sa = Sources::new(HDR_A, MAIN_A);
        sa.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let keep_sym = sym("keep");
            let mason_sym = sym("mason");
            let op = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, MAIN_A, "using namespace legacy;", "legacy");
            let udir_keep = directive_main(fe, MAIN_A, "using namespace keep;", "keep");
            let reloc_old =
                NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "relocated")));
            let ret1 = [legacy_sym];
            let g1 = [mason_sym];
            let ret2 = [legacy_sym, keep_sym];
            let g2 = [mason_sym, keep_sym];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_A, "using namespace keep;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2 = SplitDirectivePair {
                retained_directive: udir_keep,
                retained: &ret2,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_A, "relocated::Item *ptr;", ""),
                    target: &g2,
                    id: GUARD_2,
                }),
            };
            let s12 = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                mason_sym,
                &[],
                &[p1, p2],
            )
            .unwrap();
            let s21 = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                mason_sym,
                &[],
                &[p2, p1],
            )
            .unwrap();
            let row = row_main(fe, MAIN_A, "relocated::Item *ptr;", "relocated", RefRole::Nns);
            let ans_12 = s12.retained_namespace_lookup(row).unwrap();
            let ans_21 = s21.retained_namespace_lookup(row).unwrap();
            assert_eq!(ans_12, ans_21, "c{compat}, Twin A order");
            let RetainedLookupOutcome::Different { expected, actual } = ans_12.outcome else {
                panic!("c{compat}, Twin A: expected Different, got {:?}", ans_12.outcome);
            };
            assert_eq!(expected, reloc_old);
            assert!(matches!(actual, NsRef::New(_)));
            assert_eq!(s12.projected_namespace(actual).unwrap().name, Some(sym("relocated")));
        });
        let edited_a = MAIN_A
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
            )
            .replace(
                "using namespace keep;",
                "using namespace ::legacy::keep;\n\
                 namespace mason { namespace keep {} }\n\
                 using namespace ::mason::keep;",
            )
            + "\nstatic_assert(__is_same(decltype(ptr), ::mason::relocated::Item*));\n";
        clang(&sa, compat, MAIN_A, None);
        clang(&sa, compat, &edited_a, None);

        // Twin B
        let sb = Sources::new(HDR_B, MAIN_B);
        sb.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let legacy_sym = sym("legacy");
            let keep_sym = sym("keep");
            let mason_sym = sym("mason");
            let ops = openings_in(fe, "main.cpp", "legacy");
            let moved_op = ops[0];
            let udir_legacy = directive_main(fe, MAIN_B, "using namespace legacy;", "legacy");
            let udir_keep = directive_main(fe, MAIN_B, "using namespace keep;", "keep");
            let legacy_tag = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "tag")));
            let alt_tag = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "tag")));
            let ret1 = [legacy_sym];
            let ret2 = [legacy_sym, keep_sym];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: None,
            };
            let p2 =
                SplitDirectivePair { retained_directive: udir_keep, retained: &ret2, guard: None };
            let session = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[moved_op], &[moved(moved_op)]),
                mason_sym,
                &[],
                &[p1, p2],
            )
            .unwrap();
            let row =
                row_main(fe, MAIN_B, "namespace legacy { tag::V *captured; }", "tag", RefRole::Nns);
            let ans = session.retained_namespace_lookup(row).unwrap();
            assert_eq!(
                ans.outcome,
                RetainedLookupOutcome::Different { expected: legacy_tag, actual: alt_tag },
                "c{compat}, Twin B"
            );
        });
        let orig_b = format!(
            "{MAIN_B}\nstatic_assert(__is_same(decltype(::legacy::captured), ::legacy::tag::V*));\n"
        );
        let edited_b = MAIN_B
            .replacen("namespace legacy { namespace tag", "namespace mason { namespace tag", 1)
            .replace("using namespace legacy;", "using namespace ::legacy;")
            .replace("using namespace keep;", "using namespace ::legacy::keep;")
            + "\nstatic_assert(__is_same(decltype(::legacy::captured), ::alt::tag::V*));\n";
        clang(&sb, compat, &orig_b, None);
        clang(&sb, compat, &edited_b, None);
    }
}

/// Transitive `[namespace.udir]` nomination, inline namespace, and namespace
/// alias twins in multi-pair sessions, verified against clang 19 & 22.
#[test]
#[allow(clippy::too_many_lines)]
fn transitive_nomination_inline_namespace_and_alias_twins() {
    // 1. Transitive `[namespace.udir]`: `tu -> mason::b -> mason::a` exposes `mason::a::target`.
    const HDR_TRANS: &str = "namespace legacy {\n\
        namespace a { namespace target { struct T {}; } }\n\
        namespace b { using namespace a; }\n\
      }\n";
    const MAIN_TRANS: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace a { struct M {}; } namespace b { using namespace a; } }\n\
        using namespace legacy::b;\n\
        using namespace legacy::a::target;\n\
        target::T *ptr;\n\
        int main() { return ptr != nullptr; }\n";

    // 2. Inline namespace: `::mason`'s inline child `::mason::v1` exposes `::mason::v1::detail`.
    const HDR_INLINE: &str = "namespace legacy {\n\
        inline namespace v1 { namespace detail { struct D {}; } }\n\
      }\n";
    const MAIN_INLINE: &str = "#include \"lookup.h\"\n\
        namespace legacy { inline namespace v1 { namespace detail { struct M {}; } } }\n\
        using namespace legacy;\n\
        using namespace detail;\n\
        detail::D *ptr;\n\
        int main() { return ptr != nullptr; }\n";

    // 3. Namespace alias: alias target `real_detail` becomes ambiguous under
    // multi-pair guards, retained `alias_d` stays `Same`, and moved
    // `moved_alias` resolves to `Different` (`::mason::real_detail`).
    const HDR_ALIAS: &str = "namespace legacy {\n\
        namespace real_detail { struct D {}; }\n\
        namespace alias_d = real_detail;\n\
      }\n";
    const MAIN_ALIAS: &str = "#include \"lookup.h\"\n\
        namespace legacy { namespace real_detail { struct M {}; } namespace moved_alias = real_detail; }\n\
        using namespace legacy;\n\
        using namespace real_detail;\n\
        namespace local_d = real_detail;\n\
        alias_d::D *via_kept_alias;\n\
        moved_alias::M *via_moved_alias;\n\
        int main() { return via_kept_alias != nullptr || via_moved_alias != nullptr; }\n";

    for compat in ["19", "22"] {
        // 1. Transitive `[namespace.udir]`
        let st = Sources::new(HDR_TRANS, MAIN_TRANS);
        st.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "main.cpp", "legacy");
            let udir_b = directive_main(fe, MAIN_TRANS, "using namespace legacy::b;", "b");
            let udir_target =
                directive_main(fe, MAIN_TRANS, "using namespace legacy::a::target;", "target");
            let target_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "target")));
            let ret1 = [sym("legacy"), sym("b")];
            let g1 = [sym("mason"), sym("b")];
            let ret2 = [sym("legacy"), sym("a"), sym("target")];
            let g2 = [sym("mason"), sym("a"), sym("target")];
            let p1 = SplitDirectivePair {
                retained_directive: udir_b,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_TRANS, "using namespace legacy::a::target;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2_guarded = SplitDirectivePair {
                retained_directive: udir_target,
                retained: &ret2,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_TRANS, "target::T *ptr;", ""),
                    target: &g2,
                    id: GUARD_2,
                }),
            };
            let p2_unguarded = SplitDirectivePair {
                retained_directive: udir_target,
                retained: &ret2,
                guard: None,
            };
            let row = row_main(fe, MAIN_TRANS, "target::T *ptr;", "target", RefRole::Nns);

            let guarded = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[p1, p2_guarded],
            )
            .unwrap();
            let ans = guarded.retained_namespace_lookup(row).unwrap();
            let RetainedLookupOutcome::Ambiguous(ref cands) = ans.outcome else {
                panic!("c{compat}, transitive: expected Ambiguous, got {:?}", ans.outcome);
            };
            assert_eq!(cands.len(), 2);
            assert_eq!(cands[0], target_ns);
            assert!(matches!(cands[1], NsRef::New(_)));

            let unguarded = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[p1, p2_unguarded],
            )
            .unwrap();
            assert_eq!(
                unguarded.retained_namespace_lookup(row).unwrap().outcome,
                RetainedLookupOutcome::Same(target_ns)
            );
        });
        let trans_base = MAIN_TRANS.replacen("namespace legacy {", "namespace mason {", 1).replace(
            "using namespace legacy::b;",
            "using namespace ::legacy::b;\n\
                 namespace mason { namespace b {} }\n\
                 using namespace ::mason::b;",
        );
        let trans_guarded = trans_base.replace(
            "using namespace legacy::a::target;",
            "using namespace ::legacy::a::target;\n\
             namespace mason { namespace a { namespace target {} } }\n\
             using namespace ::mason::a::target;",
        );
        let trans_unguarded = trans_base
            .replace("using namespace legacy::a::target;", "using namespace ::legacy::a::target;");
        clang(&st, compat, MAIN_TRANS, None);
        clang(&st, compat, &trans_unguarded, None);
        clang(&st, compat, &trans_guarded, Some("reference to 'target' is ambiguous"));

        // 2. Inline namespace
        let si = Sources::new(HDR_INLINE, MAIN_INLINE);
        si.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, MAIN_INLINE, "using namespace legacy;", "legacy");
            let udir_detail = directive_main(fe, MAIN_INLINE, "using namespace detail;", "detail");
            let detail_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "detail")));
            let ret1 = [sym("legacy")];
            let g1 = [sym("mason")];
            let ret2 = [sym("legacy"), sym("v1"), sym("detail")];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_INLINE, "using namespace detail;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2 = SplitDirectivePair {
                retained_directive: udir_detail,
                retained: &ret2,
                guard: None,
            };
            let session = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[p1, p2],
            )
            .unwrap();
            let row = row_main(fe, MAIN_INLINE, "detail::D *ptr;", "detail", RefRole::Nns);
            let ans = session.retained_namespace_lookup(row).unwrap();
            let RetainedLookupOutcome::Ambiguous(ref cands) = ans.outcome else {
                panic!("c{compat}, inline: expected Ambiguous, got {:?}", ans.outcome);
            };
            assert_eq!(cands.len(), 2);
            assert_eq!(cands[0], detail_ns);
            assert!(matches!(cands[1], NsRef::New(_)));
        });
        let inline_rewritten = MAIN_INLINE
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
            )
            .replace("using namespace detail;", "using namespace ::legacy::v1::detail;");
        clang(&si, compat, MAIN_INLINE, None);
        clang(&si, compat, &inline_rewritten, Some("reference to 'detail' is ambiguous"));

        // 3. Namespace alias
        let sa = Sources::new(HDR_ALIAS, MAIN_ALIAS);
        sa.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, MAIN_ALIAS, "using namespace legacy;", "legacy");
            let udir_rd =
                directive_main(fe, MAIN_ALIAS, "using namespace real_detail;", "real_detail");
            let rd_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "real_detail")));
            let ret1 = [sym("legacy")];
            let g1 = [sym("mason")];
            let ret2 = [sym("legacy"), sym("real_detail")];
            let g2 = [sym("mason"), sym("real_detail")];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_ALIAS, "using namespace real_detail;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2 = SplitDirectivePair {
                retained_directive: udir_rd,
                retained: &ret2,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, MAIN_ALIAS, "namespace local_d = real_detail;", ""),
                    target: &g2,
                    id: GUARD_2,
                }),
            };
            let session = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[p1, p2],
            )
            .unwrap();
            let local_alias_row = row_main(
                fe,
                MAIN_ALIAS,
                "namespace local_d = real_detail;",
                "real_detail",
                RefRole::NamespaceAlias,
            );
            let kept_alias_row =
                row_main(fe, MAIN_ALIAS, "alias_d::D *via_kept_alias;", "alias_d", RefRole::Nns);
            let moved_alias_row = row_main(
                fe,
                MAIN_ALIAS,
                "moved_alias::M *via_moved_alias;",
                "moved_alias",
                RefRole::Nns,
            );

            let local_ans = session.retained_namespace_lookup(local_alias_row).unwrap();
            let RetainedLookupOutcome::Ambiguous(ref cands) = local_ans.outcome else {
                panic!("c{compat}, alias_target: expected Ambiguous, got {:?}", local_ans.outcome);
            };
            assert_eq!(cands.len(), 2, "c{compat}, alias_target");
            assert_eq!(cands[0], rd_ns, "c{compat}, alias_target");
            assert!(matches!(cands[1], NsRef::New(_)), "c{compat}, alias_target");

            let kept_ans = session.retained_namespace_lookup(kept_alias_row).unwrap();
            assert_eq!(
                kept_ans.outcome,
                RetainedLookupOutcome::Same(rd_ns),
                "c{compat}, kept alias"
            );

            let moved_ans = session.retained_namespace_lookup(moved_alias_row).unwrap();
            let RetainedLookupOutcome::Different { expected, actual } = moved_ans.outcome else {
                panic!("c{compat}, moved_alias: expected Different, got {:?}", moved_ans.outcome);
            };
            assert_eq!(expected, rd_ns, "c{compat}, moved alias expected");
            assert!(matches!(actual, NsRef::New(_)), "c{compat}, moved alias actual");
        });
        let alias_rewritten = MAIN_ALIAS
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
            )
            .replace(
                "using namespace real_detail;",
                "using namespace ::legacy::real_detail;\n\
                 namespace mason { namespace real_detail {} }\n\
                 using namespace ::mason::real_detail;",
            );
        clang(&sa, compat, MAIN_ALIAS, None);
        clang(&sa, compat, &alias_rewritten, Some("reference to 'real_detail' is ambiguous"));
        let alias_fixed = alias_rewritten.replace(
            "namespace local_d = real_detail;",
            "namespace local_d = ::legacy::real_detail;",
        ) + "\nstatic_assert(__is_same(decltype(via_kept_alias), ::legacy::real_detail::D*));\n\
             static_assert(__is_same(decltype(via_moved_alias), ::mason::real_detail::M*));\n";
        clang(&sa, compat, &alias_fixed, None);
    }
}

/// Missing-evidence fail-closed twin: out-of-range row, non-split session,
/// dependent unresolved qualifier, and macro-written qualifier all refuse
/// (never certify `Same`).
#[test]
#[allow(clippy::too_many_lines)]
fn missing_evidence_fails_closed() {
    const HDR: &str = "namespace legacy { namespace detail { struct X {}; } }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        #define DET detail\n\
        using namespace legacy;\n\
        using namespace detail;\n\
        DET::X *from_macro;\n\
        template<class T> void dep(typename T::detail::X *p) { (void)p; }\n\
        int main() { return from_macro != nullptr; }\n";

    for compat in ["19", "22"] {
        Sources::new(HDR, SRC).check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "lookup.h", "legacy");
            let udir_legacy = directive_main(fe, SRC, "using namespace legacy;", "legacy");
            let udir_detail = directive_main(fe, SRC, "using namespace detail;", "detail");
            let ret1 = [sym("legacy")];
            let g1 = [sym("mason")];
            let ret2 = [sym("legacy"), sym("detail")];
            let g2 = [sym("mason"), sym("detail")];
            let p1 = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret1,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "using namespace detail;", ""),
                    target: &g1,
                    id: GUARD_1,
                }),
            };
            let p2 = SplitDirectivePair {
                retained_directive: udir_detail,
                retained: &ret2,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "DET::X *from_macro;", ""),
                    target: &g2,
                    id: GUARD_2,
                }),
            };
            let session = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[retained_seg(op)]),
                sym("mason"),
                &[],
                &[p1, p2],
            )
            .unwrap();

            // 1. Non-split session -> NoEvidence.
            let plain =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let any_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| (r.role == RefRole::Type).then_some(id))
                .unwrap();
            assert_eq!(
                plain.retained_namespace_lookup(any_row),
                Err(RequalReason::NoEvidence),
                "c{compat}, non-split"
            );

            // 2. Macro-written qualifier `DET::X` -> fails closed.
            let macro_x = row_main(fe, SRC, "DET::X *from_macro;", "X", RefRole::Type);
            assert!(
                session.retained_namespace_lookup(macro_x).is_err(),
                "c{compat}, macro qualifier must fail closed"
            );

            // 3. Dependent/unresolved qualifier `typename T::detail` -> fails closed.
            let dep_type_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| (r.entity.is_none() && r.role == RefRole::Type).then_some(id))
                .unwrap();
            assert_eq!(
                session.retained_namespace_lookup(dep_type_row),
                Err(RequalReason::NotNamespaceMember),
                "c{compat}, dependent type row"
            );
            let dep_nns_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| (r.entity.is_none() && r.role == RefRole::Nns).then_some(id))
                .unwrap();
            assert_eq!(
                session.retained_namespace_lookup(dep_nns_row),
                Err(RequalReason::DependentName),
                "c{compat}, dependent nns row"
            );

            // 4. Unresolved-opening independence fails closed on a plain (non-pair) split session.
            let plain_split = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                &[retained_seg(op)],
                sym("mason"),
                &[],
            )
            .unwrap();
            assert_eq!(
                plain_split.split_directive_pair_independence(&[], &[]),
                SplitOpeningIndependence::Unknown,
                "c{compat}, plain split independence"
            );
        });
    }
}

/// Strict multi-pair validation refusals by name:
/// - Empty `pairs`
/// - Duplicate directive
/// - Duplicate guard identifier
/// - Different openings (different files, different `#include` openings of the
///   same header, different lexical namespace openings, guard in another file)
/// - Overlapping nominees (same nominee via two directives, alias to same
///   nominee, inline namespace overlap, guard duplicating an `added` target)
#[test]
#[allow(clippy::too_many_lines)]
fn multi_pair_validation_refuses_conflicts_by_name() {
    use RequalReason as R;
    use SplitDirectivePairConflict as C;

    const HDR: &str = "namespace legacy {\n\
        inline namespace v1 { namespace inl_sub {} }\n\
        namespace detail { struct D {}; }\n\
        namespace other { struct O {}; }\n\
        namespace alias_d = detail;\n\
      }\n\
      using namespace legacy;\n\
      using namespace legacy::other;\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        #include \"inc.h\"\n\
        #include \"inc.h\"\n\
        using namespace legacy;\n\
        /*tu*/ using namespace detail;\n\
        using namespace legacy::detail;\n\
        using namespace legacy::alias_d;\n\
        using namespace legacy::v1;\n\
        /*tu*/ using namespace other;\n\
        namespace box { using namespace detail; }\n\
        namespace box { using namespace other; }\n\
        int marker;\n";

    for compat in ["19", "22"] {
        let sources = Sources::new(HDR, SRC);
        std::fs::write(sources.0.join("inc.h"), "using namespace legacy::other;\n").unwrap();
        sources.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let pp = fe.pp.record().unwrap();
            let op = opening(fe, "lookup.h", "legacy");
            let mason = sym("mason");
            let legacy_sym = sym("legacy");
            let detail_sym = sym("detail");
            let other_sym = sym("other");
            let v1_sym = sym("v1");

            let udir_main_legacy = directive_main(fe, SRC, "using namespace legacy;", "legacy");
            let udir_main_detail =
                directive_main(fe, SRC, "/*tu*/ using namespace detail;", "detail");
            let udir_main_qual_detail =
                directive_main(fe, SRC, "using namespace legacy::detail;", "detail");
            let udir_main_alias_d =
                directive_main(fe, SRC, "using namespace legacy::alias_d;", "alias_d");
            let udir_main_v1 = directive_main(fe, SRC, "using namespace legacy::v1;", "v1");
            let udir_main_other = directive_main(fe, SRC, "/*tu*/ using namespace other;", "other");
            let udir_box_detail =
                directive_main(fe, SRC, "namespace box { using namespace detail; }", "detail");
            let udir_box_other =
                directive_main(fe, SRC, "namespace box { using namespace other; }", "other");

            let udir_in_file = |file: &str| -> Vec<DeclId> {
                fe.ast
                    .written_refs
                    .iter()
                    .filter_map(|(_, r)| {
                        if r.role != RefRole::UsingDirective {
                            return None;
                        }
                        let (fid, _) = fe.sm.offset_of(r.range.lo)?;
                        Path::new(fe.sm.file_name(fid))
                            .file_name()
                            .is_some_and(|f| f == file)
                            .then(|| r.enclosing.unwrap())
                    })
                    .collect()
            };
            let [udir_hdr_legacy, udir_hdr_other] = udir_in_file("lookup.h").try_into().unwrap();
            let [udir_inc_1, udir_inc_2] = udir_in_file("inc.h").try_into().unwrap();

            let ret_legacy = [legacy_sym];
            let ret_detail = [legacy_sym, detail_sym];
            let ret_other = [legacy_sym, other_sym];
            let ret_v1 = [legacy_sym, v1_sym];
            let g_mason = [mason];
            let g_detail = [mason, detail_sym];
            let g_other = [mason, other_sym];
            let marker_loc = loc_main(fe, SRC, "int marker;", "");

            let build = |added: &[AddedUsingDirective<'_>], pairs: &[SplitDirectivePair<'_>]| {
                RequalSession::with_split_directive_pairs(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[op], &[retained_seg(op)]),
                    mason,
                    added,
                    pairs,
                )
            };

            // 1. Empty slice -> Empty (both RequalSession and NamespaceLookupAt).
            let err = build(&[], &[]).unwrap_err();
            assert_eq!(err.reason, R::DirectivePairs(C::Empty), "c{compat}, empty");
            let raw_err = NamespaceLookupAt::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                &[SplitSegment { opening: op, start: None, end: None, side: SplitSide::Retained }],
                mason,
                &[],
                &[],
            )
            .unwrap_err();
            assert_eq!(
                raw_err,
                NsViewError::InvalidDirectivePairs(C::Empty),
                "c{compat}, raw empty"
            );

            // 2. Duplicate directive -> DuplicateDirective.
            let p_detail = SplitDirectivePair {
                retained_directive: udir_main_detail,
                retained: &ret_detail,
                guard: None,
            };
            let err = build(&[], &[p_detail, p_detail]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::DuplicateDirective(udir_main_detail)),
                "c{compat}, duplicate directive"
            );

            // 3. Duplicate guard ID -> DuplicateGuardId (order-independent).
            let p_g1 = SplitDirectivePair {
                retained_directive: udir_main_legacy,
                retained: &ret_legacy,
                guard: Some(SplitGuardedImport { at: marker_loc, target: &g_mason, id: GUARD_1 }),
            };
            let p_g2_dup = SplitDirectivePair {
                retained_directive: udir_main_detail,
                retained: &ret_detail,
                guard: Some(SplitGuardedImport { at: marker_loc, target: &g_detail, id: GUARD_1 }),
            };
            let err_12 = build(&[], &[p_g1, p_g2_dup]).unwrap_err();
            let err_21 = build(&[], &[p_g2_dup, p_g1]).unwrap_err();
            assert_eq!(err_12.reason, err_21.reason, "c{compat}, dup guard id order");
            assert_eq!(
                err_12.reason,
                R::DirectivePairs(C::DuplicateGuardId(udir_main_detail)),
                "c{compat}, dup guard id"
            );

            // 4a. Different files (`lookup.h` vs `main.cpp`) -> DifferentOpening.
            let p_hdr = SplitDirectivePair {
                retained_directive: udir_hdr_legacy,
                retained: &ret_legacy,
                guard: None,
            };
            let err_12 = build(&[], &[p_hdr, p_detail]).unwrap_err();
            let err_21 = build(&[], &[p_detail, p_hdr]).unwrap_err();
            assert_eq!(err_12.reason, err_21.reason, "c{compat}, diff file order");
            assert_eq!(
                err_12.reason,
                R::DirectivePairs(C::DifferentOpening(udir_main_detail)),
                "c{compat}, diff file"
            );

            // 4b. Different `#include` openings of the SAME header (`inc.h` #1 vs #2) -> DifferentOpening.
            let p_inc1 = SplitDirectivePair {
                retained_directive: udir_inc_1,
                retained: &ret_other,
                guard: None,
            };
            let p_inc2 = SplitDirectivePair {
                retained_directive: udir_inc_2,
                retained: &ret_other,
                guard: None,
            };
            let err = build(&[], &[p_inc1, p_inc2]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::DifferentOpening(udir_inc_2)),
                "c{compat}, diff include opening"
            );

            // 4c. Different lexical scopes (TU vs `namespace box`) -> DifferentOpening.
            let p_box_detail = SplitDirectivePair {
                retained_directive: udir_box_detail,
                retained: &ret_detail,
                guard: None,
            };
            let p_main_other = SplitDirectivePair {
                retained_directive: udir_main_other,
                retained: &ret_other,
                guard: None,
            };
            let err = build(&[], &[p_main_other, p_box_detail]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::DifferentOpening(udir_box_detail)),
                "c{compat}, tu vs namespace"
            );

            // 4d. Different physical lexical openings of the SAME namespace `box` -> DifferentOpening.
            let p_box_other = SplitDirectivePair {
                retained_directive: udir_box_other,
                retained: &ret_other,
                guard: None,
            };
            let err = build(&[], &[p_box_detail, p_box_other]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::DifferentOpening(udir_box_other)),
                "c{compat}, two box openings"
            );

            // 4e. Guard located in a different file (`main.cpp`) than multi-pair directives (`lookup.h`) -> DifferentOpening.
            let p_hdr_guard_main = SplitDirectivePair {
                retained_directive: udir_hdr_legacy,
                retained: &ret_legacy,
                guard: Some(SplitGuardedImport { at: marker_loc, target: &g_mason, id: GUARD_1 }),
            };
            let p_hdr_other = SplitDirectivePair {
                retained_directive: udir_hdr_other,
                retained: &ret_other,
                guard: None,
            };
            let err = build(&[], &[p_hdr_guard_main, p_hdr_other]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::DifferentOpening(udir_hdr_legacy)),
                "c{compat}, guard in other file"
            );

            // 5a. Overlapping nominee: two directives targeting `legacy::detail`.
            let p_qual_detail = SplitDirectivePair {
                retained_directive: udir_main_qual_detail,
                retained: &ret_detail,
                guard: None,
            };
            let err_12 = build(&[], &[p_detail, p_qual_detail]).unwrap_err();
            let err_21 = build(&[], &[p_qual_detail, p_detail]).unwrap_err();
            assert_eq!(err_12.reason, err_21.reason, "c{compat}, overlap same nominee order");
            assert_eq!(
                err_12.reason,
                R::DirectivePairs(C::OverlappingNominee(udir_main_qual_detail)),
                "c{compat}, overlap same nominee"
            );

            // 5b. Overlapping nominee: alias directive targeting `legacy::detail`.
            let p_alias_d = SplitDirectivePair {
                retained_directive: udir_main_alias_d,
                retained: &ret_detail,
                guard: None,
            };
            let err = build(&[], &[p_detail, p_alias_d]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::OverlappingNominee(udir_main_alias_d)),
                "c{compat}, overlap via alias"
            );

            // 5c. Overlapping nominee: root `legacy` + inline child `legacy::v1`.
            let p_legacy = SplitDirectivePair {
                retained_directive: udir_main_legacy,
                retained: &ret_legacy,
                guard: None,
            };
            let pair_inline_v1 = SplitDirectivePair {
                retained_directive: udir_main_v1,
                retained: &ret_v1,
                guard: None,
            };
            let err_12 = build(&[], &[p_legacy, pair_inline_v1]).unwrap_err();
            let err_21 = build(&[], &[pair_inline_v1, p_legacy]).unwrap_err();
            assert_eq!(err_12.reason, err_21.reason, "c{compat}, inline overlap order");
            assert_eq!(
                err_12.reason,
                R::DirectivePairs(C::OverlappingNominee(udir_main_v1)),
                "c{compat}, inline overlap"
            );

            // 5d. Overlapping nominee: pair guard duplicates an ordinary `added` target.
            let p_other_guard = SplitDirectivePair {
                retained_directive: udir_main_other,
                retained: &ret_other,
                guard: Some(SplitGuardedImport { at: marker_loc, target: &g_other, id: GUARD_2 }),
            };
            let dup_added = [AddedUsingDirective {
                at: marker_loc,
                written: &g_mason,
                rooted: true,
                target: &g_mason,
                at_boundary: None,
            }];
            let err = build(&dup_added, &[p_g1, p_other_guard]).unwrap_err();
            assert_eq!(
                err.reason,
                R::DirectivePairs(C::OverlappingNominee(udir_main_legacy)),
                "c{compat}, guard overlaps added"
            );

            // Direct `NamespaceLookupAt::with_split_directive_pairs` enforces overlapping nominee too.
            let raw_overlap = NamespaceLookupAt::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                &[SplitSegment { opening: op, start: None, end: None, side: SplitSide::Retained }],
                mason,
                &[SplitUsingDirective {
                    at: marker_loc,
                    opening: fe.ast.tu,
                    written: &g_mason,
                    rooted: true,
                    target: &g_mason,
                    at_boundary: None,
                }],
                &[p_g1, p_other_guard],
            )
            .unwrap_err();
            assert_eq!(
                raw_overlap,
                NsViewError::InvalidDirectivePairs(C::OverlappingNominee(udir_main_legacy)),
                "c{compat}, raw guard overlaps added"
            );
        });
    }
}

/// Multi-pair `split_nominee_emptiness`, `split_directive_pair_independence`,
/// and `with_split_directive_pairs_options` account for ALL pairs (never
/// silently consulting only Pair 1), and 3-pair sibling permutations are
/// completely order-independent.
#[test]
#[allow(clippy::too_many_lines)]
fn multi_pair_emptiness_independence_options_and_sibling_permutations() {
    const HDR: &str = "namespace legacy {\n\
        namespace alpha { struct A {}; }\n\
        namespace beta { struct B {}; }\n\
        namespace gamma { struct G {}; }\n\
        namespace unrelated { int u; }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        #ifndef LOG\n\
        #define LOG(x) TAG_##x\n\
        #endif\n\
        namespace legacy { struct Moved {}; }\n\
        namespace legacy { namespace beta { int late_beta; } }\n\
        namespace legacy { namespace unrelated { int extra_u; } }\n\
        using namespace legacy;\n\
        using namespace alpha;\n\
        using namespace beta;\n\
        using namespace gamma;\n\
        int LOG(OK);\n\
        alpha::A *pa;\n\
        beta::B *pb;\n\
        gamma::G *pg;\n\
        namespace legacy { namespace gamma { int late_gamma; } }\n\
        int main() { return pa != nullptr || pb != nullptr || pg != nullptr; }\n";

    for compat in ["19", "22"] {
        Sources::new(HDR, SRC).check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let pp = fe.pp.record().unwrap();
            let mason = sym("mason");
            let legacy_sym = sym("legacy");
            let alpha_sym = sym("alpha");
            let beta_sym = sym("beta");
            let gamma_sym = sym("gamma");

            let legacy_ops = openings_in(fe, "main.cpp", "legacy");
            let moved_op = legacy_ops[0];
            let beta_root_op = legacy_ops[1];
            let unrelated_root_op = legacy_ops[2];
            let gamma_late_root_op = legacy_ops[3];

            let udir_alpha = directive_main(fe, SRC, "using namespace alpha;", "alpha");
            let udir_beta = directive_main(fe, SRC, "using namespace beta;", "beta");
            let udir_gamma = directive_main(fe, SRC, "using namespace gamma;", "gamma");
            let alpha_primary = fe.ast.primary_context(opening(fe, "lookup.h", "alpha"));
            let beta_primary = fe.ast.primary_context(opening(fe, "lookup.h", "beta"));
            let gamma_primary = fe.ast.primary_context(opening(fe, "lookup.h", "gamma"));

            let ret_a = [legacy_sym, alpha_sym];
            let ret_b = [legacy_sym, beta_sym];
            let ret_g = [legacy_sym, gamma_sym];
            let g_mason = [mason];
            let g_a = [mason, alpha_sym];
            let g_b = [mason, beta_sym];

            let added = [AddedUsingDirective {
                at: loc_main(fe, SRC, "using namespace alpha;", ""),
                written: &g_mason,
                rooted: true,
                target: &g_mason,
                at_boundary: None,
            }];

            // Guard 1 is before `int LOG(OK);`, Guard 2 is after `int LOG(OK);` so ONLY Pair 2
            // triggers the A7 paste-product receipt!
            let p_a = SplitDirectivePair {
                retained_directive: udir_alpha,
                retained: &ret_a,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "using namespace beta;", ""),
                    target: &g_a,
                    id: GUARD_1,
                }),
            };
            let p_b = SplitDirectivePair {
                retained_directive: udir_beta,
                retained: &ret_b,
                guard: Some(SplitGuardedImport {
                    at: loc_main(fe, SRC, "alpha::A *pa;", ""),
                    target: &g_b,
                    id: GUARD_2,
                }),
            };
            let p_g = SplitDirectivePair {
                retained_directive: udir_gamma,
                retained: &ret_g,
                guard: None,
            };

            // Default options refuse because Pair 2's guard sees A5/A7 paste `LOG(OK)`.
            assert!(
                RequalSession::with_split_directive_pairs(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[moved_op], &[moved(moved_op)]),
                    mason,
                    &added,
                    &[p_a, p_b, p_g],
                )
                .is_err(),
                "c{compat}, default options must refuse Pair 2 paste"
            );

            let opts = PlacementOptions::with_a5_allowlist(["LOG"]).with_a7_allowlist(["TAG_OK"]);

            // Check ALL 6 permutations of `[p_a, p_b, p_g]` produce identical answers!
            let perms = [
                [p_a, p_b, p_g],
                [p_a, p_g, p_b],
                [p_b, p_a, p_g],
                [p_b, p_g, p_a],
                [p_g, p_a, p_b],
                [p_g, p_b, p_a],
            ];
            let alpha_row = row_main(fe, SRC, "alpha::A *pa;", "alpha", RefRole::Nns);
            let beta_row = row_main(fe, SRC, "beta::B *pb;", "beta", RefRole::Nns);
            let gamma_row = row_main(fe, SRC, "gamma::G *pg;", "gamma", RefRole::Nns);

            let mut baseline = None;
            for (idx, perm) in perms.iter().enumerate() {
                let session = RequalSession::with_split_directive_pairs_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[moved_op], &[moved(moved_op)]),
                    mason,
                    &added,
                    perm,
                    &opts,
                )
                .unwrap_or_else(|e| panic!("c{compat}, perm {idx}: {e:?}"));

                // A7 receipt from Pair 2's guard is preserved on the session.
                assert!(
                    session
                        .directive_placement_assumptions()
                        .contains(PlacementAssumptions::A7_PASTE_PRODUCTS),
                    "c{compat}, perm {idx}"
                );
                assert_eq!(
                    session.directive_assumed_paste_products(),
                    &AssumedPasteProducts::Known(["TAG_OK".to_owned()].into()),
                    "c{compat}, perm {idx}"
                );

                // Emptiness accounts for ALL pairs (Pair 1 guarded, Pair 2 guarded, Pair 3 unguarded).
                assert_eq!(
                    session.split_nominee_emptiness(alpha_primary),
                    Ok(SplitNomineeEmptiness::AddedDirective(SplitDirectiveId::Guarded(GUARD_1))),
                    "c{compat}, perm {idx}, alpha emptiness"
                );
                assert_eq!(
                    session.split_nominee_emptiness(beta_primary),
                    Ok(SplitNomineeEmptiness::AddedDirective(SplitDirectiveId::Guarded(GUARD_2))),
                    "c{compat}, perm {idx}, beta emptiness"
                );
                assert_eq!(
                    session.split_nominee_emptiness(gamma_primary),
                    Ok(SplitNomineeEmptiness::Empty),
                    "c{compat}, perm {idx}, gamma emptiness"
                );

                // Independence accounts for ALL pairs:
                // - `beta_root_op` touches ONLY Pair 2 (`beta`), NOT Pair 1 (`alpha`) -> Affected!
                // - `gamma_late_root_op` is a late opening touching ONLY unguarded Pair 3 (`gamma`)
                //   for moved-nominee emptiness -> Affected!
                // - `unrelated_root_op` touches NONE of the pairs -> Independent!
                assert_eq!(
                    session.split_directive_pair_independence(&[beta_root_op], &[alpha_row]),
                    SplitOpeningIndependence::Affected(vec![beta_root_op]),
                    "c{compat}, perm {idx}, pair 2 affected"
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[gamma_late_root_op], &[alpha_row]),
                    SplitOpeningIndependence::Affected(vec![gamma_late_root_op]),
                    "c{compat}, perm {idx}, late pair 3 affected"
                );
                assert_eq!(
                    session.split_directive_pair_independence(
                        &[unrelated_root_op],
                        &[alpha_row, beta_row],
                    ),
                    SplitOpeningIndependence::Independent,
                    "c{compat}, perm {idx}, unrelated independent"
                );

                // Lookup outcomes across all 3 qualifiers.
                let ra = session.retained_namespace_lookup(alpha_row).unwrap();
                let rb = session.retained_namespace_lookup(beta_row).unwrap();
                let rg = session.retained_namespace_lookup(gamma_row).unwrap();
                assert!(matches!(ra.outcome, RetainedLookupOutcome::Ambiguous(_)));
                assert!(matches!(rb.outcome, RetainedLookupOutcome::Ambiguous(_)));
                assert_eq!(rg.outcome, RetainedLookupOutcome::Same(NsRef::Real(gamma_primary)));

                let snapshot = (ra, rb, rg);
                if let Some(ref expected) = baseline {
                    assert_eq!(&snapshot, expected, "c{compat}, perm {idx} differs from perm 0");
                } else {
                    baseline = Some(snapshot);
                }
            }
        });
    }
}

/// Also verify `with_split_directive_pairs` works with 3 pairs including root
/// (`legacy`) + two siblings (`alpha`, `beta`) at the SAME guard location,
/// across all permutations, with deterministic `SplitDirectiveId` tie-breaking.
#[test]
fn same_location_guards_are_order_independent() {
    const HDR: &str = "namespace legacy {\n\
        namespace alpha { struct A {}; }\n\
        namespace beta { struct B {}; }\n\
      }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        using namespace legacy;\n\
        using namespace alpha;\n\
        using namespace beta;\n\
        alpha::A *pa;\n\
        beta::B *pb;\n\
        int main() { return pa != nullptr || pb != nullptr; }\n";

    for compat in ["19", "22"] {
        Sources::new(HDR, SRC).check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let pp = fe.pp.record().unwrap();
            let op = opening(fe, "lookup.h", "legacy");
            let mason = sym("mason");
            let legacy_sym = sym("legacy");
            let alpha_sym = sym("alpha");
            let beta_sym = sym("beta");

            let udir_legacy = directive_main(fe, SRC, "using namespace legacy;", "legacy");
            let udir_alpha = directive_main(fe, SRC, "using namespace alpha;", "alpha");
            let udir_beta = directive_main(fe, SRC, "using namespace beta;", "beta");
            let at = loc_main(fe, SRC, "alpha::A *pa;", "");

            let ret_l = [legacy_sym];
            let ret_a = [legacy_sym, alpha_sym];
            let ret_b = [legacy_sym, beta_sym];
            let g_l = [mason];
            let g_a = [mason, alpha_sym];
            let g_b = [mason, beta_sym];

            let p_l = SplitDirectivePair {
                retained_directive: udir_legacy,
                retained: &ret_l,
                guard: Some(SplitGuardedImport { at, target: &g_l, id: GUARD_1 }),
            };
            let p_a = SplitDirectivePair {
                retained_directive: udir_alpha,
                retained: &ret_a,
                guard: Some(SplitGuardedImport { at, target: &g_a, id: GUARD_2 }),
            };
            let p_b = SplitDirectivePair {
                retained_directive: udir_beta,
                retained: &ret_b,
                guard: Some(SplitGuardedImport { at, target: &g_b, id: GUARD_3 }),
            };

            let alpha_row = row_main(fe, SRC, "alpha::A *pa;", "alpha", RefRole::Nns);
            let beta_row = row_main(fe, SRC, "beta::B *pb;", "beta", RefRole::Nns);

            let forward = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op], &[retained_seg(op)]),
                mason,
                &[],
                &[p_l, p_a, p_b],
            )
            .unwrap();
            let reversed = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op], &[retained_seg(op)]),
                mason,
                &[],
                &[p_b, p_a, p_l],
            )
            .unwrap();

            let fa = forward.retained_namespace_lookup(alpha_row).unwrap();
            let ra = reversed.retained_namespace_lookup(alpha_row).unwrap();
            let fb = forward.retained_namespace_lookup(beta_row).unwrap();
            let rb = reversed.retained_namespace_lookup(beta_row).unwrap();
            assert_eq!(fa, ra, "c{compat}, same-loc alpha");
            assert_eq!(fb, rb, "c{compat}, same-loc beta");
            assert!(matches!(fa.outcome, RetainedLookupOutcome::Ambiguous(_)));
            assert!(matches!(fb.outcome, RetainedLookupOutcome::Ambiguous(_)));
        });
    }
}

/// Single-pair regression: a header using-directive paired with a main-file
/// guard preserves the single-pair contract unchanged (succeeds, replays `X`
/// as `Same(legacy::detail)`, and proves independence).
#[test]
fn single_pair_header_directive_with_main_file_guard_preserves_single_pair_contract() {
    const HDR: &str = "namespace legacy { namespace detail { struct X {}; } }\n\
        using namespace legacy::detail;\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { struct M {}; }\n\
        X *p;\n\
        int main() { return p != nullptr; }\n";

    for compat in ["19", "22"] {
        Sources::new(HDR, SRC).check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "main.cpp", "legacy");
            let detail_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "lookup.h", "detail")));
            let hdr_udir = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(_, r)| {
                    (r.role == RefRole::UsingDirective).then(|| r.enclosing.unwrap())
                })
                .unwrap();
            let ret = [sym("legacy"), sym("detail")];
            let guard_target = [sym("mason"), sym("detail")];
            let session = RequalSession::with_split_directive_pair(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                SplitDirectivePair {
                    retained_directive: hdr_udir,
                    retained: &ret,
                    guard: Some(SplitGuardedImport {
                        at: loc_main(fe, SRC, "X *p;", ""),
                        target: &guard_target,
                        id: 9,
                    }),
                },
            )
            .unwrap_or_else(|e| panic!("c{compat}: single-pair cross-file guard refused: {e:?}"));

            let x_row = row_main(fe, SRC, "X *p;", "X", RefRole::Type);
            let ans = session.retained_namespace_lookup(x_row).unwrap();
            assert_eq!(ans.outcome, RetainedLookupOutcome::Same(detail_ns), "c{compat}");
            assert_eq!(ans.components.len(), 1, "c{compat}");
            assert!(!ans.components[0].ambiguous, "c{compat}");
            assert_eq!(ans.components[0].nominees, [detail_ns], "c{compat}");
            assert_eq!(
                session.split_directive_pair_independence(&[], &[]),
                SplitOpeningIndependence::Independent,
                "c{compat}"
            );
        });
    }
}

/// Single-pair regression: an unguarded block-scope using-directive succeeds
/// at session construction and fails closed on retained lookup (`NoEvidence`)
/// and independence (`Unknown`), matching single-pair behavior unchanged.
#[test]
fn single_pair_block_scope_unguarded_directive_preserves_single_pair_contract() {
    const HDR: &str = "namespace legacy { namespace detail { struct X {}; } }\n";
    const SRC: &str = "#include \"lookup.h\"\n\
        namespace legacy { struct M {}; }\n\
        int main() { using namespace legacy::detail; X *p = nullptr; return p != nullptr; }\n";

    for compat in ["19", "22"] {
        Sources::new(HDR, SRC).check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let op = opening(fe, "main.cpp", "legacy");
            let block_udir = directive_main(fe, SRC, "using namespace legacy::detail;", "detail");
            let ret = [sym("legacy"), sym("detail")];
            let session = RequalSession::with_split_directive_pair(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                SplitDirectivePair { retained_directive: block_udir, retained: &ret, guard: None },
            )
            .unwrap_or_else(|e| panic!("c{compat}: single-pair block directive refused: {e:?}"));

            let x_row = row_main(fe, SRC, "X *p = nullptr;", "X", RefRole::Type);
            assert_eq!(
                session.retained_namespace_lookup(x_row),
                Err(RequalReason::NoEvidence),
                "c{compat}"
            );
            assert_eq!(
                session.split_directive_pair_independence(&[], &[]),
                SplitOpeningIndependence::Unknown,
                "c{compat}"
            );
        });
    }
}

/// Non-ambiguous cross-namespace overload sets (`[namespace.udir]/6`,
/// `[over.match]`):
/// 1) Preserved overload set (`legacy::f(int)` + `mason::f(long)`) reports
///    `Same` with `ambiguous == false` (never `Ambiguous`).
/// 2) Dropping `mason::f(long)` (`guard: None`) reports `DifferentOverloadSet`
///    (never `Same`, never `Ambiguous`).
/// 3) Adding `mason::sub::f(short)` via a hoisted second guard reports
///    `DifferentOverloadSet` (never `Same`, never `Ambiguous`), matching
///    clang 19 & 22 execution parity.
#[test]
#[allow(clippy::too_many_lines)]
fn cross_namespace_overload_set_preserved_dropped_and_added() {
    const HDR_BASE: &str = "namespace legacy { inline int f(int) { return 0; } }\n";
    const SRC_BASE: &str = "#include \"lookup.h\"\n\
        namespace legacy { inline int f(long) { return 1; } }\n\
        using namespace legacy;\n\
        int x = f(1);\n\
        int main() { return x; }\n";

    const HDR_ADDED: &str = "namespace legacy {\n\
        inline int f(int) { return 0; }\n\
        namespace sub { inline int g() { return 0; } }\n\
      }\n";
    const SRC_ADDED: &str = "#include \"lookup.h\"\n\
        namespace legacy {\n\
          inline int f(long) { return 1; }\n\
          namespace sub { inline int f(short) { return 2; } }\n\
        }\n\
        using namespace legacy;\n\
        int x = f(short(1));\n\
        using namespace sub;\n\
        int main() { return x; }\n";

    for compat in ["19", "22"] {
        // 1. Preserved cross-namespace overload set & 2. Dropped overload control.
        let s_base = Sources::new(HDR_BASE, SRC_BASE);
        s_base.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let pp = fe.pp.record().unwrap();
            let op = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, SRC_BASE, "using namespace legacy;", "legacy");
            let legacy_ns = NsRef::Real(fe.ast.primary_context(op));
            let ret = [sym("legacy")];
            let guard_target = [sym("mason")];
            let f_row = row_main(fe, SRC_BASE, "int x = f(1);", "f", RefRole::Expr);

            // Preserved: both `legacy::f(int)` and `mason::f(long)` remain in the overload set.
            let preserved = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[SplitDirectivePair {
                    retained_directive: udir_legacy,
                    retained: &ret,
                    guard: Some(SplitGuardedImport {
                        at: loc_main(fe, SRC_BASE, "int x = f(1);", ""),
                        target: &guard_target,
                        id: 5,
                    }),
                }],
            )
            .unwrap();
            let ans = preserved.retained_namespace_lookup(f_row).unwrap();
            assert_eq!(ans.components.len(), 1, "c{compat}, preserved");
            assert!(!ans.components[0].ambiguous, "c{compat}, preserved must not be ambiguous");
            assert_eq!(ans.components[0].nominees.len(), 2, "c{compat}, two owner namespaces");
            assert_eq!(ans.components[0].nominees[0], legacy_ns, "c{compat}");
            assert!(matches!(ans.components[0].nominees[1], NsRef::New(_)), "c{compat}");
            assert_eq!(
                ans.outcome,
                RetainedLookupOutcome::Same(legacy_ns),
                "c{compat}, preserved overload set must certify Same"
            );

            // Dropped: omitting the guard drops `mason::f(long)` from the overload set.
            let dropped = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[SplitDirectivePair {
                    retained_directive: udir_legacy,
                    retained: &ret,
                    guard: None,
                }],
            )
            .unwrap();
            let drop_ans = dropped.retained_namespace_lookup(f_row).unwrap();
            assert_eq!(drop_ans.components.len(), 1, "c{compat}, dropped");
            assert!(!drop_ans.components[0].ambiguous, "c{compat}, dropped not ambiguous");
            assert_eq!(
                drop_ans.outcome,
                RetainedLookupOutcome::DifferentOverloadSet(vec![legacy_ns]),
                "c{compat}, dropped overload must fail closed without reporting Same or Ambiguous"
            );
        });
        let rewritten_preserved =
            SRC_BASE.replacen("namespace legacy {", "namespace mason {", 1).replace(
                "using namespace legacy;",
                "using namespace ::legacy;\nnamespace mason {}\nusing namespace ::mason;",
            );
        clang(&s_base, compat, SRC_BASE, None);
        clang(&s_base, compat, &rewritten_preserved, None);

        // 3. Added overload control: hoisting Pair 2's guard introduces `mason::sub::f(short)`.
        let s_added = Sources::new(HDR_ADDED, SRC_ADDED);
        s_added.check(compat, |fe| {
            let sym = |s| fe.ast.symbols().intern(s);
            let pp = fe.pp.record().unwrap();
            let op = opening(fe, "main.cpp", "legacy");
            let udir_legacy = directive_main(fe, SRC_ADDED, "using namespace legacy;", "legacy");
            let udir_sub = directive_main(fe, SRC_ADDED, "using namespace sub;", "sub");
            let f_row = row_main(fe, SRC_ADDED, "int x = f(short(1));", "f", RefRole::Expr);
            let call_loc = loc_main(fe, SRC_ADDED, "int x = f(short(1));", "");
            let ret1 = [sym("legacy")];
            let g1 = [sym("mason")];
            let ret2 = [sym("legacy"), sym("sub")];
            let g2 = [sym("mason"), sym("sub")];
            let added_sess = RequalSession::with_split_directive_pairs(
                fe.ast,
                fe.sm,
                pp,
                (&[op], &[moved(op)]),
                sym("mason"),
                &[],
                &[
                    SplitDirectivePair {
                        retained_directive: udir_legacy,
                        retained: &ret1,
                        guard: Some(SplitGuardedImport { at: call_loc, target: &g1, id: GUARD_1 }),
                    },
                    SplitDirectivePair {
                        retained_directive: udir_sub,
                        retained: &ret2,
                        guard: Some(SplitGuardedImport { at: call_loc, target: &g2, id: GUARD_2 }),
                    },
                ],
            )
            .unwrap();
            let add_ans = added_sess.retained_namespace_lookup(f_row).unwrap();
            assert_eq!(add_ans.components.len(), 1, "c{compat}, added");
            assert!(!add_ans.components[0].ambiguous, "c{compat}, added not ambiguous");
            let RetainedLookupOutcome::DifferentOverloadSet(ref owners) = add_ans.outcome else {
                panic!(
                    "c{compat}, added overload must report DifferentOverloadSet, got {:?}",
                    add_ans.outcome
                );
            };
            assert_eq!(owners.len(), 3, "c{compat}, expected 3 owner namespaces: {owners:?}");
        });
        clang(&s_added, compat, SRC_ADDED, None);
        // Rewritten hoists `using namespace ::mason::sub;` before `f(short(1))`, silently changing
        // the selected overload from `legacy::f(int)` (0) to `mason::sub::f(short)` (2).
        let rewritten_added = SRC_ADDED
            .replacen("namespace legacy {", "namespace mason {", 1)
            .replace(
                "using namespace legacy;",
                "using namespace ::legacy;\n\
                 namespace mason {}\n\
                 using namespace ::mason;\n\
                 namespace mason { namespace sub {} }\n\
                 using namespace ::mason::sub;",
            )
            .replace("using namespace sub;", "using namespace ::legacy::sub;")
            .replace("return x;", "return x != 2;");
        clang(&s_added, compat, &rewritten_added, None);
    }
}
