//! Lazy member instantiation (spec/sema-templates.md §4.4): member
//! function bodies of class template specializations are instantiated
//! when odr-used; the definitions that cannot be instantiated at the
//! point of use are queued here and drained at the end of the
//! translation unit ([temp.point]/7).

use kiln_ast::decl::{DeclKind, PayloadClass};
use kiln_ast::expr::ExprKind;
use kiln_ast::{DeclId, ExprId};
use kiln_source::{Loc, SourceManager};

use crate::Sema;

/// A definition whose instantiation is required (§4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PendingInst {
    /// The member declaration of the specialization.
    pub decl: DeclId,
    /// Its point of instantiation.
    pub poi: Loc,
    /// The chain of frames that requested it (an origin link,
    /// `templ::stack::ORIGIN_UNKNOWN` when not recorded; WP-5447). Not in
    /// a snapshot: an entry restored from one has none.
    #[snap(skip)]
    pub origin: u32,
}

/// The uses in template arguments that the body being instantiated has yet
/// to make ([`Sema::begin_template_arg_uses`]), in written order.
#[derive(Clone, Debug)]
pub struct TemplateArgUses {
    /// The instantiation stack's depth in the body.
    depth: usize,
    uses: std::collections::VecDeque<(DeclId, Loc)>,
}

/// `loc` for a comparison by the place in the text after preprocessing: where
/// the outermost macro invocation stands, then the place in each expansion.
/// One macro can write a discarded branch and the use behind it, so the
/// invocation alone does not tell them apart.
fn place_in_text(sm: &SourceManager, mut loc: Loc) -> Vec<Loc> {
    let mut place = vec![loc];
    while let Some(e) = sm.expansion_info(loc) {
        loc = e.expansion.lo;
        place.push(loc);
    }
    place.reverse();
    place
}

impl Sema<'_, '_> {
    /// Queues `decl`'s definition for instantiation at end of TU.
    pub(crate) fn queue_instantiation(&mut self, decl: DeclId, poi: Loc) {
        // A separate queue request can require a check even if every
        // recorded caller stays unused. Count it before deduplication.
        self.inst.stack.note_held_reference(decl, None);
        self.note_need(decl, poi);
        if self.inst.queued.insert(decl) {
            let first = self.ast.first(decl);
            if let Some((i, _)) = self.ast.member_spec_info(first) {
                self.ast.templates.update_member_spec(i, |m| {
                    if m.point_of_instantiation == Loc::INVALID {
                        m.point_of_instantiation = poi;
                    }
                });
            }
            let origin = self.inst.stack.origin_here();
            self.inst.pending.push_back(PendingInst { decl, poi, origin });
        }
    }

    /// Records function `f`, named as a non-type template argument in
    /// the definition of a templated function (`A<f>` in a function
    /// template's body, or in a lambda's body there), for
    /// [`Sema::begin_template_arg_uses`]: the
    /// argument is converted once, in the definition, and an
    /// instantiation does not convert it again. Only a non-dependent
    /// specialization of a function template is recorded.
    pub(crate) fn note_template_arg_use(&mut self, f: DeclId, loc: Loc) {
        if self.ast.spec_info(f).is_none()
            || self.in_dependent_operand_default()
            || self.record_template_arg_use(f, loc)
            || self.in_dependent_context()
            || self.clang_compat >= 22 && self.in_discarded_statement()
        {
            return;
        }
        // Used here, also in a default argument that no call uses (WP-6464).
        let outer = self.inst.default_arg_uses.take();
        self.note_used_for_instantiation(f, loc);
        self.inst.default_arg_uses = outer;
    }

    /// Records the variables that non-type template argument `e`, formed in
    /// a template definition, names, as [`Sema::note_template_arg_use`]
    /// does functions: the reference to one instantiated nothing
    /// ([`Sema::note_var_referenced`]). A declaration outside a function
    /// body and a class (`template<class T> using X = A<&v<int>>;`) is not
    /// instantiated with a definition, so its use is made here (WP-5674).
    /// So is one in a default argument or default member initializer outside
    /// a template, used or not: the argument is converted and `A<&v<int>>`
    /// instantiated here (clang and GCC). An instantiation of such an
    /// initializer whose uses are kept with it keeps this one too (WP-6439).
    pub(crate) fn note_template_arg_vars(&mut self, e: ExprId) {
        let in_template = self.in_template();
        if self.in_unevaluated()
            || !in_template && !self.in_default_arg_uses()
            || self.in_dependent_operand_default()
        {
            return;
        }
        // A lambda or local class written in a discarded statement: clang uses
        // the argument there before clang 22 (WP-6492).
        let discarded = self.clang_compat >= 22 && self.in_discarded_statement();
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let v = self.ast.exprs.decl(x);
                    if self.kind_of(v) == DeclKind::Var
                        && (self.ast.spec_info(v).is_some()
                            || self.ast.instantiated_from(v).is_some())
                    {
                        let loc = self.eloc(x);
                        if self.in_default_instantiation() && self.defer_default_use(v, loc) {
                            continue;
                        }
                        if (!in_template || !self.record_template_arg_use(v, loc)) && !discarded {
                            self.odr_use_var_named_before(v, loc);
                        }
                    }
                }
                ExprKind::LambdaExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr => continue,
                _ => {}
            }
            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            stack[base..].reverse();
        }
        self.put_walk_stack(stack);
    }

    /// Whether a default argument or default member initializer written in an
    /// unevaluated operand is in a template's definition: a template argument
    /// there uses nothing, now or in an instantiation
    /// (`sizeof([](int i = A<&v<4>>{}.x) {})` in a function template;
    /// WP-6464). So in clang, unless the operand also uses the default (by a
    /// call, or by an object of the class) and the default holds a `consteval`
    /// call or, for clang 22, is a member initializer that materializes a
    /// temporary: then clang's instantiation makes the use, and this does not
    /// (spec/sema-templates.md §4.6).
    fn in_dependent_operand_default(&self) -> bool {
        self.decltype_calls.in_default_arg && self.in_dependent_context()
    }

    /// Whether the use of `f` at `loc` is recorded for the instantiations
    /// of the definition being parsed, or needs no record because `f`
    /// belongs to a template pattern.
    fn record_template_arg_use(&mut self, f: DeclId, loc: Loc) -> bool {
        if self.ast.decls.get(f).ctx().is_some_and(|c| self.is_dependent_decl_context(c)) {
            return true;
        }
        // The default argument of a member template of an ordinary class, or
        // of a generic lambda in an ordinary function: neither the class nor
        // the function is instantiated, so no record of theirs is read. The
        // use is made here (clang and GCC, WP-6464).
        if !self.in_dependent_context() {
            return false;
        }
        let Some(mut cur) = self.func.as_ref().map(|s| s.decl) else {
            // In a class template's definition: its instantiation replays, or
            // that of the data member whose initializer this is.
            let class = self.ctx;
            if self.kind_of(class).payload() != PayloadClass::Record
                || self.kind_of(f) != DeclKind::Var
            {
                return self.behind_generic_lambda_params();
            }
            let member = match self.nsdmi_this.last() {
                Some(&(f, _)) if self.ast.decls.field(f).is_some() => Some(f),
                _ => self.active_depr_init().filter(|&v| self.kind_of(v) == DeclKind::Var),
            };
            let key = self.ast.first(member.unwrap_or(class));
            self.inst.template_arg_uses.entry(key).or_default().push((f, loc));
            return true;
        };
        // The body of a non-generic lambda is instantiated with the
        // enclosing definition's (WP-1591): record the use under that.
        for _ in 0..64 {
            if !self.is_lambda_call_op(cur) || self.ast.described_template(cur).is_some() {
                break;
            }
            let outer = self.ast.decls.get(cur).ctx().and_then(|c| self.ast.decls.get(c).ctx());
            match outer.and_then(|c| self.enclosing_function(c)) {
                Some(o) => cur = o,
                None => break,
            }
        }
        let key = self.ast.first(cur);
        let uses = self.inst.template_arg_uses.entry(key).or_default();
        // Each place counts: one can be in a discarded statement.
        if !uses.contains(&(f, loc)) {
            uses.push((f, loc));
        }
        true
    }

    /// Gives a generic lambda's call operator `new_op`, rebuilt as a
    /// pattern in an instantiation of the enclosing function, the uses
    /// recorded under its pattern `call_op` (`[](auto) { A<&f<int>> a; }`
    /// in a function template, also in a lambda nested in it): the rebuilt
    /// body's arguments are not converted again (WP-1533 (a)).
    pub(crate) fn copy_template_arg_uses(&mut self, call_op: DeclId, new_op: DeclId) {
        let (from, to) = (self.ast.first(call_op), self.ast.first(new_op));
        if from == to {
            return;
        }
        let Some(uses) = self.inst.template_arg_uses.get(&from).cloned() else { return };
        let dst = self.inst.template_arg_uses.entry(to).or_default();
        for u in uses {
            if !dst.contains(&u) {
                dst.push(u);
            }
        }
    }

    /// Starts an instantiation of the definition of `pdef`, which odr-uses
    /// the functions and variables it names as non-type template arguments
    /// ([`Sema::note_template_arg_use`]) and so instantiates them. Each use
    /// is made where it is written among the body's other ones
    /// ([`Sema::make_template_arg_uses_before`]), so that variables are
    /// initialized in the order clang and GCC give them (WP-5674). Returns
    /// what [`Sema::end_template_arg_uses`] restores.
    pub(crate) fn begin_template_arg_uses(&mut self, pdef: DeclId) -> Option<TemplateArgUses> {
        let key = self.ast.first(pdef);
        let uses = self.inst.template_arg_uses.get(&key).map(|uses| TemplateArgUses {
            depth: self.inst.stack.len(),
            uses: uses.iter().copied().collect(),
        });
        std::mem::replace(&mut self.inst.arg_uses_left, uses)
    }

    /// Before a use written at `loc` in the body being instantiated: makes
    /// the uses in template arguments written before it.
    pub(crate) fn make_template_arg_uses_before(&mut self, loc: Loc) {
        let depth = self.inst.stack.len();
        while let Some(left) = self.inst.arg_uses_left.as_mut().filter(|l| l.depth == depth)
            && let Some(&(d, at)) = left.uses.front()
            && crate::implicit_fallthrough::before_in_tu(self.diags.sm(), at, loc)
        {
            left.uses.pop_front();
            self.make_template_arg_use(d, at);
        }
    }

    /// A branch of a constexpr `if`, from `b` to `e`, is discarded: the
    /// template arguments named there are not odr-used ([stmt.if]/2).
    pub(crate) fn drop_template_arg_uses(&mut self, b: Loc, e: Loc) {
        if let Some(left) = &mut self.inst.arg_uses_left {
            let sm = self.diags.sm();
            let branch = place_in_text(sm, b)..=place_in_text(sm, e);
            left.uses.retain(|&(_, l)| !branch.contains(&place_in_text(sm, l)));
        }
    }

    /// Ends the instantiation: makes the uses left, and goes back to the
    /// enclosing one's.
    pub(crate) fn end_template_arg_uses(&mut self, outer: Option<TemplateArgUses>) {
        while let Some((d, at)) =
            self.inst.arg_uses_left.as_mut().and_then(|left| left.uses.pop_front())
        {
            self.make_template_arg_use(d, at);
        }
        self.inst.arg_uses_left = outer;
    }

    fn make_template_arg_use(&mut self, d: DeclId, at: Loc) {
        if self.kind_of(d) == DeclKind::Var {
            // In an instantiated default initializer whose uses are kept.
            if !self.in_default_instantiation() || !self.defer_default_use(d, at) {
                self.use_var_named_before(d, at);
            }
        } else {
            self.mark_function_referenced(d, at);
        }
    }

    /// Makes, for an instantiation of the class whose pattern's definition
    /// is `def`, the uses of variables its declarations name as non-type
    /// template arguments outside function bodies
    /// ([`Sema::note_template_arg_vars`]).
    pub(crate) fn mark_class_template_arg_uses(&mut self, def: DeclId) {
        if self.inst.template_arg_uses.is_empty() {
            return;
        }
        let key = self.ast.first(def);
        let Some(uses) = self.inst.template_arg_uses.get(&key).cloned() else { return };
        for (v, loc) in uses {
            self.odr_use_var_named_before(v, loc);
        }
    }

    /// Queues explicitly instantiated `decl` at `poi` even when an
    /// implicit use queued it already: clang reports an undefined static
    /// data member at each (§4.5).
    pub(crate) fn queue_explicit_instantiation(&mut self, decl: DeclId, poi: Loc) {
        self.note_need(decl, poi);
        if !self.inst.queued.insert(decl)
            && self.inst.pending.iter().any(|p| p.decl == decl && p.poi == poi)
        {
            return;
        }
        let origin = self.inst.stack.origin_here();
        self.inst.pending.push_back(PendingInst { decl, poi, origin });
    }

    /// Correlate first requests with the definitions handed to codegen
    /// at the drain. A fold can satisfy a request before the drain.
    #[cfg(debug_assertions)]
    pub(super) fn trace_held_constexpr(&self, f: DeclId, event: &str) {
        if std::env::var_os("KILN_TRACE_HELD_CONSTEXPR").is_none() {
            return;
        }
        let Some(loc) = self.held_constexpr_request(f) else { return };
        #[expect(clippy::disallowed_methods, reason = "position: debug trace")]
        let at = self.diags.sm().presumed_line_col(loc).map_or_else(
            || format!("{loc:?}"),
            |p| format!("{}:{}:{}", p.file_name, p.line, p.col),
        );
        eprintln!("held constexpr {event} {f:?} {} at {at}", self.qualified_decl_name(f));
    }

    /// Instantiates every queued definition, including the ones queued
    /// while draining ([temp.point]/7: the end of the TU is a point of
    /// instantiation of every specialization).
    pub fn end_of_tu_instantiations(&mut self) {
        self.with_tu_diagnostic_frame(|s| {
            s.inst.at_end_of_tu = true;
            debug_assert!(s.inst.stack.is_empty(), "the drain starts on an empty stack");
            s.inst.stack.drain_phase = true;
            if !s.special.pending_tid_uses.is_empty() {
                #[cfg(debug_assertions)]
                if std::env::var_os("KILN_TRACE_TID_USES").is_some() {
                    eprintln!(
                        "end_of_tu_instantiations: committing {} leftover pending_tid_uses",
                        s.special.pending_tid_uses.len()
                    );
                }
                s.commit_pending_template_id_uses();
            }
            // clang `ActOnEndOfTranslationUnit`: the used vtables' virtual
            // members, then the pending instantiations, until neither adds
            // more (class/virtual/used.rs).
            loop {
                s.define_used_vtables();
                if s.instantiation_stopped() {
                    break;
                }
                if s.inst.pending.is_empty() {
                    if s.vtable_uses.is_empty() && s.finish_held_checks() {
                        break;
                    }
                    continue;
                }
                s.drain_pending_instantiations();
            }
        });
    }

    /// clang `PerformPendingInstantiations` at the end of the TU, where
    /// every instantiation is recursive (`GlobalEagerInstantiationScope`):
    /// the definitions and vtables a body requires are instantiated right
    /// after it, before the rest of the enclosing queue (a depth-first,
    /// pre-order walk). The walk keeps its own stack of saved queues, so
    /// a long chain of instantiations does not recurse natively. As in
    /// clang, whose nested `perform` runs inside the requesting
    /// `InstantiateFunctionDefinition`, the requesting definition's frame
    /// stays on the instantiation stack while its scope drains, so the
    /// nested instantiations carry its "in instantiation of … requested
    /// here" note (and count toward the depth limit). A function
    /// definition is handed to codegen before what it requires (pre-order,
    /// `InstantiateFunctionDefinition`'s `HandleTopLevelDecl`), a variable
    /// definition after it (post-order, `InstantiateVariableDefinition`'s
    /// `PassToConsumerRAII` runs once its nested `perform` is done).
    fn drain_pending_instantiations(&mut self) {
        type Saved = (
            std::collections::VecDeque<PendingInst>,
            Vec<crate::class::VtableUse>,
            bool,
            Option<DeclId>,
            (u32, u32),
        );
        let mut saved: Vec<Saved> = Vec::new();
        loop {
            if self.instantiation_stopped() {
                self.inst.pending.clear();
                for (q, _, resumed, _, _) in &mut saved {
                    q.clear();
                    if *resumed && let Some(f) = self.inst.stack.pop() {
                        self.complete_inst_frame(f.entity, f.kind);
                    }
                }
                return;
            }
            if let Some(p) = self.inst.pending.pop_front() {
                // Enter the instantiation's own scope.
                let outer = std::mem::take(&mut self.inst.pending);
                let outer_vt = std::mem::take(&mut self.vtable_uses);
                let prev = self.inst.drain_capture.replace((self.inst.stack.len(), None));
                let origin = (self.inst.stack.drain_origin, self.inst.stack.drain_base);
                let var_def = self.instantiate_pending(p);
                let frame = std::mem::replace(&mut self.inst.drain_capture, prev).and_then(|c| c.1);
                // Keep the definition's frame for what it required (not
                // timed or charged again: the report saw it once).
                let resumed = frame.is_some_and(|mut f| {
                    if self.inst.pending.is_empty() && self.vtable_uses.is_empty() {
                        return false;
                    }
                    f.start = None;
                    f.child_ns = 0;
                    f.trace = None;
                    self.inst.stack.push(f);
                    true
                });
                saved.push((outer, outer_vt, resumed, var_def, origin));
                // `GlobalEagerInstantiationScope::perform`.
                self.define_used_vtables();
                continue;
            }
            if !self.vtable_uses.is_empty() {
                self.define_used_vtables();
                continue;
            }
            // Leave the scope: its queue and vtable uses are exhausted.
            let Some((outer, outer_vt, resumed, var_def, origin)) = saved.pop() else { return };
            if resumed && let Some(f) = self.inst.stack.pop() {
                self.complete_inst_frame(f.entity, f.kind);
            }
            // What follows was not requested by it: back to the state of
            // the enclosing scope (its kept definition's item).
            self.inst.stack.leave_drained(origin);
            if let Some(d) = var_def {
                self.ast.templates.add_end_of_tu_def(d);
            }
            self.inst.pending = outer;
            self.vtable_uses = outer_vt;
        }
    }

    /// Instantiates one queued definition and records it for codegen: a
    /// function at once, a variable returned to be recorded once what it
    /// requires is instantiated.
    fn instantiate_pending(&mut self, p: PendingInst) -> Option<DeclId> {
        let saved_target =
            self.inst.anon_window.pending_drain_target.replace(self.ast.first(p.decl));
        // Its frames continue through its requesting chain, also under
        // the frames kept for the definitions that required it
        // (spec/diag.md §10.6); so does the definition's frame kept for
        // what it requires, after this returns, until its scope is left.
        let _ = self.inst.stack.enter_drained(p.origin);
        let need = self.enter_need(p.decl);
        let res = self.instantiate_pending_inner(p);
        self.leave_need(need);
        self.inst.anon_window.pending_drain_target = saved_target;
        res
    }

    fn instantiate_pending_inner(&mut self, p: PendingInst) -> Option<DeclId> {
        if self.ast.templates.is_late_explicit_inst(self.ast.first(p.decl)) {
            // Explicitly instantiated before its template was defined:
            // codegen defines these itself (`emit_late_explicit_insts`).
            if self.is_var_spec(p.decl) {
                self.instantiate_late_var_spec(p.decl, p.poi);
                if self.var_pattern_def(p.decl).is_none() {
                    self.undefined_explicit_inst(p.decl, p.poi);
                }
            } else if self.kind_of(p.decl) == DeclKind::Var {
                self.instantiate_static_member_def(p.decl, p.poi);
            } else {
                self.instantiate_function_definition(p.decl, p.poi);
                if self.ast.definition(p.decl).is_none() {
                    self.undefined_explicit_inst(p.decl, p.poi);
                }
            }
            return None;
        }
        let is_var = self.kind_of(p.decl) == DeclKind::Var;
        if is_var
            && self.is_implicit_var_spec(p.decl)
            && !self.inst.member_defs.contains(&p.decl)
            && self.ast.decls.var(p.decl).is_some_and(|v| v.init.is_none())
        {
            // An implicit variable template specialization used before its
            // template's definition: instantiated from the definition seen
            // since (clang `InstantiateVariableDefinition` finds the
            // pattern's definition at the end of the TU), and emitted as
            // its own definition (spec/codegen.md §2a).
            // One that may be constant (a reference, a `const` integer or
            // enumeration, a `constexpr` variable) must have an initializer.
            // clang instantiates such a variable at its reference only and
            // leaves this one undefined, without the error that a definition
            // lacking the initializer would give.
            if self.inst.quiet_pending.contains(&p.decl)
                && self
                    .var_pattern_def(p.decl)
                    .and_then(|d| self.ast.decls.var(d))
                    .is_some_and(|x| x.init.is_none())
            {
                return None;
            }
            if self.instantiate_late_var_spec(p.decl, p.poi) {
                return Some(p.decl);
            }
        }
        if is_var && self.inst.deferred_inits.contains(&p.decl) {
            // A deferred inline static data member (WP-186).
            self.instantiate_static_member_init(p.decl, p.poi);
            return (!self.inst.deferred_inits.contains(&p.decl)).then_some(p.decl);
        }
        if self.inst.stack.held(p.decl).is_some() && self.held_check_can_stay(p.decl).is_some() {
            #[cfg(debug_assertions)]
            self.trace_held_constexpr(p.decl, "held-back");
            self.inst.held_back.push(p);
            return None;
        }
        let had = self.ast.definition(p.decl).is_some();
        let redecls = self.ast.redecls_of(p.decl).count();
        // A variable template specialization's definition is the
        // specialization itself, its initializer instantiated in place.
        let spec_def =
            is_var && self.is_var_spec(p.decl) && self.inst.member_defs.contains(&p.decl);
        if is_var {
            self.instantiate_static_member_def(p.decl, p.poi);
        } else {
            self.instantiate_function_definition(p.decl, p.poi);
        }
        // clang's `InstantiateFunctionDefinition` hands the new definition
        // to the consumer (`HandleTopLevelDecl`) here, before the
        // instantiations it requires; `InstantiateVariableDefinition`
        // after them (the drain records it). Codegen replays the order
        // (spec/codegen.md §2a), so a variable's dynamic initialization
        // follows the TU's own.
        let defined = if is_var {
            self.ast.redecls_of(p.decl).count() > redecls
                || (spec_def && !self.inst.member_defs.contains(&p.decl))
        } else {
            !had && self.ast.definition(p.decl).is_some()
        };
        if defined {
            if is_var {
                return Some(p.decl);
            }
            self.ast.templates.add_end_of_tu_def(p.decl);
            #[cfg(debug_assertions)]
            self.trace_held_constexpr(p.decl, "defined-at-end");
        } else if self.inst.quiet_pending.contains(&p.decl) {
            // A variable that may be usable in constant expressions,
            // queued only for the end-of-TU point of instantiation
            // (`note_var_referenced`): clang never queues it, so never
            // reports it undefined.
        } else if is_var && self.inst.member_defs.contains(&p.decl) {
            self.undefined_explicit_inst(p.decl, p.poi);
            self.undefined_var_template(p.decl, p.poi);
        } else if self.is_var_spec(p.decl) && self.var_pattern_def(p.decl).is_none() {
            self.undefined_var_template(p.decl, p.poi);
        }
        None
    }

    /// Whether a class enclosing member `d` is explicitly instantiated
    /// by a declaration (`extern template struct S<int>;`): clang
    /// `InstantiateClassMembers` gives its static data members that kind
    /// ([temp.explicit]/10), so their definitions are not required here.
    fn in_explicit_inst_declaration(&self, d: DeclId) -> bool {
        use kiln_ast::templates::SpecKind;
        let mut c = self.ast.decls.get(d).ctx();
        while let Some(x) = c.filter(|&x| self.kind_of(x).payload() == PayloadClass::Record) {
            let first = self.ast.first(x);
            let kind = self
                .ast
                .spec_info(first)
                .map(|(_, s)| s.kind)
                .or_else(|| self.ast.member_spec_info(first).map(|(_, m)| m.kind));
            if kind == Some(SpecKind::ExplicitInstantiationDeclaration) {
                return true;
            }
            c = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// clang `InstantiateVariableDefinition` at the end of the TU: an
    /// implicitly instantiated variable template specialization or static
    /// data member odr-used without a definition anywhere in the TU is
    /// `-Wundefined-var-template` at its point of instantiation, unless
    /// an error was reported before or the pattern is in a system header
    /// (§4.5).
    fn undefined_var_template(&mut self, d: DeclId, poi: Loc) {
        use kiln_ast::templates::SpecKind;
        let (kind, pattern, name) = if let Some((_, s)) = self.ast.spec_info(d) {
            let (kind, from, template, args) = (s.kind, s.from, s.template, s.args);
            (kind, from, self.spec_decl_name(template, args))
        } else if let Some((_, m)) = self.ast.member_spec_info(d) {
            let (kind, from) = (m.kind, m.instantiated_from);
            (kind, from, self.qualified_decl_name(d))
        } else {
            return;
        };
        let pattern_loc = self.ast.decls.get(self.ast.latest(pattern)).loc();
        if kind != SpecKind::ImplicitInstantiation
            || self.in_explicit_inst_declaration(d)
            || self.inst.fatal
            || self.has_errors()
            || self.diags.sm().is_in_system_header(pattern_loc)
        {
            return;
        }
        let e = self.diag(kiln_diag::DiagId::sema_undefined_var_template, poi).arg(name.clone());
        let fwd = self.diag(kiln_diag::DiagId::note_forward_template_decl, pattern_loc);
        let hint = self.diag(kiln_diag::DiagId::note_inst_declaration_hint, poi).arg(name);
        // Repeated per queued use, as clang (no deduplication).
        self.emit(e.with_note(fwd).with_note(hint).allow_duplicate());
    }

    /// clang `InstantiateFunctionDefinition`/`InstantiateVariableDefinition`
    /// with `DefinitionRequired` ([temp.explicit]/5): an explicit
    /// instantiation definition whose pattern is still undefined at the
    /// end of the TU is an error at its point of instantiation.
    fn undefined_explicit_inst(&mut self, d: DeclId, poi: Loc) {
        use kiln_ast::templates::SpecKind;
        let (kind, pattern, template) = if let Some((_, s)) = self.ast.spec_info(d) {
            (s.kind, self.ast.instantiated_from(d).unwrap_or(s.from), Some(s.template))
        } else if let Some((_, m)) = self.ast.member_spec_info(d) {
            (m.kind, m.instantiated_from, None)
        } else {
            return;
        };
        if kind != SpecKind::ExplicitInstantiationDefinition || self.inst.fatal {
            return;
        }
        let e = if let Some(t) = template
            && self.is_var_spec(d)
        {
            let args = self.ast.spec_info(d).map(|(_, s)| s.args);
            let name = args.map_or_else(|| self.decl_name(t), |a| self.spec_decl_name(t, a));
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_var_template, poi).arg(name)
        } else if let Some(t) = template {
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_func_template, poi)
                .arg(self.decl_name(t))
        } else {
            let Some(class) = self.ast.decls.get(d).ctx() else { return };
            let var = self.kind_of(d) == DeclKind::Var;
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_member, poi)
                .arg(if var { 2u8 } else { 1u8 })
                .arg(self.decl_name(d))
                .arg(self.decl_ty_str(self.tag_type(class)))
        };
        let note = self.diag(
            kiln_diag::DiagId::note_explicit_instantiation_here,
            self.ast.decls.get(pattern).loc(),
        );
        self.emit(e.with_note(note));
    }
}
