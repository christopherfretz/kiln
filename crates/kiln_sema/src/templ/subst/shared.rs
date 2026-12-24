//! Marking the declarations of an expression that an instantiation shares
//! with its pattern (spec/sema.md §5.10).
//!
//! A non-dependent expression is not rebuilt by substitution: the
//! instantiation reuses the pattern's node. Inside the template definition
//! its functions were only *referenced* ([temp.res.general]/6), so the
//! instantiation must odr-use them itself, as clang's `TreeTransform` does by
//! rebuilding the expression (`MarkDeclRefReferenced`, `MarkFunctionReferenced`).
//! The default arguments and default member initializers it uses have
//! their immediate invocations evaluated again, and so are its own
//! immediate invocations that failed at the definition, and the
//! null dereferences the definition warned about are warned about again
//! (spec/sema.md §5.15), and so are the arguments of its variadic calls
//! that the definition did not check (`Sema::check_variadic_args`), and
//! so are its always-non-null comparisons (`Sema::reissue_null_compares`).
//! In unevaluated operands, only deferred default argument references
//! are replayed. Lambda bodies are handled as their own functions.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, ExprFlags, ExprKind, NonOdrUse};
use kiln_ast::types::{ArgView, BuiltinType, TemplateArg};
use kiln_ast::{DeclId, ExprId};
use kiln_oven::{EvalContext, EvalKind};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::Sema;
use crate::templ::concepts::sat::ConstraintStep;

/// What is known of a constraint while a nested requirement is checked.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConstraintValue {
    Known(bool),
    /// Dependent, not a constant expression, or not evaluated.
    Unknown,
}

impl ConstraintValue {
    /// Whether the second operand of `op` (`||` or `&&`) is checked after a
    /// first operand with this value. An unknown one is not satisfied yet, or
    /// is the error.
    pub(crate) fn needs_second(self, op: BinaryOp) -> bool {
        self == Self::Known(op == BinaryOp::LAnd)
    }
}

impl Sema<'_, '_> {
    /// Marks the declaration a shared `DeclRefExpr` or `MemberExpr` `x`
    /// names: counted, referenced if a function, and odr-used if a
    /// variable. When `defer_ule` is `Some(ule)`, `x` is a retargetable
    /// early-resolved function template-id at the root of the shared
    /// expression, so its provisional use effects wait in
    /// `special.pending_tid_uses` in case the enclosing conversion retargets
    /// it (WP-4832).
    fn reference_shared_decl(
        &mut self,
        x: ExprId,
        kind: ExprKind,
        loc: Loc,
        defer_ule: Option<ExprId>,
    ) {
        let d = self.ast.exprs.decl(x);
        // clang `TransformDeclRefExpr` marks a kept node
        // referenced, which counts it for
        // `-Wunused-but-set-variable` against the discarded
        // assignments the instantiated statements subtract.
        if kind == ExprKind::DeclRefExpr
            && matches!(self.ast.decls.get(d).kind(), DeclKind::Var | DeclKind::ParmVar)
        {
            self.count_var_ref(d);
        }
        if self.names_pure_virtual_unused(x, kind) {
            self.ast.decls.set_flags(d, kiln_ast::decl::DeclFlags::REFERENCED);
        } else if self.ast.exprs.non_odr_use(x) == NonOdrUse::None
            && self.ast.decls.function(d).is_some()
        {
            if let Some(ule) = defer_ule {
                self.defer_shared_template_id_use(ule, x, d, loc, kind == ExprKind::DeclRefExpr);
            } else if matches!(kind, ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
                // A use sema built at the definition (a literal operator,
                // a conversion function, an overloaded operator) stays
                // `Implicit` (spec/ast.md §29.6.4).
                let k = self.odr_kept_kind(d, loc);
                self.mark_function_referenced_as(d, loc, k);
            } else {
                self.mark_function_referenced(d, loc);
            }
        } else if self.ast.exprs.non_odr_use(x) == NonOdrUse::Unevaluated
            && self.ast.decls.function(d).is_some()
        {
            // Named by a constraint, which is an unevaluated operand where
            // it is written and evaluated here ([temp.constr.atomic]/3).
            self.define_for_constant_evaluation(d, loc);
        } else if self.ast.decls.get(d).kind() == DeclKind::Var {
            // Named by a constraint: only a variable usable in constant
            // expressions is needed there ([temp.inst]/8).
            if self.ast.exprs.non_odr_use(x) == NonOdrUse::Unevaluated
                && self.might_be_constant_var(d)
            {
                self.note_var_referenced(d, loc);
            }
            // A variable named in the pattern is odr-used by
            // the instantiation, decided at its full-expression
            // as for a fresh reference ([basic.def.odr]/5).
            if self.odr_kept_kind(d, loc) == kiln_ast::odr_uses::OdrUseKind::Implicit {
                self.odr_implicit_refs.insert(x);
            }
            self.pending_odr.push(x);
        } else if kind == ExprKind::DeclRefExpr
            && self.ast.decls.get(d).kind() == DeclKind::Binding
            && self.ast.exprs.get(x).has(ExprFlags::REFERS_TO_ENCLOSING)
            && self.odr_use_names_closure_copy(d)
        {
            // A binding named through a by-copy capture, decided at the
            // instantiation's full-expression (`build_decl_ref`).
            self.pending_odr.push(x);
        }
    }

    /// The shared name `x` used again ([`Self::reference_shared_decl`]),
    /// with the expressions among its explicit template arguments pushed
    /// for [`Self::mark_shared_expr_referenced`]'s walk: they are used
    /// again too (`f<&C::g>()` kept from a generic lambda's pattern, whose
    /// `&C::g` was formed in a dependent context; clang's
    /// `TransformDeclRefExpr` transforms them).
    fn reference_shared_name(
        &mut self,
        x: ExprId,
        kind: ExprKind,
        loc: Loc,
        defer_ule: Option<ExprId>,
        stack: &mut Vec<ExprId>,
    ) {
        self.reference_shared_decl(x, kind, loc, defer_ule);
        let Some(l) = self.ast.exprs.decl_ref_extra(x).and_then(|r| r.template_args) else {
            return;
        };
        let args = self.ast.types.args(l).to_vec();
        for a in args {
            if let ArgView::Expr { expr, .. } = a.view() {
                // `&fn` as a non-type template argument points to the `&`
                // (matching `note_template_arg_use(f, self.eloc(e))`).
                if self.ast.exprs.get(expr).kind() == ExprKind::UnaryOperator
                    && self.ast.exprs.unary_op(expr) == kiln_ast::expr::UnaryOp::AddrOf
                {
                    let inner = self.ast.exprs.operand(expr);
                    let ik = self.ast.exprs.get(inner).kind();
                    if matches!(ik, ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
                        if ik == ExprKind::DeclRefExpr {
                            self.recheck_shared_ref(inner);
                        }
                        self.reference_shared_name(inner, ik, self.eloc(expr), None, stack);
                        continue;
                    }
                }
                stack.push(expr);
            }
        }
    }

    /// Only an early-resolved template-id at the root of `e` (possibly
    /// parenthesized and under `&`) can be retargeted by an enclosing
    /// conversion (`Sema::retarget_template_id`); returns `(root_ref, ule)`.
    fn retargetable_root_template_id(&self, e: ExprId) -> Option<(ExprId, ExprId)> {
        if self.ovl.template_id_refs.is_empty() {
            return None;
        }
        let r = self.addr_operand(e);
        self.ovl.template_id_refs.get(&r).map(|&u| (r, u))
    }

    /// Checks a non-deferred, non-callee shared `DeclRefExpr` outside any
    /// shared `ConstantExpr` for immediate-function escalation after
    /// `mark_function_referenced` has instantiated its target (WP-4844).
    fn check_shared_immediate_ref(&mut self, x: ExprId) {
        if self.ast.exprs.get(x).has(ExprFlags::IMMEDIATE_ESCALATING) {
            self.recheck_shared_ref(x);
        } else {
            let d = self.ast.exprs.decl(x);
            self.note_shared_immediate_ref(x, d);
        }
    }

    /// Replays default arguments/member initializers and collects vararg and
    /// `diagnose_if` rechecks on the direct children `kids` of a shared call,
    /// construction, or initializer list `x`.
    fn note_shared_call_kids(
        &mut self,
        x: ExprId,
        kind: ExprKind,
        loc: Loc,
        kids: &[ExprId],
        varargs: &mut Vec<(ExprId, ExprId, u8)>,
        diagnose_ifs: &mut Vec<ExprId>,
    ) {
        let at = match kind {
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                Some(self.begin_loc(self.ast.exprs.callee(x)))
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => Some(loc),
            ExprKind::InitListExpr => self.ast.exprs.end_loc(x),
            _ => None,
        };
        let Some(at) = at else { return };
        if !self.vararg_recheck.is_empty() && kind != ExprKind::InitListExpr {
            varargs.extend(
                kids.iter().filter_map(|k| self.vararg_recheck.get(k).map(|&c| (x, *k, c))),
            );
        }
        if !self.diagnose_if_recheck.is_empty() && kind != ExprKind::InitListExpr {
            diagnose_ifs
                .extend(kids.iter().copied().filter(|k| self.diagnose_if_recheck.contains_key(k)));
        }
        self.note_default_uses(kids, at);
    }

    /// Marks the functions that the shared expression `e` odr-uses
    /// referenced (which defines or instantiates them on use), warns
    /// again about its null dereferences ([`Sema::reissue_null_derefs`]),
    /// and checks the variadic arguments of its calls that the template
    /// definition recorded ([`Sema::check_variadic_args`]).
    pub(crate) fn mark_shared_expr_referenced(&mut self, e: ExprId) {
        if self.in_unevaluated() && self.in_constant_expression() {
            self.note_shared_constant(e);
        }
        if self.in_template() {
            return;
        }
        if self.in_unevaluated() {
            self.replay_shared_unevaluated_defaults(e);
            return;
        }
        let rewarn = self.null_deref_rewarn_active();
        let track_imm = !self.immediate_exempt();
        let mut derefs = Vec::new();
        let mut varargs = Vec::new();
        let mut diagnose_ifs = Vec::new();
        // The callees of direct calls (not address-taking references).
        let mut callees: FxHashSet<ExprId> = FxHashSet::default();
        // Stack depths of enclosing shared `ConstantExpr`s: descendants
        // popped at `stack.len() >= len` are inside an immediate invocation
        // or manifestly constant-evaluated expression.
        let mut imm_ctx_below: Vec<usize> = Vec::new();
        // Enclosing shared calls outside `ConstantExpr`, `(stack_len_below, idx)`,
        // and the collected calls `(call_expr, enclosing_call_idx)` to recheck
        // after `mark_function_referenced` in case a callee escalated.
        let mut call_ctx_below: Vec<(usize, usize)> = Vec::new();
        let mut shared_calls: Vec<(ExprId, Option<usize>)> = Vec::new();
        let mut compares = Vec::new();
        let recompare = !self.null_compare_rewarn.is_empty();
        let retargetable = self.retargetable_root_template_id(e);
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            while imm_ctx_below.last().is_some_and(|&len| stack.len() < len) {
                imm_ctx_below.pop();
            }
            while call_ctx_below.last().is_some_and(|&(len, _)| stack.len() < len) {
                call_ctx_below.pop();
            }
            let in_imm_ctx = !imm_ctx_below.is_empty();
            let kind = self.ast.exprs.get(x).kind();
            let loc = self.eloc(x);
            if recompare && self.null_compare_rewarn.contains_key(&x) {
                compares.push(x);
            }
            if self.replay_unevaluated_operand_defaults(x, kind) {
                continue;
            }
            match kind {
                // Unevaluated operands ([expr.context]/1): nothing in
                // them is odr-used. `sizeof`, `noexcept` and `typeid` are
                // handled above.
                ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                // The body is a function of its own.
                | ExprKind::LambdaExpr => continue,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let defer_ule = retargetable.and_then(|(r, u)| (r == x).then_some(u));
                    self.reference_shared_name(x, kind, loc, defer_ule, &mut stack);
                    if track_imm
                        && kind == ExprKind::DeclRefExpr
                        && !in_imm_ctx
                        && !callees.contains(&x)
                        && defer_ule.is_none()
                    {
                        self.check_shared_immediate_ref(x);
                    }
                }
                ExprKind::CallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::CXXMemberCallExpr
                    if track_imm && !in_imm_ctx =>
                {
                    if self.is_pattern_const_eval_call(x) {
                        // Built inside an immediate function context or
                        // manifestly constant-evaluated operand at template
                        // definition time: do not recheck as a standalone
                        // immediate invocation (nor flag immediate references
                        // in its subtree).
                        imm_ctx_below.push(stack.len());
                    } else {
                        if let Some(r) = self.call_callee_ref(x) {
                            callees.insert(r);
                        }
                        let idx = shared_calls.len();
                        shared_calls.push((x, call_ctx_below.last().map(|&(_, p)| p)));
                        call_ctx_below.push((stack.len(), idx));
                    }
                }
                ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXInheritedCtorInitExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::CXXNewExpr
                | ExprKind::CXXDeleteExpr => self.reference_shared_special(x, kind, loc),
                ExprKind::UnaryOperator if rewarn => derefs.push(x),
                // A failed immediate invocation is reported again.
                ExprKind::ConstantExpr => {
                    self.recheck_shared_invocation(x);
                    imm_ctx_below.push(stack.len());
                }
                _ => {}
            }
            // The children, pushed onto the stack: `stack[base..]`.
            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            self.note_shared_call_kids(
                x,
                kind,
                loc,
                &stack[base..],
                &mut varargs,
                &mut diagnose_ifs,
            );
        }
        self.put_walk_stack(stack);
        self.recheck_shared_calls(&shared_calls);
        self.flush_shared_rechecks(&derefs, &compares, &varargs, &diagnose_ifs);
    }

    /// Instantiates what the shared constraint-expression `e` of a nested
    /// requirement needs, one atomic constraint at a time and in the order
    /// satisfaction checks them: the second operand of `||` or `&&` only if the
    /// first does not decide ([temp.constr.op]/2, /3). Its value if `wanted`.
    pub(crate) fn note_shared_constraint(&mut self, e: ExprId, wanted: bool) -> ConstraintValue {
        // The spine is as deep on the left as the constraint is long.
        let mut first = e;
        let mut seconds = Vec::new();
        loop {
            match self.constraint_step(first) {
                ConstraintStep::Paren(o) | ConstraintStep::Cast(o) => first = o,
                ConstraintStep::Operator(op, l, r) => {
                    seconds.push((op, r));
                    first = l;
                }
                ConstraintStep::Atom => break,
            }
        }
        self.note_shared_constant(first);
        let mut value = if wanted || !seconds.is_empty() {
            self.atomic_constraint_value(first)
        } else {
            ConstraintValue::Unknown
        };
        while let Some((op, r)) = seconds.pop() {
            if value.needs_second(op) {
                value = self.note_shared_constraint(r, wanted || !seconds.is_empty());
            }
        }
        value
    }

    /// The value of the atomic constraint `x` of a nested requirement, whose
    /// names have been noted. Reports nothing: the whole constraint is
    /// evaluated again when it is complete.
    pub(crate) fn atomic_constraint_value(&mut self, x: ExprId) -> ConstraintValue {
        if self.expr_is_type_dependent(x)
            || self.expr_is_value_dependent(x)
            || self.has_errors_in(x)
            || self.ast.types.builtin(self.ety(x)) != Some(BuiltinType::Bool)
        {
            return ConstraintValue::Unknown;
        }
        let Ok(c) = crate::conv::contextually_convert_to_bool(self, x) else {
            return ConstraintValue::Unknown;
        };
        let loc = self.begin_loc(x);
        self.eval_const(c, EvalContext::new(EvalKind::Constraint, loc))
            .ok()
            .and_then(|v| self.const_truth(v))
            .map_or(ConstraintValue::Unknown, ConstraintValue::Known)
    }

    /// Instantiates what the shared expression `e`, an atomic constraint of a
    /// nested requirement or a part of one, needs for constant evaluation when
    /// its satisfaction is decided ([expr.prim.req.nested]/2, [expr.const]/21):
    /// the requirement is an unevaluated operand, so nothing is odr-used. A
    /// requires-expression that is not dependent is decided where it is
    /// written, also in a template definition ([expr.prim.req.general]/5).
    fn note_shared_constant(&mut self, e: ExprId) {
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            let kind = self.ast.exprs.get(x).kind();
            let needed = match kind {
                // Unevaluated operands ([expr.sizeof]/1,
                // [expr.unary.noexcept]/1): no value is needed.
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                // Satisfied already, in a context of their own.
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                // The body is a function of its own.
                | ExprKind::LambdaExpr => continue,
                // Evaluated for a glvalue of polymorphic class type
                // ([expr.typeid]/3), else unevaluated (/4).
                ExprKind::CXXTypeidExpr
                    if !self.ast.exprs.typeid_potentially_evaluated(x) =>
                {
                    continue;
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => Some(self.ast.exprs.decl(x)),
                ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXInheritedCtorInitExpr => Some(self.ast.exprs.constructor(x)),
                ExprKind::CXXBindTemporaryExpr => Some(self.ast.exprs.bound_destructor(x)),
                _ => None,
            };
            if let Some(d) = needed {
                let loc = self.eloc(x);
                // The keys made here belong to the name as written, though a
                // substitution is open (spec/ast.md §18.14.12).
                let place = self.expr_row_performer(x);
                self.with_selection_place(place, |s| {
                    if s.ast.decls.function(d).is_some() {
                        s.define_for_constant_evaluation(d, loc);
                    } else if s.ast.decls.get(d).kind() == DeclKind::Var {
                        s.note_var_referenced(d, loc);
                    }
                });
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
    }

    /// Marks the constructor, bound destructor, or allocation/deallocation
    /// function odr-used by a shared expression node `x`.
    fn reference_shared_special(&mut self, x: ExprId, kind: ExprKind, loc: Loc) {
        match kind {
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                let c = self.ast.exprs.constructor(x);
                let zeroing = self.ast.exprs.construct_info(x).zeroing;
                self.mark_constructor_referenced(c, loc, zeroing);
            }
            ExprKind::CXXInheritedCtorInitExpr => {
                let c = self.ast.exprs.constructor(x);
                self.mark_function_referenced(c, loc);
            }
            ExprKind::CXXBindTemporaryExpr => {
                let d = self.ast.exprs.bound_destructor(x);
                self.mark_function_referenced(d, loc);
            }
            ExprKind::CXXNewExpr => self.mark_new_referenced(x, loc),
            ExprKind::CXXDeleteExpr => self.mark_delete_referenced(x, loc),
            _ => {}
        }
    }

    /// Evaluates each outermost bare shared call whose callee escalated to an
    /// immediate function when marked referenced during this instantiation.
    fn recheck_shared_calls(&mut self, shared_calls: &[(ExprId, Option<usize>)]) {
        if shared_calls.is_empty() {
            return;
        }
        let mut covered = vec![false; shared_calls.len()];
        for (i, &(call, parent)) in shared_calls.iter().enumerate() {
            if parent.is_some_and(|p| covered[p]) {
                covered[i] = true;
                continue;
            }
            if let Some(f) = self.call_callee_decl(call).filter(|&f| self.is_immediate_fn(f)) {
                covered[i] = true;
                self.recheck_shared_call(call, f);
            }
        }
    }

    /// Reissues deferred warnings and argument checks collected while walking
    /// a shared expression.
    fn flush_shared_rechecks(
        &mut self,
        derefs: &[ExprId],
        compares: &[ExprId],
        varargs: &[(ExprId, ExprId, u8)],
        diagnose_ifs: &[ExprId],
    ) {
        if !derefs.is_empty() {
            self.reissue_null_derefs(derefs);
        }
        if !compares.is_empty() {
            self.reissue_null_compares(compares);
        }
        for &(call_e, a, kind) in varargs {
            let place = self.shared_vararg_call_place(call_e);
            self.with_selection_place(place, |s| s.check_variadic_args(&[a], kind));
        }
        for &a in diagnose_ifs {
            self.recheck_diagnose_if(a);
        }
    }

    fn shared_vararg_call_place(&self, call_e: ExprId) -> Option<crate::performer::Performer> {
        self.expr_row_performer(call_e).or_else(|| {
            matches!(
                self.ast.exprs.get(call_e).kind(),
                ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
            )
            .then(|| self.expr_row_performer(self.ast.exprs.callee(call_e)))
            .flatten()
        })
    }

    /// Replays defaults in an unevaluated operand and tells the reference
    /// walk to skip its children.
    fn replay_unevaluated_operand_defaults(&mut self, e: ExprId, kind: ExprKind) -> bool {
        let unevaluated =
            matches!(kind, ExprKind::UnaryExprOrTypeTraitExpr | ExprKind::CXXNoexceptExpr)
                || kind == ExprKind::CXXTypeidExpr
                    && !self.ast.exprs.typeid_potentially_evaluated(e);
        if unevaluated {
            self.replay_shared_unevaluated_defaults(e);
        }
        unevaluated
    }

    /// [`Sema::mark_shared_expr_referenced`] for a shared expression that
    /// is a constant expression of its own whatever the context of the
    /// request (a default template argument, a `noexcept`-specifier):
    /// clang rebuilds it in a constant-evaluated context, so what it names
    /// is odr-used even when the request comes from an unevaluated operand.
    pub(crate) fn mark_shared_expr_evaluated(&mut self, e: ExprId) {
        let eval = self.push_evaluated();
        self.mark_shared_expr_referenced(e);
        self.pop_eval_context(eval);
    }

    /// Marks what a non-dependent default template argument `def` names
    /// when a specialization uses it ([`Sema::mark_shared_expr_evaluated`];
    /// type and template defaults name no function or variable to mark).
    pub(crate) fn mark_used_default_template_arg(&mut self, def: TemplateArg) {
        if let ArgView::Expr { expr, .. } = def.view() {
            self.mark_shared_expr_evaluated(expr);
        }
    }

    /// Replaying an omitted argument marks the declarations it uses even
    /// in an unevaluated operand (clang's `CheckCXXDefaultArgExpr`).
    pub(crate) fn replay_shared_unevaluated_defaults(&mut self, e: ExprId) {
        for p in self.deferred_default_args_in(e) {
            self.queue_default_arg_uses(p);
        }
    }

    /// Omitted arguments in the expression whose references were recorded
    /// for replay, without visiting nested function bodies.
    pub(crate) fn deferred_default_args_in(&self, e: ExprId) -> Vec<DeclId> {
        let mut params = Vec::new();
        if self.inst.deferred_default_uses.is_empty() {
            return params;
        }
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            if self.ast.exprs.get(x).kind() == ExprKind::CXXDefaultArgExpr {
                let p = self.ast.exprs.default_arg_param(x);
                if self.deferred_default_arg_uses(p).is_some() {
                    params.push(p);
                }
            } else {
                let base = stack.len();
                self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
                stack[base..].reverse();
            }
        }
        self.put_walk_stack(stack);
        params
    }

    /// The default arguments and member initializers among `kids` are
    /// used again at `at` ([`Sema::mark_shared_expr_referenced`]).
    fn note_default_uses(&mut self, kids: &[ExprId], at: Loc) {
        for &k in kids {
            match self.ast.exprs.get(k).kind() {
                ExprKind::CXXDefaultArgExpr => {
                    self.note_default_use(k, self.ast.exprs.default_arg_param(k), at);
                }
                ExprKind::CXXDefaultInitExpr => {
                    self.note_default_use(k, self.ast.exprs.default_init_field(k), at);
                }
                _ => {}
            }
        }
    }
}
