//! The shared graph covers every read definition. A test can select a
//! narrower set of lists (b3), and consumed or exempt tokens can differ
//! from unqualified graph edges. Project just these frontiers at the site.
use super::super::macro_closure::{Flags, MacroClosure, MacroId, Seen};
use super::{
    Atom, Context, Definition, FxHashSet, Inputs, NameTable, Origin, Punct, Reach, Symbol,
    is_pp_cond_builtin_op, is_pp_cond_keyword,
};

pub(super) struct Project<'a> {
    graph: &'a MacroClosure,
    special: FxHashSet<MacroId>,
}

fn special(def: &Definition, cx: &Context<'_>) -> bool {
    if !matches!(def.origin, Origin::User(_)) {
        return true;
    }
    def.body.iter().enumerate().any(|(i, atom)| {
        let Atom::Ident(id, _) = atom else {
            return false;
        };
        if def.params.contains(id) {
            return false;
        }
        let word = cx.syms.as_str(*id);
        let paste = Some(&Atom::Punct(Punct::HashHash));
        is_pp_cond_builtin_op(word)
            || word == "defined"
            || is_pp_cond_keyword(word)
            || cx.wrappers.contains_key(id)
            || def.body.get(i + 1) == paste
            || i > 0 && def.body.get(i - 1) == paste
    })
}

impl<'a> Project<'a> {
    pub(super) fn new(inputs: &Inputs, table: &NameTable, cx: &Context<'a>) -> Self {
        let graph = cx.graph();
        let mut pending = Vec::new();
        for &sym in inputs
            .defs
            .keys()
            .filter(|&id| inputs.defs[id].iter().any(|d| special(d, cx)))
            .chain(table.entries.iter().filter_map(|(id, e)| e.cmdline.then_some(id)))
        {
            let name = cx.syms.as_str(sym);
            pending.extend(graph.id(name));
            // Scratch-only definitions may have no record node.
            pending.extend_from_slice(graph.spellers(name));
        }
        let mut special = FxHashSet::default();
        while let Some(m) = pending.pop() {
            if special.insert(m) {
                pending.extend_from_slice(graph.spellers(graph.name(m)));
            }
        }
        Self { graph, special }
    }

    fn ordinary(&self, m: MacroId) -> bool {
        self.graph.complete() && !self.special.contains(&m)
    }

    pub(super) fn include(&self, cx: &Context<'_>, reach: &mut Reach, sym: Symbol) -> bool {
        if reach.expanded.contains(&sym) {
            return true;
        }
        let Some(m) = self.graph.id(cx.syms.as_str(sym)).filter(|&m| self.ordinary(m)) else {
            return false;
        };
        reach.products_closed = false;
        self.add_roots(cx, reach, &[m]);
        true
    }

    fn add_roots(&self, cx: &Context<'_>, reach: &mut Reach, roots: &[MacroId]) {
        let graph = self.graph;
        let mut seen = std::mem::take(&mut reach.walked);
        graph.for_each_reachable(roots, &mut seen, |m| {
            let sym = cx.syms.intern(graph.name(m));
            reach.expanded.insert(sym);
            reach.add(sym, false);
            for &p in graph.idents(m) {
                reach.add(cx.syms.intern(graph.piece(p)), false);
            }
        });
        reach.walked = seen;
        for &root in roots {
            reach.flags |= graph.reach(root);
            reach.pieces.union_with(graph.reach_pieces(root));
        }
    }

    /// Product closure is exact on ordinary components. If the upper
    /// bound crosses a projected component, admit only products already
    /// spelled by the current site and follow those selected lists first.
    pub(super) fn products(&self, cx: &Context<'_>, reach: &mut Reach, defined: bool) -> bool {
        let mut flags = reach.flags;
        let mut pieces = reach.pieces.clone();
        let mut found = Vec::new();
        let graph = self.graph;
        graph.close_products(&mut pieces, &reach.extra, &mut flags, &mut Seen::default(), |m| {
            found.push(m);
        });
        if found.iter().all(|&m| self.ordinary(m)) {
            if defined && !found.is_empty() {
                return false;
            }
            let initial = std::mem::replace(&mut reach.pieces, pieces);
            reach.flags = flags;
            self.add_roots(cx, reach, &found);
            reach.products_closed = true;
            if found.len() >= 32 {
                reach.basis = Some(super::memo::Basis { initial, products: found });
            }
        } else {
            for m in found {
                if graph.can_form(graph.name(m), &reach.pieces, &reach.extra) {
                    if defined {
                        return false;
                    }
                    reach.add(cx.syms.intern(graph.name(m)), false);
                }
            }
        }
        !reach.flags.intersects(Flags::BUILTIN | Flags::ESCAPED)
            && !graph.can_form("defined", &reach.pieces, &reach.extra)
            && !kiln_pp::Builtin::ALL
                .iter()
                .any(|&(name, _)| graph.can_form(name, &reach.pieces, &reach.extra))
    }
}
