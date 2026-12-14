//! Renaming a namespace below the top level (`outer::legacy` to
//! `outer::acme`): rooted split projection, caller-proposed relative
//! spellings, namespace aliases, `rename_rule_plan`, declarator-ids,
//! macro-landing certificates, and differential checks against `rename_ns`.

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    AddedUsingDirective, BoundarySide, LandingReason, OpeningWrapSegment, RenameRuleRefusal,
    RequalSession, SplitSegmentRefusal, SplitSide, projected_respell_target, rename_rule_plan,
    respell_admissible, respell_admissible_projected, respell_admissible_written,
};
use kiln_pp::PpRecordScope;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, plus: usize) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle}")) + plus;
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

/// The row of `role` whose name token starts at the `^` in `spelled`, or
/// after its last `::`, in the first occurrence of `spelled` in `src`.
fn row_at(fe: &FrontEnd<'_, '_>, src: &str, spelled: &str, role: RefRole) -> WrittenRefId {
    let plus = spelled.find('^').unwrap_or_else(|| spelled.rfind("::").map_or(0, |i| i + 2));
    let spelled = &spelled.replace('^', "");
    let loc = at(fe, src, spelled, plus);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {spelled}"))
}

/// The namespace named by `path` from the translation unit; `""` steps
/// into an unnamed namespace.
fn namespace(fe: &FrontEnd<'_, '_>, path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let mut ns = ast.tu;
    for name in path {
        ns = if name.is_empty() {
            ast.namespace_defs()
                .find(|d| {
                    d.name.is_none()
                        && ast.decls.get(d.decl).ctx().map(|c| ast.primary_context(c)) == Some(ns)
                })
                .map(|d| ast.primary_context(d.decl))
                .expect("unnamed namespace")
        } else {
            let found = ast
                .lookup_local(ns, DeclName::ident(ast.symbols().intern(name)))
                .iter()
                .next()
                .unwrap_or_else(|| panic!("missing namespace {name}"));
            ast.primary_context(found)
        };
    }
    ns
}

/// Every opening of `root` moves whole: the rename `root` to `new`.
fn renamed<'a>(
    fe: &'a FrontEnd<'_, '_>,
    root: &[&str],
    new: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, root);
    let openings: Vec<_> = ast
        .namespace_defs()
        .filter(|d| ast.primary_context(d.decl) == root)
        .map(|d| d.decl)
        .collect();
    let segments: Vec<_> = openings
        .iter()
        .map(|&opening| OpeningWrapSegment {
            opening,
            start: None,
            end: None,
            side: SplitSide::Moved,
        })
        .collect();
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &openings,
        &segments,
        ast.symbols().intern(new),
        &[],
    )
}

/// The one opening of `root` cut at `cut`: the text before it stays, the
/// text from it on moves to `new`.
fn divided<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    root: &[&str],
    cut: &str,
    new: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, root);
    let opening =
        ast.namespace_defs().find(|d| ast.primary_context(d.decl) == root).expect("opening").decl;
    let cut = at(fe, src, cut, 0);
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments =
        [seg(None, Some(cut), SplitSide::Retained), seg(Some(cut), None, SplitSide::Moved)];
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[opening],
        &segments,
        ast.symbols().intern(new),
        &[],
    )
}

fn syms(fe: &FrontEnd<'_, '_>, spelling: &str) -> (Vec<Symbol>, bool) {
    let rooted = spelling.starts_with("::");
    let path = spelling
        .trim_start_matches("::")
        .split("::")
        .filter(|s| !s.is_empty())
        .map(|n| fe.ast.symbols().intern(n))
        .collect();
    (path, rooted)
}

/// The answer for writing `spelling` in place of the first `replaced`
/// qualifier components of `row`. `"="` asks for the spelling as written
/// and `"*"` / `"::*"` for the target's whole path.
fn ask(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    spelling: &str,
) -> String {
    let show = |r: Result<Vec<Symbol>, RequalReason>| match r {
        Ok(path) => {
            let names: Vec<_> = path.iter().map(|s| fe.ast.symbols().as_str(*s)).collect();
            format!("ok {}", names.join("::"))
        }
        Err(reason) => format!("{reason:?}"),
    };
    match spelling {
        "=" => show(respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false)),
        "*" => show(respell_admissible_projected(session, row, replaced, false)),
        "::*" => show(respell_admissible_projected(session, row, replaced, true)),
        _ => {
            let (path, rooted) = syms(fe, spelling);
            let target = match projected_respell_target(session, row, replaced) {
                Ok(target) => target,
                Err(reason) => return format!("target {reason:?}"),
            };
            show(
                respell_admissible_written(session, row, replaced, target, &path, rooted)
                    .map(|()| path),
            )
        }
    }
}

type Query<'q> = (&'q str, RefRole, u8, &'q str, &'q str);

/// Runs `queries` (`(spelled, role, replaced, spelling, expected)`) in the
/// session `build` gives, for both dialect baselines.
fn check(
    src: &str,
    build: impl for<'a> Fn(
        &'a FrontEnd<'_, '_>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal>
    + Send
    + Sync,
    queries: &[Query<'_>],
) {
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = build(fe).unwrap_or_else(|refusal| panic!("{compat}: {refusal:?}"));
            let mut wrong = Vec::new();
            for &(spelled, role, replaced, spelling, expected) in queries {
                let row = row_at(fe, src, spelled, role);
                let got = ask(fe, &session, row, replaced, spelling);
                if got != expected {
                    wrong.push(format!(
                        "{compat}: {spelled} [{role:?}] -> {spelling}: {got}, expected {expected}"
                    ));
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        });
    }
}

/// `build` refuses the session with `reason`.
fn refused(
    src: &str,
    build: impl for<'a> Fn(
        &'a FrontEnd<'_, '_>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal>
    + Send
    + Sync,
    reason: RequalReason,
) {
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| match build(fe) {
            Ok(_) => panic!("{compat}: session built"),
            Err(refusal) => assert_eq!(refusal.reason, reason, "{compat}: {refusal:?}"),
        });
    }
}

fn check_full_pp(src: &str, compat: &str, body: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let sources = Sources::new("", src);
    let path = sources.0.join("main.cpp");
    let args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.record_lookups = true;
    let report = run_front_end("kiln++", &args, opts, |fe| body(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert!(report.value.is_some());
}

/// Clang compiles and runs `program` (or rejects it with `error`).
fn oracle(program: &str, error: Option<&str>) {
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, program, error);
    }
}

use RefRole::{Elaborated, Expr, NamespaceAlias, Redecl, SpecTarget, UsingDecl, UsingDirective};
use RequalReason as R;

const EXAMPLE: &str = "namespace outer { namespace legacy { int f16() { return 16; } } \
     int u() { return legacy::f16(); } }\n\
     int g() { return outer::legacy::f16(); }\n\
     int main() { return !(outer::u() == 16 && g() == 16); }\n";

#[test]
fn nested_rename_spells_short_inside_and_qualified_outside() {
    check(
        EXAMPLE,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return legacy::f16", Expr, 1, "outer::acme", "ok outer::acme"),
            ("return legacy::f16", Expr, 1, "*", "ok outer::acme"),
            ("return legacy::f16", Expr, 1, "::*", "ok outer::acme"),
            ("outer::legacy::f16", Expr, 2, "=", "QualifierUnstable"),
            ("outer::legacy::f16", Expr, 2, "outer::acme", "ok outer::acme"),
            ("outer::legacy::f16", Expr, 2, "::outer::acme", "ok outer::acme"),
            // `acme` is a member of `outer`: it is not found from outside.
            ("outer::legacy::f16", Expr, 2, "acme", "QualifierUnstable"),
        ],
    );
    let edited = EXAMPLE
        .replace("namespace legacy", "namespace acme")
        .replace("return legacy::f16", "return acme::f16")
        .replace("outer::legacy::f16", "outer::acme::f16");
    oracle(&edited, None);
    oracle(&edited.replace("outer::acme::f16", "acme::f16"), Some("undeclared identifier 'acme'"));
}

#[test]
fn new_name_must_be_new_in_the_enclosing_namespace() {
    // `namespace acme {` in `outer` would reopen these (or collide).
    for existing in [
        "namespace acme { int other(); }",
        "inline namespace v1 { namespace acme { int other(); } }",
        "int acme;",
    ] {
        let src = format!(
            "namespace outer {{ {existing} namespace legacy {{ int f16(); }} \
             int u() {{ return legacy::f16(); }} }}\n"
        );
        refused(&src, |fe| renamed(fe, &["outer", "legacy"], "acme"), R::QualifierUnstable);
    }
    // Keywords and alternative tokens are refused with `UnsupportedForm`.
    refused(EXAMPLE, |fe| renamed(fe, &["outer", "legacy"], "class"), R::UnsupportedForm);
    refused(EXAMPLE, |fe| renamed(fe, &["outer", "legacy"], "and"), R::UnsupportedForm);
    oracle(
        "namespace outer { inline namespace v1 { namespace acme { int other(); } } \
         namespace acme { int f16() { return 16; } } }\n\
         int main() { return !(outer::v1::acme::f16() == 16); }\n",
        None,
    );
}

#[test]
fn block_scope_extern_in_enclosing_namespace_refuses_new_name() {
    let cases = [
        "namespace outer { inline int f() { extern int acme; return 0; } \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n",
        "namespace outer { inline int f() { void acme(); return 0; } \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n",
        "namespace outer { namespace legacy { int f16() { return 16; } } \
         int u() { return legacy::f16(); } \
         inline int f() { extern int acme; return 0; } }\n",
        "namespace outer { namespace legacy { int f16() { return 16; } } \
         int u() { return legacy::f16(); } \
         inline int f() { void acme(); return 0; } }\n",
        "namespace outer { inline namespace v1 { inline int f() { extern int acme; return 0; } } \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n",
        "namespace outer { struct S { void m() { extern int acme; } }; \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n",
        "namespace outer { inline auto lam = [] { extern int acme; return 0; }; \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n",
        "namespace outer { void f(); namespace legacy { int f16() { return 16; } } \
         int u() { return legacy::f16(); } }\n\
         void outer::f() { extern int acme; }\n",
    ];
    for src in cases {
        refused(src, |fe| renamed(fe, &["outer", "legacy"], "acme"), R::QualifierUnstable);
        let edited =
            src.replace("namespace legacy", "namespace acme").replace("legacy::f16", "acme::f16");
        oracle(&edited, Some("redefinition of 'acme' as different kind of symbol"));
    }
}

#[test]
fn block_scope_extern_top_level_refuses_and_plain_local_certifies() {
    let top_cases = [
        "inline int f() { extern int acme; return 0; }\n\
         namespace legacy { int f16() { return 16; } }\n\
         int u() { return legacy::f16(); }\n",
        "inline int f() { void acme(); return 0; }\n\
         namespace legacy { int f16() { return 16; } }\n\
         int u() { return legacy::f16(); }\n",
        "inline namespace v1 { inline int f() { extern int acme; return 0; } }\n\
         namespace legacy { int f16() { return 16; } }\n\
         int u() { return legacy::f16(); }\n",
    ];
    for src in top_cases {
        for compat in ["19", "22"] {
            Sources::new("", src).check(compat, |fe| {
                let legacy = opening(fe, "main.cpp", "legacy");
                let acme = fe.ast.symbols().intern("acme");
                let err = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[legacy],
                    acme,
                    &[],
                )
                .err();
                assert_eq!(err, Some(R::QualifierUnstable), "{compat}: {src}");
            });
        }
        let edited =
            src.replace("namespace legacy", "namespace acme").replace("legacy::f16", "acme::f16");
        oracle(&edited, Some("redefinition of 'acme' as different kind of symbol"));
    }

    // Negative controls: a plain non-`extern` local variable does not bind in
    // the enclosing namespace, so renaming `legacy` to `acme` still certifies.
    let nested_ok = "namespace outer { inline int f() { int acme = 0; return acme; } \
         namespace legacy { int f16() { return 16; } } int u() { return legacy::f16(); } }\n\
         int main() { return !(outer::f() == 0 && outer::u() == 16); }\n";
    check(
        nested_ok,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return legacy::f16", Expr, 1, "outer::acme", "ok outer::acme"),
        ],
    );
    oracle(
        &nested_ok
            .replace("namespace legacy", "namespace acme")
            .replace("legacy::f16", "acme::f16"),
        None,
    );

    let top_ok = "inline int f() { int acme = 0; return acme; }\n\
         namespace legacy { int f16() { return 16; } }\n\
         int u() { return legacy::f16(); }\n\
         int main() { return !(f() == 0 && u() == 16); }\n";
    for compat in ["19", "22"] {
        Sources::new("", top_ok).check(compat, |fe| {
            let legacy = opening(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                acme,
                &[],
            )
            .expect("plain local does not collide");
            let row = row_at(fe, top_ok, "return legacy::f16", Expr);
            assert_eq!(respell_admissible_projected(&session, row, 1, false), Ok(vec![acme]));
        });
    }
    oracle(
        &top_ok.replace("namespace legacy", "namespace acme").replace("legacy::f16", "acme::f16"),
        None,
    );
}

const GLOBAL_ACME: &str = "namespace acme { int f16() { return 1; } }\n\
     namespace outer { int early() { return acme::f16(); }\n\
     namespace legacy { int f16() { return 16; } }\n\
     int u() { return legacy::f16(); }\n\
     int late() { return acme ::f16(); } }\n\
     int main() { return !(outer::early() == 1 && outer::u() == 16 && outer::late() == 1); }\n";

#[test]
fn an_outer_namespace_of_the_new_name_is_hidden_after_the_opening() {
    check(
        GLOBAL_ACME,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            // Before the renamed opening `acme` still names `::acme`.
            ("return acme::f16", Expr, 1, "=", "ok "),
            // After it `outer::acme` hides `::acme`.
            ("return acme ::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return acme ::f16", Expr, 1, "::acme", "ok acme"),
        ],
    );
    let edited = GLOBAL_ACME
        .replace("namespace legacy", "namespace acme")
        .replace("return legacy::f16", "return acme::f16");
    // As written, `late` now calls the renamed function.
    oracle(&edited.replace("outer::late() == 1", "outer::late() == 16"), None);
    oracle(&edited.replace("return acme ::f16", "return ::acme::f16"), None);
}

const NEARER_ACME: &str = "namespace outer { namespace legacy { int f16() { return 16; } }\n\
     namespace inner { namespace acme { int f16() { return 2; } }\n\
     int w() { return legacy::f16(); } } }\n\
     int main() { return !(outer::inner::w() == 16); }\n";

#[test]
fn a_nearer_namespace_of_the_new_name_needs_the_longer_spelling() {
    check(
        NEARER_ACME,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::acme", "ok outer::acme"),
        ],
    );
    let edited = NEARER_ACME.replace("namespace legacy", "namespace acme");
    oracle(&edited.replace("return legacy::f16", "return outer::acme::f16"), None);
    oracle(
        &edited
            .replace("return legacy::f16", "return acme::f16")
            .replace("outer::inner::w() == 16", "outer::inner::w() == 2"),
        None,
    );
}

const INLINE_PARENT: &str = "namespace outer { inline namespace v1 { \
     namespace legacy { int f16() { return 16; } } }\n\
     int u() { return legacy::f16(); } }\n\
     int g() { return outer::legacy::f16(); }\n\
     int h() { return outer::v1::legacy::f16(); }\n\
     int main() { return !(outer::u() == 16 && g() == 16 && h() == 16); }\n";

#[test]
fn an_inline_enclosing_namespace_keeps_the_written_depth() {
    check(
        INLINE_PARENT,
        |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
            ("return outer::legacy::f16", Expr, 2, "outer::acme", "ok outer::acme"),
            ("return outer::legacy::f16", Expr, 2, "*", "ok outer::v1::acme"),
            ("outer::v1::legacy::f16", Expr, 3, "outer::v1::acme", "ok outer::v1::acme"),
        ],
    );
    oracle(&INLINE_PARENT.replace("legacy", "acme"), None);
}

#[test]
fn an_inline_set_member_of_the_new_name_makes_the_short_spelling_ambiguous() {
    // `outer::acme` and the new `outer::v1::acme` are both found in `outer`.
    let src = "namespace outer { namespace acme { int a() { return 1; } }\n\
         inline namespace v1 { namespace legacy { int f16() { return 16; } } }\n\
         int u() { return legacy::f16(); } int k() { return acme ::a(); } }\n\
         int main() { return !(outer::u() == 16); }\n";
    check(
        src,
        |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "outer::v1::acme", "ok outer::v1::acme"),
            // After the renamed opening no spelling names `outer::acme` itself.
            ("return acme ::a", Expr, 1, "=", "QualifierUnstable"),
            ("return acme ::a", Expr, 1, "::*", "QualifierUnstable"),
        ],
    );
    let edited = src.replace("namespace legacy", "namespace acme");
    let without_k = edited.replace("int k() { return acme ::a(); }", "");
    oracle(&without_k.replace("return legacy::f16", "return outer::v1::acme::f16"), None);
    oracle(&without_k.replace("return legacy::f16", "return acme::f16"), Some("ambiguous"));
    oracle(&without_k.replace("return legacy::f16", "return outer::acme::f16"), Some("ambiguous"));
    oracle(
        &edited
            .replace("return legacy::f16", "return outer::v1::acme::f16")
            .replace("return acme ::a", "return ::outer::acme::a"),
        Some("ambiguous"),
    );
}

#[test]
fn inline_unnamed_and_non_namespace_roots_are_refused() {
    let inline_src = "namespace outer { inline namespace legacy { int f16(); } \
         int u() { return legacy::f16(); } }\n";
    for compat in ["19", "22"] {
        Sources::new("", inline_src).check(compat, |fe| {
            let root = namespace(fe, &["outer", "legacy"]);
            let err = renamed(fe, &["outer", "legacy"], "acme").unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
            assert_eq!(err.opening, Some(root));
            assert_eq!(err.decl, Some(root));
        });
    }

    let unnamed_src = "namespace outer { namespace { int f16() { return 16; } } \
         int u() { return f16(); } }\n";
    for compat in ["19", "22"] {
        Sources::new("", unnamed_src).check(compat, |fe| {
            let root = namespace(fe, &["outer", ""]);
            let err = renamed(fe, &["outer", ""], "acme").unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
            assert_eq!(err.opening, Some(root));
            assert_eq!(err.decl, Some(root));
        });
    }

    let fn_src = "namespace outer { int not_a_ns() { return 1; } }\n";
    for compat in ["19", "22"] {
        Sources::new("", fn_src).check(compat, |fe| {
            let func = fe
                .ast
                .decls
                .ids()
                .find(|&d| fe.ast.decls.get(d).kind() == DeclKind::Function)
                .unwrap();
            let err = RequalSession::with_nested_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                func,
                &[],
                &[],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
            assert_eq!(err.opening, Some(func));
            assert_eq!(err.decl, Some(func));
        });
    }
}

const UNNAMED_PARENT: &str = "namespace { namespace legacy { int f16() { return 16; } }\n\
     namespace user { using namespace legacy; int a() { return f16(); } }\n\
     namespace L = legacy;\n\
     int u() { return legacy::f16() + L::f16(); } }\n\
     int g() { return legacy::f16(); }\n\
     int main() { return !(user::a() == 16 && u() == 32 && g() == 16); }\n";

#[test]
fn a_root_in_an_unnamed_namespace_has_only_the_short_spellings() {
    check(
        UNNAMED_PARENT,
        |fe| renamed(fe, &["", "legacy"], "acme"),
        &[
            ("return legacy::f16() +", Expr, 1, "acme", "ok acme"),
            ("return legacy::f16() +", Expr, 1, "*", "UnsupportedForm"),
            ("using namespace ^legacy;", UsingDirective, 1, "acme", "ok acme"),
            ("int a() { return ^f16()", Expr, 0, "=", "ok "),
            ("L = ^legacy;", NamespaceAlias, 1, "acme", "ok acme"),
            ("L::f16()", Expr, 1, "=", "ok "),
            ("int g() { return legacy::f16", Expr, 1, "acme", "ok acme"),
        ],
    );
    oracle(&UNNAMED_PARENT.replace("legacy", "acme"), None);
}

const NESTED_DEFINITION: &str = "namespace outer::legacy { int f16() { return 16; } }\n\
     namespace outer { namespace legacy { int f17() { return 17; } } }\n\
     namespace outer::legacy::detail { int d() { return 5; } }\n\
     namespace outer { int u() { return legacy::f16() + legacy::f17() + legacy::detail::d(); } }\n\
     int main() { return !(outer::u() == 38); }\n";

#[test]
fn every_opening_form_of_the_root_renames_its_own_token() {
    check(
        NESTED_DEFINITION,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("legacy::f16()", Expr, 1, "acme", "ok acme"),
            ("legacy::f17()", Expr, 1, "acme", "ok acme"),
            ("legacy::detail::d()", Expr, 2, "acme::detail", "ok acme::detail"),
            ("legacy::detail::d()", Expr, 2, "*", "ok outer::acme::detail"),
        ],
    );
    oracle(&NESTED_DEFINITION.replace("legacy", "acme"), None);

    // C++20 `namespace outer::inline v1::legacy {` header form.
    let cpp20_header = "namespace outer::inline v1::legacy { int f16() { return 16; } }\n\
         namespace outer { int u() { return legacy::f16(); } }\n\
         int main() { return !(outer::u() == 16); }\n";
    check(
        cpp20_header,
        |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"),
        &[
            ("legacy::f16()", Expr, 1, "acme", "ok acme"),
            ("legacy::f16()", Expr, 1, "outer::acme", "ok outer::acme"),
            ("legacy::f16()", Expr, 1, "*", "ok outer::v1::acme"),
        ],
    );
    oracle(&cpp20_header.replace("legacy", "acme"), None);
}

#[test]
fn a_root_opening_through_an_omitted_inline_parent_is_refused() {
    let src = "namespace outer { inline namespace v1 { namespace legacy { int a(); } } \
         namespace legacy { int b(); } }\n";
    refused(src, |fe| renamed(fe, &["outer", "v1", "legacy"], "acme"), R::NoEvidence);
}

#[test]
fn a_nested_root_header_from_a_macro_is_certified() {
    let src = "#define OPEN namespace legacy {\n\
         namespace outer { OPEN int f16() { return 16; } }\n\
         int u() { return legacy::f16(); } }\n\
         int main() { return outer::u() - 16; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        let mut edited = src.to_owned();
        sources.check(compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let [header] = session.renamed_headers() else { panic!("one renamed opening") };
            let site = at(fe, src, "legacy", 0);
            assert_eq!(header.site, site);
            assert_eq!(session.header_site(site), Ok(1));
            let row = row_at(fe, src, "legacy::f16()", Expr);
            assert_eq!(ask(fe, &session, row, 1, "acme"), "ok acme");
            let (_, offset) = fe.sm.offset_of(header.site).unwrap();
            edited.replace_range(offset as usize..offset as usize + "legacy".len(), "acme");
            edited = edited.replace("legacy::f16()", "acme::f16()");
        });
        clang(&sources, compat, &edited, None);
    }
}

#[test]
fn enclosing_openings_can_share_the_root_invocation() {
    let cases = [
        (
            "#define OPEN namespace outer { namespace legacy {\n\
          OPEN int a = 1; } }\nOPEN int b = 2; } }\n",
            "outer::acme::a + outer::acme::b",
            2,
        ),
        (
            "#define INNER(n) namespace outer::n {\n#define OPEN(n) INNER(n)\n\
          OPEN(legacy) int a = 3; }\n",
            "outer::acme::a",
            1,
        ),
    ];
    for compat in ["19", "22"] {
        for (src, value, copies) in cases {
            let sources = Sources::new("", src);
            sources.check(compat, |fe| {
                let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
                let site = at(fe, src, "legacy", 0);
                assert_eq!(session.renamed_headers().len(), copies);
                assert!(session.renamed_headers().iter().all(|header| header.site == site));
                assert_eq!(session.header_site(site), Ok(copies));
            });
            let edited = src.replacen("legacy", "acme", 1);
            clang(&sources, compat, &format!("{edited}int main() {{ return {value} - 3; }}"), None);
        }
    }
}

#[test]
fn a_nested_macro_root_refuses_an_independent_enclosing_expansion() {
    // The immediate parent and root share NESTED, but the outer opening
    // comes from a different invocation.
    let src = "#define OUTER namespace outer {\n\
         #define NESTED namespace middle::legacy {\n\
         OUTER NESTED int a; } }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let refusal = renamed(fe, &["outer", "middle", "legacy"], "acme").unwrap_err();
            assert_eq!(refusal.reason, R::InsideMacroInvocation);
            assert_eq!(refusal.boundary, Some(at(fe, src, "NESTED int", 0)));
            assert_eq!(refusal.decl, Some(namespace(fe, &["outer"])));
        });
    }
}

#[test]
fn a_nested_macro_root_refuses_a_delivery_to_another_namespace() {
    let src = "#define OPEN namespace legacy {\n\
         namespace outer { OPEN int a; } }\n\
         namespace other { OPEN int b; } }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let refusal = renamed(fe, &["outer", "legacy"], "acme").unwrap_err();
            assert_eq!(refusal.reason, R::Landing(LandingReason::LandingDiffers));
            assert_eq!(refusal.boundary, Some(at(fe, src, "OPEN int b", 0)));
            assert_eq!(refusal.decl, Some(namespace(fe, &["other", "legacy"])));
        });
    }
}

#[test]
fn a_nested_macro_root_requires_the_new_name_to_survive_rescan() {
    let src = "#define OPEN namespace outer::legacy {\n\
         #define acme 1\nOPEN int a; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let refusal = renamed(fe, &["outer", "legacy"], "acme").unwrap_err();
            assert_eq!(refusal.reason, R::QualifierIsMacro(fe.interner.intern("acme")));
            assert_eq!(refusal.boundary, Some(at(fe, src, "OPEN int", 0)));
        });
        clang(&sources, compat, &src.replacen("legacy", "acme", 1), Some("expected '{'"));
    }
}

#[test]
fn rule_h_attack_one_definition_cannot_edit_both_top_level_and_nested_roots() {
    let src = "#define OPEN namespace legacy {\n\
         OPEN int top = 1; }\n\
         namespace outer { OPEN int nested = 2; } }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            for (root, other, other_invocation) in [
                (&["legacy"][..], &["outer", "legacy"][..], "OPEN int nested"),
                (&["outer", "legacy"][..], &["legacy"][..], "OPEN int top"),
            ] {
                let refusal = renamed(fe, root, "acme").unwrap_err();
                assert_eq!(refusal.reason, R::Landing(LandingReason::LandingDiffers));
                assert_eq!(refusal.boundary, Some(at(fe, src, other_invocation, 0)));
                assert_eq!(refusal.decl, Some(namespace(fe, other)));
            }
        });
        let edited = src.replacen("namespace legacy", "namespace acme", 1);
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{ return legacy::top + outer::acme::nested - 3; }}"),
            Some("use of undeclared identifier 'legacy'"),
        );
    }
}

#[test]
fn rule_h_attack_an_active_redefinition_ties_both_macro_sites() {
    let src = "#define OPEN namespace outer::legacy {\n\
         OPEN int a = 1; }\n\
         #define OPEN namespace outer::legacy {\n\
         OPEN int b = 2; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let refusal = renamed(fe, &["outer", "legacy"], "acme").unwrap_err();
            assert_eq!(refusal.reason, R::Landing(LandingReason::MacroRedefined));
        });
        let edited = src.replacen("outer::legacy", "outer::acme", 1);
        clang(
            &sources,
            compat,
            &format!(
                "#pragma clang diagnostic error \"-Wmacro-redefined\"\n{edited}int main() {{}}"
            ),
            Some("'OPEN' macro redefined"),
        );
    }
}

#[test]
fn rule_h_attack_undef_separates_top_level_and_nested_macro_sites() {
    let src = "#define OPEN namespace legacy {\n\
         OPEN int top = 1; }\n\
         #undef OPEN\n\
         #define OPEN namespace outer::legacy {\n\
         OPEN int nested = 2; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let [header] = session.renamed_headers() else { panic!("one renamed opening") };
            let site = at(fe, src, "outer::legacy", "outer::".len());
            assert_eq!(header.site, site);
            assert_eq!(session.header_site(site), Ok(1));
            assert_eq!(
                session.header_site(at(fe, src, "legacy", 0)),
                Err(R::Landing(LandingReason::LandingDiffers)),
            );
        });
        let edited = src.replacen("outer::legacy", "outer::acme", 1);
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{ return legacy::top + outer::acme::nested - 3; }}"),
            None,
        );
    }
}

#[test]
fn rule_h_attack_nested_inline_enclosures_share_the_root_invocation() {
    let src = "#define OPEN namespace outer::inline v1::inline v2::legacy {\n\
         OPEN int a = 3; }\n\
         int read() { return outer::legacy::a; }\n\
         int main() { return read() - 3; }\n";
    let independent = "#define OUTER namespace outer::inline v1 {\n\
         #define OPEN inline namespace v2 { namespace legacy {\n\
         OUTER OPEN int a = 3; } } }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let session = renamed(fe, &["outer", "v1", "v2", "legacy"], "acme").unwrap();
            let [header] = session.renamed_headers() else { panic!("one renamed opening") };
            let site = at(fe, src, "legacy", 0);
            assert_eq!(header.site, site);
            assert_eq!(session.header_site(site), Ok(1));
            let row = row_at(fe, src, "outer::legacy::a", Expr);
            assert_eq!(ask(fe, &session, row, 2, "outer::acme"), "ok outer::acme");
        });
        clang(&sources, compat, &src.replace("legacy", "acme"), None);
        Sources::new("", independent).check(compat, |fe| {
            let refusal = renamed(fe, &["outer", "v1", "v2", "legacy"], "acme").unwrap_err();
            assert_eq!(refusal.reason, R::InsideMacroInvocation);
            assert_eq!(refusal.boundary, Some(at(fe, independent, "OPEN int", 0)));
            assert_eq!(refusal.decl, Some(namespace(fe, &["outer", "v1"])));
        });
    }
}

const NAMES_OF_THE_ROOT: &str = "namespace outer { namespace legacy { int f16() { return 16; } }\n\
     namespace user { using namespace legacy; int a() { return f16(); } }\n\
     namespace L1 = legacy;\n\
     int b() { return L1::f16(); }\n\
     namespace pick { using legacy::f16; int c() { return f16(); } } }\n\
     namespace L = outer::legacy;\n\
     namespace all { using namespace outer::legacy; int d() { return f16(); } }\n\
     namespace one { using outer::legacy::f16; int e() { return f16(); } }\n\
     int main() { return !(outer::user::a() + outer::b() + outer::pick::c() + L::f16() \
     + all::d() + one::e() == 96); }\n";

#[test]
fn directives_aliases_and_using_declarations_follow_the_rename() {
    check(
        NAMES_OF_THE_ROOT,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("using namespace ^legacy;", UsingDirective, 1, "=", "QualifierUnstable"),
            ("using namespace ^legacy;", UsingDirective, 1, "acme", "ok acme"),
            ("using namespace ^legacy;", UsingDirective, 1, "*", "ok outer::acme"),
            ("int a() { return ^f16()", Expr, 0, "=", "ok "),
            ("L1 = ^legacy", NamespaceAlias, 1, "=", "QualifierUnstable"),
            ("L1 = ^legacy", NamespaceAlias, 1, "acme", "ok acme"),
            ("return L1::f16", Expr, 1, "=", "ok "),
            ("using legacy::f16", UsingDecl, 1, "acme", "ok acme"),
            ("using namespace outer::legacy", UsingDirective, 2, "outer::acme", "ok outer::acme"),
            ("using namespace outer::legacy", UsingDirective, 2, "acme", "QualifierUnstable"),
            ("L = outer::legacy", NamespaceAlias, 2, "outer::acme", "ok outer::acme"),
            ("L = outer::legacy", NamespaceAlias, 2, "acme", "QualifierUnstable"),
            ("using outer::legacy::f16", UsingDecl, 2, "outer::acme", "ok outer::acme"),
            ("L::f16()", Expr, 1, "=", "ok "),
        ],
    );
    oracle(&NAMES_OF_THE_ROOT.replace("legacy", "acme"), None);
}

#[test]
fn an_alias_without_a_certifiable_respelling_dangles() {
    // `#define acme` active at the alias blocks every respelling (`acme` and
    // `outer::acme`), so the alias dangles and uses through it refuse.
    let src = "namespace outer { namespace legacy { int f16() { return 16; } }\n\
         #define acme 1\n\
         namespace L1 = legacy;\n\
         #undef acme\n\
         int b() { return L1::f16(); } }\n";
    check(
        src,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[("return L1::f16", Expr, 1, "=", "NoEvidence")],
    );

    // An alias of a divided namespace keeps designating the retained part.
    let divided_alias = "namespace outer { namespace legacy { int keep() { return 1; }\n\
         int move() { return 2; } }\n\
         namespace L = legacy;\n\
         int u() { return L::keep() + L::move(); } }\n\
         int main() { return !(outer::u() == 3); }\n";
    check(
        divided_alias,
        |fe| divided(fe, divided_alias, &["outer", "legacy"], "int move", "acme"),
        &[
            ("L::keep()", Expr, 1, "=", "ok "),
            ("L::move()", Expr, 1, "=", "QualifierUnstable"),
            ("L::move()", Expr, 1, "acme", "ok acme"),
        ],
    );
    oracle(
        &divided_alias
            .replace("int move()", "} namespace acme { int move()")
            .replace("L::move()", "acme::move()"),
        None,
    );
}

const DIVIDED: &str = "namespace outer { namespace legacy { int keep() { return 1; }\n\
     int move() { return keep() + 1; } }\n\
     int u() { return legacy::keep() + legacy::move(); } }\n\
     int main() { return !(outer::u() == 3); }\n";

#[test]
fn a_nested_root_divides_at_a_cut() {
    check(
        DIVIDED,
        |fe| divided(fe, DIVIDED, &["outer", "legacy"], "int move", "acme"),
        &[
            ("legacy::keep()", Expr, 1, "=", "ok "),
            ("legacy::move()", Expr, 1, "=", "QualifierUnstable"),
            ("legacy::move()", Expr, 1, "acme", "ok acme"),
            ("return ^keep()", Expr, 0, "=", "QualifierUnstable"),
        ],
    );
    for compat in ["19", "22"] {
        Sources::new("", DIVIDED).check(compat, |fe| {
            let session = divided(fe, DIVIDED, &["outer", "legacy"], "int move", "acme").unwrap();
            let chains = session.split_reopen_chains();
            assert_eq!(chains.len(), 1);
            assert_eq!(chains[0].render(fe.ast.symbols()), "}\nnamespace acme {");
        });
    }
    oracle(
        &DIVIDED
            .replace(
                "int move() { return keep()",
                "} namespace acme { int move() { return legacy::keep()",
            )
            .replace("legacy::move()", "acme::move()"),
        None,
    );
}

const DIVIDED_GROUP: &str = "namespace outer::legacy { int keep() { return 1; }\n\
     int move() { return 2; } }\n\
     int main() { return !(outer::legacy::keep() + outer::legacy::move() == 3); }\n";

#[test]
fn a_cut_in_a_shared_brace_group_reopens_the_enclosing_components() {
    check(
        DIVIDED_GROUP,
        |fe| divided(fe, DIVIDED_GROUP, &["outer", "legacy"], "int move", "acme"),
        &[
            ("outer::legacy::keep()", Expr, 2, "=", "ok "),
            ("outer::legacy::move()", Expr, 2, "outer::acme", "ok outer::acme"),
        ],
    );
    for compat in ["19", "22"] {
        Sources::new("", DIVIDED_GROUP).check(compat, |fe| {
            let session =
                divided(fe, DIVIDED_GROUP, &["outer", "legacy"], "int move", "acme").unwrap();
            let chains = session.split_reopen_chains();
            assert_eq!(chains.len(), 1);
            assert_eq!(chains[0].render(fe.ast.symbols()), "}\nnamespace outer::acme {");
        });
    }
    oracle(
        &DIVIDED_GROUP
            .replace("int move()", "} namespace outer::acme { int move()")
            .replace("outer::legacy::move()", "outer::acme::move()"),
        None,
    );

    // Inline component above the root at `component_index == 0` cannot be
    // reopened as a nested-namespace-definition (`[namespace.def.general]/1`).
    let inline_first = "namespace outer { inline namespace v1 {}\n\
         namespace v1::legacy { int keep() { return 1; }\n\
         int move() { return 2; } } }\n";
    refused(
        inline_first,
        |fe| divided(fe, inline_first, &["outer", "v1", "legacy"], "int move", "acme"),
        R::UnsupportedForm,
    );

    // Inline component above the root in C++17 (where `::inline` is invalid).
    let inline_cpp17 = "namespace outer { inline namespace v1 {} }\n\
         namespace outer::v1::legacy { int keep() { return 1; }\n\
         int move() { return 2; } }\n";
    for compat in ["19", "22"] {
        Sources::new("", inline_cpp17).check_with_args(compat, &["-std=c++17"], |fe| {
            let err = divided(fe, inline_cpp17, &["outer", "v1", "legacy"], "int move", "acme")
                .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm);
        });
    }

    // Macro colliding with an enclosing component name at the cut refuses.
    let macro_above = "namespace outer::legacy { int keep() { return 1; }\n\
         #define outer 1\n\
         int move() { return 2; }\n\
         #undef outer\n\
         }\n";
    for compat in ["19", "22"] {
        Sources::new("", macro_above).check(compat, |fe| {
            let outer_sym = fe.ast.symbols().intern("outer");
            let err =
                divided(fe, macro_above, &["outer", "legacy"], "int move", "acme").unwrap_err();
            assert_eq!(err.reason, R::QualifierIsMacro(outer_sym));
        });
    }

    // In C++20, `namespace outer::inline v1::legacy` reopens cleanly with `::inline`.
    let inline_cpp20 = "namespace outer::inline v1::legacy { int keep() { return 1; }\n\
         int move() { return 2; } }\n\
         int main() { return !(outer::legacy::keep() + outer::legacy::move() == 3); }\n";
    for compat in ["19", "22"] {
        Sources::new("", inline_cpp20).check(compat, |fe| {
            let session =
                divided(fe, inline_cpp20, &["outer", "v1", "legacy"], "int move", "acme").unwrap();
            let chains = session.split_reopen_chains();
            assert_eq!(chains.len(), 1);
            assert_eq!(chains[0].render(fe.ast.symbols()), "}\nnamespace outer::inline v1::acme {");
        });
    }
    oracle(
        &inline_cpp20
            .replace("int move()", "} namespace outer::inline v1::acme { int move()")
            .replace("outer::legacy::move()", "outer::acme::move()"),
        None,
    );
}

const INNER_COMPONENT: &str = "namespace top { namespace a { int keep() { return 1; }\n\
     namespace legacy { int f() { return 2; } }\n\
     namespace legacy { int g() { return 3; } }\n\
     }\n\
     int u() { return a::keep() + a::legacy::f() + a::legacy::g(); } }\n\
     namespace top::a::legacy { int h() { return 4; } }\n\
     int main() { return !(top::u() + top::a::legacy::h() == 10); }\n";

#[test]
fn a_renamed_inner_component_divides_its_namespace() {
    fn build<'a>(
        fe: &'a FrontEnd<'_, '_>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
        let s = |n: &str| fe.ast.symbols().intern(n);
        let plan = rename_rule_plan(
            fe.ast,
            fe.sm,
            &[s("top"), s("a"), s("legacy")],
            &[s("top"), s("b"), s("legacy")],
        )
        .unwrap();
        // Adjacent openings of `legacy` inside `a` share one `Moved` segment,
        // and `namespace top::a::legacy {` moves whole: 3 segments for `a` + 1
        // whole segment for the nested-namespace-definition opening.
        assert_eq!(plan.segments.len(), 4);
        RequalSession::with_nested_split_segments(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            plan.root,
            &plan.edited_openings,
            &plan.segments,
            plan.new_name,
            &[],
        )
    }
    check(
        INNER_COMPONENT,
        build,
        &[
            ("a::keep()", Expr, 1, "=", "ok "),
            ("a::legacy::f()", Expr, 2, "=", "QualifierUnstable"),
            ("a::legacy::f()", Expr, 2, "b::legacy", "ok b::legacy"),
            ("a::legacy::f()", Expr, 2, "*", "ok top::b::legacy"),
            ("a::legacy::g()", Expr, 2, "b::legacy", "ok b::legacy"),
            ("top::a::legacy::h()", Expr, 3, "=", "QualifierUnstable"),
            ("top::a::legacy::h()", Expr, 3, "top::b::legacy", "ok top::b::legacy"),
        ],
    );
    oracle(
        &INNER_COMPONENT
            .replace("namespace legacy { int f()", "} namespace b { namespace legacy { int f()")
            .replace("return 3; } }\n", "return 3; } }\n} namespace a {\n")
            .replace("namespace top::a::legacy", "namespace top::b::legacy")
            .replace("a::legacy::f()", "b::legacy::f()")
            .replace("a::legacy::g()", "b::legacy::g()")
            .replace("top::a::legacy::h()", "top::b::legacy::h()"),
        None,
    );
}

const ADDED: &str = "namespace outer { namespace legacy { int keep() { return 1; }\n\
     int move() { return keep() + 1; } }\n\
     int u() { return legacy::move(); } }\n\
     int main() { return !(outer::u() == 2); }\n";

/// The first part of `outer::legacy` moves to `outer::acme`; the part that
/// stays starts with `using namespace acme;`.
fn added<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, &["outer", "legacy"]);
    let opening =
        ast.namespace_defs().find(|d| ast.primary_context(d.decl) == root).expect("opening").decl;
    let cut = at(fe, src, "int move", 0);
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments =
        [seg(None, Some(cut), SplitSide::Moved), seg(Some(cut), None, SplitSide::Retained)];
    let acme = ast.symbols().intern("acme");
    let target = [ast.symbols().intern("outer"), acme];
    let directive = AddedUsingDirective {
        at: cut,
        written: &[acme],
        rooted: false,
        target: &target,
        at_boundary: Some(BoundarySide::StartsSegment),
    };
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[opening],
        &segments,
        acme,
        &[directive],
    )
}

#[test]
fn an_added_directive_nominates_the_sibling_by_its_short_name() {
    check(
        ADDED,
        |fe| added(fe, ADDED),
        &[("return ^keep()", Expr, 0, "=", "ok "), ("legacy::move()", Expr, 1, "=", "ok ")],
    );
    oracle(
        &ADDED
            .replace("namespace legacy {", "namespace acme {")
            .replace("int move()", "} namespace legacy { using namespace acme; int move()"),
        None,
    );

    // Refused twin: a nearer retained `legacy::acme` hides sibling `outer::acme`.
    let hidden = "namespace outer { namespace legacy { namespace acme {} }\n\
         namespace legacy { int keep() { return 1; }\n\
         int move() { return keep() + 1; } }\n\
         int u() { return legacy::move(); } }\n";
    refused(
        hidden,
        |fe| {
            let ast = fe.ast;
            let root = namespace(fe, &["outer", "legacy"]);
            let opening = ast
                .namespace_defs()
                .filter(|d| ast.primary_context(d.decl) == root)
                .nth(1)
                .expect("second opening")
                .decl;
            let cut = at(fe, hidden, "int move", 0);
            let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
            let segments =
                [seg(None, Some(cut), SplitSide::Moved), seg(Some(cut), None, SplitSide::Retained)];
            let acme = ast.symbols().intern("acme");
            let target = [ast.symbols().intern("outer"), acme];
            let directive = AddedUsingDirective {
                at: cut,
                written: &[acme],
                rooted: false,
                target: &target,
                at_boundary: Some(BoundarySide::StartsSegment),
            };
            RequalSession::with_nested_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                root,
                &[opening],
                &segments,
                acme,
                &[directive],
            )
        },
        R::DirectiveNomination,
    );
}

const UNHIDDEN: &str = "namespace legacy { int f16() { return 1; } }\n\
     namespace outer { namespace legacy { int f16() { return 16; } }\n\
     int u() { return legacy::f16(); } }\n\
     int main() { return !(outer::u() == 16); }\n";

#[test]
fn the_old_name_can_uncover_an_outer_namespace() {
    // Left as written, `legacy::f16` compiles and calls `::legacy::f16`.
    check(
        UNHIDDEN,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "=", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "acme", "ok acme"),
        ],
    );
    let edited =
        UNHIDDEN.replace("namespace outer { namespace legacy", "namespace outer { namespace acme");
    oracle(&edited.replace("outer::u() == 16", "outer::u() == 1"), None);
    oracle(&edited.replace("return legacy::f16", "return acme::f16"), None);
}

const UNNAMED_SIBLING: &str = "namespace acme { int f16() { return 1; } }\n\
     namespace { namespace legacy { int f16() { return 16; } } }\n\
     int g() { return legacy::f16(); }\n\
     int main() { return !(g() == 16); }\n";

#[test]
fn a_root_in_an_unnamed_namespace_can_collide_with_the_enclosing_one() {
    // `acme` then names `::acme` and the unnamed namespace's `acme`.
    check(
        UNNAMED_SIBLING,
        |fe| renamed(fe, &["", "legacy"], "acme"),
        &[
            ("return legacy::f16", Expr, 1, "acme", "QualifierUnstable"),
            ("return legacy::f16", Expr, 1, "::acme", "QualifierUnstable"),
        ],
    );
    oracle(&UNNAMED_SIBLING.replace("legacy", "acme"), Some("ambiguous"));
}

const OUT_OF_LINE: &str = "namespace outer { namespace legacy { int f16(); int f17(); \
     template <typename T> int tf(); struct S { int m(); }; }\n\
     int legacy::f17() { return 17; }\n\
     int legacy::S::m() { return 1; }\n\
     template <> int legacy::tf<int>() { return 3; }\n\
     struct FriendHost { friend int legacy::f16(); }; }\n\
     int outer::legacy::f16() { return 16; }\n\
     int main() { outer::legacy::S s; \
     return !(outer::legacy::f16() + outer::legacy::f17() + s.m() + outer::legacy::tf<int>() == 37); }\n";

#[test]
fn declarator_ids_outside_the_root_openings_certify_full_and_short_spellings() {
    check(
        OUT_OF_LINE,
        |fe| renamed(fe, &["outer", "legacy"], "acme"),
        &[
            ("int legacy::^f17", Redecl, 1, "=", "QualifierUnstable"),
            ("int legacy::^f17", Redecl, 1, "acme", "ok acme"),
            ("int legacy::^f17", Redecl, 1, "outer::acme", "ok outer::acme"),
            ("int legacy::^f17", Redecl, 1, "*", "ok outer::acme"),
            ("int legacy::S::^m", Redecl, 1, "=", "QualifierUnstable"),
            ("int legacy::^tf<int>", SpecTarget, 1, "=", "QualifierUnstable"),
            ("int legacy::^tf<int>", SpecTarget, 1, "acme", "ok acme"),
            ("friend int legacy::^f16", Elaborated, 1, "=", "QualifierUnstable"),
            ("friend int legacy::^f16", Elaborated, 1, "acme", "ok acme"),
            ("int outer::legacy::^f16", Redecl, 2, "=", "QualifierUnstable"),
            ("int outer::legacy::^f16", Redecl, 2, "outer::acme", "ok outer::acme"),
            ("int outer::legacy::^f16", Redecl, 2, "::outer::acme", "ok outer::acme"),
            ("int outer::legacy::^f16", Redecl, 2, "acme", "QualifierUnstable"),
        ],
    );
    // Out-of-line member declarator `int legacy::S::m()`: `m` is a class
    // member, so the namespace target is `S`'s projected owner (`outer::acme`).
    for compat in ["19", "22"] {
        Sources::new("", OUT_OF_LINE).check(compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let sym = |n: &str| fe.ast.symbols().intern(n);
            let m_row = row_at(fe, OUT_OF_LINE, "int legacy::S::^m", Redecl);
            let s_row = row_at(fe, OUT_OF_LINE, "int legacy::^S::m", RefRole::Nns);
            let target = session.projected_ref_owner(s_row).unwrap();
            assert_eq!(
                respell_admissible(&session, m_row, 1, target, false),
                Ok(vec![sym("outer"), sym("acme")])
            );
            assert_eq!(
                respell_admissible_written(&session, m_row, 1, target, &[sym("acme")], false),
                Ok(())
            );
        });
    }
    let edited =
        OUT_OF_LINE.replace("namespace legacy {", "namespace acme {").replace("legacy::", "acme::");
    oracle(&edited, None);
    oracle(
        &edited.replace("int outer::acme::f16()", "int acme::f16()"),
        Some("use of undeclared identifier 'acme'"),
    );

    // Refused twin: a definition inside the retained part of a divided nested
    // root for a member of a moved namespace below it loses enclosure.
    let lost_enclosure = "namespace outer { namespace legacy {\n\
         namespace sub { int f(); }\n\
         int sub::f() { return 1; }\n\
         } }\n";
    for compat in ["19", "22"] {
        Sources::new("", lost_enclosure).check(compat, |fe| {
            let root = namespace(fe, &["outer", "legacy"]);
            let opening = fe
                .ast
                .namespace_defs()
                .find(|d| fe.ast.primary_context(d.decl) == root)
                .unwrap()
                .decl;
            let cut = at(fe, lost_enclosure, "int sub::f()", 0);
            let segments = [
                OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Moved },
                OpeningWrapSegment {
                    opening,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_nested_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                root,
                &[opening],
                &segments,
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let row = row_at(fe, lost_enclosure, "int sub::^f()", Redecl);
            assert_eq!(ask(fe, &session, row, 1, "*"), "QualifierUnstable");
            assert_eq!(ask(fe, &session, row, 1, "acme::sub"), "QualifierUnstable");
        });
    }
    oracle(
        &lost_enclosure
            .replace("namespace legacy {", "namespace acme {")
            .replace("int sub::f()", "} namespace legacy { int acme::sub::f()"),
        Some("does not enclose"),
    );
}

#[test]
fn an_alias_follows_a_top_level_rename() {
    let src = "namespace legacy { int f16() { return 16; } }\nnamespace L = legacy;\n\
         int main() { return !(L::f16() == 16); }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let acme = fe.ast.symbols().intern("acme");
            let op = opening(fe, "main.cpp", "legacy");
            let pp = fe.pp.record().unwrap();
            let s =
                RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[op], acme, &[]).unwrap();
            let alias = row_at(fe, src, "L = ^legacy", NamespaceAlias);
            assert_eq!(ask(fe, &s, alias, 1, "*"), "ok acme");
            assert_eq!(ask(fe, &s, row_at(fe, src, "L::f16", Expr), 1, "="), "ok ");
        });
    }
    oracle(&src.replace("legacy", "acme"), None);
}

#[test]
fn rule_w_works_in_other_sessions_and_enforces_site_checks() {
    // Non-split session (`RequalSession::new`), `replaced == 0` insertion,
    // empty/keyword/macro proposals, and mangled positions.
    let src = "namespace outer { namespace acme { int f16() { return 16; }\n\
         int ov(int x) { return x; } double ov(double x) { return x; } }\n\
         using namespace acme;\n\
         int u() { return f16(); }\n\
         #define BAD 1\n\
         int m() { return f16(); }\n\
         #undef BAD\n\
         template <typename T> auto sig(T x) -> decltype(acme::ov(x)) { return acme::ov(x); } }\n\
         int main() { return !(outer::u() == 16 && outer::m() == 16); }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let sym = |n: &str| ast.symbols().intern(n);
            let session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            let target = NsRef::Real(namespace(fe, &["outer", "acme"]));

            let row_u = row_at(fe, src, "int u() { return ^f16()", Expr);
            // `replaced == 0` inserts `acme::` before unqualified `f16()`.
            assert_eq!(
                respell_admissible_written(&session, row_u, 0, target, &[sym("acme")], false),
                Ok(())
            );
            // Empty proposal and keywords refuse with `UnsupportedForm`.
            assert_eq!(
                respell_admissible_written(&session, row_u, 0, target, &[], false),
                Err(R::UnsupportedForm)
            );
            assert_eq!(
                respell_admissible_written(&session, row_u, 0, target, &[sym("int")], false),
                Err(R::UnsupportedForm)
            );
            assert_eq!(
                respell_admissible_written(&session, row_u, 0, target, &[sym("or")], false),
                Err(R::UnsupportedForm)
            );

            // A component that is a macro at the site refuses `QualifierIsMacro`.
            let row_m = row_at(fe, src, "int m() { return ^f16()", Expr);
            assert_eq!(
                respell_admissible_written(&session, row_m, 0, target, &[sym("BAD")], false),
                Err(R::QualifierIsMacro(sym("BAD")))
            );

            // A mangled signature position refuses a changed qualifier.
            let row_sig = row_at(fe, src, "decltype(acme::^ov(x))", Expr);
            assert_eq!(
                respell_admissible_written(
                    &session,
                    row_sig,
                    1,
                    target,
                    &[sym("outer"), sym("acme")],
                    false,
                ),
                Err(R::DependentName)
            );
        });
    }
}

#[test]
fn rule_w_certifies_macro_written_names_via_landing_certificate_key() {
    // When a macro expands only inside `outer`, the short spelling `acme`
    // certifies through the placement certificate.
    let inside_only = "#define CALL() legacy::f16()\n\
         namespace outer { namespace legacy { int f16() { return 16; } }\n\
         int u() { return CALL(); }\n\
         int v() { return CALL(); } }\n\
         int main() { return !(outer::u() + outer::v() == 32); }\n";
    for compat in ["19", "22"] {
        check_full_pp(inside_only, compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let sym = |n: &str| fe.ast.symbols().intern(n);
            let rows: Vec<_> = fe
                .ast
                .written_refs
                .iter()
                .filter(|(_, r)| r.role == Expr && !r.range.lo.is_file())
                .map(|(id, _)| id)
                .collect();
            assert_eq!(rows.len(), 2);
            let target = projected_respell_target(&session, rows[0], 1).unwrap();
            assert_eq!(
                respell_admissible_written(&session, rows[0], 1, target, &[sym("acme")], false),
                Ok(())
            );
            assert_eq!(
                respell_admissible_written(
                    &session,
                    rows[0],
                    1,
                    target,
                    &[sym("outer"), sym("acme")],
                    false,
                ),
                Ok(())
            );
        });
    }
    oracle(&inside_only.replace("legacy", "acme"), None);

    // When the same macro also expands outside `outer`, `acme` refuses (fails
    // at the outside landing) while `outer::acme` certifies at both landings!
    let mixed = "#define CALL() outer::legacy::f16()\n\
         namespace outer { namespace legacy { int f16() { return 16; } }\n\
         int u() { return CALL(); } }\n\
         int g() { return CALL(); }\n\
         int main() { return !(outer::u() + g() == 32); }\n";
    for compat in ["19", "22"] {
        check_full_pp(mixed, compat, |fe| {
            let session = renamed(fe, &["outer", "legacy"], "acme").unwrap();
            let sym = |n: &str| fe.ast.symbols().intern(n);
            let rows: Vec<_> = fe
                .ast
                .written_refs
                .iter()
                .filter(|(_, r)| r.role == Expr && !r.range.lo.is_file())
                .map(|(id, _)| id)
                .collect();
            assert_eq!(rows.len(), 2);
            let target = projected_respell_target(&session, rows[0], 2).unwrap();
            // Short spelling `acme` fails at the global landing!
            assert_eq!(
                respell_admissible_written(&session, rows[0], 2, target, &[sym("acme")], false),
                Err(R::QualifierUnstable)
            );
            // Full spelling `outer::acme` certifies at both landings!
            assert_eq!(
                respell_admissible_written(
                    &session,
                    rows[0],
                    2,
                    target,
                    &[sym("outer"), sym("acme")],
                    false,
                ),
                Ok(())
            );
        });
    }
    oracle(&mixed.replace("legacy", "acme"), None);
}

#[test]
fn rename_rule_plan_covers_supported_shapes_and_refusals() {
    let src = "namespace outer {\n\
         inline namespace v1 { namespace legacy { int a(); } }\n\
         namespace L = v1::legacy;\n\
         int value = 0;\n\
         }\n\
         namespace ambig {\n\
         inline namespace x1 { namespace dup {} }\n\
         inline namespace x2 { namespace dup {} }\n\
         }\n";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let s = |n: &str| fe.ast.symbols().intern(n);

            // With and without the unwritten inline namespace `v1`: same rule.
            let p_short = rename_rule_plan(
                fe.ast,
                fe.sm,
                &[s("outer"), s("legacy")],
                &[s("outer"), s("acme")],
            )
            .unwrap();
            let p_long = rename_rule_plan(
                fe.ast,
                fe.sm,
                &[s("outer"), s("v1"), s("legacy")],
                &[s("outer"), s("v1"), s("acme")],
            )
            .unwrap();
            assert_eq!(p_short, p_long);

            // Every `RenameRuleRefusal` variant:
            assert_eq!(
                rename_rule_plan(
                    fe.ast,
                    fe.sm,
                    &[s("outer"), s("legacy")],
                    &[s("outer"), s("legacy")],
                ),
                Err(RenameRuleRefusal::Identity)
            );
            assert_eq!(
                rename_rule_plan(
                    fe.ast,
                    fe.sm,
                    &[s("outer"), s("legacy")],
                    &[s("outer"), s("wrap"), s("legacy")],
                ),
                Err(RenameRuleRefusal::DepthChanges)
            );
            assert_eq!(
                rename_rule_plan(fe.ast, fe.sm, &[s("outer"), s("legacy")], &[s("legacy")]),
                Err(RenameRuleRefusal::DepthChanges)
            );
            assert_eq!(
                rename_rule_plan(
                    fe.ast,
                    fe.sm,
                    &[s("outer"), s("legacy")],
                    &[s("other"), s("acme")],
                ),
                Err(RenameRuleRefusal::SeveralComponents)
            );
            assert_eq!(
                rename_rule_plan(
                    fe.ast,
                    fe.sm,
                    &[s("outer"), s("missing")],
                    &[s("outer"), s("acme")],
                ),
                Err(RenameRuleRefusal::NotANamespace(1))
            );
            assert_eq!(
                rename_rule_plan(
                    fe.ast,
                    fe.sm,
                    &[s("outer"), s("value")],
                    &[s("outer"), s("acme")],
                ),
                Err(RenameRuleRefusal::NotANamespace(1))
            );
            assert_eq!(
                rename_rule_plan(fe.ast, fe.sm, &[s("outer"), s("L")], &[s("outer"), s("acme")]),
                Err(RenameRuleRefusal::AliasComponent(1))
            );
            assert_eq!(
                rename_rule_plan(fe.ast, fe.sm, &[s("ambig"), s("dup")], &[s("ambig"), s("acme")],),
                Err(RenameRuleRefusal::Ambiguous(1))
            );
        });
    }
}

#[test]
fn the_whole_namespace_counterfactual_agrees_on_the_full_path() {
    type DiffRow<'a> = (&'a str, RefRole, u8);
    type DiffCase<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a [DiffRow<'a>]);

    // Differential check over a corpus of whole nested renames: `rename_ns`
    // and `with_nested_split_segments` must agree on every full-path query
    // (rooted and unrooted) and on as-written queries.
    let corpus: &[DiffCase<'_>] = &[
        (
            EXAMPLE,
            &["outer", "legacy"],
            &["outer", "acme"],
            &[("return legacy::f16", Expr, 1), ("outer::legacy::f16", Expr, 2)],
        ),
        (
            GLOBAL_ACME,
            &["outer", "legacy"],
            &["outer", "acme"],
            &[
                ("return legacy::f16", Expr, 1),
                ("return acme::f16", Expr, 1),
                ("return acme ::f16", Expr, 1),
            ],
        ),
        (NEARER_ACME, &["outer", "legacy"], &["outer", "acme"], &[("return legacy::f16", Expr, 1)]),
        (
            INLINE_PARENT,
            &["outer", "v1", "legacy"],
            &["outer", "v1", "acme"],
            &[
                ("return legacy::f16", Expr, 1),
                ("return outer::legacy::f16", Expr, 2),
                ("outer::v1::legacy::f16", Expr, 3),
            ],
        ),
        (
            NESTED_DEFINITION,
            &["outer", "legacy"],
            &["outer", "acme"],
            &[
                ("legacy::f16()", Expr, 1),
                ("legacy::f17()", Expr, 1),
                ("legacy::detail::d()", Expr, 2),
            ],
        ),
        (UNHIDDEN, &["outer", "legacy"], &["outer", "acme"], &[("return legacy::f16", Expr, 1)]),
    ];
    for compat in ["19", "22"] {
        for &(src, root_path, new_path, cases) in corpus {
            Sources::new("", src).check(compat, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let sym = |n: &str| ast.symbols().intern(n);
                let root = namespace(fe, root_path);
                let new_syms: Vec<_> = new_path.iter().map(|n| sym(n)).collect();
                let cf = NsCounterfactual { rename_ns: &[(root, &new_syms)], ..Default::default() };
                let whole = RequalSession::new(ast, fe.sm, pp, &cf);
                let split = renamed(fe, root_path, new_path.last().unwrap()).unwrap();
                for &(spelled, role, replaced) in cases {
                    let row = row_at(fe, src, spelled, role);
                    assert_eq!(
                        respell_admissible(&whole, row, 0, NsRef::Real(ast.tu), false),
                        respell_admissible(&split, row, 0, NsRef::Real(ast.tu), false),
                        "{compat} as-written {spelled}"
                    );
                    for rooted in [false, true] {
                        assert_eq!(
                            respell_admissible_projected(&whole, row, replaced, rooted),
                            respell_admissible_projected(&split, row, replaced, rooted),
                            "{compat} projected {spelled} rooted={rooted}"
                        );
                    }
                }
            });
        }
    }
}

#[test]
fn rename_ns_keeps_wrap_and_refuses_invalid_parent_or_unwrap() {
    for compat in ["19", "22"] {
        Sources::new("", EXAMPLE).check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let sym = |n: &str| ast.symbols().intern(n);
            let legacy = opening(fe, "main.cpp", "legacy");
            let target = NsRef::Real(ast.primary_context(legacy));
            let rows = [
                (row_at(fe, EXAMPLE, "return legacy::f16", Expr), 1),
                (row_at(fe, EXAMPLE, "outer::legacy::f16", Expr), 2),
            ];
            for (path, expected) in [
                (
                    vec![sym("outer"), sym("wrap"), sym("legacy")],
                    Ok(vec![sym("outer"), sym("wrap"), sym("legacy")]),
                ),
                (vec![sym("other"), sym("legacy")], Err(R::NoEvidence)),
                (vec![sym("legacy")], Err(R::NoEvidence)),
            ] {
                let cf = NsCounterfactual { rename_ns: &[(legacy, &path)], ..Default::default() };
                let whole = RequalSession::new(ast, fe.sm, pp, &cf);
                for (row, replaced) in rows {
                    for rooted in [false, true] {
                        assert_eq!(
                            respell_admissible(&whole, row, replaced, target, rooted),
                            expected
                        );
                    }
                }
            }
        });
    }
}
