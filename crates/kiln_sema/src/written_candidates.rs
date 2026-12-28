//! What the lookups of one operator resolution, or of one call sema makes
//! for a protocol (`begin`, `end`, `get`), found, kept until the written
//! reference or token-less row of the construct is recorded
//! (spec/ast.md §18.13.11, WP-5763).
//!
//! The row is made from the built expression, after overload resolution
//! ran. Its candidates are those of the resolution itself: a second lookup
//! at that point can differ, because trying a candidate declares what its
//! deduction instantiates. A resolution leaves one [`CallLookup`]; the
//! row's site finds it by the operator, its location and its operands,
//! which are the same expressions in both places. The operands tell two
//! resolutions at one location apart (a macro's operators, a repeated
//! instantiation). A named call needs none of this: its resolution and its
//! row are made in one function.

use std::sync::Arc;

use kiln_ast::QualType;
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::written_refs::{
    AdlSet, FOUND_INCOMPLETE_UNRECORDED, FoundDecl, FoundSetId, RefLookup, TokenLessId,
    WrittenRefId, search_names,
};
use kiln_ast::{DeclId, ExprId};
use kiln_source::Loc;

use crate::Sema;
use crate::overload::adl::{AdlFacts, AdlGaps, AssocSet};

/// A candidate and the declaration lookup found it as.
pub(crate) type Cand = (DeclId, DeclId);

/// The lookups of one resolution.
#[derive(Debug)]
pub(crate) struct CallLookup {
    /// The instantiation depth it ran at: the record goes with the frame.
    depth: usize,
    loc: Loc,
    /// The operator as written, or the called name.
    name: DeclName,
    /// The operands without implicit conversions; `None` for an overloaded
    /// name, which the resolution replaces. A braced list is left out here
    /// and by the row, because argument-dependent lookup does not see it;
    /// of the operators that have this lookup, only a compound assignment
    /// can have one.
    operands: Vec<Option<ExprId>>,
    /// The associated set argument-dependent lookup searched.
    pub assoc: AssocSet,
    /// The declaration count when it ran (spec/ast.md §18.17.1 case (b)).
    pub decls: usize,
    /// What it found per searched name, held by ordinary lookup or not.
    pub adl: Vec<(DeclName, Vec<Cand>)>,
    /// What the unqualified lookups found, over all searched names; `None`
    /// when a row's site has to look it up itself (`flags`).
    pub ordinary: Option<Vec<Cand>>,
    /// Why a function can be missing: [`FOUND_INCOMPLETE_UNRECORDED`] is
    /// set for a lookup made at the row's site.
    pub gaps: AdlGaps,
}

impl CallLookup {
    /// Every function argument-dependent lookup found.
    pub(crate) fn adl_found(&self) -> Vec<Cand> {
        self.adl.iter().flat_map(|(_, l)| l.iter().copied()).collect()
    }

    /// Every function it found for `name`.
    pub(crate) fn adl_named(&self, name: DeclName) -> &[Cand] {
        self.adl.iter().find(|(n, _)| *n == name).map_or(&[], |(_, l)| l)
    }
}

/// The records kept at one instantiation depth: a construct's rows are
/// made right after it is built, so a few would do. What can run any number
/// of calls in between has its own records: an instantiation (its depth),
/// a synthesized function and the analysis of a defaulted comparison (they
/// set the records around them aside), and the body of a range-based `for`
/// (its head holds the statement's, [`Sema::call_lookups_at`]).
const KEPT: usize = 32;

/// The lookups not yet read by their rows, innermost instantiation last.
#[derive(Debug, Default)]
pub(crate) struct CallLookups(Vec<Arc<CallLookup>>);

impl CallLookups {
    fn push(&mut self, l: Arc<CallLookup>) {
        let v = &mut self.0;
        if let Some(oldest) = v.len().checked_sub(2 * KEPT)
            && v[oldest].depth == l.depth
        {
            v.drain(oldest..oldest + KEPT);
        }
        v.push(l);
    }

    /// Forgets the records of the frames deeper than `depth`. This only
    /// saves memory: a record is found by its operands, and an expression
    /// is an operand of one construct.
    pub(crate) fn leave(&mut self, depth: usize) {
        while self.0.last().is_some_and(|l| l.depth > depth) {
            self.0.pop();
        }
    }
}

impl Sema<'_, '_> {
    /// The operand as a record compares it: see [`CallLookup::operands`].
    fn lookup_operand(&self, e: ExprId) -> Option<ExprId> {
        (self.ety(e) != QualType::OVERLOAD).then(|| self.written_oper_unconverted(e))
    }

    /// Keeps the lookups of the resolution of `name` at `loc` applied to
    /// `args`, braced lists left out, for its row.
    pub(crate) fn keep_call_lookup(
        &mut self,
        name: DeclName,
        loc: Loc,
        args: &[ExprId],
        (assoc, decls, gaps): (AssocSet, usize, AdlGaps),
        adl: Vec<(DeclName, Vec<Cand>)>,
        ordinary: Vec<Cand>,
    ) {
        let operands = args.iter().map(|&e| self.lookup_operand(e)).collect();
        self.written_walk_prov.call_lookups.push(Arc::new(CallLookup {
            depth: self.inst.stack.len(),
            loc,
            name,
            operands,
            assoc,
            decls,
            adl,
            ordinary: Some(ordinary),
            gaps,
        }));
    }

    /// The records of the resolutions at `loc` in this frame, for a
    /// construct whose rows are made after calls that can push them out.
    pub(crate) fn call_lookups_at(&self, loc: Loc) -> Vec<Arc<CallLookup>> {
        let depth = self.inst.stack.len();
        let here = |l: &&Arc<CallLookup>| l.depth == depth && l.loc == loc;
        self.written_walk_prov.call_lookups.0.iter().filter(here).cloned().collect()
    }

    /// Keeps the records of [`Self::call_lookups_at`] again.
    pub(crate) fn keep_again(&mut self, lookups: Vec<Arc<CallLookup>>) {
        for l in lookups {
            self.written_walk_prov.call_lookups.push(l);
        }
    }

    /// The kept lookups of the resolution of `name` at `loc` applied to
    /// `args`. An expression is an operand of one construct, so a record
    /// with an operand in common is one of the resolution at `loc`.
    pub(crate) fn kept_call_lookup(
        &self,
        name: DeclName,
        loc: Loc,
        args: &[ExprId],
    ) -> Option<Arc<CallLookup>> {
        let args: Vec<Option<ExprId>> = args.iter().map(|&e| self.lookup_operand(e)).collect();
        // An operand no record compares fits any; one is the same expression,
        // since a resolution has an operand of class or enumeration type.
        let hit = |l: &&Arc<CallLookup>| {
            let mut pairs = l.operands.iter().zip(&args);
            l.name == name
                && l.operands.len() == args.len()
                && pairs.clone().all(|(a, b)| a.is_none() || b.is_none() || a == b)
                && pairs.any(|(a, b)| a.is_some() && a == b)
        };
        let kept = self.written_walk_prov.call_lookups.0.iter().rev().find(hit).cloned();
        debug_assert!(kept.as_ref().is_none_or(|l| l.loc == loc), "another construct's record");
        kept
    }

    /// The lookups of the resolution of operator `op` at `loc` applied to
    /// `ops`. When it left no record, a lookup made now stands for it and
    /// says so ([`FOUND_INCOMPLETE_UNRECORDED`]).
    pub(crate) fn oper_call_lookup(&mut self, op: OO, ops: &[ExprId], loc: Loc) -> Arc<CallLookup> {
        if let Some(l) = self.kept_call_lookup(DeclName::operator(op), loc, ops) {
            return l;
        }
        let rewrites = ops.len() == 2 && self.std >= kiln_lex::Std::Cxx20;
        let names = search_names(op, rewrites).into_iter().flatten().map(DeclName::operator);
        let names: Vec<_> = names.collect();
        self.made_call_lookup(DeclName::operator(op), &names, ops, loc)
    }

    /// A lookup made at a row's site for a resolution that left none.
    pub(crate) fn made_call_lookup(
        &mut self,
        name: DeclName,
        names: &[DeclName],
        ops: &[ExprId],
        loc: Loc,
    ) -> Arc<CallLookup> {
        let decls = self.inst_oper_mark(loc).unwrap_or(self.ast.decls.len());
        let assoc = self.adl_associated_set_with_bringers(ops, loc);
        let mut adl = Vec::with_capacity(names.len());
        for &n in names {
            let mut all = Vec::new();
            let _ = self.adl_lookup_in(n, &assoc, &mut Vec::new(), false, Some(&mut all));
            adl.push((n, all));
        }
        // The set is marked in any case; the other causes are named beside
        // it for the reader, who tells them apart.
        let held: Vec<Cand> = adl.iter().flat_map(|(_, l)| l.iter().copied()).collect();
        let mut gaps = self.adl_unsearched(names, ops, &assoc, &held);
        gaps.flags |= FOUND_INCOMPLETE_UNRECORDED;
        Arc::new(CallLookup {
            depth: 0,
            loc,
            name,
            operands: Vec::new(),
            assoc,
            decls,
            adl,
            ordinary: None,
            gaps,
        })
    }

    /// What argument-dependent lookup says about `seed`, a name and
    /// ordinary lookup's candidates of that name (spec/ast.md §18.7.4);
    /// no name's candidates without one.
    pub(crate) fn call_lookup_facts(
        &self,
        l: &CallLookup,
        seed: Option<(DeclName, &[Cand])>,
    ) -> AdlFacts {
        let (mut also, mut only) = (Vec::new(), Vec::new());
        if let Some((name, seed)) = seed {
            for &(d, _) in l.adl_named(name) {
                let f = self.ast.first(d);
                let held = seed.iter().any(|&(o, _)| self.ast.first(o) == f);
                (if held { &mut also } else { &mut only }).push(f);
            }
        }
        AdlFacts {
            assoc: l.assoc.clone(),
            also,
            only,
            decls: l.decls,
            found: l.adl_found(),
            gaps: l.gaps.clone(),
        }
    }

    /// The interned found set of `cands`.
    pub(crate) fn intern_cands(&mut self, cands: &[Cand], how: RefLookup, flags: u8) -> FoundSetId {
        let elems: Vec<FoundDecl> = cands
            .iter()
            .map(|&(d, found)| FoundDecl { decl: self.ast.first(self.ast.strip_shadow(d)), found })
            .collect();
        self.ast.written_refs.intern_found(&elems, how, flags)
    }

    /// The associated set `assoc` with the candidates `found` in it and why
    /// one can be missing.
    pub(crate) fn adl_set(&mut self, assoc: &AssocSet, found: &[Cand], gaps: &AdlGaps) -> AdlSet {
        let found = self.intern_cands(found, RefLookup::Adl, gaps.flags);
        AdlSet::from_assoc(assoc).with_found(Some(found)).with_unsearched(gaps.unsearched.clone())
    }

    /// [`Self::adl_set`] of what an explained lookup saw.
    pub(crate) fn adl_set_of_facts(&mut self, f: &AdlFacts) -> AdlSet {
        self.adl_set(&f.assoc, &f.found, &f.gaps)
    }

    /// [`Self::adl_set`] of a kept lookup.
    pub(crate) fn adl_set_of_lookup(&mut self, l: &CallLookup) -> AdlSet {
        self.adl_set(&l.assoc, &l.adl_found(), &l.gaps)
    }

    /// Records the unqualified candidates of the operator lookup `l` on the
    /// main row `id`.
    pub(crate) fn note_oper_ordinary(&mut self, id: WrittenRefId, l: &CallLookup) {
        if let Some(c) = &l.ordinary {
            let s = self.intern_cands(c, RefLookup::Unqualified, 0);
            self.ast.written_refs.set_ordinary_candidates(id, s);
        }
    }

    /// [`Self::note_oper_ordinary`] of the kept lookup of operator `op` at
    /// `loc` applied to `ops`; nothing when there is none.
    pub(crate) fn note_oper_ordinary_of(
        &mut self,
        id: WrittenRefId,
        op: OO,
        ops: &[ExprId],
        loc: Loc,
    ) {
        if let Some(l) = self.kept_call_lookup(DeclName::operator(op), loc, ops) {
            self.note_oper_ordinary(id, &l);
        }
    }

    /// The same on the token-less row `id`.
    pub(crate) fn note_token_less_oper_ordinary(&mut self, id: TokenLessId, l: &CallLookup) {
        if let Some(c) = &l.ordinary {
            let s = self.intern_cands(c, RefLookup::Unqualified, 0);
            self.ast.written_refs.set_token_less_ordinary_candidates(id, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two records at one location, `f - y` with `f` an overloaded name
    /// (`None`) and `-x`. Each answers for its own operands only: the same
    /// number of them, and at least one that is the same expression.
    #[test]
    fn a_record_answers_for_its_own_operands() {
        crate::written_keys::tests::with_sema(|s| {
            let loc = Loc::INVALID;
            let mut operand = |ty, v| s.nttp_int_literal(ty, v, loc);
            let (f, x) = (operand(QualType::INT, 1), operand(QualType::INT, 2));
            let (y, z) = (operand(QualType::INT, 3), operand(QualType::INT, 4));
            let overloaded = operand(QualType::OVERLOAD, 5);
            let minus = DeclName::operator(OO::Minus);
            let mut keep = |operands: &[ExprId]| {
                let facts = (AssocSet::default(), 0, AdlGaps::default());
                s.keep_call_lookup(minus, loc, operands, facts, Vec::new(), Vec::new());
            };
            keep(&[overloaded, y]);
            keep(&[x]);
            // The number of operands of the record found.
            let found =
                |args: &[ExprId]| s.kept_call_lookup(minus, loc, args).map(|l| l.operands.len());
            assert_eq!(found(&[f, y]), Some(2), "`f` is resolved when the row is made");
            assert_eq!(found(&[x]), Some(1));
            // As many operands: `x - z` is not `-x`.
            assert_eq!(found(&[x, z]), None);
            // One the same expression: `z - g`, `g` overloaded, is not `f - y`.
            assert_eq!(found(&[z, overloaded]), None);
        });
    }
}
