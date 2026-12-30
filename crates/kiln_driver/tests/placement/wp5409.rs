//! WP-5409: step 7 at a cut after an X-macro table expanded inside an
//! enumerator list (reduced from real code). The table supplies
//! `#ifndef N` / `#define N(...)` defaults, so every table name is open, and
//! the includer defines the leaf macro with a paste (`Name##Val,`). These
//! tests pin the current A5/A7 boundary (spec/ast.md, Rule P and A7):
//! a direct call of the pasting macro closes under A7, a call forwarded
//! through another macro's parameter closes per call since WP-5434 (the
//! receipt names the forwarded identifier too), and a plain leaf needs no A7.
//! The negative twins keep A7 closed for a product that is a scope keyword,
//! a product with a definition in another configuration and an operand with
//! a definition in another configuration.
//!
//! The `row*` tests give a reduced repro of each arm that a closed-build
//! caller could not close over observed configurations, and pin the A6
//! receipt that names it (see the WP-5409 note in `docs/design`).

use kiln_driver::{AssumedPasteProducts, PasteSiteKind, PasteUnclosed, paste_closure};

use super::{
    AssumedExternalMacros, AssumedObservedArms, BTreeSet, PlacementAssumptions,
    PlacementHazardReport, PlacementHazardRule, PlacementOptions, PpRecordScope, Unit,
    WaivedArmTarget, before, placement_hazards, scratch,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// The table entry reaches the paste through `HANDLE_GLOBAL`'s parameter.
pub(super) const TABLE_FORWARDED: &str = "#ifndef HANDLE_GLOBAL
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
pub(super) const TABLE_DIRECT: &str = "#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_VALUE(Function)
#undef HANDLE_VALUE
";

pub(super) const UNIT: &str = "#include \"value.h\"
namespace llvm {
class A;
struct AAMDNodes;
}
";

pub(super) fn enum_header(prefix: &str, leaf: &str) -> String {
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
    with_unit(name, compat, UNIT, files, inspect);
}

fn with_unit(
    name: &str,
    compat: &str,
    unit: &str,
    files: &[(&str, &str)],
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let dir = scratch::scratch(name);
    for (path, text) in files {
        std::fs::write(dir.join(path), text).unwrap();
    }
    std::fs::write(dir.join("unit.cpp"), unit).unwrap();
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
        super::wp6968::front(fe);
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

/// The forwarded table refuses without A7. Under A7 the call of the
/// forwarder closes per call (WP-5434): the receipt names the forwarded
/// identifier with the product, and a replay that lacks either refuses.
/// The body site in `HANDLE_GLOBAL` itself still forwards a parameter.
#[test]
fn forwarded_paste_table_is_admitted_under_a5_a6_a7() {
    let header = enum_header("", "Name##Val,");
    for compat in COMPATS {
        with_files(
            "wp5409-forwarded",
            compat,
            &[("value.h", &header), ("table.def", TABLE_FORWARDED)],
            |u| {
                for (label, opts) in [("off", off()), ("a56", a56())] {
                    let ctx = format!("{compat} {label}");
                    let report = hazards_at_cut(&u, &opts);
                    let (rule, opener) = first_blocking(&report, &ctx);
                    assert_eq!(rule, PlacementHazardRule::R2UnstableMacro, "{ctx}");
                    assert!(opener.ends_with("table.def"), "{ctx}: opener {opener}");
                }
                let receipt = ["Function", "FunctionVal"];
                let report = hazards_at_cut(&u, &a567());
                let ev = report.verdict.as_ref().unwrap_or_else(|r| panic!("{compat} a567: {r:?}"));
                assert_eq!(
                    ev.assumptions,
                    PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                        .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
                    "{compat}"
                );
                assert_eq!(
                    ev.assumed_paste_products,
                    AssumedPasteProducts::Known(receipt.iter().map(|&n| n.to_owned()).collect()),
                    "{compat}"
                );
                let replay = hazards_at_cut(&u, &a56().with_a7_allowlist(receipt));
                assert_eq!(replay.verdict, report.verdict, "{compat} replay");
                for kept in receipt {
                    let partial = hazards_at_cut(&u, &a56().with_a7_allowlist([kept]));
                    first_blocking(&partial, &format!("{compat} only {kept}"));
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
/// with A7, and the receipt names the product. The includer brackets the
/// table (`#define HANDLE_VALUE` right before the `#include`, `#undef` at its
/// end), so `HANDLE_VALUE` closes without an A5 name (WP-5430).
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
                assert!(!ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None, "{compat}");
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

// Per-row repros for the nine refused arms (reduced from real code). Each
// pins the A6 receipt that names the arm, so a change to how the arm is
// charged shows up here. The report lists which command takes each arm.

/// `NOINL` picks its definition by the open feature-test operand `noinline`.
/// `late.h`, entered after every cut, tests `__has_attribute` with `#ifdef`.
pub(super) const COMP_H: &str = "#ifndef COMP_H
#define COMP_H
#ifndef __has_attribute
# define __has_attribute(x) 0
#endif
#if __has_attribute(noinline)
#define NOINL __attribute__((noinline))
#elif defined(_MSC_VER)
#define NOINL __declspec(noinline)
#else
#define NOINL
#endif
#endif
";

pub(super) const LATE_H: &str = "#ifndef LATE_H
#define LATE_H
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#else
#define HAVE_ATTR(x) 0
#endif
#if HAVE_ATTR(noinline)
#define LATE_NOINL __attribute__((noinline))
#endif
#endif
";

/// Row 1's shape: a compound guard that is not an include guard, on the
/// includer path of a credited definition, like the resource `<inttypes.h>`.
pub(super) const COMPOUND_H: &str = "#if !defined(CT_A) || !defined(CT_B)
#define CT_A
#include \"comp.h\"
#endif
";

/// Row 9's shape: the C/C++ linkage selector of glibc `<sys/cdefs.h>`.
pub(super) const CDEFS_H: &str = "#ifdef __cplusplus
# define CD_BEGIN extern \"C\" {
# define CD_END }
#else
# define CD_BEGIN
# define CD_END
#endif
";

/// Row 7's shape: a selector-driven table entered once inside an enum.
pub(super) const TABLE_INC: &str = "#ifdef GET_NAMES
#undef GET_NAMES
#ifndef ENTRY
#define ENTRY(N)
#endif
ENTRY(Alpha)
#undef ENTRY
#endif

#ifdef GET_ENUM
#undef GET_ENUM
Alpha = 1,
#endif
";

pub(super) const ATTRS_H: &str = "#ifndef ATTRS_H
#define ATTRS_H
namespace llvm {
struct Attribute {
  enum AttrKind {
#define GET_ENUM
#include \"tbl.inc\"
  };
};
}
#endif
";

fn a6() -> PlacementOptions {
    off().with_a6_observed_configurations(true)
}

fn hazards_before(
    u: &Unit<'_>,
    unit: &str,
    marker: &str,
    opts: &PlacementOptions,
) -> PlacementHazardReport {
    let at = u32::try_from(before(unit, marker)).unwrap();
    placement_hazards(u.ast, u.sm, u.pp, u.main, at, opts)
}

fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `(file, text)` for each target, with the arm's directive text, the
/// skipped include's text or `#define NAME` for a skipped definition.
fn targets(arms: &AssumedObservedArms) -> BTreeSet<(String, String)> {
    let AssumedObservedArms::Known(set) = arms else {
        return BTreeSet::new();
    };
    set.iter()
        .map(|t| match t {
            WaivedArmTarget::ConditionalArm { file, condition_text, .. } => {
                (base(file).to_owned(), condition_text.clone())
            }
            WaivedArmTarget::SkippedInclude { file, include_text, .. } => {
                (base(file).to_owned(), include_text.clone())
            }
            WaivedArmTarget::SkippedDefinition { file, macro_name, .. } => {
                (base(file).to_owned(), format!("#define {macro_name}"))
            }
        })
        .collect()
}

fn pair(file: &str, text: &str) -> (String, String) {
    (file.to_owned(), text.to_owned())
}

/// The resource `<stdarg.h>` path and the 1-based lines of its skipped
/// includes in `arms`. Two of its includes have the same text (lines 28 and
/// 47), so these entries are keyed by line, not by text.
fn stdarg_lines(arms: &AssumedObservedArms) -> (Option<String>, BTreeSet<usize>) {
    let AssumedObservedArms::Known(set) = arms else {
        return (None, BTreeSet::new());
    };
    let mut path = None;
    let mut lines = BTreeSet::new();
    for t in set {
        if let WaivedArmTarget::SkippedInclude { file, byte_range, .. } = t
            && base(file) == "stdarg.h"
        {
            let text = std::fs::read_to_string(file).unwrap();
            let start = usize::try_from(byte_range.0).unwrap();
            lines.insert(text[..start].matches('\n').count() + 1);
            path = Some(file.clone());
        }
    }
    (path, lines)
}

/// Lines of the resource `<stdarg.h>` includes, found by text.
struct StdargLines {
    /// The `__MVS__` arm's `__stdarg_header_macro.h` include (line 28).
    mvs: usize,
    /// The include of the `__need___va_list` arm (line 51), which glibc takes.
    need_va_list: usize,
    /// Rows 2 to 6: lines 47, 56, 61, 66 and 71, taken by a plain include.
    plain: [usize; 5],
}

impl StdargLines {
    fn read(path: &str) -> Self {
        let text = std::fs::read_to_string(path).unwrap();
        let macro_inc = "#include <__stdarg_header_macro.h>";
        Self {
            mvs: line_of(&text, macro_inc, 0),
            need_va_list: line_of(&text, "#include <__stdarg___gnuc_va_list.h>", 0),
            plain: [
                line_of(&text, macro_inc, 1),
                line_of(&text, "#include <__stdarg_va_list.h>", 0),
                line_of(&text, "#include <__stdarg_va_arg.h>", 0),
                line_of(&text, "#include <__stdarg___va_copy.h>", 0),
                line_of(&text, "#include <__stdarg_va_copy.h>", 0),
            ],
        }
    }
}

/// `<stdarg.h>` lines in the receipts of the A5 hazards that A6 waives.
fn a6_receipt_lines(report: &PlacementHazardReport) -> BTreeSet<usize> {
    report
        .hazards
        .iter()
        .filter(|h| {
            h.rule == PlacementHazardRule::A5ExternalMacro
                && h.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
        })
        .flat_map(|h| stdarg_lines(&h.a6_receipt).1)
        .collect()
}

/// The 1-based line of the `nth` (0-based) line of `text` equal to `line`.
fn line_of(text: &str, line: &str, nth: usize) -> usize {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.trim() == line)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {nth}th {line:?}"))
        .0
        + 1
}

/// The receipt of every hazard with `rule` that A6 waives, merged.
fn a6_receipts(
    report: &PlacementHazardReport,
    rule: PlacementHazardRule,
) -> BTreeSet<(String, String)> {
    report
        .hazards
        .iter()
        .filter(|h| {
            h.rule == rule && h.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
        })
        .flat_map(|h| targets(&h.a6_receipt))
        .collect()
}

fn admitted_with_a6(report: &PlacementHazardReport, ctx: &str) -> BTreeSet<(String, String)> {
    let ev = report.verdict.as_ref().unwrap_or_else(|r| panic!("{ctx}: refused {r:?}"));
    assert!(
        ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
        "{ctx}: A6 not relied on: {ev:?}"
    );
    targets(&ev.assumed_observed_arms)
}

/// Row 1 (resource `<inttypes.h>` implicit `#else`). The compound guard is
/// not an include guard, so crediting `NOINL` charges its implicit `#else`.
/// A command that enters the header a second time after `at`, with both
/// macros defined, takes that arm; in one unit kiln then does not cite it.
/// Across commands the receipt alone cannot tell the two instances apart.
#[test]
fn row1_compound_guard_implicit_else_is_charged_for_one_instance() {
    const ONE: &str = "#include \"ct.h\"
namespace n {
NOINL void f();
int x;
}
#include \"late.h\"
";
    const TWICE: &str = "#include \"ct.h\"
namespace n {
NOINL void f();
int x;
}
#define CT_B
#include \"ct.h\"
#include \"late.h\"
";
    let files = [("comp.h", COMP_H), ("late.h", LATE_H), ("ct.h", COMPOUND_H)];
    let arm = pair("ct.h", "implicit #else");
    for compat in COMPATS {
        with_unit("wp5409-row1-one", compat, ONE, &files, |u| {
            let ctx = format!("row1 one {compat}");
            let r = hazards_before(&u, ONE, "int x;", &a56());
            let cited = admitted_with_a6(&r, &ctx);
            assert!(cited.contains(&arm), "{ctx}: {cited:?}");
            let charged = a6_receipts(&r, PlacementHazardRule::A5ExternalMacro);
            assert!(charged.contains(&arm), "{ctx}: {charged:?}");
            for (file, text) in [("comp.h", "#elif defined(_MSC_VER)"), ("comp.h", "#else")] {
                assert!(charged.contains(&pair(file, text)), "{ctx}: {charged:?}");
            }
        });
        with_unit("wp5409-row1-twice", compat, TWICE, &files, |u| {
            let ctx = format!("row1 twice {compat}");
            let r = hazards_before(&u, TWICE, "int x;", &a56());
            let ev = r.verdict.as_ref().unwrap_or_else(|e| panic!("{ctx}: refused {e:?}"));
            // The whole definition-credit proof is dropped, not just the arm:
            // A5 alone waives the hazard and its name set is unknown.
            assert!(
                !ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{ctx}: {ev:?}"
            );
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                "{ctx}: {ev:?}"
            );
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown, "{ctx}");
            assert!(
                matches!(&ev.assumed_observed_arms, AssumedObservedArms::None)
                    || matches!(&ev.assumed_observed_arms, AssumedObservedArms::Known(s) if s.is_empty()),
                "{ctx}: {ev:?}"
            );
            let a5: Vec<_> = r
                .hazards
                .iter()
                .filter(|h| h.rule == PlacementHazardRule::A5ExternalMacro)
                .collect();
            assert!(!a5.is_empty(), "{ctx}: no A5 hazard");
            for h in a5 {
                assert_eq!(h.waived_by, PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL, "{ctx}");
                assert!(!targets(&h.a6_receipt).contains(&arm), "{ctx}");
            }
        });
    }
}

/// Rows 2 to 6 (resource `<stdarg.h>` lines 47, 56, 61, 66 and 71). The
/// unit reaches `<stdarg.h>` only with `__need___va_list` defined, as glibc
/// does, so the line 51 arm is live and the others are skipped includes.
/// Whole-unit neutrality of the open name `noinline` cites them; a plain
/// `<stdarg.h>` after `at` takes them, and kiln then leaves them out.
#[test]
fn rows2_6_plain_stdarg_includes_are_charged_for_an_open_name() {
    const NEED: &str = "#define __need___va_list
#include <stdarg.h>
#include \"comp.h\"
namespace n {
NOINL void f();
int x;
}
#include \"late.h\"
";
    const PLAIN_LATER: &str = "#define __need___va_list
#include <stdarg.h>
#include \"comp.h\"
namespace n {
NOINL void f();
int x;
}
#include <stdarg.h>
#include \"late.h\"
";
    let files = [("comp.h", COMP_H), ("late.h", LATE_H)];
    for compat in COMPATS {
        with_unit("wp5409-rows2-6-need", compat, NEED, &files, |u| {
            let ctx = format!("rows2-6 need {compat}");
            let r = hazards_before(&u, NEED, "int x;", &a56());
            let ev = r.verdict.as_ref().unwrap_or_else(|e| panic!("{ctx}: refused {e:?}"));
            let _ = admitted_with_a6(&r, &ctx);
            let (path, cited) = stdarg_lines(&ev.assumed_observed_arms);
            let lines = StdargLines::read(&path.unwrap_or_else(|| panic!("{ctx}: no stdarg.h")));
            let charged = a6_receipt_lines(&r);
            for line in lines.plain.iter().chain(&[lines.mvs]) {
                assert!(charged.contains(line), "{ctx}: line {line} {charged:?}");
                assert!(cited.contains(line), "{ctx}: line {line} {cited:?}");
            }
            assert!(!charged.contains(&lines.need_va_list), "{ctx}: {charged:?}");
            assert!(!cited.contains(&lines.need_va_list), "{ctx}: {cited:?}");
            let h = r
                .hazards
                .iter()
                .find(|h| h.rule == PlacementHazardRule::A5ExternalMacro)
                .unwrap_or_else(|| panic!("{ctx}: no A5 hazard"));
            assert_eq!(
                h.waived_by,
                PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                    .union(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{ctx}"
            );
        });
        with_unit("wp5409-rows2-6-later", compat, PLAIN_LATER, &files, |u| {
            let ctx = format!("rows2-6 plain later {compat}");
            let r = hazards_before(&u, PLAIN_LATER, "int x;", &a56());
            let ev = r.verdict.as_ref().unwrap_or_else(|e| panic!("{ctx}: refused {e:?}"));
            let _ = admitted_with_a6(&r, &ctx);
            let (path, cited) = stdarg_lines(&ev.assumed_observed_arms);
            let lines = StdargLines::read(&path.unwrap_or_else(|| panic!("{ctx}: no stdarg.h")));
            let charged = a6_receipt_lines(&r);
            assert!(charged.contains(&lines.mvs), "{ctx}: {charged:?}");
            assert!(cited.contains(&lines.mvs), "{ctx}: {cited:?}");
            for line in &lines.plain {
                assert!(!charged.contains(line), "{ctx}: line {line} {charged:?}");
                assert!(!cited.contains(line), "{ctx}: line {line} {cited:?}");
            }
        });
    }
}

/// Row 7 (`Attributes.inc` `#ifdef GET_ATTR_NAMES`). Entered only inside
/// the enum, A6 alone waives the table's hazard and cites the selector arm.
/// A unit that enters the table again after `at` with the selector defined
/// takes that arm, and the same hazard is an A6 live conflict.
#[test]
fn row7_table_selector_taken_in_a_later_instance_is_a_live_conflict() {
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
    for compat in COMPATS {
        with_unit("wp5409-row7-ask", compat, ASK, &files, |u| {
            let ctx = format!("row7 ask {compat}");
            let r = hazards_before(&u, ASK, "struct B;", &a6());
            let cited = admitted_with_a6(&r, &ctx);
            assert!(cited.contains(&pair("tbl.inc", "#ifdef GET_NAMES")), "{ctx}: {cited:?}");
        });
        with_unit("wp5409-row7-live", compat, LIVE, &files, |u| {
            let ctx = format!("row7 live {compat}");
            let r = hazards_before(&u, LIVE, "struct B;", &a6());
            let (rule, opener) = first_blocking(&r, &ctx);
            assert_eq!(rule, PlacementHazardRule::A6LiveConflict, "{ctx}");
            assert_eq!(base(&opener), "tbl.inc", "{ctx}");
        });
    }
}

/// Row 9 (glibc `<sys/cdefs.h>` line 142, the `#else` of `#ifdef
/// __cplusplus`). A C++ unit cites the `#else` and its skipped definitions;
/// a C command takes that arm but never has a namespace cut live.
#[test]
fn row9_cplusplus_else_is_charged_in_cpp() {
    const UNIT9: &str = "#include \"cd.h\"
#include \"comp.h\"
CD_BEGIN
NOINL void g(void);
CD_END
namespace n {
int x;
}
#include \"late.h\"
";
    let files = [("comp.h", COMP_H), ("late.h", LATE_H), ("cd.h", CDEFS_H)];
    for compat in COMPATS {
        with_unit("wp5409-row9", compat, UNIT9, &files, |u| {
            let ctx = format!("row9 {compat}");
            let r = hazards_before(&u, UNIT9, "int x;", &a56());
            let cited = admitted_with_a6(&r, &ctx);
            let charged = a6_receipts(&r, PlacementHazardRule::R1InactiveBranch);
            for (file, text) in [("cd.h", "#else"), ("cd.h", "#define CD_BEGIN")] {
                assert!(charged.contains(&pair(file, text)), "{ctx}: {charged:?}");
                assert!(cited.contains(&pair(file, text)), "{ctx}: {cited:?}");
            }
        });
    }
}
