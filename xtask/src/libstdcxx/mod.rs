//! `cargo xtask libstdcxx` — per-header status of GNU libstdc++ under kiln:
//! every public header the installed libstdc++ ships is compiled alone
//! (`#include <h>`, `-fsyntax-only`) with kiln and with clang++-19 as the
//! reference, and the outcomes, error counts, first errors, wall time and
//! peak RSS go to a Markdown status page. Contract: `spec/libstdcxx.md`.

mod report;
mod run;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::util::process::{self, MemLimit, RssProbe};
use crate::util::{CompilerId, CompilerKind, Profile, build_kiln_with, repo_root, target_dir};
use run::{Config, HeaderResult};

const USAGE: &str = "\
usage: cargo xtask libstdcxx [options]

Compiles every public libstdc++ header alone (`#include <h>`, -fsyntax-only)
with kiln and with clang++-19 as the reference, and reports per-header status.
Informational: the exit status is non-zero only when the tool itself fails.
Contract: spec/libstdcxx.md.

  --std <std>            c++26 (default), c++23, c++20, c++17, c++14 or c++11,
                         or the gnu++ form of one of them
  --headers <dir>        the libstdc++ include directory to enumerate (default:
                         the newest /usr/include/c++/<version>, or with
                         --gcc-toolchain the newest <dir>/include/c++/<version>,
                         or with --sysroot alone <dir>/usr/include/c++/<version>)
  --gcc-toolchain <dir>  pass --gcc-toolchain=<dir> to both compilers (a GCC
                         installation prefix, e.g. $KILN_GCC16_ROOT/usr/local)
  --sysroot <dir>        pass --sysroot=<dir> to both compilers (an absolute
                         path; with --gcc-toolchain for a GCC under a sysroot)
  -fPIC                  pass -fPIC to both compilers
  --experimental         also compile the experimental/ headers
  --profile <p>          the cargo profile to build kiln++ with: debug, harness
                         (default) or release (spec/libcxx.md \"Build profiles\")
  --compiler <path>      kiln++ binary (default: cargo build --profile <p> -p kiln_driver)
  --clang <path>         the reference compiler (default clang++-19)
  --no-clang             skip the reference compiler
  --filter <glob>        only headers whose name matches <glob> (`*`, `?`)
  --list                 list the selected headers and exit
  -j, --jobs <n>         headers in parallel (default 2; an upper bound under a
                         MAKEFLAGS jobserver, see spec/harness.md)
  --timeout <secs>       per-compile timeout (default 120; --profile debug: 300)
  --mem-limit <MiB>      address-space cap per compile (default 8192; 0: none)
  --report <file.md>     write this standard's generated region of the page
  -v, --verbose          print every header's result
";

/// The standards `--std` accepts.
pub const STDS: &[&str] = &[
    "c++26", "c++23", "c++20", "c++17", "c++14", "c++11", "gnu++26", "gnu++23", "gnu++20",
    "gnu++17", "gnu++14", "gnu++11",
];

/// Where Debian installs libstdc++'s headers, one directory per GCC version.
pub const SYSTEM_CXX_INCLUDE: &str = "/usr/include/c++";

/// Subdirectories of the include directory that hold no public header
/// (implementation detail, extensions, TS and parallel-mode headers). The
/// enumeration only takes files directly under the directory, so these are
/// never walked; the list documents the skip and is checked by a test.
/// `--experimental` adds the files directly under [`EXPERIMENTAL_DIR`].
pub const SKIPPED_DIRS: &[&str] = &[
    "backward",
    "bits",
    "debug",
    "decimal",
    "experimental",
    "ext",
    "parallel",
    "pstl",
    "tr1",
    "tr2",
];

/// The subdirectory of the library TS headers, which `--experimental` adds.
pub const EXPERIMENTAL_DIR: &str = "experimental";

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent command-line switches
pub struct Options {
    pub std: String,
    pub headers: Option<PathBuf>,
    /// `--gcc-toolchain`: passed to both compilers as `--gcc-toolchain=`.
    pub gcc_toolchain: Option<PathBuf>,
    /// `--sysroot`: passed to both compilers as `--sysroot=`.
    pub sysroot: Option<PathBuf>,
    /// `-fPIC`: passed to both compilers.
    pub pic: bool,
    /// `--experimental`: compile the `experimental/` headers too.
    pub experimental: bool,
    pub compiler: Option<PathBuf>,
    pub profile: Profile,
    pub clang: PathBuf,
    pub no_clang: bool,
    pub filter: Option<String>,
    pub list: bool,
    pub jobs: usize,
    /// `--timeout`; `None` is [`Profile::compile_timeout`].
    pub timeout: Option<Duration>,
    pub mem_limit_mib: u64,
    pub report: Option<PathBuf>,
    pub verbose: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            std: "c++26".to_owned(),
            headers: None,
            gcc_toolchain: None,
            sysroot: None,
            pic: false,
            experimental: false,
            compiler: None,
            profile: Profile::Harness,
            clang: PathBuf::from("clang++-19"),
            no_clang: false,
            filter: None,
            list: false,
            jobs: 2,
            timeout: None,
            mem_limit_mib: process::DEFAULT_MEM_LIMIT_MIB,
            report: None,
            verbose: false,
        }
    }
}

impl Options {
    /// The per-compile limit: `--timeout`, else the profile's.
    pub fn timeout(&self) -> Duration {
        self.timeout.unwrap_or_else(|| self.profile.compile_timeout())
    }

    /// The directory of `<version>` include directories that the default
    /// `--headers` is taken from.
    pub fn include_base(&self) -> PathBuf {
        match (&self.gcc_toolchain, &self.sysroot) {
            (Some(toolchain), _) => toolchain.join("include/c++"),
            (None, Some(sysroot)) => sysroot.join("usr/include/c++"),
            (None, None) => PathBuf::from(SYSTEM_CXX_INCLUDE),
        }
    }
}

/// `Ok(None)` means `--help`.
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
            "--std" => {
                let s = value("--std")?;
                if !STDS.contains(&s.as_str()) {
                    return Err(format!("unknown --std `{s}` (known: {})", STDS.join(", ")));
                }
                o.std = s;
            }
            "--headers" => o.headers = Some(PathBuf::from(value("--headers")?)),
            "--gcc-toolchain" => o.gcc_toolchain = Some(PathBuf::from(value("--gcc-toolchain")?)),
            "--sysroot" => {
                let dir = PathBuf::from(value("--sysroot")?);
                // The compiles run in a scratch directory.
                if !dir.is_absolute() {
                    return Err(format!("--sysroot `{}` is not an absolute path", dir.display()));
                }
                o.sysroot = Some(dir);
            }
            "--compiler" => o.compiler = Some(PathBuf::from(value("--compiler")?)),
            "--profile" => o.profile = Profile::parse(&value("--profile")?)?,
            "--clang" => o.clang = PathBuf::from(value("--clang")?),
            "--filter" => o.filter = Some(value("--filter")?),
            "--report" => o.report = Some(PathBuf::from(value("--report")?)),
            "-j" | "--jobs" => {
                let v = value("--jobs")?;
                o.jobs =
                    v.parse().ok().filter(|&n| n > 0).ok_or_else(|| format!("bad --jobs `{v}`"))?;
            }
            "--timeout" => {
                let v = value("--timeout")?;
                let secs: f64 = v
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| format!("bad --timeout `{v}`"))?;
                o.timeout = Some(Duration::from_secs_f64(secs));
            }
            "--mem-limit" => {
                let v = value("--mem-limit")?;
                o.mem_limit_mib =
                    v.parse().map_err(|_| format!("bad --mem-limit `{v}` (MiB; 0 disables)"))?;
            }
            "--no-clang" | "--list" | "--experimental" | "-v" | "--verbose" if inline.is_some() => {
                return Err(format!("`{flag}` takes no value"));
            }
            "-fPIC" => o.pic = true,
            "--experimental" => o.experimental = true,
            "--no-clang" => o.no_clang = true,
            "--list" => o.list = true,
            "-v" | "--verbose" => o.verbose = true,
            f => return Err(format!("unknown argument `{f}`")),
        }
    }
    Ok(Some(o))
}

pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("xtask libstdcxx: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match execute(&opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask libstdcxx: {e}");
            ExitCode::from(2)
        }
    }
}

/// The newest `<base>/<version>` directory (version: digits and dots,
/// compared numerically), the layout Debian's `libstdc++-N-dev` installs.
pub fn default_headers_dir(base: &Path) -> Option<PathBuf> {
    let key = |name: &str| -> Option<Vec<u64>> {
        name.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u64>>>()
    };
    std::fs::read_dir(base)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            key(&name).map(|k| (k, e.path()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
}

/// The public headers of a libstdc++ include directory: the regular files
/// (or links to them) directly under `dir` whose name has no extension,
/// sorted. Subdirectories ([`SKIPPED_DIRS`]) and `.h`/`.tcc` files are not
/// public C++ headers; the `<cxxx>` C compatibility headers have no
/// extension and are included.
pub fn public_headers(dir: &Path) -> Result<Vec<String>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let mut v: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| !n.contains('.') && !n.starts_with('.'))
        .collect();
    v.sort();
    Ok(v)
}

/// The library TS headers of a libstdc++ include directory, named as they are
/// included (`experimental/any`): the public headers ([`public_headers`]) of
/// its `experimental/` directory.
pub fn experimental_headers(dir: &Path) -> Result<Vec<String>, String> {
    let names = public_headers(&dir.join(EXPERIMENTAL_DIR))?;
    Ok(names.into_iter().map(|n| format!("{EXPERIMENTAL_DIR}/{n}")).collect())
}

/// Shell-style glob over a whole name: `*` matches any run, `?` one
/// character, everything else itself.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    // Iterative matcher with single-star backtracking.
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// The headers a run compiles: the public ones, with `--experimental` its
/// headers after them, those that match `--filter`.
fn selected_headers(opts: &Options, dir: &Path) -> Result<Vec<String>, String> {
    let mut headers = public_headers(dir)?;
    if opts.experimental {
        headers.extend(experimental_headers(dir)?);
    }
    if let Some(f) = &opts.filter {
        headers.retain(|h| glob_match(f, h));
    }
    if headers.is_empty() {
        return Err(format!("no headers selected in {}", dir.display()));
    }
    Ok(headers)
}

/// The two compilers of a run, as [`execute`] found them.
struct Tools {
    kiln: PathBuf,
    kiln_kind: CompilerKind,
    clang: Option<PathBuf>,
    reference_kind: CompilerKind,
}

/// What every header of the run is compiled with: `opts`, the compilers and
/// the directories.
fn config(opts: &Options, tools: Tools, root: &Path, headers_dir: &Path, scratch: &Path) -> Config {
    Config {
        kiln: tools.kiln,
        kiln_kind: tools.kiln_kind,
        clang: tools.clang,
        reference_kind: tools.reference_kind,
        resource_dir: root.join("resource"),
        headers_dir: headers_dir.to_owned(),
        gcc_toolchain: opts.gcc_toolchain.clone(),
        sysroot: opts.sysroot.clone(),
        pic: opts.pic,
        std: opts.std.clone(),
        timeout: opts.timeout(),
        mem: MemLimit::from_mib(opts.mem_limit_mib),
        probe: RssProbe::detect(scratch),
        scratch: scratch.to_owned(),
    }
}

fn execute(opts: &Options) -> Result<(), String> {
    let start = Instant::now();
    let root = repo_root();
    let base = opts.include_base();
    let headers_dir = match &opts.headers {
        Some(d) => d.clone(),
        None => default_headers_dir(&base).ok_or_else(|| {
            format!("no libstdc++ headers under {}; pass --headers <dir>", base.display())
        })?,
    };
    let headers = selected_headers(opts, &headers_dir)?;
    if opts.list {
        for h in &headers {
            println!("<{h}>");
        }
        println!(
            "{} headers in {} ({})",
            headers.len(),
            headers_dir.display(),
            selection_note(opts.experimental)
        );
        return Ok(());
    }

    let target = target_dir(&root)?;
    let kiln = match &opts.compiler {
        Some(c) => c.clone(),
        None => build_kiln_with(&root, &target, "libstdcxx", opts.profile)?,
    };
    let kiln_id = crate::util::identify(&kiln).ok();
    let (clang, clang_id) = if opts.no_clang {
        (None, None)
    } else {
        match crate::util::identify(&opts.clang) {
            Ok(id) => (Some(opts.clang.clone()), Some(id)),
            Err(e) => {
                eprintln!(
                    "xtask libstdcxx: warning: {} not runnable ({e}); no reference column",
                    opts.clang.display()
                );
                (None, None)
            }
        }
    };
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let scratch =
        target.join("xtask-libstdcxx").join(format!("run-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
    let tools = Tools {
        kiln_kind: kiln_id.as_ref().map_or(CompilerKind::Other, |id| id.kind),
        kiln: kiln.clone(),
        reference_kind: clang_id.as_ref().map_or(CompilerKind::Other, |id| id.kind),
        clang,
    };
    let cfg = config(opts, tools, &root, &headers_dir, &scratch);
    println!(
        "xtask libstdcxx: {} headers from {} with {}{} at -std={} (-j {}{})",
        headers.len(),
        headers_dir.display(),
        kiln.display(),
        cfg.clang.as_ref().map_or_else(String::new, |c| format!(" and {}", c.display())),
        opts.std,
        opts.jobs,
        crate::jobs::global().describe().map_or_else(String::new, |d| format!(", jobserver {d}")),
    );
    let results = run_all(&cfg, &headers, opts.jobs, opts.verbose);
    let wall = start.elapsed();
    let info = run_info(opts, &cfg, &root, wall, kiln_id, clang_id);
    let _ = std::fs::remove_dir_all(&scratch);

    let summary = report::Summary::of(&results);
    println!("\n{}", summary.line(&opts.std, &cfg.reference_label()));
    let clusters = report::clusters_of(&results);
    println!("\nTop first-error clusters:");
    for (k, c) in clusters.ranked().into_iter().take(10) {
        println!("  {:>3} first / {:>3} any  {k}", c.first, c.any);
    }
    if let Some(path) = &opts.report {
        let region = report::render(&info, &results, 30);
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        std::fs::write(path, report::splice(&existing, &opts.std, &region))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!("xtask libstdcxx: wrote {}", path.display());
    }
    // A compiler that could not be started at all is a tool error.
    if let Some(r) = results.iter().find(|r| r.tool_error().is_some()) {
        return Err(format!("<{}>: {}", r.header, r.tool_error().unwrap_or_default()));
    }
    Ok(())
}

fn run_all(cfg: &Config, headers: &[String], jobs: usize, verbose: bool) -> Vec<HeaderResult> {
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let slots: Mutex<Vec<Option<HeaderResult>>> = Mutex::new(vec![None; headers.len()]);
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(h) = headers.get(i) else { break };
                    let r = run::run_header(cfg, h, i);
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if verbose || !r.kiln.status.is_ok() {
                        println!(
                            "[{finished}/{}] {}",
                            headers.len(),
                            r.console_line(&cfg.reference_label())
                        );
                    }
                    slots.lock().expect("no worker panics while holding the lock")[i] = Some(r);
                }
            });
        }
    });
    slots
        .into_inner()
        .expect("workers have finished")
        .into_iter()
        .map(|r| r.expect("every header produced a result"))
        .collect()
}

/// What the enumeration takes and leaves out, for `--list` and the page.
pub fn selection_note(experimental: bool) -> String {
    let dirs: Vec<String> = SKIPPED_DIRS
        .iter()
        .filter(|&&d| !(experimental && d == EXPERIMENTAL_DIR))
        .map(|d| format!("`{d}/`"))
        .collect();
    let (also, which) = if experimental {
        (" and in `experimental/`", "other subdirectories")
    } else {
        ("", "subdirectories")
    };
    format!(
        "extension-less files directly in the include directory{also}; not compiled: {which} ({}) and `.h`/`.tcc` files",
        dirs.join(", ")
    )
}

/// The command that repeats the run, for the page: every option that changes
/// a result, a directory as `<dir>`. `clang` is the reference compiler that
/// ran ([`Config::clang`]).
fn command_line(opts: &Options, clang: Option<&Path>) -> String {
    let mut command = format!("cargo xtask libstdcxx --std {} -j {}", opts.std, opts.jobs);
    if let Some(f) = &opts.filter {
        let _ = write!(command, " --filter '{f}'");
    }
    if opts.headers.is_some() {
        command.push_str(" --headers <dir>");
    }
    if opts.gcc_toolchain.is_some() {
        command.push_str(" --gcc-toolchain <dir>");
    }
    if opts.sysroot.is_some() {
        command.push_str(" --sysroot <dir>");
    }
    if opts.pic {
        command.push_str(" -fPIC");
    }
    if opts.experimental {
        command.push_str(" --experimental");
    }
    match clang {
        None => command.push_str(" --no-clang"),
        Some(c) if c != Path::new("clang++-19") => {
            let _ = write!(command, " --clang {}", run::reference_label(Some(c)));
        }
        Some(_) => {}
    }
    match &opts.compiler {
        Some(_) => command.push_str(" --compiler <kiln++>"),
        None => {
            let _ = write!(command, " --profile {}", opts.profile.label());
        }
    }
    command
}

fn run_info(
    opts: &Options,
    cfg: &Config,
    root: &Path,
    wall: Duration,
    kiln_id: Option<CompilerId>,
    clang_id: Option<CompilerId>,
) -> report::RunInfo {
    let commit = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(
            || "unknown".to_owned(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        );
    report::RunInfo {
        std: opts.std.clone(),
        kiln_version: kiln_id.map_or_else(|| "unknown".to_owned(), |id| id.version),
        kiln_commit: commit,
        clang_version: clang_id.map_or_else(|| "not run".to_owned(), |id| id.version),
        reference: cfg.reference_label(),
        libstdcxx: run::libstdcxx_version(cfg),
        headers_dir: cfg.shown_headers_dir(),
        selection: selection_note(opts.experimental),
        command: command_line(opts, cfg.clang.as_deref()),
        flags: cfg.shown_flags().join(" "),
        limits: format!(
            "{} per compile (kiln: plus its stack reservation); timeout {} s; -j {}",
            cfg.mem.map_or_else(
                || "no memory cap".to_owned(),
                |m| format!("{} MiB address space", m.mib)
            ),
            cfg.timeout.as_secs_f64(),
            opts.jobs
        ),
        rss_source: cfg.probe.source_id().to_owned(),
        wall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Options>, String> {
        parse_args(args.iter().map(|s| (*s).to_owned()))
    }

    fn fixture() -> PathBuf {
        repo_root().join("xtask").join("fixtures").join("libstdcxx")
    }

    #[test]
    fn options() {
        let o =
            parse(&["--std=c++20", "-j", "3", "--filter", "c*", "--report", "p.md", "--no-clang"])
                .unwrap()
                .unwrap();
        assert_eq!(o.std, "c++20");
        assert_eq!(o.jobs, 3);
        assert_eq!(o.filter.as_deref(), Some("c*"));
        assert_eq!(o.report, Some(PathBuf::from("p.md")));
        assert!(o.no_clang);
        assert_eq!(parse(&["--help"]), Ok(None));
        let g = parse(&["--gcc-toolchain=/g/usr/local"]).unwrap().unwrap();
        assert_eq!(g.gcc_toolchain, Some(PathBuf::from("/g/usr/local")));
        assert!(parse(&["--std", "c++98"]).is_err());
        assert_eq!(parse(&["--std", "gnu++23"]).unwrap().unwrap().std, "gnu++23");
        assert!(parse(&["--std", "gnu++98"]).is_err());
        let t = parse(&["--sysroot", "/s", "-fPIC", "--experimental"]).unwrap().unwrap();
        assert_eq!((t.sysroot, t.pic, t.experimental), (Some(PathBuf::from("/s")), true, true));
        assert!(parse(&["--sysroot"]).is_err());
        assert!(parse(&["--sysroot=s"]).is_err());
        assert!(parse(&["--experimental=1"]).is_err());
        assert!(parse(&["-fPIE"]).is_err());
        assert!(parse(&["-j", "0"]).is_err());
        assert!(parse(&["--list=1"]).is_err());
        assert!(parse(&["vector"]).is_err());
        let d = Options::default();
        assert_eq!((d.std.as_str(), d.jobs, d.mem_limit_mib), ("c++26", 2, 8192));
        assert_eq!((&d.sysroot, d.pic, d.experimental), (&None, false, false));
        assert_eq!(d.timeout(), Duration::from_secs(120));
        // spec/libcxx.md "Build profiles": the profile sets the default limit.
        let dbg = parse(&["--profile", "debug"]).unwrap().unwrap();
        assert_eq!((dbg.profile, dbg.timeout()), (Profile::Debug, Duration::from_secs(300)));
        let t = parse(&["--profile", "debug", "--timeout", "9"]).unwrap().unwrap();
        assert_eq!(t.timeout(), Duration::from_secs(9));
        assert!(parse(&["--profile", "fast"]).is_err());
    }

    #[test]
    fn enumeration() {
        let dir = fixture().join("include").join("c++").join("14");
        let h = public_headers(&dir).unwrap();
        // Extension-less files only: `.h`, `.tcc` and every subdirectory
        // (bits/, ext/, backward/, ...) are left out; `<cxxx>` C headers stay.
        assert_eq!(h, ["algorithm", "cstdio", "cstdlib", "vector"]);
        for d in ["bits", "ext", "backward", "experimental", "tr1"] {
            assert!(dir.join(d).is_dir(), "fixture has {d}/");
            assert!(SKIPPED_DIRS.contains(&d));
        }
        assert!(public_headers(&dir.join("missing")).is_err());
        // The newest numeric version directory; `v1` (libc++) is ignored.
        let base = fixture().join("include").join("c++");
        assert_eq!(default_headers_dir(&base), Some(base.join("14")));
        assert_eq!(default_headers_dir(&base.join("missing")), None);
    }

    /// `--experimental` takes the extension-less files directly in
    /// `experimental/`, not its `bits/` and not a `.h` file.
    #[test]
    fn experimental_enumeration() {
        let base = fixture().join("include").join("c++");
        let h = experimental_headers(&base.join("14")).unwrap();
        assert_eq!(h, ["experimental/any", "experimental/simd"]);
        assert!(glob_match("experimental/*", &h[0]));
        let select = |args: &[&str]| {
            selected_headers(&parse(args).unwrap().unwrap(), &base.join("14")).unwrap()
        };
        assert_eq!(select(&[]), public_headers(&base.join("14")).unwrap());
        let all = select(&["--experimental"]);
        assert_eq!(all[all.len() - 3..], ["vector", "experimental/any", "experimental/simd"]);
        assert_eq!(select(&["--experimental", "--filter=experimental/*"]), h);
        // A library without the directory is an error, not an empty run.
        assert!(experimental_headers(&base.join("9")).is_err());
        assert_eq!(
            selection_note(false),
            "extension-less files directly in the include directory; not compiled: subdirectories \
             (`backward/`, `bits/`, `debug/`, `decimal/`, `experimental/`, `ext/`, `parallel/`, \
             `pstl/`, `tr1/`, `tr2/`) and `.h`/`.tcc` files"
        );
        assert_eq!(
            selection_note(true),
            "extension-less files directly in the include directory and in `experimental/`; not \
             compiled: other subdirectories (`backward/`, `bits/`, `debug/`, `decimal/`, `ext/`, \
             `parallel/`, `pstl/`, `tr1/`, `tr2/`) and `.h`/`.tcc` files"
        );
    }

    #[test]
    fn default_include_base() {
        let base = |args: &[&str]| parse(args).unwrap().unwrap().include_base();
        assert_eq!(base(&[]), PathBuf::from("/usr/include/c++"));
        assert_eq!(base(&["--sysroot", "/s"]), PathBuf::from("/s/usr/include/c++"));
        // A GCC toolchain under a sysroot: the toolchain's own library.
        for args in
            [&["--gcc-toolchain=/s/g/usr"][..], &["--sysroot=/s", "--gcc-toolchain=/s/g/usr"]]
        {
            assert_eq!(base(args), PathBuf::from("/s/g/usr/include/c++"));
        }
    }

    /// The [`Config`] of the command line `args`, with stand-in compilers.
    fn config_of(args: &[&str]) -> Config {
        let tools = Tools {
            kiln: PathBuf::from("/k/kiln++"),
            kiln_kind: CompilerKind::Kiln,
            clang: Some(PathBuf::from("clang++-19")),
            reference_kind: CompilerKind::Clang,
        };
        let opts = parse(args).unwrap().unwrap();
        config(&opts, tools, Path::new("/r"), Path::new("/h/13"), Path::new("/scratch"))
    }

    /// Every option that changes a compile reaches the [`Config`] of the run.
    #[test]
    fn options_reach_the_config() {
        let c = config_of(&[
            "--std=gnu++23",
            "--gcc-toolchain=/s/g/usr",
            "--sysroot=/s",
            "-fPIC",
            "--timeout=9",
            "--mem-limit=100",
        ]);
        assert_eq!(c.std, "gnu++23");
        assert_eq!(c.gcc_toolchain, Some(PathBuf::from("/s/g/usr")));
        assert_eq!(c.sysroot, Some(PathBuf::from("/s")));
        assert!(c.pic);
        assert_eq!(c.timeout, Duration::from_secs(9));
        assert_eq!(c.mem.map(|m| m.mib), Some(100));
        assert_eq!((c.kiln, c.clang), ("/k/kiln++".into(), Some("clang++-19".into())));
        assert_eq!((c.kiln_kind, c.reference_kind), (CompilerKind::Kiln, CompilerKind::Clang));
        assert_eq!(c.resource_dir, PathBuf::from("/r/resource"));
        assert_eq!((c.headers_dir, c.scratch), ("/h/13".into(), "/scratch".into()));
        let c = config_of(&[]);
        assert_eq!((c.std.as_str(), c.pic), ("c++26", false));
        assert_eq!((c.gcc_toolchain, c.sysroot), (None, None));
    }

    /// The page's command names every option that changes a result, and no
    /// directory of the host.
    #[test]
    fn command_of_the_page() {
        let line = |args: &[&str], clang: Option<&str>| {
            command_line(&parse(args).unwrap().unwrap(), clang.map(Path::new))
        };
        let plain = "cargo xtask libstdcxx --std c++26 -j 2";
        let harness = "--profile harness";
        assert_eq!(line(&[], Some("clang++-19")), format!("{plain} {harness}"));
        assert_eq!(line(&[], None), format!("{plain} --no-clang {harness}"));
        for clang in ["clang++-22", "/opt/llvm/bin/clang++-22"] {
            assert_eq!(line(&[], Some(clang)), format!("{plain} --clang clang++-22 {harness}"));
        }
        for (args, shown) in [
            (&["--filter=c*"][..], "--filter 'c*'"),
            (&["--headers=/h/13"], "--headers <dir>"),
            (&["--gcc-toolchain=/s/g/usr"], "--gcc-toolchain <dir>"),
            (&["--sysroot=/s"], "--sysroot <dir>"),
            (&["-fPIC"], "-fPIC"),
            (&["--experimental"], "--experimental"),
        ] {
            assert_eq!(line(args, Some("clang++-19")), format!("{plain} {shown} {harness}"));
        }
        assert_eq!(
            line(
                &[
                    "--std=gnu++23",
                    "--sysroot=/s",
                    "--gcc-toolchain=/s/g/usr",
                    "-fPIC",
                    "--experimental",
                    "--compiler=/k/kiln++"
                ],
                Some("clang++-19")
            ),
            "cargo xtask libstdcxx --std gnu++23 -j 2 --gcc-toolchain <dir> --sysroot <dir> -fPIC \
             --experimental --compiler <kiln++>"
        );
    }

    /// No row of the page has a directory of the host.
    #[test]
    fn page_names_no_directory_of_the_host() {
        let args = &["--gcc-toolchain=/s/g/usr", "--sysroot=/s", "-fPIC", "--compiler=/k/kiln++"];
        let opts = parse(args).unwrap().unwrap();
        // No compiler runs: the library's version is unknown.
        let tools = Tools {
            kiln: PathBuf::from("/k/kiln++"),
            kiln_kind: CompilerKind::Kiln,
            clang: None,
            reference_kind: CompilerKind::Other,
        };
        let scratch =
            std::env::temp_dir().join(format!("kiln-libstdcxx-page-{}", std::process::id()));
        let headers = Path::new("/s/g/usr/include/c++/13");
        let cfg = config(&opts, tools, &repo_root(), headers, &scratch);
        let info = run_info(&opts, &cfg, &repo_root(), Duration::ZERO, None, None);
        let _ = std::fs::remove_dir_all(&scratch);
        assert_eq!(info.libstdcxx, "unknown");
        assert_eq!(info.headers_dir, "<dir>/include/c++/13");
        assert_eq!(
            info.flags,
            "-std=c++26 -stdlib=libstdc++ -fsyntax-only -ferror-limit=0 --gcc-toolchain=<dir> \
             --sysroot=<dir> -fPIC"
        );
        assert_eq!(
            info.command,
            "cargo xtask libstdcxx --std c++26 -j 2 --gcc-toolchain <dir> --sysroot <dir> -fPIC \
             --no-clang --compiler <kiln++>"
        );
    }

    #[test]
    fn globs() {
        assert!(glob_match("*", "vector"));
        assert!(glob_match("c*", "cstdio"));
        assert!(!glob_match("c*", "vector"));
        assert!(glob_match("c?t*", "cstdlib") && !glob_match("c?t*", "cmath"));
        assert!(glob_match("*map", "unordered_map") && !glob_match("*map", "mapx"));
        assert!(glob_match("vector", "vector") && !glob_match("vector", "vectors"));
        assert!(glob_match("*r*r*", "forward_list") && !glob_match("*z*", "forward_list"));
    }
}
