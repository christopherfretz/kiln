//! PCH snapshot and C++20 module carry tests for WP-3826:
//! explicit-instantiation NTTP arguments naming overload sets or function
//! templates keep their resolved `DeclRefExpr` written expressions and
//! `written_refs` referents across PCH restore and C++20 module import
//! (spec/ast.md §5.11, §8.3, §18.4).
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId};
use kiln_ast::written_refs::{REF_DEPENDENT, REF_UNRESOLVED, RefRole};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln-explicit-inst-nttp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stdout, stderr)
}

fn find_template(ast: &Ast, name: &str, kind: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.first(d) == d
                && ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("template {name:?} ({kind:?}) not found"))
}

fn expand_exprs(ast: &Ast, roots: Vec<ExprId>) -> Vec<ExprId> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut todo = roots;
    while let Some(e) = todo.pop() {
        if !seen.insert(e) {
            continue;
        }
        out.push(e);
        todo.extend(ast.exprs.children(e, &ast.lists));
        ast.expr_written_exprs(e, &mut todo);
    }
    out
}

fn assert_spec_reaches_resolved_ref(ast: &Ast, tmpl_name: &str, tmpl_kind: DeclKind, want: &str) {
    let tmpl = find_template(ast, tmpl_name, tmpl_kind);
    let specs = ast.templates.specs_of(tmpl);
    assert!(!specs.is_empty(), "{tmpl_name}: expected at least one specialization");
    let spec = ast.first(specs[0]);
    let mut roots = Vec::new();
    ast.decl_written_exprs(spec, &mut roots);
    let reached = expand_exprs(ast, roots);
    for &e in &reached {
        assert_ne!(
            ast.exprs.get(e).kind(),
            ExprKind::UnresolvedLookupExpr,
            "{tmpl_name}: reached unresolved ULE {e:?}"
        );
    }
    let has_ref = reached.iter().any(|&e| {
        if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let d = ast.exprs.decl(e);
        ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == want)
    });
    assert!(
        has_ref,
        "{tmpl_name}: decl_written_exprs did not reach resolved DeclRefExpr({want:?})"
    );
}

const HEADER: &str = "\
#pragma once
int f(int);
int f(double);
struct C {
  int m(int);
  int m(double);
};
template <class T> int g(T);
struct Box { int (C::*p)(int); };
template <int (*P)(int)> int ei() { return 0; }
extern template int ei<f>();
template <int (C::*P)(int)> int em() { return 0; }
extern template int em<&C::m>();
template <int (*P)(int)> int eg() { return 0; }
extern template int eg<static_cast<int (*)(int)>(&g<int>)>();
template <Box B> int eb() { return 0; }
extern template int eb<Box{&C::m}>();
template <int (*P)(int)> struct Si {};
extern template struct Si<f>;
template <int (*P)(int)> int vi = 1;
extern template int vi<f>;
";

#[test]
fn explicit_inst_nttp_overload_survives_pch_snapshot() {
    let dir = scratch("pch");
    std::fs::write(dir.join("p.h"), HEADER).unwrap();
    std::fs::write(
        dir.join("m.cpp"),
        "template int ei<f>();\n\
         template int em<&C::m>();\n\
         int use() { return ei<f>() + em<&C::m>() + eg<static_cast<int (*)(int)>(&g<int>)>() + eb<Box{&C::m}>() + vi<f>; }\n",
    )
    .unwrap();

    // In-memory Ast snapshot round-trip preserves all resolved written args.
    let header = dir.join("p.h");
    let main = dir.join("m.cpp");
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        "-include",
        header.to_str().unwrap(),
        main.to_str().unwrap(),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let r = run_front_end("kiln++", &cl, opts, |fe| {
        let ast = fe.ast;
        let bytes = kiln_snap::to_bytes(ast);
        let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
        assert_spec_reaches_resolved_ref(&restored, "ei", DeclKind::FunctionTemplate, "f");
        assert_spec_reaches_resolved_ref(&restored, "em", DeclKind::FunctionTemplate, "m");
        assert_spec_reaches_resolved_ref(&restored, "eg", DeclKind::FunctionTemplate, "g");
        assert_spec_reaches_resolved_ref(&restored, "eb", DeclKind::FunctionTemplate, "m");
        assert_spec_reaches_resolved_ref(&restored, "Si", DeclKind::ClassTemplate, "f");
        assert_spec_reaches_resolved_ref(&restored, "vi", DeclKind::VarTemplate, "f");
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // End-to-end PCH producer + consumer restore-vs-replay check, plus
    // resolved written_refs across the restored PCH.
    let (code, _, err) = kiln(&dir, &["-std=c++20", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            "p.pch",
            "m.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "PCH snapshot not restored:\n{err}");

    let (code, out, err) = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "p.pch",
            "m.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "PCH snapshot not restored:\n{err}");
    assert!(!out.contains("(unresolved)"), "unresolved written_refs after PCH restore:\n{out}");
    assert!(out.contains("expr  'f' -> f@"), "missing resolved 'f' ref after PCH restore:\n{out}");
    assert!(
        out.contains("expr  'm' -> C::m@"),
        "missing resolved 'm' ref after PCH restore:\n{out}"
    );
    assert!(
        out.contains("expr  'g' -> g<int>@"),
        "missing resolved 'g' ref after PCH restore:\n{out}"
    );
}

#[test]
fn explicit_inst_nttp_overload_survives_module_import() {
    let dir = scratch("bmi");
    let unit = "\
export module ei_nttp;
export int f(int);
export int f(double);
export struct C {
  int m(int);
  int m(double);
};
export template <class T> int g(T);
export struct Box { int (C::*p)(int); };
export template <int (*P)(int)> int ei() { return 0; }
extern template int ei<f>();
export template <int (C::*P)(int)> int em() { return 0; }
extern template int em<&C::m>();
export template <int (*P)(int)> int eg() { return 0; }
extern template int eg<static_cast<int (*)(int)>(&g<int>)>();
export template <Box B> int eb() { return 0; }
extern template int eb<Box{&C::m}>();
export template <int (*P)(int)> struct Si {};
extern template struct Si<f>;
export template <int (*P)(int)> int vi = 1;
extern template int vi<f>;
";
    std::fs::write(dir.join("ei_nttp.cppm"), unit).unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import ei_nttp;\n\
         int u() { Si<f> s; (void)s; return ei<f>() + em<&C::m>() + eg<static_cast<int (*)(int)>(&g<int>)>() + eb<Box{&C::m}>() + vi<f>; }\n",
    )
    .unwrap();
    let pcm = dir.join("ei_nttp.pcm");
    let pcm_str = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "ei_nttp.cppm",
            "-o",
            pcm_str,
        ],
    );
    assert_eq!(code, 0, "{err}");

    let mod_file = format!("-fmodule-file=ei_nttp={pcm_str}");
    let use_cpp = dir.join("use.cpp");
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", "-fkiln-bmi-image", &mod_file, use_cpp.to_str().unwrap()]
            .into_iter()
            .map(str::to_owned)
            .collect();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let r = run_front_end("kiln++", &cl, opts, |fe| {
        let ast = fe.ast;
        assert_spec_reaches_resolved_ref(ast, "ei", DeclKind::FunctionTemplate, "f");
        assert_spec_reaches_resolved_ref(ast, "em", DeclKind::FunctionTemplate, "m");
        assert_spec_reaches_resolved_ref(ast, "eg", DeclKind::FunctionTemplate, "g");
        assert_spec_reaches_resolved_ref(ast, "eb", DeclKind::FunctionTemplate, "m");
        assert_spec_reaches_resolved_ref(ast, "Si", DeclKind::ClassTemplate, "f");
        assert_spec_reaches_resolved_ref(ast, "vi", DeclKind::VarTemplate, "f");

        let mut expr_refs = 0usize;
        for (_, wr) in ast.written_refs.iter() {
            if wr.role == RefRole::Expr {
                expr_refs += 1;
                assert_eq!(
                    wr.flags & (REF_UNRESOLVED | REF_DEPENDENT),
                    0,
                    "unresolved/dependent written_ref after module import: {wr:?}"
                );
                assert!(wr.entity.is_some(), "missing entity after module import: {wr:?}");
            }
        }
        assert!(expr_refs >= 5, "expected at least 5 resolved expr written_refs, got {expr_refs}");
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

const AT_REST_REPROS: &[(&str, &str)] = &[
    (
        "repro1_dependent_template_ids",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*P)(int), class T> struct R {};\n\
         template<class T> using A = R<f, T>;\n\
         template<class T> void g(R<f, T>);\n\
         template<int(*P)(int), class T> int v = 0;\n\
         template<class T> int gv() { return v<f, T>; }\n\
         template<int(*P)(int), class T> concept C = true;\n\
         template<class T> constexpr bool gc = C<f, T>;\n",
    ),
    (
        "repro2_resolve_fixed_members",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<class T> struct X {\n\
           template<int(*P)(int)> static int tm(int);\n\
           int k() { return tm<f>(1); }\n\
         };\n",
    ),
    (
        "repro3_instantiate_friend_spec",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*P)(int), class T> int ei(T);\n\
         template<class T> struct S { friend int ei<f>(T); };\n\
         S<int> s;\n",
    ),
    (
        "repro4a_class_constraint_sfinae",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*P)(int), class T> requires false struct S {};\n\
         template<class T> constexpr bool has_s = requires { typename S<f, T>; };\n\
         static_assert(!has_s<int>);\n",
    ),
    (
        "repro4b_var_constraint_sfinae",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*P)(int), class T> requires false int v = 0;\n\
         template<class T> constexpr bool has_v = requires { v<f, T>; };\n\
         static_assert(!has_v<int>);\n",
    ),
    (
        "repro5_nested_explicit_arg_subst",
        "#pragma once\n\
         int f(int); int f(double);\n\
         int g(int); int g(double);\n\
         template<int(*P)(int), class U> struct Inner { using fn_t = U(*)(U); };\n\
         template<class T> struct Wrap { using fn_t = typename Inner<g, T>::fn_t; };\n\
         template<class T, typename Wrap<T>::fn_t P> int outer(int) { return 0; }\n\
         inline int use5() { return outer<int, f>(0); }\n",
    ),
    (
        "repro6_default_instantiated_member",
        "#pragma once\n\
         template<class T> struct C { int m(int); int m(double); };\n\
         template<int (C<int>::*P)(int) = &C<int>::m> struct D {};\n\
         D<> d;\n",
    ),
    (
        "repro7a_concept_normal_subsumption",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*F)(int), class U> concept C = F != nullptr;\n\
         template<class T> requires C<f, T> int g(T) { return 1; }\n\
         template<class T> requires C<f, T> && (sizeof(T) > 0) int g(T) { return 2; }\n\
         inline int x = g(1);\n",
    ),
    (
        "repro7b_concept_sat_partial",
        "#pragma once\n\
         int f(int); int f(double);\n\
         template<int(*F)(int), class U> concept C = F != nullptr || sizeof(U) == 0;\n\
         template<class T> requires C<f, typename T::type> int h(T) { return 1; }\n\
         inline int h(...) { return 2; }\n\
         inline int y = h(1);\n",
    ),
];

#[test]
fn pch_snapshot_nttp_resolve_at_rest_across_all_repros() {
    for &(name, header) in AT_REST_REPROS {
        let dir = scratch(name);
        std::fs::write(dir.join("h.h"), header).unwrap();
        std::fs::write(dir.join("m.cpp"), "int ok_after_pch() { return 0; }\n").unwrap();
        let (code, _, err) = kiln(&dir, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(code, 0, "{name}: PCH build failed:\n{err}");
        assert!(
            !err.contains("not at rest"),
            "{name}: PCH snapshot refused (nttp_resolve leaked):\n{err}"
        );
        let (code, _, err) = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-pch-snapshot=check",
                "-include-pch",
                "h.pch",
                "m.cpp",
            ],
        );
        assert_eq!(code, 0, "{name}: PCH restore check failed:\n{err}");
        assert!(
            err.contains("snapshot-timing: restore"),
            "{name}: PCH snapshot did not restore (snapshot was skipped?):\n{err}"
        );
    }
}
