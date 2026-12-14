//! Class-scope using-declaration routes for types, qualifiers, bases and calls.

use super::*;

const BASE: &str = "
struct B {
  struct Ty { struct Inner {}; };
  template<class> struct Tp { struct Item {}; };
  static constexpr int sf(int) { return 1; }
  static constexpr int sf(double) { return 2; }
};
template<template<class> class> struct Take {};
";

const USES: &str = "
  int g() {
    Ty local_ty;
    Tp<char> local_template;
    Ty::Inner local_inner;
    return sf(1) + sf(2.0);
  }
};
D::Ty external_ty;
D::Tp<int> external_template;
D::Ty::Inner external_inner;
D::Tp<long>::Item external_item;
Take<D::Tp> template_argument;
struct TypeBase : D::Ty {};
struct TemplateBase : D::Tp<float> {};
";

#[test]
fn class_forwarders_and_direct_twins_have_complete_origins() {
    let dir = scratch("wp5227-class-using-origins");
    let path = dir.join("uses.cpp");
    for compat in [19, 22] {
        for (declarations, expected) in [
            ("using B::Ty; using B::Tp; using B::sf;", &["D"][..]),
            ("using B::sf; using B::Tp; using B::Ty;", &["D"][..]),
            ("", &[][..]),
        ] {
            let src = format!("{BASE}struct D : B {{ {declarations}{USES}");
            std::fs::write(&path, &src).unwrap();
            parse(&path, compat, |fe| {
                for (phrase, name, role) in [
                    ("Ty local_ty", "Ty", RefRole::Type),
                    ("Tp<char>", "Tp", RefRole::Template),
                    ("Ty::Inner local_inner", "Ty", RefRole::Nns),
                    ("return sf(1)", "sf", RefRole::Expr),
                    ("+ sf(2.0)", "sf", RefRole::Expr),
                    ("D::Ty external_ty", "Ty", RefRole::Type),
                    ("D::Tp<int>", "Tp", RefRole::Template),
                    ("D::Ty::Inner", "Ty", RefRole::Nns),
                    ("D::Tp<long>::Item", "Tp", RefRole::Nns),
                    ("Take<D::Tp>", "Tp", RefRole::Template),
                    ("TypeBase : D::Ty", "Ty", RefRole::Base),
                    ("TemplateBase : D::Tp", "Tp", RefRole::Base),
                ] {
                    assert_chain(fe, &src, (phrase, name, role), expected);
                }
            });
        }
    }
}

fn assert_chain(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    (phrase, name, role): (&str, &str, RefRole),
    expected: &[&str],
) {
    let id = at(fe, src, phrase, name, role);
    let result = using_declaration_routes(fe.ast, fe.sm, id, None);
    let UsingDeclarationRoutes::Selected { binding, adl } = result else {
        panic!("{phrase}: {result:?}, row: {:?}", fe.ast.written_refs.get(id));
    };
    assert_eq!(adl, AdlUsingRoutes::NotUsed, "{phrase}");
    assert_eq!(chain(fe, &binding), expected, "{phrase}");
}

#[test]
fn class_forwarder_routes_stop_at_hiding_and_dependent_lookup() {
    let dir = scratch("wp5227-class-using-controls");
    let path = dir.join("uses.cpp");
    let src = format!(
        "{BASE}
struct Via : B {{ using B::Ty; using B::Tp; using B::sf; }};
struct Twice : Via {{ using Via::Ty; }};
struct Hidden : Via {{
  struct Ty {{}};
  static int sf(int) {{ return 3; }}
  Ty hidden;
  int f() {{ return sf(3); }}
}};
struct Local : Via {{
  void local() {{ struct Ty {{}}; Ty block; }}
}};
Hidden::Ty own_type;
Twice::Ty twice;
template<class T> struct Open : Via, T {{
  decltype(sf(4)) maybe_call;
}};
template<class T> struct Pending : T {{
  using typename T::Ty;
  using T::sf;
  Ty deferred_type;
  int f() {{ return sf(5); }}
}};
struct CtorBase {{ constexpr CtorBase(int) {{}} }};
struct CtorForwarder : CtorBase {{ using CtorBase::CtorBase; }};
struct CtorClient : CtorForwarder {{ using CtorForwarder::CtorForwarder; }};
constexpr CtorClient inherited_constructor(9);
"
    );
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (use_, expected) in [
                (("Ty hidden", "Ty", RefRole::Type), &[][..]),
                (("Hidden::Ty own_type", "Ty", RefRole::Type), &[][..]),
                (("sf(3)", "sf", RefRole::Expr), &[][..]),
                (("Twice::Ty twice", "Ty", RefRole::Type), &["Twice", "Via"][..]),
            ] {
                assert_chain(fe, &src, use_, expected);
            }
            for (phrase, name, role) in [
                ("Ty block", "Ty", RefRole::Type),
                ("sf(4)", "sf", RefRole::Expr),
                ("Ty deferred_type", "Ty", RefRole::Type),
                ("sf(5)", "sf", RefRole::Expr),
                ("::CtorForwarder;", "CtorForwarder", RefRole::UsingDecl),
            ] {
                let id = at(fe, &src, phrase, name, role);
                let route = using_declaration_routes(fe.ast, fe.sm, id, None);
                assert!(
                    !matches!(route, UsingDeclarationRoutes::Selected { binding, .. }
                        if !binding.chain.is_empty()),
                    "{phrase}: unexpected class using-declaration route",
                );
            }
        });
    }
}
