//! Split-session overload-set precision for namespace-scope function and
//! function-template declarative references (`[dcl.meaning.general]/2`,
//! `[namespace.memdef]/2`, `[basic.lookup.qual]`, `[temp.expl.spec]`,
//! `[class.friend]`; WP-5205).

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{
    NsCounterfactual, NsRef, SplitRedeclaration, SplitRedeclarations, SplitSide,
    split_decl_file_spans,
};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    AddedUsingDirective, BoundarySide, MemberDeclaratorForm, OpeningWrapSegment, RequalReason,
    RequalSession, requal_admissible, respell_admissible, respell_admissible_projected,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
};
use kiln_source::{Loc, Span};

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

use super::member::clang;
use super::*;

fn loc_in(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(
        source.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + prefix.len(),
    )
    .unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn ref_in(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let target = loc_in(fe, source, needle, prefix);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            let lo = fe.sm.expansion_loc(r.range.lo);
            (r.role == role && fe.sm.offset_of(lo) == fe.sm.offset_of(target)).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row for {needle:?}"))
}

fn decls_named(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> Vec<DeclId> {
    let sym = fe.ast.symbols().intern(name);
    let mut out: Vec<_> = fe
        .ast
        .decls
        .ids()
        .filter(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == kind && decl.name().as_ident() == Some(sym)
        })
        .collect();
    out.sort_by(|&a, &b| {
        let la = fe.sm.expansion_loc(fe.ast.decls.get(a).loc());
        let lb = fe.sm.expansion_loc(fe.ast.decls.get(b).loc());
        kiln_ast::decl_order::tu_cmp(fe.sm, la, lb)
    });
    out
}

fn entry_for(fe: &FrontEnd<'_, '_>, decl: DeclId, side: SplitSide) -> SplitRedeclaration {
    let (lo, hi) = split_decl_file_spans(fe.ast, fe.sm, decl)
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| panic!("missing split_decl_file_spans for {decl:?}"));
    SplitRedeclaration { decl, span: Span::new(lo, hi), side }
}

fn cut_two_segments<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    cut_needle: &str,
    first_side: SplitSide,
    second_side: SplitSide,
) -> RequalSession<'a, 'static> {
    let op = opening(fe, "main.cpp", "legacy");
    let cut = loc_in(fe, src, cut_needle, "");
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: second_side },
    ];
    let acme = fe.ast.symbols().intern("acme");
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        acme,
        &[],
    )
    .unwrap()
}

fn assert_staying_redecl(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    (stay_row, stay_nns): (WrittenRefId, WrittenRefId),
    tag: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
    let acme_ns = NsRef::New(0);
    let legacy = ast.symbols().intern("legacy");

    assert_eq!(session.projected_ref_owner(stay_row), Ok(legacy_ns), "{tag}");
    assert_eq!(respell_admissible(session, stay_row, 0, tu, false), Ok(vec![]), "{tag}");
    assert_eq!(respell_admissible(session, stay_row, 0, tu, true), Ok(vec![]), "{tag}");
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible(session, stay_row, 1, legacy_ns, rooted),
            Ok(vec![legacy]),
            "{tag} rooted={rooted}"
        );
        assert_eq!(
            respell_admissible_projected(session, stay_row, 1, rooted),
            Ok(vec![legacy]),
            "{tag} rooted={rooted}"
        );
        assert_eq!(
            respell_admissible(session, stay_row, 1, acme_ns, rooted),
            Err(R::QualifierUnstable),
            "{tag}: staying row must refuse moved target (rooted={rooted})"
        );
    }
    assert_eq!(respell_admissible(session, stay_nns, 0, tu, false), Ok(vec![]), "{tag}");
    assert_eq!(
        session.split_ref_redeclarations(stay_row),
        Ok(SplitRedeclarations::Opposite(vec![])),
        "{tag}"
    );
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(session, stay_row, 1, legacy_ns, form)
            .unwrap_or_else(|e| panic!("{tag} stay {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![legacy]);
    }
}

fn assert_moving_redecl(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    (move_row, move_nns): (WrittenRefId, WrittenRefId),
    tag: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
    let acme_ns = NsRef::New(0);
    let acme = ast.symbols().intern("acme");

    assert_eq!(session.projected_ref_owner(move_row), Ok(acme_ns), "{tag}");
    assert_eq!(respell_admissible(session, move_row, 0, tu, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible(session, move_row, 0, tu, true), Err(R::QualifierUnstable));
    assert_eq!(
        respell_admissible(session, move_row, 1, legacy_ns, false),
        Err(R::QualifierUnstable),
        "{tag}: moving row to legacy must refuse"
    );
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible(session, move_row, 1, acme_ns, rooted),
            Ok(vec![acme]),
            "{tag} rooted={rooted}"
        );
        assert_eq!(
            respell_admissible_projected(session, move_row, 1, rooted),
            Ok(vec![acme]),
            "{tag} rooted={rooted}"
        );
    }
    assert_eq!(
        respell_admissible(session, move_nns, 0, tu, false),
        Err(R::QualifierUnstable),
        "{tag}: stale NNS row of moving declarator must refuse"
    );
    assert_eq!(
        session.split_ref_redeclarations(move_row),
        Ok(SplitRedeclarations::Opposite(vec![])),
        "{tag}"
    );
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(session, move_row, 1, acme_ns, form)
            .unwrap_or_else(|e| panic!("{tag} move {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme]);
    }
}

/// Exact repro: distinct overloads `ov(int)` and `ov(double)` divided by a
/// split-segment cut certify both the staying out-of-line definition
/// (`legacy::ov(int)`) and the moving out-of-line definition
/// (`acme::ov(double)`), in both split orientations, rooted and unrooted, at
/// compat 19 and 22, and the edited C++ compiles and runs under clang 19 & 22.
#[test]
fn split_distinct_overloads_out_of_line_defs_certify_and_run() {
    const SRC: &str = "\
namespace legacy {
  int ov(int);
  int pad = 1;
  int ov(double);
}
int legacy::ov(int) { return 1; }
int legacy::ov(double) { return 2; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ov_int = ref_in(fe, SRC, "legacy::ov(int)", "legacy::", RefRole::Redecl);
            let ov_dbl = ref_in(fe, SRC, "legacy::ov(double)", "legacy::", RefRole::Redecl);
            let nns_int = ref_in(fe, SRC, "legacy::ov(int)", "", RefRole::Nns);
            let nns_dbl = ref_in(fe, SRC, "legacy::ov(double)", "", RefRole::Nns);

            let s_a =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);
            assert_staying_redecl(&s_a, fe, (ov_int, nns_int), &format!("c{compat} dir-a"));
            assert_moving_redecl(&s_a, fe, (ov_dbl, nns_dbl), &format!("c{compat} dir-a"));

            let s_b =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Moved, SplitSide::Retained);
            assert_staying_redecl(&s_b, fe, (ov_dbl, nns_dbl), &format!("c{compat} dir-b"));
            assert_moving_redecl(&s_b, fe, (ov_int, nns_int), &format!("c{compat} dir-b"));
        });

        let edited_unrooted = "\
namespace legacy {
  int ov(int);
}
namespace acme {
  int pad = 1;
  int ov(double);
}
int legacy::ov(int) { return 1; }
int acme::ov(double) { return 2; }
int main() { return (legacy::ov(0) == 1 && acme::ov(0.0) == 2) ? 0 : 1; }
";
        let edited_rooted = "\
namespace legacy {
  int ov(int);
}
namespace acme {
  int pad = 1;
  int ov(double);
}
int ::legacy::ov(int) { return 1; }
int ::acme::ov(double) { return 2; }
int main() { return (legacy::ov(0) == 1 && acme::ov(0.0) == 2) ? 0 : 1; }
";
        clang(&sources, compat, edited_unrooted, None);
        clang(&sources, compat, edited_rooted, None);
    }
}

fn assert_template_and_overload_rows(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    (tmpl_target, dbl_target): (NsRef, NsRef),
    tag: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
    let legacy = ast.symbols().intern("legacy");
    let acme = ast.symbols().intern("acme");
    let sym_for = |ns| if ns == legacy_ns { legacy } else { acme };

    let tmpl_def = ref_in(fe, src, "legacy::f(T x)", "legacy::", RefRole::Redecl);
    let tmpl_spec = ref_in(fe, src, "legacy::f<int>(int x)", "legacy::", RefRole::SpecTarget);
    let tmpl_inst = ref_in(fe, src, "legacy::f<long>(long);", "legacy::", RefRole::SpecTarget);
    let tmpl_friend =
        ref_in(fe, src, "friend int legacy::f(T);", "friend int legacy::", RefRole::Elaborated);
    let dbl_def = ref_in(fe, src, "legacy::f(double x)", "legacy::", RefRole::Redecl);
    let dbl_friend = ref_in(
        fe,
        src,
        "friend int legacy::f(double);",
        "friend int legacy::",
        RefRole::Elaborated,
    );

    for (row, target, other, name) in [
        (tmpl_def, tmpl_target, dbl_target, "tmpl_def"),
        (tmpl_spec, tmpl_target, dbl_target, "tmpl_spec"),
        (tmpl_inst, tmpl_target, dbl_target, "tmpl_inst"),
        (tmpl_friend, tmpl_target, dbl_target, "tmpl_friend"),
        (dbl_def, dbl_target, tmpl_target, "dbl_def"),
        (dbl_friend, dbl_target, tmpl_target, "dbl_friend"),
    ] {
        let sym = sym_for(target);
        assert_eq!(session.projected_ref_owner(row), Ok(target), "{tag} {name}: owner");
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(session, row, 1, target, rooted),
                Ok(vec![sym]),
                "{tag} {name} rooted={rooted}: target"
            );
            assert_eq!(
                respell_admissible_projected(session, row, 1, rooted),
                Ok(vec![sym]),
                "{tag} {name} rooted={rooted}: projected"
            );
            assert_eq!(
                respell_admissible(session, row, 1, other, rooted),
                Err(R::QualifierUnstable),
                "{tag} {name} rooted={rooted}: opposite must refuse"
            );
        }
        let expected_unchanged =
            if target == legacy_ns { Ok(vec![]) } else { Err(R::QualifierUnstable) };
        assert_eq!(
            respell_admissible(session, row, 0, tu, false),
            expected_unchanged,
            "{tag} {name}: unchanged"
        );
    }
}

/// Function template + non-template overload divided by a split-segment cut:
/// out-of-line definitions (`RefRole::Redecl`), explicit specialization and
/// explicit instantiation (`RefRole::SpecTarget`), and qualified friend
/// declarations (`RefRole::Elaborated`) all certify on their own side and
/// refuse the opposite side, in both split orientations, and run cleanly under
/// clang 19 & 22.
#[test]
fn split_function_template_and_nontemplate_overload_certify_and_run() {
    const SRC: &str = "\
namespace legacy {
  template <class T> int f(T);
  int pad = 1;
  int f(double);
}
class FriendBox {
  int secret = 5;
  template <class T> friend int legacy::f(T);
  friend int legacy::f(double);
};
template <class T> int legacy::f(T x) { FriendBox b; return b.secret + int(x); }
template <> int legacy::f<int>(int x) { FriendBox b; return b.secret + x + 100; }
template int legacy::f<long>(long);
int legacy::f(double x) { FriendBox b; return b.secret + int(x) + 20; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let legacy_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let acme_ns = NsRef::New(0);

            let s_a =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);
            assert_template_and_overload_rows(
                &s_a,
                fe,
                SRC,
                (legacy_ns, acme_ns),
                &format!("c{compat} dir-a"),
            );

            let s_b =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Moved, SplitSide::Retained);
            assert_template_and_overload_rows(
                &s_b,
                fe,
                SRC,
                (acme_ns, legacy_ns),
                &format!("c{compat} dir-b"),
            );
        });

        let edited_a = "\
namespace legacy {
  template <class T> int f(T);
}
namespace acme {
  int pad = 1;
  int f(double);
}
class FriendBox {
  int secret = 5;
  template <class T> friend int legacy::f(T);
  friend int acme::f(double);
};
template <class T> int legacy::f(T x) { FriendBox b; return b.secret + int(x); }
template <> int legacy::f<int>(int x) { FriendBox b; return b.secret + x + 100; }
template int legacy::f<long>(long);
int acme::f(double x) { FriendBox b; return b.secret + int(x) + 20; }
int main() {
  return (legacy::f(1) == 106 && legacy::f(2L) == 7 && acme::f(2.5) == 27) ? 0 : 1;
}
";
        let edited_b = "\
namespace acme {
  template <class T> int f(T);
}
namespace legacy {
  int pad = 1;
  int f(double);
}
class FriendBox {
  int secret = 5;
  template <class T> friend int acme::f(T);
  friend int legacy::f(double);
};
template <class T> int acme::f(T x) { FriendBox b; return b.secret + int(x); }
template <> int acme::f<int>(int x) { FriendBox b; return b.secret + x + 100; }
template int acme::f<long>(long);
int legacy::f(double x) { FriendBox b; return b.secret + int(x) + 20; }
int main() {
  return (acme::f(1) == 106 && acme::f(2L) == 7 && legacy::f(2.5) == 27) ? 0 : 1;
}
";
        clang(&sources, compat, edited_a, None);
        clang(&sources, compat, edited_b, None);
    }
}

/// Negative 1: same-signature redeclaration on both sides of the cut
/// (`int ov(int);` retained AND `int ov(int);` moved) MUST stay refused with
/// `QualifierUnstable`, and `split_ref_redeclarations` / `split_redeclarations`
/// continue to report the opposite-side redeclaration(s).
#[test]
fn same_signature_redeclaration_across_cut_stays_refused_and_reports_opposite() {
    const SRC: &str = "\
namespace legacy {
  int ov(int);
  int pad = 1;
  int ov(int);
}
int legacy::ov(int) { return 1; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let acme_ns = NsRef::New(0);
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            let ov_decls = decls_named(fe, "ov", DeclKind::Function);
            assert_eq!(ov_decls.len(), 3, "c{compat}: 2 in-ns decls + 1 out-of-line def");
            let (d_ret, d_mov, _d_def) = (ov_decls[0], ov_decls[1], ov_decls[2]);
            let ret_entry = entry_for(fe, d_ret, SplitSide::Retained);
            let mov_entry = entry_for(fe, d_mov, SplitSide::Moved);

            let ov_def = ref_in(fe, SRC, "legacy::ov(int)", "legacy::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, ov_def, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, ov_def, 1, legacy_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, ov_def, 1, acme_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&session, ov_def, 1, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                session.split_ref_redeclarations(ov_def),
                Ok(SplitRedeclarations::Opposite(vec![ret_entry, mov_entry]))
            );
            assert_eq!(
                session.split_redeclarations(d_ret),
                Ok(SplitRedeclarations::Opposite(vec![mov_entry]))
            );
            assert_eq!(
                session.split_redeclarations(d_mov),
                Ok(SplitRedeclarations::Opposite(vec![ret_entry]))
            );
        });
    }
}

fn check_call_site_soundness(fe: &FrontEnd<'_, '_>, src: &str, compat: &str) {
    let ast = fe.ast;
    let op = opening(fe, "main.cpp", "legacy");
    let cut1 = loc_in(fe, src, "  int pad = 1;", "");
    let cut2 = loc_in(fe, src, "  int pad2 = 2;", "");
    let acme = ast.symbols().intern("acme");
    let legacy = ast.symbols().intern("legacy");
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(op));
    let acme_ns = NsRef::New(0);

    let session = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &[
            OpeningWrapSegment {
                opening: op,
                start: None,
                end: Some(cut1),
                side: SplitSide::Retained,
            },
            OpeningWrapSegment {
                opening: op,
                start: Some(cut1),
                end: Some(cut2),
                side: SplitSide::Moved,
            },
            OpeningWrapSegment {
                opening: op,
                start: Some(cut2),
                end: None,
                side: SplitSide::Retained,
            },
        ],
        acme,
        &[],
    )
    .unwrap();

    let ret_dbl = ref_in(
        fe,
        src,
        "call_ret_dbl() { return ov(1.5);",
        "call_ret_dbl() { return ",
        RefRole::Expr,
    );
    assert_eq!(
        respell_admissible(&session, ret_dbl, 0, tu, false),
        Err(R::QualifierUnstable),
        "c{compat}: unqualified ov(1.5) in retained segment must refuse"
    );
    assert_eq!(requal_admissible(&session, ret_dbl, acme_ns, false), Ok(vec![acme]));
    assert_eq!(requal_admissible(&session, ret_dbl, acme_ns, true), Ok(vec![acme]));

    let ret_int = ref_in(
        fe,
        src,
        "call_ret_int() { return ov(1);",
        "call_ret_int() { return ",
        RefRole::Expr,
    );
    assert_eq!(respell_admissible(&session, ret_int, 0, tu, false), Ok(vec![]));
    assert_eq!(requal_admissible(&session, ret_int, acme_ns, false), Err(R::QualifierUnstable));

    let mov_int = ref_in(
        fe,
        src,
        "call_mov_int() { return ov(1);",
        "call_mov_int() { return ",
        RefRole::Expr,
    );
    assert_eq!(
        respell_admissible(&session, mov_int, 0, tu, false),
        Err(R::QualifierUnstable),
        "c{compat}: unqualified ov(1) in moved segment must refuse"
    );
    assert_eq!(requal_admissible(&session, mov_int, legacy_ns, false), Ok(vec![legacy]));

    let mov_dbl = ref_in(
        fe,
        src,
        "call_mov_dbl() { return ov(1.5);",
        "call_mov_dbl() { return ",
        RefRole::Expr,
    );
    assert_eq!(respell_admissible(&session, mov_dbl, 0, tu, false), Ok(vec![]));

    let addr_ret = ref_in(fe, src, "return &ov;", "return &", RefRole::Expr);
    assert_eq!(respell_admissible(&session, addr_ret, 0, tu, false), Err(R::QualifierUnstable));

    let tu_dbl = ref_in(fe, src, "legacy::ov(1.5)", "legacy::", RefRole::Expr);
    let tu_int = ref_in(fe, src, "legacy::ov(1)", "legacy::", RefRole::Expr);
    assert_eq!(respell_admissible(&session, tu_dbl, 0, tu, false), Err(R::QualifierUnstable));
    // WP-5202: qualified direct call callees project to their selected overload's
    // namespace while still refusing unchanged `legacy::ov(1.5)`.
    assert_eq!(session.projected_ref_owner(tu_dbl), Ok(acme_ns));
    assert_eq!(respell_admissible_projected(&session, tu_dbl, 1, false), Ok(vec![acme]));
    assert_eq!(session.projected_ref_owner(tu_int), Ok(legacy_ns));
    assert_eq!(respell_admissible_projected(&session, tu_int, 1, false), Ok(vec![legacy]));
}

/// Negative 2 (critical soundness check): call sites and non-callee uses of
/// split overloads never certify an edit that silently changes overload
/// resolution (for example, `ov(1.5)` staying unqualified in `legacy` after
/// `ov(double)` moves to `acme`, which would silently convert `1.5` to `int`
/// and flip `2 -> 1`, or `ov(1)` staying unqualified in `acme`, which would
/// flip `1 -> 2`). Qualifying each call to its winning overload's namespace
/// certifies and preserves runtime behavior under clang 19 & 22.
#[test]
fn call_site_resolution_change_stays_sound_and_runs() {
    const SRC: &str = "\
namespace legacy {
  int ov(int);
  int pad = 1;
  int ov(double);
  int call_mov_int() { return ov(1); }
  int call_mov_dbl() { return ov(1.5); }
  int pad2 = 2;
  int call_ret_dbl() { return ov(1.5); }
  int call_ret_int() { return ov(1); }
  int (*addr_ret())(int) { return &ov; }
}
int legacy::ov(int) { return 1; }
int legacy::ov(double) { return 2; }
int call_tu_dbl() { return legacy::ov(1.5); }
int call_tu_int() { return legacy::ov(1); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| check_call_site_soundness(fe, SRC, compat));

        let edited = "\
namespace legacy {
  int ov(int);
}
namespace acme {
  int pad = 1;
  int ov(double);
  int call_mov_int() { return legacy::ov(1); }
  int call_mov_dbl() { return ov(1.5); }
}
namespace legacy {
  int pad2 = 2;
  int call_ret_dbl() { return acme::ov(1.5); }
  int call_ret_int() { return ov(1); }
}
int legacy::ov(int) { return 1; }
int acme::ov(double) { return 2; }
int main() {
  return (legacy::call_ret_dbl() == 2
       && legacy::call_ret_int() == 1
       && acme::call_mov_int() == 1
       && acme::call_mov_dbl() == 2) ? 0 : 1;
}
";
        clang(&sources, compat, edited, None);
    }
}

fn check_split_foreign_target_refuses(compat: &str) {
    let src = "\
namespace extra {
  int ov(double foreign_param);
}
namespace legacy {
  int ov(int);
  int pad = 1;
  int ov(double);
}
int legacy::ov(int) { return 1; }
int legacy::ov(double) { return 2; }
";
    Sources::new("", src).check(compat, |fe| {
        let ast = fe.ast;
        let extra_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "extra")));
        let extra_sym = ast.symbols().intern("extra");
        let acme_sym = ast.symbols().intern("acme");
        let session =
            cut_two_segments(fe, src, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

        let ov_dbl = ref_in(fe, src, "legacy::ov(double)", "legacy::", RefRole::Redecl);
        assert_eq!(
            respell_admissible(&session, ov_dbl, 1, extra_ns, false),
            Err(R::QualifierUnstable),
            "c{compat}: targeting namespace with foreign matching declaration must refuse"
        );

        let op = opening(fe, "main.cpp", "legacy");
        let cut1 = loc_in(fe, src, "  int pad = 1;", "");
        let cut2 = loc_in(fe, src, "  int ov(double);", "");
        let udir_path = [extra_sym];
        let added = [AddedUsingDirective {
            at: cut1,
            written: &udir_path,
            rooted: true,
            target: &udir_path,
            guard: false,
            at_boundary: Some(BoundarySide::StartsSegment),
        }];
        let udir_session = RequalSession::with_split_segments(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[op],
            &[
                OpeningWrapSegment {
                    opening: op,
                    start: None,
                    end: Some(cut1),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: op,
                    start: Some(cut1),
                    end: Some(cut2),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: op,
                    start: Some(cut2),
                    end: None,
                    side: SplitSide::Retained,
                },
            ],
            acme_sym,
            &added,
        )
        .unwrap();
        assert_eq!(
            respell_admissible(&udir_session, ov_dbl, 1, NsRef::New(0), false),
            Err(R::QualifierUnstable),
            "c{compat}: added using-directive bringing foreign declaration must refuse"
        );
    });
}

fn check_counterfactual_conflict_and_deduced_spec(compat: &str) {
    let cf_src = "\
namespace D {
  int ov(int);
}
namespace N {
  int ov(int);
  int ov(double);
  /*P*/
}
int N::ov(int) { return 1; }
";
    Sources::new("", cf_src).check(compat, |fe| {
        let ast = fe.ast;
        let n_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "N")));
        let ov_decls = decls_named(fe, "ov", DeclKind::Function);
        assert_eq!(ov_decls.len(), 4, "c{compat}: expected 4 ov decls");
        let d_ov_int = ov_decls[0];
        let paste_loc = loc_in(fe, cf_src, "/*P*/", "");
        let def_row = ref_in(fe, cf_src, "N::ov(int) { return 1; }", "N::", RefRole::Redecl);

        let bad_cf = NsCounterfactual { add: &[(n_ns, d_ov_int)], ..NsCounterfactual::NONE };
        let bad_places = [(d_ov_int, paste_loc)];
        let bad_session = RequalSession::with_placements(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &bad_cf,
            &bad_places,
        )
        .unwrap();
        assert_eq!(
            respell_admissible(&bad_session, def_row, 1, n_ns, false),
            Err(R::NoEvidence),
            "c{compat}: conflicting addition must refuse"
        );
    });

    let spec_src = "\
namespace legacy {
  template <class T> int f(T) { return 1; }
  int pad = 1;
  template <class T> int f(T*) { return 2; }
}
template <> int legacy::f(int*) { return 20; }
";
    let spec_sources = Sources::new("", spec_src);
    spec_sources.check(compat, |fe| {
        let ast = fe.ast;
        let tu = NsRef::Real(ast.tu);
        let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
        let acme_ns = NsRef::New(0);
        let acme = ast.symbols().intern("acme");
        let session =
            cut_two_segments(fe, spec_src, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

        let spec_row = ref_in(fe, spec_src, "legacy::f(int*)", "legacy::", RefRole::SpecTarget);
        assert_eq!(
            respell_admissible(&session, spec_row, 0, tu, false),
            Err(R::QualifierUnstable),
            "c{compat}: stale legacy::f(int*) must refuse"
        );
        assert_eq!(
            respell_admissible(&session, spec_row, 1, legacy_ns, false),
            Err(R::QualifierUnstable),
            "c{compat}: legacy::f(int*) to legacy must refuse"
        );
        assert_eq!(
            respell_admissible(&session, spec_row, 1, acme_ns, false),
            Ok(vec![acme]),
            "c{compat}: acme::f(int*) certifies"
        );
        assert_eq!(
            respell_admissible_projected(&session, spec_row, 1, true),
            Ok(vec![acme]),
            "c{compat}: projected ::acme::f(int*) certifies"
        );
    });

    let edited = "\
namespace legacy {
  template <class T> int f(T) { return 1; }
}
namespace acme {
  int pad = 1;
  template <class T> int f(T*) { return 2; }
}
template <> int acme::f(int*) { return 20; }
int main() {
  int x = 0;
  return (legacy::f(1) == 1 && acme::f(&x) == 20) ? 0 : 1;
}
";
    clang(&spec_sources, compat, edited, None);
}

/// Negative 3: gaining a conflicting or ambiguous declaration in the target
/// namespace (via an added `using namespace` directive or a wrong target
/// namespace in a split session, or a conflicting counterfactual addition)
/// stays refused, and a deduced function-template explicit specialization
/// refuses the stale namespace whose remaining template would silently capture
/// it.
#[test]
fn gaining_conflicting_or_capturing_declaration_stays_refused() {
    for compat in ["19", "22"] {
        check_split_foreign_target_refuses(compat);
        check_counterfactual_conflict_and_deduced_spec(compat);
    }
}

fn clang_exit_code(sources: &Sources, compat: &str, name: &str, program: &str) -> Option<i32> {
    let path = sources.0.join(format!("{name}-{compat}.cpp"));
    let exe = path.with_extension("run");
    std::fs::write(&path, program).unwrap();
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .args(["-std=c++2c"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {name}: {e}"),
    };
    let diag = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{compiler} {name} failed:\n{diag}\n{program}");
    Some(Command::new(&exe).status().unwrap().code().unwrap_or(-1))
}

fn assert_moving_ns_declarator_refuses_all_apis(
    session: &RequalSession<'_, '_>,
    decl_row: WrittenRefId,
    tag: &str,
) {
    let acme_ns = NsRef::New(0);
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible(session, decl_row, 1, acme_ns, rooted),
            Err(R::QualifierUnstable),
            "{tag} respell_admissible rooted={rooted} must refuse"
        );
        assert_eq!(
            respell_admissible_projected(session, decl_row, 1, rooted),
            Err(R::QualifierUnstable),
            "{tag} respell_admissible_projected rooted={rooted} must refuse"
        );
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_namespace_declarator_admissible(session, decl_row, 1, acme_ns, form),
            Err(R::QualifierUnstable),
            "{tag} respell_namespace_declarator_admissible {form:?} must refuse"
        );
    }
}

/// `[basic.lookup.unqual]`, `[over.match]`: when a moving out-of-line
/// definition (`legacy::ov(double d)`) calls an unqualified sibling overload
/// (`ov(0)`) that stayed in `legacy`, moving the definition to `acme` rebinds
/// `ov(0)` to `acme::ov(double)` (changing `ov(1.5)` exit `1 -> 2` under
/// clang-19 and clang-22). Both the body row `ov(0)` (as written) and the
/// moving declarator across all APIs MUST refuse, while staying `legacy::ov(int)`
/// still certifies.
#[test]
fn moving_ool_body_rebind_to_moved_overload_refuses_body_and_declarator() {
    const SRC: &str = "\
namespace legacy {
  int ov(int);
  int pad = 1;
  int ov(double);
}
int legacy::ov(int) { return 1; }
int legacy::ov(double d) { return d > 0 ? ov(0) : 2; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let legacy = ast.symbols().intern("legacy");
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            let ov_int = ref_in(fe, SRC, "legacy::ov(int)", "legacy::", RefRole::Redecl);
            let ov_dbl = ref_in(fe, SRC, "legacy::ov(double d)", "legacy::", RefRole::Redecl);
            let body_ov = ref_in(fe, SRC, "? ov(0)", "? ", RefRole::Expr);

            // Staying `legacy::ov(int)` still certifies.
            assert_eq!(respell_admissible(&session, ov_int, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&session, ov_int, 1, legacy_ns, false), Ok(vec![legacy]));

            // Body row `ov(0)` sees projected owner `acme`, where `ov(int)` is absent:
            // leaving `ov(0)` unqualified refuses; qualifying to `legacy::ov(0)` certifies.
            assert_eq!(
                respell_admissible(&session, body_ov, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}: unqualified ov(0) in moving ov(double) body must refuse"
            );
            assert_eq!(requal_admissible(&session, body_ov, legacy_ns, false), Ok(vec![legacy]));

            // Moving declarator `legacy::ov(double d)` refuses across all APIs.
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                ov_dbl,
                &format!("c{compat} ov_dbl"),
            );
        });

        let orig = format!("{SRC}\nint main() {{ return legacy::ov(1.5); }}\n");
        let edited = "\
namespace legacy {
  int ov(int);
}
namespace acme {
  int pad = 1;
  int ov(double);
}
int legacy::ov(int) { return 1; }
int acme::ov(double d) { return d > 0 ? ov(0) : 2; }
int main() { return acme::ov(1.5); }
";
        if let Some(code) = clang_exit_code(&sources, compat, "ov-orig", &orig) {
            assert_eq!(code, 1, "c{compat}: original legacy::ov(1.5) must exit 1");
        }
        if let Some(code) = clang_exit_code(&sources, compat, "ov-edited", edited) {
            assert_eq!(code, 2, "c{compat}: edited acme::ov(1.5) silently flips to 2");
        }
    }
}

fn check_global_hide_rebind(fe: &FrontEnd<'_, '_>, src: &str, compat: &str) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
    let acme_ns = NsRef::New(0);
    let legacy = ast.symbols().intern("legacy");
    let session =
        cut_two_segments(fe, src, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

    let stay_h = ref_in(fe, src, "legacy::h(int)", "legacy::", RefRole::Redecl);
    assert_eq!(respell_admissible(&session, stay_h, 0, tu, false), Ok(vec![]));

    for (body_needle, body_prefix, decl_needle, decl_prefix, label) in [
        ("mv() { return h(0);", "mv() { return ", "legacy::mv()", "legacy::", "mv"),
        ("[] { return h(0);", "[] { return ", "legacy::mv_lambda()", "legacy::", "mv_lambda"),
        ("legacy::v = h(0);", "legacy::v = ", "legacy::v = h(0);", "legacy::", "var_v"),
    ] {
        let body_h = ref_in(fe, src, body_needle, body_prefix, RefRole::Expr);
        assert_eq!(
            respell_admissible(&session, body_h, 0, tu, false),
            Err(R::QualifierUnstable),
            "c{compat} {label}: unqualified h(0) in moving scope must refuse"
        );
        assert_eq!(requal_admissible(&session, body_h, legacy_ns, false), Ok(vec![legacy]));
        let decl_row = ref_in(fe, src, decl_needle, decl_prefix, RefRole::Redecl);
        if label == "var_v" {
            assert_eq!(
                respell_admissible(&session, decl_row, 1, acme_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&session, decl_row, 1, false),
                Err(R::QualifierUnstable)
            );
            for form in [Unrooted, ParenthesizedRooted] {
                assert_eq!(
                    respell_namespace_declarator_admissible(&session, decl_row, 1, acme_ns, form),
                    Err(R::QualifierUnstable)
                );
            }
        } else {
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                decl_row,
                &format!("c{compat} {label}"),
            );
        }
    }

    let mem_h = ref_in(fe, src, "C::m() { return h(0);", "C::m() { return ", RefRole::Expr);
    let mem_c = ref_in(fe, src, "legacy::C::m()", "legacy::", RefRole::Nns);
    let mem_m = ref_in(fe, src, "legacy::C::m()", "legacy::C::", RefRole::Redecl);
    assert_eq!(respell_admissible(&session, mem_h, 0, tu, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible(&session, mem_c, 1, acme_ns, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible_projected(&session, mem_c, 1, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible(&session, mem_m, 1, acme_ns, false), Err(R::QualifierUnstable));
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_member_declarator_admissible(&session, mem_m, 1, acme_ns, form),
            Err(R::QualifierUnstable),
            "c{compat} member m {form:?} must refuse"
        );
    }
}

/// `[basic.lookup.unqual]`, `[over.match]`: when a moving out-of-line
/// definition (`legacy::mv()`, `legacy::v`, `legacy::C::m()`, or a lambda
/// inside `legacy::mv_lambda()`) calls an unqualified name `h(0)` that resolved
/// to retained `legacy::h(int)` (which hid global `::h(long)`), moving the
/// definition to `acme` silently rebinds `h(0)` to `::h(long)` (exit `5 -> 7`
/// under clang-19 and clang-22). Both the interior `h(0)` rows and the moving
/// declarators MUST refuse across all APIs.
#[test]
fn moving_ool_body_rebind_to_global_hides_refuses_body_and_declarator() {
    const SRC: &str = "\
int h(long) { return 7; }
namespace legacy {
  int h(int);
  int pad = 1;
  int mv();
  int mv_lambda();
  extern int v;
  struct C { int m(); };
}
int legacy::h(int) { return 5; }
int legacy::mv() { return h(0); }
int legacy::mv_lambda() { auto fn = [] { return h(0); }; return fn(); }
int legacy::v = h(0);
int legacy::C::m() { return h(0); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| check_global_hide_rebind(fe, SRC, compat));

        let orig = format!("{SRC}\nint main() {{ return legacy::mv(); }}\n");
        let edited = "\
int h(long) { return 7; }
namespace legacy {
  int h(int);
}
namespace acme {
  int pad = 1;
  int mv();
}
int legacy::h(int) { return 5; }
int acme::mv() { return h(0); }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources, compat, "mv-orig", &orig) {
            assert_eq!(code, 5, "c{compat}: original legacy::mv() must exit 5");
        }
        if let Some(code) = clang_exit_code(&sources, compat, "mv-edited", edited) {
            assert_eq!(code, 7, "c{compat}: edited acme::mv() silently flips to 7");
        }
    }
}

/// Positive controls for moving out-of-line bodies (`[basic.lookup.unqual]`):
/// - Calling an unqualified helper that moved together to `acme` certifies on
///   both the body row and the moving declarator.
/// - Calling an explicitly qualified retained function (`legacy::h(0)`)
///   certifies on both the body call and the moving declarator.
/// - Edited program compiles and runs cleanly on clang-19 and clang-22.
#[test]
fn moving_ool_body_with_same_side_or_qualified_calls_certifies_and_runs() {
    const SRC: &str = "\
int h(long) { return 7; }
namespace legacy {
  int h(int);
  int pad = 1;
  int moved_helper();
  int mv();
  int mv_qual();
}
int legacy::h(int) { return 5; }
int legacy::moved_helper() { return 11; }
int legacy::mv() { return moved_helper(); }
int legacy::mv_qual() { return legacy::h(0); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = ast.symbols().intern("acme");
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            let body_moved = ref_in(fe, SRC, "return moved_helper();", "return ", RefRole::Expr);
            let body_qual_nns = ref_in(fe, SRC, "return legacy::h(0);", "return ", RefRole::Nns);
            let mv_decl = ref_in(fe, SRC, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_qual_decl = ref_in(fe, SRC, "legacy::mv_qual()", "legacy::", RefRole::Redecl);

            assert_eq!(respell_admissible(&session, body_moved, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&session, body_qual_nns, 0, tu, false), Ok(vec![]));

            for (decl, label) in [(mv_decl, "mv"), (mv_qual_decl, "mv_qual")] {
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, decl, 1, acme_ns, rooted),
                        Ok(vec![acme]),
                        "c{compat} {label} rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, decl, 1, rooted),
                        Ok(vec![acme]),
                        "c{compat} {label} projected rooted={rooted}"
                    );
                }
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    let edit =
                        respell_namespace_declarator_admissible(&session, decl, 1, acme_ns, form)
                            .unwrap_or_else(|e| panic!("c{compat} {label} {form:?}: {e:?}"));
                    assert_eq!(edit.namespace_prefix, vec![acme]);
                }
            }
        });

        let edited = "\
int h(long) { return 7; }
namespace legacy {
  int h(int);
}
namespace acme {
  int pad = 1;
  int moved_helper();
  int mv();
  int mv_qual();
}
int legacy::h(int) { return 5; }
int acme::moved_helper() { return 11; }
int acme::mv() { return moved_helper(); }
int acme::mv_qual() { return legacy::h(0); }
int main() { return (acme::mv() == 11 && acme::mv_qual() == 5) ? 0 : 1; }
";
        clang(&sources, compat, edited, None);
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: members of a
/// namespace-scope anonymous union are found as members of the enclosing
/// namespace, not as class members. A moving out-of-line definition whose body
/// names a retained namespace-scope anonymous-union member (`au`, including
/// inside a nested anonymous union) would silently rebind to global `::au`
/// (exit `5 -> 7` under clang-19 and clang-22); both the body row and the
/// moving declarator MUST refuse across all declarator APIs. A class-scope
/// anonymous-union member inside a moving class's out-of-line member function
/// remains class-scoped and still certifies.
#[test]
fn moving_ool_body_namespace_anon_union_member_refuses_declarator() {
    const SRC: &str = "\
int au = 7;
int nau = 9;
namespace legacy {
  static union { int au = 5; };
  static union { union { int nau = 6; }; };
  int pad = 1;
  int mv();
  int mv_nested();
  struct C {
    union { int ca = 11; };
    int m();
  };
}
int legacy::mv() { return au; }
int legacy::mv_nested() { return nau; }
int legacy::C::m() { return ca; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = ast.symbols().intern("acme");
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            for (body_needle, decl_needle, label) in [
                ("return au;", "legacy::mv()", "anon_union"),
                ("return nau;", "legacy::mv_nested()", "nested_anon_union"),
            ] {
                let body_ref = ref_in(fe, SRC, body_needle, "return ", RefRole::Expr);
                assert!(
                    respell_admissible(&session, body_ref, 0, tu, false).is_err(),
                    "c{compat} {label}: body ref must refuse"
                );
                let decl_row = ref_in(fe, SRC, decl_needle, "legacy::", RefRole::Redecl);
                assert_moving_ns_declarator_refuses_all_apis(
                    &session,
                    decl_row,
                    &format!("c{compat} {label}"),
                );
            }

            // Positive control: a class-scope anonymous union inside a moving
            // class still walks to the enclosing class record and certifies.
            let mem_c = ref_in(fe, SRC, "legacy::C::m()", "legacy::", RefRole::Nns);
            let mem_m = ref_in(fe, SRC, "legacy::C::m()", "legacy::C::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, mem_c, 1, acme_ns, false),
                Ok(vec![acme]),
                "c{compat}: class-scope anon union member must not block moving C::m"
            );
            assert_eq!(
                respell_admissible(&session, mem_m, 1, acme_ns, false),
                Ok(vec![acme]),
                "c{compat}: moving C::m declarator must certify"
            );
        });

        let orig = format!("{SRC}\nint main() {{ return legacy::mv(); }}\n");
        let edited = "\
int au = 7;
namespace legacy {
  static union { int au = 5; };
}
namespace acme {
  int pad = 1;
  int mv();
}
int acme::mv() { return au; }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources, compat, "au-orig", &orig) {
            assert_eq!(code, 5, "c{compat}: original legacy::mv() must exit 5");
        }
        if let Some(code) = clang_exit_code(&sources, compat, "au-edited", edited) {
            assert_eq!(code, 7, "c{compat}: edited acme::mv() silently flips to 7");
        }
    }
}
