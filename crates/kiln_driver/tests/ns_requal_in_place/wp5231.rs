//! Retained lookup in the two alternatives of an opening split ([namespace.udir],
//! [basic.lookup.qual], [namespace.alias], [namespace.def], [cpp.pre],
//! [module.import], [dcl.link], [namespace.unnamed] and [basic.scope.namespace];
//! WP-5231, WP-5236).

use std::process::Command;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::ns_lookup::{SplitSegment, SplitUsingDirective};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{
    AddedUsingDirective, BoundarySide, Io, OpeningWrapSegment, SharedWriter, SplitDirectiveId,
    SplitDirectivePair, SplitGuardedImport, SplitNamespaceBinding, SplitNomination,
    SplitNomineeEmptiness, SplitSegmentRefusal, SplitSide,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, PpRecord, Preprocessor, RecordCarry};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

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

#[derive(Clone, Copy)]
pub(super) struct Unit<'a> {
    pub(super) ast: &'a Ast,
    pub(super) sm: &'a SourceManager,
    pub(super) pp: &'a PpRecord,
    pub(super) main_file: FileId,
}

impl<'a> Unit<'a> {
    pub(super) fn from_front_end(fe: &'a FrontEnd<'a, '_>) -> Self {
        Self {
            ast: fe.ast,
            sm: fe.sm,
            pp: fe.pp.record().unwrap(),
            main_file: fe.main_file.unwrap(),
        }
    }

    fn loc(self, source: &str, spelling: &str, token: &str) -> Loc {
        let offset = source.rfind(spelling).unwrap_or_else(|| panic!("missing {spelling}"))
            + spelling.find(token).unwrap();
        self.sm.loc(self.main_file, u32::try_from(offset).unwrap())
    }

    fn name_row(self, source: &str, spelling: &str, token: &str, role: RefRole) -> WrittenRefId {
        let at = self.loc(source, spelling, token);
        self.ast
            .written_refs
            .iter()
            .find_map(|(id, row)| (row.range.lo == at && row.role == role).then_some(id))
            .unwrap_or_else(|| panic!("missing {role:?} row for {token} in {spelling}"))
    }

    fn openings(self, file: &str, name: &str) -> Vec<DeclId> {
        self.ast
            .namespace_defs()
            .filter(|n| {
                let Some((id, _)) = self.sm.offset_of(n.namespace_kw) else { return false };
                Path::new(self.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                    && self
                        .ast
                        .decls
                        .get(n.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| self.ast.symbols().as_str(s) == name)
            })
            .map(|n| n.decl)
            .collect()
    }
}

impl SplitNames {
    fn at(fe: &FrontEnd<'_, '_>, source: &str) -> Self {
        Self::in_unit(Unit::from_front_end(fe), source)
    }

    fn in_unit(unit: Unit<'_>, source: &str) -> Self {
        let directive_at = |spelling, token| {
            let id = unit.name_row(source, spelling, token, RefRole::UsingDirective);
            unit.ast.written_refs.get(id).enclosing.unwrap()
        };
        let root_directive = directive_at("using namespace legacy;", "legacy");
        let retained_directive = directive_at("using namespace yaml;", "yaml");
        let target = |directive| {
            NsRef::Real(unit.ast.primary_context(unit.ast.using_target(directive).unwrap()))
        };
        Self {
            root_directive,
            retained_directive,
            legacy: target(root_directive),
            yaml: target(retained_directive),
            tu: NsRef::Real(unit.ast.tu),
        }
    }

    fn binding(&self, target: NsRef, directive: DeclId) -> SplitNomination {
        SplitNomination { scope: self.tu, directive: SplitDirectiveId::Written(directive), target }
    }
}

fn loc(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> Loc {
    Unit::from_front_end(fe).loc(source, spelling, token)
}

fn name_row(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    spelling: &str,
    token: &str,
    role: RefRole,
) -> WrittenRefId {
    Unit::from_front_end(fe).name_row(source, spelling, token, role)
}

fn moved(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn retained_seg(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Retained }
}

fn own_yaml_segments(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    root: DeclId,
    nested: DeclId,
) -> Vec<OpeningWrapSegment> {
    let cut = loc(fe, source, "struct Own", "");
    [root, nested]
        .map(|opening| {
            [
                OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Moved },
                OpeningWrapSegment {
                    opening,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ]
        })
        .concat()
}

fn try_pair_session_with<'a>(
    unit: Unit<'a>,
    source: &str,
    retained_directive: DeclId,
    openings: (&[DeclId], &[OpeningWrapSegment]),
    paths: (&[&str], &[&str]),
    stub_before: Option<&str>,
    extra_added: &[AddedUsingDirective<'_>],
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let sym = |name| unit.ast.symbols().intern(name);
    let root = [sym("mason")];
    let retained: Vec<_> = paths.0.iter().copied().map(sym).collect();
    let stub: Vec<_> = paths.1.iter().copied().map(sym).collect();
    let mut added = vec![AddedUsingDirective {
        at: unit.loc(source, "using namespace yaml;", ""),
        written: &root,
        rooted: true,
        target: &root,
        at_boundary: None,
    }];
    added.extend_from_slice(extra_added);
    RequalSession::with_split_directive_pair(
        unit.ast,
        unit.sm,
        unit.pp,
        openings,
        root[0],
        &added,
        SplitDirectivePair {
            retained_directive,
            retained: &retained,
            guard: stub_before.map(|before| SplitGuardedImport {
                at: unit.loc(source, before, ""),
                target: &stub,
                id: GUARD_ID,
            }),
        },
    )
}

fn pair_session<'a>(
    fe: &'a FrontEnd<'a, '_>,
    source: &str,
    names: &SplitNames,
    openings: (&[DeclId], &[OpeningWrapSegment]),
    stub_before: Option<&str>,
) -> RequalSession<'a, 'static> {
    try_pair_session_with(
        Unit::from_front_end(fe),
        source,
        names.retained_directive,
        openings,
        (&["legacy", "yaml"], &["mason", "yaml"]),
        stub_before,
        &[],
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

const OWN_YAML: &str = "namespace legacy { struct Moved {}; namespace yaml { struct Own {}; } }";

pub(super) fn with_restored_pch(
    dir: &Path,
    header: &str,
    consumer: &str,
    compat: &str,
    check: impl FnOnce(Unit<'_>),
) {
    let hdr_path = dir.join("lookup.h");
    let pch_path = dir.join("lookup.pch");
    let main_path = dir.join("main.cpp");
    std::fs::write(&hdr_path, header).unwrap();
    std::fs::write(&main_path, consumer).unwrap();
    let pch_args = vec![
        "-std=c++20".to_owned(),
        format!("-fclang-compat={compat}"),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-decl-extents".to_owned(),
        "-fkiln-pp-record".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
        "-x".to_owned(),
        "c++-header".to_owned(),
        hdr_path.to_str().unwrap().to_owned(),
        "-o".to_owned(),
        pch_path.to_str().unwrap().to_owned(),
    ];
    let code = kiln_driver::run_as(
        "kiln++",
        &pch_args,
        Io {
            stdout: Box::new(std::io::sink()),
            stderr: SharedWriter::new(std::io::sink()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(code, 0, "compat {compat} PCH build failed");

    let pch_bytes = std::fs::read(&pch_path).unwrap();
    let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
    let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: SourceManager = reader.get().expect("SourceManager");
    assert!(sm.has_snapshot_prefix(), "compat {compat}: expected snapshot prefix");
    let interner: Arc<Interner> = reader.get().expect("Interner");
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let mut pp_opts = PpOptions::new(Std::Cxx20);
    pp_opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let mut popts = ParseOptions {
        std: Std::Cxx20,
        written_refs: true,
        decl_extents: true,
        ..ParseOptions::default()
    };
    popts.clang_compat = compat.parse::<u32>().unwrap();
    let target =
        Target::from_triple(kiln_driver::toolchain::Target::host().triple).expect("host target");
    let mut sema = kiln_parse::new_sema(
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    assert_eq!(pp.snap_restore_record(&mut reader).expect("PpRecord"), RecordCarry::Restored);
    assert_eq!(reader.remaining(), 0, "compat {compat}: trailing snapshot bytes");
    sema.ast.written_refs.begin_ns_layout();
    let main_id =
        sm.add_virtual(&main_path.to_string_lossy(), consumer.to_owned()).expect("main file");
    pp.enter_next_main_file(main_id).expect("enter main file");
    pp.record_directive_sites();
    let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "compat {compat}: consumer parse errors");
    check(Unit { ast: &tu.ast, sm: &sm, pp: pp.record().expect("pp record"), main_file: main_id });
}

/// `[cpp.pre]`: a restored precompiled-header snapshot prefix prevents
/// whole-unit emptiness certification in both the unguarded and guarded
/// alternatives.
#[test]
fn pch_prefix_refuses_nominee_emptiness_in_both_alternatives() {
    let consumer =
        format!("{}{MAIN}", SOURCE_START.strip_prefix("#include \"lookup.h\"\n").unwrap());
    for compat in ["19", "22"] {
        let sources = Sources::new(HEADER, &consumer);
        with_restored_pch(&sources.0, HEADER, &consumer, compat, |unit| {
            let names = SplitNames::in_unit(unit, &consumer);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let [root] = unit.openings("main.cpp", "legacy").try_into().unwrap();
            for guard in [None, Some("Moved *moved;")] {
                let session = try_pair_session_with(
                    unit,
                    &consumer,
                    names.retained_directive,
                    (&[root], &[moved(root)]),
                    (&["legacy", "yaml"], &["mason", "yaml"]),
                    guard,
                    &[],
                )
                .unwrap_or_else(|err| panic!("c{compat}, guard={guard:?}: {err:?}"));
                assert_eq!(
                    session.split_nominee_emptiness(yaml),
                    Err(RequalReason::NoEvidence),
                    "c{compat}, guard={guard:?}"
                );
            }
        });
    }
}

/// `[module.import]`: an imported module prevents whole-unit emptiness
/// certification in both the unguarded and guarded alternatives.
#[test]
fn module_import_refuses_nominee_emptiness_in_both_alternatives() {
    let source = format!("import prefix;\n{SOURCE_START}{MAIN}");
    let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for compat in ["19", "22"] {
        let sources = Sources::new(HEADER, &source);
        std::fs::write(sources.0.join("prefix.cppm"), "export module prefix;\n").unwrap();
        let output = Command::new(&compiler)
            .current_dir(&sources.0)
            .args(["-std=c++20", &format!("-fclang-compat={compat}")])
            .args(["--precompile", "prefix.cppm", "-o", "prefix.pcm"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let module = format!("-fmodule-file=prefix={}", sources.0.join("prefix.pcm").display());
        sources.check_with_args(compat, &["-std=c++20", &module], |fe| {
            let names = SplitNames::at(fe, &source);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            for guard in [None, Some("Moved *moved;")] {
                let session = pair_session(fe, &source, &names, (&[root], &[moved(root)]), guard);
                assert_eq!(
                    session.split_nominee_emptiness(yaml),
                    Err(RequalReason::NoEvidence),
                    "c{compat}, guard={guard:?}"
                );
            }
        });
    }
}

/// `[namespace.alias]`, `[namespace.udir]`: block-scope namespace aliases and
/// using-directives that can nominate the prospective moved namespace refuse
/// emptiness, while unrelated-name block aliases stay empty.
#[test]
fn block_scope_alias_and_directive_refuse_emptiness() {
    let base = SOURCE_START.replace("namespace legacy { struct Moved {}; }", OWN_YAML);
    let with_extra = |extra| {
        format!(
            "{}{MAIN}",
            base.replace("using namespace legacy;", &format!("{extra}using namespace legacy;"))
        )
    };
    let refusals = [
        (
            "block alias",
            "namespace legacy { struct Second {}; inline void f() { namespace Y = yaml; } }\n",
            true,
        ),
        (
            "block udir",
            "namespace legacy { struct Second {}; inline void f() { using namespace yaml; } }\n",
            true,
        ),
        (
            "same-name other block alias",
            "namespace other { namespace yaml {} inline void g() { namespace Y = yaml; } }\n",
            false,
        ),
    ];
    for compat in ["19", "22"] {
        for (label, extra, has_second) in refusals {
            let source = with_extra(extra);
            Sources::new(HEADER, &source).check(compat, |fe| {
                let unit = Unit::from_front_end(fe);
                let names = SplitNames::at(fe, &source);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                let roots = unit.openings("main.cpp", "legacy");
                let nested = opening(fe, "main.cpp", "yaml");
                let mut segments = own_yaml_segments(fe, &source, roots[0], nested);
                if has_second {
                    segments.push(moved(roots[1]));
                }
                let session = pair_session(fe, &source, &names, (&roots, &segments), None);
                assert_eq!(
                    session.split_nominee_emptiness(yaml),
                    Err(RequalReason::NoEvidence),
                    "c{compat}, {label}"
                );
            });
        }

        let control = with_extra(
            "namespace other { struct X {}; } inline void g() { namespace Z = other; }\n",
        );
        Sources::new(HEADER, &control).check(compat, |fe| {
            let names = SplitNames::at(fe, &control);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            let nested = opening(fe, "main.cpp", "yaml");
            let segments = own_yaml_segments(fe, &control, root, nested);
            let session = pair_session(fe, &control, &names, (&[root], &segments), None);
            assert_eq!(
                session.split_nominee_emptiness(yaml),
                Ok(SplitNomineeEmptiness::Empty),
                "c{compat}, unrelated block alias"
            );
        });
    }
}

/// `[namespace.alias]`, `[namespace.udir]`: namespace-scope aliases and
/// using-directives nominating the moved namespace report their declaration.
#[test]
fn namespace_scope_alias_and_directive_defeat_emptiness() {
    let base = SOURCE_START.replace("namespace legacy { struct Moved {}; }", OWN_YAML);
    for compat in ["19", "22"] {
        for (extra, spelling, role, expected_name) in [
            (
                "namespace legacy { struct Second {}; namespace Y = yaml; }\n",
                "namespace Y = yaml;",
                RefRole::NamespaceAlias,
                Some("Y"),
            ),
            (
                "namespace legacy { struct Second {}; using namespace /*moved*/ yaml; }\n",
                "using namespace /*moved*/ yaml;",
                RefRole::UsingDirective,
                None,
            ),
        ] {
            let source = format!(
                "{}{MAIN}",
                base.replace("using namespace legacy;", &format!("{extra}using namespace legacy;"))
            );
            Sources::new(HEADER, &source).check(compat, |fe| {
                let unit = Unit::from_front_end(fe);
                let names = SplitNames::at(fe, &source);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                let [first, second] = unit.openings("main.cpp", "legacy").try_into().unwrap();
                let nested = opening(fe, "main.cpp", "yaml");
                let mut segments = own_yaml_segments(fe, &source, first, nested);
                segments.push(moved(second));
                let session =
                    pair_session(fe, &source, &names, (&[first, second], &segments), None);
                let row = name_row(fe, &source, spelling, "yaml", role);
                let decl = fe.ast.written_refs.get(row).enclosing.unwrap();
                assert_eq!(
                    session.split_nominee_emptiness(yaml),
                    Ok(SplitNomineeEmptiness::Declaration(decl)),
                    "c{compat}, {spelling}"
                );
                if let Some(name) = expected_name {
                    assert_eq!(
                        fe.ast.decls.get(decl).name().as_ident(),
                        Some(fe.ast.symbols().intern(name)),
                        "c{compat}, {spelling}"
                    );
                }
            });
        }
    }
}

/// `[namespace.alias]`, `[namespace.def]`: an unproved namespace-scope
/// alias nomination or an unproved member placement refuses emptiness.
#[test]
fn unproved_namespace_scope_nomination_and_placement_refuse_emptiness() {
    let base = SOURCE_START.replace("namespace legacy { struct Moved {}; }", OWN_YAML);
    let before_own = format!(
        "{}{MAIN}",
        base.replace(
            OWN_YAML,
            &format!("namespace legacy {{ struct Second {{}}; namespace Y = yaml; }}\n{OWN_YAML}"),
        )
    );
    let straddle_src = format!(
        "{}{MAIN}",
        SOURCE_START.replace(
            "namespace legacy { struct Moved {}; }",
            "namespace legacy { struct Moved {}; \
             namespace yaml { struct Straddle { int a; int b; }; } }",
        )
    );
    for compat in ["19", "22"] {
        Sources::new(HEADER, &before_own).check(compat, |fe| {
            let unit = Unit::from_front_end(fe);
            let names = SplitNames::at(fe, &before_own);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let [first, second] = unit.openings("main.cpp", "legacy").try_into().unwrap();
            let nested = opening(fe, "main.cpp", "yaml");
            let mut segments = vec![moved(first)];
            segments.extend(own_yaml_segments(fe, &before_own, second, nested));
            let session =
                pair_session(fe, &before_own, &names, (&[first, second], &segments), None);
            assert_eq!(
                session.split_nominee_emptiness(yaml),
                Err(RequalReason::NoEvidence),
                "c{compat}, undeclared moved alias"
            );
        });

        Sources::new(HEADER, &straddle_src).check(compat, |fe| {
            let names = SplitNames::at(fe, &straddle_src);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            let nested = opening(fe, "main.cpp", "yaml");
            let cut = loc(fe, &straddle_src, "int b;", "");
            let segments = [root, nested]
                .map(|op| {
                    [
                        SplitSegment {
                            opening: op,
                            start: None,
                            end: Some(cut),
                            side: SplitSide::Moved,
                        },
                        SplitSegment {
                            opening: op,
                            start: Some(cut),
                            end: None,
                            side: SplitSide::Retained,
                        },
                    ]
                })
                .concat();
            let mason = fe.ast.symbols().intern("mason");
            let lookup =
                NamespaceLookupAt::with_split_segments(fe.ast, fe.sm, &segments, mason, &[])
                    .unwrap();
            let err = lookup.split_nominee_emptiness(yaml).unwrap_err();
            assert!(
                matches!(
                    err,
                    NsViewError::Unanswerable(d)
                        if fe.ast.decls.get(d).name().as_ident()
                            == Some(fe.ast.symbols().intern("Straddle"))
                ),
                "c{compat}, straddling member: {err:?}"
            );
        });
    }
}

/// `[namespace.udir]`, `[cpp.replace.general]`: a certified retained
/// respelling resolves an ambiguous nomination for the emptiness query.
/// A macro-delivered nomination remains ambiguous and refuses the query.
#[test]
fn ambiguous_directive_emptiness_depends_on_a_certified_respelling() {
    use kiln_driver::respell_admissible;

    let base = SOURCE_START.replace("namespace legacy { struct Moved {}; }", OWN_YAML);
    let source = format!(
        "{}{MAIN}",
        base.replace(
            "using namespace yaml;",
            "using namespace yaml;\nusing namespace /*ambig*/ yaml;"
        )
    );
    let macro_source = source.replace(
        "using namespace /*ambig*/ yaml;",
        "#define NOMINEE yaml\nusing namespace NOMINEE;",
    );
    for compat in ["19", "22"] {
        for (source, macro_written) in [(&source, false), (&macro_source, true)] {
            Sources::new(HEADER, source).check(compat, |fe| {
                let names = SplitNames::at(fe, source);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                let root = opening(fe, "main.cpp", "legacy");
                let nested = opening(fe, "main.cpp", "yaml");
                let segments = own_yaml_segments(fe, source, root, nested);
                let session = pair_session(fe, source, &names, (&[root], &segments), None);
                if macro_written {
                    assert!(session.respelled_directives().is_empty(), "c{compat}");
                    assert_eq!(
                        session.split_nominee_emptiness(yaml),
                        Err(RequalReason::NoEvidence)
                    );
                } else {
                    let row = name_row(
                        fe,
                        source,
                        "using namespace /*ambig*/ yaml;",
                        "yaml",
                        RefRole::UsingDirective,
                    );
                    assert_eq!(session.respelled_directives(), [row], "c{compat}");
                    assert_eq!(
                        respell_admissible(&session, row, 0, names.tu, false),
                        Err(RequalReason::QualifierUnstable),
                        "c{compat}"
                    );
                    let retained = ["legacy", "yaml"].map(|name| fe.ast.symbols().intern(name));
                    assert_eq!(
                        respell_admissible(&session, row, 1, names.yaml, true),
                        Ok(retained.to_vec())
                    );
                    assert_eq!(
                        session.split_nominee_emptiness(yaml),
                        Ok(SplitNomineeEmptiness::Empty)
                    );
                }
            });
        }
    }
}

/// `[namespace.def]`: a guard whose chain contains an inline namespace refuses,
/// while the unguarded split stays unambiguous and preserves the rooted path.
#[test]
fn inline_namespace_in_guard_chain_refuses_while_unguarded_lookup_stays_unambiguous() {
    const INLINE_HEADER: &str = "namespace legacy {
inline namespace v1 {
namespace yaml {
struct Node { void method(); };
void retained();
template<class T> struct Traits;
}
}
}
";
    let source = format!("{SOURCE_START}yaml::Node *ordinary;{MAIN}");
    let sources = Sources::new(INLINE_HEADER, &source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let unit = Unit::from_front_end(fe);
            let names = SplitNames::at(fe, &source);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");

            let refused = try_pair_session_with(
                unit,
                &source,
                names.retained_directive,
                (&[root], &[moved(root)]),
                (&["legacy", "v1", "yaml"], &["mason", "v1", "yaml"]),
                Some("Moved *moved;"),
                &[],
            )
            .unwrap_err();
            assert_eq!(refused.reason, RequalReason::DirectiveNomination, "c{compat}: {refused:?}");

            let unguarded = try_pair_session_with(
                unit,
                &source,
                names.retained_directive,
                (&[root], &[moved(root)]),
                (&["legacy", "v1", "yaml"], &["mason", "v1", "yaml"]),
                None,
                &[],
            )
            .unwrap_or_else(|err| panic!("c{compat}: {err:?}"));
            let row = name_row(fe, &source, "yaml::Node *ordinary;", "Node", RefRole::Type);
            let qualifier = name_row(fe, &source, "yaml::Node *ordinary;", "yaml", RefRole::Nns);
            let verdict = unguarded.retained_namespace_lookup(row).unwrap();
            assert_eq!(unguarded.retained_namespace_lookup(qualifier), Ok(verdict.clone()));
            let expected_path =
                ["legacy", "v1", "yaml"].map(|s| fe.ast.symbols().intern(s)).to_vec();
            assert_eq!(verdict.rooted_retained, Ok(expected_path), "c{compat}");
            let [binding] = verdict.components.as_slice() else { panic!("{verdict:?}") };
            check_yaml_binding(&unguarded, &names, binding, false, false, "inline guard chain");
            assert_eq!(
                unguarded.split_nominee_emptiness(yaml),
                Ok(SplitNomineeEmptiness::Empty),
                "c{compat}"
            );
        });
        clang(&sources, compat, &source, None);
        let without_guard = source
            .replacen("namespace legacy { struct Moved", "namespace mason { struct Moved", 1)
            .replace(
                "using namespace yaml;",
                "using namespace ::mason;\nusing namespace ::legacy::v1::yaml;",
            );
        clang(&sources, compat, &without_guard, None);
    }
}

/// `[namespace.def]`, `[namespace.unnamed]`: emptiness refuses queries on the
/// split root itself, unrelated namespaces, namespaces under an unnamed
/// namespace, and sessions with no moved segments.
#[test]
fn nominee_emptiness_refuses_non_nested_and_unmoved_queries() {
    let source = format!(
        "{SOURCE_START}\
         namespace other {{ struct Other {{}}; }}\n\
         namespace legacy {{ namespace {{ namespace anon_yaml {{ struct Hidden {{}}; }} }} }}\n\
         {MAIN}"
    );
    let sources = Sources::new(HEADER, &source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let unit = Unit::from_front_end(fe);
            let names = SplitNames::at(fe, &source);
            let NsRef::Real(legacy) = names.legacy else { unreachable!() };
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let [moved_root, _anon_root] = unit.openings("main.cpp", "legacy").try_into().unwrap();
            let other = fe.ast.primary_context(opening(fe, "main.cpp", "other"));
            let anon_yaml = fe.ast.primary_context(opening(fe, "main.cpp", "anon_yaml"));
            let mason = fe.ast.symbols().intern("mason");

            let all_retained = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                &[retained_seg(moved_root)],
                mason,
                &[],
            )
            .unwrap();
            assert_eq!(
                all_retained.split_nominee_emptiness(yaml),
                Err(RequalReason::NoEvidence),
                "c{compat}, empty destinations"
            );

            let pair =
                pair_session(fe, &source, &names, (&[moved_root], &[moved(moved_root)]), None);
            for (label, target) in [("root", legacy), ("other", other), ("anon", anon_yaml)] {
                assert_eq!(
                    pair.split_nominee_emptiness(target),
                    Err(RequalReason::NoEvidence),
                    "c{compat}, {label}"
                );
            }
        });
    }
}

/// `[dcl.link]`, `[namespace.udir]`: a declaration inside a linkage
/// specification in the moved namespace and an added directive placed in the
/// moved namespace's own scope both defeat emptiness.
#[test]
fn linkage_spec_member_and_added_directive_in_moved_scope_defeat_emptiness() {
    let linkage_src = format!(
        "{}{MAIN}",
        SOURCE_START.replace(
            "namespace legacy { struct Moved {}; }",
            "namespace legacy { struct Moved {}; \
             namespace yaml { extern \"C\" { void ext_c(); } } }",
        )
    );
    let added_in_scope_src = format!(
        "{}{MAIN}",
        SOURCE_START.replace(
            "namespace legacy { struct Moved {}; }",
            &format!("namespace other {{}}\n{OWN_YAML}"),
        )
    );
    for compat in ["19", "22"] {
        Sources::new(HEADER, &linkage_src).check(compat, |fe| {
            let names = SplitNames::at(fe, &linkage_src);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            let session = pair_session(fe, &linkage_src, &names, (&[root], &[moved(root)]), None);
            let SplitNomineeEmptiness::Declaration(decl) =
                session.split_nominee_emptiness(yaml).unwrap()
            else {
                panic!("c{compat}: expected linkage-spec member declaration");
            };
            assert_eq!(
                fe.ast.decls.get(decl).name().as_ident(),
                Some(fe.ast.symbols().intern("ext_c")),
                "c{compat}"
            );
        });

        Sources::new(HEADER, &added_in_scope_src).check(compat, |fe| {
            let unit = Unit::from_front_end(fe);
            let names = SplitNames::at(fe, &added_in_scope_src);
            let NsRef::Real(yaml) = names.yaml else { unreachable!() };
            let root = opening(fe, "main.cpp", "legacy");
            let nested = opening(fe, "main.cpp", "yaml");
            let segments = own_yaml_segments(fe, &added_in_scope_src, root, nested);
            let other = [fe.ast.symbols().intern("other")];
            let extra = AddedUsingDirective {
                at: loc(fe, &added_in_scope_src, "struct Own", ""),
                written: &other,
                rooted: true,
                target: &other,
                at_boundary: Some(BoundarySide::EndsSegment),
            };
            let session = try_pair_session_with(
                unit,
                &added_in_scope_src,
                names.retained_directive,
                (&[root], &segments),
                (&["legacy", "yaml"], &["mason", "yaml"]),
                None,
                &[extra],
            )
            .unwrap();
            assert_eq!(
                session.split_nominee_emptiness(yaml),
                Ok(SplitNomineeEmptiness::AddedDirective(SplitDirectiveId::Inserted(1))),
                "c{compat}"
            );
        });
    }
}

/// `[namespace.def]`, `[namespace.udir]`, `[namespace.unnamed]`: `set_pair`
/// refuses unmoved splits, non-directive or non-nested retained directives,
/// and malformed, wrong-length, or mismatched guard targets.
#[test]
fn set_pair_refuses_invalid_retained_directive_and_guard_targets() {
    let source = format!(
        "{}\
         namespace other {{ namespace yaml {{}} }}\n\
         using namespace other::yaml;\n\
         namespace legacy {{ namespace {{ namespace anon_yaml {{}} }} \
         using namespace anon_yaml; }}\n\
         {MAIN}",
        SOURCE_START.replace(
            "namespace legacy { struct Moved {}; }",
            "namespace legacy { struct Moved {}; namespace wrong {} }",
        )
    );
    for compat in ["19", "22"] {
        Sources::new(HEADER, &source).check(compat, |fe| {
            let unit = Unit::from_front_end(fe);
            let names = SplitNames::at(fe, &source);
            let [moved_root, _anon_root] = unit.openings("main.cpp", "legacy").try_into().unwrap();
            let other_dir = fe
                .ast
                .written_refs
                .get(name_row(
                    fe,
                    &source,
                    "using namespace other::yaml;",
                    "yaml",
                    RefRole::UsingDirective,
                ))
                .enclosing
                .unwrap();
            let anon_dir = fe
                .ast
                .written_refs
                .get(name_row(
                    fe,
                    &source,
                    "using namespace anon_yaml;",
                    "anon_yaml",
                    RefRole::UsingDirective,
                ))
                .enclosing
                .unwrap();

            let err = try_pair_session_with(
                unit,
                &source,
                names.retained_directive,
                (&[moved_root], &[retained_seg(moved_root)]),
                (&["legacy", "yaml"], &["mason", "yaml"]),
                None,
                &[],
            )
            .unwrap_err();
            assert_eq!(err.reason, RequalReason::NoEvidence, "c{compat}, empty destinations");

            for (label, directive, retained_path) in [
                ("root directive", names.root_directive, &["legacy"][..]),
                ("unrelated directive", other_dir, &["other", "yaml"][..]),
                ("unnamed parent", anon_dir, &["legacy", "anon_yaml"][..]),
            ] {
                let err = try_pair_session_with(
                    unit,
                    &source,
                    directive,
                    (&[moved_root], &[moved(moved_root)]),
                    (retained_path, &["mason", "yaml"]),
                    None,
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, RequalReason::NoEvidence, "c{compat}, {label}");
            }

            for (label, guard_path) in [
                ("short guard", &["mason"][..]),
                ("long guard", &["mason", "yaml", "extra"][..]),
                ("wrong child", &["mason", "wrong"][..]),
                ("wrong root", &["wrong", "yaml"][..]),
            ] {
                let err = try_pair_session_with(
                    unit,
                    &source,
                    names.retained_directive,
                    (&[moved_root], &[moved(moved_root)]),
                    (&["legacy", "yaml"], guard_path),
                    Some("Moved *moved;"),
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, RequalReason::DirectiveNomination, "c{compat}, {label}");
            }
        });
    }
}

/// `[namespace.def]`, `[namespace.udir]`, `[basic.scope.namespace]`:
/// `NamespaceLookupAt::with_split_directive_pair` refuses non-directive
/// retained declarations, invalid guard locations, and ordinary non-namespace
/// declarations colliding with the guard stub.
#[test]
fn guard_stub_refuses_invalid_inputs_and_non_namespace_collisions() {
    let source = format!("{SOURCE_START}{MAIN}");
    let collision_src = format!("int mason;\n{SOURCE_START}{MAIN}");
    for compat in ["19", "22"] {
        Sources::new(HEADER, &source).check(compat, |fe| {
            let names = SplitNames::at(fe, &source);
            let root = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let seg =
                [SplitSegment { opening: root, start: None, end: None, side: SplitSide::Moved }];
            let mason = sym("mason");
            let retained_path = [sym("legacy"), sym("yaml")];
            let stub_path = [mason, sym("yaml")];

            let err = NamespaceLookupAt::with_split_directive_pair(
                fe.ast,
                fe.sm,
                &seg,
                mason,
                &[],
                SplitDirectivePair {
                    retained_directive: root,
                    retained: &retained_path,
                    guard: None,
                },
            )
            .unwrap_err();
            assert_eq!(err, NsViewError::Unanswerable(root), "c{compat}, non-directive");

            let err = NamespaceLookupAt::with_split_directive_pair(
                fe.ast,
                fe.sm,
                &seg,
                mason,
                &[],
                SplitDirectivePair {
                    retained_directive: names.retained_directive,
                    retained: &retained_path,
                    guard: Some(SplitGuardedImport {
                        at: Loc::INVALID,
                        target: &stub_path,
                        id: GUARD_ID,
                    }),
                },
            )
            .unwrap_err();
            assert_eq!(
                err,
                NsViewError::InvalidAddedDirective(Loc::INVALID),
                "c{compat}, invalid guard loc"
            );
        });

        Sources::new(HEADER, &collision_src).check(compat, |fe| {
            let names = SplitNames::at(fe, &collision_src);
            let root = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let mason = sym("mason");
            let retained_path = [sym("legacy"), sym("yaml")];
            let stub_path = [mason, sym("yaml")];
            let guard_at = loc(fe, &collision_src, "Moved *moved;", "");
            let added = [SplitUsingDirective {
                at: loc(fe, &collision_src, "using namespace yaml;", ""),
                opening: fe.ast.tu,
                written: &[mason],
                rooted: true,
                target: &[mason],
                at_boundary: None,
            }];
            let err = NamespaceLookupAt::with_split_directive_pair(
                fe.ast,
                fe.sm,
                &[SplitSegment { opening: root, start: None, end: None, side: SplitSide::Moved }],
                mason,
                &added,
                SplitDirectivePair {
                    retained_directive: names.retained_directive,
                    retained: &retained_path,
                    guard: Some(SplitGuardedImport {
                        at: guard_at,
                        target: &stub_path,
                        id: GUARD_ID,
                    }),
                },
            )
            .unwrap_err();
            assert_eq!(
                err,
                NsViewError::InvalidAddedDirective(guard_at),
                "c{compat}, ordinary non-namespace collision"
            );
        });
    }
}

/// A new root that the unit opens already can have the counterpart of the
/// retained namespace (WP-6068). Its members, and what nominates it, count.
#[test]
fn a_counterpart_that_exists_already_has_its_own_contents() {
    for compat in ["19", "22"] {
        for (open, member) in [
            ("", None),
            ("namespace mason { int other; }", None),
            ("namespace mason { namespace yaml { } }", None),
            ("namespace mason { namespace yaml { struct Theirs; } }", Some("Theirs")),
            ("namespace mason { namespace yaml { } using namespace yaml; }", Some("")),
            ("namespace mason { namespace yaml { } namespace y = yaml; }", Some("y")),
        ] {
            let source = format!("{open}\n{SOURCE_START}{MAIN}");
            Sources::new(HEADER, &source).check(compat, |fe| {
                let names = SplitNames::at(fe, &source);
                let NsRef::Real(yaml) = names.yaml else { unreachable!() };
                let root = opening(fe, "main.cpp", "legacy");
                let session = pair_session(fe, &source, &names, (&[root], &[moved(root)]), None);
                let found = match session.split_nominee_emptiness(yaml).unwrap() {
                    SplitNomineeEmptiness::Empty => None,
                    SplitNomineeEmptiness::Declaration(decl) => {
                        let name = fe.ast.decls.get(decl).name().as_ident();
                        Some(name.map_or("", |s| fe.ast.symbols().as_str(s)))
                    }
                    other => panic!("{open}: {other:?}"),
                };
                assert_eq!(found, member, "c{compat} {open}");
            });
        }
    }
}
