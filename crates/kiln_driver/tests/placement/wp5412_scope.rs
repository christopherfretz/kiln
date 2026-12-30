//! WP-5412 package 1: the observed-unit scope (A8). Under
//! `PlacementOptions::with_observed_unit_scope` an admitted cut is the
//! observed claim of one compile command: steps 1 to 6 on its own
//! preprocessing, a scope witness and the liveness of the position in every
//! instance of the file. Step 7 does not run. The positive tests admit the
//! X-macro tables of `wp5409.rs` and pin the
//! witness and the instance keys; the negative twins keep every refusal of
//! steps 1 to 6, a macro-made opening and a unit with a preprocessing error
//! refused; the cross-unit twins apply the agreement rule to two units.

use kiln_ast::DeclId;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    ArmLiveness, CutOrder, FileContentId, InstanceKey, PositionLiveness, ScopeClaim, ScopeWitness,
    WitnessOpening, position_liveness,
};
use kiln_source::FileId;

use super::wp5409::{
    ATTRS_H, CDEFS_H, COMP_H, COMPOUND_H, LATE_H, TABLE_DIRECT, TABLE_FORWARDED, TABLE_INC, UNIT,
    enum_header,
};
use super::{
    PlacementAssumptions, PlacementEvidence, PlacementOptions, PpRecordScope, R, after, before,
    placement_admissible_in_with_options, placement_admissible_with_evidence,
    placement_admissible_with_options, placement_hazards_in, scratch,
};

pub(super) const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

pub(super) fn a8() -> PlacementOptions {
    PlacementOptions::off().with_observed_unit_scope()
}

/// Runs `unit.cpp` (with `files` beside it) and hands the front end to
/// `inspect`. `errors_ok` lets a unit with diagnostics through. The
/// placement queries answer on a unit cut short too (stopped early, or
/// unknown), so the closure is called on one
/// ([`FrontEndOptions::call_on_cut_short`], WP-5444), and `fe.unit_end`
/// agrees with the report's.
pub(super) fn run<T: Send>(
    name: &str,
    compat: &str,
    args: &[&str],
    unit: &str,
    files: &[(&str, &str)],
    errors_ok: bool,
    inspect: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch::scratch(name);
    for (path, text) in files {
        std::fs::write(dir.join(path), text).unwrap();
    }
    std::fs::write(dir.join("unit.cpp"), unit).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some((*dir).clone());
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.pp_record_resolve_skipped = true;
    opts.decl_extents = true;
    opts.call_on_cut_short = true;
    let mut command: Vec<String> = vec![
        "-std=c++20".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
    ];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    command.push("unit.cpp".into());
    let res = run_front_end("kiln++", &command, opts, |fe| {
        super::wp6968::front(fe);
        (fe.unit_end.clone(), inspect(fe))
    })
    .unwrap();
    if !errors_ok {
        assert_eq!(res.errors, 0, "{name} {compat} {args:?}: errors");
    }
    assert_eq!(res.driver_errors, 0, "{name} {compat} {args:?}: driver errors");
    let (end, value) = res.value.unwrap_or_else(|| panic!("{name} {compat}: callback did not run"));
    assert_eq!(end, res.unit_end, "{name} {compat}: the closure's unit end is the report's");
    value
}

pub(super) fn file_of(fe: &FrontEnd<'_, '_>, name: &str) -> Option<FileId> {
    fe.sm.file_ids().find(|&id| {
        let n = fe.sm.file_name(id);
        n == name || n.ends_with(&format!("/{name}"))
    })
}

fn ns(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    fe.ast
        .namespace_defs()
        .find(|def| {
            fe.ast.decls.get(def.decl).name().as_ident().map(|s| fe.ast.symbols().as_str(s))
                == Some(name)
        })
        .unwrap_or_else(|| panic!("namespace `{name}`"))
        .decl
}

pub(super) fn off32(at: usize) -> u32 {
    u32::try_from(at).unwrap()
}

/// The fleet answer, which carries no observation.
pub(super) fn fleet(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    at: usize,
) -> Result<PlacementEvidence, R> {
    let pp = fe.pp.record().unwrap();
    let res = placement_admissible_with_options(
        fe.ast,
        fe.sm,
        pp,
        file,
        off32(at),
        &PlacementOptions::off(),
    );
    assert_eq!(res, placement_admissible_with_evidence(fe.ast, fe.sm, pp, file, off32(at)));
    if let Ok(ev) = &res {
        assert_eq!(ev.observed, None);
        assert!(!ev.assumptions.contains(PlacementAssumptions::A8_OBSERVED_UNIT));
    }
    res
}

/// The A8 answer for `(file, at)` relative to `outer` (`None`: the unit),
/// checked against the `FrontEnd` forms, the hazard report and the
/// liveness query, and against A8 with A5, A6 and A7 on.
pub(super) fn observed(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    at: usize,
    outer: Option<DeclId>,
) -> Result<PlacementEvidence, R> {
    let pp = fe.pp.record().unwrap();
    let outer = outer.unwrap_or(fe.ast.tu);
    let at = off32(at);
    let res = placement_admissible_in_with_options(fe.ast, fe.sm, pp, file, at, outer, &a8());
    assert_eq!(res, fe.placement_admissible_in_with_options(file, at, outer, &a8()));
    if outer == fe.ast.tu {
        assert_eq!(res, fe.placement_admissible_with_options(file, at, &a8()));
    }
    let all = PlacementOptions::with_a5_discover_all()
        .with_a6_observed_configurations(true)
        .with_a7_discover_all()
        .with_observed_unit_scope();
    assert_eq!(all.scope, ScopeClaim::ObservedUnit);
    let res_all = placement_admissible_in_with_options(fe.ast, fe.sm, pp, file, at, outer, &all);
    assert_eq!(res_all, res, "A5, A6 and A7 changed an A8 verdict");
    let report = placement_hazards_in(fe.ast, fe.sm, pp, file, at, outer, &a8());
    assert_eq!(report.verdict, res, "{report}");
    assert_eq!(report.blocking_hazards().next().is_none(), res.is_ok(), "{report}");
    for h in report.waived_hazards() {
        assert!(h.waived_by.contains(PlacementAssumptions::A8_OBSERVED_UNIT) || res.is_err());
    }
    if let Ok(ev) = &res {
        assert_eq!(ev.assumptions, PlacementAssumptions::A8_OBSERVED_UNIT);
        assert!(ev.assumed_external_macros.is_none());
        assert!(ev.assumed_observed_arms.is_none());
        assert!(ev.assumed_paste_products.is_none());
        let seen = ev.observed.as_ref().expect("an A8 answer carries its observation");
        let liveness = position_liveness(fe.ast, fe.sm, pp, file, at).unwrap();
        assert_eq!(seen.liveness, liveness);
        let live: Vec<_> = liveness.live_instances().collect();
        assert_eq!(live.len(), 1, "{liveness:?}");
        assert_eq!(live[0].instance, seen.instance);
        assert_eq!(seen.witness.content, content_of(fe, file));
        assert_eq!(seen.witness.file, fe.sm.file_name(file));
        assert_eq!(seen.witness.offset, at);
        assert!(!liveness.precompiled);
    }
    res
}

fn content_of(fe: &FrontEnd<'_, '_>, file: FileId) -> FileContentId {
    let text = fe.sm.text(file);
    FileContentId {
        len: u32::try_from(text.len()).unwrap(),
        hash: kiln_source::hash::content_hash(text.as_bytes()),
    }
}

fn witness(ev: &Result<PlacementEvidence, R>, ctx: &str) -> ScopeWitness {
    let ev = ev.as_ref().unwrap_or_else(|r| panic!("{ctx}: refused {r:?}"));
    ev.observed.as_ref().unwrap().witness.clone()
}

fn opening(src: &str, head: &str, name: Option<&str>, inline: bool) -> WitnessOpening {
    let h = before(src, head);
    WitnessOpening {
        head: off32(h),
        brace: off32(h + src[h..].find('{').unwrap()),
        name: name.map(str::to_owned),
        inline,
    }
}

fn names(w: &ScopeWitness) -> Vec<Option<&str>> {
    w.openings.iter().map(|o| o.name.as_deref()).collect()
}

/// The three tables of `wp5409.rs` (forwarded paste, direct paste,
/// forwarded plain) admit under A8 alone at the row-0 cut, which fleet scope
/// refuses. The witness is the one `namespace llvm` opening of the unit.
#[test]
fn x_macro_tables_admit_under_a8_with_their_witness() {
    let tables = [
        ("wp5412-forwarded", "Name##Val,", TABLE_FORWARDED),
        ("wp5412-direct", "Name##Val,", TABLE_DIRECT),
        ("wp5412-plain", "Name,", TABLE_FORWARDED),
    ];
    for compat in COMPATS {
        for (name, leaf, table) in tables {
            let header = enum_header("", leaf);
            let files = [("value.h", header.as_str()), ("table.def", table)];
            run(name, compat, &[], UNIT, &files, false, |fe| {
                let ctx = format!("{name} {compat}");
                let main = fe.main_file.unwrap();
                let at = before(UNIT, "struct AAMDNodes;");
                assert!(fleet(fe, main, at).is_err(), "{ctx}: fleet scope admits");
                let res = observed(fe, main, at, None);
                let w = witness(&res, &ctx);
                assert_eq!(w.openings, [opening(UNIT, "namespace llvm", Some("llvm"), false)]);
                let seen = res.unwrap().observed.unwrap();
                assert!(seen.instance.file.ends_with("unit.cpp"), "{ctx}");
                assert!(seen.instance.path.is_empty() && seen.instance.anchored().is_none());
                assert!(seen.instance.entered);
                let pp = fe.pp.record().unwrap();
                let report =
                    placement_hazards_in(fe.ast, fe.sm, pp, main, off32(at), fe.ast.tu, &a8());
                // The step-7 findings that refuse under fleet scope stay as
                // records waived by A8.
                assert!(!report.hazards.is_empty(), "{ctx}: {report}");
                for h in &report.hazards {
                    assert_eq!(
                        h.waived_by,
                        PlacementAssumptions::A8_OBSERVED_UNIT,
                        "{ctx}: {report}"
                    );
                }
            });
        }
    }
}

/// Row 0 cuts in a header (`Instruction.h:37` reduced): the key names the
/// include in the main file and is anchored there.
#[test]
fn x_macro_table_cut_in_a_header_has_an_anchored_key() {
    const INSTR: &str = "#ifndef INSTR_H
#define INSTR_H
namespace llvm {
class A;
struct AAMDNodes;
}
#endif
";
    const MAIN: &str = "#include \"value.h\"
#include \"instr.h\"
";
    let header = enum_header("", "Name##Val,");
    let files = [("value.h", header.as_str()), ("table.def", TABLE_FORWARDED), ("instr.h", INSTR)];
    for compat in COMPATS {
        run("wp5412-row0-header", compat, &[], MAIN, &files, false, |fe| {
            let file = file_of(fe, "instr.h").unwrap();
            let at = before(INSTR, "struct AAMDNodes;");
            assert!(fleet(fe, file, at).is_err(), "{compat}");
            let res = observed(fe, file, at, None);
            let w = witness(&res, compat);
            assert_eq!(w.openings, [opening(INSTR, "namespace llvm", Some("llvm"), false)]);
            let key = res.unwrap().observed.unwrap().instance;
            assert!(key.file.ends_with("instr.h"), "{key:?}");
            assert_eq!(key.path.len(), 1, "{key:?}");
            assert!(key.path[0].file.ends_with("unit.cpp"), "{key:?}");
            assert_eq!(key.path[0].byte_range.0, off32(before(MAIN, "#include \"instr.h\"")));
            assert_eq!(key.path[0].line, 2);
            assert_eq!(key.anchor, 1);
            assert_eq!(key.anchored(), Some(&key.path[..1]));
        });
    }
}

/// The per-row repro shapes of `wp5409.rs` in the units fleet scope cannot
/// certify (row 1 with the header entered again after the cut, row 7 with
/// the selector taken in a later instance, row 9): each admits under A8
/// alone with the unit's opening as witness.
#[test]
fn per_row_repro_shapes_admit_under_a8() {
    const ROW1: &str = "#include \"ct.h\"
namespace n {
NOINL void f();
int x;
}
#define CT_B
#include \"ct.h\"
#include \"late.h\"
";
    const ROW7: &str = "#include \"attrs.h\"
namespace llvm {
class A;
struct B;
}
#define GET_NAMES
#include \"tbl.inc\"
";
    const ROW9: &str = "#include \"cd.h\"
#include \"comp.h\"
CD_BEGIN
NOINL void g(void);
CD_END
namespace n {
int x;
}
#include \"late.h\"
";
    type Files<'a> = &'a [(&'a str, &'a str)];
    let rows: [(&str, &str, &str, &str, Files<'_>); 3] = [
        (
            "wp5412-row1",
            ROW1,
            "int x;",
            "namespace n",
            &[("comp.h", COMP_H), ("late.h", LATE_H), ("ct.h", COMPOUND_H)],
        ),
        (
            "wp5412-row7",
            ROW7,
            "struct B;",
            "namespace llvm",
            &[("tbl.inc", TABLE_INC), ("attrs.h", ATTRS_H)],
        ),
        (
            "wp5412-row9",
            ROW9,
            "int x;",
            "namespace n",
            &[("comp.h", COMP_H), ("late.h", LATE_H), ("cd.h", CDEFS_H)],
        ),
    ];
    for compat in COMPATS {
        for (name, unit, marker, head, files) in rows {
            run(name, compat, &[], unit, files, false, |fe| {
                let ctx = format!("{name} {compat}");
                let main = fe.main_file.unwrap();
                let at = before(unit, marker);
                if name == "wp5412-row7" {
                    let pp = fe.pp.record().unwrap();
                    let a6 = PlacementOptions::off().with_a6_observed_configurations(true);
                    let fleet_a6 =
                        placement_admissible_with_options(fe.ast, fe.sm, pp, main, off32(at), &a6);
                    assert!(fleet_a6.is_err(), "{ctx}: fleet A6 admits");
                }
                let w = witness(&observed(fe, main, at, None), &ctx);
                let label = head.trim_start_matches("namespace ");
                assert_eq!(w.openings, [opening(unit, head, Some(label), false)], "{ctx}");
            });
        }
    }
}

/// A header with a scope-changing arm that this unit does not take, before
/// the cut: fleet scope refuses (step 7), A8 admits with the unit's opening.
#[test]
fn dead_scope_changing_arm_before_the_cut_admits() {
    const ALT: &str = "namespace n {
#ifdef ALT
}
namespace m {
#endif
void a();
void b();
}
";
    for compat in COMPATS {
        run(
            "wp5412-dead-arm",
            compat,
            &[],
            "#include \"alt.h\"\n",
            &[("alt.h", ALT)],
            false,
            |fe| {
                let file = file_of(fe, "alt.h").unwrap();
                let at = before(ALT, "void b();");
                assert!(
                    matches!(fleet(fe, file, at), Err(R::ConditionalArmChangesScope { .. })),
                    "{compat}"
                );
                let w = witness(&observed(fe, file, at, None), compat);
                assert_eq!(w.openings, [opening(ALT, "namespace n", Some("n"), false)]);
            },
        );
    }
}

/// The `_in` forms give a witness that starts at `outer`.
#[test]
fn witness_of_the_in_forms_starts_at_outer() {
    const SRC: &str = "namespace a {
void x();
namespace b {
void y();
void z();
}
}
";
    for compat in COMPATS {
        run("wp5412-in", compat, &[], SRC, &[], false, |fe| {
            let main = fe.main_file.unwrap();
            let at = before(SRC, "void z();");
            let oa = opening(SRC, "namespace a", Some("a"), false);
            let ob = opening(SRC, "namespace b", Some("b"), false);
            let tu = witness(&observed(fe, main, at, None), compat);
            assert_eq!(tu.openings, [oa.clone(), ob.clone()]);
            let from_a = witness(&observed(fe, main, at, Some(ns(fe, "a"))), compat);
            assert_eq!(from_a.openings, [oa, ob.clone()]);
            let from_b = witness(&observed(fe, main, at, Some(ns(fe, "b"))), compat);
            assert_eq!(from_b.openings, [ob]);
        });
    }
}

/// `namespace a::b {` gives two openings with one head and one brace;
/// `inline` is recorded per component, as the AST has it: a reopening of an
/// inline namespace that does not spell `inline` is inline (WP-5415).
#[test]
fn nested_namespace_definition_gives_one_opening_per_component() {
    const SRC: &str = "namespace a::b {
void x();
void y();
}
namespace c::inline d {
void p();
void q();
}
inline namespace e {
void r();
void s();
}
namespace e {
void t();
void u();
}
";
    for compat in COMPATS {
        run("wp5412-nested", compat, &[], SRC, &[], false, |fe| {
            let main = fe.main_file.unwrap();
            let w = witness(&observed(fe, main, before(SRC, "void y();"), None), compat);
            let oa = opening(SRC, "namespace a::b", Some("a"), false);
            let ob = WitnessOpening { name: Some("b".into()), ..oa.clone() };
            assert_eq!(w.openings, [oa, ob.clone()]);
            let in_b =
                witness(&observed(fe, main, before(SRC, "void y();"), Some(ns(fe, "b"))), compat);
            assert_eq!(in_b.openings, [ob]);
            let w = witness(&observed(fe, main, before(SRC, "void q();"), None), compat);
            let oc = opening(SRC, "namespace c::inline d", Some("c"), false);
            let od = WitnessOpening { name: Some("d".into()), inline: true, ..oc.clone() };
            assert_eq!(w.openings, [oc, od]);
            let w = witness(&observed(fe, main, before(SRC, "void s();"), None), compat);
            assert_eq!(w.openings, [opening(SRC, "inline namespace e", Some("e"), true)]);
            let w = witness(&observed(fe, main, before(SRC, "void u();"), None), compat);
            assert_eq!(w.openings, [opening(SRC, "namespace e {\nvoid t", Some("e"), true)]);
        });
    }
}

/// A guarded header entered twice (text after the guard keeps the second
/// include from being skipped): liveness lists both instances, the first
/// live and the second dead in its guard's arm, each with its own key. A
/// header whose guard covers the whole file is not entered again, so it has
/// one instance.
#[test]
fn liveness_lists_every_instance_of_a_guarded_header() {
    const G: &str = "#ifndef G_H
#define G_H
namespace g {
void a();
void b();
}
#endif
extern int tail;
";
    const WHOLE: &str = "#ifndef W_H\n#define W_H\nnamespace w {\nvoid a();\n}\n#endif\n";
    const MAIN: &str = "#include \"g.h\"
#include \"g.h\"
";
    for compat in COMPATS {
        run("wp5412-guarded", compat, &[], MAIN, &[("g.h", G)], false, |fe| {
            let file = file_of(fe, "g.h").unwrap();
            let at = before(G, "void b();");
            let pp = fe.pp.record().unwrap();
            let l = position_liveness(fe.ast, fe.sm, pp, file, off32(at)).unwrap();
            assert_eq!(fe.position_liveness(file, off32(at)), Ok(l.clone()));
            assert_eq!(l.instances.len(), 2, "{l:?}");
            let [first, second] = &l.instances[..] else { unreachable!() };
            assert!(first.live && first.dead_arm.is_none(), "{l:?}");
            assert!(!second.live, "{l:?}");
            let arm = second.dead_arm.as_ref().unwrap();
            assert_eq!(arm.instance, second.instance);
            assert_eq!(arm.order, CutOrder::Encloses);
            assert_eq!(arm.arm.condition_text, "#ifndef G_H");
            assert_eq!(arm.arm.liveness, ArmLiveness::NotTaken);
            assert_eq!((arm.arm.chain_id, arm.arm.arm_index), (0, 0));
            assert!(arm.arm.file.ends_with("g.h"));
            assert_ne!(first.instance, second.instance);
            for (i, inst) in l.instances.iter().enumerate() {
                let key = &inst.instance;
                assert_eq!(key.anchor, 1, "{key:?}");
                assert_eq!(key.path[0].line, u32::try_from(i + 1).unwrap(), "{key:?}");
            }
            // A guard that does not cover the whole file fails step 6, under
            // A8 as under fleet scope.
            assert_eq!(fleet(fe, file, at), Err(R::OutsideIncludeGuard));
            assert_eq!(observed(fe, file, at, None), Err(R::OutsideIncludeGuard));
        });
        let main = "#include \"w.h\"\n#include \"w.h\"\n";
        run("wp5412-whole-guard", compat, &[], main, &[("w.h", WHOLE)], false, |fe| {
            let file = file_of(fe, "w.h").unwrap();
            let at = off32(before(WHOLE, "void a();"));
            let l = fe.position_liveness(file, at).unwrap();
            assert_eq!(l.instances.len(), 1, "{l:?}");
            assert!(l.instances[0].live);
            let seen =
                observed(fe, file, before(WHOLE, "void a();"), None).unwrap().observed.unwrap();
            assert_eq!(seen.instance, l.instances[0].instance);
            assert_eq!(seen.witness.openings, [opening(WHOLE, "namespace w", Some("w"), false)]);
        });
    }
}

/// Every refusal of steps 1 to 6 stays the same under A8.
#[test]
fn step_1_to_6_refusals_are_unchanged() {
    const SRC: &str = "#define M(x) x
namespace n {
M(void a();)
/* note */
#define X 1
void b();
#if 0
void c();
#endif
void d();
}
extern \"C\" {
void e();
void f();
}
";
    let cases = [
        (before(SRC, "M(void") + 2, R::InsideMacroInvocation),
        (before(SRC, "/* note") + 3, R::InsideComment),
        (before(SRC, "#define X") + 3, R::InsideDirective),
        (before(SRC, "void b();") + 2, R::NotMemberBoundary),
        (before(SRC, "void c();"), R::SkippedGroup),
        (before(SRC, "void f();"), R::InsideLinkageOrExport),
    ];
    for compat in COMPATS {
        run("wp5412-steps", compat, &[], SRC, &[], false, |fe| {
            let main = fe.main_file.unwrap();
            for (at, reason) in cases {
                assert_eq!(fleet(fe, main, at), Err(reason), "{compat} at {at}");
                assert_eq!(observed(fe, main, at, None), Err(reason), "{compat} at {at}");
            }
            let pp = fe.pp.record().unwrap();
            let l = position_liveness(fe.ast, fe.sm, pp, main, off32(before(SRC, "void c();")))
                .unwrap();
            assert_eq!(l.instances.len(), 1, "{l:?}");
            assert!(!l.instances[0].live);
            let arm = l.instances[0].dead_arm.as_ref().unwrap();
            assert_eq!(arm.arm.condition_text, "#if 0");
            assert_eq!(arm.arm.liveness, ArmLiveness::NotTaken);
            assert!(observed(fe, main, before(SRC, "void d();"), None).is_ok(), "{compat}");
        });
    }
}

/// An unguarded header read twice, an unguarded position of a header
/// included twice, and headers entered inside a namespace or a linkage
/// block refuse under A8 as under fleet scope.
#[test]
fn includes_refused_by_steps_1_to_6_stay_refused() {
    const U: &str = "namespace u {\nvoid a();\nvoid b();\n}\n";
    const H: &str = "\n#ifndef H\n#define H\nvoid x();\n#endif\n";
    const IN: &str = "void a();\nvoid b();\n";
    const C: &str = "void c();\nvoid d();\n";
    const MAIN: &str = "#include \"u.h\"
#include \"u.h\"
#include \"h.h\"
#include \"h.h\"
namespace N {
#include \"in.h\"
}
extern \"C\" {
#include \"c.h\"
}
";
    let files = [("u.h", U), ("h.h", H), ("in.h", IN), ("c.h", C)];
    for compat in COMPATS {
        run("wp5412-includes", compat, &[], MAIN, &files, false, |fe| {
            let pp = fe.pp.record().unwrap();
            let u = file_of(fe, "u.h").unwrap();
            let at = before(U, "void b();");
            assert_eq!(fleet(fe, u, at), Err(R::MultipleInstances));
            assert_eq!(observed(fe, u, at, None), Err(R::MultipleInstances));
            let l = position_liveness(fe.ast, fe.sm, pp, u, off32(at)).unwrap();
            assert_eq!(l.live_instances().count(), 2, "{l:?}");
            let h = file_of(fe, "h.h").unwrap();
            assert_eq!(fleet(fe, h, 0), Err(R::OutsideIncludeGuard));
            assert_eq!(observed(fe, h, 0, None), Err(R::OutsideIncludeGuard));
            for (name, text) in [("in.h", IN), ("c.h", C)] {
                let f = file_of(fe, name).unwrap();
                let at = after(text, "();\n");
                let expected = fleet(fe, f, at);
                assert_eq!(expected, Err(R::OpeningSpansFiles), "{compat} {name}");
                assert_eq!(observed(fe, f, at, None), expected, "{compat} {name}");
            }
        });
    }
}

/// An opening whose `{` or head comes from a macro has no statable witness
/// and refuses under A8. A name from a macro is the name the AST gives.
#[test]
fn macro_made_openings_refuse_and_macro_names_are_the_ast_names() {
    const NAMED: &str = "#define NAME llvm\nnamespace NAME {\nvoid a();\nvoid b();\n}\n";
    let refused = [
        "#define OPEN {\nnamespace n OPEN\nvoid a();\nvoid b();\n}\n",
        "#define NS namespace\nNS n {\nvoid a();\nvoid b();\n}\n",
        "#define BEGIN namespace n {\nBEGIN\nvoid a();\nvoid b();\n}\n",
        "#define INL inline\nINL namespace n {\nvoid a();\nvoid b();\n}\n",
    ];
    for compat in COMPATS {
        for (i, src) in refused.iter().enumerate() {
            run("wp5412-macro-opening", compat, &[], src, &[], false, |fe| {
                let main = fe.main_file.unwrap();
                let at = before(src, "void b();");
                let res = observed(fe, main, at, None);
                assert_eq!(
                    res,
                    Err(R::UnknownText),
                    "{compat} case {i}: fleet {:?}",
                    fleet(fe, main, at)
                );
            });
        }
        run("wp5412-macro-name", compat, &[], NAMED, &[], false, |fe| {
            let main = fe.main_file.unwrap();
            let w = witness(&observed(fe, main, before(NAMED, "void b();"), None), compat);
            assert_eq!(w.openings, [opening(NAMED, "namespace NAME", Some("llvm"), false)]);
        });
    }
}

/// A unit with a preprocessing error anywhere (here after the cut) has no
/// A8 answer and no liveness answer.
#[test]
fn preprocessing_error_fails_closed() {
    const SRC: &str = "namespace n {\nvoid a();\nvoid b();\n}\n#error boom\n";
    for compat in COMPATS {
        run("wp5412-pp-error", compat, &[], SRC, &[], true, |fe| {
            let pp = fe.pp.record().unwrap();
            assert!(pp.has_preprocessing_error(), "{compat}");
            let main = fe.main_file.unwrap();
            let at = before(SRC, "void b();");
            assert_eq!(observed(fe, main, at, None), Err(R::UnknownText), "{compat}");
            assert_eq!(
                position_liveness(fe.ast, fe.sm, pp, main, off32(at)),
                Err(R::UnknownText),
                "{compat}"
            );
        });
    }
}

/// A run without a preprocessing record has no A8 answer, no liveness and
/// no hazard report.
#[test]
fn missing_record_fails_closed() {
    let dir = scratch::scratch("wp5412-no-record");
    std::fs::write(dir.join("check.cpp"), "namespace n {\nvoid a();\n}\n").unwrap();
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some((*dir).clone());
    opts.decl_extents = true;
    let argv = ["-std=c++20", "-fsyntax-only", "check.cpp"].map(str::to_owned);
    let result = run_front_end("kiln++", &argv, opts, |fe| {
        super::wp6968::front(fe);
        let main = fe.main_file.unwrap();
        (
            fe.placement_admissible_with_options(main, 14, &a8()),
            fe.position_liveness(main, 14),
            fe.placement_hazards(main, 14, &a8()).verdict,
        )
    })
    .unwrap();
    let (verdict, liveness, report) = result.value.unwrap();
    assert_eq!(verdict, Err(R::NoRecord));
    assert_eq!(liveness, Err(R::NoRecord));
    assert_eq!(report, Err(R::NoRecord));
}

/// One unit's answer for a cut: liveness and the A8 verdict.
struct Answer {
    liveness: Option<Result<PositionLiveness, R>>,
    verdict: Result<PlacementEvidence, R>,
}

/// The caller's agreement rule (C2 to C4) over `answers`: every unit
/// answered, every unit with the position live admits, and all witnesses
/// are equal. A unit that never loaded the file (`liveness: None`) reads
/// no instance.
fn agreement(answers: &[Answer]) -> Result<Option<ScopeWitness>, &'static str> {
    let mut agreed: Option<ScopeWitness> = None;
    for a in answers {
        let Some(liveness) = &a.liveness else { continue };
        let liveness = liveness.as_ref().map_err(|_| "a unit has no answer")?;
        if liveness.live_instances().next().is_none() {
            continue;
        }
        let ev = a.verdict.as_ref().map_err(|_| "a live unit refuses")?;
        let w = &ev.observed.as_ref().ok_or("no observation")?.witness;
        match &agreed {
            None => agreed = Some(w.clone()),
            Some(prev) if prev == w => {}
            Some(_) => return Err("witnesses differ"),
        }
    }
    Ok(agreed)
}

fn answer(
    name: &str,
    compat: &str,
    args: &[&str],
    unit: &str,
    files: &[(&str, &str)],
    header: &str,
    marker: &str,
) -> Answer {
    let errors_ok = unit.contains("#error");
    run(name, compat, args, unit, files, errors_ok, |fe| {
        let text = files.iter().find(|(n, _)| *n == header).unwrap().1;
        let at = before(text, marker);
        let Some(file) = file_of(fe, header) else {
            return Answer { liveness: None, verdict: Err(R::NotInUnit) };
        };
        let pp = fe.pp.record().unwrap();
        Answer {
            liveness: Some(position_liveness(fe.ast, fe.sm, pp, file, off32(at))),
            verdict: if errors_ok {
                fe.placement_admissible_with_options(file, off32(at), &a8())
            } else {
                observed(fe, file, at, None)
            },
        }
    })
}

/// `namespace a {` and `namespace b {` in two arms of one chain: both units
/// admit, but the witnesses differ, so the cut is refused for the pair.
#[test]
fn two_arms_with_different_openings_give_different_witnesses() {
    const H: &str = "#ifdef USE_B
namespace b {
#else
namespace a {
#endif
void f();
void g();
}
";
    let files = [("h.h", H)];
    for compat in COMPATS {
        let unit = "#include \"h.h\"\n";
        let ua = answer("wp5412-arm-a", compat, &[], unit, &files, "h.h", "void g();");
        let ub = answer("wp5412-arm-b", compat, &["-DUSE_B"], unit, &files, "h.h", "void g();");
        let wa = witness(&ua.verdict, compat);
        let wb = witness(&ub.verdict, compat);
        assert_eq!(names(&wa), [Some("a")]);
        assert_eq!(names(&wb), [Some("b")]);
        assert_ne!(wa.openings[0].head, wb.openings[0].head);
        assert_eq!(agreement(&[ua, ub]), Err("witnesses differ"), "{compat}");
    }
}

/// `-Dllvm=other` in one unit: same bytes and offsets, different names.
/// Identical units with different main files agree; a unit that never
/// reads the header takes no part; a unit with a preprocessing error blocks.
#[test]
fn agreement_over_units_compares_names_and_needs_every_answer() {
    const H: &str = "namespace llvm {\nvoid f();\nvoid g();\n}\n";
    let files = [("h.h", H)];
    for compat in COMPATS {
        let one =
            || answer("wp5412-ag-1", compat, &[], "#include \"h.h\"\n", &files, "h.h", "void g();");
        let two = || {
            answer(
                "wp5412-ag-2",
                compat,
                &[],
                "int pre;\n#include \"h.h\"\n",
                &files,
                "h.h",
                "void g();",
            )
        };
        let none = || answer("wp5412-ag-none", compat, &[], "int z;\n", &files, "h.h", "void g();");
        let renamed = answer(
            "wp5412-ag-renamed",
            compat,
            &["-Dllvm=other"],
            "#include \"h.h\"\n",
            &files,
            "h.h",
            "void g();",
        );
        let w = witness(&renamed.verdict, compat);
        assert_eq!(names(&w), [Some("other")]);
        let agreed = agreement(&[one(), two(), none()]).unwrap().unwrap();
        assert_eq!(names(&agreed), [Some("llvm")]);
        assert_eq!(agreed.openings[0].head, w.openings[0].head);
        assert_eq!(agreement(&[one(), renamed]), Err("witnesses differ"), "{compat}");
        let broken = answer(
            "wp5412-ag-broken",
            compat,
            &[],
            "#include \"h.h\"\n#error boom\n",
            &files,
            "h.h",
            "void g();",
        );
        assert_eq!(agreement(&[one(), broken]), Err("a unit has no answer"), "{compat}");
    }
}

/// Header bytes that differ between the units give different content
/// identities, even at equal offsets.
#[test]
fn different_header_bytes_give_different_witnesses() {
    const H1: &str = "namespace llvm {\nvoid f();\nvoid g();\n}\n";
    const H2: &str = "namespace llvm {\nvoid f();\nvoid g();\n}\n// v2\n";
    for compat in COMPATS {
        let unit = "#include \"h.h\"\n";
        let u1 = answer("wp5412-bytes-1", compat, &[], unit, &[("h.h", H1)], "h.h", "void g();");
        let u2 = answer("wp5412-bytes-2", compat, &[], unit, &[("h.h", H2)], "h.h", "void g();");
        let (w1, w2) = (witness(&u1.verdict, compat), witness(&u2.verdict, compat));
        assert_eq!(w1.openings, w2.openings);
        assert_eq!(w1.offset, w2.offset);
        assert_ne!(w1.content, w2.content);
        assert_eq!(agreement(&[u1, u2]), Err("witnesses differ"), "{compat}");
    }
}

/// The instance key's anchor is the shortest prefix ending in a file with
/// one entered instance: a header entered twice through a header that is
/// itself entered twice is anchored at the main file, and the two keys
/// differ.
#[test]
fn anchors_skip_files_with_several_instances() {
    const MID: &str = "#include \"leaf.h\"\n";
    const LEAF: &str = "void leaf();\n";
    const MAIN: &str = "#include \"mid.h\"\n#include \"mid.h\"\n";
    for compat in COMPATS {
        run("wp5412-anchor", compat, &[], MAIN, &[("mid.h", MID), ("leaf.h", LEAF)], false, |fe| {
            let leaf = file_of(fe, "leaf.h").unwrap();
            let pp = fe.pp.record().unwrap();
            let l = position_liveness(fe.ast, fe.sm, pp, leaf, 0).unwrap();
            let keys: Vec<&InstanceKey> = l.instances.iter().map(|i| &i.instance).collect();
            assert_eq!(keys.len(), 2, "{l:?}");
            for key in &keys {
                assert_eq!(key.path.len(), 2, "{key:?}");
                assert!(key.path[0].file.ends_with("mid.h"), "{key:?}");
                assert!(key.path[1].file.ends_with("unit.cpp"), "{key:?}");
                assert_eq!(key.anchor, 2, "{key:?}");
            }
            assert_eq!(keys[0].path[0], keys[1].path[0]);
            assert_ne!(keys[0].anchored(), keys[1].anchored());
        });
    }
}
