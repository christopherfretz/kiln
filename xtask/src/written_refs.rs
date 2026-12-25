//! `cargo xtask written-refs census` — measures substitution-key completeness
//! accounts across conformance tests, libstdc++ (`<bits/stdc++.h>`), and libc++
//! umbrella headers (spec/ast.md §18.14, WP-4245 §7.2).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::util::process;
use crate::util::{Profile, build_kiln_with, isolate_caches, repo_root, target_dir};

const USAGE: &str = "\
usage: cargo xtask written-refs <census|llvm-support-cost|discard-check> [options] [<input>...]

Subcommand `census`:
  Compiles inputs with `-fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-ref-census`
  and aggregates per-key completeness accounts by kind, role, and reason (WP-4245 §7.2).

  --std <c++20|c++23>    C++ standard (default: c++20 for explicit inputs; both
                         c++20 and c++23 for libstdcxx/libcxx; c++17 for llvm-support)
  --suite <name>         conformance | libstdcxx | libcxx | all | llvm-support
                         (default: all when no explicit <input> is passed;
                         llvm-support is opt-in, requires KILN_LLVM19_SRC and
                         KILN_LLVM19_BUILD, skips unless KILN_REQUIRE_LLVM19_TREE=1)
  --compiler <path>      kiln++ binary (default: builds kiln_driver)
  --profile <p>          debug (default), harness or release
  --verify               enable KILN_VERIFY_WRITTEN_REFS=1 during census runs
                         (checks invariants; census output is identical to plain runs)
  --update               write verifier-independent baselines under
                         tests/written_refs_census/
  --check                fail if any unaccounted cell or spec-misses rise above
                         tests/written_refs_census/
  --timeout <secs>       per-compile timeout in seconds (default: 180)

Subcommand `llvm-support-cost`:
  Measures wall time, user CPU, and peak RSS across the 151 LLVM lib/Support TUs
  in four modes (plain, keys, keys+census, keys+dump) at `-fclang-compat=19`.
  Requires KILN_LLVM19_SRC and KILN_LLVM19_BUILD (and GNU `/usr/bin/time`).

  --compiler <path>      kiln++ binary (default: builds kiln_driver in --profile)
  --profile <p>          release (default), harness or debug
  --trials <n>           interleaved trials per TU (default: 3)
  --timeout <secs>       per-compile timeout in seconds (default: 180)
";

/// Core libc++ umbrella headers compiled when libc++ is installed.
const LIBCXX_UMBRELLA_HEADERS: &[&str] = &[
    "algorithm",
    "array",
    "bit",
    "concepts",
    "functional",
    "iterator",
    "memory",
    "optional",
    "ranges",
    "span",
    "string",
    "string_view",
    "tuple",
    "type_traits",
    "utility",
    "variant",
    "vector",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KindStats {
    pub keys: u64,
    pub rows: u64,
    pub unkeyed: u64,
    pub complete: u64,
    /// Keys a consumer certifies (own account zero and every edge
    /// certified, spec/ast.md §18.14.11); `keys - certified` is ratcheted.
    pub certified: u64,
    pub no_account: u64,
    pub failed: u64,
    pub rejected: u64,
    pub diverged: u64,
    pub foreign: u64,
    pub expanded: u64,
    pub not_reached_empty: u64,
    pub not_reached_short_circuit: u64,
    pub not_reached_after_failure: u64,
    pub reason_silent: u64,
    pub reason_miss: u64,
    pub reason_deleg_alias: u64,
    pub reason_deleg_sat: u64,
    pub reason_deleg_default: u64,
    pub reason_deleg_nttp: u64,
    pub reason_deleg_attempt: u64,
    pub reason_deleg_base: u64,
    pub reason_deleg_var_init: u64,
    pub reason_deleg_constexpr_body: u64,
    pub reason_ttp_head: u64,
    pub reason_nttp_type: u64,
    pub reason_reach_short: u64,
    pub unacc_by_role: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpecMissGroup {
    pub misses: u64,
    pub tus: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LeafStats {
    pub unaccounted: u64,
    pub no_account: u64,
    pub tus: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DivergedStats {
    pub keys: u64,
    pub tus: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CensusReport {
    pub files: u64,
    pub spec_misses: u64,
    pub spec_misses_by_frame: BTreeMap<String, u64>,
    pub shadow_repeat_mismatches: u64,
    pub withheld_runs: u64,
    pub inert_key_commits: u64,
    pub dependent_no_account_commits: u64,
    pub failed_run_no_remark: u64,
    /// Counts of `PLACE_INCOMPLETE` keys grouped by reason label
    /// (`unplaced`, `unswept:*`, `unrecorded-selection`, `const-eval`, `deduction-guide`).
    pub place_incomplete_by_reason: BTreeMap<String, u64>,
    /// Counts of `PLACE_INCOMPLETE` keys of another kind than an attempt
    /// (`Alias`, `DefaultArg`, `Satisfaction`, `NttpType`; WP-4981), grouped
    /// by `<kind> <reason>`. Reported by the keys sweep, not ratcheted.
    pub subst_place_incomplete: BTreeMap<String, u64>,
    /// Number of written rows pushed while a declared performer was open in the same home.
    pub written_rows_under_declared_performer: u64,
    /// Extent-accounting charge counts for events (a)–(j) (spec/ast.md §18.14.11, WP-5026).
    pub extent_charges: [u64; 10],
    /// Dropped `note_extent_miss` events by holder kind (`none`, `blocked`,
    /// `repeat`; spec/ast.md §18.14.11, WP-5093).
    pub extent_drop_holders: [u64; 3],
    /// Dropped `note_extent_miss` events by declaration kind (spec/ast.md
    /// §18.14.11, WP-5093).
    pub extent_drop_decls: [u64; 13],
    /// Keys marked `diverged` after an extent conserved them as certified
    /// (spec/ast.md §18.14.11, WP-5107): a late charge the extent's bit
    /// does not see. Expected 0; printed only when not.
    pub late_charges: u64,
    /// Debug-only row-funnel naming audit misses (spec/ast.md §18.14.11,
    /// WP-5093). Expected 0; printed only when not and ratcheted at 0.
    pub naming_audit_misses: u64,
    /// Where the `Subst` chains of nested keys end: `construct`, `reason`,
    /// `cycle`, `dead` (spec/ast.md §18.14.12, WP-5087).
    pub nested_place: [u64; 4],
    /// Template-keyed operand rows: `made`, `unkeyed`, `unattributed`
    /// (spec/ast.md §18.14.12, WP-5087).
    pub operand_rows: [u64; 3],
    /// Discarded-only marks (spec/ast.md §18.14.14, WP-5127): marked
    /// `keys`, named `roots`, keys with unnamed roots (`more`) and roots
    /// dropped without a place (`unplaced`). Informational, not ratcheted.
    pub discarded_only: [u64; 4],
    pub kinds: BTreeMap<String, KindStats>,
    /// Grouped by `(template, frame)`.
    pub spec_misses_by_template: BTreeMap<(String, String), SpecMissGroup>,
    /// Unaccounted / no-account leaves grouped by `(kind, template family)`.
    pub unaccounted_leaves: BTreeMap<(String, String), LeafStats>,
    /// Diverged keys grouped by `(kind, template family)`.
    pub diverged_keys: BTreeMap<(String, String), DivergedStats>,
}

const SPEC_MISS_FRAMES: [&str; 5] =
    ["instantiation", "unknown", "keyless-frame", "committed-repeat", "discarded-no-key"];

/// File name of the per-suite upper-bound ratchet under `tests/written_refs_census/`.
pub(crate) const UNSWEPT_RATCHET_FILE: &str = "unswept-ratchet.txt";

/// The conformance `--written-ref-keys-sweep` as a suite name. It has no
/// section in [`UNSWEPT_RATCHET_FILE`] (WP-6400): its ceilings are the
/// lines of [`KEYS_SWEEP_PER_TEST_FILE`], which a shard checks in full.
const CONFORMANCE_KEYS_SWEEP_SUITE: &str = "conformance-keys-sweep";

/// `PLACE_INCOMPLETE` reason labels tracked by the ratchet (non-proving
/// `unswept:*` site kinds plus `unrecorded-selection`).
const RATCHETED_PLACE_INCOMPLETE_REASONS: [&str; 5] = [
    "unswept:type-head",
    "unswept:spec-replay",
    "unswept:hook",
    "unswept:ambient",
    "unrecorded-selection",
];

/// The [`RATCHETED_PLACE_INCOMPLETE_REASONS`] no line of
/// [`KEYS_SWEEP_PER_TEST_FILE`] lists: their count is 0 at every level, so
/// a run without ceilings checks that too (WP-6250).
const UNLISTED_UNSWEPT_REASONS: [&str; 2] = ["unswept:type-head", "unswept:ambient"];

/// Committed per-suite ceilings for `unswept:*` and `unrecorded-selection`
/// place-incomplete keys.
///
/// Format:
/// ```text
/// [suite-name]
/// unswept:spec-replay = 17
/// unrecorded-selection = 729
/// ```
/// A `[conformance-keys-sweep ...]` section is rejected: that sweep's
/// ceilings are per test ([`KeysSweepPerTest`]).
/// Rules:
/// - A count may only stay equal or fall; rising above the ceiling fails.
/// - An unlisted reason with observed count > 0 fails (implicit ceiling 0).
/// - A listed reason with ceiling 0 fails (a kind that reaches zero must be removed).
/// - Any observed `unplaced` key (> 0) always fails.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UnsweptRatchet {
    pub suites: BTreeMap<String, BTreeMap<String, u64>>,
}

impl UnsweptRatchet {
    pub(crate) fn parse_text(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        let mut cur_suite: Option<String> = None;
        for (idx, raw) in text.lines().enumerate() {
            let lineno = idx + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let name = rest.trim();
                if name.is_empty() {
                    return Err(format!("unswept ratchet line {lineno}: empty suite header"));
                }
                if name.split_whitespace().next() == Some(CONFORMANCE_KEYS_SWEEP_SUITE) {
                    return Err(format!(
                        "unswept ratchet line {lineno}: the keys sweep has no suite ceilings; \
                         remove `[{name}]` and record its tests' lines in \
                         {KEYS_SWEEP_PER_TEST_FILE}"
                    ));
                }
                cur_suite = Some(name.to_owned());
                out.suites.entry(name.to_owned()).or_default();
                continue;
            }
            let Some(suite) = &cur_suite else {
                return Err(format!("unswept ratchet line {lineno}: entry outside [suite] header"));
            };
            let Some((k, v)) = line.split_once('=') else {
                return Err(format!("unswept ratchet line {lineno}: expected `reason = count`"));
            };
            let reason = k.trim();
            if !RATCHETED_PLACE_INCOMPLETE_REASONS.contains(&reason) {
                return Err(format!(
                    "unswept ratchet line {lineno}: unknown ratcheted reason `{reason}`"
                ));
            }
            let count: u64 = v.trim().parse().map_err(|e| {
                format!("unswept ratchet line {lineno}: bad count `{}`: {e}", v.trim())
            })?;
            if count == 0 {
                return Err(format!(
                    "unswept ratchet line {lineno}: `{suite}` lists `{reason} = 0`; remove kinds that have reached zero"
                ));
            }
            out.suites.entry(suite.clone()).or_default().insert(reason.to_owned(), count);
        }
        Ok(out)
    }

    pub(crate) fn format_text(&self) -> String {
        let mut out = String::from(
            "# Per-suite upper bounds on non-proving place-incomplete keys\n\
             # (`unswept:*` and `unrecorded-selection`).\n\
             # A count may only fall; an unlisted reason with count > 0 fails;\n\
             # a reason that reaches zero must be removed.\n",
        );
        for (suite, reasons) in &self.suites {
            let _ = writeln!(out, "\n[{suite}]");
            for &reason in &RATCHETED_PLACE_INCOMPLETE_REASONS {
                if let Some(&n) = reasons.get(reason)
                    && n != 0
                {
                    let _ = writeln!(out, "{reason} = {n}");
                }
            }
        }
        out
    }

    pub(crate) fn update_suite(&mut self, suite: &str, rep: &CensusReport) {
        let mut entry = BTreeMap::new();
        for &reason in &RATCHETED_PLACE_INCOMPLETE_REASONS {
            let n = rep.place_incomplete_by_reason.get(reason).copied().unwrap_or(0);
            if n != 0 {
                entry.insert(reason.to_owned(), n);
            }
        }
        self.suites.insert(suite.to_owned(), entry);
    }

    /// The checks that need no ceilings, sound for any part of a suite, any
    /// path and any level (the keys sweep applies them to every run):
    /// `unplaced == 0`, the counts of [`unattributed_nested_errs`], no
    /// `unswept:*` reason the harness does not know, and none of
    /// [`UNLISTED_UNSWEPT_REASONS`].
    pub(crate) fn check_gates_only(suite: &str, rep: &CensusReport) -> Vec<String> {
        let mut errs = Vec::new();
        Self::push_unplaced(suite, rep, &mut errs);
        Self::push_unknown_unswept(suite, rep, &mut errs);
        for reason in UNLISTED_UNSWEPT_REASONS {
            let got = rep.place_incomplete_by_reason.get(reason).copied().unwrap_or(0);
            if got != 0 {
                errs.push(format!("{suite}: observed {got} `{reason}` key(s) (must be 0)"));
            }
        }
        errs
    }

    fn push_unplaced(suite: &str, rep: &CensusReport, errs: &mut Vec<String>) {
        let unplaced = rep.place_incomplete_by_reason.get("unplaced").copied().unwrap_or(0);
        if unplaced != 0 {
            errs.push(format!("{suite}: observed {unplaced} `unplaced` key(s) (must be 0)"));
        }
        errs.extend(unattributed_nested_errs(suite, rep));
    }

    fn push_unknown_unswept(suite: &str, rep: &CensusReport, errs: &mut Vec<String>) {
        for (reason, &got) in &rep.place_incomplete_by_reason {
            if got != 0
                && reason.starts_with("unswept:")
                && !RATCHETED_PLACE_INCOMPLETE_REASONS.contains(&reason.as_str())
            {
                errs.push(format!("{suite}: unknown unswept reason `{reason}` has count {got}"));
            }
        }
    }

    /// Checks a whole suite's totals. Never call it with a part of a suite:
    /// a rise inside a part stays below the whole suite's ceiling.
    pub(crate) fn check_suite(&self, suite: &str, rep: &CensusReport) -> Vec<String> {
        let mut errs = Vec::new();
        Self::push_unplaced(suite, rep, &mut errs);
        let Some(ceilings) = self.suites.get(suite) else {
            errs.push(format!("{suite}: missing suite entry in {UNSWEPT_RATCHET_FILE}"));
            return errs;
        };
        for &reason in &RATCHETED_PLACE_INCOMPLETE_REASONS {
            let got = rep.place_incomplete_by_reason.get(reason).copied().unwrap_or(0);
            let ceiling = ceilings.get(reason).copied().unwrap_or(0);
            if got > ceiling {
                if ceiling == 0 {
                    errs.push(format!(
                        "{suite}: unlisted place-incomplete reason `{reason}` has count {got} (ratchet ceiling is 0)"
                    ));
                } else {
                    errs.push(format!(
                        "{suite}: place-incomplete reason `{reason}` rose from {ceiling} to {got}"
                    ));
                }
            } else if ceiling != 0 && got == 0 {
                errs.push(format!(
                    "{suite}: listed place-incomplete reason `{reason}` reached 0 (ceiling was {ceiling}); remove it from {UNSWEPT_RATCHET_FILE}"
                ));
            }
        }
        Self::push_unknown_unswept(suite, rep, &mut errs);
        errs
    }
}

/// The `census-nested-place` fields, in the order kiln prints them.
const NESTED_PLACE_FIELDS: [&str; 4] = ["construct", "reason", "cycle", "dead"];
/// The `census-operand-rows` fields, in the order kiln prints them.
const OPERAND_ROW_FIELDS: [&str; 3] = ["made", "unkeyed", "unattributed"];

/// The fields of [`CensusReport::discarded_only`], in order.
const DISCARDED_ONLY_FIELDS: [&str; 4] = ["keys", "roots", "more", "unplaced"];

/// The holder-kind fields of `census-extent-drops` (WP-5093), in order.
const EXTENT_DROP_HOLDER_FIELDS: [&str; 3] = ["none", "blocked", "repeat"];

/// The declaration-kind fields of `census-extent-drops` (WP-5093), in order.
const EXTENT_DROP_DECL_FIELDS: [&str; 13] = [
    "ns",
    "class",
    "class-tmpl",
    "fn",
    "fn-tmpl",
    "var",
    "var-tmpl",
    "alias",
    "enum",
    "field",
    "param",
    "concept",
    "other",
];

/// The nested-attempt counts that must be 0 in every run (spec/ast.md
/// §18.14.12, WP-5087) plus the debug-only row-funnel naming audit (spec/ast.md
/// §18.14.11, WP-5093): a nested key whose `Subst` chain is a `cycle` or
/// ends at a `dead` key, a template-keyed row with neither a maker nor
/// an `unkeyed` mark (`unattributed`), and any bit-carrying named entity
/// reaching a row funnel without a probe (`naming-audit-misses`).
pub(crate) fn unattributed_nested_errs(suite: &str, rep: &CensusReport) -> Vec<String> {
    let mut errs = Vec::new();
    for (name, n) in [
        ("nested-place cycle", rep.nested_place[2]),
        ("nested-place dead", rep.nested_place[3]),
        ("operand-rows unattributed", rep.operand_rows[2]),
        ("naming-audit-misses", rep.naming_audit_misses),
    ] {
        if n != 0 {
            errs.push(format!("{suite}: observed {n} `{name}` (must be 0)"));
        }
    }
    errs
}

/// Adds each `name=<n>` of `rest` to the field of the same name.
fn add_fields<const N: usize>(rest: &str, names: &[&str; N], out: &mut [u64; N]) {
    for tok in rest.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=')
            && let Some(i) = names.iter().position(|&n| n == k)
        {
            out[i] += v.parse::<u64>().unwrap_or(0);
        }
    }
}

fn format_fields<const N: usize>(names: &[&str; N], vals: &[u64; N]) -> String {
    names.iter().zip(vals).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
}

fn parse_fields<const N: usize>(
    rest: &str,
    names: &[&str; N],
    out: &mut [u64; N],
) -> Result<(), String> {
    for tok in rest.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            return Err(format!("bad field `{tok}`"));
        };
        let Some(i) = names.iter().position(|&n| n == k) else {
            return Err(format!("unknown field `{k}`"));
        };
        out[i] = v.parse().map_err(|e| format!("bad `{k}` count `{v}`: {e}"))?;
    }
    Ok(())
}

/// File name of the per-test keys-sweep ceilings under
/// `tests/written_refs_census/` (WP-4965).
pub(crate) const KEYS_SWEEP_PER_TEST_FILE: &str = "keys-sweep-per-test.txt";

/// In the skip reason of a test the keys sweep leaves out on every host (an
/// xfail for kiln, a kind of test it does not sweep), not for a missing tool.
pub(crate) const KEYS_SWEEP_LEFT_OUT: &str = "`--written-ref-keys-sweep`";

/// Most per-test ratchet failures listed one by one before the rest are
/// summarized.
const PER_TEST_ERRS_SHOWN: usize = 40;

/// Ratcheted counts per test: test name (as the harness names it, e.g.
/// `tests/conformance/dir/t.cpp`) -> reason -> count.
pub(crate) type PerTestCounts = BTreeMap<String, BTreeMap<String, u64>>;

/// The non-zero ratcheted reasons (`RATCHETED_PLACE_INCOMPLETE_REASONS`)
/// of one test's census.
pub(crate) fn ratcheted_counts(rep: &CensusReport) -> BTreeMap<String, u64> {
    RATCHETED_PLACE_INCOMPLETE_REASONS
        .iter()
        .filter_map(|&r| {
            let n = rep.place_incomplete_by_reason.get(r).copied().unwrap_or(0);
            (n != 0).then(|| (r.to_owned(), n))
        })
        .collect()
}

/// Per-test ceilings of the conformance `--written-ref-keys-sweep` ratchet
/// (WP-4965), one section per host architecture (`std::env::consts::ARCH`).
///
/// A sweep sharded over CI jobs sees only its own tests, so a whole-suite
/// ceiling cannot catch a rise there; a per-test ceiling can, in whichever
/// shard runs the test. Format:
/// ```text
/// [aarch64]
/// tests/conformance/dir/t.cpp unrecorded-selection=12 unswept:spec-replay=1
/// ```
/// One line per test, sorted by name within a section (so parallel changes
/// conflict only where they insert adjacent lines); parsing rejects an
/// unsorted or repeated line.
///
/// Rules (for an architecture with a section; without one the check is off):
/// - A swept test's count of a reason may only stay equal or fall.
/// - A test or reason not listed has ceiling 0.
/// - Listed counts are non-zero.
/// - A shard sweeps every listed test it selects, and an unsharded,
///   unfiltered run every listed test ([`KeysSweepPerTest::not_swept`]).
///
/// These lines are the sweep's only ceilings (WP-6400): there is no total
/// to compare a shard's part with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeysSweepPerTest {
    pub arches: BTreeMap<String, PerTestCounts>,
}

/// The outcome of [`KeysSweepPerTest::check`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PerTestVerdict {
    /// One line per rise (capped at [`PER_TEST_ERRS_SHOWN`], then a summary line).
    pub errs: Vec<String>,
    /// Tests checked.
    pub tests: usize,
    /// `(test, reason)` counts above their ceiling.
    pub rises: usize,
    /// For each test with a rise (or new to the file), the canonical line
    /// to put in `arch`'s section, with all its current counts (capped at
    /// [`PER_TEST_ERRS_SHOWN`], then a summary line).
    pub paste: Vec<String>,
    /// Listed `(test, reason)` ceilings the run observed below their value.
    pub loose: usize,
    /// By how many keys in all those ceilings are too high.
    pub loose_keys: u64,
    /// For each test with a loose ceiling and no rise, the canonical line
    /// with its current counts, or, when they are all 0, the test's name
    /// and `(remove the line: ...)`. Never capped: it is a report, not a
    /// failure, and a part of it is no use for lowering the ceilings.
    pub lower: Vec<String>,
}

impl KeysSweepPerTest {
    pub(crate) fn parse_text(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        let mut cur: Option<String> = None;
        let mut prev: Option<String> = None;
        for (idx, raw) in text.lines().enumerate() {
            let lineno = idx + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: String| format!("{KEYS_SWEEP_PER_TEST_FILE} line {lineno}: {m}");
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let arch = rest.trim();
                if arch.is_empty() || out.arches.contains_key(arch) {
                    return Err(err(format!("empty or repeated section `[{arch}]`")));
                }
                cur = Some(arch.to_owned());
                prev = None;
                out.arches.insert(arch.to_owned(), PerTestCounts::new());
                continue;
            }
            let Some(arch) = &cur else {
                return Err(err("entry outside an [arch] section".to_owned()));
            };
            let mut words = line.split_whitespace();
            let name = words.next().unwrap_or_default();
            let mut reasons = BTreeMap::new();
            for w in words {
                let Some((reason, n)) = w.split_once('=') else {
                    return Err(err(format!("expected `reason=count`, found `{w}`")));
                };
                if !RATCHETED_PLACE_INCOMPLETE_REASONS.contains(&reason) {
                    return Err(err(format!("unknown ratcheted reason `{reason}`")));
                }
                let n: u64 = n.parse().map_err(|e| err(format!("bad count `{n}`: {e}")))?;
                if n == 0 {
                    return Err(err(format!("`{name}` lists `{reason}=0`; remove zero counts")));
                }
                if reasons.insert(reason.to_owned(), n).is_some() {
                    return Err(err(format!("`{name}` lists `{reason}` twice")));
                }
            }
            if reasons.is_empty() {
                return Err(err(format!("`{name}` lists no counts")));
            }
            if let Some(p) = &prev {
                if p.as_str() == name {
                    return Err(err(format!("`{name}` listed twice")));
                }
                if p.as_str() > name {
                    return Err(err(format!(
                        "`{name}` is out of order (after `{p}`); the lines are sorted by test name"
                    )));
                }
            }
            prev = Some(name.to_owned());
            let tests = out.arches.get_mut(arch).expect("section inserted above");
            tests.insert(name.to_owned(), reasons);
        }
        Ok(out)
    }

    pub(crate) fn format_text(&self) -> String {
        let mut out = String::from(
            "# Per-test ceilings of the conformance --written-ref-keys-sweep ratchet\n\
             # (`unswept:*` and `unrecorded-selection`), one section per host\n\
             # architecture; spec/harness.md \"Keys-sweep ratchet\".\n\
             # A swept test's count may only fall; an unlisted test or reason has\n\
             # ceiling 0. Regenerate with `cargo xtask test --compiler <kiln>\n\
             # --written-ref-keys-sweep --update tests/conformance` on the CI\n\
             # image's toolchain (GCC 16.1 as KILN_GCC, libc++ 19 headers).\n",
        );
        for (arch, tests) in &self.arches {
            let _ = writeln!(out, "\n[{arch}]");
            for (test, reasons) in tests {
                out.push_str(&Self::format_line(test, reasons));
                out.push('\n');
            }
        }
        out
    }

    /// One test's line in canonical form: the name, then its non-zero
    /// counts in [`RATCHETED_PLACE_INCOMPLETE_REASONS`] order.
    pub(crate) fn format_line(test: &str, reasons: &BTreeMap<String, u64>) -> String {
        let mut line = test.to_owned();
        for &reason in &RATCHETED_PLACE_INCOMPLETE_REASONS {
            if let Some(&n) = reasons.get(reason)
                && n != 0
            {
                let _ = write!(line, " {reason}={n}");
            }
        }
        line
    }

    pub(crate) fn path(root: &Path) -> PathBuf {
        root.join("tests/written_refs_census").join(KEYS_SWEEP_PER_TEST_FILE)
    }

    /// Loads the committed file; a missing file is no section at all.
    pub(crate) fn load(root: &Path) -> Result<Self, String> {
        let path = Self::path(root);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse_text(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    /// Checks every test of `observed` (the tests a run swept) against
    /// `arch`'s ceilings; `None` when `arch` has no section.
    pub(crate) fn check(&self, arch: &str, observed: &PerTestCounts) -> Option<PerTestVerdict> {
        let ceilings = self.arches.get(arch)?;
        let none = BTreeMap::new();
        let mut v = PerTestVerdict { tests: observed.len(), ..PerTestVerdict::default() };
        let mut rose_tests = 0usize;
        for (test, got) in observed {
            let listed = ceilings.get(test).unwrap_or(&none);
            let (rises_before, loose_before) = (v.rises, v.loose);
            for &reason in &RATCHETED_PLACE_INCOMPLETE_REASONS {
                let n = got.get(reason).copied().unwrap_or(0);
                let ceiling = listed.get(reason).copied().unwrap_or(0);
                if n > ceiling {
                    v.rises += 1;
                    if v.errs.len() < PER_TEST_ERRS_SHOWN {
                        v.errs.push(format!(
                            "{test}: place-incomplete reason `{reason}` rose from {ceiling} to {n} \
                             ({KEYS_SWEEP_PER_TEST_FILE} [{arch}])"
                        ));
                    }
                } else if n < ceiling {
                    v.loose += 1;
                    v.loose_keys += ceiling - n;
                }
            }
            if v.rises > rises_before {
                rose_tests += 1;
                if v.paste.len() < PER_TEST_ERRS_SHOWN {
                    v.paste.push(Self::format_line(test, got));
                }
            } else if v.loose > loose_before {
                v.lower.push(if got.values().all(|&n| n == 0) {
                    format!("{test} (remove the line: every count is 0)")
                } else {
                    Self::format_line(test, got)
                });
            }
        }
        if v.rises > v.errs.len() {
            v.errs.push(format!("... and {} more per-test rise(s)", v.rises - v.errs.len()));
        }
        if rose_tests > v.paste.len() {
            v.paste.push(format!(
                "... and {} more test(s); record them all with a full --update run",
                rose_tests - v.paste.len()
            ));
        }
        Some(v)
    }

    /// The tests listed in `arch`'s section that a run did not sweep (not
    /// in `swept`), one error line each (capped at [`PER_TEST_ERRS_SHOWN`],
    /// then a summary line). `selected` maps every test the run selected
    /// to its outcome (e.g. `SKIP (requires ...)`). With `full` (an
    /// unsharded, unfiltered run, which selects every test) a listed test
    /// `selected` lacks no longer exists and is reported; without it (a
    /// shard) such a test is another shard's and is left out.
    pub(crate) fn not_swept(
        &self,
        arch: &str,
        swept: &PerTestCounts,
        selected: &BTreeMap<String, String>,
        full: bool,
    ) -> Vec<String> {
        let Some(listed) = self.arches.get(arch) else {
            return Vec::new();
        };
        let mut errs = Vec::new();
        let mut missing = 0usize;
        let missed = |t: &&String| !swept.contains_key(*t) && (full || selected.contains_key(*t));
        for test in listed.keys().filter(missed) {
            missing += 1;
            if errs.len() == PER_TEST_ERRS_SHOWN {
                continue;
            }
            errs.push(match selected.get(test) {
                // PASS without counts: a test that expects an error.
                Some(outcome) if outcome == "PASS" || outcome.contains(KEYS_SWEEP_LEFT_OUT) => {
                    format!(
                        "{test}: listed in {KEYS_SWEEP_PER_TEST_FILE} [{arch}] but the sweep takes \
                         no counts from it any more ({outcome}; it counts valid code that is not \
                         an xfail): delete its line"
                    )
                }
                Some(outcome) => format!(
                    "{test}: listed in {KEYS_SWEEP_PER_TEST_FILE} [{arch}] but not swept: {outcome}"
                ),
                None => format!(
                    "{test}: listed in {KEYS_SWEEP_PER_TEST_FILE} [{arch}] but not selected \
                     (gone or renamed; a full run with --update prunes it)"
                ),
            });
        }
        if missing > errs.len() {
            errs.push(format!("... and {} more listed test(s) not swept", missing - errs.len()));
        }
        errs
    }

    /// How many of the tests `arch` lists are in `observed`, if every one of
    /// them counts 0 there; `None` if one counts something or none is listed.
    pub(crate) fn all_reached_zero(&self, arch: &str, observed: &PerTestCounts) -> Option<usize> {
        let listed = self.arches.get(arch)?;
        let mut swept = observed.iter().filter(|(t, _)| listed.contains_key(*t)).peekable();
        swept.peek()?;
        let mut n = 0;
        for (_, counts) in swept {
            if counts.values().any(|&n| n != 0) {
                return None;
            }
            n += 1;
        }
        Some(n)
    }

    /// Records `observed` as `arch`'s ceilings, creating the section. Tests
    /// not in `observed` keep their entries unless `prune` says they go
    /// (a full run drops the entries of tests it no longer sweeps).
    pub(crate) fn update(
        &mut self,
        arch: &str,
        observed: &PerTestCounts,
        prune: impl Fn(&str) -> bool,
    ) {
        let tests = self.arches.entry(arch.to_owned()).or_default();
        tests.retain(|t, _| observed.contains_key(t) || !prune(t));
        for (test, got) in observed {
            let nonzero: BTreeMap<String, u64> =
                got.iter().filter(|&(_, &n)| n != 0).map(|(r, &n)| (r.clone(), n)).collect();
            if nonzero.is_empty() {
                tests.remove(test);
            } else {
                tests.insert(test.clone(), nonzero);
            }
        }
    }
}

/// The header sets a compiler reads and the GCC a sweep was given, as far
/// as they decide a test's counts. `None` is a set that was not found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SweepHeaders {
    /// `_LIBCPP_VERSION` under `-stdlib=libc++`.
    pub libcxx: Option<u64>,
    /// `_GLIBCXX_RELEASE` under `-stdlib=libstdc++`.
    pub libstdcxx: Option<u64>,
    /// The `KILN_GCC` of `%{gcc_toolchain}`, by its `--version` line.
    pub gcc: Option<String>,
}

impl SweepHeaders {
    /// Asks `compiler` for the two libraries (one `-E` each).
    pub(crate) fn of(compiler: &Path, gcc: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("xtask-sweep-headers-{}", std::process::id()));
        let probe = |stdlib: &str, name: &str| -> Option<u64> {
            std::fs::create_dir_all(&dir).ok()?;
            let src = dir.join("probe.cpp");
            std::fs::write(&src, format!("#include <version>\nKILN_SWEEP_PROBE {name}\n")).ok()?;
            let out = Command::new(compiler).args([stdlib, "-E", "-P"]).arg(&src).output().ok()?;
            Self::probe_value(&String::from_utf8_lossy(&out.stdout))
        };
        let found = Self {
            libcxx: probe("-stdlib=libc++", "_LIBCPP_VERSION"),
            libstdcxx: probe("-stdlib=libstdc++", "_GLIBCXX_RELEASE"),
            gcc: gcc.map(str::to_owned),
        };
        let _ = std::fs::remove_dir_all(&dir);
        found
    }

    /// The number after `KILN_SWEEP_PROBE` in preprocessed output.
    fn probe_value(out: &str) -> Option<u64> {
        out.lines().find_map(|l| l.trim().strip_prefix("KILN_SWEEP_PROBE "))?.trim().parse().ok()
    }

    /// One line per header set that is not the one the ceilings were
    /// recorded with (CI's: libc++ 19, libstdc++ 14, GCC 16.1), naming what
    /// is missing; a failure on such a host says nothing about the change.
    pub(crate) fn missing(&self) -> Vec<String> {
        let mut out = Vec::new();
        let found = |v: Option<String>| v.unwrap_or_else(|| "none".to_owned());
        if self.libcxx.map(|v| v / 10000) != Some(19) {
            out.push(format!(
                "missing header set: libc++ 19 (libc++-19-dev), read by `-stdlib=libc++` and \
                 `import std` tests; found: {}",
                found(self.libcxx.map(|v| format!("libc++ {}", v / 10000)))
            ));
        }
        if self.libstdcxx != Some(14) {
            out.push(format!(
                "missing header set: libstdc++ 14 (libstdc++-14-dev), read by tests without \
                 `-stdlib`; found: {}",
                found(self.libstdcxx.map(|v| format!("libstdc++ {v}")))
            ));
        }
        if !self.gcc.as_ref().is_some_and(|v| v.contains(" 16.1.")) {
            out.push(format!(
                "missing header set: GCC 16.1's libstdc++ (KILN_GCC), read by \
                 `%{{gcc_toolchain}}` tests; found: {}",
                found(self.gcc.clone())
            ));
        }
        out
    }
}

impl CensusReport {
    /// Parses machine-readable `census ...` lines emitted by
    /// `-fkiln-dump-written-ref-census` into `self`.
    #[allow(clippy::too_many_lines, reason = "parses all machine-readable census fields")]
    pub(crate) fn ingest(&mut self, output: &str) {
        let mut seen_miss_groups: BTreeSet<(String, String)> = BTreeSet::new();
        let mut seen_leaf_groups: BTreeSet<(String, String)> = BTreeSet::new();
        let mut seen_div_groups: BTreeSet<(String, String)> = BTreeSet::new();
        for line in output.lines() {
            if let Some(count) = line.strip_prefix("census-spec-misses ") {
                self.spec_misses += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-spec-miss-frame ")
                && let Some((frame, count)) = rest.split_once(' ')
                && let Ok(n) = count.parse::<u64>()
                && n != 0
            {
                *self.spec_misses_by_frame.entry(frame.to_owned()).or_default() += n;
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-spec-miss ") {
                if let Some((head, template)) = rest.split_once(" template=") {
                    let mut count = 0u64;
                    let mut frame = String::from("unknown");
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "count" => count = v.parse().unwrap_or(0),
                                "frame" => v.clone_into(&mut frame),
                                _ => {}
                            }
                        }
                    }
                    if count != 0 {
                        let key = (template.to_owned(), frame);
                        let entry = self.spec_misses_by_template.entry(key.clone()).or_default();
                        entry.misses += count;
                        if seen_miss_groups.insert(key) {
                            entry.tus += 1;
                        }
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-leaf ") {
                if let Some((head, template)) = rest.split_once(" template=") {
                    let mut kind = String::new();
                    let mut unaccounted = 0u64;
                    let mut no_account = 0u64;
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "kind" => v.clone_into(&mut kind),
                                "unaccounted" => unaccounted = v.parse().unwrap_or(0),
                                "no_account" => no_account = v.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                    }
                    if !kind.is_empty() && (unaccounted != 0 || no_account != 0) {
                        let key = (kind, template.to_owned());
                        let entry = self.unaccounted_leaves.entry(key.clone()).or_default();
                        entry.unaccounted += unaccounted;
                        entry.no_account += no_account;
                        if seen_leaf_groups.insert(key) {
                            entry.tus += 1;
                        }
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-diverged ") {
                if let Some((head, template)) = rest.split_once(" template=") {
                    let mut kind = String::new();
                    let mut count = 0u64;
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "kind" => v.clone_into(&mut kind),
                                "count" => count = v.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                    }
                    if !kind.is_empty() && count != 0 {
                        let key = (kind, template.to_owned());
                        let entry = self.diverged_keys.entry(key.clone()).or_default();
                        entry.keys += count;
                        if seen_div_groups.insert(key) {
                            entry.tus += 1;
                        }
                    }
                }
                continue;
            }
            if let Some(count) = line.strip_prefix("census-withheld-run ") {
                self.withheld_runs += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(count) = line.strip_prefix("census-inert-key-commits ") {
                self.inert_key_commits += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(count) = line.strip_prefix("census-dependent-no-account-commits ") {
                self.dependent_no_account_commits += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(count) = line.strip_prefix("census-failed-run-no-remark ") {
                self.failed_run_no_remark += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(count) = line.strip_prefix("census-shadow-repeat-mismatches ") {
                self.shadow_repeat_mismatches += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-place-incomplete ")
                && let Some((reason, count)) = rest.split_once(' ')
                && let Ok(n) = count.parse::<u64>()
                && n != 0
            {
                *self.place_incomplete_by_reason.entry(reason.to_owned()).or_default() += n;
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-subst-place-incomplete ")
                && let Some((kind_reason, count)) = rest.rsplit_once(' ')
                && let Ok(n) = count.parse::<u64>()
                && n != 0
            {
                *self.subst_place_incomplete.entry(kind_reason.to_owned()).or_default() += n;
                continue;
            }
            if let Some(count) = line.strip_prefix("census-written-rows-under-declared-performer ")
            {
                self.written_rows_under_declared_performer += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-extent-charges ") {
                for tok in rest.split_whitespace() {
                    if let Some((k, v)) = tok.split_once('=')
                        && let Some(idx) = match k {
                            "a" => Some(0),
                            "b" => Some(1),
                            "c" => Some(2),
                            "d" => Some(3),
                            "e" => Some(4),
                            "f" => Some(5),
                            "g" => Some(6),
                            "h" => Some(7),
                            "i" => Some(8),
                            "j" => Some(9),
                            _ => None,
                        }
                    {
                        self.extent_charges[idx] += v.parse::<u64>().unwrap_or(0);
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-extent-drops ") {
                if let Some((holders, decls)) = rest.split_once("by-decl:") {
                    add_fields(holders, &EXTENT_DROP_HOLDER_FIELDS, &mut self.extent_drop_holders);
                    add_fields(decls, &EXTENT_DROP_DECL_FIELDS, &mut self.extent_drop_decls);
                } else {
                    add_fields(rest, &EXTENT_DROP_HOLDER_FIELDS, &mut self.extent_drop_holders);
                }
                continue;
            }
            if let Some(count) = line.strip_prefix("census-late-charges ") {
                self.late_charges += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(count) = line.strip_prefix("census-naming-audit-misses ") {
                self.naming_audit_misses += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-nested-place ") {
                add_fields(rest, &NESTED_PLACE_FIELDS, &mut self.nested_place);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-discarded-only-")
                && let Some((field, count)) = rest.split_once(' ')
                && let Some(i) = DISCARDED_ONLY_FIELDS.iter().position(|&f| f == field)
            {
                self.discarded_only[i] += count.parse::<u64>().unwrap_or(0);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-operand-rows ") {
                add_fields(rest, &OPERAND_ROW_FIELDS, &mut self.operand_rows);
                continue;
            }
            if let Some(rest) = line.strip_prefix("census-unkeyed ")
                && let Some((kind, count)) = rest.split_once(' ')
            {
                self.kinds.entry(kind.to_owned()).or_default().unkeyed +=
                    count.parse().unwrap_or(0);
                continue;
            }
            let Some(rest) = line.strip_prefix("census ") else { continue };
            let mut kind = String::new();
            let mut rows = 0u64;
            let mut complete = 0u64;
            let mut certified = 0u64;
            let mut no_account = 0u64;
            let mut foreign = 0u64;
            let mut expanded = 0u64;
            let mut not_reached = 0u64;
            let mut short_circuited = 0u64;
            let mut misses = 0u64;
            let mut reach_short = 0u64;
            let mut unlinked_alias = 0u64;
            let mut unlinked_sat = 0u64;
            let mut unlinked_default = 0u64;
            let mut unlinked_nttp = 0u64;
            let mut attempt = KindStats::default();
            let mut silent = Vec::new();
            let mut ttp_head = Vec::new();
            let mut nttp_type = Vec::new();
            let mut reach_roles = Vec::new();

            for tok in rest.split_whitespace() {
                let Some((k, v)) = tok.split_once('=') else { continue };
                match k {
                    "kind" => v.clone_into(&mut kind),
                    "rows" => rows = v.parse().unwrap_or(0),
                    "complete" => complete = v.parse().unwrap_or(0),
                    "certified" => certified = v.parse().unwrap_or(0),
                    "no_account" => no_account = v.parse().unwrap_or(0),
                    "foreign" => foreign = v.parse().unwrap_or(0),
                    "expanded" => expanded = v.parse().unwrap_or(0),
                    "not_reached" => not_reached = v.parse().unwrap_or(0),
                    "short_circuited" => short_circuited = v.parse().unwrap_or(0),
                    "misses" => misses = v.parse().unwrap_or(0),
                    "reach_short" => reach_short = v.parse().unwrap_or(0),
                    "unlinked_alias" => unlinked_alias = v.parse().unwrap_or(0),
                    "unlinked_sat" => unlinked_sat = v.parse().unwrap_or(0),
                    "unlinked_default" => unlinked_default = v.parse().unwrap_or(0),
                    "unlinked_nttp" => unlinked_nttp = v.parse().unwrap_or(0),
                    "unlinked_attempt" => attempt.reason_deleg_attempt = v.parse().unwrap_or(0),
                    "unlinked_base" => attempt.reason_deleg_base = v.parse().unwrap_or(0),
                    "unlinked_var_init" => attempt.reason_deleg_var_init = v.parse().unwrap_or(0),
                    "unlinked_constexpr_body" => {
                        attempt.reason_deleg_constexpr_body = v.parse().unwrap_or(0);
                    }
                    "failed" => attempt.failed = v.parse().unwrap_or(0),
                    "rejected" => attempt.rejected = v.parse().unwrap_or(0),
                    "diverged" => attempt.diverged = v.parse().unwrap_or(0),
                    "after_failure" => attempt.not_reached_after_failure = v.parse().unwrap_or(0),
                    "silent" => parse_role_counts(v, &mut silent),
                    "ttp_head" => parse_role_counts(v, &mut ttp_head),
                    "nttp_type" => parse_role_counts(v, &mut nttp_type),
                    "reach_short_roles" => parse_role_counts(v, &mut reach_roles),
                    _ => {}
                }
            }
            if kind.is_empty() {
                continue;
            }
            let st = self.kinds.entry(kind).or_default();
            st.keys += 1;
            st.rows += rows;
            st.complete += complete;
            st.certified += certified;
            st.no_account += no_account;
            st.foreign += foreign;
            st.expanded += expanded;
            st.not_reached_empty += not_reached;
            st.not_reached_short_circuit += short_circuited;
            st.reason_miss += misses;
            st.reason_reach_short += reach_short;
            st.reason_deleg_alias += unlinked_alias;
            st.reason_deleg_sat += unlinked_sat;
            st.reason_deleg_default += unlinked_default;
            st.reason_deleg_nttp += unlinked_nttp;
            st.reason_deleg_attempt += attempt.reason_deleg_attempt;
            st.reason_deleg_base += attempt.reason_deleg_base;
            st.reason_deleg_var_init += attempt.reason_deleg_var_init;
            st.reason_deleg_constexpr_body += attempt.reason_deleg_constexpr_body;
            st.failed += attempt.failed;
            st.rejected += attempt.rejected;
            st.diverged += attempt.diverged;
            st.not_reached_after_failure += attempt.not_reached_after_failure;
            for (role, n) in silent {
                st.reason_silent += n;
                *st.unacc_by_role.entry(role).or_default() += n;
            }
            for (role, n) in ttp_head {
                st.reason_ttp_head += n;
                *st.unacc_by_role.entry(role).or_default() += n;
            }
            for (role, n) in nttp_type {
                st.reason_nttp_type += n;
                *st.unacc_by_role.entry(role).or_default() += n;
            }
            for (role, n) in reach_roles {
                *st.unacc_by_role.entry(role).or_default() += n;
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "formats all census sections")]
    pub(crate) fn format_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "files={}", self.files);
        let _ = writeln!(out, "spec-misses={}", self.spec_misses);
        let frames = if self.spec_misses_by_frame.is_empty() {
            "none".to_owned()
        } else {
            let mut parts = Vec::new();
            for frame in SPEC_MISS_FRAMES {
                if let Some(&n) = self.spec_misses_by_frame.get(frame)
                    && n != 0
                {
                    parts.push(format!("{frame} {n}"));
                }
            }
            for (frame, &n) in &self.spec_misses_by_frame {
                if n != 0 && !SPEC_MISS_FRAMES.contains(&frame.as_str()) {
                    parts.push(format!("{frame} {n}"));
                }
            }
            if parts.is_empty() { "none".to_owned() } else { parts.join("  ") }
        };
        let _ = writeln!(out, "spec-misses by frame:  {frames}");
        if self.shadow_repeat_mismatches != 0 {
            let _ = writeln!(out, "shadow-repeat-mismatches={}", self.shadow_repeat_mismatches);
        }
        let _ = writeln!(out, "withheld-run={}", self.withheld_runs);
        let _ = writeln!(out, "inert-key-commits={}", self.inert_key_commits);
        let _ = writeln!(out, "dependent-no-account-commits={}", self.dependent_no_account_commits);
        let _ = writeln!(out, "failed-run-no-remark={}", self.failed_run_no_remark);
        if !self.place_incomplete_by_reason.is_empty() {
            let parts: Vec<String> = self
                .place_incomplete_by_reason
                .iter()
                .filter(|(_, n)| **n != 0)
                .map(|(r, n)| format!("{r} {n}"))
                .collect();
            if !parts.is_empty() {
                let _ = writeln!(out, "place-incomplete:  {}", parts.join("  "));
            }
        }
        if self.written_rows_under_declared_performer != 0 {
            let _ = writeln!(
                out,
                "written-rows-under-declared-performer={}",
                self.written_rows_under_declared_performer
            );
        }
        if self.extent_charges.iter().any(|&n| n != 0) {
            let ec = self.extent_charges;
            let _ = writeln!(
                out,
                "extent-charges: a={} b={} c={} d={} e={} f={} g={} h={} i={} j={}",
                ec[0], ec[1], ec[2], ec[3], ec[4], ec[5], ec[6], ec[7], ec[8], ec[9],
            );
        }
        if self.extent_drop_holders.iter().any(|&n| n != 0)
            || self.extent_drop_decls.iter().any(|&n| n != 0)
        {
            let _ = writeln!(
                out,
                "extent-drops: {}  by-decl: {}",
                format_fields(&EXTENT_DROP_HOLDER_FIELDS, &self.extent_drop_holders),
                format_fields(&EXTENT_DROP_DECL_FIELDS, &self.extent_drop_decls),
            );
        }
        if self.late_charges != 0 {
            let _ = writeln!(out, "late-charges={}", self.late_charges);
        }
        if self.naming_audit_misses != 0 {
            let _ = writeln!(out, "naming-audit-misses={}", self.naming_audit_misses);
        }
        if self.nested_place.iter().any(|&n| n != 0) {
            let _ = writeln!(
                out,
                "nested-place: {}",
                format_fields(&NESTED_PLACE_FIELDS, &self.nested_place)
            );
        }
        if self.operand_rows.iter().any(|&n| n != 0) {
            let _ = writeln!(
                out,
                "operand-rows: {}",
                format_fields(&OPERAND_ROW_FIELDS, &self.operand_rows)
            );
        }
        if self.discarded_only.iter().any(|&n| n != 0) {
            let _ = writeln!(
                out,
                "discarded-only: {}",
                format_fields(&DISCARDED_ONLY_FIELDS, &self.discarded_only)
            );
        }
        for (kind, st) in &self.kinds {
            let _ = write!(
                out,
                "kind={kind} keys={} complete={} certified={} no-account={} rows={} unkeyed={}",
                st.keys, st.complete, st.certified, st.no_account, st.rows, st.unkeyed
            );
            if st.failed != 0 || st.rejected != 0 || st.diverged != 0 {
                let _ = write!(
                    out,
                    " failed={} rejected={} diverged={}",
                    st.failed, st.rejected, st.diverged
                );
            }
            out.push('\n');
            let roles = if st.unacc_by_role.is_empty() {
                "none".to_owned()
            } else {
                st.unacc_by_role
                    .iter()
                    .map(|(r, n)| format!("{r} {n}"))
                    .collect::<Vec<_>>()
                    .join("  ")
            };
            let _ = writeln!(out, "  unaccounted by role:   {roles}");
            let _ = write!(
                out,
                "  unaccounted by reason: silent {}  miss {}  delegation:alias {}  delegation:sat {}  delegation:default {}  ttp-head {}  nttp-type {}  reach-short {}",
                st.reason_silent,
                st.reason_miss,
                st.reason_deleg_alias,
                st.reason_deleg_sat,
                st.reason_deleg_default,
                st.reason_ttp_head,
                st.reason_nttp_type,
                st.reason_reach_short
            );
            if st.reason_deleg_nttp != 0 {
                let _ = write!(out, "  delegation:nttp {}", st.reason_deleg_nttp);
            }
            if st.reason_deleg_attempt != 0 {
                let _ = write!(out, "  delegation:attempt {}", st.reason_deleg_attempt);
            }
            if st.reason_deleg_base != 0 {
                let _ = write!(out, "  delegation:base-clause {}", st.reason_deleg_base);
            }
            if st.reason_deleg_var_init != 0 {
                let _ = write!(out, "  delegation:var-init {}", st.reason_deleg_var_init);
            }
            if st.reason_deleg_constexpr_body != 0 {
                let _ =
                    write!(out, "  delegation:constexpr-body {}", st.reason_deleg_constexpr_body);
            }
            out.push('\n');
            let _ = write!(
                out,
                "  not-reached by reason: empty-expansion {}  short-circuit {}",
                st.not_reached_empty, st.not_reached_short_circuit
            );
            if st.not_reached_after_failure != 0 {
                let _ = write!(out, "  after-failure {}", st.not_reached_after_failure);
            }
            out.push('\n');
            let _ = writeln!(out, "  foreign: {}  expanded: {}", st.foreign, st.expanded);
        }
        if !self.spec_misses_by_template.is_empty() {
            out.push_str("spec-misses by template:\n");
            let mut rows: Vec<_> = self.spec_misses_by_template.iter().collect();
            rows.sort_by_key(|((tmpl, frame), g)| {
                (Reverse(g.misses), tmpl.as_str(), frame.as_str())
            });
            for ((tmpl, frame), g) in rows {
                let _ = writeln!(
                    out,
                    "  misses={} tus={} frame={frame} template={tmpl}",
                    g.misses, g.tus
                );
            }
        }
        if !self.unaccounted_leaves.is_empty() {
            out.push_str("unaccounted leaves by template family:\n");
            let mut rows: Vec<_> = self.unaccounted_leaves.iter().collect();
            rows.sort_by_key(|((kind, tmpl), s)| {
                (Reverse(s.unaccounted + s.no_account), kind.as_str(), tmpl.as_str())
            });
            for ((kind, tmpl), s) in rows {
                let _ = writeln!(
                    out,
                    "  kind={kind} unaccounted={} no-account={} tus={} template={tmpl}",
                    s.unaccounted, s.no_account, s.tus
                );
            }
        }
        if !self.diverged_keys.is_empty() {
            out.push_str("diverged keys by template:\n");
            let mut rows: Vec<_> = self.diverged_keys.iter().collect();
            rows.sort_by_key(|((kind, tmpl), s)| (Reverse(s.keys), kind.as_str(), tmpl.as_str()));
            for ((kind, tmpl), s) in rows {
                let _ =
                    writeln!(out, "  kind={kind} keys={} tus={} template={tmpl}", s.keys, s.tus);
            }
        }
        out
    }

    fn parse_miss_frames(rest: &str, out: &mut BTreeMap<String, u64>) -> Result<(), String> {
        let rest = rest.trim();
        if rest == "none" {
            return Ok(());
        }
        let mut it = rest.split_whitespace();
        while let (Some(frame), Some(n)) = (it.next(), it.next()) {
            let v: u64 = n.parse().map_err(|e| format!("bad miss frame count `{n}`: {e}"))?;
            if v != 0 {
                out.insert(frame.to_owned(), v);
            }
        }
        Ok(())
    }

    /// Parses a baseline written by [`Self::format_text`].
    #[allow(clippy::too_many_lines, reason = "parses all baseline sections")]
    pub(crate) fn parse_text(text: &str) -> Result<Self, String> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Section {
            Top,
            Kind,
            SpecMisses,
            UnaccountedLeaves,
            DivergedKeys,
        }
        let mut rep = CensusReport::default();
        let mut section = Section::Top;
        let mut cur_kind: Option<String> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "spec-misses by template:" {
                section = Section::SpecMisses;
                cur_kind = None;
                continue;
            }
            if line == "unaccounted leaves by template family:" {
                section = Section::UnaccountedLeaves;
                cur_kind = None;
                continue;
            }
            if line == "diverged keys by template:" {
                section = Section::DivergedKeys;
                cur_kind = None;
                continue;
            }
            if section == Section::SpecMisses {
                if let Some((head, tmpl)) = line.split_once(" template=") {
                    let mut misses = 0u64;
                    let mut tus = 0u64;
                    let mut frame = String::from("unknown");
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "misses" => misses = v.parse().unwrap_or(0),
                                "tus" => tus = v.parse().unwrap_or(0),
                                "frame" => v.clone_into(&mut frame),
                                _ => {}
                            }
                        }
                    }
                    rep.spec_misses_by_template
                        .insert((tmpl.to_owned(), frame), SpecMissGroup { misses, tus });
                    continue;
                }
                section = Section::Top;
            } else if section == Section::UnaccountedLeaves {
                if let Some((head, tmpl)) = line.split_once(" template=") {
                    let mut kind = String::new();
                    let mut unaccounted = 0u64;
                    let mut no_account = 0u64;
                    let mut tus = 0u64;
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "kind" => v.clone_into(&mut kind),
                                "unaccounted" => unaccounted = v.parse().unwrap_or(0),
                                "no-account" => no_account = v.parse().unwrap_or(0),
                                "tus" => tus = v.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                    }
                    if !kind.is_empty() {
                        rep.unaccounted_leaves.insert(
                            (kind, tmpl.to_owned()),
                            LeafStats { unaccounted, no_account, tus },
                        );
                    }
                    continue;
                }
                section = Section::Top;
            } else if section == Section::DivergedKeys {
                if let Some((head, tmpl)) = line.split_once(" template=") {
                    let mut kind = String::new();
                    let mut keys = 0u64;
                    let mut tus = 0u64;
                    for tok in head.split_whitespace() {
                        if let Some((k, v)) = tok.split_once('=') {
                            match k {
                                "kind" => v.clone_into(&mut kind),
                                "keys" => keys = v.parse().unwrap_or(0),
                                "tus" => tus = v.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                    }
                    if !kind.is_empty() {
                        rep.diverged_keys
                            .insert((kind, tmpl.to_owned()), DivergedStats { keys, tus });
                    }
                    continue;
                }
                section = Section::Top;
            }
            if let Some(v) = line.strip_prefix("files=") {
                rep.files = v.parse().map_err(|e| format!("bad files count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("spec-misses=") {
                rep.spec_misses = v.parse().map_err(|e| format!("bad miss count `{v}`: {e}"))?;
            } else if let Some(rest) = line.strip_prefix("spec-misses by frame:") {
                Self::parse_miss_frames(rest, &mut rep.spec_misses_by_frame)?;
            } else if let Some(v) = line.strip_prefix("shadow-repeat-mismatches=") {
                rep.shadow_repeat_mismatches = v
                    .parse()
                    .map_err(|e| format!("bad shadow repeat mismatch count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("withheld-run=") {
                rep.withheld_runs =
                    v.parse().map_err(|e| format!("bad withheld-run count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("inert-key-commits=") {
                rep.inert_key_commits =
                    v.parse().map_err(|e| format!("bad inert-key-commits count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("dependent-no-account-commits=") {
                rep.dependent_no_account_commits = v
                    .parse()
                    .map_err(|e| format!("bad dependent-no-account-commits count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("failed-run-no-remark=") {
                rep.failed_run_no_remark =
                    v.parse().map_err(|e| format!("bad failed-run-no-remark count `{v}`: {e}"))?;
            } else if let Some(rest) = line.strip_prefix("place-incomplete:") {
                Self::parse_miss_frames(rest, &mut rep.place_incomplete_by_reason)?;
            } else if let Some(v) = line.strip_prefix("written-rows-under-declared-performer=") {
                rep.written_rows_under_declared_performer = v.parse().map_err(|e| {
                    format!("bad written-rows-under-declared-performer count `{v}`: {e}")
                })?;
            } else if let Some(rest) = line.strip_prefix("extent-charges:") {
                for tok in rest.split_whitespace() {
                    if let Some((k, v)) = tok.split_once('=')
                        && let Some(idx) = match k {
                            "a" => Some(0),
                            "b" => Some(1),
                            "c" => Some(2),
                            "d" => Some(3),
                            "e" => Some(4),
                            "f" => Some(5),
                            "g" => Some(6),
                            "h" => Some(7),
                            "i" => Some(8),
                            "j" => Some(9),
                            _ => None,
                        }
                    {
                        rep.extent_charges[idx] = v
                            .parse()
                            .map_err(|e| format!("bad extent-charges `{k}` count `{v}`: {e}"))?;
                    }
                }
            } else if let Some(rest) = line.strip_prefix("extent-drops:") {
                let (holders, decls) = rest
                    .split_once("by-decl:")
                    .ok_or_else(|| format!("bad extent-drops line `{rest}`"))?;
                parse_fields(holders, &EXTENT_DROP_HOLDER_FIELDS, &mut rep.extent_drop_holders)?;
                parse_fields(decls, &EXTENT_DROP_DECL_FIELDS, &mut rep.extent_drop_decls)?;
            } else if let Some(v) = line.strip_prefix("late-charges=") {
                rep.late_charges =
                    v.parse().map_err(|e| format!("bad late-charges count `{v}`: {e}"))?;
            } else if let Some(v) = line.strip_prefix("naming-audit-misses=") {
                rep.naming_audit_misses =
                    v.parse().map_err(|e| format!("bad naming-audit-misses count `{v}`: {e}"))?;
            } else if let Some(rest) = line.strip_prefix("nested-place:") {
                parse_fields(rest, &NESTED_PLACE_FIELDS, &mut rep.nested_place)?;
            } else if let Some(rest) = line.strip_prefix("operand-rows:") {
                parse_fields(rest, &OPERAND_ROW_FIELDS, &mut rep.operand_rows)?;
            } else if let Some(rest) = line.strip_prefix("discarded-only:") {
                parse_fields(rest, &DISCARDED_ONLY_FIELDS, &mut rep.discarded_only)?;
            } else if line.starts_with("kind=") {
                let mut kind = String::new();
                let mut st = KindStats::default();
                for tok in line.split_whitespace() {
                    let Some((k, v)) = tok.split_once('=') else { continue };
                    match k {
                        "kind" => v.clone_into(&mut kind),
                        "keys" => st.keys = v.parse().unwrap_or(0),
                        "rows" => st.rows = v.parse().unwrap_or(0),
                        "unkeyed" => st.unkeyed = v.parse().unwrap_or(0),
                        "complete" => st.complete = v.parse().unwrap_or(0),
                        "certified" => st.certified = v.parse().unwrap_or(0),
                        "no-account" => st.no_account = v.parse().unwrap_or(0),
                        "failed" => st.failed = v.parse().unwrap_or(0),
                        "rejected" => st.rejected = v.parse().unwrap_or(0),
                        "diverged" => st.diverged = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
                rep.kinds.insert(kind.clone(), st);
                cur_kind = Some(kind);
                section = Section::Kind;
            } else if section == Section::Kind
                && let Some(rest) = line.strip_prefix("unaccounted by role:")
            {
                let Some(k) = &cur_kind else { continue };
                let st = rep.kinds.entry(k.clone()).or_default();
                let rest = rest.trim();
                if rest != "none" {
                    let mut it = rest.split_whitespace();
                    while let (Some(r), Some(n)) = (it.next(), it.next()) {
                        st.unacc_by_role.insert(r.to_owned(), n.parse().unwrap_or(0));
                    }
                }
            } else if section == Section::Kind
                && let Some(rest) = line.strip_prefix("unaccounted by reason:")
            {
                let Some(k) = &cur_kind else { continue };
                let st = rep.kinds.entry(k.clone()).or_default();
                let mut it = rest.split_whitespace();
                while let (Some(r), Some(n)) = (it.next(), it.next()) {
                    let v = n.parse().unwrap_or(0);
                    match r {
                        "silent" => st.reason_silent = v,
                        "miss" => st.reason_miss = v,
                        "delegation:alias" => st.reason_deleg_alias = v,
                        "delegation:sat" => st.reason_deleg_sat = v,
                        "delegation:default" => st.reason_deleg_default = v,
                        "delegation:nttp" => st.reason_deleg_nttp = v,
                        "delegation:attempt" => st.reason_deleg_attempt = v,
                        "delegation:base-clause" => st.reason_deleg_base = v,
                        "delegation:var-init" => st.reason_deleg_var_init = v,
                        "delegation:constexpr-body" => st.reason_deleg_constexpr_body = v,
                        "ttp-head" => st.reason_ttp_head = v,
                        "nttp-type" => st.reason_nttp_type = v,
                        "reach-short" => st.reason_reach_short = v,
                        _ => {}
                    }
                }
            } else if section == Section::Kind
                && let Some(rest) = line.strip_prefix("not-reached by reason:")
            {
                let Some(k) = &cur_kind else { continue };
                let st = rep.kinds.entry(k.clone()).or_default();
                let mut it = rest.split_whitespace();
                while let (Some(r), Some(n)) = (it.next(), it.next()) {
                    match r {
                        "empty-expansion" => st.not_reached_empty = n.parse().unwrap_or(0),
                        "short-circuit" => st.not_reached_short_circuit = n.parse().unwrap_or(0),
                        "after-failure" => st.not_reached_after_failure = n.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            } else if section == Section::Kind
                && let Some(rest) = line.strip_prefix("foreign:")
            {
                let Some(k) = &cur_kind else { continue };
                let st = rep.kinds.entry(k.clone()).or_default();
                let toks: Vec<&str> = rest.split_whitespace().collect();
                if let Some(f) = toks.first() {
                    st.foreign = f.parse().unwrap_or(0);
                }
                if let Some(pos) = toks.iter().position(|&t| t == "expanded:")
                    && let Some(e) = toks.get(pos + 1)
                {
                    st.expanded = e.parse().unwrap_or(0);
                }
            }
        }
        Ok(rep)
    }

    fn check_extent_drop_regressions(&self, baseline: &Self, name: &str, errs: &mut Vec<String>) {
        if !baseline.extent_drop_holders.iter().any(|&n| n != 0)
            && !baseline.extent_drop_decls.iter().any(|&n| n != 0)
        {
            return;
        }
        for (i, field) in EXTENT_DROP_HOLDER_FIELDS.iter().enumerate() {
            let (g, b) = (self.extent_drop_holders[i], baseline.extent_drop_holders[i]);
            if g > b {
                errs.push(format!("{name}: extent-drops {field} rose from {b} to {g}"));
            }
        }
        for (i, field) in EXTENT_DROP_DECL_FIELDS.iter().enumerate() {
            let (g, b) = (self.extent_drop_decls[i], baseline.extent_drop_decls[i]);
            if g > b {
                errs.push(format!("{name}: extent-drops decl `{field}` rose from {b} to {g}"));
            }
        }
    }

    /// Checks that no unaccounted count, spec-miss count (WP-4630), or
    /// shadow-repeat mismatch count rose relative to `baseline`.
    pub(crate) fn check_regressions(&self, baseline: &Self, name: &str) -> Vec<String> {
        let mut errs = Vec::new();
        let mut reported_template_miss = false;
        if !baseline.spec_misses_by_template.is_empty() || baseline.spec_misses == 0 {
            let mut got_by_tmpl: BTreeMap<&str, u64> = BTreeMap::new();
            for ((tmpl, _), g) in &self.spec_misses_by_template {
                *got_by_tmpl.entry(tmpl.as_str()).or_default() += g.misses;
            }
            let mut base_by_tmpl: BTreeMap<&str, u64> = BTreeMap::new();
            for ((tmpl, _), b) in &baseline.spec_misses_by_template {
                *base_by_tmpl.entry(tmpl.as_str()).or_default() += b.misses;
            }
            for (tmpl, g) in got_by_tmpl {
                let b = base_by_tmpl.get(tmpl).copied().unwrap_or(0);
                if g > b {
                    errs.push(format!(
                        "{name}: spec-misses for template `{tmpl}` rose from {b} to {g}"
                    ));
                    reported_template_miss = true;
                }
            }
        }
        if self.spec_misses > baseline.spec_misses && !reported_template_miss {
            errs.push(format!(
                "{name}: spec-misses rose from {} to {}",
                baseline.spec_misses, self.spec_misses
            ));
        }
        if self.shadow_repeat_mismatches > baseline.shadow_repeat_mismatches {
            errs.push(format!(
                "{name}: shadow-repeat-mismatches rose from {} to {}",
                baseline.shadow_repeat_mismatches, self.shadow_repeat_mismatches
            ));
        }
        // Fail-closed counts may only fall (§18.14.12, WP-5087), and so may
        // late charges (§18.14.11, WP-5107): a rise needs `--update` and a
        // reason.
        for (field, g, b) in [
            ("operand-rows unkeyed", self.operand_rows[1], baseline.operand_rows[1]),
            ("nested-place reason", self.nested_place[1], baseline.nested_place[1]),
            ("late-charges", self.late_charges, baseline.late_charges),
            ("naming-audit-misses", self.naming_audit_misses, baseline.naming_audit_misses),
        ] {
            if g > b {
                errs.push(format!("{name}: {field} rose from {b} to {g}"));
            }
        }
        self.check_extent_drop_regressions(baseline, name, &mut errs);
        for frame in ["instantiation", "unknown"] {
            let g = self.spec_misses_by_frame.get(frame).copied().unwrap_or(0);
            let b = baseline.spec_misses_by_frame.get(frame).copied().unwrap_or(0);
            if g > b {
                errs.push(format!("{name}: spec-miss frame `{frame}` rose from {b} to {g}"));
            }
        }
        for (kind, got) in &self.kinds {
            let base = baseline.kinds.get(kind).cloned().unwrap_or_default();
            let pairs = [
                (
                    "uncertified",
                    got.keys.saturating_sub(got.certified),
                    base.keys.saturating_sub(base.certified),
                ),
                ("no-account", got.no_account, base.no_account),
                ("silent", got.reason_silent, base.reason_silent),
                ("miss", got.reason_miss, base.reason_miss),
                ("delegation:alias", got.reason_deleg_alias, base.reason_deleg_alias),
                ("delegation:sat", got.reason_deleg_sat, base.reason_deleg_sat),
                ("delegation:default", got.reason_deleg_default, base.reason_deleg_default),
                ("delegation:nttp", got.reason_deleg_nttp, base.reason_deleg_nttp),
                ("delegation:attempt", got.reason_deleg_attempt, base.reason_deleg_attempt),
                ("delegation:base-clause", got.reason_deleg_base, base.reason_deleg_base),
                ("delegation:var-init", got.reason_deleg_var_init, base.reason_deleg_var_init),
                (
                    "delegation:constexpr-body",
                    got.reason_deleg_constexpr_body,
                    base.reason_deleg_constexpr_body,
                ),
                ("diverged", got.diverged, base.diverged),
                ("ttp-head", got.reason_ttp_head, base.reason_ttp_head),
                ("nttp-type", got.reason_nttp_type, base.reason_nttp_type),
                ("reach-short", got.reason_reach_short, base.reason_reach_short),
            ];
            for (field, g, b) in pairs {
                if g > b {
                    errs.push(format!("{name} ({kind}): {field} rose from {b} to {g}"));
                }
            }
            for (role, &g) in &got.unacc_by_role {
                let b = base.unacc_by_role.get(role).copied().unwrap_or(0);
                if g > b {
                    errs.push(format!("{name} ({kind}): role `{role}` rose from {b} to {g}"));
                }
            }
        }
        errs
    }
}

fn parse_role_counts(spec: &str, out: &mut Vec<(String, u64)>) {
    if spec == "-" || spec.is_empty() {
        return;
    }
    for item in spec.split(',') {
        if let Some((role, count)) = item.split_once(':')
            && let Ok(n) = count.parse::<u64>()
        {
            out.push((role.to_owned(), n));
        }
    }
}

pub fn main(mut args: impl Iterator<Item = String>) -> ExitCode {
    match args.next().as_deref() {
        Some("census") => census_main(args),
        Some("llvm-support-cost") => llvm_support_cost_main(args),
        Some("discard-check") => crate::written_refs_discard::main(args),
        Some("-h" | "--help") | None => {
            eprint!("{USAGE}\n{}", crate::written_refs_discard::USAGE);
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown `written-refs` subcommand `{other}`\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    stds: Vec<String>,
    suite: Option<String>,
    compiler: Option<PathBuf>,
    profile: Profile,
    verify: bool,
    update: bool,
    check: bool,
    timeout: Duration,
    inputs: Vec<PathBuf>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut opts = Options {
        stds: Vec::new(),
        suite: None,
        compiler: None,
        profile: Profile::Debug,
        verify: false,
        update: false,
        check: false,
        timeout: Duration::from_secs(180),
        inputs: Vec::new(),
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                eprint!("{USAGE}");
                return Ok(None);
            }
            "--std" => {
                let v = args.next().ok_or("--std requires a value")?;
                opts.stds.push(v);
            }
            "--suite" => {
                opts.suite = Some(args.next().ok_or("--suite requires a value")?);
            }
            "--compiler" => {
                opts.compiler =
                    Some(PathBuf::from(args.next().ok_or("--compiler requires a path")?));
            }
            "--profile" => {
                let v = args.next().ok_or("--profile requires a value")?;
                opts.profile = Profile::parse(&v)?;
            }
            "--verify" => opts.verify = true,
            "--update" => opts.update = true,
            "--check" => opts.check = true,
            "--timeout" => {
                let v = args.next().ok_or("--timeout requires seconds")?;
                let secs: u64 = v.parse().map_err(|e| format!("bad --timeout `{v}`: {e}"))?;
                opts.timeout = Duration::from_secs(secs);
            }
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            _ => opts.inputs.push(PathBuf::from(a)),
        }
    }
    Ok(Some(opts))
}

#[allow(clippy::too_many_lines, reason = "census CLI driver across suites")]
fn census_main(args: impl Iterator<Item = String>) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(Some(o)) => o,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let root = repo_root();
    let baseline_dir = root.join("tests/written_refs_census");

    let mut llvm_paths: Option<(PathBuf, PathBuf)> = None;
    if opts.inputs.is_empty() {
        let suite = opts.suite.as_deref().unwrap_or("all");
        if !matches!(suite, "all" | "conformance" | "libstdcxx" | "libcxx" | "llvm-support") {
            eprintln!("error: unknown --suite `{suite}`\n{USAGE}");
            return ExitCode::FAILURE;
        }
        if suite == "llvm-support" {
            match resolve_llvm_support_paths_from_env() {
                Ok(Some(paths)) => llvm_paths = Some(paths),
                Ok(None) => return ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    let compiler = if let Some(p) = &opts.compiler {
        p.clone()
    } else {
        let target = match target_dir(&root) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        match build_kiln_with(&root, &target, "written-refs census", opts.profile) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    if !opts.inputs.is_empty() {
        let std = opts.stds.first().map_or("c++20", String::as_str);
        match run_explicit_inputs(&compiler, &opts.inputs, std, opts.verify, opts.timeout) {
            Ok(rep) => {
                print!("{}", rep.format_text());
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    let suite = opts.suite.as_deref().unwrap_or("all");
    let stds: Vec<&str> = if opts.stds.is_empty() {
        vec!["c++20", "c++23"]
    } else {
        opts.stds.iter().map(String::as_str).collect()
    };

    let mut named_reports: Vec<(String, CensusReport)> = Vec::new();
    if suite == "all" || suite == "conformance" {
        match run_conformance_written_refs(&compiler, &root, opts.verify, opts.timeout) {
            Ok(rep) => named_reports.push(("conformance-written-refs".to_owned(), rep)),
            Err(e) => {
                eprintln!("error: conformance census failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if suite == "all" || suite == "libstdcxx" {
        for &std in &stds {
            let tag = std.replace("++", "xx");
            match run_header_tu(
                &compiler,
                "#include <bits/stdc++.h>\n",
                std,
                &[],
                opts.verify,
                opts.timeout,
            ) {
                Ok(rep) => named_reports.push((format!("libstdcxx-{tag}"), rep)),
                Err(e) => {
                    eprintln!("error: libstdcxx ({std}) census failed: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    if (suite == "all" || suite == "libcxx") && libcxx_available() {
        let mut src = String::new();
        for h in LIBCXX_UMBRELLA_HEADERS {
            let _ = writeln!(src, "#include <{h}>");
        }
        for &std in &stds {
            let tag = std.replace("++", "xx");
            match run_header_tu(
                &compiler,
                &src,
                std,
                &["-stdlib=libc++"],
                opts.verify,
                opts.timeout,
            ) {
                Ok(rep) => named_reports.push((format!("libcxx-{tag}"), rep)),
                Err(e) => {
                    eprintln!("error: libcxx ({std}) census failed: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    if suite == "llvm-support" {
        let (llvm_src, llvm_bld) =
            llvm_paths.expect("llvm-support paths resolved before compiler build");
        let std = opts.stds.first().map_or("c++17", String::as_str);
        let tag = std.replace("++", "xx");
        match run_llvm_support(
            &compiler,
            &root,
            &llvm_src,
            &llvm_bld,
            std,
            opts.verify,
            opts.timeout,
        ) {
            Ok(rep) => named_reports.push((format!("llvm-support-{tag}"), rep)),
            Err(e) => {
                eprintln!("error: llvm-support ({std}) census failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    let mut regressions = Vec::new();
    let ratchet_path = baseline_dir.join(UNSWEPT_RATCHET_FILE);
    let mut ratchet = if opts.update {
        match std::fs::read_to_string(&ratchet_path) {
            Ok(s) => match UnsweptRatchet::parse_text(&s) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => UnsweptRatchet::default(),
            Err(e) => {
                eprintln!("error: cannot read {}: {e}", ratchet_path.display());
                return ExitCode::FAILURE;
            }
        }
    } else if opts.check {
        match std::fs::read_to_string(&ratchet_path)
            .map_err(|e| format!("cannot read ratchet {}: {e}", ratchet_path.display()))
            .and_then(|s| UnsweptRatchet::parse_text(&s))
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        UnsweptRatchet::default()
    };

    for (name, rep) in &named_reports {
        let text = rep.format_text();
        println!("=== {name} ===\n{text}");
        let path = baseline_dir.join(format!("{name}.txt"));
        if opts.update {
            if let Err(e) =
                std::fs::create_dir_all(&baseline_dir).and_then(|()| std::fs::write(&path, &text))
            {
                eprintln!("error: failed to write {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
            ratchet.update_suite(name, rep);
        } else if opts.check {
            match std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read baseline {}: {e}", path.display()))
                .and_then(|s| CensusReport::parse_text(&s))
            {
                Ok(base) => regressions.extend(rep.check_regressions(&base, name)),
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            }
            regressions.extend(ratchet.check_suite(name, rep));
        }
    }
    if opts.update
        && !named_reports.is_empty()
        && let Err(e) = std::fs::create_dir_all(&baseline_dir)
            .and_then(|()| std::fs::write(&ratchet_path, ratchet.format_text()))
    {
        eprintln!("error: failed to write {}: {e}", ratchet_path.display());
        return ExitCode::FAILURE;
    }
    if !regressions.is_empty() {
        eprintln!("written-refs census regression(s):");
        for r in &regressions {
            eprintln!("  {r}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn libcxx_available() -> bool {
    Path::new("/usr/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-19/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-22/include/c++/v1/type_traits").is_file()
}

fn run_one(
    compiler: &Path,
    file: &Path,
    extra_flags: &[String],
    verify: bool,
    timeout: Duration,
) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new(compiler);
    isolate_caches(&mut cmd);
    cmd.args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-ref-census"]);
    for f in extra_flags {
        cmd.arg(f);
    }
    cmd.arg(file);
    if verify {
        cmd.env("KILN_VERIFY_WRITTEN_REFS", "1");
    } else {
        cmd.env_remove("KILN_VERIFY_WRITTEN_REFS");
    }
    let out = process::run(&mut cmd, timeout)
        .map_err(|e| format!("failed to run {}: {e}", file.display()))?;
    Ok((out.success(), out.stdout_str(), out.stderr_str()))
}

fn run_explicit_inputs(
    compiler: &Path,
    inputs: &[PathBuf],
    std: &str,
    verify: bool,
    timeout: Duration,
) -> Result<CensusReport, String> {
    let mut files = Vec::new();
    for p in inputs {
        if p.is_dir() {
            collect_cpp_files(p, &mut files)?;
        } else {
            files.push(p.clone());
        }
    }
    files.sort();
    let mut rep = CensusReport::default();
    let flags = vec![format!("-std={std}")];
    for f in files {
        let (ok, stdout, stderr) = run_one(compiler, &f, &flags, verify, timeout)?;
        if verify && stderr.contains("kiln internal check failed (written-reference ranges)") {
            return Err(format!("verifier failed on {}:\n{stderr}", f.display()));
        }
        if ok {
            rep.files += 1;
            rep.ingest(&stdout);
        }
    }
    Ok(rep)
}

fn run_conformance_written_refs(
    compiler: &Path,
    root: &Path,
    verify: bool,
    timeout: Duration,
) -> Result<CensusReport, String> {
    let dir = root.join("tests/conformance/written_refs");
    let mut files = Vec::new();
    collect_cpp_files(&dir, &mut files)?;
    files.sort();
    let mut rep = CensusReport::default();
    for f in files {
        let Ok(src) = std::fs::read_to_string(&f) else { continue };
        let mut expect_ok = true;
        let mut flags = Vec::new();
        let mut std = None;
        let mut skip = false;
        for line in src.lines().take(40) {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("//@") {
                let rest = rest.trim();
                if let Some(v) = rest.strip_prefix("expect:") {
                    if v.trim() != "compile-ok" {
                        expect_ok = false;
                    }
                } else if let Some(v) = rest.strip_prefix("std:") {
                    std = Some(v.trim().to_owned());
                } else if let Some(v) =
                    rest.strip_prefix("args:").or_else(|| rest.strip_prefix("flags:"))
                {
                    for tok in v.split_whitespace() {
                        if tok.contains("-fmodule")
                            || tok.contains("-include-pch")
                            || tok.contains("-verify")
                            || tok.contains("-x")
                        {
                            skip = true;
                        }
                        if tok != "-fkiln-written-ref-keys" && tok != "-fkiln-dump-written-refs" {
                            flags.push(tok.to_owned());
                        }
                    }
                } else if rest.starts_with("aux-file:")
                    || rest.starts_with("module:")
                    || rest.starts_with("pch:")
                    || rest.starts_with("requires:")
                {
                    skip = true;
                }
            }
        }
        if !expect_ok || skip {
            continue;
        }
        if !flags.iter().any(|x| x.starts_with("-std=")) {
            flags.push(format!("-std={}", std.as_deref().unwrap_or("c++20")));
        }
        if let Some(parent) = f.parent() {
            flags.push(format!("-I{}", parent.display()));
        }
        let (ok, stdout, stderr) = run_one(compiler, &f, &flags, verify, timeout)?;
        if verify && stderr.contains("kiln internal check failed (written-reference ranges)") {
            return Err(format!("verifier failed on {}:\n{stderr}", f.display()));
        }
        if ok {
            rep.files += 1;
            rep.ingest(&stdout);
        }
    }
    Ok(rep)
}

fn run_header_tu(
    compiler: &Path,
    source: &str,
    std: &str,
    extra: &[&str],
    verify: bool,
    timeout: Duration,
) -> Result<CensusReport, String> {
    let dir = std::env::temp_dir().join(format!("kiln-census-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let file = dir.join("umbrella.cpp");
    std::fs::write(&file, source).map_err(|e| format!("write {}: {e}", file.display()))?;
    let mut flags: Vec<String> = vec![format!("-std={std}")];
    flags.extend(extra.iter().map(|s| (*s).to_owned()));
    let res = run_one(compiler, &file, &flags, verify, timeout);
    let _ = std::fs::remove_dir_all(&dir);
    let (ok, stdout, stderr) = res?;
    if verify && stderr.contains("kiln internal check failed (written-reference ranges)") {
        return Err(format!("verifier failed on header TU ({std}):\n{stderr}"));
    }
    if !ok {
        return Err(format!("header TU ({std}) failed to compile:\n{stderr}"));
    }
    let mut rep = CensusReport { files: 1, ..Default::default() };
    rep.ingest(&stdout);
    Ok(rep)
}

fn collect_cpp_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("readdir {}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("readdir entry: {e}"))?;
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "Inputs") {
                continue;
            }
            collect_cpp_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "cpp") {
            out.push(path);
        }
    }
    Ok(())
}

fn require_llvm19_tree() -> bool {
    std::env::var("KILN_REQUIRE_LLVM19_TREE")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

fn resolve_llvm_support_paths(
    src_env: Option<&OsStr>,
    bld_env: Option<&OsStr>,
    require: bool,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let src = src_env.filter(|v| !v.is_empty()).map(PathBuf::from);
    let bld = bld_env.filter(|v| !v.is_empty()).map(PathBuf::from);
    let (Some(llvm_src), Some(llvm_bld)) = (src, bld) else {
        let msg = "LLVM-19 tree not configured (set KILN_LLVM19_SRC and KILN_LLVM19_BUILD)";
        if require {
            return Err(format!("{msg} (KILN_REQUIRE_LLVM19_TREE is set)"));
        }
        eprintln!("skipping llvm-support: {msg}");
        return Ok(None);
    };
    if !llvm_support_available(&llvm_src, &llvm_bld) {
        let msg = format!(
            "LLVM-19 source ({}) or build ({}) tree not present \
             (set KILN_LLVM19_SRC and KILN_LLVM19_BUILD)",
            llvm_src.display(),
            llvm_bld.display()
        );
        if require {
            return Err(format!("{msg} (KILN_REQUIRE_LLVM19_TREE is set)"));
        }
        eprintln!("skipping llvm-support: {msg}");
        return Ok(None);
    }
    Ok(Some((llvm_src, llvm_bld)))
}

/// The LLVM 19 source and build trees from `KILN_LLVM19_SRC` and
/// `KILN_LLVM19_BUILD`, or `None` when the tree is optional and missing.
pub(crate) fn llvm19_paths() -> Result<Option<(PathBuf, PathBuf)>, String> {
    resolve_llvm_support_paths_from_env()
}

/// The census's flags for LLVM 19 lib/Support file `rel` (C++17).
pub(crate) fn llvm_support_unit_flags(llvm_src: &Path, llvm_bld: &Path, rel: &str) -> Vec<String> {
    llvm_support_flags(llvm_src, llvm_bld, rel, "c++17")
}

fn resolve_llvm_support_paths_from_env() -> Result<Option<(PathBuf, PathBuf)>, String> {
    let src = std::env::var_os("KILN_LLVM19_SRC");
    let bld = std::env::var_os("KILN_LLVM19_BUILD");
    resolve_llvm_support_paths(src.as_deref(), bld.as_deref(), require_llvm19_tree())
}

fn llvm_support_available(llvm_src: &Path, llvm_bld: &Path) -> bool {
    llvm_src.join("lib/Support").is_dir()
        && llvm_bld.join("include/llvm/Config/llvm-config.h").is_file()
}

fn llvm_support_tu_path(llvm_src: &Path, rel: &str) -> PathBuf {
    let stripped = rel.strip_prefix("llvm/").unwrap_or(rel);
    let under_src = llvm_src.join(stripped);
    if under_src.is_file() { under_src } else { llvm_src.join(rel) }
}

fn llvm_support_flags(llvm_src: &Path, llvm_bld: &Path, rel: &str, std: &str) -> Vec<String> {
    let is_c = Path::new(rel).extension().is_some_and(|e| e == "c");
    let is_blake3 = rel.contains("/BLAKE3/");
    let mut flags = Vec::with_capacity(24);
    flags.push("-fclang-compat=19".to_owned());
    if is_c {
        flags.push("-x".to_owned());
        flags.push("c".to_owned());
    }
    if is_blake3 {
        flags.extend([
            "-DBLAKE3_NO_AVX2".to_owned(),
            "-DBLAKE3_NO_AVX512".to_owned(),
            "-DBLAKE3_NO_SSE2".to_owned(),
            "-DBLAKE3_NO_SSE41".to_owned(),
        ]);
    }
    flags.extend([
        "-DGTEST_HAS_RTTI=0".to_owned(),
        "-D_GNU_SOURCE".to_owned(),
        "-D__STDC_CONSTANT_MACROS".to_owned(),
        "-D__STDC_FORMAT_MACROS".to_owned(),
        "-D__STDC_LIMIT_MACROS".to_owned(),
    ]);
    if is_blake3 {
        flags.push(format!("-I{}", llvm_bld.join("lib/Support/BLAKE3").display()));
        flags.push(format!("-I{}", llvm_src.join("lib/Support/BLAKE3").display()));
    } else {
        flags.push(format!("-I{}", llvm_bld.join("lib/Support").display()));
        flags.push(format!("-I{}", llvm_src.join("lib/Support").display()));
    }
    flags.extend([
        format!("-I{}", llvm_bld.join("include").display()),
        format!("-I{}", llvm_src.join("include").display()),
        "-fPIC".to_owned(),
        "-fno-semantic-interposition".to_owned(),
        "-O3".to_owned(),
        "-DNDEBUG".to_owned(),
    ]);
    if !is_c {
        flags.extend([
            "-fvisibility-inlines-hidden".to_owned(),
            format!("-std={std}"),
            "-fno-exceptions".to_owned(),
            "-fno-rtti".to_owned(),
        ]);
    }
    flags
}

fn run_llvm_support(
    compiler: &Path,
    root: &Path,
    llvm_src: &Path,
    llvm_bld: &Path,
    std: &str,
    verify: bool,
    timeout: Duration,
) -> Result<CensusReport, String> {
    let list_path = root.join("tests/written_refs_census/llvm-support/tus.txt");
    let raw = std::fs::read_to_string(&list_path)
        .map_err(|e| format!("cannot read {}: {e}", list_path.display()))?;
    let rels: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    if rels.is_empty() {
        return Err(format!("{} lists no translation units", list_path.display()));
    }
    let jobs: Vec<(String, PathBuf, Vec<String>)> = rels
        .into_iter()
        .map(|rel| {
            let path = llvm_support_tu_path(llvm_src, &rel);
            let flags = llvm_support_flags(llvm_src, llvm_bld, &rel, std);
            (rel, path, flags)
        })
        .collect();

    // Bound parallel `kiln++` children conservatively while still honoring the
    // shared jobserver inside `process::run`.
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .clamp(1, 4)
        .min(jobs.len());
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<String, String>>>> =
        (0..jobs.len()).map(|_| Mutex::new(None)).collect();

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs.len() {
                        break;
                    }
                    let (rel, path, flags) = &jobs[idx];
                    let outcome = match run_one(compiler, path, flags, verify, timeout) {
                        Ok((ok, stdout, stderr)) => {
                            if verify
                                && stderr.contains(
                                    "kiln internal check failed (written-reference ranges)",
                                )
                            {
                                Err(format!("verifier failed on {rel}:\n{stderr}"))
                            } else if !ok {
                                Err(format!("failed to compile {rel}:\n{stderr}"))
                            } else {
                                Ok(stdout)
                            }
                        }
                        Err(e) => Err(format!("{rel}: {e}")),
                    };
                    *results[idx].lock().unwrap() = Some(outcome);
                }
            });
        }
    });

    let mut rep = CensusReport::default();
    for slot in results {
        let stdout = slot.into_inner().unwrap().ok_or("missing llvm-support worker result")??;
        rep.files += 1;
        rep.ingest(&stdout);
    }
    Ok(rep)
}

const COST_MODES: &[(&str, &[&str])] = &[
    ("(i) plain `-fsyntax-only`", &[]),
    ("(ii) `+ -fkiln-written-ref-keys`", &["-fkiln-written-ref-keys"]),
    (
        "(iii) `+ -fkiln-written-ref-keys -fkiln-dump-written-ref-census`",
        &["-fkiln-written-ref-keys", "-fkiln-dump-written-ref-census"],
    ),
    (
        "(extra) `+ -fkiln-written-ref-keys -fkiln-dump-written-refs`",
        &["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"],
    ),
];

struct CostSample {
    wall_secs: f64,
    user_secs: f64,
    max_rss_kb: u64,
}

fn parse_time_output(raw: &str) -> Option<(f64, u64)> {
    let line = raw.lines().rev().find(|l| !l.trim().is_empty())?;
    let mut parts = line.split_whitespace();
    let user: f64 = parts.next()?.parse().ok()?;
    let rss_kb: u64 = parts.next()?.parse().ok()?;
    Some((user, rss_kb))
}

fn run_cost_once(
    compiler: &Path,
    tu: &Path,
    flags: &[String],
    mode_flags: &[&str],
    time_file: &Path,
    timeout: Duration,
) -> Result<CostSample, String> {
    let _ = std::fs::remove_file(time_file);
    let mut cmd = Command::new(process::RssProbe::GNU_TIME);
    cmd.args(["-f", "%U %M", "-o"])
        .arg(time_file)
        .arg("--")
        .arg(compiler)
        .arg("-fsyntax-only")
        .args(mode_flags)
        .args(flags)
        .arg(tu);
    isolate_caches(&mut cmd);

    let unused_rss = time_file.with_extension("rss-unused");
    let measured = process::run_measured(
        &cmd,
        &process::RssProbe::Unavailable,
        &unused_rss,
        timeout,
        None,
        crate::util::CompilerKind::Kiln,
    )
    .map_err(|e| format!("spawn {}: {e}", compiler.display()))?;
    let Some(status) = measured.status else {
        return Err(format!("timed out after {}s", timeout.as_secs()));
    };
    if !status.success() {
        return Err(format!(
            "compile failed ({status}):\n{}",
            String::from_utf8_lossy(&measured.stderr)
        ));
    }
    let raw = std::fs::read_to_string(time_file)
        .map_err(|e| format!("read {}: {e}", time_file.display()))?;
    let (user_secs, max_rss_kb) =
        parse_time_output(&raw).ok_or_else(|| format!("malformed time output: {raw:?}"))?;
    Ok(CostSample { wall_secs: measured.wall.as_secs_f64(), user_secs, max_rss_kb })
}

fn kb_to_mib(rss_kb: u64) -> f64 {
    f64::from(u32::try_from(rss_kb).unwrap_or(u32::MAX)) / 1024.0
}

fn pct_overhead(val: f64, base: f64) -> String {
    if base <= 0.0 { "—".to_owned() } else { format!("{:+.2}%", (val - base) / base * 100.0) }
}

#[allow(clippy::too_many_lines, reason = "CLI driver and markdown table formatter")]
fn llvm_support_cost_main(mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut compiler: Option<PathBuf> = None;
    let mut profile = Profile::Release;
    let mut trials: usize = 3;
    let mut timeout = Duration::from_secs(180);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                eprint!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--compiler" => {
                let Some(v) = args.next() else {
                    eprintln!("error: --compiler requires a path");
                    return ExitCode::FAILURE;
                };
                compiler = Some(PathBuf::from(v));
            }
            "--profile" => {
                let Some(v) = args.next() else {
                    eprintln!("error: --profile requires a value");
                    return ExitCode::FAILURE;
                };
                match Profile::parse(&v) {
                    Ok(p) => profile = p,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--trials" => {
                let Some(v) = args.next() else {
                    eprintln!("error: --trials requires a positive integer");
                    return ExitCode::FAILURE;
                };
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => trials = n,
                    _ => {
                        eprintln!("error: bad --trials `{v}`");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--timeout" => {
                let Some(v) = args.next() else {
                    eprintln!("error: --timeout requires seconds");
                    return ExitCode::FAILURE;
                };
                match v.parse::<u64>() {
                    Ok(secs) if secs > 0 => timeout = Duration::from_secs(secs),
                    _ => {
                        eprintln!("error: bad --timeout `{v}`");
                        return ExitCode::FAILURE;
                    }
                }
            }
            other => {
                eprintln!("error: unknown option `{other}`\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }

    let (llvm_src, llvm_bld) = match resolve_llvm_support_paths_from_env() {
        Ok(Some(paths)) => paths,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let root = repo_root();
    let compiler = if let Some(p) = compiler {
        p
    } else {
        let target = match target_dir(&root) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        match build_kiln_with(&root, &target, "written-refs llvm-support-cost", profile) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    let list_path = root.join("tests/written_refs_census/llvm-support/tus.txt");
    let raw = match std::fs::read_to_string(&list_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", list_path.display());
            return ExitCode::FAILURE;
        }
    };
    let rels: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();

    let time_file =
        std::env::temp_dir().join(format!("kiln-llvm-support-cost-{}.txt", std::process::id()));
    let probe_ok = Command::new(process::RssProbe::GNU_TIME)
        .args(["-f", "%U %M", "-o"])
        .arg(&time_file)
        .args(["--", "true"])
        .status()
        .is_ok_and(|s| s.success())
        && std::fs::read_to_string(&time_file).ok().and_then(|s| parse_time_output(&s)).is_some();
    if !probe_ok {
        eprintln!(
            "error: GNU time ({}) with `-f \"%U %M\"` is required for llvm-support-cost",
            process::RssProbe::GNU_TIME
        );
        return ExitCode::FAILURE;
    }

    let n_modes = COST_MODES.len();
    // Per-(TU, mode): (min_wall_secs, min_user_secs, max_rss_kb).
    let mut best: Vec<Vec<(f64, f64, u64)>> =
        vec![vec![(f64::INFINITY, f64::INFINITY, 0); n_modes]; rels.len()];

    for (idx, rel) in rels.iter().enumerate() {
        let tu = llvm_support_tu_path(&llvm_src, rel);
        let flags = llvm_support_flags(&llvm_src, &llvm_bld, rel, "c++17");
        for _ in 0..trials {
            for (m, &(_, mode_flags)) in COST_MODES.iter().enumerate() {
                match run_cost_once(&compiler, &tu, &flags, mode_flags, &time_file, timeout) {
                    Ok(sample) => {
                        let slot = &mut best[idx][m];
                        slot.0 = slot.0.min(sample.wall_secs);
                        slot.1 = slot.1.min(sample.user_secs);
                        slot.2 = slot.2.max(sample.max_rss_kb);
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&time_file);
                        eprintln!("error on {rel} mode {m}: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_file(&time_file);

    let mut mode_wall = vec![0.0_f64; n_modes];
    let mut mode_user = vec![0.0_f64; n_modes];
    let mut mode_rss_sum_mib = vec![0.0_f64; n_modes];
    let mut mode_rss_max: Vec<(f64, String)> = vec![(0.0, String::new()); n_modes];
    for (idx, rel) in rels.iter().enumerate() {
        let short = Path::new(rel).file_name().and_then(OsStr::to_str).unwrap_or(rel).to_owned();
        for m in 0..n_modes {
            let (w, u, rss_kb) = best[idx][m];
            let rss_mib = kb_to_mib(rss_kb);
            mode_wall[m] += w;
            mode_user[m] += u;
            mode_rss_sum_mib[m] += rss_mib;
            if rss_mib > mode_rss_max[m].0 {
                mode_rss_max[m] = (rss_mib, short.clone());
            }
        }
    }

    println!(
        "| mode | total wall (s) | wall overhead | total user CPU (s) | user CPU overhead | sum of per-TU peak RSS (MiB) | RSS sum overhead | max per-TU peak RSS (MiB) | RSS max overhead |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (m, &(label, _)) in COST_MODES.iter().enumerate() {
        let wall_ov =
            if m == 0 { "—".to_owned() } else { pct_overhead(mode_wall[m], mode_wall[0]) };
        let user_ov =
            if m == 0 { "—".to_owned() } else { pct_overhead(mode_user[m], mode_user[0]) };
        let sum_rss_ov = if m == 0 {
            "—".to_owned()
        } else {
            pct_overhead(mode_rss_sum_mib[m], mode_rss_sum_mib[0])
        };
        let max_rss_ov = if m == 0 {
            "—".to_owned()
        } else {
            pct_overhead(mode_rss_max[m].0, mode_rss_max[0].0)
        };
        println!(
            "| {label} | {:.2} | {wall_ov} | {:.2} | {user_ov} | {:.1} | {sum_rss_ov} | {:.1} (`{}`) | {max_rss_ov} |",
            mode_wall[m], mode_user[m], mode_rss_sum_mib[m], mode_rss_max[m].0, mode_rss_max[m].1,
        );
    }

    for (mode_idx, title, col_name) in [
        (
            1usize,
            "Five TUs with the largest wall-time overhead for (ii) `-fkiln-written-ref-keys` vs (i) plain:",
            "keys",
        ),
        (
            2usize,
            "Five TUs with the largest wall-time overhead for (iii) `-fkiln-written-ref-keys -fkiln-dump-written-ref-census` vs (i) plain:",
            "keys+census",
        ),
        (
            3usize,
            "Five TUs with the largest wall-time overhead for (extra) `-fkiln-written-ref-keys -fkiln-dump-written-refs` vs (i) plain:",
            "keys+dump",
        ),
    ] {
        println!("\n{title}\n");
        println!(
            "| TU | plain wall (ms) | {col_name} wall (ms) | wall delta | plain peak RSS (MiB) | {col_name} peak RSS (MiB) | RSS delta |"
        );
        println!("|---|---:|---:|---:|---:|---:|---:|");
        let mut order: Vec<usize> = (0..rels.len()).collect();
        order.sort_by(|&a, &b| {
            let da = best[a][mode_idx].0 - best[a][0].0;
            let db = best[b][mode_idx].0 - best[b][0].0;
            db.total_cmp(&da)
        });
        for idx in order.into_iter().take(5) {
            let plain_wall_ms = best[idx][0].0 * 1000.0;
            let mode_wall_ms = best[idx][mode_idx].0 * 1000.0;
            let wall_delta_ms = mode_wall_ms - plain_wall_ms;
            let wall_delta_pct =
                if plain_wall_ms > 0.0 { wall_delta_ms / plain_wall_ms * 100.0 } else { 0.0 };
            let plain_rss_mib = kb_to_mib(best[idx][0].2);
            let mode_rss_mib = kb_to_mib(best[idx][mode_idx].2);
            let rss_delta_mib = mode_rss_mib - plain_rss_mib;
            let rss_delta_pct =
                if plain_rss_mib > 0.0 { rss_delta_mib / plain_rss_mib * 100.0 } else { 0.0 };
            println!(
                "| `{}` | {:.1} | {:.1} | {:+.1} ms ({:+.1}%) | {:.1} | {:.1} | {:+.1} MiB ({:+.1}%) |",
                rels[idx],
                plain_wall_ms,
                mode_wall_ms,
                wall_delta_ms,
                wall_delta_pct,
                plain_rss_mib,
                mode_rss_mib,
                rss_delta_mib,
                rss_delta_pct
            );
        }
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WP-5087: the nested-place and operand-row lines sum per file, round
    /// trip, and a cycle, a dead chain end or an unattributed row fails
    /// every run.
    #[test]
    fn census_nested_place_and_operand_rows() {
        let raw = "\
census-nested-place construct=4 reason=1 cycle=0 dead=0
census-operand-rows made=2 unkeyed=1 unattributed=0
census-nested-place construct=1 reason=0 cycle=0 dead=0
";
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest(raw);
        assert_eq!(rep.nested_place, [5, 1, 0, 0]);
        assert_eq!(rep.operand_rows, [2, 1, 0]);
        let text = rep.format_text();
        assert!(text.contains("nested-place: construct=5 reason=1 cycle=0 dead=0\n"), "{text}");
        assert!(text.contains("operand-rows: made=2 unkeyed=1 unattributed=0\n"), "{text}");
        let back = CensusReport::parse_text(&text).expect("parse");
        assert_eq!(back, rep);
        assert!(back.check_regressions(&rep, "test").is_empty());
        assert!(unattributed_nested_errs("test", &rep).is_empty());
        let mut bad = rep.clone();
        bad.nested_place[2] = 1;
        bad.nested_place[3] = 2;
        bad.operand_rows[2] = 3;
        let errs = unattributed_nested_errs("test", &bad);
        assert_eq!(errs.len(), 3, "{errs:?}");
        assert!(errs[2].contains("3 `operand-rows unattributed`"), "{errs:?}");
        assert_eq!(UnsweptRatchet::check_gates_only("test", &bad).len(), 3);
        assert!(CensusReport::parse_text("nested-place: construct=1 loop=2\n").is_err());
    }

    /// WP-5127: the discarded-only counts are summed, printed, parsed
    /// back and never fail `--check`.
    #[test]
    fn census_discarded_only_counts() {
        let raw = "\
census-discarded-only-keys 3
census-discarded-only-roots 4
census-discarded-only-more 1
census-discarded-only-unplaced 0
census-discarded-only-keys 2
census-discarded-only-roots 2
";
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest(raw);
        assert_eq!(rep.discarded_only, [5, 6, 1, 0]);
        let text = rep.format_text();
        assert!(text.contains("discarded-only: keys=5 roots=6 more=1 unplaced=0\n"), "{text}");
        let back = CensusReport::parse_text(&text).expect("parse");
        assert_eq!(back, rep);
        let mut more = rep.clone();
        more.discarded_only = [9, 9, 9, 9];
        assert!(more.check_regressions(&rep, "test").is_empty());
        assert!(!CensusReport::default().format_text().contains("discarded-only"));
    }

    /// WP-5087: `unkeyed` operand rows and nested keys ending at a `reason`
    /// are ratcheted like the unaccounted cells: a rise over the baseline
    /// fails `census --check`, a fall or a change of the other fields does
    /// not.
    #[test]
    fn census_ratchets_unkeyed_rows_and_reason_ends() {
        let rep = CensusReport {
            files: 1,
            nested_place: [5, 2, 0, 0],
            operand_rows: [7, 3, 0],
            ..Default::default()
        };
        assert!(rep.check_regressions(&rep, "test").is_empty());
        let mut lower = rep.clone();
        lower.operand_rows[1] = 2;
        let errs = rep.check_regressions(&lower, "test");
        assert_eq!(errs, ["test: operand-rows unkeyed rose from 2 to 3"]);
        lower.nested_place[1] = 1;
        let errs = rep.check_regressions(&lower, "test");
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs[1].contains("nested-place reason rose from 1 to 2"), "{errs:?}");
        let mut fewer = rep.clone();
        fewer.operand_rows = [9, 1, 0];
        fewer.nested_place = [9, 0, 0, 0];
        assert!(fewer.check_regressions(&rep, "test").is_empty());
    }

    #[test]
    fn census_ingest_format_parse_and_regression_check() {
        let raw = "\
census kind=partial complete=1 no_account=0 unaccounted=0 foreign=0 expanded=0 not_reached=1 misses=0 reach_short=0 unlinked_alias=0 unlinked_sat=0 unlinked_default=0 silent=- ttp_head=- nttp_type=- reach_short_roles=-
census kind=partial complete=0 no_account=0 unaccounted=3 foreign=1 expanded=0 not_reached=0 misses=1 reach_short=0 unlinked_alias=1 unlinked_sat=0 unlinked_default=0 silent=designator:1 ttp_head=- nttp_type=- reach_short_roles=-
census kind=alias rows=1 failed=1 rejected=0 diverged=0 after_failure=2 unlinked_attempt=1
census kind=deduce rows=2 failed=0 rejected=1 diverged=1 after_failure=0 unlinked_attempt=0
census-spec-misses 3
census-spec-miss-frame instantiation 1
census-spec-miss-frame discarded-no-key 2
census-spec-miss count=1 frame=instantiation template=ns::Foo
census-spec-miss count=2 frame=discarded-no-key template=ns::Foo
census-spec-misses 2
census-spec-miss-frame committed-repeat 1
census-spec-miss-frame discarded-no-key 1
census-spec-miss count=1 frame=committed-repeat template=ns::operator<<
census-spec-miss count=1 frame=discarded-no-key template=ns::operator<<
census-leaf kind=partial unaccounted=2 no_account=1 template=ns::Bar
census-diverged kind=deduce count=1 template=ns::Baz
census-withheld-run 4
census-inert-key-commits 2
census-dependent-no-account-commits 1
census-failed-run-no-remark 3
census-shadow-repeat-mismatches 1
";
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest(raw);
        assert_eq!(rep.spec_misses, 5);
        assert_eq!(rep.spec_misses_by_frame.get("instantiation").copied(), Some(1));
        assert_eq!(rep.spec_misses_by_frame.get("committed-repeat").copied(), Some(1));
        assert_eq!(rep.spec_misses_by_frame.get("discarded-no-key").copied(), Some(3));
        assert_eq!(rep.shadow_repeat_mismatches, 1);
        assert_eq!(rep.withheld_runs, 4);
        assert_eq!(rep.inert_key_commits, 2);
        assert_eq!(rep.dependent_no_account_commits, 1);
        assert_eq!(rep.failed_run_no_remark, 3);
        assert_eq!(
            rep.spec_misses_by_template[&("ns::Foo".to_owned(), "instantiation".to_owned())],
            SpecMissGroup { misses: 1, tus: 1 }
        );
        assert_eq!(
            rep.spec_misses_by_template[&("ns::Foo".to_owned(), "discarded-no-key".to_owned())],
            SpecMissGroup { misses: 2, tus: 1 }
        );
        assert_eq!(
            rep.spec_misses_by_template
                [&("ns::operator<<".to_owned(), "committed-repeat".to_owned())],
            SpecMissGroup { misses: 1, tus: 1 }
        );
        assert_eq!(
            rep.spec_misses_by_template
                [&("ns::operator<<".to_owned(), "discarded-no-key".to_owned())],
            SpecMissGroup { misses: 1, tus: 1 }
        );
        assert_eq!(
            rep.unaccounted_leaves[&("partial".to_owned(), "ns::Bar".to_owned())],
            LeafStats { unaccounted: 2, no_account: 1, tus: 1 }
        );
        assert_eq!(
            rep.diverged_keys[&("deduce".to_owned(), "ns::Baz".to_owned())],
            DivergedStats { keys: 1, tus: 1 }
        );
        assert_eq!(rep.kinds["alias"].failed, 1);
        assert_eq!(rep.kinds["alias"].not_reached_after_failure, 2);
        assert_eq!(rep.kinds["alias"].reason_deleg_attempt, 1);
        assert_eq!(rep.kinds["deduce"].rejected, 1);
        assert_eq!(rep.kinds["deduce"].diverged, 1);
        let text = rep.format_text();
        let back = CensusReport::parse_text(&text).expect("parse");
        assert_eq!(back, rep);
        assert!(back.check_regressions(&rep, "test").is_empty());

        let mut worse = rep.clone();
        worse.kinds.get_mut("partial").unwrap().reason_silent += 1;
        let regs = worse.check_regressions(&rep, "test");
        assert_eq!(regs.len(), 1);
        assert!(regs[0].contains("silent rose from 1 to 2"));

        let mut worse_shadow = rep.clone();
        worse_shadow.shadow_repeat_mismatches += 1;
        let sregs = worse_shadow.check_regressions(&rep, "test");
        assert_eq!(sregs.len(), 1);
        assert!(sregs[0].contains("shadow-repeat-mismatches rose from 1 to 2"));

        // Report-only WP-4666 / leaf / per-template diverged fields do not gate.
        let mut report_only = rep.clone();
        report_only.withheld_runs += 5;
        report_only.inert_key_commits += 5;
        report_only.dependent_no_account_commits += 5;
        report_only.failed_run_no_remark += 5;
        report_only
            .unaccounted_leaves
            .get_mut(&("partial".to_owned(), "ns::Bar".to_owned()))
            .unwrap()
            .unaccounted += 5;
        report_only
            .diverged_keys
            .get_mut(&("deduce".to_owned(), "ns::Baz".to_owned()))
            .unwrap()
            .keys += 5;
        assert!(report_only.check_regressions(&rep, "test").is_empty());
    }

    #[test]
    fn spec_miss_rise_gate_checks_both_template_and_frame_and_allows_decrease() {
        let tu1 = "\
census-spec-misses 2
census-spec-miss-frame discarded-no-key 2
census-spec-miss count=2 frame=discarded-no-key template=llvm::Foo
";
        let tu2 = "\
census-spec-misses 3
census-spec-miss-frame discarded-no-key 1
census-spec-miss-frame keyless-frame 2
census-spec-miss count=1 frame=discarded-no-key template=llvm::Foo
census-spec-miss count=2 frame=keyless-frame template=llvm::Bar
";
        let mut base = CensusReport { files: 2, ..Default::default() };
        base.ingest(tu1);
        base.ingest(tu2);
        assert_eq!(base.spec_misses, 5);
        assert_eq!(base.spec_misses_by_frame.get("discarded-no-key").copied(), Some(3));
        assert_eq!(base.spec_misses_by_frame.get("keyless-frame").copied(), Some(2));
        assert_eq!(
            base.spec_misses_by_template[&("llvm::Foo".to_owned(), "discarded-no-key".to_owned())],
            SpecMissGroup { misses: 3, tus: 2 }
        );
        let parsed = CensusReport::parse_text(&base.format_text()).expect("parse");
        assert_eq!(parsed, base);

        // Unchanged passes.
        assert!(base.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Decreased passes.
        let mut better = base.clone();
        better.spec_misses = 3;
        *better.spec_misses_by_frame.get_mut("discarded-no-key").unwrap() = 1;
        better
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "discarded-no-key".to_owned()))
            .unwrap()
            .misses = 1;
        assert!(better.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Refining a non-gated frame to another non-gated frame without raising
        // template counts passes.
        let mut refined = base.clone();
        let foo = refined
            .spec_misses_by_template
            .remove(&("llvm::Foo".to_owned(), "discarded-no-key".to_owned()))
            .unwrap();
        refined
            .spec_misses_by_template
            .insert(("llvm::Foo".to_owned(), "committed-repeat".to_owned()), foo);
        refined.spec_misses_by_frame.remove("discarded-no-key");
        refined.spec_misses_by_frame.insert("committed-repeat".to_owned(), 3);
        assert!(refined.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Per-frame gate catches a rise in `instantiation` even when per-template
        // totals stay flat.
        let mut rose_frame = base.clone();
        *rose_frame.spec_misses_by_frame.get_mut("discarded-no-key").unwrap() -= 1;
        rose_frame.spec_misses_by_frame.insert("instantiation".to_owned(), 1);
        rose_frame
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "discarded-no-key".to_owned()))
            .unwrap()
            .misses -= 1;
        rose_frame.spec_misses_by_template.insert(
            ("llvm::Foo".to_owned(), "instantiation".to_owned()),
            SpecMissGroup { misses: 1, tus: 1 },
        );
        let fregs = rose_frame.check_regressions(&base, "llvm-support-cxx17");
        assert_eq!(fregs.len(), 1);
        assert!(
            fregs[0].contains("spec-miss frame `instantiation` rose from 0 to 1"),
            "unexpected error: {fregs:?}"
        );

        // Existing template rising fails and names the template.
        let mut rose_existing = base.clone();
        rose_existing.spec_misses += 1;
        *rose_existing.spec_misses_by_frame.get_mut("discarded-no-key").unwrap() += 1;
        rose_existing
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "discarded-no-key".to_owned()))
            .unwrap()
            .misses += 1;
        let regs = rose_existing.check_regressions(&base, "llvm-support-cxx17");
        assert_eq!(regs.len(), 1);
        assert!(
            regs[0].contains("llvm::Foo") && regs[0].contains("rose from 3 to 4"),
            "unexpected error: {regs:?}"
        );

        // New template rising from 0 fails and names it even if total did not rise,
        // and also reports a gated frame rise (`unknown`) when both occur.
        let mut rose_new = base.clone();
        *rose_new.spec_misses_by_frame.get_mut("discarded-no-key").unwrap() -= 1;
        rose_new.spec_misses_by_frame.insert("unknown".to_owned(), 1);
        rose_new
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "discarded-no-key".to_owned()))
            .unwrap()
            .misses -= 1;
        rose_new.spec_misses_by_template.insert(
            ("llvm::NewMiss".to_owned(), "unknown".to_owned()),
            SpecMissGroup { misses: 1, tus: 1 },
        );
        let nregs = rose_new.check_regressions(&base, "conformance-written-refs");
        assert_eq!(nregs.len(), 2);
        assert!(
            nregs.iter().any(|e| e.contains("llvm::NewMiss") && e.contains("rose from 0 to 1")),
            "missing template regression: {nregs:?}"
        );
        assert!(
            nregs.iter().any(|e| e.contains("spec-miss frame `unknown` rose from 0 to 1")),
            "missing frame regression: {nregs:?}"
        );
    }

    #[test]
    fn llvm_support_path_resolution_compat_flag_and_time_parser() {
        // Unset env vars: skips cleanly when not required, fails when required.
        assert_eq!(resolve_llvm_support_paths(None, None, false).unwrap(), None);
        let err = resolve_llvm_support_paths(None, None, true).unwrap_err();
        assert!(err.contains("KILN_LLVM19_SRC") && err.contains("KILN_REQUIRE_LLVM19_TREE"));
        assert!(!err.contains("llvm-19"), "unexpected default path in error: {err}");

        // Nonexistent paths: skips cleanly when not required, fails when required.
        let missing = OsStr::new("/nonexistent/llvm-19");
        assert_eq!(resolve_llvm_support_paths(Some(missing), Some(missing), false).unwrap(), None);
        assert!(resolve_llvm_support_paths(Some(missing), Some(missing), true).is_err());

        // Corpus flags must always pin `-fclang-compat=19` for both C++ and C TUs.
        let cpp_flags = llvm_support_flags(
            Path::new("src"),
            Path::new("bld"),
            "llvm/lib/Support/APInt.cpp",
            "c++17",
        );
        assert!(cpp_flags.iter().any(|f| f == "-fclang-compat=19"), "{cpp_flags:?}");
        assert!(cpp_flags.iter().any(|f| f == "-std=c++17"), "{cpp_flags:?}");
        let c_flags = llvm_support_flags(
            Path::new("src"),
            Path::new("bld"),
            "llvm/lib/Support/BLAKE3/blake3.c",
            "c++17",
        );
        assert!(c_flags.iter().any(|f| f == "-fclang-compat=19"), "{c_flags:?}");
        assert!(c_flags.iter().any(|f| f == "-DBLAKE3_NO_AVX2"), "{c_flags:?}");

        assert_eq!(parse_time_output("0.42 65536\n"), Some((0.42, 65536)));
        assert_eq!(parse_time_output("malformed"), None);

        // Mode (iii) matches the census-dump measurement; full text dump is extra.
        assert!(COST_MODES[2].0.contains("(iii)") && COST_MODES[2].0.contains("census"));
        assert!(COST_MODES[3].0.contains("(extra)") && COST_MODES[3].0.contains("written-refs"));

        // `run_cost_once` enforces `--timeout` on a hung child process.
        #[cfg(unix)]
        if Path::new(process::RssProbe::GNU_TIME).is_file() {
            use std::os::unix::fs::PermissionsExt as _;
            let dir =
                std::env::temp_dir().join(format!("kiln-cost-timeout-test-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let fake = dir.join("hang.sh");
            std::fs::write(&fake, "#!/bin/sh\nsleep 10\n").unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
            let tf = dir.join("time.txt");
            let err = run_cost_once(
                &fake,
                Path::new("dummy.cpp"),
                &[],
                &[],
                &tf,
                Duration::from_millis(100),
            )
            .err()
            .expect("expected timeout error");
            let _ = std::fs::remove_dir_all(&dir);
            assert!(err.contains("timed out"), "unexpected error: {err}");
        }
    }

    #[test]
    fn unswept_ratchet_enforces_ceilings_unlisted_and_zero_removal() {
        let mut rep = CensusReport::default();
        rep.ingest(
            "census-place-incomplete unswept:spec-replay 17\n\
             census-place-incomplete unswept:hook 2\n\
             census-place-incomplete unrecorded-selection 729\n\
             census-subst-place-incomplete alias unswept:spec-replay 5\n\
             census-subst-place-incomplete default class-definition 3\n\
             census-written-rows-under-declared-performer 58\n",
        );
        assert_eq!(rep.place_incomplete_by_reason.get("unswept:spec-replay"), Some(&17));
        // Other key kinds (WP-4981) are counted apart, outside the ratchet.
        assert_eq!(rep.subst_place_incomplete.get("alias unswept:spec-replay"), Some(&5));
        assert_eq!(rep.subst_place_incomplete.get("default class-definition"), Some(&3));
        assert_eq!(rep.place_incomplete_by_reason.get("class-definition"), None);
        assert_eq!(rep.place_incomplete_by_reason.get("unswept:hook"), Some(&2));
        assert_eq!(rep.place_incomplete_by_reason.get("unrecorded-selection"), Some(&729));
        assert_eq!(rep.written_rows_under_declared_performer, 58);

        // format_text / parse_text round-trip preserves place-incomplete and declared-performer count.
        let parsed_rep = CensusReport::parse_text(&rep.format_text()).expect("round-trip");
        assert_eq!(parsed_rep.place_incomplete_by_reason, rep.place_incomplete_by_reason);
        assert_eq!(parsed_rep.written_rows_under_declared_performer, 58);

        let mut ratchet = UnsweptRatchet::default();
        ratchet.update_suite("libstdcxx-cxx23", &rep);
        let serialized = ratchet.format_text();
        assert!(
            !serialized.contains("unswept:type-head"),
            "zero kinds must be omitted:\n{serialized}"
        );
        assert!(
            !serialized.contains("unswept:ambient"),
            "zero kinds must be omitted:\n{serialized}"
        );
        let parsed = UnsweptRatchet::parse_text(&serialized).expect("parse ratchet");
        assert_eq!(parsed, ratchet);
        assert!(parsed.check_suite("libstdcxx-cxx23", &rep).is_empty());

        // Count falling is allowed.
        let mut lower = rep.clone();
        lower.place_incomplete_by_reason.insert("unswept:spec-replay".to_owned(), 10);
        assert!(parsed.check_suite("libstdcxx-cxx23", &lower).is_empty());

        // Listed count rising fails.
        let mut rose = rep.clone();
        rose.place_incomplete_by_reason.insert("unswept:spec-replay".to_owned(), 18);
        let errs = parsed.check_suite("libstdcxx-cxx23", &rose);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("unswept:spec-replay") && errs[0].contains("rose from 17 to 18"));

        // Unlisted kind appearing (> 0) fails.
        let mut unlisted = rep.clone();
        unlisted.place_incomplete_by_reason.insert("unswept:type-head".to_owned(), 1);
        let uerrs = parsed.check_suite("libstdcxx-cxx23", &unlisted);
        assert_eq!(uerrs.len(), 1);
        assert!(uerrs[0].contains("unlisted") && uerrs[0].contains("unswept:type-head"));

        // Any `unplaced` count > 0 fails.
        let mut unplaced = rep.clone();
        unplaced.place_incomplete_by_reason.insert("unplaced".to_owned(), 1);
        let perrs = parsed.check_suite("libstdcxx-cxx23", &unplaced);
        assert_eq!(perrs.len(), 1);
        assert!(perrs[0].contains("unplaced"));

        // Listed kind reaching 0 fails (must be removed from ratchet).
        let mut reached_zero = rep.clone();
        reached_zero.place_incomplete_by_reason.remove("unswept:hook");
        let zerrs = parsed.check_suite("libstdcxx-cxx23", &reached_zero);
        assert_eq!(zerrs.len(), 1);
        assert!(zerrs[0].contains("unswept:hook") && zerrs[0].contains("reached 0"));

        // Zero entry in ratchet file is rejected on parse.
        let zero_err = UnsweptRatchet::parse_text("[libstdcxx-cxx23]\nunswept:hook = 0\n")
            .expect_err("zero entry must fail");
        assert!(zero_err.contains("remove kinds that have reached zero"));
    }

    /// Per-test counts `{reason: n}` from census lines, as the sweep records them.
    fn census_of(lines: &str) -> BTreeMap<String, u64> {
        let mut rep = CensusReport::default();
        rep.ingest(lines);
        ratcheted_counts(&rep)
    }

    /// WP-4965: twelve conformance tests swept in six round-robin shards, as
    /// hosted CI runs them. A +1 in one kind of one test fails the per-test
    /// check in exactly the shard that runs the test; the unsharded run
    /// fails it too. The shards together check every test once.
    #[test]
    fn keys_sweep_per_test_catches_a_rise_in_any_one_shard() {
        let names: Vec<String> =
            (0..12).map(|i| format!("tests/conformance/d/t{i:02}.cpp")).collect();
        let mut baseline = PerTestCounts::new();
        for (i, name) in names.iter().enumerate() {
            let counts = census_of(&format!(
                "census-place-incomplete unrecorded-selection {}\n\
                 census-place-incomplete unswept:spec-replay {}\n\
                 census-place-incomplete const-eval 3\n",
                10 + i,
                i % 2
            ));
            baseline.insert(name.clone(), counts);
        }
        // Ceilings recorded from the baseline run (`--update`).
        let mut ratchet = KeysSweepPerTest::default();
        ratchet.update("aarch64", &baseline, |_| true);
        let text = ratchet.format_text();
        assert!(!text.contains("const-eval"), "only ratcheted reasons are recorded:\n{text}");
        assert!(!text.contains("t00.cpp unrecorded-selection=10 unswept"), "zeros are omitted");
        let ratchet = KeysSweepPerTest::parse_text(&text).expect("round-trip");

        let shard_of = |counts: &PerTestCounts, k: usize| -> PerTestCounts {
            let shard = crate::test::Shard { index: k, count: 6 };
            let names: Vec<&String> = counts.keys().collect();
            shard.select(names).into_iter().map(|n| (n.clone(), counts[n].clone())).collect()
        };
        for k in 1..=6 {
            let v = ratchet.check("aarch64", &shard_of(&baseline, k)).expect("section");
            assert_eq!((v.tests, v.rises, v.loose), (2, 0, 0));
            assert!(v.errs.is_empty());
        }

        for reason in ["unrecorded-selection", "unswept:spec-replay", "unswept:hook"] {
            for victim in [0, 5, 11] {
                let mut rose = baseline.clone();
                *rose.get_mut(&names[victim]).unwrap().entry(reason.to_owned()).or_default() += 1;
                let mut failing = Vec::new();
                for k in 1..=6 {
                    let shard = shard_of(&rose, k);
                    let v = ratchet.check("aarch64", &shard).expect("section");
                    if !v.errs.is_empty() {
                        assert_eq!(v.rises, 1);
                        assert_eq!(v.paste.len(), 1);
                        assert!(v.paste[0].starts_with(&format!("{} ", names[victim])));
                        assert!(v.errs[0].contains(&names[victim]) && v.errs[0].contains(reason));
                        failing.push(k);
                    }
                }
                assert_eq!(failing, vec![victim % 6 + 1], "+1 in `{reason}` of test {victim}");
                assert_eq!(ratchet.check("aarch64", &rose).expect("section").rises, 1);
            }
        }

        // A fall passes and is reported with the line to lower (WP-6400);
        // a test whose counts are all gone loses its line. A new test with
        // counts fails.
        let mut fell = baseline.clone();
        fell.get_mut(&names[3]).unwrap().insert("unrecorded-selection".to_owned(), 1);
        fell.get_mut(&names[4]).unwrap().clear();
        let v = ratchet.check("aarch64", &fell).expect("section");
        assert_eq!((v.rises, v.loose, v.loose_keys), (0, 2, 12 + 14));
        assert!(v.errs.is_empty() && v.paste.is_empty());
        assert_eq!(
            v.lower,
            vec![
                "tests/conformance/d/t03.cpp unswept:spec-replay=1 unrecorded-selection=1"
                    .to_owned(),
                "tests/conformance/d/t04.cpp (remove the line: every count is 0)".to_owned(),
            ]
        );
        let mut new_test = PerTestCounts::new();
        new_test.insert(
            "tests/conformance/d/new.cpp".to_owned(),
            census_of("census-place-incomplete unswept:hook 1\n"),
        );
        let v = ratchet.check("aarch64", &new_test).expect("section");
        assert_eq!(v.rises, 1);
        assert!(v.errs[0].contains("rose from 0 to 1"));
        // The failure prints the line to paste, in canonical form: a new
        // test's line, and a risen test's full current counts (every
        // ratcheted reason, the ones that did not rise too).
        assert_eq!(v.paste, vec!["tests/conformance/d/new.cpp unswept:hook=1".to_owned()]);
        let mut rose = baseline.clone();
        *rose.get_mut(&names[5]).unwrap().get_mut("unrecorded-selection").unwrap() += 1;
        let v = ratchet.check("aarch64", &rose).expect("section");
        assert_eq!(
            v.paste,
            vec![
                "tests/conformance/d/t05.cpp unswept:spec-replay=1 unrecorded-selection=16"
                    .to_owned()
            ]
        );
        // Pasted over the old line, it is the line --update writes.
        let mut recorded = ratchet.clone();
        recorded.update("aarch64", &rose, |_| false);
        assert!(recorded.format_text().contains(&format!("\n{}\n", v.paste[0])));
        assert!(ratchet.check("aarch64", &baseline).expect("section").paste.is_empty());
        // Another architecture without a section is not checked.
        assert!(ratchet.check("x86_64", &baseline).is_none());
    }

    #[test]
    fn keys_sweep_per_test_update_parse_and_caps() {
        let a = "tests/conformance/a.cpp".to_owned();
        let b = "tests/conformance/b.cpp".to_owned();
        let mut obs = PerTestCounts::new();
        obs.insert(a.clone(), census_of("census-place-incomplete unswept:hook 2\n"));
        obs.insert(b.clone(), census_of("census-place-incomplete unrecorded-selection 4\n"));
        let mut r = KeysSweepPerTest::default();
        r.update("aarch64", &obs, |_| true);
        // A partial update leaves the tests it did not sweep alone; a swept
        // test whose counts reached zero is dropped.
        let mut only_a = PerTestCounts::new();
        only_a.insert(a.clone(), BTreeMap::new());
        let mut partial = r.clone();
        partial.update("aarch64", &only_a, |_| false);
        assert_eq!(partial.arches["aarch64"].keys().collect::<Vec<_>>(), vec![&b]);
        // A full update prunes the unswept tests the predicate names.
        let mut full = r.clone();
        full.update("aarch64", &PerTestCounts::new(), |t| t == a);
        assert_eq!(full.arches["aarch64"].keys().collect::<Vec<_>>(), vec![&b]);
        // Another architecture's section is untouched.
        let mut two = r.clone();
        two.update("x86_64", &only_a, |_| true);
        assert_eq!(two.arches["aarch64"], r.arches["aarch64"]);
        assert!(two.arches["x86_64"].is_empty());
        assert_eq!(KeysSweepPerTest::parse_text(&two.format_text()).expect("parse"), two);

        // One sorted line per test; each section is sorted on its own.
        let sorted = "[aarch64]\nu.cpp unswept:hook=1\n[x86_64]\nt.cpp unswept:hook=1\n";
        assert_eq!(KeysSweepPerTest::parse_text(sorted).expect("sorted").arches.len(), 2);
        for (bad, why) in [
            ("t.cpp unswept:hook=1\n", "outside an [arch] section"),
            ("[aarch64]\nt.cpp unswept:hook=0\n", "remove zero counts"),
            ("[aarch64]\nt.cpp const-eval=1\n", "unknown ratcheted reason"),
            ("[aarch64]\nt.cpp unswept:hook\n", "expected `reason=count`"),
            ("[aarch64]\nt.cpp\n", "lists no counts"),
            ("[aarch64]\nt.cpp unswept:hook=1\nt.cpp unswept:hook=1\n", "listed twice"),
            ("[aarch64]\nu.cpp unswept:hook=1\nt.cpp unswept:hook=1\n", "out of order"),
            ("[aarch64]\n[aarch64]\n", "repeated section"),
        ] {
            let e = KeysSweepPerTest::parse_text(bad).expect_err(bad);
            assert!(e.contains(why), "{bad:?}: {e}");
        }

        // Many rises: the list is capped and the rest summarized.
        let mut many = PerTestCounts::new();
        for i in 0..(PER_TEST_ERRS_SHOWN + 5) {
            many.insert(
                format!("tests/conformance/m{i:03}.cpp"),
                census_of("census-place-incomplete unswept:ambient 1\n"),
            );
        }
        let v = r.check("aarch64", &many).expect("section");
        assert_eq!(v.rises, PER_TEST_ERRS_SHOWN + 5);
        assert_eq!(v.errs.len(), PER_TEST_ERRS_SHOWN + 1);
        assert!(v.errs.last().unwrap().contains("and 5 more"));
        assert_eq!(v.paste.len(), PER_TEST_ERRS_SHOWN + 1);
        assert_eq!(v.paste[0], "tests/conformance/m000.cpp unswept:ambient=1");
        assert_eq!(
            v.paste.last().unwrap(),
            "... and 5 more test(s); record them all with a full --update run"
        );
    }

    /// The committed per-test file parses, has a section for both CI
    /// architectures (WP-6400: without one, that lane checks nothing), names
    /// only tests that exist, and is in `--update`'s canonical form.
    #[test]
    fn committed_keys_sweep_per_test_file_is_canonical() {
        let root = repo_root();
        let path = KeysSweepPerTest::path(&root);
        let text = std::fs::read_to_string(&path).expect("read per-test ratchet");
        let parsed = KeysSweepPerTest::parse_text(&text).expect("parse per-test ratchet");
        for arch in ["aarch64", "x86_64"] {
            let tests = parsed.arches.get(arch).unwrap_or_else(|| panic!("no [{arch}] section"));
            assert!(!tests.is_empty(), "[{arch}] is empty");
            // A shard cannot see that a listed test is gone.
            for test in tests.keys() {
                assert!(root.join(test).is_file(), "[{arch}] lists {test}, which does not exist");
            }
        }
        assert_eq!(parsed.format_text(), text, "{} is not in canonical form", path.display());
    }

    /// WP-6400: the keys sweep has no suite ceilings. A section for it, bare
    /// or per architecture, is rejected and names the file that holds its
    /// ceilings, so a merge cannot bring one back that nothing checks; the
    /// gates without a ceiling still apply to any part of the sweep.
    #[test]
    fn keys_sweep_has_no_suite_ceilings() {
        for name in ["conformance-keys-sweep", "conformance-keys-sweep x86_64"] {
            let e = UnsweptRatchet::parse_text(&format!("[{name}]\nunswept:hook = 2\n"))
                .expect_err("a keys-sweep section is rejected");
            assert!(
                e.contains(&format!("[{name}]")) && e.contains(KEYS_SWEEP_PER_TEST_FILE),
                "{e}"
            );
        }
        let path = repo_root().join("tests/written_refs_census").join(UNSWEPT_RATCHET_FILE);
        let text = std::fs::read_to_string(&path).expect("read suite ratchet");
        let suites = UnsweptRatchet::parse_text(&text).expect("the committed file has none");
        assert!(suites.suites.contains_key("conformance-written-refs"));

        let mut good = CensusReport::default();
        good.ingest("census-place-incomplete unrecorded-selection 50622\n");
        assert!(UnsweptRatchet::check_gates_only("sweep", &good).is_empty());
        let mut bad = CensusReport::default();
        bad.ingest(
            "census-place-incomplete unplaced 1\n\
             census-place-incomplete unswept:mystery 2\n",
        );
        let gates = UnsweptRatchet::check_gates_only("sweep", &bad);
        assert_eq!(gates.len(), 2, "{gates:?}");
        assert!(gates[0].contains("1 `unplaced` key(s)"));
        assert!(gates[1].contains("unknown unswept reason `unswept:mystery`"));

        // WP-6250: the reasons no test's line lists are gates as well.
        let committed = KeysSweepPerTest::load(&repo_root()).expect("committed per-test file");
        for reason in UNLISTED_UNSWEPT_REASONS {
            for (test, counts) in committed.arches.values().flatten() {
                assert!(!counts.contains_key(reason), "{test} lists {reason}");
            }
            let mut one = CensusReport::default();
            one.place_incomplete_by_reason.insert(reason.to_owned(), 1);
            let errs = UnsweptRatchet::check_gates_only("sweep", &one);
            assert_eq!(errs, [format!("sweep: observed 1 `{reason}` key(s) (must be 0)")]);
        }
    }

    /// WP-6400: a failure on a host without CI's headers names each header
    /// set that is missing and what was found instead; with CI's three sets
    /// it names nothing.
    #[test]
    fn sweep_headers_name_the_missing_set() {
        let ci = SweepHeaders {
            libcxx: Some(190_107),
            libstdcxx: Some(14),
            gcc: Some("g++ (GCC) 16.1.0".to_owned()),
        };
        assert!(ci.missing().is_empty(), "{:?}", ci.missing());
        let libcxx = SweepHeaders { libcxx: Some(220_108), ..ci.clone() }.missing();
        assert_eq!(libcxx.len(), 1);
        assert!(libcxx[0].contains("missing header set: libc++ 19"), "{libcxx:?}");
        assert!(libcxx[0].ends_with("found: libc++ 22"), "{libcxx:?}");
        let gcc = SweepHeaders { gcc: Some("g++ (Debian) 15.2.0".to_owned()), ..ci }.missing();
        assert_eq!(gcc.len(), 1);
        assert!(gcc[0].contains("GCC 16.1's libstdc++ (KILN_GCC)"), "{gcc:?}");
        let none = SweepHeaders::default().missing();
        assert_eq!(none.len(), 3);
        assert!(none.iter().all(|l| l.ends_with("found: none")), "{none:?}");

        assert_eq!(SweepHeaders::probe_value("\nKILN_SWEEP_PROBE 190107\n"), Some(190_107));
        assert_eq!(SweepHeaders::probe_value("KILN_SWEEP_PROBE _LIBCPP_VERSION\n"), None);
    }

    /// WP-6400: each library is asked for its own macro under its own
    /// `-stdlib`: the fake compiler knows a library's version macro only
    /// there, as a real one does.
    #[cfg(unix)]
    #[test]
    fn sweep_headers_ask_each_library_for_its_version() {
        let dir = std::env::temp_dir().join(format!("xtask-sweep-of-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The shell writes the script, so no child of another test's thread
        // holds it open for writing (ETXTBSY).
        let (text, kiln) = (dir.join("kiln.txt"), dir.join("kiln++"));
        let script = "#!/bin/sh\n\
             [ \"$2 $3\" = '-E -P' ] || exit 1\n\
             case \"$1\" in\n\
             -stdlib=libc++) exec sed '1d; s/_LIBCPP_VERSION/190107/' \"$4\" ;;\n\
             -stdlib=libstdc++) exec sed '1d; s/_GLIBCXX_RELEASE/14/' \"$4\" ;;\n\
             esac\nexit 1\n";
        std::fs::write(&text, script).unwrap();
        let cp = "cp \"$1\" \"$2\" && chmod 755 \"$2\"";
        let made = Command::new("sh").args(["-c", cp, "sh"]).args([&text, &kiln]).status();
        assert!(made.unwrap().success());
        let found = SweepHeaders::of(&kiln, Some("g++ (GCC) 16.1.0"));
        let none = SweepHeaders::of(&dir.join("absent"), None);
        let _ = std::fs::remove_dir_all(&dir);
        let gcc = Some("g++ (GCC) 16.1.0".to_owned());
        assert_eq!(found, SweepHeaders { libcxx: Some(190_107), libstdcxx: Some(14), gcc });
        assert!(found.missing().is_empty());
        assert_eq!(none, SweepHeaders::default());
    }

    /// WP-4965 F2: an unsharded, unfiltered run must sweep every test the
    /// host architecture's section lists; a shard every listed test it
    /// selected, and a test of another shard is not reported (WP-6400). A
    /// listed test the run selected
    /// but did not sweep is reported with its outcome, one it did not
    /// select as gone; an architecture without a section has nothing to
    /// miss; the list is capped.
    #[test]
    fn keys_sweep_per_test_full_run_must_sweep_every_listed_test() {
        let ratchet = KeysSweepPerTest::parse_text(
            "[aarch64]\n\
             tests/conformance/a.cpp unrecorded-selection=1\n\
             tests/conformance/b.cpp unswept:hook=1\n\
             tests/conformance/c.cpp unswept:spec-replay=2\n",
        )
        .expect("parse");
        let swept_all: PerTestCounts = ["a", "b", "c"]
            .iter()
            .map(|t| (format!("tests/conformance/{t}.cpp"), BTreeMap::new()))
            .collect();
        let selected: BTreeMap<String, String> = swept_all
            .keys()
            .map(|t| (t.clone(), "PASS".to_owned()))
            .chain([("tests/conformance/new.cpp".to_owned(), "PASS".to_owned())])
            .collect();
        assert!(ratchet.not_swept("aarch64", &swept_all, &selected, true).is_empty());
        // A test swept with all-zero counts is swept (it may also be new).
        let mut swept_more = swept_all.clone();
        swept_more.insert("tests/conformance/new.cpp".to_owned(), BTreeMap::new());
        assert!(ratchet.not_swept("aarch64", &swept_more, &selected, true).is_empty());

        // b skipped (a tool is missing), c no longer selected.
        let swept: PerTestCounts = swept_all
            .iter()
            .filter(|(t, _)| t.ends_with("/a.cpp"))
            .map(|(t, c)| (t.clone(), c.clone()))
            .collect();
        let mut selected = selected;
        selected.remove("tests/conformance/c.cpp");
        selected.insert(
            "tests/conformance/b.cpp".to_owned(),
            "SKIP (requires %{gcc_toolchain})".to_owned(),
        );
        let errs = ratchet.not_swept("aarch64", &swept, &selected, true);
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert_eq!(
            errs[0],
            "tests/conformance/b.cpp: listed in keys-sweep-per-test.txt [aarch64] but not swept: \
             SKIP (requires %{gcc_toolchain})"
        );
        assert!(errs[1].starts_with("tests/conformance/c.cpp: listed in"), "{}", errs[1]);
        assert!(errs[1].contains("not selected"), "{}", errs[1]);
        // The same results in a shard: b, which it selected, is reported;
        // c is not in its part.
        let errs = ratchet.not_swept("aarch64", &swept, &selected, false);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].starts_with("tests/conformance/b.cpp: listed in"), "{}", errs[0]);
        // Nothing swept at all: every listed test is reported.
        assert_eq!(ratchet.not_swept("aarch64", &PerTestCounts::new(), &selected, true).len(), 3);
        // b now expects an error, is an xfail or is no compile test: the
        // sweep will never count it again, on any host.
        for outcome in [
            "PASS",
            "SKIP (xfail for kiln (`WP-1`, `--written-ref-keys-sweep`))",
            "SKIP (not swept (`expect: pp`, `--written-ref-keys-sweep`))",
        ] {
            selected.insert("tests/conformance/b.cpp".to_owned(), outcome.to_owned());
            let errs = ratchet.not_swept("aarch64", &swept, &selected, false);
            assert_eq!(errs.len(), 1, "{errs:?}");
            assert!(errs[0].contains(outcome) && errs[0].ends_with("delete its line"), "{errs:?}");
        }
        // No section for the host: nothing to check.
        assert!(ratchet.not_swept("x86_64", &PerTestCounts::new(), &selected, true).is_empty());

        // Capped at PER_TEST_ERRS_SHOWN lines plus a summary.
        let mut many = KeysSweepPerTest::default();
        let listed: PerTestCounts = (0..PER_TEST_ERRS_SHOWN + 5)
            .map(|i| {
                (
                    format!("tests/conformance/m{i:03}.cpp"),
                    BTreeMap::from([("unswept:hook".to_owned(), 1)]),
                )
            })
            .collect();
        many.update("aarch64", &listed, |_| true);
        let errs = many.not_swept("aarch64", &PerTestCounts::new(), &BTreeMap::new(), true);
        assert_eq!(errs.len(), PER_TEST_ERRS_SHOWN + 1);
        assert_eq!(errs.last().expect("summary"), "... and 5 more listed test(s) not swept");
    }

    #[test]
    fn extent_charges_ingest_and_round_trip() {
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest("census-extent-charges a=3 b=1 c=0 d=4 e=2 f=0 g=5 h=6 i=1 j=0\n");
        rep.ingest("census-extent-charges a=2 b=0 c=7 d=1 e=0 f=0 g=1 h=2 i=3 j=4\n");
        assert_eq!(rep.extent_charges, [5, 1, 7, 5, 2, 0, 6, 8, 4, 4]);
        let formatted = rep.format_text();
        assert!(
            formatted.contains("extent-charges: a=5 b=1 c=7 d=5 e=2 f=0 g=6 h=8 i=4 j=4\n"),
            "{formatted}"
        );
        let parsed = CensusReport::parse_text(&formatted).expect("parse");
        assert_eq!(parsed.extent_charges, rep.extent_charges);
        assert_eq!(parsed.format_text(), formatted);
    }

    #[test]
    fn late_charges_ingest_and_round_trip() {
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest("census-late-charges 0\n");
        assert!(!rep.format_text().contains("late-charges"), "{}", rep.format_text());
        rep.ingest("census-late-charges 2\n");
        rep.ingest("census-late-charges 1\n");
        assert_eq!(rep.late_charges, 3);
        let formatted = rep.format_text();
        assert!(formatted.contains("late-charges=3\n"), "{formatted}");
        let parsed = CensusReport::parse_text(&formatted).expect("parse");
        assert_eq!(parsed.late_charges, 3);
        assert_eq!(parsed.format_text(), formatted);
        let base = CensusReport { files: 2, ..Default::default() };
        let errs = rep.check_regressions(&base, "t");
        assert!(errs.iter().any(|e| e == "t: late-charges rose from 0 to 3"), "{errs:?}");
        assert!(base.check_regressions(&rep, "t").is_empty());
    }

    #[test]
    fn extent_drops_and_naming_audit_ingest_round_trip_and_ratchet() {
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest(
            "census-extent-drops none=0 blocked=0 repeat=0  by-decl: ns=0 class=0 class-tmpl=0 fn=0 fn-tmpl=0 var=0 var-tmpl=0 alias=0 enum=0 field=0 param=0 concept=0 other=0\n\
             census-naming-audit-misses 0\n",
        );
        assert!(!rep.format_text().contains("extent-drops:"), "{}", rep.format_text());
        assert!(!rep.format_text().contains("naming-audit-misses"), "{}", rep.format_text());
        assert!(unattributed_nested_errs("t", &rep).is_empty());

        rep.ingest(
            "census-extent-drops none=3 blocked=1 repeat=0  by-decl: ns=1 class=0 class-tmpl=1 fn=2 fn-tmpl=0 var=0 var-tmpl=0 alias=0 enum=0 field=0 param=0 concept=0 other=0\n\
             census-extent-drops none=2 blocked=4 repeat=1  by-decl: ns=0 class=1 class-tmpl=0 fn=3 fn-tmpl=1 var=1 var-tmpl=0 alias=1 enum=0 field=0 param=0 concept=0 other=0\n",
        );
        assert_eq!(rep.extent_drop_holders, [5, 5, 1]);
        assert_eq!(rep.extent_drop_decls, [1, 1, 1, 5, 1, 1, 0, 1, 0, 0, 0, 0, 0]);
        let formatted = rep.format_text();
        assert!(
            formatted.contains(
                "extent-drops: none=5 blocked=5 repeat=1  by-decl: ns=1 class=1 class-tmpl=1 fn=5 fn-tmpl=1 var=1 var-tmpl=0 alias=1 enum=0 field=0 param=0 concept=0 other=0\n"
            ),
            "{formatted}"
        );
        let parsed = CensusReport::parse_text(&formatted).expect("parse");
        assert_eq!(parsed.extent_drop_holders, rep.extent_drop_holders);
        assert_eq!(parsed.extent_drop_decls, rep.extent_drop_decls);
        assert_eq!(parsed.format_text(), formatted);

        let mut rose = parsed.clone();
        rose.extent_drop_holders[0] += 1;
        rose.extent_drop_decls[3] += 1;
        let errs = rose.check_regressions(&parsed, "t");
        assert!(errs.iter().any(|e| e == "t: extent-drops none rose from 5 to 6"), "{errs:?}");
        assert!(errs.iter().any(|e| e == "t: extent-drops decl `fn` rose from 5 to 6"), "{errs:?}");
        assert!(parsed.check_regressions(&rose, "t").is_empty());

        let mut bad = parsed.clone();
        bad.ingest("census-naming-audit-misses 2\n");
        assert_eq!(bad.naming_audit_misses, 2);
        let bad_text = bad.format_text();
        assert!(bad_text.contains("naming-audit-misses=2\n"), "{bad_text}");
        let bad_parsed = CensusReport::parse_text(&bad_text).expect("parse bad");
        assert_eq!(bad_parsed.naming_audit_misses, 2);
        assert!(
            unattributed_nested_errs("t", &bad_parsed)
                .iter()
                .any(|e| e.contains("naming-audit-misses"))
        );
    }
}
