//! WP-6917: what an accepted merge promises. Each accepted program is
//! compared with its edited unit, where the two names of the move are one.

use super::merge::{answers, lands, named, namespace};
use super::{DeclIdentityMove, NamespaceRename, decl_identity_key, parse, scratch};
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::templates::SpecKind;
use kiln_driver::DestinationCollisionKind;
use kiln_driver::outcome::{OutcomeMap, UnitVerdict, compare, unit_outcome};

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
        ("auto f() { return 1; }", "auto f();", "one function legacy::f() / acme::f()"),
        ("int f();", "auto f();", "clash legacy::f() / acme::f()"),
        ("auto f();", "int f();", "clash legacy::f() / acme::f()"),
        ("auto f();", "decltype(auto) f();", "clash legacy::f() / acme::f()"),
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
            (
                &format!(
                    "{unnamed} namespace acme {{ void f(U); }} namespace legacy {{ void f(U, ...); }}"
                ),
                "accepted",
            ),
            (
                &format!(
                    "{unnamed} namespace acme {{ void f(U); }} namespace legacy {{ template<class T> void f(U); }}"
                ),
                "accepted",
            ),
            (
                &format!(
                    "{unnamed} namespace acme {{ template<class T> void f(U); }} namespace legacy {{ void f(U); }}"
                ),
                "accepted",
            ),
        ],
    );
}

/// In the edited unit [`SPECIAL`] belongs to [`OTHER`] where it finds both
/// templates ([temp.deduct.decl]).
const ONE: &str = "template<class T> int f(T) { return 2; }";
const SPECIAL: &str = "template<> int f(int *) { return 3; }";
const OTHER: &str = "template<class T> int f(T *) { return 1; }";
const USE: &str = "int u(int *p) { return f<int *>(p); }";

/// The keys and kinds of the specializations of a parse.
fn specializations(
    fe: &super::FrontEnd<'_, '_>,
    plan: Option<&DeclIdentityMove<'_>>,
) -> Vec<(SpecKind, Box<[u8]>)> {
    let ast = fe.ast;
    let special = ast.decls.ids().filter_map(|d| Some((d, ast.spec_info(d)?.1.kind)));
    let key = |d| match plan {
        Some(plan) => plan.declaration_key(d).unwrap(),
        None => decl_identity_key(ast, fe.sm, d, None).unwrap(),
    };
    special.map(|(d, kind)| (kind, key(d))).collect()
}

/// The edited unit's kind of the declaration that has the key which the
/// refused specialization would have under the move.
fn refused(before: &str, compat: u8, incoming: &str, existing: &str) -> SpecKind {
    let dir = scratch("claim-specialization");
    let path = dir.join("test.cpp");
    let key = parse(&path, before, compat, |fe| {
        let ast = fe.ast;
        let names = AstNames::for_keys(ast, fe.sm);
        let plan =
            DeclIdentityMove::new(ast, fe.sm, super::RENAME, &[namespace(fe, "legacy")], &[]);
        let Err(super::DeclIdentityMoveError::DestinationCollision {
            incoming: a,
            existing: b,
            kind: DestinationCollisionKind::SpecializationMayRebind { primary },
        }) = plan
        else {
            panic!("{before}: {plan:?}")
        };
        assert_eq!([names.decl_key(a), names.decl_key(b)], [incoming, existing], "{before}");
        let special = if ast.spec_info(a).is_some() { a } else { b };
        assert_eq!(ast.spec_info(special).unwrap().1.template, primary);
        // What is there already keeps its key.
        let rename = (special == a).then_some(super::RENAME);
        decl_identity_key(ast, fe.sm, special, rename).unwrap()
    });
    parse(&path, &before.replace("legacy", "acme"), compat, |fe| {
        specializations(fe, None).into_iter().find(|(_, k)| *k == key).unwrap().0
    })
}

/// An explicit specialization does not merge beside another template of
/// its name. Accepted, its key would stand in the edited unit for an
/// instantiation with another body.
#[test]
fn a_specialization_does_not_meet_another_template() {
    let spec = "legacy::f<int *>(int *)";
    let there = "acme::f<int *>(int *)";
    let ns =
        |name: &str, members: &[&str]| format!("namespace {name} {{ {} }} ", members.join(" "));
    let [other_v, one_v] = [OTHER, ONE].map(|t| format!("inline {}", ns("v", &[t])));
    let outside = "template<> int legacy::f(int *) { return 3; }";
    let rebound = [
        // The specialization arrives.
        (ns("acme", &[OTHER]) + &ns("legacy", &[ONE, SPECIAL]), spec, "acme::f"),
        (ns("acme", &[OTHER]) + &ns("legacy", &[ONE, SPECIAL, USE]), spec, "acme::f"),
        (ns("acme", &[OTHER]) + &ns("legacy", &[ONE]) + outside, spec, "acme::f"),
        // The other template does.
        (ns("legacy", &[OTHER]) + &ns("acme", &[ONE, SPECIAL]), "legacy::f", there),
        // One of the templates is in an inline namespace.
        (ns("acme", &[&other_v]) + &ns("legacy", &[ONE, SPECIAL]), spec, "acme::v::f"),
        (ns("acme", &[&other_v]) + &ns("legacy", &[ONE]) + outside, spec, "acme::v::f"),
        (ns("legacy", &[&other_v]) + &ns("acme", &[ONE, SPECIAL]), "legacy::v::f", there),
        (
            ns("acme", &[OTHER]) + &ns("legacy", &[&one_v, SPECIAL]),
            "legacy::v::f<int *>(int *)",
            "acme::f",
        ),
        (
            ns("legacy", &[OTHER]) + &ns("acme", &[&one_v, SPECIAL]),
            "legacy::f",
            "acme::v::f<int *>(int *)",
        ),
        // `v` is inline at the destination only.
        (
            ns("acme", &["inline namespace v {}"])
                + &ns("legacy", &[&ns("v", &[OTHER])])
                + &ns("acme", &[ONE, SPECIAL]),
            "legacy::v::f",
            there,
        ),
    ];
    for compat in [22, 19] {
        for (before, incoming, existing) in &rebound {
            let holder = refused(before, compat, incoming, existing);
            assert_eq!(holder, SpecKind::ImplicitInstantiation, "{before}");
        }
        // A template that arrives after the specialization does not take it.
        let after = ns("acme", &[ONE, SPECIAL]) + &ns("legacy", &[OTHER]);
        let holder = refused(&after, compat, "legacy::f", there);
        assert_eq!(holder, SpecKind::ExplicitSpecialization);
    }
}

/// The edited unit does not look for the template of a specialization
/// through a using-declaration, a using-directive or in an unnamed
/// namespace. A specialization alone with its template merges too, and so
/// do overloads without one.
#[test]
fn a_specialization_meets_no_template_that_it_cannot_find() {
    let arrives = format!("namespace legacy {{ {ONE} {SPECIAL} {USE} }}");
    let alone = format!("namespace acme {{ int g(); }} {arrives}");
    let programs = [
        format!("namespace o {{ {OTHER} }} namespace acme {{ using o::f; }} {arrives}"),
        format!("namespace o {{ {OTHER} }} namespace acme {{ using namespace o; }} {arrives}"),
        format!("namespace acme {{ namespace {{ {OTHER} }} }} {arrives}"),
        format!("namespace acme {{ {OTHER} }} namespace legacy {{ {ONE} {USE} }}"),
        // Templates that come from one side were together before.
        format!(
            "namespace acme {{ int g(); }} namespace legacy {{ {OTHER} {ONE} {SPECIAL} {USE} }}"
        ),
        format!(
            "namespace acme {{ {OTHER} {ONE} {SPECIAL} {USE} }} namespace legacy {{ int g(); }}"
        ),
        // The lookup from inside `v` ends there.
        format!(
            "namespace acme {{ {OTHER} }} namespace legacy {{ inline namespace v {{ {ONE} {SPECIAL} }} }}"
        ),
        // Another name, and a function.
        format!("namespace acme {{ template<class T> int g(T *); int f(int *); }} {arrives}"),
        alone,
    ];
    let programs: Vec<_> = programs.iter().map(String::as_str).collect();
    lands("claim-specialization-alone", false, &programs);
    let dir = scratch("claim-specialization-equal");
    let path = dir.join("test.cpp");
    for before in programs {
        let explicit = |all: Vec<(SpecKind, Box<[u8]>)>| -> Vec<_> {
            all.into_iter().filter(|(k, _)| *k == SpecKind::ExplicitSpecialization).collect()
        };
        let moved = parse(&path, before, 22, |fe| {
            let ns = namespace(fe, "legacy");
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, super::RENAME, &[ns], &[]).unwrap();
            explicit(specializations(fe, Some(&plan)))
        });
        let after = before.replace("legacy", "acme");
        assert_eq!(
            moved,
            parse(&path, &after, 22, |fe| explicit(specializations(fe, None))),
            "{before}"
        );
    }
}

/// The edited unit gives an explicit instantiation to the other template
/// in the same way. Its old key is there for an instantiation of the same
/// template as before, so it stands for no other definition.
#[test]
fn an_explicit_instantiation_can_go_to_another_template() {
    let dir = scratch("claim-instantiation");
    let path = dir.join("test.cpp");
    let before =
        format!("namespace acme {{ {OTHER} }} namespace legacy {{ {ONE} template int f(int *); }}");
    let moved = parse(&path, &before, 22, |fe| {
        let ns = namespace(fe, "legacy");
        let plan = DeclIdentityMove::new(fe.ast, fe.sm, super::RENAME, &[ns], &[]).unwrap();
        specializations(fe, Some(&plan))
    });
    let after = parse(&path, &before.replace("legacy", "acme"), 22, |fe| specializations(fe, None));
    let [(SpecKind::ExplicitInstantiationDefinition, key)] = &moved[..] else {
        panic!("{moved:?}")
    };
    let [(written, other), (deduced, old)] = &after[..] else { panic!("{after:?}") };
    assert_eq!(*written, SpecKind::ExplicitInstantiationDefinition);
    assert_eq!(*deduced, SpecKind::ImplicitInstantiation);
    assert_ne!(other, key);
    assert_eq!(old, key);
}

/// `OneEntity` says that kiln found no disagreement. These two it does not
/// see: the edited unit has an error, and the plan is refused all the same.
#[test]
fn some_disagreements_are_answered_as_one_entity() {
    let dir = scratch("claim-unseen");
    let path = dir.join("test.cpp");
    for (there, arriving, wanted) in [
        ("void f(int = 1);", "void f(int = 2);", "one function legacy::f(int) / acme::f(int)"),
        ("int f();", "auto f() { return 1; }", "one function legacy::f() / acme::f()"),
    ] {
        let before = format!("namespace acme {{ {there} }} namespace legacy {{ {arriving} }}");
        answers("claim-unseen", false, &[(&before, wanted)]);
        assert_eq!(errors(&path, &before.replace("legacy", "acme")), 1, "{before}");
    }
}

/// A move into a namespace of the same namespace. What is there moves on,
/// one level deeper, and is not in the way.
#[test]
fn a_namespace_can_move_into_itself() {
    let dir = scratch("claim-into-itself");
    let path = dir.join("test.cpp");
    let rename = NamespaceRename { from: &["legacy"], to: &["legacy", "d"] };
    let read = |text: &str, moves: bool| {
        parse(&path, text, 22, |fe| {
            let ast = fe.ast;
            let ns = namespace(fe, "legacy");
            let plan =
                moves.then(|| DeclIdentityMove::new(ast, fe.sm, rename, &[ns], &[]).unwrap());
            let vars = ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Var);
            let key = |d| match &plan {
                Some(plan) => plan.declaration_key(d).unwrap(),
                None => decl_identity_key(ast, fe.sm, d, None).unwrap(),
            };
            vars.map(key).collect::<Vec<_>>()
        })
    };
    let members =
        "int m; inline namespace v { int a; } namespace d { int m; namespace v { int b; } }";
    let moved = read(&format!("namespace legacy {{ {members} }}"), true);
    let after = read(&format!("namespace legacy {{ namespace d {{ {members} }} }}"), false);
    assert_eq!(moved.len(), 4);
    assert_eq!(moved, after);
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

/// The first declaration with C linkage determines which namespace the
/// destination check sees. Both orders give one entity in the edited unit.
#[test]
fn c_linkage_in_another_namespace_first() {
    let dir = scratch("claim-c-linkage-first");
    let path = dir.join("test.cpp");
    for (decl, arriving, reader, refusal) in [
        (
            "void f(int);",
            "void f(int) {}",
            "void call() { legacy::f(1); }",
            "one function legacy::f(int) / acme::f(int)",
        ),
        (
            "int x;",
            "int x;",
            "int read() { return legacy::x; }",
            "one variable legacy::x / acme::x",
        ),
    ] {
        let other = format!("namespace other {{ extern \"C\" {decl} }}");
        let acme = format!("namespace acme {{ extern \"C\" {decl} }}");
        let legacy = format!("namespace legacy {{ {arriving} }} {reader}");
        let before = format!("{other} {acme} {legacy}");
        answers(
            "claim-c-linkage-swapped",
            false,
            &[(&format!("{acme} {other} {legacy}"), refusal)],
        );
        for compat in [19, 22] {
            // Acceptance with 'other' first is recorded; not the wanted answer.
            let moved = parse(&path, &before, compat, |fe| {
                let ns = namespace(fe, "legacy");
                let plan = DeclIdentityMove::new(fe.ast, fe.sm, super::RENAME, &[ns], &[]).unwrap();
                unit_outcome(fe, OutcomeMap::Move(&plan))
            });
            let edited = parse(&path, &before.replace("legacy", "acme"), compat, |fe| {
                unit_outcome(fe, OutcomeMap::Identity)
            });
            assert_eq!(compare(&moved, &edited).unit, UnitVerdict::Different);
        }
    }
}

#[test]
fn a_stay_keeps_the_inline_namespace_open() {
    let dir = scratch("claim-inline-stay");
    let path = dir.join("test.cpp");
    let rename = NamespaceRename { from: &["acme", "v", "sub"], to: &["acme", "sub"] };
    let before = "namespace acme { inline namespace v { namespace sub { void keep(); int q; } } }
                  int read() { return acme::v::sub::q; }";
    let after = "namespace acme { inline namespace v { namespace sub { void keep(); } } }
                 namespace acme { namespace sub { int q; } } int read() { return acme::sub::q; }";
    for compat in [19, 22] {
        let moved = parse(&path, before, compat, |fe| {
            let ns = namespace(fe, "acme::v::sub");
            let keep = named(fe, "acme::v::sub::keep()", |k| k == DeclKind::Function);
            let q = named(fe, "acme::v::sub::q", |k| k == DeclKind::Var);
            assert!(matches!(
                DeclIdentityMove::new(fe.ast, fe.sm, rename, &[q], &[]),
                Err(super::DeclIdentityMoveError::DestinationAmbiguous { .. })
            ));
            // Acceptance with the stay is recorded; not the wanted answer.
            let plan =
                DeclIdentityMove::with_stays(fe.ast, fe.sm, rename, &[ns], &[keep], &[]).unwrap();
            unit_outcome(fe, OutcomeMap::Move(&plan))
        });
        let edited = parse(&path, after, compat, |fe| {
            named(fe, "acme::v::sub::q", |k| k == DeclKind::Var);
            unit_outcome(fe, OutcomeMap::Identity)
        });
        assert_eq!(compare(&moved, &edited).unit, UnitVerdict::Different);
    }
}

#[test]
fn a_thread_local_definition_meets_a_non_thread_local_declaration() {
    let before = "namespace acme { extern int x; } namespace legacy { thread_local int x; }";
    // OneEntity for incompatible storage is recorded; not the wanted answer.
    answers("claim-thread-storage", true, &[(before, "one variable legacy::x / acme::x")]);
    let dir = scratch("claim-thread-image");
    assert_eq!(errors(&dir.join("test.cpp"), &before.replace("legacy", "acme")), 1);
}

#[test]
fn a_function_meets_its_own_using_declaration() {
    let before = "namespace acme { void f(int); using acme::f; } namespace legacy { void f(int); }";
    // Clash for a valid redeclaration is recorded; not the wanted answer.
    answers("claim-own-using", true, &[(before, "clash legacy::f(int) / using acme::f")]);
    let dir = scratch("claim-own-image");
    parse(&dir.join("test.cpp"), &before.replace("legacy", "acme"), 22, |fe| {
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let functions: Vec<_> = fe
            .ast
            .decls
            .ids()
            .filter(|&d| {
                fe.ast.decls.get(d).kind() == DeclKind::Function
                    && names.decl_key(d) == "acme::f(int)"
            })
            .collect();
        assert_eq!(functions.len(), 2);
        assert_eq!(fe.ast.first(functions[1]), functions[0]);
    });
}

const TWO_SOURCES: &str = "namespace o { void f(int); } namespace p { void f(int); }";

#[test]
fn two_imports_keep_distinct_functions_of_one_signature() {
    let before = format!(
        "{TWO_SOURCES} namespace acme {{ using o::f; }} namespace legacy {{ using p::f; }}"
    );
    // Clash for two valid imports is recorded; not the wanted answer.
    answers("claim-two-imports", true, &[(&before, "clash using legacy::f / using acme::f")]);
    let dir = scratch("claim-two-images");
    parse(&dir.join("test.cpp"), &before.replace("legacy", "acme"), 22, |fe| {
        let key = |s| super::plain(fe, named(fe, s, |k| k == DeclKind::Function));
        assert_ne!(key("o::f(int)"), key("p::f(int)"));
    });
}

#[test]
fn a_repeated_import_beside_another_function_of_the_same_signature() {
    let before = format!(
        "{TWO_SOURCES} namespace acme {{ using o::f; using p::f; }} namespace legacy {{ using o::f; }}"
    );
    lands("claim-repeat-beside-another", true, &[&before]);
}
