//! [temp.expl.spec], [namespace.unnamed]. A redundant entry must have
//! the same effect as leaving it out, even on a plan that is refused.
use super::{
    Ast, DeclId, DeclIdentityMove as Move, DeclIdentityMoveError as Error, FrontEnd, RENAME,
    SpecKind, lookup, parse, scratch, with_stays_checked,
};
use kiln_driver::outcome::{OutcomeMap, RowVerdict, UnitVerdict, compare, unit_outcome};

const PROGRAM: &str = include_str!("retained.cpp");

fn explicit(ast: &Ast, name: &str) -> DeclId {
    let sym = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).name().as_ident() == Some(sym)
                && ast
                    .spec_info(d)
                    .map(|(_, s)| s.kind)
                    .or_else(|| ast.member_spec_info(d).map(|(_, m)| m.kind))
                    == Some(SpecKind::ExplicitSpecialization)
        })
        .unwrap_or_else(|| panic!("missing specialization of {name}"))
}

struct Library {
    root: DeclId,
    lib: DeclId,
    proj: DeclId,
    probe: DeclId,
    clock: DeclId,
    local: DeclId,
    touch: DeclId,
    method: DeclId,
    class: DeclId,
}

impl Library {
    fn new(ast: &Ast) -> Self {
        let root = lookup(ast, ast.tu, "legacy");
        let lib = lookup(ast, root, "lib");
        let class = explicit(ast, "Touch");
        let touch = ast.spec_info(class).unwrap().1.template;
        Self {
            root,
            lib,
            class,
            touch,
            proj: lookup(ast, root, "proj"),
            probe: lookup(ast, lib, "Probe"),
            clock: lookup(ast, lib, "Clock"),
            local: ast.semantic_parent(touch).unwrap(),
            method: explicit(ast, "probe"),
        }
    }
}

fn same(left: Result<Move<'_>, Error>, right: Result<Move<'_>, Error>) {
    match (left, right) {
        (Ok(a), Ok(b)) => {
            assert!(a.same_placement(&b));
            for d in a.ast().decls.ids() {
                assert_eq!(a.declaration_key(d), b.declaration_key(d), "{d:?}");
                assert_eq!(a.entity_key(d), b.entity_key(d), "{d:?}");
            }
        }
        (Err(a), Err(b)) => assert_eq!(a, b),
        (a, b) => panic!("different answers: {a:?} and {b:?}"),
    }
}

fn grid(fe: &FrontEnd<'_, '_>, anonymous: bool) {
    let ast = fe.ast;
    let Library { root, lib, proj, probe, clock, local, touch, method, class } = Library::new(ast);
    let definition = ast.redecls_of(method).find(|&d| d != method).unwrap();
    let instance = ast.semantic_parent(method).unwrap();
    for (selection, stays, clock_stays, touch_stays) in [
        (root, vec![], false, false),
        (root, vec![probe, clock], true, false),
        (root, vec![clock], true, false),
        (root, vec![touch], false, true),
        (root, vec![probe, clock, touch], true, true),
        (root, vec![probe, clock, local], true, true),
        (root, vec![lib], true, true),
        (proj, vec![], true, true),
    ] {
        for retained in [
            vec![],
            vec![method],
            vec![definition],
            vec![class],
            vec![method, class],
            vec![class, definition],
            vec![class, class],
            vec![instance, method],
            vec![instance, class],
        ] {
            let moved = &[selection];
            let old = Move::with_stays_selectable_retained(
                fe.ast, fe.sm, RENAME, moved, &stays, &retained,
            );
            let redundant_kind = |d| d == method || d == definition || (anonymous && d == class);
            // Base answers for the cross product, including which input fails first.
            if let Some(&first) = retained.iter().find(|&&d| redundant_kind(d)) {
                assert_eq!(old.unwrap_err(), Error::InvalidRetainedSpecialization(first));
            } else {
                old.unwrap();
            }
            let check = |list: &[DeclId]| with_stays_checked(fe, RENAME, moved, &stays, list);
            let now = check(&retained);
            let omitted: Vec<_> = retained
                .iter()
                .copied()
                .filter(|&d| {
                    let owner_stays = if d == class { touch_stays } else { clock_stays };
                    !(redundant_kind(d) && owner_stays)
                })
                .collect();
            if let Some(&bad) = omitted.iter().find(|&&d| redundant_kind(d)) {
                assert_eq!(now.as_ref().unwrap_err(), &Error::InvalidRetainedSpecialization(bad));
            } else {
                assert!(now.is_ok(), "{now:?}");
            }
            same(now, check(&omitted));
        }
    }
}

#[test]
fn retained_grid() {
    let dir = scratch("retained-grid");
    for compat in [22, 19] {
        for (source, anonymous) in [
            (PROGRAM.to_owned(), true),
            (PROGRAM.replace("namespace {", "namespace named {"), false),
        ] {
            parse(&dir.join("grid.cpp"), &source, compat, |fe| grid(fe, anonymous));
        }
    }
}

// The library text is unchanged. Only the argument of the macro and
// other references to the project type follow the namespace edit.
#[test]
fn macro_specialization_outcome_pairs() {
    let dir = scratch("retained-outcomes");
    let path = dir.join("pair.cpp");
    let after = PROGRAM.replace("legacy::proj", "acme::proj");
    for compat in [22, 19] {
        let edited = parse(&path, &after, compat, |fe| unit_outcome(fe, OutcomeMap::Identity));
        parse(&path, PROGRAM, compat, |fe| {
            let Library { root, lib, probe, clock, local, touch, method, class, .. } =
                Library::new(fe.ast);
            let project = |stays: &[DeclId], retained: &[DeclId]| {
                let plan = with_stays_checked(fe, RENAME, &[root], stays, retained).unwrap();
                unit_outcome(fe, OutcomeMap::Move(&plan))
            };
            for stays in [&[probe, clock, touch][..], &[probe, clock, local], &[lib]] {
                let left = project(stays, &[method, class]);
                assert_eq!(left, project(stays, &[]));
                assert!(left.rows.values().any(|r| r.live && r.decl == method));
                for pair in [compare(&left, &edited), compare(&edited, &left)] {
                    assert_eq!(pair.unit, UnitVerdict::Equal);
                    assert_eq!(pair.non_live_unequal, 0);
                    assert!(
                        pair.rows.iter().filter(|r| r.live).all(|r| r.verdict == RowVerdict::Equal)
                    );
                }
            }
            let wrong = project(&[probe, clock], &[method]);
            let pair = compare(&wrong, &edited);
            assert_eq!(pair.unit, UnitVerdict::Different);
            for verdict in [RowVerdict::Added, RowVerdict::Removed] {
                assert_eq!(pair.rows.iter().filter(|r| r.live && r.verdict == verdict).count(), 3);
            }
        });
    }
}

#[test]
fn retaining_is_not_selecting_and_preserves_other_errors() {
    let dir = scratch("retained-refusals");
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), PROGRAM, compat, |fe| {
            let ast = fe.ast;
            let Library { root, proj, lib, method, class, clock, touch, .. } = Library::new(ast);
            for d in [method, class] {
                assert_eq!(
                    with_stays_checked(fe, RENAME, &[root, d], &[lib], &[]).unwrap_err(),
                    Error::InvalidSelection(d)
                );
                assert_eq!(
                    Move::specializations_without_template(ast, RENAME, &[root], &[d]),
                    Err(Error::InvalidRetainedSpecialization(d))
                );
                assert!(
                    Move::specializations_without_template(ast, RENAME, &[proj], &[d])
                        .unwrap()
                        .is_empty()
                );
                same(
                    Move::new(ast, fe.sm, RENAME, &[proj], &[d]),
                    Move::new(ast, fe.sm, RENAME, &[proj], &[]),
                );
                let not_under_source =
                    super::NamespaceRename { from: &["legacy", "proj"], to: &["acme"] };
                assert_eq!(
                    with_stays_checked(fe, not_under_source, &[proj], &[], &[d]).unwrap_err(),
                    Error::InvalidRetainedSpecialization(d)
                );
            }
            let invalid_id = DeclId::new(u32::try_from(ast.decls.len()).unwrap() + 1);
            for d in [clock, touch, lib, invalid_id] {
                assert_eq!(
                    with_stays_checked(fe, RENAME, &[root], &[lib], &[d]).unwrap_err(),
                    Error::InvalidRetainedSpecialization(d)
                );
            }
            assert_eq!(
                with_stays_checked(fe, RENAME, &[root], &[lib, invalid_id], &[method]).unwrap_err(),
                Error::InvalidStay(invalid_id)
            );
            let invalid = |retained: &[DeclId]| {
                with_stays_checked(fe, RENAME, &[root], &[lib, method], retained)
            };
            assert_eq!(invalid(&[]).unwrap_err(), Error::InvalidStay(method));
            same(invalid(&[method, class]), invalid(&[]));
        });
    }
}

// [temp.expl.spec] Retaining an intermediate instance must not mask a
// moving outer template. Ordinary instantiations have no such exception.
#[test]
fn nested_members_follow_the_outer_template() {
    let dir = scratch("retained-nested");
    let source = "
namespace legacy {
template<class T> struct Outer {
  template<class U> struct Inner { static int value(); static int other() { return 3; } };
};
template<> template<> int Outer<int>::Inner<long>::value() { return 1; }
int use() { return Outer<int>::Inner<long>::other(); }
}";
    for compat in [22, 19] {
        parse(&dir.join("nested.cpp"), source, compat, |fe| {
            let ast = fe.ast;
            let root = lookup(ast, ast.tu, "legacy");
            let outer = lookup(ast, root, "Outer");
            let method = explicit(ast, "value");
            let instance = ast.semantic_parent(method).unwrap();
            let other = lookup(ast, instance, "other");
            assert_eq!(
                ast.member_spec_info(other).unwrap().1.kind,
                SpecKind::ImplicitInstantiation
            );
            let plan = |stays: &[DeclId], list: &[DeclId]| {
                with_stays_checked(fe, RENAME, &[root], stays, list)
            };
            plan(&[outer], &[]).unwrap();
            same(plan(&[outer], &[method]), plan(&[outer], &[]));
            assert_eq!(
                plan(&[outer], &[other]).unwrap_err(),
                Error::InvalidRetainedSpecialization(other)
            );
            assert_eq!(
                plan(&[], &[instance, method]).unwrap_err(),
                Error::InvalidRetainedSpecialization(method)
            );
        });
    }
}

#[test]
fn only_explicit_specializations_in_an_unnamed_namespace_are_redundant() {
    let dir = scratch("retained-explicit");
    let source = "
namespace legacy { namespace { namespace inner {
template<class T> int f() { return 2; }
template<> int f<int>() { return 3; }
template<class T> int v = 2;
template<> int v<int> = 3;
template<class T> struct A {};
template<class T> struct A<T*> {};
A<int*> implicit;
} } }";
    for compat in [22, 19] {
        parse(&dir.join("kinds.cpp"), source, compat, |fe| {
            let ast = fe.ast;
            let root = lookup(ast, ast.tu, "legacy");
            let local = ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).unwrap();
            let inner = lookup(ast, local, "inner");
            let plan = |stays: &[DeclId], list: &[DeclId]| {
                with_stays_checked(fe, RENAME, &[root], stays, list)
            };
            for name in ["f", "v"] {
                let d = explicit(ast, name);
                let template = ast.spec_info(d).unwrap().1.template;
                for stay in [template, local, inner] {
                    plan(&[stay], &[]).unwrap();
                    same(plan(&[stay], &[d]), plan(&[stay], &[]));
                }
                assert_eq!(plan(&[], &[d]).unwrap_err(), Error::InvalidRetainedSpecialization(d));
            }
            let partial = ast.decls.ids().find(|&d| ast.partial_spec_info(d).is_some()).unwrap();
            let instance = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.spec_info(d).is_some_and(|(_, s)| {
                        s.kind == SpecKind::ImplicitInstantiation && s.from == partial
                    })
                })
                .unwrap();
            for d in [partial, instance] {
                assert_eq!(
                    plan(&[local], &[d]).unwrap_err(),
                    Error::InvalidRetainedSpecialization(d)
                );
            }
        });
    }
}

// [temp.friend] A namespace declaration names the friend, but only its
// enclosing class template or a containing namespace can keep it in place.
fn friend_grid(fe: &FrontEnd<'_, '_>) {
    let ast = fe.ast;
    let root = lookup(ast, ast.tu, "legacy");
    let lib = lookup(ast, root, "lib");
    let local = ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).unwrap();
    let class = lookup(ast, local, "H");
    let friend = ast
        .decls
        .members(local)
        .find(|&d| {
            ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::FunctionTemplate
                && ast.decls.get(d).name().as_ident() == ast.symbols().get("g")
                && ast.decls.lexical_ctx(d) == Some(local)
        })
        .unwrap();
    let spec = explicit(ast, "g");
    assert_eq!(Move::selection_entry(ast, friend), Ok(None));
    for (stay, owner_stays) in [(friend, false), (class, true), (lib, true)] {
        let old =
            Move::with_stays_selectable_retained(ast, fe.sm, RENAME, &[root], &[stay], &[spec]);
        assert_eq!(old.unwrap_err(), Error::InvalidRetainedSpecialization(spec));
        let plan = |retained: &[DeclId]| with_stays_checked(fe, RENAME, &[root], &[stay], retained);
        let omitted = plan(&[]).unwrap();
        let retained = plan(&[spec]);
        if owner_stays {
            same(retained, Ok(omitted));
        } else {
            assert_eq!(retained.unwrap_err(), Error::InvalidRetainedSpecialization(spec));
        }
    }
}

#[test]
fn a_retained_friend_follows_its_class_template() {
    let dir = scratch("retained-friend");
    let primary = "
namespace legacy { namespace lib { namespace {
template<class T> struct H {
  template<class U> friend int g(H, U) { return 1; }
};
H<int> h;
template<class U> int g(H<int>, U);
template<> int g<long>(H<int>, long) { return 2; }
} } }
int main() { return legacy::lib::g(legacy::lib::h, 0L) - 2; }";
    let partial = primary
        .replace("struct H {", "struct H;\ntemplate<class T> struct H<T*> {")
        .replace("H<int>", "H<int*>");
    for compat in [22, 19] {
        for source in [primary, &partial] {
            parse(&dir.join("friend.cpp"), source, compat, friend_grid);
        }
    }
}
