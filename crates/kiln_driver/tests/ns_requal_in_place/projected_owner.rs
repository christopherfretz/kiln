//! Projected semantic namespace ownership and projected-target respell admission (WP-4735).

use std::collections::HashSet;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NewNs, NsCounterfactual, NsRef};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    OpeningWrapSegment, RequalReason, RequalSession, SplitSide, requal_admissible,
    respell_admissible, respell_admissible_projected,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

use RequalReason as R;

fn loc_of(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let off = source.find(needle).unwrap_or_else(|| panic!("missing `{needle}`"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn ref_at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, role: RefRole) -> WrittenRefId {
    let loc = loc_of(fe, source, needle);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row at `{needle}`"))
}

fn ref_after(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    context: &str,
    name: &str,
    role: RefRole,
) -> WrittenRefId {
    let ctx_off = source.find(context).unwrap_or_else(|| panic!("missing `{context}`"));
    let rel = context.rfind(name).unwrap_or_else(|| panic!("missing `{name}` in `{context}`"));
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(ctx_off + rel).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for `{name}` in `{context}`"))
}

fn decl_by_name(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> Vec<DeclId> {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .filter(|&d| {
            let row = fe.ast.decls.get(d);
            row.kind() == kind && row.name().as_ident() == Some(sym)
        })
        .collect()
}

fn opening_nth(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(sym))
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name} opening #{nth}"))
        .decl
}

fn spell_path(fe: &FrontEnd<'_, '_>, path: &[kiln_source::symbol::Symbol]) -> String {
    path.iter().map(|&s| s.as_str(fe.ast.symbols())).collect::<Vec<_>>().join("::")
}

/// Namespace-scope reopenings partitioned across moved and retained openings
/// project distinct semantic owners ([namespace.def.general], [namespace.qual]).
#[test]
fn brief_repro_split_reopenings_projected_owner_and_clang_oracle() {
    let source = concat!(
        "namespace legacy { namespace detail { int moved() { return 11; } } }\n",
        "namespace legacy { namespace detail { int stayed() { return 29; } } }\n",
        "int use() { return legacy::detail::moved() + legacy::detail::stayed(); }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let detail = ast.symbols().intern("detail");
            let first_legacy = opening_nth(fe, "legacy", 0);
            let detail_primary = ast.primary_context(opening_nth(fe, "detail", 0));

            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                mason,
                &[],
            )
            .unwrap();

            let moved_decl = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let stayed_decl = decl_by_name(fe, "stayed", DeclKind::Function)[0];
            let moved_call =
                ref_after(fe, source, "legacy::detail::moved()", "moved", RefRole::Expr);
            let stayed_call =
                ref_after(fe, source, "legacy::detail::stayed()", "stayed", RefRole::Expr);

            // Original owner Real(detail) fails for `moved` and succeeds for `stayed`.
            assert_eq!(
                respell_admissible(&session, moved_call, 2, NsRef::Real(detail_primary), true),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, stayed_call, 2, NsRef::Real(detail_primary), true),
                Ok(vec![legacy, detail])
            );

            // Projected owner returns New(1) for `moved` and Real(detail) for `stayed`.
            let moved_target = session.projected_owner(moved_decl).unwrap();
            let stayed_target = session.projected_owner(stayed_decl).unwrap();
            assert!(matches!(moved_target, NsRef::New(_)), "{moved_target:?}");
            assert_eq!(stayed_target, NsRef::Real(detail_primary));
            assert_eq!(session.projected_ref_owner(moved_call), Ok(moved_target));
            assert_eq!(session.projected_ref_owner(stayed_call), Ok(stayed_target));

            // Manual projected target and direct projected variant agree identically.
            let moved_path = respell_admissible(&session, moved_call, 2, moved_target, true);
            assert_eq!(moved_path, Ok(vec![mason, detail]));
            assert_eq!(respell_admissible_projected(&session, moved_call, 2, true), moved_path);

            let stayed_path = respell_admissible(&session, stayed_call, 2, stayed_target, true);
            assert_eq!(stayed_path, Ok(vec![legacy, detail]));
            assert_eq!(respell_admissible_projected(&session, stayed_call, 2, true), stayed_path);

            // Apply the certified edits and verify under clang++-19 and clang++-22.
            let edited = source
                .replacen("namespace legacy", "namespace mason", 1)
                .replace(
                    "legacy::detail::moved()",
                    &format!("::{}::moved()", spell_path(fe, &moved_path.unwrap())),
                )
                .replace(
                    "legacy::detail::stayed()",
                    &format!("::{}::stayed()", spell_path(fe, &stayed_path.unwrap())),
                );
            let program = format!("{edited}\nint main() {{ return use() == 40 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

/// Split redeclarations ([basic.link]), split overload sets ([namespace.qual]),
/// out-of-line namespace member definitions ([namespace.memdef]), cross-namespace
/// `extern "C"` declarations ([dcl.link]), and split explicit template
/// specializations ([temp.expl.spec]).
#[test]
fn split_redeclarations_overloads_extern_c_and_out_of_line_defs() {
    let source = concat!(
        "namespace legacy { namespace detail { void both(); } }\n",
        "namespace legacy { namespace detail { void both() {} } }\n",
        "namespace legacy { namespace detail { void split_ov(int); } }\n",
        "namespace legacy { namespace detail { void split_ov(double); } }\n",
        "namespace legacy { namespace detail { void ool(); } }\n",
        "void legacy::detail::ool() {}\n",
        "namespace a { extern \"C\" void shared_c(); }\n",
        "namespace b { extern \"C\" void shared_c(); }\n",
        "namespace legacy { template<class T> struct SplitTmpl {}; }\n",
        "namespace legacy { template<> struct SplitTmpl<int> {}; }\n",
        "void use() {\n",
        "  legacy::detail::both();\n",
        "  legacy::detail::split_ov(1);\n",
        "  void (*ov_ptr)(int) = &legacy::detail::split_ov;\n",
        "  (void)ov_ptr;\n",
        "  legacy::detail::ool();\n",
        "  a::shared_c();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let detail = ast.symbols().intern("detail");
            // Move openings 0 (`both` decl), 2 (`split_ov(int)`), 4 (`ool` decl), 6 (`SplitTmpl` primary).
            let moved_openings = [
                opening_nth(fe, "legacy", 0),
                opening_nth(fe, "legacy", 2),
                opening_nth(fe, "legacy", 4),
                opening_nth(fe, "legacy", 6),
            ];
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &moved_openings,
                mason,
                &[],
            )
            .unwrap();

            // 1. Entity redeclared in both moved and retained openings -> QualifierUnstable.
            let both_decls = decl_by_name(fe, "both", DeclKind::Function);
            assert_eq!(both_decls.len(), 2);
            for d in both_decls {
                assert_eq!(session.projected_owner(d), Err(R::QualifierUnstable));
            }
            let both_call = ref_after(fe, source, "legacy::detail::both()", "both", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(both_call), Err(R::QualifierUnstable));
            assert_eq!(
                respell_admissible_projected(&session, both_call, 2, true),
                Err(R::QualifierUnstable)
            );

            // 2. Split overload set: each individual overload has its own owner.
            //    A direct qualified call certifies on the selected overload (WP-5202),
            //    while a non-callee address-of spanning both sides refuses -> QualifierUnstable.
            let ov_decls = decl_by_name(fe, "split_ov", DeclKind::Function);
            assert_eq!(ov_decls.len(), 2);
            let ov_moved = session.projected_owner(ov_decls[0]).unwrap();
            assert!(matches!(ov_moved, NsRef::New(_)));
            assert!(matches!(session.projected_owner(ov_decls[1]), Ok(NsRef::Real(_))));
            let ov_call =
                ref_after(fe, source, "legacy::detail::split_ov(1)", "split_ov", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(ov_call), Ok(ov_moved));
            assert_eq!(
                respell_admissible_projected(&session, ov_call, 2, true),
                Ok(vec![mason, detail])
            );
            let ov_addr =
                ref_after(fe, source, "&legacy::detail::split_ov;", "split_ov", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(ov_addr), Err(R::QualifierUnstable));
            assert_eq!(
                respell_admissible_projected(&session, ov_addr, 2, true),
                Err(R::QualifierUnstable)
            );

            // 3. Out-of-line definition at TU scope does not split the in-namespace owner.
            let ool_decls = decl_by_name(fe, "ool", DeclKind::Function);
            assert_eq!(ool_decls.len(), 2);
            let ool_owner = session.projected_owner(ool_decls[0]).unwrap();
            assert!(matches!(ool_owner, NsRef::New(_)));
            assert_eq!(session.projected_owner(ool_decls[1]), Ok(ool_owner));
            let ool_call = ref_after(fe, source, "legacy::detail::ool();", "ool", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(ool_call), Ok(ool_owner));
            assert_eq!(
                respell_admissible_projected(&session, ool_call, 2, true),
                Ok(vec![mason, detail])
            );

            // 4. extern "C" function declared in two distinct namespaces -> QualifierUnstable.
            let c_decls = decl_by_name(fe, "shared_c", DeclKind::Function);
            assert_eq!(c_decls.len(), 2);
            for d in c_decls {
                assert_eq!(session.projected_owner(d), Err(R::QualifierUnstable));
            }
            let c_call = ref_after(fe, source, "a::shared_c()", "shared_c", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(c_call), Err(R::QualifierUnstable));

            // 5. Primary template in moved opening + explicit specialization in retained opening.
            let tmpl = decl_by_name(fe, "SplitTmpl", DeclKind::ClassTemplate)[0];
            let spec = ast.templates.specs_of(ast.first(tmpl))[0];
            assert_eq!(session.projected_owner(tmpl), Err(R::QualifierUnstable));
            assert_eq!(session.projected_owner(spec), Err(R::QualifierUnstable));
        });
    }
}

/// Nested namespace reopenings ([namespace.def.general]) project deterministic
/// `NsRef::New(i)` indices independent of input opening order.
#[test]
fn nested_reopenings_and_new_index_determinism() {
    let source = concat!(
        "namespace legacy { namespace a { namespace b { int moved() { return 7; } } } }\n",
        "namespace legacy { namespace a { namespace b { int stayed() { return 13; } } } }\n",
        "namespace legacy { namespace c { int moved_c() { return 5; } } }\n",
        "int use() {\n",
        "  return legacy::a::b::moved() + legacy::a::b::stayed() + legacy::c::moved_c();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let a = ast.symbols().intern("a");
            let b = ast.symbols().intern("b");
            let c = ast.symbols().intern("c");
            let op0 = opening_nth(fe, "legacy", 0);
            let op2 = opening_nth(fe, "legacy", 2);

            // Independently constructed sessions with different input opening orders
            // must assign identical New(i) indices.
            let s1 = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0, op2],
                mason,
                &[],
            )
            .unwrap();
            let s2 = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op2, op0],
                mason,
                &[],
            )
            .unwrap();

            let moved_decl = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let stayed_decl = decl_by_name(fe, "stayed", DeclKind::Function)[0];
            let moved_c_decl = decl_by_name(fe, "moved_c", DeclKind::Function)[0];
            assert_eq!(s1.projected_owner(moved_decl), s2.projected_owner(moved_decl));
            assert_eq!(s1.projected_owner(stayed_decl), s2.projected_owner(stayed_decl));
            assert_eq!(s1.projected_owner(moved_c_decl), s2.projected_owner(moved_c_decl));
            assert_eq!(s1.projected_owner(moved_decl), Ok(NsRef::New(2)));
            assert_eq!(s1.projected_owner(moved_c_decl), Ok(NsRef::New(3)));

            let moved_call = ref_after(fe, source, "legacy::a::b::moved()", "moved", RefRole::Expr);
            let stayed_call =
                ref_after(fe, source, "legacy::a::b::stayed()", "stayed", RefRole::Expr);
            let moved_c_call =
                ref_after(fe, source, "legacy::c::moved_c()", "moved_c", RefRole::Expr);

            assert_eq!(
                respell_admissible_projected(&s1, moved_call, 3, true),
                Ok(vec![mason, a, b])
            );
            assert_eq!(
                respell_admissible_projected(&s1, stayed_call, 3, true),
                Ok(vec![legacy, a, b])
            );
            assert_eq!(
                respell_admissible_projected(&s1, moved_c_call, 2, true),
                Ok(vec![mason, c])
            );
            assert_eq!(
                respell_admissible(
                    &s1,
                    moved_call,
                    3,
                    s1.projected_ref_owner(moved_call).unwrap(),
                    true
                ),
                respell_admissible_projected(&s1, moved_call, 3, true)
            );

            // Compile and run edited program under clang++-19 and clang++-22.
            let mut edited = source.replacen("namespace legacy", "namespace mason", 1);
            let last_pos = edited.rfind("namespace legacy").unwrap();
            edited.replace_range(last_pos..last_pos + "namespace legacy".len(), "namespace mason");
            let edited = edited
                .replace("legacy::a::b::moved()", "::mason::a::b::moved()")
                .replace("legacy::a::b::stayed()", "::legacy::a::b::stayed()")
                .replace("legacy::c::moved_c()", "::mason::c::moved_c()");
            let program = format!("{edited}\nint main() {{ return use() == 25 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

/// Inline namespace members ([namespace.def.general]/7) project to their direct
/// inline namespace owner whether qualified directly or through the enclosing
/// namespace.
#[test]
fn inline_namespaces_direct_owner_and_call_through_parent() {
    let source = concat!(
        "namespace legacy { inline namespace v1 { int moved() { return 3; } void split_in(); } }\n",
        "namespace legacy { inline namespace v1 { int stayed() { return 4; } void split_in() {} } }\n",
        "int use() {\n",
        "  return legacy::moved() + legacy::v1::moved() + legacy::stayed() + legacy::v1::stayed();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let v1 = ast.symbols().intern("v1");
            let first_legacy = opening_nth(fe, "legacy", 0);
            let v1_primary = ast.primary_context(opening_nth(fe, "v1", 0));

            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                mason,
                &[],
            )
            .unwrap();

            let moved_decl = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let stayed_decl = decl_by_name(fe, "stayed", DeclKind::Function)[0];
            let split_in_decl = decl_by_name(fe, "split_in", DeclKind::Function)[0];

            let moved_owner = session.projected_owner(moved_decl).unwrap();
            let stayed_owner = session.projected_owner(stayed_decl).unwrap();
            assert!(matches!(moved_owner, NsRef::New(_)), "{moved_owner:?}");
            assert_eq!(stayed_owner, NsRef::Real(v1_primary));
            assert_eq!(session.projected_owner(split_in_decl), Err(R::QualifierUnstable));

            let via_parent_moved = ref_after(fe, source, "legacy::moved()", "moved", RefRole::Expr);
            let direct_moved = ref_after(fe, source, "legacy::v1::moved()", "moved", RefRole::Expr);
            let via_parent_stayed =
                ref_after(fe, source, "legacy::stayed()", "stayed", RefRole::Expr);
            let direct_stayed =
                ref_after(fe, source, "legacy::v1::stayed()", "stayed", RefRole::Expr);

            assert_eq!(session.projected_ref_owner(via_parent_moved), Ok(moved_owner));
            assert_eq!(session.projected_ref_owner(direct_moved), Ok(moved_owner));
            assert_eq!(session.projected_ref_owner(via_parent_stayed), Ok(stayed_owner));
            assert_eq!(session.projected_ref_owner(direct_stayed), Ok(stayed_owner));

            assert_eq!(
                respell_admissible_projected(&session, via_parent_moved, 1, true),
                Ok(vec![mason, v1])
            );
            assert_eq!(
                respell_admissible_projected(&session, direct_moved, 2, true),
                Ok(vec![mason, v1])
            );
            assert_eq!(
                respell_admissible_projected(&session, via_parent_stayed, 1, true),
                Ok(vec![legacy, v1])
            );
            assert_eq!(
                respell_admissible_projected(&session, direct_stayed, 2, true),
                Ok(vec![legacy, v1])
            );

            // Compile and run edited program (removing split_in) under clang++-19 and clang++-22.
            let edited = source
                .replace(" void split_in();", "")
                .replace(" void split_in() {}", "")
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::v1::moved()", "::mason::v1::moved()")
                .replace("legacy::moved()", "::mason::v1::moved()")
                .replace("legacy::v1::stayed()", "::legacy::v1::stayed()")
                .replace("legacy::stayed()", "::legacy::v1::stayed()");
            let program = format!("{edited}\nint main() {{ return use() == 14 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

/// Per-segment splits within a single namespace opening ([namespace.def.general],
/// [basic.link]) project each segment's owner and refuse redeclarations crossing
/// sides.
#[test]
fn segment_splits_projected_owner_and_split_redecl_refusal() {
    let source = concat!(
        "namespace legacy::detail {\n",
        "  int kept_a() { return 2; }\n",
        "  int kept_both();\n",
        "  int crossed();\n",
        "  int moved() { return 10; }\n",
        "  int crossed() { return 0; }\n",
        "  int kept_both() { return 5; }\n",
        "}\n",
        "int use() {\n",
        "  return legacy::detail::kept_a() + legacy::detail::moved() + legacy::detail::kept_both();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let detail = ast.symbols().intern("detail");
            let detail_op = opening_nth(fe, "detail", 0);
            let detail_primary = ast.primary_context(detail_op);
            let cut1 = loc_of(fe, source, "int moved()");
            let cut2 = loc_of(fe, source, "int kept_both() {");

            // 3-segment split: [Retained, Moved, Retained].
            let segments = [
                OpeningWrapSegment {
                    opening: detail_op,
                    start: None,
                    end: Some(cut1),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: detail_op,
                    start: Some(cut1),
                    end: Some(cut2),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: detail_op,
                    start: Some(cut2),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[detail_op],
                &segments,
                mason,
                &[],
            )
            .unwrap();

            let kept_a = decl_by_name(fe, "kept_a", DeclKind::Function)[0];
            let moved = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let kept_both = decl_by_name(fe, "kept_both", DeclKind::Function);
            let crossed = decl_by_name(fe, "crossed", DeclKind::Function);

            assert_eq!(session.projected_owner(kept_a), Ok(NsRef::Real(detail_primary)));
            let moved_ns = session.projected_owner(moved).unwrap();
            assert!(matches!(moved_ns, NsRef::New(_)), "{moved_ns:?}");
            // Redeclared in Retained segment 0 and Retained segment 2 -> uniquely Real(detail).
            assert_eq!(session.projected_owner(kept_both[0]), Ok(NsRef::Real(detail_primary)));
            assert_eq!(session.projected_owner(kept_both[1]), Ok(NsRef::Real(detail_primary)));
            // Redeclared in Retained segment 0 and Moved segment 1 -> QualifierUnstable.
            assert_eq!(session.projected_owner(crossed[0]), Err(R::QualifierUnstable));
            assert_eq!(session.projected_owner(crossed[1]), Err(R::QualifierUnstable));

            let kept_call =
                ref_after(fe, source, "legacy::detail::kept_a()", "kept_a", RefRole::Expr);
            let moved_call =
                ref_after(fe, source, "legacy::detail::moved()", "moved", RefRole::Expr);
            let both_call =
                ref_after(fe, source, "legacy::detail::kept_both()", "kept_both", RefRole::Expr);
            assert_eq!(
                respell_admissible_projected(&session, kept_call, 2, true),
                Ok(vec![legacy, detail])
            );
            assert_eq!(
                respell_admissible_projected(&session, moved_call, 2, true),
                Ok(vec![mason, detail])
            );
            assert_eq!(
                respell_admissible_projected(&session, both_call, 2, true),
                Ok(vec![legacy, detail])
            );
            check_all_retained_segment(fe, detail_op, detail_primary, mason, moved, crossed[0]);
            clang_check_three_segment_split(&sources, compat);
        });
    }
}

fn check_all_retained_segment(
    fe: &FrontEnd<'_, '_>,
    detail_op: DeclId,
    detail_primary: DeclId,
    mason: kiln_source::symbol::Symbol,
    moved: DeclId,
    crossed: DeclId,
) {
    let all_retained = RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[detail_op],
        &[OpeningWrapSegment {
            opening: detail_op,
            start: None,
            end: None,
            side: SplitSide::Retained,
        }],
        mason,
        &[],
    )
    .unwrap();
    assert_eq!(all_retained.projected_owner(moved), Ok(NsRef::Real(detail_primary)));
    assert_eq!(all_retained.projected_owner(crossed), Ok(NsRef::Real(detail_primary)));
}

fn clang_check_three_segment_split(sources: &Sources, compat: &str) {
    let program = concat!(
        "namespace legacy::detail {\n",
        "  int kept_a() { return 2; }\n",
        "  int kept_both();\n",
        "}\n",
        "namespace mason::detail {\n",
        "  int moved() { return 10; }\n",
        "}\n",
        "namespace legacy::detail {\n",
        "  int kept_both() { return 5; }\n",
        "}\n",
        "int use() {\n",
        "  return ::legacy::detail::kept_a() + ::mason::detail::moved() + ::legacy::detail::kept_both();\n",
        "}\n",
        "int main() { return use() == 17 ? 0 : 1; }\n",
    );
    clang(sources, compat, program, None);
}

/// Friend declarations ([namespace.memdef]/3, [class.friend]): hidden friends
/// without an ordinary namespace declaration are not namespace members,
/// same-side unqualified friends preserve ownership, opposite-side unqualified
/// friends fail closed, and qualified cross-namespace friends follow the target.
#[test]
fn friend_declarations_hidden_same_side_split_and_cross_namespace() {
    let source = concat!(
        "namespace legacy {\n",
        "  struct HiddenOwner { friend int hidden_fn(HiddenOwner) { return 1; } };\n",
        "  int same_side();\n",
        "  struct SameBox { friend int same_side(); };\n",
        "  int split_friend();\n",
        "  int cross_fn();\n",
        "}\n",
        "namespace legacy {\n",
        "  struct SplitBox { friend int split_friend(); };\n",
        "}\n",
        "namespace other {\n",
        "  struct CrossBox { friend int legacy::cross_fn(); };\n",
        "}\n",
        "int use(legacy::HiddenOwner h) {\n",
        "  return hidden_fn(h) + legacy::same_side() + legacy::split_friend() + legacy::cross_fn();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let first_legacy = opening_nth(fe, "legacy", 0);
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                mason,
                &[],
            )
            .unwrap();

            // 1. Hidden friend (no ordinary namespace declaration) -> NotNamespaceMember.
            let hidden = decl_by_name(fe, "hidden_fn", DeclKind::Function)[0];
            assert_eq!(session.projected_owner(hidden), Err(R::NotNamespaceMember));
            let hidden_call = ref_at(fe, source, "hidden_fn(h)", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(hidden_call), Err(R::NotNamespaceMember));

            // DeclKind::Friend wrapper node itself -> NotNamespaceMember.
            let friend_node =
                ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
            assert_eq!(session.projected_owner(friend_node), Err(R::NotNamespaceMember));

            // 2. Ordinary decl + unqualified friend in the same moved opening -> Ok(New(0)).
            let same_decls = decl_by_name(fe, "same_side", DeclKind::Function);
            assert_eq!(same_decls.len(), 2);
            let same_owner = session.projected_owner(same_decls[0]).unwrap();
            assert_eq!(same_owner, NsRef::New(0));
            assert_eq!(session.projected_owner(same_decls[1]), Ok(same_owner));
            let same_call =
                ref_after(fe, source, "legacy::same_side()", "same_side", RefRole::Expr);
            assert_eq!(respell_admissible_projected(&session, same_call, 1, true), Ok(vec![mason]));

            // 3. Ordinary decl in moved opening + unqualified friend in retained opening -> QualifierUnstable.
            let split_decls = decl_by_name(fe, "split_friend", DeclKind::Function);
            assert_eq!(split_decls.len(), 2);
            for d in split_decls {
                assert_eq!(session.projected_owner(d), Err(R::QualifierUnstable));
            }
            let split_call =
                ref_after(fe, source, "legacy::split_friend()", "split_friend", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(split_call), Err(R::QualifierUnstable));

            // 4. Ordinary decl in moved opening + qualified cross-namespace friend in `other` -> Ok(New(0)).
            let cross_decls = decl_by_name(fe, "cross_fn", DeclKind::Function);
            assert_eq!(cross_decls.len(), 2);
            assert_eq!(session.projected_owner(cross_decls[0]), Ok(NsRef::New(0)));
            let cross_call =
                ref_after(fe, source, " + legacy::cross_fn();", "cross_fn", RefRole::Expr);
            assert_eq!(
                respell_admissible_projected(&session, cross_call, 1, true),
                Ok(vec![mason])
            );
        });
    }
}

/// Using-declarations, shadow declarations, and `using enum` declarations
/// ([namespace.udecl], [enum.udecl]) project to their underlying entity's
/// semantic owner rather than the importing namespace.
#[test]
fn using_declarations_shadows_and_using_enum() {
    let source = concat!(
        "namespace legacy {\n",
        "  void moved();\n",
        "  void ov(int);\n",
        "  enum class Color { Red };\n",
        "}\n",
        "namespace legacy {\n",
        "  void stayed();\n",
        "  void ov(double);\n",
        "}\n",
        "namespace api {\n",
        "  using legacy::moved;\n",
        "  using legacy::stayed;\n",
        "  using legacy::ov;\n",
        "  using enum legacy::Color;\n",
        "}\n",
        "void use() {\n",
        "  api::moved();\n",
        "  api::stayed();\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let first_legacy = opening_nth(fe, "legacy", 0);
            let legacy_primary = ast.primary_context(first_legacy);

            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                mason,
                &[],
            )
            .unwrap();

            let using_moved = decl_by_name(fe, "moved", DeclKind::Using)[0];
            let shadow_moved = decl_by_name(fe, "moved", DeclKind::UsingShadow)[0];
            let using_stayed = decl_by_name(fe, "stayed", DeclKind::Using)[0];
            let shadow_stayed = decl_by_name(fe, "stayed", DeclKind::UsingShadow)[0];
            let using_ov = decl_by_name(fe, "ov", DeclKind::Using)[0];
            let using_enum =
                ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::UsingEnum).unwrap();

            // UsingDecl and UsingShadow follow the underlying entity, NEVER returning `api`.
            assert_eq!(session.projected_owner(using_moved), Ok(NsRef::New(0)));
            assert_eq!(session.projected_owner(shadow_moved), Ok(NsRef::New(0)));
            assert_eq!(session.projected_owner(using_stayed), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(session.projected_owner(shadow_stayed), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(session.projected_owner(using_enum), Ok(NsRef::New(0)));
            // UsingDecl spanning moved + retained overloads fails closed.
            assert_eq!(session.projected_owner(using_ov), Err(R::QualifierUnstable));

            // Respell on the using-declarators themselves certifies with projected target.
            let udecl_moved =
                ref_after(fe, source, "using legacy::moved;", "moved", RefRole::UsingDecl);
            let udecl_stayed =
                ref_after(fe, source, "using legacy::stayed;", "stayed", RefRole::UsingDecl);
            let udecl_ov = ref_after(fe, source, "using legacy::ov;", "ov", RefRole::UsingDecl);
            assert_eq!(session.projected_ref_owner(udecl_moved), Ok(NsRef::New(0)));
            assert_eq!(
                respell_admissible_projected(&session, udecl_moved, 1, true),
                Ok(vec![mason])
            );
            assert_eq!(session.projected_ref_owner(udecl_stayed), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(
                respell_admissible_projected(&session, udecl_stayed, 1, true),
                Ok(vec![legacy])
            );
            assert_eq!(session.projected_ref_owner(udecl_ov), Err(R::QualifierUnstable));

            // Calls through `api::moved()` resolve the underlying entity's projected owner
            // (never `api`), and respell_admissible_projected matches respell_admissible.
            let api_moved = ref_after(fe, source, "api::moved()", "moved", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(api_moved), Ok(NsRef::New(0)));
            assert_eq!(
                respell_admissible_projected(&session, api_moved, 1, true),
                respell_admissible(&session, api_moved, 1, NsRef::New(0), true)
            );
            assert_eq!(
                respell_admissible_projected(&session, api_moved, 1, true),
                Err(R::QualifierUnstable)
            );
        });
    }
}

const COUNTERFACTUAL_SOURCE: &str = concat!(
    "namespace legacy { namespace detail {\n",
    "  void moved();\n",
    "  void stayed();\n",
    "  void partial();\n",
    "  void partial() {}\n",
    "  struct S { static void sm(); void m(); int field; struct Inner {}; };\n",
    "  enum Unscoped { UVal };\n",
    "  enum class Scoped { SVal };\n",
    "  template<class T> void tmpl_fn(T);\n",
    "} }\n",
    "void use(legacy::detail::S s, int param) {\n",
    "  int local = param;\n",
    "  legacy::detail::moved();\n",
    "  legacy::detail::stayed();\n",
    "  legacy::detail::S::sm();\n",
    "  s.m();\n",
    "  legacy::detail::tmpl_fn(local);\n",
    "}\n",
);

/// Identity-session ownership and `NotNamespaceMember` refusals for
/// translation-unit root, class members ([class.mem]), scoped enumerators
/// ([dcl.enum]), function parameters ([basic.scope.param]), and block-scope
/// local variables ([basic.scope.block]).
#[test]
fn identity_session_and_non_namespace_member_refusals() {
    let source = COUNTERFACTUAL_SOURCE;
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let detail = ast.symbols().intern("detail");
            let detail_ns = ast.primary_context(opening_nth(fe, "detail", 0));

            let moved = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let record_decl = decl_by_name(fe, "S", DeclKind::CXXRecord)[0];
            let static_method = decl_by_name(fe, "sm", DeclKind::CXXMethod)[0];
            let method_decl = decl_by_name(fe, "m", DeclKind::CXXMethod)[0];
            let field_decl = decl_by_name(fe, "field", DeclKind::Field)[0];
            let inner_decl = decl_by_name(fe, "Inner", DeclKind::CXXRecord)[0];
            let uval = decl_by_name(fe, "UVal", DeclKind::EnumConstant)[0];
            let sval = decl_by_name(fe, "SVal", DeclKind::EnumConstant)[0];
            let param_decl = decl_by_name(fe, "param", DeclKind::ParmVar)[0];
            let local_decl = decl_by_name(fe, "local", DeclKind::Var)[0];

            let moved_call =
                ref_after(fe, source, "legacy::detail::moved()", "moved", RefRole::Expr);
            let s_nns = ref_after(fe, source, "legacy::detail::S::sm()", "S", RefRole::Nns);
            let static_call = ref_after(fe, source, "legacy::detail::S::sm()", "sm", RefRole::Expr);
            let mem_call = ref_after(fe, source, "s.m()", "m", RefRole::Member);
            let tmpl_call =
                ref_after(fe, source, "legacy::detail::tmpl_fn(local)", "tmpl_fn", RefRole::Expr);
            let local_call =
                ref_after(fe, source, "legacy::detail::tmpl_fn(local)", "local", RefRole::Expr);

            let id =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(id.projected_owner(moved), Ok(NsRef::Real(detail_ns)));
            assert_eq!(id.projected_owner(record_decl), Ok(NsRef::Real(detail_ns)));
            assert_eq!(id.projected_owner(uval), Ok(NsRef::Real(detail_ns)));
            assert_eq!(
                respell_admissible_projected(&id, moved_call, 2, true),
                Ok(vec![legacy, detail])
            );
            assert_eq!(respell_admissible_projected(&id, s_nns, 2, true), Ok(vec![legacy, detail]));
            assert_eq!(
                respell_admissible_projected(&id, tmpl_call, 2, true),
                Ok(vec![legacy, detail])
            );
            assert_eq!(
                requal_admissible(
                    &id,
                    moved_call,
                    id.projected_ref_owner(moved_call).unwrap(),
                    true
                ),
                Err(R::NotLeader)
            );

            for non_ns in [
                ast.tu,
                static_method,
                method_decl,
                field_decl,
                inner_decl,
                sval,
                param_decl,
                local_decl,
            ] {
                assert_eq!(
                    id.projected_owner(non_ns),
                    Err(R::NotNamespaceMember),
                    "expected NotNamespaceMember for {:?}",
                    ast.decls.get(non_ns).kind()
                );
            }
            assert_eq!(id.projected_ref_owner(static_call), Err(R::NotNamespaceMember));
            assert_eq!(id.projected_ref_owner(mem_call), Err(R::NotNamespaceMember));
            assert_eq!(id.projected_ref_owner(local_call), Err(R::NotNamespaceMember));
            assert_eq!(id.projected_owner(DeclId::new(999_999)), Err(R::NoEvidence));
        });
    }
}

/// Explicit `NsCounterfactual` add/remove, partial-move, duplicate-add,
/// removal-without-readd, and `rehome_ns` projections ([namespace.def.general],
/// [basic.link]).
#[test]
fn counterfactual_add_remove_and_rehome_projected_owner() {
    let source = COUNTERFACTUAL_SOURCE;
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let detail = ast.symbols().intern("detail");
            let detail_ns = ast.primary_context(opening_nth(fe, "detail", 0));

            let moved = decl_by_name(fe, "moved", DeclKind::Function)[0];
            let stayed = decl_by_name(fe, "stayed", DeclKind::Function)[0];
            let partial = decl_by_name(fe, "partial", DeclKind::Function);
            let moved_call =
                ref_after(fe, source, "legacy::detail::moved()", "moved", RefRole::Expr);
            let stayed_call =
                ref_after(fe, source, "legacy::detail::stayed()", "stayed", RefRole::Expr);

            // 1. Explicit NsCounterfactual with remove + add + placement.
            let new_ns = [NewNs { parent: NsRef::Real(ast.tu), name: mason, inline: false }];
            let paste_at = loc_of(fe, source, "void use(");
            let cf_move = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(detail_ns), moved)],
                add: &[(NsRef::New(0), moved)],
                ..Default::default()
            };
            let placements = [(moved, paste_at)];
            let moved_session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_move,
                &placements,
            )
            .unwrap();
            assert_eq!(moved_session.projected_owner(moved), Ok(NsRef::New(0)));
            assert_eq!(moved_session.projected_owner(stayed), Ok(NsRef::Real(detail_ns)));
            assert_eq!(
                respell_admissible_projected(&moved_session, moved_call, 2, true),
                Ok(vec![mason])
            );
            assert_eq!(
                respell_admissible_projected(&moved_session, stayed_call, 2, true),
                Ok(vec![legacy, detail])
            );

            // 2. Partial move (`partial[0]` moved without removing `partial[1]`).
            let cf_partial = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(detail_ns), partial[0])],
                add: &[(NsRef::New(0), partial[0])],
                ..Default::default()
            };
            let partial_session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_partial);
            assert_eq!(partial_session.projected_owner(partial[0]), Err(R::QualifierUnstable));

            // 3. Added without removing -> QualifierUnstable.
            let cf_dup = NsCounterfactual {
                new_ns: &new_ns,
                add: &[(NsRef::New(0), moved)],
                ..Default::default()
            };
            let dup_session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_dup);
            assert_eq!(dup_session.projected_owner(moved), Err(R::QualifierUnstable));

            // 4. Removed without re-adding -> NotNamespaceMember.
            let cf_del = NsCounterfactual {
                remove: &[(NsRef::Real(detail_ns), moved)],
                ..Default::default()
            };
            let del_session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_del);
            assert_eq!(del_session.projected_owner(moved), Err(R::NotNamespaceMember));

            // 5. Explicit NsCounterfactual with rehome_ns (`detail` moved under `mason`).
            let cf_rehome = NsCounterfactual {
                new_ns: &new_ns,
                rehome_ns: &[(detail_ns, NsRef::New(0))],
                ..Default::default()
            };
            let rehome_session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_rehome);
            assert_eq!(rehome_session.projected_owner(moved), Ok(NsRef::Real(detail_ns)));
            assert_eq!(rehome_session.projected_owner(detail_ns), Ok(NsRef::New(0)));
            assert_eq!(
                respell_admissible_projected(&rehome_session, moved_call, 2, true),
                respell_admissible(&rehome_session, moved_call, 2, NsRef::Real(detail_ns), true)
            );
        });
    }
}

/// Template parameters (`TemplateTypeParm`, `NonTypeTemplateParm`,
/// `TemplateTemplateParm`, [temp.param], [basic.scope.temp]) and function
/// parameters (`ParmVar`, [basic.scope.param]) are not namespace members even
/// when declared on a namespace-scope template whose lexical context is a
/// namespace.
#[test]
fn template_parameters_are_not_namespace_members() {
    let source = concat!(
        "namespace legacy {\n",
        "  template<class T, int N, template<class> class TT>\n",
        "  struct Holder {\n",
        "    TT<T> value;\n",
        "    static constexpr int count = N;\n",
        "  };\n",
        "  void proto(int p);\n",
        "}\n",
        "namespace legacy {\n",
        "  int stayed() { return 1; }\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let first_legacy = opening_nth(fe, "legacy", 0);
            let legacy_primary = ast.primary_context(first_legacy);
            let holder_tmpl = decl_by_name(fe, "Holder", DeclKind::ClassTemplate)[0];
            let ttp = decl_by_name(fe, "T", DeclKind::TemplateTypeParm)[0];
            let nttp = decl_by_name(fe, "N", DeclKind::NonTypeTemplateParm)[0];
            let ttemp = decl_by_name(fe, "TT", DeclKind::TemplateTemplateParm)[0];
            let parm = decl_by_name(fe, "p", DeclKind::ParmVar)[0];
            let non_members = [ttp, nttp, ttemp, parm];

            // 1. Identity session and direct NamespaceLookupAt.
            let id_session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id_lookup = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            assert_eq!(id_session.projected_owner(holder_tmpl), Ok(NsRef::Real(legacy_primary)));
            for d in non_members {
                assert_eq!(id_session.projected_owner(d), Err(R::NotNamespaceMember));
                assert_eq!(id_lookup.projected_owner(d), Ok(None));
            }

            // 2. with_retained_openings session and direct opening split lookup.
            let split_session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                mason,
                &[],
            )
            .unwrap();
            let split_openings = HashSet::from([first_legacy]);
            let split_lookup =
                NamespaceLookupAt::with_opening_split(ast, fe.sm, &split_openings, mason, &[])
                    .unwrap();
            assert_eq!(split_session.projected_owner(holder_tmpl), Ok(NsRef::New(0)));
            for d in non_members {
                assert_eq!(split_session.projected_owner(d), Err(R::NotNamespaceMember));
                assert_eq!(split_lookup.projected_owner(d), Ok(None));
            }

            // 3. with_split_segments session.
            let cut = loc_of(fe, source, "void proto(");
            let seg_session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_legacy],
                &[
                    OpeningWrapSegment {
                        opening: first_legacy,
                        start: None,
                        end: Some(cut),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: first_legacy,
                        start: Some(cut),
                        end: None,
                        side: SplitSide::Retained,
                    },
                ],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(seg_session.projected_owner(holder_tmpl), Ok(NsRef::New(0)));
            for d in non_members {
                assert_eq!(seg_session.projected_owner(d), Err(R::NotNamespaceMember));
            }

            // 4. Explicit NsCounterfactual session and direct lookup.
            let new_ns = [NewNs { parent: NsRef::Real(ast.tu), name: mason, inline: false }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(legacy_primary), holder_tmpl)],
                add: &[(NsRef::New(0), holder_tmpl)],
                ..Default::default()
            };
            let cf_session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let cf_lookup = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
            assert_eq!(cf_session.projected_owner(holder_tmpl), Ok(NsRef::New(0)));
            for d in non_members {
                assert_eq!(cf_session.projected_owner(d), Err(R::NotNamespaceMember));
                assert_eq!(cf_lookup.projected_owner(d), Ok(None));
            }
        });
    }
}

/// Block-scope `extern` function and variable redeclarations ([basic.link]/6,
/// [dcl.meaning.general]/3.5) preserve their owning namespace in the identity
/// session and fail closed with `QualifierUnstable` when the ordinary
/// declaration and block-scope `extern` land on opposite sides of a split.
#[test]
fn block_scope_extern_identity_and_opposite_side_split() {
    let source = concat!(
        "namespace legacy { int le(); extern int lv; }\n",
        "namespace legacy {\n",
        "  int user() { extern int le(); return le(); }\n",
        "  int user_v() { extern int lv; return lv; }\n",
        "}\n",
        "int use() { return legacy::le() + legacy::lv; }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let op0 = opening_nth(fe, "legacy", 0);
            let op1 = opening_nth(fe, "legacy", 1);
            let legacy_primary = ast.primary_context(op0);

            let fn_decls = decl_by_name(fe, "le", DeclKind::Function);
            let var_decls = decl_by_name(fe, "lv", DeclKind::Var);
            assert_eq!(fn_decls.len(), 2);
            assert_eq!(var_decls.len(), 2);
            let fn_call = ref_after(fe, source, "legacy::le()", "le", RefRole::Expr);
            let var_ref = ref_after(fe, source, "legacy::lv;", "lv", RefRole::Expr);

            // 1. Identity session: ordinary decl, block-scope extern, and qualified
            //    refs all resolve to Real(legacy), matching respell_admissible.
            let id =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for d in fn_decls.iter().chain(&var_decls) {
                assert_eq!(id.projected_owner(*d), Ok(NsRef::Real(legacy_primary)));
            }
            assert_eq!(id.projected_ref_owner(fn_call), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(id.projected_ref_owner(var_ref), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(respell_admissible_projected(&id, fn_call, 1, true), Ok(vec![legacy]));
            assert_eq!(
                respell_admissible_projected(&id, fn_call, 1, true),
                respell_admissible(&id, fn_call, 1, NsRef::Real(legacy_primary), true)
            );
            assert_eq!(respell_admissible_projected(&id, var_ref, 1, true), Ok(vec![legacy]));
            assert_eq!(
                respell_admissible_projected(&id, var_ref, 1, true),
                respell_admissible(&id, var_ref, 1, NsRef::Real(legacy_primary), true)
            );

            // 2. Opposite-side split (ordinary moved, block-scope extern retained)
            //    and reverse (ordinary retained, block-scope extern moved) -> QualifierUnstable.
            for moved in [op0, op1] {
                let split = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[moved],
                    mason,
                    &[],
                )
                .unwrap();
                for d in fn_decls.iter().chain(&var_decls) {
                    assert_eq!(split.projected_owner(*d), Err(R::QualifierUnstable));
                }
                assert_eq!(split.projected_ref_owner(fn_call), Err(R::QualifierUnstable));
                assert_eq!(split.projected_ref_owner(var_ref), Err(R::QualifierUnstable));
                assert_eq!(
                    respell_admissible_projected(&split, fn_call, 1, true),
                    Err(R::QualifierUnstable)
                );
                assert_eq!(
                    respell_admissible_projected(&split, var_ref, 1, true),
                    Err(R::QualifierUnstable)
                );
            }
        });
    }
}

/// Block-scope `extern` function and variable redeclarations on the same moved
/// side of a split ([basic.link]/6, [dcl.meaning.general]/3.5, [namespace.def.general])
/// project to `NsRef::New(0)`, certify `mason`, and compile+run under clang 19 and 22.
#[test]
fn block_scope_extern_same_side_split_and_clang_oracle() {
    let source = concat!(
        "namespace legacy {\n",
        "  int le() { return 11; }\n",
        "  int lv = 19;\n",
        "  int user() { extern int le(); extern int lv; return le() + lv; }\n",
        "}\n",
        "namespace legacy {\n",
        "  int stayed() { return 10; }\n",
        "}\n",
        "int use() { return legacy::le() + legacy::lv + legacy::user() + legacy::stayed(); }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let legacy = ast.symbols().intern("legacy");
            let op0 = opening_nth(fe, "legacy", 0);

            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                mason,
                &[],
            )
            .unwrap();

            for d in decl_by_name(fe, "le", DeclKind::Function).into_iter().chain(decl_by_name(
                fe,
                "lv",
                DeclKind::Var,
            )) {
                assert_eq!(split.projected_owner(d), Ok(NsRef::New(0)));
            }
            let le_call = ref_after(fe, source, "legacy::le()", "le", RefRole::Expr);
            let lv_ref = ref_after(fe, source, "legacy::lv +", "lv", RefRole::Expr);
            let user_call = ref_after(fe, source, "legacy::user()", "user", RefRole::Expr);
            let stayed_call = ref_after(fe, source, "legacy::stayed()", "stayed", RefRole::Expr);

            assert_eq!(split.projected_ref_owner(le_call), Ok(NsRef::New(0)));
            assert_eq!(split.projected_ref_owner(lv_ref), Ok(NsRef::New(0)));
            assert_eq!(respell_admissible_projected(&split, le_call, 1, true), Ok(vec![mason]));
            assert_eq!(respell_admissible_projected(&split, lv_ref, 1, true), Ok(vec![mason]));
            assert_eq!(respell_admissible_projected(&split, user_call, 1, true), Ok(vec![mason]));
            assert_eq!(
                respell_admissible_projected(&split, stayed_call, 1, true),
                Ok(vec![legacy])
            );

            let edited = source
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::le()", "::mason::le()")
                .replace("legacy::lv", "::mason::lv")
                .replace("legacy::user()", "::mason::user()")
                .replace("legacy::stayed()", "::legacy::stayed()");
            let program = format!("{edited}\nint main() {{ return use() == 70 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

const BLOCK_EXTERN_EXTRA_SOURCE: &str = concat!(
    "namespace legacy {\n",
    "  int le();\n",
    "  extern int lv;\n",
    "  int user() { extern int le(); extern int lv; return le() + lv; }\n",
    "  int only_u1() { extern int only_fn(); extern int only_var; return only_fn() + only_var; }\n",
    "}\n",
    "namespace legacy {\n",
    "  int only_u2() { extern int only_fn(); extern int only_var; return only_fn() + only_var; }\n",
    "}\n",
);

/// Segment splits with block-scope `extern` function and variable
/// redeclarations ([basic.link]/6, [dcl.meaning.general]/3.5,
/// [namespace.def.general]): opposite-side segments return `QualifierUnstable`,
/// and same-side segments project to `NsRef::New(0)`.
#[test]
fn block_scope_extern_segment_splits() {
    let source = BLOCK_EXTERN_EXTRA_SOURCE;
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let op0 = opening_nth(fe, "legacy", 0);
            let fn_decl = decl_by_name(fe, "le", DeclKind::Function)[0];
            let var_decl = decl_by_name(fe, "lv", DeclKind::Var)[0];

            // 1. Ordinary decls Moved and `user()` Retained -> QualifierUnstable.
            let cut = loc_of(fe, source, "int user()");
            let opp_seg = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                &[
                    OpeningWrapSegment {
                        opening: op0,
                        start: None,
                        end: Some(cut),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: op0,
                        start: Some(cut),
                        end: None,
                        side: SplitSide::Retained,
                    },
                ],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(opp_seg.projected_owner(fn_decl), Err(R::QualifierUnstable));
            assert_eq!(opp_seg.projected_owner(var_decl), Err(R::QualifierUnstable));

            // 2. Both ordinary decls and `user()` in Moved segment -> Ok(New(0)).
            let cut_after_user = loc_of(fe, source, "int only_u1()");
            let same_seg = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                &[
                    OpeningWrapSegment {
                        opening: op0,
                        start: None,
                        end: Some(cut_after_user),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: op0,
                        start: Some(cut_after_user),
                        end: None,
                        side: SplitSide::Retained,
                    },
                ],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(same_seg.projected_owner(fn_decl), Ok(NsRef::New(0)));
            assert_eq!(same_seg.projected_owner(var_decl), Ok(NsRef::New(0)));
        });
    }
}

/// Explicit `NsCounterfactual` views and block-scope `extern`-only entities
/// ([basic.link]/6, [dcl.meaning.general]/3.5): moving an ordinary declaration
/// or the enclosing function separately returns `QualifierUnstable`, removing
/// the ordinary declaration or having only block-scope `extern` declarations
/// returns `NotNamespaceMember`, and `rehome_ns` preserves `Real(legacy)`.
#[test]
fn block_scope_extern_counterfactual_and_extern_only() {
    let source = BLOCK_EXTERN_EXTRA_SOURCE;
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let op0 = opening_nth(fe, "legacy", 0);
            let legacy_primary = ast.primary_context(op0);
            let fn_decl = decl_by_name(fe, "le", DeclKind::Function)[0];
            let var_decl = decl_by_name(fe, "lv", DeclKind::Var)[0];
            let user = decl_by_name(fe, "user", DeclKind::Function)[0];
            let only_fn_decls = decl_by_name(fe, "only_fn", DeclKind::Function);
            let only_var_decls = decl_by_name(fe, "only_var", DeclKind::Var);
            let only_fn_call = ref_after(fe, source, "return only_fn()", "only_fn", RefRole::Expr);
            let only_var_ref = ref_after(fe, source, "+ only_var;", "only_var", RefRole::Expr);

            let new_ns = [NewNs { parent: NsRef::Real(ast.tu), name: mason, inline: false }];
            let cf_move_fn = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(legacy_primary), fn_decl)],
                add: &[(NsRef::New(0), fn_decl)],
                ..Default::default()
            };
            let s_move_fn = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_move_fn);
            assert_eq!(s_move_fn.projected_owner(fn_decl), Err(R::QualifierUnstable));

            let cf_move_user = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(legacy_primary), user)],
                add: &[(NsRef::New(0), user)],
                ..Default::default()
            };
            let s_move_user =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_move_user);
            assert_eq!(s_move_user.projected_owner(fn_decl), Err(R::QualifierUnstable));
            assert_eq!(s_move_user.projected_owner(var_decl), Err(R::QualifierUnstable));

            let cf_del_fn = NsCounterfactual {
                remove: &[(NsRef::Real(legacy_primary), fn_decl)],
                ..Default::default()
            };
            let s_del_fn = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_del_fn);
            assert_eq!(s_del_fn.projected_owner(fn_decl), Err(R::NotNamespaceMember));

            let cf_rehome = NsCounterfactual {
                new_ns: &new_ns,
                rehome_ns: &[(legacy_primary, NsRef::New(0))],
                ..Default::default()
            };
            let s_rehome = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_rehome);
            assert_eq!(s_rehome.projected_owner(fn_decl), Ok(NsRef::Real(legacy_primary)));
            assert_eq!(s_rehome.projected_owner(var_decl), Ok(NsRef::Real(legacy_primary)));

            // Block-scope extern-only entities (even across opposite split openings)
            // have no ordinary namespace declaration -> NotNamespaceMember.
            let id =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let split_only = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                mason,
                &[],
            )
            .unwrap();
            for s in [&id, &split_only] {
                for d in only_fn_decls.iter().chain(&only_var_decls) {
                    assert_eq!(s.projected_owner(*d), Err(R::NotNamespaceMember));
                }
                assert_eq!(s.projected_ref_owner(only_fn_call), Err(R::NotNamespaceMember));
                assert_eq!(s.projected_ref_owner(only_var_ref), Err(R::NotNamespaceMember));
            }
        });
    }
}

/// Checks moving `encloser` alone (refused with `QualifierUnstable`), moving
/// `le` alone (refused with `QualifierUnstable`), keeping both (returns
/// `Real(legacy)`), and moving both together (returns `New(0)`) across every
/// declaration of `le`, including its block-scope `extern` declarations.
fn assert_counterfactual_encloser_cases(
    fe: &FrontEnd<'_, '_>,
    legacy_primary: DeclId,
    encloser: DeclId,
    le_decls: &[DeclId],
    le_ref: Option<WrittenRefId>,
) {
    assert!(le_decls.len() >= 2, "expected ordinary + block-scope extern decls for `le`");
    let ast = fe.ast;
    let pp = fe.pp.record().unwrap();
    let mason = ast.symbols().intern("mason");
    let new_ns = [NewNs { parent: NsRef::Real(ast.tu), name: mason, inline: false }];
    let ordinary_le = le_decls[0];

    let cf_move_encloser = NsCounterfactual {
        new_ns: &new_ns,
        remove: &[(NsRef::Real(legacy_primary), encloser)],
        add: &[(NsRef::New(0), encloser)],
        ..Default::default()
    };
    let s_move_encloser = RequalSession::new(ast, fe.sm, pp, &cf_move_encloser);
    for &d in le_decls {
        assert_eq!(s_move_encloser.projected_owner(d), Err(R::QualifierUnstable));
    }
    if let Some(row) = le_ref {
        assert_eq!(s_move_encloser.projected_ref_owner(row), Err(R::QualifierUnstable));
    }

    let cf_move_le = NsCounterfactual {
        new_ns: &new_ns,
        remove: &[(NsRef::Real(legacy_primary), ordinary_le)],
        add: &[(NsRef::New(0), ordinary_le)],
        ..Default::default()
    };
    let s_move_le = RequalSession::new(ast, fe.sm, pp, &cf_move_le);
    for &d in le_decls {
        assert_eq!(s_move_le.projected_owner(d), Err(R::QualifierUnstable));
    }
    if let Some(row) = le_ref {
        assert_eq!(s_move_le.projected_ref_owner(row), Err(R::QualifierUnstable));
    }

    let s_id = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
    for &d in le_decls {
        assert_eq!(s_id.projected_owner(d), Ok(NsRef::Real(legacy_primary)));
    }
    if let Some(row) = le_ref {
        assert_eq!(s_id.projected_ref_owner(row), Ok(NsRef::Real(legacy_primary)));
    }

    let cf_move_both = NsCounterfactual {
        new_ns: &new_ns,
        remove: &[
            (NsRef::Real(legacy_primary), ordinary_le),
            (NsRef::Real(legacy_primary), encloser),
        ],
        add: &[(NsRef::New(0), ordinary_le), (NsRef::New(0), encloser)],
        ..Default::default()
    };
    let s_move_both = RequalSession::new(ast, fe.sm, pp, &cf_move_both);
    for &d in le_decls {
        assert_eq!(s_move_both.projected_owner(d), Ok(NsRef::New(0)));
    }
    if let Some(row) = le_ref {
        assert_eq!(s_move_both.projected_ref_owner(row), Ok(NsRef::New(0)));
    }
}

/// Block-scope `extern` inside a function template moved via its
/// `FunctionTemplate` declaration ([basic.link]/6, [dcl.meaning.general]/3.5):
/// moving `FunctionTemplate tuser` alone fails closed with `QualifierUnstable`
/// for every `le` declaration (including the block-scope `extern`s), both
/// uninstantiated and instantiated, while keeping both on the same side
/// succeeds (verified with clang 19 & 22).
#[test]
fn block_scope_extern_counterfactual_function_template_encloser() {
    let uninst = concat!(
        "namespace legacy {\n",
        "  int le();\n",
        "  template<class T> int tuser() { extern int le(); return le(); }\n",
        "}\n",
    );
    let source = concat!(
        "namespace legacy {\n",
        "  int le() { return 17; }\n",
        "  template<class T> int tuser() { extern int le(); return le(); }\n",
        "}\n",
        "int call() { return legacy::tuser<int>() + legacy::le(); }\n",
    );
    let uninst_sources = Sources::new("", uninst);
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        uninst_sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let tuser = decl_by_name(fe, "tuser", DeclKind::FunctionTemplate)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            assert_counterfactual_encloser_cases(fe, legacy_primary, tuser, &le_decls, None);
        });
        sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let tuser = decl_by_name(fe, "tuser", DeclKind::FunctionTemplate)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            let le_call = ref_after(fe, source, "+ legacy::le()", "le", RefRole::Expr);
            assert_counterfactual_encloser_cases(
                fe,
                legacy_primary,
                tuser,
                &le_decls,
                Some(le_call),
            );

            let edited = source
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::", "::mason::");
            let program = format!("{edited}\nint main() {{ return call() == 34 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

/// Block-scope `extern` inside a lambda initializing a namespace-scope
/// variable or variable template ([basic.link]/6, [expr.prim.lambda.closure]):
/// resolving the closure through `Ast::closure_owner` catches moves of `lam`
/// and `VarTemplate vlam` and fails closed with `QualifierUnstable`, while
/// keeping both on the same side succeeds (verified with clang 19 & 22).
#[test]
fn block_scope_extern_counterfactual_lambda_var_and_var_template_encloser() {
    let var_src = concat!(
        "namespace legacy {\n",
        "  int le() { return 23; }\n",
        "  inline int (*lam)() = [] { extern int le(); return le(); };\n",
        "}\n",
        "int call() { return legacy::lam() + legacy::le(); }\n",
    );
    let var_sources = Sources::new("", var_src);
    let vtmpl_src = concat!(
        "namespace legacy {\n",
        "  int le() { return 29; }\n",
        "  template<class T> inline int (*vlam)() = [] { extern int le(); return le(); };\n",
        "}\n",
        "int call() { return legacy::vlam<int>() + legacy::le(); }\n",
    );
    let vtmpl_sources = Sources::new("", vtmpl_src);
    for compat in ["19", "22"] {
        var_sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let lam = decl_by_name(fe, "lam", DeclKind::Var)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            let le_call = ref_after(fe, var_src, "+ legacy::le()", "le", RefRole::Expr);
            assert_counterfactual_encloser_cases(fe, legacy_primary, lam, &le_decls, Some(le_call));

            let edited = var_src
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::", "::mason::");
            let program = format!("{edited}\nint main() {{ return call() == 46 ? 0 : 1; }}\n");
            clang(&var_sources, compat, &program, None);
        });
        vtmpl_sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let vlam = decl_by_name(fe, "vlam", DeclKind::VarTemplate)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            let le_call = ref_after(fe, vtmpl_src, "+ legacy::le()", "le", RefRole::Expr);
            assert_counterfactual_encloser_cases(
                fe,
                legacy_primary,
                vlam,
                &le_decls,
                Some(le_call),
            );

            let edited = vtmpl_src
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::", "::mason::");
            let program = format!("{edited}\nint main() {{ return call() == 58 ? 0 : 1; }}\n");
            clang(&vtmpl_sources, compat, &program, None);
        });
    }
}

/// Block-scope `extern` inside a class-template member function moved via its
/// `ClassTemplate` declaration ([basic.link]/6, [temp.mem.func]): moving
/// `ClassTemplate Box` alone fails closed with `QualifierUnstable` for every
/// `le` declaration, both uninstantiated and instantiated, while keeping both
/// on the same side succeeds (verified with clang 19 & 22).
#[test]
fn block_scope_extern_counterfactual_class_template_member_encloser() {
    let uninst = concat!(
        "namespace legacy {\n",
        "  int le();\n",
        "  template<class T> struct Box { int m() { extern int le(); return le(); } };\n",
        "}\n",
    );
    let source = concat!(
        "namespace legacy {\n",
        "  int le() { return 31; }\n",
        "  template<class T> struct Box {\n",
        "    int m() { extern int le(); return le(); }\n",
        "  };\n",
        "}\n",
        "int call() { return legacy::Box<int>().m() + legacy::le(); }\n",
    );
    let uninst_sources = Sources::new("", uninst);
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        uninst_sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let box_tmpl = decl_by_name(fe, "Box", DeclKind::ClassTemplate)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            assert_counterfactual_encloser_cases(fe, legacy_primary, box_tmpl, &le_decls, None);
        });
        sources.check(compat, |fe| {
            let legacy_primary = fe.ast.primary_context(opening_nth(fe, "legacy", 0));
            let box_tmpl = decl_by_name(fe, "Box", DeclKind::ClassTemplate)[0];
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            let le_call = ref_after(fe, source, "+ legacy::le()", "le", RefRole::Expr);
            assert_counterfactual_encloser_cases(
                fe,
                legacy_primary,
                box_tmpl,
                &le_decls,
                Some(le_call),
            );

            let edited = source
                .replacen("namespace legacy", "namespace mason", 1)
                .replace("legacy::", "::mason::");
            let program = format!("{edited}\nint main() {{ return call() == 62 ? 0 : 1; }}\n");
            clang(&sources, compat, &program, None);
        });
    }
}

/// Fail-closed rule for unresolvable block-scope `extern` enclosers under
/// explicit `NsCounterfactual` views: a closure whose `closure_owner` is the
/// enclosing namespace (e.g., inside `static_assert`) cannot be resolved to a
/// movable top-level namespace member, so `projected_owner` refuses with
/// `QualifierUnstable`.
#[test]
fn block_scope_extern_counterfactual_unresolvable_encloser_fails_closed() {
    let source = concat!(
        "namespace legacy {\n",
        "  int le();\n",
        "  static_assert(sizeof([] { extern int le(); return le(); }()) > 0);\n",
        "}\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            assert!(le_decls.len() >= 2, "expected ordinary + block-scope extern decls");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for d in le_decls {
                assert_eq!(session.projected_owner(d), Err(R::QualifierUnstable));
            }
        });
    }
}

/// Pinning test for conservative fail-closed refusal in split sessions when a
/// block-scope `extern` sits inside an out-of-line qualified definition at a
/// different lexical namespace (spec/ast.md §4.3.1): moving the opening with
/// `with_retained_openings` returns `Err(QualifierUnstable)`, while identity
/// returns `Ok(Real(legacy))`.
#[test]
fn block_scope_extern_out_of_line_qualified_def_split_fails_closed() {
    let source = concat!(
        "namespace legacy { int le(); int user(); }\n",
        "namespace legacy { int stayed(); }\n",
        "int legacy::user() { extern int le(); return le(); }\n",
    );
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mason = ast.symbols().intern("mason");
            let op0 = opening_nth(fe, "legacy", 0);
            let legacy_primary = ast.primary_context(op0);
            let le_decls = decl_by_name(fe, "le", DeclKind::Function);
            assert!(le_decls.len() >= 2, "expected ordinary + block-scope extern decls");

            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op0],
                mason,
                &[],
            )
            .unwrap();
            for &d in &le_decls {
                assert_eq!(split.projected_owner(d), Err(R::QualifierUnstable));
            }

            let id =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for &d in &le_decls {
                assert_eq!(id.projected_owner(d), Ok(NsRef::Real(legacy_primary)));
            }
        });
    }
}
