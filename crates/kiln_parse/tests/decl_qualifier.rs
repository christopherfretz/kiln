//! Written nested-name-specifiers on declarations (`Ast::decl_qualifier`,
//! WP-3690) and explicit instantiations (`Ast::explicit_inst_qualifiers`,
//! WP-3721; spec/ast.md §4.2): declarator-ids (out-of-line members, static
//! data members, nested classes, namespace-qualified definitions, explicit
//! specializations, member templates, qualified friends), `using enum`,
//! `using` (consistent with `Ast::using_qualifier`), and explicit
//! instantiations of members, classes, and templates (in source order,
//! including unqualified and no-effect directives).
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::consts::Scalar;
use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::dump::AstNames;
use kiln_ast::ids::DeclId;
use kiln_ast::types::{ArgView, Nns, TypeView, write_nns};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse(src: &str) -> (Ast, SourceManager) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "unexpected parse/sema errors");
    drop(engine);
    (tu.ast, sm)
}

fn parse_any(src: &str) -> (Ast, SourceManager, u32) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errors = engine.error_count();
    drop(engine);
    (tu.ast, sm, errors)
}

fn nns_str(ast: &Ast, nns: kiln_ast::ids::NnsId) -> String {
    let names = AstNames::new(ast);
    let mut out = String::new();
    write_nns(&ast.types, &names, nns, &mut out);
    out
}

fn expl_inst_quals(ast: &Ast, sm: &SourceManager, d: DeclId) -> Vec<(u32, u32, Option<String>)> {
    ast.explicit_inst_qualifiers(d)
        .map(|(loc, nns)| {
            let lc = sm.line_col(loc).expect("file location");
            (lc.line, lc.col, nns.map(|n| nns_str(ast, n)))
        })
        .collect()
}

fn line_of(ast: &Ast, sm: &SourceManager, d: DeclId) -> u32 {
    let loc = ast.decls.get(d).loc();
    sm.line_col(loc).map_or(0, |lc| lc.line)
}

fn qual_str(ast: &Ast, d: DeclId) -> Option<String> {
    let nns = ast.decl_qualifier(d)?;
    let names = AstNames::new(ast);
    let mut out = String::new();
    write_nns(&ast.types, &names, nns, &mut out);
    Some(out)
}

fn decl_at(ast: &Ast, sm: &SourceManager, line: u32, kind: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| ast.decls.get(d).kind() == kind && line_of(ast, sm, d) == line)
        .unwrap_or_else(|| panic!("no {kind:?} at line {line}"))
}

#[test]
fn rejected_block_qualified_function_keeps_its_parameter_in_the_lexical_scope() {
    let (ast, sm, errors) = parse_any(
        "namespace n { using T = short; int f(T); }\n\
         void outer() {\n\
           using T = int;\n\
           extern int ::n::f(T bx);\n\
         }\n",
    );
    assert_eq!(errors, 1);
    let n = decl_at(&ast, &sm, 1, DeclKind::Namespace);
    let outer = decl_at(&ast, &sm, 2, DeclKind::Function);
    let bx = decl_at(&ast, &sm, 4, DeclKind::ParmVar);
    let param = ast.decls.get(bx);
    assert_eq!(param.ctx(), Some(outer));
    assert_eq!(ast.types.canonical(param.ty().expect("parameter type")), kiln_ast::QualType::INT);
    assert!(ast.lookup_local(n, param.name()).is_empty());
    assert!(!ast.members(n).any(|d| d == bx));
    let f = kiln_ast::names::DeclName::ident(ast.symbols().intern("f"));
    assert_eq!(ast.lookup_local(n, f).iter_ordinary().count(), 1);
}

const ALL_SHAPES: &str = "\
template <class T, int> struct P { void f(); static int s; };
namespace n {
  constexpr int k = 1, j = 1;
  void g();
  void g2();
  void h();
  template <class T> void ft() {}
  template <class T> int vt = 0;
}
namespace na = n;
template <class T> struct P<T, n::j> { void f(); static int s; };
template <class T> void P<T, n::k>::f() {}
void n::g() {}
void ::n::g2() {}
void na::h() {}
template <int> struct Q {
  static int s;
  enum E { e };
  void m();
  struct Inner;
  template <class U> void tm(U);
};
template <int N> int Q<N>::s = 0;
template <int N> void Q<N>::m() {}
template <int N> struct Q<N>::Inner { int x; };
template <int N> template <class U> void Q<N>::tm(U) {}
constexpr int make(int) { return 1; }
template <> int Q<sizeof(make(0))>::s = 5;
template <> void Q<sizeof(make(0))>::m() {}
struct Pl { static int s; static int t; };
template <int> using AL = Pl;
int AL<sizeof(make(0))>::s = 2;
typedef Pl TD;
int TD::t = 3;
using enum Q<sizeof(make(0))>::E;
enum LocalE { le };
using enum LocalE;
using n::g;
template int Q<2>::s;
template void Q<2>::m();
template struct Q<2>::Inner;
template struct Q<3>;
template void n::ft<int>();
template int n::vt<int>;
namespace m {
  template <class T> struct X {};
  struct F { void h(); };
}
template struct m::X<int>;
struct Host {
  friend void m::F::h();
  friend struct m::X<int>;
  friend struct m::F;
  friend void uf();
};
";

#[test]
#[allow(clippy::too_many_lines)]
fn written_qualifiers_for_declarators_using_enum_friends_and_insts() {
    let (ast, sm) = parse(ALL_SHAPES);

    // Out-of-line member of a partial specialization: keeps `P<T, n::k>::`,
    // not the canonical/partial's `P<T, n::j>::` or `P<T, 1>::`.
    let pf = decl_at(&ast, &sm, 12, DeclKind::CXXMethod);
    assert_eq!(qual_str(&ast, pf).as_deref(), Some("P<T, n::k>::"));
    assert_eq!(qual_str(&ast, ast.first(pf)), None);

    // Namespace-qualified, global-qualified, and namespace-alias-qualified defs.
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 13, DeclKind::Function)).as_deref(), Some("n::"));
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 14, DeclKind::Function)).as_deref(),
        Some("::n::")
    );
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 15, DeclKind::Function)).as_deref(), Some("na::"));
    // Unqualified in-namespace declarations stay `None`.
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 4, DeclKind::Function)), None);

    // Out-of-line static data member, member function, nested class, and member template.
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 23, DeclKind::Var)).as_deref(), Some("Q<N>::"));
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 24, DeclKind::CXXMethod)).as_deref(),
        Some("Q<N>::")
    );
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 25, DeclKind::CXXRecord)).as_deref(),
        Some("Q<N>::")
    );
    let tm_pat = decl_at(&ast, &sm, 26, DeclKind::CXXMethod);
    let tm_tmpl = ast.described_template(tm_pat).expect("member function template");
    assert_eq!(qual_str(&ast, tm_pat).as_deref(), Some("Q<N>::"));
    assert_eq!(qual_str(&ast, tm_tmpl).as_deref(), Some("Q<N>::"));
    assert_eq!(qual_str(&ast, ast.first(tm_tmpl)), None);

    // Explicit specializations of members with an unevaluated expression arg.
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 28, DeclKind::Var)).as_deref(),
        Some("Q<sizeof (make(0))>::")
    );
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 29, DeclKind::CXXMethod)).as_deref(),
        Some("Q<sizeof (make(0))>::")
    );

    // Alias template specialization and typedef kept as written.
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 32, DeclKind::Var)).as_deref(),
        Some("AL<sizeof (make(0))>::")
    );
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 34, DeclKind::Var)).as_deref(), Some("TD::"));

    // `using enum` with and without a qualifier, plus `using` consistency.
    assert_eq!(
        qual_str(&ast, decl_at(&ast, &sm, 35, DeclKind::UsingEnum)).as_deref(),
        Some("Q<sizeof (make(0))>::")
    );
    assert_eq!(qual_str(&ast, decl_at(&ast, &sm, 37, DeclKind::UsingEnum)), None);
    let using_g = decl_at(&ast, &sm, 38, DeclKind::Using);
    assert_eq!(ast.decl_qualifier(using_g), ast.using_qualifier(using_g));
    assert_eq!(qual_str(&ast, using_g).as_deref(), Some("n::"));

    // Explicit instantiations of members of `Q<2>`, unqualified `Q<3>`,
    // qualified `m::X<int>`, and qualified `n::ft<int>` / `n::vt<int>`.
    let q_tmpl = decl_at(&ast, &sm, 16, DeclKind::ClassTemplate);
    let q_specs = ast.templates.specs_of(q_tmpl);
    let find_q = |want_val: i128| -> DeclId {
        q_specs
            .iter()
            .copied()
            .find(|&s| {
                let Some((_, si)) = ast.spec_info(s) else { return false };
                let args = ast.types.args(si.args);
                args.first().is_some_and(|a| match a.view() {
                    ArgView::Value { value, .. } => matches!(
                        ast.consts.scalar(value),
                        Some(Scalar::Int { bits, .. }) if bits.to_i128() == Some(want_val)
                    ),
                    _ => false,
                })
            })
            .unwrap_or_else(|| panic!("no Q<{want_val}> specialization"))
    };
    let q2 = find_q(2);
    let member_of = |rec: DeclId, name: &str| -> DeclId {
        ast.decls
            .members(rec)
            .find(|&d| {
                ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("no member {name}"))
    };
    // Explicit instantiations are recorded in `Ast::explicit_inst_qualifiers`
    // (not in `Ast::decl_qualifier`, which stays `None` for instantiated
    // entities whose own declaration came from the template pattern).
    assert_eq!(qual_str(&ast, member_of(q2, "s")), None);
    assert_eq!(qual_str(&ast, member_of(q2, "m")), None);
    assert_eq!(qual_str(&ast, member_of(q2, "Inner")), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, member_of(q2, "s")),
        vec![(39, 1, Some("Q<2>::".into()))]
    );
    assert_eq!(
        expl_inst_quals(&ast, &sm, member_of(q2, "m")),
        vec![(40, 1, Some("Q<2>::".into()))]
    );
    assert_eq!(
        expl_inst_quals(&ast, &sm, member_of(q2, "Inner")),
        vec![(41, 1, Some("Q<2>::".into()))]
    );

    let q3 = find_q(3);
    assert_eq!(qual_str(&ast, q3), None);
    assert_eq!(expl_inst_quals(&ast, &sm, q3), vec![(42, 1, None)]);
    assert_eq!(qual_str(&ast, member_of(q3, "s")), None);
    assert!(expl_inst_quals(&ast, &sm, member_of(q3, "s")).is_empty());

    let ft_tmpl = decl_at(&ast, &sm, 7, DeclKind::FunctionTemplate);
    let ft_int = ast.templates.specs_of(ft_tmpl)[0];
    assert_eq!(qual_str(&ast, ft_int), None);
    assert_eq!(expl_inst_quals(&ast, &sm, ft_int), vec![(43, 1, Some("n::".into()))]);

    let vt_tmpl = decl_at(&ast, &sm, 8, DeclKind::VarTemplate);
    let vt_int = ast.templates.specs_of(vt_tmpl)[0];
    assert_eq!(qual_str(&ast, vt_int), None);
    assert_eq!(expl_inst_quals(&ast, &sm, vt_int), vec![(44, 1, Some("n::".into()))]);

    let x_tmpl = decl_at(&ast, &sm, 46, DeclKind::ClassTemplate);
    let x_int = ast.templates.specs_of(x_tmpl)[0];
    assert_eq!(qual_str(&ast, x_int), None);
    assert_eq!(expl_inst_quals(&ast, &sm, x_int), vec![(49, 1, Some("m::".into()))]);

    // Qualified and unqualified friends.
    let host = decl_at(&ast, &sm, 50, DeclKind::CXXRecord);
    let friends: Vec<DeclId> =
        ast.decls.members(host).filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend).collect();
    assert_eq!(friends.len(), 4);
    assert_eq!(qual_str(&ast, friends[0]).as_deref(), Some("m::F::"));
    if let FriendTarget::Decl(befriended) = ast.decls.friend_target(friends[0]) {
        assert_eq!(qual_str(&ast, befriended).as_deref(), Some("m::F::"));
        assert_eq!(qual_str(&ast, ast.first(befriended)), None);
    } else {
        panic!("expected friend decl target");
    }
    assert_eq!(qual_str(&ast, friends[1]).as_deref(), Some("m::"));
    assert_eq!(qual_str(&ast, friends[2]).as_deref(), Some("m::"));
    assert_eq!(qual_str(&ast, friends[3]), None);
}

/// Two declarations of the same explicit specialization (`Q<1>::s` and
/// `Q<sizeof(one(0))>::s`, both `Q<1>` after conversion) name one entity
/// yet keep their two distinct written qualifiers.
#[test]
fn two_specializations_same_entity_keep_distinct_written_qualifiers() {
    let src = "\
template <int> struct Q { static int s; };
constexpr char one(int) { return 1; }
template <> int Q<1>::s;
template <> int Q<sizeof(one(0))>::s = 5;
";
    let (ast, sm) = parse(src);
    let d1 = decl_at(&ast, &sm, 3, DeclKind::Var);
    let d2 = decl_at(&ast, &sm, 4, DeclKind::Var);
    assert_ne!(d1, d2);
    assert_eq!(ast.first(d1), ast.first(d2), "both declarations name Q<1>::s");
    let q1 = ast.decl_qualifier(d1).expect("Q<1>::");
    let q2 = ast.decl_qualifier(d2).expect("Q<sizeof (one(0))>::");
    assert_ne!(q1, q2, "distinct written qualifiers");
    assert!(ast.types.same_nns(q1, q2), "same canonical qualifier");
    assert_eq!(qual_str(&ast, d1).as_deref(), Some("Q<1>::"));
    assert_eq!(qual_str(&ast, d2).as_deref(), Some("Q<sizeof (one(0))>::"));
}

/// The returned `Nns` keeps full sugar: alias template specialization (`AL`),
/// typedef (`TD`), namespace alias (`na`), and written expression template
/// arguments (`ArgView::Expr`), never only canonical/converted forms.
#[test]
fn alias_template_typedef_and_written_expr_args_keep_sugar() {
    let (ast, sm) = parse(ALL_SHAPES);

    let al_var = decl_at(&ast, &sm, 32, DeclKind::Var);
    let al_nns = ast.decl_qualifier(al_var).expect("AL<...>::");
    let Nns::Type { ty: al_ty, .. } = ast.types.nns_view(al_nns) else {
        panic!("expected Nns::Type for AL<...>::");
    };
    let TypeView::TemplateSpecialization { alias, args, .. } = ast.types.view(al_ty.ty()) else {
        panic!("expected TemplateSpecialization for AL<...>::");
    };
    assert!(alias, "AL<...>:: must keep alias template specialization sugar");
    assert!(
        matches!(ast.types.args(args)[0].view(), ArgView::Expr { .. }),
        "AL<sizeof(make(0))>:: must keep expression argument as written"
    );

    let td_var = decl_at(&ast, &sm, 34, DeclKind::Var);
    let td_nns = ast.decl_qualifier(td_var).expect("TD::");
    let Nns::Type { ty: td_ty, .. } = ast.types.nns_view(td_nns) else {
        panic!("expected Nns::Type for TD::");
    };
    assert!(
        matches!(ast.types.view(td_ty.ty()), TypeView::Typedef { .. }),
        "TD:: must keep typedef sugar"
    );

    let na_fn = decl_at(&ast, &sm, 15, DeclKind::Function);
    let na_nns = ast.decl_qualifier(na_fn).expect("na::");
    assert!(
        matches!(ast.types.nns_view(na_nns), Nns::NamespaceAlias { .. }),
        "na:: must keep namespace alias sugar"
    );

    let q_spec_var = decl_at(&ast, &sm, 28, DeclKind::Var);
    let q_nns = ast.decl_qualifier(q_spec_var).expect("Q<sizeof (make(0))>::");
    let Nns::Type { ty: q_ty, .. } = ast.types.nns_view(q_nns) else {
        panic!("expected Nns::Type for Q<sizeof (make(0))>::");
    };
    let TypeView::TemplateSpecialization { alias: false, args: q_args, .. } =
        ast.types.view(q_ty.ty())
    else {
        panic!("expected class TemplateSpecialization for Q<sizeof (make(0))>::");
    };
    assert!(
        matches!(ast.types.args(q_args)[0].view(), ArgView::Expr { .. }),
        "Q<sizeof(make(0))>:: must keep expression argument as written"
    );
}

/// WP-3721 (spec/ast.md §4.2): every explicit instantiation's written
/// qualifier is recorded in source order with its `extern`/`template`
/// keyword location, including unqualified (`None`) and multiple directives
/// targeting the same member, class, member class, function template, or
/// variable template.
#[test]
#[allow(clippy::too_many_lines)]
fn multiple_explicit_instantiations_keep_every_written_qualifier_in_order() {
    use kiln_ast::types::BuiltinType as B;
    let src = "\
namespace n {
  template <class T> struct S {
    int f();
    static int v;
    struct Inner { int k; };
  };
  template <class T> int S<T>::f() { return 0; }
  template <class T> int S<T>::v = 1;
  template <class T> void g(T) {}
  template <class T> int vt = sizeof(T);
}
namespace a = n;
extern template int n::S<int>::f();
template int a::S<int>::f();
extern template int n::S<int>::v;
template int a::S<int>::v;
extern template struct n::S<long>;
template struct a::S<long>;
extern template struct n::S<short>::Inner;
template struct a::S<short>::Inner;
extern template void n::g<int>(int);
template void a::g<int>(int);
extern template int n::vt<int>;
template int a::vt<int>;
namespace n {
  extern template struct S<char>;
  template struct S<char>;
}
extern template struct n::S<float>;
extern template struct a::S<float>;
";
    let (ast, sm) = parse(src);

    let find_tmpl = |kind: DeclKind, name: &str| -> DeclId {
        ast.decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == kind
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("no {kind:?} {name}"))
    };
    let s_tmpl = find_tmpl(DeclKind::ClassTemplate, "S");
    let find_s = |want: kiln_ast::types::BuiltinType| -> DeclId {
        ast.templates
            .specs_of(s_tmpl)
            .iter()
            .copied()
            .find(|&d| {
                let Some((_, si)) = ast.spec_info(d) else { return false };
                let args = ast.types.args(si.args);
                args.first().is_some_and(|a| match a.view() {
                    ArgView::Type(q) => {
                        matches!(ast.types.view(q.ty()), TypeView::Builtin(b) if b == want)
                    }
                    _ => false,
                })
            })
            .unwrap_or_else(|| panic!("no S<{want:?}>"))
    };
    let member_of = |rec: DeclId, name: &str| -> DeclId {
        ast.decls
            .members(rec)
            .find(|&d| {
                ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("no member {name}"))
    };

    // Member function and static data member of `S<int>`: two qualifiers each.
    let s_int = find_s(B::Int);
    let s_int_f = member_of(s_int, "f");
    let s_int_v = member_of(s_int, "v");
    assert_eq!(ast.decl_qualifier(s_int_f), None);
    assert_eq!(ast.decl_qualifier(s_int_v), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_int_f),
        vec![(13, 1, Some("n::S<int>::".into())), (14, 1, Some("a::S<int>::".into()))]
    );
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_int_v),
        vec![(15, 1, Some("n::S<int>::".into())), (16, 1, Some("a::S<int>::".into()))]
    );
    // `a::S<int>::` keeps its namespace-alias sugar.
    let a_nns = ast.explicit_inst_qualifiers(s_int_f).nth(1).unwrap().1.unwrap();
    let Nns::Type { prefix: Some(pref), .. } = ast.types.nns_view(a_nns) else {
        panic!("expected a::S<int>:: with prefix");
    };
    assert!(matches!(ast.types.nns_view(pref), Nns::NamespaceAlias { .. }));

    // Class template specialization `S<long>`: two qualifiers in order.
    let s_long = find_s(B::Long);
    assert_eq!(ast.decl_qualifier(s_long), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_long),
        vec![(17, 1, Some("n::".into())), (18, 1, Some("a::".into()))]
    );

    // Member class `S<short>::Inner`: two qualifiers in order.
    let s_short = find_s(B::Short);
    let inner = member_of(s_short, "Inner");
    assert_eq!(ast.decl_qualifier(inner), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, inner),
        vec![(19, 1, Some("n::S<short>::".into())), (20, 1, Some("a::S<short>::".into()))]
    );

    // Function template specialization `g<int>`: extern + definition.
    let g_tmpl = find_tmpl(DeclKind::FunctionTemplate, "g");
    let g_int = ast.templates.specs_of(g_tmpl)[0];
    assert_eq!(ast.decl_qualifier(g_int), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, g_int),
        vec![(21, 1, Some("n::".into())), (22, 1, Some("a::".into()))]
    );

    // Variable template specialization `vt<int>`: extern + definition.
    let vt_tmpl = find_tmpl(DeclKind::VarTemplate, "vt");
    let vt_int = ast.templates.specs_of(vt_tmpl)[0];
    assert_eq!(ast.decl_qualifier(vt_int), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, vt_int),
        vec![(23, 1, Some("n::".into())), (24, 1, Some("a::".into()))]
    );

    // Unqualified explicit instantiations `S<char>`: two `None` entries in order.
    let s_char = find_s(B::Char);
    assert_eq!(ast.decl_qualifier(s_char), None);
    assert_eq!(expl_inst_quals(&ast, &sm, s_char), vec![(26, 3, None), (27, 3, None)]);

    // Duplicate `extern template` declarations (second has no effect): both kept.
    let s_float = find_s(B::Float);
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_float),
        vec![(29, 1, Some("n::".into())), (30, 1, Some("a::".into()))]
    );
}

/// WP-3721: explicit instantiations that have no effect (after an explicit
/// specialization, or a diagnosed duplicate definition / declaration after
/// definition) still record their written qualifiers in source order without
/// clobbering the explicit specialization's own `Ast::decl_qualifier`.
#[test]
fn no_effect_and_duplicate_explicit_instantiations_keep_their_qualifiers() {
    use kiln_ast::types::BuiltinType as B;
    let src = "\
namespace n {
  template <class T> struct S { int f(); static int v; struct Inner {}; };
  template <class T> int S<T>::f() { return 0; }
  template <class T> int S<T>::v = 1;
  template <class T> void g(T) {}
  template <class T> int vt = 0;
}
namespace a = n;
template <> struct n::S<double> { int f() { return 2; } };
extern template struct n::S<double>;
template struct a::S<double>;
template <> void n::g<double>(double) {}
template void a::g<double>(double);
template <> int n::vt<double> = 9;
template int a::vt<double>;
template struct n::S<long>;
template struct a::S<long>;
extern template struct n::S<long>;
";
    let (ast, sm, errors) = parse_any(src);
    // Duplicate explicit instantiation definition + declaration after definition.
    assert!(errors >= 2, "expected duplicate/after-def diagnostics, got {errors}");

    let find_tmpl = |kind: DeclKind, name: &str| -> DeclId {
        ast.decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == kind
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap()
    };
    let s_tmpl = find_tmpl(DeclKind::ClassTemplate, "S");
    let find_s = |want: B| -> DeclId {
        ast.templates
            .specs_of(s_tmpl)
            .iter()
            .copied()
            .find(|&d| {
                let Some((_, si)) = ast.spec_info(d) else { return false };
                ast.types.args(si.args).first().is_some_and(|a| {
                    matches!(a.view(), ArgView::Type(q) if matches!(ast.types.view(q.ty()), TypeView::Builtin(b) if b == want))
                })
            })
            .unwrap()
    };

    // Explicit specialization keeps its own `decl_qualifier` AND records both
    // no-effect explicit instantiations targeting it.
    let s_double = find_s(B::Double);
    assert_eq!(qual_str(&ast, s_double).as_deref(), Some("n::"));
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_double),
        vec![(10, 1, Some("n::".into())), (11, 1, Some("a::".into()))]
    );

    let g_tmpl = find_tmpl(DeclKind::FunctionTemplate, "g");
    let g_double = ast.templates.specs_of(g_tmpl)[0];
    let g_double_spec = ast.definition(g_double).expect("explicit specialization definition");
    assert_eq!(qual_str(&ast, g_double_spec).as_deref(), Some("n::"));
    assert!(ast.decls.get(ast.latest(g_double)).misc().expl_inst_directive());
    assert_eq!(ast.decl_qualifier(ast.latest(g_double)), None);
    assert_eq!(expl_inst_quals(&ast, &sm, g_double), vec![(13, 1, Some("a::".into()))]);
    assert_eq!(expl_inst_quals(&ast, &sm, ast.latest(g_double)), vec![(13, 1, Some("a::".into()))]);

    let vt_tmpl = find_tmpl(DeclKind::VarTemplate, "vt");
    let vt_double = ast.templates.specs_of(vt_tmpl)[0];
    let vt_double_spec = ast
        .redecls_of(vt_double)
        .find(|&d| ast.is_var_definition(d))
        .expect("explicit specialization definition");
    assert_eq!(qual_str(&ast, vt_double_spec).as_deref(), Some("n::"));
    assert!(ast.decls.get(ast.latest(vt_double)).misc().expl_inst_directive());
    assert_eq!(ast.decl_qualifier(ast.latest(vt_double)), None);
    assert_eq!(expl_inst_quals(&ast, &sm, vt_double), vec![(15, 1, Some("a::".into()))]);

    // Diagnosed duplicate definition and declaration-after-definition on `S<long>`.
    let s_long = find_s(B::Long);
    assert_eq!(ast.decl_qualifier(s_long), None);
    assert_eq!(
        expl_inst_quals(&ast, &sm, s_long),
        vec![(16, 1, Some("n::".into())), (17, 1, Some("a::".into())), (18, 1, Some("n::".into())),]
    );
}

#[test]
fn no_effect_explicit_inst_preserves_constexpr_explicit_spec() {
    let src = "\
template <class T> int g(T x) { return x; }
template <> constexpr int g<int>(int x) { return x + 1; }
extern template int g<int>(int);
template int g<int>(int);
static_assert(g<int>(41) == 42);

template <class T> int vt = 0;
template <> constexpr int vt<int> = 9;
extern template const int vt<int>;
template const int vt<int>;
static_assert(vt<int> == 9);
";
    let (_, _, errors) = parse_any(src);
    assert_eq!(errors, 0);
}

#[test]
fn explicit_inst_directive_does_not_steal_deleted_or_non_constexpr_notes() {
    let parse_diags = |src: &str| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions::default();
        let target = Target::for_arch(Arch::X86_64);
        let _tu =
            parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        drop(engine);
        let diags = sink.take();
        let mut lines = Vec::new();
        for d in diags {
            lines.push((sm.line_col(d.span.lo).map_or(0, |lc| lc.line), d.message));
            for n in d.notes {
                lines.push((sm.line_col(n.span.lo).map_or(0, |lc| lc.line), n.message));
            }
        }
        lines
    };

    // 1. Deleted explicit specialization followed by no-effect explicit instantiation:
    // the candidate-deleted note must point at line 2 (the explicit specialization),
    // not line 3 (the directive).
    let deleted_src = "\
template<class T> void f(T) {}
template<> void f<int>(int) = delete;
template void f<int>(int);
void g() { f(1); }
";
    let deleted_diags = parse_diags(deleted_src);
    assert!(
        deleted_diags
            .iter()
            .any(|(line, msg)| *line == 2 && msg.contains("has been implicitly deleted")),
        "expected deleted note on line 2: {deleted_diags:?}"
    );
    assert!(
        !deleted_diags.iter().any(|(line, msg)| *line == 3 && msg.contains("deleted")),
        "directive on line 3 must not receive deleted note: {deleted_diags:?}"
    );

    // 2. Non-constexpr function template followed by `extern template` directive:
    // the `declared here` note must point at line 1 (the template), not line 2 (the directive).
    let non_constexpr_src = "\
template<class T> int h(T) { return 0; }
extern template int h<int>(int);
constexpr int x = h(0);
";
    let nc_diags = parse_diags(non_constexpr_src);
    assert!(
        nc_diags.iter().any(|(line, msg)| *line == 1 && msg == "declared here"),
        "expected 'declared here' note on line 1: {nc_diags:?}"
    );
    assert!(
        !nc_diags.iter().any(|(line, msg)| *line == 2 && msg == "declared here"),
        "directive on line 2 must not receive 'declared here' note: {nc_diags:?}"
    );

    // 3. Explicit instantiation definition with mismatched exception spec after
    // one or two `extern template` directives: `explicit instantiation refers
    // here` must point at line 1 (the template), not the directive(s).
    let exc1 = "\
template<class T> void ef1(T) noexcept {}
extern template void ef1<int>(int) noexcept;
template void ef1<int>(int) noexcept(false);
";
    let exc1_diags = parse_diags(exc1);
    assert!(
        exc1_diags
            .iter()
            .any(|(line, msg)| *line == 1 && msg.contains("explicit instantiation refers here")),
        "expected 'explicit instantiation refers here' note on line 1: {exc1_diags:?}"
    );
    assert!(
        !exc1_diags
            .iter()
            .any(|(line, msg)| *line == 2 && msg.contains("explicit instantiation refers here")),
        "directive on line 2 must not receive note: {exc1_diags:?}"
    );

    let exc2 = "\
template<class T> void ef2(T) noexcept {}
extern template void ef2<int>(int) noexcept;
extern template void ef2<int>(int) noexcept;
template void ef2<int>(int) noexcept(false);
";
    let exc2_diags = parse_diags(exc2);
    assert!(
        exc2_diags
            .iter()
            .any(|(line, msg)| *line == 1 && msg.contains("explicit instantiation refers here")),
        "expected 'explicit instantiation refers here' note on line 1: {exc2_diags:?}"
    );
    assert!(
        !exc2_diags.iter().any(|(line, msg)| matches!(*line, 2 | 3)
            && msg.contains("explicit instantiation refers here")),
        "directives on lines 2-3 must not receive note: {exc2_diags:?}"
    );
}
