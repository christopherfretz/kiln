//! Ambient semantic state funnel, portable digest, and declaration-entry log
//! (spec/sema.md, spec/ast.md §4.3.3, WP-3994).
//!
//! Every `Sema` state field that survives from one declaration to the next and
//! is not owned by a declaration, type, or expression lives privately inside
//! [`Ambient`]. Reads go through [`Sema::ambient`] (or
//! [`Sema::ambient_of_pattern`] during pattern-based instantiation), and every
//! mutation goes through [`Sema::ambient_mut`], which increments the monotonic
//! epoch counter. The module boundary enforces that no other code can mutate an
//! ambient field without advancing the epoch.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;

use kiln_ast::fp::FpOverride;
use kiln_ast::{Ast, DeclId};
use kiln_snap::{Desc, Reader, Schema, Snap, SnapError, Writer};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::modules::{ModuleAmbient, ModuleAmbientSnapshot};
use crate::pragma_attr::PragmaAttrGroup;
use crate::pragma_names::{ExtnamePending, WeakPending};
use crate::pragma_pack::PackStack;
use crate::section::ClangSections;

/// Closed identifier for an ambient-state field (generated from the `Ambient`
/// census plus the per-region system-header flag treated as ambient per
/// spec/ast.md §4.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AmbientField {
    /// `#pragma pack` / `#pragma options align` stack (`pack`).
    Pack,
    /// `#pragma ms_struct on|off` (`ms_struct_pragma`).
    MsStruct,
    /// `#pragma STDC ...` / `#pragma clang fp` / `#pragma float_control` (`fp_pragma`).
    FpPragma,
    /// `#pragma GCC visibility push|pop` stack (`vis_stack`).
    Visibility,
    /// `#pragma clang attribute push|pop` groups (`pragma_attrs`).
    ClangAttribute,
    /// `#pragma clang section` active section names (`clang_sections`).
    ClangSection,
    /// Pending `#pragma weak` targets (`weak_pending`).
    WeakPending,
    /// Pending `#pragma redefine_extname` targets (`extname_pending`).
    RedefineExtnamePending,
    /// Reverted builtin trait keywords (`reverted_traits`).
    RevertedTraits,
    /// glibc `<bits/floatn.h>` `_Float128` / `__float128` alias flag (`glibc_float128_alias`).
    GlibcFloat128Alias,
    /// C++20 module region phase and visible imports (`module_ambient`).
    ModuleState,
    /// Per-region system-header status (`SourceManager::is_in_system_header`).
    SystemHeader,
}

impl AmbientField {
    /// Stable lowercase identifier for structured diagnostics and reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pack => "pack",
            Self::MsStruct => "ms_struct",
            Self::FpPragma => "fp_pragma",
            Self::Visibility => "visibility",
            Self::ClangAttribute => "clang_attribute",
            Self::ClangSection => "clang_section",
            Self::WeakPending => "weak_pending",
            Self::RedefineExtnamePending => "redefine_extname_pending",
            Self::RevertedTraits => "reverted_traits",
            Self::GlibcFloat128Alias => "glibc_float128_alias",
            Self::ModuleState => "module_state",
            Self::SystemHeader => "system_header",
        }
    }
}

impl fmt::Display for AmbientField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The snapshotted fields of [`Ambient`], kept behind [`Ambient`]'s private
/// field so every mutation flows through [`Sema::ambient_mut`].
#[derive(Debug, kiln_snap::Snap)]
pub(crate) struct AmbientState {
    /// `#pragma pack` / `#pragma options align` stack (clang `AlignPackStack`).
    pub(crate) pack: PackStack,
    /// `#pragma ms_struct on` is in effect (clang `MSStructPragmaOn`).
    pub(crate) ms_struct_pragma: bool,
    /// Active FP pragma override and `float_control(push)` stack.
    pub(crate) fp_pragma: (FpOverride, Vec<FpOverride>),
    /// `#pragma GCC visibility` stack (or `None` when suspended by a namespace
    /// with a visibility attribute).
    pub(crate) vis_stack: Vec<Option<(u32, Loc)>>,
    /// `#pragma clang attribute push` groups, innermost last.
    pub(crate) pragma_attrs: Vec<PragmaAttrGroup>,
    /// Active `#pragma clang section` names.
    pub(crate) clang_sections: ClangSections,
    /// `#pragma weak` directives awaiting an `extern "C"` declaration.
    pub(crate) weak_pending: Vec<WeakPending>,
    /// `#pragma redefine_extname` directives awaiting an `extern "C"` declaration.
    pub(crate) extname_pending: Vec<ExtnamePending>,
    /// Revertible trait keywords turned into identifiers, in revert order.
    pub(crate) reverted_traits: Vec<Symbol>,
    /// glibc `<bits/floatn.h>` `typedef __float128 _Float128;` seen in a system header.
    pub(crate) glibc_float128_alias: bool,
    /// Active C++20 module unit phase and visible imported units.
    pub(crate) module_ambient: ModuleAmbient,
}

impl Default for AmbientState {
    fn default() -> Self {
        Self {
            pack: PackStack::default(),
            ms_struct_pragma: false,
            fp_pragma: (FpOverride::NONE, Vec::new()),
            vis_stack: Vec::new(),
            pragma_attrs: Vec::new(),
            clang_sections: ClangSections::default(),
            weak_pending: Vec::new(),
            extname_pending: Vec::new(),
            reverted_traits: Vec::new(),
            glibc_float128_alias: false,
            module_ambient: ModuleAmbient::default(),
        }
    }
}

/// Closed coordinate channel read semantically by [`Sema`] (spec/ast.md
/// §4.3.3, Rule C-sema).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PosChannel {
    /// Presumed line number (`__builtin_LINE()`, etc.).
    Line = 0,
    /// Presumed column number (`__builtin_COLUMN()`, etc.).
    Column = 1,
    /// Presumed remapped file path (`__builtin_FILE()`, etc.).
    File = 2,
    /// Presumed remapped file basename (`__builtin_FILE_NAME()`).
    FileName = 3,
    /// Combined `(file, line, column)` read (`std::source_location::current()`,
    /// contract-violation site, `std::meta::source_location_of`).
    SourceLoc = 4,
}

/// One semantic coordinate read logged by [`Sema::pos_read`] (8 bytes total).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PosRead {
    /// Source location whose coordinates were decoded.
    pub loc: Loc,
    /// Which coordinate channel(s) were read at `loc`.
    pub channel: PosChannel,
}

const _: () = assert!(size_of::<PosRead>() == 8);

/// Encapsulated ambient state of a translation unit (`Sema::ambient`).
///
/// All fields are private to this module: reads go through [`Sema::ambient`]
/// (or [`Sema::ambient_of_pattern`]) and writes go exclusively through
/// [`Sema::ambient_mut`], which bumps `epoch`.
#[derive(Debug, Default)]
pub(crate) struct Ambient {
    inner: AmbientState,
    /// Monotonic counter incremented on every [`Sema::ambient_mut`] call.
    /// Transient (not serialized in PCH snapshots; starts at 0 on fresh or
    /// restored `Sema`).
    epoch: u64,
    /// Rule A-pattern debug counter: number of [`Sema::ambient`] reads while
    /// `Sema::inst.stack` is non-empty (counted, not asserted, in Stage 2 r5).
    in_inst_reads: Cell<u64>,
    /// Rule C-sema semantic coordinate read log (8 bytes per entry; only
    /// populated when `Ast::decl_extents` is enabled; transient/not snapshotted).
    pos_reads: Vec<PosRead>,
    /// Exact semantic read tracker for `ReferentUnmapped` propagation (only
    /// populated when `Ast::decl_extents` is enabled; transient/not snapshotted).
    semantic_reads: std::cell::RefCell<SemanticReadTracker>,
}

impl Snap for Ambient {
    const SCHEMA_HASH: u64 =
        kiln_snap::SchemaHash::new("struct", "Ambient").field::<AmbientState>("inner").finish();

    fn schema(s: &mut Schema) {
        if s.register::<Self>(
            Desc::new("struct").hash(Self::SCHEMA_HASH).field::<AmbientState>("inner"),
        ) {
            AmbientState::schema(s);
        }
    }

    fn put(&self, w: &mut Writer) {
        self.inner.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        let inner = AmbientState::get(r)?;
        Ok(Self {
            inner,
            epoch: 0,
            in_inst_reads: Cell::new(0),
            pos_reads: Vec::new(),
            semantic_reads: std::cell::RefCell::default(),
        })
    }
}

/// Portable snapshot of every ambient field in effect at a declaration entry
/// or exit, comparable across `P` and `P'` with zero `Loc`/`DeclId`/`FileId`
/// values (spec/ast.md §4.3.3, Rule A-digest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmbientSnapshot {
    /// Active `#pragma pack` / `#pragma options align` top: `(align_mode, pack_attr, max_align)`.
    pub pack: (u8, bool, u16),
    /// Active `#pragma ms_struct` state.
    pub ms_struct: bool,
    /// Active FP pragma override (`FpOverride`).
    pub fp: FpOverride,
    /// Active `#pragma GCC visibility` top (`Some(0=default, 1=hidden, 2=protected)` or `None`).
    pub pragma_visibility: Option<u32>,
    /// Active `#pragma clang attribute` entries: `(namespace, name, rules, expanded_tokens_digest)`.
    pub clang_attrs: Vec<(Option<String>, String, Vec<u16>, u128)>,
    /// Active `#pragma clang section` names `(bss, data, rodata, text, relro)`.
    pub clang_sections: [Option<Vec<u8>>; 5],
    /// Pending `#pragma weak` entries as `(target_name, optional_alias_name)`.
    pub weak_pending: Vec<(String, Option<String>)>,
    /// Pending `#pragma redefine_extname` entries as `(old_name, new_name)`.
    pub extname_pending: Vec<(String, String)>,
    /// Reverted trait keywords as identifier strings in revert order.
    pub reverted_traits: Vec<String>,
    /// Whether glibc `typedef __float128 _Float128` alias is active.
    pub glibc_float128_alias: bool,
    /// Active C++20 module region and visible imported unit keys.
    pub module_state: ModuleAmbientSnapshot,
}

impl Default for AmbientSnapshot {
    fn default() -> Self {
        Self {
            pack: (0, false, 0),
            ms_struct: false,
            fp: FpOverride::NONE,
            pragma_visibility: None,
            clang_attrs: Vec::new(),
            clang_sections: [None, None, None, None, None],
            weak_pending: Vec::new(),
            extname_pending: Vec::new(),
            reverted_traits: Vec::new(),
            glibc_float128_alias: false,
            module_state: ModuleAmbientSnapshot::default(),
        }
    }
}

impl AmbientSnapshot {
    /// Returns the first [`AmbientField`] where `self` and `other` differ, or
    /// `None` if every ambient field matches. Destructures `Self` exhaustively
    /// so adding a new ambient field fails to compile until handled here.
    #[must_use]
    pub fn first_diff(&self, other: &Self) -> Option<AmbientField> {
        let Self {
            pack,
            ms_struct,
            fp,
            pragma_visibility,
            clang_attrs,
            clang_sections,
            weak_pending,
            extname_pending,
            reverted_traits,
            glibc_float128_alias,
            module_state,
        } = self;
        if pack != &other.pack {
            return Some(AmbientField::Pack);
        }
        if ms_struct != &other.ms_struct {
            return Some(AmbientField::MsStruct);
        }
        if fp != &other.fp {
            return Some(AmbientField::FpPragma);
        }
        if pragma_visibility != &other.pragma_visibility {
            return Some(AmbientField::Visibility);
        }
        if clang_attrs != &other.clang_attrs {
            return Some(AmbientField::ClangAttribute);
        }
        if clang_sections != &other.clang_sections {
            return Some(AmbientField::ClangSection);
        }
        if weak_pending != &other.weak_pending {
            return Some(AmbientField::WeakPending);
        }
        if extname_pending != &other.extname_pending {
            return Some(AmbientField::RedefineExtnamePending);
        }
        if reverted_traits != &other.reverted_traits {
            return Some(AmbientField::RevertedTraits);
        }
        if glibc_float128_alias != &other.glibc_float128_alias {
            return Some(AmbientField::GlibcFloat128Alias);
        }
        if module_state != &other.module_state {
            return Some(AmbientField::ModuleState);
        }
        None
    }
}

impl Ambient {
    /// Builds the portable comparable [`AmbientSnapshot`] by destructuring
    /// [`AmbientState`] exhaustively (zero `..`).
    pub(crate) fn portable(&self, ast: &Ast, attr_digests: &HashMap<Loc, u128>) -> AmbientSnapshot {
        let AmbientState {
            pack,
            ms_struct_pragma,
            fp_pragma,
            vis_stack,
            pragma_attrs,
            clang_sections,
            weak_pending,
            extname_pending,
            reverted_traits,
            glibc_float128_alias,
            module_ambient,
        } = &self.inner;
        let syms = ast.symbols();
        let sections = std::array::from_fn(|i| {
            clang_sections.0[i].map(|(lit, _)| ast.strings.bytes(lit).to_vec())
        });
        let mut attrs = Vec::new();
        for g in pragma_attrs {
            let ns = g.namespace.map(|s| syms.as_str(s).to_owned());
            for e in &g.entries {
                let rules: Vec<u16> = e.rules.iter().map(|&r| r as u16).collect();
                let digest = attr_digests.get(&e.name_loc).copied().unwrap_or(0);
                attrs.push((ns.clone(), e.name.clone(), rules, digest));
            }
        }
        let weak = weak_pending
            .iter()
            .map(|w| (syms.as_str(w.name).to_owned(), w.alias.map(|a| syms.as_str(a).to_owned())))
            .collect();
        let extname = extname_pending
            .iter()
            .map(|e| (syms.as_str(e.old).to_owned(), syms.as_str(e.new).to_owned()))
            .collect();
        let traits = reverted_traits.iter().map(|&s| syms.as_str(s).to_owned()).collect();
        AmbientSnapshot {
            pack: (pack.current.mode as u8, pack.current.pack_attr, pack.current.n),
            ms_struct: *ms_struct_pragma,
            fp: fp_pragma.0,
            pragma_visibility: vis_stack.last().and_then(|top| top.map(|(v, _)| v)),
            clang_attrs: attrs,
            clang_sections: sections,
            weak_pending: weak,
            extname_pending: extname,
            reverted_traits: traits,
            glibc_float128_alias: *glibc_float128_alias,
            module_state: module_ambient.portable(ast),
        }
    }
}

/// Which entry into the processing of a declaration an ambient sample records
/// (spec/ast.md §4.3.3, Rule A-sample).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AmbientPart {
    /// Primary declaration entry (first token of the declaration).
    Primary,
    /// Late-parsed member function body.
    LateBody,
    /// Late-parsed default argument of a member function parameter.
    LateDefaultArg,
    /// Late-parsed default member initializer (NSDMI).
    LateMemberInit,
    /// Late-parsed exception specification (`noexcept(...)` / `throw(...)`).
    LateExceptionSpec,
    /// Late-parsed member contract specifier.
    LateContracts,
    /// Late-parsed member attribute arguments.
    LateAttrArgs,
}

/// One extra ambient-state sample recorded for a declaration (either a
/// late-parsed entry whose ambient state differed from the primary entry, or an
/// exit where the declaration itself mutated ambient state under Rule A-inert).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmbientSample {
    /// Declaration whose processing was entered or exited.
    pub decl: DeclId,
    /// Which part of the declaration this sample belongs to.
    pub part: AmbientPart,
    /// Snapshot index into [`AmbientLog::snapshots`].
    pub snapshot: u32,
    /// When `by_declaration` is `true`, the entry snapshot index that
    /// preceded this mutation (used to identify the exact [`AmbientField`]).
    pub before_snapshot: u32,
    /// `true` when this sample records an exit where the declaration itself
    /// changed ambient state (Rule A-inert).
    pub by_declaration: bool,
}

/// Compact log of ambient-state snapshots sampled at declaration entries and
/// exits (spec/ast.md §4.3.3, Rules A-sample / A-equal / A-inert).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmbientLog {
    /// Deduplicated / sequential table of portable snapshots (`snapshots[0]` is
    /// the initial default state).
    pub snapshots: Vec<AmbientSnapshot>,
    /// Primary-entry snapshot index per `DeclId::index()` (0 = default).
    pub primary_snaps: Vec<u32>,
    /// Extra samples: late-parsed entries whose snapshot differed from primary,
    /// and exit samples with `by_declaration == true`.
    pub extra_samples: Vec<AmbientSample>,
    /// Non-pragma ambient mutations executed by dropped declarations that may
    /// have no `DeclId` (e.g., `typedef __float128 _Float128;` in a system header).
    pub decl_mutations: Vec<(Loc, AmbientField)>,
}

impl Default for AmbientLog {
    fn default() -> Self {
        Self {
            snapshots: vec![AmbientSnapshot::default()],
            primary_snaps: Vec::new(),
            extra_samples: Vec::new(),
            decl_mutations: Vec::new(),
        }
    }
}

impl AmbientLog {
    /// Records the primary-entry snapshot index for `decl`.
    pub fn set_primary(&mut self, decl: DeclId, snap: u32) {
        let idx = decl.index() as usize;
        if self.primary_snaps.len() <= idx {
            self.primary_snaps.resize(idx + 1, 0);
        }
        self.primary_snaps[idx] = snap;
    }

    /// Returns the primary-entry snapshot index for `decl` (0 if unrecorded).
    #[must_use]
    pub fn primary_snap_idx(&self, decl: DeclId) -> u32 {
        self.primary_snaps.get(decl.index() as usize).copied().unwrap_or(0)
    }

    /// Returns the snapshot for index `snap_idx` (falls back to `snapshots[0]`).
    #[must_use]
    pub fn snapshot(&self, snap_idx: u32) -> &AmbientSnapshot {
        self.snapshots
            .get(snap_idx as usize)
            .or_else(|| self.snapshots.first())
            .expect("AmbientLog always has snapshot 0")
    }

    /// Returns the ordered sequence of `(AmbientPart, &AmbientSnapshot)` for
    /// every entry into `decl` (primary + any differing late-parsed parts).
    pub fn entry_sequence(&self, decl: DeclId) -> Vec<(AmbientPart, &AmbientSnapshot)> {
        let mut seq = vec![(AmbientPart::Primary, self.snapshot(self.primary_snap_idx(decl)))];
        for s in &self.extra_samples {
            if s.decl == decl && !s.by_declaration {
                seq.push((s.part, self.snapshot(s.snapshot)));
            }
        }
        seq
    }

    /// If `decl` itself mutated ambient state during any entry (`by_declaration`),
    /// returns the first [`AmbientField`] it changed.
    #[must_use]
    pub fn changed_by_decl(&self, decl: DeclId) -> Option<AmbientField> {
        for s in &self.extra_samples {
            if s.decl == decl && s.by_declaration {
                let before = self.snapshot(s.before_snapshot);
                let after = self.snapshot(s.snapshot);
                if let Some(field) = before.first_diff(after) {
                    return Some(field);
                }
            }
        }
        None
    }
}

impl Sema<'_, '_> {
    /// Read-only access to the translation unit's ambient state.
    ///
    /// Increments the Rule A-pattern debug counter when called during template
    /// instantiation (spec/sema.md, Rule A-pattern).
    #[inline]
    pub(crate) fn ambient(&self) -> &AmbientState {
        if !self.inst.stack.is_empty() {
            self.ambient.in_inst_reads.set(self.ambient.in_inst_reads.get().wrapping_add(1));
        }
        &self.ambient.inner
    }

    /// Pattern-safe read-only access to ambient state (does not increment the
    /// Rule A-pattern instantiation counter).
    #[inline]
    pub(crate) fn ambient_of_pattern(&self) -> &AmbientState {
        &self.ambient.inner
    }

    /// Mutable access to ambient state: unconditionally increments
    /// [`Self::ambient_epoch`]. The single mutation funnel enforced by the
    /// module boundary.
    #[inline]
    pub(crate) fn ambient_mut(&mut self) -> &mut AmbientState {
        self.ambient.epoch = self.ambient.epoch.wrapping_add(1);
        &mut self.ambient.inner
    }

    /// Current monotonic ambient-state epoch (0 at start of TU or restore).
    #[inline]
    #[must_use]
    pub fn ambient_epoch(&self) -> u64 {
        self.ambient.epoch
    }

    /// Rule A-pattern debug counter: number of [`Self::ambient`] reads while
    /// an instantiation frame was active.
    #[inline]
    #[must_use]
    pub fn ambient_in_inst_reads(&self) -> u64 {
        self.ambient.in_inst_reads.get()
    }

    /// Captures the portable [`AmbientSnapshot`] of the current ambient state.
    #[must_use]
    pub fn ambient_snapshot(&self, attr_digests: &HashMap<Loc, u128>) -> AmbientSnapshot {
        self.ambient.portable(&self.ast, attr_digests)
    }

    /// Records glibc's `<bits/floatn.h>` `typedef __float128 _Float128;`
    /// compatibility alias through the ambient mutation funnel.
    pub fn set_glibc_float128_alias(&mut self, on: bool) {
        if self.ambient.inner.glibc_float128_alias != on {
            self.ambient_mut().glibc_float128_alias = on;
        }
    }

    /// Records a trait keyword reverted to an identifier through the ambient
    /// mutation funnel.
    pub fn revert_trait_keyword(&mut self, sym: Symbol) {
        self.ambient_mut().reverted_traits.push(sym);
    }

    /// The trait keywords reverted to identifiers so far, in revert order.
    #[must_use]
    pub fn reverted_traits(&self) -> &[Symbol] {
        &self.ambient.inner.reverted_traits
    }

    /// Logs a semantic coordinate read of `channel` at `loc` when declaration
    /// extents are enabled (spec/ast.md §4.3.3, Rule C-sema).
    #[inline]
    pub(crate) fn note_pos_read(&mut self, loc: Loc, channel: PosChannel) {
        if self.ast.decl_extents.is_on() && loc.is_valid() {
            self.ambient.pos_reads.push(PosRead { loc, channel });
        }
    }

    /// Decodes the presumed `(remapped_file, line, column)` of `loc` through
    /// the single Rule C-sema funnel, logging each channel in `channels` when
    /// declaration extents are enabled.
    #[expect(
        clippy::disallowed_methods,
        reason = "position: logged through Sema::pos_read_presumed"
    )]
    pub(crate) fn pos_read_presumed(
        &mut self,
        loc: Loc,
        channels: &[PosChannel],
    ) -> (String, u32, u32) {
        if self.ast.decl_extents.is_on() && loc.is_valid() {
            for &channel in channels {
                self.ambient.pos_reads.push(PosRead { loc, channel });
            }
        }
        let sm = self.diags.sm();
        match sm.presumed_line_col(loc) {
            Some(p) => (sm.remap_macro_path(&sm.presumed_file_name(&p, loc)), p.line, p.col),
            None => (String::new(), 0, 0),
        }
    }

    /// Takes the semantic coordinate reads logged during this translation unit.
    pub fn take_pos_reads(&mut self) -> Vec<PosRead> {
        std::mem::take(&mut self.ambient.pos_reads)
    }
}

/// Active reader scope on [`SemanticReadTracker`].
#[derive(Clone, Copy, Debug)]
enum ReaderFrame {
    /// Parser declaration scope opened at `begin` before `DeclId`s are bound.
    DeclScope { begin: Loc, mark: usize },
    /// Explicit declaration reader scope (late-parsed member part, template
    /// instantiation, or Oven `constexpr` function compilation).
    Explicit { decl: DeclId, mark: usize },
}

/// Non-snapshotted exact-path scratch recording exact semantic reads
/// (`ConstantValue`, `Layout`, `AccessOrSatisfaction`, `OverloadOutcome`)
/// performed while checking or evaluating declarations in `P`
/// (spec/ast.md §4.3.3, WP-3994 r6 MED-1).
#[derive(Debug, Default)]
pub(crate) struct SemanticReadTracker {
    edges: Vec<kiln_ast::exact_map::SemanticRead>,
    pending: Vec<(DeclId, kiln_ast::exact_map::ReferentReadKind)>,
    frames: Vec<ReaderFrame>,
    /// Active concept/constraint satisfaction capture buffers so `sat_cache`
    /// hits replay the exact reads performed during the original check.
    sat_captures: Vec<Vec<(DeclId, kiln_ast::exact_map::ReferentReadKind)>>,
    sat_reads: HashMap<
        (DeclId, kiln_ast::ids::ArgListId),
        Vec<(DeclId, kiln_ast::exact_map::ReferentReadKind)>,
    >,
    /// Nesting depth of active overload-resolution candidate checks; when
    /// `> 0`, access/satisfaction checks deciding candidate viability are
    /// recorded as `ReferentReadKind::OverloadOutcome`.
    ovl_depth: u32,
}

impl SemanticReadTracker {
    #[inline]
    fn record(&mut self, referent: DeclId, mut kind: kiln_ast::exact_map::ReferentReadKind) {
        if self.ovl_depth > 0 && kind == kiln_ast::exact_map::ReferentReadKind::AccessOrSatisfaction
        {
            kind = kiln_ast::exact_map::ReferentReadKind::OverloadOutcome;
        }
        if !self.frames.is_empty() {
            self.pending.push((referent, kind));
        }
        for buf in &mut self.sat_captures {
            buf.push((referent, kind));
        }
    }
}

impl Sema<'_, '_> {
    /// Records one exact semantic read of `referent` with `kind` into the
    /// active declaration scope when §19 declaration extents are enabled.
    #[inline]
    pub(crate) fn note_semantic_read(
        &self,
        referent: DeclId,
        kind: kiln_ast::exact_map::ReferentReadKind,
    ) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let target = self.ast.definition(referent).unwrap_or(referent);
        self.ambient.semantic_reads.borrow_mut().record(target, kind);
    }

    /// Records a [`ReferentReadKind::Layout`] read on any record (and its
    /// transitive base classes) whose layout `ty` depends on. Peels references
    /// and arrays ONLY — never pointers (`S*` does not depend on `S`'s layout).
    pub(crate) fn record_layout_type(&self, ty: kiln_ast::QualType) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut cur = ty;
        for _ in 0..64 {
            cur = self.ast.types.canonical(cur);
            if self.ast.types.is_reference(cur) {
                if let Some(inner) = self.ast.types.pointee(cur) {
                    cur = inner;
                    continue;
                }
                break;
            }
            if self.ast.types.is_array(cur) {
                if let Some(elem) = self.ast.types.element(cur) {
                    cur = elem;
                    continue;
                }
                break;
            }
            break;
        }
        let Some(root) = self.ast.types.as_record(cur) else {
            return;
        };
        let mut stack = vec![self.ast.definition(root).unwrap_or(root)];
        let mut visited: Vec<DeclId> = Vec::new();
        while let Some(rec) = stack.pop() {
            if visited.contains(&rec) {
                continue;
            }
            visited.push(rec);
            self.note_semantic_read(rec, kiln_ast::exact_map::ReferentReadKind::Layout);
            if self.ast.decls.record(rec).is_some() {
                for b in self.ast.decls.bases(rec, &self.ast.lists) {
                    if let Some(br) = self.ast.types.as_record(b.ty) {
                        stack.push(self.ast.definition(br).unwrap_or(br));
                    }
                }
            }
        }
    }

    /// Current depth of active declaration read scopes (used to roll back
    /// abandoned/empty declarations cleanly).
    #[inline]
    pub fn decl_read_scope_mark(&self) -> usize {
        if !self.ast.decl_extents.is_on() {
            return 0;
        }
        self.ambient.semantic_reads.borrow().frames.len()
    }

    /// Opens a parser declaration read scope at `begin`.
    #[inline]
    pub fn push_decl_read_scope(&self, begin: Loc) {
        if !self.ast.decl_extents.is_on() || !begin.is_valid() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        let mark = tr.pending.len();
        tr.frames.push(ReaderFrame::DeclScope { begin, mark });
    }

    /// Closes the parser declaration read scope for `begin`, attaching all
    /// pending reads recorded inside it to each declaration in `decls` (and its
    /// described template, if any).
    pub fn finish_decl_read_scope(&self, decls: &[DeclId], begin: Loc) {
        if !self.ast.decl_extents.is_on() || decls.is_empty() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        let Some(pos) = tr
            .frames
            .iter()
            .rposition(|f| matches!(*f, ReaderFrame::DeclScope { begin: b, .. } if b == begin))
        else {
            return;
        };
        let ReaderFrame::DeclScope { mark, .. } = tr.frames[pos] else {
            return;
        };
        tr.frames.truncate(pos);
        if tr.pending.len() <= mark {
            return;
        }
        let slice_len = tr.pending.len() - mark;
        for &d in decls {
            let tmpl = self.ast.described_template(d);
            for i in 0..slice_len {
                let (referent, kind) = tr.pending[mark + i];
                if referent != d {
                    tr.edges.push(kiln_ast::exact_map::SemanticRead { reader: d, referent, kind });
                }
                if let Some(t) = tmpl
                    && referent != t
                {
                    tr.edges.push(kiln_ast::exact_map::SemanticRead { reader: t, referent, kind });
                }
            }
        }
        tr.pending.truncate(mark);
    }

    /// Rolls back abandoned declaration read scopes back to `frame_mark`.
    pub fn truncate_decl_read_scopes(&self, frame_mark: usize) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        if tr.frames.len() <= frame_mark {
            return;
        }
        let pending_mark = match tr.frames[frame_mark] {
            ReaderFrame::DeclScope { mark, .. } | ReaderFrame::Explicit { mark, .. } => mark,
        };
        tr.frames.truncate(frame_mark);
        tr.pending.truncate(pending_mark);
    }

    /// Opens an explicit reader scope for `decl` (late-parsed member part,
    /// template instantiation, or Oven `constexpr` function compilation).
    #[inline]
    pub fn push_explicit_reader(&self, decl: DeclId) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let def = self.ast.definition(decl).unwrap_or(decl);
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        let mark = tr.pending.len();
        tr.frames.push(ReaderFrame::Explicit { decl: def, mark });
    }

    /// Closes the innermost explicit reader scope, attributing all reads
    /// recorded since its matching [`Self::push_explicit_reader`] to that
    /// declaration.
    pub fn pop_explicit_reader(&self) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        let Some(ReaderFrame::Explicit { decl, mark }) = tr.frames.pop() else {
            return;
        };
        let slice_len = tr.pending.len().saturating_sub(mark);
        for i in 0..slice_len {
            let (referent, kind) = tr.pending[mark + i];
            if referent != decl {
                tr.edges.push(kiln_ast::exact_map::SemanticRead { reader: decl, referent, kind });
            }
        }
        tr.pending.truncate(mark);
    }

    /// Enters an overload-resolution candidate-checking scope.
    #[inline]
    pub(crate) fn push_ovl_read_scope(&self) {
        if self.ast.decl_extents.is_on() {
            self.ambient.semantic_reads.borrow_mut().ovl_depth += 1;
        }
    }

    /// Exits an overload-resolution candidate-checking scope.
    #[inline]
    pub(crate) fn pop_ovl_read_scope(&self) {
        if self.ast.decl_extents.is_on() {
            let mut tr = self.ambient.semantic_reads.borrow_mut();
            tr.ovl_depth = tr.ovl_depth.saturating_sub(1);
        }
    }

    /// Begins capturing semantic reads performed during a concept/constraint
    /// satisfaction check so `sat_cache` hits can replay them.
    #[inline]
    pub(crate) fn push_sat_read_capture(&self) {
        if self.ast.decl_extents.is_on() {
            self.ambient.semantic_reads.borrow_mut().sat_captures.push(Vec::new());
        }
    }

    /// Finishes capturing semantic reads for `key` and stores them when
    /// `cache_key` is `Some`.
    pub(crate) fn pop_sat_read_capture(
        &self,
        cache_key: Option<(DeclId, kiln_ast::ids::ArgListId)>,
    ) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        let Some(mut captured) = tr.sat_captures.pop() else {
            return;
        };
        if let Some(key) = cache_key
            && !captured.is_empty()
        {
            captured.sort_unstable();
            captured.dedup();
            tr.sat_reads.insert(key, captured);
        }
    }

    /// Replays cached semantic reads for a `sat_cache` hit on `key` into the
    /// current reader scope.
    pub(crate) fn replay_sat_reads(&self, key: (DeclId, kiln_ast::ids::ArgListId)) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.semantic_reads.borrow_mut();
        if let Some(reads) = tr.sat_reads.get(&key).cloned() {
            for (referent, kind) in reads {
                tr.record(referent, kind);
            }
        }
    }

    /// Takes the deduplicated, canonically sorted exact semantic reads logged
    /// during this translation unit.
    pub fn take_semantic_reads(&mut self) -> Vec<kiln_ast::exact_map::SemanticRead> {
        let tr = self.ambient.semantic_reads.get_mut();
        let mut edges = std::mem::take(&mut tr.edges);
        tr.pending.clear();
        tr.frames.clear();
        tr.sat_captures.clear();
        tr.sat_reads.clear();
        edges.sort_unstable();
        edges.dedup();
        edges
    }
}
