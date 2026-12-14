//! Projected namespace metadata ([namespace.def.general], [namespace.unnamed]).

use kiln_ast::decl::DeclKind;
use kiln_driver::{OpeningWrapSegment, ProjectedNamespace, SplitSide};

use super::member::clang;
use super::*;

fn function(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    let name = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == DeclKind::Function && decl.name().as_ident() == Some(name)
        })
        .expect("function in fixture")
}

const PARTIAL_SPLIT: &str = "namespace legacy {
  constexpr int keep() { return 1; }
  namespace sys {
    namespace {
      constexpr int hidden() { return 2; }
      namespace deep { constexpr int leaf() { return 7; } }
    }
    static constexpr int file_local() { return 3; }
    inline namespace v2 { constexpr int fresh() { return hidden() + file_local(); } }
    constexpr int api() { return fresh() + keep(); }
  }
}
static_assert(legacy::keep() == 1);
static_assert(legacy::sys::fresh() == 5);
static_assert(legacy::sys::api() == 6);
";

#[test]
fn metadata_for_nested_namespaces_in_a_split() {
    let source = PARTIAL_SPLIT;
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name| ast.symbols().intern(name);
            let legacy = opening(fe, "main.cpp", "legacy");
            let boundary = u32::try_from(source.find("namespace sys").unwrap()).unwrap();
            let cut = fe.sm.loc(fe.main_file.unwrap(), boundary);
            let segments = [
                OpeningWrapSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let pp = fe.pp.record().unwrap();
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[legacy],
                &segments,
                sym("acme"),
                &[],
            )
            .unwrap();
            let metadata = |name| {
                let owner = session.projected_owner(function(fe, name)).unwrap();
                assert!(matches!(owner, NsRef::New(_)), "{name}: {owner:?}");
                let metadata = session.projected_namespace(owner).unwrap();
                assert_eq!(metadata.namespace, owner);
                metadata
            };
            let v2 = metadata("fresh");
            let sys = metadata("api");
            let acme = session.projected_namespace(sys.parent.unwrap()).unwrap();
            let tu = NsRef::Real(ast.tu);
            assert_eq!(v2.parent, Some(sys.namespace));
            assert_eq!(v2.name, Some(sym("v2")));
            assert!(v2.inline && !v2.anonymous);
            assert_eq!(sys.name, Some(sym("sys")));
            assert!(!sys.inline && !sys.anonymous);
            assert!(matches!(acme.namespace, NsRef::New(_)));
            assert_eq!(acme.name, Some(sym("acme")));
            assert_eq!(acme.parent, Some(tu));
            assert!(!acme.inline && !acme.anonymous);
            assert_eq!(
                session.projected_namespace(tu),
                Ok(ProjectedNamespace {
                    namespace: tu,
                    parent: None,
                    name: None,
                    inline: false,
                    anonymous: false,
                })
            );
            assert_eq!(session.projected_owner(function(fe, "keep")), Ok(NsRef::Real(legacy)));
            assert_eq!(
                session.projected_namespace(NsRef::New(u32::MAX)),
                Err(RequalReason::NoEvidence)
            );

            let hidden = metadata("hidden");
            assert_eq!(hidden.parent, Some(sys.namespace));
            assert_eq!(hidden.name, None);
            assert!(hidden.anonymous && !hidden.inline);
            let leaf = metadata("leaf");
            assert_eq!(leaf.name, Some(sym("deep")));
            assert!(!leaf.anonymous && !leaf.inline);
            assert_eq!(leaf.parent, Some(hidden.namespace));

            let prefix = format!(
                "{}::{}",
                ast.symbols().as_str(acme.name.unwrap()),
                ast.symbols().as_str(sys.name.unwrap())
            );
            let edited = source
                .replace("  namespace sys {", "}\nnamespace acme {\n  namespace sys {")
                .replace("return fresh() + keep();", "return fresh() + legacy::keep();")
                .replace("legacy::sys::", &format!("{prefix}::"));
            clang(
                &sources,
                compat,
                &format!("{edited}\nint main() {{ return {prefix}::fresh() - 5; }}"),
                None,
            );
        });
    }
}

#[test]
fn metadata_uses_each_split_namespaces_first_opening() {
    // Separating a non-inline reopening of an inline namespace onto its own
    // projected side would drop inline-ness under `[namespace.def]/5`
    // (WP-5235), so the split refuses; when both sides start `inline`, both
    // sides keep `inline == true` along with nested anonymous inline metadata.
    let non_inline_reopen = "namespace legacy {
  inline namespace versions { constexpr int original() { return 11; } }
}
namespace legacy {
  namespace versions {
    constexpr int moved() { return 23; }
    inline namespace { constexpr int hidden() { return 5; } }
  }
}
";
    let both_inline =
        non_inline_reopen.replacen("  namespace versions {", "  inline namespace versions {", 1);
    let non_inline_sources = Sources::new("", non_inline_reopen);
    let both_inline_sources = Sources::new("", &both_inline);
    for compat in ["19", "22"] {
        non_inline_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let second = ast
                .namespace_defs()
                .filter(|d| ast.decls.get(d.decl).name().as_ident() == Some(legacy))
                .nth(1)
                .unwrap()
                .decl;
            assert_eq!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[second],
                    acme,
                    &[],
                )
                .unwrap_err(),
                RequalReason::NoEvidence,
                "c{compat}: non-inline moved opening must refuse"
            );
            let second_opening = non_inline_reopen.rfind("namespace legacy").unwrap();
            let edited = format!(
                "{}{}\nint main() {{ return legacy::original() + acme::moved() + acme::versions::hidden() - 39; }}",
                &non_inline_reopen[..second_opening],
                non_inline_reopen[second_opening..].replacen(
                    "namespace legacy",
                    "namespace acme",
                    1
                ),
            );
            clang(&non_inline_sources, compat, &edited, Some("no member named 'moved'"));
        });

        both_inline_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let second = ast
                .namespace_defs()
                .filter(|d| ast.decls.get(d.decl).name().as_ident() == Some(legacy))
                .nth(1)
                .unwrap()
                .decl;
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[second],
                acme,
                &[],
            )
            .unwrap();
            let metadata = |name| {
                let owner = session.projected_owner(function(fe, name)).unwrap();
                session.projected_namespace(owner).unwrap()
            };
            let retained = metadata("original");
            assert!(retained.inline && !retained.anonymous);
            let moved = metadata("moved");
            assert!(matches!(moved.namespace, NsRef::New(_)));
            assert!(moved.inline && !moved.anonymous);
            let hidden = metadata("hidden");
            assert!(hidden.inline && hidden.anonymous);
            assert_eq!(hidden.name, None);
            assert_eq!(hidden.parent, Some(moved.namespace));

            let second_opening = both_inline.rfind("namespace legacy").unwrap();
            let edited = format!(
                "{}{}\nint main() {{ return legacy::original() + acme::moved() + acme::hidden() - 39; }}",
                &both_inline[..second_opening],
                both_inline[second_opening..].replacen("namespace legacy", "namespace acme", 1),
            );
            clang(&both_inline_sources, compat, &edited, None);
        });
    }
}

#[test]
fn metadata_uses_canonical_merge_parent_and_inline_status() {
    let source = "namespace acme { inline namespace v2 { constexpr int resident() { return 1; } } }
namespace legacy { namespace v2 { namespace deep { constexpr int moved() { return 2; } } } }
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name| ast.symbols().intern(name);
            let legacy = opening(fe, "main.cpp", "legacy");
            let acme = opening(fe, "main.cpp", "acme");
            let old_deep = ast.enclosing_namespace(function(fe, "moved"));
            let old_v2 = ast.enclosing_namespace(ast.decls.get(old_deep).ctx().unwrap());
            let existing_v2 = ast.enclosing_namespace(function(fe, "resident"));
            let target = [sym("acme")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &target)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let merged = ProjectedNamespace {
                namespace: NsRef::Real(existing_v2),
                parent: Some(NsRef::Real(acme)),
                name: Some(sym("v2")),
                inline: true,
                anonymous: false,
            };
            assert_eq!(session.projected_namespace(NsRef::Real(old_v2)), Ok(merged));
            assert_eq!(session.projected_namespace(NsRef::Real(existing_v2)), Ok(merged));
            let owner = session.projected_owner(function(fe, "moved")).unwrap();
            let child = session.projected_namespace(owner).unwrap();
            assert_eq!(child.parent, Some(merged.namespace));
            assert_eq!(child.name, Some(sym("deep")));
            assert!(!child.inline && !child.anonymous);

            let edited = source.replace("namespace legacy", "namespace acme");
            let program = format!(
                "{edited}\nint main() {{ return acme::resident() + acme::deep::moved() - 3; }}"
            );
            clang(&sources, compat, &program, None);

            let path = [sym("outer"), sym("renamed")];
            let cf = NsCounterfactual { rename_ns: &[(legacy, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let renamed = session.projected_namespace(NsRef::Real(legacy)).unwrap();
            assert_eq!(renamed.name, Some(sym("renamed")));
            let wrapper = session.projected_namespace(renamed.parent.unwrap()).unwrap();
            assert!(matches!(wrapper.namespace, NsRef::New(_)));
            assert_eq!(wrapper.name, Some(sym("outer")));
            assert_eq!(wrapper.parent, Some(NsRef::Real(ast.tu)));
            assert!(!wrapper.inline && !wrapper.anonymous);
        });
    }
}

#[test]
fn metadata_follows_aliases_only_when_their_projected_binding_survives() {
    let source = "namespace legacy {
  constexpr int keep() { return 1; }
  namespace sys {
    inline namespace v2 { constexpr int fresh() { return 5; } }
    namespace inner = v2;
  }
}
namespace outer_al = legacy::sys::v2;
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name| ast.symbols().intern(name);
            let alias = |name| {
                ast.decls
                    .ids()
                    .find(|&d| {
                        let decl = ast.decls.get(d);
                        decl.kind() == DeclKind::NamespaceAlias && decl.name().as_ident() == Some(sym(name))
                    })
                    .unwrap()
            };
            let legacy = opening(fe, "main.cpp", "legacy");
            let boundary = u32::try_from(source.find("namespace sys").unwrap()).unwrap();
            let cut = fe.sm.loc(fe.main_file.unwrap(), boundary);
            let segments = [
                OpeningWrapSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                &segments,
                sym("acme"),
                &[],
            )
            .unwrap();
            let owner = session.projected_owner(function(fe, "fresh")).unwrap();
            let version = session.projected_namespace(owner).unwrap();
            assert!(matches!(version.namespace, NsRef::New(_)));
            assert!(version.inline && !version.anonymous);
            assert_eq!(version.name, Some(sym("v2")));
            let system = session.projected_namespace(version.parent.unwrap()).unwrap();
            assert!(matches!(system.namespace, NsRef::New(_)));
            assert_eq!(system.name, Some(sym("sys")));
            assert_eq!(session.projected_namespace(NsRef::Real(alias("inner"))), Ok(version));
            // `legacy::sys::v2` moved whole and `outer_al`'s respelling
            // (`acme::sys::v2`) certifies, so `outer_al` follows it.
            assert_eq!(session.projected_namespace(NsRef::Real(alias("outer_al"))), Ok(version));
            let edited = source.replace("  namespace sys {", "}\nnamespace acme {\n  namespace sys {");
            clang(&sources, compat, &edited, Some("no member named 'sys'"));
            let edited = edited.replace("outer_al = legacy::", "outer_al = acme::");
            let program = format!(
                "{edited}\nint main() {{ return legacy::keep() + acme::sys::inner::fresh() + outer_al::fresh() - 11; }}"
            );
            clang(&sources, compat, &program, None);
        });
    }
}

#[test]
fn metadata_refuses_alias_when_no_respelling_certifies() {
    // When no respelling certifies at the alias (for example, `acme` is a
    // macro there), the alias dangles and its projected binding refuses.
    let dangling = "namespace legacy {
  constexpr int keep() { return 1; }
  namespace sys {
    inline namespace v2 { constexpr int fresh() { return 5; } }
    namespace inner = v2;
  }
}
#define acme 1
namespace blocked_al = legacy::sys::v2;
#undef acme
";
    let dangling_sources = Sources::new("", dangling);
    for compat in ["19", "22"] {
        dangling_sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name| ast.symbols().intern(name);
            let blocked = ast
                .decls
                .ids()
                .find(|&d| {
                    let decl = ast.decls.get(d);
                    decl.kind() == DeclKind::NamespaceAlias
                        && decl.name().as_ident() == Some(sym("blocked_al"))
                })
                .unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let boundary = u32::try_from(dangling.find("namespace sys").unwrap()).unwrap();
            let cut = fe.sm.loc(fe.main_file.unwrap(), boundary);
            let segments = [
                OpeningWrapSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: legacy,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                &segments,
                sym("acme"),
                &[],
            )
            .unwrap();
            assert_eq!(
                session.projected_namespace(NsRef::Real(blocked)),
                Err(RequalReason::NoEvidence)
            );
        });
    }
}

#[test]
fn metadata_uses_the_first_unnamed_openings_inline_status_after_a_merge() {
    let legacy_first =
        "namespace legacy { inline namespace { constexpr int moved() { return 3; } } }\n";
    let destination = "namespace acme { namespace { constexpr int resident() { return 5; } } }\n";
    for (source, inline_first) in [
        (format!("{legacy_first}{destination}"), true),
        (format!("{destination}{legacy_first}"), false),
    ] {
        let sources = Sources::new("", &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let legacy = opening(fe, "main.cpp", "legacy");
                let acme = opening(fe, "main.cpp", "acme");
                let target = [ast.symbols().intern("acme")];
                let cf =
                    NsCounterfactual { rename_ns: &[(legacy, &target)], ..NsCounterfactual::NONE };
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let moved = ast.enclosing_namespace(function(fe, "moved"));
                let resident = ast.enclosing_namespace(function(fe, "resident"));
                let edited = source.replace("namespace legacy", "namespace acme");
                if inline_first {
                    let metadata = session.projected_namespace(NsRef::Real(moved)).unwrap();
                    assert_eq!(session.projected_namespace(NsRef::Real(resident)), Ok(metadata));
                    assert_eq!(metadata.parent, Some(NsRef::Real(acme)));
                    assert_eq!(metadata.name, None);
                    assert!(metadata.inline && metadata.anonymous);
                    let program = format!(
                        "{edited}\nint main() {{ return acme::moved() + acme::resident() - 8; }}"
                    );
                    clang(&sources, compat, &program, None);
                } else {
                    for input in [moved, resident] {
                        assert_eq!(
                            session.projected_namespace(NsRef::Real(input)),
                            Err(RequalReason::NoEvidence)
                        );
                    }
                    clang(&sources, compat, &edited, Some("cannot be reopened as inline"));
                }
            });
        }
    }
}

#[test]
fn metadata_follows_explicit_new_parents_and_rehomes() {
    let source = "namespace old { namespace moved { constexpr int value() { return 7; } } }";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name| ast.symbols().intern(name);
            let tu = NsRef::Real(ast.tu);
            let old = opening(fe, "main.cpp", "old");
            let moved = opening(fe, "main.cpp", "moved");
            let cf = NsCounterfactual {
                new_ns: &[
                    NewNs { parent: tu, name: sym("acme"), inline: false },
                    NewNs { parent: NsRef::New(0), name: sym("v2"), inline: true },
                ],
                rehome_ns: &[(moved, NsRef::New(1))],
                ..NsCounterfactual::NONE
            };
            let pp = fe.pp.record().unwrap();
            let original = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            let projected = RequalSession::new(ast, fe.sm, pp, &cf);
            assert_eq!(
                original.projected_namespace(NsRef::Real(moved)).unwrap().parent,
                Some(NsRef::Real(old))
            );
            let owner = projected.projected_owner(function(fe, "value")).unwrap();
            assert_eq!(owner, NsRef::Real(moved));
            let parent = projected.projected_namespace(owner).unwrap().parent.unwrap();
            let version = projected.projected_namespace(parent).unwrap();
            assert_eq!(version.name, Some(sym("v2")));
            assert!(version.inline && !version.anonymous);
            let root = projected.projected_namespace(version.parent.unwrap()).unwrap();
            assert_eq!(root.name, Some(sym("acme")));
            assert_eq!(root.parent, Some(tu));
            assert!(!root.inline && !root.anonymous);
        });
    }
}
