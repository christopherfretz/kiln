//! WP-5439, the pairing record of an A8 session's observed positions. A
//! caller that compares only the positions each command of its closed
//! build reads must see when a command reads one member of a certified pair
//! but not its partner. Reduced from real code: a refactoring client splits
//! a namespace whose cuts sit in two headers, one of them inside an
//! `#if !MACRO` arm after `namespace root {`, and a second command of the
//! build includes only one of those headers.
//!
//! Each test builds the session in `main.cpp`, then replays the caller's
//! rule over other commands of the same tree with `position_liveness` and
//! `file_entry_liveness`, the queries a caller has.

use kiln_driver::{
    AddedUsingDirective, BoundarySide, DependentRespellRefusal, DependentRespellSpelling,
    FileEntryLiveness, ObservedGroupKind, ObservedPairRole, ObservedPlacement, OpeningWrapSegment,
    PlacementOptions, SplitDirectivePair, SplitDirectiveRespelling, SplitGuardedImport,
    SplitRetainedStub, SplitSegmentRefusal, SplitSide, TemplateIdObserver,
    dependent_site_respell_admissible, file_entry_liveness, position_liveness,
};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::*;

const COMPATS: [&str; 2] = ["19", "22"];

fn a8() -> PlacementOptions {
    PlacementOptions::off().with_observed_unit_scope()
}

/// A tree of files, every command of which is checked from its own main
/// file.
struct Tree(Sources);

impl Tree {
    fn new(files: &[(&str, &str)]) -> Self {
        let sources = Sources::new("", "");
        for (name, text) in files {
            std::fs::write(sources.0.join(name), text).unwrap();
        }
        Self(sources)
    }

    /// Runs the command whose main file is `main`.
    fn run(&self, main: &str, compat: &str, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
        self.run_defining(main, &[], compat, check);
    }

    /// Runs the command whose main file is `main`, with `-D` of each of
    /// `defines`.
    fn run_defining(
        &self,
        main: &str,
        defines: &[&str],
        compat: &str,
        check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
    ) {
        self.run_with(main, defines, compat, false, check);
    }

    /// Runs the command whose main file is `main`, with the written
    /// references' lookup keys recorded.
    fn run_keyed(&self, main: &str, compat: &str, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
        self.run_with(main, &[], compat, true, check);
    }

    fn run_with(
        &self,
        main: &str,
        defines: &[&str],
        compat: &str,
        keys: bool,
        check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
    ) {
        let path = self.0.0.join(main);
        let mut args = vec![
            "-std=c++17".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
        ];
        args.extend(defines.iter().map(|d| format!("-D{d}")));
        args.push(path.to_string_lossy().into_owned());
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.token_table = true;
        opts.record_lookups = true;
        opts.written_ref_keys = keys;
        let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
        assert_eq!(report.errors, 0, "{main}: {:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

fn file(fe: &FrontEnd<'_, '_>, name: &str) -> FileId {
    fe.sm
        .file_ids()
        .find(|&id| Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == name))
        .unwrap_or_else(|| panic!("missing file {name}"))
}

fn off(text: &str, marker: &str) -> u32 {
    u32::try_from(text.find(marker).unwrap_or_else(|| panic!("missing {marker:?}"))).unwrap()
}

/// The offset just past `marker`, the start of a body opened by it.
fn past(text: &str, marker: &str) -> u32 {
    off(text, marker) + u32::try_from(marker.len()).unwrap()
}

/// The location of `marker` in file `name`, whose text is `text`, in the
/// location space of the file's (one) entry: a header's locations are in
/// its inclusion's range, never in its buffer's own.
fn at(fe: &FrontEnd<'_, '_>, (name, text): (&str, &str), marker: &str) -> Loc {
    let id = file(fe, name);
    let anchor = fe
        .ast
        .decls
        .ids()
        .map(|d| fe.sm.expansion_loc(fe.ast.decls.get(d).loc()))
        .find(|&l| fe.sm.offset_of(l).is_some_and(|(f, _)| f == id))
        .unwrap_or_else(|| panic!("no declaration in {name}"));
    fe.sm.loc_in_range_of(anchor, off(text, marker)).unwrap()
}

fn sym(fe: &FrontEnd<'_, '_>, s: &str) -> Symbol {
    fe.ast.symbols().intern(s)
}

/// The using-directive whose nominee is written at `marker`.
fn written_directive(fe: &FrontEnd<'_, '_>, file: (&str, &str), marker: &str) -> DeclId {
    let token = at(fe, file, marker);
    fe.ast
        .written_refs
        .iter()
        .find(|(_, r)| r.role == RefRole::UsingDirective && r.range.lo == token)
        .unwrap_or_else(|| panic!("no directive at {marker:?}"))
        .1
        .enclosing
        .unwrap()
}

/// `opening` split at `cut`: the part before it retained, the rest moved.
fn split_at(opening: DeclId, cut: Loc) -> [OpeningWrapSegment; 2] {
    [
        OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Retained },
        OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Moved },
    ]
}

/// The position of an observation: its file's final name and its offset.
fn site(o: &ObservedPlacement) -> (String, u32) {
    let name = Path::new(&o.witness.file).file_name().unwrap().to_string_lossy().into_owned();
    (name, o.witness.offset)
}

fn sites(list: &[ObservedPlacement]) -> Vec<(String, u32)> {
    list.iter().map(site).collect()
}

fn s(name: &str, offset: u32) -> (String, u32) {
    (name.to_owned(), offset)
}

/// The groups of `o` as `(group, kind, role)`.
fn groups(o: &ObservedPlacement) -> Vec<(u32, ObservedGroupKind, ObservedPairRole)> {
    o.pairing.groups().iter().map(|m| (m.group, m.kind, m.role)).collect()
}

/// The one group of `o`.
fn group(o: &ObservedPlacement) -> (u32, ObservedGroupKind, ObservedPairRole) {
    let all = groups(o);
    assert_eq!(all.len(), 1, "{o:#?}");
    all[0]
}

/// Whether the command `fe` reads the observed position: the position is
/// live in one of its instances, and a command that never entered the
/// file reads none of it.
fn reads(fe: &FrontEnd<'_, '_>, o: &ObservedPlacement) -> bool {
    let pp = fe.pp.record().unwrap();
    match file_entry_liveness(fe.ast, fe.sm, pp, &o.witness.file, o.witness.content) {
        FileEntryLiveness::NotEntered => false,
        FileEntryLiveness::Entered(_) => {
            let id = fe.sm.file_ids().find(|&id| fe.sm.file_name(id) == o.witness.file).unwrap();
            let live = position_liveness(fe.ast, fe.sm, pp, id, o.witness.offset).unwrap();
            live.live_instances().next().is_some()
        }
        FileEntryLiveness::Unknown(why) => panic!("{}: {why:?}", o.witness.file),
    }
}

/// The groups of `observed` that a command reading `read` (one flag per
/// observation) breaks under the agreement rule of `ObservedPairing`.
fn broken(observed: &[ObservedPlacement], read: &[bool]) -> Vec<u32> {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct Reads {
        members: Vec<bool>,
        dependents: Vec<bool>,
        providers: Vec<bool>,
    }
    let mut by_group: BTreeMap<u32, Reads> = BTreeMap::new();
    for (o, &r) in observed.iter().zip(read) {
        for m in o.pairing.groups() {
            let g = by_group.entry(m.group).or_default();
            match m.role {
                ObservedPairRole::Member => g.members.push(r),
                ObservedPairRole::Dependent => g.dependents.push(r),
                ObservedPairRole::Provider => g.providers.push(r),
            }
        }
    }
    by_group
        .into_iter()
        .filter(|(_, g)| {
            let all_members = g.members.iter().all(|&r| r);
            let member_split = g.members.iter().any(|&r| r) && !all_members;
            let provided = g.providers.is_empty() || g.providers.iter().any(|&r| r);
            let dependent_unmet = g.dependents.iter().any(|&r| r) && !(all_members && provided);
            member_split || dependent_unmet
        })
        .map(|(id, _)| id)
        .collect()
}

/// The verdict of the caller's rule for the command `main` of `tree` over
/// the session's `observed` positions: which it reads, and the groups it
/// breaks.
fn replay(
    tree: &Tree,
    compat: &str,
    main: &str,
    observed: &[ObservedPlacement],
) -> (Vec<bool>, Vec<u32>) {
    replay_defining(tree, compat, main, &[], observed)
}

/// [`replay`] for the command `main` with `-D` of each of `defines`.
fn replay_defining(
    tree: &Tree,
    compat: &str,
    main: &str,
    defines: &[&str],
    observed: &[ObservedPlacement],
) -> (Vec<bool>, Vec<u32>) {
    let result = std::sync::Mutex::new(None);
    tree.run_defining(main, defines, compat, |fe| {
        let read: Vec<bool> = observed.iter().map(|o| reads(fe, o)).collect();
        let groups = broken(observed, &read);
        *result.lock().unwrap() = Some((read, groups));
    });
    result.into_inner().unwrap().unwrap()
}

const ARM_H: &str = "#ifndef ARM_H
#define ARM_H
namespace root {
#if !SOME_MACRO
struct A1;
struct A2;
#endif
}
#endif
";

/// Its `{` is at the same offset as `ARM_H`'s: a position of one header
/// must not read as inside the other's opening.
const PLAIN_H: &str = "#ifndef PLN_H
#define PLN_H
namespace root {
struct B1;
struct B2;
}
#endif
";

/// The coordinator's shape: one A8 split whose cuts sit in two headers, one
/// inside an `#if !SOME_MACRO` arm after `namespace root {`. Each cut opening
/// is its own group (its cut and the start of its body), and the two groups
/// are not paired with each other. A command that includes only the arm
/// header reads both members of its group and none of the other's: the
/// rule admits it, where "every unit in which any position is live admits
/// all of them" refused it. A command that defines `SOME_MACRO` reads the
/// arm header's body start but not its cut, and breaks that group (the
/// tail after the cut would move in one unit and not the other).
#[test]
fn wp5439_cuts_in_two_headers_pair_per_opening() {
    let main = "#include \"arm.h\"\n#include \"plain.h\"\nint main() { return 0; }\n";
    let lib = "#include \"arm.h\"\nint lib() { return 0; }\n";
    let defined = "#define SOME_MACRO 1\n#include \"arm.h\"\n#include \"plain.h\"\n";
    let tree = Tree::new(&[
        ("arm.h", ARM_H),
        ("plain.h", PLAIN_H),
        ("main.cpp", main),
        ("lib.cpp", lib),
        ("defined.cpp", defined),
    ]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let pp = fe.pp.record().unwrap();
            let arm = opening(fe, "arm.h", "root");
            let plain = opening(fe, "plain.h", "root");
            let arm_cut = at(fe, ("arm.h", ARM_H), "struct A2;");
            let plain_cut = at(fe, ("plain.h", PLAIN_H), "struct B2;");
            let mut segs = split_at(arm, arm_cut).to_vec();
            segs.extend(split_at(plain, plain_cut));
            let build = |opt: &PlacementOptions| {
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[arm, plain],
                    &segs,
                    sym(fe, "moved"),
                    &[],
                    opt,
                )
            };
            // This reduction admits under fleet scope too, with no record.
            let fleet = build(&PlacementOptions::off()).unwrap_or_else(|e| panic!("{e:?}"));
            assert!(fleet.observed_placements().is_empty());
            let session = build(&a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            assert_eq!(
                sites(cuts),
                [
                    s("arm.h", off(ARM_H, "struct A2;")),
                    s("plain.h", off(PLAIN_H, "struct B2;")),
                    s("arm.h", past(ARM_H, "namespace root {")),
                    s("plain.h", past(PLAIN_H, "namespace root {")),
                ],
                "{compat}"
            );
            assert!(session.directive_observed_placements().is_empty());
            assert_eq!(session.observed_placements(), cuts);
            let (g_arm, kind, role) = group(&cuts[0]);
            assert_eq!((kind, role), (ObservedGroupKind::SplitOpening, ObservedPairRole::Member));
            assert_eq!(group(&cuts[2]), (g_arm, kind, role), "the arm cut and its body");
            let (g_plain, ..) = group(&cuts[1]);
            assert_eq!(group(&cuts[3]), (g_plain, kind, role), "the plain cut and its body");
            assert_ne!(g_arm, g_plain, "cuts of two openings are not paired");
            observed.lock().unwrap().extend(cuts.iter().cloned());
        });
        let observed = observed.into_inner().unwrap();
        let (g_arm, ..) = group(&observed[0]);

        let (read, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert_eq!(read, [true; 4], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");

        let (read, groups) = replay(&tree, compat, "lib.cpp", &observed);
        assert_eq!(read, [true, false, true, false], "{compat}: some positions unread");
        assert!(groups.is_empty(), "{compat}: lib.cpp splits no pair: {groups:?}");

        let (read, groups) = replay(&tree, compat, "defined.cpp", &observed);
        assert_eq!(read, [false, true, true, true], "{compat}: the arm cut is dead");
        assert_eq!(groups, [g_arm], "{compat}: the arm header's pair is split");
    }
}

/// Twins in one file: the cuts of two openings of one file are two groups,
/// and a wrap (two cuts of one opening) is one group of three members with
/// its body start. A single-file pair is paired like a cross-file one.
#[test]
fn wp5439_one_file_pairs_per_opening_only() {
    let main = "namespace root {\nstruct A1;\nstruct A2;\nstruct A3;\n}\n\
                namespace root {\nstruct B1;\nstruct B2;\n}\nint main() { return 0; }\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let pp = fe.pp.record().unwrap();
            let main_file = ("main.cpp", main);
            let openings: Vec<DeclId> = fe
                .ast
                .namespace_defs()
                .filter(|n| {
                    fe.ast.decls.get(n.decl).name().as_ident().map(|s| fe.ast.symbols().as_str(s))
                        == Some("root")
                })
                .map(|n| n.decl)
                .collect();
            assert_eq!(openings.len(), 2);
            let (first, second) = (openings[0], openings[1]);
            let a2 = at(fe, main_file, "struct A2;");
            let a3 = at(fe, main_file, "struct A3;");
            let b2 = at(fe, main_file, "struct B2;");
            let mut segs = vec![
                OpeningWrapSegment {
                    opening: first,
                    start: None,
                    end: Some(a2),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: first,
                    start: Some(a2),
                    end: Some(a3),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: first,
                    start: Some(a3),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            segs.extend(split_at(second, b2));
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[first, second],
                &segs,
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            let first_body = past(main, "namespace root {");
            let second_body =
                first_body + 1 + past(&main[first_body as usize + 1..], "namespace root {");
            assert_eq!(
                sites(cuts),
                [
                    s("main.cpp", off(main, "struct A2;")),
                    s("main.cpp", off(main, "struct A3;")),
                    s("main.cpp", off(main, "struct B2;")),
                    s("main.cpp", first_body),
                    s("main.cpp", second_body),
                ],
                "{compat}"
            );
            let (g_first, ..) = group(&cuts[0]);
            let (g_second, ..) = group(&cuts[2]);
            assert_ne!(g_first, g_second, "{compat}: unrelated positions of one file");
            for (index, g) in [(1, g_first), (3, g_first), (4, g_second)] {
                assert_eq!(
                    group(&cuts[index]),
                    (g, ObservedGroupKind::SplitOpening, ObservedPairRole::Member),
                    "{compat}: entry {index}"
                );
            }
            let members = cuts.iter().filter(|o| group(o).0 == g_first).count();
            assert_eq!(members, 3, "{compat}: a group of three members");
        });
    }
}

const LOOKUP_H: &str = "namespace legacy { namespace cl { void keep(); } }\n";
const DIR_H: &str = "using namespace legacy;\nusing namespace cl;\n";
const GUARD_H: &str = "void cl::keep() {}\n";

/// The pair session of `main`: `legacy` of `main` moved whole to `mason`,
/// `using namespace cl;` (in `dir`) respelled `::legacy::cl` with a
/// guarded import of `::mason::cl` at `void cl::keep()` (in `guard`), and
/// `using namespace ::mason;` added before the retained directive.
fn pair_session<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    dir: (&str, &str),
    guard: (&str, &str),
    opt: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    let legacy = opening(fe, "main.cpp", "legacy");
    let new = sym(fe, "mason");
    let segments =
        [OpeningWrapSegment { opening: legacy, start: None, end: None, side: SplitSide::Moved }];
    let added = [AddedUsingDirective {
        at: at(fe, dir, "using namespace cl;"),
        written: std::slice::from_ref(&new),
        rooted: true,
        target: std::slice::from_ref(&new),
        at_boundary: None,
    }];
    let target = [new, sym(fe, "cl")];
    let path = [sym(fe, "legacy"), sym(fe, "cl")];
    RequalSession::with_split_directive_pair_options(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        (&[legacy], &segments),
        new,
        &added,
        SplitDirectivePair {
            retained_directive: written_directive(fe, dir, "cl;"),
            retained: &path,
            guard: Some(SplitGuardedImport {
                at: at(fe, guard, "void cl::keep()"),
                target: &target,
                id: 0x5439,
            }),
        },
        opt,
    )
}

/// A directive pair whose retained directive and guard land in different
/// headers: both are members of one `DirectivePair` group. The retained
/// directive's position is also the added `using namespace ::mason;`, which
/// nominates the namespace `main.cpp`'s moved opening starts: that one
/// entry carries both of its groups. A command that includes the directive
/// header but not the guard header breaks the pair (and the nomination,
/// whose provider it does not read either).
#[test]
fn wp5439_directive_pair_guard_in_another_header() {
    let main = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; }\n\
                #include \"dir.h\"\n#include \"guard.h\"\n";
    let use_dir = "#include \"lookup.h\"\n#include \"dir.h\"\nint use() { return 0; }\n";
    let tree = Tree::new(&[
        ("lookup.h", LOOKUP_H),
        ("dir.h", DIR_H),
        ("guard.h", GUARD_H),
        ("main.cpp", main),
        ("use.cpp", use_dir),
    ]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let session = pair_session(fe, ("dir.h", DIR_H), ("guard.h", GUARD_H), &a8())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let starts = session.split_cut_observed_placements();
            assert_eq!(sites(starts), [s("main.cpp", past(main, "namespace legacy {"))]);
            let directives = session.directive_observed_placements();
            assert_eq!(
                sites(directives),
                [
                    s("dir.h", off(DIR_H, "using namespace cl;")),
                    s("guard.h", off(GUARD_H, "void cl::keep()")),
                ],
                "{compat}"
            );
            let retained = groups(&directives[0]);
            assert_eq!(retained.len(), 3, "{compat}: {retained:?}");
            let (pair, kind, role) = retained[0];
            assert_eq!((kind, role), (ObservedGroupKind::DirectivePair, ObservedPairRole::Member));
            assert_eq!(group(&directives[1]), (pair, kind, role), "{compat}: guard and directive");
            let (nomination, kind, role) = retained[1];
            assert_eq!((kind, role), (ObservedGroupKind::Nomination, ObservedPairRole::Dependent));
            assert_eq!(
                group(&starts[0]),
                (nomination, ObservedGroupKind::Nomination, ObservedPairRole::Provider)
            );
            // The added `using namespace ::mason;` there provides the lookups
            // of `cl` after it (`mason` declares the guard's `cl`): the
            // retained directive's nominee and `cl::keep` of the guard.
            let (lookup, kind, role) = retained[2];
            assert_eq!(
                (kind, role),
                (ObservedGroupKind::DirectiveLookup, ObservedPairRole::Provider)
            );
            let references = session.reference_observed_placements();
            assert_eq!(
                sites(references),
                [
                    s("dir.h", off(DIR_H, "cl;")),
                    s("guard.h", off(GUARD_H, "cl::keep")),
                    s("guard.h", off(GUARD_H, "keep()")),
                ],
                "{compat}"
            );
            for reference in references {
                assert_eq!(group(reference), (lookup, kind, ObservedPairRole::Dependent));
            }
            observed.lock().unwrap().extend(session.observed_placements());
        });
        let observed = observed.into_inner().unwrap();
        let pair = groups(&observed[1])[0].0;
        let nomination = groups(&observed[1])[1].0;
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (read, groups) = replay(&tree, compat, "use.cpp", &observed);
        assert_eq!(read, [false, true, false, true, false, false], "{compat}");
        assert_eq!(groups, [pair.min(nomination), pair.max(nomination)], "{compat}");
    }
}

/// The single-file twin: the retained directive and its guard in `main.cpp`
/// are paired the same way.
#[test]
fn wp5439_directive_pair_in_one_file() {
    let main = format!(
        "#include \"lookup.h\"\nnamespace legacy {{ struct Moved {{}}; }}\n{DIR_H}{GUARD_H}"
    );
    let tree = Tree::new(&[("lookup.h", LOOKUP_H), ("main.cpp", &main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main.as_str());
            let session =
                pair_session(fe, file, file, &a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let directives = session.directive_observed_placements();
            assert_eq!(
                sites(directives),
                [
                    s("main.cpp", off(&main, "using namespace cl;")),
                    s("main.cpp", off(&main, "void cl::keep()")),
                ],
                "{compat}"
            );
            let (pair, kind, role) = groups(&directives[0])[0];
            assert_eq!((kind, role), (ObservedGroupKind::DirectivePair, ObservedPairRole::Member));
            assert_eq!(group(&directives[1]), (pair, kind, role), "{compat}");
        });
    }
}

const SPLIT_H: &str = "namespace llvm {\nstruct A;\nstruct B;\n}\n";

/// A cut in a header with a dependent directive in the source: the added
/// `using namespace ::moved;` of `main.cpp` nominates the namespace that
/// the header's cut reopens, so the directive is a `Nomination` dependent
/// with the cut as its provider. The session is admitted: a cut in a header
/// that something in the source depends on is ordinary code. The cut also
/// stays a member of its opening's group.
#[test]
fn wp5439_cut_in_header_directive_in_source() {
    let main = "#include \"split.h\"\nint use();\n";
    let header_only = "#include \"split.h\"\nint other();\n";
    let tree = Tree::new(&[("split.h", SPLIT_H), ("main.cpp", main), ("other.cpp", header_only)]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let llvm = opening(fe, "split.h", "llvm");
            let moved = sym(fe, "moved");
            let segs = split_at(llvm, at(fe, ("split.h", SPLIT_H), "struct B;"));
            let added = [AddedUsingDirective {
                at: at(fe, ("main.cpp", main), "int use();"),
                written: std::slice::from_ref(&moved),
                rooted: true,
                target: std::slice::from_ref(&moved),
                at_boundary: None,
            }];
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[llvm],
                &segs,
                moved,
                &added,
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            assert_eq!(
                sites(cuts),
                [s("split.h", off(SPLIT_H, "struct B;")), s("split.h", past(SPLIT_H, "llvm {"))]
            );
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(main, "int use();"))]);
            let (nomination, kind, role) = group(&directives[0]);
            assert_eq!((kind, role), (ObservedGroupKind::Nomination, ObservedPairRole::Dependent));
            let cut = groups(&cuts[0]);
            assert_eq!(cut.len(), 2, "{compat}: {cut:?}");
            let (opening_group, kind, role) = cut[0];
            assert_eq!((kind, role), (ObservedGroupKind::SplitOpening, ObservedPairRole::Member));
            assert_eq!(
                cut[1],
                (nomination, ObservedGroupKind::Nomination, ObservedPairRole::Provider)
            );
            assert_eq!(group(&cuts[1]), (opening_group, kind, role));
            observed.lock().unwrap().extend(session.observed_placements());
        });
        let observed = observed.into_inner().unwrap();
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        // A command that reads the header alone needs nothing from the
        // source: a provider needs nothing from its group.
        let (read, groups) = replay(&tree, compat, "other.cpp", &observed);
        assert_eq!(read, [true, true, false], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
    }
}

/// A cut whose close and reopen would land in different files does not
/// exist: an opening lies in one file, and a cut inside an included file of
/// an opening is refused before any pairing, under either scope.
#[test]
fn wp5439_cut_across_an_include_is_refused() {
    let main = "namespace llvm {\nstruct A;\n#include \"inner.h\"\n}\n";
    let inner = "struct B;\nstruct C;\n";
    let tree = Tree::new(&[("main.cpp", main), ("inner.h", inner)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let llvm = opening(fe, "main.cpp", "llvm");
            let segs = split_at(llvm, at(fe, ("inner.h", inner), "struct C;"));
            for opt in [PlacementOptions::off(), a8()] {
                let err = RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[llvm],
                    &segs,
                    sym(fe, "moved"),
                    &[],
                    &opt,
                )
                .unwrap_err();
                assert_ne!(err.reason, RequalReason::ObservedPairing, "{compat}: {err:?}");
            }
        });
    }
}

const KB_H: &str = "namespace legacy { struct S { int v; }; }\n";
const LATE_H: &str = "namespace legacy { int stays(); }\n";
const AFTER_H: &str = "namespace legacy { struct T; }\n";

/// The session moving `legacy` of `kb.h` and of `after.h` whole to `acme`
/// (`late.h` keeps its `legacy`, so nothing infers the respelling) and
/// respelling the
/// directive written at `marker` of the main file `main` to `using namespace ::acme;`.
fn respelled<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    main: (&str, &str),
    marker: &str,
    opt: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    respelled_to(fe, main, marker, "acme", opt)
}

/// [`respelled`], with the directive respelled `using namespace ::<to>;`.
fn respelled_to<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    main: (&str, &str),
    marker: &str,
    to: &str,
    opt: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    let legacy = [opening(fe, "kb.h", "legacy"), opening(fe, "after.h", "legacy")];
    let acme = [sym(fe, "acme")];
    let to = [sym(fe, to)];
    let segs = legacy.map(|opening| OpeningWrapSegment {
        opening,
        start: None,
        end: None,
        side: SplitSide::Moved,
    });
    let respellings = [SplitDirectiveRespelling {
        directive: written_directive(fe, main, marker),
        written: &to,
        rooted: true,
        target: &to,
    }];
    RequalSession::with_respelled_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        (&legacy, &segs),
        acme[0],
        &[],
        &respellings,
        opt,
    )
}

/// A respelled written directive is observed and depends on the opening
/// that starts its new nominee before it (not on the one after it). One at
/// block scope has no namespace-scope
/// position to observe: under A8 the session refuses with
/// `ObservedPairing`, naming the directive, where fleet scope admits it.
/// Its twin whose nominee the split keeps (respelled `::legacy`, outside
/// every cut opening) joins no group, so it is not observed and the session
/// is admitted under A8 as under fleet scope.
#[test]
fn wp5439_respelled_directive_pairs_or_refuses() {
    let tu = "#include \"kb.h\"\n#include \"late.h\"\nusing namespace legacy;\n\
              int f() { return S{1}.v; }\n#include \"after.h\"\n";
    let block = "#include \"kb.h\"\n#include \"late.h\"\n\
                 int f() { using namespace legacy; return S{1}.v; }\n#include \"after.h\"\n";
    let kept = "#include \"kb.h\"\n#include \"late.h\"\n\
                int f() { using namespace legacy; return stays(); }\n#include \"after.h\"\n";
    let tree = Tree::new(&[
        ("kb.h", KB_H),
        ("late.h", LATE_H),
        ("after.h", AFTER_H),
        ("main.cpp", tu),
        ("block.cpp", block),
        ("kept.cpp", kept),
    ]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let session = respelled(fe, ("main.cpp", tu), "legacy;", &a8())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let starts = session.split_cut_observed_placements();
            assert_eq!(sites(starts), [s("kb.h", past(KB_H, "legacy {"))], "{compat}");
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(tu, "using namespace legacy;"))]);
            let directive = groups(&directives[0]);
            assert_eq!(directive.len(), 2, "{compat}: {directive:?}");
            let (g, kind, role) = directive[0];
            assert_eq!((kind, role), (ObservedGroupKind::Nomination, ObservedPairRole::Dependent));
            assert_eq!(group(&starts[0]), (g, kind, ObservedPairRole::Provider));
            // The respelled directive now nominates `acme`, which declares
            // `S`: the reference `S` after it is in its `DirectiveLookup`
            // group.
            let (lookup, kind, role) = directive[1];
            assert_eq!(
                (kind, role),
                (ObservedGroupKind::DirectiveLookup, ObservedPairRole::Provider)
            );
            let references = session.reference_observed_placements();
            assert_eq!(sites(references), [s("main.cpp", off(tu, "S{1}"))], "{compat}");
            assert_eq!(group(&references[0]), (lookup, kind, ObservedPairRole::Dependent));
            let fleet = respelled(fe, ("main.cpp", tu), "legacy;", &PlacementOptions::off())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert!(fleet.observed_placements().is_empty());
        });
        tree.run("block.cpp", compat, |fe| {
            respelled(fe, ("block.cpp", block), "legacy;", &PlacementOptions::off())
                .unwrap_or_else(|e| panic!("{compat}: fleet {e:?}"));
            let err = respelled(fe, ("block.cpp", block), "legacy;", &a8()).unwrap_err();
            assert_eq!(err.reason, RequalReason::ObservedPairing, "{compat}: {err:?}");
            assert_eq!(err.decl, Some(written_directive(fe, ("block.cpp", block), "legacy;")));
        });
        tree.run("kept.cpp", compat, |fe| {
            let main = ("kept.cpp", kept);
            respelled_to(fe, main, "legacy;", "legacy", &PlacementOptions::off())
                .unwrap_or_else(|e| panic!("{compat}: fleet {e:?}"));
            let session = respelled_to(fe, main, "legacy;", "legacy", &a8())
                .unwrap_or_else(|e| panic!("{compat}: a kept nominee joins no group: {e:?}"));
            assert!(session.observed_placements().is_empty(), "{compat}");
        });
    }
}

/// A position inside a cut opening depends on the opening's cuts, which
/// decide its side of the split: an added directive before the cut (whose
/// nominee the split keeps) is a `SplitOpening` dependent, and a command
/// that reads it reads the whole group. Its own file, read alone, breaks
/// nothing.
#[test]
fn wp5439_position_inside_a_cut_opening_depends_on_its_cuts() {
    let main = "namespace other {}\nnamespace llvm {\nstruct A;\nstruct B;\n}\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main);
            let llvm = opening(fe, "main.cpp", "llvm");
            let other = [sym(fe, "other")];
            let added = [AddedUsingDirective {
                at: at(fe, file, "struct A;"),
                written: &other,
                rooted: true,
                target: &other,
                at_boundary: None,
            }];
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[llvm],
                &split_at(llvm, at(fe, file, "struct B;")),
                sym(fe, "moved"),
                &added,
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            assert_eq!(
                sites(cuts),
                [s("main.cpp", off(main, "struct B;")), s("main.cpp", past(main, "llvm {"))]
            );
            let (g, kind, role) = group(&cuts[0]);
            assert_eq!((kind, role), (ObservedGroupKind::SplitOpening, ObservedPairRole::Member));
            assert_eq!(group(&cuts[1]), (g, kind, role));
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(main, "struct A;"))]);
            assert_eq!(group(&directives[0]), (g, kind, ObservedPairRole::Dependent));
            let all = session.observed_placements();
            assert!(broken(&all, &[true, true, true]).is_empty());
            assert_eq!(broken(&all, &[false, true, true]), [g], "{compat}: cut unread");
            assert!(broken(&all, &[true, true, false]).is_empty(), "{compat}");
        });
    }
}

/// A directive placed at a cut, starting the segment the cut reopens, that
/// nominates the namespace the cut reopens needs no other position: the
/// reopen is at its own position. It is the cut's entry, a member of the
/// opening's group only.
#[test]
fn wp5439_directive_at_its_nominees_reopen() {
    let main = "namespace llvm {\nstruct A;\nstruct B;\n}\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main);
            let llvm = opening(fe, "main.cpp", "llvm");
            let moved = [sym(fe, "moved")];
            let cut = at(fe, file, "struct B;");
            let added = [AddedUsingDirective {
                at: cut,
                written: &moved,
                rooted: true,
                target: &moved,
                at_boundary: Some(BoundarySide::StartsSegment),
            }];
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[llvm],
                &split_at(llvm, cut),
                moved[0],
                &added,
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(main, "struct B;"))]);
            assert_eq!(
                groups(&directives[0]),
                [(0, ObservedGroupKind::SplitOpening, ObservedPairRole::Member)],
                "{compat}"
            );
            assert_eq!(session.observed_placements().len(), 2, "{compat}: the cut and the body");
        });
    }
}

const STUB_KB: &str = "namespace legacy { struct APInt { int v; }; }\n";
const STUB_KBTEST: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; inline int f(APInt a) { return a.v; } }\n";
const STUB_LATE: &str = "namespace legacy { int stays(); }\n";
const STUB_MAIN: &str =
    "#include \"kbtest.h\"\n#include \"late.h\"\nint main() { return f(APInt{1}); }\n";

/// A directive pair whose retained leg needs a retained-nominee stub (every
/// earlier opening of `legacy` moves): the stub is a member of the pair's
/// group with the retained directive, and a command that reads the
/// directive but not the stub breaks it.
#[test]
fn wp5439_directive_pair_stub_is_a_member() {
    let tree = Tree::new(&[
        ("kb.h", STUB_KB),
        ("kbtest.h", STUB_KBTEST),
        ("late.h", STUB_LATE),
        ("main.cpp", STUB_MAIN),
    ]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let kbtest = ("kbtest.h", STUB_KBTEST);
            let kb = opening(fe, "kb.h", "legacy");
            let segs = [OpeningWrapSegment {
                opening: kb,
                start: None,
                end: None,
                side: SplitSide::Moved,
            }];
            let directive = written_directive(fe, kbtest, "legacy;");
            let legacy = [sym(fe, "legacy")];
            let stub_at = at(fe, kbtest, "namespace {");
            let pair = SplitDirectivePair {
                retained_directive: directive,
                retained: &legacy,
                guard: None,
            };
            let stub = SplitRetainedStub { directive, at: stub_at, path: &legacy, id: 0x5439_0002 };
            let session = RequalSession::with_split_directive_pairs_and_stubs_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[kb], &segs),
                sym(fe, "mason"),
                &[],
                (&[pair], &[stub]),
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let directives = session.directive_observed_placements();
            assert_eq!(
                sites(directives),
                [
                    s("kbtest.h", off(STUB_KBTEST, "namespace {")),
                    s("kbtest.h", off(STUB_KBTEST, "using namespace legacy;")),
                ],
                "{compat}"
            );
            let (g, kind, role) = group(&directives[0]);
            assert_eq!((kind, role), (ObservedGroupKind::DirectivePair, ObservedPairRole::Member));
            assert_eq!(group(&directives[1]), (g, kind, role), "{compat}");
            assert_eq!(broken(directives, &[false, true]), [g], "{compat}");
            assert!(broken(directives, &[true, true]).is_empty(), "{compat}");
        });
    }
}

/// A header whose cut sits inside an `#if !SOME_MACRO` arm after
/// `namespace root {`; the other arm declares the same functions.
const Q_H: &str = "#ifndef Q_H
#define Q_H
namespace root {
int keep();
#if !SOME_MACRO
int a1();
int a2();
#else
int a1();
int a2();
#endif
}
#endif
";

/// The coordinator's shape for a qualifier (WP-5439 r2): a cut in a header
/// and, in the .cpp, a qualified reference to a function the cut moves. The
/// session certifies the reference's respelling (`::moved::a2`) only on
/// that cut, so the reference is observed as a `SplitOpening` dependent of
/// the cut's group. A command that reads the .cpp but not the header, or
/// the header's body start with the cut's arm dead, breaks that group; a
/// command that reads the header alone breaks nothing.
#[test]
fn wp5439_qualifier_in_source_depends_on_header_cut() {
    let main = "#ifndef NO_Q\n#include \"q.h\"\n#else\nnamespace root { int a2(); }\n#endif\n\
                int use() { return root::a2(); }\n";
    let header_only = "#include \"q.h\"\nint other();\n";
    let tree = Tree::new(&[("q.h", Q_H), ("main.cpp", main), ("other.cpp", header_only)]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let root = opening(fe, "q.h", "root");
            let moved = sym(fe, "moved");
            let segs = split_at(root, at(fe, ("q.h", Q_H), "int a2();"));
            let build = |opt: &PlacementOptions| {
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &segs,
                    moved,
                    &[],
                    opt,
                )
            };
            let fleet = build(&PlacementOptions::off()).unwrap_or_else(|e| panic!("{e:?}"));
            assert!(fleet.reference_observed_placements().is_empty());
            let session = build(&a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            // The session certifies the qualifier's respelling.
            let qualified = past(main, "return root::");
            let row = fe
                .ast
                .written_refs
                .iter()
                .find(|(_, r)| {
                    fe.sm.offset_of(r.range.lo).map(|(_, o)| o) == Some(qualified)
                        && r.role != RefRole::Nns
                })
                .unwrap()
                .0;
            let path = kiln_driver::respell_admissible_projected(&session, row, 1, true)
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(path, [moved], "{compat}");
            let cuts = session.split_cut_observed_placements();
            assert_eq!(
                sites(cuts),
                [s("q.h", off(Q_H, "int a2();")), s("q.h", past(Q_H, "namespace root {"))]
            );
            let references = session.reference_observed_placements();
            assert_eq!(sites(references), [s("main.cpp", qualified)], "{compat}");
            let (g_cut, kind, role) = group(&cuts[0]);
            assert_eq!((kind, role), (ObservedGroupKind::SplitOpening, ObservedPairRole::Member));
            assert_eq!(
                group(&references[0]),
                (g_cut, ObservedGroupKind::SplitOpening, ObservedPairRole::Dependent),
                "{compat}: the qualifier is in the cut's group"
            );
            let all = session.observed_placements();
            assert_eq!(all.len(), 3, "{compat}");
            assert_eq!(all[2], references[0]);
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let (g_cut, ..) = group(&observed[0]);
        let (read, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert_eq!(read, [true; 3], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        // The .cpp without the header: the qualifier is read, its cut is not.
        let (read, groups) = replay_defining(&tree, compat, "main.cpp", &["NO_Q"], &observed);
        assert_eq!(read, [false, false, true], "{compat}");
        assert_eq!(groups, [g_cut], "{compat}: reads the qualifier but not its cut");
        // The header's body start with the cut's arm dead.
        let (read, groups) =
            replay_defining(&tree, compat, "main.cpp", &["SOME_MACRO=1"], &observed);
        assert_eq!(read, [false, true, true], "{compat}");
        assert_eq!(groups, [g_cut], "{compat}: the cut's arm is dead");
        // A provider-free reader of the header alone needs nothing from the
        // .cpp.
        let (read, groups) = replay(&tree, compat, "other.cpp", &observed);
        assert_eq!(read, [true, true, false], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
    }
}

/// A reference that relies on a cut and cannot be observed refuses the
/// session under A8 with `ObservedPairing`, naming the reference and what it
/// denotes, where fleet scope admits it: here a file entered twice, so the
/// reference has two live instances. A reference made by token pasting is
/// observed at its expansion, in the cut's group like a written one.
#[test]
fn wp5439_reference_in_two_instances_refuses() {
    let twice = "#include \"q.h\"\nint use() {\nint sum = 0;\n\
                 #include \"use.def\"\n#include \"use.def\"\nreturn sum;\n}\n";
    let pasted = "#include \"q.h\"\n#define CALL(n) root::a##n()\nint use() { return CALL(2); }\n";
    let tree = Tree::new(&[
        ("q.h", Q_H),
        ("use.def", "sum += root::a2();\n"),
        ("twice.cpp", twice),
        ("pasted.cpp", pasted),
    ]);
    let build = |fe: &FrontEnd<'_, '_>, opt: &PlacementOptions| {
        let root = opening(fe, "q.h", "root");
        let segs = split_at(root, at(fe, ("q.h", Q_H), "int a2();"));
        RequalSession::with_split_segments_options(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[root],
            &segs,
            sym(fe, "moved"),
            &[],
            opt,
        )
        .map(|session| session.observed_placements())
    };
    for compat in COMPATS {
        tree.run("twice.cpp", compat, |fe| {
            build(fe, &PlacementOptions::off()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let err = build(fe, &a8()).unwrap_err();
            assert_eq!(err.reason, RequalReason::ObservedPairing, "{compat}: {err:?}");
            let a2 = fe
                .ast
                .written_refs
                .iter()
                .find(|(_, r)| Some(r.range.lo) == err.boundary)
                .and_then(|(_, r)| r.entity);
            assert!(a2.is_some() && err.decl == a2, "{compat}: {err:?}");
            let (file, _) = fe.sm.offset_of(err.boundary.unwrap()).unwrap();
            assert!(fe.sm.file_name(file).ends_with("use.def"), "{compat}");
        });
        tree.run("pasted.cpp", compat, |fe| {
            let all = build(fe, &a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(
                sites(&all),
                [
                    s("q.h", off(Q_H, "int a2();")),
                    s("q.h", past(Q_H, "namespace root {")),
                    s("pasted.cpp", off(pasted, "CALL(2)")),
                ],
                "{compat}"
            );
            let (g_cut, ..) = group(&all[0]);
            assert_eq!(
                group(&all[2]),
                (g_cut, ObservedGroupKind::SplitOpening, ObservedPairRole::Dependent)
            );
        });
    }
}

/// A written directive whose nominee the split keeps is observed when it
/// lies inside a cut opening, as a `SplitOpening` dependent of that
/// opening: the cut decides its side of the split. The reference it
/// writes (its nominee's name) lies inside the opening too, and is a
/// dependent of the same group. A reference inside a cut opening relies on
/// the cut whatever it names: here a call of a function declared outside
/// every opening.
#[test]
fn wp5439_written_positions_inside_a_cut_opening() {
    let main = "namespace other { int ext(); }\nnamespace llvm {\nusing namespace other;\n\
                struct A;\ninline int b() { return ext(); }\nstruct C;\n}\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main);
            let llvm = opening(fe, "main.cpp", "llvm");
            let segs = split_at(llvm, at(fe, file, "struct C;"));
            let other = [sym(fe, "other")];
            let respellings = [SplitDirectiveRespelling {
                directive: written_directive(fe, file, "other;"),
                written: &other,
                rooted: true,
                target: &other,
            }];
            let build = |opt: &PlacementOptions| {
                RequalSession::with_respelled_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    (&[llvm], &segs),
                    sym(fe, "moved"),
                    &[],
                    &respellings,
                    opt,
                )
            };
            build(&PlacementOptions::off()).unwrap_or_else(|e| panic!("{compat}: fleet {e:?}"));
            let session = build(&a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            assert_eq!(
                sites(cuts),
                [s("main.cpp", off(main, "struct C;")), s("main.cpp", past(main, "llvm {"))]
            );
            let (g, kind, _) = group(&cuts[0]);
            assert_eq!(kind, ObservedGroupKind::SplitOpening);
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(main, "using namespace other;"))]);
            assert_eq!(group(&directives[0]), (g, kind, ObservedPairRole::Dependent));
            let references = session.reference_observed_placements();
            assert_eq!(
                sites(references),
                [
                    s("main.cpp", past(main, "using namespace ")),
                    s("main.cpp", past(main, "return "))
                ],
                "{compat}"
            );
            for reference in references {
                assert_eq!(group(reference), (g, kind, ObservedPairRole::Dependent), "{compat}");
                let names: Vec<_> =
                    reference.witness.openings.iter().map(|o| o.name.as_deref()).collect();
                assert_eq!(names, [Some("llvm")], "{compat}: the witness names its opening");
            }
        });
    }
}

/// A directive pair without a guard or stubs certifies nothing between
/// positions: its retained directive is in no group (its nominee, the
/// retained `legacy::cl`, is kept), so it is not observed, and one written
/// at block scope does not refuse the A8 session, as fleet scope admits it.
#[test]
fn wp5439_unguarded_pair_joins_no_group() {
    let main = "namespace legacy { namespace cl { void keep(); } }\n\
                namespace legacy { struct Moved {}; }\n\
                int f() { using namespace legacy; using namespace cl; keep(); return 0; }\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main);
            let moved = fe
                .ast
                .namespace_defs()
                .filter(|n| {
                    fe.ast.decls.get(n.decl).name().as_ident().map(|s| fe.ast.symbols().as_str(s))
                        == Some("legacy")
                })
                .map(|n| n.decl)
                .nth(1)
                .unwrap();
            let new = sym(fe, "mason");
            let segments = [OpeningWrapSegment {
                opening: moved,
                start: None,
                end: None,
                side: SplitSide::Moved,
            }];
            let path = [sym(fe, "legacy"), sym(fe, "cl")];
            let build = |opt: &PlacementOptions| {
                RequalSession::with_split_directive_pair_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    (&[moved], &segments),
                    new,
                    &[],
                    SplitDirectivePair {
                        retained_directive: written_directive(fe, file, "cl;"),
                        retained: &path,
                        guard: None,
                    },
                    opt,
                )
            };
            build(&PlacementOptions::off()).unwrap_or_else(|e| panic!("{compat}: fleet {e:?}"));
            let session = build(&a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert!(session.observed_placements().is_empty(), "{compat}");
        });
    }
}

/// What a reference names, beyond what it denotes, can lie inside a cut
/// opening: the using-declaration that lookup found (the cut moves it, so
/// `root::g` stops finding it), or a redeclaration of the function it
/// denotes (the cut keeps it on the retained side), before or after the
/// declaration it denotes. Each makes the reference a dependent of the
/// cut's group.
#[test]
fn wp5439_reference_through_what_it_names() {
    let main = "namespace ext { int g(); }\nnamespace root { int a2(); }\n\
                namespace root {\nint a2();\nint a1();\nusing ext::g;\n}\n\
                namespace root { int a1(); }\n\
                int use() { return root::g(); }\nint two() { return root::a2(); }\n\
                int one() { return root::a1(); }\n";
    let tree = Tree::new(&[("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let file = ("main.cpp", main);
            let cut_opening = fe
                .ast
                .namespace_defs()
                .filter(|n| {
                    fe.ast.decls.get(n.decl).name().as_ident().map(|s| fe.ast.symbols().as_str(s))
                        == Some("root")
                })
                .map(|n| n.decl)
                .nth(1)
                .unwrap();
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[cut_opening],
                &split_at(cut_opening, at(fe, file, "using ext::g;")),
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let cuts = session.split_cut_observed_placements();
            let (g, kind, _) = group(&cuts[0]);
            let references = session.reference_observed_placements();
            for marker in [
                "int use() { return root::",
                "int two() { return root::",
                "int one() { return root::",
            ] {
                let at = past(main, marker);
                let reference = references
                    .iter()
                    .find(|o| site(o) == s("main.cpp", at))
                    .unwrap_or_else(|| panic!("{compat}: {marker} {:?}", sites(references)));
                assert_eq!(group(reference), (g, kind, ObservedPairRole::Dependent), "{compat}");
            }
        });
    }
}

/// The written reference (no qualifier component) whose name starts at
/// `marker` in file `name`.
fn reference_at(fe: &FrontEnd<'_, '_>, (name, text): (&str, &str), marker: &str) -> WrittenRefId {
    let want = (file(fe, name), off(text, marker));
    fe.ast
        .written_refs
        .iter()
        .find(|(_, r)| {
            r.role != RefRole::Nns && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)) == Some(want)
        })
        .unwrap_or_else(|| panic!("no reference at {marker:?}"))
        .0
}

const DMARK_H: &str = "int dmark();\n";
const DMARK2_H: &str = "int dmark2();\n";

/// The session of `main`: the `llvm` of `split.h` cut at `struct B;` (`B`
/// moves to `moved`), with `using namespace ::moved;` added at each of
/// `directives`.
fn directive_session<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    directives: &[((&str, &str), &str)],
    opt: &PlacementOptions,
) -> RequalSession<'a, 'c> {
    let llvm = opening(fe, "split.h", "llvm");
    let moved = fe.ast.symbols().intern("moved");
    let segs = split_at(llvm, at(fe, ("split.h", SPLIT_H), "struct B;"));
    let target: &'a [Symbol] = Box::leak(Box::new([moved]));
    let added: Vec<AddedUsingDirective<'a>> = directives
        .iter()
        .map(|&(file, marker)| AddedUsingDirective {
            at: at(fe, file, marker),
            written: target,
            rooted: true,
            target,
            at_boundary: None,
        })
        .collect();
    RequalSession::with_split_segments_options(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[llvm],
        &segs,
        moved,
        &added,
        opt,
    )
    .unwrap_or_else(|e| panic!("{e:?}"))
}

/// A reference certified only because a directive the session adds makes
/// the moved declaration visible: after the edit, `B` of `B* use();` is
/// found only through the added `using namespace ::moved;` of `dir.h`
/// (`using namespace llvm;` no longer reaches it). The reference is a
/// dependent of the directive's `DirectiveLookup` group, so a command that
/// reads the reference but not `dir.h` breaks that group: the edited tree
/// fails there with "unknown type name 'B'".
#[test]
fn wp5439_reference_through_added_directive() {
    let main = "#include \"split.h\"\nusing namespace llvm;\n#ifndef NO_D\n#include \"dir.h\"\n\
                #endif\nB* use();\n";
    let tree = Tree::new(&[("split.h", SPLIT_H), ("dir.h", DMARK_H), ("main.cpp", main)]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let dir = [(("dir.h", DMARK_H), "int dmark();")];
            let row = reference_at(fe, ("main.cpp", main), "B* use");
            let tu = NsRef::Real(fe.ast.tu);
            // Without the directive, `B` is not certified as written.
            let bare = directive_session(fe, &[], &a8());
            assert_eq!(
                kiln_driver::respell_admissible(&bare, row, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "{compat}"
            );
            let session = directive_session(fe, &dir, &a8());
            assert_eq!(
                kiln_driver::respell_admissible(&session, row, 0, tu, false),
                Ok(Vec::new()),
                "{compat}"
            );
            let all = session.observed_placements();
            assert_eq!(
                sites(&all),
                [
                    s("split.h", off(SPLIT_H, "struct B;")),
                    s("split.h", past(SPLIT_H, "llvm {")),
                    s("dir.h", 0),
                    s("main.cpp", off(main, "B* use")),
                ],
                "{compat}"
            );
            let directive = groups(&all[2]);
            assert_eq!(directive.len(), 2, "{compat}: {directive:?}");
            assert_eq!(directive[0].1, ObservedGroupKind::Nomination);
            let (lookup, kind, role) = directive[1];
            assert_eq!(
                (kind, role),
                (ObservedGroupKind::DirectiveLookup, ObservedPairRole::Provider)
            );
            let reference = groups(&all[3]);
            assert_eq!(reference.len(), 2, "{compat}: {reference:?}");
            assert_eq!(
                (reference[0].1, reference[0].2),
                (ObservedGroupKind::SplitOpening, ObservedPairRole::Dependent)
            );
            assert_eq!(
                reference[1],
                (lookup, ObservedGroupKind::DirectiveLookup, ObservedPairRole::Dependent),
                "{compat}: the reference is in the directive's group"
            );
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let lookup = groups(&observed[2])[1].0;
        let (read, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert_eq!(read, [true; 4], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (read, groups) = replay_defining(&tree, compat, "main.cpp", &["NO_D"], &observed);
        assert_eq!(read, [true, true, false, true], "{compat}");
        assert_eq!(groups, [lookup], "{compat}: reads the reference, not its directive");
    }
}

/// The unconditional twin: every command that reads the reference reads
/// the directive, and nothing breaks. A command of the header alone reads
/// only the cut's group. A `B` before the directive and a member access
/// `h.B` after it look up through no added directive and are not observed.
#[test]
fn wp5439_reference_through_added_directive_unconditional() {
    let main = "#include \"split.h\"\nusing namespace llvm;\n\
                void early() { struct B {}; B b; (void)b; }\n#include \"dir.h\"\nB* use();\n\
                struct H { int B; };\nint k(H h) { return h.B; }\n";
    let other = "#include \"split.h\"\nint other();\n";
    let tree = Tree::new(&[
        ("split.h", SPLIT_H),
        ("dir.h", DMARK_H),
        ("main.cpp", main),
        ("other.cpp", other),
    ]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let session = directive_session(fe, &[(("dir.h", DMARK_H), "int dmark();")], &a8());
            let all = session.observed_placements();
            assert_eq!(
                sites(session.reference_observed_placements()),
                [s("main.cpp", off(main, "B* use"))],
                "{compat}"
            );
            assert_eq!(sites(&all)[3], s("main.cpp", off(main, "B* use")), "{compat}");
            assert_eq!(groups(&all[3])[1].1, ObservedGroupKind::DirectiveLookup, "{compat}");
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let (read, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert_eq!(read, [true; 4], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (read, groups) = replay(&tree, compat, "other.cpp", &observed);
        assert_eq!(read, [true, true, false, false], "{compat}");
        assert!(groups.is_empty(), "{compat}: {groups:?}");
    }
}

/// Two added directives that can each serve the reference: it depends on
/// both. A command that reads only one of them breaks the other's group
/// although one would do. This is the documented over-refusal of linking
/// by the names a directive's nominee declares rather than by the lookup
/// that found them. `B* mid();` between the two depends on the first only.
#[test]
fn wp5439_two_candidate_directives_over_refuse() {
    let main = "#include \"split.h\"\nusing namespace llvm;\n#include \"dir.h\"\nB* mid();\n\
                #ifndef NO_D2\n#include \"dir2.h\"\n#endif\nB* use();\n";
    let tree = Tree::new(&[
        ("split.h", SPLIT_H),
        ("dir.h", DMARK_H),
        ("dir2.h", DMARK2_H),
        ("main.cpp", main),
    ]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let dirs =
                [(("dir.h", DMARK_H), "int dmark();"), (("dir2.h", DMARK2_H), "int dmark2();")];
            let session = directive_session(fe, &dirs, &a8());
            let all = session.observed_placements();
            assert_eq!(
                sites(&all),
                [
                    s("split.h", off(SPLIT_H, "struct B;")),
                    s("split.h", past(SPLIT_H, "llvm {")),
                    s("dir.h", 0),
                    s("dir2.h", 0),
                    s("main.cpp", off(main, "B* mid")),
                    s("main.cpp", off(main, "B* use")),
                ],
                "{compat}"
            );
            let first = groups(&all[2])[1];
            assert_eq!(first.1, ObservedGroupKind::DirectiveLookup, "{compat}");
            let mid: Vec<_> = groups(&all[4])
                .into_iter()
                .filter(|m| m.1 == ObservedGroupKind::DirectiveLookup)
                .collect();
            assert_eq!(mid, [(first.0, first.1, ObservedPairRole::Dependent)], "{compat}");
            let lookups: Vec<u32> = all[5]
                .pairing
                .groups()
                .iter()
                .filter(|m| m.kind == ObservedGroupKind::DirectiveLookup)
                .map(|m| m.group)
                .collect();
            assert_eq!(lookups.len(), 2, "{compat}: {:?}", groups(&all[5]));
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let second = self::groups(&observed[3])
            .into_iter()
            .find(|g| g.1 == ObservedGroupKind::DirectiveLookup)
            .unwrap()
            .0;
        let (read, groups) = replay_defining(&tree, compat, "main.cpp", &["NO_D2"], &observed);
        assert_eq!(read, [true, true, true, false, true, true], "{compat}");
        assert_eq!(groups, [second], "{compat}: refused although `dir.h` alone serves `B`");
    }
}

/// A directive inside a namespace serves qualified lookups into that
/// namespace too: `app::B` finds the moved `B` through the added directive
/// in `app` of `dir.h`, and is in its group although `B` is not its first
/// name.
#[test]
fn wp5439_reference_through_namespace_scope_directive() {
    let dir = "namespace app {\nint dmark();\n}\n";
    let main = "#include \"split.h\"\nnamespace app { using namespace ::llvm; }\n#ifndef NO_D\n\
                #include \"dir.h\"\n#endif\napp::B* use();\n";
    let tree = Tree::new(&[("split.h", SPLIT_H), ("dir.h", dir), ("main.cpp", main)]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let session = directive_session(fe, &[(("dir.h", dir), "int dmark();")], &a8());
            let all = session.observed_placements();
            let reference = all
                .iter()
                .find(|o| site(o) == s("main.cpp", off(main, "B* use")))
                .unwrap_or_else(|| panic!("{compat}: {:?}", sites(&all)));
            let directive = all.iter().find(|o| site(o) == s("dir.h", off(dir, "int dmark();")));
            let lookup = groups(directive.unwrap())
                .into_iter()
                .find(|g| g.1 == ObservedGroupKind::DirectiveLookup)
                .unwrap_or_else(|| panic!("{compat}: {all:#?}"));
            assert!(
                groups(reference).contains(&(
                    lookup.0,
                    ObservedGroupKind::DirectiveLookup,
                    ObservedPairRole::Dependent
                )),
                "{compat}: {:?}",
                groups(reference)
            );
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (_, groups) = replay_defining(&tree, compat, "main.cpp", &["NO_D"], &observed);
        assert!(!groups.is_empty(), "{compat}: reads `app::B` but not its directive");
    }
}

/// A respelling looks up other names than the reference as written: `B` of
/// `llvm::B` looks up `llvm` first, which the added file-scope directive
/// cannot serve, so the record does not link it. Respelled `moved::B` it
/// still does not read the directive and is certified; respelled `B` its
/// lookup goes through the directive the record does not pair it with, and
/// A8 refuses that respelling with `ObservedPairing` where fleet scope
/// certifies it.
#[test]
fn wp5439_respelling_through_unlinked_directive_refuses() {
    let main = "#include \"split.h\"\n#include \"dir.h\"\nllvm::B* use();\n";
    let tree = Tree::new(&[("split.h", SPLIT_H), ("dir.h", DMARK_H), ("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let dir = [(("dir.h", DMARK_H), "int dmark();")];
            let row = reference_at(fe, ("main.cpp", main), "B* use");
            let tu = NsRef::Real(fe.ast.tu);
            let fleet = directive_session(fe, &dir, &PlacementOptions::off());
            assert_eq!(
                kiln_driver::respell_admissible(&fleet, row, 1, tu, false),
                Ok(Vec::new()),
                "{compat}"
            );
            let session = directive_session(fe, &dir, &a8());
            let references = session.reference_observed_placements();
            assert!(
                references.iter().all(|o| o
                    .pairing
                    .groups()
                    .iter()
                    .all(|m| m.kind != ObservedGroupKind::DirectiveLookup)),
                "{compat}: {references:#?}"
            );
            assert_eq!(
                kiln_driver::respell_admissible_projected(&session, row, 1, false),
                Ok(vec![sym(fe, "moved")]),
                "{compat}"
            );
            assert_eq!(
                kiln_driver::respell_admissible(&session, row, 1, tu, false),
                Err(RequalReason::ObservedPairing),
                "{compat}"
            );
        });
    }
}

/// A pair's guard is a directive of the session: `moved_fn` of `main.cpp`'s
/// `legacy::cl`, moved whole to `mason`, is found after the edit only
/// through the guarded import of `::mason::cl`, so the reference is in the
/// guard's `DirectiveLookup` group. A command that reads the reference but
/// not the guard header breaks it.
#[test]
fn wp5439_reference_through_a_guard() {
    let main = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; namespace cl { int moved_fn(); } }\n\
                #include \"dir.h\"\n#ifndef NO_G\n#include \"guard.h\"\n#endif\n\
                int u() { return moved_fn(); }\n";
    let tree = Tree::new(&[
        ("lookup.h", LOOKUP_H),
        ("dir.h", DIR_H),
        ("guard.h", GUARD_H),
        ("main.cpp", main),
    ]);
    for compat in COMPATS {
        let observed = std::sync::Mutex::new(Vec::new());
        tree.run("main.cpp", compat, |fe| {
            let session = pair_session(fe, ("dir.h", DIR_H), ("guard.h", GUARD_H), &a8())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let all = session.observed_placements();
            let guard = all
                .iter()
                .find(|o| site(o) == s("guard.h", off(GUARD_H, "void cl::keep()")))
                .unwrap_or_else(|| panic!("{compat}: {:?}", sites(&all)));
            let lookup = groups(guard)
                .into_iter()
                .find(|g| g.1 == ObservedGroupKind::DirectiveLookup)
                .unwrap_or_else(|| panic!("{compat}: {:?}", groups(guard)));
            assert_eq!(lookup.2, ObservedPairRole::Provider);
            let reference = all
                .iter()
                .find(|o| site(o) == s("main.cpp", off(main, "moved_fn(); }\n")))
                .unwrap_or_else(|| panic!("{compat}: {:?}", sites(&all)));
            assert!(
                groups(reference).contains(&(
                    lookup.0,
                    ObservedGroupKind::DirectiveLookup,
                    ObservedPairRole::Dependent
                )),
                "{compat}: {:?}",
                groups(reference)
            );
            observed.lock().unwrap().extend(all);
        });
        let observed = observed.into_inner().unwrap();
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (_, groups) = replay_defining(&tree, compat, "main.cpp", &["NO_G"], &observed);
        assert!(!groups.is_empty(), "{compat}: reads `moved_fn` but not the guard");
    }
}

/// A respelled written directive inside a namespace serves qualified
/// lookups into that namespace: `using namespace legacy;` in `app`,
/// respelled `::acme`, serves `S` of `app::S`, which is not the
/// reference's first name.
#[test]
fn wp5439_respelled_directive_in_a_namespace_serves_qualified_lookups() {
    let main = "#include \"kb.h\"\n#include \"late.h\"\nnamespace app { using namespace legacy; }\n\
                int f() { return app::S{1}.v; }\n#include \"after.h\"\n";
    let tree =
        Tree::new(&[("kb.h", KB_H), ("late.h", LATE_H), ("after.h", AFTER_H), ("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let session = respelled(fe, ("main.cpp", main), "legacy;", &a8())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let directives = session.directive_observed_placements();
            assert_eq!(sites(directives), [s("main.cpp", off(main, "using namespace legacy;"))]);
            let lookup = groups(&directives[0])
                .into_iter()
                .find(|g| g.1 == ObservedGroupKind::DirectiveLookup)
                .unwrap_or_else(|| panic!("{compat}: {:?}", groups(&directives[0])));
            assert_eq!(lookup.2, ObservedPairRole::Provider);
            let references = session.reference_observed_placements();
            assert_eq!(sites(references), [s("main.cpp", off(main, "S{1}"))], "{compat}");
            assert_eq!(
                group(&references[0]),
                (lookup.0, ObservedGroupKind::DirectiveLookup, ObservedPairRole::Dependent)
            );
        });
    }
}

/// A written directive the split renames (`legacy::top` moves whole to
/// `acme::top`) respelled `using namespace top;`: after the edit `top` is
/// found only through the added `using namespace ::acme;` of `dir.h`, which
/// the record does not link to the directive (as written its first lookup
/// is `legacy`). Under A8 the query refuses `ObservedPairing` where fleet
/// scope certifies it. The spelling `acme::top`, whose first lookup the
/// added directive cannot serve, stays certified.
#[test]
fn wp5439_renamed_directive_respelling_through_unlinked_directive_refuses() {
    let kbt = "namespace legacy { namespace top { struct S { int v; }; } }\n";
    let main = "#include \"kbt.h\"\n#include \"dir.h\"\nusing namespace legacy::top;\n\
                int f() { return S{1}.v; }\n";
    let tree = Tree::new(&[("kbt.h", kbt), ("dir.h", DMARK_H), ("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let legacy = [opening(fe, "kbt.h", "legacy")];
            let acme = [sym(fe, "acme")];
            let segs = legacy.map(|opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            });
            let added = [AddedUsingDirective {
                at: at(fe, ("dir.h", DMARK_H), "int dmark();"),
                written: &acme,
                rooted: true,
                target: &acme,
                at_boundary: None,
            }];
            let session = |opt: &PlacementOptions| {
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &legacy,
                    &segs,
                    acme[0],
                    &added,
                    opt,
                )
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"))
            };
            let row = reference_at(fe, ("main.cpp", main), "top;");
            let tu = NsRef::Real(fe.ast.tu);
            let fleet = session(&PlacementOptions::off());
            assert_eq!(
                kiln_driver::respell_admissible(&fleet, row, 1, tu, false),
                Ok(Vec::new()),
                "{compat}"
            );
            let observed = session(&a8());
            assert_eq!(
                kiln_driver::respell_admissible(&observed, row, 1, tu, false),
                Err(RequalReason::ObservedPairing),
                "{compat}"
            );
            assert_eq!(
                kiln_driver::respell_admissible_projected(&observed, row, 1, false),
                Ok(acme.to_vec()),
                "{compat}"
            );
        });
    }
}

/// A dependent call `g(t)` found by ADL in `legacy::top`, which moves whole
/// to `acme::top`, planned as `top::g(t)` or `::top::g(t)`: after the edit
/// `top` is found only through the added `using namespace ::acme;` of
/// `dir.h`, which the record does not link to the call (it looks up only
/// `g`). Under A8 the dependent-site query refuses
/// `InvalidSpelling(ObservedPairing)` where fleet scope certifies it;
/// `::acme::top::g(t)` stays certified.
#[test]
fn wp5439_dependent_respell_through_unlinked_directive_refuses() {
    let kbt = "namespace legacy { namespace top { struct P {}; \
               template <class T> int g(T) { return 0; } } }\n";
    let main = "#include \"kbt.h\"\n#include \"dir.h\"\n\
                template <class T> int call(T t) { return g(t); }\n\
                int u = call(legacy::top::P{});\n";
    let tree = Tree::new(&[("kbt.h", kbt), ("dir.h", DMARK_H), ("main.cpp", main)]);
    for compat in COMPATS {
        tree.run_keyed("main.cpp", compat, |fe| {
            let legacy = [opening(fe, "kbt.h", "legacy")];
            let acme = [sym(fe, "acme")];
            let segs = legacy.map(|opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            });
            let added = [AddedUsingDirective {
                at: at(fe, ("dir.h", DMARK_H), "int dmark();"),
                written: &acme,
                rooted: true,
                target: &acme,
                at_boundary: None,
            }];
            let site = reference_at(fe, ("main.cpp", main), "g(t)");
            let top = [sym(fe, "top")];
            let acme_top = [sym(fe, "acme"), sym(fe, "top")];
            let spellings = [
                DependentRespellSpelling::unrooted(&top),
                DependentRespellSpelling::rooted(&top),
                DependentRespellSpelling::rooted(&acme_top),
            ];
            let check = |opt: &PlacementOptions| {
                let session = RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &legacy,
                    &segs,
                    acme[0],
                    &added,
                    opt,
                )
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
                spellings.map(|spelling| {
                    dependent_site_respell_admissible(
                        &session,
                        site,
                        spelling,
                        TemplateIdObserver::CXX17,
                    )
                    .map(|cert| cert.verified_rows.len())
                })
            };
            assert_eq!(check(&PlacementOptions::off()), [Ok(1), Ok(1), Ok(1)], "{compat}");
            let refused =
                Err(DependentRespellRefusal::InvalidSpelling(RequalReason::ObservedPairing));
            assert_eq!(check(&a8()), [refused.clone(), refused, Ok(1)], "{compat}");
        });
    }
}
