//! Lookup-time marks of the written-reference table (spec/ast.md §18.17,
//! WP-3918): where sema runs a name lookup for the parser, it notes the
//! number of declarations then and whether a block-scope using-directive
//! is visible, keyed by the token the lookup ran at; the entry made for
//! that name takes the note when it is recorded. Off (the sub-switch
//! `-fkiln-written-ref-marks`, or the table, off), every lookup pays one
//! branch on [`LookupMarks::on`] and nothing is allocated.
//!
//! The key: the parser hands sema the end of each token it consumes and
//! of the token it is then at ([`Sema::note_token_end`]). A lookup notes
//! its mark under both (a name is looked up right after the parser
//! consumed it, or while the parser is still at it: a classification
//! before it is consumed), and under the end of the token before the
//! last one consumed when no note is there (a nested-name-specifier's
//! name is looked up once its `::` is consumed); a lookup the parser's
//! lookahead runs for a name ahead notes under that name's end only
//! ([`Sema::set_lookahead_key`]). An entry's key is the
//! end of its range (the end of the name's last token). A later lookup
//! at the same token replaces the note, so the entry takes the last
//! lookup that ran there before it was recorded. An operator's and a
//! designator's lookup runs once the parser has left the token: those
//! sites note their own marks, keyed by the token's start
//! ([`Sema::note_lookup_mark_at`], [`Sema::mark_written_ref_now`]); so
//! does a declarator-id's redeclaration lookup, run once the declarator
//! is complete ([`Sema::begin_declarator_ref`]).
//! Lookups inside an instantiation note nothing: the parser is not at
//! their names.

use std::cell::{Cell, RefCell};

use kiln_ast::written_refs::{LookupMark, MARK_NO_CONTEXT, QualLink, REF_DEPENDENT, RefQualifier};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use crate::Sema;

/// How sure a window note is to be its token's own lookup: a note
/// replaces one of a lower tier, never one of a higher.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tier {
    /// Made while the parser was at the token, or by its lookahead for a
    /// name ahead: possibly a lookup of the tokens before it (a
    /// qualifier's), or one the parse repeats once it knows more (in a
    /// specialization the lookahead could not instantiate). Replaced by
    /// a later note of the same tier.
    At,
    /// Made with the token two back: a nested-name-specifier's name,
    /// looked up once its `::` is consumed.
    Before,
    /// Made right after the parser consumed the token. Replaced by a
    /// later note of the same tier.
    Consumed,
}

/// Sema's side of the marks: the tokens the parser is at, and the notes
/// not yet taken by an entry.
#[derive(Debug, Default)]
pub(crate) struct LookupMarks {
    /// [`kiln_ast::written_refs::WrittenRefs::marks_on`], cached for the
    /// lookup paths.
    pub(crate) on: bool,
    /// The end of the name the parser's lookahead classifies now
    /// ([`Sema::set_lookahead_key`]); invalid otherwise.
    ahead: Cell<Loc>,
    /// The end of the token before that one.
    prev2: Loc,
    /// The end of the last token the parser consumed.
    prev: Loc,
    /// The end of the token the parser is at.
    cur: Loc,
    /// The notes by token end, with their [`Tier`], until an entry takes
    /// one.
    pending: RefCell<FxHashMap<Loc, (u32, Tier)>>,
    /// A site's own notes ([`Sema::note_lookup_mark_at`]) by token
    /// start, until an entry takes one.
    own: RefCell<FxHashMap<Loc, u32>>,
    /// The mark of the declarator-id whose entry is being recorded
    /// ([`Sema::begin_declarator_ref`]).
    declarator: Cell<Option<u32>>,
    /// The most notes held at once (a measurement; spec/ast.md §18.17.5).
    pub(crate) peak: Cell<usize>,
    /// Nonzero while the table's own walks re-run a lookup.
    suspended: Cell<u32>,
    /// The operator token and declaration count of the last operator
    /// argument-dependent lookup (`Sema::oper_set`): an instantiation's
    /// per-specialization rows take it (spec/ast.md §18.17.1 case (b)).
    oper_adl: Cell<(Loc, usize)>,
}

impl LookupMarks {
    /// Lookups note nothing while `on` (nested).
    pub(crate) fn suspend(&self, on: bool) {
        let n = self.suspended.get();
        self.suspended.set(if on { n + 1 } else { n.saturating_sub(1) });
    }
}

impl Sema<'_, '_> {
    /// Turns lookup-time marks on or off (`-fkiln-written-ref-marks`;
    /// effective only while the table is on).
    pub fn set_written_ref_marks(&mut self, on: bool) {
        let was = self.ast.written_refs.marks_on();
        self.ast.written_refs.set_marks_on(on);
        if !was {
            // Instantiation runs are recorded from here (a restored prefix
            // made without marks has none).
            self.ast.written_refs.set_runs_from(self.ast.decls.len());
        }
        self.lmarks.on = self.ast.written_refs.marks_on();
        if !self.lmarks.on {
            self.lmarks = LookupMarks::default();
        }
    }

    /// True when lookup-time marks are recorded (one branch).
    #[inline]
    pub fn records_ref_marks(&self) -> bool {
        self.lmarks.on
    }

    /// The parser consumed a token ending at `hi`, and is now at one
    /// ending at `next` (callers test [`Self::records_ref_marks`]).
    #[inline]
    pub fn note_token_end(&mut self, hi: Loc, next: Loc) {
        self.lmarks.prev2 = self.lmarks.prev;
        self.lmarks.prev = hi;
        self.lmarks.cur = next;
    }

    /// The parser's lookahead classifies the name ending at `key` (its
    /// last token's end), not at the token it is at; `Loc::INVALID` when
    /// done.
    #[inline]
    pub fn set_lookahead_key(&self, key: Loc) {
        if self.lmarks.on {
            self.lmarks.ahead.set(key);
        }
    }

    /// A name lookup runs now (one branch when marks are off).
    #[inline]
    pub(crate) fn note_lookup_mark(&self) {
        if self.lmarks.on {
            self.note_lookup_mark_slow();
        }
    }

    #[cold]
    fn note_lookup_mark_slow(&self) {
        if !self.inst.stack.frames.is_empty() || self.lmarks.suspended.get() != 0 {
            return;
        }
        let w = self.lookup_mark_now();
        let mut p = self.lmarks.pending.borrow_mut();
        let put = |p: &mut FxHashMap<Loc, (u32, Tier)>, k: Loc, t: Tier, replace_same: bool| {
            if !k.is_valid() {
                return;
            }
            let e = p.entry(k).or_insert((w, t));
            if t > e.1 || (t == e.1 && replace_same) {
                *e = (w, t);
            }
        };
        let ahead = self.lmarks.ahead.get();
        if ahead.is_valid() {
            put(&mut p, ahead, Tier::At, true);
        } else {
            put(&mut p, self.lmarks.cur, Tier::At, true);
            put(&mut p, self.lmarks.prev, Tier::Consumed, true);
            // A nested-name-specifier's name is looked up once its `::`
            // is consumed: the token before, when no lookup ran right
            // after it was consumed.
            put(&mut p, self.lmarks.prev2, Tier::Before, false);
        }
        let n = p.len() + self.lmarks.own.borrow().len();
        if n > self.lmarks.peak.get() {
            self.lmarks.peak.set(n);
        }
    }

    /// Notes that an operator's argument-dependent lookup at `loc` ran
    /// now ([`Self::inst_oper_mark`]).
    pub(crate) fn note_oper_adl(&self, loc: Loc) {
        if self.lmarks.on {
            self.lmarks.oper_adl.set((loc, self.ast.decls.len()));
        }
    }

    /// The declaration count when the last operator argument-dependent
    /// lookup ran, if it ran at `loc` ([`Self::note_oper_adl`]).
    pub(crate) fn inst_oper_mark(&self, loc: Loc) -> Option<usize> {
        let (at, n) = self.lmarks.oper_adl.get();
        (loc.is_valid() && at == loc).then_some(n)
    }

    /// The stored mark of a lookup running now: the number of
    /// declarations, and whether a block-scope using-directive is visible
    /// (one is in a block scope on the stack).
    pub(crate) fn lookup_mark_now(&self) -> u32 {
        let block = self.scopes.iter().any(|s| s.is_local() && !s.using_dirs.is_empty());
        LookupMark::encode(self.ast.decls.len(), block)
    }

    /// Notes a lookup run now for the token starting at `at`
    /// (a site whose lookup runs after the parser moved past the token:
    /// an operator's runs once its operands are parsed). With `!replace`,
    /// an own note already there stays (a new-expression's deallocation
    /// lookup after its allocation one).
    pub(crate) fn note_lookup_mark_at(&self, at: Loc, replace: bool) {
        if !self.lmarks.on
            || !at.is_valid()
            || !self.inst.stack.frames.is_empty()
            || self.lmarks.suspended.get() != 0
        {
            return;
        }
        let w = self.lookup_mark_now();
        let mut o = self.lmarks.own.borrow_mut();
        if replace {
            o.insert(at, w);
        } else {
            o.entry(at).or_insert(w);
        }
        let n = o.len() + self.lmarks.pending.borrow().len();
        if n > self.lmarks.peak.get() {
            self.lmarks.peak.set(n);
        }
    }

    /// Notes mark `w` as the own note of the token starting at `at` (a
    /// lookup noted under another token; nothing for `NoContext`).
    pub(crate) fn note_own_lookup_mark(&self, at: Loc, w: u32) {
        if self.lmarks.on && w != MARK_NO_CONTEXT {
            self.lmarks.own.borrow_mut().insert(at, w);
        }
    }

    /// Sets the mark of entry `id` to a lookup running now (a member
    /// search run when the entry is resolved: a designator's).
    pub(crate) fn mark_written_ref_now(&mut self, id: kiln_ast::written_refs::WrittenRefId) {
        if self.lmarks.on && self.lmarks.suspended.get() == 0 {
            let w = self.lookup_mark_now();
            self.ast.written_refs.set_mark(id, w);
        }
    }

    /// The note for the entry whose range ends at `key`, taken.
    pub(crate) fn take_lookup_mark(&self, key: Loc) -> u32 {
        if !self.lmarks.on {
            return MARK_NO_CONTEXT;
        }
        if let Some(w) = self.lmarks.declarator.take() {
            let _ = self.lmarks.pending.borrow_mut().remove(&key);
            return w;
        }
        self.lmarks.pending.borrow_mut().remove(&key).map_or(MARK_NO_CONTEXT, |(w, _)| w)
    }

    /// A site's own note for the entry whose token starts at `at`
    /// (an entry whose lookup does not run at its token: an operator's
    /// runs once its operands are parsed). The window notes at its end
    /// are dropped: they are its operands' lookups.
    pub(crate) fn take_own_lookup_mark(&self, at: Loc, end: Loc) -> u32 {
        if !self.lmarks.on {
            return MARK_NO_CONTEXT;
        }
        let _ = self.lmarks.pending.borrow_mut().remove(&end);
        if let Some(w) = self.lmarks.declarator.take() {
            return w;
        }
        // Kept, not taken: a rewritten comparison records two entries at
        // its operator (the `<=>` and the comparison of its result,
        // §18.13), both made by the one lookup.
        self.lmarks.own.borrow().get(&at).copied().unwrap_or(MARK_NO_CONTEXT)
    }

    /// Per-specialization row `id`'s argument-dependent lookup ran with
    /// `decls` declarations (its instantiation mark, spec/ast.md
    /// §18.17.1 case (b); `None`: it ran none); a row deduplicated against
    /// an earlier one keeps the earlier mark.
    pub(crate) fn set_written_adl_mark(
        &mut self,
        id: kiln_ast::written_refs::SpecRefId,
        decls: Option<usize>,
    ) {
        let Some(decls) = decls else { return };
        if self.lmarks.on && self.ast.written_refs.spec_mark_of(id) == LookupMark::NoContext {
            self.ast.written_refs.set_spec_mark(id, LookupMark::encode(decls, false));
        }
    }

    /// The parser records the entry of a declarator-id at `at` (its
    /// name's location) now: the entry takes the mark the redeclaration
    /// lookup noted ([`Sema::act_on_declarator`]), not the window's.
    pub fn begin_declarator_ref(&self, at: Loc) {
        if self.lmarks.on {
            let w = self.lmarks.own.borrow_mut().remove(&at);
            self.lmarks.declarator.set(w);
        }
    }

    /// The declarator-id's entry is recorded (or none was).
    pub fn end_declarator_ref(&self) {
        self.lmarks.declarator.set(None);
    }

    /// A namespace-scope declaration ended: every entry its names made is
    /// recorded, so the notes left are dropped (a lookup for a name that
    /// makes no entry: a declaration's own name, a lookahead's).
    #[inline]
    pub fn end_ref_mark_notes(&mut self) {
        if self.lmarks.on {
            self.lmarks.pending.get_mut().clear();
            self.lmarks.own.get_mut().clear();
        }
    }

    /// The memory row `sema.ref_mark_notes` (spec/ast.md §18.17.5), only
    /// when marks are on: count, the most notes held at once; bytes, the
    /// notes held now and the maps' capacity.
    pub(crate) fn ref_mark_notes_row(&self) -> Option<kiln_ast::mem::MemRow> {
        if !self.lmarks.on {
            return None;
        }
        let pe = size_of::<(Loc, (u32, Tier))>() as u64;
        let oe = size_of::<(Loc, u32)>() as u64;
        let (p, o) = (self.lmarks.pending.borrow(), self.lmarks.own.borrow());
        let live = p.len() as u64 * pe + o.len() as u64 * oe;
        let reserved = p.capacity() as u64 * pe + o.capacity() as u64 * oe;
        Some(kiln_ast::mem::MemRow::new(
            "sema.ref_mark_notes",
            self.lmarks.peak.get() as u64,
            live,
            reserved,
        ))
    }

    /// Whether `q` qualifies a name by a dependent scope (a component
    /// naming a template parameter or a dependent type, or a
    /// `decltype(...)::` / splice specifier): no lookup runs in it before
    /// the instantiation.
    pub(crate) fn written_qualifier_dependent(&self, q: RefQualifier) -> bool {
        match q.link() {
            QualLink::Specifier => true,
            QualLink::Entry(id) => {
                let e = self.ast.written_refs.get(id);
                e.flags & REF_DEPENDENT != 0 || e.entity.is_some_and(|d| self.is_dependent_ctx(d))
            }
            QualLink::None | QualLink::Global => false,
        }
    }

    /// The notes not taken, and the most held at once (spec/ast.md
    /// §18.17.5).
    pub fn ref_mark_notes(&self) -> (usize, usize) {
        let n = self.lmarks.pending.borrow().len() + self.lmarks.own.borrow().len();
        (n, self.lmarks.peak.get())
    }
}
