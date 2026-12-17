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
    let row = at(fe, src, phrase, name, RefRole::UsingDirective);
    fe.ast.written_refs.get(row).enclosing.unwrap()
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
                assert_eq!(w.key, decl_identity_key(fe.ast, fe.sm, w.moved, None), "{w:?}");
                assert!(w.key.is_some());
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
            assert!(exact(keyed).iter().all(|w| keys.contains(w.key.as_ref().unwrap())));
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
fn refuses_a_declaration_that_is_not_a_directive() {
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

/// Every declaration of `name` in the namespace at `path` from the global one.
fn members(fe: &FrontEnd<'_, '_>, path: &[&str], name: &str) -> Vec<DeclId> {
    let ast = fe.ast;
    let ident = |s: &str| DeclName::ident(ast.symbols().get(s).unwrap());
    let mut ns = ast.tu;
    for step in path {
        ns = ast.primary_context(ast.lookup.lookup_local(ns, ident(step)).iter().next().unwrap());
    }
    ast.lookup.lookup_local(ns, ident(name)).iter().collect()
}

/// The declaration among `decls` whose name is written at `phrase`.
fn declared_at(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, decls: &[DeclId]) -> DeclId {
    let offset = u32::try_from(src.find(phrase).unwrap()).unwrap();
    let mut found = decls.iter().copied().filter(|&d| {
        fe.sm.offset_of(fe.sm.spelling_loc(fe.ast.decls.get(d).loc()))
            == Some((fe.main_file.unwrap(), offset))
    });
    let d = found.next().unwrap_or_else(|| panic!("{phrase:?}"));
    assert!(found.next().is_none(), "{phrase:?}");
    d
}

#[test]
fn reports_unselected_call_candidates_or_a_gap() {
    let dir = scratch("directive-witness-candidates");
    // Ordinary lookup finds the moved `mason::f` through the directive and
    // stops in `user`, which hides the better global `f`; argument-dependent
    // lookup selects `other::f`. Only the selection's routes are recorded,
    // but no scope between the use and `user` can stop the lookup.
    let hidden = dir.join("hidden.cpp");
    let hidden_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
constexpr int f(other::S, int) { return 2; }
namespace user { namespace mason { constexpr int f(char*) { return 3; } }
  namespace inner { using namespace mason; constexpr int g() { return f(other::S{}, 0); } } }
static_assert(user::inner::g() == 1);
";
    std::fs::write(&hidden, hidden_src).unwrap();
    // Lookup stops in `deeper`, before the directive's names appear.
    let stopped = dir.join("stopped.cpp");
    let stopped_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
namespace user { namespace mason { constexpr int f(char*) { return 3; } }
  namespace inner { using namespace mason;
    namespace deeper { constexpr int f(other::S, int) { return 4; }
      constexpr int k() { return f(other::S{}, 0); } } } }
static_assert(user::inner::deeper::k() == 4);
";
    std::fs::write(&stopped, stopped_src).unwrap();
    // Both overloads are found through the directive; one is selected.
    let overloads = dir.join("overloads.cpp");
    let overloads_src = "
namespace mason { constexpr int h(long) { return 1; } constexpr int h(int) { return 2; } }
struct V { int x; constexpr V operator+(V o) const { return {x + o.x}; } };
namespace mason { constexpr V operator+(V a, int) { return a; } }
using namespace mason;
static_assert(h(0) == 2);
constexpr V w = V{1} + V{2};
static_assert(w.x == 3);
";
    std::fs::write(&overloads, overloads_src).unwrap();
    for compat in [19, 22] {
        parse(&hidden, compat, |fe| {
            let moved = members(fe, &["user", "mason"], "f");
            assert_eq!(moved.len(), 1);
            let d = directive(fe, hidden_src, "inner { using namespace mason", "mason");
            let call = at(fe, hidden_src, "f(other::S{}, 0)", "f", RefRole::Expr);
            let witnesses = exact(query(fe, &moved, d));
            assert_eq!(witnesses.len(), 1, "{witnesses:?}");
            let w = &witnesses[0];
            assert_eq!(w.lookup, DirectiveLookup::Written(call));
            assert_eq!((w.found, w.moved, w.selected), (moved[0], moved[0], false));
            assert_eq!(w.path, [d]);
            assert_eq!(exact(query(fe, &[], d)), []);
        });
        parse(&stopped, compat, |fe| {
            let moved = members(fe, &["user", "mason"], "f");
            let d = directive(fe, stopped_src, "inner { using namespace mason", "mason");
            assert_eq!(exact(query(fe, &moved, d)), []);
        });
        parse(&overloads, compat, |fe| {
            let d = directive(fe, overloads_src, "using namespace mason;\nstatic", "mason");
            let call = at(fe, overloads_src, "h(0)", "h", RefRole::Expr);
            let h = members(fe, &["mason"], "h");
            let long = declared_at(fe, overloads_src, "h(long)", &h);
            let int = declared_at(fe, overloads_src, "h(int)", &h);
            let witnesses = exact(query(fe, &[long], d));
            assert_eq!(witnesses.len(), 1, "{witnesses:?}");
            let w = &witnesses[0];
            assert_eq!(w.lookup, DirectiveLookup::Written(call));
            assert_eq!((w.found, w.moved, w.selected), (long, long, false));
            assert_eq!(w.path, [d]);
            assert_eq!(w.key, decl_identity_key(fe.ast, fe.sm, long, None));
            let witnesses = exact(query(fe, &[int], d));
            assert_eq!(witnesses.len(), 1, "{witnesses:?}");
            assert_eq!((witnesses[0].moved, witnesses[0].selected), (int, true));
            let both = exact(query(fe, &[long, int], d));
            assert_eq!(both.len(), 2, "{both:?}");
            // The member `operator+` is selected, and the non-member lookup
            // of the operator ignores members and finds the moved one
            // through the directive.
            let plus = fe.ast.lookup.lookup_local(
                fe.ast.primary_context(fe.ast.semantic_parent(long).unwrap()),
                DeclName::operator(OverloadedOperator::Plus),
            );
            let plus: Vec<DeclId> = plus.iter().collect();
            assert_eq!(plus.len(), 1);
            let op = at(fe, overloads_src, "} + V", "+", RefRole::Operator);
            let witnesses = exact(query(fe, &plus, d));
            assert_eq!(witnesses.len(), 1, "{witnesses:?}");
            let w = &witnesses[0];
            assert_eq!(w.lookup, DirectiveLookup::Written(op));
            assert_eq!((w.found, w.moved, w.selected), (plus[0], plus[0], false));
        });
    }
}

#[test]
fn reports_unselected_candidates_through_an_unnamed_namespace() {
    let dir = scratch("directive-witness-candidates-unnamed");
    // The hidden-overload case through the directive of an unnamed namespace,
    // from outside it: the recorded candidates show that ordinary lookup
    // reached `mason::f`.
    let unnamed = dir.join("unnamed.cpp");
    let unnamed_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
namespace mason { constexpr int f(char*) { return 3; } }
namespace { using namespace mason; }
static_assert(f(other::S{}, 0) == 1);
";
    std::fs::write(&unnamed, unnamed_src).unwrap();
    for compat in [19, 22] {
        parse(&unnamed, compat, |fe| {
            let moved = members(fe, &["mason"], "f");
            let d = directive(fe, unnamed_src, "using namespace mason", "mason");
            let call = at(fe, unnamed_src, "f(other::S{}, 0)", "f", RefRole::Expr);
            let witnesses = exact(query(fe, &moved, d));
            let [w] = &witnesses[..] else { panic!("{witnesses:?}") };
            assert_eq!(
                (w.lookup, w.found, w.moved),
                (DirectiveLookup::Written(call), moved[0], moved[0])
            );
            // The route starts with the unnamed namespace's implicit directive.
            assert!(!w.selected && w.path.len() == 2 && w.path.last() == Some(&d), "{w:?}");
        });
    }
}

#[test]
fn enumerators_and_anonymous_union_members_denote_their_moved_scope() {
    let dir = scratch("directive-witness-enclosing");
    let path = dir.join("enclosing.cpp");
    let src = "
namespace mason { enum Color { Red, Green }; enum class Sc { A }; static union { int u; }; }
using namespace mason;
int r = Red;
Sc s = Sc::A;
int v = u;
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let ast = fe.ast;
            let d = directive(fe, src, "using namespace mason", "mason");
            let color = member(fe, "mason", "Color");
            let sc = member(fe, "mason", "Sc");
            let red = at(fe, src, "Red;", "Red", RefRole::Expr);
            let witnesses = exact(query(fe, &[color, sc], d));
            // An enumerator of an unscoped enumeration moves with it.
            let w = witnesses.iter().find(|w| w.lookup == DirectiveLookup::Written(red));
            let w = w.unwrap_or_else(|| panic!("{witnesses:?}"));
            assert_eq!((w.found, w.moved), (member(fe, "mason", "Red"), color));
            assert!(w.selected);
            assert_eq!(w.key, decl_identity_key(ast, fe.sm, color, None));
            let sc_row = at(fe, src, "Sc s", "Sc", RefRole::Type);
            assert!(witnesses.iter().any(|w| w.lookup == DirectiveLookup::Written(sc_row)));
            // A member of an anonymous union moves with the union.
            let u = member(fe, "mason", "u");
            let field = ast.indirect_field_leaf(u).unwrap();
            let union = ast.first(ast.semantic_parent(field).unwrap());
            assert!(ast.is_anonymous_record(union));
            let use_u = at(fe, src, "= u;", "u", RefRole::Expr);
            let witnesses = exact(query(fe, &[union], d));
            let w = witnesses.iter().find(|w| w.lookup == DirectiveLookup::Written(use_u));
            let w = w.unwrap_or_else(|| panic!("{witnesses:?}"));
            assert_eq!(w.moved, union);
            assert!([u, field].contains(&w.found), "{w:?}");
            // The keyed form agrees when the union has a key.
            if let Some(key) = decl_identity_key(ast, fe.sm, union, None) {
                let keys = [key];
                let keyed = UsingDirectiveWitnessIndex::new(
                    ast,
                    fe.sm,
                    MovedDeclarations::Keys { keys: &keys, rename: None },
                )
                .query(d);
                assert_eq!(keyed, query(fe, &[union], d));
            }
            assert!(witnesses.iter().all(|w| w.moved == union));
        });
    }
}

/// Every row of `role` whose name is written at `phrase`, in id order.
fn rows_at(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    phrase: &str,
    name: &str,
    role: RefRole,
) -> Vec<WrittenRefId> {
    let offset = src.find(phrase).unwrap() + phrase.find(name).unwrap();
    let rows: Vec<WrittenRefId> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, row)| {
            row.role == role
                && fe.sm.offset_of(fe.sm.spelling_loc(row.range.lo))
                    == Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()))
        })
        .map(|(id, _)| id)
        .collect();
    assert!(!rows.is_empty(), "{phrase:?} {name:?} {role:?}");
    rows
}

/// The declarations of the operator in the namespace at `path`.
fn operators(fe: &FrontEnd<'_, '_>, path: &[&str], op: OverloadedOperator) -> Vec<DeclId> {
    let ast = fe.ast;
    let ident = |s: &str| DeclName::ident(ast.symbols().get(s).unwrap());
    let mut ns = ast.tu;
    for step in path {
        ns = ast.primary_context(ast.lookup.lookup_local(ns, ident(step)).iter().next().unwrap());
    }
    ast.lookup.lookup_local(ns, DeclName::operator(op)).iter().collect()
}

/// The unselected witnesses of written row `id`.
fn unselected(witnesses: &[DirectiveWitness], id: WrittenRefId) -> Vec<(DeclId, DeclId)> {
    let mut found: Vec<(DeclId, DeclId)> = witnesses
        .iter()
        .filter(|w| w.lookup == DirectiveLookup::Written(id) && !w.selected)
        .map(|w| (w.found, w.moved))
        .collect();
    found.dedup();
    found
}

#[test]
fn records_operator_candidates_that_overload_resolution_rejects() {
    let dir = scratch("directive-candidates-operators");
    // Ordinary lookup of `operator+` from the global scope finds the global
    // operator and, through the unnamed namespace's directive, the moved
    // one; the global one is the better match.
    let path = dir.join("rejected.cpp");
    let src = "
struct V { int x; };
namespace mason { constexpr int operator+(V, long) { return 1; } }
constexpr int operator+(V, int) { return 2; }
namespace { using namespace mason; }
static_assert(V{1} + 0 == 2);
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let moved = operators(fe, &["mason"], OverloadedOperator::Plus);
            assert_eq!(moved.len(), 1);
            let d = directive(fe, src, "using namespace mason", "mason");
            let op = at(fe, src, "} + 0", "+", RefRole::Operator);
            let witnesses = exact(query(fe, &moved, d));
            assert_eq!(written(&witnesses), [op]);
            assert_eq!(unselected(&witnesses, op), [(moved[0], moved[0])]);
            assert!(witnesses.iter().all(|w| w.path.last() == Some(&d)), "{witnesses:?}");
            assert_eq!(exact(query(fe, &[], d)), []);
        });
    }
}

#[test]
fn clears_operators_and_calls_whose_lookup_stops_before_the_directive() {
    let dir = scratch("directive-candidates-cleared");
    // In `user`, ordinary lookup of `operator-` and of `f` stops at the
    // closer declarations and never reaches the directive's names: the
    // selections come from argument-dependent lookup and the class.
    let path = dir.join("cleared.cpp");
    let src = "
namespace mason { struct Item {}; constexpr int operator-(Item) { return 1; }
  constexpr int f(char*) { return 3; } }
namespace other { struct T {}; constexpr int operator-(T) { return 2; }
  struct M { constexpr int operator-() const { return 5; } };
  constexpr int f(T, double) { return 1; } }
namespace { using namespace mason; }
namespace user { struct Z {}; constexpr int operator-(Z) { return 4; }
  constexpr int f(Z) { return 6; }
  static_assert(-other::T{} == 2);
  static_assert(-other::M{} == 5);
  static_assert(f(other::T{}, 0) == 1); }
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, "using namespace mason", "mason");
            let mut moved = operators(fe, &["mason"], OverloadedOperator::Minus);
            moved.extend(members(fe, &["mason"], "f"));
            assert_eq!(moved.len(), 2);
            assert_eq!(query(fe, &moved, d), UsingDirectiveWitnesses::Exact(vec![]));
        });
    }
}

#[test]
fn binds_template_calls_whether_or_not_instantiated() {
    let dir = scratch("directive-candidates-templates");
    // The dependent calls bind `mason::count` at the definition; the
    // non-dependent call and operator are resolved there, with their
    // candidates, whether or not the template is ever instantiated. A
    // declaration after the definition is not a definition-context
    // candidate ([temp.dep.candidate]).
    let path = dir.join("templates.cpp");
    let src = "
struct V { int x; };
namespace mason { struct Item {}; constexpr int count(Item) { return 1; }
  constexpr int h(long) { return 1; } constexpr int operator+(V, long) { return 1; } }
namespace other { struct S {}; constexpr int count(S, int) { return 2; }
  constexpr int operator+(S, int) { return 0; } }
constexpr int h(int) { return 2; }
constexpr int operator+(V, int) { return 2; }
namespace { using namespace mason;
template<class T> constexpr int used(T t) { return count(t, 0) + h(0) + (V{1} + 0) + (t + 0); }
template<class T> constexpr int unused(T t) { return count(t, 0) + h(0) + (V{1} + 0) + (t + 0); }
}
namespace mason { constexpr int count(other::S, long) { return 9; } }
static_assert(used(other::S{}) == 6);
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, "using namespace mason", "mason");
            let count = members(fe, &["mason"], "count");
            assert_eq!(count.len(), 2);
            let early = declared_at(fe, src, "count(Item)", &count);
            let late = declared_at(fe, src, "count(other::S, long)", &count);
            let h = members(fe, &["mason"], "h");
            let plus = operators(fe, &["mason"], OverloadedOperator::Plus);
            let moved = [early, late, h[0], plus[0]];
            let witnesses = exact(query(fe, &moved, d));
            for name in ["used", "unused"] {
                let phrase = format!("{name}(T t) {{ return count(t, 0)");
                let call = at(fe, src, &phrase, "count", RefRole::Expr);
                let definition = DirectiveLookup::Definition { entry: call, candidate: early };
                let w = witnesses.iter().find(|w| w.lookup == definition);
                assert!(w.is_some_and(|w| !w.selected && w.path.last() == Some(&d)), "{name}");
                assert!(!witnesses.iter().any(|w| w.moved == late), "{name}: {witnesses:?}");
                let phrase = format!("{name}(T t) {{ return count(t, 0) + h(0)");
                let hc = at(fe, src, &phrase, "h", RefRole::Expr);
                assert_eq!(unselected(&witnesses, hc), [(h[0], h[0])], "{name}");
                let phrase = format!("{name}(T t) {{ return count(t, 0) + h(0) + (V{{1}} + 0)");
                let op = at(fe, src, &format!("{phrase} + (t"), "+ 0)", RefRole::Operator);
                assert_eq!(unselected(&witnesses, op), [(plus[0], plus[0])], "{name}");
                // The dependent operator binds its definition-time candidate.
                let dep =
                    at(fe, src, &format!("{phrase} + (t + 0); }}"), "+ 0);", RefRole::Operator);
                let definition = DirectiveLookup::Definition { entry: dep, candidate: plus[0] };
                let w = witnesses.iter().find(|w| w.lookup == definition);
                assert!(w.is_some_and(|w| !w.selected && w.path.last() == Some(&d)), "{name}");
            }
            // The specialization selects `other::count` by argument-dependent
            // lookup and adds no ordinary candidate.
            assert!(
                witnesses
                    .iter()
                    .all(|w| !matches!(w.lookup, DirectiveLookup::Spec(_)) || w.selected),
                "{witnesses:?}"
            );
        });
    }

    // A unit whose only template is never instantiated: no specialization
    // can supply a row, and the answer is still exact.
    let alone = dir.join("alone.cpp");
    let alone_src = "
struct V { int x; };
namespace mason { struct Item {}; constexpr int count(Item) { return 1; }
  constexpr int h(long) { return 1; } constexpr int operator+(V, long) { return 1; } }
constexpr int h(int) { return 2; }
constexpr int operator+(V, int) { return 2; }
namespace { using namespace mason;
template<class T> constexpr int unused(T t) { return count(t, 0) + h(0) + (V{1} + 0) + (t + 0); }
}
";
    std::fs::write(&alone, alone_src).unwrap();
    for compat in [19, 22] {
        parse(&alone, compat, |fe| {
            assert_eq!(fe.ast.written_refs.specs().count(), 0);
            let d = directive(fe, alone_src, "using namespace mason", "mason");
            let count = members(fe, &["mason"], "count")[0];
            let h = members(fe, &["mason"], "h")[0];
            let plus = operators(fe, &["mason"], OverloadedOperator::Plus)[0];
            let witnesses = exact(query(fe, &[count, h, plus], d));
            let phrase = "unused(T t) { return count(t, 0) + h(0) + (V{1} + 0)";
            let call = at(fe, alone_src, phrase, "count", RefRole::Expr);
            let hc = at(fe, alone_src, phrase, "h", RefRole::Expr);
            let op = at(fe, alone_src, &format!("{phrase} + (t"), "+ 0)", RefRole::Operator);
            let dep =
                at(fe, alone_src, &format!("{phrase} + (t + 0); }}"), "+ 0);", RefRole::Operator);
            // The non-dependent call and operator: unselected candidates.
            assert_eq!(unselected(&witnesses, hc), [(h, h)]);
            assert_eq!(unselected(&witnesses, op), [(plus, plus)]);
            // The dependent call and operator: their definition-time rows.
            for (entry, candidate) in [(call, count), (dep, plus)] {
                let lookup = DirectiveLookup::Definition { entry, candidate };
                let w = witnesses.iter().find(|w| w.lookup == lookup);
                assert!(
                    w.is_some_and(|w| !w.selected && w.path.last() == Some(&d)),
                    "{witnesses:?}"
                );
            }
            assert_eq!(written(&witnesses), [hc, op], "{witnesses:?}");
            assert!(witnesses.iter().all(|w| !w.selected), "{witnesses:?}");
        });
    }
}

#[test]
fn records_candidates_in_late_headers_rewritten_comparisons_and_delayed_parses() {
    let dir = scratch("directive-candidates-contexts");
    std::fs::write(dir.join("late.h"), "constexpr int late = (V{1} + 0) + h(0);\n").unwrap();
    let path = dir.join("contexts.cpp");
    let src = "
struct V { int x; };
namespace lib { constexpr bool operator==(V, long) { return false; } }
namespace mason { constexpr int h(long) { return 1; } constexpr int operator+(V, long) { return 1; }
  using lib::operator==; }
constexpr int h(int) { return 2; }
constexpr int operator+(V, int) { return 2; }
constexpr bool operator==(V a, int b) { return a.x == b; }
namespace { using namespace mason; }
#include \"late.h\"
static_assert(V{1} != 2);
static_assert(2 == V{2});
constexpr int g(int a = h(0)) { return a; }
struct D {
  int m = h(0);
  void n() noexcept(h(0) == 2);
  int k(int a = h(0)) { return a; }
};
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, "using namespace mason", "mason");
            let h = members(fe, &["mason"], "h");
            let plus = operators(fe, &["mason"], OverloadedOperator::Plus);
            let eq = operators(fe, &["lib"], OverloadedOperator::EqualEqual);
            let shadow = operators(fe, &["mason"], OverloadedOperator::EqualEqual);
            assert_eq!((h.len(), plus.len(), eq.len(), shadow.len()), (1, 1, 1, 1));
            let witnesses = exact(query(fe, &[h[0], plus[0], eq[0]], d));
            let unsel: Vec<_> = witnesses.iter().filter(|w| !w.selected).collect();
            assert_eq!(unsel.len(), witnesses.len(), "{witnesses:?}");
            // The header after the directive: one `operator+` and one `h`.
            let late = |w: &&DirectiveWitness| match w.lookup {
                DirectiveLookup::Written(id) => {
                    let lo = fe.sm.spelling_loc(fe.ast.written_refs.get(id).range.lo);
                    fe.sm.offset_of(lo).is_some_and(|(f, _)| Some(f) != fe.main_file)
                }
                _ => false,
            };
            let in_header: Vec<DeclId> =
                unsel.iter().filter(|&&w| late(&w)).map(|w| w.moved).collect();
            assert_eq!(in_header.len(), 2, "{unsel:?}");
            assert!(in_header.contains(&h[0]) && in_header.contains(&plus[0]));
            // The rewritten `!=` and the reversed `==` find `lib::operator==`
            // through the using-declaration in the nominated namespace.
            for phrase in ["} != 2", "2 == V"] {
                let op = if phrase.contains("!=") { "!=" } else { "==" };
                let rows = rows_at(fe, src, phrase, op, RefRole::Operator);
                let hits: Vec<_> = unsel
                    .iter()
                    .filter(
                        |w| matches!(w.lookup, DirectiveLookup::Written(id) if rows.contains(&id)),
                    )
                    .collect();
                assert!(!hits.is_empty(), "{phrase}: {unsel:?}");
                assert!(hits.iter().all(|w| (w.found, w.moved) == (shadow[0], eq[0])), "{hits:?}");
            }
            // A default argument, a default member initializer and a
            // noexcept specification, parsed before and after the class.
            for phrase in
                ["a = h(0)) { return a; }\nstruct", "m = h(0)", "noexcept(h(0)", "k(int a = h(0)"]
            {
                let call = at(fe, src, phrase, "h", RefRole::Expr);
                assert_eq!(unselected(&witnesses, call), [(h[0], h[0])], "{phrase}");
            }
        });
    }
}

#[test]
fn records_nothing_without_written_refs() {
    let dir = scratch("directive-candidates-off");
    let path = dir.join("off.cpp");
    let src = "
struct V { int x; };
namespace mason { constexpr int h(long) { return 1; } constexpr int operator+(V, long) { return 1; } }
constexpr int h(int) { return 2; }
constexpr int operator+(V, int) { return 2; }
namespace { using namespace mason; }
static_assert((V{1} + 0) + h(0) == 4);
";
    std::fs::write(&path, src).unwrap();
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), path.display().to_string()];
    let report = kiln_driver::front_end::run_front_end(
        "kiln++",
        &args,
        kiln_driver::front_end::FrontEndOptions::default(),
        |fe| {
            let refs = &fe.ast.written_refs;
            assert_eq!(refs.iter().count(), 0);
            assert_eq!(refs.provenance_mem(), (0, 0));
        },
    )
    .unwrap();
    assert_eq!(report.errors, 0);
}

#[test]
fn keeps_the_gap_for_defaulted_comparisons() {
    let dir = scratch("directive-candidates-defaulted");
    // The member comparison `w == w` of the defaulted `operator==` looks up
    // `operator==` from the class and reaches the moved one through the
    // unnamed namespace's directive; argument-dependent lookup selects
    // `other::operator==`. Its lookup is captured at the declaration and
    // records no candidates.
    let path = dir.join("defaulted.cpp");
    let src = "
struct V { int x; };
namespace mason { constexpr bool operator==(V, long) { return false; } }
namespace other { struct W {}; constexpr bool operator==(W, W) { return true; } }
namespace { using namespace mason; }
struct P { other::W w; constexpr bool operator==(const P&) const = default; };
static_assert(P{} == P{});
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, "using namespace mason", "mason");
            let moved = operators(fe, &["mason"], OverloadedOperator::EqualEqual);
            let answer = query(fe, &moved, d);
            let UsingDirectiveWitnesses::Unknown(gaps) = &answer else { panic!("{answer:?}") };
            assert!(!gaps.is_empty());
            assert!(
                gaps.iter().all(|g| g.reason == DirectiveWitnessUnknown::UnrecordedCandidates
                    && matches!(g.lookup, Some(DirectiveLookup::TokenLess(_)))),
                "{gaps:?}"
            );
        });
    }
}

#[test]
fn orders_candidates_within_a_macro_expansion() {
    let dir = scratch("directive-witness-macro-order");
    // The hidden-overload case of `reports_unselected_call_candidates_or_a_gap`
    // in one macro expansion, and with the declaration and the call in two
    // expansions: tokens of one expansion are ordered by their place in it.
    let one_expansion = dir.join("one_expansion.cpp");
    let one_expansion_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
constexpr int f(other::S, int) { return 2; }
#define ALL namespace user { namespace mason { constexpr int f(char*) { return 3; } } \\
  namespace inner { using namespace mason; constexpr int g() { return f(other::S{}, 0); } } }
ALL
static_assert(user::inner::g() == 1);
";
    std::fs::write(&one_expansion, one_expansion_src).unwrap();
    let two_expansions = dir.join("two_expansions.cpp");
    let two_expansions_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
constexpr int f(other::S, int) { return 2; }
#define DECL namespace user { namespace mason { constexpr int f(char*) { return 3; } } }
#define CALL namespace user { namespace inner { using namespace mason; \\
  constexpr int g() { return f(other::S{}, 0); } } }
DECL
CALL
static_assert(user::inner::g() == 1);
";
    std::fs::write(&two_expansions, two_expansions_src).unwrap();
    // In one expansion, a declaration after the call is not a candidate:
    // ordinary lookup finds the global `f`.
    let late = dir.join("late.cpp");
    let late_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
constexpr int f(other::S, int) { return 2; }
#define LATE namespace user { namespace mason {} \\
  namespace inner { using namespace mason; constexpr int g() { return f(other::S{}, 0); } } \\
  namespace mason { constexpr int f(char*) { return 3; } } }
LATE
static_assert(user::inner::g() == 2);
";
    std::fs::write(&late, late_src).unwrap();
    for compat in [19, 22] {
        for (path, src) in
            [(&one_expansion, one_expansion_src), (&two_expansions, two_expansions_src)]
        {
            parse(path, compat, |fe| {
                let moved = members(fe, &["user", "mason"], "f");
                assert_eq!(moved.len(), 1);
                let d = directive(fe, src, "using namespace mason", "mason");
                let call = at(fe, src, "f(other::S{}, 0)", "f", RefRole::Expr);
                let witnesses = exact(query(fe, &moved, d));
                assert_eq!(witnesses.len(), 1, "{} {witnesses:?}", path.display());
                let w = &witnesses[0];
                assert_eq!(w.lookup, DirectiveLookup::Written(call));
                assert_eq!((w.found, w.moved, w.selected), (moved[0], moved[0], false));
                assert_eq!(w.path, [d]);
            });
        }
        parse(&late, compat, |fe| {
            let moved = members(fe, &["user", "mason"], "f");
            assert_eq!(moved.len(), 1);
            let d = directive(fe, late_src, "using namespace mason", "mason");
            assert_eq!(exact(query(fe, &moved, d)), []);
        });
    }
}

#[test]
fn records_range_for_and_co_await_operator_candidates() {
    let dir = scratch("directive-candidates-token-less");
    // The `!=`, `++` and `*` of a range-based `for` and the `co_await` of an
    // await expression have no written token. Their non-member lookups reach
    // the moved operators through the unnamed namespace's directive, and
    // argument-dependent lookup or the iterator's members win.
    let path = dir.join("token_less.cpp");
    let src = "
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } void *address() const noexcept { return nullptr; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
namespace other {
struct It { int *p; int &operator*() const { return *p; } It &operator++() { ++p; return *this; } };
bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int v[2]; It begin() { return {v}; } It end() { return {v + 2}; } };
struct Aw {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};
struct Op {};
Aw operator co_await(Op) { return {}; }
}
namespace mason { struct Item {}; bool operator!=(Item, long); Item &operator++(Item &);
  int operator*(Item); other::Aw operator co_await(Item); }
struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
namespace { using namespace mason; }
int sum(other::R r) { int s = 0; for (int x : r) s += x; return s; }
task co() { co_await other::Op{}; }
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, "using namespace mason", "mason");
            let ops = [
                OverloadedOperator::ExclaimEqual,
                OverloadedOperator::PlusPlus,
                OverloadedOperator::Star,
                OverloadedOperator::Coawait,
            ];
            let moved: Vec<DeclId> =
                ops.iter().map(|&op| operators(fe, &["mason"], op)[0]).collect();
            let witnesses = exact(query(fe, &moved, d));
            // The range-for operators have token-less rows; the `co_await`
            // keyword is also written.
            let token_less =
                |w: &&DirectiveWitness| matches!(w.lookup, DirectiveLookup::TokenLess(_));
            let written = |w: &&DirectiveWitness| matches!(w.lookup, DirectiveLookup::Written(_));
            for (i, &m) in moved.iter().enumerate() {
                let of: Vec<&DirectiveWitness> =
                    witnesses.iter().filter(|w| w.moved == m).collect();
                assert!(of.iter().any(token_less), "{m:?} {witnesses:?}");
                assert_eq!(of.iter().any(written), i == 3, "{m:?} {witnesses:?}");
                assert!(of.iter().all(|w| w.path.last() == Some(&d)), "{of:?}");
            }
            assert!(witnesses.iter().all(|w| !w.selected), "{witnesses:?}");
        });
    }
}

/// Parses `src` at both compatibility levels and checks that the call
/// `h(0)` written at `call` reports the moved `mason::h(long)` found through
/// the directive written at `directive` as its one unselected candidate.
fn pins_unselected_h(dir: &std::path::Path, file: &str, src: &str, directive_at: &str, call: &str) {
    let path = dir.join(file);
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, src, directive_at, "mason");
            let h = members(fe, &["mason"], "h");
            assert_eq!(h.len(), 1);
            let row = at(fe, src, call, "h", RefRole::Expr);
            let witnesses = exact(query(fe, &h, d));
            assert_eq!(unselected(&witnesses, row), [(h[0], h[0])], "{file} {witnesses:?}");
            assert!(witnesses.iter().all(|w| !w.selected && w.moved == h[0]), "{file}");
            assert!(witnesses.iter().all(|w| w.path.contains(&d)), "{file}");
        });
    }
}

const H_PRELUDE: &str = "
struct V { int x; };
namespace mason { constexpr int h(long) { return 1; } constexpr V operator+(V a, long) { return a; } }
constexpr int h(int) { return 2; }
constexpr V operator+(V a, int) { return a; }
";

#[test]
fn records_calls_in_generic_lambdas_and_templates_with_block_directives() {
    let dir = scratch("directive-candidates-lambdas");
    let top = "namespace { using namespace mason; }";
    let at_top = "using namespace mason; }";
    let cases: [(&str, String, &str, &str); 11] = [
        // A generic lambda in a function.
        ("generic.cpp", format!("{H_PRELUDE}{top}
int f() {{ auto l = [](auto) {{ return h(0); }}; return l(0); }}
"), at_top, "h(0)"),
        // A function template whose directive is at block scope.
        ("block.cpp", format!("{H_PRELUDE}
template<class T> int t(T) {{ using namespace mason; return h(0); }}
int u = t(0);
"), "using namespace mason; return", "h(0)"),
        // The same, never instantiated.
        ("block_unused.cpp", format!("{H_PRELUDE}
template<class T> int t(T) {{ using namespace mason; return h(0); }}
"), "using namespace mason; return", "h(0)"),
        // A lambda in a function template.
        ("lambda_in_template.cpp", format!("{H_PRELUDE}{top}
template<class T> int t(T) {{ auto l = [] {{ return h(0); }}; return l(); }}
int u = t(0);
"), at_top, "h(0)"),
        // A generic lambda in a member function of a class.
        ("member.cpp", format!("{H_PRELUDE}{top}
struct S {{ int m() {{ auto l = [](auto) {{ return h(0); }}; return l(0); }} }};
"), at_top, "h(0)"),
        // A generic lambda in a generic lambda.
        ("nested.cpp", format!("{H_PRELUDE}{top}
int f() {{ auto l = [](auto) {{ auto k = [](auto) {{ return h(0); }}; return k(0); }}; return l(0); }}
"), at_top, "h(0)"),
        // A requires-clause.
        ("requires.cpp", format!("{H_PRELUDE}{top}
template<class T> requires (h(0) == 2) int r(T) {{ return 0; }}
int u = r(0);
"), at_top, "h(0)"),
        // A lambda and a generic lambda in default member initializers.
        ("dmi.cpp", format!("{H_PRELUDE}{top}
struct M {{ int v = [] {{ return h(0); }}(); }};
"), at_top, "h(0)"),
        ("dmi_generic.cpp", format!("{H_PRELUDE}{top}
struct M {{ int v = [](auto) {{ return h(0); }}(0); }};
"), at_top, "h(0)"),
        // Controls: a plain lambda in a function, a function template with a
        // namespace-scope directive.
        ("plain_lambda.cpp", format!("{H_PRELUDE}{top}
int f() {{ auto l = [] {{ return h(0); }}; return l(); }}
"), at_top, "h(0)"),
        ("template.cpp", format!("{H_PRELUDE}{top}
template<class T> int t(T) {{ return h(0); }}
int u = t(0);
"), at_top, "h(0)"),
    ];
    for (file, src, directive_at, call) in &cases {
        pins_unselected_h(&dir, file, src, directive_at, call);
    }
}

#[test]
fn keeps_template_call_candidates_only_for_non_dependent_calls() {
    let dir = scratch("directive-candidates-dependent");
    // A dependent call under a block-scope directive keeps no set: its
    // definition-time lookup is its row.
    let src = format!(
        "{H_PRELUDE}
template<class T> int t(T x) {{ using namespace mason; return h(x) + h(0); }}
int u = t(0);
"
    );
    let path = dir.join("dependent.cpp");
    std::fs::write(&path, &src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let d = directive(fe, &src, "using namespace mason; return", "mason");
            let h = members(fe, &["mason"], "h");
            let dep = at(fe, &src, "h(x)", "h", RefRole::Expr);
            let call = at(fe, &src, "h(0)", "h", RefRole::Expr);
            assert_eq!(fe.ast.written_refs.udir_candidates(dep), None);
            assert!(fe.ast.written_refs.udir_candidates(call).is_some());
            let witnesses = exact(query(fe, &h, d));
            let definition = DirectiveLookup::Definition { entry: dep, candidate: h[0] };
            assert!(witnesses.iter().any(|w| w.lookup == definition), "{witnesses:?}");
            assert_eq!(unselected(&witnesses, call), [(h[0], h[0])]);
        });
    }
    // Controls: the operator in place of the call, in a generic lambda and in
    // a template with a block-scope directive.
    let top = "namespace { using namespace mason; }";
    let at_top = "using namespace mason; }";
    for (file, src, directive_at) in [
        (
            "generic_op.cpp",
            format!(
                "{H_PRELUDE}{top}
int f() {{ auto l = [](auto) {{ return V{{1}} + 0; }}; return l(0).x; }}
"
            ),
            at_top,
        ),
        (
            "block_op.cpp",
            format!(
                "{H_PRELUDE}
template<class T> int t(T) {{ using namespace mason; return (V{{1}} + 0).x; }}
int u = t(0);
"
            ),
            "using namespace mason; return",
        ),
    ] {
        let path = dir.join(file);
        std::fs::write(&path, &src).unwrap();
        for compat in [19, 22] {
            parse(&path, compat, |fe| {
                let d = directive(fe, &src, directive_at, "mason");
                let plus = operators(fe, &["mason"], OverloadedOperator::Plus);
                let op = at(fe, &src, "} + 0", "+", RefRole::Operator);
                let witnesses = exact(query(fe, &plus, d));
                assert_eq!(unselected(&witnesses, op), [(plus[0], plus[0])], "{file}");
            });
        }
    }
}
