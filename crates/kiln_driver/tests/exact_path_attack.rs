//! Reviewer attack harness (not for landing).
#![allow(clippy::all, clippy::pedantic)]

use std::path::PathBuf;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, FileEdit, MovedDecl, TextReplacement, run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn opts() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kiln-rev1076-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn text_of(ast: &Ast, sm: &kiln_source::SourceManager, d: DeclId) -> Option<String> {
    let fr = ast.decl_extents.decl_file_range(d, sm).ok()?;
    fr.text(sm).map(str::to_owned)
}

fn outermost_at(ast: &Ast, sm: &kiln_source::SourceManager, s: u32, e: u32) -> Option<DeclId> {
    let mut c: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decl_extents
                .decl_file_range(d, sm)
                .is_ok_and(|fr| fr.start == s && fr.end == e)
        })
        .collect();
    c.sort_by_key(|&d| {
        let k = ast.decls.get(d).kind();
        let pri = match k {
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => 0,
            _ => 1,
        };
        (pri, d)
    });
    c.first().copied()
}

/// origs laid out in `namespace A { o0 o1 ... }`, pasted laid out in the last
/// `namespace {dst} {` opening; `mapping` (i, j): origs[i]'s outermost decl
/// explicitly moved to pasted[j]'s range.
fn case(
    label: &str,
    std: &str,
    prelude: &str,
    origs: &[&str],
    pasted: &[&str],
    dst: &str,
    mapping: &[(usize, usize)],
) {
    let dir = scratch(&label.replace(' ', "_"));
    let body = origs.join(" ");
    let code = format!("{prelude}\nnamespace A {{ {body} }}\nnamespace {dst} {{\n}}\n");
    let main = dir.join("t.cpp");
    std::fs::write(&main, &code).unwrap();
    let a_open = code.rfind("namespace A { ").unwrap() + "namespace A { ".len();
    let mut orig_ranges = Vec::new();
    let mut off = a_open;
    for o in origs {
        orig_ranges.push((off as u32, (off + o.len()) as u32));
        off += o.len() + 1;
    }
    let dst_hdr = format!("namespace {dst} {{\n");
    let paste_at = (code.rfind(&dst_hdr).unwrap() + dst_hdr.len() - 1) as u32;
    let del_total: u32 = origs.iter().map(|o| o.len() as u32).sum();
    let ins = format!("\n{}\n", pasted.join("\n"));
    let base = paste_at - del_total;
    let mut pasted_ranges = Vec::new();
    let mut p = base + 1;
    for t in pasted {
        pasted_ranges.push((p, p + t.len() as u32));
        p += t.len() as u32 + 1;
    }
    let cl: Vec<String> =
        ["-fsyntax-only", std, main.to_str().unwrap()].iter().map(|s| s.to_string()).collect();
    println!("==== CASE {label}");
    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let mut reps: Vec<TextReplacement> =
            orig_ranges.iter().map(|&(s, e)| TextReplacement::delete(s, e)).collect();
        reps.push(TextReplacement::insert(paste_at, ins.clone()));
        let mut moves = Vec::new();
        let mut moved_ids = Vec::new();
        for &(i, j) in mapping {
            let (s, e) = orig_ranges[i];
            let Some(d) = outermost_at(p_ast, p_sm, s, e) else {
                println!("  !! no decl at orig {i} '{}'", origs[i]);
                return;
            };
            moved_ids.push(d);
            moves.push(MovedDecl {
                decl: d,
                target_file: main.clone(),
                target_start: pasted_ranges[j].0,
                target_end: pasted_ranges[j].1,
            });
        }
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit { path: main.clone(), replacements: reps }],
            moves,
        };
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            u.decl_map.verify_invariants(p_ast, n_ast).unwrap();
            for &d in &moved_ids {
                let k = p_ast.decls.get(d).kind();
                match u.decl_map.get(d) {
                    Some(dp) => println!(
                        "  moved {k:?} '{}' -> '{}'",
                        text_of(p_ast, p_sm, d).unwrap_or_default(),
                        text_of(n_ast, n_sm, dp).unwrap_or_default()
                    ),
                    None => println!(
                        "  moved {k:?} '{}' -> unmapped {:?}",
                        text_of(p_ast, p_sm, d).unwrap_or_default(),
                        u.decl_map.unmapped_reason(d)
                    ),
                }
            }
            for d in p_ast.decls.ids() {
                let k = p_ast.decls.get(d).kind();
                if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                    continue;
                }
                let Some(dp) = u.decl_map.get(d) else { continue };
                let (Some(a), Some(b)) = (text_of(p_ast, p_sm, d), text_of(n_ast, n_sm, dp))
                else {
                    continue;
                };
                if a != b {
                    println!("  WRONG? {k:?} '{a}' -> '{b}'");
                }
            }
        });
        match out {
            Ok(o) => {
                if o.report.errors != 0 {
                    println!("  P' errors: {:?}", o.report.first_error.map(|e| e.message));
                }
            }
            Err(e) => println!("  ERR {e}"),
        }
    })
    .unwrap();
    if r.errors != 0 {
        println!("  P errors: {:?}", r.first_error.map(|e| e.message));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attack_med1() {
    let concepts = "template<class T> concept C1 = true;\ntemplate<class T> concept C2 = sizeof(T) > 0;";
    let sw = &[(0, 0), (1, 1)];
    case(
        "requires-clause",
        "-std=c++20",
        concepts,
        &["template<class T> requires C1<T> void f(T){}", "template<class T> requires C2<T> void f(T){}"],
        &["template<class T> requires C2<T> void f(T){}", "template<class T> requires C1<T> void f(T){}"],
        "B",
        sw,
    );
    case(
        "type-constraint",
        "-std=c++20",
        concepts,
        &["template<C1 T> void g(T){}", "template<C2 T> void g(T){}"],
        &["template<C2 T> void g(T){}", "template<C1 T> void g(T){}"],
        "B",
        sw,
    );
    case(
        "trailing-requires",
        "-std=c++20",
        concepts,
        &["template<class T> void h(T) requires C1<T> {}", "template<class T> void h(T) requires C2<T> {}"],
        &["template<class T> void h(T) requires C2<T> {}", "template<class T> void h(T) requires C1<T> {}"],
        "B",
        sw,
    );
    case(
        "constrained-auto-nttp",
        "-std=c++20",
        concepts,
        &["template<C1 auto N> void na(){}", "template<C2 auto N> void na(){}"],
        &["template<C2 auto N> void na(){}", "template<C1 auto N> void na(){}"],
        "B",
        sw,
    );
    case(
        "nttp-type head",
        "-std=c++20",
        "",
        &["template<class T, int  N> void th(T){}", "template<class T, long N> void th(T){}"],
        &["template<class T, long N> void th(T){}", "template<class T, int  N> void th(T){}"],
        "B",
        sw,
    );
    case(
        "ttp head",
        "-std=c++20",
        "",
        &["template<template<class> class    TT> void tt(TT<int>){}", "template<template<class...> class TT> void tt(TT<int>){}"],
        &["template<template<class...> class TT> void tt(TT<int>){}", "template<template<class> class    TT> void tt(TT<int>){}"],
        "B",
        sw,
    );
    case(
        "qualified param types",
        "-std=c++20",
        "namespace X { struct T {}; } namespace Y { struct T {}; }",
        &["void q(X::T){}", "void q(Y::T){}"],
        &["void q(Y::T){}", "void q(X::T){}"],
        "B",
        sw,
    );
    case(
        "requalify Tag -> A::Tag (valid move, should map)",
        "-std=c++20",
        "namespace A { struct Tag {}; } namespace B { struct Tag {}; }",
        &["void rq(Tag){}"],
        &["void rq(A::Tag){}"],
        "B",
        &[(0, 0)],
    );
    case(
        "verbatim move changing meaning (Tag -> B::Tag)",
        "-std=c++20",
        "namespace A { struct Tag {}; } namespace B { struct Tag {}; }",
        &["void vm(Tag){}"],
        &["void vm(Tag){}"],
        "B",
        &[(0, 0)],
    );
    case(
        "unnamed types",
        "-std=c++20",
        "struct { int a; } ua; struct { int a; } ub;",
        &["void w(decltype(ua)){}", "void w(decltype(ub)){}"],
        &["void w(decltype(ub)){}", "void w(decltype(ua)){}"],
        "B",
        sw,
    );
    case(
        "using-declarations",
        "-std=c++20",
        "namespace X { void u(int); } namespace Y { void u(long); }",
        &["using X::u;", "using Y::u;"],
        &["using Y::u;", "using X::u;"],
        "B",
        sw,
    );
    case(
        "partial specializations",
        "-std=c++20",
        "namespace A { template<class T> struct S {}; }",
        &["template<class T> struct S<T*> {};", "template<class T> struct S<T&> {};"],
        &["template<class T> struct S<T&> {};", "template<class T> struct S<T*> {};"],
        "A",
        sw,
    );
    case(
        "explicit specializations",
        "-std=c++20",
        "namespace A { template<class T> struct E {}; }",
        &["template<> struct E<int > {};", "template<> struct E<long> {};"],
        &["template<> struct E<long> {};", "template<> struct E<int > {};"],
        "A",
        sw,
    );
    case(
        "default argument edit",
        "-std=c++20",
        "",
        &["void da(int = 1){}"],
        &["void da(int = 2){}"],
        "B",
        &[(0, 0)],
    );
    case(
        "ref-qualifier members swapped in moved class",
        "-std=c++20",
        "",
        &["struct M { void m() &  {} void m() && {} };"],
        &["struct M { void m() && {} void m() &  {} };"],
        "B",
        &[(0, 0)],
    );
    case(
        "cv-qualifier members swapped in moved class",
        "-std=c++20",
        "",
        &["struct K { void m() const    {} void m() volatile {} };"],
        &["struct K { void m() volatile {} void m() const    {} };"],
        "B",
        &[(0, 0)],
    );
    case(
        "constrained members swapped in moved class template",
        "-std=c++20",
        concepts,
        &["template<class T> struct Q { void m() requires C1<T> {} void m() requires C2<T> {} };"],
        &["template<class T> struct Q { void m() requires C2<T> {} void m() requires C1<T> {} };"],
        "B",
        &[(0, 0)],
    );
    case(
        "identical redeclarations swapped",
        "-std=c++20",
        "",
        &["void r(int);", "void r(int);"],
        &["void r(int);", "void r(int);"],
        "B",
        sw,
    );
    case(
        "two moves to one target",
        "-std=c++20",
        "",
        &["void r2(int);", "void r2(int);"],
        &["void r2(int);", "void r2(int);"],
        "B",
        &[(0, 0), (1, 0)],
    );
}

fn header_drift(label: &str, via_overlay: bool) {
    let dir = scratch(label);
    let hdr = dir.join("h.h");
    std::fs::write(&hdr, "namespace N { void f(char); }\n").unwrap();
    let main = dir.join("m.cpp");
    let code = "#include \"h.h\"\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| s.to_string())
        .collect();
    println!("==== CASE {label}");
    run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let mut o = opts();
        if via_overlay {
            let mut ov = kiln_source::Overlay::new();
            ov.replace(&hdr, std::sync::Arc::from(&b"namespace N { void f(long); }\n"[..])).unwrap();
            o.overlay = Some(std::sync::Arc::new(ov));
        } else {
            std::fs::write(&hdr, "namespace N { void f(long); }\n").unwrap();
        }
        let at = code.find("namespace B {}").unwrap() as u32;
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "// c\n")],
            }],
            moves: vec![],
        };
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, o, &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            for d in p_ast.decls.ids() {
                let Some(dp) = u.decl_map.get(d) else { continue };
                if let (Some(a), Some(b)) = (text_of(p_ast, p_sm, d), text_of(n_ast, n_sm, dp))
                    && a != b
                {
                    println!("  WRONG {:?} '{a}' -> '{b}'", p_ast.decls.get(d).kind());
                }
            }
        });
        match out {
            Ok(_) => println!("  run_exact_path: Ok (no refusal)"),
            Err(e) => println!("  ERR {e}"),
        }
    })
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attack_med2_unedited_content() {
    header_drift("header-changed-on-disk", false);
    header_drift("header-replaced-by-base-overlay", true);
}
