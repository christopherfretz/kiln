//! WP-5416 package 3: the A8 records of a hazard report. Under the
//! observed-unit scope every step-7 finding of an admitted cut carries an
//! `ObservedHazard`: the instance that raised it, its order relative to the
//! cut, whether A8 demoted it, and the narrowest obligation the unit
//! observed. The positive tests pin the records of the `wp5409.rs` row
//! shapes; the negative twins pin `Agreement` where nothing narrower can be
//! stated, `After` for a site after the cut, no record on a refusal, the
//! fleet report unchanged and the report verdict equal to the
//! `_with_options` verdict throughout (`report` checks the last three for
//! every query).

use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    ArmLiveness, AssumedObservedArms, CutOrder, InstanceKey, ObservedHazard, ObservedObligation,
    PlacementHazard, PlacementHazardReport, PlacementHazardRule, ScopeClaim, WaivedArmTarget,
};
use kiln_source::FileId;

use super::wp5409::{ATTRS_H, COMP_H, LATE_H, TABLE_FORWARDED, TABLE_INC, UNIT, enum_header};
use super::wp5412_scope::{COMPATS, a8, file_of, off32, run};
use super::{
    PlacementAssumptions, PlacementOptions, PpRecordScope, before,
    placement_admissible_in_with_options, placement_hazards_in, scratch,
};

fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `h` as the fleet query with the same A5, A6 and A7 policies reports it.
fn as_fleet(h: &PlacementHazard) -> PlacementHazard {
    let mut f = h.clone();
    let observed = f.observed.take().expect("an admitted A8 finding has a record");
    if observed.demoted {
        f.waived_by = PlacementAssumptions::NONE;
    }
    f
}

/// The report for `(file, at)`, checked against the verdict of the
/// `_with_options` form, the `FrontEnd` form and the fleet report with the
/// same A5, A6 and A7 policies: under fleet scope no finding has a record
/// and `Display` shows none; under A8 a refusal has one finding and no
/// record, and an admitted cut has a record on every finding, the fleet
/// findings exactly (demoted where fleet scope refuses), and no obligation
/// narrower than `Agreement` after the cut.
fn report(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    at: usize,
    opts: &PlacementOptions,
    ctx: &str,
) -> PlacementHazardReport {
    let pp = fe.pp.record().unwrap();
    let at = off32(at);
    let r = placement_hazards_in(fe.ast, fe.sm, pp, file, at, fe.ast.tu, opts);
    let verdict =
        placement_admissible_in_with_options(fe.ast, fe.sm, pp, file, at, fe.ast.tu, opts);
    assert_eq!(r.verdict, verdict, "{ctx}: {r}");
    assert_eq!(fe.placement_hazards_in(file, at, fe.ast.tu, opts), r, "{ctx}");
    let mut fleet_opts = opts.clone();
    fleet_opts.scope = ScopeClaim::Fleet;
    let fleet = placement_hazards_in(fe.ast, fe.sm, pp, file, at, fe.ast.tu, &fleet_opts);
    assert!(fleet.hazards.iter().all(|h| h.observed.is_none()), "{ctx}: {fleet}");
    assert!(!fleet.to_string().contains("observed="), "{ctx}: {fleet}");
    if opts.scope == ScopeClaim::Fleet {
        assert_eq!(r, fleet, "{ctx}");
        return r;
    }
    let Ok(ev) = &r.verdict else {
        assert_eq!(r.hazards.len(), 1, "{ctx}: {r}");
        assert_eq!(r.hazards[0].observed, None, "{ctx}: {r}");
        assert!(!r.to_string().contains("observed="), "{ctx}: {r}");
        return r;
    };
    assert_eq!(ev.assumptions, PlacementAssumptions::A8_OBSERVED_UNIT, "{ctx}");
    assert!(r.blocking_hazards().next().is_none(), "{ctx}: {r}");
    for h in &r.hazards {
        let o = h.observed.as_ref().unwrap_or_else(|| panic!("{ctx}: no record: {r}"));
        assert_eq!(o.demoted, h.waived_by == PlacementAssumptions::A8_OBSERVED_UNIT, "{ctx}");
        assert!(
            !matches!(o.obligation, ObservedObligation::IncludeState { .. }),
            "{ctx}: IncludeState is reserved: {r}"
        );
        if o.order == CutOrder::After {
            assert_eq!(o.obligation, ObservedObligation::Agreement, "{ctx}: {r}");
        }
        assert!(fleet.hazards.contains(&as_fleet(h)), "{ctx}: {h:?} not in {fleet}");
    }
    for f in &fleet.hazards {
        assert!(r.hazards.iter().any(|h| as_fleet(h) == *f), "{ctx}: {f:?} not in {r}");
    }
    r
}

fn only<'r>(r: &'r PlacementHazardReport, ctx: &str) -> (&'r PlacementHazard, &'r ObservedHazard) {
    assert_eq!(r.hazards.len(), 1, "{ctx}: {r}");
    let h = &r.hazards[0];
    (h, h.observed.as_ref().unwrap())
}

fn key<'o>(o: &'o ObservedHazard, ctx: &str) -> &'o InstanceKey {
    o.instance.as_ref().unwrap_or_else(|| panic!("{ctx}: no instance: {o}"))
}

/// The design's row 0: the forwarded-paste table gives a demoted
/// `R2UnstableMacro` in the table's instance (anchored at the include in
/// `value.h`, inside the enum), before the cut, with the chain state the
/// unit observed there.
#[test]
fn forwarded_paste_table_records_a_demoted_r2_with_its_chain_state() {
    let header = enum_header("", "Name##Val,");
    let files = [("value.h", header.as_str()), ("table.def", TABLE_FORWARDED)];
    for compat in COMPATS {
        run("wp5416-row0", compat, &[], UNIT, &files, false, |fe| {
            let main = fe.main_file.unwrap();
            let at = before(UNIT, "struct AAMDNodes;");
            let fleet = report(fe, main, at, &PlacementOptions::off(), compat);
            assert!(fleet.verdict.is_err(), "{compat}: {fleet}");
            let r = report(fe, main, at, &a8(), compat);
            let (h, o) = only(&r, compat);
            assert_eq!(h.rule, PlacementHazardRule::R2UnstableMacro, "{compat}");
            assert!(o.demoted, "{compat}");
            assert_eq!(o.order, CutOrder::Before, "{compat}");
            let k = key(o, compat);
            assert_eq!(base(&k.file), "table.def", "{k}");
            assert!(k.entered, "{k}");
            assert_eq!(k.path.len(), 2, "{k}");
            assert_eq!(base(&k.path[0].file), "value.h", "{k}");
            assert_eq!(k.path[0].line, 7, "{k}");
            assert_eq!(k.path[1].file, "unit.cpp", "{k}");
            assert_eq!(k.anchor, 1, "{k}");
            let ObservedObligation::ChainState(chain) = &o.obligation else {
                panic!("{compat}: {r}");
            };
            assert_eq!(&chain.instance, k, "{compat}");
            assert_eq!(chain.order, CutOrder::Before, "{compat}");
            assert_eq!(Some(&chain.opener), h.chain_opener.as_ref(), "{compat}");
            let arms: Vec<_> =
                chain.arms.iter().map(|a| (a.condition_text.as_str(), a.liveness)).collect();
            assert_eq!(
                arms,
                [
                    ("#ifndef HANDLE_GLOBAL", ArmLiveness::Taken),
                    ("implicit #else", ArmLiveness::NotTaken)
                ],
                "{compat}"
            );
            assert_eq!(chain.arms, h.arms, "{compat}");
            let shown = r.to_string();
            assert!(shown.contains(" observed=(before in [./table.def <- ./value.h:7"), "{shown}");
            assert!(shown.contains("chain-state ./table.def:1"), "{shown}");
            assert!(shown.contains(" demoted)\n  arm: "), "{shown}");
        });
    }
}

/// The design's row 7: the table is entered inside the enum with its
/// selector dead, and in a second unit again at file scope after the cut
/// with the selector live. Both units record the first instance's chain,
/// `Before` and not taken, with equal observations: arm liveness is read in
/// the raising instance, not command-wide (the selector arm is live in the
/// second unit's later instance).
#[test]
fn row7_selector_records_equal_observations_with_and_without_a_later_live_instance() {
    const ASK: &str = "#include \"attrs.h\"
namespace llvm {
class A;
struct B;
}
";
    const LIVE: &str = "#include \"attrs.h\"
namespace llvm {
class A;
struct B;
}
#define GET_NAMES
#include \"tbl.inc\"
";
    let files = [("tbl.inc", TABLE_INC), ("attrs.h", ATTRS_H)];
    let a6_a8 =
        PlacementOptions::off().with_a6_observed_configurations(true).with_observed_unit_scope();
    for compat in COMPATS {
        let mut seen = Vec::new();
        for (name, unit) in [("wp5416-row7-ask", ASK), ("wp5416-row7-live", LIVE)] {
            let ctx = format!("{name} {compat}");
            let record = run(name, compat, &[], unit, &files, false, |fe| {
                let main = fe.main_file.unwrap();
                let at = before(unit, "struct B;");
                let _ = report(fe, main, at, &a6_a8, &ctx);
                let r = report(fe, main, at, &a8(), &ctx);
                let (h, o) = only(&r, &ctx);
                if unit == LIVE {
                    assert_eq!(h.rule, PlacementHazardRule::A6LiveConflict, "{ctx}");
                }
                assert!(o.demoted, "{ctx}");
                assert_eq!(o.order, CutOrder::Before, "{ctx}");
                let k = key(o, &ctx);
                assert_eq!(base(&k.file), "tbl.inc", "{k}");
                assert_eq!(base(&k.path[0].file), "attrs.h", "{k}");
                assert_eq!(k.anchor, 1, "{k}");
                let ObservedObligation::ChainState(chain) = &o.obligation else {
                    panic!("{ctx}: {r}");
                };
                assert_eq!(chain.order, CutOrder::Before, "{ctx}");
                let opener = &chain.arms[0];
                assert_eq!(opener.condition_text, "#ifdef GET_NAMES", "{ctx}");
                assert_eq!(opener.liveness, ArmLiveness::NotTaken, "{ctx}");
                o.clone()
            });
            seen.push(record);
        }
        assert_eq!(seen[0], seen[1], "{compat}");
    }
}

/// The design's rows 2 to 6 shape (the open name `noinline`, with the
/// skipped `<stdarg.h>` includes in its receipt): one obligation per
/// finding, and a finding whose receipt spans several include sites records
/// `Agreement`, under A8 alone and with A5 and A6, where the finding stays
/// waived by A5 and A6 rather than demoted.
#[test]
fn rows2_6_receipt_over_several_include_sites_records_agreement() {
    const NEED: &str = "#define __need___va_list
#include <stdarg.h>
#include \"comp.h\"
namespace n {
NOINL void f();
int x;
}
#include \"late.h\"
";
    let files = [("comp.h", COMP_H), ("late.h", LATE_H)];
    let all = PlacementOptions::with_a5_discover_all()
        .with_a6_observed_configurations(true)
        .with_observed_unit_scope();
    for compat in COMPATS {
        run("wp5416-rows2-6", compat, &[], NEED, &files, false, |fe| {
            let main = fe.main_file.unwrap();
            let at = before(NEED, "int x;");
            for (opts, demoted) in [(a8(), true), (all.clone(), false)] {
                let ctx = format!("rows2-6 {compat} demoted={demoted}");
                let r = report(fe, main, at, &opts, &ctx);
                let (h, o) = only(&r, &ctx);
                assert_eq!(h.rule, PlacementHazardRule::A5ExternalMacro, "{ctx}");
                assert_eq!(o.demoted, demoted, "{ctx}");
                assert_eq!(o.order, CutOrder::Before, "{ctx}");
                assert_eq!(o.obligation, ObservedObligation::Agreement, "{ctx}: {r}");
                let AssumedObservedArms::Known(targets) = &h.a6_receipt else {
                    panic!("{ctx}: {r}");
                };
                let includes = targets
                    .iter()
                    .filter(|t| matches!(t, WaivedArmTarget::SkippedInclude { file, .. } if base(file) == "stdarg.h"))
                    .count();
                assert!(includes > 1, "{ctx}: {r}");
            }
        });
    }
}

/// Negative twin: the finding's chain lies in a file with no stable name
/// (`<stdin>`, an unidentifiable arm), so the record is `Agreement`.
#[test]
fn unidentifiable_arm_records_agreement() {
    let dir = scratch::scratch("wp5416-unidentifiable");
    let src = "#ifdef ALT\nnamespace q {\n#endif\n#include \"h.h\"\n";
    let header = "namespace n {\nvoid a();\nvoid b();\n}\n";
    std::fs::write(dir.join("<stdin>"), src).unwrap();
    std::fs::write(dir.join("h.h"), header).unwrap();
    for compat in COMPATS {
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some((*dir).clone());
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.pp_record_resolve_skipped = true;
        opts.decl_extents = true;
        let argv: Vec<String> = ["-std=c++20", compat, "-fsyntax-only", "-x", "c++", "<stdin>"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let res = run_front_end("kiln++", &argv, opts, |fe| {
            let main = fe.main_file.unwrap();
            assert_eq!(fe.sm.file_name(main), "<stdin>", "{compat}");
            let file = file_of(fe, "h.h").unwrap();
            let at = before(header, "void b();");
            let r = report(fe, file, at, &a8(), compat);
            assert!(r.verdict.is_ok(), "{compat}: {r}");
            let (h, o) = only(&r, compat);
            assert_eq!(h.chain_opener.as_ref().map(|s| s.file.as_str()), Some("<stdin>"));
            assert!(o.demoted, "{compat}");
            assert_eq!(o.order, CutOrder::Before, "{compat}");
            assert_eq!(o.obligation, ObservedObligation::Agreement, "{compat}: {r}");
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{compat}");
        assert!(res.value.is_some(), "{compat}");
    }
}

/// Rule E sites for the cut's file, in a header with an anchored key. A
/// re-entry that the guard skips after the cut is `After` with `Agreement`
/// and belongs to its includer (`mid.h`), since a guard-skipped inclusion
/// is no instance; one in a dead arm before the cut is `Before`.
#[test]
fn guard_skipped_reentries_are_ordered_at_their_include_in_the_includer() {
    const IN: &str = "#ifndef IN_H\n#define IN_H\nnamespace n {\nvoid a();\nvoid b();\n}\n#endif\n";
    const AFTER: &str = "#include \"in.h\"\n#ifdef X\n#undef IN_H\n#endif\n#include \"in.h\"\n";
    const DEAD: &str = "#ifdef ALT\n#include \"in.h\"\n#endif\n#include \"in.h\"\n";
    for compat in COMPATS {
        for (name, mid, order, line) in [
            ("wp5416-reentry-after", AFTER, CutOrder::After, 5),
            ("wp5416-reentry-dead", DEAD, CutOrder::Before, 2),
        ] {
            let ctx = format!("{name} {compat}");
            let files = [("in.h", IN), ("mid.h", mid)];
            run(name, compat, &[], "#include \"mid.h\"\n", &files, false, |fe| {
                let file = file_of(fe, "in.h").unwrap();
                let at = before(IN, "void b();");
                let r = report(fe, file, at, &a8(), &ctx);
                let (h, o) = only(&r, &ctx);
                assert_eq!(h.rule, PlacementHazardRule::RuleEConditionalEntry, "{ctx}");
                assert_eq!(h.raising_site.as_ref().map(|s| s.line), Some(line), "{ctx}: {r}");
                assert!(o.demoted, "{ctx}");
                assert_eq!(o.order, order, "{ctx}: {r}");
                let k = key(o, &ctx);
                assert_eq!(base(&k.file), "mid.h", "{ctx}: {k}");
                assert_eq!(k.anchor, 1, "{ctx}: {k}");
                assert_eq!(o.obligation, ObservedObligation::Agreement, "{ctx}: {r}");
            });
        }
    }
}

/// The directive that entered the cut's file, on the includer path, and
/// the findings about it encloses the cut.
#[test]
fn includer_path_findings_enclose_the_cut() {
    const IN: &str = "namespace n {\nvoid a();\nvoid b();\n}\n";
    const MID: &str = "#define HDR \"in.h\"
#ifdef ALT
#undef HDR
#define HDR \"other.h\"
#endif
#include HDR
";
    let files = [("in.h", IN), ("mid.h", MID)];
    for compat in COMPATS {
        run("wp5416-includer-path", compat, &[], "#include \"mid.h\"\n", &files, false, |fe| {
            let file = file_of(fe, "in.h").unwrap();
            let r = report(fe, file, before(IN, "void b();"), &a8(), compat);
            assert!(!r.hazards.is_empty(), "{compat}: {r}");
            for h in &r.hazards {
                assert_eq!(h.rule, PlacementHazardRule::RuleEConditionalEntry, "{compat}: {r}");
                let o = h.observed.as_ref().unwrap();
                assert_eq!(o.order, CutOrder::Encloses, "{compat}: {r}");
                assert_eq!(base(&key(o, compat).file), "mid.h", "{compat}: {r}");
            }
        });
    }
}

/// Two entered instances of one header before the cut keep one record
/// each, with their own keys, and each observes its own chain.
#[test]
fn findings_of_two_instances_keep_their_own_keys() {
    const D: &str = "#ifdef ALT\nnamespace q {\n#endif\nvoid c();\n#ifdef ALT2\n}\n#endif\n";
    const MID: &str =
        "#include \"d.h\"\n#include \"d.h\"\nnamespace n {\nvoid a();\nvoid b();\n}\n";
    let files = [("d.h", D), ("mid.h", MID)];
    for compat in COMPATS {
        run("wp5416-two-instances", compat, &[], "#include \"mid.h\"\n", &files, false, |fe| {
            let file = file_of(fe, "mid.h").unwrap();
            let r = report(fe, file, before(MID, "void b();"), &a8(), compat);
            let mut keys = std::collections::BTreeSet::new();
            for h in r.hazards.iter().filter(|h| h.rule == PlacementHazardRule::R1InactiveBranch) {
                let o = h.observed.as_ref().unwrap();
                let k = key(o, compat);
                assert_eq!(base(&k.file), "d.h", "{compat}: {r}");
                let ObservedObligation::ChainState(chain) = &o.obligation else {
                    panic!("{compat}: {r}");
                };
                assert_eq!(&chain.instance, k, "{compat}");
                keys.insert((k.path[0].line, chain.opener.line));
            }
            assert_eq!(keys, [(1, 1), (1, 5), (2, 1), (2, 5)].into(), "{compat}: {r}");
        });
    }
}

/// A refused A8 query is answered by its reason alone: one finding, no
/// record, and kiln computes none.
#[test]
fn refused_a8_reports_carry_no_records() {
    const SRC: &str = "#define OPEN {\nnamespace n OPEN\nvoid a();\nvoid b();\n}\n";
    const ERR: &str =
        "#ifdef ALT\nnamespace q {\n#endif\nnamespace n {\nvoid a();\nvoid b();\n}\n#error boom\n";
    for compat in COMPATS {
        for (name, src, errors) in
            [("wp5416-refused-macro", SRC, false), ("wp5416-refused-pp-error", ERR, true)]
        {
            run(name, compat, &[], src, &[], errors, |fe| {
                let main = fe.main_file.unwrap();
                let r = report(fe, main, before(src, "void b();"), &a8(), name);
                assert!(r.verdict.is_err(), "{name} {compat}: {r}");
            });
        }
    }
}
