//! Retained lookup in the two alternatives of an opening split ([namespace.udir],
//! [basic.lookup.qual] and [namespace.alias]; WP-5231).

use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitDirectiveId, SplitDirectivePair,
    SplitGuardedImport, SplitNamespaceBinding, SplitNomination, SplitNomineeEmptiness, SplitSide,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

const HEADER: &str = "namespace legacy::yaml {
struct Node { void method(); };
void retained();
template<class T> struct Traits;
}
";
const SOURCE_START: &str = "#include \"lookup.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace yaml;
Moved *moved;
Node *old;
";
const GUARD: &str = "namespace mason { namespace yaml {} }\nusing namespace ::mason::yaml;\n";
const MAIN: &str = "\nint main() { return moved != nullptr || old != nullptr; }\n";
const GUARD_ID: u64 = 0x5231;

struct SplitNames {
    root_directive: DeclId,
    retained_directive: DeclId,
    legacy: NsRef,
    yaml: NsRef,
    tu: NsRef,
}

impl SplitNames {
    fn at(fe: &FrontEnd<'_, '_>, source: &str) -> Self {
        let directive_at = |spelling, token| {
            let id = name_row(fe, source, spelling, token, RefRole::UsingDirective);
            fe.ast.written_refs.get(id).enclosing.unwrap()
        };
        let root_directive = directive_at("using namespace legacy;", "legacy");
        let retained_directive = directive_at("using namespace yaml;", "yaml");
        let target = |directive| {
            NsRef::Real(fe.ast.primary_context(fe.ast.using_target(directive).unwrap()))
        };
        Self {
            root_directive,
            retained_directive,
            legacy: target(root_directive),
            yaml: target(retained_directive),
            tu: NsRef::Real(fe.ast.tu),
        }
    }

    fn binding(&self, target: NsRef, directive: DeclId) -> SplitNomination {
        SplitNomination { scope: self.tu, directive: SplitDirectiveId::Written(directive), target }
    }
}

fn loc(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> Loc {
    let offset = source.rfind(spelling).unwrap_or_else(|| panic!("missing {spelling}"))
        + spelling.find(token).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn name_row(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    spelling: &str,
    token: &str,
    role: RefRole,
) -> WrittenRefId {
    let at = loc(fe, source, spelling, token);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.range.lo == at && row.role == role).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {token} in {spelling}"))
}

fn moved(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn pair_session<'a>(
    fe: &'a FrontEnd<'a, '_>,
    source: &str,
    names: &SplitNames,
    openings: (&[DeclId], &[OpeningWrapSegment]),
    stub_before: Option<&str>,
) -> RequalSession<'a, 'static> {
    let sym = |name| fe.ast.symbols().intern(name);
    let root = [sym("mason")];
    let path = [sym("legacy"), sym("yaml")];
    let stub = [root[0], path[1]];
    RequalSession::with_split_directive_pair(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        openings,
        root[0],
        &[AddedUsingDirective {
            at: loc(fe, source, "using namespace yaml;", ""),
            written: &root,
            rooted: true,
            target: &root,
            at_boundary: None,
        }],
        SplitDirectivePair {
            retained_directive: names.retained_directive,
            retained: &path,
            guard: stub_before.map(|before| SplitGuardedImport {
                at: loc(fe, source, before, ""),
                target: &stub,
                id: GUARD_ID,
            }),
        },
    )
    .unwrap_or_else(|err| panic!("{source}\nstub before {stub_before:?}: {err:?}"))
}

fn edited(source: &str) -> String {
    source.replacen("namespace legacy { struct Moved", "namespace mason { struct Moved", 1).replace(
        "using namespace yaml;",
        "using namespace ::mason;\nusing namespace ::legacy::yaml;",
    )
}

fn insert_guard(source: &str, before: &str) -> String {
    source.replace(before, &format!("{GUARD}{before}"))
}

fn projected_child(
    session: &RequalSession<'_, '_>,
    binding: &SplitNamespaceBinding,
    expected: NsRef,
) {
    let [retained @ NsRef::Real(_), moved @ NsRef::New(_)] = binding.nominees.as_slice() else {
        panic!("expected the old and new nominees: {binding:?}");
    };
    assert_eq!(*retained, expected);
    let child = session.projected_namespace(*moved).unwrap();
    assert_eq!(child.parent, Some(NsRef::New(0)));
}

fn check_yaml_binding(
    session: &RequalSession<'_, '_>,
    names: &SplitNames,
    binding: &SplitNamespaceBinding,
    direct: bool,
    ambiguous: bool,
    context: &str,
) {
    assert_eq!(binding.scope, Some(if direct { names.legacy } else { names.tu }), "{context}");
    assert_eq!(binding.ambiguous, ambiguous, "{context}");
    if ambiguous {
        projected_child(session, binding, names.yaml);
    } else {
        assert_eq!(binding.nominees, [names.yaml], "{context}");
    }
    let mut expected = Vec::new();
    if !direct {
        expected.push(names.binding(names.legacy, names.root_directive));
    }
    if ambiguous {
        expected.push(SplitNomination {
            scope: names.tu,
            directive: SplitDirectiveId::Inserted(0),
            target: NsRef::New(0),
        });
    }
    assert_eq!(binding.nominations, expected, "{context}");
}

#[test]
fn retained_alias_and_qualifier_heads_report_their_winning_scope() {
    let heads = [
        ("yaml::Node *ordinary;", "Node", RefRole::Type, false),
        ("namespace y = yaml; y::Node *via_alias;", "yaml", RefRole::NamespaceAlias, false),
        (
            "void use() { namespace y = yaml; y::Node *p; (void)p; }",
            "yaml",
            RefRole::NamespaceAlias,
            false,
        ),
        ("void yaml::retained() {}", "retained", RefRole::Redecl, false),
        ("namespace legacy { void yaml::retained() {} }", "retained", RefRole::Redecl, true),
        ("template<> struct yaml::Traits<int> {};", "Traits", RefRole::SpecTarget, false),
        ("struct Host { friend struct yaml::Node; };", "Node", RefRole::Elaborated, false),
        ("void ::yaml::retained() {}", "retained", RefRole::Redecl, false),
        ("::yaml::Node *ordinary;", "Node", RefRole::Type, false),
    ];
    for compat in ["19", "22"] {
        for (head, token, role, direct) in heads {
            let source = format!("{SOURCE_START}{head}{MAIN}");
            let sources = Sources::new(HEADER, &source);
            sources.check(compat, |fe| {
                let names = SplitNames::at(fe, &source);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                let opening = opening(fe, "main.cpp", "legacy");
                let row = name_row(fe, &source, head, token, role);
                let qualifier = (role != RefRole::NamespaceAlias)
                    .then(|| name_row(fe, &source, head, "yaml", RefRole::Nns));
                let node = name_row(fe, &source, "Node *old;", "Node", RefRole::Type);
                let moved_row = name_row(fe, &source, "Moved *moved;", "Moved", RefRole::Type);
                let old_path =
                    ["legacy", "yaml"].map(|name| fe.ast.symbols().intern(name)).to_vec();

                for guard in [None, Some("Moved *moved;")] {
                    let context = format!("c{compat}, {head}, guard={guard:?}");
                    let pair =
                        pair_session(fe, &source, &names, (&[opening], &[moved(opening)]), guard);
                    let verdict = pair.retained_namespace_lookup(row).expect(&context);
                    if let Some(qualifier) = qualifier {
                        assert_eq!(
                            pair.retained_namespace_lookup(qualifier).expect(&context),
                            verdict,
                            "{context}"
                        );
                    }
                    assert_eq!(verdict.rooted_retained, Ok(old_path.clone()), "{context}");
                    let [binding] = verdict.components.as_slice() else {
                        panic!("{context}: {verdict:?}");
                    };
                    check_yaml_binding(
                        &pair,
                        &names,
                        binding,
                        direct,
                        guard.is_some() && !direct,
                        &context,
                    );
                    let node_binding = pair.retained_namespace_lookup(node).expect(&context);
                    assert_eq!(node_binding.rooted_retained, Ok(old_path.clone()), "{context}");
                    assert_eq!(
                        node_binding.components,
                        [SplitNamespaceBinding {
                            scope: Some(names.tu),
                            nominees: vec![names.yaml],
                            ambiguous: false,
                            nominations: vec![names.binding(names.yaml, names.retained_directive)],
                        }],
                        "{context}"
                    );
                    let moved_binding = pair.retained_namespace_lookup(moved_row).expect(&context);
                    assert_eq!(moved_binding.components[0].nominees, [NsRef::New(0)], "{context}");
                    assert_eq!(
                        moved_binding.rooted_retained,
                        Err(RequalReason::QualifierUnstable),
                        "{context}"
                    );
                    let expected = if guard.is_some() {
                        SplitNomineeEmptiness::AddedDirective(SplitDirectiveId::Guarded(GUARD_ID))
                    } else {
                        SplitNomineeEmptiness::Empty
                    };
                    assert_eq!(pair.split_nominee_emptiness(yaml), Ok(expected), "{context}");
                }
            });

            let certify_type = "static_assert(__is_same(decltype(old), ::legacy::yaml::Node*));\n";
            let original = format!("{source}\n{certify_type}");
            let without_guard = edited(&original);
            let with_guard = insert_guard(&without_guard, "Moved *moved;");
            clang(&sources, compat, &original, None);
            clang(&sources, compat, &without_guard, None);
            clang(
                &sources,
                compat,
                &with_guard,
                (!direct).then_some("reference to 'yaml' is ambiguous"),
            );
            let written_prefix = if head.contains("::yaml::") { "::yaml" } else { "yaml" };
            let repaired = head.replacen(written_prefix, "::legacy::yaml", 1);
            clang(&sources, compat, &with_guard.replace(head, &repaired), None);
        }
    }
}

#[test]
fn an_independently_emitted_empty_opening_still_ambiguous_without_the_guard() {
    const OWN: &str = "namespace legacy { struct Moved {}; namespace yaml { struct Own {}; } }";
    const HEAD: &str = "void yaml::retained() {}";
    let source = format!(
        "{}{HEAD}{MAIN}",
        SOURCE_START.replace("namespace legacy { struct Moved {}; }", OWN,)
    );
    let sources = Sources::new(HEADER, &source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let names = SplitNames::at(fe, &source);
            let NsRef::Real(retained) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            let nested = opening(fe, "main.cpp", "yaml");
            let cut = loc(fe, &source, "struct Own", "");
            let segments = [root, nested]
                .map(|opening| {
                    [
                        OpeningWrapSegment {
                            opening,
                            start: None,
                            end: Some(cut),
                            side: SplitSide::Moved,
                        },
                        OpeningWrapSegment {
                            opening,
                            start: Some(cut),
                            end: None,
                            side: SplitSide::Retained,
                        },
                    ]
                })
                .concat();
            let session = pair_session(fe, &source, &names, (&[root], &segments), None);
            assert_eq!(session.split_nominee_emptiness(retained), Ok(SplitNomineeEmptiness::Empty));
            let row = name_row(fe, &source, HEAD, "yaml", RefRole::Nns);
            let answer = session.retained_namespace_lookup(row).unwrap();
            let [binding] = answer.components.as_slice() else { panic!("{answer:?}") };
            check_yaml_binding(&session, &names, binding, false, true, "independent empty opening");
        });
        let applied = edited(&source).replace(
            "namespace mason { struct Moved {}; namespace yaml { struct Own {}; } }",
            "namespace mason { struct Moved {}; namespace yaml {} }\n\
             namespace legacy { namespace yaml { struct Own {}; } }",
        );
        clang(&sources, compat, &applied, Some("reference to 'yaml' is ambiguous"));
        clang(&sources, compat, &applied.replace(HEAD, "void ::legacy::yaml::retained() {}"), None);
    }
}

#[test]
fn a_productive_late_include_defeats_emptiness_and_the_guard_is_positioned() {
    const HEAD: &str = "void yaml::retained() {}";
    const AFTER_HEAD: &str = "int marker;";
    let source =
        format!("{SOURCE_START}{HEAD}\n{AFTER_HEAD}\n#include \"late.h\"\nLater *late;{MAIN}");
    let original_late = "namespace legacy::yaml { struct Later {}; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new(HEADER, &source);
        let late_path = sources.0.join("late.h");
        std::fs::write(&late_path, original_late).unwrap();
        sources.check(compat, |fe| {
            let names = SplitNames::at(fe, &source);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let roots = [opening(fe, "main.cpp", "legacy"), opening(fe, "late.h", "legacy")];
            let segments = roots.map(moved);
            let head = name_row(fe, &source, HEAD, "retained", RefRole::Redecl);
            for guard in [None, Some(HEAD), Some(AFTER_HEAD)] {
                let session = pair_session(fe, &source, &names, (&roots, &segments), guard);
                let emptiness = session.split_nominee_emptiness(yaml).unwrap();
                let SplitNomineeEmptiness::Declaration(decl) = emptiness else {
                    panic!("c{compat}, guard={guard:?}: {emptiness:?}");
                };
                assert_eq!(
                    fe.ast.decls.get(decl).name().as_ident(),
                    Some(fe.ast.symbols().intern("Later"))
                );
                let answer = session.retained_namespace_lookup(head).unwrap();
                let [binding] = answer.components.as_slice() else { panic!("{answer:?}") };
                assert_eq!(binding.scope, Some(names.tu));
                assert_eq!(binding.ambiguous, guard == Some(HEAD));
                if guard == Some(HEAD) {
                    projected_child(&session, binding, names.yaml);
                } else {
                    assert_eq!(binding.nominees, [names.yaml]);
                }
            }
        });
        clang(&sources, compat, &source, None);
        std::fs::write(&late_path, original_late.replace("legacy", "mason")).unwrap();
        let applied = edited(&source);
        clang(&sources, compat, &applied, Some("unknown type name 'Later'"));
        clang(
            &sources,
            compat,
            &insert_guard(&applied, HEAD),
            Some("reference to 'yaml' is ambiguous"),
        );
        clang(&sources, compat, &insert_guard(&applied, AFTER_HEAD), None);
    }
}

#[test]
fn guard_identity_appears_only_for_a_contributing_nomination() {
    const HEAD: &str = "inner::Child *child;";
    let hdr = format!("{HEADER}\nnamespace legacy::yaml::inner {{ struct Child {{}}; }}\n");
    let source = format!(
        "{}{HEAD}{MAIN}",
        SOURCE_START
            .replace("struct Moved {};", "struct Moved {}; namespace yaml { namespace inner {} }",)
    );
    let sources = Sources::new(&hdr, &source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let names = SplitNames::at(fe, &source);
            let root = opening(fe, "main.cpp", "legacy");
            let retained_inner = fe.ast.primary_context(opening(fe, "lookup.h", "inner"));
            let inner = NsRef::Real(retained_inner);
            let row = name_row(fe, &source, HEAD, "inner", RefRole::Nns);
            for guard in [None, Some(HEAD)] {
                let session = pair_session(fe, &source, &names, (&[root], &[moved(root)]), guard);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                assert_eq!(
                    session.split_nominee_emptiness(yaml),
                    Ok(SplitNomineeEmptiness::Declaration(retained_inner))
                );
                let answer = session.retained_namespace_lookup(row).unwrap();
                let [binding] = answer.components.as_slice() else { panic!("{answer:?}") };
                assert_eq!(binding.scope, Some(names.tu));
                assert_eq!(binding.ambiguous, guard.is_some());
                let retained_nomination = names.binding(names.yaml, names.retained_directive);
                if guard.is_some() {
                    let [retained, relocated @ NsRef::New(_)] = binding.nominees.as_slice() else {
                        panic!("{binding:?}");
                    };
                    assert_eq!(*retained, inner);
                    let moved_yaml =
                        session.projected_namespace(*relocated).unwrap().parent.unwrap();
                    assert_eq!(
                        binding.nominations,
                        [
                            retained_nomination,
                            SplitNomination {
                                scope: names.tu,
                                directive: SplitDirectiveId::Guarded(GUARD_ID),
                                target: moved_yaml,
                            }
                        ]
                    );
                    assert_eq!(session.retained_namespace_lookup(row), Ok(answer));
                } else {
                    assert_eq!(binding.nominees, [inner]);
                    assert_eq!(binding.nominations, [retained_nomination]);
                }
            }
        });
        let applied = edited(&source);
        clang(&sources, compat, &applied, None);
        let guarded = insert_guard(&applied, HEAD);
        clang(&sources, compat, &guarded, Some("reference to 'inner' is ambiguous"));
        clang(
            &sources,
            compat,
            &guarded.replace(HEAD, "::legacy::yaml::inner::Child *child;"),
            None,
        );
    }
}

#[test]
fn retained_declarator_replays_even_when_a_rooted_replacement_would_glue() {
    const HEAD: &str = "R yaml::retained() { return 7; }";
    let hdr = HEADER.replace("void retained();", "int retained();");
    let source = format!(
        "{SOURCE_START}using R = int;\n{HEAD}\n\
         int main() {{ return ::legacy::yaml::retained() != 7; }}\n"
    );
    let sources = Sources::new(&hdr, &source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let names = SplitNames::at(fe, &source);
            let root = opening(fe, "main.cpp", "legacy");
            let row = name_row(fe, &source, HEAD, "retained", RefRole::Redecl);
            for guard in [None, Some(HEAD)] {
                let session = pair_session(fe, &source, &names, (&[root], &[moved(root)]), guard);
                let answer = session.retained_namespace_lookup(row).unwrap();
                assert_eq!(answer.rooted_retained, Err(RequalReason::QualifierGlues));
                let [binding] = answer.components.as_slice() else { panic!("{answer:?}") };
                check_yaml_binding(&session, &names, binding, false, guard.is_some(), HEAD);
            }
        });
        clang(&sources, compat, &source, None);
        let rooted = source.replace(HEAD, "R ::legacy::yaml::retained() { return 7; }");
        clang(&sources, compat, &rooted, Some("not a class, namespace, or enumeration"));
        let guarded = insert_guard(&edited(&source), HEAD);
        clang(&sources, compat, &guarded, Some("reference to 'yaml' is ambiguous"));
        let repaired = guarded.replace(HEAD, "R (::legacy::yaml::retained)() { return 7; }");
        clang(&sources, compat, &repaired, None);
    }
}
