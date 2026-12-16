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

fn implicit_edge(tu: &super::TuLinkage, name: &str, host: &[u8]) {
    use kiln_driver::linkage_names::{DependencySites, SiteCause};
    let index = tu.entities.iter().position(|e| e.qualified_name.as_ref() == name).unwrap();
    let dep = super::dependency(first(tu, name), host);
    assert!(!dep.tag_conditional && dep.occurrences.is_empty(), "{dep:?}");
    assert_eq!(dep.sites, DependencySites::Incomplete(SiteCause::NotWritten));
    compare(tu, &[host]);
    assert!(
        matches!(tu.symbols_depending_on(&[host]),
        DependencyMatches::Complete(rows) if rows.contains(&(index, 0))),
        "{name}"
    );
}

// Without written occurrences the unprojected certified bound must still
// cover every owner that can change the spelling. An uncertified bound
// would make both positive and negative controls inconclusive.
fn bound_has_host(tu: &super::TuLinkage, name: &str, host: &[u8], expected: bool) {
    use kiln_driver::{AttributionUnknown, DependencyBound};
    let u = tu
        .undetermined()
        .iter()
        .find(|u| tu.entities[u.entity].qualified_name.as_ref() == name && u.symbol == Some(0))
        .unwrap_or_else(|| panic!("missing {name}: {:?}", tu.undetermined()));
    assert_eq!(u.cause, AttributionUnknown::MissingWrittenRefs);
    assert!(matches!(u.original_keys, DependencyBound::Certified(_)), "{u:?}");
    assert_eq!(u.original_keys, u.projected_keys);
    assert_eq!(u.original_keys.may_depend_on(&[host]), expected, "{u:?}");
    compare(tu, &[host]);
    let indexed = matches!(tu.symbols_depending_on(&[host]),
        DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&u));
    assert_eq!(indexed, expected, "{u:?}");
}

/// [expr.prim.lambda.closure], [basic.link]/6, [temp.inst]. The closure
/// belongs to a variable initializer or a parameter's default argument.
/// Neither a closure nor the target namespace alone identifies the mover.
#[test]
fn block_extern_follows_the_closures_mangling_context() {
    for (decl, host, call) in [
        ("inline int v = []{ extern int counter; return counter; }();", "legacy::v", "v"),
        (
            "template<class T> inline int vt = []{ extern int counter; return counter; }();",
            "legacy::vt",
            "vt<int>",
        ),
        (
            "inline int g(int x = []{ extern int counter; return counter; }()) { return x; }",
            "legacy::g",
            "g()",
        ),
    ] {
        let src = format!("namespace legacy {{ {decl} }} int call() {{ return legacy::{call}; }}");
        let keys = Mutex::new(Vec::new());
        for written in [true, false] {
            parse(&src, written, |fe| {
                let pre = attributed_linkage_names(fe, None);
                let mover = row(&pre, host);
                let target = row(&pre, "counter");
                let mut owners = vec![fe.ast.entity_key(mover.decl)];
                if host == "legacy::vt" {
                    let (_, spec) = fe.ast.spec_info(mover.decl).unwrap();
                    owners.push(fe.ast.entity_key(spec.template));
                }
                let hosts = DeclIdentityMove::block_extern_hosts(fe.ast, target.decl).unwrap();
                for &d in &owners {
                    assert!(hosts.contains(&d), "{decl}: missing {d:?} in {hosts:?}");
                }
                assert!(hosts.iter().all(|h| owners.contains(h)), "{decl}: {hosts:?}");
                let primary = *owners.last().unwrap();
                let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[primary], &[]).unwrap();
                let projected = attributed_linkage_names_after_move(fe, &plan);
                assert_eq!(first(&pre, "counter").name.as_ref(), "_ZN6legacy7counterE");
                assert_ne!(key(&pre, "counter"), key(&projected, "counter"));
                assert_eq!(
                    plan.entity_key(target.decl).unwrap().as_ref(),
                    key(&projected, "counter")
                );
                if written {
                    keys.lock().unwrap().push(key(&projected, "counter").to_vec());
                }
                for &d in &owners {
                    let k = super::decl_identity_key(fe.ast, fe.sm, d, None).unwrap();
                    if written {
                        implicit_edge(&pre, "counter", &k);
                        implicit_edge(&projected, "counter", &k);
                    } else {
                        bound_has_host(&pre, "counter", &k, true);
                    }
                }
            });
        }
        parse(&src.replace("legacy", "acme"), true, |fe| {
            let edited = linkage_names(fe, None);
            assert_eq!(first(&edited, "counter").name.as_ref(), "_ZN4acme7counterE");
            assert!(keys.lock().unwrap().iter().all(|k| k == key(&edited, "counter")));
        });
    }
}

/// [basic.link]/6. A shared target must be placed consistently, and a
/// query for either lexical unit must find its single ABI row.
#[test]
fn default_argument_and_body_redeclarations_keep_both_hosts() {
    let src = "namespace legacy {
        inline int g(int x = []{ extern int counter; return counter; }()) { return x; }
        inline int h() { extern int counter; return counter; }
    } int call() { return legacy::g() + legacy::h(); }";
    let keys = Mutex::new(Vec::new());
    parse(src, true, |fe| {
        let pre = attributed_linkage_names(fe, None);
        let hosts = ["legacy::g", "legacy::h"].map(|name| row(&pre, name).decl);
        for id in hosts {
            assert!(matches!(
                DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[id], &[]),
                Err(kiln_driver::DeclIdentityMoveError::ConflictingSelection(_))
            ));
        }
        let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &hosts, &[]).unwrap();
        let projected = attributed_linkage_names_after_move(fe, &plan);
        for name in ["legacy::g", "legacy::h"] {
            implicit_edge(&pre, "counter", key(&pre, name));
            implicit_edge(&projected, "counter", key(&pre, name));
        }
        keys.lock().unwrap().push(key(&projected, "counter").to_vec());
    });
    parse(&src.replace("legacy", "acme"), true, |fe| {
        let edited = linkage_names(fe, None);
        assert_eq!(first(&edited, "counter").name.as_ref(), "_ZN4acme7counterE");
        assert!(keys.lock().unwrap().iter().all(|k| k == key(&edited, "counter")));
    });
}

/// [basic.link]/6. Selecting just the hidden declaration cannot relocate
/// the host's block. The definition's earlier declaration is the owner.
#[test]
fn block_only_selection_and_unprojected_host_bound() {
    let src = "namespace legacy {
        inline void run(); inline void run() { void finish(); finish(); }
    } void call() { legacy::run(); }";
    parse(src, false, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let target = row(&tu, "finish").decl;
        let host = fe.ast.entity_key(row(&tu, "legacy::run").decl);
        assert_ne!(fe.ast.semantic_parent(target), Some(host));
        assert_eq!(DeclIdentityMove::block_extern_hosts(fe.ast, target).unwrap(), [host]);
        assert!(matches!(
            DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[target], &[]),
            Err(kiln_driver::DeclIdentityMoveError::ConflictingSelection(_))
        ));
        bound_has_host(&tu, "finish", key(&tu, "legacy::run"), true);
    });
}

/// [temp.expl.spec], [temp.inst]. Retaining a specialization independently
/// of the primary requires its own reverse edge, even when both are moved.
#[test]
fn block_extern_depends_on_the_specialization_and_its_primary() {
    let src = "namespace legacy {
        template<class T> void run();
        template<> inline void run<int>() { void finish(); finish(); }
    } void call() { legacy::run<int>(); }";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let target = row(&tu, "finish").decl;
        let host = fe.ast.semantic_parent(target).unwrap();
        let (_, spec) = fe.ast.spec_info(host).unwrap();
        let owners = DeclIdentityMove::block_extern_hosts(fe.ast, target).unwrap();
        for d in [host, spec.template] {
            let id = fe.ast.entity_key(d);
            assert!(owners.contains(&id), "{id:?} not in {owners:?}");
            let k = super::decl_identity_key(fe.ast, fe.sm, id, None).unwrap();
            implicit_edge(&tu, "finish", &k);
        }
        let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[spec.template], &[]).unwrap();
        let retained =
            DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[spec.template], &[host]).unwrap();
        assert_ne!(plan.entity_key(target).unwrap().as_ref(), key(&tu, "finish"));
        assert_eq!(retained.entity_key(target).unwrap().as_ref(), key(&tu, "finish"));
    });
}

/// [dcl.link]. The host's namespace does not participate in an unmangled
/// C spelling. Keep it out of both the direct index and the fallback bound.
#[test]
fn c_language_block_extern_has_no_host_edge() {
    for (decl, host, target, call) in [
        ("inline void run() { void finish(); finish(); }", "legacy::run", "finish", "run()"),
        (
            "inline int get() { extern int counter; return counter; }",
            "legacy::get",
            "counter",
            "get()",
        ),
        (
            "void finish(); inline void run() { void finish(); finish(); }",
            "legacy::run",
            "legacy::finish",
            "run()",
        ),
    ] {
        let src = format!(
            "extern \"C\" {{ namespace legacy {{ {decl} }} }} void call() {{ legacy::{call}; }}"
        );
        let keys = Mutex::new(Vec::new());
        for written in [true, false] {
            parse(&src, written, |fe| {
                let pre = attributed_linkage_names(fe, None);
                let mut moved = vec![row(&pre, host).decl];
                if target.starts_with("legacy::") {
                    moved.push(row(&pre, target).decl);
                }
                let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &moved, &[]).unwrap();
                let projected = attributed_linkage_names_after_move(fe, &plan);
                let k = key(&pre, host);
                assert_eq!(key(&pre, target), key(&projected, target));
                let bare = target.rsplit("::").next().unwrap();
                assert_eq!(first(&pre, target).name.as_ref(), bare);
                if written {
                    for tu in [&pre, &projected] {
                        let caller = tu
                            .entities
                            .iter()
                            .position(|e| e.qualified_name.as_ref() == host)
                            .unwrap();
                        assert!(!meets(first(tu, target), k));
                        assert!(matches!(tu.symbols_depending_on(&[k]),
                            DependencyMatches::Complete(rows) if rows == [(caller, 0)]));
                    }
                    keys.lock().unwrap().push(key(&projected, target).to_vec());
                } else {
                    bound_has_host(&pre, target, k, false);
                }
            });
        }
        parse(&src.replace("legacy", "acme"), true, |fe| {
            let edited = linkage_names(fe, None);
            let name = target.replace("legacy", "acme");
            assert_eq!(first(&edited, &name).name.as_ref(), target.rsplit("::").next().unwrap());
            assert!(keys.lock().unwrap().iter().all(|k| k == key(&edited, &name)));
        });
    }
}

/// [basic.link]/6. A namespace-scope static assertion does not provide
/// a selectable declaration for the closure or its block extern.
#[test]
fn missing_host_is_not_an_empty_dependency_set() {
    let src = "namespace legacy {
        static_assert([] { extern int counter; return true; }());
        int unrelated;
    }";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let target = row(&tu, "counter").decl;
        assert!(DeclIdentityMove::block_extern_hosts(fe.ast, target).is_none());
        assert!(matches!(
            first(&tu, "counter").attribution,
            Err(kiln_driver::AttributionUnknown::Identity)
        ));
        assert!(matches!(
            DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[row(&tu, "legacy::unrelated").decl], &[]),
            Err(kiln_driver::DeclIdentityMoveError::Unkeyable(_))
        ));
    });
}

/// [dcl.link]. Separating a C++ host from the visible C declaration
/// would make the block declaration name a different, mangled entity.
#[test]
fn inherited_c_linkage_requires_a_consistent_chain() {
    for (decl, body, target) in [
        ("void finish();", "void finish(); finish();", "legacy::finish"),
        ("int counter;", "extern int counter; (void) counter;", "legacy::counter"),
    ] {
        let src = format!(
            "namespace legacy {{ extern \"C\" {decl} inline void run() {{ {body} }} }}
             void call() {{ legacy::run(); }}"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let host = row(&tu, "legacy::run").decl;
            let entity = row(&tu, target).decl;
            for selected in [host, entity] {
                assert!(matches!(
                    DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[selected], &[]),
                    Err(kiln_driver::DeclIdentityMoveError::ConflictingSelection(_))
                ));
            }
            let mv = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[host, entity], &[]).unwrap();
            assert_eq!(mv.entity_key(entity).unwrap().as_ref(), key(&tu, target));
            assert!(!meets(first(&tu, target), key(&tu, "legacy::run")));
        });
    }
}
