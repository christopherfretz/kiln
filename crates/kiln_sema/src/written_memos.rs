//! Written lookup facts that travel with the semantic alias and
//! constraint caches (WP-4189). The cache key describes the substitution;
//! the caller supplies the owner of its copy of the recorded rows.
//!
//! ## Selection-ledger cache audit (`spec/ast.md` §18.14.13, WP-4654)
//!
//! Every semantic cache in `kiln_sema` / `kiln_oven` is audited so warm cache
//! hits preserve the selection ledger's consumption log and scope roots:
//! 1. `explicit_memo` (`templ/explicit_memo.rs`): disabled while
//!    `subst_keys_on()` is true.
//! 2. `alias_cache` (`templ/class.rs`, this module): keyed (`SubstKind::Alias`
//!    delegation when committed) and replays `Lookup::SelInterval` on hits.
//! 3. `ctad_alias_cache` (`templ/ctad.rs`, `templ/ctad/inherit.rs`): caches
//!    synthesized guides; the alias is named by the entry (R2/R4) and any
//!    specialization of the returned guide goes through E1 (`spec_lookup`).
//! 4. `sat_cache` (`templ/concepts/sat_cache.rs`, this module): keyed
//!    (`SubstKind::Satisfaction` delegation) and replays `Lookup::SelInterval`
//!    on parse-time hits.
//! 5. `atom_cache` (`templ/concepts/sat.rs`, `written_keys.rs:KeyedAtom`):
//!    captures and replays `sel_roots` on hit (R6).
//! 6. `subsume_cache` (`templ/concepts/subsume.rs`): pure structural
//!    comparison over normalized `NormId` trees; never queries or instantiates
//!    specializations.
//! 7. Function-spec deduction memo (`templ/funcs.rs`, `written_keys.rs`):
//!    keyed (`SubstKind::Deduction` delegation on failed/rejected hits) and
//!    queries `TemplateTables::specs` via E1 (`spec_lookup`).
//! 8. `layout_cache` (`layout.rs`): pure ABI layout over already-completed
//!    records; completion runs through E1 and E3 (`FrameKind::ClassBody`).
//! 9. Oven evaluator `Memo` (`kiln_oven/src/memo.rs`): caches pure calls to
//!    already-instantiated `constexpr` functions whose callee declaration is
//!    already a root with its elaboration/lexical units recorded on first run.

use std::sync::Arc;

use kiln_ast::DeclId;
use kiln_ast::ids::ArgListId;
use kiln_ast::written_refs::{
    LookupMark, MARK_IMPORTED, MARK_NO_CONTEXT, OperSearch, REF_DEPENDENT, SPEC_DEAD,
    SUBST_DEPENDENT, SpecMiss, SpecRef, SpecRefId, SubstDelegation, SubstKind, SubstOutcome,
    WrittenRefs,
};
use kiln_source::{Loc, fx::FxHashMap};

use crate::Sema;
use crate::templ::concepts::AtomKey;
use crate::written_keys::is_qualifying_subst_row;

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
enum Lookup {
    Row {
        row: SpecRef,
        mark: u32,
        search: Option<OperSearch>,
    },
    Miss(Loc),
    /// Selection-ledger log interval `[lo, hi)` consumed while computing this
    /// memoized result, replayed on cache hits (doc §2.7, WP-4654).
    SelInterval {
        lo: u32,
        hi: u32,
    },
    /// The alias scope withheld its key with a complete account.
    WithheldAlias,
}

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct WrittenMemoFact {
    /// The lexical owner of a nested alias's lookup. `None` identifies
    /// the alias or constraint whose memo is being replayed.
    owner: Option<DeclId>,
    lookup: Lookup,
}

#[cfg(test)]
impl WrittenMemoFact {
    pub(crate) fn miss(owner: Option<DeclId>, at: Loc) -> Self {
        Self { owner, lookup: Lookup::Miss(at) }
    }
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Row(SpecRefId),
    Miss(Loc),
}

#[derive(Debug)]
struct Capture {
    depth: usize,
    owner: DeclId,
    sel_lo: u32,
    record_rows: bool,
    events: Vec<(DeclId, Event)>,
}

#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct WrittenMemos {
    pub(crate) rhs: FxHashMap<(DeclId, ArgListId), Arc<[WrittenMemoFact]>>,
    pub(crate) satisfaction: FxHashMap<(DeclId, ArgListId), Arc<[WrittenMemoFact]>>,
    pub(crate) atom: FxHashMap<AtomKey, Arc<[WrittenMemoFact]>>,
    #[snap(skip)]
    captures: Vec<Capture>,
}

impl WrittenMemos {
    pub(crate) fn at_rest(&self) -> bool {
        self.captures.is_empty()
    }

    pub(crate) fn restore(&mut self, refs: &WrittenRefs) -> Result<(), &'static str> {
        if !refs.is_on() {
            // This consumer skipped the tables the memo's ids index.
            *self = Self::default();
            return Ok(());
        }
        let adl = refs.adl_set_count();
        let found = refs.found_set_count();
        let routes = refs.route_set_count();
        let without_withhold = |facts: &[WrittenMemoFact]| {
            facts.iter().all(|f| !matches!(f.lookup, Lookup::WithheldAlias))
        };
        let valid_rhs = self.rhs.values().all(|facts| match facts.split_last() {
            Some((last, rows)) if matches!(last.lookup, Lookup::WithheldAlias) => {
                last.owner.is_none() && without_withhold(rows)
            }
            _ => without_withhold(facts),
        });
        if !valid_rhs
            || !self
                .satisfaction
                .values()
                .chain(self.atom.values())
                .all(|facts| without_withhold(facts))
        {
            return Err("a written memo has a misplaced alias withholding decision");
        }
        let facts = self
            .rhs
            .values()
            .chain(self.satisfaction.values())
            .chain(self.atom.values())
            .flat_map(|facts| facts.iter());
        for fact in facts {
            match fact.lookup {
                Lookup::SelInterval { lo, hi } => {
                    if refs.subst_keys_on() && (lo > hi || hi as usize > refs.sel_log().len()) {
                        return Err("a written memo indexes a missing selection-ledger event");
                    }
                }
                Lookup::Row { row, search, .. } => {
                    if row.entry.index() >= refs.len()
                        || refs.get(row.entry).flags & REF_DEPENDENT == 0
                        || row.adl.is_some_and(|id| id.index() >= adl)
                        || row.routes.is_some_and(|id| id.index() >= routes)
                        || search.is_some_and(|s| {
                            s.ne_scopes.is_some_and(|id| id.index() >= adl)
                                || s.adl
                                    .into_iter()
                                    .chain([s.ne_found])
                                    .flatten()
                                    .any(|id| id.index() >= found)
                        })
                    {
                        return Err(
                            "an alias lookup memo indexes a missing written-reference record",
                        );
                    }
                }
                Lookup::Miss(_) | Lookup::WithheldAlias => {}
            }
        }
        Ok(())
    }
}

impl Sema<'_, '_> {
    pub(crate) fn begin_alias_written_memo(&mut self, owner: DeclId) -> bool {
        self.begin_written_memo(owner, true)
    }

    pub(crate) fn begin_written_memo(&mut self, owner: DeclId, record_rows: bool) -> bool {
        if record_rows && !self.records_written_refs() {
            return false;
        }
        if !record_rows && !self.ast.written_refs.subst_keys_on() {
            return false;
        }
        let depth = self.inst.stack.frames.len();
        let sel_lo = self.ast.written_refs.sel_mark();
        self.written_memos.captures.push(Capture {
            depth,
            owner,
            sel_lo,
            record_rows,
            events: Vec::new(),
        });
        true
    }

    pub(crate) fn finish_alias_written_memo(
        &mut self,
        active: bool,
        withheld_complete: bool,
    ) -> Option<Arc<[WrittenMemoFact]>> {
        if !active {
            return None;
        }
        let capture = self.written_memos.captures.pop().expect("open written memo");
        let refs = &self.ast.written_refs;
        let mut facts = Vec::new();
        for (owner, event) in capture.events {
            let lookup = match event {
                Event::Row(id) => {
                    let mut row = *refs.spec(id);
                    if row.flags & SPEC_DEAD != 0 {
                        continue;
                    }
                    row.spec = owner;
                    let mark = match refs.spec_mark_of(id) {
                        LookupMark::At { decls, block_directive } => {
                            LookupMark::encode(decls as usize, block_directive)
                        }
                        LookupMark::NoContext => MARK_NO_CONTEXT,
                        LookupMark::Imported => MARK_IMPORTED,
                    };
                    Lookup::Row { row, mark, search: refs.spec_search(id).copied() }
                }
                Event::Miss(at) => Lookup::Miss(at),
            };
            let owner = (owner != capture.owner).then_some(owner);
            facts.push(WrittenMemoFact { owner, lookup });
        }
        if refs.subst_keys_on() {
            let sel_hi = refs.sel_mark();
            if sel_hi > capture.sel_lo {
                facts.push(WrittenMemoFact {
                    owner: None,
                    lookup: Lookup::SelInterval { lo: capture.sel_lo, hi: sel_hi },
                });
            }
        }
        if withheld_complete {
            facts.push(WrittenMemoFact { owner: None, lookup: Lookup::WithheldAlias });
        }
        (!facts.is_empty()).then(|| facts.into())
    }

    /// Replays the written rows and reports whether the memo carries a
    /// complete withholding decision for this alias.
    pub(crate) fn replay_alias_written_memo(
        &mut self,
        facts: &[WrittenMemoFact],
        owner: DeclId,
    ) -> bool {
        self.replay_alias_written_memo_with_args(facts, owner, None)
    }

    /// Replays the written rows, delegating replayed misses to uniquely
    /// matching committed failed keys when available, and reports whether the
    /// memo carries a complete withholding decision for this alias.
    pub(crate) fn replay_alias_written_memo_with_args(
        &mut self,
        facts: &[WrittenMemoFact],
        owner: DeclId,
        args: Option<ArgListId>,
    ) -> bool {
        self.replay_alias_written_memo_inner(facts, owner, args, false)
    }

    /// Replays an alias memo on a cache hit, optionally forwarding its
    /// selection-ledger log interval into the active recording scope (when the
    /// alias itself has no committed key for the caller to delegate to).
    pub(crate) fn replay_alias_written_memo_for_cache_hit(
        &mut self,
        facts: &[WrittenMemoFact],
        owner: DeclId,
        args: Option<ArgListId>,
        sel_to_scope: bool,
    ) -> bool {
        self.replay_alias_written_memo_inner(facts, owner, args, sel_to_scope)
    }

    /// Replays only the selection-ledger log intervals stored on a memo into
    /// `sel.log` (used on parse-time satisfaction cache hits outside any key
    /// scope so warm parses match cold parses, doc §2.7 / I4).
    pub(crate) fn replay_written_memo_sel_log_only(&mut self, facts: &[WrittenMemoFact]) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        for &fact in facts {
            if let Lookup::SelInterval { lo, hi } = fact.lookup {
                let decls: Vec<DeclId> =
                    self.ast.written_refs.sel_log_slice(lo, hi).iter().map(|e| e.decl).collect();
                for d in decls {
                    self.ast.written_refs.sel_note(d);
                }
            }
        }
    }

    fn replay_alias_written_memo_inner(
        &mut self,
        facts: &[WrittenMemoFact],
        owner: DeclId,
        args: Option<ArgListId>,
        sel_to_scope: bool,
    ) -> bool {
        if !self.records_written_refs() {
            return false;
        }
        let guide = self.direct_written_alias_guide();
        let mut withheld = false;
        for &fact in facts {
            let natural = fact.owner.unwrap_or(owner);
            let spec = guide.unwrap_or(natural);
            match fact.lookup {
                Lookup::Row { mut row, mark, search } => {
                    row.spec = spec;
                    let id = self.ast.written_refs.push_spec(row);
                    if self.ast.written_refs.spec_mark_of(id) == LookupMark::NoContext {
                        self.ast.written_refs.set_spec_mark(id, mark);
                    }
                    if let Some(search) = search {
                        self.ast.written_refs.set_spec_search(id, search);
                    }
                    self.capture_written_memo(natural, Event::Row(id));
                }
                Lookup::Miss(at) => {
                    let hint_args = fact.owner.is_none().then_some(args).flatten();
                    if let Some(d) = self.failed_key_for_memo_miss(natural, hint_args, at) {
                        self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
                        continue;
                    }
                    self.ast.written_refs.note_spec_miss(SpecMiss { spec, at });
                    self.capture_written_memo(natural, Event::Miss(at));
                }
                Lookup::SelInterval { lo, hi } => {
                    if self.ast.written_refs.subst_keys_on() {
                        let decls: Vec<DeclId> = self
                            .ast
                            .written_refs
                            .sel_log_slice(lo, hi)
                            .iter()
                            .map(|e| e.decl)
                            .collect();
                        for d in decls {
                            if sel_to_scope {
                                self.sel_consume(d);
                            } else {
                                self.ast.written_refs.sel_note(d);
                            }
                        }
                    }
                }
                Lookup::WithheldAlias => withheld = true,
            }
        }
        withheld
    }

    /// Resolves a replayed memo miss to a committed failed attempt key matching
    /// the exact `(template, canonical args)` identity in O(1) via the identity
    /// index. When no exact-identity failed key exists, keeps the ordinary miss.
    fn failed_key_for_memo_miss(
        &self,
        owner: DeclId,
        args: Option<ArgListId>,
        at: Loc,
    ) -> Option<SubstDelegation> {
        let refs = &self.ast.written_refs;
        if !refs.subst_keys_on() {
            return None;
        }
        let args = self.ast.types.canonical_args(args?);
        let template = self.ast.first(owner);
        let id = refs.subst_key_of(SubstKind::Alias, template, args, 0)?;
        let covers = refs.subst_key(id).outcome == SubstOutcome::Failed
            && refs.subst_rows(id).iter().any(|row| {
                refs.get(row.entry).range.lo == at
                    && row.flags & SUBST_DEPENDENT == 0
                    && is_qualifying_subst_row(row)
            });
        covers.then_some(SubstDelegation { kind: SubstKind::Alias, template, args, extra: 0 })
    }

    pub(crate) fn capture_written_memo_row(&mut self, id: SpecRefId) {
        if !self.written_memos.captures.is_empty()
            && let Some(owner) = self.natural_written_spec_owner()
        {
            self.capture_written_memo(owner, Event::Row(id));
        }
    }

    pub(crate) fn capture_written_memo_miss(&mut self, at: Loc) {
        if !self.written_memos.captures.is_empty()
            && let Some(owner) = self.natural_written_spec_owner()
        {
            self.capture_written_memo(owner, Event::Miss(at));
        }
    }

    fn capture_written_memo(&mut self, owner: DeclId, event: Event) {
        for i in 0..self.written_memos.captures.len() {
            if !self.written_memos.captures[i].record_rows {
                continue;
            }
            let depth = self.written_memos.captures[i].depth;
            if self.direct_alias_frames_since(depth) {
                self.written_memos.captures[i].events.push((owner, event));
            }
        }
    }
}
