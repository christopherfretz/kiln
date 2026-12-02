//! Parameter annotations on the first written function specialization.

use std::sync::Arc;

use kiln_ast::annot::AnnId;
use kiln_ast::consts::Scalar;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn annotations(ast: &Ast, d: DeclId) -> Vec<i128> {
    ast.lists
        .iter::<AnnId>(ast.annots.of_decl(d))
        .map(|a| {
            let node = ast.annots.get(a);
            assert_eq!(node.decl, d);
            match ast.consts.scalar(node.value.expect("a frozen annotation")) {
                Some(Scalar::Int { bits, .. }) => bits.to_i128().expect("an integer annotation"),
                value => panic!("expected an integer annotation, got {value:?}"),
            }
        })
        .collect()
}

#[test]
fn written_specialization_parameter_annotations_inherit_in_order() {
    let src = r"
template<class T> [[=90]] int eager([[=6]] T) { return 0; }
using Earlier = decltype(eager(1));
template<> int eager<int>(int a) { return a; }
template<> [[=8]] int eager<char>([[=7]] char a) { return a; }

template<class T> [[=80 + sizeof(T)]] int lazy([[=sizeof(T)]] T) { return 0; }
template<> [[=9]] int lazy<short>([[=11]] short a) { return a; }
int use() { return lazy(short{}); }
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("spec.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let diags = sink.take();
    assert!(diags.is_empty(), "{diags:?}");

    let ast = &tu.ast;
    let found: Vec<_> = ast
        .decls
        .members(ast.tu)
        .filter(|&f| {
            ast.spec_info(f).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        })
        .map(|f| {
            let params = ast.decls.function(f).expect("a function specialization").params;
            let p = ast.lists.at::<DeclId>(params, 0).expect("the parameter");
            (annotations(ast, f), annotations(ast, p))
        })
        .collect();
    assert_eq!(found, [(vec![], vec![6]), (vec![8], vec![6, 7]), (vec![9], vec![2, 11])]);
}
