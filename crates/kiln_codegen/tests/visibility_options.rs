//! Public visibility queries and options (spec/ast.md §29.3, spec/codegen.md §8).
use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_ast::visibility::{Lv, Visibility as AstVisibility, VisibilityOptions, VisibilityQuery};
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
    let inactive = VisibilityQuery::new(&tu.ast, VisibilityOptions::default());
    assert!(!inactive.active());
    for d in tu.ast.decls.ids() {
        let lv = inactive.lv(d);
        assert_eq!(lv, Lv { vis: AstVisibility::Default, explicit: false });
        assert_eq!(lv.vis, inactive.visibility(d));
    }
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
            let lv = query.lv(id);
            assert_eq!(lv, query.value_lv(id));
            assert_eq!(llvm_visibility(lv.vis), func.visibility);
        }
        let vtable = module
            .global_ids()
            .map(|id| module.global(id))
            .find(|g| g.name() == "_ZTV6Widget")
            .unwrap();
        let lv = query.lv(widget);
        assert_eq!(lv, query.class_lv(widget));
        assert_eq!(llvm_visibility(lv.vis), vtable.visibility);
    }
}

#[test]
fn visibility_query_exposes_explicitness() {
    let sm = SourceManager::new();
    let file = sm
        .add_virtual(
            "visibility.cpp",
            r#"struct Widget {};
int value = 2;
int function() { return value; }
static int local = 3;
#pragma GCC visibility push(hidden)
int by_pragma = 4;
#pragma GCC visibility pop
[[gnu::visibility("hidden")]] int by_attr();
int by_flag();
int use_declarations() { return by_attr() + by_flag() + local; }
"#
            .to_owned(),
        )
        .unwrap();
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
    let opts = CodegenOptions {
        visibility: Visibility::Hidden,
        type_visibility: Visibility::Hidden,
        ..CodegenOptions::default()
    };
    let query = VisibilityQuery::new(&tu.ast, visibility_options(&opts));
    assert!(query.active());
    let decl = |name: &str| {
        tu.ast
            .lookup_local(tu.ast.tu, kiln_ast::names::DeclName::ident(interner.intern(name)))
            .iter()
            .next()
            .unwrap()
    };
    let hidden_by_flag = Lv { vis: AstVisibility::Hidden, explicit: false };
    let explicitly_hidden = Lv { vis: AstVisibility::Hidden, explicit: true };
    for name in ["Widget", "function", "value", "by_flag"] {
        assert_eq!(query.lv(decl(name)), hidden_by_flag, "{name}");
    }
    for name in ["by_attr", "by_pragma"] {
        assert_eq!(query.lv(decl(name)), explicitly_hidden, "{name}");
    }
    assert_eq!(query.lv(decl("local")), Lv { vis: AstVisibility::Default, explicit: false });
    for d in tu.ast.decls.ids() {
        assert_eq!(query.lv(d).vis, query.visibility(d), "{d:?}");
    }

    // Both prototypes have computed hidden visibility. Only the one
    // with explicit visibility emits a hidden declaration.
    let module = emit(&mut tu.ast, &mut tu.oven, &target, &opts).expect("lowering");
    for (name, expected) in
        [("_Z7by_attrv", Visibility::Hidden), ("_Z7by_flagv", Visibility::Default)]
    {
        let (_, f) = module.functions().find(|(_, f)| f.name() == name).unwrap();
        assert_eq!(f.visibility, expected, "{name}");
    }
}
