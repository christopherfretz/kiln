//! The candidates name lookup gave overload resolution for a call or an
//! operator, selected or not (spec/ast.md §18.13.11, WP-5763).
//!
//! The set is what the lookups of the resolution itself found: the
//! declarations of the unqualified or qualified lookup, and those of
//! argument-dependent lookup, before arity, template argument deduction,
//! constraints and viability. A candidate whose deduction fails is in it.
//!
//! Layout: the argument-dependent part is a field of the row's interned
//! associated set ([`AdlSet::found`]), so every kind of row that has one
//! carries it. The ordinary part of a main row and of a token-less
//! selection is held here, one interned found set per row, sorted by row;
//! a per-specialization or keyed row's is its entry's definition-context
//! found set (§18.12), which is held already. Recording off allocates
//! nothing.

use std::fmt::Write as _;

use super::{
    AdlSetId, FOUND_DEPENDENT_BASE, FOUND_INCOMPLETE, FOUND_INCOMPLETE_DEPTH,
    FOUND_INCOMPLETE_TEMPLATE_ID, FOUND_INCOMPLETE_UNMAPPED, FOUND_INCOMPLETE_UNRECORDED,
    FOUND_INCOMPLETE_UNSEARCHED, FOUND_UNRESOLVED_USING, FoundDecl, FoundSet, FoundSetId,
    REF_DEPENDENT, ROUTES_COMPLETE, RouteSetId, SpecRef, SubstKeyId, SubstRef,
    TOKEN_LESS_DEPENDENT, TokenLessId, WrittenRefId, WrittenRefs,
};
use kiln_source::Loc;

use crate::ids::DeclId;
use crate::mem::MemRow;

/// The causes of an incomplete set with their words in a dump, in the order
/// of [`WrittenRefs::incomplete_candidate_rows`].
pub const FOUND_INCOMPLETE_CAUSES: [(u8, &str); 5] = [
    (FOUND_INCOMPLETE_UNMAPPED, "unmapped"),
    (FOUND_INCOMPLETE_UNRECORDED, "unrecorded"),
    (FOUND_INCOMPLETE_TEMPLATE_ID, "template-id"),
    (FOUND_INCOMPLETE_DEPTH, "depth"),
    (FOUND_INCOMPLETE_UNSEARCHED, "unsearched"),
];

/// The ordinary candidates per row (see the module documentation).
#[derive(Clone, Debug, Default)]
pub(super) struct CandidateTable {
    /// Per main row, strictly sorted by row.
    pub(super) rows: Vec<(WrittenRefId, FoundSetId)>,
    /// Per token-less selection, strictly sorted by selection.
    pub(super) token_less: Vec<(TokenLessId, FoundSetId)>,
}

/// How a dump writes a place and a declaration.
pub(super) type Printers<'a> = (&'a dyn Fn(Loc) -> String, &'a dyn Fn(DeclId, &mut String));

/// The candidates lookup found for one resolved call or operator
/// (spec/ast.md §18.13.11): [`WrittenRefs::call_candidates`] and the
/// accessors beside it. No value at all means "not recorded", never "only
/// the selected one".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallCandidates<'a> {
    /// What the unqualified or qualified lookup found; `None` when none
    /// was made (a protocol function found by argument-dependent lookup
    /// alone).
    pub ordinary: Option<FoundSet<'a>>,
    /// What argument-dependent lookup found, whether ordinary lookup found
    /// it too or not; `None` when it was not made.
    pub argument_dependent: Option<FoundSet<'a>>,
    /// The places behind [`FOUND_INCOMPLETE_UNSEARCHED`]
    /// ([`super::AdlSet::unsearched`]); empty with the bit set: anywhere.
    pub unsearched: &'a [DeclId],
}

impl<'a> CallCandidates<'a> {
    /// The [`FoundSet::flags`] bits that say why a candidate can be
    /// missing (0: every candidate is listed): the `FOUND_INCOMPLETE_*`
    /// causes, and for the definition-context set of a dependent call a
    /// dependent base or using-declarator.
    #[must_use]
    pub fn incomplete(&self) -> u8 {
        const OPEN: u8 = FOUND_INCOMPLETE | FOUND_DEPENDENT_BASE | FOUND_UNRESOLVED_USING;
        [self.ordinary, self.argument_dependent].iter().flatten().fold(0, |f, s| f | s.flags) & OPEN
    }

    /// Every candidate, the ordinary ones first; one that both lookups
    /// found is listed twice.
    pub fn iter(&self) -> impl Iterator<Item = FoundDecl> + 'a {
        let all: [&'a [FoundDecl]; 2] =
            [self.ordinary, self.argument_dependent].map(|s| s.map_or(&[][..], |s| s.decls));
        all.into_iter().flatten().copied()
    }
}

/// Sets the entry of `id` in `v` (sorted by id; an append when `id` is the
/// newest).
fn put<K: Copy + Ord>(v: &mut Vec<(K, FoundSetId)>, id: K, s: FoundSetId) {
    match v.last() {
        Some(&(last, _)) if last >= id => match v.binary_search_by_key(&id, |e| e.0) {
            Ok(k) => v[k].1 = s,
            Err(k) => v.insert(k, (id, s)),
        },
        _ => v.push((id, s)),
    }
}

fn get<K: Copy + Ord>(v: &[(K, FoundSetId)], id: K) -> Option<FoundSetId> {
    v.binary_search_by_key(&id, |e| e.0).ok().map(|k| v[k].1)
}

impl WrittenRefs {
    /// Records what the unqualified or qualified lookup of the resolved
    /// call or operator `id` found.
    pub fn set_ordinary_candidates(&mut self, id: WrittenRefId, s: FoundSetId) {
        if self.on {
            put(&mut self.candidates.rows, id, s);
        }
    }

    /// The same for the token-less selection `id`.
    pub fn set_token_less_ordinary_candidates(&mut self, id: TokenLessId, s: FoundSetId) {
        if self.on {
            put(&mut self.candidates.token_less, id, s);
        }
    }

    /// The recorded ordinary candidates of main row `id`, by set id.
    #[must_use]
    pub fn ordinary_candidates(&self, id: WrittenRefId) -> Option<FoundSetId> {
        get(&self.candidates.rows, id)
    }

    /// The recorded ordinary candidates of token-less selection `id`, by
    /// set id.
    #[must_use]
    pub fn token_less_ordinary_candidates(&self, id: TokenLessId) -> Option<FoundSetId> {
        get(&self.candidates.token_less, id)
    }

    /// The recorded ordinary candidates of every main row that has some,
    /// sorted by row.
    #[must_use]
    pub fn ordinary_candidate_rows(&self) -> &[(WrittenRefId, FoundSetId)] {
        &self.candidates.rows
    }

    /// The same of the token-less selections.
    #[must_use]
    pub fn token_less_ordinary_candidate_rows(&self) -> &[(TokenLessId, FoundSetId)] {
        &self.candidates.token_less
    }

    fn candidates_of(
        &self,
        ordinary: Option<FoundSetId>,
        adl: Option<AdlSetId>,
    ) -> Option<CallCandidates<'_>> {
        let found = |s: FoundSetId| self.found_set(s);
        // An associated set without its found set: a lookup whose result
        // no site recorded. Nothing is answered for it.
        let (adl, unsearched) = match adl.map(|a| self.adl_set_of(a)) {
            Some(a) => (Some(a.found()?), a.unsearched()),
            None => (None, &[][..]),
        };
        (ordinary.is_some() || adl.is_some()).then(|| CallCandidates {
            ordinary: ordinary.map(found),
            argument_dependent: adl.map(found),
            unsearched,
        })
    }

    /// The candidates of the call or operator main row `id` names
    /// (spec/ast.md §18.13.11). `None`: not recorded for this row, which
    /// says nothing about them: a name that is not called, a call of a
    /// class member, a constructor, a dependent entry (its rows answer).
    #[must_use]
    pub fn call_candidates(&self, id: WrittenRefId) -> Option<CallCandidates<'_>> {
        if self.entries.get(id.index())?.flags & REF_DEPENDENT != 0 {
            return None;
        }
        self.candidates_of(self.ordinary_candidates(id), self.adl_set_id(id))
    }

    /// The candidates of per-specialization row `r`: its entry's
    /// definition-context set and what the instantiation's
    /// argument-dependent lookup found. `None`: not recorded.
    #[must_use]
    pub fn spec_call_candidates(&self, r: &SpecRef) -> Option<CallCandidates<'_>> {
        self.dependent_call_candidates(r.entry, r.adl)
    }

    /// The candidates of keyed row `r` (§18.14), as
    /// [`Self::spec_call_candidates`].
    #[must_use]
    pub fn subst_call_candidates(&self, r: &SubstRef) -> Option<CallCandidates<'_>> {
        self.dependent_call_candidates(r.entry, r.adl)
    }

    /// A dependent call's row: recorded exactly when its instantiation ran
    /// argument-dependent lookup. Without it the definition's set can be
    /// that of a member call or of a name that is not called, and the row
    /// does not tell them apart.
    fn dependent_call_candidates(
        &self,
        entry: WrittenRefId,
        adl: Option<AdlSetId>,
    ) -> Option<CallCandidates<'_>> {
        adl?;
        self.candidates_of(self.found_set_id(entry), adl)
    }

    /// The candidates of the token-less selection `id` (§18.15): the
    /// operators of a range-based `for`, a defaulted comparison and an
    /// `await`, and the `begin`, `end` and `get` functions. `None`: not
    /// recorded.
    #[must_use]
    pub fn token_less_call_candidates(&self, id: TokenLessId) -> Option<CallCandidates<'_>> {
        let r = self.token_less.get(id.index())?;
        if r.flags & TOKEN_LESS_DEPENDENT != 0 {
            // It has neither part: those of its instantiations have.
            return None;
        }
        self.candidates_of(self.token_less_ordinary_candidates(id), r.adl)
    }

    /// Whether the associated sets `a` and `b` agree on everything but the
    /// candidates found in them and the places left unsearched (a friend's
    /// depends on what was found): one place looked up twice, at points that
    /// see different declarations.
    #[must_use]
    pub fn adl_equal_but_candidates(&self, a: Option<AdlSetId>, b: Option<AdlSetId>) -> bool {
        match (a, b) {
            (Some(x), Some(y)) if x != y => {
                let bare = |s| self.adl_set_of(s).clone().without_candidates();
                bare(x) == bare(y)
            }
            _ => a == b,
        }
    }

    /// The associated set `a` without the candidates found in it, for a
    /// comparison of two lookups at points that see different declarations.
    pub fn adl_without_candidates(&mut self, a: AdlSetId) -> AdlSetId {
        let set = self.adl_set_of(a).clone().without_candidates();
        self.intern_adl(set)
    }

    /// The associated set `a` with the candidates of `a` and `b`
    /// ([`Self::adl_equal_but_candidates`]); without them when either
    /// has none recorded. The places left unsearched are those of both,
    /// and not known when either's are not.
    pub fn union_adl_candidates(&mut self, a: AdlSetId, b: AdlSetId) -> AdlSetId {
        if a == b {
            return a;
        }
        let of = |s| self.adl_set_of(s).found().map(|f| self.found_set(f));
        let both = of(a).zip(of(b)).map(|(x, y)| {
            let mut all = x.decls.to_vec();
            all.extend(y.decls.iter().filter(|e| !x.decls.iter().any(|o| o.decl == e.decl)));
            (all, x.how, x.flags | y.flags)
        });
        let Some((all, how, flags)) = both else { return self.adl_without_candidates(a) };
        let (x, y) = (self.adl_set_of(a), self.adl_set_of(b));
        let unknown = |s: &super::AdlSet| {
            let flags = s.found().map_or(0, |f| self.found_set(f).flags);
            flags & FOUND_INCOMPLETE_UNSEARCHED != 0 && s.unsearched().is_empty()
        };
        let mut places = Vec::new();
        if !unknown(x) && !unknown(y) {
            places.extend_from_slice(x.unsearched());
            places.extend(y.unsearched().iter().filter(|p| !x.unsearched().contains(p)));
        }
        let set = x.clone().with_unsearched(places);
        let set = set.with_found(Some(self.intern_found(&all, how, flags)));
        self.intern_adl(set)
    }

    /// A repeat of the substitution `key`, whose own rows are not kept,
    /// looked up `entry` in the associated set `adl`: the candidates it
    /// found are added to the key's rows of `entry` made in the same set
    /// (spec/ast.md §18.14.12).
    pub fn note_repeat_candidates(&mut self, key: SubstKeyId, entry: WrittenRefId, adl: AdlSetId) {
        for i in self.subst_row_range(key) {
            let r = self.subst.rows[i];
            let Some(old) = r.adl else { continue };
            if r.entry == entry && old != adl && self.adl_equal_but_candidates(Some(old), Some(adl))
            {
                self.subst.rows[i].adl = Some(self.union_adl_candidates(old, adl));
            }
        }
    }

    /// The number of rows whose recorded candidate set is incomplete, per
    /// cause of [`FOUND_INCOMPLETE_CAUSES`], over all four kinds of row.
    #[must_use]
    pub fn incomplete_candidate_rows(&self) -> [usize; FOUND_INCOMPLETE_CAUSES.len()] {
        let main = (0..self.entries.len())
            .filter_map(|i| self.call_candidates(WrittenRefId::from_index(i)));
        let spec = self.specs().filter_map(|(_, r)| self.spec_call_candidates(r));
        let keyed = self.subst.rows.iter().filter_map(|r| self.subst_call_candidates(r));
        let token_less =
            self.token_less_entries().filter_map(|(id, _)| self.token_less_call_candidates(id));
        main.chain(spec).chain(keyed).chain(token_less).fold(
            [0; FOUND_INCOMPLETE_CAUSES.len()],
            |mut n, c| {
                for (n, (cause, _)) in n.iter_mut().zip(FOUND_INCOMPLETE_CAUSES) {
                    *n += usize::from(c.incomplete() & cause != 0);
                }
                n
            },
        )
    }

    /// Drops the ordinary candidates of the main rows at or after `n`.
    pub(super) fn truncate_candidates(&mut self, n: usize) {
        let k = self.candidates.rows.partition_point(|e| e.0.index() < n);
        self.candidates.rows.truncate(k);
    }

    /// Drops the ordinary candidates of the token-less selections at or
    /// after `n`.
    pub(super) fn truncate_token_less_candidates(&mut self, n: usize) {
        let k = self.candidates.token_less.partition_point(|e| e.0.index() < n);
        self.candidates.token_less.truncate(k);
    }

    /// Memory report row for the ordinary candidates (`None` when there
    /// are none).
    #[must_use]
    pub fn candidates_mem_row(&self) -> Option<MemRow> {
        let t = &self.candidates;
        if t.rows.is_empty() && t.token_less.is_empty() {
            return None;
        }
        let (a, b) = (
            size_of::<(WrittenRefId, FoundSetId)>() as u64,
            size_of::<(TokenLessId, FoundSetId)>() as u64,
        );
        let count = (t.rows.len() + t.token_less.len()) as u64;
        let live = t.rows.len() as u64 * a + t.token_less.len() as u64 * b;
        let reserved = t.rows.capacity() as u64 * a + t.token_less.capacity() as u64 * b;
        Some(MemRow::new("written_refs.candidates", count, live, reserved))
    }

    /// The ` cand=` field of a dump line (spec/ast.md §18.13.11): printed
    /// when `c` holds a candidate other than the one the row selected
    /// (`entity`, found as `found`) or is incomplete. `ord(...)` and
    /// `adl(...)` list the two lookups' candidates, sorted, a candidate
    /// found through a using-declaration as `target~shadow`; then the
    /// causes of an incomplete set, and ` unsearched=` with the places of
    /// that cause when they are known. With `searched` the argument-dependent
    /// part is the ` search=` field's. A failed resolution whose complete
    /// `routes` name its candidates prints only an incomplete set.
    pub(super) fn dump_candidates(
        &self,
        c: Option<CallCandidates<'_>>,
        (entity, found): (Option<DeclId>, Option<DeclId>),
        (routes, searched, unresolved): (Option<RouteSetId>, bool, bool),
        ast: &crate::Ast,
        (pos, decl): Printers<'_>,
        out: &mut String,
    ) {
        let Some(c) = c else { return };
        let bits = c.incomplete() & FOUND_INCOMPLETE;
        let told =
            unresolved && routes.is_some_and(|rs| self.route_flags_of(rs) & ROUTES_COMPLETE != 0);
        // A specialization's template, or the pattern of a block-scope
        // declaration.
        let from = |d: Option<DeclId>| d.map(|d| ast.first(d));
        let template = from(entity.and_then(|e| ast.spec_info(e)).map(|(_, i)| i.template));
        let pattern = from(entity.and_then(|e| ast.instantiated_from(e)));
        let selected = |e: &FoundDecl| {
            Some(e.decl) == entity
                || Some(e.decl) == found
                || Some(e.found) == found
                || Some(e.decl) == template
                || Some(e.decl) == pattern
        };
        let adl = c.argument_dependent.filter(|_| !searched);
        let parts = [("ord", c.ordinary), ("adl", adl)];
        let other = parts.iter().filter_map(|(_, s)| *s).any(|s| !s.decls.iter().all(selected));
        if bits == 0 && (told || !other) {
            return;
        }
        out.push_str(" cand=");
        let mut sep = "";
        for (word, set) in parts {
            let Some(set) = set else { continue };
            let mut list: Vec<String> = set
                .decls
                .iter()
                .map(|e| {
                    let mut l = String::new();
                    decl(e.decl, &mut l);
                    if e.found != e.decl {
                        l.push('~');
                        decl(e.found, &mut l);
                    }
                    l
                })
                .collect();
            list.sort();
            let _ = write!(out, "{sep}{word}({})", list.join(","));
            sep = "+";
        }
        for (bit, cause) in FOUND_INCOMPLETE_CAUSES {
            if bits & bit != 0 {
                let _ = write!(out, "{sep}incomplete:{cause}");
                sep = "+";
            }
        }
        for (i, &d) in c.unsearched.iter().enumerate() {
            out.push_str(if i == 0 { " unsearched=" } else { "," });
            super::dump_adl_decl(d, ast, pos, decl, out);
        }
    }
}

impl CandidateTable {
    /// Rebuilds the table from a snapshot's fields (spec/ast.md §18.10.1):
    /// strictly sorted, on rows and found sets of the section.
    pub(super) fn from_section(
        rows: Vec<(WrittenRefId, FoundSetId)>,
        token_less: Vec<(TokenLessId, FoundSetId)>,
        (entries, selections, sets): (usize, usize, usize),
    ) -> Result<Self, &'static str> {
        let ok = rows.windows(2).all(|w| w[0].0 < w[1].0)
            && token_less.windows(2).all(|w| w[0].0 < w[1].0)
            && rows.iter().all(|e| e.0.index() < entries && e.1.index() < sets)
            && token_less.iter().all(|e| e.0.index() < selections && e.1.index() < sets);
        if !ok {
            return Err("a candidate record out of order or out of range");
        }
        Ok(Self { rows, token_less })
    }
}
