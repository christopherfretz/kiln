//! The statement expressions in the operand of an evaluated `typeid`
//! (spec/sema.md §5.6).
//!
//! The operand is parsed as an unevaluated operand and turns out to be
//! evaluated only when it is complete ([expr.typeid]/3). A statement
//! expression in it is then evaluated too: each full-expression and each
//! variable of its body is used as if it had been written in an evaluated
//! operand. clang rebuilds the body (`TransformToPotentiallyEvaluated`);
//! kiln keeps it and uses its parts again, in the order they are built.

use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits};
use kiln_ast::expr::{ExprKind, TraitKind};
use kiln_ast::ids::RawId;
use kiln_ast::stmt::{IfKind, StmtKind};
use kiln_ast::types::{Quals, TypeFlags, TypeView};
use kiln_ast::{AttrId, DeclId, ExprId, QualType, StmtId};

use crate::Sema;
use crate::class::{Selected, SpecialKind};
use crate::eval_ctx::EvalMark;
use crate::expr::{CallOperands, ConstantCandidates};

/// One part of a statement expression's body, still to be used again.
enum Part {
    Stmt(StmtId),
    /// A full-expression that is not a variable's initializer.
    Full(ExprId),
    /// A discarded-value full-expression ([expr.context]/2).
    Discarded(ExprId),
    /// A declaration of a statement, a condition or a handler.
    Decl(DeclId),
    /// The branch of an `if consteval` evaluated at compile time only.
    Immediate(StmtId),
    LeaveImmediate,
}

impl Sema<'_, '_> {
    /// Starts the definition of a class: of a local class in a statement
    /// expression in a `typeid` operand, the bodies and initializers of
    /// the members are no part of the operand and are evaluated when they
    /// are called ([basic.def.odr]/2). clang takes them for unevaluated
    /// and leaves the functions they call undefined.
    pub fn enter_class_in_typeid(&mut self) -> Option<EvalMark> {
        (self.in_unevaluated() && self.evaluated_but_for_typeid()).then(|| self.push_body_context())
    }

    /// Ends the definition of the class [`Sema::enter_class_in_typeid`]
    /// started.
    pub fn exit_class_in_typeid(&mut self, mark: Option<EvalMark>) {
        if let Some(m) = mark {
            self.pop_eval_context(m);
        }
    }

    /// Uses again the body `body` of a statement expression in an
    /// evaluated `typeid` operand: its full-expressions, variables and
    /// their destructors, in the order they are built.
    pub(crate) fn evaluate_stmt_expr_again(&mut self, body: StmtId) {
        let result = self.stmt_expr_result(body);
        let mut todo = vec![Part::Stmt(body)];
        while let Some(part) = todo.pop() {
            match part {
                Part::Stmt(s) => {
                    let base = todo.len();
                    self.typeid_stmt_parts(s, result, &mut todo);
                    todo[base..].reverse();
                }
                Part::Full(e) => self.evaluate_full_expr_again(e, None, false),
                Part::Discarded(e) => self.evaluate_full_expr_again(e, None, true),
                Part::Decl(d) => self.evaluate_local_decl_again(d),
                Part::Immediate(s) => {
                    self.enter_immediate_context();
                    todo.push(Part::LeaveImmediate);
                    todo.push(Part::Stmt(s));
                }
                Part::LeaveImmediate => self.exit_immediate_context(),
            }
        }
    }

    /// Captures what the initializer `init` names, that of a variable of a
    /// statement expression or (`of_lambda`) of an init-capture, if it is
    /// in the operand of a `typeid`. An expression captures if it is
    /// evaluated when the effect of every `typeid` around it is ignored
    /// ([expr.prim.lambda.capture]/7). For any other name kiln waits, as
    /// clang does, until the operand is known to be evaluated; these
    /// initializers capture at once, which a generic lambda needs: the
    /// operand may depend on its parameters, and its closure is complete
    /// before they are known. clang agrees, but for an init-capture in an
    /// instantiated template (docs/status/deviations.md). Nothing is
    /// instantiated, and a name that no lambda can capture is left to the
    /// evaluated operand.
    pub(crate) fn capture_in_typeid_operand(&mut self, init: ExprId, of_lambda: bool) {
        if self.lambdas.is_empty() || !self.in_unevaluated() || !self.evaluated_but_for_typeid() {
            return;
        }
        let caps = std::mem::take(&mut self.potential_caps);
        let odr = std::mem::take(&mut self.pending_odr);
        let mark = self.push_evaluated();
        let mut todo = vec![Part::Full(init)];
        while let Some(part) = todo.pop() {
            match part {
                Part::Stmt(s) | Part::Immediate(s) => {
                    let base = todo.len();
                    self.typeid_stmt_parts(s, None, &mut todo);
                    todo[base..].reverse();
                }
                Part::Full(e) | Part::Discarded(e) => {
                    self.capture_names(e, &mut todo);
                    if of_lambda && self.in_template() {
                        // The full-expression holds a dependent closure.
                        let caps = std::mem::take(&mut self.potential_caps);
                        let none = ConstantCandidates::new(Vec::new());
                        self.resolve_potential_capture_list(caps, true, &none, None, None);
                    } else {
                        self.decide_full_expr_names(e, e, false, &mut CallOperands::new(None));
                    }
                }
                Part::Decl(d) => {
                    todo.extend(self.ast.decls.var(d).and_then(|v| v.init).map(Part::Full));
                }
                Part::LeaveImmediate => {}
            }
        }
        self.pop_eval_context(mark);
        self.potential_caps = caps;
        self.pending_odr = odr;
    }

    /// Captures the variables and `this` that `e` names outside its
    /// unevaluated operands and lambdas; the bodies of its statement
    /// expressions go to `todo`.
    fn capture_names(&mut self, e: ExprId, todo: &mut Vec<Part>) {
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::LambdaExpr => continue,
                ExprKind::CXXTypeidExpr if !self.ast.exprs.typeid_potentially_evaluated(x) => {
                    continue;
                }
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(x);
                    let loc = self.eloc(x);
                    if self.can_capture_var(d, loc) {
                        let _ = self.capture_at_decl_ref(d, loc);
                        self.note_potential_capture(x, d);
                    }
                }
                ExprKind::CXXThisExpr if self.this_capturable() => {
                    self.note_this_use(self.eloc(x));
                }
                ExprKind::StmtExpr => {
                    todo.push(Part::Stmt(self.ast.exprs.stmt_expr_body(x)));
                }
                _ => {}
            }
            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            stack[base..].reverse();
        }
        self.put_walk_stack(stack);
    }

    /// The parts of statement `s` in the order they are built, but its
    /// constant-expressions (a case label, an `if constexpr` condition)
    /// and a discarded sub-statement ([stmt.if]/2), which use nothing at
    /// run time. `result` is the value of the statement expression.
    fn typeid_stmt_parts(&self, s: StmtId, result: Option<ExprId>, out: &mut Vec<Part>) {
        let st = &self.ast.stmts;
        let lists = &self.ast.lists;
        match st.get(s).kind() {
            StmtKind::CompoundStmt => {
                out.extend(lists.iter::<StmtId>(st.compound_body(s)).map(Part::Stmt));
            }
            StmtKind::DeclStmt => {
                out.extend(lists.iter::<DeclId>(st.decl_stmt_decls(s)).map(Part::Decl));
            }
            StmtKind::ExprStmt => {
                let e = st.expr_stmt_expr(s);
                out.push(if result == Some(e) { Part::Full(e) } else { Part::Discarded(e) });
            }
            StmtKind::IfStmt => self.typeid_if_parts(s, out),
            StmtKind::SwitchStmt => {
                let w = *st.switch_data(s);
                out.extend(w.init.map(Part::Stmt));
                out.extend(w.cond_var.map(Part::Decl));
                out.extend([Part::Full(w.cond), Part::Stmt(w.body)]);
            }
            StmtKind::CaseStmt => out.push(Part::Stmt(st.case_data(s).sub)),
            StmtKind::DefaultStmt => out.push(Part::Stmt(st.default_sub(s))),
            StmtKind::LabelStmt => out.push(Part::Stmt(st.sub_stmt(s))),
            StmtKind::AttributedStmt => {
                // An assumption is potentially evaluated ([dcl.attr.assume]/2).
                for a in lists.iter::<AttrId>(st.stmt_attrs(s)) {
                    let node = self.ast.attrs.get(a);
                    if node.kind == AttrKind::ASSUME {
                        out.extend(ExprId::from_raw(node.a).map(Part::Full));
                    }
                }
                out.push(Part::Stmt(st.sub_stmt(s)));
            }
            StmtKind::WhileStmt | StmtKind::ForStmt => {
                let l = *st.loop_data(s);
                out.extend(l.init.map(Part::Stmt));
                out.extend(l.cond_var.map(Part::Decl));
                out.extend(l.cond.map(Part::Full));
                out.extend(l.inc.map(Part::Discarded));
                out.extend(l.body.map(Part::Stmt));
            }
            StmtKind::DoStmt => {
                let l = *st.loop_data(s);
                out.extend(l.body.map(Part::Stmt));
                out.extend(l.cond.map(Part::Full));
            }
            StmtKind::CXXForRangeStmt => {
                let r = *st.range_for_data(s);
                out.extend(r.init.map(Part::Stmt));
                out.extend([Some(r.range), r.begin, r.end].into_iter().flatten().map(Part::Decl));
                out.extend(r.cond.map(Part::Full));
                out.extend(r.inc.map(Part::Discarded));
                out.extend([Part::Decl(r.loop_var), Part::Stmt(r.body)]);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *st.expansion_data(s);
                out.extend(x.init.map(Part::Stmt));
                if st.expansion_expanded(s) {
                    out.extend(lists.iter::<StmtId>(x.prelude).map(Part::Stmt));
                    out.extend(lists.iter::<StmtId>(x.expansions).map(Part::Stmt));
                } else {
                    out.extend(lists.iter::<ExprId>(x.exprs).map(Part::Full));
                    out.extend(x.range_init.map(Part::Full));
                    out.extend([Part::Decl(x.decl), Part::Stmt(x.body)]);
                }
            }
            StmtKind::ReturnStmt => out.extend(st.return_value(s).map(Part::Full)),
            StmtKind::IndirectGotoStmt => out.push(Part::Full(st.indirect_goto_target(s))),
            StmtKind::ContractAssertStmt => out.push(Part::Full(st.contract_cond(s))),
            StmtKind::CoreturnStmt => out.extend(st.coreturn_operand(s).map(Part::Full)),
            // The last is the body of a function, not a statement in one.
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt
            | StmtKind::CoroutineBodyStmt => {}
            StmtKind::GCCAsmStmt => {
                out.extend(st.asm_operands(s).iter().map(|o| Part::Full(o.expr)));
            }
            StmtKind::CXXTryStmt => {
                out.push(Part::Stmt(st.try_block(s)));
                out.extend(lists.iter::<StmtId>(st.try_handlers(s)).map(Part::Stmt));
            }
            StmtKind::CXXCatchStmt => {
                out.extend(st.catch_var(s).map(Part::Decl));
                out.push(Part::Stmt(st.catch_block(s)));
            }
        }
    }

    /// [`Self::typeid_stmt_parts`] of the `IfStmt` `s`.
    fn typeid_if_parts(&self, s: StmtId, out: &mut Vec<Part>) {
        let i = *self.ast.stmts.if_data(s);
        let kind = self.ast.stmts.if_kind(s);
        out.extend(i.init.map(Part::Stmt));
        out.extend(i.cond_var.map(Part::Decl));
        let mut taken = None;
        if kind == IfKind::Constexpr {
            taken = i.cond.and_then(|c| self.constexpr_condition_value(c));
        } else {
            out.extend(i.cond.map(Part::Full));
        }
        let branch = |b: Option<StmtId>, immediate: bool| {
            b.map(|b| if immediate { Part::Immediate(b) } else { Part::Stmt(b) })
        };
        if taken != Some(false) {
            out.extend(branch(i.then, kind == IfKind::Consteval));
        }
        if taken != Some(true) {
            out.extend(branch(i.els, kind == IfKind::NotConsteval));
        }
    }

    /// Uses again the full-expression `e` of a statement in an evaluated
    /// `typeid` operand (`var` the variable it initializes): what the
    /// operand's own walk does ([`Sema::mark_typeid_operand_evaluated`]),
    /// decided at the end of `e` and not of the full-expression around
    /// the `typeid`.
    fn evaluate_full_expr_again(&mut self, e: ExprId, var: Option<DeclId>, discarded: bool) {
        let odr = std::mem::take(&mut self.pending_odr);
        let caps = std::mem::take(&mut self.potential_caps);
        let cleanup = std::mem::take(&mut self.cleanup);
        self.mark_typeid_operand_evaluated(e);
        let mut full = e;
        while self.ast.exprs.get(full).kind() == ExprKind::ExprWithCleanups {
            full = self.ast.exprs.operand(full);
        }
        if discarded {
            self.discarded_non_odr_uses(full);
        }
        self.decide_full_expr_names(full, full, false, &mut CallOperands::new(var));
        self.pending_odr = odr;
        self.potential_caps = caps;
        self.cleanup = cleanup;
    }

    /// Uses again the declaration `d` of a statement in an evaluated
    /// `typeid` operand: the bounds of a variable length array it
    /// declares, a variable's initializer and destructor, and the
    /// variables that hold the bindings of a structured binding.
    fn evaluate_local_decl_again(&mut self, d: DeclId) {
        if self.ast.decls.get(d).has(DeclFlags::INVALID) {
            return;
        }
        match self.kind_of(d) {
            DeclKind::Typedef | DeclKind::TypeAlias => {
                if let Some(t) = self.ast.decls.typedef(d).map(|t| t.underlying) {
                    self.evaluate_written_vla_again(t);
                }
            }
            DeclKind::Var => {
                let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                self.evaluate_written_vla_again(ty);
                if let Some(e) = self.ast.decls.var(d).and_then(|v| v.init) {
                    self.evaluate_full_expr_again(e, Some(d), false);
                }
                self.reference_var_destructor(d, ty);
                if let Some(l) = self.ast.decls.decomp_bindings(d) {
                    let holding: Vec<DeclId> = self
                        .ast
                        .lists
                        .iter::<DeclId>(l)
                        .filter_map(|b| self.ast.decls.binding_var(b))
                        .collect();
                    for h in holding {
                        self.evaluate_local_decl_again(h);
                    }
                }
            }
            _ => {}
        }
    }

    /// The operand of the `sizeof` `x` is evaluated if its type is
    /// variably modified, a GNU extension.
    pub(crate) fn evaluate_vla_sizeof_again(&mut self, x: ExprId) {
        if self.ast.exprs.trait_kind(x) != TraitKind::SizeOf {
            return;
        }
        if let Some(t) = self.ast.exprs.trait_type_arg(x) {
            self.evaluate_written_vla_again(t);
        } else {
            let mut operand = Vec::new();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut operand);
            for o in operand {
                self.capture_vla_operand(o, self.ety(o));
            }
        }
    }

    /// Uses again the bounds of the variable length arrays in the type
    /// `t` a declaration, a cast or a `sizeof` writes; a typedef's were
    /// used where it was declared.
    pub(crate) fn evaluate_written_vla_again(&mut self, mut t: QualType) {
        if !self.ast.types.qflags(t).contains(TypeFlags::VARIABLY_MODIFIED) {
            return;
        }
        self.note_vla_type_use(t);
        while self.ast.types.qflags(t).contains(TypeFlags::VARIABLY_MODIFIED) {
            t = match self.ast.types.view(t.ty()) {
                TypeView::VariableArray { elem, size } => {
                    if self.ast.types.vla_star_bound != Some(size) {
                        self.evaluate_full_expr_again(size, None, false);
                    }
                    elem
                }
                TypeView::ConstantArray(a) => a.elem,
                TypeView::IncompleteArray(x)
                | TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::Paren(x) => x,
                _ => return,
            };
        }
    }

    /// The destructor that ends the lifetime of variable `v` of type `ty`
    /// is odr-used ([class.dtor]/15). It was selected and checked where
    /// `v` was declared ([`Sema::check_var_destructor`]).
    fn reference_var_destructor(&mut self, v: DeclId, ty: QualType) {
        if self.ast.types.is_reference(ty) || self.is_dependent_type(ty) {
            return;
        }
        let elem = self.base_element(ty);
        let Some(class) = self.element_class(elem) else { return };
        let class = self.class_def(class);
        let flags = self.ast.decls.get(class).flags();
        if flags.contains(DeclFlags::INVALID)
            || flags.contains(DeclFlags::DEPENDENT_CTX)
            || self.defn_bits(class).contains(DefinitionBits::TRIVIAL_DTOR)
        {
            return;
        }
        if let Selected::Found(m) =
            self.select_special(class, SpecialKind::Dtor, Quals::NONE, Quals::NONE)
        {
            let loc = self.ast.decls.get(v).loc();
            self.mark_function_referenced(m, loc);
        }
    }
}
