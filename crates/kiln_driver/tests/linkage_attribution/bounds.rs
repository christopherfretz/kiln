//! WP-5356. Failure to attribute a symbol permits exclusion only with a
//! complete upper bound over the original and projected placement owners.
use super::{DeclName, compare, key, parse, row};
use kiln_ast::{Ast, DeclId};
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DependencyBound, DependencyMatches, LinkageUnknown,
    NamespaceRename, TuLinkage, Undetermined, attributed_linkage_names,
    attributed_linkage_names_after_move, decl_identity_key, linkage_names,
};

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };

fn lookup(ast: &Ast, ctx: DeclId, name: &str) -> DeclId {
    ast.lookup_local(ctx, DeclName::ident(ast.symbols().get(name).unwrap())).single().unwrap()
}

fn incomplete<'a>(tu: &'a TuLinkage, name: &str) -> &'a Undetermined {
    tu.undetermined()
        .iter()
        .find(|u| tu.entities[u.entity].qualified_name.as_ref() == name)
        .unwrap_or_else(|| panic!("missing incomplete {name}: {:?}", tu.undetermined()))
}

fn possible(tu: &TuLinkage, u: &Undetermined, k: &[u8]) {
    assert!(matches!(u.original_keys, DependencyBound::Certified(_)));
    assert!(u.original_keys.may_depend_on(&[k]));
    let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[k]) else {
        panic!("certified away a possible dependency");
    };
    assert!(undetermined.contains(&u));
    compare(tu, &[k]);
}

/// [basic.lookup.argdep], [temp.dep.candidate]. The destination already
/// exists. Although its original specialization has an identity, the
/// unqualified call in the mangled return type leaves an unresolved visit.
#[test]
fn unresolved_projection_trace_cannot_exclude_an_unrelated_mover() {
    let src = "namespace legacy { struct Item {}; }
        namespace acme {
          template<class T> int g(T);
          template<class T> auto f(T t) -> decltype(g(t)) { return g(t); }
        }
        int use() { return acme::f(1); }";
    parse(src, true, |fe| {
        let before = attributed_linkage_names(fe, None);
        let item = key(&before, "legacy::Item");
        assert!(row(&before, "acme::f").key.is_some());
        assert_eq!(incomplete(&before, "acme::f").cause, AttributionUnknown::Unresolved);
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let u = incomplete(&projected, "acme::f");
        assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
        assert!(u.original_names.as_ref().is_some_and(|names| !names.is_empty()));
        assert_eq!(u.original_keys, DependencyBound::Uncertified);
        assert_eq!(u.projected_keys, DependencyBound::Uncertified);
        assert!(matches!(projected.symbols_depending_on(&[item]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&u)));
    });
}

/// [temp.spec.partial], [temp.inst]. Specializing through a partial gives
/// two different selection edges. Require each on the immediate owner
/// list, even when the primary is also reachable through the partial.
#[test]
fn a_partial_instantiation_has_both_template_owners() {
    let src = "namespace legacy {
            template<class> struct Box {};
            template<class T> struct Box<T*> {};
        }
        legacy::Box<int*> sample;
        void client(legacy::Box<int*>);";
    parse(src, false, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let primary = lookup(ast, ns, "Box");
        let sample = lookup(ast, ast.tu, "sample");
        let instance = ast.types.as_record(ast.decls.get(sample).ty().unwrap()).unwrap();
        let (_, spec) = ast.spec_info(instance).unwrap();
        let partial = spec.from;
        assert_eq!(spec.template, primary);
        assert_ne!(partial, primary);
        assert!(ast.partial_spec_info(partial).is_some());
        let owners = DeclIdentityMove::owners_of(ast, instance).unwrap();
        assert!(owners.contains(&primary));
        assert!(owners.contains(&partial));
        let tu = attributed_linkage_names(fe, None);
        let u = incomplete(&tu, "client");
        for owner in [primary, partial] {
            possible(&tu, u, &decl_identity_key(ast, fe.sm, owner, None).unwrap());
        }
    });
}

/// [dcl.typedef], [basic.link]. The mangler names the tag, but selecting
/// its typedef moves both. Their distinct keys must both index the row.
#[test]
fn unnamed_tag_bound_includes_its_linkage_typedef() {
    let src = "namespace legacy { typedef struct {} T; } void client(legacy::T);";
    parse(src, false, |fe| {
        let ast = fe.ast;
        let alias = lookup(ast, lookup(ast, ast.tu, "legacy"), "T");
        let tag = ast.types.as_record(ast.decls.get(alias).ty().unwrap()).unwrap();
        assert_eq!(ast.decls.typedef_for_anon(tag), Some(alias));
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[alias], &[]).unwrap();
        let tu = attributed_linkage_names_after_move(fe, &plan);
        let u = incomplete(&tu, "client");
        let original = |d| decl_identity_key(ast, fe.sm, d, None).unwrap();
        assert_ne!(original(alias), original(tag));
        for d in [alias, tag] {
            possible(&tu, u, &original(d));
        }
        // The projected image uses entity keys, which follow the typedef
        // to its target. The pre-image above keeps both declaration keys.
        let projected = plan.entity_key(alias).unwrap();
        assert_eq!(projected, plan.entity_key(tag).unwrap());
        assert_ne!(projected, original(tag));
        assert!(matches!(u.projected_keys, DependencyBound::Certified(_)));
        assert!(u.projected_keys.may_depend_on(&[&projected]));
    });
}

/// A fixed assembler label has no name visits. The group owner and its
/// namespace must still be included in a conservative bound.
#[test]
fn fixed_assembler_label_keeps_its_unvisited_owner() {
    let src = r#"namespace acme { void fixed() asm("fixed_entry"); }"#;
    parse(src, true, |fe| {
        let before = linkage_names(fe, None);
        let tu = attributed_linkage_names(fe, Some(MOVE));
        let u = incomplete(&tu, "acme::fixed");
        assert_eq!(u.original_names.as_deref().unwrap()[0].as_ref(), "fixed_entry");
        possible(&tu, u, key(&before, "acme::fixed"));
        let ns = lookup(fe.ast, fe.ast.tu, "acme");
        possible(&tu, u, &decl_identity_key(fe.ast, fe.sm, ns, None).unwrap());
    });
}
