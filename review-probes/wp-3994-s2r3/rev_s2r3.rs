//! Review-only probes for PR #1076 stage 2 round 3 (not committed).
#![allow(clippy::all)]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::decl::DeclKind;
use kiln_ast::Ast;
use kiln_ast::ids::DeclId;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MovedDecl, TextReplacement,
    run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        static C: AtomicU32 = AtomicU32::new(0);
        let n = C.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("kiln-rev-s2r3-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(pa) = p.parent() {
            std::fs::create_dir_all(pa).unwrap();
        }
        std::fs::write(&p, text).unwrap();
        p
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
    o.record_lookups = true;
    o
}

fn u32_of(x: usize) -> u32 {
    u32::try_from(x).unwrap()
}

fn named(ast: &Ast, k: DeclKind, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == k
                && ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

/// Move `decl` (its §19 extent) to `paste_at` in `file`.
fn move_edit(ast: &Ast, sm: &SourceManager, file: &Path, decl: DeclId, paste_at: u32) -> ExactPathEdit {
    let fr = ast.decl_extents.decl_file_range(decl, sm).expect("extent");
    let text = fr.text(sm).unwrap().to_owned();
    let ins = format!("\n{text}\n");
    let del = fr.end - fr.start;
    let base = if fr.end <= paste_at { paste_at - del } else { paste_at };
    let ts = base + 1;
    ExactPathEdit {
        file_edits: vec![FileEdit {
            path: file.to_path_buf(),
            replacements: vec![TextReplacement::delete(fr.start, fr.end), TextReplacement::insert(paste_at, ins)],
        }],
        moves: vec![MovedDecl { decl, target_file: file.to_path_buf(), target_start: ts, target_end: ts + u32_of(text.len()) }],
        paste_floor: None,
    }
}

fn reps_edit(file: &Path, reps: Vec<TextReplacement>) -> ExactPathEdit {
    ExactPathEdit {
        file_edits: vec![FileEdit { path: file.to_path_buf(), replacements: reps }],
        moves: vec![],
        paste_floor: None,
    }
}

fn short_err(e: &ExactPathError) -> String {
    let s = format!("{e:?}");
    s.chars().take(260).collect()
}

type EditFn<'x> = Box<dyn Fn(&Ast, &SourceManager) -> ExactPathEdit + Send + Sync + 'x>;

/// Runs P on `main` with `args`, builds the edit, runs `between`, runs the exact path, and
/// reports Err or the mapping status of each watched (kind, name).
fn probe(
    label: &str,
    main: &Path,
    args: &[&str],
    edit: EditFn<'_>,
    between: &(dyn Fn() + Sync),
    watch: &[(DeclKind, &str)],
) -> String {
    let mut cl: Vec<String> = vec!["-fsyntax-only".into()];
    cl.extend(args.iter().map(|s| (*s).to_owned()));
    cl.push(main.to_str().unwrap().to_owned());
    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let e = edit(p_ast, p_sm);
        between();
        let res = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &e, |u| {
            let mut out = String::new();
            for &(k, n) in watch {
                for d in named(p_ast, k, n) {
                    match u.decl_map.get(d) {
                        Some(_) => out.push_str(&format!(" {n}=MAPPED")),
                        None => out.push_str(&format!(" {n}={:?}", u.decl_map.unmapped_reason(d))),
                    }
                }
            }
            out
        });
        match res {
            Ok(rep) => format!(
                "Ok(errors={} first={:?}){}",
                rep.report.errors,
                rep.report.first_error.as_ref().map(|d| format!("{:?}", d.id)),
                rep.report.value.unwrap_or_default()
            ),
            Err(e) => format!("Err {}", short_err(&e)),
        }
    });
    let s = match r {
        Ok(rep) => format!("[P errors={}] {}", rep.errors, rep.value.unwrap_or_default()),
        Err(e) => format!("P failed: {e:?}"),
    };
    let line = format!("PROBE {label}: {s}");
    eprintln!("{line}");
    line
}

fn ns_body_end(ast: &Ast, sm: &SourceManager, ns: &str, idx: usize) -> u32 {
    let d = named(ast, DeclKind::Namespace, ns)[idx];
    let ext = ast.decl_extents.get(d).unwrap();
    kiln_ast::decl_extents::DeclExtents::span_file_range(ext.body, sm).unwrap().end - 1
}

fn noop() {}

fn mv_into(label: &str, code: &str, args: &[&str], kind: DeclKind, name: &str, dst_ns: &str, dst_idx: usize, watch: &[(DeclKind, &str)]) {
    let d = Scratch::new("s");
    let m = d.write("t.cpp", code);
    let (k, n, dn) = (kind, name.to_owned(), dst_ns.to_owned());
    probe(label, &m.clone(), args, Box::new(move |a, s| {
        let v = named(a, k, &n)[0];
        move_edit(a, s, &m, v, ns_body_end(a, s, &dn, dst_idx))
    }), &noop, watch);
}

#[test]
fn rev_r3_pragma_state() {
    let c20 = &["-std=c++20"][..];
    // Controls (round-2 P3/P3b/P17 now expected refused).
    mv_into("S0a struct across kept pack(1)", "namespace N { }\n#pragma pack(1)\nnamespace N { struct S { char c; int i; }; }\n#pragma pack()\nconstexpr unsigned sz = sizeof(N::S);\n", c20, DeclKind::CXXRecord, "S", "N", 0, &[(DeclKind::CXXRecord, "S")]);
    mv_into("S0b fn out of GCC visibility push(hidden)", "namespace N { }\n#pragma GCC visibility push(hidden)\nnamespace N { void f() {} }\n#pragma GCC visibility pop\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    // FP state: FENV_ROUND changes a constexpr value.
    mv_into("S1 constexpr double out of STDC FENV_ROUND FE_UPWARD", "namespace N { }\n#pragma STDC FENV_ROUND FE_UPWARD\nnamespace N { constexpr double x = 1.0 / 3.0; }\n", c20, DeclKind::Var, "x", "N", 0, &[(DeclKind::Var, "x")]);
    mv_into("S1b fn out of STDC FENV_ROUND FE_UPWARD", "namespace N { }\n#pragma STDC FENV_ROUND FE_UPWARD\nnamespace N { constexpr double f() { return 1.0 / 3.0; } }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    mv_into("S2 fn out of clang fp contract(fast)", "namespace N { }\n#pragma clang fp contract(fast)\nnamespace N { double f(double a, double b, double c) { return a * b + c; } }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    mv_into("S2b fn out of STDC FP_CONTRACT OFF", "namespace N { }\n#pragma STDC FP_CONTRACT OFF\nnamespace N { double f(double a, double b, double c) { return a * b + c; } }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    mv_into("S2c fn out of float_control(precise, off)", "namespace N { }\n#pragma float_control(precise, off)\nnamespace N { double f(double a, double b, double c) { return (a + b) + c; } }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    mv_into("S3 var out of STDC FENV_ACCESS ON", "namespace N { }\n#pragma STDC FENV_ACCESS ON\nnamespace N { double g = 1.0 / 3.0; }\n", c20, DeclKind::Var, "g", "N", 0, &[(DeclKind::Var, "g")]);
    // Namespace visibility attribute: moved from hidden-attributed reopening to plain one.
    mv_into("S6 fn from ns vis(hidden) block to plain reopening", "namespace N { }\nnamespace __attribute__((visibility(\"hidden\"))) N { void f() {} }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    // Same top, different stack (sound expected Ok).
    mv_into("S7 same pack top, different stack (push,1) vs (1)", "#pragma pack(push, 1)\nnamespace N { }\n#pragma pack(pop)\n#pragma pack(1)\nnamespace N { struct S { char c; int i; }; }\n#pragma pack()\n", c20, DeclKind::CXXRecord, "S", "N", 0, &[(DeclKind::CXXRecord, "S")]);
    // _Pragma via macro, state change kept.
    mv_into("S9 struct across kept macro _Pragma(pack(1))", "#define PK _Pragma(\"pack(1)\")\nnamespace N { }\nPK\nnamespace N { struct S { char c; int i; }; }\n", c20, DeclKind::CXXRecord, "S", "N", 0, &[(DeclKind::CXXRecord, "S")]);
    // clang attribute push: same attr, different push line (over-refusal check).
    mv_into("S12 two identical clang attribute pushes", "#pragma clang attribute push(__attribute__((abi_tag(\"x\"))), apply_to=function)\nnamespace N { }\n#pragma clang attribute pop\n#pragma clang attribute push(__attribute__((abi_tag(\"x\"))), apply_to=function)\nnamespace N { void f() {} }\n#pragma clang attribute pop\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    // clang section.
    mv_into("S13 var out of clang section data", "namespace N { }\n#pragma clang section data=\".mydata\"\nnamespace N { int v = 1; }\n", c20, DeclKind::Var, "v", "N", 0, &[(DeclKind::Var, "v")]);
    // ms_struct
    mv_into("S14 struct out of ms_struct on", "namespace N { }\n#pragma ms_struct on\nnamespace N { struct S { char a : 4; int b : 4; }; }\n", c20, DeclKind::CXXRecord, "S", "N", 0, &[(DeclKind::CXXRecord, "S")]);
    // redefine_extname / weak (order-independent in clang).
    mv_into("S15 extern C fn moved before redefine_extname", "extern \"C\" { namespace N { } }\n#pragma redefine_extname foo bar\nextern \"C\" { namespace N { int foo(); } }\n", c20, DeclKind::Function, "foo", "N", 0, &[(DeclKind::Function, "foo")]);
    // GCC system_header in a header: decl moved within header across it.
    {
        let d = Scratch::new("s16");
        let h = d.write("h.h", "namespace N { }\n#pragma GCC system_header\nnamespace N { struct S { char c; int i; }; }\n");
        let m = d.write("t.cpp", "#include \"h.h\"\n");
        probe("S16 struct in header moved above #pragma GCC system_header", &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "S")[0];
            move_edit(a, s, &h, v, ns_body_end(a, s, "N", 0))
        }), &noop, &[(DeclKind::CXXRecord, "S")]);
    }
    // State left on by a header's EOF; move into a header included in pack(1).
    {
        let d = Scratch::new("s17");
        d.write("pk.h", "#pragma pack(1)\n");
        let m = d.write("t.cpp", "namespace N { }\n#include \"pk.h\"\nnamespace N { struct S { char c; int i; }; }\n");
        probe("S17b struct across header leaving pack(1)", &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "S")[0];
            move_edit(a, s, &m, v, ns_body_end(a, s, "N", 0))
        }), &noop, &[(DeclKind::CXXRecord, "S")]);
    }
    {
        let d = Scratch::new("s18");
        let h = d.write("h.h", "namespace H { }\n");
        let m = d.write("t.cpp", "#pragma pack(1)\n#include \"h.h\"\n#pragma pack()\nnamespace H { struct S { char c; int i; }; }\n");
        let h2 = h.clone();
        probe("S18 struct moved into header included under pack(1)", &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "S")[0];
            let fr = a.decl_extents.decl_file_range(v, s).unwrap();
            let text = fr.text(s).unwrap().to_owned();
            let at = ns_body_end(a, s, "H", 0);
            ExactPathEdit {
                file_edits: vec![
                    FileEdit { path: m.clone(), replacements: vec![TextReplacement::delete(fr.start, fr.end)] },
                    FileEdit { path: h2.clone(), replacements: vec![TextReplacement::insert(at, format!("\n{text}\n"))] },
                ],
                moves: vec![MovedDecl { decl: v, target_file: h2.clone(), target_start: at + 1, target_end: at + 1 + u32_of(text.len()) }],
                paste_floor: None,
            }
        }), &noop, &[(DeclKind::CXXRecord, "S")]);
    }
    mv_into("M1 constexpr V moved across push_macro/redefine", "#define V 1\nnamespace N { }\n#pragma push_macro(\"V\")\n#undef V\n#define V 2\nnamespace N { constexpr int x = V; }\n#pragma pop_macro(\"V\")\n", c20, DeclKind::Var, "x", "N", 0, &[(DeclKind::Var, "x")]);
    // Witness variants: a kept assertion that holds in P and fails in P' iff the moved decl's
    // semantics changed (expect refusal via the P' error gate; proves the effect).
    mv_into("S1w FENV_ROUND witness", "namespace N { }\n#pragma STDC FENV_ROUND FE_UPWARD\nnamespace N { constexpr double x = 1.0 / 3.0; }\n#pragma STDC FENV_ROUND FE_TONEAREST\nstatic_assert(N::x != 1.0 / 3.0);\n", c20, DeclKind::Var, "x", "N", 0, &[(DeclKind::Var, "x")]);
    // clang attribute with macro-expanded operand: identical push line text, different value.
    let al = "#define AL 4\n#pragma clang attribute push(__attribute__((aligned(AL))), apply_to=variable(is_global))\nnamespace N { }\n#pragma clang attribute pop\n#undef AL\n#define AL 64\n#pragma clang attribute push(__attribute__((aligned(AL))), apply_to=variable(is_global))\nnamespace N { int v; }\n#pragma clang attribute pop\n";
    mv_into("S21 var between two clang attribute aligned(AL) regions", al, c20, DeclKind::Var, "v", "N", 0, &[(DeclKind::Var, "v")]);
    mv_into("S21w same + kept alignof witness", &format!("{al}static_assert(alignof(N::v) == 64);\n"), c20, DeclKind::Var, "v", "N", 0, &[(DeclKind::Var, "v")]);
    let al2 = "#pragma clang attribute push(__attribute__((aligned(4))), apply_to=variable(is_global))\nnamespace N { }\n#pragma clang attribute pop\n#pragma clang attribute push(__attribute__((aligned(64))), apply_to=variable(is_global))\nnamespace N { int v; }\n#pragma clang attribute pop\n";
    mv_into("S21c control: literal aligned(4) vs aligned(64)", al2, c20, DeclKind::Var, "v", "N", 0, &[(DeclKind::Var, "v")]);
    mv_into("S6w ns vis(hidden) witness (none possible at -fsyntax-only)", "namespace N { }\nnamespace __attribute__((visibility(\"hidden\"))) N { void f() {} }\n", c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    let vis = "#define VIS \"default\"\n#pragma clang attribute push(__attribute__((visibility(VIS))), apply_to=function)\nnamespace N { }\n#pragma clang attribute pop\n#undef VIS\n#define VIS \"hidden\"\n#pragma clang attribute push(__attribute__((visibility(VIS))), apply_to=function)\nnamespace N { void f() {} }\n#pragma clang attribute pop\n";
    mv_into("S21v fn between two clang attribute visibility(VIS) regions", vis, c20, DeclKind::Function, "f", "N", 0, &[(DeclKind::Function, "f")]);
    let sec = "#define SEC \".a\"\n#pragma clang attribute push(__attribute__((section(SEC))), apply_to=variable(is_global))\nnamespace N { }\n#pragma clang attribute pop\n#undef SEC\n#define SEC \".b\"\n#pragma clang attribute push(__attribute__((section(SEC))), apply_to=variable(is_global))\nnamespace N { int v = 1; }\n#pragma clang attribute pop\n";
    mv_into("S21s var between two clang attribute section(SEC) regions", sec, c20, DeclKind::Var, "v", "N", 0, &[(DeclKind::Var, "v")]);
    // Nested: member class moved within a class across a kept pack inside the class.
    {
        let d = Scratch::new("s19");
        let code = "struct O {\n  int z;\n#pragma pack(1)\n  struct I { char c; int i; };\n#pragma pack()\n};\n";
        let m = d.write("t.cpp", code);
        let at = u32_of(code.find("int z;").unwrap() + 6);
        probe("S19 member class moved above in-class pack(1)", &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "I")[0];
            move_edit(a, s, &m, v, at)
        }), &noop, &[(DeclKind::CXXRecord, "I")]);
    }
}

#[test]
fn rev_r3_late_parse() {
    let c20 = &["-std=c++20"][..];
    // Late-parsed inline member body carries #pragma pack(2): event logged at its source loc
    // (inside O), applied at O's end. Member class I moved into a class Q defined after O.
    for (lbl, code) in [
        ("S20 member I (actual default) moved to Q after O (actual pack(2))", "struct O {\n  void f() {\n#pragma pack(2)\n  }\n  struct I { char c; int i; };\n};\nstruct Q {\n  int q;\n};\nconstexpr unsigned szq = sizeof(Q);\n"),
    ] {
        let d = Scratch::new("s20");
        let m = d.write("t.cpp", code);
        let at = u32_of(code.find("int q;").unwrap() + 6);
        probe(lbl, &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "I")[0];
            move_edit(a, s, &m, v, at)
        }), &noop, &[(DeclKind::CXXRecord, "I")]);
    }
    // Namespace-level control: the same shape at namespace scope via a lambda? Use two classes:
    // I (actual default, logged pack(2)) moved within O to before f (logged default): over-refusal only.
    {
        let code = "struct O {\n  int z;\n  void f() {\n#pragma pack(2)\n  }\n  struct I { char c; int i; };\n};\n";
        let d = Scratch::new("s20b");
        let m = d.write("t.cpp", code);
        let at = u32_of(code.find("int z;").unwrap() + 6);
        probe("S20b member I moved above f within O (actual same)", &m.clone(), c20, Box::new(move |a, s| {
            let v = named(a, DeclKind::CXXRecord, "I")[0];
            move_edit(a, s, &m, v, at)
        }), &noop, &[(DeclKind::CXXRecord, "I")]);
    }
}

#[test]
fn rev_r3_errors_and_digest() {
    let c20 = &["-std=c++20"][..];
    // E1 = round-2 R1 (dropped embedded #pragma).
    {
        let d = Scratch::new("e1");
        let code = "#define IGN(...)\nint a;\n#pragma pack(1)\nint b;\nstruct S { char c; int i; };\nconstexpr unsigned sz = sizeof(S);\n";
        let m = d.write("t.cpp", code);
        let p1 = u32_of(code.find("int a;").unwrap() + 6);
        let p2 = u32_of(code.find("int b;").unwrap() + 6);
        probe("E1 IGN( ... ) wraps kept #pragma pack", &m.clone(), c20, Box::new(move |_, _| {
            reps_edit(&m, vec![TextReplacement::insert(p1, " IGN("), TextReplacement::insert(p2, ")")])
        }), &noop, &[(DeclKind::CXXRecord, "S")]);
    }
    let dep = "[[deprecated]] void old();\nnamespace N { }\n#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wdeprecated-declarations\"\nnamespace N { void user() { old(); } }\n#pragma clang diagnostic pop\n";
    // E2 -Werror: moving out of an ignored region makes a new (promoted) error.
    mv_into("E2 -Werror new warning in P'", dep, &["-std=c++20", "-Werror"], DeclKind::Function, "user", "N", 0, &[(DeclKind::Function, "user")]);
    // E2b reverse: P has the error, P' loses it.
    let dep_rev = "[[deprecated]] void old();\nnamespace N { void user() { old(); } }\n#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wdeprecated-declarations\"\nnamespace N { }\n#pragma clang diagnostic pop\n";
    mv_into("E2b -Werror P error removed in P'", dep_rev, &["-std=c++20", "-Werror"], DeclKind::Function, "user", "N", 1, &[(DeclKind::Function, "user")]);
    // E2c #pragma clang diagnostic error region (no -Werror).
    let err_reg = "[[deprecated]] void old();\nnamespace N { }\n#pragma clang diagnostic push\n#pragma clang diagnostic error \"-Wdeprecated-declarations\"\nnamespace N { }\n#pragma clang diagnostic pop\nnamespace N { void user() { old(); } }\n";
    mv_into("E2c move into diagnostic-error region", err_reg, c20, DeclKind::Function, "user", "N", 1, &[(DeclKind::Function, "user")]);
    // E3 masking: P error at u1 (outside), u2 inside ignored; swap both.
    {
        let d = Scratch::new("e3");
        let code = "[[deprecated]] void old();\nnamespace N { void u1() { old(); } }\n#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wdeprecated-declarations\"\nnamespace N { void u2() { old(); } }\n#pragma clang diagnostic pop\n";
        let m = d.write("t.cpp", code);
        probe("E3 swap error site (same id+msg)", &m.clone(), &["-std=c++20", "-Werror"], Box::new(move |a, s| {
            let u1 = named(a, DeclKind::Function, "u1")[0];
            let u2 = named(a, DeclKind::Function, "u2")[0];
            let f1 = a.decl_extents.decl_file_range(u1, s).unwrap();
            let f2 = a.decl_extents.decl_file_range(u2, s).unwrap();
            let t1 = f1.text(s).unwrap().to_owned();
            let t2 = f2.text(s).unwrap().to_owned();
            // swap texts in place: u2 text at f1, u1 text at f2
            let delta = i64::from(u32_of(t2.len())) - i64::from(u32_of(t1.len()));
            let u2_start = f1.start;
            let u1_start = u32::try_from(i64::from(f2.start) + delta).unwrap();
            ExactPathEdit {
                file_edits: vec![FileEdit { path: m.clone(), replacements: vec![TextReplacement::new(f1.start, f1.end, t2.clone()), TextReplacement::new(f2.start, f2.end, t1.clone())] }],
                moves: vec![
                    MovedDecl { decl: u2, target_file: m.clone(), target_start: u2_start, target_end: u2_start + u32_of(t2.len()) },
                    MovedDecl { decl: u1, target_file: m.clone(), target_start: u1_start, target_end: u1_start + u32_of(t1.len()) },
                ],
                paste_floor: None,
            }
        }), &noop, &[(DeclKind::Function, "u1"), (DeclKind::Function, "u2")]);
    }
    // E4 -ferror-limit=1: P has one error, move adds an undeclared-identifier error.
    let lim = "int bad = \"x\";\nnamespace N { }\nvoid old();\nnamespace N { void user() { old(); } }\n";
    mv_into("E4 -ferror-limit=1 new error", lim, &["-std=c++20", "-ferror-limit=1"], DeclKind::Function, "user", "N", 0, &[(DeclKind::Function, "user")]);
    mv_into("E4b -Wfatal-errors new error", "namespace N { }\nvoid old();\nnamespace N { void user() { old(); } }\n", &["-std=c++20", "-Wfatal-errors"], DeclKind::Function, "user", "N", 0, &[(DeclKind::Function, "user")]);
    mv_into("E4c -Wfatal-errors P error + new error", lim, &["-std=c++20", "-Wfatal-errors"], DeclKind::Function, "user", "N", 0, &[(DeclKind::Function, "user")]);
    // E5 same error message from a different construct masks: P has `old` undeclared in u0
    // (kept), P' moves user before old (new identical message) while P's u0 error... cannot vanish.
    // LOW-1: __LINE__ / __COUNTER__ in expanded pragma operands shifted by a line-adding move.
    mv_into("D1 clang attribute aligned(__LINE__) shifted", "namespace N { int m; }\nnamespace D { }\n#pragma clang attribute push(__attribute__((annotate(\"a\", __LINE__))), apply_to=function)\nvoid g();\n#pragma clang attribute pop\n", c20, DeclKind::Var, "m", "D", 0, &[(DeclKind::Function, "g")]);
    mv_into("D2 clang loop unroll_count(__LINE__) shifted", "namespace D { }\nnamespace N { int m; }\nvoid g() {\n#pragma clang loop unroll_count(__LINE__)\nfor (int i = 0; i < 9; ++i) {}\n}\n", c20, DeclKind::Var, "m", "D", 0, &[(DeclKind::Function, "g")]);
    mv_into("D3 _Pragma GCC unroll __LINE__ shifted", "namespace D { }\nnamespace N { int m; }\n#define U _Pragma(\"GCC unroll 4\")\nvoid g() {\n_Pragma(\"GCC unroll __LINE__\")\nfor (int i = 0; i < 9; ++i) {}\n}\n", c20, DeclKind::Var, "m", "D", 0, &[(DeclKind::Function, "g")]);
    mv_into("D4 omp __COUNTER__ (fopenmp)", "namespace D { }\nvoid g() {\n#pragma omp parallel num_threads(__COUNTER__ + 1)\n{}\n}\nnamespace N { int m = __COUNTER__; }\n", &["-std=c++20", "-fopenmp"], DeclKind::Var, "m", "D", 0, &[(DeclKind::Function, "g"), (DeclKind::Var, "m")]);
    mv_into("D4b __COUNTER__ in moved var only (no pragma)", "namespace D { }\nint k = __COUNTER__;\nnamespace N { int m = __COUNTER__; }\n", c20, DeclKind::Var, "m", "D", 0, &[(DeclKind::Var, "k"), (DeclKind::Var, "m")]);
    mv_into("D5 control: no-macro clang loop, line shift", "namespace D { }\nnamespace N { int m; }\nvoid g() {\n#pragma clang loop unroll_count(4)\nfor (int i = 0; i < 9; ++i) {}\n}\n", c20, DeclKind::Var, "m", "D", 0, &[(DeclKind::Function, "g")]);
}
