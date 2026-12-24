//! Filesystem-only identity of a compiler named by a compile command.

mod elf;

pub(crate) use elf::GccDriver;

use std::cell::OnceCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kiln_source::WorkDir;

use crate::args::{Args, DriverMode, program_basename};
use crate::env::Environment;
use crate::llvm::LlvmInstall;

/// A compiler family identified from the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompilerFamily {
    Clang,
    Gcc,
}

/// The evidence supporting a compiler identity fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Evidence {
    /// The resolved executable path, following symbolic links.
    CanonicalPath,
    /// The directory containing the resolved Clang driver.
    DriverDirectory,
    /// The directory of the original invocation path, made absolute.
    InvocationDirectory,
    /// A defined ELF symbol for the Clang driver entry point.
    ClangDriverSymbol,
    /// The Clang shared-library dependency declared in the ELF file.
    ClangLibrary,
    /// The LLVM shared-library dependency declared in the ELF file.
    LlvmLibrary,
    /// A Clang resource directory beside the identified driver.
    ClangResourceDirectory,
    /// GCC driver strings in the ELF program's read-only data.
    GccDriverData,
    /// Comparison with the caller's already selected LLVM installation.
    SelectedInstallation,
    /// Clang's driver mode implied by the original program name.
    ProgramName,
    /// The driver mode implied by the executable's resolved basename.
    CanonicalProgramName,
    /// The last explicit Clang `--driver-mode=` option on the original command.
    DriverModeOption,
}

/// Why there is no supported proof of a fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnknownReason {
    MissingProgram,
    PathUnset,
    NotFound,
    NotExecutable,
    Unreadable(io::ErrorKind),
    Wrapper,
    UnsupportedExecutable,
    UnrecognizedDriver,
    VersionUnavailable,
    ConflictingVersions,
    NotApplicable,
    NoSelectedInstallation,
    UnsupportedDriverMode,
    NonCanonicalPrefixes,
    InstallDirectoryOverride,
    UnexpandedResponseFile,
    /// Clang can rewrite its command line through `CCC_OVERRIDE_OPTIONS`.
    ClangOverrideOptions,
}

/// Original command-line evidence for Clang's driver mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClangDriverModeOption {
    /// The last `--driver-mode=` value, including unsupported values.
    Explicit(String),
    /// A response file may change the effective mode.
    UnexpandedResponseFile,
}

impl ClangDriverModeOption {
    pub(crate) fn from_args(args: &[String], unexpanded_response_file: bool) -> Option<Self> {
        if unexpanded_response_file {
            return Some(Self::UnexpandedResponseFile);
        }
        raw_driver_mode(args).map(|mode| Self::Explicit(mode.to_owned()))
    }
}

/// Clang chooses its mode before parsing options. This includes words that
/// the later parse interprets as operands or as inputs following `--`.
pub(crate) fn raw_driver_mode(args: &[String]) -> Option<&str> {
    args.iter().rev().find_map(|arg| arg.strip_prefix("--driver-mode="))
}

/// Command-line options that make Clang's installed directory unavailable
/// to the filesystem-only identity query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClangInstallDirOption {
    Override,
    UnexpandedResponseFile,
}

impl ClangInstallDirOption {
    pub(crate) fn from_args(args: &[String], unexpanded_response_file: bool) -> Option<Self> {
        if args.iter().any(|arg| arg == "-ccc-install-dir" || arg.starts_with("-ccc-install-dir="))
        {
            return Some(Self::Override);
        }
        unexpanded_response_file.then_some(Self::UnexpandedResponseFile)
    }
}

/// One independently established compiler identity fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact<T> {
    Known { value: T, evidence: Evidence },
    Unknown(UnknownReason),
}

impl<T> Fact<T> {
    fn known(value: T, evidence: Evidence) -> Self {
        Self::Known { value, evidence }
    }

    /// The proven value, if available.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Known { value, .. } => Some(value),
            Self::Unknown(_) => None,
        }
    }
}

/// What the filesystem establishes about the compiler the command names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilerIdentity {
    pub family: Fact<CompilerFamily>,
    pub major: Fact<u32>,
    pub minor: Fact<u32>,
    pub patch: Fact<u32>,
    pub driver_real: Fact<PathBuf>,
    pub installed_dir: Fact<PathBuf>,
    pub llvm_major: Fact<u32>,
    pub selected: Fact<bool>,
    pub driver_mode: Fact<DriverMode>,
}

impl CompilerIdentity {
    fn unknown(reason: UnknownReason) -> Self {
        Self {
            family: Fact::Unknown(reason),
            major: Fact::Unknown(reason),
            minor: Fact::Unknown(reason),
            patch: Fact::Unknown(reason),
            driver_real: Fact::Unknown(reason),
            installed_dir: Fact::Unknown(reason),
            llvm_major: Fact::Unknown(reason),
            selected: Fact::Unknown(reason),
            driver_mode: Fact::Unknown(reason),
        }
    }

    /// The command's proven Clang major, independent of Kiln's configured
    /// compatibility level. Other compilers and unknown versions give none.
    pub fn compat_for_command(&self) -> Option<u32> {
        (self.family.value() == Some(&CompilerFamily::Clang))
            .then(|| self.major.value().copied())
            .flatten()
    }
}

impl Args {
    /// Identify the executable in the original `argv[0]` using the launch
    /// directory and this command's environment. `selected` is an already
    /// selected LLVM installation, when the caller has one.
    pub fn compiler_identity(
        &self,
        command_directory: &WorkDir,
        selected: Option<&LlvmInstall>,
    ) -> CompilerIdentity {
        let program = CommandProgram::new(&self.argv0, command_directory, &self.env);
        self.compiler_identity_of(&program, selected)
    }

    /// [`Self::compiler_identity`] of this command's `program`.
    pub(crate) fn compiler_identity_of(
        &self,
        program: &CommandProgram,
        selected: Option<&LlvmInstall>,
    ) -> CompilerIdentity {
        let mut identity = identify_program(&self.argv0, program, &self.env, selected);
        if identity.family.value() != Some(&CompilerFamily::Clang)
            || identity.driver_mode == Fact::Unknown(UnknownReason::ClangOverrideOptions)
        {
            return identity;
        }
        if let Some(option) = self.clang_install_dir_option {
            identity.installed_dir = Fact::Unknown(match option {
                ClangInstallDirOption::Override => UnknownReason::InstallDirectoryOverride,
                ClangInstallDirOption::UnexpandedResponseFile => {
                    UnknownReason::UnexpandedResponseFile
                }
            });
        } else if self.clang_no_canonical_prefixes {
            identity.installed_dir = Fact::Unknown(UnknownReason::NonCanonicalPrefixes);
        }
        match &self.clang_driver_mode_option {
            Some(ClangDriverModeOption::Explicit(mode)) => {
                identity.driver_mode = clang_mode_fact(mode, Evidence::DriverModeOption);
            }
            Some(ClangDriverModeOption::UnexpandedResponseFile) => {
                identity.driver_mode = Fact::Unknown(UnknownReason::UnexpandedResponseFile);
            }
            None if self.clang_no_canonical_prefixes => {
                let (mode, evidence) =
                    clang_program_mode(&self.argv0, None, identity.major.value().copied());
                identity.driver_mode = clang_mode_fact(mode, evidence);
            }
            None => {}
        }
        identity
    }
}

/// Identify the executable named by `argv0` without running programs.
/// Every field carries its evidence or the reason it is unavailable.
pub fn identify_compiler(
    argv0: &str,
    command_directory: &WorkDir,
    env: &Environment,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    identify_program(argv0, &CommandProgram::new(argv0, command_directory, env), env, selected)
}

/// The file of a command's program: resolved once and read at most once
/// per command, for the identity, the configuration check and the GCC
/// installation ([`crate::gcc_selection`]). Made for one command and
/// dropped with it, so no answer outlives the files it came from.
pub(crate) struct CommandProgram {
    driver: Result<ResolvedDriver, UnknownReason>,
    file: OnceCell<Result<elf::Driver, UnknownReason>>,
}

impl CommandProgram {
    pub(crate) fn new(argv0: &str, directory: &WorkDir, env: &Environment) -> Self {
        Self { driver: resolve_executable(argv0, directory, env), file: OnceCell::new() }
    }

    /// The program of `args`, from the directory the command runs in.
    pub(crate) fn of(args: &Args) -> Self {
        Self::new(&args.argv0, &args.command_directory, &args.env)
    }

    /// The program's file, every symbolic link followed.
    pub(crate) fn real(&self) -> Result<&Path, UnknownReason> {
        self.driver.as_ref().map(|driver| driver.real.as_path()).map_err(|&reason| reason)
    }

    /// Whether the program is this executable, which needs no reading.
    pub(crate) fn is_this_executable(&self) -> bool {
        self.real().is_ok_and(|real| std::env::current_exe().is_ok_and(|exe| exe == real))
    }

    fn file(&self, real: &Path) -> &Result<elf::Driver, UnknownReason> {
        self.file.get_or_init(|| elf::inspect(real))
    }

    /// What the file says about itself when it is a GCC driver.
    pub(crate) fn gcc_driver(&self) -> Option<&GccDriver> {
        match self.file(self.real().ok()?) {
            Ok(elf::Driver::Gcc(driver)) => Some(driver),
            _ => None,
        }
    }
}

fn identify_program(
    argv0: &str,
    program: &CommandProgram,
    env: &Environment,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    let driver = match &program.driver {
        Ok(driver) => driver,
        Err(reason) => return CompilerIdentity::unknown(*reason),
    };
    let real_name = driver.real.file_name().and_then(|name| name.to_str());
    let mut identity = match program.file(&driver.real) {
        &Ok(elf::Driver::Clang { clang_major, llvm_major }) => {
            let multicall = real_name
                .is_some_and(|name| matches!(unversioned_name(name), "llvm" | "llvm-driver"));
            if multicall && !is_clang_driver_name(argv0) {
                CompilerIdentity::unknown(UnknownReason::UnrecognizedDriver)
            } else {
                let mut identity = clang_identity(driver, clang_major, llvm_major, selected);
                if env.var_os("CCC_OVERRIDE_OPTIONS").is_some() {
                    identity.driver_mode = Fact::Unknown(UnknownReason::ClangOverrideOptions);
                    identity.installed_dir = Fact::Unknown(UnknownReason::ClangOverrideOptions);
                } else {
                    let (mode, evidence) = clang_program_mode(
                        argv0,
                        Some(&driver.real),
                        identity.major.value().copied(),
                    );
                    identity.driver_mode = clang_mode_fact(mode, evidence);
                }
                identity
            }
        }
        Ok(elf::Driver::Gcc(gcc)) => {
            let mut identity = gcc_identity(gcc.version(), selected);
            identity.driver_mode = match real_name.map(unversioned_name) {
                Some(name) if name.ends_with("g++") || name == "c++" => {
                    Fact::known(DriverMode::Gxx, Evidence::CanonicalProgramName)
                }
                Some(name) if name.ends_with("gcc") || name == "cc" => {
                    Fact::known(DriverMode::Gcc, Evidence::CanonicalProgramName)
                }
                _ => Fact::Unknown(UnknownReason::UnsupportedDriverMode),
            };
            identity
        }
        Err(reason) => CompilerIdentity::unknown(*reason),
    };
    identity.driver_real = Fact::known(driver.real.clone(), Evidence::CanonicalPath);
    identity
}

fn unversioned_name(argv0: &str) -> &str {
    let name = program_basename(argv0);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    base.strip_suffix('-').unwrap_or(base)
}

fn is_clang_driver_name(argv0: &str) -> bool {
    clang_driver_name(argv0, None).is_some_and(|name| {
        name.suffix.starts_with("clang")
            && name
                .spelling
                .strip_suffix(name.suffix)
                .is_some_and(|p| p.is_empty() || p.ends_with('-'))
    })
}

fn clang_mode_fact(mode: &str, evidence: Evidence) -> Fact<DriverMode> {
    DriverMode::from_flag(mode)
        .map_or(Fact::Unknown(UnknownReason::UnsupportedDriverMode), |m| Fact::known(m, evidence))
}

// ToolChain::parseDriverSuffix then Driver::getDriverMode. Only the name
// suffixes with a mode flag add an option to the original command.
pub(crate) const CLANG_DRIVER_SUFFIXES: &[(&str, Option<&str>)] = &[
    ("clang", None),
    ("clang++", Some("g++")),
    ("clang-c++", Some("g++")),
    ("clang-cc", None),
    ("clang-cpp", Some("cpp")),
    ("clang-g++", Some("g++")),
    ("clang-gcc", None),
    ("clang-cl", Some("cl")),
    ("cc", None),
    ("cpp", Some("cpp")),
    ("cl", Some("cl")),
    ("++", Some("g++")),
    ("flang", Some("flang")),
    ("flang-new", Some("flang")),
    ("clang-dxc", Some("dxc")),
];

pub(crate) struct ClangDriverName<'a> {
    pub(crate) spelling: &'a str,
    pub(crate) suffix: &'static str,
    pub(crate) mode: Option<&'static str>,
}

pub(crate) fn clang_driver_name(argv0: &str, major: Option<u32>) -> Option<ClangDriverName<'_>> {
    let name = program_basename(argv0);
    let bare = name.strip_suffix(".exe").unwrap_or(name);
    let unversioned = bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let untagged = unversioned.rsplit_once('-').map_or(unversioned, |(base, _)| base);
    for spelling in [name, bare, unversioned, untagged] {
        for &(suffix, mode) in CLANG_DRIVER_SUFFIXES {
            // LLVM 19's table only lists `flang`. A trailing `-new` can
            // still be removed by its ordinary last-component fallback.
            if suffix == "flang-new" && major.is_some_and(|major| major <= 19) {
                continue;
            }
            if spelling.ends_with(suffix) {
                return Some(ClangDriverName { spelling, suffix, mode });
            }
        }
    }
    None
}

pub(crate) fn clang_program_mode(
    argv0: &str,
    real: Option<&Path>,
    major: Option<u32>,
) -> (&'static str, Evidence) {
    if let Some(mode) = clang_driver_name(argv0, major).and_then(|name| name.mode) {
        return (mode, Evidence::ProgramName);
    }
    if let Some(mode) = real
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| clang_driver_name(name, major))
        .and_then(|name| name.mode)
    {
        return (mode, Evidence::CanonicalProgramName);
    }
    ("gcc", Evidence::ProgramName)
}

fn clang_identity(
    driver: &ResolvedDriver,
    clang_major: elf::Major,
    llvm_major: elf::Major,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    let mut identity = CompilerIdentity::unknown(UnknownReason::VersionUnavailable);
    identity.family = Fact::known(CompilerFamily::Clang, Evidence::ClangDriverSymbol);
    let real_dir = driver.real.parent().expect("canonical executable is inside a directory");
    let resource = real_dir.parent().and_then(|prefix| {
        let major = crate::llvm::clang_resource_major(prefix)?;
        prefix.join(format!("lib/clang/{major}/include/stddef.h")).is_file().then_some(major)
    });
    identity.major = match (clang_major, resource) {
        (Ok(Some(linked)), Some(resource)) if linked != resource => {
            Fact::Unknown(UnknownReason::ConflictingVersions)
        }
        (Ok(Some(linked)), _) => Fact::known(linked, Evidence::ClangLibrary),
        (Ok(None), Some(resource)) => Fact::known(resource, Evidence::ClangResourceDirectory),
        (Ok(None), None) => Fact::Unknown(UnknownReason::VersionUnavailable),
        (Err(reason), _) => Fact::Unknown(reason),
    };
    identity.installed_dir = match identity.major {
        // Through 18, driver's SetInstallDir uses the invocation path
        // after making it absolute without following symlinks. From 19
        // onward the Driver constructor uses the canonical executable.
        Fact::Known { value: ..=18, .. } => driver
            .legacy_invocation
            .as_ref()
            .unwrap_or(&driver.invocation)
            .parent()
            .map_or(Fact::Unknown(UnknownReason::VersionUnavailable), |dir| {
                Fact::known(dir.to_owned(), Evidence::InvocationDirectory)
            }),
        Fact::Known { .. } => Fact::known(real_dir.to_owned(), Evidence::DriverDirectory),
        Fact::Unknown(reason) => Fact::Unknown(reason),
    };
    identity.llvm_major = match llvm_major {
        Ok(Some(major)) => Fact::known(major, Evidence::LlvmLibrary),
        Ok(None) => Fact::Unknown(UnknownReason::VersionUnavailable),
        Err(reason) => Fact::Unknown(reason),
    };
    identity.selected =
        selected.map_or(Fact::Unknown(UnknownReason::NoSelectedInstallation), |llvm| {
            match fs::canonicalize(llvm.dir.join("bin/clang++")) {
                Ok(linker) => Fact::known(linker == driver.real, Evidence::SelectedInstallation),
                Err(error) => Fact::Unknown(io_reason(&error)),
            }
        });
    identity
}

fn gcc_identity(
    version: Option<(u32, u32, u32)>,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    let mut identity = CompilerIdentity::unknown(UnknownReason::NotApplicable);
    identity.family = Fact::known(CompilerFamily::Gcc, Evidence::GccDriverData);
    let fact = |n: Option<u32>| {
        n.map_or(Fact::Unknown(UnknownReason::VersionUnavailable), |n| {
            Fact::known(n, Evidence::GccDriverData)
        })
    };
    identity.major = fact(version.map(|v| v.0));
    identity.minor = fact(version.map(|v| v.1));
    identity.patch = fact(version.map(|v| v.2));
    identity.selected = if selected.is_some() {
        Fact::known(false, Evidence::SelectedInstallation)
    } else {
        Fact::Unknown(UnknownReason::NoSelectedInstallation)
    };
    identity
}

fn io_reason(error: &io::Error) -> UnknownReason {
    if error.kind() == io::ErrorKind::NotFound {
        UnknownReason::NotFound
    } else {
        UnknownReason::Unreadable(error.kind())
    }
}

struct ResolvedDriver {
    invocation: PathBuf,
    /// LLVM through 18 looks up the name again for `InstalledDir`, ignoring
    /// empty PATH components that the original launch may have used.
    legacy_invocation: Option<PathBuf>,
    real: PathBuf,
}

fn resolve_executable(
    argv0: &str,
    directory: &WorkDir,
    env: &Environment,
) -> Result<ResolvedDriver, UnknownReason> {
    if argv0.is_empty() {
        return Err(UnknownReason::MissingProgram);
    }
    let executable = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        let real = directory.canonicalize(p).map_err(|e| io_reason(&e))?;
        let metadata = real.metadata().map_err(|e| io_reason(&e))?;
        if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 {
            let invocation = directory.absolute(p).map_err(|e| io_reason(&e))?;
            Ok(ResolvedDriver { invocation, legacy_invocation: None, real })
        } else {
            Err(UnknownReason::NotExecutable)
        }
    };
    if argv0.contains('/') {
        return executable(Path::new(argv0));
    }
    let path = env.var_os("PATH").ok_or(UnknownReason::PathUnset)?;
    let mut reason = UnknownReason::NotFound;
    let mut empty_match: Option<ResolvedDriver> = None;
    for entry in std::env::split_paths(&path) {
        match executable(&entry.join(argv0)) {
            Ok(driver) if entry.as_os_str().is_empty() => {
                let _ = empty_match.get_or_insert(driver);
            }
            Ok(driver) => {
                if let Some(mut first) = empty_match {
                    first.legacy_invocation = Some(driver.invocation);
                    return Ok(first);
                }
                return Ok(driver);
            }
            Err(UnknownReason::NotFound) => {}
            Err(error) => reason = error,
        }
    }
    empty_match.ok_or(reason)
}
