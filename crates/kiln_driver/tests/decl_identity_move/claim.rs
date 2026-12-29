//! WP-6917: what an accepted merge promises. Each accepted program is
//! compared with its edited unit, where the two names of the move are one.

use super::merge::{answers, lands, namespace};
use super::{DeclIdentityMove, NamespaceRename, decl_identity_key, parse, scratch};
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::templates::SpecKind;

/// [dcl.typedef] A typedef-name can be declared again for the same type.
/// A class and a using-declaration have keys of their own beside it.
#[test]
fn a_typedef_name_beside_what_names_the_same_type() {
    lands(
        "claim-typedef",
        true,
        &[
            "namespace acme { struct S {}; } namespace legacy { typedef acme::S S; }",
            "namespace legacy { struct S {}; } namespace acme { typedef legacy::S S; }",
            "namespace acme { enum S { a }; } namespace legacy { typedef acme::S S; }",
            "namespace legacy { enum S { a }; } namespace acme { typedef legacy::S S; }",
            "namespace o { typedef int T; } namespace acme { using o::T; } namespace legacy { typedef int T; }",
            "namespace o { typedef int T; } namespace acme { typedef int T; } namespace legacy { using o::T; }",
            "namespace o { typedef int T; } namespace p { typedef int T; } \
             namespace acme { using p::T; } namespace legacy { using o::T; }",
            "namespace o { struct S {}; } namespace acme { using o::S; } namespace legacy { typedef o::S S; }",
            "namespace o { struct S {}; } namespace acme { typedef o::S S; } namespace legacy { using o::S; }",
        ],
    );
    answers(
        "claim-typedef-refused",
        true,
        &[
            (
                "namespace acme { typedef int T; } namespace legacy { typedef int T; }",
                "one typedef-name legacy::T / acme::T",
            ),
            (
                "namespace o { typedef int T; } namespace acme { using o::T; } namespace legacy { typedef long T; }",
                "clash legacy::T / using acme::T",
            ),
            (
                "namespace o { typedef int T; } namespace acme { typedef long T; } namespace legacy { using o::T; }",
                "clash using legacy::T / acme::T",
            ),
            (
                "namespace acme { struct S {}; struct R {}; } namespace legacy { typedef acme::R S; }",
                "clash legacy::S / acme::S",
            ),
            (
                "namespace legacy { struct S {}; struct R {}; } namespace acme { typedef legacy::R S; }",
                "clash legacy::S / acme::S",
            ),
        ],
    );
}

/// [enum.udecl] A using-enum-declaration names the enumerators, not the
/// enumeration.
#[test]
fn a_using_enum_does_not_introduce_the_enumeration() {
    lands(
        "claim-using-enum",
        true,
        &["namespace e { enum class E { n }; } namespace acme { struct E {}; } \
           namespace legacy { using enum e::E; }"],
    );
}

/// The kind says what the two become, or that they cannot stand together.
#[test]
fn a_redeclaration_is_one_entity() {
    let cases = [
        ("int f();", "int f();", "one function legacy::f() / acme::f()"),
        ("int f();", "int f() { return 1; }", "one function legacy::f() / acme::f()"),
        ("auto f();", "auto f() { return 1; }", "one function legacy::f() / acme::f()"),
        ("static int f();", "int f();", "one function legacy::f() / acme::f()"),
        ("int f();", "static int f();", "clash legacy::f() / acme::f()"),
        ("int f() { return 1; }", "int f() { return 1; }", "clash legacy::f() / acme::f()"),
        ("int f();", "long f();", "clash legacy::f() / acme::f()"),
        ("int f();", "struct H { friend int f() = delete; };", "clash legacy::f() / acme::f()"),
        ("extern \"C\" int f();", "int f();", "one function legacy::f() / acme::f()"),
        ("int f();", "extern \"C\" int f();", "clash legacy::f() / acme::f()"),
        ("int f() noexcept;", "int f();", "clash legacy::f() / acme::f()"),
        ("constexpr int f();", "int f();", "clash legacy::f() / acme::f()"),
        (
            "template<class T> void f(T);",
            "template<class U> void f(U) {}",
            "one function legacy::f / acme::f",
        ),
        // The friend is a member that lookup does not find.
        ("struct H { friend int f(); };", "int f();", "one function legacy::f() / acme::f()"),
        ("extern int x;", "int x;", "one variable legacy::x / acme::x"),
        ("int x;", "extern int x;", "one variable legacy::x / acme::x"),
        ("extern int x[];", "int x[3];", "one variable legacy::x / acme::x"),
        ("int x;", "int x;", "clash legacy::x / acme::x"),
        ("extern int x;", "long x;", "clash legacy::x / acme::x"),
        ("extern int x;", "static int x;", "clash legacy::x / acme::x"),
        (
            "template<class T> extern int x;",
            "template<class T> int x = 0;",
            "one variable legacy::x / acme::x",
        ),
        // A block-scope declaration, too.
        ("void g() { extern int x; }", "int x;", "one variable legacy::x / acme::g()::x"),
        ("struct S;", "struct S {};", "one class or enum legacy::S / acme::S"),
        ("struct S;", "class S;", "one class or enum legacy::S / acme::S"),
        ("struct S {};", "struct S {};", "clash legacy::S / acme::S"),
        (
            "template<class T, class U> struct S;",
            "template<class T> struct S {};",
            "clash legacy::S / acme::S",
        ),
        ("union S;", "struct S {};", "clash legacy::S / acme::S"),
        (
            "template<class T> struct S;",
            "template<class T> struct S {};",
            "one class or enum legacy::S / acme::S",
        ),
        (
            "enum class S : int;",
            "enum class S : int { a };",
            "one class or enum legacy::S / acme::S",
        ),
        ("enum class S : int;", "enum class S : long { a };", "clash legacy::S / acme::S"),
        ("enum class S : int;", "enum S : int { a };", "clash legacy::S / acme::S"),
        (
            "template<class T> using A = T;",
            "template<class T> using A = T;",
            "one typedef-name legacy::A / acme::A",
        ),
        (
            "template<class T> using A = T;",
            "template<class T> using A = T *;",
            "clash legacy::A / acme::A",
        ),
        (
            "template<class T> concept C = true;",
            "template<class T> concept C = true;",
            "clash legacy::C / acme::C",
        ),
    ];
    let dir = scratch("claim-one-entity");
    let path = dir.join("test.cpp");
    for (there, arriving, wanted) in cases {
        let before = format!("namespace acme {{ {there} }} namespace legacy {{ {arriving} }}");
        answers("claim-one-entity", false, &[(&before, wanted)]);
        // The class of the refusal is whether the edited unit compiles.
        let errors = errors(&path, &before.replace("legacy", "acme"));
        assert_eq!(errors == 0, wanted.starts_with("one "), "{before}");
    }
}

fn errors(path: &std::path::Path, text: &str) -> usize {
    use super::{FrontEndOptions, run_front_end};
    std::fs::write(path, text).unwrap();
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".into(), path.display().to_string()];
    run_front_end("kiln++", &args, FrontEndOptions::default(), |_| ()).unwrap().errors as usize
}

/// A member that introduces no name is nothing to compare. The key of `f`
/// writes the requirement through its template.
#[test]
fn a_member_without_a_name_is_not_compared() {
    lands(
        "claim-unnamed-members",
        false,
        &[
            "namespace acme { int k; } namespace legacy { template<class T> void f(T t) requires requires { t; }; }",
            "namespace acme {} namespace in { template<class T> void k(T); } \
             namespace legacy { template<class T> void f(T t) requires requires { in::k(t); }; }",
            "namespace acme {} namespace legacy { template<class T> requires requires(T t) { t; } void f(T t); }",
            "namespace acme {} namespace legacy { template<class T> concept C = requires(T t) { t; }; }",
            "namespace acme {} namespace legacy { bool k = requires { 1; }; }",
            "namespace acme {} namespace legacy { const int &k = 1; }",
            "namespace acme {} namespace legacy { struct A { int i; }; template<A a> struct B {}; B<A{1}> b; }",
            "namespace acme {} namespace legacy { template<class T> concept C = true; bool k = C<int>; }",
        ],
    );
}

/// Reduced from real code. The friend of the instantiation names a class
/// that is local to a function, so it has no key and no key can equal it.
#[test]
fn a_friend_with_a_local_class_in_its_signature_is_no_collision() {
    let box_ = "namespace acme { template<class T> struct I { \
                friend bool operator==(const I&, const I&) { return true; } }; }";
    let local = "void g() { struct Entry {}; acme::I<Entry> a; }";
    let template = "namespace legacy { template<class T> bool operator==(T, T); }";
    lands(
        "claim-local-class",
        true,
        &[
            &format!("{box_} {local} {template}"),
            // At file scope the class has a key. The kinds still differ.
            &format!("{box_} struct Entry {{}}; void g() {{ acme::I<Entry> a; }} {template}"),
            &format!("{box_} {local} namespace legacy {{ struct Q {{}}; bool operator==(Q, Q); }}"),
        ],
    );
    // Two declarations of one function.
    answers(
        "claim-local-class-refused",
        true,
        &[(
            &format!(
                "{box_} acme::I<int> a; namespace legacy {{ \
                 bool operator==(const acme::I<int>&, const acme::I<int>&); }}"
            ),
            "one function legacy::operator==(const acme::I<int> &, const acme::I<int> &) / \
             acme::operator==(const acme::I<int> &, const acme::I<int> &)",
        )],
    );
}

/// [temp.friend] Each class template defines a friend of its own, and the
/// key of the friend names the class template.
#[test]
fn friends_that_two_class_templates_define_stay_two() {
    lands(
        "claim-template-friends",
        false,
        &[
            "namespace acme { template<class T> struct I { friend void f(T) {} }; } \
             namespace legacy { template<class T> struct J { friend void f(T) {} }; }",
            "namespace acme { template<class T> struct I { template<class U> friend void f(T, U) {} }; } \
             namespace legacy { template<class T> struct J { template<class U> friend void f(T, U) {} }; }",
        ],
    );
    let both = "namespace acme { template<class T> struct I { friend void f(T) {} }; } \
                namespace legacy { template<class T> struct J { friend void f(T) {} }; }";
    // The instantiations meet, with and without a key.
    answers(
        "claim-template-friends-instantiated",
        false,
        &[
            (
                &format!("{both} acme::I<int> a; legacy::J<int> b;"),
                "clash legacy::f(int) / acme::f(int)",
            ),
            (
                &format!("{both} void g() {{ struct E {{}}; acme::I<E> a; legacy::J<E> b; }}"),
                "clash legacy::f(g()::E) / acme::f(g()::E)",
            ),
        ],
    );
}

/// Neither function has a key where a parameter has a type of an unnamed
/// namespace. The same parameter types are taken as one function.
#[test]
fn functions_without_keys_meet_by_their_parameter_types() {
    let unnamed = "namespace { struct U {}; struct V {}; }";
    answers(
        "claim-unkeyable",
        true,
        &[
            (
                &format!(
                    "{unnamed} namespace acme {{ void f(U); }} namespace legacy {{ void f(U); }}"
                ),
                "one function legacy::f((anonymous namespace)::U) / acme::f((anonymous namespace)::U)",
            ),
            (
                &format!(
                    "{unnamed} namespace acme {{ void f(U); }} namespace legacy {{ void f(V); }}"
                ),
                "accepted",
            ),
            (
                &format!(
                    "{unnamed} namespace acme {{ void f(U); }} namespace legacy {{ void f(int); }}"
                ),
                "accepted",
            ),
        ],
    );
}

/// The limit of the promise. The edited unit gives the specialization to
/// a more specialized template that it meets there. The key under the move
/// still names `f<int *>` of the template that it belonged to, and the
/// edited unit has that key too, for an instantiation with another body.
#[test]
fn a_specialization_can_go_to_another_template() {
    let dir = scratch("claim-specialization");
    let path = dir.join("test.cpp");
    let used = "int u(int *p) { return f<int *>(p); }";
    for (user, defined) in [("", false), (used, true)] {
        let before = format!(
            "namespace acme {{ template<class T> int f(T *) {{ return 1; }} }} \
             namespace legacy {{ template<class T> int f(T) {{ return 2; }} \
             template<> int f(int *) {{ return 3; }} {user} }}"
        );
        let specializations = |ast: &kiln_ast::Ast| -> Vec<_> {
            ast.decls.ids().filter(|&d| ast.spec_info(d).is_some()).collect()
        };
        let moved = parse(&path, &before, 22, |fe| {
            let ast = fe.ast;
            let ns = namespace(fe, "legacy");
            let plan = DeclIdentityMove::new(ast, fe.sm, super::RENAME, &[ns], &[]).unwrap();
            let [written] = specializations(ast)[..] else { panic!("one specialization") };
            plan.declaration_key(written).unwrap()
        });
        parse(&path, &before.replace("legacy", "acme"), 22, |fe| {
            let ast = fe.ast;
            let [written, instantiated] = specializations(ast)[..] else { panic!("two of them") };
            let kind = |d| ast.spec_info(d).unwrap().1.kind;
            let key = |d| decl_identity_key(ast, fe.sm, d, None).unwrap();
            assert_eq!(kind(written), SpecKind::ExplicitSpecialization);
            assert_eq!(kind(instantiated), SpecKind::ImplicitInstantiation);
            assert_ne!(key(written), moved);
            assert_eq!(key(instantiated), moved);
            assert_eq!(ast.definition(instantiated).is_some(), defined);
        });
    }
}

/// A move out of an inline namespace. What moves away is not in the way.
#[test]
fn a_moving_declaration_is_not_at_the_destination() {
    let dir = scratch("claim-inline-out");
    let path = dir.join("test.cpp");
    let rename = NamespaceRename { from: &["acme", "v"], to: &["acme"] };
    for (text, wanted) in [
        ("namespace acme { inline namespace v { int m; } int n; }", Ok(())),
        (
            "namespace acme { inline namespace v { extern int n; } int n; }",
            Err(["Var acme::v::n", "Var acme::n"]),
        ),
        // The image opens `acme::sub` anew.
        ("namespace acme { inline namespace v { namespace sub { int m; } } }", Ok(())),
    ] {
        parse(&path, text, 22, |fe| {
            let ast = fe.ast;
            let names = AstNames::for_keys(ast, fe.sm);
            let show = |d| format!("{:?} {}", ast.decls.get(d).kind(), names.decl_key(d));
            let ns = namespace(fe, "acme::v");
            let moved: Vec<_> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.semantic_parent(d) == Some(ns)
                        && ast.decls.get(d).kind() != DeclKind::UsingShadow
                })
                .collect();
            match (DeclIdentityMove::new(ast, fe.sm, rename, &moved, &[]), wanted) {
                (Ok(plan), Ok(())) => {
                    let m = ast.decls.ids().find(|&d| names.decl_key(d).ends_with("::m")).unwrap();
                    let key = plan.declaration_key(m).unwrap();
                    assert_eq!(key, decl_identity_key(ast, fe.sm, m, Some(rename)).unwrap());
                }
                (
                    Err(super::DeclIdentityMoveError::DestinationCollision {
                        incoming,
                        existing,
                        ..
                    }),
                    Err(both),
                ) => assert_eq!([show(incoming), show(existing)], both),
                (got, _) => panic!("{text}: {got:?}"),
            }
        });
    }
}
