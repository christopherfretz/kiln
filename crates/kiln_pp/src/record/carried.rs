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
    Ctx, DIR, FateIndex, GNU_COMMA, IN_VA_OPT, OPERATOR, OpKind, TOP, body_classes, is_paren,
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
    /// The position is not in the result of `exp`, or its tokens went into
    /// an argument of `exp` that no use substitutes (a `__VA_OPT__` not
    /// taken, the GNU `, ## __VA_ARGS__` comma removed with an omitted
    /// variadic argument, an unused parameter): an inserted token vanishes.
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
    /// parameter in `exp`'s definition answer for it, one level at a time.
    Forwarded {
        /// The invocation.
        exp: ExpIx,
        /// The argument's index.
        arg: u32,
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

impl PpRecord {
    /// [`Self::carried`].
    fn carried_vec(&self, sm: &SourceManager, d: DefIx, tok: u32) -> Vec<(ExpIx, Carried)> {
        let Some(row) = self.defs.get(d.index()).filter(|_| self.is_full()) else {
            return Vec::new();
        };
        let def = &row.def;
        let classes = body_classes(def, self.va_opt);
        if positions(def, &classes, self.va_opt).binary_search(&tok).is_err() {
            return Vec::new();
        }
        let ix = self.fate_index(sm);
        let uses = if def.function_like {
            crate::expand::param_uses(def, self.va_opt)
        } else {
            Vec::new()
        };
        let param = uses.iter().find(|(_, u)| u.tok == tok).copied();
        let class = classes[tok as usize];
        let no_copies = self.gaps().0 & NO_COPIES != 0;
        let mut out = Vec::with_capacity(ix.exps_of(d.0).len());
        for &e in ix.exps_of(d.0) {
            let exp = ExpIx(e);
            let x = &self.exps[e as usize];
            let flags = self.flags(exp);
            let c = if no_copies
                || !x.entry.is_valid()
                || (param.is_some() && flags.contains(ExpFlags::REGROUPED))
                || !matches!(self.row(x.entry), Some((EntryKind::Body, _)))
            {
                Carried::Unrecorded
            } else if let Some(c) = self.dropped(&ix, exp, class) {
                c
            } else if let Some((a, u)) = param {
                self.param_carried(sm, &ix, exp, def, tok, a, u.kind)
            } else {
                let inst = x.entry.with_offset(def.rel[tok as usize].0);
                self.step(sm, &ix, exp, inst, None)
            };
            out.push((exp, c));
        }
        out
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
            return self.forward(x, a, false);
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
        if let Some(x) = ix.builtin(sm, l, ctx) {
            let def = &self.defs[self.exps[x as usize].def.index()].def;
            return if def.builtin == Some(crate::Builtin::Pragma) && !is_paren(sm, l) {
                Carried::Directive { exp: ExpIx(x) }
            } else {
                Carried::Invoked { exp: ExpIx(x) }
            };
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
            Ctx(h, a) => self.forward(h, a, true),
        }
    }

    /// Tokens went into argument `a` of `x` (`pre`: its pre-expanded
    /// tokens, which only plain uses substitute): [`Carried::Forwarded`],
    /// or [`Carried::Dropped`] when no use of that parameter takes them.
    fn forward(&self, x: u32, a: u32, pre: bool) -> Carried {
        let exp = ExpIx(x);
        if self.flags(exp).contains(ExpFlags::REGROUPED) {
            return Carried::Unrecorded;
        }
        let def = &self.defs[self.exps[x as usize].def.index()].def;
        let mut any = false;
        for (p, u) in crate::expand::param_uses(def, self.va_opt) {
            if p != a || (pre && u.kind == ParamUse::PasteOperand) {
                continue;
            }
            let hashed = u.tok > 0 && def.body[u.tok as usize - 1].is_punct(Punct::Hash);
            if pre && hashed {
                continue;
            }
            any = true;
        }
        if any { Carried::Forwarded { exp, arg: a } } else { Carried::Dropped { exp } }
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
    pub(super) fn check_carried(&self, sm: &SourceManager, received: &[Loc]) -> CarriedCheck {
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
                    Carried::Delivered { first, count } => {
                        first_at.get(&p) == Some(&first) && count_at.get(&p).copied() == Some(count)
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
        let mut state: HashMap<(u32, u32), u8> = HashMap::new();
        for got in all.values() {
            for &(_, carried) in got {
                if let Carried::Forwarded { exp, arg } = carried {
                    self.follow(sm, exp, arg, &mut state, &mut c, 0);
                }
            }
        }
        c.mismatches.sort_unstable_by_key(|m| (m.0.0, m.1, m.2.0));
        c.mismatches.dedup();
        c
    }

    /// Re-queries `Forwarded { exp, arg }`: the entries for `exp` of the
    /// uses of parameter `arg` in its definition. `state`: 1 while being
    /// followed, 2 when done (by `(exp, arg)`).
    fn follow(
        &self,
        sm: &SourceManager,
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
            match self.carried_vec(sm, d, tok).into_iter().find(|g| g.0 == exp) {
                None => c.forward_dangling += 1,
                Some((_, Carried::Forwarded { exp: e2, arg: a2 })) => {
                    self.follow(sm, e2, a2, state, c, depth + 1);
                }
                Some(_) => {}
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
            Carried::Forwarded { exp, arg } => {
                format!("forwarded {} a{arg}", self.exp_keys[exp.index()])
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
