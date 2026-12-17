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

fn unrecorded_candidates(lookup: WrittenRefId) -> DirectiveWitnessGap {
    DirectiveWitnessGap {
        lookup: Some(DirectiveLookup::Written(lookup)),
        reason: DirectiveWitnessUnknown::UnrecordedCandidates,
    }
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
    // The same through a directive of an unnamed namespace: kiln cannot
    // prove that ordinary lookup reached `mason::f`.
    let unnamed = dir.join("unnamed.cpp");
    let unnamed_src = "
namespace other { struct S {}; constexpr int f(S, double) { return 1; } }
namespace mason { constexpr int f(char*) { return 3; } }
namespace { using namespace mason; }
static_assert(f(other::S{}, 0) == 1);
";
    std::fs::write(&unnamed, unnamed_src).unwrap();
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
        parse(&unnamed, compat, |fe| {
            let moved = members(fe, &["mason"], "f");
            let d = directive(fe, unnamed_src, "using namespace mason", "mason");
            let call = at(fe, unnamed_src, "f(other::S{}, 0)", "f", RefRole::Expr);
            let gap = unrecorded_candidates(call);
            assert_eq!(query(fe, &moved, d), UsingDirectiveWitnesses::Unknown(vec![gap]));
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
