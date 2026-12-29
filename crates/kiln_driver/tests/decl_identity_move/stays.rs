//! WP-6903: exceptions to a namespace move ([namespace.def], [temp.spec]).

use super::{
    DeclIdentityMove, DeclIdentityMoveError as Error, DeclName, RENAME, decl_identity_key,
    holder_declarations, holder_world, lookup, parse, plain, scratch,
};
use kiln_ast::dump::AstNames;

#[test]
fn one_overload_stays_by_any_redeclaration() {
    let dir = scratch("move-stay-redecl");
    let text = "
namespace legacy { int f(char); int f(int); }
namespace legacy { int f(unsigned char); int f(char) { return 1; } }
";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let names = AstNames::for_keys(ast, fe.sm);
            let find =
                |s: &str| ast.decls.ids().filter(|&d| names.decl_key(d) == s).collect::<Vec<_>>();
            let [first, last] = find("legacy::f(char)")[..] else { panic!() };
            let [int] = find("legacy::f(int)")[..] else { panic!() };
            let [byte] = find("legacy::f(unsigned char)")[..] else { panic!() };
            for stay in [first, last] {
                let plan =
                    DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns], &[stay], &[]).unwrap();
                for d in [first, last] {
                    assert_eq!(plan.declaration_key(d).unwrap(), plain(fe, first));
                }
                for d in [int, byte] {
                    let wide = decl_identity_key(ast, fe.sm, d, Some(RENAME)).unwrap();
                    assert_ne!(plain(fe, d), wide);
                    assert_eq!(plan.declaration_key(d).unwrap(), wide);
                }
            }
            assert_eq!(
                DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns, first], &[last], &[])
                    .unwrap_err(),
                Error::ConflictingSelection(last)
            );
        });
    }
}

#[test]
fn a_staying_class_controls_members_and_its_use_in_a_moved_signature() {
    let dir = scratch("move-stay-class");
    let path = dir.join("test.cpp");
    let before = "
namespace legacy::pkg {
namespace detail { struct Keep; struct Keep { struct Tag {}; int read(); }; }
namespace { namespace access = detail; }
int use(access::Keep::Tag*);
void host() { extern int count; }
}
";
    let after = "
namespace legacy::pkg::detail { struct Keep { struct Tag {}; int read(); }; }
namespace acme::pkg {
namespace { namespace access = legacy::pkg::detail; }
int use(access::Keep::Tag*);
void host() { extern int count; }
}
";
    for compat in [22, 19] {
        let projected = parse(&path, before, compat, |fe| {
            let ast = fe.ast;
            let pkg = lookup(ast, lookup(ast, ast.tu, "legacy"), "pkg");
            let keep = lookup(ast, lookup(ast, pkg, "detail"), "Keep");
            let plan =
                DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[pkg], &[keep], &[]).unwrap();
            for d in [keep, lookup(ast, keep, "Tag"), lookup(ast, keep, "read")] {
                assert_eq!(plan.declaration_key(d).unwrap(), plain(fe, d));
            }
            let count = ast.decls.ids().find(|&d| ast.is_block_scope_extern(d)).unwrap();
            assert_eq!(
                plan.declaration_key(count).unwrap(),
                decl_identity_key(ast, fe.sm, count, Some(RENAME)).unwrap()
            );
            let use_fn = lookup(ast, pkg, "use");
            let key = plan.declaration_key(use_fn).unwrap();
            assert_ne!(key, plain(fe, use_fn));
            assert_ne!(key, decl_identity_key(ast, fe.sm, use_fn, Some(RENAME)).unwrap());
            key
        });
        parse(&path, after, compat, |fe| {
            let pkg = lookup(fe.ast, lookup(fe.ast, fe.ast.tu, "acme"), "pkg");
            assert_eq!(projected, plain(fe, lookup(fe.ast, pkg, "use")));
        });
    }
}

#[test]
fn template_stays_cover_specializations_and_retained_instances_are_explicit() {
    let dir = scratch("move-stay-template");
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), &holder_world("legacy"), compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let ids = holder_declarations(ast, "legacy");
            let [holder, primary, _, explicit, _, _, _, inner] = ids;
            let stays = [
                holder,
                lookup(ast, ns, "Stay"),
                lookup(ast, ns, "Base"),
                lookup(ast, ns, "Other"),
            ];
            let plan =
                DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns], &stays, &[]).unwrap();
            for d in ids {
                assert_eq!(plan.declaration_key(d).unwrap(), plain(fe, d));
            }
            let except = |stays: &[_], retained: &[_]| {
                DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns], stays, retained)
            };
            assert_eq!(
                except(&[explicit], &[]).unwrap_err(),
                Error::StayIsSpecialization(explicit)
            );
            let retained = except(&stays[1..], &[explicit]).unwrap();
            for d in [explicit, inner] {
                assert_eq!(retained.declaration_key(d).unwrap(), plain(fe, d));
            }
            assert_ne!(retained.declaration_key(primary).unwrap(), plain(fe, primary));
            assert_eq!(
                DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns, primary], &[holder], &[])
                    .unwrap_err(),
                Error::SpecializationWithoutTemplate(primary)
            );
        });
    }
}

#[test]
fn only_members_of_selected_named_namespaces_can_stay() {
    let dir = scratch("move-stay-invalid");
    let text = "
namespace legacy {
    void outside();
    namespace pkg {
        struct C { void member(); };
        namespace { namespace nested { void hidden(); } }
    }
}";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let pkg = lookup(ast, ns, "pkg");
        let class = lookup(ast, pkg, "C");
        let hidden = DeclName::ident(ast.symbols().get("hidden").unwrap());
        let hidden = ast.decls.ids().find(|&d| ast.decls.get(d).name() == hidden).unwrap();
        let refused =
            |d| DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[pkg], &[d], &[]).unwrap_err();
        for d in [lookup(ast, ns, "outside"), lookup(ast, class, "member")] {
            assert_eq!(refused(d), Error::InvalidStay(d));
        }
        assert_eq!(refused(hidden), Error::StayInUnnamedNamespace(hidden));
        assert_eq!(refused(pkg), Error::ConflictingSelection(pkg));
        assert_eq!(
            DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns, class], &[pkg], &[])
                .unwrap_err(),
            Error::ConflictingSelection(class)
        );
    });
}

#[test]
fn block_externs_follow_the_host_unless_a_stay_would_split_the_chain() {
    let dir = scratch("move-stay-block");
    let text = "namespace legacy { void run() { extern int data; } }";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let run = lookup(ast, ns, "run");
        let data = ast.decls.ids().find(|&d| ast.is_block_scope_extern(d)).unwrap();
        let plan = |stay| DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[ns], &[stay], &[]);
        assert_eq!(plan(run).unwrap().declaration_key(data).unwrap(), plain(fe, data));
        assert_eq!(plan(data).unwrap_err(), Error::ConflictingSelection(data));
    });
}

#[test]
fn a_friend_defined_in_a_class_cannot_stay_without_its_class() {
    let dir = scratch("move-stay-friends");
    let text = "
namespace legacy::pkg {
    struct S {
        friend int hid(S) { return 1; }
        template<class T> friend int gen(S, T) { return 2; }
        friend int outside(S);
        struct Inner { friend int nested(Inner) { return 3; } };
    };
    int outside(S) { return 4; }
    template<class T> struct C {
        friend int inside(C) { return 5; }
        template<class U> friend int both(C, U) { return 6; }
    };
}
int use(legacy::pkg::C<int> c) { return inside(c) + both(c, 0); }
";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let pkg = lookup(ast, ns, "pkg");
            let plan =
                |stays: &[_]| DeclIdentityMove::with_stays(ast, fe.sm, RENAME, &[pkg], stays, &[]);
            let named = |name: &str| {
                let id = DeclName::ident(ast.symbols().get(name).unwrap());
                ast.decls.ids().filter(move |&d| {
                    ast.decls.get(d).name() == id
                        && ast.spec_info(d).is_none()
                        && ast.decls.get(d).kind().is_function()
                })
            };
            for (name, class) in
                [("hid", "S"), ("gen", "S"), ("nested", "S"), ("inside", "C"), ("both", "C")]
            {
                let owner = lookup(ast, pkg, class);
                let friends = named(name).collect::<Vec<_>>();
                assert!(!friends.is_empty(), "{name}");
                for friend in friends {
                    assert_eq!(plan(&[friend]).unwrap_err(), Error::InvalidStay(friend), "{name}");
                    plan(&[friend, owner]).unwrap();
                    plan(&[owner, friend]).unwrap();
                }
            }
            // A declaration in the class and a definition in the
            // namespace do not bind this function to the class.
            let outside = named("outside").collect::<Vec<_>>();
            assert_eq!(outside.len(), 2);
            for d in outside {
                plan(&[d]).unwrap();
            }
        });
    }
}
