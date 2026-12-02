//! Exact-path front-end re-run on an edited program `P'` (spec/driver.md
//! "Exact-path edited re-run", spec/ast.md §4.3.2–§4.3.3, WP-3994).
//!
//! When a view lookup refuses a query, a tooling client applies the text edit
//! for real through Kiln's source [`Overlay`], re-runs Kiln's front end on
//! `P'` under the exact same TU configuration, verifies configuration
//! equivalence against `P`, constructs a total 1-to-1 old-to-new declaration
//! map ([`DeclMap`]) from `P` to `P'`, and runs Kiln's unified plain
//! namespace-qualified lookup on `P'` returning `P'` `DeclId`s annotated with
//! their `P` pre-images.
//!
//! Parallel-safe, deterministic, and bounded: zero global mutable state; every
//! `P'` AST, source manager, preprocessor, and evaluator is dropped when
//! [`run_exact_path`] returns, and [`DeclMap`] is reclaimed when dropped.
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::Ast;
pub use kiln_ast::exact_map::{
    DeclMap, EditValidationError, FileEdit, FileIdentity, FloorViolation, MappedNsLookupEntry,
    MappedNsLookupResult, MovedDecl, NsLookupEntry, NsLookupKind, NsLookupResult, TextReplacement,
    UnmappedReason,
};
use kiln_ast::exact_map::{
    ResolvedFileEdit, ResolvedMove, file_identity_in_sm, file_identity_of_path, normalize_path,
    validate_and_apply_replacements, validate_paste_floor_in_p, validate_paste_floor_in_p_prime,
};
use kiln_ast::ids::DeclId;
use kiln_ast::names::DeclName;
use kiln_diag::DiagId;
use kiln_parse::ParseOptions;
use kiln_pp::LookupLog;
use kiln_sema::target::Target;
use kiln_source::{DirCache, FileId, Overlay, Resolved, SourceManager, SourcePathStyle};

use crate::args::DriverMode;
use crate::constexpr_opts::ConstexprOpts;
use crate::front_end::{
    ConsultedKind, Content, FrontEnd, FrontEndError, FrontEndOptions, FrontEndReport, entry_args,
    run_front_end_with_fixed_clock,
};
use crate::toolchain::{LangStd, StdLib};

/// Environment variables captured in [`ExactPathConfig`] to enforce complete
/// TU configuration equivalence: C/C++ include-path / SDK variables plus every
/// environment variable read by the driver during preprocessing, toolchain
/// discovery, and parsing.
const CONFIG_ENV_VARS: &[&str] = &[
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    "OBJC_INCLUDE_PATH",
    "OBJCPLUS_INCLUDE_PATH",
    "SDKROOT",
    "KILN_RESOURCE_DIR",
    "KILN_REPRODUCIBLE_TIME",
    "SOURCE_DATE_EPOCH",
    "TZ",
    "XDG_CACHE_HOME",
    "HOME",
    "KILN_LLVM_DIR",
    "PATH",
];

/// Thread-safe snapshot of the complete translation-unit configuration of `P`,
/// extracted from a parsed [`FrontEnd`] via [`ExactPathConfig::from_front_end`]
/// and verified unconditionally by [`run_exact_path`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactPathConfig {
    driver_mode: DriverMode,
    expanded_argv: Vec<String>,
    work_dir: PathBuf,
    search_identity: String,
    embed_dirs: Vec<String>,
    sysroot: Option<PathBuf>,
    isysroot: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    gcc_toolchain: Option<PathBuf>,
    gcc_install_dir: Option<PathBuf>,
    stdlib: Option<StdLib>,
    module_files: Vec<(String, PathBuf)>,
    nameless_module_files: Vec<PathBuf>,
    prebuilt_module_paths: Vec<PathBuf>,
    modules_cache_path: Option<PathBuf>,
    module_cache: Option<bool>,
    env_vars: BTreeMap<&'static str, Option<OsString>>,
    lang: LangStd,
    target: Target,
    parse: SemanticParseOptions,
    trigraphs: Option<bool>,
    dollars: Option<bool>,
    reproducible_time: bool,
    macro_prefix_map: Vec<(String, String)>,
    source_path_style: SourcePathStyle,
    constexpr: ConstexprOpts,
    /// D1: complete lookup log recorded during `P` (`FrontEndOptions::record_lookups = true`).
    /// `None` if `P` was run without lookup recording (refused with
    /// [`ExactPathError::LookupLogDisabled`]).
    lookup_log: Option<LookupLog>,
    /// D2: non-synthetic source files loaded during `P`, keyed by normalized
    /// absolute path -> physical [`FileIdentity`] captured when `P` finished.
    loaded_files: BTreeMap<PathBuf, FileIdentity>,
    /// D3: consulted resources (`#embed`, `__has_embed`, non-entered
    /// `__has_include` probes) observed during `P`, keyed by normalized
    /// absolute path.
    consulted_resources: BTreeMap<PathBuf, (FileIdentity, ConsultedKind, Option<Content>)>,
    /// D4: load-time `(size, fnv1a_128)` digests of every module file (`.pcm`)
    /// actually loaded during `P`, computed directly from the loaded bytes
    /// (zero second disk read / zero TOCTOU window).
    loaded_bmis: BTreeMap<PathBuf, (u64, u128)>,
    /// D5: `(__DATE__, __TIME__)` spellings captured from `P` (injected into
    /// `P'` so clock ticks between `P` and `P'` never cause drift).
    fixed_date_time: (String, String),
    /// D5: files in which `__TIMESTAMP__` was expanded during `P`, mapped to
    /// their sorted unquoted spellings.
    timestamp_expansions: BTreeMap<PathBuf, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "mirrors ParseOptions semantic flags")]
struct SemanticParseOptions {
    std: kiln_lex::Std,
    c: Option<kiln_lex::CStd>,
    exceptions: bool,
    rtti: bool,
    access_control: bool,
    gnu: bool,
    gnu89_inline: bool,
    inst_limits: kiln_sema::templ::stack::InstLimits,
    reflection: bool,
    coro_aligned_allocation: bool,
    lax_vector_conversions: kiln_sema::LaxVectorConversions,
    clang_compat: u32,
    cf_protection_branch: bool,
    gnu_lib_builtins: bool,
    no_builtin: bool,
    no_builtin_fns: Vec<String>,
    freestanding: bool,
    sized_deallocation: bool,
    aligned_allocation: bool,
    short_enums: bool,
    char8: Option<bool>,
    fp: kiln_ast::fp::FpOptions,
    fp_eval_on_command_line: bool,
    complex_promoted: bool,
    sve: bool,
    sve_vector_bits: Option<u32>,
    target_features: Vec<String>,
    x86_features: Vec<String>,
    permissive: bool,
    range_for_ext_temps: Option<bool>,
    contract_semantic: kiln_ast::stmt::ContractSemantic,
    contract_checks: kiln_ast::stmt::ContractChecks,
    contracts: Option<bool>,
    header_unit: bool,
}

impl SemanticParseOptions {
    fn from_parse_options(o: &ParseOptions) -> Self {
        Self {
            std: o.std,
            c: o.c,
            exceptions: o.exceptions,
            rtti: o.rtti,
            access_control: o.access_control,
            gnu: o.gnu,
            gnu89_inline: o.gnu89_inline,
            inst_limits: o.inst_limits,
            reflection: o.reflection,
            coro_aligned_allocation: o.coro_aligned_allocation,
            lax_vector_conversions: o.lax_vector_conversions,
            clang_compat: o.clang_compat,
            cf_protection_branch: o.cf_protection_branch,
            gnu_lib_builtins: o.gnu_lib_builtins,
            no_builtin: o.no_builtin,
            no_builtin_fns: o.no_builtin_fns.clone(),
            freestanding: o.freestanding,
            sized_deallocation: o.sized_deallocation,
            aligned_allocation: o.aligned_allocation,
            short_enums: o.short_enums,
            char8: o.char8,
            fp: o.fp,
            fp_eval_on_command_line: o.fp_eval_on_command_line,
            complex_promoted: o.complex_promoted,
            sve: o.sve,
            sve_vector_bits: o.sve_vector_bits,
            target_features: o.target_features.clone(),
            x86_features: o.x86_features.clone(),
            permissive: o.permissive,
            range_for_ext_temps: o.range_for_ext_temps,
            contract_semantic: o.contract_semantic,
            contract_checks: o.contract_checks,
            contracts: o.contracts,
            header_unit: o.header_unit,
        }
    }
}

impl ExactPathConfig {
    /// Captures the complete translation-unit configuration of a parsed
    /// front-end unit `fe` (`Send + Sync`, shareable across threads): expanded
    /// `argv`, driver mode, working directory, resolved header-search list,
    /// sysroot/toolchain paths, `-fmodule-file` map, environment variables,
    /// language standard, target, semantic parser options, and preprocessor
    /// options.
    pub fn from_front_end(fe: &FrontEnd<'_, '_>) -> Self {
        let a = fe.args;
        let resolve = |p: &str| a.fs_path(p).into_owned();
        let env_vars = CONFIG_ENV_VARS.iter().map(|&name| (name, a.env.var_os(name))).collect();
        Self {
            driver_mode: a.mode,
            expanded_argv: a.argv.clone(),
            work_dir: a.work_dir.current().unwrap_or_default(),
            search_identity: fe.search_identity.to_owned(),
            embed_dirs: a.embed_dirs.clone(),
            sysroot: a.sysroot.as_deref().map(resolve),
            isysroot: a.isysroot.as_deref().map(resolve),
            resource_dir: a.resource_dir.as_deref().map(resolve),
            gcc_toolchain: a.gcc_toolchain.as_deref().map(resolve),
            gcc_install_dir: a.gcc_install_dir.as_deref().map(resolve),
            stdlib: a.stdlib,
            module_files: a.module_files.iter().map(|(n, p)| (n.clone(), resolve(p))).collect(),
            nameless_module_files: a.nameless_module_files.iter().map(|p| resolve(p)).collect(),
            prebuilt_module_paths: a.prebuilt_module_paths.iter().map(|p| resolve(p)).collect(),
            modules_cache_path: a.modules_cache_path.as_deref().map(resolve),
            module_cache: a.module_cache,
            env_vars,
            lang: *fe.lang,
            target: fe.target.clone(),
            parse: SemanticParseOptions::from_parse_options(fe.parse_options),
            trigraphs: a.trigraphs,
            dollars: a.dollars,
            reproducible_time: a.reproducible_time,
            macro_prefix_map: a.macro_prefix_map.clone(),
            source_path_style: a.source_path_style,
            constexpr: a.constexpr.clone(),
            lookup_log: fe.lookups.cloned(),
            loaded_files: collect_loaded_files(fe.sm, &a.work_dir),
            consulted_resources: collect_consulted_resources(fe),
            loaded_bmis: collect_loaded_bmis(fe),
            fixed_date_time: fe.pp.date_time().cloned().unwrap_or_else(current_utc_date_time),
            timestamp_expansions: collect_timestamp_expansions(fe),
        }
    }

    /// Whether this configuration captured a [`LookupLog`] from `P`
    /// (`FrontEndOptions::record_lookups = true`).
    #[must_use]
    pub fn has_lookup_log(&self) -> bool {
        self.lookup_log.is_some()
    }

    /// Test helper: overrides the captured `(__DATE__, __TIME__)` pair to
    /// verify D5 clock injection into `P'` without sleeping across wall-clock
    /// boundaries.
    #[doc(hidden)]
    pub fn override_date_time_for_test(
        &mut self,
        date: impl Into<String>,
        time: impl Into<String>,
    ) {
        self.fixed_date_time = (date.into(), time.into());
    }
}

fn current_utc_date_time() -> (String, String) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (date, time, _) = crate::time::spellings(secs);
    (date, time)
}

fn normalized_loaded_path(
    sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    fid: FileId,
) -> Option<PathBuf> {
    if sm.is_virtual(fid) {
        return None;
    }
    let abs = sm.disk_path(fid).or_else(|| work_dir.absolute(Path::new(sm.file_name(fid))).ok())?;
    Some(normalize_path(&abs))
}

fn collect_loaded_files(
    sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
) -> BTreeMap<PathBuf, FileIdentity> {
    let mut out = BTreeMap::new();
    for fid in sm.file_ids() {
        if !sm.is_loaded(fid) {
            continue;
        }
        let Some(path) = normalized_loaded_path(sm, work_dir, fid) else {
            continue;
        };
        let Some(ident) = file_identity_in_sm(sm, fid) else {
            continue;
        };
        out.entry(path).or_insert(ident);
    }
    out
}

fn collect_loaded_bmis(fe: &FrontEnd<'_, '_>) -> BTreeMap<PathBuf, (u64, u128)> {
    let a = fe.args;
    let mut out = BTreeMap::new();
    for bmi in fe.pp.loaded_bmis() {
        let abs = a.work_dir.absolute(&bmi.path).unwrap_or_else(|_| bmi.path.clone());
        let norm = normalize_path(&abs);
        out.insert(norm, (bmi.size, bmi.digest));
    }
    out
}

fn collect_consulted_resources(
    fe: &FrontEnd<'_, '_>,
) -> BTreeMap<PathBuf, (FileIdentity, ConsultedKind, Option<Content>)> {
    let mut out = BTreeMap::new();
    for c in fe.consulted {
        let path = Path::new(&c.path);
        let abs = fe.args.work_dir.absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let norm = normalize_path(&abs);
        let ident = file_identity_of_path(&norm);
        out.insert(norm, (ident, c.kind, c.content));
    }
    out
}

fn collect_timestamp_expansions(fe: &FrontEnd<'_, '_>) -> BTreeMap<PathBuf, Vec<String>> {
    let mut out: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for (fid, spelling) in fe.pp.timestamp_expansions() {
        let path = normalized_loaded_path(fe.sm, &fe.args.work_dir, *fid)
            .unwrap_or_else(|| PathBuf::from(fe.sm.file_name(*fid)));
        let list = out.entry(path).or_default();
        if !list.contains(spelling) {
            list.push(spelling.clone());
            list.sort();
        }
    }
    out
}

/// The text edits and moved declarations describing the transformation from
/// `P` to `P'`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExactPathEdit {
    /// Per-file non-overlapping byte-range text replacements applied to `P` to
    /// form `P'`.
    pub file_edits: Vec<FileEdit>,
    /// Declarations explicitly moved from `P` to a pasted §19 byte range in
    /// `P'`.
    pub moves: Vec<MovedDecl>,
    /// Optional WP-4032 paste floor (`F` in `P`): when `Some(F)`, certifies
    /// that `F` is a valid namespace-scope declaration in `P` and that in `P'`
    /// no pasted token, moved target, or new namespace opening precedes `F`'s
    /// first token (refusing violations with [`ExactPathError::FloorViolation`]).
    pub paste_floor: Option<DeclId>,
}

/// Why [`run_exact_path`] refused to run or failed before producing `P'`.
#[derive(Debug)]
#[non_exhaustive]
pub enum ExactPathError {
    /// `P`'s AST was not parsed with §19 declaration extents enabled
    /// (`FrontEndOptions::decl_extents` / `-fkiln-decl-extents`).
    DeclExtentsDisabled,
    /// `P` was not run with header/embed/module lookup recording enabled
    /// (`FrontEndOptions::record_lookups = true`), so D1 input-drift
    /// verification cannot be performed.
    LookupLogDisabled,
    /// A PCH flag (`-include-pch`, `-Xclang -include-pch`, `-emit-pch`, or a
    /// probed `<h>.pch`/`.gch`) was active and PCH equivalence with the edited
    /// overlay cannot be established (snapshot-prefix loading is a later work
    /// package).
    PchRefused {
        /// The PCH flag or probe that triggered the refusal.
        flag: String,
    },
    /// Two [`FileEdit`] entries refer to the same physical file.
    DuplicateFileEdit {
        /// The duplicated file path.
        path: PathBuf,
    },
    /// A [`TextReplacement`] has `start > end` or `end > file_len`.
    OutOfBoundsReplacement {
        /// The file being edited.
        path: PathBuf,
        /// Start byte offset of the invalid replacement.
        start: u32,
        /// End byte offset of the invalid replacement.
        end: u32,
        /// Byte length of the original file.
        file_len: usize,
    },
    /// Two [`TextReplacement`]s in the same file overlap or target the exact
    /// same empty insertion point.
    OverlappingReplacements {
        /// The file being edited.
        path: PathBuf,
        /// First replacement `[start, end)`.
        first: (u32, u32),
        /// Second replacement `[start, end)`.
        second: (u32, u32),
    },
    /// `P'` was configured differently from `P` (differing `<built-in>`
    /// predefines, `<command line>` defines/includes, target, or language
    /// options).
    ConfigMismatch {
        /// Human-readable description of what differed between `P` and `P'`.
        detail: String,
    },
    /// An unedited source file, edited file (against `P + edit`), consulted
    /// `#embed` resource, or loaded BMI file drifted between `P` and `P'`.
    InputDrift {
        /// Path of the source file, resource, or BMI whose content drifted.
        path: PathBuf,
        /// Human-readable description of the drift.
        detail: String,
    },
    /// A [`MovedDecl`] entry is malformed (out-of-range `DeclId`, duplicate
    /// `DeclId`, empty/inverted/out-of-bounds target range, nonexistent target
    /// file, original extent not removed by an edit, or target range not
    /// inside an inserted replacement span).
    InvalidMove {
        /// The declaration id from `P`.
        decl: DeclId,
        /// Human-readable reason.
        detail: String,
    },
    /// A caller-supplied WP-4032 paste floor (`ExactPathEdit::paste_floor`)
    /// was invalid or violated by a pasted token, moved target, or new
    /// namespace opening preceding the floor's first token.
    FloorViolation(FloorViolation),
    /// Reading an edited file's original bytes or updating the source overlay
    /// failed.
    OverlayIo {
        /// The path involved.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The underlying [`run_front_end`] invocation failed.
    FrontEnd(FrontEndError),
}

impl fmt::Display for ExactPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeclExtentsDisabled => f.write_str(
                "exact-path re-run requires P to be parsed with declaration extents enabled",
            ),
            Self::LookupLogDisabled => f.write_str(
                "exact-path re-run requires P to be parsed with FrontEndOptions::record_lookups enabled",
            ),
            Self::PchRefused { flag } => write!(
                f,
                "exact-path re-run refused '{flag}': PCH equivalence cannot be established"
            ),
            Self::DuplicateFileEdit { path } => {
                write!(f, "duplicate file edit for '{}'", path.display())
            }
            Self::OutOfBoundsReplacement { path, start, end, file_len } => write!(
                f,
                "replacement [{start}, {end}) out of bounds for '{}' ({file_len} bytes)",
                path.display()
            ),
            Self::OverlappingReplacements { path, first, second } => write!(
                f,
                "overlapping replacements [{}, {}) and [{}, {}) in '{}'",
                first.0,
                first.1,
                second.0,
                second.1,
                path.display()
            ),
            Self::ConfigMismatch { detail } => {
                write!(f, "exact-path re-run configuration mismatch between P and P': {detail}")
            }
            Self::InputDrift { path, detail } => {
                write!(f, "exact-path re-run input drift for '{}': {detail}", path.display())
            }
            Self::InvalidMove { decl, detail } => {
                write!(f, "invalid moved declaration {decl:?}: {detail}")
            }
            Self::FloorViolation(v) => write!(f, "paste floor violation: {v}"),
            Self::OverlayIo { path, source } => {
                write!(f, "cannot apply overlay edit for '{}': {source}", path.display())
            }
            Self::FrontEnd(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ExactPathError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FloorViolation(v) => Some(v),
            Self::OverlayIo { source, .. } => Some(source),
            Self::FrontEnd(e) => Some(e),
            _ => None,
        }
    }
}

/// What the [`run_exact_path`] closure sees: the parsed `P'` front-end state
/// alongside the total 1-to-1 [`DeclMap`] from `P` to `P'`.
#[derive(Debug)]
#[non_exhaustive]
pub struct ExactPathUnit<'r, 'sm> {
    /// The parsed `P'` translation unit.
    pub front_end: &'r FrontEnd<'r, 'sm>,
    /// The total 1-to-1 old-to-new declaration map from `P` to `P'`.
    pub decl_map: &'r DeclMap,
}

impl ExactPathUnit<'_, '_> {
    /// Runs plain namespace-qualified lookup of `name` in `P'` namespace
    /// `ns_in_p_prime`, returning `P'` `DeclId`s annotated with `P` pre-images.
    pub fn lookup_ns_qualified(
        &self,
        ns_in_p_prime: DeclId,
        name: DeclName,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.lookup_ns_qualified(self.front_end.ast, ns_in_p_prime, name, kind)
    }

    /// Runs plain namespace-qualified lookup of identifier `name` in `P'`
    /// namespace `ns_in_p_prime`, annotated with `P` pre-images.
    pub fn lookup_ns_qualified_name(
        &self,
        ns_in_p_prime: DeclId,
        name: &str,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.lookup_ns_qualified_name(self.front_end.ast, ns_in_p_prime, name, kind)
    }

    /// Maps `ns_in_p` (a namespace `DeclId` from `P`) through [`Self::decl_map`]
    /// and runs plain namespace-qualified lookup of `name` in `P'`. Returns
    /// `None` if `ns_in_p` is unmapped in `P'`.
    pub fn lookup_ns_qualified_from_p(
        &self,
        ns_in_p: DeclId,
        name: &str,
        kind: NsLookupKind,
    ) -> Option<MappedNsLookupResult> {
        let ns_prime = self.decl_map.get(ns_in_p)?;
        Some(self.lookup_ns_qualified_name(ns_prime, name, kind))
    }

    /// Resolves namespace path `ns_path` from `::` in `P'` and runs plain
    /// namespace-qualified lookup of `name`, annotated with `P` pre-images.
    pub fn lookup_ns_path(
        &self,
        ns_path: &[&str],
        name: &str,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.annotate_lookup(self.front_end.ast.lookup_ns_path(ns_path, name, kind))
    }
}

/// The outcome of [`run_exact_path`]: `P'`'s front-end report and the total
/// [`DeclMap`] from `P` to `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactPathReport<R> {
    /// The underlying `P'` front-end report (closure value, diagnostic counts,
    /// first error, overlay failures).
    pub report: FrontEndReport<R>,
    /// The total 1-to-1 old-to-new declaration map (`None` if `P'` did not
    /// parse, e.g. because of a driver error).
    pub decl_map: Option<DeclMap>,
}

/// Re-parses the edited program `P'` under the exact same TU configuration as
/// `P` using [`Overlay`], unconditionally verifies full configuration
/// equivalence against `p_config` (captured from `P`'s [`FrontEnd`] via
/// [`ExactPathConfig::from_front_end`]), builds the total 1-to-1 [`DeclMap`]
/// from `P` to `P'`, and invokes `f` with [`ExactPathUnit`].
///
/// # Configuration and PCH equivalence
///
/// `P'` runs with the exact `argv0`, `command_line`, `options.environment`,
/// `options.working_directory`, and `options.pch_probe` passed here (with
/// `decl_extents` enabled so `P'` records §19 extents without altering C++
/// language semantics). Before building [`DeclMap`] or invoking `f`,
/// `run_exact_path` verifies that `P'` matches `p_config` in every
/// configuration dimension: expanded `argv` (after `@response` file
/// expansion), driver mode, working directory, realized header-search list,
/// sysroot/toolchain paths, `-fmodule-file` map, environment variables,
/// `<built-in>` predefines, `<command line>` buffer, language standard,
/// target, semantic parser options, and preprocessor options. Any difference
/// returns [`ExactPathError::ConfigMismatch`].
///
/// Any PCH flag (`-include-pch`, `-Xclang -include-pch`, `-emit-pch`, or a
/// probed `<h>.pch`/`.gch`) is refused with [`ExactPathError::PchRefused`]
/// because PCH equivalence cannot be established without snapshot-prefix
/// support.
///
/// # Errors
///
/// Returns [`ExactPathError`] when `P` lacks declaration extents, a PCH flag
/// is refused, any configuration dimension differs between `P` and `P'`, any
/// text replacement or moved declaration is invalid, reading or overlaying an
/// edited file fails, or [`run_front_end`] fails.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "matches run_front_end: options own the caller's base overlay and environment"
)]
pub fn run_exact_path<R: Send>(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    edit: &ExactPathEdit,
    f: impl FnOnce(&ExactPathUnit<'_, '_>) -> R + Send,
) -> Result<ExactPathReport<R>, ExactPathError> {
    if !p_ast.decl_extents.is_on() {
        return Err(ExactPathError::DeclExtentsDisabled);
    }
    if p_config.lookup_log.is_none() {
        return Err(ExactPathError::LookupLogDisabled);
    }

    let base = options.base_work_dir().map_err(ExactPathError::FrontEnd)?;
    let expanded_cl = if options.response_files {
        crate::rsp::expand_checked(command_line, &base)
            .map_err(|e| ExactPathError::FrontEnd(FrontEndError::ResponseFile(e)))?
            .words
    } else {
        command_line.to_vec()
    };

    let args = entry_args(argv0, &expanded_cl, &options.environment, &base);
    if args.pch.xclang_include.is_some() {
        return Err(ExactPathError::PchRefused { flag: "-Xclang -include-pch".to_owned() });
    }
    if args.pch.include.is_some() {
        return Err(ExactPathError::PchRefused { flag: "-include-pch".to_owned() });
    }
    if args.pch.emit {
        return Err(ExactPathError::PchRefused { flag: "-emit-pch".to_owned() });
    }

    let base_overlay = options.overlay.as_deref();
    let mut overlay = base_overlay.cloned().unwrap_or_default();
    let (resolved_edits, edited_meta) =
        apply_file_edits(p_sm, &args.work_dir, base_overlay, &mut overlay, &edit.file_edits)?;

    // Pre-flight check: base overlay must not remove an unedited file that P loaded
    // (catches removing even the main source file before front-end parsing).
    if let Some(base_ov) = base_overlay
        && !base_ov.is_empty()
    {
        let mut cache = DirCache::default();
        for (p_path, p_ident) in &p_config.loaded_files {
            if edited_meta.contains_key(p_ident) {
                continue;
            }
            if matches!(base_ov.resolve(p_path, &mut cache), Resolved::Missing) {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "base overlay removes an unedited file that was loaded in P".to_owned(),
                });
            }
        }
    }

    let resolved_moves =
        resolve_moves(p_ast, p_sm, &args.work_dir, &resolved_edits, &edited_meta, &edit.moves)?;
    // D6: refuse any edit or moved declaration whose removed or inserted text
    // contains or modifies a preprocessing directive.
    check_edit_directives(
        p_ast,
        p_sm,
        &resolved_edits,
        &edited_meta,
        &resolved_moves,
        &edit.file_edits,
    )?;

    if let Some(floor) = edit.paste_floor {
        let floor_edits: Vec<(FileIdentity, PathBuf, &[TextReplacement])> = resolved_edits
            .iter()
            .zip(&edit.file_edits)
            .map(|(re, fe)| (re.file.clone(), fe.path.clone(), re.replacements.as_slice()))
            .collect();
        validate_paste_floor_in_p(p_ast, p_sm, floor, &floor_edits)
            .map_err(ExactPathError::FloorViolation)?;
    }

    let mut p_prime_options = options;
    p_prime_options.response_files = false;
    p_prime_options.decl_extents = true;
    p_prime_options.record_lookups = true;
    p_prime_options.overlay = if overlay.is_empty() { None } else { Some(Arc::new(overlay)) };

    let raw = run_front_end_with_fixed_clock(
        argv0,
        &expanded_cl,
        p_prime_options,
        Some(p_config.fixed_date_time.clone()),
        |fe_prime| {
            check_config_equivalence(p_ast, p_sm, p_config, fe_prime)?;
            check_input_drift(p_sm, p_config, fe_prime, &edited_meta)?;
            validate_moves_in_p_prime(fe_prime.sm, &resolved_moves)?;
            let decl_map = DeclMap::build(
                p_ast,
                p_sm,
                fe_prime.ast,
                fe_prime.sm,
                &resolved_edits,
                &resolved_moves,
            );
            if let Some(floor) = edit.paste_floor {
                validate_paste_floor_in_p_prime(
                    p_ast,
                    p_sm,
                    fe_prime.ast,
                    fe_prime.sm,
                    &decl_map,
                    &resolved_edits,
                    &resolved_moves,
                    floor,
                )
                .map_err(ExactPathError::FloorViolation)?;
            }
            let unit = ExactPathUnit { front_end: fe_prime, decl_map: &decl_map };
            let value = f(&unit);
            Ok::<(R, DeclMap), ExactPathError>((value, decl_map))
        },
    )
    .map_err(ExactPathError::FrontEnd)?;

    if raw.value.is_none()
        && let Some(fe_err) = &raw.first_error
        && fe_err.id == Some(DiagId::drv_front_end_unsupported)
        && fe_err.args.first().map(String::as_str) == Some("-include-pch")
    {
        return Err(ExactPathError::PchRefused { flag: "-include-pch (probed)".to_owned() });
    }

    let (value, decl_map) = match raw.value {
        Some(Ok((v, m))) => (Some(v), Some(m)),
        Some(Err(e)) => return Err(e),
        None => (None, None),
    };
    let report = FrontEndReport {
        value,
        errors: raw.errors,
        warnings: raw.warnings,
        fatal: raw.fatal,
        driver_errors: raw.driver_errors,
        first_error: raw.first_error,
        overlay_failures: raw.overlay_failures,
    };
    Ok(ExactPathReport { report, decl_map })
}

struct EditedFileMeta {
    norm_path: PathBuf,
    edited_bytes: Arc<[u8]>,
    inserted_spans: Vec<(u32, u32)>,
    orig_directives: Vec<(usize, usize)>,
    edited_directives: Vec<(usize, usize)>,
}

/// Scans `bytes` once in `O(N)` and returns sorted half-open byte spans
/// `[hash_pos, logical_eol)` of every C++ preprocessing directive (`#` or
/// digraph `%:` at the start of a logical line), skipping comments (`//`,
/// `/* ... */`), string/raw-string literals, character literals (without
/// misreading C++14 digit separators), and line splices (`\\\n`, `\\\r\n`).
#[allow(clippy::too_many_lines, reason = "lexer-accurate C++ preprocessing directive scanner")]
fn find_pp_directive_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    fn skip_splice(bytes: &[u8], i: &mut usize) -> bool {
        if *i < bytes.len() && bytes[*i] == b'\\' {
            if bytes.get(*i + 1) == Some(&b'\n') {
                *i += 2;
                return true;
            }
            if bytes.get(*i + 1) == Some(&b'\r') && bytes.get(*i + 2) == Some(&b'\n') {
                *i += 3;
                return true;
            }
        }
        false
    }

    fn is_raw_string_start(bytes: &[u8], i: usize) -> bool {
        if bytes.get(i) != Some(&b'R') || bytes.get(i + 1) != Some(&b'"') {
            return false;
        }
        if i == 0 {
            return true;
        }
        let prev = bytes[i - 1];
        if !is_ident_byte(prev) {
            return true;
        }
        // Valid encoding prefixes: u8R", uR", UR", LR" (not preceded by ident).
        if matches!(prev, b'u' | b'U' | b'L') {
            return i == 1 || !is_ident_byte(bytes[i - 2]);
        }
        if prev == b'8' && i >= 2 && bytes[i - 2] == b'u' {
            return i == 2 || !is_ident_byte(bytes[i - 3]);
        }
        false
    }

    let n = bytes.len();
    let mut i = 0usize;
    let mut at_line_start = true;
    let mut in_number = false;
    let mut spans = Vec::new();

    while i < n {
        if skip_splice(bytes, &mut i) {
            continue;
        }
        let b = bytes[i];
        if b == b'\n' {
            i += 1;
            at_line_start = true;
            in_number = false;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r') {
            i += 1;
            in_number = false;
            continue;
        }
        // Line comment: `// ...` (honors line splicing).
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            in_number = false;
            while i < n {
                if skip_splice(bytes, &mut i) {
                    continue;
                }
                if bytes[i] == b'\n' {
                    i += 1;
                    at_line_start = true;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Block comment: `/* ... */` (preserves `at_line_start`!).
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            in_number = false;
            while i < n {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Preprocessing directive at start of logical line: `#` or digraph `%:`.
        if at_line_start && (b == b'#' || (b == b'%' && bytes.get(i + 1) == Some(&b':'))) {
            let dir_start = i;
            i += if b == b'#' { 1 } else { 2 };
            in_number = false;
            while i < n {
                if skip_splice(bytes, &mut i) {
                    continue;
                }
                match bytes[i] {
                    b'\n' => break,
                    b'/' if bytes.get(i + 1) == Some(&b'/') => {
                        i += 2;
                        while i < n {
                            if skip_splice(bytes, &mut i) {
                                continue;
                            }
                            if bytes[i] == b'\n' {
                                break;
                            }
                            i += 1;
                        }
                    }
                    b'/' if bytes.get(i + 1) == Some(&b'*') => {
                        i += 2;
                        while i < n {
                            if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                                i += 2;
                                break;
                            }
                            i += 1;
                        }
                    }
                    b'"' => {
                        i += 1;
                        while i < n {
                            if skip_splice(bytes, &mut i) {
                                continue;
                            }
                            if bytes[i] == b'\\' && i + 1 < n {
                                i += 2;
                                continue;
                            }
                            if bytes[i] == b'"' || bytes[i] == b'\n' {
                                if bytes[i] == b'"' {
                                    i += 1;
                                }
                                break;
                            }
                            i += 1;
                        }
                    }
                    _ => i += 1,
                }
            }
            spans.push((dir_start, i));
            if i < n && bytes[i] == b'\n' {
                i += 1;
            }
            at_line_start = true;
            continue;
        }
        // Raw string literal `R"delim(...)delim"`.
        if is_raw_string_start(bytes, i) {
            at_line_start = false;
            in_number = false;
            let delim_start = i + 2;
            let mut k = delim_start;
            while k < n
                && k - delim_start <= 16
                && bytes[k] != b'('
                && !bytes[k].is_ascii_whitespace()
                && bytes[k] != b'\\'
                && bytes[k] != b')'
            {
                k += 1;
            }
            if k < n && bytes[k] == b'(' {
                let delim = &bytes[delim_start..k];
                i = k + 1;
                while i < n {
                    if bytes[i] == b')'
                        && bytes.get(i + 1..i + 1 + delim.len()) == Some(delim)
                        && bytes.get(i + 1 + delim.len()) == Some(&b'"')
                    {
                        i += 2 + delim.len();
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Normal string literal `"..."`.
        if b == b'"' {
            at_line_start = false;
            in_number = false;
            i += 1;
            while i < n {
                if skip_splice(bytes, &mut i) {
                    continue;
                }
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Character literal `'...'` (excluding C++14 digit separators inside numbers).
        if b == b'\'' && !in_number {
            at_line_start = false;
            i += 1;
            while i < n {
                if skip_splice(bytes, &mut i) {
                    continue;
                }
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\'' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    break;
                }
                i += 1;
            }
            continue;
        }

        if b.is_ascii_digit() && !is_ident_byte(bytes.get(i.wrapping_sub(1)).copied().unwrap_or(0))
        {
            in_number = true;
        } else if in_number && !(b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'\'')
        {
            in_number = false;
        }
        at_line_start = false;
        i += 1;
    }

    spans
}

/// True if half-open byte range `[start, end)` overlaps any sorted directive
/// span in `dirs`.
fn overlaps_any_directive(dirs: &[(usize, usize)], start: usize, end: usize) -> bool {
    if dirs.is_empty() || start >= end {
        return false;
    }
    let idx = dirs.partition_point(|&(_, de)| de <= start);
    idx < dirs.len() && dirs[idx].0 < end
}

/// True if a pure insertion at `pos` lands strictly inside a directive span,
/// or immediately before `#` with trailing non-whitespace text on the same line.
fn insertion_breaks_directive(dirs: &[(usize, usize)], pos: usize, inserted: &str) -> bool {
    if dirs.is_empty() {
        return false;
    }
    let idx = dirs.partition_point(|&(_, de)| de <= pos);
    if idx >= dirs.len() {
        return false;
    }
    let (ds, de) = dirs[idx];
    if ds < pos && pos < de {
        return true;
    }
    if pos == ds {
        let tail = inserted.rsplit_once('\n').map_or(inserted, |(_, t)| t);
        if !tail.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r')) {
            return true;
        }
    }
    false
}

/// D6: verifies that no moved declaration and no removed or inserted text of
/// any replacement contains or modifies a preprocessing directive.
fn check_edit_directives(
    p_ast: &Ast,
    p_sm: &SourceManager,
    resolved_edits: &[ResolvedFileEdit],
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
    resolved_moves: &[ResolvedMove],
    file_edits: &[FileEdit],
) -> Result<(), ExactPathError> {
    // 1. Check explicitly moved declarations first so errors name `m.decl`.
    for m in resolved_moves {
        if let Ok(orig_fr) = p_ast.decl_extents.decl_file_range(m.decl, p_sm)
            && let Some(orig_file) = file_identity_in_sm(p_sm, orig_fr.file)
            && let Some(meta) = edited_meta.get(&orig_file)
            && overlaps_any_directive(
                &meta.orig_directives,
                orig_fr.start as usize,
                orig_fr.end as usize,
            )
        {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: "moved declaration contains a preprocessing directive in P (D6)".to_owned(),
            });
        }
        if let Some(meta) = edited_meta.get(&m.target_file)
            && overlaps_any_directive(
                &meta.edited_directives,
                m.target_start as usize,
                m.target_end as usize,
            )
        {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: "moved declaration contains a preprocessing directive in P' (D6)"
                    .to_owned(),
            });
        }
    }

    // 2. Check every replacement's removed and inserted spans across all edited files.
    for (re, fe) in resolved_edits.iter().zip(file_edits) {
        let Some(meta) = edited_meta.get(&re.file) else {
            continue;
        };
        let mut delta: i64 = 0;
        for r in &re.replacements {
            let rs = r.start as usize;
            let re_end = r.end as usize;
            if rs < re_end {
                if overlaps_any_directive(&meta.orig_directives, rs, re_end) {
                    return Err(ExactPathError::InvalidMove {
                        decl: p_ast.tu,
                        detail: format!(
                            "edit removes or modifies a preprocessing directive in '{}' at [{rs}, {re_end}) (D6)",
                            fe.path.display()
                        ),
                    });
                }
            } else if insertion_breaks_directive(&meta.orig_directives, rs, &r.text) {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    detail: format!(
                        "edit modifies a preprocessing directive line in '{}' at byte {rs} (D6)",
                        fe.path.display()
                    ),
                });
            }
            let new_start = usize::try_from(i64::from(r.start) + delta).unwrap_or(usize::MAX);
            let new_end = new_start.saturating_add(r.text.len());
            if new_start < new_end
                && overlaps_any_directive(&meta.edited_directives, new_start, new_end)
            {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    detail: format!(
                        "edit inserts a preprocessing directive in '{}' at P' [{new_start}, {new_end}) (D6)",
                        fe.path.display()
                    ),
                });
            }
            delta += (r.text.len() as i64) - i64::from(r.end - r.start);
        }
    }

    Ok(())
}

fn compute_inserted_spans(sorted_reps: &[TextReplacement]) -> Vec<(u32, u32)> {
    let mut spans = Vec::with_capacity(sorted_reps.len());
    let mut delta: i64 = 0;
    for r in sorted_reps {
        let new_start = u32::try_from(i64::from(r.start) + delta).unwrap_or(u32::MAX);
        let ins_len = u32::try_from(r.text.len()).unwrap_or(u32::MAX);
        let new_end = new_start.saturating_add(ins_len);
        if ins_len > 0 {
            spans.push((new_start, new_end));
        }
        delta += (r.text.len() as i64) - i64::from(r.end - r.start);
    }
    spans
}

fn apply_file_edits(
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    base_overlay: Option<&Overlay>,
    overlay: &mut Overlay,
    file_edits: &[FileEdit],
) -> Result<(Vec<ResolvedFileEdit>, BTreeMap<FileIdentity, EditedFileMeta>), ExactPathError> {
    let mut resolved_edits: Vec<ResolvedFileEdit> = Vec::with_capacity(file_edits.len());
    let mut edited_meta: BTreeMap<FileIdentity, EditedFileMeta> = BTreeMap::new();
    let mut seen_files: BTreeSet<FileIdentity> = BTreeSet::new();

    for fe in file_edits {
        let abs = work_dir
            .absolute(&fe.path)
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        let norm_path = normalize_path(&abs);
        let ident = file_identity_of_path(&abs);
        if !seen_files.insert(ident.clone()) {
            return Err(ExactPathError::DuplicateFileEdit { path: fe.path.clone() });
        }
        if let Some(base_ov) = base_overlay
            && !base_ov.is_empty()
            && let Some(p_fid) = find_loaded_in_sm(p_sm, &abs, &ident)
        {
            check_base_overlay_matches_p(p_sm, p_fid, base_ov, &abs, &fe.path)?;
        }
        let original_bytes = read_original_bytes(p_sm, overlay, &abs, &ident)
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        let (edited_bytes, sorted_reps) = validate_and_apply_replacements(
            &original_bytes,
            &fe.replacements,
        )
        .map_err(|e| match e {
            EditValidationError::OutOfBounds { start, end, file_len } => {
                ExactPathError::OutOfBoundsReplacement {
                    path: fe.path.clone(),
                    start,
                    end,
                    file_len,
                }
            }
            EditValidationError::Overlapping { first, second } => {
                ExactPathError::OverlappingReplacements { path: fe.path.clone(), first, second }
            }
        })?;
        let orig_directives = find_pp_directive_spans(&original_bytes);
        let edited_directives = find_pp_directive_spans(&edited_bytes);
        let inserted_spans = compute_inserted_spans(&sorted_reps);
        let shared: Arc<[u8]> = Arc::from(edited_bytes);
        overlay
            .write(&abs, Arc::clone(&shared))
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        edited_meta.insert(
            ident.clone(),
            EditedFileMeta {
                norm_path,
                edited_bytes: shared,
                inserted_spans,
                orig_directives,
                edited_directives,
            },
        );
        resolved_edits.push(ResolvedFileEdit { file: ident, replacements: sorted_reps });
    }
    Ok((resolved_edits, edited_meta))
}

fn range_covered_by_replacements(start: u32, end: u32, reps: &[TextReplacement]) -> bool {
    if start >= end {
        return false;
    }
    let mut covered = start;
    for r in reps {
        if r.end <= covered {
            continue;
        }
        if r.start > covered {
            return false;
        }
        if r.end > covered {
            covered = r.end;
            if covered >= end {
                return true;
            }
        }
    }
    covered >= end
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn validate_move_target(
    m: &MovedDecl,
    work_dir: &kiln_source::WorkDir,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<FileIdentity, ExactPathError> {
    let abs = work_dir
        .absolute(&m.target_file)
        .map_err(|source| ExactPathError::OverlayIo { path: m.target_file.clone(), source })?;
    let target_ident = file_identity_of_path(&abs);
    let meta = edited_meta.get(&target_ident).ok_or_else(|| ExactPathError::InvalidMove {
        decl: m.decl,
        detail: format!(
            "target file '{}' was not edited or does not exist in P'",
            m.target_file.display()
        ),
    })?;
    let edited = &meta.edited_bytes;
    let s = m.target_start as usize;
    let e = m.target_end as usize;
    if e > edited.len() {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!(
                "target range [{s}, {e}) exceeds target file length ({} bytes)",
                edited.len()
            ),
        });
    }
    let in_insertion =
        meta.inserted_spans.iter().any(|&(is, ie)| is <= m.target_start && m.target_end <= ie);
    if !in_insertion {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!(
                "target range [{s}, {e}) is not contained within any inserted replacement span in '{}'",
                m.target_file.display()
            ),
        });
    }
    let Ok(edited_str) = std::str::from_utf8(edited) else {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!("target file '{}' is not valid UTF-8", m.target_file.display()),
        });
    };
    if !edited_str.is_char_boundary(s) || !edited_str.is_char_boundary(e) {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!("target range [{s}, {e}) is not on UTF-8 character boundaries"),
        });
    }
    if edited[s].is_ascii_whitespace() || edited[e - 1].is_ascii_whitespace() {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!("target range [{s}, {e}) starts or ends with whitespace"),
        });
    }
    if (s > 0 && is_ident_byte(edited[s - 1]) && is_ident_byte(edited[s]))
        || (e < edited.len() && is_ident_byte(edited[e - 1]) && is_ident_byte(edited[e]))
    {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            detail: format!("target range [{s}, {e}) splits an identifier token"),
        });
    }
    Ok(target_ident)
}

fn resolve_moves(
    p_ast: &Ast,
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    resolved_edits: &[ResolvedFileEdit],
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
    moves: &[MovedDecl],
) -> Result<Vec<ResolvedMove>, ExactPathError> {
    let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
        resolved_edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
    let mut resolved_moves: Vec<ResolvedMove> = Vec::with_capacity(moves.len());
    let mut seen_moved: BTreeSet<DeclId> = BTreeSet::new();
    let max_decl = p_ast.decls.len() as u32;
    for m in moves {
        if m.decl.index() == 0 || m.decl.index() > max_decl {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!("declaration id out of range (1..={max_decl})"),
            });
        }
        if m.target_start >= m.target_end {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!(
                    "empty or inverted target byte range [{}, {})",
                    m.target_start, m.target_end
                ),
            });
        }
        if !seen_moved.insert(m.decl) {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: "duplicate moved declaration entry".to_owned(),
            });
        }

        // 1. Original extent in P must exist and be removed/covered by an edit.
        let orig_fr = p_ast.decl_extents.decl_file_range(m.decl, p_sm).map_err(|e| {
            ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!("original declaration has no contiguous source extent ({e:?})"),
            }
        })?;
        let orig_file =
            file_identity_in_sm(p_sm, orig_fr.file).ok_or_else(|| ExactPathError::InvalidMove {
                decl: m.decl,
                detail: "original declaration resides in a synthetic buffer".to_owned(),
            })?;
        let orig_covered = edit_map
            .get(&orig_file)
            .is_some_and(|reps| range_covered_by_replacements(orig_fr.start, orig_fr.end, reps));
        if !orig_covered {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!(
                    "original extent [{}, {}) was not removed by any edit in file_edits",
                    orig_fr.start, orig_fr.end
                ),
            });
        }

        // 2. Target file & pasted range validation against edited bytes.
        let target_ident = validate_move_target(m, work_dir, edited_meta)?;

        resolved_moves.push(ResolvedMove {
            decl: m.decl,
            target_file: target_ident,
            target_start: m.target_start,
            target_end: m.target_end,
        });
    }
    Ok(resolved_moves)
}

fn validate_moves_in_p_prime(
    pp_sm: &SourceManager,
    moves: &[ResolvedMove],
) -> Result<(), ExactPathError> {
    if moves.is_empty() {
        return Ok(());
    }
    let mut loaded_lens: BTreeMap<FileIdentity, usize> = BTreeMap::new();
    for fid in pp_sm.file_ids() {
        if pp_sm.is_loaded(fid)
            && let Some(ident) = file_identity_in_sm(pp_sm, fid)
        {
            loaded_lens.insert(ident, pp_sm.text(fid).len());
        }
    }
    for m in moves {
        let Some(&len) = loaded_lens.get(&m.target_file) else {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: "target file was not loaded in P'".to_owned(),
            });
        };
        if (m.target_end as usize) > len {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!(
                    "target range [{}, {}) exceeds loaded P' file length ({len} bytes)",
                    m.target_start, m.target_end
                ),
            });
        }
    }
    Ok(())
}

/// Extracts the main `<built-in>` buffer's predefines text and `<command line>`
/// section text, plus any separate virtual `"<command line>"` buffers, from
/// `sm`.
fn predef_and_cmdline_buffers(sm: &SourceManager) -> (Option<&str>, Option<&str>, Vec<&str>) {
    let mut main_builtin: Option<&str> = None;
    let mut extra_cmdline: Vec<&str> = Vec::new();
    for fid in sm.file_ids() {
        if !sm.is_virtual(fid) || !sm.is_loaded(fid) {
            continue;
        }
        match sm.file_name(fid) {
            "<built-in>" if main_builtin.is_none() => {
                main_builtin = Some(sm.text(fid));
            }
            "<command line>" => {
                extra_cmdline.push(sm.text(fid));
            }
            _ => {}
        }
    }
    let (predef, cmdline_section) = match main_builtin {
        Some(text) => match text.split_once("# 1 \"<command line>\" 1\n") {
            Some((pre, cmd)) => (Some(pre), Some(cmd)),
            None => (Some(text), None),
        },
        None => (None, None),
    };
    (predef, cmdline_section, extra_cmdline)
}

fn config_mismatch(detail: impl Into<String>) -> ExactPathError {
    ExactPathError::ConfigMismatch { detail: detail.into() }
}

#[allow(
    clippy::too_many_lines,
    reason = "exhaustive field-by-field configuration equivalence check"
)]
fn check_exact_path_config(
    expected: &ExactPathConfig,
    actual: &ExactPathConfig,
) -> Result<(), ExactPathError> {
    if expected.driver_mode != actual.driver_mode {
        return Err(config_mismatch(format!(
            "driver mode differs (P={:?}, P'={:?})",
            expected.driver_mode, actual.driver_mode
        )));
    }
    if expected.lang != actual.lang {
        return Err(config_mismatch(format!(
            "language standard differs (P={:?}, P'={:?})",
            expected.lang, actual.lang
        )));
    }
    if expected.target != actual.target {
        return Err(config_mismatch(format!(
            "target differs (P={:?}, P'={:?})",
            expected.target.triple, actual.target.triple
        )));
    }
    if expected.work_dir != actual.work_dir {
        return Err(config_mismatch(format!(
            "working directory differs (P='{}', P'='{}')",
            expected.work_dir.display(),
            actual.work_dir.display()
        )));
    }
    if expected.sysroot != actual.sysroot
        || expected.isysroot != actual.isysroot
        || expected.resource_dir != actual.resource_dir
        || expected.gcc_toolchain != actual.gcc_toolchain
        || expected.gcc_install_dir != actual.gcc_install_dir
        || expected.stdlib != actual.stdlib
    {
        return Err(config_mismatch(
            "sysroot, resource-dir, toolchain, or stdlib differs between P and P'",
        ));
    }
    if expected.search_identity != actual.search_identity
        || expected.embed_dirs != actual.embed_dirs
    {
        return Err(config_mismatch("resolved header/embed search list differs between P and P'"));
    }
    if expected.module_files != actual.module_files
        || expected.nameless_module_files != actual.nameless_module_files
        || expected.prebuilt_module_paths != actual.prebuilt_module_paths
        || expected.modules_cache_path != actual.modules_cache_path
        || expected.module_cache != actual.module_cache
    {
        return Err(config_mismatch(
            "module-file map or module-path configuration differs between P and P'",
        ));
    }
    for &name in CONFIG_ENV_VARS {
        if expected.env_vars.get(name) != actual.env_vars.get(name) {
            return Err(config_mismatch(format!(
                "environment variable '{name}' differs between P and P'"
            )));
        }
    }
    if expected.parse != actual.parse {
        return Err(config_mismatch("semantic parser options differ between P and P'"));
    }
    if expected.trigraphs != actual.trigraphs
        || expected.dollars != actual.dollars
        || expected.reproducible_time != actual.reproducible_time
        || expected.macro_prefix_map != actual.macro_prefix_map
        || expected.source_path_style != actual.source_path_style
        || expected.constexpr != actual.constexpr
    {
        return Err(config_mismatch(
            "preprocessor or constexpr configuration options differ between P and P'",
        ));
    }
    if expected.expanded_argv != actual.expanded_argv {
        return Err(config_mismatch("expanded command-line argv differs between P and P'"));
    }
    // Exhaustive field check: every non-drift field of ExactPathConfig is
    // compared above; D1-D5 fields (`lookup_log`, `loaded_files`,
    // `consulted_resources`, `loaded_bmis`, `fixed_date_time`,
    // `timestamp_expansions`) are enforced in `check_input_drift` / clock injection.
    let ExactPathConfig {
        driver_mode: _,
        expanded_argv: _,
        work_dir: _,
        search_identity: _,
        embed_dirs: _,
        sysroot: _,
        isysroot: _,
        resource_dir: _,
        gcc_toolchain: _,
        gcc_install_dir: _,
        stdlib: _,
        module_files: _,
        nameless_module_files: _,
        prebuilt_module_paths: _,
        modules_cache_path: _,
        module_cache: _,
        env_vars: _,
        lang: _,
        target: _,
        parse: _,
        trigraphs: _,
        dollars: _,
        reproducible_time: _,
        macro_prefix_map: _,
        source_path_style: _,
        constexpr: _,
        lookup_log: _,
        loaded_files: _,
        consulted_resources: _,
        loaded_bmis: _,
        fixed_date_time: _,
        timestamp_expansions: _,
    } = expected;
    Ok(())
}

fn check_base_overlay_matches_p(
    p_sm: &SourceManager,
    p_fid: FileId,
    base_overlay: &Overlay,
    abs: &Path,
    display_path: &Path,
) -> Result<(), ExactPathError> {
    let mut cache = DirCache::default();
    let base_bytes = match base_overlay.resolve(abs, &mut cache) {
        Resolved::Disk { replaced: Some(content), .. } | Resolved::Created { content, .. } => {
            content.bytes().map_err(|e| ExactPathError::OverlayIo {
                path: display_path.to_path_buf(),
                source: std::io::Error::other(e),
            })?
        }
        Resolved::Disk { redirected: Some(at), .. } => {
            let v = std::fs::read(at).map_err(|source| ExactPathError::OverlayIo {
                path: display_path.to_path_buf(),
                source,
            })?;
            Arc::from(v)
        }
        Resolved::Missing => {
            return Err(ExactPathError::InputDrift {
                path: display_path.to_path_buf(),
                detail: "base overlay removes an edited file that was loaded in P".to_owned(),
            });
        }
        _ => return Ok(()),
    };
    let matches_text = base_bytes.as_ref() == p_sm.text(p_fid).as_bytes();
    let matches_orig = p_sm.original_bytes(p_fid).as_deref() == Some(base_bytes.as_ref());
    if !matches_text && !matches_orig {
        return Err(ExactPathError::InputDrift {
            path: display_path.to_path_buf(),
            detail: "base overlay modifies edited file differently from P".to_owned(),
        });
    }
    Ok(())
}

#[allow(clippy::too_many_lines, reason = "complete D1-D5 symmetric input-drift verification")]
fn check_input_drift(
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<(), ExactPathError> {
    let edited_paths: BTreeSet<&Path> =
        edited_meta.values().map(|m| m.norm_path.as_path()).collect();

    // D1: LookupLog(P) == LookupLog(P') as normalized sets of (key, result),
    // including misses, `#include`/`#include_next`/`#import`/`__has_include[_next]`/
    // `#embed`/`__has_embed`/absolute/module probes, search list, embed dirs,
    // and dropped directories.
    let Some(old_log) = &p_config.lookup_log else {
        return Err(ExactPathError::LookupLogDisabled);
    };
    let Some(new_log) = fe_prime.lookups else {
        return Err(ExactPathError::LookupLogDisabled);
    };
    if let Some(diff) = old_log.first_difference(new_log) {
        return Err(ExactPathError::InputDrift { path: PathBuf::from("<lookups>"), detail: diff });
    }

    // D2: Loaded source files — symmetric equality by normalized resolved path
    // AND physical identity (`FileIdentity`), plus byte-for-byte text equality
    // (unedited == P; edited == P + edit).
    let mut p_fids_by_path: BTreeMap<PathBuf, FileId> = BTreeMap::new();
    for fid in p_sm.file_ids() {
        if p_sm.is_loaded(fid)
            && let Some(path) = normalized_loaded_path(p_sm, &fe_prime.args.work_dir, fid)
        {
            p_fids_by_path.entry(path).or_insert(fid);
        }
    }
    let n_sm = fe_prime.sm;
    let mut pp_loaded: BTreeMap<PathBuf, (FileIdentity, FileId)> = BTreeMap::new();
    for n_fid in n_sm.file_ids() {
        if !n_sm.is_loaded(n_fid) {
            continue;
        }
        let Some(path) = normalized_loaded_path(n_sm, &fe_prime.args.work_dir, n_fid) else {
            continue;
        };
        let Some(ident) = file_identity_in_sm(n_sm, n_fid) else {
            continue;
        };
        pp_loaded.entry(path).or_insert((ident, n_fid));
    }

    for (p_path, p_ident) in &p_config.loaded_files {
        let Some((pp_ident, n_fid)) = pp_loaded.get(p_path) else {
            return Err(ExactPathError::InputDrift {
                path: p_path.clone(),
                detail: "source file loaded in P was not loaded in P' (D2)".to_owned(),
            });
        };
        let n_text = n_sm.text(*n_fid);
        let edit_entry = edited_meta
            .get(pp_ident)
            .or_else(|| edited_meta.get(p_ident))
            .or_else(|| edited_meta.values().find(|m| m.norm_path == *p_path));
        if let Some(meta) = edit_entry {
            let matches_text = n_text.as_bytes() == meta.edited_bytes.as_ref();
            let matches_orig =
                n_sm.original_bytes(*n_fid).as_deref() == Some(meta.edited_bytes.as_ref());
            if !matches_text && !matches_orig {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "edited file contents in P' differ from P + edit (D2)".to_owned(),
                });
            }
        } else {
            if p_ident != pp_ident {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail:
                        "unedited source file identity (device/inode) changed between P and P' (D2)"
                            .to_owned(),
                });
            }
            if let Some(&p_fid) = p_fids_by_path.get(p_path)
                && n_text != p_sm.text(p_fid)
            {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "unedited file contents changed between P and P' (D2)".to_owned(),
                });
            }
        }
    }
    for pp_path in pp_loaded.keys() {
        if !p_config.loaded_files.contains_key(pp_path) {
            return Err(ExactPathError::InputDrift {
                path: pp_path.clone(),
                detail: "source file loaded in P' was not loaded in P (D2)".to_owned(),
            });
        }
    }

    // D3: Consulted resources (`#embed`, `__has_embed`, non-entered
    // `__has_include` probes) — symmetric equality of set, kind, identity, and
    // content digest (size + 128-bit FNV-1a).
    let pp_consulted = collect_consulted_resources(fe_prime);
    for (p_path, (p_ident, p_kind, p_content)) in &p_config.consulted_resources {
        let Some((pp_ident, pp_kind, pp_content)) = pp_consulted.get(p_path) else {
            return Err(ExactPathError::InputDrift {
                path: p_path.clone(),
                detail: "consulted resource observed in P was not observed in P' (D3)".to_owned(),
            });
        };
        if let Some(meta) = edited_meta
            .get(pp_ident)
            .or_else(|| edited_meta.get(p_ident))
            .or_else(|| edited_meta.values().find(|m| m.norm_path == *p_path))
        {
            let expected = Content::of(&meta.edited_bytes);
            if *pp_content != Some(expected) {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "edited consulted resource in P' differs from P + edit (D3)".to_owned(),
                });
            }
        } else if p_kind != pp_kind || p_ident != pp_ident || p_content != pp_content {
            return Err(ExactPathError::InputDrift {
                path: p_path.clone(),
                detail: "consulted resource changed between P and P' (D3)".to_owned(),
            });
        }
    }
    for pp_path in pp_consulted.keys() {
        if !p_config.consulted_resources.contains_key(pp_path) {
            return Err(ExactPathError::InputDrift {
                path: pp_path.clone(),
                detail: "consulted resource observed in P' was not observed in P (D3)".to_owned(),
            });
        }
    }

    // D4: Module files (`.pcm`) — symmetric equality of loaded BMI set and
    // load-time `(size, digest)` recorded directly from loaded bytes in both runs.
    let pp_bmis = collect_loaded_bmis(fe_prime);
    for (p_path, p_digest) in &p_config.loaded_bmis {
        match pp_bmis.get(p_path) {
            None => {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "module file loaded in P was not loaded in P' (D4)".to_owned(),
                });
            }
            Some(pp_digest) if pp_digest != p_digest => {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail:
                        "BMI file bytes changed between P and P' (load-time digest mismatch, D4)"
                            .to_owned(),
                });
            }
            Some(_) => {}
        }
    }
    for pp_path in pp_bmis.keys() {
        if !p_config.loaded_bmis.contains_key(pp_path) {
            return Err(ExactPathError::InputDrift {
                path: pp_path.clone(),
                detail: "module file loaded in P' was not loaded in P (D4)".to_owned(),
            });
        }
    }

    // D5: Clock — refuse if either run expanded `__TIMESTAMP__` in an edited
    // file, or if an unedited file's `__TIMESTAMP__` expansion drifted.
    let pp_timestamps = collect_timestamp_expansions(fe_prime);
    for path in p_config.timestamp_expansions.keys().chain(pp_timestamps.keys()) {
        if edited_paths.contains(path.as_path()) {
            return Err(ExactPathError::InputDrift {
                path: path.clone(),
                detail: "__TIMESTAMP__ was expanded in an edited file (D5)".to_owned(),
            });
        }
    }
    if p_config.timestamp_expansions != pp_timestamps {
        let diff_path = p_config
            .timestamp_expansions
            .keys()
            .find(|p| p_config.timestamp_expansions.get(*p) != pp_timestamps.get(*p))
            .or_else(|| {
                pp_timestamps.keys().find(|p| !p_config.timestamp_expansions.contains_key(*p))
            })
            .cloned()
            .unwrap_or_else(|| PathBuf::from("<timestamp>"));
        return Err(ExactPathError::InputDrift {
            path: diff_path,
            detail: "__TIMESTAMP__ expansion changed between P and P' (D5)".to_owned(),
        });
    }

    Ok(())
}

fn find_loaded_in_sm(
    p_sm: &SourceManager,
    abs_path: &Path,
    ident: &FileIdentity,
) -> Option<FileId> {
    if let Some(fid) = p_sm.loaded_file(abs_path) {
        return Some(fid);
    }
    p_sm.file_ids()
        .find(|&fid| p_sm.is_loaded(fid) && file_identity_in_sm(p_sm, fid).as_ref() == Some(ident))
}

fn check_config_equivalence(
    old_ast: &Ast,
    old_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
) -> Result<(), ExactPathError> {
    let new_ast = fe_prime.ast;
    let new_sm = fe_prime.sm;

    if old_ast.lang_c != new_ast.lang_c {
        return Err(config_mismatch(format!(
            "language mode differs (P lang_c={}, P' lang_c={})",
            old_ast.lang_c, new_ast.lang_c
        )));
    }
    if old_ast.freestanding != new_ast.freestanding {
        return Err(config_mismatch(format!(
            "freestanding mode differs (P={}, P'={})",
            old_ast.freestanding, new_ast.freestanding
        )));
    }
    if old_ast.contract_semantic != new_ast.contract_semantic {
        return Err(config_mismatch(format!(
            "contract evaluation semantic differs (P={:?}, P'={:?})",
            old_ast.contract_semantic, new_ast.contract_semantic
        )));
    }
    if old_ast.types.target() != new_ast.types.target() {
        return Err(config_mismatch("target builtin type layout differs between P and P'"));
    }
    if old_ast.types.options().noexcept_in_type != new_ast.types.options().noexcept_in_type {
        return Err(config_mismatch(format!(
            "type options (noexcept_in_type) differ (P={}, P'={})",
            old_ast.types.options().noexcept_in_type,
            new_ast.types.options().noexcept_in_type
        )));
    }

    let (old_predef, old_cmd, old_extra_cmd) = predef_and_cmdline_buffers(old_sm);
    let (new_predef, new_cmd, new_extra_cmd) = predef_and_cmdline_buffers(new_sm);
    if old_predef != new_predef {
        return Err(config_mismatch("<built-in> predefines buffer differs between P and P'"));
    }
    if old_cmd != new_cmd || old_extra_cmd != new_extra_cmd {
        return Err(config_mismatch(
            "<command line> buffer (-D/-U/-include/-imacros) differs between P and P'",
        ));
    }

    let actual = ExactPathConfig::from_front_end(fe_prime);
    check_exact_path_config(p_config, &actual)
}

/// Reads the original decoded bytes of `abs_path` against which `P`'s §19
/// byte offsets were computed: first from `p_sm` (if loaded), then from
/// `base_overlay` (if replaced/created there), else from disk.
fn read_original_bytes(
    p_sm: &SourceManager,
    base_overlay: &Overlay,
    abs_path: &Path,
    ident: &FileIdentity,
) -> std::io::Result<Vec<u8>> {
    if let Some(fid) = find_loaded_in_sm(p_sm, abs_path, ident) {
        return Ok(p_sm.text(fid).as_bytes().to_vec());
    }
    if !base_overlay.is_empty() {
        let mut cache = DirCache::default();
        match base_overlay.resolve(abs_path, &mut cache) {
            Resolved::Disk { replaced: Some(content), .. } | Resolved::Created { content, .. } => {
                let bytes = content.bytes().map_err(std::io::Error::other)?;
                return Ok(bytes.to_vec());
            }
            Resolved::Disk { redirected: Some(at), .. } => return std::fs::read(at),
            Resolved::Missing => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "file removed by base overlay",
                ));
            }
            _ => {}
        }
    }
    std::fs::read(abs_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pp_directive_scanner_handles_comments_strings_raw_strings_splices_and_digraphs() {
        // Real directives: `#include`, indented `#define`, comment-prefixed `#pragma`,
        // line-spliced `#define`, and digraph `%:include`.
        let src = concat!(
            "#include <foo>\n",
            "  /* lead */ #pragma once\n",
            "%:define X 1\n",
            "#define MULTI \\\n",
            "    2\n",
            "// #include <in-line-comment>\n",
            "/*\n#include <in-block-comment>\n*/\n",
            "const char* s1 = \"#include <in-str>\";\n",
            "const char* s2 = R\"delim(\n#include <in-raw-str>\n)delim\";\n",
            "int num = 1'000'000;\n",
            "char c = '#';\n",
            "int after = 1; /* mid */ #not_at_line_start\n",
        );
        let spans = find_pp_directive_spans(src.as_bytes());
        let texts: Vec<&str> = spans.iter().map(|&(s, e)| &src[s..e]).collect();
        assert_eq!(
            texts,
            vec!["#include <foo>", "#pragma once", "%:define X 1", "#define MULTI \\\n    2",]
        );
    }
}
