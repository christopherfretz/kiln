//! WP-5356. [basic.link]/6, [dcl.meaning.general], [dcl.link] and
//! spec/ast.md §18.12.9. A block declaration names a namespace entity
//! without making it visible to namespace lookup.

use super::{
    Ast, DeclId, DeclIdentityMove, DeclIdentityMoveError, DeclName, LookupKind, NsLookupResult,
    RENAME, decl_identity_key, lookup, parse, plain, scratch,
};
use kiln_driver::DestinationCollisionKind::OneEntity;
use kiln_driver::MergedEntity;

fn named(ast: &Ast, name: &str) -> Vec<DeclId> {
    let name = DeclName::ident(ast.symbols().get(name).unwrap());
    ast.decls.ids().filter(|&d| ast.decls.get(d).name() == name).collect()
}

#[test]
fn declaration_order_and_enclosing_function_do_not_enter_the_key() {
    let dir = scratch("block-extern-keys");
    let path = dir.join("test.cpp");
    let source = r"
namespace legacy {
    void early(int);
    struct Host {
        void run() {
            { void early(int); void late(long); extern int count; }
            int automatic; static int local;
        }
    };
    void late(long);
    extern int count;
    void peer() { [] { void late(long); extern int count; void from_lambda(); }(); }
    void from_lambda();
}
namespace { void caller() { void hidden(); extern int internal; } }
";
    for compat in [19, 22] {
        let projected = parse(&path, source, compat, |fe| {
            let ast = fe.ast;
            for name in ["automatic", "local", "hidden", "internal"] {
                let [d] = named(ast, name)[..] else { panic!("{name}") };
                assert!(decl_identity_key(ast, fe.sm, d, None).is_none(), "{name}");
            }
            let legacy = lookup(ast, ast.tu, "legacy");
            let wide = DeclIdentityMove::new(ast, fe.sm, RENAME, &[legacy], &[]).unwrap();
            ["early", "late", "count", "from_lambda"].map(|name| {
                let ns = lookup(ast, legacy, name);
                assert!(matches!(
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[]),
                    Err(DeclIdentityMoveError::ConflictingSelection(_))
                ));
                let key = decl_identity_key(ast, fe.sm, ns, Some(RENAME)).unwrap();
                assert_ne!(plain(fe, ns), key);
                let decls = named(ast, name);
                assert_eq!(decls.len(), if matches!(name, "late" | "count") { 3 } else { 2 });
                for d in decls {
                    assert_eq!(plain(fe, d), plain(fe, ns));
                    assert_eq!(wide.declaration_key(d).unwrap(), key);
                }
                key
            })
        });
        parse(
            &path,
            "namespace acme { void early(int); void late(long); extern int count; void from_lambda(); }",
            compat,
            |fe| {
                let acme = lookup(fe.ast, fe.ast.tu, "acme");
                assert_eq!(
                    projected,
                    ["early", "late", "count", "from_lambda"]
                        .map(|name| plain(fe, lookup(fe.ast, acme, name)))
                );
            },
        );
    }
}

#[test]
fn block_only_overloads_occupy_identities_without_lookup_bindings() {
    let dir = scratch("block-extern-destination");
    let path = dir.join("test.cpp");
    let src = "namespace legacy { void host() { void use(int); } }
               namespace acme { void caller() { void use(long); } }";
    for compat in [19, 22] {
        for clash in [false, true] {
            let text = if clash { src.replace("long", "int") } else { src.to_owned() };
            parse(&path, &text, compat, |fe| {
                let ast = fe.ast;
                let [source, dest] = named(ast, "use")[..] else { panic!() };
                let host = lookup(ast, lookup(ast, ast.tu, "legacy"), "host");
                let result = DeclIdentityMove::new(ast, fe.sm, RENAME, &[host], &[]);
                if clash {
                    assert_eq!(
                        result.unwrap_err(),
                        DeclIdentityMoveError::DestinationCollision {
                            incoming: source,
                            existing: dest,
                            kind: OneEntity(MergedEntity::Function),
                        }
                    );
                } else {
                    let projected = result.unwrap().entity_key(source).unwrap();
                    assert_ne!(projected, plain(fe, source));
                    assert_ne!(projected, plain(fe, dest));
                    assert_eq!(
                        projected,
                        decl_identity_key(ast, fe.sm, source, Some(RENAME)).unwrap()
                    );
                }
                for name in ["legacy", "acme"] {
                    let ns = lookup(ast, ast.tu, name);
                    assert!(matches!(
                        ast.lookup_ns_qualified_name(ns, "use", LookupKind::All),
                        NsLookupResult::NotFound
                    ));
                }
            });
        }
    }
}

#[test]
fn concrete_block_signatures_and_c_name_domains_survive_projection() {
    let dir = scratch("block-extern-substitution");
    let path = dir.join("test.cpp");
    let source = r#"
namespace legacy { struct Item {}; }
namespace client {
    template<class T> void run(T x) { void send(T); send(x); }
    template void run(legacy::Item);
    extern "C" { void bridge() { void hook(); } }
}
"#;
    for compat in [19, 22] {
        let before = parse(&path, source, compat, |fe| {
            let ast = fe.ast;
            let item = lookup(ast, lookup(ast, ast.tu, "legacy"), "Item");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[item], &[]).unwrap();
            let send = named(ast, "send")
                .into_iter()
                .find(|&d| !ast.types.is_dependent(ast.decls.get(d).ty().unwrap()))
                .unwrap();
            let projected = plan.entity_key(send).unwrap();
            assert_ne!(plain(fe, send), projected);
            assert_eq!(decl_identity_key(ast, fe.sm, send, Some(RENAME)).unwrap(), projected);
            (projected, plain(fe, named(ast, "hook")[0]))
        });
        let after = r#"namespace acme { struct Item {}; }
            namespace client { void send(acme::Item); }
            extern "C" void hook();"#;
        parse(&path, after, compat, |fe| {
            assert_eq!(
                before,
                (plain(fe, named(fe.ast, "send")[0]), plain(fe, named(fe.ast, "hook")[0]))
            );
        });
    }
}

/// [basic.link]/6. Even without a visible namespace declaration the two
/// block declarations target one entity. A single-host move splits it.
#[test]
fn block_only_redeclarations_require_consistent_hosts() {
    let dir = scratch("block-extern-hosts");
    let path = dir.join("test.cpp");
    let src = "namespace legacy {
        void left() { void finish(); extern int count; }
        void right() { void finish(); extern int count; }
    }";
    for compat in [19, 22] {
        parse(&path, src, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let both = [lookup(ast, ns, "left"), lookup(ast, ns, "right")];
            for host in both {
                assert!(matches!(
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &[host], &[]),
                    Err(DeclIdentityMoveError::ConflictingSelection(_))
                ));
            }
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &both, &[]).unwrap();
            for name in ["finish", "count"] {
                for d in named(ast, name) {
                    assert_eq!(
                        plan.entity_key(d).unwrap(),
                        decl_identity_key(ast, fe.sm, d, Some(RENAME)).unwrap()
                    );
                }
            }
        });
    }
}
