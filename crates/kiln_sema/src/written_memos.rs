//! Written lookup facts that travel with the semantic alias and
//! constraint caches (WP-4189). The cache key describes the substitution;
//! the caller supplies the owner of its copy of the recorded rows.

use std::sync::Arc;

use kiln_ast::ids::ArgListId;
use kiln_ast::written_refs::{
    LookupMark, MARK_IMPORTED, MARK_NO_CONTEXT, OperSearch, REF_DEPENDENT, SPEC_DEAD,
    SUBST_DEPENDENT, SpecMiss, SpecMissFrame, SpecRef, SpecRefId, SpecUnkeyedKind, SubstDelegation,
    SubstIdentity, SubstKeyId, SubstKind, SubstOutcome,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::{Loc, fx::FxHashMap};

use crate::Sema;
use crate::templ::args::MultiLevelArgs;
use crate::templ::concepts::AtomKey;
use crate::written_keys::is_qualifying_subst_row;

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
enum Lookup {
    Row {
        row: SpecRef,
        mark: u32,
        search: Option<OperSearch>,
        /// The [`SpecUnkeyedKind`] bit the row has under its natural owner
        /// (0: not template-keyed there), so a replay notes it (§18.14.12).
        kind: u8,
    },
    Miss(Loc, SpecMissFrame),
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
        Self { owner, lookup: Lookup::Miss(at, SpecMissFrame::Instantiation) }
    }

    pub(crate) fn row(row: SpecRef) -> Self {
        Self { owner: None, lookup: Lookup::Row { row, mark: 0, search: None, kind: 0 } }
    }
}

#[derive(Clone, Copy, Debug)]
enum Event {
    /// A row and its made-by kind under its natural owner.
    Row(SpecRefId, Option<SpecUnkeyedKind>),
    Miss(Loc, SpecMissFrame),
}

#[derive(Debug)]
struct Capture {
    depth: usize,
    owner: DeclId,
    events: Vec<(DeclId, Event)>,
}

#[derive(Debug)]
pub(crate) struct SelectionSatisfaction {
    pub(crate) entity: DeclId,
    pub(crate) levels: MultiLevelArgs,
    pub(crate) shown: ArgListId,
    pub(crate) at: Loc,
}

#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct WrittenMemos {
    pub(crate) rhs: FxHashMap<(DeclId, ArgListId), Arc<[WrittenMemoFact]>>,
    pub(crate) satisfaction: FxHashMap<(DeclId, ArgListId), Arc<[WrittenMemoFact]>>,
    pub(crate) atom: FxHashMap<AtomKey, Arc<[WrittenMemoFact]>>,
    #[snap(skip)]
    captures: Vec<Capture>,
    #[snap(skip)]
    selection_replay: Option<Vec<SpecRefId>>,
    /// Live verifier contexts for local satisfaction runs. Carried runs use
    /// the key and its recorded places.
    #[snap(skip)]
    pub(crate) selection_satisfactions: Option<FxHashMap<SubstIdentity, SelectionSatisfaction>>,
}

impl WrittenMemos {
    pub(crate) fn at_rest(&self) -> bool {
        self.captures.is_empty()
    }

    pub(crate) fn restore(&mut self, ast: &Ast) -> Result<(), &'static str> {
        let refs = &ast.written_refs;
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
            let Lookup::Row { row, search, .. } = fact.lookup else { continue };
            if row.entry.index() >= refs.len()
                || refs.get(row.entry).flags & REF_DEPENDENT == 0
                    && !refs.spec_resolved_entry_ok(ast, &row)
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
                return Err("an alias lookup memo indexes a missing written-reference record");
            }
        }
        Ok(())
    }
}

impl Sema<'_, '_> {
    pub(crate) fn remember_selection_satisfaction(
        &mut self,
        key: Option<SubstKeyId>,
        entity: DeclId,
        levels: &MultiLevelArgs,
        shown: ArgListId,
        at: Loc,
    ) {
        let (Some(runs), Some(key)) = (&mut self.written_memos.selection_satisfactions, key) else {
            return;
        };
        let refs = &self.ast.written_refs;
        if !refs.subst_rows(key).is_empty() {
            runs.entry(refs.subst_key(key).identity()).or_insert_with(|| SelectionSatisfaction {
                entity,
                levels: levels.clone(),
                shown,
                at,
            });
        }
    }

    pub(crate) fn begin_alias_written_memo(&mut self, owner: DeclId) -> bool {
        if !self.records_written_refs() {
            return false;
        }
        let depth = self.inst.stack.frames.len();
        self.written_memos.captures.push(Capture { depth, owner, events: Vec::new() });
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
                Event::Row(id, kind) => {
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
                    Lookup::Row {
                        row,
                        mark,
                        search: refs.spec_search(id).copied(),
                        kind: kind.map_or(0, SpecUnkeyedKind::bit),
                    }
                }
                Event::Miss(at, frame) => Lookup::Miss(at, frame),
            };
            let owner = (owner != capture.owner).then_some(owner);
            facts.push(WrittenMemoFact { owner, lookup });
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
        self.replay_alias_written_memo_for(facts, owner, args, None)
    }

    /// [`Self::replay_alias_written_memo_with_args`] for a cache hit of the
    /// committed key `maker`: each replayed made-by row gains `maker`
    /// (§18.14.12), as a recording run of it would link it.
    pub(crate) fn replay_alias_written_memo_for(
        &mut self,
        facts: &[WrittenMemoFact],
        owner: DeclId,
        args: Option<ArgListId>,
        maker: Option<SubstKeyId>,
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
                Lookup::Row { mut row, mark, search, kind } => {
                    row.spec = spec;
                    let id = self.ast.written_refs.push_spec(row);
                    if self.ast.written_refs.spec_mark_of(id) == LookupMark::NoContext {
                        self.ast.written_refs.set_spec_mark(id, mark);
                    }
                    if let Some(search) = search {
                        self.ast.written_refs.set_spec_search(id, search);
                    }
                    // A row that is template-keyed where it is replayed is
                    // noted as such, then gains the cache hit's key, else
                    // the replaying scope's, as a maker; with neither it is
                    // marked (§18.14.12). Under a guide that is the guide's
                    // kind, else the kind the row had when it was captured.
                    let natural_kind = SpecUnkeyedKind::ALL.into_iter().find(|k| k.bit() == kind);
                    let here = match guide {
                        Some(g) => self.alias_guide_row_kind(g),
                        None => natural_kind,
                    };
                    if let Some(k) = here {
                        self.ast.written_refs.note_template_keyed_spec(id, k);
                        match maker {
                            Some(key) => self.ast.written_refs.link_spec_made_by(id, key),
                            None => self.note_key_scope_twin(None, id, k),
                        }
                    }
                    self.capture_written_memo(natural, Event::Row(id, natural_kind));
                }
                Lookup::Miss(at, frame) => {
                    let hint_args = fact.owner.is_none().then_some(args).flatten();
                    if let Some(d) = self.failed_key_for_memo_miss(natural, hint_args, at) {
                        self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
                        self.note_subst_key_use(d);
                        continue;
                    }
                    self.note_verifier_non_attempt_spec_miss(spec, at);
                    self.ast.written_refs.note_spec_miss(SpecMiss { spec, at, frame });
                    self.capture_written_memo(natural, Event::Miss(at, frame));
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

    /// Capture replayed rows even when the ordinary table already has them.
    /// Only a private end-of-unit verifier copy opens this capture.
    pub(crate) fn selection_replay_rows<R>(
        &mut self,
        run: impl FnOnce(&mut Self) -> R,
    ) -> (R, Vec<SpecRef>) {
        self.written_memos.selection_replay = Some(Vec::new());
        let result = run(self);
        let ids = self.written_memos.selection_replay.take().expect("open selection replay");
        let refs = &self.ast.written_refs;
        let rows =
            ids.into_iter().map(|id| *refs.spec(id)).filter(|r| r.flags & SPEC_DEAD == 0).collect();
        (result, rows)
    }

    pub(crate) fn capture_written_memo_row(&mut self, id: SpecRefId) {
        if let Some(rows) = &mut self.written_memos.selection_replay {
            rows.push(id);
        }
        if !self.written_memos.captures.is_empty()
            && let Some((owner, kind)) = self.natural_written_spec_row()
        {
            self.capture_written_memo(owner, Event::Row(id, kind));
        }
    }

    pub(crate) fn capture_written_memo_miss(&mut self, at: Loc, frame: SpecMissFrame) {
        if !self.written_memos.captures.is_empty()
            && let Some(owner) = self.natural_written_spec_owner()
        {
            self.capture_written_memo(owner, Event::Miss(at, frame));
        }
    }

    fn capture_written_memo(&mut self, owner: DeclId, event: Event) {
        for i in 0..self.written_memos.captures.len() {
            let depth = self.written_memos.captures[i].depth;
            if self.direct_alias_frames_since(depth) {
                self.written_memos.captures[i].events.push((owner, event));
            }
        }
    }
}
