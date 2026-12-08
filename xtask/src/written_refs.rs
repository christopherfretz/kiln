//! `cargo xtask written-refs census` — measures substitution-key completeness
//! accounts across conformance tests, libstdc++ (`<bits/stdc++.h>`), and libc++
//! umbrella headers (spec/ast.md §18.14, WP-4245 §7.2).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use crate::util::process;
use crate::util::{Profile, build_kiln_with, isolate_caches, repo_root, target_dir};

const USAGE: &str = "\
usage: cargo xtask written-refs census [options] [<input>...]

Compiles inputs with `-fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-ref-census`
and aggregates per-key completeness accounts by kind, role, and reason (WP-4245 §7.2).

  --std <c++20|c++23>    C++ standard (default: c++20 for explicit inputs; both
                         c++20 and c++23 for libstdcxx/libcxx baselines)
  --suite <name>         conformance | libstdcxx | libcxx | all (default: all when
                         no explicit <input> is passed)
  --compiler <path>      kiln++ binary (default: builds kiln_driver)
  --profile <p>          debug (default), harness or release
  --verify               enable KILN_VERIFY_WRITTEN_REFS=1 during census runs
  --update               write tracked baselines under tests/written_refs_census/
  --check                fail if any unaccounted cell rises above tests/written_refs_census/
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
pub(crate) struct CensusReport {
    pub files: u64,
    pub spec_misses: u64,
    pub spec_misses_by_frame: BTreeMap<String, u64>,
    pub shadow_repeat_mismatches: u64,
    pub kinds: BTreeMap<String, KindStats>,
}

const SPEC_MISS_FRAMES: [&str; 5] =
    ["instantiation", "unknown", "keyless-frame", "committed-repeat", "discarded-no-key"];

impl CensusReport {
    /// Parses machine-readable `census ...` lines emitted by
    /// `-fkiln-dump-written-ref-census` into `self`.
    #[allow(clippy::too_many_lines, reason = "parses all machine-readable census fields")]
    pub(crate) fn ingest(&mut self, output: &str) {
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
    pub(crate) fn parse_text(text: &str) -> Result<Self, String> {
        let mut rep = CensusReport::default();
        let mut cur_kind: Option<String> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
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
            } else if let Some(rest) = line.strip_prefix("unaccounted by role:") {
                let Some(k) = &cur_kind else { continue };
                let st = rep.kinds.entry(k.clone()).or_default();
                let rest = rest.trim();
                if rest != "none" {
                    let mut it = rest.split_whitespace();
                    while let (Some(r), Some(n)) = (it.next(), it.next()) {
                        st.unacc_by_role.insert(r.to_owned(), n.parse().unwrap_or(0));
                    }
                }
            } else if let Some(rest) = line.strip_prefix("unaccounted by reason:") {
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
            } else if let Some(rest) = line.strip_prefix("not-reached by reason:") {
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
            } else if let Some(rest) = line.strip_prefix("foreign:") {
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

    /// Checks that no unaccounted count or shadow-repeat mismatch count rose
    /// relative to `baseline`.
    pub(crate) fn check_regressions(&self, baseline: &Self, name: &str) -> Vec<String> {
        let mut errs = Vec::new();
        if self.shadow_repeat_mismatches > baseline.shadow_repeat_mismatches {
            errs.push(format!(
                "{name}: shadow-repeat-mismatches rose from {} to {}",
                baseline.shadow_repeat_mismatches, self.shadow_repeat_mismatches
            ));
        }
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
    let baseline_dir = root.join("tests/written_refs_census");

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
census-spec-miss-frame instantiation 1
census-spec-miss-frame discarded-no-key 2
census-spec-misses 2
census-spec-miss-frame committed-repeat 1
census-spec-miss-frame discarded-no-key 1
census-shadow-repeat-mismatches 1
";
        let mut rep = CensusReport { files: 2, ..Default::default() };
        rep.ingest(raw);
        assert_eq!(rep.spec_misses, 5);
        assert_eq!(rep.spec_misses_by_frame.get("instantiation").copied(), Some(1));
        assert_eq!(rep.spec_misses_by_frame.get("committed-repeat").copied(), Some(1));
        assert_eq!(rep.spec_misses_by_frame.get("discarded-no-key").copied(), Some(3));
        assert_eq!(rep.shadow_repeat_mismatches, 1);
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
    }
}
