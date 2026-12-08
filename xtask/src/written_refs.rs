//! `cargo xtask written-refs census` — measures substitution-key completeness
//! accounts across conformance tests, libstdc++ (`<bits/stdc++.h>`), and libc++
//! umbrella headers (spec/ast.md §18.14, WP-4245 §7.2).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::util::process;
use crate::util::{Profile, build_kiln_with, isolate_caches, repo_root, target_dir};

const USAGE: &str = "\
usage: cargo xtask written-refs census [options] [<input>...]

Compiles inputs with `-fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-ref-census`
and aggregates per-key completeness accounts by kind, role, and reason (WP-4245 §7.2).

  --std <c++20|c++23>    C++ standard (default: c++20 for explicit inputs; both
                         c++20 and c++23 for libstdcxx/libcxx; c++17 for llvm-support)
  --suite <name>         conformance | libstdcxx | libcxx | all | llvm-support
                         (default: all when no explicit <input> is passed;
                         llvm-support is opt-in and skipped if LLVM-19 is absent)
  --compiler <path>      kiln++ binary (default: builds kiln_driver)
  --profile <p>          debug (default), harness or release
  --verify               enable KILN_VERIFY_WRITTEN_REFS=1 during census runs
  --update               write tracked baselines under tests/written_refs_census/
  --check                fail if any unaccounted cell or spec-misses rise above
                         tests/written_refs_census/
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
    pub shadow_repeat_mismatches: u64,
    pub withheld_runs: u64,
    pub inert_key_commits: u64,
    pub dependent_no_account_commits: u64,
    pub failed_run_no_remark: u64,
    pub kinds: BTreeMap<String, KindStats>,
    /// Grouped by `(template, frame)`.
    pub spec_misses_by_template: BTreeMap<(String, String), SpecMissGroup>,
    /// Unaccounted / no-account leaves grouped by `(kind, template family)`.
    pub unaccounted_leaves: BTreeMap<(String, String), LeafStats>,
    /// Diverged keys grouped by `(kind, template family)`.
    pub diverged_keys: BTreeMap<(String, String), DivergedStats>,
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
        if self.shadow_repeat_mismatches != 0 {
            let _ = writeln!(out, "shadow-repeat-mismatches={}", self.shadow_repeat_mismatches);
        }
        let _ = writeln!(out, "withheld-run={}", self.withheld_runs);
        let _ = writeln!(out, "inert-key-commits={}", self.inert_key_commits);
        let _ = writeln!(out, "dependent-no-account-commits={}", self.dependent_no_account_commits);
        let _ = writeln!(out, "failed-run-no-remark={}", self.failed_run_no_remark);
        for (kind, st) in &self.kinds {
            let _ = write!(
                out,
                "kind={kind} keys={} complete={} no-account={} rows={} unkeyed={}",
                st.keys, st.complete, st.no_account, st.rows, st.unkeyed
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
        for (kind, got) in &self.kinds {
            let base = baseline.kinds.get(kind).cloned().unwrap_or_default();
            let pairs = [
                ("no-account", got.no_account, base.no_account),
                ("silent", got.reason_silent, base.reason_silent),
                ("miss", got.reason_miss, base.reason_miss),
                ("delegation:alias", got.reason_deleg_alias, base.reason_deleg_alias),
                ("delegation:sat", got.reason_deleg_sat, base.reason_deleg_sat),
                ("delegation:default", got.reason_deleg_default, base.reason_deleg_default),
                ("delegation:nttp", got.reason_deleg_nttp, base.reason_deleg_nttp),
                ("delegation:attempt", got.reason_deleg_attempt, base.reason_deleg_attempt),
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
        Some("-h" | "--help") | None => {
            eprint!("{USAGE}");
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

    if opts.inputs.is_empty() {
        let suite = opts.suite.as_deref().unwrap_or("all");
        if !matches!(suite, "all" | "conformance" | "libstdcxx" | "libcxx" | "llvm-support") {
            eprintln!("error: unknown --suite `{suite}`\n{USAGE}");
            return ExitCode::FAILURE;
        }
        if suite == "llvm-support" {
            let (llvm_src, llvm_bld) = llvm_support_paths();
            if !llvm_support_available(&llvm_src, &llvm_bld) {
                eprintln!(
                    "skipping llvm-support census: LLVM-19 source ({}) or build ({}) tree not present \
                     (set KILN_LLVM19_SRC and KILN_LLVM19_BUILD)",
                    llvm_src.display(),
                    llvm_bld.display()
                );
                return ExitCode::SUCCESS;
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
        let (llvm_src, llvm_bld) = llvm_support_paths();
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
        }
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

fn llvm_support_paths() -> (PathBuf, PathBuf) {
    let llvm_src = std::env::var_os("KILN_LLVM19_SRC")
        .map_or_else(|| PathBuf::from("/build/llvm-19/llvm"), PathBuf::from);
    let llvm_bld = std::env::var_os("KILN_LLVM19_BUILD")
        .map_or_else(|| PathBuf::from("/build/llvm-19-build"), PathBuf::from);
    (llvm_src, llvm_bld)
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
    let mut flags = Vec::with_capacity(20);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_ingest_format_parse_and_regression_check() {
        let raw = "\
census kind=partial complete=1 no_account=0 unaccounted=0 foreign=0 expanded=0 not_reached=1 misses=0 reach_short=0 unlinked_alias=0 unlinked_sat=0 unlinked_default=0 silent=- ttp_head=- nttp_type=- reach_short_roles=-
census kind=partial complete=0 no_account=0 unaccounted=3 foreign=1 expanded=0 not_reached=0 misses=1 reach_short=0 unlinked_alias=1 unlinked_sat=0 unlinked_default=0 silent=designator:1 ttp_head=- nttp_type=- reach_short_roles=-
census kind=alias rows=1 failed=1 rejected=0 diverged=0 after_failure=2 unlinked_attempt=1
census kind=deduce rows=2 failed=0 rejected=1 diverged=1 after_failure=0 unlinked_attempt=0
census-spec-misses 3
census-spec-misses 2
census-spec-miss count=3 frame=unknown template=ns::Foo
census-spec-miss count=2 frame=unknown template=ns::operator<<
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
        assert_eq!(rep.shadow_repeat_mismatches, 1);
        assert_eq!(rep.withheld_runs, 4);
        assert_eq!(rep.inert_key_commits, 2);
        assert_eq!(rep.dependent_no_account_commits, 1);
        assert_eq!(rep.failed_run_no_remark, 3);
        assert_eq!(
            rep.spec_misses_by_template[&("ns::Foo".to_owned(), "unknown".to_owned())],
            SpecMissGroup { misses: 3, tus: 1 }
        );
        assert_eq!(
            rep.spec_misses_by_template[&("ns::operator<<".to_owned(), "unknown".to_owned())],
            SpecMissGroup { misses: 2, tus: 1 }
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
    fn spec_miss_rise_gate_names_template_and_allows_decrease() {
        let tu1 = "\
census-spec-misses 2
census-spec-miss count=2 frame=unknown template=llvm::Foo
";
        let tu2 = "\
census-spec-misses 3
census-spec-miss count=1 frame=unknown template=llvm::Foo
census-spec-miss count=2 frame=unknown template=llvm::Bar
";
        let mut base = CensusReport { files: 2, ..Default::default() };
        base.ingest(tu1);
        base.ingest(tu2);
        assert_eq!(base.spec_misses, 5);
        assert_eq!(
            base.spec_misses_by_template[&("llvm::Foo".to_owned(), "unknown".to_owned())],
            SpecMissGroup { misses: 3, tus: 2 }
        );
        let parsed = CensusReport::parse_text(&base.format_text()).expect("parse");
        assert_eq!(parsed, base);

        // Unchanged passes.
        assert!(base.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Decreased passes.
        let mut better = base.clone();
        better.spec_misses = 3;
        better
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "unknown".to_owned()))
            .unwrap()
            .misses = 1;
        assert!(better.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Refining `frame=unknown` to a concrete frame without raising misses passes.
        let mut refined = base.clone();
        let foo = refined
            .spec_misses_by_template
            .remove(&("llvm::Foo".to_owned(), "unknown".to_owned()))
            .unwrap();
        refined
            .spec_misses_by_template
            .insert(("llvm::Foo".to_owned(), "deduction".to_owned()), foo);
        assert!(refined.check_regressions(&base, "llvm-support-cxx17").is_empty());

        // Existing template rising fails and names the template.
        let mut rose_existing = base.clone();
        rose_existing.spec_misses += 1;
        rose_existing
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "unknown".to_owned()))
            .unwrap()
            .misses += 1;
        let regs = rose_existing.check_regressions(&base, "llvm-support-cxx17");
        assert_eq!(regs.len(), 1);
        assert!(
            regs[0].contains("llvm::Foo") && regs[0].contains("rose from 3 to 4"),
            "unexpected error: {regs:?}"
        );

        // New template rising from 0 fails and names it even if total did not rise.
        let mut rose_new = base.clone();
        rose_new
            .spec_misses_by_template
            .get_mut(&("llvm::Foo".to_owned(), "unknown".to_owned()))
            .unwrap()
            .misses -= 1;
        rose_new.spec_misses_by_template.insert(
            ("llvm::NewMiss".to_owned(), "unknown".to_owned()),
            SpecMissGroup { misses: 1, tus: 1 },
        );
        let nregs = rose_new.check_regressions(&base, "conformance-written-refs");
        assert_eq!(nregs.len(), 1);
        assert!(
            nregs[0].contains("llvm::NewMiss") && nregs[0].contains("rose from 0 to 1"),
            "unexpected error: {nregs:?}"
        );
    }
}
