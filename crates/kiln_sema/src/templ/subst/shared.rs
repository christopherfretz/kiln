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
use kiln_ast::expr::{ExprFlags, ExprKind, NonOdrUse};
use kiln_ast::types::{ArgView, TemplateArg};
use kiln_ast::{DeclId, ExprId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::Sema;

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
        } else if self.ast.decls.get(d).kind() == DeclKind::Var {
            // A variable named in the pattern is odr-used by
            // the instantiation, decided at its full-expression
            // as for a fresh reference ([basic.def.odr]/5).
            if self.odr_kept_kind(d, loc) == kiln_ast::odr_uses::OdrUseKind::Implicit {
                self.odr_implicit_refs.insert(x);
            }
            self.pending_odr.push(x);
            if !kiln_ast::m5674("shared_var") { self.note_var_referenced(d, loc); }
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
    /// after the expressions among its explicit template arguments: they
    /// are used again too (`f<&C::g>()` kept from a generic lambda's
    /// pattern, whose `&C::g` was formed in a dependent context; clang's
    /// `TransformDeclRefExpr` transforms them), and first, as where the name
    /// is written: a variable they name is then instantiated, and
    /// initialized, first (`v<&w<int>>`, WP-5674). `in_imm_ctx` says whether
    /// `x` is inside an immediate invocation or a manifestly
    /// constant-evaluated expression.
    fn reference_shared_name(
        &mut self,
        x: ExprId,
        kind: ExprKind,
        loc: Loc,
        defer_ule: Option<ExprId>,
        in_imm_ctx: bool,
    ) {
        let args = self.ast.exprs.decl_ref_extra(x).and_then(|r| r.template_args);
        let args = args.map_or_else(Vec::new, |l| self.ast.types.args(l).to_vec());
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
                        self.reference_shared_name(inner, ik, self.eloc(expr), None, in_imm_ctx);
                        continue;
                    }
                }
                self.mark_shared_expr_referenced_in(expr, in_imm_ctx);
            }
        }
        self.reference_shared_decl(x, kind, loc, defer_ule);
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

    /// Collects the vararg and `diagnose_if` rechecks on the direct children
    /// `kids` of a shared call or construction `x`.
    fn note_shared_call_kids(
        &mut self,
        x: ExprId,
        kind: ExprKind,
        kids: &[ExprId],
        varargs: &mut Vec<(ExprId, ExprId, u8)>,
        diagnose_ifs: &mut Vec<ExprId>,
    ) {
        if !matches!(
            kind,
            ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
        ) {
            return;
        }
        if !self.vararg_recheck.is_empty() {
            varargs.extend(
                kids.iter().filter_map(|k| self.vararg_recheck.get(k).map(|&c| (x, *k, c))),
            );
        }
        if !self.diagnose_if_recheck.is_empty() {
            diagnose_ifs
                .extend(kids.iter().copied().filter(|k| self.diagnose_if_recheck.contains_key(k)));
        }
    }

    /// Marks the functions that the shared expression `e` odr-uses
    /// referenced (which defines or instantiates them on use), warns
    /// again about its null dereferences ([`Sema::reissue_null_derefs`]),
    /// and checks the variadic arguments of its calls that the template
    /// definition recorded ([`Sema::check_variadic_args`]).
    pub(crate) fn mark_shared_expr_referenced(&mut self, e: ExprId) {
        self.mark_shared_expr_referenced_in(e, false);
    }

    /// [`Self::mark_shared_expr_referenced`] for `e` with its context
    /// (`in_imm_ctx`, see [`Self::reference_shared_name`]). The walk goes in
    /// written order, so that what it instantiates, and the initializers of
    /// the variables among it, follow the source as in clang (WP-5674).
    fn mark_shared_expr_referenced_in(&mut self, e: ExprId, in_imm_ctx: bool) {
        // In the head of a member template of the class being instantiated
        // the declaration context is not dependent: the uses of its default
        // template arguments are made.
        if self.in_dependent_definition() || (kiln_ast::m5674("shared_head") && self.in_template()) {
            return;
        }
        if self.unevaluated > 0 {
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
        let mut imm_ctx_below: Vec<usize> = if in_imm_ctx && !kiln_ast::m5674("immctx") { vec![0] } else { Vec::new() };
        // Enclosing shared calls outside `ConstantExpr`, `(stack_len_below, idx)`,
        // and the collected calls `(call_expr, enclosing_call_idx)` to recheck
        // after `mark_function_referenced` in case a callee escalated.
        let mut call_ctx_below: Vec<(usize, usize)> = Vec::new();
        let mut shared_calls: Vec<(ExprId, Option<usize>)> = Vec::new();
        let mut compares = Vec::new();
        let recompare = !self.null_compare_rewarn.is_empty();
        let retargetable = self.retargetable_root_template_id(e);
        // The uses an expression makes itself after those of its operands,
        // `(stack_len_below, expr, in_imm_ctx)`.
        let mut after_kids: Vec<(usize, ExprId, bool)> = Vec::new();
        let mut stack = self.take_walk_stack(e);
        loop {
            while let Some(&(len, x, in_imm_ctx)) = after_kids.last()
                && (stack.len() <= len || kiln_ast::m5674("after_now"))
            {
                after_kids.pop();
                self.make_uses_after_kids(x, in_imm_ctx, retargetable, &mut stack);
            }
            let Some(x) = stack.pop() else { break };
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
                // Unevaluated operands ([expr.context]/1) and the bodies
                // of lambdas (their own functions).
                ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::LambdaExpr => continue,
                // The object expression first.
                ExprKind::MemberExpr => after_kids.push((stack.len(), x, in_imm_ctx)),
                ExprKind::DeclRefExpr => {
                    let defer_ule = retargetable.and_then(|(r, u)| (r == x).then_some(u));
                    self.reference_shared_name(x, kind, loc, defer_ule, in_imm_ctx);
                    if track_imm && !in_imm_ctx && !callees.contains(&x) && defer_ule.is_none() {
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
                | ExprKind::CXXDeleteExpr => after_kids.push((stack.len(), x, in_imm_ctx)),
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
            let kids = &stack[base..];
            self.note_shared_call_kids(x, kind, kids, &mut varargs, &mut diagnose_ifs);
            // The default arguments after the written ones; a constructor's
            // entry is there already.
            if self.default_uses_loc(x, kind, loc).is_some()
                && kids.iter().any(|&k| self.is_default_use(k))
                && (after_kids.last().is_none_or(|&(_, y, _)| y != x) || kiln_ast::m5674("after_dup"))
                && !kiln_ast::m5674("after_def")
            {
                after_kids.push((base, x, in_imm_ctx));
            }
            // The first child is visited first, an operator function after
            // the operands.
            if kind == ExprKind::CXXOperatorCallExpr && base < stack.len() && !kiln_ast::m5674("opfirst") {
                stack[base..].rotate_left(1);
            }
            if !kiln_ast::m5674("order") { stack[base..].reverse(); }
        }
        self.put_walk_stack(stack);
        self.recheck_shared_calls(&shared_calls);
        self.flush_shared_rechecks(&derefs, &compares, &varargs, &diagnose_ifs);
    }

    /// The uses that the shared expression `x`, whose operands
    /// [`Self::mark_shared_expr_referenced_in`] has visited, makes itself:
    /// the member it names, the constructor, destructor or allocation
    /// function it calls, and its default arguments and member initializers.
    /// `stack` is the walk's, as scratch space.
    fn make_uses_after_kids(
        &mut self,
        x: ExprId,
        in_imm_ctx: bool,
        retargetable: Option<(ExprId, ExprId)>,
        stack: &mut Vec<ExprId>,
    ) {
        let kind = self.ast.exprs.get(x).kind();
        let loc = self.eloc(x);
        if kind == ExprKind::MemberExpr {
            let defer_ule = retargetable.and_then(|(r, u)| (r == x).then_some(u));
            self.reference_shared_name(x, kind, loc, defer_ule, in_imm_ctx);
            return;
        }
        self.reference_shared_special(x, kind, loc);
        if let Some(at) = self.default_uses_loc(x, kind, loc) {
            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, stack);
            self.note_default_uses(&stack[base..], at);
            stack.truncate(base);
        }
    }

    /// Where the call, construction or initializer list `x` uses its default
    /// arguments and member initializers.
    fn default_uses_loc(&self, x: ExprId, kind: ExprKind, loc: Loc) -> Option<Loc> {
        match kind {
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                Some(self.begin_loc(self.ast.exprs.callee(x)))
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => Some(loc),
            ExprKind::InitListExpr => self.ast.exprs.end_loc(x),
            _ => None,
        }
    }

    fn is_default_use(&self, k: ExprId) -> bool {
        matches!(
            self.ast.exprs.get(k).kind(),
            ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr
        )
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
        let saved = std::mem::replace(&mut self.unevaluated, 0);
        self.mark_shared_expr_referenced(e);
        self.unevaluated = saved;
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
