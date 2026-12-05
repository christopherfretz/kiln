//! Clang default configuration search (spec/driver.md, WP-4488).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kiln_diag::{Diag, DiagEngine, DiagId};
use kiln_source::Span;

use crate::args::{ArgError, Args, program_basename};
use crate::compiler_identity::{CompilerIdentity, identify_resolved_compiler, resolve_executable};

/// The driver arguments relevant to Clang's configuration search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigOptions {
    pub(crate) disabled: bool,
    pub(crate) target: Option<String>,
    mode: Option<&'static str>,
    target_variant: bool,
}

impl ConfigOptions {
    pub(crate) fn from_driver_argv(argv: &[String]) -> Self {
        let mode = argv.iter().rev().find_map(|arg| arg.strip_prefix("--driver-mode="));
        let target_variant = argv.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "-m16" | "-m32" | "-mx32" | "-mlittle-endian" | "-mbig-endian" | "-EL" | "-EB"
            )
        });
        Self {
            mode: mode.and_then(|value| match value {
                "gcc" => Some("clang"),
                "g++" => Some("clang++"),
                "cpp" => Some("clang-cpp"),
                "cl" => Some("clang-cl"),
                "flang" => Some("flang"),
                "dxc" => Some("clang-dxc"),
                _ => None,
            }),
            target_variant,
            ..Self::default()
        }
    }
}

/// The scope and result of configuration discovery for a compile command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClangConfigAssessment {
    /// Default configuration files were disabled by the command.
    Disabled,
    /// The compiler's identity does not establish Clang 16 or later.
    NotApplicable,
    /// Only the installed directory was examined. Clang's build-time user
    /// and system directories were not examined.
    InstalledDirOnly {
        directory: PathBuf,
        /// A file Clang can read. A target that cannot be established from the
        /// command admits a conservative match in the installed directory.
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
    /// The installed directory or one of the candidate paths could not be checked.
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
        if identity.compat_for_command().is_none_or(|major| major < 16) {
            return Ok(ClangConfigAssessment::NotApplicable);
        }
        let name = driver_name(program_basename(&self.argv0));
        let mode = self.clang_config.mode.or(name.mode).or_else(|| {
            let actual = identity.driver_real.value()?.file_name()?.to_str()?;
            driver_name(actual).mode
        });
        let mode = mode.unwrap_or("clang");
        if let Some(name) = ["CCC_OVERRIDE_OPTIONS", "CL", "_CL_"].into_iter().find(|name| {
            (*name == "CCC_OVERRIDE_OPTIONS" || mode == "clang-cl")
                && self.env.var_os(name).is_some_and(|value| !value.is_empty())
        }) {
            return Err(ClangConfigError::Environment(name));
        }
        if self.clang_config.disabled
            || self.env.var_os("CLANG_NO_DEFAULT_CONFIG").is_some_and(|value| !value.is_empty())
        {
            return Ok(ClangConfigAssessment::Disabled);
        }
        let Some(directory) = identity.installed_dir.value() else {
            return Ok(ClangConfigAssessment::NotApplicable);
        };
        let target = (!self.clang_config.target_variant)
            .then(|| linux_target(self.clang_config.target.as_deref()?))
            .flatten();
        let candidate = find_config(directory, target.as_deref(), mode, &name)?;
        Ok(ClangConfigAssessment::InstalledDirOnly { directory: directory.clone(), candidate })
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
        if std::env::current_exe().ok().as_ref() == Some(&driver) {
            return false;
        }
        let identity = identify_resolved_compiler(&args.argv0, driver, None);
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
        Ok(ClangConfigAssessment::InstalledDirOnly { candidate: Some(path), .. }) => {
            Diag::new(DiagId::drv_clang_default_config, Span::INVALID)
                .arg(path.display().to_string())
        }
        Ok(_) => return false,
    };
    diagnostic.emit(drv);
    true
}

// In Clang's matching order. GCC-mode suffixes supply no explicit mode
// override. The canonical executable name can still determine that mode.
const DRIVER_SUFFIXES: &[(&str, Option<&str>)] = &[
    ("clang", None),
    ("clang++", Some("clang++")),
    ("clang-c++", Some("clang++")),
    ("clang-cc", None),
    ("clang-cpp", Some("clang-cpp")),
    ("clang-g++", Some("clang++")),
    ("clang-gcc", None),
    ("clang-cl", Some("clang-cl")),
    ("cc", None),
    ("cpp", Some("clang-cpp")),
    ("cl", Some("clang-cl")),
    ("++", Some("clang++")),
    ("flang", Some("flang")),
    ("flang-new", Some("flang")),
    ("clang-dxc", Some("clang-dxc")),
];

#[derive(Default)]
struct DriverName<'a> {
    prefix: Option<&'a str>,
    suffix: Option<&'a str>,
    mode: Option<&'static str>,
}

fn driver_name(name: &str) -> DriverName<'_> {
    let bare = name.strip_suffix(".exe").unwrap_or(name);
    let unversioned = bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let untagged = unversioned.rsplit_once('-').map_or(unversioned, |(base, _)| base);
    for spelling in [name, bare, unversioned, untagged] {
        for &(suffix, mode) in DRIVER_SUFFIXES {
            if let Some(prefix) = spelling.strip_suffix(suffix) {
                let separator = prefix.rfind('-');
                let start = separator.map_or(0, |pos| pos + 1);
                return DriverName {
                    prefix: separator.map(|pos| &spelling[..pos]).filter(|s| !s.is_empty()),
                    suffix: Some(&spelling[start..]),
                    mode,
                };
            }
        }
    }
    DriverName::default()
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
    let entries = fs::read_dir(directory).map_err(|source| io_error(directory, source))?;
    let mut candidate = None;
    for entry in entries {
        let entry = entry.map_err(|source| io_error(directory, source))?;
        let file_name = entry.file_name();
        if let Some(stem) = file_name.to_str().and_then(|name| name.strip_suffix(".cfg"))
            && (name.prefix == Some(stem) || possible_target_file(stem, mode, suffix))
            && config_file(&entry.path())?
        {
            let path = entry.path();
            if candidate.as_ref().is_none_or(|previous| &path < previous) {
                candidate = Some(path);
            }
        }
    }
    Ok(candidate)
}

fn possible_target_file(stem: &str, mode: &str, suffix: Option<&str>) -> bool {
    if [Some(mode), suffix].into_iter().flatten().any(|name| ends_in_mode(stem, name)) {
        return true;
    }
    !DRIVER_SUFFIXES.iter().any(|&(name, _)| ends_in_mode(stem, name))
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
