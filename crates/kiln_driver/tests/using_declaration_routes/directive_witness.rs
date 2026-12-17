//! Lookups that reached moved declarations through one using-directive
//! ([namespace.udir], [basic.lookup.unqual], [namespace.qual], [temp.dep.res]).

use kiln_ast::DeclId;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    DirectiveLookup, DirectiveWitness, DirectiveWitnessGap, DirectiveWitnessUnknown,
    MovedDeclarations, UsingDirectiveWitnessIndex, UsingDirectiveWitnesses, decl_identity_key,
};

use super::{at, parse, scratch};

const LIBRARY: &str = "
namespace mason {
  struct Item {};
  constexpr int count(Item) { return 1; }
  template<class T> constexpr int size(T) { return 2; }
  struct Kept {};
}
";

/// A namespace member by its unqualified name.
fn member(fe: &FrontEnd<'_, '_>, ns: &str, name: &str) -> DeclId {
    let ast = fe.ast;
    let ident = |s: &str| DeclName::ident(ast.symbols().get(s).unwrap());
    let ns = ast.lookup.lookup_local(ast.tu, ident(ns)).iter().next().unwrap();
    ast.lookup.lookup_local(ast.primary_context(ns), ident(name)).iter().next().unwrap()
}

/// The using-directive whose namespace name is written at `phrase`.
fn directive(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str) -> DeclId {
    at(fe, src, phrase, name, RefRole::UsingDirective).enclosing_directive(fe)
}

trait Enclosing {
    fn enclosing_directive(self, fe: &FrontEnd<'_, '_>) -> DeclId;
}

impl Enclosing for WrittenRefId {
    fn enclosing_directive(self, fe: &FrontEnd<'_, '_>) -> DeclId {
        fe.ast.written_refs.get(self).enclosing.unwrap()
    }
}

fn moved(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    ["Item", "count", "size"].into_iter().map(|name| member(fe, "mason", name)).collect()
}

fn exact(answer: UsingDirectiveWitnesses) -> Vec<DirectiveWitness> {
    let UsingDirectiveWitnesses::Exact(witnesses) = answer else { panic!("{answer:?}") };
    witnesses
}

fn query(fe: &FrontEnd<'_, '_>, moved: &[DeclId], directive: DeclId) -> UsingDirectiveWitnesses {
    UsingDirectiveWitnessIndex::new(fe.ast, fe.sm, MovedDeclarations::Decls(moved)).query(directive)
}

/// The written rows among the witnesses, in order and without repeats.
fn written(witnesses: &[DirectiveWitness]) -> Vec<WrittenRefId> {
    let mut rows = Vec::new();
    for w in witnesses {
        if let DirectiveLookup::Written(id) = w.lookup
            && !rows.contains(&id)
        {
            rows.push(id);
        }
    }
    rows
}

#[test]
fn reports_each_use_through_the_directive_and_no_qualified_or_direct_use() {
    let dir = scratch("directive-witness-uses");
    let path = dir.join("uses.cpp");
    let src = format!(
        "{LIBRARY}
#define MAKE_ITEM Item made
namespace {{
using namespace mason;
Item one;
constexpr int n = count(one);
MAKE_ITEM;
mason::Item qualified;
constexpr int m = mason::count(qualified);
Kept kept;
}}
namespace mason {{ Item again; constexpr int direct = count(again); }}
namespace holder {{ using namespace mason; }}
holder::Item through_holder;
"
    );
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = moved(fe);
            let top = directive(fe, &src, "using namespace mason;\nItem", "mason");
            let witnesses = exact(query(fe, &moved, top));
            let expected = [
                at(fe, &src, "Item one", "Item", RefRole::Type),
                at(fe, &src, "count(one)", "count", RefRole::Expr),
                at(fe, &src, "Item made", "Item", RefRole::Type),
            ];
            assert_eq!(written(&witnesses), expected);
            for w in &witnesses {
                // The route may start with the unnamed namespace's implicit
                // directive.
                assert_eq!(w.path.last(), Some(&top), "{w:?}");
                assert!(w.selected);
                assert_eq!(w.moved, fe.ast.first(fe.ast.strip_shadow(w.found)));
            }
            // A qualified name, a member of the moved namespace itself and an
            // unmoved declaration never reach through the directive.
            let held = directive(fe, &src, "holder { using namespace mason", "mason");
            let witnesses = exact(query(fe, &moved, held));
            let through = at(fe, &src, "holder::Item through_holder", "Item", RefRole::Type);
            assert_eq!(written(&witnesses), [through]);
            assert_eq!(witnesses[0].path, [held]);
            // The keyed form of the moved set gives the same answer.
            let keys: Vec<Box<[u8]>> =
                moved.iter().map(|&d| decl_identity_key(fe.ast, fe.sm, d, None).unwrap()).collect();
            let keyed = UsingDirectiveWitnessIndex::new(
                fe.ast,
                fe.sm,
                MovedDeclarations::Keys { keys: &keys, rename: None },
            )
            .query(top);
            assert_eq!(keyed, query(fe, &moved, top));
            // Nothing moved: no witness.
            assert_eq!(exact(query(fe, &[], top)), []);
        });
    }
}

#[test]
fn distinguishes_directives_that_nominate_the_same_namespace() {
    let dir = scratch("directive-witness-twins");
    let path = dir.join("twins.cpp");
    let src = format!(
        "{LIBRARY}
namespace {{ using namespace mason; }}
namespace {{ using namespace mason; }}
namespace user {{ using namespace mason; Item inner; }}
Item outer;
"
    );
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = moved(fe);
            let first = directive(fe, &src, "mason; }\nnamespace {", "mason");
            let second = directive(fe, &src, "mason; }\nnamespace user", "mason");
            let user = directive(fe, &src, "user { using namespace mason", "mason");
            let inner = at(fe, &src, "Item inner", "Item", RefRole::Type);
            let outer = at(fe, &src, "Item outer", "Item", RefRole::Type);
            for d in [first, second] {
                let witnesses = exact(query(fe, &moved, d));
                assert_eq!(written(&witnesses), [inner, outer], "{d:?}");
                // A route through an unnamed namespace starts with its
                // implicit directive and ends with the written one.
                assert!(witnesses.iter().all(|w| w.path.last() == Some(&d)), "{witnesses:?}");
            }
            let witnesses = exact(query(fe, &moved, user));
            assert_eq!(written(&witnesses), [inner]);
            assert_eq!(witnesses[0].path, [user]);
        });
    }
}

#[test]
fn binds_template_definition_lookups_and_skips_member_access() {
    let dir = scratch("directive-witness-templates");
    let path = dir.join("templates.cpp");
    let bound = format!(
        "{LIBRARY}
namespace {{
using namespace mason;
template<class T> constexpr int fixed(T) {{ Item i; return count(i); }}
template<class T> constexpr int open(T t) {{ return count(t); }}
static_assert(fixed(0) + open(mason::Item{{}}) == 2);
}}
"
    );
    std::fs::write(&path, &bound).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = moved(fe);
            let d = directive(fe, &bound, "using namespace mason;\ntemplate", "mason");
            let witnesses = exact(query(fe, &moved, d));
            let fixed = [
                at(fe, &bound, "Item i", "Item", RefRole::Type),
                at(fe, &bound, "count(i)", "count", RefRole::Expr),
            ];
            assert_eq!(written(&witnesses), fixed);
            // The dependent call's definition-time candidate is bound
            // through the directive; its specialization selects it again.
            let open = at(fe, &bound, "count(t)", "count", RefRole::Expr);
            let count = member(fe, "mason", "count");
            let definition = DirectiveLookup::Definition { entry: open, candidate: count };
            let w = witnesses.iter().find(|w| w.lookup == definition).expect("definition");
            assert!(!w.selected);
            assert_eq!(w.path.last(), Some(&d));
            let (spec, _) = fe.ast.written_refs.specs_of(open).next().unwrap();
            let w = witnesses.iter().find(|w| w.lookup == DirectiveLookup::Spec(spec));
            assert!(w.expect("specialization").selected);
        });
    }
    let unbound = format!(
        "{LIBRARY}
namespace {{
using namespace mason;
template<class T> int member(T t) {{ return t.count(); }}
template<class T> void destroy(T* t) {{ t->~Item(); }}
}}
"
    );
    std::fs::write(&path, &unbound).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = moved(fe);
            let d = directive(fe, &unbound, "using namespace mason;\ntemplate", "mason");
            let witnesses = exact(query(fe, &moved, d));
            // `t.count` is looked up only in the object's class. The type
            // name of `t->~Item` is also looked up in the context, and the
            // definition binds it through the directive.
            let destructor = at(fe, &unbound, "~Item", "Item", RefRole::Type);
            assert_eq!(written(&witnesses), [destructor]);
            assert!(witnesses.iter().all(|w| w.path.last() == Some(&d)), "{witnesses:?}");
            let count = [member(fe, "mason", "count")];
            assert_eq!(exact(query(fe, &count, d)), []);
        });
    }
}

#[test]
fn refuses_a_directive_that_lookups_in_std_can_see() {
    let dir = scratch("directive-witness-std");
    let path = dir.join("std.cpp");
    let src = format!(
        "{LIBRARY}
namespace std {{ using namespace mason; }}
namespace user {{ using namespace mason; }}
"
    );
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = moved(fe);
            // An implicit lookup in `std` has no row and could find a moved
            // declaration through the directive.
            let d = directive(fe, &src, "std { using namespace mason", "mason");
            let gap = DirectiveWitnessGap {
                lookup: None,
                reason: DirectiveWitnessUnknown::ImplicitLookup,
            };
            assert_eq!(query(fe, &moved, d), UsingDirectiveWitnesses::Unknown(vec![gap]));
            assert_eq!(exact(query(fe, &[], d)), []);
            let user = directive(fe, &src, "user { using namespace mason", "mason");
            assert_eq!(exact(query(fe, &moved, user)), []);
        });
    }
}

#[test]
fn refuses_a_unit_without_written_references_and_a_non_directive() {
    let dir = scratch("directive-witness-refusals");
    let path = dir.join("plain.cpp");
    let src = format!("{LIBRARY}\nusing namespace mason;\nItem item;\n");
    std::fs::write(&path, &src).unwrap();
    parse(&path, 22, |fe| {
        let item = member(fe, "mason", "Item");
        let gap = |reason| {
            UsingDirectiveWitnesses::Unknown(vec![DirectiveWitnessGap { lookup: None, reason }])
        };
        assert_eq!(query(fe, &[item], item), gap(DirectiveWitnessUnknown::NotUsingDirective));
    });
}

#[test]
fn ignores_lookups_before_the_directive() {
    let dir = scratch("directive-witness-order");
    let path = dir.join("order.cpp");
    let src = "
namespace mason { struct Item {}; constexpr int operator+(Item) { return 3; } }
template<class T> constexpr int early(T t) { return +t; }
namespace { using namespace mason; }
template<class T> constexpr int late(T t) { return +t; }
static_assert(early(mason::Item{}) + late(mason::Item{}) == 6);
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let ast = fe.ast;
            let mason =
                ast.primary_context(ast.semantic_parent(member(fe, "mason", "Item")).unwrap());
            let plus = DeclName::operator(OverloadedOperator::Plus);
            let moved: Vec<DeclId> = ast.lookup.lookup_local(mason, plus).iter().collect();
            assert!(!moved.is_empty());
            let d = directive(fe, src, "using namespace mason; }", "mason");
            let early = at(fe, src, "+t; }\nnamespace", "+", RefRole::Operator);
            let late = at(fe, src, "+t; }\nstatic_assert", "+", RefRole::Operator);
            let entry = |lookup: Option<DirectiveLookup>| match lookup {
                Some(
                    DirectiveLookup::Written(id) | DirectiveLookup::Definition { entry: id, .. },
                ) => Some(id),
                Some(DirectiveLookup::Spec(spec)) => Some(fe.ast.written_refs.spec(spec).entry),
                _ => None,
            };
            // The late template's operator can find the moved operator
            // through the directive at its definition: a witness or a gap.
            // The early one cannot.
            let rows: Vec<WrittenRefId> = match query(fe, &moved, d) {
                UsingDirectiveWitnesses::Exact(ws) => {
                    ws.iter().filter_map(|w| entry(Some(w.lookup))).collect()
                }
                UsingDirectiveWitnesses::Unknown(gaps) => {
                    gaps.iter().filter_map(|g| entry(g.lookup)).collect()
                }
            };
            assert!(rows.contains(&late), "{rows:?}");
            assert!(!rows.contains(&early), "{rows:?}");
        });
    }
}

#[test]
fn clears_lookups_that_stop_in_a_class() {
    let dir = scratch("directive-witness-class");
    let path = dir.join("class.cpp");
    let src = format!(
        "{LIBRARY}
namespace {{ using namespace mason; }}
template<class B> struct Derived : B {{
  using B::count;
  int twice() {{ return count() * 2; }}
}};
struct Base {{ int count() {{ return 1; }} }};
int use() {{ return Derived<Base>{{}}.twice(); }}
"
    );
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            // `count()` finds the class's using-declaration, and lookup
            // stops there in the template and in its specialization.
            let d = directive(fe, &src, "using namespace mason; }", "mason");
            assert_eq!(exact(query(fe, &moved(fe), d)), []);
        });
    }
}
