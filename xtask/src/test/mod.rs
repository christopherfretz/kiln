//! `cargo xtask test`: the conformance/differential test runner.
//!
//! The contract (CLI, directive semantics, exit codes, output) is
//! `spec/harness.md`; the directive format is `docs/VALIDATION.md`.

mod cfg_shape;
mod compare;
mod diag_parse;
pub(crate) mod directives;
pub(crate) mod discover;
pub(crate) mod external;
mod host_error;
mod inst_report;
mod pp_tokens;
mod report;
mod runner;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use directives::PpCompare;
pub use report::{CorpusOutcome, ci_corpus_passes, ci_should_retry};
use runner::TestResult;

#[cfg(test)]
use crate::util::json_string_field;
use crate::util::{CompilerKind, build_kiln, process};
pub use crate::util::{repo_root, target_dir};

pub const USAGE: &str = "\
usage: cargo xtask test [options] [paths...]

Runs tests/conformance, tests/differential and tests/stress (or the given
files/directories) through a compiler. See spec/harness.md.

options:
  --compiler <path>   compiler under test (default: build and use the kiln++ binary)
  --oracle <path>     oracle compiler for run/pp comparisons (default: clang++-N,
                      N from KILN_ORACLE)
  --gcc <path>        the GCC oracle of `oracle: gcc` tests (default: $KILN_GCC,
                      else g++-16 on PATH if it runs; none: their GCC comparison
                      is dropped)
  --no-gcc            drop the GCC comparisons only
  --no-oracle         skip all oracle comparisons (clang and GCC)
  --meta-header       header-differential mode: run the tests that include
                      tests/support/kiln_meta*.h again with libstdc++'s real
                      <meta> (the GCC oracle's installation, --gcc-toolchain)
                      in its place; no clang oracle, no oven:/inst-report:
                      budgets (spec/harness.md \"Header-differential mode\")
  --debug-sweep       debug-info sweep: compile each compile-ok, run, ir, layout,
                      vtables and debugger test to an object without and then
                      with -g; one that compiles without -g must compile with
                      it, to DWARF that llvm-dwarfdump --verify accepts; no
                      oracles, xfail ignored (spec/harness.md \"Debug-info sweep\")
  --written-ref-keys-sweep
                      written-reference keys sweep (kiln only): compile each
                      non-preprocessor conformance test (and prebuilt header
                      units, modules, and PCHs) with -fsyntax-only
                      -fkiln-written-ref-keys -fkiln-decl-extents and
                      KILN_VERIFY_WRITTEN_REFS=1, and again with keys off in a
                      separate scratch directory; any crash, ICE, internal
                      verifier failure, or producer/consumer diagnostic drift
                      fails; no oracles, xfail skipped
  --pch-diff <how>    PCH differential: kiln compiles each test that opens with
                      #includes without a PCH and with -include-pch of a PCH of
                      them, read by `replay` (-fno-kiln-pch-snapshot) or
                      `snapshot` (the default path, no PCH option); the exit
                      status,
                      diagnostics, IR and run must agree; no oracles, xfail
                      ignored (spec/harness.md \"PCH differential\")
  --pch-diff-require-restore
                      with --pch-diff snapshot: a consumer that replays for a
                      reason not in tests/pch-snapshot-replay-allow.txt FAILs
  --pch-diff-extra-dir
                      with --pch-diff snapshot: every other consumer also gets
                      -I of an empty directory, so its search list differs
                      from the producer's and the snapshot's lookups are
                      repeated (it must still restore)
  --pch-diff-synthetic
                      with --pch-diff: a test without #includes gets the prefix
                      #include <bits/stdc++.h> when kiln's result with it as an
                      -include is the result without it
  --external <dir>    run every .c/.cpp under <dir> (outside the repo) as
                      never-crash: counts only, nothing written (spec/harness.md)
  --filter <substr>   only tests whose path contains <substr>
  --shard <K/N>       run only shard K of N (1 <= K <= N): test i (0-based) of the
                      sorted list (after --filter) runs iff i % N == K-1, so shards
                      1..N together are exactly the unsharded run (CI fan-out)
  --update            rewrite existing pp `.expected` files with the actual output
                      (only those that differ under the comparison rule),
                      and `inst-report:`/`written-refs:`/`decl-extents:` goldens;
                      with --written-ref-keys-sweep, the per-test ratchet
                      tests/written_refs_census/keys-sweep-per-test.txt
  --pp-compare <how>  compare pp output as `tokens` or `text`, overriding every
                      test's `pp-compare:` directive
  --report-parity <file>
                      write per-directory pass/fail counts into <file> between
                      its `<!-- parity:begin -->`/`<!-- parity:end -->` markers
  -j, --jobs <N>      parallel tests (default: min(available CPUs, 8)); an upper
                      bound when MAKEFLAGS names a job server, whose tokens
                      every spawned process then also holds (spec/harness.md)
  --timeout <secs>    run-time limit for test binaries (default: 10)
  --slow-threshold <secs>
                      report tests taking at least <secs> seconds in the summary
                      (default: 30; 0 disables)
  --mem-limit <MiB>   address-space cap of every compiler, oracle and test
                      binary process (default: 8192; 0 disables it, leaving
                      only `mem<=N` budgets); kiln's stack reservation is added
  -v, --verbose       print every result and the commands that were run
  -h, --help          this text

environment:
  KILN_ORACLE         the oracle clang/LLVM release, 22 (default) or 19: the default
                      --oracle is clang++-N, and kiln++ runs with
                      KILN_LLVM_DIR=/usr/lib/llvm-N (spec/harness.md \"Oracle toolchain\");
                      --written-ref-keys-sweep also compiles at -fclang-compat=N
  KILN_GCC            the GCC oracle (default g++-16; spec/harness.md \"GCC oracle\")
  KILN_REQUIRE_GCC    1: no usable GCC oracle is an error (exit 2), not dropped
                      comparisons (GitHub CI sets it; --no-gcc/--no-oracle then too)
  KILN_REQUIRE_DEBUGGERS
                      1: an `expect: debugger` test whose gdb or lldb-19 is not on
                      PATH is an ERROR, not a SKIP (GitHub CI sets it)
  KILN_REQUIRE_SANITIZER_RUNTIME
                      1: a `requires: sanitizer-runtime` test whose clangs find no
                      UBSan/ASan runtime is an ERROR, not a SKIP (GitHub CI sets it)

exit status: 0 all passed (xfail/skip allowed), 1 a test failed/xpassed/errored/was killed,
2 usage or infrastructure error.
";

/// `--shard K/N` (spec/harness.md "Command line"): of the sorted,
/// filtered test list, test `i` (0-based) is in shard `K` iff
/// `i % N == K - 1`. Round-robin rather than contiguous blocks, so a slow
/// directory is spread over every shard; the shards of one `N` partition
/// the list (no test is lost or run twice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shard {
    /// `K`, 1-based.
    pub index: usize,
    /// `N`, at least 1.
    pub count: usize,
}

impl Shard {
    /// Parses `K/N` with `1 <= K <= N`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let bad = || format!("bad --shard `{s}` (K/N with 1 <= K <= N)");
        let (k, n) = s.split_once('/').ok_or_else(bad)?;
        let index: usize = k.trim().parse().map_err(|_| bad())?;
        let count: usize = n.trim().parse().map_err(|_| bad())?;
        if index == 0 || index > count {
            return Err(bad());
        }
        Ok(Self { index, count })
    }

    /// Does test `i` (0-based, in sorted order) belong to this shard?
    pub fn keeps(self, i: usize) -> bool {
        i % self.count == self.index - 1
    }

    /// The tests of `cases` (sorted) in this shard, in order.
    pub fn select<T>(self, cases: Vec<T>) -> Vec<T> {
        cases.into_iter().enumerate().filter(|&(i, _)| self.keeps(i)).map(|(_, c)| c).collect()
    }
}

impl std::fmt::Display for Shard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.index, self.count)
    }
}

/// Parsed command line.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent command-line switches
pub struct Options {
    pub compiler: Option<PathBuf>,
    /// `--oracle`; `None` is `clang++-N` of [`crate::oracle::Oracle::from_env`].
    pub oracle: Option<PathBuf>,
    /// `--gcc`; `None` is `KILN_GCC`, else `g++-16` when it runs.
    pub gcc: Option<PathBuf>,
    /// `--no-gcc`: drop the GCC comparisons (the clang oracle stays).
    pub no_gcc: bool,
    /// `KILN_REQUIRE_GCC=1`: no usable GCC oracle is an infrastructure
    /// error. Not a flag, and not read by [`parse_args`] or [`execute`]: the
    /// entry points ([`main`], `xtask ci`) set it from the environment, so
    /// the harness's own tests are unaffected by CI's.
    pub require_gcc: bool,
    /// `KILN_REQUIRE_DEBUGGERS=1`: a `debugger` test whose debugger is
    /// missing is an ERROR, not a SKIP. Set by the entry points from the
    /// environment, as [`Options::require_gcc`].
    pub require_debuggers: bool,
    /// `KILN_REQUIRE_SANITIZER_RUNTIME=1`: a `requires: sanitizer-runtime`
    /// test whose runtime is missing is an ERROR, not a SKIP. Set by the
    /// entry points from the environment, as [`Options::require_gcc`].
    pub require_sanitizer_runtime: bool,
    pub no_oracle: bool,
    /// `--meta-header`: the header-differential mode.
    pub meta_header: bool,
    /// `--debug-sweep`: the debug-info sweep.
    pub debug_sweep: bool,
    /// `--written-ref-keys-sweep`: the written-reference keys sweep (kiln only).
    pub written_ref_keys_sweep: bool,
    /// `--bmi-kind 1|2`: the module-file variant (`spec/harness.md`
    /// "Module-file kinds"): only `module:` tests, kiln always two-step,
    /// writing module files of this kind.
    pub bmi_kind: Option<u8>,
    /// `--bmi-image`: with `--bmi-kind 2` (which it implies), kiln writes
    /// and reads the declaration image (`-fkiln-bmi-image`,
    /// spec/modules.md §11.11 "Part 2a").
    pub bmi_image: bool,
    /// `--pch-diff replay|snapshot`: the PCH differential
    /// (`spec/harness.md` "PCH differential").
    pub pch_diff: Option<crate::util::pch_diff::PchDiff>,
    /// `--pch-diff-require-restore`: with `--pch-diff snapshot`, a
    /// consumer that replays for a reason not in
    /// [`crate::util::pch_diff::ALLOW_LIST`] FAILs.
    pub pch_require_restore: bool,
    /// `--pch-diff-synthetic`: a test without `#include`s is compiled
    /// with a PCH of [`crate::util::pch_diff::SYNTHETIC_HEADER`] when that
    /// header does not change its result.
    pub pch_synthetic: bool,
    /// `--pch-diff-extra-dir`: with `--pch-diff snapshot`, every other
    /// consumer also gets `-I` of an empty directory (WP-1403).
    pub pch_extra_dir: bool,
    /// `--external <dir>`: the never-crash run of [`external`].
    pub external: Option<PathBuf>,
    pub filter: Option<String>,
    /// `--shard K/N`: only every N-th test of the sorted list, from K-1.
    pub shard: Option<Shard>,
    pub update: bool,
    pub jobs: Option<usize>,
    pub run_timeout: Duration,
    /// `--slow-threshold <secs>`: report tests taking at least this long in the
    /// summary (`None` when disabled via `0`).
    pub slow_threshold: Option<Duration>,
    /// `--mem-limit`, in MiB; `0` disables the default cap.
    pub mem_limit_mib: u64,
    pub verbose: bool,
    pub pp_compare: Option<PpCompare>,
    pub report_parity: Option<PathBuf>,
    pub paths: Vec<PathBuf>,
    /// The LLVM release for `requires: llvm` and kiln's `KILN_LLVM_DIR`
    /// (and the default `--oracle`); `None` is
    /// [`crate::oracle::Oracle::from_env`]. Not a flag: the harness's own
    /// tests pin it, so their outcome does not depend on `KILN_ORACLE`
    /// ("CI", `--oracle-only`).
    pub toolchain: Option<crate::oracle::Oracle>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            compiler: None,
            oracle: None,
            gcc: None,
            no_gcc: false,
            require_gcc: false,
            require_debuggers: false,
            require_sanitizer_runtime: false,
            no_oracle: false,
            meta_header: false,
            debug_sweep: false,
            written_ref_keys_sweep: false,
            bmi_kind: None,
            bmi_image: false,
            pch_diff: None,
            pch_require_restore: false,
            pch_synthetic: false,
            pch_extra_dir: false,
            external: None,
            filter: None,
            shard: None,
            update: false,
            jobs: None,
            run_timeout: Duration::from_secs(10),
            slow_threshold: Some(report::DEFAULT_SLOW_THRESHOLD),
            mem_limit_mib: process::DEFAULT_MEM_LIMIT_MIB,
            verbose: false,
            pp_compare: None,
            report_parity: None,
            paths: Vec::new(),
            toolchain: None,
        }
    }
}

/// `Ok(None)` means `--help` was requested.
#[allow(clippy::too_many_lines, reason = "CLI flag dispatch across harness modes")]
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline.clone().or_else(|| it.next()).ok_or_else(|| format!("`{name}` requires a value"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--compiler" => o.compiler = Some(PathBuf::from(value("--compiler")?)),
            "--oracle" => o.oracle = Some(PathBuf::from(value("--oracle")?)),
            "--gcc" => o.gcc = Some(PathBuf::from(value("--gcc")?)),
            "--external" => o.external = Some(PathBuf::from(value("--external")?)),
            "--filter" => o.filter = Some(value("--filter")?),
            "--shard" => o.shard = Some(Shard::parse(&value("--shard")?)?),
            "--bmi-image" => o.bmi_image = true,
            "--pch-diff" => {
                let v = value("--pch-diff")?;
                o.pch_diff = Some(
                    crate::util::pch_diff::PchDiff::parse(&v)
                        .ok_or_else(|| format!("bad --pch-diff `{v}` (replay|snapshot)"))?,
                );
            }
            "--pch-diff-require-restore" => o.pch_require_restore = true,
            "--pch-diff-synthetic" => o.pch_synthetic = true,
            "--pch-diff-extra-dir" => o.pch_extra_dir = true,
            "--bmi-kind" => {
                let v = value("--bmi-kind")?;
                o.bmi_kind = Some(match v.as_str() {
                    "1" => 1,
                    "2" => 2,
                    _ => return Err(format!("bad --bmi-kind `{v}` (1|2)")),
                });
            }
            "-j" | "--jobs" => {
                let v = value("--jobs")?;
                o.jobs = Some(
                    v.parse().ok().filter(|&n| n > 0).ok_or_else(|| format!("bad --jobs `{v}`"))?,
                );
            }
            "--timeout" => {
                let v = value("--timeout")?;
                let secs: f64 = v
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| format!("bad --timeout `{v}`"))?;
                o.run_timeout = Duration::from_secs_f64(secs);
            }
            "--slow-threshold" => {
                let v = value("--slow-threshold")?;
                let secs: f64 =
                    v.parse().ok().filter(|s: &f64| s.is_finite() && *s >= 0.0).ok_or_else(
                        || format!("bad --slow-threshold `{v}` (seconds; 0 disables)"),
                    )?;
                o.slow_threshold = (secs > 0.0).then(|| Duration::from_secs_f64(secs));
            }
            "--mem-limit" => {
                let v = value("--mem-limit")?;
                o.mem_limit_mib =
                    v.parse().map_err(|_| format!("bad --mem-limit `{v}` (MiB; 0 disables)"))?;
            }
            "--pp-compare" => {
                let v = value("--pp-compare")?;
                o.pp_compare = Some(
                    PpCompare::parse(&v)
                        .ok_or_else(|| format!("bad --pp-compare `{v}` (tokens|text)"))?,
                );
            }
            "--report-parity" => o.report_parity = Some(PathBuf::from(value("--report-parity")?)),
            "--no-oracle"
            | "--no-gcc"
            | "--meta-header"
            | "--debug-sweep"
            | "--written-ref-keys-sweep"
            | "--update"
            | "-v"
            | "--verbose"
                if inline.is_some() =>
            {
                return Err(format!("`{flag}` takes no value"));
            }
            "--no-oracle" => o.no_oracle = true,
            "--no-gcc" => o.no_gcc = true,
            "--meta-header" => o.meta_header = true,
            "--debug-sweep" => o.debug_sweep = true,
            "--written-ref-keys-sweep" => o.written_ref_keys_sweep = true,
            "--update" => o.update = true,
            "-v" | "--verbose" => o.verbose = true,
            f if f.starts_with('-') => return Err(format!("unknown option `{f}`")),
            _ => o.paths.push(PathBuf::from(arg)),
        }
    }
    if o.bmi_image {
        match o.bmi_kind {
            None | Some(2) => o.bmi_kind = Some(2),
            Some(_) => return Err("--bmi-image needs --bmi-kind 2".into()),
        }
    }
    Ok(Some(o))
}

/// The debug-info sweep's DWARF verifier: `llvm-dwarfdump` of the oracle
/// release's LLVM, else `llvm-dwarfdump-N` on `PATH` (`None`: the sweep
/// only compiles).
fn debug_sweep_dwarfdump(llvm_dir: &Path) -> Option<PathBuf> {
    let own = llvm_dir.join("bin").join("llvm-dwarfdump");
    if own.is_file() {
        return Some(own);
    }
    let name = llvm_dir.file_name()?.to_str()?.replace("llvm-", "llvm-dwarfdump-");
    std::env::var_os("PATH")
        .and_then(|p| std::env::split_paths(&p).map(|d| d.join(&name)).find(|f| f.is_file()))
}

/// Entry point for `cargo xtask test`.
pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    let mut opts = match parse_args(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("xtask test: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if opts.external.is_some() {
        if opts.shard.is_some() {
            eprintln!("xtask test: `--shard` does not apply to `--external`\n\n{USAGE}");
            return ExitCode::from(2);
        }
        return external::main(&opts);
    }
    opts.require_gcc = crate::oracle::require_gcc_from_env();
    opts.require_debuggers = require_debuggers_from_env();
    opts.require_sanitizer_runtime = require_sanitizer_runtime_from_env();
    let code = match execute(&opts) {
        Ok(results) if results.iter().any(|r| r.status.is_failure()) => 1,
        Ok(_) => 0,
        Err(e) => {
            eprintln!("xtask test: error: {e}");
            return ExitCode::from(2);
        }
    };
    // The files of tests/mangle are inputs of the mangling differential
    // (WP-1034): as harness tests they only compile, so naming them also
    // runs the differential, kiln's mangler against clang++-19.
    if opts.compiler.is_none() && names_mangle_corpus(&repo_root(), &opts.paths) {
        let shown = "cargo test -p kiln_codegen --test mangle_vs_clang -- --nocapture";
        println!("xtask test: tests/mangle: the mangling differential ({shown})");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["test", "-p", "kiln_codegen", "--test", "mangle_vs_clang"])
            .args(["--", "--nocapture"])
            .status();
        match status {
            Ok(s) if s.success() => {}
            Ok(_) => {
                println!("xtask test: the mangling differential FAILED");
                return ExitCode::from(1);
            }
            Err(e) => {
                eprintln!("xtask test: error: could not run {shown}: {e}");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::from(code)
}

/// Whether the command-line `paths` select any of `tests/mangle` (a path in
/// it, or a directory holding it): `cargo xtask test tests/mangle` then also
/// runs the mangling differential (spec/harness.md "The mangling
/// differential"). The default roots do not include it.
fn names_mangle_corpus(root: &Path, paths: &[PathBuf]) -> bool {
    let dir = root.join("tests").join("mangle");
    let Ok(dir) = std::fs::canonicalize(&dir) else { return false };
    paths.iter().any(|p| {
        let p = if p.exists() || p.is_absolute() { p.clone() } else { root.join(p) };
        std::fs::canonicalize(&p).is_ok_and(|p| p.starts_with(&dir) || dir.starts_with(&p))
    })
}

/// The stand-in header directory of the header-differential mode
/// (`--meta-header`), which needs the GCC oracle's installation prefix.
fn meta_header_dir(
    opts: &Options,
    root: &Path,
    gcc_toolchain: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if !opts.meta_header {
        return Ok(None);
    }
    if gcc_toolchain.is_none() {
        return Err("--meta-header needs a GCC oracle (--gcc / KILN_GCC) whose \
                    installation prefix holds libstdc++'s <meta>"
            .into());
    }
    Ok(Some(runner::stand_in_dir(root)))
}

/// Runs the selected tests, printing results and the summary to stdout.
/// `Err` is an infrastructure problem (exit status 2).
pub fn execute(opts: &Options) -> Result<Vec<TestResult>, String> {
    // `print!` (not a raw stdout handle) so libtest captures it in unit tests.
    execute_emitting(opts, &mut |text| print!("{text}"))
}

/// [`execute`], handing the text of the results and the summary to `emit`.
#[allow(clippy::too_many_lines, reason = "one linear setup / run / report sequence")]
fn execute_emitting(opts: &Options, emit: &mut dyn FnMut(&str)) -> Result<Vec<TestResult>, String> {
    let start = Instant::now();
    // First, so a bad `KILN_ORACLE` fails before anything is built or run.
    let toolchain = match opts.toolchain {
        Some(t) => t,
        None => crate::oracle::Oracle::from_env()?,
    };
    let root = repo_root();
    let target = target_dir(&root)?;

    let inputs: Vec<PathBuf> = if opts.paths.is_empty() {
        discover::default_roots(&root)
    } else {
        opts.paths
            .iter()
            .map(|p| if p.exists() || p.is_absolute() { p.clone() } else { root.join(p) })
            .collect()
    };
    let mut cases = match discover::discover(&root, &inputs, opts.filter.as_deref()) {
        // The host's file server ran out of descriptors (spec/harness.md
        // "Host errors"): once more after the pause.
        Err(e) if host_error::is_descriptor_shortage(&e) => {
            eprintln!("xtask test: host error during discovery ({e}); retrying once");
            std::thread::sleep(host_error::PAUSE);
            discover::discover(&root, &inputs, opts.filter.as_deref())?
        }
        r => r?,
    };
    if opts.bmi_kind.is_some() {
        // The module-file variant runs only tests with `module:` or
        // `header-unit:` lines (the runner skips any other, should one
        // slip through). A test that cannot be read here is kept: its run
        // reports the error, where dropping it would shrink the run
        // without a word.
        cases.retain(|c| {
            std::fs::read_to_string(&c.path)
                .map_or(true, |t| t.contains("//@ module:") || t.contains("//@ header-unit:"))
        });
    }
    if cases.is_empty() {
        return Err("no tests selected".into());
    }
    // After the emptiness check: a shard of a list shorter than N may be
    // empty, and that is not an error (its tests are in the other shards).
    let selected = cases.len();
    let cases = match opts.shard {
        Some(shard) => shard.select(cases),
        None => cases,
    };

    let compiler = match &opts.compiler {
        Some(c) => c.clone(),
        None => build_kiln(&root, &target, "test", false)?,
    };
    let compiler_id = crate::util::identify(&compiler)?;
    let compiler_kind = compiler_id.kind;
    // A clang under test is compared with the clang of its own release
    // (spec/harness.md "Oracle toolchain", WP-1512), unless the oracle or
    // the toolchain was given explicitly.
    let toolchain = if opts.toolchain.is_none() && opts.oracle.is_none() {
        toolchain.following(compiler_id.clang_version())
    } else {
        toolchain
    };
    if opts.meta_header && compiler_kind != CompilerKind::Kiln {
        return Err("--meta-header runs kiln only (the compiler is not kiln)".into());
    }
    if opts.bmi_kind.is_some() && compiler_kind != CompilerKind::Kiln {
        return Err("--bmi-kind runs kiln only (the compiler is not kiln)".into());
    }
    if opts.meta_header && opts.debug_sweep {
        return Err("--meta-header and --debug-sweep do not combine".into());
    }
    if opts.written_ref_keys_sweep {
        if compiler_kind != CompilerKind::Kiln {
            return Err("--written-ref-keys-sweep runs kiln only (the compiler is not kiln)".into());
        }
        if opts.meta_header
            || opts.debug_sweep
            || opts.bmi_kind.is_some()
            || opts.pch_diff.is_some()
        {
            return Err("--written-ref-keys-sweep does not combine with another variant".into());
        }
        if opts.update && toolchain.version != KEYS_SWEEP_CEILINGS_LEVEL {
            return Err(format!(
                "--written-ref-keys-sweep --update records the ceilings of level \
                 {KEYS_SWEEP_CEILINGS_LEVEL} only (this run is at level {}, {})",
                toolchain.version,
                crate::oracle::ENV
            ));
        }
    }
    if opts.pch_diff.is_some() {
        if compiler_kind != CompilerKind::Kiln {
            return Err("--pch-diff runs kiln only (the compiler is not kiln)".into());
        }
        if opts.meta_header || opts.debug_sweep || opts.bmi_kind.is_some() {
            return Err("--pch-diff does not combine with another variant".into());
        }
    }
    if opts.pch_require_restore && opts.pch_diff != Some(crate::util::pch_diff::PchDiff::Snapshot) {
        return Err("--pch-diff-require-restore needs --pch-diff snapshot".into());
    }
    if opts.pch_extra_dir && opts.pch_diff != Some(crate::util::pch_diff::PchDiff::Snapshot) {
        return Err("--pch-diff-extra-dir needs --pch-diff snapshot".into());
    }
    if opts.pch_synthetic && opts.pch_diff.is_none() {
        return Err("--pch-diff-synthetic needs --pch-diff".into());
    }
    let pch_require_restore = if opts.pch_require_restore {
        let path = root.join(crate::util::pch_diff::ALLOW_LIST);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Some(
            crate::util::pch_diff::AllowList::parse(&text)
                .map_err(|e| format!("{}: {e}", path.display()))?,
        )
    } else {
        None
    };
    let (oracle, oracle_kind, oracle_clang) = if opts.no_oracle
        || opts.meta_header
        || opts.debug_sweep
        || opts.written_ref_keys_sweep
        || opts.pch_diff.is_some()
    {
        (None, CompilerKind::Other, None)
    } else {
        let oracle = opts.oracle.clone().unwrap_or_else(|| PathBuf::from(toolchain.clang()));
        let id = crate::util::identify(&oracle)
            .map_err(|e| format!("{e} (pass --no-oracle to skip oracle comparisons)"))?;
        (Some(oracle), id.kind, id.clang_version())
    };
    // The sweep gives no GCC verdicts, but `%{gcc_toolchain}` still needs GCC.
    let gcc = gcc_oracle(opts)?;
    let gcc_toolchain = gcc.as_ref().and_then(|(path, _)| crate::oracle::gcc_toolchain_of(path));
    let meta_header = meta_header_dir(opts, &root, gcc_toolchain.as_deref())?;
    let libcxx_modules = std::iter::once(&compiler)
        .chain(oracle.as_ref())
        .find_map(|c| crate::util::libcxx_module_dir_of(c, &toolchain.llvm_dir()));

    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let scratch = target.join("xtask-test").join(format!("run-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;

    let cfg = runner::Config {
        root,
        compiler,
        compiler_kind,
        compiler_clang: compiler_id.clang_version(),
        oracle,
        oracle_kind,
        oracle_clang,
        gcc: gcc.as_ref().map(|(path, _)| path.clone()),
        gcc_toolchain,
        libcxx_modules,
        meta_header,
        llvm_dir: toolchain.llvm_dir(),
        llvm_major: toolchain.version,
        update: opts.update,
        scratch,
        compile_timeout: Duration::from_secs(120),
        run_timeout: opts.run_timeout,
        pp_compare: opts.pp_compare,
        mem_limit: process::MemLimit::from_mib(opts.mem_limit_mib),
        require_debuggers: opts.require_debuggers,
        require_sanitizer_runtime: opts.require_sanitizer_runtime,
        debug_sweep: opts.debug_sweep.then(|| runner::DebugSweep {
            dwarfdump: debug_sweep_dwarfdump(&toolchain.llvm_dir()),
            control: crate::util::identify(Path::new(&toolchain.clang()))
                .is_ok()
                .then(|| PathBuf::from(toolchain.clang())),
        }),
        written_ref_keys_sweep: opts.written_ref_keys_sweep,
        bmi_kind: opts.bmi_kind,
        bmi_image: opts.bmi_image,
        pch_diff: opts.pch_diff,
        pch_require_restore,
        pch_synthetic: opts.pch_synthetic.then(runner::SyntheticPchs::default),
        pch_extra_dir: opts.pch_extra_dir,
        pch_producers: runner::ProducerShapes::default(),
        keys_sweep_census: Mutex::new(crate::written_refs::CensusReport::default()),
        keys_sweep_per_test: Mutex::new(crate::written_refs::PerTestCounts::new()),
    };
    let jobs = opts
        .jobs
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(8)))
        .min(cases.len().max(1));
    println!(
        "running {} tests{} with {} ({}), oracle: {}, gcc: {}, {jobs} jobs{}, mem limit: {}",
        cases.len(),
        opts.shard.map_or_else(String::new, |s| format!(" (shard {s} of {selected})")),
        cfg.compiler.display(),
        compiler_kind.as_str(),
        cfg.oracle.as_ref().map_or_else(|| "none".to_owned(), |o| o.display().to_string()),
        gcc.as_ref().map_or_else(
            || "none".to_owned(),
            |(path, version)| format!("{} ({version})", path.display())
        ),
        crate::jobs::global().describe().map_or_else(String::new, |d| format!(" (jobserver {d})")),
        cfg.mem_limit.map_or_else(|| "none".to_owned(), |l| format!("{} MiB", l.mib)),
    );

    let results = run_all(&cfg, &cases, jobs);
    let _ = std::fs::remove_dir_all(&cfg.scratch);

    let mut text = String::new();
    for r in &results {
        text.push_str(&report::format_result(r, opts.verbose));
    }
    let updated = results.iter().filter(|r| r.updated).count();
    if updated > 0 {
        let _ = writeln!(text, "updated {updated} .expected file(s)");
    }
    let counts = report::Counts::of(&results);
    text.push_str(&report::format_summary(&counts, results.len(), start.elapsed()));
    if let Some(threshold) = opts.slow_threshold {
        text.push_str(&report::format_slow_tests(&results, threshold));
    }
    if let Some(mode) = opts.pch_diff {
        text.push_str(&report::format_pch_accounting(mode, &results));
        text.push_str(&cfg.pch_producers.format());
    }
    let mut keys_sweep_ratchet_errs = Vec::new();
    if opts.written_ref_keys_sweep {
        text.push_str(&report::format_slowest_tests(&results, report::KEYS_SWEEP_SLOWEST));
        let rep = cfg.keys_sweep_census.lock().expect("keys sweep census lock poisoned").clone();
        let per_test =
            cfg.keys_sweep_per_test.lock().expect("keys sweep per-test lock poisoned").clone();
        keys_sweep_ratchet_errs = keys_sweep_ratchet(
            &cfg.root,
            opts,
            cfg.llvm_major,
            &results,
            &rep,
            &per_test,
            &mut text,
        );
    }
    emit(&text);
    if !keys_sweep_ratchet_errs.is_empty() {
        return Err(format!(
            "written-ref-keys-sweep unswept ratchet failed:\n  {}",
            keys_sweep_ratchet_errs.join("\n  ")
        ));
    }
    if let Some(path) = &opts.report_parity {
        let path = if path.is_absolute() { path.clone() } else { cfg.root.join(path) };
        let header = report::ParityHeader {
            compiler: compiler_id.version.clone(),
            oracle: cfg.oracle.as_ref().map(|o| o.display().to_string()),
            pp_compare: opts.pp_compare,
            date: SystemTime::now(),
            elapsed: start.elapsed(),
        };
        report::write_parity(&path, &header, &results)?;
        println!("wrote parity report to {}", path.display());
    }
    Ok(results)
}

/// The environment variable that makes the debuggers of `expect: debugger`
/// tests mandatory (`spec/harness.md` "Debugger tests").
pub const REQUIRE_DEBUGGERS_ENV: &str = "KILN_REQUIRE_DEBUGGERS";

/// Whether a `KILN_REQUIRE_DEBUGGERS` value requires the debuggers: exactly
/// `1`, as `KILN_REQUIRE_GCC`.
pub fn require_debuggers_from(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// [`require_debuggers_from`] of the environment. Only the entry points
/// read it, so the harness's own tests never see CI's.
pub fn require_debuggers_from_env() -> bool {
    require_debuggers_from(std::env::var(REQUIRE_DEBUGGERS_ENV).ok().as_deref())
}

/// `KILN_REQUIRE_SANITIZER_RUNTIME=1` (GitHub CI, WP-1034): a
/// `requires: sanitizer-runtime` test whose clangs lack compiler-rt's
/// runtimes is an ERROR, not a SKIP.
pub const REQUIRE_SANITIZER_RUNTIME_ENV: &str = "KILN_REQUIRE_SANITIZER_RUNTIME";

/// [`REQUIRE_SANITIZER_RUNTIME_ENV`] of the environment (exactly `1`, as
/// [`require_debuggers_from`]). Only the entry points read it.
pub fn require_sanitizer_runtime_from_env() -> bool {
    require_debuggers_from(std::env::var(REQUIRE_SANITIZER_RUNTIME_ENV).ok().as_deref())
}

/// The GCC oracle of this run and its `--version` line: [`resolve_gcc`],
/// unless `--no-gcc`/`--no-oracle` drop it. With [`Options::require_gcc`]
/// (`KILN_REQUIRE_GCC=1`) a run without one is an infrastructure error, so
/// CI never passes with its `oracle: gcc` comparisons silently skipped.
pub fn gcc_oracle(opts: &Options) -> Result<Option<(PathBuf, String)>, String> {
    gcc_oracle_with(opts, std::env::var(crate::oracle::GCC_ENV).ok().as_deref())
}

/// [`gcc_oracle`] with `kiln_gcc` as the value of `KILN_GCC`.
fn gcc_oracle_with(
    opts: &Options,
    kiln_gcc: Option<&str>,
) -> Result<Option<(PathBuf, String)>, String> {
    let gcc = if opts.no_oracle || opts.no_gcc {
        None
    } else {
        resolve_gcc(opts.gcc.as_deref(), kiln_gcc)?
    };
    if gcc.is_none() && opts.require_gcc {
        let why = if opts.no_oracle || opts.no_gcc {
            "`--no-gcc`/`--no-oracle` drop it".to_owned()
        } else {
            format!(
                "set {} or --gcc to GCC 16.1, or put {} on PATH",
                crate::oracle::GCC_ENV,
                crate::oracle::GCC_DEFAULT
            )
        };
        return Err(format!(
            "{}=1 and no usable GCC oracle for `oracle: gcc` tests ({why}; spec/harness.md \"GCC \
             oracle\")",
            crate::oracle::REQUIRE_GCC_ENV
        ));
    }
    Ok(gcc)
}

/// What `%{gcc_toolchain}` stands for in a run without options.
pub fn gcc_toolchain() -> Result<Option<PathBuf>, String> {
    let require_gcc = crate::oracle::require_gcc_from_env();
    let gcc = gcc_oracle(&Options { require_gcc, ..Options::default() })?;
    Ok(gcc.and_then(|(path, _)| crate::oracle::gcc_toolchain_of(&path)))
}

/// What `%{libcxx_modules}` stands for in a run without options.
pub fn libcxx_modules(compiler: &Path) -> Result<Option<PathBuf>, String> {
    let toolchain = crate::oracle::Oracle::from_env()?;
    let clang = PathBuf::from(toolchain.clang());
    Ok([compiler, &clang]
        .into_iter()
        .find_map(|c| crate::util::libcxx_module_dir_of(c, &toolchain.llvm_dir())))
}

/// The GCC oracle: `--gcc`, else `KILN_GCC`, else `g++-16` (`spec/harness.md`
/// "GCC oracle"), with its `--version` line. An explicitly named GCC that
/// does not run, or is not GCC, is an infrastructure error; the default one
/// missing is `None` (the GCC comparisons are dropped, never failed).
fn resolve_gcc(
    flag: Option<&Path>,
    kiln_gcc: Option<&str>,
) -> Result<Option<(PathBuf, String)>, String> {
    let (path, explicit) = match flag {
        Some(p) => (p.to_path_buf(), true),
        None => crate::oracle::gcc_from(kiln_gcc),
    };
    match crate::util::identify(&path) {
        Ok(id) if id.kind == CompilerKind::Gcc => Ok(Some((path, id.version))),
        Ok(id) if explicit => Err(format!(
            "the GCC oracle `{}` is not GCC (`--version`: {})",
            path.display(),
            id.version
        )),
        Err(e) if explicit => {
            Err(format!("{e} (the GCC oracle; unset {} to drop it)", crate::oracle::GCC_ENV))
        }
        _ => Ok(None),
    }
}

/// The clang compatibility level whose counts the keys sweep's ceilings
/// are (spec/harness.md "Keys-sweep ratchet", WP-6250).
const KEYS_SWEEP_CEILINGS_LEVEL: u32 = 22;

/// The written-ref keys sweep's ratchet (spec/harness.md "Keys-sweep
/// ratchet"): prints the census line into `text` and returns the
/// failures. A run that swept nothing is not checked, unless it is the
/// unsharded, unfiltered conformance run. Any run, whatever its paths and
/// `level`, has the checks that need no ceiling
/// ([`crate::written_refs::UnsweptRatchet::check_gates_only`]: `unplaced`
/// must be 0, an unknown `unswept:*` reason fails, ...);
/// a run under `tests/conformance` also checks the host architecture's
/// suite ceilings in [`crate::written_refs::UNSWEPT_RATCHET_FILE`] (the
/// whole suite only when unsharded and unfiltered, else as a partial run)
/// and every swept test's own ceilings in
/// [`crate::written_refs::KEYS_SWEEP_PER_TEST_FILE`] (WP-4965), which a
/// shard can enforce exactly; the unsharded, unfiltered run must also
/// sweep every test listed there. An architecture without a section is
/// not checked against it (a notice says so). `--update` rewrites the
/// host architecture's per-test ceilings for the swept tests (a full run
/// also prunes the tests that are gone and, without failures, rewrites
/// that architecture's suite ceilings). Every ceiling is a count at
/// [`KEYS_SWEEP_CEILINGS_LEVEL`]: a run at another `level` applies none
/// (a line says so, for any path), only the checks that need no ceiling
/// (WP-6250).
#[allow(clippy::too_many_lines, reason = "one linear sequence of ratchet checks and updates")]
fn keys_sweep_ratchet(
    root: &Path,
    opts: &Options,
    level: u32,
    results: &[TestResult],
    rep: &crate::written_refs::CensusReport,
    per_test: &crate::written_refs::PerTestCounts,
    text: &mut String,
) -> Vec<String> {
    use crate::written_refs::{
        KEYS_SWEEP_PER_TEST_FILE, KeysSweepPerTest, UNSWEPT_RATCHET_FILE, UnsweptRatchet,
        keys_sweep_suite,
    };
    const CONF_PREFIX: &str = "tests/conformance/";
    let mut errs = Vec::new();
    let conf_root = root.join("tests/conformance");
    let resolve = |p: &Path| {
        let abs = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
        std::fs::canonicalize(&abs).unwrap_or(abs)
    };
    let conf_canon = std::fs::canonicalize(&conf_root).unwrap_or(conf_root);
    let is_full_conf = opts.shard.is_none()
        && opts.filter.is_none()
        && (opts.paths.is_empty()
            || (opts.paths.len() == 1 && resolve(&opts.paths[0]) == conf_canon));
    // A partial run that swept nothing has nothing to check; the full run
    // still checks, so a sweep that skipped every test cannot pass silently.
    if rep.files == 0 && !is_full_conf {
        return errs;
    }
    let parts: Vec<String> = rep
        .place_incomplete_by_reason
        .iter()
        .filter(|(_, n)| **n != 0)
        .map(|(r, n)| format!("{r} {n}"))
        .collect();
    let summary = if parts.is_empty() { "none".to_owned() } else { parts.join("  ") };
    let _ = writeln!(
        text,
        "written-ref-keys-sweep census (files={}, level={level}): place-incomplete: {summary}  written-rows-under-declared-performer={}",
        rep.files, rep.written_rows_under_declared_performer
    );
    if !rep.subst_place_incomplete.is_empty() {
        let parts: Vec<String> =
            rep.subst_place_incomplete.iter().map(|(r, n)| format!("{r} {n}")).collect();
        let _ = writeln!(
            text,
            "written-ref-keys-sweep census: subst-place-incomplete (not ratcheted): {}",
            parts.join("  ")
        );
    }
    let np = rep.nested_place;
    let or = rep.operand_rows;
    let _ = writeln!(
        text,
        "written-ref-keys-sweep census: nested-place construct={} reason={} cycle={} dead={}  \
         operand-rows made={} unkeyed={} unattributed={}",
        np[0], np[1], np[2], np[3], or[0], or[1], or[2]
    );
    // A non-attempt key kind (`Alias`, `DefaultArg`, `Satisfaction`,
    // `NttpType`) left `unplaced` is a defect in every run (WP-4981).
    for (kind_reason, n) in &rep.subst_place_incomplete {
        if kind_reason.ends_with(" unplaced") {
            errs.push(format!(
                "written-ref-keys-sweep: observed {n} `{kind_reason}` key(s) (must be 0)"
            ));
        }
    }
    let is_under_conf =
        opts.paths.is_empty() || opts.paths.iter().all(|p| resolve(p).starts_with(&conf_canon));
    let has_failures = results.iter().any(|r| {
        matches!(r.status, runner::Status::Fail | runner::Status::Error | runner::Status::Killed)
    });
    if level != KEYS_SWEEP_CEILINGS_LEVEL {
        let _ = writeln!(
            text,
            "written-ref-keys-sweep ratchet: the ceilings are level {KEYS_SWEEP_CEILINGS_LEVEL} \
             counts; not applied at level {level}"
        );
        // The per-test ceilings name what a full run must sweep; without
        // them it must still have swept something.
        if rep.files == 0 {
            errs.push(format!("written-ref-keys-sweep: no test was swept at level {level}"));
        }
    }
    // The ceilings are those of `tests/conformance` at one level; any other
    // run has the checks that need none (WP-6250).
    if !is_under_conf || level != KEYS_SWEEP_CEILINGS_LEVEL {
        errs.extend(UnsweptRatchet::check_gates_only("written-ref-keys-sweep", rep));
        return errs;
    }
    // Only conformance tests have per-test ceilings.
    let conf_tests: crate::written_refs::PerTestCounts = per_test
        .iter()
        .filter(|(t, _)| t.starts_with(CONF_PREFIX))
        .map(|(t, c)| (t.clone(), c.clone()))
        .collect();
    let arch = std::env::consts::ARCH;
    let suite = keys_sweep_suite(arch);
    // Every test the run selected, with its outcome (`SKIP (...)`, `FAIL`).
    let selected: std::collections::BTreeMap<String, String> = results
        .iter()
        .map(|r| {
            let outcome = match &r.reason {
                Some(why) => format!("{} ({why})", r.status.label()),
                None => r.status.label().to_owned(),
            };
            (r.name.clone(), outcome)
        })
        .collect();
    if opts.update {
        let loaded =
            KeysSweepPerTest::load(root).and_then(|t| Ok((t, UnsweptRatchet::load(root)?)));
        let (mut tests, mut ratchet) = match loaded {
            Ok(both) => both,
            Err(e) => {
                errs.push(e);
                return errs;
            }
        };
        let rec = crate::written_refs::record_keys_sweep(
            &mut tests,
            &mut ratchet,
            arch,
            &conf_tests,
            &selected,
            is_full_conf,
            has_failures,
            rep,
        );
        let path = KeysSweepPerTest::path(root);
        if let Err(e) = std::fs::write(&path, tests.format_text()) {
            errs.push(format!("cannot write {}: {e}", path.display()));
        }
        let _ = writeln!(
            text,
            "updated {} [{arch}] for {} swept test(s)",
            path.display(),
            conf_tests.len()
        );
        let ratchet_path = root.join("tests/written_refs_census").join(UNSWEPT_RATCHET_FILE);
        if rec.suite_written {
            if let Err(e) = std::fs::write(&ratchet_path, ratchet.format_text()) {
                errs.push(format!("cannot write {}: {e}", ratchet_path.display()));
            }
            let _ = writeln!(text, "updated {} [{suite}]", ratchet_path.display());
        } else if is_full_conf {
            let _ = writeln!(
                text,
                "not updating {} [{suite}]: the run had failures or did not sweep {} listed \
                 test(s)",
                ratchet_path.display(),
                rec.not_swept.len()
            );
        }
    }
    match UnsweptRatchet::load(root) {
        Ok(ratchet) if !ratchet.suites.contains_key(&suite) => {
            let _ = writeln!(
                text,
                "written-ref-keys-sweep suite ratchet: no [{suite}] section in \
                 {UNSWEPT_RATCHET_FILE}; suite ceilings not checked"
            );
            errs.extend(UnsweptRatchet::check_gates_only(&suite, rep));
        }
        Ok(ratchet) if is_full_conf && !has_failures => {
            errs.extend(ratchet.check_suite(&suite, rep));
        }
        Ok(ratchet) => errs.extend(ratchet.check_suite_partial(&suite, rep)),
        Err(e) => errs.push(e),
    }
    let per_test_file = match KeysSweepPerTest::load(root) {
        Ok(t) => t,
        Err(e) => {
            errs.push(e);
            return errs;
        }
    };
    if is_full_conf {
        // Every listed test must have been swept: a test skipped for want
        // of a tool (GCC 16 for `%{gcc_toolchain}`), failing, or gone would
        // otherwise drop out of the ratchet silently.
        let missing = per_test_file.not_swept(arch, &conf_tests, &selected);
        if !missing.is_empty() {
            errs.extend(missing);
            errs.push(format!(
                "an unsharded, unfiltered sweep must sweep every test listed in \
                 {KEYS_SWEEP_PER_TEST_FILE} [{arch}]: run it on the CI toolchain (GCC 16.1 as \
                 KILN_GCC, libc++ 19 headers), or rerun with --update to prune tests that are gone"
            ));
        }
    }
    match per_test_file.check(arch, &conf_tests) {
        Some(v) => {
            let _ = writeln!(
                text,
                "written-ref-keys-sweep per-test ratchet [{arch}]: {} test(s) checked, {} rise(s), {} ceiling(s) could be lowered (--update)",
                v.tests, v.rises, v.loose
            );
            if !v.errs.is_empty() {
                errs.extend(v.errs);
                errs.push(
                    "a test's count may only fall; if the rise is intended, add (or replace) each \
                     test's line below, in sorted order, or rerun the full sweep with --update"
                        .to_owned(),
                );
                errs.push(format!(
                    "add to [{arch}] in tests/written_refs_census/{KEYS_SWEEP_PER_TEST_FILE}:"
                ));
                errs.extend(v.paste);
            }
        }
        None => {
            let _ = writeln!(
                text,
                "written-ref-keys-sweep per-test ratchet: no [{arch}] section in {KEYS_SWEEP_PER_TEST_FILE}; not checked"
            );
        }
    }
    errs
}

fn run_all(cfg: &runner::Config, cases: &[discover::TestCase], jobs: usize) -> Vec<TestResult> {
    let queue =
        runner::WorkQueue::new(cases.len(), |i| runner::is_heavy_std_module_test(&cases[i].path));
    let slots: Mutex<Vec<Option<TestResult>>> = Mutex::new(vec![None; cases.len()]);
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                while let Some(item) = queue.next() {
                    let i = item.index();
                    let case = &cases[i];
                    let r = runner::run_test(cfg, case, i);
                    // A run that failed for want of descriptors on the host
                    // runs once more, in a scratch directory of its own
                    // (spec/harness.md "Host errors").
                    let again = || runner::run_test(cfg, case, cases.len() + i);
                    let r = host_error::retry_on_host_error(r, host_error::PAUSE, again);
                    drop(item);
                    slots.lock().expect("no worker panics while holding the lock")[i] = Some(r);
                }
            });
        }
    });
    slots
        .into_inner()
        .expect("workers have finished")
        .into_iter()
        .map(|r| r.expect("every test produced a result"))
        .collect()
}

/// `--version` tells kiln (`kiln version ...`) from clang (`... clang version ...`).
#[cfg(test)]
fn detect_kind(compiler: &Path) -> Result<CompilerKind, String> {
    crate::util::identify(compiler).map(|id| id.kind)
}

#[cfg(test)]
mod tests;
