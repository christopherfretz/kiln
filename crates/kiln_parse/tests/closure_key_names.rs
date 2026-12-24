//! The key names of closures that a template parameter owns (spec/ast.md
//! §18.14, WP-6265). A parameter's type can be its own closure's
//! (`decltype([] {}) V`), so the name of the closure begins with a scope
//! whose text would contain the closure again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const HEAD: &str = "\
template <class D> constexpr int call(D d) { return d(0); }
template <class A, class B> struct P { A a; B b; };
";

/// A name for each template kind, with the closures each has.
const SHAPES: &[(&str, &str, usize)] = &[
    ("function", "template <class X, decltype([](X) { return 1; }) V = {}> int f(X) { return call(V); }", 1),
    ("variable", "template <class X, decltype([](X) { return 1; }) V = {}> int v = call(V);", 1),
    ("alias", "template <class X, decltype([](X) { return 1; }) V = {}> using A = P<X, decltype(V)>;", 1),
    ("concept", "template <class X, decltype([](X) { return 1; }) V> concept C = sizeof(X) == 4;", 1),
    ("class", "template <class X, decltype([](X) { return 1; }) V = {}> struct S { };", 1),
    (
        "two levels",
        "template <class X, decltype([](X) { return 1; }) V = {}> struct S {
           template <class Y, decltype([](Y) { return 1; }) W = {}> int m(Y);
         };",
        2,
    ),
    (
        "two in one type and one beside",
        "template <class X, P<decltype([](X) { }), decltype([](X) { })> V = {}, decltype([](X) { }) W = {}>
         int f(X);",
        3,
    ),
    ("two overloads", "template <decltype([] { }) V = {}> void f(); template <decltype([] { }) V = {}> void f();", 2),
    (
        "two overloads of one macro",
        "#define F template <decltype([] { }) V = {}> void f();\n#define FF F F\nFF",
        2,
    ),
    (
        "two overloads of two expansions",
        "#define F template <decltype([] { }) V = {}> void f();\nF F",
        2,
    ),
    ("pointer", "template <class X, const decltype([](X) { }) *V = nullptr> int f(X);", 1),
    ("pack", "template <class X> struct S { template <decltype([](X) { }) ... V> int f(); };", 1),
    ("operand", "template <class X, decltype([](X x) { return x; }(X{})) V = 3> int f(X);", 1),
    (
        "constraint",
        "template <class T, class U> concept C = true;
         template <class X, C<decltype([](X) { })> auto V = 3> int f(X);",
        1,
    ),
    (
        "argument",
        "template <auto V> struct W { };
         template <class X, W<[](X) { }> V = {}> int f(X);",
        1,
    ),
    ("default argument beside", "template <decltype([] { }) V = [] { }, auto W = [] { }> int f();", 3),
    (
        "template template parameter's own",
        "template <template <class Y, decltype([](Y) { }) V> class T> int f();",
        1,
    ),
    (
        "generic lambda's own",
        "auto g = []<class X, decltype([](X) { return 1; }) V = {}>(X) { return call(V); };",
        2,
    ),
    (
        "one parameter in another's type",
        "template <class X, decltype([]<class Y, decltype([](Y) { }) W = {}>(Y) { }) V = {}> int f(X);",
        2,
    ),
];

/// Parses `src` as C++20 without a diagnostic and gives it to `f`.
fn with_ast<R>(src: &str, f: impl FnOnce(&mut Ast, &SourceManager) -> R) -> R {
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: kiln_lex::Std::Cxx20, ..ParseOptions::default() };
    let mut ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "{src}\n{diags:?}");
    f(&mut ast, &sm)
}

fn key_names<'a>(ast: &'a Ast, sm: &'a SourceManager) -> AstNames<'a> {
    AstNames { subst_key_args: true, basename_locations: true, ..AstNames::for_keys(ast, sm) }
}

/// The closures of `ast` in source order.
fn closures(ast: &Ast) -> Vec<DeclId> {
    ast.decls.ids().filter(|&d| ast.closure_lambda(d).is_some() && ast.first(d) == d).collect()
}

fn names_of(src: &str) -> Vec<String> {
    with_ast(src, |ast, sm| {
        let names = key_names(ast, sm);
        closures(ast).iter().map(|&d| names.decl_key(d)).collect()
    })
}

#[test]
fn every_closure_of_a_parameter_has_a_name_of_its_own() {
    for &(what, src, n) in SHAPES {
        let names = names_of(&format!("{HEAD}{src}\n"));
        assert_eq!(names.len(), n, "{what}: {names:#?}");
        for (i, a) in names.iter().enumerate() {
            assert!(!names[..i].contains(a), "{what}: {names:#?}");
        }
    }
}

/// A name is the same wherever the naming begins: the parameter first, its
/// closure first, or a function whose head has both.
#[test]
fn the_name_of_a_closure_does_not_depend_on_where_naming_begins() {
    let own = "value-parameter-0-0@t.cpp:1:28::(lambda #1)";
    let head = format!("(decltype((enclosing function)::{own}))value-parameter-0-0");
    let src = "template <decltype([] { }) V = {}> void f();\n";
    with_ast(src, |ast, sm| {
        let names = key_names(ast, sm);
        let closure = names.decl_key(closures(ast)[0]);
        let v = ast
            .decls
            .ids()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm)
            .unwrap();
        let mut parameter = String::new();
        names.write_name(v, &mut parameter);
        assert_eq!(closure, format!("f() -> void template<{head}>::{own}"));
        assert_eq!(parameter, format!("(decltype({closure}))value-parameter-0-0"));
    });
}

/// `X<X<...>::In>::In`: every level is named inside the scope of the next.
/// That is no cycle however deep it is.
#[test]
fn deep_nesting_is_no_cycle() {
    let src = "\
template <class T, const decltype([](T) { }) *V = nullptr> struct X { struct In { }; };
template <int N> struct D { using t = typename X<typename D<N - 1>::t>::In; };
template <> struct D<0> { using t = int; };
D<200>::t v;
";
    // As the driver's job threads have it.
    let run = || {
        with_ast(src, |ast, sm| {
            let v = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Var).unwrap();
            key_names(ast, sm).type_key(ast.decls.get(v).ty().unwrap())
        })
    };
    let key = std::thread::Builder::new().stack_size(1 << 30).spawn(run).unwrap().join().unwrap();
    assert_eq!(key.matches("::In").count(), 200, "{} bytes", key.len());
}

/// A cycle that no rule ends is reported with the declaration's position,
/// not by an exhausted stack. No program makes one: here a variable whose
/// template argument is a closure's type is made that closure's owner.
#[test]
fn a_cycle_is_an_internal_error_with_a_position() {
    let src = "auto c = [] { };\ntemplate <class T> int v = 0;\nint a = v<decltype(c)>;\n";
    with_ast(src, |ast, sm| {
        let closure = closures(ast)[0];
        let spec = ast
            .decls
            .ids()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Var && ast.spec_info(d).is_some())
            .unwrap();
        assert_eq!(key_names(ast, sm).decl_key(spec), "v<c::(lambda #1)>");
        ast.set_closure_owner(closure, spec);
        let ast = &*ast;
        let e = std::panic::catch_unwind(AssertUnwindSafe(|| key_names(ast, sm).decl_key(closure)))
            .unwrap_err();
        let message = e.downcast_ref::<String>().unwrap();
        assert!(message.contains("the key name of "), "{message}");
        assert!(message.contains("t.cpp:1:10") && message.contains("contains itself"), "{message}");
    });
}
