//! Selective namespace correspondence ([basic.scope.scope], [namespace.def],
//! [namespace.udecl], [temp.over.link], [temp.spec], [temp.friend]).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{RefLookup, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    DeclIdentityMove, DeclIdentityMoveError, DefinitionCandidates, NamespaceRename,
    decl_identity_key, definition_candidate_row, definition_candidates,
    definition_candidates_after_move,
};
use kiln_source::Span;
use scratch::scratch;

const RENAME: NamespaceRename<'_> = NamespaceRename { from: &["legacy"], to: &["acme"] };

fn parse<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    std::fs::write(path, text).unwrap();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    report.value.unwrap()
}

fn lookup(ast: &Ast, owner: DeclId, name: &str) -> DeclId {
    ast.lookup_local(owner, DeclName::ident(ast.symbols().get(name).unwrap()))
        .single()
        .unwrap_or_else(|| panic!("{name} in {owner:?}"))
}

fn plain(fe: &FrontEnd<'_, '_>, d: DeclId) -> Box<[u8]> {
    decl_identity_key(fe.ast, fe.sm, d, None).unwrap_or_else(|| panic!("key for {d:?}"))
}

fn row(fe: &FrontEnd<'_, '_>, text: &str) -> WrittenRefId {
    let prefix = "return ";
    let terminal = "::f(x, y)";
    let start = text.find(prefix).unwrap();
    let lo = (start + text[start..].find(terminal).unwrap() + 2) as u32;
    let file = fe.main_file.unwrap();
    definition_candidate_row(fe.ast, Span { lo: fe.sm.loc(file, lo), hi: fe.sm.loc(file, lo + 1) })
        .unwrap()
        .unwrap()
}

fn closed_keys(result: DefinitionCandidates) -> Vec<Box<[u8]>> {
    let DefinitionCandidates::Closed(candidates) = result else { panic!("{result:?}") };
    assert_eq!(candidates.len(), 2);
    let mut keys: Vec<_> = candidates
        .into_iter()
        .map(|candidate| {
            assert_eq!(candidate.how, RefLookup::Qualified);
            assert_eq!(candidate.decl_key, candidate.found_key);
            candidate.decl_key
        })
        .collect();
    keys.sort_unstable();
    assert_ne!(keys[0], keys[1]);
    keys
}

// Reduced from a downstream comparison of a qualified template overload set.
const BEFORE: &str = "
namespace legacy {
  struct Stay {};
  template<class T> int f(T, Stay);
  template<class T> int f(T*, Stay);
  template<class U> int f(U, Stay);
}
template<class T> int probe(T x, legacy::Stay y) { return legacy::f(x, y); }
";
const AFTER: &str = "
namespace legacy { struct Stay {}; }
namespace acme {
  template<class T> int f(T, legacy::Stay);
  template<class T> int f(T*, legacy::Stay);
}
template<class T> int probe(T x, legacy::Stay y) { return acme::f(x, y); }
";

#[test]
fn closed_overloads_move_without_moving_the_signature_type() {
    let dir = scratch("identity-split-overloads");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let (projected, wide) = parse(&path, BEFORE, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let stay = lookup(ast, ns, "Stay");
            let overloads = ast.lookup_local(ns, DeclName::ident(ast.symbols().get("f").unwrap()));
            let ids = overloads.to_vec();
            assert_eq!(ids.len(), 2);
            assert!(ids.iter().any(|&d| ast.first(d) != d));
            let movement = DeclIdentityMove::new(ast, fe.sm, RENAME, &ids, &[]).unwrap();
            assert_eq!(movement.entity_key(stay).unwrap(), plain(fe, stay));
            for &d in &ids {
                assert_eq!(movement.entity_key(d), movement.entity_key(ast.first(d)));
            }
            let id = row(fe, BEFORE);
            let projected = closed_keys(definition_candidates_after_move(&movement, id).unwrap());
            let wide = closed_keys(definition_candidates(ast, fe.sm, id, Some(RENAME)).unwrap());
            assert_ne!(projected, wide);
            (projected, wide)
        });
        let unprojected = |fe: &FrontEnd<'_, '_>, text| {
            closed_keys(definition_candidates(fe.ast, fe.sm, row(fe, text), None).unwrap())
        };
        assert_eq!(projected, parse(&path, AFTER, compat, |fe| unprojected(fe, AFTER)));
        let all = BEFORE.replace("legacy", "acme");
        assert_eq!(wide, parse(&path, &all, compat, |fe| unprojected(fe, &all)));
    }
}

const TYPES: &str = "
namespace legacy {
  struct Stay {};
  struct Base { struct Tag {}; };
  template<class> struct Other {};
}
";
const HOLDERS: &str = "
template<class T> struct Holder : legacy::Base {
  struct Inner {};
  static int read(legacy::Other<legacy::Stay>, legacy::Base::Tag*, Inner*, T);
};
template<class T> struct Holder<T*> : legacy::Base { struct Inner {}; };
template<> struct Holder<legacy::Stay> : legacy::Base { struct Inner {}; };
";

fn class_uses(ast: &Ast) -> [DeclId; 3] {
    ["primary", "partial", "explicit_use"].map(|name| {
        let use_decl = lookup(ast, ast.tu, name);
        ast.types.as_record(ast.decls.get(use_decl).ty().unwrap()).unwrap()
    })
}

fn holder_world(scope: &str) -> String {
    format!(
        "{TYPES}\nnamespace {scope} {{ {HOLDERS} }}\n
{scope}::Holder<double> primary;
{scope}::Holder<int*> partial;
{scope}::Holder<legacy::Stay> explicit_use;
"
    )
}

fn holder_declarations(ast: &Ast, scope: &str) -> [DeclId; 8] {
    let ns = lookup(ast, ast.tu, scope);
    let [primary, partial, explicit] = class_uses(ast);
    [
        lookup(ast, ns, "Holder"),
        primary,
        partial,
        explicit,
        lookup(ast, primary, "read"),
        lookup(ast, primary, "Inner"),
        lookup(ast, partial, "Inner"),
        lookup(ast, explicit, "Inner"),
    ]
}

#[test]
fn class_members_specializations_and_retained_types_have_independent_placement() {
    let dir = scratch("identity-split-class");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let before = holder_world("legacy");
        let after = holder_world("acme");
        let moved = parse(&path, &before, compat, |fe| {
            let ast = fe.ast;
            let ids = holder_declarations(ast, "legacy");
            let [holder, _, partial, explicit, _, _, partial_inner, explicit_inner] = ids;
            let ns = lookup(ast, ast.tu, "legacy");
            let base = lookup(ast, ns, "Base");
            let args = lookup(ast, ns, "Other");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[holder], &[]).unwrap();
            let keep_partial = ast.spec_info(partial).unwrap().1.from;
            assert!(ast.partial_spec_info(keep_partial).is_some());
            let retained =
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[holder], &[keep_partial, explicit])
                    .unwrap();
            for id in [base, lookup(ast, base, "Tag"), args] {
                assert_eq!(plan.entity_key(id).unwrap(), plain(fe, id));
            }
            for id in [keep_partial, partial, explicit, partial_inner, explicit_inner] {
                assert_eq!(retained.entity_key(id).unwrap(), plain(fe, id));
                assert_ne!(plan.entity_key(id).unwrap(), plain(fe, id));
            }
            assert_eq!(retained.entity_key(holder), plan.entity_key(holder));
            ids.map(|id| plan.entity_key(id).unwrap())
        });
        assert_eq!(
            moved,
            parse(&path, &after, compat, |fe| {
                holder_declarations(fe.ast, "acme").map(|id| plain(fe, id))
            })
        );
    }
}

#[test]
fn namespace_selection_matches_prefix_rewrite_with_inline_and_route_keys() {
    let dir = scratch("identity-split-prefix");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  inline namespace version {
    struct Type {};
    template<class T> int f(T*, Type);
  }
}
namespace keep {
  using legacy::version::f;
  using Alias = legacy::Type;
  template<class> using AliasTemplate = legacy::Type;
}
namespace Alias = legacy;
";
    for compat in [19, 22] {
        let keys = |fe: &FrontEnd<'_, '_>, root, selective| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, root);
            let version = lookup(ast, ns, "version");
            let keep = lookup(ast, ast.tu, "keep");
            let ty = lookup(ast, version, "Type");
            let shadow = lookup(ast, keep, "f");
            let alias = lookup(ast, keep, "Alias");
            let namespace_alias = lookup(ast, ast.tu, "Alias");
            let ids = [ns, version, ty, lookup(ast, version, "f"), shadow, alias, namespace_alias];
            if selective {
                let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[]).unwrap();
                assert_eq!(plan.entity_key(shadow), plan.entity_key(ast.strip_shadow(shadow)));
                assert_eq!(
                    plan.entity_key(ast.shadow_using(shadow).unwrap()),
                    plan.entity_key(shadow)
                );
                assert_eq!(plan.entity_key(alias), plan.entity_key(ty));
                assert_eq!(
                    plan.entity_key(lookup(ast, keep, "AliasTemplate")),
                    plan.entity_key(ty)
                );
                assert_eq!(plan.entity_key(namespace_alias), plan.entity_key(ns));
                assert_ne!(plan.entity_key(shadow), plan.declaration_key(shadow));
                ids.map(|id| {
                    let key = plan.declaration_key(id).unwrap();
                    assert_eq!(key, decl_identity_key(ast, fe.sm, id, Some(RENAME)).unwrap());
                    key
                })
            } else {
                ids.map(|id| plain(fe, id))
            }
        };
        let projected = parse(&path, text, compat, |fe| keys(fe, "legacy", true));
        let rewritten = text.replace("legacy", "acme");
        assert_eq!(projected, parse(&path, &rewritten, compat, |fe| keys(fe, "acme", false)));
    }
}

#[test]
fn namespace_selection_refuses_when_placement_exhausts_its_depth_limit() {
    let dir = scratch("identity-split-depth");
    let path = dir.join("test.cpp");
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut source = String::from("namespace legacy {\n");
    for name in &names {
        writeln!(source, "namespace {name} {{").unwrap();
    }
    source.push_str("struct C { struct D {}; };\n");
    source.push_str(&"}\n".repeat(names.len() + 1));
    let with_friend = source.replace("struct D {}", "struct D { friend void f(D) {} }");
    let parameter = format!("::legacy::{}::C::D*", names.join("::"));
    let with_overload = format!(
        "{source}\nnamespace legacy {{ void f({parameter}); }}\n\
         namespace acme {{ void f({parameter}); }}\n"
    );

    for compat in [19, 22] {
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let innermost = names.iter().fold(legacy, |scope, name| lookup(ast, scope, name));
            let c = lookup(ast, innermost, "C");
            let d = lookup(ast, c, "D");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[legacy], &[]).unwrap();

            let renamed_c = decl_identity_key(ast, fe.sm, c, Some(RENAME)).unwrap();
            assert_eq!(plan.declaration_key(c).unwrap(), renamed_c);
            assert_ne!(decl_identity_key(ast, fe.sm, d, Some(RENAME)).unwrap(), plain(fe, d));
            assert_eq!(plan.declaration_key(d), Err(DeclIdentityMoveError::Unkeyable(d)));
        });

        parse(&path, &with_friend, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let name = DeclName::ident(ast.symbols().get("f").unwrap());
            let f = ast
                .decls
                .ids()
                .find(|&d| ast.decls.function(d).is_some() && ast.decls.get(d).name() == name)
                .unwrap();
            let refusal = DeclIdentityMove::new(ast, fe.sm, RENAME, &[legacy], &[]).unwrap_err();
            assert_eq!(refusal, DeclIdentityMoveError::Unkeyable(ast.entity_key(f)));
        });

        parse(&path, &with_overload, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let innermost = names.iter().fold(legacy, |scope, name| lookup(ast, scope, name));
            let d = lookup(ast, lookup(ast, innermost, "C"), "D");
            let moved = lookup(ast, legacy, "f");
            let refusal = DeclIdentityMove::new(ast, fe.sm, RENAME, &[moved], &[]).unwrap_err();
            assert_eq!(refusal, DeclIdentityMoveError::Unkeyable(d));
        });
    }
}

const FRIENDS: &str = "
struct Box { friend int get(Box, legacy::Stay) { return 7; } };
int get(Box, legacy::Stay);
template<class T> struct Wrap {
  friend int inner(Wrap, legacy::Stay) { return 7; }
};
";

#[test]
fn friends_defined_in_moved_classes_follow_their_entity_anchors() {
    let dir = scratch("identity-split-friends");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let read = |fe: &FrontEnd<'_, '_>, root, moved: bool| {
            let ast = fe.ast;
            let scope = lookup(ast, ast.tu, root);
            let box_decl = lookup(ast, scope, "Box");
            let wrap = lookup(ast, scope, "Wrap");
            let get = lookup(ast, scope, "get");
            let inner = ast.symbols().get("inner").unwrap();
            let ids = ast.decls.ids().filter(|&d| {
                ast.decls.function(d).is_some() && ast.decls.get(d).name().as_ident() == Some(inner)
            });
            assert_ne!(ast.first(get), get);
            let plan = moved.then(|| {
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[box_decl, wrap], &[]).unwrap()
            });
            if let Some(plan) = &plan {
                assert_eq!(plan.entity_key(get), plan.entity_key(ast.first(get)));
            }
            let mut keys: Vec<_> = ids
                .chain([get])
                .map(|id| {
                    plan.as_ref().map_or_else(|| plain(fe, id), |m| m.entity_key(id).unwrap())
                })
                .collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), 3);
            keys
        };
        let source = |scope| {
            format!(
                "{TYPES}\nnamespace {scope} {{ {FRIENDS} }}\n{scope}::Wrap<int> use_wrap;\n
int call() {{ return inner(use_wrap, legacy::Stay{{}}); }}"
            )
        };
        let keys = parse(&path, &source("legacy"), compat, |fe| read(fe, "legacy", true));
        assert_eq!(keys, parse(&path, &source("acme"), compat, |fe| read(fe, "acme", false)));
    }
}

#[test]
fn a_selected_specialization_cannot_leave_its_primary_behind() {
    let dir = scratch("identity-split-specialization");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy { template<class T> struct C {}; template<> struct C<int> {}; }
namespace acme { template<class T> struct C {}; template<> struct C<int> {}; }
legacy::C<int> instance;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let id = lookup(ast, ast.tu, "instance");
            let spec = ast.types.as_record(ast.decls.get(id).ty().unwrap()).unwrap();
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[spec], &[]).err(),
                Some(DeclIdentityMoveError::SpecializationWithoutTemplate(ast.first(spec))),
            );
        });
    }
}

#[test]
fn selecting_a_specialization_refuses_when_its_template_placement_is_too_deep() {
    let dir = scratch("identity-split-specialization-depth");
    let path = dir.join("test.cpp");
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut source = String::from("namespace legacy {\n");
    for name in &names {
        writeln!(source, "namespace {name} {{").unwrap();
    }
    source.push_str("template<class T> struct D {};\ntemplate<> struct D<int> {};\n");
    source.push_str(&"}\n".repeat(names.len() + 1));
    writeln!(source, "::legacy::{}::D<int> inst;", names.join("::")).unwrap();

    for compat in [19, 22] {
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let inst = lookup(ast, ast.tu, "inst");
            let spec = ast.types.as_record(ast.decls.get(inst).ty().unwrap()).unwrap();
            let (_, info) = ast.spec_info(spec).unwrap();
            assert_eq!(info.kind, SpecKind::ExplicitSpecialization);
            // The primary's placement walk takes 49 steps, beyond MAX_DEPTH.
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[spec], &[]).err(),
                Some(DeclIdentityMoveError::Unkeyable(ast.first(spec))),
            );
            DeclIdentityMove::new(ast, fe.sm, RENAME, &[info.template, spec], &[]).unwrap();
        });
    }
}

#[test]
fn destination_correspondence_compares_both_projected_signatures() {
    let dir = scratch("identity-split-signature-collisions");
    let path = dir.join("test.cpp");
    let noexcept = "
namespace legacy { int f(int) noexcept { return 7; } }
namespace acme { int f(int) { return 13; } }
";
    let types = "
namespace legacy { struct Shared {}; int f(Shared) { return 7; } }
namespace acme { int f(legacy::Shared) { return 13; } }
";
    for compat in [19, 22] {
        for (text, move_type) in [(noexcept, false), (types, true)] {
            parse(&path, text, compat, |fe| {
                let ast = fe.ast;
                let legacy = lookup(ast, ast.tu, "legacy");
                let incoming = lookup(ast, legacy, "f");
                let existing = lookup(ast, lookup(ast, ast.tu, "acme"), "f");
                let mut ids = vec![incoming];
                if move_type {
                    ids.push(lookup(ast, legacy, "Shared"));
                }
                assert_eq!(
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &ids, &[]).err(),
                    Some(DeclIdentityMoveError::DestinationCollision { incoming, existing }),
                );
            });
        }
    }
}

#[test]
fn module_invisible_destination_declarations_still_occupy_their_identities() {
    let dir = scratch("identity-split-module-collision");
    // The hidden functions are attached to the global module through
    // the linkage specification, even though their declarations are
    // visible only inside the named module.
    std::fs::write(
        dir.join("m.cppm"),
        r#"
export module hidden_entity;
extern "C++" {
  namespace acme {
    constexpr int conflict(int) { return 13; }
    constexpr int distinct(long) { return 29; }
  }
}
export inline int from_import() { return acme::conflict(0) + acme::distinct(0); }
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import hidden_entity;\n\
         namespace legacy { int conflict(int); int distinct(int); }\n\
         int use() { return legacy::conflict(0) + from_import(); }\n",
    )
    .unwrap();
    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        let bmi = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--driver-mode=g++", "-std=c++20", &compat_flag])
            .args(["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&bmi.stderr);
        assert!(bmi.status.success(), "{stderr}");
        assert!(stderr.contains("with a declaration image of "), "{stderr}");

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.clone());
        opts.pp_record = true;
        let args = [
            "-std=c++20".to_owned(),
            compat_flag,
            "-fkiln-bmi-image".to_owned(),
            "-fmodule-file=hidden_entity=m.pcm".to_owned(),
            "-fsyntax-only".to_owned(),
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            assert!(!fe.pp.record().unwrap().images().is_empty());
            let ast = fe.ast;
            let source = lookup(ast, ast.tu, "legacy");
            let destination = lookup(ast, ast.tu, "acme");
            let incoming = lookup(ast, source, "conflict");
            let existing = lookup(ast, destination, "conflict");
            assert_ne!(ast.modules.owner(existing).unit, 0);
            assert!(matches!(
                ast.lookup_ns_qualified_name(destination, "conflict", LookupKind::All),
                NsLookupResult::NotFound
            ));
            assert_eq!(
                decl_identity_key(ast, fe.sm, incoming, Some(RENAME)).unwrap(),
                plain(fe, existing)
            );
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[incoming], &[]).unwrap_err(),
                DeclIdentityMoveError::DestinationCollision { incoming, existing }
            );

            let incoming = lookup(ast, source, "distinct");
            let existing = lookup(ast, destination, "distinct");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[incoming], &[]).unwrap();
            assert_ne!(plan.declaration_key(incoming).unwrap(), plain(fe, existing));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

#[test]
fn destination_overloads_and_ambiguities_are_checked_with_remapped_types() {
    let dir = scratch("identity-split-collisions");
    let path = dir.join("test.cpp");
    let before = "
namespace legacy { struct Stay {}; int f(Stay) { return 7; } }
namespace acme { struct Stay {}; int f(Stay) { return 13; } }
";
    let after = "
namespace legacy { struct Stay {}; }
namespace acme {
  struct Stay {}; int f(Stay) { return 13; }
  int f(legacy::Stay) { return 7; }
}
";
    for compat in [19, 22] {
        let (moved, stays) = parse(&path, before, compat, |fe| {
            let ast = fe.ast;
            let f = |ns| lookup(ast, lookup(ast, ast.tu, ns), "f");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[f("legacy")], &[]).unwrap();
            let moved = plan.entity_key(f("legacy")).unwrap();
            let stays = plan.entity_key(f("acme")).unwrap();
            assert_ne!(moved, stays);
            assert_eq!(stays, plain(fe, f("acme")));
            (moved, stays)
        });
        parse(&path, after, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "acme");
            let f = ast.symbols().get("f").unwrap();
            let keys: Vec<_> =
                ast.lookup_local(ns, DeclName::ident(f)).iter().map(|d| plain(fe, d)).collect();
            assert_eq!(keys.len(), 2);
            assert!(keys.contains(&moved) && keys.contains(&stays));
        });
        let clash = before.replace("f(Stay) { return 13; }", "f(legacy::Stay) { return 13; }");
        parse(&path, &clash, compat, |fe| {
            let ast = fe.ast;
            let f = |ns| lookup(ast, lookup(ast, ast.tu, ns), "f");
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[f("legacy")], &[]).err(),
                Some(DeclIdentityMoveError::DestinationCollision {
                    incoming: ast.first(f("legacy")),
                    existing: ast.first(f("acme")),
                })
            );
        });
        let ambiguous = format!(
            "{before}\nnamespace target {{
inline namespace x {{ namespace dest {{}} }}
inline namespace y {{ namespace dest {{}} }}
}}"
        );
        parse(&path, &ambiguous, compat, |fe| {
            let ast = fe.ast;
            let d = lookup(ast, lookup(ast, ast.tu, "legacy"), "f");
            let rename = NamespaceRename { from: RENAME.from, to: &["target", "dest"] };
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, rename, &[d], &[]).err(),
                Some(DeclIdentityMoveError::DestinationAmbiguous {
                    incoming: d,
                    scope: lookup(ast, ast.tu, "target"),
                })
            );
        });
    }
}
