//! Round-4 adversarial probes for PR #1076 (WP-3994 exact path).
//!
//! Each probe asserts the contract "never a wrong mapping": a failure here
//! means kiln produced a mapping (or accepted an input) it must refuse.
#![forbid(unsafe_code)]
#![allow(clippy::too_many_lines)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MovedDecl, TextReplacement,
    run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("kiln-r4-probe-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opts() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o
}

fn u(x: usize) -> u32 {
    u32::try_from(x).unwrap()
}

fn ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn decl_at(ast: &Ast, sm: &kiln_source::SourceManager, s: u32, e: u32, k: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == k
                && ast.decl_extents.decl_file_range(d, sm).is_ok_and(|fr| fr.start == s && fr.end == e)
        })
        .unwrap_or_else(|| panic!("no {k:?} at {s}..{e}"))
}

fn named(ast: &Ast, k: DeclKind, name: &str) -> Vec<DeclId> {
    ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == k && ident(ast, d) == name).collect()
}

/// Moves the `nth` occurrence of `moved` (a whole declaration) from where it
/// is in `code` to just after `dst_hdr`, as one file edit with one
/// `MovedDecl`, and hands `(p_ast, n_ast, map)` to `check`.
fn move_one(
    label: &str,
    code: &str,
    moved: &str,
    nth: usize,
    kind: DeclKind,
    dst_hdr: &str,
    check: impl Fn(&Ast, &Ast, &kiln_ast::exact_map::DeclMap) + Send + Sync,
) {
    let dir = Scratch::new(label);
    let main = dir.0.join("t.cpp");
    std::fs::write(&main, code).unwrap();
    let s = code.match_indices(moved).nth(nth).unwrap().0;
    let e = s + moved.len();
    let paste_at = code.find(dst_hdr).unwrap() + dst_hdr.len();
    assert!(paste_at > e, "probe helper assumes the destination follows the source");
    let ins = format!("{moved}\n");
    let tgt_s = paste_at - moved.len();
    let tgt_e = tgt_s + moved.len();
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let d = decl_at(p_ast, p_sm, u(s), u(e), kind);
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::delete(u(s), u(e)),
                    TextReplacement::insert(u(paste_at), ins.clone()),
                ],
            }],
            moves: vec![MovedDecl {
                decl: d,
                target_file: main.clone(),
                target_start: u(tgt_s),
                target_end: u(tgt_e),
            }],
        };
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &edit, |un| {
            let n_ast = un.front_end.ast;
            un.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
            assert!(un.decl_map.get(d).is_some(), "[{label}] the moved decl itself should map");
            check(p_ast, n_ast, un.decl_map);
        })
        .unwrap_or_else(|e| panic!("[{label}] run_exact_path: {e}"));
        assert_eq!(out.report.errors, 0, "[{label}] P' errors: {:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

/// Entity-level coherence of the map: two `P` decls are the same entity iff
/// their images are the same entity in `P'`.
fn assert_entity_coherent(label: &str, p: &Ast, n: &Ast, map: &kiln_ast::exact_map::DeclMap, ds: &[DeclId]) {
    for (i, &a) in ds.iter().enumerate() {
        for &b in &ds[i + 1..] {
            let (Some(a2), Some(b2)) = (map.get(a), map.get(b)) else { continue };
            let same_p = p.first(a) == p.first(b);
            let same_n = n.first(a2) == n.first(b2);
            assert_eq!(
                same_p, same_n,
                "[{label}] WRONG MAPPING: P decls {a:?},{b:?} same-entity={same_p} but images \
                 {a2:?},{b2:?} same-entity={same_n}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// H-A: a KEPT (unmoved) declaration silently rebinds because of the move.
// Moving `N::T` out of `N` makes the kept `void g(T);` mean `g(::T)`, which
// collapses two distinct overloads of P into one entity in P'. Both still map.
// ---------------------------------------------------------------------------

#[test]
fn probe_kept_decl_rebinds_and_overloads_collapse() {
    let code = "struct T {};\nnamespace N {\nstruct T {};\nvoid g(T);\nvoid g(::T);\n}\nnamespace M {\n}\n";
    move_one("kept-rebind", code, "struct T {};", 1, DeclKind::CXXRecord, "namespace M {\n", |p, n, map| {
        let gs = named(p, DeclKind::Function, "g");
        assert_eq!(gs.len(), 2);
        assert_entity_coherent("kept-rebind", p, n, map, &gs);
    });
}

/// Same rebinding with a single kept function: P has `N::g(N::T)`, P' has
/// `N::g(::T)` (a different function type and mangled name) at the same
/// shifted range. A map that claims they are the same declaration is wrong.
#[test]
fn probe_kept_decl_rebinds_single() {
    let code = "struct T {};\nnamespace N {\nstruct T {};\nvoid g(T);\n}\nnamespace M {\n}\n";
    move_one("kept-rebind-single", code, "struct T {};", 1, DeclKind::CXXRecord, "namespace M {\n", |p, n, map| {
        let g = named(p, DeclKind::Function, "g")[0];
        let Some(g2) = map.get(g) else { return };
        // P param type: N::T (record whose first decl is inside namespace N).
        let p_parm = DeclId::new(p.lists.get(p.decls.function(g).unwrap().params)[0]);
        let n_parm = DeclId::new(n.lists.get(n.decls.function(g2).unwrap().params)[0]);
        let pt = p.types.canonical(p.decls.get(p_parm).ty().unwrap());
        let nt = n.types.canonical(n.decls.get(n_parm).ty().unwrap());
        let rec = |a: &Ast, q: kiln_ast::ids::QualType| match a.types.view(q.ty()) {
            kiln_ast::types::TypeView::Record(r) => Some(r),
            _ => None,
        };
        let (Some(pr), Some(nr)) = (rec(p, pt), rec(n, nt)) else { panic!("not records") };
        let pr_img = map.get(p.first(pr)).map(|x| n.first(x));
        assert_eq!(
            pr_img,
            Some(n.first(nr)),
            "[kept-rebind-single] WRONG MAPPING: g's parameter type was P record {pr:?} (image {pr_img:?}) \
             but the mapped P' g takes record {nr:?}"
        );
    });
}

// ---------------------------------------------------------------------------
// M-B: input drift not covered when the drift introduces a file P never
// loaded (include-path shadowing, `__has_include` flipping).
// ---------------------------------------------------------------------------

fn expect_drift(label: &str, dir: &Scratch, main: &Path, code: &str, extra: &[String], drift: impl Fn() -> Option<Arc<kiln_source::Overlay>> + Send + Sync) {
    let mut cl: Vec<String> = vec!["-fsyntax-only".into(), "-std=c++20".into()];
    cl.extend(extra.iter().cloned());
    cl.push(main.to_str().unwrap().to_owned());
    let _ = dir;
    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let mut o = opts();
        o.overlay = drift();
        let at = u(code.find("namespace B {}").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.to_path_buf(),
                replacements: vec![TextReplacement::insert(at, "// c\n")],
            }],
            moves: vec![],
        };
        match run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, o, &edit, |un| {
            let n_ast = un.front_end.ast;
            let f = named(p_ast, DeclKind::Function, "f");
            f.first().and_then(|&f| un.decl_map.get(f)).map(|f2| (f2, n_ast.decls.len()))
        }) {
            Err(ExactPathError::InputDrift { .. }) => {}
            Err(e) => panic!("[{label}] refused, but not as InputDrift: {e}"),
            Ok(out) => panic!(
                "[{label}] input drift NOT refused (P' errors={}, f mapped to {:?})",
                out.report.errors, out.report.value
            ),
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

#[test]
fn probe_drift_include_shadowing_on_disk() {
    let dir = Scratch::new("shadow-disk");
    let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d2.join("h.h"), "typedef int T;\n").unwrap();
    let main = dir.0.join("m.cpp");
    let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];
    let shadow = d1.join("h.h");
    expect_drift("shadow-disk", &dir, &main, code, &extra, || {
        std::fs::write(&shadow, "typedef long T;\n").unwrap();
        None
    });
}

#[test]
fn probe_drift_include_shadowing_via_overlay() {
    let dir = Scratch::new("shadow-overlay");
    let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d2.join("h.h"), "typedef int T;\n").unwrap();
    let main = dir.0.join("m.cpp");
    let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];
    let shadow = d1.join("h.h");
    expect_drift("shadow-overlay", &dir, &main, code, &extra, || {
        let mut ov = kiln_source::Overlay::new();
        ov.create(&shadow, Arc::from(&b"typedef long T;\n"[..])).unwrap();
        Some(Arc::new(ov))
    });
}

#[test]
fn probe_drift_has_include_flip() {
    let dir = Scratch::new("has-include");
    let main = dir.0.join("m.cpp");
    let code = "#if __has_include(\"opt.h\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let opt = dir.0.join("opt.h");
    expect_drift("has-include", &dir, &main, code, &[], || {
        std::fs::write(&opt, "\n").unwrap();
        None
    });
}

#[test]
fn probe_drift_has_embed_flip() {
    let dir = Scratch::new("has-embed");
    let main = dir.0.join("m.cpp");
    let code = "#if __has_embed(\"blob.bin\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let blob = dir.0.join("blob.bin");
    expect_drift("has-embed", &dir, &main, code, &[], || {
        std::fs::write(&blob, "x").unwrap();
        None
    });
}

/// Control: a probed-and-present header whose content changes is caught.
#[test]
fn control_drift_embed_content_change() {
    let dir = Scratch::new("embed-change");
    let main = dir.0.join("m.cpp");
    let blob = dir.0.join("blob.bin");
    std::fs::write(&blob, "ab").unwrap();
    let code = "constexpr unsigned char k[] = {\n#embed \"blob.bin\"\n};\nvoid f(char (&)[sizeof k]);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    expect_drift("embed-change", &dir, &main, code, &["-std=c++26".into()], || {
        std::fs::write(&blob, "abc").unwrap();
        None
    });
}

// ---------------------------------------------------------------------------
// Perf probe: K explicit moves in one edit (scaling of the per-decl
// moved-block scan in `classify_kept_or_partition`).
// ---------------------------------------------------------------------------

#[test]
#[ignore = "perf probe; run with --ignored --nocapture"]
fn perf_many_moves_scaling() {
    for k in [250usize, 1000, 4000] {
        let dir = Scratch::new("perf");
        let main = dir.0.join("t.cpp");
        let lines: Vec<String> = (0..k).map(|i| format!("struct S{i} {{ int a; void m(int); }};")).collect();
        let block: String = lines.iter().flat_map(|l| [l.as_str(), "\n"]).collect();
        let head = "namespace A {\n";
        let code = format!("{head}{block}}}\nnamespace B {{\n}}\n");
        std::fs::write(&main, &code).unwrap();
        let del_s = head.len();
        let del_e = del_s + block.len();
        let paste_at = code.find("namespace B {\n").unwrap() + "namespace B {\n".len();
        let base = paste_at - block.len();
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        run_front_end("kiln++", &cl, opts(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let mut moves = Vec::new();
            let mut off = 0usize;
            for l in &lines {
                let s = del_s + off;
                let d = decl_at(p_ast, p_sm, u(s), u(s + l.len()), DeclKind::CXXRecord);
                moves.push(MovedDecl {
                    decl: d,
                    target_file: main.clone(),
                    target_start: u(base + off),
                    target_end: u(base + off + l.len()),
                });
                off += l.len() + 1;
            }
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![
                        TextReplacement::delete(u(del_s), u(del_e)),
                        TextReplacement::insert(u(paste_at), block.clone()),
                    ],
                }],
                moves,
            };
            let t0 = std::time::Instant::now();
            let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &edit, |un| {
                (un.decl_map.mapped_len(), un.decl_map.unmapped_len())
            })
            .unwrap();
            let total = t0.elapsed();
            let t1 = std::time::Instant::now();
            run_front_end("kiln++", &cl, opts(), |_| ()).unwrap();
            let fe_only = t1.elapsed();
            eprintln!(
                "k={k} decls={} map={:?} exact_path={total:?} plain_front_end={fe_only:?}",
                p_ast.decls.len(),
                out.report.value
            );
        })
        .unwrap();
    }
}

/// Reverse flip: `__has_include` hit in P, miss in P' (file removed between
/// the runs). P' consults nothing, so nothing is compared.
#[test]
fn probe_drift_has_include_hit_to_miss() {
    let dir = Scratch::new("has-include-rev");
    let main = dir.0.join("m.cpp");
    let code = "#if __has_include(\"opt.h\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let opt = dir.0.join("opt.h");
    std::fs::write(&opt, "\n").unwrap();
    expect_drift("has-include-rev", &dir, &main, code, &[], || {
        std::fs::remove_file(&opt).unwrap();
        None
    });
}
