//! Per-declaration written template arguments of explicit specializations and
//! explicit instantiations (`Ast::spec_written_args`, spec/ast.md §8.3,
//! WP-3766).
//!
//! Covers all five shapes:
//! 1. Class template explicit specializations (forward decls, definition,
//!    forward decl after definition, single decl, non-type expr args, sugar).
//! 2. Class template explicit instantiations (`extern template`, `template`,
//!    both orders, duplicates, after explicit spec, after implicit inst).
//! 3. Member class template explicit specializations & explicit instantiations
//!    (and non-template member classes of class template specializations).
//! 4. Variable template explicit specializations & explicit instantiations.
//! 5. Function template explicit specializations & explicit instantiations
//!    (explicit `<...>`, deduced, and mixed spec + inst).
//!
//! Verified identically under `-fclang-compat=19` and `-fclang-compat=22`,
//! while `TemplateTables::args_as_written` keeps clang's single-slot rule.
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, DeclId};
use kiln_ast::types::{ArgView, BuiltinType, TypeView, write_arg_list};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_at(src: &str, compat: u32, expect_ok: bool) -> (Ast, SourceManager, u32) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, MemorySink::new());
    let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errors = engine.error_count();
    if expect_ok {
        assert_eq!(errors, 0, "unexpected errors at compat {compat}");
    }
    drop(engine);
    (tu.ast, sm, errors)
}

fn find_template(ast: &Ast, name: &str, kind: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.first(d) == d
                && ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("template {name:?} ({kind:?}) not found"))
}

fn find_spec_for_builtin(ast: &Ast, tmpl: DeclId, want: BuiltinType) -> DeclId {
    ast.templates
        .specs_of(tmpl)
        .iter()
        .copied()
        .find(|&s| {
            let Some((_, info)) = ast.spec_info(s) else { return false };
            let args = ast.types.args(info.args);
            args.first().is_some_and(|a| match a.view() {
                ArgView::Type(q) => ast.types.canonical_view(q) == TypeView::Builtin(want),
                _ => false,
            })
        })
        .unwrap_or_else(|| panic!("specialization of {tmpl:?} for {want:?} not found"))
}

fn arg_list_str(ast: &Ast, list: ArgListId) -> String {
    let names = AstNames::new(ast);
    let mut out = String::new();
    write_arg_list(&ast.types, &names, list, &mut out);
    out
}

fn first_arg_view(ast: &Ast, list: ArgListId) -> TypeView {
    let args = ast.types.args(list);
    match args[0].view() {
        ArgView::Type(q) => ast.types.view(q.ty()),
        other => panic!("expected type arg, got {other:?}"),
    }
}

fn is_typedef(ast: &Ast, list: ArgListId, want: &str) -> bool {
    matches!(
        first_arg_view(ast, list),
        TypeView::Typedef { decl, .. } if typedef_name(ast, decl) == want
    )
}

fn typedef_name(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn line_of(sm: &SourceManager, loc: kiln_source::Loc) -> u32 {
    sm.line_col(loc).expect("file location").line
}

#[test]
fn class_explicit_specialization_preserves_every_declarations_sugar() {
    let src = "\
template<class T> struct X {};
using I = int;
typedef int IntTd;
template<> struct X<int>;
template<> struct X<__typeof_unqual__(const int)> {};
template<> struct X<I>;
template<> struct X<IntTd>;
template<> struct X<decltype(0)>;
template<> struct X<short> {};
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(src, compat, true);
        let tmpl = find_template(&ast, "X", DeclKind::ClassTemplate);

        // Multi-declaration explicit specialization: all 5 declarations kept in source order.
        let spec_int = find_spec_for_builtin(&ast, tmpl, BuiltinType::Int);
        let written = ast.spec_written_args(spec_int);
        assert_eq!(written.len(), 5, "compat={compat}");
        let lines: Vec<u32> = written.iter().map(|&(l, _)| line_of(&sm, l)).collect();
        assert_eq!(lines, vec![4, 5, 6, 7, 8], "compat={compat}");

        assert_eq!(first_arg_view(&ast, written[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(
            matches!(first_arg_view(&ast, written[1].1), TypeView::TypeOf { unqual: true, .. }),
            "expected __typeof_unqual__, got {:?} (compat={compat})",
            first_arg_view(&ast, written[1].1)
        );
        assert!(is_typedef(&ast, written[2].1, "I"), "expected using alias I");
        assert!(is_typedef(&ast, written[3].1, "IntTd"), "expected typedef IntTd");
        assert!(
            matches!(first_arg_view(&ast, written[4].1), TypeView::Decltype { .. }),
            "expected decltype, got {:?}",
            first_arg_view(&ast, written[4].1)
        );

        // `args_as_written` stays clang-compatible: compat 19 resets at the
        // definition (line 5), compat 22 keeps the first declaration (line 4).
        let legacy = ast.templates.args_as_written(spec_int).expect("args_as_written");
        if compat < 22 {
            assert!(matches!(first_arg_view(&ast, legacy), TypeView::TypeOf { unqual: true, .. }));
        } else {
            assert_eq!(first_arg_view(&ast, legacy), TypeView::Builtin(BuiltinType::Int));
        }

        // Single-declaration explicit specialization: zero overflow storage.
        let spec_short = find_spec_for_builtin(&ast, tmpl, BuiltinType::Short);
        assert!(
            ast.templates.spec_written_args_extra(spec_short).is_none(),
            "single-decl explicit spec must not allocate in overflow table"
        );
        let single = ast.spec_written_args(spec_short);
        assert_eq!(single.len(), 1);
        assert_eq!(line_of(&sm, single[0].0), 9);
        assert_eq!(first_arg_view(&ast, single[0].1), TypeView::Builtin(BuiltinType::Short));
    }
}

#[test]
fn class_explicit_specialization_nontype_exprs_kept_per_declaration() {
    let src = "\
template<int N> struct Val {};
template<> struct Val<1 + 1>;
template<> struct Val<2> {};
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(src, compat, true);
        let tmpl = find_template(&ast, "Val", DeclKind::ClassTemplate);
        let spec = ast.templates.specs_of(tmpl)[0];
        let written = ast.spec_written_args(spec);
        assert_eq!(written.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, written[0].0), 2);
        assert_eq!(line_of(&sm, written[1].0), 3);
        match ast.types.args(written[0].1)[0].view() {
            ArgView::Expr { expr, .. } => {
                assert_eq!(ast.exprs.get(expr).kind(), ExprKind::BinaryOperator);
            }
            other => panic!("expected BinaryOperator expr, got {other:?}"),
        }
        match ast.types.args(written[1].1)[0].view() {
            ArgView::Expr { expr, .. } => {
                assert_eq!(ast.exprs.get(expr).kind(), ExprKind::IntegerLiteral);
            }
            other => panic!("expected IntegerLiteral expr, got {other:?}"),
        }
    }
}

#[test]
fn class_explicit_instantiations_keep_every_declarations_sugar() {
    // Valid orders: extern then def, duplicate extern, explicit spec then inst,
    // implicit inst then single explicit inst.
    let valid = "\
template<class T> struct X {};
using L = long;
using S = short;
using D = double;
using F = float;
extern template struct X<long>;
template struct X<L>;
extern template struct X<short>;
extern template struct X<S>;
template<> struct X<double> {};
extern template struct X<D>;
template struct X<__typeof_unqual__(const double)>;
X<float> implicit_use;
template struct X<F>;
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(valid, compat, true);
        let tmpl = find_template(&ast, "X", DeclKind::ClassTemplate);

        // extern template then template def
        let spec_long = find_spec_for_builtin(&ast, tmpl, BuiltinType::Long);
        let w_long = ast.spec_written_args(spec_long);
        assert_eq!(w_long.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_long[0].0), 6);
        assert_eq!(line_of(&sm, w_long[1].0), 7);
        assert_eq!(first_arg_view(&ast, w_long[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(&ast, w_long[1].1, "L"));

        // duplicate extern template
        let spec_short = find_spec_for_builtin(&ast, tmpl, BuiltinType::Short);
        let w_short = ast.spec_written_args(spec_short);
        assert_eq!(w_short.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_short[0].0), 8);
        assert_eq!(line_of(&sm, w_short[1].0), 9);
        assert_eq!(first_arg_view(&ast, w_short[0].1), TypeView::Builtin(BuiltinType::Short));
        assert!(is_typedef(&ast, w_short[1].1, "S"));

        // explicit spec followed by extern template and template def (ignored)
        let spec_dbl = find_spec_for_builtin(&ast, tmpl, BuiltinType::Double);
        let w_dbl = ast.spec_written_args(spec_dbl);
        assert_eq!(w_dbl.len(), 3, "compat={compat}");
        assert_eq!(line_of(&sm, w_dbl[0].0), 10);
        assert_eq!(line_of(&sm, w_dbl[1].0), 11);
        assert_eq!(line_of(&sm, w_dbl[2].0), 12);
        assert_eq!(first_arg_view(&ast, w_dbl[0].1), TypeView::Builtin(BuiltinType::Double));
        assert!(is_typedef(&ast, w_dbl[1].1, "D"));
        assert!(matches!(first_arg_view(&ast, w_dbl[2].1), TypeView::TypeOf { unqual: true, .. }));

        // implicit instantiation then single explicit instantiation: zero overflow cost
        let spec_flt = find_spec_for_builtin(&ast, tmpl, BuiltinType::Float);
        assert!(
            ast.templates.spec_written_args_extra(spec_flt).is_none(),
            "single explicit inst must not allocate in overflow table"
        );
        let w_flt = ast.spec_written_args(spec_flt);
        assert_eq!(w_flt.len(), 1);
        assert_eq!(line_of(&sm, w_flt[0].0), 14);
        assert!(is_typedef(&ast, w_flt[0].1, "F"));
    }

    // Diagnosed orders: def then extern decl (the motivating example), duplicate def.
    let diag_orders = "\
template<class T> struct X {};
using L = long;
using C = char;
template struct X<L>;
extern template struct X<long>;
template struct X<char>;
template struct X<C>;
";
    for compat in [19, 22] {
        let (ast, sm, errors) = parse_at(diag_orders, compat, false);
        assert_eq!(errors, 2, "expected decl-after-def and duplicate-def errors");
        let tmpl = find_template(&ast, "X", DeclKind::ClassTemplate);

        let spec_long = find_spec_for_builtin(&ast, tmpl, BuiltinType::Long);
        let w_long = ast.spec_written_args(spec_long);
        assert_eq!(w_long.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_long[0].0), 4);
        assert_eq!(line_of(&sm, w_long[1].0), 5);
        assert!(is_typedef(&ast, w_long[0].1, "L"));
        assert_eq!(first_arg_view(&ast, w_long[1].1), TypeView::Builtin(BuiltinType::Long));

        let spec_char = find_spec_for_builtin(&ast, tmpl, BuiltinType::Char);
        let w_char = ast.spec_written_args(spec_char);
        assert_eq!(w_char.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_char[0].0), 6);
        assert_eq!(line_of(&sm, w_char[1].0), 7);
        assert_eq!(first_arg_view(&ast, w_char[0].1), TypeView::Builtin(BuiltinType::Char));
        assert!(is_typedef(&ast, w_char[1].1, "C"));
    }
}

#[test]
fn member_class_specializations_and_instantiations() {
    let src = "\
template<class T> struct A {
  template<class U> struct B {};
  struct Inner {};
};
using I = int;
using L = long;
using S = short;
template<> template<> struct A<int>::B<int>;
template<> template<> struct A<int>::B<__typeof_unqual__(const int)> {};
template<> template<> struct A<int>::B<S> {};
extern template struct A<int>::B<long>;
template struct A<int>::B<L>;
template<> struct A<int>::Inner;
template<> struct A<I>::Inner {};
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(src, compat, true);
        let a_tmpl = find_template(&ast, "A", DeclKind::ClassTemplate);
        let a_int = find_spec_for_builtin(&ast, a_tmpl, BuiltinType::Int);
        let b_tmpl = ast
            .decls
            .members(a_int)
            .find(|&m| {
                ast.decls.get(m).kind() == DeclKind::ClassTemplate
                    && ast
                        .decls
                        .get(m)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "B")
            })
            .expect("member class template A<int>::B");

        // Redeclared member class template explicit spec
        let b_int = find_spec_for_builtin(&ast, b_tmpl, BuiltinType::Int);
        let w_int = ast.spec_written_args(b_int);
        assert_eq!(w_int.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_int[0].0), 8);
        assert_eq!(line_of(&sm, w_int[1].0), 9);
        assert_eq!(first_arg_view(&ast, w_int[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(matches!(first_arg_view(&ast, w_int[1].1), TypeView::TypeOf { unqual: true, .. }));

        // Single-decl member class template explicit spec: zero overflow cost
        let b_short = find_spec_for_builtin(&ast, b_tmpl, BuiltinType::Short);
        assert!(ast.templates.spec_written_args_extra(b_short).is_none());
        let w_short = ast.spec_written_args(b_short);
        assert_eq!(w_short.len(), 1);
        assert_eq!(line_of(&sm, w_short[0].0), 10);
        assert!(is_typedef(&ast, w_short[0].1, "S"));

        // Redeclared member class template explicit instantiation
        let b_long = find_spec_for_builtin(&ast, b_tmpl, BuiltinType::Long);
        let w_long = ast.spec_written_args(b_long);
        assert_eq!(w_long.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_long[0].0), 11);
        assert_eq!(line_of(&sm, w_long[1].0), 12);
        assert_eq!(first_arg_view(&ast, w_long[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(&ast, w_long[1].1, "L"));

        // Non-template member class `Inner`: no own template arguments; each redecl
        // has its own DeclId with its own written qualifier.
        let inner = ast
            .decls
            .members(a_int)
            .find(|&m| {
                ast.decls.get(m).kind() == DeclKind::CXXRecord
                    && ast
                        .decls
                        .get(m)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "Inner")
            })
            .expect("A<int>::Inner");
        assert!(ast.spec_written_args(inner).is_empty());
    }
}

#[test]
fn variable_template_specializations_and_instantiations() {
    let src = "\
template<class T> int v = 0;
using I = int;
using L = long;
using S = short;
using D = double;
template<> extern int v<int>;
template<> int v<I> = 1;
template<> int v<S> = 2;
extern template int v<long>;
template int v<L>;
extern template int v<D>;
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(src, compat, true);
        let v_tmpl = find_template(&ast, "v", DeclKind::VarTemplate);

        // Redeclared variable template explicit specialization
        let v_int = find_spec_for_builtin(&ast, v_tmpl, BuiltinType::Int);
        let w_int = ast.spec_written_args(v_int);
        assert_eq!(w_int.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_int[0].0), 6);
        assert_eq!(line_of(&sm, w_int[1].0), 7);
        assert_eq!(first_arg_view(&ast, w_int[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(is_typedef(&ast, w_int[1].1, "I"));

        // Single-decl variable template explicit specialization: zero overflow cost
        let v_short = find_spec_for_builtin(&ast, v_tmpl, BuiltinType::Short);
        assert!(ast.templates.spec_written_args_extra(v_short).is_none());
        let w_short = ast.spec_written_args(v_short);
        assert_eq!(w_short.len(), 1);
        assert_eq!(line_of(&sm, w_short[0].0), 8);
        assert!(is_typedef(&ast, w_short[0].1, "S"));

        // Variable template explicit instantiations (decl + def)
        let v_long = find_spec_for_builtin(&ast, v_tmpl, BuiltinType::Long);
        let w_long = ast.spec_written_args(v_long);
        assert_eq!(w_long.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_long[0].0), 9);
        assert_eq!(line_of(&sm, w_long[1].0), 10);
        assert_eq!(first_arg_view(&ast, w_long[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(&ast, w_long[1].1, "L"));

        // Single variable template explicit instantiation
        let v_dbl = find_spec_for_builtin(&ast, v_tmpl, BuiltinType::Double);
        let w_dbl = ast.spec_written_args(v_dbl);
        assert_eq!(w_dbl.len(), 1, "compat={compat}");
        assert_eq!(line_of(&sm, w_dbl[0].0), 11);
        assert!(is_typedef(&ast, w_dbl[0].1, "D"));
    }
}

#[test]
fn function_template_specializations_and_instantiations() {
    let src = "\
template<class T> void f() {}
template<class T> void g(T) {}
template<class T> void h(T) {}
template<class T> void m(T) {}
using I = int;
using L = long;
template<> void f<int>();
template<> void f<__typeof_unqual__(const int)>() {}
template<> void f<I>();
template<> void g(int);
template<> void g<I>(int) {}
extern template void h<long>(long);
template void h<L>(L);
extern template void h(double);
template<> void m<int>(int);
extern template void m<I>(int);
template<> void m<decltype(0)>(int) {}
";
    for compat in [19, 22] {
        let (ast, sm, _) = parse_at(src, compat, true);

        // 1. Redeclared function template explicit specialization:
        //    each redecl has its own DeclId & args_as_written; spec_written_args
        //    returns all of them in source order from any DeclId, with zero overflow storage.
        let f_tmpl = find_template(&ast, "f", DeclKind::FunctionTemplate);
        let f_int = find_spec_for_builtin(&ast, f_tmpl, BuiltinType::Int);
        assert!(
            ast.templates.spec_written_args_extra(f_int).is_none(),
            "pure function explicit spec redecls need no overflow table entry"
        );
        let w_f = ast.spec_written_args(f_int);
        assert_eq!(w_f.len(), 3, "compat={compat}");
        assert_eq!(w_f.iter().map(|&(l, _)| line_of(&sm, l)).collect::<Vec<_>>(), vec![7, 8, 9]);
        assert_eq!(first_arg_view(&ast, w_f[0].1), TypeView::Builtin(BuiltinType::Int));
        assert!(matches!(first_arg_view(&ast, w_f[1].1), TypeView::TypeOf { unqual: true, .. }));
        assert!(is_typedef(&ast, w_f[2].1, "I"));
        // Calling with the latest redecl gives the exact same sequence.
        assert_eq!(ast.spec_written_args(ast.latest(f_int)).as_slice(), w_f.as_slice());

        // 2. Deduced explicit spec + explicit `<I>` redecl
        let g_tmpl = find_template(&ast, "g", DeclKind::FunctionTemplate);
        let g_int = find_spec_for_builtin(&ast, g_tmpl, BuiltinType::Int);
        let w_g = ast.spec_written_args(g_int);
        assert_eq!(w_g.len(), 1);
        assert_eq!(line_of(&sm, w_g[0].0), 11);
        assert!(is_typedef(&ast, w_g[0].1, "I"));

        // 3. Function template explicit instantiations writing `<...>`
        let h_tmpl = find_template(&ast, "h", DeclKind::FunctionTemplate);
        let h_long = find_spec_for_builtin(&ast, h_tmpl, BuiltinType::Long);
        let w_h = ast.spec_written_args(h_long);
        assert_eq!(w_h.len(), 2, "compat={compat}");
        assert_eq!(line_of(&sm, w_h[0].0), 12);
        assert_eq!(line_of(&sm, w_h[1].0), 13);
        assert_eq!(first_arg_view(&ast, w_h[0].1), TypeView::Builtin(BuiltinType::Long));
        assert!(is_typedef(&ast, w_h[1].1, "L"));

        // Deduced function template explicit instantiation: empty, zero overflow storage
        let h_dbl = find_spec_for_builtin(&ast, h_tmpl, BuiltinType::Double);
        assert!(ast.spec_written_args(h_dbl).is_empty());
        assert!(ast.templates.spec_written_args_extra(h_dbl).is_none());

        // 4. Mixed explicit spec + explicit inst + explicit spec: exact source order
        let m_tmpl = find_template(&ast, "m", DeclKind::FunctionTemplate);
        let m_int = find_spec_for_builtin(&ast, m_tmpl, BuiltinType::Int);
        let w_m = ast.spec_written_args(m_int);
        assert_eq!(w_m.len(), 3, "compat={compat}");
        assert_eq!(w_m.iter().map(|&(l, _)| line_of(&sm, l)).collect::<Vec<_>>(), vec![15, 16, 17]);
        assert_eq!(arg_list_str(&ast, w_m[0].1), "<int>");
        assert_eq!(arg_list_str(&ast, w_m[1].1), "<I>");
        assert!(matches!(first_arg_view(&ast, w_m[2].1), TypeView::Decltype { .. }));
    }
}
