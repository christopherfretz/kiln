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

    /// Runs the command whose main file is `main`, with `-D` of each of
    /// `defines`, whether or not it compiles without error: the caller's
    /// compilation of an edited tree.
    fn compile(
        &self,
        main: &str,
        defines: &[&str],
        compat: &str,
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
        let _ = run_front_end("kiln++", &args, opts, |fe| check(fe));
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
            assert_eq!(retained.len(), 2, "{compat}: {retained:?}");
            let (pair, kind, role) = retained[0];
            assert_eq!((kind, role), (ObservedGroupKind::DirectivePair, ObservedPairRole::Member));
            assert_eq!(group(&directives[1]), (pair, kind, role), "{compat}: guard and directive");
            let (nomination, kind, role) = retained[1];
            assert_eq!((kind, role), (ObservedGroupKind::Nomination, ObservedPairRole::Dependent));
            assert_eq!(
                group(&starts[0]),
                (nomination, ObservedGroupKind::Nomination, ObservedPairRole::Provider)
            );
            // No cut: the record links no written reference (WP-5439 r4).
            assert!(session.reference_observed_placements().is_empty(), "{compat}");
            observed.lock().unwrap().extend(session.observed_placements());
        });
        let observed = observed.into_inner().unwrap();
        let pair = groups(&observed[1])[0].0;
        let nomination = groups(&observed[1])[1].0;
        let (_, groups) = replay(&tree, compat, "main.cpp", &observed);
        assert!(groups.is_empty(), "{compat}: {groups:?}");
        let (read, groups) = replay(&tree, compat, "use.cpp", &observed);
        assert_eq!(read, [false, true, false], "{compat}");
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
            let (g, kind, role) = group(&directives[0]);
            assert_eq!((kind, role), (ObservedGroupKind::Nomination, ObservedPairRole::Dependent));
            assert_eq!(group(&starts[0]), (g, kind, ObservedPairRole::Provider));
            // No cut: `S{1}`, found through the respelled directive, is in no
            // group; the reading command's own row query proves it.
            assert!(session.reference_observed_placements().is_empty(), "{compat}");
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
            // Construction positions only (WP-5439 r4): the reference is
            // listed apart, with the same group numbering.
            let mut all = session.observed_placements();
            assert_eq!(all.len(), 2, "{compat}");
            all.extend(references.iter().cloned());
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
        .map(|session| {
            // The construction positions, then the references listed apart
            // (WP-5439 r4).
            let mut all = session.observed_placements();
            all.extend(session.reference_observed_placements().iter().cloned());
            all
        })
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

/// An A8 row verdict is the fleet verdict for the same unit (WP-5439 r4):
/// `B` of `llvm::B`, respelled `B`, is found after the edit through the
/// added `using namespace ::moved;` of `dir.h`, and both scopes certify it.
/// The record does not say which directive serves a lookup: a command that
/// reads the reference proves it with its own row query. Round 3 refused
/// this respelling with `ObservedPairing` under A8.
#[test]
fn wp5439_row_verdict_is_the_fleet_verdict() {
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
            assert_eq!(
                kiln_driver::respell_admissible_projected(&session, row, 1, false),
                Ok(vec![sym(fe, "moved")]),
                "{compat}"
            );
            assert_eq!(
                kiln_driver::respell_admissible(&session, row, 1, tu, false),
                Ok(Vec::new()),
                "{compat}"
            );
        });
    }
}

/// A written directive the split renames (`legacy::top` moves whole to
/// `acme::top`) respelled `using namespace top;`: after the edit `top` is
/// found only through the added `using namespace ::acme;` of `dir.h`. A8
/// certifies it as fleet scope does (round 3 refused it with
/// `ObservedPairing`), and `acme::top` too.
#[test]
fn wp5439_renamed_directive_row_verdict_is_the_fleet_verdict() {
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
                Ok(Vec::new()),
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
/// `dir.h`. The dependent-site query certifies every planned spelling under
/// A8 as under fleet scope (round 3 refused the first two with
/// `InvalidSpelling(ObservedPairing)`): `ObservedPairing` is never the
/// reason of a row query.
#[test]
fn wp5439_dependent_respell_verdict_is_the_fleet_verdict() {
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
            let certified: [Result<usize, DependentRespellRefusal>; 3] = [Ok(1), Ok(1), Ok(1)];
            assert_eq!(check(&a8()), certified, "{compat}");
        });
    }
}

/// The record of one command's A8 session: its construction positions
/// (`observed_placements()`) and its written references
/// (`reference_observed_placements()`), group numbers of one numbering.
#[derive(Clone, Debug)]
struct Record {
    construction: Vec<ObservedPlacement>,
    references: Vec<ObservedPlacement>,
}

impl Record {
    fn of(session: &RequalSession<'_, '_>) -> Self {
        Self {
            construction: session.observed_placements(),
            references: session.reference_observed_placements().to_vec(),
        }
    }

    fn all(&self) -> Vec<ObservedPlacement> {
        self.construction.iter().chain(&self.references).cloned().collect()
    }
}

/// What one command answers the caller for its own part of the edit
/// (spec/ast.md §4.3.1): its own A8 session of the edit restricted to what
/// it reads (`None` when it built none), and the spelling queries the edit
/// rests on, asked of that session at each written reference it reads (the
/// entry's position and whether the query returned `Ok`).
struct Own {
    session: Option<Result<Record, RequalReason>>,
    queries: Vec<((String, u32), bool)>,
}

/// The text the edit leaves at a written reference: the spelling as
/// written, or `written` (with a leading `::` when `rooted`) in place of
/// the first `replaced` qualifier components.
#[derive(Clone, Copy)]
enum Form<'t> {
    AsWritten,
    Written { replaced: u8, written: &'t [&'t str], rooted: bool },
}

/// A spelling query the edit rests on: the reference whose name starts at
/// `marker` of `file`, and the text the edit leaves there.
#[derive(Clone, Copy)]
struct Rests<'t> {
    file: (&'t str, &'t str),
    marker: &'t str,
    form: Form<'t>,
}

/// Whether `marker` of `file` is live in the command `fe`.
fn live_at(fe: &FrontEnd<'_, '_>, (name, text): (&str, &str), marker: &str) -> bool {
    let Some(id) = fe
        .sm
        .file_ids()
        .find(|&id| Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == name))
    else {
        return false;
    };
    let pp = fe.pp.record().unwrap();
    position_liveness(fe.ast, fe.sm, pp, id, off(text, marker))
        .is_ok_and(|live| live.live_instances().next().is_some())
}

/// The answers of the command `fe`: `built` is its own session, `rests`
/// the queries the edit rests on (asked only where the command reads the
/// reference).
fn own(
    fe: &FrontEnd<'_, '_>,
    built: Option<Result<RequalSession<'_, '_>, SplitSegmentRefusal>>,
    rests: &[Rests<'_>],
) -> Own {
    let mut queries = Vec::new();
    let session = built.map(|built| match built {
        Ok(session) => {
            for rest in rests.iter().filter(|r| live_at(fe, r.file, r.marker)) {
                let row = reference_at(fe, rest.file, rest.marker);
                let ok = match rest.form {
                    Form::AsWritten => kiln_driver::respell_admissible(
                        &session,
                        row,
                        0,
                        NsRef::Real(fe.ast.tu),
                        false,
                    )
                    .is_ok(),
                    Form::Written { replaced, written, rooted } => {
                        let written: Vec<Symbol> = written.iter().map(|w| sym(fe, w)).collect();
                        kiln_driver::projected_respell_target(&session, row, replaced)
                            .and_then(|target| {
                                kiln_driver::respell_admissible_written(
                                    &session, row, replaced, target, &written, rooted,
                                )
                            })
                            .is_ok()
                    }
                };
                queries.push((s(rest.file.0, off(rest.file.1, rest.marker)), ok));
            }
            Ok(Record::of(&session))
        }
        Err(refusal) => Err(refusal.reason),
    });
    Own { session, queries }
}

/// Whether the command `fe` reads the observed position; `None` when its
/// liveness answer is no proof.
fn liveness(fe: &FrontEnd<'_, '_>, o: &ObservedPlacement) -> Option<bool> {
    let pp = fe.pp.record().unwrap();
    match file_entry_liveness(fe.ast, fe.sm, pp, &o.witness.file, o.witness.content) {
        FileEntryLiveness::NotEntered => Some(false),
        FileEntryLiveness::Entered(_) => {
            let id = fe.sm.file_ids().find(|&id| fe.sm.file_name(id) == o.witness.file)?;
            let live = position_liveness(fe.ast, fe.sm, pp, id, o.witness.offset).ok()?;
            Some(live.live_instances().next().is_some())
        }
        FileEntryLiveness::Unknown(_) => None,
    }
}

/// One command of a closed build: its main file and its `-D`s.
type Command<'t> = (&'t str, &'t [&'t str]);

/// What the edit writes: `constructs`, the cuts, added using-directives and
/// directive-pair guards (gate (5)), and `spellings`, the written
/// references whose text it changes; each as (file name, offset).
#[derive(Clone, Copy)]
struct Writes<'t> {
    constructs: &'t [(&'t str, u32)],
    spellings: &'t [(&'t str, u32)],
}

/// Whether the command `fe` reads offset `offset` of the file named `name`
/// (`None` for a liveness answer that is no proof); a file it never
/// entered it reads none of.
fn live_site(fe: &FrontEnd<'_, '_>, name: &str, offset: u32) -> Option<bool> {
    let Some(id) = fe
        .sm
        .file_ids()
        .find(|&id| Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == name))
    else {
        return Some(false);
    };
    let pp = fe.pp.record().unwrap();
    let live = position_liveness(fe.ast, fe.sm, pp, id, offset).ok()?;
    Some(live.live_instances().next().is_some())
}

/// The caller's verdict for one command `v` (spec/ast.md §4.3.1): the gates
/// that veto the edit for `v` (0 for a liveness answer that is no proof,
/// then (1) to (5)), and, apart, the liveness-only verdict of rounds 1 to 3
/// (the groups of the first command's record that `v` breaks, construction
/// positions and references alike).
#[derive(Debug, PartialEq, Eq)]
struct Verdict {
    vetoes: Vec<u8>,
    liveness_only: Vec<u32>,
}

/// What one command reads, from the second pass of [`contract`].
struct Read {
    vetoes: Vec<u8>,
    liveness_only: Vec<u32>,
    constructs: Vec<bool>,
}

/// Replays the caller's contract over `commands` of `tree` for an edit that
/// writes `writes`, with `own` giving each command's answers: each
/// command's own session and queries, then per command the liveness of
/// every listed or written position and gates (1) to (4), then gate (5)
/// across commands. The first command is the one whose record the
/// liveness-only verdict reads.
fn contract(
    tree: &Tree,
    compat: &str,
    commands: &[Command<'_>],
    writes: Writes<'_>,
    own: impl Fn(&FrontEnd<'_, '_>) -> Own + Sync,
) -> Vec<Verdict> {
    contract_with(tree, compat, commands, writes, &[], own)
}

/// [`contract`] where gate (3) also takes the caller's second form of
/// evidence: `compiled[v]` lists the written references at which command
/// `v`'s compilation of the edited text resolves the reference to the same
/// entity as before the edit (no entry: none).
#[allow(clippy::too_many_lines)]
fn contract_with(
    tree: &Tree,
    compat: &str,
    commands: &[Command<'_>],
    writes: Writes<'_>,
    compiled: &[Vec<(String, u32)>],
    own: impl Fn(&FrontEnd<'_, '_>) -> Own + Sync,
) -> Vec<Verdict> {
    let answers: Vec<Own> = commands
        .iter()
        .map(|&(main, defines)| {
            let out = std::sync::Mutex::new(None);
            tree.run_defining(main, defines, compat, |fe| *out.lock().unwrap() = Some(own(fe)));
            out.into_inner().unwrap().unwrap()
        })
        .collect();
    let record = |a: &Own| a.session.as_ref().and_then(|r| r.as_ref().ok()).cloned();
    let records: Vec<Option<Record>> = answers.iter().map(record).collect();
    let listed: Vec<&Record> = records.iter().flatten().collect();
    // Every position any command's session lists, once per position.
    let mut positions: Vec<ObservedPlacement> = Vec::new();
    for o in listed.iter().flat_map(|r| r.construction.iter().chain(&r.references)) {
        if !positions.iter().any(|p| site(p) == site(o)) {
            positions.push(o.clone());
        }
    }
    let written: Vec<(String, u32)> =
        writes.constructs.iter().chain(writes.spellings).map(|&(n, o)| s(n, o)).collect();
    let reads: Vec<Read> = commands
        .iter()
        .zip(&answers)
        .enumerate()
        .map(|(v, (&(main, defines), mine))| {
            let evidence = compiled.get(v).map_or(&[][..], Vec::as_slice);
            let out = std::sync::Mutex::new(None);
            tree.run_defining(main, defines, compat, |fe| {
                let read: Vec<Option<bool>> = positions.iter().map(|p| liveness(fe, p)).collect();
                let wrote: Vec<Option<bool>> =
                    written.iter().map(|(n, o)| live_site(fe, n, *o)).collect();
                let reads = |at: &(String, u32)| {
                    positions.iter().zip(&read).any(|(p, r)| site(p) == *at && *r == Some(true))
                        || written.iter().zip(&wrote).any(|(w, r)| w == at && *r == Some(true))
                };
                let session = mine.session.as_ref().and_then(|r| r.as_ref().ok());
                let mut vetoes = Vec::new();
                if read.contains(&None) || wrote.contains(&None) {
                    vetoes.push(0);
                }
                // (1) the edit writes at a position v reads: v built its
                // own session of the edit, and the build returned Ok.
                if wrote.contains(&Some(true)) && session.is_none() {
                    vetoes.push(1);
                }
                // (2) a construction position v reads, unpaired or with a
                // role other than Provider alone: v's answer there (its
                // session's entry, or the per-position A8 answer) has an
                // equal witness.
                for o in listed.iter().flat_map(|r| &r.construction) {
                    let provider_only = !o.pairing.groups().is_empty()
                        && o.pairing.groups().iter().all(|m| m.role == ObservedPairRole::Provider);
                    if provider_only || !reads(&site(o)) {
                        continue;
                    }
                    let entry = session
                        .and_then(|r| r.construction.iter().find(|m| site(m) == site(o)))
                        .map(|m| m.witness.clone());
                    let answer = entry.or_else(|| per_position(fe, o).map(|a| a.witness));
                    if answer.as_ref() != Some(&o.witness) {
                        vetoes.push(2);
                    }
                }
                // (3) a written reference v reads (one any record lists, or
                // one the edit respells): the queries the edit rests on
                // there returned Ok in v's session.
                let referenced = listed
                    .iter()
                    .flat_map(|r| &r.references)
                    .map(site)
                    .chain(writes.spellings.iter().map(|&(n, o)| s(n, o)));
                for at in referenced {
                    let asked: Vec<bool> =
                        mine.queries.iter().filter(|(q, _)| *q == at).map(|(_, ok)| *ok).collect();
                    let ok = session.is_some() && !asked.is_empty() && asked.iter().all(|&ok| ok);
                    if reads(&at) && !ok && !evidence.contains(&at) {
                        vetoes.push(3);
                    }
                }
                // (4) v breaks no group of any command's record.
                let breaks = |record: &Record| {
                    let all = record.all();
                    let flags: Vec<bool> = all.iter().map(|o| reads(&site(o))).collect();
                    broken(&all, &flags)
                };
                if listed.iter().any(|r| !breaks(r).is_empty()) {
                    vetoes.push(4);
                }
                let liveness_only = records[0].as_ref().map_or_else(Vec::new, breaks);
                let constructs = writes
                    .constructs
                    .iter()
                    .map(|&(n, o)| live_site(fe, n, o) == Some(true))
                    .collect();
                *out.lock().unwrap() = Some(Read { vetoes, liveness_only, constructs });
            });
            out.into_inner().unwrap().unwrap()
        })
        .collect();
    // (5) every cut, added directive and guard is listed in
    // `observed_placements()` of a command that reads it; else every
    // command that reads it vetoes.
    let unlisted: Vec<bool> = writes
        .constructs
        .iter()
        .enumerate()
        .map(|(w, &(n, o))| {
            !reads.iter().zip(&records).any(|(read, record)| {
                read.constructs[w]
                    && record
                        .as_ref()
                        .is_some_and(|r| r.construction.iter().any(|c| site(c) == s(n, o)))
            })
        })
        .collect();
    reads
        .into_iter()
        .map(|read| {
            let mut vetoes = read.vetoes;
            if read.constructs.iter().zip(&unlisted).any(|(&r, &u)| r && u) {
                vetoes.push(5);
            }
            vetoes.sort_unstable();
            vetoes.dedup();
            Verdict { vetoes, liveness_only: read.liveness_only }
        })
        .collect()
}

/// An admitted command: no gate vetoes, and the liveness-only rule breaks
/// nothing.
fn admitted() -> Verdict {
    Verdict { vetoes: Vec::new(), liveness_only: Vec::new() }
}

/// Vetoed by `gates` alone, where the liveness-only rule breaks nothing.
fn vetoed_unseen(gates: &[u8]) -> Verdict {
    Verdict { vetoes: gates.to_vec(), liveness_only: Vec::new() }
}

/// The per-position A8 answer at `o`'s position in the command `fe`
/// (`FrontEnd::placement_admissible_with_options`), unpaired.
fn per_position(fe: &FrontEnd<'_, '_>, o: &ObservedPlacement) -> Option<ObservedPlacement> {
    let id = fe.sm.file_ids().find(|&id| fe.sm.file_name(id) == o.witness.file)?;
    fe.placement_admissible_with_options(id, o.witness.offset, &a8()).ok()?.observed
}

/// `acme::llvm` with `B` after the cut: the destination of a nested split
/// of `llvm` named `moved` is `acme::moved`.
const NEST_H: &str = "namespace acme {\nnamespace llvm {\nstruct A;\nstruct B;\n}\n}\n";

/// The nested split of `split.h`'s `llvm` at `struct B;` to `acme::moved`.
fn nested_session<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    opt: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    let llvm = opening(fe, "split.h", "llvm");
    RequalSession::with_nested_split_segments_options(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        llvm,
        &[llvm],
        &split_at(llvm, at(fe, ("split.h", NEST_H), "struct B;")),
        sym(fe, "moved"),
        &[],
        opt,
    )
}

/// The edit `B` -> `moved::B` at `B* use` of `main`, resting on the query
/// of that spelling.
fn moved_b(main: &str) -> [Rests<'_>; 1] {
    [Rests {
        file: ("main.cpp", main),
        marker: "B* use",
        form: Form::Written { replaced: 0, written: &["moved"], rooted: false },
    }]
}

/// Round 3's F5 (WP-5439 r4): `B` of `B* use();` respelled `moved::B` after
/// the nested split moves it to `acme::moved`. The command `main.cpp`
/// certifies it (`moved` is found through `using namespace acme;`). The
/// command with `-DNO_W` reads every position of the record, the cut, the
/// body start and the reference, and breaks no group: the liveness-only rule
/// admits it, and the edited tree fails there. Its own row query of the
/// same spelling refuses: gate (3) vetoes the edit.
#[test]
fn wp5439_own_query_vetoes_a_respelling_another_command_cannot_read() {
    let main = "#include \"split.h\"\nusing namespace acme::llvm;\n#ifndef NO_W\n\
                using namespace acme;\n#endif\nB* use();\n";
    let tree = Tree::new(&[("split.h", NEST_H), ("main.cpp", main)]);
    let writes = Writes {
        constructs: &[("split.h", off(NEST_H, "struct B;"))],
        spellings: &[("main.cpp", off(main, "B* use"))],
    };
    let rests = moved_b(main);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let session = nested_session(fe, &a8()).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let row = reference_at(fe, ("main.cpp", main), "B* use");
            let entry = session.reference_observed_placement(row).expect("listed");
            assert_eq!(site(entry), s("main.cpp", off(main, "B* use")), "{compat}");
            assert_eq!(group(entry).1, ObservedGroupKind::SplitOpening, "{compat}");
            assert_eq!(group(entry).2, ObservedPairRole::Dependent, "{compat}");
            // Construction positions only: the cut and the body start.
            assert_eq!(
                sites(&session.observed_placements()),
                [s("split.h", off(NEST_H, "struct B;")), s("split.h", past(NEST_H, "llvm {"))],
                "{compat}"
            );
        });
        let verdicts =
            contract(&tree, compat, &[("main.cpp", &[]), ("main.cpp", &["NO_W"])], writes, |fe| {
                own(fe, Some(nested_session(fe, &a8())), &rests)
            });
        assert_eq!(verdicts, [admitted(), vetoed_unseen(&[3])], "{compat}");
    }
}

/// The unconditional twin of the F5 case: both commands certify the
/// respelling, and the edit is admitted.
#[test]
fn wp5439_own_query_admits_a_respelling_every_command_reads() {
    let main = "#include \"split.h\"\nusing namespace acme::llvm;\nusing namespace acme;\n\
                B* use();\n";
    let tree = Tree::new(&[("split.h", NEST_H), ("main.cpp", main)]);
    let writes = Writes {
        constructs: &[("split.h", off(NEST_H, "struct B;"))],
        spellings: &[("main.cpp", off(main, "B* use"))],
    };
    let rests = moved_b(main);
    for compat in COMPATS {
        let verdicts =
            contract(&tree, compat, &[("main.cpp", &[]), ("main.cpp", &["NO_W"])], writes, |fe| {
                own(fe, Some(nested_session(fe, &a8())), &rests)
            });
        assert_eq!(verdicts, [admitted(), admitted()], "{compat}");
    }
}

/// The session of the F3 shape restricted to what the command `fe` reads:
/// the cut, and the added `using namespace ::moved;` of `dir.h` when the
/// command enters it.
fn f3_session<'a, 'c>(fe: &'a FrontEnd<'a, 'c>) -> RequalSession<'a, 'c> {
    let dir = (("dir.h", DMARK_H), "int dmark();");
    let read = live_at(fe, dir.0, dir.1);
    directive_session(fe, if read { std::slice::from_ref(&dir) } else { &[] }, &a8())
}

/// Round 3's F3: `B` of `B* use();` is certified as written only because
/// the session adds `using namespace ::moved;` in `dir.h`. The command with
/// `-DNO_D` does not read `dir.h`: its own session (the cut alone) builds,
/// and it breaks no group (the record no longer links lookups), but its own
/// query of `B` as written refuses: gate (3) vetoes.
#[test]
fn wp5439_own_query_vetoes_a_reference_served_by_an_unread_directive() {
    let main = "#include \"split.h\"\nusing namespace llvm;\n#ifndef NO_D\n#include \"dir.h\"\n\
                #endif\nB* use();\n";
    let tree = Tree::new(&[("split.h", SPLIT_H), ("dir.h", DMARK_H), ("main.cpp", main)]);
    let writes = Writes {
        constructs: &[("split.h", off(SPLIT_H, "struct B;")), ("dir.h", 0)],
        spellings: &[],
    };
    let rests = [Rests { file: ("main.cpp", main), marker: "B* use", form: Form::AsWritten }];
    for compat in COMPATS {
        let verdicts =
            contract(&tree, compat, &[("main.cpp", &[]), ("main.cpp", &["NO_D"])], writes, |fe| {
                own(fe, Some(Ok(f3_session(fe))), &rests)
            });
        assert_eq!(verdicts, [admitted(), vetoed_unseen(&[3])], "{compat}");
    }
}

/// The twin with `dir.h` included unconditionally, and a command of the
/// header alone (its own session is the cut alone, and it reads no
/// reference): admitted.
#[test]
fn wp5439_own_query_admits_a_reference_served_by_a_read_directive() {
    let main = "#include \"split.h\"\nusing namespace llvm;\n#include \"dir.h\"\nB* use();\n";
    let other = "#include \"split.h\"\nint other();\n";
    let tree = Tree::new(&[
        ("split.h", SPLIT_H),
        ("dir.h", DMARK_H),
        ("main.cpp", main),
        ("other.cpp", other),
    ]);
    let writes = Writes {
        constructs: &[("split.h", off(SPLIT_H, "struct B;")), ("dir.h", 0)],
        spellings: &[],
    };
    let rests = [Rests { file: ("main.cpp", main), marker: "B* use", form: Form::AsWritten }];
    for compat in COMPATS {
        let verdicts = contract(
            &tree,
            compat,
            &[("main.cpp", &[]), ("main.cpp", &["NO_D"]), ("other.cpp", &[])],
            writes,
            |fe| own(fe, Some(Ok(f3_session(fe))), &rests),
        );
        assert_eq!(verdicts, [admitted(), admitted(), admitted()], "{compat}");
    }
}

/// A namespace alias the edit spells with: `acme::llvm::B` respelled
/// `L::moved::B`, where `namespace L = acme;` sits in an `#ifndef NO_A`
/// arm. The `-DNO_A` command reads every position and breaks no group; its
/// own query of `L::moved::B` refuses (gate (3)). The twin with the alias
/// unconditional is admitted.
#[test]
fn wp5439_own_query_vetoes_a_spelling_through_an_unread_alias() {
    let arm = "#include \"split.h\"\n#ifndef NO_A\nnamespace L = acme;\n#endif\n\
               acme::llvm::B* use();\n";
    let plain = "#include \"split.h\"\nnamespace L = acme;\nacme::llvm::B* use();\n";
    for (main, expected) in [(arm, [3].as_slice()), (plain, [].as_slice())] {
        let tree = Tree::new(&[("split.h", NEST_H), ("main.cpp", main)]);
        let spellings = [("main.cpp", off(main, "B* use"))];
        let writes =
            Writes { constructs: &[("split.h", off(NEST_H, "struct B;"))], spellings: &spellings };
        let rests = [Rests {
            file: ("main.cpp", main),
            marker: "B* use",
            form: Form::Written { replaced: 2, written: &["L", "moved"], rooted: false },
        }];
        for compat in COMPATS {
            let verdicts = contract(
                &tree,
                compat,
                &[("main.cpp", &[]), ("main.cpp", &["NO_A"])],
                writes,
                |fe| own(fe, Some(nested_session(fe, &a8())), &rests),
            );
            assert_eq!(verdicts, [admitted(), vetoed_unseen(expected)], "{compat}: {main}");
        }
    }
}

/// `NEST_H` after the nested split: `B` in `acme::moved`.
const NEST_EDITED_H: &str =
    "namespace acme {\nnamespace llvm {\nstruct A;\n}\nnamespace moved {\nstruct B;\n}\n}\n";

/// For each of `commands` of the edited tree `edited`, the written
/// references at `marker` of `main` that its compilation resolves to `B` of
/// `NEST_EDITED_H` (the moved `B`), keyed by `at` in the tree before the
/// edit.
fn resolves_to_moved_b(
    edited: &Tree,
    compat: &str,
    commands: &[Command<'_>],
    (name, text): (&str, &str),
    marker: &str,
    at: &(String, u32),
) -> Vec<Vec<(String, u32)>> {
    let b = off(NEST_EDITED_H, "B;\n}\n}");
    commands
        .iter()
        .map(|&(main, defines)| {
            let found = std::sync::Mutex::new(false);
            edited.compile(main, defines, compat, |fe| {
                let want = (file(fe, name), off(text, marker));
                let header = file(fe, "split.h");
                *found.lock().unwrap() = fe.ast.written_refs.iter().any(|(_, r)| {
                    r.role != RefRole::Nns
                        && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)) == Some(want)
                        && r.entity.is_some_and(|d| {
                            let loc = fe.sm.expansion_loc(fe.ast.decls.get(d).loc());
                            fe.sm.offset_of(loc) == Some((header, b))
                        })
                });
            });
            if found.into_inner().unwrap() { vec![at.clone()] } else { Vec::new() }
        })
        .collect()
}

/// A using-declaration in an `#ifndef NO_U` arm beside an unconditional
/// `using namespace acme::llvm;`: the edit respells it
/// `using acme::moved::B;` and leaves `B* use();` as written, found through
/// it. No session of the split models the respelled using-declaration, so
/// the query of `B` as written refuses in every command, as under fleet
/// scope, and gate (3) is discharged at `B* use` only by the caller's second
/// form: its compilation of the edited text resolves `B` to the moved `B`.
/// The `-DNO_U` command reads the cut, the body start and `B* use`, breaks
/// no group, and its compilation does not find `B`: gate (3) vetoes. The twin
/// with the using-declaration unconditional is admitted.
#[test]
fn wp5439_own_query_vetoes_a_reference_served_by_an_unread_using_declaration() {
    let arm = "#include \"split.h\"\nusing namespace acme::llvm;\n#ifndef NO_U\n\
               using acme::llvm::B;\n#endif\nB* use();\n";
    let plain = "#include \"split.h\"\nusing namespace acme::llvm;\nusing acme::llvm::B;\n\
                 B* use();\n";
    let commands: [Command<'_>; 2] = [("main.cpp", &[]), ("main.cpp", &["NO_U"])];
    for (main, expected) in [(arm, [3].as_slice()), (plain, [].as_slice())] {
        let tree = Tree::new(&[("split.h", NEST_H), ("main.cpp", main)]);
        let respelled = main.replace("using acme::llvm::B;", "using acme::moved::B;");
        let edited = Tree::new(&[("split.h", NEST_EDITED_H), ("main.cpp", &respelled)]);
        let declared = past(main, "using acme::llvm::");
        let spellings = [("main.cpp", declared)];
        let writes =
            Writes { constructs: &[("split.h", off(NEST_H, "struct B;"))], spellings: &spellings };
        let rests = [
            Rests {
                file: ("main.cpp", main),
                marker: "B;\n",
                form: Form::Written { replaced: 2, written: &["acme", "moved"], rooted: false },
            },
            Rests { file: ("main.cpp", main), marker: "B* use", form: Form::AsWritten },
        ];
        assert_eq!(off(main, "B;\n"), declared);
        for compat in COMPATS {
            tree.run("main.cpp", compat, |fe| {
                let row = reference_at(fe, ("main.cpp", main), "B* use");
                let tu = NsRef::Real(fe.ast.tu);
                for opt in [PlacementOptions::off(), a8()] {
                    let session = nested_session(fe, &opt).unwrap();
                    let as_written = kiln_driver::respell_admissible(&session, row, 0, tu, false);
                    assert!(as_written.is_err(), "{compat}: {as_written:?}");
                }
            });
            let use_at = s("main.cpp", off(main, "B* use"));
            let edited_file = ("main.cpp", respelled.as_str());
            let compiled =
                resolves_to_moved_b(&edited, compat, &commands, edited_file, "B* use", &use_at);
            let queries_only = contract(&tree, compat, &commands, writes, |fe| {
                own(fe, Some(nested_session(fe, &a8())), &rests)
            });
            assert_eq!(queries_only, [vetoed_unseen(&[3]), vetoed_unseen(&[3])], "{compat}");
            let verdicts = contract_with(&tree, compat, &commands, writes, &compiled, |fe| {
                own(fe, Some(nested_session(fe, &a8())), &rests)
            });
            assert_eq!(verdicts, [admitted(), vetoed_unseen(expected)], "{compat}: {main}");
        }
    }
}

/// NEGATIVE: `namespace moved {}` in an `#ifdef HIDE` arm. The `-DHIDE`
/// command reads every position and breaks no group, so only its own row
/// query can refuse `moved::B` there (`moved` names both `::moved` and,
/// through `using namespace acme;`, `acme::moved`). It does: gate (3).
#[test]
fn wp5439_own_query_vetoes_a_spelling_a_hidden_namespace_breaks() {
    let main = "#include \"split.h\"\nusing namespace acme::llvm;\nusing namespace acme;\n\
                #ifdef HIDE\nnamespace moved {}\n#endif\nB* use();\n";
    let tree = Tree::new(&[("split.h", NEST_H), ("main.cpp", main)]);
    let writes = Writes {
        constructs: &[("split.h", off(NEST_H, "struct B;"))],
        spellings: &[("main.cpp", off(main, "B* use"))],
    };
    let rests = moved_b(main);
    for compat in COMPATS {
        let verdicts =
            contract(&tree, compat, &[("main.cpp", &[]), ("main.cpp", &["HIDE"])], writes, |fe| {
                own(fe, Some(nested_session(fe, &a8())), &rests)
            });
        assert_eq!(verdicts, [admitted(), vetoed_unseen(&[3])], "{compat}");
    }
}

/// ORDER: a second main file enters the header of the added directive after
/// the header of the reference. It reads every position (the cut, the body
/// start, the directive and the reference) and breaks no group, but in its
/// unit the directive follows the reference, and its own query of `B` as
/// written refuses (gate (3)).
#[test]
fn wp5439_own_query_vetoes_a_directive_read_after_the_reference() {
    let use_h = "B* use();\n";
    let main =
        "#include \"split.h\"\nusing namespace llvm;\n#include \"dir.h\"\n#include \"use.h\"\n";
    let late =
        "#include \"split.h\"\nusing namespace llvm;\n#include \"use.h\"\n#include \"dir.h\"\n";
    let tree = Tree::new(&[
        ("split.h", SPLIT_H),
        ("dir.h", DMARK_H),
        ("use.h", use_h),
        ("main.cpp", main),
        ("late.cpp", late),
    ]);
    let writes = Writes {
        constructs: &[("split.h", off(SPLIT_H, "struct B;")), ("dir.h", 0)],
        spellings: &[],
    };
    let rests = [Rests { file: ("use.h", use_h), marker: "B* use", form: Form::AsWritten }];
    for compat in COMPATS {
        let verdicts =
            contract(&tree, compat, &[("main.cpp", &[]), ("late.cpp", &[])], writes, |fe| {
                own(fe, Some(Ok(f3_session(fe))), &rests)
            });
        assert_eq!(verdicts, [admitted(), vetoed_unseen(&[3])], "{compat}");
    }
}

/// A reference whose text the edit leaves unchanged, certified against a
/// cut it is not read with: `root::keep()` names `keep`, declared inside
/// `q.h`'s cut opening. The `-DSOME_MACRO=1` command reads the reference
/// and `q.h`'s body start but not its cut (the cut's arm is dead); its own
/// session (the cut of `plain.h` alone) builds, and its own query of
/// `root::keep` as written is certified. Only gate (4) vetoes: it breaks
/// the opening's group.
#[test]
fn wp5439_group_vetoes_a_reference_read_without_its_cut() {
    let main = "#include \"q.h\"\n#include \"plain.h\"\nint k() { return root::keep(); }\n";
    let tree = Tree::new(&[("q.h", Q_H), ("plain.h", PLAIN_H), ("main.cpp", main)]);
    let writes = Writes {
        constructs: &[("q.h", off(Q_H, "int a2();")), ("plain.h", off(PLAIN_H, "struct B2;"))],
        spellings: &[],
    };
    let rests = [Rests { file: ("main.cpp", main), marker: "keep();", form: Form::AsWritten }];
    let build = |fe: &FrontEnd<'_, '_>| {
        let mut openings = Vec::new();
        let mut segs = Vec::new();
        if live_at(fe, ("q.h", Q_H), "int a2();") {
            let q = opening(fe, "q.h", "root");
            openings.push(q);
            segs.extend(split_at(q, at(fe, ("q.h", Q_H), "int a2();")));
        }
        let plain = opening(fe, "plain.h", "root");
        openings.push(plain);
        segs.extend(split_at(plain, at(fe, ("plain.h", PLAIN_H), "struct B2;")));
        let session = RequalSession::with_split_segments_options(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &openings,
            &segs,
            sym(fe, "moved"),
            &[],
            &a8(),
        );
        own(fe, Some(session), &rests)
    };
    for compat in COMPATS {
        let verdicts = contract(
            &tree,
            compat,
            &[("main.cpp", &[]), ("main.cpp", &["SOME_MACRO=1"])],
            writes,
            build,
        );
        assert_eq!(verdicts[0], admitted(), "{compat}");
        assert_eq!(verdicts[1].vetoes, [4], "{compat}: {:?}", verdicts[1]);
        assert!(!verdicts[1].liveness_only.is_empty(), "{compat}");
    }
}

/// `reference_observed_placement`: each listed reference's row gives its
/// own entry, a row the session relies on no cut for gives `None`, and so
/// does a fleet session.
#[test]
fn wp5439_reference_observed_placement_by_row() {
    let main =
        "#include \"q.h\"\nint ext();\nint u() { return root::a2() + root::keep() + ext(); }\n";
    let tree = Tree::new(&[("q.h", Q_H), ("main.cpp", main)]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let root = opening(fe, "q.h", "root");
            let segs = split_at(root, at(fe, ("q.h", Q_H), "int a2();"));
            let build = |opt: &PlacementOptions| {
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
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"))
            };
            let session = build(&a8());
            let file = ("main.cpp", main);
            let listed = session.reference_observed_placements();
            for marker in ["a2() +", "keep() +"] {
                let row = reference_at(fe, file, marker);
                let entry = session.reference_observed_placement(row).expect(marker);
                assert_eq!(site(entry), s("main.cpp", off(main, marker)), "{compat}: {marker}");
                assert!(listed.contains(entry), "{compat}: {marker}");
            }
            let ext = reference_at(fe, file, "ext(); }");
            assert_eq!(session.reference_observed_placement(ext), None, "{compat}");
            let fleet = build(&PlacementOptions::off());
            let a2 = reference_at(fe, file, "a2() +");
            assert_eq!(fleet.reference_observed_placement(a2), None, "{compat}");
        });
    }
}

/// Each entry of `list` against the per-position A8 answer at its
/// position: the same instance, liveness and witness, pairing aside.
/// Returns the mismatches.
fn pin(fe: &FrontEnd<'_, '_>, list: &[ObservedPlacement]) -> Vec<String> {
    let mut out = Vec::new();
    for o in list {
        let bare =
            ObservedPlacement { pairing: kiln_driver::ObservedPairing::Unpaired, ..o.clone() };
        match per_position(fe, o) {
            Some(answer) if answer == bare => {}
            answer => out.push(format!("{:?}: entry {bare:#?} answer {answer:#?}", site(o))),
        }
    }
    out
}

/// The roles of `list` as (kind, role), sorted and deduplicated.
fn roles(list: &[ObservedPlacement]) -> Vec<(ObservedGroupKind, ObservedPairRole)> {
    let mut out: Vec<_> = list.iter().flat_map(groups).map(|(_, k, r)| (k, r)).collect();
    out.sort_by_key(|&(k, r)| (format!("{k:?}"), format!("{r:?}")));
    out.dedup();
    out
}

/// Gate (2) takes a command's answer for a construction position from its
/// session's entry or from the per-position A8 answer there
/// (`FrontEnd::placement_admissible_with_options` with the observed-unit
/// scope): the two agree. For each construction kind (a split cut and an
/// opening's body start, a directive pair's directive and guard, a
/// nomination's provider, a retained-nominee stub) the session's entry is
/// the per-position answer: the same instance, liveness and witness.
#[test]
fn wp5439_construction_entries_are_the_per_position_answers() {
    let main = "#include \"arm.h\"\n#include \"plain.h\"\nint main() { return 0; }\n";
    let pair = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; }\n\
                #include \"dir.h\"\n#include \"guard.h\"\n";
    let cuts = Tree::new(&[("arm.h", ARM_H), ("plain.h", PLAIN_H), ("main.cpp", main)]);
    let pairs = Tree::new(&[
        ("lookup.h", LOOKUP_H),
        ("dir.h", DIR_H),
        ("guard.h", GUARD_H),
        ("main.cpp", pair),
    ]);
    let stubs = Tree::new(&[
        ("kb.h", STUB_KB),
        ("kbtest.h", STUB_KBTEST),
        ("late.h", STUB_LATE),
        ("main.cpp", STUB_MAIN),
    ]);
    for compat in COMPATS {
        cuts.run("main.cpp", compat, |fe| {
            let arm = opening(fe, "arm.h", "root");
            let plain = opening(fe, "plain.h", "root");
            let mut segs = split_at(arm, at(fe, ("arm.h", ARM_H), "struct A2;")).to_vec();
            segs.extend(split_at(plain, at(fe, ("plain.h", PLAIN_H), "struct B2;")));
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[arm, plain],
                &segs,
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let all = session.observed_placements();
            assert_eq!(all.len(), 4, "{compat}: two cuts and two body starts");
            assert_eq!(
                roles(&all),
                [(ObservedGroupKind::SplitOpening, ObservedPairRole::Member)],
                "{compat}"
            );
            assert_eq!(pin(fe, &all), Vec::<String>::new(), "{compat}: cuts and body starts");
        });
        pairs.run("main.cpp", compat, |fe| {
            let session = pair_session(fe, ("dir.h", DIR_H), ("guard.h", GUARD_H), &a8())
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let all = session.observed_placements();
            let have = roles(&all);
            for want in [
                (ObservedGroupKind::DirectivePair, ObservedPairRole::Member),
                (ObservedGroupKind::Nomination, ObservedPairRole::Provider),
            ] {
                assert!(have.contains(&want), "{compat}: {want:?} in {have:?}");
            }
            assert_eq!(pin(fe, &all), Vec::<String>::new(), "{compat}: pair and nomination");
        });
        stubs.run("main.cpp", compat, |fe| {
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
            let pair = SplitDirectivePair {
                retained_directive: directive,
                retained: &legacy,
                guard: None,
            };
            let stub = SplitRetainedStub {
                directive,
                at: at(fe, kbtest, "namespace {"),
                path: &legacy,
                id: 0x5439_0002,
            };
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
            let all = session.observed_placements();
            assert_eq!(all.len(), 2, "{compat}: the stub and the retained directive");
            assert_eq!(pin(fe, &all), Vec::<String>::new(), "{compat}: stub");
        });
    }
}

/// The entry of a written reference (spec/ast.md §4.3.1): one entry per
/// position of a row that relies on a cut, at the first token of that row's
/// own range at its expansion location; `reference_observed_placement` is
/// `Some` for a row if and only if the row itself relies on a cut. For
/// `root::a2()` that is the terminal `a2` (the qualifier `root` names the
/// cut opening's namespace and relies on nothing); for `CALL(root::a2())`
/// and the macro `T` (`root::a2()` in its body) it is the outermost
/// invocation's macro-name token, where the relying `a2` row gets the entry
/// and the `root` row at the same position gets `None`; for `a::b::y()`
/// with `b` declared inside the cut opening `a`, the qualifier row `b` has
/// an entry of its own beside `y`'s.
#[test]
fn wp5439_reference_entry_positions() {
    let main = "#include \"q.h\"\n#define CALL(x) x\n#define T root::a2()\n\
                int u() { return root::a2() + CALL(root::a2()) + T; }\n";
    let nest = "namespace a {\nint keep();\nnamespace b {\nint x();\nint y();\n}\nint z();\n}\n\
                int v() { return a::b::y() + a::z(); }\n";
    let tree = Tree::new(&[("q.h", Q_H), ("main.cpp", main), ("nest.cpp", nest)]);
    // Each row as (expansion offset, is a qualifier row, its entry's offset).
    let rows = |fe: &FrontEnd<'_, '_>, session: &RequalSession<'_, '_>| {
        let mut out = Vec::new();
        for (row, r) in fe.ast.written_refs.iter() {
            let (_, at) = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)).unwrap();
            let entry = session.reference_observed_placement(row).map(|o| site(o).1);
            out.push((at, r.role == RefRole::Nns, entry));
        }
        out
    };
    let line = off(main, "int u()");
    let call = off(main, "CALL(root");
    let macro_t = line + past(&main[line as usize..], "+ ") + 19;
    assert_eq!(&main[macro_t as usize..macro_t as usize + 2], "T;");
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let root = opening(fe, "q.h", "root");
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                &split_at(root, at(fe, ("q.h", Q_H), "int a2();")),
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let first = off(main, "root::a2() +");
            let a2 = first + 6;
            assert_eq!(
                sites(session.reference_observed_placements()),
                [s("main.cpp", a2), s("main.cpp", call), s("main.cpp", macro_t)],
                "{compat}"
            );
            assert_eq!(
                rows(fe, &session),
                [
                    (first, true, None),
                    (a2, false, Some(a2)),
                    (call, true, None),
                    (call, false, Some(call)),
                    (macro_t, true, None),
                    (macro_t, false, Some(macro_t)),
                ],
                "{compat}"
            );
        });
        tree.run("nest.cpp", compat, |fe| {
            let outer = opening(fe, "nest.cpp", "a");
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[outer],
                &split_at(outer, at(fe, ("nest.cpp", nest), "namespace b")),
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let call_y = off(nest, "a::b::y");
            let (at_b, at_y) = (call_y + 3, call_y + 6);
            let (call_z, at_z) = (off(nest, "a::z"), off(nest, "a::z") + 3);
            assert_eq!(
                rows(fe, &session),
                [
                    (call_y, true, None),
                    (at_b, true, Some(at_b)),
                    (at_y, false, Some(at_y)),
                    (call_z, true, None),
                    (at_z, false, Some(at_z)),
                ],
                "{compat}"
            );
        });
    }
}

/// `SplitOpening` groups are not disjoint: one group per cut opening, and a
/// position is listed once with every membership. Nested openings `a` and
/// `b` both cut at `int y();`: the cut is a member of both groups, `b`'s
/// body start is a member of `b`'s group and a dependent of `a`'s (it lies
/// inside `a`), and `y()` depends on both.
#[test]
fn wp5439_nested_openings_share_a_member() {
    use ObservedGroupKind::SplitOpening as Split;
    use ObservedPairRole::{Dependent, Member};
    let nest = "namespace a {\nint keep();\nnamespace b {\nint x();\nint y();\n}\nint z();\n}\n\
                int v() { return a::b::y() + a::z(); }\n";
    let tree = Tree::new(&[("nest.cpp", nest)]);
    for compat in COMPATS {
        tree.run("nest.cpp", compat, |fe| {
            let a = opening(fe, "nest.cpp", "a");
            let b = opening(fe, "nest.cpp", "b");
            let y = at(fe, ("nest.cpp", nest), "int y();");
            let mut segs = split_at(a, y).to_vec();
            segs.extend(split_at(b, y));
            let session = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[a, b],
                &segs,
                sym(fe, "moved"),
                &[],
                &a8(),
            )
            .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            let all = session.observed_placements();
            let by_site: Vec<_> = all.iter().map(|o| (site(o).1, groups(o))).collect();
            assert_eq!(
                by_site,
                [
                    (off(nest, "int y();"), vec![(0, Split, Member), (1, Split, Member)]),
                    (past(nest, "namespace a {"), vec![(0, Split, Member)]),
                    (past(nest, "namespace b {"), vec![(0, Split, Dependent), (1, Split, Member)]),
                ],
                "{compat}"
            );
            let call = reference_at(fe, ("nest.cpp", nest), "y() +");
            let entry = session.reference_observed_placement(call).unwrap();
            assert_eq!(groups(entry), [(0, Split, Dependent), (1, Split, Dependent)], "{compat}");
            // Different cuts in the two nested openings are refused.
            let mut segs = split_at(a, at(fe, ("nest.cpp", nest), "int z();")).to_vec();
            segs.extend(split_at(b, y));
            let refused = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[a, b],
                &segs,
                sym(fe, "moved"),
                &[],
                &a8(),
            );
            assert_eq!(refused.err().map(|e| e.reason), Some(RequalReason::UnsupportedForm));
        });
    }
}

/// Whether `session` carries no receipt and no step-7 assumption: no
/// assumption bit, no A5 macro, no A6 arm, no A7 paste product.
fn no_receipt(session: &RequalSession<'_, '_>) -> bool {
    session.placement_assumptions() == kiln_driver::PlacementAssumptions::NONE
        && session.assumed_external_macros() == kiln_driver::AssumedExternalMacros::None
        && session.assumed_observed_arms() == kiln_driver::AssumedObservedArms::None
        && session.assumed_paste_products() == kiln_driver::AssumedPasteProducts::None
}

/// A cut inside a conditional group of its file, with the opening's body
/// start, and the second cut of the wrap, outside the group.
const PROBE_A_H: &str = "namespace root {\nint keep();\n#if !SOME_MACRO\nint a1();\nint a2();\n\
#else\nint a1();\nint a2();\n#endif\nint tail();\nint t2();\n}\n";

/// Two alternative `{` arms of one opening, the cut in the second.
const PROBE_B_H: &str = "#ifdef ALT\nnamespace root { int alt();\n#else\nnamespace root { int a1();\n\
int a2();\n#endif\nint tail();\n}\n";

/// The split of `file`'s (first) `root` at each of `cuts` under `opt`:
/// retained up to the first cut, then alternately moved and retained.
fn split_root<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    file: (&str, &str),
    cuts: &[&str],
    opt: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    let root = opening(fe, file.0, "root");
    let mut segs = Vec::new();
    let mut start = None;
    for (i, cut) in cuts.iter().enumerate() {
        let side = if i.is_multiple_of(2) { SplitSide::Retained } else { SplitSide::Moved };
        let end = Some(at(fe, file, cut));
        segs.push(OpeningWrapSegment { opening: root, start, end, side });
        start = end;
    }
    let side = if cuts.len().is_multiple_of(2) { SplitSide::Retained } else { SplitSide::Moved };
    segs.push(OpeningWrapSegment { opening: root, start, end: None, side });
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
}

/// KNOWN DEFECT, NOT WANTED BEHAVIOUR (WP-5443 fixes it): fleet scope
/// certifies, with no receipt and no assumption, (a) a cut inside an
/// `#if !SOME_MACRO` group while the opening's body start (or the wrap's
/// other cut) lies outside it, and (b) a cut in the second of two
/// alternative `{` arms of one opening. Both verdicts are unsound: a
/// configuration of the unit that defines `SOME_MACRO` or `ALT` splits the
/// opening differently, or not at all. WP-5443 turns them into a refusal or
/// an A6 receipt; this test pins today's verdict so that change shows.
#[test]
fn wp5439_known_defect_fleet_certifies_cuts_in_conditional_groups() {
    let tree = Tree::new(&[
        ("a.h", PROBE_A_H),
        ("b.h", PROBE_B_H),
        ("a.cpp", "#include \"a.h\"\nint main_a();\n"),
        ("b.cpp", "#include \"b.h\"\nint main_b();\n"),
    ]);
    let fleet = PlacementOptions::off();
    for compat in COMPATS {
        tree.run("a.cpp", compat, |fe| {
            for cuts in [&["int a2();"][..], &["int a2();", "int t2();"]] {
                let session = split_root(fe, ("a.h", PROBE_A_H), cuts, &fleet)
                    .unwrap_or_else(|e| panic!("{compat}: {cuts:?}: {e:?}"));
                assert!(no_receipt(&session), "{compat}: {cuts:?}");
            }
        });
        tree.run("b.cpp", compat, |fe| {
            let session = split_root(fe, ("b.h", PROBE_B_H), &["int a2();"], &fleet)
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert!(no_receipt(&session), "{compat}");
        });
    }
}

/// Under A8 a cut opening whose `{` sits in a conditional group that ends
/// before its `}` is refused at build time with `ObservedPairing`, at the
/// `{`: a unit that takes another arm reads text the cut moves under
/// another opening and none of this opening's members, so no group of the
/// record can show it. An opening whose `{` and `}` lie in one group (an
/// include guard, or the whole opening in an `#ifdef` arm) and one whose
/// `{` is in no group but whose cut is (shape (a), which gate (4) catches)
/// still build.
#[test]
fn wp5439_opening_brace_in_a_group_ending_in_its_body_is_refused() {
    let whole = "#ifdef WHOLE\n#else\nnamespace root { int a1();\nint a2();\n}\n#endif\n";
    let tree = Tree::new(&[
        ("a.h", PROBE_A_H),
        ("b.h", PROBE_B_H),
        ("w.h", whole),
        ("arm.h", ARM_H),
        ("main.cpp", "#include \"a.h\"\n#include \"b.h\"\n#include \"w.h\"\n#include \"arm.h\"\n"),
    ]);
    for compat in COMPATS {
        tree.run("main.cpp", compat, |fe| {
            let refused = split_root(fe, ("b.h", PROBE_B_H), &["int a2();"], &a8());
            let refusal = refused.err().unwrap_or_else(|| panic!("{compat}: admitted"));
            assert_eq!(refusal.reason, RequalReason::ObservedPairing, "{compat}");
            let lbrace = at(fe, ("b.h", PROBE_B_H), "{ int a1();");
            assert_eq!(refusal.boundary, Some(lbrace), "{compat}");
            for (file, cut) in [
                (("a.h", PROBE_A_H), "int a2();"),
                (("w.h", whole), "int a2();"),
                (("arm.h", ARM_H), "struct A2;"),
            ] {
                let built = split_root(fe, file, &[cut], &a8());
                assert!(built.is_ok(), "{compat}: {}: {:?}", file.0, built.err());
            }
        });
    }
}

/// Gate (5): a cut inside `#if !SOME_MACRO` of `a.h` while the body start
/// is outside it (shape (a)), in a build of three commands: `a.cpp`,
/// `a.cpp -DSOME_MACRO=1`, and `third.cpp -DSOME_MACRO=1`, which calls
/// `root::tail()` as written. The cut is read by `a.cpp` alone.
/// - Fleet sessions only: no record lists the cut, so the edit is vetoed by
///   (5) alone (for `a.cpp`, the one command that reads the cut).
/// - `a.cpp`'s A8 record present: the other two read the body start but
///   not the cut, and break the opening's group: (4).
///
/// The twin cuts at `int t2();`, outside the group: every command reads
/// the cut, and with each command's A8 session the edit is admitted (with
/// fleet sessions only, (5) still vetoes).
#[test]
fn wp5439_cut_no_record_lists_is_vetoed() {
    let a_cpp = "#include \"a.h\"\nint main_a();\n";
    let third = "#include \"a.h\"\nint use() { return root::tail(); }\n";
    let tree = Tree::new(&[("a.h", PROBE_A_H), ("a.cpp", a_cpp), ("third.cpp", third)]);
    let commands: [Command<'_>; 3] =
        [("a.cpp", &[]), ("a.cpp", &["SOME_MACRO=1"]), ("third.cpp", &["SOME_MACRO=1"])];
    let rests = [Rests { file: ("third.cpp", third), marker: "tail();", form: Form::AsWritten }];
    let file = ("a.h", PROBE_A_H);
    let edit = |cut: &'static str, a8_in: fn(&FrontEnd<'_, '_>) -> bool| {
        move |fe: &FrontEnd<'_, '_>| {
            if !live_at(fe, file, cut) {
                return own(fe, None, &rests);
            }
            let opt = if a8_in(fe) { a8() } else { PlacementOptions::off() };
            own(fe, Some(split_root(fe, file, &[cut], &opt)), &rests)
        }
    };
    let nowhere: fn(&FrontEnd<'_, '_>) -> bool = |_| false;
    let everywhere: fn(&FrontEnd<'_, '_>) -> bool = |_| true;
    for compat in COMPATS {
        let inside = Writes { constructs: &[("a.h", off(PROBE_A_H, "int a2();"))], spellings: &[] };
        let fleet = contract(&tree, compat, &commands, inside, edit("int a2();", nowhere));
        assert_eq!(fleet, [vetoed_unseen(&[5]), admitted(), admitted()], "{compat}");
        let recorded = contract(&tree, compat, &commands, inside, edit("int a2();", everywhere));
        let broken = || Verdict { vetoes: vec![4], liveness_only: vec![0] };
        assert_eq!(recorded, [admitted(), broken(), broken()], "{compat}");
        let outside =
            Writes { constructs: &[("a.h", off(PROBE_A_H, "int t2();"))], spellings: &[] };
        let fleet = contract(&tree, compat, &commands, outside, edit("int t2();", nowhere));
        let unlisted = || vetoed_unseen(&[5]);
        assert_eq!(fleet, [unlisted(), unlisted(), unlisted()], "{compat}");
        let recorded = contract(&tree, compat, &commands, outside, edit("int t2();", everywhere));
        assert_eq!(recorded, [admitted(), admitted(), admitted()], "{compat}");
    }
}

/// Two sibling openings of `root`, each whole inside its own arm (`{` and
/// `}` in the same arm), the shape of a header that declares one API per
/// threading model.
const THREADS_H: &str = "#if THREADS\nnamespace root {\nint a1();\nint a2();\n}\n#else\nnamespace root {\nint b1();\n}\n#endif\n";

/// The twin of the conditional-brace refusal: an opening wholly inside one
/// arm is no such opening. In the command that takes the `#if THREADS`
/// arm, moving that opening whole and splitting it inside both build under
/// A8; the refusal applies only to a group that ends before the opening's
/// `}`, never to an opening wholly inside one arm.
#[test]
fn wp5439_opening_wholly_inside_one_arm_builds() {
    let tree = Tree::new(&[("t.h", THREADS_H), ("main.cpp", "#include \"t.h\"\nint m();\n")]);
    for compat in COMPATS {
        tree.run_defining("main.cpp", &["THREADS=1"], compat, |fe| {
            let file = ("t.h", THREADS_H);
            for cuts in [&[][..], &["int a2();"]] {
                let built = split_root(fe, file, cuts, &a8());
                let session = built.unwrap_or_else(|e| panic!("{compat}: {cuts:?}: {e:?}"));
                assert!(!session.observed_placements().is_empty() || cuts.is_empty(), "{compat}");
            }
        });
    }
}

/// A cut inside an `#if !SOME_MACRO` arm with the opening's body start
/// outside it, in a build whose every command reads the arm: each command's
/// A8 session builds, no command breaks the opening's group, and the edit
/// is admitted.
#[test]
fn wp5439_cut_in_an_arm_every_command_reads_is_admitted() {
    let a_cpp = "#include \"a.h\"\nint main_a();\n";
    let other = "#include \"a.h\"\nint use() { return root::keep(); }\n";
    let tree = Tree::new(&[("a.h", PROBE_A_H), ("a.cpp", a_cpp), ("other.cpp", other)]);
    let commands: [Command<'_>; 2] = [("a.cpp", &[]), ("other.cpp", &[])];
    let rests = [Rests { file: ("other.cpp", other), marker: "keep();", form: Form::AsWritten }];
    let file = ("a.h", PROBE_A_H);
    let writes = Writes { constructs: &[("a.h", off(PROBE_A_H, "int a2();"))], spellings: &[] };
    for compat in COMPATS {
        let verdicts = contract(&tree, compat, &commands, writes, |fe| {
            own(fe, Some(split_root(fe, file, &["int a2();"], &a8())), &rests)
        });
        assert_eq!(verdicts, [admitted(), admitted()], "{compat}");
    }
}
