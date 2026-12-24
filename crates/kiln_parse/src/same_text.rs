//! Whether two units write the same tokens for a namespace-scope
//! declaration at one source position (spec/modules.md §6, WP-5893).
//!
//! The position and the length of a declaration do not say what its
//! tokens are: a macro, or an `#if` inside it, may differ between the two
//! units. The tokens after macro expansion are hashed as the parser
//! passes them ([`TextLog`]); a declaration is passed over when a record
//! with the same hash exists. For another text, [`Parser::text_differs`]
//! decides whether it is parsed or, as far as the two cannot be told
//! apart safely, still taken for the recorded one.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use kiln_lex::{Punct, TokKind, Token};
use kiln_sema::modules::{TextDecl, TextKind};
use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet, FxHasher};
use kiln_source::symbol::Symbol;

use crate::keywords::{Keywords, Kw};
use crate::modules::Rec;
use crate::parser::Parser;

/// An odd multiplier: the hash of a run of tokens is a polynomial in it,
/// so a run's hash follows from the running sums at its two ends.
const MULT: u64 = 0xff51_afd7_ed55_8ccd;

/// The most tokens of an unfinished declaration kept for its signature.
pub(crate) const HOLD_MAX: usize = 1 << 14;

/// The running hash of the token stream, and its identifiers.
#[derive(Debug)]
pub(crate) struct TextLog {
    /// The hash of the tokens before token `first`, `first + 1`, ... as far
    /// as they are read. (Taken when a token is read: finding a literal's
    /// spelling is cheap then, its macro expansion being the newest.)
    first: usize,
    sums: Vec<u64>,
    /// The identifiers of the tokens passed, in order, and the token up to
    /// which they are.
    ids: Vec<Symbol>,
    upto: usize,
}

/// A place in the token stream: the running hash and the identifiers
/// before it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TextMark {
    sum: u64,
    pub(crate) ids: u32,
}

impl TextLog {
    /// A log that starts at token `pos`; `toks`: the ones read from there.
    pub(crate) fn at(pos: usize, toks: &[Token], sm: &SourceManager) -> Self {
        let mut log = TextLog { first: pos, sums: vec![0], ids: Vec::new(), upto: pos };
        for t in toks {
            log.read(t, sm);
        }
        log
    }

    /// One more token is read.
    pub(crate) fn read(&mut self, t: &Token, sm: &SourceManager) {
        let last = self.sums.last().copied().unwrap_or(0);
        self.sums.push(add(last, t, sm));
    }

    /// Collects the identifiers up to token `to`; `toks` is the window from
    /// token `base`.
    pub(crate) fn advance(&mut self, to: usize, base: usize, toks: &[Token]) {
        let from = self.upto.checked_sub(base);
        let Some(run) = from.and_then(|a| toks.get(a..to.checked_sub(base)?)) else { return };
        self.ids.extend(run.iter().filter_map(|t| match t.kind {
            TokKind::Identifier(s) => Some(s),
            _ => None,
        }));
        self.upto = to;
    }

    /// The tokens before `to` leave the window.
    pub(crate) fn release(&mut self, to: usize) {
        let n = to.saturating_sub(self.first).min(self.sums.len() - 1);
        self.sums.drain(..n);
        self.first += n;
    }

    /// Token `to` is reached over tokens whose identifiers are not wanted.
    pub(crate) fn pass(&mut self, to: usize) {
        self.upto = to;
    }

    fn sum(&self, pos: usize) -> Option<u64> {
        self.sums.get(pos.checked_sub(self.first)?).copied()
    }

    /// The place before token `pos`.
    pub(crate) fn mark(&self, pos: usize) -> TextMark {
        TextMark {
            sum: self.sum(pos).unwrap_or(0),
            ids: u32::try_from(self.ids.len()).unwrap_or(u32::MAX),
        }
    }

    /// The hash of the tokens `a..b`, if they are read and in the window.
    pub(crate) fn between(&self, a: usize, b: usize) -> Option<u64> {
        Some(run_hash(self.sum(a)?, self.sum(b)?, u32::try_from(b.checked_sub(a)?).ok()?))
    }

    /// The identifiers passed ([`TextMark::ids`]).
    pub(crate) fn ids(&self) -> &[Symbol] {
        &self.ids
    }
}

/// The hash of the `n` tokens between two places.
pub(crate) fn text_between(a: TextMark, b: TextMark, n: u32) -> u64 {
    run_hash(a.sum, b.sum, n)
}

fn run_hash(a: u64, b: u64, n: u32) -> u64 {
    b.wrapping_sub(a.wrapping_mul(MULT.wrapping_pow(n)))
}

/// One token more. A token counts with its kind and its spelling (a
/// literal's prefix and suffix are part of it), never with its place.
fn add(sum: u64, t: &Token, sm: &SourceManager) -> u64 {
    let v = match t.kind {
        TokKind::Identifier(s) => 0x1_0000_0000 | u64::from(s.index()),
        TokKind::Punct(p) => 0x2_0000_0000 | p as u64,
        k => {
            let mut h = FxHasher::default();
            std::mem::discriminant(&k).hash(&mut h);
            sm.span_text(t.span).unwrap_or("").hash(&mut h);
            h.finish()
        }
    };
    let v = v.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    sum.wrapping_mul(MULT).wrapping_add(v ^ (v >> 29))
}

/// What the tokens of a function's declaration, up to its body, say about
/// which function it is ([basic.scope.scope]/3): the parameters of a
/// function called `name`; for a template or a specialization (`all`)
/// also what comes before and after them, but not its exception
/// specification. `None`: not understood, or a default argument is there,
/// which one entity has once ([dcl.fct.default]/4) and which could not be
/// written again if the two are the same function after all.
pub(crate) fn signature(
    toks: &[Token],
    name: Option<Symbol>,
    all: bool,
    kw: &Keywords,
    sm: &SourceManager,
) -> Option<u64> {
    let is = |t: &Token, p: Punct| t.kind == TokKind::Punct(p);
    let word = |t: &Token| match t.kind {
        TokKind::Identifier(s) => kw.get(s),
        _ => None,
    };
    // The parameter list: the parenthesis after the name, or after the
    // operator (`operator()` has one of its own).
    let at = toks.iter().position(|t| match name {
        Some(n) => t.kind == TokKind::Identifier(n),
        None => word(t) == Some(Kw::Operator),
    })?;
    let mut open = at + 1 + toks[at + 1..].iter().position(|t| is(t, Punct::LParen))?;
    if name.is_none() && open == at + 1 && toks.get(open + 1).is_some_and(|t| is(t, Punct::RParen))
    {
        open += 2;
    } else if name.is_some() && !all && open != at + 1 {
        return None;
    }
    let mut sum = 0;
    let mut i = if all { 0 } else { open };
    // Open brackets, and the `<` of a template-head.
    let mut depth = 0usize;
    let mut head = 0usize;
    let mut in_params = false;
    while let Some(t) = toks.get(i) {
        if i == open && depth == 0 {
            in_params = true;
        }
        let closing = is(t, Punct::RParen) || is(t, Punct::RSquare) || is(t, Punct::RBrace);
        if depth == 0 && head == 0 && (is(t, Punct::LBrace) || is(t, Punct::Semi)) {
            return Some(sum);
        }
        if word(t) == Some(Kw::Noexcept) && depth == 0 && head == 0 {
            i += 1;
            if toks.get(i).is_some_and(|t| is(t, Punct::LParen)) {
                i = close(toks, i)? + 1;
            }
            continue;
        }
        if is(t, Punct::Equal) && (in_params && depth == 1 || head == 1 && depth == 0) {
            return None;
        }
        if word(t) == Some(Kw::Template)
            && depth == 0
            && toks.get(i + 1).is_some_and(|t| is(t, Punct::Less))
        {
            head += 1;
            sum = add(add(sum, t, sm), &toks[i + 1], sm);
            i += 2;
            continue;
        } else if head > 0 && depth == 0 && is(t, Punct::Less) {
            head += 1;
        } else if head > 0 && depth == 0 && is(t, Punct::Greater) {
            head -= 1;
        } else if head > 0 && depth == 0 && is(t, Punct::GreaterGreater) {
            head = head.saturating_sub(2);
        }
        if is(t, Punct::LParen) || is(t, Punct::LSquare) || is(t, Punct::LBrace) {
            depth += 1;
        } else if closing {
            depth = depth.checked_sub(1)?;
        }
        sum = add(sum, toks.get(i)?, sm);
        i += 1;
        if in_params && depth == 0 && closing {
            in_params = false;
            open = usize::MAX;
            if !all {
                return Some(sum);
            }
        }
    }
    Some(sum)
}

/// The index of the bracket that closes the one at `i`.
fn close(toks: &[Token], i: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(i) {
        match t.kind {
            TokKind::Punct(Punct::LParen | Punct::LSquare | Punct::LBrace) => depth += 1,
            TokKind::Punct(Punct::RParen | Punct::RSquare | Punct::RBrace) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// What is known about the declarations of the current unit whose text
/// differs from the recorded one.
#[derive(Debug, Default)]
pub(crate) struct Differing {
    /// Per unit: records whose text is parsed again though it is the same,
    /// because it names something parsed again (first declarations).
    again: FxHashMap<u16, BTreeSet<u32>>,
    /// Per unit: the names of what the recorded declaration was taken for
    /// though the text differs. What names one of them is not parsed.
    kept: FxHashMap<u16, FxHashSet<Symbol>>,
    /// Per unit: its records by the names in them, and how many records
    /// there were when that was made.
    users: FxHashMap<u16, (u32, Users)>,
}

#[derive(Debug, Default)]
struct Users {
    recs: Vec<Rec>,
    by_name: FxHashMap<Symbol, Vec<u32>>,
}

impl Differing {
    /// Whether unit `unit` parses a declaration of `lo..hi` again.
    pub(crate) fn is_again(&self, unit: u16, lo: u32, hi: u32) -> bool {
        self.again.get(&unit).is_some_and(|s| s.range(lo..hi.max(lo + 1)).next().is_some())
    }
}

impl Parser<'_, '_> {
    /// The text here differs from `r`'s, which has the same position and
    /// length: whether to parse it. False: `r` is taken for it.
    pub(crate) fn text_differs(&mut self, r: &Rec, unit: u16) -> bool {
        if !r.leaf {
            // A namespace, a linkage specification or an export: its
            // declarations have records of their own.
            return true;
        }
        let at = self.token_index();
        let d = self.s.module_text_decl(r.lo, r.hi);
        let (names, sig): (FxHashSet<Symbol>, Option<u64>) = {
            let src = self.token_source();
            let toks = src.window(at, at + r.ntoks as usize).unwrap_or_default();
            let names = toks.iter().filter_map(|t| match t.kind {
                TokKind::Identifier(s) => Some(s),
                _ => None,
            });
            let sig = match d.kind {
                TextKind::Function { name, all } => signature(toks, name, all, &self.kw, self.sm),
                _ => None,
            };
            (names.collect(), sig)
        };
        let Some(mut m) = self.mods.take() else { return false };
        let kept = m.differing.kept.get(&unit).is_some_and(|k| k.iter().any(|s| names.contains(s)));
        let parse = if kept {
            false
        } else if d
            .names
            .as_ref()
            .is_some_and(|v| !v.is_empty() && !v.iter().any(|s| names.contains(s)))
        {
            // It declares something else.
            true
        } else {
            match d.kind {
                TextKind::Function { .. } if !d.own => {
                    // An entity of the global module: the same function has
                    // the same definition ([basic.def.odr]/15).
                    r.sig.is_some()
                        && sig.is_some()
                        && r.sig != sig
                        && self.s.module_text_hidden(r.lo, r.hi)
                }
                _ if !d.own
                    || !self.s.module_text_hidden(r.lo, r.hi)
                    || self.s.module_text_passed(r.lo, r.hi) =>
                {
                    false
                }
                TextKind::Function { .. } | TextKind::Variable => {
                    let users = self.users_of(&mut m, r, &d, unit).unwrap_or_default();
                    m.differing.again.entry(unit).or_default().extend(users);
                    true
                }
                TextKind::Type => match self.users_of(&mut m, r, &d, unit) {
                    Some(users) => {
                        m.differing.again.entry(unit).or_default().extend(users);
                        true
                    }
                    None => false,
                },
                _ => false,
            }
        };
        if !parse {
            m.differing.kept.entry(unit).or_default().extend(d.names.into_iter().flatten());
        }
        self.mods = Some(m);
        parse
    }

    /// The records of `r`'s unit that name what `r` declares, directly or
    /// through another of them, and are the unit's own as `r` is. `None`:
    /// a type among them is also named by one that is not, or by one
    /// already passed over, so parsing them again would split its users
    /// between two types.
    fn users_of(
        &self,
        m: &mut crate::modules::ParseModules,
        r: &Rec,
        d: &TextDecl,
        unit: u16,
    ) -> Option<BTreeSet<u32>> {
        let mut set = BTreeSet::from([r.lo]);
        let mut work = vec![(d.names.clone()?, d.kind == TextKind::Type)];
        let kept = m.differing.kept.get(&unit).cloned().unwrap_or_default();
        let src = self.token_source();
        let ids = src.text_ids();
        let users = m.users(r.unit, ids);
        while let Some((names, is_type)) = work.pop() {
            for &i in names.iter().filter_map(|s| users.by_name.get(s)).flatten() {
                let o = &users.recs[i as usize];
                if set.contains(&o.lo) {
                    continue;
                }
                let u = self.s.module_text_decl(o.lo, o.hi);
                if u.kind == TextKind::Nothing {
                    continue;
                }
                let own = u.own
                    && !self.s.module_text_passed(o.lo, o.hi)
                    && !ids[o.ids.0 as usize..o.ids.1 as usize].iter().any(|s| kept.contains(s));
                match u.names {
                    Some(v) if own => {
                        set.insert(o.lo);
                        work.push((v, u.kind == TextKind::Type));
                    }
                    _ if is_type => return None,
                    _ => {}
                }
            }
        }
        Some(set)
    }
}

impl crate::modules::ParseModules {
    fn users(&mut self, unit: u16, ids: &[Symbol]) -> &Users {
        let n = self.counts.get(&unit).copied().unwrap_or(0);
        let e = self.differing.users.entry(unit).or_default();
        if e.0 != n {
            let recs = self.records.values().flatten().filter(|o| o.unit == unit && o.leaf);
            let mut u = Users { recs: recs.copied().collect(), ..Users::default() };
            u.recs.sort_unstable_by_key(|o| o.lo);
            for (i, o) in (0u32..).zip(&u.recs) {
                let mut names = ids[o.ids.0 as usize..o.ids.1 as usize].to_vec();
                names.sort_unstable();
                names.dedup();
                for s in names {
                    u.by_name.entry(s).or_default().push(i);
                }
            }
            *e = (n, u);
        }
        &e.1
    }
}
