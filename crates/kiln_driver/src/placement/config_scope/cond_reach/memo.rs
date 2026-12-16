//! Reuse an ordinary product closure for a later test only after proving
//! equality in both directions. Numeric macro tables often have many
//! entry points to the same strongly connected set of products.
use super::super::macro_closure::{MacroId, PieceId, PieceSet};
use super::{Atom, CondIx, Context, FxHashMap, NameTable, Pieces, Position, Reach, Site, Symbol};

pub(super) struct Basis {
    pub initial: PieceSet,
    pub products: Vec<MacroId>,
}

// A memo is specific to a token shape and to the shortest arm prefix
// required by *every* binding it traversed. Only globally dominant user
// bindings (and permanently absent names) permit a move between siblings.
#[derive(Default)]
pub(super) struct Cache<'a> {
    entries: FxHashMap<Shape, FxHashMap<Vec<CondIx>, Memo>>,
    tails: Option<Vec<&'a str>>,
}

#[derive(Hash, PartialEq, Eq)]
struct Shape {
    tokens: Vec<Option<Atom>>,
    seedless: bool,
}

struct Trial {
    shape: Shape,
    seeds: Vec<PieceId>,
    inert: Vec<Symbol>,
}

struct Memo {
    at: Position,
    reach: Reach,
    trial: Trial,
    sources: Option<Vec<PieceSet>>,
}

impl<'a> Cache<'a> {
    // A number absent from the graph can still create a new name, even
    // together with other fresh numbers. Exclude it from the equivalence
    // proof only if it occurs nowhere in any candidate product. Retain it
    // in this site's Pieces for later, unenumerated paste queries.
    fn trial(
        &mut self,
        site: &Site,
        cx: &Context<'a>,
        names: &[(&'a str, Symbol)],
    ) -> Option<Trial> {
        if site.skipped || site.witness.is_none() {
            return None;
        }
        let mut seeds = Vec::new();
        let mut inert = Vec::new();
        for &token in &site.expression {
            let Atom::Number(id) = token else { continue };
            if seeds.len() + inert.len() >= 8 {
                return None;
            }
            let word = cx.syms.as_str(id);
            if let Some(p) = cx.graph().piece_id(word) {
                seeds.push(p);
            } else {
                let tails = self.tails.get_or_insert_with(|| {
                    let mut suffixes = Vec::new();
                    for text in cx
                        .graph()
                        .names()
                        .chain(names.iter().map(|n| n.0))
                        .chain(kiln_pp::Builtin::ALL.iter().map(|pair| pair.0))
                        .chain(["defined"])
                    {
                        for (i, ch) in text.char_indices() {
                            if ch.is_ascii_digit() || ch == '.' {
                                suffixes.push(&text[i..]);
                            }
                        }
                    }
                    suffixes.sort_unstable();
                    suffixes.dedup();
                    suffixes
                });
                if !word.starts_with(|ch: char| ch.is_ascii_digit() || ch == '.')
                    || tails
                        .get(tails.partition_point(|&s| s < word))
                        .is_some_and(|s| s.starts_with(word))
                {
                    return None;
                }
                inert.push(id);
            }
        }
        if seeds.is_empty() && inert.is_empty() {
            return None;
        }
        let tokens = site
            .expression
            .iter()
            .map(|&atom| (!matches!(atom, Atom::Number(_))).then_some(atom))
            .collect();
        let shape = Shape { tokens, seedless: seeds.is_empty() };
        Some(Trial { shape, seeds, inert })
    }

    pub(super) fn covers(
        &mut self,
        site: &Site,
        at: &Position,
        cx: &Context<'a>,
        names: &[(&'a str, Symbol)],
        table: &mut NameTable,
    ) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let Some(trial) = self.trial(site, cx, names) else {
            return false;
        };
        let Some(paths) = self.entries.get_mut(&trial.shape) else {
            return false;
        };
        for depth in (0..=at.arms.len()).rev() {
            if let Some(memo) = paths.get_mut(&at.arms[..depth])
                && cx.precedes(&memo.at.path, &at.path)
                && memo.covers(&trial, cx)
            {
                memo.reach.check_reads(cx, site);
                if !trial.inert.is_empty() {
                    table.paste_sites.push(memo.pieces(cx, &trial));
                }
                return true;
            }
        }
        false
    }

    pub(super) fn store(
        &mut self,
        site: &Site,
        mut at: Position,
        required: usize,
        reach: Reach,
        cx: &Context<'a>,
        names: &[(&'a str, Symbol)],
    ) {
        let Some(trial) = self.trial(site, cx, names) else {
            return;
        };
        if !trial.shape.seedless && reach.basis.is_none() {
            return;
        }
        at.arms.truncate(required);
        let shape = Shape { tokens: trial.shape.tokens.clone(), seedless: trial.shape.seedless };
        self.entries
            .entry(shape)
            .or_default()
            .entry(std::mem::take(&mut at.arms))
            .or_insert(Memo { at, reach, trial, sources: None });
    }
}

impl Memo {
    fn pieces(&self, cx: &Context<'_>, trial: &Trial) -> Pieces {
        let mut pieces = Pieces::default();
        for p in self.reach.pieces.ids() {
            pieces.insert(cx.graph().piece(p));
        }
        for s in self.reach.extra.iter() {
            if !self.trial.inert.iter().any(|&id| cx.syms.as_str(id) == s) {
                pieces.insert(s);
            }
        }
        for &id in &trial.inert {
            pieces.insert(cx.syms.as_str(id));
        }
        pieces
    }

    fn sources(basis: &Basis, seeds: &[PieceId], cx: &Context<'_>) -> Vec<PieceSet> {
        #[cfg(test)]
        super::counts::IMPLICATIONS.with(|c| c.set(c.get() + 1));
        let graph = cx.graph();
        let fixed = |p| basis.initial.contains(p) && !seeds.contains(&p);
        // A two-piece split with one invariant side proves a sufficient
        // implication. We need not find every possible split: a missed
        // implication simply costs a normal site traversal.
        let mut previous: FxHashMap<PieceId, Vec<PieceId>> = FxHashMap::default();
        for &m in &basis.products {
            let name = graph.name(m);
            for (i, _) in name.char_indices().skip(1) {
                let (Some(a), Some(b)) = (graph.piece_id(&name[..i]), graph.piece_id(&name[i..]))
                else {
                    continue;
                };
                let input = if fixed(a) {
                    b
                } else if fixed(b) {
                    a
                } else {
                    continue;
                };
                for output in graph.reach_pieces(m).ids() {
                    previous.entry(output).or_default().push(input);
                }
            }
        }
        let mut sources = Vec::new();
        for &target in seeds {
            let mut pending = vec![target];
            let mut can_recover = PieceSet::default();
            while let Some(id) = pending.pop() {
                if !can_recover.contains(id) {
                    can_recover.insert(id);
                    if let Some(edges) = previous.get(&id) {
                        pending.extend_from_slice(edges);
                    }
                }
            }
            sources.push(can_recover);
        }
        sources
    }

    fn covers(&mut self, trial: &Trial, cx: &Context<'_>) -> bool {
        if trial.shape.seedless || trial.seeds == self.trial.seeds {
            return true;
        }
        // Membership is cheap. Build the reverse implication graph only
        // for a later compatible site which could actually use it.
        if !trial.seeds.iter().all(|&p| self.reach.pieces.contains(p)) {
            return false;
        }
        let Some(basis) = &self.reach.basis else {
            return false;
        };
        let sources =
            self.sources.get_or_insert_with(|| Self::sources(basis, &self.trial.seeds, cx));
        // Monotonicity gives new ⊆ old from membership, old ⊆ new from
        // recovery. Thus all marks and paste witnesses are already present.
        sources.iter().all(|source| trial.seeds.iter().any(|&p| source.contains(p)))
    }
}
