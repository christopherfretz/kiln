//! WP-5202: qualified direct call callees over split overload sets
//! (`[namespace.qual]`, `[over.match.best]`, `[temp.deduct.call]/6`,
//! `[over.over]`, `[namespace.udecl]/1`, `[basic.lookup.argdep]`,
//! `[dcl.fct.default]/4`).
//!
//! For a non-dependent qualified `RefRole::Expr` naming a function or function
//! template that is directly the callee (postfix-expression) of a non-UDL
//! `CallExpr`, `refs.routes(row)` records every candidate found by qualified
//! lookup (§18.16.4), while `[over.match.best]` guarantees that removing
//! non-selected losing overloads cannot change overload selection:
//! - `projected_ref_owner` projects only the selected route(s), so a split
//!   overload set (for example, a declared-only overload staying in `legacy`
//!   while the called overload moves to `acme`) projects to the selected
//!   overload's owner.
//! - `respell_admissible` / `respell_admissible_projected` certify any
//!   post-edit lookup set satisfying `selected ⊆ after ⊆ before`.
//! - Non-callee uses (`&legacy::f`, `g(legacy::f, 0)`, `(&legacy::f)(x)`),
//!   `using`-declarations (`using legacy::f;`), dependent qualified calls
//!   (`closed_qualified_call`), split redeclarations of the selected or
//!   reachable losing overload, gained candidates, `UsingShadow` bypasses,
//!   scattered default arguments, ADL-activating unqualifications, and mangled
//!   signature positions all stay refused.

use std::process::Command;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, SplitRedeclarations, SplitSide};
use kiln_driver::{
    OpeningWrapSegment, RequalReason, RequalSession, respell_admissible,
    respell_admissible_projected,
};

use super::*;

fn clang(path: &Path, compat: u8, accept: bool) {
    let exe = path.with_extension(format!("c{compat}.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args(["-std=c++20"]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert_eq!(
        result.status.success(),
        accept,
        "{compiler} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    if accept {
        let status = Command::new(&exe).status().unwrap();
        assert!(status.success(), "{compiler} runtime failed for {}: {status}", path.display());
    }
}

fn clang_exit_code(path: &Path, compat: u8) -> Option<i32> {
    let exe = path.with_extension(format!("c{compat}.code.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args(["-std=c++20"]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(
        result.status.success(),
        "{compiler} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    Command::new(&exe).status().unwrap().code()
}

fn header_loc(
    fe: &FrontEnd<'_, '_>,
    file_suffix: &str,
    text: &str,
    needle: &str,
) -> kiln_source::Loc {
    let offset = text.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    let opening = fe
        .ast
        .namespace_defs()
        .find(|n| {
            fe.sm
                .offset_of(n.namespace_kw)
                .is_some_and(|(file, _)| Path::new(fe.sm.file_name(file)).ends_with(file_suffix))
        })
        .unwrap_or_else(|| panic!("no namespace opening in {file_suffix}"));
    let (_, ns_off) = fe.sm.offset_of(opening.namespace_kw).unwrap();
    let base = kiln_source::Loc::from_raw(opening.namespace_kw.to_raw() - ns_off);
    base.with_offset(u32::try_from(offset).unwrap())
}

fn top_opening_in(fe: &FrontEnd<'_, '_>, file_suffix: &str, ns_name: &str) -> DeclId {
    let ast = fe.ast;
    let target = ns(ast, &[ns_name]);
    ast.namespace_defs()
        .find(|n| {
            ast.first(n.decl) == target
                && ast.decls.lexical_ctx(n.decl) == Some(ast.tu)
                && fe.sm.offset_of(n.namespace_kw).is_some_and(|(file, _)| {
                    Path::new(fe.sm.file_name(file)).ends_with(file_suffix)
                })
        })
        .unwrap_or_else(|| panic!("missing opening for {ns_name} in {file_suffix}"))
        .decl
}

fn split_at_cut<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    cut_needle: &str,
) -> RequalSession<'a, 'static> {
    let ast = fe.ast;
    let op = top_opening_in(fe, "test.cpp", "legacy");
    let cut = fe.sm.loc(
        fe.main_file.unwrap(),
        u32::try_from(src.find(cut_needle).unwrap_or_else(|| panic!("missing {cut_needle:?}")))
            .unwrap(),
    );
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: SplitSide::Moved },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: SplitSide::Retained },
    ];
    RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        ast.symbols().intern("acme"),
        &[],
    )
    .unwrap()
}

fn check_declared_only_stayer_rows(
    fe: &FrontEnd<'_, '_>,
    main_src: &str,
) -> (String, String, String, String, String, String) {
    let ast = fe.ast;
    let move_op = top_opening_in(fe, "move.h", "legacy");
    let session = RequalSession::with_retained_openings(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[move_op],
        ast.symbols().intern("acme"),
        &[],
    )
    .unwrap();
    let tu = NsRef::Real(ast.tu);

    let report_call = row(
        fe,
        main_src.find("legacy::report_fatal_error(\"ok\")").unwrap() + "legacy::".len(),
        RefRole::Expr,
    );
    let acme_ns = session.projected_ref_owner(report_call).unwrap();
    assert!(matches!(acme_ns, NsRef::New(_)));
    assert_eq!(
        respell_admissible(&session, report_call, 0, tu, false),
        Err(RequalReason::QualifierUnstable)
    );
    let ru = respell_admissible_projected(&session, report_call, 1, false).unwrap();
    let rr = respell_admissible_projected(&session, report_call, 1, true).unwrap();
    assert_eq!(respell_admissible(&session, report_call, 1, acme_ns, false), Ok(ru.clone()));
    assert_eq!(respell_admissible(&session, report_call, 1, acme_ns, true), Ok(rr.clone()));

    let cl_call = row(
        fe,
        main_src.find("legacy::cl::expandResponseFiles(7)").unwrap() + "legacy::cl::".len(),
        RefRole::Expr,
    );
    let acme_cl = session.projected_ref_owner(cl_call).unwrap();
    assert!(matches!(acme_cl, NsRef::New(_)));
    assert_eq!(
        respell_admissible(&session, cl_call, 0, tu, false),
        Err(RequalReason::QualifierUnstable)
    );
    let cu = respell_admissible_projected(&session, cl_call, 2, false).unwrap();
    let cr = respell_admissible_projected(&session, cl_call, 2, true).unwrap();
    // Prefix `legacy` and `cl` Nns rows answer consistently with `cl_call` (WP-5202).
    assert_eq!(respell_admissible(&session, cl_call, 1, acme_ns, false).unwrap(), ru);
    assert_eq!(respell_admissible(&session, cl_call, 1, acme_ns, true).unwrap(), rr);
    let legacy_nns =
        row(fe, main_src.find("legacy::cl::expandResponseFiles(7)").unwrap(), RefRole::Nns);
    let cl_nns = row(
        fe,
        main_src.find("legacy::cl::expandResponseFiles(7)").unwrap() + "legacy::".len(),
        RefRole::Nns,
    );
    for prefix in [legacy_nns, cl_nns] {
        assert_eq!(session.projected_ref_owner(prefix), Ok(acme_cl));
        assert_eq!(
            respell_admissible(&session, prefix, 0, tu, false),
            Err(RequalReason::QualifierUnstable)
        );
        assert_eq!(respell_admissible(&session, prefix, 1, acme_ns, false), Ok(ru.clone()));
        assert_eq!(respell_admissible(&session, prefix, 1, acme_ns, true), Ok(rr.clone()));
        assert_eq!(respell_admissible_projected(&session, prefix, 2, false), Ok(cu.clone()));
        assert_eq!(respell_admissible_projected(&session, prefix, 2, true), Ok(cr.clone()));
    }

    let in_call = row(
        fe,
        main_src.find("cl::expandResponseFiles(7);").unwrap() + "cl::".len(),
        RefRole::Expr,
    );
    assert_eq!(session.projected_ref_owner(in_call), Ok(acme_cl));
    let iu = respell_admissible_projected(&session, in_call, 1, false).unwrap();
    let ir = respell_admissible_projected(&session, in_call, 1, true).unwrap();

    (
        spell(ast, &ru, false),
        spell(ast, &rr, true),
        spell(ast, &cu, false),
        spell(ast, &cr, true),
        spell(ast, &iu, false),
        spell(ast, &ir, true),
    )
}

/// Split overload sets with declared-only stayers in a retained header while
/// the called overload moves to `acme` (`[namespace.qual]`,
/// `[over.match.best]`): both unrooted and rooted spellings certify across
/// `projected_ref_owner`, `respell_admissible`, `respell_admissible_projected`,
/// and partial-prefix replacements on the terminal row, and edited units
/// compile and run under `clang++-19` and `clang++-22`.
#[test]
fn qualified_call_with_declared_only_stayer_certifies_and_runs() {
    let stay_hdr = "\
#pragma once
namespace legacy {
  int report_fatal_error(int code);
  namespace cl {
    int expandResponseFiles(double scale);
  }
}
";
    let move_hdr = "\
#pragma once
#include \"stay.h\"
namespace legacy {
  inline int report_fatal_error(const char *msg) { return msg[0] == 'o' ? 1 : 0; }
  namespace cl {
    inline int expandResponseFiles(int n) { return n + 10; }
  }
}
";
    let main_src = "\
#include \"move.h\"
namespace legacy {
  int inside_retained() { return cl::expandResponseFiles(7); }
}
int main() {
  int a = legacy::report_fatal_error(\"ok\");
  int b = legacy::cl::expandResponseFiles(7);
  int c = legacy::inside_retained();
  return (a == 1 && b == 17 && c == 17) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("stay.h", stay_hdr);
        scratch.write("move.h", move_hdr);
        let path = scratch.write("main.cpp", main_src);
        let (r_u, r_r, cl_u, cl_r, in_u, in_r) =
            parse_at_compat(&path, main_src, compat, |fe, _, _| {
                check_declared_only_stayer_rows(fe, main_src)
            });
        assert_eq!(r_u, "acme::");
        assert_eq!(r_r, "::acme::");
        assert_eq!(cl_u, "acme::cl::");
        assert_eq!(cl_r, "::acme::cl::");
        assert_eq!(in_u, "acme::cl::");
        assert_eq!(in_r, "::acme::cl::");

        for (rp, cp, ip) in [(&r_u, &cl_u, &in_u), (&r_r, &cl_r, &in_r)] {
            let applied = Scratch::new();
            applied.write("stay.h", stay_hdr);
            applied.write("move.h", &move_hdr.replace("namespace legacy {", "namespace acme {"));
            let edited = main_src
                .replace("legacy::report_fatal_error", &format!("{rp}report_fatal_error"))
                .replace("legacy::cl::expandResponseFiles", &format!("{cp}expandResponseFiles"))
                .replace(
                    "return cl::expandResponseFiles",
                    &format!("return {ip}expandResponseFiles"),
                );
            let edited_path = applied.write("main.cpp", &edited);
            parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
            clang(&edited_path, compat, true);
        }
    }
}

/// Qualified calls to the staying overload keep `legacy::` and refuse `acme::`;
/// parenthesized `(legacy::report)(5)`, non-dependent calls inside template
/// bodies, and `consteval` qualified calls certify cleanly.
#[test]
fn staying_overload_parenthesized_template_body_and_consteval_certify() {
    let src = "\
namespace legacy {
  inline int report(int x) { return x + 1; }
  consteval int ce(int x) { return x + 2; }
  inline int report(double x) { return int(x) + 100; }
  consteval int ce(double x) { return int(x) + 200; }
}
template <class T>
int in_tmpl(T) {
  return legacy::report(4);
}
int main() {
  int a = legacy::report(1.5);
  int b = (legacy::report)(5);
  int c = in_tmpl(0);
  constexpr int d = legacy::ce(3);
  return (a == 101 && b == 6 && c == 5 && d == 5) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", src);
        let (paren_p, tmpl_p, ce_p) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session = split_at_cut(fe, src, "inline int report(double");
            let tu = NsRef::Real(ast.tu);
            let legacy = NsRef::Real(ns(ast, &["legacy"]));

            let stay_call =
                row(fe, src.find("legacy::report(1.5)").unwrap() + "legacy::".len(), RefRole::Expr);
            assert_eq!(session.projected_ref_owner(stay_call), Ok(legacy));
            assert_eq!(respell_admissible(&session, stay_call, 0, tu, false), Ok(Vec::new()));
            let stay_sp = respell_admissible_projected(&session, stay_call, 1, false).unwrap();
            assert_eq!(spell(ast, &stay_sp, false), "legacy::");

            let paren_call = row(
                fe,
                src.find("(legacy::report)(5)").unwrap() + "(legacy::".len(),
                RefRole::Expr,
            );
            let acme = session.projected_ref_owner(paren_call).unwrap();
            assert!(matches!(acme, NsRef::New(_)));
            assert_eq!(
                respell_admissible(&session, stay_call, 1, acme, false),
                Err(RequalReason::QualifierUnstable)
            );
            let pu = respell_admissible_projected(&session, paren_call, 1, false).unwrap();
            let pr = respell_admissible_projected(&session, paren_call, 1, true).unwrap();
            assert_eq!(spell(ast, &pr, true), "::acme::");

            let tmpl_call =
                row(fe, src.find("legacy::report(4)").unwrap() + "legacy::".len(), RefRole::Expr);
            assert_eq!(session.projected_ref_owner(tmpl_call), Ok(acme));
            let tu_sp = respell_admissible_projected(&session, tmpl_call, 1, false).unwrap();

            let ce_call =
                row(fe, src.find("legacy::ce(3)").unwrap() + "legacy::".len(), RefRole::Expr);
            assert_eq!(session.projected_ref_owner(ce_call), Ok(acme));
            let cu = respell_admissible_projected(&session, ce_call, 1, false).unwrap();

            (spell(ast, &pu, false), spell(ast, &tu_sp, false), spell(ast, &cu, false))
        });

        assert_eq!(paren_p, "acme::");
        assert_eq!(tmpl_p, "acme::");
        assert_eq!(ce_p, "acme::");

        let edited = src
            .replace("namespace legacy {", "namespace acme {")
            .replace(
                "inline int report(double",
                "}\nnamespace legacy {\n  inline int report(double",
            )
            .replace("(legacy::report)(5)", &format!("({paren_p}report)(5)"))
            .replace("legacy::report(4)", &format!("{tmpl_p}report(4)"))
            .replace("legacy::ce(3)", &format!("{ce_p}ce(3)"));
        let edited_path = scratch.write("edited.cpp", &edited);
        parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
        clang(&edited_path, compat, true);
    }
}

/// Function templates (explicit template-id and deduced), inline namespaces,
/// and namespace aliases certify cleanly on split overload sets.
#[test]
fn template_inline_and_alias_qualified_calls_certify() {
    let src = "\
namespace legacy {
  template <class T> inline int conv(T x) { return int(x) + 10; }
  template <class T> inline int pick(T x) { return int(x) + 50; }
  inline namespace v1 { inline int inl(int x) { return x + 1; } }
  inline int al_fn(int x) { return x + 2; }
  // --- CUT ---
  int conv(double);
  template <class T, class U> int conv(T, U);
  inline int pick(int x) { return x + 5; }
  int inl(double);
  int al_fn(double);
}
namespace alias = legacy;
int main() {
  int a = legacy::conv<int>(1);
  int b = legacy::conv(2);
  int c = legacy::pick(3);
  int d = legacy::inl(4);
  int e = alias::al_fn(5);
  return (a == 11 && b == 12 && c == 8 && d == 5 && e == 7) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", src);
        let (p_conv_e, p_conv_d, p_inl, p_al) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session = split_at_cut(fe, src, "// --- CUT ---");
            let tu = NsRef::Real(ast.tu);
            let legacy = NsRef::Real(ns(ast, &["legacy"]));

            let conv_exp = row(
                fe,
                src.find("legacy::conv<int>(1)").unwrap() + "legacy::".len(),
                RefRole::Expr,
            );
            let conv_ded =
                row(fe, src.find("legacy::conv(2)").unwrap() + "legacy::".len(), RefRole::Expr);
            let acme = session.projected_ref_owner(conv_exp).unwrap();
            assert_eq!(session.projected_ref_owner(conv_ded), Ok(acme));
            let ce = respell_admissible_projected(&session, conv_exp, 1, false).unwrap();
            let cd = respell_admissible_projected(&session, conv_ded, 1, false).unwrap();

            let pick_stay =
                row(fe, src.find("legacy::pick(3)").unwrap() + "legacy::".len(), RefRole::Expr);
            assert_eq!(session.projected_ref_owner(pick_stay), Ok(legacy));
            assert_eq!(respell_admissible(&session, pick_stay, 0, tu, false), Ok(Vec::new()));
            assert_eq!(
                respell_admissible(&session, pick_stay, 1, acme, false),
                Err(RequalReason::QualifierUnstable)
            );

            let inl_call =
                row(fe, src.find("legacy::inl(4)").unwrap() + "legacy::".len(), RefRole::Expr);
            let acme_v1 = session.projected_ref_owner(inl_call).unwrap();
            assert!(matches!(acme_v1, NsRef::New(_)));
            let iv = respell_admissible_projected(&session, inl_call, 1, false).unwrap();
            assert_eq!(spell(ast, &iv, false), "acme::v1::");
            let ia = respell_admissible(&session, inl_call, 1, acme, false).unwrap();

            let al_call =
                row(fe, src.find("alias::al_fn(5)").unwrap() + "alias::".len(), RefRole::Expr);
            assert_eq!(session.projected_ref_owner(al_call), Ok(acme));
            let al = respell_admissible_projected(&session, al_call, 1, false).unwrap();

            (
                spell(ast, &ce, false),
                spell(ast, &cd, false),
                spell(ast, &ia, false),
                spell(ast, &al, false),
            )
        });
        assert_eq!(
            (p_conv_e.as_str(), p_conv_d.as_str(), p_inl.as_str(), p_al.as_str()),
            ("acme::", "acme::", "acme::", "acme::")
        );

        let edited = src
            .replace("namespace legacy {", "namespace acme {")
            .replace("// --- CUT ---", "}\nnamespace legacy {")
            .replace("legacy::conv<int>(1)", &format!("{p_conv_e}conv<int>(1)"))
            .replace("legacy::conv(2)", &format!("{p_conv_d}conv(2)"))
            .replace("legacy::inl(4)", &format!("{p_inl}inl(4)"))
            .replace("alias::al_fn(5)", &format!("{p_al}al_fn(5)"));
        let edited_path = scratch.write("edited.cpp", &edited);
        parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
        clang(&edited_path, compat, true);
    }
}

/// Root-qualified global calls (`::g_fn(1)`) under `NsCounterfactual` with
/// placements certify and run cleanly.
#[test]
fn global_counterfactual_qualified_split_certifies() {
    let global_src = "\
namespace acme { /*P*/ }
inline int g_fn(int x) { return x + 1; }
int g_fn(double);
int main() { return ::g_fn(1) == 2 ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("global.cpp", global_src);
        let spelled = parse_at_compat(&path, global_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let acme = NsRef::Real(ns(ast, &["acme"]));
            let call = row(fe, global_src.find("::g_fn(1)").unwrap() + "::".len(), RefRole::Expr);
            let moved_fn = ast.written_refs.get(call).entity.unwrap();
            let cf = NsCounterfactual {
                remove: &[(NsRef::Real(ast.tu), moved_fn)],
                add: &[(acme, moved_fn)],
                ..NsCounterfactual::NONE
            };
            let place = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(global_src.find("/*P*/").unwrap()).unwrap(),
            );
            let places = [(moved_fn, place)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            assert_eq!(session.projected_ref_owner(call), Ok(acme));
            assert_eq!(
                respell_admissible(&session, call, 0, NsRef::Real(ast.tu), true),
                Err(RequalReason::QualifierUnstable)
            );
            let r = respell_admissible_projected(&session, call, 0, true).unwrap();
            spell(ast, &r, true)
        });
        assert_eq!(spelled, "::acme::");
        let edited = global_src
            .replace("inline int g_fn(int x) { return x + 1; }\n", "")
            .replace("/*P*/", "inline int g_fn(int x) { return x + 1; }")
            .replace("::g_fn(1)", &format!("{spelled}g_fn(1)"));
        let edited_path = scratch.write("global_edited.cpp", &edited);
        parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
        clang(&edited_path, compat, true);
    }
}

/// Header wrap-segment splits over an overload set with a declared-only stayer
/// certify and run cleanly.
#[test]
fn header_segment_split_qualified_call_certifies() {
    let header = "\
#pragma once
namespace legacy {
  inline int emit_diag(const char *s) { return s[0] == 'x' ? 3 : 0; }
  int emit_diag(long code);
}
";
    let main_src = "\
#include \"diag.h\"
int main() { return legacy::emit_diag(\"x\") == 3 ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("diag.h", header);
        let path = scratch.write("main.cpp", main_src);
        let (unrooted, rooted) = parse_at_compat(&path, main_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let op = top_opening_in(fe, "diag.h", "legacy");
            let cut = header_loc(fe, "diag.h", header, "int emit_diag(long code);");
            let segments = [
                OpeningWrapSegment {
                    opening: op,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: op,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let call = row(
                fe,
                main_src.find("legacy::emit_diag(\"x\")").unwrap() + "legacy::".len(),
                RefRole::Expr,
            );
            let acme = session.projected_ref_owner(call).unwrap();
            assert!(matches!(acme, NsRef::New(_)));
            let u = respell_admissible_projected(&session, call, 1, false).unwrap();
            let r = respell_admissible_projected(&session, call, 1, true).unwrap();
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");
        for prefix in [&unrooted, &rooted] {
            let applied = Scratch::new();
            let edited_hdr = header.replace("namespace legacy {", "namespace acme {").replace(
                "int emit_diag(long code);",
                "}\nnamespace legacy {\n  int emit_diag(long code);",
            );
            applied.write("diag.h", &edited_hdr);
            let edited_main = main_src.replace("legacy::emit_diag", &format!("{prefix}emit_diag"));
            let main_path = applied.write("main.cpp", &edited_main);
            parse_at_compat(&main_path, &edited_main, compat, |_, _, _| {});
            clang(&main_path, compat, true);
        }
    }
}

fn check_non_callee_refusals(fe: &FrontEnd<'_, '_>, src: &str, compat: u8) {
    let session = split_at_cut(fe, src, "// --- CUT ---");
    let acme = NsRef::New(0);
    let at = |needle: &str, skip: &str, role| row(fe, src.find(needle).unwrap() + skip.len(), role);
    let cases = [
        ("arg", at("legacy::g(legacy::f, 0)", "legacy::g(legacy::", RefRole::Expr)),
        ("addr", at("&legacy::f;", "&legacy::", RefRole::Expr)),
        ("bare", at("= legacy::f;", "= legacy::", RefRole::Expr)),
        ("cast_call", at("(&legacy::f)('a')", "(&legacy::", RefRole::Expr)),
        ("udecl", at("using legacy::f;", "using legacy::", RefRole::UsingDecl)),
        ("dep", at("legacy::f(x)", "legacy::", RefRole::Expr)),
    ];
    for (label, id) in cases {
        assert_eq!(
            session.projected_ref_owner(id),
            Err(RequalReason::QualifierUnstable),
            "{label} c{compat} projected_ref_owner"
        );
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(&session, id, 1, acme, rooted),
                Err(RequalReason::QualifierUnstable),
                "{label} c{compat} respell rooted={rooted}"
            );
            assert_eq!(
                respell_admissible_projected(&session, id, 1, rooted),
                Err(RequalReason::QualifierUnstable),
                "{label} c{compat} projected rooted={rooted}"
            );
        }
    }
}

/// Negative soundness (`[temp.deduct.call]/6`, `[over.over]`,
/// `[namespace.udecl]/1`, `[temp.dep.candidate]`): non-callee qualified uses,
/// `using`-declarations, and dependent qualified calls over a split overload
/// set all refuse with `QualifierUnstable`.
#[test]
fn non_callee_using_and_dependent_qualified_split_refuse() {
    let deduct_src = "\
namespace legacy {
  inline int f(char) { return 0; }
  // --- CUT ---
  inline int f(int) { return 0; }
  template <class T> int g(int (*)(T), int) { return 1; }
  inline int g(int (*)(char), long) { return 2; }
}
namespace api {
  using legacy::f;
}
template <class T>
int dep_call(T x) {
  return legacy::f(x);
}
int main() {
  int (*p1)(char) = &legacy::f;
  int (*p2)(char) = legacy::f;
  int r = static_cast<int (*)(char)>(&legacy::f)('a') + p1('a') + p2('a');
  return r + legacy::g(legacy::f, 0);
}
";
    let runnable_orig = "\
namespace legacy {
  inline int f(char) { return 0; }
  inline int f(int) { return 0; }
  template <class T> int g(int (*)(T), int) { return 1; }
  inline int g(int (*)(char), long) { return 2; }
}
int main() { return legacy::g(legacy::f, 0); }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", deduct_src);
        parse_at_compat(&path, deduct_src, compat, |fe, _, _| {
            check_non_callee_refusals(fe, deduct_src, compat);
        });
        let orig_path = scratch.write("deduct_orig.cpp", runnable_orig);
        if let Some(code) = clang_exit_code(&orig_path, compat) {
            assert_eq!(code, 2, "c{compat} original exit code");
            let bad = runnable_orig
                .replace("namespace legacy {", "namespace acme {")
                .replace("inline int f(int)", "}\nnamespace legacy {\n  inline int f(int)")
                .replace("legacy::g(legacy::f, 0)", "legacy::g(acme::f, 0)");
            let bad_path = scratch.write("deduct_bad.cpp", &bad);
            assert_eq!(
                clang_exit_code(&bad_path, compat),
                Some(1),
                "c{compat} unguarded split must silently flip exit code from 2 to 1"
            );
        }
    }
}

/// Negative soundness: split redeclarations (of either the selected overload or
/// a losing sibling reachable in the target namespace) refuse with
/// `QualifierUnstable` and report opposite-side declarations via
/// `split_ref_redeclarations`.
#[test]
fn split_redeclarations_with_overloads_refuse() {
    let selected_split_src = "\
namespace legacy {
  int f(int x);
  int f(double x) { return int(x); }
  // --- CUT ---
  int f(int x) { return x; }
}
int use() { return legacy::f(1); }
";
    let losing_split_src = "\
namespace legacy {
  int f(int x) { return x + 1; }
  int f(double x);
  // --- CUT ---
  int f(double x) { return int(x); }
}
int use() { return legacy::f(1); }
";
    for (label, src, expect_owner_err) in
        [("selected-split", selected_split_src, true), ("losing-split", losing_split_src, false)]
    {
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", src);
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let session = split_at_cut(fe, src, "// --- CUT ---");
                let call =
                    row(fe, src.find("legacy::f(1)").unwrap() + "legacy::".len(), RefRole::Expr);
                if expect_owner_err {
                    assert_eq!(
                        session.projected_ref_owner(call),
                        Err(RequalReason::QualifierUnstable),
                        "{label} c{compat}"
                    );
                }
                assert_eq!(
                    respell_admissible_projected(&session, call, 1, false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat}"
                );
                let opposites = session.split_ref_redeclarations(call).unwrap();
                assert!(
                    matches!(opposites, SplitRedeclarations::Opposite(ref v) if v.len() == 2),
                    "{label} c{compat}: expected both sides of split redecl: {opposites:?}"
                );
            });
        }
    }
}

/// Negative soundness: gaining a better-matching or ambiguous overload in the
/// target namespace refuses with `QualifierUnstable`.
#[test]
fn gained_overloads_in_target_namespace_refuse() {
    let gained_better = "\
namespace legacy {
  inline int pick(int) { return 1; }
  inline int pick(int, int) { return 2; }
}
namespace extra {
  inline int pick(long) { return 99; }
}
namespace acme {
  using namespace legacy;
  using namespace extra;
}
int main() { return legacy::pick(1L) == 1 ? 0 : 1; }
";
    let gained_ambig = "\
namespace legacy {
  inline int pick(int) { return 1; }
  inline int pick(int, int) { return 2; }
}
namespace extra {
  inline int pick(unsigned) { return 99; }
}
namespace acme {
  using namespace legacy;
  using namespace extra;
}
int main() { return legacy::pick(1L) == 1 ? 0 : 1; }
";
    for (label, src, flips_runtime) in
        [("gained-better", gained_better, true), ("gained-ambig", gained_ambig, false)]
    {
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("gained.cpp", src);
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let call = row(
                    fe,
                    src.find("legacy::pick(1L)").unwrap() + "legacy::".len(),
                    RefRole::Expr,
                );
                let acme = NsRef::Real(ns(ast, &["acme"]));
                assert_eq!(
                    respell_admissible(&session, call, 1, acme, true),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat}"
                );
            });
            clang(&path, compat, true);
            let bad = src.replace("legacy::pick(1L)", "::acme::pick(1L)");
            let bad_path = scratch.write("gained_bad.cpp", &bad);
            if flips_runtime {
                assert_eq!(clang_exit_code(&bad_path, compat), Some(1), "{label} c{compat}");
            } else {
                clang(&bad_path, compat, false);
            }
        }
    }
}

/// Existing guards remain intact for qualified direct call callees: bypassing a
/// `UsingShadow`, switching scattered default-argument scopes, unqualifying a
/// call with arguments (ADL activation), and changing a spelling inside a
/// mangled signature position all refuse.
#[test]
fn shadow_default_args_adl_unqualify_and_mangled_sig_guards_hold() {
    let guards_src = "\
namespace legacy {
  inline int sh(int x) { return x; }
  inline int sh(double x) { return int(x); }
}
namespace api {
  using legacy::sh;
}
namespace da { extern \"C\" inline int kf(int, int v = 1) { return v; } inline int kf(double) { return 0; } }
namespace db { extern \"C\" int kf(int, int v = 2); }
template <class T>
auto mangled_sig(T x) -> decltype(legacy::sh(1), x) { return x; }
namespace legacy {
  int unqual_probe() { return legacy::sh(1); }
}
int use_guards() {
  return api::sh(1) + da::kf(0) + mangled_sig(1);
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("guards.cpp", guards_src);
        parse_at_compat(&path, guards_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
            let db_ns = NsRef::Real(ns(ast, &["db"]));
            let tu = NsRef::Real(ast.tu);

            let api_call =
                row(fe, guards_src.find("api::sh(1)").unwrap() + "api::".len(), RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, api_call, 1, legacy_ns, true),
                Err(RequalReason::QualifierUnstable)
            );

            let kf_call =
                row(fe, guards_src.find("da::kf(0)").unwrap() + "da::".len(), RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, kf_call, 1, db_ns, true),
                Err(RequalReason::QualifierUnstable)
            );

            let unqual_call = row(
                fe,
                guards_src.find("return legacy::sh(1);").unwrap() + "return legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(
                respell_admissible(&session, unqual_call, 1, tu, false),
                Err(RequalReason::HiddenEntity)
            );

            let sig_call = row(
                fe,
                guards_src.find("decltype(legacy::sh(1)").unwrap() + "decltype(legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(
                respell_admissible(&session, sig_call, 1, legacy_ns, true),
                Err(RequalReason::DependentName)
            );
        });
    }
}

fn check_tiled_split_a_cpp_rows(fe: &FrontEnd<'_, '_>, header: &str, main_src: &str) {
    let ast = fe.ast;
    let h_top = top_opening_in(fe, "a.h", "legacy");
    let c_top = top_opening_in(fe, "a.cpp", "legacy");
    let cl_sym = ast.symbols().intern("cl");
    let h_cl = ast
        .namespace_defs()
        .find(|n| {
            ast.decls.get(n.decl).name().as_ident() == Some(cl_sym)
                && fe
                    .sm
                    .offset_of(n.namespace_kw)
                    .is_some_and(|(file, _)| Path::new(fe.sm.file_name(file)).ends_with("a.h"))
        })
        .unwrap()
        .decl;
    let cut = header_loc(fe, "a.h", header, "bool expand(int a, int b);");
    let segments = [
        OpeningWrapSegment {
            opening: h_top,
            start: None,
            end: Some(cut),
            side: SplitSide::Retained,
        },
        OpeningWrapSegment { opening: h_top, start: Some(cut), end: None, side: SplitSide::Moved },
        OpeningWrapSegment {
            opening: h_cl,
            start: None,
            end: Some(cut),
            side: SplitSide::Retained,
        },
        OpeningWrapSegment { opening: h_cl, start: Some(cut), end: None, side: SplitSide::Moved },
        OpeningWrapSegment { opening: c_top, start: None, end: None, side: SplitSide::Moved },
    ];
    let session = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[h_top, c_top],
        &segments,
        ast.symbols().intern("acme"),
        &[],
    )
    .unwrap();
    let tu = NsRef::Real(ast.tu);
    let acme_sym = ast.symbols().intern("acme");
    let acme_ns = NsRef::New(0);
    let acme_cl = NsRef::New(1);

    // 1. Out-of-line qualified declarator inside moved `namespace legacy`: `bool cl::expand(...)`.
    let redecl_cl = row(fe, main_src.find("cl::expand(int a, int b)").unwrap(), RefRole::Nns);
    let redecl_fn =
        row(fe, main_src.find("cl::expand(int a, int b)").unwrap() + "cl::".len(), RefRole::Redecl);
    for id in [redecl_cl, redecl_fn] {
        assert_eq!(session.projected_ref_owner(id), Ok(acme_cl));
        assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(Vec::new()));
        assert_eq!(respell_admissible(&session, id, 0, acme_ns, false), Ok(vec![acme_sym]));
        assert_eq!(
            respell_admissible_projected(&session, id, 1, false),
            Ok(vec![acme_sym, cl_sym])
        );
        assert_eq!(respell_admissible_projected(&session, id, 1, true), Ok(vec![acme_sym, cl_sym]));
    }

    // 2. Qualified direct call in `main`: `legacy::cl::expand(1, 2)` and both prefix Nns rows.
    let call_legacy = row(fe, main_src.find("legacy::cl::expand(1, 2)").unwrap(), RefRole::Nns);
    let call_cl = row(
        fe,
        main_src.find("legacy::cl::expand(1, 2)").unwrap() + "legacy::".len(),
        RefRole::Nns,
    );
    let call_fn = row(
        fe,
        main_src.find("legacy::cl::expand(1, 2)").unwrap() + "legacy::cl::".len(),
        RefRole::Expr,
    );
    for id in [call_legacy, call_cl, call_fn] {
        assert_eq!(session.projected_ref_owner(id), Ok(acme_cl));
        assert_eq!(
            respell_admissible(&session, id, 0, tu, false),
            Err(RequalReason::QualifierUnstable)
        );
        assert_eq!(respell_admissible(&session, id, 1, acme_ns, false), Ok(vec![acme_sym]));
        assert_eq!(respell_admissible(&session, id, 1, acme_ns, true), Ok(vec![acme_sym]));
        assert_eq!(
            respell_admissible_projected(&session, id, 2, false),
            Ok(vec![acme_sym, cl_sym])
        );
        assert_eq!(respell_admissible_projected(&session, id, 2, true), Ok(vec![acme_sym, cl_sym]));
    }
}

/// Tiled nested-namespace split (`[basic.lookup.qual]`, `[dcl.meaning]/1`,
/// `[over.match.best]`): every written-reference row in `a.cpp` — both the
/// qualified `Redecl` (`bool cl::expand`) and its `cl` `Nns` prefix inside the
/// moved opening, and the qualified call (`legacy::cl::expand(1, 2)`) and its
/// `legacy`/`cl` `Nns` prefixes — certifies consistently and runs cleanly under
/// `clang++-19` and `clang++-22`.
#[test]
fn tiled_split_qualified_redecl_and_prefix_nns_certify_and_run() {
    let header = "\
#pragma once
namespace legacy {
namespace cl {
bool expand(int a);
bool expand(int a, int b);
}
}
";
    let main_src = "\
#include \"a.h\"
namespace legacy {
bool cl::expand(int a, int b) { return a == b; }
}
int main() { return legacy::cl::expand(1, 2); }
";
    let edited_header = "\
#pragma once
namespace legacy {
namespace cl {
bool expand(int a);
}
}
namespace acme {
namespace cl {
bool expand(int a, int b);
}
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("a.h", header);
        let path = scratch.write("a.cpp", main_src);
        parse_at_compat(&path, main_src, compat, |fe, _, _| {
            check_tiled_split_a_cpp_rows(fe, header, main_src);
        });
        for call_prefix in ["acme::cl::", "::acme::cl::"] {
            let applied = Scratch::new();
            applied.write("a.h", edited_header);
            let edited_main = main_src
                .replace("namespace legacy {", "namespace acme {")
                .replace("legacy::cl::expand(1, 2)", &format!("{call_prefix}expand(1, 2)"));
            let main_path = applied.write("a.cpp", &edited_main);
            parse_at_compat(&main_path, &edited_main, compat, |_, _, _| {});
            clang(&main_path, compat, true);
        }
    }
}

/// Qualified friend declarations (`[class.friend]/11`, `[dcl.meaning]/1`,
/// `[basic.lookup.qual]`) over a split overload set certify both the
/// `Elaborated` terminal row and its `Nns` prefix, while a staying friend
/// overload keeps `legacy::` and a split-redeclaration friend stays refused.
#[test]
fn qualified_friend_over_split_overload_set_certifies_and_runs() {
    let src = "\
namespace legacy {
  inline int ps() { return 1; }
  // CUT
  int ps(int);
}
struct Stat { friend int legacy::ps(); };
int main() { return legacy::ps() == 1 ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", src);
        let (unrooted, rooted) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session = split_at_cut(fe, src, "// CUT");
            let tu = NsRef::Real(ast.tu);
            let acme = NsRef::New(0);
            let acme_sym = ast.symbols().intern("acme");

            let friend_nns = row(
                fe,
                src.find("friend int legacy::ps();").unwrap() + "friend int ".len(),
                RefRole::Nns,
            );
            let friend_elab = row(
                fe,
                src.find("friend int legacy::ps();").unwrap() + "friend int legacy::".len(),
                RefRole::Elaborated,
            );
            let call_nns = row(fe, src.find("legacy::ps() ==").unwrap(), RefRole::Nns);
            let call_fn =
                row(fe, src.find("legacy::ps() ==").unwrap() + "legacy::".len(), RefRole::Expr);

            for id in [friend_nns, friend_elab, call_nns, call_fn] {
                assert_eq!(session.projected_ref_owner(id), Ok(acme));
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(RequalReason::QualifierUnstable)
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, false),
                    Ok(vec![acme_sym])
                );
                assert_eq!(respell_admissible_projected(&session, id, 1, true), Ok(vec![acme_sym]));
            }
            (spell(ast, &[acme_sym], false), spell(ast, &[acme_sym], true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let edited = src
                .replace("namespace legacy {", "namespace acme {")
                .replace("// CUT", "}\nnamespace legacy {")
                .replace("legacy::ps()", &format!("{prefix}ps()"));
            let edited_path = scratch.write("edited_friend.cpp", &edited);
            parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
            clang(&edited_path, compat, true);
        }
    }
}

/// Negative twin (`[basic.lookup.qual]`, `[temp.deduct.call]/6`): when the
/// terminal row refuses (non-callee split overload set `&legacy::cl::expand`,
/// or a split redeclaration `legacy::cl::both()`), its prefix `Nns` rows
/// (`legacy`, `cl`) also refuse with the exact same `RequalReason`.
#[test]
fn prefix_nns_rows_refuse_consistently_with_refused_terminal() {
    let src = "\
namespace legacy {
  namespace cl {
    inline int expand(int a) { return a; }
    int both();
  }
  // --- CUT ---
  namespace cl {
    inline int expand(int a, int b) { return a + b; }
    inline int both() { return 0; }
  }
}
int main() {
  int (*fp)(int) = &legacy::cl::expand;
  return fp(1) + legacy::cl::both();
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session = split_at_cut(fe, src, "// --- CUT ---");
            let tu = NsRef::Real(ast.tu);
            let acme_cl = NsRef::New(1);

            let addr_legacy = row(fe, src.find("&legacy::cl::expand;").unwrap() + 1, RefRole::Nns);
            let addr_cl = row(
                fe,
                src.find("&legacy::cl::expand;").unwrap() + "&legacy::".len(),
                RefRole::Nns,
            );
            let addr_fn = row(
                fe,
                src.find("&legacy::cl::expand;").unwrap() + "&legacy::cl::".len(),
                RefRole::Expr,
            );
            let both_legacy = row(fe, src.find("legacy::cl::both()").unwrap(), RefRole::Nns);
            let both_cl =
                row(fe, src.find("legacy::cl::both()").unwrap() + "legacy::".len(), RefRole::Nns);
            let both_fn = row(
                fe,
                src.find("legacy::cl::both()").unwrap() + "legacy::cl::".len(),
                RefRole::Expr,
            );

            for (label, id) in [
                ("addr_legacy", addr_legacy),
                ("addr_cl", addr_cl),
                ("addr_fn", addr_fn),
                ("both_legacy", both_legacy),
                ("both_cl", both_cl),
                ("both_fn", both_fn),
            ] {
                assert_eq!(
                    session.projected_ref_owner(id),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} projected_ref_owner"
                );
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} unchanged"
                );
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, id, 2, acme_cl, rooted),
                        Err(RequalReason::QualifierUnstable),
                        "{label} c{compat} respell rooted={rooted}"
                    );
                    assert_eq!(
                        respell_admissible_projected(&session, id, 2, rooted),
                        Err(RequalReason::QualifierUnstable),
                        "{label} c{compat} projected rooted={rooted}"
                    );
                }
            }
        });
    }
}

struct NonSplitNnsRows {
    v_legacy: WrittenRefId,
    v_term: WrittenRefId,
    w_legacy: WrittenRefId,
    w_in: WrittenRefId,
    w_term: WrittenRefId,
    s_legacy: WrittenRefId,
    s_in: WrittenRefId,
    f_legacy: WrittenRefId,
    f_term: WrittenRefId,
}

fn check_non_split_identity_nns(
    session: &RequalSession<'_, '_>,
    rows: &NonSplitNnsRows,
    tu: NsRef,
    legacy_ns: NsRef,
    in_ns: NsRef,
    legacy_sym: Symbol,
    in_sym: Symbol,
) {
    for (label, leading) in [("v", rows.v_legacy), ("w", rows.w_legacy), ("s", rows.s_legacy)] {
        assert_eq!(session.projected_ref_owner(leading), Ok(tu), "id {label} owner");
        assert_eq!(
            respell_admissible_projected(session, leading, 0, false),
            Ok(Vec::new()),
            "id {label} r0"
        );
        assert_eq!(requal_admissible(session, leading, tu, false), Ok(Vec::new()), "id {label}");
    }
    for (label, inner) in [("w", rows.w_in), ("s", rows.s_in)] {
        assert_eq!(session.projected_ref_owner(inner), Ok(legacy_ns), "id {label} in owner");
        assert_eq!(
            respell_admissible_projected(session, inner, 1, false),
            Ok(vec![legacy_sym]),
            "id {label} in r1"
        );
    }
    assert_eq!(session.projected_ref_owner(rows.v_term), Ok(legacy_ns));
    assert_eq!(respell_admissible_projected(session, rows.v_term, 1, false), Ok(vec![legacy_sym]));
    assert_eq!(session.projected_ref_owner(rows.w_term), Ok(in_ns));
    assert_eq!(
        respell_admissible_projected(session, rows.w_term, 2, false),
        Ok(vec![legacy_sym, in_sym])
    );
    // Selected-route call prefix delegates identically to terminal `f`.
    assert_eq!(
        session.projected_ref_owner(rows.f_legacy),
        session.projected_ref_owner(rows.f_term)
    );
    assert_eq!(session.projected_ref_owner(rows.f_legacy), Ok(legacy_ns));
    assert_eq!(
        respell_admissible_projected(session, rows.f_legacy, 1, false),
        respell_admissible_projected(session, rows.f_term, 1, false)
    );
    assert_eq!(
        respell_admissible_projected(session, rows.f_legacy, 1, false),
        Ok(vec![legacy_sym])
    );
}

fn check_non_split_rename_nns(
    ren: &RequalSession<'_, '_>,
    rows: &NonSplitNnsRows,
    tu: NsRef,
    legacy_ns: NsRef,
    in_ns: NsRef,
    mason_sym: Symbol,
    in_sym: Symbol,
) {
    // Leading `legacy` prefix keeps its own `tu` owner; unchanged spelling
    // refuses with `QualifierUnstable` because `legacy` was renamed to `mason`.
    for (label, leading) in [("v", rows.v_legacy), ("w", rows.w_legacy), ("s", rows.s_legacy)] {
        assert_eq!(ren.projected_ref_owner(leading), Ok(tu), "ren {label} owner");
        assert_eq!(
            respell_admissible_projected(ren, leading, 0, false),
            Err(RequalReason::QualifierUnstable),
            "ren {label} r0"
        );
    }
    assert_eq!(ren.projected_ref_owner(rows.v_term), Ok(legacy_ns));
    assert_eq!(respell_admissible_projected(ren, rows.v_term, 1, false), Ok(vec![mason_sym]));

    for (label, inner) in [("w", rows.w_in), ("s", rows.s_in)] {
        assert_eq!(ren.projected_ref_owner(inner), Ok(legacy_ns), "ren {label} in owner");
        assert_eq!(
            respell_admissible_projected(ren, inner, 1, false),
            Ok(vec![mason_sym]),
            "ren {label} in r1"
        );
    }
    assert_eq!(ren.projected_ref_owner(rows.w_term), Ok(in_ns));
    assert_eq!(
        respell_admissible_projected(ren, rows.w_term, 2, false),
        Ok(vec![mason_sym, in_sym])
    );

    assert_eq!(ren.projected_ref_owner(rows.f_legacy), ren.projected_ref_owner(rows.f_term));
    assert_eq!(ren.projected_ref_owner(rows.f_legacy), Ok(legacy_ns));
    for rooted in [false, true] {
        assert_eq!(
            respell_admissible_projected(ren, rows.f_legacy, 1, rooted),
            respell_admissible_projected(ren, rows.f_term, 1, rooted)
        );
        assert_eq!(
            respell_admissible_projected(ren, rows.f_legacy, 1, rooted),
            Ok(vec![mason_sym])
        );
    }
}

/// Non-split twin (`[namespace.qual]`, `[over.match.best]`): in identity and
/// whole-namespace rename sessions, `projected_ref_owner` uses the same gate as
/// `check_spelling` for `RefRole::Nns` prefix delegation. Non-call member
/// prefixes (`legacy::v`, `legacy::in::w`, `legacy::in::C::s`) keep their own
/// namespace owner and respell answers (no spurious `QualifierUnstable`), while
/// qualified selected-route call prefixes (`legacy::f(1)`) delegate consistently
/// with their terminal row.
#[test]
fn non_split_identity_and_rename_prefix_nns_match_gate() {
    let src = "\
namespace legacy {
  int v = 1;
  namespace in {
    int w = 2;
    struct C { static inline int s = 3; };
  }
  inline int f(int) { return 0; }
}
int main() { return legacy::v + legacy::in::w + legacy::in::C::s + legacy::f(1); }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("non_split_nns.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let legacy_decl = ns(ast, &["legacy"]);
            let in_decl = ns(ast, &["legacy", "in"]);
            let legacy_ns = NsRef::Real(legacy_decl);
            let in_ns = NsRef::Real(in_decl);
            let legacy_sym = ast.symbols().intern("legacy");
            let in_sym = ast.symbols().intern("in");
            let mason_sym = ast.symbols().intern("mason");

            let rows = NonSplitNnsRows {
                v_legacy: row(fe, src.find("legacy::v").unwrap(), RefRole::Nns),
                v_term: row(fe, src.find("legacy::v").unwrap() + "legacy::".len(), RefRole::Expr),
                w_legacy: row(fe, src.find("legacy::in::w").unwrap(), RefRole::Nns),
                w_in: row(fe, src.find("legacy::in::w").unwrap() + "legacy::".len(), RefRole::Nns),
                w_term: row(
                    fe,
                    src.find("legacy::in::w").unwrap() + "legacy::in::".len(),
                    RefRole::Expr,
                ),
                s_legacy: row(fe, src.find("legacy::in::C::s").unwrap(), RefRole::Nns),
                s_in: row(
                    fe,
                    src.find("legacy::in::C::s").unwrap() + "legacy::".len(),
                    RefRole::Nns,
                ),
                f_legacy: row(fe, src.find("legacy::f(1)").unwrap(), RefRole::Nns),
                f_term: row(
                    fe,
                    src.find("legacy::f(1)").unwrap() + "legacy::".len(),
                    RefRole::Expr,
                ),
            };

            let id_session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            check_non_split_identity_nns(
                &id_session,
                &rows,
                tu,
                legacy_ns,
                in_ns,
                legacy_sym,
                in_sym,
            );

            let mason_path = [mason_sym];
            let rename_cf = NsCounterfactual {
                rename_ns: &[(legacy_decl, &mason_path[..])],
                ..NsCounterfactual::NONE
            };
            let ren = RequalSession::new(ast, fe.sm, pp, &rename_cf);
            check_non_split_rename_nns(&ren, &rows, tu, legacy_ns, in_ns, mason_sym, in_sym);
        });
    }
}

/// WP-6391 ([namespace.memdef]/3, [class.friend]/11): a declarator that
/// redeclares a hidden friend, or a function a friend of a class template
/// declares first, and a friend declaration that names one have a complete
/// route set with the function selected, and the queries still refuse them:
/// lookup after the edit does not see a hidden friend. With a declaration
/// before the friend both are admitted.
#[test]
fn qualified_redeclarations_of_hidden_friends_stay_refused() {
    const REST: &str = "\
int legacy::f() { return 1; }
struct Host { friend int legacy::g(); };
";
    let cases = [
        ("class Box { friend int f(); friend int g(); };", "int stays();", false),
        (
            "template <class T> class Box { friend int f(); friend int g(); };\n  \
             template class Box<int>;",
            "int stays();",
            false,
        ),
        (
            "template <class T> class Box { friend int f(); friend int g(); };\n  \
             int f(); int g();",
            "int stays();",
            false,
        ),
        (
            "template <class T> class Box { friend int f(); friend int g(); };",
            "int f(); int g();",
            false,
        ),
        (
            "int f(); int g();\n  class Box { friend int f(); friend int g(); };",
            "int stays();",
            true,
        ),
    ];
    for (moved, stays, admitted) in cases {
        let src = format!("namespace legacy {{\n  {moved}\n  // CUT\n  {stays}\n}}\n{REST}");
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", &src);
            parse_at_compat(&path, &src, compat, |fe, _, _| {
                let refs = &fe.ast.written_refs;
                let session = split_at_cut(fe, &src, "// CUT");
                let acme = fe.ast.symbols().intern("acme");
                for (text, role) in [
                    ("int legacy::f()", RefRole::Redecl),
                    ("friend int legacy::g()", RefRole::Elaborated),
                ] {
                    let label = format!("c{compat} {text}\n{src}");
                    let id = row(fe, src.find(text).unwrap() + text.len() - 3, role);
                    assert!(refs.routes_complete(id), "{label}");
                    let [route] = refs.routes(id) else { panic!("{label}") };
                    assert!(refs.route_selected(id, route), "{label}");
                    let split = respell_admissible(&session, id, 1, NsRef::New(0), false);
                    let projected = respell_admissible_projected(&session, id, 1, false);
                    if admitted {
                        assert_eq!(split, Ok(vec![acme]), "{label}");
                        assert_eq!(projected, Ok(vec![acme]), "{label}");
                    } else {
                        assert_eq!(split, Err(RequalReason::QualifierUnstable), "{label}");
                        assert!(projected.is_err(), "{label}");
                    }
                    for (replaced, target) in
                        [(0, NsRef::Real(fe.ast.tu)), (1, NsRef::Real(fe.ast.tu))]
                    {
                        assert_eq!(
                            respell_admissible(&session, id, replaced, target, false),
                            Err(RequalReason::QualifierUnstable),
                            "{label}"
                        );
                    }
                }
            });
        }
    }
}

/// WP-6391: the other forms of a declarator that redeclares a hidden friend.
/// The set is complete with the function selected, the selected route is to
/// a hidden friend ([`FriendKind::Undeclared`]), and the queries refuse the
/// row. The friend of the last case matches no declaration: its row names no
/// entity, its set has what lookup found, and it is refused too.
#[test]
fn qualified_redeclaration_forms_of_hidden_friends_stay_refused() {
    // The part of the namespace that moves, the row's declaration with `@`
    // before the name, and the role of the row.
    let cases = [
        (
            "class Box { friend bool operator==(Box, int); };",
            "bool legacy::@operator==(Box, int) { return true; }",
            RefRole::Redecl,
            true,
        ),
        (
            "class Box { template <class T> friend int f(Box, T); };",
            "template <class T> int legacy::@f(Box, T) { return 1; }",
            RefRole::Redecl,
            true,
        ),
        (
            "class Box { template <class T> friend int f(Box, T); };",
            "struct Host { friend int legacy::@f(legacy::Box, int); };",
            RefRole::SpecTarget,
            true,
        ),
        (
            "inline namespace v1 { class Box { friend int f(Box); }; }",
            "int legacy::@f(Box) { return 1; }",
            RefRole::Redecl,
            true,
        ),
        (
            "class Box { friend int f(Box); };\n  class Can { friend int f(Box); };",
            "struct Host { friend int legacy::@f(legacy::Box); };",
            RefRole::Elaborated,
            true,
        ),
        (
            "class Box { friend int f(Box); };\n  int f(int);",
            "struct Host { friend int legacy::@f(long); };",
            RefRole::Elaborated,
            false,
        ),
    ];
    for (moved, declaration, role, matches) in cases {
        let (before, after) = declaration.split_once('@').unwrap();
        // What refuses the row under another namespace, without its
        // qualifier, and under the global namespace.
        let refusals = match (matches, role) {
            (false, _) => [RequalReason::NoEvidence; 3],
            (true, RefRole::SpecTarget) => [
                RequalReason::QualifierUnstable,
                RequalReason::QualifierUnstable,
                RequalReason::UnsupportedForm,
            ],
            (true, _) => [RequalReason::QualifierUnstable; 3],
        };
        let head =
            format!("namespace legacy {{\n  {moved}\n  // CUT\n  int stays();\n}}\n{before}");
        let src = format!("{head}{after}\n");
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", &src);
            let check = |fe: &FrontEnd<'_, '_>| {
                let refs = &fe.ast.written_refs;
                let session = split_at_cut(fe, &src, "// CUT");
                let label = format!("c{compat}\n{src}");
                let id = row(fe, head.len(), role);
                assert!(refs.routes_complete(id), "{label}");
                assert_eq!(refs.get(id).entity.is_some(), matches, "{label}");
                let [route] = refs.routes(id) else { panic!("{label}") };
                let hidden =
                    fe.ast.decls.get(route.found).misc().friend() == FriendKind::Undeclared;
                assert_eq!((refs.route_selected(id, route), hidden), (matches, matches), "{label}");
                let tu = NsRef::Real(fe.ast.tu);
                for ((replaced, target), refusal) in
                    [(1, NsRef::New(0)), (0, tu), (1, tu)].into_iter().zip(refusals)
                {
                    let answer = respell_admissible(&session, id, replaced, target, false);
                    assert_eq!(answer, Err(refusal), "{label}");
                }
                let projected = respell_admissible_projected(&session, id, 1, false);
                assert!(projected.is_err(), "{label}");
            };
            let compat = format!("-fclang-compat={compat}");
            let args = ["-std=c++20", "-fsyntax-only", &compat, path.to_str().unwrap()];
            let report =
                run_front_end("kiln++", &args.map(str::to_owned), options(), check).unwrap();
            assert_eq!(report.errors, u32::from(!matches), "{:?}\n{src}", report.first_error);
            assert!(report.value.is_some(), "{src}");
        }
    }
}
