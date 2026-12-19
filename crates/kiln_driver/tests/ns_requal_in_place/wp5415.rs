//! WP-5415, observed-unit scope (A8) through `RequalSession`. Under
//! `PlacementOptions::with_observed_unit_scope` every session constructor
//! that takes `PlacementOptions` certifies its placements, split cuts, added
//! using-directives and directive-pair guards with the observed claim, and
//! keeps one `ObservedPlacement` per distinct certified position. The
//! positive tests put the positions behind the forwarded-paste X-macro table
//! (reduced from real code), which fleet scope refuses. The negative twins
//! keep every move-invariance check in force, refuse a paired-macro opener
//! (no witness) and a guard whose position is dead, and pin the fleet
//! answers.

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, InvalidMoveReason, MovedDecl,
    TextReplacement, run_exact_path,
};
use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, AssumedObservedArms, AssumedPasteProducts,
    BoundarySide, ObservedPairing, ObservedPlacement, OpeningWrapSegment, PlacementAssumptions,
    PlacementOptions, ScopeClaim, SplitDirectivePair, SplitGuardedImport, SplitSegmentRefusal,
    SplitSide, WitnessOpening, placement_admissible_with_options,
};
use kiln_source::{FileId, Loc};

use super::*;

/// The table entry reaches the paste through `HANDLE_GLOBAL`'s parameter
/// (the forwarded-paste table of `tests/placement/wp5409.rs`).
const TABLE: &str = "#ifndef HANDLE_GLOBAL
#define HANDLE_GLOBAL(N) HANDLE_VALUE(N)
#endif
#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_GLOBAL(Function)
#undef HANDLE_GLOBAL
#undef HANDLE_VALUE
";

const VALUE_H: &str = "#ifndef VALUE_H
#define VALUE_H
namespace llvm {
class Value {
  enum ValueTy {
#define HANDLE_VALUE(Name) Name##Val,
#include \"table.def\"
  };
};
}
#endif
";

const UNIT: &str = "#include \"value.h\"
namespace llvm {
class A;
struct AAMDNodes;
int tail();
}
";

const COMPATS: [&str; 2] = ["19", "22"];

fn a8() -> PlacementOptions {
    PlacementOptions::off().with_observed_unit_scope()
}

/// A8 with A5, A6 and A7 on: the verdict and the observations must not change.
fn a8_all() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all()
        .with_a6_observed_configurations(true)
        .with_a7_discover_all()
        .with_observed_unit_scope()
}

/// Runs `main.cpp` with `value.h` and `table.def` beside it.
fn table_sources(source: &str, lookup_h: &str) -> Sources {
    let sources = Sources::new(lookup_h, source);
    std::fs::write(sources.0.join("value.h"), VALUE_H).unwrap();
    std::fs::write(sources.0.join("table.def"), TABLE).unwrap();
    sources
}

fn off(source: &str, marker: &str) -> u32 {
    u32::try_from(source.find(marker).unwrap_or_else(|| panic!("missing {marker:?}"))).unwrap()
}

fn at(fe: &FrontEnd<'_, '_>, source: &str, marker: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), off(source, marker))
}

/// The direct A8 answer at `marker`: the session must collect exactly this.
fn direct(fe: &FrontEnd<'_, '_>, source: &str, marker: &str) -> ObservedPlacement {
    let main = fe.main_file.unwrap();
    let pp = fe.pp.record().unwrap();
    placement_admissible_with_options(fe.ast, fe.sm, pp, main, off(source, marker), &a8())
        .unwrap_or_else(|r| panic!("{marker:?}: direct A8 refused {r:?}"))
        .observed
        .expect("an A8 answer carries its observation")
}

/// `observed` without its session pairing record (WP-5439), as a direct
/// placement answer gives it.
fn bare(observed: &ObservedPlacement) -> ObservedPlacement {
    ObservedPlacement { pairing: ObservedPairing::Unpaired, ..observed.clone() }
}

/// Fleet scope refuses `marker` (the table's step-7 finding).
fn fleet_refuses(fe: &FrontEnd<'_, '_>, source: &str, marker: &str) {
    let main = fe.main_file.unwrap();
    let pp = fe.pp.record().unwrap();
    let res = placement_admissible_with_options(
        fe.ast,
        fe.sm,
        pp,
        main,
        off(source, marker),
        &PlacementOptions::off(),
    );
    assert!(res.is_err(), "{marker:?}: fleet scope admits {res:?}");
}

/// Each observation names the main file, its one live instance and the
/// `namespace llvm` opening of `source` that encloses it, at the positions
/// `markers`, in that order.
fn assert_positions(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    head: &str,
    list: &[ObservedPlacement],
    markers: &[&str],
) {
    let main: FileId = fe.main_file.unwrap();
    let offsets: Vec<u32> = list.iter().map(|o| o.witness.offset).collect();
    let expected: Vec<u32> = markers.iter().map(|m| off(source, m)).collect();
    assert_eq!(offsets, expected, "{list:#?}");
    let h = off(source, head);
    let name = head.trim_start_matches("namespace ").trim_end_matches(" {");
    for (observed, marker) in list.iter().zip(markers) {
        assert_eq!(bare(observed), direct(fe, source, marker), "{marker:?}");
        assert_eq!(observed.witness.file, fe.sm.file_name(main));
        assert_eq!(observed.instance.file, fe.sm.file_name(main));
        assert!(observed.instance.path.is_empty() && observed.instance.entered);
        assert_eq!(observed.liveness.live_instances().count(), 1);
        assert_eq!(
            observed.witness.openings,
            [WitnessOpening {
                head: h,
                brace: h + u32::try_from(source[h as usize..].find('{').unwrap()).unwrap(),
                name: Some(name.to_owned()),
                inline: false,
            }],
            "{marker:?}"
        );
    }
}

/// An A8 session relies on `A8-observed-unit` alone and holds no receipt.
fn assert_no_receipts(session: &RequalSession<'_, '_>, cut: bool, directive: bool) {
    let a8 = PlacementAssumptions::A8_OBSERVED_UNIT;
    assert_eq!(session.placement_options().scope, ScopeClaim::ObservedUnit);
    assert_eq!(session.placement_assumptions(), a8);
    let bit = |on| if on { a8 } else { PlacementAssumptions::NONE };
    assert_eq!(session.split_cut_placement_assumptions(), bit(cut));
    assert_eq!(session.directive_placement_assumptions(), bit(directive));
    assert_eq!(session.assumed_external_macros(), AssumedExternalMacros::None);
    assert_eq!(session.split_cut_assumed_external_macros(), &AssumedExternalMacros::None);
    assert_eq!(session.directive_assumed_external_macros(), &AssumedExternalMacros::None);
    assert_eq!(session.assumed_observed_arms(), AssumedObservedArms::None);
    assert_eq!(session.split_cut_assumed_observed_arms(), &AssumedObservedArms::None);
    assert_eq!(session.directive_assumed_observed_arms(), &AssumedObservedArms::None);
    assert_eq!(session.assumed_paste_products(), AssumedPasteProducts::None);
    assert_eq!(session.split_cut_assumed_paste_products(), &AssumedPasteProducts::None);
    assert_eq!(session.directive_assumed_paste_products(), &AssumedPasteProducts::None);
}

/// A fleet session collects no observation.
fn assert_no_observations(session: &RequalSession<'_, '_>) {
    assert!(session.observed_placements().is_empty());
    assert!(session.split_cut_observed_placements().is_empty());
    assert!(session.directive_observed_placements().is_empty());
    assert!(!session.placement_assumptions().contains(PlacementAssumptions::A8_OBSERVED_UNIT));
}

fn segment(
    opening: DeclId,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start, end, side }
}

/// `with_split_segments_options`: a split (one cut) and a wrap around a
/// declaration (two cuts) behind the table refuse under fleet scope and
/// admit under A8, with one observation per cut and per added directive,
/// then the start of the cut opening's body (WP-5439). A directive at a cut
/// is one position: it is listed once in the union and in each part.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5415_split_and_wrap_behind_the_table() {
    let sources = table_sources(UNIT, "");
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let llvm = opening(fe, "main.cpp", "llvm");
            let new_root = fe.ast.symbols().intern("moved");
            let cut = at(fe, UNIT, "struct AAMDNodes;");
            let tail = at(fe, UNIT, "int tail();");
            for marker in ["class A;", "struct AAMDNodes;", "int tail();"] {
                fleet_refuses(fe, UNIT, marker);
            }
            let split = [
                segment(llvm, None, Some(cut), SplitSide::Moved),
                segment(llvm, Some(cut), None, SplitSide::Retained),
            ];
            let wrap = [
                segment(llvm, None, Some(cut), SplitSide::Retained),
                segment(llvm, Some(cut), Some(tail), SplitSide::Moved),
                segment(llvm, Some(tail), None, SplitSide::Retained),
            ];
            let directive = |marker, at_boundary| AddedUsingDirective {
                at: at(fe, UNIT, marker),
                written: std::slice::from_ref(&new_root),
                rooted: true,
                target: std::slice::from_ref(&new_root),
                at_boundary,
            };
            let at_class = [directive("class A;", None)];
            let at_cut = [directive("struct AAMDNodes;", Some(BoundarySide::EndsSegment))];
            let build = |segs: &[OpeningWrapSegment],
                         added: &[AddedUsingDirective<'_>],
                         opt: &PlacementOptions| {
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[llvm],
                    segs,
                    new_root,
                    added,
                    opt,
                )
            };
            for (segs, added) in [(&split[..], &[][..]), (&wrap, &[]), (&split, &at_class)] {
                let err = build(segs, added, &PlacementOptions::off()).unwrap_err();
                assert_eq!(err.reason, RequalReason::UnsupportedForm, "{compat}: {err:?}");
            }

            let split_session = build(&split, &[], &a8()).unwrap_or_else(|e| panic!("{e:?}"));
            assert_no_receipts(&split_session, true, false);
            // The cut, then the start of `llvm`'s body (WP-5439).
            let cuts = ["struct AAMDNodes;", "\nclass A;"];
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                split_session.split_cut_observed_placements(),
                &cuts,
            );
            assert_eq!(
                split_session.observed_placements(),
                split_session.split_cut_observed_placements()
            );
            assert!(split_session.directive_observed_placements().is_empty());
            assert_eq!(split_session.split_reopen_chains().len(), 1);

            let wrap_session = build(&wrap, &[], &a8()).unwrap_or_else(|e| panic!("{e:?}"));
            assert_no_receipts(&wrap_session, true, false);
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                wrap_session.split_cut_observed_placements(),
                &["struct AAMDNodes;", "int tail();", "\nclass A;"],
            );
            assert_eq!(
                wrap_session.observed_placements(),
                wrap_session.split_cut_observed_placements()
            );

            let both = build(&split, &at_class, &a8()).unwrap_or_else(|e| panic!("{e:?}"));
            assert_no_receipts(&both, true, true);
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                both.split_cut_observed_placements(),
                &cuts,
            );
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                both.directive_observed_placements(),
                &["class A;"],
            );
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                &both.observed_placements(),
                &["struct AAMDNodes;", "\nclass A;", "class A;"],
            );

            let shared = build(&split, &at_cut, &a8()).unwrap_or_else(|e| panic!("{e:?}"));
            assert_no_receipts(&shared, true, true);
            assert_eq!(
                &shared.split_cut_observed_placements()[..1],
                shared.directive_observed_placements()
            );
            assert_positions(fe, UNIT, "namespace llvm {", &shared.observed_placements(), &cuts);

            // A5, A6 and A7 do not change an A8 session.
            for (segs, added, expected) in [
                (&split[..], &[][..], &split_session),
                (&wrap, &[], &wrap_session),
                (&split, &at_class, &both),
            ] {
                let all = build(segs, added, &a8_all()).unwrap_or_else(|e| panic!("{e:?}"));
                assert_eq!(all.observed_placements(), expected.observed_placements());
                assert_eq!(all.placement_assumptions(), PlacementAssumptions::A8_OBSERVED_UNIT);
                assert_eq!(all.assumed_external_macros(), AssumedExternalMacros::None);
                assert_eq!(all.assumed_observed_arms(), AssumedObservedArms::None);
                assert_eq!(all.assumed_paste_products(), AssumedPasteProducts::None);
            }

            // The nested form goes through the same validator.
            let nested = RequalSession::with_nested_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                llvm,
                &[llvm],
                &wrap,
                new_root,
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(nested.observed_placements(), wrap_session.observed_placements());
        });
    }
}

/// `with_retained_openings_options`: a whole-opening wrap certifies only
/// its added directive, which lies behind the table.
#[test]
fn wp5415_retained_openings_directive_behind_the_table() {
    let sources = table_sources(UNIT, "");
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let llvm = opening(fe, "main.cpp", "llvm");
            let new_root = fe.ast.symbols().intern("moved");
            let added = [AddedUsingDirective {
                at: at(fe, UNIT, "class A;"),
                written: &[new_root],
                rooted: true,
                target: &[new_root],
                at_boundary: None,
            }];
            let build = |opt: &PlacementOptions| {
                RequalSession::with_retained_openings_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[llvm],
                    new_root,
                    &added,
                    opt,
                )
            };
            assert_eq!(build(&PlacementOptions::off()).unwrap_err(), RequalReason::DirectiveSite);
            let session = build(&a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_no_receipts(&session, false, true);
            assert!(session.split_cut_observed_placements().is_empty());
            assert_positions(
                fe,
                UNIT,
                "namespace llvm {",
                session.directive_observed_placements(),
                &["class A;"],
            );
            assert_eq!(session.observed_placements(), session.directive_observed_placements());
            let all = build(&a8_all()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(all.observed_placements(), session.observed_placements());
            assert_eq!(all.placement_assumptions(), PlacementAssumptions::A8_OBSERVED_UNIT);
        });
    }
}

/// `with_split_directive_pair_options`: the added directive and the guard
/// both lie behind the table; each is collected as a directive position.
#[test]
fn wp5415_directive_pair_guard_behind_the_table() {
    let header = "namespace legacy { namespace cl { void keep(); } }\n";
    let source = "#include \"value.h\"\n#include \"lookup.h\"\n\
                  namespace legacy { struct Moved {}; }\n\
                  using namespace legacy;\nusing namespace cl;\nvoid cl::keep() {}\n";
    let sources = table_sources(source, header);
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let new = sym("mason");
            let segments = [segment(legacy, None, None, SplitSide::Moved)];
            let retained = retained_directive(fe, source, "cl;");
            let added = [AddedUsingDirective {
                at: at(fe, source, "using namespace cl;"),
                written: &[new],
                rooted: true,
                target: &[new],
                at_boundary: None,
            }];
            let target = [new, sym("cl")];
            let path = [sym("legacy"), sym("cl")];
            let build = |guard_marker: &str, opt: &PlacementOptions| {
                RequalSession::with_split_directive_pair_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[legacy], &segments),
                    new,
                    &added,
                    SplitDirectivePair {
                        retained_directive: retained,
                        retained: &path,
                        guard: Some(SplitGuardedImport {
                            at: at(fe, source, guard_marker),
                            target: &target,
                            id: 0x5415,
                        }),
                    },
                    opt,
                )
            };
            for marker in ["using namespace cl;", "void cl::keep()"] {
                fleet_refuses(fe, source, marker);
            }
            let err = build("void cl::keep()", &PlacementOptions::off()).unwrap_err();
            assert_eq!(err.reason, RequalReason::DirectiveSite, "{compat}: {err:?}");
            let session =
                build("void cl::keep()", &a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_no_receipts(&session, false, true);
            // The added directive nominates `mason`, which the moved
            // `legacy` opening before it starts (WP-5439).
            let starts = session.split_cut_observed_placements();
            assert_eq!(starts.len(), 1, "{starts:#?}");
            assert_eq!(bare(&starts[0]), direct(fe, source, " struct Moved {};"));
            let directives = session.directive_observed_placements();
            assert_eq!(directives.len(), 2, "{directives:#?}");
            assert_eq!(bare(&directives[0]), direct(fe, source, "using namespace cl;"));
            assert_eq!(bare(&directives[1]), direct(fe, source, "void cl::keep()"));
            for observed in directives {
                assert!(observed.witness.openings.is_empty(), "{observed:?}");
            }
            assert_eq!(session.observed_placements()[1..3], *directives);
            // The added directive provides the lookups of `cl` after it
            // (WP-5439): `mason` declares the guard's `cl`.
            let references = session.reference_observed_placements();
            assert_eq!(
                references.iter().map(|o| o.witness.offset).collect::<Vec<_>>(),
                ["cl;", "cl::keep()", "keep()"].map(|marker| off(source, marker)),
                "{compat}"
            );
            assert_eq!(session.observed_placements()[3..], *references);
            let all = build("void cl::keep()", &a8_all()).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(all.observed_placements(), session.observed_placements());
        });
    }
}

fn retained_directive(fe: &FrontEnd<'_, '_>, source: &str, marker: &str) -> DeclId {
    let token = at(fe, source, marker);
    fe.ast
        .written_refs
        .iter()
        .find(|(_, r)| r.role == RefRole::UsingDirective && r.range.lo == token)
        .unwrap()
        .1
        .enclosing
        .unwrap()
}

/// `with_placements_options`: two declarations pasted at one position
/// behind the table and a third elsewhere give two observations.
#[test]
fn wp5415_placements_behind_the_table() {
    let source = "#include \"value.h\"
namespace origin { int one(); int two(); int three(); }
namespace llvm {
class A;
struct AAMDNodes;
}
";
    let sources = table_sources(source, "");
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let from = opening(fe, "main.cpp", "origin");
            let to = opening(fe, "main.cpp", "llvm");
            let decl = |name| {
                fe.ast
                    .lookup_local(from, DeclName::ident(fe.ast.symbols().intern(name)))
                    .single()
                    .unwrap()
            };
            let (one, two, three) = (decl("one"), decl("two"), decl("three"));
            let add = [(NsRef::Real(to), one), (NsRef::Real(to), two), (NsRef::Real(to), three)];
            let remove =
                [(NsRef::Real(from), one), (NsRef::Real(from), two), (NsRef::Real(from), three)];
            let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
            let cut = at(fe, source, "struct AAMDNodes;");
            let placements = [(one, cut), (two, cut), (three, at(fe, source, "class A;"))];
            let fleet = RequalSession::with_placements_options(
                fe.ast,
                fe.sm,
                pp,
                &cf,
                &placements,
                &PlacementOptions::off(),
            );
            assert_eq!(fleet.unwrap_err(), RequalReason::NoEvidence, "{compat}");
            let session =
                RequalSession::with_placements_options(fe.ast, fe.sm, pp, &cf, &placements, &a8())
                    .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            // Placements share the split-cut bucket but are not cuts.
            assert_eq!(session.placement_assumptions(), PlacementAssumptions::A8_OBSERVED_UNIT);
            assert_eq!(session.split_cut_placement_assumptions(), PlacementAssumptions::NONE);
            assert_eq!(session.assumed_external_macros(), AssumedExternalMacros::None);
            assert_eq!(session.assumed_observed_arms(), AssumedObservedArms::None);
            assert_eq!(session.assumed_paste_products(), AssumedPasteProducts::None);
            assert!(session.split_cut_observed_placements().is_empty());
            assert!(session.directive_observed_placements().is_empty());
            assert_positions(
                fe,
                source,
                "namespace llvm {",
                &session.observed_placements(),
                &["struct AAMDNodes;", "class A;"],
            );
            let all = RequalSession::with_placements_options(
                fe.ast,
                fe.sm,
                pp,
                &cf,
                &placements,
                &a8_all(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(all.observed_placements(), session.observed_placements());
        });
    }
}

const PAIRED: &str = "#define VER_BEGIN inline namespace v1 {
#define VER_END }
namespace legacy {
VER_BEGIN
int move_me();
#undef VER_BEGIN
int keep_me();
VER_END
}
";

fn paired_split(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    opt: &PlacementOptions,
) -> Result<(), SplitSegmentRefusal> {
    let pp = fe.pp.record().unwrap();
    let legacy = opening(fe, "main.cpp", "legacy");
    // `v1` is opened by the macro: find it by name.
    let v1 = fe
        .ast
        .namespace_defs()
        .find(|n| {
            fe.ast.decls.get(n.decl).name().as_ident().map(|s| fe.ast.symbols().as_str(s))
                == Some("v1")
        })
        .expect("v1 opening")
        .decl;
    let new_root = fe.ast.symbols().intern("moved_ns");
    let cut = at(fe, source, "int keep_me();");
    let segments = [
        segment(legacy, None, Some(cut), SplitSide::Moved),
        segment(legacy, Some(cut), None, SplitSide::Retained),
        segment(v1, None, Some(cut), SplitSide::Moved),
        segment(v1, Some(cut), None, SplitSide::Retained),
    ];
    RequalSession::with_split_segments_options(
        fe.ast,
        fe.sm,
        pp,
        &[legacy, v1],
        &segments,
        new_root,
        &[],
        opt,
    )
    .map(|session| {
        if opt.scope == ScopeClaim::Fleet {
            assert_no_observations(&session);
        }
        let chain = session.split_reopen_chain(cut).expect("one certified cut");
        assert_eq!(chain.groups[1].opener_macro.as_deref(), Some("VER_BEGIN"));
    })
}

/// A cut inside a group opened by a paired opener/closer macro: fleet scope
/// re-emits the macros and admits it, A8 has no physical opening to state
/// and refuses, naming the macro-opened namespace. Across a `#undef` of the
/// opener the reopen-chain proof (`macro_state_stable`) refuses first, with
/// the same refusal under both scopes.
#[test]
fn wp5415_paired_macro_opener_refuses_under_a8() {
    let stable = PAIRED.replace("#undef VER_BEGIN\n", "");
    let stable_sources = Sources::new("", &stable);
    let undef_sources = Sources::new("", PAIRED);
    for compat in COMPATS {
        stable_sources.check_with_args(compat, &["-std=c++17"], |fe| {
            paired_split(fe, &stable, &PlacementOptions::off())
                .unwrap_or_else(|e| panic!("{compat}: fleet refused {e:?}"));
            for opt in [a8(), a8_all()] {
                let err = paired_split(fe, &stable, &opt).unwrap_err();
                assert_eq!(err.reason, RequalReason::UnsupportedForm, "{compat}: {err:?}");
                let v1 = err.decl.expect("names the macro-opened namespace");
                assert_eq!(fe.ast.decls.get(v1).kind(), DeclKind::Namespace);
                assert_eq!(
                    fe.ast.decls.get(v1).name().as_ident().map(|s| fe.ast.symbols().as_str(s)),
                    Some("v1")
                );
            }
        });
        undef_sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let fleet = paired_split(fe, PAIRED, &PlacementOptions::off()).unwrap_err();
            let observed = paired_split(fe, PAIRED, &a8()).unwrap_err();
            assert_eq!(observed, fleet, "{compat}: A8 skipped the reopen-chain proof");
        });
    }
}

/// A move across `#define OTHER_OS` / `#undef OTHER_OS` flips whether
/// `#ifdef OTHER_OS` is live in the moved body. The A8 session admits the
/// paste position, and `run_exact_path` still refuses the move.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5415_move_flipping_arm_liveness_still_refuses_under_a8() {
    let sources = Sources::new("", "");
    std::fs::write(sources.0.join("never_entered.h"), "int from_other_os = 99;\n").unwrap();
    let move_src = "\
#define OTHER_OS 1
namespace dest {
}
#undef OTHER_OS
namespace src {
int plain();
int moved_fn() {
#ifdef OTHER_OS
#include \"never_entered.h\"
  return from_other_os;
#else
  return 0;
#endif
}
}
";
    let main_path = sources.0.join("main.cpp");
    std::fs::write(&main_path, move_src).unwrap();
    for compat in COMPATS {
        let cl: Vec<String> = vec![
            "-fsyntax-only".to_owned(),
            "-std=c++17".to_owned(),
            format!("-fclang-compat={compat}"),
            "-I".to_owned(),
            sources.0.to_string_lossy().into_owned(),
            main_path.to_string_lossy().into_owned(),
        ];
        let mut fe_opts = FrontEndOptions::default();
        fe_opts.decl_extents = true;
        fe_opts.pp_record = true;
        fe_opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
        fe_opts.written_refs = true;
        fe_opts.record_lookups = true;
        let report = run_front_end("kiln++", &cl, fe_opts.clone(), |fe| {
            let pp = fe.pp.record().unwrap();
            let dest = opening(fe, "main.cpp", "dest");
            let src = opening(fe, "main.cpp", "src");
            let moved_fn = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let decl = fe.ast.decls.get(d);
                    decl.kind() == DeclKind::Function
                        && decl
                            .name()
                            .as_ident()
                            .is_some_and(|s| fe.ast.symbols().as_str(s) == "moved_fn")
                })
                .expect("moved_fn decl");
            let paste_off = off(move_src, "}\n#undef OTHER_OS");
            let paste = fe.sm.loc(fe.main_file.unwrap(), paste_off);
            // The session answers for `moved_fn` as under fleet scope, and
            // certifies the paste position for a plain sibling.
            let session_for = |decl, opt: &PlacementOptions| {
                let add = [(NsRef::Real(dest), decl)];
                let remove = [(NsRef::Real(src), decl)];
                let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
                let placements = [(decl, paste)];
                RequalSession::with_placements_options(fe.ast, fe.sm, pp, &cf, &placements, opt)
                    .map(|session| session.observed_placements())
            };
            let fleet = session_for(moved_fn, &PlacementOptions::off());
            let observed = session_for(moved_fn, &a8());
            assert_eq!(observed.as_ref().err(), fleet.as_ref().err(), "{compat}");
            let plain = fe
                .ast
                .lookup_local(src, DeclName::ident(fe.ast.symbols().intern("plain")))
                .single()
                .unwrap();
            assert_eq!(session_for(plain, &PlacementOptions::off()), Ok(Vec::new()));
            let observed = session_for(plain, &a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(observed, [direct(fe, move_src, "}\n#undef OTHER_OS")]);

            let range = fe.ast.decl_extents.decl_file_range(moved_fn, fe.sm).unwrap();
            let (start, end) = (range.start, range.end);
            let moved_text = format!("\n{}\n", &move_src[start as usize..end as usize]);
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_path.clone(),
                    replacements: vec![
                        TextReplacement { start: paste_off, end: paste_off, text: moved_text },
                        TextReplacement { start, end, text: String::new() },
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: moved_fn,
                    target_file: main_path.clone(),
                    target_start: paste_off + 1,
                    target_end: paste_off + 1 + (end - start),
                }],
                paste_floor: None,
            };
            let cfg = ExactPathConfig::from_front_end(fe);
            let err =
                run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, fe_opts.clone(), &edit, |_| ())
                    .expect_err("a move flipping #ifdef OTHER_OS must refuse under A8");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        reason: InvalidMoveReason::DirectiveConflict
                            | InvalidMoveReason::MacroBindingMismatch(_),
                        ..
                    }
                ),
                "{compat}: {err:?}"
            );
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

/// A directive pair whose guard lies in a dead group (the retained half is
/// live, the guard half is not) refuses under A8 exactly as under fleet
/// scope; a live guard in a header entered twice without a guard refuses too.
#[test]
fn wp5415_directive_pair_with_a_dead_guard_refuses_under_a8() {
    let header = "namespace legacy { namespace cl { void keep(); } }\n";
    let source = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; }\n\
                  using namespace legacy;\nusing namespace cl;\n\
                  #ifdef NEVER\nint dead_marker;\n#endif\nvoid cl::keep() {}\n";
    let sources = Sources::new(header, source);
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let new = sym("mason");
            let segments = [segment(legacy, None, None, SplitSide::Moved)];
            let retained = retained_directive(fe, source, "cl;");
            let target = [new, sym("cl")];
            let path = [sym("legacy"), sym("cl")];
            let build = |guard_marker: &str, opt: &PlacementOptions| {
                RequalSession::with_split_directive_pair_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[legacy], &segments),
                    new,
                    &[],
                    SplitDirectivePair {
                        retained_directive: retained,
                        retained: &path,
                        guard: Some(SplitGuardedImport {
                            at: at(fe, source, guard_marker),
                            target: &target,
                            id: 0x5415,
                        }),
                    },
                    opt,
                )
            };
            // The live twin certifies under both scopes; only A8 observes.
            let fleet = build("void cl::keep()", &PlacementOptions::off())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_no_observations(&fleet);
            let live = build("void cl::keep()", &a8()).unwrap_or_else(|e| panic!("{e:?}"));
            // The guard, then the retained directive (WP-5439).
            assert_eq!(live.directive_observed_placements().len(), 2);
            let dead_fleet = build("int dead_marker;", &PlacementOptions::off()).unwrap_err();
            assert_eq!(dead_fleet.reason, RequalReason::DirectiveSite, "{compat}");
            let dead_a8 = build("int dead_marker;", &a8()).unwrap_err();
            assert_eq!(dead_a8, dead_fleet, "{compat}");
        });
    }

    // The guard in an unguarded header entered twice: two live instances.
    let main = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; }\n\
                using namespace legacy;\nusing namespace cl;\n#include \"twice.h\"\n\
                void cl::keep() {}\n#include \"twice.h\"\n";
    let sources = Sources::new(header, main);
    std::fs::write(sources.0.join("twice.h"), "extern int twice_marker;\n").unwrap();
    for compat in COMPATS {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let new = sym("mason");
            let twice_file = fe
                .sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("twice.h"))
                .expect("twice.h");
            let guard_at = fe.sm.loc(twice_file, 0);
            let retained = retained_directive(fe, main, "cl;");
            let target = [new, sym("cl")];
            let path = [sym("legacy"), sym("cl")];
            let segments = [segment(legacy, None, None, SplitSide::Moved)];
            for opt in [PlacementOptions::off(), a8()] {
                let res = RequalSession::with_split_directive_pair_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[legacy], &segments),
                    new,
                    &[],
                    SplitDirectivePair {
                        retained_directive: retained,
                        retained: &path,
                        guard: Some(SplitGuardedImport { at: guard_at, target: &target, id: 1 }),
                    },
                    &opt,
                );
                let err = res.err().unwrap_or_else(|| {
                    panic!("{compat} {:?}: a guard in two live instances", opt.scope)
                });
                assert_eq!(err.reason, RequalReason::DirectiveSite, "{compat}");
            }
        });
    }
}

/// A session with no edit, to read the hazard report under `opt`.
fn probe<'a>(fe: &FrontEnd<'a, '_>, opt: PlacementOptions) -> RequalSession<'a, 'static> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
        .with_placement_options(opt)
}

/// The hazard report of an A8 session at `marker`: its verdict, and the
/// observation it carries when it admits.
fn session_report(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    source: &str,
    marker: &str,
) -> Option<ObservedPlacement> {
    let report = session.placement_hazards(fe.main_file.unwrap(), off(source, marker));
    assert_eq!(report.blocking_hazards().next().is_none(), report.verdict.is_ok(), "{report}");
    report.verdict.ok().map(|ev| ev.observed.expect("an A8 verdict carries its observation"))
}

/// The session's hazard report and its certification agree under A8: every
/// position the session certifies is admitted by `placement_hazards` with
/// the same observation, and every position it refuses on is refused there
/// (split segments and directive pairs, behind the table, with a
/// paired-macro opening and with a dead guard).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5415_session_hazard_report_agrees_with_certification() {
    let table = table_sources(UNIT, "");
    for compat in COMPATS {
        table.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let llvm = opening(fe, "main.cpp", "llvm");
            let new_root = fe.ast.symbols().intern("moved");
            let cut = at(fe, UNIT, "struct AAMDNodes;");
            let split = [
                segment(llvm, None, Some(cut), SplitSide::Moved),
                segment(llvm, Some(cut), None, SplitSide::Retained),
            ];
            let added = [AddedUsingDirective {
                at: at(fe, UNIT, "class A;"),
                written: &[new_root],
                rooted: true,
                target: &[new_root],
                at_boundary: None,
            }];
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[llvm],
                &split,
                new_root,
                &added,
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cut_seen = session_report(fe, &session, UNIT, "struct AAMDNodes;");
            let cuts: Vec<_> = session.split_cut_observed_placements().iter().map(bare).collect();
            assert_eq!(cut_seen.as_slice(), &cuts[..1], "{compat}");
            let dir_seen = session_report(fe, &session, UNIT, "class A;");
            let dirs: Vec<_> = session.directive_observed_placements().iter().map(bare).collect();
            assert_eq!(dir_seen.as_slice(), dirs, "{compat}");
            // Fleet scope refuses in both the report and the session.
            let fleet = probe(fe, PlacementOptions::off());
            for marker in ["struct AAMDNodes;", "class A;"] {
                let report = fleet.placement_hazards(fe.main_file.unwrap(), off(UNIT, marker));
                assert!(report.verdict.is_err(), "{compat} {marker}: {report}");
            }
        });
    }

    let stable = PAIRED.replace("#undef VER_BEGIN\n", "");
    let paired = Sources::new("", &stable);
    for compat in COMPATS {
        paired.check_with_args(compat, &["-std=c++17"], |fe| {
            assert!(paired_split(fe, &stable, &a8()).is_err());
            let report = probe(fe, a8())
                .placement_hazards(fe.main_file.unwrap(), off(&stable, "int keep_me();"));
            assert!(report.verdict.is_err(), "{compat}: {report}");
            assert!(report.blocking_hazards().next().is_some(), "{compat}: {report}");
        });
    }

    let header = "namespace legacy { namespace cl { void keep(); } }\n";
    let source = "#include \"value.h\"\n#include \"lookup.h\"\n\
                  namespace legacy { struct Moved {}; }\n\
                  using namespace legacy;\nusing namespace cl;\n\
                  #ifdef NEVER\nint dead_marker;\n#endif\nvoid cl::keep() {}\n";
    let pairs = table_sources(source, header);
    for compat in COMPATS {
        pairs.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let sym = |name| fe.ast.symbols().intern(name);
            let new = sym("mason");
            let segments = [segment(legacy, None, None, SplitSide::Moved)];
            let retained = retained_directive(fe, source, "cl;");
            let added = [AddedUsingDirective {
                at: at(fe, source, "using namespace cl;"),
                written: &[new],
                rooted: true,
                target: &[new],
                at_boundary: None,
            }];
            let target = [new, sym("cl")];
            let path = [sym("legacy"), sym("cl")];
            let build = |guard_marker: &str| {
                RequalSession::with_split_directive_pair_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    (&[legacy], &segments),
                    new,
                    &added,
                    SplitDirectivePair {
                        retained_directive: retained,
                        retained: &path,
                        guard: Some(SplitGuardedImport {
                            at: at(fe, source, guard_marker),
                            target: &target,
                            id: 0x5415,
                        }),
                    },
                    &a8(),
                )
            };
            let session = build("void cl::keep()").unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let seen: Vec<_> = ["using namespace cl;", "void cl::keep()"]
                .into_iter()
                .map(|marker| session_report(fe, &session, source, marker).expect(marker))
                .collect();
            let dirs: Vec<_> = session.directive_observed_placements().iter().map(bare).collect();
            assert_eq!(seen, dirs, "{compat}");
            assert!(build("int dead_marker;").is_err(), "{compat}");
            assert_eq!(session_report(fe, &session, source, "int dead_marker;"), None, "{compat}");
        });
    }
}
