//! WP-5356. A block extern follows the declaration containing its text,
//! even when the first enclosing function is a lambda specialization.
use super::{compare, dependency, first, key, parse, row};
use kiln_ast::names::DeclName;
use kiln_ast::{Ast, DeclId};
use kiln_driver::linkage_names::{DependencySites, SiteCause};
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DeclIdentityMoveError, DependencyBound,
    DependencyMatches, NamespaceRename, TuLinkage, attributed_linkage_names,
    attributed_linkage_names_after_move, decl_identity_key, linkage_names,
};
use std::sync::Mutex;

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };
const COUNTER: (&str, &str) = ("counter", "7counterE");

fn unit(ast: &Ast, ns: &str, name: &str) -> DeclId {
    let find = |owner, text| {
        let name = DeclName::ident(ast.symbols().get(text).unwrap());
        ast.lookup_local(owner, name).single().unwrap_or_else(|| panic!("missing {text}"))
    };
    find(find(ast.tu, ns), name)
}

fn implicit_edge(tu: &TuLinkage, name: &str, host: &[u8]) {
    let index = tu.entities.iter().position(|e| e.qualified_name.as_ref() == name).unwrap();
    let dep = dependency(first(tu, name), host);
    assert!(!dep.tag_conditional && dep.occurrences.is_empty(), "{dep:?}");
    assert_eq!(dep.sites, DependencySites::Incomplete(SiteCause::NotWritten));
    compare(tu, &[host]);
    // Auxiliary symbols in a default argument may have unknown attribution.
    // Each block symbol itself must be a known reverse match.
    let (DependencyMatches::Complete(rows) | DependencyMatches::Partial { dependents: rows, .. }) =
        tu.symbols_depending_on(&[host]);
    assert!(rows.contains(&(index, 0)), "no known match for {name}");
}

fn exact(src: &str, owner: &str, blocks: &[(&str, &str)]) {
    let keys = Mutex::new(Vec::new());
    parse(src, true, |fe| {
        let ast = fe.ast;
        let pre = attributed_linkage_names(fe, None);
        let mover = unit(ast, "legacy", owner);
        let host = decl_identity_key(ast, fe.sm, mover, None).unwrap();
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[mover], &[]).unwrap();
        let projected = attributed_linkage_names_after_move(fe, &plan);
        for &(name, suffix) in blocks {
            let d = row(&pre, name).decl;
            let hosts = DeclIdentityMove::block_extern_hosts(ast, d).unwrap();
            assert!(hosts.contains(&ast.entity_key(mover)), "{src}: {hosts:?}");
            // A class-template field also belongs to the enclosing class
            // specialization. No nested call operator is a selectable owner.
            for h in hosts {
                if h != ast.entity_key(mover) {
                    let (_, spec) = ast.spec_info(h).unwrap_or_else(|| panic!("{src}: {h:?}"));
                    assert_eq!(ast.entity_key(spec.template), ast.entity_key(mover), "{src}");
                }
            }
            assert_eq!(first(&pre, name).name.as_ref(), format!("_ZN6legacy{suffix}"));
            implicit_edge(&pre, name, &host);
            implicit_edge(&projected, name, &host);
            let projected_key = plan.entity_key(d).unwrap();
            assert_ne!(projected_key.as_ref(), key(&pre, name), "{src}");
            assert_eq!(projected_key.as_ref(), key(&projected, name), "{src}");
            keys.lock().unwrap().push((name, projected_key));
        }
    });
    parse(&src.replace("legacy", "acme"), true, |fe| {
        let overlay = linkage_names(fe, None);
        for &(name, suffix) in blocks {
            assert_eq!(first(&overlay, name).name.as_ref(), format!("_ZN4acme{suffix}"));
        }
        for (name, moved) in keys.lock().unwrap().iter() {
            assert_eq!(key(&overlay, name), moved.as_ref(), "{src}");
        }
    });
}

fn unknown(tu: &TuLinkage) {
    let index = tu.entities.iter().position(|e| e.qualified_name.as_ref() == "counter").unwrap();
    assert_eq!(first(tu, "counter").attribution, Err(AttributionUnknown::Identity));
    let u = tu.undetermined().iter().find(|u| u.entity == index && u.symbol == Some(0)).unwrap();
    assert_eq!(u.cause, AttributionUnknown::Identity);
    assert_eq!(u.original_keys, DependencyBound::Uncertified);
    assert_eq!(u.projected_keys, DependencyBound::Uncertified);
}

fn closed(src: &str, name: &str) {
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let target = row(&tu, "counter").decl;
        assert_eq!(first(&tu, "counter").name.as_ref(), "_ZN6legacy7counterE");
        unknown(&tu);
        assert!(DeclIdentityMove::block_extern_hosts(fe.ast, target).is_none(), "{src}");
        let owner = unit(fe.ast, "legacy", name);
        assert!(
            matches!(
                DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[owner], &[]),
                Err(DeclIdentityMoveError::Unkeyable(_))
            ),
            "{src}"
        );
    });
    parse(&src.replace("legacy", "acme"), true, |fe| {
        let overlay = linkage_names(fe, None);
        assert_eq!(first(&overlay, "counter").name.as_ref(), "_ZN4acme7counterE");
    });
}

/// T1. [expr.prim.lambda.closure], [temp.inst]. The unit is the variable
/// or function with the default argument, never `operator()<int>`.
#[test]
fn generic_lambdas_follow_the_unit() {
    for (src, owner) in [(P02, "v"), (P03, "g"), (P04, "v"), (P13, "v"), (P48, "v")] {
        exact(src, owner, &[COUNTER]);
    }
}

/// T2. [basic.link], [dcl.fct.default]. A local function declaration
/// cannot terminate the host walk for its own default argument.
#[test]
fn nested_block_function_defaults_follow_run() {
    exact(P05, "run", &[COUNTER, ("finish", "6finishEi")]);
    exact(P24, "run", &[COUNTER, ("inner", "5innerEi"), ("outer", "5outerEi")]);
}

/// T3 and T11. [temp.param]. A template parameter is not a movable unit,
/// including a default inside a member template.
#[test]
fn default_template_arguments_need_a_proven_owner() {
    for (src, owner) in [(P06, "f"), (P07, "f"), (P27, "B"), (P28, "vt"), (P26, "S")] {
        closed(src, owner);
    }
}

/// T4 and T5. The name follows the mangler's target namespace. A failed
/// proof in a disjoint namespace must not block projection of the mover.
#[test]
fn only_the_target_namespace_needs_a_host_proof() {
    for (src, mover, abi) in [(P62, "v", "_ZN5other7counterE"), (P40, "A", "_ZN4user7counterE")] {
        let unchanged = Mutex::new(Vec::new());
        parse(src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let target = row(&tu, "counter").decl;
            assert_eq!(first(&tu, "counter").name.as_ref(), abi);
            unknown(&tu);
            let d = unit(fe.ast, "legacy", mover);
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[d], &[]).unwrap();
            let projected = attributed_linkage_names_after_move(fe, &plan);
            assert_eq!(plan.entity_key(target).unwrap().as_ref(), key(&tu, "counter"));
            assert_eq!(key(&projected, "counter"), key(&tu, "counter"));
            unchanged.lock().unwrap().push(key(&tu, "counter").to_vec());
            if src == P62 {
                assert_ne!(key(&projected, "legacy::v"), key(&tu, "legacy::v"));
                assert!(first(&projected, "legacy::v").attribution.is_ok());
            } else {
                let call = unit(fe.ast, "user", "call");
                let rename = NamespaceRename { from: &["user"], to: &["acme"] };
                assert!(matches!(
                    DeclIdentityMove::new(fe.ast, fe.sm, rename, &[call], &[]),
                    Err(DeclIdentityMoveError::Unkeyable(_))
                ));
            }
        });
        parse(&src.replace("legacy", "acme"), true, |fe| {
            let overlay = linkage_names(fe, None);
            assert_eq!(first(&overlay, "counter").name.as_ref(), abi);
            assert!(unchanged.lock().unwrap().iter().all(|k| k == key(&overlay, "counter")));
        });
    }
    parse(&P40.replace("user", "acme"), true, |fe| {
        assert_eq!(first(&linkage_names(fe, None), "counter").name.as_ref(), "_ZN4acme7counterE");
    });
}

/// T6 and F5. The limit must hold in the reverse index as well as in
/// projection. An empty or partial list of hosts is not an answer.
#[test]
fn depth_exhaustion_closes_every_channel() {
    let nested = |n: usize| {
        format!(
            "namespace legacy {{ inline int run() {{ return {}[] {{ extern int counter; return counter; }}(){}; }} }} int call() {{ return legacy::run(); }}",
            "[] { return ".repeat(n - 1),
            "; }()".repeat(n - 1)
        )
    };
    exact(&nested(10), "run", &[COUNTER]);
    closed(&nested(30), "run");
}

/// T10. Non-template default arguments, base clauses, fields, concepts,
/// enumerators, aliases and return types all have ordinary owners.
#[test]
fn scope_level_owner_table() {
    for (src, owner) in [
        (P21, "v"),
        (P18, "S"),
        (P19, "S"),
        (P43, "S"),
        (P12, "C"),
        (P16, "E"),
        (P31, "A"),
        (P08, "f"),
    ] {
        exact(src, owner, &[COUNTER]);
    }
}

/// F6. [dcl.link]/4. Both compatibility levels follow the innermost
/// specification, as Clang 22 does. Clang 19 instead emitted bare counter.
#[test]
fn innermost_linkage_specification_controls_the_lambda() {
    exact(P20, "v", &[COUNTER]);
}

const P02: &str = "namespace legacy { inline int v = [](auto) { extern int counter; return counter; }(0); } int call() { return legacy::v; }";

const P03: &str = "namespace legacy { inline int g(int x = [](auto) { extern int counter; return counter; }(0)) { return x; } } int call() { return legacy::g(); }";

const P04: &str = "namespace legacy { inline int v = [](auto) { return [] { extern int counter; return counter; }(); }(0); } int call() { return legacy::v; }";

const P05: &str = "namespace legacy { inline int run() { int finish(int x = [] { extern int counter; return counter; }()); return finish(); } } int call() { return legacy::run(); }";

const P06: &str = "namespace legacy { template<class T = decltype([] { extern int counter; return counter; })> inline int f() { return T{}(); } } int call() { return legacy::f(); }";

const P07: &str = "namespace legacy { template<auto F = [] { extern int counter; return counter; }> inline int f() { return F(); } } int call() { return legacy::f(); }";

const P08: &str = "namespace legacy { inline auto f() -> decltype([] { extern int counter; return counter; }) { return {}; } } int call() { return legacy::f()(); }";

const P12: &str = "namespace legacy { template<class T> concept C = [] { extern int counter; return true; }(); template<C T> inline int f() { return 0; } } int call() { return legacy::f<int>(); }";

const P13: &str = "namespace legacy { inline int v = [](auto) { struct L { static int get() { extern int counter; return counter; } }; return L::get(); }(0); } int call() { return legacy::v; }";

const P16: &str = "namespace legacy { enum E { a = [] { extern int counter; return 1; }() }; } int call() { return legacy::a; }";

const P18: &str = "namespace legacy { struct S : decltype([] { extern int counter; return counter; }) {}; } int call() { return legacy::S{}(); }";

const P19: &str = "namespace legacy { struct S { int m = [] { extern int counter; return counter; }(); }; } int call() { return legacy::S{}.m; }";

const P20: &str = "extern \"C\" { namespace legacy { extern \"C++\" { inline int v = [] { extern int counter; return counter; }(); } } } int call() { return legacy::v; }";

const P21: &str = "namespace legacy { inline int v = [](int x = [] { extern int counter; return counter; }()) { return x; }(); } int call() { return legacy::v; }";

const P24: &str = "namespace legacy { inline int run() { int outer(int x = [] { int inner(int y = [] { extern int counter; return counter; }()); return inner(); }()); return outer(); } } int call() { return legacy::run(); }";

const P26: &str = "namespace legacy { struct S { template<class T = decltype([] { extern int counter; return counter; })> static int f() { return T{}(); } }; } int call() { return legacy::S::f(); }";

const P27: &str = "namespace legacy { template<class T = decltype([] { extern int counter; return counter; })> struct B { static int f() { return T{}(); } }; } int call() { return legacy::B<>::f(); }";

const P28: &str = "namespace legacy { template<class T = decltype([] { extern int counter; return counter; })> inline int vt = T{}(); } int call() { return legacy::vt<>; }";

const P31: &str = "namespace legacy { using A = decltype([] { extern int counter; return counter; }); } int call() { return legacy::A{}(); }";

const P40: &str = "namespace legacy { template<class T> using A = decltype([] { extern int counter; return counter; }); } namespace user { int call() { return legacy::A<int>{}(); } }";

const P43: &str = "namespace legacy { template<class T> struct S { T m = [] { extern int counter; return counter; }(); }; } namespace user { int call() { return legacy::S<int>{}.m; } }";

const P48: &str = "namespace legacy { inline auto v = [](auto) { extern int counter; return counter; }; } namespace user { int call() { return legacy::v(0); } }";

const P62: &str = "namespace other { template<class T = decltype([] { extern int counter; return counter; })> inline int f() { return T{}(); } } namespace legacy { inline int v = 1; } int call() { return other::f() + legacy::v; }";
