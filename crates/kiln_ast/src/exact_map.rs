//! Total old-to-new declaration map [`DeclMap`] and pre-image lookup
//! annotation for exact-path re-parsing of edited translation units
//! (spec/ast.md §4.3.3, WP-3994).
//!
//! Plain namespace-qualified lookup and its ambiguity classification live in
//! [`crate::lookup`] (spec/ast.md §4.3.2); this module re-exports
//! [`NsLookupKind`], [`NsLookupEntry`], and [`NsLookupResult`] and owns only
//! `DeclMap` construction and pre-image annotation.
//!
//! Zero global mutable state; every output collection uses deterministic
//! `DeclId` ordering (`BTreeMap` / sorted `Vec`).
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::path::{Component, Path, PathBuf};

use kiln_source::{FileId, SourceManager};

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, TemplLinkKind};
use crate::decl_extents::{DeclExtent, FileRangeError};
use crate::diag_names::DiagNames;
use crate::exact_map_equiv::moved_decl_compatible;
use crate::ids::DeclId;
pub use crate::lookup::{LookupKind as NsLookupKind, NsLookupEntry, NsLookupResult};
use crate::names::{DeclName, DeclNameView, OverloadedOperator};
use crate::types::{TypeNames, TypeView};

// ---------------------------------------------------------------------------
// §4.3.3 Exact-path edits, closed UnmappedReason, DeclMap, and mapped lookup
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

/// Computes the [`FileIdentity`] of an absolute (or working-directory-resolved)
/// filesystem path.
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
pub fn file_identity_in_sm(sm: &SourceManager, file: FileId) -> Option<FileIdentity> {
    if let Some(p) = sm.disk_path(file) {
        return Some(file_identity_of_path(&p));
    }
    let name = sm.file_name(file);
    if matches!(name, "<built-in>" | "<command line>" | "<scratch space>" | "") {
        return None;
    }
    Some(FileIdentity::Virtual(name.to_owned()))
}

/// Why a declaration from `P` has no counterpart in `P'`'s [`DeclMap`]
/// (spec/ast.md §4.3.2).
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
    /// declaration in `P'` (including moved declarations whose pasted range
    /// did not yield a matching declaration in `P'`).
    NoCounterpart,
    /// More than one declaration in `P'` matched the expected key, or more
    /// than one declaration in `P` competed for the same declaration in `P'`.
    /// Rather than guessing, all competing declarations are left unmapped.
    Ambiguous,
    /// The declaration's owning declaration in `P` did not map to its
    /// candidate's owning declaration in `P'` (for example, an interior
    /// declaration of a rejected or unmapped moved block, or a parameter,
    /// template pattern, member, or local whose owner was unmapped or evicted).
    OwnerUnmapped,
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
        }
    }
}

impl fmt::Display for UnmappedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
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

/// Total, 1-to-1 declaration map from `P`'s [`Ast`] to `P'`'s [`Ast`]
/// (spec/ast.md §4.3.2, WP-3994).
///
/// Every `DeclId` in `P` appears in **either** `forward` **or** `unmapped`
/// (disjoint, exhaustive partition). Every `P'` `DeclId` in `inverse` has
/// exactly one pre-image in `P` (`forward` and `inverse` are exact inverses).
/// Stored in `BTreeMap`s for deterministic iteration and serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclMap {
    forward: BTreeMap<DeclId, DeclId>,
    inverse: BTreeMap<DeclId, DeclId>,
    unmapped: BTreeMap<DeclId, UnmappedReason>,
}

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

    /// Verifies totality and 1-to-1 bijection invariants against `old_ast` (`P`)
    /// and `new_ast` (`P'`). Returns `Ok(())` when every invariant holds.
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

    /// Deterministic canonical text representation of this map (for
    /// byte-identical determinism checks).
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "mapped={} unmapped={}", self.forward.len(), self.unmapped.len());
        for (&p, &pp) in &self.forward {
            let _ = writeln!(out, "M {} -> {}", p.index(), pp.index());
        }
        for (&p, &r) in &self.unmapped {
            let _ = writeln!(out, "U {} {}", p.index(), r.as_str());
        }
        out
    }

    /// Builds a total, 1-to-1 [`DeclMap`] from `(old_ast, old_sm)` (`P`) to
    /// `(new_ast, new_sm)` (`P'`) given pre-resolved edits and moves.
    #[allow(clippy::too_many_lines, reason = "top-level multi-pass DeclMap construction pipeline")]
    pub fn build(
        old_ast: &Ast,
        old_sm: &SourceManager,
        new_ast: &Ast,
        new_sm: &SourceManager,
        edits: &[ResolvedFileEdit],
        moves: &[ResolvedMove],
    ) -> DeclMap {
        let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
            edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
        let move_map: BTreeMap<DeclId, &ResolvedMove> = moves.iter().map(|m| (m.decl, m)).collect();

        let old_files = build_file_id_map(old_sm);
        let new_files = build_file_id_map(new_sm);
        let old_inc_ranks = build_inclusion_ranks(old_ast, old_sm, &old_files);
        let new_inc_ranks = build_inclusion_ranks(new_ast, new_sm, &new_files);
        let new_index = build_new_index(new_ast, new_sm, &new_files, &new_inc_ranks);
        let moved_blocks = collect_moved_blocks(old_ast, old_sm, &old_files, moves);
        let old_owners = build_decl_owners(old_ast);
        let new_owners = build_decl_owners(new_ast);

        let mut forward: BTreeMap<DeclId, DeclId> = BTreeMap::new();
        let mut inverse: BTreeMap<DeclId, DeclId> = BTreeMap::new();
        let mut unmapped: BTreeMap<DeclId, UnmappedReason> = BTreeMap::new();
        let mut conflicted: BTreeSet<DeclId> = BTreeSet::new();

        // Pass 0: TranslationUnit root.
        forward.insert(old_ast.tu, new_ast.tu);
        inverse.insert(new_ast.tu, old_ast.tu);

        let ctx = Pass1Ctx {
            old_ast,
            old_sm,
            old_files: &old_files,
            old_inc_ranks: &old_inc_ranks,
            old_owners: &old_owners,
            new_ast,
            new_owners: &new_owners,
            new_index: &new_index,
            edit_map: &edit_map,
            move_map: &move_map,
            moved_blocks: &moved_blocks,
        };

        // Pass 1A: Unmoved (kept) declarations first so all untouched prelude
        // declarations (tags, concepts, namespaces, unnamed structs, primary
        // templates, etc.) are already in `forward` when Pass 1B/1C check
        // semantic identity of moved declarations.
        let mut kept_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        let mut explicit_moved: Vec<DeclId> = Vec::new();
        let mut moved_interior: Vec<MovedInteriorItem> = Vec::new();
        let mut deferred_implicit: Vec<DeclId> = Vec::new();
        for d in old_ast.decls.ids() {
            if d == old_ast.tu {
                continue;
            }
            match ctx.classify_kept_or_partition(d) {
                PartitionDecision::Propose(d_prime) => {
                    kept_proposals.entry(d_prime).or_default().push(d);
                }
                PartitionDecision::Unmapped(reason) => {
                    unmapped.insert(d, reason);
                }
                PartitionDecision::ExplicitMove => explicit_moved.push(d),
                PartitionDecision::MovedInterior(item) => moved_interior.push(item),
                PartitionDecision::DeferImplicit => deferred_implicit.push(d),
            }
        }
        commit_proposals(
            kept_proposals,
            &mut forward,
            &mut inverse,
            &mut unmapped,
            &mut conflicted,
        );

        // Pre-map unique TU-scope implicit builtins before Pass 1B so moved
        // declarations referencing compiler builtins resolve via `forward`.
        let p2_idx = build_pass2_index(old_ast, new_ast);
        let mut builtin_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        let mut remaining_implicit: Vec<DeclId> = Vec::with_capacity(deferred_implicit.len());
        for d in deferred_implicit {
            if let Some(bk) = is_tu_builtin_decl(old_ast, d)
                && let (Some(old_b), Some(new_b)) =
                    (p2_idx.old_builtins.get(&bk), p2_idx.new_builtins.get(&bk))
                && old_b.len() == 1
                && new_b.len() == 1
                && !inverse.contains_key(&new_b[0])
            {
                builtin_proposals.entry(new_b[0]).or_default().push(d);
            } else {
                remaining_implicit.push(d);
            }
        }
        commit_proposals(
            builtin_proposals,
            &mut forward,
            &mut inverse,
            &mut unmapped,
            &mut conflicted,
        );

        // Pass 1B: Explicitly moved declarations (fixed-point up to 4 rounds so
        // mutually dependent declarations moved in the same edit, e.g. a moved
        // struct and a moved function using it, resolve cleanly).
        ctx.run_pass1b_explicit_moves(
            explicit_moved,
            &mut forward,
            &mut inverse,
            &mut unmapped,
            &mut conflicted,
        );

        // Pass 1C: Interior declarations of moved blocks — strictly gated on
        // the enclosing explicit MovedDecl being mapped in `forward` (HIGH-1)
        // and checked by deny-by-default semantic compatibility (MED-1).
        ctx.run_pass1c_moved_interior(
            moved_interior,
            &mut forward,
            &mut inverse,
            &mut unmapped,
            &mut conflicted,
        );

        // Pass 2: Owner-mapped implicit/synthesized declarations (fixed-point,
        // up to 5 iterations: class implicits, using shadows, deduction guides,
        // lambdas -> call_op / guide patterns / template params / implicit params).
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
        run_pass2_implicits(
            &p2_ctx,
            &p2_idx,
            remaining_implicit,
            &mut forward,
            &mut inverse,
            &mut unmapped,
            &mut conflicted,
        );

        // Pass 3: Universal owner-coherence fixed-point (HIGH-1). Every mapped
        // non-TU, non-explicitly-moved declaration must have its owner in `P`
        // mapped to its counterpart's owner in `P'`, and template/pattern pairs
        // must remain mutually coherent.
        enforce_owner_coherence(
            old_ast,
            new_ast,
            &old_owners,
            &new_owners,
            &move_map,
            &mut forward,
            &mut inverse,
            &mut unmapped,
        );

        DeclMap { forward, inverse, unmapped }
    }
}

struct Pass1Ctx<'a> {
    old_ast: &'a Ast,
    old_sm: &'a SourceManager,
    old_files: &'a BTreeMap<FileId, FileIdentity>,
    old_inc_ranks: &'a BTreeMap<(FileIdentity, u32), u32>,
    old_owners: &'a [Option<DeclId>],
    new_ast: &'a Ast,
    new_owners: &'a [Option<DeclId>],
    new_index: &'a NewIndex,
    edit_map: &'a BTreeMap<&'a FileIdentity, &'a [TextReplacement]>,
    move_map: &'a BTreeMap<DeclId, &'a ResolvedMove>,
    moved_blocks: &'a [MovedBlock],
}

struct MovedInteriorItem {
    decl: DeclId,
    start: u32,
    end: u32,
    kind: DeclKind,
    name: PortableName,
    blk_idx: usize,
}

enum PartitionDecision {
    Propose(DeclId),
    Unmapped(UnmappedReason),
    ExplicitMove,
    MovedInterior(MovedInteriorItem),
    DeferImplicit,
}

impl Pass1Ctx<'_> {
    fn from_match(m: MatchOutcome) -> PartitionDecision {
        match m {
            MatchOutcome::Unique(d_prime) => PartitionDecision::Propose(d_prime),
            MatchOutcome::None => PartitionDecision::Unmapped(UnmappedReason::NoCounterpart),
            MatchOutcome::Ambiguous => PartitionDecision::Unmapped(UnmappedReason::Ambiguous),
        }
    }

    fn classify_kept_or_partition(&self, d: DeclId) -> PartitionDecision {
        if self.move_map.contains_key(&d) {
            return PartitionDecision::ExplicitMove;
        }

        let kind = self.old_ast.decls.get(d).kind();
        let name = portable_name(self.old_ast, d);

        let Some(ext) = self.old_ast.decl_extents.get(d) else {
            return PartitionDecision::DeferImplicit;
        };
        if is_macro_made(self.old_ast, d, ext) {
            return PartitionDecision::Unmapped(UnmappedReason::MacroExpansion);
        }

        let fr = match self.old_ast.decl_extents.decl_file_range(d, self.old_sm) {
            Ok(fr) => fr,
            Err(FileRangeError::NoExtent) => return PartitionDecision::DeferImplicit,
            Err(FileRangeError::MacroSpansFiles) => {
                return PartitionDecision::Unmapped(UnmappedReason::MacroExpansion);
            }
            Err(
                FileRangeError::SpansFiles
                | FileRangeError::Synthetic
                | FileRangeError::Imported
                | FileRangeError::StaleFile,
            ) => {
                return PartitionDecision::Unmapped(if is_synthesized_decl(self.old_ast, d) {
                    UnmappedReason::Synthesized
                } else {
                    UnmappedReason::NonContiguousExtent
                });
            }
        };

        let Some(orig_file) = self.old_files.get(&fr.file) else {
            return PartitionDecision::Unmapped(if is_synthesized_decl(self.old_ast, d) {
                UnmappedReason::Synthesized
            } else {
                UnmappedReason::NonContiguousExtent
            });
        };

        if let Some(blk_idx) = self.moved_blocks.iter().position(|b| {
            b.decl != d
                && &b.orig_file == orig_file
                && b.orig_start <= fr.start
                && fr.end <= b.orig_end
        }) {
            return PartitionDecision::MovedInterior(MovedInteriorItem {
                decl: d,
                start: fr.start,
                end: fr.end,
                kind,
                name,
                blk_idx,
            });
        }

        self.match_kept_decl(d, ext, orig_file, fr.start, fr.end, kind, name)
    }

    fn run_pass1b_explicit_moves(
        &self,
        mut remaining: Vec<DeclId>,
        forward: &mut BTreeMap<DeclId, DeclId>,
        inverse: &mut BTreeMap<DeclId, DeclId>,
        unmapped: &mut BTreeMap<DeclId, UnmappedReason>,
        conflicted: &mut BTreeSet<DeclId>,
    ) {
        let mut ambiguous_seen: BTreeSet<DeclId> = BTreeSet::new();
        for _ in 0..4 {
            let mut proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
            let mut next_remaining = Vec::new();
            for &d in &remaining {
                if forward.contains_key(&d) || unmapped.contains_key(&d) {
                    continue;
                }
                let m = self.move_map[&d];
                let key = PrimaryKey {
                    file: m.target_file.clone(),
                    start: m.target_start,
                    end: m.target_end,
                    kind: self.old_ast.decls.get(d).kind() as u8,
                    name: portable_name(self.old_ast, d),
                };
                let subs = shifted_subranges_for_explicit_move(self.old_ast, self.old_sm, d, m);
                let outcome = self.new_index.resolve_with_filter(&key, subs, None, None, |cand| {
                    moved_decl_compatible(self.old_ast, self.new_ast, forward, d, cand)
                });
                match outcome {
                    MatchOutcome::Unique(d_prime) => {
                        proposals.entry(d_prime).or_default().push(d);
                    }
                    MatchOutcome::Ambiguous => {
                        ambiguous_seen.insert(d);
                    }
                    MatchOutcome::None => {
                        next_remaining.push(d);
                    }
                }
            }
            let progressed = !proposals.is_empty();
            commit_proposals(proposals, forward, inverse, unmapped, conflicted);
            remaining = next_remaining;
            if !progressed {
                break;
            }
        }
        for d in ambiguous_seen {
            if !forward.contains_key(&d) {
                unmapped.entry(d).or_insert(UnmappedReason::Ambiguous);
            }
        }
        for d in remaining {
            if !forward.contains_key(&d) {
                unmapped.entry(d).or_insert(UnmappedReason::NoCounterpart);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "gated moved-block interior fixed-point loop")]
    fn run_pass1c_moved_interior(
        &self,
        items: Vec<MovedInteriorItem>,
        forward: &mut BTreeMap<DeclId, DeclId>,
        inverse: &mut BTreeMap<DeclId, DeclId>,
        unmapped: &mut BTreeMap<DeclId, UnmappedReason>,
        conflicted: &mut BTreeSet<DeclId>,
    ) {
        let mut active: Vec<MovedInteriorItem> = Vec::with_capacity(items.len());
        for item in items {
            let blk = &self.moved_blocks[item.blk_idx];
            // HIGH-1 gate: interior declarations of a rejected/unmapped moved
            // block are NEVER eligible to map.
            if !forward.contains_key(&blk.decl) {
                unmapped.insert(item.decl, UnmappedReason::OwnerUnmapped);
                continue;
            }
            if blk.rigid_delta.is_none() {
                unmapped.insert(item.decl, UnmappedReason::ExtentChangedByEdit);
                continue;
            }
            active.push(item);
        }

        let mut ambiguous_seen: BTreeSet<DeclId> = BTreeSet::new();
        for _ in 0..4 {
            let mut proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
            let mut next_active = Vec::new();
            for item in active {
                if forward.contains_key(&item.decl) || unmapped.contains_key(&item.decl) {
                    continue;
                }
                let blk = &self.moved_blocks[item.blk_idx];
                if !forward.contains_key(&blk.decl) {
                    unmapped.insert(item.decl, UnmappedReason::OwnerUnmapped);
                    continue;
                }
                let old_owner = self.old_owners.get(item.decl.index() as usize).copied().flatten();
                if let Some(oo) = old_owner
                    && unmapped.contains_key(&oo)
                {
                    unmapped.insert(item.decl, UnmappedReason::OwnerUnmapped);
                    continue;
                }
                let want_new_owner = old_owner.and_then(|oo| forward.get(&oo).copied());
                let Some(delta) = blk.rigid_delta else {
                    unmapped.insert(item.decl, UnmappedReason::ExtentChangedByEdit);
                    continue;
                };
                let (Some(new_s), Some(new_e)) =
                    (shift_u32(item.start, delta), shift_u32(item.end, delta))
                else {
                    unmapped.insert(item.decl, UnmappedReason::ExtentChangedByEdit);
                    continue;
                };
                let ext = self.old_ast.decl_extents.get(item.decl);
                let subs = ext.map_or_else(SubRanges::default, |ext| SubRanges {
                    own: own_file_range(ext, self.old_sm)
                        .and_then(|(s, e)| Some((shift_u32(s, delta)?, shift_u32(e, delta)?))),
                    name: name_file_range(ext, self.old_sm)
                        .and_then(|(s, e)| Some((shift_u32(s, delta)?, shift_u32(e, delta)?))),
                });
                let key = PrimaryKey {
                    file: blk.target_file.clone(),
                    start: new_s,
                    end: new_e,
                    kind: item.kind as u8,
                    name: item.name.clone(),
                };
                let outcome = self.new_index.resolve_with_filter(&key, subs, None, None, |cand| {
                    if let Some(expected_owner) = want_new_owner
                        && self.new_owners.get(cand.index() as usize).copied().flatten()
                            != Some(expected_owner)
                    {
                        return false;
                    }
                    moved_decl_compatible(self.old_ast, self.new_ast, forward, item.decl, cand)
                });
                match outcome {
                    MatchOutcome::Unique(d_prime) => {
                        proposals.entry(d_prime).or_default().push(item.decl);
                    }
                    MatchOutcome::Ambiguous => {
                        ambiguous_seen.insert(item.decl);
                    }
                    MatchOutcome::None => {
                        next_active.push(item);
                    }
                }
            }
            let progressed = !proposals.is_empty();
            commit_proposals(proposals, forward, inverse, unmapped, conflicted);
            active = next_active;
            if !progressed {
                break;
            }
        }
        for d in ambiguous_seen {
            if !forward.contains_key(&d) {
                unmapped.entry(d).or_insert(UnmappedReason::Ambiguous);
            }
        }
        for item in active {
            if !forward.contains_key(&item.decl) {
                let reason = self
                    .old_owners
                    .get(item.decl.index() as usize)
                    .copied()
                    .flatten()
                    .filter(|oo| !forward.contains_key(oo))
                    .map_or(UnmappedReason::NoCounterpart, |_| UnmappedReason::OwnerUnmapped);
                unmapped.entry(item.decl).or_insert(reason);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn match_kept_decl(
        &self,
        d: DeclId,
        ext: &DeclExtent,
        orig_file: &FileIdentity,
        start: u32,
        end: u32,
        kind: DeclKind,
        name: PortableName,
    ) -> PartitionDecision {
        let owner = owner_path(self.old_ast, d);
        let inc_ord = inclusion_ord_of(self.old_sm, ext, start, orig_file, self.old_inc_ranks);
        let (new_s, new_e, subs) = if let Some(&reps) = self.edit_map.get(orig_file) {
            let (ns, ne) = match shift_decl_extent(kind, start, end, ext, self.old_sm, reps) {
                ShiftOutcome::Shifted(s, e) => (s, e),
                ShiftOutcome::Deleted => {
                    return PartitionDecision::Unmapped(UnmappedReason::DeletedByEdit);
                }
                ShiftOutcome::Changed => {
                    return PartitionDecision::Unmapped(UnmappedReason::ExtentChangedByEdit);
                }
            };
            let subs = SubRanges {
                own: own_file_range(ext, self.old_sm).and_then(|(s, e)| {
                    match shift_range(s, e, reps) {
                        ShiftOutcome::Shifted(a, b) => Some((a, b)),
                        _ => None,
                    }
                }),
                name: name_file_range(ext, self.old_sm).and_then(|(s, e)| {
                    match shift_range(s, e, reps) {
                        ShiftOutcome::Shifted(a, b) => Some((a, b)),
                        _ => None,
                    }
                }),
            };
            (ns, ne, subs)
        } else {
            (
                start,
                end,
                SubRanges {
                    own: own_file_range(ext, self.old_sm),
                    name: name_file_range(ext, self.old_sm),
                },
            )
        };
        let key = PrimaryKey {
            file: orig_file.clone(),
            start: new_s,
            end: new_e,
            kind: kind as u8,
            name,
        };
        Self::from_match(self.new_index.resolve(&key, subs, Some(&owner), inc_ord))
    }
}

/// Builds the direct semantic owner table (`decl_index -> Option<owner>`) for
/// every declaration in `ast`, covering all structural ownership edges in
/// Kiln's AST (template -> pattern, template/partial-spec/TTP -> template
/// params, function -> params, using -> shadows, lambda closure -> owner,
/// structured binding -> decomposition var, implicit deduction guide -> class
/// template, and lexical/semantic `ctx` for members, locals, and scopes).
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

    owners
}

/// Fixed-point owner-coherence eviction (HIGH-1): after all mapping passes and
/// collision evictions, every mapped non-TU, non-explicitly-moved declaration
/// `d -> d'` must have `owner_P'(d') == forward(owner_P(d))`, and any template
/// whose pattern was rejected as `NoCounterpart` or `Ambiguous` is evicted as
/// well. Runs to a fixed point so evictions cascade monotonically from outer
/// owners to all nested patterns, parameters, members, shadows, and locals.
#[allow(clippy::too_many_arguments)]
fn enforce_owner_coherence(
    old_ast: &Ast,
    new_ast: &Ast,
    old_owners: &[Option<DeclId>],
    new_owners: &[Option<DeclId>],
    move_map: &BTreeMap<DeclId, &ResolvedMove>,
    forward: &mut BTreeMap<DeclId, DeclId>,
    inverse: &mut BTreeMap<DeclId, DeclId>,
    unmapped: &mut BTreeMap<DeclId, UnmappedReason>,
) {
    loop {
        let mut to_evict: Vec<DeclId> = Vec::new();
        for (&d, &d_prime) in forward.iter() {
            if d == old_ast.tu {
                continue;
            }
            // Explicit MovedDecl entries legitimately move from one lexical
            // scope to another (e.g. namespace A -> namespace B).
            if !move_map.contains_key(&d)
                && let Some(old_owner) = old_owners.get(d.index() as usize).copied().flatten()
            {
                let expected_new_owner = forward.get(&old_owner).copied();
                let actual_new_owner = new_owners.get(d_prime.index() as usize).copied().flatten();
                if expected_new_owner.is_none() || actual_new_owner != expected_new_owner {
                    to_evict.push(d);
                    continue;
                }
            }
            // Bidirectional template <-> pattern coherence: if a template's
            // pattern was rejected as incompatible/ambiguous (or mapped to a
            // different template's pattern), the template must not stay mapped.
            if let Some(ti_old) = old_ast.template_info(d)
                && let Some(pat_old) = ti_old.pattern
            {
                let expected_pat_new = new_ast.template_info(d_prime).and_then(|t| t.pattern);
                if let Some(&pat_new) = forward.get(&pat_old) {
                    if expected_pat_new != Some(pat_new) {
                        to_evict.push(d);
                    }
                } else if matches!(
                    unmapped.get(&pat_old),
                    Some(UnmappedReason::NoCounterpart | UnmappedReason::Ambiguous)
                ) {
                    to_evict.push(d);
                }
            }
        }
        if to_evict.is_empty() {
            break;
        }
        for d in to_evict {
            if let Some(d_prime) = forward.remove(&d) {
                inverse.remove(&d_prime);
                unmapped.insert(d, UnmappedReason::OwnerUnmapped);
            }
        }
    }
}

fn collect_moved_blocks(
    old_ast: &Ast,
    old_sm: &SourceManager,
    old_files: &BTreeMap<FileId, FileIdentity>,
    moves: &[ResolvedMove],
) -> Vec<MovedBlock> {
    let mut moved_blocks = Vec::new();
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
            let rigid_delta =
                (orig_len == target_len).then(|| i64::from(m.target_start) - i64::from(fr.start));
            moved_blocks.push(MovedBlock {
                decl: m.decl,
                orig_file: orig_file.clone(),
                orig_start: fr.start,
                orig_end: fr.end,
                target_file: m.target_file.clone(),
                rigid_delta,
            });
        }
    }
    moved_blocks.sort_by_key(|b| (b.orig_end - b.orig_start, b.orig_start, b.decl));
    moved_blocks
}

struct Pass2Ctx<'a> {
    old_ast: &'a Ast,
    old_sm: &'a SourceManager,
    old_files: &'a BTreeMap<FileId, FileIdentity>,
    new_ast: &'a Ast,
    new_sm: &'a SourceManager,
    new_files: &'a BTreeMap<FileId, FileIdentity>,
    edit_map: &'a BTreeMap<&'a FileIdentity, &'a [TextReplacement]>,
    moved_blocks: &'a [MovedBlock],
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

fn shifted_loc_in_p_prime(
    ctx: &Pass2Ctx<'_>,
    loc: kiln_source::Loc,
) -> Option<(FileIdentity, u32)> {
    if !loc.is_valid() || loc.is_macro() {
        return None;
    }
    let (fid, off) = ctx.old_sm.offset_of(loc)?;
    let orig_file = ctx.old_files.get(&fid)?;
    if let Some(blk) = ctx
        .moved_blocks
        .iter()
        .find(|b| &b.orig_file == orig_file && b.orig_start <= off && off <= b.orig_end)
    {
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

fn loc_in_new_sm(ctx: &Pass2Ctx<'_>, loc: kiln_source::Loc) -> Option<(FileIdentity, u32)> {
    if !loc.is_valid() || loc.is_macro() {
        return None;
    }
    let (fid, off) = ctx.new_sm.offset_of(loc)?;
    Some((ctx.new_files.get(&fid)?.clone(), off))
}

fn run_pass2_implicits(
    ctx: &Pass2Ctx<'_>,
    idx: &Pass2Index,
    mut remaining: Vec<DeclId>,
    forward: &mut BTreeMap<DeclId, DeclId>,
    inverse: &mut BTreeMap<DeclId, DeclId>,
    unmapped: &mut BTreeMap<DeclId, UnmappedReason>,
    conflicted: &mut BTreeSet<DeclId>,
) {
    let mut ambiguous_deferred: BTreeSet<DeclId> = BTreeSet::new();
    for _ in 0..5 {
        let mut pass_proposals: BTreeMap<DeclId, Vec<DeclId>> = BTreeMap::new();
        let mut next_remaining = Vec::new();
        for &d in &remaining {
            if forward.contains_key(&d) || unmapped.contains_key(&d) {
                continue;
            }
            match match_owner_mapped_implicit(ctx, idx, d, forward, inverse) {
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
        commit_proposals(pass_proposals, forward, inverse, unmapped, conflicted);
        remaining = next_remaining;
        if !progressed {
            break;
        }
    }
    for d in ambiguous_deferred {
        if !forward.contains_key(&d) {
            unmapped.entry(d).or_insert(UnmappedReason::Ambiguous);
        }
    }
    for d in remaining {
        if !forward.contains_key(&d) && !unmapped.contains_key(&d) {
            let reason = if is_synthesized_decl(ctx.old_ast, d) {
                UnmappedReason::Synthesized
            } else {
                UnmappedReason::NoExtent
            };
            unmapped.insert(d, reason);
        }
    }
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

type OwnerPath = Vec<(DeclKind, PortableName)>;

fn owner_path(ast: &Ast, d: DeclId) -> OwnerPath {
    let mut path = Vec::new();
    let mut cur = ast.decls.get(d).ctx();
    for _ in 0..256 {
        let Some(c) = cur else { break };
        let k = ast.decls.get(c).kind();
        if k == DeclKind::TranslationUnit {
            break;
        }
        path.push((k, portable_name(ast, c)));
        cur = ast.decls.get(c).ctx();
    }
    path.reverse();
    path
}

fn build_file_id_map(sm: &SourceManager) -> BTreeMap<FileId, FileIdentity> {
    let mut map = BTreeMap::new();
    for fid in sm.file_ids() {
        if let Some(ident) = file_identity_in_sm(sm, fid) {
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

fn is_synthesized_decl(ast: &Ast, d: DeclId) -> bool {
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PrimaryKey {
    file: FileIdentity,
    start: u32,
    end: u32,
    kind: u8,
    name: PortableName,
}

#[derive(Clone, Debug)]
struct NewEntry {
    decl: DeclId,
    own: Option<ByteRange>,
    name_range: Option<ByteRange>,
    owner: OwnerPath,
    inclusion_ord: Option<u32>,
}

struct NewIndex {
    by_key: BTreeMap<PrimaryKey, Vec<NewEntry>>,
}

#[derive(Clone, Copy)]
enum MatchOutcome {
    Unique(DeclId),
    None,
    Ambiguous,
}

impl NewIndex {
    fn resolve(
        &self,
        key: &PrimaryKey,
        want: SubRanges,
        want_owner: Option<&OwnerPath>,
        want_inclusion: Option<u32>,
    ) -> MatchOutcome {
        self.resolve_with_filter(key, want, want_owner, want_inclusion, |_| true)
    }

    fn resolve_with_filter(
        &self,
        key: &PrimaryKey,
        want: SubRanges,
        want_owner: Option<&OwnerPath>,
        want_inclusion: Option<u32>,
        mut allow: impl FnMut(DeclId) -> bool,
    ) -> MatchOutcome {
        let Some(entries) = self.by_key.get(key) else {
            return MatchOutcome::None;
        };
        let mut cands: Vec<&NewEntry> = entries
            .iter()
            .filter(|e| want_owner.is_none_or(|o| &e.owner == o) && allow(e.decl))
            .collect();
        if cands.len() > 1
            && let Some(inc) = want_inclusion
        {
            let narrowed: Vec<&NewEntry> =
                cands.iter().copied().filter(|e| e.inclusion_ord == Some(inc)).collect();
            if !narrowed.is_empty() {
                cands = narrowed;
            }
        }
        if cands.len() > 1
            && let Some(own) = want.own
        {
            let narrowed: Vec<&NewEntry> =
                cands.iter().copied().filter(|e| e.own == Some(own)).collect();
            if !narrowed.is_empty() {
                cands = narrowed;
            }
        }
        if cands.len() > 1
            && let Some(nr) = want.name
        {
            let narrowed: Vec<&NewEntry> =
                cands.iter().copied().filter(|e| e.name_range == Some(nr)).collect();
            if !narrowed.is_empty() {
                cands = narrowed;
            }
        }
        match cands.as_slice() {
            [] => MatchOutcome::None,
            [one] => MatchOutcome::Unique(one.decl),
            _ => MatchOutcome::Ambiguous,
        }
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

fn build_new_index(
    new_ast: &Ast,
    new_sm: &SourceManager,
    new_files: &BTreeMap<FileId, FileIdentity>,
    new_inc_ranks: &BTreeMap<(FileIdentity, u32), u32>,
) -> NewIndex {
    let mut by_key: BTreeMap<PrimaryKey, Vec<NewEntry>> = BTreeMap::new();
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
        let key = PrimaryKey {
            file: file.clone(),
            start: fr.start,
            end: fr.end,
            kind: new_ast.decls.get(d).kind() as u8,
            name: portable_name(new_ast, d),
        };
        let entry = NewEntry {
            decl: d,
            own: own_file_range(ext, new_sm),
            name_range: name_file_range(ext, new_sm),
            owner: owner_path(new_ast, d),
            inclusion_ord: inclusion_ord_of(new_sm, ext, fr.start, file, new_inc_ranks),
        };
        by_key.entry(key).or_default().push(entry);
    }
    NewIndex { by_key }
}

struct MovedBlock {
    decl: DeclId,
    orig_file: FileIdentity,
    orig_start: u32,
    orig_end: u32,
    target_file: FileIdentity,
    rigid_delta: Option<i64>,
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

fn commit_proposals(
    proposals: BTreeMap<DeclId, Vec<DeclId>>,
    forward: &mut BTreeMap<DeclId, DeclId>,
    inverse: &mut BTreeMap<DeclId, DeclId>,
    unmapped: &mut BTreeMap<DeclId, UnmappedReason>,
    conflicted: &mut BTreeSet<DeclId>,
) {
    for (d_prime, proposers) in proposals {
        if proposers.is_empty() {
            continue;
        }
        let already_mapped = inverse.remove(&d_prime);
        let already_conflicted = conflicted.contains(&d_prime);
        if already_mapped.is_some() || already_conflicted || proposers.len() > 1 {
            conflicted.insert(d_prime);
            if let Some(existing_p) = already_mapped {
                forward.remove(&existing_p);
                unmapped.insert(existing_p, UnmappedReason::Ambiguous);
            }
            for p_decl in proposers {
                unmapped.insert(p_decl, UnmappedReason::Ambiguous);
            }
        } else if let [p_decl] = proposers.as_slice() {
            forward.insert(*p_decl, d_prime);
            inverse.insert(d_prime, *p_decl);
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

#[allow(clippy::too_many_lines)]
fn match_owner_mapped_implicit(
    ctx: &Pass2Ctx<'_>,
    idx: &Pass2Index,
    d: DeclId,
    forward: &BTreeMap<DeclId, DeclId>,
    inverse: &BTreeMap<DeclId, DeclId>,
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
        && let Some(&owner_prime) = forward.get(&owner)
        && let Some(role) = classify_implicit_class_member(old_ast, owner, d)
    {
        let cands: Vec<DeclId> = new_ast
            .members(owner_prime)
            .filter(|&m| {
                !inverse.contains_key(&m)
                    && new_ast.decl_extents.get(m).is_none()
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
        && let Some(&using_prime) = forward.get(&using_decl)
        && let Some(target) = old_ast.using_target(d)
    {
        let mapped_target =
            forward.get(&target).or_else(|| forward.get(&old_ast.first(target))).copied();
        if let Some(target_prime) = mapped_target {
            let target_first = new_ast.first(target_prime);
            let cands: Vec<DeclId> = new_ast
                .using_shadows(using_prime)
                .filter(|&s| {
                    !inverse.contains_key(&s)
                        && new_ast.decls.get(s).kind() == kind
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

    // 3. Implicit ParmVar of a mapped function (e.g. implicit copy/move ctor,
    //    lambda call_op, deduction guide, or builtin param).
    if kind == DeclKind::ParmVar
        && let Some(owner_fn) = n.ctx()
        && let Some(&owner_fn_prime) = forward.get(&owner_fn)
        && let (Some(fn_old), Some(fn_new)) =
            (old_ast.decls.function(owner_fn), new_ast.decls.function(owner_fn_prime))
    {
        let params_old = old_ast.lists.get(fn_old.params);
        let params_new = new_ast.lists.get(fn_new.params);
        if params_old.len() == params_new.len()
            && let Some(pos) = params_old.iter().position(|&raw| DeclId::new(raw) == d)
        {
            let cand = DeclId::new(params_new[pos]);
            if !inverse.contains_key(&cand)
                && new_ast.decl_extents.get(cand).is_none()
                && new_ast.decls.get(cand).kind() == DeclKind::ParmVar
                && portable_name(old_ast, d) == portable_name(new_ast, cand)
            {
                return ImplicitMatch::Unique(cand);
            }
        }
    }

    // 4. Implicit deduction guides (CXXDeductionGuide & wrapping
    //    FunctionTemplate) through their mapped ClassTemplate owner.
    if kind == DeclKind::CXXDeductionGuide
        && let Some(ft) = old_ast.described_template(d)
        && let Some(&ft_prime) = forward.get(&ft)
        && let Some(pat_prime) = new_ast.template_info(ft_prime).and_then(|t| t.pattern)
        && !inverse.contains_key(&pat_prime)
        && new_ast.decls.get(pat_prime).kind() == DeclKind::CXXDeductionGuide
    {
        return ImplicitMatch::Unique(pat_prime);
    }
    if let Some((tmpl, sig_key)) = implicit_guide_target(old_ast, d)
        && let Some(&tmpl_prime_raw) = forward.get(&tmpl)
    {
        let tmpl_prime = new_ast.first(tmpl_prime_raw);
        if let (Some(old_bucket), Some(new_bucket)) =
            (idx.old_guides.get(&(tmpl, sig_key)), idx.new_guides.get(&(tmpl_prime, sig_key)))
            && old_bucket.len() == new_bucket.len()
            && let Some(pos) = old_bucket.iter().position(|&x| x == d)
        {
            let cand = new_bucket[pos];
            if !inverse.contains_key(&cand) {
                return ImplicitMatch::Unique(cand);
            }
        }
    }

    // 5. Implicit template parameters of a mapped template (e.g. implicit
    //    deduction guide FunctionTemplate or generic lambda call_op template).
    if matches!(
        kind,
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    ) && let Some(owner_ctx) = n.ctx()
    {
        let owner_tmpl = old_ast.described_template(owner_ctx).unwrap_or(owner_ctx);
        if let Some(&tmpl_prime) = forward.get(&owner_tmpl)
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
                if !inverse.contains_key(&cand)
                    && new_ast.decl_extents.get(cand).is_none()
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
        && let Some(&owner_prime) = forward.get(&owner)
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
                let cand = new_list[pos];
                if !inverse.contains_key(&cand) {
                    return ImplicitMatch::Unique(cand);
                }
            }
            if let Some(want_loc) =
                shifted_loc_in_p_prime(ctx, old_ast.exprs.lambdas.get(lam_id).lbracket)
            {
                let cands: Vec<DeclId> = new_list
                    .iter()
                    .copied()
                    .filter(|&c| {
                        !inverse.contains_key(&c)
                            && new_ast.closure_lambda(c).is_some_and(|nl| {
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

    // 7. Lambda closure members: operator() (and its wrapping FunctionTemplate),
    //    conversion operators, static invokers, and implicit capture fields.
    if let Some(owner) = n.ctx()
        && let Some(lam_old) = old_ast.closure_lambda(owner)
        && let Some(&owner_prime) = forward.get(&owner)
        && let Some(lam_new) = new_ast.closure_lambda(owner_prime)
    {
        let ld_old = old_ast.exprs.lambdas.get(lam_old);
        let ld_new = new_ast.exprs.lambdas.get(lam_new);
        if ld_old.call_op == Some(d)
            && let Some(new_op) = ld_new.call_op
            && !inverse.contains_key(&new_op)
        {
            return ImplicitMatch::Unique(new_op);
        }
        if kind == DeclKind::FunctionTemplate
            && let Some(old_op) = ld_old.call_op
            && old_ast.described_template(old_op) == Some(d)
            && let Some(new_op) = ld_new.call_op
            && let Some(new_ft) = new_ast.described_template(new_op)
            && !inverse.contains_key(&new_ft)
        {
            return ImplicitMatch::Unique(new_ft);
        }
        if kind == DeclKind::Field
            && n.has(DeclFlags::IMPLICIT)
            && ld_old.captures.len() == ld_new.captures.len()
            && let Some(pos) = ld_old.captures.iter().position(|c| c.field == Some(d))
            && let Some(cand) = ld_new.captures[pos].field
            && !inverse.contains_key(&cand)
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
                    !inverse.contains_key(&m)
                        && new_ast.decls.get(m).kind() == kind
                        && portable_name(new_ast, m) == pname
                })
                .collect();
            return match cands.as_slice() {
                [] => ImplicitMatch::None,
                [one] => ImplicitMatch::Unique(*one),
                _ => ImplicitMatch::Ambiguous,
            };
        }
    }

    // 8. Unique TU-scope implicit builtins (__builtin_*, BuiltinTemplate, and
    //    predefined compiler declarations with invalid source location).
    if let Some(bk) = is_tu_builtin_decl(old_ast, d)
        && let (Some(old_b), Some(new_b)) = (idx.old_builtins.get(&bk), idx.new_builtins.get(&bk))
        && old_b.len() == 1
        && new_b.len() == 1
    {
        let cand = new_b[0];
        if !inverse.contains_key(&cand) {
            return ImplicitMatch::Unique(cand);
        }
    }

    ImplicitMatch::None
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
    fn commit_proposals_evicts_cross_pass_collisions() {
        let mut forward = BTreeMap::new();
        let mut inverse = BTreeMap::new();
        let mut unmapped = BTreeMap::new();
        let mut conflicted = BTreeSet::new();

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
        commit_proposals(pass1, &mut forward, &mut inverse, &mut unmapped, &mut conflicted);
        assert_eq!(forward.get(&p1), Some(&target));
        assert_eq!(inverse.get(&target), Some(&p1));

        // Pass 2 proposes p2 -> target: BOTH p1 (from pass 1) and p2 must be
        // unmapped as Ambiguous, leaving target unmapped in inverse!
        let mut pass2 = BTreeMap::new();
        pass2.insert(target, vec![p2]);
        commit_proposals(pass2, &mut forward, &mut inverse, &mut unmapped, &mut conflicted);
        assert!(!forward.contains_key(&p1));
        assert!(!forward.contains_key(&p2));
        assert!(!inverse.contains_key(&target));
        assert_eq!(unmapped.get(&p1), Some(&UnmappedReason::Ambiguous));
        assert_eq!(unmapped.get(&p2), Some(&UnmappedReason::Ambiguous));
        assert_eq!(forward.get(&p_ok), Some(&target_ok));

        // A later Pass 3 proposing p3 -> target also sees target as conflicted
        // and cannot silently steal it!
        let mut pass3 = BTreeMap::new();
        pass3.insert(target, vec![p3]);
        commit_proposals(pass3, &mut forward, &mut inverse, &mut unmapped, &mut conflicted);
        assert!(!forward.contains_key(&p3));
        assert!(!inverse.contains_key(&target));
        assert_eq!(unmapped.get(&p3), Some(&UnmappedReason::Ambiguous));
    }
}
