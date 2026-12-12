//! WP-4969: `NamespaceLookupAt` verifies the written namespace path of a
//! `UsingDirective`, `NamespaceAlias`, or `Using` declaration at its exact
//! point of declaration under the counterfactual view (`[namespace.udir]`,
//! `[basic.lookup.unqual]`, `[basic.lookup.qual]`), rather than refusing
//! with `NsViewError::Unanswerable` whenever another root (nominated later,
//! unnominated in `new_ns`, or nominated in an unrelated scope) also holds a
//! same-named inner namespace (`llvm::detail` + `acme::detail`).

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NewNs, NsCounterfactual, NsRef, NsViewError};
use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Loc;

use super::{Scratch, ns, parse_at_compat, row};

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

/// Compiles (and runs when `accept`) `source` with `clang++-<compat>`, or
/// verifies that clang rejects it when `!accept`.
fn clang(scratch: &Scratch, label: &str, source: &str, compat: u8, accept: bool) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).arg("-std=c++20").arg(&path).arg("-o").arg(&exe).output() {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{compiler} {label}: {e}"),
        };
    if !accept {
        assert!(!output.status.success(), "{compiler} {label} unexpectedly accepted:\n{source}");
        return;
    }
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} {label} returned {status}:\n{source}");
}

fn loc_of(fe: &kiln_driver::front_end::FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn tu_directive_named(ast: &kiln_ast::Ast, target: kiln_ast::DeclId) -> kiln_ast::DeclId {
    let target = ast.primary_context(target);
    ast.members(ast.tu)
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::UsingDirective
                && ast.using_target(d).map(|t| ast.primary_context(t)) == Some(target)
        })
        .expect("using-directive in TU")
}

/// Both roots hold `detail` (`llvm::detail` and `acme::detail`), with
/// `using namespace llvm; using namespace detail;` at file scope and
/// `using namespace acme;` added at `/*P*/` after `using namespace detail;`.
/// Per `[namespace.udir]`/`[basic.lookup.unqual]`, `using namespace detail;`
/// still unambiguously names `llvm::detail` at its declaration point, while
/// unqualified `detail` at the queried point after `/*P*/` is genuinely
/// ambiguous (`QualifierUnstable`), and respelling certifies with clang 19/22
/// parity.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn wp4969_two_roots_with_detail_after_directive_answers_and_requalifies() {
    let src = "namespace llvm {
  int dep_anchor();
  namespace detail {
    struct Big { int v; };
    Big make(const Big &a, long b);
    Big operator+(const Big &a, long b);
  }
}
namespace acme {
  namespace detail {
    int other();
  }
}
namespace holder { using namespace acme; }
using namespace llvm;
using namespace detail;
/*P*/
Big detail::make(const Big &a, long b) { return Big{a.v + int(b)}; }
Big detail::operator+(const Big &a, long b) { return Big{a.v + int(b)}; }
int main() {
  Big b{40};
  return (make(b, 2).v == 42 && (b + 2).v == 42) ? 0 : 1;
}
";
    let scratch = Scratch::new();
    let file = scratch.write("two_roots.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let detail = ns(ast, &["llvm", "detail"]);
            let target = NsRef::Real(detail);
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .expect("holder using namespace acme");
            let paste = loc_of(fe, src, "/*P*/");
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let places = [(donor, paste)];

            // Direct NamespaceLookupAt queries must answer instead of Unanswerable.
            let lookup = NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &places).unwrap();
            let make_loc = loc_of(fe, src, "detail::make");
            let det_res = lookup
                .lookup(
                    make_loc,
                    ast.tu,
                    &[],
                    false,
                    DeclName::ident(ast.symbols().intern("detail")),
                    LookupKind::Nested,
                )
                .expect("detail lookup must answer")
                .expect("detail lookup must produce PositionedLookup");
            assert!(
                matches!(det_res.found, NsLookupResult::Ambiguous(_)),
                "expected Ambiguous for `detail` after /*P*/, got {:?}",
                det_res.found
            );
            let big_res = lookup
                .lookup(
                    make_loc,
                    ast.tu,
                    &[],
                    false,
                    DeclName::ident(ast.symbols().intern("Big")),
                    LookupKind::Ordinary,
                )
                .expect("Big lookup must answer")
                .expect("Big lookup must produce PositionedLookup");
            assert!(
                matches!(big_res.found, NsLookupResult::Found(ref v) if v.len() == 1),
                "expected unambiguous Big, got {:?}",
                big_res.found
            );
            assert!(lookup.ns_closure(NsRef::Real(ast.tu)).is_ok());

            // Requal over plain identifier and operator-function-id from the repro.
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let id_make =
                row(fe, src.find("detail::make").unwrap() + "detail::".len(), RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, id_make, 0, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable),
                "plain identifier must report QualifierUnstable, not NoEvidence"
            );
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                respell_namespace_declarator_admissible(&session, id_make, 1, target, form)
                    .unwrap_or_else(|r| panic!("compat {compat} make {form:?}: {r:?}"));
            }

            let id_op =
                row(fe, src.find("detail::operator+").unwrap() + "detail::".len(), RefRole::Redecl);
            assert_eq!(
                ast.decls.get(ast.written_refs.declared(id_op).unwrap()).name(),
                DeclName::operator(OverloadedOperator::Plus)
            );
            assert_eq!(
                respell_admissible(&session, id_op, 0, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable),
                "operator-function-id must report QualifierUnstable, not NoEvidence"
            );
            assert_eq!(
                respell_admissible(&session, id_op, 1, target, true),
                Err(RequalReason::QualifierGlues)
            );
            respell_namespace_declarator_admissible(&session, id_op, 1, target, Unrooted)
                .unwrap_or_else(|r| panic!("compat {compat} operator+ Unrooted: {r:?}"));
        });

        // Counterfactual program parity with clang 19 & 22:
        let with_acme = src.replacen("/*P*/", "using namespace acme;", 1);
        clang(&scratch, "two-roots-orig-ambig", &with_acme, compat, false);
        let respelled = with_acme.replacen("detail::make", "llvm::detail::make", 1).replacen(
            "detail::operator+",
            "llvm::detail::operator+",
            1,
        );
        clang(&scratch, "two-roots-respelled", &respelled, compat, true);
        let rooted_make = with_acme.replacen("detail::make", "(::llvm::detail::make)", 1).replacen(
            "detail::operator+",
            "(::llvm::detail::operator+)",
            1,
        );
        clang(&scratch, "two-roots-rooted", &rooted_make, compat, true);
    }
}

/// One root only (no second `detail` nominated at the queried point):
/// - `new_ns` creating `acme` + `acme::detail` when `acme` is NOT nominated
///   (previously refused by `touches_names` on `new_ns` name `"detail"`),
/// - nominating a second root `acme` that has NO `detail` (both before and
///   after `using namespace detail;`),
/// - nominating `acme` (which DOES have `acme::detail`) inside an unrelated
///   sibling namespace.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks one-root and unnominated new_ns cases with clang parity"
)]
fn wp4969_one_root_only_and_unnominated_new_ns_detail_answer_cleanly() {
    let src = "namespace llvm {
  namespace detail {
    struct Big { int v; };
    Big make(const Big &a, long b);
  }
}
namespace acme_nodet { int z(); }
namespace acme_withdet { namespace detail { int other(); } }
namespace holder {
  using namespace acme_nodet;
  using namespace acme_withdet;
}
namespace unrelated {}
using namespace llvm;
/*BEFORE*/
using namespace detail;
/*AFTER*/
Big detail::make(const Big &a, long b) { return Big{a.v + int(b)}; }
int main() { return make(Big{1}, 2).v == 3 ? 0 : 1; }
";
    let scratch = Scratch::new();
    let file = scratch.write("one_root.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let detail = ns(ast, &["llvm", "detail"]);
            let target = NsRef::Real(detail);
            let id_make =
                row(fe, src.find("detail::make").unwrap() + "detail::".len(), RefRole::Redecl);
            let make_loc = loc_of(fe, src, "detail::make");

            // (a) `new_ns` adds `new_root` and `new_root::detail`, unnominated.
            let new_ns = [
                NewNs {
                    parent: NsRef::Real(ast.tu),
                    name: ast.symbols().intern("new_root"),
                    inline: false,
                },
                NewNs {
                    parent: NsRef::New(0),
                    name: ast.symbols().intern("detail"),
                    inline: false,
                },
            ];
            let cf_new = NsCounterfactual { new_ns: &new_ns, ..NsCounterfactual::NONE };
            let lookup = NamespaceLookupAt::new(ast, fe.sm, &cf_new).unwrap();
            let det = lookup
                .lookup(
                    make_loc,
                    ast.tu,
                    &[],
                    false,
                    DeclName::ident(ast.symbols().intern("detail")),
                    LookupKind::Nested,
                )
                .expect("unnominated new_ns detail must not cause Unanswerable")
                .expect("detail lookup must produce PositionedLookup");
            assert!(matches!(det.found, NsLookupResult::Found(ref v) if v.len() == 1));
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_new);
            respell_admissible(&session, id_make, 0, NsRef::Real(ast.tu), false)
                .expect("unchanged spelling certifies with unnominated new_ns detail");
            respell_namespace_declarator_admissible(&session, id_make, 1, target, Unrooted)
                .expect("respelled form certifies with unnominated new_ns detail");

            // (b) Nominating `acme_nodet` (no `detail`) either before or after
            // `using namespace detail;` leaves `detail` unambiguous.
            let holder = ns(ast, &["holder"]);
            let nodet_dir = ast
                .members(holder)
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::UsingDirective
                        && ast.using_target(d).map(|t| ast.primary_context(t))
                            == Some(ast.primary_context(ns(ast, &["acme_nodet"])))
                })
                .unwrap();
            for marker in ["/*BEFORE*/", "/*AFTER*/"] {
                let paste = loc_of(fe, src, marker);
                let cf = NsCounterfactual {
                    add: &[(NsRef::Real(ast.tu), nodet_dir)],
                    ..NsCounterfactual::NONE
                };
                let places = [(nodet_dir, paste)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap();
                respell_admissible(&session, id_make, 0, NsRef::Real(ast.tu), false)
                    .unwrap_or_else(|r| panic!("{marker}: {r:?}"));
            }

            // (c) Adding `using namespace acme_withdet;` into an unrelated
            // sibling namespace (even unplaced) cannot affect TU's directive.
            let withdet_dir = ast
                .members(holder)
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::UsingDirective
                        && ast.using_target(d).map(|t| ast.primary_context(t))
                            == Some(ast.primary_context(ns(ast, &["acme_withdet"])))
                })
                .unwrap();
            let cf_sib = NsCounterfactual {
                add: &[(NsRef::Real(ns(ast, &["unrelated"])), withdet_dir)],
                ..NsCounterfactual::NONE
            };
            let session_sib = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_sib);
            respell_admissible(&session_sib, id_make, 0, NsRef::Real(ast.tu), false)
                .expect("directive in unrelated sibling namespace must not refuse TU lookup");
        });

        // Clang 19 & 22 accept all three counterfactuals.
        let with_new_ns =
            src.replacen("/*BEFORE*/", "namespace new_root { namespace detail {} }", 1);
        clang(&scratch, "one-root-new-ns", &with_new_ns, compat, true);
        let with_nodet_before = src.replacen("/*BEFORE*/", "using namespace acme_nodet;", 1);
        clang(&scratch, "one-root-nodet-before", &with_nodet_before, compat, true);
        let with_sibling = src.replacen(
            "namespace unrelated {}",
            "namespace unrelated { using namespace acme_withdet; }",
            1,
        );
        clang(&scratch, "one-root-sibling", &with_sibling, compat, true);
    }
}

/// Genuinely ambiguous or ill-formed counterfactuals MUST refuse with
/// `NsViewError::Unanswerable(d_using_detail)` (never silently pretend
/// `using namespace detail;` is well-formed when clang 19/22 reject it).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks all ill-formed/ambiguous directive refusals with clang parity"
)]
fn wp4969_genuinely_ambiguous_or_ill_formed_directive_must_refuse() {
    let src = "namespace llvm {
  namespace detail {
    struct Big { int v; };
    Big make(const Big &a, long b);
  }
}
namespace acme {
  namespace detail {
    int other();
  }
}
namespace holder { using namespace acme; }
using namespace llvm;
/*BEFORE*/
using namespace detail;
Big detail::make(const Big &a, long b) { return Big{a.v + int(b)}; }
int main() { return make(Big{1}, 2).v == 3 ? 0 : 1; }
";
    let scratch = Scratch::new();
    let file = scratch.write("ambig_dir.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let llvm_ns = ns(ast, &["llvm"]);
            let detail_ns = ns(ast, &["llvm", "detail"]);
            let d_using_llvm = tu_directive_named(ast, llvm_ns);
            let d_using_detail = tu_directive_named(ast, detail_ns);
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let make_loc = loc_of(fe, src, "detail::make");
            let before = loc_of(fe, src, "/*BEFORE*/");
            let id_make =
                row(fe, src.find("detail::make").unwrap() + "detail::".len(), RefRole::Redecl);
            let big = DeclName::ident(ast.symbols().intern("Big"));

            // (a) `using namespace acme;` placed BEFORE `using namespace detail;`:
            // `using namespace detail;` is itself ambiguous and ill-formed.
            let cf_before =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let lookup_before =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf_before, &[(donor, before)])
                    .unwrap();
            assert_eq!(
                lookup_before.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail))
            );
            let before_places = [(donor, before)];
            let session_before = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_before,
                &before_places,
            )
            .unwrap();
            assert!(
                respell_namespace_declarator_admissible(
                    &session_before,
                    id_make,
                    1,
                    NsRef::Real(detail_ns),
                    Unrooted
                )
                .is_err(),
                "must refuse requal when `using namespace detail;` is itself ambiguous"
            );

            // (b) `using namespace acme;` added to TU WITHOUT placement: order
            // relative to `using namespace detail;` is unknown -> must refuse.
            let lookup_unplaced = NamespaceLookupAt::new(ast, fe.sm, &cf_before).unwrap();
            assert_eq!(
                lookup_unplaced.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(donor))
            );

            // (c) `new_ns` creating `::detail` at TU scope (unplaced) or
            // `inline namespace acme2 { namespace detail {} }` at TU scope -> must refuse.
            let tu_detail = [NewNs {
                parent: NsRef::Real(ast.tu),
                name: ast.symbols().intern("detail"),
                inline: false,
            }];
            let cf_tu_det = NsCounterfactual { new_ns: &tu_detail, ..NsCounterfactual::NONE };
            let lookup_tu_det = NamespaceLookupAt::new(ast, fe.sm, &cf_tu_det).unwrap();
            assert_eq!(
                lookup_tu_det.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail))
            );

            let inline_detail = [
                NewNs {
                    parent: NsRef::Real(ast.tu),
                    name: ast.symbols().intern("acme2"),
                    inline: true,
                },
                NewNs {
                    parent: NsRef::New(0),
                    name: ast.symbols().intern("detail"),
                    inline: false,
                },
            ];
            let cf_inl = NsCounterfactual { new_ns: &inline_detail, ..NsCounterfactual::NONE };
            let lookup_inl = NamespaceLookupAt::new(ast, fe.sm, &cf_inl).unwrap();
            assert_eq!(
                lookup_inl.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail))
            );

            // (d) Transitive nomination: adding `using namespace acme;` inside
            // `llvm` before `using namespace detail;` makes `detail` ambiguous.
            let cf_trans = NsCounterfactual {
                add: &[(NsRef::Real(llvm_ns), donor)],
                ..NsCounterfactual::NONE
            };
            let lookup_trans =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf_trans, &[(donor, before)])
                    .unwrap();
            assert_eq!(
                lookup_trans.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail))
            );

            // (e) Removing `using namespace llvm;` breaks `using namespace detail;`.
            let cf_rm = NsCounterfactual {
                remove: &[(NsRef::Real(ast.tu), d_using_llvm)],
                ..NsCounterfactual::NONE
            };
            let lookup_rm = NamespaceLookupAt::new(ast, fe.sm, &cf_rm).unwrap();
            assert_eq!(
                lookup_rm.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail))
            );
        });

        // Clang 19 & 22 reject every one of these counterfactuals.
        let before_acme = src.replacen("/*BEFORE*/", "using namespace acme;", 1);
        clang(&scratch, "ambig-before-acme", &before_acme, compat, false);
        let before_tu_det = src.replacen("/*BEFORE*/", "namespace detail {}", 1);
        clang(&scratch, "ambig-tu-detail", &before_tu_det, compat, false);
        let before_inl =
            src.replacen("/*BEFORE*/", "inline namespace acme2 { namespace detail {} }", 1);
        clang(&scratch, "ambig-inline-detail", &before_inl, compat, false);
        let before_trans =
            src.replacen("/*BEFORE*/", "namespace llvm { using namespace acme; }", 1);
        clang(&scratch, "ambig-transitive", &before_trans, compat, false);
        let rm_llvm = src.replacen("using namespace llvm;", "", 1);
        clang(&scratch, "illformed-rm-llvm", &rm_llvm, compat, false);
    }
}

/// Namespace alias (`namespace d = detail; using namespace d;`) and
/// using-declaration (`using detail::Big;`) declared before a second root's
/// `using namespace acme;` still resolve cleanly, and refuse when `acme` is
/// nominated before them.
#[test]
fn wp4969_alias_and_using_decl_with_two_roots() {
    let src = "namespace llvm {
  namespace detail {
    struct Big { int v; };
    Big make(const Big &a, long b);
  }
}
namespace acme {
  namespace detail { int other(); }
}
namespace holder { using namespace acme; }
using namespace llvm;
/*BEFORE*/
namespace d = detail;
using namespace d;
using detail::Big;
/*AFTER*/
Big detail::make(const Big &a, long b) { return Big{a.v + int(b)}; }
int main() { return make(Big{1}, 2).v == 3 ? 0 : 1; }
";
    let scratch = Scratch::new();
    let file = scratch.write("alias_using.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let make_loc = loc_of(fe, src, "detail::make");
            let big = DeclName::ident(ast.symbols().intern("Big"));
            let detail = DeclName::ident(ast.symbols().intern("detail"));

            // After `d`, `using namespace d;`, and `using detail::Big;`: answers!
            let after = loc_of(fe, src, "/*AFTER*/");
            let lookup_after =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, after)]).unwrap();
            let big_res = lookup_after
                .lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary)
                .expect("Big via alias + using-decl must answer when acme is nominated after")
                .expect("Big lookup must produce PositionedLookup");
            assert!(matches!(big_res.found, NsLookupResult::Found(ref v) if v.len() == 1));
            let det_res = lookup_after
                .lookup(make_loc, ast.tu, &[], false, detail, LookupKind::Nested)
                .expect("detail lookup after acme must report Ambiguous")
                .expect("detail lookup must produce PositionedLookup");
            assert!(matches!(det_res.found, NsLookupResult::Ambiguous(_)));

            // Before `namespace d = detail;`: ill-formed, must refuse.
            let before = loc_of(fe, src, "/*BEFORE*/");
            let lookup_before =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, before)]).unwrap();
            assert!(
                matches!(
                    lookup_before.lookup(make_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                    Err(NsViewError::Unanswerable(_))
                ),
                "must refuse when acme is nominated before `namespace d = detail;`"
            );
        });

        let after_ok = src.replacen("/*AFTER*/", "using namespace acme;", 1).replacen(
            "detail::make",
            "llvm::detail::make",
            1,
        );
        clang(&scratch, "alias-using-after-ok", &after_ok, compat, true);
        let before_bad = src.replacen("/*BEFORE*/", "using namespace acme;", 1).replacen(
            "detail::make",
            "llvm::detail::make",
            1,
        );
        clang(&scratch, "alias-using-before-bad", &before_bad, compat, false);
    }
}

/// `[namespace.udir]` / `[basic.lookup.qual]`: a multi-component written path
/// (`using namespace llvm::detail;`) resolves its qualifier component (`llvm`)
/// as `LookupKind::Nested` before resolving its terminal component (`detail`)
/// inside that namespace. Nominating `acme` (which contains both `acme::llvm`
/// and `acme::detail`) after the directive lets lookups after it answer;
/// nominating `acme` before the directive makes `llvm` ambiguous and must
/// refuse, matching clang 19 and 22.
#[test]
fn wp4969_multi_component_written_path_and_nested_kind() {
    let src = "namespace llvm { namespace detail { struct Big { int v; }; } }
namespace acme { namespace detail { int other(); } namespace llvm { int q(); } }
namespace holder { using namespace acme; }
/*B*/
using namespace llvm::detail;
/*A*/
Big b{1};
int main() { return b.v == 1 ? 0 : 1; }
";
    let scratch = Scratch::new();
    let file = scratch.write("multi_component.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let d_using_llvm_detail = ast
                .members(ast.tu)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let use_loc = loc_of(fe, src, "Big b");
            let big = DeclName::ident(ast.symbols().intern("Big"));

            // Placed at /*A*/ (after `using namespace llvm::detail;`): answers!
            let loc_a = loc_of(fe, src, "/*A*/");
            let lookup_a =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, loc_a)]).unwrap();
            let res_a = lookup_a
                .lookup(use_loc, ast.tu, &[], false, big, LookupKind::Ordinary)
                .expect("Big lookup must answer when acme is nominated after llvm::detail")
                .expect("Big lookup must produce PositionedLookup");
            assert!(
                matches!(res_a.found, NsLookupResult::Found(ref v) if v.len() == 1),
                "expected Found(1) for Big at /*A*/, got {:?}",
                res_a.found
            );

            // Placed at /*B*/ (before `using namespace llvm::detail;`): `llvm` is ambiguous -> refuse!
            let loc_b = loc_of(fe, src, "/*B*/");
            let lookup_b =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, loc_b)]).unwrap();
            assert_eq!(
                lookup_b.lookup(use_loc, ast.tu, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_llvm_detail)),
                "must refuse when acme::llvm makes `llvm` ambiguous before `using namespace llvm::detail;`"
            );
        });

        let at_a = src.replacen("/*A*/", "using namespace acme;", 1);
        clang(&scratch, "multi-comp-after-ok", &at_a, compat, true);
        let at_b = src.replacen("/*B*/", "using namespace acme;", 1);
        clang(&scratch, "multi-comp-before-bad", &at_b, compat, false);
    }

    // Qualifier lookup uses `LookupKind::Nested` (ignoring ordinary variables
    // of the same name): nominating a namespace with `int llvm` before
    // `using namespace llvm::detail;` keeps `llvm::detail` unambiguous.
    let nested_src = "namespace llvm { namespace detail { struct Big { int v; }; } }
namespace acme { namespace detail { int other(); } int llvm = 0; }
namespace holder { using namespace acme; }
/*B*/
using namespace llvm::detail;
Big b{1};
int main() { return b.v == 1 ? 0 : 1; }
";
    let nested_file = scratch.write("multi_component_nested_kind.cpp", nested_src);
    for compat in [19, 22] {
        parse_at_compat(&nested_file, nested_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let use_loc = loc_of(fe, nested_src, "Big b");
            let loc_b = loc_of(fe, nested_src, "/*B*/");
            let big = DeclName::ident(ast.symbols().intern("Big"));
            let lookup =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, loc_b)]).unwrap();
            let res = lookup
                .lookup(use_loc, ast.tu, &[], false, big, LookupKind::Ordinary)
                .expect("ordinary `acme::llvm` var must not break `using namespace llvm::detail;`")
                .expect("Big lookup must produce PositionedLookup");
            assert!(matches!(res.found, NsLookupResult::Found(ref v) if v.len() == 1));
        });

        let nested_at_b = nested_src.replacen("/*B*/", "using namespace acme;", 1);
        clang(&scratch, "multi-comp-nested-var-ok", &nested_at_b, compat, true);
    }
}

/// `[namespace.udir]/2` / `[basic.lookup.unqual]`: directives inside a
/// non-global namespace (`namespace app`) nominate members at the nearest
/// common ancestor of the enclosing namespace and the nominated namespace.
/// Adding `using namespace acme;` before `app` makes `using namespace detail;`
/// ambiguous and must refuse; adding it between two `namespace app` blocks
/// keeps `Big` unambiguous (`Found(1)`) while reporting `detail` as
/// `Ambiguous(2)` in the second `app` block, matching clang 19 and 22.
#[test]
fn wp4969_non_global_namespace_directive_nearest_common_ancestor() {
    let src = "namespace llvm { namespace detail { struct Big { int v; }; } }
namespace acme { namespace detail { int other(); } }
namespace holder { using namespace acme; }
/*BEFORE*/
namespace app {
  using namespace llvm;
  using namespace detail;
  Big b{1};
}
/*BETWEEN*/
namespace app {
  Big c{2};
  /*AMBIG_CHECK*/
}
int main() { return app::b.v + app::c.v == 3 ? 0 : 1; }
";
    let scratch = Scratch::new();
    let file = scratch.write("non_global_ns.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let app = ns(ast, &["app"]);
            let donor = ast
                .members(ns(ast, &["holder"]))
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let d_using_detail = ast
                .members(app)
                .filter(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .nth(1)
                .unwrap();
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(ast.tu), donor)], ..NsCounterfactual::NONE };
            let use_c = loc_of(fe, src, "Big c");
            let big = DeclName::ident(ast.symbols().intern("Big"));
            let detail = DeclName::ident(ast.symbols().intern("detail"));

            // Adding `using namespace acme;` before `namespace app`: `detail` is ambiguous -> refuse.
            let loc_before = loc_of(fe, src, "/*BEFORE*/");
            let lookup_before =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, loc_before)])
                    .unwrap();
            assert_eq!(
                lookup_before.lookup(use_c, app, &[], false, big, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_using_detail)),
                "must refuse when acme is nominated before app's `using namespace detail;`"
            );

            // Adding `using namespace acme;` between the two `app` blocks:
            // `Big` in second `app` block is Found(1); `detail` is Ambiguous(2).
            let loc_between = loc_of(fe, src, "/*BETWEEN*/");
            let lookup_between =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(donor, loc_between)])
                    .unwrap();
            let big_res = lookup_between
                .lookup(use_c, app, &[], false, big, LookupKind::Ordinary)
                .expect("Big in second app block must answer")
                .expect("Big lookup must produce PositionedLookup");
            assert!(
                matches!(big_res.found, NsLookupResult::Found(ref v) if v.len() == 1),
                "expected Found(1) for Big in second app block, got {:?}",
                big_res.found
            );
            let det_res = lookup_between
                .lookup(use_c, app, &[], false, detail, LookupKind::Nested)
                .expect("detail in second app block must answer with Ambiguous")
                .expect("detail lookup must produce PositionedLookup");
            assert!(
                matches!(det_res.found, NsLookupResult::Ambiguous(ref v) if v.len() == 2),
                "expected Ambiguous(2) for detail in second app block, got {:?}",
                det_res.found
            );
        });

        let before_bad = src.replacen("/*BEFORE*/", "using namespace acme;", 1);
        clang(&scratch, "nonglobal-before-bad", &before_bad, compat, false);
        let between_ok = src.replacen("/*BETWEEN*/", "using namespace acme;", 1);
        clang(&scratch, "nonglobal-between-ok", &between_ok, compat, true);
        let between_ambig = between_ok.replacen("/*AMBIG_CHECK*/", "detail::Big d{3};", 1);
        clang(&scratch, "nonglobal-between-detail-ambig", &between_ambig, compat, false);
    }
}
