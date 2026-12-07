//! Total old-to-new declaration map [`DeclMap`] and pre-image lookup
//! annotation for exact-path re-parsing of edited translation units
//! (spec/ast.md §4.3.3, WP-3994).
//!
//! Construction follows the **propose-then-certify** architecture:
//! 1. Purely structural proposers (Passes 0, 1A, 1B, 1C, 2) build a functional
//!    candidate relation `C` from shifted byte extents, byte equality, kinds,
//!    portable names, inclusion ordinals, and implicit owner/role rules without
//!    consulting semantic equivalence.
//! 2. A single monotone certifier refines `R := C` to the greatest relation
//!    satisfying Invariant I (`I-anchor`, `I-owner`, `I-sig`, and stratified
//!    `I-entity`), certifying every surviving pair against the exact final
//!    relation returned.
//!
//! Plain namespace-qualified lookup and its ambiguity classification live in
//! [`crate::lookup`] (spec/ast.md §4.3.2); this module re-exports
//! [`NsLookupKind`], [`NsLookupEntry`], and [`NsLookupResult`] and owns only
//! `DeclMap` construction, floor validation, invariant verification, and
//! pre-image annotation.
//!
//! Zero global mutable state; every output collection uses deterministic
//! `DeclId` ordering (`BTreeMap` / sorted `Vec`).
#![warn(missing_docs)]

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::path::{Component, Path, PathBuf};

use kiln_source::{FileId, Loc, SourceManager};

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, EnumData, TemplLinkKind, VarEvalState};
use crate::decl_extents::{DeclExtent, FileRangeError};
use crate::diag_names::DiagNames;
use crate::exact_map_equiv::{
    SigCheck, TypeMemoSlot, certify_arg_list_pair, certify_const_value_pair, certify_decl_pair,
    certify_decl_pair_with_ref, certify_merged_namespace_pair,
    certify_merged_var_array_completion_pair, certify_opt_storage_type_layout_stable,
    certify_record_layout_stable, is_predeclared_abi_record,
};
use crate::expr::ExprKind;
use crate::ids::{ConstValueId, DeclId, ExprId, RawId};
pub use crate::lookup::{LookupKind as NsLookupKind, NsLookupEntry, NsLookupResult};
use crate::names::{DeclName, DeclNameView, OverloadedOperator};
use crate::templates::SpecKind;
use crate::types::{PrintOptions, print_type};
use crate::types::{TypeNames, TypeView};

// ---------------------------------------------------------------------------
// §4.3.3 Exact-path edits, closed UnmappedReason, FloorViolation, DeclMap
// ---------------------------------------------------------------------------

/// One half-open byte-range replacement `[start, end) -> text` in a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextReplacement {
    /// Start byte offset in the original file (inclusive).
    pub start: u32,
    /// End byte offset in the original file (exclusive; `start <= end`).
    pub end: u32,
    /// Replacement UTF-8 text (empty for a pure deletion).
    pub text: String,
}

impl TextReplacement {
    /// Creates a replacement of `[start, end)` with `text`.
    pub fn new(start: u32, end: u32, text: impl Into<String>) -> Self {
        Self { start, end, text: text.into() }
    }

    /// Creates a pure insertion of `text` at byte offset `at`.
    pub fn insert(at: u32, text: impl Into<String>) -> Self {
        Self { start: at, end: at, text: text.into() }
    }

    /// Creates a pure deletion of `[start, end)`.
    pub fn delete(start: u32, end: u32) -> Self {
        Self { start, end, text: String::new() }
    }
}

/// All text replacements applied to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
    /// Path to the edited file (resolved against the TU's working directory if
    /// relative).
    pub path: PathBuf,
    /// Non-overlapping byte-range replacements in the original file.
    pub replacements: Vec<TextReplacement>,
}

/// One declaration moved from `P` to a pasted byte range in `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedDecl {
    /// The declaration's id in `P`.
    pub decl: DeclId,
    /// Path of the destination file in `P'` (resolved against the TU's working
    /// directory if relative).
    pub target_file: PathBuf,
    /// Start byte offset of the pasted declaration's §19 extent in `P'` (inclusive).
    pub target_start: u32,
    /// End byte offset of the pasted declaration's §19 extent in `P'` (exclusive).
    pub target_end: u32,
}

/// Validation failure when checking or applying [`TextReplacement`]s to a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditValidationError {
    /// `start > end` or `end > file_len`.
    OutOfBounds {
        /// Start offset.
        start: u32,
        /// End offset.
        end: u32,
        /// Length of the original file in bytes.
        file_len: usize,
    },
    /// Two replacements overlap or two empty insertions target the exact same
    /// byte offset.
    Overlapping {
        /// First replacement `[start, end)`.
        first: (u32, u32),
        /// Second replacement `[start, end)`.
        second: (u32, u32),
    },
}

impl fmt::Display for EditValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { start, end, file_len } => write!(
                f,
                "replacement [{start}, {end}) is out of bounds for file of length {file_len}"
            ),
            Self::Overlapping { first, second } => write!(
                f,
                "overlapping replacements [{}, {}) and [{}, {})",
                first.0, first.1, second.0, second.1
            ),
        }
    }
}

impl std::error::Error for EditValidationError {}

/// Validates `replacements` against `original` (checking bounds and
/// non-overlap without panicking) and returns `(edited_bytes, sorted_replacements)`.
///
/// Adjacent half-open replacements (`prev.end == next.start` with at least one
/// non-empty) are permitted; two zero-length insertions at the exact same
/// offset are rejected as [`EditValidationError::Overlapping`].
pub fn validate_and_apply_replacements(
    original: &[u8],
    replacements: &[TextReplacement],
) -> Result<(Vec<u8>, Vec<TextReplacement>), EditValidationError> {
    let len = original.len();
    for r in replacements {
        if r.start > r.end || (r.end as usize) > len {
            return Err(EditValidationError::OutOfBounds {
                start: r.start,
                end: r.end,
                file_len: len,
            });
        }
    }
    let mut sorted = replacements.to_vec();
    sorted.sort_by_key(|r| (r.start, r.end));
    for w in sorted.windows(2) {
        let a = &w[0];
        let b = &w[1];
        if a.end > b.start || (a.start == b.start && a.end == b.end) {
            return Err(EditValidationError::Overlapping {
                first: (a.start, a.end),
                second: (b.start, b.end),
            });
        }
    }
    let mut out = Vec::with_capacity(len);
    let mut cursor = 0usize;
    for r in &sorted {
        out.extend_from_slice(&original[cursor..r.start as usize]);
        out.extend_from_slice(r.text.as_bytes());
        cursor = r.end as usize;
    }
    out.extend_from_slice(&original[cursor..]);
    Ok((out, sorted))
}

/// Physical/logical file identity comparable across two separate
/// [`SourceManager`] instances (`P` and `P'`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileIdentity {
    /// Device and inode number of a regular file on disk (Unix).
    Disk(u64, u64),
    /// Lexically normalized absolute path (overlay-created files or non-Unix).
    Path(PathBuf),
    /// Non-synthetic virtual buffer name.
    Virtual(String),
}

/// Lexically normalizes a path (collapsing `.` and non-leading `..`) without
/// touching the filesystem.
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_) | Component::ParentDir)
                ) {
                    out.pop();
                } else if !path.is_absolute() {
                    out.push(c);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Converts a load-time [`kiln_source::LoadedFileKey`] captured by
/// [`SourceManager`] into a [`FileIdentity`].
pub fn file_identity_from_loaded_key(key: kiln_source::LoadedFileKey) -> FileIdentity {
    match key {
        kiln_source::LoadedFileKey::Disk(dev, ino) => FileIdentity::Disk(dev, ino),
        kiln_source::LoadedFileKey::Canonical(p) => FileIdentity::Path(p),
        kiln_source::LoadedFileKey::OverlayCreated(s) => {
            FileIdentity::Virtual(format!("overlay:{s}"))
        }
    }
}

/// Computes the [`FileIdentity`] of an absolute (or working-directory-resolved)
/// filesystem path without collapsing `..` across symlinks prior to `stat`.
pub fn file_identity_of_path(path: &Path) -> FileIdentity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = std::fs::metadata(path) {
            return FileIdentity::Disk(meta.dev(), meta.ino());
        }
        FileIdentity::Path(normalize_path(path))
    }
    #[cfg(not(unix))]
    {
        FileIdentity::Path(std::fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path)))
    }
}

/// Computes the [`FileIdentity`] of a loaded buffer `file` in `sm`, or `None`
/// for synthetic buffers (`<built-in>`, `<command line>`, `<scratch space>`).
/// Prefers `sm`'s load-time [`kiln_source::LoadedFileKey`] so symlink targets
/// and overlay-created files are never collapsed lexically.
#[expect(clippy::disallowed_methods, reason = "position: exact-path file identity")]
pub fn file_identity_in_sm(sm: &SourceManager, file: FileId) -> Option<FileIdentity> {
    if let Some(key) = sm.loaded_file_key(file) {
        return Some(file_identity_from_loaded_key(key));
    }
    if let Some(p) = sm.disk_path(file) {
        return Some(file_identity_of_path(&p));
    }
    let name = sm.file_name(file);
    if matches!(name, "<built-in>" | "<command line>" | "<scratch space>" | "") {
        return None;
    }
    Some(FileIdentity::Virtual(name.to_owned()))
}

/// Why a caller-supplied WP-4032 paste floor (`paste_floor: Some(F)`) was
/// violated by the edit or the real `P'` (spec/ast.md §4.3.3).
///
/// Closed enum: every floor refusal names the exact condition violated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FloorViolation {
    /// The floor declaration `floor` is invalid in `P` (out of range, implicit,
    /// template specialization/instantiation, not at namespace scope, or lacks
    /// a contiguous non-macro source extent).
    InvalidFloor {
        /// The floor declaration id in `P`.
        floor: DeclId,
        /// Human-readable explanation.
        detail: String,
    },
    /// A pasted non-whitespace/non-comment token in an edited file precedes
    /// `floor`'s first token in translation-unit source order.
    PastedTokenBeforeFloor {
        /// The floor declaration id in `P`.
        floor: DeclId,
        /// File containing the pasted token.
        file: PathBuf,
        /// Byte offset of the offending replacement in that file.
        offset: u32,
    },
    /// An explicit [`MovedDecl`]'s pasted target range precedes `floor`'s first
    /// token in `P'`.
    MovedDeclBeforeFloor {
        /// The floor declaration id in `P`.
        floor: DeclId,
        /// The moved declaration id in `P`.
        decl: DeclId,
    },
    /// An opening of a new namespace in `P'` (absent from `P` at the
    /// corresponding unedited/shifted location) precedes `floor`'s first token
    /// in `P'`.
    NewNamespaceBeforeFloor {
        /// The floor declaration id in `P`.
        floor: DeclId,
        /// The offending new namespace opening in `P'`.
        namespace: DeclId,
    },
    /// The floor declaration `floor` could not be uniquely located intact in
    /// `P'` (for example, its header or inclusion instance was dropped, or it
    /// was removed or replaced), so WP-4032 condition (d) fails closed.
    FloorUnlocated {
        /// The floor declaration id in `P`.
        floor: DeclId,
    },
    /// An edit touched, replaced, or modified `floor`'s §19 extent (including
    /// an insertion at `floor`'s first byte), violating WP-4032 condition (d).
    FloorModified {
        /// The floor declaration id in `P`.
        floor: DeclId,
        /// File containing the offending edit.
        file: PathBuf,
        /// Byte offset of the offending edit in that file.
        offset: u32,
    },
}

impl fmt::Display for FloorViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFloor { floor, detail } => {
                write!(f, "invalid paste floor {floor:?}: {detail}")
            }
            Self::PastedTokenBeforeFloor { floor, file, offset } => write!(
                f,
                "pasted token at '{}':{} precedes paste floor {floor:?}",
                file.display(),
                offset
            ),
            Self::MovedDeclBeforeFloor { floor, decl } => {
                write!(f, "moved declaration {decl:?} target precedes paste floor {floor:?}")
            }
            Self::NewNamespaceBeforeFloor { floor, namespace } => {
                write!(
                    f,
                    "new namespace opening {namespace:?} in P' precedes paste floor {floor:?}"
                )
            }
            Self::FloorUnlocated { floor } => {
                write!(f, "paste floor {floor:?} could not be uniquely located in P'")
            }
            Self::FloorModified { floor, file, offset } => {
                write!(
                    f,
                    "edit at '{}':{} touches or modifies paste floor {floor:?}",
                    file.display(),
                    offset
                )
            }
        }
    }
}

impl std::error::Error for FloorViolation {}

/// Closed classification of which semantic channel caused a declaration in
/// `P` to be evicted as [`UnmappedReason::ReferentUnmapped`]
/// (spec/ast.md §4.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferentReadKind {
    /// Declared interface (Tier-1 signature, type, or template argument)
    /// referenced an unmapped entity.
    Signature,
    /// Constant-expression evaluation (`with_oven`) or stored constant value
    /// (`Var` / `EnumConstant`) differed between `P` and `P'`.
    ConstantValue,
    /// Record or declaration layout query (`sizeof`, `alignof`, `offsetof`,
    /// `__datasizeof`, layout-sensitive type trait, or `R-record` structural
    /// class layout) differed between `P` and `P'`.
    Layout,
    /// Concept/constraint satisfaction or `requires`-expression evaluation
    /// differed between `P` and `P'`.
    AccessOrSatisfaction,
}

impl ReferentReadKind {
    /// Stable short spelling for deterministic serialization and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Signature => "Signature",
            Self::ConstantValue => "ConstantValue",
            Self::Layout => "Layout",
            Self::AccessOrSatisfaction => "AccessOrSatisfaction",
        }
    }
}

impl fmt::Display for ReferentReadKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which declaration in `P` explains an [`UnmappedReason::ReferentUnmapped`]
/// eviction, when Stage D attribution identifies one (spec/ast.md §4.3.3).
///
/// Attribution is purely explanatory and NEVER decides whether a declaration
/// is mapped. [`Self::Unattributed`] always means the declaration is NOT
/// mapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnmappedReferent {
    /// A specific unmapped or evicted declaration in `P`.
    Decl(DeclId),
    /// No single referent declaration in `P` was attributed (for example, an
    /// answer changed through an indirect call or reflection query without a
    /// direct attribution hint). The declaration remains unmapped.
    Unattributed,
}

impl fmt::Display for UnmappedReferent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Decl(d) => write!(f, "decl={}", d.index()),
            Self::Unattributed => f.write_str("unattributed"),
        }
    }
}

/// Mixes one `u64` word into a deterministic 128-bit running digest (two
/// independent 64-bit SplitMix/FNV-avalanche lanes). `0` is reserved for
/// "no answers recorded"; any non-empty stream produces a non-zero digest.
#[inline]
fn mix_digest_u64(digest: &mut u128, word: u64) {
    let (mut lo, mut hi) = if *digest == 0 {
        (0x9e37_79b9_7f4a_7c15_u64, 0xbf58_476d_1ce4_e5b9_u64)
    } else {
        (*digest as u64, (*digest >> 64) as u64)
    };
    lo ^= word;
    lo = lo.wrapping_mul(0x9e37_79b1_85eb_ca87);
    lo ^= lo >> 30;
    hi ^= word.rotate_left(29) ^ lo;
    hi = hi.wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    hi ^= hi >> 27;
    let out = u128::from(lo) | (u128::from(hi) << 64);
    *digest = if out == 0 { 1 } else { out };
}

/// Per-declaration semantic answer digests and constant-value ids recorded
/// while checking or evaluating a declaration in `P` or `P'`
/// (non-snapshotted exact-path scratch, zero PCH/BMI impact).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeclAnswers {
    /// 128-bit running digest of constant-evaluation answers (tags, bools,
    /// integers, failure kinds, char slices) returned through `Sema::with_oven`
    /// (and carried/early-immediate fast paths).
    pub val_digest: u128,
    /// Exact `ConstValueId`s returned through `Sema::with_oven` in order,
    /// compared element-by-element via `same_const_value`.
    pub val_ids: Vec<ConstValueId>,
    /// 128-bit running digest of layout queries (record size, alignment,
    /// field/base/vbase offsets; type size/align; decl align) and type-trait
    /// answers.
    pub layout_digest: u128,
    /// 128-bit running digest of concept/constraint satisfaction and
    /// `requires`-expression answers.
    pub sat_digest: u128,
    /// Non-authoritative attribution hints (`DeclId`s observed at entry points
    /// of layout/satisfaction queries). NEVER consulted to decide whether a
    /// declaration is mapped; used only in Stage D to pick
    /// [`UnmappedReferent::Decl`] vs [`UnmappedReferent::Unattributed`].
    pub hints: Vec<DeclId>,
}

impl DeclAnswers {
    /// True if no answers or attribution hints have been recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.val_digest == 0
            && self.val_ids.is_empty()
            && self.layout_digest == 0
            && self.sat_digest == 0
            && self.hints.is_empty()
    }

    /// Mixes a tag byte into `val_digest`.
    #[inline]
    pub fn mix_val_tag(&mut self, tag: u8) {
        mix_digest_u64(&mut self.val_digest, u64::from(tag));
    }

    /// Mixes a tagged `u64` word into `val_digest`.
    #[inline]
    pub fn mix_val_u64(&mut self, tag: u8, v: u64) {
        mix_digest_u64(&mut self.val_digest, u64::from(tag));
        mix_digest_u64(&mut self.val_digest, v);
    }

    /// Mixes a tagged `u128` value into `val_digest`.
    #[inline]
    pub fn mix_val_u128(&mut self, tag: u8, v: u128) {
        mix_digest_u64(&mut self.val_digest, u64::from(tag));
        mix_digest_u64(&mut self.val_digest, v as u64);
        mix_digest_u64(&mut self.val_digest, (v >> 64) as u64);
    }

    /// Mixes a tagged byte slice into `val_digest`.
    pub fn mix_val_bytes(&mut self, tag: u8, bytes: &[u8]) {
        mix_digest_u64(&mut self.val_digest, u64::from(tag));
        mix_digest_u64(&mut self.val_digest, bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            mix_digest_u64(&mut self.val_digest, u64::from_le_bytes(buf));
        }
    }

    /// Mixes a tag byte into `layout_digest`.
    #[inline]
    pub fn mix_layout_tag(&mut self, tag: u8) {
        mix_digest_u64(&mut self.layout_digest, u64::from(tag));
    }

    /// Mixes a `u64` word into `layout_digest`.
    #[inline]
    pub fn mix_layout_u64(&mut self, v: u64) {
        mix_digest_u64(&mut self.layout_digest, v);
    }

    /// Mixes a tag byte into `sat_digest`.
    #[inline]
    pub fn mix_sat_tag(&mut self, tag: u8) {
        mix_digest_u64(&mut self.sat_digest, u64::from(tag));
    }

    /// Mixes a `u64` word into `sat_digest`.
    #[inline]
    pub fn mix_sat_u64(&mut self, v: u64) {
        mix_digest_u64(&mut self.sat_digest, v);
    }

    /// Appends another [`DeclAnswers`] (e.g. a late-parsed part of the same
    /// declaration) in deterministic order.
    pub fn merge_from(&mut self, other: &Self) {
        if other.val_digest != 0 {
            mix_digest_u64(&mut self.val_digest, other.val_digest as u64);
            mix_digest_u64(&mut self.val_digest, (other.val_digest >> 64) as u64);
        }
        if !other.val_ids.is_empty() {
            self.val_ids.extend_from_slice(&other.val_ids);
        }
        if other.layout_digest != 0 {
            mix_digest_u64(&mut self.layout_digest, other.layout_digest as u64);
            mix_digest_u64(&mut self.layout_digest, (other.layout_digest >> 64) as u64);
        }
        if other.sat_digest != 0 {
            mix_digest_u64(&mut self.sat_digest, other.sat_digest as u64);
            mix_digest_u64(&mut self.sat_digest, (other.sat_digest >> 64) as u64);
        }
        if !other.hints.is_empty() {
            self.hints.extend_from_slice(&other.hints);
        }
    }
}

/// Complete per-TU semantic answer log recorded when §19 declaration extents
/// are enabled (non-snapshotted, zero PCH/BMI impact).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnswerLog {
    /// Per-declaration answers keyed by `DeclId` (only populated for
    /// declarations that recorded at least one answer or hint).
    pub by_decl: BTreeMap<DeclId, DeclAnswers>,
}

impl AnswerLog {
    /// Looks up the recorded answers for `decl`, if any.
    #[inline]
    pub fn get(&self, decl: DeclId) -> Option<&DeclAnswers> {
        self.by_decl.get(&decl)
    }
}

/// Why a declaration from `P` has no counterpart in `P'`'s [`DeclMap`]
/// (spec/ast.md §4.3.3).
///
/// This enum is closed (no catch-all `Other` variant): every unmapped
/// declaration carries a specific, actionable reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnmappedReason {
    /// The declaration has no recorded §19 extent row in `P` (for example,
    /// extent recording was off or the parser records no extent for this form).
    NoExtent,
    /// The declaration's §19 extent is produced by a macro expansion (its
    /// full bounds or declared name come from a macro, or a contributing macro
    /// invocation spans files) rather than a direct source-file byte range.
    MacroExpansion,
    /// The declaration is compiler-synthesized or implicit (an implicit
    /// special member that could not be matched through a mapped owner, a
    /// compiler builtin, a template instantiation, a `TemplateParamObject`, a
    /// `LifetimeExtendedTemporary`, an implicit `UsingShadow` whose owner or
    /// target did not map, or a `define_aggregate`-injected declaration).
    Synthesized,
    /// The declaration's §19 extent in `P` could not be resolved to a single
    /// contiguous file byte range (for example, it spans multiple files or
    /// inclusions, comes from a synthetic buffer, touches a partial module
    /// image, or references a stale file).
    NonContiguousExtent,
    /// A text replacement in `P'` overlapped or modified the declaration's
    /// extent (or a moved compound declaration changed length so an interior
    /// declaration's offset could not be shifted rigidly).
    ExtentChangedByEdit,
    /// The declaration's entire extent in `P` was deleted by a text
    /// replacement (empty or whitespace-only replacement covering the extent)
    /// and it was not listed as a moved declaration.
    DeletedByEdit,
    /// The declaration's expected file/extent/kind/name in `P'` matched no
    /// positional candidate in `P'` (including moved declarations whose pasted
    /// range did not yield a matching declaration in `P'`).
    NoCounterpart,
    /// More than one candidate in `P'` matched the expected key, more than one
    /// declaration in `P` competed for the same `P'` declaration, or
    /// redeclaration-group entity coherence (`I-entity`) was violated (split
    /// or merge). Rather than guessing, all competing declarations are left
    /// unmapped.
    Ambiguous,
    /// The declaration's owning declaration in `P` did not map to its
    /// candidate's owning declaration in `P'` (`I-owner`: for example, an
    /// interior declaration of a rejected or unmapped moved block, or a
    /// parameter, template pattern, member, or local whose owner was unmapped
    /// or evicted).
    OwnerUnmapped,
    /// The declaration sits at its certified place (`I-anchor` and `I-owner`
    /// hold), but its declared interface (`I-sig`, Tier 1) differs between `P`
    /// and `P'` (for example, an unmoved declaration silently rebound, or a
    /// moved declaration's signature changed). For tooling clients this is a
    /// semantic finding, distinct from a refusal.
    SignatureChanged,
    /// The declaration's declared interface, recorded semantic answers
    /// (`R-equal`), stored constant value, or structural class layout
    /// (`R-record`) differed between `P` and `P'` (or depended on an unmapped
    /// referent / exceeded the Tier-1 recursion depth cap). For kept
    /// declarations, `MAPPED` guarantees that identity, layout, and value are
    /// unchanged; any declaration whose semantic answers or layout changed
    /// receives this closed reason.
    ReferentUnmapped {
        /// Best-effort explanatory referent declaration in `P`, or
        /// [`UnmappedReferent::Unattributed`]. Attribution NEVER decides
        /// whether a declaration is mapped.
        referent: UnmappedReferent,
        /// Which semantic channel detected the change or unmapped dependency.
        read: ReferentReadKind,
    },
}

impl UnmappedReason {
    /// Stable short spelling for deterministic serialization and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoExtent => "NoExtent",
            Self::MacroExpansion => "MacroExpansion",
            Self::Synthesized => "Synthesized",
            Self::NonContiguousExtent => "NonContiguousExtent",
            Self::ExtentChangedByEdit => "ExtentChangedByEdit",
            Self::DeletedByEdit => "DeletedByEdit",
            Self::NoCounterpart => "NoCounterpart",
            Self::Ambiguous => "Ambiguous",
            Self::OwnerUnmapped => "OwnerUnmapped",
            Self::SignatureChanged => "SignatureChanged",
            Self::ReferentUnmapped { .. } => "ReferentUnmapped",
        }
    }
}

impl fmt::Display for UnmappedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ReferentUnmapped { referent, read } => {
                write!(f, "ReferentUnmapped({referent}, read={read})")
            }
            other => f.write_str(other.as_str()),
        }
    }
}

/// One entry in a plain namespace-qualified lookup answer on `P'`, annotated
/// with its pre-image in `P` from [`DeclMap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MappedNsLookupEntry {
    /// The resolved declaration in `P'` (latest declaration of the entity,
    /// with any `UsingShadow` stripped).
    pub decl: DeclId,
    /// The declaration lookup actually found in `P'` (the `UsingShadow` when
    /// found through a using-declaration, else equal to `decl`).
    pub found: DeclId,
    /// The pre-image of `decl` in `P` (`decl_map.pre_image(decl)`), if mapped.
    pub pre_image: Option<DeclId>,
    /// The pre-image of `found` in `P` (`decl_map.pre_image(found)`), if mapped.
    pub found_pre_image: Option<DeclId>,
}

/// The annotated answer set of plain namespace-qualified lookup on `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MappedNsLookupResult {
    /// No matching declaration was found in `P'`.
    NotFound,
    /// Unambiguous result: a single entity, a valid overload set, or (for
    /// [`NsLookupKind::All`]) a same-scope tag + non-tag pair.
    Found(Vec<MappedNsLookupEntry>),
    /// Ambiguous lookup result: multiple conflicting entities were found.
    Ambiguous(Vec<MappedNsLookupEntry>),
}

impl MappedNsLookupResult {
    /// True if nothing was found.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound)
    }

    /// True if lookup succeeded unambiguously.
    pub fn is_found(&self) -> bool {
        matches!(self, Self::Found(_))
    }

    /// True if lookup was ambiguous.
    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous(_))
    }

    /// The returned entries (empty for [`Self::NotFound`]).
    pub fn entries(&self) -> &[MappedNsLookupEntry] {
        match self {
            Self::NotFound => &[],
            Self::Found(v) | Self::Ambiguous(v) => v,
        }
    }

    /// The single entry, if lookup found exactly one entry unambiguously.
    pub fn single(&self) -> Option<MappedNsLookupEntry> {
        match self {
            Self::Found(v) if v.len() == 1 => Some(v[0]),
            _ => None,
        }
    }
}

/// Pre-resolved file edit passed to [`DeclMap::build`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFileEdit {
    /// Canonical identity of the edited file.
    pub file: FileIdentity,
    /// Sorted, validated, non-overlapping replacements in the original file.
    pub replacements: Vec<TextReplacement>,
}

/// Pre-resolved moved declaration passed to [`DeclMap::build`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedMove {
    /// The declaration's id in `P`.
    pub decl: DeclId,
    /// Canonical identity of the destination file in `P'`.
    pub target_file: FileIdentity,
    /// Start byte offset in `P'`'s destination file (inclusive).
    pub target_start: u32,
    /// End byte offset in `P'`'s destination file (exclusive).
    pub target_end: u32,
}

/// Test-only hooks for verifying order-independence of [`DeclMap::build`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildTestHooks {
    /// Sweep `R` in descending `P` `DeclId` order instead of ascending order.
    pub reverse_sweep: bool,
    /// Permute proposer phase order and reverse per-pass candidate order.
    pub permute_proposers: bool,
    /// Optional deterministic seed for Fisher-Yates shuffling of proposer
    /// phases, per-pass candidate order, and certification sweep order.
    pub proposer_seed: Option<u64>,
}

/// Diagnostic certification statistics returned by
/// [`DeclMap::build_with_hooks_and_stats`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildStats {
    /// Total certification sweeps executed (including the final certificate sweep).
    pub sweeps: u32,
    /// Number of `I-entity` poisoning rounds that evicted at least one pair.
    pub entity_rounds: u32,
    /// Size of the initial candidate relation `C` before certification.
    pub initial_candidates: usize,
}

/// Total, 1-to-1 declaration map from `P`'s [`Ast`] to `P'`'s [`Ast`]
/// (spec/ast.md §4.3.3, WP-3994).
///
/// Every `DeclId` in `P` appears in **either** `forward` **or** `unmapped`
/// (disjoint, exhaustive partition). Every `P'` `DeclId` in `inverse` has
/// exactly one pre-image in `P` (`forward` and `inverse` are exact inverses).
/// Every surviving pair satisfies Invariant I (`I-anchor`, `I-owner`, `I-sig`,
/// `I-entity`). Stored in `BTreeMap`s for deterministic iteration and
/// serialization.
#[derive(Clone, Debug)]
pub struct DeclMap {
    forward: BTreeMap<DeclId, DeclId>,
    inverse: BTreeMap<DeclId, DeclId>,
    unmapped: BTreeMap<DeclId, UnmappedReason>,
    /// Explicitly moved `P` declaration roots (needed by [`Self::verify_invariants`]
    /// to allow owner change on explicit moves only).
    explicit_moves: BTreeSet<DeclId>,
    /// Number of unmapped declarations with
    /// [`UnmappedReason::ReferentUnmapped`] whose referent is
    /// [`UnmappedReferent::Unattributed`].
    unattributed_referent_count: u32,
}

impl PartialEq for DeclMap {
    fn eq(&self, other: &Self) -> bool {
        self.forward == other.forward
            && self.inverse == other.inverse
            && self.unmapped == other.unmapped
    }
}

impl Eq for DeclMap {}

impl DeclMap {
    /// The counterpart of `P` declaration `d` in `P'`, if mapped.
    pub fn get(&self, d: DeclId) -> Option<DeclId> {
        self.forward.get(&d).copied()
    }

    /// The pre-image of `P'` declaration `d_prime` in `P`, if mapped.
    pub fn pre_image(&self, d_prime: DeclId) -> Option<DeclId> {
        self.inverse.get(&d_prime).copied()
    }

    /// Why `P` declaration `d` was not mapped, if unmapped.
    pub fn unmapped_reason(&self, d: DeclId) -> Option<UnmappedReason> {
        self.unmapped.get(&d).copied()
    }

    /// Forward map `P DeclId -> P' DeclId` in ascending `P` `DeclId` order.
    pub fn forward(&self) -> &BTreeMap<DeclId, DeclId> {
        &self.forward
    }

    /// Inverse map `P' DeclId -> P DeclId` in ascending `P'` `DeclId` order.
    pub fn inverse(&self) -> &BTreeMap<DeclId, DeclId> {
        &self.inverse
    }

    /// Unmapped declarations `P DeclId -> UnmappedReason` in ascending `P` `DeclId` order.
    pub fn unmapped(&self) -> &BTreeMap<DeclId, UnmappedReason> {
        &self.unmapped
    }

    /// Number of mapped declarations.
    pub fn mapped_len(&self) -> usize {
        self.forward.len()
    }

    /// Number of unmapped declarations.
    pub fn unmapped_len(&self) -> usize {
        self.unmapped.len()
    }

    /// Total number of `P` declarations covered (`mapped_len() + unmapped_len()`).
    pub fn total_len(&self) -> usize {
        self.forward.len() + self.unmapped.len()
    }

    /// Number of unmapped declarations with [`UnmappedReason::ReferentUnmapped`]
    /// whose referent is [`UnmappedReferent::Unattributed`].
    pub fn unattributed_referent_count(&self) -> u32 {
        self.unattributed_referent_count
    }

    /// Annotates a plain [`NsLookupResult`] from `P'` with pre-image `P`
    /// declaration ids from this map's inverse table.
    pub fn annotate_lookup(&self, res: NsLookupResult) -> MappedNsLookupResult {
        let map_entries = |v: Vec<NsLookupEntry>| -> Vec<MappedNsLookupEntry> {
            v.into_iter()
                .map(|e| MappedNsLookupEntry {
                    decl: e.decl,
                    found: e.found,
                    pre_image: self.pre_image(e.decl),
                    found_pre_image: self.pre_image(e.found),
                })
                .collect()
        };
        match res {
            NsLookupResult::NotFound => MappedNsLookupResult::NotFound,
            NsLookupResult::Found(v) => MappedNsLookupResult::Found(map_entries(v)),
            NsLookupResult::Ambiguous(v) => MappedNsLookupResult::Ambiguous(map_entries(v)),
        }
    }

    /// Runs plain namespace-qualified lookup on `pp_ast` (`P'`) and annotates
    /// each returned entry with its `P` pre-image from [`Self::pre_image`].
    pub fn lookup_ns_qualified(
        &self,
        pp_ast: &Ast,
        ns_in_p_prime: DeclId,
        name: DeclName,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.annotate_lookup(pp_ast.lookup_ns_qualified(ns_in_p_prime, name, kind))
    }

    /// Runs plain namespace-qualified lookup by identifier string on `pp_ast`
    /// (`P'`) and annotates each returned entry with its `P` pre-image.
    pub fn lookup_ns_qualified_name(
        &self,
        pp_ast: &Ast,
        ns_in_p_prime: DeclId,
        name: &str,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.annotate_lookup(pp_ast.lookup_ns_qualified_name(ns_in_p_prime, name, kind))
    }

    /// Verifies totality, 1-to-1 bijection, and full AST-level Invariant I
    /// (`I-anchor` kind/name/TU, `I-owner`, `I-sig`, and `I-entity`) against
    /// `old_ast` (`P`) and `new_ast` (`P'`). Returns `Ok(())` when every
    /// invariant holds.
    #[allow(clippy::too_many_lines, reason = "full Invariant I verifier")]
    pub fn verify_invariants(&self, old_ast: &Ast, new_ast: &Ast) -> Result<(), String> {
        if self.forward.len() != self.inverse.len() {
            return Err(format!(
                "forward len {} != inverse len {}",
                self.forward.len(),
                self.inverse.len()
            ));
        }
        let expected_total = old_ast.decls.len();
        if self.total_len() != expected_total {
            return Err(format!(
                "map covers {} decls, expected {expected_total}",
                self.total_len()
            ));
        }
        let mut r_fwd = vec![0u32; old_ast.decls.len() + 1];
        for d in old_ast.decls.ids() {
            let in_fwd = self.forward.get(&d).copied();
            let in_unm = self.unmapped.get(&d).copied();
            match (in_fwd, in_unm) {
                (Some(d_prime), None) => {
                    if d_prime.index() == 0 || d_prime.index() as usize > new_ast.decls.len() {
                        return Err(format!(
                            "mapped P decl {d:?} points to out-of-range P' decl {d_prime:?}"
                        ));
                    }
                    if self.inverse.get(&d_prime) != Some(&d) {
                        return Err(format!(
                            "inverse mismatch for {d:?} -> {d_prime:?}: got {:?}",
                            self.inverse.get(&d_prime)
                        ));
                    }
                    r_fwd[d.index() as usize] = d_prime.index();
                }
                (None, Some(_)) => {}
                (Some(_), Some(r)) => {
                    return Err(format!("P decl {d:?} is both mapped and unmapped ({r})"));
                }
                (None, None) => {
                    return Err(format!("P decl {d:?} is silently absent from DeclMap"));
                }
            }
        }
        for (&d_prime, &d) in &self.inverse {
            if self.forward.get(&d) != Some(&d_prime) {
                return Err(format!("orphan inverse entry {d_prime:?} -> {d:?}"));
            }
        }

        // Full Invariant I checks over the dense relation `r_fwd`.
        let old_owners = build_decl_owners(old_ast);
        let new_owners = build_decl_owners(new_ast);
        let mut type_memo = vec![TypeMemoSlot::EMPTY; old_ast.types.len() + 1];

        for (&d, &d_prime) in &self.forward {
            // I-anchor (AST-level): TU root, kind, portable name.
            if d == old_ast.tu {
                if d_prime != new_ast.tu {
                    return Err(format!("TU {d:?} mapped to non-TU {d_prime:?}"));
                }
                continue;
            }
            let ok = old_ast.decls.get(d).kind();
            let nk = new_ast.decls.get(d_prime).kind();
            if ok != nk {
                return Err(format!(
                    "I-anchor kind mismatch for {d:?} -> {d_prime:?}: {ok:?} != {nk:?}"
                ));
            }
            let on = portable_name(old_ast, d);
            let nn = portable_name(new_ast, d_prime);
            if on != nn {
                return Err(format!(
                    "I-anchor name mismatch for {d:?} -> {d_prime:?}: {on:?} != {nn:?}"
                ));
            }

            // I-owner (for all non-explicitly-moved declarations + template<->pattern).
            if !self.explicit_moves.contains(&d)
                && !owner_corresponds(&old_owners, &new_owners, &r_fwd, d, d_prime)
            {
                return Err(format!("I-owner violation for {d:?} -> {d_prime:?}"));
            }
            if let Some(ti_old) = old_ast.template_info(d)
                && let Some(pat_old) = ti_old.pattern
            {
                let pat_new_actual = new_ast.template_info(d_prime).and_then(|t| t.pattern);
                let pat_new_mapped = DeclId::from_raw(r_fwd[pat_old.index() as usize]);
                if pat_new_mapped.is_none() || pat_new_actual != pat_new_mapped {
                    return Err(format!(
                        "I-owner template/pattern mismatch for {d:?} -> {d_prime:?}: pattern {pat_old:?} mapped to {pat_new_mapped:?}, expected {pat_new_actual:?}"
                    ));
                }
            }

            // I-sig.
            let sig = certify_decl_pair(old_ast, new_ast, &r_fwd, &mut type_memo, 1, d, d_prime);
            if sig != SigCheck::Equal {
                return Err(format!("I-sig violation ({sig:?}) for {d:?} ({ok:?}) -> {d_prime:?}"));
            }
        }

        // I-entity: redeclaration-group bijection both ways.
        let violations = find_entity_violations(old_ast, new_ast, &r_fwd);
        if !violations.is_empty() {
            return Err(format!(
                "I-entity redeclaration-group violation involving {} declarations (first: {:?})",
                violations.len(),
                violations[0]
            ));
        }

        Ok(())
    }

    /// Verifies full Invariant I including source-level `I-anchor` checks:
    /// shifted extents, byte equality, and source-order preservation within
    /// each file instance for kept declarations, plus pasted target ranges for
    /// moved declarations.
    #[allow(clippy::too_many_lines, reason = "full source-level I-anchor verifier")]
    pub fn verify_invariants_with_sources(
        &self,
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
    ) -> Result<(), String> {
        type KeptOrderRow = (u32, u32, u32, u32, DeclId, DeclId);

        self.verify_invariants(old_ast, new_ast)?;

        let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
            edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
        let move_map: BTreeMap<DeclId, &ResolvedMove> = moves.iter().map(|m| (m.decl, m)).collect();
        let old_files = build_file_id_map(old_sm);
        let new_files = build_file_id_map(new_sm);
        let old_inc_ranks = build_inclusion_ranks(old_ast, old_sm, &old_files);
        let new_inc_ranks = build_inclusion_ranks(new_ast, new_sm, &new_files);
        let moved_blocks = MovedBlockIndex::build(old_ast, old_sm, &old_files, moves);

        // Per-(file, inc_ord) list of `(old_start, old_end, new_start, new_end, old_d, new_d)`
        // for kept declarations to verify source-order preservation.
        let mut kept_per_inst: BTreeMap<(FileIdentity, u32), Vec<KeptOrderRow>> = BTreeMap::new();

        for (&d, &d_prime) in &self.forward {
            if d == old_ast.tu {
                continue;
            }
            let Some(old_ext) = old_ast.decl_extents.get(d) else {
                continue;
            };
            let Ok(old_fr) = old_ast.decl_extents.decl_file_range(d, old_sm) else {
                continue;
            };
            let Some(orig_file) = old_files.get(&old_fr.file) else {
                continue;
            };
            let new_fr = new_ast.decl_extents.decl_file_range(d_prime, new_sm).map_err(|e| {
                format!("I-anchor: mapped {d:?} -> {d_prime:?} missing P' file range ({e:?})")
            })?;
            let new_file = new_files
                .get(&new_fr.file)
                .ok_or_else(|| format!("I-anchor: P' file missing identity for {d_prime:?}"))?;

            if let Some(&m) = move_map.get(&d) {
                if new_file != &m.target_file
                    || new_fr.start != m.target_start
                    || new_fr.end != m.target_end
                {
                    return Err(format!(
                        "I-anchor: moved {d:?} -> {d_prime:?} at {:?}:{}..{}, expected {:?}:{}..{}",
                        new_file,
                        new_fr.start,
                        new_fr.end,
                        m.target_file,
                        m.target_start,
                        m.target_end
                    ));
                }
                continue;
            }
            if let Some(blk) = moved_blocks.find_containing(d, orig_file, old_fr.start, old_fr.end)
            {
                let delta = blk.rigid_delta.ok_or_else(|| {
                    format!("I-anchor: moved interior {d:?} inside non-rigid block {:?}", blk.decl)
                })?;
                let exp_s = shift_u32(old_fr.start, delta);
                let exp_e = shift_u32(old_fr.end, delta);
                if new_file != &blk.target_file
                    || Some(new_fr.start) != exp_s
                    || Some(new_fr.end) != exp_e
                {
                    return Err(format!(
                        "I-anchor: moved interior {d:?} -> {d_prime:?} range mismatch"
                    ));
                }
                continue;
            }

            // Kept declaration: check same file, same inclusion instance,
            // exact shifted extent, and byte equality.
            if new_file != orig_file {
                return Err(format!(
                    "I-anchor: kept {d:?} -> {d_prime:?} changed file ({orig_file:?} -> {new_file:?})"
                ));
            }
            let kind = old_ast.decls.get(d).kind();
            let (exp_s, exp_e) = if let Some(&reps) = edit_map.get(orig_file) {
                match shift_decl_extent(kind, old_fr.start, old_fr.end, old_ext, old_sm, reps) {
                    ShiftOutcome::Shifted(s, e) => (s, e),
                    other => {
                        return Err(format!(
                            "I-anchor: kept {d:?} -> {d_prime:?} extent was {other:?}"
                        ));
                    }
                }
            } else {
                (old_fr.start, old_fr.end)
            };
            if new_fr.start != exp_s || new_fr.end != exp_e {
                return Err(format!(
                    "I-anchor: kept {d:?} -> {d_prime:?} at {}..{}, expected shifted {exp_s}..{exp_e}",
                    new_fr.start, new_fr.end
                ));
            }
            let old_inc =
                inclusion_ord_of(old_sm, old_ext, old_fr.start, orig_file, &old_inc_ranks)
                    .unwrap_or(0);
            let new_ext = new_ast.decl_extents.get(d_prime).ok_or_else(|| {
                format!("I-anchor: kept {d:?} -> {d_prime:?} missing P' DeclExtent")
            })?;
            let new_inc = inclusion_ord_of(new_sm, new_ext, new_fr.start, new_file, &new_inc_ranks)
                .unwrap_or(0);
            if old_inc != new_inc {
                return Err(format!(
                    "I-anchor: kept {d:?} -> {d_prime:?} changed inclusion instance ({old_inc} -> {new_inc})"
                ));
            }
            if !kept_bytes_match(old_ast, old_sm, d, old_ext, old_fr, new_sm, new_ext, new_fr) {
                return Err(format!("I-anchor: kept {d:?} -> {d_prime:?} source bytes differ"));
            }
            kept_per_inst.entry((orig_file.clone(), old_inc)).or_default().push((
                old_fr.start,
                old_fr.end,
                new_fr.start,
                new_fr.end,
                d,
                d_prime,
            ));
        }

        // Source-order preservation within each file instance.
        for ((file, inc), mut entries) in kept_per_inst {
            entries.sort_by_key(|&(os, oe, _, _, od, _)| (os, oe, od));
            for w in entries.windows(2) {
                let (os1, _, ns1, _, d1, dp1) = w[0];
                let (os2, _, ns2, _, d2, dp2) = w[1];
                if os1 < os2 && ns1 >= ns2 {
                    return Err(format!(
                        "I-anchor source order violated in {file:?}#{inc}: {d1:?}({os1}->{ns1}) vs {d2:?}({os2}->{ns2}) -> ({dp1:?},{dp2:?})"
                    ));
                }
            }
        }

        Ok(())
    }

    /// Test-only helper: swaps the `P'` images of two mapped `P` declarations
    /// while keeping `forward` and `inverse` mutually consistent.
    #[doc(hidden)]
    pub fn swap_mapped_for_test(&mut self, a: DeclId, b: DeclId) -> bool {
        if a == b {
            return false;
        }
        let (Some(&a_prime), Some(&b_prime)) = (self.forward.get(&a), self.forward.get(&b)) else {
            return false;
        };
        self.forward.insert(a, b_prime);
        self.forward.insert(b, a_prime);
        self.inverse.insert(b_prime, a);
        self.inverse.insert(a_prime, b);
        true
    }

    /// Test-only helper: forces an unmapped `P` declaration `p` to map to an
    /// unmapped `P'` declaration `pp` (used as a permanent oracle positive
    /// control after Stage 1 fixes H1).
    #[doc(hidden)]
    pub fn inject_mapped_for_test(&mut self, p: DeclId, pp: DeclId) -> bool {
        if self.forward.contains_key(&p) || self.inverse.contains_key(&pp) {
            return false;
        }
        self.unmapped.remove(&p);
        self.forward.insert(p, pp);
        self.inverse.insert(pp, p);
        true
    }

    /// Deterministic canonical text representation of this map (for
    /// byte-identical determinism checks).
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "mapped={} unmapped={}", self.forward.len(), self.unmapped.len());
        for (&p, &pp) in &self.forward {
            let _ = writeln!(out, "M {} -> {}", p.index(), pp.index());
        }
        for (&p, &r) in &self.unmapped {
            let _ = writeln!(out, "U {} {r}", p.index());
        }
        out
    }

    /// Builds a total, 1-to-1 [`DeclMap`] from `(old_ast, old_sm)` (`P`) to
    /// `(new_ast, new_sm)` (`P'`) given pre-resolved edits and moves.
    pub fn build(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
    ) -> DeclMap {
        let empty = AnswerLog::default();
        Self::build_with_answers(old_ast, old_sm, new_ast, new_sm, edits, moves, &empty, &empty)
    }

    /// Builds a total, 1-to-1 [`DeclMap`] comparing exact semantic answer logs
    /// from `P` (`old_answers`) and `P'` (`new_answers`) via `R-equal`,
    /// stored-value comparison, and `R-record` so any kept declaration whose
    /// constant value, layout, or satisfaction answer changed is evicted with
    /// [`UnmappedReason::ReferentUnmapped`].
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_answers(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
        old_answers: &AnswerLog,
        new_answers: &AnswerLog,
    ) -> DeclMap {
        Self::build_with_answers_and_hooks(
            old_ast,
            old_sm,
            new_ast,
            new_sm,
            edits,
            moves,
            old_answers,
            new_answers,
            BuildTestHooks::default(),
        )
        .0
    }

    /// Builds a [`DeclMap`] under test hooks and returns certification stats.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_hooks_and_stats(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
        hooks: BuildTestHooks,
    ) -> (DeclMap, BuildStats) {
        let empty = AnswerLog::default();
        Self::build_with_answers_and_hooks(
            old_ast, old_sm, new_ast, new_sm, edits, moves, &empty, &empty, hooks,
        )
    }

    /// Builds a [`DeclMap`] with exact answer logs under test hooks and
    /// returns certification stats.
    #[doc(hidden)]
    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "propose-then-certify DeclMap pipeline"
    )]
    pub fn build_with_answers_and_hooks(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
        old_answers: &AnswerLog,
        new_answers: &AnswerLog,
        hooks: BuildTestHooks,
    ) -> (DeclMap, BuildStats) {
        let old_len = old_ast.decls.len();
        let new_len = new_ast.decls.len();

        let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
            edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
        let move_map: BTreeMap<DeclId, &ResolvedMove> = moves.iter().map(|m| (m.decl, m)).collect();
        let mut is_explicit_move = vec![false; old_len + 1];
        for m in moves {
            if m.decl.index() as usize <= old_len {
                is_explicit_move[m.decl.index() as usize] = true;
            }
        }

        let old_files = build_file_id_map(old_sm);
        let new_files = build_file_id_map(new_sm);
        let file_intern = FileInterner::build(&old_files, &new_files, moves);

        let old_inc_ranks = build_inclusion_ranks(old_ast, old_sm, &old_files);
        let new_inc_ranks = build_inclusion_ranks(new_ast, new_sm, &new_files);
        let moved_blocks = MovedBlockIndex::build(old_ast, old_sm, &old_files, moves);
        let old_owners = build_decl_owners(old_ast);
        let new_owners = build_decl_owners(new_ast);

        // Build sorted extent table of P' (M1: no per-key String/FileIdentity clones).
        let new_extents =
            build_new_extent_table(new_ast, new_sm, &new_files, &file_intern, &new_inc_ranks);

        // Dense candidate state for Proposers:
        // c_fwd[old_idx] = new_idx (0 = unmapped)
        // c_inv[new_idx] = old_idx (0 = unmapped)
        // prop_unmapped[old_idx] = reason assigned by proposer (None if in C)
        let mut c_fwd = vec![0u32; old_len + 1];
        let mut c_inv = vec![0u32; new_len + 1];
        let mut prop_unmapped: Vec<Option<UnmappedReason>> = vec![None; old_len + 1];
        let mut conflicted = vec![false; new_len + 1];

        // -------------------------------------------------------------------
        // Stage A: Partition P declarations purely structurally (no semantics)
        // -------------------------------------------------------------------
        let mut kept_recs: Vec<OldKeptRec> = Vec::new();
        let mut explicit_moved: Vec<DeclId> = Vec::new();
        let mut moved_interior: Vec<MovedInteriorItem> = Vec::new();
        let mut deferred_implicit: Vec<DeclId> = Vec::new();

        for d in old_ast.decls.ids() {
            if d == old_ast.tu {
                continue;
            }
            if is_explicit_move[d.index() as usize] {
                explicit_moved.push(d);
                continue;
            }
            let kind = old_ast.decls.get(d).kind();
            let Some(ext) = old_ast.decl_extents.get(d) else {
                deferred_implicit.push(d);
                continue;
            };
            if is_macro_made(old_ast, d, ext) {
                prop_unmapped[d.index() as usize] = Some(UnmappedReason::MacroExpansion);
                continue;
            }
            let fr = match old_ast.decl_extents.decl_file_range(d, old_sm) {
                Ok(fr) => fr,
                Err(FileRangeError::NoExtent) => {
                    deferred_implicit.push(d);
                    continue;
                }
                Err(FileRangeError::MacroSpansFiles) => {
                    prop_unmapped[d.index() as usize] = Some(UnmappedReason::MacroExpansion);
                    continue;
                }
                Err(
                    FileRangeError::SpansFiles
                    | FileRangeError::Synthetic
                    | FileRangeError::Imported
                    | FileRangeError::StaleFile,
                ) => {
                    prop_unmapped[d.index() as usize] = Some(if is_synthesized_decl(old_ast, d) {
                        UnmappedReason::Synthesized
                    } else {
                        UnmappedReason::NonContiguousExtent
                    });
                    continue;
                }
            };
            let Some(orig_file) = old_files.get(&fr.file) else {
                prop_unmapped[d.index() as usize] = Some(if is_synthesized_decl(old_ast, d) {
                    UnmappedReason::Synthesized
                } else {
                    UnmappedReason::NonContiguousExtent
                });
                continue;
            };
            // M1: O(log K) interval lookup for moved-block containment.
            if let Some(blk_idx) = moved_blocks.find_containing_idx(d, orig_file, fr.start, fr.end)
            {
                moved_interior.push(MovedInteriorItem {
                    decl: d,
                    start: fr.start,
                    end: fr.end,
                    kind,
                    blk_idx,
                });
                continue;
            }
            let Some(file_idx) = file_intern.get(orig_file) else {
                prop_unmapped[d.index() as usize] = Some(UnmappedReason::NoCounterpart);
                continue;
            };
            let inc_ord =
                inclusion_ord_of(old_sm, ext, fr.start, orig_file, &old_inc_ranks).unwrap_or(0);
            let (new_s, new_e, subs) = if let Some(&reps) = edit_map.get(orig_file) {
                let (ns, ne) = match shift_decl_extent(kind, fr.start, fr.end, ext, old_sm, reps) {
                    ShiftOutcome::Shifted(s, e) => (s, e),
                    ShiftOutcome::Deleted => {
                        prop_unmapped[d.index() as usize] = Some(UnmappedReason::DeletedByEdit);
                        continue;
                    }
                    ShiftOutcome::Changed => {
                        prop_unmapped[d.index() as usize] =
                            Some(UnmappedReason::ExtentChangedByEdit);
                        continue;
                    }
                };
                let subs = SubRanges {
                    own: own_file_range(ext, old_sm).and_then(|(s, e)| {
                        match shift_range(s, e, reps) {
                            ShiftOutcome::Shifted(a, b) => Some((a, b)),
                            _ => None,
                        }
                    }),
                    name: name_file_range(ext, old_sm).and_then(|(s, e)| {
                        match shift_range(s, e, reps) {
                            ShiftOutcome::Shifted(a, b) => Some((a, b)),
                            _ => None,
                        }
                    }),
                };
                (ns, ne, subs)
            } else {
                (
                    fr.start,
                    fr.end,
                    SubRanges {
                        own: own_file_range(ext, old_sm),
                        name: name_file_range(ext, old_sm),
                    },
                )
            };
            kept_recs.push(OldKeptRec {
                file_idx,
                inc_ord,
                new_start: new_s,
                new_end: new_e,
                kind: kind as u8,
                decl: d,
                old_fr: fr,
                subs,
            });
        }

        // -------------------------------------------------------------------
        // Stage B: Run purely structural Proposers (Passes 0, 1A, 1B, 1C, builtins)
        //          Zero equivalence calls! Order-independent!
        // -------------------------------------------------------------------
        let p2_idx = build_pass2_index(old_ast, new_ast);
        let mut remaining_implicit: Vec<DeclId> = Vec::with_capacity(deferred_implicit.len());
        let mut tu_builtins: Vec<DeclId> = Vec::new();
        for d in deferred_implicit {
            if is_tu_builtin_decl(old_ast, d).is_some() {
                tu_builtins.push(d);
            } else {
                remaining_implicit.push(d);
            }
        }

        let mut rng_state = hooks.proposer_seed.unwrap_or(0);
        let mut phase_order: [u8; 5] =
            if hooks.permute_proposers { [3, 4, 2, 1, 0] } else { [0, 1, 2, 3, 4] };
        if hooks.proposer_seed.is_some() {
            shuffle_with_seed(&mut phase_order, &mut rng_state);
        }

        let mut phase1_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        for phase in phase_order {
            match phase {
                0 => {
                    // Pass 0: TranslationUnit root.
                    phase1_proposals.entry(new_ast.tu).or_default().push(old_ast.tu);
                }
                1 => {
                    // Pass 1A: Kept declarations via sorted extent merge + byte equality.
                    propose_kept_via_merge(
                        old_ast,
                        old_sm,
                        new_ast,
                        new_sm,
                        &mut kept_recs,
                        &new_extents,
                        hooks.permute_proposers,
                        &mut phase1_proposals,
                        &mut prop_unmapped,
                    );
                }
                2 => {
                    // Unique TU-scope implicit builtins.
                    let mut iter_builtins: Vec<DeclId> = if hooks.permute_proposers {
                        tu_builtins.iter().rev().copied().collect()
                    } else {
                        tu_builtins.clone()
                    };
                    if hooks.proposer_seed.is_some() {
                        shuffle_with_seed(&mut iter_builtins, &mut rng_state);
                    }
                    for d in iter_builtins {
                        if let Some(bk) = is_tu_builtin_decl(old_ast, d)
                            && let (Some(old_b), Some(new_b)) =
                                (p2_idx.old_builtins.get(&bk), p2_idx.new_builtins.get(&bk))
                            && old_b.len() == 1
                            && new_b.len() == 1
                        {
                            phase1_proposals.entry(new_b[0]).or_default().push(d);
                        } else {
                            remaining_implicit.push(d);
                        }
                    }
                }
                3 => {
                    // Pass 1B: Explicit moves (purely positional/kind/name, NO equivalence).
                    let mut iter_moves: Vec<DeclId> = if hooks.permute_proposers {
                        explicit_moved.iter().rev().copied().collect()
                    } else {
                        explicit_moved.clone()
                    };
                    if hooks.proposer_seed.is_some() {
                        shuffle_with_seed(&mut iter_moves, &mut rng_state);
                    }
                    for d in iter_moves {
                        let m = move_map[&d];
                        let Some(file_idx) = file_intern.get(&m.target_file) else {
                            prop_unmapped[d.index() as usize] = Some(UnmappedReason::NoCounterpart);
                            continue;
                        };
                        let subs = shifted_subranges_for_explicit_move(old_ast, old_sm, d, m);
                        let kind = old_ast.decls.get(d).kind() as u8;
                        let pname = portable_name(old_ast, d);
                        match resolve_in_extent_table(
                            new_ast,
                            &new_extents,
                            file_idx,
                            None,
                            m.target_start,
                            m.target_end,
                            kind,
                            &pname,
                            subs,
                        ) {
                            MatchOutcome::Unique(d_prime) => {
                                phase1_proposals.entry(d_prime).or_default().push(d);
                            }
                            MatchOutcome::Ambiguous => {
                                prop_unmapped[d.index() as usize] = Some(UnmappedReason::Ambiguous);
                            }
                            MatchOutcome::None => {
                                prop_unmapped[d.index() as usize] =
                                    Some(UnmappedReason::NoCounterpart);
                            }
                        }
                    }
                }
                4 => {
                    // Pass 1C: Moved interiors (rigid shift only, NO equivalence).
                    let mut iter_int: Vec<&MovedInteriorItem> = if hooks.permute_proposers {
                        moved_interior.iter().rev().collect()
                    } else {
                        moved_interior.iter().collect()
                    };
                    if hooks.proposer_seed.is_some() {
                        shuffle_with_seed(&mut iter_int, &mut rng_state);
                    }
                    for item in iter_int {
                        let blk = moved_blocks.block(item.blk_idx);
                        let Some(delta) = blk.rigid_delta else {
                            prop_unmapped[item.decl.index() as usize] =
                                Some(UnmappedReason::ExtentChangedByEdit);
                            continue;
                        };
                        let (Some(new_s), Some(new_e)) =
                            (shift_u32(item.start, delta), shift_u32(item.end, delta))
                        else {
                            prop_unmapped[item.decl.index() as usize] =
                                Some(UnmappedReason::ExtentChangedByEdit);
                            continue;
                        };
                        let Some(file_idx) = file_intern.get(&blk.target_file) else {
                            prop_unmapped[item.decl.index() as usize] =
                                Some(UnmappedReason::NoCounterpart);
                            continue;
                        };
                        let ext = old_ast.decl_extents.get(item.decl);
                        let subs = ext.map_or_else(SubRanges::default, |ext| SubRanges {
                            own: own_file_range(ext, old_sm).and_then(|(s, e)| {
                                Some((shift_u32(s, delta)?, shift_u32(e, delta)?))
                            }),
                            name: name_file_range(ext, old_sm).and_then(|(s, e)| {
                                Some((shift_u32(s, delta)?, shift_u32(e, delta)?))
                            }),
                        });
                        let pname = portable_name(old_ast, item.decl);
                        match resolve_in_extent_table(
                            new_ast,
                            &new_extents,
                            file_idx,
                            None,
                            new_s,
                            new_e,
                            item.kind as u8,
                            &pname,
                            subs,
                        ) {
                            MatchOutcome::Unique(d_prime) => {
                                phase1_proposals.entry(d_prime).or_default().push(item.decl);
                            }
                            MatchOutcome::Ambiguous => {
                                prop_unmapped[item.decl.index() as usize] =
                                    Some(UnmappedReason::Ambiguous);
                            }
                            MatchOutcome::None => {
                                prop_unmapped[item.decl.index() as usize] =
                                    Some(UnmappedReason::NoCounterpart);
                            }
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        if hooks.proposer_seed.is_some() {
            for bucket in phase1_proposals.values_mut() {
                shuffle_with_seed(bucket, &mut rng_state);
            }
        }
        commit_proposals_dense(
            phase1_proposals,
            &mut c_fwd,
            &mut c_inv,
            &mut prop_unmapped,
            &mut conflicted,
        );

        // Pass 2: Owner-mapped implicit/synthesized candidates (fixed-point,
        // purely structural owner/role/index matching, zero equivalence calls).
        if hooks.permute_proposers {
            remaining_implicit.reverse();
        }
        if hooks.proposer_seed.is_some() {
            shuffle_with_seed(&mut remaining_implicit, &mut rng_state);
        }
        let p2_ctx = Pass2Ctx {
            old_ast,
            old_sm,
            old_files: &old_files,
            new_ast,
            new_sm,
            new_files: &new_files,
            edit_map: &edit_map,
            moved_blocks: &moved_blocks,
        };
        run_pass2_implicits_dense(
            &p2_ctx,
            &p2_idx,
            remaining_implicit,
            &mut c_fwd,
            &mut c_inv,
            &mut prop_unmapped,
            &mut conflicted,
        );

        // Snapshot initial candidate relation `C` for deterministic final reason
        // classification after certification completes.
        let initial_c_fwd = c_fwd.clone();
        let initial_candidates = c_fwd.iter().filter(|&&x| x != 0).count();

        // -------------------------------------------------------------------
        // Stage C: Single Monotone Certifier (R := C -> gfp(I + R-equal + R-record))
        // -------------------------------------------------------------------
        let mut r_fwd = c_fwd;
        let mut r_inv = c_inv;
        let mut entity_poisoned = vec![false; old_len + 1];
        let mut type_memo = vec![TypeMemoSlot::EMPTY; old_ast.types.len() + 1];
        let mut memo_gen: u32 = 0;
        let mut sweeps: u32 = 0;
        let mut entity_rounds: u32 = 0;

        loop {
            // Inner loop: unique monotone greatest fixed point for
            // I-owner + template/pattern + I-sig + R-equal + stored-value + R-record.
            loop {
                sweeps += 1;
                memo_gen = memo_gen.wrapping_add(1);
                if memo_gen == 0 {
                    type_memo.fill(TypeMemoSlot::EMPTY);
                    memo_gen = 1;
                }
                let mut deleted_any = false;
                let total = old_len as u32;
                let mut sweep_order: Vec<u32> = Vec::new();
                if hooks.proposer_seed.is_some() {
                    sweep_order = (1..=total).collect();
                    shuffle_with_seed(&mut sweep_order, &mut rng_state);
                }
                for step in 0..total {
                    let idx = if hooks.proposer_seed.is_some() {
                        sweep_order[step as usize]
                    } else if hooks.reverse_sweep {
                        total - step
                    } else {
                        step + 1
                    };
                    let new_raw = r_fwd[idx as usize];
                    if new_raw == 0 {
                        continue;
                    }
                    let old_d = DeclId::new(idx);
                    let new_d = DeclId::new(new_raw);
                    if old_d == old_ast.tu {
                        if new_d != new_ast.tu {
                            r_fwd[idx as usize] = 0;
                            r_inv[new_raw as usize] = 0;
                            deleted_any = true;
                        }
                        continue;
                    }

                    // 1. I-owner (for non-explicitly-moved declarations).
                    if !is_explicit_move[idx as usize]
                        && !owner_corresponds(&old_owners, &new_owners, &r_fwd, old_d, new_d)
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }

                    // 2. Bidirectional template <-> pattern coherence.
                    if let Some(ti_old) = old_ast.template_info(old_d)
                        && let Some(pat_old) = ti_old.pattern
                    {
                        let pat_new_actual = new_ast.template_info(new_d).and_then(|t| t.pattern);
                        let pat_new_mapped = DeclId::from_raw(r_fwd[pat_old.index() as usize]);
                        if pat_new_mapped.is_none() || pat_new_actual != pat_new_mapped {
                            r_fwd[idx as usize] = 0;
                            r_inv[new_raw as usize] = 0;
                            deleted_any = true;
                            continue;
                        }
                    }

                    // 3. I-sig (exhaustive deny-by-default structural comparator).
                    if certify_decl_pair(
                        old_ast,
                        new_ast,
                        &r_fwd,
                        &mut type_memo,
                        memo_gen,
                        old_d,
                        new_d,
                    ) != SigCheck::Equal
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }

                    // 4. R-equal (recorded semantic answers: satisfaction, layout, constant value).
                    if check_answers_mismatch(
                        old_ast,
                        new_ast,
                        &r_fwd,
                        &mut type_memo,
                        memo_gen,
                        old_answers.get(old_d),
                        new_answers.get(new_d),
                    )
                    .is_some()
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }

                    // 5. Stored-value comparison (`Var` constant init, `EnumConstant` value,
                    //    and complete `Enum` underlying integer type).
                    if check_stored_value_mismatch(
                        old_ast,
                        new_ast,
                        &r_fwd,
                        &mut type_memo,
                        memo_gen,
                        old_d,
                        new_d,
                    )
                    .is_some()
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }

                    // 6. R-record (structural class layout greatest fixed point).
                    if is_complete_record_def(old_ast, old_d)
                        && certify_record_layout_stable(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_d,
                            new_d,
                        )
                        .is_err()
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                    }
                }
                if !deleted_any {
                    break;
                }
            }

            // Outer loop: stratified I-entity check on the unique local fixed point.
            let violations = find_entity_violations(old_ast, new_ast, &r_fwd);
            if !violations.is_empty() {
                entity_rounds += 1;
                for old_d in violations {
                    let idx = old_d.index() as usize;
                    let new_raw = r_fwd[idx];
                    if new_raw != 0 {
                        r_fwd[idx] = 0;
                        r_inv[new_raw as usize] = 0;
                        entity_poisoned[idx] = true;
                    }
                }
                continue;
            }
            break;
        }

        // -------------------------------------------------------------------
        // Stage D: Deterministic final UnmappedReason classification + §4
        //          attribution against the FINAL certified `R` (order-independent!).
        // -------------------------------------------------------------------
        memo_gen = memo_gen.wrapping_add(1);
        if memo_gen == 0 {
            type_memo.fill(TypeMemoSlot::EMPTY);
            memo_gen = 1;
        }

        // Precompute which evicted variables/enumerators changed stored value
        // against the final certified `R` (used only by §4 attribution step 1).
        let mut stored_value_changed = vec![false; old_len + 1];
        for d in old_ast.decls.ids() {
            let idx = d.index() as usize;
            if r_fwd[idx] != 0 {
                continue;
            }
            let cand_raw = initial_c_fwd[idx];
            if cand_raw == 0 {
                continue;
            }
            let kind = old_ast.decls.get(d).kind();
            if matches!(
                kind,
                DeclKind::Var
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
                    | DeclKind::EnumConstant
            ) && check_stored_value_mismatch(
                old_ast,
                new_ast,
                &r_fwd,
                &mut type_memo,
                memo_gen,
                d,
                DeclId::new(cand_raw),
            )
            .is_some()
            {
                stored_value_changed[idx] = true;
            }
        }

        let mut forward = BTreeMap::new();
        let mut inverse = BTreeMap::new();
        let mut unmapped = BTreeMap::new();
        let mut explicit_moves_out = BTreeSet::new();
        let mut unattributed_referent_count: u32 = 0;

        for d in old_ast.decls.ids() {
            let idx = d.index() as usize;
            let final_new = r_fwd[idx];
            if final_new != 0 {
                let d_prime = DeclId::new(final_new);
                forward.insert(d, d_prime);
                inverse.insert(d_prime, d);
                if is_explicit_move[idx] {
                    explicit_moves_out.insert(d);
                }
                continue;
            }
            if let Some(reason) = prop_unmapped[idx] {
                unmapped.insert(d, reason);
                continue;
            }
            // `d` was proposed in `C` (`initial_c_fwd[idx] != 0`) and evicted
            // during certification: classify deterministically against FINAL `R`.
            let cand_raw = initial_c_fwd[idx];
            if cand_raw == 0 {
                unmapped.insert(
                    d,
                    if is_synthesized_decl(old_ast, d) {
                        UnmappedReason::Synthesized
                    } else {
                        UnmappedReason::NoExtent
                    },
                );
                continue;
            }
            let cand = DeclId::new(cand_raw);
            let reason = classify_evicted_reason(
                old_ast,
                new_ast,
                &old_owners,
                &new_owners,
                &is_explicit_move,
                &r_fwd,
                &entity_poisoned,
                &stored_value_changed,
                old_answers,
                new_answers,
                &mut type_memo,
                memo_gen,
                d,
                cand,
            );
            if matches!(
                reason,
                UnmappedReason::ReferentUnmapped { referent: UnmappedReferent::Unattributed, .. }
            ) {
                unattributed_referent_count = unattributed_referent_count.saturating_add(1);
            }
            unmapped.insert(d, reason);
        }

        let map = DeclMap {
            forward,
            inverse,
            unmapped,
            explicit_moves: explicit_moves_out,
            unattributed_referent_count,
        };
        let stats = BuildStats { sweeps, entity_rounds, initial_candidates };
        (map, stats)
    }
}

/// True if `d` is a complete record definition in `ast`.
#[inline]
fn is_complete_record_def(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(d).kind(),
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    ) && ast.definition(d) == Some(d)
}

/// Rule `R-equal`: compares recorded semantic answers for `(old_d, new_d)`.
/// Returns `Some(ReferentReadKind)` on mismatch in specificity order:
/// `AccessOrSatisfaction` -> `Layout` -> `ConstantValue`.
#[allow(clippy::too_many_arguments)]
fn check_answers_mismatch(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_ans: Option<&DeclAnswers>,
    new_ans: Option<&DeclAnswers>,
) -> Option<ReferentReadKind> {
    let (o_sat, o_lay, o_val, o_ids) = match old_ans {
        Some(a) => (a.sat_digest, a.layout_digest, a.val_digest, a.val_ids.as_slice()),
        None => (0, 0, 0, &[][..]),
    };
    let (n_sat, n_lay, n_val, n_ids) = match new_ans {
        Some(a) => (a.sat_digest, a.layout_digest, a.val_digest, a.val_ids.as_slice()),
        None => (0, 0, 0, &[][..]),
    };
    if o_sat != n_sat {
        return Some(ReferentReadKind::AccessOrSatisfaction);
    }
    if o_lay != n_lay {
        return Some(ReferentReadKind::Layout);
    }
    if o_val != n_val || o_ids.len() != n_ids.len() {
        return Some(ReferentReadKind::ConstantValue);
    }
    for (&ov, &nv) in o_ids.iter().zip(n_ids) {
        if certify_const_value_pair(old_ast, new_ast, r_fwd, type_memo, memo_gen, ov, nv)
            != SigCheck::Equal
        {
            return Some(ReferentReadKind::ConstantValue);
        }
    }
    None
}

/// Stored-value comparison for kept `Var`s with constant initializers, kept
/// `EnumConstant`s, and complete/fixed `Enum` underlying integer types
/// (preserving layout-attributed typedef/alias sugar).
#[allow(clippy::too_many_arguments)]
fn check_stored_value_mismatch(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_d: DeclId,
    new_d: DeclId,
) -> Option<(ReferentReadKind, Option<DeclId>)> {
    match old_ast.decls.get(old_d).kind() {
        DeclKind::Var
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => {
            let os = old_ast.decls.var(old_d).map(|v| v.eval.state());
            let ns = new_ast.decls.var(new_d).map(|v| v.eval.state());
            match (os, ns) {
                (Some(VarEvalState::Value(ov)), Some(VarEvalState::Value(nv))) => {
                    if certify_const_value_pair(
                        old_ast, new_ast, r_fwd, type_memo, memo_gen, ov, nv,
                    ) != SigCheck::Equal
                    {
                        return Some((ReferentReadKind::ConstantValue, None));
                    }
                }
                (Some(VarEvalState::Value(_)), _) | (_, Some(VarEvalState::Value(_))) => {
                    return Some((ReferentReadKind::ConstantValue, None));
                }
                _ => {}
            }
        }
        DeclKind::EnumConstant => {
            let ov = old_ast.decls.enumerator(old_d).and_then(|e| e.value);
            let nv = new_ast.decls.enumerator(new_d).and_then(|e| e.value);
            match (ov, nv) {
                (Some(a), Some(b)) => {
                    if certify_const_value_pair(old_ast, new_ast, r_fwd, type_memo, memo_gen, a, b)
                        != SigCheck::Equal
                    {
                        return Some((ReferentReadKind::ConstantValue, None));
                    }
                }
                (Some(_), None) | (None, Some(_)) => {
                    return Some((ReferentReadKind::ConstantValue, None));
                }
                (None, None) => {}
            }
        }
        DeclKind::Enum => {
            let is_def = old_ast.definition(old_d) == Some(old_d)
                && new_ast.definition(new_d) == Some(new_d);
            let is_fixed =
                old_ast.decls.enumeration(old_d).is_some_and(|e| (e.flags & EnumData::FIXED) != 0)
                    || new_ast
                        .decls
                        .enumeration(new_d)
                        .is_some_and(|e| (e.flags & EnumData::FIXED) != 0);
            if is_def || is_fixed {
                let enum_int = |ast: &Ast, d: DeclId| {
                    let first = ast.first(d);
                    [d, first]
                        .into_iter()
                        .find_map(|e| ast.decls.enumeration(e).and_then(|x| x.int_type))
                };
                let oi = enum_int(old_ast, old_d);
                let ni = enum_int(new_ast, new_d);
                if let Err(blame) = certify_opt_storage_type_layout_stable(
                    old_ast, new_ast, r_fwd, type_memo, memo_gen, oi, ni,
                ) {
                    return Some((ReferentReadKind::Layout, blame));
                }
            }
        }
        _ => {}
    }
    None
}

/// True if `d` is an immutable compiler-predeclared declaration (no source
/// location and implicit, or predeclared ABI record) that cannot be altered by
/// user source edits.
fn is_immutable_builtin_decl(ast: &Ast, d: DeclId) -> bool {
    if d == ast.tu || is_predeclared_abi_record(ast, d) {
        return true;
    }
    let n = ast.decls.get(d);
    n.has(DeclFlags::IMPLICIT) && !n.loc().is_valid()
}

/// Collects direct `DeclId` mentions inside `d`'s AST definition (initializer,
/// bit-width, body, `static_assert` condition) for Stage D §4 attribution ONLY.
/// Bounded and deterministic; NEVER decides whether a declaration is mapped.
#[allow(clippy::too_many_lines)]
fn collect_decl_ast_refs(ast: &Ast, d: DeclId, out: &mut Vec<DeclId>) {
    use crate::stmt::StmtKind;
    let mut expr_stack: Vec<ExprId> = Vec::new();
    let mut stmt_stack: Vec<crate::ids::StmtId> = Vec::new();
    match ast.decls.get(d).kind() {
        DeclKind::Var
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => {
            if let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
                expr_stack.push(init);
            }
        }
        DeclKind::EnumConstant => {
            if let Some(init) = ast.decls.enumerator(d).and_then(|e| e.init) {
                expr_stack.push(init);
            }
        }
        DeclKind::Field => {
            if let Some(fd) = ast.decls.field(d) {
                if let Some(w) = fd.bit_width {
                    expr_stack.push(w);
                }
                if let Some(init) = fd.init {
                    expr_stack.push(init);
                }
            }
        }
        DeclKind::Function
        | DeclKind::CXXMethod
        | DeclKind::CXXConstructor
        | DeclKind::CXXDestructor
        | DeclKind::CXXConversion => {
            if let Some(body) = ast.decls.function(d).and_then(|f| f.body) {
                stmt_stack.push(body);
            }
        }
        DeclKind::StaticAssert => {
            if let Some(sa) = ast.decls.static_assert(d) {
                expr_stack.push(sa.cond);
            }
        }
        _ => {}
    }

    let mut stmt_budget = 4096usize;
    while let Some(s) = stmt_stack.pop() {
        if stmt_budget == 0 {
            break;
        }
        stmt_budget -= 1;
        match ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let items: Vec<crate::ids::StmtId> =
                    ast.lists.iter(ast.stmts.compound_body(s)).collect();
                for sub in items.into_iter().rev() {
                    stmt_stack.push(sub);
                }
            }
            StmtKind::ExprStmt => expr_stack.push(ast.stmts.expr_stmt_expr(s)),
            StmtKind::ReturnStmt => {
                if let Some(v) = ast.stmts.return_value(s) {
                    expr_stack.push(v);
                }
            }
            StmtKind::DeclStmt => {
                for ld in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)) {
                    if let Some(init) = ast.decls.var(ld).and_then(|v| v.init) {
                        expr_stack.push(init);
                    }
                }
            }
            StmtKind::IfStmt => {
                let d_if = ast.stmts.if_data(s);
                if let Some(e) = d_if.cond {
                    expr_stack.push(e);
                }
                if let Some(els) = d_if.els {
                    stmt_stack.push(els);
                }
                if let Some(then) = d_if.then {
                    stmt_stack.push(then);
                }
                if let Some(init) = d_if.init {
                    stmt_stack.push(init);
                }
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let lp = ast.stmts.loop_data(s);
                if let Some(c) = lp.cond {
                    expr_stack.push(c);
                }
                if let Some(inc) = lp.inc {
                    expr_stack.push(inc);
                }
                if let Some(body) = lp.body {
                    stmt_stack.push(body);
                }
                if let Some(init) = lp.init {
                    stmt_stack.push(init);
                }
            }
            StmtKind::SwitchStmt => {
                let sw = ast.stmts.switch_data(s);
                expr_stack.push(sw.cond);
                stmt_stack.push(sw.body);
                if let Some(init) = sw.init {
                    stmt_stack.push(init);
                }
            }
            StmtKind::CaseStmt => {
                let cd = ast.stmts.case_data(s);
                expr_stack.push(cd.lhs);
                if let Some(rhs) = cd.rhs {
                    expr_stack.push(rhs);
                }
                stmt_stack.push(cd.sub);
            }
            StmtKind::DefaultStmt => {
                stmt_stack.push(ast.stmts.default_sub(s));
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                stmt_stack.push(ast.stmts.sub_stmt(s));
            }
            StmtKind::CXXTryStmt => {
                let handlers: Vec<crate::ids::StmtId> =
                    ast.lists.iter(ast.stmts.try_handlers(s)).collect();
                for h in handlers.into_iter().rev() {
                    stmt_stack.push(ast.stmts.catch_block(h));
                }
                stmt_stack.push(ast.stmts.try_block(s));
            }
            _ => {}
        }
    }

    let mut expr_budget = 8192usize;
    let mut children = Vec::new();
    while let Some(e) = expr_stack.pop() {
        if expr_budget == 0 {
            break;
        }
        expr_budget -= 1;
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                out.push(ast.exprs.decl(e));
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(c) = DeclId::from_raw(n.a()) {
                    out.push(c);
                }
            }
            ExprKind::OffsetOfExpr => {
                if let Some((qt, _)) = ast.exprs.offsetof_designator(e)
                    && let Some(r) = ast.types.as_record(qt)
                {
                    out.push(ast.definition(r).unwrap_or(r));
                }
            }
            _ => {}
        }
        children.clear();
        ast.exprs.children_into(e, &ast.lists, &mut children);
        for c in children.drain(..).rev() {
            expr_stack.push(c);
        }
    }
}

/// Stage D §4 attribution: given a declaration `d` evicted with `read`, picks
/// the best explanatory [`UnmappedReferent`] against the FINAL certified `R`.
///
/// Order:
/// 1. A changed variable or enumerator (`stored_value_changed`) named by `d`.
/// 2. An unmapped/evicted declaration from `blame`, `old_answers.hints`, or
///    `d`'s AST references.
/// 3. [`UnmappedReferent::Unattributed`].
fn attribute_unmapped_referent(
    old_ast: &Ast,
    final_r_fwd: &[u32],
    stored_value_changed: &[bool],
    old_answers: &AnswerLog,
    d: DeclId,
    blame: Option<DeclId>,
) -> UnmappedReferent {
    let normalize = |cand: DeclId| -> Option<DeclId> {
        let idx = cand.index() as usize;
        if idx == 0 || idx >= final_r_fwd.len() || cand == d {
            return None;
        }
        let def = old_ast.definition(cand).unwrap_or(cand);
        let target = if def != d && final_r_fwd[def.index() as usize] == 0 { def } else { cand };
        if target == d
            || final_r_fwd[target.index() as usize] != 0
            || is_synthesized_decl(old_ast, target)
            || is_immutable_builtin_decl(old_ast, target)
        {
            return None;
        }
        Some(target)
    };

    let mut ast_refs = Vec::new();
    collect_decl_ast_refs(old_ast, d, &mut ast_refs);
    let hints = old_answers.get(d).map_or(&[][..], |a| a.hints.as_slice());

    // 1. A changed variable or enumerator (from stored-value comparison) named by `d`.
    for &r in ast_refs.iter().chain(hints.iter()) {
        if let Some(target) = normalize(r)
            && stored_value_changed[target.index() as usize]
        {
            return UnmappedReferent::Decl(target);
        }
    }

    // 2. Direct structural blame (e.g. R-record), attribution hints, or direct AST refs.
    if let Some(b) = blame
        && let Some(target) = normalize(b)
    {
        return UnmappedReferent::Decl(target);
    }
    for &r in hints.iter().chain(ast_refs.iter()) {
        if let Some(target) = normalize(r) {
            return UnmappedReferent::Decl(target);
        }
    }

    // 3. No single referent attributed — declaration remains unmapped.
    UnmappedReferent::Unattributed
}

#[allow(clippy::too_many_arguments)]
fn classify_evicted_reason(
    old_ast: &Ast,
    new_ast: &Ast,
    old_owners: &[Option<DeclId>],
    new_owners: &[Option<DeclId>],
    is_explicit_move: &[bool],
    final_r_fwd: &[u32],
    entity_poisoned: &[bool],
    stored_value_changed: &[bool],
    old_answers: &AnswerLog,
    new_answers: &AnswerLog,
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    d: DeclId,
    cand: DeclId,
) -> UnmappedReason {
    let idx = d.index() as usize;
    if !is_explicit_move[idx] && !owner_corresponds(old_owners, new_owners, final_r_fwd, d, cand) {
        return UnmappedReason::OwnerUnmapped;
    }
    if entity_poisoned[idx] {
        return UnmappedReason::Ambiguous;
    }
    let (sig_check, unmapped_ref) =
        certify_decl_pair_with_ref(old_ast, new_ast, final_r_fwd, type_memo, memo_gen, d, cand);
    match sig_check {
        SigCheck::SignatureChanged => UnmappedReason::SignatureChanged,
        SigCheck::ReferentUnmapped => UnmappedReason::ReferentUnmapped {
            referent: unmapped_ref.map_or(UnmappedReferent::Unattributed, UnmappedReferent::Decl),
            read: ReferentReadKind::Signature,
        },
        SigCheck::Equal => {
            if let Some(read) = check_answers_mismatch(
                old_ast,
                new_ast,
                final_r_fwd,
                type_memo,
                memo_gen,
                old_answers.get(d),
                new_answers.get(cand),
            ) {
                let referent = attribute_unmapped_referent(
                    old_ast,
                    final_r_fwd,
                    stored_value_changed,
                    old_answers,
                    d,
                    None,
                );
                return UnmappedReason::ReferentUnmapped { referent, read };
            }
            if let Some((read, blame)) = check_stored_value_mismatch(
                old_ast,
                new_ast,
                final_r_fwd,
                type_memo,
                memo_gen,
                d,
                cand,
            ) {
                let referent = attribute_unmapped_referent(
                    old_ast,
                    final_r_fwd,
                    stored_value_changed,
                    old_answers,
                    d,
                    blame,
                );
                return UnmappedReason::ReferentUnmapped { referent, read };
            }
            if is_complete_record_def(old_ast, d)
                && let Err(blame) = certify_record_layout_stable(
                    old_ast,
                    new_ast,
                    final_r_fwd,
                    type_memo,
                    memo_gen,
                    d,
                    cand,
                )
            {
                let referent = attribute_unmapped_referent(
                    old_ast,
                    final_r_fwd,
                    stored_value_changed,
                    old_answers,
                    d,
                    blame,
                );
                return UnmappedReason::ReferentUnmapped {
                    referent,
                    read: ReferentReadKind::Layout,
                };
            }
            if let Some(ti) = old_ast.template_info(d)
                && let Some(pat) = ti.pattern
            {
                if entity_poisoned[pat.index() as usize] {
                    return UnmappedReason::Ambiguous;
                }
                let pat_new_actual = new_ast.template_info(cand).and_then(|t| t.pattern);
                let pat_new_mapped = DeclId::from_raw(final_r_fwd[pat.index() as usize]);
                if pat_new_mapped.is_none() || pat_new_actual != pat_new_mapped {
                    return UnmappedReason::ReferentUnmapped {
                        referent: UnmappedReferent::Decl(pat),
                        read: ReferentReadKind::Signature,
                    };
                }
            }
            UnmappedReason::ReferentUnmapped {
                referent: UnmappedReferent::Unattributed,
                read: ReferentReadKind::Signature,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// WP-4032 condition (d): paste-floor validation
// ---------------------------------------------------------------------------

/// Compares two file locations in exact translation-unit token order
/// (analogous to clang's `SourceManager::isBeforeInTranslationUnit`).
/// Returns `true` iff `a` strictly precedes `b`.
///
/// Virtual `<built-in>` / `<command line>` preamble buffers (including `-D`,
/// `-U`, `-include`, and `-imacros` files included from them) execute before
/// the main file even though `Preprocessor::new` allocates them in
/// `SourceManager` after the main file; their root therefore ranks strictly
/// before the main file root.
pub fn is_before_in_tu(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    let ea = sm.expansion_loc(a);
    let eb = sm.expansion_loc(b);
    if !ea.is_file() || !eb.is_file() || ea == eb {
        return false;
    }
    let mut ca = include_chain(sm, ea);
    let mut cb = include_chain(sm, eb);
    ca.reverse();
    cb.reverse();
    if let (Some(&ra), Some(&rb)) = (ca.first(), cb.first()) {
        let rank_a = tu_root_rank(sm, ra);
        let rank_b = tu_root_rank(sm, rb);
        if rank_a != rank_b {
            return rank_a < rank_b;
        }
    }
    for (&la, &lb) in ca.iter().zip(&cb) {
        if la != lb {
            return la.to_raw() < lb.to_raw();
        }
    }
    ca.len() < cb.len()
}

#[expect(clippy::disallowed_methods, reason = "position: exact-path TU order check")]
fn tu_root_rank(sm: &SourceManager, root: Loc) -> u8 {
    if let Some((fid, _)) = sm.offset_of(root)
        && sm.is_virtual(fid)
        && matches!(sm.file_name(fid), "<built-in>" | "<command line>")
    {
        return 0;
    }
    1
}

#[expect(clippy::disallowed_methods, reason = "position: exact-path TU include chain")]
fn include_chain(sm: &SourceManager, mut loc: Loc) -> Vec<Loc> {
    let mut chain = Vec::with_capacity(4);
    for _ in 0..128 {
        if !loc.is_file() {
            break;
        }
        chain.push(loc);
        let inc = sm.include_loc(loc);
        if !inc.is_file() || inc == loc {
            break;
        }
        loc = inc;
    }
    chain
}

/// True if `text` contains at least one C++ preprocessing token (i.e., is not
/// exclusively ASCII whitespace and `//` or `/* ... */` comments).
fn contains_cpp_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                // Unterminated block comment counts as a token hazard.
                return true;
            }
        } else {
            return true;
        }
    }
    false
}

/// Enumerates every file range base `Loc` in `sm` paired with its `FileIdentity`.
fn all_file_range_bases(
    sm: &SourceManager,
    files: &BTreeMap<FileId, FileIdentity>,
) -> BTreeMap<FileIdentity, Vec<Loc>> {
    let mut out: BTreeMap<FileIdentity, Vec<Loc>> = BTreeMap::new();
    let limit = sm.file_loc_space_used();
    let mut cur: u64 = 1;
    while cur < limit {
        let Some(loc_raw) = u32::try_from(cur).ok() else {
            break;
        };
        let probe = Loc::from_raw(loc_raw);
        let Some((lo, hi)) = sm.entry_bounds(probe) else {
            cur += 1;
            continue;
        };
        if let Some((fid, _)) = sm.offset_of(lo)
            && let Some(ident) = files.get(&fid)
        {
            out.entry(ident.clone()).or_default().push(lo);
        }
        cur = u64::from(hi.to_raw()) + 1;
    }
    out
}

/// Validates a caller-supplied WP-4032 paste floor `floor` against `P` and the
/// requested `file_edits` (pre-parse). Returns `floor`'s first-token `Loc` in
/// `old_sm`.
#[allow(clippy::too_many_lines)]
pub fn validate_paste_floor_in_p(
    old_ast: &Ast,
    old_sm: &SourceManager,
    floor: DeclId,
    edits: &[(FileIdentity, PathBuf, &[TextReplacement])],
) -> Result<Loc, FloorViolation> {
    if floor.index() == 0 || floor.index() as usize > old_ast.decls.len() {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: format!("declaration id out of range (1..={})", old_ast.decls.len()),
        });
    }
    let n = old_ast.decls.get(floor);
    if n.kind() == DeclKind::TranslationUnit {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "TranslationUnit cannot be a paste floor".to_owned(),
        });
    }
    if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INJECTED) {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "implicit or synthesized declaration cannot be a paste floor".to_owned(),
        });
    }
    if matches!(
        old_ast.templ_link(floor).get(),
        Some((TemplLinkKind::Specialization | TemplLinkKind::MemberOfSpecialization, _))
    ) {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "template specialization/instantiation cannot be a paste floor".to_owned(),
        });
    }
    let lex_ctx = old_ast.decls.lexical_ctx(floor).or_else(|| n.ctx());
    let at_ns_scope = lex_ctx.is_some_and(|c| {
        matches!(
            old_ast.decls.get(c).kind(),
            DeclKind::TranslationUnit
                | DeclKind::Namespace
                | DeclKind::LinkageSpec
                | DeclKind::Export
        )
    });
    if !at_ns_scope {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "paste floor must be a namespace-scope declaration".to_owned(),
        });
    }
    let Some(ext) = old_ast.decl_extents.get(floor) else {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "paste floor declaration has no recorded §19 extent".to_owned(),
        });
    };
    if is_macro_made(old_ast, floor, ext) {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "macro-expanded declaration cannot be a paste floor".to_owned(),
        });
    }
    let floor_fr = match old_ast.decl_extents.decl_file_range(floor, old_sm) {
        Ok(fr) => fr,
        Err(e) => {
            return Err(FloorViolation::InvalidFloor {
                floor,
                detail: format!("paste floor lacks a contiguous file extent ({e:?})"),
            });
        }
    };
    let floor_loc_p = old_sm.expansion_loc(ext.full.lo);
    if !floor_loc_p.is_file() {
        return Err(FloorViolation::InvalidFloor {
            floor,
            detail: "paste floor start location is not a valid file location".to_owned(),
        });
    }

    // Condition (d) pre-check on P:
    // 1. No replacement in `floor`'s file may touch `floor`'s extent at all —
    //    including a pure insertion at `floor_start` or any replacement
    //    overlapping/modifying `[floor_start, floor_end)`.
    // 2. No pasted non-whitespace/non-comment token may precede `floor`'s
    //    first token in translation-unit source order.
    let old_files = build_file_id_map(old_sm);
    let old_bases = all_file_range_bases(old_sm, &old_files);
    let floor_ident = old_files.get(&floor_fr.file);
    let (floor_start, floor_end) = (floor_fr.start, floor_fr.end);
    for (ident, path, reps) in edits {
        if floor_ident == Some(ident) {
            for r in *reps {
                let inserts_at_floor_start = r.start == floor_start && r.end == floor_start;
                let overlaps_floor = r.start < floor_end && r.end > floor_start;
                let inserts_inside_floor =
                    r.start == r.end && r.start > floor_start && r.start < floor_end;
                if inserts_at_floor_start {
                    if contains_cpp_token(&r.text) {
                        return Err(FloorViolation::PastedTokenBeforeFloor {
                            floor,
                            file: path.clone(),
                            offset: r.start,
                        });
                    }
                    return Err(FloorViolation::FloorModified {
                        floor,
                        file: path.clone(),
                        offset: r.start,
                    });
                }
                if overlaps_floor || inserts_inside_floor {
                    return Err(FloorViolation::FloorModified {
                        floor,
                        file: path.clone(),
                        offset: r.start,
                    });
                }
            }
        }
        let Some(bases) = old_bases.get(ident) else {
            continue;
        };
        for r in *reps {
            if !contains_cpp_token(&r.text) {
                continue;
            }
            for &base in bases {
                if let Some(ins_loc) = old_sm.loc_in_range_of(base, r.start)
                    && (is_before_in_tu(old_sm, ins_loc, floor_loc_p) || ins_loc == floor_loc_p)
                {
                    return Err(FloorViolation::PastedTokenBeforeFloor {
                        floor,
                        file: path.clone(),
                        offset: r.start,
                    });
                }
            }
        }
    }

    Ok(floor_loc_p)
}

/// Validates WP-4032 condition (d) on the real `P'` after parsing and building
/// [`DeclMap`]: `floor` must exist intact in `P'` at its exact shifted extent
/// (untouched by edits, matching kind and name), and no moved declaration
/// target or new namespace opening in `P'` may land at or before `floor`'s
/// first token in `P'`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn validate_paste_floor_in_p_prime(
    old_ast: &Ast,
    old_sm: &SourceManager,
    new_ast: &Ast,
    new_sm: &SourceManager,
    decl_map: &DeclMap,
    edits: &[ResolvedFileEdit],
    moves: &[ResolvedMove],
    floor: DeclId,
) -> Result<(), FloorViolation> {
    let old_files = build_file_id_map(old_sm);
    let new_files = build_file_id_map(new_sm);
    let old_bases = all_file_range_bases(old_sm, &old_files);
    let new_bases = all_file_range_bases(new_sm, &new_files);

    // Verify `floor` still has a valid contiguous extent in P and was NOT
    // touched by any edit in `edits`.
    let Ok(old_fr) = old_ast.decl_extents.decl_file_range(floor, old_sm) else {
        return Err(FloorViolation::FloorUnlocated { floor });
    };
    let Some(orig_file) = old_files.get(&old_fr.file) else {
        return Err(FloorViolation::FloorUnlocated { floor });
    };
    let Some(old_ext) = old_ast.decl_extents.get(floor) else {
        return Err(FloorViolation::FloorUnlocated { floor });
    };
    let floor_reps =
        edits.iter().find(|e| &e.file == orig_file).map_or(&[][..], |e| &e.replacements);
    for r in floor_reps {
        let touches = (r.start == old_fr.start && r.end == old_fr.start)
            || (r.start < old_fr.end && r.end > old_fr.start)
            || (r.start == r.end && r.start > old_fr.start && r.start < old_fr.end);
        if touches {
            #[expect(clippy::disallowed_methods, reason = "position: exact-path floor diagnostic")]
            let file = PathBuf::from(old_sm.file_name(old_fr.file));
            return Err(FloorViolation::FloorModified { floor, file, offset: r.start });
        }
    }
    let shifted_start = shift_point_before(old_fr.start, floor_reps);
    let shifted_end = shifted_start.saturating_add(old_fr.end.saturating_sub(old_fr.start));
    let old_base = inclusion_range_base(old_sm, old_ext, old_fr.start);
    let Some(old_ord) =
        old_bases.get(orig_file).and_then(|v| v.iter().position(|&b| b.to_raw() == old_base))
    else {
        return Err(FloorViolation::FloorUnlocated { floor });
    };
    let floor_kind = old_ast.decls.get(floor).kind();
    let floor_name = portable_name(old_ast, floor);

    // Helper: verifies that `cand` in P' is the intact `floor` declaration
    // at `(orig_file, old_ord, shifted_start, shifted_end)` with matching
    // kind & name, returning its first-token `Loc` in `new_sm`.
    let verify_floor_candidate = |cand: DeclId| -> Option<Loc> {
        let cn = new_ast.decls.get(cand);
        if cn.kind() != floor_kind || cn.has(DeclFlags::IMPLICIT) || cn.has(DeclFlags::INJECTED) {
            return None;
        }
        if portable_name(new_ast, cand) != floor_name {
            return None;
        }
        let ext = new_ast.decl_extents.get(cand)?;
        if is_macro_made(new_ast, cand, ext) {
            return None;
        }
        let fr = new_ast.decl_extents.decl_file_range(cand, new_sm).ok()?;
        if new_files.get(&fr.file) != Some(orig_file)
            || fr.start != shifted_start
            || fr.end != shifted_end
        {
            return None;
        }
        let cand_base = inclusion_range_base(new_sm, ext, fr.start);
        let cand_ord = new_bases.get(orig_file)?.iter().position(|&b| b.to_raw() == cand_base)?;
        if cand_ord != old_ord {
            return None;
        }
        let loc = new_sm.expansion_loc(ext.full.lo);
        loc.is_file().then_some(loc)
    };

    // Locate intact `floor` in P':
    // - If `floor` is mapped in `decl_map`, `DeclMap` has already certified
    //   that `f_prime` is the untouched counterpart of `floor` (matching file,
    //   shifted extent, kind, name, and Invariant I).
    // - Otherwise, require a UNIQUE intact declaration in `new_ast` at `floor`'s
    //   exact `(orig_file, old_ord, shifted_start, shifted_end)` with matching
    //   kind and name. NEVER fall back to a raw byte offset without an intact
    //   matching declaration!
    let floor_loc_pp = if let Some(f_prime) = decl_map.get(floor)
        && let Some(ext) = new_ast.decl_extents.get(f_prime)
        && !is_macro_made(new_ast, f_prime, ext)
        && new_ast.decls.get(f_prime).kind() == floor_kind
        && portable_name(new_ast, f_prime) == floor_name
        && let Ok(fr) = new_ast.decl_extents.decl_file_range(f_prime, new_sm)
        && new_files.get(&fr.file) == Some(orig_file)
    {
        let loc = new_sm.expansion_loc(ext.full.lo);
        loc.is_file().then_some(loc)
    } else {
        let mut found: Option<Loc> = None;
        let mut ambiguous = false;
        for cand in new_ast.decls.ids() {
            if let Some(loc) = verify_floor_candidate(cand) {
                if found.is_some() {
                    ambiguous = true;
                    break;
                }
                found = Some(loc);
            }
        }
        if ambiguous { None } else { found }
    };

    let Some(floor_loc_pp) = floor_loc_pp else {
        return Err(FloorViolation::FloorUnlocated { floor });
    };

    // 1. Check every explicit MovedDecl target in P' (must be strictly after floor).
    for m in moves {
        if let Some(bases) = new_bases.get(&m.target_file) {
            for &base in bases {
                if let Some(target_loc) = new_sm.loc_in_range_of(base, m.target_start)
                    && (is_before_in_tu(new_sm, target_loc, floor_loc_pp)
                        || target_loc == floor_loc_pp)
                {
                    return Err(FloorViolation::MovedDeclBeforeFloor { floor, decl: m.decl });
                }
            }
        }
    }

    // 2. Check every genuinely NEW namespace opening in P' before `floor_loc_pp`.
    //    An existing namespace opening from P that happens to be unmapped in
    //    `DeclMap` (for example, macro-made `_GLIBCXX_BEGIN_NAMESPACE_CXX11`
    //    in an unedited system header) is NOT a new namespace opening!
    let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
        edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
    let mut existing_p_ns_openings: BTreeSet<(FileIdentity, u32, usize, PortableName)> =
        BTreeSet::new();
    for ns_old in old_ast.decls.ids() {
        if old_ast.decls.get(ns_old).kind() != DeclKind::Namespace
            || old_ast.decls.get(ns_old).has(DeclFlags::IMPLICIT)
        {
            continue;
        }
        let Some(ext) = old_ast.decl_extents.get(ns_old) else {
            continue;
        };
        let exp = old_sm.expansion_loc(ext.full.lo);
        if !exp.is_file() {
            continue;
        }
        let Some((fid, off)) = old_sm.offset_of(exp) else {
            continue;
        };
        let Some(file_id) = old_files.get(&fid) else {
            continue;
        };
        let base_raw = exp.to_raw().saturating_sub(off);
        let Some(ord) =
            old_bases.get(file_id).and_then(|v| v.iter().position(|&b| b.to_raw() == base_raw))
        else {
            continue;
        };
        let shifted_off = if let Some(&reps) = edit_map.get(file_id) {
            // If an edit overlaps the opening token itself, treat it as modified/new.
            if reps.iter().any(|r| r.start <= off && off < r.end) {
                continue;
            }
            shift_point_before(off, reps)
        } else {
            off
        };
        existing_p_ns_openings.insert((
            file_id.clone(),
            shifted_off,
            ord,
            portable_name(old_ast, ns_old),
        ));
    }

    for ns_prime in new_ast.decls.ids() {
        if new_ast.decls.get(ns_prime).kind() != DeclKind::Namespace {
            continue;
        }
        if decl_map.pre_image(ns_prime).is_some() {
            continue;
        }
        if new_ast.decls.get(ns_prime).has(DeclFlags::IMPLICIT) {
            continue;
        }
        let Some(ext) = new_ast.decl_extents.get(ns_prime) else {
            continue;
        };
        let ns_loc = new_sm.expansion_loc(ext.full.lo);
        if !ns_loc.is_file()
            || !(is_before_in_tu(new_sm, ns_loc, floor_loc_pp) || ns_loc == floor_loc_pp)
        {
            continue;
        }
        let is_existing = new_sm.offset_of(ns_loc).is_some_and(|(fid, off)| {
            new_files.get(&fid).is_some_and(|file_id| {
                let base_raw = ns_loc.to_raw().saturating_sub(off);
                new_bases
                    .get(file_id)
                    .and_then(|v| v.iter().position(|&b| b.to_raw() == base_raw))
                    .is_some_and(|ord| {
                        existing_p_ns_openings.contains(&(
                            file_id.clone(),
                            off,
                            ord,
                            portable_name(new_ast, ns_prime),
                        ))
                    })
            })
        });
        if !is_existing {
            return Err(FloorViolation::NewNamespaceBeforeFloor { floor, namespace: ns_prime });
        }
    }

    Ok(())
}

fn shift_point_before(pt: u32, reps: &[TextReplacement]) -> u32 {
    let mut delta: i64 = 0;
    for r in reps {
        if r.end <= pt {
            delta += (r.text.len() as i64) - i64::from(r.end - r.start);
        } else {
            break;
        }
    }
    shift_u32(pt, delta).unwrap_or(pt)
}

// ---------------------------------------------------------------------------
// Dense file interner, sorted extent merge (M1), and moved-block index (M1)
// ---------------------------------------------------------------------------

struct FileInterner {
    by_ident: BTreeMap<FileIdentity, u32>,
}

impl FileInterner {
    fn build(
        old_files: &BTreeMap<FileId, FileIdentity>,
        new_files: &BTreeMap<FileId, FileIdentity>,
        moves: &[ResolvedMove],
    ) -> Self {
        let mut all: BTreeSet<FileIdentity> = BTreeSet::new();
        for f in old_files.values() {
            all.insert(f.clone());
        }
        for f in new_files.values() {
            all.insert(f.clone());
        }
        for m in moves {
            all.insert(m.target_file.clone());
        }
        let by_ident = all.into_iter().enumerate().map(|(i, f)| (f, i as u32)).collect();
        Self { by_ident }
    }

    fn get(&self, ident: &FileIdentity) -> Option<u32> {
        self.by_ident.get(ident).copied()
    }
}

#[derive(Clone, Copy, Debug)]
struct NewExtentRec {
    file_idx: u32,
    inc_ord: u32,
    start: u32,
    end: u32,
    kind: u8,
    decl: DeclId,
    own: Option<ByteRange>,
    name_range: Option<ByteRange>,
    fr_file: FileId,
}

#[derive(Clone, Copy, Debug)]
struct OldKeptRec {
    file_idx: u32,
    inc_ord: u32,
    new_start: u32,
    new_end: u32,
    kind: u8,
    decl: DeclId,
    old_fr: crate::decl_extents::FileRange,
    subs: SubRanges,
}

struct MovedInteriorItem {
    decl: DeclId,
    start: u32,
    end: u32,
    kind: DeclKind,
    blk_idx: usize,
}

#[derive(Clone, Copy)]
enum MatchOutcome {
    Unique(DeclId),
    None,
    Ambiguous,
}

fn build_new_extent_table(
    new_ast: &Ast,
    new_sm: &SourceManager,
    new_files: &BTreeMap<FileId, FileIdentity>,
    file_intern: &FileInterner,
    new_inc_ranks: &BTreeMap<(FileIdentity, u32), u32>,
) -> Vec<NewExtentRec> {
    let mut recs = Vec::with_capacity(new_ast.decls.len());
    for d in new_ast.decls.ids() {
        if d == new_ast.tu {
            continue;
        }
        let Some(ext) = new_ast.decl_extents.get(d) else {
            continue;
        };
        if is_macro_made(new_ast, d, ext) {
            continue;
        }
        let Ok(fr) = new_ast.decl_extents.decl_file_range(d, new_sm) else {
            continue;
        };
        let Some(file) = new_files.get(&fr.file) else {
            continue;
        };
        let Some(file_idx) = file_intern.get(file) else {
            continue;
        };
        let inc_ord = inclusion_ord_of(new_sm, ext, fr.start, file, new_inc_ranks).unwrap_or(0);
        recs.push(NewExtentRec {
            file_idx,
            inc_ord,
            start: fr.start,
            end: fr.end,
            kind: new_ast.decls.get(d).kind() as u8,
            decl: d,
            own: own_file_range(ext, new_sm),
            name_range: name_file_range(ext, new_sm),
            fr_file: fr.file,
        });
    }
    recs.sort_unstable_by_key(|r| (r.file_idx, r.start, r.end, r.kind, r.inc_ord, r.decl));
    recs
}

/// Checks byte equality (`I-anchor`) for a kept declaration: exact extent
/// bytes for normal declarations; header `[start..lbrace_end]` and closing `}`
/// for braced scopes (`Namespace`/`LinkageSpec`/`Export`) whose interior was
/// edited.
#[allow(clippy::too_many_arguments)]
fn kept_bytes_match(
    old_ast: &Ast,
    old_sm: &SourceManager,
    old_d: DeclId,
    old_ext: &DeclExtent,
    old_fr: crate::decl_extents::FileRange,
    new_sm: &SourceManager,
    new_ext: &DeclExtent,
    new_fr: crate::decl_extents::FileRange,
) -> bool {
    let old_src = old_sm.text(old_fr.file).as_bytes();
    let new_src = new_sm.text(new_fr.file).as_bytes();
    let (os, oe) = (old_fr.start as usize, old_fr.end as usize);
    let (ns, ne) = (new_fr.start as usize, new_fr.end as usize);
    if oe > old_src.len() || ne > new_src.len() || os > oe || ns > ne {
        return false;
    }
    let kind = old_ast.decls.get(old_d).kind();
    if matches!(kind, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
        && old_ext.body.lo.is_valid()
        && old_ext.body.hi.is_valid()
        && new_ext.body.lo.is_valid()
        && new_ext.body.hi.is_valid()
        && let (Ok(ob), Ok(nb)) = (
            crate::decl_extents::DeclExtents::span_file_range(old_ext.body, old_sm),
            crate::decl_extents::DeclExtents::span_file_range(new_ext.body, new_sm),
        )
    {
        let olb = ob.start.saturating_add(1) as usize;
        let orb = ob.end.saturating_sub(1) as usize;
        let nlb = nb.start.saturating_add(1) as usize;
        let nrb = nb.end.saturating_sub(1) as usize;
        if os <= olb && olb <= orb && orb <= oe && ns <= nlb && nlb <= nrb && nrb <= ne {
            return old_src[os..olb] == new_src[ns..nlb] && old_src[orb..oe] == new_src[nrb..ne];
        }
    }
    old_src[os..oe] == new_src[ns..ne]
}

/// Linear two-pointer merge of sorted kept `P` extents against sorted `P'`
/// extents (M1 fix), verifying portable name, inclusion ordinal, exact source
/// bytes (`I-anchor`), and narrowing sub-ranges.
#[allow(clippy::too_many_arguments)]
fn propose_kept_via_merge(
    old_ast: &Ast,
    old_sm: &SourceManager,
    new_ast: &Ast,
    new_sm: &SourceManager,
    kept_recs: &mut [OldKeptRec],
    new_extents: &[NewExtentRec],
    reverse_order: bool,
    proposals: &mut BTreeMap<DeclId, Vec<DeclId>>,
    prop_unmapped: &mut [Option<UnmappedReason>],
) {
    kept_recs
        .sort_unstable_by_key(|r| (r.file_idx, r.new_start, r.new_end, r.kind, r.inc_ord, r.decl));

    // Two-pointer linear merge on `(file_idx, start, end, kind)`.
    let mut j = 0usize;
    let mut matched_buckets: Vec<(usize, usize, usize)> = Vec::with_capacity(kept_recs.len());
    let mut i = 0usize;
    while i < kept_recs.len() {
        let key = (
            kept_recs[i].file_idx,
            kept_recs[i].new_start,
            kept_recs[i].new_end,
            kept_recs[i].kind,
        );
        let i_start = i;
        while i < kept_recs.len()
            && (
                kept_recs[i].file_idx,
                kept_recs[i].new_start,
                kept_recs[i].new_end,
                kept_recs[i].kind,
            ) == key
        {
            i += 1;
        }
        while j < new_extents.len()
            && (
                new_extents[j].file_idx,
                new_extents[j].start,
                new_extents[j].end,
                new_extents[j].kind,
            ) < key
        {
            j += 1;
        }
        let j_start = j;
        while j < new_extents.len()
            && (
                new_extents[j].file_idx,
                new_extents[j].start,
                new_extents[j].end,
                new_extents[j].kind,
            ) == key
        {
            j += 1;
        }
        for k in i_start..i {
            matched_buckets.push((k, j_start, j));
        }
    }

    if reverse_order {
        matched_buckets.reverse();
    }

    for (k, j_start, j_end) in matched_buckets {
        let rec = &kept_recs[k];
        if j_start == j_end {
            prop_unmapped[rec.decl.index() as usize] = Some(UnmappedReason::NoCounterpart);
            continue;
        }
        let slice = &new_extents[j_start..j_end];
        let old_ext = old_ast.decl_extents.get(rec.decl).expect("kept rec has extent");
        let pname = portable_name(old_ast, rec.decl);
        let mut cands: Vec<&NewExtentRec> = slice
            .iter()
            .filter(|ne| {
                ne.inc_ord == rec.inc_ord
                    && portable_name(new_ast, ne.decl) == pname
                    && new_ast.decl_extents.get(ne.decl).is_some_and(|new_ext| {
                        let new_fr = crate::decl_extents::FileRange {
                            file: ne.fr_file,
                            start: ne.start,
                            end: ne.end,
                        };
                        kept_bytes_match(
                            old_ast, old_sm, rec.decl, old_ext, rec.old_fr, new_sm, new_ext, new_fr,
                        )
                    })
            })
            .collect();
        narrow_candidates(&mut cands, rec.subs);
        match cands.as_slice() {
            [] => {
                prop_unmapped[rec.decl.index() as usize] = Some(UnmappedReason::NoCounterpart);
            }
            [one] => {
                proposals.entry(one.decl).or_default().push(rec.decl);
            }
            _ => {
                prop_unmapped[rec.decl.index() as usize] = Some(UnmappedReason::Ambiguous);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_in_extent_table(
    new_ast: &Ast,
    new_extents: &[NewExtentRec],
    file_idx: u32,
    want_inc: Option<u32>,
    start: u32,
    end: u32,
    kind: u8,
    want_name: &PortableName,
    want_subs: SubRanges,
) -> MatchOutcome {
    let key = (file_idx, start, end, kind);
    let lo = new_extents.partition_point(|r| (r.file_idx, r.start, r.end, r.kind) < key);
    if lo >= new_extents.len() {
        return MatchOutcome::None;
    }
    let mut hi = lo;
    while hi < new_extents.len()
        && (
            new_extents[hi].file_idx,
            new_extents[hi].start,
            new_extents[hi].end,
            new_extents[hi].kind,
        ) == key
    {
        hi += 1;
    }
    if lo == hi {
        return MatchOutcome::None;
    }
    let mut cands: Vec<&NewExtentRec> = new_extents[lo..hi]
        .iter()
        .filter(|ne| {
            want_inc.is_none_or(|inc| ne.inc_ord == inc)
                && &portable_name(new_ast, ne.decl) == want_name
        })
        .collect();
    narrow_candidates(&mut cands, want_subs);
    match cands.as_slice() {
        [] => MatchOutcome::None,
        [one] => MatchOutcome::Unique(one.decl),
        _ => MatchOutcome::Ambiguous,
    }
}

fn narrow_candidates(cands: &mut Vec<&NewExtentRec>, want: SubRanges) {
    if cands.len() > 1
        && let Some(own) = want.own
    {
        let narrowed: Vec<&NewExtentRec> =
            cands.iter().copied().filter(|e| e.own == Some(own)).collect();
        if !narrowed.is_empty() {
            *cands = narrowed;
        }
    }
    if cands.len() > 1
        && let Some(nr) = want.name
    {
        let narrowed: Vec<&NewExtentRec> =
            cands.iter().copied().filter(|e| e.name_range == Some(nr)).collect();
        if !narrowed.is_empty() {
            *cands = narrowed;
        }
    }
}

/// M1 fix: per-file sorted moved-block interval list with prefix-max `end`,
/// supporting O(log K) innermost-containing-block lookup instead of O(K).
struct MovedBlock {
    decl: DeclId,
    orig_start: u32,
    orig_end: u32,
    target_file: FileIdentity,
    rigid_delta: Option<i64>,
}

struct PerFileBlocks {
    /// Indices into `MovedBlockIndex::blocks`, sorted by `(orig_start, orig_end)`.
    entries: Vec<(u32, u32, usize)>,
    /// `prefix_max_end[i] = max_{j <= i} entries[j].1`.
    prefix_max_end: Vec<u32>,
}

struct MovedBlockIndex {
    blocks: Vec<MovedBlock>,
    by_file: BTreeMap<FileIdentity, PerFileBlocks>,
}

impl MovedBlockIndex {
    fn build(
        old_ast: &Ast,
        old_sm: &SourceManager,
        old_files: &BTreeMap<FileId, FileIdentity>,
        moves: &[ResolvedMove],
    ) -> Self {
        let mut raw: Vec<(FileIdentity, MovedBlock)> = Vec::with_capacity(moves.len());
        for m in moves {
            if m.decl.index() == 0 || m.decl.index() as usize > old_ast.decls.len() {
                continue;
            }
            if let Some(ext) = old_ast.decl_extents.get(m.decl)
                && !is_macro_made(old_ast, m.decl, ext)
                && let Ok(fr) = old_ast.decl_extents.decl_file_range(m.decl, old_sm)
                && let Some(orig_file) = old_files.get(&fr.file)
            {
                let orig_len = fr.end.saturating_sub(fr.start);
                let target_len = m.target_end.saturating_sub(m.target_start);
                let rigid_delta = (orig_len == target_len)
                    .then(|| i64::from(m.target_start) - i64::from(fr.start));
                raw.push((
                    orig_file.clone(),
                    MovedBlock {
                        decl: m.decl,
                        orig_start: fr.start,
                        orig_end: fr.end,
                        target_file: m.target_file.clone(),
                        rigid_delta,
                    },
                ));
            }
        }
        // Sort blocks by span length ascending so innermost wins on tie-break.
        raw.sort_by_key(|(_, b)| (b.orig_end - b.orig_start, b.orig_start, b.decl));
        let mut blocks = Vec::with_capacity(raw.len());
        let mut per_file_entries: BTreeMap<FileIdentity, Vec<(u32, u32, usize)>> = BTreeMap::new();
        for (file, blk) in raw {
            let idx = blocks.len();
            per_file_entries.entry(file).or_default().push((blk.orig_start, blk.orig_end, idx));
            blocks.push(blk);
        }
        let mut by_file = BTreeMap::new();
        for (file, mut entries) in per_file_entries {
            entries.sort_unstable_by_key(|&(s, e, idx)| (s, e, idx));
            let mut prefix_max_end = Vec::with_capacity(entries.len());
            let mut cur_max = 0u32;
            for &(_, e, _) in &entries {
                cur_max = cur_max.max(e);
                prefix_max_end.push(cur_max);
            }
            by_file.insert(file, PerFileBlocks { entries, prefix_max_end });
        }
        Self { blocks, by_file }
    }

    fn block(&self, idx: usize) -> &MovedBlock {
        &self.blocks[idx]
    }

    /// Finds the innermost moved block strictly containing `(orig_file, start..end)`
    /// (excluding `d` itself) in `O(log K + nesting_depth)`.
    fn find_containing_idx(
        &self,
        d: DeclId,
        orig_file: &FileIdentity,
        start: u32,
        end: u32,
    ) -> Option<usize> {
        let pf = self.by_file.get(orig_file)?;
        // First entry with `orig_start > start`.
        let hi = pf.entries.partition_point(|&(s, _, _)| s <= start);
        if hi == 0 {
            return None;
        }
        let mut best: Option<(u32, usize)> = None;
        let mut i = hi;
        while i > 0 {
            i -= 1;
            if pf.prefix_max_end[i] < end {
                break;
            }
            let (bs, be, idx) = pf.entries[i];
            if bs <= start && end <= be {
                let blk = &self.blocks[idx];
                if blk.decl != d {
                    let span = be - bs;
                    if best.is_none_or(|(best_span, best_idx)| {
                        span < best_span || (span == best_span && idx < best_idx)
                    }) {
                        best = Some((span, idx));
                    }
                }
            }
        }
        best.map(|(_, idx)| idx)
    }

    fn find_containing(
        &self,
        d: DeclId,
        orig_file: &FileIdentity,
        start: u32,
        end: u32,
    ) -> Option<&MovedBlock> {
        self.find_containing_idx(d, orig_file, start, end).map(|i| &self.blocks[i])
    }

    fn find_containing_offset(&self, orig_file: &FileIdentity, off: u32) -> Option<&MovedBlock> {
        let pf = self.by_file.get(orig_file)?;
        let hi = pf.entries.partition_point(|&(s, _, _)| s <= off);
        if hi == 0 {
            return None;
        }
        let mut best: Option<(u32, usize)> = None;
        let mut i = hi;
        while i > 0 {
            i -= 1;
            if pf.prefix_max_end[i] < off {
                break;
            }
            let (bs, be, idx) = pf.entries[i];
            if bs <= off && off <= be {
                let span = be - bs;
                if best.is_none_or(|(best_span, best_idx)| {
                    span < best_span || (span == best_span && idx < best_idx)
                }) {
                    best = Some((span, idx));
                }
            }
        }
        best.map(|(_, idx)| &self.blocks[idx])
    }
}

// ---------------------------------------------------------------------------
// Owner table, I-owner, and stratified I-entity checks
// ---------------------------------------------------------------------------

/// Builds the direct semantic owner table (`decl_index -> Option<owner>`) for
/// every declaration in `ast`, covering all structural ownership edges in
/// Kiln's AST (template -> pattern, template/partial-spec/TTP -> template
/// params, function -> params, using -> shadows, lambda closure -> owner,
/// structured binding -> decomposition var, implicit deduction guide -> class
/// template, TU builtins -> TU, and semantic/lexical `ctx`).
fn build_decl_owners(ast: &Ast) -> Vec<Option<DeclId>> {
    let mut owners = vec![None; ast.decls.len() + 1];

    // 1. Structural ownership lists (highest precedence).
    for d in ast.decls.ids() {
        if let Some(ti) = ast.template_info(d) {
            if let Some(pat) = ti.pattern {
                owners[pat.index() as usize] = Some(d);
            }
            for &raw in ast.lists.get(ast.templates.param_list(ti.params).params) {
                owners[DeclId::new(raw).index() as usize] = Some(d);
            }
        }
        if let Some((_, ps)) = ast.partial_spec_info(d) {
            for &raw in ast.lists.get(ast.templates.param_list(ps.params).params) {
                owners[DeclId::new(raw).index() as usize] = Some(d);
            }
        }
        if let Some(tp) = ast.template_parm(d)
            && let Some(sub) = tp.params
        {
            for &raw in ast.lists.get(ast.templates.param_list(sub).params) {
                owners[DeclId::new(raw).index() as usize] = Some(d);
            }
        }
        if let Some(fn_data) = ast.decls.function(d) {
            for &raw in ast.lists.get(fn_data.params) {
                owners[DeclId::new(raw).index() as usize] = Some(d);
            }
        }
        for shadow in ast.using_shadows(d) {
            owners[shadow.index() as usize] = Some(d);
        }
        if let Some(owner) = ast.closure_owner(d) {
            owners[d.index() as usize] = Some(owner);
        }
        if let Some(decomp) = ast.decls.binding_decomp(d) {
            owners[d.index() as usize] = Some(decomp);
        }
        if let Some((tmpl, _)) = implicit_guide_target(ast, d) {
            owners[d.index() as usize] = Some(tmpl);
        }
        if is_tu_builtin_decl(ast, d).is_some() {
            owners[d.index() as usize] = Some(ast.tu);
        }
    }

    // 2. Fallback to semantic (else lexical) context for members, locals, and scopes.
    for d in ast.decls.ids() {
        if d == ast.tu || owners[d.index() as usize].is_some() {
            continue;
        }
        let n = ast.decls.get(d);
        let owner = n.ctx().or_else(|| ast.decls.lexical_ctx(d));
        if owner != Some(d) {
            owners[d.index() as usize] = owner;
        }
    }

    // 3. `LinkageSpec` (`extern "C"` / `extern "C++"`) is a transparent context
    //    ([dcl.link]/2, `Ast::redecl_context`), not a semantic owner; macro-made
    //    `__BEGIN_DECLS` wrappers must not cascade `OwnerUnmapped` to C headers.
    //    Language linkage itself is certified directly in `I-sig` via
    //    `Ast::in_extern_c_context`.
    for slot in &mut owners {
        let mut hops = 0u32;
        while let Some(o) = *slot
            && ast.decls.get(o).kind() == DeclKind::LinkageSpec
            && hops < 64
        {
            *slot = ast.decls.get(o).ctx();
            hops += 1;
        }
    }

    owners
}

#[inline]
fn owner_corresponds(
    old_owners: &[Option<DeclId>],
    new_owners: &[Option<DeclId>],
    r_fwd: &[u32],
    old_d: DeclId,
    new_d: DeclId,
) -> bool {
    let Some(old_owner) = old_owners.get(old_d.index() as usize).copied().flatten() else {
        return new_owners.get(new_d.index() as usize).copied().flatten().is_none();
    };
    let expected = DeclId::from_raw(r_fwd.get(old_owner.index() as usize).copied().unwrap_or(0));
    let actual = new_owners.get(new_d.index() as usize).copied().flatten();
    expected.is_some() && actual == expected
}

/// Checks `I-entity` on the current relation `r_fwd`: at redeclaration-group
/// level (`Ast::first`), every `P` entity's mapped declarations must land in
/// one `P'` entity, and every `P'` entity must receive from at most one `P`
/// entity. Returns all surviving `P` `DeclId`s belonging to any violating group
/// (in ascending `DeclId` order).
fn find_entity_violations(old_ast: &Ast, new_ast: &Ast, r_fwd: &[u32]) -> Vec<DeclId> {
    let mut p_group_to_pp: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();
    let mut pp_group_to_p: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();

    for (idx, &new_raw) in r_fwd.iter().enumerate().skip(1) {
        if new_raw == 0 {
            continue;
        }
        let old_d = DeclId::new(idx as u32);
        let new_d = DeclId::new(new_raw);
        let old_first = old_ast.first(old_d);
        let new_first = new_ast.first(new_d);
        p_group_to_pp.entry(old_first).or_default().insert(new_first);
        pp_group_to_p.entry(new_first).or_default().insert(old_first);
    }

    let mut bad_old_groups: BTreeSet<DeclId> = BTreeSet::new();
    let mut bad_new_groups: BTreeSet<DeclId> = BTreeSet::new();
    for (old_first, new_set) in &p_group_to_pp {
        if new_set.len() > 1 {
            bad_old_groups.insert(*old_first);
        }
    }
    for (new_first, old_set) in &pp_group_to_p {
        if old_set.len() > 1 {
            bad_new_groups.insert(*new_first);
        }
    }
    if bad_old_groups.is_empty() && bad_new_groups.is_empty() {
        return Vec::new();
    }

    let mut poisoned = Vec::new();
    for (idx, &new_raw) in r_fwd.iter().enumerate().skip(1) {
        if new_raw == 0 {
            continue;
        }
        let old_d = DeclId::new(idx as u32);
        let new_d = DeclId::new(new_raw);
        if bad_old_groups.contains(&old_ast.first(old_d))
            || bad_new_groups.contains(&new_ast.first(new_d))
        {
            poisoned.push(old_d);
        }
    }
    poisoned
}

// ---------------------------------------------------------------------------
// Pass 2: Owner-mapped implicit / synthesized candidates (purely structural)
// ---------------------------------------------------------------------------

struct Pass2Ctx<'a> {
    old_ast: &'a Ast,
    old_sm: &'a SourceManager,
    old_files: &'a BTreeMap<FileId, FileIdentity>,
    new_ast: &'a Ast,
    new_sm: &'a SourceManager,
    new_files: &'a BTreeMap<FileId, FileIdentity>,
    edit_map: &'a BTreeMap<&'a FileIdentity, &'a [TextReplacement]>,
    moved_blocks: &'a MovedBlockIndex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct GuideSigKey {
    kind: u8,
    param_count: usize,
    explicit: bool,
    variadic: bool,
}

struct Pass2Index {
    old_guides: BTreeMap<(DeclId, GuideSigKey), Vec<DeclId>>,
    new_guides: BTreeMap<(DeclId, GuideSigKey), Vec<DeclId>>,
    old_lambdas: BTreeMap<DeclId, Vec<DeclId>>,
    new_lambdas: BTreeMap<DeclId, Vec<DeclId>>,
    old_builtins: BTreeMap<(u8, PortableName), Vec<DeclId>>,
    new_builtins: BTreeMap<(u8, PortableName), Vec<DeclId>>,
}

fn implicit_guide_target(ast: &Ast, d: DeclId) -> Option<(DeclId, GuideSigKey)> {
    let n = ast.decls.get(d);
    let guide_fn = match n.kind() {
        DeclKind::CXXDeductionGuide => {
            if !n.has(DeclFlags::IMPLICIT) || ast.described_template(d).is_some() {
                return None;
            }
            d
        }
        DeclKind::FunctionTemplate => {
            let pat = ast.template_info(d)?.pattern?;
            let pn = ast.decls.get(pat);
            if pn.kind() != DeclKind::CXXDeductionGuide || !pn.has(DeclFlags::IMPLICIT) {
                return None;
            }
            pat
        }
        _ => return None,
    };
    let DeclNameView::DeductionGuide(tmpl) = ast.names.view(ast.decls.get(guide_fn).name()) else {
        return None;
    };
    let fn_data = ast.decls.function(guide_fn)?;
    let key = GuideSigKey {
        kind: n.kind() as u8,
        param_count: ast.lists.get(fn_data.params).len(),
        explicit: fn_data.spec.is_explicit(),
        variadic: fn_data.spec.is_variadic(),
    };
    Some((ast.first(tmpl), key))
}

fn is_tu_builtin_decl(ast: &Ast, d: DeclId) -> Option<(u8, PortableName)> {
    if ast.decl_extents.get(d).is_some() {
        return None;
    }
    let n = ast.decls.get(d);
    if !n.has(DeclFlags::IMPLICIT) && n.kind() != DeclKind::BuiltinTemplate {
        return None;
    }
    let ctx = n.ctx()?;
    if ast.redecl_context(ctx) != ast.tu {
        return None;
    }
    let pname = portable_name(ast, d);
    let matches_builtin = match &pname {
        PortableName::Ident(s) => {
            s.starts_with("__builtin_")
                || n.kind() == DeclKind::BuiltinTemplate
                || !n.loc().is_valid()
        }
        _ => false,
    };
    matches_builtin.then_some((n.kind() as u8, pname))
}

fn build_pass2_index(old_ast: &Ast, new_ast: &Ast) -> Pass2Index {
    let mut old_guides: BTreeMap<(DeclId, GuideSigKey), Vec<DeclId>> = BTreeMap::new();
    let mut new_guides: BTreeMap<(DeclId, GuideSigKey), Vec<DeclId>> = BTreeMap::new();
    let mut old_lambdas: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
    let mut new_lambdas: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
    let mut old_builtins: BTreeMap<(u8, PortableName), Vec<DeclId>> = BTreeMap::new();
    let mut new_builtins: BTreeMap<(u8, PortableName), Vec<DeclId>> = BTreeMap::new();

    for d in old_ast.decls.ids() {
        if let Some(k) = implicit_guide_target(old_ast, d) {
            old_guides.entry(k).or_default().push(d);
        }
        if old_ast.closure_lambda(d).is_some()
            && let Some(owner) = old_ast.closure_owner(d)
        {
            old_lambdas.entry(owner).or_default().push(d);
        }
        if let Some(bk) = is_tu_builtin_decl(old_ast, d) {
            old_builtins.entry(bk).or_default().push(d);
        }
    }
    for d in new_ast.decls.ids() {
        if let Some(k) = implicit_guide_target(new_ast, d) {
            new_guides.entry(k).or_default().push(d);
        }
        if new_ast.closure_lambda(d).is_some()
            && let Some(owner) = new_ast.closure_owner(d)
        {
            new_lambdas.entry(owner).or_default().push(d);
        }
        if let Some(bk) = is_tu_builtin_decl(new_ast, d) {
            new_builtins.entry(bk).or_default().push(d);
        }
    }

    Pass2Index { old_guides, new_guides, old_lambdas, new_lambdas, old_builtins, new_builtins }
}

fn shifted_loc_in_p_prime(ctx: &Pass2Ctx<'_>, loc: Loc) -> Option<(FileIdentity, u32)> {
    if !loc.is_valid() || loc.is_macro() {
        return None;
    }
    let (fid, off) = ctx.old_sm.offset_of(loc)?;
    let orig_file = ctx.old_files.get(&fid)?;
    if let Some(blk) = ctx.moved_blocks.find_containing_offset(orig_file, off) {
        let delta = blk.rigid_delta?;
        return Some((blk.target_file.clone(), shift_u32(off, delta)?));
    }
    let new_off = if let Some(&reps) = ctx.edit_map.get(orig_file) {
        match shift_range(off, off, reps) {
            ShiftOutcome::Shifted(ns, _) => ns,
            _ => return None,
        }
    } else {
        off
    };
    Some((orig_file.clone(), new_off))
}

fn loc_in_new_sm(ctx: &Pass2Ctx<'_>, loc: Loc) -> Option<(FileIdentity, u32)> {
    if !loc.is_valid() || loc.is_macro() {
        return None;
    }
    let (fid, off) = ctx.new_sm.offset_of(loc)?;
    Some((ctx.new_files.get(&fid)?.clone(), off))
}

fn run_pass2_implicits_dense(
    ctx: &Pass2Ctx<'_>,
    idx: &Pass2Index,
    mut remaining: Vec<DeclId>,
    c_fwd: &mut [u32],
    c_inv: &mut [u32],
    prop_unmapped: &mut [Option<UnmappedReason>],
    conflicted: &mut [bool],
) {
    let mut ambiguous_deferred: BTreeSet<DeclId> = BTreeSet::new();
    for _ in 0..5 {
        let mut pass_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        let mut next_remaining = Vec::new();
        for &d in &remaining {
            let di = d.index() as usize;
            if c_fwd[di] != 0 || prop_unmapped[di].is_some() {
                continue;
            }
            match match_owner_mapped_implicit(ctx, idx, d, c_fwd) {
                ImplicitMatch::Unique(d_prime) => {
                    pass_proposals.entry(d_prime).or_default().push(d);
                }
                ImplicitMatch::Ambiguous => {
                    ambiguous_deferred.insert(d);
                }
                ImplicitMatch::None => {
                    next_remaining.push(d);
                }
            }
        }
        let progressed = !pass_proposals.is_empty();
        commit_proposals_dense(pass_proposals, c_fwd, c_inv, prop_unmapped, conflicted);
        remaining = next_remaining;
        if !progressed {
            break;
        }
    }
    for d in ambiguous_deferred {
        let di = d.index() as usize;
        if c_fwd[di] == 0 && prop_unmapped[di].is_none() {
            prop_unmapped[di] = Some(UnmappedReason::Ambiguous);
        }
    }
    for d in remaining {
        let di = d.index() as usize;
        if c_fwd[di] == 0 && prop_unmapped[di].is_none() {
            prop_unmapped[di] = Some(if is_synthesized_decl(ctx.old_ast, d) {
                UnmappedReason::Synthesized
            } else {
                UnmappedReason::NoExtent
            });
        }
    }
}

fn commit_proposals_dense(
    proposals: BTreeMap<DeclId, Vec<DeclId>>,
    c_fwd: &mut [u32],
    c_inv: &mut [u32],
    prop_unmapped: &mut [Option<UnmappedReason>],
    conflicted: &mut [bool],
) {
    for (d_prime, proposers) in proposals {
        if proposers.is_empty() {
            continue;
        }
        let np = d_prime.index() as usize;
        let existing_p = c_inv[np];
        if existing_p != 0 || conflicted[np] || proposers.len() > 1 {
            conflicted[np] = true;
            if existing_p != 0 {
                c_inv[np] = 0;
                c_fwd[existing_p as usize] = 0;
                prop_unmapped[existing_p as usize] = Some(UnmappedReason::Ambiguous);
            }
            for p_decl in proposers {
                prop_unmapped[p_decl.index() as usize] = Some(UnmappedReason::Ambiguous);
            }
        } else if let [p_decl] = proposers.as_slice() {
            c_fwd[p_decl.index() as usize] = d_prime.index();
            c_inv[np] = p_decl.index();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImplicitClassMemberRole {
    InjectedClassName,
    DefaultCtor,
    CopyCtor,
    MoveCtor,
    CopyAssign,
    MoveAssign,
    Destructor,
}

fn classify_implicit_class_member(
    ast: &Ast,
    owner: DeclId,
    d: DeclId,
) -> Option<ImplicitClassMemberRole> {
    let n = ast.decls.get(d);
    if !n.has(DeclFlags::IMPLICIT) {
        return None;
    }
    match n.kind() {
        DeclKind::CXXRecord if n.name() == ast.decls.get(owner).name() => {
            Some(ImplicitClassMemberRole::InjectedClassName)
        }
        DeclKind::CXXDestructor => Some(ImplicitClassMemberRole::Destructor),
        DeclKind::CXXConstructor => {
            let proto = n.ty().and_then(|t| ast.types.proto(t))?;
            let params = ast.types.params(proto);
            match params {
                [] => Some(ImplicitClassMemberRole::DefaultCtor),
                [p0] => {
                    let canon = ast.types.canonical(*p0).ty();
                    match ast.types.view(canon) {
                        TypeView::LValueRef(_) => Some(ImplicitClassMemberRole::CopyCtor),
                        TypeView::RValueRef(_) => Some(ImplicitClassMemberRole::MoveCtor),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        DeclKind::CXXMethod if n.name() == DeclName::operator(OverloadedOperator::Equal) => {
            let proto = n.ty().and_then(|t| ast.types.proto(t))?;
            let params = ast.types.params(proto);
            match params {
                [p0] => {
                    let canon = ast.types.canonical(*p0).ty();
                    match ast.types.view(canon) {
                        TypeView::LValueRef(_) => Some(ImplicitClassMemberRole::CopyAssign),
                        TypeView::RValueRef(_) => Some(ImplicitClassMemberRole::MoveAssign),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

enum ImplicitMatch {
    Unique(DeclId),
    None,
    Ambiguous,
}

#[inline]
fn dense_get(c_fwd: &[u32], d: DeclId) -> Option<DeclId> {
    DeclId::from_raw(c_fwd.get(d.index() as usize).copied().unwrap_or(0))
}

#[allow(clippy::too_many_lines)]
fn match_owner_mapped_implicit(
    ctx: &Pass2Ctx<'_>,
    idx: &Pass2Index,
    d: DeclId,
    c_fwd: &[u32],
) -> ImplicitMatch {
    let old_ast = ctx.old_ast;
    let new_ast = ctx.new_ast;
    let n = old_ast.decls.get(d);
    let kind = n.kind();

    // 1. Implicit class special members & injected-class-name.
    if let Some(owner) = n.ctx()
        && matches!(
            old_ast.decls.get(owner).kind(),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
        )
        && let Some(owner_prime) = dense_get(c_fwd, owner)
        && let Some(role) = classify_implicit_class_member(old_ast, owner, d)
    {
        let cands: Vec<DeclId> = new_ast
            .members(owner_prime)
            .filter(|&m| {
                new_ast.decl_extents.get(m).is_none()
                    && new_ast.decls.get(m).kind() == kind
                    && classify_implicit_class_member(new_ast, owner_prime, m) == Some(role)
            })
            .collect();
        return match cands.as_slice() {
            [] => ImplicitMatch::None,
            [one] => ImplicitMatch::Unique(*one),
            _ => ImplicitMatch::Ambiguous,
        };
    }

    // 2. Implicit UsingShadow / ConstructorUsingShadow of a mapped Using decl.
    if matches!(kind, DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow)
        && let Some(using_decl) = old_ast.shadow_using(d)
        && let Some(using_prime) = dense_get(c_fwd, using_decl)
        && let Some(target) = old_ast.using_target(d)
    {
        let mapped_target =
            dense_get(c_fwd, target).or_else(|| dense_get(c_fwd, old_ast.first(target)));
        if let Some(target_prime) = mapped_target {
            let target_first = new_ast.first(target_prime);
            let cands: Vec<DeclId> = new_ast
                .using_shadows(using_prime)
                .filter(|&s| {
                    new_ast.decls.get(s).kind() == kind
                        && new_ast.using_target(s).is_some_and(|t| new_ast.first(t) == target_first)
                })
                .collect();
            return match cands.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
    }

    // 3. Implicit ParmVar of a mapped function.
    if kind == DeclKind::ParmVar
        && let Some(owner_fn) = n.ctx()
        && let Some(owner_fn_prime) = dense_get(c_fwd, owner_fn)
        && let (Some(fn_old), Some(fn_new)) =
            (old_ast.decls.function(owner_fn), new_ast.decls.function(owner_fn_prime))
    {
        let params_old = old_ast.lists.get(fn_old.params);
        let params_new = new_ast.lists.get(fn_new.params);
        if params_old.len() == params_new.len()
            && let Some(pos) = params_old.iter().position(|&raw| DeclId::new(raw) == d)
        {
            let cand = DeclId::new(params_new[pos]);
            if new_ast.decl_extents.get(cand).is_none()
                && new_ast.decls.get(cand).kind() == DeclKind::ParmVar
                && portable_name(old_ast, d) == portable_name(new_ast, cand)
            {
                return ImplicitMatch::Unique(cand);
            }
        }
    }

    // 4. Implicit deduction guides (CXXDeductionGuide & wrapping FunctionTemplate).
    if kind == DeclKind::CXXDeductionGuide
        && let Some(ft) = old_ast.described_template(d)
        && let Some(ft_prime) = dense_get(c_fwd, ft)
        && let Some(pat_prime) = new_ast.template_info(ft_prime).and_then(|t| t.pattern)
        && new_ast.decls.get(pat_prime).kind() == DeclKind::CXXDeductionGuide
    {
        return ImplicitMatch::Unique(pat_prime);
    }
    if let Some((tmpl, sig_key)) = implicit_guide_target(old_ast, d)
        && let Some(tmpl_prime_raw) = dense_get(c_fwd, tmpl)
    {
        let tmpl_prime = new_ast.first(tmpl_prime_raw);
        if let (Some(old_bucket), Some(new_bucket)) =
            (idx.old_guides.get(&(tmpl, sig_key)), idx.new_guides.get(&(tmpl_prime, sig_key)))
            && old_bucket.len() == new_bucket.len()
            && let Some(pos) = old_bucket.iter().position(|&x| x == d)
        {
            return ImplicitMatch::Unique(new_bucket[pos]);
        }
    }

    // 5. Implicit template parameters of a mapped template.
    if matches!(
        kind,
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    ) && let Some(owner_ctx) = n.ctx()
    {
        let owner_tmpl = old_ast.described_template(owner_ctx).unwrap_or(owner_ctx);
        if let Some(tmpl_prime) = dense_get(c_fwd, owner_tmpl)
            && let (Some(ti_old), Some(ti_new)) =
                (old_ast.template_info(owner_tmpl), new_ast.template_info(tmpl_prime))
        {
            let (pl_old, pl_new) = (ti_old.params, ti_new.params);
            let old_tparams = old_ast.lists.get(old_ast.templates.param_list(pl_old).params);
            let new_tparams = new_ast.lists.get(new_ast.templates.param_list(pl_new).params);
            if old_tparams.len() == new_tparams.len()
                && let Some(pos) = old_tparams.iter().position(|&raw| DeclId::new(raw) == d)
            {
                let cand = DeclId::new(new_tparams[pos]);
                if new_ast.decl_extents.get(cand).is_none()
                    && new_ast.decls.get(cand).kind() == kind
                    && portable_name(old_ast, d) == portable_name(new_ast, cand)
                {
                    return ImplicitMatch::Unique(cand);
                }
            }
        }
    }

    // 6. Lambda closure CXXRecord through its mapped enclosing owner.
    if kind == DeclKind::CXXRecord
        && let Some(lam_id) = old_ast.closure_lambda(d)
        && let Some(owner) = old_ast.closure_owner(d)
        && let Some(owner_prime) = dense_get(c_fwd, owner)
    {
        let owner_kind = old_ast.decls.get(owner).kind();
        let owner_is_open_scope = matches!(
            owner_kind,
            DeclKind::Namespace
                | DeclKind::TranslationUnit
                | DeclKind::LinkageSpec
                | DeclKind::Export
        );
        if let (Some(old_list), Some(new_list)) =
            (idx.old_lambdas.get(&owner), idx.new_lambdas.get(&owner_prime))
        {
            if !owner_is_open_scope
                && old_list.len() == new_list.len()
                && let Some(pos) = old_list.iter().position(|&x| x == d)
            {
                return ImplicitMatch::Unique(new_list[pos]);
            }
            if let Some(want_loc) =
                shifted_loc_in_p_prime(ctx, old_ast.exprs.lambdas.get(lam_id).lbracket)
            {
                let cands: Vec<DeclId> = new_list
                    .iter()
                    .copied()
                    .filter(|&c| {
                        new_ast.closure_lambda(c).is_some_and(|nl| {
                            loc_in_new_sm(ctx, new_ast.exprs.lambdas.get(nl).lbracket).as_ref()
                                == Some(&want_loc)
                        })
                    })
                    .collect();
                return match cands.as_slice() {
                    [] => ImplicitMatch::None,
                    [one] => ImplicitMatch::Unique(*one),
                    _ => ImplicitMatch::Ambiguous,
                };
            }
        }
    }

    // 7. Lambda closure members.
    if let Some(owner) = n.ctx()
        && let Some(lam_old) = old_ast.closure_lambda(owner)
        && let Some(owner_prime) = dense_get(c_fwd, owner)
        && let Some(lam_new) = new_ast.closure_lambda(owner_prime)
    {
        let ld_old = old_ast.exprs.lambdas.get(lam_old);
        let ld_new = new_ast.exprs.lambdas.get(lam_new);
        if ld_old.call_op == Some(d)
            && let Some(new_op) = ld_new.call_op
        {
            return ImplicitMatch::Unique(new_op);
        }
        if kind == DeclKind::FunctionTemplate
            && let Some(old_op) = ld_old.call_op
            && old_ast.described_template(old_op) == Some(d)
            && let Some(new_op) = ld_new.call_op
            && let Some(new_ft) = new_ast.described_template(new_op)
        {
            return ImplicitMatch::Unique(new_ft);
        }
        if kind == DeclKind::Field
            && n.has(DeclFlags::IMPLICIT)
            && ld_old.captures.len() == ld_new.captures.len()
            && let Some(pos) = ld_old.captures.iter().position(|c| c.field == Some(d))
            && let Some(cand) = ld_new.captures[pos].field
        {
            return ImplicitMatch::Unique(cand);
        }
        if matches!(
            kind,
            DeclKind::CXXConversion | DeclKind::CXXMethod | DeclKind::FunctionTemplate
        ) {
            let pname = portable_name(old_ast, d);
            let cands: Vec<DeclId> = new_ast
                .members(owner_prime)
                .filter(|&m| {
                    new_ast.decls.get(m).kind() == kind && portable_name(new_ast, m) == pname
                })
                .collect();
            return match cands.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
    }

    ImplicitMatch::None
}

// ---------------------------------------------------------------------------
// Internal helpers for DeclMap::build
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PortableName {
    Empty,
    Ident(String),
    Operator(u8),
    LiteralOperator(String),
    Constructor,
    Destructor,
    Conversion(String),
    DeductionGuide(String),
}

fn portable_name(ast: &Ast, d: DeclId) -> PortableName {
    let dn = ast.decls.get(d).name();
    match ast.names.view(dn) {
        DeclNameView::Empty => PortableName::Empty,
        DeclNameView::Identifier(sym) => PortableName::Ident(ast.symbols().as_str(sym).to_owned()),
        DeclNameView::Operator(op) => PortableName::Operator(op as u8),
        DeclNameView::LiteralOperator(sym) => {
            PortableName::LiteralOperator(ast.symbols().as_str(sym).to_owned())
        }
        DeclNameView::Constructor(_) => PortableName::Constructor,
        DeclNameView::Destructor(_) => PortableName::Destructor,
        DeclNameView::Conversion(_) => {
            let mut s = String::new();
            DiagNames::new(ast, None, 22).write_decl_name(d, false, &mut s);
            PortableName::Conversion(s)
        }
        DeclNameView::DeductionGuide(tmpl) => {
            let mut s = String::new();
            DiagNames::new(ast, None, 22).write_decl_name(tmpl, false, &mut s);
            PortableName::DeductionGuide(s)
        }
    }
}

/// Deterministic `SplitMix64` + Fisher-Yates shuffle used only by
/// [`BuildTestHooks::proposer_seed`] to verify order-independence.
fn shuffle_with_seed<T>(slice: &mut [T], state: &mut u64) {
    let mut i = slice.len();
    while i > 1 {
        i -= 1;
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let j = usize::try_from(z % ((i as u64) + 1)).unwrap_or(0);
        slice.swap(i, j);
    }
}

/// Maps every non-synthetic buffer in `sm` to its physical or overlay
/// [`FileIdentity`], using `sm`'s load-time [`kiln_source::LoadedFileKey`]
/// table in one pass (zero extra `stat` syscalls, zero lexical `..` collapse).
pub fn build_file_id_map(sm: &SourceManager) -> BTreeMap<FileId, FileIdentity> {
    let mut map = BTreeMap::new();
    for (fid, key) in sm.loaded_file_keys() {
        map.insert(fid, file_identity_from_loaded_key(key));
    }
    for fid in sm.file_ids() {
        if !map.contains_key(&fid)
            && let Some(ident) = file_identity_in_sm(sm, fid)
        {
            map.insert(fid, ident);
        }
    }
    map
}

/// True when a declaration's §19 extent is produced by a macro expansion
/// (its full bounds, declared name, or namespace header tokens come from a
/// macro expansion). A declaration written in a file that merely uses a macro
/// inside its initializer or body (`int x = MY_CONST;`) is NOT macro-made.
fn is_macro_made(ast: &Ast, d: DeclId, ext: &DeclExtent) -> bool {
    if ext.full.lo.is_macro() || ext.full.hi.is_macro() {
        return true;
    }
    if ext.name.lo.is_valid() && (ext.name.lo.is_macro() || ext.name.hi.is_macro()) {
        return true;
    }
    if ast.decls.get(d).kind() == DeclKind::Namespace
        && let Some(h) = ast.decl_extents.namespace_head(d)
        && (h.namespace_kw.is_macro() || h.inline_kw.is_macro() || h.rbrace.is_macro())
    {
        return true;
    }
    false
}

pub(crate) fn is_synthesized_decl(ast: &Ast, d: DeclId) -> bool {
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(id) = cur else { break };
        let n = ast.decls.get(id);
        if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INJECTED) {
            return true;
        }
        if matches!(
            n.kind(),
            DeclKind::BuiltinTemplate
                | DeclKind::ImplicitParam
                | DeclKind::ImplicitConceptSpecialization
                | DeclKind::LifetimeExtendedTemporary
                | DeclKind::TemplateParamObject
                | DeclKind::UsingShadow
                | DeclKind::ConstructorUsingShadow
                | DeclKind::IndirectField
        ) {
            return true;
        }
        if matches!(
            ast.templ_link(id).get(),
            Some((TemplLinkKind::Specialization | TemplLinkKind::MemberOfSpecialization, _))
        ) {
            return true;
        }
        if n.kind() == DeclKind::TranslationUnit {
            break;
        }
        cur = n.ctx();
    }
    false
}

type ByteRange = (u32, u32);

#[derive(Clone, Copy, Debug, Default)]
struct SubRanges {
    own: Option<ByteRange>,
    name: Option<ByteRange>,
}

fn own_file_range(ext: &DeclExtent, sm: &SourceManager) -> Option<ByteRange> {
    if !ext.own.lo.is_valid() || !ext.own.hi.is_valid() || ext.own == ext.full {
        return None;
    }
    let fr = crate::decl_extents::DeclExtents::span_file_range(ext.own, sm).ok()?;
    Some((fr.start, fr.end))
}

fn name_file_range(ext: &DeclExtent, sm: &SourceManager) -> Option<ByteRange> {
    if !ext.name.lo.is_valid() || !ext.name.hi.is_valid() {
        return None;
    }
    let fr = crate::decl_extents::DeclExtents::span_file_range(ext.name, sm).ok()?;
    Some((fr.start, fr.end))
}

fn shifted_subranges_for_explicit_move(
    old_ast: &Ast,
    old_sm: &SourceManager,
    d: DeclId,
    m: &ResolvedMove,
) -> SubRanges {
    let Some(ext) = old_ast.decl_extents.get(d) else { return SubRanges::default() };
    let Ok(fr) = old_ast.decl_extents.decl_file_range(d, old_sm) else {
        return SubRanges::default();
    };
    let orig_len = fr.end.saturating_sub(fr.start);
    let target_len = m.target_end.saturating_sub(m.target_start);
    if orig_len != target_len {
        return SubRanges::default();
    }
    let delta = i64::from(m.target_start) - i64::from(fr.start);
    SubRanges {
        own: own_file_range(ext, old_sm)
            .and_then(|(s, e)| Some((shift_u32(s, delta)?, shift_u32(e, delta)?))),
        name: name_file_range(ext, old_sm)
            .and_then(|(s, e)| Some((shift_u32(s, delta)?, shift_u32(e, delta)?))),
    }
}

fn inclusion_range_base(sm: &SourceManager, ext: &DeclExtent, start: u32) -> u32 {
    sm.expansion_loc(ext.full.lo).to_raw().saturating_sub(start)
}

fn build_inclusion_ranks(
    ast: &Ast,
    sm: &SourceManager,
    files: &BTreeMap<FileId, FileIdentity>,
) -> BTreeMap<(FileIdentity, u32), u32> {
    let mut per_file: BTreeMap<FileIdentity, BTreeSet<u32>> = BTreeMap::new();
    for d in ast.decls.ids() {
        if d == ast.tu {
            continue;
        }
        let Some(ext) = ast.decl_extents.get(d) else {
            continue;
        };
        if is_macro_made(ast, d, ext) {
            continue;
        }
        let Ok(fr) = ast.decl_extents.decl_file_range(d, sm) else {
            continue;
        };
        let Some(file) = files.get(&fr.file) else {
            continue;
        };
        let base = inclusion_range_base(sm, ext, fr.start);
        per_file.entry(file.clone()).or_default().insert(base);
    }
    let mut ranks = BTreeMap::new();
    for (file, bases) in per_file {
        for (ord, base) in bases.into_iter().enumerate() {
            ranks.insert((file.clone(), base), ord as u32);
        }
    }
    ranks
}

fn inclusion_ord_of(
    sm: &SourceManager,
    ext: &DeclExtent,
    start: u32,
    file: &FileIdentity,
    ranks: &BTreeMap<(FileIdentity, u32), u32>,
) -> Option<u32> {
    let base = inclusion_range_base(sm, ext, start);
    ranks.get(&(file.clone(), base)).copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShiftOutcome {
    Shifted(u32, u32),
    Deleted,
    Changed,
}

fn shift_u32(val: u32, delta: i64) -> Option<u32> {
    u32::try_from(i64::from(val) + delta).ok()
}

fn shift_range(s: u32, e: u32, reps: &[TextReplacement]) -> ShiftOutcome {
    let mut delta: i64 = 0;
    for r in reps {
        if r.end <= s {
            delta += (r.text.len() as i64) - i64::from(r.end - r.start);
        } else if r.start >= e {
            break;
        } else {
            if r.start <= s && e <= r.end && r.text.bytes().all(|b| b.is_ascii_whitespace()) {
                return ShiftOutcome::Deleted;
            }
            return ShiftOutcome::Changed;
        }
    }
    match (shift_u32(s, delta), shift_u32(e, delta)) {
        (Some(ns), Some(ne)) => ShiftOutcome::Shifted(ns, ne),
        _ => ShiftOutcome::Changed,
    }
}

fn shift_braced_scope(
    s: u32,
    e: u32,
    lbrace_end: u32,
    rbrace_start: u32,
    reps: &[TextReplacement],
) -> ShiftOutcome {
    let mut delta_start: i64 = 0;
    let mut delta_end: i64 = 0;
    for r in reps {
        let d = (r.text.len() as i64) - i64::from(r.end - r.start);
        if r.end <= s {
            delta_start += d;
            delta_end += d;
        } else if r.start >= e {
            break;
        } else if r.start <= s && e <= r.end && r.text.bytes().all(|b| b.is_ascii_whitespace()) {
            return ShiftOutcome::Deleted;
        } else if r.start >= lbrace_end && r.end <= rbrace_start {
            delta_end += d;
        } else {
            return ShiftOutcome::Changed;
        }
    }
    match (shift_u32(s, delta_start), shift_u32(e, delta_end)) {
        (Some(ns), Some(ne)) if ns <= ne => ShiftOutcome::Shifted(ns, ne),
        _ => ShiftOutcome::Changed,
    }
}

fn shift_decl_extent(
    kind: DeclKind,
    s: u32,
    e: u32,
    ext: &DeclExtent,
    sm: &SourceManager,
    reps: &[TextReplacement],
) -> ShiftOutcome {
    if matches!(kind, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
        && ext.body.lo.is_valid()
        && ext.body.hi.is_valid()
        && let Ok(body_fr) = crate::decl_extents::DeclExtents::span_file_range(ext.body, sm)
    {
        let lbrace_end = body_fr.start.saturating_add(1);
        let rbrace_start = body_fr.end.saturating_sub(1);
        if s < lbrace_end && lbrace_end <= rbrace_start && rbrace_start < e {
            return shift_braced_scope(s, e, lbrace_end, rbrace_start, reps);
        }
    }
    shift_range(s, e, reps)
}

#[allow(dead_code)]
fn _cmp_u32_pair(a: (u32, u32), b: (u32, u32)) -> Ordering {
    a.cmp(&b)
}

/// Exemptions for building a same-stream [`DeclMap`] between `P` and a
/// token-rewritten namespace rename `P'` (spec/ast.md §4.3.1, WP-4534).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenameMapSpec {
    /// Maps each primary `P` namespace `DeclId` participating in a rename root
    /// subtree or merged destination scope to its merged layout group id.
    ///
    /// Exemption 2: namespace entities in the same layout group are expected
    /// to merge (many-to-one in `φ`).
    pub ns_group: HashMap<DeclId, u32>,
    /// Primary `P` namespace `DeclId`s whose own opening name or lexical owner
    /// may change (rename roots and wrapped openings — Exemption 1).
    pub renamed_ns: HashSet<DeclId>,
    /// Layout group ids that combine two or more distinct original namespaces
    /// (Exemption 3: two non-namespace entities declared directly in one
    /// merged scope from different original namespaces may merge as a quotient).
    pub merged_groups: HashSet<u32>,
}

/// One Exemption-3 quotient merge admitted into `φ`: two or more distinct
/// non-namespace entities from different original namespaces of `P` merged into
/// one entity `new_first` in `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatibleMerge {
    /// Canonical first declaration of the merged entity in `P'`.
    pub new_first: DeclId,
    /// Canonical first declarations in `P` of the merged entities (ascending,
    /// `len >= 2`, pairwise distinct original namespaces).
    pub old_entities: Vec<DeclId>,
}

/// Result of [`DeclMap::build_for_rename`]: the certified correspondence `φ`
/// together with every Exemption-3 compatible-redeclaration merge admitted.
#[derive(Clone, Debug)]
pub struct RenameDeclMap {
    /// Certified correspondence `φ` from `P` to `P'`.
    pub map: DeclMap,
    /// Quotient merges admitted under Exemption 3 (excluding template patterns
    /// already reported via their template declaration).
    pub compatible_merges: Vec<CompatibleMerge>,
    /// Primary `P` declarations that were poisoned by an unexempted entity
    /// split or merge (`I-entity` violation).
    pub entity_violations: BTreeSet<DeclId>,
}

impl DeclMap {
    /// Builds a same-stream [`DeclMap`] between `P` and a token-rewritten
    /// namespace rename `P'` (WP-4534, spec/ast.md §4.3.1), pairing
    /// source-anchored declarations by `(raw name Loc, DeclKind)` (including
    /// macro-expanded declarations), implicit and instantiated declarations via
    /// Pass 2 roles and `(template, args)` keys, and running the existing
    /// monotone certifier with Exemptions 1–3 from `spec`.
    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "same-stream rename proposer + monotone certifier with exemptions 1-3"
    )]
    pub fn build_for_rename(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        old_answers: &AnswerLog,
        new_answers: &AnswerLog,
        spec: &RenameMapSpec,
    ) -> RenameDeclMap {
        let old_len = old_ast.decls.len();
        let new_len = new_ast.decls.len();

        let old_files = build_file_id_map(old_sm);
        let new_files = build_file_id_map(new_sm);
        let old_owners = build_decl_owners(old_ast);
        let new_owners = build_decl_owners(new_ast);

        let mut c_fwd = vec![0u32; old_len + 1];
        let mut c_inv = vec![0u32; new_len + 1];
        let mut prop_unmapped: Vec<Option<UnmappedReason>> = vec![None; old_len + 1];
        let mut conflicted = vec![false; new_len + 1];

        // Stage A + B: Same-stream proposer (Pass 0 TU, TU builtins, Pass 1
        // source-anchored by raw (Loc, DeclKind), Pass 2 implicits &
        // specializations).
        let p2_idx = build_pass2_index(old_ast, new_ast);
        let mut phase1_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        phase1_proposals.entry(new_ast.tu).or_default().push(old_ast.tu);

        let mut old_anchored: HashMap<(Loc, u8), Vec<DeclId>> = HashMap::new();
        let mut new_anchored: HashMap<(Loc, u8), Vec<DeclId>> = HashMap::new();
        let mut remaining_implicit: Vec<DeclId> = Vec::new();
        let mut tu_builtins: Vec<DeclId> = Vec::new();
        let mut old_tu_implicits: BTreeMap<(u8, PortableName, Option<String>), Vec<DeclId>> =
            BTreeMap::new();
        let mut new_tu_implicits: BTreeMap<(u8, PortableName, Option<String>), Vec<DeclId>> =
            BTreeMap::new();

        for d in old_ast.decls.ids() {
            if d == old_ast.tu {
                continue;
            }
            if is_tu_builtin_decl(old_ast, d).is_some() {
                tu_builtins.push(d);
                continue;
            }
            if let Some(key) = rename_tu_implicit_key(old_ast, d) {
                old_tu_implicits.entry(key).or_default().push(d);
                continue;
            }
            if is_same_stream_source_anchored(old_ast, d) {
                let key = (old_ast.decls.get(d).loc(), old_ast.decls.get(d).kind() as u8);
                old_anchored.entry(key).or_default().push(d);
            } else {
                remaining_implicit.push(d);
            }
        }
        for d_prime in new_ast.decls.ids() {
            if d_prime == new_ast.tu || is_tu_builtin_decl(new_ast, d_prime).is_some() {
                continue;
            }
            if let Some(key) = rename_tu_implicit_key(new_ast, d_prime) {
                new_tu_implicits.entry(key).or_default().push(d_prime);
                continue;
            }
            if is_same_stream_source_anchored(new_ast, d_prime) {
                let key =
                    (new_ast.decls.get(d_prime).loc(), new_ast.decls.get(d_prime).kind() as u8);
                new_anchored.entry(key).or_default().push(d_prime);
            }
        }

        // TU-scope implicit builtins (unique by key; when multiple implicit
        // TU-scope namespaces share a name like hidden `std` for `__va_list`
        // and `std::align_val_t`, disambiguate by their implicit member names).
        let mut multi_tu_builtins: BTreeMap<MultiBuiltinKey, Vec<DeclId>> = BTreeMap::new();
        let mut new_multi_tu_builtins: BTreeMap<MultiBuiltinKey, Vec<DeclId>> = BTreeMap::new();
        let mut seen_multi_bk: BTreeSet<(u8, PortableName)> = BTreeSet::new();
        for d in tu_builtins {
            if let Some(bk) = is_tu_builtin_decl(old_ast, d)
                && let (Some(old_b), Some(new_b)) =
                    (p2_idx.old_builtins.get(&bk), p2_idx.new_builtins.get(&bk))
            {
                if old_b.len() == 1 && new_b.len() == 1 {
                    phase1_proposals.entry(new_b[0]).or_default().push(d);
                } else if old_b.len() == new_b.len() {
                    let members = implicit_member_sig(old_ast, d);
                    multi_tu_builtins.entry((bk.0, bk.1.clone(), members)).or_default().push(d);
                    if seen_multi_bk.insert(bk.clone()) {
                        for &nd in new_b {
                            let nmembers = implicit_member_sig(new_ast, nd);
                            new_multi_tu_builtins
                                .entry((bk.0, bk.1.clone(), nmembers))
                                .or_default()
                                .push(nd);
                        }
                    }
                } else {
                    remaining_implicit.push(d);
                }
            } else {
                remaining_implicit.push(d);
            }
        }
        for (k, old_bucket) in multi_tu_builtins {
            if let Some(new_bucket) = new_multi_tu_builtins.get(&k)
                && old_bucket.len() == new_bucket.len()
            {
                for (&od, &nd) in old_bucket.iter().zip(new_bucket) {
                    phase1_proposals.entry(nd).or_default().push(od);
                }
            } else {
                remaining_implicit.extend(old_bucket);
            }
        }

        // TU-scope implicit declarations without source locations (e.g., global
        // predeclared `operator new` / `operator delete` overloads), matched by
        // `(kind, portable_name, printed_type)`.
        for (key, old_bucket) in old_tu_implicits {
            if let Some(new_bucket) = new_tu_implicits.get(&key)
                && old_bucket.len() == new_bucket.len()
            {
                for (&od, &nd) in old_bucket.iter().zip(new_bucket) {
                    phase1_proposals.entry(nd).or_default().push(od);
                }
            } else {
                remaining_implicit.extend(old_bucket);
            }
        }

        // Pair source-anchored declarations by `(raw_loc, DeclKind)`.
        let mut anchored_keys: Vec<(Loc, u8)> = old_anchored.keys().copied().collect();
        anchored_keys.sort_unstable();
        for key in anchored_keys {
            let old_bucket = &old_anchored[&key];
            let Some(new_bucket) = new_anchored.get(&key) else {
                for &d in old_bucket {
                    prop_unmapped[d.index() as usize] = Some(UnmappedReason::NoCounterpart);
                }
                continue;
            };
            if old_bucket.len() == new_bucket.len() {
                for (&od, &nd) in old_bucket.iter().zip(new_bucket) {
                    phase1_proposals.entry(nd).or_default().push(od);
                }
            } else if key.1 == DeclKind::Namespace as u8
                && old_bucket.len() == 1
                && new_bucket.len() > 1
                && spec.renamed_ns.contains(&old_ast.first(old_bucket[0]))
            {
                // Wrapped namespace opening (`llvm` -> `mason::llvm` at same raw Loc):
                // the innermost (last) namespace decl in P' corresponds to P's opening.
                let nd = *new_bucket.last().expect("non-empty");
                phase1_proposals.entry(nd).or_default().push(old_bucket[0]);
            } else if key.1 == DeclKind::Namespace as u8 && new_bucket.len() > old_bucket.len() {
                // Nested namespace opening where one component was wrapped at the same Loc.
                let start = new_bucket.len() - old_bucket.len();
                for (&od, &nd) in old_bucket.iter().zip(&new_bucket[start..]) {
                    phase1_proposals.entry(nd).or_default().push(od);
                }
            } else {
                for &d in old_bucket {
                    prop_unmapped[d.index() as usize] = Some(UnmappedReason::Ambiguous);
                }
            }
        }

        commit_proposals_dense(
            phase1_proposals,
            &mut c_fwd,
            &mut c_inv,
            &mut prop_unmapped,
            &mut conflicted,
        );

        // Pass 2: Owner-mapped implicit/synthesized decls + implicit template
        // specializations & their members.
        let empty_edits: BTreeMap<&FileIdentity, &[TextReplacement]> = BTreeMap::new();
        let empty_moves = MovedBlockIndex::build(old_ast, old_sm, &old_files, &[]);
        let p2_ctx = Pass2Ctx {
            old_ast,
            old_sm,
            old_files: &old_files,
            new_ast,
            new_sm,
            new_files: &new_files,
            edit_map: &empty_edits,
            moved_blocks: &empty_moves,
        };
        let new_specs_by_tmpl = index_implicit_specs_by_template(new_ast);
        run_pass2_rename_dense(
            &p2_ctx,
            &p2_idx,
            &new_specs_by_tmpl,
            remaining_implicit,
            &mut c_fwd,
            &mut c_inv,
            &mut prop_unmapped,
            &mut conflicted,
        );

        let initial_c_fwd = c_fwd.clone();

        // Stage C: Monotone certifier with Exemptions 1-3.
        let mut r_fwd = c_fwd;
        let mut r_inv = c_inv;
        let mut entity_poisoned = vec![false; old_len + 1];
        let mut type_memo = vec![TypeMemoSlot::EMPTY; old_ast.types.len() + 1];
        let mut memo_gen: u32 = 0;
        let compatible_merges: Vec<CompatibleMerge>;

        loop {
            loop {
                memo_gen = memo_gen.wrapping_add(1);
                if memo_gen == 0 {
                    type_memo.fill(TypeMemoSlot::EMPTY);
                    memo_gen = 1;
                }
                let mut deleted_any = false;
                for idx in 1..=(old_len as u32) {
                    let new_raw = r_fwd[idx as usize];
                    if new_raw == 0 {
                        continue;
                    }
                    let old_d = DeclId::new(idx);
                    let new_d = DeclId::new(new_raw);
                    if old_d == old_ast.tu {
                        if new_d != new_ast.tu {
                            r_fwd[idx as usize] = 0;
                            r_inv[new_raw as usize] = 0;
                            deleted_any = true;
                        }
                        continue;
                    }
                    if !owner_corresponds_for_rename(
                        old_ast,
                        new_ast,
                        &old_owners,
                        &new_owners,
                        &r_fwd,
                        spec,
                        old_d,
                        new_d,
                    ) {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }
                    if let Some(ti_old) = old_ast.template_info(old_d)
                        && let Some(pat_old) = ti_old.pattern
                    {
                        let pat_new_actual = new_ast.template_info(new_d).and_then(|t| t.pattern);
                        let pat_new_mapped = DeclId::from_raw(r_fwd[pat_old.index() as usize]);
                        if pat_new_mapped.is_none() || pat_new_actual != pat_new_mapped {
                            r_fwd[idx as usize] = 0;
                            r_inv[new_raw as usize] = 0;
                            deleted_any = true;
                            continue;
                        }
                    }
                    let is_merged_ns = old_ast.decls.get(old_d).kind() == DeclKind::Namespace
                        && spec
                            .ns_group
                            .get(&old_ast.first(old_d))
                            .is_some_and(|g| spec.merged_groups.contains(g));
                    let is_e3_var_redecl =
                        is_exemption3_var_redecl(old_ast, new_ast, spec, old_d, new_d);
                    let sig_ok = if is_merged_ns {
                        certify_merged_namespace_pair(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_d,
                            new_d,
                        ) == SigCheck::Equal
                    } else if certify_decl_pair(
                        old_ast,
                        new_ast,
                        &r_fwd,
                        &mut type_memo,
                        memo_gen,
                        old_d,
                        new_d,
                    ) == SigCheck::Equal
                    {
                        true
                    } else if is_e3_var_redecl {
                        certify_merged_var_array_completion_pair(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_d,
                            new_d,
                        ) == SigCheck::Equal
                    } else {
                        false
                    };
                    if !sig_ok {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }
                    let old_ans = old_answers.get(old_d);
                    let answers_bad = if is_e3_var_redecl {
                        check_exemption3_var_answers_mismatch(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_ans,
                            new_answers.get(new_d),
                        )
                    } else {
                        check_answers_mismatch(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_ans,
                            new_answers.get(new_d),
                        )
                        .is_some()
                    };
                    if answers_bad {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }
                    if check_stored_value_mismatch(
                        old_ast,
                        new_ast,
                        &r_fwd,
                        &mut type_memo,
                        memo_gen,
                        old_d,
                        new_d,
                    )
                    .is_some()
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                        continue;
                    }
                    if is_complete_record_def(old_ast, old_d)
                        && certify_record_layout_stable(
                            old_ast,
                            new_ast,
                            &r_fwd,
                            &mut type_memo,
                            memo_gen,
                            old_d,
                            new_d,
                        )
                        .is_err()
                    {
                        r_fwd[idx as usize] = 0;
                        r_inv[new_raw as usize] = 0;
                        deleted_any = true;
                    }
                }
                if !deleted_any {
                    break;
                }
            }

            let (violations, merges) =
                find_entity_violations_for_rename(old_ast, new_ast, &r_fwd, spec);
            if !violations.is_empty() {
                for old_d in violations {
                    let idx = old_d.index() as usize;
                    let new_raw = r_fwd[idx];
                    if new_raw != 0 {
                        r_fwd[idx] = 0;
                        r_inv[new_raw as usize] = 0;
                        entity_poisoned[idx] = true;
                    }
                }
                continue;
            }
            compatible_merges = merges;
            break;
        }

        // Stage D: Deterministic final classification against FINAL `R`.
        memo_gen = memo_gen.wrapping_add(1);
        if memo_gen == 0 {
            type_memo.fill(TypeMemoSlot::EMPTY);
            memo_gen = 1;
        }
        let mut stored_value_changed = vec![false; old_len + 1];
        for d in old_ast.decls.ids() {
            let idx = d.index() as usize;
            if r_fwd[idx] != 0 || initial_c_fwd[idx] == 0 {
                continue;
            }
            let kind = old_ast.decls.get(d).kind();
            if matches!(
                kind,
                DeclKind::Var
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
                    | DeclKind::EnumConstant
            ) && check_stored_value_mismatch(
                old_ast,
                new_ast,
                &r_fwd,
                &mut type_memo,
                memo_gen,
                d,
                DeclId::new(initial_c_fwd[idx]),
            )
            .is_some()
            {
                stored_value_changed[idx] = true;
            }
        }

        let mut owner_exempt = vec![false; old_len + 1];
        for d in old_ast.decls.ids() {
            let idx = d.index() as usize;
            if initial_c_fwd[idx] != 0
                && owner_corresponds_for_rename(
                    old_ast,
                    new_ast,
                    &old_owners,
                    &new_owners,
                    &r_fwd,
                    spec,
                    d,
                    DeclId::new(initial_c_fwd[idx]),
                )
            {
                owner_exempt[idx] = true;
            }
        }

        let mut forward = BTreeMap::new();
        let mut inverse = BTreeMap::new();
        let mut unmapped = BTreeMap::new();
        let mut entity_violations = BTreeSet::new();
        let mut unattributed_referent_count: u32 = 0;

        for d in old_ast.decls.ids() {
            let idx = d.index() as usize;
            let final_new = r_fwd[idx];
            if final_new != 0 {
                let d_prime = DeclId::new(final_new);
                forward.insert(d, d_prime);
                inverse.insert(d_prime, d);
                continue;
            }
            if entity_poisoned[idx] {
                entity_violations.insert(d);
            }
            if let Some(reason) = prop_unmapped[idx] {
                unmapped.insert(d, reason);
                continue;
            }
            let cand_raw = initial_c_fwd[idx];
            if cand_raw == 0 {
                unmapped.insert(
                    d,
                    if is_synthesized_decl(old_ast, d) {
                        UnmappedReason::Synthesized
                    } else {
                        UnmappedReason::NoExtent
                    },
                );
                continue;
            }
            let cand = DeclId::new(cand_raw);
            let reason = classify_evicted_reason(
                old_ast,
                new_ast,
                &old_owners,
                &new_owners,
                &owner_exempt,
                &r_fwd,
                &entity_poisoned,
                &stored_value_changed,
                old_answers,
                new_answers,
                &mut type_memo,
                memo_gen,
                d,
                cand,
            );
            if matches!(
                reason,
                UnmappedReason::ReferentUnmapped { referent: UnmappedReferent::Unattributed, .. }
            ) {
                unattributed_referent_count = unattributed_referent_count.saturating_add(1);
            }
            unmapped.insert(d, reason);
        }

        RenameDeclMap {
            map: DeclMap {
                forward,
                inverse,
                unmapped,
                explicit_moves: BTreeSet::new(),
                unattributed_referent_count,
            },
            compatible_merges,
            entity_violations,
        }
    }
}

fn is_same_stream_source_anchored(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    if !n.loc().is_valid() || n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INJECTED) {
        return false;
    }
    if matches!(
        n.kind(),
        DeclKind::BuiltinTemplate
            | DeclKind::ImplicitParam
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::IndirectField
    ) {
        return false;
    }
    if ast.closure_lambda(d).is_some() {
        return false;
    }
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(id) = cur else { break };
        if let Some((_, s)) = ast.spec_info(id)
            && matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        {
            return false;
        }
        if let Some((_, ms)) = ast.member_spec_info(id)
            && matches!(ms.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        {
            return false;
        }
        let cn = ast.decls.get(id);
        if cn.kind() == DeclKind::TranslationUnit {
            break;
        }
        cur = cn.ctx();
    }
    true
}

fn index_implicit_specs_by_template(ast: &Ast) -> HashMap<DeclId, Vec<DeclId>> {
    let mut by_tmpl: HashMap<DeclId, Vec<DeclId>> = HashMap::new();
    for d in ast.decls.ids() {
        if let Some((_, s)) = ast.spec_info(d)
            && matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        {
            by_tmpl.entry(ast.first(s.template)).or_default().push(d);
        }
    }
    by_tmpl
}

#[allow(clippy::too_many_arguments)]
fn run_pass2_rename_dense(
    ctx: &Pass2Ctx<'_>,
    idx: &Pass2Index,
    new_specs_by_tmpl: &HashMap<DeclId, Vec<DeclId>>,
    mut remaining: Vec<DeclId>,
    c_fwd: &mut [u32],
    c_inv: &mut [u32],
    prop_unmapped: &mut [Option<UnmappedReason>],
    conflicted: &mut [bool],
) {
    let mut type_memo = vec![TypeMemoSlot::EMPTY; ctx.old_ast.types.len() + 1];
    let mut memo_gen: u32 = 0;
    let mut ambiguous_deferred: BTreeSet<DeclId> = BTreeSet::new();
    for _ in 0..8 {
        memo_gen = memo_gen.wrapping_add(1);
        if memo_gen == 0 {
            type_memo.fill(TypeMemoSlot::EMPTY);
            memo_gen = 1;
        }
        let mut pass_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        let mut next_remaining = Vec::new();
        for &d in &remaining {
            let di = d.index() as usize;
            if c_fwd[di] != 0 || prop_unmapped[di].is_some() {
                continue;
            }
            let m = match match_owner_mapped_implicit(ctx, idx, d, c_fwd) {
                ImplicitMatch::None => match_rename_implicit_spec_or_member(
                    ctx.old_ast,
                    ctx.new_ast,
                    new_specs_by_tmpl,
                    d,
                    c_fwd,
                    &mut type_memo,
                    memo_gen,
                ),
                other => other,
            };
            match m {
                ImplicitMatch::Unique(d_prime) => {
                    pass_proposals.entry(d_prime).or_default().push(d);
                }
                ImplicitMatch::Ambiguous => {
                    ambiguous_deferred.insert(d);
                }
                ImplicitMatch::None => {
                    next_remaining.push(d);
                }
            }
        }
        let progressed = !pass_proposals.is_empty();
        commit_proposals_dense(pass_proposals, c_fwd, c_inv, prop_unmapped, conflicted);
        remaining = next_remaining;
        if !progressed {
            break;
        }
    }
    for d in ambiguous_deferred {
        let di = d.index() as usize;
        if c_fwd[di] == 0 && prop_unmapped[di].is_none() {
            prop_unmapped[di] = Some(UnmappedReason::Ambiguous);
        }
    }
    for d in remaining {
        let di = d.index() as usize;
        if c_fwd[di] == 0 && prop_unmapped[di].is_none() {
            prop_unmapped[di] = Some(if is_synthesized_decl(ctx.old_ast, d) {
                UnmappedReason::Synthesized
            } else {
                UnmappedReason::NoCounterpart
            });
        }
    }
}

fn match_rename_implicit_spec_or_member(
    old_ast: &Ast,
    new_ast: &Ast,
    new_specs_by_tmpl: &HashMap<DeclId, Vec<DeclId>>,
    d: DeclId,
    c_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
) -> ImplicitMatch {
    let n = old_ast.decls.get(d);
    let kind = n.kind();

    // Implicit template specialization: match by `(mapped template, args)`.
    if let Some((_, s)) = old_ast.spec_info(d)
        && matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        && let Some(tmpl_prime_raw) =
            dense_get(c_fwd, s.template).or_else(|| dense_get(c_fwd, old_ast.first(s.template)))
    {
        let tmpl_prime = new_ast.first(tmpl_prime_raw);
        if let Some(cands) = new_specs_by_tmpl.get(&tmpl_prime) {
            let mut matched = Vec::new();
            for &cand in cands {
                if new_ast.decls.get(cand).kind() != kind {
                    continue;
                }
                if let Some((_, ns)) = new_ast.spec_info(cand)
                    && certify_arg_list_pair(
                        old_ast, new_ast, c_fwd, type_memo, memo_gen, s.args, ns.args,
                    ) == SigCheck::Equal
                {
                    matched.push(cand);
                }
            }
            return match matched.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
    }

    // Member of a mapped implicit class template specialization (or local in an
    // instantiated function): match by `(mapped owner, pattern | raw_loc, kind)`.
    if let Some(owner) = n.ctx()
        && let Some(owner_prime) = dense_get(c_fwd, owner)
    {
        if let Some((_, ms)) = old_ast.member_spec_info(d)
            && let Some(pat_prime_raw) = dense_get(c_fwd, ms.instantiated_from)
                .or_else(|| dense_get(c_fwd, old_ast.first(ms.instantiated_from)))
        {
            let pat_prime = new_ast.first(pat_prime_raw);
            let matched: Vec<DeclId> = new_ast
                .members(owner_prime)
                .filter(|&m| {
                    new_ast.decls.get(m).kind() == kind
                        && new_ast.member_spec_info(m).is_some_and(|(_, nms)| {
                            new_ast.first(nms.instantiated_from) == pat_prime
                        })
                })
                .collect();
            return match matched.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
        if n.loc().is_valid() {
            let matched: Vec<DeclId> = new_ast
                .members(owner_prime)
                .filter(|&m| {
                    let mn = new_ast.decls.get(m);
                    mn.kind() == kind && mn.loc() == n.loc()
                })
                .collect();
            if matched.len() == 1 {
                return ImplicitMatch::Unique(matched[0]);
            }
        } else if n.has(DeclFlags::IMPLICIT) {
            let pname = portable_name(old_ast, d);
            let matched: Vec<DeclId> = new_ast
                .members(owner_prime)
                .filter(|&m| {
                    let mn = new_ast.decls.get(m);
                    mn.kind() == kind
                        && !mn.loc().is_valid()
                        && mn.has(DeclFlags::IMPLICIT)
                        && portable_name(new_ast, m) == pname
                })
                .collect();
            return match matched.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
    }

    ImplicitMatch::None
}

#[allow(clippy::too_many_arguments)]
fn owner_corresponds_for_rename(
    old_ast: &Ast,
    new_ast: &Ast,
    old_owners: &[Option<DeclId>],
    new_owners: &[Option<DeclId>],
    r_fwd: &[u32],
    spec: &RenameMapSpec,
    old_d: DeclId,
    new_d: DeclId,
) -> bool {
    // Exemption 1: a namespace declaration in a rename root's subtree may
    // differ in owner when wrapped under a new implied parent.
    if old_ast.decls.get(old_d).kind() == DeclKind::Namespace
        && spec.renamed_ns.contains(&old_ast.first(old_d))
    {
        return true;
    }
    let Some(old_owner) = old_owners.get(old_d.index() as usize).copied().flatten() else {
        return new_owners.get(new_d.index() as usize).copied().flatten().is_none();
    };
    let Some(expected) =
        DeclId::from_raw(r_fwd.get(old_owner.index() as usize).copied().unwrap_or(0))
    else {
        return false;
    };
    let Some(actual) = new_owners.get(new_d.index() as usize).copied().flatten() else {
        return false;
    };
    if actual == expected {
        return true;
    }
    // Exemption 2 & 3: when `old_owner` is a merged namespace or merged entity
    // (e.g. a class/template whose redeclarations merged), the P' member's
    // owner may point to any redeclaration of the same canonical P' entity.
    new_ast.first(actual) == new_ast.first(expected)
}

fn immediate_semantic_ns(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut cur = ast.decls.get(d).ctx();
    for _ in 0..64 {
        let c = cur?;
        match ast.decls.get(c).kind() {
            DeclKind::Namespace => return Some(ast.first(c)),
            DeclKind::LinkageSpec | DeclKind::Export => cur = ast.decls.get(c).ctx(),
            _ => return None,
        }
    }
    None
}

fn find_entity_violations_for_rename(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    spec: &RenameMapSpec,
) -> (Vec<DeclId>, Vec<CompatibleMerge>) {
    let mut p_group_to_pp: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();
    let mut pp_group_to_p: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();

    for (idx, &new_raw) in r_fwd.iter().enumerate().skip(1) {
        if new_raw == 0 {
            continue;
        }
        let old_d = DeclId::new(idx as u32);
        let new_d = DeclId::new(new_raw);
        let old_first = old_ast.first(old_d);
        let new_first = new_ast.first(new_d);
        p_group_to_pp.entry(old_first).or_default().insert(new_first);
        pp_group_to_p.entry(new_first).or_default().insert(old_first);
    }

    let mut bad_old_groups: BTreeSet<DeclId> = BTreeSet::new();
    let mut bad_new_groups: BTreeSet<DeclId> = BTreeSet::new();
    let mut compatible_merges: Vec<CompatibleMerge> = Vec::new();

    // Entity splits are NEVER exempt.
    for (old_first, new_set) in &p_group_to_pp {
        if new_set.len() > 1 {
            bad_old_groups.insert(*old_first);
        }
    }

    // Entity merges: exempt ONLY under Exemption 2 (namespace group merge) or
    // Exemption 3 (non-namespace entities directly in one merged scope from
    // pairwise distinct original namespaces).
    for (&new_first, old_set) in &pp_group_to_p {
        if old_set.len() <= 1 {
            continue;
        }
        let all_ns = old_set.iter().all(|&d| old_ast.decls.get(d).kind() == DeclKind::Namespace);
        if all_ns {
            let mut groups = old_set.iter().filter_map(|&d| spec.ns_group.get(&d).copied());
            if let Some(first_g) = groups.next()
                && old_set.iter().all(|&d| spec.ns_group.get(&d) == Some(&first_g))
            {
                continue;
            }
            bad_new_groups.insert(new_first);
            continue;
        }
        // Exemption 3 check.
        let mut common_group: Option<u32> = None;
        let mut seen_orig_ns: HashSet<DeclId> = HashSet::new();
        let mut exempt3 = true;
        for &od in old_set {
            if old_ast.decls.get(od).kind() == DeclKind::Namespace {
                exempt3 = false;
                break;
            }
            let Some(orig_ns) = immediate_semantic_ns(old_ast, od) else {
                exempt3 = false;
                break;
            };
            let Some(&g) = spec.ns_group.get(&orig_ns) else {
                exempt3 = false;
                break;
            };
            if !spec.merged_groups.contains(&g) {
                exempt3 = false;
                break;
            }
            if let Some(prev_g) = common_group
                && prev_g != g
            {
                exempt3 = false;
                break;
            }
            common_group = Some(g);
            if !seen_orig_ns.insert(orig_ns) {
                exempt3 = false;
                break;
            }
        }
        if exempt3 {
            // Skip template patterns whose owning template already carries the merge.
            let is_pattern = old_set.iter().any(|&od| old_ast.described_template(od).is_some());
            if !is_pattern {
                compatible_merges.push(CompatibleMerge {
                    new_first,
                    old_entities: old_set.iter().copied().collect(),
                });
            }
        } else {
            bad_new_groups.insert(new_first);
        }
    }

    if bad_old_groups.is_empty() && bad_new_groups.is_empty() {
        return (Vec::new(), compatible_merges);
    }

    let mut poisoned = Vec::new();
    for (idx, &new_raw) in r_fwd.iter().enumerate().skip(1) {
        if new_raw == 0 {
            continue;
        }
        let old_d = DeclId::new(idx as u32);
        let new_d = DeclId::new(new_raw);
        if bad_old_groups.contains(&old_ast.first(old_d))
            || bad_new_groups.contains(&new_ast.first(new_d))
        {
            poisoned.push(old_d);
        }
    }
    (poisoned, Vec::new())
}

type MultiBuiltinKey = (u8, PortableName, Vec<(u8, PortableName)>);

fn implicit_member_sig(ast: &Ast, d: DeclId) -> Vec<(u8, PortableName)> {
    let mut sig: Vec<(u8, PortableName)> = ast
        .members(d)
        .filter(|&m| !ast.decls.get(m).loc().is_valid())
        .map(|m| (ast.decls.get(m).kind() as u8, portable_name(ast, m)))
        .collect();
    sig.sort();
    sig
}

fn rename_tu_implicit_key(ast: &Ast, d: DeclId) -> Option<(u8, PortableName, Option<String>)> {
    let n = ast.decls.get(d);
    if !n.has(DeclFlags::IMPLICIT) || n.loc().is_valid() {
        return None;
    }
    let ctx = n.ctx()?;
    if ast.redecl_context(ctx) != ast.tu {
        return None;
    }
    let ty_str = n.ty().map(|ty| {
        let names = DiagNames::new(ast, None, 22);
        print_type(&ast.types, &names, ty, PrintOptions::default())
    });
    Some((n.kind() as u8, portable_name(ast, d), ty_str))
}

fn check_exemption3_var_answers_mismatch(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_ans: Option<&DeclAnswers>,
    new_ans: Option<&DeclAnswers>,
) -> bool {
    let Some(oa) = old_ans else {
        // First declaration in P had no redeclaration-check answers; extra
        // redecl-check evaluations on the compatible redeclaration in P' do
        // not invalidate it (stored constant values are still checked by
        // `check_stored_value_mismatch`).
        return false;
    };
    let Some(na) = new_ans else {
        return true;
    };
    if oa.sat_digest != 0 && oa.sat_digest != na.sat_digest {
        return true;
    }
    if oa.val_ids.len() > na.val_ids.len() {
        return true;
    }
    for (&ov, &nv) in oa.val_ids.iter().zip(&na.val_ids) {
        if certify_const_value_pair(old_ast, new_ast, r_fwd, type_memo, memo_gen, ov, nv)
            != SigCheck::Equal
        {
            return true;
        }
    }
    false
}

fn is_exemption3_var_redecl(
    old_ast: &Ast,
    new_ast: &Ast,
    spec: &RenameMapSpec,
    old_d: DeclId,
    new_d: DeclId,
) -> bool {
    if old_ast.decls.get(old_d).kind() != DeclKind::Var
        || new_ast.decls.get(new_d).kind() != DeclKind::Var
    {
        return false;
    }
    if old_ast.first(old_d) != old_d || new_ast.first(new_d) == new_d {
        return false;
    }
    let Some(orig_ns) = immediate_semantic_ns(old_ast, old_d) else {
        return false;
    };
    spec.ns_group.get(&orig_ns).is_some_and(|g| spec.merged_groups.contains(g))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_and_apply_basic_and_adjacent() {
        let orig = b"0123456789";
        let (out, sorted) = validate_and_apply_replacements(
            orig,
            &[
                TextReplacement::new(5, 8, "XYZ"),
                TextReplacement::new(2, 5, "A"),
                TextReplacement::insert(0, ">>"),
            ],
        )
        .unwrap();
        assert_eq!(out, b">>01AXYZ89");
        assert_eq!(sorted.len(), 3);
        assert_eq!((sorted[0].start, sorted[0].end), (0, 0));
        assert_eq!((sorted[1].start, sorted[1].end), (2, 5));
        assert_eq!((sorted[2].start, sorted[2].end), (5, 8));
    }

    #[test]
    fn validate_rejects_overlap_duplicate_insert_and_oob() {
        let orig = b"012345";
        assert_eq!(
            validate_and_apply_replacements(orig, &[TextReplacement::new(4, 2, "")]),
            Err(EditValidationError::OutOfBounds { start: 4, end: 2, file_len: 6 })
        );
        assert_eq!(
            validate_and_apply_replacements(orig, &[TextReplacement::new(0, 7, "")]),
            Err(EditValidationError::OutOfBounds { start: 0, end: 7, file_len: 6 })
        );
        assert_eq!(
            validate_and_apply_replacements(
                orig,
                &[TextReplacement::new(1, 4, "a"), TextReplacement::new(3, 5, "b")],
            ),
            Err(EditValidationError::Overlapping { first: (1, 4), second: (3, 5) })
        );
        assert_eq!(
            validate_and_apply_replacements(
                orig,
                &[TextReplacement::insert(2, "a"), TextReplacement::insert(2, "b")],
            ),
            Err(EditValidationError::Overlapping { first: (2, 2), second: (2, 2) })
        );
    }

    #[test]
    fn shift_range_and_braced_scope_math() {
        let reps = vec![
            TextReplacement::new(2, 5, "ABCDEF"), // +3
            TextReplacement::new(10, 14, ""),     // -4
        ];
        assert_eq!(shift_range(0, 2, &reps), ShiftOutcome::Shifted(0, 2));
        assert_eq!(shift_range(5, 9, &reps), ShiftOutcome::Shifted(8, 12));
        assert_eq!(shift_range(14, 20, &reps), ShiftOutcome::Shifted(13, 19));
        assert_eq!(shift_range(3, 6, &reps), ShiftOutcome::Changed);
        assert_eq!(shift_range(10, 14, &reps), ShiftOutcome::Deleted);
        assert_eq!(shift_range(11, 13, &reps), ShiftOutcome::Deleted);

        // Braced scope: header [0, 10), interior [10, 15), footer [15, 16)
        assert_eq!(
            shift_braced_scope(0, 16, 10, 15, &[TextReplacement::insert(10, "void f(){}")]),
            ShiftOutcome::Shifted(0, 26)
        );
        assert_eq!(
            shift_braced_scope(0, 16, 10, 15, &[TextReplacement::insert(15, "void f(){}")]),
            ShiftOutcome::Shifted(0, 26)
        );
        assert_eq!(
            shift_braced_scope(0, 16, 10, 15, &[TextReplacement::new(4, 7, "New")]),
            ShiftOutcome::Changed
        );
        assert_eq!(
            shift_braced_scope(0, 16, 10, 15, &[TextReplacement::delete(0, 16)]),
            ShiftOutcome::Deleted
        );
    }

    #[test]
    fn normalize_path_collapses_dots() {
        assert_eq!(normalize_path(Path::new("/a/b/../c/./d.h")), PathBuf::from("/a/c/d.h"));
        assert_eq!(normalize_path(Path::new("a/b/../c")), PathBuf::from("a/c"));
    }

    #[test]
    fn contains_cpp_token_ignores_comments_and_whitespace() {
        assert!(!contains_cpp_token(""));
        assert!(!contains_cpp_token("   \n\t  "));
        assert!(!contains_cpp_token("// line comment\n  /* block comment */ \n"));
        assert!(contains_cpp_token("  int x;"));
        assert!(contains_cpp_token("// c\nnamespace N {}"));
        assert!(contains_cpp_token("/* unterminated"));
    }

    #[test]
    fn commit_proposals_dense_evicts_cross_pass_collisions() {
        let mut c_fwd = vec![0u32; 50];
        let mut c_inv = vec![0u32; 250];
        let mut prop_unmapped = vec![None; 50];
        let mut conflicted = vec![false; 250];

        let p1 = DeclId::new(10);
        let p2 = DeclId::new(20);
        let p3 = DeclId::new(30);
        let p_ok = DeclId::new(40);
        let target = DeclId::new(100);
        let target_ok = DeclId::new(200);

        // Pass 1 maps p1 -> target and p_ok -> target_ok.
        let mut pass1 = BTreeMap::new();
        pass1.insert(target, vec![p1]);
        pass1.insert(target_ok, vec![p_ok]);
        commit_proposals_dense(pass1, &mut c_fwd, &mut c_inv, &mut prop_unmapped, &mut conflicted);
        assert_eq!(c_fwd[10], 100);
        assert_eq!(c_inv[100], 10);

        // Pass 2 proposes p2 -> target: BOTH p1 and p2 must be evicted as Ambiguous!
        let mut pass2 = BTreeMap::new();
        pass2.insert(target, vec![p2]);
        commit_proposals_dense(pass2, &mut c_fwd, &mut c_inv, &mut prop_unmapped, &mut conflicted);
        assert_eq!(c_fwd[10], 0);
        assert_eq!(c_fwd[20], 0);
        assert_eq!(c_inv[100], 0);
        assert_eq!(prop_unmapped[10], Some(UnmappedReason::Ambiguous));
        assert_eq!(prop_unmapped[20], Some(UnmappedReason::Ambiguous));

        // Pass 3 proposes p3 -> target: target stays permanently conflicted!
        let mut pass3 = BTreeMap::new();
        pass3.insert(target, vec![p3]);
        commit_proposals_dense(pass3, &mut c_fwd, &mut c_inv, &mut prop_unmapped, &mut conflicted);
        assert_eq!(c_fwd[30], 0);
        assert_eq!(c_inv[100], 0);
        assert_eq!(prop_unmapped[30], Some(UnmappedReason::Ambiguous));
        assert_eq!(c_fwd[40], 200);
    }
}
