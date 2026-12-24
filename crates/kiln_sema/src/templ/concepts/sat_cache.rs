//! Sealed constraint-satisfaction cache funnel (`R-sat`, spec/ast.md §4.3.3,
//! WP-3994 r7).
//!
//! [`SealedSatCache`] encapsulates `ConceptState::sat_cache` privately to this
//! module so no code elsewhere in `kiln_sema` can read or write the cache
//! directly. Every cached or uncached satisfaction check flows through
//! [`Sema::query_sat_cached`], which runs misses inside a sub-engine isolation
//! frame (so inner engine queries never leak hit-vs-miss differences) and folds
//! the boolean satisfaction result into the current reader's 128-bit
//! `sat_digest` on **every call, hit or miss**.

use std::sync::Arc;

use kiln_ast::DeclId;
use kiln_ast::ids::ArgListId;
use kiln_ast::types::{ArgView, TypeFlags};
use kiln_ast::written_refs::{SubstDelegation, SubstKind};
use kiln_snap::{Reader, Schema, Snap, SnapError, Writer};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::SatId;
use crate::Sema;
use crate::written_memos::WrittenMemoFact;

/// Private wrapper around `FxHashMap<(DeclId, ArgListId), SatId>` so only this
/// module can access `ConceptState::sat_cache`.
///
/// Transparent to [`Snap`]: delegates `SCHEMA_HASH`, `SHAPE_HASH`, `put`,
/// `get`, and `schema` directly to `FxHashMap<(DeclId, ArgListId), SatId>` so
/// the PCH snapshot schema is unchanged.
#[derive(Debug, Default)]
pub(crate) struct SealedSatCache(FxHashMap<(DeclId, ArgListId), SatId>);

impl Snap for SealedSatCache {
    const SCHEMA_HASH: u64 = <FxHashMap<(DeclId, ArgListId), SatId> as Snap>::SCHEMA_HASH;
    const SHAPE_HASH: u64 = <FxHashMap<(DeclId, ArgListId), SatId> as Snap>::SHAPE_HASH;

    fn put(&self, w: &mut Writer) {
        self.0.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        Ok(Self(<FxHashMap<(DeclId, ArgListId), SatId> as Snap>::get(r)?))
    }

    fn schema(s: &mut Schema) {
        <FxHashMap<(DeclId, ArgListId), SatId> as Snap>::schema(s);
    }
}

impl Sema<'_, '_> {
    /// Looks up `(key)` in the sealed `sat_cache` when `cacheable`, or runs
    /// `compute` inside a sub-engine isolation frame on miss, caching the
    /// returned `SatId` when `cacheable && should_cache`.
    ///
    /// On **every call, hit or miss**, records the boolean satisfaction result
    /// (and hard-error bit) into the active reader's 128-bit `sat_digest`, plus
    /// non-authoritative attribution hints for Stage D.
    pub(crate) fn query_sat_cached(
        &mut self,
        key: (DeclId, ArgListId),
        cacheable: bool,
        loc: Loc,
        hint_decl: DeclId,
        hint_args: ArgListId,
        compute: impl FnOnce(&mut Self) -> (SatId, bool, Option<Arc<[WrittenMemoFact]>>),
    ) -> SatId {
        if cacheable
            && let Some(&id) = self.inst.concepts.sat_cache.0.get(&key)
            && !self.cached_answer_needs_satisfaction_key(key, id)
        {
            self.inst.concepts.counters.cache_hits += 1;
            if !self.inst.concepts.arg_failed_sats.is_empty()
                && self.inst.concepts.arg_failed_sats.contains(&id)
            {
                self.inst.concepts.arg_failures += 1;
            }
            let hit = SubstDelegation {
                kind: SubstKind::Satisfaction,
                template: self.ast.first(key.0),
                args: key.1,
                extra: 0,
            };
            self.note_subst_key_use(hit);
            if self.records_written_refs()
                && self.kind_of(hint_decl) == kiln_ast::decl::DeclKind::TypeAliasTemplate
                && let Some(facts) = self.written_memos.satisfaction.get(&key).cloned()
            {
                // The replayed rows are made by the hit's key, as a
                // recording run of it would link them (§18.14.12).
                let maker = self.ast.written_refs.subst_delegation_key(hit);
                self.replay_alias_written_memo_for(&facts, hint_decl, None, maker);
            }
            if self.eval_replay.is_some() {
                self.sess_reach_at(&crate::session::Key::Sat(key.0, key.1), loc);
            }
            self.read_sat_memo_bit(key);
            self.record_sat_result(id, hint_decl, hint_args);
            return id;
        }
        let account = cacheable.then(|| self.begin_memo_account(key.0)).flatten();
        let arg_failures = self.inst.concepts.arg_failures;
        let (id, should_cache, facts) = self.with_sub_engine_frame(compute);
        if self.inst.concepts.arg_failures != arg_failures {
            let _ = self.inst.concepts.arg_failed_sats.insert(id);
        }
        let (charged, waits) = self.end_memo_account(account);
        if charged {
            let target = SubstDelegation {
                kind: SubstKind::Satisfaction,
                template: self.ast.first(key.0),
                args: key.1,
                extra: 0,
            };
            let committed = self.ast.written_refs.subst_delegation_key(target);
            if committed.is_none_or(|k| self.key_certified(k)) {
                self.charge_var_init_reads_for_memo();
            }
        }
        if cacheable && should_cache {
            if charged {
                let _ = self.templ.sat_memo_miss.insert(key);
            } else {
                let _ = self.templ.sat_memo_miss.remove(&key);
            }
            // A clear answer that waits on a late charge is pending
            // (WP-5121).
            self.late_memo_node(crate::written_keys::LateNode::Sat(key.0, key.1), waits);
            if self.inst.concepts.sat_cache.0.insert(key, id).is_none() {
                self.ast.written_refs.note_instantiation_touch(key.0, hint_decl);
                // A fill in a quiet window keeps no written facts for a
                // later hit to copy (spec/ast.md §18.19).
                self.ast.written_refs.note_quiet_fill();
            }
            if let Some(facts) = facts {
                self.written_memos.satisfaction.insert(key, facts);
            }
        }
        self.record_sat_result(id, hint_decl, hint_args);
        id
    }

    /// Rule O (spec/ast.md §18.14.11, WP-5068, WP-5094): a cached
    /// satisfaction whose computation charged outside itself (or dropped a
    /// charge with no holder) charges its reader, unless the reader already
    /// delegates to a committed `Satisfaction` key carrying the miss (or an
    /// extent already conserved that key). A clear hit that waits on a late
    /// charge (or hits a certified key without delegating to it) replays its
    /// late wait.
    fn read_sat_memo_bit(&mut self, key: (DeclId, ArgListId)) {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let node = crate::written_keys::LateNode::Sat(key.0, key.1);
        let set = !self.templ.sat_memo_miss.is_empty() && self.templ.sat_memo_miss.contains(&key);
        let pending = self.late_pending(node);
        let target = SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: self.ast.first(key.0),
            args: key.1,
            extra: 0,
        };
        let committed = self.ast.written_refs.subst_delegation_key(target);
        let key_uncertified = committed.is_some_and(|k| !self.key_certified(k));
        if !set && !pending && !key_uncertified {
            if let Some(k) = committed {
                self.late_wait_if_undelegated_sat(k, target);
            }
            return;
        }
        if let Some(k) = committed
            && self.reader_accounts_sat_key(k, target, set)
        {
            if !set && pending {
                self.late_read(node);
            }
            return;
        }
        if set || key_uncertified {
            self.charge_var_init_reads_for_memo();
            self.note_extent_miss(None, kiln_ast::written_refs::ExtentChargeEvent::ExtentSummary);
        } else if pending {
            self.late_read(node);
        }
    }

    fn cached_answer_needs_satisfaction_key(&self, key: (DeclId, ArgListId), id: SatId) -> bool {
        let refs = &self.ast.written_refs;
        if !refs.subst_keys_on() || self.key_scopes.image_builds != 0 {
            return false;
        }
        let sat = self.inst.concepts.sat(id);
        if (!sat.ok && sat.records.is_empty())
            || key.0 == self.ast.tu
            || self
                .ast
                .types
                .arg_list_flags(key.1)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
        {
            return false;
        }
        let target = SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: self.ast.first(key.0),
            args: key.1,
            extra: 0,
        };
        // An existing key cannot be recorded again. Its account still
        // governs delegation completeness even when its cached answer is used.
        refs.subst_delegation_key(target).is_none() && !self.delegation_trivial(target)
    }

    /// Records a satisfaction answer from `id` into the active reader's
    /// `sat_digest`, plus non-authoritative Stage D attribution hints.
    pub(crate) fn record_sat_result(&self, id: SatId, hint_decl: DeclId, hint_args: ArgListId) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let sat = self.inst.concepts.sat(id);
        let tag = if sat.ok {
            0x62
        } else if sat.records.is_empty() {
            0x61
        } else {
            0x60
        };
        self.record_answer("sat(cache)", |out| out.mix_sat_tag(tag));
        self.note_attribution_hint(hint_decl);
        self.note_sat_arg_hints(hint_args, 0);
    }

    /// Records the boolean satisfaction result of a non-dependent
    /// `RequiresExpr` into the active reader's `sat_digest`.
    pub(crate) fn record_requires_answer(&self, ok: bool) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        self.record_answer("sat(requires)", |out| {
            out.mix_sat_tag(if ok { 0x64 } else { 0x63 });
        });
    }

    /// Best-effort non-authoritative attribution hints extracted from template
    /// arguments passed to a concept/constraint check (for Stage D only).
    fn note_sat_arg_hints(&self, args: ArgListId, depth: u32) {
        if depth > 4 {
            return;
        }
        for &arg in self.ast.types.args(args) {
            match arg.view() {
                ArgView::Type(mut q) => {
                    for _ in 0..8 {
                        q = self.ast.types.canonical(q);
                        if self.ast.types.is_reference(q) || self.ast.types.is_pointer(q) {
                            if let Some(p) = self.ast.types.pointee(q) {
                                q = p;
                                continue;
                            }
                            break;
                        }
                        if self.ast.types.is_array(q) {
                            if let Some(e) = self.ast.types.element(q) {
                                q = e;
                                continue;
                            }
                            break;
                        }
                        break;
                    }
                    if let Some(r) = self.ast.types.as_record(q) {
                        self.note_attribution_hint(r);
                    } else if let Some(e) = self.ast.types.as_enum(q) {
                        self.note_attribution_hint(e);
                    }
                }
                ArgView::Pack(p) => self.note_sat_arg_hints(p, depth + 1),
                _ => {}
            }
        }
    }
}
