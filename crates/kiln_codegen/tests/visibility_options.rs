//! The public visibility options adapter (spec/codegen.md §8, WP-3997).
use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_ast::visibility::{Visibility as AstVisibility, VisibilityOptions, VisibilityQuery};
use kiln_codegen::{CodegenOptions, emit, visibility_options};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_llvm::Visibility;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::{SourceManager, symbol::Interner};

#[test]
fn public_visibility_options_match_codegen() {
    let sm = SourceManager::new();
    let file = sm
        .add_virtual(
            "visibility.cpp",
            "inline int inlined() { return 1; }
             int normal() { return inlined(); }
             struct Widget { virtual int value(); };
             int Widget::value() { return normal(); }"
                .to_owned(),
        )
        .expect("source");
    let interner = Arc::new(Interner::new());
    let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &diags,
        target.clone(),
        &ParseOptions::default(),
        ConstexprLimits::default(),
    );
    assert_eq!(diags.error_count(), 0);
    let decl = |name| {
        tu.ast
            .decls
            .ids()
            .find(|&d| {
                tu.ast.decls.get(d).name().as_ident().is_some_and(|id| interner.as_str(id) == name)
            })
            .unwrap()
    };
    let (normal, inlined, widget) = (decl("normal"), decl("inlined"), decl("Widget"));
    let llvm_visibility = |v| match v {
        AstVisibility::Default => Visibility::Default,
        AstVisibility::Hidden => Visibility::Hidden,
        AstVisibility::Protected => Visibility::Protected,
    };
    for (value, ty, inlines_hidden, clang_compat) in [
        (AstVisibility::Hidden, AstVisibility::Hidden, false, 19),
        (AstVisibility::Default, AstVisibility::Default, true, 22),
        (AstVisibility::Hidden, AstVisibility::Default, false, 19),
        (AstVisibility::Protected, AstVisibility::Protected, false, 19),
    ] {
        let opts = CodegenOptions {
            visibility: llvm_visibility(value),
            type_visibility: llvm_visibility(ty),
            inlines_hidden,
            clang_compat,
            ..CodegenOptions::default()
        };
        assert_eq!(
            visibility_options(&opts),
            VisibilityOptions { value, ty, inlines_hidden, clang_compat },
        );
        let module = emit(&mut tu.ast, &mut tu.oven, &target, &opts).expect("lowering");
        let query = VisibilityQuery::new(&tu.ast, visibility_options(&opts));
        for (id, name) in [(normal, "_Z6normalv"), (inlined, "_Z7inlinedv")] {
            let (_, func) = module.functions().find(|(_, f)| f.name() == name).unwrap();
            assert_eq!(llvm_visibility(query.value_lv(id).vis), func.visibility);
        }
        let vtable = module
            .global_ids()
            .map(|id| module.global(id))
            .find(|g| g.name() == "_ZTV6Widget")
            .unwrap();
        assert_eq!(llvm_visibility(query.class_lv(widget).vis), vtable.visibility);
    }
}
