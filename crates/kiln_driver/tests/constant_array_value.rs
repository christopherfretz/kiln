//! A constant array has the same unqualified type whichever array the
//! evaluator sees first.
#![forbid(unsafe_code)]

mod scratch;
mod toolchain;

use std::path::Path;
use std::process::Command;

use kiln_ast::decl::VarEvalState;
use kiln_ast::dump::AstNames;
use kiln_ast::types::{PrintOptions, print_type};
use kiln_ast::{Ast, ConstValueId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::outcome::{OutcomeMap, UnitOutcome, UnitVerdict, compare, unit_outcome};

fn constant(ast: &Ast, name: &str) -> ConstValueId {
    let d = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap();
    let VarEvalState::Value(v) = ast.decls.var(d).unwrap().eval.state() else {
        panic!("no constant for {name}");
    };
    v
}

fn read(path: &Path, src: &str, name: &str, odr_uses: bool, expected: &str) -> UnitOutcome {
    std::fs::write(path, src).unwrap();
    let line = ["-std=c++17", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let mut options = FrontEndOptions::default();
    options.odr_uses = odr_uses;
    let report = run_front_end("kiln++", &line, options, |fe| {
        assert_eq!(fe.parse_options.odr_uses, odr_uses);
        let ast = fe.ast;
        let v = constant(ast, name);
        let ty = ast.consts.aggregate(v).expect("array image").ty;
        assert_eq!(ast.types.canonical(ty), ty);
        assert_eq!(
            print_type(&ast.types, &AstNames::new(ast), ty, PrintOptions::default()),
            expected,
            "{src}"
        );
        unit_outcome(fe, OutcomeMap::Identity)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

// Recording odr-uses evaluates the reference initializer in the function
// template early, so the member array reaches the evaluator first.
fn check_pattern(path: &Path, src: &str, name: &str, expected: &str) {
    let off = read(path, src, name, false, expected);
    let on = read(path, src, name, true, expected);
    assert_eq!(compare(&off, &on).unit, UnitVerdict::Equal);
    assert_eq!(off.to_bytes(), on.to_bytes());
}

fn check_array(
    name: &str,
    class: &str,
    pattern: &str,
    array: &str,
    use_array: &str,
    object: &str,
    expected: &str,
) {
    let dir = scratch::scratch("array-value");
    let path = dir.join("a.cpp");
    check_pattern(&path, &format!("{class}\n{pattern}\n{array}\n{use_array}"), name, expected);
    for src in [format!("{class}\n{object}\n{array}"), format!("{class}\n{array}\n{object}")] {
        read(&path, &src, name, false, expected);
    }
}

#[test]
fn array_of_int() {
    check_array(
        "a",
        "struct S { int m[3]; };",
        "template <class T> int f(T, S *s) { const int &n = s->m[1]; return n; }",
        "constexpr int a[3] = {1, 2, 3};",
        "int g(int i) { return a[i]; }",
        "constexpr S s = {{1, 2, 3}};",
        "int[3]",
    );
}

#[test]
fn array_of_arrays() {
    check_array(
        "a",
        "struct S { int m[2][3]; };",
        "template <class T> int f(T, S *s) { const int &n = s->m[1][0]; return n; }",
        "constexpr int a[2][3] = {{1, 2, 3}, {4, 5, 6}};",
        "int g(int i) { return a[1][i]; }",
        "constexpr S s = {};",
        "int[2][3]",
    );
}

#[test]
fn array_of_pointers_keeps_the_pointee_const() {
    check_array(
        "t",
        "struct S { const char *m[3]; };",
        "template <class T> int f(T, S *s) { const char *const &n = s->m[1]; return n != nullptr; }",
        "constexpr const char *const t[3] = {};",
        "const char *g(int i) { return t[i]; }",
        "constexpr S s = {};",
        "const char *[3]",
    );
}

#[test]
fn unqualified_type_not_used_in_the_source() {
    let dir = scratch::scratch("array-alone");
    let path = dir.join("a.cpp");
    for odr_uses in [false, true] {
        read(&path, "constexpr const int a[3] = {1, 2, 3};", "a", odr_uses, "int[3]");
        read(&path, r#"constexpr char str[] = "hey";"#, "str", odr_uses, "char[4]");
        read(
            &path,
            r#"constexpr const char *const t[3] = {"a", "b", "c"};"#,
            "t",
            odr_uses,
            "const char *[3]",
        );
    }
}

#[test]
fn array_value_survives_pch_restore() {
    let dir = scratch::scratch("array-pch");
    std::fs::write(
        dir.join("prefix.h"),
        "struct S { int m[3]; };
        template <class T> int f(T, S *s) { const int &n = s->m[1]; return n; }
        constexpr int a[3] = {1, 2, 3};
        int g(int i) { return a[i]; }",
    )
    .unwrap();
    std::fs::write(dir.join("use.cpp"), "static_assert(a[1] == 2);").unwrap();
    for odr_uses in [false, true] {
        let run = |args: &[&str]| {
            let mut cmd =
                Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
            cmd.current_dir(&dir).env_remove("KILN_VERIFY_ODR_USES").args(["-std=c++17", "-v"]);
            if odr_uses {
                cmd.arg("-fkiln-odr-uses");
            }
            let output = cmd.args(args).output().unwrap();
            let log = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{log}");
            log.into_owned()
        };
        let built =
            run(&["-fkiln-pch-snapshot", "-x", "c++-header", "prefix.h", "-o", "prefix.pch"]);
        assert!(built.contains("': snapshot written"), "{built}");
        let used = run(&["-include-pch", "prefix.pch", "-fsyntax-only", "use.cpp"]);
        assert!(used.contains("': snapshot matches; restoring it"), "{used}");
    }
}

fn compiler(dir: &Path) -> Command {
    let mut cmd = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    cmd.current_dir(dir).arg("-std=c++26");
    cmd
}

fn compile(dir: &Path, args: &[&str]) {
    let out = compiler(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

// The Itanium subobject encoding names the array designated by the pointer.
// Each program must stand alone so no earlier array supplies its type.
#[test]
fn void_pointer_template_argument_names_the_designated_array() {
    let dir = scratch::scratch("array-mangle");
    for (decl, ptr, symbol) in [
        (
            "struct T { const int m[3]; }; extern const T t;",
            "static_cast<const void *>(&t.m)",
            "_Z1h1XIXcvPKvadsoA3_KiL_Z1tEEEE",
        ),
        (
            "extern const int a[2][3];",
            "static_cast<const void *>(&a[1])",
            "_Z1h1XIXcvPKvadsoA3_KiL_Z1aE12EEE",
        ),
        (
            "extern volatile int v[2][3];",
            "static_cast<volatile void *>(&v[1])",
            "_Z1h1XIXcvPVvadsoA3_ViL_Z1vE12EEE",
        ),
        (
            "extern const char *const n[2][3];",
            "static_cast<const void *>(&n[1])",
            "_Z1h1XIXcvPKvadsoA3_KPKcL_Z1nE24EEE",
        ),
    ] {
        let src = format!("template <auto P> struct X {{}}; {decl} void h(X<{ptr}>) {{}}");
        std::fs::write(dir.join("a.cpp"), &src).unwrap();
        compile(&dir, &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll"]);
        let ir = std::fs::read_to_string(dir.join("a.ll")).unwrap();
        let name = format!("@{symbol}(");
        assert!(ir.lines().any(|l| l.starts_with("define ") && l.contains(&name)), "{src}\n{ir}");
    }
}

#[test]
fn imported_pointer_note_names_the_qualified_array() {
    for decl in [
        "export struct T { const int m[3]; }; export extern const T t; export constexpr const void *p = &t.m;",
        "export extern const int arr[3]; export constexpr const void *p = &arr;",
        "export constexpr int arr[3] = {1, 2, 3}; export constexpr const void *p = &arr;",
    ] {
        let dir = scratch::scratch("array-import");
        std::fs::write(dir.join("m.cppm"), format!("export module m; {decl}")).unwrap();
        std::fs::write(
            dir.join("u.cpp"),
            "import m; static_assert(static_cast<const float *>(p) == nullptr);",
        )
        .unwrap();
        compile(&dir, &["--precompile", "m.cppm", "-o", "m.pcm"]);
        let out = compiler(&dir)
            .args(["-fmodule-file=m=m.pcm", "-fsyntax-only", "u.cpp"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{decl}");
        assert!(log.contains("note: cast from 'const void *' is not allowed in a constant expression because the pointed object type 'const int[3]' is not similar to the target type 'const float'"), "{decl}\n{log}");
    }
}

#[test]
fn reflected_array_keeps_its_identity_through_a_splice() {
    let Some(prefix) = toolchain::gcc16_meta("reflected_array_keeps_its_identity_through_a_splice")
    else {
        return;
    };
    let dir = scratch::scratch("array-reflection");
    std::fs::write(
        dir.join("r.cpp"),
        r"
#include <meta>
constexpr int a[2][3] = {{1,2,3},{4,5,6}};
constexpr auto x = std::meta::reflect_constant_array(a);
template <std::meta::info R> struct W { static constexpr int v = 0; };
template <> struct W<x> { static constexpr int v = 1; };
constexpr auto &r = [:x:];
static_assert(std::meta::reflect_object(r) == x);
int main() { return W<std::meta::reflect_object(r)>::v == 1 ? 0 : 1; }
",
    )
    .unwrap();
    compile(
        &dir,
        &["-freflection", &format!("--gcc-toolchain={}", prefix.display()), "r.cpp", "-o", "run"],
    );
    let status = Command::new(dir.join("run")).status().unwrap();
    assert!(status.success(), "{status}");
}
