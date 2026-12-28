//! The stack of expression evaluation contexts ([expr.context]/1,
//! [expr.const]/22; clang's `ExprEvalContexts`; spec/sema.md §5.1
//! "Evaluation contexts").
//!
//! Every construct whose operand is evaluated differently from what
//! encloses it pushes one entry and pops it at its end; so does every
//! instantiation, lambda body and implicit definition, whose expressions
//! are not part of the expression that required them. An empty stack is
//! a potentially evaluated context.

use crate::Sema;
use crate::templ::DefaultArgMark;

/// The kind of one evaluation context (clang's
/// `ExpressionEvaluationContext`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EvalCtxKind {
    /// An ordinary expression, evaluated when control reaches it.
    PotentiallyEvaluated,
    /// A manifestly constant-evaluated expression ([expr.const]/22).
    ConstantEvaluated,
    /// An unevaluated operand ([expr.context]/1).
    Unevaluated,
    /// Verify-only aggregate initialization in a discarded statement.
    /// Its trial is unevaluated, but a default initializer it instantiates
    /// belongs to the actual use in the statement.
    DiscardedTrial,
    /// A constraint-expression where written, before satisfaction.
    Constraint,
    /// The elements of a braced-init-list in an unevaluated operand: not
    /// evaluated, but potentially constant evaluated, as the narrowing
    /// check of the list may need their values ([expr.const]/21).
    UnevaluatedList,
    /// The initializer of a declaration in an unevaluated operand,
    /// evaluated.
    Initializer,
    /// A default argument or default member initializer there: evaluated
    /// where it is used, so a use of a function or variable that is not
    /// needed for constant evaluation waits for that
    /// ([`Sema::defer_default_use`]).
    UnusedInitializer,
    /// An array bound written in an unevaluated operand or in a
    /// declaration there: as [`Self::ConstantEvaluated`].
    OperandBound,
}

/// One entry of [`EvalStack`], with what the enclosing entries add to it.
#[derive(Clone, Copy, Debug)]
struct EvalCtx {
    kind: EvalCtxKind,
    /// The unevaluated operands around the expression, up to the
    /// innermost context that is evaluated whatever encloses it.
    unevaluated: u32,
    /// The constant-evaluated contexts around the expression, up to the
    /// innermost body.
    constant: u32,
    /// The innermost of those contexts is a template-argument.
    template_arg: bool,
}

/// The height of the stack before an entry, which leaving it restores.
#[derive(Clone, Copy, Debug)]
#[must_use = "the context stays open until its mark is given back"]
pub struct EvalMark(usize);

/// [`Sema`]'s evaluation contexts, innermost last. The base, a
/// potentially evaluated context, has no entry.
#[derive(Debug, Default)]
pub(crate) struct EvalStack(Vec<EvalCtx>);

impl EvalStack {
    /// Whether only the base is left (a snapshot is taken only then).
    pub(crate) const fn at_base(&self) -> bool {
        self.0.is_empty()
    }

    fn top(&self) -> EvalCtx {
        self.0.last().copied().unwrap_or(EvalCtx {
            kind: EvalCtxKind::PotentiallyEvaluated,
            unevaluated: 0,
            constant: 0,
            template_arg: false,
        })
    }

    fn push(&mut self, c: EvalCtx) -> EvalMark {
        let mark = EvalMark(self.0.len());
        self.0.push(c);
        mark
    }

    /// Pops the innermost entry, of kind `kind`.
    fn pop(&mut self, kind: EvalCtxKind) {
        let top = self.0.pop();
        debug_assert_eq!(top.map(|c| c.kind), Some(kind), "unbalanced evaluation contexts");
    }
}

impl Sema<'_, '_> {
    /// Enters an unevaluated operand.
    pub(crate) fn push_unevaluated(&mut self) {
        let t = self.eval_ctxs.top();
        let _ = self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::Unevaluated,
            unevaluated: t.unevaluated + 1,
            ..t
        });
    }

    /// Leaves a context entered with [`Sema::push_unevaluated`].
    pub(crate) fn pop_unevaluated(&mut self) {
        self.eval_ctxs.pop(EvalCtxKind::Unevaluated);
    }

    /// The artificial unevaluated operand of a parenthesized aggregate
    /// cast must not hide the discarded statement from a default member
    /// initializer. Its first instantiation survives the trial (WP-5852).
    pub(crate) fn in_aggregate_trial<R>(&mut self, check: impl FnOnce(&mut Self) -> R) -> R {
        let kind = if self.default_use_discarded() {
            EvalCtxKind::DiscardedTrial
        } else {
            EvalCtxKind::Unevaluated
        };
        let t = self.eval_ctxs.top();
        let _ = self.eval_ctxs.push(EvalCtx { kind, unevaluated: t.unevaluated + 1, ..t });
        self.push_cleanups();
        let result = check(self);
        self.eval_ctxs.pop(kind);
        self.pop_cleanups();
        result
    }

    pub(crate) fn in_discarded_trial(&self) -> bool {
        self.eval_ctxs.top().kind == EvalCtxKind::DiscardedTrial
    }

    /// Enters the elements of a braced-init-list. Only one written
    /// directly in an unevaluated operand (or in another list there) has a
    /// context of its own: elsewhere the elements are evaluated as what
    /// encloses the list is, and before C++11 there is no such list
    /// (clang's `EnterExpressionEvaluationContext::InitList`). An element
    /// is as many unevaluated operands deep as its list.
    pub fn enter_init_list(&mut self) -> Option<EvalMark> {
        let t = self.eval_ctxs.top();
        let unevaluated = matches!(
            t.kind,
            EvalCtxKind::Unevaluated
                | EvalCtxKind::DiscardedTrial
                | EvalCtxKind::Constraint
                | EvalCtxKind::UnevaluatedList
        );
        (unevaluated && !self.is_c() && self.std >= kiln_lex::Std::Cxx11)
            .then(|| self.eval_ctxs.push(EvalCtx { kind: EvalCtxKind::UnevaluatedList, ..t }))
    }

    /// Whether the innermost context is a braced-init-list in an unevaluated
    /// operand.
    pub(crate) fn in_unevaluated_list(&self) -> bool {
        self.eval_ctxs.top().kind == EvalCtxKind::UnevaluatedList
    }

    /// Leaves a context entered with [`Sema::enter_init_list`].
    pub fn exit_init_list(&mut self, mark: Option<EvalMark>) {
        if let Some(mark) = mark {
            self.pop_eval_context(mark);
        }
    }

    /// Enters a constraint-expression where it is written: an unevaluated
    /// operand ([temp.pre]/9, [temp.concept]/6) of which nothing but the
    /// elements of a braced-init-list is needed before its satisfaction is
    /// decided. Its immediate invocations are part of the constant
    /// expression it then is ([expr.const]/22).
    pub(crate) fn push_constraint(&mut self) {
        let t = self.eval_ctxs.top();
        let _ = self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::Constraint,
            unevaluated: t.unevaluated + 1,
            constant: t.constant + 1,
            template_arg: false,
        });
    }

    pub(crate) fn pop_constraint(&mut self) {
        self.eval_ctxs.pop(EvalCtxKind::Constraint);
    }

    /// Directly in a constraint, outside any nested constant-expression or body.
    pub(crate) fn in_requires_clause(&self) -> bool {
        self.eval_ctxs.top().kind == EvalCtxKind::Constraint
    }

    /// Enters a constant-evaluated context whose names stay unevaluated
    /// inside an unevaluated operand: a nested requirement whose
    /// satisfaction is being decided ([expr.prim.req.nested]/2), or a
    /// value read without naming it in the source.
    pub(crate) fn push_constant_evaluated(&mut self) {
        let t = self.eval_ctxs.top();
        let _ = self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::ConstantEvaluated,
            constant: t.constant + 1,
            template_arg: false,
            ..t
        });
    }

    /// Leaves a context entered with [`Sema::push_constant_evaluated`].
    pub(crate) fn pop_constant_evaluated(&mut self) {
        self.eval_ctxs.pop(EvalCtxKind::ConstantEvaluated);
    }

    /// Enters a constant-expression, evaluated even inside an unevaluated
    /// operand; `template_arg` for a template-argument.
    pub(crate) fn push_constant_expression(&mut self, template_arg: bool) -> EvalMark {
        let constant = self.eval_ctxs.top().constant + 1;
        self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::ConstantEvaluated,
            unevaluated: 0,
            constant,
            template_arg,
        })
    }

    /// Enters a potentially evaluated context that is still inside the
    /// constant-evaluated contexts around it.
    pub(crate) fn push_evaluated(&mut self) -> EvalMark {
        let t = self.eval_ctxs.top();
        self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::PotentiallyEvaluated,
            unevaluated: 0,
            ..t
        })
    }

    /// Enters a body: a lambda's, an implicit definition's or an
    /// instantiation's. Nothing around it reaches in.
    pub(crate) fn push_body_context(&mut self) -> EvalMark {
        self.eval_ctxs.push(EvalCtx {
            kind: EvalCtxKind::PotentiallyEvaluated,
            unevaluated: 0,
            constant: 0,
            template_arg: false,
        })
    }

    /// Enters the initializer of a declaration, with its conversions: a
    /// full-expression ([intro.execution]/5) that is evaluated even where
    /// the declaration is in an unevaluated operand
    /// (`sizeof(({ constexpr int n = v<int>; n; }))`; clang's
    /// `ActOnCXXEnterDeclInitializer`, C++ only).
    pub fn enter_declaration_initializer(&mut self) -> Option<EvalMark> {
        (self.in_operand_declaration() && !self.is_c())
            .then(|| self.push_initializer(EvalCtxKind::Initializer))
    }

    /// Enters a default argument or default member initializer that is
    /// declared in an unevaluated operand: it is evaluated only where it is
    /// used (clang's `PotentiallyEvaluatedIfUsed`).
    pub(crate) fn enter_default_arg(&mut self) -> Option<EvalMark> {
        (self.in_operand_declaration() && !self.is_c())
            .then(|| self.push_initializer(EvalCtxKind::UnusedInitializer))
    }

    /// Whether a declaration here is in an unevaluated operand, not in a
    /// lambda body there: a closure can be called outside the operand.
    fn in_operand_declaration(&self) -> bool {
        let t = self.eval_ctxs.top();
        t.unevaluated > 0
            || matches!(t.kind, EvalCtxKind::Initializer | EvalCtxKind::UnusedInitializer)
    }

    /// Enters an array bound, a constant-expression
    /// ([`Sema::enter_constant_expression`]).
    pub(crate) fn push_array_bound(&mut self) -> EvalMark {
        let kind = if self.in_operand_declaration() {
            EvalCtxKind::OperandBound
        } else {
            EvalCtxKind::ConstantEvaluated
        };
        let constant = self.eval_ctxs.top().constant + 1;
        self.eval_ctxs.push(EvalCtx { kind, unevaluated: 0, constant, template_arg: false })
    }

    fn push_initializer(&mut self, kind: EvalCtxKind) -> EvalMark {
        self.eval_ctxs.push(EvalCtx { kind, unevaluated: 0, constant: 0, template_arg: false })
    }

    /// Whether a variable named here is not odr-used by the declaration in an
    /// unevaluated operand that names it, although the expression is
    /// evaluated: in a template definition ([temp.res.general]/6; clang's
    /// `OdrUseContext::Dependent`), as the instantiation names it again, or
    /// in a default argument, whose use does. The bound of an array declared
    /// there need not be constant before the instantiation either.
    pub(crate) fn var_use_waits(&self) -> bool {
        match self.eval_ctxs.top().kind {
            EvalCtxKind::Initializer | EvalCtxKind::OperandBound => self.in_template(),
            EvalCtxKind::UnusedInitializer => true,
            _ => false,
        }
    }

    /// Begins a default argument that is substituted, if it is in an
    /// unevaluated operand ([`Sema::begin_default_arg_uses`]).
    pub(crate) fn begin_operand_default_arg(&mut self) -> Option<DefaultArgMark> {
        self.in_operand_declaration().then(|| self.begin_default_arg_uses())
    }

    /// Leaves a context entered with
    /// [`Sema::enter_declaration_initializer`] or
    /// [`Sema::enter_default_arg`].
    pub fn exit_declaration_initializer(&mut self, mark: Option<EvalMark>) {
        if let Some(mark) = mark {
            self.pop_eval_context(mark);
        }
    }

    /// Leaves the context that returned `mark`, and any its operand left
    /// open after an error.
    pub(crate) fn pop_eval_context(&mut self, mark: EvalMark) {
        self.eval_ctxs.0.truncate(mark.0);
    }

    /// Whether the expression being built is in an unevaluated operand.
    pub(crate) fn in_unevaluated(&self) -> bool {
        self.eval_ctxs.top().unevaluated > 0
    }

    /// Whether the expression being built is potentially constant
    /// evaluated ([expr.const]/21; clang's
    /// `isPotentiallyConstantEvaluatedContext`): the innermost context
    /// alone decides, so a constant-expression in an unevaluated operand
    /// is, and an unevaluated operand in a constant-expression is not.
    pub(crate) fn in_potentially_constant_evaluated(&self) -> bool {
        !matches!(
            self.eval_ctxs.top().kind,
            EvalCtxKind::Unevaluated | EvalCtxKind::DiscardedTrial | EvalCtxKind::Constraint
        )
    }

    /// Whether the expression being built is in an unevaluated operand but
    /// potentially constant evaluated (an element of a braced-init-list
    /// there, a constraint whose satisfaction is being decided): nothing it
    /// names is odr-used, but a constexpr function or a variable usable in
    /// constant expressions is needed for constant evaluation.
    pub(crate) fn in_unevaluated_constant(&self) -> bool {
        self.in_unevaluated() && self.in_potentially_constant_evaluated()
    }

    /// Whether the innermost context is a constant-expression.
    pub(crate) fn in_constant_expression(&self) -> bool {
        matches!(
            self.eval_ctxs.top().kind,
            EvalCtxKind::ConstantEvaluated | EvalCtxKind::OperandBound
        )
    }

    /// Whether the expression being built is directly in the operand of
    /// the innermost `decltype` or `noexcept`, `depth` unevaluated operands
    /// deep, and not in a braced-init-list there.
    pub(crate) fn directly_in_operand(&self, depth: u32) -> bool {
        self.unevaluated_depth() == depth && !self.in_unevaluated_constant()
    }

    /// The unevaluated operands around the expression being built.
    pub(crate) fn unevaluated_depth(&self) -> u32 {
        self.eval_ctxs.top().unevaluated
    }

    /// Whether the expression being built is in a constant-evaluated
    /// context, whatever is nested in it.
    pub(crate) fn in_constant_evaluated(&self) -> bool {
        self.eval_ctxs.top().constant > 0
    }

    /// Whether the expression being built is directly in a
    /// template-argument: not in a constant-expression, lambda body or
    /// other nested context inside it.
    pub(crate) fn in_template_argument(&self) -> bool {
        self.eval_ctxs.top().template_arg
    }
}
