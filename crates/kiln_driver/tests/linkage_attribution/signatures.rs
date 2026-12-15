//! WP-5357. Structural identities for expression-dependent signatures.
use super::parse;
use kiln_ast::decl::DeclKind;
use kiln_driver::{
    DeclIdentityMove, NamespaceRename, attributed_linkage_names, decl_identity_key, linkage_names,
    linkage_names_after_move,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

const CALLS: &str = include_str!("signatures.cpp");
const OVERLOADS: &str = include_str!("signature_overloads.cpp");

/// [temp.over.link], [expr.new], [expr.prim.req] and [expr.prim.fold].
/// Different expressions in otherwise identical heads must not coalesce.
#[test]
fn distinct_overloads_survive_reordering_and_parameter_renaming() {
    let expected = Mutex::new(None);
    let reordered = OVERLOADS
        .lines()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
        .replace("T a,T b", "T x,T y")
        .replace("a.", "x.")
        .replace("b.", "y.");
    for source in [OVERLOADS, &reordered] {
        parse(source, true, |fe| {
            let ast = fe.ast;
            let mut by_name = BTreeMap::<String, BTreeSet<_>>::new();
            for d in ast.decls.ids() {
                let node = ast.decls.get(d);
                if node.kind() != DeclKind::FunctionTemplate {
                    continue;
                }
                let name = ast.symbols().as_str(node.name().as_ident().unwrap());
                if !matches!(name, "create" | "check" | "fold") {
                    continue;
                }
                let key = decl_identity_key(ast, fe.sm, d, None)
                    .unwrap_or_else(|| panic!("no key for {name} {d:?}"));
                assert!(
                    by_name.entry(name.to_owned()).or_default().insert(key),
                    "collision for {name} at {d:?}"
                );
            }
            for (name, n) in [("create", 7), ("check", 12), ("fold", 5)] {
                assert_eq!(by_name[name].len(), n, "{name}");
            }
            let mut saved = expected.lock().unwrap();
            assert_eq!(&*saved.get_or_insert_with(|| by_name.clone()), &by_name);
        });
    }
}

/// [temp.inst], [temp.constr.decl] and [temp.over.link]. A different
/// namespace image changes only the identities reached through it.
#[test]
fn projected_call_keys_match_an_independent_parse() {
    let post = CALLS.replace("legacy", "acme");
    let expected = Mutex::new(None);
    for (src, rename) in
        [(CALLS, Some(NamespaceRename { from: &["legacy"], to: &["acme"] })), (post.as_str(), None)]
    {
        parse(src, true, |fe| {
            let tu = attributed_linkage_names(fe, rename);
            let ordinary = linkage_names(fe, rename);
            let partial = rename.map(|rule| {
                let ns = fe
                    .ast
                    .decls
                    .ids()
                    .find(|&d| {
                        let node = fe.ast.decls.get(d);
                        node.kind() == DeclKind::Namespace
                            && node
                                .name()
                                .as_ident()
                                .is_some_and(|name| fe.ast.symbols().as_str(name) == "legacy")
                    })
                    .unwrap();
                let movement = DeclIdentityMove::new(fe.ast, fe.sm, rule, &[ns], &[]).unwrap();
                linkage_names_after_move(fe, &movement)
            });
            assert_eq!(tu.entities.len(), ordinary.entities.len());
            let mut groups = BTreeMap::new();
            for (a, b) in tu.entities.iter().zip(&ordinary.entities) {
                assert_eq!(a.key, b.key);
                assert_eq!(
                    a.symbols.as_ref().map(|ss| ss.len()),
                    b.symbols.as_ref().map(|ss| ss.len())
                );
                let q = a.qualified_name.replace("legacy", "acme");
                if !matches!(q.as_str(), "construct" | "eq") && !q.ends_with(">::f") {
                    continue;
                }
                let k = a.key.clone().unwrap_or_else(|| panic!("no key for {q}"));
                let names =
                    a.symbols.as_ref().unwrap_or_else(|why| panic!("no symbols for {q}: {why:?}"));
                assert_eq!(names.len(), 1, "{q}");
                if let Some(ref partial) = partial {
                    let after = partial.entities.iter().find(|e| e.decl == a.decl).unwrap();
                    assert_eq!(after.key, a.key);
                    assert_eq!(after.symbols.as_ref().unwrap()[0].name, names[0].name);
                }
                // Projection changes the key only. The pre-edit object still
                // spells the namespace of its original template argument.
                if q == "W<Item>::f" {
                    let component = if rename.is_some() { "6legacy" } else { "4acme" };
                    assert!(names[0].name.contains(component));
                }
                assert!(groups.insert(q, k).is_none());
            }
            assert_eq!(groups.len(), 5, "{:?}", groups.keys());
            let mut saved = expected.lock().unwrap();
            assert_eq!(&*saved.get_or_insert_with(|| groups.clone()), &groups);
        });
    }
}

/// [expr.prim.req.general] and [temp.over.link]. A nested requirement
/// can refer to either its own parameter or an enclosing parameter in
/// the same slot. Compare independently parsed signatures so no prior
/// declaration supplies the canonical entity of the other.
#[test]
fn nested_requirement_parameter_depth_is_part_of_the_key() {
    let outer = "template<class T> void probe() requires requires(T x) { requires requires(T y) { x.f(); }; };";
    let local = outer.replace("x.f()", "y.f()");
    let keys = Mutex::new(Vec::new());
    for source in [outer, &local] {
        parse(source, true, |fe| {
            let ast = fe.ast;
            let d = ast
                .decls
                .ids()
                .find(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == DeclKind::FunctionTemplate
                        && n.name()
                            .as_ident()
                            .is_some_and(|name| ast.symbols().as_str(name) == "probe")
                })
                .unwrap();
            keys.lock().unwrap().push(decl_identity_key(ast, fe.sm, d, None).unwrap());
        });
    }
    let keys = keys.into_inner().unwrap();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0], keys[1]);
    assert_eq!(keys[2], keys[3]);
    assert_ne!(keys[0], keys[2]);
}

/// [temp.dep.expr], [class.member.lookup] and [temp.inst]. A class
/// specialization does not resolve an inherited or overloaded lookup, or
/// turn a requirement-local parameter into an ordinary argument.
#[test]
fn member_constraints_need_concrete_origins() {
    use super::{first, key, meets, row};
    use kiln_driver::{AttributionUnknown, DependencyBound};

    parse(include_str!("bound_members.cpp"), true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let ast = fe.ast;
        let primary = |name| {
            let symbol = ast.symbols().get(name).unwrap();
            let id = ast
                .lookup_local(ast.tu, kiln_ast::names::DeclName::ident(symbol))
                .single()
                .unwrap();
            decl_identity_key(ast, fe.sm, id, None).unwrap()
        };
        let enabled = primary("enabled");
        let holder = primary("Holder");
        for member in ["Holder<int>::function", "Holder<int>::Holder"] {
            let entity = row(&tu, member);
            let pattern = ast.instantiated_from(entity.decl).unwrap();
            let origin = decl_identity_key(ast, fe.sm, pattern, None).unwrap();
            let owner = ast.semantic_parent(entity.decl).unwrap();
            let class = decl_identity_key(ast, fe.sm, owner, None).unwrap();
            let symbols = entity.symbols.as_ref().unwrap();
            assert!(!symbols.is_empty());
            for symbol in symbols {
                for required in [&*enabled, &*holder, &*origin, &*class] {
                    assert!(meets(symbol, required), "{member}: {}", symbol.name);
                }
            }
        }
        let target = key(&tu, "Good<int>::base");
        let mut seen = BTreeSet::new();
        for entity in tu.entities.iter().filter(|e| &*e.qualified_name == "inspect") {
            let symbol = &entity.symbols.as_ref().unwrap()[0];
            if symbol.name.contains("4Good") {
                assert!(meets(symbol, target));
                assert!(meets(symbol, &primary("Good")));
                seen.insert("good");
            } else {
                assert_eq!(
                    symbol.attribution.as_ref().unwrap_err(),
                    &AttributionUnknown::Unresolved
                );
                if symbol.name.contains("5Child") {
                    seen.insert("inherited");
                } else {
                    assert!(symbol.name.contains("5Ambig"));
                    seen.insert("overload");
                }
            }
        }
        assert_eq!(seen, BTreeSet::from(["good", "inherited", "overload"]));
        let local = first(&tu, "Local<Good<int>>::f");
        assert_eq!(local.attribution.as_ref().unwrap_err(), &AttributionUnknown::Unresolved);
        let mut held = 0;
        for u in tu.undetermined() {
            if matches!(&*tu.entities[u.entity].qualified_name, "inspect" | "Local<Good<int>>::f") {
                assert_eq!(u.original_keys, DependencyBound::Uncertified);
                assert_eq!(u.projected_keys, DependencyBound::Uncertified);
                held += 1;
            }
        }
        assert_eq!(held, 3);
    });
}
