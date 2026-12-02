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
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::Ast;
pub use kiln_ast::exact_map::{
    DeclMap, EditValidationError, FileEdit, FileIdentity, MappedNsLookupEntry,
    MappedNsLookupResult, MovedDecl, NsLookupEntry, NsLookupKind, NsLookupResult, TextReplacement,
    UnmappedReason,
};
use kiln_ast::exact_map::{
    ResolvedFileEdit, ResolvedMove, file_identity_in_sm, file_identity_of_path,
    validate_and_apply_replacements,
};
use kiln_ast::ids::DeclId;
use kiln_ast::names::DeclName;
use kiln_diag::DiagId;
use kiln_parse::ParseOptions;
use kiln_sema::target::Target;
use kiln_source::{DirCache, Overlay, Resolved, SourceManager};

use crate::front_end::{
    FrontEnd, FrontEndError, FrontEndOptions, FrontEndReport, entry_args, run_front_end,
};
use crate::toolchain::LangStd;

/// Thread-safe snapshot of a translation unit's language, target, and semantic
/// parser options, extracted from a parsed [`FrontEnd`] via
/// [`ExactPathConfig::from_front_end`] for full configuration-equivalence
/// verification in [`run_exact_path_with_config`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactPathConfig {
    lang: LangStd,
    target: Target,
    parse: SemanticParseOptions,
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
        }
    }
}

impl ExactPathConfig {
    /// Captures the language standard, target, and semantic parser options of
    /// a parsed front-end unit `fe` (`Send + Sync`, shareable across threads).
    pub fn from_front_end(fe: &FrontEnd<'_, '_>) -> Self {
        Self {
            lang: *fe.lang,
            target: fe.target.clone(),
            parse: SemanticParseOptions::from_parse_options(fe.parse_options),
        }
    }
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
            Self::InvalidMove { decl, detail } => {
                write!(f, "invalid moved declaration {decl:?}: {detail}")
            }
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
/// `P` using [`Overlay`], builds the total 1-to-1 [`DeclMap`] from `P` to `P'`,
/// and invokes `f` with [`ExactPathUnit`].
///
/// # Configuration and PCH equivalence
///
/// `P'` runs with the exact `argv0`, `command_line`, `options.environment`,
/// `options.working_directory`, and `options.pch_probe` passed here (with
/// `decl_extents` enabled so `P'` records §19 extents without altering C++
/// language semantics). Any PCH flag (`-include-pch`, `-Xclang -include-pch`,
/// `-emit-pch`, or a probed `<h>.pch`/`.gch`) is refused with
/// [`ExactPathError::PchRefused`] because PCH equivalence cannot be established
/// without snapshot-prefix support.
///
/// # Errors
///
/// Returns [`ExactPathError`] when `P` lacks declaration extents, a PCH flag
/// is refused, any text replacement or moved declaration is invalid, reading
/// or overlaying an edited file fails, or [`run_front_end`] fails.
#[allow(
    clippy::needless_pass_by_value,
    reason = "matches run_front_end: options own the caller's base overlay and environment"
)]
pub fn run_exact_path<R: Send>(
    p_ast: &Ast,
    p_sm: &SourceManager,
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    edit: &ExactPathEdit,
    f: impl FnOnce(&ExactPathUnit<'_, '_>) -> R + Send,
) -> Result<ExactPathReport<R>, ExactPathError> {
    run_exact_path_inner(p_ast, p_sm, None, argv0, command_line, options, edit, f)
}

/// Like [`run_exact_path`], additionally verifying full language, target, and
/// semantic [`ParseOptions`] equivalence against `p_config` (captured from
/// `P`'s [`FrontEnd`] via [`ExactPathConfig::from_front_end`]).
///
/// # Errors
///
/// Same as [`run_exact_path`], plus [`ExactPathError::ConfigMismatch`] when
/// any option captured in `p_config` differs between `P` and `P'`.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "matches run_front_end: options own the caller's base overlay and environment"
)]
pub fn run_exact_path_with_config<R: Send>(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    edit: &ExactPathEdit,
    f: impl FnOnce(&ExactPathUnit<'_, '_>) -> R + Send,
) -> Result<ExactPathReport<R>, ExactPathError> {
    run_exact_path_inner(p_ast, p_sm, Some(p_config), argv0, command_line, options, edit, f)
}

#[allow(clippy::too_many_arguments)]
fn run_exact_path_inner<R: Send>(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: Option<&ExactPathConfig>,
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

    let mut overlay = options.overlay.as_deref().cloned().unwrap_or_default();
    let (resolved_edits, edited_meta) =
        apply_file_edits(p_sm, &args.work_dir, &mut overlay, &edit.file_edits)?;
    let resolved_moves =
        resolve_moves(p_ast, p_sm, &args.work_dir, &resolved_edits, &edited_meta, &edit.moves)?;

    let mut p_prime_options = options;
    p_prime_options.response_files = false;
    p_prime_options.decl_extents = true;
    p_prime_options.overlay = if overlay.is_empty() { None } else { Some(Arc::new(overlay)) };

    let raw = run_front_end(argv0, &expanded_cl, p_prime_options, |fe_prime| {
        check_config_equivalence(p_ast, p_sm, p_config, fe_prime)?;
        validate_moves_in_p_prime(fe_prime.sm, &resolved_moves)?;
        let decl_map = DeclMap::build(
            p_ast,
            p_sm,
            fe_prime.ast,
            fe_prime.sm,
            &resolved_edits,
            &resolved_moves,
        );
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

fn check_config_equivalence(
    old_ast: &Ast,
    old_sm: &SourceManager,
    p_config: Option<&ExactPathConfig>,
    fe_prime: &FrontEnd<'_, '_>,
) -> Result<(), ExactPathError> {
    let new_ast = fe_prime.ast;
    let new_sm = fe_prime.sm;

    if old_ast.lang_c != new_ast.lang_c {
        return Err(ExactPathError::ConfigMismatch {
            detail: format!(
                "language mode differs (P lang_c={}, P' lang_c={})",
                old_ast.lang_c, new_ast.lang_c
            ),
        });
    }
    if old_ast.freestanding != new_ast.freestanding {
        return Err(ExactPathError::ConfigMismatch {
            detail: format!(
                "freestanding mode differs (P={}, P'={})",
                old_ast.freestanding, new_ast.freestanding
            ),
        });
    }
    if old_ast.contract_semantic != new_ast.contract_semantic {
        return Err(ExactPathError::ConfigMismatch {
            detail: format!(
                "contract evaluation semantic differs (P={:?}, P'={:?})",
                old_ast.contract_semantic, new_ast.contract_semantic
            ),
        });
    }
    if old_ast.types.target() != new_ast.types.target() {
        return Err(ExactPathError::ConfigMismatch {
            detail: "target builtin type layout differs between P and P'".to_owned(),
        });
    }
    if old_ast.types.options().noexcept_in_type != new_ast.types.options().noexcept_in_type {
        return Err(ExactPathError::ConfigMismatch {
            detail: format!(
                "type options (noexcept_in_type) differ (P={}, P'={})",
                old_ast.types.options().noexcept_in_type,
                new_ast.types.options().noexcept_in_type
            ),
        });
    }

    let (old_predef, old_cmd, old_extra_cmd) = predef_and_cmdline_buffers(old_sm);
    let (new_predef, new_cmd, new_extra_cmd) = predef_and_cmdline_buffers(new_sm);
    if old_predef != new_predef {
        return Err(ExactPathError::ConfigMismatch {
            detail: "<built-in> predefines buffer differs between P and P'".to_owned(),
        });
    }
    if old_cmd != new_cmd || old_extra_cmd != new_extra_cmd {
        return Err(ExactPathError::ConfigMismatch {
            detail: "<command line> buffer (-D/-U/-include/-imacros) differs between P and P'"
                .to_owned(),
        });
    }

    if let Some(expected) = p_config {
        let actual = ExactPathConfig::from_front_end(fe_prime);
        if expected.lang != actual.lang {
            return Err(ExactPathError::ConfigMismatch {
                detail: format!(
                    "language standard differs (P={:?}, P'={:?})",
                    expected.lang, actual.lang
                ),
            });
        }
        if expected.target != actual.target {
            return Err(ExactPathError::ConfigMismatch {
                detail: format!(
                    "target differs (P={:?}, P'={:?})",
                    expected.target.triple, actual.target.triple
                ),
            });
        }
        if expected.parse != actual.parse {
            return Err(ExactPathError::ConfigMismatch {
                detail: "semantic parser options differ between P and P'".to_owned(),
            });
        }
    }

    Ok(())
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
    if let Some(fid) = p_sm.loaded_file(abs_path) {
        return Ok(p_sm.text(fid).as_bytes().to_vec());
    }
    for fid in p_sm.file_ids() {
        if p_sm.is_loaded(fid) && file_identity_in_sm(p_sm, fid).as_ref() == Some(ident) {
            return Ok(p_sm.text(fid).as_bytes().to_vec());
        }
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
