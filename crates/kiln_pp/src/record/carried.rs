//! Carried fates (WP-5024, KM-4, spec/pp.md "Carried fates"): for a
//! replacement-list position that KM-1's [`PpRecord::fates`] leaves empty
//! (a parameter use, the first operand of a `##` chain), what became of
//! the first token it put into each expansion's result: the token an
//! insertion in front of the position would precede
//! ([`PpRecord::carried`]).
//!
//! Nothing is stored per expansion. The first token is the lowest copy in
//! the source manager's argument entries of the parameter token (made for
//! every substitution), or the chain operand's instance in the expansion's
//! body entry; one step of KM-1's walk from it decides the answer. The only
//! datum added while recording is a token count per delivered run
//! (`Delivered::count`).

use std::collections::HashMap;
use std::fmt::Write as _;

use kiln_lex::Punct;
use kiln_source::{ExpansionKind, Loc, SourceManager};

use super::fates::{
    Ctx, DIR, FateIndex, GNU_COMMA, IN_VA_OPT, OPERATOR, OpKind, TOP, body_classes,
};
use super::{DefIx, Dumper, EntryKind, ExpFlags, ExpIx, Origin, ParamUse, PpRecord, RecordFlags};
use crate::macros::MacroDef;

/// What became of the first token a replacement-list position put into
/// one expansion's result ([`PpRecord::carried`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Carried {
    /// The client received it at `first`; `count` tokens in all came from
    /// the position: its own copies received, and copies of them that a
    /// rescan substituted into invocations its tokens formed.
    Delivered {
        /// The location the client received.
        first: Loc,
        /// The tokens the client received from the position.
        count: u32,
    },
    /// The position put no token into the result (an empty argument, an
    /// omitted variadic one, an argument that pre-expanded to nothing):
    /// an inserted token would precede whatever follows.
    Empty,
    /// The position is not in the result of `exp`, or its first token went into
    /// an argument of `exp` that no use substitutes (a `__VA_OPT__` not
    /// taken, the GNU `, ## __VA_ARGS__` comma removed with an omitted
    /// variadic argument, an unused parameter): an inserted token before the
    /// position's first token vanishes. This describes the position's first
    /// token only: a position that puts several comma-separated tokens into
    /// the stream (such as `__VA_ARGS__`) can still have later tokens
    /// delivered through another parameter.
    Dropped {
        /// The expansion that dropped it.
        exp: ExpIx,
    },
    /// Its spelling went into the string literal made at `made` (`#x`,
    /// `#__VA_OPT__( )`).
    Stringized {
        /// The made token's location.
        made: Loc,
    },
    /// `##` joined it into the token made at `made`
    /// ([`PpRecord::fates_of_made`] continues from there).
    Pasted {
        /// The made token's location.
        made: Loc,
    },
    /// It became part of argument `arg` of invocation `exp`: collected
    /// there on rescan, or (the expansion ran inside that argument's
    /// pre-expansion) left in its pre-expanded tokens. The uses of that
    /// parameter in `exp`'s definition answer for the argument, one level
    /// at a time ([`PpRecord::carried_at`]); [`PpRecord::fates_of_copy`]
    /// of `first` answers for the position's own token, wherever it sits
    /// in the argument.
    Forwarded {
        /// The invocation.
        exp: ExpIx,
        /// The argument's index.
        arg: u32,
        /// The copy of the position's first token in that argument (not
        /// necessarily the argument's first token: `G(1 + x)`). `None`
        /// has exactly one meaning: the position contributes no token to
        /// the argument. It never means "not recorded", which is
        /// [`Carried::Unrecorded`]. (A position that put no token into
        /// the expansion's result answers [`Carried::Empty`], so the
        /// present derivation always gives `Some`.)
        first: Option<Loc>,
    },
    /// It was the name, the `(`, a `,` or the `)` of invocation `exp` on
    /// rescan, or an operand of builtin `exp`.
    Invoked {
        /// The invocation.
        exp: ExpIx,
    },
    /// A directive consumed it (a condition, an `#include` operand, the
    /// operand of `_Pragma`); `exp` is the expansion that carried it there.
    Directive {
        /// The expansion.
        exp: ExpIx,
    },
    /// The record lacks the data (a gap, a regrouped invocation, a PCH
    /// prefix's expansion whose tokens were delivered when the PCH was
    /// built, a `__VA_OPT__` outcome not logged).
    Unrecorded,
}

/// What `check_fates` adds for [`PpRecord::carried`] (C1-C3 and the forward
/// chains, spec/pp.md "Carried fates").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CarriedCheck {
    /// Entries checked: positions times expansions.
    pub entries: usize,
    /// Entries that are [`Carried::Unrecorded`] (not checked).
    pub unrecorded: usize,
    /// `(def, tok, exp)` whose entry is missing, out of order, or
    /// disagrees with what the client received.
    pub mismatches: Vec<(DefIx, u32, ExpIx)>,
    /// [`Carried::Forwarded`] answers whose re-query names no expansion,
    /// no argument, or no answer for that expansion.
    pub forward_dangling: usize,
    /// [`Carried::Forwarded`] answers whose re-query comes back to itself.
    pub forward_cycles: usize,
}

/// The positions of a definition: parameter uses and the plain first
/// operands of `##` chains, in body order.
fn positions(def: &MacroDef, classes: &[u8], va_opt: kiln_lex::Symbol) -> Vec<u32> {
    let mut v: Vec<u32> = if def.function_like {
        crate::expand::param_uses(def, va_opt).into_iter().map(|(_, u)| u.tok).collect()
    } else {
        Vec::new()
    };
    let body = &def.body;
    for i in 0..body.len() {
        let paste_next = body.get(i + 1).is_some_and(crate::tok::PpTok::is_paste_op);
        let paste_prev = i > 0 && body[i - 1].is_paste_op();
        if classes[i] & OPERATOR == 0 && paste_next && !paste_prev {
            v.push(i as u32);
        }
    }
    v.sort_unstable();
    v.dedup();
    v
}

/// Gap flags under which no entry is exact.
const NO_COPIES: u8 = RecordFlags::LOC_SPACE_EXHAUSTED.0 | RecordFlags::TRUNCATED.0;

/// A position of a definition, with what each expansion's answer needs.
struct Position<'r> {
    def: &'r MacroDef,
    tok: u32,
    /// `(parameter index, use kind)` of a parameter use.
    param: Option<(u32, ParamUse)>,
    class: u8,
}

#[cfg(test)]
thread_local! {
    /// Answers computed on this thread ([`PpRecord::answer`]): the work
    /// the scaling test counts.
    static ANSWERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Collected-token lookups by [`PpRecord::forwarded_first`] (each
    /// O(log n)), and its calls.
    static ARG_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FORWARDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl PpRecord {
    /// `tok` of `d` when it is a position of a full record.
    fn position(&self, d: DefIx, tok: u32) -> Option<Position<'_>> {
        let row = self.defs.get(d.index()).filter(|_| self.is_full())?;
        let def = &row.def;
        let classes = body_classes(def, self.va_opt);
        positions(def, &classes, self.va_opt).binary_search(&tok).ok()?;
        let param = if def.function_like {
            crate::expand::param_uses(def, self.va_opt)
                .into_iter()
                .find(|(_, u)| u.tok == tok)
                .map(|(a, u)| (a, u.kind))
        } else {
            None
        };
        Some(Position { def, tok, param, class: classes[tok as usize] })
    }

    /// [`Self::carried`].
    fn carried_vec(&self, sm: &SourceManager, d: DefIx, tok: u32) -> Vec<(ExpIx, Carried)> {
        let Some(p) = self.position(d, tok) else {
            return Vec::new();
        };
        let ix = self.fate_index(sm);
        ix.exps_of(d.0).iter().map(|&e| (ExpIx(e), self.answer(sm, &ix, &p, ExpIx(e)))).collect()
    }

    /// The answer of position `p` for `exp`, an expansion of its
    /// definition.
    fn answer(&self, sm: &SourceManager, ix: &FateIndex, p: &Position<'_>, exp: ExpIx) -> Carried {
        #[cfg(test)]
        ANSWERS.with(|n| n.set(n.get() + 1));
        let x = &self.exps[exp.index()];
        if self.gaps().0 & NO_COPIES != 0
            || !x.entry.is_valid()
            || (p.param.is_some() && self.flags(exp).contains(ExpFlags::REGROUPED))
            || !matches!(self.row(x.entry), Some((EntryKind::Body, _)))
        {
            Carried::Unrecorded
        } else if let Some(c) = self.dropped(ix, exp, p.class) {
            c
        } else if let Some((a, kind)) = p.param {
            self.param_carried(sm, ix, exp, p.def, p.tok, a, kind)
        } else {
            let inst = x.entry.with_offset(p.def.rel[p.tok as usize].0);
            self.step(sm, ix, exp, inst, None)
        }
    }

    /// The position is not in `e`'s result: inside a `__VA_OPT__` not
    /// taken, or the GNU comma removed with an omitted variadic argument
    /// (the decision for [`Carried::Dropped`] of a position itself).
    fn dropped(&self, ix: &FateIndex, e: ExpIx, class: u8) -> Option<Carried> {
        if class & IN_VA_OPT != 0 {
            return match ix.va_taken(e.0) {
                Some(true) => None,
                Some(false) => Some(Carried::Dropped { exp: e }),
                None => Some(Carried::Unrecorded),
            };
        }
        (class & GNU_COMMA != 0 && self.flags(e).contains(ExpFlags::VA_ELIDED))
            .then_some(Carried::Dropped { exp: e })
    }

    /// Zero-allocation single-expansion carried query for a parameter token
    /// `tok` (`a`, `kind`, `class`) of `def` at expansion `e`, used by
    /// [`PpRecord::compiled`] (omits the `count` walk on `Delivered`).
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    pub(super) fn param_carried_no_alloc(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        e: ExpIx,
        def: &MacroDef,
        tok: u32,
        a: u32,
        kind: ParamUse,
        class: u8,
    ) -> Carried {
        let x = &self.exps[e.index()];
        if self.gaps().0 & NO_COPIES != 0
            || !x.entry.is_valid()
            || self.flags(e).contains(ExpFlags::REGROUPED)
            || !matches!(self.row(x.entry), Some((EntryKind::Body, _)))
        {
            return Carried::Unrecorded;
        }
        if let Some(c) = self.dropped(ix, e, class) {
            return c;
        }
        let hashed = tok > 0 && def.body[tok as usize - 1].is_punct(Punct::Hash);
        if kind == ParamUse::Stringized && hashed {
            return ix
                .stringized(e.0, tok)
                .map_or(Carried::Unrecorded, |made| Carried::Stringized { made });
        }
        let p = x.entry.with_offset(def.rel[tok as usize].0);
        let copies = ix.copies_slice(p);
        let Some(first) = copies.iter().map(|c| c.2).min() else {
            let elided =
                self.flags(e).contains(ExpFlags::VA_ELIDED) && a as usize + 1 == def.params.len();
            let raw_empty =
                elided || self.args(e).nth(a as usize).is_some_and(|r| r.toks.is_empty());
            return if raw_empty || kind != ParamUse::PasteOperand {
                Carried::Empty
            } else {
                Carried::Unrecorded
            };
        };
        self.step(sm, ix, e, first, None)
    }

    /// A parameter use: `#x`, or the first copy of its substitution.
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    fn param_carried(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        e: ExpIx,
        def: &MacroDef,
        tok: u32,
        a: u32,
        kind: ParamUse,
    ) -> Carried {
        let hashed = tok > 0 && def.body[tok as usize - 1].is_punct(Punct::Hash);
        if kind == ParamUse::Stringized && hashed {
            return ix
                .stringized(e.0, tok)
                .map_or(Carried::Unrecorded, |made| Carried::Stringized { made });
        }
        let x = &self.exps[e.index()];
        let p = x.entry.with_offset(def.rel[tok as usize].0);
        let copies = ix.copies_of(p);
        let Some(&(first, _)) = copies.first() else {
            // No copy: the substitution was empty, unless a raw argument
            // with tokens left no copy (the record does not show why).
            let elided =
                self.flags(e).contains(ExpFlags::VA_ELIDED) && a as usize + 1 == def.params.len();
            let raw_empty =
                elided || self.args(e).nth(a as usize).is_some_and(|r| r.toks.is_empty());
            return if raw_empty || kind != ParamUse::PasteOperand {
                Carried::Empty
            } else {
                Carried::Unrecorded
            };
        };
        match self.step(sm, ix, e, first, Some(&copies)) {
            Carried::Delivered { first, .. } => {
                Carried::Delivered { first, count: descendants_delivered(ix, &copies) }
            }
            c => c,
        }
    }

    /// One step of KM-1's walk from `l`, a token of `e`'s result read in
    /// `e`'s stream (`copies`: the position's argument entries).
    fn step(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        e: ExpIx,
        l: Loc,
        copies: Option<&[(Loc, u32)]>,
    ) -> Carried {
        let ctx = ix.ctx_of(e.0);
        if let Some((x, a)) = ix.collector(l, ctx) {
            return self.forward(x, a, false, l);
        }
        match ix.operand(l) {
            Some((made, OpKind::Pasted)) => return Carried::Pasted { made },
            Some((made, OpKind::Stringized)) => return Carried::Stringized { made },
            None => {}
        }
        let here = |x: u32| ix.ctx_of(x) == ctx;
        if let Some(x) =
            FateIndex::find(&ix.names, l, here).or_else(|| FateIndex::find(&ix.puncts, l, here))
        {
            return Carried::Invoked { exp: ExpIx(x) };
        }
        if let Some(x) = FateIndex::find(&ix.pragma_ops, l, here) {
            return Carried::Directive { exp: ExpIx(x) };
        }
        if let Some(x) = ix.builtin(sm, l, ctx) {
            return Carried::Invoked { exp: ExpIx(x) };
        }
        match ctx {
            TOP | DIR if ix.delivered(l) => {
                Carried::Delivered { first: l, count: u32::from(copies.is_none()) }
            }
            TOP => Carried::Unrecorded,
            DIR => Carried::Directive {
                exp: match self.origin(sm, l) {
                    Origin::Body { exp, .. }
                    | Origin::Arg { exp, .. }
                    | Origin::Made { exp: Some(exp), .. } => exp,
                    _ => e,
                },
            },
            Ctx(h, a) => self.forward(h, a, true, l),
        }
    }

    /// Tokens went into argument `a` of `x` (`pre`: its pre-expanded
    /// tokens, which only plain uses substitute), the first at `first`:
    /// [`Carried::Forwarded`], or [`Carried::Dropped`] when no use of that
    /// parameter takes them.
    fn forward(&self, x: u32, a: u32, pre: bool, first: Loc) -> Carried {
        let exp = ExpIx(x);
        if self.flags(exp).contains(ExpFlags::REGROUPED) {
            return Carried::Unrecorded;
        }
        let def = &self.defs[self.exps[x as usize].def.index()].def;
        let mut any = false;
        crate::expand::for_each_param_use(def, self.va_opt, |p, u| {
            if any || p != a || (pre && u.kind == ParamUse::PasteOperand) {
                return;
            }
            let hashed = u.tok > 0 && def.body[u.tok as usize - 1].is_punct(Punct::Hash);
            if pre && hashed {
                return;
            }
            any = true;
        });
        if any {
            Carried::Forwarded { exp, arg: a, first: Some(first) }
        } else {
            Carried::Dropped { exp }
        }
    }
}

/// The tokens the client received from a position whose argument entries
/// are `copies`: delivered runs in them, and in every argument entry
/// spelled from them (copies substituted on rescan), at any depth.
fn descendants_delivered(ix: &FateIndex, copies: &[(Loc, u32)]) -> u32 {
    let mut todo: Vec<(Loc, u32)> = copies.to_vec();
    let mut n = 0u32;
    let mut steps = 0usize;
    while let Some((b, len)) = todo.pop() {
        steps += 1;
        if steps > 1 << 16 {
            break;
        }
        let hi = b.with_offset(len.max(1));
        n += ix.delivered_in(b, hi);
        todo.extend(ix.spelled_in_range(b, hi));
    }
    n
}

record_methods! {
    /// What became of the first token that body token `tok` of definition
    /// `def` (a parameter use, or the plain first operand of a `##` chain:
    /// [`Self::carried_positions`]) put into each expansion of `def`
    /// (spec/pp.md "Carried fates", KM-4): exactly one entry per expansion,
    /// in expansion order; [`Carried::Unrecorded`] only where the record
    /// lacks the data. Empty for any other `tok`, a definition never
    /// expanded, and a [`crate::PpRecordScope::Structure`] record.
    pub fn carried(
        &self,
        sm: &SourceManager,
        def: DefIx,
        tok: u32,
    ) -> impl ExactSizeIterator<Item = (ExpIx, Carried)> + '_ {
        self.carried_vec(sm, def, tok).into_iter()
    }

    /// [`Self::carried`]'s entry for expansion `exp` alone, in
    /// O(log n) in the expansions of `def` (following a
    /// [`Carried::Forwarded`] one level: `carried_at(sm, def(exp), use,
    /// exp)` for each use of its parameter). `None` when [`Self::carried`]
    /// has no entry for `exp`: `tok` is no position, `exp` no expansion of
    /// `def`, or the record is a [`crate::PpRecordScope::Structure`] one.
    pub fn carried_at(
        &self,
        sm: &SourceManager,
        def: DefIx,
        tok: u32,
        exp: ExpIx,
    ) -> Option<Carried> {
        let p = self.position(def, tok)?;
        let ix = self.fate_index(sm);
        ix.exps_of(def.0).binary_search(&exp.0).ok()?;
        Some(self.answer(sm, &ix, &p, exp))
    }

    /// The body indices [`Self::carried`] answers for in `def`: parameter
    /// uses (plain, `#x`'s `x`, paste operands, inside `__VA_OPT__`) and
    /// the plain tokens that begin a `##` chain, in body order.
    pub fn carried_positions(&self, def: DefIx) -> Vec<u32> {
        match self.defs.get(def.index()) {
            Some(x) if self.is_full() => {
                positions(&x.def, &body_classes(&x.def, self.va_opt), self.va_opt)
            }
            _ => Vec::new(),
        }
    }
}

impl PpRecord {
    /// The carried part of [`Self::check_fates`].
    #[allow(clippy::too_many_lines)]
    /// `at_build`: a location delivered when a carried PCH prefix was built.
    pub(super) fn check_carried(
        &self,
        sm: &SourceManager,
        received: &[Loc],
        at_build: &dyn Fn(Loc) -> bool,
    ) -> CarriedCheck {
        let mut c = CarriedCheck::default();
        if !self.is_full() {
            return c;
        }
        let ix = self.fate_index(sm);
        // Every position's answers, and the point of each: the parameter
        // token in the expansion's body entry (whose argument entries hold
        // the copies), or the chain operand's instance.
        let mut all: HashMap<(u32, u32), Vec<(ExpIx, Carried)>> = HashMap::new();
        let mut points: HashMap<Loc, (u32, u32, u32, bool)> = HashMap::new();
        for d in 0..self.defs.len() as u32 {
            let exps = ix.exps_of(d);
            if exps.is_empty() {
                continue;
            }
            let def = &self.defs[d as usize].def;
            let toks = positions(def, &body_classes(def, self.va_opt), self.va_opt);
            let params: Vec<u32> = if def.function_like {
                crate::expand::param_uses(def, self.va_opt)
                    .into_iter()
                    .map(|(_, u)| u.tok)
                    .collect()
            } else {
                Vec::new()
            };
            for tok in toks {
                let got = self.carried_vec(sm, DefIx(d), tok);
                // C1: one entry per expansion, in order.
                let ok = got.len() == exps.len() && got.iter().zip(exps).all(|(g, &e)| g.0.0 == e);
                if !ok {
                    let e = exps.iter().copied().find(|&e| !got.iter().any(|g| g.0.0 == e));
                    c.mismatches.push((DefIx(d), tok, ExpIx(e.unwrap_or(exps[0]))));
                }
                for &e in exps {
                    let x = &self.exps[e as usize];
                    if x.entry.is_valid() && (tok as usize) < def.rel.len() {
                        let p = x.entry.with_offset(def.rel[tok as usize].0);
                        points.insert(p, (d, tok, e, params.contains(&tok)));
                    }
                }
                all.insert((d, tok), got);
            }
        }
        // What the client received from each point: the first token (a
        // direct copy at the lowest argument entry, or the instance) and
        // the count of tokens whose spelling chain passes a copy.
        let mut first_at: HashMap<Loc, Loc> = HashMap::new();
        let mut count_at: HashMap<Loc, u32> = HashMap::new();
        let mut lowest: HashMap<Loc, Loc> = HashMap::new();
        for &l in received {
            if let Some(&(_, _, _, false)) = points.get(&l) {
                first_at.insert(l, l);
                *count_at.entry(l).or_default() += 1;
                continue;
            }
            let mut cur = l;
            let mut direct = true;
            for _ in 0..64 {
                let Some(info) = sm.expansion_info(cur) else { break };
                if info.kind == ExpansionKind::MacroArg {
                    let p = info.expansion.lo;
                    if let Some(&(_, _, _, true)) = points.get(&p) {
                        *count_at.entry(p).or_default() += 1;
                        if direct {
                            let low = *lowest.entry(p).or_insert_with(|| {
                                ix.copies_of(p).first().map_or(Loc::INVALID, |x| x.0)
                            });
                            if low == l {
                                first_at.insert(p, l);
                            }
                        }
                    }
                }
                direct = false;
                cur = sm.immediate_spelling_loc(cur);
                if !cur.is_macro() {
                    break;
                }
            }
        }
        // C2, C3 per entry.
        for (&(d, tok), got) in &all {
            let def = &self.defs[d as usize].def;
            for &(e, carried) in got {
                c.entries += 1;
                let x = &self.exps[e.index()];
                let p = if x.entry.is_valid() {
                    x.entry.with_offset(def.rel[tok as usize].0)
                } else {
                    Loc::INVALID
                };
                let ok = match carried {
                    Carried::Unrecorded => {
                        c.unrecorded += 1;
                        continue;
                    }
                    // Received when the PCH was built: this run's tokens
                    // cannot show it.
                    Carried::Delivered { first, .. }
                        if at_build(first) && !first_at.contains_key(&p) =>
                    {
                        true
                    }
                    Carried::Delivered { first, count } => {
                        first_at.get(&p) == Some(&first) && count_at.get(&p).copied() == Some(count)
                    }
                    Carried::Forwarded { exp, arg, first } => {
                        !first_at.contains_key(&p)
                            && Self::forwarded_first(&ix, p, points.get(&p), e, exp, arg, first)
                    }
                    _ => !first_at.contains_key(&p),
                };
                if !ok {
                    c.mismatches.push((DefIx(d), tok, e));
                }
            }
        }
        // Forward chains: every `Forwarded` re-queried through the uses of
        // its parameter ends in other answers, with no cycle.
        // Each re-query looks the answer up in `all` (O(log n)), each
        // `(exp, arg)` is followed once.
        let mut state: HashMap<(u32, u32), u8> = HashMap::new();
        for got in all.values() {
            for &(_, carried) in got {
                if let Carried::Forwarded { exp, arg, .. } = carried {
                    self.follow(&all, exp, arg, &mut state, &mut c, 0);
                }
            }
        }
        c.mismatches.sort_unstable_by_key(|m| (m.0.0, m.1, m.2.0));
        c.mismatches.dedup();
        c
    }

    /// A [`Carried::Forwarded`] answer `first` of `e` at point `p` (`point`:
    /// its `points` row) names the position's first token: the lowest
    /// argument entry's base of a parameter use (`None` exactly when it has
    /// none: a `None` beside a copy is a mismatch), or a chain operand's
    /// instance; and that token is in argument `arg` of `exp`, collected
    /// there or left in its pre-expansion (`e` ran inside it).
    #[allow(clippy::too_many_arguments)]
    fn forwarded_first(
        ix: &FateIndex,
        p: Loc,
        point: Option<&(u32, u32, u32, bool)>,
        e: ExpIx,
        exp: ExpIx,
        arg: u32,
        first: Option<Loc>,
    ) -> bool {
        #[cfg(test)]
        FORWARDED.with(|n| n.set(n.get() + 1));
        let want = match point {
            Some(&(_, _, _, true)) => ix.copies_of(p).first().map(|x| x.0),
            Some(_) => Some(p),
            None => return false,
        };
        let Some(f) = first else { return want.is_none() };
        // The O(1) context test first: many expansions inside one
        // argument's pre-expansion each answer with a copy that is not a
        // collected token.
        want == Some(f)
            && (ix.ctx_of(e.0) == Ctx(exp.0, arg) || {
                #[cfg(test)]
                ARG_LOOKUPS.with(|n| n.set(n.get() + 1));
                ix.collected(f, exp.0, arg)
            })
    }

    /// Re-queries `Forwarded { exp, arg }`: the entries for `exp` of the
    /// uses of parameter `arg` in its definition, looked up in `all` (every
    /// position's answers, in expansion order). `state`: 1 while being
    /// followed, 2 when done (by `(exp, arg)`).
    fn follow(
        &self,
        all: &HashMap<(u32, u32), Vec<(ExpIx, Carried)>>,
        exp: ExpIx,
        arg: u32,
        state: &mut HashMap<(u32, u32), u8>,
        c: &mut CarriedCheck,
        depth: u32,
    ) {
        match state.get(&(exp.0, arg)) {
            Some(2) => return,
            Some(_) => {
                c.forward_cycles += 1;
                return;
            }
            None => {}
        }
        let Some(x) = self.exps.get(exp.index()) else {
            c.forward_dangling += 1;
            return;
        };
        let d = x.def;
        let def = &self.defs[d.index()].def;
        if depth > 512 || arg as usize >= def.params.len() {
            c.forward_dangling += 1;
            return;
        }
        state.insert((exp.0, arg), 1);
        let uses: Vec<u32> = crate::expand::param_uses(def, self.va_opt)
            .into_iter()
            .filter(|(p, _)| *p == arg)
            .map(|(_, u)| u.tok)
            .collect();
        if uses.is_empty() {
            c.forward_dangling += 1;
        }
        for tok in uses {
            let got = all.get(&(d.0, tok)).map_or(&[][..], Vec::as_slice);
            match got.binary_search_by_key(&exp.0, |g| g.0.0).map(|i| got[i].1) {
                Err(_) => c.forward_dangling += 1,
                Ok(Carried::Forwarded { exp: e2, arg: a2, .. }) => {
                    self.follow(all, e2, a2, state, c, depth + 1);
                }
                Ok(_) => {}
            }
        }
        state.insert((exp.0, arg), 2);
    }
}

impl Dumper<'_, '_> {
    fn carried(&self, c: Carried) -> String {
        match c {
            Carried::Delivered { first, count } => format!("delivered {} {count}", self.loc(first)),
            Carried::Empty => "empty".to_string(),
            Carried::Dropped { exp } => format!("dropped {}", self.exp_keys[exp.index()]),
            Carried::Stringized { made } => format!("stringized {}", self.loc(made)),
            Carried::Pasted { made } => format!("pasted {}", self.loc(made)),
            Carried::Forwarded { exp, arg, first } => {
                let first = first.map_or_else(|| "-".to_string(), |l| self.loc(l));
                format!("forwarded {} a{arg} {first}", self.exp_keys[exp.index()])
            }
            Carried::Invoked { exp } => format!("invoked {}", self.exp_keys[exp.index()]),
            Carried::Directive { exp } => format!("directive {}", self.exp_keys[exp.index()]),
            Carried::Unrecorded => "unrecorded".to_string(),
        }
    }

    /// The carried lines of [`PpRecord::dump_fates`]: every position of a
    /// definition written in a file that was expanded.
    pub(super) fn write_carried(&self, out: &mut String) {
        let r = self.r;
        for (d, x) in r.defs.iter().enumerate() {
            let d = DefIx(d as u32);
            if !x.source.is_file() {
                continue;
            }
            for tok in r.carried_positions(d) {
                for (e, c) in r.carried(self.sm, d, tok) {
                    let _ = writeln!(
                        out,
                        "carried {} t{tok} exp {} {}",
                        self.def_key(d),
                        self.exp_keys[e.index()],
                        self.carried(c)
                    );
                }
            }
        }
    }

    /// The carried check line of [`PpRecord::dump_fates`].
    pub(super) fn write_carried_check(&self, out: &mut String, c: &CarriedCheck) {
        let _ = writeln!(
            out,
            "carried-check entries {} unrecorded {} mismatches {} forward-dangling {} forward-cycles {}",
            c.entries,
            c.unrecorded,
            c.mismatches.len(),
            c.forward_dangling,
            c.forward_cycles
        );
        for &(d, tok, e) in &c.mismatches {
            let _ = writeln!(
                out,
                "carried-mismatch {} t{tok} exp {}",
                self.def_key(d),
                self.exp_keys[e.index()]
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Std, TokKind};
    use kiln_source::symbol::Interner;
    use kiln_source::{Loc, SourceManager};

    use super::{ANSWERS, ARG_LOOKUPS, FORWARDED, PpRecord};
    use crate::{PpOptions, PpRecordScope, Preprocessor};

    /// Preprocesses `src` with a full record and runs `f` on it with the
    /// received tokens.
    fn with_record<R>(src: String, f: impl FnOnce(&SourceManager, &PpRecord, &[Loc]) -> R) -> R {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src).unwrap();
        let interner = Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(file);
        let mut seen = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            seen.push(t.span.lo);
        }
        f(&sm, pp.record().unwrap(), &seen)
    }

    /// The answers `check_fates` computes for `n` expansions of `F`, each
    /// forwarding its argument to its own expansion of `G`; the check is
    /// clean.
    fn answers(n: usize) -> usize {
        let mut src = String::from("#define G(x) x\n#define F(x) G(x)\n");
        for i in 0..n {
            let _ = writeln!(src, "int v{i} = F({i});");
        }
        with_record(src, |sm, rec, seen| {
            ANSWERS.with(|a| a.set(0));
            let c = rec.check_fates(sm, seen);
            let k = &c.carried;
            assert!(k.mismatches.is_empty() && k.forward_dangling == 0 && k.forward_cycles == 0);
            assert_eq!((k.entries, k.unrecorded), (2 * n, 0), "{k:?}");
            ANSWERS.with(std::cell::Cell::get)
        })
    }

    /// `(forwarded answers checked, collected-token lookups)` of the
    /// carried check for `n` expansions of `F` inside the pre-expansion of
    /// one argument of `H`; the check is clean. Runs only the carried
    /// check (not KM-1's fates walk).
    fn pre_expanded(n: usize) -> (usize, usize) {
        let mut src = String::from("#define H(y) y\n#define F(x) x\nH(\n");
        for i in 0..n {
            let _ = writeln!(src, "int v{i} = F({i});");
        }
        src.push_str(")\n");
        with_record(src, |sm, rec, seen| {
            FORWARDED.with(|a| a.set(0));
            ARG_LOOKUPS.with(|a| a.set(0));
            let k = rec.check_carried(sm, seen, &|_| false);
            assert!(k.mismatches.is_empty() && k.forward_dangling == 0 && k.forward_cycles == 0);
            assert_eq!((k.entries, k.unrecorded), (n + 1, 0), "{k:?}");
            (FORWARDED.with(std::cell::Cell::get), ARG_LOOKUPS.with(std::cell::Cell::get))
        })
    }

    /// F1 (WP-5024 r2): following `Forwarded` chains looks answers up
    /// instead of recomputing every expansion's: the work is linear in the
    /// expansions (it was quadratic: each of `n` forwards recomputed `n`
    /// answers of `G`).
    #[test]
    fn forward_chain_check_is_linear() {
        let (small, big) = (answers(1000), answers(4000));
        assert_eq!(small, 2 * 1000, "one answer per position and expansion");
        assert_eq!(big, 4 * small, "4x the forwards, 4x the work");
    }

    /// F3 (WP-5024 r3): an answer forwarded into the argument whose
    /// pre-expansion ran it is settled by the O(1) context test, without
    /// looking at the argument's collected tokens (scanning them made the
    /// check quadratic: each of `n` answers scanned an argument of ~5n
    /// tokens).
    #[test]
    fn pre_expanded_forward_check_is_linear() {
        assert_eq!(pre_expanded(1000), (1000, 0), "one forwarded answer per F, no lookup");
        assert_eq!(pre_expanded(4000), (4000, 0), "4x the forwards, still no lookup");
    }
}
