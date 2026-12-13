//! Split-session overload-set precision for namespace-scope function and
//! function-template declarative references (`[dcl.meaning.general]/2`,
//! `[namespace.memdef]/2`, `[basic.lookup.qual]`, `[temp.expl.spec]`,
//! `[class.friend]`; WP-5205).

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{
    NsCounterfactual, NsRef, SplitRedeclaration, SplitRedeclarations, SplitSide,
    split_decl_file_spans,
};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    AddedUsingDirective, BoundarySide, MemberDeclaratorForm, OpeningWrapSegment, RequalReason,
    RequalSession, requal_admissible, respell_admissible, respell_admissible_projected,
    respell_namespace_declarator_admissible,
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
    assert_eq!(session.projected_ref_owner(tu_dbl), Err(R::QualifierUnstable));
    assert_eq!(session.projected_ref_owner(tu_int), Err(R::QualifierUnstable));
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
