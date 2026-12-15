//! WP-5356, [basic.link]/3, /6, [dcl.meaning.general] and [temp.inst].
use super::{compare, first, key, meets, parse, row};
use kiln_driver::linkage_names::{Emission, Linkage, OnUse};
use kiln_driver::{
    DeclIdentityMove, DependencyMatches, NamespaceRename, attributed_linkage_names,
    attributed_linkage_names_after_move, linkage_names, linkage_names_after_move,
};
use std::sync::Mutex;

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };

/// [basic.link]/6. The first declaration can be in either scope. A hidden
/// declaration keeps its namespace ABI identity while a different unit moves.
#[test]
fn finish_is_one_namespace_entity() {
    for (before, after) in
        [("", ""), ("void finish() noexcept;", ""), ("", "void finish() noexcept;")]
    {
        let src = format!("namespace lib {{ {before} inline void run() noexcept {{ void finish() noexcept; finish(); }} {after} }}
            namespace legacy {{ int value() {{ return 1; }} }}
            int main() {{ return legacy::value() - 1; }}");
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let value = row(&tu, "legacy::value");
            let mv = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[value.decl], &[]).unwrap();
            let projected = linkage_names_after_move(fe, &mv);
            let mut entries = tu
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| e.qualified_name.ends_with("finish"));
            let (index, entity) = entries.next().unwrap();
            assert!(entries.next().is_none());
            assert!(entity.key.is_some());
            assert_eq!(entity.key, projected.entities[index].key);
            assert_eq!(entity.symbols.as_ref().unwrap()[0].name.as_ref(), "_ZN3lib6finishEv");
            assert_eq!(
                projected.entities[index].symbols.as_ref().unwrap()[0].name.as_ref(),
                "_ZN3lib6finishEv"
            );
            let k = value.key.as_deref().unwrap();
            compare(&tu, &[k]);
            assert!(
                matches!(tu.symbols_depending_on(&[k]),DependencyMatches::Complete(matches) if matches.len()==1 && matches[0].0!=index)
            );
        });
    }
}

/// [basic.link]/6 and [dcl.fct]. Check the selective key against an
/// independently parsed overlay, including the actual changed ABI spelling.
#[test]
fn block_parameter_follows_the_move() {
    let source = "namespace legacy { struct Arg {}; }
        namespace lib { inline void run() { void finish(legacy::Arg); finish({}); } }";
    let keys = Mutex::new(Vec::new());
    parse(source, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let arg = key(&tu, "legacy::Arg");
        let sym = first(&tu, "finish");
        assert_eq!(sym.name.as_ref(), "_ZN3lib6finishEN6legacy3ArgE");
        assert!(meets(sym, arg));
        compare(&tu, &[arg]);
        assert!(matches!(tu.symbols_depending_on(&[arg]), DependencyMatches::Complete(v)
            if v.len()==1 && tu.entities[v[0].0].qualified_name.as_ref()=="finish"));
        let mv = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[row(&tu, "legacy::Arg").decl], &[])
            .unwrap();
        let projected = attributed_linkage_names_after_move(fe, &mv);
        assert_ne!(key(&projected, "finish"), key(&tu, "finish"));
        assert_eq!(first(&projected, "finish"), sym);
        keys.lock().unwrap().push(key(&projected, "finish").to_vec());
    });
    parse(&source.replace("legacy", "acme"), true, |fe| {
        let tu = linkage_names(fe, None);
        assert_eq!(first(&tu, "finish").name.as_ref(), "_ZN3lib6finishEN4acme3ArgE");
        assert!(keys.lock().unwrap().iter().all(|k| k == key(&tu, "finish")));
    });
}

/// [basic.link]/3 excludes variable templates from the non-volatile const
/// rule. Taking the address emits a weak object with either spelling.
#[test]
fn variable_template_linkage_uses_the_template() {
    let identities = Mutex::new(Vec::new());
    for inline in ["", "inline"] {
        for use_site in ["static_assert(n<int> == 1);", "auto p = &n<int>;"] {
            parse(
                &format!("template<class T> {inline} constexpr int n = 1; {use_site}"),
                true,
                |fe| {
                    let tu = attributed_linkage_names(fe, None);
                    let n = row(&tu, "n");
                    assert_eq!(n.linkage, Linkage::External);
                    identities.lock().unwrap().push(key(&tu, "n").to_vec());
                    assert_eq!(n.emission, Emission::OnUse(OnUse::ImplicitInstantiation));
                    assert_eq!(first(&tu, "n").name.as_ref(), "_Z1nIiE");
                    assert!(tu.undetermined().is_empty());
                    compare(&tu, &[key(&tu, "n")]);
                },
            );
        }
    }
    let keys = identities.into_inner().unwrap();
    assert_eq!(keys.len(), 8);
    assert!(keys.iter().all(|k| k == &keys[0]));
}

/// [basic.link]/6 and [temp.names]. Failure of a projected identity
/// keeps the complete pre-image name and cannot erase a sibling match.
#[test]
fn projection_failure_is_local_to_its_group() {
    parse(
        "namespace legacy { struct Arg {}; } namespace acme { void existing(int); } void keep(legacy::Arg);",
        true,
        |fe| {
            use kiln_driver::{AttributionUnknown, DependencyBound, LinkageUnknown};
            let tu = attributed_linkage_names(fe, Some(MOVE));
            let pre = linkage_names(fe, None);
            let arg = key(&pre, "legacy::Arg");
            let [u] = tu.undetermined() else { panic!("{:?}", tu.undetermined()) };
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            assert_eq!(u.symbol, None);
            assert_eq!(u.original_names.as_deref().unwrap()[0].as_ref(), "_ZN4acme8existingEi");
            assert!(u.projected_names.is_none());
            assert!(!u.original_keys.may_depend_on(&[arg]));
            assert_eq!(u.projected_keys, DependencyBound::Uncertified);
            let DependencyMatches::Complete(matches) = tu.symbols_depending_on(&[arg]) else {
                panic!("unrelated mover")
            };
            assert_eq!(matches.len(), 1);
            assert_eq!(tu.entities[matches[0].0].qualified_name.as_ref(), "keep");
            let own = key(&pre, "acme::existing");
            assert!(matches!(tu.symbols_depending_on(&[own]), DependencyMatches::Partial { .. }));
            compare(&tu, &[arg]);
            compare(&tu, &[own, arg]);
        },
    );
}

/// [basic.scope.namespace], [temp.spec]. Missing spelling information
/// still admits a complete walk of ABI components. Bound every enclosing
/// mover, including a specialization's primary and that primary's namespace.
#[test]
fn bounds_cover_both_images_owners_and_primaries() {
    parse(
        "namespace legacy { struct Outer { struct Inner {}; }; template<class> struct Box {}; }
        struct Other {}; void client(legacy::Box<legacy::Outer::Inner>);",
        false,
        |fe| {
            let ast = fe.ast;
            let lookup = |ctx, name| {
                ast.lookup_local(ctx, super::DeclName::ident(ast.symbols().get(name).unwrap()))
                    .single()
                    .unwrap()
            };
            let ns = lookup(ast.tu, "legacy");
            let outer = lookup(ns, "Outer");
            let primary = lookup(ns, "Box");
            let mv = DeclIdentityMove::new(ast, fe.sm, MOVE, &[outer, primary], &[]).unwrap();
            let tu = attributed_linkage_names_after_move(fe, &mv);
            let [u] = tu.undetermined() else { panic!("{:?}", tu.undetermined()) };
            for d in [outer, primary, ns] {
                let k = super::decl_identity_key(ast, fe.sm, d, None).unwrap();
                assert!(u.original_keys.may_depend_on(&[&k]));
                assert!(matches!(
                    tu.symbols_depending_on(&[&k]),
                    DependencyMatches::Partial { .. }
                ));
                if d != ns {
                    let pk = mv.entity_key(d).unwrap();
                    assert_ne!(pk, k);
                    assert!(u.projected_keys.may_depend_on(&[&pk]));
                    assert!(!u.original_keys.may_depend_on(&[&pk]));
                    assert!(!u.projected_keys.may_depend_on(&[&k]));
                }
            }
            assert!(u.original_names.is_some());
            assert!(u.projected_names.is_none());
            let other = key(&tu, "Other");
            assert!(!u.projected_keys.may_depend_on(&[other]));
            assert!(
                matches!(tu.symbols_depending_on(&[other]),DependencyMatches::Complete(v) if v.is_empty())
            );
            let plain = attributed_linkage_names(fe, None);
            let v = &plain.undetermined()[0];
            assert_eq!(v.original_names, v.projected_names);
            assert_eq!(v.original_keys, v.projected_keys);
        },
    );
}

/// [basic.link]/6, [dcl.meaning.general]. The lexical host determines
/// the namespace of the block declaration, including inside a lambda or
/// member. Compare each projected key with an independent overlay parse.
#[test]
fn block_declarations_move_with_the_host() {
    for (unit, host, call) in [
        ("inline void run() { void finish(); finish(); }", "legacy::run", "run()"),
        (
            "struct Host { static void run() { void finish(); finish(); } };",
            "legacy::Host",
            "Host::run()",
        ),
        ("inline void run() { [] { void finish(); finish(); }(); }", "legacy::run", "run()"),
    ] {
        let source = format!("namespace legacy {{ {unit} }} void call() {{ legacy::{call}; }}");
        let keys = Mutex::new(Vec::new());
        parse(&source, true, |fe| {
            let original = attributed_linkage_names(fe, None);
            let mover = row(&original, host);
            let host_key = mover.key.as_deref().unwrap();
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[mover.decl], &[]).unwrap();
            let projected = attributed_linkage_names_after_move(fe, &plan);
            for tu in [&original, &projected] {
                let index =
                    tu.entities.iter().position(|e| e.qualified_name.ends_with("finish")).unwrap();
                let symbol = &tu.entities[index].symbols.as_ref().unwrap()[0];
                assert_eq!(symbol.name.as_ref(), "_ZN6legacy6finishEv");
                assert!(meets(symbol, host_key), "{unit}");
                assert!(
                    matches!(tu.symbols_depending_on(&[host_key]), DependencyMatches::Complete(v) if v.contains(&(index, 0))),
                    "{unit}"
                );
            }
            assert_ne!(key(&original, "finish"), key(&projected, "finish"));
            keys.lock().unwrap().push(key(&projected, "finish").to_vec());
        });
        parse(&source.replace("legacy", "acme"), true, |fe| {
            let tu = linkage_names(fe, None);
            assert_eq!(first(&tu, "finish").name.as_ref(), "_ZN4acme6finishEv");
            assert!(keys.lock().unwrap().iter().all(|k| k == key(&tu, "finish")));
        });
    }
}

/// [basic.link]/6. Splitting a redeclaration chain creates two entities.
/// The pre-edit group cannot supply one projected key for both.
#[test]
fn block_redeclaration_split_is_refused() {
    use kiln_driver::DeclIdentityMoveError;
    let source =
        "namespace legacy { void finish(); inline void run() { void finish(); finish(); } }
                  void call() { legacy::run(); }";
    parse(source, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let host = row(&tu, "legacy::run");
        let finish = row(&tu, "legacy::finish");
        for id in [host.decl, finish.decl] {
            assert!(matches!(
                DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[id], &[]),
                Err(DeclIdentityMoveError::ConflictingSelection(_))
            ));
        }
        let plan =
            DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[host.decl, finish.decl], &[]).unwrap();
        assert_ne!(plan.entity_key(finish.decl).unwrap().as_ref(), key(&tu, "legacy::finish"));
        assert!(meets(first(&tu, "legacy::finish"), key(&tu, "legacy::run")));
    });
    let post = "namespace acme { void finish(); }
                namespace legacy { inline void run() { void finish(); finish(); } }
                void call() { legacy::run(); }";
    parse(post, true, |fe| {
        let tu = linkage_names(fe, None);
        assert_eq!(first(&tu, "finish").name.as_ref(), "_ZN6legacy6finishEv");
        assert_ne!(key(&tu, "finish"), key(&tu, "acme::finish"));
    });
}
