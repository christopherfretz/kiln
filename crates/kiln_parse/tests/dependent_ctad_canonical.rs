//! Dependent CTAD placeholder canonicalization (WP-3710, spec/types.md §5.3).
//!
//! Inside a template, `A x(t)` and `K y(t)` for distinct class templates
//! `A` and `K` must have distinct canonical types (each a canonical
//! `DeducedTemplateSpecialization` naming its canonical template), not a
//! shared generic `DEPENDENT` node, while a non-dependent `A z(1)` still
//! canonicalizes to `A<int>`.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::DeclId;
use kiln_ast::types::{PrintOptions, Quals, TemplateName, TypeFlags, TypeView, print_type};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse<R>(src: &str, check: impl FnOnce(&Ast) -> R) -> R {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errors.is_empty(), "{errors:?}\n{src}");
    check(&tu.ast)
}

fn find_decl(ast: &Ast, kind: DeclKind, name: &str) -> DeclId {
    let mut matches = ast.decls.ids().filter(|&d| {
        ast.decls.get(d).kind() == kind
            && ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
    });
    let first = matches.next().unwrap_or_else(|| panic!("no {kind:?} named `{name}`"));
    ast.first(first)
}

fn find_pattern_var(ast: &Ast, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
                && ast.decls.get(d).ty().is_some_and(|t| ast.types.is_dependent(t))
        })
        .unwrap_or_else(|| panic!("no dependent Var named `{name}`"))
}

fn find_var_in_fn(ast: &Ast, fn_decl: DeclId, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast.decls.get(d).ctx() == Some(fn_decl)
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("no Var named `{name}` in {fn_decl:?}"))
}

#[test]
fn dependent_ctad_distinct_per_template() {
    let src = r"
template <class T> struct A { A(T); };
template <class T> struct K { K(T); };
template <class T> void f(T t) {
  A x(t);
  K y(t);
  A z(1);
}
";
    parse(src, |ast| {
        let a_tmpl = find_decl(ast, DeclKind::ClassTemplate, "A");
        let k_tmpl = find_decl(ast, DeclKind::ClassTemplate, "K");
        let f_tmpl = find_decl(ast, DeclKind::FunctionTemplate, "f");
        let f_pat =
            ast.template_info(f_tmpl).and_then(|t| t.pattern).expect("function template pattern");

        let x = find_var_in_fn(ast, f_pat, "x");
        let y = find_var_in_fn(ast, f_pat, "y");
        let z = find_var_in_fn(ast, f_pat, "z");

        let tx = ast.decls.get(x).ty().expect("x type");
        let ty = ast.decls.get(y).ty().expect("y type");
        let tz = ast.decls.get(z).ty().expect("z type");

        let cx = ast.types.canonical(tx);
        let cy = ast.types.canonical(ty);
        let cz = ast.types.canonical(tz);

        // Distinct per template, never collapsing to generic DEPENDENT.
        assert_ne!(cx, cy, "A x(t) and K y(t) must have distinct canonical types");
        assert_ne!(cx, kiln_ast::QualType::DEPENDENT);
        assert_ne!(cy, kiln_ast::QualType::DEPENDENT);

        // Each canonical type is a DTST naming its own canonical template.
        match ast.types.view(cx.ty()) {
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                assert_eq!(ast.types.template_decl(name), Some(a_tmpl));
                assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT));
            }
            other => panic!("expected canonical DTST for x, got {other:?}"),
        }
        match ast.types.view(cy.ty()) {
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                assert_eq!(ast.types.template_decl(name), Some(k_tmpl));
                assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT));
            }
            other => panic!("expected canonical DTST for y, got {other:?}"),
        }

        // Dependent deduction counts as deduced-as-dependent (clang DeducedType::isDeduced).
        assert!(ast.types.is_dependent(tx));
        assert!(!ast.types.flags(tx.ty()).contains(TypeFlags::UNDEDUCED));
        assert!(ast.types.is_dependent(ty));
        assert!(!ast.types.flags(ty.ty()).contains(TypeFlags::UNDEDUCED));

        // desugar_once must preserve the canonical type.
        assert_eq!(ast.types.desugar_once(tx), tx);
        assert_eq!(ast.types.desugar_once(ty), ty);

        // Printing prints the template name, not `<dependent type>`.
        let names = AstNames::new(ast);
        assert_eq!(print_type(&ast.types, &names, tx, PrintOptions::default()), "A");
        assert_eq!(print_type(&ast.types, &names, ty, PrintOptions::default()), "K");

        // Non-dependent `A z(1)` still canonicalizes to `A<int>`.
        assert!(!ast.types.is_dependent(tz));
        assert!(!ast.types.flags(tz.ty()).contains(TypeFlags::UNDEDUCED));
        let rec = ast.types.as_record(cz).expect("A<int> canonical record");
        let (_, spec) = ast.spec_info(rec).expect("A<int> specialization info");
        assert_eq!(ast.first(spec.template), a_tmpl);
    });
}

#[test]
fn dependent_ctad_redecl_qualified_and_alias() {
    let src = r"
namespace ns {
  template <class T> struct A;
  template <class T> struct A { A(T); };
}
using ns::A;
template <class T> using Al = ns::A<T>;

template <class T> void f(T t) {
  A x1(t);
  ns::A x2(t);
  const A x3(t);
  Al w(t);
}
";
    parse(src, |ast| {
        let a_tmpl = find_decl(ast, DeclKind::ClassTemplate, "A");
        let alias_tmpl = find_decl(ast, DeclKind::TypeAliasTemplate, "Al");

        let x1 = ast.decls.get(find_pattern_var(ast, "x1")).ty().unwrap();
        let x2 = ast.decls.get(find_pattern_var(ast, "x2")).ty().unwrap();
        let x3 = ast.decls.get(find_pattern_var(ast, "x3")).ty().unwrap();
        let w = ast.decls.get(find_pattern_var(ast, "w")).ty().unwrap();

        // Unqualified (via using-decl) and qualified spellings share one canonical type.
        assert_eq!(ast.types.canonical(x1), ast.types.canonical(x2));
        // `const A` has the same canonical base type with const qualifier.
        assert_eq!(ast.types.canonical(x1).ty(), ast.types.canonical(x3).ty());
        assert_ne!(ast.types.canonical(x1), ast.types.canonical(x3));
        assert!(Quals::from_bits(ast.types.canonical(x3).quals_bits()).is_const());

        // Alias template `Al` has its own canonical DTST distinct from `A`, matching clang.
        assert_ne!(ast.types.canonical(x1), ast.types.canonical(w));
        match ast.types.canonical_view(x1) {
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                assert_eq!(ast.types.template_decl(name), Some(a_tmpl));
            }
            other => panic!("expected DTST for x1, got {other:?}"),
        }
        match ast.types.canonical_view(w) {
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                assert_eq!(ast.types.template_decl(name), Some(alias_tmpl));
            }
            other => panic!("expected DTST for w, got {other:?}"),
        }
    });
}

#[test]
fn dependent_ctad_ttp_member_and_instantiation() {
    let src = r"
template <class T> struct A { A(T); };
template <class T> struct K { K(T); };

template <template <class> class TT, template <class> class UU, class T>
void ft(T t) {
  TT x(t);
  UU y(t);
}

template <class T> struct Outer {
  template <class U> struct M1 { M1(U); };
  template <class U> struct M2 { M2(U); };
  void fm(T t) {
    M1 m1(t);
    M2 m2(t);
    M1 m1c(1);
  }
};

template <class T> void fi(T t) {
  A ix(t);
  K iy(t);
}

void use() {
  fi(1);
  ft<A, K>(1);
  Outer<int> o;
  o.fm(1);
}
";
    parse(src, |ast| {
        // Template template parameters TT vs UU.
        let ft_pat = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "ft"))
            .unwrap()
            .pattern
            .unwrap();
        let tx = ast.decls.get(find_var_in_fn(ast, ft_pat, "x")).ty().unwrap();
        let ty = ast.decls.get(find_var_in_fn(ast, ft_pat, "y")).ty().unwrap();
        assert_ne!(ast.types.canonical(tx), ast.types.canonical(ty));
        match ast.types.canonical_view(tx) {
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                assert!(matches!(
                    ast.types.template_name_view(name),
                    TemplateName::CanonTemplateTemplateParm { depth: 0, index: 0, .. }
                ));
            }
            other => panic!("expected canonical TTP DTST, got {other:?}"),
        }

        // Member class templates M1 vs M2 (and M1 m1(t) vs M1 m1c(1)).
        let m1 = ast.decls.get(find_pattern_var(ast, "m1")).ty().unwrap();
        let m2 = ast.decls.get(find_pattern_var(ast, "m2")).ty().unwrap();
        let m1c = ast.decls.get(find_pattern_var(ast, "m1c")).ty().unwrap();
        assert_ne!(ast.types.canonical(m1), ast.types.canonical(m2));
        assert_eq!(ast.types.canonical(m1), ast.types.canonical(m1c));

        // Instantiated `fi<int>` deduces concrete `A<int>` and `K<int>`.
        let a_tmpl = find_decl(ast, DeclKind::ClassTemplate, "A");
        let k_tmpl = find_decl(ast, DeclKind::ClassTemplate, "K");
        let inst_first = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Var
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "ix")
                    && ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t))
            })
            .expect("instantiated ix");
        let inst_second = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Var
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "iy")
                    && ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t))
            })
            .expect("instantiated iy");
        let rec_x = ast
            .types
            .as_record(ast.types.canonical(ast.decls.get(inst_first).ty().unwrap()))
            .unwrap();
        let rec_y = ast
            .types
            .as_record(ast.types.canonical(ast.decls.get(inst_second).ty().unwrap()))
            .unwrap();
        assert_eq!(ast.first(ast.spec_info(rec_x).unwrap().1.template), a_tmpl);
        assert_eq!(ast.first(ast.spec_info(rec_y).unwrap().1.template), k_tmpl);
    });
}

#[test]
fn dependent_ctad_nttp_declref_keeps_template() {
    let src = r"
template <class T> struct A { T v; constexpr A(T x) : v(x) {} };
template <class T> struct K { T v; constexpr K(T x) : v(x) {} };
template <A V> void fa() { auto r1 = V; }
template <K V> void fk() { auto r2 = V; }
";
    parse(src, |ast| {
        let a_tmpl = find_decl(ast, DeclKind::ClassTemplate, "A");
        let k_tmpl = find_decl(ast, DeclKind::ClassTemplate, "K");
        let first_fn = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "fa"))
            .unwrap()
            .pattern
            .unwrap();
        let second_fn = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "fk"))
            .unwrap()
            .pattern
            .unwrap();
        let r1 = find_var_in_fn(ast, first_fn, "r1");
        let r2 = find_var_in_fn(ast, second_fn, "r2");
        let e1 = ast.decls.var(r1).unwrap().init.expect("r1 init");
        let e2 = ast.decls.var(r2).unwrap().init.expect("r2 init");
        assert_eq!(ast.exprs.get(e1).kind(), ExprKind::DeclRefExpr);
        assert_eq!(ast.exprs.get(e2).kind(), ExprKind::DeclRefExpr);
        let t1 = ast.types.canonical(ast.exprs.get(e1).ty());
        let t2 = ast.types.canonical(ast.exprs.get(e2).ty());
        assert_ne!(t1, t2);
        assert_ne!(t1, kiln_ast::QualType::DEPENDENT);
        assert_ne!(t2, kiln_ast::QualType::DEPENDENT);
        match ast.types.view(t1.ty()) {
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                assert_eq!(ast.types.template_decl(name), Some(a_tmpl));
            }
            other => panic!("expected DTST for A NTTP ref, got {other:?}"),
        }
        match ast.types.view(t2.ty()) {
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                assert_eq!(ast.types.template_decl(name), Some(k_tmpl));
            }
            other => panic!("expected DTST for K NTTP ref, got {other:?}"),
        }
    });
}

/// The placeholder's type as the pattern's expression `e` has it: the
/// expression's own type, or a new-expression's allocated pointee.
fn placeholder_of(ast: &Ast, e: kiln_ast::ExprId) -> kiln_ast::QualType {
    let ty = ast.exprs.get(e).ty();
    if ast.exprs.get(e).kind() == ExprKind::CXXNewExpr {
        return ast.types.pointee(ty).expect("a new-expression's pointer type");
    }
    ty
}

/// WP-3880 ([temp.dep.expr]/3): in a pattern, a placeholder for a
/// deduced class type deduced from a type-dependent initializer, and
/// any one naming a template template parameter, is the dependent
/// placeholder (`deduced: Some(DEPENDENT)`), never an undeduced one
/// (`deduced: None`), and its expression is type-dependent: `new H2(t)`,
/// `new H2{t}`, `TT(i)`, `TT{i}`, `new TT(i)`; a variable `TT f(i)` has
/// the dependent placeholder as its type.
#[test]
fn dependent_ctad_expression_types_in_pattern() {
    let src = r"
template <class T> struct H2 { H2(T) {} };
template <class T, template <class> class TT> void pat(T t, int i) {
  auto *a = new H2(t);
  auto b = new H2{t};
  auto c = TT(i);
  auto d = TT{i};
  auto *e = new TT(i);
  TT f(i);
}
";
    parse(src, |ast| {
        let pat = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "pat"))
            .unwrap()
            .pattern
            .unwrap();
        for name in ["a", "b", "c", "d", "e"] {
            let v = find_var_in_fn(ast, pat, name);
            let init = ast.decls.var(v).unwrap().init.expect("initializer");
            assert!(
                ast.exprs.get(init).is_type_dependent(),
                "`{name}`'s initializer is not type-dependent"
            );
            let p = placeholder_of(ast, init);
            match ast.types.view(p.ty()) {
                TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                    assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT), "`{name}`");
                }
                other => panic!("`{name}`: expected a DTST, got {other:?}"),
            }
            assert!(ast.types.is_dependent(p), "`{name}`'s placeholder is not dependent");
            assert!(
                ast.types.is_dependent(ast.decls.get(v).ty().unwrap()),
                "`{name}`'s declared type was deduced in the pattern"
            );
        }
        let f = find_var_in_fn(ast, pat, "f");
        match ast.types.view(ast.decls.get(f).ty().unwrap().ty()) {
            TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT), "`f`");
            }
            other => panic!("`f`: expected a DTST, got {other:?}"),
        }
    });
}

/// WP-3916 & WP-3917: in a pattern, a range-for loop variable over a
/// dependent range (`for (H2 h_dep : a)`) or with a template template
/// parameter (`for (TT h_ttp : b)`) gets the dependent placeholder
/// (`deduced: Some(DEPENDENT)`), while a non-dependent range
/// (`for (H2 h_eager : b)`) deduces eagerly (`H2<int>`). Likewise,
/// parenthesised `new (H2)(t)`, `new (H2){t}` and `new (TT)(i)` get
/// `deduced: Some(DEPENDENT)` and are type-dependent, while value-dependent
/// `new (H2)(N)` deduces eagerly (`H2<int>`) and is not type-dependent.
#[test]
fn range_for_and_paren_new_ctad_in_pattern() {
    let src = r"
template <class T> struct H2 { H2(T) {} };
template <class T, int N, template <class> class TT> void pat(T t, int i) {
  T dep[1] = {t};
  int nondep[1] = {N};
  int dep_bound[N] = {1};
  for (H2 h_dep : dep) {}
  for (const H2 h_const : dep) {}
  for (H2 h_bound : dep_bound) {}
  for (TT h_ttp : nondep) {}
  for (H2 h_eager : nondep) {}
  auto *p_paren = new (H2)(t);
  auto *p_list = new (H2){t};
  auto *p_ttp = new (TT)(i);
  auto *p_valdep = new (H2)(N);
}
";
    parse(src, |ast| {
        let pat = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "pat"))
            .unwrap()
            .pattern
            .unwrap();
        for name in ["h_dep", "h_const", "h_bound", "h_ttp"] {
            let v = find_var_in_fn(ast, pat, name);
            let ty = ast.decls.get(v).ty().unwrap();
            match ast.types.view(ty.ty()) {
                TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                    assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT), "`{name}`");
                }
                other => panic!("`{name}`: expected a DTST, got {other:?}"),
            }
            assert!(ast.types.is_dependent(ty), "`{name}` is not dependent");
        }
        let h_eager = find_var_in_fn(ast, pat, "h_eager");
        let eager_ty = ast.decls.get(h_eager).ty().unwrap();
        assert!(!ast.types.is_dependent(eager_ty), "`h_eager` should deduce eagerly");
        match ast.types.view(eager_ty.ty()) {
            TypeView::DeducedTemplateSpecialization { deduced: Some(d), .. } => {
                assert_ne!(d, kiln_ast::QualType::DEPENDENT, "`h_eager` deduced as DEPENDENT");
            }
            other => panic!("`h_eager`: expected deduced DTST, got {other:?}"),
        }
        for name in ["p_paren", "p_list", "p_ttp"] {
            let v = find_var_in_fn(ast, pat, name);
            let init = ast.decls.var(v).unwrap().init.expect("initializer");
            assert!(
                ast.exprs.get(init).is_type_dependent(),
                "`{name}`'s initializer is not type-dependent"
            );
            let p = placeholder_of(ast, init);
            match ast.types.view(p.ty()) {
                TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                    assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT), "`{name}`");
                }
                other => panic!("`{name}`: expected a DTST, got {other:?}"),
            }
        }
        let p_valdep = find_var_in_fn(ast, pat, "p_valdep");
        let valdep_init = ast.decls.var(p_valdep).unwrap().init.expect("initializer");
        assert!(
            !ast.exprs.get(valdep_init).is_type_dependent(),
            "`p_valdep` should deduce eagerly and not be type-dependent"
        );
        let p = placeholder_of(ast, valdep_init);
        assert!(!ast.types.is_dependent(p), "`p_valdep` pointee should not be dependent");
        assert!(ast.types.as_record(p).is_some(), "`p_valdep` pointee should deduce to H2<int>");
    });
}

/// WP-3912: variable templates whose declared type is a class-template
/// placeholder keep the dependent placeholder in the pattern for TTP or
/// type-dependent initializers, deduce eagerly for value-dependent-only
/// initializers (`vn(N)`), and deduce at instantiation for all forms.
#[test]
fn var_template_ctad_in_pattern_and_instantiation() {
    let src = r"
template <class T> struct H2 { T v; constexpr H2(T x) : v(x) {} };
template <template <class> class TT> inline TT vt(1.5);
template <class T> inline H2 vd(T{});
template <int N> inline H2 vn(N);
int a = sizeof(vt<H2>.v);
int b = sizeof(vd<int>.v);
int c = vn<3>.v;
";
    parse(src, |ast| {
        for name in ["vt", "vd"] {
            let pat = ast
                .template_info(find_decl(ast, DeclKind::VarTemplate, name))
                .unwrap()
                .pattern
                .unwrap();
            let ty = ast.decls.get(pat).ty().unwrap();
            match ast.types.view(ty.ty()) {
                TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                    assert_eq!(deduced, Some(kiln_ast::QualType::DEPENDENT), "`{name}`");
                }
                other => panic!("`{name}`: expected dependent DTST, got {other:?}"),
            }
        }
        let vn_pat = ast
            .template_info(find_decl(ast, DeclKind::VarTemplate, "vn"))
            .unwrap()
            .pattern
            .unwrap();
        let vn_ty = ast.decls.get(vn_pat).ty().unwrap();
        assert!(!ast.types.is_dependent(vn_ty), "`vn` should deduce eagerly as H2<int>");
        assert!(ast.types.as_record(vn_ty).is_some(), "`vn` should deduce to H2<int>");
    });
}

/// WP-3902: in a template pattern, a `new`-expression with a non-dependent
/// allocated type builds its initializer whenever the initializer is not
/// type-dependent and contains no unexpanded pack (matching clang), even when
/// a placement argument is dependent; type-dependent / pack initializers and
/// dependent allocated types keep `ParenListExpr` / dependent `InitListExpr`.
#[test]
fn dependent_placement_new_builds_non_dependent_initializer_in_pattern() {
    use kiln_ast::expr::ExprKind;
    let src = r"
inline void *operator new(decltype(sizeof 0), void *p) noexcept { return p; }
struct X { int v; X(int x) : v(x) {} X() : v(0) {} };
struct Agg { int a, b; };
template <class T> struct H2 { T v; H2(T x) : v(x) {} };
template <class T, int N, class P> void pat(P buf, T t) {
  auto *p_ctor = new (buf) X(4);
  auto *p_list = new (buf) X{4};
  auto *p_ctad = new (buf) H2(4);
  auto *p_int = new (buf) int(4);
  auto *p_agg = new (buf) Agg{1, 2};
  auto *p_pagg = new (buf) Agg(1, 2);
  auto *p_valdep = new (buf) X(N);
  auto *p_noplace = new (H2)(N);
  auto *p_dep_init = new (buf) X(t);
  auto *p_dep_type = new (buf) T(4);
}
";
    parse(src, |ast| {
        let pat = ast
            .template_info(find_decl(ast, DeclKind::FunctionTemplate, "pat"))
            .unwrap()
            .pattern
            .unwrap();
        let new_init_of = |name: &str| {
            let v = find_var_in_fn(ast, pat, name);
            let new_e = ast.decls.var(v).unwrap().init.expect("new expr");
            assert_eq!(ast.exprs.get(new_e).kind(), ExprKind::CXXNewExpr, "`{name}`");
            let x = ast.exprs.new_extra(new_e);
            (x.operator_new, x.init.map(|i| ast.exprs.get(i).kind()))
        };
        for name in ["p_ctor", "p_list", "p_ctad", "p_valdep"] {
            let (op, init) = new_init_of(name);
            assert!(op.is_none(), "`{name}` has dependent placement so operator new is deferred");
            assert_eq!(init, Some(ExprKind::CXXConstructExpr), "`{name}` builds CXXConstructExpr");
        }
        assert_eq!(new_init_of("p_int"), (None, Some(ExprKind::IntegerLiteral)));
        assert_eq!(new_init_of("p_agg"), (None, Some(ExprKind::InitListExpr)));
        assert_eq!(new_init_of("p_pagg"), (None, Some(ExprKind::CXXParenListInitExpr)));
        let (op, init) = new_init_of("p_noplace");
        assert!(op.is_some(), "`p_noplace` has non-dependent placement so operator new resolves");
        assert_eq!(init, Some(ExprKind::CXXConstructExpr));
        for name in ["p_dep_init", "p_dep_type"] {
            let (op, init) = new_init_of(name);
            assert!(op.is_none(), "`{name}` defers operator new");
            assert_eq!(init, Some(ExprKind::ParenListExpr), "`{name}` keeps ParenListExpr");
        }
    });
}
