//! The written qualifier of a pseudo-destructor-name, read from the
//! expression (spec/ast.md §18.11.1, WP-5579): one test per written form,
//! each at both clang compatibility levels.

use std::fmt::Write as _;

use kiln_ast::RawId as _;
use kiln_ast::expr::ExprKind;
use kiln_ast::types::TypeView;
use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefQualifier, WrittenRefId};
use kiln_ast::{Ast, ExprId};
use kiln_parse::ParseOptions;
use kiln_source::{Loc, SourceManager, Span};

use super::{line_col, with_ast_options};

/// Every `CXXPseudoDestructorExpr` of the unit, in creation order.
fn pseudo_dtors(ast: &Ast) -> Vec<ExprId> {
    (1..=u32::try_from(ast.exprs.len()).unwrap())
        .filter_map(ExprId::from_raw)
        .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CXXPseudoDestructorExpr)
        .collect()
}

/// `line:col` of `loc`, a macro expansion's where it was expanded.
fn at(sm: &SourceManager, loc: Loc) -> String {
    let (line, col) = line_col(sm, sm.expansion_loc(loc));
    format!("{line}:{col}")
}

/// `text@line:col<role>` of row `id`, with `?` for a dependent name.
fn row(ast: &Ast, sm: &SourceManager, id: WrittenRefId) -> String {
    let r = ast.written_refs.get(id);
    let spelled = Span::new(sm.spelling_loc(r.range.lo), sm.spelling_loc(r.range.hi));
    let text = sm.span_text(spelled).expect("the entry's text");
    let dep = if r.flags & REF_DEPENDENT != 0 { "?" } else { "" };
    format!("{text}@{}<{}{dep}>", at(sm, r.range.lo), r.role.spelling())
}

/// The components written before the last `::`, found by the leftward
/// walk from the link's qualifier.
fn components(ast: &Ast, sm: &SourceManager, mut q: RefQualifier) -> String {
    let mut out: Vec<String> = Vec::new();
    loop {
        match q.link() {
            QualLink::None => break,
            QualLink::Global => {
                out.push(String::new());
                break;
            }
            QualLink::Specifier => {
                out.push("(specifier)".to_owned());
                break;
            }
            QualLink::Entry(id) => {
                assert!(ast.written_refs.tilde(id).is_none(), "a name before the `~`");
                out.push(row(ast, sm, id));
                q = ast.written_refs.get(id).qualifier;
            }
        }
    }
    out.reverse();
    out.join("::")
}

/// A line per pseudo-destructor: the position of the destroyed type's name,
/// `dep` when the object is type-dependent, `q` when
/// `pseudo_destructor_qualified`, then what the link says.
fn describe(ast: &Ast, sm: &SourceManager) -> String {
    let mut out = String::new();
    for e in pseudo_dtors(ast) {
        let object = ast.exprs.get(ast.exprs.pseudo_destructor(e).0).ty();
        let dep = if ast.types.is_dependent(object) { " dep" } else { "" };
        let q = if ast.exprs.pseudo_destructor_qualified(e) { " q" } else { "" };
        let link = match ast.written_refs.pseudo_dtor_link(e) {
            None => "no link".to_owned(),
            Some(l) => {
                let name = l.name.map_or("(no row)".to_owned(), |id| {
                    assert!(ast.written_refs.tilde(id).is_some(), "the name after a `~`");
                    row(ast, sm, id)
                });
                format!("{}::~{name}", components(ast, sm, l.qualifier))
            }
        };
        let _ = writeln!(out, "{}{dep}{q} {link}", at(sm, ast.exprs.get(e).loc()));
    }
    out
}

/// Checks `src`'s pseudo-destructors at both levels. Copies of one
/// pseudo-destructor (in instantiations) have the pattern's own rows.
fn check(src: &str, want: &str) {
    for clang_compat in [22, 19] {
        let opts = ParseOptions { written_refs: true, clang_compat, ..ParseOptions::default() };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let got = describe(ast, sm);
            assert_eq!(got, want, "at level {clang_compat}:\n{got}\nof\n{src}");
            let mut by_loc = std::collections::BTreeMap::new();
            for e in pseudo_dtors(ast) {
                let link = ast.written_refs.pseudo_dtor_link(e);
                let first = by_loc.entry(ast.exprs.get(e).loc()).or_insert(link);
                assert_eq!(*first, link, "{e:?} has other rows than its pattern\n{src}");
            }
        });
    }
}

#[test]
fn the_control_outside_a_template_is_a_member() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
int c(B *p) { return (p->B::~B(), 7); } }
int g(legacy::B *b) { return legacy::c(b); }",
        "",
    );
}

#[test]
fn a_class_name() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class T> int f(T *p) { return (p->B::~B(), 7); } }
int g(legacy::B *b) { return legacy::f(b); }",
        "2:49 dep q B@2:45<type>::~B@2:49<type>\n",
    );
}

#[test]
fn a_parameter_for_a_class() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class T> int f(T *p) { return (p->T::~T(), 7); } }
int g(legacy::B *b) { return legacy::f(b); }",
        "2:49 dep q T@2:45<type>::~T@2:49<type>\n",
    );
}

#[test]
fn a_parameter_for_a_scalar() {
    check(
        "namespace legacy {
template <class T> int f(T *p) { return (p->T::~T(), 7); } }
int g(int *b) { return legacy::f(b); }",
        "2:49 dep q T@2:45<type>::~T@2:49<type>\n\
         2:49 q T@2:45<type>::~T@2:49<type>\n",
    );
}

#[test]
fn an_enclosing_namespace() {
    check(
        "namespace N { struct B { int v; ~B() {} };
template <class T> int f(T *p) { return (p->N::B::~B(), 7); } }
int g(N::B *b) { return N::f(b); }",
        "2:52 dep q N@2:45<nns>::B@2:48<type>::~B@2:52<type>\n",
    );
}

#[test]
fn another_namespace() {
    check(
        "namespace N { struct B { int v; ~B() {} }; }
namespace legacy {
template <class T> int f(T *p) { return (p->N::B::~B(), 7); } }
int g(N::B *b) { return legacy::f(b); }",
        "3:52 dep q N@3:45<nns>::B@3:48<type>::~B@3:52<type>\n",
    );
}

#[test]
fn a_global_namespace() {
    check(
        "namespace N { struct B { int v; ~B() {} }; }
namespace legacy {
template <class T> int f(T *p) { return (p->::N::B::~B(), 7); } }
int g(N::B *b) { return legacy::f(b); }",
        "3:54 dep q ::N@3:47<nns>::B@3:50<type>::~B@3:54<type>\n",
    );
}

#[test]
fn a_namespace_never_instantiated() {
    check(
        "namespace N { struct B { int v; ~B() {} }; }
namespace legacy {
template <class T> int f(T *p) { return (p->N::B::~B(), 7); } }",
        "3:52 dep q N@3:45<nns>::B@3:48<type>::~B@3:52<type>\n",
    );
}

#[test]
fn an_alias_template_id() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class U> using Alias = B;
template <class T> int f(T *p) { return (p->Alias<T>::~B(), 7); } }
int g(legacy::B *b) { return legacy::f(b); }",
        "3:56 dep q Alias@3:45<nns>::~B@3:56<type>\n",
    );
}

#[test]
fn an_alias_template_id_after_template() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class U> using Alias = B;
template <class T> int f(T *p) { return (p->template Alias<T>::~B(), 7); } }
int g(legacy::B *b) { return legacy::f(b); }",
        "3:65 dep q Alias@3:54<nns>::~B@3:65<type>\n",
    );
}

#[test]
fn a_reference_object() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class T> int f(T &p) { return (p.B::~B(), 7); } }
int g(legacy::B *b) { return legacy::f(*b); }",
        "2:48 dep q B@2:44<type>::~B@2:48<type>\n",
    );
}

#[test]
fn this_with_a_base() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class T> struct D : B { int f() { return (this->B::~B(), 7); } }; }
template struct legacy::D<int>;",
        "2:63 dep q B@2:59<type>::~B@2:63<type>\n",
    );
}

#[test]
fn this_with_a_dependent_base() {
    check(
        "namespace legacy { struct B { int v; ~B() {} };
template <class T> struct D : T { int f() { return (this->B::~B(), 7); } }; }
template struct legacy::D<legacy::B>;",
        "2:63 dep q B@2:59<type>::~B@2:63<type>\n",
    );
}

#[test]
fn a_dependent_prefix() {
    check(
        "namespace legacy { struct H { struct Inner { int v; ~Inner() {} }; };
template <class T> int f(typename T::Inner *p) { return (p->T::Inner::~Inner(), 7); } }
int g(legacy::H::Inner *b) { return legacy::f<legacy::H>(b); }",
        "2:72 dep q T@2:61<nns>::Inner@2:64<type?>::~Inner@2:72<type?>\n",
    );
}

/// `B::~B()` in a member function: on the implicit object.
#[test]
fn the_implicit_object() {
    check(
        "struct B { int v; ~B() {} };
template <class T> struct D : B { ~D() {} void f() { B::~B(); if (B::~B(), true) {} D::~D(); D<T>::~D(); } };
template <class T> struct D2 : T { void f() { B::~B(); T::~T(); } };
template struct D<int>; template struct D2<B>;",
        "2:58 dep q B@2:54<nns>::~B@2:58<type>\n\
         2:71 dep q B@2:67<nns>::~B@2:71<type>\n\
         2:89 dep q D@2:85<nns>::~D@2:89<type>\n\
         2:101 dep q D@2:94<nns>::~D@2:101<type>\n\
         3:51 dep q B@3:47<nns>::~B@3:51<type>\n\
         3:60 dep q T@3:56<nns>::~T@3:60<type>\n",
    );
}

/// Another pseudo-destructor in the template arguments of the qualifier
/// and of the destroyed type's name.
#[test]
fn one_in_the_arguments_of_another() {
    check(
        "typedef int I; typedef int J;
template <class U> struct X { ~X() {} };
template <class T, class P> void a(P *p, T *t) { p->X<decltype(t->I::~I(), T())>::~X<decltype(t->J::~J(), T())>(); }
void g(X<int> *x, int *i) { a(x, i); }",
        "3:71 dep q I@3:67<type>::~I@3:71<type>\n\
         3:102 dep q J@3:98<type>::~J@3:102<type>\n\
         3:84 dep q X@3:53<nns>::~X@3:84<type>\n\
         3:102 q J@3:98<type>::~J@3:102<type>\n",
    );
}

/// One without a qualifier in the arguments of the destroyed type's name
/// does not take the qualifier before them.
#[test]
fn an_unqualified_one_in_the_arguments_of_another() {
    check(
        "typedef int I; template <bool> using Ib = int;
template <class T> void g(T *p, T *q) { p->I::~Ib<noexcept(q->~I())>(); }
void u(int *p) { g(p, p); }",
        "2:64 dep no link\n\
         2:48 dep q I@2:44<type>::~Ib@2:48<type>\n\
         2:64 no link\n\
         2:48 q I@2:44<type>::~Ib@2:48<type>\n",
    );
}

/// A destructor call has no link: its `MemberExpr` has its own qualifier.
#[test]
fn a_destructor_call_has_no_link() {
    let src = "struct B { ~B() {} }; struct D : B {}; namespace N { typedef B A; }
void c(B *p, D *d) { p->B::~B(); p->::N::A::~A(); d->B::~B(); (*p).B::~B(); }
template <class T> void t(T *p) { p->T::~T(); }
void u(B *p) { t(p); }";
    for clang_compat in [22, 19] {
        let opts = ParseOptions { written_refs: true, clang_compat, ..ParseOptions::default() };
        with_ast_options(src, &opts, 0, |ast, sm| {
            // The pattern's alone: its copy for `B` is a destructor call.
            let lines: Vec<String> = ast
                .written_refs
                .pseudo_dtor_links()
                .iter()
                .map(|&(e, _)| {
                    format!("{:?} {}", ast.exprs.get(e).kind(), at(sm, ast.exprs.get(e).loc()))
                })
                .collect();
            assert_eq!(lines, ["CXXPseudoDestructorExpr 3:42"], "clang {clang_compat}");
        });
    }
}

/// Written with a qualifier, though `pseudo_destructor_qualified` says no
/// for some: the link follows what was written.
#[test]
fn forms_whose_flag_says_unqualified() {
    check(
        "struct B { int v; ~B() {} };
namespace NS { template <class U> struct X { ~X() {} typedef X Q; }; }
template <class U> struct C { ~C() {} typedef C D; };
template <class T> struct Base { ~Base() {} };
template <class T, class P> void l1(P *p) { p->C<T>::~D(); }
template <class T, class P> void l2(P *p) { p->NS::X<T>::~Q(); }
template <class T, class P> void l3(P &p) { p.T::~Q(); }
template <class T, class P> void l4(P *p) { p->Base<T>::~Base(); }
template <class T, class P> void l5(P *p) { p->C<T>::~C<T>(); }
template <class T, class P> void l6(P *p) { p->NS::X<T>::~X<T>(); }
template <class T, class P> void l7(P *p) { p->B::~decltype(*p)(); }
template <class T> void l8(T *p) { p->decltype(B())::~B(); }
void g(C<int> *c, NS::X<int> *x, Base<int> *b, B *bb) {
  l1<int>(c); l2<int>(x); l3<NS::X<int>>(*x); l4<int>(b); l5<int>(c); l6<int>(x); l8(bb);
}",
        "5:55 dep C@5:48<nns>::~D@5:55<type?>\n\
         6:59 dep NS@6:48<nns>::X@6:52<nns>::~Q@6:59<type?>\n\
         7:51 dep T@7:47<type>::~Q@7:51<type?>\n\
         8:58 dep q Base@8:48<nns>::~Base@8:58<type>\n\
         9:55 dep q C@9:48<nns>::~C@9:55<type>\n\
         10:59 dep q NS@10:48<nns>::X@10:52<nns>::~X@10:59<type>\n\
         11:52 dep B@11:48<type>::~(no row)\n\
         12:55 dep q (specifier)::~B@12:55<type>\n",
    );
}

/// Unevaluated operands, packs, one macro twice, and `decltype`.
#[test]
fn operands_packs_macros_and_specifiers() {
    check(
        "namespace legacy { struct B { int v; ~B() {} }; template<class U> using Alias = B; }
using namespace legacy;
typedef int I;
template <class T> void d1(T *p) { p->B::~decltype(*p)(); }
template <class T> void d2(T *p) { p->decltype(*p)::~T(); }
template <class T> void d3(T *p) { p->::legacy::B::~B(); }
template <class T> void d4(T *p) { auto l = [&](auto *q) { q->B::~B(); }; l(p); }
template <class T> auto d5(T *p) -> decltype(p->B::~B()) {}
template <class T> void d6(T *p) { static_assert(requires { p->B::~B(); }); }
template <class... Ts> void d7(Ts *...p) { (p->Ts::~Ts(), ...); }
template <class... Ts> void d8(Ts *...p) { (p->Alias<Ts>::~B(), ...); }
#define M(X) p->X::~X()
template <class T> void d9(T *p) { M(B); M(B); }
template <class T> void d10(T *p) { p->I::~I(); }
void s(int *p) { p->I::~I(); }
void g(B *b, int *i) { d3(b); d4(b); d5(b); d6(b); d7(b, i); d8(b, b); d9(b); d10(i); }",
        "4:43 dep B@4:39<type>::~(no row)\n\
         5:54 dep q (specifier)::~T@5:54<type>\n\
         6:53 dep q ::legacy@6:41<nns>::B@6:49<type>::~B@6:53<type>\n\
         7:67 dep q B@7:63<type>::~B@7:67<type>\n\
         8:53 dep q B@8:49<type>::~B@8:53<type>\n\
         9:68 dep q B@9:64<type>::~B@9:68<type>\n\
         10:53 dep q Ts@10:48<type>::~Ts@10:53<type>\n\
         11:60 dep q Alias@11:48<nns>::~B@11:60<type>\n\
         13:36 dep q B@13:36<type>::~B@13:36<type>\n\
         13:42 dep q B@13:42<type>::~B@13:42<type>\n\
         14:44 dep q I@14:40<type>::~I@14:44<type>\n\
         15:25 q I@15:21<type>::~I@15:25<type>\n\
         7:67 dep q B@7:63<type>::~B@7:67<type>\n\
         10:53 q Ts@10:48<type>::~Ts@10:53<type>\n\
         14:44 q I@14:40<type>::~I@14:44<type>\n",
    );
}

/// No qualifier was written.
#[test]
fn unqualified_forms_have_no_link() {
    check(
        "struct B { ~B() {} };
typedef int I;
template <class T> void u1(T *p) { p->~T(); }
template <class T> void u2(T *p) { p->~B(); }
template <class T> void u3(T *p) { p->~decltype(*p)(); }
void u4(int *p) { p->~I(); }
void g(B *b, int *i) { u1(b); u1(i); u2(b); }",
        "3:40 dep no link\n\
         4:40 dep no link\n\
         5:40 dep no link\n\
         6:23 no link\n\
         3:40 no link\n",
    );
}

/// Constraints, a default template argument, a variable template and an
/// alias, which substitution reads without building a function's body.
#[test]
fn outside_a_function_body() {
    check(
        "struct B { ~B() {} };
typedef int I;
template <class T> concept K = requires (T *p) { p->T::~T(); };
template <class T> requires requires (T *p) { p->I::~I(); } void rc(T *) {}
template <class T, class U = decltype(((T *)nullptr)->I::~I())> void da(T *) {}
template <class T> int v = (((T *)nullptr)->I::~I(), 1);
template <class T> using V = decltype(((T *)nullptr)->I::~I());
template <class T> void ic(T *p) { if constexpr (sizeof(T) == sizeof(int)) p->I::~I(); else p->B::~B(); }
static_assert(K<int> && K<B>);
void g(int *i) { rc(i); da(i); v<int> = 2; V<int> *q; ic(i); }",
        "3:57 dep q T@3:53<type>::~T@3:57<type>\n\
         4:54 dep q I@4:50<type>::~I@4:54<type>\n\
         5:59 dep q I@5:55<type>::~I@5:59<type>\n\
         6:49 dep q I@6:45<type>::~I@6:49<type>\n\
         7:59 dep q I@7:55<type>::~I@7:59<type>\n\
         8:83 dep q I@8:79<type>::~I@8:83<type>\n\
         8:100 dep q B@8:96<type>::~B@8:100<type>\n\
         3:57 q T@3:53<type>::~T@3:57<type>\n\
         4:54 q I@4:50<type>::~I@4:54<type>\n\
         5:59 q I@5:55<type>::~I@5:59<type>\n\
         7:59 q I@7:55<type>::~I@7:59<type>\n\
         6:49 q I@6:45<type>::~I@6:49<type>\n\
         8:83 q I@8:79<type>::~I@8:83<type>\n",
    );
}

/// Two in one full-expression, one inside the object or the arguments of
/// another, a default argument, `noexcept`, a member initializer, and
/// statements that a declaration could start like.
#[test]
fn several_in_one_expression_and_in_default_arguments() {
    check(
        "struct B { int v; ~B() {} };
typedef int I; typedef int J;
template <class T> int two(T *p, T *q) { return (p->I::~I(), q->J::~J(), 1); }
template <class T> T *id(T *p, int = 0);
template <class T> void in(T *p) { id(p, (p->J::~J(), 0))->I::~I(); }
template <class T> int def(T *p, int n = (((T *)nullptr)->I::~I(), 1));
template <class T> void ne(T *p) noexcept(noexcept(p->I::~I())) {}
template <class T> struct Mi { T *p; int n = (p->I::~I(), 1); Mi(T *q) : p(q) {} };
template <class T> void st(T *I) { typedef int B; (I)->B::~B(); if (I->B::~B(), true) {} for (I->B::~B();;) {} }
template <class T> void nested(T *p) { id((p->~T(), p))->I::~I(); id((p->I::~I(), p))->~T(); }
void g(int *i) { two(i, i); in(i); def(i); ne(i); Mi<int> m(i); st(i); nested(i); }",
        "3:57 dep q I@3:53<type>::~I@3:57<type>\n\
         3:69 dep q J@3:65<type>::~J@3:69<type>\n\
         5:50 dep q J@5:46<type>::~J@5:50<type>\n\
         5:64 dep q I@5:60<type>::~I@5:64<type>\n\
         6:63 dep q I@6:59<type>::~I@6:63<type>\n\
         7:59 dep q I@7:55<type>::~I@7:59<type>\n\
         8:54 dep q I@8:50<type>::~I@8:54<type>\n\
         9:60 dep q B@9:56<type>::~B@9:60<type>\n\
         9:76 dep q B@9:72<type>::~B@9:76<type>\n\
         9:102 dep q B@9:98<type>::~B@9:102<type>\n\
         10:48 dep no link\n\
         10:62 dep q I@10:58<type>::~I@10:62<type>\n\
         10:78 dep q I@10:74<type>::~I@10:78<type>\n\
         10:89 dep no link\n\
         6:63 q I@6:59<type>::~I@6:63<type>\n\
         7:59 q I@7:55<type>::~I@7:59<type>\n\
         3:57 q I@3:53<type>::~I@3:57<type>\n\
         3:69 q J@3:65<type>::~J@3:69<type>\n\
         5:50 q J@5:46<type>::~J@5:50<type>\n\
         5:64 q I@5:60<type>::~I@5:64<type>\n\
         8:54 q I@8:50<type>::~I@8:54<type>\n\
         9:60 q B@9:56<type>::~B@9:60<type>\n\
         9:76 q B@9:72<type>::~B@9:76<type>\n\
         9:102 q B@9:98<type>::~B@9:102<type>\n\
         10:48 no link\n\
         10:62 q I@10:58<type>::~I@10:62<type>\n\
         10:78 q I@10:74<type>::~I@10:78<type>\n\
         10:89 no link\n",
    );
}

/// A pseudo-destructor that is still dependent after substitution of an
/// enclosing template has the link: a generic lambda (in another, in a
/// member of a class template, in a member of a local class). `using I =
/// T;` is still the written `I`, and `p->~I()` has none.
#[test]
fn still_dependent_in_an_instantiated_body() {
    check(
        "struct X { ~X() {} };
template <class T> void h(T x) { auto l = [](auto *p) { using I = T; p->I::~I(); }; l(&x); }
template <class T> void h2(T x) { auto l = [](auto *p) { using I = int; p->I::~I(); }; l(&x); }
template <class T> void h3(T x) { auto l = [](auto *p) { p->X::~X(); }; l(&x); }
template <class T> void c1(T x) { auto l = [](auto *p) { using I = T; p->~I(); }; l(&x); }
template <class T> void c2(T *p) { using I = T; p->I::~I(); }
template <class T> void n2(T x) { auto l = [](auto *p) { using I = T; auto m = [](auto *q) { q->I::~I(); }; m(p); }; l(&x); }
template <class T> struct M { void f(T x) { auto l = [](auto *p) { using I = T; p->I::~I(); }; l(&x); } };
template <class T> void lc(T x) { struct L { static void m(T *t) { auto l = [](auto *p) { using I = T; p->I::~I(); }; l(t); } }; L::m(&x); }
void g() { h(1); h2(1); h3(X()); c1(1); int i = 0; c2(&i); n2(1); M<int>().f(1); lc(1); }",
        "2:77 dep q I@2:73<type>::~I@2:77<type>\n\
         3:80 dep q I@3:76<type>::~I@3:80<type>\n\
         4:65 dep q X@4:61<type>::~X@4:65<type>\n\
         5:75 dep no link\n\
         6:56 dep q I@6:52<type>::~I@6:56<type>\n\
         7:101 dep q I@7:97<type>::~I@7:101<type>\n\
         8:88 dep q I@8:84<type>::~I@8:88<type>\n\
         9:111 dep q I@9:107<type>::~I@9:111<type>\n\
         2:77 dep q I@2:73<type>::~I@2:77<type>\n\
         2:77 q I@2:73<type>::~I@2:77<type>\n\
         3:80 dep q I@3:76<type>::~I@3:80<type>\n\
         3:80 q I@3:76<type>::~I@3:80<type>\n\
         4:65 dep q X@4:61<type>::~X@4:65<type>\n\
         5:75 dep no link\n\
         5:75 no link\n\
         6:56 q I@6:52<type>::~I@6:56<type>\n\
         7:101 dep q I@7:97<type>::~I@7:101<type>\n\
         7:101 dep q I@7:97<type>::~I@7:101<type>\n\
         7:101 q I@7:97<type>::~I@7:101<type>\n\
         8:88 dep q I@8:84<type>::~I@8:88<type>\n\
         8:88 q I@8:84<type>::~I@8:88<type>\n\
         9:111 dep q I@9:107<type>::~I@9:111<type>\n\
         9:111 q I@9:107<type>::~I@9:111<type>\n",
    );
}

/// The member template of an instantiated class template, whose pattern is
/// the written one.
#[test]
fn member_templates_of_a_class_template() {
    check(
        "template <class T> struct O { template <class U> void m(U *p) { using I = T; p->I::~I(); } template <class U> void d(U *p); };
template <class T> template <class U> void O<T>::d(U *p) { typedef T J; p->J::~J(); }
void g(int *i) { O<int> o; o.m(i); o.d(i); }",
        "1:85 dep q I@1:81<type>::~I@1:85<type>\n\
         2:80 dep q J@2:76<type>::~J@2:80<type>\n\
         1:85 q I@1:81<type>::~I@1:85<type>\n\
         2:80 q J@2:76<type>::~J@2:80<type>\n",
    );
}

/// Reduced from real code: an overload call beside a pseudo-destructor
/// in a generic lambda of a function template. `NS` is the namespace of
/// the non-template `f`.
const BESIDE_HEAD: &str = "namespace acme {
struct E {};
template <class T> char f(const T&, ...);
}
namespace NS {
int f(const acme::E&, int);
}
template <class T> struct Q0T { using t = acme::E; };
template <class T> using Q0 = typename Q0T<T>::t;
";

/// The five programs: name, text (`RET` is the operand of `return`), and
/// their pseudo-destructors.
const BESIDE: &[(&str, &str, &str)] = &[
    (
        "alias of the parameter",
        "template <class T> int h(T x) {
    auto l = [](auto* p) {
        using I = T;
        p->I::~I();
    };
    l(&x);
    return RET;
}
int main() { return h(1); }
",
        "13:16 dep q I@13:12<type>::~I@13:16<type>\n\
         13:16 dep q I@13:12<type>::~I@13:16<type>\n\
         13:16 q I@13:12<type>::~I@13:16<type>\n",
    ),
    (
        "alias of int",
        "template <class T> int h(T x) {
    auto l = [](auto* p) {
        using I = int;
        p->I::~I();
    };
    l(&x);
    return RET;
}
int main() { return h(1); }
",
        "13:16 dep q I@13:12<type>::~I@13:16<type>\n\
         13:16 dep q I@13:12<type>::~I@13:16<type>\n\
         13:16 q I@13:12<type>::~I@13:16<type>\n",
    ),
    (
        "class type",
        "struct X { int a; ~X() {} };
union Store { X x; Store() {} ~Store() {} };
template <class T> int h(T* q) {
    auto l = [](auto* p) { p->X::~X(); };
    l(q);
    return RET;
}
int main() { static Store s; return h(&s.x); }
",
        "13:35 dep q X@13:31<type>::~X@13:35<type>\n\
         13:35 dep q X@13:31<type>::~X@13:35<type>\n",
    ),
    (
        "unqualified",
        "template <class T> int h(T x) {
    auto l = [](auto* p) {
        using I = T;
        p->~I();
    };
    l(&x);
    return RET;
}
int main() { return h(1); }
",
        "13:13 dep no link\n\
         13:13 dep no link\n\
         13:13 no link\n",
    ),
    (
        "no lambda",
        "template <class T> int h(T x) {
    using I = T;
    T* p = &x;
    p->I::~I();
    return RET;
}
int main() { return h(1); }
",
        "13:12 dep q I@13:8<type>::~I@13:12<type>\n\
         13:12 q I@13:8<type>::~I@13:12<type>\n",
    ),
];

/// The per-instantiation records of the names spelled `f`: the line of
/// what each names and how it was found.
fn overload_choices(ast: &Ast, sm: &SourceManager) -> Vec<(u32, &'static str)> {
    let refs = &ast.written_refs;
    refs.specs()
        .filter(|(_, s)| row(ast, sm, s.entry).starts_with("f@"))
        .map(|(_, s)| {
            let e = s.entity.expect("a resolved call");
            (line_col(sm, ast.decls.get(e).loc()).0, s.how.spelling())
        })
        .collect()
}

/// The link is on the pattern's expression and on each copy that is still
/// a pseudo-destructor, with the same rows, and the call beside it keeps
/// its record, before and after the non-template moves into the
/// argument's namespace.
#[test]
fn a_call_beside_a_pseudo_destructor_keeps_its_record() {
    for &(name, body, want) in BESIDE {
        for (ns, line, how) in [("legacy", 3, "adl"), ("acme", 6, "adl")] {
            for (ret, calls) in [("sizeof(f(Q0<T>{}, 0)) == 1 ? 7 : 50", true), ("7", false)] {
                let src = BESIDE_HEAD.replace("NS", ns) + &body.replace("RET", ret);
                check(&src, want);
                for clang_compat in [22, 19] {
                    let opts = ParseOptions {
                        written_refs: true,
                        clang_compat,
                        ..ParseOptions::default()
                    };
                    with_ast_options(&src, &opts, 0, |ast, sm| {
                        let want = if calls { vec![(line, how)] } else { vec![] };
                        assert_eq!(overload_choices(ast, sm), want, "{name} in {ns}");
                    });
                }
            }
        }
    }
}

/// In `h<int>`, `I` is another declaration, an alias of `int`. The link
/// of the lambda's still-dependent pseudo-destructor names the written
/// `I`, the pattern's alias of `T`.
#[test]
fn the_link_names_the_written_alias() {
    let src = "template <class T> void h(T x) { auto l = [](auto *p) { using I = T; p->I::~I(); }; l(&x); }\n\
               void g() { h(1); }\n";
    for clang_compat in [22, 19] {
        let opts = ParseOptions { written_refs: true, clang_compat, ..ParseOptions::default() };
        with_ast_options(src, &opts, 0, |ast, _| {
            let all = pseudo_dtors(ast);
            assert_eq!(all.len(), 3, "the pattern's, the one in `h<int>` and the lambda's");
            let destroyed = |e| match ast.types.view(ast.exprs.pseudo_destructor(e).2.ty()) {
                TypeView::Typedef { decl, underlying } => (decl, underlying),
                t => panic!("{t:?}"),
            };
            let (written, of) = destroyed(all[0]);
            assert!(ast.types.is_dependent(of));
            for &e in &all {
                let link = ast.written_refs.pseudo_dtor_link(e).unwrap();
                let QualLink::Entry(i) = link.qualifier.link() else { panic!("{link:?}") };
                assert_eq!(ast.written_refs.get(i).entity, Some(written));
                assert_eq!(ast.written_refs.get(link.name.unwrap()).entity, Some(written));
            }
            let (copy, of) = destroyed(all[1]);
            assert!(copy != written && !ast.types.is_dependent(of), "`I` is an alias of `int`");
        });
    }
}

/// Without written references the table has nothing (and no memory row).
#[test]
fn nothing_is_recorded_when_off() {
    let opts = ParseOptions { written_refs: false, ..ParseOptions::default() };
    let src = BESIDE_HEAD.replace("NS", "acme") + &BESIDE[0].1.replace("RET", "7");
    with_ast_options(&src, &opts, 0, |ast, _| {
        assert_eq!(pseudo_dtors(ast).len(), 3);
        assert_eq!(ast.written_refs.pseudo_dtor_links(), &[]);
        assert!(ast.written_refs.pseudo_dtor_mem_row().is_none());
    });
}
