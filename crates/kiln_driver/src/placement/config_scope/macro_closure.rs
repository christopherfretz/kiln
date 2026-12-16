//! Per-record union of every read replacement list, independent of
//! source order and test-site binding. All handles belong to one closure.
//! Spellings are owned so callers can use distinct private interners.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::{
    FxHashMap, FxHashSet, Interner, Punct, SourceManager, Symbol, TokKind, Token, pieces::Pieces,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Atom {
    Ident(Symbol, bool),
    Number(Symbol),
    EscapedNumber,
    Punct(Punct),
    Other,
}

impl Atom {
    pub(super) fn read(sm: &SourceManager, interner: &Interner, t: Token) -> Self {
        match t.kind {
            TokKind::Identifier(id) => {
                Self::Ident(id, sm.span_text(t.span).is_some_and(|s| !s.contains('\\')))
            }
            TokKind::PpNumber => sm
                .span_text(t.span)
                .filter(|s| !s.contains('\\'))
                .map_or(Self::EscapedNumber, |s| Self::Number(interner.intern(s))),
            TokKind::Punct(p) => Self::Punct(p),
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Flags(u16);

impl Flags {
    pub(super) const PASTE: Self = Self(1);
    pub(super) const STRINGIFY: Self = Self(1 << 1);
    pub(super) const OPENS_PAREN: Self = Self(1 << 2);
    pub(super) const CLOSES_PAREN: Self = Self(1 << 3);
    pub(super) const TAIL_IDENT: Self = Self(1 << 4);
    pub(super) const DERIVED_CALLEE: Self = Self(1 << 5);
    pub(super) const EMPTY: Self = Self(1 << 6);
    pub(super) const FUNC: Self = Self(1 << 7);
    pub(super) const OBJ: Self = Self(1 << 8);
    pub(super) const DEFINED: Self = Self(1 << 9);
    pub(super) const BUILTIN: Self = Self(1 << 10);
    pub(super) const ESCAPED: Self = Self(1 << 11);
    pub(super) const LIVE: Self = Self(1 << 12);
    pub(super) const SKIPPED: Self = Self(1 << 13);
    pub(super) const NONFILE: Self = Self(1 << 14);
    pub(super) const STATE_CHANGE: Self = Self(1 << 15);

    pub(super) const fn empty() -> Self {
        Self(0)
    }
    pub(super) const fn contains(self, flags: Self) -> bool {
        self.0 & flags.0 == flags.0
    }
    pub(super) const fn intersects(self, flags: Self) -> bool {
        self.0 & flags.0 != 0
    }
    pub(super) fn insert(&mut self, flags: Self) {
        self.0 |= flags.0;
    }
}

impl std::ops::BitOr for Flags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Flags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct MacroId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct PieceId(u32);

#[derive(Clone, Default)]
pub(super) struct PieceSet(Box<[u64]>);

impl PieceSet {
    pub(super) fn contains(&self, id: PieceId) -> bool {
        self.0.get(id.0 as usize / 64).is_some_and(|word| word & (1 << (id.0 % 64)) != 0)
    }

    fn grow(&mut self, size: usize) {
        if self.0.len() < size {
            let mut words = std::mem::take(&mut self.0).into_vec();
            words.resize(size, 0);
            self.0 = words.into_boxed_slice();
        }
    }

    pub(super) fn insert(&mut self, id: PieceId) {
        let index = id.0 as usize / 64;
        self.grow(index + 1);
        self.0[index] |= 1 << (id.0 % 64);
    }

    pub(super) fn union_with(&mut self, other: &Self) {
        self.grow(other.0.len());
        for (word, &more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = PieceId> + '_ {
        self.0.iter().enumerate().flat_map(|(i, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let id = PieceId(64 * i as u32 + bits.trailing_zeros());
                bits &= bits - 1;
                Some(id)
            })
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum DefOrigin {
    Live,
    Skipped,
    NonFile,
    Scratch,
}

#[derive(Default)]
pub(super) struct Seen(FxHashSet<MacroId>);

impl Seen {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Default)]
struct Node {
    own: Flags,
    pieces: Vec<PieceId>,
    idents: Vec<PieceId>,
    edges: Vec<MacroId>,
    component: usize,
}

#[derive(Default)]
struct Vocabulary {
    ids: FxHashMap<Box<str>, PieceId>,
    spellings: Vec<Box<str>>,
}

impl Vocabulary {
    fn intern(&mut self, s: &str) -> PieceId {
        if let Some(&id) = self.ids.get(s) {
            return id;
        }
        let id = PieceId(self.spellings.len() as u32);
        self.spellings.push(s.into());
        self.ids.insert(s.into(), id);
        id
    }
}

pub(super) struct Builder<'a> {
    syms: &'a Interner,
    nodes: BTreeMap<Box<str>, Node>,
    vocab: Vocabulary,
    complete: bool,
    unbalanced_brackets: bool,
}

impl<'a> Builder<'a> {
    pub(super) fn new(syms: &'a Interner) -> Self {
        Self {
            syms,
            nodes: BTreeMap::new(),
            vocab: Vocabulary::default(),
            complete: true,
            unbalanced_brackets: false,
        }
    }

    pub(super) fn state_change(&mut self, name: &str) {
        self.nodes.entry(name.into()).or_default().own |= Flags::STATE_CHANGE;
    }

    pub(super) fn unreadable(&mut self) {
        self.complete = false;
    }

    pub(super) fn define(
        &mut self,
        name: &str,
        func_like: bool,
        params: &[Symbol],
        body: &[Atom],
        origin: DefOrigin,
    ) {
        let node = self.nodes.entry(name.into()).or_default();
        let flags = &mut node.own;
        *flags |= if func_like { Flags::FUNC } else { Flags::OBJ };
        *flags |= match origin {
            DefOrigin::Live => Flags::LIVE,
            DefOrigin::Skipped | DefOrigin::Scratch => Flags::SKIPPED,
            DefOrigin::NonFile => Flags::NONFILE,
        };
        if body.is_empty() {
            *flags |= Flags::EMPTY;
        }
        if matches!(body.last(), Some(Atom::Ident(..))) {
            *flags |= Flags::TAIL_IDENT;
        }
        let mut depth = 0usize;
        let mut brackets = 0usize;
        for (i, &atom) in body.iter().enumerate() {
            match atom {
                Atom::Ident(id, clean) => {
                    if !clean {
                        *flags |= Flags::ESCAPED;
                    }
                    if params.contains(&id) {
                        continue;
                    }
                    let spelling = self.syms.as_str(id);
                    if spelling == "defined" {
                        *flags |= Flags::DEFINED;
                    }
                    if super::is_fixed_builtin_macro(spelling) {
                        *flags |= Flags::BUILTIN;
                    }
                    let piece = self.vocab.intern(spelling);
                    node.idents.push(piece);
                    node.pieces.push(piece);
                }
                Atom::Number(id) => node.pieces.push(self.vocab.intern(self.syms.as_str(id))),
                Atom::EscapedNumber => *flags |= Flags::ESCAPED,
                Atom::Punct(Punct::HashHash) => *flags |= Flags::PASTE,
                Atom::Punct(Punct::Hash) => *flags |= Flags::STRINGIFY,
                Atom::Punct(Punct::LSquare) => brackets += 1,
                Atom::Punct(Punct::RSquare) if brackets == 0 => self.unbalanced_brackets = true,
                Atom::Punct(Punct::RSquare) => brackets -= 1,
                Atom::Punct(Punct::LParen) => {
                    depth += 1;
                    if matches!(&body[..i], [.., Atom::Ident(id, _)] if params.contains(id))
                        || matches!(&body[..i], [.., Atom::Punct(Punct::HashHash), _])
                    {
                        *flags |= Flags::DERIVED_CALLEE;
                    }
                }
                Atom::Punct(Punct::RParen) if depth == 0 => *flags |= Flags::CLOSES_PAREN,
                Atom::Punct(Punct::RParen) => depth -= 1,
                _ => {}
            }
        }
        self.unbalanced_brackets |= brackets != 0;
        if depth != 0 {
            *flags |= Flags::OPENS_PAREN;
        }
    }

    pub(super) fn finish(self) -> MacroClosure {
        #[cfg(test)]
        super::cond_reach::counts::GRAPHS.with(|c| c.set(c.get() + 1));
        let (names, mut nodes): (Vec<_>, Vec<_>) = self.nodes.into_iter().unzip();
        let mut spellers = vec![Vec::new(); self.vocab.spellings.len()];
        let mut all_flags = Flags::empty();
        for (i, node) in nodes.iter_mut().enumerate() {
            all_flags |= node.own;
            node.idents.sort_unstable();
            node.idents.dedup();
            for &p in &node.idents {
                spellers[p.0 as usize].push(MacroId(i as u32));
                if let Ok(n) = names.binary_search(&self.vocab.spellings[p.0 as usize]) {
                    node.edges.push(MacroId(n as u32));
                }
            }
        }
        let mut all_pieces = PieceSet::default();
        let mut components: Vec<Component> = Vec::new();
        for members in tarjan(&nodes) {
            let mut pieces = PieceSet::default();
            let mut flags = Flags::empty();
            for &m in &members {
                nodes[m.0 as usize].component = components.len();
            }
            for &m in &members {
                let node = &nodes[m.0 as usize];
                flags |= node.own;
                for &p in &node.pieces {
                    pieces.insert(p);
                }
                for &next in &node.edges {
                    let target = nodes[next.0 as usize].component;
                    if target != components.len() {
                        let dep = &components[target];
                        flags |= dep.flags;
                        pieces.union_with(&dep.pieces);
                    }
                }
            }
            all_pieces.union_with(&pieces);
            components.push(Component { flags, pieces, members });
        }
        MacroClosure {
            names,
            nodes,
            components,
            vocab: self.vocab,
            spellers,
            all_flags,
            all_pieces,
            complete: self.complete,
            unbalanced_brackets: self.unbalanced_brackets,
            substrings: OnceLock::new(),
        }
    }
}

/// Iterative Tarjan walk. A chain of aliases can be as deep as the file.
/// A component is emitted after all its outgoing components.
fn tarjan(nodes: &[Node]) -> Vec<Vec<MacroId>> {
    let mut order = vec![usize::MAX; nodes.len()];
    let mut low = vec![0; nodes.len()];
    let mut active = vec![false; nodes.len()];
    let mut stack = Vec::new();
    let mut calls = Vec::new();
    let mut output = Vec::new();
    let mut next = 0;
    for root in 0..nodes.len() {
        if order[root] != usize::MAX {
            continue;
        }
        calls.push((root, 0));
        while let Some((i, edge)) = calls.pop() {
            if edge == 0 {
                order[i] = next;
                low[i] = next;
                next += 1;
                active[i] = true;
                stack.push(i);
            }
            if let Some(&to) = nodes[i].edges.get(edge) {
                calls.push((i, edge + 1));
                let j = to.0 as usize;
                if order[j] == usize::MAX {
                    calls.push((j, 0));
                } else if active[j] {
                    low[i] = low[i].min(order[j]);
                }
                continue;
            }
            if low[i] == order[i] {
                let mut members = Vec::new();
                while let Some(j) = stack.pop() {
                    active[j] = false;
                    members.push(MacroId(j as u32));
                    if i == j {
                        break;
                    }
                }
                output.push(members);
            }
            if let Some(&(parent, _)) = calls.last() {
                low[parent] = low[parent].min(low[i]);
            }
        }
    }
    output
}

struct Component {
    flags: Flags,
    pieces: PieceSet,
    members: Vec<MacroId>,
}

pub(super) struct MacroClosure {
    names: Vec<Box<str>>,
    nodes: Vec<Node>,
    components: Vec<Component>,
    vocab: Vocabulary,
    spellers: Vec<Vec<MacroId>>,
    all_flags: Flags,
    all_pieces: PieceSet,
    complete: bool,
    unbalanced_brackets: bool,
    substrings: OnceLock<Vec<Vec<MacroId>>>,
}

impl MacroClosure {
    pub(super) fn brackets_balanced(&self) -> bool {
        !self.unbalanced_brackets
    }

    pub(super) fn complete(&self) -> bool {
        self.complete
    }

    pub(super) fn id(&self, name: &str) -> Option<MacroId> {
        self.names.binary_search_by(|s| s.as_ref().cmp(name)).ok().map(|i| MacroId(i as u32))
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(AsRef::as_ref)
    }

    pub(super) fn name(&self, m: MacroId) -> &str {
        &self.names[m.0 as usize]
    }

    pub(super) fn own(&self, m: MacroId) -> Flags {
        self.nodes[m.0 as usize].own
    }

    fn component(&self, m: MacroId) -> &Component {
        &self.components[self.nodes[m.0 as usize].component]
    }

    pub(super) fn reach(&self, m: MacroId) -> Flags {
        self.component(m).flags
    }

    pub(super) fn reach_pieces(&self, m: MacroId) -> &PieceSet {
        &self.component(m).pieces
    }

    pub(super) fn idents(&self, m: MacroId) -> &[PieceId] {
        &self.nodes[m.0 as usize].idents
    }

    /// Visit each dependency once, including the roots. Reuse seen for
    /// additional roots of the same traversal, clear it between sites.
    pub(super) fn for_each_reachable(
        &self,
        roots: &[MacroId],
        seen: &mut Seen,
        mut f: impl FnMut(MacroId),
    ) {
        let mut pending = roots.to_vec();
        while let Some(m) = pending.pop() {
            if seen.0.contains(&m) {
                continue;
            }
            for &n in &self.component(m).members {
                if seen.0.insert(n) {
                    f(n);
                    pending.extend_from_slice(&self.nodes[n.0 as usize].edges);
                }
            }
        }
    }

    pub(super) fn all_flags(&self) -> Flags {
        self.all_flags
    }

    pub(super) fn all_pieces(&self) -> &PieceSet {
        &self.all_pieces
    }

    pub(super) fn spellers(&self, name: &str) -> &[MacroId] {
        self.piece_id(name).map_or(&[], |p| &self.spellers[p.0 as usize])
    }

    pub(super) fn piece_id(&self, spelling: &str) -> Option<PieceId> {
        self.vocab.ids.get(spelling).copied()
    }

    pub(super) fn piece(&self, p: PieceId) -> &str {
        &self.vocab.spellings[p.0 as usize]
    }

    /// At least two nonempty pieces, with no dependence on vocabulary size.
    pub(super) fn can_form(&self, target: &str, set: &PieceSet, extra: &Pieces) -> bool {
        let has = |s| extra.contains(s) || self.piece_id(s).is_some_and(|p| set.contains(p));
        let mut reachable = vec![false; target.len() + 1];
        reachable[0] = true;
        for (i, _) in target.char_indices() {
            if !reachable[i] {
                continue;
            }
            if i > 0 && has(&target[i..]) {
                return true;
            }
            for (j, _) in target.char_indices().filter(|&(j, _)| j > i) {
                if !reachable[j] && has(&target[i..j]) {
                    reachable[j] = true;
                }
            }
        }
        false
    }

    /// A later piece can enable a split anywhere in a candidate name.
    pub(super) fn names_containing(&self, p: PieceId) -> &[MacroId] {
        let rows = self.substrings.get_or_init(|| {
            // Only lengths represented at this leading byte can contribute
            // a piece. Most positions in long predefine names have none.
            let mut lengths = vec![Vec::new(); 256];
            for piece in &self.vocab.spellings {
                if let Some(&first) = piece.as_bytes().first() {
                    lengths[usize::from(first)].push(piece.len());
                }
            }
            for list in &mut lengths {
                list.sort_unstable();
                list.dedup();
            }
            let mut rows = vec![Vec::new(); self.vocab.spellings.len()];
            for (i, name) in self.names.iter().enumerate() {
                let m = MacroId(i as u32);
                for (start, _) in name.char_indices() {
                    let tail = &name[start..];
                    for &len in &lengths[usize::from(tail.as_bytes()[0])] {
                        if len > tail.len() {
                            break;
                        }
                        if let Some(id) = tail.get(..len).and_then(|s| self.piece_id(s)) {
                            let row = &mut rows[id.0 as usize];
                            if row.last() != Some(&m) {
                                row.push(m);
                            }
                        }
                    }
                }
            }
            rows
        });
        &rows[p.0 as usize]
    }

    /// Each new piece wakes exactly the rows it can affect. Report each
    /// product once, even if its spelling was already an ordinary root.
    /// Use a separate Seen for the later dependency traversal.
    pub(super) fn close_products(
        &self,
        set: &mut PieceSet,
        extra: &Pieces,
        flags: &mut Flags,
        seen: &mut Seen,
        mut f: impl FnMut(MacroId),
    ) {
        #[cfg(test)]
        super::cond_reach::counts::TRAVERSALS.with(|c| c.set(c.get() + 1));
        let mut pending = FxHashSet::default();
        for p in set.ids() {
            pending.extend(self.names_containing(p).iter().copied());
        }
        for s in extra.iter() {
            if let Some(p) = self.piece_id(s) {
                pending.extend(self.names_containing(p).iter().copied());
            } else {
                for (i, name) in self.names.iter().enumerate() {
                    if name.contains(s) {
                        pending.insert(MacroId(i as u32));
                    }
                }
            }
        }
        let mut batch = Vec::new();
        while !pending.is_empty() {
            batch.extend(pending.drain());
            for m in batch.drain(..) {
                if seen.0.contains(&m) || !self.can_form(self.name(m), set, extra) {
                    continue;
                }
                seen.0.insert(m);
                f(m);
                *flags |= self.reach(m);
                for p in self.reach_pieces(m).ids() {
                    if !set.contains(p) {
                        set.insert(p);
                        pending.extend(self.names_containing(p).iter().copied());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Atom, Builder, DefOrigin, Flags, Interner, PieceSet, Pieces, Punct, Seen};

    #[test]
    fn flags_distinguish_origins_operators_and_parameter_callees() {
        let syms = Interner::new();
        let mut builder = Builder::new(&syms);
        let arg = syms.intern("arg");
        let param = Atom::Ident(arg, true);
        let body = [
            Atom::Punct(Punct::Hash),
            param,
            Atom::Punct(Punct::RParen),
            param,
            Atom::Punct(Punct::LParen),
            Atom::Ident(syms.intern("defined"), true),
            Atom::Ident(syms.intern("__LINE__"), false),
            param,
        ];
        builder.define("F", true, &[arg], &body, DefOrigin::Live);
        builder.define("F", false, &[], &[], DefOrigin::Skipped);
        builder.define(
            "G",
            false,
            &[],
            &[
                Atom::Ident(syms.intern("A"), true),
                Atom::Punct(Punct::HashHash),
                Atom::Ident(syms.intern("B"), true),
                Atom::Punct(Punct::LParen),
                Atom::Punct(Punct::RParen),
            ],
            DefOrigin::NonFile,
        );
        builder.state_change("F");
        builder.unreadable();
        let graph = builder.finish();
        assert!(!graph.complete());
        let f = graph.own(graph.id("F").unwrap());
        assert!(f.contains(
            Flags::LIVE
                | Flags::SKIPPED
                | Flags::STATE_CHANGE
                | Flags::ESCAPED
                | Flags::DEFINED
                | Flags::BUILTIN
                | Flags::OBJ
                | Flags::FUNC
                | Flags::EMPTY
                | Flags::TAIL_IDENT
                | Flags::OPENS_PAREN
                | Flags::CLOSES_PAREN
                | Flags::STRINGIFY
                | Flags::DERIVED_CALLEE
        ));
        assert!(!f.intersects(Flags::PASTE | Flags::NONFILE));
        assert!(graph.piece_id("arg").is_none());
        let g = graph.own(graph.id("G").unwrap());
        assert_eq!(g, Flags::PASTE | Flags::OBJ | Flags::NONFILE | Flags::DERIVED_CALLEE);
        assert_eq!(graph.all_flags(), f | g);
    }

    #[test]
    fn cycle_unites_members_and_outgoing_dependencies() {
        let syms = Interner::new();
        let word = |s| Atom::Ident(syms.intern(s), true);
        let mut builder = Builder::new(&syms);
        builder.define("A", false, &[], &[word("B")], DefOrigin::Live);
        builder.define("B", false, &[], &[word("A"), word("C")], DefOrigin::Scratch);
        builder.define(
            "C",
            false,
            &[],
            &[word("HA"), Atom::Punct(Punct::HashHash), Atom::Number(syms.intern("1"))],
            DefOrigin::Live,
        );
        let graph = builder.finish();
        assert!(graph.complete());
        let [a, b, c] = ["A", "B", "C"].map(|n| graph.id(n).unwrap());
        assert_eq!(graph.reach(a), graph.reach(b));
        assert!(graph.reach(a).contains(Flags::PASTE | Flags::LIVE | Flags::SKIPPED));
        assert!(!graph.own(a).contains(Flags::PASTE));
        assert_eq!(graph.spellers("C"), &[b]);
        assert_eq!(graph.piece(graph.idents(a)[0]), "B");
        assert!(graph.reach_pieces(b).contains(graph.piece_id("1").unwrap()));
        assert!(!graph.reach_pieces(c).contains(graph.piece_id("B").unwrap()));
        let mut seen = Seen::default();
        let mut visited = Vec::new();
        graph.for_each_reachable(&[a, b], &mut seen, |m| visited.push(m));
        graph.for_each_reachable(&[c], &mut seen, |m| visited.push(m));
        visited.sort_unstable();
        assert_eq!(visited, [a, b, c]);
        seen.clear();
        let mut extra = Pieces::default();
        extra.insert("Z");
        assert!(graph.can_form("HA1Z", graph.reach_pieces(a), &extra));
        assert!(graph.can_form("ZZ", &PieceSet::default(), &extra));
        assert!(!graph.can_form("HA", graph.all_pieces(), &extra));
        assert!(!graph.can_form("HA2Z", graph.all_pieces(), &extra));
    }

    #[test]
    fn late_suffixes_activate_numeric_table_rows() {
        let syms = Interner::new();
        let mut builder = Builder::new(&syms);
        let param = syms.intern("x");
        builder.define(
            "INC",
            true,
            &[param],
            &[
                Atom::Ident(syms.intern("INC_"), true),
                Atom::Punct(Punct::HashHash),
                Atom::Ident(param, true),
            ],
            DefOrigin::Live,
        );
        for i in 0..256 {
            builder.define(
                &format!("INC_{i}"),
                false,
                &[],
                &[Atom::Number(syms.intern(&(i + 1).to_string()))],
                DefOrigin::Live,
            );
        }
        builder.state_change("INC_255");
        let graph = builder.finish();
        let inc = graph.id("INC").unwrap();
        let mut set = graph.reach_pieces(inc).clone();
        let mut flags = graph.reach(inc);
        let mut extra = Pieces::default();
        extra.insert("0");
        let mut found = Vec::new();
        graph.close_products(&mut set, &extra, &mut flags, &mut Seen::default(), |m| found.push(m));
        assert_eq!(found.len(), 256);
        assert!(flags.contains(Flags::STATE_CHANGE));
        assert!(set.contains(graph.piece_id("256").unwrap()));
        assert!(found.iter().all(|&m| graph.name(m).starts_with("INC_")));
        assert!(
            graph
                .names_containing(graph.piece_id("55").unwrap())
                .contains(&graph.id("INC_255").unwrap())
        );
    }
}
