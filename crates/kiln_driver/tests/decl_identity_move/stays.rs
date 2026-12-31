//! WP-6903: exceptions to a namespace move ([namespace.def], [temp.spec]).

use super::{
    DeclIdentityMove, DeclIdentityMoveError as Error, DeclName, FrontEnd, RENAME,
    decl_identity_key, holder_declarations, holder_world, lookup, parse, plain, scratch,
};
use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_driver::DestinationCollisionKind::Clash;

/// Apply the property to every successful selection in this file. The
/// first owner is the placement parent. A namespace permits exceptions,
/// and an explicitly listed friend can be placed independently.
fn checked<'a>(
    fe: &'a FrontEnd<'_, '_>,
    moved: &[DeclId],
    stays: &[DeclId],
    retained: &[DeclId],
) -> Result<DeclIdentityMove<'a>, Error> {
    let ast = fe.ast;
    let plan = super::with_stays_checked(fe, RENAME, moved, stays, retained)?;
    // In these programs the first namespace component in a key is the
    // declaration's own. Later components can belong to signature types
    // on the other side. Local and unnamed entities can lack a key.
    let side = |d| {
        let original = decl_identity_key(ast, fe.sm, d, None)?;
        let pos = original.windows(b"legacy".len()).position(|s| s == b"legacy")?;
        let key = plan.declaration_key(d).unwrap();
        if key[pos..].starts_with(b"legacy") {
            Some(false)
        } else {
            assert!(key[pos..].starts_with(b"acme"), "{d:?}");
            Some(true)
        }
    };
    let canonical = |id| ast.entity_key(ast.described_template(id).unwrap_or(id));
    for d in ast.decls.ids() {
        let Some(owners) = DeclIdentityMove::owners_of(ast, d) else { continue };
        let owner = owners[0];
        if matches!(ast.decls.get(owner).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            || retained.iter().chain(moved).chain(stays).any(|&r| canonical(d) == canonical(r))
        {
            continue;
        }
        if let (Some(a), Some(b)) = (side(d), side(owner)) {
            assert_eq!(a, b, "{d:?} split from {owner:?}, stays {stays:?}");
        }
    }
    Ok(plan)
}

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
                let plan = checked(fe, &[ns], &[stay], &[]).unwrap();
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
                checked(fe, &[ns, first], &[last], &[]).unwrap_err(),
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
            let plan = checked(fe, &[pkg], &[keep], &[]).unwrap();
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
            let plan = checked(fe, &[ns], &stays, &[]).unwrap();
            for d in ids {
                assert_eq!(plan.declaration_key(d).unwrap(), plain(fe, d));
            }
            let except = |stays: &[_], retained: &[_]| checked(fe, &[ns], stays, retained);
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
                checked(fe, &[ns, primary], &[holder], &[]).unwrap_err(),
                Error::SpecializationWithoutTemplate(primary)
            );
        });
    }
}

#[test]
fn only_namespace_members_below_a_selected_namespace_can_stay() {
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
        let refused = |d| checked(fe, &[pkg], &[d], &[]).unwrap_err();
        for d in [lookup(ast, ns, "outside"), lookup(ast, class, "member")] {
            assert_eq!(refused(d), Error::InvalidStay(d));
        }
        let plan = checked(fe, &[pkg], &[hidden], &[]).unwrap();
        assert_eq!(plan.declaration_key(hidden), Err(Error::Unkeyable(hidden)));
        assert_eq!(checked(fe, &[hidden], &[], &[]).unwrap_err(), Error::InvalidSelection(hidden));
        assert_eq!(refused(pkg), Error::ConflictingSelection(pkg));
        assert_eq!(
            checked(fe, &[ns, class], &[pkg], &[]).unwrap_err(),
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
        let plan = |stay| checked(fe, &[ns], &[stay], &[]);
        assert_eq!(plan(run).unwrap().declaration_key(data).unwrap(), plain(fe, data));
        assert_eq!(plan(data).unwrap_err(), Error::ConflictingSelection(data));
    });
}

#[test]
fn only_an_unnamed_stay_starts_the_unnamed_block_check() {
    let dir = scratch("move-unnamed-whole");
    let cases = [
        (
            r#"extern "C" int shared();"#,
            r#"extern "C" int shared(); int h() { int shared(); return shared(); }"#,
        ),
        (r#"extern "C" int cv;"#, r#"extern "C" int cv; int h() { extern int cv; return cv; }"#),
        ("", "static_assert([] { int g(); return true; }());"),
        ("", "template<int N = [] { int g(); return 1; }()> int t() { return N; }"),
        ("", "struct alignas([] { int g(); return 8; }()) S {};"),
    ];
    for compat in [22, 19] {
        for (global, body) in cases {
            let text = format!(
                "{global} namespace legacy {{ void keep(); namespace {{ int other(); {body} }} }}"
            );
            parse(&dir.join("test.cpp"), &text, compat, |fe| {
                let ast = fe.ast;
                let ns = lookup(ast, ast.tu, "legacy");
                let block = ast.decls.ids().find(|&d| ast.is_block_scope_extern(d)).unwrap();
                let plan = |stays: &[_]| checked(fe, &[ns], stays, &[]);
                let expected = if global.is_empty() {
                    Error::Unkeyable(block)
                } else {
                    Error::ConflictingSelection(ast.entity_key(block))
                };
                let unnamed = ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).unwrap();
                assert_eq!(plan(&[lookup(ast, unnamed, "other")]).unwrap_err(), expected, "{text}");
                plan(&[lookup(ast, ns, "keep")]).unwrap();
                plan(&[]).unwrap_or_else(|e| panic!("{text} at {compat}: {e:?}"));
            });
        }
    }
}

#[test]
fn block_externs_in_an_unnamed_namespace_cannot_split_from_their_chain() {
    let dir = scratch("move-stay-unnamed-block");
    // Stay the first declaration's owner or the second one's. In the
    // two-block case neither host contains a namespace-scope declaration.
    let cases = [
        ("g", "int g() { return 1; } int h() { int g(); return g(); }"),
        ("g", "int g = 1; int h() { extern int g; return g; }"),
        ("a", "int a() { int g(); return g(); } int h() { int g(); return g(); }"),
        ("g", "int g(); struct h { int m() { int g(); return g(); } };"),
        ("g", "int g(); template<class T> int h() { int g(); return g(); }"),
        ("g", "int g(); int h() { return [] { int g(); return g(); }(); }"),
        ("g", "int g(); int h(int n = [] { int g(); return g(); }());"),
        ("g", "int g(); struct h { int n = [] { int g(); return g(); }(); };"),
        ("g", "int g(); int h() { int g(); struct L { friend int g(); }; return g(); }"),
    ];
    for compat in [22, 19] {
        for (first, body) in cases {
            for text in [
                format!("namespace legacy {{ namespace {{ {body} }} }}"),
                format!("namespace legacy {{ inline namespace v {{ namespace {{ {body} }} }} }}"),
            ] {
                parse(&dir.join("test.cpp"), &text, compat, |fe| {
                    let ast = fe.ast;
                    let ns = lookup(ast, ast.tu, "legacy");
                    let unnamed = ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).unwrap();
                    let a = lookup(ast, unnamed, first);
                    let h = lookup(ast, unnamed, "h");
                    let block = ast.decls.ids().find(|&d| ast.is_block_scope_extern(d)).unwrap();
                    let plan = |stays: &[_]| checked(fe, &[ns], stays, &[]);
                    for stay in [a, h] {
                        assert_eq!(
                            plan(&[stay]).unwrap_err(),
                            Error::ConflictingSelection(ast.entity_key(block)),
                            "{text}, stay {stay:?}"
                        );
                    }
                    plan(&[]).unwrap();
                    plan(&[unnamed]).unwrap();
                    plan(&[a, h]).unwrap();
                });
            }
        }
    }
}

#[test]
fn a_block_using_is_not_a_redeclaration_and_unrelated_blocks_do_not_move() {
    let dir = scratch("move-stay-unnamed-using");
    let text = "
namespace legacy { namespace {
    int g() { return 1; }
    int h() { using legacy::g; return g(); }
} }
namespace other { namespace {
    int g() { return 2; }
    int h() { int g(); return g(); }
} }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let unnamed = ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).unwrap();
            assert_eq!(ast.decls.ids().filter(|&d| ast.is_block_scope_extern(d)).count(), 1);
            for name in ["g", "h"] {
                checked(fe, &[ns], &[lookup(ast, unnamed, name)], &[]).unwrap();
            }
        });
    }
}

#[test]
fn a_friend_has_separate_placement_only_outside_templated_classes() {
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
            let plan = |stays: &[_]| checked(fe, &[pkg], stays, &[]);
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
                    if class == "C" {
                        bound(fe, pkg, owner, friend);
                    } else {
                        let separate = plan(&[friend]).unwrap();
                        assert_eq!(separate.declaration_key(owner).unwrap(), renamed(fe, owner));
                        assert_ne!(separate.declaration_key(friend).unwrap(), renamed(fe, friend));
                    }
                    plan(&[friend, owner]).unwrap();
                    plan(&[owner, friend]).unwrap();
                }
            }
            let inner = lookup(ast, lookup(ast, pkg, "S"), "Inner");
            assert_eq!(plan(&[inner]).unwrap_err(), Error::InvalidStay(inner));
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

#[test]
fn defaulted_and_deleted_friends_follow_the_class_before_any_use() {
    let dir = scratch("move-stay-defaulted");
    let path = dir.join("test.cpp");
    let text = "namespace legacy::pkg {
        struct S {
            int x;
            friend bool operator==(const S&, const S&) = default;
            friend int del(S) = delete;
            int read() const;
            static int value;
        };
        int S::read() const { return x; }
        int S::value = 1;
    }";
    for compat in [22, 19] {
        for call in ["", "bool use(legacy::pkg::S a) { return a == a; }"] {
            let program = format!("{text}{call}");
            let keys = |fe: &FrontEnd<'_, '_>, ns: &str| {
                let ast = fe.ast;
                let pkg = lookup(ast, lookup(ast, ast.tu, ns), "pkg");
                let class = lookup(ast, pkg, "S");
                let friends: Vec<_> = ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        ast.decls.get(d).kind() == DeclKind::Function
                            && ast.decls.lexical_ctx(d) == Some(class)
                    })
                    .collect();
                assert_eq!(friends.len(), 2);
                if ns == "acme" {
                    return friends.into_iter().map(|d| plain(fe, d)).collect::<Vec<_>>();
                }
                let stay = |stays: &[_]| checked(fe, &[pkg], stays, &[]);
                let kept = stay(&[class]).unwrap();
                let moved = DeclIdentityMove::new(ast, fe.sm, RENAME, &[class], &[]).unwrap();
                for &d in &friends {
                    let separate = stay(&[d]).unwrap();
                    assert_eq!(separate.declaration_key(class).unwrap(), renamed(fe, class));
                    assert_ne!(separate.declaration_key(d).unwrap(), renamed(fe, d));
                    for plan in [&kept, &stay(&[class, d]).unwrap(), &stay(&[d, class]).unwrap()] {
                        assert_eq!(plan.declaration_key(d).unwrap(), plain(fe, d));
                    }
                }
                friends.into_iter().map(|d| moved.declaration_key(d).unwrap()).collect()
            };
            let projected = parse(&path, &program, compat, |fe| keys(fe, "legacy"));
            let after = program.replace("legacy", "acme");
            assert_eq!(projected, parse(&path, &after, compat, |fe| keys(fe, "acme")));
        }
    }
}

#[test]
fn guides_follow_the_class_template() {
    let dir = scratch("move-stay-guides");
    let text = "namespace legacy::pkg {
        template<class T> struct W { W(T); };
        W(int) -> W<long>;
        template<class T> W(T*) -> W<T>;
        template<class T> struct C { friend bool operator==(const C&, const C&) = default; };
    }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let pkg = lookup(ast, lookup(ast, ast.tu, "legacy"), "pkg");
            let stay = |stays: &[_]| checked(fe, &[pkg], stays, &[]);
            let w = lookup(ast, pkg, "W");
            let c = lookup(ast, pkg, "C");
            let mut guides = 0;
            let mut friends = 0;
            for d in ast.decls.ids() {
                let node = ast.decls.get(d);
                let owner = match node.kind() {
                    DeclKind::CXXDeductionGuide => {
                        guides += 1;
                        w
                    }
                    DeclKind::Function => {
                        friends += 1;
                        c
                    }
                    _ => continue,
                };
                bound(fe, pkg, owner, d);
                for kept in [stay(&[owner]), stay(&[owner, d]), stay(&[d, owner])] {
                    assert_eq!(kept.unwrap().declaration_key(d).unwrap(), plain(fe, d));
                }
            }
            assert!(guides >= 2);
            assert_eq!(friends, 1);
        });
    }
}

fn renamed(fe: &FrontEnd<'_, '_>, d: DeclId) -> Box<[u8]> {
    decl_identity_key(fe.ast, fe.sm, d, Some(RENAME)).unwrap()
}

fn bound(fe: &FrontEnd<'_, '_>, ns: DeclId, owner: DeclId, d: DeclId) {
    let moved = checked(fe, &[ns], &[d], &[]).unwrap();
    assert_eq!(moved.declaration_key(d).unwrap(), renamed(fe, d));
    let alone = checked(fe, &[d], &[], &[]).unwrap();
    let empty = checked(fe, &[], &[], &[]).unwrap();
    for id in fe.ast.decls.ids() {
        assert_eq!(alone.declaration_key(id), empty.declaration_key(id));
    }
    let kept = checked(fe, &[ns, d], &[owner], &[]).unwrap();
    assert_eq!(kept.declaration_key(d).unwrap(), plain(fe, d));
    let together = checked(fe, &[owner], &[], &[]).unwrap();
    assert_eq!(together.declaration_key(d).unwrap(), renamed(fe, d));
}

#[test]
fn a_friend_declaration_only_is_independent_of_its_host() {
    let dir = scratch("move-stay-friend-decl");
    let text = "namespace legacy::pkg {
        struct S { friend class Other; friend int read(S); };
        struct Other {};
        int read(S) { return 1; }
        template<class T> struct C {
            friend bool operator==(const C&, const C&) = default;
            friend void del(C) = delete;
        };
        C<int> object;
    }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let pkg = lookup(ast, lookup(ast, ast.tu, "legacy"), "pkg");
            let stay = |stays: &[_]| checked(fe, &[pkg], stays, &[]);
            let c = lookup(ast, pkg, "C");
            let kept = stay(&[c]).unwrap();
            let mut count = 0;
            for d in ast.decls.ids().filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.lexical_ctx(d).is_some_and(|p| ast.spec_info(p).is_some())
            }) {
                count += 1;
                bound(fe, pkg, c, d);
                assert_eq!(kept.declaration_key(d).unwrap(), plain(fe, d));
            }
            assert_eq!(count, 2);
            for name in ["Other", "read"] {
                let d = lookup(ast, pkg, name);
                let alone = stay(&[d]).unwrap();
                let class = stay(&[lookup(ast, pkg, "S")]).unwrap();
                assert_ne!(alone.declaration_key(d).unwrap(), class.declaration_key(d).unwrap());
            }
        });
    }
}

fn named_decl(fe: &FrontEnd<'_, '_>, kind: DeclKind, name: &str) -> DeclId {
    let ast = fe.ast;
    let id = DeclName::ident(ast.symbols().get(name).unwrap());
    ast.decls
        .ids()
        .find(|&d| {
            let n = ast.decls.get(d);
            n.kind() == kind && n.name() == id
        })
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

#[test]
fn a_listed_friend_and_its_block_name_match_a_separate_definition() {
    let dir = scratch("move-lift-friend");
    let path = dir.join("test.cpp");
    let before = "namespace legacy { struct S {
        friend int get(S) { extern int counter; return counter; }
        template<class T> friend int gen(S, T) { return 2; }
        friend int del(S) = delete;
        friend bool operator==(const S&, const S&) = default;
    }; }";
    let lifted = "namespace cls { struct S; }
        namespace fnspace { bool operator==(const cls::S&, const cls::S&); }
        namespace cls { struct S { friend bool fnspace::operator==(const S&, const S&); }; }
        namespace fnspace {
            int get(cls::S) { extern int counter; return counter; }
            template<class T> int gen(cls::S, T) { return 2; }
            int del(cls::S) = delete;
            bool operator==(const cls::S&, const cls::S&) = default;
        }";
    let ids = |fe: &FrontEnd<'_, '_>| {
        let ast = fe.ast;
        let op = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && AstNames::for_keys(ast, fe.sm).decl_key(d).contains("operator==")
            })
            .unwrap();
        [
            named_decl(fe, DeclKind::Function, "get"),
            named_decl(fe, DeclKind::FunctionTemplate, "gen"),
            named_decl(fe, DeclKind::Function, "del"),
            op,
            named_decl(fe, DeclKind::Var, "counter"),
            named_decl(fe, DeclKind::CXXRecord, "S"),
        ]
    };
    for compat in [22, 19] {
        for stay in [false, true] {
            let (class_ns, function_ns) =
                if stay { ("acme", "legacy") } else { ("legacy", "acme") };
            let after = lifted.replace("cls", class_ns).replace("fnspace", function_ns);
            let expected = parse(&path, &after, compat, |fe| ids(fe).map(|d| plain(fe, d)));
            parse(&path, before, compat, |fe| {
                let ns = lookup(fe.ast, fe.ast.tu, "legacy");
                let all = ids(fe);
                let [get, _, _, _, counter, class] = all;
                for i in 0..4 {
                    let d = all[i];
                    let plan = if stay {
                        checked(fe, &[ns], &[d], &[])
                    } else {
                        checked(fe, &[d], &[], &[])
                    };
                    let plan = plan.unwrap();
                    assert_eq!(plan.declaration_key(d).unwrap(), expected[i], "{d:?}");
                    assert_eq!(plan.declaration_key(class).unwrap(), expected[5]);
                    if d == get {
                        assert_eq!(plan.declaration_key(counter).unwrap(), expected[4]);
                        if !stay {
                            let both = checked(fe, &[ns, get], &[class], &[]).unwrap();
                            assert_eq!(both.declaration_key(get).unwrap(), expected[0]);
                            assert_eq!(both.declaration_key(counter).unwrap(), expected[4]);
                        }
                    }
                }
                for stays in [&[class][..], &[get, class], &[class, get]] {
                    let plan = checked(fe, &[ns], stays, &[]).unwrap();
                    for id in all {
                        assert_eq!(plan.declaration_key(id).unwrap(), plain(fe, id));
                    }
                }
                assert_eq!(
                    checked(fe, &[ns, get], &[get], &[]).unwrap_err(),
                    Error::ConflictingSelection(get)
                );
            });
        }
    }
}

#[test]
fn an_uncalled_friend_still_belongs_to_the_instantiated_class() {
    let dir = scratch("move-uncalled");
    let text = "namespace legacy { template<class T> struct C {
        friend int inside(C) { return 5; }
        template<class U> friend int both(C, U) { return 6; }
    }; C<int> object; }";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let c = lookup(ast, ns, "C");
        let mut n = 0;
        for d in ast.decls.ids().filter(|&d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
        }) {
            bound(fe, ns, c, d);
            if ast.instantiated_from(d).is_some() {
                n += 1;
            }
        }
        assert_eq!(n, 3);
    });
}

// These entities can lack cross-unit keys. Conflicts expose membership
// of the two selection sets even when there is no key to compare.
fn same_declaration(fe: &FrontEnd<'_, '_>, parts: &[DeclId]) {
    let ns = lookup(fe.ast, fe.ast.tu, "legacy");
    for &a in parts {
        DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &[a], &[]).unwrap();
        checked(fe, &[ns], &[a], &[]).unwrap();
        for &b in parts {
            assert_eq!(
                checked(fe, &[ns, b], &[a], &[]).unwrap_err(),
                Error::ConflictingSelection(a)
            );
        }
    }
}

#[test]
fn each_binding_names_the_declaration_and_checks_every_destination_name() {
    let dir = scratch("move-binding");
    let text =
        "namespace legacy::pkg { struct P { int x; int y; }; P source{1,2}; auto [a,b]=source; }";
    for prefix in ["", "namespace acme::pkg { int a; }"] {
        parse(&dir.join("test.cpp"), &format!("{prefix}{text}"), 22, |fe| {
            let ast = fe.ast;
            let a = named_decl(fe, DeclKind::Binding, "a");
            let b = named_decl(fe, DeclKind::Binding, "b");
            let parts = [a, b, ast.decls.binding_decomp(a).unwrap()];
            if prefix.is_empty() {
                same_declaration(fe, &parts);
            } else {
                let existing = named_decl(fe, DeclKind::Var, "a");
                for d in parts {
                    assert_eq!(
                        checked(fe, &[d], &[], &[]).unwrap_err(),
                        Error::DestinationCollision { incoming: a, existing, kind: Clash }
                    );
                }
            }
        });
    }
}

#[test]
fn tuple_holding_variables_are_part_of_the_decomposition() {
    let dir = scratch("move-tuple");
    for get in [
        "struct T { int v; template<unsigned long> int get() const { return v; } };",
        "struct T { int v; }; template<unsigned long> int get(T t) { return t.v; }",
    ] {
        let text="namespace std { template<class> struct tuple_size;
                template<unsigned long,class> struct tuple_element; }
            namespace legacy { GET }
            namespace std { template<> struct tuple_size<legacy::T> { static constexpr int value=1; };
                template<> struct tuple_element<0,legacy::T> { using type=int; }; }
            namespace legacy { inline T t{1}; auto [m]=t; }".replace("GET",get);
        parse(&dir.join("test.cpp"), &text, 22, |fe| {
            let ast = fe.ast;
            let m = named_decl(fe, DeclKind::Binding, "m");
            let var = ast.decls.binding_var(m).unwrap();
            let decomp = ast.decls.binding_decomp(m).unwrap();
            assert_eq!(DeclIdentityMove::owners_of(ast, var).unwrap()[0], decomp);
            same_declaration(fe, &[m, var, decomp]);
            let mut list = vec![
                m,
                named_decl(fe, DeclKind::CXXRecord, "T"),
                named_decl(fe, DeclKind::Var, "t"),
            ];
            if get.contains("get(T") {
                list.push(named_decl(fe, DeclKind::FunctionTemplate, "get"));
            }
            checked(fe, &list, &[], &[]).unwrap();
        });
    }
}

#[test]
fn an_injected_name_selects_the_namespace_union_through_its_object() {
    let dir = scratch("move-injected");
    for (data, a, b) in
        [("int i; float g;", "i", "g"), ("struct {int x; int y;}; long all;", "x", "all")]
    {
        let text = format!("namespace legacy {{ static union {{ {data} }}; }}");
        parse(&dir.join("test.cpp"), &text, 22, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let first = lookup(ast, ns, a);
            let last = lookup(ast, ns, b);
            let object = ast.lists.at::<DeclId>(ast.indirect_field_chain(first), 0).unwrap();
            let tag = ast.types.as_record(ast.decls.get(object).ty().unwrap()).unwrap();
            assert_eq!(DeclIdentityMove::owners_of(ast, first).unwrap()[0], object);
            assert_eq!(DeclIdentityMove::owners_of(ast, object).unwrap()[0], tag);
            same_declaration(fe, &[first, last, object, tag]);
            let leaf = ast.indirect_field_leaf(first).unwrap();
            assert_eq!(
                checked(fe, &[first, leaf], &[], &[]).unwrap_err(),
                Error::InvalidSelection(leaf)
            );
        });
    }
    let text = "namespace acme { int g; } namespace legacy { static union { int i; float g; }; }";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let existing = lookup(ast, lookup(ast, ast.tu, "acme"), "g");
        let incoming = lookup(ast, ns, "g");
        let i = lookup(ast, ns, "i");
        assert_eq!(
            checked(fe, &[i], &[], &[]).unwrap_err(),
            Error::DestinationCollision { incoming, existing, kind: Clash }
        );
    });
}

#[test]
fn guides_and_friends_in_an_inline_namespace_keep_their_placement_rules() {
    let dir = scratch("move-inline");
    let text = "namespace legacy { inline namespace v1 {
        template<class T> struct W { W(T); }; W(int) -> W<long>;
        struct S { friend int hid(S) { return 1; } }; W w(1); int f(){return 1;}
    } }";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let inner = lookup(ast, ns, "v1");
        let class = lookup(ast, inner, "S");
        let hid = named_decl(fe, DeclKind::Function, "hid");
        let w = lookup(ast, inner, "W");
        let f = lookup(ast, inner, "f");
        let kept = checked(fe, &[ns], &[class], &[]).unwrap();
        assert_eq!(kept.declaration_key(hid).unwrap(), plain(fe, hid));
        let separate = checked(fe, &[ns], &[hid], &[]).unwrap();
        assert_eq!(separate.declaration_key(class).unwrap(), renamed(fe, class));
        assert_ne!(separate.declaration_key(hid).unwrap(), renamed(fe, hid));
        let mut implicit = 0;
        for d in ast.decls.ids().filter(|&d| {
            matches!(
                ast.names.view(ast.decls.get(d).name()),
                kiln_ast::names::DeclNameView::DeductionGuide(_)
            ) && ast.spec_info(d).is_none()
        }) {
            bound(fe, ns, w, d);
            if ast.decls.get(d).kind() == DeclKind::FunctionTemplate {
                let with = checked(fe, &[f, d], &[], &[]).unwrap();
                let without = checked(fe, &[f], &[], &[]).unwrap();
                for id in ast.decls.ids() {
                    assert_eq!(with.declaration_key(id), without.declaration_key(id));
                }
                implicit += 1;
            }
        }
        assert!(implicit > 0);
    });
}

#[test]
fn an_explicit_specialization_still_requires_its_template() {
    let dir = scratch("move-explicit");
    let text = "namespace legacy { template<class T> struct W {}; }
        template<> struct legacy::W<int> { int k; };";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let w = lookup(ast, ns, "W");
        let k = named_decl(fe, DeclKind::Field, "k");
        let instance = ast.semantic_parent(k).unwrap();
        let moved = checked(fe, &[w], &[], &[]).unwrap();
        for id in [instance, k] {
            assert_eq!(moved.declaration_key(id).unwrap(), renamed(fe, id));
        }
        assert_eq!(
            checked(fe, &[instance], &[], &[]).unwrap_err(),
            Error::SpecializationWithoutTemplate(instance)
        );
        assert_eq!(
            checked(fe, &[ns], &[instance], &[]).unwrap_err(),
            Error::StayIsSpecialization(instance)
        );
    });
}

fn whole_namespace(friend: &str, caller: &str) {
    use kiln_driver::outcome::{OutcomeMap, RowVerdict, compare, unit_outcome};
    let dir = scratch("move-whole-friends");
    let path = dir.join("test.cpp");
    // Keep inline same live even when the walker skips unreferenced
    // inline definitions.
    let root = if caller == "same" { "auto address() { return &same; }" } else { "" };
    let before = format!("namespace legacy {{ {friend} {root} }}");
    let after = before.replace("legacy", "acme");
    for compat in [22, 19] {
        let read = |fe: &FrontEnd<'_, '_>, old: bool| {
            let ns = lookup(fe.ast, fe.ast.tu, if old { "legacy" } else { "acme" });
            let out = if old {
                let plan = super::with_stays_checked(fe, RENAME, &[ns], &[], &[]).unwrap();
                unit_outcome(fe, OutcomeMap::Move(&plan))
            } else {
                unit_outcome(fe, OutcomeMap::Identity)
            };
            let names = AstNames::for_keys(fe.ast, fe.sm);
            let friend_name = if caller == "use" { "::only(" } else { "::operator==(" };
            let keys = out
                .rows
                .iter()
                .filter_map(|(&key, row)| {
                    let name = names.decl_key(row.decl);
                    name.contains(friend_name).then_some(key)
                })
                .collect::<Vec<_>>();
            assert!(!keys.is_empty());
            (out, lookup(fe.ast, ns, caller), keys)
        };
        let (left, call, keys) = parse(&path, &before, compat, |fe| read(fe, true));
        let (right, after_call, after_keys) = parse(&path, &after, compat, |fe| read(fe, false));
        assert_eq!(keys, after_keys);
        let c = compare(&left, &right);
        assert!(
            c.rows.iter().all(|r| r.before.is_some()
                && r.after.is_some()
                && !matches!(
                    r.verdict,
                    RowVerdict::Different | RowVerdict::Added | RowVerdict::Removed
                )),
            "{:?}",
            c.rows
        );
        let row = c.rows.iter().find(|r| r.before == Some(call)).unwrap();
        assert_eq!(row.after, Some(after_call));
        assert_eq!(row.verdict, RowVerdict::Equal);
    }
}

#[test]
fn whole_namespace_move_pairs_defined_friends_and_their_callers() {
    let s = "struct S { int v; friend bool operator==(const S& a, const S& b) { return a.v == b.v; } };";
    whole_namespace(&format!("{s} inline bool same(S a, S b) {{ return a == b; }}"), "same");
    whole_namespace(
        &format!("template<class T> {s} inline bool same(S<int> a, S<int> b) {{ return a == b; }}"),
        "same",
    );
}

#[test]
fn whole_namespace_move_pairs_a_declared_friend_and_its_caller() {
    whole_namespace("struct S { friend int only(S); }; int use(S s) { return only(s); }", "use");
}

// [temp.expl.spec] A full specialization can define its own ordinary
// friend. Compare each selection with the corresponding separate definition.
#[test]
fn a_friend_of_an_explicit_specialization_can_be_listed_separately() {
    let dir = scratch("move-specialized-friend");
    let path = dir.join("test.cpp");
    for (classes, ty) in [
        ("template<class T> struct W {}; template<> struct W<int> { FRIEND };", "W<int>"),
        (
            "template<class T> struct W {}; template<> struct W<int> { struct In { FRIEND }; };",
            "W<int>::In",
        ),
        (
            "template<class T> struct W { struct In; }; template<> struct W<int>::In { FRIEND };",
            "W<int>::In",
        ),
    ] {
        let short = if ty == "W<int>" { "W" } else { "In" };
        let friend = format!("friend int g({short}) {{ return 1; }}");
        let before = format!(
            "namespace legacy {{ {} }} int use() {{ return g(legacy::{ty}{{}}); }}",
            classes.replace("FRIEND", &friend)
        );
        for compat in [19, 22] {
            let actual = parse(&path, &before, compat, |fe| {
                let ast = fe.ast;
                let g = named_decl(fe, DeclKind::Function, "g");
                let ns = lookup(ast, ast.tu, "legacy");
                let move_g = DeclIdentityMove::new(ast, fe.sm, RENAME, &[g], &[]).unwrap();
                let stay_g = super::with_stays_checked(fe, RENAME, &[ns], &[g], &[]).unwrap();
                [move_g, stay_g].map(|plan| plan.declaration_key(g).unwrap())
            });
            for ((class_ns, fn_ns), key) in
                [("legacy", "acme"), ("acme", "legacy")].into_iter().zip(actual)
            {
                let after = format!(
                    "namespace {class_ns} {{ {} }} namespace {fn_ns} {{ int g({class_ns}::{ty}) {{ return 1; }} }} int use() {{ return {fn_ns}::g({class_ns}::{ty}{{}}); }}",
                    classes.replace("FRIEND", "")
                );
                let expected = parse(&path, &after, compat, |fe| {
                    plain(fe, named_decl(fe, DeclKind::Function, "g"))
                });
                assert_eq!(key, expected, "{before} -> {after}");
            }
        }
    }
}

fn bound_friend_in(classes: &str) {
    let dir = scratch("move-bound-friend");
    let path = dir.join("test.cpp");
    let before = format!("namespace legacy {{ {classes} }}");
    let after = before.replace("legacy", "acme");
    for compat in [19, 22] {
        let expected =
            parse(&path, &after, compat, |fe| plain(fe, named_decl(fe, DeclKind::Function, "g")));
        parse(&path, &before, compat, |fe| {
            let ast = fe.ast;
            let g = named_decl(fe, DeclKind::Function, "g");
            let ns = lookup(ast, ast.tu, "legacy");
            let alone = DeclIdentityMove::new(ast, fe.sm, RENAME, &[g], &[]).unwrap();
            assert_eq!(alone.declaration_key(g).unwrap(), plain(fe, g));
            let stay = super::with_stays_checked(fe, RENAME, &[ns], &[g], &[]).unwrap();
            assert_eq!(stay.declaration_key(g).unwrap(), expected);
        });
    }
}

#[test]
fn a_partial_specialization_binds_its_friend() {
    bound_friend_in(
        "template<class T> struct W{}; template<class T> struct W<T*> { friend int g(W) {return 1;} };",
    );
}

#[test]
fn a_member_class_of_a_class_template_binds_its_friend() {
    bound_friend_in("template<class T> struct C { struct In { friend int g(In){return 1;} }; };");
}

#[test]
fn a_listed_guide_does_not_conflict_with_its_staying_namespace() {
    let dir = scratch("move-guide-exception");
    let text = "namespace legacy { namespace inner {
        template<class T> struct W { W(T); }; W(int) -> W<long>;
    } int f() { return 1; } }";
    parse(&dir.join("test.cpp"), text, 22, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, "legacy");
        let inner = lookup(ast, ns, "inner");
        let guide = ast
            .decls
            .ids()
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::CXXDeductionGuide
                    && !n.has(kiln_ast::decl::DeclFlags::IMPLICIT)
            })
            .unwrap();
        let with = checked(fe, &[ns, guide], &[inner], &[]).unwrap();
        let without = checked(fe, &[ns], &[inner], &[]).unwrap();
        for d in ast.decls.ids() {
            assert_eq!(with.declaration_key(d), without.declaration_key(d));
        }
    });
}

#[test]
fn unnamed_namespace_members_have_no_destination_competitors() {
    let dir = scratch("move-unnamed-followers");
    let unnamed = |item: &str| format!("namespace legacy {{ namespace {{ {item} }} }}");
    for item in [
        unnamed("struct X { friend int g(X) { return 1; } };"),
        unnamed(
            "struct X { friend int g(X) { extern int counter; return [] { return counter; }(); } };",
        ),
        unnamed("struct X { friend int g(X) = delete; };"),
        unnamed("struct X { friend bool operator==(const X&, const X&) = default; };"),
        unnamed(
            "struct X { friend bool operator==(const X&, const X&) = default; }; bool use(X x) { return x == x; }",
        ),
        unnamed("struct X { template<class U> friend int g(X, U) { return 1; } };"),
        unnamed(
            "template<class T> struct X { friend int g(X) { return 1; } }; int use() { return g(X<int>{}); }",
        ),
        unnamed("struct X { struct Y { friend int g(Y) { return 1; } }; };"),
        unnamed("template<class T> struct V { V(T) {} }; int u() { V v(1); return 0; }"),
        unnamed(
            "template<class T> struct V { V(T) {} }; V(int) -> V<long>; int u() { V v(1); return 0; }",
        ),
        unnamed("static union { int a; float b; };"),
        unnamed("struct P { int x; int y; }; P s{1,2}; auto [a,b] = s;"),
        "namespace legacy { namespace {
             struct T { int v; template<unsigned long> int get() const { return v; } };
         } }
         namespace std { template<class> struct tuple_size;
             template<unsigned long,class> struct tuple_element;
             template<> struct tuple_size<legacy::T> { static constexpr int value=1; };
             template<> struct tuple_element<0,legacy::T> { using type=int; }; }
         namespace legacy { namespace { T t{1}; auto [m]=t; } }"
            .to_owned(),
    ] {
        let before = format!("{item} namespace legacy {{ inline int f() {{return 1;}} }}");
        let after = before.replace("legacy", "acme");
        for compat in [22, 19] {
            let keys = |text: &str, project: bool| {
                parse(&dir.join("test.cpp"), text, compat, |fe| {
                    let ast = fe.ast;
                    let plan = project.then(|| {
                        let ns = lookup(ast, ast.tu, "legacy");
                        let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[]).unwrap();
                        let f = lookup(ast, ns, "f");
                        assert_ne!(plan.declaration_key(f).unwrap(), plain(fe, f));
                        plan
                    });
                    ast.decls
                        .ids()
                        .map(|d| match &plan {
                            Some(plan) => plan.declaration_key(d).ok(),
                            None => decl_identity_key(ast, fe.sm, d, None),
                        })
                        .collect::<Vec<_>>()
                })
            };
            assert_eq!(keys(&before, true), keys(&after, false), "{item}");
        }
    }
}

#[test]
fn unnamed_reopenings_can_stay_together_or_split_by_entity() {
    use kiln_driver::outcome::{OutcomeMap, unit_outcome};

    let dir = scratch("move-unnamed-reopened");
    let text = "
namespace legacy { namespace { int a(); enum { value = 1 }; } }
namespace legacy { namespace {
    int a() { return value; }
    int b() { return a(); }
} }
int g() { return legacy::b(); }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let openings: Vec<_> =
                ast.decls.ids().filter(|&d| ast.is_anonymous_namespace(d)).collect();
            let [first, second] = openings[..] else { panic!("{openings:?}") };
            let named = |s| {
                let name = DeclName::ident(ast.symbols().get(s).unwrap());
                ast.decls.ids().filter(|&d| ast.decls.get(d).name() == name).collect::<Vec<_>>()
            };
            let [decl, def] = named("a")[..] else { panic!() };
            let [b] = named("b")[..] else { panic!() };
            let en = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Enum && ast.in_anonymous_namespace(d)
                })
                .unwrap();
            let keys = |map: OutcomeMap<'_>| {
                let outcome = unit_outcome(fe, map);
                [decl, b, en]
                    .map(|d| *outcome.rows.iter().find(|(_, row)| row.decl == d).unwrap().0)
            };
            let original = keys(OutcomeMap::Identity);
            let moved = keys(OutcomeMap::Namespace(RENAME));
            for (old, new) in original.iter().zip(moved) {
                assert_ne!(*old, new);
            }
            for (stays, expected) in [
                (vec![], moved),
                (vec![first], original),
                (vec![second], original),
                (vec![decl, en], [original[0], moved[1], original[2]]),
                (vec![def, en], [original[0], moved[1], original[2]]),
            ] {
                let plan = checked(fe, &[ns], &stays, &[]).unwrap();
                for d in [first, second, decl, def, b, en] {
                    assert_eq!(plan.declaration_key(d), Err(Error::Unkeyable(d)));
                }
                assert_eq!(keys(OutcomeMap::Move(&plan)), expected, "{stays:?}");
            }
        });
    }
}

#[test]
fn unnamed_members_still_need_a_selected_namespace_and_namespace_scope() {
    let dir = scratch("move-unnamed-invalid");
    let text = "
namespace legacy { namespace {
    struct A { void method(); };
    void f() { int local; }
    template<class T> struct C {};
    template<> struct C<int> {};
} }
namespace other { namespace { int outside; } }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let refused = |d| checked(fe, &[ns], &[d], &[]).unwrap_err();
            for s in ["method", "local", "outside"] {
                let name = DeclName::ident(ast.symbols().get(s).unwrap());
                let d = ast.decls.ids().find(|&d| ast.decls.get(d).name() == name).unwrap();
                assert_eq!(refused(d), Error::InvalidStay(d));
            }
            let spec = ast
                .decls
                .ids()
                .find(|&d| ast.in_anonymous_namespace(d) && ast.spec_info(d).is_some())
                .unwrap();
            assert_eq!(refused(spec), Error::StayIsSpecialization(spec));
            assert_eq!(
                checked(fe, &[ns], &[], &[spec]).unwrap_err(),
                Error::InvalidRetainedSpecialization(spec)
            );
        });
    }
}

#[test]
fn c_linkage_keeps_one_global_key_across_an_unnamed_stay() {
    let dir = scratch("move-unnamed-c");
    let text = r#"
namespace legacy { namespace { extern "C" { int f(int); extern int x; } } }
extern "C" { int f(int a) { return a; } int x = 1; }"#;
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            for s in ["f", "x"] {
                let name = DeclName::ident(ast.symbols().get(s).unwrap());
                let ids: Vec<_> =
                    ast.decls.ids().filter(|&d| ast.decls.get(d).name() == name).collect();
                let [first, last] = ids[..] else { panic!("{ids:?}") };
                assert!(ast.extern_c_escapes_unnamed_namespace(first));
                assert_eq!(ast.first(last), first);
                for d in ids {
                    let plan = checked(fe, &[ns], &[d], &[]).unwrap();
                    assert_eq!(plan.declaration_key(first).unwrap(), plain(fe, last));
                }
            }
        });
    }
}

#[test]
fn moving_a_caller_does_not_rewrite_its_unqualified_use() {
    use kiln_driver::outcome::{OutcomeMap, UnknownReason, unit_outcome};

    let dir = scratch("move-unnamed-unqualified");
    let after = "
namespace legacy { namespace { int a() { return 1; } } }
namespace acme { namespace { int b() { return a(); } } }";
    for compat in [22, 19] {
        let report = super::parse_report(&dir.join("test.cpp"), after, compat, |fe| {
            unit_outcome(fe, OutcomeMap::Identity)
        });
        assert!(report.errors > 0);
        assert_eq!(report.value.unwrap().unknown, Some(UnknownReason::UnitHasErrors));
    }
}
