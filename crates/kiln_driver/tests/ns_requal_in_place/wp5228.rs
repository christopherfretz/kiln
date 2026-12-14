//! Split-session qualification and ownership for namespace-scope anonymous-union
//! members (`[class.union.anon]/1`, `[basic.lookup.unqual]`,
//! `[namespace.qual]`; WP-5228).

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsRef, SplitRedeclarations, SplitSide};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    MemberDeclaratorForm, OpeningWrapSegment, RequalReason, RequalSession, requal_admissible,
    respell_admissible, respell_admissible_projected, respell_member_declarator_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Loc;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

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

fn decl_named(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == kind && decl.name().as_ident() == Some(sym)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} named {name:?}"))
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

fn assert_moving_ns_declarator_certifies_all_apis(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    (decl_row, nns_row): (WrittenRefId, WrittenRefId),
    tag: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let acme_ns = NsRef::New(0);
    let acme = ast.symbols().intern("acme");

    assert_eq!(session.projected_ref_owner(decl_row), Ok(acme_ns), "{tag}");
    assert_eq!(respell_admissible(session, decl_row, 0, tu, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible(session, nns_row, 0, tu, false), Err(R::QualifierUnstable));
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible(session, decl_row, 1, acme_ns, rooted),
            Ok(vec![acme]),
            "{tag} respell_admissible rooted={rooted}"
        );
        assert_eq!(
            respell_admissible_projected(session, decl_row, 1, rooted),
            Ok(vec![acme]),
            "{tag} respell_admissible_projected rooted={rooted}"
        );
        assert_eq!(
            respell_admissible(session, nns_row, 1, acme_ns, rooted),
            Ok(vec![acme]),
            "{tag} nns respell_admissible rooted={rooted}"
        );
        assert_eq!(
            respell_admissible_projected(session, nns_row, 1, rooted),
            Ok(vec![acme]),
            "{tag} nns respell_admissible_projected rooted={rooted}"
        );
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(session, decl_row, 1, acme_ns, form)
            .unwrap_or_else(|e| panic!("{tag} {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme], "{tag} {form:?}");
    }
}

fn assert_moving_ns_declarator_refuses_all_apis(
    session: &RequalSession<'_, '_>,
    (decl_row, nns_row): (WrittenRefId, WrittenRefId),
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
        assert_eq!(
            respell_admissible(session, nns_row, 1, acme_ns, rooted),
            Err(R::QualifierUnstable),
            "{tag} nns respell_admissible rooted={rooted} must refuse"
        );
        assert_eq!(
            respell_admissible_projected(session, nns_row, 1, rooted),
            Err(R::QualifierUnstable),
            "{tag} nns respell_admissible_projected rooted={rooted} must refuse"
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

fn assert_staying_ns_declarator_certifies_all_apis(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    (decl_row, nns_row): (WrittenRefId, WrittenRefId),
    tag: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
    let legacy = ast.symbols().intern("legacy");

    assert_eq!(session.projected_ref_owner(decl_row), Ok(legacy_ns), "{tag}");
    assert_eq!(respell_admissible(session, decl_row, 0, tu, false), Ok(vec![]), "{tag}");
    assert_eq!(respell_admissible(session, nns_row, 0, tu, false), Ok(vec![]), "{tag}");
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible(session, decl_row, 1, legacy_ns, rooted),
            Ok(vec![legacy]),
            "{tag} rooted={rooted}"
        );
        assert_eq!(
            respell_admissible_projected(session, decl_row, 1, rooted),
            Ok(vec![legacy]),
            "{tag} rooted={rooted}"
        );
    }
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(session, decl_row, 1, legacy_ns, form)
            .unwrap_or_else(|e| panic!("{tag} {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![legacy], "{tag} {form:?}");
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: a global/TU-scope
/// anonymous-union member (`g`) does not rebind when `legacy::mv()` moves to
/// `acme::mv()`. Both body rows (`st` and `mv`) and both declarators must
/// certify across all declarator APIs.
#[test]
fn global_anon_union_member_certifies_staying_and_moving_bodies() {
    const SRC: &str = "\
static union { int g = 3; };
namespace legacy {
  int st();
  int pad = 1;
  int mv();
}
int legacy::st() { return g; }
int legacy::mv() { return g; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            let field_g = decl_named(fe, "g", DeclKind::Field);
            let ind_g = decl_named(fe, "g", DeclKind::IndirectField);
            assert_eq!(session.projected_owner(field_g), Ok(tu), "c{compat}: Field g owner");
            assert_eq!(session.projected_owner(ind_g), Ok(tu), "c{compat}: IndirectField g owner");

            let st_body = ref_in(
                fe,
                SRC,
                "legacy::st() { return g;",
                "legacy::st() { return ",
                RefRole::Expr,
            );
            let mv_body = ref_in(
                fe,
                SRC,
                "legacy::mv() { return g;",
                "legacy::mv() { return ",
                RefRole::Expr,
            );
            assert_eq!(session.projected_ref_owner(st_body), Ok(tu), "c{compat} st body owner");
            assert_eq!(session.projected_ref_owner(mv_body), Ok(tu), "c{compat} mv body owner");
            assert_eq!(
                respell_admissible(&session, st_body, 0, tu, false),
                Ok(vec![]),
                "c{compat} st body"
            );
            assert_eq!(
                respell_admissible(&session, mv_body, 0, tu, false),
                Ok(vec![]),
                "c{compat} mv body"
            );

            let st_decl = ref_in(fe, SRC, "legacy::st()", "legacy::", RefRole::Redecl);
            let st_nns = ref_in(fe, SRC, "legacy::st()", "", RefRole::Nns);
            assert_staying_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (st_decl, st_nns),
                &format!("c{compat} st"),
            );

            let mv_decl = ref_in(fe, SRC, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (mv_decl, mv_nns),
                &format!("c{compat} mv"),
            );
        });

        let orig = format!(
            "{SRC}\nint main() {{ return (legacy::st() == 3 && legacy::mv() == 3) ? 3 : 1; }}\n"
        );
        let edited = "\
static union { int g = 3; };
namespace legacy { int st(); }
namespace acme { int pad = 1; int mv(); }
int legacy::st() { return g; }
int acme::mv() { return g; }
int main() { return (legacy::st() == 3 && acme::mv() == 3) ? 3 : 1; }
";
        if let Some(code) = clang_exit_code(&sources, compat, "global-orig", &orig) {
            assert_eq!(code, 3, "c{compat}: original global anon union must exit 3");
        }
        if let Some(code) = clang_exit_code(&sources, compat, "global-edited", edited) {
            assert_eq!(code, 3, "c{compat}: edited global anon union must exit 3");
        }
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: a namespace-scope anonymous
/// union moving on the same side as `mv()` keeps `au` bound to `acme::au`
/// (not global `::au`). Both the body row `au` and `legacy::mv()` certify.
#[test]
fn moving_namespace_anon_union_member_certifies_same_side_body() {
    const SRC: &str = "\
int au = 7;
namespace legacy {
  int pad = 1;
  static union { int au = 5; };
  int mv();
}
int legacy::mv() { return au; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let acme_ns = NsRef::New(0);
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            let field_au = decl_named(fe, "au", DeclKind::Field);
            let ind_au = decl_named(fe, "au", DeclKind::IndirectField);
            assert_eq!(session.projected_owner(field_au), Ok(acme_ns), "c{compat}: Field au owner");
            assert_eq!(
                session.projected_owner(ind_au),
                Ok(acme_ns),
                "c{compat}: IndirectField au owner"
            );
            assert_eq!(
                session.split_redeclarations(field_au),
                Ok(SplitRedeclarations::Opposite(vec![])),
                "c{compat}: Field au not split"
            );
            assert_eq!(
                session.split_redeclarations(ind_au),
                Ok(SplitRedeclarations::Opposite(vec![])),
                "c{compat}: IndirectField au not split"
            );

            let body_au = ref_in(fe, SRC, "return au;", "return ", RefRole::Expr);
            assert_eq!(session.projected_ref_owner(body_au), Ok(acme_ns), "c{compat} body owner");
            assert_eq!(
                respell_admissible(&session, body_au, 0, tu, false),
                Ok(vec![]),
                "c{compat}: same-side moving anon-union member must certify as written"
            );

            let mv_decl = ref_in(fe, SRC, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (mv_decl, mv_nns),
                &format!("c{compat} mv"),
            );
        });

        let orig = format!("{SRC}\nint main() {{ return legacy::mv(); }}\n");
        let edited = "\
int au = 7;
namespace legacy {}
namespace acme {
  int pad = 1;
  static union { int au = 5; };
  int mv();
}
int acme::mv() { return au; }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources, compat, "moving-orig", &orig) {
            assert_eq!(code, 5, "c{compat}: original moving anon union must exit 5");
        }
        if let Some(code) = clang_exit_code(&sources, compat, "moving-edited", edited) {
            assert_eq!(code, 5, "c{compat}: edited moving anon union must exit 5");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.qual]`: a qualified reference
/// `legacy::au` to a retained namespace-scope anonymous-union member certifies
/// as written on both its `Nns` and `Expr` rows and does not block moving
/// `legacy::mv()`.
#[test]
fn qualified_retained_namespace_anon_union_member_certifies() {
    const SRC_RETAINED: &str = "\
int au = 7;
namespace legacy {
  static union { int au = 5; };
  int pad = 1;
  int mv();
}
int legacy::mv() { return legacy::au; }
";
    let sources_ret = Sources::new("", SRC_RETAINED);
    for compat in ["19", "22"] {
        sources_ret.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let legacy_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let session = cut_two_segments(
                fe,
                SRC_RETAINED,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let nns_legacy =
                ref_in(fe, SRC_RETAINED, "return legacy::au;", "return ", RefRole::Nns);
            let expr_au =
                ref_in(fe, SRC_RETAINED, "return legacy::au;", "return legacy::", RefRole::Expr);
            assert_eq!(
                session.projected_ref_owner(nns_legacy),
                Ok(legacy_ns),
                "c{compat} nns owner"
            );
            assert_eq!(session.projected_ref_owner(expr_au), Ok(legacy_ns), "c{compat} expr owner");
            assert_eq!(
                respell_admissible(&session, nns_legacy, 0, tu, false),
                Ok(vec![]),
                "c{compat}: retained legacy::au Nns must certify as written"
            );
            assert_eq!(
                respell_admissible(&session, expr_au, 0, tu, false),
                Ok(vec![]),
                "c{compat}: retained legacy::au Expr must certify as written"
            );

            let mv_decl = ref_in(fe, SRC_RETAINED, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_RETAINED, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (mv_decl, mv_nns),
                &format!("c{compat} retained-qual mv"),
            );
        });

        let orig = format!("{SRC_RETAINED}\nint main() {{ return legacy::mv(); }}\n");
        let edited = "\
int au = 7;
namespace legacy { static union { int au = 5; }; }
namespace acme { int pad = 1; int mv(); }
int acme::mv() { return legacy::au; }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources_ret, compat, "qual-ret-orig", &orig) {
            assert_eq!(code, 5, "c{compat}: original retained legacy::au must exit 5");
        }
        if let Some(code) = clang_exit_code(&sources_ret, compat, "qual-ret-edited", edited) {
            assert_eq!(code, 5, "c{compat}: edited retained legacy::au must exit 5");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.qual]`: a qualified reference
/// `legacy::au` to a MOVING namespace-scope anonymous-union member refuses as
/// written (and blocks a moving body that writes stale `legacy::au`) while
/// certifying respelling to `acme::au` via `respell_admissible_projected`.
#[test]
fn qualified_moving_namespace_anon_union_member_respells_and_refuses_stale() {
    const SRC_MOVING: &str = "\
int au = 7;
namespace legacy {
  int pad = 1;
  static union { int au = 5; };
  int mv_stale();
}
int use_au() { return legacy::au; }
int legacy::mv_stale() { return legacy::au; }
";
    let sources_mov = Sources::new("", SRC_MOVING);
    for compat in ["19", "22"] {
        sources_mov.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = fe.ast.symbols().intern("acme");
            let session = cut_two_segments(
                fe,
                SRC_MOVING,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let use_nns = ref_in(
                fe,
                SRC_MOVING,
                "use_au() { return legacy::au;",
                "use_au() { return ",
                RefRole::Nns,
            );
            let use_expr = ref_in(
                fe,
                SRC_MOVING,
                "use_au() { return legacy::au;",
                "use_au() { return legacy::",
                RefRole::Expr,
            );
            assert_eq!(session.projected_ref_owner(use_nns), Ok(acme_ns), "c{compat} moving nns");
            assert_eq!(session.projected_ref_owner(use_expr), Ok(acme_ns), "c{compat} moving expr");
            assert_eq!(
                respell_admissible(&session, use_nns, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}: stale legacy::au Nns must refuse as written"
            );
            assert_eq!(
                respell_admissible(&session, use_expr, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}: stale legacy::au Expr must refuse as written"
            );
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&session, use_nns, 1, rooted),
                    Ok(vec![acme]),
                    "c{compat}: projected Nns respell rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, use_expr, 1, rooted),
                    Ok(vec![acme]),
                    "c{compat}: projected Expr respell rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible(&session, use_expr, 1, acme_ns, rooted),
                    Ok(vec![acme]),
                    "c{compat}: explicit Expr respell rooted={rooted}"
                );
            }

            let mv_decl = ref_in(fe, SRC_MOVING, "legacy::mv_stale()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_MOVING, "legacy::mv_stale()", "", RefRole::Nns);
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                (mv_decl, mv_nns),
                &format!("c{compat} stale-qual-in-mv"),
            );
        });

        let orig = format!("{SRC_MOVING}\nint main() {{ return use_au(); }}\n");
        let edited = "\
int au = 7;
namespace legacy {}
namespace acme {
  int pad = 1;
  static union { int au = 5; };
}
int use_au() { return acme::au; }
int main() { return use_au(); }
";
        if let Some(code) = clang_exit_code(&sources_mov, compat, "qual-mov-orig", &orig) {
            assert_eq!(code, 5, "c{compat}: original moving legacy::au must exit 5");
        }
        if let Some(code) = clang_exit_code(&sources_mov, compat, "qual-mov-edited", edited) {
            assert_eq!(code, 5, "c{compat}: edited acme::au must exit 5");
        }
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: nested anonymous unions
/// (`static union { union { int nau = 6; }; };`) certify when moving together
/// with `mv()` (both unqualified and qualified respelling to `acme::nau`).
#[test]
fn nested_namespace_anon_union_moving_certifies() {
    const SRC_MOVING: &str = "\
int nau = 9;
namespace legacy {
  int pad = 1;
  static union { union { int nau = 6; }; };
  int mv();
}
int legacy::mv() { return nau; }
int use_nested() { return legacy::nau; }
";
    let sources_mov = Sources::new("", SRC_MOVING);
    for compat in ["19", "22"] {
        sources_mov.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = fe.ast.symbols().intern("acme");
            let session = cut_two_segments(
                fe,
                SRC_MOVING,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let body_nau = ref_in(fe, SRC_MOVING, "return nau;", "return ", RefRole::Expr);
            assert_eq!(
                session.projected_ref_owner(body_nau),
                Ok(acme_ns),
                "c{compat} nested owner"
            );
            assert_eq!(
                respell_admissible(&session, body_nau, 0, tu, false),
                Ok(vec![]),
                "c{compat} nested body"
            );

            let mv_decl = ref_in(fe, SRC_MOVING, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_MOVING, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (mv_decl, mv_nns),
                &format!("c{compat} nested-mv"),
            );

            let qual_nau =
                ref_in(fe, SRC_MOVING, "return legacy::nau;", "return legacy::", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, qual_nau, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(respell_admissible_projected(&session, qual_nau, 1, false), Ok(vec![acme]));
        });

        let orig = format!(
            "{SRC_MOVING}\n\
             int main() {{ return (legacy::mv() == 6 && use_nested() == 6) ? 6 : 1; }}\n"
        );
        let edited = "\
int nau = 9;
namespace legacy {}
namespace acme {
  int pad = 1;
  static union { union { int nau = 6; }; };
  int mv();
}
int acme::mv() { return nau; }
int use_nested() { return acme::nau; }
int main() { return (acme::mv() == 6 && use_nested() == 6) ? 6 : 1; }
";
        if let Some(code) = clang_exit_code(&sources_mov, compat, "nested-mov-orig", &orig) {
            assert_eq!(code, 6, "c{compat}: original nested moving must exit 6");
        }
        if let Some(code) = clang_exit_code(&sources_mov, compat, "nested-mov-edited", edited) {
            assert_eq!(code, 6, "c{compat}: edited nested moving must exit 6");
        }
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: a retained nested
/// anonymous union behind a moving `mv()` refuses unqualified rebinds while
/// `requal_admissible` to `legacy` certifies.
#[test]
fn nested_namespace_anon_union_retained_refuses_and_requal_certifies() {
    const SRC_RETAINED: &str = "\
int nau = 9;
namespace legacy {
  static union { union { int nau = 6; }; };
  int pad = 1;
  int mv();
}
int legacy::mv() { return nau; }
";
    let sources_ret = Sources::new("", SRC_RETAINED);
    for compat in ["19", "22"] {
        sources_ret.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let legacy_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let legacy = fe.ast.symbols().intern("legacy");
            let session = cut_two_segments(
                fe,
                SRC_RETAINED,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let body_nau = ref_in(fe, SRC_RETAINED, "return nau;", "return ", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, body_nau, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}: retained nested anon union body must refuse"
            );
            assert_eq!(
                requal_admissible(&session, body_nau, legacy_ns, false),
                Ok(vec![legacy]),
                "c{compat}: requalifying nested anon union body to legacy must certify"
            );
            let mv_decl = ref_in(fe, SRC_RETAINED, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_RETAINED, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                (mv_decl, mv_nns),
                &format!("c{compat} nested-ret"),
            );
        });

        let orig = format!("{SRC_RETAINED}\nint main() {{ return legacy::mv(); }}\n");
        let rebind = "\
int nau = 9;
namespace legacy { static union { union { int nau = 6; }; }; }
namespace acme { int pad = 1; int mv(); }
int acme::mv() { return nau; }
int main() { return acme::mv(); }
";
        let requaled = "\
int nau = 9;
namespace legacy { static union { union { int nau = 6; }; }; }
namespace acme { int pad = 1; int mv(); }
int acme::mv() { return legacy::nau; }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources_ret, compat, "nested-ret-orig", &orig) {
            assert_eq!(code, 6, "c{compat}: original nested retained must exit 6");
        }
        if let Some(code) = clang_exit_code(&sources_ret, compat, "nested-ret-rebind", rebind) {
            assert_eq!(code, 9, "c{compat}: unedited nested retained rebinds to 9");
        }
        if let Some(code) = clang_exit_code(&sources_ret, compat, "nested-ret-requal", requaled) {
            assert_eq!(code, 6, "c{compat}: requalified legacy::nau exits 6");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.unnamed]`: anonymous unions inside
/// unnamed namespaces (global and moving nested) certify when not rebinding.
#[test]
fn unnamed_namespace_anon_unions_positive_certify() {
    const SRC_UNNAMED_POS: &str = "\
namespace { union { int gu = 4; }; }
int u = 9;
namespace legacy {
  int st();
  int pad = 1;
  namespace { union { int u = 4; }; }
  int mv_global();
  int mv_local();
}
int legacy::st() { return gu; }
int legacy::mv_global() { return gu; }
int legacy::mv_local() { return u; }
";
    let sources_pos = Sources::new("", SRC_UNNAMED_POS);
    for compat in ["19", "22"] {
        sources_pos.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let session = cut_two_segments(
                fe,
                SRC_UNNAMED_POS,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            for needle in [
                "legacy::st() { return gu;",
                "legacy::mv_global() { return gu;",
                "legacy::mv_local() { return u;",
            ] {
                let prefix = needle.rsplit_once(' ').unwrap().0.to_owned() + " ";
                let body = ref_in(fe, SRC_UNNAMED_POS, needle, &prefix, RefRole::Expr);
                assert_eq!(
                    respell_admissible(&session, body, 0, tu, false),
                    Ok(vec![]),
                    "c{compat} {needle} body must certify"
                );
            }
            for fn_name in ["legacy::mv_global()", "legacy::mv_local()"] {
                let decl = ref_in(fe, SRC_UNNAMED_POS, fn_name, "legacy::", RefRole::Redecl);
                let nns = ref_in(fe, SRC_UNNAMED_POS, fn_name, "", RefRole::Nns);
                assert_moving_ns_declarator_certifies_all_apis(
                    &session,
                    fe,
                    (decl, nns),
                    &format!("c{compat} {fn_name}"),
                );
            }
        });

        let edited = "\
namespace { union { int gu = 4; }; }
int u = 9;
namespace legacy { int st(); }
namespace acme {
  int pad = 1;
  namespace { union { int u = 4; }; }
  int mv_global();
  int mv_local();
}
int legacy::st() { return gu; }
int acme::mv_global() { return gu; }
int acme::mv_local() { return u; }
int main() {
  return (legacy::st() == 4 && acme::mv_global() == 4 && acme::mv_local() == 4) ? 4 : 1;
}
";
        if let Some(code) = clang_exit_code(&sources_pos, compat, "unnamed-pos", edited) {
            assert_eq!(code, 4, "c{compat}: unnamed namespace positives must exit 4");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.unnamed]`: an anonymous union inside a
/// retained nested unnamed namespace refuses unqualified rebinds behind a
/// moving `mv()`, while `requal_admissible` to `legacy` certifies.
#[test]
fn unnamed_namespace_anon_union_retained_refuses_and_requal_certifies() {
    const SRC_UNNAMED_NEG: &str = "\
int u = 9;
namespace legacy {
  namespace { union { int u = 4; }; }
  int pad = 1;
  int mv();
}
int legacy::mv() { return u; }
";
    let sources_un = Sources::new("", SRC_UNNAMED_NEG);
    for compat in ["19", "22"] {
        sources_un.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let legacy_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let legacy = fe.ast.symbols().intern("legacy");
            let session = cut_two_segments(
                fe,
                SRC_UNNAMED_NEG,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );
            let body_u = ref_in(fe, SRC_UNNAMED_NEG, "return u;", "return ", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, body_u, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(requal_admissible(&session, body_u, legacy_ns, false), Ok(vec![legacy]));

            let mv_decl = ref_in(fe, SRC_UNNAMED_NEG, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_UNNAMED_NEG, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                (mv_decl, mv_nns),
                &format!("c{compat} unnamed-neg"),
            );
        });

        let orig = format!("{SRC_UNNAMED_NEG}\nint main() {{ return legacy::mv(); }}\n");
        let rebind = "\
int u = 9;
namespace legacy { namespace { union { int u = 4; }; } }
namespace acme { int pad = 1; int mv(); }
int acme::mv() { return u; }
int main() { return acme::mv(); }
";
        let requaled = "\
int u = 9;
namespace legacy { namespace { union { int u = 4; }; } }
namespace acme { int pad = 1; int mv(); }
int acme::mv() { return legacy::u; }
int main() { return acme::mv(); }
";
        if let Some(code) = clang_exit_code(&sources_un, compat, "unnamed-neg-orig", &orig) {
            assert_eq!(code, 4, "c{compat}: original unnamed retained must exit 4");
        }
        if let Some(code) = clang_exit_code(&sources_un, compat, "unnamed-neg-rebind", rebind) {
            assert_eq!(code, 9, "c{compat}: unedited unnamed retained rebinds to 9");
        }
        if let Some(code) = clang_exit_code(&sources_un, compat, "unnamed-neg-requal", requaled) {
            assert_eq!(code, 4, "c{compat}: requalified legacy::u exits 4");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.def.general]/7`: an anonymous union
/// inside a moving inline namespace certifies when moving together with `mv()`
/// and respells via both explicit `acme` and projected `acme::v1`.
#[test]
fn inline_namespace_anon_union_moving_certifies() {
    const SRC_INLINE_MOV: &str = "\
int iv = 99;
namespace legacy {
  int pad = 1;
  inline namespace v1 { static union { int iv = 8; }; }
  int mv();
}
int legacy::mv() { return iv; }
int use_iv() { return legacy::iv; }
";
    let sources_mov = Sources::new("", SRC_INLINE_MOV);
    for compat in ["19", "22"] {
        sources_mov.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = fe.ast.symbols().intern("acme");
            let v1 = fe.ast.symbols().intern("v1");
            let session = cut_two_segments(
                fe,
                SRC_INLINE_MOV,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let body_iv = ref_in(fe, SRC_INLINE_MOV, "return iv;", "return ", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, body_iv, 0, tu, false),
                Ok(vec![]),
                "c{compat} inline mv body"
            );

            let mv_decl = ref_in(fe, SRC_INLINE_MOV, "legacy::mv()", "legacy::", RefRole::Redecl);
            let mv_nns = ref_in(fe, SRC_INLINE_MOV, "legacy::mv()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (mv_decl, mv_nns),
                &format!("c{compat} inline-mv"),
            );

            let qual_iv =
                ref_in(fe, SRC_INLINE_MOV, "return legacy::iv;", "return legacy::", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, qual_iv, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(respell_admissible(&session, qual_iv, 1, acme_ns, false), Ok(vec![acme]));
            assert_eq!(
                respell_admissible_projected(&session, qual_iv, 1, false),
                Ok(vec![acme, v1]),
                "c{compat}: projected inline owner includes v1"
            );
        });

        let edited = "\
int iv = 99;
namespace legacy {}
namespace acme {
  int pad = 1;
  inline namespace v1 { static union { int iv = 8; }; }
  int mv();
}
int acme::mv() { return iv; }
int use_iv() { return acme::v1::iv; }
int main() { return (acme::mv() == 8 && acme::iv == 8 && use_iv() == 8) ? 8 : 1; }
";
        if let Some(code) = clang_exit_code(&sources_mov, compat, "inline-mov", edited) {
            assert_eq!(code, 8, "c{compat}: inline moving must exit 8");
        }
    }
}

/// `[class.union.anon]/1`, `[namespace.def.general]/7`: an anonymous union
/// inside a retained inline namespace refuses unqualified rebinds behind a
/// moving `mv()`, while certifying explicit `legacy::iv` and
/// `requal_admissible`.
#[test]
fn inline_namespace_anon_union_retained_refuses_rebind_and_certifies_qual() {
    const SRC_INLINE_RET: &str = "\
int iv = 99;
namespace legacy {
  inline namespace v1 { static union { int iv = 8; }; }
  int pad = 1;
  int mv_bad();
  int mv_qual();
}
int legacy::mv_bad() { return iv; }
int legacy::mv_qual() { return legacy::iv; }
";
    let sources_ir = Sources::new("", SRC_INLINE_RET);
    for compat in ["19", "22"] {
        sources_ir.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let legacy_ns = NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let legacy = fe.ast.symbols().intern("legacy");
            let session = cut_two_segments(
                fe,
                SRC_INLINE_RET,
                "  int pad = 1;",
                SplitSide::Retained,
                SplitSide::Moved,
            );

            let bad_body = ref_in(fe, SRC_INLINE_RET, "return iv;", "return ", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, bad_body, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(requal_admissible(&session, bad_body, legacy_ns, false), Ok(vec![legacy]));
            let bad_decl =
                ref_in(fe, SRC_INLINE_RET, "legacy::mv_bad()", "legacy::", RefRole::Redecl);
            let bad_nns = ref_in(fe, SRC_INLINE_RET, "legacy::mv_bad()", "", RefRole::Nns);
            assert_moving_ns_declarator_refuses_all_apis(
                &session,
                (bad_decl, bad_nns),
                &format!("c{compat} inline-ret-bad"),
            );

            let qual_nns =
                ref_in(fe, SRC_INLINE_RET, "return legacy::iv;", "return ", RefRole::Nns);
            let qual_expr =
                ref_in(fe, SRC_INLINE_RET, "return legacy::iv;", "return legacy::", RefRole::Expr);
            assert_eq!(respell_admissible(&session, qual_nns, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&session, qual_expr, 0, tu, false), Ok(vec![]));
            let qual_decl =
                ref_in(fe, SRC_INLINE_RET, "legacy::mv_qual()", "legacy::", RefRole::Redecl);
            let qual_decl_nns = ref_in(fe, SRC_INLINE_RET, "legacy::mv_qual()", "", RefRole::Nns);
            assert_moving_ns_declarator_certifies_all_apis(
                &session,
                fe,
                (qual_decl, qual_decl_nns),
                &format!("c{compat} inline-ret-qual"),
            );
        });

        let rebind = "\
int iv = 99;
namespace legacy { inline namespace v1 { static union { int iv = 8; }; } }
namespace acme { int pad = 1; int mv_bad(); int mv_qual(); }
int acme::mv_bad() { return iv; }
int acme::mv_qual() { return legacy::iv; }
int main() { return (acme::mv_bad() == 99 && acme::mv_qual() == 8) ? 8 : 1; }
";
        if let Some(code) = clang_exit_code(&sources_ir, compat, "inline-ret", rebind) {
            assert_eq!(code, 8, "c{compat}: inline retained rebind=99 & qual=8");
        }
    }
}

/// `[class.union.anon]/1`, `[basic.lookup.unqual]`: all three rebind negatives
/// (retained anon-union vs global regular var, retained anon-union vs global
/// anon-union, and retained regular var vs global anon-union) MUST refuse on
/// the body row AND across all declarator APIs, while `requal_admissible` to
/// `legacy` certifies `Ok([legacy])`.
#[test]
fn rebind_negatives_between_anon_unions_and_regular_vars_refuse_and_requal_certifies() {
    let cases = [
        ("anon_vs_var", "int au = 7;\n", "  static union { int au = 5; };\n"),
        ("anon_vs_anon", "static union { int au = 7; };\n", "  static union { int au = 5; };\n"),
        ("var_vs_anon", "static union { int au = 7; };\n", "  int au = 5;\n"),
    ];

    for (label, global_decl, legacy_decl) in cases {
        let src = format!(
            "{global_decl}namespace legacy {{\n{legacy_decl}  int pad = 1;\n  int mv();\n}}\n"
        ) + "int legacy::mv() { return au; }\n";
        let sources = Sources::new("", &src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let tu = NsRef::Real(fe.ast.tu);
                let legacy_ns =
                    NsRef::Real(fe.ast.primary_context(opening(fe, "main.cpp", "legacy")));
                let legacy = fe.ast.symbols().intern("legacy");
                let session = cut_two_segments(
                    fe,
                    &src,
                    "  int pad = 1;",
                    SplitSide::Retained,
                    SplitSide::Moved,
                );

                let body_au = ref_in(fe, &src, "return au;", "return ", RefRole::Expr);
                assert_eq!(
                    respell_admissible(&session, body_au, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {label}: body row must refuse"
                );
                assert_eq!(
                    requal_admissible(&session, body_au, legacy_ns, false),
                    Ok(vec![legacy]),
                    "c{compat} {label}: requalifying body row to legacy must certify"
                );

                let mv_decl = ref_in(fe, &src, "legacy::mv()", "legacy::", RefRole::Redecl);
                let mv_nns = ref_in(fe, &src, "legacy::mv()", "", RefRole::Nns);
                assert_moving_ns_declarator_refuses_all_apis(
                    &session,
                    (mv_decl, mv_nns),
                    &format!("c{compat} {label}"),
                );
            });

            let orig = format!("{src}\nint main() {{ return legacy::mv(); }}\n");
            let rebind = format!(
                "{global_decl}\
                 namespace legacy {{\n{legacy_decl}}}\n\
                 namespace acme {{\n  int pad = 1;\n  int mv();\n}}\n\
                 int acme::mv() {{ return au; }}\n\
                 int main() {{ return acme::mv(); }}\n"
            );
            let requaled = format!(
                "{global_decl}\
                 namespace legacy {{\n{legacy_decl}}}\n\
                 namespace acme {{\n  int pad = 1;\n  int mv();\n}}\n\
                 int acme::mv() {{ return legacy::au; }}\n\
                 int main() {{ return acme::mv(); }}\n"
            );
            if let Some(code) = clang_exit_code(&sources, compat, &format!("{label}-orig"), &orig) {
                assert_eq!(code, 5, "c{compat} {label}: original must exit 5");
            }
            if let Some(code) =
                clang_exit_code(&sources, compat, &format!("{label}-rebind"), &rebind)
            {
                assert_eq!(code, 7, "c{compat} {label}: unedited rebind must flip to 7");
            }
            if let Some(code) =
                clang_exit_code(&sources, compat, &format!("{label}-requal"), &requaled)
            {
                assert_eq!(code, 5, "c{compat} {label}: requalified legacy::au must exit 5");
            }
        }
    }
}

/// `[class.union.anon]/1`: class-scope anonymous unions remain non-namespace
/// members (`projected_owner` returns `NotNamespaceMember` for both `Field` and
/// `IndirectField`), and moving member functions referencing class-scope or
/// same-side namespace-scope anonymous unions certify while referencing a
/// retained namespace-scope anonymous union still refuses across all member
/// declarator APIs.
#[test]
fn class_scope_anon_union_controls_unchanged() {
    const SRC: &str = "\
int au_ret = 7;
int au_mov = 13;
namespace legacy {
  static union { int au_ret = 5; };
  int pad = 1;
  static union { int au_mov = 9; };
  struct C {
    union { int ca = 11; };
    int m_class();
    int m_ns_mov();
    int m_ns_ret();
  };
}
int legacy::C::m_class() { return ca; }
int legacy::C::m_ns_mov() { return au_mov; }
int legacy::C::m_ns_ret() { return au_ret; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let acme_ns = NsRef::New(0);
            let acme = fe.ast.symbols().intern("acme");
            let session =
                cut_two_segments(fe, SRC, "  int pad = 1;", SplitSide::Retained, SplitSide::Moved);

            // Class-scope anonymous-union members are not namespace members.
            let ca_field = decl_named(fe, "ca", DeclKind::Field);
            let ca_ind = decl_named(fe, "ca", DeclKind::IndirectField);
            assert_eq!(
                session.projected_owner(ca_field),
                Err(R::NotNamespaceMember),
                "c{compat}: class-scope Field ca must remain NotNamespaceMember"
            );
            assert_eq!(
                session.projected_owner(ca_ind),
                Err(R::NotNamespaceMember),
                "c{compat}: class-scope IndirectField ca must remain NotNamespaceMember"
            );

            // Positive controls: class-scope anon union + same-side moving ns anon union.
            for needle in ["legacy::C::m_class()", "legacy::C::m_ns_mov()"] {
                let mem_c = ref_in(fe, SRC, needle, "legacy::", RefRole::Nns);
                let mem_m = ref_in(fe, SRC, needle, "legacy::C::", RefRole::Redecl);
                assert_eq!(respell_admissible(&session, mem_c, 1, acme_ns, false), Ok(vec![acme]));
                assert_eq!(respell_admissible_projected(&session, mem_c, 1, false), Ok(vec![acme]));
                assert_eq!(respell_admissible(&session, mem_m, 1, acme_ns, false), Ok(vec![acme]));
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    let edit =
                        respell_member_declarator_admissible(&session, mem_m, 1, acme_ns, form)
                            .unwrap_or_else(|e| panic!("c{compat} {needle} {form:?}: {e:?}"));
                    assert_eq!(edit.namespace_prefix, vec![acme]);
                }
            }

            // Negative control: moving C::m_ns_ret() referencing retained namespace anon union.
            let bad_body = ref_in(fe, SRC, "return au_ret;", "return ", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, bad_body, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            let bad_c = ref_in(fe, SRC, "legacy::C::m_ns_ret()", "legacy::", RefRole::Nns);
            let bad_m = ref_in(fe, SRC, "legacy::C::m_ns_ret()", "legacy::C::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, bad_c, 1, acme_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&session, bad_c, 1, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, bad_m, 1, acme_ns, false),
                Err(R::QualifierUnstable)
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_member_declarator_admissible(&session, bad_m, 1, acme_ns, form),
                    Err(R::QualifierUnstable),
                    "c{compat} m_ns_ret {form:?} must refuse"
                );
            }
        });

        let edited = "\
int au_ret = 7;
int au_mov = 13;
namespace legacy { static union { int au_ret = 5; }; }
namespace acme {
  int pad = 1;
  static union { int au_mov = 9; };
  struct C {
    union { int ca = 11; };
    int m_class();
    int m_ns_mov();
  };
}
int acme::C::m_class() { return ca; }
int acme::C::m_ns_mov() { return au_mov; }
int main() { acme::C c; return (c.m_class() == 11 && c.m_ns_mov() == 9) ? 11 : 1; }
";
        if let Some(code) = clang_exit_code(&sources, compat, "class-ctrl", edited) {
            assert_eq!(code, 11, "c{compat}: class-scope and moving-ns controls must exit 11");
        }
    }
}
