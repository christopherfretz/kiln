//! The qualifier on the callee of a dependent destructor call (WP-6864).
use kiln_ast::{StmtId, types::Nns};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;
use std::sync::Arc;

fn inspect(src: &str, method: &str) {
    for clang_compat in [22, 19] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            written_refs: true,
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
        assert_eq!(engine.error_count(), 0);
        let mut count = 0;
        for d in ast.decls.ids() {
            if ast.decls.get(d).name().as_ident() != interner.get(method) {
                continue;
            }
            let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
            let stmt = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).last().unwrap();
            let call = ast.stmts.expr_stmt_expr(stmt);
            let e = ast.exprs.callee(call);
            let at = |loc| sm.line_col(loc).map(|x| (x.line, x.col));
            let nns = ast.templates.expr_nns.get(e).map(|&q| match ast.types.nns_view(q) {
                Nns::Type { ty, .. } => kiln_ast::types::print_type(
                    &ast.types,
                    &kiln_ast::dump::AstNames::new(ast),
                    ty,
                    kiln_ast::types::PrintOptions::SUGARED,
                ),
                _ => format!("{:?}", ast.types.nns_kind(q)),
            });
            let first = ast.templates.pseudo_dtor_first.get(e).map(|&(ty, loc)| {
                (
                    kiln_ast::types::print_type(
                        &ast.types,
                        &kiln_ast::dump::AstNames::new(ast),
                        ty,
                        kiln_ast::types::PrintOptions::SUGARED,
                    ),
                    at(loc),
                )
            });
            eprintln!(
                "{method} {clang_compat} inst={} callee={:?} nns={nns:?} first={first:?} begin={:?}",
                ast.instantiated_from(d).is_some(),
                ast.exprs.get(e).kind(),
                ast.templates.expr_begin.get(e).and_then(|&loc| at(loc))
            );
            count += 1;
        }
        assert!(count > 0);
    }
}

#[test]
fn measure() {
    inspect(
        r"template <class T, class D> struct Rep { virtual ~Rep() {} void release(); };
template <class T, class D> void Rep<T, D>::release() { this->Rep<T, D>::~Rep(); }
struct W { ~W(); }; void use() { Rep<W, int>* r = nullptr; if (r) r->release(); }
",
        "release",
    );
    inspect(
        r"template <class T> struct Opt { alignas(T) unsigned char buf[sizeof(T)]; T& ref() { return *reinterpret_cast<T*>(buf); } void destroy_impl() { ref().T::~T(); } };
struct W { ~W(); }; void use() { Opt<W> o; o.destroy_impl(); }
",
        "destroy_impl",
    );

    for (expr, ty) in [
        ("ref().T::~T()", "int"),
        ("ref().~T()", "W"),
        ("T* p=&ref(); p->T::~T()", "W"),
        ("using U=T; ref().U::~U()", "W"),
    ] {
        eprintln!("---{expr} {ty}");
        inspect(
            &format!(
                "template<class T> struct Opt {{ T& ref(); void destroy_impl() {{ {expr}; }} }}; struct W {{ ~W(); }}; void use() {{ Opt<{ty}> o; o.destroy_impl(); }}"
            ),
            "destroy_impl",
        );
    }
    inspect("namespace N {struct W { ~W(); };} N::W& ref(); void ns() {ref().N::W::~W();}", "ns");
    inspect(
        "template<class T, class D> struct Rep {~Rep() {} void nv() { this->Rep<T,D>::~Rep(); } void obj() { Rep& r=*this; r.Rep<T,D>::~Rep(); } }; struct W {}; void use(Rep<W,int>& r) { r.nv(); r.obj(); }",
        "nv",
    );
    inspect(
        "template<class T, class D> struct Rep {~Rep() {} void obj() { Rep& r=*this; r.Rep<T,D>::~Rep(); } }; struct W {}; void use(Rep<W,int>& r) { r.obj(); }",
        "obj",
    );
}
