//! Incremental word break. The prefix index and suffix splits depend only
//! on the vocabulary of the record. Which splits are enabled is site-local.
use super::{FxHashMap, FxHashSet, Interner, Pieces, Reach, Symbol};

type Tail<'a> = (Symbol, &'a str);

pub(super) struct Index<'a> {
    syms: &'a Interner,
    names: Vec<(&'a str, Symbol)>,
    forbidden: FxHashSet<Symbol>,
    roots: FxHashMap<Symbol, Vec<Tail<'a>>>,
    splits: FxHashMap<&'a str, Vec<Tail<'a>>>,
}

impl<'a> Index<'a> {
    pub(super) fn new(syms: &'a Interner, mut names: Vec<(&'a str, Symbol)>) -> Self {
        let forbidden: FxHashSet<_> = kiln_pp::Builtin::ALL
            .iter()
            .map(|&(name, _)| name)
            .chain(["defined"])
            .map(|s| syms.intern(s))
            .collect();
        names.extend(forbidden.iter().map(|&id| (syms.as_str(id), id)));
        names.sort_unstable_by_key(|&(name, _)| name);
        names.dedup();
        Self { syms, names, forbidden, roots: FxHashMap::default(), splits: FxHashMap::default() }
    }

    /// Strict first prefix: one piece alone never forms a product.
    fn roots(&mut self, part: Symbol) -> &[Tail<'a>] {
        self.roots.entry(part).or_insert_with(|| {
            let prefix = self.syms.as_str(part);
            let start = self.names.partition_point(|&(word, _)| word <= prefix);
            self.names[start..]
                .iter()
                .map_while(|&(word, id)| word.strip_prefix(prefix).map(|tail| (id, tail)))
                .collect()
        })
    }

    /// Every possible piece was interned while reading the input lists,
    /// including those not reached yet and preprocessing numbers.
    fn splits(&mut self, tail: &'a str) -> &[Tail<'a>] {
        self.splits.entry(tail).or_insert_with(|| {
            tail.char_indices()
                .map(|(i, c)| i + c.len_utf8())
                .filter_map(|end| self.syms.get(&tail[..end]).map(|part| (part, &tail[end..])))
                .collect()
        })
    }
}

#[derive(Default)]
pub(super) struct Products<'a> {
    pub(super) pieces: Pieces,
    waiting: FxHashMap<Symbol, Vec<Tail<'a>>>,
    visited: FxHashSet<Tail<'a>>,
}

impl<'a> Products<'a> {
    /// Adding a piece activates its first-prefix matches and any earlier
    /// splits waiting for it. Each (candidate, remaining suffix) advances
    /// at most once, even across cycles in the replacement graph.
    pub(super) fn advance(
        &mut self,
        index: &mut Index<'a>,
        reach: &mut Reach,
        defined: bool,
    ) -> bool {
        let mut work = Vec::new();
        for part in reach.fresh.drain(..) {
            self.pieces.insert(index.syms.as_str(part));
            work.extend_from_slice(index.roots(part));
            if let Some(tails) = self.waiting.remove(&part) {
                work.extend(tails);
            }
        }
        while let Some((id, tail)) = work.pop() {
            if !self.visited.insert((id, tail)) {
                continue;
            }
            if tail.is_empty() {
                if defined || index.forbidden.contains(&id) {
                    return false;
                }
                reach.add(id, false);
            } else {
                for &(part, rest) in index.splits(tail) {
                    if reach.parts.contains(&part) {
                        work.push((id, rest));
                    } else {
                        self.waiting.entry(part).or_default().push((id, rest));
                    }
                }
            }
        }
        true
    }
}
