//! The mark of an instantiated variable whose verdict was taken at the end
//! of the translation unit ([`StaticInitFact::late`], spec/ast.md §25.1
//! "The limit", WP-5584).
//!
//! Such a variable has earlier points of instantiation too ([temp.point]),
//! and another compiler may decide it at the first. Its *constant* is
//! marked when its initializer can reach something declared or defined
//! after that point ([`kiln_ast::dump::reaches_late`]). For this every
//! reference to an instantiated function or variable is recorded while the
//! unit records the facts: with the place in the source where nothing
//! instantiated made it, else with the instantiation that made it, so that
//! a definition is first needed where the first chain of instantiations
//! leading to it starts.
//!
//! [`StaticInitFact::late`]: kiln_ast::static_init::StaticInitFact::late

use kiln_ast::decl::{DeclFlags, Defaulted};
use kiln_ast::dump::{Late, Reached, reaches_late};
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use crate::Sema;
use crate::implicit_fallthrough::before_in_tu;

/// How many nodes the walk of one initializer visits before it gives up
/// (marked).
const REACH_BUDGET: u32 = 200_000;

/// Where a definition is needed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Need {
    /// The place in the source.
    loc: Loc,
    /// The number of declarations then.
    clock: u32,
    /// The outermost class being defined there: the bodies of its member
    /// functions are not parsed yet.
    open: Option<DeclId>,
}

/// What [`Sema::note_need`] records while the unit records the
/// static-initialization facts (all by first declaration).
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Needs {
    /// The first reference that no instantiation made.
    roots: FxHashMap<DeclId, Need>,
    /// The references made in an instantiated definition, by it.
    uses: FxHashSet<(DeclId, DeclId)>,
    /// The definitions used so.
    used: FxHashSet<DeclId>,
    /// The definition the drain at the end of the unit instantiates.
    current: Option<DeclId>,
    /// The variables whose initialization was decided in the drain.
    late: FxHashSet<DeclId>,
    /// For an entity whose substitution or unevaluated operand looked a
    /// name up by argument-dependent lookup in the drain, the latest
    /// declaration found.
    adl: FxHashMap<DeclId, u32>,
    /// The first need of everything needed, once settled.
    first: Option<FxHashMap<DeclId, Need>>,
}

impl Sema<'_, '_> {
    /// Whether the needs of instantiated definitions are recorded.
    #[inline]
    fn notes_needs(&self) -> bool {
        self.ast.static_init_facts && !self.ast.lang_c && !self.tu_prefix
    }

    /// Whether `d` is an implicit or explicit instantiation, not written in
    /// the source, or a special member the compiler defines.
    fn is_generated(&self, d: DeclId) -> bool {
        let first = self.ast.first(d);
        let kind = match self.ast.spec_info(first) {
            Some((_, i)) => Some(i.kind),
            None => self.ast.member_spec_info(first).map(|(_, i)| i.kind),
        };
        kind.is_some_and(|k| k != SpecKind::ExplicitSpecialization)
            || self.ast.decls.get(first).has(DeclFlags::IMPLICIT)
            || self
                .ast
                .decls
                .function(first)
                .is_some_and(|f| f.spec.defaulted() != Defaulted::No)
    }

    /// The outermost function around `d`.
    fn outermost_function(&self, d: DeclId) -> Option<DeclId> {
        let mut out = None;
        let mut c = Some(d);
        while let Some(x) = c {
            let n = self.ast.decls.get(x);
            if n.kind().is_function() {
                out = Some(self.ast.first(x));
            }
            c = n.ctx();
        }
        out
    }

    /// Whether `d` is declared inside class `c`.
    fn is_inside(&self, d: DeclId, c: DeclId) -> bool {
        let c = self.ast.first(c);
        let mut x = self.ast.decls.get(d).ctx();
        while let Some(y) = x {
            if self.ast.first(y) == c {
                return true;
            }
            x = self.ast.decls.get(y).ctx();
        }
        false
    }

    /// The instantiated definition being made, by first declaration.
    fn need_maker(&self) -> Option<DeclId> {
        self.func
            .as_ref()
            .and_then(|s| self.outermost_function(s.decl))
            .filter(|&f| self.is_generated(f))
            .or(self.vis_namespaces.needs.current)
    }

    /// `d` (a function, a variable, or the class of a used vtable) is
    /// referenced at `loc`.
    pub(crate) fn note_need(&mut self, d: DeclId, loc: Loc) {
        if self.notes_needs() {
            self.note_need_slow(d, loc);
        }
    }

    #[cold]
    fn note_need_slow(&mut self, d: DeclId, loc: Loc) {
        let d = self.ast.first(d);
        if self.ast.decls.record(d).is_none() && !self.is_generated(d) {
            return;
        }
        if let Some(m) = self.need_maker() {
            let needs = &mut self.vis_namespaces.needs;
            if m != d && needs.uses.insert((m, d)) {
                needs.used.insert(d);
            }
            return;
        }
        if self.vis_namespaces.needs.roots.contains_key(&d) {
            return;
        }
        let open = self
            .suspended_defining
            .iter()
            .chain(&self.defining)
            .copied()
            .find(|&c| !self.is_generated(c));
        let need = Need {
            loc: self.inst.stack.own_frames().first().map_or(loc, |f| f.poi),
            clock: u32::try_from(self.ast.decls.len()).unwrap_or(0),
            open,
        };
        self.vis_namespaces.needs.roots.insert(d, need);
    }

    /// The drain at the end of the unit starts on `d`'s definition (a used
    /// vtable's class); returns what [`Self::leave_need`] restores.
    pub(crate) fn enter_need(&mut self, d: DeclId, poi: Loc) -> Option<DeclId> {
        if !self.notes_needs() {
            return None;
        }
        let d = self.ast.first(d);
        let needs = &mut self.vis_namespaces.needs;
        // One queued by a precompiled header, which records nothing.
        if !needs.roots.contains_key(&d) && !needs.used.contains(&d) {
            needs.roots.insert(d, Need { loc: poi, clock: 0, open: None });
        }
        needs.current.replace(d)
    }

    /// The end of what [`Self::enter_need`] started.
    pub(crate) fn leave_need(&mut self, outer: Option<DeclId>) {
        self.vis_namespaces.needs.current = outer;
    }

    /// The initialization of `v` is decided now.
    pub(crate) fn note_settled(&mut self, v: DeclId) {
        if self.inst.at_end_of_tu && self.notes_needs() {
            self.vis_namespaces.needs.late.insert(self.ast.first(v));
        }
    }

    /// Argument-dependent lookup in the drain added `found`, in an operand that
    /// is not evaluated or in a substitution: whether the enclosing
    /// instantiations succeed, and which overload they choose, can depend
    /// on them, although nothing they evaluate names them.
    pub(crate) fn note_adl_candidates(&mut self, found: &[(DeclId, DeclId)]) {
        if !self.inst.at_end_of_tu
            || !self.notes_needs()
            || (self.unevaluated == 0 && !self.inst.stack.is_sfinae())
        {
            return;
        }
        let Some(at) = found.iter().map(|&(d, _)| self.ast.first(d).index() as u32).max() else {
            return;
        };
        let makers: Vec<DeclId> = self
            .inst
            .stack
            .own_frames()
            .iter()
            .map(|f| self.ast.first(f.entity))
            .chain(self.need_maker())
            .collect();
        for m in makers {
            let last = self.vis_namespaces.needs.adl.entry(m).or_insert(0);
            *last = at.max(*last);
        }
    }

    /// Whether variable `v`, whose word is *constant* with initializer `e`,
    /// gets the mark.
    pub(crate) fn decided_late(&mut self, v: DeclId, e: ExprId) -> bool {
        let first = self.ast.first(v);
        if !self.vis_namespaces.needs.late.contains(&first) {
            return false;
        }
        let maker = self.outermost_function(first).unwrap_or(first);
        let inside = |c| self.is_inside(first, c);
        let needs = &mut self.vis_namespaces.needs;
        let all = needs.first.get_or_insert_with(|| first_needs(&needs.roots, &needs.uses));
        let Some(&need) = all.get(&maker) else { return true };
        let sm = self.diags.sm();
        let own = (self.ast.decls.get(v).loc(), self.ast.end_loc(e));
        if !own.0.is_valid() || !own.1.is_valid() || !need.loc.is_valid() {
            return true;
        }
        // Not before the variable's own definition is seen.
        let after = before_in_tu(sm, need.loc, own.1);
        let from = if after { own.1 } else { need.loc };
        // Then the class is still open only around the definition.
        let open = need
            .open
            .filter(|&c| !after || inside(c))
            .map(|c| self.ast.decls.get(c).loc());
        let mut late = LateAt {
            ast: &self.ast,
            sm,
            from: open.unwrap_or(from),
            own,
            clock: need.clock,
            adl: &needs.adl,
            last: (Loc::INVALID, false),
        };
        reaches_late(&self.ast, e, REACH_BUDGET, &mut late)
    }
}

/// The first need of every definition: of all chains of `uses` that lead to
/// it, the one that starts at the earliest of `roots`.
fn first_needs(
    roots: &FxHashMap<DeclId, Need>,
    uses: &FxHashSet<(DeclId, DeclId)>,
) -> FxHashMap<DeclId, Need> {
    let mut order: Vec<(DeclId, Need)> = roots.iter().map(|(&d, &n)| (d, n)).collect();
    order.sort_by_key(|&(d, n)| (n.clock, d));
    let mut by_maker: Vec<(DeclId, DeclId)> = uses.iter().copied().collect();
    by_maker.sort_unstable();
    let mut first = FxHashMap::default();
    let mut todo = Vec::new();
    for (root, need) in order {
        todo.push(root);
        while let Some(d) = todo.pop() {
            if first.contains_key(&d) {
                continue;
            }
            first.insert(d, need);
            let at = by_maker.partition_point(|&(m, _)| m < d);
            todo.extend(by_maker[at..].iter().take_while(|&&(m, _)| m == d).map(|&(_, u)| u));
        }
    }
    first
}

/// What comes after a variable's first point of instantiation.
struct LateAt<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    /// Everything in the source from here on.
    from: Loc,
    /// The variable's own definition, up to the end of its initializer.
    own: (Loc, Loc),
    /// The declarations from this index on, for one that is imported or
    /// not in the same tree of included files as `from`.
    clock: u32,
    adl: &'a FxHashMap<DeclId, u32>,
    /// The last answer.
    last: (Loc, bool),
}

impl Late for LateAt<'_> {
    fn loc(&mut self, l: Loc) -> bool {
        // Declared by the compiler.
        if !l.is_valid() {
            return false;
        }
        if self.last.0 != l {
            let sm = self.sm;
            let late = !before_in_tu(sm, l, self.from)
                && (before_in_tu(sm, l, self.own.0)
                    || !(before_in_tu(sm, l, self.own.1) || l == self.own.1));
            self.last = (l, late);
        }
        self.last.1
    }

    fn decl(&mut self, d: DeclId) -> Reached {
        let ast = self.ast;
        if ast.modules.owner(d).unit != 0 {
            // An imported entity reaches only what is imported with it.
            return if d.index() as u32 >= self.clock { Reached::Late } else { Reached::Known };
        }
        let first = ast.first(d);
        if self.adl.get(&first).is_some_and(|&at| at >= self.clock) {
            return Reached::Late;
        }
        // A function declared elsewhere and defined by a friend declaration
        // of an instantiated class, which this did not need.
        if first != d
            && let Some(l) = ast.decls.lexical_ctx(d)
            && Some(l) != ast.decls.get(d).ctx()
            && ast.decls.record(l).is_some()
            && (ast.spec_info(ast.first(l)).is_some()
                || ast.member_spec_info(ast.first(l)).is_some())
        {
            return Reached::Late;
        }
        let l = ast.decls.get(d).loc();
        // The location does not tell for another tree of included files (a
        // precompiled header's, `-include`'s): there each precedes.
        let pattern = ast.instantiated_from(d).unwrap_or(d);
        if self.loc(l)
            || pattern.index() as u32 >= self.clock
                && l.is_valid()
                && before_in_tu(self.sm, l, self.from)
                && before_in_tu(self.sm, self.from, l)
        {
            Reached::Late
        } else {
            Reached::Walk
        }
    }
}
