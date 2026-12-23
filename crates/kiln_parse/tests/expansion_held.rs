//! What an expansion statement leaves in the arena (WP-5619; spec/sema.md
//! §7.6a, spec/ast.md §5.1): every variable sema made for it either is
//! declared by the statement's code or has no initializer, through every
//! accessor.

use std::collections::BTreeMap;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::builder::AstBuilder;
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::expr::{ExprFlags, NonOdrUse};
use kiln_ast::held::HeldVarFault;
use kiln_ast::ids::DeclId;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

struct Shape {
    name: &'static str,
    src: &'static str,
    vars: &'static str,
}

const SHAPES: &[Shape] = include!("expansion_held/shapes.rs");

/// The AST of `src` in C++26 at `-fclang-compat=level`, and its errors.
fn parse(src: &str, level: u32) -> (Ast, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: level, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions { std: Std::Cxx26, clang_compat: level, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let errors = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    (tu.ast, errors)
}

/// `NAME I+N` for every variable sema made in a function, and a check that
/// one without an initializer has none through any accessor.
fn made(ast: &Ast) -> String {
    let mut n: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if node.kind() != DeclKind::Var
            || !ast.decls.var_is_synthesized(d)
            || node.ctx().is_none_or(|c| ast.decls.function(c).is_none())
        {
            continue;
        }
        let name = node.name().as_ident().map_or("[]", |s| ast.symbols().as_str(s)).to_owned();
        let v = ast.decls.var(d).expect("a variable");
        let c = n.entry(name.clone()).or_default();
        if v.init.is_some() {
            c.0 += 1;
            continue;
        }
        c.1 += 1;
        assert_eq!(v.eval.state(), VarEvalState::NotEvaluated, "{name}");
        assert!(!v.spec.is_constexpr(), "{name}");
        assert_eq!(ast.static_init_fact(d), None, "{name}");
    }
    n.iter().map(|(k, (i, u))| format!("{k} {i}+{u}")).collect::<Vec<_>>().join(", ")
}

#[test]
fn every_shape_retires_what_no_statement_declares() {
    let mut wrong = String::new();
    for level in [22, 19] {
        for s in SHAPES {
            let (ast, errors) = parse(s.src, level);
            assert!(errors.is_empty(), "{} at {level}: {errors:?}", s.name);
            let got = made(&ast);
            if got != s.vars {
                wrong += &format!("{} at {level}: {got:?}, expected {:?}\n", s.name, s.vars);
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn an_erroneous_statement_retires_everything_it_built() {
    // A count that fails; a range whose `end` is not constant; structured
    // bindings that are not constant or cannot be formed.
    let mut wrong = String::new();
    for (src, vars) in [
        (
            "struct It { const int *p; constexpr int operator*() const { return *p; }
               constexpr It &operator++() { ++p; return *this; }
               constexpr It operator+(long n) const { return n > 1 ? throw 1 : It{p + n}; }
               constexpr long operator-(It o) const { return p - o.p; }
               constexpr bool operator!=(It o) const { return p != o.p; } };
             struct R { int d[3]; constexpr It begin() const { return {d}; }
               constexpr It end() const { return {d + 3}; } }; constexpr R gr{{3, 4, 5}};
             void f() { template for (constexpr int v : gr) {} }",
            "__b 0+1, __begin 0+1, __end 0+1, __idx 0+1, __iter 0+3, __range 0+1",
        ),
        (
            "struct R { int d[2]; constexpr const int *begin() const { return d; }
               const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
             void f() { template for (constexpr int v : gr) {} }",
            "__begin 0+1, __end 0+1, __range 0+1",
        ),
        // The statement stands (its elements are erroneous) and declares the
        // second attempt.
        ("struct P { int a, b; }; void f(P p) { template for (constexpr int v : p) {} }", "[] 1+1"),
        (
            "struct P { int a, b; };
             void f() { static P *q; template for (constexpr int v : *q) {} }",
            "[] 0+2",
        ),
        (
            "class E { int a, b; }; extern E e;
             void f() { template for (constexpr int v : e) {} }",
            "[] 0+2",
        ),
    ] {
        let (ast, errors) = parse(src, 22);
        assert!(!errors.is_empty(), "{src}");
        let got = made(&ast);
        if got != vars {
            wrong += &format!("{got:?}, expected {vars:?}: {src}\n");
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// `KILN_VERIFY_HELD_VARS` (spec/ast.md §5.1): no fault in any shape, and
/// one for each way to break the contract.
#[test]
fn the_held_variable_check_reports_both_sides() {
    for s in SHAPES {
        let (ast, _) = parse(s.src, 22);
        assert_eq!(ast.held_var_faults(), [], "{}", s.name);
    }
    let (mut ast, _) = parse(
        "struct R { int d[2]; constexpr const int *begin() const { return d; }
           constexpr const int *end() const { return d + 2; } };
         extern const int *g; constexpr R r{{1, 2}};
         void f() { template for (constexpr int v : r) {} }",
        22,
    );
    assert_eq!(ast.held_var_faults(), []);
    let named = |ast: &Ast, name: &str| {
        let is = |&d: &DeclId| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        };
        ast.decls.ids().find(is).expect(name)
    };
    let (g, end) = (named(&ast, "g"), named(&ast, "__end"));
    let ty = ast.decls.get(end).ty().expect("a type");
    let mut b = AstBuilder::new(&mut ast);
    let r = b.decl_ref(end, ty, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
    ast.decls.set_init(g, r).expect("no initializer yet");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::NamedBy(end, r)]);
    let begin = ast.decls.var(named(&ast, "__begin")).and_then(|v| v.init).expect("declared");
    ast.decls.set_init(end, begin).expect("retired");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::Unheld(end)]);
}
