//! GNU extensions kiln accepts in C++ (spec/sema.md §5.8): statement
//! expressions `({ ... })`, `__builtin_offsetof` and compound literals
//! `( T ) { ... }`. Each matches clang's behaviour for C++.

use kiln_ast::decl::{DeclKind, DefinitionBits};
pub use kiln_ast::expr::OffsetofComponent;
use kiln_ast::expr::{ExprKind, OffsetofNode, OffsetofStep, ValueCategory};
use kiln_ast::ids::RawId;
use kiln_ast::names::DeclName;
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, ListId, QualType, StmtId};
use kiln_diag::DiagId;
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, Loc};

use crate::Sema;
use crate::class::InitStyle as CtorStyle;
use crate::conv::bases::{BaseSearch, find_base};
use crate::conv::{self, ConvCtx};
use crate::init::{Designator, InitList, InitValue};
use crate::lookup::LookupKind;

/// The state saved across a statement expression
/// ([`Sema::act_on_start_stmt_expr`]): the enclosing full-expression's
/// pending potential odr-uses, which the statements inside must not
/// resolve, and its pending cleanups, which their full-expressions must
/// not take.
#[derive(Debug)]
pub struct StmtExprScope {
    odr: Vec<ExprId>,
    tid_uses: Vec<crate::class::PendingTidUse>,
    imm: crate::consteval::SavedImm,
    cleanup: crate::class::CleanupState,
}

/// What [`Sema::offsetof_steps`] builds for one `__builtin_offsetof`:
/// the converted indices, the evaluation steps and the resolved
/// designator (clang's `OffsetOfNode`s, WP-2360).
struct OffsetofOut<'a> {
    indices: &'a mut Vec<ExprId>,
    steps: &'a mut Vec<OffsetofStep>,
    nodes: &'a mut Vec<OffsetofNode>,
    /// The member names recorded in the written-reference table so far
    /// (the rest are recorded unresolved after an error; WP-2471).
    noted: usize,
    /// The designator is the parse's own, not a substitution's rebuild:
    /// its names are recorded.
    written: bool,
}

impl Sema<'_, '_> {
    /// Whether a statement expression may appear here: inside a function
    /// body (clang's `getFnParent()`; `err_stmtexpr_file_scope`
    /// otherwise, reported at the `(`, which is then the caller's to
    /// recover from). Returns `false` after diagnosing.
    pub fn check_stmt_expr_allowed(&self, lparen: Loc) -> bool {
        if self.func.is_some() {
            return true;
        }
        self.error(DiagId::sema_stmtexpr_file_scope, lparen);
        false
    }

    /// The `({` of a statement expression: its statements are separate
    /// full-expressions, so the enclosing one's pending odr-uses and
    /// cleanups are set aside until [`Sema::act_on_stmt_expr`]. Without
    /// the cleanups, the first full-expression inside took the
    /// `ExprWithCleanups` of a temporary created before the `({`
    /// (`D{1}.v + ({ 0; })`), and that temporary lived to the end of the
    /// block (clang's `PushExpressionEvaluationContext` saves `Cleanup` as
    /// `ParentCleanup`; WP-1081).
    pub fn act_on_start_stmt_expr(&mut self) -> StmtExprScope {
        StmtExprScope {
            odr: std::mem::take(&mut self.pending_odr),
            tid_uses: std::mem::take(&mut self.special.pending_tid_uses),
            imm: self.take_immediate_state(false),
            cleanup: std::mem::take(&mut self.cleanup),
        }
    }

    /// The expression statement that ends a statement expression (clang's
    /// `ActOnStmtExprResult`): its value is the statement expression's.
    /// The usual array/function decay applies; a non-`void` result is
    /// then copy-initialized into a prvalue of its cv-unqualified type
    /// (an lvalue-to-rvalue conversion for a scalar). It is not
    /// discarded, so no unused-value warning is given.
    pub fn act_on_stmt_expr_result(&mut self, e: ExprId) -> StmtId {
        let e = self.stmt_expr_result_value(e);
        let e = self.act_on_full_expr(e);
        self.builder().expr_stmt(e)
    }

    fn stmt_expr_result_value(&mut self, e: ExprId) -> ExprId {
        if self.is_err_expr(e) {
            return e;
        }
        let e = conv::decay(self, e);
        let n = *self.ast.exprs.get(e);
        let ty = n.ty();
        if self.ast.types.is_void(ty) || self.ast.types.is_dependent(ty) {
            return e;
        }
        let to = conv::strip_cv(self, ty);
        let at = self.begin_loc(e);
        if self.ast.types.as_record(ty).is_some() && !n.value_category().is_glvalue() {
            // [class.abstract]/3: before C++17 a call's result is copied
            // into the result object, a copy that is not built here.
            if self.std < kiln_lex::Std::Cxx17 && self.require_non_abstract_alloc(at, to) {
                return self.recover(to, &[e], at);
            }
            return e;
        }
        // A class glvalue is copied by its copy (or move) constructor
        // into the result object (clang `InitializeStmtExprResult`).
        // clang asks no complete type for the result, here an enumeration
        // in its own list, whose initialization would be refused.
        if self.is_open_enum_instance(to) {
            return conv::lvalue_to_rvalue(self, e);
        }
        let collecting = self.push_attempt_collector();
        let res =
            self.with_selection_place(None, |s| s.convert_for_init(e, to, ConvCtx::Initialization));
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                if let Some(udc) = self.udc_performer_of_expr(res, e) {
                    self.attach_selection_attempts_held(udc, attempts);
                } else {
                    self.finish_token_less_site_attempts(
                        at,
                        kiln_ast::written_refs::TokenLessRole::ReturnInit,
                        attempts,
                    );
                }
            }
        }
        res
    }

    /// `( compound-statement )` (a GNU statement expression; clang's
    /// `ActOnStmtExpr`). Its type is that of the last statement that is
    /// not a null statement (under `-fclang-compat=22`: the last statement),
    /// looking through labels, when that is an expression statement, else
    /// `void`; it is always a prvalue (bound to a temporary when of class
    /// type). `lparen` and `rparen` are the parentheses.
    pub fn act_on_stmt_expr(
        &mut self,
        scope: StmtExprScope,
        body: StmtId,
        lparen: Loc,
        rparen: Loc,
    ) -> ExprId {
        let inner = std::mem::replace(&mut self.pending_odr, scope.odr);
        self.pending_odr.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_uses, scope.tid_uses);
        self.special.pending_tid_uses.extend(inner);
        self.restore_immediate_state(scope.imm);
        // clang's `PopExpressionEvaluationContext`: `Cleanup.mergeFrom(
        // ParentCleanup)` (the statements' own full-expressions have
        // already consumed theirs).
        let inner = std::mem::replace(&mut self.cleanup, scope.cleanup);
        self.cleanup.needs |= inner.needs;
        self.cleanup.side_effects |= inner.side_effects;
        let result = self.stmt_expr_result(body);
        let ty = result.map_or(QualType::VOID, |e| self.ast.exprs.get(e).ty());
        let dependent_ctx = self.in_template();
        let e = self.builder().stmt_expr(body, ty, result, dependent_ctx, lparen, rparen);
        // clang `BuildStmtExpr` (`StmtExprMayBindToTemp`): a class result
        // is a temporary of the enclosing full-expression, destroyed after
        // the temporaries of the result's own full-expression.
        self.maybe_bind_temporary(e)
    }

    /// The expression whose value a statement expression with body `body`
    /// yields (clang's `getStmtExprResult` + `ValueStmt::getExprStmt`).
    pub(crate) fn stmt_expr_result(&self, body: StmtId) -> Option<ExprId> {
        let stmts = &self.ast.stmts;
        let children = self.ast.lists.get(stmts.compound_body(body));
        if self.clang_compat >= 22 {
            return self.value_stmt_expr(StmtId::new(*children.last()?));
        }
        let last = children
            .iter()
            .rev()
            .map(|&s| StmtId::new(s))
            .find(|&s| stmts.get(s).kind() != StmtKind::NullStmt)
            .or_else(|| children.last().map(|&s| StmtId::new(s)))?;
        self.value_stmt_expr(last)
    }

    /// The expression of an expression statement, looking through labels
    /// and attributes.
    fn value_stmt_expr(&self, s: StmtId) -> Option<ExprId> {
        let stmts = &self.ast.stmts;
        let mut cur = s;
        for _ in 0..1024 {
            let n = stmts.get(cur);
            match n.kind() {
                StmtKind::ExprStmt => return Some(stmts.expr_stmt_expr(cur)),
                StmtKind::LabelStmt | StmtKind::AttributedStmt => cur = StmtId::new(n.b()),
                _ => return None,
            }
        }
        None
    }

    /// clang's `isUnusedResultAWarning` for a `StmtExpr` at `loc` (its
    /// `(`): the warning for its last statement when that is an expression
    /// (directly or under one label), else a warning unless it is `void`.
    pub(crate) fn unused_stmt_expr(
        &self,
        e: ExprId,
        loc: Loc,
    ) -> Option<(DiagId, Loc, Vec<String>)> {
        let stmts = &self.ast.stmts;
        let body = self.ast.exprs.stmt_expr_body(e);
        let children = self.ast.lists.get(stmts.compound_body(body));
        if let Some(&last) = children.last() {
            let mut s = StmtId::new(last);
            if stmts.get(s).kind() == StmtKind::LabelStmt {
                s = StmtId::new(stmts.get(s).b());
            }
            if stmts.get(s).kind() == StmtKind::ExprStmt {
                return self.unused_warning(stmts.expr_stmt_expr(s));
            }
        }
        (!self.ast.types.is_void(self.ast.exprs.get(e).ty())).then_some((
            DiagId::sema_unused_expr,
            loc,
            Vec::new(),
        ))
    }

    /// `__builtin_choose_expr(cond, lhs, rhs)` at `loc` (clang
    /// `ActOnChooseExpr`): `cond` must be an integral constant expression
    /// (`'__builtin_choose_expr' requires a constant expression`, with the
    /// evaluation's notes); a nonzero value picks `lhs`, zero `rhs`, and
    /// the result is the chosen operand unconverted: its type, value
    /// category and object kind. A type- or value-dependent `cond` leaves
    /// the result type-dependent until substitution.
    pub fn act_on_choose_expr(
        &mut self,
        loc: Loc,
        cond: ExprId,
        lhs: ExprId,
        rhs: ExprId,
        rparen: Loc,
    ) -> ExprId {
        if [cond, lhs, rhs].iter().any(|&x| self.is_err_expr(x)) {
            return self.recover_err(&[cond, lhs, rhs], loc);
        }
        // A substituted condition was already wrapped once.
        let mut cond = cond;
        while self.ast.exprs.get(cond).kind() == ExprKind::ConstantExpr {
            cond = self.ast.exprs.operand(cond);
        }
        let deps = self.ast.exprs.get(cond).deps();
        if deps.intersects(kiln_ast::expr::ExprDeps::TYPE.with(kiln_ast::expr::ExprDeps::VALUE)) {
            let e = self.builder().choose_expr(cond, lhs, rhs, None, loc);
            // The `)` (clang's `getEndLoc`), for the written extent.
            self.builder().record_end_loc(e, rparen);
            return e;
        }
        let at = self.begin_loc(cond);
        let c = conv::lvalue_to_rvalue(self, cond);
        let ty = self.ast.exprs.get(c).ty();
        let r = if conv::is_integral_or_unscoped_enum(self, ty) {
            let c = self.act_on_constant_full_expr(c);
            self.eval_int(c, kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, at))
                .map(|v| (c, v))
        } else {
            Err(kiln_oven::EvalFailure::silent(kiln_oven::FailKind::NotConstant))
        };
        match r {
            Ok((c, v)) => {
                let rej = self.last_eval_rejected();
                let ty = self.ast.exprs.get(c).ty();
                let cv = self.int_const(ty, v);
                let wrapped = self.builder().constant_expr(c, Some(cv));
                self.note_expr_eval_rejected(wrapped, rej);
                let e = self.builder().choose_expr(wrapped, lhs, rhs, Some(v != 0), loc);
                self.builder().record_end_loc(e, rparen);
                e
            }
            Err(mut f) => {
                let at = Self::fold_lone_invalid(&mut f, at);
                let d = self.diag(DiagId::sema_choose_expr_requires_constant, at);
                let d = Self::with_failure_notes(d, f);
                self.emit(d);
                self.recover_err(&[cond, lhs, rhs], loc)
            }
        }
    }

    /// C before C23: tag `d` defined in the type-id of the
    /// `__builtin_offsetof` at `builtin_loc` (clang
    /// `ext_type_defined_in_offsetof`, at the tag; named `offsetof` when
    /// that macro spells the builtin; WP-1312). C23 allows it (N2350).
    pub fn c_type_defined_in_offsetof(&mut self, d: DeclId, builtin_loc: Loc) {
        if self.c_at_least(kiln_lex::CStd::C23) {
            return;
        }
        let sm = self.diags.sm();
        let by_macro = sm.expansion_info(builtin_loc).is_some_and(|x| {
            matches!(x.kind, ExpansionKind::Macro { name } if sm.span_text(name) == Some("offsetof"))
        });
        let loc = self.ast.decls.get(d).loc();
        let msg = self.diag(DiagId::sema_c_type_defined_in_offsetof, loc).arg(u8::from(by_macro));
        self.emit(msg);
    }

    /// `__builtin_offsetof(ty, comps...)` at `loc` (clang
    /// `BuildBuiltinOffsetOf`): a `std::size_t` prvalue holding the byte
    /// offset of the designated subobject; with an index that is not a
    /// constant, a value computed when it is evaluated (GNU).
    pub fn act_on_builtin_offsetof(
        &mut self,
        loc: Loc,
        ty: QualType,
        place: Option<crate::performer::Performer>,
        comps: &[OffsetofComponent],
        rparen: Loc,
    ) -> ExprId {
        self.build_offsetof(loc, ty, place, comps, rparen, true)
    }

    /// The offsetof expression again with its operand substituted (clang
    /// `RebuildOffsetOfExpr`). The parse recorded the designator's names;
    /// a substitution with no instantiation open (the partial ordering of
    /// [temp.spec.partial.order]) records none (spec/ast.md §18.4).
    pub(crate) fn rebuild_builtin_offsetof(
        &mut self,
        loc: Loc,
        ty: QualType,
        place: Option<crate::performer::Performer>,
        comps: &[OffsetofComponent],
        rparen: Loc,
    ) -> ExprId {
        self.build_offsetof(loc, ty, place, comps, rparen, false)
    }

    fn build_offsetof(
        &mut self,
        loc: Loc,
        ty: QualType,
        place: Option<crate::performer::Performer>,
        comps: &[OffsetofComponent],
        rparen: Loc,
        written: bool,
    ) -> ExprId {
        // A dependent operand type or a value-dependent index defers the
        // whole designator to instantiation (clang `BuildBuiltinOffsetOf`
        // builds a dependent `OffsetOfExpr`; [temp.dep.constexpr]).
        let dependent = self.ast.types.is_dependent(ty)
            || comps.iter().any(|c| match *c {
                OffsetofComponent::Index { index, .. } => self
                    .ast
                    .exprs
                    .get(index)
                    .deps()
                    .intersects(kiln_ast::expr::ExprDeps::TYPE_VALUE_INST),
                OffsetofComponent::Field { .. } => false,
            });
        if dependent {
            if written {
                self.note_written_dependent_offsetof(ty, comps);
            }
            let st = self.size_type();
            return self.builder().dependent_offsetof(st, ty, comps, loc, rparen);
        }
        // The layout read is a variable initialization's read (WP-5058).
        self.note_var_init_type_read(ty);
        let mut indices = Vec::new();
        let mut steps = Vec::new();
        let mut nodes = Vec::new();
        let mut invalid = false;
        let mut out = OffsetofOut {
            indices: &mut indices,
            steps: &mut steps,
            nodes: &mut nodes,
            written,
            noted: 0,
        };
        let ok = self.completing_in(place, loc, |s| {
            s.offsetof_steps(loc, ty, comps, &mut out, &mut invalid)
        });
        if !ok {
            // Every member name after the error names nothing
            // (spec/ast.md §18.2, §18.4; WP-2471).
            let noted = out.noted;
            let rest = comps.iter().filter_map(|c| match *c {
                OffsetofComponent::Field { end, .. } => Some(end),
                OffsetofComponent::Index { .. } => None,
            });
            if written {
                for end in rest.skip(noted).collect::<Vec<_>>() {
                    self.note_written_offsetof_member(end, None, false);
                }
            }
            return self.recover_err(&indices, loc);
        }
        let designator = (ty, &nodes[..]);
        let st = self.size_type();
        // Every index a constant: the value is a constant, each index
        // taken at its true value (an unsigned index zero-extended, a
        // signed one sign-extended, as the run-time lowering casts it)
        // and the sum wrapped to `size_t`.
        let mut total = Some(0u64);
        for step in &steps {
            let add = match *step {
                OffsetofStep::Offset(b) => Some(b),
                // Another one in each use of a default member initializer
                // or default argument (WP-5556).
                OffsetofStep::Index { index, .. } if self.differs_per_use(index) => None,
                OffsetofStep::Index { index, elem_size } => {
                    self.fold_int(index).map(|v| (v as u64).wrapping_mul(elem_size))
                }
            };
            total = total.zip(add).map(|(t, a)| t.wrapping_add(a));
        }
        let bits = self.query_type_size_align(st).map_or(64, |x| x.0 * 8);
        let total = total.map(|t| if bits < 64 { t & ((1u64 << bits) - 1) } else { t });
        self.record_offsetof_answer(ty, total);
        match total.map(|t| (t, u32::try_from(t))) {
            Some((_, Ok(v))) => {
                self.builder().offsetof(st, &indices, designator, v, invalid, loc, rparen)
            }
            // A constant offset past `u32` (or a negative index's wrapped
            // one) is kept as one step.
            Some((t, Err(_))) => self.builder().offsetof_steps(
                st,
                &indices,
                designator,
                &[OffsetofStep::Offset(t)],
                invalid,
                loc,
                rparen,
            ),
            // An index that is not a constant: the value is computed when
            // the expression is evaluated, from clang's `OffsetOfNode`s
            // (GNU extension: C and C++ accept any integral index).
            None => self
                .builder()
                .offsetof_steps(st, &indices, designator, &steps, invalid, loc, rparen),
        }
    }

    /// The steps of `__builtin_offsetof(ty, comps...)`, one per clang
    /// `OffsetOfNode` (a base class, a member of an anonymous struct or
    /// union chain, a member, an array index), or `false` after an
    /// error. The converted indices go to `out.indices`, the resolved
    /// designator to `out.nodes`; `invalid` is set when the designator
    /// passes through an invalid class (the value is then not a
    /// constant, clang `ExprConstant`).
    fn offsetof_steps(
        &mut self,
        loc: Loc,
        ty: QualType,
        comps: &[OffsetofComponent],
        out: &mut OffsetofOut<'_>,
        invalid: &mut bool,
    ) -> bool {
        if self.is_error_type(ty) {
            return false;
        }
        if self.ast.types.as_record(ty).is_none() {
            let d = self.diag(DiagId::sema_offsetof_record_type, loc).arg(self.ty_arg(ty));
            self.emit(d);
            return false;
        }
        if !self.require_complete(ty, loc) {
            let d = self.diag(DiagId::sema_offsetof_incomplete_type, loc).arg(self.ty_arg(ty));
            self.emit(self.incomplete_note(d, ty));
            return false;
        }
        let _ = self.query_type_size_align(ty);
        *invalid |= self.is_invalid_class(ty);
        let mut cur = ty;
        let mut warned = false;
        for &c in comps {
            match c {
                OffsetofComponent::Index { index, start, end } => {
                    let Some(elem) =
                        self.ast.types.is_array(cur).then(|| self.ast.types.element(cur)).flatten()
                    else {
                        let d =
                            self.diag(DiagId::sema_offsetof_array_type, end).arg(self.ty_arg(cur));
                        self.emit(d);
                        return false;
                    };
                    let idx = conv::lvalue_to_rvalue(self, index);
                    let position = u32::try_from(out.indices.len()).unwrap_or(u32::MAX);
                    out.nodes.push(OffsetofNode::Index { position, start, end });
                    out.indices.push(idx);
                    let it = self.ast.exprs.get(idx).ty();
                    if self.is_error_type(it) {
                        return false;
                    }
                    if !self.ast.types.is_integral(it) && !conv::is_unscoped_enum(self, it) {
                        self.error(DiagId::sema_subscript_not_integer, self.begin_loc(idx));
                        return false;
                    }
                    let elem_size = self.query_type_size_align(elem).map_or(0, |x| x.0);
                    out.steps.push(OffsetofStep::Index { index: idx, elem_size });
                    cur = elem;
                }
                OffsetofComponent::Field { name, start, end } => {
                    let _ = self.query_type_size_align(cur);
                    let Some(next) =
                        self.offsetof_field(loc, cur, name, (start, end), &mut warned, out)
                    else {
                        return false;
                    };
                    *invalid |= self.is_invalid_class(cur);
                    cur = next;
                }
            }
        }
        true
    }

    /// One `name` component (written from `start` to `end`) of an
    /// offsetof designator into `cur`: its steps go to `out.steps` and
    /// its resolved nodes to `out.nodes`; the member's type, or `None`
    /// after an error.
    fn offsetof_field(
        &mut self,
        loc: Loc,
        cur: QualType,
        name: Symbol,
        (start, end): (Loc, Loc),
        warned: &mut bool,
        out: &mut OffsetofOut<'_>,
    ) -> Option<QualType> {
        if !self.require_complete(cur, start) {
            let d = self.diag(DiagId::sema_offsetof_incomplete_type, start).arg(self.ty_arg(cur));
            self.emit(self.incomplete_note(d, cur));
            return None;
        }
        let Some(def) = self.ast.types.as_record(cur).and_then(|r| self.ast.definition(r)) else {
            let d = self.diag(DiagId::sema_offsetof_record_type, end).arg(self.ty_arg(cur));
            self.emit(d);
            return None;
        };
        // [support.types.layout]/1: conditionally-supported unless
        // standard-layout (clang warns once, in evaluated contexts).
        if !*warned && self.unevaluated == 0 && !self.is_standard_layout(def) {
            let d = self.diag(DiagId::sema_offsetof_non_standard_layout, loc).arg(self.ty_arg(cur));
            self.emit(d);
            *warned = true;
        }
        // Class member lookup ([class.member.lookup]): a member of a base
        // class is found too, as clang's `LookupQualifiedName`.
        let found = self.lookup_qualified(def, name, LookupKind::Ordinary);
        if self.diagnose_member_ambiguity(&found, DeclName::ident(name), start) {
            return None;
        }
        let chain = self.offsetof_member_chain(&found.decls);
        if out.written {
            self.note_written_offsetof_member(end, chain.last().copied(), false);
        }
        out.noted += 1;
        let Some(&field) = chain.last() else {
            let d = self
                .diag(DiagId::sema_no_member, loc)
                .arg(self.ast.symbols().as_str(name).to_owned())
                .arg(self.ty_arg(cur));
            self.emit(d);
            return None;
        };
        if self.ast.decls.field(field).is_some_and(|f| f.bit_width.is_some()) {
            let note = self.diag(DiagId::note_bitfield_decl, self.ast.decls.get(field).loc());
            let d = self
                .diag(DiagId::sema_offsetof_bitfield, end)
                .arg(self.ast.symbols().as_str(name).to_owned())
                .with_note(note);
            self.emit(d);
            return None;
        }
        if let Some(&outer) = chain.first()
            && let Some(parent) = self.ast.decls.get(outer).ctx()
        {
            self.offsetof_base_steps(def, parent, end, out)?;
        }
        for f in chain {
            out.steps.push(OffsetofStep::Offset(self.field_bit_offset(f) / 8));
            out.nodes.push(OffsetofNode::Field { field: f, start, end });
        }
        let fty = self.ast.decls.get(field).ty().unwrap_or(QualType::ERROR);
        let fty = if self.ast.types.is_reference(fty) {
            self.ast.types.pointee(fty).unwrap_or(fty)
        } else {
            fty
        };
        Some(fty)
    }

    /// The data member among the declarations `found` that member lookup
    /// found for an offsetof member name: a member of an anonymous struct
    /// or union as its chain, outermost first (the member written last);
    /// empty when there is none.
    fn offsetof_member_chain(&self, found: &[DeclId]) -> Vec<DeclId> {
        let member = found.iter().copied().find(|&m| {
            matches!(self.ast.decls.get(m).kind(), DeclKind::Field | DeclKind::IndirectField)
        });
        match member {
            Some(m) if self.ast.decls.get(m).kind() == DeclKind::IndirectField => {
                ListId::from_raw(self.ast.decls.get(m).data())
                    .map(|l| self.ast.lists.iter::<DeclId>(l).collect())
                    .unwrap_or_default()
            }
            Some(m) => vec![m],
            None => Vec::new(),
        }
    }

    /// The written references of the member names of a dependent
    /// `__builtin_offsetof(ty, comps...)` (spec/ast.md §18.4; WP-2471),
    /// resolved as clang's `BuildBuiltinOffsetOf` resolves them at the
    /// definition: a name into a type that is not dependent is looked up
    /// there (`offsetof(S, a.b[N].c)` names `S::a`, `M::b` and `In::c`
    /// though its index is value-dependent), and each name from the first
    /// dependent type on waits for instantiation (`DEPENDENT`), as does
    /// one into a class not complete at the definition. A name lookup
    /// does not find, and every name after it, is `UNRESOLVED`. Nothing
    /// is diagnosed or instantiated here: the instantiation checks the
    /// designator.
    fn note_written_dependent_offsetof(&mut self, ty: QualType, comps: &[OffsetofComponent]) {
        /// Where the walk is: in a type, waiting for instantiation, or
        /// past a name that names nothing.
        #[derive(Clone, Copy)]
        enum At {
            Type(QualType),
            Waits,
            Failed,
        }
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let step = |s: &Self, t: QualType| {
            if s.ast.types.is_dependent(t) { At::Waits } else { At::Type(t) }
        };
        let mut at = step(self, ty);
        for c in comps {
            match *c {
                OffsetofComponent::Index { .. } => {
                    if let At::Type(t) = at {
                        let elem =
                            self.ast.types.is_array(t).then(|| self.ast.types.element(t)).flatten();
                        at = elem.map_or(At::Failed, |e| step(self, e));
                    }
                }
                OffsetofComponent::Field { name, end, .. } => {
                    let t = match at {
                        At::Type(t) => t,
                        At::Waits | At::Failed => {
                            self.note_written_offsetof_member(end, None, matches!(at, At::Waits));
                            continue;
                        }
                    };
                    let Some(rec) = self.ast.types.as_record(t) else {
                        self.note_written_offsetof_member(end, None, false);
                        at = At::Failed;
                        continue;
                    };
                    let Some(def) = self.ast.definition(rec) else {
                        self.note_written_offsetof_member(end, None, true);
                        at = At::Waits;
                        continue;
                    };
                    let found = self.lookup_qualified(def, name, LookupKind::Ordinary);
                    let chain = if found.ambiguity.is_some() {
                        Vec::new()
                    } else {
                        self.offsetof_member_chain(&found.decls)
                    };
                    let field = chain.last().copied();
                    self.note_written_offsetof_member(end, field, false);
                    at = match field {
                        Some(f) => {
                            let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                            let fty = if self.ast.types.is_reference(fty) {
                                self.ast.types.pointee(fty).unwrap_or(fty)
                            } else {
                                fty
                            };
                            step(self, fty)
                        }
                        None => At::Failed,
                    };
                }
            }
        }
    }

    /// The offsets in class `def` of the base class subobjects down to
    /// `parent`, holding a member an offsetof designator names (none
    /// when `parent` is `def`), one step per base as clang's `Base`
    /// `OffsetOfNode`s, or `None` after diagnosing a member of a
    /// virtual base, whose offset is not fixed (clang
    /// `BuildBuiltinOffsetOf`: "invalid application of 'offsetof' to a
    /// field of a virtual base"). Lookup already rejected an ambiguous
    /// base ([class.member.lookup]/6).
    fn offsetof_base_steps(
        &mut self,
        def: DeclId,
        parent: DeclId,
        end: Loc,
        out: &mut OffsetofOut<'_>,
    ) -> Option<()> {
        let BaseSearch::Unique(path) = find_base(self, def, parent) else {
            return Some(());
        };
        if path.last_virtual.is_some() {
            self.error(DiagId::sema_offsetof_field_of_virtual_base, end);
            return None;
        }
        let mut cur = def;
        for &c in &path.classes {
            let first = self.ast.first(c);
            let bases = self.query_ensure_layout(cur)?.bases.clone();
            out.steps.push(OffsetofStep::Offset(
                bases.iter().find(|&&(b, _)| self.ast.first(b) == first)?.1,
            ));
            cur = self.ast.definition(c).unwrap_or(c);
            out.nodes.push(OffsetofNode::Base { class: cur });
        }
        Some(())
    }

    /// The bit offset of non-static data member `f` in its class.
    pub(crate) fn field_bit_offset(&mut self, f: DeclId) -> u64 {
        let Some(parent) = self.ast.decls.get(f).ctx() else { return 0 };
        let def = self.ast.definition(parent).unwrap_or(parent);
        let Some(i) = self
            .ast
            .members(def)
            .filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field)
            .position(|m| m == f)
        else {
            return 0;
        };
        self.query_ensure_layout(def).and_then(|l| l.fields.get(i).copied()).unwrap_or(0)
    }

    /// Whether class definition `def` is standard-layout ([class.prop]/3).
    /// Kiln's definition bits do not track it yet (base classes and access
    /// are not supported), so this computes it from the members and bases.
    pub(crate) fn is_standard_layout(&self, def: DeclId) -> bool {
        let rec = self.ast.decls.record(def);
        if rec.is_some_and(|r| r.defn.contains(DefinitionBits::POLYMORPHIC)) {
            return false;
        }
        let mut bases_with_fields = 0;
        for b in self.ast.decls.bases(def, &self.ast.lists) {
            let Some(bd) = self.ast.types.as_record(b.ty).and_then(|r| self.ast.definition(r))
            else {
                return false;
            };
            if b.is_virtual || !self.is_standard_layout(bd) {
                return false;
            }
            if self.has_fields(bd) {
                bases_with_fields += 1;
            }
        }
        let mut access = None;
        for m in self.ast.members(def) {
            if self.ast.decls.get(m).kind() != DeclKind::Field {
                continue;
            }
            let a = self.ast.decls.get(m).misc().access();
            if access.is_some_and(|x| x != a) {
                return false;
            }
            access = Some(a);
            let mut t = self.ast.decls.get(m).ty().unwrap_or(QualType::INT);
            if self.ast.types.is_reference(t) {
                return false;
            }
            while let Some(e) =
                self.ast.types.is_array(t).then(|| self.ast.types.element(t)).flatten()
            {
                t = e;
            }
            if let Some(fd) = self.ast.types.as_record(t).and_then(|r| self.ast.definition(r))
                && fd != def
                && !self.is_standard_layout(fd)
            {
                return false;
            }
        }
        bases_with_fields + usize::from(access.is_some()) <= 1
    }

    /// Whether class definition `def` or one of its bases has a
    /// non-static data member.
    fn has_fields(&self, def: DeclId) -> bool {
        self.ast.members(def).any(|m| self.ast.decls.get(m).kind() == DeclKind::Field)
            || self.ast.decls.bases(def, &self.ast.lists).any(|b| {
                self.ast
                    .types
                    .as_record(b.ty)
                    .and_then(|r| self.ast.definition(r))
                    .is_some_and(|d| self.has_fields(d))
            })
    }

    /// `( T ) { ... }`, a GNU/C99 compound literal in C++ (clang's
    /// `BuildCompoundLiteralExpr`): a prvalue of the written type `T`
    /// holding the list-initialization of cv-unqualified `T`, done as if
    /// by a C-style cast at `lparen`. Hence a reference `T` cannot bind
    /// to the list and more than one element for a scalar is reported
    /// as a function-style cast's (a vector's list is its elements); a
    /// function type is an illegal initializer type. Class and array
    /// literals need temporary materialization; a namespace-scope literal
    /// needs a constant initializer ([`Self::check_constant_literal_init`])
    /// and a namespace-scope array literal (an lvalue in clang) is
    /// unsupported.
    pub fn act_on_compound_literal(&mut self, ty: QualType, l: &InitList, lparen: Loc) -> ExprId {
        let flat = Self::list_exprs(l);
        if self.is_error_type(ty) {
            return self.recover(ty, &flat, lparen);
        }
        if self.ast.types.is_function(ty) {
            // A function type cannot be list-initialized (clang's
            // `InitListChecker::CheckListElementTypes`), diagnosed at the
            // `{`; a dependent one waits for instantiation.
            if !self.is_dependent_type(ty) {
                let msg =
                    self.diag(DiagId::sema_illegal_initializer_type, l.lbrace).arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &flat, lparen);
            }
            let init = self.init_from_list_at(ty, l, Some(lparen));
            return self.builder().compound_literal(ty, init, lparen);
        }
        if self.is_dependent_type(ty) || self.init_list_type_dependent(l) {
            if self.func.is_none() && !self.check_dependent_literal_elems(l) {
                return self.recover(ty, &flat, lparen);
            }
            // Initialized at instantiation (clang's dependent
            // `InitializationSequence` keeps the list as written).
            let il = self.dependent_init_list(l);
            return self.builder().compound_literal(ty, il, lparen);
        }
        if self.ast.types.is_array(ty) {
            // C17 6.5.2.5p1: no variable length array type. clang folds
            // the bound when it can (`tryToFixVariablyModifiedVarType`:
            // `-Wgnu-folding-constant` at the `(`), else rejects it; at
            // file scope and in a function alike (WP-1512).
            let ty = if self.is_c()
                && self.ast.types.qflags(ty).contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED)
            {
                let Some(t) = self.fold_vla_dims(ty, 0) else {
                    self.error(DiagId::sema_typecheck_compound_literal_vla, lparen);
                    // An lvalue, as the literal: its decay is no temporary.
                    return self.builder().recovery(Some(ty), ValueCategory::LValue, &flat, lparen);
                };
                self.error(DiagId::sema_vla_folded_to_constant, lparen);
                t
            } else {
                ty
            };
            return self.array_compound_literal(ty, l, lparen, &flat);
        }
        if self.ast.types.is_reference(ty) {
            let to = self.non_reference(ty);
            let msg =
                self.diag(DiagId::sema_reference_bind_to_init_list, lparen).arg(self.ty_arg(to));
            self.emit(msg);
            return self.recover(ty, &flat, lparen);
        }
        if !self.require_complete(ty, lparen) {
            let msg =
                self.diag(DiagId::sema_typecheck_decl_incomplete_type, lparen).arg(self.ty_arg(ty));
            self.emit(self.incomplete_note(msg, ty));
            return self.recover(ty, &flat, lparen);
        }
        let class = self.ast.types.as_record(ty).is_some();
        if class && self.require_non_abstract_alloc(lparen, ty) {
            return self.recover(ty, &flat, lparen);
        }
        // A vector or `_Complex` literal takes a list of its elements (clang
        // `InitListChecker::CheckVectorType` / `CheckComplexType`). In C a
        // scalar literal's excess elements are only a warning
        // ([`Sema::excess_c`]).
        if l.items.len() > 1
            && !self.is_c()
            && !class
            && !self.is_vector_type(ty)
            && self.ast.types.as_complex(ty).is_none()
        {
            self.error(DiagId::sema_builtin_func_cast_more_than_one_arg, lparen);
            return self.recover(ty, &flat, lparen);
        }
        let to = conv::strip_cv(self, ty);
        // A class with constructors: [over.match.list] as for an explicit
        // cast, a `CXXTemporaryObjectExpr` (clang `CreateCStyleCast` with
        // `InitList`, entity `EK_CompoundLiteralInit`).
        let constructed = if class {
            self.list_construct(to, l, CtorStyle::DirectList, lparen, Some(l.rbrace))
        } else {
            None
        };
        let init = constructed.unwrap_or_else(|| self.init_from_list_at(to, l, Some(lparen)));
        if self.is_err_expr(init) {
            return self.recover(ty, &[init], lparen);
        }
        if self.func.is_none() && !self.check_constant_literal_init(ty, init, lparen, l.lbrace) {
            return self.recover(ty, &[init], lparen);
        }
        if self.is_c() {
            // C17 6.5.2.5p4-5: a literal of any type is an lvalue naming an
            // unnamed object, of static storage duration at file scope and
            // automatic (to the end of the enclosing block) otherwise; it is
            // no temporary.
            let e = if self.func.is_none() {
                let ctx = self.literal_object_ctx();
                self.builder().file_scope_compound_literal(ctx, ty, init, lparen).0
            } else {
                self.builder().c_compound_literal(ty, init, lparen)
            };
            self.builder().record_end_loc(e, l.rbrace);
            return e;
        }
        let e = self.builder().compound_literal(ty, init, lparen);
        self.builder().record_end_loc(e, l.rbrace);
        // A class literal is a temporary ([class.temporary]/4).
        if class && !self.list_element_bound(init, l) { self.maybe_bind_temporary(e) } else { e }
    }

    /// The context of a file-scope literal's object: the enclosing
    /// namespace (or translation unit).
    fn literal_object_ctx(&self) -> DeclId {
        let mut ctx = self.ctx;
        while !matches!(
            self.ast.decls.get(ctx).kind(),
            DeclKind::Namespace
                | DeclKind::TranslationUnit
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) && let Some(c) = self.ast.decls.get(ctx).ctx()
        {
            ctx = c;
        }
        ctx
    }

    /// An array compound literal: a prvalue of the written array type, its
    /// unknown bound deduced from the list ([dcl.init.aggr]/4; clang's
    /// `BuildCompoundLiteralExpr`).
    fn array_compound_literal(
        &mut self,
        ty: QualType,
        l: &InitList,
        lparen: Loc,
        flat: &[ExprId],
    ) -> ExprId {
        if !matches!(
            self.ast.types.canonical_view(ty),
            TypeView::ConstantArray(_) | TypeView::IncompleteArray(_)
        ) {
            // A variable length array in C++ (C folds or rejects its bound
            // first): it cannot be initialized, as a VLA variable cannot
            // (clang `FK_VariableLengthArrayHasInitializer` at the `(`).
            self.error(DiagId::sema_vla_no_init, lparen);
            return self.recover(ty, flat, lparen);
        }
        // clang's `isFileScope` literal: outside a function (at namespace
        // or class scope) an array literal is an lvalue naming an object
        // of static storage duration, an internal `.compoundliteral`
        // global (WP-466).
        let file_scope = self.func.is_none();
        let init = self.init_from_list_at(ty, l, Some(lparen));
        if self.is_err_expr(init) {
            return self.recover(ty, &[init], lparen);
        }
        // The list completes an array of unknown bound; the type as
        // written is kept beside it (spec/ast.md §5.11, WP-3589).
        let written = ty;
        let ty = if matches!(self.ast.types.canonical_view(ty), TypeView::IncompleteArray(_)) {
            self.ety(init)
        } else {
            ty
        };
        let e = if file_scope {
            if !self.check_constant_literal_init(ty, init, lparen, l.lbrace) {
                // An lvalue, as the literal: its decay is no temporary.
                return self.builder().recovery(Some(ty), ValueCategory::LValue, &[init], lparen);
            }
            // The object's context is the enclosing namespace.
            let ctx = self.literal_object_ctx();
            self.builder().file_scope_compound_literal(ctx, ty, init, lparen).0
        } else if self.is_c() {
            // C17 6.5.2.5p4: an lvalue of automatic storage duration.
            self.builder().c_compound_literal(ty, init, lparen)
        } else {
            self.builder().compound_literal(ty, init, lparen)
        };
        self.builder().set_compound_literal_written(e, written);
        // In C++ outside a file scope the literal is an array temporary: its
        // elements are destroyed with it ([class.temporary]/4). An lvalue
        // literal is an object of its own and not bound.
        self.maybe_bind_temporary(e)
    }

    /// clang's `CheckForConstantInitializer` for a namespace-scope
    /// compound literal (C99 6.5.2.5p3, [GNU]): the literal's
    /// initializer must be a constant initializer
    /// (`Expr::isConstantInitializer`). The culprit is the first
    /// element that does not fold, walking aggregate lists; a scalar
    /// or vector literal is itself the culprit, reported at its `{`.
    /// Reports and returns `false` on failure.
    fn check_constant_literal_init(
        &mut self,
        ty: QualType,
        init: ExprId,
        lparen: Loc,
        lbrace: Loc,
    ) -> bool {
        let aggregate = self.ast.types.is_array(ty) || self.ast.types.as_record(ty).is_some();
        let culprit = if aggregate && self.ast.exprs.get(init).kind() == ExprKind::InitListExpr {
            self.constant_init_culprit(init)
        } else if aggregate {
            // A constructor call begins at the type-id after the `(`.
            let at = match self.culprit_loc(init) {
                at if at == lparen => self.next_token_loc(lparen),
                at => at,
            };
            self.try_fold(init).is_none().then_some(at)
        } else if self.clang_compat >= 22 {
            // clang 22 looks into a scalar, vector or complex literal's
            // list for the element.
            self.constant_init_culprit(init)
        } else {
            self.try_fold(init).is_none().then_some(lbrace)
        };
        let Some(at) = culprit else { return true };
        self.error(DiagId::sema_init_element_not_constant, at);
        false
    }

    /// C23 6.7.11p4 (clang `CheckForConstantInitializer` of a variable
    /// in C): the initializer of an object with static or thread storage
    /// duration consists of constant expressions; the first element (an
    /// init list's, recursively) that does not fold is reported. C never
    /// initializes such an object dynamically (spec/codegen.md "Static
    /// initialization").
    pub(crate) fn check_c_static_init(&mut self, v: DeclId) {
        if !self.is_c() || !self.has_global_storage(v) {
            return;
        }
        let vn = *self.ast.decls.get(v);
        let Some(data) = self.ast.decls.var(v) else { return };
        // `__thread`'s initializer: `check_static_tls`; a C23 `constexpr`
        // object's: `check_constexpr_init`.
        if vn.has(kiln_ast::decl::DeclFlags::INVALID)
            || data.spec.tls() == kiln_ast::decl::TlsKind::Static
            || data.spec.is_constexpr()
        {
            return;
        }
        let Some(init) = data.init else { return };
        if self.has_errors_in(init) {
            return;
        }
        if let Some(at) = self.c_static_culprit(init) {
            self.error(DiagId::sema_init_element_not_constant, at);
        }
    }

    /// [`Self::constant_init_culprit`] of a C static initializer.
    fn c_static_culprit(&mut self, e: ExprId) -> Option<Loc> {
        match self.ast.exprs.get(e).kind() {
            ExprKind::InitListExpr => {
                let elems: Vec<ExprId> =
                    self.ast.lists.iter(self.ast.exprs.init_list_inits(e)).collect();
                elems.into_iter().find_map(|x| self.c_static_culprit(x))
            }
            ExprKind::ImplicitValueInitExpr => None,
            _ => (!self.folds_as_static_init(e)).then(|| self.element_culprit_loc(e)),
        }
    }

    /// The location of the first element of `e` that is not a constant
    /// (an init list's elements recursively, else `e` itself).
    fn constant_init_culprit(&mut self, e: ExprId) -> Option<Loc> {
        if self.ast.exprs.get(e).kind() == ExprKind::InitListExpr {
            let elems: Vec<ExprId> =
                self.ast.lists.iter(self.ast.exprs.init_list_inits(e)).collect();
            return elems.into_iter().find_map(|x| self.constant_init_culprit(x));
        }
        if self.ast.exprs.get(e).kind() == ExprKind::ImplicitValueInitExpr {
            return None;
        }
        self.try_fold(e).is_none().then(|| self.element_culprit_loc(e))
    }

    /// Where a non-constant element is reported: clang 22 names the
    /// element itself at its `getExprLoc` (an operator, else where it
    /// begins, an implicit conversion included); clang 19 looks through
    /// parentheses and no-op casts first ([`Self::culprit_loc`]).
    fn element_culprit_loc(&self, e: ExprId) -> Loc {
        if self.clang_compat >= 22 { self.expr_loc(e) } else { self.culprit_loc(e) }
    }

    /// clang 22 also checks a namespace-scope literal of dependent type
    /// when its written elements are not dependent, at the template
    /// definition: the first element that does not fold is reported and
    /// the literal is invalid, so instantiation does not report it again.
    /// Clang 19 waits for instantiation. Returns `false` on failure.
    fn check_dependent_literal_elems(&mut self, l: &InitList) -> bool {
        if self.clang_compat < 22 || self.init_list_value_dependent(l) {
            return true;
        }
        let Some(at) = self.list_culprit(l) else { return true };
        self.error(DiagId::sema_init_element_not_constant, at);
        false
    }

    /// The first written element of `l` (nested lists included) that
    /// does not fold.
    fn list_culprit(&mut self, l: &InitList) -> Option<Loc> {
        l.items.iter().find_map(|it| match &it.value {
            InitValue::Expr(e) => self.try_fold(*e).is_none().then(|| self.expr_loc(*e)),
            InitValue::List(n) => self.list_culprit(n),
        })
    }

    /// Whether a written element or designator of `l` is value-dependent.
    fn init_list_value_dependent(&self, l: &InitList) -> bool {
        l.items.iter().any(|it| {
            it.designator.iter().any(|d| match *d {
                Designator::Index(e, _) => self.expr_is_value_dependent(e),
                Designator::Range(a, b, _, _) => {
                    self.expr_is_value_dependent(a) || self.expr_is_value_dependent(b)
                }
                Designator::Field(..) => false,
            }) || match &it.value {
                InitValue::Expr(e) => self.expr_is_value_dependent(*e),
                InitValue::List(n) => self.init_list_value_dependent(n),
            }
        })
    }

    /// clang's `getExprLoc` of a culprit: the operator of a binary or
    /// member expression (kiln's node location), else its first token.
    pub(crate) fn culprit_loc(&self, mut e: ExprId) -> Loc {
        while self.ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr {
            e = self.ast.exprs.operand(e);
        }
        match self.ast.exprs.get(e).kind() {
            ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator | ExprKind::MemberExpr => {
                self.ast.exprs.get(e).loc()
            }
            _ => self.begin_loc(e),
        }
    }
}
