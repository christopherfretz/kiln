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
    ResolvedFileEdit, ResolvedMove, file_identity_in_sm, file_identity_of_path,
    validate_and_apply_replacements, validate_paste_floor_in_p, validate_paste_floor_in_p_prime,
};
use kiln_ast::ids::DeclId;
use kiln_ast::names::DeclName;
use kiln_diag::DiagId;
use kiln_parse::ParseOptions;
use kiln_sema::target::Target;
use kiln_source::{DirCache, FileId, Overlay, Resolved, SourceManager, SourcePathStyle};

use crate::args::DriverMode;
use crate::constexpr_opts::ConstexprOpts;
use crate::front_end::{
    Content, FrontEnd, FrontEndError, FrontEndOptions, FrontEndReport, entry_args, run_front_end,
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
    /// Content digests (`size`, 128-bit FNV-1a) of every BMI file configured or
    /// loaded during `P`, keyed by normalized absolute path (checked as
    /// [`ExactPathError::InputDrift`] rather than configuration mismatch).
    bmi_contents: BTreeMap<PathBuf, Option<Content>>,
    /// Content digests of consulted resources (`#embed`, probed files) with
    /// known content in `P`, keyed by physical/logical [`FileIdentity`].
    consulted_contents: BTreeMap<FileIdentity, Content>,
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
            bmi_contents: collect_bmi_contents(fe),
            consulted_contents: collect_consulted_contents(fe),
        }
    }
}

fn collect_bmi_contents(fe: &FrontEnd<'_, '_>) -> BTreeMap<PathBuf, Option<Content>> {
    let a = fe.args;
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    for p in fe.pp.loaded_bmi_files() {
        let abs = a.work_dir.absolute(p).unwrap_or_else(|_| p.clone());
        paths.insert(kiln_ast::exact_map::normalize_path(&abs));
    }
    for (_, p) in &a.module_files {
        let resolved = a.fs_path(p);
        let abs = a.work_dir.absolute(&resolved).unwrap_or_else(|_| resolved.into_owned());
        paths.insert(kiln_ast::exact_map::normalize_path(&abs));
    }
    for p in &a.nameless_module_files {
        let resolved = a.fs_path(p);
        let abs = a.work_dir.absolute(&resolved).unwrap_or_else(|_| resolved.into_owned());
        paths.insert(kiln_ast::exact_map::normalize_path(&abs));
    }
    let mut out = BTreeMap::new();
    for p in paths {
        let content = std::fs::read(&p).ok().map(|bytes| Content::of(&bytes));
        out.insert(p, content);
    }
    out
}

fn collect_consulted_contents(fe: &FrontEnd<'_, '_>) -> BTreeMap<FileIdentity, Content> {
    let mut out = BTreeMap::new();
    for c in fe.consulted {
        if let Some(content) = c.content {
            let path = Path::new(&c.path);
            let abs = fe.args.work_dir.absolute(path).unwrap_or_else(|_| path.to_path_buf());
            let ident = file_identity_of_path(&abs);
            out.insert(ident, content);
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

    for (path, p_content) in &p_config.bmi_contents {
        let cur = std::fs::read(path).ok().map(|bytes| Content::of(&bytes));
        if &cur != p_content {
            return Err(ExactPathError::InputDrift {
                path: path.clone(),
                detail: "BMI file contents changed between P and P'".to_owned(),
            });
        }
    }

    let base_overlay = options.overlay.as_deref();
    let mut overlay = base_overlay.cloned().unwrap_or_default();
    let (resolved_edits, edited_meta) =
        apply_file_edits(p_sm, &args.work_dir, base_overlay, &mut overlay, &edit.file_edits)?;
    let resolved_moves =
        resolve_moves(p_ast, p_sm, &args.work_dir, &resolved_edits, &edited_meta, &edit.moves)?;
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
    p_prime_options.overlay = if overlay.is_empty() { None } else { Some(Arc::new(overlay)) };

    let raw = run_front_end(argv0, &expanded_cl, p_prime_options, |fe_prime| {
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
    })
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
    edited_bytes: Arc<[u8]>,
    inserted_spans: Vec<(u32, u32)>,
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
        let inserted_spans = compute_inserted_spans(&sorted_reps);
        let shared: Arc<[u8]> = Arc::from(edited_bytes);
        overlay
            .write(&abs, Arc::clone(&shared))
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        edited_meta.insert(ident.clone(), EditedFileMeta { edited_bytes: shared, inserted_spans });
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
    // compared above; `bmi_contents` and `consulted_contents` are checked as
    // `ExactPathError::InputDrift` in `check_input_drift`.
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
        bmi_contents: _,
        consulted_contents: _,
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

fn check_input_drift(
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<(), ExactPathError> {
    // 1. Loaded / configured BMI file contents must not have drifted between P and P'.
    let actual_bmis = collect_bmi_contents(fe_prime);
    for (path, p_content) in &p_config.bmi_contents {
        if let Some(a_content) = actual_bmis.get(path)
            && a_content != p_content
        {
            return Err(ExactPathError::InputDrift {
                path: path.clone(),
                detail: "BMI file contents changed between P and P'".to_owned(),
            });
        }
    }

    // 2. Every non-synthetic source file loaded in P' must match P + edit
    //    (edited files byte-for-byte against edited_bytes; unedited files
    //    byte-for-byte against P's loaded text).
    let mut p_loaded: BTreeMap<FileIdentity, FileId> = BTreeMap::new();
    for fid in p_sm.file_ids() {
        if p_sm.is_loaded(fid)
            && let Some(ident) = file_identity_in_sm(p_sm, fid)
        {
            p_loaded.entry(ident).or_insert(fid);
        }
    }
    let n_sm = fe_prime.sm;
    for n_fid in n_sm.file_ids() {
        if !n_sm.is_loaded(n_fid) {
            continue;
        }
        let Some(ident) = file_identity_in_sm(n_sm, n_fid) else {
            continue;
        };
        let n_text = n_sm.text(n_fid);
        let display_path =
            n_sm.disk_path(n_fid).unwrap_or_else(|| PathBuf::from(n_sm.file_name(n_fid)));
        if let Some(meta) = edited_meta.get(&ident) {
            let matches_text = n_text.as_bytes() == meta.edited_bytes.as_ref();
            let matches_orig =
                n_sm.original_bytes(n_fid).as_deref() == Some(meta.edited_bytes.as_ref());
            if !matches_text && !matches_orig {
                return Err(ExactPathError::InputDrift {
                    path: display_path,
                    detail: "edited file contents in P' differ from P + edit".to_owned(),
                });
            }
        } else if let Some(&p_fid) = p_loaded.get(&ident)
            && n_text != p_sm.text(p_fid)
        {
            return Err(ExactPathError::InputDrift {
                path: display_path,
                detail: "unedited file contents changed between P and P'".to_owned(),
            });
        }
    }

    // 3. Consulted resources (`#embed`, probed files) present in both P and P'
    //    that are not in `file_edits` must have identical contents.
    for c in fe_prime.consulted {
        let Some(pp_content) = c.content else { continue };
        let path = Path::new(&c.path);
        let abs = fe_prime.args.work_dir.absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let ident = file_identity_of_path(&abs);
        if edited_meta.contains_key(&ident) {
            continue;
        }
        if let Some(&p_content) = p_config.consulted_contents.get(&ident)
            && p_content != pp_content
        {
            return Err(ExactPathError::InputDrift {
                path: PathBuf::from(&c.path),
                detail: "consulted resource contents changed between P and P'".to_owned(),
            });
        }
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
