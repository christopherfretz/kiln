//! Whole-opening inline namespace consistency across split sides
//! (`[namespace.def]/5`, WP-5235).
//!
//! Every in-place split (cut or whole-opening) must refuse when either
//! projected side (moved or retained) of an originally-inline namespace starts
//! at a non-inline opening, while continuing to certify whole-opening splits
//! where every populated side starts inline or where the namespace is
//! non-inline.

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef, NsViewError, SplitSegment};
use kiln_driver::{OpeningWrapSegment, RequalReason, RequalSession, SplitSide, respell_admissible};

use super::member::clang;
use super::*;

fn moved_seg(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn find_opening_by_name(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(sym))
        .nth(nth)
        .unwrap_or_else(|| panic!("missing opening #{nth} of {name}"))
        .decl
}

fn find_fn(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == DeclKind::Function && decl.name().as_ident() == Some(sym)
        })
        .unwrap_or_else(|| panic!("missing function {name}"))
}

fn find_expr_after(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, prefix: &str) -> WrittenRefId {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + prefix.len();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Expr && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing Expr row at {needle:?} + {prefix:?}"))
}

/// `[namespace.def]/5`: moving the first `inline namespace v1` opening via a
/// whole-opening split (no cuts) leaves a later non-inline `namespace v1 {`
/// reopening first on the retained side, which would drop inline-ness on
/// `legacy::v1` and break unedited `legacy::c()`. Must refuse in both
/// `with_split_segments`, `with_retained_openings`, and `NamespaceLookupAt`.
#[test]
fn whole_opening_move_leaving_non_inline_retained_reopening_refuses() {
    const SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 1; } } }
namespace legacy { namespace v1 { int c() { return 3; } } int x() { return 0; } }
int use_c() { return legacy::c(); }
";
    const CXX20_SRC: &str = "\
namespace legacy::inline v1 { int a() { return 1; } }
namespace legacy::v1 { int c() { return 3; } }
int use_c() { return legacy::c(); }
";

    let sources = Sources::new("", SRC);
    let cxx20_sources = Sources::new("", CXX20_SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let v1_1 = find_opening_by_name(fe, "v1", 1);

            let seg_err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[moved_seg(root0)],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(seg_err.decl, Some(v1_1), "c{compat}: with_split_segments");
            assert_eq!(seg_err.reason, RequalReason::NoEvidence, "c{compat}");

            assert_eq!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root0],
                    acme,
                    &[],
                )
                .unwrap_err(),
                RequalReason::NoEvidence,
                "c{compat}: with_retained_openings"
            );

            assert_eq!(
                NamespaceLookupAt::with_split_segments(
                    ast,
                    fe.sm,
                    &[SplitSegment {
                        opening: root0,
                        start: None,
                        end: None,
                        side: SplitSide::Moved,
                    }],
                    acme,
                    &[],
                )
                .unwrap_err(),
                NsViewError::Unanswerable(v1_1),
                "c{compat}: NamespaceLookupAt::with_split_segments"
            );

            // Negative oracle: renaming opening #0 makes retained `legacy::v1`
            // non-inline, so unedited `legacy::c()` fails to compile on Clang 19/22.
            let edited = format!(
                "{}\nint main() {{ return use_c() - 3; }}\n",
                SRC.replacen("namespace legacy", "namespace acme", 1),
            );
            clang(&sources, compat, &edited, Some("no member named 'c' in namespace 'legacy'"));
        });

        cxx20_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let v1_1 = find_opening_by_name(fe, "v1", 1);

            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[moved_seg(root0)],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_1), "c{compat}: C++20 nested inline");
            assert_eq!(err.reason, RequalReason::NoEvidence, "c{compat}");

            let edited = format!(
                "{}\nint main() {{ return use_c() - 3; }}\n",
                CXX20_SRC.replacen("namespace legacy::inline v1", "namespace acme::inline v1", 1),
            );
            clang(
                &cxx20_sources,
                compat,
                &edited,
                Some("no member named 'c' in namespace 'legacy'"),
            );
        });
    }
}

/// `[namespace.def]/5`: symmetric whole-opening split moving the non-inline
/// second opening while leaving the inline first opening retained must also
/// refuse because the moved side (`acme::v1`) starts at a non-inline opening.
#[test]
fn whole_opening_move_of_non_inline_reopening_refuses() {
    const SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 1; } } }
namespace legacy { namespace v1 { int c() { return 3; } } int x() { return 0; } }
int use_all() { return legacy::a() + legacy::c(); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root1 = find_opening_by_name(fe, "legacy", 1);
            let v1_1 = find_opening_by_name(fe, "v1", 1);

            let seg_err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root1],
                &[moved_seg(root1)],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(seg_err.decl, Some(v1_1), "c{compat}: with_split_segments");
            assert_eq!(seg_err.reason, RequalReason::NoEvidence, "c{compat}");

            assert_eq!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root1],
                    acme,
                    &[],
                )
                .unwrap_err(),
                RequalReason::NoEvidence,
                "c{compat}: with_retained_openings"
            );

            // Negative oracle: renaming opening #1 leaves `acme::v1` non-inline,
            // so `acme::c()` fails to compile on Clang 19/22.
            let second_pos = SRC.rfind("namespace legacy").unwrap();
            let edited = format!(
                "{}{}\nint main() {{ return use_all() - 4; }}\n",
                &SRC[..second_pos],
                SRC[second_pos..]
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::c()", "acme::c()"),
            );
            clang(&sources, compat, &edited, Some("no member named 'c' in namespace 'acme'"));
        });
    }
}

/// `[namespace.def]/5` positive control: whole-opening split where BOTH sides
/// start `inline` (including a later non-inline reopening on a side that
/// already started `inline`) certifies and executes on Clang 19 & 22.
#[test]
fn whole_opening_both_sides_inline_certifies_and_runs() {
    const BOTH_INLINE_SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 1; } } }
namespace legacy { inline namespace v1 { int c() { return 3; } } int x() { return 0; } }
namespace legacy { namespace v1 { int d() { return 4; } } }
int use_all() { return legacy::a() + legacy::c() + legacy::d(); }
";
    let both_sources = Sources::new("", BOTH_INLINE_SRC);

    for compat in ["19", "22"] {
        both_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);

            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[moved_seg(root0)],
                acme,
                &[],
            )
            .unwrap();
            assert!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root0],
                    acme,
                    &[],
                )
                .is_ok()
            );

            let moved_owner = session.projected_owner(find_fn(fe, "a")).unwrap();
            let retained_owner = session.projected_owner(find_fn(fe, "c")).unwrap();
            let later_retained_owner = session.projected_owner(find_fn(fe, "d")).unwrap();
            assert_eq!(retained_owner, later_retained_owner);
            let moved_meta = session.projected_namespace(moved_owner).unwrap();
            let retained_meta = session.projected_namespace(retained_owner).unwrap();
            assert!(matches!(moved_owner, NsRef::New(_)) && moved_meta.inline);
            assert!(matches!(retained_owner, NsRef::Real(_)) && retained_meta.inline);

            let acme_ns = moved_meta.parent.unwrap();
            let call_a = find_expr_after(fe, BOTH_INLINE_SRC, "legacy::a()", "legacy::");
            let call_c = find_expr_after(fe, BOTH_INLINE_SRC, "legacy::c()", "legacy::");
            let call_d = find_expr_after(fe, BOTH_INLINE_SRC, "legacy::d()", "legacy::");
            assert_eq!(respell_admissible(&session, call_a, 1, acme_ns, false), Ok(vec![acme]));
            assert_eq!(
                respell_admissible(&session, call_c, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );
            assert_eq!(
                respell_admissible(&session, call_d, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );

            let edited = format!(
                "{}\nint main() {{ return use_all() - 8; }}\n",
                BOTH_INLINE_SRC
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::a()", "acme::a()"),
            );
            clang(&both_sources, compat, &edited, None);
        });
    }
}

/// `[namespace.def]/5` positive controls:
/// 1. Whole-opening split where only ONE side has openings of the inline
///    namespace (starting `inline`) certifies and executes on Clang 19 & 22.
/// 2. Whole-opening split of a non-inline namespace certifies and executes on
///    Clang 19 & 22.
#[test]
fn whole_opening_one_side_inline_and_non_inline_certify_and_run() {
    const ONE_SIDE_INLINE_SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 2; } } }
namespace legacy { int keep() { return 5; } }
int use_all() { return legacy::a() + legacy::keep(); }
";
    const NON_INLINE_SRC: &str = "\
namespace legacy { namespace v1 { int a() { return 6; } } }
namespace legacy { namespace v1 { int c() { return 7; } } }
int use_all() { return legacy::v1::a() + legacy::v1::c(); }
";

    let one_side_sources = Sources::new("", ONE_SIDE_INLINE_SRC);
    let non_inline_sources = Sources::new("", NON_INLINE_SRC);

    for compat in ["19", "22"] {
        one_side_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let root1 = find_opening_by_name(fe, "legacy", 1);

            // Only moved side has `inline namespace v1`.
            let s_move = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[moved_seg(root0)],
                acme,
                &[],
            )
            .unwrap();
            let moved_v1 = s_move.projected_owner(find_fn(fe, "a")).unwrap();
            assert!(
                matches!(moved_v1, NsRef::New(_))
                    && s_move.projected_namespace(moved_v1).unwrap().inline
            );
            let edited_move = format!(
                "{}\nint main() {{ return use_all() - 7; }}\n",
                ONE_SIDE_INLINE_SRC
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::a()", "acme::a()"),
            );
            clang(&one_side_sources, compat, &edited_move, None);

            // Only retained side has `inline namespace v1`.
            let s_keep = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root1],
                &[moved_seg(root1)],
                acme,
                &[],
            )
            .unwrap();
            let kept_v1 = s_keep.projected_owner(find_fn(fe, "a")).unwrap();
            assert!(
                matches!(kept_v1, NsRef::Real(_))
                    && s_keep.projected_namespace(kept_v1).unwrap().inline
            );
            let second_pos = ONE_SIDE_INLINE_SRC.rfind("namespace legacy").unwrap();
            let edited_keep = format!(
                "{}{}\nint main() {{ return use_all() - 7; }}\n",
                &ONE_SIDE_INLINE_SRC[..second_pos],
                ONE_SIDE_INLINE_SRC[second_pos..]
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::keep()", "acme::keep()"),
            );
            clang(&one_side_sources, compat, &edited_keep, None);
        });

        non_inline_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);

            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[moved_seg(root0)],
                acme,
                &[],
            )
            .unwrap();
            let moved_v1 = session.projected_owner(find_fn(fe, "a")).unwrap();
            let retained_v1 = session.projected_owner(find_fn(fe, "c")).unwrap();
            assert!(!session.projected_namespace(moved_v1).unwrap().inline);
            assert!(!session.projected_namespace(retained_v1).unwrap().inline);

            let edited = format!(
                "{}\nint main() {{ return use_all() - 13; }}\n",
                NON_INLINE_SRC
                    .replacen("namespace legacy", "namespace acme", 1)
                    .replace("legacy::v1::a()", "acme::v1::a()"),
            );
            clang(&non_inline_sources, compat, &edited, None);
        });
    }
}
