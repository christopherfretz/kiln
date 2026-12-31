//! Compare both paths on the units built by the placement tests. Include
//! refused cuts, both ends of declaration extents and user headers even
//! when the original test asks only about the main file. Also check every
//! line start on this module's fixtures.

use std::collections::BTreeSet;

use kiln_ast::Ast;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{PlacementOptions, placement_hazard_cut, placement_hazards};
use kiln_pp::PpRecord;
use kiln_source::{FileId, SourceManager};

pub(super) fn front(fe: &FrontEnd<'_, '_>) {
    if let Some(pp) = fe.pp.record() {
        compare(fe.ast, fe.sm, pp);
    } else if let Some(file) = fe.main_file {
        let opts = PlacementOptions::off().with_observed_unit_scope();
        assert_eq!(
            fe.placement_hazard_cut(file, 0, &opts).materialize(),
            fe.placement_hazards(file, 0, &opts)
        );
    }
}

fn candidates(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    lines: bool,
) -> BTreeSet<(FileId, u32)> {
    let mut cuts = BTreeSet::new();
    // Test the entered location, not the underlying buffer. A resolved
    // but skipped header may have an identity without any source text.
    let headers = pp.incs().iter().filter_map(|inc| {
        if let kiln_pp::IncOutcome::Entered { base } = inc.outcome
            && !sm.is_in_system_header(base)
        {
            inc.file
        } else {
            None
        }
    });
    for file in
        pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied()).chain(headers)
    {
        if sm.is_loaded(file) && !sm.file_name(file).starts_with('<') {
            cuts.insert((file, 0));
            cuts.insert((file, sm.file_len(file).unwrap()));
            if !lines {
                continue;
            }
            let bytes = sm.text(file).as_bytes();
            for (i, &b) in bytes.iter().enumerate() {
                if b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                    cuts.insert((file, off32(i + 1)));
                }
            }
        }
    }
    for (_, extent) in ast.decl_extents.iter() {
        for loc in [extent.full.lo, extent.full.hi] {
            if let Some((file, offset)) = sm.offset_of(sm.expansion_loc(loc))
                && cuts.contains(&(file, 0))
            {
                cuts.insert((file, offset));
            }
        }
    }
    cuts
}

pub(super) fn compare(ast: &Ast, sm: &SourceManager, pp: &PpRecord) {
    compare_cuts(ast, sm, pp, false);
}

fn lines(fe: &FrontEnd<'_, '_>) {
    compare_cuts(fe.ast, fe.sm, fe.pp.record().unwrap(), true);
}

fn compare_cuts(ast: &Ast, sm: &SourceManager, pp: &PpRecord, lines: bool) {
    let cuts = candidates(ast, sm, pp, lines);
    for a5 in [PlacementOptions::off(), PlacementOptions::with_a5_discover_all()] {
        for a6 in [false, true] {
            let opts = a5.clone().with_a6_observed_configurations(a6);
            for opts in [opts.clone(), opts.with_a7_discover_all()] {
                for opts in [opts.clone(), opts.with_observed_unit_scope()] {
                    for &(file, at) in &cuts {
                        check(ast, sm, pp, file, at, &opts);
                    }
                }
            }
        }
    }
}

/// Replay a test's own allowlist or command identity as well as the switches.
pub(super) fn policy(unit: &super::Unit<'_>, opts: &PlacementOptions) {
    if opts.command_tag.is_some()
        || (opts.a5 != PlacementOptions::off().a5
            && opts.a5 != PlacementOptions::with_a5_discover_all().a5)
        || matches!(opts.a7, kiln_driver::A7PasteProductPolicy::Allowlist(_))
    {
        for (file, at) in candidates(unit.ast, unit.sm, unit.pp, false) {
            check(unit.ast, unit.sm, unit.pp, file, at, opts);
            check(unit.ast, unit.sm, unit.pp, file, at, &opts.clone().with_observed_unit_scope());
        }
    }
}

fn check(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    at: u32,
    opts: &PlacementOptions,
) {
    let expected = placement_hazards(ast, sm, pp, file, at, opts);
    let cut = placement_hazard_cut(ast, sm, pp, file, at, opts);
    assert_eq!(cut.has_blocking, expected.blocking_hazards().next().is_some());
    assert_eq!(cut.materialize(), expected, "{} at {at}, {opts:?}", sm.file_name(file));
}

use super::wp5412_scope::{a8, file_of, off32, run};
use kiln_ast::ns_lookup::NsCounterfactual;
use kiln_driver::{PlacementHazardCut, RequalSession};

fn session(fe: &FrontEnd<'_, '_>, file: FileId, at: u32) -> PlacementHazardCut {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
        .with_placement_options(a8())
        .placement_hazard_cut(file, at)
}

#[test]
fn sessions_and_direct_queries_share_stable_keys_in_either_order() {
    let src = "#if ALT\nnamespace z {\n#endif\nint a();\n#if !SECOND\nint b();\n#else\nnamespace x {\n#endif\nint c();\n";
    let offsets = ["int a", "int b", "int c"].map(|m| off32(src.find(m).unwrap()));
    for reverse in [false, true] {
        run("placement-shared", "-fclang-compat=22", &[], src, &[], false, |fe| {
            lines(fe);
            let file = fe.main_file.unwrap();
            let opts = a8();
            let mut order = offsets;
            if reverse {
                order.reverse();
            }
            let first = session(fe, file, order[0]);
            let mut old = Vec::new();
            for at in order {
                let cut = fe.placement_hazard_cut(file, at, &opts);
                let expected = fe.placement_hazards(file, at, &opts);
                assert!(expected.verdict.is_ok());
                assert!(!expected.hazards.is_empty());
                assert_eq!(first.table(), cut.table());
                assert_eq!(cut.materialize(), expected);
                let mut entries = expected.hazards.iter();
                for range in &cut.ranges {
                    for row in range.rows.clone() {
                        let h = first.finding(row, range.variant).unwrap();
                        assert_eq!(&*h, entries.next().unwrap());
                    }
                }
                assert!(entries.next().is_none());
                old.push((at, cut));
            }
            for (at, cut) in old {
                let later = session(fe, file, at);
                assert_eq!(cut.table(), later.table());
                assert_eq!(cut.ranges, later.ranges);
                assert_eq!(cut.materialize(), fe.placement_hazards(file, at, &opts));
            }
            let mut tagged = opts.clone();
            tagged.command_tag = Some("second".into());
            assert_ne!(first.table(), fe.placement_hazard_cut(file, offsets[0], &tagged).table());
            for (at, opts) in [(offsets[0] + 1, opts), (offsets[0], PlacementOptions::off())] {
                let a = fe.placement_hazard_cut(file, at, &opts);
                let b = fe.placement_hazard_cut(file, at, &opts);
                assert_ne!(a.table(), first.table());
                assert_ne!(a.table(), b.table());
                assert_eq!(a.materialize(), b.materialize());
            }
        });
    }
}

#[test]
fn cancellation_retry_and_two_instances_with_a_command_line_prefix() {
    let src = "int start();\n#ifdef PAIR\nnamespace extra {\n#endif\nint between();\n#ifdef PAIR\n}\n#endif\nint end();\n#include \"again.h\"\n#include \"again.h\"\nint last();\n";
    let prefix = "#ifdef OPTIONAL\nnamespace hidden {\n#endif\n";
    let twice = "#ifdef CHANGE\nnamespace maybe {\n#endif\nint repeated();\n";
    run(
        "placement-spans",
        "-fclang-compat=22",
        &["-include", "prefix.h"],
        src,
        &[("prefix.h", prefix), ("again.h", twice)],
        false,
        |fe| {
            lines(fe);
            let file = fe.main_file.unwrap();
            for opts in [a8(), PlacementOptions::with_a6().with_observed_unit_scope()] {
                let at = |marker: &str| {
                    fe.placement_hazard_cut(file, off32(src.find(marker).unwrap()), &opts)
                };
                let start = at("int start").materialize();
                let between = at("int between").materialize();
                let end = at("int end").materialize();
                assert!(start.verdict.is_ok() && between.verdict.is_ok() && end.verdict.is_ok());
                assert!(!start.hazards.is_empty());
                assert!(between.hazards.len() > end.hazards.len(), "{between} vs {end}");
                let twice_file = file_of(fe, "again.h").unwrap();
                let inside = fe.placement_hazard_cut(
                    twice_file,
                    off32(twice.find("int repeated").unwrap()),
                    &opts,
                );
                assert!(inside.verdict.is_err());
                assert_eq!(
                    inside.materialize(),
                    fe.placement_hazards(
                        twice_file,
                        off32(twice.find("int repeated").unwrap()),
                        &opts
                    )
                );
                assert_eq!(
                    at("int last").materialize(),
                    fe.placement_hazards(file, off32(src.find("int last").unwrap()), &opts)
                );
            }
        },
    );
}

#[test]
fn unterminated_chain_with_the_cut_in_its_live_arm() {
    let src = "#ifndef MISSING\nint x();\nint y();\n";
    run("placement-open", "-fclang-compat=22", &[], src, &[], true, |fe| {
        lines(fe);
        let at = off32(src.find("int y").unwrap());
        let file = fe.main_file.unwrap();
        let cut = fe.placement_hazard_cut(file, at, &a8());
        assert_eq!(cut.materialize(), fe.placement_hazards(file, at, &a8()));
        assert!(cut.verdict.is_err());
    });
}

#[test]
fn retry_choice_is_local_to_a_cut() {
    let src = "int early();\n#if ALT\nnamespace unseen {\n#endif\nint late();\n";
    run("placement-retry", "-fclang-compat=22", &[], src, &[], false, |fe| {
        lines(fe);
        let main = fe.main_file.unwrap();
        let early = off32(src.find("int early").unwrap());
        let late = off32(src.find("int late").unwrap());
        let strict = PlacementOptions::off();
        let opts = PlacementOptions::with_a6().with_observed_unit_scope();
        assert!(fe.placement_hazards(main, early, &strict).verdict.is_ok());
        assert!(fe.placement_hazards(main, late, &strict).verdict.is_err());
        for at in [early, late, early, late] {
            let cut = fe.placement_hazard_cut(main, at, &opts);
            assert!(cut.verdict.is_ok());
            assert_eq!(cut.materialize(), fe.placement_hazards(main, at, &opts));
        }
    });
}

#[test]
fn a_precheck_without_a_witness_has_a_record_for_each_reported_site() {
    use kiln_driver::PlacementHazardVariant::Explicit;

    let src = "#define CHECK defined(X)\nint a();\nint b();\n";
    run("placement-sites", "-fclang-compat=22", &[], src, &[], false, |fe| {
        lines(fe);
        let file = fe.main_file.unwrap();
        let query = |at| {
            let cut = fe.placement_hazard_cut(file, at, &a8());
            assert!(cut.verdict.is_ok());
            assert_eq!(cut.materialize(), fe.placement_hazards(file, at, &a8()));
            assert!(matches!(cut.ranges[0].variant, Explicit(_)));
            cut
        };
        let a = query(off32(src.find("int a").unwrap()));
        let b = query(off32(src.find("int b").unwrap()));
        assert_eq!(a.table(), b.table());
        assert_eq!(a.ranges[0].rows, b.ranges[0].rows);
        assert_ne!(a.ranges[0].variant, b.ranges[0].variant);
        assert_eq!(a.ranges, query(off32(src.find("int a").unwrap())).ranges);
        let first = a.ranges[0].rows.start;
        assert_eq!(
            a.finding(first, b.ranges[0].variant).as_deref(),
            b.materialize().hazards.first()
        );
        assert!(a.finding(first, Explicit(usize::MAX)).is_none());
    });
}

#[test]
fn paired_macros_cancel_between_cuts() {
    let src = "#if PAIR\n#define O PAIR namespace a5 {\n#define C PAIR }\n#else\n#define O\n#define C\n#endif\nO\nint q();\nC\n#define G ALT\nint r();\n";
    // The fixture checks the forward order. Replay with the cached prefix
    // past the closer, then revisit the declaration inside the pair.
    run("placement-a5-pair", "-fclang-compat=22", &[], src, &[], false, |fe| {
        lines(fe);
        let main = fe.main_file.unwrap();
        for opts in [a8(), PlacementOptions::with_a5_discover_all().with_observed_unit_scope()] {
            for marker in ["int r", "int q", "int r"] {
                check(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    main,
                    off32(src.find(marker).unwrap()),
                    &opts,
                );
            }
        }
    });
}
