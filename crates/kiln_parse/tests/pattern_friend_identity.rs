//! The entity a friend declaration of a templated class's pattern declares
//! (spec/ast.md §4.4 "Friend declarations"; WP-5134). A tooling client keys
//! an entity by its first declaration (`Ast::first`): every written
//! declaration of one entity, the friend in a class template's pattern
//! included, has one key.

use std::collections::BTreeSet;
use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::types::TypeNames;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Unit {
    ast: Ast,
    sm: SourceManager,
}

/// `src` (which must compile without errors) at `-fclang-compat=compat`.
fn unit(src: &str, compat: u32) -> Unit {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
    let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let errors: Vec<String> = sink
        .take()
        .iter()
        .filter(|d| d.level >= Level::Error)
        .map(|d| d.message.clone())
        .collect();
    assert!(errors.is_empty(), "compat {compat}: unexpected errors: {errors:?}");
    drop(engine);
    Unit { ast, sm }
}

fn name_of(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_decl_name(d, false, &mut s);
    s
}

fn pos(u: &Unit, d: DeclId) -> String {
    let lc = u.sm.line_col(u.ast.decls.get(d).loc()).expect("a written location");
    format!("{}:{}", lc.line, lc.col)
}

/// Whether `d` is a declaration the source wrote: not an instantiation, nor
/// a member of a class template specialization.
fn written(ast: &Ast, d: DeclId) -> bool {
    ast.instantiated_from(d).is_none()
        && ast.decls.lexical_ctx(d).is_none_or(|l| {
            ast.decls.get(l).kind() != DeclKind::ClassTemplateSpecialization
                && ast.instantiated_from(l).is_none()
        })
}

/// The written declarations named `name` that declare a class template, a
/// function template or a function: `(position, key)`, the key being the
/// position of the entity's first declaration.
fn decls_named(u: &Unit, name: &str) -> Vec<(String, String)> {
    u.ast
        .decls
        .ids()
        .filter(|&d| {
            matches!(
                u.ast.decls.get(d).kind(),
                DeclKind::ClassTemplate | DeclKind::FunctionTemplate | DeclKind::Function
            // A function template's pattern shares its template's key.
            ) && u.ast.described_template(d).is_none()
                && written(&u.ast, d)
                && name_of(&u.ast, d).rsplit("::").next() == Some(name)
        })
        .map(|d| (pos(u, d), pos(u, u.ast.first(d))))
        .collect()
}

/// The distinct keys of the written declarations named `name`.
fn keys(u: &Unit, name: &str) -> BTreeSet<String> {
    decls_named(u, name).into_iter().map(|(_, k)| k).collect()
}

const REPRO: &str = "\
template <class T> class Expected { template <class U> friend class Expected; };
Expected<int> e;
";

/// Reduced from real code: a class template befriending every
/// specialization of itself. Before WP-5134 its friend was a second entity.
#[test]
fn self_befriending_template_has_two_keys_before_the_fix() {
    for compat in [19, 22] {
        let u = unit(REPRO, compat);
        let decls = decls_named(&u, "Expected");
        assert_eq!(decls.len(), 2, "compat {compat}: {decls:?}");
        assert_eq!(
            keys(&u, "Expected"),
            BTreeSet::from(["1:26".to_owned(), "1:69".to_owned()]),
            "compat {compat}: {decls:?}"
        );
    }
}
