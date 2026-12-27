//! Which GCC installation a command uses, and why (spec/driver.md
//! "GCC installation", WP-5681). A command whose program is a GCC driver
//! uses the installation that driver belongs to. The driver's file is
//! read for this and never run.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::args::{Args, is_compiler_launcher, program_basename};
use crate::compiler_identity::{CommandProgram, GccDriver, UnknownReason};
use crate::toolchain::{
    GccInstall, StdLib, Target, Toolchain, gcc_libstdcxx_dirs, gcc_version_key, scan_gcc,
};

/// The step that supplied the GCC installation. The steps are tried in
/// this order, except that `--sysroot` (a [`Self::Flag`]) comes after
/// [`Self::Program`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GccOrigin {
    /// `--gcc-install-dir`, `--gcc-toolchain`, or the search below
    /// `<sysroot>/usr` of an explicit `--sysroot`.
    Flag,
    /// The installation of the command's own program, a GCC driver.
    Program,
    /// The `KILN_DEFAULT_GCC` that kiln was built with.
    BuildDefault,
    /// The search below `/usr`.
    #[default]
    Search,
}

/// Why the installation of a program with a GCC driver's name was not
/// used.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProgramGccUnused {
    /// The name leads to no executable file, such as a bare `g++` that is
    /// not on the command's `PATH`.
    NotResolved(UnknownReason),
    /// The name leads to a compiler launcher (`g++ -> ccache`), which does
    /// not say which compiler it starts.
    Launcher,
    /// The file is not a GCC driver by its contents: a script, a Clang, or
    /// any other program.
    NotGcc,
    /// The driver's target is not one that kiln searches for the command's
    /// target, or a triple in one of its names is not.
    TripleMismatch {
        /// That target. `None` when the driver's file holds no Linux
        /// triple.
        triple: Option<String>,
    },
    /// The driver's C++ headers are not proven to be the installation's
    /// own or in the command's sysroot, by the line that the driver was
    /// configured with.
    HeadersElsewhere {
        /// The other directory that they are in. `None` when the line and
        /// the sysroot do not tell.
        dir: Option<PathBuf>,
    },
    /// There is no GCC installation below the driver's prefix.
    NoInstallation {
        /// The parent of the directory that holds the driver.
        prefix: PathBuf,
    },
    /// The driver's own version is not installed below its prefix.
    VersionMissing {
        /// The parent of the directory that holds the driver.
        prefix: PathBuf,
        /// The driver's version, as its file or its name states it.
        version: String,
    },
}

impl fmt::Display for ProgramGccUnused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotResolved(_) => f.write_str("no such executable file"),
            Self::Launcher => f.write_str("it is a compiler launcher"),
            Self::NotGcc => f.write_str("its file is not a GCC driver"),
            Self::TripleMismatch { triple: Some(triple) } => {
                write!(f, "its target '{triple}' is not one kiln searches for")
            }
            Self::TripleMismatch { triple: None } => {
                f.write_str("its target is not one kiln searches for")
            }
            Self::HeadersElsewhere { dir: Some(dir) } => {
                write!(f, "it is configured to have its C++ headers in '{}'", dir.display())
            }
            Self::HeadersElsewhere { dir: None } => {
                f.write_str("kiln cannot tell where its C++ headers are")
            }
            Self::NoInstallation { prefix } => {
                write!(f, "no GCC installation below '{}'", prefix.display())
            }
            Self::VersionMissing { prefix, version } => {
                write!(f, "GCC {version} is not installed below '{}'", prefix.display())
            }
        }
    }
}

/// The GCC installation of one command.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GccSelection {
    /// The installation, the one of `-v`'s `Selected GCC installation:`
    /// line. `None` when `origin` found none.
    pub gcc: Option<GccInstall>,
    /// The directory of `gcc`'s C++ headers (libstdc++), as the search list
    /// spells it. `None` when `gcc` has none. `-stdlib=libc++`,
    /// `-nostdinc++` and the like do not change it. It is below `--sysroot`
    /// for a GCC configured to have its headers in its sysroot.
    pub libstdcxx_dir: Option<PathBuf>,
    /// The directory of `gcc`'s libgcc and `crtbegin.o`.
    pub libgcc_dir: Option<PathBuf>,
    /// The step that supplied `gcc`, or the last one tried.
    pub origin: GccOrigin,
    /// Why the program's own installation was not used. `None` when it
    /// was, when `--gcc-install-dir` or `--gcc-toolchain` decided before
    /// the program was asked, and when the program has no GCC driver's
    /// name.
    pub program_unused: Option<ProgramGccUnused>,
    /// The compiler launcher that was skipped, as written
    /// ([`Args::launcher`]).
    pub launcher: Option<String>,
    /// The options of the command that kiln read and ignored because its
    /// program is a GCC driver ([`Args::gcc_ignored_options`]).
    pub ignored_options: Vec<String>,
}

impl GccSelection {
    /// The selection that made `tc`, the toolchain of `args`.
    pub(crate) fn of(args: &Args, tc: &Toolchain) -> Self {
        Self {
            gcc: tc.gcc.clone(),
            libstdcxx_dir: tc.cxx_stdlib_dirs(StdLib::LibStdCxx).into_iter().next(),
            libgcc_dir: tc.gcc.as_ref().map(|gcc| PathBuf::from(&gcc.path)),
            origin: tc.gcc_origin,
            program_unused: tc.gcc_program_unused.clone(),
            launcher: args.launcher.clone(),
            ignored_options: args.gcc_ignored_options.clone(),
        }
    }
}

/// The GCC installation of the parsed command line `args`, without
/// compiling: the one its jobs use, as [`crate::search_list`] gives their
/// search list. Computed from the disk on every call.
pub fn gcc_selection(args: &Args) -> GccSelection {
    GccSelection::of(args, &crate::quiet_toolchain_of(args))
}

/// A program name of a GCC driver:
/// `[<triple>-](g++|gcc|c++|cc)[-<version>]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GccName<'a> {
    triple: Option<&'a str>,
    version: Option<&'a str>,
}

impl<'a> GccName<'a> {
    fn parse(name: &'a str) -> Option<Self> {
        let is_version =
            |v: &str| v.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let (base, version) = match name.rsplit_once('-') {
            Some((base, v)) if is_version(v) => (base, Some(v)),
            _ => (name, None),
        };
        let (triple, tool) = match base.rsplit_once('-') {
            Some((triple, tool)) => (Some(triple), tool),
            None => (None, base),
        };
        // `clang-g++` and `<triple>-clang-g++` are Clang's names, and a
        // single word before the tool (`afl-gcc`) is no triple.
        let triple_ok = triple.is_none_or(|t| {
            t.rsplit_once('-').is_some_and(|(cpu, last)| !cpu.is_empty() && last != "clang")
        });
        (matches!(tool, "g++" | "gcc" | "c++" | "cc") && triple_ok)
            .then_some(Self { triple, version })
    }
}

/// Whether `v`, a version directory's name, is the version `full` or a
/// leading part of it (`14` of `14.2.0`).
fn is_version_part(v: &str, full: &str) -> bool {
    full.strip_prefix(v).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// Whether `text`, a string of a driver's file, is a Linux target triple.
/// The file also holds words such as `core-avx2`, the loader's name
/// `ld-linux-x86-64.so.2`, and the triple run together with other text.
fn is_linux_triple(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        && text.split('-').skip(1).any(|part| part == "linux")
}

/// The installation that a command's program belongs to.
pub(crate) struct ProgramGcc {
    pub(crate) gcc: GccInstall,
    /// The version directories seen below the program's prefix.
    pub(crate) seen: Vec<String>,
    /// Its C++ directories below the command's sysroot, for a GCC that has
    /// them there ([`header_dirs`]).
    pub(crate) sysroot_headers: Option<Vec<PathBuf>>,
}

/// It is not proven where the C++ headers are.
const HEADERS_UNKNOWN: ProgramGccUnused = ProgramGccUnused::HeadersElsewhere { dir: None };

/// The options of the line a GCC was configured with that say where its
/// C++ headers are, as `configure` reads them: the last of a repeated
/// option counts.
struct HeaderOptions {
    /// `--prefix`.
    prefix: String,
    /// `--with-sysroot`. Without a value it is `yes`, and
    /// `--without-sysroot` is `no`: both are no directory.
    sysroot: Option<String>,
    /// `--with-gxx-include-dir`.
    dir: Option<String>,
    /// `--enable-version-specific-runtime-libs`.
    version_specific: bool,
    /// `--enable-multiarch`.
    multiarch: bool,
}

impl HeaderOptions {
    /// `None` for a line with a spelling of these options that is not
    /// understood here.
    fn parse(configured: &str) -> Option<Self> {
        // A build tree that was configured again stores both lines
        // (`gcc/configure.ac`), and the last one is in effect.
        let line = configured.rsplit(" : (reconfigured) ").next()?;
        let mut options = Self {
            prefix: "/usr/local".to_owned(),
            sysroot: None,
            dir: None,
            version_specific: false,
            multiarch: false,
        };
        let mut words = crate::rsp::tokenize_gnu(line).into_iter().skip(1);
        while let Some(word) = words.next() {
            let (name, value) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (&*word, None),
            };
            let option = name.strip_prefix("--").or_else(|| name.strip_prefix('-'));
            let key = option.unwrap_or(name).replace(['_', '+', '.'], "-");
            let or_yes = |value: Option<String>| value.unwrap_or_else(|| "yes".to_owned());
            match &*key {
                // An assignment (`prefix=/usr`), or the value of the
                // option before.
                "prefix" | "with-sysroot" | "with-gxx-include-dir" if option.is_none() => {
                    return None;
                }
                "with-sysroot" => options.sysroot = Some(or_yes(value)),
                "without-sysroot" => options.sysroot = Some("no".to_owned()),
                "with-gxx-include-dir" => options.dir = Some(or_yes(value)),
                "without-gxx-include-dir" => options.dir = None,
                "enable-version-specific-runtime-libs" => {
                    options.version_specific = or_yes(value) == "yes";
                }
                "disable-version-specific-runtime-libs" => options.version_specific = false,
                "enable-multiarch" => options.multiarch = or_yes(value) == "yes",
                "disable-multiarch" => options.multiarch = false,
                // `configure` takes any beginning of `--prefix`, and its
                // value also as the next word.
                key if option.is_some() && !key.is_empty() && "prefix".starts_with(key) => {
                    options.prefix = value.or_else(|| words.next())?;
                }
                key if key.contains("gxx-include-dir") => return None,
                _ => {}
            }
        }
        // `configure` treats these two as not given.
        options.dir = options.dir.filter(|dir| !dir.is_empty() && dir != "no");
        Some(options)
    }

    /// The path of `dir` below the configured sysroot, by the rule of
    /// `gcc/configure.ac`, or `None` when it is not in it. An error when
    /// that rule gives something that is no directory below the sysroot.
    fn dir_in_sysroot<'a>(&self, dir: &'a str) -> Result<Option<&'a str>, ProgramGccUnused> {
        let Some(root) = &self.sysroot else { return Ok(None) };
        // Nothing is left of `/`: every directory is below it.
        let root = root.strip_suffix('/').unwrap_or(root);
        // It is matched as a regular expression, not by whole components.
        if root.contains(['[', '*', '\\', '^', '$']) {
            return Err(HEADERS_UNKNOWN);
        }
        let same = |(r, d): (u8, u8)| r == b'.' || r == d;
        let matches = root.len() < dir.len() && root.bytes().zip(dir.bytes()).all(same);
        match dir.get(root.len()..).filter(|_| matches) {
            Some(rest) if rest.starts_with('/') => Ok(Some(rest)),
            Some(_) => Err(HEADERS_UNKNOWN),
            None => Ok(None),
        }
    }
}

/// Where `gcc`, below `prefix`, has its C++ headers, from the line that its
/// `driver` was configured with. There are three answers, and whatever is
/// not proven is the last one:
///
/// - `Ok(None)`: the installation's own directory;
/// - `Ok(Some(dirs))`: the GCC has them in its sysroot, and these are the
///   ones below the command's `sysroot`, as the driver lists them;
/// - `Err`: another directory, or it is not proven.
fn header_dirs(
    driver: &GccDriver,
    gcc: &GccInstall,
    prefix: &Path,
    sysroot: Option<&str>,
    target: &Target,
) -> Result<Option<Vec<PathBuf>>, ProgramGccUnused> {
    let configured = driver.configured.as_deref();
    let options = configured.and_then(HeaderOptions::parse).ok_or(HEADERS_UNKNOWN)?;
    let Some(dir) = &options.dir else {
        if options.version_specific {
            let dir = Some(Path::new(&gcc.path).join("include/c++"));
            return Err(ProgramGccUnused::HeadersElsewhere { dir });
        }
        return Ok(None);
    };
    // `$` is a variable of GCC's makefile.
    if !dir.starts_with('/') || dir.contains('$') {
        return Err(HEADERS_UNKNOWN);
    }
    // Before GCC 4.7 the directory was never looked for in the sysroot.
    let old = gcc_version_key(&gcc.version).is_some_and(|key| key < vec![4, 7]);
    let in_sysroot = if old { None } else { options.dir_in_sysroot(dir)? };
    if let (Some(path), Some(sysroot)) = (in_sysroot, sysroot) {
        // A `/` works only with Debian's change to GCC's `configure`. Its
        // GCC moved the target's directory with `--enable-multiarch`.
        let debian = driver.debian || options.sysroot.as_deref() == Some("/");
        let beside = debian && options.multiarch;
        let dirs = dirs_in_sysroot(sysroot, path, gcc, target, beside);
        return dirs.map(Some).ok_or(HEADERS_UNKNOWN);
    }

    // A GCC that was moved finds a directory of its prefix below the new
    // one, but not one of its sysroot unless that is there too.
    let below_prefix = |dir: &str| {
        let rest = dir.strip_prefix(options.prefix.trim_end_matches('/'))?;
        (rest.is_empty() || rest.starts_with('/')).then(|| rest.trim_start_matches('/').to_owned())
    };
    let moves = in_sysroot.is_none()
        || options.sysroot.as_deref().is_some_and(|root| below_prefix(root).is_some());
    let dir = match below_prefix(dir).filter(|_| moves) {
        Some(rest) => prefix.join(rest),
        None => PathBuf::from(dir),
    };
    let real = |dir: &Path| std::fs::canonicalize(dir).ok();
    let own = gcc_libstdcxx_dirs(gcc).first().and_then(|own| real(own));
    if own.is_some() && own == real(&dir) {
        return Ok(None);
    }
    Err(ProgramGccUnused::HeadersElsewhere { dir: Some(dir) })
}

/// The C++ directories at `path` below `sysroot`, none if there is no
/// such directory. The target's directory is `<path>/<triple>` in GCC, and
/// Debian's GCC has it `beside` `c++` (`/usr/include/<multiarch>/c++/14`).
/// `None` if the sysroot has the other one: this GCC does not read it, or
/// `beside` is wrong.
fn dirs_in_sysroot(
    sysroot: &str,
    path: &str,
    gcc: &GccInstall,
    target: &Target,
    beside: bool,
) -> Option<Vec<PathBuf>> {
    let sysroot = sysroot.strip_suffix('/').unwrap_or(sysroot);
    let base = PathBuf::from(format!("{sysroot}{path}"));
    if !base.is_dir() {
        return Some(Vec::new());
    }
    let nested = base.join(&gcc.triple);
    let multiarch = path.split_once("/c++/").map(|(include, version)| {
        PathBuf::from(format!("{sysroot}{include}/{}/c++/{version}", target.multiarch))
    });
    let (target_dir, other) = if beside { (multiarch?, Some(nested)) } else { (nested, multiarch) };
    if other.is_some_and(|dir| dir.is_dir()) {
        return None;
    }
    let backward = base.join("backward");
    Some(vec![base, target_dir, backward])
}

/// A program with a GCC driver's name that is a GCC driver.
struct NamedDriver<'a> {
    /// The command's name for it, if that is a GCC driver's.
    invoked: Option<GccName<'a>>,
    /// The name of its file, if that is a GCC driver's.
    resolved: Option<GccName<'a>>,
    /// Its file, every symbolic link followed.
    real: &'a Path,
    driver: &'a GccDriver,
}

/// The GCC driver that the command's `program`, spelled `argv0`, is.
/// `Ok(None)` when neither the name nor the file it leads to has a GCC
/// driver's name.
fn named_driver<'a>(
    argv0: &'a str,
    program: &'a CommandProgram,
) -> Result<Option<NamedDriver<'a>>, ProgramGccUnused> {
    let invoked = GccName::parse(program_basename(argv0));
    let real = match program.real() {
        Ok(real) => real,
        Err(_) if invoked.is_none() => return Ok(None),
        Err(reason) => return Err(ProgramGccUnused::NotResolved(reason)),
    };
    let real_name = real.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let resolved = GccName::parse(real_name);
    if invoked.is_none() && resolved.is_none() {
        return Ok(None);
    }
    if is_compiler_launcher(real_name) {
        return Err(ProgramGccUnused::Launcher);
    }
    if program.is_this_executable() {
        return Err(ProgramGccUnused::NotGcc);
    }
    let driver = program.gcc_driver().ok_or(ProgramGccUnused::NotGcc)?;
    Ok(Some(NamedDriver { invoked, resolved, real, driver }))
}

/// Whether the command's `program`, spelled `argv0`, is a GCC driver,
/// whatever its installation.
pub(crate) fn is_gcc_driver(argv0: &str, program: &CommandProgram) -> bool {
    matches!(named_driver(argv0, program), Ok(Some(_)))
}

/// The installation of the command's `program`, spelled `argv0`. `Ok(None)`
/// when neither the name nor the file it leads to has a GCC driver's name.
/// `sysroot` is the command's root of the headers.
pub(crate) fn program_gcc(
    argv0: &str,
    program: &CommandProgram,
    sysroot: Option<&str>,
    target: &Target,
) -> Result<Option<ProgramGcc>, ProgramGccUnused> {
    let Some(NamedDriver { invoked, resolved, real, driver }) = named_driver(argv0, program)?
    else {
        return Ok(None);
    };

    // The file's own triple decides; a triple in a name must agree.
    let known = |t: &str| target.gcc_triples().contains(&t);
    let triples: Vec<&str> =
        driver.triples.iter().map(String::as_str).filter(|t| known(t)).collect();
    let mut named = [invoked, resolved].into_iter().flatten().filter_map(|n| n.triple);
    let unknown_name = named.find(|t| !known(t));
    if triples.is_empty() || unknown_name.is_some() {
        let stored = || driver.triples.iter().map(String::as_str).find(|t| is_linux_triple(t));
        let triple = unknown_name.or_else(stored).map(str::to_owned);
        return Err(ProgramGccUnused::TripleMismatch { triple });
    }

    let prefix = real.parent().and_then(Path::parent).unwrap_or(Path::new("/"));
    let no_installation = || ProgramGccUnused::NoInstallation { prefix: prefix.to_owned() };
    let dir = prefix.to_str().ok_or_else(no_installation)?;
    // Versions no installation can have are not the driver's own.
    let stored: Vec<&str> = driver
        .versions
        .iter()
        .map(String::as_str)
        .filter(|v| gcc_version_key(v).is_some_and(|key| key >= vec![4, 1, 1]))
        .collect();
    let suffix = resolved.and_then(|n| n.version);
    let (gcc, seen) =
        scan_gcc(dir.trim_end_matches('/'), &triples, |v| match (&stored[..], suffix) {
            ([], None) => true,
            ([], Some(suffix)) => is_version_part(v, suffix) || is_version_part(suffix, v),
            (stored, _) => stored.iter().any(|full| is_version_part(v, full)),
        });
    match (gcc, stored.first().copied().or(suffix)) {
        (Some(gcc), _) => {
            let sysroot_headers = header_dirs(driver, &gcc, prefix, sysroot, target)?;
            Ok(Some(ProgramGcc { gcc, seen, sysroot_headers }))
        }
        (None, Some(version)) if !seen.is_empty() => Err(ProgramGccUnused::VersionMissing {
            prefix: prefix.to_owned(),
            version: version.to_owned(),
        }),
        (None, _) => Err(no_installation()),
    }
}

#[cfg(test)]
#[path = "../tests/gcc_driver_file/mod.rs"]
mod gcc_driver_file;

#[cfg(test)]
mod tests {
    use super::gcc_driver_file::{gcc_driver, install, installation};
    use super::*;
    use crate::env::Environment;
    use kiln_diag::DiagOptions;
    use kiln_source::SourceManager;

    const X86: &str = "x86_64-linux-gnu";

    /// The rows of a kiln built with `KILN_DEFAULT_GCC`, whose driver is a
    /// script here so that a run leaves a trace.
    #[test]
    fn build_default_gcc() {
        let root = std::env::temp_dir().join(format!("kiln-build-default-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        let own = installation(&root.join("p"), X86, "14", 14);
        install(&root.join("p/bin/g++"), &gcc_driver("14.2.0", X86));
        install(&root.join("wrapper/g++"), b"#!/bin/sh\nexit 1\n");
        let of_default = installation(&root.join("d"), X86, "13", 13);
        let of_sysroot = installation(&root.join("s/usr"), X86, "12", 12);
        let of_flag = installation(&root.join("q"), X86, "11", 11);
        let of_arm = installation(&root.join("arm"), "aarch64-linux-gnu", "13", 13);
        let ran = root.join("ran");
        let build_default = |name: &str, installed: &str| {
            let script =
                format!("#!/bin/sh\n: > '{}'\necho 'install: {installed}/'\n", ran.display());
            install(&root.join(name), script.as_bytes());
            root.join(name)
        };
        let default = build_default("default-gcc", &of_default);
        let arm_default = build_default("arm-default-gcc", &of_arm);

        let select = |program: &str, flag: Option<&String>, default: &Path| {
            let program = root.join(program).display().to_string();
            let mut words = vec!["--target=x86_64-linux-gnu".to_owned()];
            words.extend(flag.cloned());
            let mut args = Args::parse_as(&program, &words);
            args.env = Environment::fixed([("PATH", "")]);
            let sm = SourceManager::new();
            let sink = crate::SharedWriter::new(std::io::sink());
            let drv = crate::make_engine(&sm, &DiagOptions::default(), sink, None);
            let tc =
                crate::toolchain_with(&args, &CommandProgram::of(&args), default.to_str(), &drv);
            GccSelection::of(&args, &tc)
        };

        let sysroot = format!("--sysroot={}", root.join("s").display());
        let toolchain = format!("--gcc-toolchain={}", root.join("q").display());
        let install_dir = format!("--gcc-install-dir={of_flag}");
        let (gcc, wrapper) = ("p/bin/g++", "wrapper/g++");
        let not_gcc = Some(ProgramGccUnused::NotGcc);
        for (program, flag, want, origin, unused) in [
            // A GCC driver uses its own installation, a wrapper script of
            // that name and kiln under its own name the build's.
            (gcc, None, &own, GccOrigin::Program, None),
            (wrapper, None, &of_default, GccOrigin::BuildDefault, not_gcc.clone()),
            ("kiln++", None, &of_default, GccOrigin::BuildDefault, None),
            // `--sysroot` switches the build default off.
            (gcc, Some(&sysroot), &own, GccOrigin::Program, None),
            (wrapper, Some(&sysroot), &of_sysroot, GccOrigin::Flag, not_gcc),
            ("kiln++", Some(&sysroot), &of_sysroot, GccOrigin::Flag, None),
            (gcc, Some(&toolchain), &of_flag, GccOrigin::Flag, None),
            ("kiln++", Some(&toolchain), &of_flag, GccOrigin::Flag, None),
            ("kiln++", Some(&install_dir), &of_flag, GccOrigin::Flag, None),
        ] {
            let selection = select(program, flag, &default);
            let what = format!("{program} {flag:?}");
            assert_eq!(selection.gcc.map(|g| g.path).as_ref(), Some(want), "{what}");
            assert_eq!(selection.origin, origin, "{what}");
            assert_eq!(selection.program_unused, unused, "{what}");
            // Run only when its turn comes.
            let was_run = std::fs::remove_file(&ran).is_ok();
            assert_eq!(was_run, origin == GccOrigin::BuildDefault, "{what}");
        }

        // A build default for another target is asked and not used: the
        // search below `/usr` decides.
        let selection = select("kiln++", None, &arm_default);
        assert_eq!(selection.origin, GccOrigin::Search);
        assert_ne!(selection.gcc.map(|g| g.path), Some(of_arm));
        assert!(ran.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gcc_driver_names() {
        let name = |triple, version| Some(GccName { triple, version });
        let x86 = Some("x86_64-linux-gnu");
        for (text, want) in [
            ("g++", name(None, None)),
            ("gcc", name(None, None)),
            ("c++", name(None, None)),
            ("cc", name(None, None)),
            ("g++-14", name(None, Some("14"))),
            ("gcc-16.1.0", name(None, Some("16.1.0"))),
            ("x86_64-linux-gnu-g++", name(x86, None)),
            ("x86_64-linux-gnu-gcc-14", name(x86, Some("14"))),
            ("kiln++", None),
            ("clang++", None),
            ("clang++-19", None),
            ("clang-g++", None),
            ("clang-gcc-19", None),
            ("x86_64-linux-gnu-clang-g++", None),
            ("afl-gcc", None),
            ("-g++", None),
            ("g++-", None),
            ("g++-14.", None),
            ("gcc-ar", None),
            ("cpp-14", None),
            ("", None),
        ] {
            assert_eq!(GccName::parse(text), want, "{text}");
        }
    }

    /// Strings of Debian's `g++-14` and of a GCC 16.1, and other triples.
    #[test]
    fn linux_triples() {
        for (text, want) in [
            ("x86_64-linux-gnu", true),
            ("x86_64-pc-linux-gnu", true),
            ("aarch64-linux-musl", true),
            ("x86_64-linux-gnuCOLLECT_GCC_OPTI", false),
            ("ld-linux-x86-64.so.2", false),
            ("core-avx2", false),
            ("x86-64-v3", false),
            ("arm-none-eabi", false),
        ] {
            assert_eq!(is_linux_triple(text), want, "{text}");
        }
    }

    #[test]
    fn version_parts() {
        for (dir, full, want) in [
            ("14", "14.2.0", true),
            ("14.2.0", "14.2.0", true),
            ("14.2", "14.2.0", true),
            ("1", "14.2.0", false),
            ("14.2.0", "14", false),
            ("13", "14.2.0", false),
        ] {
            assert_eq!(is_version_part(dir, full), want, "{dir} {full}");
        }
    }
}
