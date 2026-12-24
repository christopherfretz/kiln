//! `cargo xtask ci --step oven-guard`: a gate for the speed of constant
//! evaluation (docs/VALIDATION.md "Constant-evaluation guard").
//!
//! Runs [`PROGRAMS`] of `bench/oven` with an optimized `kiln++` under
//! callgrind and compares each instruction count, and the Oven's own peak
//! memory, with the recorded figure of this architecture
//! (`bench/baselines/oven-guard-<arch>.txt`). A figure more than 1 % above or
//! below the recorded one fails: a gate whose baseline is not lowered after a
//! gain stops gating. Instruction counts do not depend on the load of the
//! host; what they do depend on (valgrind, glibc, rustc, the processor glibc
//! picks its copy loops for) is pinned where it can be and printed.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::util::{self, Profile, process};

/// The `bench/oven` programs the guard runs. None includes a library header:
/// a count must not depend on the host's libstdc++.
const PROGRAMS: [&str; 8] = [
    "table-nohdr",
    "virtual-dispatch",
    "churn-tree",
    "soa",
    "trial-rollback",
    "builtins-strlen",
    "ops-mix",
    "reflect-nohdr",
];

/// Programs of [`PROGRAMS`] that do not count as a guard of the interpreter
/// loop, marked in the printed table. They are compared like the others, but
/// a loss there moves them by about the margin only: `builtins-strlen` spends
/// its time in the builtins, and went up 1.05 % where the other seven went up
/// 1.5 to 6 %.
const NOT_A_GUARD: [&str; 1] = ["builtins-strlen"];

/// The build the baselines are taken with: what users run. The other
/// profiles do not stand in for it: a change that cost these programs 1 to
/// 6 % in `release` was invisible in `dev` and a small gain in `harness`.
const PROFILE: Profile = Profile::Release;

/// glibc counts one instruction per *iteration* of `rep movsb` under
/// valgrind and picks that loop by processor and size; these thresholds
/// keep it out of the counts. Other architectures ignore them.
const TUNABLES: &str = "glibc.cpu.x86_rep_movsb_threshold=1000000000:\
                        glibc.cpu.x86_rep_stosb_threshold=1000000000";

/// The text `crates/kiln_driver/src/main.rs` puts into the binary.
const PROFILE_MARKER: &str = "kiln-build-profile=";

/// How to re-record, in every message that asks for it.
const BLESS: &str = "cargo xtask ci --step oven-guard --bless \"<reason>\"";

/// What to do about a loss that earlier changes caused.
const DRIFT: &str = "docs/VALIDATION.md \"Drift from earlier changes\"";

/// `ci`'s options for this step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--guard-kiln <path>`: this `kiln++` instead of a build.
    pub kiln: Option<PathBuf>,
    /// `--bless <reason>`: record the figures instead of comparing them.
    pub bless: Option<String>,
}

impl Options {
    /// A usage error of `--bless`: no reason, or a CI job (`in_ci`).
    pub fn check(&self, in_ci: bool) -> Result<(), String> {
        let Some(reason) = &self.bless else { return Ok(()) };
        if reason.trim().is_empty() || reason.contains('\n') {
            return Err("`--bless` needs a reason of one line".into());
        }
        if in_ci {
            return Err("`--bless` does not run in CI ($CI is set): record the baseline \
                        in the pull request"
                .into());
        }
        Ok(())
    }
}

/// Is this a CI job?
pub fn in_ci() -> bool {
    std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false")
}

/// One program's figures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Figures {
    /// Instructions of the whole `kiln++` process (callgrind).
    instructions: u64,
    /// `peak-arena` of `-fconstexpr-stats`: bytes of abstract memory.
    peak: u64,
}

/// `bench/baselines/oven-guard-<arch>.txt`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Baseline {
    /// What the figures were recorded with (`profile`, `valgrind`, ...).
    setup: Vec<(String, String)>,
    programs: Vec<(String, Figures)>,
    /// One line per `--bless`, oldest first.
    history: Vec<String>,
}

impl Baseline {
    fn parse(text: &str) -> Result<Self, String> {
        let mut b = Self::default();
        for (n, line) in text.lines().enumerate() {
            let bad = || format!("line {}: `{line}`", n + 1);
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, rest) = line.split_once(": ").ok_or_else(bad)?;
            match key.split_once(' ') {
                Some(("program", name)) => {
                    let w: Vec<&str> = rest.split_whitespace().collect();
                    let ["instructions", i, "peak-bytes", p] = w[..] else { return Err(bad()) };
                    let figures = Figures {
                        instructions: i.parse().map_err(|_| bad())?,
                        peak: p.parse().map_err(|_| bad())?,
                    };
                    b.programs.push((name.to_owned(), figures));
                }
                Some(("setup", name)) => b.setup.push((name.to_owned(), rest.to_owned())),
                None if key == "history" => b.history.push(rest.to_owned()),
                _ => return Err(bad()),
            }
        }
        Ok(b)
    }

    fn render(&self) -> String {
        let mut s = format!(
            "# Baseline of `cargo xtask ci --step oven-guard` (docs/VALIDATION.md\n\
             # \"Constant-evaluation guard\"). Written by\n\
             # `{BLESS}`; do not edit by hand.\n"
        );
        for (k, v) in &self.setup {
            let _ = writeln!(s, "setup {k}: {v}");
        }
        for (p, f) in &self.programs {
            let _ =
                writeln!(s, "program {p}: instructions {} peak-bytes {}", f.instructions, f.peak);
        }
        for h in &self.history {
            let _ = writeln!(s, "history: {h}");
        }
        s
    }

    fn figures(&self, program: &str) -> Option<Figures> {
        self.programs.iter().find(|(p, _)| p == program).map(|&(_, f)| f)
    }

    fn setup(&self, key: &str) -> Option<&str> {
        self.setup.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// `now` against `recorded` in percent.
#[allow(clippy::cast_precision_loss, reason = "a printed percentage")]
fn percent(now: u64, recorded: u64) -> f64 {
    if recorded == 0 {
        return if now == 0 { 0.0 } else { 100.0 };
    }
    (now as f64 / recorded as f64 - 1.0) * 100.0
}

/// The failure text of one figure, if it lies more than 1 % off.
fn judge(program: &str, what: &str, now: u64, recorded: u64) -> Option<String> {
    let (n, r) = (u128::from(now) * 100, u128::from(recorded));
    let p = percent(now, recorded);
    if n > r * 101 {
        Some(format!(
            "{program}: {now} {what} is {p:+.2} % against the recorded {recorded} (at most +1 %): \
             constant evaluation got more expensive. Find the cause; if the cost is meant, \
             record it: {BLESS}"
        ))
    } else if n < r * 99 {
        Some(format!(
            "{program}: {now} {what} is {p:+.2} % against the recorded {recorded} (at least -1 %): \
             a gain. Lower the baseline in this PR, or the gate stops gating: {BLESS}"
        ))
    } else {
        None
    }
}

/// Every reason the measured figures do not pass against `baseline`.
fn compare(baseline: &Baseline, measured: &[(String, Figures)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (program, now) in measured {
        let Some(then) = baseline.figures(program) else {
            failures.push(format!(
                "{program}: the baseline has no row for this program. Record it: {BLESS}"
            ));
            continue;
        };
        failures.extend(judge(program, "instructions", now.instructions, then.instructions));
        failures.extend(judge(program, "bytes of Oven peak memory", now.peak, then.peak));
    }
    for (program, _) in &baseline.programs {
        if !measured.iter().any(|(p, _)| p == program) {
            failures.push(format!(
                "{program}: the baseline has a row for a program the step does not run. \
                 Drop it: {BLESS}"
            ));
        }
    }
    failures
}

/// The `<profile>` of `kiln-build-profile=<profile>;` in a binary.
fn profile_of(binary: &[u8]) -> Option<String> {
    let marker = PROFILE_MARKER.as_bytes();
    let at = binary.windows(marker.len()).position(|w| w == marker)? + marker.len();
    let end = binary[at..].iter().take(64).position(|&b| b == b';')?;
    String::from_utf8(binary[at..at + end].to_vec()).ok()
}

/// `kiln` was built with [`PROFILE`]: a comparison of counts of two profiles
/// says nothing.
fn check_profile(kiln: &Path) -> Result<(), String> {
    let bytes = std::fs::read(kiln).map_err(|e| format!("cannot read {}: {e}", kiln.display()))?;
    let want = PROFILE.label();
    match profile_of(&bytes) {
        Some(p) if p == want => Ok(()),
        Some(p) => Err(format!(
            "{} was built with the `{p}` profile; the baseline holds counts of the `{want}` \
             profile, and counts of two profiles do not compare",
            kiln.display()
        )),
        None => Err(format!(
            "{} does not say which profile it was built with (no `{PROFILE_MARKER}`); the step \
             needs the `{want}` profile",
            kiln.display()
        )),
    }
}

/// First line of `cmd`'s standard output.
fn first_line(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&o.stdout).lines().next().map(|l| l.trim().to_owned())
}

/// The processor's name, or the identifying fields where the kernel has none.
fn cpu(cpuinfo: &str) -> String {
    let field = |name: &str| {
        cpuinfo.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == name).then(|| v.trim().to_owned())
        })
    };
    field("model name")
        .or_else(|| Some(format!("{} {}", field("CPU implementer")?, field("CPU part")?)))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// What a moved baseline can be told from a moved runner by.
fn setup(valgrind: String) -> Vec<(String, String)> {
    let unknown = || "unknown".to_owned();
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    [
        ("profile", PROFILE.label().to_owned()),
        ("valgrind", valgrind),
        ("glibc", first_line("getconf", &["GNU_LIBC_VERSION"]).unwrap_or_else(unknown)),
        ("rustc", first_line("rustc", &["--version"]).unwrap_or_else(unknown)),
        ("cpu", cpu(&cpuinfo)),
        ("tunables", TUNABLES.to_owned()),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .to_vec()
}

/// The recorded setup beside this run's, a line each.
fn setup_lines(now: &[(String, String)], baseline: &Baseline) -> String {
    now.iter().fold(String::new(), |mut s, (k, v)| {
        let _ = match baseline.setup(k) {
            Some(r) if r != v => writeln!(s, "  {k}: {v}   <- CHANGED, recorded with: {r}"),
            _ => writeln!(s, "  {k}: {v}"),
        };
        s
    })
}

/// callgrind's `Collected : <n>` and the Oven's `peak-arena=<n>`.
fn parse_figures(stderr: &str) -> Option<Figures> {
    let number = |s: &str| {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        s[..end].parse().ok()
    };
    let after = |mark: &str| stderr.lines().find_map(|l| number(l.split_once(mark)?.1));
    Some(Figures { instructions: after("Collected : ")?, peak: after(" peak-arena=")? })
}

/// The `//@ args:` of a bench program.
fn program_args(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|l| l.strip_prefix("//@ args:"))
        .flat_map(str::split_whitespace)
        .map(str::to_owned)
        .collect()
}

/// Runs one program under callgrind. The environment is empty but for
/// `PATH` and the tunables, and the header search is off, so that the
/// host's toolchains do not enter the count.
fn measure(valgrind: &Path, kiln: &Path, root: &Path, program: &str) -> Result<Figures, String> {
    let file = format!("bench/oven/{program}.cpp");
    let source = std::fs::read_to_string(root.join(&file))
        .map_err(|e| format!("cannot read {file}: {e}"))?;
    let mut cmd = Command::new(valgrind);
    cmd.args(["--tool=callgrind", "--callgrind-out-file=/dev/null"])
        .arg(kiln)
        .args(["-std=c++26", "-fsyntax-only", "-nostdinc", "-nostdinc++"])
        .args(["--sysroot=/nonexistent", "-fconstexpr-stats"])
        .args(program_args(&source))
        .arg(&file)
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GLIBC_TUNABLES", TUNABLES);
    let o = process::run(&mut cmd, Duration::from_secs(600))
        .map_err(|e| format!("{program}: cannot run {}: {e}", valgrind.display()))?;
    let err = o.stderr_str();
    if !o.success() {
        return Err(format!("{program}: kiln++ under callgrind: {}\n{err}", o.describe_end()));
    }
    parse_figures(&err)
        .ok_or_else(|| format!("{program}: no instruction count or no Oven peak in:\n{err}"))
}

/// Is `path` (below the workspace root) part of what the compiler is built
/// from? Everything of a crate but its integration tests and benches.
fn is_build_input(path: &str) -> bool {
    match path.strip_prefix("crates/") {
        Some(p) => {
            let dir = p.split('/').nth(1);
            !matches!(dir, Some("tests" | "benches" | "examples"))
        }
        None => {
            path.starts_with("resource/")
                || path.starts_with(".cargo/")
                || matches!(path, "Cargo.toml" | "Cargo.lock" | "rust-toolchain.toml")
        }
    }
}

/// Every file below `dir`, as paths relative to `root`.
fn files_below(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let path = e.path();
        if e.file_type()?.is_dir() {
            files_below(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// The hash of what the measured `kiln++` is built from: the compiler's
/// crates, the profile and rustc.
fn build_key(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    for dir in ["crates", "resource", ".cargo"] {
        let dir = root.join(dir);
        if dir.is_dir() {
            files_below(root, &dir, &mut files)
                .map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        }
    }
    files.extend(["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"].map(str::to_owned));
    files.retain(|f| is_build_input(f));
    files.sort();
    let mut bytes = Vec::new();
    for f in &files {
        let content = std::fs::read(root.join(f)).map_err(|e| format!("cannot read {f}: {e}"))?;
        bytes.extend_from_slice(format!("{f} {}\n", content.len()).as_bytes());
        bytes.extend_from_slice(&content);
    }
    let rustc = first_line("rustc", &["--version"]).unwrap_or_default();
    let flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    bytes.extend_from_slice(format!("{} {rustc} {flags}", PROFILE.label()).as_bytes());
    Ok(crate::release_gate::record::fnv64(&bytes))
}

/// The `kiln++` to measure: the one kept in `<target>/oven-guard` if it was
/// built from the same sources, else a new build, which is then kept there
/// (CI can cache that directory). The build has a target directory of its
/// own and no incremental compilation, which changes the code rustc makes.
fn built_kiln(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let keep = target.join("oven-guard");
    let (kept, key_file) = (keep.join("kiln++"), keep.join("key"));
    let key = build_key(root)?;
    if kept.is_file() && std::fs::read_to_string(&key_file).is_ok_and(|k| k.trim() == key) {
        eprintln!("xtask ci: oven-guard: kiln++ is kept from an earlier build (key {key})");
        return Ok(kept);
    }
    let own = target.join("oven-guard-build");
    eprintln!(
        "xtask ci: oven-guard: building kiln (cargo build --profile {}, key {key})",
        PROFILE.cargo_name()
    );
    let start = Instant::now();
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["build", "--quiet", "-p", "kiln_driver", "--bin", "kiln", "--profile"])
        .arg(PROFILE.cargo_name())
        .arg("--target-dir")
        .arg(&own)
        .env("CARGO_INCREMENTAL", "0")
        .current_dir(root);
    let (status, _) =
        process::run_step(&mut cmd, false).map_err(|e| format!("cannot run cargo build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build -p kiln_driver failed ({status})"));
    }
    eprintln!("xtask ci: oven-guard: kiln built in {:.1}s", start.elapsed().as_secs_f64());
    let io = |e: std::io::Error| format!("cannot keep the build in {}: {e}", keep.display());
    std::fs::create_dir_all(&keep).map_err(io)?;
    // The key goes last: without it the binary is not taken for current.
    let _ = std::fs::remove_file(&key_file);
    std::fs::copy(own.join(PROFILE.dir()).join("kiln"), &kept).map_err(io)?;
    std::fs::write(&key_file, format!("{key}\n")).map_err(io)?;
    Ok(kept)
}

/// The step. `Err` is the text of the failure.
pub fn run(opts: &Options) -> Result<(), String> {
    let root = util::repo_root();
    let arch = std::env::consts::ARCH;
    let path = root.join(format!("bench/baselines/oven-guard-{arch}.txt"));
    run_with(opts, &root, &path, Path::new("valgrind"))
}

fn run_with(opts: &Options, root: &Path, path: &Path, valgrind: &Path) -> Result<(), String> {
    // Before the build: a missing tool must not cost ten minutes.
    let version = first_line(&valgrind.to_string_lossy(), &["--version"]).ok_or_else(|| {
        format!(
            "cannot run `{} --version`: the step needs valgrind and did not run. Nothing was \
             checked (Debian: apt-get install valgrind)",
            valgrind.display()
        )
    })?;
    let baseline = match std::fs::read_to_string(path) {
        Ok(t) => Some(Baseline::parse(&t).map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let kiln = match &opts.kiln {
        Some(k) => k.clone(),
        None => built_kiln(root, &util::target_dir(root)?)?,
    };
    check_profile(&kiln)?;
    let start = Instant::now();
    // Side by side; `process::run` holds one jobserver slot per child.
    let results: Vec<Result<Figures, String>> = std::thread::scope(|s| {
        let runs = PROGRAMS.map(|p| {
            let (kiln, valgrind) = (&kiln, valgrind);
            s.spawn(move || measure(valgrind, kiln, root, p))
        });
        runs.into_iter()
            .map(|r| r.join().unwrap_or_else(|_| Err("a measuring thread panicked".into())))
            .collect()
    });
    let mut measured = Vec::new();
    for (p, r) in PROGRAMS.iter().zip(results) {
        measured.push(((*p).to_owned(), r?));
    }
    eprintln!("xtask ci: oven-guard: measured in {:.1}s", start.elapsed().as_secs_f64());
    let now = Baseline { setup: setup(version), programs: measured, history: Vec::new() };
    report(opts, path, baseline.as_ref(), now)
}

/// Prints the table, then compares, records or (no baseline) passes loudly.
fn report(
    opts: &Options,
    path: &Path,
    baseline: Option<&Baseline>,
    now: Baseline,
) -> Result<(), String> {
    let known = baseline.cloned().unwrap_or_default();
    eprint!("{}", table(&known, &now.programs));
    eprint!("measured with:\n{}", setup_lines(&now.setup, &known));
    if let Some(reason) = &opts.bless {
        let mut new = now;
        new.history = known.history;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let date = crate::release_gate::record::utc(secs);
        new.history.push(format!("{} {}", date.get(..10).unwrap_or(&date), reason.trim()));
        std::fs::write(path, new.render())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        eprintln!("xtask ci: oven-guard: recorded in {}", path.display());
        return Ok(());
    }
    if baseline.is_none() {
        let arch = std::env::consts::ARCH;
        eprintln!(
            "xtask ci: oven-guard: WARNING: NO CEILINGS FOR THIS ARCHITECTURE ({arch}): nothing \
             was compared. The file {} would be:\n{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            now.render()
        );
        return Ok(());
    }
    let failures = compare(&known, &now.programs);
    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} of the figures failed:\n  {}\n\
         If every program moved by about the same amount and a line above says CHANGED, the \
         runner moved and not the compiler: run the step on the parent commit there.\n\
         If the parent commit fails too, or nearly, and no line says CHANGED, earlier changes \
         caused it: do not record, see {DRIFT}",
        failures.len(),
        failures.join("\n  ")
    ))
}

fn table(baseline: &Baseline, measured: &[(String, Figures)]) -> String {
    let mut s = format!(
        "{:18} {:>13} {:>13} {:>8}   {:>10} {:>10} {:>8}\n",
        "program", "instructions", "ceiling", "margin", "peak-bytes", "ceiling", "margin"
    );
    for (p, f) in measured {
        let _ = write!(s, "{p:18}");
        let then = baseline.figures(p);
        for (now, r, w) in
            [(f.instructions, then.map(|t| t.instructions), 13), (f.peak, then.map(|t| t.peak), 10)]
        {
            let (ceiling, margin) = r.map_or(("-".to_owned(), "-".to_owned()), |r| {
                let c = r + r / 100;
                (c.to_string(), format!("{:.2}%", 0.0 - percent(now, c)))
            });
            let _ = write!(s, " {now:>w$} {ceiling:>w$} {margin:>8}  ");
        }
        s.truncate(s.trim_end().len());
        if NOT_A_GUARD.contains(&p.as_str()) {
            s.push_str("   (does not carry the gate)");
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests;
