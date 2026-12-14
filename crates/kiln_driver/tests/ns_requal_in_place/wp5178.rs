//! In-place split cuts inside inline, attributed, and pure opener-macro
//! namespace chains, plus `RequalSession::split_reopen_chain` (WP-5178).
//!
//! Covers `[namespace.def.general]/1, /3, /5`, `[namespace.unnamed]/1`,
//! `[dcl.attr.deprecated]`, `[module.interface]`, GNU `visibility` /
//! `type_visibility` / `abi_tag`, and pure opener/closer/attribute macros under
//! `PpRecordScope::Full`.

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_driver::{OpeningWrapSegment, SplitSide, respell_admissible};
use kiln_pp::PpRecordScope;
use kiln_source::Loc;

use RequalReason as R;

use super::*;

fn seg(
    opening: DeclId,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start, end, side }
}

fn find_loc(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn find_ref_after(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + prefix.len();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} at {needle:?} + {prefix:?}"))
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

fn find_opening_by_name(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(sym))
        .nth(nth)
        .unwrap_or_else(|| panic!("missing opening #{nth} of {name}"))
        .decl
}

fn find_anon_opening(fe: &FrontEnd<'_, '_>) -> DeclId {
    fe.ast
        .namespace_defs()
        .find(|n| fe.ast.decls.get(n.decl).name().is_empty())
        .expect("missing anonymous namespace opening")
        .decl
}

fn check_with_scope(
    sources: &Sources,
    compat: &str,
    std_args: &[&str],
    scope: PpRecordScope,
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let path = sources.0.join("main.cpp");
    let mut args: Vec<String> = std_args.iter().map(|s| (*s).to_owned()).collect();
    args.push("-fsyntax-only".to_owned());
    args.push(format!("-fclang-compat={compat}"));
    args.push(path.to_string_lossy().into_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.record_lookups = true;
    let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert!(report.value.is_some());
}

/// Compiles `src` with `clang++-{compat}` using `-Wall -Wextra -Werror` and
/// `-S -emit-llvm -o -`, asserting clean compilation and returning all LLVM IR
/// definition / vtable / RTTI lines for mangled-symbol & visibility comparison.
fn clang_ir(
    sources: &Sources,
    compat: &str,
    std_flag: &str,
    extra: &[&str],
    src: &str,
) -> Vec<String> {
    let compiler = format!("clang++-{compat}");
    let path = sources.0.join(format!("oracle_c{compat}.cpp"));
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(&compiler);
    cmd.arg(std_flag)
        .arg("-Wall")
        .arg("-Wextra")
        .arg("-Werror")
        .args(extra)
        .arg("-S")
        .arg("-emit-llvm")
        .arg("-o")
        .arg("-")
        .arg(&path);
    let output = match cmd.output() {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("{compiler}: {e}"),
    };
    assert!(
        output.status.success(),
        "{compiler} {std_flag} {extra:?} rejected:\n{src}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| l.starts_with("define ") || l.contains("@_ZTV") || l.contains("@_ZTI"))
        .map(ToOwned::to_owned)
        .collect()
}

fn ir_line_for<'a>(lines: &'a [String], sym: &str) -> &'a str {
    lines
        .iter()
        .find(|l| l.contains(sym))
        .unwrap_or_else(|| panic!("missing IR symbol {sym:?} in:\n{}", lines.join("\n")))
}

fn splice_cut(src: &str, cut_needle: &str, reopen_text: &str) -> String {
    let pos = src.find(cut_needle).unwrap_or_else(|| panic!("missing {cut_needle:?}"));
    format!("{}{reopen_text}\n{}", &src[..pos], &src[pos..])
}

/// `[namespace.def.general]/3, /5`: cutting inside `namespace legacy { inline namespace v1 { ... } }`
/// in both `Moved -> Retained` and `Retained -> Moved` orders preserves inline-ness
/// on both sides, certifies `acme::move_me()` and `acme::v1::move_me()`, and emits
/// identical retained mangled symbols on Clang 19 & 22 under `-Wall -Wextra -Werror`.
#[test]
fn inline_namespace_cut_moved_then_retained_and_ir_oracle() {
    const SRC: &str = "\
namespace legacy {
inline namespace v1 {
int move_me() { return 10; }
int keep_me() { return 20; }
}
}
int use_all() { return legacy::move_me() + legacy::v1::move_me() + legacy::keep_me() + legacy::v1::keep_me(); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut = find_loc(fe, SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, v1],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(v1, None, Some(cut), SplitSide::Moved),
                    seg(v1, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();

            let chain = session.split_reopen_chain(cut).unwrap();
            assert_eq!(chain.side, SplitSide::Retained);
            assert_eq!(chain.close_braces, 2);
            assert_eq!(session.split_reopen_chains().len(), 1);
            let rendered = chain.render(ast.symbols());
            assert_eq!(rendered, "} }\nnamespace legacy { inline namespace v1 {");

            let moved_owner = session.projected_owner(find_fn(fe, "move_me")).unwrap();
            let kept_owner = session.projected_owner(find_fn(fe, "keep_me")).unwrap();
            let moved_meta = session.projected_namespace(moved_owner).unwrap();
            let kept_meta = session.projected_namespace(kept_owner).unwrap();
            assert!(matches!(moved_owner, NsRef::New(_)) && moved_meta.inline);
            assert!(matches!(kept_owner, NsRef::Real(_)) && kept_meta.inline);
            let acme_ns = moved_meta.parent.unwrap();

            let call_via_parent =
                find_ref_after(fe, SRC, "legacy::move_me()", "legacy::", RefRole::Expr);
            let call_via_v1 =
                find_ref_after(fe, SRC, "legacy::v1::move_me()", "legacy::v1::", RefRole::Expr);
            let keep_via_parent =
                find_ref_after(fe, SRC, "legacy::keep_me()", "legacy::", RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, call_via_parent, 0, acme_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, call_via_parent, 1, acme_ns, false),
                Ok(vec![acme])
            );
            assert_eq!(
                respell_admissible(&session, call_via_v1, 1, acme_ns, false),
                Ok(vec![acme])
            );
            assert_eq!(
                respell_admissible(&session, keep_via_parent, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );

            let edited = splice_cut(
                &SRC.replacen("namespace legacy", "namespace acme", 1),
                "int keep_me()",
                &rendered,
            )
            .replace("legacy::move_me()", "acme::move_me()")
            .replace("legacy::v1::move_me()", "acme::v1::move_me()");
            let edited_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&edited_ir, "_ZN6legacy2v17keep_meEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy2v17keep_meEv"),
                    "c{compat}: retained mangled symbol changed"
                );
                let _ = ir_line_for(&edited_ir, "_ZN4acme2v17move_meEv");
            }
        });
    }
}

/// `[namespace.def.general]/3, /5`: `Retained -> Moved` cut inside an inline
/// namespace where `acme::v1`'s first opening in the TU is the moved reopen.
#[test]
fn inline_namespace_cut_retained_then_moved_and_ir_oracle() {
    const SRC: &str = "\
namespace legacy {
inline namespace v1 {
int move_me() { return 10; }
int keep_me() { return 20; }
}
}
int use_all() { return legacy::move_me() + legacy::v1::move_me() + legacy::keep_me() + legacy::v1::keep_me(); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut = find_loc(fe, SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, v1],
                &[
                    seg(root, None, Some(cut), SplitSide::Retained),
                    seg(root, Some(cut), None, SplitSide::Moved),
                    seg(v1, None, Some(cut), SplitSide::Retained),
                    seg(v1, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap();
            let chain = session.split_reopen_chain(cut).unwrap();
            assert_eq!(chain.side, SplitSide::Moved);
            assert_eq!(chain.close_braces, 2);
            let rendered = chain.render(ast.symbols());
            assert_eq!(rendered, "} }\nnamespace acme { inline namespace v1 {");

            let moved_owner = session.projected_owner(find_fn(fe, "keep_me")).unwrap();
            assert!(session.projected_namespace(moved_owner).unwrap().inline);

            let edited = splice_cut(SRC, "int keep_me()", &rendered)
                .replace("legacy::keep_me()", "acme::keep_me()")
                .replace("legacy::v1::keep_me()", "acme::v1::keep_me()");
            let edited_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&edited_ir, "_ZN6legacy2v17move_meEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy2v17move_meEv"),
                );
                let _ = ir_line_for(&edited_ir, "_ZN4acme2v17keep_meEv");
            }
        });
    }
}

/// `[namespace.def.general]/1, /3, /5`: C++20 `namespace legacy::inline v1 { ... }`
/// closes and reopens a single brace group (`close_braces == 1`), whereas C++17
/// refuses reopening a multi-component nested inline namespace.
#[test]
fn cxx20_nested_inline_namespace_certifies_and_cxx17_refuses() {
    const SRC_CXX20: &str = "\
namespace legacy::inline v1 {
int move_me() { return 3; }
int keep_me() { return 4; }
}
int use_all() { return legacy::move_me() + legacy::keep_me(); }
";
    let sources = Sources::new("", SRC_CXX20);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC_CXX20);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, SRC_CXX20, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let chain = session.split_reopen_chain(cut).unwrap();
            assert_eq!(chain.close_braces, 1);
            assert_eq!(chain.groups.len(), 1);
            assert_eq!(chain.groups[0].components.len(), 2);
            let rendered = chain.render(ast.symbols());
            assert_eq!(rendered, "}\nnamespace legacy::inline v1 {");

            let edited = splice_cut(
                &SRC_CXX20.replacen("namespace legacy::inline v1", "namespace acme::inline v1", 1),
                "int keep_me()",
                &rendered,
            )
            .replace("legacy::move_me()", "acme::move_me()");
            let edited_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&edited_ir, "_ZN6legacy2v17keep_meEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy2v17keep_meEv"),
                );
                let _ = ir_line_for(&edited_ir, "_ZN4acme2v17move_meEv");
            }
        });
    }

    // In C++17, reopening `namespace legacy::v1` as `namespace acme::inline v1` is ill-formed.
    let src_cxx17 = "\
namespace legacy { inline namespace v1 { int seed() { return 1; } } }
namespace legacy::v1 {
int keep_me() { return 2; }
int move_me() { return 3; }
}
";
    let sources17 = Sources::new("", src_cxx17);
    for compat in ["19", "22"] {
        sources17.check_with_args(compat, &["-std=c++17"], |fe| {
            let root = find_opening_by_name(fe, "legacy", 1);
            let cut = find_loc(fe, src_cxx17, "int move_me()");
            let err = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Retained),
                    seg(root, Some(cut), None, SplitSide::Moved),
                ],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm, "c{compat}");
        });
    }
}

/// `[namespace.unnamed]/1`, `[namespace.def.general]/5`: anonymous inline
/// namespace split certifies and compiles cleanly under Clang 19 & 22.
#[test]
fn anonymous_inline_namespace_cut_certifies() {
    const SRC: &str = "\
namespace legacy {
inline namespace {
int move_me() { return 7; }
int keep_me() { return 8; }
}
}
int use_all() { return legacy::move_me() + legacy::keep_me(); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let anon = find_anon_opening(fe);
            let cut = find_loc(fe, SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, anon],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(anon, None, Some(cut), SplitSide::Moved),
                    seg(anon, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let chain = session.split_reopen_chain(cut).unwrap();
            assert_eq!(chain.close_braces, 2);
            let rendered = chain.render(ast.symbols());
            assert_eq!(rendered, "} }\nnamespace legacy { inline namespace {");

            let moved_owner = session.projected_owner(find_fn(fe, "move_me")).unwrap();
            let meta = session.projected_namespace(moved_owner).unwrap();
            assert!(meta.inline && meta.anonymous);

            let edited = splice_cut(
                &SRC.replacen("namespace legacy", "namespace acme", 1),
                "int keep_me()",
                &rendered,
            )
            .replace("legacy::move_me()", "acme::move_me()");
            let edited_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&edited_ir, "_ZN6legacy12_GLOBAL__N_17keep_meEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy12_GLOBAL__N_17keep_meEv"),
                );
                let _ = ir_line_for(&edited_ir, "_ZN4acme12_GLOBAL__N_17move_meEv");
            }
        });
    }
}

/// `[namespace.def.general]/3, /5`: cutting an inline namespace must refuse
/// whenever either projected side's earliest start in the TU is a non-inline
/// opening (plain nested block or C++20 `namespace legacy::v1`), while a cut
/// whose moved side starts at a synthesized `inline` reopen certifies.
#[test]
fn non_inline_reopen_of_inline_namespace_refuses_non_inline_side() {
    const PLAIN_SRC: &str = "\
namespace legacy { inline namespace v1 { int z() { return 1; } } }
namespace legacy {
namespace v1 {
int b() { return 2; }
int c() { return 3; }
}
}
int use_all() { return legacy::z() + legacy::b() + legacy::c(); }
";
    const CXX20_SRC: &str = "\
namespace legacy::inline v1 { int z() { return 1; } }
namespace legacy::v1 {
int b() { return 2; }
int c() { return 3; }
}
";
    const MOVED_FIRST_SRC: &str = "\
namespace legacy {
inline namespace v1 {
int a() { return 1; }
int b() { return 2; }
}
}
namespace legacy {
namespace v1 {
int c() { return 3; }
int d() { return 4; }
}
}
";

    let plain = Sources::new("", PLAIN_SRC);
    for compat in ["19", "22"] {
        // `PLAIN_SRC` intentionally contains an original non-inline reopening of `v1`.
        let extra = ["-Wno-inline-namespace-reopened-noninline"];
        let orig_ir = clang_ir(&plain, compat, "-std=c++20", &extra, PLAIN_SRC);
        plain.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root2 = find_opening_by_name(fe, "legacy", 1);
            let v1_2 = find_opening_by_name(fe, "v1", 1);
            let cut = find_loc(fe, PLAIN_SRC, "int c()");

            // Moved -> Retained: moved `acme::v1` starts at non-inline `namespace v1 {` -> refuse.
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root2, v1_2],
                &[
                    seg(root2, None, Some(cut), SplitSide::Moved),
                    seg(root2, Some(cut), None, SplitSide::Retained),
                    seg(v1_2, None, Some(cut), SplitSide::Moved),
                    seg(v1_2, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_2), "c{compat}");

            // Positive control (Retained -> Moved): Retained starts at opening #0
            // (`inline namespace v1`) and Moved starts at the synthesized `inline` reopen.
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root2, v1_2],
                &[
                    seg(root2, None, Some(cut), SplitSide::Retained),
                    seg(root2, Some(cut), None, SplitSide::Moved),
                    seg(v1_2, None, Some(cut), SplitSide::Retained),
                    seg(v1_2, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(rendered, "} }\nnamespace acme { inline namespace v1 {");
            let c_owner = session.projected_owner(find_fn(fe, "c")).unwrap();
            assert!(session.projected_namespace(c_owner).unwrap().inline);
            let edited =
                splice_cut(PLAIN_SRC, "int c()", &rendered).replace("legacy::c()", "acme::c()");
            let ed_ir = clang_ir(&plain, compat, "-std=c++20", &extra, &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&ed_ir, "_ZN6legacy2v11bEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy2v11bEv"),
                );
                let _ = ir_line_for(&ed_ir, "_ZN4acme2v11cEv");
            }
        });
    }

    assert_non_inline_cxx20_and_moved_first_refuse(CXX20_SRC, MOVED_FIRST_SRC);
    assert_enclosing_cut_non_inline_side_refuses();
}

fn assert_enclosing_cut_non_inline_side_refuses() {
    // Cut inside the enclosing `legacy` opening puts a non-inline `namespace v1 {`
    // first on the moved side (`acme::v1`) -> must refuse.
    const ENCLOSING_MOVED_SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 1; } } }
namespace legacy {
int x() { return 0; }
namespace v1 { int b() { return 2; } }
}
int use_b() { return legacy::b(); }
";
    // Opening #0 `inline namespace v1` wholly Moved and cut inside enclosing `legacy#1`
    // leaves non-inline `namespace v1 {` first on the retained side (`legacy::v1`) -> must refuse.
    const ENCLOSING_RETAINED_SRC: &str = "\
namespace legacy { inline namespace v1 { int a() { return 1; } } }
namespace legacy {
namespace v1 { int c() { return 3; } }
int x() { return 0; }
}
int use_c() { return legacy::c(); }
";
    let moved = Sources::new("", ENCLOSING_MOVED_SRC);
    let retained = Sources::new("", ENCLOSING_RETAINED_SRC);
    for compat in ["19", "22"] {
        moved.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root1 = find_opening_by_name(fe, "legacy", 1);
            let v1_1 = find_opening_by_name(fe, "v1", 1);
            let cut = find_loc(fe, ENCLOSING_MOVED_SRC, "namespace v1 { int b()");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root1],
                &[
                    seg(root1, None, Some(cut), SplitSide::Retained),
                    seg(root1, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_1), "c{compat} enclosing cut moved non-inline");
        });

        retained.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let root1 = find_opening_by_name(fe, "legacy", 1);
            let v1_1 = find_opening_by_name(fe, "v1", 1);
            let cut = find_loc(fe, ENCLOSING_RETAINED_SRC, "int x() { return 0; }");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0, root1],
                &[
                    seg(root0, None, None, SplitSide::Moved),
                    seg(root1, None, Some(cut), SplitSide::Retained),
                    seg(root1, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_1), "c{compat} enclosing cut retained non-inline");
        });
    }
}

fn assert_non_inline_cxx20_and_moved_first_refuse(cxx20_src: &str, moved_first_src: &str) {
    let cxx20 = Sources::new("", cxx20_src);
    let moved_first = Sources::new("", moved_first_src);
    for compat in ["19", "22"] {
        // C++20 `namespace legacy::v1` cut Moved -> Retained: moved side non-inline -> refuse.
        cxx20.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root2 = find_opening_by_name(fe, "legacy", 1);
            let v1_2 = find_opening_by_name(fe, "v1", 1);
            let cut = find_loc(fe, cxx20_src, "int c()");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root2],
                &[
                    seg(root2, None, Some(cut), SplitSide::Moved),
                    seg(root2, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_2), "c{compat}");
        });

        // Opening #0 `inline namespace v1` wholly Moved + opening #1 `namespace v1`
        // cut (Retained | Moved): Retained starts at non-inline opening #1 -> refuse.
        moved_first.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let root1 = find_opening_by_name(fe, "legacy", 1);
            let v1_1 = find_opening_by_name(fe, "v1", 1);
            let cut = find_loc(fe, moved_first_src, "int d()");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0, root1, v1_1],
                &[
                    seg(root0, None, None, SplitSide::Moved),
                    seg(root1, None, Some(cut), SplitSide::Retained),
                    seg(root1, Some(cut), None, SplitSide::Moved),
                    seg(v1_1, None, Some(cut), SplitSide::Retained),
                    seg(v1_1, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.decl, Some(v1_1), "c{compat}");
        });
    }
}

/// GNU `visibility` (pre-name C++11 and post-name GNU) is per-opening:
/// repeating it via `split_reopen_chain` preserves `dso_local` IR under
/// `-fvisibility=hidden` on Clang 19 & 22.
#[test]
fn visibility_preserves_ir_under_fvisibility_hidden() {
    const VIS_SRC: &str = "\
namespace [[gnu::visibility(\"default\")]] legacy {
namespace inner {
int move_me() { return 1; }
int keep_me() { return 2; }
}
}
";
    const POST_GNU_VIS_SRC: &str = "\
namespace legacy __attribute__((visibility(\"default\"))) {
int move_me() { return 1; }
int keep_me() { return 2; }
}
";
    for compat in ["19", "22"] {
        let s1 = Sources::new("", VIS_SRC);
        let orig1 = clang_ir(&s1, compat, "-std=c++20", &["-fvisibility=hidden"], VIS_SRC);
        s1.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let inner = find_opening_by_name(fe, "inner", 0);
            let cut = find_loc(fe, VIS_SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, inner],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(inner, None, Some(cut), SplitSide::Moved),
                    seg(inner, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(
                rendered,
                "} }\nnamespace [[gnu::visibility(\"default\")]] legacy { namespace inner {"
            );
            let edited = splice_cut(
                &VIS_SRC.replacen("]] legacy", "]] acme", 1),
                "int keep_me()",
                &rendered,
            );
            let ed1 = clang_ir(&s1, compat, "-std=c++20", &["-fvisibility=hidden"], &edited);
            if !orig1.is_empty() {
                assert_eq!(
                    ir_line_for(&ed1, "_ZN6legacy5inner7keep_meEv"),
                    ir_line_for(&orig1, "_ZN6legacy5inner7keep_meEv"),
                );
                assert!(ir_line_for(&ed1, "_ZN4acme5inner7move_meEv").contains("dso_local"));
            }
        });

        let s2 = Sources::new("", POST_GNU_VIS_SRC);
        let orig2 = clang_ir(&s2, compat, "-std=c++20", &["-fvisibility=hidden"], POST_GNU_VIS_SRC);
        s2.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, POST_GNU_VIS_SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(rendered, "}\nnamespace legacy __attribute__((visibility(\"default\"))) {");
            let edited = splice_cut(
                &POST_GNU_VIS_SRC.replacen("namespace legacy", "namespace acme", 1),
                "int keep_me()",
                &rendered,
            );
            let ed2 = clang_ir(&s2, compat, "-std=c++20", &["-fvisibility=hidden"], &edited);
            if !orig2.is_empty() {
                assert_eq!(
                    ir_line_for(&ed2, "_ZN6legacy7keep_meEv"),
                    ir_line_for(&orig2, "_ZN6legacy7keep_meEv"),
                );
                assert!(ir_line_for(&ed2, "_ZN4acme7move_meEv").contains("dso_local"));
            }
        });
    }
}

/// Clang `type_visibility("default")` preserves vtable and RTTI visibility on
/// both sides under `-fvisibility=hidden` on Clang 19 & 22.
#[test]
fn type_visibility_preserves_vtable_ir_under_fvisibility_hidden() {
    const TYPE_VIS_SRC: &str = "\
namespace __attribute__((type_visibility(\"default\"))) legacy {
struct Move { virtual ~Move(); };
Move::~Move() {}
struct Keep { virtual ~Keep(); };
Keep::~Keep() {}
}
";
    for compat in ["19", "22"] {
        let s3 = Sources::new("", TYPE_VIS_SRC);
        let orig3 = clang_ir(&s3, compat, "-std=c++20", &["-fvisibility=hidden"], TYPE_VIS_SRC);
        s3.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, TYPE_VIS_SRC, "struct Keep");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            let edited = splice_cut(
                &TYPE_VIS_SRC.replacen("legacy {", "acme {", 1),
                "struct Keep",
                &rendered,
            );
            let ed3 = clang_ir(&s3, compat, "-std=c++20", &["-fvisibility=hidden"], &edited);
            if !orig3.is_empty() {
                assert_eq!(
                    ir_line_for(&ed3, "@_ZTVN6legacy4KeepE"),
                    ir_line_for(&orig3, "@_ZTVN6legacy4KeepE"),
                );
                assert!(ir_line_for(&ed3, "@_ZTVN4acme4MoveE").contains("dso_local"));
            }
        });
    }
}

/// GNU `abi_tag` directly on a cut inline namespace preserves exact Itanium
/// `B5cxx11` mangling on both sides in Clang 19 & 22 LLVM IR.
#[test]
fn abi_tag_direct_preserves_mangling() {
    const DIRECT_SRC: &str = "\
namespace legacy {
inline namespace __attribute__((abi_tag(\"cxx11\"))) __cxx11 {
struct A {};
struct B {};
}
}
legacy::A make_a() { return {}; }
legacy::B make_b() { return {}; }
";
    for compat in ["19", "22"] {
        let s1 = Sources::new("", DIRECT_SRC);
        let orig1 = clang_ir(&s1, compat, "-std=c++20", &[], DIRECT_SRC);
        s1.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let cxx11 = find_opening_by_name(fe, "__cxx11", 0);
            let cut = find_loc(fe, DIRECT_SRC, "struct B {};");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, cxx11],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(cxx11, None, Some(cut), SplitSide::Moved),
                    seg(cxx11, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(
                rendered,
                "} }\nnamespace legacy { inline namespace __attribute__((abi_tag(\"cxx11\"))) __cxx11 {"
            );
            let edited = splice_cut(
                &DIRECT_SRC.replacen("namespace legacy", "namespace acme", 1),
                "struct B {};",
                &rendered,
            )
            .replace("legacy::A", "acme::A");
            let ed1 = clang_ir(&s1, compat, "-std=c++20", &[], &edited);
            if !orig1.is_empty() {
                assert_eq!(
                    ir_line_for(&ed1, "_Z6make_aB5cxx11v"),
                    ir_line_for(&orig1, "_Z6make_aB5cxx11v"),
                );
                assert_eq!(
                    ir_line_for(&ed1, "_Z6make_bB5cxx11v"),
                    ir_line_for(&orig1, "_Z6make_bB5cxx11v"),
                );
            }
        });
    }
}

/// Cross-opening `abi_tag("cxx11")` inheritance when cutting a later opening
/// that omitted `abi_tag` synthesizes the canonical tag onto the reopened side.
#[test]
fn abi_tag_cross_opening_inheritance_preserves_mangling() {
    const INHERITED_SRC: &str = "\
namespace legacy {
inline namespace __attribute__((abi_tag(\"cxx11\"))) __cxx11 {
struct A {};
}
}
namespace legacy {
inline namespace __cxx11 {
struct B {};
struct C {};
}
}
legacy::B make_b() { return {}; }
legacy::C make_c() { return {}; }
";
    for compat in ["19", "22"] {
        let s2 = Sources::new("", INHERITED_SRC);
        let orig2 = clang_ir(&s2, compat, "-std=c++20", &[], INHERITED_SRC);
        s2.check(compat, |fe| {
            let ast = fe.ast;
            let root2 = find_opening_by_name(fe, "legacy", 1);
            let cxx11_2 = find_opening_by_name(fe, "__cxx11", 1);
            let cut = find_loc(fe, INHERITED_SRC, "struct C {};");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root2, cxx11_2],
                &[
                    seg(root2, None, Some(cut), SplitSide::Retained),
                    seg(root2, Some(cut), None, SplitSide::Moved),
                    seg(cxx11_2, None, Some(cut), SplitSide::Retained),
                    seg(cxx11_2, Some(cut), None, SplitSide::Moved),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(
                rendered,
                "} }\nnamespace acme { inline namespace __attribute__((abi_tag(\"cxx11\"))) __cxx11 {"
            );
            let edited =
                splice_cut(INHERITED_SRC, "struct C {};", &rendered).replace("legacy::C", "acme::C");
            let ed2 = clang_ir(&s2, compat, "-std=c++20", &[], &edited);
            if !orig2.is_empty() {
                assert_eq!(
                    ir_line_for(&ed2, "_Z6make_bB5cxx11v"),
                    ir_line_for(&orig2, "_Z6make_bB5cxx11v"),
                );
                assert_eq!(
                    ir_line_for(&ed2, "_Z6make_cB5cxx11v"),
                    ir_line_for(&orig2, "_Z6make_cB5cxx11v"),
                );
            }
        });
    }
}

/// GNU `abi_tag` on an inline namespace is taken by Clang solely from the
/// namespace's first opening in the TU (tags on later reopens are silently
/// ignored). Any split — cut or whole-opening — whose earliest start on either
/// projected side is an untagged opening must refuse.
#[test]
fn abi_tag_earliest_start_refusals_and_ir_oracle() {
    const SRC: &str = "\
namespace legacy {
inline namespace __attribute__((abi_tag(\"cxx11\"))) __cxx11 {
struct A {};
}
}
namespace legacy {
inline namespace __cxx11 {
struct B {};
}
}
namespace legacy {
inline namespace __cxx11 {
struct C {};
struct D {};
}
}
legacy::B make_b() { return {}; }
legacy::D make_d() { return {}; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        // Confirm Clang 19 & 22 drop `B5cxx11` when opening #0 moves out and an
        // untagged earlier opening starts the retained or moved side.
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        if !orig_ir.is_empty() {
            let _ = ir_line_for(&orig_ir, "_Z6make_bB5cxx11v");
            let broken = SRC.replacen("namespace legacy", "namespace acme", 1);
            let broken_ir = clang_ir(&sources, compat, "-std=c++20", &[], &broken);
            assert!(
                !broken_ir.iter().any(|l| l.contains("_Z6make_bB5cxx11v")),
                "c{compat}: expected Clang to drop abi_tag when untagged opening #1 is first"
            );
            let _ = ir_line_for(&broken_ir, "_Z6make_bv");
        }

        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root0 = find_opening_by_name(fe, "legacy", 0);
            let root1 = find_opening_by_name(fe, "legacy", 1);
            let root2 = find_opening_by_name(fe, "legacy", 2);
            let cxx11_1 = find_opening_by_name(fe, "__cxx11", 1);
            let cxx11_2 = find_opening_by_name(fe, "__cxx11", 2);
            let cut = find_loc(fe, SRC, "struct D {};");

            // Case 1 (cut): tagged #0 Moved, untagged #1 Retained, untagged #2 cut (C Retained | D Moved)
            // -> Retained starts at untagged #1 -> refuse.
            let err1 = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0, root2, cxx11_2],
                &[
                    seg(root0, None, None, SplitSide::Moved),
                    seg(root2, None, Some(cut), SplitSide::Retained),
                    seg(root2, Some(cut), None, SplitSide::Moved),
                    seg(cxx11_2, None, Some(cut), SplitSide::Retained),
                    seg(cxx11_2, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err1.decl, Some(cxx11_1), "c{compat} retained untagged start");

            // Case 2 (cut): tagged #0 Retained, untagged #1 Moved, untagged #2 cut (C Retained | D Moved)
            // -> Moved starts at untagged #1 -> refuse (synthesized reopen on #2 is too late).
            let err2 = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root1, root2, cxx11_2],
                &[
                    seg(root1, None, None, SplitSide::Moved),
                    seg(root2, None, Some(cut), SplitSide::Retained),
                    seg(root2, Some(cut), None, SplitSide::Moved),
                    seg(cxx11_2, None, Some(cut), SplitSide::Retained),
                    seg(cxx11_2, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err2.decl, Some(cxx11_1), "c{compat} moved untagged start");

            // Case 3 (whole-opening split, no cuts): tagged #0 Moved, untagged #1/#2 Retained
            // -> Retained starts at untagged #1 -> refuse in both split APIs.
            let err3_seg = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                &[seg(root0, None, None, SplitSide::Moved)],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err3_seg.decl, Some(cxx11_1), "c{compat} whole-opening segment split");

            let err3_whole = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root0],
                acme,
                &[],
            );
            assert!(err3_whole.is_err(), "c{compat} whole-opening with_retained_openings");
        });
    }
}

/// `[dcl.attr.deprecated]`: `[[deprecated("...")]]` is preserved on reopen.
#[test]
fn deprecated_namespace_cut_preserves_attribute() {
    const SRC: &str = "\
namespace [[deprecated(\"use acme\")]] legacy {
int move_me() { return 1; }
int keep_me() { return 2; }
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, SRC, "int keep_me()");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(rendered, "}\nnamespace [[deprecated(\"use acme\")]] legacy {");
            let edited =
                splice_cut(&SRC.replacen("]] legacy", "]] acme", 1), "int keep_me()", &rendered);
            let edited_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&edited_ir, "_ZN6legacy7keep_meEv"),
                    ir_line_for(&orig_ir, "_ZN6legacy7keep_meEv"),
                );
                let _ = ir_line_for(&edited_ir, "_ZN4acme7move_meEv");
            }
        });
    }
}

/// Fail-closed refusal matrix: `#pragma GCC visibility push` across cut in
/// visibility-attributed namespace, unknown/dropped/mixed/empty attributes,
/// post-name C++11 attribute, active macro shadowing `inline` or attribute
/// identifiers at cut `b`, and `export namespace` (`[module.interface]`).
#[test]
fn fail_closed_refusal_matrix() {
    let cases: &[(&str, &str, &str, RequalReason)] = &[
        (
            "pragma-visibility-push-across-cut",
            "namespace [[gnu::visibility(\"default\")]] legacy {\n#pragma GCC visibility push(hidden)\nint a();\nint b();\n#pragma GCC visibility pop\n}\n",
            "int b();",
            R::UnsupportedForm,
        ),
        (
            "mixed-allowlisted-and-unknown-attr",
            "namespace [[gnu::visibility(\"default\"), vendor::custom]] legacy {\nint a();\nint b();\n}\n",
            "int b();",
            R::UnsupportedForm,
        ),
        (
            "empty-cxx11-attr",
            "namespace [[]] legacy {\nint a();\nint b();\n}\n",
            "int b();",
            R::UnsupportedForm,
        ),
        (
            "export-namespace-braceless",
            "export module m;\nexport namespace legacy {\nint a();\nint b();\n}\n",
            "int b();",
            R::UnsupportedForm,
        ),
    ];

    for &(label, src, cut_needle, expected_reason) in cases {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let root = find_opening_by_name(fe, "legacy", 0);
                let cut = find_loc(fe, src, cut_needle);
                let err = RequalSession::with_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                    ],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, expected_reason, "{label} c{compat}: {err:?}");
            });
        }
    }

    // Post-name C++11 attribute (accepted on Clang 19, error on Clang 22): must refuse on compat 19.
    let post_cxx11 = "namespace legacy [[gnu::visibility(\"default\")]] {\nint a();\nint b();\n}\n";
    let post_sources = Sources::new("", post_cxx11);
    post_sources.check("19", |fe| {
        let root = find_opening_by_name(fe, "legacy", 0);
        let cut = find_loc(fe, post_cxx11, "int b();");
        let err = RequalSession::with_split_segments(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[root],
            &[
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
            ],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap_err();
        assert_eq!(err.reason, R::UnsupportedForm);
    });

    // Active `#define inline` or `#define visibility` at cut boundary refuses with `QualifierIsMacro`.
    assert_cut_macro_shadow_refusal();
}

fn assert_cut_macro_shadow_refusal() {
    const INLINE_MACRO_AT_CUT: &str = "\
namespace legacy {
inline namespace v1 {
int a();
#define inline BAD
int b();
#undef inline
}
}
";
    let im_sources = Sources::new("", INLINE_MACRO_AT_CUT);
    for compat in ["19", "22"] {
        im_sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut = find_loc(fe, INLINE_MACRO_AT_CUT, "int b();");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, v1],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(v1, None, Some(cut), SplitSide::Moved),
                    seg(v1, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(
                err.reason,
                R::QualifierIsMacro(ast.symbols().intern("inline")),
                "c{compat}"
            );
        });
    }

    let vis_macro_at_cut = "\
namespace [[gnu::visibility(\"default\")]] legacy {
int a();
#define visibility BAD
int b();
#undef visibility
}
";
    let vm_sources = Sources::new("", vis_macro_at_cut);
    for compat in ["19", "22"] {
        vm_sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, vis_macro_at_cut, "int b();");
            let err = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(
                err.reason,
                R::QualifierIsMacro(ast.symbols().intern("visibility")),
                "c{compat}"
            );
        });
    }
}

/// `[dcl.attr.grammar]`, `[cpp.replace]`: attribute-only macros on a
/// file-spelled header render verbatim as written under `PpRecordScope::Full`,
/// refuse when undefined/redefined before the cut, and refuse under
/// `PpRecordScope::Structure`.
#[test]
fn pure_attribute_macros_full_vs_structure() {
    const M1_SRC: &str = "\
#define MY_VIS __attribute__((visibility(\"default\")))
#define MY_ABI __attribute__((abi_tag(\"cxx11\")))
namespace MY_VIS legacy {
inline namespace MY_ABI __cxx11 {
struct A {};
int move_me() { return 1; }
struct B {};
int keep_me() { return 2; }
}
}
legacy::A make_a() { return {}; }
legacy::B make_b() { return {}; }
";
    let m1 = Sources::new("", M1_SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&m1, compat, "-std=c++20", &["-fvisibility=hidden"], M1_SRC);
        check_with_scope(&m1, compat, &["-std=c++20"], PpRecordScope::Full, |fe| {
            let ast = fe.ast;
            let root = find_opening_by_name(fe, "legacy", 0);
            let cxx11 = find_opening_by_name(fe, "__cxx11", 0);
            let cut = find_loc(fe, M1_SRC, "struct B {};");
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, cxx11],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(cxx11, None, Some(cut), SplitSide::Moved),
                    seg(cxx11, Some(cut), None, SplitSide::Retained),
                ],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let rendered = session.split_reopen_chain(cut).unwrap().render(ast.symbols());
            assert_eq!(
                rendered,
                "} }\nnamespace MY_VIS legacy { inline namespace MY_ABI __cxx11 {"
            );
            let edited = splice_cut(
                &M1_SRC.replacen("MY_VIS legacy", "MY_VIS acme", 1),
                "struct B {};",
                &rendered,
            )
            .replace("legacy::A", "acme::A");
            let ed_ir = clang_ir(&m1, compat, "-std=c++20", &["-fvisibility=hidden"], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&ed_ir, "_Z6make_bB5cxx11v"),
                    ir_line_for(&orig_ir, "_Z6make_bB5cxx11v"),
                );
                assert!(ir_line_for(&ed_ir, "_ZN6legacy7__cxx117keep_meEv").contains("dso_local"));
                assert!(ir_line_for(&ed_ir, "_ZN4acme7__cxx117move_meEv").contains("dso_local"));
                assert_eq!(
                    ir_line_for(&ed_ir, "_Z6make_aB5cxx11v"),
                    ir_line_for(&orig_ir, "_Z6make_aB5cxx11v"),
                );
            }
        });

        check_with_scope(&m1, compat, &["-std=c++20"], PpRecordScope::Structure, |fe| {
            let root = find_opening_by_name(fe, "legacy", 0);
            let cxx11 = find_opening_by_name(fe, "__cxx11", 0);
            let cut = find_loc(fe, M1_SRC, "struct B {};");
            let err = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, cxx11],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(cxx11, None, Some(cut), SplitSide::Moved),
                    seg(cxx11, Some(cut), None, SplitSide::Retained),
                ],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm, "c{compat}");
        });
    }

    assert_undef_attribute_macro_refuses();
}

fn assert_undef_attribute_macro_refuses() {
    // `#undef MY_VIS` before the cut refuses because `MY_VIS` no longer expands identically.
    let undef_src = "\
#define MY_VIS __attribute__((visibility(\"default\")))
namespace MY_VIS legacy {
int a();
#undef MY_VIS
int b();
}
";
    let u = Sources::new("", undef_src);
    for compat in ["19", "22"] {
        check_with_scope(&u, compat, &["-std=c++20"], PpRecordScope::Full, |fe| {
            let root = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, undef_src, "int b();");
            let err = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                ],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::UnsupportedForm, "c{compat}");
        });
    }
}

/// `[cpp.replace]`, `[namespace.def.general]/3, /5`: a pure root opener/closer
/// macro (`ABSL_NAMESPACE_BEGIN` / `ABSL_NAMESPACE_END`) renders its written
/// macro invocations on a `Retained -> Retained` cut under `Full`, refuses
/// `Retained -> Moved` (`UnsupportedForm`, since the macro cannot rename the
/// root), refuses `Moved -> Retained`, and refuses under `Structure`.
#[test]
fn pure_root_opener_macro_rendering_and_refusals() {
    const SRC: &str = "\
#define ABSL_NAMESPACE_BEGIN namespace absl { inline namespace lts_20240116 {
#define ABSL_NAMESPACE_END } }
ABSL_NAMESPACE_BEGIN
int first_fn() { return 10; }
int second_fn() { return 20; }
ABSL_NAMESPACE_END
int use_all() { return absl::first_fn() + absl::second_fn(); }
";
    let src = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_ir = clang_ir(&src, compat, "-std=c++20", &[], SRC);
        check_with_scope(&src, compat, &["-std=c++20"], PpRecordScope::Full, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "absl", 0);
            let lts = find_opening_by_name(fe, "lts_20240116", 0);
            let cut = find_loc(fe, SRC, "int second_fn()");

            // Retained -> Retained renders the written opener/closer macro invocations once.
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, lts],
                &[
                    seg(root, None, Some(cut), SplitSide::Retained),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(lts, None, Some(cut), SplitSide::Retained),
                    seg(lts, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap();
            let chain = session.split_reopen_chain(cut).unwrap();
            assert_eq!(chain.groups[0].opener_macro.as_deref(), Some("ABSL_NAMESPACE_BEGIN"));
            assert_eq!(chain.groups[0].closer_macro.as_deref(), Some("ABSL_NAMESPACE_END"));
            let rendered = chain.render(ast.symbols());
            assert_eq!(rendered, "ABSL_NAMESPACE_END\nABSL_NAMESPACE_BEGIN");
            let edited = splice_cut(SRC, "int second_fn()", &rendered);
            let ed_ir = clang_ir(&src, compat, "-std=c++20", &[], &edited);
            if !orig_ir.is_empty() {
                assert_eq!(
                    ir_line_for(&ed_ir, "_ZN4absl12lts_202401168first_fnEv"),
                    ir_line_for(&orig_ir, "_ZN4absl12lts_202401168first_fnEv"),
                );
                assert_eq!(
                    ir_line_for(&ed_ir, "_ZN4absl12lts_202401169second_fnEv"),
                    ir_line_for(&orig_ir, "_ZN4absl12lts_202401169second_fnEv"),
                );
            }

            // Retained -> Moved refuses: rendering `ABSL_NAMESPACE_BEGIN` cannot rename `absl` -> `acme`.
            let err_rm = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, lts],
                &[
                    seg(root, None, Some(cut), SplitSide::Retained),
                    seg(root, Some(cut), None, SplitSide::Moved),
                    seg(lts, None, Some(cut), SplitSide::Retained),
                    seg(lts, Some(cut), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err_rm.reason, R::UnsupportedForm, "c{compat}");

            // Moved -> Retained needs a retained opener that survives renaming `absl`.
            let err_mr = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, lts],
                &[
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(lts, None, Some(cut), SplitSide::Moved),
                    seg(lts, Some(cut), None, SplitSide::Retained),
                ],
                acme,
                &[],
            )
            .unwrap_err();
            assert_eq!(err_mr.reason, R::InsideMacroInvocation, "c{compat}");
            assert_eq!(err_mr.boundary, Some(cut), "c{compat}");
        });
    }

    assert_root_opener_macro_structure_refuses(&src, SRC);
}

fn assert_root_opener_macro_structure_refuses(sources: &Sources, src: &str) {
    for compat in ["19", "22"] {
        check_with_scope(sources, compat, &["-std=c++20"], PpRecordScope::Structure, |fe| {
            let root = find_opening_by_name(fe, "absl", 0);
            let lts = find_opening_by_name(fe, "lts_20240116", 0);
            let cut = find_loc(fe, src, "int second_fn()");
            let err = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, lts],
                &[
                    seg(root, None, Some(cut), SplitSide::Retained),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(lts, None, Some(cut), SplitSide::Retained),
                    seg(lts, Some(cut), None, SplitSide::Retained),
                ],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, R::InsideMacroInvocation, "c{compat}");
        });
    }
}

/// `[cpp.replace]`, `[namespace.def.general]/3, /5`: a `#ifdef`-configurable
/// nested opener/closer macro (`VER_BEGIN` / `VER_END`) renders its written
/// macro invocations rather than hardcoding expansion text, so the spliced
/// file compiles cleanly with identical retained mangling under BOTH
/// `-DUSE_INLINE` and `-UUSE_INLINE` on Clang 19 & 22.
#[test]
fn ifdef_configurable_nested_opener_macro_dual_config_ir_oracle() {
    const SRC: &str = "\
#ifdef USE_INLINE
#define VER_BEGIN inline namespace v1 {
#define VER_END }
#else
#define VER_BEGIN
#define VER_END
#endif
namespace legacy {
VER_BEGIN
int move_me() { return 5; }
int keep_me() { return 6; }
VER_END
}
int use_all() { return legacy::move_me() + legacy::keep_me(); }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        let orig_inline_ir = clang_ir(&sources, compat, "-std=c++20", &["-DUSE_INLINE"], SRC);
        let orig_plain_ir = clang_ir(&sources, compat, "-std=c++20", &[], SRC);
        check_with_scope(
            &sources,
            compat,
            &["-std=c++20", "-DUSE_INLINE"],
            PpRecordScope::Full,
            |fe| {
                let ast = fe.ast;
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, SRC, "int keep_me()");
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, v1],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                        seg(v1, None, Some(cut), SplitSide::Moved),
                        seg(v1, Some(cut), None, SplitSide::Retained),
                    ],
                    ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                let chain = session.split_reopen_chain(cut).unwrap();
                assert_eq!(chain.groups[0].opener_macro, None);
                assert_eq!(chain.groups[0].closer_macro, None);
                assert_eq!(chain.groups[1].opener_macro.as_deref(), Some("VER_BEGIN"));
                assert_eq!(chain.groups[1].closer_macro.as_deref(), Some("VER_END"));
                let rendered = chain.render(ast.symbols());
                assert_eq!(rendered, "VER_END }\nnamespace legacy { VER_BEGIN");

                let edited = splice_cut(
                    &SRC.replacen("namespace legacy", "namespace acme", 1),
                    "int keep_me()",
                    &rendered,
                )
                .replace("legacy::move_me()", "acme::move_me()");

                // Verify BOTH `-DUSE_INLINE` and without `-DUSE_INLINE` on Clang 19 & 22!
                let ed_inline_ir =
                    clang_ir(&sources, compat, "-std=c++20", &["-DUSE_INLINE"], &edited);
                let ed_plain_ir = clang_ir(&sources, compat, "-std=c++20", &[], &edited);
                if !orig_inline_ir.is_empty() {
                    assert_eq!(
                        ir_line_for(&ed_inline_ir, "_ZN6legacy2v17keep_meEv"),
                        ir_line_for(&orig_inline_ir, "_ZN6legacy2v17keep_meEv"),
                    );
                    let _ = ir_line_for(&ed_inline_ir, "_ZN4acme2v17move_meEv");
                }
                if !orig_plain_ir.is_empty() {
                    assert_eq!(
                        ir_line_for(&ed_plain_ir, "_ZN6legacy7keep_meEv"),
                        ir_line_for(&orig_plain_ir, "_ZN6legacy7keep_meEv"),
                    );
                    let _ = ir_line_for(&ed_plain_ir, "_ZN4acme7move_meEv");
                }
            },
        );
    }
}

/// `[cpp.replace]`: impure opener/closer macros (extra decl, extra `;`,
/// `_Pragma`, token paste `##`), asymmetric macro/file opener-closer pairs,
/// and macros `#undef`'d across the cut all fail closed.
#[test]
fn impure_asymmetric_and_redefined_macro_refusals() {
    let impure_cases: &[(&str, &str)] = &[
        (
            "opener-with-extra-decl",
            "#define BAD_OPEN inline namespace v1 { int extra = 0;\n#define BAD_CLOSE }\nnamespace legacy {\nBAD_OPEN\nint move_me();\nint keep_me();\nBAD_CLOSE\n}\n",
        ),
        (
            "closer-with-extra-semi",
            "#define BAD_OPEN inline namespace v1 {\n#define BAD_CLOSE ; }\nnamespace legacy {\nBAD_OPEN\nint move_me();\nint keep_me();\nBAD_CLOSE\n}\n",
        ),
        (
            "opener-with-pragma",
            "#define BAD_OPEN inline namespace v1 { _Pragma(\"GCC visibility push(default)\")\n#define BAD_CLOSE _Pragma(\"GCC visibility pop\") }\nnamespace legacy {\nBAD_OPEN\nint move_me();\nint keep_me();\nBAD_CLOSE\n}\n",
        ),
        (
            "opener-with-token-paste",
            "#define CAT(a, b) a##b\n#define BAD_OPEN inline namespace CAT(v, 1) {\n#define BAD_CLOSE }\nnamespace legacy {\nBAD_OPEN\nint move_me();\nint keep_me();\nBAD_CLOSE\n}\n",
        ),
    ];
    for &(label, src) in impure_cases {
        let s = Sources::new("", src);
        for compat in ["19", "22"] {
            check_with_scope(&s, compat, &["-std=c++20"], PpRecordScope::Full, |fe| {
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, src, "int keep_me();");
                let err = RequalSession::with_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, v1],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                        seg(v1, None, Some(cut), SplitSide::Moved),
                        seg(v1, Some(cut), None, SplitSide::Retained),
                    ],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, R::InsideMacroInvocation, "{label} c{compat}: {err:?}");
            });
        }
    }

    let unsupported_cases: &[(&str, &str)] = &[
        (
            "asymmetric-macro-opener-raw-rbrace",
            "#define VER_BEGIN inline namespace v1 {\nnamespace legacy {\nVER_BEGIN\nint move_me();\nint keep_me();\n}\n}\n",
        ),
        (
            "asymmetric-raw-opener-macro-closer",
            "#define VER_END }\nnamespace legacy {\ninline namespace v1 {\nint move_me();\nint keep_me();\nVER_END\n}\n",
        ),
        (
            "undef-opener-before-cut",
            "#define VER_BEGIN inline namespace v1 {\n#define VER_END }\nnamespace legacy {\nVER_BEGIN\nint move_me();\n#undef VER_BEGIN\nint keep_me();\nVER_END\n}\n",
        ),
        (
            "define-closer-after-cut",
            "#define VER_BEGIN inline namespace v1 {\nnamespace legacy {\nVER_BEGIN\nint move_me();\nint keep_me();\n#define VER_END }\nVER_END\n}\n",
        ),
    ];
    for &(label, src) in unsupported_cases {
        let s = Sources::new("", src);
        for compat in ["19", "22"] {
            check_with_scope(&s, compat, &["-std=c++20"], PpRecordScope::Full, |fe| {
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, src, "int keep_me();");
                let err = RequalSession::with_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, v1],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                        seg(v1, None, Some(cut), SplitSide::Moved),
                        seg(v1, Some(cut), None, SplitSide::Retained),
                    ],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, R::UnsupportedForm, "{label} c{compat}: {err:?}");
            });
        }
    }
}

/// `split_reopen_chains` returns empty on non-split and whole-opening sessions,
/// and returns deduplicated TU-ordered chains matching `split_reopen_chain(loc)`.
#[test]
fn split_reopen_chains_ordering_and_non_split_empty() {
    const SRC: &str = "\
namespace legacy {
inline namespace v1 {
int a();
int b();
int c();
}
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut1 = find_loc(fe, SRC, "int b();");
            let cut2 = find_loc(fe, SRC, "int c();");

            let non_split =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert!(non_split.split_reopen_chains().is_empty());
            assert!(non_split.split_reopen_chain(cut1).is_none());

            let whole = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                acme,
                &[],
            )
            .unwrap();
            assert!(whole.split_reopen_chains().is_empty());

            // Deliberately pass `v1` before `root` to verify TU ordering and deduplication.
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root, v1],
                &[
                    seg(v1, None, Some(cut1), SplitSide::Moved),
                    seg(v1, Some(cut1), Some(cut2), SplitSide::Retained),
                    seg(v1, Some(cut2), None, SplitSide::Moved),
                    seg(root, None, Some(cut1), SplitSide::Moved),
                    seg(root, Some(cut1), Some(cut2), SplitSide::Retained),
                    seg(root, Some(cut2), None, SplitSide::Moved),
                ],
                acme,
                &[],
            )
            .unwrap();
            let chains = split.split_reopen_chains();
            assert_eq!(chains.len(), 2);
            assert_eq!(chains[0].boundary, cut1);
            assert_eq!(chains[0].side, SplitSide::Retained);
            assert_eq!(chains[1].boundary, cut2);
            assert_eq!(chains[1].side, SplitSide::Moved);
            assert_eq!(split.split_reopen_chain(cut1), Some(&chains[0]));
            assert_eq!(split.split_reopen_chain(cut2), Some(&chains[1]));
            assert_eq!(
                chains[0].render(ast.symbols()),
                "} }\nnamespace legacy { inline namespace v1 {"
            );
            assert_eq!(
                chains[1].render(ast.symbols()),
                "} }\nnamespace acme { inline namespace v1 {"
            );
            // Every moved component carries its assigned `NsRef::New`!
            assert!(matches!(chains[1].groups[0].components[0].namespace, NsRef::New(_)));
            assert!(matches!(chains[1].groups[1].components[0].namespace, NsRef::New(_)));
            assert!(matches!(chains[0].groups[0].components[0].namespace, NsRef::Real(_)));
            assert!(matches!(chains[0].groups[1].components[0].namespace, NsRef::Real(_)));
        });
    }
}

/// Paired opener/closer macro exemption at a split cut boundary only applies
/// when every read definition (live and skipped) of both macros is pure
/// `[inline] namespace ... {` / `}+` (or empty) and untainted by `push_macro` /
/// `pop_macro`, `#undef`, prefix files, or `-D`.
#[test]
#[allow(clippy::too_many_lines)]
fn split_cut_paired_macro_exemption_refuses_impure_or_tainted_arms() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "skipped-arm-closes-enclosing-namespace",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#define VER_BEGIN } namespace evil {\n#define VER_END } namespace legacy {\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE"],
        ),
        (
            "skipped-arm-extern-c-block",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#define VER_BEGIN extern \"C\" {\n#define VER_END }\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE"],
        ),
        (
            "skipped-arm-duplicate-definition",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#define VER_BEGIN inline namespace v1 { int dup_def = 0;\n#define VER_END }\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE"],
        ),
        (
            "skipped-arm-impure-closer",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#define VER_BEGIN namespace evil {\n#define VER_END } int after_close = 0;\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE"],
        ),
        (
            "skipped-arm-push-macro-on-opener",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#pragma push_macro(\"VER_BEGIN\")\n#define VER_BEGIN\n#define VER_END\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE"],
        ),
        (
            "cmdline-defined-opener-open",
            "#define VER_END }\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DVER_BEGIN=inline namespace v1 {"],
        ),
        (
            "unmatched-brace-count-with-extra-end-macro",
            "#ifdef ALT\n#define VER_BEGIN inline namespace v1 { inline namespace v2 {\n#define EXTRA_END }\n#else\n#define VER_BEGIN inline namespace v1 {\n#define EXTRA_END\n#endif\n#define VER_END }\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\nEXTRA_END\n}\n",
            &["-std=c++20", "-UALT"],
        ),
        (
            "empty-opener-in-skipped-arm-with-unconditional-closer",
            "#ifdef ALT\n#define VER_BEGIN\n#else\n#define VER_BEGIN inline namespace v1 {\n#endif\n#define VER_END }\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n#ifndef ALT\n}\n#endif\n",
            &["-std=c++20", "-UALT"],
        ),
        (
            "nested-if-separating-opener-and-closer",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#ifdef INNER\n#define VER_END }\n#else\n#define VER_END }\n#endif\n#else\n#define VER_BEGIN\n#define VER_END\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n",
            &["-std=c++20", "-DUSE_INLINE", "-DINNER"],
        ),
        (
            "late-redefinition-after-opener-mention",
            "#ifdef USE_INLINE\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#else\n#define VER_BEGIN\n#define VER_END\n#endif\nnamespace legacy {\nVER_BEGIN\nint move_me() { return 5; }\nint keep_me() { return 6; }\nVER_END\n}\n#ifdef LATER\n#define VER_BEGIN inline namespace v1 {\n#define VER_END }\n#endif\n",
            &["-std=c++20", "-DUSE_INLINE", "-ULATER"],
        ),
    ];

    for &(label, src, flags) in cases {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            check_with_scope(&sources, compat, flags, PpRecordScope::Full, |fe| {
                let ast = fe.ast;
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, src, "int keep_me()");
                let err = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, v1],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                        seg(v1, None, Some(cut), SplitSide::Moved),
                        seg(v1, Some(cut), None, SplitSide::Retained),
                    ],
                    ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, R::UnsupportedForm, "{label} c{compat}: {err:?}");
            });
        }
    }

    // Certifying control: 1-to-1 per-arm pairing with matching brace counts
    // (`2 == 2` under `-DALT`, `1 == 1` under `-UALT`) certifies and compiles
    // cleanly in both configurations with identical retained mangling.
    let paired_multi_brace_ctrl = "\
#ifdef ALT
#define VER_BEGIN inline namespace v1 { inline namespace v2 {
#define VER_END } }
#else
#define VER_BEGIN inline namespace v1 {
#define VER_END }
#endif
namespace legacy {
VER_BEGIN
int move_me() { return 5; }
int keep_me() { return 6; }
VER_END
}
int use_all() { return legacy::move_me() + legacy::keep_me(); }
";
    let ctrl_sources = Sources::new("", paired_multi_brace_ctrl);
    for compat in ["19", "22"] {
        let orig_without_alt_ir =
            clang_ir(&ctrl_sources, compat, "-std=c++20", &["-UALT"], paired_multi_brace_ctrl);
        let orig_with_alt_ir =
            clang_ir(&ctrl_sources, compat, "-std=c++20", &["-DALT"], paired_multi_brace_ctrl);
        check_with_scope(
            &ctrl_sources,
            compat,
            &["-std=c++20", "-UALT"],
            PpRecordScope::Full,
            |fe| {
                let ast = fe.ast;
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, paired_multi_brace_ctrl, "int keep_me()");
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, v1],
                    &[
                        seg(root, None, Some(cut), SplitSide::Moved),
                        seg(root, Some(cut), None, SplitSide::Retained),
                        seg(v1, None, Some(cut), SplitSide::Moved),
                        seg(v1, Some(cut), None, SplitSide::Retained),
                    ],
                    ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                let chain = session.split_reopen_chain(cut).unwrap();
                let rendered = chain.render(ast.symbols());
                assert_eq!(rendered, "VER_END }\nnamespace legacy { VER_BEGIN");
                let edited = splice_cut(
                    &paired_multi_brace_ctrl.replacen("namespace legacy", "namespace acme", 1),
                    "int keep_me()",
                    &rendered,
                )
                .replace("legacy::move_me()", "acme::move_me()");
                let edited_without_alt_ir =
                    clang_ir(&ctrl_sources, compat, "-std=c++20", &["-UALT"], &edited);
                let edited_with_alt_ir =
                    clang_ir(&ctrl_sources, compat, "-std=c++20", &["-DALT"], &edited);
                if !orig_without_alt_ir.is_empty() {
                    assert_eq!(
                        ir_line_for(&edited_without_alt_ir, "_ZN6legacy2v17keep_meEv"),
                        ir_line_for(&orig_without_alt_ir, "_ZN6legacy2v17keep_meEv"),
                    );
                    let _ = ir_line_for(&edited_without_alt_ir, "_ZN4acme2v17move_meEv");
                }
                if !orig_with_alt_ir.is_empty() {
                    assert_eq!(
                        ir_line_for(&edited_with_alt_ir, "_ZN6legacy2v12v27keep_meEv"),
                        ir_line_for(&orig_with_alt_ir, "_ZN6legacy2v12v27keep_meEv"),
                    );
                    let _ = ir_line_for(&edited_with_alt_ir, "_ZN4acme2v12v27move_meEv");
                }
            },
        );
    }
}
