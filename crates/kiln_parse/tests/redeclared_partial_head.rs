//! Per-declaration heads and arguments-as-written of redeclared partial
//! specializations, from source and across a C++20 module image
//! (spec/ast.md §8.3, spec/sema-templates.md §4.4; WP-3740).

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::types::ArgView;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const SHAPES: &str = "\
@constexpr int g(int x) { return x; }
@char f(int);
@template <class T, int N> struct P { static constexpr int v = 0; };
template <class T1> requires (sizeof(f(T1())) == 1) struct P<T1*, g(1)>;
@template <class T, int N> constexpr int V = 0;
template <class U1> requires (sizeof(f(U1())) == 1) extern const int V<U1*, g(2)>;
@long f(long);
template <class T2> requires (sizeof(f(T2())) == 1) struct P<T2*, g(1)> { static constexpr int v = 1; };
template <class U2> requires (sizeof(f(U2())) == 1) constexpr int V<U2*, g(2)> = 1;
";

const CHECK: &str = "\
static_assert(P<long*, 1>::v == 0);
static_assert(P<int*, 1>::v == 1);
static_assert(V<long*, 2> == 0);
static_assert(V<int*, 2> == 1);
";

fn shapes(export: bool) -> String {
    SHAPES.replace('@', if export { "export " } else { "" })
}

fn parse(
    src: &str,
    record: bool,
    files: Vec<(String, std::path::PathBuf)>,
) -> (kiln_parse::ParsedTu, Option<kiln_pp::bmi::Capsule>, Vec<Option<String>>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cppm", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, record_image: record, ..ParseOptions::default() };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    ppo.modules = Some(kiln_pp::ModuleOptions {
        build: "test".to_owned(),
        module_files: files,
        record,
        image: true,
        ..kiln_pp::ModuleOptions::default()
    });
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, mut pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    let diags: Vec<String> = sink.take().into_iter().map(|d| d.message).collect();
    assert!(diags.is_empty(), "{diags:?}");
    let imports = pp.image_imports().iter().map(|i| i.replayed.clone()).collect();
    (tu, pp.take_capsule(), imports)
}

fn partial_decls(ast: &Ast, name: &str, kind: DeclKind) -> Vec<DeclId> {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == kind
                && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                && ast.partial_spec_info(d).is_some()
        })
        .collect()
}

fn first_unresolved_count(ast: &Ast, e: ExprId) -> Option<usize> {
    if ast.exprs.get(e).kind() == ExprKind::UnresolvedLookupExpr {
        return Some(ast.unresolved_decls(e).len());
    }
    for c in ast.exprs.children(e, &ast.lists) {
        if let Some(n) = first_unresolved_count(ast, c) {
            return Some(n);
        }
    }
    None
}

fn describe_partials(ast: &Ast, name: &str, kind: DeclKind) -> Vec<(String, usize, bool)> {
    let ds = partial_decls(ast, name, kind);
    assert_eq!(ds.len(), 2, "expected 2 partial specialization declarations for {name}");
    assert_eq!(ast.first(ds[1]), ds[0]);
    assert_eq!(ast.prev(ds[1]), Some(ds[0]));
    assert_eq!(ast.latest(ds[0]), ds[1]);
    ds.into_iter()
        .map(|d| {
            let (_, info) = ast.partial_spec_info(d).expect("partial spec info");
            let list = *ast.templates.param_list(info.params);
            let p0 = ast.lists.iter::<DeclId>(list.params).next().expect("param");
            let pname = ast
                .decls
                .get(p0)
                .name()
                .as_ident()
                .map(|s| ast.symbols().as_str(s).to_owned())
                .unwrap_or_default();
            let req = list.requires.expect("requires clause");
            let overloads = first_unresolved_count(ast, req).expect("unresolved lookup of f");
            let has_written_expr = ast
                .templates
                .args_as_written(d)
                .is_some_and(|w| matches!(ast.types.args(w)[1].view(), ArgView::Expr { .. }));
            (pname, overloads, has_written_expr)
        })
        .collect()
}

/// For each partial specialization declaration of `name`: its first
/// template parameter, the parameter named by the written `X*` argument,
/// and the written second argument's expression.
fn written_args_per_decl(ast: &Ast, name: &str, kind: DeclKind) -> Vec<(DeclId, DeclId, ExprId)> {
    use kiln_ast::types::TypeView;
    partial_decls(ast, name, kind)
        .into_iter()
        .map(|d| {
            let (_, info) = ast.partial_spec_info(d).expect("partial spec info");
            let list = *ast.templates.param_list(info.params);
            let p0 = ast.lists.iter::<DeclId>(list.params).next().expect("param");
            let w = ast.templates.args_as_written(d).expect("args as written");
            let args = ast.types.args(w);
            let ArgView::Type(t) = args[0].view() else { panic!("{name}: arg 0 not a type") };
            let pointee = ast.types.pointee_sugared(t).expect("written pointer");
            let TypeView::TemplateTypeParm(named) = ast.types.view(pointee.ty()) else {
                panic!("{name}: arg 0 pointee not a template type parameter")
            };
            let ArgView::Expr { expr, .. } = args[1].view() else {
                panic!("{name}: arg 1 not an expression")
            };
            (p0, named, expr)
        })
        .collect()
}

/// Each redeclaration's `args_as_written` is its own: the definition's
/// written arguments name the definition's parameters and are the
/// expressions written in the definition, not the forward declaration's.
#[test]
fn redeclared_partial_specializations_keep_per_decl_written_args() {
    let src = format!("{}{CHECK}", shapes(false));
    let (tu, _, _) = parse(&src, false, Vec::new());
    let ast = &tu.ast;
    for (name, kind) in [("P", DeclKind::CXXRecord), ("V", DeclKind::Var)] {
        let ds = partial_decls(ast, name, kind);
        let w = written_args_per_decl(ast, name, kind);
        assert_eq!(w.len(), 2, "{name}");
        for (i, &(p0, named, _)) in w.iter().enumerate() {
            assert_eq!(named, p0, "{name} decl {i}: written `X*` names its own parameter");
        }
        assert_ne!(w[0].2, w[1].2, "{name}: written arg 1 expressions are distinct nodes");
        let (d0, e0) = (ast.decls.get(ds[0]).loc(), ast.exprs.get(w[0].2).loc());
        let (d1, e1) = (ast.decls.get(ds[1]).loc(), ast.exprs.get(w[1].2).loc());
        assert!(
            d0 <= e0 && e0 < d1 && d1 <= e1,
            "{name}: each written arg is in its own declaration"
        );
    }
}

#[test]
fn redeclared_partial_specializations_keep_per_decl_heads_from_source() {
    let src = format!("{}{CHECK}", shapes(false));
    let (tu, _, _) = parse(&src, false, Vec::new());
    let ps = describe_partials(&tu.ast, "P", DeclKind::CXXRecord);
    assert_eq!(ps, vec![("T1".to_owned(), 1, true), ("T2".to_owned(), 2, true)]);
    let p_decls = partial_decls(&tu.ast, "P", DeclKind::CXXRecord);
    assert_eq!(tu.ast.definition(p_decls[0]), Some(p_decls[1]));

    let vs = describe_partials(&tu.ast, "V", DeclKind::Var);
    assert_eq!(vs, vec![("U1".to_owned(), 1, true), ("U2".to_owned(), 2, true)]);
}

#[test]
fn redeclared_partial_specializations_round_trip_through_module_image() {
    let dir = std::env::temp_dir().join(format!("kiln-wp3740-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bmi = dir.join("m.kbm");

    let iface = format!("export module m;\n{}", shapes(true));
    let (tu, cap, _) = parse(&iface, true, Vec::new());
    let image = tu.image.expect("an image");
    assert_eq!(image.fallback, None, "redeclared partial specializations must be carried in BMI");
    let mut cap = cap.expect("capsule");
    cap.sections
        .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).unwrap();

    let user = format!("import m;\n{CHECK}");
    let (tu, _, imports) = parse(&user, false, vec![("m".to_owned(), bmi)]);
    assert_eq!(imports, vec![None], "module import must use image without replay");

    let ps = describe_partials(&tu.ast, "P", DeclKind::CXXRecord);
    assert_eq!(ps, vec![("T1".to_owned(), 1, true), ("T2".to_owned(), 2, true)]);
    let p_decls = partial_decls(&tu.ast, "P", DeclKind::CXXRecord);
    assert_eq!(tu.ast.definition(p_decls[0]), Some(p_decls[1]));

    let vs = describe_partials(&tu.ast, "V", DeclKind::Var);
    assert_eq!(vs, vec![("U1".to_owned(), 1, true), ("U2".to_owned(), 2, true)]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn redeclared_partial_specializations_round_trip_through_pch_snapshot() {
    let src = format!("{}{CHECK}", shapes(false));
    let (tu, _, _) = parse(&src, false, Vec::new());
    let bytes = kiln_snap::to_bytes(&tu.ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("the snapshot decodes");

    let ps = describe_partials(&restored, "P", DeclKind::CXXRecord);
    assert_eq!(ps, vec![("T1".to_owned(), 1, true), ("T2".to_owned(), 2, true)]);
    let p_decls = partial_decls(&restored, "P", DeclKind::CXXRecord);
    assert_eq!(restored.definition(p_decls[0]), Some(p_decls[1]));

    let vs = describe_partials(&restored, "V", DeclKind::Var);
    assert_eq!(vs, vec![("U1".to_owned(), 1, true), ("U2".to_owned(), 2, true)]);
}
