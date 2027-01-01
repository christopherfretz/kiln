//! A constant array has the same unqualified type whichever array the
//! evaluator sees first, including through a pointer to void.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;

use kiln_ast::consts::{ConstValue, Scalar};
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
        let ty = match ast.consts.get(v) {
            ConstValue::Scalar(Scalar::Pointer { designated: Some(ty), .. }) => ty,
            ConstValue::Aggregate(image) => image.ty,
            ConstValue::Scalar(_) => panic!("no recorded array type for {name}"),
        };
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
fn pointer_to_void_designates_an_array() {
    let dir = scratch::scratch("array-designated");
    check_pattern(
        &dir.join("a.cpp"),
        "struct S { int m[3]; };
         template <class T> int f(T, S *s) { const int &n = s->m[1]; return n; }
         extern const int arr[3];
         constexpr const void *p = &arr;
         const void *g() { return p; }",
        "p",
        "int[3]",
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

// The reflection holds a pointer to a separate constant. Its type comes
// from the range element, which here is itself a shared array entry.
#[test]
fn reflected_array_of_arrays() {
    use kiln_ast::consts::PtrBase;
    use kiln_ast::reflect::Reflectee;

    let dir = scratch::scratch("reflected-array");
    let path = dir.join("a.cpp");
    let src = "namespace std::meta {
  using info = decltype(^^int);
  template <class R> consteval info __kiln_reflect_constant_array(R&&);
  consteval info type_of(info);
  consteval bool is_const_type(info);
}
#ifdef PATTERN
struct S { int m[3]; };
template <class T> int f(T, S *s) { const int &n = s->m[1]; return n; }
#endif
constexpr int a[2][3] = {{1, 2, 3}, {4, 5, 6}};
constexpr auto r = std::meta::__kiln_reflect_constant_array(a);
static_assert(std::meta::type_of(r) == ^^const int[2][3]);
static_assert(std::meta::is_const_type(std::meta::type_of(r)));
static_assert(__is_same(decltype([:r:]), const int[2][3]));";
    std::fs::write(&path, src).unwrap();
    for (pattern, odr_uses) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut line = vec!["-std=c++26", "-freflection", "-fsyntax-only"];
        if pattern {
            line.push("-DPATTERN");
        }
        line.push(path.to_str().unwrap());
        let line: Vec<_> = line.into_iter().map(str::to_owned).collect();
        let mut options = FrontEndOptions::default();
        options.odr_uses = odr_uses;
        let report = run_front_end("kiln++", &line, options, |fe| {
            let ast = fe.ast;
            let v = constant(ast, "r");
            let Some(Scalar::Reflection { id, .. }) = ast.consts.scalar(v) else {
                panic!("no reflection")
            };
            let Reflectee::Object(p) = ast.reflections.get(id) else { panic!("no object") };
            let Some(Scalar::Pointer { base: PtrBase::Const(c), .. }) = ast.consts.scalar(p) else {
                panic!("no pointer")
            };
            let ty = ast.consts.aggregate(c).unwrap().ty;
            print_type(&ast.types, &AstNames::new(ast), ty, PrintOptions::default())
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert_eq!(report.value.unwrap(), "int[2][3]", "pattern={pattern} odr_uses={odr_uses}");
    }
}

#[test]
fn array_value_survives_pch_restore() {
    use std::process::Command;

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
