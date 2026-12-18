//! WP-5197: `TypeContext::alias_converted` and `alias_converted_info` carry the
//! full canonical converted argument tuple and first-default index for
//! dependent alias template specialization sites as well as non-dependent ones
//! ([temp.alias]/2, [temp.arg.general]/9, spec/ast.md §18.14.13,
//! spec/sema-templates.md §4.10), and since WP-5440 the spelled form of the
//! same positions (`AliasConvertedArgs::spelled`).

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::RawId;
use kiln_ast::consts::Scalar;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::{DeclId, QualType, TypeId};
use kiln_ast::types::{ArgView, Nns, TypeView};
use kiln_ast::written_refs::SubstKind;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_with_keys(src: &str, compat: u32) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions {
        std: Std::Cxx20,
        clang_compat: compat,
        written_refs: true,
        written_ref_keys: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "compat={compat} had parse/sema errors");
    tu.ast
}

fn find_decl(ast: &Ast, name: &str, kind: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == kind
                && ast.decls.get(d).name().as_ident().map(|s| s.as_str(ast.symbols())) == Some(name)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} `{name}`"))
}

fn template_params(ast: &Ast, tmpl: DeclId) -> Vec<DeclId> {
    let info = ast.template_info(ast.first(tmpl)).expect("template info");
    ast.lists.iter::<DeclId>(ast.templates.param_list(info.params).params).collect()
}

fn collect_alias_specs(ast: &Ast, q: QualType, target: DeclId, out: &mut Vec<TypeId>) {
    let target = ast.first(target);
    let mut stack = vec![q];
    let mut visited = kiln_source::fx::FxHashSet::default();
    while let Some(cur) = stack.pop() {
        let ty = cur.ty();
        if !visited.insert(ty) {
            continue;
        }
        match ast.types.view(ty) {
            TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                if alias && ast.types.template_decl(name).map(|d| ast.first(d)) == Some(target) {
                    out.push(ty);
                }
                for &a in ast.types.args(args) {
                    push_arg_types(ast, a, &mut stack);
                }
                if let Some(u) = underlying {
                    stack.push(u);
                }
            }
            TypeView::DependentName { nns, .. } => push_nns_types(ast, nns, &mut stack),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                push_nns_types(ast, nns, &mut stack);
                for &a in ast.types.args(args) {
                    push_arg_types(ast, a, &mut stack);
                }
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    push_nns_types(ast, n, &mut stack);
                }
                stack.push(named);
            }
            TypeView::PackExpansion { pattern: inner, .. }
            | TypeView::Pointer(inner)
            | TypeView::LValueRef(inner)
            | TypeView::RValueRef(inner)
            | TypeView::Paren(inner)
            | TypeView::Typedef { underlying: inner, .. }
            | TypeView::Using { underlying: inner, .. }
            | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => stack.push(inner),
            TypeView::Function(p) => {
                stack.push(p.ret());
                for &pt in ast.types.params(&p) {
                    stack.push(pt);
                }
            }
            _ => {}
        }
    }
}

fn push_nns_types(ast: &Ast, nns: kiln_ast::NnsId, stack: &mut Vec<QualType>) {
    match ast.types.nns_view(nns) {
        Nns::Type { prefix, ty, .. } => {
            if let Some(p) = prefix {
                push_nns_types(ast, p, stack);
            }
            stack.push(ty);
        }
        Nns::Namespace { prefix: Some(p), .. }
        | Nns::NamespaceAlias { prefix: Some(p), .. }
        | Nns::Identifier { prefix: Some(p), .. } => push_nns_types(ast, p, stack),
        _ => {}
    }
}

fn push_arg_types(ast: &Ast, a: kiln_ast::types::TemplateArg, stack: &mut Vec<QualType>) {
    match a.view() {
        ArgView::Type(t) => stack.push(t),
        ArgView::Pack(l) => {
            for &elem in ast.types.args(l) {
                push_arg_types(ast, elem, stack);
            }
        }
        _ => {}
    }
}

fn value_u128(ast: &Ast, a: kiln_ast::types::TemplateArg) -> Option<u128> {
    let ArgView::Value { value, .. } = a.view() else { return None };
    match ast.consts.scalar(value)? {
        Scalar::Int { bits, .. } => bits.to_u128(),
        _ => None,
    }
}

/// Exact 11-line reduction (reduced from downstream code): dependent alias site
/// `get_t<first, Vs>` inside both `visit_t`'s uninstantiated pattern and its
/// re-substituted `KeySpelling.root` carries the full converted argument tuple
/// (`[0UL, Vs, decltype(...), Alt<0UL, ...>::type]`, `written == 2`) whose
/// 3-argument prefix matches `get_t`'s `DefaultArg` key for parameter 3 (`T`).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks both pattern and KeySpelling.root at compat 19 and 22"
)]
fn dependent_alias_repro_matches_default_arg_key_at_pattern_and_substituted_sites() {
    let src = "\
// reduced from downstream code
template<class T> T &&value();
template<unsigned long N, class T> struct Alt;
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class F, class... A> struct Result { using type = decltype(value<F>()(value<A>()...)); };
template<class F, class... A> using result_t = typename Result<F, A...>::type;
template<class T> T as(T);
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
constexpr int first = 0;
template<class F, class... Vs> using visit_t = result_t<F, get_t<first, Vs>...>;
template<class F, class... Vs> visit_t<F, Vs...> visit(F, Vs...);
";

    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let get_t_params = template_params(&ast, get_t);
        assert_eq!(get_t_params.len(), 4);
        let param_t = get_t_params[3];

        let visit_t = ast.first(find_decl(&ast, "visit_t", DeclKind::TypeAliasTemplate));
        let visit_t_pat = ast.template_info(visit_t).and_then(|i| i.pattern).expect("pattern");
        let visit_t_rhs = ast.decls.typedef(visit_t_pat).expect("typedef").underlying;

        let mut pat_specs = Vec::new();
        collect_alias_specs(&ast, visit_t_rhs, get_t, &mut pat_specs);
        assert!(
            !pat_specs.is_empty(),
            "compat={compat}: expected get_t<first, Vs> in visit_t pattern"
        );

        // Find visit_t's definition-time Alias key and its KeySpelling.root.
        let (visit_key_id, _) = ast
            .written_refs
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::Alias && ast.first(k.template) == visit_t)
            .unwrap_or_else(|| panic!("compat={compat}: missing visit_t Alias key"));
        let spelling = ast
            .written_refs
            .subst_spelling(visit_key_id)
            .unwrap_or_else(|| panic!("compat={compat}: missing visit_t KeySpelling"));
        let spelling_root = spelling
            .root
            .unwrap_or_else(|| panic!("compat={compat}: missing visit_t KeySpelling.root"));

        let mut root_specs = Vec::new();
        collect_alias_specs(&ast, spelling_root, get_t, &mut root_specs);
        assert!(
            !root_specs.is_empty(),
            "compat={compat}: expected re-substituted get_t<first, Vs> in KeySpelling.root"
        );
        // At compat 22, visit_t's pattern (visit_t::Vs) and KeySpelling.root
        // (visit::Vs) hold distinct TypeIds; at compat 19, canonicalized
        // arguments may share or differ — either way, BOTH sites must carry
        // the full converted argument tuple.
        if compat >= 22 {
            assert_ne!(
                pat_specs[0], root_specs[0],
                "compat={compat}: pattern and substituted get_t sites should be distinct TypeIds"
            );
        }

        for (label, spec_ty) in [("pattern", pat_specs[0]), ("key_spelling_root", root_specs[0])] {
            let TypeView::TemplateSpecialization { args: written_args, alias: true, .. } =
                ast.types.view(spec_ty)
            else {
                panic!("compat={compat} {label}: expected alias TemplateSpecialization");
            };
            assert_eq!(ast.types.args(written_args).len(), 2);

            let info = ast
                .types
                .alias_converted_info(spec_ty)
                .unwrap_or_else(|| panic!("compat={compat} {label}: missing alias_converted_info"));
            assert_eq!(info.written, 2, "compat={compat} {label}: 2 written args");
            assert_eq!(
                ast.types.alias_converted(spec_ty, written_args),
                info.args,
                "compat={compat} {label}: alias_converted agrees with alias_converted_info"
            );

            let conv = ast.types.args(info.args);
            assert_eq!(conv.len(), 4, "compat={compat} {label}: full 4-parameter tuple");
            assert_eq!(value_u128(&ast, conv[0]), Some(0), "compat={compat} {label}: first -> 0UL");
            assert!(!info.is_defaulted(0, conv[0]));
            assert!(
                matches!(
                    conv[1].view(),
                    ArgView::Type(t) if matches!(ast.types.view(t.ty()), TypeView::CanonTemplateTypeParm { .. })
                ),
                "compat={compat} {label}: slot 1 is canonical V"
            );
            assert!(!info.is_defaulted(1, conv[1]));
            assert!(
                matches!(
                    conv[2].view(),
                    ArgView::Type(t) if matches!(ast.types.view(t.ty()), TypeView::DependentDecltype(_))
                ),
                "compat={compat} {label}: slot 2 is materialized DependentDecltype(A)"
            );
            assert!(info.is_defaulted(2, conv[2]));
            assert!(
                matches!(
                    conv[3].view(),
                    ArgView::Type(t) if matches!(ast.types.view(t.ty()), TypeView::DependentName { .. })
                ),
                "compat={compat} {label}: slot 3 is materialized Alt<0UL, ...>::type"
            );
            assert!(info.is_defaulted(3, conv[3]));

            // Exact DefaultArg key identity lookup for parameter 3 (T):
            // 3 prior arguments [Value(0UL), CanonTTP(Vs), DependentDecltype(A)].
            let prefix3 = ast
                .types
                .find_arg_list(&conv[..3])
                .unwrap_or_else(|| panic!("compat={compat} {label}: prefix3 must be interned"));
            let default_key = ast
                .written_refs
                .subst_key_of(SubstKind::DefaultArg, get_t, prefix3, param_t.raw())
                .unwrap_or_else(|| {
                    panic!("compat={compat} {label}: must match exact DefaultArg key for param 3")
                });
            assert_eq!(ast.written_refs.subst_key(default_key).args, prefix3);
            assert_eq!(ast.types.args(prefix3).len(), 3);
        }
    }
}

/// Negative cases: explicitly written 3rd argument (`get_t<first, Vs, int>`)
/// marks 3 written + 1 defaulted (no `DefaultArg` key for param 2), and all 4
/// explicitly written (`get_t<first, Vs, int, long>`) marks 4 written + 0
/// defaulted (no `DefaultArg` keys for `get_t` at all).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks concrete 3-arg, dependent 3-arg, and 4-arg negative cases"
)]
fn explicit_third_and_all_written_args_do_not_consume_written_defaults() {
    let prefix = "\
// reduced from downstream code
template<class T> T &&value();
template<unsigned long N, class T> struct Alt;
template<> struct Alt<0, int> { using type = double; };
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class T> T as(T);
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
constexpr int first = 0;
";
    let src_three = format!("{prefix}template<class V> using u3 = get_t<first, V, int>;\n");
    let src_three_dep = format!("{prefix}template<class V> using u3d = get_t<first, V, V*>;\n");
    let src_four = format!("{prefix}template<class V> using u4 = get_t<first, V, int, long>;\n");

    for compat in [19u32, 22u32] {
        // 3 written + 1 defaulted.
        let ast = parse_with_keys(&src_three, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let params = template_params(&ast, get_t);
        let u3 = ast.first(find_decl(&ast, "u3", DeclKind::TypeAliasTemplate));
        let u3_rhs =
            ast.decls.typedef(ast.template_info(u3).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, u3_rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        let conv = ast.types.args(info.args);
        assert_eq!(info.written, 3, "compat={compat}");
        assert_eq!(conv.len(), 4, "compat={compat}");
        assert!(!info.is_defaulted(0, conv[0]));
        assert!(!info.is_defaulted(1, conv[1]));
        assert!(!info.is_defaulted(2, conv[2]));
        assert!(info.is_defaulted(3, conv[3]));
        assert_eq!(value_u128(&ast, conv[0]), Some(0));
        assert_eq!(conv[2].view(), ArgView::Type(QualType::INT));
        // Param 2 (A) was explicitly written: no DefaultArg key for param 2.
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::DefaultArg
                && ast.first(k.template) == get_t
                && k.extra == params[2].raw()),
            "compat={compat}: param 2 was written and must not consume a DefaultArg key"
        );
        // Param 3 (T) was defaulted: exact 3-arg prefix matches its DefaultArg key.
        let prefix3 = ast.types.find_arg_list(&conv[..3]).expect("prefix3");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, get_t, prefix3, params[3].raw())
                .is_some(),
            "compat={compat}: param 3 must match DefaultArg key with [0UL, V, int]"
        );

        // 3 written (dependent 3rd arg V*) + 1 defaulted.
        let ast = parse_with_keys(&src_three_dep, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let params = template_params(&ast, get_t);
        let u3d = ast.first(find_decl(&ast, "u3d", DeclKind::TypeAliasTemplate));
        let u3d_rhs =
            ast.decls.typedef(ast.template_info(u3d).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, u3d_rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        let conv = ast.types.args(info.args);
        assert_eq!((info.written, conv.len()), (3, 4), "compat={compat} u3d");
        assert!(!info.is_defaulted(2, conv[2]));
        assert!(info.is_defaulted(3, conv[3]));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::DefaultArg
                && ast.first(k.template) == get_t
                && k.extra == params[2].raw()),
            "compat={compat} u3d: param 2 was written and must not consume a DefaultArg key"
        );
        let prefix3 = ast.types.find_arg_list(&conv[..3]).expect("u3d prefix3");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, get_t, prefix3, params[3].raw())
                .is_some(),
            "compat={compat} u3d: param 3 must match DefaultArg key with [0UL, V, V*]"
        );

        // 4 written + 0 defaulted.
        let ast = parse_with_keys(&src_four, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let u4 = ast.first(find_decl(&ast, "u4", DeclKind::TypeAliasTemplate));
        let u4_rhs =
            ast.decls.typedef(ast.template_info(u4).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, u4_rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        let conv = ast.types.args(info.args);
        assert_eq!(info.written, 4, "compat={compat}");
        assert_eq!(conv.len(), 4, "compat={compat}");
        for (i, &arg) in conv.iter().enumerate() {
            assert!(!info.is_defaulted(i, arg), "compat={compat} slot {i}");
        }
        assert_eq!(value_u128(&ast, conv[0]), Some(0));
        assert_eq!(conv[2].view(), ArgView::Type(QualType::INT));
        assert_eq!(conv[3].view(), ArgView::Type(QualType::LONG));
        assert!(
            !ast.written_refs
                .subst_keys()
                .any(|(_, k)| k.kind == SubstKind::DefaultArg && ast.first(k.template) == get_t),
            "compat={compat}: all-written site must not consume any DefaultArg key"
        );
    }
}

/// Non-dependent alias site control: zero regression on `get_t<first, int>`.
#[test]
fn non_dependent_alias_site_preserves_converted_identity() {
    let src = "\
template<class T> T &&value();
template<unsigned long N, class T> struct Alt;
template<> struct Alt<0, int> { using type = double; };
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class T> T as(T);
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
constexpr int first = 0;
using concrete = get_t<first, int>;
";
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let concrete = find_decl(&ast, "concrete", DeclKind::TypeAlias);
        let rhs = ast.decls.typedef(concrete).unwrap().underlying;
        assert_eq!(ast.types.canonical(rhs), QualType::DOUBLE);
        let mut specs = Vec::new();
        collect_alias_specs(&ast, rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let TypeView::TemplateSpecialization { args: written_args, .. } = ast.types.view(specs[0])
        else {
            panic!("expected alias specialization");
        };
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        assert_eq!(info.written, 2, "compat={compat}");
        assert_eq!(ast.types.alias_converted(specs[0], written_args), info.args);
        let conv = ast.types.args(info.args);
        assert_eq!(conv.len(), 4);
        assert_eq!(value_u128(&ast, conv[0]), Some(0));
        assert_eq!(conv[1].view(), ArgView::Type(QualType::INT));
        assert_eq!(conv[2].view(), ArgView::Type(QualType::INT));
        assert_eq!(conv[3].view(), ArgView::Type(QualType::DOUBLE));
        assert!(!info.is_defaulted(0, conv[0]));
        assert!(!info.is_defaulted(1, conv[1]));
        assert!(info.is_defaulted(2, conv[2]));
        assert!(info.is_defaulted(3, conv[3]));
    }
}

/// Dependent written NTTP argument (`M`) stays a canonical dependent expression
/// profile while defaulted arguments are still materialized in parameter order
/// and match the `DefaultArg` key identity.
#[test]
fn dependent_nttp_written_arg_keeps_profile_and_materializes_defaults() {
    let src = "\
// reduced from downstream code
template<class T> T &&value();
template<unsigned long N, class T> struct Alt;
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class T> T as(T);
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
template<unsigned long M, class V> using w = get_t<M, V>;
";
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let params = template_params(&ast, get_t);
        let w = ast.first(find_decl(&ast, "w", DeclKind::TypeAliasTemplate));
        let w_rhs =
            ast.decls.typedef(ast.template_info(w).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, w_rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        let conv = ast.types.args(info.args);
        assert_eq!(info.written, 2, "compat={compat}");
        assert_eq!(conv.len(), 4, "compat={compat}");
        assert!(
            matches!(conv[0].view(), ArgView::Profile(_)),
            "compat={compat}: dependent M keeps canonical profile, got {:?}",
            conv[0].view()
        );
        assert!(!info.is_defaulted(0, conv[0]));
        assert!(!info.is_defaulted(1, conv[1]));
        assert!(info.is_defaulted(2, conv[2]));
        assert!(info.is_defaulted(3, conv[3]));

        let prefix3 = ast.types.find_arg_list(&conv[..3]).expect("prefix3");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, get_t, prefix3, params[3].raw())
                .is_some(),
            "compat={compat}: dependent NTTP prefix3 must match DefaultArg key for param 3"
        );
    }
}

/// Qualified `ns::template get_t<first, V>` preserves `alias_converted_info`,
/// and trailing parameter packs are never tagged defaulted (both with and
/// without an earlier defaulted parameter).
#[test]
fn qualified_template_keyword_and_trailing_pack_alias_sites() {
    let src = "\
namespace ns {
  template<unsigned long N, class V, class T = V*> using get_t = T;
}
constexpr int first = 0;
template<class V> using q = ns::template get_t<first, V>;
template<class T, class... Ps> using WithPack = T;
template<class V> using p_empty = WithPack<V>;
template<class T = int, class... Ps> using DefBeforePack = T;
template<class V> using p_def = DefBeforePack<>;
";
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let get_t = ast.first(find_decl(&ast, "get_t", DeclKind::TypeAliasTemplate));
        let q = ast.first(find_decl(&ast, "q", DeclKind::TypeAliasTemplate));
        let q_rhs =
            ast.decls.typedef(ast.template_info(q).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, q_rhs, get_t, &mut specs);
        assert_eq!(specs.len(), 1);
        let info = ast.types.alias_converted_info(specs[0]).expect("qualified alias info");
        let conv = ast.types.args(info.args);
        assert_eq!((info.written, conv.len()), (2, 3), "compat={compat}");
        assert_eq!(value_u128(&ast, conv[0]), Some(0));
        assert!(!info.is_defaulted(0, conv[0]));
        assert!(!info.is_defaulted(1, conv[1]));
        assert!(info.is_defaulted(2, conv[2]));

        let with_pack = ast.first(find_decl(&ast, "WithPack", DeclKind::TypeAliasTemplate));
        let p_empty = ast.first(find_decl(&ast, "p_empty", DeclKind::TypeAliasTemplate));
        let p_rhs = ast
            .decls
            .typedef(ast.template_info(p_empty).unwrap().pattern.unwrap())
            .unwrap()
            .underlying;
        let mut p_specs = Vec::new();
        collect_alias_specs(&ast, p_rhs, with_pack, &mut p_specs);
        let p_info = ast.types.alias_converted_info(p_specs[0]).expect("pack info");
        let p_conv = ast.types.args(p_info.args);
        assert_eq!((p_info.written, p_conv.len()), (2, 2), "compat={compat}");
        assert!(!p_info.is_defaulted(0, p_conv[0]));
        assert!(!p_info.is_defaulted(1, p_conv[1]));

        let def_pack = ast.first(find_decl(&ast, "DefBeforePack", DeclKind::TypeAliasTemplate));
        let p_def = ast.first(find_decl(&ast, "p_def", DeclKind::TypeAliasTemplate));
        let d_rhs = ast
            .decls
            .typedef(ast.template_info(p_def).unwrap().pattern.unwrap())
            .unwrap()
            .underlying;
        let mut d_specs = Vec::new();
        collect_alias_specs(&ast, d_rhs, def_pack, &mut d_specs);
        let d_info = ast.types.alias_converted_info(d_specs[0]).expect("def+pack info");
        let d_conv = ast.types.args(d_info.args);
        assert_eq!((d_info.written, d_conv.len()), (0, 2), "compat={compat}");
        assert!(d_info.is_defaulted(0, d_conv[0]));
        assert!(!d_info.is_defaulted(1, d_conv[1]));
    }
}

/// Written and defaulted template-template arguments before a keyed default
/// ([temp.arg.general]/9, [temp.alias]/2): both `tt_t<Box, V>` (written
/// template-template arg, `written == 2`) and `t2<V>` (defaulted
/// template-template arg `TT = Box`, `written == 1`) materialize the full
/// canonical tuple and match parameter 2's `DefaultArg` key prefix.
#[test]
fn template_template_arg_written_and_defaulted_match_default_arg_keys() {
    let src = "\
template<class T> struct Box;
template<template<class> class TT, class V, class R = TT<V>> using tt_t = R;
template<class V> using u = tt_t<Box, V>;
template<class V, template<class> class TT = Box, class R = TT<V>> using t2 = R;
template<class V> using u2 = t2<V>;
";
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let box_t = ast.first(find_decl(&ast, "Box", DeclKind::ClassTemplate));

        // (1a) Written template-template arg before keyed default.
        let tt_t = ast.first(find_decl(&ast, "tt_t", DeclKind::TypeAliasTemplate));
        let tt_params = template_params(&ast, tt_t);
        let u = ast.first(find_decl(&ast, "u", DeclKind::TypeAliasTemplate));
        let u_rhs =
            ast.decls.typedef(ast.template_info(u).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs = Vec::new();
        collect_alias_specs(&ast, u_rhs, tt_t, &mut specs);
        assert_eq!(specs.len(), 1, "compat={compat} u");
        let info = ast.types.alias_converted_info(specs[0]).expect("tt_t info");
        let conv = ast.types.args(info.args);
        assert_eq!((info.written, conv.len()), (2, 3), "compat={compat} tt_t");
        assert!(
            matches!(
                conv[0].view(),
                ArgView::Template(n)
                    if ast.types.template_decl(n).map(|d| ast.first(d)) == Some(box_t)
            ),
            "compat={compat}: slot 0 is canonical Box template"
        );
        assert!(!info.is_defaulted(0, conv[0]));
        assert!(!info.is_defaulted(1, conv[1]));
        assert!(info.is_defaulted(2, conv[2]));
        let prefix2 = ast.types.find_arg_list(&conv[..2]).expect("tt_t prefix2");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, tt_t, prefix2, tt_params[2].raw())
                .is_some(),
            "compat={compat}: tt_t slot 2 must match DefaultArg key with [Box, V]"
        );

        // (1b) Defaulted template-template arg before keyed default.
        let t2 = ast.first(find_decl(&ast, "t2", DeclKind::TypeAliasTemplate));
        let defaulted_params = template_params(&ast, t2);
        let u2 = ast.first(find_decl(&ast, "u2", DeclKind::TypeAliasTemplate));
        let u2_rhs =
            ast.decls.typedef(ast.template_info(u2).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs2 = Vec::new();
        collect_alias_specs(&ast, u2_rhs, t2, &mut specs2);
        assert_eq!(specs2.len(), 1, "compat={compat} u2");
        let info2 = ast.types.alias_converted_info(specs2[0]).expect("t2 info");
        let conv2 = ast.types.args(info2.args);
        assert_eq!((info2.written, conv2.len()), (1, 3), "compat={compat} t2");
        assert!(!info2.is_defaulted(0, conv2[0]));
        assert!(
            matches!(
                conv2[1].view(),
                ArgView::Template(n)
                    if ast.types.template_decl(n).map(|d| ast.first(d)) == Some(box_t)
            ),
            "compat={compat}: slot 1 is defaulted canonical Box template"
        );
        assert!(info2.is_defaulted(1, conv2[1]));
        assert!(info2.is_defaulted(2, conv2[2]));
        let prefix2_t2 = ast.types.find_arg_list(&conv2[..2]).expect("t2 prefix2");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, t2, prefix2_t2, defaulted_params[2].raw())
                .is_some(),
            "compat={compat}: t2 slot 2 must match DefaultArg key with [V, Box]"
        );
    }
}

/// Value-dependent default chain and written argument textually equal to its
/// default ([temp.arg.general]/9, [temp.alias]/2): `v_t<V>` defaults slot 1
/// (`sizeof(V)`, canonical `Profile`) and matches slot 2's `DefaultArg` key
/// with `[V, sizeof(V)]`, while `v_t<V, sizeof(V)>` keeps slot 1 written
/// (`written == 2`) and still matches slot 2's `DefaultArg` key.
#[test]
fn dependent_nttp_default_value_chain_and_written_equal_to_default() {
    let src = "\
template<int N> struct I;
template<class T, int N = sizeof(T), class U = I<N>> using v_t = U;
template<class V> using u3 = v_t<V>;
template<class V> using u4 = v_t<V, sizeof(V)>;
";
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(src, compat);
        let v_t = ast.first(find_decl(&ast, "v_t", DeclKind::TypeAliasTemplate));
        let params = template_params(&ast, v_t);

        // (2) Defaulted non-type Profile slot in later default's key prefix.
        let u3 = ast.first(find_decl(&ast, "u3", DeclKind::TypeAliasTemplate));
        let u3_rhs =
            ast.decls.typedef(ast.template_info(u3).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs3 = Vec::new();
        collect_alias_specs(&ast, u3_rhs, v_t, &mut specs3);
        assert_eq!(specs3.len(), 1, "compat={compat} u3");
        let info3 = ast.types.alias_converted_info(specs3[0]).expect("u3 info");
        let conv3 = ast.types.args(info3.args);
        assert_eq!((info3.written, conv3.len()), (1, 3), "compat={compat} u3");
        assert!(!info3.is_defaulted(0, conv3[0]));
        assert!(
            matches!(conv3[1].view(), ArgView::Profile(_)),
            "compat={compat} u3: slot 1 is defaulted Profile(sizeof(V)), got {:?}",
            conv3[1].view()
        );
        assert!(info3.is_defaulted(1, conv3[1]));
        assert!(info3.is_defaulted(2, conv3[2]));
        let prefix2_u3 = ast.types.find_arg_list(&conv3[..2]).expect("u3 prefix2");
        let key_u3 = ast
            .written_refs
            .subst_key_of(SubstKind::DefaultArg, v_t, prefix2_u3, params[2].raw())
            .unwrap_or_else(|| panic!("compat={compat} u3: slot 2 DefaultArg key must match"));

        // (3) Written argument textually equal to its default.
        let u4 = ast.first(find_decl(&ast, "u4", DeclKind::TypeAliasTemplate));
        let u4_rhs =
            ast.decls.typedef(ast.template_info(u4).unwrap().pattern.unwrap()).unwrap().underlying;
        let mut specs4 = Vec::new();
        collect_alias_specs(&ast, u4_rhs, v_t, &mut specs4);
        assert_eq!(specs4.len(), 1, "compat={compat} u4");
        let info4 = ast.types.alias_converted_info(specs4[0]).expect("u4 info");
        let conv4 = ast.types.args(info4.args);
        assert_eq!((info4.written, conv4.len()), (2, 3), "compat={compat} u4");
        assert!(!info4.is_defaulted(0, conv4[0]));
        assert!(
            matches!(conv4[1].view(), ArgView::Profile(_)),
            "compat={compat} u4: slot 1 is written Profile(sizeof(V)), got {:?}",
            conv4[1].view()
        );
        assert!(!info4.is_defaulted(1, conv4[1]));
        assert!(info4.is_defaulted(2, conv4[2]));
        let prefix2_u4 = ast.types.find_arg_list(&conv4[..2]).expect("u4 prefix2");
        let key_u4 = ast
            .written_refs
            .subst_key_of(SubstKind::DefaultArg, v_t, prefix2_u4, params[2].raw())
            .unwrap_or_else(|| panic!("compat={compat} u4: slot 2 DefaultArg key must match"));
        assert_eq!(key_u3, key_u4, "compat={compat}: same canonical prefix yields same key");
    }
}

// ---------------------------------------------------------------------------
// WP-5440: `AliasConvertedArgs::spelled` keeps the converted arguments as the
// source spelled them (spec/ast.md §18.14.13): a written value argument stays
// the template-id's own expression (never its converted value), and a
// defaulted `decltype` keeps its operand, while canonical-only parts stay
// visible and a really changed spelling still differs.
// ---------------------------------------------------------------------------

const SPELLED_DECLS: &str = "\
// reduced from real code
template<class T> T &&value();
template<class T> T as(T);
template<unsigned long N, class T> struct Alt { using type = T; };
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
namespace old { constexpr int zero = 0; }
namespace fresh { constexpr int zero = 0; }
";

/// The `get_t` alias specializations under declaration `holder`'s type (a
/// function template's or an alias template's pattern), in source order of
/// first appearance.
fn get_t_specs(ast: &Ast, holder: &str, kind: DeclKind) -> Vec<TypeId> {
    let get_t = ast.first(find_decl(ast, "get_t", DeclKind::TypeAliasTemplate));
    let d = find_decl(ast, holder, kind);
    let q = match kind {
        DeclKind::TypeAliasTemplate => {
            let pat = ast.template_info(ast.first(d)).and_then(|i| i.pattern).expect("pattern");
            ast.decls.typedef(pat).expect("typedef").underlying
        }
        DeclKind::FunctionTemplate => {
            let pat = ast.template_info(ast.first(d)).and_then(|i| i.pattern).expect("pattern");
            ast.decls.get(pat).ty().expect("function type")
        }
        _ => ast.decls.typedef(d).expect("typedef").underlying,
    };
    let mut out = Vec::new();
    collect_alias_specs(ast, q, get_t, &mut out);
    out
}

struct SpellingRecord {
    canonical: String,
    spelled: String,
    kinds: Vec<&'static str>,
}

fn arg_kind(ast: &Ast, a: kiln_ast::types::TemplateArg) -> &'static str {
    match a.view() {
        ArgView::Type(q) => match ast.types.view(q.ty()) {
            TypeView::Decltype { .. } => "decltype",
            TypeView::DependentDecltype(_) => "dependent-decltype",
            _ => "type",
        },
        ArgView::Expr { .. } => "expr",
        ArgView::Value { .. } => "value",
        ArgView::Profile(_) => "profile",
        ArgView::Pack(_) => "pack",
        _ => "other",
    }
}

fn spelled_of(ast: &Ast, spec: TypeId) -> SpellingRecord {
    let names = kiln_ast::dump::AstNames::new(ast);
    let info = ast.types.alias_converted_info(spec).expect("alias_converted_info");
    let (mut canonical, mut spelled) = (String::new(), String::new());
    kiln_ast::types::write_arg_list(&ast.types, &names, info.args, &mut canonical);
    kiln_ast::types::write_arg_list(&ast.types, &names, info.spelled, &mut spelled);
    let kinds = ast.types.args(info.spelled).iter().map(|&a| arg_kind(ast, a)).collect();
    assert_eq!(
        ast.types.args(info.spelled).len(),
        ast.types.args(info.args).len(),
        "spelled and converted positions align"
    );
    SpellingRecord { canonical, spelled, kinds }
}

/// The brief's shape without `<variant>`: a dependent `get_t<0, V>` reached
/// through a function template (its declaration and an instantiation from a
/// call) keeps the written `0` and the default's `decltype` operand, where the
/// canonical record holds the value `0` and an operand-less dependent decltype.
#[test]
fn dependent_alias_spelled_keeps_written_value_and_decltype_operand() {
    let src = format!(
        "{SPELLED_DECLS}\
template<class V> get_t<0, V> pick(V v);
int use() {{ return pick(1); }}
"
    );
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(&src, compat);
        let specs = get_t_specs(&ast, "pick", DeclKind::FunctionTemplate);
        assert_eq!(specs.len(), 1, "compat={compat}");
        let info = ast.types.alias_converted_info(specs[0]).expect("info");
        let conv = ast.types.args(info.args);
        assert_eq!(value_u128(&ast, conv[0]), Some(0), "compat={compat}: canonical value 0");
        assert_eq!(arg_kind(&ast, conv[2]), "dependent-decltype", "compat={compat}");
        let s = spelled_of(&ast, specs[0]);
        assert_eq!(s.kinds, ["expr", "type", "decltype", "type"], "compat={compat}: {}", s.spelled);
        assert!(s.spelled.starts_with("<0, V, decltype(as(value<V>()))"), "{}", s.spelled);
        // Canonical-only parts stay in `args`, untouched.
        assert!(s.canonical.starts_with("<0, type-parameter-0-0"), "{}", s.canonical);
    }
}

/// Twins: the same canonical tuple spelled through two namespaces (a moved
/// namespace) or two macros keeps two different spelled lists, so a real
/// spelling change is still visible; an identical spelling (and a different
/// order of the uses in the unit) gives an identical spelled list.
#[test]
fn alias_spelled_changes_only_with_the_spelling() {
    let src = format!(
        "{SPELLED_DECLS}\
#define ZERO_A old::zero
#define ZERO_B fresh::zero
template<class V> get_t<old::zero, V> via_old(V v);
template<class V> get_t<fresh::zero, V> via_fresh(V v);
template<class V> get_t<ZERO_A, V> via_macro_a(V v);
template<class V> get_t<ZERO_B, V> via_macro_b(V v);
template<class V> get_t<0, V> lit_a(V v);
template<class V> get_t<0, V> lit_b(V v);
"
    );
    let reordered = format!(
        "{SPELLED_DECLS}\
template<class V> get_t<0, V> lit_b(V v);
int u() {{ return lit_b(1); }}
template<class V> get_t<0, V> lit_a(V v);
"
    );
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(&src, compat);
        let one = |name: &str| {
            let specs = get_t_specs(&ast, name, DeclKind::FunctionTemplate);
            assert_eq!(specs.len(), 1, "compat={compat} {name}");
            spelled_of(&ast, specs[0])
        };
        let (o, f, ma, mb, la, lb) = (
            one("via_old"),
            one("via_fresh"),
            one("via_macro_a"),
            one("via_macro_b"),
            one("lit_a"),
            one("lit_b"),
        );
        for s in [&o, &f, &ma, &mb] {
            assert_eq!(s.canonical, la.canonical, "compat={compat}: one canonical tuple");
            assert_eq!(s.kinds[0], "expr", "compat={compat}: {}", s.spelled);
        }
        assert!(o.spelled.starts_with("<old::zero, "), "{}", o.spelled);
        assert!(f.spelled.starts_with("<fresh::zero, "), "{}", f.spelled);
        assert_ne!(o.spelled, f.spelled, "compat={compat}: moved namespace still differs");
        assert_ne!(ma.spelled, mb.spelled, "compat={compat}: changed macro still differs");
        assert_eq!(la.spelled, lb.spelled, "compat={compat}: same spelling, same record");

        let other = parse_with_keys(&reordered, compat);
        for name in ["lit_a", "lit_b"] {
            let specs = get_t_specs(&other, name, DeclKind::FunctionTemplate);
            let s = spelled_of(&other, specs[0]);
            assert_eq!(s.spelled, la.spelled, "compat={compat} {name}: unit order");
            assert_eq!(s.kinds, la.kinds, "compat={compat} {name}: unit order");
        }
    }
}

/// Twins: a non-dependent site, a site nested in another alias, an explicit
/// third argument, and a trailing pack (dependent and non-dependent).
#[test]
fn alias_spelled_non_dependent_nested_explicit_and_pack_sites() {
    let src = format!(
        "{SPELLED_DECLS}\
using fixed = get_t<0, int>;
template<class V> using outer = get_t<0, V>;
template<class V> outer<V> through_outer(V v);
template<class V> get_t<0, V, decltype(as(value<V>()))> third(V v);
template<unsigned long N, class... Ts> using pk_t = Alt<N, int>;
template<class... Vs> pk_t<0, Vs...> dep_pack(Vs... v);
using fixed_pack = pk_t<0, int, long>;
template<class... Ts> using pk_outer = pk_t<0, Ts...>;
using nested_pack = pk_outer<int, long>;
template<int... Ns> using vp_t = Alt<0, int>;
using value_pack = vp_t<old::zero, 1>;
template<class V, class A = decltype(as(value<V>()))> using ign_t = int;
template<class V> ign_t<V> ignore(V v);
"
    );
    for compat in [19u32, 22u32] {
        let ast = parse_with_keys(&src, compat);

        // Non-dependent: the decltype default is a sugared, non-dependent
        // `decltype` with its operand; the value argument stays written.
        let specs = get_t_specs(&ast, "fixed", DeclKind::TypeAlias);
        let s = spelled_of(&ast, specs[0]);
        assert_eq!(s.kinds, ["expr", "type", "decltype", "type"], "compat={compat} fixed");
        assert!(s.spelled.starts_with("<0, int, decltype(as(value<int>()))"), "{}", s.spelled);

        // Nested in another alias's pattern.
        let specs = get_t_specs(&ast, "outer", DeclKind::TypeAliasTemplate);
        let s = spelled_of(&ast, specs[0]);
        assert_eq!(s.kinds, ["expr", "type", "decltype", "type"], "compat={compat} outer");

        // Explicit third argument: the written `decltype` itself.
        let specs = get_t_specs(&ast, "third", DeclKind::FunctionTemplate);
        let s = spelled_of(&ast, specs[0]);
        assert_eq!(s.kinds, ["expr", "type", "decltype", "type"], "compat={compat} third");
        assert!(s.spelled.starts_with("<0, V, decltype(as(value<V>()))"), "{}", s.spelled);

        // Trailing packs: the written arguments, grouped as the pack.
        let pk_t = ast.first(find_decl(&ast, "pk_t", DeclKind::TypeAliasTemplate));
        for (holder, kind, want) in [
            ("dep_pack", DeclKind::FunctionTemplate, "<0, Vs...>"),
            ("fixed_pack", DeclKind::TypeAlias, "<0, int, long>"),
            ("nested_pack", DeclKind::TypeAlias, "<0, int, long>"),
        ] {
            let d = find_decl(&ast, holder, kind);
            let q = if kind == DeclKind::TypeAlias {
                ast.decls.typedef(d).expect("typedef").underlying
            } else {
                let pat = ast.template_info(ast.first(d)).and_then(|i| i.pattern).expect("pattern");
                ast.decls.get(pat).ty().expect("function type")
            };
            let mut specs = Vec::new();
            collect_alias_specs(&ast, q, pk_t, &mut specs);
            let s = spelled_of(&ast, specs[0]);
            assert_eq!(s.kinds, ["expr", "pack"], "compat={compat} {holder}");
            assert_eq!(s.spelled, want, "compat={compat} {holder}");
        }

        // A pack of values: its elements stay the written expressions.
        let vp_t = ast.first(find_decl(&ast, "vp_t", DeclKind::TypeAliasTemplate));
        let q = ast.decls.typedef(find_decl(&ast, "value_pack", DeclKind::TypeAlias)).unwrap();
        let mut specs = Vec::new();
        collect_alias_specs(&ast, q.underlying, vp_t, &mut specs);
        let info = ast.types.alias_converted_info(specs[0]).expect("value pack info");
        let s = spelled_of(&ast, specs[0]);
        assert_eq!(s.spelled, "<old::zero, 1>", "compat={compat} value_pack");
        let [ArgView::Pack(sp), ArgView::Pack(cv)] =
            [ast.types.args(info.spelled)[0].view(), ast.types.args(info.args)[0].view()]
        else {
            panic!("compat={compat} value_pack: one pack position");
        };
        let kinds = |l| ast.types.args(l).iter().map(|&a| arg_kind(&ast, a)).collect::<Vec<_>>();
        assert_eq!(kinds(sp), ["expr", "expr"], "compat={compat} value_pack spelled");
        assert_eq!(kinds(cv), ["value", "value"], "compat={compat} value_pack converted");

        // A default the alias does not use: its spelled `decltype` operand
        // is held by the spelled list alone, and is reachable through it.
        let ign_t = ast.first(find_decl(&ast, "ign_t", DeclKind::TypeAliasTemplate));
        let d = ast.first(find_decl(&ast, "ignore", DeclKind::FunctionTemplate));
        let pat = ast.template_info(d).and_then(|i| i.pattern).expect("pattern");
        let mut specs = Vec::new();
        collect_alias_specs(&ast, ast.decls.get(pat).ty().expect("type"), ign_t, &mut specs);
        let info = ast.types.alias_converted_info(specs[0]).expect("ign_t info");
        let ArgView::Type(dt) = ast.types.args(info.spelled)[1].view() else {
            panic!("compat={compat} ign_t: a type default");
        };
        let TypeView::Decltype { expr, .. } = ast.types.view(dt.ty()) else {
            panic!("compat={compat} ign_t: a spelled decltype");
        };
        assert!(
            ast.reachable_exprs()[expr.index() as usize],
            "compat={compat} ign_t: the spelled operand is reachable"
        );
    }
}
