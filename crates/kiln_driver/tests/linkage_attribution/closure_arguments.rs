//! WP-5353. Itanium §5.1.8, spec/ast.md §29.4 and spec/abi.md
//! “Template specializations”. A closure can carry its owner's linkage
//! into a specialization even though the closure has no formal linkage.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kiln_ast::names::DeclName;
use kiln_ast::types::ArgView;
use kiln_driver::linkage_names::{Emission, Linkage, LinkageUnknown, OnUse};

use super::{
    AttributionUnknown, DependencyMatches, attributed_linkage_names, compare, decl_identity_key,
    key, meets, parse,
};

fn identity_row(entity: usize) -> (usize, Option<usize>, AttributionUnknown) {
    (entity, None, AttributionUnknown::SymbolSet(LinkageUnknown::Identity))
}

fn rows(unknown: &[&kiln_driver::Undetermined]) -> Vec<(usize, Option<usize>, AttributionUnknown)> {
    unknown.iter().map(|u| (u.entity, u.symbol, u.cause)).collect()
}

const K: &str = "template<class T> int k(T) { return 0; }\n";
const DEFAULTS: &str = "struct S {
  static int f(int a = k([](auto x){ return 1; }),
               int b = k([](auto x){ return 2; }),
               int c = k([]<class T>(T x){ return 3; })) { return a + b + c; }
};
int use() { return S::f(); }
";

/// [dcl.fct.default], [expr.prim.lambda.closure]. The first two
/// closures have equal signatures and ordinals in different parameters.
#[test]
fn member_defaults_retain_each_specialization_and_owner_dependency() {
    let expected = [
        "_Z1kIZN1S1fEiiiEd0_UlT_E_EiS1_",
        "_Z1kIZN1S1fEiiiEd1_UlT_E_EiS1_",
        "_Z1kIZN1S1fEiiiEd_UlTyT_E_EiS1_",
    ];
    let images = Mutex::new(Vec::new());
    let renamed =
        DEFAULTS.replace("int a =", "int renamed =").replace("return a +", "return renamed +");
    for src in [format!("{K}{DEFAULTS}"), format!("int unrelated();\n{K}{renamed}")] {
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let class = key(&tu, "S");
            let function = key(&tu, "S::f");
            let mut groups = BTreeMap::new();
            for e in tu.entities.iter().filter(|e| e.qualified_name.as_ref() == "k") {
                assert_eq!(e.linkage, Linkage::External);
                assert_eq!(e.emission, Emission::OnUse(OnUse::ImplicitInstantiation));
                assert!(e.defined_here);
                let [s] = e.symbols.as_deref().unwrap() else { panic!("{e:?}") };
                let (_, spec) = fe.ast.spec_info(e.decl).unwrap();
                let ArgView::Type(ty) = fe.ast.types.args(spec.args)[0].view() else { panic!() };
                let closure = fe.ast.types.as_record(ty).unwrap();
                let arg = decl_identity_key(fe.ast, fe.sm, closure, None).unwrap();
                for dep in [class, function, &arg] {
                    assert!(meets(s, dep), "{s:?}");
                    compare(&tu, &[dep]);
                }
                assert!(groups.insert(s.name.clone(), (e.key.clone().unwrap(), arg)).is_none());
            }
            assert_eq!(groups.keys().map(AsRef::as_ref).collect::<Vec<&str>>(), expected);
            assert_eq!(groups.values().map(|(k, _)| k).collect::<BTreeSet<_>>().len(), 3);
            assert_eq!(groups.values().map(|(_, arg)| arg).collect::<BTreeSet<_>>().len(), 3);
            compare(&tu, &[class, function]);
            images.lock().unwrap().push(groups);
        });
    }
    let images = images.into_inner().unwrap();
    assert_eq!(images.len(), 4);
    assert!(images.windows(2).all(|w| w[0] == w[1]));
}

/// [basic.link], [dcl.fct.default]. The definition need not be inline.
/// An anonymous-namespace owner and an unnumbered free-function default
/// still yield internal specializations.
#[test]
fn default_arguments_follow_the_enclosing_function() {
    let src = r"
template<class T> int k(T) { return 0; }
struct Out { static int f(int = k([]{})); };
int Out::f(int x) { return x; }
namespace { struct Hidden { static int f(int x = k([]{})) { return x; } }; }
static int local(int y = k([]{})) { return y; }
int use() { return Out::f() + Hidden::f() + local(); }
";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let mut internal = 0;
        let mut external = 0;
        let k = DeclName::ident(fe.ast.symbols().get("k").unwrap());
        for d in fe.ast.decls.ids() {
            if fe.ast.spec_info(d).is_none() || fe.ast.decls.get(d).name() != k {
                continue;
            }
            let e = tu.entities.iter().find(|e| e.decl == d);
            match fe.ast.linkage(d) {
                Linkage::Internal => {
                    assert!(e.is_none());
                    internal += 1;
                }
                Linkage::External => {
                    let s = &e.unwrap().symbols.as_ref().unwrap()[0];
                    assert!(meets(s, key(&tu, "Out::f")));
                    external += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!((internal, external), (2, 1));
    });
}

/// [class.mem.general], [class.static.data], [dcl.inline]. A field and
/// an inline variable provide different contexts for a numbered closure.
#[test]
fn member_and_inline_initializers_preserve_external_specializations() {
    for (source, expected) in [
        (
            "struct S { int a = k([](auto x){ return 1; }); int b = k([]<class T>(T x){ return 2; }); };
             int use() { S s; return s.a + s.b; }",
            [("_Z1kIN1S1aMUlT_E_EEiS2_", "S"), ("_Z1kIN1S1bMUlTyT_E_EEiS2_", "S")],
        ),
        (
            "struct S { static inline int a = k([](auto x){ return 1; }); };
             inline int b = k([]<class T>(T x){ return 2; });
             int use() { return S::a + b; }",
            [("_Z1kIN1S1aMUlT_E_EEiS2_", "S::a"), ("_Z1kIN1bMUlTyT_E_EEiS1_", "b")],
        ),
    ] {
        parse(&format!("{K}{source}"), true, |fe| {
            let tu = attributed_linkage_names(fe,None);
            for (name, owner) in expected {
                let s = super::named_symbol(&tu, name);
                assert!(meets(s, key(&tu,owner)));
                compare(&tu, &[key(&tu,owner)]);
            }
        });
    }
}

/// [temp.param], [basic.link]. These free default arguments and non-inline
/// variable initializers produce local k symbols at both compatibility levels.
#[test]
fn internal_closure_specializations_stay_local() {
    for source in [
        "int f(int x = k([](auto){ return 1; })) { return x; } int use() { return f(); }",
        "struct S { static int a; }; int S::a = k([](auto){ return 1; }); int use() { return S::a; }",
        "template<auto F = [](auto){ return 1; }> struct S { static int f() { return k(F); } };
         int use() { return S<>::f(); }",
        "template<class F = decltype([](auto){ return 1; })> struct S { static int f() { return k(F{}); } };
         int use() { return S<>::f(); }",
    ] {
        parse(&format!("{K}{source}"), true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let k = DeclName::ident(fe.ast.symbols().get("k").unwrap());
            let d = fe.ast.decls.ids().find(|&d| fe.ast.spec_info(d).is_some() && fe.ast.decls.get(d).name() == k).unwrap();
            assert_eq!(fe.ast.linkage(d), Linkage::Internal);
            assert!(!tu.entities.iter().any(|e| e.decl == d));
        });
    }
}

/// [temp.constr.decl], [expr.prim.req]. An unsupported constraint expression
/// leaves the emitted function in the reverse index as an explicit unknown.
#[test]
fn constrained_functions_cannot_silently_disappear() {
    for requirement in
        ["(k([](auto x){ return 1; }) == 1)", "requires(T x) { k([](auto x){ return 1; }); }"]
    {
        let src = format!(
            "template<class T> constexpr int k(T) {{ return 1; }}
            template<class T> requires {requirement}
            int f(T) {{ return 2; }}
            int use() {{ return f(0); }}"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let entity = tu
                .entities
                .iter()
                .position(|e| {
                    e.qualified_name.as_ref() == "f" && fe.ast.spec_info(e.decl).is_some()
                })
                .unwrap();
            let user = key(&tu, "use");
            compare(&tu, &[user]);
            let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[user])
            else {
                panic!("missing constrained specialization")
            };
            // Clang emits f<int> with the lambda in the constraint.
            // The failed mangling takes precedence over a missing key.
            assert!(rows(&undetermined).contains(&(
                entity,
                None,
                AttributionUnknown::SymbolSet(LinkageUnknown::Mangling)
            )));
        });
    }
}

/// [temp.param]. In a named namespace the default template argument
/// closures give externally visible specializations. Their template
/// parameter owners have no standalone identity.
#[test]
fn named_namespace_template_defaults_remain_undetermined() {
    let source = "namespace A {
        template<auto F=[](auto){return 1;}> struct S { static int f() { return k(F); } };
        template<class F=decltype([]{})> struct T { static int f() { return k(F{}); } };
    }
    int use() { return A::S<>::f() + A::T<>::f(); }";
    parse(&format!("{K}{source}"), true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let owner = key(&tu, "use");
        compare(&tu, &[owner]);
        let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[owner])
        else {
            panic!("unclassified default template arguments");
        };
        for (qualified, expected) in [("k", 2), ("A::S<>::f", 1), ("A::T<>::f", 1)] {
            assert_eq!(
                undetermined
                    .iter()
                    .filter(|row| {
                        row.symbol.is_none()
                            && row.cause == AttributionUnknown::SymbolSet(LinkageUnknown::Identity)
                            && tu.entities[row.entity].qualified_name.as_ref() == qualified
                    })
                    .count(),
                expected,
                "{qualified}"
            );
        }
    });
}

/// [dcl.fct.default], [temp.over.link]. Numbering restarts for each
/// parameter of each function. In particular, two instantiations of the
/// same member template use the same written default.
#[test]
fn equal_default_argument_closures_include_the_enclosing_function() {
    let src = "
struct S {
  S(int a = k([](auto){return 1;}), int b = k([](auto){return 2;})) {}
  int operator()(int a = k([](auto){return 3;})) const {return a;}
  int m(int a = k([](auto){return 5;})) const {return a;}
  template<class U> static int t(U, int a = k([](auto){return 4;})){return a;}
  virtual int v(int a = k([](auto){return 6;})) const {return a;}
  friend int fr(S const&, int a = k([](auto){return 7;})){return a;}
};
int use() { S s; return s()+s.m()+S::t(1)+S::t(1.0)+s.v()+fr(s); }
";
    check_function_defaults(src, 8, 8);
}

/// [temp.friend], [dcl.fct.default]. Every closure here is in slot zero.
/// ADL needs the explicit argument to fr, so its default forms a keyed
/// specialization without requiring a symbol for the unused function.
#[test]
fn equal_default_argument_closures_in_slot_zero() {
    let src = "
struct S {
  S(int a = k([](auto){return 1;})) {}
  int operator()(int a = k([](auto){return 3;})) const {return a;}
  int m(int a = k([](auto){return 5;})) const {return a;}
  template<class U> static int t(int a = k([](auto){return 4;})){return a;}
  virtual int v(int a = k([](auto){return 6;})) const {return a;}
  friend int fr(S* a = (k([](auto){return 7;}), nullptr)){return a != nullptr;}
};
int use() { S s; return s()+s.m()+S::t<int>()+S::t<double>()+s.v()+fr(&s); }
";
    check_function_defaults(src, 7, 6);
}

fn check_function_defaults(src: &str, count: usize, expected_symbols: usize) {
    parse(&format!("{K}{src}"), true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let mut functions = BTreeSet::new();
        let mut arguments = BTreeSet::new();
        let mut symbols = BTreeSet::new();
        for entity in tu.entities.iter().filter(|e| e.qualified_name.as_ref() == "k") {
            let names = entity.symbols.as_deref().unwrap();
            let (_, spec) = fe.ast.spec_info(entity.decl).unwrap();
            let ArgView::Type(ty) = fe.ast.types.args(spec.args)[0].view() else { panic!() };
            let closure = fe.ast.types.as_record(ty).unwrap();
            let arg = decl_identity_key(fe.ast, fe.sm, closure, None).unwrap();
            functions.insert(entity.key.as_deref().unwrap());
            arguments.insert(arg);
            symbols.extend(names.iter().map(|s| s.name.as_ref()));
        }
        assert_eq!(symbols.len(), expected_symbols);
        assert_eq!(functions.len(), count, "default argument specializations");
        assert_eq!(arguments.len(), count, "closure argument keys");
    });
}

/// [temp.param], [expr.prim.lambda.closure]. A type-only class or an
/// alias supplies no symbols to stand in for its default argument's call
/// operator. A variable's own unknown must not mask a missing operator.
#[test]
fn template_default_operators_are_visible_to_namespace_queries() {
    for (declaration, call, variable) in [
        (
            "template<class F = decltype([](int x){return x;})> struct B { using type = F; };",
            "n::B<>::type{}(1)",
            None,
        ),
        ("template<class F = decltype([](int x){return x;})> using Al = F;", "n::Al<>{}(3)", None),
        (
            "template<auto F = [](int x){return x;}> struct B { static constexpr auto g = F; };",
            "n::B<>::g(1)",
            Some("n::B<>::g"),
        ),
        (
            "template<auto F = [](int x){return x;}> inline constexpr auto vf = F;",
            "n::vf<>(1)",
            Some("n::vf"),
        ),
    ] {
        let src = format!(
            "namespace n {{ {declaration} }}
             inline int u() {{ return {call}; }}
             int use() {{ return u(); }}"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let name = DeclName::ident(fe.ast.symbols().get("n").unwrap());
            let ns = fe.ast.lookup_local(fe.ast.tu, name).single().unwrap();
            let ns_key = decl_identity_key(fe.ast, fe.sm, ns, None).unwrap();
            compare(&tu, &[&ns_key]);
            let DependencyMatches::Partial { undetermined, .. } =
                tu.symbols_depending_on(&[&ns_key])
            else {
                panic!("omitted closure for {declaration}")
            };
            for expected in std::iter::once("n::(anonymous class)::operator()").chain(variable) {
                let entity = tu
                    .entities
                    .iter()
                    .position(|e| e.qualified_name.as_ref() == expected)
                    .unwrap_or_else(|| panic!("missing {expected} for {declaration}"));
                assert_eq!(tu.entities[entity].linkage, Linkage::External);
                assert!(tu.entities[entity].key.is_none());
                assert!(
                    rows(&undetermined).contains(&identity_row(entity)),
                    "{expected} for {declaration}"
                );
            }
        });
    }
}

/// [basic.link]. The same alias in the global namespace or a nested
/// anonymous namespace emits an internal call operator.
#[test]
fn template_defaults_with_internal_operators_stay_local() {
    let alias = "template<class F = decltype([](int x){return x;})> using Al = F;";
    for (declaration, call) in [
        (alias.to_owned(), "Al<>{}(1)"),
        (format!("namespace {{ namespace n {{ {alias} }} }}"), "n::Al<>{}(1)"),
    ] {
        parse(&format!("{declaration} int use() {{ return {call}; }}"), true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            assert!(fe.ast.decls.ids().any(|d| fe.ast.call_op_lambda(d).is_some()));
            assert!(!tu.entities.iter().any(|e| fe.ast.call_op_lambda(e.decl).is_some()));
        });
    }
}

/// [temp.param], [temp.arg.template]. G belongs to TT, which belongs to
/// the class or alias template. Neither parameter provides an ABI group.
#[test]
fn template_template_defaults_have_a_call_operator_group() {
    let alias = "template<class X> using W = X;
        template<template<class G = decltype([](int x){ return x; })> class TT = W>
        using Al = TT<>;";
    let class = "template<class X> struct W { using type = X; };
        template<template<class G = decltype([](int x){ return x; })> class TT = W>
        struct B { using type = typename TT<>::type; };";
    for (declarations, expression) in [
        (format!("namespace n {{ {class} }}"), "n::B<>::type{}(1)"),
        (format!("namespace n {{ {alias} }}"), "n::Al<>{}(1)"),
        (alias.to_owned(), "Al<>{}(1)"),
    ] {
        let src = format!(
            "{declarations}
             inline int u() {{ return {expression}; }}
             int use() {{ return u(); }}"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let ns_key = expression.starts_with("n::").then(|| {
                let name = DeclName::ident(fe.ast.symbols().get("n").unwrap());
                let ns = fe.ast.lookup_local(fe.ast.tu, name).single().unwrap();
                decl_identity_key(fe.ast, fe.sm, ns, None).unwrap()
            });
            let calls = tu
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| fe.ast.call_op_lambda(e.decl).is_some())
                .collect::<Vec<_>>();
            let [(entity, op)] = calls.as_slice() else { panic!("{expression}: {calls:?}") };
            assert_eq!(op.linkage, Linkage::External);
            assert_eq!(op.emission, Emission::OnUse(OnUse::Inline));
            assert_eq!(op.symbols.as_ref().unwrap_err(), &LinkageUnknown::Identity);
            for mover in std::iter::once(key(&tu, "u")).chain(ns_key.as_deref()) {
                compare(&tu, &[mover]);
                let DependencyMatches::Partial { undetermined, .. } =
                    tu.symbols_depending_on(&[mover])
                else {
                    panic!("omitted operator in {expression}")
                };
                assert_eq!(rows(&undetermined), [identity_row(*entity)]);
            }
        });
    }
}

/// [basic.link], [expr.prim.lambda.closure]. The namespace has external
/// linkage but H forces the call operator to be local. Unused helpers must
/// not turn a complete answer into an indeterminate one.
#[test]
fn template_default_with_internal_parameter_has_no_external_rows() {
    let src = "namespace { struct H {}; }
               namespace n { template<class F = decltype([](H){ return 1; })> using Al = F; }
               int use() { return n::Al<>{}(H{}); }";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let name = DeclName::ident(fe.ast.symbols().get("n").unwrap());
        let ns = fe.ast.lookup_local(fe.ast.tu, name).single().unwrap();
        let ns_key = decl_identity_key(fe.ast, fe.sm, ns, None).unwrap();
        assert!(fe.ast.decls.ids().any(|d| fe.ast.call_op_lambda(d).is_some()));
        assert!(!tu.entities.iter().any(|e| fe.ast.call_op_lambda(e.decl).is_some()));
        compare(&tu, &[&ns_key]);
        assert!(matches!(tu.symbols_depending_on(&[&ns_key]),
            DependencyMatches::Complete(found) if found.is_empty()));
    });
}

/// [expr.prim.lambda.closure]. A direct call needs only the call operator.
/// Unary + forces the function-pointer conversion and the static invoker.
#[test]
fn template_default_conversion_helpers_require_a_use() {
    for (expression, count) in [("n::Al<>{}(3)", 1), ("(+n::Al<>{})(3)", 3)] {
        let src = format!(
            "namespace n {{ template<class F = decltype([](int x){{return x;}})> using Al = F; }}
             inline int u() {{ return {expression}; }}
             int use() {{ return u(); }}"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let mover = key(&tu, "u");
            compare(&tu, &[mover]);
            let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[mover])
            else {
                panic!("missing operator in {expression}")
            };
            assert_eq!(undetermined.len(), count, "{expression}");
            let mut expected = BTreeSet::from(["n::(anonymous class)::operator()"]);
            if count == 3 {
                expected.extend([
                    "n::(anonymous class)::operator int (*)(int)",
                    "n::(anonymous class)::__invoke",
                ]);
            }
            for missing in undetermined {
                let e = &tu.entities[missing.entity];
                assert!(expected.remove(e.qualified_name.as_ref()), "{e:?}");
                assert_eq!(e.linkage, Linkage::External);
                assert_eq!(missing.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            }
            assert!(expected.is_empty());
        });
    }
}

/// Check the whole reverse result. Extra implicit conversion operators,
/// invokers or destructors would make an otherwise exact query partial.
fn check_closure_operators(source: &str, linkage: Linkage, count: usize, alias_in_u: bool) {
    parse(source, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let name = DeclName::ident(fe.ast.symbols().get("n").unwrap());
        let ns = fe.ast.lookup_local(fe.ast.tu, name).single().unwrap();
        let ns_key = decl_identity_key(fe.ast, fe.sm, ns, None).unwrap();
        let mut expected = Vec::new();
        for (entity, op) in tu.entities.iter().enumerate() {
            if fe.ast.call_op_lambda(op.decl).is_none() {
                continue;
            }
            assert_eq!(op.linkage, linkage, "{source}: {op:?}");
            assert_eq!(op.emission, Emission::OnUse(OnUse::Inline));
            assert_eq!(op.symbols.as_ref().unwrap_err(), &LinkageUnknown::Identity);
            assert!(op.key.is_none());
            expected.push(identity_row(entity));
        }
        assert_eq!(expected.len(), count, "{source}: {expected:?}");
        for mover in [&*ns_key, key(&tu, "u")] {
            compare(&tu, &[mover]);
            // Clang 19 and 22 mangle the alias lambda in u, with no n
            // component. Renaming n preserves both _ZZ1uvENKUliE_clEi
            // and its module counterpart _ZZW1m1uvENKUliE_clEi.
            if alias_in_u && mover == &*ns_key {
                assert!(matches!(tu.symbols_depending_on(&[mover]),
                    DependencyMatches::Complete(ref deps) if deps.is_empty()));
                continue;
            }
            let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[mover])
            else {
                panic!("missing operator in {source}");
            };
            assert_eq!(rows(&undetermined), expected, "{source}");
        }
    });
}

const TT_CLASS: &str = "template<class X> struct W { using type = X; };
    template<template<class G = decltype([](int x){ return x; })> class TT = W>
    struct B { using type = typename TT<>::type; };";

/// [basic.link], [temp.arg.template], [module.interface]. A non-exported
/// specialization or instantiating function has module linkage. Exporting
/// the class or instantiating a namespace default gives the external control.
#[test]
fn module_linkage_does_not_hide_template_default_operators() {
    let alias = "template<class X> using W = X;
        template<template<class G = decltype([](int x){ return x; })> class TT = W>
        using Al = TT<>;";
    let function = "template<class X> struct W { using type = X; };
        template<template<class G = decltype([](int x){ return x; })> class TT = W>
        int f(int y) { return typename TT<>::type{}(y); }";
    let direct = "template<class G = decltype([](int x){ return x; })>
        struct B { using type = G; };";
    for (export, declaration, call, linkage) in [
        ("", TT_CLASS, "n::B<>::type{}(1)", Linkage::Module),
        ("", alias, "n::Al<>{}(1)", Linkage::Module),
        ("", function, "n::f(1)", Linkage::Module),
        ("export", TT_CLASS, "n::B<>::type{}(1)", Linkage::External),
        ("", direct, "n::B<>::type{}(1)", Linkage::External),
    ] {
        check_closure_operators(
            &format!(
                "export module m;
                {export} namespace n {{ {declaration} }}
                inline int u() {{ return {call}; }}
                export int use() {{ return u(); }}"
            ),
            linkage,
            1,
            false,
        );
    }
}

/// [expr.prim.lambda.closure], [dcl.fct.default]. Only the call operators
/// in the outer body and default argument are used. No conversion is required.
#[test]
fn nested_closures_omit_unused_implicit_members() {
    for (lambda, argument, count) in [
        ("[](int x){return [](int y){return y * 2;}(x);}", "1", 2),
        ("[](int x = [](int y){return y * 2;}(3)){return [](int u){return u;}(x);}", "", 3),
    ] {
        let declaration = TT_CLASS.replace("[](int x){ return x; }", lambda);
        check_closure_operators(
            &format!(
                "namespace n {{ {declaration} }}
                inline int u() {{ return n::B<>::type{{}}({argument}); }}
                int use() {{ return u(); }}"
            ),
            Linkage::External,
            count,
            false,
        );
    }
}

/// [temp.alias], [expr.prim.lambda.closure]. The alias is the written
/// owner and provides no linkage group. There is no default argument.
#[test]
fn unowned_instantiated_alias_operator_is_explicitly_undetermined() {
    for (prefix, export, linkage) in
        [("", "", Linkage::External), ("export module m;", "export", Linkage::Module)]
    {
        check_closure_operators(
            &format!(
                "{prefix}
                namespace n {{ template<class T> using A = decltype([](T x){{ return x; }}); }}
                inline int u() {{ return n::A<int>{{}}(1); }}
                {export} int use() {{ return u(); }}"
            ),
            linkage,
            1,
            true,
        );
    }
}

/// [expr.prim.lambda.closure]. Converting the inner lambda needs both
/// helpers, while the outer lambda still has only its call operator.
#[test]
fn nested_conversion_retains_both_used_helpers() {
    let declaration = TT_CLASS
        .replace("[](int x){ return x; }", "[](int x){ return (+[](int y){return y * 2;})(x); }");
    let src = format!(
        "namespace n {{ {declaration} }}
         inline int u() {{ return n::B<>::type{{}}(1); }}
         int use() {{ return u(); }}"
    );
    parse(&src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let mover = key(&tu, "u");
        compare(&tu, &[mover]);
        let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[mover])
        else {
            panic!("missing converted lambda");
        };
        let outer = "n::B<>::(anonymous class)::operator()";
        let inner = format!("{outer}(int)::(anonymous class)");
        let mut expected = BTreeSet::from([
            outer.to_owned(),
            format!("{inner}::operator()"),
            format!("{inner}::operator int (*)(int)"),
            format!("{inner}::__invoke"),
        ]);
        for missing in undetermined {
            let entry = &tu.entities[missing.entity];
            assert!(expected.remove(entry.qualified_name.as_ref()), "{entry:?}");
            assert_eq!(entry.linkage, Linkage::External);
            assert_eq!(missing.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
        }
        assert!(expected.is_empty(), "{expected:?}");
    });
}

/// [basic.link]. The closure in an anonymous namespace's class
/// specialization has internal visibility even when called from outside.
#[test]
fn anonymous_template_template_default_stays_local() {
    let src = format!(
        "namespace {{ namespace n {{ {TT_CLASS} }} }}
         inline int u() {{ return n::B<>::type{{}}(1); }}
         int use() {{ return u(); }}"
    );
    parse(&src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert!(fe.ast.decls.ids().any(|d| fe.ast.call_op_lambda(d).is_some()));
        assert!(!tu.entities.iter().any(|e| fe.ast.call_op_lambda(e.decl).is_some()));
        let mover = key(&tu, "u");
        compare(&tu, &[mover]);
        assert!(matches!(tu.symbols_depending_on(&[mover]), DependencyMatches::Complete(_)));
    });
}
