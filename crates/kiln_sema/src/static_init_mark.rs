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

use std::collections::BinaryHeap;

use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, PayloadClass, TlsKind};
use kiln_ast::dump::{Late, reaches_late};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::ArgListId;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use crate::Sema;
use crate::implicit_fallthrough::before_in_tu;
use crate::templ::stack::FrameKind;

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
    /// The innermost class or enumeration being defined there. It and those
    /// around it are incomplete, and the bodies of their member functions
    /// are not parsed yet.
    open: Option<DeclId>,
}

/// A constant that was computed during an instantiation.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Computed {
    expr: ExprId,
    /// The number of declarations then; none at the end of the unit, when all
    /// of it is seen.
    at: Option<u32>,
}

/// What one instantiation of an entity computed, made for the first
/// constant.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Made {
    /// Of the definition of a function.
    body: bool,
    computed: Vec<Computed>,
    /// The instantiations it asked for that computed something, by index in
    /// [`Needs::made`]. Their constants are its own too.
    inner: Vec<u32>,
}

/// What an answer that is kept depends on: that of a satisfaction check, the
/// signature of a function template's specialization, or the choice of a
/// partial specialization.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Kept {
    /// The latest declaration found by argument-dependent lookup (0 for
    /// none).
    found: u32,
    /// What was computed for it, in [`Needs::made`] (index + 1; 0 for
    /// nothing).
    made: u32,
}

/// The making of such an answer.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Making {
    /// The number of frames around it.
    depth: usize,
    on: Kept,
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
    /// The needs of a precompiled header, which records none, are taken
    /// over ([`Sema::take_prefix_needs`]).
    prefix: bool,
    /// The definition the drain at the end of the unit instantiates.
    current: Option<DeclId>,
    /// The variables of static or thread storage duration whose
    /// initialization was decided in the drain. Kept by every C++ parse,
    /// also one that records nothing else here.
    late: FxHashSet<DeclId>,
    /// The parse recorded no needs ([`Self::without_record`]).
    unrecorded: bool,
    /// For an entity whose substitution or unevaluated operand looked a
    /// name up by argument-dependent lookup, the latest declaration found.
    adl: FxHashMap<DeclId, u32>,
    /// The constants computed by each instantiation, of which what is
    /// instantiated keeps the value only.
    made: Vec<Made>,
    /// The instantiations of an entity, by index in `made`.
    made_for: FxHashMap<DeclId, Vec<u32>>,
    /// The answers that are being made, outermost first.
    making: Vec<Making>,
    /// What the answer of every satisfaction check made depends on.
    satisfied: FxHashMap<(DeclId, ArgListId), Kept>,
    /// The same for the signature and the *explicit-specifier* of each
    /// specialization of a function template.
    formed: FxHashMap<DeclId, Vec<Kept>>,
    /// The number of declarations a precompiled header left (0 without one).
    prefix_len: u32,
    /// The declarations written in a namespace, once settled.
    written: Option<Vec<(u32, Loc)>>,
    /// The first need of everything needed, once settled.
    first: Option<FxHashMap<DeclId, Need>>,
}

impl Needs {
    /// Whether no definition is being instantiated.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.current.is_none()
    }

    /// The facts are asked for after a parse that did not record them
    /// (`FinishedSema::record_static_init_facts`): where a definition is
    /// first needed is not known, so every constant decided in the drain
    /// gets the mark (spec/ast.md §25.8).
    pub(crate) fn without_record(&mut self) {
        self.unrecorded = true;
    }
}

impl Sema<'_, '_> {
    /// Whether the needs of instantiated definitions are recorded.
    #[inline]
    fn notes_needs(&self) -> bool {
        self.ast.static_init_facts && !self.ast.lang_c
    }

    /// Whether `d` is an implicit or explicit instantiation, not written in
    /// the source, or a special member the compiler defines.
    fn is_generated(&self, d: DeclId) -> bool {
        let first = self.ast.first(d);
        spec_kind(&self.ast, first).is_some_and(|k| k != SpecKind::ExplicitSpecialization)
            || self.ast.decls.get(first).has(DeclFlags::IMPLICIT)
            || self.ast.decls.function(first).is_some_and(|f| f.spec.defaulted() != Defaulted::No)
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

    /// The default argument of parameter `p`, or the default member
    /// initializer of field `p`, is used at `loc`: what it names is needed
    /// there too. The argument is built once, so only its first use refers
    /// to that otherwise.
    pub(crate) fn note_default_needs(&mut self, p: DeclId, loc: Loc) {
        if self.notes_needs() && !self.in_template() {
            self.note_default_needs_slow(p, loc);
        }
    }

    #[cold]
    fn note_default_needs_slow(&mut self, p: DeclId, loc: Loc) {
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut defaults = vec![p];
        let mut stack = Vec::new();
        while let Some(p) = defaults.pop() {
            if !seen.insert(p) {
                continue;
            }
            let named = self.deferred_default_arg_uses(p).unwrap_or_default();
            let mut named: Vec<DeclId> = named.iter().map(|&(d, _)| d).collect();
            stack.extend(self.default_arg_or_init(p));
            while let Some(x) = stack.pop() {
                match self.ast.exprs.get(x).kind() {
                    ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                        named.push(self.ast.exprs.decl(x));
                    }
                    ExprKind::CXXDefaultArgExpr => {
                        defaults.push(self.ast.exprs.default_arg_param(x));
                    }
                    ExprKind::CXXDefaultInitExpr => {
                        defaults.push(self.ast.exprs.default_init_field(x));
                    }
                    _ => {}
                }
                self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            }
            for d in named {
                let kind = self.ast.decls.get(d).kind();
                if kind == DeclKind::Var || kind.is_function() {
                    self.note_need_slow(d, loc);
                }
            }
        }
    }

    /// This unit goes on from the snapshot of a precompiled header, which
    /// does not hold the header's needs.
    pub(crate) fn note_restored_prefix(&mut self) {
        self.vis_namespaces.needs.prefix_len = self.decl_clock();
    }

    /// What a precompiled header left to instantiate at the end of the unit
    /// is needed there, before everything the unit itself declares.
    fn take_prefix_needs(&mut self) {
        if std::mem::replace(&mut self.vis_namespaces.needs.prefix, true)
            || self.vis_namespaces.needs.prefix_len == 0
        {
            return;
        }
        let pending = self.inst.pending.iter().map(|p| (p.decl, p.poi));
        let vtables = self.vtable_uses.iter().map(|u| (u.class, u.loc));
        for (d, loc) in pending.chain(vtables) {
            let need = Need { loc, clock: 0, open: None };
            self.vis_namespaces.needs.roots.insert(self.ast.first(d), need);
        }
    }

    #[cold]
    fn note_need_slow(&mut self, d: DeclId, loc: Loc) {
        self.take_prefix_needs();
        let d = self.ast.first(d);
        if self.ast.decls.record(d).is_none() && !self.is_generated(d) {
            return;
        }
        if let Some(m) = self.need_maker() {
            let needs = &mut self.vis_namespaces.needs;
            let current = needs.current;
            if m != d && needs.uses.insert((m, d)) {
                needs.used.insert(d);
            }
            // A function defined where only its type was asked for (a
            // deduced return type): nothing referenced it before.
            if needs.used.contains(&m) || needs.roots.contains_key(&m) || current == Some(m) {
                return;
            }
            match current {
                Some(c) => {
                    needs.uses.insert((c, m));
                    needs.used.insert(m);
                }
                None => self.note_root(m, loc),
            }
            return;
        }
        self.note_root(d, loc);
    }

    /// The number of declarations now.
    fn decl_clock(&self) -> u32 {
        u32::try_from(self.ast.decls.len()).unwrap_or(0)
    }

    /// `d` is needed at `loc`, by nothing instantiated.
    fn note_root(&mut self, d: DeclId, loc: Loc) {
        if self.vis_namespaces.needs.roots.contains_key(&d) {
            return;
        }
        let mut open = self
            .suspended_defining
            .iter()
            .chain(&self.defining)
            .copied()
            .rfind(|&c| !self.is_generated(c));
        if let Some(e) = self.enums.last().map(|e| e.decl)
            && !self.is_generated(e)
            && open.is_none_or(|c| self.is_inside(e, c))
        {
            open = Some(e);
        }
        let need = Need {
            loc: self.inst.stack.own_frames().first().map_or(loc, |f| f.poi),
            clock: self.decl_clock(),
            open,
        };
        self.vis_namespaces.needs.roots.insert(d, need);
    }

    /// The drain at the end of the unit starts on `d`'s definition (a used
    /// vtable's class); returns what [`Self::leave_need`] restores.
    pub(crate) fn enter_need(&mut self, d: DeclId) -> Option<DeclId> {
        if !self.notes_needs() {
            return None;
        }
        self.take_prefix_needs();
        let d = self.ast.first(d);
        self.vis_namespaces.needs.current.replace(d)
    }

    /// The end of what [`Self::enter_need`] started.
    pub(crate) fn leave_need(&mut self, outer: Option<DeclId>) {
        self.vis_namespaces.needs.current = outer;
    }

    /// The initialization of `v` is decided now.
    pub(crate) fn note_settled(&mut self, v: DeclId) {
        if !self.inst.at_end_of_tu {
            return;
        }
        let first = self.ast.first(v);
        let thread = self.ast.decls.var(v).is_some_and(|d| d.spec.tls() != TlsKind::None);
        if thread || self.has_static_storage(v) {
            self.vis_namespaces.needs.late.insert(first);
        }
        if self.notes_needs() {
            let needs = &self.vis_namespaces.needs;
            // One that only a constraint names: it is needed here.
            if !needs.roots.contains_key(&first) && !needs.used.contains(&first) {
                self.note_need_slow(v, self.ast.decls.get(v).loc());
            }
        }
    }

    /// Argument-dependent lookup added `found`, in an operand that is not
    /// evaluated or in a substitution: whether the enclosing
    /// instantiations succeed, and which overload they choose, can depend
    /// on them, although nothing they evaluate names them.
    pub(crate) fn note_adl_candidates(&mut self, found: &[(DeclId, DeclId)]) {
        if !self.notes_needs() || !self.in_unevaluated() && !self.inst.stack.is_sfinae() {
            return;
        }
        if let Some(at) = found.iter().map(|&(d, _)| self.ast.first(d).index()).max() {
            self.note_found(at);
        }
    }

    /// What is instantiated now depends on the declaration numbered `at`.
    fn note_found(&mut self, at: u32) {
        let frames = self.inst.stack.own_frames().iter().map(|f| self.ast.first(f.entity));
        let makers: Vec<DeclId> = frames.collect();
        let needs = &mut self.vis_namespaces.needs;
        if let Some(making) = needs.making.last_mut() {
            making.on.found = at.max(making.on.found);
        }
        for m in makers {
            let last = needs.adl.entry(m).or_insert(0);
            *last = at.max(*last);
        }
    }

    /// Constant `e` is computed: by what is instantiated now, if anything.
    /// `asked`: for an answer the walk has without it. A requires-expression
    /// as a constraint has what `note_found` and the constants in it tell,
    /// and one that is only folded stays where it is written.
    #[inline]
    pub(crate) fn note_computed(&mut self, e: ExprId, asked: bool) {
        if self.notes_needs()
            && !(self.inst.stack.own_frames().is_empty()
                && self.vis_namespaces.needs.making.is_empty())
        {
            self.note_computed_slow(e, asked);
        }
    }

    #[cold]
    fn note_computed_slow(&mut self, mut e: ExprId, asked: bool) {
        let exprs = &self.ast.exprs;
        loop {
            match exprs.get(e).kind() {
                ExprKind::ConstantExpr | ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => {
                    e = exprs.operand(e);
                }
                // Its value is in the expression itself.
                ExprKind::IntegerLiteral
                | ExprKind::CharacterLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CXXNullPtrLiteralExpr
                | ExprKind::SizeOfPackExpr => return,
                ExprKind::RequiresExpr if asked => return,
                _ => break,
            }
        }
        let at = (!self.inst.at_end_of_tu).then(|| self.decl_clock());
        let c = Computed { expr: e, at };
        self.note_made(|made| {
            if made.computed.last() != Some(&c) {
                made.computed.push(c);
            }
        });
    }

    /// Adds a part, by `add`, to what the innermost instantiation or
    /// [`Making`] computes. It is linked to the ones around it once: a
    /// chain of instantiations takes one step for each part.
    fn note_made(&mut self, add: impl FnOnce(&mut Made)) {
        let frames = self.inst.stack.own_frames();
        let base = self.inst.stack.frames.len() - frames.len();
        let needs = &mut self.vis_namespaces.needs;
        let new = |made: &mut Vec<Made>, body: bool| {
            let i = u32::try_from(made.len()).unwrap_or(u32::MAX - 1);
            made.push(Made { body, computed: Vec::new(), inner: Vec::new() });
            i
        };
        let (mut frame, mut kept) = (frames.len(), needs.making.len());
        let mut add = Some(add);
        let mut inner = None;
        loop {
            // The next one outwards: an answer, or the frame it is made in.
            let making = kept.checked_sub(1).and_then(|i| needs.making.get_mut(i));
            let making = making.filter(|m| m.depth >= base + frame);
            let (i, known) = if let Some(m) = making {
                kept -= 1;
                let known = m.on.made.checked_sub(1);
                let i = known.unwrap_or_else(|| new(&mut needs.made, false));
                m.on.made = i + 1;
                (i, known.is_some())
            } else if let Some(f) = frame.checked_sub(1).and_then(|i| frames.get(i)) {
                frame -= 1;
                let known = f.attr.made.get().checked_sub(1);
                let i = known.unwrap_or_else(|| {
                    let body =
                        matches!(f.kind, FrameKind::MemberFunction | FrameKind::FunctionSpec);
                    let i = new(&mut needs.made, body);
                    needs.made_for.entry(self.ast.first(f.entity)).or_default().push(i);
                    f.attr.made.set(i + 1);
                    i
                });
                (i, known.is_some())
            } else {
                return;
            };
            kiln_ast::expr::note_walk_step();
            let Some(made) = needs.made.get_mut(i as usize) else { return };
            if let Some(add) = add.take() {
                add(made);
            } else if let Some(inner) = inner {
                made.inner.push(inner);
            }
            if known {
                return;
            }
            inner = Some(i);
        }
    }

    /// The making of an answer that is kept starts.
    fn start_making(&mut self) {
        if self.notes_needs() {
            let depth = self.inst.stack.frames.len();
            self.vis_namespaces.needs.making.push(Making { depth, on: Kept::default() });
        }
    }

    /// It ends: what the answer depends on.
    fn end_making(&mut self) -> Option<Kept> {
        if !self.notes_needs() {
            return None;
        }
        self.take_prefix_needs();
        let needs = &mut self.vis_namespaces.needs;
        let on = needs.making.pop()?.on;
        if let Some(outer) = needs.making.last_mut() {
            outer.on.found = on.found.max(outer.on.found);
        }
        Some(on)
    }

    /// A kept answer is used: what it depends on, what is made or
    /// instantiated now depends on too.
    fn note_kept(&mut self, on: Kept) {
        if on.found > 0 {
            self.note_found(on.found);
        }
        if let Some(i) = on.made.checked_sub(1) {
            self.note_made(|made| {
                if made.inner.last() != Some(&i) {
                    made.inner.push(i);
                }
            });
        }
    }

    /// A satisfaction check starts, until [`Self::leave_satisfaction`].
    pub(crate) fn enter_satisfaction(&mut self) {
        self.start_making();
    }

    /// The satisfaction check `key` ends.
    pub(crate) fn leave_satisfaction(&mut self, key: (DeclId, ArgListId)) {
        if let Some(on) = self.end_making() {
            self.vis_namespaces.needs.satisfied.insert(key, on);
        }
    }

    /// The kept answer of the satisfaction check `key` is used. One without
    /// a record comes from the precompiled header.
    pub(crate) fn note_satisfaction_reused(&mut self, key: (DeclId, ArgListId)) {
        if self.notes_needs() {
            self.take_prefix_needs();
            let needs = &self.vis_namespaces.needs;
            let on = needs.satisfied.get(&key).copied();
            let found = needs.prefix_len.saturating_sub(1);
            self.note_kept(on.unwrap_or(Kept { found, made: 0 }));
        }
    }

    /// The signature or the *explicit-specifier* of a function template's
    /// specialization is substituted, until [`Self::leave_formation`].
    pub(crate) fn enter_formation(&mut self) {
        self.start_making();
    }

    /// The same for specialization `spec` ends.
    pub(crate) fn leave_formation(&mut self, spec: DeclId) {
        if let Some(on) = self.end_making()
            && on != Kept::default()
        {
            self.vis_namespaces.needs.formed.entry(spec).or_default().push(on);
        }
    }

    /// The choice between the partial specializations of a template starts,
    /// until [`Self::leave_choice`].
    pub(crate) fn enter_choice(&mut self) {
        self.start_making();
    }

    /// The choice for specialization `spec` ends: it is part of its
    /// instantiation.
    pub(crate) fn leave_choice(&mut self, spec: DeclId) {
        if let Some(on) = self.end_making()
            && let Some(i) = on.made.checked_sub(1)
        {
            let first = self.ast.first(spec);
            self.vis_namespaces.needs.made_for.entry(first).or_default().push(i);
        }
    }

    /// Deduction found specialization `spec` formed before. One of the
    /// precompiled header, which has no record, counts as the last of it.
    pub(crate) fn note_formed_reused(&mut self, spec: DeclId) {
        if !self.notes_needs() {
            return;
        }
        let needs = &self.vis_namespaces.needs;
        if spec.index() < needs.prefix_len {
            self.note_kept(Kept { found: needs.prefix_len.saturating_sub(1), made: 0 });
        } else if let Some(formed) = needs.formed.get(&spec) {
            for on in formed.clone() {
                self.note_kept(on);
            }
        }
    }

    /// The declarations written in a namespace, with their places.
    fn written_in_namespaces(&self) -> Vec<(u32, Loc)> {
        let decls = &self.ast.decls;
        let written = |d: DeclId| {
            let n = decls.get(d);
            let outer = decls.lexical_ctx(d).or(n.ctx())?;
            let namespace = matches!(
                decls.get(outer).kind(),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            );
            (namespace && n.loc().is_valid() && !self.is_generated(d)).then(|| (d.index(), n.loc()))
        };
        decls.ids().filter_map(written).collect()
    }

    /// Whether variable `v`, whose word is *constant* with initializer `e`,
    /// gets the mark.
    pub(crate) fn decided_late(&mut self, v: DeclId, e: ExprId) -> bool {
        let first = self.ast.first(v);
        if !self.vis_namespaces.needs.late.contains(&first) {
            return false;
        }
        if self.vis_namespaces.needs.unrecorded {
            return true;
        }
        let maker = self.outermost_function(first).unwrap_or(first);
        let needs = &mut self.vis_namespaces.needs;
        let all = needs.first.get_or_insert_with(|| first_needs(&needs.roots, &needs.uses));
        // One without a need, or without a place in the source, is not known
        // to come before anything: marked.
        let Some(&need) = all.get(&maker).filter(|n| n.loc.is_valid()) else { return true };
        if self.vis_namespaces.needs.written.is_none() {
            self.vis_namespaces.needs.written = Some(self.written_in_namespaces());
        }
        let needs = &self.vis_namespaces.needs;
        if [first, maker].iter().any(|d| needs.adl.get(d).is_some_and(|&at| at >= need.clock)) {
            return true;
        }
        let sm = self.diags.sm();
        let own = (self.ast.decls.get(v).loc(), self.ast.end_loc(e));
        // Not before the variable's own definition is seen.
        // What a precompiled header needed first, and where, is not known:
        // the place of what it left to instantiate can be a later one. The
        // variable's own definition comes before all of them.
        let prefix_len = needs.prefix_len;
        let lost = need.clock == 0 || first.index().min(maker.index()) < prefix_len;
        // Neither is before the other in different trees of included files
        // (`-include`): the need decides.
        let after = lost || before_in_tu(sm, need.loc, own.1) && !before_in_tu(sm, own.1, need.loc);
        let from = if after { own.1 } else { need.loc };
        // Then a class is still open only around the definition.
        let mut open = Vec::new();
        let mut at = if lost { Some(first) } else { need.open };
        while let Some(c) = at {
            let n = self.ast.decls.get(c);
            let class = matches!(n.kind().payload(), PayloadClass::Record | PayloadClass::Enum);
            if class && (!after || self.is_inside(first, c)) {
                open.push(self.ast.first(c));
            }
            at = n.ctx();
        }
        let mut late = LateAt {
            ast: &self.ast,
            sm,
            from,
            text: open.last().map_or(from, |&c| self.ast.decls.get(c).loc()),
            open,
            own,
            clock: if lost { 0 } else { need.clock },
            prefix_len: if lost { prefix_len } else { 0 },
            adl: &needs.adl,
            made: &needs.made,
            made_for: &needs.made_for,
            written: needs.written.as_deref().unwrap_or_default(),
            until: None,
            reached: FxHashSet::default(),
            followed: FxHashSet::default(),
            pending: BinaryHeap::new(),
            last: (Loc::INVALID, false),
        };
        reaches_late(&self.ast, first, e, REACH_BUDGET, &mut late)
    }
}

/// How `first`, a first declaration, was instantiated or specialized.
pub(crate) fn spec_kind(ast: &Ast, first: DeclId) -> Option<SpecKind> {
    match ast.spec_info(first) {
        Some((_, i)) => Some(i.kind),
        None => ast.member_spec_info(first).map(|(_, i)| i.kind),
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
    /// The declarations in the source from here on.
    from: Loc,
    /// The expressions and function bodies in the source from here on: the
    /// beginning of the outermost of `open`, which are parsed at its end.
    text: Loc,
    /// The classes and enumerations then being defined.
    open: Vec<DeclId>,
    /// The variable's own definition, up to the end of its initializer.
    own: (Loc, Loc),
    /// The declarations from this index on, for one that is imported or
    /// not in the same tree of included files as `from`.
    clock: u32,
    /// What is instantiated below this index is a precompiled header's: what
    /// argument-dependent lookup found for it is not known.
    prefix_len: u32,
    adl: &'a FxHashMap<DeclId, u32>,
    made: &'a [Made],
    made_for: &'a FxHashMap<DeclId, Vec<u32>>,
    written: &'a [(u32, Loc)],
    /// While a constant computed before the end of the unit is followed: the
    /// number of declarations when it was, and the next one written in a
    /// namespace. What comes after these did not matter for it.
    until: Option<(u32, Loc)>,
    /// The instantiations reached so far, by index in `made`.
    reached: FxHashSet<u32>,
    /// The constants reached so far.
    followed: FxHashSet<Computed>,
    /// Those to follow, by the number of declarations then (`u32::MAX` at
    /// the end of the unit), the latest first: what is not late for it is
    /// not late for one computed before. One that is reached only through
    /// a constant computed before it did not matter there.
    pending: BinaryHeap<(u32, ExprId)>,
    /// The last answer.
    last: (Loc, bool),
}

impl LateAt<'_> {
    /// Whether `l` is in the variable's own definition.
    fn in_own(&self, l: Loc) -> bool {
        !before_in_tu(self.sm, l, self.own.0)
            && (before_in_tu(self.sm, l, self.own.1) || l == self.own.1)
    }
}

impl LateAt<'_> {
    /// Leaves the constants of the instantiations `todo` for `next`.
    fn follow(&mut self, mut todo: Vec<u32>) -> bool {
        // One of a precompiled header is marked by `decl`.
        while let Some(i) = todo.pop() {
            kiln_ast::expr::note_walk_step();
            if !self.reached.insert(i) {
                continue;
            }
            let Some(made) = self.made.get(i as usize) else { return true };
            todo.extend(&made.inner);
            for c in &made.computed {
                // One computed before the first point saw nothing late.
                // `until` tells that too: this only saves following it
                // (0.77 % of a unit of all standard library headers).
                if c.at.is_none_or(|clock| clock >= self.clock) && self.followed.insert(*c) {
                    self.pending.push((c.at.unwrap_or(u32::MAX), c.expr));
                }
            }
        }
        false
    }
}

impl Late for LateAt<'_> {
    fn loc(&mut self, l: Loc) -> bool {
        if self.last.0 != l {
            let sm = self.sm;
            let late = !before_in_tu(sm, l, self.text)
                && !self.in_own(l)
                && self.until.is_none_or(|(_, u)| {
                    !u.is_valid() || !before_in_tu(sm, u, l) || before_in_tu(sm, l, u)
                });
            self.last = (l, late);
        }
        self.last.1
    }

    fn computed(&mut self, d: DeclId) -> bool {
        self.follow(self.made_for.get(&d).cloned().unwrap_or_default())
    }

    fn computed_outside_body(&mut self, d: DeclId) -> bool {
        let mut todo = self.made_for.get(&d).cloned().unwrap_or_default();
        todo.retain(|&i| self.made.get(i as usize).is_none_or(|m| !m.body));
        self.follow(todo)
    }

    fn next(&mut self) -> Option<ExprId> {
        let (at, e) = self.pending.pop()?;
        if at != self.until.map_or(u32::MAX, |(clock, _)| clock) {
            self.until = (at != u32::MAX).then(|| {
                let i = self.written.partition_point(|&(d, _)| d < at);
                (at, self.written.get(i).map_or(Loc::INVALID, |&(_, l)| l))
            });
            self.last.0 = Loc::INVALID;
        }
        Some(e)
    }

    fn decl(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        if self.adl.get(&first).is_some_and(|&at| at >= self.clock) {
            return true;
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
            return true;
        }
        // One written in the source was declared then or not, wherever: a
        // member function's body sees the whole class. An implicit member
        // comes with its class.
        let written = match ast.decls.get(d).ctx() {
            Some(c)
                if ast.decls.get(d).has(DeclFlags::IMPLICIT) && ast.decls.record(c).is_some() =>
            {
                c
            }
            _ => d,
        };
        if self.open.contains(&ast.first(written)) {
            return true;
        }
        let generated = |d| ast.spec_info(d).is_some() || ast.member_spec_info(d).is_some();
        if first.index() < self.prefix_len && generated(first) {
            return true;
        }
        if written.index() < self.clock && !generated(ast.first(written)) {
            return false;
        }
        let l = ast.decls.get(d).loc();
        // The location does not tell for another tree of included files (a
        // precompiled header's, `-include`'s): there each precedes.
        // One without a pattern of its own (a closure type) is written in
        // the pattern of what it is declared in, an explicit specialization
        // where it stands.
        let mut pattern = None;
        let mut at = Some(d);
        while let Some(x) = at
            && pattern.is_none()
            && spec_kind(ast, ast.first(x)) != Some(SpecKind::ExplicitSpecialization)
        {
            pattern = ast.instantiated_from(x);
            at = ast.decls.get(x).ctx();
        }
        let pattern = pattern.unwrap_or(d);
        if self.until.is_some_and(|(clock, _)| pattern.index() >= clock) {
            return false;
        }
        !before_in_tu(self.sm, l, self.from)
            // Neither before the other.
            || pattern.index() >= self.clock && before_in_tu(self.sm, self.from, l)
    }
}
