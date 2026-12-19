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
    /// `#pragma clang optimize off|on` range state (`optimize_off`).
    OptimizeOff,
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
            Self::OptimizeOff => "optimize_off",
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
    /// Active `#pragma clang optimize off` location (`None` when optimization is on).
    pub(crate) optimize_off: Option<Loc>,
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
            optimize_off: None,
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
    /// Exact-path semantic answer tracker (`R-value`, `R-layout`, `R-sat`; only
    /// populated when `Ast::decl_extents` is enabled; transient/not snapshotted).
    answers: std::cell::RefCell<AnswerTracker>,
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
            answers: std::cell::RefCell::default(),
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
    /// Whether `#pragma clang optimize off` is active.
    pub optimize_off: bool,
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
            optimize_off: false,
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
            optimize_off,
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
        if optimize_off != &other.optimize_off {
            return Some(AmbientField::OptimizeOff);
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
    /// The number of semantic coordinate reads logged (WP-5454).
    pub(crate) fn pos_reads_len(&self) -> usize {
        self.pos_reads.len()
    }

    /// A copy of the semantic answer log (WP-5454).
    pub(crate) fn answer_log(&self) -> kiln_ast::exact_map::AnswerLog {
        self.answers.borrow().log.clone()
    }

    /// Puts the exact-path logs back as they stood at a fatal error: the
    /// first `pos_reads` coordinate reads and `answers` (WP-5454).
    pub(crate) fn cut_exact_logs(
        &mut self,
        pos_reads: usize,
        answers: kiln_ast::exact_map::AnswerLog,
    ) {
        self.pos_reads.truncate(pos_reads);
        self.answers.get_mut().log = answers;
    }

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
            optimize_off,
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
            optimize_off: optimize_off.is_some(),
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
        match sm.builtin_presumed_line_col(loc) {
            Some(p) => {
                (sm.remap_macro_path(&sm.builtin_presumed_file_name(&p, loc)), p.line, p.col)
            }
            None => (String::new(), 0, 0),
        }
    }

    /// Takes the semantic coordinate reads logged during this translation unit.
    pub fn take_pos_reads(&mut self) -> Vec<PosRead> {
        std::mem::take(&mut self.ambient.pos_reads)
    }
}

/// Active reader frame on [`AnswerTracker`].
#[derive(Clone, Debug)]
enum ReaderFrame {
    /// Parser declaration scope opened at `begin` before `DeclId`s are bound.
    DeclScope { begin: Loc, buf: kiln_ast::exact_map::DeclAnswers },
    /// Explicit declaration reader scope (late-parsed member part, template
    /// instantiation, or static-init fact).
    Explicit { decl: DeclId, buf: kiln_ast::exact_map::DeclAnswers },
    /// Internal sub-engine isolation frame (`with_oven`, `sat_cache` miss,
    /// trait evaluation) so memoized/cached inner work never leaks hit-vs-miss
    /// differences into the outer caller's digests.
    SubEngine,
    /// Explicit TU-level end-of-TU diagnostic frame
    /// (`act_on_end_of_translation_unit`, `end_of_tu_instantiations` outer
    /// driver) for non-declaration checks.
    TuDiagnostic,
}

/// Non-snapshotted exact-path scratch recording per-declaration semantic
/// answers (`val_digest` + `val_ids`, `layout_digest`, `sat_digest`) and
/// non-authoritative attribution hints (spec/ast.md §4.3.3, WP-3994 r7).
#[derive(Debug, Default)]
pub(crate) struct AnswerTracker {
    log: kiln_ast::exact_map::AnswerLog,
    frames: Vec<ReaderFrame>,
}

impl AnswerTracker {
    fn merge_into(&mut self, decl: DeclId, buf: &kiln_ast::exact_map::DeclAnswers) {
        if buf.is_empty() {
            return;
        }
        self.log.by_decl.entry(decl).or_default().merge_from(buf);
    }
}

impl Sema<'_, '_> {
    /// Records an exact-path semantic answer into the active reader frame when
    /// §19 declaration extents are enabled.
    ///
    /// Fires a debug/test assertion failure if an answer is recorded with NO
    /// active reader frame (preventing silent drops).
    #[inline]
    pub(crate) fn record_answer(
        &self,
        channel: &'static str,
        f: impl FnOnce(&mut kiln_ast::exact_map::DeclAnswers),
    ) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.answers.borrow_mut();
        match tr.frames.last_mut() {
            Some(ReaderFrame::DeclScope { buf, .. } | ReaderFrame::Explicit { buf, .. }) => {
                f(buf);
            }
            Some(ReaderFrame::SubEngine | ReaderFrame::TuDiagnostic) => {}
            None => {
                debug_assert!(
                    false,
                    "exact-path {channel} answer recorded with no active reader frame"
                );
            }
        }
    }

    /// Records a non-authoritative attribution hint (`referent`) on the active
    /// declaration reader frame (if any). Hints NEVER decide whether a
    /// declaration is mapped; Stage D uses them only to choose
    /// `UnmappedReferent::Decl` vs `UnmappedReferent::Unattributed`.
    #[inline]
    pub(crate) fn note_attribution_hint(&self, referent: DeclId) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let target = self.ast.definition_unaudited(referent).unwrap_or(referent);
        let mut tr = self.ambient.answers.borrow_mut();
        if let Some(ReaderFrame::DeclScope { buf, .. } | ReaderFrame::Explicit { buf, .. }) =
            tr.frames.last_mut()
            && !buf.hints.contains(&target)
        {
            buf.hints.push(target);
        }
    }

    /// Runs `f` inside an internal sub-engine isolation frame so cached/memoized
    /// inner engine queries never leak hit-vs-miss differences into the outer
    /// caller's answer digests (while any nested `Explicit` instantiation frame
    /// pushed inside `f` still attributes answers to that specialization).
    #[inline]
    pub(crate) fn with_sub_engine_frame<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if !self.ast.decl_extents.is_on() {
            return f(self);
        }
        self.ambient.answers.borrow_mut().frames.push(ReaderFrame::SubEngine);
        let r = f(self);
        let popped = self.ambient.answers.borrow_mut().frames.pop();
        debug_assert!(matches!(popped, Some(ReaderFrame::SubEngine)));
        r
    }

    /// Runs `f` inside an explicit TU-level diagnostic frame (e.g.
    /// `act_on_end_of_translation_unit`, outer `end_of_tu_instantiations`
    /// driver) so non-declaration end-of-TU checks have a valid frame without
    /// polluting any declaration's answer digests.
    #[inline]
    pub(crate) fn with_tu_diagnostic_frame<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if !self.ast.decl_extents.is_on() {
            return f(self);
        }
        self.ambient.answers.borrow_mut().frames.push(ReaderFrame::TuDiagnostic);
        let r = f(self);
        let popped = self.ambient.answers.borrow_mut().frames.pop();
        debug_assert!(matches!(popped, Some(ReaderFrame::TuDiagnostic)));
        r
    }

    /// Current depth of active declaration reader frames (used to roll back
    /// abandoned/empty declarations cleanly).
    #[inline]
    pub fn decl_read_scope_mark(&self) -> usize {
        if !self.ast.decl_extents.is_on() {
            return 0;
        }
        self.ambient.answers.borrow().frames.len()
    }

    /// Opens a parser declaration reader scope at `begin`.
    #[inline]
    pub fn push_decl_read_scope(&self, begin: Loc) {
        if !self.ast.decl_extents.is_on() || !begin.is_valid() {
            return;
        }
        let mut tr = self.ambient.answers.borrow_mut();
        tr.frames.push(ReaderFrame::DeclScope {
            begin,
            buf: kiln_ast::exact_map::DeclAnswers::default(),
        });
    }

    /// Closes the parser declaration reader scope for `begin`, merging all
    /// answers recorded inside it into each declaration in `decls` (and its
    /// described template, if any). Always pops the matching frame (even when
    /// `decls` is empty) so no frame can ever leak across declarations.
    pub fn finish_decl_read_scope(&self, decls: &[DeclId], begin: Loc) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.answers.borrow_mut();
        let Some(pos) = tr
            .frames
            .iter()
            .rposition(|f| matches!(*f, ReaderFrame::DeclScope { begin: b, .. } if b == begin))
        else {
            return;
        };
        let frame = tr.frames.swap_remove(pos);
        tr.frames.truncate(pos);
        if decls.is_empty() {
            return;
        }
        let ReaderFrame::DeclScope { buf, .. } = frame else {
            return;
        };
        if buf.is_empty() {
            return;
        }
        for &d in decls {
            tr.merge_into(d, &buf);
            if let Some(t) = self.ast.described_template(d) {
                tr.merge_into(t, &buf);
            }
        }
    }

    /// Rolls back abandoned declaration reader scopes back to `frame_mark`.
    pub fn truncate_decl_read_scopes(&self, frame_mark: usize) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.answers.borrow_mut();
        if tr.frames.len() > frame_mark {
            tr.frames.truncate(frame_mark);
        }
    }

    /// Opens an explicit reader frame for `decl` (late-parsed member part,
    /// template instantiation, or static-init evaluation).
    #[inline]
    pub fn push_explicit_reader(&self, decl: DeclId) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let def = self.ast.definition(decl).unwrap_or(decl);
        let mut tr = self.ambient.answers.borrow_mut();
        tr.frames.push(ReaderFrame::Explicit {
            decl: def,
            buf: kiln_ast::exact_map::DeclAnswers::default(),
        });
    }

    /// Closes the innermost explicit reader frame, merging all answers
    /// recorded since its matching [`Self::push_explicit_reader`] into that
    /// declaration.
    pub fn pop_explicit_reader(&self) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let mut tr = self.ambient.answers.borrow_mut();
        let Some(ReaderFrame::Explicit { decl, buf }) = tr.frames.pop() else {
            return;
        };
        tr.merge_into(decl, &buf);
    }

    /// Takes the complete per-TU semantic answer log recorded during this
    /// translation unit.
    pub fn take_answers(&mut self) -> kiln_ast::exact_map::AnswerLog {
        let tr = self.ambient.answers.get_mut();
        tr.frames.clear();
        std::mem::take(&mut tr.log)
    }
}
