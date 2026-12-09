//! WP-4984: opening using-directive visibility is position-aware
//! (`[namespace.udir]/2`): a `using`-directive written later in an opening
//! does not affect lookup for uses before it, and does apply to uses from its
//! point onward.

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef, lookup_in_namespace};
use kiln_ast::written_refs::RefRole;
use kiln_driver::{RequalReason, RequalSession, requal_admissible, respell_admissible};

use super::{Scratch, lookup, name, ns, parse, parse_at_compat, row};

fn run_clang_status(
    scratch: &Scratch,
    compat: u8,
    tag: &str,
    program: &str,
) -> Option<Result<i32, String>> {
    let path = scratch.0.join(format!("{tag}-c{compat}.cpp"));
    let exe = path.with_extension("run");
    std::fs::write(&path, program).unwrap();
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {tag}: {e}"),
    };
    if !out.status.success() {
        return Some(Err(String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    let status = Command::new(&exe).status().unwrap();
    Some(Ok(status.code().unwrap_or(-1)))
}

fn assert_clang_exit(scratch: &Scratch, tag: &str, program: &str, expected: i32) {
    for compat in [19, 22] {
        if let Some(res) = run_clang_status(scratch, compat, tag, program) {
            match res {
                Ok(code) => assert_eq!(
                    code, expected,
                    "clang++-{compat} {tag}: expected exit {expected}, got {code}\n{program}"
                ),
                Err(diag) => panic!("clang++-{compat} {tag} failed to compile:\n{diag}\n{program}"),
            }
        }
    }
}

fn assert_clang_rejects(scratch: &Scratch, tag: &str, program: &str) {
    for compat in [19, 22] {
        if let Some(res) = run_clang_status(scratch, compat, tag, program) {
            assert!(
                res.is_err(),
                "clang++-{compat} {tag} unexpectedly compiled (exit {:?}):\n{program}",
                res.ok()
            );
        }
    }
}

/// `[namespace.udir]/2`: a `using namespace b;` written later in `namespace n`
/// does not affect an earlier call `f(1)` (which resolves to `a::f(long)`),
/// while it does affect a later call `f(1)` (which resolves to `b::f(int)`).
#[test]
fn wp4984_later_directive_does_not_affect_earlier_call_and_does_affect_later_call() {
    let scratch = Scratch::new();
    let src = concat!(
        "namespace a { int f(long) { return 1; } }\n",
        "namespace b { int f(int) { return 2; } }\n",
        "namespace c { }\n",
        "namespace n {\n",
        "  using namespace a;\n",
        "  int g() { return f(1); }\n",
        "  using namespace b;\n",
        "  int h() { return f(1); }\n",
        "}\n",
    );
    let moved_bf = src
        .replace("namespace b { int f(int) { return 2; } }", "namespace b { }")
        .replace("namespace c { }", "namespace c { int f(int) { return 2; } }");

    assert_clang_exit(
        &scratch,
        "udir-call-orig",
        &format!("{src}int main() {{ return (n::g() == 1 && n::h() == 2) ? 0 : 1; }}\n"),
        0,
    );
    assert_clang_exit(
        &scratch,
        "udir-call-moved-bf",
        &format!("{moved_bf}int main() {{ return (n::g() == 1 && n::h() == 1) ? 0 : 1; }}\n"),
        0,
    );

    let file = scratch.write("udir_call.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let a_ns = NsRef::Real(ns(ast, &["a"]));
            let b_ns = NsRef::Real(ns(ast, &["b"]));
            let c_ns = NsRef::Real(ns(ast, &["c"]));
            let tu = NsRef::Real(ast.tu);
            let bf = lookup(ast, ns(ast, &["b"]), "f");

            let early_f = row(fe, src.find("f(1)").unwrap(), RefRole::Expr);
            let late_f = row(fe, src.rfind("f(1)").unwrap(), RefRole::Expr);

            let cf = NsCounterfactual {
                remove: &[(b_ns, bf)],
                add: &[(c_ns, bf)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);

            // Moving `b::f` away does not affect `g()` (before `using namespace b;`):
            // both keeping unqualified `f` and qualifying to `a::f` certify.
            assert_eq!(respell_admissible(&session, early_f, 0, tu, false), Ok(vec![]));
            assert_eq!(
                requal_admissible(&session, early_f, a_ns, false),
                Ok(vec![ast.symbols().intern("a")])
            );

            // `h()` is after `using namespace b;`, so moving `b::f` away changes its
            // candidate set (`{a::f, b::f}` -> `{a::f}`): both must refuse.
            assert_eq!(
                respell_admissible(&session, late_f, 0, tu, false),
                Err(RequalReason::QualifierUnstable)
            );
            assert_eq!(
                requal_admissible(&session, late_f, a_ns, false),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// `[namespace.udir]/2`: moving `int m() { return f(1); }` into `namespace n`
/// before `using namespace b;` keeps `f(1)` bound to `a::f(long)`, whereas
/// pasting it after `using namespace b;` changes lookup to include `b::f(int)`.
#[test]
fn wp4984_moved_function_paste_before_vs_after_directive() {
    let scratch = Scratch::new();
    let src = concat!(
        "namespace a { int f(long) { return 1; } }\n",
        "namespace b { int f(int) { return 2; } }\n",
        "namespace src {\n",
        "  using namespace a;\n",
        "  int m() { return f(1); }\n",
        "}\n",
        "namespace n {\n",
        "  using namespace a;\n",
        "  int early_anchor() { return 0; }\n",
        "  using namespace b;\n",
        "  int late_anchor() { return 0; }\n",
        "}\n",
    );
    let pasted_early = src
        .replace("  int m() { return f(1); }\n", "")
        .replace("  int early_anchor()", "  int m() { return f(1); }\n  int early_anchor()");
    let pasted_late = src
        .replace("  int m() { return f(1); }\n", "")
        .replace("  int late_anchor()", "  int m() { return f(1); }\n  int late_anchor()");

    assert_clang_exit(
        &scratch,
        "move-m-orig",
        &format!("{src}int main() {{ return src::m() == 1 ? 0 : 1; }}\n"),
        0,
    );
    assert_clang_exit(
        &scratch,
        "move-m-early",
        &format!("{pasted_early}int main() {{ return n::m() == 1 ? 0 : 1; }}\n"),
        0,
    );
    assert_clang_exit(
        &scratch,
        "move-m-late",
        &format!("{pasted_late}int main() {{ return n::m() == 2 ? 0 : 1; }}\n"),
        0,
    );

    let file = scratch.write("move_m.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let src_ns = NsRef::Real(ns(ast, &["src"]));
            let n_ns = NsRef::Real(ns(ast, &["n"]));
            let tu = NsRef::Real(ast.tu);
            let m_fn = lookup(ast, ns(ast, &["src"]), "m");
            let f_ref = row(fe, src.find("f(1)").unwrap(), RefRole::Expr);

            let cf = NsCounterfactual {
                remove: &[(src_ns, m_fn)],
                add: &[(n_ns, m_fn)],
                ..NsCounterfactual::NONE
            };
            let main_fid = fe.main_file.unwrap();
            let early_loc = fe
                .sm
                .loc(main_fid, u32::try_from(src.find("int early_anchor()").unwrap()).unwrap());
            let late_loc =
                fe.sm.loc(main_fid, u32::try_from(src.find("int late_anchor()").unwrap()).unwrap());

            let early_pl = [(m_fn, early_loc)];
            let early_sess =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &early_pl)
                    .expect("early paste session");
            assert_eq!(respell_admissible(&early_sess, f_ref, 0, tu, false), Ok(vec![]));

            let late_pl = [(m_fn, late_loc)];
            let late_sess =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &late_pl)
                    .expect("late paste session");
            assert_eq!(
                respell_admissible(&late_sess, f_ref, 0, tu, false),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// `[namespace.udir]/2` in `View::stable` / `scope_entities_at`: moving an
/// overload `int f(T)` (where `T` comes from `a`) into `namespace n` (which
/// already has `int f(int)` and a later `using namespace b;` bringing a
/// competing `b::T`) certifies when pasted before `using namespace b;` and
/// refuses when pasted after `using namespace b;`.
#[test]
fn wp4984_moved_overload_signature_ignores_later_directive_and_sees_earlier_one() {
    let scratch = Scratch::new();
    let src = concat!(
        "namespace a { struct T { int v; }; }\n",
        "namespace b { struct T { long v; }; }\n",
        "namespace src {\n",
        "  using namespace a;\n",
        "  int f(T x) { return x.v; }\n",
        "}\n",
        "namespace n {\n",
        "  using namespace a;\n",
        "  int f(int x) { return x + 10; }\n",
        "  int early_anchor() { return 0; }\n",
        "  using namespace b;\n",
        "  int late_anchor() { return 0; }\n",
        "}\n",
        "int call_keep() { return n::f(1); }\n",
    );
    let pasted_early = src
        .replace("  int f(T x) { return x.v; }\n", "")
        .replace("  int early_anchor()", "  int f(T x) { return x.v; }\n  int early_anchor()");
    let pasted_late = src
        .replace("  int f(T x) { return x.v; }\n", "")
        .replace("  int late_anchor()", "  int f(T x) { return x.v; }\n  int late_anchor()");

    assert_clang_exit(
        &scratch,
        "sig-orig",
        &format!(
            "{src}int main() {{ a::T t{{5}}; return (src::f(t) == 5 && call_keep() == 11) ? 0 : 1; }}\n"
        ),
        0,
    );
    assert_clang_exit(
        &scratch,
        "sig-early",
        &format!(
            "{pasted_early}int main() {{ a::T t{{5}}; return (n::f(t) == 5 && call_keep() == 11) ? 0 : 1; }}\n"
        ),
        0,
    );
    assert_clang_rejects(
        &scratch,
        "sig-late",
        &format!("{pasted_late}int main() {{ return call_keep(); }}\n"),
    );

    let file = scratch.write("sig_udir.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let src_ns = NsRef::Real(ns(ast, &["src"]));
            let n_ns = NsRef::Real(ns(ast, &["n"]));
            let src_f = lookup(ast, ns(ast, &["src"]), "f");
            let t_ref = row(fe, src.find("int f(T x)").unwrap() + "int f(".len(), RefRole::Type);

            let cf = NsCounterfactual {
                remove: &[(src_ns, src_f)],
                add: &[(n_ns, src_f)],
                ..NsCounterfactual::NONE
            };
            let main_fid = fe.main_file.unwrap();
            let early_loc = fe
                .sm
                .loc(main_fid, u32::try_from(src.find("int early_anchor()").unwrap()).unwrap());
            let late_loc =
                fe.sm.loc(main_fid, u32::try_from(src.find("int late_anchor()").unwrap()).unwrap());

            // Before `using namespace b;`: `T` unambiguously binds to `a::T`,
            // `src::f(T)` is stable and does not conflict with `n::f(int)`.
            let early_pl = [(src_f, early_loc)];
            let early_lookup =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &early_pl).unwrap();
            assert!(early_lookup.decl_stable(src_f));
            assert_eq!(early_lookup.check_added_conflicts(), Ok(()));
            let early_sess =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &early_pl)
                    .unwrap();
            assert_eq!(
                respell_admissible(&early_sess, t_ref, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );

            // After `using namespace b;`: `T` is ambiguous between `a::T` and `b::T`,
            // so stability, conflict checking, and requalification must all refuse.
            let late_pl = [(src_f, late_loc)];
            let late_lookup =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &late_pl).unwrap();
            assert!(!late_lookup.decl_stable(src_f));
            assert!(late_lookup.check_added_conflicts().is_err());
            let late_sess =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &late_pl)
                    .unwrap();
            assert!(respell_admissible(&late_sess, t_ref, 0, NsRef::Real(ast.tu), false).is_err());
        });
    }
}

fn check_kept_elaborated_case(
    scratch: &Scratch,
    tag: &str,
    fn_name: &str,
    middle: &str,
    expect_certify: bool,
) {
    let src = format!(
        "namespace src {{ struct S {{ int x; }}; }}\n\
         namespace b {{ int keep_b() {{ return 0; }} }}\n\
         {middle}\
         namespace n {{ struct S {{ long y; }}; }}\n\
         void n::{fn_name}(n::S*) {{}}\n\
         int probe() {{ return static_cast<int>(sizeof(n::S)); }}\n"
    );
    let edited =
        src.replace("namespace src { struct S { int x; }; }", "namespace src { }").replace(
            "namespace b { int keep_b() { return 0; } }",
            "namespace b { struct S { int x; }; int keep_b() { return 0; } }",
        );
    let main = format!(
        "int main() {{ n::S s{{0}}; n::{fn_name}(&s); return probe() == sizeof(long) ? 0 : 1; }}\n"
    );
    assert_clang_exit(scratch, &format!("elab-{tag}-orig"), &format!("{src}{main}"), 0);
    if expect_certify {
        assert_clang_exit(scratch, &format!("elab-{tag}-edit"), &format!("{edited}{main}"), 0);
    } else {
        assert_clang_rejects(
            scratch,
            &format!("elab-{tag}-edit"),
            &format!("{edited}int main() {{ return 0; }}\n"),
        );
    }
    let file = scratch.write(&format!("elab_{tag}.cpp"), &src);
    for compat in [19, 22] {
        parse_at_compat(&file, &src, compat, |fe, _, _| {
            let ast = fe.ast;
            let src_ns = NsRef::Real(ns(ast, &["src"]));
            let b_ns = NsRef::Real(ns(ast, &["b"]));
            let n_ns = NsRef::Real(ns(ast, &["n"]));
            let s_decl = lookup(ast, ns(ast, &["src"]), "S");
            let cf = NsCounterfactual {
                remove: &[(src_ns, s_decl)],
                add: &[(b_ns, s_decl)],
                ..NsCounterfactual::NONE
            };
            let s_ref =
                row(fe, src.find("sizeof(n::S)").unwrap() + "sizeof(n::".len(), RefRole::Type);
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            if expect_certify {
                assert!(
                    lookup_in_namespace(ast, n_ns, name(ast, "S"), &cf).is_ok(),
                    "{tag} c{compat}"
                );
                assert!(
                    lookup_in_namespace(ast, b_ns, name(ast, "S"), &cf).is_ok(),
                    "{tag} c{compat}"
                );
                assert_eq!(
                    respell_admissible(&session, s_ref, 1, n_ns, true),
                    Ok(vec![ast.symbols().intern("n")]),
                    "{tag} c{compat}"
                );
            } else {
                assert!(
                    lookup_in_namespace(ast, n_ns, name(ast, "S"), &cf).is_err(),
                    "{tag} c{compat}"
                );
                assert!(
                    respell_admissible(&session, s_ref, 1, n_ns, true).is_err(),
                    "{tag} c{compat}"
                );
            }
        });
    }
}

/// `[namespace.udir]/2` in `View::kept_elaborated_use` / `View::visible_from_at`:
/// a kept declaring elaborated-type-specifier `void g(struct S*)` written before
/// `using namespace b;` is unaffected by moving `struct S` into `b`, whereas a
/// declaring `void h(struct S*)` written after `using namespace b;` is affected.
#[test]
fn wp4984_kept_elaborated_decl_ignores_later_directive_and_sees_earlier_one() {
    let scratch = Scratch::new();
    check_kept_elaborated_case(
        &scratch,
        "early",
        "g",
        "namespace n {\n  void g(struct S*);\n  using namespace b;\n}\n",
        true,
    );
    check_kept_elaborated_case(
        &scratch,
        "late",
        "h",
        "namespace n {\n  using namespace b;\n  void h(struct S*);\n}\n",
        false,
    );
}

/// Cross-opening `[namespace.udir]/2` pairs for `View::kept_elaborated_use`:
/// re-opened `n`, transitive `m2` re-opening, TU-scope directive, inline
/// namespace inside `n`, and re-opened inline namespace inside re-opened `n`.
#[test]
fn wp4984_kept_elaborated_decl_cross_opening_directive_order() {
    let scratch = Scratch::new();
    let cases = [
        (
            "reopen_n_before",
            "namespace n { using namespace b; }\nnamespace n { void g(struct S*); }\n",
            false,
        ),
        (
            "reopen_n_after",
            "namespace n { void g(struct S*); }\nnamespace n { using namespace b; }\n",
            true,
        ),
        (
            "transitive_m2_after",
            "namespace m2 {}\nnamespace n { using namespace m2; void g(struct S*); }\nnamespace m2 { using namespace b; }\n",
            true,
        ),
        (
            "transitive_m2_before",
            "namespace m2 { using namespace b; }\nnamespace n { using namespace m2; void g(struct S*); }\n",
            false,
        ),
        ("tu_after", "namespace n { void g(struct S*); }\nusing namespace b;\n", true),
        ("tu_before", "using namespace b;\nnamespace n { void g(struct S*); }\n", false),
        (
            "inline_after",
            "namespace n { void g(struct S*); inline namespace i { using namespace b; } }\n",
            true,
        ),
        (
            "inline_before",
            "namespace n { inline namespace i { using namespace b; } void g(struct S*); }\n",
            false,
        ),
        (
            "inline_reopen_after",
            "namespace n { inline namespace i {} void g(struct S*); }\nnamespace n { inline namespace i { using namespace b; } }\n",
            true,
        ),
        (
            "inline_reopen_before",
            "namespace n { inline namespace i { using namespace b; } }\nnamespace n { inline namespace i {} void g(struct S*); }\n",
            false,
        ),
    ];
    for (tag, middle, expect_certify) in cases {
        check_kept_elaborated_case(&scratch, tag, "g", middle, expect_certify);
    }
}

/// `[namespace.udir]/2` soundness in `View::carried_names` (`ΔNames`):
/// moving a declaration containing `struct Tag*` (originally naming `b::Tag`)
/// into `namespace n` before a later `using namespace b;` declares a new
/// `n::Tag`, so `Tag` must be reported in `ΔNames` (both when placed before the
/// directive and when unplaced).
#[test]
fn wp4984_carried_names_does_not_trust_later_directive_for_delta() {
    let src = concat!(
        "namespace b { struct Tag { int x; }; }\n",
        "namespace src {\n",
        "  using namespace b;\n",
        "  void carrier(struct Tag*) {}\n",
        "}\n",
        "namespace n {\n",
        "  void early_anchor() {}\n",
        "  using namespace b;\n",
        "  void late_anchor() {}\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let src_ns = NsRef::Real(ns(ast, &["src"]));
        let n_ns = NsRef::Real(ns(ast, &["n"]));
        let carrier = ast
            .members(ns(ast, &["src"]))
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.get(d).name() == name(ast, "carrier")
            })
            .unwrap();
        let cf = NsCounterfactual {
            remove: &[(src_ns, carrier)],
            add: &[(n_ns, carrier)],
            ..NsCounterfactual::NONE
        };
        let tag_name = name(ast, "Tag");
        let main_fid = fe.main_file.unwrap();
        let early_loc =
            fe.sm.loc(main_fid, u32::try_from(src.find("void early_anchor()").unwrap()).unwrap());

        // Unplaced: a paste can land before `using namespace b;`, so `Tag` must be in ΔNames.
        let unplaced = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
        assert!(unplaced.name_in_delta(tag_name));

        // Placed before `using namespace b;`: `b` is not visible at paste, so `Tag` must be in ΔNames.
        let early =
            NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(carrier, early_loc)]).unwrap();
        assert!(early.name_in_delta(tag_name));
    });
}
