//! Stage 3 of the preprocessing record (spec/pp.md "Preprocessing
//! record", WP-2112): the operands of made tokens, the reads of an
//! evaluated condition, the `__has_include` and feature queries, the
//! `push_macro`/`pop_macro` events, and the nesting of conditionals.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use kiln_lex::{Interner, Symbol};
use kiln_snap::Snap;
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager, Span};

use super::lazy::LazyIndex;
use super::shadow::read_bits;
use super::{
    CondIx, CondKind, CondOutcome, DefIx, Dumper, EntryKind, ExpIx, IX_MASK, IncIx, MadeKind, NONE,
    Origin, PpRecord, Provenance, RecordFlags,
};
use crate::macros::MacroDef;

/// Maximum number of reads buffered in the per-outermost-expansion scratch
/// buffer for `push_macro`/`pop_macro` events (WP-3894). Exceeding this bound
/// stops buffering and marks subsequent stack events in the same outermost
/// expansion with [`StackEvent::reads_incomplete`] (fail-closed; never silently
/// drops reads).
pub(super) const STACK_READ_LIMIT: usize = 8192;

/// Owner kind tags in bits 30..32 of [`Stage3::dir_reads`]'s first `u32`.
const OWNER_COND: u32 = 0 << 30;
const OWNER_INC: u32 = 1 << 30;
const OWNER_LINE: u32 = 2 << 30;
const OWNER_KIND: u32 = 3 << 30;
const OWNER_IX: u32 = (1 << 30) - 1;

/// Bit 29 of [`StackEvent::exp`]: the enclosing outermost expansion exceeded
/// [`STACK_READ_LIMIT`] (or `stack_reads_pool` hit its `u32` index bound)
/// before this event, so its reads list is incomplete (WP-3894, fail-closed).
const STACK_READS_INCOMPLETE: u32 = 1 << 29;
/// Reserved bit 28 of [`StackEvent::exp`] (must stay 0).
const STACK_RESERVED: u32 = 1 << 28;

/// The bit of a made row's start that marks a paste that formed no valid
/// token, and of a read list's start that marks a condition cut off by
/// an error.
const TOP: u32 = 1 << 31;
/// The bit of a made row's start that marks `#__VA_OPT__( )`.
const VA_OPT: u32 = 1 << 30;
/// The start index bits of a made row.
const START: u32 = VA_OPT - 1;

/// A token spelled in scratch space, with what made it
/// ([`PpRecord::made`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made<'r> {
    /// The base of its source-manager entry (its key in the record).
    pub base: Loc,
    /// The expansion it was made in (`None` for a header name).
    pub exp: Option<ExpIx>,
    /// What made it.
    pub kind: MadeKind,
    /// The entry's expansion range, as [`Origin::Made`] gives it.
    pub from: Span,
    /// The body tokens of `exp`'s definition that `from` covers, as
    /// [`Origin::Made`] gives it: for a paste, from its first operand to its
    /// last, so `body.0` is where it sits in the replacement list.
    pub body: Option<(u32, u32)>,
    /// A paste: the location of each token joined, left to right, before
    /// pasting (`n + 1` for `n` `##`; for an invalid paste, the tokens
    /// joined so far and then the one rejected). `#__VA_OPT__( )`: the
    /// tokens stringized. Empty for the other kinds.
    pub operands: &'r [Loc],
    /// `#x`: the index of the argument stringized (`args(exp).nth(arg)`).
    pub arg: Option<u32>,
    /// `#__VA_OPT__( )` (its tokens are `operands`).
    pub va_opt: bool,
    /// A paste that formed no valid token (an error): the result is the
    /// tokens joined before the one rejected, which is delivered after it.
    pub invalid: bool,
}

/// What a read of a directive is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    /// A macro name tested: `defined X`, `#ifdef X` and its relatives.
    Tested,
    /// A macro expanded while the condition or inclusion operand was evaluated.
    Expanded(ExpIx),
    /// An identifier left after expansion in a condition (it evaluates to 0).
    Left,
}

/// A directive or stack event row that can carry macro reads
/// ([`PpRecord::reads`]): a conditional directive ([`CondIx`]), an inclusion
/// directive ([`IncIx`]), a `#line` / GNU line marker row (`Line(u32)`), or a
/// `push_macro`/`pop_macro` event (`Stack(u32)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadOwner {
    /// A conditional directive (`#if`, `#elif`, `#ifdef`, `#ifndef`,
    /// `#elifdef`, `#elifndef`).
    Cond(CondIx),
    /// An inclusion directive (`#include`, `#include_next`, `#import`,
    /// `#embed`, header-unit `import`).
    Inc(IncIx),
    /// A live `#line` directive or GNU line marker (index in
    /// [`PpRecord::line_directives`]).
    Line(u32),
    /// A `push_macro` / `pop_macro` event (index in
    /// [`PpRecord::stack_events`]).
    Stack(u32),
}

impl From<CondIx> for ReadOwner {
    fn from(c: CondIx) -> ReadOwner {
        ReadOwner::Cond(c)
    }
}

impl From<IncIx> for ReadOwner {
    fn from(i: IncIx) -> ReadOwner {
        ReadOwner::Inc(i)
    }
}

/// One read of an evaluated condition or inclusion directive (16 bytes).
#[derive(Clone, Copy, Debug, Snap)]
pub struct Read {
    /// `Tested` and `Left`: the identifier token read (a macro location
    /// when it came from a macro body or argument). `Expanded`: the
    /// expansion's name token.
    pub at: Loc,
    /// The macro name read.
    pub name: Symbol,
    /// The definition bound at that point (`NONE`: undefined).
    def: u32,
    /// Kind in bits 30..32, the divergence in bits 28..30 (0 with shadow
    /// preprocessing off). The payload holds an expansion index for
    /// `Expanded` or the operator origin for `Tested`.
    bits: u32,
}

/// Reads made directly by the directive evaluator, apart from expansions.
#[derive(Clone, Copy)]
pub(crate) enum DirectiveRead {
    Left,
    Tested,
    ExpandedDefined,
}

// Keep the ordinary Tested payload at its original all-ones sentinel.
const TESTED_FROM_MACRO: u32 = IX_MASK - 1;
const READ_TESTED: u32 = 0;
const READ_EXPANDED: u32 = 1 << 30;
const READ_LEFT: u32 = 2 << 30;
const READ_KIND: u32 = 3 << 30;

impl Read {
    /// What the read is.
    pub fn kind(&self) -> ReadKind {
        match self.bits & READ_KIND {
            READ_EXPANDED => ReadKind::Expanded(ExpIx(self.bits & IX_MASK)),
            READ_LEFT => ReadKind::Left,
            _ => ReadKind::Tested,
        }
    }

    /// True for a tested name when macro expansion produced the `defined`
    /// operator. The operand's own location is independent of the operator.
    pub fn is_expanded_defined(&self) -> bool {
        self.bits & (READ_KIND | IX_MASK) == (READ_TESTED | TESTED_FROM_MACRO)
    }

    /// The definition of `name` bound when it was read (`None`: the name
    /// was not a macro).
    pub fn def(&self) -> Option<DefIx> {
        (self.def != NONE).then_some(DefIx(self.def))
    }

    /// Whether the read may find a different binding or value in a
    /// variant ([`crate::PpOptions::shadow`], spec/pp.md "Shadow
    /// preprocessing"): always `None` with shadow preprocessing off. Every
    /// read of a [`super::RecordFlags::SHADOW_INCOMPLETE`] record is
    /// `Indirect`: the reads made before the flag first turned on are
    /// rewritten in one pass at that moment, later ones are stored so, so
    /// this holds however the run ends (a fatal error included).
    /// Inclusion decisions carry no read yet (until K2), so the absence
    /// of `Indirect` on an inclusion row is not proof of anything.
    pub fn divergence(&self) -> super::Divergence {
        super::shadow::of_bits(self.bits)
    }
}

/// A `__has_include`, `__has_embed` or feature query
/// ([`PpRecord::query`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query<'r> {
    /// The builtin's expansion (its definition says which builtin).
    pub exp: ExpIx,
    /// The value the query produced.
    pub value: u32,
    /// The operand: a header name with its delimiters after expansion
    /// (`<optional>`); an attribute name with its scope (`gnu::unused`);
    /// a warning option (`-Wfoo`); an identifier. Empty when malformed.
    pub operand: &'r str,
    /// The operand's file range (for an operand from a macro, the
    /// invocation's range, never a macro location); invalid when there is
    /// none.
    pub name: Span,
    /// `__has_include`: the file found.
    pub file: Option<FileId>,
    /// `__has_include`: the search-path index it was found at.
    pub lookup: Option<u32>,
    /// The header name was produced by macro expansion.
    pub from_macro: bool,
}

/// One query row (32 bytes).
#[derive(Clone, Copy, Debug, Snap)]
pub(super) struct QueryRow {
    exp: u32,
    value: u32,
    /// The end of the operand in `query_text`; it starts at the previous
    /// row's end.
    text: u32,
    name: Span,
    file: Option<FileId>,
    /// `NONE`, or the index; `TOP`: the name came from a macro.
    lookup: u32,
}

/// The query being evaluated (its row is made when its expansion is).
#[derive(Clone, Copy, Debug)]
pub(super) struct PendingQuery {
    name: Span,
    file: Option<FileId>,
    lookup: Option<u32>,
    from_macro: bool,
}

impl Default for PendingQuery {
    fn default() -> Self {
        PendingQuery { name: Span::INVALID, file: None, lookup: None, from_macro: false }
    }
}

/// What a `push_macro`/`pop_macro` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackKind {
    /// `push_macro`: `def` was saved.
    Push,
    /// `pop_macro`: `def` became current again, ending `replaced`.
    Pop,
    /// `pop_macro` with nothing pushed for the name: nothing changed.
    PopUnmatched,
}

/// One `push_macro` or `pop_macro` (24 bytes).
#[derive(Clone, Copy, Debug, Snap)]
pub struct StackEvent {
    /// The directive's `#`, or the `_Pragma` token (then `exp()` is its
    /// expansion, whose key is the event's key).
    pub at: Loc,
    /// The macro name.
    pub name: Symbol,
    def: u32,
    replaced: u32,
    /// The `_Pragma`'s `ExpIx` (`IX_MASK`: none), bit 28 reserved, bit 29
    /// `STACK_READS_INCOMPLETE`, kind in bits 30..32.
    exp: u32,
    /// For `Pop`: the index in [`PpRecord::stack_events`] of the matching
    /// `Push` (`NONE`: pushed before recording, or not a `Pop`).
    push: u32,
}

impl StackEvent {
    /// What it did.
    pub fn kind(&self) -> StackKind {
        match self.exp >> 30 {
            0 => StackKind::Push,
            1 => StackKind::Pop,
            _ => StackKind::PopUnmatched,
        }
    }

    /// `Push`: the definition saved (`None`: the name was undefined).
    /// `Pop`: the definition made current again (`None`: the name becomes
    /// undefined). `PopUnmatched`: `None`.
    pub fn def(&self) -> Option<DefIx> {
        (self.def != NONE).then_some(DefIx(self.def))
    }

    /// `Pop`: the definition it ended (`None`: the name was undefined).
    pub fn replaced(&self) -> Option<DefIx> {
        (self.replaced != NONE).then_some(DefIx(self.replaced))
    }

    /// The `_Pragma` expansion it ran in, if any.
    pub fn exp(&self) -> Option<ExpIx> {
        let e = self.exp & IX_MASK;
        (e != IX_MASK).then_some(ExpIx(e))
    }

    /// Whether the enclosing outermost expansion exceeded the scratch read
    /// buffer limit (or the reads table reached its index bound) before this
    /// event, making [`PpRecord::reads`] for this event incomplete (WP-3894,
    /// fail-closed).
    pub fn reads_incomplete(&self) -> bool {
        self.exp & STACK_READS_INCOMPLETE != 0
    }
}

/// The reads of the condition being evaluated.
#[derive(Clone, Copy, Debug, Default, Snap)]
pub(super) struct ReadState {
    /// A condition is being evaluated: reads are logged.
    active: bool,
    /// The reads of a finished evaluation wait for their row.
    pending: bool,
    /// The evaluation stopped on an error before the end of the line.
    partial: bool,
    /// The first expansion not yet logged as `Expanded`.
    next_exp: u32,
    /// `reads[..done]` belong to rows.
    done: u32,
}

/// Sentinel `ScopeId`: no provenanced scope contributed this bit.
pub(super) const SCOPE_NONE: u32 = 0;
/// Sentinel `ScopeId`: bit unconditionally contributes at any query scope
/// (direct `-D`/`-U`/`<built-in>`, PCH-restored prefix, or an already-closed
/// scope).
pub(super) const SCOPE_ALWAYS: u32 = u32::MAX;

/// Packed per-conditional provenance in 1 byte (WP-5182):
/// - bits 0..2: local provenance (`CMDLINE` | `PREDEFINE`) from the
///   conditional's own reads and earlier branches in the same
///   `#if`/`#elif`/`#else` chain, excluding ambient file-entry and
///   enclosing-group provenance;
/// - bits 2..4: ambient provenance (`CMDLINE` | `PREDEFINE`) inherited from
///   the enclosing conditional group and file-entry `base_prov`.
///
/// The aggregate provenance ([`PpRecord::cond_provenance`]) is `local | ambient`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Snap)]
pub(super) struct CondProv(u8);

impl CondProv {
    pub(super) const EMPTY: CondProv = CondProv(0);

    #[inline]
    pub(super) const fn new(local: Provenance, ambient: Provenance) -> Self {
        CondProv(local.bits() | (ambient.bits() << 2))
    }

    #[inline]
    pub(super) const fn local(self) -> Provenance {
        Provenance::from_bits_masked(self.0 & 0x03)
    }

    #[inline]
    pub(super) const fn ambient(self) -> Provenance {
        Provenance::from_bits_masked((self.0 >> 2) & 0x03)
    }

    #[inline]
    pub(super) const fn aggregate(self) -> Provenance {
        Provenance::from_bits_masked((self.0 | (self.0 >> 2)) & 0x03)
    }

    #[inline]
    pub(super) const fn is_valid(self) -> bool {
        self.0 & !0x0f == 0
    }
}

/// Scope-qualified provenance for a live macro definition, `#undef`, skipped
/// `#define`/`#undef`, or `push_macro` frame (WP-5182).
///
/// Each field holds `SCOPE_NONE` (0), `SCOPE_ALWAYS` (`u32::MAX`), or a live
/// `ScopeId` (`1..u32::MAX`) naming the deepest active provenanced scope that
/// contributed that bit. At a query scope with active stack `active`, a bit
/// contributes to local provenance iff its `ScopeId` is `SCOPE_ALWAYS` or is
/// not currently on `active` (i.e., it lies strictly below the LCA of the
/// directive's scope and the query scope).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScopedProv {
    pub(super) cmdline: u32,
    pub(super) predefine: u32,
}

/// Saved active-scope stack while preprocessing an isolated imported module or
/// header unit (`modules.rs` `UnitSave`).
pub(crate) type SavedScopes = Vec<(u32, ScopedProv)>;

impl ScopedProv {
    pub(super) const EMPTY: Self = Self { cmdline: SCOPE_NONE, predefine: SCOPE_NONE };

    #[inline]
    pub(super) const fn from_always(p: Provenance) -> Self {
        Self {
            cmdline: if p.contains(Provenance::CMDLINE) { SCOPE_ALWAYS } else { SCOPE_NONE },
            predefine: if p.contains(Provenance::PREDEFINE) { SCOPE_ALWAYS } else { SCOPE_NONE },
        }
    }

    #[inline]
    pub(super) const fn as_provenance(self) -> Provenance {
        let mut bits = 0u8;
        if self.cmdline != SCOPE_NONE {
            bits |= Provenance::CMDLINE.bits();
        }
        if self.predefine != SCOPE_NONE {
            bits |= Provenance::PREDEFINE.bits();
        }
        Provenance::from_bits_masked(bits)
    }

    #[inline]
    fn is_active(id: u32, active: &[(u32, ScopedProv)]) -> bool {
        id != SCOPE_NONE
            && id != SCOPE_ALWAYS
            && active.binary_search_by_key(&id, |&(s, _)| s).is_ok()
    }

    #[inline]
    fn eval_bit(id: u32, active: &[(u32, ScopedProv)]) -> bool {
        match id {
            SCOPE_NONE => false,
            SCOPE_ALWAYS => true,
            s => active.binary_search_by_key(&s, |&(a, _)| a).is_err(),
        }
    }

    #[inline]
    pub(super) fn eval(self, active: &[(u32, ScopedProv)]) -> Provenance {
        let mut bits = 0u8;
        if Self::eval_bit(self.cmdline, active) {
            bits |= Provenance::CMDLINE.bits();
        }
        if Self::eval_bit(self.predefine, active) {
            bits |= Provenance::PREDEFINE.bits();
        }
        Provenance::from_bits_masked(bits)
    }

    #[inline]
    fn merge_bit(a: u32, b: u32, active: &[(u32, ScopedProv)]) -> u32 {
        match (a, b) {
            (SCOPE_NONE, x) | (x, SCOPE_NONE) => x,
            (SCOPE_ALWAYS, _) | (_, SCOPE_ALWAYS) => SCOPE_ALWAYS,
            (x, y) => {
                if active.binary_search_by_key(&x, |&(s, _)| s).is_err()
                    || active.binary_search_by_key(&y, |&(s, _)| s).is_err()
                {
                    SCOPE_ALWAYS
                } else {
                    x.max(y)
                }
            }
        }
    }

    #[inline]
    pub(super) fn merge(self, other: Self, active: &[(u32, ScopedProv)]) -> Self {
        Self {
            cmdline: Self::merge_bit(self.cmdline, other.cmdline, active),
            predefine: Self::merge_bit(self.predefine, other.predefine, active),
        }
    }

    /// True iff at least one bit is tied to a currently-open scope ID (and
    /// therefore differs from `ScopedProv::from_always(self.as_provenance())`).
    #[inline]
    pub(super) fn has_active_scope(self, active: &[(u32, ScopedProv)]) -> bool {
        Self::is_active(self.cmdline, active) || Self::is_active(self.predefine, active)
    }
}

/// Transient scope-attribution state for computing local conditional provenance
/// (`PpRecord::cond_local_provenance`, WP-5182).
///
/// Skipped in PCH snapshots (`#[snap(skip)]`): every scope opened inside a
/// completed PCH prefix has closed before snapshot write, so any non-empty bit
/// in a restored `Definition::provenance`, `undef_prov`, `skipped_macro_prov`,
/// or `push_prov` entry acts as `SCOPE_ALWAYS`.
#[derive(Debug)]
pub(super) struct ScopeProvState {
    next_id: u32,
    /// Number of enclosing isolated `begin_unit`/`end_unit` saves currently
    /// holding an outer importer's `active` stack; pruning is deferred until
    /// both `active.is_empty()` and `unit_depth == 0`.
    unit_depth: u32,
    active: Vec<(u32, ScopedProv)>,
    def_scoped: FxHashMap<u32, ScopedProv>,
    undef_scoped: FxHashMap<Symbol, ScopedProv>,
    skipped_scoped: BTreeMap<Box<str>, ScopedProv>,
    push_scoped: BTreeMap<Symbol, Vec<(ScopedProv, ScopedProv)>>,
}

impl Default for ScopeProvState {
    fn default() -> Self {
        Self {
            next_id: 1,
            unit_depth: 0,
            active: Vec::new(),
            def_scoped: FxHashMap::default(),
            undef_scoped: FxHashMap::default(),
            skipped_scoped: BTreeMap::new(),
            push_scoped: BTreeMap::new(),
        }
    }
}

impl ScopeProvState {
    pub(super) fn is_empty(&self) -> bool {
        self.active.is_empty()
            && self.unit_depth == 0
            && self.def_scoped.is_empty()
            && self.undef_scoped.is_empty()
            && self.skipped_scoped.is_empty()
            && self.push_scoped.is_empty()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Reclaims all transient side-table allocations once no provenanced scope
    /// is open (and no outer importer scope is saved across `begin_unit`/
    /// `end_unit`): since `next_id` is strictly monotonic, every previously
    /// allocated `ScopeId` is permanently closed and evaluates identically to
    /// its permanent `Provenance` fallback (`SCOPE_ALWAYS`).
    pub(super) fn prune_if_idle(&mut self) {
        if self.active.is_empty() && self.unit_depth == 0 {
            self.active = Vec::new();
            self.def_scoped = FxHashMap::default();
            self.undef_scoped = FxHashMap::default();
            self.skipped_scoped = BTreeMap::new();
            self.push_scoped = BTreeMap::new();
        }
    }

    pub(super) fn cur(&self) -> ScopedProv {
        self.active.last().map_or(ScopedProv::EMPTY, |&(_, p)| p)
    }

    pub(super) fn push_scope(&mut self, local_prov: Provenance) -> u32 {
        if local_prov.is_empty() || self.next_id == SCOPE_ALWAYS {
            return SCOPE_NONE;
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut deepest = self.cur();
        if local_prov.contains(Provenance::CMDLINE) {
            deepest.cmdline = id;
        }
        if local_prov.contains(Provenance::PREDEFINE) {
            deepest.predefine = id;
        }
        self.active.push((id, deepest));
        id
    }

    pub(super) fn pop_scope(&mut self, id: u32) {
        if id == SCOPE_NONE {
            return;
        }
        let popped = self.active.pop();
        debug_assert_eq!(popped.map(|(s, _)| s), Some(id));
        self.prune_if_idle();
    }

    pub(super) fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.active.capacity() * size_of::<(u32, ScopedProv)>()
            + self.def_scoped.capacity() * (size_of::<(u32, ScopedProv)>() + 1)
            + self.undef_scoped.capacity() * (size_of::<(Symbol, ScopedProv)>() + 1)
            + self
                .skipped_scoped
                .keys()
                .map(|k| size_of::<(Box<str>, ScopedProv)>() + k.len())
                .sum::<usize>()
            + self
                .push_scoped
                .values()
                .map(|v| {
                    size_of::<(Symbol, Vec<(ScopedProv, ScopedProv)>)>()
                        + v.capacity() * size_of::<(ScopedProv, ScopedProv)>()
                })
                .sum::<usize>()
    }
}

/// The stage-3 tables of a [`PpRecord`].
#[derive(Debug, Default, Snap)]
pub(super) struct Stage3 {
    /// Base of each made entry with operands, with its start in `ops`
    /// (`TOP`: invalid paste, `VA_OPT`); sorted by base.
    made: Vec<(Loc, u32)>,
    ops: Vec<Loc>,
    /// The operands of the paste or `#__VA_OPT__` being made.
    #[snap(skip)]
    pub(super) pending_ops: Vec<Loc>,
    /// Base of each `Stringize` made entry that has at least one token with
    /// `space_before == true`, paired with either an inline bitmask (bit 31
    /// clear; bit `k` is token `k`'s `space_before`, bit 0 always 0) or
    /// `TOP | byte_start` into `str_space_bits` (bit 31 set); sorted by base.
    str_spaces: Vec<(Loc, u32)>,
    /// Packed `space_before` bitsets (1 bit per token, LSB-first per byte)
    /// for `Stringize` made entries with a `true` bit at token index >= 31.
    str_space_bits: Vec<u8>,
    reads: Vec<Read>,
    /// `(owner, start in reads | TOP for partial condition)`, in recording
    /// order. `owner` carries its kind in bits 30..32 (`OWNER_COND`,
    /// `OWNER_INC`, `OWNER_LINE`) and its row index below. Adjacent entries
    /// define `[lo..hi)` in `reads` (the last ends at `read.done`).
    dir_reads: Vec<(u32, u32)>,
    /// Whether `dir_reads` contains any non-conditional row (`Inc` or `Line`);
    /// when false, `dir_reads` is already sorted by `CondIx` and searched
    /// directly with zero index allocation.
    has_non_cond_reads: bool,
    /// `(owner, pos in dir_reads)` sorted by `owner`, built on demand only
    /// when `has_non_cond_reads` is true (`Cond`, `Inc`, then `Line`).
    #[snap(skip)]
    read_index: LazyIndex<usize, Vec<(u32, u32)>>,
    read: ReadState,
    queries: Vec<QueryRow>,
    query_text: String,
    #[snap(skip)]
    query: Option<PendingQuery>,
    stack: Vec<StackEvent>,
    /// Deduplicated shared-prefix pool of reads for `ReadOwner::Stack` events
    /// (WP-3894): events in one outermost expansion share a single growing
    /// prefix slice `[lo..hi)` instead of copying reads per event.
    stack_reads_pool: Vec<Read>,
    /// `(stack_ix, lo, hi)` into `stack_reads_pool`, in strictly increasing
    /// `stack_ix` order (only for complete stack events with non-empty reads).
    stack_read_ranges: Vec<(u32, u32, u32)>,
    /// Per macro name: indices in `stack` of still-open recorded `Push` events
    /// for O(1) `Pop` -> `Push` linking (WP-3893). Rebuilt on PCH restore.
    #[snap(skip)]
    push_stacks: FxHashMap<Symbol, Vec<u32>>,
    /// Whether an outermost macro expansion or `#pragma push_macro`/`pop_macro`
    /// operand scope is active for `ReadOwner::Stack` tracking (WP-3894).
    #[snap(skip)]
    scratch_active: bool,
    /// `exps.len()` when the current outermost expansion / pragma scope began;
    /// `Expanded` reads are derived from `exps[scratch_exp0..]` on demand.
    #[snap(skip)]
    scratch_exp0: u32,
    /// Next unflushed index in `exps` for the active shared prefix.
    #[snap(skip)]
    scratch_flushed_exp: u32,
    /// Next unflushed index in `scratch_left` for the active shared prefix.
    #[snap(skip)]
    scratch_flushed_left: usize,
    /// Active shared prefix `(lo, hi)` in `stack_reads_pool` for stack events
    /// in the current outermost expansion (`None` until the first event flushes).
    #[snap(skip)]
    scratch_span: Option<(u32, u32)>,
    /// Reusable per-outermost-expansion buffer of `Left` reads only, each
    /// stamped with `exps.len()` at the point it occurred so incremental
    /// flushing interleaves `Expanded` and `Left` reads in exact entry order.
    #[snap(skip)]
    scratch_left: Vec<(u32, Read)>,
    /// Whether total reads (`Expanded` + `Left`) in the current outermost
    /// expansion exceeded [`STACK_READ_LIMIT`] (reset on clear).
    #[snap(skip)]
    scratch_overflow: bool,
    /// Per conditional row: the `CondIx` of the directive whose group
    /// holds its conditional (`NONE`: none in its instance).
    enclosing: Vec<u32>,
    /// Per conditional row in [`crate::PpRecordScope::Full`] scope: its packed
    /// local + ambient [`CondProv`] (`CMDLINE` / `PREDEFINE`, WP-3963, WP-3971,
    /// WP-5182). Empty in [`crate::PpRecordScope::Structure`] scope.
    pub(super) cond_prov: Vec<CondProv>,
    /// Transient scope-attribution state used while recording in `Full` scope
    /// to separate local from ambient provenance (WP-5182). Skipped in PCH
    /// snapshots because all scopes in a completed prefix are closed.
    #[snap(skip)]
    pub(super) scope_state: ScopeProvState,
    /// Sorted by `Symbol`: for each currently-undefined macro symbol whose
    /// undefined state carries non-empty [`Provenance`] (from `-U`, `#undef`
    /// inside a `-include` / `-imacros`, `#undef` inside a governed
    /// conditional, or a governed `pop_macro` to undefined), its provenance
    /// (WP-3963, WP-3971). Kept sorted so snapshot encoding is deterministic.
    /// Empty in [`crate::PpRecordScope::Structure`] scope.
    undef_prov: Vec<(Symbol, Provenance)>,
    /// Keyed by macro name: provenance of macros whose current state (defined
    /// or undefined) was preserved because a `#define` (or an `#undef` of a
    /// currently-defined macro) was skipped inside a provenanced conditional
    /// group, or because a provenanced `pop_macro` restored an active
    /// definition (WP-3963, WP-3970). Keyed by name rather than `Symbol` so
    /// skipped-group scanning never mutates `Interner`. Cleared on live
    /// `#define` / `#undef`, and saved/restored across `push_macro`/`pop_macro`.
    /// Empty in [`crate::PpRecordScope::Structure`] scope.
    skipped_macro_prov: BTreeMap<Box<str>, Provenance>,
    /// Per macro symbol with open `push_macro` frames: saved
    /// `(undef_prov, skipped_macro_prov)` pairs captured at each `push_macro`
    /// (OR'd with any enclosing conditional / forced-include provenance at the
    /// push site) so `pop_macro` restores `-U` and skipped-directive provenance
    /// (WP-3963). Empty when no `push_macro` is active or in `Structure` scope.
    push_prov: BTreeMap<Symbol, Vec<(Provenance, Provenance)>>,
    /// Per file with `#pragma once` (or `#import`) registered under non-empty
    /// provenance (e.g. inside `-include`/`-imacros`, a provenanced `#include`,
    /// or a provenanced conditional), so subsequent `SkippedOnce` inclusions
    /// inherit that provenance (WP-3963, WP-3971). Empty in `Structure` scope.
    once_prov: BTreeMap<FileId, Provenance>,
    /// `(group start, CondIx)` sorted by start, built on demand for
    /// `conds.len()` rows.
    #[snap(skip)]
    cond_index: LazyIndex<usize, Vec<(Loc, u32)>>,
}

/// `NONE`, or an index below `n`.
fn def_or(v: u32, n: usize) -> bool {
    v == NONE || (v as usize) < n
}

impl Stage3 {
    /// Rebuilds the per-symbol `Push` index stack after a PCH snapshot restore
    /// so subsequent consumer `Pop` events link to prefix `Push` rows in O(1).
    pub(super) fn rebuild_push_stacks(&mut self) {
        self.push_stacks.clear();
        for (i, ev) in self.stack.iter().enumerate() {
            match ev.kind() {
                StackKind::Push => {
                    self.push_stacks.entry(ev.name).or_default().push(i as u32);
                }
                StackKind::Pop => {
                    if let Some(v) = self.push_stacks.get_mut(&ev.name) {
                        v.pop();
                        if v.is_empty() {
                            self.push_stacks.remove(&ev.name);
                        }
                    }
                }
                StackKind::PopUnmatched => {}
            }
        }
    }

    /// The stage-3 part of a decoded record's check (stage 4,
    /// [`crate::Preprocessor::snap_restore_record`]), for a record with
    /// `nd` definitions, `ne` expansions, `nc` conditional rows, `ni`
    /// inclusion rows, and `nl` line-directive rows.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(super) fn check(
        &self,
        nd: usize,
        ne: usize,
        nc: usize,
        ni: usize,
        nl: usize,
        sym: &dyn Fn(Symbol) -> bool,
        file: &dyn Fn(FileId) -> bool,
    ) -> Result<(), &'static str> {
        let def = |d: u32| d == NONE || (d as usize) < nd;
        let ops_in_order =
            self.made.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 & START <= w[1].1 & START);
        if !ops_in_order
            || self.made.last().is_some_and(|m| (m.1 & START) as usize > self.ops.len())
        {
            return Err("the made rows are not sorted or their operands out of range");
        }
        if !self.str_spaces.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("the stringize space rows are not sorted");
        }
        let mut prev_overflow: Option<usize> = None;
        for &(_, bits) in &self.str_spaces {
            if bits & TOP != 0 {
                let off = (bits & !TOP) as usize;
                if off >= self.str_space_bits.len() || prev_overflow.is_some_and(|p| off <= p) {
                    return Err("a stringize space bitset out of range");
                }
                prev_overflow = Some(off);
            } else if bits == 0 || bits & 1 != 0 {
                return Err("a stringize space mask is invalid");
            }
        }
        for r in &self.reads {
            let exp = match r.bits & READ_KIND {
                READ_EXPANDED => ((r.bits & IX_MASK) as usize) < ne,
                READ_LEFT | READ_TESTED => true,
                _ => false,
            };
            if !exp || !def(r.def) || !sym(r.name) {
                return Err("a condition read out of range");
            }
        }
        let ns = self.stack.len();
        if ns >= IX_MASK as usize {
            return Err("the stack event table past its index space");
        }
        let done = self.read.done as usize;
        let mut prev_cond: Option<u32> = None;
        let mut prev_inc: Option<u32> = None;
        let mut prev_line: Option<u32> = None;
        let mut prev_start = 0u32;
        let mut dir_ok = true;
        for &(owner, start_bits) in &self.dir_reads {
            let start = start_bits & !TOP;
            if start < prev_start || start as usize > done {
                dir_ok = false;
                break;
            }
            prev_start = start;
            let ix = owner & OWNER_IX;
            match owner & OWNER_KIND {
                OWNER_COND => {
                    if (ix as usize) >= nc || prev_cond.is_some_and(|p| ix <= p) {
                        dir_ok = false;
                        break;
                    }
                    prev_cond = Some(ix);
                }
                OWNER_INC => {
                    if (ix as usize) >= ni
                        || start_bits & TOP != 0
                        || prev_inc.is_some_and(|p| ix <= p)
                    {
                        dir_ok = false;
                        break;
                    }
                    prev_inc = Some(ix);
                }
                OWNER_LINE => {
                    if (ix as usize) >= nl
                        || start_bits & TOP != 0
                        || prev_line.is_some_and(|p| ix <= p)
                    {
                        dir_ok = false;
                        break;
                    }
                    prev_line = Some(ix);
                }
                _ => {
                    dir_ok = false;
                    break;
                }
            }
        }
        let has_non_cond = prev_inc.is_some() || prev_line.is_some();
        let state = !self.read.active
            && !self.read.pending
            && done == self.reads.len()
            && self.has_non_cond_reads == has_non_cond;
        if !dir_ok || !state || self.read.next_exp as usize > ne {
            return Err("the directive reads are not in order or not at rest");
        }
        for r in &self.stack_reads_pool {
            let exp = match r.bits & READ_KIND {
                READ_EXPANDED => ((r.bits & IX_MASK) as usize) < ne,
                READ_LEFT => true,
                _ => false,
            };
            if !exp || !def(r.def) || !sym(r.name) {
                return Err("a stack-event read out of range");
            }
        }
        let mut prev_stack: Option<u32> = None;
        for &(ix, lo, hi) in &self.stack_read_ranges {
            if (ix as usize) >= ns
                || prev_stack.is_some_and(|p| ix <= p)
                || lo >= hi
                || (hi as usize) > self.stack_reads_pool.len()
                || self.stack[ix as usize].reads_incomplete()
            {
                return Err("a stack-event read range out of range");
            }
            prev_stack = Some(ix);
        }
        let mut text = 0usize;
        for q in &self.queries {
            let t = q.text as usize;
            let spelled = self.query_text.get(text..t).is_some();
            if (q.exp as usize) >= ne || !spelled || q.file.is_some_and(|f| !file(f)) {
                return Err("a query row out of range");
            }
            text = t;
        }
        for (i, e) in self.stack.iter().enumerate() {
            let x = e.exp & IX_MASK;
            let push_ok = match e.kind() {
                StackKind::Pop => {
                    e.push == NONE
                        || ((e.push as usize) < i
                            && self.stack[e.push as usize].kind() == StackKind::Push
                            && self.stack[e.push as usize].name == e.name)
                }
                StackKind::Push | StackKind::PopUnmatched => e.push == NONE,
            };
            if !sym(e.name)
                || !def(e.def)
                || !def(e.replaced)
                || (x != IX_MASK && x as usize >= ne)
                || e.exp & STACK_RESERVED != 0
                || e.exp >> 30 > 2
                || !push_ok
            {
                return Err("a push/pop event out of range");
            }
        }
        if self.enclosing.len() > nc || !self.enclosing.iter().all(|&c| def_or(c, nc)) {
            return Err("the conditional nesting out of range");
        }
        if (!self.cond_prov.is_empty() && self.cond_prov.len() != nc)
            || !self.cond_prov.iter().all(|p| p.is_valid())
        {
            return Err("the conditional provenance table is invalid");
        }
        if !self.undef_prov.windows(2).all(|w| w[0].0 < w[1].0)
            || !self.undef_prov.iter().all(|&(s, p)| sym(s) && !p.is_empty() && p.is_valid())
        {
            return Err("the undef provenance map is invalid");
        }
        if !self
            .skipped_macro_prov
            .iter()
            .all(|(k, &p)| !k.is_empty() && !p.is_empty() && p.is_valid())
        {
            return Err("the skipped-macro provenance map is invalid");
        }
        if !self.push_prov.iter().all(|(&s, v)| {
            sym(s) && !v.is_empty() && v.iter().all(|&(a, b)| a.is_valid() && b.is_valid())
        }) {
            return Err("the push-macro provenance stack is invalid");
        }
        if !self.once_prov.iter().all(|(&f, &p)| file(f) && !p.is_empty() && p.is_valid()) {
            return Err("the pragma-once provenance map is invalid");
        }
        Ok(())
    }

    pub(super) fn is_structure_clean(&self) -> bool {
        self.made.is_empty()
            && self.ops.is_empty()
            && self.str_spaces.is_empty()
            && self.str_space_bits.is_empty()
            && self.reads.is_empty()
            && self.dir_reads.is_empty()
            && !self.read.active
            && !self.read.pending
            && !self.has_non_cond_reads
            && self.read.done == 0
            && self.read.next_exp == 0
            && self.queries.is_empty()
            && self.query_text.is_empty()
            && self.stack.is_empty()
            && self.stack_reads_pool.is_empty()
            && self.stack_read_ranges.is_empty()
            && self.cond_prov.is_empty()
            && self.scope_state.is_empty()
            && self.undef_prov.is_empty()
            && self.skipped_macro_prov.is_empty()
            && self.push_prov.is_empty()
            && self.once_prov.is_empty()
    }

    pub(super) fn narrow_to_structure(&mut self) {
        self.made = Vec::new();
        self.ops = Vec::new();
        self.pending_ops = Vec::new();
        self.str_spaces = Vec::new();
        self.str_space_bits = Vec::new();
        self.reads = Vec::new();
        self.dir_reads = Vec::new();
        self.has_non_cond_reads = false;
        self.read_index.reset();
        self.read = ReadState::default();
        self.queries = Vec::new();
        self.query_text = String::new();
        self.query = None;
        self.stack = Vec::new();
        self.stack_reads_pool = Vec::new();
        self.stack_read_ranges = Vec::new();
        self.push_stacks = FxHashMap::default();
        self.scratch_active = false;
        self.scratch_exp0 = 0;
        self.scratch_flushed_exp = 0;
        self.scratch_flushed_left = 0;
        self.scratch_span = None;
        self.scratch_left = Vec::new();
        self.scratch_overflow = false;
        self.cond_prov = Vec::new();
        self.scope_state.clear();
        self.undef_prov = Vec::new();
        self.skipped_macro_prov = BTreeMap::new();
        self.push_prov = BTreeMap::new();
        self.once_prov = BTreeMap::new();
    }

    /// Clears every read's divergence bits (a restored record), the stack
    /// events' reads included.
    pub(super) fn clear_divergence(&mut self) {
        for r in self.reads.iter_mut().chain(self.stack_reads_pool.iter_mut()) {
            r.bits &= !(super::shadow::READ_DIVERGES | super::shadow::READ_DIRECT);
        }
    }

    /// Makes every read `Indirect` (a `SHADOW_INCOMPLETE` record: none of
    /// its answers is a promise), the stack events' reads included.
    pub(super) fn fail_closed(&mut self) {
        for r in self.reads.iter_mut().chain(self.stack_reads_pool.iter_mut()) {
            r.bits = (r.bits & !super::shadow::READ_DIRECT) | super::shadow::READ_DIVERGES;
        }
    }

    pub(super) fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.made.capacity() * size_of::<(Loc, u32)>()
            + (self.ops.capacity() + self.pending_ops.capacity()) * size_of::<Loc>()
            + self.str_spaces.capacity() * size_of::<(Loc, u32)>()
            + self.str_space_bits.capacity()
            + self.reads.capacity() * size_of::<Read>()
            + self.dir_reads.capacity() * size_of::<(u32, u32)>()
            + self.read_index.built().map_or(0, Vec::capacity) * size_of::<(u32, u32)>()
            + self.queries.capacity() * size_of::<QueryRow>()
            + self.query_text.capacity()
            + self.stack.capacity() * size_of::<StackEvent>()
            + self.stack_reads_pool.capacity() * size_of::<Read>()
            + self.stack_read_ranges.capacity() * size_of::<(u32, u32, u32)>()
            + self.push_stacks.capacity() * (size_of::<(Symbol, Vec<u32>)>() + 1)
            + self.push_stacks.values().map(|v| v.capacity() * size_of::<u32>()).sum::<usize>()
            + self.scratch_left.capacity() * size_of::<(u32, Read)>()
            + self.enclosing.capacity() * size_of::<u32>()
            + self.cond_prov.capacity() * size_of::<CondProv>()
            + self.scope_state.bytes()
            + self.undef_prov.capacity() * size_of::<(Symbol, Provenance)>()
            + self
                .skipped_macro_prov
                .keys()
                .map(|k| size_of::<(Box<str>, Provenance)>() + k.len())
                .sum::<usize>()
            + self
                .push_prov
                .values()
                .map(|v| {
                    size_of::<(Symbol, Vec<(Provenance, Provenance)>)>()
                        + v.capacity() * size_of::<(Provenance, Provenance)>()
                })
                .sum::<usize>()
            + self.once_prov.len() * size_of::<(FileId, Provenance)>()
            + self.cond_index.built().map_or(0, Vec::capacity) * size_of::<(Loc, u32)>()
    }

    /// The conditional rows are about to grow.
    pub(super) fn cond_index_reset(&mut self) {
        self.cond_index.reset();
    }
}

fn ix(d: Option<DefIx>) -> u32 {
    d.map_or(NONE, |d| d.0)
}

record_methods! {
    // ---- building: made tokens ----

    /// The operands of the paste or `#__VA_OPT__` being made start again.
    pub(crate) fn ops_clear(&mut self) {
        debug_assert!(self.is_full(), "ops_clear called on a Structure record");
        if !self.is_full() {
            return;
        }
        self.s3.pending_ops.clear();
    }

    /// One more operand of the paste or `#__VA_OPT__` being made.
    pub(crate) fn op(&mut self, loc: Loc) {
        debug_assert!(self.is_full(), "op called on a Structure record");
        if !self.is_full() {
            return;
        }
        self.s3.pending_ops.push(loc);
    }

    /// The made entry just recorded at `base` gets the pending operands
    /// (nothing when no entry was recorded there: location space ran out).
    pub(crate) fn made_ops(&mut self, base: Loc, invalid: bool, va_opt: bool) {
        debug_assert!(self.is_full(), "made_ops called on a Structure record");
        if !self.is_full() {
            return;
        }
        let recorded = self.entries.last().is_some_and(|&(b, _)| b == base);
        let start = u32::try_from(self.s3.ops.len()).unwrap_or(u32::MAX);
        if !recorded || start >= START {
            if recorded {
                self.set_flag(RecordFlags::TRUNCATED);
            }
            self.s3.pending_ops.clear();
            return;
        }
        let bits = start | if invalid { TOP } else { 0 } | if va_opt { VA_OPT } else { 0 };
        let s = &mut self.s3;
        s.made.push((base, bits));
        s.ops.append(&mut s.pending_ops);
    }

    /// Records the per-token `space_before` flags that `stringify` used for the
    /// `Stringize` entry just recorded at `base` (WP-3720).
    pub(crate) fn stringize_spaces(&mut self, base: Loc, spaces: impl Iterator<Item = bool>) {
        debug_assert!(self.is_full(), "stringize_spaces called on a Structure record");
        if !self.is_full() {
            return;
        }
        if self.entries.last().is_none_or(|&(b, _)| b != base) {
            return;
        }
        let mut inline = 0u32;
        let mut overflow_start: Option<u32> = None;
        let mut total_toks = 0usize;
        let mut has_any = false;
        for (k, space) in spaces.enumerate() {
            total_toks = k + 1;
            debug_assert!(k > 0 || !space, "first stringized token never has space_before");
            if !space {
                continue;
            }
            has_any = true;
            if let Some(start) = overflow_start {
                let start = start as usize;
                let byte_ix = k >> 3;
                let target_len = start + byte_ix + 1;
                if self.s3.str_space_bits.len() < target_len {
                    self.s3.str_space_bits.resize(target_len, 0);
                }
                self.s3.str_space_bits[start + byte_ix] |= 1u8 << (k & 7);
            } else if k < 31 {
                inline |= 1u32 << k;
            } else {
                let Ok(start) = u32::try_from(self.s3.str_space_bits.len()) else {
                    self.set_flag(RecordFlags::TRUNCATED);
                    return;
                };
                if start >= TOP {
                    self.set_flag(RecordFlags::TRUNCATED);
                    return;
                }
                overflow_start = Some(start);
                self.s3.str_space_bits.extend_from_slice(&inline.to_le_bytes());
                let byte_ix = k >> 3;
                let target_len = start as usize + byte_ix + 1;
                if self.s3.str_space_bits.len() < target_len {
                    self.s3.str_space_bits.resize(target_len, 0);
                }
                self.s3.str_space_bits[start as usize + byte_ix] |= 1u8 << (k & 7);
            }
        }
        if !has_any {
            return;
        }
        let bits = match overflow_start {
            Some(start) => {
                let target_len = start as usize + total_toks.div_ceil(8);
                if self.s3.str_space_bits.len() < target_len {
                    self.s3.str_space_bits.resize(target_len, 0);
                }
                TOP | start
            }
            None => inline,
        };
        debug_assert!(self.s3.str_spaces.last().is_none_or(|&(b, _)| b < base));
        self.s3.str_spaces.push((base, bits));
    }

    // ---- building: reads ----

    /// A condition starts being evaluated: its reads are logged until
    /// [`Self::end_reads`].
    pub(crate) fn begin_reads(&mut self) {
        debug_assert!(self.is_full(), "begin_reads called on a Structure record");
        if !self.is_full() {
            return;
        }
        let next_exp = self.exp_count();
        let s = &mut self.s3;
        s.reads.truncate(s.read.done as usize);
        s.read = ReadState { active: true, next_exp, done: s.read.done, ..ReadState::default() };
    }

    /// The expansions entered since the last read, as `Expanded` reads.
    fn flush_expanded(&mut self) {
        let n = self.exp_count();
        for e in self.s3.read.next_exp..n {
            let x = &self.exps[e as usize];
            let name = self.defs[x.def.index()].def.name;
            let div = self.fold_div(self.shadow.as_deref().map_or(0, |s| read_bits(s.exp(e))));
            let r = Read { at: x.name, name, def: x.def.0, bits: READ_EXPANDED | div | e };
            self.s3.reads.push(r);
        }
        self.s3.read.next_exp = n;
    }

    /// A tested or unexpanded macro name at `at`, bound to `def`.
    pub(crate) fn read(&mut self, kind: DirectiveRead, at: Loc, name: Symbol, def: Option<&Arc<MacroDef>>) {
        debug_assert!(self.is_full(), "read called on a Structure record");
        let div = self.shadow.as_deref_mut().map_or(0, |s| read_bits(std::mem::take(&mut s.next)));
        if !self.is_full() || !self.s3.read.active {
            return;
        }
        let div = self.fold_div(div);
        self.flush_expanded();
        let def = def.map_or(NONE, |d| self.lookup(d).0);
        let bits = match kind {
            DirectiveRead::Left => READ_LEFT | IX_MASK,
            DirectiveRead::Tested => READ_TESTED | IX_MASK,
            DirectiveRead::ExpandedDefined => READ_TESTED | TESTED_FROM_MACRO,
        } | div;
        self.s3.reads.push(Read { at, name, def, bits });
    }

    /// The condition's evaluation ended (`partial`: on an error before the
    /// end of its line). Its reads wait for its row.
    pub(crate) fn end_reads(&mut self, partial: bool) {
        debug_assert!(self.is_full(), "end_reads called on a Structure record");
        if !self.is_full() || !self.s3.read.active {
            return;
        }
        self.flush_expanded();
        let r = &mut self.s3.read;
        r.active = false;
        r.pending = true;
        r.partial = partial;
    }

    pub(super) fn cond_prov_of_raw(&self, c: u32) -> Provenance {
        if c == NONE {
            Provenance::EMPTY
        } else {
            self.s3.cond_prov.get(c as usize).map_or(Provenance::EMPTY, |p| p.aggregate())
        }
    }

    pub(super) fn cond_local_prov_of_raw(&self, c: u32) -> Provenance {
        if c == NONE {
            Provenance::EMPTY
        } else {
            self.s3.cond_prov.get(c as usize).map_or(Provenance::EMPTY, |p| p.local())
        }
    }

    pub(super) fn cur_scope_prov(&self) -> ScopedProv {
        self.s3.scope_state.cur()
    }

    pub(super) fn active_scopes(&self) -> &[(u32, ScopedProv)] {
        &self.s3.scope_state.active
    }

    /// Pushes a provenanced scope frame (`local_prov != EMPTY`) onto the active
    /// scope stack and returns its `ScopeId` (`0` if `local_prov.is_empty()` or
    /// not in `Full` scope).
    pub(crate) fn push_scope(&mut self, local_prov: Provenance) -> u32 {
        if !self.is_full() {
            return SCOPE_NONE;
        }
        self.s3.scope_state.push_scope(local_prov)
    }

    /// Pops scope `id` (from [`Self::push_scope`] or [`Self::push_cond`]).
    pub(crate) fn pop_scope(&mut self, id: u32) {
        if !self.is_full() {
            return;
        }
        self.s3.scope_state.pop_scope(id);
    }

    /// Saves and clears the active-scope stack while preprocessing an isolated
    /// module or header unit (`modules.rs` `begin_unit`).
    pub(crate) fn save_active_scopes(&mut self) -> SavedScopes {
        self.s3.scope_state.unit_depth += 1;
        std::mem::take(&mut self.s3.scope_state.active)
    }

    /// Restores the active-scope stack saved by [`Self::save_active_scopes`]
    /// (`modules.rs` `end_unit`).
    pub(crate) fn restore_active_scopes(&mut self, active: SavedScopes) {
        debug_assert!(self.s3.scope_state.unit_depth > 0);
        self.s3.scope_state.unit_depth = self.s3.scope_state.unit_depth.saturating_sub(1);
        self.s3.scope_state.active = active;
        self.s3.scope_state.prune_if_idle();
    }

    pub(super) fn set_def_scoped(&mut self, d: DefIx, sp: ScopedProv) {
        if sp.has_active_scope(&self.s3.scope_state.active) {
            self.s3.scope_state.def_scoped.insert(d.0, sp);
        } else {
            self.s3.scope_state.def_scoped.remove(&d.0);
        }
    }

    fn eval_def_local_prov(&self, d: DefIx) -> Provenance {
        if let Some(&sp) = self.s3.scope_state.def_scoped.get(&d.0) {
            sp.eval(&self.s3.scope_state.active)
        } else {
            self.defs[d.index()].provenance
        }
    }

    pub(super) fn clear_undef_prov(&mut self, name: Symbol) {
        if let Ok(i) = self.s3.undef_prov.binary_search_by_key(&name, |&(s, _)| s) {
            self.s3.undef_prov.remove(i);
        }
        self.s3.scope_state.undef_scoped.remove(&name);
    }

    pub(super) fn set_undef_prov_scoped(
        &mut self,
        name: Symbol,
        prov: Provenance,
        sp: ScopedProv,
    ) {
        debug_assert_eq!(sp.as_provenance(), prov);
        match self.s3.undef_prov.binary_search_by_key(&name, |&(s, _)| s) {
            Ok(i) if prov.is_empty() => {
                self.s3.undef_prov.remove(i);
            }
            Ok(i) => {
                self.s3.undef_prov[i].1 = prov;
            }
            Err(i) if !prov.is_empty() => {
                self.s3.undef_prov.insert(i, (name, prov));
            }
            Err(_) => {}
        }
        if sp.has_active_scope(&self.s3.scope_state.active) {
            self.s3.scope_state.undef_scoped.insert(name, sp);
        } else {
            self.s3.scope_state.undef_scoped.remove(&name);
        }
    }

    fn undef_prov_of(&self, name: Symbol) -> Provenance {
        match self.s3.undef_prov.binary_search_by_key(&name, |&(s, _)| s) {
            Ok(i) => self.s3.undef_prov[i].1,
            Err(_) => Provenance::EMPTY,
        }
    }

    fn undef_scoped_of(&self, name: Symbol) -> ScopedProv {
        if let Some(&sp) = self.s3.scope_state.undef_scoped.get(&name) {
            sp
        } else {
            ScopedProv::from_always(self.undef_prov_of(name))
        }
    }

    fn eval_undef_local_prov(&self, name: Symbol) -> Provenance {
        if let Some(&sp) = self.s3.scope_state.undef_scoped.get(&name) {
            sp.eval(&self.s3.scope_state.active)
        } else {
            self.undef_prov_of(name)
        }
    }

    pub(super) fn or_skipped_macro_prov_scoped(
        &mut self,
        name: &str,
        prov: Provenance,
        sp: ScopedProv,
    ) {
        debug_assert_eq!(sp.as_provenance(), prov);
        if prov.is_empty() || name.is_empty() {
            return;
        }
        let prev_sp = self.skipped_scoped_of(name);
        let merged_sp = prev_sp.merge(sp, &self.s3.scope_state.active);
        if let Some(p) = self.s3.skipped_macro_prov.get_mut(name) {
            *p |= prov;
        } else {
            self.s3.skipped_macro_prov.insert(name.into(), prov);
        }
        debug_assert_eq!(merged_sp.as_provenance(), self.skipped_macro_prov_of(name));
        if merged_sp.has_active_scope(&self.s3.scope_state.active) {
            if let Some(slot) = self.s3.scope_state.skipped_scoped.get_mut(name) {
                *slot = merged_sp;
            } else {
                self.s3.scope_state.skipped_scoped.insert(name.into(), merged_sp);
            }
        } else {
            self.s3.scope_state.skipped_scoped.remove(name);
        }
    }

    pub(super) fn set_skipped_macro_prov_scoped(
        &mut self,
        name: &str,
        prov: Provenance,
        sp: ScopedProv,
    ) {
        debug_assert_eq!(sp.as_provenance(), prov);
        if prov.is_empty() {
            self.s3.skipped_macro_prov.remove(name);
            self.s3.scope_state.skipped_scoped.remove(name);
            return;
        }
        if let Some(p) = self.s3.skipped_macro_prov.get_mut(name) {
            *p = prov;
        } else if !name.is_empty() {
            self.s3.skipped_macro_prov.insert(name.into(), prov);
        }
        if sp.has_active_scope(&self.s3.scope_state.active) {
            if let Some(slot) = self.s3.scope_state.skipped_scoped.get_mut(name) {
                *slot = sp;
            } else if !name.is_empty() {
                self.s3.scope_state.skipped_scoped.insert(name.into(), sp);
            }
        } else {
            self.s3.scope_state.skipped_scoped.remove(name);
        }
    }

    pub(super) fn clear_skipped_macro_prov(&mut self, name: &str) {
        if !self.s3.skipped_macro_prov.is_empty() {
            self.s3.skipped_macro_prov.remove(name);
        }
        if !self.s3.scope_state.skipped_scoped.is_empty() {
            self.s3.scope_state.skipped_scoped.remove(name);
        }
    }

    pub(super) fn skipped_macro_prov_of(&self, name: &str) -> Provenance {
        if self.s3.skipped_macro_prov.is_empty() {
            return Provenance::EMPTY;
        }
        self.s3.skipped_macro_prov.get(name).copied().unwrap_or(Provenance::EMPTY)
    }

    pub(super) fn skipped_scoped_of(&self, name: &str) -> ScopedProv {
        if let Some(&sp) = self.s3.scope_state.skipped_scoped.get(name) {
            sp
        } else {
            ScopedProv::from_always(self.skipped_macro_prov_of(name))
        }
    }

    fn eval_skipped_local_prov(&self, name: &str) -> Provenance {
        if let Some(&sp) = self.s3.scope_state.skipped_scoped.get(name) {
            sp.eval(&self.s3.scope_state.active)
        } else {
            self.skipped_macro_prov_of(name)
        }
    }

    /// Saves the current undefined / skipped-directive provenance of `name`
    /// onto its `push_macro` provenance stack (MED-2, HIGH-B, WP-3963,
    /// WP-5182).
    pub(crate) fn push_macro_prov(
        &mut self,
        name: Symbol,
        interner: &Interner,
        base_prov: Provenance,
        enclosing_cond: u32,
    ) {
        if !self.is_full() {
            return;
        }
        let ctx = base_prov | self.cond_prov_of_raw(enclosing_cond);
        let cur = self.s3.scope_state.cur();
        debug_assert_eq!(cur.as_provenance(), ctx);
        let name_str = interner.as_str(name);
        let u = self.undef_prov_of(name) | ctx;
        let s = self.skipped_macro_prov_of(name_str) | ctx;
        let u_sp = self.undef_scoped_of(name).merge(cur, &self.s3.scope_state.active);
        let s_sp = self.skipped_scoped_of(name_str).merge(cur, &self.s3.scope_state.active);
        debug_assert_eq!(u_sp.as_provenance(), u);
        debug_assert_eq!(s_sp.as_provenance(), s);
        self.s3.push_prov.entry(name).or_default().push((u, s));
        // Maintain the suffix invariant: `push_scoped[name]` mirrors the top
        // frames of `push_prov[name]` whenever any active scope is open or an
        // existing suffix is already tracked; frames below it have no active
        // scopes and fall back to `ScopedProv::from_always` on pop.
        if !self.s3.scope_state.active.is_empty()
            || self.s3.scope_state.push_scoped.contains_key(&name)
        {
            self.s3.scope_state.push_scoped.entry(name).or_default().push((u_sp, s_sp));
        }
    }

    pub(super) fn pop_macro_prov(
        &mut self,
        name: Symbol,
    ) -> (Provenance, Provenance, ScopedProv, ScopedProv) {
        let Some(v) = self.s3.push_prov.get_mut(&name) else {
            return (Provenance::EMPTY, Provenance::EMPTY, ScopedProv::EMPTY, ScopedProv::EMPTY);
        };
        let (u, s) = v.pop().unwrap_or((Provenance::EMPTY, Provenance::EMPTY));
        if v.is_empty() {
            self.s3.push_prov.remove(&name);
        }
        let (u_sp, s_sp) = match self.s3.scope_state.push_scoped.get_mut(&name) {
            Some(sv) => {
                let top = sv
                    .pop()
                    .unwrap_or((ScopedProv::from_always(u), ScopedProv::from_always(s)));
                if sv.is_empty() {
                    self.s3.scope_state.push_scoped.remove(&name);
                }
                top
            }
            None => (ScopedProv::from_always(u), ScopedProv::from_always(s)),
        };
        (u, s, u_sp, s_sp)
    }

    pub(super) fn record_once_prov(&mut self, file: FileId, prov: Provenance) {
        if prov.is_empty() {
            return;
        }
        *self.s3.once_prov.entry(file).or_insert(Provenance::EMPTY) |= prov;
    }

    pub(super) fn once_prov_of(&self, file: FileId) -> Provenance {
        if self.s3.once_prov.is_empty() {
            return Provenance::EMPTY;
        }
        self.s3.once_prov.get(&file).copied().unwrap_or(Provenance::EMPTY)
    }

    /// Conditional row `c` was pushed with `outcome`: it takes the pending
    /// reads if it was evaluated; `prev` is the previous row of the same
    /// conditional (`NONE` for openers / stray directives); `outer` is the row
    /// whose group holds an opener (`NONE`); `base_prov` is the current file
    /// frame's inherited provenance (WP-3971). When `push_scope` is true and
    /// the row has non-empty local provenance, pushes a new active scope and
    /// returns its `ScopeId` (`0` otherwise; WP-5182).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn attach_cond(
        &mut self,
        c: u32,
        kind: CondKind,
        outcome: CondOutcome,
        prev: u32,
        outer: u32,
        base_prov: Provenance,
        push_scope: bool,
        interner: &Interner,
    ) -> u32 {
        let enc = if kind.is_opener() {
            outer
        } else {
            match self.conds.get(c as usize).and_then(super::Conditional::opener) {
                Some(o) => self.s3.enclosing.get(o.index()).copied().unwrap_or(NONE),
                None => NONE,
            }
        };
        if c != NONE {
            self.s3.enclosing.push(enc);
        }
        if !self.is_full() {
            return SCOPE_NONE;
        }
        let mut reads_prov = Provenance::EMPTY;
        let mut reads_local_prov = Provenance::EMPTY;
        let r = self.s3.read;
        if r.pending || r.active {
            let evaluated = matches!(outcome, CondOutcome::Taken | CondOutcome::NotTaken)
                && !matches!(kind, CondKind::Else | CondKind::Endif);
            let n = u32::try_from(self.s3.reads.len()).unwrap_or(u32::MAX);
            if evaluated {
                for rd in &self.s3.reads[r.done as usize..] {
                    if let Some(d) = rd.def() {
                        reads_prov |= self.defs[d.index()].provenance;
                        reads_local_prov |= self.eval_def_local_prov(d);
                    } else {
                        reads_prov |= self.undef_prov_of(rd.name);
                        reads_local_prov |= self.eval_undef_local_prov(rd.name);
                    }
                    if !self.s3.skipped_macro_prov.is_empty() {
                        let name_str = interner.as_str(rd.name);
                        reads_prov |= self.skipped_macro_prov_of(name_str);
                        reads_local_prov |= self.eval_skipped_local_prov(name_str);
                    }
                }
            }
            if let Some(sh) = self.shadow.as_deref_mut() {
                sh.row_div = evaluated
                    && self.s3.reads.get(r.done as usize..).is_some_and(|l| {
                        l.iter().any(|x| x.bits & super::shadow::READ_DIVERGES != 0)
                    });
            }
            if c != NONE && evaluated && n < TOP && (n > r.done || r.partial) {
                self.s3.read_index.reset();
                self.s3.dir_reads.push((c, r.done | if r.partial { TOP } else { 0 }));
                self.s3.read.done = n;
            } else {
                if c != NONE && evaluated && n >= TOP {
                    self.set_flag(RecordFlags::TRUNCATED);
                }
                self.s3.reads.truncate(r.done as usize);
            }
            self.s3.read.pending = false;
            self.s3.read.active = false;
            self.s3.read.partial = false;
        }
        if c != NONE {
            let (cond_prov, local_prov) = if kind == CondKind::Endif {
                (CondProv::EMPTY, Provenance::EMPTY)
            } else {
                let ambient = base_prov | self.cond_prov_of_raw(enc);
                let prev_local = if kind.is_opener() || outcome == CondOutcome::Dead {
                    Provenance::EMPTY
                } else {
                    self.cond_local_prov_of_raw(prev)
                };
                let local = prev_local | reads_local_prov;
                let cp = CondProv::new(local, ambient);
                let prev_agg = if kind.is_opener() {
                    Provenance::EMPTY
                } else {
                    self.cond_prov_of_raw(prev)
                };
                debug_assert_eq!(
                    cp.aggregate(),
                    ambient | prev_agg | reads_prov,
                    "ambient | local must equal aggregate cond provenance"
                );
                (cp, local)
            };
            self.s3.cond_prov.push(cond_prov);
            if push_scope {
                return self.s3.scope_state.push_scope(local_prov);
            }
        }
        SCOPE_NONE
    }

    /// Inclusion row `i` finished: records an `Expanded` read for every
    /// expansion entered since `exp0` (its operand and any `#embed`
    /// parameters, in entry order), merges expanded macros' provenance into
    /// `incs[i].provenance`, and returns the local provenance of those
    /// expansions relative to the current active scope (WP-5182). Zero cost
    /// when recording is in [`crate::PpRecordScope::Structure`] or no
    /// expansion was entered.
    pub(crate) fn attach_inc_reads(
        &mut self,
        i: u32,
        exp0: u32,
        interner: &Interner,
    ) -> Provenance {
        let mut exp_local_prov = Provenance::EMPTY;
        if i != NONE {
            if self.is_full() && exp0 != NONE {
                let n_exp = self.exp_count();
                let mut exp_prov = Provenance::EMPTY;
                for e in exp0..n_exp {
                    let def_ix = self.exps[e as usize].def;
                    let def = &self.defs[def_ix.index()];
                    exp_prov |= def.provenance;
                    exp_local_prov |= self.eval_def_local_prov(def_ix);
                    if !self.s3.skipped_macro_prov.is_empty() {
                        let name_str = interner.as_str(def.def.name);
                        exp_prov |= self.skipped_macro_prov_of(name_str);
                        exp_local_prov |= self.eval_skipped_local_prov(name_str);
                    }
                }
                let mut import_once = None;
                if let Some(inc) = self.incs.get_mut(i as usize) {
                    inc.provenance |= exp_prov;
                    if inc.kind == super::IncKind::Import
                        && matches!(
                            inc.outcome,
                            super::IncOutcome::Entered { .. } | super::IncOutcome::SkippedOnce
                        )
                        && let Some(file) = inc.file
                    {
                        import_once = Some((file, inc.provenance));
                    }
                }
                if let Some((file, prov)) = import_once {
                    self.record_once_prov(file, prov);
                }
            }
            self.attach_exp_reads(OWNER_INC | i, exp0);
        }
        exp_local_prov
    }

    /// Line directive row `ix` finished: records an `Expanded` read for every
    /// expansion entered since `exp0` (its operands, in entry order; WP-3893).
    /// Zero cost when recording is in [`crate::PpRecordScope::Structure`] or
    /// no expansion was entered.
    pub(crate) fn attach_line_reads(&mut self, ix: u32, exp0: u32) {
        if ix != NONE {
            self.attach_exp_reads(OWNER_LINE | ix, exp0);
        }
    }

    fn attach_exp_reads(&mut self, owner_key: u32, exp0: u32) {
        if !self.is_full() || exp0 == NONE {
            return;
        }
        let n_exp = self.exp_count();
        if exp0 >= n_exp {
            return;
        }
        let start = self.s3.read.done;
        let count = (n_exp - exp0) as usize;
        if start >= TOP || (start as usize).saturating_add(count) >= TOP as usize {
            self.set_flag(RecordFlags::TRUNCATED);
            return;
        }
        let in_prog = if self.s3.read.active || self.s3.read.pending {
            Some(self.s3.reads.split_off(start as usize))
        } else {
            debug_assert_eq!(self.s3.reads.len(), start as usize);
            None
        };
        for e in exp0..n_exp {
            let x = &self.exps[e as usize];
            let name = self.defs[x.def.index()].def.name;
            let div = self.fold_div(self.shadow.as_deref().map_or(0, |s| read_bits(s.exp(e))));
            let r = Read { at: x.name, name, def: x.def.0, bits: READ_EXPANDED | div | e };
            self.s3.reads.push(r);
        }
        let done = self.s3.reads.len() as u32;
        self.s3.read_index.reset();
        self.s3.dir_reads.push((owner_key, start));
        self.s3.read.done = done;
        if in_prog.is_none() {
            self.s3.read.next_exp = n_exp;
        } else if let Some(saved) = in_prog {
            self.s3.reads.extend_from_slice(&saved);
        }
        self.s3.has_non_cond_reads = true;
    }

    // ---- building: stack-event scratch read buffer (WP-3894) ----

    /// Begins an outermost macro expansion or `#pragma push_macro`/`pop_macro`
    /// operand scope: records `exp_count()` as the base for on-demand `Expanded`
    /// reads and resets the `Left`-only scratch buffer and shared prefix cursor.
    pub(crate) fn scratch_begin(&mut self) {
        if !self.is_full() {
            return;
        }
        let e0 = self.exp_count();
        let s = &mut self.s3;
        s.scratch_active = true;
        s.scratch_exp0 = e0;
        s.scratch_flushed_exp = e0;
        s.scratch_flushed_left = 0;
        s.scratch_span = None;
        s.scratch_left.clear();
        s.scratch_overflow = false;
    }

    /// Records an unbound identifier (or uninvoked function-like macro with
    /// `def`) in the per-outermost-expansion `Left`-only scratch buffer,
    /// stamped with the current expansion count to preserve exact entry order.
    pub(crate) fn scratch_left(&mut self, at: Loc, name: Symbol, def: Option<&Arc<MacroDef>>) {
        if !self.is_full() || !self.s3.scratch_active || self.s3.scratch_overflow {
            return;
        }
        let exp_now = self.exp_count();
        debug_assert!(exp_now >= self.s3.scratch_exp0);
        let total = (exp_now - self.s3.scratch_exp0) as usize + self.s3.scratch_left.len();
        if total >= STACK_READ_LIMIT {
            self.s3.scratch_overflow = true;
            return;
        }
        let def = def.map_or(NONE, |d| self.lookup(d).0);
        let bits = READ_LEFT | IX_MASK | self.stack_div();
        self.s3.scratch_left.push((exp_now, Read { at, name, def, bits }));
    }

    /// Clears the scratch read buffer (retaining capacity) when an outermost
    /// macro expansion or `#pragma push_macro`/`pop_macro` scope ends.
    pub(crate) fn scratch_clear(&mut self) {
        let s = &mut self.s3;
        s.scratch_active = false;
        s.scratch_flushed_left = 0;
        s.scratch_span = None;
        s.scratch_left.clear();
        s.scratch_overflow = false;
    }

    // ---- building: queries ----

    /// A query builtin starts: nothing of an earlier one is pending.
    pub(crate) fn query_begin(&mut self) {
        debug_assert!(self.is_full(), "query_begin called on a Structure record");
        if !self.is_full() {
            return;
        }
        let end = self.s3.queries_text_end();
        self.s3.query_text.truncate(end);
        self.s3.query = Some(PendingQuery::default());
    }

    /// The query's operand text and its file range.
    pub(crate) fn query_operand(&mut self, text: &str, name: Span) {
        debug_assert!(self.is_full(), "query_operand called on a Structure record");
        if !self.is_full() {
            return;
        }
        let end = self.s3.queries_text_end();
        self.s3.query_text.truncate(end);
        self.s3.query_text.push_str(text);
        // A query in the operand (expanded first) took the pending one.
        self.s3.query.get_or_insert_with(PendingQuery::default).name = name;
    }

    /// `__has_include`: what the lookup found; `from_macro`: the name came
    /// from macro expansion.
    pub(crate) fn query_file(
        &mut self,
        file: Option<FileId>,
        lookup: Option<u32>,
        from_macro: bool,
    ) {
        debug_assert!(self.is_full(), "query_file called on a Structure record");
        if !self.is_full() {
            return;
        }
        let q = self.s3.query.get_or_insert_with(PendingQuery::default);
        q.file = file;
        q.lookup = lookup;
        q.from_macro = from_macro;
    }

    /// The pending query's builtin was entered as expansion `e` with
    /// `value` (no row when it was not entered).
    pub(crate) fn query_end(&mut self, e: u32, value: u32) {
        debug_assert!(self.is_full(), "query_end called on a Structure record");
        if !self.is_full() {
            return;
        }
        let Some(q) = self.s3.query.take() else { return };
        let nexps = self.exps.len();
        let s = &mut self.s3;
        if e == NONE || e as usize >= nexps {
            let end = s.queries_text_end();
            s.query_text.truncate(end);
            return;
        }
        let Ok(text) = u32::try_from(s.query_text.len()) else { return };
        let lookup =
            q.lookup.map_or(NONE & !TOP, |l| l & !TOP) | if q.from_macro { TOP } else { 0 };
        s.queries.push(QueryRow { exp: e, value, text, name: q.name, file: q.file, lookup });
    }

    // ---- building: push/pop ----

    /// A `push_macro` (`pop`: `pop_macro`; `matched`: something was
    /// pushed) of `name` at `at` (in the `_Pragma` expansion `exp`), with
    /// the definition saved or restored and the one replaced.
    pub(crate) fn stack_event(
        &mut self,
        at: Loc,
        name: Symbol,
        kind: StackKind,
        def: Option<&Arc<MacroDef>>,
        replaced: Option<&Arc<MacroDef>>,
        exp: u32,
    ) {
        debug_assert!(self.is_full(), "stack_event called on a Structure record");
        if !self.is_full() {
            return;
        }
        let Ok(idx) = u32::try_from(self.s3.stack.len()) else {
            self.set_flag(RecordFlags::TRUNCATED);
            return;
        };
        if idx >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return;
        }
        let def = def.map(|d| self.lookup(d));
        let replaced = replaced.map(|d| self.lookup(d));
        let push = match kind {
            StackKind::Push => {
                self.s3.push_stacks.entry(name).or_default().push(idx);
                NONE
            }
            StackKind::Pop => {
                let p = if let Some(v) = self.s3.push_stacks.get_mut(&name) {
                    let top = v.pop();
                    if v.is_empty() {
                        self.s3.push_stacks.remove(&name);
                    }
                    top
                } else {
                    None
                };
                p.unwrap_or(NONE)
            }
            StackKind::PopUnmatched => NONE,
        };
        let incomplete = self.flush_stack_reads(idx);
        let k = match kind {
            StackKind::Push => 0,
            StackKind::Pop => 1,
            StackKind::PopUnmatched => 2,
        };
        let e = if (exp as usize) < self.exps.len() { exp } else { IX_MASK };
        let inc_bit = if incomplete { STACK_READS_INCOMPLETE } else { 0 };
        self.condition_reach.take();
        self.s3.stack.push(StackEvent {
            at,
            name,
            def: ix(def),
            replaced: ix(replaced),
            exp: e | (k << 30) | inc_bit,
            push,
        });
    }

    /// The divergence bits of a stack event's read: shadow preprocessing
    /// does not follow them yet, so with it on each is `Indirect`.
    fn stack_div(&self) -> u32 {
        if self.shadow.is_some() { super::shadow::READ_DIVERGES } else { 0 }
    }

    /// Flushes any unflushed reads in the current outermost expansion into the
    /// shared prefix span of `stack_reads_pool` for stack event `idx`, returning
    /// `true` when the event's reads are incomplete (fail-closed, zero copies).
    fn flush_stack_reads(&mut self, idx: u32) -> bool {
        let exp_now = self.exp_count();
        let left_now = self.s3.scratch_left.len();
        let total_reads = if self.s3.scratch_active {
            debug_assert!(exp_now >= self.s3.scratch_exp0);
            (exp_now - self.s3.scratch_exp0) as usize + left_now
        } else {
            0
        };
        if self.s3.scratch_overflow || total_reads > STACK_READ_LIMIT {
            // Once over the per-outermost-expansion cap, mark incomplete and skip
            // copying/appending reads so memory stays O(events).
            self.s3.scratch_overflow = true;
            return true;
        }
        if total_reads == 0 {
            return false;
        }
        let delta_exp = (exp_now - self.s3.scratch_flushed_exp) as usize;
        let delta_left = left_now - self.s3.scratch_flushed_left;
        let delta = delta_exp + delta_left;
        let pool_len = self.s3.stack_reads_pool.len();
        if pool_len.saturating_add(delta) > u32::MAX as usize {
            self.set_flag(RecordFlags::TRUNCATED);
            return true;
        }
        let span_start = match self.s3.scratch_span {
            Some((s, e)) => {
                debug_assert_eq!(e as usize, pool_len);
                s
            }
            None => pool_len as u32,
        };
        if delta > 1 {
            self.s3.stack_reads_pool.reserve(delta);
        }
        let div = self.stack_div();
        let mut cur_exp = self.s3.scratch_flushed_exp;
        for j in self.s3.scratch_flushed_left..left_now {
            let (left_exp, left_read) = self.s3.scratch_left[j];
            while cur_exp < left_exp {
                let x = &self.exps[cur_exp as usize];
                let name = self.defs[x.def.index()].def.name;
                self.s3.stack_reads_pool.push(Read {
                    at: x.name,
                    name,
                    def: x.def.0,
                    bits: READ_EXPANDED | div | cur_exp,
                });
                cur_exp += 1;
            }
            self.s3.stack_reads_pool.push(left_read);
        }
        while cur_exp < exp_now {
            let x = &self.exps[cur_exp as usize];
            let name = self.defs[x.def.index()].def.name;
            self.s3.stack_reads_pool.push(Read {
                at: x.name,
                name,
                def: x.def.0,
                bits: READ_EXPANDED | div | cur_exp,
            });
            cur_exp += 1;
        }
        let span_end = self.s3.stack_reads_pool.len() as u32;
        self.s3.scratch_flushed_exp = exp_now;
        self.s3.scratch_flushed_left = left_now;
        self.s3.scratch_span = Some((span_start, span_end));
        self.s3.stack_read_ranges.push((idx, span_start, span_end));
        false
    }

    // ---- reading: made tokens ----

    /// The made token at `loc`: a location in a `Paste`, `Stringize`,
    /// `Builtin`, `PragmaText`, `HeaderName` or `InvalidPaste` entry (the
    /// ones [`Origin::Made`] describes), with its operands. `None` for any
    /// other location (follow [`Origin::Arg`]'s `from` to reach the token a
    /// substituted argument came from). O(log n).
    pub fn made(&self, sm: &SourceManager, loc: Loc) -> Option<Made<'_>> {
        let Origin::Made { exp, kind, from, body } = self.origin(sm, loc) else { return None };
        let base = sm.entry_bounds(loc)?.0;
        let mut m = Made {
            base,
            exp,
            kind,
            from,
            body,
            operands: &[],
            arg: None,
            va_opt: false,
            invalid: false,
        };
        if let Ok(i) = self.s3.made.binary_search_by_key(&base, |&(b, _)| b) {
            let bits = self.s3.made[i].1;
            let lo = (bits & START) as usize;
            let hi = self.s3.made.get(i + 1).map_or(self.s3.ops.len(), |n| (n.1 & START) as usize);
            m.operands = &self.s3.ops[lo..hi];
            m.invalid = bits & TOP != 0;
            m.va_opt = bits & VA_OPT != 0;
        } else if kind == MadeKind::Stringize
            && let (Some(e), Some((_, j))) = (exp, body)
        {
            let def = &self.defs[self.exps[e.index()].def.index()].def;
            m.arg = def
                .body
                .get(j as usize)
                .and_then(crate::tok::PpTok::ident)
                .and_then(|s| def.param_index(s))
                .and_then(|p| u32::try_from(p).ok());
        }
        Some(m)
    }

    /// For an [`MadeKind::InvalidPaste`] entry's location `loc` (the caret
    /// location of `DiagId::pp_paste_invalid_token`, or any location within
    /// its two-byte `##` entry), returns the paired invalid [`MadeKind::Paste`]
    /// row (`kind == MadeKind::Paste`, `invalid == true`) that records the
    /// operands of that paste (spec/pp.md "Preprocessing record", WP-5496).
    ///
    /// Derived in O(log n) from entry order with no additional stored fields:
    /// the preprocessor records the `InvalidPaste` entry and its paired
    /// `Paste` entry back-to-back within the same expansion before leaving the
    /// paste loop.
    ///
    /// Returns `None` for any non-`InvalidPaste` location (file locations,
    /// valid `Paste` rows, `Stringize`, `Origin::Arg`, `Loc::INVALID`), on a
    /// [`crate::PpRecordScope::Structure`] record, or if the paired invalid
    /// `Paste` row was not recorded (e.g. location-space exhaustion or
    /// truncation).
    pub fn invalid_paste_row(&self, sm: &SourceManager, loc: Loc) -> Option<Made<'_>> {
        // Fast path: a Structure record stores no entries.
        if !self.is_full() {
            return None;
        }
        let base = sm.entry_bounds(loc)?.0;
        let idx = self.entries.binary_search_by_key(&base, |&(b, _)| b).ok()?;
        let v = self.entries[idx].1;
        if EntryKind::from_bits(v >> 28) != EntryKind::InvalidPaste {
            return None;
        }
        let &(next_base, next_v) = self.entries.get(idx + 1)?;
        // Next-entry `EntryKind::Paste` and `m.kind == MadeKind::Paste` below imply each other.
        if EntryKind::from_bits(next_v >> 28) != EntryKind::Paste
            || (next_v & IX_MASK) != (v & IX_MASK)
        {
            return None;
        }
        let m = self.made(sm, next_base)?;
        (m.kind == MadeKind::Paste && m.invalid).then_some(m)
    }

    /// The base of every made entry, in order (each answers
    /// [`Self::made`]).
    pub fn mades(&self) -> impl Iterator<Item = Loc> + '_ {
        self.entries.iter().filter(|&&(_, v)| is_made(v)).map(|&(b, _)| b)
    }

    /// The made entries of expansion `e`, in order (a scan).
    pub fn mades_of(&self, e: ExpIx) -> impl Iterator<Item = Loc> + '_ {
        self.entries
            .iter()
            .filter(move |&&(_, v)| is_made(v) && v & IX_MASK == e.0)
            .map(|&(b, _)| b)
    }

    /// The spelling of the made token at `loc` (its whole entry).
    pub fn made_text<'s>(&self, sm: &'s SourceManager, loc: Loc) -> Option<&'s str> {
        let (lo, hi) = sm.entry_bounds(loc)?;
        let sp = sm.spelling_loc(lo);
        sm.span_text(Span::new(sp, sp.with_offset(hi.to_raw() - lo.to_raw())))
    }

    /// The scratch buffer the made token at `loc` is spelled in. Within a
    /// translation unit, two made tokens have the same text exactly when
    /// they have the same buffer. `None` for a token not spelled in scratch
    /// space (a failed paste's left operand, an `InvalidPaste` `##`).
    pub fn made_buffer(&self, sm: &SourceManager, loc: Loc) -> Option<FileId> {
        let sp = sm.spelling_loc(loc);
        if !sm.is_written_in_scratch_space(sp) {
            return None;
        }
        sm.offset_of(sp).map(|(f, _)| f)
    }

    /// For a stringize made token's own location `loc` (`#x` or
    /// `#__VA_OPT__( )`), yields the tokens the stringizer saw, in order, each
    /// paired with whether the stringizer emitted a single space before it
    /// (WP-3720, [cpp.stringize]/2).
    ///
    /// As for [`PpRecord::made`], `loc` must be the made token's own location:
    /// when a stringized literal is forwarded through another macro's argument
    /// (`#define F(x) x`, `F(S(a b))`), follow [`Origin::Arg`] first.
    ///
    /// The first token's flag is always `false` (leading white space is
    /// deleted). For each subsequent token, the flag is the exact decision the
    /// stringizer made (`TokFlags::LEADING_SPACE || TokFlags::START_OF_LINE` on
    /// that token at stringize time).
    ///
    /// To rebuild the string literal bytes from the yielded `(tok_loc,
    /// space_before)` pairs:
    /// - emit `' '` before each token with `space_before == true`;
    /// - use each token's cleaned spelling (`kiln_lex::spelling`), not its raw
    ///   source slice (so `S(ab\<newline>cd e)` gives `"abcd e"`);
    /// - for string, char, and raw-string literal tokens, apply stringizer
    ///   escaping (`\` and `"` get a leading `\`, and each `\n`, `\r`, `\r\n`,
    ///   or `\n\r` becomes `\n`);
    /// - drop an odd trailing `\` before the closing `"` (`S(a \)` gives
    ///   `"a "`, with a warning).
    ///
    /// Returns `Some` with an empty iterator for an empty stringized argument
    /// (e.g. `S()`, `S(   )`, an omitted variadic argument, or `#__VA_OPT__( )`
    /// with empty `__VA_ARGS__`). Returns `None` for any non-stringize
    /// location (file, non-`Stringize` made token, un-unwrapped
    /// [`Origin::Arg`], invalid location, or any location on a
    /// [`crate::PpRecordScope::Structure`] record). O(log n) to locate the
    /// entry, O(1) per token.
    pub fn stringized_tokens(
        &self,
        sm: &SourceManager,
        loc: Loc,
    ) -> Option<impl ExactSizeIterator<Item = (Loc, bool)> + DoubleEndedIterator + '_> {
        let m = self.made(sm, loc)?;
        if m.kind != MadeKind::Stringize {
            return None;
        }
        let toks: &[Loc] = if m.va_opt {
            m.operands
        } else {
            let e = m.exp?;
            let a = m.arg? as usize;
            self.args(e).nth(a).map_or(&[], |arg| arg.toks)
        };
        let (inline, overflow): (u32, &[u8]) =
            match self.s3.str_spaces.binary_search_by_key(&m.base, |&(b, _)| b) {
                Ok(i) => {
                    let bits = self.s3.str_spaces[i].1;
                    if bits & TOP != 0 {
                        let lo = (bits & !TOP) as usize;
                        let hi = self.s3.str_spaces[i + 1..]
                            .iter()
                            .find_map(|&(_, b)| (b & TOP != 0).then_some((b & !TOP) as usize))
                            .unwrap_or(self.s3.str_space_bits.len());
                        (0, self.s3.str_space_bits.get(lo..hi).unwrap_or(&[]))
                    } else {
                        (bits, &[])
                    }
                }
                Err(_) => (0, &[]),
            };
        Some(toks.iter().enumerate().map(move |(k, &tok_loc)| {
            let space_before = if overflow.is_empty() {
                k < 31 && (inline & (1u32 << k)) != 0
            } else {
                overflow.get(k >> 3).is_some_and(|&b| b & (1u8 << (k & 7)) != 0)
            };
            (tok_loc, space_before)
        }))
    }

    // ---- reading: directive reads ----

    fn read_slot(&self, owner: ReadOwner) -> Option<usize> {
        let key = match owner {
            ReadOwner::Cond(c) => OWNER_COND | c.0,
            ReadOwner::Inc(i) => {
                if !self.s3.has_non_cond_reads {
                    return None;
                }
                OWNER_INC | i.0
            }
            ReadOwner::Line(l) => {
                if !self.s3.has_non_cond_reads || l > OWNER_IX {
                    return None;
                }
                OWNER_LINE | l
            }
            ReadOwner::Stack(_) => return None,
        };
        if !self.s3.has_non_cond_reads {
            return self.s3.dir_reads.binary_search_by_key(&key, |&(x, _)| x).ok();
        }
        let ix = self.s3.read_index.get(self.s3.dir_reads.len(), || {
            let mut v = Vec::with_capacity(self.s3.dir_reads.len());
            for tag in [OWNER_COND, OWNER_INC, OWNER_LINE] {
                for (pos, &(k, _)) in self.s3.dir_reads.iter().enumerate() {
                    if k & OWNER_KIND == tag {
                        v.push((k, pos as u32));
                    }
                }
            }
            v
        });
        let found = ix.binary_search_by_key(&key, |&(k, _)| k).ok()?;
        Some(ix[found].1 as usize)
    }

    /// The reads of conditional, inclusion, `#line` / line-marker, or
    /// `push_macro`/`pop_macro` row `owner`, in entry order.
    ///
    /// - [`ReadOwner::Cond`]: `Tested`, `Expanded`, and `Left` reads of its
    ///   evaluated condition; empty for unevaluated rows (`NotEvaluated`,
    ///   `Dead`, `#else`, `#endif`) and for a condition that read nothing.
    /// - [`ReadOwner::Inc`]: `Expanded` reads for every macro expansion
    ///   entered while its operand (and any `#embed` parameters) was expanded,
    ///   in entry order — including skipped (`SkippedGuard`, `SkippedOnce`)
    ///   and malformed rows; empty for plain non-computed directives.
    /// - [`ReadOwner::Line`]: `Expanded` reads for every macro expansion
    ///   entered while a live `#line` or GNU line marker's operands were lexed
    ///   (WP-3893); empty for literal `#line` / line markers.
    /// - [`ReadOwner::Stack`]: `Expanded` and `Left` reads of a
    ///   `push_macro`/`pop_macro` event's own operand tokens and, if produced
    ///   inside a macro expansion, every expansion and unbound / uninvoked
    ///   function-like identifier lookup since the enclosing outermost
    ///   expansion started up to and including the `_Pragma` (WP-3894); empty
    ///   for a plain `#pragma push_macro("M")` and for an event marked
    ///   [`StackEvent::reads_incomplete`]. Check
    ///   [`StackEvent::reads_incomplete`] (and [`PpRecord::incomplete`]) for
    ///   fail-closed handling.
    ///
    /// Always empty on a [`crate::PpRecordScope::Structure`] record.
    pub fn reads(&self, owner: impl Into<ReadOwner>) -> &[Read] {
        let owner = owner.into();
        if let ReadOwner::Stack(s) = owner {
            let Ok(i) = self.s3.stack_read_ranges.binary_search_by_key(&s, |&(ix, _, _)| ix) else {
                return &[];
            };
            let (_, lo, hi) = self.s3.stack_read_ranges[i];
            return &self.s3.stack_reads_pool[lo as usize..hi as usize];
        }
        let Some(i) = self.read_slot(owner) else { return &[] };
        let lo = (self.s3.dir_reads[i].1 & !TOP) as usize;
        let hi = self
            .s3
            .dir_reads
            .get(i + 1)
            .map_or(self.s3.read.done as usize, |n| (n.1 & !TOP) as usize);
        &self.s3.reads[lo..hi]
    }

    /// The evaluation of `c`'s condition stopped on an error before the end
    /// of its line: its reads are the ones made up to the error.
    pub fn reads_partial(&self, c: CondIx) -> bool {
        self.read_slot(ReadOwner::Cond(c)).is_some_and(|i| self.s3.dir_reads[i].1 & TOP != 0)
    }

    /// The directive whose group holds conditional row `c`'s conditional,
    /// in the same instance (`None`: at the top level of its file).
    pub fn enclosing(&self, c: CondIx) -> Option<CondIx> {
        let e = *self.s3.enclosing.get(c.index())?;
        (e != NONE).then_some(CondIx(e))
    }

    /// Aggregate transitive [`Provenance`] (`CMDLINE` / `PREDEFINE`) of
    /// conditional row `c` — the union of [`Self::cond_local_provenance`] and
    /// [`Self::cond_ambient_provenance`] (spec/pp.md "Preprocessing record",
    /// WP-3963, WP-3971, WP-5182). Always [`Provenance::EMPTY`] for `#endif`
    /// rows and on a [`crate::PpRecordScope::Structure`] record.
    pub fn cond_provenance(&self, c: CondIx) -> Provenance {
        self.s3.cond_prov.get(c.index()).map_or(Provenance::EMPTY, |p| p.aggregate())
    }

    /// Local [`Provenance`] (`CMDLINE` / `PREDEFINE`) of conditional row `c`:
    /// provenance from `c`'s own condition reads and earlier branches of the
    /// same `#if`/`#elif`/`#else` chain (transitively through live definitions,
    /// `#undef`s, `push_macro`/`pop_macro`, and skipped `#define`/`#undef`
    /// directives strictly below the lowest common enclosing scope), excluding
    /// provenance inherited solely from the ambient file entry or enclosing
    /// conditional groups (spec/pp.md "Preprocessing record", WP-5182). Always
    /// [`Provenance::EMPTY`] for `#endif`, `Dead`, and stray rows, and on a
    /// [`crate::PpRecordScope::Structure`] record.
    pub fn cond_local_provenance(&self, c: CondIx) -> Provenance {
        self.s3.cond_prov.get(c.index()).map_or(Provenance::EMPTY, |p| p.local())
    }

    /// Ambient [`Provenance`] (`CMDLINE` / `PREDEFINE`) of conditional row `c`:
    /// provenance inherited from `c`'s enclosing conditional groups and file
    /// entry `base_prov`, excluding `c`'s own condition reads and earlier
    /// branches in its chain (spec/pp.md "Preprocessing record", WP-5182).
    /// Always [`Provenance::EMPTY`] for `#endif` rows and on a
    /// [`crate::PpRecordScope::Structure`] record.
    pub fn cond_ambient_provenance(&self, c: CondIx) -> Provenance {
        self.s3.cond_prov.get(c.index()).map_or(Provenance::EMPTY, |p| p.ambient())
    }

    /// The innermost conditional directive whose group holds `loc`, live or
    /// skipped; each instance of a header has its own rows. A macro location
    /// is resolved through its expansion location. `None` outside every
    /// group. O(log n) after a first call builds an index.
    pub fn cond_at(&self, sm: &SourceManager, loc: Loc) -> Option<CondIx> {
        let loc = sm.expansion_loc(loc);
        if !loc.is_valid() {
            return None;
        }
        let ix = self.s3.cond_index.get(self.conds.len(), || {
            let mut v: Vec<(Loc, u32)> = (0..self.conds.len())
                .filter(|&i| {
                    let x = &self.conds[i];
                    x.kind() != CondKind::Endif && x.opener().is_some()
                })
                .map(|i| (self.conds[i].end, i as u32))
                .collect();
            v.sort_unstable();
            v
        });
        let at = ix.partition_point(|&(lo, _)| lo <= loc);
        let mut c = ix.get(at.checked_sub(1)?).map(|&(_, c)| CondIx(c));
        drop(ix);
        // Each step is one conditional further out (bounded by the rows).
        while let Some(x) = c {
            if self.group(sm, x).is_some_and(|g| g.lo <= loc && loc < g.hi) {
                return Some(x);
            }
            c = self.enclosing(x);
        }
        None
    }

    // ---- reading: queries ----

    fn query_at(&self, i: usize) -> Query<'_> {
        let r = self.s3.queries[i];
        let lo = i.checked_sub(1).map_or(0, |j| self.s3.queries[j].text as usize);
        let lookup = r.lookup & !TOP;
        Query {
            exp: ExpIx(r.exp),
            value: r.value,
            operand: self.s3.query_text.get(lo..r.text as usize).unwrap_or(""),
            name: r.name,
            file: r.file,
            lookup: (lookup != NONE & !TOP).then_some(lookup),
            from_macro: r.lookup & TOP != 0,
        }
    }

    /// Every query, in the order of their expansions.
    pub fn queries(&self) -> impl ExactSizeIterator<Item = Query<'_>> + '_ {
        (0..self.s3.queries.len()).map(|i| self.query_at(i))
    }

    /// The query made by expansion `e` (a `__has_include`,
    /// `__has_include_next`, `__has_embed` or feature-query builtin).
    /// O(log n).
    pub fn query(&self, e: ExpIx) -> Option<Query<'_>> {
        let i = self.s3.queries.binary_search_by_key(&e.0, |r| r.exp).ok()?;
        Some(self.query_at(i))
    }

    // ---- reading: push/pop ----

    /// Every `push_macro` and `pop_macro` that named a macro, in order.
    pub fn stack_events(&self) -> &[StackEvent] {
        &self.s3.stack
    }

    /// For the `Pop` at `stack_events()[i]`: the index of the `Push` it
    /// undid (`None`: pushed before recording, or not a `Pop`). O(1) (WP-3893).
    pub fn push_of(&self, i: usize) -> Option<usize> {
        let ev = self.s3.stack.get(i)?;
        if ev.kind() != StackKind::Pop || ev.push == NONE {
            return None;
        }
        Some(ev.push as usize)
    }

    /// Whether `stack_events()[i]`'s enclosing outermost expansion exceeded the
    /// scratch read buffer bound (or the reads table reached its index bound)
    /// before the event fired, making [`Self::reads`] for
    /// [`ReadOwner::Stack`] incomplete (WP-3894).
    pub fn stack_reads_incomplete(&self, i: usize) -> bool {
        self.s3.stack.get(i).is_some_and(StackEvent::reads_incomplete)
    }
}

impl Stage3 {
    fn queries_text_end(&self) -> usize {
        self.queries.last().map_or(0, |r| r.text as usize)
    }
}

/// An entry row's value names a made kind.
fn is_made(v: u32) -> bool {
    EntryKind::from_bits(v >> 28).made().is_some()
}

// ---- the dump ----

impl Dumper<'_, '_> {
    /// A `push_macro`/`pop_macro` event's key: its `_Pragma` expansion's,
    /// or its `#`.
    pub(super) fn stack_key(&self, ev: &StackEvent) -> String {
        match ev.exp() {
            Some(e) => self.exp_keys[e.index()].clone(),
            None => self.file_loc(ev.at),
        }
    }

    fn def_or_undefined(&self, d: Option<DefIx>) -> String {
        d.map_or_else(|| "undefined".to_string(), |d| self.def_key(d))
    }

    /// `push <key> <name> saves <def>|undefined`, `pop <key> <name> restores
    /// <def>|undefined replaces <def>|undefined [push <key>]`, `pop <key>
    /// <name> unmatched`.
    pub(super) fn write_stack(&self, out: &mut String) {
        let r = self.r;
        for (i, ev) in r.stack_events().iter().enumerate() {
            // The predefines' own pushes differ per clang version.
            if self.rec_builtin(ev.at) {
                continue;
            }
            let key = self.stack_key(ev);
            let name = self.interner.as_str(ev.name);
            match ev.kind() {
                StackKind::Push => {
                    let d = self.def_or_undefined(ev.def());
                    let _ = write!(out, "push {key} {name} saves {d}");
                }
                StackKind::Pop => {
                    let d = self.def_or_undefined(ev.def());
                    let old = self.def_or_undefined(ev.replaced());
                    let _ = write!(out, "pop {key} {name} restores {d} replaces {old}");
                    if let Some(j) = r.push_of(i) {
                        let _ = write!(out, " push {}", self.stack_key(&r.stack_events()[j]));
                    }
                }
                StackKind::PopUnmatched => {
                    let _ = write!(out, "pop {key} {name} unmatched");
                }
            }
            self.ctx(out, ev.at);
            out.push('\n');
            let list = r.reads(ReadOwner::Stack(i as u32));
            if !list.is_empty() {
                self.write_read_list(out, &key, Some(ev.at), list);
            }
            if ev.reads_incomplete() {
                let _ = write!(out, "reads {key} incomplete");
                self.ctx(out, ev.at);
                out.push('\n');
            }
        }
    }

    /// `made <origin> <text> = <op> ## <op>... [invalid]` for a paste,
    /// `made <origin> <text> arg <i>` for `#x`, `made <origin> <text> va-opt
    /// <op>...` for `#__VA_OPT__`.
    pub(super) fn write_mades(&self, out: &mut String) {
        let r = self.r;
        for base in r.mades() {
            let Some(m) = r.made(self.sm, base) else { continue };
            if !matches!(m.kind, MadeKind::Paste | MadeKind::Stringize) {
                continue;
            }
            let text = r.made_text(self.sm, base).unwrap_or("?");
            let _ = write!(out, "made {} {text}", self.origin(base));
            if m.kind == MadeKind::Paste {
                out.push_str(" =");
                for (k, &op) in m.operands.iter().enumerate() {
                    if k > 0 {
                        out.push_str(" ##");
                    }
                    let _ = write!(out, " {}", self.loc(op));
                }
                if m.invalid {
                    out.push_str(" invalid");
                }
            } else if m.va_opt {
                out.push_str(" va-opt");
                for &op in m.operands {
                    let _ = write!(out, " {}", self.loc(op));
                }
            } else if let Some(a) = m.arg {
                let _ = write!(out, " arg {a}");
            }
            self.ctx(out, base);
            out.push('\n');
        }
    }

    /// `query <exp> <builtin> <operand> = <value> [name <lo>..<hi>] [macro]
    /// [file <name>] [dir <n>]`.
    pub(super) fn write_queries(&self, out: &mut String) {
        let r = self.r;
        for q in r.queries() {
            let x = r.exp(q.exp);
            if self.rec_builtin(x.name) {
                continue;
            }
            let b = self.interner.as_str(r.def(x.def).def.name);
            let op = if q.operand.is_empty() { "-" } else { q.operand };
            let _ = write!(out, "query {} {b} {op} = {}", self.exp_keys[q.exp.index()], q.value);
            if q.name.is_valid() && !self.sm.is_macro_loc(q.name.lo) {
                let _ =
                    write!(out, " name {}..{}", self.file_loc(q.name.lo), self.file_loc(q.name.hi));
            }
            if q.from_macro {
                out.push_str(" macro");
            }
            if let Some(f) = q.file {
                let n = self.sm.file_name(f);
                let _ = write!(out, " file {}", n.rsplit(['/', '\\']).next().unwrap_or(n));
            }
            if let Some(d) = q.lookup {
                let _ = write!(out, " dir {d}");
            }
            self.ctx(out, x.name);
            out.push('\n');
        }
    }

    fn write_read_list(&self, out: &mut String, key: &str, ctx_loc: Option<Loc>, list: &[Read]) {
        let mut reads: Vec<&Read> = list.iter().collect();
        if self.opts.reads_in_source_order {
            reads.sort_by_key(|rd| self.sm.offset_of(self.sm.expansion_loc(rd.at)));
        }
        for rd in reads {
            let name = self.interner.as_str(rd.name);
            let (k, exp) = match rd.kind() {
                ReadKind::Tested => ("tested", None),
                ReadKind::Expanded(e) => ("expanded", Some(e)),
                ReadKind::Left => ("left", None),
            };
            let d = self.def_or_undefined(rd.def());
            let at = if rd.at.is_valid() { self.loc(rd.at) } else { "-".to_string() };
            let _ = write!(out, "read {key} {k} {name} {d} at {at}");
            if let Some(e) = exp {
                let _ = write!(out, " exp {}", self.exp_keys[e.index()]);
            }
            let div = self.r.divergence(rd);
            if div != super::Divergence::None {
                let _ = write!(out, " div={}", div.name());
            }
            if let Some(loc) = ctx_loc {
                self.ctx(out, loc);
            }
            out.push('\n');
        }
    }

    /// `read <cond> tested|expanded|left <name> <def>|undefined at <loc>
    /// [exp <key>]` per read of row `c`, then `reads <cond> partial`.
    pub(super) fn write_reads(&self, out: &mut String, c: CondIx) {
        let r = self.r;
        let hash = r.cond(c).hash;
        let key = self.file_loc(hash);
        self.write_read_list(out, &key, Some(hash), r.reads(c));
        if r.reads_partial(c) {
            let _ = write!(out, "reads {key} partial");
            self.ctx(out, hash);
            out.push('\n');
        }
    }

    /// `read <inc> expanded <name> <def>|undefined at <loc> exp <key>` per
    /// read of inclusion row `ix`.
    pub(super) fn write_inc_reads(&self, out: &mut String, ix: IncIx, i: usize) {
        let r = self.r;
        let list = r.reads(ix);
        if list.is_empty() {
            return;
        }
        let x = r.inc(ix);
        let key = self.inc_key(i);
        let ctx_loc = x.source.is_file().then_some(x.hash);
        self.write_read_list(out, &key, ctx_loc, list);
    }

    /// `read <line> expanded <name> <def>|undefined at <loc> exp <key>` per
    /// read of `#line` / line-marker row `ix`.
    pub(super) fn write_line_reads(&self, out: &mut String, ix: u32, hash: Loc) {
        let list = self.r.reads(ReadOwner::Line(ix));
        if list.is_empty() {
            return;
        }
        let key = self.file_loc(hash);
        self.write_read_list(out, &key, Some(hash), list);
    }
}

#[cfg(test)]
mod invalid_paste_row_tests {
    use kiln_source::{ExpansionKind, SourceManager, Span};

    use super::*;

    fn mk_exp(sm: &SourceManager, f_loc: Loc, len: u32) -> Loc {
        sm.add_expansion(
            f_loc,
            len,
            Span::new(f_loc, f_loc.with_offset(len)),
            ExpansionKind::Macro { name: Span::new(f_loc, f_loc.with_offset(1)) },
        )
        .expect("expansion entry")
    }

    #[test]
    fn missing_or_mismatched_paired_paste_returns_none() {
        let interner = Interner::new();
        let va_opt = interner.intern("__VA_OPT__");
        let sm = SourceManager::new();
        let fid = sm.add_virtual("t.cpp", "## a b c".to_owned()).unwrap();
        let f0 = sm.unique_file_loc(fid, 0).unwrap();
        let inv = mk_exp(&sm, f0, 2);
        let next = mk_exp(&sm, f0, 1);

        // 1. Orphan `InvalidPaste` at end of `entries` (no following entry).
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::InvalidPaste, NONE);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());

        // 2. Following entry is `Paste` in a DIFFERENT expansion.
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::InvalidPaste, 0);
        rec.entry(next, EntryKind::Paste, 1);
        rec.ops_clear();
        rec.op(f0);
        rec.made_ops(next, true, false);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());

        // 3. Following entry is a VALID `Paste` (`invalid == false`) in same expansion.
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::InvalidPaste, NONE);
        rec.entry(next, EntryKind::Paste, NONE);
        rec.ops_clear();
        rec.op(f0);
        rec.made_ops(next, false, false);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());

        // 4. Following entry is `Paste` with no `s3.made` row (e.g. truncated).
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::InvalidPaste, NONE);
        rec.entry(next, EntryKind::Paste, NONE);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());

        // 5. Location-space exhaustion drops the 2-byte `InvalidPaste` entry so an earlier
        //    `Body` entry of the same expansion directly precedes the invalid `Paste` entry:
        //    `invalid_paste_row` at the `Body` entry must return `None`.
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::Body, NONE);
        rec.entry(next, EntryKind::Paste, NONE);
        rec.ops_clear();
        rec.op(f0);
        rec.made_ops(next, true, false);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());

        // 6. Same adjacency with a valid `Paste` entry directly preceding an invalid `Paste`
        //    entry in the same expansion: `invalid_paste_row` at the valid `Paste` must return `None`.
        let mut rec = PpRecord::new(va_opt, crate::PpRecordScope::Full);
        rec.entry(inv, EntryKind::Paste, NONE);
        rec.ops_clear();
        rec.op(f0);
        rec.made_ops(inv, false, false);
        rec.entry(next, EntryKind::Paste, NONE);
        rec.ops_clear();
        rec.op(f0);
        rec.made_ops(next, true, false);
        assert!(rec.invalid_paste_row(&sm, inv).is_none());
    }
}
