//! Filesystem-only identity of a compiler named by a compile command.

mod elf;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kiln_source::WorkDir;

use crate::args::{Args, DriverMode};
use crate::env::Environment;
use crate::llvm::LlvmInstall;

/// A compiler family identified from the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompilerFamily {
    Clang,
    Gcc,
    Other,
}

/// The evidence supporting a compiler identity fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Evidence {
    /// The resolved executable path, following symbolic links.
    CanonicalPath,
    /// The directory containing the resolved Clang driver.
    DriverDirectory,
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
    /// Clang's or GCC's driver mode implied by the original program name.
    ProgramName,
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
        identify_compiler(&self.argv0, command_directory, &self.env, selected)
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
    let driver = match resolve_executable(argv0, command_directory, env) {
        Ok(driver) => driver,
        Err(reason) => return CompilerIdentity::unknown(reason),
    };
    identify_resolved_compiler(argv0, driver, selected)
}

pub(super) fn identify_resolved_compiler(
    argv0: &str,
    driver: PathBuf,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    let mut identity = match elf::inspect(&driver) {
        Ok(elf::Driver::Clang { clang_major, llvm_major }) => {
            clang_identity(&driver, clang_major, llvm_major, selected)
        }
        Ok(elf::Driver::Gcc(version)) => gcc_identity(version, selected),
        Err(reason) => {
            let mut identity = CompilerIdentity::unknown(reason);
            identity.driver_real = Fact::known(driver, Evidence::CanonicalPath);
            return identity;
        }
    };
    identity.driver_real = Fact::known(driver, Evidence::CanonicalPath);
    identity.driver_mode = Fact::known(DriverMode::from_program_name(argv0), Evidence::ProgramName);
    identity
}

fn clang_identity(
    driver: &Path,
    clang_major: elf::Major,
    llvm_major: elf::Major,
    selected: Option<&LlvmInstall>,
) -> CompilerIdentity {
    let mut identity = CompilerIdentity::unknown(UnknownReason::VersionUnavailable);
    identity.family = Fact::known(CompilerFamily::Clang, Evidence::ClangDriverSymbol);
    let installed_dir = driver.parent().expect("canonical executable is inside a directory");
    identity.installed_dir = Fact::known(installed_dir.to_owned(), Evidence::DriverDirectory);
    let resource = installed_dir.parent().and_then(|prefix| {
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
    identity.llvm_major = match llvm_major {
        Ok(Some(major)) => Fact::known(major, Evidence::LlvmLibrary),
        Ok(None) => Fact::Unknown(UnknownReason::VersionUnavailable),
        Err(reason) => Fact::Unknown(reason),
    };
    identity.selected =
        selected.map_or(Fact::Unknown(UnknownReason::NoSelectedInstallation), |llvm| {
            match fs::canonicalize(llvm.dir.join("bin/clang++")) {
                Ok(linker) => Fact::known(linker == driver, Evidence::SelectedInstallation),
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

pub(super) fn resolve_executable(
    argv0: &str,
    directory: &WorkDir,
    env: &Environment,
) -> Result<PathBuf, UnknownReason> {
    if argv0.is_empty() {
        return Err(UnknownReason::MissingProgram);
    }
    let executable = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        let real = directory.canonicalize(p).map_err(|e| io_reason(&e))?;
        let metadata = real.metadata().map_err(|e| io_reason(&e))?;
        if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 {
            Ok(real)
        } else {
            Err(UnknownReason::NotExecutable)
        }
    };
    if argv0.contains('/') {
        return executable(Path::new(argv0));
    }
    let path = env.var_os("PATH").ok_or(UnknownReason::PathUnset)?;
    let mut reason = UnknownReason::NotFound;
    for entry in std::env::split_paths(&path) {
        match executable(&entry.join(argv0)) {
            Ok(real) => return Ok(real),
            Err(UnknownReason::NotFound) => {}
            Err(error) => reason = error,
        }
    }
    Err(reason)
}
