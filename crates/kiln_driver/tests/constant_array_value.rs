//! A constant array has the same record type whichever spelling the
//! evaluator encounters first. The stored type has no such guarantee.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use kiln_ast::consts::{ConstValue, PtrBase, Scalar, record_type};
use kiln_ast::decl::VarEvalState;
use kiln_ast::dump::AstNames;
use kiln_ast::types::{PrintOptions, print_type};
use kiln_ast::{Ast, QualType};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::outcome::{
    Comparison, EditSide, OutcomeMap, RowVerdict, Uncovered, UnitOutcome, UnitVerdict,
    UnknownReason, compare, unit_outcome,
};

// Read an image directly, through a pointer to void, or through a
// reference to a lifetime-extended array.
fn array_type(ast: &Ast, name: &str) -> QualType {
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
    match ast.consts.get(v) {
        ConstValue::Aggregate(image) => image.ty,
        ConstValue::Scalar(Scalar::Pointer { designated: Some(q), .. }) => q,
        ConstValue::Scalar(Scalar::Pointer { base: PtrBase::Temporary(t), .. }) => {
            ast.consts.aggregate(ast.temporary_value(t).unwrap()).unwrap().ty
        }
        ConstValue::Scalar(s) => panic!("unexpected value of {name}: {s:?}"),
    }
}

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

fn read(
    path: &Path,
    src: &str,
    name: &str,
    level: &str,
    odr_uses: bool,
    bounds: &[u64],
    elem: &str,
) -> (UnitOutcome, bool) {
    std::fs::write(path, src).unwrap();
    let line = [level, "-std=c++17", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let mut options = FrontEndOptions::default();
    options.odr_uses = odr_uses;
    let report = run_front_end("kiln++", &line, options, |fe| {
        assert_eq!(fe.parse_options.odr_uses, odr_uses);
        let ast = fe.ast;
        let q = array_type(ast, name);
        let count = ast.types.len();
        let lookup = ast.types.find_unqualified(q);
        let record = record_type(&ast.types, q);
        let printed =
            print_type(&ast.types, &AstNames::new(ast), record.elem, PrintOptions::default());
        assert_eq!(record.bounds, bounds, "{src}");
        assert_eq!(printed, elem, "{src}");
        let out = unit_outcome(fe, OutcomeMap::Identity);
        assert_eq!(ast.types.len(), count);
        assert_eq!(ast.types.find_unqualified(q), lookup);
        (out, lookup.is_some())
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

// A unit verdict alone could miss a change to an unused variable.
fn equal_rows(before: &UnitOutcome, after: &UnitOutcome, name: &str) -> Comparison {
    let c = compare(before, after);
    assert!(
        c.rows
            .iter()
            .any(|row| row.live && row.before.is_some_and(|d| before.entities[&d].name == name)),
        "no live row for {name}: {c:?}"
    );
    for row in c.rows.iter().filter(|row| row.live) {
        assert_eq!(row.verdict, RowVerdict::Equal, "{name}: {c:?}");
    }
    c
}

fn pattern(src: &str, name: &str, bounds: &[u64], elem: &str) {
    let dir = scratch::scratch("array-pattern");
    let path = dir.join("a.cpp");
    for level in LEVELS {
        let (off, _) = read(&path, src, name, level, false, bounds, elem);
        let (on, _) = read(&path, src, name, level, true, bounds, elem);
        let c = equal_rows(&off, &on, name);
        assert_eq!(c.unit, UnitVerdict::Equal, "{c:?}");
        assert_eq!(off.to_bytes(), on.to_bytes());
    }
}

fn swapped(
    prefix: &str,
    twin: &str,
    array: &str,
    use_array: &str,
    name: &str,
    bounds: &[u64],
    elem: &str,
) {
    let dir = scratch::scratch("array-swap");
    let path = dir.join("a.cpp");
    let first = format!("{prefix}\n{twin}\n{array}\n{use_array}");
    let second = format!("{prefix}\n{array}\n{twin}\n{use_array}");
    for level in LEVELS {
        let (a, _) = read(&path, &first, name, level, false, bounds, elem);
        let (b, _) = read(&path, &second, name, level, false, bounds, elem);
        let c = equal_rows(&a, &b, name);
        let reason = UnknownReason::NotCovered(Uncovered::Fact("order of declarations changed"));
        assert_eq!(c.unit, UnitVerdict::Unknown(Some((EditSide::After, reason))), "{c:?}");
    }
}

#[test]
fn array_of_int() {
    pattern(
        "struct S { int m[3]; };
        template <class T> int f(T, S *s) { const int &n = s->m[1]; return n; }
        constexpr int a[3] = {1, 2, 3};
        int g(int i) { return a[i]; }",
        "a",
        &[3],
        "int",
    );
    swapped(
        "struct S { int m[3]; };",
        "constexpr S s = {{1,2,3}};",
        "constexpr int a[3] = {1,2,3};",
        "int g(int i) { return a[i] + s.m[i]; }",
        "a",
        &[3],
        "int",
    );
}

#[test]
fn string_without_an_unqualified_array_type() {
    let dir = scratch::scratch("array-alone");
    let array = r#"constexpr char s[] = "hey";"#;
    for level in LEVELS {
        let (_, found) = read(&dir.join("a.cpp"), array, "s", level, false, &[4], "char");
        assert!(!found, "the unit never needed char[4] without const");
    }
    swapped(
        "",
        "struct B { char m[4]; }; constexpr B b{};",
        array,
        "char g(int i) { return s[i]; }",
        "s",
        &[4],
        "char",
    );
}

#[test]
fn array_of_pointers_keeps_the_pointee_const() {
    let array = r#"constexpr const char *const t[3] = {"a", "b", "c"};"#;
    let use_table = "const char *g(int i) { return t[i]; }";
    pattern(
        &format!(
            "struct N {{ const char *m[3]; }};
        template <class T> int f(T, N *n) {{ const char *const &r = n->m[1]; return r != nullptr; }}
        {array} {use_table}"
        ),
        "t",
        &[3],
        "const char *",
    );
    swapped(
        "",
        "struct N { const char *m[3]; }; constexpr N n{};",
        array,
        use_table,
        "t",
        &[3],
        "const char *",
    );
}

#[test]
fn array_of_arrays() {
    let array = "constexpr int a[2][3] = {{1,2,3},{4,5,6}};";
    let use_array = "int g(int i) { return a[1][i]; }";
    pattern(
        &format!(
            "struct M {{ int m[2][3]; }};
        template <class T> int f(T, M *s) {{ const int &n = s->m[1][0]; return n; }}
        {array} {use_array}"
        ),
        "a",
        &[2, 3],
        "int",
    );
    for twin in
        ["struct M { int m[2][3]; }; constexpr M m{};", "struct I { int m[3]; }; constexpr I i{};"]
    {
        swapped("", twin, array, use_array, "a", &[2, 3], "int");
    }
}

#[test]
fn designated_array() {
    swapped(
        "",
        "struct S { int m[3]; }; constexpr S s{};",
        "constexpr int a[3] = {1,2,3}; constexpr const void *p = &a;",
        "const void *g() { return p; }",
        "p",
        &[3],
        "int",
    );
}

#[test]
fn temporary_array() {
    swapped(
        "",
        "struct S { int m[3]; }; constexpr S s{};",
        "constexpr const int (&r)[3] = {1,2,3};",
        "int g(int i) { return r[i]; }",
        "r",
        &[3],
        "int",
    );
}

#[test]
fn element_kinds() {
    swapped(
        "struct C { int x; };",
        "struct S { C m[2]; }; constexpr S s{};",
        "constexpr C a[2] = {{1},{2}};",
        "int g(int i) { return a[i].x; }",
        "a",
        &[2],
        "C",
    );
    swapped(
        "enum E { A, B };",
        "struct S { E m[2]; }; constexpr S s{};",
        "constexpr E a[2] = {A,B};",
        "E g(int i) { return a[i]; }",
        "a",
        &[2],
        "E",
    );
    swapped(
        "",
        "struct S { int *m[2]; }; constexpr S s{};",
        "constexpr int *const a[2] = {};",
        "int *g(int i) { return a[i]; }",
        "a",
        &[2],
        "int *",
    );
}

#[test]
fn template_argument_keeps_the_designated_type() {
    let dir = scratch::scratch("array-argument");
    let src = "template <auto P> struct X {};
        struct T { const int m[3]; }; extern const T t;
        void h(X<static_cast<const void *>(&t.m)>) {}";
    let path = dir.join("a.cpp");
    for level in LEVELS {
        let parse = |text: &str| {
            std::fs::write(&path, text).unwrap();
            let line =
                [level, "-std=c++26", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
            let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
                unit_outcome(fe, OutcomeMap::Identity)
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
            let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                .current_dir(&dir)
                .args([level, "-std=c++26", "-S", "-emit-llvm", "a.cpp", "-o", "-"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let ir = String::from_utf8(out.stdout).unwrap();
            let symbol = ir
                .lines()
                .find(|l| l.starts_with("define ") && l.contains("@_Z1h"))
                .expect("definition of h");
            (report.value.unwrap(), symbol.to_owned())
        };
        let (a, one) = parse(src);
        let (b, two) =
            parse(&format!("struct U {{ int m[3]; }}; constexpr U u = {{{{1,2,3}}}}; {src}"));
        assert!(one.contains("@_Z1h1XIXcvPKvadsoA3_KiL_Z1tEEEE("), "{one}");
        assert!(two.contains("@_Z1h1XIXcvPKvadsoA3_iL_Z1tEEEE("), "{two}");
        assert_eq!(compare(&a, &b).unit, UnitVerdict::Different);
    }
}
