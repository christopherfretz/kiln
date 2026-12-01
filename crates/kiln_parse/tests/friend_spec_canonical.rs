//! A befriended class template specialization names the same type as
//! the same template-id written anywhere else ([temp.type]/1,
//! [temp.over.link]/5, WP-3270): `friend It<T, true>;`,
//! `friend class It<T, true>;`, a friend function's parameter of that
//! type and a friend naming a member template's specialization give the
//! canonical type a member's `It<T, true> *` points to, in the pattern
//! (dependent) and in each instantiation. Reduced from real code (a
//! tooling client identifies entities by canonical type). Every source
//! here compiles with clang++-19 and clang++-22.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::ids::{DeclId, TypeId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Parses `src` (no errors allowed) and runs `check` on the unit.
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

/// The classes named `name` (the pattern and every specialization), each
/// with whether it is the pattern.
fn classes(ast: &Ast, name: &str) -> Vec<(DeclId, bool)> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXRecord
                && ast.definition(d) == Some(d)
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .map(|d| (d, ast.spec_info(d).is_none()))
        .collect()
}

/// The canonical types class `c` names: each friend's (a class friend's
/// type, a friend function's first parameter's) and each data member's
/// pointee, in member order.
fn named_types(ast: &Ast, c: DeclId) -> (Vec<TypeId>, Vec<TypeId>) {
    let canon = |q| ast.types.canonical(q).ty();
    let (mut friends, mut fields) = (Vec::new(), Vec::new());
    for m in ast.decls.members(c) {
        match ast.decls.get(m).kind() {
            DeclKind::Friend => match ast.decls.friend_target(m) {
                FriendTarget::Type { ty, .. } => friends.push(canon(ty)),
                FriendTarget::Decl(f) => {
                    let ty = ast.decls.get(f).ty().expect("a function type");
                    let p = ast.types.proto(ty).expect("a prototype");
                    friends.push(canon(ast.types.params(p)[0]));
                }
            },
            DeclKind::Field => {
                let ty = ast.decls.get(m).ty().expect("a field type");
                fields.push(canon(ast.types.pointee(ty).expect("a pointer member")));
            }
            _ => {}
        }
    }
    (friends, fields)
}

/// Every friend of class `name` (pattern and specializations) names the
/// one type all its pointer members point to.
fn assert_one_type(src: &str, name: &str, specs: usize) {
    parse(src, |ast| {
        let cs = classes(ast, name);
        assert_eq!(cs.iter().filter(|c| c.1).count(), 1, "one pattern of {name}");
        assert_eq!(cs.iter().filter(|c| !c.1).count(), specs, "specializations of {name}");
        for (c, pattern) in cs {
            let (friends, fields) = named_types(ast, c);
            assert!(!friends.is_empty() && !fields.is_empty(), "{name} (pattern: {pattern})");
            for f in &friends {
                for m in &fields {
                    assert_eq!(f, m, "{name} (pattern: {pattern}): friend vs member\n{src}");
                }
            }
        }
    });
}

const IT: &str = "template <class T, bool B> struct It {};\n";

#[test]
fn friend_type_specifier() {
    let src = format!(
        "{IT}template <class T> struct C {{ friend It<T, true>; It<T, true> *p; }};\n\
         C<int> c1; C<long> c2;\n"
    );
    assert_one_type(&src, "C", 2);
}

#[test]
fn friend_elaborated_class() {
    let src = format!(
        "{IT}template <class T> struct C {{\n\
           friend class It<T, true>;\n\
           It<T, true> *p;\n\
         }};\n\
         C<int> c1;\n"
    );
    assert_one_type(&src, "C", 1);
}

#[test]
fn friend_function_parameter() {
    let src = format!(
        "{IT}template <class T> struct C {{\n\
           friend void f(It<T, true>) {{}}\n\
           It<T, true> *p;\n\
         }};\n\
         C<int> c1;\n"
    );
    assert_one_type(&src, "C", 1);
}

#[test]
fn friend_member_template_specialization() {
    let src = "template <class T> struct C {\n\
                 template <class U, int N> struct In {};\n\
                 friend class In<T, 2>;\n\
                 In<T, 2> *p;\n\
               };\n\
               C<int> c1;\n";
    assert_one_type(src, "C", 1);
}

#[test]
fn elaborated_member_type() {
    // A plain elaborated reference takes the same path as a friend's.
    let src = format!(
        "{IT}template <class T> struct C {{\n\
           friend It<T, true>;\n\
           struct It<T, true> *p;\n\
           class It<T, true> *q;\n\
         }};\n\
         C<int> c1;\n"
    );
    assert_one_type(&src, "C", 1);
}

/// WP-3897: a friend function template defined in a class template plus a
/// namespace-scope declaration of the same function template must form one
/// symmetric redeclaration chain (`redecls_of`, `first`, `prev`) with
/// `instantiated_from == None` on the written namespace-scope declaration and
/// `instantiated_from == Some(pattern)` on the instantiated friend declaration,
/// through direct AST queries, `-fkiln-dump-ast`, and PCH snapshot round-trip.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks direct AST queries, AST dump, and PCH snapshot round-trip"
)]
fn friend_function_template_redecl_chain_and_instantiated_from() {
    let src = "\
namespace legacy {
template <class T> struct Q { template <class U> friend int f(const Q &, U) { return 0; } };
template <class U> int f(const Q<long> &, U);
inline Q<int> a; inline Q<long> b;
}
int use() { return legacy::f(legacy::b, 1) + f(legacy::a, 1); }
";
    let check_ast = |ast: &Ast, label: &str| {
        let fts: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
            })
            .collect();
        // 4 FunctionTemplates named `f`:
        // 1. in-class pattern inside Q<T> (dependent)
        // 2. written namespace-scope `template<class U> int f(const Q<long>&, U);`
        // 3. friend instantiation inside Q<int>
        // 4. friend instantiation inside Q<long> (redeclares #2)
        assert_eq!(fts.len(), 4, "{label}: expected 4 FunctionTemplate decls of f, got {fts:?}");
        let pat_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls.lexical_ctx(d).is_some_and(|l| {
                    ast.decls.get(l).kind() == DeclKind::CXXRecord && ast.spec_info(l).is_none()
                })
            })
            .expect("in-class pattern FunctionTemplate");
        let ns_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls
                    .lexical_ctx(d)
                    .is_none_or(|l| ast.decls.get(l).kind() == DeclKind::Namespace)
            })
            .expect("written namespace-scope FunctionTemplate");
        let friend_insts: Vec<DeclId> = fts
            .iter()
            .copied()
            .filter(|&d| {
                ast.decls.lexical_ctx(d).is_some_and(|l| {
                    ast.decls.get(l).kind() == DeclKind::CXXRecord && ast.spec_info(l).is_some()
                })
            })
            .collect();
        assert_eq!(friend_insts.len(), 2, "{label}: expected 2 friend instantiations");
        let long_t = friend_insts
            .iter()
            .copied()
            .find(|&d| ast.first(d) == ast.first(ns_t))
            .expect("Q<long> friend instantiation sharing entity with ns_t");
        let int_t = friend_insts
            .iter()
            .copied()
            .find(|&d| d != long_t)
            .expect("Q<int> friend instantiation");

        // Symmetric redecl chain containing BOTH ns_t and long_t.
        let r_ns: Vec<DeclId> = ast.redecls_of(ns_t).collect();
        let r_long: Vec<DeclId> = ast.redecls_of(long_t).collect();
        assert_eq!(r_ns, vec![long_t, ns_t], "{label}: redecls_of(ns_t)");
        assert_eq!(r_long, r_ns, "{label}: redecls_of must be symmetric");
        assert_eq!(ast.first(ns_t), ns_t, "{label}");
        assert_eq!(ast.first(long_t), ns_t, "{label}");
        assert_eq!(ast.prev(ns_t), None, "{label}");
        assert_eq!(ast.prev(long_t), Some(ns_t), "{label}");
        assert_eq!(ast.redecls_of(int_t).collect::<Vec<_>>(), vec![int_t], "{label}");

        // Pattern Function decls share the same symmetric chain.
        let pat_p = ast.template_info(pat_t).and_then(|i| i.pattern).expect("pat_p");
        let ns_p = ast.template_info(ns_t).and_then(|i| i.pattern).expect("ns_p");
        let long_p = ast.template_info(long_t).and_then(|i| i.pattern).expect("long_p");
        assert_eq!(ast.redecls_of(ns_p).collect::<Vec<_>>(), vec![long_p, ns_p], "{label}");
        assert_eq!(ast.redecls_of(long_p).collect::<Vec<_>>(), vec![long_p, ns_p], "{label}");
        assert_eq!(ast.instantiated_from(ns_p), None, "{label}: written pattern Function");
        assert_eq!(ast.instantiated_from(long_p), Some(pat_p), "{label}: friend pattern Function");

        // Written namespace-scope decl is NOT instantiated; friend instantiations ARE.
        assert_eq!(
            ast.instantiated_from(ns_t),
            None,
            "{label}: written namespace-scope FunctionTemplate must not have instantiated_from"
        );
        assert_eq!(
            ast.instantiated_from(long_t),
            Some(pat_t),
            "{label}: Q<long> friend FunctionTemplate must have instantiated_from == Some(pat_t)"
        );
        assert_eq!(
            ast.instantiated_from(int_t),
            Some(pat_t),
            "{label}: Q<int> friend FunctionTemplate must have instantiated_from == Some(pat_t)"
        );

        // Both calls instantiated concrete specializations with definitions.
        let specs: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.spec_info(d).is_some()
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
            })
            .collect();
        assert_eq!(specs.len(), 2, "{label}: expected 2 instantiated specializations of f");
        for &s in &specs {
            assert!(ast.definition(s).is_some(), "{label}: specialization {s:?} must be defined");
        }
    };

    parse(src, |ast| {
        check_ast(ast, "direct");
        let dump = kiln_ast::dump::dump_to_string(
            ast,
            &kiln_ast::dump::DumpOptions { ids: true, ..kiln_ast::dump::DumpOptions::default() },
        );
        assert!(
            dump.contains("FunctionTemplateDecl"),
            "AST dump must include FunctionTemplateDecl"
        );
        assert!(
            dump.contains("prev=#d"),
            "AST dump with ids must print prev=#d... link on redeclared friend:\n{dump}"
        );

        // PCH snapshot round-trip.
        let bytes = kiln_snap::to_bytes(ast);
        let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("snapshot decodes");
        check_ast(&restored, "pch_snapshot");
    });
}

/// WP-3897: namespace-scope declaration before class template definition, after
/// class template specialization, bodyless friend + namespace-scope definition,
/// and multiple instantiations where only one has a namespace-scope decl.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests before-class, after-instantiation, and bodyless friend orders"
)]
fn friend_function_template_redecl_orders_and_bodyless() {
    // 1. Namespace-scope decl BEFORE class template definition, plus 3
    //    instantiations (only Q<long> has a namespace-scope decl).
    let before_class = "\
namespace ns {
template <class T> struct Q;
template <class U> int f(const Q<long> &, U);
template <class T> struct Q { template <class U> friend int f(const Q &, U) { return 1; } };
inline Q<int> a; inline Q<long> b; inline Q<short> c;
}
int use() { return ns::f(ns::b, 1) + f(ns::a, 1) + f(ns::c, 1); }
";
    parse(before_class, |ast| {
        let fts: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
            })
            .collect();
        // pat + ns + 3 friend insts = 5.
        assert_eq!(fts.len(), 5, "before_class: {fts:?}");
        let ns_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls
                    .lexical_ctx(d)
                    .is_none_or(|l| ast.decls.get(l).kind() == DeclKind::Namespace)
            })
            .expect("ns_t");
        let pat_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls.lexical_ctx(d).is_some_and(|l| {
                    ast.decls.get(l).kind() == DeclKind::CXXRecord && ast.spec_info(l).is_none()
                })
            })
            .expect("pat_t");
        let long_t = fts
            .iter()
            .copied()
            .find(|&d| d != ns_t && ast.first(d) == ast.first(ns_t))
            .expect("long_t");
        assert_eq!(ast.redecls_of(ns_t).collect::<Vec<_>>(), vec![long_t, ns_t]);
        assert_eq!(ast.redecls_of(long_t).collect::<Vec<_>>(), vec![long_t, ns_t]);
        assert_eq!(ast.instantiated_from(ns_t), None);
        assert_eq!(ast.instantiated_from(long_t), Some(pat_t));
        for &other in &fts {
            if other != pat_t && other != ns_t && other != long_t {
                assert_eq!(ast.redecls_of(other).collect::<Vec<_>>(), vec![other]);
                assert_eq!(ast.instantiated_from(other), Some(pat_t));
            }
        }
    });

    // 2. Namespace-scope decl AFTER Q<long> instantiation.
    let after_inst = "\
namespace ns {
template <class T> struct Q { template <class U> friend int f(const Q &, U) { return 2; } };
inline Q<int> a; inline Q<long> b;
template <class U> int f(const Q<long> &, U);
}
int use() { return ns::f(ns::b, 1) + f(ns::a, 1); }
";
    parse(after_inst, |ast| {
        let fts: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
            })
            .collect();
        assert_eq!(fts.len(), 4, "after_inst: {fts:?}");
        let ns_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls
                    .lexical_ctx(d)
                    .is_none_or(|l| ast.decls.get(l).kind() == DeclKind::Namespace)
            })
            .expect("ns_t");
        let pat_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls.lexical_ctx(d).is_some_and(|l| {
                    ast.decls.get(l).kind() == DeclKind::CXXRecord && ast.spec_info(l).is_none()
                })
            })
            .expect("pat_t");
        let long_t = fts
            .iter()
            .copied()
            .find(|&d| d != ns_t && ast.first(d) == ast.first(ns_t))
            .expect("long_t");
        assert_eq!(ast.redecls_of(ns_t).collect::<Vec<_>>(), vec![ns_t, long_t]);
        assert_eq!(ast.redecls_of(long_t).collect::<Vec<_>>(), vec![ns_t, long_t]);
        assert_eq!(ast.first(ns_t), long_t);
        assert_eq!(ast.first(long_t), long_t);
        assert_eq!(ast.prev(ns_t), Some(long_t));
        assert_eq!(ast.prev(long_t), None);
        assert_eq!(ast.instantiated_from(ns_t), None);
        assert_eq!(ast.instantiated_from(long_t), Some(pat_t));
    });

    // 3. Bodyless friend function template inside Q + namespace-scope
    //    declaration and definition.
    let bodyless = "\
namespace ns {
template <class T> struct Q { template <class U> friend int f(const Q &, U); };
template <class U> int f(const Q<long> &, U);
inline Q<int> a; inline Q<long> b;
template <class U> int f(const Q<long> &, U) { return 42; }
}
int use() { return ns::f(ns::b, 1); }
";
    parse(bodyless, |ast| {
        let fts: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
            })
            .collect();
        // pat_t + ns_fwd + int_t + long_t + ns_def = 5.
        assert_eq!(fts.len(), 5, "bodyless: {fts:?}");
        let pat_t = fts
            .iter()
            .copied()
            .find(|&d| {
                ast.decls.lexical_ctx(d).is_some_and(|l| {
                    ast.decls.get(l).kind() == DeclKind::CXXRecord && ast.spec_info(l).is_none()
                })
            })
            .expect("pat_t");
        let ns_decls: Vec<DeclId> = fts
            .iter()
            .copied()
            .filter(|&d| {
                ast.decls
                    .lexical_ctx(d)
                    .is_none_or(|l| ast.decls.get(l).kind() == DeclKind::Namespace)
            })
            .collect();
        assert_eq!(ns_decls.len(), 2, "expected forward decl + definition at namespace scope");
        let (ns_fwd, ns_def) = (ns_decls[0], ns_decls[1]);
        let long_t = fts
            .iter()
            .copied()
            .find(|&d| d != ns_fwd && d != ns_def && ast.first(d) == ast.first(ns_fwd))
            .expect("long_t");
        let chain = vec![ns_def, long_t, ns_fwd];
        assert_eq!(ast.redecls_of(ns_fwd).collect::<Vec<_>>(), chain);
        assert_eq!(ast.redecls_of(long_t).collect::<Vec<_>>(), chain);
        assert_eq!(ast.redecls_of(ns_def).collect::<Vec<_>>(), chain);
        assert_eq!(ast.instantiated_from(ns_fwd), None);
        assert_eq!(ast.instantiated_from(ns_def), None);
        assert_eq!(ast.instantiated_from(long_t), Some(pat_t));
        let ns_fwd_p = ast.template_info(ns_fwd).and_then(|i| i.pattern).expect("ns_fwd_p");
        let ns_def_p = ast.template_info(ns_def).and_then(|i| i.pattern).expect("ns_def_p");
        assert_eq!(ast.definition(ns_fwd_p), Some(ns_def_p));
    });
}
