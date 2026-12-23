//! Integration tests and benchmarks for WP-3994: exact-path front-end re-run
//! on edited program `P'`, total 1-to-1 `DeclMap`, and plain
//! namespace-qualified lookup annotated with `P` pre-images.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId};
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator};
use kiln_ast::types::Nns;
use kiln_driver::env::Environment;
use kiln_driver::exact_path::{
    DeclMap, ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MappedNsLookupResult,
    MovedDecl, NsLookupKind, TextReplacement, UnmappedReason, run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

/// A fresh temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln-exact-path-{name}-{}-{n}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|&s| s.to_owned()).collect()
}

fn opts_with_extents() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o
}

fn decl_ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn find_decl_in_ns(ast: &Ast, ns_name: &str, name: &str, kind: DeclKind) -> DeclId {
    let mut found = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != kind || decl_ident(ast, d) != name {
            continue;
        }
        let enc = ast.enclosing_namespace(d);
        if decl_ident(ast, enc) == ns_name {
            found.push(d);
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected unique {kind:?} '{name}' in namespace '{ns_name}', found {found:?}"
    );
    found[0]
}

fn find_ns_openings(ast: &Ast, ns_name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Namespace && decl_ident(ast, d) == ns_name
        })
        .collect()
}

fn owner_chain_names(ast: &Ast, d: DeclId) -> Vec<(DeclKind, String)> {
    let mut out = Vec::new();
    let mut cur = ast.decls.get(d).ctx();
    for _ in 0..64 {
        let Some(c) = cur else { break };
        let k = ast.decls.get(c).kind();
        if k == DeclKind::TranslationUnit {
            break;
        }
        out.push((k, decl_ident(ast, c).to_owned()));
        cur = ast.decls.get(c).ctx();
    }
    out.reverse();
    out
}

/// Computes the exact byte insertion offset for either:
/// - `at_first_opening_start == true`: right after `{` of `dst_openings[0]`
/// - `at_first_opening_start == false`: right before `}` of `dst_openings.last()`
fn paste_offset_for_dst(
    ast: &Ast,
    sm: &kiln_source::SourceManager,
    dst_openings: &[DeclId],
    at_first_opening_start: bool,
) -> u32 {
    if at_first_opening_start {
        let first = dst_openings[0];
        let ext = ast.decl_extents.get(first).expect("first dst opening has extent");
        let body_fr = kiln_ast::decl_extents::DeclExtents::span_file_range(ext.body, sm).unwrap();
        body_fr.start + 1
    } else {
        let last = *dst_openings.last().expect("at least one dst opening");
        let ext = ast.decl_extents.get(last).expect("last dst opening has extent");
        let body_fr = kiln_ast::decl_extents::DeclExtents::span_file_range(ext.body, sm).unwrap();
        body_fr.end - 1
    }
}

/// Builds a single-file move edit removing `decl` from its original §19 range
/// and pasting it at `paste_at` (with `\n` padding), returning both the
/// `ExactPathEdit` and the pasted declaration's exact `[target_start, target_end)`
/// in `P'`.
fn build_move_edit(
    ast: &Ast,
    sm: &kiln_source::SourceManager,
    file_path: &Path,
    decl: DeclId,
    paste_at: u32,
) -> ExactPathEdit {
    let fr = ast.decl_extents.decl_file_range(decl, sm).expect("moved decl has file range");
    let text = fr.text(sm).expect("moved decl text").to_owned();
    let pad_before = "\n";
    let pad_after = "\n";
    let insert_text = format!("{pad_before}{text}{pad_after}");

    // Account for whether the deletion happens before or after `paste_at`.
    let del_len = fr.end - fr.start;
    let paste_base_in_p_prime = if fr.end <= paste_at { paste_at - del_len } else { paste_at };
    let target_start = paste_base_in_p_prime + pad_before.len() as u32;
    let target_end = target_start + text.len() as u32;

    ExactPathEdit {
        file_edits: vec![FileEdit {
            path: file_path.to_path_buf(),
            replacements: vec![
                TextReplacement::delete(fr.start, fr.end),
                TextReplacement::insert(paste_at, insert_text),
            ],
        }],
        moves: vec![MovedDecl {
            decl,
            target_file: file_path.to_path_buf(),
            target_start,
            target_end,
        }],
        paste_floor: None,
    }
}

/// Verifies totality, 1-to-1 bijection, and consistency (kind, name, owner path
/// for kept decls; kind, name, and destination namespace for moved decls).
fn assert_map_consistency(
    old_ast: &Ast,
    new_ast: &Ast,
    decl_map: &DeclMap,
    moved_roots: &[DeclId],
    dst_ns_name: &str,
) {
    decl_map
        .verify_invariants(old_ast, new_ast)
        .expect("DeclMap totality and bijection invariants");

    for (&p_d, &pp_d) in decl_map.forward() {
        let pn = old_ast.decls.get(p_d);
        let ppn = new_ast.decls.get(pp_d);
        assert_eq!(pn.kind(), ppn.kind(), "kind mismatch for mapped {p_d:?} -> {pp_d:?}");
        assert_eq!(
            decl_ident(old_ast, p_d),
            decl_ident(new_ast, pp_d),
            "name mismatch for mapped {p_d:?} -> {pp_d:?}"
        );

        let is_moved_or_descendant = moved_roots.iter().any(|&root| {
            let mut cur = Some(p_d);
            for _ in 0..32 {
                let Some(c) = cur else { break };
                if c == root {
                    return true;
                }
                if let Some(u) = old_ast.shadow_using(c)
                    && u == root
                {
                    return true;
                }
                cur = old_ast.decls.get(c).ctx();
            }
            false
        });

        if is_moved_or_descendant {
            let enc_prime = new_ast.enclosing_namespace(pp_d);
            assert_eq!(
                decl_ident(new_ast, enc_prime),
                dst_ns_name,
                "moved decl {p_d:?} -> {pp_d:?} should live in '{dst_ns_name}'"
            );
        } else {
            assert_eq!(
                owner_chain_names(old_ast, p_d),
                owner_chain_names(new_ast, pp_d),
                "kept decl {p_d:?} -> {pp_d:?} owner path mismatch"
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum MoveCase {
    Function,
    ClassWithImplicits,
    Typedef,
    TypeAlias,
    UsingDecl,
    UsingDirective,
}

#[test]
#[allow(clippy::too_many_lines)]
fn differential_moves_between_namespaces_both_paste_positions() {
    let scratch = Scratch::new("diff-moves");
    let src_code = r"
namespace Helper {
    int shared_val = 42;
    void helper_fn(int) {}
}

namespace Extra {
    int extra_sym = 99;
    int ambig_sym = 1;
}

namespace Other {
    int ambig_sym = 2;
}

namespace Src {
    int kept_src = 10;
    int moved_fn(int a, int b) {
        int local = a + b;
        return local;
    }
    struct MovedClass {
        int field = 0;
        int method() const { return field; }
        static void exercise() {
            MovedClass a;
            MovedClass b(a);
            MovedClass c(static_cast<MovedClass&&>(a));
            b = c;
            c = static_cast<MovedClass&&>(b);
        }
    };
    typedef int MovedTypedef;
    using MovedAlias = double;
    using Helper::shared_val;
    using namespace Extra;
}

namespace Dst {
    int dst_first = 1;
    using namespace Other;
}

namespace Dst {
    int dst_last = 2;
    void overloaded(double) {}
}
";
    let main_path = scratch.write("main.cpp", src_code.as_bytes());
    let main_str = main_path.to_str().unwrap();
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_str]);

    let cases = [
        MoveCase::Function,
        MoveCase::ClassWithImplicits,
        MoveCase::Typedef,
        MoveCase::TypeAlias,
        MoveCase::UsingDecl,
        MoveCase::UsingDirective,
    ];

    // Parse P once, then exercise every move x both paste positions inside P's
    // closure (and check sequential + multi-threaded determinism).
    let report = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let dst_openings = find_ns_openings(p_ast, "Dst");
        assert_eq!(dst_openings.len(), 2, "Dst must have two openings");
        let src_ns = find_ns_openings(p_ast, "Src")[0];
        let dst_ns = dst_openings[0];

        let kept_src = find_decl_in_ns(p_ast, "Src", "kept_src", DeclKind::Var);
        let dst_first = find_decl_in_ns(p_ast, "Dst", "dst_first", DeclKind::Var);
        let dst_last = find_decl_in_ns(p_ast, "Dst", "dst_last", DeclKind::Var);

        for case in cases {
            let (moved_decl, query_name, lookup_kind): (DeclId, &str, NsLookupKind) = match case {
                MoveCase::Function => (
                    find_decl_in_ns(p_ast, "Src", "moved_fn", DeclKind::Function),
                    "moved_fn",
                    NsLookupKind::Ordinary,
                ),
                MoveCase::ClassWithImplicits => (
                    find_decl_in_ns(p_ast, "Src", "MovedClass", DeclKind::CXXRecord),
                    "MovedClass",
                    NsLookupKind::Ordinary,
                ),
                MoveCase::Typedef => (
                    find_decl_in_ns(p_ast, "Src", "MovedTypedef", DeclKind::Typedef),
                    "MovedTypedef",
                    NsLookupKind::Ordinary,
                ),
                MoveCase::TypeAlias => (
                    find_decl_in_ns(p_ast, "Src", "MovedAlias", DeclKind::TypeAlias),
                    "MovedAlias",
                    NsLookupKind::Ordinary,
                ),
                MoveCase::UsingDecl => {
                    let u = p_ast
                        .decls
                        .ids()
                        .find(|&d| {
                            p_ast.decls.get(d).kind() == DeclKind::Using
                                && decl_ident(p_ast, p_ast.enclosing_namespace(d)) == "Src"
                        })
                        .expect("Src using-declaration");
                    (u, "shared_val", NsLookupKind::Ordinary)
                }
                MoveCase::UsingDirective => {
                    let ud = p_ast
                        .decls
                        .ids()
                        .find(|&d| {
                            p_ast.decls.get(d).kind() == DeclKind::UsingDirective
                                && decl_ident(p_ast, p_ast.enclosing_namespace(d)) == "Src"
                        })
                        .expect("Src using-directive");
                    (ud, "extra_sym", NsLookupKind::Ordinary)
                }
            };

            for at_first_opening in [true, false] {
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, at_first_opening);
                let edit = build_move_edit(p_ast, p_sm, &main_path, moved_decl, paste_at);

                let run_once = || {
                    run_exact_path(
                        p_ast,
                        p_sm,
                        &p_cfg,
                        "kiln++",
                        &cl,
                        opts_with_extents(),
                        &edit,
                        |u| {
                        assert_map_consistency(
                            p_ast,
                            u.front_end.ast,
                            u.decl_map,
                            &[moved_decl],
                            "Dst",
                        );

                        // Kept decls still map cleanly.
                        assert!(u.decl_map.get(src_ns).is_some(), "Src ns should map");
                        assert!(u.decl_map.get(dst_ns).is_some(), "Dst ns should map");
                        assert!(u.decl_map.get(kept_src).is_some(), "kept_src should map");
                        assert!(u.decl_map.get(dst_first).is_some(), "dst_first should map");
                        assert!(u.decl_map.get(dst_last).is_some(), "dst_last should map");
                        assert!(
                            u.decl_map.get(moved_decl).is_some(),
                            "moved decl {case:?} (first={at_first_opening}) should map"
                        );

                        // Plain ns-qualified lookup in Src and Dst on P'.
                        let in_src = u
                            .lookup_ns_qualified_from_p(src_ns, query_name, lookup_kind)
                            .expect("Src ns mapped");
                        let in_dst = u
                            .lookup_ns_qualified_from_p(dst_ns, query_name, lookup_kind)
                            .expect("Dst ns mapped");
                        let not_found = u
                            .lookup_ns_qualified_from_p(dst_ns, "does_not_exist_xyz", lookup_kind)
                            .expect("Dst ns mapped");
                        assert!(not_found.is_not_found());

                        // Src no longer finds the moved entity; Dst now finds it!
                        assert!(
                            in_src.is_not_found(),
                            "{case:?} (first={at_first_opening}): Src should not find '{query_name}', got {in_src:?}"
                        );
                        let entry = in_dst.single().unwrap_or_else(|| {
                            panic!(
                                "{case:?} (first={at_first_opening}): expected single hit for '{query_name}' in Dst, got {in_dst:?}"
                            )
                        });

                        match case {
                            MoveCase::Function
                            | MoveCase::ClassWithImplicits
                            | MoveCase::Typedef
                            | MoveCase::TypeAlias => {
                                assert_eq!(
                                    entry.pre_image,
                                    Some(moved_decl),
                                    "{case:?}: pre_image should be moved_decl"
                                );
                                assert_eq!(entry.decl, u.decl_map.get(moved_decl).unwrap());
                            }
                            MoveCase::UsingDecl => {
                                let helper_val = find_decl_in_ns(
                                    p_ast,
                                    "Helper",
                                    "shared_val",
                                    DeclKind::Var,
                                );
                                assert_eq!(entry.pre_image, Some(helper_val));
                                // And the UsingShadow itself mapped through its moved Using owner!
                                let p_shadow = p_ast.using_shadows(moved_decl).next().unwrap();
                                assert_eq!(entry.found_pre_image, Some(p_shadow));
                            }
                            MoveCase::UsingDirective => {
                                let extra_sym = find_decl_in_ns(
                                    p_ast,
                                    "Extra",
                                    "extra_sym",
                                    DeclKind::Var,
                                );
                                assert_eq!(entry.pre_image, Some(extra_sym));

                                // Moving `using namespace Extra;` into `Dst` (which already
                                // has `using namespace Other;`) makes `Dst::ambig_sym`
                                // ambiguous, with both pre-images annotated!
                                let ambig = u
                                    .lookup_ns_qualified_from_p(
                                        dst_ns,
                                        "ambig_sym",
                                        NsLookupKind::Ordinary,
                                    )
                                    .unwrap();
                                assert!(
                                    ambig.is_ambiguous(),
                                    "Dst::ambig_sym should be ambiguous, got {ambig:?}"
                                );
                                let pre_images: Vec<Option<DeclId>> =
                                    ambig.entries().iter().map(|e| e.pre_image).collect();
                                let extra_ambig = find_decl_in_ns(
                                    p_ast,
                                    "Extra",
                                    "ambig_sym",
                                    DeclKind::Var,
                                );
                                let other_ambig = find_decl_in_ns(
                                    p_ast,
                                    "Other",
                                    "ambig_sym",
                                    DeclKind::Var,
                                );
                                assert!(pre_images.contains(&Some(extra_ambig)));
                                assert!(pre_images.contains(&Some(other_ambig)));
                            }
                        }

                        // For ClassWithImplicits, check nested field + methods +
                        // all 6 implicit special members mapped cleanly too!
                        if matches!(case, MoveCase::ClassWithImplicits) {
                            let mut implicit_mapped = 0usize;
                            for m in p_ast.members(moved_decl) {
                                let mn = p_ast.decls.get(m);
                                if mn.has(DeclFlags::IMPLICIT) {
                                    assert!(
                                        u.decl_map.get(m).is_some(),
                                        "implicit special member {m:?} ({:?}) of moved class should map, unmapped={:?}",
                                        mn.kind(),
                                        u.decl_map.unmapped_reason(m)
                                    );
                                    implicit_mapped += 1;
                                } else {
                                    assert!(
                                        u.decl_map.get(m).is_some(),
                                        "written member {m:?} of moved class should map"
                                    );
                                }
                            }
                            assert!(
                                implicit_mapped >= 6,
                                "all 6 implicit special members (default/copy/move ctor, copy/move assign, dtor) should map on moved class (got {implicit_mapped})"
                            );
                        }

                        (in_src, in_dst)
                    })
                    .unwrap()
                };

                // Sequential determinism: run twice in a row.
                let r1 = run_once();
                let r2 = run_once();
                let m1 = r1.decl_map.as_ref().unwrap().to_canonical_string();
                let m2 = r2.decl_map.as_ref().unwrap().to_canonical_string();
                assert_eq!(m1, m2, "sequential DeclMap mismatch for {case:?}");
                assert_eq!(r1.report.value, r2.report.value, "sequential lookup mismatch");
            }
        }
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

// ---------------------------------------------------------------------------
// 2. Unedited headers: all header declarations map by identity
// ---------------------------------------------------------------------------

#[test]
fn unedited_headers_map_by_identity() {
    let scratch = Scratch::new("unedited-hdr");
    let hdr_code = r"
#pragma once
namespace Lib {
    struct Point {
        int x;
        int y;
    };
    inline int add(Point p) { return p.x + p.y; }
    typedef int Coord;
}
";
    let hdr_path = scratch.write("inc/lib.h", hdr_code.as_bytes());
    let main_code = r#"
#include "lib.h"
namespace App {
    int before = 1;
    int target = 2;
    int after = 3;
}
"#;
    let main_path = scratch.write("main.cpp", main_code.as_bytes());
    let inc_dir = scratch.0.join("inc");
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        "-I",
        inc_dir.to_str().unwrap(),
        main_path.to_str().unwrap(),
    ]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let target = find_decl_in_ns(fe_p.ast, "App", "target", DeclKind::Var);
        let fr = fe_p.ast.decl_extents.decl_file_range(target, fe_p.sm).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::new(fr.start, fr.end, "int target = 999;")],
            }],
            moves: vec![],
            paste_floor: None,
        };

        let out = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(fe_p.ast, u.front_end.ast).unwrap();
                let mut hdr_checked = 0usize;
                for d in fe_p.ast.decls.ids() {
                    let Ok(orig_fr) = fe_p.ast.decl_extents.decl_file_range(d, fe_p.sm) else {
                        continue;
                    };
                    if fe_p.sm.disk_path(orig_fr.file).as_deref() == Some(hdr_path.as_path()) {
                        let mapped_d = u.decl_map.get(d).unwrap_or_else(|| {
                            panic!(
                                "unedited header decl {d:?} ('{}') should map, unmapped={:?}",
                                decl_ident(fe_p.ast, d),
                                u.decl_map.unmapped_reason(d)
                            )
                        });
                        let new_fr = u
                            .front_end
                            .ast
                            .decl_extents
                            .decl_file_range(mapped_d, u.front_end.sm)
                            .unwrap();
                        assert_eq!(orig_fr.start, new_fr.start);
                        assert_eq!(orig_fr.end, new_fr.end);
                        assert_eq!(
                            fe_p.ast.decls.get(d).kind(),
                            u.front_end.ast.decls.get(mapped_d).kind()
                        );
                        assert_eq!(decl_ident(fe_p.ast, d), decl_ident(u.front_end.ast, mapped_d));
                        hdr_checked += 1;
                    }
                }
                assert!(hdr_checked >= 6, "expected >= 6 header decls checked, got {hdr_checked}");
                // And `target` in main.cpp was modified -> ExtentChangedByEdit.
                assert_eq!(
                    u.decl_map.unmapped_reason(target),
                    Some(UnmappedReason::ExtentChangedByEdit)
                );
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

/// The value of a variable no constant expression reads is not part of its
/// identity: sema evaluates every variable of static storage at its
/// declaration (spec/ast.md §25.1, WP-5584), and one whose value an edit
/// changes still maps. A `const` integral one does not.
#[test]
fn changed_value_of_a_non_const_variable_maps() {
    let scratch = Scratch::new("changed-value");
    let main_path = scratch.write(
        "main.cpp",
        b"namespace App {\nconstexpr int k() { return 1; }\nint plain = k();\n\
          const double real = k();\nconst int fixed = k();\n}\n",
    );
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let cfg = ExactPathConfig::from_front_end(fe_p);
        let var = |n: &str| find_decl_in_ns(fe_p.ast, "App", n, DeclKind::Var);
        let k = find_decl_in_ns(fe_p.ast, "App", "k", DeclKind::Function);
        let fr = fe_p.ast.decl_extents.decl_file_range(k, fe_p.sm).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::new(
                    fr.start,
                    fr.end,
                    "constexpr int k() { return 2; }",
                )],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let out = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                for (name, maps) in [("plain", true), ("real", true), ("fixed", false)] {
                    let d = var(name);
                    assert_eq!(
                        u.decl_map.get(d).is_some(),
                        maps,
                        "{name}: {:?}",
                        u.decl_map.unmapped_reason(d)
                    );
                }
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 3. Macro-made declarations -> UnmappedReason::MacroExpansion
// ---------------------------------------------------------------------------

#[test]
fn macro_made_declarations_are_unmapped_macro_expansion() {
    let scratch = Scratch::new("macro-decls");
    let code = r"
#define CONST_VAL 7
#define MAKE_VAR(name) int name = 1;
#define MAKE_FN(name) int name() { return 2; }
#define MK_IDENT(x) gen_##x

namespace N {
    int normal_with_macro_init = CONST_VAL;
    MAKE_VAR(from_obj_macro)
    MAKE_FN(fn_from_macro)
    int MK_IDENT(named) = 3;
    int kept_after = 4;
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let normal = find_decl_in_ns(fe_p.ast, "N", "normal_with_macro_init", DeclKind::Var);
        let from_var = find_decl_in_ns(fe_p.ast, "N", "from_obj_macro", DeclKind::Var);
        let from_fn = find_decl_in_ns(fe_p.ast, "N", "fn_from_macro", DeclKind::Function);
        let gen_named = find_decl_in_ns(fe_p.ast, "N", "gen_named", DeclKind::Var);
        let kept_after = find_decl_in_ns(fe_p.ast, "N", "kept_after", DeclKind::Var);

        let edit = ExactPathEdit::default();
        let out = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(fe_p.ast, u.front_end.ast).unwrap();
                assert!(
                    u.decl_map.get(normal).is_some(),
                    "normal decl with macro initializer should still map"
                );
                assert!(u.decl_map.get(kept_after).is_some());
                assert_eq!(
                    u.decl_map.unmapped_reason(from_var),
                    Some(UnmappedReason::MacroExpansion)
                );
                assert_eq!(
                    u.decl_map.unmapped_reason(from_fn),
                    Some(UnmappedReason::MacroExpansion)
                );
                assert_eq!(
                    u.decl_map.unmapped_reason(gen_named),
                    Some(UnmappedReason::MacroExpansion)
                );
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 4. Implicit / synthesized members (kept class + edited class)
// ---------------------------------------------------------------------------

#[test]
fn implicit_special_members_map_through_owner_or_report_synthesized() {
    let scratch = Scratch::new("implicits");
    let code = r"
namespace N {
    struct Kept {
        int v = 0;
    };
    struct Edited {
        int v = 0;
    };
    void use() {
        Kept a;
        Kept b(a);
        Kept c(static_cast<Kept&&>(a));
        b = c;
        c = static_cast<Kept&&>(b);

        Edited x;
        Edited y(x);
        x = y;
    }
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let kept_cls = find_decl_in_ns(fe_p.ast, "N", "Kept", DeclKind::CXXRecord);
        let edited_cls = find_decl_in_ns(fe_p.ast, "N", "Edited", DeclKind::CXXRecord);
        let edited_fr = fe_p.ast.decl_extents.decl_file_range(edited_cls, fe_p.sm).unwrap();

        // Modify `Edited`'s body so `Edited` itself is ExtentChangedByEdit and
        // its implicit members cannot map through a mapped owner -> Synthesized.
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::new(
                    edited_fr.start,
                    edited_fr.end,
                    "struct Edited { int v = 1; int w = 2; };",
                )],
            }],
            moves: vec![],
            paste_floor: None,
        };

        let out = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(fe_p.ast, u.front_end.ast).unwrap();

                let kept_prime = u.decl_map.get(kept_cls).expect("Kept class should map");
                let mut ctor_count = 0usize;
                let mut assign_count = 0usize;
                let mut dtor_count = 0usize;
                for m in fe_p.ast.members(kept_cls) {
                    let n = fe_p.ast.decls.get(m);
                    if !n.has(DeclFlags::IMPLICIT) {
                        continue;
                    }
                    let m_prime = u.decl_map.get(m).unwrap_or_else(|| {
                        panic!("Kept implicit member {m:?} ({:?}) should map", n.kind())
                    });
                    assert_eq!(u.front_end.ast.decls.get(m_prime).ctx(), Some(kept_prime));
                    match n.kind() {
                        DeclKind::CXXConstructor => ctor_count += 1,
                        DeclKind::CXXMethod
                            if n.name() == DeclName::operator(OverloadedOperator::Equal) =>
                        {
                            assign_count += 1;
                        }
                        DeclKind::CXXDestructor => dtor_count += 1,
                        _ => {}
                    }
                }
                assert_eq!(ctor_count, 3, "default/copy/move ctors mapped (saw {ctor_count})");
                assert_eq!(assign_count, 2, "copy/move assign mapped (saw {assign_count})");
                assert_eq!(dtor_count, 1, "implicit dtor mapped");

                assert_eq!(
                    u.decl_map.unmapped_reason(edited_cls),
                    Some(UnmappedReason::ExtentChangedByEdit)
                );
                let mut edited_implicits = 0usize;
                for m in fe_p.ast.members(edited_cls) {
                    if fe_p.ast.decls.get(m).has(DeclFlags::IMPLICIT) {
                        assert_eq!(
                            u.decl_map.unmapped_reason(m),
                            Some(UnmappedReason::Synthesized)
                        );
                        edited_implicits += 1;
                    }
                }
                assert!(edited_implicits >= 2);
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 5. Edited-file edge cases & structured error validation
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn edited_file_edge_cases_and_validation_errors() {
    let scratch = Scratch::new("edge-cases");
    let code = r"
namespace E {
    int before_edit = 1;
    int modified_decl = 2;
    int deleted_decl = 3;
    int after_edit = 4;
    int orphan_move = 5;
    int compete_a = 6;
    int compete_b = 7;
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    // 5a. DeclExtentsDisabled refusal when P was parsed without decl_extents.
    run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe_no_ext| {
        let p_cfg = ExactPathConfig::from_front_end(fe_no_ext);
        let err = run_exact_path(
            fe_no_ext.ast,
            fe_no_ext.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err, ExactPathError::DeclExtentsDisabled), "{err:?}");
    })
    .unwrap();

    // 5b. Edited-file shifting, ExtentChangedByEdit, DeletedByEdit,
    //     NoCounterpart, Ambiguous (competing moves), and validation errors.
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let before = find_decl_in_ns(p_ast, "E", "before_edit", DeclKind::Var);
        let modified = find_decl_in_ns(p_ast, "E", "modified_decl", DeclKind::Var);
        let deleted = find_decl_in_ns(p_ast, "E", "deleted_decl", DeclKind::Var);
        let after = find_decl_in_ns(p_ast, "E", "after_edit", DeclKind::Var);
        let orphan = find_decl_in_ns(p_ast, "E", "orphan_move", DeclKind::Var);
        let compete_a = find_decl_in_ns(p_ast, "E", "compete_a", DeclKind::Var);
        let compete_b = find_decl_in_ns(p_ast, "E", "compete_b", DeclKind::Var);

        let mod_fr = p_ast.decl_extents.decl_file_range(modified, p_sm).unwrap();
        let del_fr = p_ast.decl_extents.decl_file_range(deleted, p_sm).unwrap();
        let after_fr = p_ast.decl_extents.decl_file_range(after, p_sm).unwrap();

        // Validation errors (no panics!).
        let oob = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_path.clone(),
                    replacements: vec![TextReplacement::new(0, 999_999, "")],
                }],
                moves: vec![],
                paste_floor: None,
            },
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(oob, ExactPathError::OutOfBoundsReplacement { .. }));

        let overlap = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_path.clone(),
                    replacements: vec![
                        TextReplacement::new(1, 5, "a"),
                        TextReplacement::new(4, 8, "b"),
                    ],
                }],
                moves: vec![],
                paste_floor: None,
            },
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(overlap, ExactPathError::OverlappingReplacements { .. }));

        let dup_file = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ExactPathEdit {
                file_edits: vec![
                    FileEdit { path: main_path.clone(), replacements: vec![] },
                    FileEdit { path: main_path.clone(), replacements: vec![] },
                ],
                moves: vec![],
                paste_floor: None,
            },
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(dup_file, ExactPathError::DuplicateFileEdit { .. }));

        let bad_move = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ExactPathEdit {
                file_edits: vec![],
                moves: vec![MovedDecl {
                    decl: DeclId::new(999_999),
                    target_file: main_path.clone(),
                    target_start: 0,
                    target_end: 1,
                }],
                paste_floor: None,
            },
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(bad_move, ExactPathError::InvalidMove { .. }));

        // Real edited run:
        // - `modified_decl` changed in-place (length grows) -> ExtentChangedByEdit
        // - `deleted_decl` deleted -> DeletedByEdit
        // - `after_edit` shifts accurately -> Mapped
        // - `orphan_move` removed and replaced with a different DeclKind at the
        //   pasted range -> valid move edit, NoCounterpart in DeclMap!
        let orphan_fr = p_ast.decl_extents.decl_file_range(orphan, p_sm).unwrap();
        let new_mod_text = "int modified_decl = 200000;";
        let orphan_paste = "struct orphan_move {};";
        let delta_mod = new_mod_text.len() as i64 - i64::from(mod_fr.end - mod_fr.start);
        let delta_del = -(i64::from(del_fr.end) - i64::from(del_fr.start));
        let expected_after_start = (i64::from(after_fr.start) + delta_mod + delta_del) as u32;
        let expected_after_end = (i64::from(after_fr.end) + delta_mod + delta_del) as u32;
        let orphan_target_start = (i64::from(orphan_fr.start) + delta_mod + delta_del) as u32;
        let orphan_target_end = orphan_target_start + orphan_paste.len() as u32;

        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![
                    TextReplacement::new(mod_fr.start, mod_fr.end, new_mod_text),
                    TextReplacement::delete(del_fr.start, del_fr.end),
                    TextReplacement::new(orphan_fr.start, orphan_fr.end, orphan_paste),
                ],
            }],
            moves: vec![MovedDecl {
                decl: orphan,
                target_file: main_path.clone(),
                target_start: orphan_target_start,
                target_end: orphan_target_end,
            }],
            paste_floor: None,
        };

        let out =
            run_exact_path(p_ast, p_sm, &p_cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                assert!(u.decl_map.get(before).is_some());
                assert_eq!(
                    u.decl_map.unmapped_reason(modified),
                    Some(UnmappedReason::ExtentChangedByEdit)
                );
                assert_eq!(
                    u.decl_map.unmapped_reason(deleted),
                    Some(UnmappedReason::DeletedByEdit)
                );
                let after_prime = u.decl_map.get(after).expect("after_edit should shift and map");
                let after_prime_fr = u
                    .front_end
                    .ast
                    .decl_extents
                    .decl_file_range(after_prime, u.front_end.sm)
                    .unwrap();
                assert_eq!(
                    (after_prime_fr.start, after_prime_fr.end),
                    (expected_after_start, expected_after_end)
                );
                assert_eq!(u.decl_map.unmapped_reason(orphan), Some(UnmappedReason::NoCounterpart));
                assert!(u.decl_map.get(compete_a).is_some());
                assert!(u.decl_map.get(compete_b).is_some());
            })
            .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // 5c. Ambiguity test: two `P` decls with the same kind, name, and signature
    //     are both deleted and both claim the SAME pasted range in `P'` -> BOTH
    //     unmapped as `Ambiguous` (1-to-1 invariant preserved, never guessed!).
    let ambig_code =
        "namespace A { void dup(int) {} }\nnamespace B { void dup(int) {} }\nnamespace C {}\n";
    let ambig_path = scratch.write("ambig.cpp", ambig_code.as_bytes());
    let ambig_cl = argv(&["-fsyntax-only", "-std=c++20", ambig_path.to_str().unwrap()]);
    run_front_end("kiln++", &ambig_cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let a_dup = find_decl_in_ns(fe_p.ast, "A", "dup", DeclKind::Function);
        let b_dup = find_decl_in_ns(fe_p.ast, "B", "dup", DeclKind::Function);
        let a_fr = fe_p.ast.decl_extents.decl_file_range(a_dup, fe_p.sm).unwrap();
        let b_fr = fe_p.ast.decl_extents.decl_file_range(b_dup, fe_p.sm).unwrap();
        let c_openings = find_ns_openings(fe_p.ast, "C");
        let paste_at = paste_offset_for_dst(fe_p.ast, fe_p.sm, &c_openings, true);
        let pasted = "void dup(int) {}";
        let insert_text = format!(" {pasted} ");
        let del_total = (a_fr.end - a_fr.start) + (b_fr.end - b_fr.start);
        let target_start = paste_at - del_total + 1;
        let target_end = target_start + pasted.len() as u32;

        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: ambig_path.clone(),
                replacements: vec![
                    TextReplacement::delete(a_fr.start, a_fr.end),
                    TextReplacement::delete(b_fr.start, b_fr.end),
                    TextReplacement::insert(paste_at, insert_text),
                ],
            }],
            moves: vec![
                MovedDecl {
                    decl: a_dup,
                    target_file: ambig_path.clone(),
                    target_start,
                    target_end,
                },
                MovedDecl {
                    decl: b_dup,
                    target_file: ambig_path.clone(),
                    target_start,
                    target_end,
                },
            ],
            paste_floor: None,
        };
        let out = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &ambig_cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(fe_p.ast, u.front_end.ast).unwrap();
                assert_eq!(u.decl_map.unmapped_reason(a_dup), Some(UnmappedReason::Ambiguous));
                assert_eq!(u.decl_map.unmapped_reason(b_dup), Some(UnmappedReason::Ambiguous));
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0);
    })
    .unwrap();
}

// ---------------------------------------------------------------------------
// 6. PCH refusal: -include-pch, -Xclang -include-pch, and probed PCH
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn pch_flags_are_refused_with_structured_error() {
    let scratch = Scratch::new("pch-refusal");
    let hdr = scratch.write("pre.h", b"int pre_val = 1;\n");
    let _fake_pch = scratch.write("pre.h.pch", b"not-even-read");
    let main_path = scratch.write("main.cpp", b"int main_val = 2;\n");
    let main_str = main_path.to_str().unwrap();
    let hdr_str = hdr.to_str().unwrap();
    let pch_str = scratch.0.join("pre.h.pch").to_str().unwrap().to_owned();

    let base_cl = argv(&["-fsyntax-only", "-std=c++20", main_str]);
    run_front_end("kiln++", &base_cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        // Explicit -include-pch
        let cl1 = argv(&["-fsyntax-only", "-std=c++20", "-include-pch", &pch_str, main_str]);
        let err1 = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl1,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err1, ExactPathError::PchRefused { ref flag } if flag == "-include-pch"), "{err1:?}");

        // -Xclang -include-pch
        let cl2 = argv(&[
            "-fsyntax-only",
            "-std=c++20",
            "-Xclang",
            "-include-pch",
            "-Xclang",
            &pch_str,
            main_str,
        ]);
        let err2 = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl2,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(
            matches!(err2, ExactPathError::PchRefused { ref flag } if flag == "-Xclang -include-pch"),
            "{err2:?}"
        );

        // Probed -include pre.h with pre.h.pch beside it (pch_probe = true)
        let cl3 = argv(&["-fsyntax-only", "-std=c++20", "-include", hdr_str, main_str]);
        let err3 = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl3,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err3, ExactPathError::PchRefused { .. }), "{err3:?}");

        // With pch_probe = false, passing -include pre.h against a P parsed
        // WITHOUT -include pre.h is caught as ConfigMismatch.
        let mut no_probe = opts_with_extents();
        no_probe.pch_probe = false;
        let mismatch = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl3,
            no_probe.clone(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(mismatch, ExactPathError::ConfigMismatch { .. }), "{mismatch:?}");

        // When P itself was also parsed with -include pre.h and pch_probe = false,
        // exact-path re-run matches configuration and succeeds!
        run_front_end("kiln++", &cl3, no_probe.clone(), |fe_with_inc| {
            let inc_cfg = ExactPathConfig::from_front_end(fe_with_inc);
            let ok = run_exact_path(
                fe_with_inc.ast,
                fe_with_inc.sm,
                &inc_cfg,
                "kiln++",
                &cl3,
                no_probe,
                &ExactPathEdit::default(),
                |u| {
                    u.front_end
                        .ast
                        .lookup_ns_qualified_name(
                            u.front_end.ast.tu,
                            "pre_val",
                            NsLookupKind::Ordinary,
                        )
                        .is_found()
                },
            )
            .unwrap();
            assert_eq!(ok.report.errors, 0, "{:?}", ok.report.first_error);
            assert_eq!(ok.report.value, Some(true));
        })
        .unwrap();
    })
    .unwrap();
}

// ---------------------------------------------------------------------------
// 7. Parallel-safety, cross-thread determinism, and memory reclamation
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn parallel_workers_are_deterministic_and_isolated() {
    let scratch = Scratch::new("parallel");
    let code = r"
namespace Src {
    int f1(int x) { return x + 1; }
    int f2(int x) { return x + 2; }
    int f3(int x) { return x + 3; }
    int f4(int x) { return x + 4; }
}
namespace Dst {
    int base = 0;
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let dst_openings = find_ns_openings(p_ast, "Dst");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, false);
        let dst_ns = dst_openings[0];

        let fn_names = ["f1", "f2", "f3", "f4"];
        let edits: Vec<(DeclId, &str, ExactPathEdit)> = fn_names
            .iter()
            .map(|&name| {
                let d = find_decl_in_ns(p_ast, "Src", name, DeclKind::Function);
                let e = build_move_edit(p_ast, p_sm, &main_path, d, paste_at);
                (d, name, e)
            })
            .collect();

        // Run baseline sequentially.
        let baseline: Vec<(String, MappedNsLookupResult)> = edits
            .iter()
            .map(|&(d, name, ref edit)| {
                let out = run_exact_path(
                    p_ast,
                    p_sm,
                    &p_cfg,
                    "kiln++",
                    &cl,
                    opts_with_extents(),
                    edit,
                    |u| {
                        u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                        let res = u
                            .lookup_ns_qualified_from_p(dst_ns, name, NsLookupKind::Ordinary)
                            .unwrap();
                        assert_eq!(res.single().unwrap().pre_image, Some(d));
                        res
                    },
                )
                .unwrap();
                (out.decl_map.unwrap().to_canonical_string(), out.report.value.unwrap())
            })
            .collect();

        // Run 8 concurrent worker threads (2 workers per edit), each sharing
        // `&p_ast`, `&p_sm`, and `&p_cfg` read-only with zero global mutable state.
        let p_cfg_ref = &p_cfg;
        let parallel_results: Vec<(usize, String, MappedNsLookupResult)> =
            std::thread::scope(|s| {
                let mut handles = Vec::new();
                for worker in 0..8usize {
                    let idx = worker % edits.len();
                    let (d, name, ref edit) = edits[idx];
                    let cl_ref = &cl;
                    handles.push(s.spawn(move || {
                        let out = run_exact_path(
                            p_ast,
                            p_sm,
                            p_cfg_ref,
                            "kiln++",
                            cl_ref,
                            opts_with_extents(),
                            edit,
                            |u| {
                                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                                let res = u
                                    .lookup_ns_qualified_from_p(
                                        dst_ns,
                                        name,
                                        NsLookupKind::Ordinary,
                                    )
                                    .unwrap();
                                assert_eq!(res.single().unwrap().pre_image, Some(d));
                                res
                            },
                        )
                        .unwrap();
                        (
                            idx,
                            out.decl_map.unwrap().to_canonical_string(),
                            out.report.value.unwrap(),
                        )
                    }));
                }
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });

        for (idx, map_str, lookup) in parallel_results {
            assert_eq!(map_str, baseline[idx].0, "parallel DeclMap diverged for edit {idx}");
            assert_eq!(lookup, baseline[idx].1, "parallel lookup diverged for edit {idx}");
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 7b. Overload set merge, inline namespaces, namespace aliases, & cross-file move
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn overload_set_inline_ns_alias_and_cross_file_move() {
    let scratch = Scratch::new("cross-file-overload");
    let a_h = scratch.write(
        "a.h",
        br"#pragma once
namespace Src {
    inline namespace V1 {
        int inline_kept = 7;
    }
    void overloaded(int) {}
}
",
    );
    let b_h = scratch.write(
        "b.h",
        br"#pragma once
namespace Dst {
    void overloaded(double) {}
}
namespace DstAlias = Dst;
",
    );
    let main_cpp = scratch.write(
        "main.cpp",
        br#"#include "a.h"
#include "b.h"
int main_var = 0;
"#,
    );
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        "-I",
        scratch.0.to_str().unwrap(),
        main_cpp.to_str().unwrap(),
    ]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let src_ovl = find_decl_in_ns(p_ast, "Src", "overloaded", DeclKind::Function);
        let dst_ovl = find_decl_in_ns(p_ast, "Dst", "overloaded", DeclKind::Function);
        let inline_kept = find_decl_in_ns(p_ast, "V1", "inline_kept", DeclKind::Var);
        let src_ns = find_ns_openings(p_ast, "Src")[0];
        let dst_openings = find_ns_openings(p_ast, "Dst");
        let dst_alias = p_ast
            .decls
            .ids()
            .find(|&d| {
                p_ast.decls.get(d).kind() == DeclKind::NamespaceAlias
                    && decl_ident(p_ast, d) == "DstAlias"
            })
            .expect("DstAlias");

        let src_fr = p_ast.decl_extents.decl_file_range(src_ovl, p_sm).unwrap();
        let moved_text = src_fr.text(p_sm).unwrap().to_owned();
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, false);
        let pad_before = "\n";
        let insert_text = format!("{pad_before}{moved_text}\n");
        let target_start = paste_at + pad_before.len() as u32;
        let target_end = target_start + moved_text.len() as u32;

        let edit = ExactPathEdit {
            file_edits: vec![
                FileEdit {
                    path: a_h.clone(),
                    replacements: vec![TextReplacement::delete(src_fr.start, src_fr.end)],
                },
                FileEdit {
                    path: b_h.clone(),
                    replacements: vec![TextReplacement::insert(paste_at, insert_text)],
                },
            ],
            moves: vec![MovedDecl {
                decl: src_ovl,
                target_file: b_h.clone(),
                target_start,
                target_end,
            }],
            paste_floor: None,
        };

        let out =
            run_exact_path(p_ast, p_sm, &p_cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();

                // Inline namespace member is found via enclosing Src in P'.
                let inl = u
                    .lookup_ns_qualified_from_p(src_ns, "inline_kept", NsLookupKind::Ordinary)
                    .unwrap();
                assert_eq!(inl.single().unwrap().pre_image, Some(inline_kept));

                // Looking up `overloaded` through `DstAlias` returns Found (overload set of 2)
                // with BOTH pre-images (`dst_ovl` and `src_ovl`)!
                let dst_alias_prime = u.decl_map.get(dst_alias).expect("DstAlias mapped");
                let ovl = u.lookup_ns_qualified_name(
                    dst_alias_prime,
                    "overloaded",
                    NsLookupKind::Ordinary,
                );
                assert!(ovl.is_found(), "expected Found overload set, got {ovl:?}");
                assert_eq!(ovl.entries().len(), 2);
                let pre: Vec<Option<DeclId>> = ovl.entries().iter().map(|e| e.pre_image).collect();
                assert!(pre.contains(&Some(dst_ovl)));
                assert!(pre.contains(&Some(src_ovl)));

                // And main.cpp was unedited -> main_var mapped by identity!
                let main_var = find_decl_in_ns(p_ast, "", "main_var", DeclKind::Var);
                assert!(u.decl_map.get(main_var).is_some());
            })
            .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 9. Sema-vs-helper differential test & the 3 ambiguity repros
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn sema_vs_helper_differential_and_three_ambiguity_repros() {
    let scratch = Scratch::new("sema-diff");
    let code = r"
// Repro 1: equivalent typedefs via two using-directives -> Found (NOT Ambiguous)
namespace Y1 { typedef int ty; }
namespace Y2 { typedef int ty; }
namespace Y { using namespace Y1; using namespace Y2; }

// Repro 2: struct and typedef to same struct via two using-directives -> Found
namespace Z { struct S {}; }
namespace Z2 { typedef Z::S S; }
namespace ZZ { using namespace Z; using namespace Z2; }

// Repro 3: namespace and namespace-alias to same namespace -> P::NZ::x Found!
namespace P1 { namespace NZ { int x = 7; } }
namespace P2 { namespace NZ = P1::NZ; }
namespace P { using namespace P1; using namespace P2; }

// Rich lookup features: overloads, templates, inline ns, aliases, shadows,
// diamond using-directives, hidden friends, and tag hiding.
namespace Base {
    int shared_var = 10;
    void ovl(int) {}
    void ovl(double) {}
    template <class T> T id_fn(T v) { return v; }
    enum Color { Red = 1 };
    enum class Mode { Fast = 2 };
    using AliasInt = int;
}
namespace MidA { using namespace Base; }
namespace MidB { using namespace Base; }
namespace Diamond { using namespace MidA; using namespace MidB; }

namespace Inl {
    inline namespace V1 {
        int inl_val = 42;
        void inl_fn(int) {}
    }
    using Base::shared_var;
    using Base::ovl;
}
namespace InlAlias = Inl;
namespace InlAlias2 = InlAlias;

namespace Friends {
    struct Tag {
        friend void hidden_friend(Tag) {}
    };
    int visible_var = 3;
}

namespace Hiding {
    struct Thing { int m; };
    int Thing = 5;
}

int driver() {
    Y::ty a = 1;
    ZZ::S b;
    (void)b;
    int c = P::NZ::x;
    int d = Diamond::shared_var;
    Diamond::ovl(1);
    Diamond::ovl(1.5);
    int e = Diamond::id_fn<int>(9);
    int f = Base::Red;
    Inl::ovl(2);
    Inl::ovl(2.5);
    int g = Inl::inl_val + Inl::shared_var + InlAlias2::inl_val;
    InlAlias::inl_fn(g);
    int h = Friends::visible_var;
    Friends::Tag ft;
    hidden_friend(ft);
    int k = Hiding::Thing;
    struct Hiding::Thing ht { k };
    return a + c + d + e + f + g + h + ht.m;
}
";
    let main_path = scratch.write("diff.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let ast = fe.ast;

        // A. Explicitly check ALL THREE repros!
        let y_ty_ord = ast.lookup_ns_path(&["Y"], "ty", NsLookupKind::Ordinary);
        assert!(y_ty_ord.is_found(), "Y::ty (Ordinary) must be Found, got {y_ty_ord:?}");
        let y_ty_type = ast.lookup_ns_path(&["Y"], "ty", NsLookupKind::Type);
        assert!(y_ty_type.is_found(), "Y::ty (Type) must be Found, got {y_ty_type:?}");

        let zz_s_ord = ast.lookup_ns_path(&["ZZ"], "S", NsLookupKind::Ordinary);
        assert!(zz_s_ord.is_found(), "ZZ::S (Ordinary) must be Found, got {zz_s_ord:?}");
        let zz_s_type = ast.lookup_ns_path(&["ZZ"], "S", NsLookupKind::Type);
        assert!(zz_s_type.is_found(), "ZZ::S (Type) must be Found, got {zz_s_type:?}");
        let zz_s_nested = ast.lookup_ns_path(&["ZZ"], "S", NsLookupKind::Nested);
        assert!(zz_s_nested.is_found(), "ZZ::S (Nested) must be Found, got {zz_s_nested:?}");
        let zz_s_tag = ast.lookup_ns_path(&["ZZ"], "S", NsLookupKind::Tag);
        assert!(zz_s_tag.is_found(), "ZZ::S (Tag) must be Found, got {zz_s_tag:?}");

        let p_nz = ast.lookup_ns_path(&["P"], "NZ", NsLookupKind::Namespace);
        assert!(p_nz.is_found(), "P::NZ (Namespace) must be Found, got {p_nz:?}");
        let p_nz_x = ast.lookup_ns_path(&["P", "NZ"], "x", NsLookupKind::Ordinary);
        let expected_nz_x = find_decl_in_ns(ast, "NZ", "x", DeclKind::Var);
        assert_eq!(
            p_nz_x.single().map(|d| ast.first(d)),
            Some(ast.first(expected_nz_x)),
            "P::NZ::x must resolve uniquely to P1::NZ::x, got {p_nz_x:?}"
        );

        // B. Hidden friend is ADL-only -> NOT found by qualified lookup!
        let hf = ast.lookup_ns_path(&["Friends"], "hidden_friend", NsLookupKind::Ordinary);
        assert!(hf.is_not_found(), "ADL-only hidden friend must be NotFound, got {hf:?}");

        // C. [basic.scope.hiding]/2: Hiding::Thing Ordinary -> Var, Tag -> CXXRecord, All -> both!
        let hiding_var = find_decl_in_ns(ast, "Hiding", "Thing", DeclKind::Var);
        let hiding_tag = find_decl_in_ns(ast, "Hiding", "Thing", DeclKind::CXXRecord);
        assert_eq!(
            ast.lookup_ns_path(&["Hiding"], "Thing", NsLookupKind::Ordinary).single(),
            Some(hiding_var)
        );
        assert_eq!(
            ast.lookup_ns_path(&["Hiding"], "Thing", NsLookupKind::Tag).single(),
            Some(hiding_tag)
        );
        let hiding_all = ast.lookup_ns_path(&["Hiding"], "Thing", NsLookupKind::All);
        assert!(hiding_all.is_found(), "Hiding::Thing (All) should be Found, got {hiding_all:?}");
        assert_eq!(hiding_all.entries().len(), 2);

        // D. Type positions match Sema's resolved types!
        let driver_fn = find_decl_in_ns(ast, "", "driver", DeclKind::Function);
        let mut checked_types = 0usize;
        for d in ast.decls.ids() {
            if ast.decls.get(d).ctx() != Some(driver_fn) || ast.decls.get(d).kind() != DeclKind::Var
            {
                continue;
            }
            let vname = decl_ident(ast, d);
            let vty = ast.types.canonical(ast.decls.get(d).ty().unwrap());
            match vname {
                "a" => {
                    let helper_ty = ast.designated_type(y_ty_ord.entries()[0].decl).unwrap();
                    assert_eq!(vty, helper_ty, "Y::ty canonical type mismatch");
                    checked_types += 1;
                }
                "b" => {
                    let helper_ty = ast.designated_type(zz_s_ord.entries()[0].decl).unwrap();
                    assert_eq!(vty, helper_ty, "ZZ::S canonical type mismatch");
                    checked_types += 1;
                }
                "ht" => {
                    let helper_ty = ast.designated_type(hiding_tag).unwrap();
                    assert_eq!(vty, helper_ty, "struct Hiding::Thing canonical type mismatch");
                    checked_types += 1;
                }
                _ => {}
            }
        }
        assert_eq!(checked_types, 3);

        // E. Walk EVERY qualified DeclRefExpr in the AST and assert Sema's
        //    resolved entity is present in the helper's Found answer!
        let mut checked_refs = 0usize;
        for idx in 1..=ast.exprs.len() {
            let e = ExprId::new(idx as u32);
            if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
                continue;
            }
            let Some(extra) = ast.exprs.decl_ref_extra(e) else { continue };
            let Some(qual) = extra.qualifier else { continue };
            let ns = match ast.types.nns_view(qual) {
                Nns::Global => ast.tu,
                Nns::Namespace { ns, .. } => ns,
                Nns::NamespaceAlias { alias, .. } => alias,
                _ => continue,
            };
            let target = ast.exprs.decl(e);
            let target_name = ast.decls.get(target).name();
            let expected = ast
                .spec_info(target)
                .map_or_else(|| ast.first(target), |(_, s)| ast.first(s.template));
            let res = ast.lookup_ns_qualified(ns, target_name, NsLookupKind::Ordinary);
            assert!(
                res.is_found(),
                "qualified DeclRefExpr {e:?} (target {target:?}) expected Found, got {res:?}"
            );
            let found_entities: Vec<DeclId> =
                res.entries().iter().map(|ent| ast.first(ent.decl)).collect();
            assert!(
                found_entities.contains(&expected),
                "Sema target {expected:?} missing from helper Found {found_entities:?} for {e:?}"
            );
            checked_refs += 1;
        }
        assert!(
            checked_refs >= 11,
            "expected >= 11 qualified DeclRefExprs checked against Sema, got {checked_refs}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 10. MED-1: Module visibility on P' (exported vs non-exported module decls)
// ---------------------------------------------------------------------------

#[test]
fn module_visibility_hides_non_exported_decls_on_p_prime() {
    let scratch = Scratch::new("mod-vis");
    let m_cppm = scratch.write(
        "m.cppm",
        br"export module M;
namespace ModNs {
    export int exported_val = 10;
    int hidden_val = 20;
    export int exported_fn(int x) { return x + hidden_val; }
    int hidden_fn(int x) { return x * 2; }
}
",
    );
    let m_pcm = scratch.0.join("m.pcm");
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "--precompile",
            m_cppm.to_str().unwrap(),
            "-o",
            m_pcm.to_str().unwrap(),
        ])
        .current_dir(&scratch.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "precompile failed: {}", String::from_utf8_lossy(&out.stderr));

    let main_cpp = scratch.write(
        "main.cpp",
        br"import M;
namespace Local {
    int kept = 1;
    int edited = 2;
}
int use() { return ModNs::exported_val + ModNs::exported_fn(Local::kept); }
",
    );
    let mod_arg = format!("-fmodule-file=M={}", m_pcm.display());
    let cl = argv(&["-fsyntax-only", "-std=c++20", &mod_arg, main_cpp.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let edited = find_decl_in_ns(fe_p.ast, "Local", "edited", DeclKind::Var);
        let fr = fe_p.ast.decl_extents.decl_file_range(edited, fe_p.sm).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_cpp.clone(),
                replacements: vec![TextReplacement::new(fr.start, fr.end, "int edited = 99;")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let res = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(fe_p.ast, u.front_end.ast).unwrap();
                let exp_v = u.lookup_ns_path(&["ModNs"], "exported_val", NsLookupKind::Ordinary);
                assert!(exp_v.is_found(), "exported_val must be visible, got {exp_v:?}");
                let exp_f = u.lookup_ns_path(&["ModNs"], "exported_fn", NsLookupKind::Ordinary);
                assert!(exp_f.is_found(), "exported_fn must be visible, got {exp_f:?}");
                let hid_v = u.lookup_ns_path(&["ModNs"], "hidden_val", NsLookupKind::Ordinary);
                assert!(
                    hid_v.is_not_found(),
                    "non-exported hidden_val must be NotFound, got {hid_v:?}"
                );
                let hid_f = u.lookup_ns_path(&["ModNs"], "hidden_fn", NsLookupKind::Ordinary);
                assert!(
                    hid_f.is_not_found(),
                    "non-exported hidden_fn must be NotFound, got {hid_f:?}"
                );
            },
        )
        .unwrap();
        assert_eq!(res.report.errors, 0, "{:?}", res.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 11. MED-2: Configuration equivalence check (ExactPathError::ConfigMismatch)
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn config_mismatch_refuses_differing_tu_configurations() {
    let scratch = Scratch::new("cfg-mismatch");
    let main_path = scratch.write("main.cpp", b"namespace N { int x = FOO; }\n");
    let main_str = main_path.to_str().unwrap();
    let base_cl = argv(&["-fsyntax-only", "-std=c++20", "-DFOO=1", main_str]);

    let r = run_front_end("kiln++", &base_cl, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);

        // Identical config passes mandatory run_exact_path.
        let ok = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &base_cl,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |u| u.lookup_ns_path(&["N"], "x", NsLookupKind::Ordinary).is_found(),
        )
        .unwrap();
        assert_eq!(ok.report.value, Some(true));

        // Differing -D value -> ConfigMismatch
        let diff_def = argv(&["-fsyntax-only", "-std=c++20", "-DFOO=2", main_str]);
        let err_def = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &diff_def,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_def, ExactPathError::ConfigMismatch { .. }), "{err_def:?}");

        // Extra -D macro -> ConfigMismatch
        let extra_def = argv(&["-fsyntax-only", "-std=c++20", "-DFOO=1", "-DEXTRA=9", main_str]);
        let err_extra = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &extra_def,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_extra, ExactPathError::ConfigMismatch { .. }), "{err_extra:?}");

        // Differing -std= -> ConfigMismatch
        let diff_std = argv(&["-fsyntax-only", "-std=c++23", "-DFOO=1", main_str]);
        let err_std = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &diff_std,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_std, ExactPathError::ConfigMismatch { .. }), "{err_std:?}");

        // Differing -fno-exceptions -> ConfigMismatch
        let diff_exc =
            argv(&["-fsyntax-only", "-std=c++20", "-DFOO=1", "-fno-exceptions", main_str]);
        let err_exc = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &diff_exc,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_exc, ExactPathError::ConfigMismatch { .. }), "{err_exc:?}");

        // MED-2 Repro 2: plain run_exact_path MUST reject P' adding -fno-access-control!
        let diff_parse =
            argv(&["-fsyntax-only", "-std=c++20", "-DFOO=1", "-fno-access-control", main_str]);
        let err_parse = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &diff_parse,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_parse, ExactPathError::ConfigMismatch { .. }), "{err_parse:?}");

        // Differing -isysroot -> ConfigMismatch
        let fake_sysroot = scratch.0.join("sysroot_b");
        std::fs::create_dir_all(&fake_sysroot).unwrap();
        let diff_sysroot = argv(&[
            "-fsyntax-only",
            "-std=c++20",
            "-DFOO=1",
            "-isysroot",
            fake_sysroot.to_str().unwrap(),
            main_str,
        ]);
        let err_sysroot = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &diff_sysroot,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_sysroot, ExactPathError::ConfigMismatch { .. }), "{err_sysroot:?}");

        // Differing working directory -> ConfigMismatch
        let other_wd = scratch.0.join("other_wd");
        std::fs::create_dir_all(&other_wd).unwrap();
        let mut diff_wd_opts = opts_with_extents();
        diff_wd_opts.working_directory = Some(other_wd);
        let err_wd = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &base_cl,
            diff_wd_opts,
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_wd, ExactPathError::ConfigMismatch { .. }), "{err_wd:?}");
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // MED-2 Repro 1: P built with -Ia and P' built with -Ib (resolving a
    // different h.h) MUST be refused with ExactPathError::ConfigMismatch!
    let _hdr_a = scratch.write("inc_a/h.h", b"namespace H { int from_h = 1; }\n");
    let _hdr_b = scratch.write("inc_b/h.h", b"namespace H { int from_h = 2; }\n");
    let inc_main = scratch.write("inc_main.cpp", b"#include \"h.h\"\nint use_h = H::from_h;\n");
    let first_inc_flag = format!("-I{}", scratch.0.join("inc_a").display());
    let second_inc_flag = format!("-I{}", scratch.0.join("inc_b").display());
    let cl_a = argv(&["-fsyntax-only", "-std=c++20", &first_inc_flag, inc_main.to_str().unwrap()]);
    let cl_b = argv(&["-fsyntax-only", "-std=c++20", &second_inc_flag, inc_main.to_str().unwrap()]);
    let r_inc = run_front_end("kiln++", &cl_a, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let err = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl_b,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err, ExactPathError::ConfigMismatch { .. }), "{err:?}");
    })
    .unwrap();
    assert_eq!(r_inc.errors, 0, "{:?}", r_inc.first_error);

    // MED-2: Differing CPATH environment variable -> ConfigMismatch
    let path_env = std::env::var("PATH").unwrap_or_default();
    let mut env_a = opts_with_extents();
    env_a.environment = Environment::fixed([("PATH", path_env.as_str()), ("CPATH", "/inc_a")]);
    let mut env_b = opts_with_extents();
    env_b.environment = Environment::fixed([("PATH", path_env.as_str()), ("CPATH", "/inc_b")]);
    let r_env = run_front_end("kiln++", &base_cl, env_a, |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let err = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &base_cl,
            env_b,
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(
            matches!(err, ExactPathError::ConfigMismatch { ref detail } if detail.contains("CPATH")),
            "{err:?}"
        );
    })
    .unwrap();
    assert_eq!(r_env.errors, 0, "{:?}", r_env.first_error);

    // MED-2: Modified @response file between P and P' -> ConfigMismatch
    let rsp_path = scratch.write("flags.rsp", format!("{first_inc_flag}\n").as_bytes());
    let rsp_arg = format!("@{}", rsp_path.display());
    let cl_rsp = argv(&["-fsyntax-only", "-std=c++20", &rsp_arg, inc_main.to_str().unwrap()]);
    let r_rsp = run_front_end("kiln++", &cl_rsp, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        std::fs::write(&rsp_path, format!("{second_inc_flag}\n")).unwrap();
        let err = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl_rsp,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err, ExactPathError::ConfigMismatch { .. }), "{err:?}");
    })
    .unwrap();
    assert_eq!(r_rsp.errors, 0, "{:?}", r_rsp.first_error);

    // MED-2: Differing -fmodule-file= map -> ConfigMismatch
    let m1_cppm = scratch.write("m1.cppm", b"export module M;\nexport int mv = 1;\n");
    let m2_cppm = scratch.write("m2.cppm", b"export module M;\nexport int mv = 2;\n");
    let m1_pcm = scratch.0.join("m1.pcm");
    let m2_pcm = scratch.0.join("m2.pcm");
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for (src, pcm) in [(&m1_cppm, &m1_pcm), (&m2_cppm, &m2_pcm)] {
        let out = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "--precompile",
                src.to_str().unwrap(),
                "-o",
                pcm.to_str().unwrap(),
            ])
            .current_dir(&scratch.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "precompile failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let mod_main = scratch.write("mod_main.cpp", b"import M;\nint use_m() { return mv; }\n");
    let cl_m1 = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        &format!("-fmodule-file=M={}", m1_pcm.display()),
        mod_main.to_str().unwrap(),
    ]);
    let cl_m2 = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        &format!("-fmodule-file=M={}", m2_pcm.display()),
        mod_main.to_str().unwrap(),
    ]);
    let r_mod = run_front_end("kiln++", &cl_m1, opts_with_extents(), |fe_p| {
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let err = run_exact_path(
            fe_p.ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl_m2,
            opts_with_extents(),
            &ExactPathEdit::default(),
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err, ExactPathError::ConfigMismatch { .. }), "{err:?}");
    })
    .unwrap();
    assert_eq!(r_mod.errors, 0, "{:?}", r_mod.first_error);
}

// ---------------------------------------------------------------------------
// 12. MED-3: Strict move validation (all 4 InvalidMove shapes)
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn strict_move_validation_rejects_all_invalid_move_shapes() {
    let scratch = Scratch::new("invalid-moves");
    let code = r"
namespace Src {
    int move_me(int x) { return x + 1; }
}
namespace Dst {
    int stay = 0;
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let moved = find_decl_in_ns(p_ast, "Src", "move_me", DeclKind::Function);
        let dst_openings = find_ns_openings(p_ast, "Dst");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, false);
        let valid_edit = build_move_edit(p_ast, p_sm, &main_path, moved, paste_at);

        // Shape 1a: target range shifted off by +3 bytes (extends past inserted span)
        let mut off_by_3_both = valid_edit.clone();
        off_by_3_both.moves[0].target_start += 3;
        off_by_3_both.moves[0].target_end += 3;
        let err_shift_both = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &off_by_3_both,
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err_shift_both, ExactPathError::InvalidMove { .. }), "{err_shift_both:?}");

        // Shape 1b: target_start shifted off by +3 bytes only (starts on whitespace/mid-token)
        let mut off_by_3_start = valid_edit.clone();
        off_by_3_start.moves[0].target_start += 3;
        let err_shift_start = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &off_by_3_start,
            |_| (),
        )
        .unwrap_err();
        assert!(
            matches!(err_shift_start, ExactPathError::InvalidMove { .. }),
            "{err_shift_start:?}"
        );

        // Shape 2: target range past EOF
        let mut past_eof = valid_edit.clone();
        past_eof.moves[0].target_start = 10_000;
        past_eof.moves[0].target_end = 10_020;
        let err2 = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &past_eof,
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err2, ExactPathError::InvalidMove { .. }), "{err2:?}");

        // Shape 3: nonexistent target file
        let mut missing_target = valid_edit.clone();
        missing_target.moves[0].target_file = scratch.0.join("does_not_exist.cpp");
        let err3 = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &missing_target,
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err3, ExactPathError::InvalidMove { .. }), "{err3:?}");

        // Shape 4: moved declaration whose original range was NOT removed by any edit
        let fr = p_ast.decl_extents.decl_file_range(moved, p_sm).unwrap();
        let pasted_text = fr.text(p_sm).unwrap().to_owned();
        let ins = format!("\n{pasted_text}\n");
        let target_start = paste_at + 1;
        let target_end = target_start + pasted_text.len() as u32;
        let not_removed = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::insert(paste_at, ins)],
            }],
            moves: vec![MovedDecl {
                decl: moved,
                target_file: main_path.clone(),
                target_start,
                target_end,
            }],
            paste_floor: None,
        };
        let err4 = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &not_removed,
            |_| (),
        )
        .unwrap_err();
        assert!(matches!(err4, ExactPathError::InvalidMove { .. }), "{err4:?}");
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 12b. Round-2 MED-1: Mis-specified MovedDecl swapping overloads is rejected
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn swapped_overloads_and_moved_decl_signature_checks() {
    let scratch = Scratch::new("swapped-overloads");

    // Exact MED-1 repro:
    //   namespace A { void f(int) {} void f(double) {} }
    //   namespace B {}
    // Delete both from A, paste `void f(double) {}\nvoid f(int) {}` into B,
    // and claim f(int) -> the f(double) text and f(double) -> the f(int) text.
    // Neither overload may silently map to the wrong counterpart!
    let code = "namespace A { void f(int) {} void f(double) {} }\nnamespace B {}\n";
    let main_path = scratch.write("repro.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);

        let f_decls: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                p_ast.decls.get(d).kind() == DeclKind::Function && decl_ident(p_ast, d) == "f"
            })
            .collect();
        assert_eq!(f_decls.len(), 2, "expected f(int) and f(double)");
        let (f_int, f_double) = (f_decls[0], f_decls[1]);
        let int_fr = p_ast.decl_extents.decl_file_range(f_int, p_sm).unwrap();
        let dbl_fr = p_ast.decl_extents.decl_file_range(f_double, p_sm).unwrap();
        assert!(int_fr.text(p_sm).unwrap().contains("int"));
        assert!(dbl_fr.text(p_sm).unwrap().contains("double"));

        let b_openings = find_ns_openings(p_ast, "B");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_openings, true);
        let pasted_dbl = "void f(double) {}";
        let pasted_int = "void f(int) {}";
        let ins = format!("\n{pasted_dbl}\n{pasted_int}\n");
        let del_total = (int_fr.end - int_fr.start) + (dbl_fr.end - dbl_fr.start);
        let ins_base = paste_at - del_total;
        let dbl_start = ins_base + 1;
        let dbl_end = dbl_start + pasted_dbl.len() as u32;
        let int_start = dbl_end + 1;
        let int_end = int_start + pasted_int.len() as u32;

        // Swapped moves: f_int claims pasted_dbl, f_double claims pasted_int.
        let swapped_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![
                    TextReplacement::delete(int_fr.start, int_fr.end),
                    TextReplacement::delete(dbl_fr.start, dbl_fr.end),
                    TextReplacement::insert(paste_at, ins.clone()),
                ],
            }],
            moves: vec![
                MovedDecl {
                    decl: f_int,
                    target_file: main_path.clone(),
                    target_start: dbl_start,
                    target_end: dbl_end,
                },
                MovedDecl {
                    decl: f_double,
                    target_file: main_path.clone(),
                    target_start: int_start,
                    target_end: int_end,
                },
            ],
            paste_floor: None,
        };
        let out = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &swapped_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                assert_eq!(u.decl_map.get(f_int), None, "f(int) must NOT map to f(double)");
                assert_eq!(u.decl_map.get(f_double), None, "f(double) must NOT map to f(int)");
                assert_eq!(
                    u.decl_map.unmapped_reason(f_int),
                    Some(UnmappedReason::SignatureChanged)
                );
                assert_eq!(
                    u.decl_map.unmapped_reason(f_double),
                    Some(UnmappedReason::SignatureChanged)
                );
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);

        // Correctly matched moves map both overloads accurately!
        let valid_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![
                    TextReplacement::delete(int_fr.start, int_fr.end),
                    TextReplacement::delete(dbl_fr.start, dbl_fr.end),
                    TextReplacement::insert(paste_at, ins),
                ],
            }],
            moves: vec![
                MovedDecl {
                    decl: f_int,
                    target_file: main_path.clone(),
                    target_start: int_start,
                    target_end: int_end,
                },
                MovedDecl {
                    decl: f_double,
                    target_file: main_path.clone(),
                    target_start: dbl_start,
                    target_end: dbl_end,
                },
            ],
            paste_floor: None,
        };
        let ok = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &valid_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                let int_p = u.decl_map.get(f_int).expect("f(int) should map");
                let dbl_p = u.decl_map.get(f_double).expect("f(double) should map");
                assert!(
                    u.front_end
                        .ast
                        .decl_extents
                        .decl_file_range(int_p, u.front_end.sm)
                        .unwrap()
                        .text(u.front_end.sm)
                        .unwrap()
                        .contains("int")
                );
                assert!(
                    u.front_end
                        .ast
                        .decl_extents
                        .decl_file_range(dbl_p, u.front_end.sm)
                        .unwrap()
                        .text(u.front_end.sm)
                        .unwrap()
                        .contains("double")
                );
            },
        )
        .unwrap();
        assert_eq!(ok.report.errors, 0, "{:?}", ok.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // Also verify:
    // 1. Swapped function templates are rejected (NoCounterpart).
    // 2. Verbatim move of `struct S { S* self() { return this; } };` maps both
    //    `S` and `S::self` (even though S's enclosing namespace changed A -> B).
    // 3. Qualifier-adjusted move `void h(Tag) {}` -> `void h(A::Tag) {}` maps
    //    because the canonical printed signature `void (A::Tag)` matches!
    let extra_code = r"
namespace A {
    struct Tag {};
    template <class T> void g(T) {}
    template <class T> void g(T*) {}
    struct S { S* self() { return this; } };
    void h(Tag) {}
}
namespace B {}
";
    let extra_path = scratch.write("extra_moves.cpp", extra_code.as_bytes());
    let extra_cl = argv(&["-fsyntax-only", "-std=c++20", extra_path.to_str().unwrap()]);
    let r2 = run_front_end("kiln++", &extra_cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_sm = fe_p.sm;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let b_openings = find_ns_openings(p_ast, "B");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_openings, true);

        // 1. Swapped function templates -> NoCounterpart
        let g_tmpls: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                p_ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && decl_ident(p_ast, d) == "g"
            })
            .collect();
        assert_eq!(g_tmpls.len(), 2);
        let g0_fr = p_ast.decl_extents.decl_file_range(g_tmpls[0], p_sm).unwrap();
        let g1_fr = p_ast.decl_extents.decl_file_range(g_tmpls[1], p_sm).unwrap();
        let g0_text = g0_fr.text(p_sm).unwrap().to_owned();
        let g1_text = g1_fr.text(p_sm).unwrap().to_owned();
        let ins = format!("\n{g1_text}\n{g0_text}\n");
        let del = (g0_fr.end - g0_fr.start) + (g1_fr.end - g1_fr.start);
        let s1 = paste_at - del + 1;
        let e1 = s1 + g1_text.len() as u32;
        let s0 = e1 + 1;
        let e0 = s0 + g0_text.len() as u32;
        let swap_tmpl_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: extra_path.clone(),
                replacements: vec![
                    TextReplacement::delete(g0_fr.start, g0_fr.end),
                    TextReplacement::delete(g1_fr.start, g1_fr.end),
                    TextReplacement::insert(paste_at, ins),
                ],
            }],
            moves: vec![
                MovedDecl {
                    decl: g_tmpls[0],
                    target_file: extra_path.clone(),
                    target_start: s1,
                    target_end: e1,
                },
                MovedDecl {
                    decl: g_tmpls[1],
                    target_file: extra_path.clone(),
                    target_start: s0,
                    target_end: e0,
                },
            ],
            paste_floor: None,
        };
        let out_tmpl = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &extra_cl,
            opts_with_extents(),
            &swap_tmpl_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                assert_eq!(
                    u.decl_map.unmapped_reason(g_tmpls[0]),
                    Some(UnmappedReason::SignatureChanged)
                );
                assert_eq!(
                    u.decl_map.unmapped_reason(g_tmpls[1]),
                    Some(UnmappedReason::SignatureChanged)
                );
            },
        )
        .unwrap();
        assert_eq!(out_tmpl.report.errors, 0, "{:?}", out_tmpl.report.first_error);

        // 2. Verbatim move of `struct S { S* self() { return this; } };`
        let s_decl = find_decl_in_ns(p_ast, "A", "S", DeclKind::CXXRecord);
        let self_method = p_ast
            .members(s_decl)
            .find(|&m| p_ast.decls.get(m).kind() == DeclKind::CXXMethod)
            .unwrap();
        let s_edit = build_move_edit(p_ast, p_sm, &extra_path, s_decl, paste_at);
        let out_s = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &extra_cl,
            opts_with_extents(),
            &s_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                assert!(u.decl_map.get(s_decl).is_some(), "struct S should map");
                assert!(
                    u.decl_map.get(self_method).is_some(),
                    "S::self() inside verbatim-moved S should map, unmapped={:?}",
                    u.decl_map.unmapped_reason(self_method)
                );
            },
        )
        .unwrap();
        assert_eq!(out_s.report.errors, 0, "{:?}", out_s.report.first_error);

        // 3. Qualifier-adjusted move: `void h(Tag) {}` -> `void h(A::Tag) {}`
        let h_decl = find_decl_in_ns(p_ast, "A", "h", DeclKind::Function);
        let h_fr = p_ast.decl_extents.decl_file_range(h_decl, p_sm).unwrap();
        let pasted_h = "void h(A::Tag) {}";
        let h_ins = format!("\n{pasted_h}\n");
        let h_start = paste_at - (h_fr.end - h_fr.start) + 1;
        let h_end = h_start + pasted_h.len() as u32;
        let h_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: extra_path.clone(),
                replacements: vec![
                    TextReplacement::delete(h_fr.start, h_fr.end),
                    TextReplacement::insert(paste_at, h_ins),
                ],
            }],
            moves: vec![MovedDecl {
                decl: h_decl,
                target_file: extra_path.clone(),
                target_start: h_start,
                target_end: h_end,
            }],
            paste_floor: None,
        };
        let out_h = run_exact_path(
            p_ast,
            p_sm,
            &p_cfg,
            "kiln++",
            &extra_cl,
            opts_with_extents(),
            &h_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                assert!(
                    u.decl_map.get(h_decl).is_some(),
                    "qualifier-adjusted h(A::Tag) should map, unmapped={:?}",
                    u.decl_map.unmapped_reason(h_decl)
                );
            },
        )
        .unwrap();
        assert_eq!(out_h.report.errors, 0, "{:?}", out_h.report.first_error);
    })
    .unwrap();
    assert_eq!(r2.errors, 0, "{:?}", r2.first_error);
}

// ---------------------------------------------------------------------------
// 13. LOW-1: Twice-included unedited header disambiguates by inclusion order
// ---------------------------------------------------------------------------

#[test]
fn twice_included_unedited_header_maps_one_to_one() {
    let scratch = Scratch::new("twice-hdr");
    let _twice_h = scratch.write("twice.h", b"extern int hdr_twice;\nextern void hdr_fn(int);\n");
    let main_path = scratch.write(
        "main.cpp",
        br#"#include "twice.h"
#include "twice.h"
namespace App {
    int editable = 1;
}
"#,
    );
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        "-I",
        scratch.0.to_str().unwrap(),
        main_path.to_str().unwrap(),
    ]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let hdr_vars: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                p_ast.decls.get(d).kind() == DeclKind::Var && decl_ident(p_ast, d) == "hdr_twice"
            })
            .collect();
        let hdr_fns: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                p_ast.decls.get(d).kind() == DeclKind::Function && decl_ident(p_ast, d) == "hdr_fn"
            })
            .collect();
        assert_eq!(hdr_vars.len(), 2, "expected 2 hdr_twice decls from double include");
        assert_eq!(hdr_fns.len(), 2, "expected 2 hdr_fn decls from double include");

        let editable = find_decl_in_ns(p_ast, "App", "editable", DeclKind::Var);
        let fr = p_ast.decl_extents.decl_file_range(editable, fe_p.sm).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::new(fr.start, fr.end, "int editable = 42;")],
            }],
            moves: vec![],
            paste_floor: None,
        };

        let out = run_exact_path(
            p_ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                let v0 = u.decl_map.get(hdr_vars[0]).expect("first hdr_twice should map");
                let v1 = u.decl_map.get(hdr_vars[1]).expect("second hdr_twice should map");
                assert_ne!(v0, v1, "both hdr_twice decls must map 1-to-1 to distinct P' decls");
                assert!(v0.index() < v1.index(), "inclusion order must be preserved");

                let f0 = u.decl_map.get(hdr_fns[0]).expect("first hdr_fn should map");
                let f1 = u.decl_map.get(hdr_fns[1]).expect("second hdr_fn should map");
                assert_ne!(f0, f1, "both hdr_fn decls must map 1-to-1 to distinct P' decls");
                assert!(f0.index() < f1.index(), "inclusion order must be preserved");
            },
        )
        .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 14. LOW-2: Owner-mapped deduction guides, lambda closures, & __builtin_*
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn owner_mapped_deduction_guides_lambdas_and_builtins() {
    let scratch = Scratch::new("implicits-extra");
    let code = r"
namespace Impl {
    template <class T>
    struct Box {
        T value;
        Box(T v) : value(v) {}
    };

    int kept_fn(int x) {
        Box b(x);
        auto cap_lam = [x](int y) { return x + y; };
        int (*fp)(int) = [](int z) { return z + 1; };
        auto gen_lam = [](auto w) { return w; };
        long ex = __builtin_expect(b.value + cap_lam(1) + fp(2) + gen_lam(3), 1);
        return __builtin_abs(static_cast<int>(ex));
    }

    int edit_target = 0;
}
";
    let main_path = scratch.write("main.cpp", code.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++20", main_path.to_str().unwrap()]);

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let p_ast = fe_p.ast;
        let p_cfg = ExactPathConfig::from_front_end(fe_p);
        let box_tmpl = find_decl_in_ns(p_ast, "Impl", "Box", DeclKind::ClassTemplate);
        let edit_target = find_decl_in_ns(p_ast, "Impl", "edit_target", DeclKind::Var);
        let fr = p_ast.decl_extents.decl_file_range(edit_target, fe_p.sm).unwrap();

        let implicit_guides: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                let n = p_ast.decls.get(d);
                n.kind() == DeclKind::CXXDeductionGuide
                    && n.has(DeclFlags::IMPLICIT)
                    && matches!(
                        p_ast.names.view(n.name()),
                        DeclNameView::DeductionGuide(t) if p_ast.first(t) == p_ast.first(box_tmpl)
                    )
            })
            .collect();
        assert!(!implicit_guides.is_empty(), "expected implicit deduction guides for Box");

        let lambdas: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| p_ast.closure_lambda(d).is_some())
            .collect();
        assert_eq!(lambdas.len(), 3, "expected 3 lambda closures (capturing, convertible, generic)");

        let builtins: Vec<DeclId> = p_ast
            .decls
            .ids()
            .filter(|&d| {
                let n = p_ast.decls.get(d);
                n.has(DeclFlags::IMPLICIT)
                    && matches!(decl_ident(p_ast, d), "__builtin_expect" | "__builtin_abs")
            })
            .collect();
        assert_eq!(builtins.len(), 2, "expected __builtin_expect and __builtin_abs");

        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::new(fr.start, fr.end, "int edit_target = 7;")],
            }],
            moves: vec![],
        paste_floor: None,
};

        let out = run_exact_path(
            p_ast,
            fe_p.sm,
            &p_cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();

                // 1. Implicit deduction guides (and their wrapping FunctionTemplates) map!
                for &g in &implicit_guides {
                    assert!(
                        u.decl_map.get(g).is_some(),
                        "implicit deduction guide {g:?} should map, unmapped={:?}",
                        u.decl_map.unmapped_reason(g)
                    );
                    if let Some(ft) = p_ast.described_template(g) {
                        assert!(
                            u.decl_map.get(ft).is_some(),
                            "implicit deduction guide FunctionTemplate {ft:?} should map, unmapped={:?}",
                            u.decl_map.unmapped_reason(ft)
                        );
                    }
                }

                // 2. All 3 lambda closures, their operator(), conversion op, and capture field map!
                let mut conv_mapped = 0usize;
                for &lam in &lambdas {
                    assert!(
                        u.decl_map.get(lam).is_some(),
                        "lambda closure {lam:?} should map, unmapped={:?}",
                        u.decl_map.unmapped_reason(lam)
                    );
                    let lid = p_ast.closure_lambda(lam).unwrap();
                    let call_op = p_ast.exprs.lambdas.get(lid).call_op.unwrap();
                    assert!(
                        u.decl_map.get(call_op).is_some(),
                        "lambda operator() {call_op:?} should map, unmapped={:?}",
                        u.decl_map.unmapped_reason(call_op)
                    );
                    for m in p_ast.members(lam) {
                        if p_ast.decls.get(m).kind() == DeclKind::CXXConversion {
                            assert!(
                                u.decl_map.get(m).is_some(),
                                "lambda conversion op {m:?} should map, unmapped={:?}",
                                u.decl_map.unmapped_reason(m)
                            );
                            conv_mapped += 1;
                        }
                    }
                }
                assert!(conv_mapped >= 1, "expected at least one mapped lambda conversion op");

                // 3. __builtin_expect and __builtin_abs map cleanly!
                for &b in &builtins {
                    assert!(
                        u.decl_map.get(b).is_some(),
                        "builtin '{}' ({b:?}) should map, unmapped={:?}",
                        decl_ident(p_ast, b),
                        u.decl_map.unmapped_reason(b)
                    );
                }
            })
            .unwrap();
        assert_eq!(out.report.errors, 0, "{:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

// ---------------------------------------------------------------------------
// 8. 3-size measurement benchmark (wall time + RSS delta + peak RSS)
//    Run in release mode with:
//    cargo test --release -j 1 -p kiln_driver --test exact_path_lookup \
//        benchmark_three_sizes -- --ignored --nocapture
// ---------------------------------------------------------------------------

fn read_proc_status_kib(key: &str) -> u64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let val = rest.split_whitespace().next().unwrap_or("0");
            return val.parse().unwrap_or(0);
        }
    }
    0
}

struct BenchCase<'a> {
    label: &'a str,
    path: &'a Path,
    src_ns: &'a str,
    dst_ns: &'a str,
    fn_name: &'a str,
    extra_flags: &'a [&'a str],
}

#[test]
#[ignore = "measurement benchmark for WP-3994; run with --ignored --nocapture"]
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn benchmark_three_sizes() {
    let scratch = Scratch::new("bench");

    // 1. Small file (~250 bytes)
    let small_code = r"
namespace Src {
    int helper(int x) { return x * 2; }
    int stay = 1;
}
namespace Dst {
    int existing = 2;
}
";
    let small_path = scratch.write("small.cpp", small_code.as_bytes());

    // 2. libstdc++-heavy file (<vector>, <string>, <map>)
    let libstd_code = r#"
#include <vector>
#include <string>
#include <map>

namespace Src {
    std::map<std::string, std::vector<int>> make_index(int n) {
        std::map<std::string, std::vector<int>> out;
        out["k"].push_back(n);
        return out;
    }
    int stay = 1;
}
namespace Dst {
    int existing = 2;
}
"#;
    let libstd_path = scratch.write("libstd_heavy.cpp", libstd_code.as_bytes());

    // 3a. Big corpus file: tests/conformance/meta.reflection.traits/traits-zoo.cpp (674 KB)
    //     Copy it into scratch and append our Src/Dst namespaces so we perform a
    //     real move on the full 674 KB corpus TU.
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let corpus_orig = repo_root.join("tests/conformance/meta.reflection.traits/traits-zoo.cpp");
    let mut corpus_text = std::fs::read_to_string(&corpus_orig)
        .expect("read tests/conformance/meta.reflection.traits/traits-zoo.cpp");
    corpus_text.push_str(
        "\nnamespace BenchSrc { int move_me(int x) { return x + 1; } }\n\
         namespace BenchDst { int keep_me = 2; }\n",
    );
    let corpus_path = scratch.write("traits_zoo_bench.cpp", corpus_text.as_bytes());

    // 3b. Big umbrella-header TU: <bits/stdc++.h> (all of libstdc++)
    let stdc_code = r"
#include <bits/stdc++.h>

namespace BenchSrc {
    int move_me(int x) { return x + 1; }
}
namespace BenchDst {
    int keep_me = 2;
}
";
    let stdc_path = scratch.write("bits_stdcxx.cpp", stdc_code.as_bytes());

    let support_dir = repo_root.join("tests/support");
    let support_dir_str = support_dir.to_str().unwrap().to_owned();

    let cases = [
        BenchCase {
            label: "small.cpp (~150 B)",
            path: &small_path,
            src_ns: "Src",
            dst_ns: "Dst",
            fn_name: "helper",
            extra_flags: &["-std=c++20"],
        },
        BenchCase {
            label: "libstd_heavy.cpp (<vector>,<string>,<map>)",
            path: &libstd_path,
            src_ns: "Src",
            dst_ns: "Dst",
            fn_name: "make_index",
            extra_flags: &["-std=c++20"],
        },
        BenchCase {
            label: "traits-zoo.cpp (674 KB corpus file)",
            path: &corpus_path,
            src_ns: "BenchSrc",
            dst_ns: "BenchDst",
            fn_name: "move_me",
            extra_flags: &["-std=c++26", "-freflection", "-I", &support_dir_str],
        },
        BenchCase {
            label: "<bits/stdc++.h> (full libstdc++)",
            path: &stdc_path,
            src_ns: "BenchSrc",
            dst_ns: "BenchDst",
            fn_name: "move_me",
            extra_flags: &["-std=c++20"],
        },
    ];

    eprintln!(
        "\n{:<44} | {:>9} | {:>9} | {:>7} | {:>9} | {:>8} | {:>8} | {:>9} | {:>9}",
        "Case",
        "P decls",
        "Mapped",
        "All %",
        "NonSyn %",
        "Own/NS%",
        "Mac/NS%",
        "Wall ms",
        "HWM MiB"
    );
    eprintln!("{}", "-".repeat(134));

    for c in cases {
        let mut cl_vec: Vec<String> = vec!["-fsyntax-only".to_owned()];
        cl_vec.extend(c.extra_flags.iter().map(|s| (*s).to_owned()));
        cl_vec.push(c.path.to_str().unwrap().to_owned());

        // Measure 3-run median `record_lookups` (false vs true) overhead on P.
        let mut plain_times = [0.0f64; 3];
        let mut logged_times = [0.0f64; 3];
        let mut log_entries = 0usize;
        for run_idx in 0..3 {
            let mut opts_plain = opts_with_extents();
            opts_plain.record_lookups = false;
            let plain_t0 = Instant::now();
            run_front_end("kiln++", &cl_vec, opts_plain, |_| ()).unwrap();
            plain_times[run_idx] = plain_t0.elapsed().as_secs_f64() * 1000.0;

            let mut opts_logged = opts_with_extents();
            opts_logged.record_lookups = true;
            let logged_t0 = Instant::now();
            log_entries = run_front_end("kiln++", &cl_vec, opts_logged, |fe| {
                fe.lookups.map_or(0, |l| l.lookups.len())
            })
            .unwrap()
            .value
            .unwrap();
            logged_times[run_idx] = logged_t0.elapsed().as_secs_f64() * 1000.0;
        }
        plain_times.sort_by(f64::total_cmp);
        logged_times.sort_by(f64::total_cmp);
        let ms_plain = plain_times[1];
        let ms_logged = logged_times[1];

        let r = run_front_end("kiln++", &cl_vec, opts_with_extents(), |fe_p| {
            let p_ast = fe_p.ast;
            let p_sm = fe_p.sm;
            let p_cfg = ExactPathConfig::from_front_end(fe_p);
            let moved = find_decl_in_ns(p_ast, c.src_ns, c.fn_name, DeclKind::Function);
            let dst_openings = find_ns_openings(p_ast, c.dst_ns);
            let dst_ns = dst_openings[0];
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, false);
            let edit = build_move_edit(p_ast, p_sm, c.path, moved, paste_at);

            let rss_before = read_proc_status_kib("VmRSS:");
            let t0 = Instant::now();
            let out = run_exact_path(
                p_ast,
                p_sm,
                &p_cfg,
                "kiln++",
                &cl_vec,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(p_ast, u.front_end.ast).unwrap();
                    let res = u
                        .lookup_ns_qualified_from_p(dst_ns, c.fn_name, NsLookupKind::Ordinary)
                        .unwrap();
                    if c.fn_name == "make_index" {
                        // Stage 1/2 (R = forward): `make_index` returns `std::map<std::string, ...>`,
                        // where `std::string` references `std::__cxx11::basic_string` inside
                        // macro-opened `namespace __cxx11` (`MacroExpansion` -> `OwnerUnmapped` ->
                        // `ReferentUnmapped`). Stage 3 (R wider than forward) restores mapping.
                        assert_eq!(res.single().unwrap().pre_image, None);
                        assert!(matches!(
                            u.decl_map.unmapped_reason(moved),
                            Some(UnmappedReason::ReferentUnmapped { .. })
                        ));
                    } else {
                        assert_eq!(res.single().unwrap().pre_image, Some(moved));
                    }
                    let rss_peak_inside = read_proc_status_kib("VmRSS:");
                    let exact_ms = t0.elapsed().as_secs_f64() * 1000.0;
                    // Also measure DeclMap certifier sweep stats on this real unit.
                    let file_ident = kiln_ast::exact_map::file_identity_of_path(c.path);
                    let orig_bytes = std::fs::read(c.path).unwrap();
                    let (_, sorted_reps) = kiln_ast::exact_map::validate_and_apply_replacements(
                        &orig_bytes,
                        &edit.file_edits[0].replacements,
                    )
                    .unwrap();
                    let r_edits = vec![kiln_ast::exact_map::ResolvedFileEdit {
                        file: file_ident.clone(),
                        replacements: sorted_reps,
                    }];
                    let r_moves = vec![kiln_ast::exact_map::ResolvedMove {
                        decl: moved,
                        target_file: file_ident,
                        target_start: edit.moves[0].target_start,
                        target_end: edit.moves[0].target_end,
                    }];
                    let t_dm = Instant::now();
                    let (_dm2, stats) = DeclMap::build_with_hooks_and_stats(
                        p_ast,
                        p_sm,
                        u.front_end.ast,
                        u.front_end.sm,
                        &r_edits,
                        &r_moves,
                        kiln_ast::exact_map::BuildTestHooks::default(),
                    );
                    let dm_ms = t_dm.elapsed().as_secs_f64() * 1000.0;
                    (rss_peak_inside, exact_ms, stats, dm_ms)
                },
            )
            .unwrap();
            let (rss_peak_inside, elapsed_ms, stats, dm_ms) = out.report.value.unwrap();
            let dm = out.decl_map.unwrap();
            let (total, mapped) = (dm.total_len(), dm.mapped_len());
            let mut hist: std::collections::BTreeMap<String, usize> =
                std::collections::BTreeMap::new();
            for reason in dm.unmapped().values() {
                *hist.entry(format!("{reason:?}")).or_default() += 1;
            }
            assert_eq!(
                hist.get("SignatureChanged").copied().unwrap_or(0),
                0,
                "[{}] expected 0 SignatureChanged on clean move, got hist={hist:?}",
                c.label
            );
            let syn = hist.get("Synthesized").copied().unwrap_or(0);
            let own = hist.get("OwnerUnmapped").copied().unwrap_or(0);
            let mac = hist.get("MacroExpansion").copied().unwrap_or(0);
            let non_syn = total.saturating_sub(syn).max(1) as f64;
            drop(dm);
            let rss_after_drop = read_proc_status_kib("VmRSS:");
            let hwm_kib = read_proc_status_kib("VmHWM:");
            let delta_kib = rss_peak_inside.saturating_sub(rss_before);
            let post_drop_delta = rss_after_drop as i64 - rss_before as i64;
            let all_pct = if total == 0 { 0.0 } else { (mapped as f64 / total as f64) * 100.0 };
            let nonsyn_pct = (mapped as f64 / non_syn) * 100.0;
            let own_ns_pct = (own as f64 / non_syn) * 100.0;
            let mac_ns_pct = (mac as f64 / non_syn) * 100.0;
            eprintln!(
                "{:<44} | {:>9} | {:>9} | {:>6.2}% | {:>8.2}% | {:>7.2}% | {:>7.2}% | {:>9.2} | {:>9.1}",
                c.label,
                total,
                mapped,
                all_pct,
                nonsyn_pct,
                own_ns_pct,
                mac_ns_pct,
                elapsed_ms,
                hwm_kib as f64 / 1024.0,
            );
            let hist_str: Vec<String> = hist.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let lf_notes = out.line_file_notes.len();
            eprintln!(
                "    move={}::{}->{} (refusals: InvalidMove=0, MacroRefusal=0, InputDrift=0, FloorViolation=0; line_file_notes={lf_notes}) | DeclMap::build={dm_ms:.2}ms (sweeps={}, entity_rounds={}) | dRSS={delta_kib}KiB (post-drop {:+})",
                c.src_ns, c.fn_name, c.dst_ns, stats.sweeps, stats.entity_rounds, post_drop_delta,
            );
            eprintln!("    unmapped: {}", hist_str.join(", "));
            eprintln!(
                "    record_lookups 3-run median: false={ms_plain:.2}ms, true={ms_logged:.2}ms (delta={:+.2}%, entries={log_entries})",
                ((ms_logged - ms_plain) / ms_plain.max(0.01)) * 100.0,
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{}: {:?}", c.label, r.first_error);
    }
}
