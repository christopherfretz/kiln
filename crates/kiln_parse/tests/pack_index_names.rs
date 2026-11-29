//! Pack-indexing expression and type name printing (WP-3767):
//! `AstNames::expr` and `DiagNames` print `PackIndexingExpr` (both dependent
//! patterns and substituted elements) as `pack...[index]`, matching clang 22,
//! without panicking.

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::diag_names::DiagNames;
use kiln_ast::dump::{AstNames, DumpOptions, dump_to_string};
use kiln_ast::types::{PrintOptions, print_type};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_cpp26(src: &str) -> (Ast, SourceManager, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx26, clang_compat: 22, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    drop(engine);
    let diags: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    (tu.ast, sm, diags)
}

fn find_fns(ast: &Ast, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod)
                && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

#[test]
fn print_every_decl_name_with_pack_indexing() {
    let src = "\
template<class... Ts> auto g(Ts... ts) -> decltype(ts...[0]);
template<class... Ts> auto h(Ts... ts) -> Ts...[0];
template<int I, class... Ts> auto k(Ts... ts) -> decltype(ts...[I]);
template<class... Ts> requires (sizeof(Ts...[0]) > 0) auto r(Ts... ts) -> decltype(ts...[0]);
template<class... Ts> struct S {
    auto m(Ts... ts) -> decltype(ts...[0]);
};
template<int... I> auto pa() -> decltype(I...[0]);

int x1 = g(1, 2.0);
int x2 = h(1, 2.0);
int x3 = k<0>(1, 2.0);
int x4 = r(1, 2.0);
int x5 = S<int, double>{}.m(1, 2.0);
int x6 = pa<3, 4>();
";
    let (ast, sm, diags) = parse_cpp26(src);
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

    let ast_names = AstNames::new(&ast);
    let key_names = AstNames::for_keys(&ast, &sm);
    let diag_names = DiagNames::new(&ast, Some(&sm), 22);

    // Every declaration's name, key, filter name, and type must print without panicking.
    for d in ast.decls.ids() {
        let _ = key_names.decl_key(d);
        let mut qn = String::new();
        ast_names.write_qualified_name(d, &mut qn);
        let mut flt = String::new();
        ast_names.write_filter_name(d, None, &mut flt);
        if let Some(ty) = ast.decls.get(d).ty() {
            let _ = key_names.type_key(ty);
            let _ = print_type(&ast.types, &ast_names, ty, PrintOptions::SUGARED);
            let _ = print_type(&ast.types, &diag_names, ty, PrintOptions::SUGARED);
            let _ = print_type(&ast.types, &diag_names, ty, PrintOptions::CANONICAL);
        }
    }

    // Full AST dump must succeed without panicking and include the clang-22 spellings.
    let dump = dump_to_string(&ast, &DumpOptions::default());
    assert!(dump.contains("g 'auto (Ts...) -> decltype(ts...[0])'"), "{dump}");
    assert!(dump.contains("h 'auto (Ts...) -> Ts...[0]'"), "{dump}");
    assert!(dump.contains("k 'auto (Ts...) -> decltype(ts...[I])'"), "{dump}");
    assert!(dump.contains("r 'auto (Ts...) -> decltype(ts...[0])'"), "{dump}");
    assert!(dump.contains("m 'auto (Ts...) -> decltype(ts...[0])'"), "{dump}");
    assert!(dump.contains("pa 'auto () -> decltype(I...[0])'"), "{dump}");

    // Check exact sugared types on both patterns and instantiations against clang 22.
    let fn_types = |name: &str| -> Vec<String> {
        find_fns(&ast, name)
            .into_iter()
            .map(|d| {
                let ty = ast.decls.get(d).ty().expect("function type");
                print_type(&ast.types, &ast_names, ty, PrintOptions::SUGARED)
            })
            .collect()
    };
    assert_eq!(
        fn_types("g"),
        vec!["auto (Ts...) -> decltype(ts...[0])", "auto (int, double) -> decltype(ts...[0])",]
    );
    assert_eq!(fn_types("h"), vec!["auto (Ts...) -> Ts...[0]", "auto (int, double) -> int",]);
    assert_eq!(
        fn_types("k"),
        vec!["auto (Ts...) -> decltype(ts...[I])", "auto (int, double) -> decltype(ts...[0])",]
    );
    assert_eq!(
        fn_types("r"),
        vec!["auto (Ts...) -> decltype(ts...[0])", "auto (int, double) -> decltype(ts...[0])",]
    );
    assert_eq!(
        fn_types("m"),
        vec!["auto (Ts...) -> decltype(ts...[0])", "auto (int, double) -> decltype(ts...[0])",]
    );
    assert_eq!(
        fn_types("pa"),
        vec!["auto () -> decltype(I...[0])", "auto () -> decltype(I...[0])",]
    );
}

#[test]
fn diagnostics_naming_pack_indexing_do_not_panic() {
    let src = "\
template<class... Ts> auto g(Ts... ts) -> decltype(ts...[0]);
template<class... Ts> auto h(Ts... ts) -> Ts...[0];
template<int I, class... Ts> auto k(Ts... ts) -> decltype(ts...[I]);
template<class... Ts> requires (sizeof(Ts...[0]) > 0) auto r(Ts... ts) -> decltype(ts...[0]);
template<class... Ts> struct S {
    auto m(Ts... ts) -> decltype(ts...[0]);
};

void trigger() {
    g();
    h();
    k<0>();
    r();
    S<int, double> s;
    s.m();
    auto p1 = &g<int, double>;
    auto p3 = &k<0, int, double>;
    auto p4 = &r<int, double>;
    auto p5 = &S<int, double>::m;
    int a = p1;
    int c = p3;
    int d = p4;
    int e = p5;
}
";
    let (ast, sm, diags) = parse_cpp26(src);
    assert!(!diags.is_empty(), "expected diagnostics for invalid calls and initializations");
    assert!(
        diags.iter().any(|m| m.contains("decltype(ts...[0])")),
        "expected diagnostic naming decltype(ts...[0]), got: {diags:?}"
    );

    // Printing every declaration after error recovery must also not panic.
    let key_names = AstNames::for_keys(&ast, &sm);
    for d in ast.decls.ids() {
        let _ = key_names.decl_key(d);
    }
}

#[test]
fn dump_ast_golden_matches() {
    let cpp =
        include_str!("../../../tests/conformance/expr.prim.pack.index/pack-index-dump-ast.cpp");
    let (ast, sm, diags) = parse_cpp26(cpp);
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    let dump = dump_to_string(&ast, &DumpOptions { sources: Some(&sm), ..DumpOptions::default() });
    let expected = include_str!(
        "../../../tests/conformance/expr.prim.pack.index/pack-index-dump-ast.cpp.expected"
    );
    assert_eq!(dump, expected);
}
