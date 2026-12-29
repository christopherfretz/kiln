//! The qualifier on the callee of a dependent destructor call (WP-6864).
use std::sync::Arc;

use kiln_ast::expr::ExprKind::{CXXPseudoDestructorExpr, ExprWithCleanups, MemberExpr};
use kiln_ast::types::{Nns, PrintOptions, print_type};
use kiln_ast::{Ast, ExprId, QualType, StmtId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

/// Expected location and type are independent of written-reference recording.
fn inspect(src: &str, method: &str, pattern: &str, instance: Option<&str>) {
    inspect_tables(src, method, Tables::Names { pattern, instance });
}

#[derive(Clone, Copy)]
enum Tables<'a> {
    Names { pattern: &'a str, instance: Option<&'a str> },
    EmptyInBoth,
    PatternOnly(&'a str),
}

fn show(ast: &Ast, ty: QualType) -> String {
    print_type(&ast.types, &kiln_ast::dump::AstNames::new(ast), ty, PrintOptions::SUGARED)
}

fn with_callees(
    src: &str,
    method: &str,
    check: impl Fn(&Ast, &SourceManager, FileId, ExprId, Option<ExprId>),
) {
    for clang_compat in [22, 19] {
        for written_refs in [false, true] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
            let interner = Arc::new(Interner::new());
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let opts = ParseOptions {
                written_refs,
                std: kiln_lex::Std::Cxx17,
                clang_compat,
                ..ParseOptions::default()
            };
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            let ast = &tu.ast;
            assert_eq!(engine.error_count(), 0, "{src}");

            let mut callees = [None; 2];
            for d in ast.decls.ids() {
                if ast.decls.get(d).name().as_ident() != interner.get(method) {
                    continue;
                }
                let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
                let instantiated = ast.instantiated_from(d).is_some();
                let slot = usize::from(instantiated);
                let stmt = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).last().unwrap();
                let call = ast.stmts.expr_stmt_expr(stmt);
                let call = if ast.exprs.get(call).kind() == ExprWithCleanups {
                    ast.exprs.operand(call)
                } else {
                    call
                };
                let e = ast.exprs.callee(call);
                assert!(callees[slot].replace(e).is_none());
            }
            eprintln!("{method} {clang_compat} written_refs={written_refs}");
            check(ast, &sm, file, callees[0].expect("pattern"), callees[1]);
        }
    }
}

fn inspect_tables(src: &str, method: &str, tables: Tables<'_>) {
    with_callees(src, method, |ast, sm, file, pattern, instance| {
        assert_eq!(instance.is_some(), !matches!(tables, Tables::Names { instance: None, .. }));
        for (slot, e) in std::iter::once(pattern).chain(instance).enumerate() {
            let instantiated = slot == 1;
            let kind = ast.exprs.get(e).kind();
            let nns = ast.templates.expr_nns.get(e).copied();
            let begin = ast.templates.expr_begin.get(e).copied();
            let first = ast.templates.pseudo_dtor_first.get(e).copied();
            eprintln!(
                "{method} inst={instantiated} {kind:?} nns={nns:?} first={first:?} begin={begin:?}"
            );
            let (pattern, instance) = match tables {
                Tables::Names { pattern, instance } => (pattern, instance),
                Tables::PatternOnly(pattern) if !instantiated => (pattern, None),
                Tables::PatternOnly(_) | Tables::EmptyInBoth => {
                    assert_eq!((nns, first), (None, None), "{method}");
                    assert_eq!(
                        kind,
                        if instantiated { MemberExpr } else { CXXPseudoDestructorExpr }
                    );
                    continue;
                }
            };
            let expected = if instantiated { instance.unwrap() } else { pattern };
            if expected.is_empty() {
                assert_eq!((nns, first, begin), (None, None, None));
                if instance.is_some() && !instantiated {
                    assert_eq!(kind, CXXPseudoDestructorExpr);
                    assert!(!ast.exprs.pseudo_destructor_qualified(e));
                } else {
                    assert_eq!(kind, MemberExpr);
                    // The ordinary non-template qualified access still
                    // records its qualifier on the member itself.
                    assert_eq!(
                        ast.member_access_name(e).unwrap().qualifier.is_some(),
                        instance.is_none()
                    );
                }
                continue;
            }
            let offset = src.find(&format!("{pattern}::~")).unwrap();
            let at = sm.loc(file, u32::try_from(offset).unwrap());
            if !instantiated || expected == "int" {
                assert_eq!(kind, CXXPseudoDestructorExpr);
                if !matches!(tables, Tables::PatternOnly(_)) {
                    assert!(ast.exprs.pseudo_destructor_qualified(e));
                }
                assert_eq!(nns, None);
                let (ty, loc) = first.expect("written first type-name");
                assert_eq!(show(ast, ty), expected);
                assert_eq!(loc, at);
            } else {
                assert_eq!(kind, MemberExpr);
                assert_eq!(first, None);
                assert_eq!(begin, Some(at));
                assert_eq!(nns, ast.member_access_name(e).unwrap().qualifier);
                let Nns::Type { prefix: None, ty, .. } = ast.types.nns_view(nns.unwrap()) else {
                    panic!("expected a class qualifier");
                };
                assert_eq!(show(ast, ty), expected);
            }
        }
    });
}

#[test]
fn qualified_destructor_of_current_instantiation() {
    let src = r"template <class T, class D> struct Rep { virtual ~Rep() {} void release(); };
template <class T, class D> void Rep<T, D>::release() { this->Rep<T, D>::~Rep(); }
struct W { ~W(); }; void use() { Rep<W, int>* r = nullptr; if (r) r->release(); }
";
    for program in [src.to_owned(), src.replace("virtual ", ""), src.replace("this->", "(*this).")]
    {
        inspect(&program, "release", "Rep<T, D>", Some("Rep<W, int>"));
    }
}

#[test]
fn qualified_destructor_of_parameter() {
    let src = r"template <class T> struct Opt {
  alignas(T) unsigned char buf[sizeof(T)];
  T& ref() { return *reinterpret_cast<T*>(buf); }
  void destroy_impl() { ref().T::~T(); }
};
struct W { ~W(); }; void use() { Opt<W> o; o.destroy_impl(); }
";
    inspect(src, "destroy_impl", "T", Some("W"));
    inspect(&src.replace("Opt<W>", "Opt<int>"), "destroy_impl", "T", Some("int"));
    inspect(&src.replace("ref().", "T* p = &ref(); p->"), "destroy_impl", "T", Some("W"));
    inspect(
        &src.replace("ref().T::~T", "using U = T; ref().U::~U"),
        "destroy_impl",
        "U",
        Some("W"),
    );
    inspect(&src.replace("T::~T", "~T"), "destroy_impl", "", Some(""));
}

#[test]
fn ordinary_namespace_qualifier_stays_on_the_member() {
    inspect(
        "namespace N {struct W { ~W(); };} N::W& ref(); void ns() {ref().N::W::~W();}",
        "ns",
        "",
        None,
    );
}

#[test]
fn qualified_destructor_outside_the_named_class() {
    for (object, call, arg) in
        [("X<T>* p", "p->X<T>::~X()", "a"), ("X<T>& x", "x.X<T>::~X()", "*a")]
    {
        let src = format!(
            "template<class T> struct X {{ ~X() {{}} }};
             template<class T> void destroy({object}) {{ {call}; }}
             void use(X<int>* a) {{ destroy({arg}); }}"
        );
        inspect(&src, "destroy", "X<T>", Some("X<int>"));
    }
    inspect(
        "template<class T> struct X { ~X() {} };
         template<class T> void destroy(X<T*>* p) { p->X<T *>::~X(); }
         void use(X<int*>* a) { destroy(a); }",
        "destroy",
        "X<T *>",
        Some("X<int *>"),
    );
    inspect(
        "template<class T, class U> struct R { ~R() {} };
         template<class T, class U> void destroy(R<T, U>* p) { p->R<T, U>::~R(); }
         void use(R<int, long>* a) { destroy(a); }",
        "destroy",
        "R<T, U>",
        Some("R<int, long>"),
    );
    inspect(
        "struct Outer {
           template<class U> struct In { ~In() {} };
           template<class U> void destroy(In<U>* p) { p->In<U>::~In(); }
         };
         void use(Outer& o, Outer::In<int>* a) { o.destroy(a); }",
        "destroy",
        "In<U>",
        Some("In<int>"),
    );
}

#[test]
fn qualified_destructor_after_base_conversion() {
    for suffix in ["", "<T>"] {
        let src = format!(
            "template<class T> struct Base {{ ~Base() {{}} }};
             template<class T> struct D : Base<T> {{
               void destroy() {{ this->Base<T>::~Base{suffix}(); }}
             }};
             void use(D<int>& d) {{ d.destroy(); }}"
        );
        inspect(&src, "destroy", "Base<T>", Some("Base<int>"));
    }
    inspect(
        "template<class M> struct E : M { void destroy() { this->M::~M(); } };
         struct B { ~B() {} };
         void use(E<B>& e) { e.destroy(); }",
        "destroy",
        "M",
        Some("B"),
    );
    inspect(
        "struct B { ~B() {} };
         template<class T> struct E : B { void destroy() { this->B::~B(); } };
         void use(E<int>& e) { e.destroy(); }",
        "destroy",
        "B",
        Some("B"),
    );
}

#[test]
fn a_namespace_prefix_can_leave_both_tables_empty() {
    inspect_tables(
        "namespace N { template<class T> struct Rep { ~Rep() {} void release(); }; }
         template<class T> void N::Rep<T>::release() { this->N::Rep<T>::~Rep(); }
         void use(N::Rep<int>& r) { r.release(); }",
        "release",
        Tables::EmptyInBoth,
    );
    inspect_tables(
        "namespace N { template<class T> struct Y { ~Y() {} }; }
         template<class T> void named(N::Y<T>* p) { p->N::Y<T>::~Y(); }
         void use(N::Y<int>* p) { named(p); }",
        "named",
        Tables::EmptyInBoth,
    );
    inspect_tables(
        "namespace N { template<class T> struct Rep { ~Rep() {} }; }
         template<class T> void global(N::Rep<T>* p) { p->::N::Rep<T>::~Rep(); }
         void use(N::Rep<int>* p) { global(p); }",
        "global",
        Tables::EmptyInBoth,
    );
}

/// The alias template and local alias take different paths through
/// destructor name lookup. Only the local alias keeps its first type.
#[test]
fn destructor_aliases_can_leave_the_resolved_table_empty() {
    inspect_tables(
        "template<class T> struct X { ~X() {} };
         template<class T> using A = X<T>;
         template<class T> void alias(X<T>* p) { p->A<T>::~X(); }
         void use(X<int>* p) { alias(p); }",
        "alias",
        Tables::EmptyInBoth,
    );
    inspect_tables(
        "template<class T> struct X { ~X() {} };
         template<class T> void local(X<T>* p) { using U = X<T>; p->U::~X(); }
         void use(X<int>* p) { local(p); }",
        "local",
        Tables::PatternOnly("U"),
    );
}

/// The class of the object is already known. The qualifier still
/// needs substitution and a check against that class or its bases.
#[test]
fn dependent_destructor_qualifier_on_a_known_object() {
    inspect(
        "template<class T> struct X { ~X() {} };
         template<class T> void fixed(X<int>& x) { x.X<T>::~X(); }
         void use(X<int>& x) { fixed<int>(x); }",
        "fixed",
        "X<T>",
        Some("X<int>"),
    );
    inspect(
        "struct W { ~W(); };
         template<class T> void plain(W& w) { w.T::~W(); }
         void use(W& w) { plain<W>(w); }",
        "plain",
        "T",
        Some("W"),
    );
    inspect(
        "template<class T> struct Base { ~Base() {} };
         struct D : Base<int> {};
         template<class T> void derived(D& d) { d.Base<T>::~Base(); }
         void use(D& d) { derived<int>(d); }",
        "derived",
        "Base<T>",
        Some("Base<int>"),
    );
    inspect(
        "template<class T> struct Base { ~Base() {} };
         struct A {}; struct M : A, Base<int> {};
         template<class T> void multiple(M& m) { m.Base<T>::~Base(); }
         void use(M& m) { multiple<int>(m); }",
        "multiple",
        "Base<T>",
        Some("Base<int>"),
    );
}

#[test]
fn a_reused_callee_keeps_the_dependent_first_type() {
    for src in [
        "struct W { ~W(); };
         extern W& w;
         template<class T> void a() { w.T::~W(); }
         void use() { a<W>(); }",
        "struct W { ~W(); };
         W g;
         template<class T> void a() { g.T::~W(); }
         void use() { a<W>(); }",
        "struct W { ~W(); };
         struct H { W m; template<class T> void a() { m.T::~W(); } };
         void use(H& h) { h.a<W>(); }",
        "struct W { ~W(); };
         struct H { static W m; template<class T> void a() { m.T::~W(); } };
         void use(H& h) { h.a<W>(); }",
        "struct W { ~W(); };
         W make();
         template<class T> void a() { make().T::~W(); }
         void use() { a<W>(); }",
    ] {
        with_callees(src, "a", |ast, sm, file, pattern, instance| {
            assert_eq!(instance, Some(pattern), "{src}");
            assert_eq!(ast.exprs.get(pattern).kind(), CXXPseudoDestructorExpr);
            let (ty, loc) = ast.templates.pseudo_dtor_first.get(pattern).copied().unwrap();
            assert_eq!(show(ast, ty), "T");
            assert_eq!(loc, sm.loc(file, u32::try_from(src.find("T::~W").unwrap()).unwrap()));
            assert_eq!(ast.templates.expr_begin.get(pattern), Some(&loc));
            assert_eq!(ast.templates.expr_nns.get(pattern), None);
        });
    }
}

#[test]
fn a_local_object_gets_a_rebuilt_member() {
    inspect(
        "struct W { ~W(); };
         template<class T> void a() { W w; w.T::~W(); }
         void use() { a<W>(); }",
        "a",
        "T",
        Some("W"),
    );
}

#[test]
fn a_prefixed_qualifier_on_a_known_object_is_in_the_pattern_only() {
    for (src, name) in [
        (
            "struct W { ~W(); };
             template<class T> struct TT { using type = W; using W2 = W; };
             template<class T> void a(W& w) { w.T::type::~W(); }
             void use(W& w) { a<TT<int>>(w); }",
            "T::type::",
        ),
        (
            "struct W { ~W(); };
             template<class T> void a(W& w) { w.T::W::~W(); }
             void use(W& w) { a<W>(w); }",
            "T::W::",
        ),
        (
            "struct W { ~W(); };
             template<class T> struct TT { using type = W; using W2 = W; };
             template<class T> void a(W& w) { w.TT<T>::W2::~W(); }
             void use(W& w) { a<int>(w); }",
            "TT<T>::W2::",
        ),
        (
            "struct W { ~W(); };
             template<class T> struct TT { using type = W; using W2 = W; };
             template<class T> void a(W& w) { w.TT<T>::type::~W(); }
             void use(W& w) { a<int>(w); }",
            "TT<T>::type::",
        ),
    ] {
        with_callees(src, "a", |ast, sm, file, pattern, instance| {
            let member = instance.expect("instantiated call");
            assert_eq!(ast.exprs.get(pattern).kind(), CXXPseudoDestructorExpr);
            assert_eq!(ast.exprs.get(member).kind(), MemberExpr);
            let at = sm.loc(file, u32::try_from(src.find(name).unwrap()).unwrap());
            for e in [pattern, member] {
                assert_eq!(ast.templates.pseudo_dtor_first.get(e), None);
                assert_eq!(ast.templates.expr_begin.get(e), Some(&at));
            }
            let nns = ast.templates.expr_nns.get(pattern).copied().unwrap();
            let mut written = String::new();
            kiln_ast::types::write_nns(
                &ast.types,
                &kiln_ast::dump::AstNames::new(ast),
                nns,
                &mut written,
            );
            assert_eq!(written, name);
            assert_eq!(ast.templates.expr_nns.get(member), None);
        });
    }
}

#[test]
fn a_known_scalar_has_neither_qualifier_entry() {
    for src in [
        "template<class T> void a(int& i) { i.T::~T(); }
         void u(int& i) { a<int>(i); }",
        "template<class T> void a(int* p) { p->T::~T(); }
         void u(int* p) { a<int>(p); }",
        "extern int gi;
         template<class T> void a() { gi.T::~T(); }
         void u() { a<int>(); }",
        "template<class T> void a() { int i = 0; i.T::~T(); }
         void u() { a<int>(); }",
    ] {
        with_callees(src, "a", |ast, _, _, pattern, instance| {
            for e in [pattern, instance.expect("instantiated call")] {
                assert_eq!(ast.exprs.get(e).kind(), CXXPseudoDestructorExpr, "{src}");
                assert_eq!(ast.templates.pseudo_dtor_first.get(e), None, "{src}");
                assert_eq!(ast.templates.expr_nns.get(e), None, "{src}");
                assert_eq!(ast.templates.expr_begin.get(e), None, "{src}");
            }
        });
    }
}

#[test]
fn a_dependent_object_with_a_qualified_alias_has_no_member_entry() {
    inspect_tables(
        "struct S { template<class X> struct TI { using Self = S; ~TI() {} };
                    template<class X> using AL = TI<X>; };
         template<class T> void a(T* p) { p->Self::template AL<int>::~TI<int>(); }
         void f(S::TI<int>* p) { a(p); }",
        "a",
        Tables::PatternOnly("Self::template AL<int>"),
    );
}
