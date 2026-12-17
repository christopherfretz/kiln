//! WP-5409: step 7 at a cut after an X-macro table expanded inside an
//! enumerator list (reduced from real code). The table supplies
//! `#ifndef N` / `#define N(...)` defaults, so every table name is open, and
//! the includer defines the leaf macro with a paste (`Name##Val,`). These
//! tests pin the current A5/A7 boundary (spec/ast.md, Rule P and A7):
//! a direct call of the pasting macro closes under A7, a call forwarded
//! through another macro's parameter does not, and a plain leaf needs no A7.
//! The negative twins keep A7 closed for a product that is a scope keyword,
//! a product with a definition in another configuration and an operand with
//! a definition in another configuration.

use kiln_driver::{AssumedPasteProducts, PasteSiteKind, PasteUnclosed, paste_closure};

use super::{
    BTreeSet, PlacementAssumptions, PlacementHazardReport, PlacementHazardRule, PlacementOptions,
    PpRecordScope, Unit, before, placement_hazards, scratch,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// The table entry reaches the paste through `HANDLE_GLOBAL`'s parameter.
const TABLE_FORWARDED: &str = "#ifndef HANDLE_GLOBAL
#define HANDLE_GLOBAL(N) HANDLE_VALUE(N)
#endif
#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_GLOBAL(Function)
#undef HANDLE_GLOBAL
#undef HANDLE_VALUE
";

/// The table entry calls the pasting macro directly.
const TABLE_DIRECT: &str = "#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_VALUE(Function)
#undef HANDLE_VALUE
";

const UNIT: &str = "#include \"value.h\"
namespace llvm {
class A;
struct AAMDNodes;
}
";

fn enum_header(prefix: &str, leaf: &str) -> String {
    format!(
        "#ifndef VALUE_H
#define VALUE_H
{prefix}namespace llvm {{
class Value {{
  enum ValueTy {{
#define HANDLE_VALUE(Name) {leaf}
#include \"table.def\"
  }};
}};
}}
#endif
"
    )
}

fn off() -> PlacementOptions {
    PlacementOptions::off()
}

fn a56() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn a567() -> PlacementOptions {
    a56().with_a7_discover_all()
}

fn with_files(
    name: &str,
    compat: &str,
    files: &[(&str, &str)],
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let dir = scratch::scratch(name);
    for (path, text) in files {
        std::fs::write(dir.join(path), text).unwrap();
    }
    std::fs::write(dir.join("unit.cpp"), UNIT).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.clone());
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.pp_record_resolve_skipped = true;
    opts.decl_extents = true;
    let argv: Vec<String> = vec![
        "-std=c++17".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
        "unit.cpp".into(),
    ];
    let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{name} {compat}: errors");
    assert_eq!(res.driver_errors, 0, "{name} {compat}: driver errors");
    assert!(res.value.is_some(), "{name} {compat}: callback did not run");
}

fn hazards_at_cut(u: &Unit<'_>, opts: &PlacementOptions) -> PlacementHazardReport {
    let at = u32::try_from(before(UNIT, "struct AAMDNodes;")).unwrap();
    placement_hazards(u.ast, u.sm, u.pp, u.main, at, opts)
}

fn first_blocking(report: &PlacementHazardReport, ctx: &str) -> (PlacementHazardRule, String) {
    assert!(report.verdict.is_err(), "{ctx}: expected a refusal, got {:?}", report.verdict);
    let h = report.blocking_hazards().next().unwrap_or_else(|| panic!("{ctx}: no blocking hazard"));
    let opener = h.chain_opener.as_ref().map_or_else(String::new, |s| s.file.clone());
    (h.rule, opener)
}

fn forwarded_outcomes(u: &Unit<'_>) -> Vec<(PasteSiteKind, Result<(), PasteUnclosed>)> {
    paste_closure(u.ast, u.sm, u.pp, "HANDLE_VALUE")
        .sites
        .into_iter()
        .map(|s| (s.kind, s.outcome.map(|_| ())))
        .collect()
}

/// The forwarded table refuses under every policy. A7 does not close a
/// paste site whose argument is a parameter of an enclosing definition, so
/// the open `HANDLE_GLOBAL` stays hot and the mention raises R2.
#[test]
fn forwarded_paste_table_stays_refused_under_a5_a6_a7() {
    let header = enum_header("", "Name##Val,");
    for compat in COMPATS {
        with_files(
            "wp5409-forwarded",
            compat,
            &[("value.h", &header), ("table.def", TABLE_FORWARDED)],
            |u| {
                for (label, opts) in [("off", off()), ("a56", a56()), ("a567", a567())] {
                    let ctx = format!("{compat} {label}");
                    let report = hazards_at_cut(&u, &opts);
                    let (rule, opener) = first_blocking(&report, &ctx);
                    assert_eq!(rule, PlacementHazardRule::R2UnstableMacro, "{ctx}");
                    assert!(opener.ends_with("table.def"), "{ctx}: opener {opener}");
                }
                let outcomes = forwarded_outcomes(&u);
                assert!(
                    outcomes.contains(&(
                        PasteSiteKind::Body { of: "HANDLE_GLOBAL".to_owned() },
                        Err(PasteUnclosed::ArgumentForwarded)
                    )),
                    "{compat}: {outcomes:?}"
                );
            },
        );
    }
}

/// Calling the pasting macro directly closes under A7: the cut is admitted
/// with A5 and A7, and the receipt names the product.
#[test]
fn direct_paste_table_is_admitted_under_a5_a7() {
    let header = enum_header("", "Name##Val,");
    for compat in COMPATS {
        with_files(
            "wp5409-direct",
            compat,
            &[("value.h", &header), ("table.def", TABLE_DIRECT)],
            |u| {
                for (label, opts) in [("off", off()), ("a56", a56())] {
                    let ctx = format!("{compat} {label}");
                    let report = hazards_at_cut(&u, &opts);
                    let (_, opener) = first_blocking(&report, &ctx);
                    assert!(opener.ends_with("table.def"), "{ctx}: opener {opener}");
                }
                let report = hazards_at_cut(&u, &a567());
                let ev = report.verdict.as_ref().unwrap_or_else(|r| panic!("{compat} a567: {r:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert!(ev.assumptions.contains(PlacementAssumptions::A7_PASTE_PRODUCTS));
                assert_eq!(
                    ev.assumed_paste_products,
                    AssumedPasteProducts::Known(BTreeSet::from(["FunctionVal".to_owned()])),
                    "{compat}"
                );
            },
        );
    }
}

/// With a plain leaf (`Name,`) the forwarded table is admitted under A5
/// alone: the paste is the only obstruction in the forwarded case.
#[test]
fn forwarded_plain_table_is_admitted_under_a5() {
    let header = enum_header("", "Name,");
    for compat in COMPATS {
        with_files(
            "wp5409-plain",
            compat,
            &[("value.h", &header), ("table.def", TABLE_FORWARDED)],
            |u| {
                let report = hazards_at_cut(&u, &off());
                let (rule, _) = first_blocking(&report, &format!("{compat} off"));
                assert_eq!(rule, PlacementHazardRule::A5ExternalMacro, "{compat}");
                let report = hazards_at_cut(&u, &a56());
                let ev = report.verdict.as_ref().unwrap_or_else(|r| panic!("{compat} a56: {r:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            },
        );
    }
}

/// Scratch name, header text, table text and the expected A7 obstruction.
type TwinCase<'a> = (&'a str, &'a str, &'a str, fn(&PasteUnclosed) -> bool);

/// Negative twins of the direct table: A7 must stay closed when the product
/// is a scope keyword, or when the product or the pasted operand has a
/// definition in another configuration.
#[test]
fn direct_paste_twins_stay_refused_under_a7() {
    // `name##space` forms `namespace`; the table runs at namespace scope.
    let scope_header = "#ifndef VALUE_H
#define VALUE_H
namespace llvm {
#define HANDLE_VALUE(Name) Name##space Name##_ns {}
#include \"table.def\"
}
#endif
";
    let scope_table = "#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_VALUE(name)
#undef HANDLE_VALUE
";
    let product_header =
        enum_header("#ifdef ALT\n#define FunctionVal } namespace other {\n#endif\n", "Name##Val,");
    let operand_header = enum_header("#ifdef ALT\n#define Function x\n#endif\n", "Name##Val,");
    let cases: [TwinCase<'_>; 3] = [
        ("wp5409-twin-scope", scope_header, scope_table, |e| {
            *e == PasteUnclosed::ProductScopeToken
        }),
        ("wp5409-twin-product", &product_header, TABLE_DIRECT, |e| {
            matches!(e, PasteUnclosed::ProductHasEntry(_))
        }),
        ("wp5409-twin-operand", &operand_header, TABLE_DIRECT, |e| {
            *e == PasteUnclosed::ArgumentIsMacro
        }),
    ];
    for compat in COMPATS {
        for (name, header, table, expected) in &cases {
            with_files(name, compat, &[("value.h", header), ("table.def", table)], |u| {
                let ctx = format!("{compat} {name}");
                let report = hazards_at_cut(&u, &a567());
                assert!(report.verdict.is_err(), "{ctx}: {:?}", report.verdict);
                let outcomes: Vec<_> = paste_closure(u.ast, u.sm, u.pp, "HANDLE_VALUE")
                    .sites
                    .into_iter()
                    .filter(|s| s.kind == PasteSiteKind::Text && s.live)
                    .map(|s| s.outcome)
                    .collect();
                assert_eq!(outcomes.len(), 1, "{ctx}: {outcomes:?}");
                assert!(outcomes[0].as_ref().err().is_some_and(expected), "{ctx}: {outcomes:?}");
            });
        }
    }
}
