//! Exact-path front-end re-run on an edited program `P'` (spec/driver.md
//! "Exact-path edited re-run", spec/ast.md §4.3.1–§4.3.2, WP-3994).
//!
//! When a view lookup refuses a query, a tooling client applies the text edit
//! for real through Kiln's source [`Overlay`], re-runs Kiln's front end on
//! `P'` under the exact same TU configuration, constructs a total 1-to-1
//! old-to-new declaration map ([`DeclMap`]) from `P` to `P'`, and runs Kiln's
//! plain namespace-qualified lookup on `P'` returning `P'` `DeclId`s annotated
//! with their `P` pre-images.
//!
//! Parallel-safe, deterministic, and bounded: zero global mutable state; every
//! `P'` AST, source manager, preprocessor, and evaluator is dropped when
//! [`run_exact_path`] returns, and [`DeclMap`] is reclaimed when dropped.
#![warn(missing_docs)]

use std::collections::BTreeSet;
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
use kiln_source::{DirCache, Overlay, Resolved, SourceManager};

use crate::front_end::{
    FrontEnd, FrontEndError, FrontEndOptions, FrontEndReport, entry_args, run_front_end,
};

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
    /// A [`MovedDecl`] entry is malformed (out-of-range `DeclId`, inverted
    /// target byte range, or duplicate `DeclId`).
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
    let resolved_edits = apply_file_edits(p_sm, &args.work_dir, &mut overlay, &edit.file_edits)?;
    let resolved_moves = resolve_moves(p_ast, &args.work_dir, &edit.moves)?;

    let mut p_prime_options = options;
    p_prime_options.response_files = false;
    p_prime_options.decl_extents = true;
    p_prime_options.overlay = if overlay.is_empty() { None } else { Some(Arc::new(overlay)) };

    let raw = run_front_end(argv0, &expanded_cl, p_prime_options, |fe_prime| {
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
        (value, decl_map)
    })
    .map_err(ExactPathError::FrontEnd)?;

    if raw.value.is_none()
        && let Some(fe_err) = &raw.first_error
        && fe_err.id == Some(DiagId::drv_front_end_unsupported)
        && fe_err.message.contains("-include-pch")
    {
        return Err(ExactPathError::PchRefused { flag: "-include-pch (probed)".to_owned() });
    }

    let (value, decl_map) = match raw.value {
        Some((v, m)) => (Some(v), Some(m)),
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

fn apply_file_edits(
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    overlay: &mut Overlay,
    file_edits: &[FileEdit],
) -> Result<Vec<ResolvedFileEdit>, ExactPathError> {
    let mut resolved_edits: Vec<ResolvedFileEdit> = Vec::with_capacity(file_edits.len());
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
        overlay
            .write(&abs, Arc::from(edited_bytes))
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        resolved_edits.push(ResolvedFileEdit { file: ident, replacements: sorted_reps });
    }
    Ok(resolved_edits)
}

fn resolve_moves(
    p_ast: &Ast,
    work_dir: &kiln_source::WorkDir,
    moves: &[MovedDecl],
) -> Result<Vec<ResolvedMove>, ExactPathError> {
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
        if m.target_start > m.target_end {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                detail: format!(
                    "inverted target byte range [{}, {})",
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
        let abs = work_dir
            .absolute(&m.target_file)
            .map_err(|source| ExactPathError::OverlayIo { path: m.target_file.clone(), source })?;
        let target_ident = file_identity_of_path(&abs);
        resolved_moves.push(ResolvedMove {
            decl: m.decl,
            target_file: target_ident,
            target_start: m.target_start,
            target_end: m.target_end,
        });
    }
    Ok(resolved_moves)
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
