//! Reuse an ordinary product closure for a later test only after proving
//! equality in both directions. Numeric macro tables often have many
//! entry points to the same strongly connected set of products.
use super::super::macro_closure::{MacroId, PieceId, PieceSet};
use super::{Atom, Context, FxHashMap, Position, Reach, Site};

pub(super) struct Basis {
    pub initial: PieceSet,
    pub products: Vec<MacroId>,
}

pub(super) struct Memo<'a> {
    site: &'a Site,
    at: Position,
    reach: Reach,
    // For each old seed, the single seeds sufficient to recover it in
    // the presence of the invariant (non-number) root pieces.
    sources: Vec<PieceSet>,
}

fn numbers(site: &Site, cx: &Context<'_>) -> Option<Vec<PieceId>> {
    site.expression
        .iter()
        .filter_map(|atom| match atom {
            Atom::Number(id) => Some(cx.graph.piece_id(cx.syms.as_str(*id))),
            _ => None,
        })
        .collect()
}

impl<'a> Memo<'a> {
    pub(super) fn new(
        site: &'a Site,
        at: Position,
        mut reach: Reach,
        cx: &Context<'_>,
    ) -> Option<Self> {
        let basis = reach.basis.take()?;
        let seeds = numbers(site, cx)?;
        if seeds.is_empty() || seeds.len() > 8 {
            return None;
        }
        let graph = cx.graph;
        let fixed = |p| basis.initial.contains(p) && !seeds.contains(&p);
        // A two-piece split with one invariant side proves a sufficient
        // implication. We need not find every possible split: a missed
        // implication simply costs a normal site traversal.
        let mut previous: FxHashMap<PieceId, Vec<PieceId>> = FxHashMap::default();
        for m in basis.products {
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
        for target in seeds {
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
        Some(Self { site, at, reach, sources })
    }

    pub(super) fn covers(&self, site: &Site, at: &Position, cx: &Context<'_>) -> bool {
        // Only earlier stable user bindings (or no definitions anywhere)
        // were cached. Dominance therefore persists on the same arm path.
        if site.skipped
            || site.witness.is_none()
            || at.arms != self.at.arms
            || !cx.precedes(&self.at.path, &at.path)
            || self.site.expression.len() != site.expression.len()
            || !self
                .site
                .expression
                .iter()
                .zip(&site.expression)
                .all(|(a, b)| a == b || matches!((a, b), (Atom::Number(_), Atom::Number(_))))
        {
            return false;
        }
        let Some(seeds) = numbers(site, cx) else {
            return false;
        };
        // Monotonicity gives new ⊆ old from membership, old ⊆ new from
        // recovery. Thus all marks and paste witnesses are already present.
        if !seeds.iter().all(|&p| self.reach.pieces.contains(p))
            || !self.sources.iter().all(|sources| seeds.iter().any(|&p| sources.contains(p)))
        {
            return false;
        }
        self.reach.check_reads(cx, site);
        true
    }
}
