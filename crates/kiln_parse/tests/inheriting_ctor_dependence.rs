//! Inheriting constructors and other implicit class members follow their
//! class's `DeclFlags::DEPENDENT_CTX`, not the ambient template depth
//! ([temp.dep]/1, spec/sema-class.md §4.1, §4.10; WP-335, WP-5466).

use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn with_ast<R>(src: &str, check: impl FnOnce(&Ast, u32) -> R) -> R {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions::default();
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    check(&tu.ast, engine.error_count())
}

fn ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn inheriting_ctors_of(ast: &Ast, class_name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXConstructor
                && ast.decls.inheriting_ctor_shadow(d).is_some()
                && ast.decls.get(d).ctx().is_some_and(|c| ident(ast, c) == class_name)
        })
        .collect()
}

fn param_ids(ast: &Ast, f: DeclId) -> Vec<DeclId> {
    ast.decls.function(f).map(|x| ast.lists.iter::<DeclId>(x.params).collect()).unwrap_or_default()
}

/// Reduced repro (WP-5466): an inheriting constructor of concrete
/// specialization `D<int>` first selected while parsing class template `H`'s
/// non-dependent mem-initializer must have the exact same `DeclFlags` (no
/// `DEPENDENT_CTX`) on both the constructor and its parameter as when `H` is
/// a plain class, with no `PatternMemInits` record and non-empty resolved
/// `ctor_inits` once defined.
#[test]
fn inheriting_ctor_of_concrete_spec_matches_non_template_baseline() {
    const TMPL_H: &str = "\
struct B { const void *v; B(const void *x) : v(x) {} };
template <class> struct D : B { using B::B; };
template <class T> struct H { D<int> d; H(const void *p) : d(D<int>(p)) {} };
int use(const void *p) { H<int> h(p); return 0; }
";
    const PLAIN_H: &str = "\
struct B { const void *v; B(const void *x) : v(x) {} };
template <class> struct D : B { using B::B; };
struct H { D<int> d; H(const void *p) : d(D<int>(p)) {} };
int use(const void *p) { H h(p); return 0; }
";

    let inspect = |src: &str| -> (DeclFlags, Vec<DeclFlags>) {
        with_ast(src, |ast, errors| {
            assert_eq!(errors, 0, "unexpected parse errors");
            let ctors = inheriting_ctors_of(ast, "D");
            assert_eq!(ctors.len(), 1, "expected one inheriting ctor on D<int>");
            let dc = ctors[0];
            let flags = ast.decls.get(dc).flags();
            assert!(!flags.contains(DeclFlags::DEPENDENT_CTX), "inheriting ctor flags: {flags:?}");
            assert!(ast.pattern_mem_inits(dc).is_none(), "inheriting ctor has no pattern record");
            assert!(
                ast.decls.function(dc).is_some_and(|f| f.body.is_some()),
                "odr-used inheriting ctor is defined"
            );
            assert!(
                ast.ctor_inits(dc).next().is_some(),
                "defined inheriting ctor has resolved ctor_inits"
            );
            let pflags: Vec<DeclFlags> = param_ids(ast, dc)
                .into_iter()
                .map(|p| {
                    let f = ast.decls.get(p).flags();
                    assert!(
                        !f.contains(DeclFlags::DEPENDENT_CTX),
                        "inheriting ctor param flags: {f:?}"
                    );
                    f
                })
                .collect();
            assert_eq!(pflags.len(), 1);
            (flags, pflags)
        })
    };

    let tmpl_res = inspect(TMPL_H);
    let plain_res = inspect(PLAIN_H);
    assert_eq!(tmpl_res, plain_res, "template H vs plain H flags must match");
}

/// A plain non-template class `D` inheriting `B::B`, first used inside a
/// function template body (non-dependent expression at template depth > 0).
#[test]
fn inheriting_ctor_of_plain_class_first_used_in_function_template() {
    const IN_TMPL: &str = "\
struct B { const void *v; B(const void *x) : v(x) {} };
struct D : B { using B::B; };
template <class T> void f(const void *p) { D d(p); (void)d; }
void use(const void *p) { f<int>(p); }
";
    const IN_PLAIN: &str = "\
struct B { const void *v; B(const void *x) : v(x) {} };
struct D : B { using B::B; };
void f(const void *p) { D d(p); (void)d; }
void use(const void *p) { f(p); }
";

    let inspect = |src: &str| -> (DeclFlags, Vec<DeclFlags>) {
        with_ast(src, |ast, errors| {
            assert_eq!(errors, 0);
            let ctors = inheriting_ctors_of(ast, "D");
            assert_eq!(ctors.len(), 1);
            let dc = ctors[0];
            let flags = ast.decls.get(dc).flags();
            assert!(!flags.contains(DeclFlags::DEPENDENT_CTX), "flags: {flags:?}");
            assert!(ast.pattern_mem_inits(dc).is_none());
            assert!(ast.ctor_inits(dc).next().is_some());
            let pflags: Vec<DeclFlags> =
                param_ids(ast, dc).into_iter().map(|p| ast.decls.get(p).flags()).collect();
            assert_eq!(pflags.len(), 1);
            assert!(!pflags[0].contains(DeclFlags::DEPENDENT_CTX), "pflags: {:?}", pflags[0]);
            (flags, pflags)
        })
    };

    assert_eq!(inspect(IN_TMPL), inspect(IN_PLAIN));
}

/// Observable C++ effect of wrong `DEPENDENT_CTX` on an inheriting
/// constructor: `noexcept(D<int>(1))` inside a class template definition
/// evaluates the non-dependent operand immediately; `resolve_noexcept_operand`
/// skips resolving deferred exception specifications of functions marked
/// `DEPENDENT_CTX`, wrongly yielding `false` instead of `true`.
#[test]
fn noexcept_of_inheriting_ctor_inside_template_definition() {
    const SRC: &str = "\
struct B { B(int) noexcept {} };
template <class> struct D : B { using B::B; };
struct PlainD : B { using B::B; };
template <class T> struct H {
  static_assert(noexcept(D<int>(1)));
  static_assert(noexcept(PlainD(1)));
  static constexpr bool k = noexcept(D<int>(1)) && noexcept(PlainD(1));
};
static_assert(H<int>::k);
";
    with_ast(SRC, |ast, errors| {
        assert_eq!(
            errors, 0,
            "noexcept of inheriting ctors must resolve to true inside template H"
        );
        for name in ["D", "PlainD"] {
            let ctors = inheriting_ctors_of(ast, name);
            assert_eq!(ctors.len(), 1, "expected one inheriting ctor on {name}");
            assert!(!ast.decls.get(ctors[0]).has(DeclFlags::DEPENDENT_CTX));
        }
    });
}

/// Dependent classes keep `DeclFlags::DEPENDENT_CTX` on their implicit
/// members and parameters (synthesized member and friend `operator==` from
/// defaulted `operator<=>`), while their concrete specializations do not.
#[test]
fn dependent_class_implicit_members_keep_dependent_ctx() {
    // Minimal <compare> stand-in so the test needs no system headers.
    const PROG: &str = "\
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less, equal, equivalent, greater;
  friend constexpr bool operator==(strong_ordering a, decltype(nullptr)) { return a.v == 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1};
inline constexpr strong_ordering strong_ordering::equal{0};
inline constexpr strong_ordering strong_ordering::equivalent{0};
inline constexpr strong_ordering strong_ordering::greater{1};
}
template <class T> struct DepCmp {
  T x;
  auto operator<=>(const DepCmp &) const = default;
};
template <class T> struct DepFriendCmp {
  T x;
  friend auto operator<=>(const DepFriendCmp &, const DepFriendCmp &) = default;
};
DepCmp<int> c1{1};
DepFriendCmp<int> c2{2};
";
    with_ast(PROG, |ast, errors| {
        assert_eq!(errors, 0, "unexpected parse errors");
        // Implicit member operator== on DepCmp pattern keeps DEPENDENT_CTX,
        // while DepCmp<int>'s specialization does not.
        let mut saw_dep_member_eq = false;
        let mut saw_spec_member_eq = false;
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if n.kind() == DeclKind::CXXMethod
                && n.has(DeclFlags::IMPLICIT)
                && n.name().as_operator() == Some(kiln_ast::names::OverloadedOperator::EqualEqual)
                && let Some(c) = n.ctx()
                && ident(ast, c) == "DepCmp"
            {
                let c_dep = ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX);
                assert_eq!(n.has(DeclFlags::DEPENDENT_CTX), c_dep);
                let ps = param_ids(ast, d);
                assert_eq!(ps.len(), 1);
                assert_eq!(ast.decls.get(ps[0]).has(DeclFlags::DEPENDENT_CTX), c_dep);
                if c_dep {
                    saw_dep_member_eq = true;
                } else {
                    saw_spec_member_eq = true;
                }
            }
        }
        assert!(saw_dep_member_eq && saw_spec_member_eq);

        // Implicit friend operator== on DepFriendCmp pattern vs DepFriendCmp<int>.
        let mut saw_dep_friend_eq = false;
        let mut saw_spec_friend_eq = false;
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if n.kind() == DeclKind::Function
                && n.has(DeclFlags::IMPLICIT)
                && n.name().as_operator() == Some(kiln_ast::names::OverloadedOperator::EqualEqual)
                && let Some(lex) = ast.decls.lexical_ctx(d)
                && ident(ast, lex) == "DepFriendCmp"
            {
                let c_dep = ast.decls.get(lex).has(DeclFlags::DEPENDENT_CTX);
                assert_eq!(n.has(DeclFlags::DEPENDENT_CTX), c_dep);
                let ps = param_ids(ast, d);
                assert_eq!(ps.len(), 2);
                for p in ps {
                    assert_eq!(ast.decls.get(p).has(DeclFlags::DEPENDENT_CTX), c_dep);
                }
                if c_dep {
                    saw_dep_friend_eq = true;
                } else {
                    saw_spec_friend_eq = true;
                }
            }
        }
        assert!(saw_dep_friend_eq && saw_spec_friend_eq);
    });
}

/// `#pragma weak alias = target` encountered inside a template body declares
/// a translation-unit alias without `DEPENDENT_CTX` on the alias or its
/// implicit parameters (audited caller `declare_pragma_weak_alias`).
#[test]
fn pragma_weak_alias_inside_template_has_no_dependent_ctx() {
    const SRC: &str = "\
extern \"C\" void weak_target(int);
template <class T> void f() {
#pragma weak weak_alias = weak_target
}
";
    with_ast(SRC, |ast, errors| {
        assert_eq!(errors, 0);
        let aliases: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function && ident(ast, d) == "weak_alias"
            })
            .collect();
        assert_eq!(aliases.len(), 1);
        let a = aliases[0];
        assert!(!ast.decls.get(a).has(DeclFlags::DEPENDENT_CTX));
        let ps = param_ids(ast, a);
        assert_eq!(ps.len(), 1);
        assert!(!ast.decls.get(ps[0]).has(DeclFlags::DEPENDENT_CTX));
    });
}
