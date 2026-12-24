//! The made-by links of template-keyed rows and the ends of nested
//! substitution chains (spec/ast.md §18.14.12, WP-5087).
//!
//! A key substituted inside another keyed substitution is placed at
//! `SelectionPlace::Subst(outer)`; a chain of such places ends at the
//! construct that made the outermost attempt. A template-keyed ordinary row
//! (`specs()` keyed by an alias template, a default argument's template, a
//! constraint's template or an NTTP type's template, §18.9.2) and a
//! token-less row held by such a template (§18.15) record no arguments, so
//! they keep the set of committed keys whose run recorded them: their
//! makers. A row no key made carries an `unkeyed` mark instead.

use kiln_source::fx::FxHashMap;

use crate::ids::DeclId;

use super::{
    RefLookup, SPEC_BUILTIN, SPEC_DEAD, SelectionPlace, SpecRefId, SpecUnkeyedKind, SubstKeyId,
    TOKEN_LESS_DEAD, TokenLessId, Unrecorded, WrittenRefs,
};

/// One template-keyed row's makers (§18.14.12).
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct MadeBy {
    /// The [`SpecUnkeyedKind`] bits of the substitutions that recorded the
    /// row.
    pub(crate) kind: u8,
    /// A token-less row's `unkeyed` marks (a `specs()` row keeps them in
    /// [`super::SpecRef::unkeyed`]).
    pub(crate) unkeyed: u8,
    /// The committed keys whose run recorded the row, sorted, each once.
    pub(crate) keys: Vec<SubstKeyId>,
}

/// A snapshot's made-by section: `specs()` rows, then token-less rows.
pub(super) type MadeBySection = (Vec<(SpecRefId, MadeBy)>, Vec<(TokenLessId, MadeBy)>);

impl MadeBy {
    fn add(&mut self, key: SubstKeyId) {
        if let Err(i) = self.keys.binary_search(&key) {
            self.keys.insert(i, key);
        }
    }

    fn merge(&mut self, other: &Self) {
        self.kind |= other.kind;
        self.unkeyed |= other.unkeyed;
        for &k in &other.keys {
            self.add(k);
        }
    }

    /// Remaps the makers through `remap`, keeping each once; `true` when the
    /// row had a maker and lost every one.
    fn remap(&mut self, remap: &dyn Fn(SubstKeyId) -> Option<SubstKeyId>) -> bool {
        let had = !self.keys.is_empty();
        let mut keys: Vec<SubstKeyId> = self.keys.iter().filter_map(|&k| remap(k)).collect();
        keys.sort_unstable();
        keys.dedup();
        self.keys = keys;
        had && self.keys.is_empty()
    }
}

/// Where the chain of `Subst` places of a key ends (§18.14.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NestedPlaceEnd {
    /// Some place, directly or through enclosing keys, is a construct.
    Construct,
    /// No construct is reached, and some key on the chain carries a
    /// `PLACE_INCOMPLETE` reason (fails closed).
    Reason,
    /// No construct or reason is reached, and the chain loops (a defect;
    /// fails closed).
    Cycle,
    /// The chain ends at a key with no place (a defect; fails closed).
    Dead,
}

impl NestedPlaceEnd {
    /// The better of two ends: construct, then reason, cycle, dead (the
    /// declaration order).
    const fn better(a: Self, b: Self) -> Self {
        if (b as u8) < (a as u8) { b } else { a }
    }

    /// The census spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Construct => "construct",
            Self::Reason => "reason",
            Self::Cycle => "cycle",
            Self::Dead => "dead",
        }
    }
}

/// The `census-operand-rows` counts (§18.14.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OperandRowCensus {
    /// Template-keyed rows with at least one maker.
    pub made: u64,
    /// Template-keyed rows with no maker and an `unkeyed` mark.
    pub unkeyed: u64,
    /// Template-keyed rows with neither (a defect).
    pub unattributed: u64,
}

impl WrittenRefs {
    /// Ordinary row `row` was recorded by a template-keyed substitution of
    /// `kind` (§18.9.2): it is a made-by row. No-op with keys off.
    pub fn note_template_keyed_spec(&mut self, row: SpecRefId, kind: SpecUnkeyedKind) {
        if self.subst_keys_on() {
            self.subst.spec_made_by.entry(row).or_default().kind |= kind.bit();
        }
    }

    /// The run of committed or repeated key `key` recorded template-keyed
    /// row `row` (a no-op for a row not noted as template-keyed).
    pub fn link_spec_made_by(&mut self, row: SpecRefId, key: SubstKeyId) {
        if let Some(m) = self.subst.spec_made_by.get_mut(&row) {
            m.add(key);
        }
    }

    /// The `SpecUnkeyedKind` bits of template-keyed row `row`, `None` for a
    /// row that is not template-keyed.
    pub fn spec_template_keyed(&self, row: SpecRefId) -> Option<u8> {
        self.subst.spec_made_by.get(&row).map(|m| m.kind)
    }

    /// The committed keys whose run recorded template-keyed row `row`,
    /// sorted, each once, whatever order the runs came in (§18.14.12).
    /// Empty for a row no key made.
    pub fn subst_spec_made_by(&self, row: SpecRefId) -> &[SubstKeyId] {
        self.subst.spec_made_by.get(&row).map_or(&[], |m| m.keys.as_slice())
    }

    /// Token-less row `id`, held by a template, was recorded by a
    /// template-keyed substitution of `kind` (§18.15). No-op with keys off.
    pub fn note_template_keyed_token_less(&mut self, id: TokenLessId, kind: SpecUnkeyedKind) {
        if self.subst_keys_on() {
            self.subst.token_less_made_by.entry(id).or_default().kind |= kind.bit();
        }
    }

    /// The run of key `key` recorded template-held token-less row `id`.
    pub fn link_token_less_made_by(&mut self, id: TokenLessId, key: SubstKeyId) {
        if let Some(m) = self.subst.token_less_made_by.get_mut(&id) {
            m.add(key);
        }
    }

    /// A template-keyed substitution of `kind` recorded token-less row `id`
    /// without a key (fails closed, as [`super::SpecRef::unkeyed`]).
    pub fn mark_token_less_unkeyed(&mut self, id: TokenLessId, kind: SpecUnkeyedKind) {
        if let Some(m) = self.subst.token_less_made_by.get_mut(&id) {
            m.unkeyed |= kind.bit();
        }
    }

    /// The `SpecUnkeyedKind` bits of template-held token-less row `id`,
    /// `None` for a row that is not template-keyed.
    pub fn token_less_template_keyed(&self, id: TokenLessId) -> Option<u8> {
        self.subst.token_less_made_by.get(&id).map(|m| m.kind)
    }

    /// The committed keys whose run recorded template-held token-less row
    /// `id`, sorted, each once (§18.14.12).
    pub fn subst_token_less_made_by(&self, id: TokenLessId) -> &[SubstKeyId] {
        self.subst.token_less_made_by.get(&id).map_or(&[], |m| m.keys.as_slice())
    }

    /// The `unkeyed` marks of template-held token-less row `id` (0 when
    /// none).
    pub fn token_less_unkeyed(&self, id: TokenLessId) -> u8 {
        self.subst.token_less_made_by.get(&id).map_or(0, |m| m.unkeyed)
    }

    /// Every live template-keyed `specs()` row with its kind bits and
    /// makers, unordered.
    pub fn spec_made_by_rows(&self) -> impl Iterator<Item = (SpecRefId, u8, &[SubstKeyId])> + '_ {
        self.subst.spec_made_by.iter().filter_map(|(&row, m)| {
            let r = self.specs.get(row.index())?;
            (r.flags & SPEC_DEAD == 0).then_some((row, m.kind, m.keys.as_slice()))
        })
    }

    /// Every live template-held token-less row with its kind bits, marks
    /// and makers, unordered.
    pub fn token_less_made_by_rows(
        &self,
    ) -> impl Iterator<Item = (TokenLessId, u8, u8, &[SubstKeyId])> + '_ {
        self.subst.token_less_made_by.iter().filter_map(|(&id, m)| {
            let r = self.token_less.get(id.index())?;
            (r.flags & TOKEN_LESS_DEAD == 0).then_some((id, m.kind, m.unkeyed, m.keys.as_slice()))
        })
    }

    /// Row `from` merged into row `to` ([`Self::update_spec`]): `to` keeps
    /// the union of their makers.
    pub(super) fn merge_spec_made_by(&mut self, from: SpecRefId, to: SpecRefId) {
        if let Some(m) = self.subst.spec_made_by.remove(&from) {
            self.subst.spec_made_by.entry(to).or_default().merge(&m);
        }
    }

    /// Row `row` is no longer template-keyed (moved to a specialization).
    pub(super) fn forget_spec_made_by(&mut self, row: SpecRefId) {
        self.subst.spec_made_by.remove(&row);
    }

    /// Token-less row `id` is no longer held by a template.
    pub(super) fn forget_token_less_made_by(&mut self, id: TokenLessId) {
        self.subst.token_less_made_by.remove(&id);
    }

    /// [`Self::truncate`]'s part: drops the rows of truncated token-less ids
    /// (`tl_len` and up) and remaps the makers through the compacted keys
    /// (`key_remap`). A row that loses every maker gets its `unkeyed` mark
    /// (fails closed).
    pub(super) fn truncate_made_by(
        &mut self,
        key_remap: Option<&[Option<SubstKeyId>]>,
        tl_len: usize,
    ) {
        let t = &mut self.subst;
        t.token_less_made_by.retain(|id, _| id.index() < tl_len);
        let Some(map) = key_remap else { return };
        let remap = |k: SubstKeyId| map.get(k.index()).copied().flatten();
        let mut lost: Vec<(SpecRefId, u8)> = Vec::new();
        for (&row, m) in &mut t.spec_made_by {
            if m.remap(&remap) {
                lost.push((row, m.kind));
            }
        }
        for m in t.token_less_made_by.values_mut() {
            if m.remap(&remap) {
                m.unkeyed |= m.kind;
            }
        }
        for (row, kind) in lost {
            if let Some(r) = self.specs.get_mut(row.index()) {
                r.unkeyed |= kind;
            }
        }
    }

    /// Where each key's chain of `Subst` places ends, by key index, `None`
    /// for a key that has a construct place or no place at all (only keys
    /// whose places are all `Subst` are nested, §18.14.12). A key's end is
    /// the best end any chain from it reaches: `Cycle` only when a cycle is
    /// reachable and no construct or reason is. Computed per strongly
    /// connected component (iterative Tarjan), so the result does not depend
    /// on key order. O(keys + links); no recursion.
    pub fn nested_place_ends(&self) -> Vec<Option<NestedPlaceEnd>> {
        const UNSEEN: u32 = u32::MAX;
        let n = self.subst.keys.len();
        let places = |k: usize| self.subst_attempt_places(SubstKeyId::from_index(k));
        let parent = |k: usize, i: usize| match places(k)[i] {
            SelectionPlace::Subst(o) if o.index() < n => Some(o.index()),
            _ => None,
        };
        let own = |k: usize| self.own_place_end(SubstKeyId::from_index(k));
        let better = NestedPlaceEnd::better;
        let mut index = vec![UNSEEN; n];
        let mut low = vec![0u32; n];
        let mut on_stack = vec![false; n];
        // The component each finished key belongs to (its root's index).
        let mut comp = vec![UNSEEN; n];
        let mut end = vec![NestedPlaceEnd::Dead; n];
        let mut members: Vec<usize> = Vec::new();
        let mut next = 0u32;
        for root in 0..n {
            if index[root] != UNSEEN {
                continue;
            }
            // Iterative DFS: (key, next place position).
            let mut call: Vec<(usize, usize)> = vec![(root, 0)];
            index[root] = next;
            low[root] = next;
            next += 1;
            members.push(root);
            on_stack[root] = true;
            while let Some(&mut (k, ref mut i)) = call.last_mut() {
                if *i < places(k).len() {
                    let pos = *i;
                    *i += 1;
                    let Some(p) = parent(k, pos) else { continue };
                    if index[p] == UNSEEN {
                        index[p] = next;
                        low[p] = next;
                        next += 1;
                        members.push(p);
                        on_stack[p] = true;
                        call.push((p, 0));
                    } else if on_stack[p] {
                        low[k] = low[k].min(index[p]);
                    }
                    continue;
                }
                call.pop();
                if let Some(&(caller, _)) = call.last() {
                    low[caller] = low[caller].min(low[k]);
                }
                if low[k] != index[k] {
                    continue;
                }
                // `k` roots a component; every component it reaches is
                // already finished.
                let at = members.iter().rposition(|&m| m == k).expect("root on the stack");
                let id = index[k];
                for &m in &members[at..] {
                    on_stack[m] = false;
                    comp[m] = id;
                }
                let mut best = NestedPlaceEnd::Dead;
                let mut cyclic = members.len() - at > 1;
                for &m in &members[at..] {
                    best = better(best, own(m));
                    for pos in 0..places(m).len() {
                        match parent(m, pos) {
                            Some(p) if comp[p] == id => cyclic = true,
                            Some(p) => best = better(best, end[p]),
                            None => {}
                        }
                    }
                }
                if cyclic {
                    best = better(best, NestedPlaceEnd::Cycle);
                }
                for &m in &members[at..] {
                    end[m] = best;
                }
                members.truncate(at);
            }
        }
        (0..n)
            .map(|k| {
                let places = places(k);
                (!places.is_empty() && places.iter().all(|p| matches!(p, SelectionPlace::Subst(_))))
                    .then_some(end[k])
            })
            .collect()
    }

    /// Where key `id`'s own places end its chain: a construct, else its
    /// reason, else nowhere (`Dead`).
    fn own_place_end(&self, id: SubstKeyId) -> NestedPlaceEnd {
        if self.subst_attempt_places(id).iter().any(|p| !matches!(p, SelectionPlace::Subst(_))) {
            NestedPlaceEnd::Construct
        } else if self.subst_place_incomplete(id).is_some() {
            NestedPlaceEnd::Reason
        } else {
            NestedPlaceEnd::Dead
        }
    }

    /// The `census-operand-rows` counts over the live template-keyed rows
    /// that bind a declaration or a builtin (§18.14.12).
    pub fn operand_row_census(&self) -> OperandRowCensus {
        self.operand_row_census_with(&|_| false)
    }

    /// [`Self::operand_row_census`], where a live row that binds and whose
    /// owner satisfies `template_owner` (a template declaration) but was
    /// never noted as template-keyed also counts as unattributed: a path
    /// that recorded it skipped the note (§18.14.12).
    pub fn operand_row_census_with(
        &self,
        template_owner: &dyn Fn(DeclId) -> bool,
    ) -> OperandRowCensus {
        let mut c = OperandRowCensus::default();
        c.unattributed += self.unnoted_template_rows(template_owner).count() as u64;
        let mut count = |made: bool, unkeyed: bool| {
            if made {
                c.made += 1;
            } else if unkeyed {
                c.unkeyed += 1;
            } else {
                c.unattributed += 1;
            }
        };
        for (row, _, keys) in self.spec_made_by_rows() {
            let r = self.spec(row);
            if r.entity.is_some() || r.flags & SPEC_BUILTIN != 0 {
                count(!keys.is_empty(), r.unkeyed != 0);
            }
        }
        for (id, _, unkeyed, keys) in self.token_less_made_by_rows() {
            let r = self.token_less(id);
            if r.entity.is_some() || r.how == RefLookup::Builtin {
                count(!keys.is_empty(), unkeyed != 0);
            }
        }
        c
    }

    /// The live rows that bind, whose owner satisfies `template_owner`,
    /// and that were never noted as template-keyed: each is a recording
    /// path that skipped the note (a defect, §18.14.12). None when part of
    /// the table comes from a producer that recorded no keys (a PCH prefix
    /// or a module image made without them): its rows could not be noted,
    /// and that gap ([`Unrecorded::PrefixKeys`], [`Unrecorded::ModuleKeys`])
    /// already fails them closed.
    pub fn unnoted_template_rows<'a>(
        &'a self,
        template_owner: &'a dyn Fn(DeclId) -> bool,
    ) -> impl Iterator<Item = SpecRefId> + 'a {
        let keyless_producer = self
            .unrecorded
            .iter()
            .any(|u| matches!(u, Unrecorded::PrefixKeys { .. } | Unrecorded::ModuleKeys { .. }));
        self.specs().filter_map(move |(id, r)| {
            (!keyless_producer
                && (r.entity.is_some() || r.flags & SPEC_BUILTIN != 0)
                && !self.subst.spec_made_by.contains_key(&id)
                && template_owner(r.spec))
            .then_some(id)
        })
    }

    /// The made-by section of a snapshot: the live template-keyed rows,
    /// strictly sorted by row; token-less ids through `tl_remap` (live rows
    /// renumbered).
    pub(super) fn made_by_section(
        &self,
        tl_remap: &dyn Fn(TokenLessId) -> Option<TokenLessId>,
    ) -> MadeBySection {
        let mut specs: Vec<(SpecRefId, MadeBy)> = self
            .spec_made_by_rows()
            .map(|(row, _, _)| (row, self.subst.spec_made_by[&row].clone()))
            .collect();
        specs.sort_unstable_by_key(|&(row, _)| row);
        let mut tl: Vec<(TokenLessId, MadeBy)> = self
            .token_less_made_by_rows()
            .filter_map(|(id, _, _, _)| {
                Some((tl_remap(id)?, self.subst.token_less_made_by[&id].clone()))
            })
            .collect();
        tl.sort_unstable_by_key(|&(id, _)| id);
        (specs, tl)
    }

    /// Restores a snapshot's made-by section; `Err` when it is out of
    /// order, names a dead or out-of-range row or key, or holds a mark
    /// outside the mask.
    pub(super) fn restore_made_by(
        &mut self,
        specs: &[(SpecRefId, MadeBy)],
        token_less: &[(TokenLessId, MadeBy)],
    ) -> Result<(), &'static str> {
        if !self.subst.on && (!specs.is_empty() || !token_less.is_empty()) {
            return Err("made-by links without keys");
        }
        if !specs.windows(2).all(|w| w[0].0 < w[1].0)
            || !token_less.windows(2).all(|w| w[0].0 < w[1].0)
        {
            return Err("made-by links out of order");
        }
        let nkeys = self.subst.keys.len();
        let ok = |m: &MadeBy| {
            m.kind != 0
                && m.kind & !super::SPEC_UNKEYED_MASK == 0
                && m.unkeyed & !super::SPEC_UNKEYED_MASK == 0
                && m.keys.windows(2).all(|w| w[0] < w[1])
                && m.keys.iter().all(|k| k.index() < nkeys)
        };
        for (row, m) in specs {
            if !ok(m) || self.specs.get(row.index()).is_none_or(|r| r.flags & SPEC_DEAD != 0) {
                return Err("bad made-by row");
            }
            self.subst.spec_made_by.insert(*row, m.clone());
        }
        for (id, m) in token_less {
            if !ok(m)
                || !self
                    .token_less
                    .get(id.index())
                    .is_some_and(|r| r.flags & TOKEN_LESS_DEAD == 0 && r.spec.is_some())
            {
                return Err("bad made-by token-less row");
            }
            self.subst.token_less_made_by.insert(*id, m.clone());
        }
        Ok(())
    }

    /// Imports one made-by row from another unit's image: its `kind` and
    /// `unkeyed` bits and the makers that imported. A row whose maker was
    /// left out of the image or did not import (`lost`) gets its `unkeyed`
    /// mark (fails closed, §18.14.12).
    pub fn import_spec_made_by(
        &mut self,
        row: SpecRefId,
        kind: u8,
        unkeyed: u8,
        keys: &[SubstKeyId],
        lost: bool,
    ) {
        let mask = super::SPEC_UNKEYED_MASK;
        if !self.subst_keys_on() || kind & mask == 0 {
            return;
        }
        let m = self.subst.spec_made_by.entry(row).or_default();
        m.kind |= kind & mask;
        for &k in keys {
            m.add(k);
        }
        let marks = (unkeyed | if lost { kind } else { 0 }) & mask;
        if marks != 0 {
            let _ = self.update_spec(row, |r| r.unkeyed |= marks);
        }
    }

    /// As [`Self::import_spec_made_by`], for a template-held token-less row.
    pub fn import_token_less_made_by(
        &mut self,
        id: TokenLessId,
        kind: u8,
        unkeyed: u8,
        keys: &[SubstKeyId],
        lost: bool,
    ) {
        let mask = super::SPEC_UNKEYED_MASK;
        if !self.subst_keys_on() || kind & mask == 0 {
            return;
        }
        let m = self.subst.token_less_made_by.entry(id).or_default();
        m.kind |= kind & mask;
        m.unkeyed |= (unkeyed | if lost { kind } else { 0 }) & mask;
        for &k in keys {
            m.add(k);
        }
    }

    /// The made-by kind bits of `id` as a [`SpecUnkeyedKind`] (the first
    /// set bit), for a replay that re-records the row.
    pub fn spec_template_kind(&self, row: SpecRefId) -> Option<SpecUnkeyedKind> {
        let bits = self.spec_template_keyed(row)?;
        SpecUnkeyedKind::ALL.into_iter().find(|k| bits & k.bit() != 0)
    }
}

/// The rows a key made, for its block in the dump (§18.14.12): a reverse
/// index built once per dump.
pub(super) fn made_by_reverse(
    refs: &WrittenRefs,
) -> FxHashMap<SubstKeyId, (Vec<SpecRefId>, Vec<TokenLessId>)> {
    let mut by_key: FxHashMap<SubstKeyId, (Vec<SpecRefId>, Vec<TokenLessId>)> =
        FxHashMap::default();
    for (row, _, keys) in refs.spec_made_by_rows() {
        for &k in keys {
            by_key.entry(k).or_default().0.push(row);
        }
    }
    for (id, _, _, keys) in refs.token_less_made_by_rows() {
        for &k in keys {
            by_key.entry(k).or_default().1.push(id);
        }
    }
    by_key
}

#[cfg(test)]
mod tests {
    use super::super::{
        PlaceIncomplete, REF_DEPENDENT, RefQualifier, RefRole, SpecRef, SubstKind, SubstOutcome,
        SubstRef, WrittenRef, WrittenRefId,
    };
    use super::*;
    use crate::ids::ArgListId;
    use kiln_source::{Loc, Span};

    fn table() -> WrittenRefs {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_keys_on(true);
        t
    }

    fn dep_entry(t: &mut WrittenRefs) -> WrittenRefId {
        t.push(WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags: REF_DEPENDENT,
            extra_flags: 0,
            how: RefLookup::None,
        })
        .expect("on")
    }

    fn spec_row(entry: WrittenRefId, entity: u32) -> SpecRef {
        SpecRef {
            entry,
            spec: DeclId::new(3),
            entity: Some(DeclId::new(entity)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed: 0,
        }
    }

    fn key(t: &mut WrittenRefs, n: u32) -> SubstKeyId {
        t.commit_subst(
            SubstKind::Alias,
            SubstOutcome::Substituted,
            DeclId::new(3),
            ArgListId::new(n),
            0,
            &[],
            &[],
        )
        .expect("new key")
    }

    /// A row's makers are a set: sorted, each once, whatever order the runs
    /// (first runs, cache hits, `Skip` repeats) came in.
    #[test]
    fn makers_are_a_sorted_set_in_any_order() {
        let mut makers = Vec::new();
        for order in [[2, 0, 2, 1], [1, 2, 0, 0]] {
            let mut t = table();
            let e = dep_entry(&mut t);
            let row = t.push_spec(spec_row(e, 7));
            let other = t.push_spec(spec_row(e, 8));
            let keys: Vec<SubstKeyId> = (1..=3).map(|n| key(&mut t, n)).collect();
            t.note_template_keyed_spec(row, SpecUnkeyedKind::Alias);
            for i in order {
                t.link_spec_made_by(row, keys[i]);
                // A row not noted as template-keyed takes no maker.
                t.link_spec_made_by(other, keys[i]);
            }
            assert_eq!(t.subst_spec_made_by(row), keys.as_slice());
            assert_eq!(t.subst_spec_made_by(other), &[]);
            assert_eq!(t.spec_template_kind(row), Some(SpecUnkeyedKind::Alias));
            assert_eq!(
                t.operand_row_census(),
                OperandRowCensus { made: 1, unkeyed: 0, unattributed: 0 }
            );
            makers.push(t.subst_spec_made_by(row).to_vec());
        }
        assert_eq!(makers[0], makers[1]);
    }

    /// With keys off nothing is noted; a noted row with neither maker nor
    /// mark is `unattributed`, and its mark makes it `unkeyed`.
    #[test]
    fn census_counts_made_unkeyed_and_unattributed() {
        let mut off = WrittenRefs::default();
        off.set_on(true);
        let e = dep_entry(&mut off);
        let row = off.push_spec(spec_row(e, 7));
        off.note_template_keyed_spec(row, SpecUnkeyedKind::Alias);
        assert_eq!(off.spec_template_keyed(row), None);

        let mut t = table();
        let e = dep_entry(&mut t);
        let row = t.push_spec(spec_row(e, 7));
        t.note_template_keyed_spec(row, SpecUnkeyedKind::DefaultArg);
        assert_eq!(t.operand_row_census().unattributed, 1);
        let row = t.update_spec(row, |r| r.unkeyed |= SpecUnkeyedKind::DefaultArg.bit());
        assert_eq!(
            t.operand_row_census(),
            OperandRowCensus { made: 0, unkeyed: 1, unattributed: 0 }
        );
        assert_eq!(t.spec_template_keyed(row), Some(SpecUnkeyedKind::DefaultArg.bit()));
    }

    /// A row a template owns that no path noted as template-keyed counts as
    /// unattributed once the census knows the template owners; a noted
    /// row, a row of another owner and a row that binds nothing do not.
    #[test]
    fn census_counts_an_unnoted_template_row_as_unattributed() {
        let mut t = table();
        let e = dep_entry(&mut t);
        let noted = t.push_spec(spec_row(e, 7));
        t.note_template_keyed_spec(noted, SpecUnkeyedKind::Alias);
        let k1 = key(&mut t, 1);
        t.link_spec_made_by(noted, k1);
        let unnoted = t.push_spec(spec_row(e, 8));
        let _ = t.push_spec(SpecRef { spec: DeclId::new(4), ..spec_row(e, 9) });
        let _ = t.push_spec(SpecRef { entity: None, ..spec_row(e, 10) });
        let template = |d: DeclId| d == DeclId::new(3);
        assert_eq!(t.unnoted_template_rows(&template).collect::<Vec<_>>(), [unnoted]);
        assert_eq!(
            t.operand_row_census_with(&template),
            OperandRowCensus { made: 1, unkeyed: 0, unattributed: 1 }
        );
        assert_eq!(
            t.operand_row_census(),
            OperandRowCensus { made: 1, unkeyed: 0, unattributed: 0 }
        );
        // A prefix made without keys could not note its rows; its gap
        // already fails them closed.
        t.note_unrecorded_keys(Unrecorded::PrefixKeys { files: 1 });
        assert_eq!(t.unnoted_template_rows(&template).count(), 0);
    }

    /// A row merged into an equal one (`update_spec`) gives it its makers.
    #[test]
    fn a_merged_row_keeps_the_union_of_makers() {
        let mut t = table();
        let e = dep_entry(&mut t);
        let a = t.push_spec(spec_row(e, 7));
        let b = t.push_spec(spec_row(e, 8));
        let k1 = key(&mut t, 1);
        let k2 = key(&mut t, 2);
        t.note_template_keyed_spec(a, SpecUnkeyedKind::Alias);
        t.note_template_keyed_spec(b, SpecUnkeyedKind::Alias);
        t.link_spec_made_by(a, k2);
        t.link_spec_made_by(b, k1);
        let merged = t.update_spec(b, |r| r.entity = Some(DeclId::new(7)));
        assert_eq!(merged, a);
        assert_eq!(t.subst_spec_made_by(a), &[k1, k2]);
        assert_eq!(t.spec_made_by_rows().count(), 1);
    }

    /// A rollback that drops a maker key remaps the others; a row left with
    /// no maker gets its `unkeyed` mark (fails closed).
    #[test]
    fn truncate_remaps_makers_and_marks_a_row_that_lost_them() {
        let mut t = table();
        let first = dep_entry(&mut t);
        let kept_row = t.push_spec(spec_row(first, 7));
        let lost_row = t.push_spec(spec_row(first, 8));
        let mark = t.mark(5);
        let second = dep_entry(&mut t);
        let row = |entry| SubstRef {
            entry,
            entity: Some(DeclId::new(9)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        let done = SubstOutcome::Substituted;
        let alias = SubstKind::Alias;
        let dropped = t
            .commit_subst(alias, done, DeclId::new(3), ArgListId::new(1), 0, &[row(second)], &[])
            .unwrap();
        let kept = key(&mut t, 2);
        for r in [kept_row, lost_row] {
            t.note_template_keyed_spec(r, SpecUnkeyedKind::Alias);
            t.link_spec_made_by(r, dropped);
        }
        t.link_spec_made_by(kept_row, kept);
        t.truncate(mark);
        assert_eq!(t.subst_key_len(), 1);
        assert_eq!(t.subst_spec_made_by(kept_row), &[SubstKeyId::from_index(0)]);
        assert_eq!(t.spec(kept_row).unkeyed, 0);
        assert_eq!(t.subst_spec_made_by(lost_row), &[]);
        assert_eq!(t.spec(lost_row).unkeyed, SpecUnkeyedKind::Alias.bit());
        assert_eq!(
            t.operand_row_census(),
            OperandRowCensus { made: 1, unkeyed: 1, unattributed: 0 }
        );
    }

    /// The end of each nested key's `Subst` chain: a construct, a key with
    /// a reason, a cycle, or a key with no place.
    #[test]
    fn nested_place_ends_construct_reason_cycle_and_dead() {
        let mut t = table();
        let e = dep_entry(&mut t);
        let k: Vec<SubstKeyId> = (1..=8).map(|n| key(&mut t, n)).collect();
        let link = |t: &mut WrittenRefs, place, key| t.restore_selection_attempt_link(place, key);
        // k0 at the construct; k1 under k0 and under the cycle (k2, k3):
        // the construct wins.
        link(&mut t, SelectionPlace::Written(e), k[0]);
        link(&mut t, SelectionPlace::Subst(k[0]), k[1]);
        link(&mut t, SelectionPlace::Subst(k[2]), k[1]);
        link(&mut t, SelectionPlace::Subst(k[3]), k[2]);
        link(&mut t, SelectionPlace::Subst(k[2]), k[3]);
        // k4 under k5, which has no place.
        link(&mut t, SelectionPlace::Subst(k[5]), k[4]);
        // k6 under k7, which has no place but a reason.
        link(&mut t, SelectionPlace::Subst(k[7]), k[6]);
        t.note_place_incomplete(k[7], PlaceIncomplete::ParentOmitted);
        let (construct, cycle) = (Some(NestedPlaceEnd::Construct), Some(NestedPlaceEnd::Cycle));
        let (dead, reason) = (Some(NestedPlaceEnd::Dead), Some(NestedPlaceEnd::Reason));
        assert_eq!(
            t.nested_place_ends(),
            [None, construct, cycle, cycle, dead, None, reason, None]
        );
        assert_eq!(t.subst_place_incomplete(k[7]), Some(PlaceIncomplete::ParentOmitted));
        assert_eq!(PlaceIncomplete::ParentOmitted.reason_spelling(), Some("parent-omitted"));
        assert_eq!(PlaceIncomplete::from_u8(9), Some(PlaceIncomplete::ParentOmitted));
        // Every reason has its place in the severity order and its wire tag;
        // `Misheaded` (tag 10) outranks all others (WP-5067).
        for (rank, r) in PlaceIncomplete::ALL.into_iter().enumerate() {
            assert_eq!(r.rank(), rank);
            assert_eq!(PlaceIncomplete::from_u8(r as u8), Some(r));
        }
        assert_eq!(PlaceIncomplete::Misheaded as u8, 10);
        assert_eq!(PlaceIncomplete::ALL.iter().min(), Some(&PlaceIncomplete::Misheaded));
        assert_eq!(PlaceIncomplete::Misheaded.reason_spelling(), Some("misheaded"));
        assert!(!PlaceIncomplete::Misheaded.is_exempt());
    }

    /// A cycle `ka <-> kb` where `ka` also reaches a construct through `kc`:
    /// both cycle members end at the construct, whichever key comes first.
    #[test]
    fn nested_place_ends_do_not_depend_on_key_order() {
        for flip in [false, true] {
            let mut t = table();
            let e = dep_entry(&mut t);
            let k: Vec<SubstKeyId> = (1..=3).map(|n| key(&mut t, n)).collect();
            let (ka, kb, kc) = if flip { (k[1], k[0], k[2]) } else { (k[0], k[1], k[2]) };
            t.restore_selection_attempt_link(SelectionPlace::Written(e), kc);
            t.restore_selection_attempt_link(SelectionPlace::Subst(kb), ka);
            t.restore_selection_attempt_link(SelectionPlace::Subst(kc), ka);
            t.restore_selection_attempt_link(SelectionPlace::Subst(ka), kb);
            let ends = t.nested_place_ends();
            assert_eq!(ends[ka.index()], Some(NestedPlaceEnd::Construct), "flip={flip}");
            assert_eq!(ends[kb.index()], Some(NestedPlaceEnd::Construct), "flip={flip}");
            assert_eq!(ends[kc.index()], None, "flip={flip}");
        }
    }

    /// The snapshot section restores to the same links, and a malformed one
    /// is refused.
    #[test]
    fn made_by_section_round_trips_and_rejects_bad_sections() {
        let mut t = table();
        let e = dep_entry(&mut t);
        let alias_row = t.push_spec(spec_row(e, 7));
        let nttp_row = t.push_spec(spec_row(e, 8));
        let k1 = key(&mut t, 1);
        let k2 = key(&mut t, 2);
        t.note_template_keyed_spec(alias_row, SpecUnkeyedKind::Alias);
        t.note_template_keyed_spec(nttp_row, SpecUnkeyedKind::NttpType);
        t.link_spec_made_by(alias_row, k2);
        t.link_spec_made_by(alias_row, k1);
        let (specs, tl) = t.made_by_section(&|id| Some(id));
        assert_eq!(specs.len(), 2);
        assert!(specs[0].0 < specs[1].0);
        assert_eq!(specs[0].1.keys, [k1, k2]);

        let fresh = |t: &WrittenRefs| {
            let mut c = t.clone();
            c.subst.spec_made_by.clear();
            c.subst.token_less_made_by.clear();
            c
        };
        let mut back = fresh(&t);
        assert_eq!(back.restore_made_by(&specs, &tl), Ok(()));
        assert_eq!(back.subst_spec_made_by(alias_row), &[k1, k2]);
        assert_eq!(back.spec_template_keyed(nttp_row), Some(SpecUnkeyedKind::NttpType.bit()));

        let bad = |why: &str, specs: Vec<(SpecRefId, MadeBy)>| {
            assert!(fresh(&t).restore_made_by(&specs, &[]).is_err(), "{why}");
        };
        let mut s = specs.clone();
        s.swap(0, 1);
        bad("rows out of order", s);
        let mut s = specs.clone();
        s[0].1.keys = vec![k2, k1];
        bad("makers out of order", s);
        let mut s = specs.clone();
        s[0].1.keys.push(SubstKeyId::from_index(99));
        bad("maker out of range", s);
        let mut s = specs.clone();
        s[0].1.kind = 0;
        bad("no kind", s);
        let mut s = specs.clone();
        s[0].1.unkeyed = 0x80;
        bad("mark outside the mask", s);
        let mut s = specs.clone();
        s[0].0 = SpecRefId::from_index(99);
        bad("row out of range", s);
        let mut off = fresh(&t);
        off.set_keys_on(false);
        assert!(off.restore_made_by(&specs, &[]).is_err(), "links without keys");
    }
}
