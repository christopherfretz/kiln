//! Executing one test (`spec/harness.md` "Test kinds").

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Condvar;
use std::time::{Duration, Instant};

use super::compare::{line_diff, pp_diff};
use super::diag_parse::{self, Diagnostic};
use super::directives::{
    self, CompilerKind, DiagDirective, Expect, Lang, PpCompare, Severity, StdinInput, StdoutExpect,
    TestSpec,
};
use super::discover::TestCase;
use super::inst_report;
use crate::clang_ast::{DumpOptions, normalize};
use crate::oracle::GccWarnings;
use crate::util::oven_report::{self, Report};
use crate::util::process::{self, MemLimit, Output, Shown};
use kiln_abi::dump_blocks::{record_layout_blocks, vtable_blocks};

#[path = "gcc.rs"]
mod gcc;
#[path = "oracle_retry.rs"]
mod oracle_retry;
#[path = "pch_diff.rs"]
mod pch_diff;
pub use pch_diff::{ProducerShapes, SyntheticPchs};

const VERIFY_HELD_VARS: &str = "KILN_VERIFY_HELD_VARS";
const VERIFY_USE_MARKS: &str = "KILN_VERIFY_USE_MARKS";

/// Switches the held-variable check (spec/ast.md §5.1), whose faults are
/// errors, on for `cmd`, a kiln++ the harness runs, unless its variable is
/// `set` in the harness's own environment, which the compiler inherits.
pub(super) fn verify_held_vars_unless(cmd: &mut Command, set: bool) {
    if !set {
        cmd.env(VERIFY_HELD_VARS, "1");
    }
}

/// Enable the held-variable and use-mark checks unless the caller has
/// already set their respective environment variables.
pub(super) fn verify_held_vars(cmd: &mut Command) {
    verify_held_vars_unless(cmd, std::env::var_os(VERIFY_HELD_VARS).is_some());
    // Test on-use instantiations without turning on odr-use recording.
    if std::env::var_os(VERIFY_USE_MARKS).is_none() {
        cmd.env(VERIFY_USE_MARKS, "1");
    }
}

/// Everything a worker needs; shared read-only between threads.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent command-line switches
pub struct Config {
    /// Repository root; compilers run with this as their working directory.
    pub root: PathBuf,
    pub compiler: PathBuf,
    pub compiler_kind: CompilerKind,
    /// The compiler's clang version, when it is clang (`requires: clang>=`).
    pub compiler_clang: Option<directives::ClangVersion>,
    /// The oracle compiler; `None` disables oracle comparisons (`--no-oracle`).
    pub oracle: Option<PathBuf>,
    /// What the oracle is (its stack reservation is allowed for if kiln).
    pub oracle_kind: CompilerKind,
    /// The oracle's clang version, when it is clang (`requires: clang>=`).
    pub oracle_clang: Option<directives::ClangVersion>,
    /// The GCC oracle of `oracle: gcc` tests (`KILN_GCC`); `None` drops
    /// their GCC comparison (`spec/harness.md` "GCC oracle").
    pub gcc: Option<PathBuf>,
    /// The GCC oracle's installation prefix (`%{gcc_toolchain}`, what
    /// `--gcc-toolchain=` takes); `None` without a GCC oracle.
    pub gcc_toolchain: Option<PathBuf>,
    /// The directory of libc++'s module sources, `std.cppm` and
    /// `std.compat.cppm` (`%{libcxx_modules}`): what the compiler under
    /// test, else the oracle, reports (`util::libcxx_module_dir_of`).
    pub libcxx_modules: Option<PathBuf>,
    /// `--meta-header`: the directory of the compatibility headers that
    /// stand in for `tests/support/kiln_meta*.h` (they include the real
    /// `<meta>`); `None` outside the header-differential mode.
    pub meta_header: Option<PathBuf>,
    /// `/usr/lib/llvm-N` of the oracle release: kiln++ runs with it as
    /// `KILN_LLVM_DIR` (`spec/harness.md` "Oracle toolchain").
    pub llvm_dir: PathBuf,
    /// The LLVM major of `llvm_dir`, the backend that consumes kiln's IR
    /// (`requires: llvm>=`).
    pub llvm_major: u32,
    pub update: bool,
    /// Per-run scratch directory (under the cargo target dir).
    pub scratch: PathBuf,
    pub compile_timeout: Duration,
    pub run_timeout: Duration,
    /// `--pp-compare`: overrides every test's `pp-compare:`.
    pub pp_compare: Option<PpCompare>,
    /// `--mem-limit`: the address-space cap of every process a test runs;
    /// `None` (`--mem-limit 0`) leaves only `mem<=N` budgets
    /// (`spec/harness.md` "Resource limits").
    pub mem_limit: Option<MemLimit>,
    /// `KILN_REQUIRE_DEBUGGERS=1`: a `debugger` test whose debugger is not
    /// on `PATH` is an ERROR rather than a SKIP (`spec/harness.md`
    /// "Debugger tests").
    pub require_debuggers: bool,
    /// `KILN_REQUIRE_SANITIZER_RUNTIME=1`: a `requires: sanitizer-runtime`
    /// test whose clangs lack compiler-rt's runtimes is an ERROR rather
    /// than a SKIP (`spec/harness.md` "Directives", WP-1034).
    pub require_sanitizer_runtime: bool,
    /// `--debug-sweep`: the debug-info sweep (`spec/harness.md` "Debug-info
    /// sweep"); `None` outside it.
    pub debug_sweep: Option<DebugSweep>,
    /// `--written-ref-keys-sweep`: compile every valid conformance test with
    /// `-fsyntax-only -fkiln-written-ref-keys` and `KILN_VERIFY_WRITTEN_REFS=1`.
    pub written_ref_keys_sweep: bool,
    /// `--bmi-kind`: the module-file variant (`spec/harness.md`
    /// "Module-file kinds"); `None` outside it.
    pub bmi_kind: Option<u8>,
    /// `--bmi-image`: kiln's two-step module builds and their importers
    /// also pass `-fkiln-bmi-image`.
    pub bmi_image: bool,
    /// `--pch-diff`: the PCH differential (`spec/harness.md` "PCH
    /// differential"); `None` outside it.
    pub pch_diff: Option<crate::util::pch_diff::PchDiff>,
    /// `--pch-diff-require-restore`: under `--pch-diff snapshot`, a
    /// consumer that replayed for a reason this allow-list does not name
    /// FAILs (`spec/harness.md` "PCH differential").
    pub pch_require_restore: Option<crate::util::pch_diff::AllowList>,
    /// `--pch-diff-synthetic`: a test without `#include`s gets the
    /// synthetic prefix, its PCHs shared by the run.
    pub pch_synthetic: Option<SyntheticPchs>,
    /// `--pch-diff-extra-dir` (WP-1403): every other snapshot consumer
    /// also gets `-I` of an empty directory.
    pub pch_extra_dir: bool,
    /// Under `--pch-diff snapshot`, the shapes the run's producers took
    /// (WP-1404, [`crate::util::pch_diff::producer_shape`]).
    pub pch_producers: ProducerShapes,
    /// Aggregated written-reference place-incomplete census across swept
    /// well-formed tests (`--written-ref-keys-sweep`).
    pub keys_sweep_census: std::sync::Mutex<crate::written_refs::CensusReport>,
    /// The same census per swept test, ratcheted reasons only (WP-4965,
    /// [`crate::written_refs::KeysSweepPerTest`]); every swept well-formed
    /// test has an entry, empty when its counts are all zero.
    pub keys_sweep_per_test: std::sync::Mutex<crate::written_refs::PerTestCounts>,
}

/// The debug-info sweep's configuration.
#[derive(Debug)]
pub struct DebugSweep {
    /// `llvm-dwarfdump`, which checks each `-g` object (`--verify`);
    /// `None` when there is none, and the sweep only compiles.
    pub dwarfdump: Option<PathBuf>,
    /// clang, compiled with the same arguments when the verifier rejects
    /// kiln's object: a rejection of both is LLVM's (WP-1563).
    pub control: Option<PathBuf>,
}

/// Outcome of one test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    Pass,
    Fail,
    XFail,
    XPass,
    Skip,
    /// The test itself is broken (bad directives, missing file, the oracle
    /// rejected it); never masked by `xfail`.
    Error,
    /// A process of the test exceeded its address-space cap (`--mem-limit`
    /// or `mem<=N`); never masked by `xfail`.
    Killed,
    /// Both runs of the test failed for want of file descriptors on the
    /// host (EMFILE/ENFILE, `spec/harness.md` "Host errors"): no verdict on
    /// the test; a failure of the run, never masked by `xfail`.
    Host,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::XFail => "XFAIL",
            Self::XPass => "XPASS",
            Self::Skip => "SKIP",
            Self::Error => "ERROR",
            Self::Killed => "KILLED",
            Self::Host => "HOST",
        }
    }

    /// Does this outcome make the run fail?
    pub fn is_failure(self) -> bool {
        matches!(self, Self::Fail | Self::XPass | Self::Error | Self::Killed | Self::Host)
    }
}

#[derive(Clone, Debug)]
pub struct TestResult {
    pub name: String,
    pub status: Status,
    /// The skip/xfail reason, when one applies.
    pub reason: Option<String>,
    /// Why the test failed (also filled for xfail, for `--verbose`).
    pub details: String,
    /// Commands that were run, for `--verbose`.
    pub log: Vec<String>,
    /// `--update` rewrote this test's `.expected` file.
    pub updated: bool,
    /// `advisory: oracle crashed (...)`: the GCC oracle crashed, hung or
    /// gave up, so its comparison was dropped; the status is kiln's alone.
    pub advisory: Option<String>,
    /// The GCC oracle compiled the test and its verdict or output was
    /// compared with kiln's (not dropped as advisory); the summary counts
    /// these (`spec/harness.md` "Output").
    pub gcc_compared: bool,
    /// The test's first run failed for want of file descriptors on the
    /// host and it was run again (`spec/harness.md` "Host errors"): that
    /// run's host-error line. The status is the second run's.
    pub host_retry: Option<String>,
    pub elapsed: Duration,
}

enum Problem {
    Fail(String),
    Broken(String),
    /// A process ran out of address space under the test's cap of `mib`.
    Killed {
        mib: u64,
        details: String,
    },
}

impl Problem {
    fn text(&self) -> &str {
        match self {
            Self::Fail(d) | Self::Broken(d) | Self::Killed { details: d, .. } => d,
        }
    }
}

type Check = Result<(), Problem>;

/// Returns whether a `//@ module:` directive value (`<name>=<path>`) references
/// libc++'s `std.cppm` or `std.compat.cppm` module source.
fn is_std_module_directive(value: &str) -> bool {
    let Some((name, path)) = value.split_once('=') else {
        return false;
    };
    let name = name.trim();
    let path = path.trim();
    let file = path.rsplit('/').next().unwrap_or(path);
    matches!(file, "std.cppm" | "std.compat.cppm")
        && (path.contains("%{libcxx_modules}") || matches!(name, "std" | "std.compat"))
}

/// Returns whether `source` is a heavy standard-module test that compiles
/// libc++'s `std.cppm` or `std.compat.cppm` (either via a `//@ module:`
/// directive or via an implicit `import std;` / `import std.compat;` statement
/// without an overriding `//@ module:` line for `std`/`std.compat`).
///
/// The runner serializes such tests so at most one runs at a time without
/// blocking other workers (`spec/harness.md` "Heavy test serialization").
pub fn is_heavy_std_module_source(source: &str) -> bool {
    let mut in_header = true;
    let mut defines_std = false;
    for raw in source.lines() {
        let line = raw.trim();
        if in_header {
            if line.is_empty() {
                continue;
            }
            if let Some(comment) = line.strip_prefix("//") {
                if let Some(dir) = comment.strip_prefix('@')
                    && let Some(rest) = dir.trim().strip_prefix("module:")
                {
                    let val = rest.trim();
                    if is_std_module_directive(val) {
                        return true;
                    }
                    if let Some((name, _)) = val.split_once('=')
                        && matches!(name.trim(), "std" | "std.compat")
                    {
                        defines_std = true;
                    }
                }
                continue;
            }
            in_header = false;
        }
        if !defines_std {
            let stmt = line.strip_prefix("export ").map_or(line, str::trim_start);
            if matches!(stmt, "import std;" | "import std.compat;") {
                return true;
            }
        }
    }
    false
}

/// Reads `path` and returns whether [`is_heavy_std_module_source`] classifies
/// it as a heavy standard-module test. Unreadable or non-UTF-8 files return
/// `false` so the normal runner path reports any error.
pub fn is_heavy_std_module_test(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|s| is_heavy_std_module_source(&s))
}

#[derive(Debug)]
struct QueueState {
    heavy: VecDeque<usize>,
    normal: VecDeque<usize>,
    active_normal: usize,
    heavy_running: bool,
}

/// Two-phase exclusive heavy-test scheduler (`spec/harness.md` "Heavy test
/// serialization"):
///
/// - **Phase 1 (normal tests):** all normal tests run concurrently across the
///   full `-j` worker pool without contention from heavy `std.cppm` compiles.
/// - **Phase 2 (heavy tests):** once every normal test has completed
///   (`normal.is_empty() && active_normal == 0`), heavy tests run strictly one
///   at a time (`heavy_running`), with zero concurrent normal or heavy tests.
/// - Workers waiting for the phase boundary or for an in-flight heavy test
///   hold no jobserver token.
#[derive(Debug)]
pub struct WorkQueue {
    state: std::sync::Mutex<QueueState>,
    done: Condvar,
}

/// One claimed test index; releases its normal or heavy slot when dropped.
#[derive(Debug)]
pub struct WorkItem<'a> {
    index: usize,
    #[allow(dead_code, reason = "held for its Drop impl")]
    guard: SlotGuard<'a>,
}

impl WorkItem<'_> {
    pub fn index(&self) -> usize {
        self.index
    }

    #[cfg(test)]
    pub fn is_heavy(&self) -> bool {
        matches!(self.guard, SlotGuard::Heavy { .. })
    }
}

#[derive(Debug)]
enum SlotGuard<'a> {
    Normal { queue: &'a WorkQueue },
    Heavy { queue: &'a WorkQueue },
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        match *self {
            SlotGuard::Normal { queue } => {
                let mut state =
                    queue.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.active_normal = state.active_normal.saturating_sub(1);
                if state.active_normal == 0 && state.normal.is_empty() {
                    queue.done.notify_all();
                }
            }
            SlotGuard::Heavy { queue } => {
                let mut state =
                    queue.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.heavy_running = false;
                queue.done.notify_all();
            }
        }
    }
}

impl WorkQueue {
    /// Partitions test indices `0..count` into heavy and normal queues, keeping
    /// each queue in original index order.
    pub fn new(count: usize, mut is_heavy: impl FnMut(usize) -> bool) -> Self {
        let mut heavy = VecDeque::new();
        let mut normal = VecDeque::new();
        for i in 0..count {
            if is_heavy(i) {
                heavy.push_back(i);
            } else {
                normal.push_back(i);
            }
        }
        Self {
            state: std::sync::Mutex::new(QueueState {
                heavy,
                normal,
                active_normal: 0,
                heavy_running: false,
            }),
            done: Condvar::new(),
        }
    }

    /// Claims the next test index for a worker, or returns `None` once no work
    /// remains to dispatch.
    pub fn next(&self) -> Option<WorkItem<'_>> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if let Some(index) = state.normal.pop_front() {
                state.active_normal += 1;
                return Some(WorkItem { index, guard: SlotGuard::Normal { queue: self } });
            }
            if state.heavy.is_empty() {
                return None;
            }
            if state.active_normal == 0 && !state.heavy_running {
                let index = state.heavy.pop_front().expect("checked non-empty");
                state.heavy_running = true;
                return Some(WorkItem { index, guard: SlotGuard::Heavy { queue: self } });
            }
            state = self.done.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

/// Runs one test. `index` names its scratch subdirectory.
pub fn run_test(cfg: &Config, case: &TestCase, index: usize) -> TestResult {
    let start = Instant::now();
    let mut t = Test {
        cfg,
        case,
        dir: cfg.scratch.join(format!("t{index}")),
        log: Vec::new(),
        updated: false,
        inst_report: None,
        written_refs: None,
        mem_limit: cfg.mem_limit,
        advisory: None,
        gcc_compared: false,
        pch_flags: Vec::new(),
        pch_src: None,
        pch_path: None,
        pch_consumer: PchConsumer::default(),
        keys_sweep_plain: false,
    };
    let (status, reason, details) = t.evaluate();
    if t.dir.exists() {
        let _ = fs::remove_dir_all(&t.dir);
    }
    TestResult {
        name: case.name.clone(),
        status,
        reason,
        details,
        log: t.log,
        updated: t.updated,
        advisory: t.advisory,
        gcc_compared: t.gcc_compared,
        host_retry: None,
        elapsed: start.elapsed(),
    }
}

struct Test<'a> {
    cfg: &'a Config,
    case: &'a TestCase,
    dir: PathBuf,
    log: Vec<String>,
    updated: bool,
    /// The last compile's masked instantiation report (`inst-report:`).
    inst_report: Option<String>,
    /// The last compile's standard output (`written-refs:`,
    /// `decl-extents:`).
    written_refs: Option<String>,
    /// This test's cap: `--mem-limit` lowered by its `mem<=N`.
    mem_limit: Option<MemLimit>,
    /// Set when the GCC oracle's comparison was dropped ([`TestResult::advisory`]).
    advisory: Option<String>,
    /// Set when the GCC oracle gave a verdict ([`TestResult::gcc_compared`]).
    gcc_compared: bool,
    /// The PCH differential's `-include-pch` flags, which the compiler
    /// under test's test-file compiles get while they are set.
    pch_flags: Vec<std::ffi::OsString>,
    /// The PCH differential's copy of the test file, which the compiler
    /// under test compiles in its place while it is set.
    pch_src: Option<PathBuf>,
    /// The PCH differential's path once the consumer has run (`snapshot`,
    /// `replay`, `replay: <why>`), kept for a FAIL's reason.
    pch_path: Option<String>,
    /// How the PCH differential's copy is compiled while `pch_src` is set.
    pch_consumer: PchConsumer,
    /// True during the keys-off diagnostic-comparison pass of
    /// `--written-ref-keys-sweep` so producers (`build_header_units`,
    /// `build_modules`, `build_pch`) and the consumer compile without keys
    /// into `<dir>/keys-off/`.
    keys_sweep_plain: bool,
}

/// Recorded output of one producer step (`header-unit:`, `module:`, or `pch:`)
/// during `--written-ref-keys-sweep`, so keys-on and keys-off diagnostics and
/// exit status are compared unit-for-unit.
struct KeysSweepUnit {
    label: String,
    stderr: String,
    ok: bool,
}

/// How the PCH differential's copy of the test file is compiled.
#[derive(Clone, Copy)]
struct PchConsumer {
    /// `--pch-diff snapshot`: the consumer prints its snapshot timing
    /// (which tells a restore from a replay).
    snapshot_timing: bool,
    /// With `-iquote <test dir>` (not for the synthetic prefix, whose
    /// test has no `#include`).
    iquote: bool,
}

impl Default for PchConsumer {
    fn default() -> Self {
        Self { snapshot_timing: false, iquote: true }
    }
}

impl Test<'_> {
    /// Why this run's configuration cannot run `spec`: a kiln-specific
    /// test under another compiler, a test that needs `%{gcc_toolchain}`
    /// without GCC, or one the header-differential mode leaves out.
    fn mode_skip(&self, spec: &TestSpec, source: &str) -> Option<String> {
        if spec.is_kiln_specific() && self.cfg.compiler_kind != CompilerKind::Kiln {
            let directive = if !spec.oven.is_empty() {
                "oven:"
            } else if spec.inst_report.is_some() {
                "inst-report:"
            } else if spec.written_refs.is_some() {
                "written-refs:"
            } else if spec.decl_extents.is_some() {
                "decl-extents:"
            } else if spec.fn_names.is_some() {
                "fn-names:"
            } else if spec.odr_uses.is_some() {
                "odr-uses:"
            } else {
                "pp-record:"
            };
            return Some(format!(
                "not supported by this compiler (kiln-specific `{directive}` directive)"
            ));
        }
        if self.cfg.gcc_toolchain.is_none()
            && spec.args.iter().any(|a| a.contains("%{gcc_toolchain}"))
        {
            let reason = "no GCC oracle, so no `%{gcc_toolchain}` (the test needs GCC's libstdc++)";
            return Some(reason.to_owned());
        }
        let needs_modules = |s: &str| s.contains("%{libcxx_modules}");
        if self.cfg.libcxx_modules.is_none()
            && (spec.args.iter().any(|a| needs_modules(a))
                || spec.modules.iter().any(|(_, p)| needs_modules(&p.to_string_lossy())))
        {
            let reason = "no libc++ module sources, so no `%{libcxx_modules}` (neither the \
                          compiler nor the oracle has a libc++.modules.json)";
            return Some(reason.to_owned());
        }
        if self.cfg.meta_header.is_some() {
            return meta_header_skip(spec, source);
        }
        if self.cfg.compiler_kind == CompilerKind::Gcc && includes_kiln_meta(source) {
            return stand_in_skip(GCC_MODE, spec, source);
        }
        if self.cfg.debug_sweep.is_some() {
            return debug_sweep_skip(spec);
        }
        if self.cfg.written_ref_keys_sweep {
            return written_ref_keys_sweep_skip(spec, source, self.cfg.llvm_major);
        }
        if self.cfg.bmi_kind.is_some() && spec.modules.is_empty() && spec.header_units.is_empty() {
            return Some("no `module:` or `header-unit:` lines (`--bmi-kind`)".to_owned());
        }
        if self.cfg.pch_diff.is_some() {
            let synthetic = self.cfg.pch_synthetic.is_some();
            return pch_diff::pch_diff_skip(spec, source, self.case, synthetic);
        }
        None
    }

    /// Builds a compile-kind test's `module:` units for the compiler under
    /// test (a `run` test builds them with its program); `Some` is the
    /// verdict when that fails.
    fn prebuild_modules(&mut self, spec: &TestSpec) -> Option<(Status, Option<String>, String)> {
        if spec.expect == Expect::Run {
            return None;
        }
        let p = self.build_modules(&self.cfg.compiler.clone(), spec, false, None).err()?;
        Some(Self::verdict(p))
    }

    /// The verdict of a failed prebuild step.
    fn verdict(p: Problem) -> (Status, Option<String>, String) {
        match p {
            Problem::Killed { mib, details } => {
                (Status::Killed, Some(format!("memory limit {mib} MiB")), details)
            }
            Problem::Fail(d) | Problem::Broken(d) => (Status::Error, None, d),
        }
    }

    /// Builds a `pch:` test's precompiled headers before anything else:
    /// the compiler under test's (a rejection fails the test) and a clang
    /// oracle's (a rejection makes it broken). `Some` is the verdict when
    /// a build fails.
    fn prebuild_pch(&mut self, spec: &TestSpec) -> Option<(Status, Option<String>, String)> {
        spec.pch.as_ref()?;
        if let Err(p) = self.build_pch(&self.cfg.compiler.clone(), spec, None) {
            return Some(match p {
                Problem::Fail(d) => (Status::Fail, None, d),
                p => Self::verdict(p),
            });
        }
        // A test that is not compared with the clang oracle (`oracle:
        // none`, implied by `skip(clang)`) needs no oracle header.
        if !spec.oracle {
            return None;
        }
        let oracle = self.cfg.oracle.clone().filter(|_| self.cfg.oracle_kind.speaks_clang())?;
        self.build_pch(&oracle, spec, None).err().map(Self::verdict)
    }

    /// Subdirectory of `self.dir` holding prebuilt artifacts (`.pcm`, `.pch`,
    /// `main-hu.pcm`) during `--written-ref-keys-sweep`, keeping keys-on and
    /// keys-off outputs strictly separate so keys-off never reuses or
    /// overwrites keys-on BMIs or PCHs.
    fn keys_sweep_artifact_dir(&self) -> PathBuf {
        self.dir.join(if self.keys_sweep_plain { "keys-off" } else { "keys-on" })
    }

    /// Directory where `program`'s prebuilt artifacts (`.pcm`, `.pch`,
    /// `main-hu.pcm`) live.
    fn artifact_dir(&self, oracle: bool) -> PathBuf {
        if self.cfg.written_ref_keys_sweep && !oracle {
            self.keys_sweep_artifact_dir()
        } else {
            self.dir.clone()
        }
    }

    /// Ensures [`Self::artifact_dir`] exists before writing a `.pcm` or `.pch`.
    fn artifact_scratch(&self, oracle: bool) -> Result<PathBuf, Problem> {
        let dir = self.artifact_dir(oracle);
        fs::create_dir_all(&dir)
            .map_err(|e| Problem::Broken(format!("cannot create {}: {e}", dir.display())))?;
        Ok(dir)
    }

    /// The precompiled header `program` builds from the `pch:` header
    /// (the oracle's apart).
    fn pch_file(&self, program: &Path) -> PathBuf {
        let oracle = program != self.cfg.compiler;
        self.artifact_dir(oracle).join(if oracle { "oracle-test.pch" } else { "test.pch" })
    }

    /// `<program> -std=<std> [-fclang-compat=N] <args...> -x c++-header
    /// <pch header> -o <pch file>`: the producer step of a `pch:` test
    /// (WP-1023); the test file's compile adds `-include-pch <pch file>`
    /// ([`Self::command`]).
    fn build_pch(
        &mut self,
        program: &Path,
        spec: &TestSpec,
        recorded: Option<&mut Vec<KeysSweepUnit>>,
    ) -> Result<(), Problem> {
        let Some(header) = &spec.pch else { return Ok(()) };
        let oracle = program != self.cfg.compiler;
        self.artifact_scratch(oracle)?;
        let who = if oracle { "the oracle" } else { "the compiler" };
        let src = self.module_source(header);
        if !src.is_file() {
            return Err(Problem::Broken(format!(
                "`pch: {}`: no such file {}",
                header.display(),
                src.display()
            )));
        }
        let out = self.pch_file(program);
        let mut c = Command::new(program);
        c.current_dir(&self.cfg.root);
        if self.is_kiln(program) {
            self.kiln_env(&mut c);
        }
        c.arg(format!("-std={}", spec.std));
        c.args(self.no_crash_reports(program));
        if let Some(n) = self.clang_compat(program, spec) {
            c.arg(format!("-fclang-compat={n}"));
        }
        c.args(self.args_for(program, spec));
        // Match the consumer's extent option. The sweep sets both producer
        // modes itself. In normal mode some fixtures need an unrecorded PCH.
        if self.is_kiln(program) && self.cfg.written_ref_keys_sweep {
            self.verify_written_refs(&mut c, spec);
        } else if self.is_kiln(program) {
            if spec.pch_no_ref_verifier {
                c.env_remove("KILN_VERIFY_WRITTEN_REFS");
            }
            if spec.written_refs.is_some() && self.cfg.pch_diff.is_none() {
                c.arg("-fkiln-decl-extents");
            }
        }
        // A consumer that records odr-use records refuses a prefix built
        // without them (spec/ast.md §29.6.11).
        if self.is_kiln(program) && spec.odr_uses.is_some() && !self.cfg.written_ref_keys_sweep {
            c.arg("-fkiln-odr-uses");
        }
        let lang = if self.case.lang == Lang::C { "c-header" } else { "c++-header" };
        c.args(["-x", lang]).arg(&src).arg("-o").arg(&out);
        let o = self.exec(who, &c, self.cfg.compile_timeout)?;
        let stderr = o.stderr_str();
        let label = format!("precompiled header `{}`", header.display());
        if let Some(rec) = recorded {
            check_keys_sweep_health(&label, &o, !self.keys_sweep_plain)?;
            rec.push(KeysSweepUnit { label, stderr: stderr.clone(), ok: o.success() });
        }
        if o.success() && !stderr.contains("panicked at") {
            return Ok(());
        }
        let msg = format!(
            "{who} could not build the precompiled header {} ({})\n{}",
            header.display(),
            o.describe_end(),
            indent(&stderr)
        );
        Err(if oracle { Problem::Broken(msg) } else { Problem::Fail(msg) })
    }

    /// The test's source and its parsed directives, or the ERROR result.
    fn read_spec(&self) -> Result<(String, TestSpec), (Status, Option<String>, String)> {
        let source = match fs::read(&self.case.path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => return Err((Status::Error, None, format!("cannot read test: {e}"))),
        };
        match directives::parse(&source, self.case.lang) {
            Ok(s) => Ok((source, s)),
            Err(errs) => {
                let mut d = String::from("malformed directives:\n");
                for e in errs {
                    let _ = writeln!(d, "  {e}");
                }
                Err((Status::Error, None, d))
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "top-level test evaluation and mode dispatch")]
    fn evaluate(&mut self) -> (Status, Option<String>, String) {
        let (source, spec) = match self.read_spec() {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Some(n) = spec.mem_mib {
            let budget = MemLimit { mib: n };
            self.mem_limit = Some(self.mem_limit.map_or(budget, |l| l.min(budget)));
        }
        let kind = self.cfg.compiler_kind;
        if let Some(r) = spec.skip_reason(kind) {
            return (Status::Skip, Some(r.to_owned()), String::new());
        }
        // The compiler under test (and the oracle) target this host unless
        // the test pins a `--target`.
        if let Some(r) = spec.unmet_requirement(
            std::env::consts::ARCH,
            &self.clangs_run(&spec),
            &self.llvms_run(&spec),
        ) {
            return (Status::Skip, Some(r), String::new());
        }
        if spec.requires_sanitizer_runtime
            && let Some(r) = self.missing_sanitizer_runtime(&spec)
        {
            let (status, why) = sanitizer_runtime_gate(r, self.cfg.require_sanitizer_runtime);
            return (status, Some(why), String::new());
        }
        if spec.requires_bmi_image && self.cfg.bmi_kind == Some(1) {
            let reason =
                "requires bmi-image; `--bmi-kind 1` module files carry no declaration image";
            return (Status::Skip, Some(reason.to_owned()), String::new());
        }
        if let Some(reason) = self.mode_skip(&spec, &source) {
            return (Status::Skip, Some(reason), String::new());
        }
        if let Some(reason) = unsupported_by(&spec, kind) {
            return (Status::Skip, Some(reason), String::new());
        }
        if !self.cfg.written_ref_keys_sweep
            && let Some(reason) = self.clang_unit_skip(&spec)
        {
            return (Status::Skip, Some(reason), String::new());
        }
        if kind == CompilerKind::Gcc
            && let Some(reason) = gcc_module_syntax(&spec, &source)
        {
            return (Status::Skip, Some(reason), String::new());
        }
        if let Some((status, why)) = debugger_gate(&spec, self.cfg.require_debuggers) {
            return (status, Some(why), String::new());
        }
        if let Some(dump) = DumpKind::of(spec.expect) {
            let name = dump.expect();
            if !kind.speaks_clang() {
                let reason =
                    format!("not supported by this compiler (`{name}` needs kiln or clang)");
                return (Status::Skip, Some(reason), String::new());
            }
            // The PCH differential compares kiln's own two IRs (WP-1395), and
            // `--written-ref-keys-sweep` checks syntax+keys without an oracle.
            if self.cfg.oracle.is_none()
                && self.cfg.pch_diff.is_none()
                && !self.cfg.written_ref_keys_sweep
            {
                let reason = format!("no oracle (`{name}` is checked against the oracle's dump)");
                return (Status::Skip, Some(reason), String::new());
            }
        }
        if let Some(reason) = self.gcc_rejected_flags(&spec) {
            return (Status::Skip, Some(reason), String::new());
        }
        if self.cfg.written_ref_keys_sweep {
            return self.written_ref_keys_sweep(&spec, &source);
        }
        if let Some(verdict) = self.prebuild_modules(&spec) {
            return verdict;
        }
        if let Some(verdict) = self.prebuild_pch(&spec) {
            return verdict;
        }
        if let Some(sweep) = &self.cfg.debug_sweep {
            return self.debug_sweep(&spec, sweep.dwarfdump.as_deref());
        }
        if let Some(mode) = self.cfg.pch_diff {
            return self.pch_diff(&spec, &source, mode);
        }
        let outcome = match spec.expect {
            Expect::CompileOk => self.compile_ok(&spec),
            Expect::CompileFail => self.compile_fail(&spec),
            Expect::Run => self.run(&spec),
            Expect::Pp => self.pp(&spec),
            Expect::Ast => self.ast(&spec),
            Expect::Layout => self.dump(&spec, DumpKind::Layout),
            Expect::Vtables => self.dump(&spec, DumpKind::Vtables),
            Expect::Ir => self.dump(&spec, DumpKind::Ir),
            Expect::NoCrash => self.no_crash(&spec),
            Expect::Cfg => self.cfg_dump(&spec),
            Expect::Debugger => self.debugger(&spec),
            Expect::Ice => self.ice(&spec),
        };
        let outcome = self.with_gcc_verdict(&spec, outcome);
        // Budgets are checked once the kind's own checks pass.
        let outcome = outcome.and_then(|()| self.check_budgets(&spec));
        let xfail = spec.xfail_reason(kind).map(str::to_owned);
        match (outcome, xfail) {
            (Ok(()), None) => (Status::Pass, None, String::new()),
            (Ok(()), Some(r)) => (
                Status::XPass,
                Some(r),
                "test passed but is marked xfail for this compiler; remove the marker".into(),
            ),
            (Err(Problem::Fail(d)), None) => (Status::Fail, None, d),
            (Err(Problem::Fail(d)), Some(r)) => (Status::XFail, Some(r), d),
            (Err(Problem::Broken(d)), r) => (Status::Error, r, d),
            (Err(Problem::Killed { mib, details }), _) => {
                (Status::Killed, Some(format!("memory limit {mib} MiB")), details)
            }
        }
    }

    /// The clangs `spec` runs, for `requires: clang>=`: the compiler under
    /// test when it is clang, and the oracle when it is clang and the test
    /// compares with it.
    fn clangs_run(&self, spec: &TestSpec) -> Vec<directives::ClangRun<'static>> {
        let mut out = Vec::new();
        if self.cfg.compiler_kind == CompilerKind::Clang {
            out.push(directives::ClangRun {
                role: "the compiler",
                version: self.cfg.compiler_clang,
            });
        }
        if spec.oracle && self.cfg.oracle.is_some() && self.cfg.oracle_kind == CompilerKind::Clang {
            out.push(directives::ClangRun { role: "the oracle", version: self.cfg.oracle_clang });
        }
        out
    }

    /// `requires: sanitizer-runtime` (WP-1032): why the test cannot link
    /// against the undefined-behaviour and address sanitizer runtimes,
    /// if it cannot. The clangs that
    /// link its program are kiln's linker driver (`<llvm_dir>/bin/clang++`)
    /// when kiln compiles it, and every clang it runs; each must find
    /// `libclang_rt.{ubsan_standalone,asan}` for the host (compiler-rt is
    /// a separate package, `libclang-rt-N-dev`, on Debian).
    fn missing_sanitizer_runtime(&self, spec: &TestSpec) -> Option<String> {
        let mut linkers: Vec<(&str, PathBuf)> = Vec::new();
        let kiln_oracle =
            spec.oracle && self.cfg.oracle.is_some() && self.cfg.oracle_kind == CompilerKind::Kiln;
        if self.cfg.compiler_kind == CompilerKind::Kiln || kiln_oracle {
            linkers.push(("kiln's linker", self.cfg.llvm_dir.join("bin/clang++")));
        }
        if self.cfg.compiler_kind == CompilerKind::Clang {
            linkers.push(("the compiler", self.cfg.compiler.clone()));
        }
        if let Some(o) = &self.cfg.oracle
            && spec.oracle
            && self.cfg.oracle_kind == CompilerKind::Clang
        {
            linkers.push(("the oracle", o.clone()));
        }
        linkers.into_iter().find(|(_, c)| !has_sanitizer_runtime(c)).map(|(role, c)| {
            format!(
                "requires sanitizer-runtime; {role} ({}) has no UBSan/ASan runtime",
                c.display()
            )
        })
    }

    /// The LLVM backends that consume `spec`'s IR, for `requires: llvm>=`:
    /// kiln's (`llvm_dir`) when kiln compiles it, and every clang it runs
    /// (a clang's major is its LLVM's).
    fn llvms_run(&self, spec: &TestSpec) -> Vec<directives::LlvmRun<'static>> {
        let kiln_oracle =
            spec.oracle && self.cfg.oracle.is_some() && self.cfg.oracle_kind == CompilerKind::Kiln;
        let mut out = Vec::new();
        if self.cfg.compiler_kind == CompilerKind::Kiln || kiln_oracle {
            out.push(directives::LlvmRun {
                role: "kiln's backend",
                major: Some(self.cfg.llvm_major),
            });
        }
        out.extend(
            self.clangs_run(spec)
                .into_iter()
                .map(|c| directives::LlvmRun { role: c.role, major: c.version.map(|v| v[0]) }),
        );
        out
    }

    /// `<program> [-x lang] -std=<std> <mode...> <args...> <file> [-o out]`.
    fn command(
        &self,
        program: &Path,
        spec: &TestSpec,
        mode: &[&str],
        out: Option<&Path>,
    ) -> Command {
        // A clang++ compiles a C test as its C driver does (WP-1275).
        let exe = match self.case.lang {
            Lang::C if !self.is_kiln(program) => c_driver(program),
            _ => program.to_owned(),
        };
        let mut c = Command::new(exe);
        crate::util::isolate_caches(&mut c);
        c.current_dir(&self.cfg.root);
        if self.is_kiln(program) {
            self.kiln_env(&mut c);
        }
        // `as-header-unit`: the test file is built as a header unit in
        // place of `-fsyntax-only` (WP-1802).
        let header_unit = spec.as_header_unit && mode.first() == Some(&"-fsyntax-only");
        match (self.case.lang, self.case.is_header) {
            (Lang::C, _) => {
                c.args(["-x", "c"]);
            }
            (Lang::Cxx, true) if !header_unit => {
                c.args(["-x", "c++"]);
            }
            (Lang::Cxx, _) => {}
        }
        c.arg(format!("-std={}", spec.std));
        // A crashing test must not leave a reproducer in $TMPDIR, nor a
        // crashing clang oracle (spec/harness.md "Crashes", "Oracle crash
        // retry"); `expect: ice` turns it back on in `mode`, and a test's
        // own `args:` come last and win.
        c.args(self.no_crash_reports(program));
        let gcc = self.gcc_under_test(program);
        let args = self.args_for(program, spec);
        let mode: Vec<String> = mode
            .iter()
            .map(|m| if header_unit && *m == "-fsyntax-only" { "-fmodule-header=user" } else { m })
            .map(|m| (*m).to_owned())
            .collect();
        c.args(self.flags_for(program, &mode));
        if let Some(n) = self.clang_compat(program, spec) {
            c.arg(format!("-fclang-compat={n}"));
        }
        if program == self.cfg.compiler {
            c.args(self.meta_header_flags(true));
        }
        c.args(self.gcc_stand_in(program));
        c.args(&args);
        c.args(self.module_flags(program, spec, spec.modules.len()));
        if spec.pch.is_some() {
            c.arg("-include-pch").arg(self.pch_file(program));
        }
        match &self.pch_src {
            Some(src) if program == self.cfg.compiler => {
                c.args(&self.pch_flags);
                if self.pch_consumer.snapshot_timing {
                    c.env(crate::util::pch_diff::SNAPSHOT_TIMING_ENV, "1");
                }
                if self.pch_consumer.iquote {
                    c.arg("-iquote").arg(self.test_dir());
                }
                c.arg(src);
            }
            _ if header_unit => {
                c.args(["-x", "c++-user-header"]).arg(&self.case.name);
            }
            _ => {
                c.arg(&self.case.name);
            }
        }
        if let Some(o) = out {
            c.arg("-o").arg(o);
        } else if header_unit {
            // A scratch directory that cannot be made fails the compile's
            // write, which the test then reports.
            let oracle = program != self.cfg.compiler;
            let dir = self.artifact_scratch(oracle).unwrap_or_else(|_| self.artifact_dir(oracle));
            let name = if oracle { "oracle-main-hu.pcm" } else { "main-hu.pcm" };
            c.arg("-o").arg(dir.join(name));
        }
        if gcc && out.is_some() && gcc_links(&mode, &args) {
            c.arg(GCC_LINK_LIB);
        }
        c
    }

    /// Whether `program` is GCC as the compiler under test (spec/harness.md
    /// "GCC as the compiler under test").
    fn gcc_under_test(&self, program: &Path) -> bool {
        program == self.cfg.compiler && self.cfg.compiler_kind == CompilerKind::Gcc
    }

    /// `flags` (the mode's or the test's) as `program` takes them: in GCC's
    /// spelling for GCC under test (`oracle::gcc_args_with`, with that
    /// GCC's warning list), else unchanged. Every command of GCC under test
    /// goes through this (WP-1261).
    fn flags_for(&self, program: &Path, flags: &[String]) -> Vec<String> {
        let warnings = self
            .gcc_under_test(program)
            .then(|| GccWarnings::of(program, self.case.lang == Lang::C))
            .flatten();
        compiler_flags(self.gcc_under_test(program), warnings.as_deref(), flags)
    }

    /// The test's `args:`, placeholders substituted, as `program` takes
    /// them ([`Self::flags_for`]).
    fn args_for(&self, program: &Path, spec: &TestSpec) -> Vec<String> {
        let args: Vec<String> =
            spec.args.iter().map(|a| directives::substitute(a, |n| self.placeholder(n))).collect();
        self.flags_for(program, &args)
    }

    /// For GCC under test, the stand-in `kiln_meta.h`'s directory first on
    /// the include path, so GCC reads it over its own `<meta>`
    /// (spec/harness.md "GCC as the compiler under test"); else nothing.
    fn gcc_stand_in(&self, program: &Path) -> Option<String> {
        self.gcc_under_test(program)
            .then(|| format!("-I{}", stand_in_dir(&self.cfg.root).display()))
    }

    /// For GCC under test, why it cannot run the test at all: the test's
    /// `args:`, in GCC's spelling ([`Self::args_for`]), still hold a flag
    /// GCC has no equivalent for (`-fsanitize=cfi`, `-flto=thin`,
    /// `--target=`, `-fsanitize-ignorelist=`, ...). One `-fsyntax-only`
    /// compile of a one-line file with those flags tells: an error not
    /// located in a file (`g++: error: unrecognized command-line option
    /// ...`, `cc1plus: error: ...`) skips the test with that line, rather
    /// than failing it on a flag it never passes to GCC raw (WP-1261). A
    /// probe that fails otherwise, or cannot run, lets the test run.
    fn gcc_rejected_flags(&mut self, spec: &TestSpec) -> Option<String> {
        let program = self.cfg.compiler.clone();
        if !self.gcc_under_test(&program) || spec.args.is_empty() {
            return None;
        }
        let (lang, ext) = if self.case.lang == Lang::C { ("c", "c") } else { ("c++", "cpp") };
        let probe = self.scratch().ok()?.join(format!("gcc-flag-probe.{ext}"));
        fs::write(&probe, "typedef int kiln_probe_t;\n").ok()?;
        let mut c = Command::new(&program);
        crate::util::isolate_caches(&mut c);
        c.current_dir(&self.cfg.root);
        c.arg(format!("-std={}", spec.std)).arg("-fsyntax-only");
        c.args(self.gcc_stand_in(&program));
        c.args(self.args_for(&program, spec));
        c.args(["-x", lang]).arg(&probe);
        let shown = Shown(&c).to_string();
        let o = self.run_capped(&shown, &c, None, None, self.cfg.compile_timeout).ok()?;
        if o.success() {
            return None;
        }
        let stderr = o.stderr_str();
        let line = stderr
            .lines()
            .find(|l| l.split_once(": error: ").is_some_and(|(at, _)| !at.contains(':')))?;
        Some(format!("GCC under test: GCC rejects the test's flags ({})", line.trim()))
    }

    /// `-fno-crash-diagnostics` for a compile by kiln or a clang, as the
    /// compiler under test or the oracle (WP-1264): a crash must not leave
    /// reproducer files in `$TMPDIR` (spec/harness.md "Crashes"). GCC has
    /// no such flag (it writes no reproducer).
    fn no_crash_reports(&self, program: &Path) -> Option<&'static str> {
        let clang_like = (program == self.cfg.compiler && self.cfg.compiler_kind.speaks_clang())
            || (self.cfg.oracle.as_deref() == Some(program) && self.cfg.oracle_kind.speaks_clang());
        clang_like.then_some("-fno-crash-diagnostics")
    }

    /// The `module:` source of `path` (relative to the test's directory).
    fn module_source(&self, path: &Path) -> PathBuf {
        // A `%{libcxx_modules}` path is absolute once substituted.
        let path = directives::substitute(&path.to_string_lossy(), |n| self.placeholder(n));
        self.case.path.parent().unwrap_or(&self.cfg.root).join(path)
    }

    /// Separate compilation of the module units (spec/modules.md §11.7):
    /// `run` tests with `module:`, `unit:` or `header-unit:` lines, and
    /// `two-step`; under `--bmi-kind` and `--pch-diff`, every test with
    /// `module:` lines (kiln's in-process build of a unit reads the
    /// importer's `-include-pch`, as it reads its `-include`s, and a PCH
    /// before `module;` is an error; spec/harness.md "PCH differential"),
    /// and under `--bmi-kind` every test with `header-unit:` lines.
    fn two_step(&self, spec: &TestSpec) -> bool {
        spec.two_step
            || (spec.expect == Expect::Run
                && (!spec.modules.is_empty()
                    || !spec.units.is_empty()
                    || !spec.header_units.is_empty()))
            || ((self.cfg.bmi_kind.is_some() || self.cfg.pch_diff.is_some())
                && !spec.modules.is_empty())
            || (self.cfg.bmi_kind.is_some() && !spec.header_units.is_empty())
    }

    /// The `-fmodule-file=<name>=<file>` flags of the first `n` `module:`
    /// lines for `program`: kiln builds each from its source unless the
    /// test is [two-step](Self::two_step); otherwise `program` reads the
    /// module file [`Self::build_modules`] wrote.
    /// It also gets `-fmodule-file=<file>` for each `header-unit:` first
    /// ([`Self::build_header_units`]), except kiln single-step, which
    /// builds header units in-process and gets nothing for them.
    fn module_flags(&self, program: &Path, spec: &TestSpec, n: usize) -> Vec<std::ffi::OsString> {
        let kiln = self.is_kiln(program);
        let source = kiln && !self.two_step(spec);
        let oracle = program != self.cfg.compiler;
        let header_units = if source { 0 } else { spec.header_units.len() };
        let hu = (0..header_units).map(|i| {
            let mut f = std::ffi::OsString::from("-fmodule-file=");
            f.push(self.header_unit_bmi(i, oracle));
            f
        });
        let mut flags: Vec<std::ffi::OsString> = hu
            .chain(spec.modules[..n].iter().map(|(name, path)| {
                let file = if source { self.module_source(path) } else { self.bmi(name, oracle) };
                let mut f = std::ffi::OsString::from(format!("-fmodule-file={name}="));
                f.push(file);
                f
            }))
            .collect();
        if self.cfg.bmi_image && !oracle && !source && kiln {
            flags.push("-fkiln-bmi-image".into());
        }
        flags
    }

    /// The module file of `header-unit:` line `i` (the oracle's apart).
    fn header_unit_bmi(&self, i: usize, oracle: bool) -> PathBuf {
        self.artifact_dir(oracle).join(if oracle {
            format!("oracle-hu{i}.pcm")
        } else {
            format!("hu{i}.pcm")
        })
    }

    /// Builds each `header-unit:` into a module file for a clang
    /// `program`: `<program> -std=<std> <args...> -fmodule-header=user -x
    /// c++-user-header <path> -o <file>` (a quoted path, relative to the
    /// test's directory), or `-fmodule-header=system -x c++-system-header
    /// <name>` (an angled name). Kiln builds them the same way when the
    /// test is [two-step](Self::two_step) (with its `-fclang-compat=`,
    /// `-fkiln-bmi-kind=` and `-fkiln-bmi-image` flags; WP-1802), and
    /// otherwise builds nothing: it builds a header unit in-process at its
    /// import (spec/modules.md §3; header-unit module files are §11.6). A
    /// header unit the compiler under test rejects fails the test; one the
    /// oracle rejects makes it broken.
    fn build_header_units(
        &mut self,
        program: &Path,
        spec: &TestSpec,
        mut recorded: Option<&mut Vec<KeysSweepUnit>>,
    ) -> Result<(), Problem> {
        let kiln = self.is_kiln(program);
        if spec.header_units.is_empty() || (kiln && !self.two_step(spec)) {
            return Ok(());
        }
        let oracle = program != self.cfg.compiler;
        self.artifact_scratch(oracle)?;
        let who = if oracle { "the oracle" } else { "the compiler" };
        for (i, hu) in spec.header_units.iter().enumerate() {
            let mut c = Command::new(program);
            crate::util::isolate_caches(&mut c);
            c.current_dir(&self.cfg.root);
            if kiln {
                self.kiln_env(&mut c);
            }
            c.arg(format!("-std={}", spec.std));
            c.args(self.no_crash_reports(program));
            if let Some(n) = self.clang_compat(program, spec) {
                c.arg(format!("-fclang-compat={n}"));
            }
            c.args(self.args_for(program, spec));
            if kiln {
                self.verify_written_refs(&mut c, spec);
                if let Some(k) = self.cfg.bmi_kind {
                    c.arg(format!("-fkiln-bmi-kind={k}"));
                }
                if self.cfg.bmi_image && !oracle {
                    c.arg("-fkiln-bmi-image");
                }
            }
            if hu.system {
                c.args(["-fmodule-header=system", "-x", "c++-system-header", &hu.name]);
            } else {
                let src = self.module_source(Path::new(&hu.name));
                if !src.is_file() {
                    return Err(Problem::Broken(format!(
                        "`header-unit: \"{}\"`: no such file {}",
                        hu.name,
                        src.display()
                    )));
                }
                c.args(["-fmodule-header=user", "-x", "c++-user-header"]).arg(&src);
            }
            c.arg("-o").arg(self.header_unit_bmi(i, oracle));
            let o = self.exec(who, &c, self.keys_sweep_module_timeout())?;
            let stderr = o.stderr_str();
            let (open, close) = if hu.system { ('<', '>') } else { ('"', '"') };
            let label = format!("header unit {open}{}{close}", hu.name);
            if let Some(rec) = recorded.as_deref_mut() {
                check_keys_sweep_health(&label, &o, !self.keys_sweep_plain)?;
                rec.push(KeysSweepUnit {
                    label: label.clone(),
                    stderr: stderr.clone(),
                    ok: o.success(),
                });
            }
            if !o.success() {
                let msg = format!(
                    "{who} could not build {label} ({})\n{}",
                    o.describe_end(),
                    indent(&stderr)
                );
                return Err(if oracle { Problem::Broken(msg) } else { Problem::Fail(msg) });
            }
        }
        Ok(())
    }

    /// The module file of unit `name` (the oracle's apart).
    fn bmi(&self, name: &str, oracle: bool) -> PathBuf {
        let stem = name.replace(':', "-");
        self.artifact_dir(oracle).join(if oracle {
            format!("oracle-{stem}.pcm")
        } else {
            format!("{stem}.pcm")
        })
    }

    /// The object of module unit `name` or of `unit:` file `i`.
    fn unit_object(&self, stem: &str, oracle: bool) -> PathBuf {
        self.dir.join(if oracle { format!("oracle-{stem}.o") } else { format!("{stem}.o") })
    }

    /// Compiles each `module:` unit in order, with the test's `-std` and
    /// `args:` and the earlier units' module files, into the scratch
    /// directory: a module file (`--precompile -x c++-module`), and with
    /// `objects` also its object (kiln: `-c -fmodule-output=`; clang: `-c`
    /// of the module file, its two-phase build). Kiln builds nothing
    /// unless the test is [two-step](Self::two_step). Returns the objects.
    /// A unit the compiler under test rejects fails the test; one the
    /// oracle rejects makes it broken.
    fn build_modules(
        &mut self,
        program: &Path,
        spec: &TestSpec,
        objects: bool,
        mut recorded: Option<&mut Vec<KeysSweepUnit>>,
    ) -> Result<Vec<PathBuf>, Problem> {
        self.build_header_units(program, spec, recorded.as_deref_mut())?;
        if spec.modules.is_empty() || (self.is_kiln(program) && !self.two_step(spec)) {
            return Ok(Vec::new());
        }
        let oracle = program != self.cfg.compiler;
        self.artifact_scratch(oracle)?;
        if objects {
            self.scratch()?;
        }
        let who = if oracle { "the oracle" } else { "the compiler" };
        let kiln = self.is_kiln(program);
        let mut out = Vec::new();
        for (i, (name, path)) in spec.modules.iter().enumerate() {
            let src = self.module_source(path);
            if !src.is_file() {
                return Err(Problem::Broken(format!(
                    "`module: {name}={}`: no such file {}",
                    path.display(),
                    src.display()
                )));
            }
            let bmi = self.bmi(name, oracle);
            let obj = self.unit_object(&name.replace(':', "-"), oracle);
            let base = |c: &mut Command| {
                c.current_dir(&self.cfg.root);
                if kiln {
                    self.kiln_env(c);
                    self.verify_written_refs(c, spec);
                }
                c.arg(format!("-std={}", spec.std));
                c.args(self.no_crash_reports(program));
                if let Some(n) = self.clang_compat(program, spec) {
                    c.arg(format!("-fclang-compat={n}"));
                }
                c.args(self.args_for(program, spec));
                c.args(self.module_flags(program, spec, i));
                if let (true, Some(k)) = (kiln, self.cfg.bmi_kind) {
                    c.arg(format!("-fkiln-bmi-kind={k}"));
                }
            };
            let mut steps = Vec::new();
            let mut c = Command::new(program);
            crate::util::isolate_caches(&mut c);
            base(&mut c);
            if kiln && objects {
                let mut f = std::ffi::OsString::from("-fmodule-output=");
                f.push(&bmi);
                c.arg(f).args(["-c", "-x", "c++-module"]).arg(&src).arg("-o").arg(&obj);
                steps.push(c);
            } else {
                c.args(["--precompile", "-x", "c++-module"]).arg(&src).arg("-o").arg(&bmi);
                steps.push(c);
                if objects {
                    let mut c = Command::new(program);
                    crate::util::isolate_caches(&mut c);
                    base(&mut c);
                    c.arg("-c").arg(&bmi).arg("-o").arg(&obj);
                    steps.push(c);
                }
            }
            let label = format!("module `{name}`");
            for c in &steps {
                let o = self.exec(who, c, self.keys_sweep_module_timeout())?;
                let stderr = o.stderr_str();
                if let Some(rec) = recorded.as_deref_mut() {
                    check_keys_sweep_health(&label, &o, !self.keys_sweep_plain)?;
                    rec.push(KeysSweepUnit {
                        label: label.clone(),
                        stderr: stderr.clone(),
                        ok: o.success(),
                    });
                }
                let crashed = stderr.contains("panicked at");
                if !o.success() || crashed {
                    let msg = format!(
                        "{who} could not build {label} ({})\n{}",
                        o.describe_end(),
                        indent(&stderr)
                    );
                    return Err(if oracle { Problem::Broken(msg) } else { Problem::Fail(msg) });
                }
            }
            if objects {
                out.push(obj);
            }
        }
        Ok(out)
    }

    /// A [two-step](Self::two_step) `run` build by `program` into `exe`:
    /// the module units ([`Self::build_modules`]), the test file and each
    /// `unit:` file to objects against the module files, then one link.
    /// Returns the test file's compile (its diagnostics are checked), or
    /// that of the first step that failed.
    fn build_two_step(
        &mut self,
        program: &Path,
        spec: &TestSpec,
        exe: &Path,
    ) -> Result<Output, Problem> {
        let oracle = program != self.cfg.compiler;
        let who = if oracle { "the oracle" } else { "the compiler" };
        let mut objects = self.build_modules(program, spec, true, None)?;
        let test_obj = self.unit_object("test", oracle);
        let main = self.command(program, spec, &["-c"], Some(&test_obj));
        let main_out = self.exec(who, &main, self.cfg.compile_timeout)?;
        if !main_out.success() {
            return Ok(main_out);
        }
        for (i, unit) in spec.units.iter().enumerate() {
            let src = self.module_source(unit);
            // A `clang-unit:` file is compiled by the foreign clang, as is
            // (no kiln flags; WP-1523).
            let foreign = spec.unit_by_clang.get(i).copied().unwrap_or(false);
            let program = &match self.foreign_clang() {
                Some(c) if foreign => c,
                _ => program.to_owned(),
            };
            let obj = self.unit_object(&format!("unit{i}"), oracle);
            // A unit in the other language (a `.c` unit of a C++ test, a
            // C++ unit of a `.c` test) is compiled as that language at its
            // default standard (WP-1275).
            let lang = if src.extension().is_some_and(|x| x == "c") { Lang::C } else { Lang::Cxx };
            let other = lang != self.case.lang;
            let kiln = self.is_kiln(program);
            let mut c = Command::new(if lang == Lang::C && !kiln {
                c_driver(program)
            } else {
                program.to_owned()
            });
            crate::util::isolate_caches(&mut c);
            c.current_dir(&self.cfg.root);
            if kiln {
                self.kiln_env(&mut c);
            }
            // kiln++ compiles a `.c` file as C++ unless told otherwise.
            if lang == Lang::C {
                c.args(["-x", "c"]);
            } else if other {
                c.args(["-x", "c++"]);
            }
            match (other, lang) {
                (true, Lang::C) => c.arg("-std=c17"),
                (true, Lang::Cxx) => c.arg("-std=c++26"),
                (false, _) => c.arg(format!("-std={}", spec.std)),
            };
            c.args(self.no_crash_reports(program));
            if let Some(n) = self.clang_compat(program, spec) {
                c.arg(format!("-fclang-compat={n}"));
            }
            c.args(self.gcc_stand_in(program));
            c.args(self.args_for(program, spec));
            if !foreign {
                c.args(self.module_flags(program, spec, spec.modules.len()));
            }
            c.arg("-c").arg(&src).arg("-o").arg(&obj);
            let o = self.exec(who, &c, self.cfg.compile_timeout)?;
            if !o.success() {
                return Ok(o);
            }
            objects.push(obj);
        }
        objects.push(test_obj);
        let mut link = Command::new(program);
        link.current_dir(&self.cfg.root);
        if self.is_kiln(program) {
            self.kiln_env(&mut link);
        }
        let gcc = self.gcc_under_test(program);
        if !gcc {
            // The test's compile flags reach the link too; clang would warn
            // about each one it does not use. GCC has no such warning, and
            // no `-Qunused-arguments` (it rejects the flag; WP-1261).
            link.arg("-Qunused-arguments");
        }
        link.args(self.args_for(program, spec));
        link.args(&objects).arg("-o").arg(exe);
        if gcc {
            link.arg(GCC_LINK_LIB);
        }
        let o = self.exec(who, &link, self.cfg.compile_timeout)?;
        if spec.link_fails {
            // `link: fail`: the link failing is the expected outcome.
            if o.success() {
                let msg = format!("{who} linked the program; the test expects `link: fail`");
                return Err(if oracle { Problem::Broken(msg) } else { Problem::Fail(msg) });
            }
            return Ok(main_out);
        }
        if !o.success() {
            return Ok(o);
        }
        Ok(main_out)
    }

    /// Why a test with `clang-unit:` lines cannot run: no clang to
    /// compile them ([`Self::foreign_clang`]).
    fn clang_unit_skip(&self, spec: &TestSpec) -> Option<String> {
        (spec.unit_by_clang.contains(&true) && self.foreign_clang().is_none())
            .then(|| "`clang-unit:` needs a clang (the oracle or the compiler)".to_owned())
    }

    /// The clang that compiles a test's `clang-unit:` files (WP-1523):
    /// the oracle when it is clang (what the oracle lanes run), else the
    /// compiler under test when it is clang; `None` (the test SKIPs)
    /// otherwise.
    fn foreign_clang(&self) -> Option<PathBuf> {
        if self.cfg.oracle_kind == CompilerKind::Clang
            && let Some(o) = &self.cfg.oracle
        {
            return Some(o.clone());
        }
        (self.cfg.compiler_kind == CompilerKind::Clang).then(|| self.cfg.compiler.clone())
    }

    /// The `-fclang-compat=<major>` kiln is run with: the oracle clang's
    /// major version, so kiln answers the feature queries as the oracle
    /// does (`spec/harness.md` "Oracle"; WP-263). `None` when
    /// `program` is not kiln or no clang oracle is configured. A test
    /// whose `requires: clang>=N` / `clang<N` the oracle does not meet
    /// runs kiln alone, imitating the clang it requires: the nearest
    /// level kiln has on that side ([`crate::oracle::SUPPORTED`]).
    /// `--written-ref-keys-sweep` runs no oracle and takes the release of
    /// `KILN_ORACLE` instead (WP-6250), which every test it sweeps meets
    /// ([`written_ref_keys_sweep_skip`]).
    fn clang_compat(&self, program: &Path, spec: &TestSpec) -> Option<u32> {
        let kiln = program == self.cfg.compiler && self.cfg.compiler_kind == CompilerKind::Kiln;
        if !kiln {
            return None;
        }
        let release = if self.cfg.written_ref_keys_sweep {
            self.cfg.llvm_major
        } else if self.cfg.oracle_kind == CompilerKind::Clang {
            self.cfg.oracle_clang.map(|v| v[0])?
        } else {
            return None;
        };
        Some(compat_for(release, spec.requires_clang, spec.requires_clang_below))
    }

    /// The header-differential mode's flags, ahead of the test's `args:`:
    /// the compatibility headers' directory first on the include path (so
    /// `"kiln_meta.h"` is theirs) and, for kiln (`toolchain`), the GCC
    /// installation whose libstdc++ has `<meta>`. Empty outside the mode.
    fn meta_header_flags(&self, toolchain: bool) -> Vec<String> {
        let (Some(dir), Some(gcc)) = (&self.cfg.meta_header, &self.cfg.gcc_toolchain) else {
            return Vec::new();
        };
        let mut v = vec![format!("-I{}", dir.display())];
        if toolchain {
            v.push(format!("--gcc-toolchain={}", gcc.display()));
        }
        v
    }

    /// The value of an `args:` placeholder (`spec/harness.md` "Placeholders").
    fn placeholder(&self, name: &str) -> Option<String> {
        directives::Placeholders {
            root: &self.cfg.root,
            test: &self.case.path,
            gcc_toolchain: self.cfg.gcc_toolchain.as_deref(),
            libcxx_modules: self.cfg.libcxx_modules.as_deref(),
        }
        .value(name)
    }

    /// Whether `program` is kiln (as the compiler under test or the oracle).
    fn is_kiln(&self, program: &Path) -> bool {
        (program == self.cfg.compiler && self.cfg.compiler_kind == CompilerKind::Kiln)
            || (self.cfg.oracle.as_deref() == Some(program)
                && self.cfg.oracle_kind == CompilerKind::Kiln)
    }

    /// The cap of a compile by `program`: the test's cap, plus the stack
    /// kiln reserves when `program` is kiln (`spec/harness.md` "Resource
    /// limits").
    fn compile_cap(&self, program: &Path, cmd: &Command) -> Option<MemLimit> {
        let cap = self.mem_limit?;
        if !self.is_kiln(program) {
            return Some(cap);
        }
        let args: Vec<_> = cmd.get_args().collect();
        Some(cap.with_kiln_stack(&args))
    }

    /// Runs a compiler (`who`, for messages) under its cap, once. Failing to
    /// start it is broken; running out of memory under the cap is KILLED.
    /// [`Self::exec`] is this, plus the clang oracle's one retry.
    fn exec_once(
        &mut self,
        who: &str,
        cmd: &Command,
        timeout: Duration,
    ) -> Result<Output, Problem> {
        let cap = self.compile_cap(Path::new(cmd.get_program()), cmd);
        let shown = Shown(cmd).to_string();
        let r = self.run_capped(&shown, cmd, None, cap, timeout);
        let o = r.map_err(|e| Problem::Broken(format!("could not run `{shown}`: {e}")))?;
        self.check_capped(who, &o, cap)?;
        Ok(o)
    }

    /// Runs `cmd` under `cap`, logging it as `shown`.
    fn run_capped(
        &mut self,
        shown: &str,
        cmd: &Command,
        stdin: Option<&[u8]>,
        cap: Option<MemLimit>,
        timeout: Duration,
    ) -> std::io::Result<Output> {
        let kind = if self.is_kiln(Path::new(cmd.get_program())) {
            CompilerKind::Kiln
        } else {
            CompilerKind::Other
        };
        let mut capped = process::limited_compiler(cmd, cap, kind);
        let r = process::run_with_input(&mut capped, stdin, timeout);
        let limit = cap.map_or_else(String::new, |c| format!(" [mem<={} MiB]", c.mib));
        match &r {
            Ok(o) => self.log.push(format!("$ {shown}{limit}  # {}", o.describe_end())),
            Err(e) => self.log.push(format!("$ {shown}{limit}  # failed to start: {e}")),
        }
        r
    }

    /// KILLED when `o` ran out of memory under `cap`; broken when the cap
    /// could not be applied.
    fn check_capped(&self, who: &str, o: &Output, cap: Option<MemLimit>) -> Check {
        let Some(cap) = cap else { return Ok(()) };
        let stderr = o.stderr_str();
        if o.code() == Some(MemLimit::ULIMIT_FAILED)
            && stderr.lines().any(|l| l.starts_with("kiln-mem-limit:") && l.contains("ulimit"))
        {
            return Err(Problem::Broken(format!(
                "cannot apply the memory limit of {} MiB to {who}\n{}",
                cap.mib,
                indent(&stderr)
            )));
        }
        if !o.out_of_memory() {
            return Ok(());
        }
        let mib = self.mem_limit.map_or(cap.mib, |l| l.mib);
        let allowance = if cap.mib > mib {
            format!(" + {} MiB kiln stack allowance", cap.mib - mib)
        } else {
            String::new()
        };
        Err(Problem::Killed {
            mib,
            details: format!(
                "{who} ran out of memory under the {mib} MiB address-space cap{allowance} ({})\n{}",
                o.describe_end(),
                indent(&tail(&stderr, 20))
            ),
        })
    }

    /// [`set_kiln_env`] with the toolchain of this run, and
    /// [`verify_held_vars`].
    fn kiln_env(&self, cmd: &mut Command) {
        set_kiln_env(cmd, self.cfg.llvm_dir.as_ref());
        verify_held_vars(cmd);
    }

    /// Verify declarative rows in a written-reference test's source unit, or
    /// in every prebuilt unit during the keys-on pass of
    /// `--written-ref-keys-sweep` (removing the verifier env var during the
    /// keys-off pass).
    fn verify_written_refs(&self, cmd: &mut Command, spec: &TestSpec) {
        if self.cfg.written_ref_keys_sweep {
            if self.keys_sweep_plain {
                cmd.env_remove("KILN_VERIFY_WRITTEN_REFS");
            } else {
                cmd.args(["-fkiln-written-ref-keys", "-fkiln-decl-extents"])
                    .env("KILN_VERIFY_WRITTEN_REFS", "1");
            }
        } else if spec.written_refs.is_some() && self.cfg.pch_diff.is_none() {
            cmd.arg("-fkiln-decl-extents").env("KILN_VERIFY_WRITTEN_REFS", "1");
        }
    }

    /// Compile timeout for prebuilding modules or header units: under
    /// `--written-ref-keys-sweep`, module units (such as `std.cppm`) get at
    /// least 300s because recording and verifying keys adds overhead on top of
    /// full module builds.
    fn keys_sweep_module_timeout(&self) -> Duration {
        if self.cfg.written_ref_keys_sweep {
            self.cfg.compile_timeout.max(KEYS_SWEEP_MODULE_TIMEOUT)
        } else {
            self.cfg.compile_timeout
        }
    }

    /// Compile timeout for a `--written-ref-keys-sweep` unit.
    fn keys_sweep_timeout(&self, spec: &TestSpec, source: &str) -> Duration {
        keys_sweep_compile_timeout(self.cfg.compile_timeout, spec, source)
    }

    /// Runs the compiler under test and rejects timeouts and crashes.
    fn compile(
        &mut self,
        spec: &TestSpec,
        mode: &[&str],
        out: Option<&Path>,
    ) -> Result<Output, Problem> {
        let mut cmd = self.command(&self.cfg.compiler, spec, mode, out);
        // The PCH differential checks no `oven:`/`inst-report:` budget,
        // so its compiles write no report: a report option is the
        // consumer's alone and would keep a snapshot from being used
        // (WP-1395).
        let reports = self.cfg.pch_diff.is_none();
        if spec.inst_report.is_some() && reports {
            cmd.arg("-fkiln-instantiation-report=json");
        }
        // The PCH differential checks no dump: it compares the two
        // compiles' results (the table through a snapshot has its own
        // tests, spec/ast.md §18.10.5).
        if spec.written_refs.is_some() && reports {
            cmd.arg("-fkiln-dump-written-refs");
            self.verify_written_refs(&mut cmd, spec);
        }
        // The extents are carried in PCH snapshots, but the dump is a
        // single-pass flag (spec/ast.md §19.6): the PCH differential
        // checks none either.
        if spec.decl_extents.is_some() && reports {
            cmd.arg("-fkiln-dump-decl-extents");
        }
        if spec.fn_names.is_some() && reports {
            cmd.arg("-fkiln-dump-fn-names");
        }
        if spec.odr_uses.is_some() && reports {
            cmd.arg("-fkiln-dump-odr-uses");
        }
        if !spec.oven.is_empty() && reports {
            // Only kiln gets here (`evaluate` skips the rest). A stale report
            // must not pass for this compile's.
            let report = self.report_path()?;
            if report.exists() {
                fs::remove_file(&report).map_err(|e| {
                    Problem::Broken(format!("cannot remove {}: {e}", report.display()))
                })?;
            }
            let mut flag = std::ffi::OsString::from(oven_report::FLAG);
            flag.push(&report);
            cmd.arg(flag);
        }
        let o = self.exec("the compiler", &cmd, self.cfg.compile_timeout)?;
        let stderr = o.stderr_str();
        if spec.inst_report.is_some() && reports {
            self.inst_report = Some(inst_report::extract(&stderr));
        }
        if (spec.written_refs.is_some()
            || spec.decl_extents.is_some()
            || spec.fn_names.is_some()
            || spec.odr_uses.is_some())
            && reports
        {
            self.written_refs = Some(o.stdout_str());
        }
        let crashed = o.code().is_none()
            || stderr.contains("panicked at")
            || stderr.contains("internal compiler error: ")
            || stderr.contains("PLEASE submit a bug report");
        if crashed {
            let what = if o.timed_out() { "hung" } else { "crashed" };
            return Err(Problem::Fail(format!(
                "compiler {what} ({})\n{}",
                o.describe_end(),
                indent(&stderr)
            )));
        }
        Ok(o)
    }

    /// Runs the oracle compiler; any failure means the test is broken.
    fn oracle_compile(
        &mut self,
        oracle: &Path,
        spec: &TestSpec,
        mode: &[&str],
        out: Option<&Path>,
    ) -> Result<Output, Problem> {
        self.build_modules(oracle, spec, false, None)?;
        let cmd = self.command(oracle, spec, mode, out);
        let o = self.exec("the oracle", &cmd, self.cfg.compile_timeout)?;
        if o.success() {
            Ok(o)
        } else if o.timed_out() {
            Err(Problem::Broken(format!(
                "the oracle ({}) hung compiling the test ({})",
                oracle.display(),
                o.describe_end()
            )))
        } else {
            Err(Problem::Broken(format!(
                "the oracle ({}) rejected the test ({})\n{}",
                oracle.display(),
                o.describe_end(),
                indent(&o.stderr_str())
            )))
        }
    }

    fn in_test_file(&self, file: &str) -> bool {
        if file == self.case.name {
            return true;
        }
        let p = self.cfg.root.join(file);
        fs::canonicalize(p).is_ok_and(|p| p == self.case.path)
    }

    fn check_diags(&self, spec: &TestSpec, diags: &[Diagnostic]) -> Check {
        let Some(directives) = diag_directives_for(spec, self.cfg.compiler_kind) else {
            return Ok(());
        };
        let report = diag_parse::match_diags(
            &directives,
            diags,
            &|f| self.in_test_file(f),
            spec.strict_diags,
        );
        if report.is_ok() {
            Ok(())
        } else {
            Err(Problem::Fail(diag_parse::explain(&report, &directives, diags)))
        }
    }

    fn compile_ok(&mut self, spec: &TestSpec) -> Check {
        if spec.verify {
            return self.verify(spec);
        }
        let o = self.compile(spec, &["-fsyntax-only"], None)?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "expected compile-ok, but the compiler failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))
    }

    /// `verify`: the compiler's `-Xclang -verify` check of the test's
    /// `expected-*` comments must pass (exit 0), and so must the oracle's
    /// (else the comments themselves are wrong: ERROR). kiln accepts
    /// `-Xclang -verify` as clang does.
    fn verify(&mut self, spec: &TestSpec) -> Check {
        const MODE: &[&str] = &["-fsyntax-only", "-Xclang", "-verify"];
        let o = self.compile(spec, MODE, None)?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "the compiler's -verify check failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        if spec.oracle
            && let Some(oracle) = self.cfg.oracle.clone()
            && (self.cfg.compiler_kind == CompilerKind::Kiln || oracle != self.cfg.compiler)
        {
            self.oracle_compile(&oracle, spec, MODE, None)?;
        }
        Ok(())
    }

    fn compile_fail(&mut self, spec: &TestSpec) -> Check {
        let o = self.compile(spec, &["-fsyntax-only"], None)?;
        let stderr = o.stderr_str();
        if o.success() {
            return Err(Problem::Fail(format!(
                "expected compile-fail, but compilation succeeded\n{}",
                indent(&stderr)
            )));
        }
        let diags = diag_parse::parse(&stderr);
        let has_error = diags.iter().any(|d| {
            Severity::Error.accepts(d.severity)
                && d.loc.as_ref().is_some_and(|l| self.in_test_file(&l.file))
        });
        if !has_error {
            return Err(Problem::Fail(format!(
                "the compiler failed ({}) without an error located in the test file\n{}",
                o.describe_end(),
                indent(&stderr)
            )));
        }
        self.check_diags(spec, &diags)
    }

    /// `expect: no-crash`: the compile ends normally, with or without
    /// errors (exit 0 or 1). A crash or hang is already a FAIL in
    /// [`Self::compile`]; any other exit code (70, 101, ...) is one too.
    /// The `diag:` lines are still checked.
    fn no_crash(&mut self, spec: &TestSpec) -> Check {
        // No error limit by default: a crash must not hide behind the 20th
        // error (WP-141's `<string>` panic did). It precedes the test's
        // `args:`, so an explicit `-ferror-limit=N` there still wins.
        let o = self.compile(spec, &["-fsyntax-only", "-ferror-limit=0"], None)?;
        let stderr = o.stderr_str();
        if !matches!(o.code(), Some(0 | 1)) {
            return Err(Problem::Fail(format!(
                "expected no-crash (exit code 0 or 1), but the compiler ended with {}\n{}",
                o.describe_end(),
                indent(&stderr)
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&stderr))
    }

    /// `expect: ice` (spec/harness.md "ice tests"): the compile crashes
    /// with kiln's internal-compiler-error banner and exit code (1, or 70
    /// under `-fno-crash-diagnostics`); the `ice:` substrings appear on
    /// stderr in order; and the reproducer files the
    /// banner lists are exactly the files in `<scratch>/crash`, the
    /// `-fcrash-diagnostics-dir=` the harness passes (none when crash
    /// diagnostics are off).
    fn ice(&mut self, spec: &TestSpec) -> Check {
        let dir = self.scratch()?.join("crash");
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|e| Problem::Broken(format!("cannot remove {}: {e}", dir.display())))?;
        }
        let mut dir_flag = String::from("-fcrash-diagnostics-dir=");
        dir_flag.push_str(&dir.to_string_lossy());
        let object = spec.args.iter().any(|a| a == "-c" || a == "-S");
        let out = if object { Some(self.scratch()?.join("ice.out")) } else { None };
        let mode: Vec<&str> = if object {
            vec!["-fcrash-diagnostics", &dir_flag]
        } else {
            vec!["-fsyntax-only", "-fcrash-diagnostics", &dir_flag]
        };
        let cmd = self.command(&self.cfg.compiler.clone(), spec, &mode, out.as_deref());
        let o = self.exec("the compiler", &cmd, self.cfg.compile_timeout)?;
        let stderr = o.stderr_str();
        let fail = |what: String| {
            Err(Problem::Fail(format!(
                "{what}\ncompiler stderr ({}):\n{}",
                o.describe_end(),
                indent(&stderr)
            )))
        };
        if !stderr.contains("error: internal compiler error: ") {
            return fail("expected an internal compiler error banner".to_owned());
        }
        let off = crash_diagnostics_off(&spec.args);
        let want = if off { 70 } else { 1 };
        if o.code() != Some(want) {
            return fail(format!("expected exit code {want} after the crash"));
        }
        let mut rest: &str = &stderr;
        for want in &spec.ice {
            let Some(i) = rest.find(want.as_str()) else {
                return fail(format!("`ice: {want}` not found (in order)"));
            };
            rest = &rest[i + want.len()..];
        }
        let listed: Vec<PathBuf> = stderr
            .lines()
            .filter_map(|l| l.split_once("note: diagnostic msg: ").map(|(_, p)| PathBuf::from(p)))
            // The other `diagnostic msg:` lines are messages, as clang's.
            .filter(|p| p.is_absolute())
            .collect();
        let mut written: Vec<PathBuf> = match fs::read_dir(&dir) {
            Ok(rd) => rd.filter_map(Result::ok).map(|e| e.path()).collect(),
            Err(_) => Vec::new(),
        };
        written.sort();
        let mut sorted = listed.clone();
        sorted.sort();
        if sorted != written {
            return fail(format!(
                "the reproducer files listed ({}) are not the files written to {} ({})",
                shown_paths(&listed),
                dir.display(),
                shown_paths(&written)
            ));
        }
        if off != listed.is_empty() {
            let what = if off { "no reproducer" } else { "a reproducer" };
            return fail(format!("expected {what} under {}", dir.display()));
        }
        Ok(())
    }

    /// `--written-ref-keys-sweep`: compiles every swept conformance test (and
    /// its prebuilt header-unit, module, and PCH producers) with keys on
    /// (`-fkiln-written-ref-keys -fkiln-decl-extents` and
    /// `KILN_VERIFY_WRITTEN_REFS=1`) and again with keys off in a separate
    /// scratch subdirectory (`keys-on/` vs `keys-off/`), failing on any crash,
    /// hang, ICE, internal verifier failure, or exit-status / diagnostic drift
    /// on any producer or consumer (WP-4804, WP-4812, WP-4827, WP-4834).
    fn written_ref_keys_sweep(
        &mut self,
        spec: &TestSpec,
        source: &str,
    ) -> (Status, Option<String>, String) {
        match self.written_ref_keys_sweep_check(spec, source) {
            Ok(()) => (Status::Pass, None, String::new()),
            Err(Problem::Fail(d)) => (Status::Fail, None, d),
            Err(Problem::Broken(d)) => (Status::Error, None, d),
            Err(Problem::Killed { mib, details }) => {
                (Status::Killed, Some(format!("memory limit {mib} MiB")), details)
            }
        }
    }

    fn written_ref_keys_sweep_check(
        &mut self,
        spec: &TestSpec,
        source: &str,
    ) -> Result<(), Problem> {
        let swept = keys_sweep_spec(spec);
        let expects_error =
            spec.expect == Expect::CompileFail || (spec.verify && verify_expects_error(source));
        let compiler = self.cfg.compiler.clone();
        let timeout = self.keys_sweep_timeout(&swept, source);

        // Pass 1: keys-on producers and consumer in `<dir>/keys-on/`.
        self.keys_sweep_plain = false;
        let keys_on_dir = self.keys_sweep_artifact_dir();
        let mut keys_producers = Vec::new();
        self.build_modules(&compiler, &swept, false, Some(&mut keys_producers))?;
        self.build_pch(&compiler, &swept, Some(&mut keys_producers))?;
        let mode: &[&str] = if expects_error {
            &["-fsyntax-only", "-ferror-limit=0", "-fkiln-written-ref-keys", "-fkiln-decl-extents"]
        } else {
            &[
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-written-ref-census",
            ]
        };
        let mut cmd = self.command(&compiler, &swept, mode, None);
        cmd.env("KILN_VERIFY_WRITTEN_REFS", "1");
        let o = self.exec("the compiler", &cmd, timeout)?;
        check_keys_sweep_health(&self.case.name, &o, true)?;
        let stderr = o.stderr_str();
        let stdout = if expects_error { String::new() } else { o.stdout_str() };
        let keys_units = self.sweep_units(&compiler, &swept, expects_error, timeout)?;

        // Pass 2: keys-off producers, consumer, and `unit:` TUs in
        // `<dir>/keys-off/`, comparing every producer, the consumer, and
        // every `unit:` TU against pass 1.
        let plain_res = self.run_keys_sweep_plain(
            &compiler,
            &swept,
            expects_error,
            timeout,
            &keys_on_dir,
            &keys_producers,
            &keys_units,
            &stderr,
            o.success(),
        );
        self.keys_sweep_plain = false;
        plain_res?;

        if !expects_error {
            if !o.success() {
                return Err(Problem::Fail(format!(
                    "compiler failed with -fkiln-written-ref-keys ({})\n{}",
                    o.describe_end(),
                    indent(&stderr)
                )));
            }
            for u in &keys_units {
                if !u.ok {
                    return Err(Problem::Fail(format!(
                        "compiler failed on {} with -fkiln-written-ref-keys\n{}",
                        u.label,
                        indent(&u.stderr)
                    )));
                }
            }
            let mut one = crate::written_refs::CensusReport::default();
            one.ingest(&stdout);
            self.cfg
                .keys_sweep_per_test
                .lock()
                .expect("keys sweep per-test lock poisoned")
                .insert(self.case.name.clone(), crate::written_refs::ratcheted_counts(&one));
            let mut census =
                self.cfg.keys_sweep_census.lock().expect("keys sweep census lock poisoned");
            census.files += 1;
            census.ingest(&stdout);
        }
        Ok(())
    }

    /// Compiles each non-foreign `unit:` translation unit of `spec` with
    /// `-fsyntax-only` during `--written-ref-keys-sweep` (keys-on or keys-off
    /// per `self.keys_sweep_plain`), rejecting crashes, ICEs, hangs, and
    /// verifier failures and recording per-unit output for drift comparison
    /// (WP-4910). `clang-unit:` files are compiled only by foreign clang and
    /// are skipped.
    fn sweep_units(
        &mut self,
        compiler: &Path,
        spec: &TestSpec,
        expects_error: bool,
        timeout: Duration,
    ) -> Result<Vec<KeysSweepUnit>, Problem> {
        let mut out = Vec::new();
        let keys_on = !self.keys_sweep_plain;
        for (i, unit) in spec.units.iter().enumerate() {
            if spec.unit_by_clang.get(i).copied().unwrap_or(false) {
                continue;
            }
            let src = self.module_source(unit);
            if !src.is_file() {
                return Err(Problem::Broken(format!(
                    "`unit: {}`: no such file {}",
                    unit.display(),
                    src.display()
                )));
            }
            let lang = if src.extension().is_some_and(|x| x == "c") { Lang::C } else { Lang::Cxx };
            let other = lang != self.case.lang;
            let mut c = Command::new(compiler);
            crate::util::isolate_caches(&mut c);
            c.current_dir(&self.cfg.root);
            if self.is_kiln(compiler) {
                self.kiln_env(&mut c);
                self.verify_written_refs(&mut c, spec);
            }
            if lang == Lang::C {
                c.args(["-x", "c"]);
            } else if other {
                c.args(["-x", "c++"]);
            }
            match (other, lang) {
                (true, Lang::C) => c.arg("-std=c17"),
                (true, Lang::Cxx) => c.arg("-std=c++26"),
                (false, _) => c.arg(format!("-std={}", spec.std)),
            };
            c.args(self.no_crash_reports(compiler));
            if let Some(n) = self.clang_compat(compiler, spec) {
                c.arg(format!("-fclang-compat={n}"));
            }
            c.arg("-fsyntax-only");
            if expects_error {
                c.arg("-ferror-limit=0");
            }
            c.args(self.args_for(compiler, spec));
            c.args(self.module_flags(compiler, spec, spec.modules.len()));
            c.arg(&src);
            let label = format!("unit `{}`", unit.display());
            let o = self.exec("the compiler", &c, timeout)?;
            check_keys_sweep_health(&label, &o, keys_on)?;
            out.push(KeysSweepUnit { label, stderr: o.stderr_str(), ok: o.success() });
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments, reason = "keys-off pass compares against keys-on outputs")]
    fn run_keys_sweep_plain(
        &mut self,
        compiler: &Path,
        swept: &TestSpec,
        expects_error: bool,
        timeout: Duration,
        keys_on_dir: &Path,
        keys_producers: &[KeysSweepUnit],
        keys_units: &[KeysSweepUnit],
        keys_stderr: &str,
        keys_ok: bool,
    ) -> Result<(), Problem> {
        self.keys_sweep_plain = true;
        let keys_off_dir = self.keys_sweep_artifact_dir();
        let mut plain_producers = Vec::new();
        let prod_res = self
            .build_modules(compiler, swept, false, Some(&mut plain_producers))
            .and_then(|_| self.build_pch(compiler, swept, Some(&mut plain_producers)));

        // Compare every keys-off producer against its keys-on counterpart
        // before propagating a keys-off producer failure so drift reports a
        // clear keys-off vs keys-on diff.
        for (plain_u, keys_u) in plain_producers.iter().zip(keys_producers) {
            if let Some(diff) = keys_sweep_unit_diag_diff(
                Some(&keys_u.label),
                &normalize_keys_sweep_stderr(&plain_u.stderr, &keys_off_dir),
                &normalize_keys_sweep_stderr(&keys_u.stderr, keys_on_dir),
                plain_u.ok,
                keys_u.ok,
            ) {
                return Err(Problem::Fail(diff));
            }
        }
        prod_res?;
        if plain_producers.len() != keys_producers.len() {
            return Err(Problem::Fail(format!(
                "producer count drifted with -fkiln-written-ref-keys (keys-off {}, keys-on {})",
                plain_producers.len(),
                keys_producers.len()
            )));
        }

        let plain_mode: &[&str] =
            if expects_error { &["-fsyntax-only", "-ferror-limit=0"] } else { &["-fsyntax-only"] };
        let mut plain_cmd = self.command(compiler, swept, plain_mode, None);
        plain_cmd.env_remove("KILN_VERIFY_WRITTEN_REFS");
        let plain = self.exec("the compiler", &plain_cmd, timeout)?;
        check_keys_sweep_health(&self.case.name, &plain, false)?;
        let plain_stderr = plain.stderr_str();
        if let Some(diff) = keys_sweep_diag_diff(
            &normalize_keys_sweep_stderr(&plain_stderr, &keys_off_dir),
            &normalize_keys_sweep_stderr(keys_stderr, keys_on_dir),
            plain.success(),
            keys_ok,
        ) {
            return Err(Problem::Fail(diff));
        }

        let plain_units = self.sweep_units(compiler, swept, expects_error, timeout)?;
        for (plain_u, keys_u) in plain_units.iter().zip(keys_units) {
            if let Some(diff) = keys_sweep_unit_diag_diff(
                Some(&keys_u.label),
                &normalize_keys_sweep_stderr(&plain_u.stderr, &keys_off_dir),
                &normalize_keys_sweep_stderr(&keys_u.stderr, keys_on_dir),
                plain_u.ok,
                keys_u.ok,
            ) {
                return Err(Problem::Fail(diff));
            }
        }
        if plain_units.len() != keys_units.len() {
            return Err(Problem::Fail(format!(
                "unit count drifted with -fkiln-written-ref-keys (keys-off {}, keys-on {})",
                plain_units.len(),
                keys_units.len()
            )));
        }
        Ok(())
    }

    /// The debug-info sweep of one test (`--debug-sweep`): the compiler
    /// builds an object without `-g`, and, when it can, again with `-g`,
    /// which must succeed with an object that `dwarfdump --verify` accepts.
    /// A test that does not compile to an object without `-g` (an xfail, a
    /// `-fsyntax-only` in its `args:`) is a SKIP unless the compile
    /// crashed ([`sweep_crash`], WP-1563), which is a FAIL; `xfail` does
    /// not apply, nor do the diags, the oracles or the budgets.
    fn debug_sweep(
        &mut self,
        spec: &TestSpec,
        dwarfdump: Option<&Path>,
    ) -> (Status, Option<String>, String) {
        match self.debug_sweep_check(spec, dwarfdump) {
            Ok(None) => (Status::Pass, None, String::new()),
            Ok(Some(why)) => (Status::Skip, Some(why), String::new()),
            Err(Problem::Fail(d)) => (Status::Fail, None, d),
            Err(Problem::Broken(d)) => (Status::Error, None, d),
            Err(Problem::Killed { mib, details }) => {
                (Status::Killed, Some(format!("memory limit {mib} MiB")), details)
            }
        }
    }

    /// [`Self::debug_sweep`]: `Ok(Some(reason))` skips the test.
    fn debug_sweep_check(
        &mut self,
        spec: &TestSpec,
        dwarfdump: Option<&Path>,
    ) -> Result<Option<String>, Problem> {
        let dir = self.scratch()?.to_path_buf();
        let swept = sweep_spec(spec);
        let spec = &swept;
        let plain = dir.join("plain.o");
        // Not `compile`, which fails every crash: this one may be LLVM's.
        let compiler = self.cfg.compiler.clone();
        let c = self.command(&compiler, spec, &["-c"], Some(&plain));
        let o = self.exec("the compiler", &c, self.cfg.compile_timeout)?;
        if !o.success() || !plain.is_file() {
            let stderr = o.stderr_str();
            if let Some(what) = sweep_crash(o.code(), o.timed_out(), &stderr) {
                // A crash in LLVM's backend (no kiln panic, no ICE) that the
                // control's compile of the same source and arguments
                // reproduces is LLVM's: a SKIP that names it.
                if !kiln_crash(o.code(), &stderr)
                    && let Some(why) = self.control_crashes(spec, &dir)?
                {
                    return Ok(Some(why));
                }
                return Err(Problem::Fail(format!(
                    "the compiler {what} without -g ({})\n{}",
                    o.describe_end(),
                    indent(&o.stderr_str())
                )));
            }
            let why = format!("does not compile to an object without -g ({})", o.describe_end());
            return Ok(Some(why));
        }
        let with_g = dir.join("g.o");
        let o = self.compile(spec, &["-c", "-g"], Some(&with_g))?;
        if !o.success() || !with_g.is_file() {
            return Err(Problem::Fail(format!(
                "compiles without -g, but the compiler failed with -g ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        let Some(dwarfdump) = dwarfdump else { return Ok(None) };
        // `-flto` writes LLVM bitcode, which has no DWARF sections to
        // verify: the `-g` compile succeeding is the check.
        if fs::read(&with_g).is_ok_and(|b| is_bitcode(&b)) {
            return Ok(None);
        }
        let o = self.dwarf_verify(dwarfdump, &with_g)?;
        if o.success() {
            return Ok(None);
        }
        // The control: clang's own `-g` object of the same source and
        // arguments. When the verifier rejects that one too, the defect is
        // LLVM's (the backend writes the line table), not kiln's: a SKIP
        // that names it, never a silent pass.
        if let Some(control) = self.cfg.debug_sweep.as_ref().and_then(|s| s.control.clone()) {
            let theirs = dir.join("control-g.o");
            let c = self.command(&control, spec, &["-c", "-g"], Some(&theirs));
            let built = self.exec("the control", &c, self.cfg.compile_timeout)?;
            if built.success() && !self.dwarf_verify(dwarfdump, &theirs)?.success() {
                return Ok(Some(format!(
                    "`llvm-dwarfdump --verify` rejects {}'s -g object of this test too",
                    control.display()
                )));
            }
        }
        let mut c = Command::new(dwarfdump);
        c.arg("--verify").arg(&with_g);
        Err(Problem::Fail(format!(
            "the -g object fails `{}` ({})\n{}",
            Shown(&c),
            o.describe_end(),
            indent(&String::from_utf8_lossy(&o.stdout))
        )))
    }

    /// The debug-info sweep's control compile (`-c`, no `-g`) of `spec`:
    /// `Some(reason)` when it crashes too.
    fn control_crashes(&mut self, spec: &TestSpec, dir: &Path) -> Result<Option<String>, Problem> {
        let Some(control) = self.cfg.debug_sweep.as_ref().and_then(|s| s.control.clone()) else {
            return Ok(None);
        };
        let c = self.command(&control, spec, &["-c"], Some(&dir.join("control.o")));
        let o = self.exec("the control", &c, self.cfg.compile_timeout)?;
        let crashed =
            !o.success() && sweep_crash(o.code(), o.timed_out(), &o.stderr_str()).is_some();
        Ok(crashed.then(|| format!("LLVM crashes on this test under {} too", control.display())))
    }

    fn dwarf_verify(&mut self, dwarfdump: &Path, obj: &Path) -> Result<Output, Problem> {
        let mut c = Command::new(dwarfdump);
        c.arg("--verify").arg(obj);
        self.exec("llvm-dwarfdump", &c, self.cfg.compile_timeout)
    }

    fn scratch(&self) -> Result<&Path, Problem> {
        fs::create_dir_all(&self.dir)
            .map_err(|e| Problem::Broken(format!("cannot create {}: {e}", self.dir.display())))?;
        Ok(&self.dir)
    }

    fn report_path(&self) -> Result<PathBuf, Problem> {
        Ok(self.scratch()?.join("constexpr-report.jsonl"))
    }

    /// Reads the constexpr report of the compile and checks the `oven:`
    /// budgets. A missing or malformed report is kiln's fault: FAIL.
    /// The `oven:` and `inst-report:` budgets. The header-differential
    /// mode has none (the real <meta> evaluates thousands of its own
    /// constants).
    fn check_budgets(&mut self, spec: &TestSpec) -> Check {
        if self.cfg.meta_header.is_some() {
            return Ok(());
        }
        self.check_oven(spec)?;
        self.check_inst_report(spec)?;
        self.check_written_refs(spec)?;
        self.check_pp_record(spec)
    }

    /// Runs `-E -fkiln-dump-pp-record` on the test and compares its output
    /// with the `pp-record:` golden (`--update` rewrites it).
    fn check_pp_record(&mut self, spec: &TestSpec) -> Check {
        let Some(rel) = &spec.pp_record else { return Ok(()) };
        if self.cfg.pch_diff.is_some() {
            return Ok(());
        }
        let mut cmd = self.command(&self.cfg.compiler, spec, &["-E"], None);
        cmd.arg("-fkiln-dump-pp-record");
        let o = self.exec("the compiler", &cmd, self.cfg.compile_timeout)?;
        let stderr = o.stderr_str();
        if o.code().is_none() || stderr.contains("panicked at") {
            return Err(Problem::Fail(format!(
                "pp-record: the compiler crashed ({})\n{}",
                o.describe_end(),
                indent(&tail(&stderr, 20))
            )));
        }
        let got = o.stdout_str();
        let path = self.case.path.parent().unwrap_or(Path::new(".")).join(rel);
        if self.cfg.update {
            fs::write(&path, &got).map_err(|e| {
                Problem::Broken(format!("cannot write pp-record {}: {e}", path.display()))
            })?;
            self.updated = true;
            return Ok(());
        }
        let want = fs::read_to_string(&path).map_err(|e| {
            Problem::Broken(format!("cannot read pp-record {}: {e}", path.display()))
        })?;
        if want == got {
            Ok(())
        } else {
            Err(Problem::Fail(format!(
                "pp-record: the preprocessing-record dump differs from {} (-expected +actual):\n{}",
                path.display(),
                indent(&line_diff(&want, &got))
            )))
        }
    }

    /// Compares the compile's standard output with the dump golden of
    /// `written-refs:` or `decl-extents:` (`--update` rewrites it).
    fn check_written_refs(&mut self, spec: &TestSpec) -> Check {
        if let Some(rel) = &spec.written_refs {
            return self.check_dump(rel, "written-refs", "written-reference", false);
        }
        if let Some(rel) = &spec.decl_extents {
            let unordered = spec.decl_extents_unordered;
            return self.check_dump(rel, "decl-extents", "declaration-extent", unordered);
        }
        if let Some(rel) = &spec.fn_names {
            return self.check_dump(rel, "fn-names", "function-name span", false);
        }
        if let Some(rel) = &spec.odr_uses {
            return self.check_dump(rel, "odr-uses", "odr-use", false);
        }
        Ok(())
    }

    /// Compares the compile's `what` dump with golden `rel` of directive
    /// `directive`; `unordered`: as sorted lines (`--update` then keeps a
    /// golden whose lines match, and writes the dump sorted otherwise).
    fn check_dump(&mut self, rel: &Path, directive: &str, what: &str, unordered: bool) -> Check {
        if self.cfg.pch_diff.is_some() {
            return Ok(());
        }
        let path = self.case.path.parent().unwrap_or(Path::new(".")).join(rel);
        let mut got = self.written_refs.take().unwrap_or_default();
        let sorted = |t: &str| {
            let mut l: Vec<&str> = t.lines().collect();
            l.sort_unstable();
            let mut s = String::with_capacity(t.len() + 1);
            for x in l {
                s.push_str(x);
                s.push('\n');
            }
            s
        };
        if unordered {
            got = sorted(&got);
        }
        let want_of = |t: String| if unordered { sorted(&t) } else { t };
        if self.cfg.update {
            if unordered && fs::read_to_string(&path).is_ok_and(|w| want_of(w) == got) {
                return Ok(());
            }
            fs::write(&path, &got).map_err(|e| {
                Problem::Broken(format!("cannot write {directive} {}: {e}", path.display()))
            })?;
            self.updated = true;
            return Ok(());
        }
        let want = fs::read_to_string(&path).map_err(|e| {
            Problem::Broken(format!("cannot read {directive} {}: {e}", path.display()))
        })?;
        let want = want_of(want);
        if want == got {
            Ok(())
        } else {
            Err(Problem::Fail(format!(
                "{directive}: the {what} dump differs from {} (-expected +actual):\n{}",
                path.display(),
                indent(&line_diff(&want, &got))
            )))
        }
    }

    fn check_oven(&mut self, spec: &TestSpec) -> Check {
        if spec.oven.is_empty() {
            return Ok(());
        }
        let path = self.report_path()?;
        let text = fs::read_to_string(&path).map_err(|e| {
            Problem::Fail(format!(
                "oven: the compiler wrote no readable constexpr report at {} ({e})",
                path.display()
            ))
        })?;
        let report = Report::parse(&text).map_err(|e| {
            Problem::Fail(format!("oven: malformed constexpr report {}: {e}", path.display()))
        })?;
        self.log.push(format!("# constexpr report total: {}", report.total.describe()));
        oven_report::check_budgets(&report, &spec.oven, &|f| self.in_test_file(f))
            .map_err(Problem::Fail)
    }

    /// Compares the compile's instantiation report with the
    /// `inst-report:` golden, timings masked (`--update` rewrites it).
    fn check_inst_report(&mut self, spec: &TestSpec) -> Check {
        let Some(rel) = &spec.inst_report else { return Ok(()) };
        let path = self.case.path.parent().unwrap_or(Path::new(".")).join(rel);
        let got = self.inst_report.take().unwrap_or_default();
        if self.cfg.update {
            fs::write(&path, &got).map_err(|e| {
                Problem::Broken(format!("cannot write inst-report {}: {e}", path.display()))
            })?;
            self.updated = true;
            return Ok(());
        }
        let want = fs::read_to_string(&path).map_err(|e| {
            Problem::Broken(format!("cannot read inst-report {}: {e}", path.display()))
        })?;
        let want = inst_report::mask(&want);
        if want == got {
            Ok(())
        } else {
            Err(Problem::Fail(format!(
                "inst-report: the instantiation report differs from {}\nexpected:\n{}got:\n{}",
                path.display(),
                indent(&want),
                indent(&got)
            )))
        }
    }

    /// The stdin bytes of a `run` test (empty without `run-stdin*`).
    fn stdin_bytes(&self, spec: &TestSpec) -> Result<Option<Vec<u8>>, Problem> {
        Ok(match &spec.stdin {
            None => None,
            Some(StdinInput::Inline(s)) => Some(s.clone().into_bytes()),
            Some(StdinInput::File(p)) => {
                let path = self.case.path.parent().unwrap_or(Path::new(".")).join(p);
                Some(fs::read(&path).map_err(|e| {
                    Problem::Broken(format!("cannot read run-stdin-file {}: {e}", path.display()))
                })?)
            }
        })
    }

    /// Runs a built binary in the scratch directory with the test's
    /// arguments, environment and stdin, under the test's cap. Failing to
    /// start the test's binary fails the test, the oracle's makes it broken.
    fn execute_binary(
        &mut self,
        exe: &Path,
        spec: &TestSpec,
        stdin: Option<&[u8]>,
        oracle: bool,
    ) -> Result<Output, Problem> {
        let mut cmd = Command::new(exe);
        cmd.current_dir(&self.dir).args(&spec.run_args);
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        let mut shown = Shown(&cmd).to_string();
        if !spec.env.is_empty() {
            let vars: Vec<String> = spec.env.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
            shown = format!("{} {shown}", vars.join(" "));
        }
        if stdin.is_some() {
            shown.push_str(" < (stdin)");
        }
        // A sanitized program (`requires: sanitizer-runtime`) runs with no
        // address-space cap: ASan reserves its shadow memory (gigabytes of
        // address space, little of it resident) before `main`.
        let cap = if spec.requires_sanitizer_runtime { None } else { self.mem_limit };
        // With core dumps off a crash is reported as its signal, also on a
        // loaded host (WP-1888; spec/harness.md "Resource limits").
        let cmd = process::without_core_dumps(&cmd);
        let o = self.run_capped(&shown, &cmd, stdin, cap, self.cfg.run_timeout).map_err(|e| {
            let d = format!("could not run `{shown}`: {e}");
            if oracle { Problem::Broken(d) } else { Problem::Fail(d) }
        })?;
        let who = if oracle { "the oracle's binary" } else { "the test binary" };
        self.check_capped(who, &o, cap)?;
        Ok(o)
    }

    /// Builds a `run` test's binary `exe` with the compiler under test,
    /// in one command or [two steps](Self::two_step); the output returned
    /// is the test file's compile's.
    fn compile_run_test(&mut self, spec: &TestSpec, exe: &Path) -> Result<Output, Problem> {
        if !self.two_step(spec) {
            return self.compile(spec, &[], Some(exe));
        }
        let o = self.build_two_step(&self.cfg.compiler.clone(), spec, exe)?;
        if o.code().is_none() || o.stderr_str().contains("panicked at") {
            let what = if o.timed_out() { "hung" } else { "crashed" };
            return Err(Problem::Fail(format!(
                "compiler {what} ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        Ok(o)
    }

    /// Builds a `run` test's binary `exe` with `oracle`; a rejection is
    /// [`Problem::Broken`].
    fn compile_run_oracle(&mut self, oracle: &Path, spec: &TestSpec, exe: &Path) -> Check {
        if !self.two_step(spec) {
            return self.oracle_compile(oracle, spec, &[], Some(exe)).map(drop);
        }
        let o = self.build_two_step(oracle, spec, exe)?;
        if o.success() {
            return Ok(());
        }
        Err(Problem::Broken(format!(
            "the oracle ({}) rejected the test ({})\n{}",
            oracle.display(),
            o.describe_end(),
            indent(&o.stderr_str())
        )))
    }

    fn run(&mut self, spec: &TestSpec) -> Check {
        let exe = self.scratch()?.join("test.out");
        let o = self.compile_run_test(spec, &exe)?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "compiling the test failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))?;
        if spec.link_fails {
            // Nothing runs; the oracle's link must fail as well.
            if spec.oracle
                && let Some(oracle) = self.cfg.oracle.clone()
            {
                self.compile_run_oracle(&oracle, spec, &self.dir.join("oracle.out"))?;
            }
            return Ok(());
        }
        let stdin = self.stdin_bytes(spec)?;
        let got = self.execute_binary(&exe, spec, stdin.as_deref(), false)?;
        if got.code().is_none() {
            return Err(Problem::Fail(format!(
                "test binary {}\nstdout:\n{}stderr:\n{}",
                got.describe_end(),
                indent(&got.stdout_str()),
                indent(&got.stderr_str())
            )));
        }
        let mut failures = String::new();
        if let Some(expected) = &spec.stdout {
            let want = match expected {
                StdoutExpect::Inline(s) => s.clone(),
                StdoutExpect::File(p) => {
                    let path = self.case.path.parent().unwrap_or(Path::new(".")).join(p);
                    fs::read_to_string(&path).map_err(|e| {
                        Problem::Broken(format!("cannot read stdout-file {}: {e}", path.display()))
                    })?
                }
            };
            if got.stdout_str() != want {
                let _ = write!(
                    failures,
                    "stdout differs from the expectation (-expected +actual):\n{}",
                    indent(&line_diff(&want, &got.stdout_str()))
                );
            }
        }
        let want_exit = spec.exit.unwrap_or(0);
        if got.code() != Some(want_exit) {
            let _ =
                writeln!(failures, "expected exit code {want_exit}, got {}", got.describe_end());
        }
        if spec.oracle
            && let Some(oracle) = self.cfg.oracle.clone()
        {
            let oexe = self.dir.join("oracle.out");
            self.compile_run_oracle(&oracle, spec, &oexe)?;
            let theirs = self.execute_binary(&oexe, spec, stdin.as_deref(), true)?;
            if theirs.code().is_none() {
                // The oracle's binary is the reference; if it hangs or
                // crashes, the test itself is broken.
                return Err(Problem::Broken(format!(
                    "the oracle's binary {}\nstdout:\n{}stderr:\n{}",
                    theirs.describe_end(),
                    indent(&theirs.stdout_str()),
                    indent(&theirs.stderr_str())
                )));
            }
            if theirs.stdout != got.stdout {
                let _ = write!(
                    failures,
                    "stdout differs from the oracle (-oracle +actual):\n{}",
                    indent(&line_diff(&theirs.stdout_str(), &got.stdout_str()))
                );
            }
            if theirs.code() != got.code() {
                let _ = writeln!(
                    failures,
                    "exit differs from the oracle: oracle {}, actual {}",
                    theirs.describe_end(),
                    got.describe_end()
                );
            }
        }
        if let Some(gcc) = self.gcc_applies(spec) {
            self.gcc_run(&gcc, spec, stdin.as_deref(), &got, &mut failures)?;
        }
        if failures.is_empty() { Ok(()) } else { Err(Problem::Fail(failures)) }
    }

    /// `expect: debugger`: compile and link at `-O0 -g`, then run each
    /// script in batch mode (`gdb -batch -nx -x`, `lldb -b -s`) with cwd =
    /// the scratch dir; each `*-check` must be a substring of a later
    /// output line (stdout, then stderr) than the previous check's.
    fn debugger(&mut self, spec: &TestSpec) -> Check {
        let exe = self.scratch()?.join("test.out");
        let o = self.compile(spec, &["-O0", "-g"], Some(&exe))?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "compiling the test failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))?;
        let mut failures = String::new();
        for (name, sc) in [("gdb", &spec.gdb), ("lldb", &spec.lldb)] {
            if sc.commands.is_empty() {
                continue;
            }
            let Some(prog) = debugger_program(name) else { continue };
            let script = self.dir.join(format!("{name}.cmd"));
            let mut text = sc.commands.join("\n");
            text.push('\n');
            fs::write(&script, text)
                .map_err(|e| Problem::Broken(format!("cannot write {}: {e}", script.display())))?;
            let mut cmd = Command::new(&prog);
            cmd.current_dir(&self.dir);
            // No symbol-server lookups: the test binary has all its debug
            // information, and a network round trip is neither fast nor
            // deterministic.
            cmd.env_remove("DEBUGINFOD_URLS");
            if name == "gdb" {
                cmd.args(["-batch", "-nx", "-x"]).arg(&script).arg(&exe);
            } else {
                cmd.args(["-b", "-s"]).arg(&script).arg(&exe);
            }
            let shown = Shown(&cmd).to_string();
            let got = self
                .run_capped(&shown, &cmd, None, None, self.cfg.run_timeout.max(DEBUGGER_TIMEOUT))
                .map_err(|e| Problem::Broken(format!("could not run `{shown}`: {e}")))?;
            let out = format!("{}{}", got.stdout_str(), got.stderr_str());
            if got.timed_out() {
                let _ =
                    write!(failures, "{name}: {}; output:\n{}", got.describe_end(), indent(&out));
                continue;
            }
            if let Some(miss) = first_missing_check(&out, &sc.checks) {
                let _ = write!(
                    failures,
                    "{name}: no line contains `{miss}` (after the earlier checks); output:\n{}",
                    indent(&out)
                );
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(Problem::Fail(failures)) }
    }

    fn pp(&mut self, spec: &TestSpec) -> Check {
        let mode: &[&str] = if spec.pp_linemarkers { &["-E"] } else { &["-E", "-P"] };
        let how = self.cfg.pp_compare.unwrap_or(spec.pp_compare);
        let compare = |want: &str, got: &str, labels| {
            pp_diff(how, &spec.std, spec.pp_linemarkers, want, got, labels)
        };
        let rule = match how {
            PpCompare::Tokens => "token-wise",
            PpCompare::Text => "whitespace-normalized text",
        };
        let o = self.compile(spec, mode, None)?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "preprocessing failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))?;
        let mut got = o.stdout_str();
        if self.cfg.compiler_kind == CompilerKind::Gcc {
            got = without_gcc_preinclude(&got);
        }
        let mut failures = String::new();
        let mut golden = self.case.path.clone().into_os_string();
        golden.push(".expected");
        let golden = PathBuf::from(golden);
        if golden.is_file() {
            let want = fs::read_to_string(&golden)
                .map_err(|e| Problem::Broken(format!("cannot read {}: {e}", golden.display())))?;
            let diff = compare(&want, &got, ("expected", "actual"));
            if self.cfg.update {
                // Only a real difference rewrites: an equivalent output
                // spelled differently (another compiler's spacing) is kept.
                if diff.is_some() {
                    fs::write(&golden, &got).map_err(|e| {
                        Problem::Broken(format!("cannot write {}: {e}", golden.display()))
                    })?;
                    self.updated = true;
                }
            } else if let Some(d) = diff {
                let _ = write!(
                    failures,
                    "output differs from {} ({rule}):\n{}",
                    golden.file_name().unwrap_or_default().to_string_lossy(),
                    indent(&d)
                );
            }
        }
        if spec.oracle
            && let Some(oracle) = self.cfg.oracle.clone()
        {
            let theirs = self.oracle_compile(&oracle, spec, mode, None)?.stdout_str();
            if let Some(d) = compare(&theirs, &got, ("oracle", "actual")) {
                let _ =
                    write!(failures, "output differs from the oracle ({rule}):\n{}", indent(&d));
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(Problem::Fail(failures)) }
    }
}

impl Test<'_> {
    /// `expect: ast` (`spec/ast-dump.md` §7): kiln's `-fdump-ast`, or clang's
    /// JSON dump normalized by `xtask clang-ast`, against the golden.
    fn ast(&mut self, spec: &TestSpec) -> Check {
        let mut golden = self.case.path.clone().into_os_string();
        golden.push(".expected");
        let golden = PathBuf::from(golden);
        let golden_name = golden.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let want = match fs::read_to_string(&golden) {
            Ok(w) => w,
            Err(e) => {
                return Err(Problem::Broken(format!(
                    "cannot read the golden {golden_name}: {e} (an `ast` test needs one; \
                     `cargo xtask clang-ast <test>` prints clang's dump in the kiln format)"
                )));
            }
        };
        let got = if self.cfg.compiler_kind == CompilerKind::Kiln {
            let filter = spec.ast_filter.as_ref().map(|f| format!("-fdump-ast-filter={f}"));
            let dump = if spec.ast_implicit { "-fdump-ast=implicit" } else { "-fdump-ast" };
            let mut mode = vec!["-fsyntax-only", dump];
            mode.extend(filter.as_deref());
            let o = self.compile(spec, &mode, None)?;
            self.ast_compiled(spec, &o)?;
            o.stdout_str()
        } else {
            let compiler = self.cfg.compiler.clone();
            self.clang_ast(&compiler, spec, false)?
        };
        let mut failures = String::new();
        if let Some(d) = ast_diff(&want, &got) {
            if self.cfg.update {
                fs::write(&golden, &got).map_err(|e| {
                    Problem::Broken(format!("cannot write {}: {e}", golden.display()))
                })?;
                self.updated = true;
            } else {
                let _ = write!(failures, "dump differs from {golden_name}:\n{}", indent(&d));
            }
        }
        if spec.oracle
            && let Some(oracle) = self.cfg.oracle.clone()
            && (self.cfg.compiler_kind == CompilerKind::Kiln || oracle != self.cfg.compiler)
        {
            let theirs = self.clang_ast(&oracle, spec, true)?;
            if let Some(d) = ast_diff(&want, &theirs) {
                let _ = write!(
                    failures,
                    "the oracle's normalized dump differs from {golden_name}:\n{}",
                    indent(&d)
                );
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(Problem::Fail(failures)) }
    }

    /// `expect: cfg` (spec/harness.md "cfg tests"): kiln's
    /// `-fkiln-dump-cfg` against the golden `<test>.expected`, and the
    /// golden's shapes against the oracle's `debug.DumpCFG` (or, with clang
    /// as the compiler under test, against its own), except for the
    /// functions `cfg-diverges` names.
    fn cfg_dump(&mut self, spec: &TestSpec) -> Check {
        let mut golden = self.case.path.clone().into_os_string();
        golden.push(".expected");
        let golden = PathBuf::from(golden);
        let golden_name = golden.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let read = fs::read_to_string(&golden);
        let skip: Vec<&str> = spec.cfg_diverges.iter().map(|(f, _)| f.as_str()).collect();
        let mut failures = String::new();
        let want = if self.cfg.compiler_kind == CompilerKind::Kiln {
            let o = self.compile(spec, &["-fsyntax-only", "-fkiln-dump-cfg"], None)?;
            self.ast_compiled(spec, &o)?;
            let got = o.stdout_str();
            if self.cfg.update && read.as_ref().map_or(true, |w| ast_diff(w, &got).is_some()) {
                fs::write(&golden, &got).map_err(|e| {
                    Problem::Broken(format!("cannot write {}: {e}", golden.display()))
                })?;
                self.updated = true;
            } else {
                match &read {
                    Ok(w) => {
                        if let Some(d) = ast_diff(w, &got) {
                            let _ = write!(
                                failures,
                                "dump differs from {golden_name}:\n{}",
                                indent(&d)
                            );
                        }
                    }
                    Err(e) => {
                        return Err(Problem::Broken(format!(
                            "cannot read the golden {golden_name}: {e} (a `cfg` test needs one; \
                             `--update` writes kiln's dump)"
                        )));
                    }
                }
            }
            got
        } else {
            let w = read.map_err(|e| {
                Problem::Broken(format!("cannot read the golden {golden_name}: {e}"))
            })?;
            let compiler = self.cfg.compiler.clone();
            let o = self.compile(spec, &CLANG_CFG_MODE, None)?;
            if !o.success() {
                return Err(Problem::Fail(format!(
                    "expected the CFG dump, but {} failed ({})",
                    compiler.display(),
                    o.describe_end()
                )));
            }
            if let Some(d) = super::cfg_shape::diff(&w, &o.stderr_str(), &skip, false) {
                let _ = write!(
                    failures,
                    "the compiler's graphs differ from {golden_name}:\n{}",
                    indent(&d)
                );
            }
            w
        };
        if self.cfg.compiler_kind == CompilerKind::Kiln
            && let Some(oracle) = self.cfg.oracle.clone()
        {
            let theirs = self.oracle_compile(&oracle, spec, &CLANG_CFG_MODE, None)?.stderr_str();
            if let Some(d) = super::cfg_shape::diff(&theirs, &want, &skip, true) {
                let _ = write!(
                    failures,
                    "the graphs differ from the oracle's ({}):\n{}",
                    oracle.display(),
                    indent(&d)
                );
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(Problem::Fail(failures)) }
    }

    /// The exit status and `diag:` checks of an `ast` compile.
    fn ast_compiled(&self, spec: &TestSpec, o: &Output) -> Check {
        if !o.success() {
            return Err(Problem::Fail(format!(
                "expected the AST dump, but the compiler failed ({})\n{}",
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))
    }

    /// clang's AST of the test in the kiln format (`xtask clang-ast`). As the
    /// compiler under test its exit status and diagnostics are checked; as
    /// the `oracle`, any failure means the test is broken. A construct the
    /// normalizer cannot map makes the test broken either way: it cannot be
    /// checked against clang.
    fn clang_ast(
        &mut self,
        clang: &Path,
        spec: &TestSpec,
        oracle: bool,
    ) -> Result<String, Problem> {
        let json_mode = ["-fsyntax-only", "-Xclang", "-ast-dump=json"];
        let json = if oracle {
            self.oracle_compile(clang, spec, &json_mode, None)?
        } else {
            let o = self.compile(spec, &json_mode, None)?;
            self.ast_compiled(spec, &o)?;
            o
        }
        .stdout_str();
        let opts = DumpOptions {
            filter: spec.ast_filter.clone(),
            implicit: spec.ast_implicit,
            ..DumpOptions::default()
        };
        let main_file = self.case.name.clone();
        let timeout = self.cfg.compile_timeout;
        let who = if oracle { "the oracle" } else { "the compiler" };
        let mut killed = None;
        let mut text = |extra: &[&str]| {
            let mut flags = vec!["-fsyntax-only", "-Xclang", "-ast-dump"];
            flags.extend_from_slice(extra);
            let cmd = self.command(clang, spec, &flags, None);
            let o = self.exec(who, &cmd, timeout).map_err(|p| {
                let d = p.text().to_owned();
                if let Problem::Killed { .. } = p {
                    killed = Some(p);
                }
                d
            })?;
            if o.success() {
                Ok(o.stdout_str())
            } else {
                Err(format!("clang's text dump failed ({})", o.describe_end()))
            }
        };
        let r = normalize(&json, &main_file, &opts, &mut text);
        if let Some(k) = killed {
            return Err(k);
        }
        r.map_err(|e| {
            Problem::Broken(format!(
                "cannot normalize the AST dump of {} (`xtask clang-ast`):\n{}",
                clang.display(),
                indent(&e)
            ))
        })
    }
}

/// What every compile with kiln++ runs under: the toolchain directory and the
/// check of the lexical lists (spec/ast.md §6.1).
pub(super) fn set_kiln_env(cmd: &mut Command, llvm_dir: &std::ffi::OsStr) {
    cmd.env("KILN_LLVM_DIR", llvm_dir).env("KILN_VERIFY_LEXICAL_LISTS", "1");
}

/// clang's CFG dump (`debug.DumpCFG`, on stderr; warnings off so they do
/// not interleave).
const CLANG_CFG_MODE: [&str; 6] =
    ["-fsyntax-only", "-w", "-Xclang", "-analyze", "-Xclang", "-analyzer-checker=debug.DumpCFG"];

/// The dump an `expect: layout`, `expect: vtables` or `expect: ir` test
/// compares (`spec/harness.md` "Layout and vtable tests", "IR tests").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DumpKind {
    Layout,
    Vtables,
    Ir,
}

impl DumpKind {
    fn of(expect: Expect) -> Option<Self> {
        match expect {
            Expect::Layout => Some(Self::Layout),
            Expect::Vtables => Some(Self::Vtables),
            Expect::Ir => Some(Self::Ir),
            _ => None,
        }
    }

    /// The directive, for messages.
    fn expect(self) -> &'static str {
        match self {
            Self::Layout => "expect: layout",
            Self::Vtables => "expect: vtables",
            Self::Ir => "expect: ir",
        }
    }

    /// What the dump holds, for messages.
    fn noun(self) -> &'static str {
        match self {
            Self::Layout => "record layout",
            Self::Vtables => "vtable",
            Self::Ir => "function definition",
        }
    }

    /// The number of blocks of `dump`.
    fn count(self, dump: &str) -> usize {
        match self {
            Self::Layout => record_layout_blocks(dump).len(),
            Self::Vtables => vtable_blocks(dump).len(),
            Self::Ir => dump.lines().filter(|l| l.starts_with("define ")).count(),
        }
    }

    /// Compares `got` with the oracle's dump `want`; `None` when they agree.
    fn diff(self, want: &str, got: &str) -> Option<String> {
        match self {
            Self::Layout => layout_diff(want, got),
            Self::Vtables => vtables_diff(want, got),
            Self::Ir => ir_diff(want, got),
        }
    }
}

impl Test<'_> {
    /// `expect: layout` / `expect: vtables`: the compiler's dump against the
    /// oracle's, in kiln's or clang's spelling of the dump flags. Only run
    /// with an oracle (`evaluate` skips the test otherwise).
    fn dump(&mut self, spec: &TestSpec, kind: DumpKind) -> Check {
        let compiler = self.cfg.compiler.clone();
        let got = self.dump_of(&compiler, spec, kind, false)?;
        let noun = kind.noun();
        if kind.count(&got) == 0 {
            return Err(Problem::Fail(format!(
                "the compiler dumped no {noun} (the test pins nothing)\n{}",
                indent(&got)
            )));
        }
        if let Some(oracle) = self.cfg.oracle.clone()
            && (self.cfg.compiler_kind == CompilerKind::Kiln || oracle != self.cfg.compiler)
        {
            let theirs = self.dump_of(&oracle, spec, kind, true)?;
            if kind.count(&theirs) == 0 {
                let hint = match kind {
                    DumpKind::Layout | DumpKind::Ir => "",
                    DumpKind::Vtables => {
                        "; clang dumps a vtable only when it emits it: give every dynamic \
                         class a key function defined in the test"
                    }
                };
                return Err(Problem::Broken(format!(
                    "the oracle ({}) dumped no {noun}{hint}",
                    oracle.display()
                )));
            }
            if let Some(d) = kind.diff(&theirs, &got) {
                return Err(Problem::Fail(d));
            }
        }
        Ok(())
    }

    /// Runs `program` with the dump flags and returns its standard output.
    /// kiln dumps under `-fsyntax-only`. clang dumps record layouts under
    /// `-fsyntax-only -Xclang -fdump-record-layouts-complete`, but vtables
    /// only while it emits them, so its vtable dump compiles to LLVM IR in
    /// the scratch directory. As the compiler under test the exit status and
    /// `diag:` lines are checked; as the oracle any failure is an ERROR.
    fn dump_of(
        &mut self,
        program: &Path,
        spec: &TestSpec,
        kind: DumpKind,
        oracle: bool,
    ) -> Result<String, Problem> {
        let kiln = !oracle && self.cfg.compiler_kind == CompilerKind::Kiln;
        let mode: &[&str] = match (kiln, kind) {
            (true, DumpKind::Layout) => &["-fsyntax-only", "-fdump-record-layouts"],
            (true, DumpKind::Vtables) => &["-fsyntax-only", "-fdump-vtable-layouts"],
            (false, DumpKind::Layout) => {
                &["-fsyntax-only", "-Xclang", "-fdump-record-layouts-complete"]
            }
            (false, DumpKind::Vtables) => &["-S", "-emit-llvm", "-Xclang", "-fdump-vtable-layouts"],
            (_, DumpKind::Ir) => &["-S", "-emit-llvm", "-O0"],
        };
        let target = ir_target_flag(kind, spec, std::env::consts::ARCH);
        let mode: Vec<&str> = mode.iter().copied().chain(target.as_deref()).collect();
        let mode = mode.as_slice();
        let ir = match (kiln, kind) {
            (false, DumpKind::Vtables) | (_, DumpKind::Ir) => {
                Some(self.scratch()?.join(if oracle { "oracle.ll" } else { "test.ll" }))
            }
            _ => None,
        };
        // `expect: ir` compares the module written to the scratch file.
        let module = |ir: Option<&Path>| -> Result<String, Problem> {
            let p = ir.unwrap_or(Path::new(""));
            fs::read_to_string(p)
                .map_err(|e| Problem::Broken(format!("cannot read {}: {e}", p.display())))
        };
        if oracle {
            let o = self.oracle_compile(program, spec, mode, ir.as_deref())?;
            return if kind == DumpKind::Ir { module(ir.as_deref()) } else { Ok(o.stdout_str()) };
        }
        let o = self.compile(spec, mode, ir.as_deref())?;
        if !o.success() {
            return Err(Problem::Fail(format!(
                "expected the {} dump, but the compiler failed ({})\n{}",
                kind.noun(),
                o.describe_end(),
                indent(&o.stderr_str())
            )));
        }
        self.check_diags(spec, &diag_parse::parse(&o.stderr_str()))?;
        if kind == DumpKind::Ir { module(ir.as_deref()) } else { Ok(o.stdout_str()) }
    }
}

/// The `--target=` an `expect: ir` test without one is compiled with, by
/// both the compiler and the oracle: the vendor of clang's default triple
/// is a build setting (`x86_64-pc-linux-gnu` for Debian's x86-64 clang,
/// `x86_64-unknown-linux-gnu` for kiln), not part of the program, and the
/// `target triple` line is compared exactly (`spec/harness.md` "IR tests").
fn ir_target_flag(kind: DumpKind, spec: &TestSpec, host: &str) -> Option<String> {
    (kind == DumpKind::Ir && spec.target_triple().is_none())
        .then(|| format!("--target={host}-unknown-linux-gnu"))
}

/// The debugger binary for `gdb`/`lldb` scripts: `gdb`, else `lldb-19`
/// then `lldb`, on `PATH`.
fn debugger_program(name: &str) -> Option<PathBuf> {
    debugger_program_in(name, std::env::var_os("PATH").as_deref())
}

/// [`debugger_program`] with `path` as the value of `PATH`.
fn debugger_program_in(name: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let names: &[&str] = if name == "gdb" { &["gdb"] } else { &["lldb-19", "lldb"] };
    names.iter().find_map(|n| std::env::split_paths(path?).map(|d| d.join(n)).find(|p| p.is_file()))
}

/// The least time a debugger script gets, whatever `--timeout` says: a
/// debugger loads the binary's debug information and (lldb) its Python
/// runtime before the first command, which takes seconds on a busy CI
/// runner. A hung session still ends, and fails, deterministically.
const DEBUGGER_TIMEOUT: Duration = Duration::from_secs(60);

/// Why a compiler of `kind` cannot run `spec` at all (a skip), if it
/// cannot.
/// The flags of a compile by the compiler under test, as it takes them:
/// GCC's spelling ([`crate::oracle::gcc_args`]) when it is GCC
/// (spec/harness.md "GCC as the compiler under test"), else unchanged.
/// `warnings` is that GCC's warning list, when known
/// ([`crate::oracle::gcc_args_with`]).
fn compiler_flags(gcc: bool, warnings: Option<&GccWarnings>, flags: &[String]) -> Vec<String> {
    if gcc { crate::oracle::gcc_args_with(flags, warnings) } else { flags.to_vec() }
}

/// What GCC under test links after the objects: GCC keeps the default
/// contract-violation handler (and the other experimental library parts)
/// in libstdc++exp (spec/harness.md "GCC as the compiler under test").
const GCC_LINK_LIB: &str = "-lstdc++exp";

/// Whether a GCC compile with these flags links (no `-c`, `-S`, `-E` or
/// `-fsyntax-only`).
fn gcc_links(mode: &[String], args: &[String]) -> bool {
    !mode.iter().chain(args).any(|f| matches!(f.as_str(), "-c" | "-S" | "-E" | "-fsyntax-only"))
}

/// The `diag:` directives a compile by a `kind` compiler is checked
/// against (spec/harness.md "Diagnostics"): `None` under GCC, whose wording
/// is not kiln's or clang's (`diag:` and `strict-diags` are not checked);
/// otherwise the test's, with `dup(clang)` groups doubled under clang.
fn diag_directives_for(spec: &TestSpec, kind: CompilerKind) -> Option<Vec<DiagDirective>> {
    (kind != CompilerKind::Gcc)
        .then(|| diag_parse::expand_clang_dups(&spec.diags, kind == CompilerKind::Clang))
}

fn unsupported_by(spec: &TestSpec, kind: CompilerKind) -> Option<String> {
    let needs = |what: &str, who: &str| {
        Some(format!("not supported by this compiler (`{what}` needs {who})"))
    };
    if !spec.modules.is_empty() && !kind.speaks_clang() {
        return needs("module:", "kiln or clang");
    }
    // A `unit:` file is one more ordinary translation unit, which GCC
    // compiles and links like any other (`build_two_step`; WP-1261).
    if !spec.units.is_empty() && !kind.speaks_clang() && kind != CompilerKind::Gcc {
        return needs("unit:", "kiln, clang or GCC");
    }
    if spec.unit_by_clang.contains(&true) && !kind.speaks_clang() {
        return needs("clang-unit:", "kiln or clang");
    }
    if !spec.header_units.is_empty() && !kind.speaks_clang() {
        return needs("header-unit:", "kiln or clang");
    }
    if spec.as_header_unit && !kind.speaks_clang() {
        return needs("as-header-unit", "kiln or clang");
    }
    if spec.pch.is_some() && !kind.speaks_clang() {
        return needs("pch:", "kiln or clang");
    }
    if spec.verify && !kind.speaks_clang() {
        return needs("verify", "kiln or clang");
    }
    if matches!(spec.expect, Expect::Cfg | Expect::Ast) && !kind.speaks_clang() {
        let name = if spec.expect == Expect::Cfg { "expect: cfg" } else { "expect: ast" };
        return needs(name, "kiln or clang");
    }
    if spec.expect == Expect::Ice && kind != CompilerKind::Kiln {
        return needs("expect: ice", "kiln");
    }
    None
}

/// `-E` output of GCC under test without the line marker of the header
/// GCC includes before every hosted translation unit (`stdc-predef.h`,
/// which holds only `#define`s). kiln and clang include nothing, so the
/// marker is no difference in the test (WP-1261).
fn without_gcc_preinclude(out: &str) -> String {
    out.lines()
        .filter(|l| {
            !(l.starts_with("# ")
                && l.split('"').nth(1).is_some_and(|f| f.ends_with("/stdc-predef.h")))
        })
        .flat_map(|l| [l, "\n"])
        .collect()
}

/// Why GCC under test cannot run a test written as a module unit, or one
/// whose `args` name a clang module file (WP-1261). kiln and clang take a
/// module-declaration or `import` with `-std=c++20` and up; GCC needs
/// `-fmodules` and writes its CMIs to `gcm.cache/` in the working
/// directory, which the harness does not drive, and it reads
/// `-fmodule-file=` as a D option. This is the same rule as `module:`.
fn gcc_module_syntax(spec: &TestSpec, source: &str) -> Option<String> {
    let flag = spec
        .args
        .iter()
        .find(|a| a.starts_with("-fmodule-file=") || a.starts_with("-fprebuilt-module-path="));
    if let Some(flag) = flag {
        return Some(format!(
            "not supported by this compiler (`{flag}` is a clang module flag; modules need kiln or clang)"
        ));
    }
    let line = source.lines().map(str::trim_start).find(|l| module_syntax_line(l))?;
    Some(format!(
        "not supported by this compiler (`{}` needs -fmodules under GCC; modules need kiln or clang)",
        line.trim_end()
    ))
}

/// Whether `line` (left-trimmed) opens a module-declaration, a global
/// module fragment (`module;`) or an import-declaration
/// ([module.unit]/1, [module.import]/1). Both words are plain
/// identifiers elsewhere, so each counts only before a name, a `:` that
/// does not start `::`, or (for `module`) a `;` or (for `import`) a
/// header-name.
fn module_syntax_line(line: &str) -> bool {
    let line = line.strip_prefix("export ").map_or(line, str::trim_start);
    let opens = |kw: &str, header_name: bool| {
        let Some(rest) = line.strip_prefix(kw) else { return false };
        let joined = rest.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
        let rest = rest.trim_start();
        let mut next = rest.chars();
        !joined
            && match next.next() {
                Some(';') => kw == "module",
                Some(':') => next.next() != Some(':'),
                Some('<' | '"') => header_name,
                Some(c) => c.is_alphabetic() || c == '_',
                None => false,
            }
    };
    opens("module", false) || opens("import", true)
}

/// Whether the last `-f[no-]crash-diagnostics[=…]` of `args` turns crash
/// diagnostics off (spec/driver.md "Internal compiler errors").
fn crash_diagnostics_off(args: &[String]) -> bool {
    args.iter()
        .rev()
        .find(|a| {
            *a == "-fno-crash-diagnostics"
                || a.starts_with("-fcrash-diagnostics")
                    && !a.starts_with("-fcrash-diagnostics-dir=")
        })
        .is_some_and(|a| a == "-fno-crash-diagnostics" || a == "-fcrash-diagnostics=off")
}

/// `a, b` (or `none`), for messages.
fn shown_paths(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "none".to_owned();
    }
    paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
}

/// A `debugger` test that drives a debugger not on `PATH` cannot run: a
/// SKIP, or under `require` (`KILN_REQUIRE_DEBUGGERS=1`) an ERROR, with
/// the reason.
fn debugger_gate(spec: &TestSpec, require: bool) -> Option<(Status, String)> {
    debugger_gate_in(spec, std::env::var_os("PATH").as_deref(), require)
}

/// [`debugger_gate`] with `path` as the value of `PATH`.
fn debugger_gate_in(
    spec: &TestSpec,
    path: Option<&std::ffi::OsStr>,
    require: bool,
) -> Option<(Status, String)> {
    if spec.expect != Expect::Debugger {
        return None;
    }
    let (name, _) = [("gdb", &spec.gdb), ("lldb", &spec.lldb)]
        .into_iter()
        .find(|(name, sc)| !sc.commands.is_empty() && debugger_program_in(name, path).is_none())?;
    Some(if require {
        let env = super::REQUIRE_DEBUGGERS_ENV;
        (Status::Error, format!("{env}=1 and `{name}` is not on PATH (`expect: debugger`)"))
    } else {
        (Status::Skip, format!("requires `{name}` on PATH (`expect: debugger`)"))
    })
}

/// A `requires: sanitizer-runtime` test whose runtime is `missing` (the
/// SKIP reason of `Test::missing_sanitizer_runtime`): a SKIP, or under
/// `require` (`KILN_REQUIRE_SANITIZER_RUNTIME=1`, GitHub CI) an ERROR, so
/// CI never passes with the runtime tests silently skipped (WP-1034).
fn sanitizer_runtime_gate(missing: String, require: bool) -> (Status, String) {
    if require {
        let env = super::REQUIRE_SANITIZER_RUNTIME_ENV;
        (Status::Error, format!("{env}=1 and the test {missing}"))
    } else {
        (Status::Skip, missing)
    }
}

/// The first of `checks` that no output line after the previous match
/// contains (checks match successive lines, in order).
fn first_missing_check<'c>(out: &str, checks: &'c [String]) -> Option<&'c str> {
    let mut lines = out.lines();
    checks.iter().find(|c| !lines.by_ref().any(|l| l.contains(c.as_str()))).map(String::as_str)
}

/// An LLVM module without what differs between producers but not in the
/// program: comment lines and trailing comments (`; preds = ...`, `; No
/// predecessors!`), the
/// `; ModuleID` and `source_filename` lines, and `!llvm.ident` with its
/// `"... version ..."` string node (`spec/harness.md` "IR tests").
fn ir_normalize(ir: &str) -> String {
    let mut out = String::new();
    for line in ir.lines() {
        let line = match line.find("; preds = ").or_else(|| line.find("; No predecessors!")) {
            Some(i) if !line.starts_with(';') => line[..i].trim_end(),
            _ => line,
        };
        let producer = line.starts_with('!')
            && line.contains("= !{!\"")
            && (line.contains("clang version") || line.contains("kiln version"));
        if line.starts_with(';')
            || line.starts_with("source_filename")
            || line.starts_with("!llvm.ident")
            || producer
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Compares two LLVM modules after [`ir_normalize`]: a line diff, or
/// `None` when they agree.
fn ir_diff(want: &str, got: &str) -> Option<String> {
    let (theirs, ours) = (ir_normalize(want), ir_normalize(got));
    (theirs != ours).then(|| {
        format!(
            "the LLVM IR differs from the oracle's\n--- diff (-oracle +actual) ---\n{}",
            indent(&line_diff(&theirs, &ours))
        )
    })
}

/// Compares record-layout dumps block by block, in order (clang's builtin
/// records dropped): the first differing block with both texts and a line
/// diff, or `None` when they agree.
fn layout_diff(want: &str, got: &str) -> Option<String> {
    let (theirs, ours) = (record_layout_blocks(want), record_layout_blocks(got));
    if theirs == ours {
        return None;
    }
    let first = theirs.iter().zip(&ours).take_while(|(t, o)| t == o).count();
    let oracle = theirs.get(first).copied().unwrap_or("");
    let actual = ours.get(first).copied().unwrap_or("");
    let shown =
        |blk: &str| if blk.is_empty() { "    <no block>\n".to_owned() } else { indent(blk) };
    Some(format!(
        "record layout block {} differs from the oracle's ({} blocks, oracle {}):\n\
         --- oracle ---\n{}--- actual ---\n{}--- diff (-oracle +actual) ---\n{}",
        first + 1,
        ours.len(),
        theirs.len(),
        shown(oracle),
        shown(actual),
        indent(&line_diff(oracle, actual))
    ))
}

/// The most blocks shown on each side of a vtable mismatch.
const MAX_SHOWN_BLOCKS: usize = 4;

/// Compares vtable dumps as sets of blocks (`Original map` sections and
/// repeats dropped). Blocks with the same first line on both sides are
/// shown as a line diff; the rest are listed per side. `None` when the
/// sets are equal.
fn vtables_diff(want: &str, got: &str) -> Option<String> {
    let (w, g) = (vtable_blocks(want), vtable_blocks(got));
    if w == g {
        return None;
    }
    let head = |b: &str| b.lines().next().unwrap_or_default().to_owned();
    let only_w: Vec<&String> = w.difference(&g).collect();
    let only_g: Vec<&String> = g.difference(&w).collect();
    let mut out = format!(
        "vtable dump differs from the oracle's, as sets of blocks ({} blocks, oracle {}):\n",
        g.len(),
        w.len()
    );
    let mut paired = Vec::new();
    let mut shown = 0;
    for a in &only_w {
        if let Some(b) = only_g.iter().find(|b| head(b) == head(a)) {
            paired.push(head(a));
            if shown < MAX_SHOWN_BLOCKS {
                let _ = write!(
                    out,
                    "block `{}` differs (-oracle +actual):\n{}",
                    head(a),
                    indent(&line_diff(a, b))
                );
            }
            shown += 1;
        }
    }
    for (side, blocks) in [("the oracle's", &only_w), ("the actual", &only_g)] {
        let rest: Vec<&&String> = blocks.iter().filter(|b| !paired.contains(&head(b))).collect();
        if rest.is_empty() {
            continue;
        }
        let _ = writeln!(out, "only in {side} dump ({}):", rest.len());
        for b in rest.iter().take(MAX_SHOWN_BLOCKS) {
            out.push_str(&indent(b));
        }
        if rest.len() > MAX_SHOWN_BLOCKS {
            let _ = writeln!(out, "    ... and {} more", rest.len() - MAX_SHOWN_BLOCKS);
        }
    }
    if shown > MAX_SHOWN_BLOCKS {
        let _ = writeln!(out, "... and {} more differing blocks", shown - MAX_SHOWN_BLOCKS);
    }
    Some(out)
}

/// A line diff of two dumps, or `None` when they are equal up to trailing
/// whitespace on each line and trailing blank lines.
fn ast_diff(want: &str, got: &str) -> Option<String> {
    let norm = |s: &str| {
        let mut lines: Vec<&str> = s.lines().map(str::trim_end).collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    };
    let (w, g) = (norm(want), norm(got));
    (w != g).then(|| line_diff(&w, &g))
}

/// Indents every line by four spaces (and terminates the last one).
/// The last `n` lines of `s` (an out-of-memory death's stderr can be long;
/// the cause is at its end).
fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let skip = lines.len().saturating_sub(n);
    let mut out = if skip > 0 { format!("[{skip} earlier lines]\n") } else { String::new() };
    for l in &lines[skip..] {
        out.push_str(l);
        out.push('\n');
    }
    out
}

pub fn indent(s: &str) -> String {
    let mut out = String::new();
    for line in s.lines() {
        out.push_str("    ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The `-fclang-compat` level for a kiln run beside a clang `oracle`
/// major (`Runner::clang_compat`).
fn compat_for(
    oracle: u32,
    at_least: Option<directives::ClangVersion>,
    below: Option<directives::ClangVersion>,
) -> u32 {
    let levels = crate::oracle::SUPPORTED;
    if let Some(r) = at_least.filter(|r| oracle < r[0]) {
        return levels.iter().copied().find(|&l| l >= r[0]).unwrap_or(oracle);
    }
    if let Some(b) = below.filter(|b| oracle >= b[0]) {
        return levels.iter().copied().rev().find(|&l| l < b[0]).unwrap_or(oracle);
    }
    oracle
}

/// Helpers of `tests/support/kiln_meta.h` that its header-differential
/// stand-in (`tests/support/meta-header/kiln_meta.h`) also defines, over
/// the standard API: tests that use them still run in the mode.
const META_HEADER_HELPERS: &[&str] = &["__kiln_data_members", "__kiln_info_array"];

/// Functions `tests/support/kiln_meta.h` declares in `std::meta` that the
/// standard does not (kiln extensions without the `__kiln_` prefix).
const META_HEADER_EXTENSIONS: &[&str] = &["name_of"];

/// Minimum compile timeout for module, header-unit, and `import std` tests
/// under `--written-ref-keys-sweep`.
const KEYS_SWEEP_MODULE_TIMEOUT: Duration = Duration::from_secs(300);

/// Compile timeout for a `--written-ref-keys-sweep` unit: module, header-unit,
/// and standard-module (`import std`) tests get at least 300s so key recording
/// and verification do not time out on large standard-library module builds.
pub(super) fn keys_sweep_compile_timeout(
    base: Duration,
    spec: &TestSpec,
    source: &str,
) -> Duration {
    if !spec.modules.is_empty()
        || !spec.header_units.is_empty()
        || is_heavy_std_module_source(source)
    {
        base.max(KEYS_SWEEP_MODULE_TIMEOUT)
    } else {
        base
    }
}

/// Whether a `//@ verify` test's source expects a compile error or fatal
/// diagnostic (`expected-error` or `expected-fatal`, including `@line`,
/// `-re`, or count suffixes).
fn verify_expects_error(source: &str) -> bool {
    for needle in ["expected-error", "expected-fatal"] {
        let mut rest = source;
        while let Some(i) = rest.find(needle) {
            let before_ok = i == 0
                || (!rest.as_bytes()[i - 1].is_ascii_alphanumeric()
                    && rest.as_bytes()[i - 1] != b'-'
                    && rest.as_bytes()[i - 1] != b'_');
            let after = &rest[i + needle.len()..];
            let after_ok = after.is_empty()
                || matches!(
                    after.as_bytes()[0],
                    b' ' | b'\t' | b'@' | b'{' | b'-' | b'*' | b'+' | b'\r' | b'\n'
                );
            if before_ok && after_ok {
                return true;
            }
            rest = after;
        }
    }
    false
}

/// Why `--written-ref-keys-sweep` leaves a test out: only well-formed tests
/// Whether `--written-ref-keys-sweep` skips `spec`. Every non-preprocessor
/// conformance test (well-formed, `compile-fail`, `verify`, and
/// `as-header-unit`) that is not marked `xfail` for kiln and matches the
/// active clang compatibility version is swept.
pub(super) fn written_ref_keys_sweep_skip(
    spec: &TestSpec,
    _source: &str,
    clang_major: u32,
) -> Option<String> {
    if let Some(r) = spec.xfail_reason(CompilerKind::Kiln) {
        return Some(format!("xfail for kiln (`{r}`, `--written-ref-keys-sweep`)"));
    }
    if let Some(min) = spec.requires_clang
        && [clang_major, 0, 0] < min
    {
        return Some(format!(
            "requires clang>={}.{}.{}; active compat is {clang_major}",
            min[0], min[1], min[2]
        ));
    }
    if let Some(max) = spec.requires_clang_below
        && [clang_major, 0, 0] >= max
    {
        return Some(format!(
            "requires clang<{}.{}.{}; active compat is {clang_major}",
            max[0], max[1], max[2]
        ));
    }
    let swept = matches!(
        spec.expect,
        Expect::CompileOk
            | Expect::CompileFail
            | Expect::Run
            | Expect::Ir
            | Expect::Layout
            | Expect::Vtables
            | Expect::Debugger
            | Expect::Ast
            | Expect::Cfg
    );
    (!swept).then(|| {
        format!("not swept (`expect: {}`, `--written-ref-keys-sweep`)", spec.expect.as_str())
    })
}

const KEYS_SWEEP_DROPPED: &[&[&str]] = &[
    &["-Xclang", "-disable-llvm-passes"],
    &["-emit-llvm"],
    &["-S"],
    &["-c"],
    &["-fkiln-dump-written-refs"],
    &["-fkiln-dump-written-ref-census"],
    &["-fkiln-dump-decl-extents"],
    &["-fkiln-dump-fn-names"],
    &["-fkiln-dump-odr-uses"],
    &["-fkiln-odr-uses"],
    &["-fkiln-dump-expr-extents"],
    &["-fkiln-dump-stmt-extents"],
    &["-fkiln-written-refs"],
    &["-fkiln-written-ref-keys"],
    &["-fkiln-decl-extents"],
];

/// Rejects crashes, hangs, ICEs, panics, and (under keys-on) internal verifier
/// failures during `--written-ref-keys-sweep`.
fn check_keys_sweep_health(what: &str, o: &Output, keys_on: bool) -> Result<(), Problem> {
    let stderr = o.stderr_str();
    let mode_desc = if keys_on { "with -fkiln-written-ref-keys" } else { "with keys off" };
    let crashed = o.code().is_none()
        || o.code() == Some(70)
        || stderr.contains("panicked at")
        || stderr.contains("internal compiler error: ")
        || stderr.contains("PLEASE submit a bug report");
    if crashed {
        let how = if o.timed_out() { "hung" } else { "crashed" };
        return Err(Problem::Fail(format!(
            "compiler {how} on {what} {mode_desc} ({})\n{}",
            o.describe_end(),
            indent(&stderr)
        )));
    }
    if keys_on && stderr.contains("kiln internal check failed") {
        return Err(Problem::Fail(format!(
            "written-reference internal check failed on {what} {mode_desc} ({})\n{}",
            o.describe_end(),
            indent(&stderr)
        )));
    }
    Ok(())
}

/// Replaces the pass-specific scratch artifact directory (`keys-on/` or
/// `keys-off/`) with a stable placeholder before comparing diagnostics so
/// messages that name a `.pcm` or `.pch` file do not false-fail on directory
/// separation.
fn normalize_keys_sweep_stderr(stderr: &str, artifact_dir: &Path) -> String {
    let prefix = artifact_dir.to_string_lossy();
    if prefix.is_empty() {
        stderr.to_owned()
    } else {
        stderr.replace(prefix.as_ref(), "<sweep-dir>")
    }
}

/// Compares the parsed diagnostic sequence (including multiplicity and order)
/// and exit status of a keys-off compile against a `-fkiln-written-ref-keys`
/// compile (WP-4827, WP-4834). Returns `None` when they match.
pub(super) fn keys_sweep_diag_diff(
    plain_stderr: &str,
    keys_stderr: &str,
    plain_ok: bool,
    keys_ok: bool,
) -> Option<String> {
    keys_sweep_unit_diag_diff(None, plain_stderr, keys_stderr, plain_ok, keys_ok)
}

/// Like [`keys_sweep_diag_diff`], optionally naming a producer unit
/// (`header unit ...`, `module ...`, or `precompiled header ...`) in the
/// failure header (WP-4834).
fn keys_sweep_unit_diag_diff(
    unit: Option<&str>,
    plain_stderr: &str,
    keys_stderr: &str,
    plain_ok: bool,
    keys_ok: bool,
) -> Option<String> {
    let plain_diags = diag_parse::parse(plain_stderr);
    let keys_diags = diag_parse::parse(keys_stderr);
    let same_diags = plain_diags.len() == keys_diags.len()
        && plain_diags
            .iter()
            .zip(&keys_diags)
            .all(|(a, b)| a.loc == b.loc && a.severity == b.severity && a.message == b.message);
    if plain_ok == keys_ok && same_diags {
        return None;
    }
    let fmt_list = |ds: &[Diagnostic]| -> String {
        let mut s = String::new();
        for d in ds {
            let _ = writeln!(s, "{}", d.raw);
        }
        s
    };
    let diff = line_diff(&fmt_list(&plain_diags), &fmt_list(&keys_diags));
    let where_str = unit.map_or_else(String::new, |u| format!(" in {u}"));
    Some(format!(
        "diagnostics drifted{where_str} with -fkiln-written-ref-keys (keys-off ok={plain_ok} diags={}, keys-on ok={keys_ok} diags={})\n{}",
        plain_diags.len(),
        keys_diags.len(),
        indent(&diff)
    ))
}

fn keys_sweep_spec(spec: &TestSpec) -> TestSpec {
    let mut out = spec.clone();
    out.written_refs = None;
    out.decl_extents = None;
    out.fn_names = None;
    out.odr_uses = None;
    out.inst_report = None;
    out.oven.clear();
    let mut args = Vec::with_capacity(spec.args.len());
    let mut i = 0;
    'next: while i < spec.args.len() {
        for drop in KEYS_SWEEP_DROPPED {
            if spec.args[i..].starts_with(&drop.iter().map(|d| (*d).to_owned()).collect::<Vec<_>>())
            {
                i += drop.len();
                continue 'next;
            }
        }
        if spec.args[i].starts_with("-fkiln-instantiation-report") {
            i += 1;
            continue;
        }
        args.push(spec.args[i].clone());
        i += 1;
    }
    out.args = args;
    out
}

/// Why the debug-info sweep (`--debug-sweep`) leaves a test out: only the
/// kinds that compile valid code to an object (compile-ok, run, ir,
/// layout, vtables, debugger) are swept.
pub(super) fn debug_sweep_skip(spec: &TestSpec) -> Option<String> {
    let swept = matches!(
        spec.expect,
        Expect::CompileOk
            | Expect::Run
            | Expect::Ir
            | Expect::Layout
            | Expect::Vtables
            | Expect::Debugger
    );
    (!swept).then(|| format!("not swept (`expect: {}`, `--debug-sweep`)", spec.expect.as_str()))
}

/// The flags that make a compile stop before the backend lowers LLVM's
/// own intrinsics (an IR test's `-Xclang -disable-llvm-passes`) or write
/// something other than an object: the debug-info sweep drops them from a
/// test's `args:` and keeps the rest, so that an `expect: ir` test is
/// compiled to an object and checked rather than failed in `llc` on an
/// unlowered `llvm.instrprof.*` or `llvm.coro.*` call, as clang's driver
/// would be (WP-1563; spec/harness.md "Debug-info sweep").
const SWEEP_DROPPED: &[&[&str]] = &[&["-Xclang", "-disable-llvm-passes"], &["-emit-llvm"], &["-S"]];

/// The test as the debug-info sweep compiles it: [`SWEEP_DROPPED`] removed.
pub(super) fn sweep_spec(spec: &TestSpec) -> TestSpec {
    let mut out = spec.clone();
    let mut args = Vec::with_capacity(spec.args.len());
    let mut i = 0;
    'next: while i < spec.args.len() {
        for drop in SWEEP_DROPPED {
            if spec.args[i..].starts_with(&drop.iter().map(|d| (*d).to_owned()).collect::<Vec<_>>())
            {
                i += drop.len();
                continue 'next;
            }
        }
        args.push(spec.args[i].clone());
        i += 1;
    }
    out.args = args;
    out
}

/// Whether a compile that did not succeed CRASHED (WP-1563): killed by a
/// signal, timed out, the exit status of an internal compiler error under
/// `-fno-crash-diagnostics` (70, `crash::EXIT_CRASH_NO_DIAGNOSTICS` of
/// `kiln_driver`), or a crash report on stderr (a panic, an ICE line, LLVM's
/// "PLEASE submit a bug report", a reproducer's `diagnostic msg:` lines).
/// `None` for an ordinary failure with diagnostics.
pub(super) fn sweep_crash(
    code: Option<i32>,
    timed_out: bool,
    stderr: &str,
) -> Option<&'static str> {
    const MARKERS: &[&str] = &[
        "panicked at",
        "internal compiler error: ",
        "PLEASE submit a bug report",
        "note: diagnostic msg: ",
        "preprocessed source and associated run script",
    ];
    if timed_out {
        Some("hung")
    } else if code.is_none() || code == Some(70) || MARKERS.iter().any(|m| stderr.contains(m)) {
        Some("crashed")
    } else {
        None
    }
}

/// Whether a crash is kiln's own (a panic, an internal compiler error),
/// which no control excuses, rather than LLVM's backend.
pub(super) fn kiln_crash(code: Option<i32>, stderr: &str) -> bool {
    code == Some(70)
        || stderr.contains("panicked at")
        || stderr.contains("internal compiler error: ")
}

/// LLVM bitcode (raw or in its wrapper): what `-flto -c` writes.
pub(super) fn is_bitcode(bytes: &[u8]) -> bool {
    bytes.starts_with(b"BC\xC0\xDE") || bytes.starts_with(&[0xDE, 0xC0, 0x17, 0x0B])
}

/// Why the header-differential mode (`--meta-header`) leaves a test out,
/// or `None` when it runs it: it must include a `kiln_meta*.h`, not say
/// `meta-header: skip`, be a kind whose outcome does not depend on the
/// header's declarations (`compile-ok`, `compile-fail`, `run`,
/// `no-crash`), not select libc++, and name no kiln extension
/// (`__kiln_*`, other than [`META_HEADER_HELPERS`], or a call of one of
/// [`META_HEADER_EXTENSIONS`]).
pub(super) fn meta_header_skip(spec: &TestSpec, source: &str) -> Option<String> {
    const MODE: &str = "meta-header mode";
    if !includes_kiln_meta(source) {
        return Some(format!("{MODE}: does not include kiln_meta.h"));
    }
    stand_in_skip(MODE, spec, source)
}

/// The skip-reason prefix of a stand-in-header test under GCC.
const GCC_MODE: &str = "GCC under test";

/// The stand-in `kiln_meta.h` directory (`tests/support/meta-header`).
pub(super) fn stand_in_dir(root: &Path) -> PathBuf {
    root.join("tests").join("support").join("meta-header")
}

/// Whether `source` includes a `kiln_meta*.h`.
fn includes_kiln_meta(source: &str) -> bool {
    source.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with('#') && t.contains("include") && t.contains("\"kiln_meta")
    })
}

/// Why a test that includes `kiln_meta.h` cannot run over the stand-in
/// header (spec/harness.md "Header-differential mode", and "GCC as the
/// compiler under test"): `MODE` prefixes the reason.
pub(super) fn stand_in_skip(mode: &str, spec: &TestSpec, source: &str) -> Option<String> {
    if let Some(r) = &spec.meta_header_skip {
        return Some(format!("{mode}: {r}"));
    }
    if !matches!(
        spec.expect,
        Expect::CompileOk | Expect::CompileFail | Expect::Run | Expect::NoCrash
    ) {
        return Some(format!(
            "{mode}: a {:?} test compares kiln_meta.h's own declarations",
            spec.expect
        ));
    }
    if spec.args.iter().any(|a| a == "-stdlib=libc++" || a.starts_with("-nostdinc")) {
        return Some(format!("{mode}: the test does not use libstdc++"));
    }
    let mut rest = source;
    while let Some(i) = rest.find("__kiln_") {
        let tail = &rest[i..];
        let end =
            tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(tail.len());
        let ident = &tail[..end];
        if !META_HEADER_HELPERS.contains(&ident) {
            return Some(format!("{mode}: uses the kiln extension `{ident}`"));
        }
        rest = &tail[end..];
    }
    for ext in META_HEADER_EXTENSIONS {
        let call = format!("{ext}(");
        let called = source
            .match_indices(&call)
            .any(|(i, _)| !source[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        if called {
            return Some(format!("{mode}: uses the kiln extension `{ext}`"));
        }
    }
    None
}

/// Whether `clang` finds the host's undefined-behaviour and address
/// sanitizer runtime archives, in
/// either compiler-rt layout (`lib/linux/libclang_rt.<rt>-<arch>.a` or the
/// per-target `lib/<triple>/libclang_rt.<rt>.a`). Probed once per clang.
fn has_sanitizer_runtime(clang: &Path) -> bool {
    static SEEN: std::sync::Mutex<Vec<(PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, ok)) = seen.iter().find(|(c, _)| c == clang) {
        return *ok;
    }
    let ask = |arg: &str| {
        Command::new(clang)
            .arg(arg)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
    };
    let arch = std::env::consts::ARCH;
    let runtime_dir = ask("--print-runtime-dir");
    let ok = ["ubsan_standalone", "asan"].iter().all(|rt| {
        let old = ask(&format!("-print-file-name=libclang_rt.{rt}-{arch}.a"));
        let new = runtime_dir.as_ref().map(|d| d.join(format!("libclang_rt.{rt}.a")));
        [old, new].into_iter().flatten().any(|p| p.is_absolute() && p.is_file())
    });
    seen.push((clang.to_owned(), ok));
    ok
}

/// The C driver installed beside the C++ driver `program` (`clang++-19`
/// -> `clang-19`, `g++-16` -> `gcc-16`, in the same directory, or on
/// `PATH` for a bare name), which a C test's compile runs (spec/harness.md
/// "C tests"); `program` itself when there is none.
pub(crate) fn c_driver(program: &Path) -> PathBuf {
    let Some(name) = program.file_name().and_then(|n| n.to_str()) else {
        return program.to_owned();
    };
    let c = if let Some(rest) = name.strip_prefix("clang++") {
        format!("clang{rest}")
    } else if let Some(i) = name.rfind("g++") {
        format!("{}gcc{}", &name[..i], &name[i + 3..])
    } else {
        return program.to_owned();
    };
    match program.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(d) => Some(d.join(&c)).filter(|p| p.is_file()),
        None => std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&c).is_file()))
            .then(|| PathBuf::from(&c)),
    }
    .unwrap_or_else(|| program.to_owned())
}

#[cfg(test)]
mod compat_tests {
    use super::{
        DumpKind, GCC_MODE, Status, c_driver, compat_for, compiler_flags, crash_diagnostics_off,
        debugger_gate_in, diag_directives_for, first_missing_check, gcc_links, includes_kiln_meta,
        ir_diff, ir_normalize, ir_target_flag, module_syntax_line, stand_in_skip,
        without_gcc_preinclude,
    };
    use crate::test::directives::{CompilerKind, Lang, parse};

    /// A C test's compile runs the C driver beside the C++ one (WP-1275).
    #[test]
    fn c_driver_is_found_beside_the_cxx_driver() {
        let d = std::env::temp_dir().join(format!("kiln-cdriver-wp1275-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["clang++-19", "clang-19", "g++-16", "gcc-16", "clang++-7"] {
            std::fs::write(d.join(f), "").unwrap();
        }
        assert_eq!(c_driver(&d.join("clang++-19")), d.join("clang-19"));
        assert_eq!(c_driver(&d.join("g++-16")), d.join("gcc-16"));
        // No C driver beside it, or not a C++ driver: the program itself.
        assert_eq!(c_driver(&d.join("clang++-7")), d.join("clang++-7"));
        assert_eq!(c_driver(&d.join("kiln++")), d.join("kiln++"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// WP-1249: GCC as the compiler under test gets the mode's and the
    /// test's flags in GCC's spelling (`oracle::gcc_args`); kiln and clang
    /// get them unchanged.
    #[test]
    fn gcc_under_test_gets_gcc_spelling() {
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let args = v(&[
            "-freflection",
            "--gcc-toolchain=/usr/local",
            "-ferror-limit=0",
            "-fclang-compat=19",
            "-Xclang",
            "-verify",
            "-I",
            "tests/support",
        ]);
        assert_eq!(
            compiler_flags(true, None, &args),
            v(&["-freflection", "-fmax-errors=0", "-I", "tests/support"])
        );
        assert_eq!(compiler_flags(false, None, &args), args);
        let mode = v(&["-fsyntax-only", "-ferror-limit=0"]);
        assert_eq!(compiler_flags(true, None, &mode), v(&["-fsyntax-only", "-fmax-errors=0"]));
        assert_eq!(compiler_flags(false, None, &mode), mode);
    }

    /// WP-1261: the lines that make a test a module unit, which GCC under
    /// test skips ([module.unit]/1, [module.import]/1), and look-alikes
    /// that use `module`/`import` as identifiers.
    #[test]
    fn module_syntax_lines() {
        for l in [
            "module;",
            "export module M;",
            "module m.dir;",
            "module :private;",
            "import std;",
            "export import :part;",
            "import <vector>;",
            "import \"h.h\";",
        ] {
            assert!(module_syntax_line(l), "{l}");
        }
        for l in
            ["module::f();", "import = 3;", "modules m;", "importer x;", "import;", "int module;"]
        {
            assert!(!module_syntax_line(l), "{l}");
        }
    }

    /// WP-1261: GCC's `stdc-predef.h` marker is dropped from its `-E`
    /// output; every other line stays.
    #[test]
    fn gcc_preinclude_marker_dropped() {
        let out = "# 0 \"t.cpp\"\n# 1 \"/usr/include/stdc-predef.h\" 1 3 4\n# 0 \"<command-line>\" 2\nint x;\n";
        assert_eq!(
            without_gcc_preinclude(out),
            "# 0 \"t.cpp\"\n# 0 \"<command-line>\" 2\nint x;\n"
        );
    }

    /// WP-1249: which `diag:` directives each compiler kind is checked
    /// against (spec/harness.md "Diagnostics"): none under GCC, the test's
    /// under kiln, and under clang the test's with `dup(clang)` doubled.
    #[test]
    fn diag_directives_per_compiler_kind() {
        let src = "//@ expect: compile-fail\n//@ strict-diags\n\
                   //@ diag: 5 error \"once\" dup(clang)\n//@ diag: 5 note \"here\"\n\
                   //@ diag: 6 warning \"unused\"\n";
        let spec = parse(src, Lang::Cxx).unwrap();
        let lines =
            |k| diag_directives_for(&spec, k).map(|d| d.iter().map(|d| d.line).collect::<Vec<_>>());
        assert_eq!(lines(CompilerKind::Gcc), None);
        assert_eq!(lines(CompilerKind::Kiln), Some(vec![5, 5, 6]));
        assert_eq!(lines(CompilerKind::Clang), Some(vec![5, 5, 5, 5, 6]));
        assert_eq!(lines(CompilerKind::Other), Some(vec![5, 5, 6]));
    }

    /// spec/harness.md "GCC as the compiler under test": a GCC compile
    /// links libstdc++exp only when it links.
    #[test]
    fn gcc_links_unless_compile_only() {
        let v = |f: &[&str]| f.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(gcc_links(&[], &v(&["-O2"])));
        assert!(!gcc_links(&v(&["-fsyntax-only"]), &[]));
        assert!(!gcc_links(&[], &v(&["-c"])));
        assert!(!gcc_links(&v(&["-E"]), &v(&["-P"])));
    }

    /// spec/harness.md "GCC as the compiler under test": a test that
    /// includes `kiln_meta.h` reads the stand-in and is skipped for the
    /// header-differential mode's reasons, under its own prefix; a test
    /// that does not include it is not a stand-in test at all.
    #[test]
    fn gcc_under_test_stand_in_skip() {
        let skip = |src: &str| {
            let spec = parse(src, Lang::Cxx).unwrap();
            includes_kiln_meta(src).then(|| stand_in_skip(GCC_MODE, &spec, src)).flatten()
        };
        assert_eq!(skip("//@ expect: compile-ok\nint main() {}\n"), None);
        let meta = "//@ expect: compile-ok\n#include \"kiln_meta.h\"\n";
        assert_eq!(skip(meta), None);
        assert_eq!(
            skip(&format!("{meta}auto r = std::meta::__kiln_reflect_range(0);\n")),
            Some("GCC under test: uses the kiln extension `__kiln_reflect_range`".into())
        );
        assert_eq!(
            skip(&format!("//@ meta-header: skip step budget\n{meta}")),
            Some("GCC under test: step budget".into())
        );
        let pp = "//@ expect: pp\n#include \"kiln_meta.h\"\n";
        assert!(skip(pp).is_some_and(|r| r.starts_with("GCC under test: a Pp test")));
    }

    /// spec/harness.md "Oracle toolchain": kiln imitates the oracle, or
    /// the clang a `requires:` names when the oracle does not meet it.
    /// WP-1034: a missing sanitizer runtime is a SKIP, or an ERROR that
    /// names `KILN_REQUIRE_SANITIZER_RUNTIME` when CI requires the runtimes.
    #[test]
    fn sanitizer_runtime_gate_skips_or_errors() {
        let why = "requires sanitizer-runtime; the oracle (clang++-22) has no UBSan/ASan runtime";
        assert_eq!(super::sanitizer_runtime_gate(why.into(), false), (Status::Skip, why.into()));
        let (status, msg) = super::sanitizer_runtime_gate(why.into(), true);
        assert_eq!(status, Status::Error);
        assert_eq!(msg, format!("KILN_REQUIRE_SANITIZER_RUNTIME=1 and the test {why}"));
    }

    #[test]
    fn compat_level() {
        assert_eq!(compat_for(22, None, None), 22);
        assert_eq!(compat_for(19, None, None), 19);
        assert_eq!(compat_for(19, Some([22, 0, 0]), None), 22);
        assert_eq!(compat_for(22, Some([22, 0, 0]), None), 22);
        assert_eq!(compat_for(19, Some([20, 0, 0]), None), 22);
        assert_eq!(compat_for(22, None, Some([22, 0, 0])), 19);
        assert_eq!(compat_for(19, None, Some([22, 0, 0])), 19);
    }

    #[test]
    fn crash_diagnostics_off_takes_the_last_flag() {
        let v = |a: &[&str]| {
            crash_diagnostics_off(&a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        assert!(!v(&[]));
        assert!(v(&["-fno-crash-diagnostics"]));
        assert!(v(&["-fcrash-diagnostics", "-fcrash-diagnostics=off"]));
        assert!(!v(&["-fno-crash-diagnostics", "-fcrash-diagnostics=all"]));
        assert!(v(&["-fno-crash-diagnostics", "-fcrash-diagnostics-dir=/x"]));
    }

    #[test]
    fn debugger_checks_match_successive_lines_in_order() {
        let out = "Breakpoint 1, f (v=3) at t.cpp:4\n$1 = 3\n$2 = {x = 1, y = 2}\n";
        let c = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(first_missing_check(out, &c(&["t.cpp:4", "$1 = 3", "x = 1"])), None);
        // In order: `$1` cannot match before the breakpoint line's match.
        assert_eq!(first_missing_check(out, &c(&["$2", "$1 = 3"])), Some("$1 = 3"));
        // One line satisfies one check only.
        assert_eq!(first_missing_check(out, &c(&["$1", "= 3"])), Some("= 3"));
        assert_eq!(first_missing_check(out, &c(&["nowhere"])), Some("nowhere"));
    }

    /// spec/harness.md "Debugger tests": a missing debugger is a SKIP,
    /// an ERROR under `KILN_REQUIRE_DEBUGGERS=1`, and nothing when the
    /// test does not drive it.
    #[test]
    fn debugger_gate_skips_or_errors_without_the_debugger() {
        let dir = std::env::temp_dir().join(format!("kiln-debugger-gate-{}", std::process::id()));
        let (empty, tools) = (dir.join("empty"), dir.join("tools"));
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(tools.join("gdb"), "").unwrap();
        let both = parse(
            "//@ expect: debugger\n//@ gdb: run\n//@ gdb-check: x\n//@ lldb: run\n\
             //@ lldb-check: x\n",
            Lang::Cxx,
        )
        .unwrap();
        let gdb_only =
            parse("//@ expect: debugger\n//@ gdb: run\n//@ gdb-check: x\n", Lang::Cxx).unwrap();
        let none = empty.as_os_str();
        let (status, why) = debugger_gate_in(&both, Some(none), false).unwrap();
        assert_eq!(status, Status::Skip);
        assert_eq!(why, "requires `gdb` on PATH (`expect: debugger`)");
        let (status, why) = debugger_gate_in(&both, Some(none), true).unwrap();
        assert_eq!(status, Status::Error);
        assert_eq!(why, "KILN_REQUIRE_DEBUGGERS=1 and `gdb` is not on PATH (`expect: debugger`)");
        assert_eq!(debugger_gate_in(&both, None, true).unwrap().0, Status::Error);
        // gdb found, lldb missing.
        let (status, why) = debugger_gate_in(&both, Some(tools.as_os_str()), true).unwrap();
        assert_eq!(status, Status::Error);
        assert!(why.contains("`lldb`"), "{why}");
        // A test that drives only gdb needs only gdb.
        assert_eq!(debugger_gate_in(&gdb_only, Some(tools.as_os_str()), true), None);
        std::fs::write(tools.join("lldb-19"), "").unwrap();
        assert_eq!(debugger_gate_in(&both, Some(tools.as_os_str()), true), None);
        // Not a debugger test: never gated.
        let plain = parse("//@ expect: compile-ok\n", Lang::Cxx).unwrap();
        assert_eq!(debugger_gate_in(&plain, Some(none), true), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ir_normalize_drops_producer_lines_and_comments() {
        let clang = "; ModuleID = 'a.cpp'\nsource_filename = \"a.cpp\"\n\n\
                     ; Function Attrs: noinline\ndefine void @f() #0 {\n  br label %1\n\n\
                     1:                                                ; preds = %0\n  ret void\n\n\
                     2:                                                ; No predecessors!\n  ret void\n}\n\
                     !llvm.ident = !{!0}\n!0 = !{!\"Debian clang version 22.1.8\"}\n";
        let kiln = "; ModuleID = 'a.cpp'\nsource_filename = \"b.cpp\"\n\n\
                    define void @f() #0 {\n  br label %1\n\n1:\n  ret void\n\n2:\n  ret void\n}\n\
                    !llvm.ident = !{!0}\n!0 = !{!\"kiln version 0.0.1\"}\n";
        assert_eq!(ir_normalize(clang), ir_normalize(kiln));
        assert!(ir_diff(clang, kiln).is_none());
        let d = ir_diff(clang, &kiln.replacen("ret void", "unreachable", 1)).expect("a diff");
        assert!(d.contains("+  unreachable") && d.contains("-  ret void"), "{d}");
    }

    /// spec/harness.md "IR tests": both compilers are given the triple
    /// (clang's default vendor differs by build), unless the test names one.
    #[test]
    fn ir_tests_name_the_target_triple() {
        let plain = parse("//@ expect: ir\n", Lang::Cxx).unwrap();
        let flag = ir_target_flag(DumpKind::Ir, &plain, "x86_64");
        assert_eq!(flag.as_deref(), Some("--target=x86_64-unknown-linux-gnu"));
        let own =
            parse("//@ expect: ir\n//@ args: --target=aarch64-linux-gnu\n", Lang::Cxx).unwrap();
        assert_eq!(ir_target_flag(DumpKind::Ir, &own, "x86_64"), None);
        let layout = parse("//@ expect: layout\n", Lang::Cxx).unwrap();
        assert_eq!(ir_target_flag(DumpKind::Layout, &layout, "x86_64"), None);
    }
}
