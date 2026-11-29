//! Per-declaration written template arguments (`Ast::spec_written_args`,
//! spec/ast.md §8.3, WP-3766) carried across PCH snapshots and C++20 module
//! declaration images.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, DeclId};
use kiln_ast::types::{ArgView, BuiltinType, TypeView, write_arg_list};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln-spec-written-args-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stderr)
}

fn arg_list_str(ast: &Ast, list: ArgListId) -> String {
    let names = AstNames::new(ast);
    let mut out = String::new();
    write_arg_list(&ast.types, &names, list, &mut out);
    out
}

fn first_arg_view(ast: &Ast, list: ArgListId) -> TypeView {
    match ast.types.args(list)[0].view() {
        ArgView::Type(q) => ast.types.view(q.ty()),
        other => panic!("expected type arg, got {other:?}"),
    }
}

fn is_typedef(ast: &Ast, list: ArgListId, want: &str) -> bool {
    matches!(
        first_arg_view(ast, list),
        TypeView::Typedef { decl, .. }
            if ast.decls.get(decl).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == want)
    )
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

fn find_spec_for_builtin(ast: &Ast, tmpl: DeclId, want: BuiltinType) -> DeclId {
    ast.templates
        .specs_of(tmpl)
        .iter()
        .copied()
        .find(|&s| {
            let Some((_, info)) = ast.spec_info(s) else { return false };
            ast.types.args(info.args).first().is_some_and(|a| match a.view() {
                ArgView::Type(q) => ast.types.canonical_view(q) == TypeView::Builtin(want),
                _ => false,
            })
        })
        .unwrap_or_else(|| panic!("specialization of {tmpl:?} for {want:?} not found"))
}

type WrittenArgsRow = (DeclId, DeclKind, Vec<(kiln_source::Loc, String)>);

fn all_spec_written_args(ast: &Ast) -> Vec<WrittenArgsRow> {
    ast.decls
        .ids()
        .filter(|&d| ast.first(d) == d)
        .filter_map(|d| {
            let list = ast.spec_written_args(d);
            if list.is_empty() {
                return None;
            }
            let rendered: Vec<_> =
                list.iter().map(|&(loc, al)| (loc, arg_list_str(ast, al))).collect();
            Some((d, ast.decls.get(d).kind(), rendered))
        })
        .collect()
}

const HEADER: &str = "\
#pragma once
template<class T> struct X {};
template<int N> struct Val {};
template<class T> struct A { template<class U> struct B {}; };
template<class T> inline int v = 0;
template<class T> inline void f() {}
template<class T> inline void h(T) {}
using I = int;
using L = long;
using S = short;
using D = double;
template<> struct X<int>;
template<> struct X<__typeof_unqual__(const int)> {};
template<> struct X<I>;
template<> struct X<decltype(0)>;
template<> struct X<S> {};
template<> struct Val<1 + 1>;
template<> struct Val<2> {};
extern template struct X<long>;
template struct X<L>;
extern template struct X<D>;
template<> template<> struct A<int>::B<int>;
template<> template<> struct A<int>::B<__typeof_unqual__(const int)> {};
extern template struct A<int>::B<long>;
template struct A<int>::B<L>;
template<> extern int v<int>;
template<> inline int v<I> = 1;
extern template int v<long>;
template int v<L>;
template<> inline void f<int>();
template<> inline void f<__typeof_unqual__(const int)>() {}
template<> inline void f<I>();
extern template void h<long>(long);
template void h<L>(L);
";

#[test]
fn spec_written_args_survive_a_pch_snapshot() {
    let dir = scratch("pch");
    std::fs::write(dir.join("p.h"), HEADER).unwrap();
    std::fs::write(dir.join("m.cpp"), "int use() { X<int> x; (void)x; return v<int>; }\n").unwrap();

    let header = dir.join("p.h");
    let main = dir.join("m.cpp");
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++26",
        "-include",
        header.to_str().unwrap(),
        main.to_str().unwrap(),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let (before, after) = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let before = all_spec_written_args(fe.ast);
        let bytes = kiln_snap::to_bytes(fe.ast);
        let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
        // Verify sugar survives in-memory snapshot round-trip.
        let x_tmpl = find_template(&restored, "X", DeclKind::ClassTemplate);
        let x_int = find_spec_for_builtin(&restored, x_tmpl, BuiltinType::Int);
        let x_int_args = restored.spec_written_args(x_int);
        assert_eq!(x_int_args.len(), 4);
        assert_eq!(first_arg_view(&restored, x_int_args[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(matches!(
            first_arg_view(&restored, x_int_args[1].1),
            TypeView::TypeOf { unqual: true, .. }
        ));
        assert!(is_typedef(&restored, x_int_args[2].1, "I"));
        assert!(matches!(first_arg_view(&restored, x_int_args[3].1), TypeView::Decltype { .. }));

        let x_short = find_spec_for_builtin(&restored, x_tmpl, BuiltinType::Short);
        assert!(restored.templates.spec_written_args_extra(x_short).is_none());
        assert_eq!(restored.spec_written_args(x_short).len(), 1);
        assert!(is_typedef(&restored, restored.spec_written_args(x_short)[0].1, "S"));

        (before, all_spec_written_args(&restored))
    })
    .unwrap()
    .value
    .unwrap();
    assert!(!before.is_empty());
    assert_eq!(after, before);

    // End-to-end PCH producer + consumer restore-vs-replay check.
    let (code, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            "p.pch",
            "m.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "the snapshot was not restored:\n{err}");
}

#[test]
#[allow(clippy::too_many_lines)]
fn spec_written_args_survive_a_bmi_declaration_image() {
    let dir = scratch("bmi");
    let unit = "\
export module swa;
export template<class T> struct X {};
export template<int N> struct Val {};
export template<class T> int v = 0;
export template<class T> void hf(T) {}
export using S = short;
export using D = double;
export using L = long;
export template<> struct X<int>;
export using I = int;
export template<> struct X<__typeof_unqual__(const int)> {};
export template<> struct X<I>;
export template<> struct X<decltype(0)>;
export template<> struct X<S> {};
export template<> struct Val<1 + 1>;
export template<> struct Val<2> {};
extern template struct X<long>;
template struct X<L>;
extern template struct X<D>;
export template<> extern int v<int>;
export template<> int v<I> = 1;
extern template void hf<long>(long);
extern template void hf<L>(L);
export void use_hf() { hf<long>(1); }
";
    std::fs::write(dir.join("swa.cppm"), unit).unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import swa;\nint u() { X<int> a; X<long> b; Val<2> c; (void)a; (void)b; (void)c; return v<int>; }\n",
    )
    .unwrap();
    let pcm = dir.join("swa.pcm");
    let pcm_str = pcm.to_str().unwrap();
    let (code, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "swa.cppm",
            "-o",
            pcm_str,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "no declaration image:\n{err}");

    let mod_file = format!("-fmodule-file=swa={pcm_str}");
    let (code, err) = kiln(
        &dir,
        &["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image", &mod_file, "use.cpp"],
    );
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains("imported 'swa' from its declaration image"),
        "did not import from declaration image:\n{err}"
    );

    let use_cpp = dir.join("use.cpp");
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mod_file, use_cpp.to_str().unwrap()]
            .into_iter()
            .map(str::to_owned)
            .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;

        // Class explicit specialization (4 decls, including alias declared after forward decl)
        let x_tmpl = find_template(ast, "X", DeclKind::ClassTemplate);
        let x_int = find_spec_for_builtin(ast, x_tmpl, BuiltinType::Int);
        let w_x_int = ast.spec_written_args(x_int);
        assert_eq!(w_x_int.len(), 4);
        assert_eq!(first_arg_view(ast, w_x_int[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(matches!(first_arg_view(ast, w_x_int[1].1), TypeView::TypeOf { unqual: true, .. }));
        assert!(is_typedef(ast, w_x_int[2].1, "I"));
        assert!(matches!(first_arg_view(ast, w_x_int[3].1), TypeView::Decltype { .. }));

        // Single-decl class explicit specialization: zero overflow storage in importer too
        let x_short = find_spec_for_builtin(ast, x_tmpl, BuiltinType::Short);
        assert!(ast.templates.spec_written_args_extra(x_short).is_none());
        let w_x_short = ast.spec_written_args(x_short);
        assert_eq!(w_x_short.len(), 1);
        assert!(is_typedef(ast, w_x_short[0].1, "S"));

        // Non-type expr class explicit specialization
        let val_tmpl = find_template(ast, "Val", DeclKind::ClassTemplate);
        let val_2 = ast.templates.specs_of(val_tmpl)[0];
        let w_val = ast.spec_written_args(val_2);
        assert_eq!(w_val.len(), 2);
        assert!(matches!(
            ast.types.args(w_val[0].1)[0].view(),
            ArgView::Expr { expr, .. } if ast.exprs.get(expr).kind() == ExprKind::BinaryOperator
        ));
        assert!(matches!(
            ast.types.args(w_val[1].1)[0].view(),
            ArgView::Expr { expr, .. } if ast.exprs.get(expr).kind() == ExprKind::IntegerLiteral
        ));

        // Redeclared class explicit instantiation (extern template + template def)
        let x_long = find_spec_for_builtin(ast, x_tmpl, BuiltinType::Long);
        let w_x_long = ast.spec_written_args(x_long);
        assert_eq!(w_x_long.len(), 2);
        assert_eq!(first_arg_view(ast, w_x_long[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(ast, w_x_long[1].1, "L"));

        // Single-decl class explicit instantiation: zero overflow storage in importer too
        let x_dbl = find_spec_for_builtin(ast, x_tmpl, BuiltinType::Double);
        assert!(ast.templates.spec_written_args_extra(x_dbl).is_none());
        let w_x_dbl = ast.spec_written_args(x_dbl);
        assert_eq!(w_x_dbl.len(), 1);
        assert!(is_typedef(ast, w_x_dbl[0].1, "D"));

        // Redeclared variable template explicit specialization
        let v_tmpl = find_template(ast, "v", DeclKind::VarTemplate);
        let v_int = find_spec_for_builtin(ast, v_tmpl, BuiltinType::Int);
        let var_int_args = ast.spec_written_args(v_int);
        assert_eq!(var_int_args.len(), 2);
        assert_eq!(first_arg_view(ast, var_int_args[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(is_typedef(ast, var_int_args[1].1, "I"));

        // Carried function template explicit instantiation declarations
        let hf_tmpl = find_template(ast, "hf", DeclKind::FunctionTemplate);
        let hf_long = find_spec_for_builtin(ast, hf_tmpl, BuiltinType::Long);
        let w_hf = ast.spec_written_args(hf_long);
        assert_eq!(w_hf.len(), 2);
        assert_eq!(first_arg_view(ast, w_hf[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(ast, w_hf[1].1, "L"));
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}
