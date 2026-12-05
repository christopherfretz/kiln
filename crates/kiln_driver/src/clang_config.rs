//! Clang default configuration search (spec/driver.md, WP-4488).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kiln_diag::{Diag, DiagEngine, DiagId};
use kiln_source::Span;

use crate::args::{ArgError, Args};
use crate::compiler_identity::{
    CLANG_DRIVER_SUFFIXES, ClangDriverModeOption, CompilerFamily, CompilerIdentity, Fact,
    UnknownReason, clang_driver_name, clang_program_mode, resolve_executable,
};

/// The driver arguments relevant to Clang's configuration search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigOptions {
    pub(crate) disabled: bool,
    pub(crate) target: Option<String>,
    target_variant: bool,
}

impl ConfigOptions {
    pub(crate) fn from_driver_argv(argv: &[String]) -> Self {
        let target_variant = argv.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "-m16" | "-m32" | "-mx32" | "-mlittle-endian" | "-mbig-endian" | "-EL" | "-EB"
            )
        });
        Self { target_variant, ..Self::default() }
    }
}

/// The scope and result of configuration discovery for a compile command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClangConfigAssessment {
    /// Default configuration files were disabled by the command.
    Disabled,
    /// The executable is known to be outside the Clang default config check.
    NotApplicable,
    /// The executable or the configuration search could not be identified.
    Unknown(UnknownReason),
    /// Only the real driver's directory was examined. Clang's build-time user
    /// and system directories were not examined.
    DriverDirectoryOnly {
        directory: PathBuf,
        /// A candidate found by the search, or a conservative match when
        /// the effective target or response-file arguments are unavailable.
        candidate: Option<PathBuf>,
    },
}

/// Why the configuration assessment could not be made.
#[derive(Debug)]
pub enum ClangConfigError {
    /// Clang's search was explicitly reconfigured.
    Option(String),
    /// The environment can inject arbitrary driver options.
    Environment(&'static str),
    /// The driver directory or one of the candidate paths could not be checked.
    Io { path: PathBuf, source: io::Error },
}

impl std::fmt::Display for ClangConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Option(option) => write!(f, "unsupported Clang configuration option '{option}'"),
            Self::Environment(name) => write!(f, "'{name}' can change Clang driver configuration"),
            Self::Io { path, source } => write!(f, "cannot check '{}': {source}", path.display()),
        }
    }
}

impl std::error::Error for ClangConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl Args {
    /// Assess the Clang configuration files for this command from its
    /// existing compiler identity. Does not run the driver or read config
    /// contents. A candidate is sufficient to refuse the compile command.
    ///
    /// # Errors
    /// An unsupported configuration option or environment override was
    /// supplied, or the filesystem check failed.
    pub fn clang_config_assessment(
        &self,
        identity: &CompilerIdentity,
    ) -> Result<ClangConfigAssessment, ClangConfigError> {
        if let Some(option) = explicit_option(self) {
            return Err(ClangConfigError::Option(option.to_owned()));
        }
        match identity.family {
            Fact::Known { value: CompilerFamily::Clang, .. } => {}
            Fact::Known { .. } => return Ok(ClangConfigAssessment::NotApplicable),
            Fact::Unknown(reason) => return Ok(ClangConfigAssessment::Unknown(reason)),
        }
        let major = identity.major.value().copied();
        if major.is_some_and(|major| major < 16) {
            return Ok(ClangConfigAssessment::NotApplicable);
        }
        if self.env.var_os("CCC_OVERRIDE_OPTIONS").is_some()
            || identity.driver_mode == Fact::Unknown(UnknownReason::ClangOverrideOptions)
        {
            return Err(ClangConfigError::Environment("CCC_OVERRIDE_OPTIONS"));
        }
        let unexpanded = UnknownReason::UnexpandedResponseFile;
        if self.clang_driver_mode_option == Some(ClangDriverModeOption::UnexpandedResponseFile)
            || identity.driver_mode == Fact::Unknown(unexpanded)
            || identity.installed_dir == Fact::Unknown(unexpanded)
        {
            let Some(directory) = identity.driver_real.value().and_then(|path| path.parent())
            else {
                return Ok(ClangConfigAssessment::Unknown(unexpanded));
            };
            let candidate = find_directory_match(directory, |path| {
                Ok(path.as_os_str().as_encoded_bytes().ends_with(b".cfg"))
            })?;
            return Ok(if candidate.is_some() {
                ClangConfigAssessment::DriverDirectoryOnly {
                    directory: directory.to_owned(),
                    candidate,
                }
            } else {
                ClangConfigAssessment::Unknown(unexpanded)
            });
        }
        let name = driver_name(&self.argv0, major);
        let mode = match &self.clang_driver_mode_option {
            Some(ClangDriverModeOption::Explicit(value)) => value.as_str(),
            _ => {
                clang_program_mode(
                    &self.argv0,
                    identity.driver_real.value().map(PathBuf::as_path),
                    major,
                )
                .0
            }
        };
        if mode == "cl"
            && let Some(name) = ["CL", "_CL_"]
                .into_iter()
                .find(|name| self.env.var_os(name).is_some_and(|value| !value.is_empty()))
        {
            return Err(ClangConfigError::Environment(name));
        }
        if self.clang_config.disabled
            || self.env.var_os("CLANG_NO_DEFAULT_CONFIG").is_some_and(|value| !value.is_empty())
        {
            return Ok(ClangConfigAssessment::Disabled);
        }
        let directory = match &identity.driver_real {
            Fact::Known { value, .. } => value.parent(),
            Fact::Unknown(reason) => return Ok(ClangConfigAssessment::Unknown(*reason)),
        };
        let Some(directory) = directory else {
            return Ok(ClangConfigAssessment::Unknown(UnknownReason::NotFound));
        };
        let mode = match mode {
            "g++" => "clang++",
            "cpp" => "clang-cpp",
            "cl" => "clang-cl",
            "flang" => "flang",
            "dxc" => "clang-dxc",
            _ => "clang",
        };
        let target = (!self.clang_config.target_variant)
            .then(|| linux_target(self.clang_config.target.as_deref()?))
            .flatten();
        let candidate = find_config(directory, target.as_deref(), mode, &name)?;
        Ok(ClangConfigAssessment::DriverDirectoryOnly {
            directory: directory.to_owned(),
            candidate,
        })
    }
}

fn explicit_option(args: &Args) -> Option<&str> {
    args.errors.iter().find_map(|error| match error {
        ArgError::ClangConfigOption(option) => Some(option.as_str()),
        _ => None,
    })
}

/// Diagnose an unsupported config before preparing any job.
pub(crate) fn refuse(args: &Args, drv: &DiagEngine<'_>) -> bool {
    let assessment = if let Some(option) = explicit_option(args) {
        Err(ClangConfigError::Option(option.to_owned()))
    } else {
        let Ok(driver) = resolve_executable(&args.argv0, &args.command_directory, &args.env) else {
            return false;
        };
        // Ordinary Kiln invocations need only resolve their own path.
        if std::env::current_exe().ok().as_ref() == Some(&driver.real) {
            return false;
        }
        let identity = args.compiler_identity_from_resolved(driver, None);
        args.clang_config_assessment(&identity)
    };
    let diagnostic = match assessment {
        Err(ClangConfigError::Option(option)) => {
            Diag::new(DiagId::drv_clang_config_option, Span::INVALID).arg(option)
        }
        Err(ClangConfigError::Environment(name)) => {
            Diag::new(DiagId::drv_clang_config_environment, Span::INVALID).arg(name)
        }
        Err(ClangConfigError::Io { path, source }) => {
            Diag::new(DiagId::drv_clang_config_search, Span::INVALID)
                .arg(path.display().to_string())
                .arg(source.to_string())
        }
        Ok(ClangConfigAssessment::DriverDirectoryOnly { candidate: Some(path), .. }) => {
            Diag::new(DiagId::drv_clang_default_config, Span::INVALID)
                .arg(path.display().to_string())
        }
        Ok(_) => return false,
    };
    diagnostic.emit(drv);
    true
}

#[derive(Default)]
struct DriverName<'a> {
    prefix: Option<&'a str>,
    suffix: Option<&'a str>,
}

fn driver_name(name: &str, major: Option<u32>) -> DriverName<'_> {
    let Some(name) = clang_driver_name(name, major) else { return DriverName::default() };
    let prefix_len = name.spelling.len() - name.suffix.len();
    let separator = name.spelling[..prefix_len].rfind('-');
    let start = separator.map_or(0, |pos| pos + 1);
    DriverName {
        prefix: separator.map(|pos| &name.spelling[..pos]).filter(|s| !s.is_empty()),
        suffix: Some(&name.spelling[start..]),
    }
}

// LLVM keeps the written architecture and vendor spellings for these
// triples. Its normalization supplies an omitted vendor.
fn linux_target(written: &str) -> Option<String> {
    kiln_abi::Triple::parse(written).ok()?;
    let (arch, rest) = written.split_once('-')?;
    if matches!(rest, "linux-gnu" | "-linux-gnu") {
        Some(format!("{arch}-unknown-linux-gnu"))
    } else {
        Some(written.to_owned())
    }
}

fn find_config(
    directory: &Path,
    target: Option<&str>,
    mode: &str,
    name: &DriverName<'_>,
) -> Result<Option<PathBuf>, ClangConfigError> {
    let suffix = name.suffix.filter(|suffix| *suffix != mode);
    let modes = [Some(mode), suffix];
    let combined = target.into_iter().flat_map(|triple| {
        modes.into_iter().flatten().map(move |mode| format!("{triple}-{mode}.cfg"))
    });
    let names = combined
        .chain(modes.into_iter().flatten().map(|mode| format!("{mode}.cfg")))
        .chain(target.map(|triple| format!("{triple}.cfg")));
    for name in names {
        let path = directory.join(name);
        if config_file(&path)? {
            return Ok(Some(path));
        }
    }
    if target.is_some() {
        return Ok(None);
    }

    // The installed Clang's compiled-in target and target registry are
    // unavailable from identity. A remaining basename could be its triple
    // alone or its triple with either of the chosen driver suffixes.
    find_directory_match(directory, |path| {
        if let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".cfg"))
            && (name.prefix == Some(stem) || possible_target_file(stem, mode, suffix))
        {
            config_file(path)
        } else {
            Ok(false)
        }
    })
}

fn find_directory_match(
    directory: &Path,
    mut matches: impl FnMut(&Path) -> Result<bool, ClangConfigError>,
) -> Result<Option<PathBuf>, ClangConfigError> {
    let entries = fs::read_dir(directory).map_err(|source| io_error(directory, source))?;
    let mut candidate = None;
    for entry in entries {
        let path = entry.map_err(|source| io_error(directory, source))?.path();
        if matches(&path)? && candidate.as_ref().is_none_or(|previous| &path < previous) {
            candidate = Some(path);
        }
    }
    Ok(candidate)
}

fn possible_target_file(stem: &str, mode: &str, suffix: Option<&str>) -> bool {
    if [Some(mode), suffix].into_iter().flatten().any(|name| ends_in_mode(stem, name)) {
        return true;
    }
    !CLANG_DRIVER_SUFFIXES.iter().any(|&(name, _)| ends_in_mode(stem, name))
}

fn ends_in_mode(name: &str, mode: &str) -> bool {
    name.strip_suffix(mode).is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('-'))
}

fn config_file(path: &Path) -> Result<bool, ClangConfigError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(io_error(path, source)),
    }
}

fn io_error(path: &Path, source: io::Error) -> ClangConfigError {
    ClangConfigError::Io { path: path.to_owned(), source }
}
