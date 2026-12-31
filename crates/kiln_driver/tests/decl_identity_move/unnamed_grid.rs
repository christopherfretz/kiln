//! [basic.link], [namespace.def], [temp.expl.spec]. Cross ordinary
//! stays with retained specializations, which never start the walk.
use super::{
    Ast, DeclId, DeclIdentityMove as Move, DeclIdentityMoveError as Error, RENAME, lookup, parse,
    scratch, with_stays_checked,
};
use std::fmt::Write as _;

const SHAPES: [(&str, &str); 8] = [
    ("", "int plain();"),
    (
        r#"extern "C" int shared();"#,
        r#"extern "C" int shared(); int h() { int shared(); return shared(); }"#,
    ),
    (r#"extern "C" int cv;"#, r#"extern "C" int cv; int h() { extern int cv; return cv; }"#),
    ("", "static_assert([] { int g(); return true; }());"),
    ("", "template<int N = [] { int g(); return 1; }()> int t() { return N; }"),
    ("", "struct alignas([] { int g(); return 8; }()) S {};"),
    ("", "int g(); int h() { int g(); return g(); }"),
    ("", "int h() { int z(); return 0; }"),
];

fn program(global: &str, body: &str) -> String {
    format!(
        "{global}
namespace legacy {{
template<class T> struct C {{}}; template<> struct C<int> {{}};
template<class T> struct P {{}}; template<class T> struct P<T*> {{}};
template<class T> void s(T) {{}} template<> void s<int>(int) {{}}
template<class T> int v = 0; template<> int v<int> = 1;
void keep();
namespace named {{ void inner(); namespace {{ int far(); }} }}
namespace {{ int other(); {body} }}
}}"
    )
}

fn specialization(ast: &Ast, name: &str) -> DeclId {
    let sym = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).name().as_ident() == Some(sym)
                && (ast.spec_info(d).is_some() || ast.partial_spec_info(d).is_some())
        })
        .unwrap_or_else(|| panic!("no specialization of {name}"))
}

fn unnamed(ast: &Ast, owner: DeclId) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| ast.is_anonymous_namespace(d) && ast.semantic_parent(d) == Some(owner))
        .unwrap()
}

fn answer(ast: &Ast, result: &Result<Move<'_>, Error>) -> String {
    let (kind, &d) = match result {
        Ok(_) => return "Ok".into(),
        Err(Error::StayInUnnamedNamespace(d)) => ("StayInUnnamedNamespace", d),
        Err(Error::ConflictingSelection(d)) => ("ConflictingSelection", d),
        Err(Error::Unkeyable(d)) => ("Unkeyable", d),
        Err(e) => panic!("unexpected refusal {e:?}"),
    };
    let name = if ast.is_anonymous_namespace(d) {
        "unnamed"
    } else {
        ast.symbols().as_str(ast.decls.get(d).name().as_ident().unwrap())
    };
    format!("{kind}({name})")
}

#[test]
fn only_a_stay_in_an_unnamed_namespace_can_change_placement() {
    let dir = scratch("unnamed-grid");
    let mut grid = String::new();
    let mut counts = [0, 0];
    for compat in [22, 19] {
        for (shape, (global, body)) in SHAPES.into_iter().enumerate() {
            parse(&dir.join("test.cpp"), &program(global, body), compat, |fe| {
                let ast = fe.ast;
                let ns = lookup(ast, ast.tu, "legacy");
                let named = lookup(ast, ns, "named");
                let near = unnamed(ast, ns);
                let far = unnamed(ast, named);
                let stays = [
                    ("N0", None, false),
                    ("Nk", Some(lookup(ast, ns, "keep")), false),
                    ("Nn", Some(named), false),
                    ("Nu", Some(lookup(ast, near, "other")), true),
                    ("Nw", Some(near), true),
                    ("Nf", Some(lookup(ast, far, "far")), true),
                ];
                for (r, retained) in [
                    ("R0", None),
                    ("Rc", Some(specialization(ast, "C"))),
                    ("Rp", Some(specialization(ast, "P"))),
                    ("Rf", Some(specialization(ast, "s"))),
                    ("Rv", Some(specialization(ast, "v"))),
                ] {
                    for (n, stay, inside) in stays {
                        let key = format!("{compat} S{shape} {r} {n}");
                        let old = Move::with_stays_refusing_unnamed(
                            ast,
                            fe.sm,
                            RENAME,
                            &[ns],
                            stay.as_slice(),
                            retained.as_slice(),
                        );
                        let now = with_stays_checked(
                            fe,
                            RENAME,
                            &[ns],
                            stay.as_slice(),
                            retained.as_slice(),
                        );
                        let refused = matches!(old, Err(Error::StayInUnnamedNamespace(_)));
                        assert_eq!(refused, inside, "{key} {old:?}");
                        counts[usize::from(refused)] += 1;
                        writeln!(grid, "{key} old={} now={}", answer(ast, &old), answer(ast, &now))
                            .unwrap();
                    }
                }
            });
        }
    }
    assert_eq!(counts, [240, 240]);
    assert_eq!(grid, include_str!("unnamed_grid.txt"));
}

#[test]
fn a_named_first_declaration_determines_the_stay() {
    let dir = scratch("move-first-declaration");
    for compat in [22, 19] {
        parse(
            &dir.join("test.cpp"),
            r#"namespace legacy { extern "C" int shared(); namespace { extern "C" int shared(); int h() { int shared(); return shared(); } } }"#,
            compat,
            |fe| {
                let ast = fe.ast;
                let ns = lookup(ast, ast.tu, "legacy");
                let id = ast.symbols().get("shared").unwrap();
                let decls: Vec<_> = ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        ast.decls.get(d).name().as_ident() == Some(id)
                            && !ast.is_block_scope_extern(d)
                    })
                    .collect();
                assert_eq!(decls.len(), 2);
                assert_eq!(ast.first(decls[1]), decls[0]);
                for d in decls {
                    Move::with_stays_refusing_unnamed(ast, fe.sm, RENAME, &[ns], &[d], &[])
                        .unwrap();
                    with_stays_checked(fe, RENAME, &[ns], &[d], &[]).unwrap();
                }
            },
        );
    }
}

#[test]
fn retaining_a_specialization_does_not_hide_a_split() {
    let dir = scratch("unnamed-retained");
    let text = "namespace legacy {
        template<class T> struct C {}; template<> struct C<int> {};
        namespace { int g() { return 1; } int h() { int g(); return g(); } }
    }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let g = lookup(ast, unnamed(ast, ns), "g");
            let c = specialization(ast, "C");
            assert_eq!(
                with_stays_checked(fe, RENAME, &[ns], &[g], &[c]).unwrap_err(),
                Error::ConflictingSelection(ast.entity_key(g))
            );
        });
    }
}

#[test]
fn a_global_first_declaration_and_the_order_of_stays() {
    let dir = scratch("unnamed-order");
    let (global, body) = SHAPES[1];
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), &program(global, body), compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let other = lookup(ast, unnamed(ast, ns), "other");
            let keep = lookup(ast, ns, "keep");
            let sym = ast.symbols().get("shared").unwrap();
            let redecl = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).name().as_ident() == Some(sym)
                        && ast.in_anonymous_namespace(d)
                        && !ast.is_block_scope_extern(d)
                })
                .unwrap();
            assert_ne!(ast.first(redecl), redecl);
            let refused =
                |stays: &[_]| with_stays_checked(fe, RENAME, &[ns], stays, &[]).unwrap_err();
            assert_eq!(refused(&[redecl]), Error::InvalidStay(redecl));
            assert_eq!(refused(&[other, redecl]), Error::InvalidStay(redecl));
            for stays in [[keep, other], [other, keep]] {
                assert_eq!(refused(&stays), Error::ConflictingSelection(ast.entity_key(redecl)));
            }
        });
    }
}

#[test]
fn unnamed_stays_still_require_membership_and_a_valid_placement() {
    let dir = scratch("unnamed-membership");
    let text = "namespace legacy {
        namespace {
            struct K { int f; };
            template<class T> struct U {}; template<> struct U<int> {};
            int h() { int z(); return 0; }
        }
    }
    namespace other { namespace { int x(); } }";
    for compat in [22, 19] {
        parse(&dir.join("test.cpp"), text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let near = unnamed(ast, ns);
            let far = unnamed(ast, lookup(ast, ast.tu, "other"));
            let field = lookup(ast, lookup(ast, near, "K"), "f");
            let block = ast.decls.ids().find(|&d| ast.is_block_scope_extern(d)).unwrap();
            let spec = specialization(ast, "U");
            for (d, err) in [
                (block, Error::ConflictingSelection(block)),
                (spec, Error::StayIsSpecialization(spec)),
                (field, Error::InvalidStay(field)),
                (lookup(ast, far, "x"), Error::InvalidStay(lookup(ast, far, "x"))),
            ] {
                assert_eq!(
                    Move::with_stays_refusing_unnamed(ast, fe.sm, RENAME, &[ns], &[d], &[])
                        .unwrap_err(),
                    Error::StayInUnnamedNamespace(d)
                );
                assert_eq!(with_stays_checked(fe, RENAME, &[ns], &[d], &[]).unwrap_err(), err);
            }
        });
    }
}

#[test]
fn nested_and_out_of_line_hosts_follow_their_namespace() {
    let dir = scratch("unnamed-hosts");
    for compat in [22, 19] {
        for (text, inner, entity, host) in [
            (
                "namespace legacy { namespace { struct A { int m(); }; int g() { return 19; } } int A::m() { int g(); return g(); } }",
                false,
                "g",
                "A",
            ),
            (
                "namespace legacy { void keep(); namespace named { namespace { int far(); int hh() { int far(); return far(); } } } }",
                true,
                "far",
                "hh",
            ),
        ] {
            parse(&dir.join("test.cpp"), text, compat, |fe| {
                let ast = fe.ast;
                let ns = lookup(ast, ast.tu, "legacy");
                let parent = if inner { lookup(ast, ns, "named") } else { ns };
                let scope = unnamed(ast, parent);
                let first = lookup(ast, scope, entity);
                let plan = |d| with_stays_checked(fe, RENAME, &[ns], &[d], &[]);
                for d in [first, lookup(ast, scope, host)] {
                    assert_eq!(
                        plan(d).unwrap_err(),
                        Error::ConflictingSelection(ast.entity_key(first))
                    );
                }
                plan(scope).unwrap();
                if inner {
                    plan(parent).unwrap();
                }
            });
        }
    }
}
