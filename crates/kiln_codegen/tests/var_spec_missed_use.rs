//! A use of a variable template specialization that Sema missed (WP-5674).
//!
//! Sema instantiates the definition of each specialization the unit uses,
//! and no known program makes code generation refer to one it did not. The
//! guards for that case, [`is_declared_only_var_spec`] in `emit_global_var`,
//! `instantiated_var_def` and `tls_var_def`, are tested on an AST made for
//! it: an explicit instantiation declaration, used but not defined here, is
//! turned into an implicit instantiation. The variable must stay an external
//! symbol, so that the link fails, and not become an empty weak definition
//! that reads zero.
//!
//! [`is_declared_only_var_spec`]: kiln_ast::Ast::is_declared_only_var_spec

use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_ast::DeclId;
use kiln_ast::templates::SpecKind;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The IR of `src`, its explicit instantiation declarations of variables
/// made implicit instantiations; there must be one.
fn ir(src: &str) -> String {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::AArch64);
    let options = ParseOptions::default();
    let limits = ConstexprLimits::default();
    let mut tu = parse_tu(&sm, &interner, file, &engine, target.clone(), &options, limits);
    let errors: Vec<_> = sink.take().into_iter().filter(|d| d.level >= Level::Error).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let missed: Vec<(DeclId, u32)> = tu
        .ast
        .decls
        .ids()
        .filter(|&d| tu.ast.decls.var(d).is_some())
        .filter_map(|d| Some((d, tu.ast.spec_info(d)?)))
        .filter(|(_, (_, s))| s.kind == SpecKind::ExplicitInstantiationDeclaration)
        .map(|(d, (i, _))| (d, i))
        .collect();
    assert!(!missed.is_empty());
    for (d, i) in missed {
        assert!(tu.ast.decls.var(d).is_some_and(|v| v.init.is_none()));
        tu.ast.templates.update_spec(i, |s| s.kind = SpecKind::ImplicitInstantiation);
    }
    let options = CodegenOptions { exceptions: true, ..CodegenOptions::default() };
    emit(&mut tu.ast, &mut tu.oven, &target, &options).expect("codegen").to_string()
}

/// The line of `ir` that introduces global `name`.
fn global<'a>(ir: &'a str, name: &str) -> &'a str {
    let start = format!("@{name} = ");
    ir.lines().find(|l| l.starts_with(&start)).unwrap_or_else(|| panic!("no {name} in\n{ir}"))
}

const C: &str = "struct C { int id; C(); ~C(); };\n";

/// `emit_global_var`: a namespace-scope specialization is among the
/// deferred definitions of its namespace.
#[test]
fn namespace_scope() {
    let ir = ir(&format!(
        "{C}template<int I> C v;\nextern template C v<4>;\nint use() {{ return v<4>.id; }}\n"
    ));
    assert!(global(&ir, "_Z1vILi4EE").contains(" = external global "), "{ir}");
    assert!(!ir.contains("_ZGV1vILi4EE"), "{ir}");
}

/// `instantiated_var_def`: a specialization of a static data member template
/// is defined at its use.
#[test]
fn static_data_member() {
    let ir = ir(&format!(
        "{C}struct M {{ template<class T> static T m; }};\ntemplate<class T> T M::m;\n\
         extern template C M::m<C>;\nint use() {{ return M::m<C>.id; }}\n"
    ));
    assert!(global(&ir, "_ZN1M1mI1CEE").contains(" = external global "), "{ir}");
    assert!(!ir.contains("_ZGVN1M1mI1CEE"), "{ir}");
}

/// `tls_var_def`: the wrapper of a `thread_local` specialization defined
/// elsewhere calls the initialization function if there is one.
#[test]
fn thread_local_variable() {
    let ir = ir(&format!(
        "{C}template<int I> thread_local C t;\nextern template thread_local C t<4>;\n\
         int use() {{ return t<4>.id; }}\n"
    ));
    assert!(global(&ir, "_Z1tILi4EE").contains(" = external thread_local global "), "{ir}");
    assert!(ir.contains("declare extern_weak void @_ZTH1tILi4EE()"), "{ir}");
}
