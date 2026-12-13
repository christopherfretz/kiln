//! Immediate functions and immediate invocations ([expr.const]/16-19,
//! P2564; spec/sema.md §5.10).
//!
//! A call to an immediate function outside an immediate function context
//! is wrapped in a `ConstantExpr` when it is built (clang's
//! `CheckForImmediateInvocation`) and recorded as a candidate; a
//! `DeclRefExpr` naming one is recorded as a reference. At the end of the
//! full-expression ([`Sema::finish_immediate_invocations`]) the outermost
//! candidates are evaluated by the Oven (`EvalKind::Consteval`), nested
//! ones lose their wrapper, and a reference outside every candidate takes
//! the function's address. In an immediate-escalating function a failure
//! makes the function immediate instead of being an error.

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted, FnSpec, VarEvalState};
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::templates::SpecKind;
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_oven::{EvalContext, EvalFailure, EvalKind};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::class::CleanupState;

/// Why an escalated function is immediate (clang's
/// `DiagnoseImmediateEscalatingReason`).
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct Escalation {
    /// The call or the reference in its body.
    loc: Loc,
    /// The immediate function called or named.
    callee: DeclId,
    /// A call that is not a constant expression (else the address).
    call: bool,
    /// The member whose initializer holds the call (a constructor's
    /// default member initializer or mem-initializer; `loc` is the
    /// constructor).
    default_init: Option<DeclId>,
    /// `default_init` is a written mem-initializer ("the initializer of").
    written: bool,
    /// An immediate-escalating expression whose consteval-only value has
    /// this type (`^^x`; `callee` is then the escalated function itself).
    consteval_only: Option<QualType>,
}

/// A use of a default argument or default member initializer whose
/// immediate invocations are checked at the end of the full-expression
/// ([expr.const]/16, P2564: they are evaluated where used).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DefaultUse {
    /// The `CXXDefaultArgExpr` or `CXXDefaultInitExpr`.
    expr: ExprId,
    /// The parameter or field.
    decl: DeclId,
    /// Where it is used ("in the default initializer of").
    loc: Loc,
}

/// The per-full-expression state, saved and cleared where a nested
/// function body or full-expression begins (lambda bodies, statement
/// expressions, implicit definitions, instantiations).
#[derive(Debug, Default)]
pub(crate) struct ImmPending {
    /// The `ConstantExpr` wrappers of the immediate invocations built,
    /// with the function each calls.
    candidates: Vec<(ExprId, DeclId)>,
    /// `DeclRefExpr`s naming an immediate function, not (yet) known to
    /// be the callee of an immediate invocation.
    refs: Vec<ExprId>,
    /// Subset of [`ImmPending::refs`] that are shared pattern nodes from
    /// [`Sema::mark_shared_expr_referenced`]: escalating an instantiation
    /// on one must not set `ExprFlags::IMMEDIATE_ESCALATING` on the shared
    /// pattern node so later instantiations see the same unflagged pattern.
    shared_refs: Vec<ExprId>,
    /// Depth of manifestly constant-evaluated contexts ([expr.const]/22)
    /// entered by the parser.
    const_eval: u32,
    /// The [`ImmPending::const_eval`] depth of the innermost
    /// template-argument being parsed, 0 outside one (clang's
    /// `EK_TemplateArgument` context; [`Sema::in_template_argument`]).
    template_arg: u32,
    /// The variable whose initializer the next full-expression is.
    var_init: Option<DeclId>,
    /// Its failed invocations are reported after its constant
    /// initialization is checked ([`Sema::report_deferred_immediates`]).
    var_defer: bool,
    /// The `constexpr` or `constinit` variable whose instantiated
    /// initializer is being substituted: its shared failed invocations
    /// ([`Sema::recheck_shared_invocation`]) wait for its check, as
    /// [`ImmPending::var_defer`]'s do.
    shared_var: Option<DeclId>,
    /// The next full-expression is a default argument or default member
    /// initializer: its invocations are not checked here.
    default_init: bool,
    /// The default arguments and default member initializers used.
    default_uses: Vec<DefaultUse>,
    /// The next full-expression is the mem-initializer of this member,
    /// written or not (an escalation names it, at the constructor, as
    /// clang's `DiagnoseImmediateEscalatingReason` does).
    member_init: Option<(DeclId, bool)>,
    /// The results of the immediate invocations evaluated as the
    /// expression is built, by a check of its operator
    /// ([`Sema::prefold_immediate`]): read by the end of the
    /// full-expression instead of evaluating them again (WP-1171).
    prefolded: Vec<(ExprId, Result<ConstValueId, EvalFailure>)>,
}

/// [`Sema`]'s immediate-invocation state.
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct ImmState {
    /// Not in a snapshot: transient, empty at a snapshot point (`Sema::snapshot_ready`).
    #[snap(skip)]
    pending: ImmPending,
    /// The escalated functions and why.
    reasons: FxHashMap<DeclId, Escalation>,
    /// The failed immediate invocations of a `constexpr` or `constinit`
    /// variable's initializer, with the variable and the callee, to be
    /// reported after the variable's check; `true` for one of a
    /// template definition reported again ([`Sema::recheck_shared_invocation`]).
    after_var: Vec<(DeclId, ExprId, DeclId, bool)>,
    /// The results of the outermost immediate invocations of a
    /// full-expression evaluated before its trial folds
    /// ([`Sema::evaluate_immediates_early`]), consumed by
    /// [`Sema::finish_immediate_invocations`] (WP-1129).
    /// Not in a snapshot: transient, empty at a snapshot point (`Sema::snapshot_ready`).
    #[snap(skip)]
    early: Vec<(ExprId, Result<ConstValueId, EvalFailure>)>,
    /// The scalar prvalue calls of those that succeeded, with their
    /// values: a trial fold that strips the wrapper (`strip_impcast`)
    /// reads the value instead of evaluating the call
    /// ([`Sema::early_immediate_value`]).
    early_values: FxHashMap<ExprId, ConstValueId>,
    /// The immediate invocations of a template evaluated so far whose
    /// value depended on the evaluation point (the Oven marked the
    /// evaluation impure): never stored, so each instantiation evaluates
    /// its own (WP-1482). Consumed by
    /// [`Sema::finish_immediate_invocations`].
    #[snap(skip)]
    point_dependent: Vec<ExprId>,
    /// The default arguments and default member initializers used by
    /// that full-expression outside its immediate invocations, checked
    /// there already (`None`) or, in an immediate-escalating function,
    /// with the results of their immediate invocations in
    /// [`Sema::default_invocations`] order up to the first failure
    /// (WP-1171): consumed by [`Sema::finish_immediate_invocations`].
    /// Not in a snapshot: transient, empty at a snapshot point (`Sema::snapshot_ready`).
    #[snap(skip)]
    early_defaults: Vec<(ExprId, Option<DefaultResults>)>,
    /// Where each default argument or default member initializer whose
    /// consteval-only leaf is being checked is used: it has no first token
    /// of its own, so it is reported there (clang
    /// `CXXDefaultArgExpr::getUsedLocation`).
    pub(crate) default_use_locs: FxHashMap<ExprId, Loc>,
    /// Where each default argument or default member initializer used
    /// inside another default argument or initializer is used (its use
    /// has no location of its own): its immediate invocations are
    /// evaluated, and reported there, at each use of the enclosing one
    /// (CWG 2631; [`Sema::default_invocations`]).
    nested_use_locs: FxHashMap<ExprId, Loc>,
    /// The failed immediate invocations whose evaluation called the
    /// host-call handler, with the failure: a later check of the same
    /// invocation, or of the initializer of the variable it was deferred
    /// for, reuses the failure instead of calling the handler again
    /// (spec/host-calls.md §5). Empty without a handler.
    #[snap(skip)]
    host_failed: Vec<(ExprId, EvalFailure)>,
    /// The last [`Sema::eval_immediate_at`] was independent of the
    /// evaluation point.
    #[snap(skip)]
    last_pure: bool,
    /// Calls built in a template pattern while inside an immediate function
    /// context or manifestly constant-evaluated operand (`const_eval > 0`,
    /// `immediate > 0`, or a `consteval` function body). Consulted by
    /// [`Sema::mark_shared_expr_referenced`] so shared pattern calls from
    /// such contexts are not rechecked as standalone immediate invocations.
    pattern_const_eval_calls: FxHashSet<ExprId>,
}

/// Snapshot of [`ImmState`] expression-holding extents for scratch expression
/// rollback (WP-5207).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImmExprMark {
    candidates: usize,
    refs: usize,
    shared_refs: usize,
    default_uses: usize,
    prefolded: usize,
    after_var: usize,
    early: usize,
    early_values: usize,
    point_dependent: usize,
    early_defaults: usize,
    default_use_locs: usize,
    nested_use_locs: usize,
    host_failed: usize,
    pattern_const_eval_calls: usize,
}

impl ImmState {
    pub(crate) fn expr_mark(&self) -> ImmExprMark {
        ImmExprMark {
            candidates: self.pending.candidates.len(),
            refs: self.pending.refs.len(),
            shared_refs: self.pending.shared_refs.len(),
            default_uses: self.pending.default_uses.len(),
            prefolded: self.pending.prefolded.len(),
            after_var: self.after_var.len(),
            early: self.early.len(),
            early_values: self.early_values.len(),
            point_dependent: self.point_dependent.len(),
            early_defaults: self.early_defaults.len(),
            default_use_locs: self.default_use_locs.len(),
            nested_use_locs: self.nested_use_locs.len(),
            host_failed: self.host_failed.len(),
            pattern_const_eval_calls: self.pattern_const_eval_calls.len(),
        }
    }

    pub(crate) fn unchanged_since(&self, mark: &ImmExprMark) -> bool {
        self.pending.candidates.len() == mark.candidates
            && self.pending.refs.len() == mark.refs
            && self.pending.shared_refs.len() == mark.shared_refs
            && self.pending.default_uses.len() == mark.default_uses
            && self.pending.prefolded.len() == mark.prefolded
            && self.after_var.len() == mark.after_var
            && self.early.len() == mark.early
            && self.early_values.len() == mark.early_values
            && self.point_dependent.len() == mark.point_dependent
            && self.early_defaults.len() == mark.early_defaults
            && self.default_use_locs.len() == mark.default_use_locs
            && self.nested_use_locs.len() == mark.nested_use_locs
            && self.host_failed.len() == mark.host_failed
            && self.pattern_const_eval_calls.len() == mark.pattern_const_eval_calls
    }

    /// Asserts no field of [`ImmState`] or [`ImmPending`] retains a
    /// rolled-back [`ExprId`] above `limit` (WP-5207). Exhaustive over every
    /// field.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            pending,
            reasons: _,
            after_var,
            early,
            early_values,
            point_dependent,
            early_defaults,
            default_use_locs,
            nested_use_locs,
            host_failed,
            last_pure: _,
            pattern_const_eval_calls,
        } = self;
        let ImmPending {
            candidates,
            refs,
            shared_refs,
            const_eval: _,
            template_arg: _,
            var_init: _,
            var_defer: _,
            shared_var: _,
            default_init: _,
            default_uses,
            member_init: _,
            prefolded,
        } = pending;
        for &(e, _) in candidates {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmPending::candidates");
        }
        for &e in refs {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmPending::refs");
        }
        for &e in shared_refs {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmPending::shared_refs");
        }
        for u in default_uses {
            assert!(
                u.expr.index() <= limit,
                "dangling ExprId {:?} in ImmPending::default_uses",
                u.expr
            );
        }
        for (e, _) in prefolded {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmPending::prefolded");
        }
        for &(_, e, _, _) in after_var {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::after_var");
        }
        for (e, _) in early {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::early");
        }
        for &e in early_values.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::early_values");
        }
        for &e in point_dependent {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::point_dependent");
        }
        for (e, res) in early_defaults {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::early_defaults");
            if let Some(v) = res {
                for (c, _) in v {
                    assert!(
                        c.index() <= limit,
                        "dangling ExprId {c:?} in ImmState::early_defaults"
                    );
                }
            }
        }
        for &e in default_use_locs.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::default_use_locs");
        }
        for &e in nested_use_locs.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::nested_use_locs");
        }
        for (e, _) in host_failed {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in ImmState::host_failed");
        }
        for &e in pattern_const_eval_calls {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} in ImmState::pattern_const_eval_calls"
            );
        }
    }
}

/// The results of the immediate invocations of a default argument or
/// default member initializer at a use ([`ImmState::early_defaults`]).
type DefaultResults = Vec<(ExprId, Result<ConstValueId, EvalFailure>)>;

/// An immediate invocation evaluated at a use of a default argument or
/// default member initializer ([`Sema::default_invocations`]).
#[derive(Clone, Copy, Debug)]
struct DefaultInv {
    /// The `ConstantExpr`.
    c: ExprId,
    /// The parameter or field whose default argument or initializer
    /// holds it (the use's own, or one that it uses).
    owner: DeclId,
    /// The use of `owner` inside the use's default argument or
    /// initializer that holds it (`None`: the use's own).
    via: Option<ExprId>,
}

/// The pending state of an enclosing full-expression set aside by
/// [`Sema::set_aside_outer_immediates`].
#[derive(Debug, Default)]
pub(crate) struct OuterImm {
    candidates: Vec<(ExprId, DeclId)>,
    refs: Vec<ExprId>,
    shared_refs: Vec<ExprId>,
    default_uses: Vec<DefaultUse>,
    prefolded: Vec<(ExprId, Result<ConstValueId, EvalFailure>)>,
}

/// The pending state taken by [`Sema::take_immediate_state`].
#[derive(Debug, Default)]
pub(crate) struct SavedImm {
    pending: ImmPending,
    immediate: Option<u32>,
}

/// How a function interacts with P2564 immediate escalation ([expr.const]/18-20).
#[derive(Clone, Copy, PartialEq, Eq)]
enum EscClass {
    /// Not immediate-escalating: a non-constant immediate invocation in the
    /// body is an error ([expr.const]/19).
    No,
    /// Immediate-escalating: a non-constant immediate invocation promotes the
    /// function to an immediate function ([expr.const]/20.3).
    Promote,
    /// Non-`constexpr` comparison operator defaulted after its first
    /// declaration: accepts a non-constant immediate invocation in its
    /// synthesized body and records the reason (for used-before-defined
    /// diagnostics), without promoting the function to an immediate function,
    /// matching clang 19 and 22.
    Tolerate,
}

impl Sema<'_, '_> {
    /// Whether `f` is an immediate function: `consteval`, or escalated
    /// ([expr.const]/20).
    pub(crate) fn is_immediate_fn(&self, f: DeclId) -> bool {
        self.ast.decls.function(f).is_some_and(|x| {
            x.spec.constexpr_kind() == ConstexprKind::Consteval || x.spec.escalated()
        })
    }

    /// How `f` interacts with P2564 immediate escalation ([expr.const]/18-20).
    ///
    /// 1. `consteval` -> `No`.
    /// 2. Lambda call operator -> `Promote` ([expr.const]/18.1).
    /// 3. Defaulted comparison operator (`is_defaulted_cmp`): `constexpr` or
    ///    defaulted on its first declaration -> `Promote`; otherwise (non-`constexpr`
    ///    and defaulted after its first declaration, including instantiated
    ///    out-of-line defaulted comparisons) -> `Tolerate`.
    /// 4. Defaulted special member (`spec.defaulted() != Defaulted::No`: implicit,
    ///    in-class `= default`, or non-template out-of-line `= default`) ->
    ///    `Promote` ([expr.const]/18.2).
    /// 5. `constexpr` and templated -> `Promote` ([expr.const]/18.3).
    /// 6. Anything else (including an instantiated non-`constexpr` out-of-line
    ///    defaulted special member of a class template) -> `No`.
    fn escalation_class(&self, f: DeclId) -> EscClass {
        let Some(x) = self.ast.decls.function(f) else { return EscClass::No };
        if x.spec.constexpr_kind() == ConstexprKind::Consteval {
            return EscClass::No;
        }
        if self.is_lambda_call_op(f) {
            return EscClass::Promote;
        }
        if self.is_defaulted_cmp(f) {
            return if x.spec.constexpr_kind() == ConstexprKind::Constexpr
                || self.fn_spec(self.ast.first(f)).defaulted() != Defaulted::No
            {
                EscClass::Promote
            } else {
                EscClass::Tolerate
            };
        }
        if x.spec.defaulted() != Defaulted::No {
            return EscClass::Promote;
        }
        if x.spec.constexpr_kind() == ConstexprKind::Constexpr
            && (self.ast.spec_info(f).is_some_and(|(_, s)| {
                matches!(
                    s.kind,
                    SpecKind::ImplicitInstantiation
                        | SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                )
            }) || self.ast.member_spec_info(f).is_some()
                || self.ast.templates.instantiated_from_map(f).is_some()
                // A function template being defined (its pattern); not
                // a member of a class template's pattern (clang's
                // `TK_NonTemplate`), whose instantiations escalate.
                || self.ast.described_template(self.ast.first(f)).is_some())
        {
            return EscClass::Promote;
        }
        EscClass::No
    }

    /// Whether `f` is an immediate-escalating function ([expr.const]/18):
    /// `Promote` or `Tolerate` per [`Sema::escalation_class`].
    pub(crate) fn is_immediate_escalating(&self, f: DeclId) -> bool {
        self.escalation_class(f) != EscClass::No
    }

    /// Whether the expression being built is in an immediate function
    /// context ([expr.const]/16), or otherwise exempt from the checks
    /// here: unevaluated, or in a manifestly constant-evaluated
    /// expression. A template definition is checked like clang does: its
    /// non-dependent invocations now (an instantiation shares them),
    /// the dependent ones at instantiation.
    pub(crate) fn immediate_exempt(&self) -> bool {
        self.unevaluated > 0
            || self.immediate > 0
            || self.imm.pending.const_eval > 0
            || self.func.as_ref().is_some_and(|s| self.is_consteval_kind(s.decl))
    }

    /// Whether the expression being built is in an immediate function context
    /// ([expr.const]/16: `consteval` function body or `if consteval`) or a
    /// manifestly constant-evaluated operand ([expr.const]/22: `const_eval > 0`).
    /// Excludes plain unevaluated operands (such as `typeid(...)`).
    pub(crate) fn in_immediate_or_const_eval(&self) -> bool {
        self.immediate > 0
            || self.imm.pending.const_eval > 0
            || self.func.as_ref().is_some_and(|s| self.is_consteval_kind(s.decl))
    }

    /// Records `call` (a `CallExpr`, `CXXOperatorCallExpr`, or
    /// `CXXMemberCallExpr`) as built in a template pattern inside an
    /// immediate function context or manifestly constant-evaluated operand.
    pub(crate) fn note_pattern_const_eval_call(&mut self, call: ExprId) {
        self.imm.pattern_const_eval_calls.insert(call);
    }

    /// Whether `call` was built in a template pattern inside an immediate
    /// function context or manifestly constant-evaluated operand.
    pub(crate) fn is_pattern_const_eval_call(&self, call: ExprId) -> bool {
        !self.imm.pattern_const_eval_calls.is_empty()
            && self.imm.pattern_const_eval_calls.contains(&call)
    }

    /// Whether the expression being built is exempt from the immediate
    /// invocation checks only because it is in the operand of `typeid`
    /// (unevaluated until the operand turns out to be a glvalue of
    /// polymorphic class type, [expr.typeid]/3): its invocations are
    /// wrapped as in an evaluated context, and [`Sema::act_on_typeid`]
    /// drops them again when the operand stays unevaluated (clang
    /// re-transforms the operand instead, `TransformToPotentiallyEvaluated`).
    fn in_typeid_operand_only(&self) -> bool {
        self.unevaluated > 0
            && self.immediate == 0
            && self.imm.pending.const_eval == 0
            && !self.func.as_ref().is_some_and(|s| self.is_consteval_kind(s.decl))
            && self.evaluated_but_for_typeid()
    }

    /// The operand `e` of a `typeid` that is not evaluated
    /// ([expr.typeid]/3): the immediate invocations wrapped in it
    /// ([`Sema::in_typeid_operand_only`]) are no longer pending, and their
    /// wrappers are hidden as clang never forms them.
    pub(crate) fn drop_typeid_invocations(&mut self, e: ExprId) {
        if self.imm.pending.candidates.is_empty() {
            return;
        }
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::LambdaExpr => continue,
                ExprKind::ConstantExpr => {
                    if let Some(i) = self.imm.pending.candidates.iter().position(|&(c, _)| c == x) {
                        self.imm.pending.candidates.remove(i);
                        self.ast.exprs.set_constant_elided(x);
                    }
                }
                _ => {}
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
    }

    /// Enters a manifestly constant-evaluated context ([expr.const]/22):
    /// a constant-expression (`static_assert`, an array bound, a template
    /// argument, `if constexpr`). Its invocations are not wrapped.
    pub fn enter_constant_evaluated(&mut self) {
        self.imm.pending.const_eval += 1;
        self.cleanup_marks.push(self.cleanup);
    }

    /// Enters a constant-expression ([expr.const]): manifestly
    /// constant-evaluated and potentially evaluated even inside an
    /// unevaluated operand (`sizeof(f<(T(), 0)>())`, [expr.context]/1;
    /// clang's `ConstantEvaluated` context). Returns the unevaluated depth
    /// for [`Sema::exit_constant_expression`].
    pub fn enter_constant_expression(&mut self) -> u32 {
        self.enter_constant_evaluated();
        std::mem::take(&mut self.unevaluated)
    }

    /// Leaves a context entered with [`Sema::enter_constant_expression`].
    pub fn exit_constant_expression(&mut self, e: Option<ExprId>, unevaluated: u32) {
        self.unevaluated = unevaluated;
        self.exit_constant_evaluated(e);
    }

    /// Whether the expression being built is in a context entered with
    /// [`Sema::enter_constant_evaluated`].
    pub(crate) fn in_constant_evaluated(&self) -> bool {
        self.imm.pending.const_eval > 0
    }

    /// Marks the constant-expression parsed next as a template-argument
    /// ([temp.arg]); returns the state for
    /// [`Sema::exit_template_argument`].
    pub fn enter_template_argument(&mut self) -> u32 {
        let p = &mut self.imm.pending;
        std::mem::replace(&mut p.template_arg, p.const_eval + 1)
    }

    /// Leaves a template-argument entered with
    /// [`Sema::enter_template_argument`].
    pub fn exit_template_argument(&mut self, saved: u32) {
        self.imm.pending.template_arg = saved;
    }

    /// Whether the expression being built is directly in a
    /// template-argument: not in a constant-expression, lambda body or
    /// other nested context inside it.
    pub(crate) fn in_template_argument(&self) -> bool {
        let p = &self.imm.pending;
        p.template_arg != 0 && p.template_arg == p.const_eval
    }

    /// Leaves a context entered with [`Sema::enter_constant_evaluated`];
    /// `e` is the constant-expression parsed in it, if any.
    pub fn exit_constant_evaluated(&mut self, e: Option<ExprId>) {
        self.imm.pending.const_eval = self.imm.pending.const_eval.saturating_sub(1);
        let outer = self.cleanup_marks.pop().unwrap_or_default();
        if let Some(e) = e {
            self.end_constant_operand(e, outer);
        }
    }

    /// The end of constant-expression `e`, built with `outer` the cleanup
    /// state before it. `e` is a full-expression of its own
    /// ([intro.execution]/5), completed by
    /// [`Sema::act_on_constant_full_expr`] once converted, or never in
    /// this context (a dependent template argument, an argument of a
    /// dependent template name or of a parameter of dependent type,
    /// converted where it is substituted): its temporaries end with it,
    /// so the enclosing state comes back now and the next
    /// full-expression (a following default argument or member
    /// initializer) does not take them (clang's
    /// `PopExpressionEvaluationContext` of a `ConstantEvaluated` context
    /// restores `ParentCleanup`; WP-1578). `e` is recorded when it built
    /// temporaries or the enclosing full-expression has some pending:
    /// [`Sema::act_on_constant_full_expr`] then completes it with its own.
    pub(crate) fn end_constant_operand(&mut self, e: ExprId, outer: CleanupState) {
        if self.cleanup != outer || outer.needs {
            self.constant_outer_cleanups.insert(e, outer);
            self.cleanup = outer;
        }
    }

    /// The outer cleanup state recorded for a constant-expression inside
    /// `e` (which may be its converted form), removed from the table.
    pub(crate) fn take_constant_outer_cleanups(&mut self, e: ExprId) -> Option<CleanupState> {
        if self.constant_outer_cleanups.is_empty() {
            return None;
        }
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if let Some(s) = self.constant_outer_cleanups.remove(&x) {
                return Some(s);
            }
            match self.ast.exprs.get(x).kind() {
                ExprKind::ExprWithCleanups | ExprKind::LambdaExpr => {}
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        None
    }

    /// Takes the pending state where a nested body or full-expression
    /// begins; `reset_context` also leaves an enclosing `if consteval`
    /// (a function body is not in its compound statement).
    pub(crate) fn take_immediate_state(&mut self, reset_context: bool) -> SavedImm {
        let mut pending = std::mem::take(&mut self.imm.pending);
        if !reset_context {
            self.imm.pending.const_eval = pending.const_eval;
            self.imm.pending.template_arg = pending.template_arg;
            pending.const_eval = 0;
            pending.template_arg = 0;
        }
        let immediate = reset_context.then(|| std::mem::take(&mut self.immediate));
        SavedImm { pending, immediate }
    }

    /// Restores the state taken by [`Sema::take_immediate_state`]; what
    /// the nested part left unfinished joins the enclosing
    /// full-expression.
    pub(crate) fn restore_immediate_state(&mut self, saved: SavedImm) {
        let SavedImm { mut pending, immediate } = saved;
        let inner = std::mem::take(&mut self.imm.pending);
        pending.candidates.extend(inner.candidates);
        pending.refs.extend(inner.refs);
        pending.shared_refs.extend(inner.shared_refs);
        pending.default_uses.extend(inner.default_uses);
        if immediate.is_none() {
            pending.const_eval = inner.const_eval;
            pending.template_arg = inner.template_arg;
        }
        self.imm.pending = pending;
        if let Some(i) = immediate {
            self.immediate = i;
        }
    }

    /// Sets aside the pending immediate invocations, references and
    /// default uses that are not part of constant-expression `e` about
    /// to be finished as a full-expression of its own: they belong to an
    /// enclosing full-expression whose overload resolution substituted
    /// the default template argument `e` (clang pushes a
    /// `ConstantEvaluated` context for it, `SubstDefaultTemplateArgument`).
    pub(crate) fn set_aside_outer_immediates(&mut self, e: ExprId) -> OuterImm {
        let p = &self.imm.pending;
        if p.candidates.is_empty()
            && p.refs.is_empty()
            && p.default_uses.is_empty()
            && p.prefolded.is_empty()
        {
            return OuterImm::default();
        }
        let mut inside = HashSet::new();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if inside.len() > 1_000_000 {
                break;
            }
            if inside.insert(x) {
                self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            }
        }
        let p = &mut self.imm.pending;
        let (keep, candidates) =
            std::mem::take(&mut p.candidates).into_iter().partition(|c| inside.contains(&c.0));
        p.candidates = keep;
        let (keep, refs) =
            std::mem::take(&mut p.refs).into_iter().partition(|r| inside.contains(r));
        p.refs = keep;
        let (keep, shared_refs) =
            std::mem::take(&mut p.shared_refs).into_iter().partition(|r| inside.contains(r));
        p.shared_refs = keep;
        let (keep, default_uses) =
            std::mem::take(&mut p.default_uses).into_iter().partition(|u| inside.contains(&u.expr));
        p.default_uses = keep;
        let (keep, prefolded) =
            std::mem::take(&mut p.prefolded).into_iter().partition(|c| inside.contains(&c.0));
        p.prefolded = keep;
        OuterImm { candidates, refs, shared_refs, default_uses, prefolded }
    }

    /// Returns what [`Sema::set_aside_outer_immediates`] set aside to the
    /// enclosing full-expression.
    pub(crate) fn restore_outer_immediates(&mut self, out: OuterImm) {
        let p = &mut self.imm.pending;
        p.candidates.extend(out.candidates);
        p.refs.extend(out.refs);
        p.shared_refs.extend(out.shared_refs);
        p.default_uses.extend(out.default_uses);
        p.prefolded.extend(out.prefolded);
    }

    /// The next full-expression is the initializer of `v`.
    pub(crate) fn note_var_init_full_expr(&mut self, v: DeclId) {
        self.imm.pending.var_init = Some(v);
    }

    /// [`Sema::note_var_init_full_expr`], with the failed invocations of
    /// a `constexpr` or `constinit` `v` reported only once its constant
    /// initialization has been checked ([`Sema::report_deferred_immediates`]):
    /// clang evaluates the immediate invocations of a declaration's
    /// initializer after `CheckCompleteVariableDeclaration`, so the
    /// variable's own error comes first and a read of `v` in an invocation
    /// sees its failed initializer.
    pub(crate) fn note_checked_var_init_full_expr(&mut self, v: DeclId) {
        self.imm.pending.var_init = Some(v);
        self.imm.pending.var_defer = true;
    }

    /// Reports the failed immediate invocations of `v`'s initializer set
    /// aside by [`Sema::finish_immediate_invocations`], evaluating each
    /// again (`v` now has its initializer and its evaluation state).
    ///
    /// None is reported when the initializer as a whole was just found to
    /// be a constant initializer (`constexpr` `v` has a value, or
    /// `constinit_ok`): that evaluation covered the invocations, whose
    /// results need not be permitted results of their own — the heap a
    /// consteval prvalue owns is freed at the end of the full-expression
    /// (clang's `CheckCompleteVariableDeclaration` evaluates the
    /// initializer whole and leaves the wrappers unvalued; spec/sema.md
    /// "Immediate invocations").
    pub(crate) fn report_deferred_immediates(&mut self, v: DeclId, constinit_ok: bool) {
        if self.imm.after_var.is_empty() {
            return;
        }
        let all = std::mem::take(&mut self.imm.after_var);
        let (mine, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|&(w, ..)| w == v);
        self.imm.after_var = rest;
        if mine.is_empty() {
            return;
        }
        let host_failed = if self.imm.after_var.is_empty() {
            std::mem::take(&mut self.imm.host_failed)
        } else {
            Vec::new()
        };
        let has_value = self.ast.decls.var(v).is_some_and(|x| {
            x.spec.is_constexpr() && matches!(x.eval.state(), VarEvalState::Value(_))
        });
        // A template's variable whose initializer is dependent is checked
        // in each instantiation, which shares the wrappers and checks
        // them again with it ([`Sema::recheck_shared_invocation`]): an
        // invocation that is constant only as part of the whole
        // initializer (a `std::vector` it frees) is not an error of the
        // definition (WP-1263: `constexpr bool b = m ==
        // nonstatic_data_members_of(^^S, ctx)[0];` in a `template for`).
        let dependent = self.ast.decls.var(v).and_then(|x| x.init).is_some_and(|i| {
            (self.expr_is_value_dependent(i) || self.expr_is_type_dependent(i))
                && !self.has_errors_in(i)
        });
        // The checked initializer validated the calls in `mine`. Its
        // final value still goes through the consteval-only check.
        if self.reflection && constinit_ok {
            self.consteval_only_inits.insert(v);
        }
        if has_value || constinit_ok || dependent {
            return;
        }
        for (_, c, callee, again) in mine {
            let r = match host_failed.iter().find(|&&(x, _)| x == c) {
                Some((_, f)) => Err(f.clone()),
                None => self.eval_immediate(c),
            };
            match r {
                // A shared wrapper is the template definition's.
                Ok(val) if !again => {
                    let _ = self.ast.exprs.set_constant_value(c, val);
                }
                Ok(_) => {}
                Err(fail) => self.report_immediate_call(c, callee, fail, None, again),
            }
        }
    }

    /// The initializer of instantiated variable `v` is being substituted
    /// (`Some`) or done (`None`); see [`ImmPending::shared_var`]. Returns
    /// the previous value, which the caller restores when it is done (a
    /// variable template instantiated inside another one's initializer).
    pub(crate) fn note_var_init_subst(&mut self, v: Option<DeclId>) -> Option<DeclId> {
        let v = v.filter(|&v| self.checked_var(v));
        std::mem::replace(&mut self.imm.pending.shared_var, v)
    }

    /// The variable whose initializer the next full-expression is, if
    /// it is one.
    pub(crate) fn pending_var_init(&self) -> Option<DeclId> {
        self.imm.pending.var_init
    }

    /// The next full-expression is the mem-initializer of member `f`,
    /// `written` or implicit.
    pub(crate) fn note_member_init_full_expr(&mut self, f: DeclId, written: bool) {
        self.imm.pending.member_init = Some((f, written));
    }

    /// The next full-expression is a default argument or a default
    /// member initializer: its immediate invocations are checked where it
    /// is used ([`Sema::note_default_use`]), not here.
    pub(crate) fn note_default_init_full_expr(&mut self) {
        self.imm.pending.default_init = true;
    }

    /// The use `e` (a `CXXDefaultArgExpr` or a `CXXDefaultInitExpr` in an
    /// aggregate initialization) of `decl`'s default argument or default
    /// member initializer at `loc`: its immediate invocations are
    /// evaluated at the end of the enclosing full-expression, unless that
    /// is exempt ([expr.const]/16; clang rebuilds the initializer there).
    pub(crate) fn note_default_use(&mut self, e: ExprId, decl: DeclId, loc: Loc) {
        self.queue_default_arg_uses(decl);
        // A default argument's temporaries belong to the full-expression
        // of the call (clang `CheckCXXDefaultArgExpr`'s
        // `setExprNeedsCleanups`; [intro.execution]/5).
        if let Some(d) = self.ast.decls.param(decl).and_then(|p| p.default_arg)
            && self.ast.exprs.get(d).kind() == ExprKind::ExprWithCleanups
        {
            self.cleanup.needs = true;
            self.cleanup.side_effects |= self.ast.exprs.cleanups_have_side_effects(d);
        }
        if self.immediate_exempt()
            || !(self.default_has_invocation(decl)
                || self.default_has_immediate_ref(e, decl)
                || self.default_leaf(decl).is_some())
        {
            return;
        }
        self.imm.pending.default_uses.push(DefaultUse { expr: e, decl, loc });
    }

    /// Whether `decl`'s default argument or default member initializer
    /// holds an immediate invocation of its own.
    fn default_has_invocation(&self, decl: DeclId) -> bool {
        let Some(root) = self.default_root(decl) else { return false };
        let mut found = Vec::new();
        self.default_invocations(root, decl, &mut found);
        !found.is_empty()
    }

    /// Whether `decl`'s default argument or default member initializer
    /// holds a reference to an immediate function outside any immediate
    /// invocation, unevaluated operand, lambda body, or direct call callee.
    fn default_has_immediate_ref(&mut self, u: ExprId, decl: DeclId) -> bool {
        let Some(root) = self.default_use_root(u, decl) else { return false };
        let mut refs = Vec::new();
        self.default_immediate_refs(root, &mut refs);
        !refs.is_empty()
    }

    /// Immediate-function references (`DeclRefExpr`s) in `root`, the default
    /// argument or default member initializer of a parameter or field, outside
    /// any immediate invocation (`ConstantExpr`), unevaluated operand, lambda
    /// body, or direct call callee: including those inside nested default
    /// arguments and default member initializers (CWG 2631, [expr.const]/18).
    ///
    /// A referenced `constexpr` function template specialization whose pattern
    /// is now defined is instantiated first so immediate escalation is known
    /// at the use site (as [`Sema::queue_default_arg_uses`] does for default
    /// arguments).
    fn default_immediate_refs(&mut self, root: ExprId, out: &mut Vec<ExprId>) {
        let inst_ok =
            !self.in_template() && self.unevaluated == 0 && !self.in_discarded_statement();
        let mut stack = vec![(root, 0u32)];
        let mut seen = 0usize;
        while let Some((x, depth)) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                break;
            }
            match self.ast.exprs.get(x).kind() {
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(x);
                    if inst_ok
                        && self.ast.definition(d).is_none()
                        && self.ast.instantiated_from(d).is_some()
                        && self
                            .ast
                            .decls
                            .function(d)
                            .is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
                    {
                        self.note_used_for_instantiation(d, self.eloc(x));
                    }
                    if self.is_immediate_fn(d)
                        && !self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
                        && self.ast.described_template(d).is_none()
                    {
                        out.push(x);
                    }
                }
                ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr => {
                    // A direct callee `DeclRefExpr` (possibly under parens or
                    // function-to-pointer decay) is called, not having its
                    // address taken (e.g. a call inside a local class defined
                    // in an immediate function context, which was not wrapped
                    // in a `ConstantExpr`). Still visit the arguments.
                    let callee = self.ast.exprs.callee(x);
                    let skip_callee =
                        self.ast.exprs.get(self.ignore_implicit_for_imm(callee)).kind()
                            == ExprKind::DeclRefExpr;
                    let kids = self.ast.exprs.children(x, &self.ast.lists);
                    for k in kids.into_iter().rev() {
                        if skip_callee && k == callee {
                            continue;
                        }
                        stack.push((k, depth));
                    }
                }
                ExprKind::CXXDefaultArgExpr if depth < 32 => {
                    if let Some(r) = self.ast.default_arg_expr(x) {
                        stack.push((r, depth + 1));
                    }
                }
                ExprKind::CXXDefaultInitExpr if depth < 32 => {
                    if let Some(r) = self.ast.default_init_expr(x) {
                        stack.push((r, depth + 1));
                    }
                }
                ExprKind::ConstantExpr
                | ExprKind::CXXDefaultArgExpr
                | ExprKind::CXXDefaultInitExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::LambdaExpr => {}
                ExprKind::CXXTypeidExpr if !self.ast.exprs.typeid_potentially_evaluated(x) => {}
                _ => {
                    let kids = self.ast.exprs.children(x, &self.ast.lists);
                    stack.extend(kids.into_iter().rev().map(|k| (k, depth)));
                }
            }
        }
    }

    /// The default argument of parameter `decl`, or the default member
    /// initializer of field `decl`.
    fn default_root(&self, decl: DeclId) -> Option<ExprId> {
        self.ast
            .decls
            .param(decl)
            .and_then(|p| p.default_arg)
            .or_else(|| self.ast.decls.field(decl).and_then(|f| f.init))
    }

    /// The outermost immediate invocations of `root`, the default
    /// argument or default member initializer of `decl` a use stands for
    /// (`Ast::default_arg_expr` / `default_init_expr`), not yet
    /// evaluated, in evaluation order: those of the default arguments and
    /// initializers it uses itself included, which are evaluated at each
    /// use of the outermost one, in its context (CWG 2631; clang rebuilds
    /// them there), not where they are written. Those in an unevaluated
    /// operand or a lambda body are not.
    fn default_invocations(&self, root: ExprId, decl: DeclId, out: &mut Vec<DefaultInv>) {
        let mut stack = vec![(root, decl, None, 0u32)];
        let mut seen = 0usize;
        while let Some((x, owner, via, depth)) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                break;
            }
            match self.ast.exprs.get(x).kind() {
                ExprKind::ConstantExpr => {
                    if self.ast.exprs.constant_value(x).is_none()
                        && !self.expr_is_value_dependent(x)
                    {
                        out.push(DefaultInv { c: x, owner, via });
                    }
                }
                // A use inside it: its default argument or initializer
                // (bounded: `void f(int = f())` is diagnosed elsewhere).
                ExprKind::CXXDefaultArgExpr if depth < 32 => {
                    if let Some(r) = self.ast.default_arg_expr(x) {
                        let p = self.ast.exprs.default_arg_param(x);
                        stack.push((r, p, Some(x), depth + 1));
                    }
                }
                ExprKind::CXXDefaultInitExpr if depth < 32 => {
                    if let Some(r) = self.ast.default_init_expr(x) {
                        let f = self.ast.exprs.default_init_field(x);
                        stack.push((r, f, Some(x), depth + 1));
                    }
                }
                ExprKind::CXXDefaultArgExpr
                | ExprKind::CXXDefaultInitExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::LambdaExpr
                | ExprKind::CXXTypeidExpr => {}
                _ => {
                    let kids = self.ast.exprs.children(x, &self.ast.lists);
                    stack.extend(kids.into_iter().rev().map(|k| (k, owner, via, depth)));
                }
            }
        }
    }

    /// The expression use `u` of `decl` stands for (its rebuilt copy,
    /// else the shared default argument or initializer).
    fn default_use_root(&self, u: ExprId, decl: DeclId) -> Option<ExprId> {
        match self.ast.exprs.get(u).kind() {
            ExprKind::CXXDefaultArgExpr => self.ast.default_arg_expr(u),
            ExprKind::CXXDefaultInitExpr => self.ast.default_init_expr(u),
            _ => None,
        }
        .or_else(|| self.default_root(decl))
    }

    /// The use whose context the immediate invocations of use `u` are
    /// evaluated in: `u` itself when its default argument or initializer
    /// evaluates a source-location builtin (sema recorded its values),
    /// else none (every use shares the values).
    fn default_use_scope(&self, u: ExprId) -> Option<ExprId> {
        self.ast.exprs.source_loc_values(u).is_some().then_some(u)
    }

    /// Evaluates immediate invocation `c` of the default argument or
    /// initializer used by `u`, in `u`'s context (`at`,
    /// [`Sema::default_use_scope`]); `true` with the result when the
    /// value does not depend on the evaluation point, which is then kept:
    /// on the use when it has a context of its own (`ExprArena::
    /// note_use_immediate`), else for every use
    /// (`set_default_immediate_value`; codegen reads it instead of
    /// evaluating the call again, WP-1129). A value that depends on the
    /// evaluation point (`access_context::current()`) is not kept
    /// (WP-1462).
    fn eval_default_invocation(
        &mut self,
        u: ExprId,
        at: Option<ExprId>,
        c: ExprId,
    ) -> (Result<ConstValueId, EvalFailure>, bool) {
        let before = self.impure_evals();
        let ctx = EvalContext::new(EvalKind::Consteval, self.begin_loc(c));
        let r = self.eval_const_at(self.ast.exprs.operand(c), ctx, at);
        let pure = self.impure_evals() == before;
        if let Ok(v) = r
            && pure
        {
            self.keep_default_value(u, at, c, v);
        }
        (r, pure)
    }

    /// Keeps value `v` of invocation `c` at use `u` (see
    /// [`Sema::eval_default_invocation`]).
    fn keep_default_value(&mut self, u: ExprId, at: Option<ExprId>, c: ExprId, v: ConstValueId) {
        if at.is_some() {
            self.ast.exprs.note_use_immediate(u, c, v);
        } else {
            self.ast.exprs.set_default_immediate_value(c, v);
        }
    }

    /// Where an invocation `inv` found at a use at `loc` is reported:
    /// the use of its default argument or initializer that holds it
    /// (clang names that parameter, at that use's location).
    fn default_inv_site(&self, inv: DefaultInv, decl: DeclId, loc: Loc) -> (DeclId, Loc) {
        match inv.via.and_then(|v| self.imm.nested_use_locs.get(&v)) {
            Some(&l) => (inv.owner, l),
            None if inv.via.is_some() => (inv.owner, loc),
            None => (decl, loc),
        }
    }

    /// The immediate invocations of `e`, an expression built before the
    /// full-expression that uses it (an enumerating expansion element,
    /// built with its expansion-init-list before its declaration,
    /// [stmt.expand]/5.1): those not yet evaluated are evaluated at the
    /// end of the current full-expression ([expr.const]/16).
    pub(crate) fn note_deferred_invocations(&mut self, e: ExprId) {
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if self.ast.exprs.get(x).kind() == ExprKind::ConstantExpr
                && self.ast.exprs.constant_value(x).is_none()
                && !self.ast.exprs.constant_elided(x)
                && !self.imm.pending.candidates.iter().any(|&(c, _)| c == x)
                && let Some(f) = self.invocation_callee(x).filter(|&f| self.is_immediate_fn(f))
            {
                self.imm.pending.candidates.push((x, f));
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
    }

    /// An immediate invocation `c` of a template definition that the
    /// instantiation being performed shares with it
    /// (`templ/subst/shared.rs`): one that failed at the definition is
    /// evaluated again and reported with the instantiation's context, as
    /// clang reports its rebuilt `ConstantExpr` ([expr.const]/16).
    /// One that made the pattern immediate makes an immediate-escalating
    /// instantiation immediate.
    pub(crate) fn recheck_shared_invocation(&mut self, c: ExprId) {
        if self.ast.exprs.constant_value(c).is_some()
            || (self.ast.exprs.constant_elided(c) && !self.marked_escalating(c))
            || self.immediate_exempt()
            || self.has_errors_in(c)
        {
            return;
        }
        let Some(f) = self.invocation_callee(c).filter(|&f| self.is_immediate_fn(f)) else {
            return;
        };
        let at = self.begin_loc(c);
        let r =
            self.eval_const(self.ast.exprs.operand(c), EvalContext::new(EvalKind::Consteval, at));
        let Err(fail) = r else { return };
        let escalating =
            self.func.as_ref().map(|s| s.decl).filter(|&g| self.is_immediate_escalating(g));
        if let Some(v) = self.imm.pending.shared_var
            && escalating.is_none()
        {
            self.imm.after_var.push((v, c, f, true));
            return;
        }
        match escalating {
            Some(g) => {
                let why = Escalation {
                    loc: self.escalation_call_loc(c),
                    callee: f,
                    call: !self.is_operator_call_expr(c),
                    default_init: None,
                    written: false,
                    consteval_only: None,
                };
                self.escalate(g, why);
            }
            None => self.report_immediate_call(c, f, fail, None, true),
        }
    }

    /// A reference `r` to an immediate function of a template definition
    /// that the instantiation being performed shares with it
    /// (`templ/subst/shared.rs`), not the callee of an invocation: one that
    /// made the pattern immediate (its address taken outside an immediate
    /// invocation) makes an immediate-escalating instantiation immediate
    /// at clang 21+ (P2564; clang 19 keeps the specialization
    /// non-immediate and does not diagnose it).
    pub(crate) fn recheck_shared_ref(&mut self, r: ExprId) {
        if self.clang_compat < 22
            || !self.ast.exprs.get(r).has(ExprFlags::IMMEDIATE_ESCALATING)
            || self.immediate_exempt()
        {
            return;
        }
        let d = self.ast.exprs.decl(r);
        if !self.is_immediate_fn(d) {
            return;
        }
        if let Some(g) =
            self.func.as_ref().map(|s| s.decl).filter(|&g| self.is_immediate_escalating(g))
        {
            let why = Escalation {
                loc: self.begin_loc(r),
                callee: d,
                call: false,
                default_init: None,
                written: false,
                consteval_only: None,
            };
            self.escalate(g, why);
        }
    }

    /// A shared call `call` in a template instantiation whose callee `f`
    /// escalated to an immediate function when marked referenced (so the
    /// pattern did not wrap `call` in a `ConstantExpr`): evaluates it as an
    /// immediate invocation ([expr.const]/16-20), escalating an enclosing
    /// immediate-escalating instantiation or reporting a non-constant call.
    pub(crate) fn recheck_shared_call(&mut self, call: ExprId, f: DeclId) {
        if self.immediate_exempt() || self.has_errors_in(call) || self.expr_is_value_dependent(call)
        {
            return;
        }
        if !self.imm.pending.refs.is_empty() {
            self.forget_immediate_refs_in(call);
        }
        let at = self.begin_loc(call);
        let r = self.eval_const(call, EvalContext::new(EvalKind::Consteval, at));
        let Err(fail) = r else { return };
        let escalating =
            self.func.as_ref().map(|s| s.decl).filter(|&g| self.is_immediate_escalating(g));
        if let Some(v) = self.imm.pending.shared_var
            && escalating.is_none()
        {
            self.imm.after_var.push((v, call, f, true));
            return;
        }
        match escalating {
            Some(g) => {
                let why = Escalation {
                    loc: self.escalation_call_loc(call),
                    callee: f,
                    call: !self.is_operator_call_expr(call),
                    default_init: None,
                    written: false,
                    consteval_only: None,
                };
                self.escalate(g, why);
            }
            None => self.report_immediate_call(call, f, fail, None, true),
        }
    }

    /// Drops any pending immediate-function references that appear inside
    /// `root` (a shared call newly recognized as an immediate invocation).
    fn forget_immediate_refs_in(&mut self, root: ExprId) {
        let mut stack = self.take_walk_stack(root);
        while let Some(x) = stack.pop() {
            if self.imm.pending.refs.is_empty() {
                break;
            }
            match self.ast.exprs.get(x).kind() {
                ExprKind::LambdaExpr => continue,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    self.forget_immediate_ref(x);
                }
                _ => {}
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
    }

    /// Unwraps implicit casts, parentheses, and a unary `&` around a call's
    /// callee expression (clang's `Expr::getReferencedDeclOfCallee`), so
    /// `(&f)(x)` and `((&f))(x)` are recognized as direct calls to `f` for
    /// immediate-invocation checks ([expr.const]/18).
    pub(crate) fn unwrap_call_callee(&self, e: ExprId) -> ExprId {
        let x = self.ignore_implicit_for_imm(e);
        if self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == kiln_ast::expr::UnaryOp::AddrOf
        {
            return self.ignore_implicit_for_imm(self.ast.exprs.operand(x));
        }
        x
    }

    /// The callee `DeclRefExpr` of call `call`, if any (ignoring implicit
    /// casts, parentheses, and unary `&`, so direct calls `a<int>(x)`,
    /// `(a<int>)(x)`, and `(&a<int>)(x)` are not mistaken for taking
    /// `a<int>`'s address).
    pub(crate) fn call_callee_ref(&self, call: ExprId) -> Option<ExprId> {
        let r = self.unwrap_call_callee(self.ast.exprs.callee(call));
        (self.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr).then_some(r)
    }

    /// The function declaration named by call `call`'s callee (ignoring
    /// implicit casts, parentheses, and unary `&`), if any.
    pub(crate) fn call_callee_decl(&self, call: ExprId) -> Option<DeclId> {
        let r = self.unwrap_call_callee(self.ast.exprs.callee(call));
        matches!(self.ast.exprs.get(r).kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr)
            .then(|| self.ast.exprs.decl(r))
            .filter(|&d| self.ast.decls.function(d).is_some())
    }

    /// Whether the immediate invocation `c` is marked as the one that
    /// made its function immediate ([`Sema::mark_immediate_escalating`]).
    fn marked_escalating(&self, c: ExprId) -> bool {
        let e = self.ignore_implicit_for_imm(self.ast.exprs.operand(c));
        match self.ast.exprs.get(e).kind() {
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.ast.exprs.construct_info(e).immediate_escalating
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr => {
                self.call_callee_ref(e)
                    .is_some_and(|r| self.ast.exprs.get(r).has(ExprFlags::IMMEDIATE_ESCALATING))
            }
            _ => false,
        }
    }

    /// The immediate function an immediate invocation `c` calls.
    fn invocation_callee(&self, c: ExprId) -> Option<DeclId> {
        let e = self.ignore_implicit_for_imm(self.ast.exprs.operand(c));
        match self.ast.exprs.get(e).kind() {
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                Some(self.ast.exprs.constructor(e))
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr => {
                self.call_callee_decl(e)
            }
            _ => None,
        }
    }

    /// Evaluates the immediate invocations of `decl`'s default argument
    /// or default member initializer used at `loc` ([expr.const]/16):
    /// one that is not a constant expression makes the
    /// immediate-escalating function `escalating` immediate, else it is
    /// reported "in the default initializer of" `decl`. A constructor
    /// using a default member initializer passes itself as `ctor`.
    pub(crate) fn check_default_use(
        &mut self,
        u: ExprId,
        decl: DeclId,
        loc: Loc,
        escalating: Option<DeclId>,
        ctor: bool,
    ) {
        self.check_default_use_with(u, decl, loc, escalating, ctor, true, Vec::new());
    }

    /// [`Sema::check_default_use`] reading the results `early` that
    /// [`Sema::evaluate_immediates_early`] obtained for this use (a prefix
    /// of its invocations) instead of evaluating them again (WP-1171).
    #[allow(clippy::too_many_arguments)]
    fn check_default_use_with(
        &mut self,
        u: ExprId,
        decl: DeclId,
        loc: Loc,
        escalating: Option<DeclId>,
        ctor: bool,
        check_refs: bool,
        early: DefaultResults,
    ) -> bool {
        let root = self.default_use_root(u, decl);
        let mut found = Vec::new();
        if let Some(root) = root {
            self.default_invocations(root, decl, &mut found);
        }
        let scope = self.default_use_scope(u);
        let mut early = early.into_iter().peekable();
        // The first invocation whose result is consteval-only (an
        // immediate constant expression, [expr.const.imm]/2.1).
        let mut imm_leaf = None;
        for inv in found {
            let c = inv.c;
            // An early result was recorded (and kept) where it was found.
            let r = if let Some((_, r)) = early.next_if(|&(x, _)| x == c) {
                r
            } else {
                // Evaluated at this use, in its context (CWG 2631), and
                // kept for it ([`Sema::eval_default_invocation`]).
                self.eval_default_invocation(u, scope, c).0
            };
            let fail = match r {
                Ok(v) => {
                    if imm_leaf.is_none() && self.reflection && self.ast.has_consteval_only_value(v)
                    {
                        imm_leaf = Some(c);
                    }
                    continue;
                }
                Err(fail) => fail,
            };
            let Some(callee) = self.invocation_callee(c) else { continue };
            let (site_decl, site_loc) = self.default_inv_site(inv, decl, loc);
            match escalating {
                Some(g) => {
                    let why = Escalation {
                        loc: if ctor {
                            self.ast.decls.get(g).loc()
                        } else {
                            self.escalation_call_loc(c)
                        },
                        callee,
                        call: !self.is_operator_call_expr(c),
                        default_init: ctor.then_some(decl),
                        written: false,
                        consteval_only: None,
                    };
                    self.escalate(g, why);
                    return false;
                }
                None => {
                    self.report_immediate_call(c, callee, fail, Some((site_decl, site_loc)), false);
                }
            }
        }
        if check_refs && let Some(root) = root {
            let mut refs = Vec::new();
            self.default_immediate_refs(root, &mut refs);
            for r in refs {
                let d = self.ast.exprs.decl(r);
                if let Some(g) = escalating {
                    let why = if ctor {
                        Escalation {
                            loc: self.ast.decls.get(g).loc(),
                            callee: d,
                            call: false,
                            default_init: Some(decl),
                            written: false,
                            consteval_only: None,
                        }
                    } else {
                        Escalation {
                            loc: self.begin_loc(r),
                            callee: d,
                            call: false,
                            default_init: None,
                            written: false,
                            consteval_only: None,
                        }
                    };
                    self.escalate(g, why);
                    return false;
                }
                self.report_immediate_ref(r, true);
            }
        }
        let Some(leaf) = imm_leaf.or_else(|| self.default_leaf(decl)) else { return false };
        if !ctor || self.in_constant_full_expr() {
            return true;
        }
        // A default member initializer is part of the constructor's body
        // ([expr.const.imm]/4 Note 1): its consteval-only leaf makes an
        // immediate-escalating constructor immediate, else is an error.
        if let Some(g) = escalating {
            self.escalate_consteval_only(g, leaf);
        } else {
            let at = self.begin_loc(leaf);
            self.error(DiagId::sema_consteval_only_expr, at);
        }
        false
    }

    /// The function-side check of [`Sema::note_immediate_ref`], used when a
    /// provisional template-id use commits after `mark_function_referenced`
    /// has instantiated (and potentially escalated) `d` (WP-4832).
    pub(crate) fn note_immediate_ref_if_fn(&mut self, e: ExprId, d: DeclId) {
        // A function in a dependent context (a member of a class
        // template, a template pattern) is not recorded: its references
        // are checked when instantiated (clang `MarkDeclRefReferenced`,
        // `!FD->isDependentContext()`), so a dependent call of it in the
        // pattern, never formed as an invocation there, is not mistaken
        // for taking its address.
        if self.is_immediate_fn(d)
            && !self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
            && self.ast.described_template(d).is_none()
            && !self.imm.pending.refs.contains(&e)
        {
            self.imm.pending.refs.push(e);
        }
    }

    /// [`Sema::note_immediate_ref_if_fn`] for a shared pattern node `e`
    /// visited by [`Sema::mark_shared_expr_referenced`] (WP-4844).
    pub(crate) fn note_shared_immediate_ref_if_fn(&mut self, e: ExprId, d: DeclId) {
        let before = self.imm.pending.refs.len();
        self.note_immediate_ref_if_fn(e, d);
        if self.imm.pending.refs.len() > before && !self.imm.pending.shared_refs.contains(&e) {
            self.imm.pending.shared_refs.push(e);
        }
    }

    /// [`Sema::note_immediate_ref`] for a shared pattern node `e` visited by
    /// [`Sema::mark_shared_expr_referenced`] (WP-4844).
    pub(crate) fn note_shared_immediate_ref(&mut self, e: ExprId, d: DeclId) {
        if !self.immediate_exempt() {
            self.note_shared_immediate_ref_if_fn(e, d);
        }
    }

    /// A reference `e` to function `d`: recorded when `d` is immediate
    /// and `e` is not exempt ([expr.const]/17).
    pub(crate) fn note_immediate_ref(&mut self, e: ExprId, d: DeclId) {
        if !self.immediate_exempt() {
            self.note_immediate_ref_if_fn(e, d);
        }
    }

    /// `e`, recorded by [`Sema::note_immediate_ref`], is the callee of a
    /// call after all: not a reference to check.
    pub(crate) fn forget_immediate_ref(&mut self, e: ExprId) {
        if let Some(i) = self.imm.pending.refs.iter().rposition(|&x| x == e) {
            self.imm.pending.refs.remove(i);
        }
        if let Some(i) = self.imm.pending.shared_refs.iter().rposition(|&x| x == e) {
            self.imm.pending.shared_refs.remove(i);
        }
    }

    /// Records `e` for the immediate checks at the end of the current
    /// full-expression (a consteval-only leaf, `consteval_only.rs`; a
    /// fresh node, so not searched for: a full-expression may hold many).
    pub(crate) fn note_pending_ref(&mut self, e: ExprId) {
        self.imm.pending.refs.push(e);
    }

    /// The call `call` of function `f` (named by `callee_ref`, when it
    /// is a `DeclRefExpr`): an immediate invocation outside an immediate
    /// function context is wrapped in a `ConstantExpr` evaluated at the
    /// end of the full-expression ([expr.const]/16).
    pub(crate) fn check_immediate_invocation(
        &mut self,
        call: ExprId,
        f: DeclId,
        callee_ref: Option<ExprId>,
    ) -> ExprId {
        if self.in_template() && self.in_immediate_or_const_eval() {
            let inner = self.ignore_implicit_for_imm(call);
            if matches!(
                self.ast.exprs.get(inner).kind(),
                ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr
            ) {
                self.imm.pattern_const_eval_calls.insert(inner);
            }
        }
        if !self.is_immediate_fn(f) {
            return call;
        }
        if let Some(r) = callee_ref {
            self.forget_immediate_ref(r);
        }
        if (self.immediate_exempt() && !self.in_typeid_operand_only())
            || self.has_errors_in(call)
            || self.expr_is_value_dependent(call)
        {
            return call;
        }
        let w = self.builder().constant_expr(call, None);
        self.imm.pending.candidates.push((w, f));
        w
    }

    /// The end of a full-expression kept as the separate expressions
    /// `parts` (the arguments of a mem-initializer of a template, which
    /// is not built until instantiation): the immediate invocations of
    /// each part are finished like those of a full-expression.
    pub(crate) fn finish_immediate_parts(&mut self, parts: &[ExprId]) {
        let candidates = std::mem::take(&mut self.imm.pending.candidates);
        let refs = std::mem::take(&mut self.imm.pending.refs);
        let shared_refs = std::mem::take(&mut self.imm.pending.shared_refs);
        let uses = std::mem::take(&mut self.imm.pending.default_uses);
        for &e in parts {
            self.imm.pending.candidates.clone_from(&candidates);
            self.imm.pending.refs.clone_from(&refs);
            self.imm.pending.shared_refs.clone_from(&shared_refs);
            self.imm.pending.default_uses.clone_from(&uses);
            self.finish_immediate_invocations(e);
        }
        self.imm.pending.candidates.clear();
        self.imm.pending.refs.clear();
        self.imm.pending.shared_refs.clear();
        self.imm.pending.default_uses.clear();
    }

    /// Evaluates immediate invocation `c` ([expr.const]/25).
    /// The Oven's count of evaluations whose value depends on where they
    /// run ([`kiln_oven::Oven::impure_count`]); 0 while it is lent out.
    fn impure_evals(&self) -> u64 {
        self.oven.as_ref().map_or(0, |o| o.impure_count())
    }

    fn eval_immediate(&mut self, c: ExprId) -> Result<ConstValueId, EvalFailure> {
        self.eval_immediate_at(c, None)
    }

    /// [`Sema::eval_immediate`] of an invocation of the default argument
    /// or initializer used by `scope`, in its context
    /// ([`Sema::default_use_scope`]); [`ImmState::last_pure`] tells
    /// whether its value is independent of the evaluation point.
    fn eval_immediate_at(
        &mut self,
        c: ExprId,
        scope: Option<ExprId>,
    ) -> Result<ConstValueId, EvalFailure> {
        self.imm.last_pure = true;
        if self.host_calls
            && scope.is_none()
            && let Some((_, f)) = self.imm.host_failed.iter().find(|&&(x, _)| x == c)
        {
            return Err(f.clone());
        }
        let calls = self.host_calls_made();
        let at = self.begin_loc(c);
        // A full-expression sema builds during the evaluation (a template
        // argument `substitute` converts) is finished on its own: it must
        // not take the enclosing one's variable or member (WP-1328).
        let saved = self.take_immediate_state(false);
        let before = self.impure_evals();
        let target = if self.ast.exprs.get(c).kind() == ExprKind::ConstantExpr {
            self.ast.exprs.operand(c)
        } else {
            c
        };
        let r = self.eval_const_at(target, EvalContext::new(EvalKind::Consteval, at), scope);
        if r.is_ok() && scope.is_none() {
            let rej = self.last_eval_rejected();
            self.note_expr_eval_rejected(c, rej);
        }
        self.restore_immediate_state(saved);
        self.imm.last_pure = self.impure_evals() == before;
        if !self.imm.last_pure && self.in_template() {
            self.imm.point_dependent.push(c);
        }
        if scope.is_some() {
            return r;
        }
        // A template's invocation is evaluated again by each
        // instantiation, which calls the handler for its own.
        if let Err(f) = &r
            && self.host_calls_made() != calls
            && !self.in_template()
        {
            self.imm.host_failed.push((c, f.clone()));
        }
        r
    }

    /// The calls the host-call handler received so far (0 without one).
    fn host_calls_made(&self) -> u64 {
        if !self.host_calls {
            return 0;
        }
        self.oven.as_ref().map_or(0, |o| o.host_call_count())
    }

    /// The failure of an immediate invocation of `v`'s initializer that
    /// called the host-call handler and was deferred until `v` is checked
    /// ([`ImmState::host_failed`]): checking the initializer reports it
    /// rather than evaluating the invocation again.
    pub(crate) fn host_failed_init(&self, v: DeclId) -> Option<EvalFailure> {
        if !self.host_calls {
            return None;
        }
        self.imm.after_var.iter().filter(|&&(w, ..)| w == v).find_map(|&(_, c, ..)| {
            self.imm.host_failed.iter().find(|&&(x, _)| x == c).map(|(_, f)| f.clone())
        })
    }

    /// The result of immediate invocation `c` of the full-expression being
    /// finished: the one [`Sema::evaluate_immediates_early`] stored, else
    /// a fresh evaluation.
    fn immediate_result(&mut self, c: ExprId) -> Result<ConstValueId, EvalFailure> {
        match self.imm.early.iter().position(|&(x, _)| x == c) {
            Some(i) => {
                if !self.imm.early_values.is_empty() {
                    self.imm.early_values.remove(&self.ast.exprs.operand(c));
                }
                self.imm.early.swap_remove(i).1
            }
            None => self.prefolded_or_eval(c),
        }
    }

    /// The result [`Sema::prefold_immediate`] kept for immediate
    /// invocation `c`, else a fresh evaluation.
    fn prefolded_or_eval(&mut self, c: ExprId) -> Result<ConstValueId, EvalFailure> {
        let p = &mut self.imm.pending.prefolded;
        match p.iter().position(|&(x, _)| x == c) {
            Some(i) => p.swap_remove(i).1,
            None => self.eval_immediate(c),
        }
    }

    /// The value of `c`, an immediate invocation of the full-expression
    /// being built and not yet evaluated, for a check made as its operator
    /// is built (the shift count, clang `DiagnoseBadShiftValues` reading
    /// `EvaluateAsInt` of the unvalued `ConstantExpr`): evaluated now and
    /// the result kept for the end of the full-expression, which reads it
    /// instead of evaluating the call again ([expr.const]/16, WP-1171).
    /// `None` when `c` is not such an invocation; `Some(Err(()))` when it
    /// is not a constant expression (reported at the end).
    pub(crate) fn prefold_immediate(&mut self, c: ExprId) -> Option<Result<ConstValueId, ()>> {
        if self.ast.exprs.get(c).kind() != ExprKind::ConstantExpr
            || self.ast.exprs.constant_value(c).is_some()
            || !self.imm.pending.candidates.iter().any(|&(x, _)| x == c)
        {
            return None;
        }
        if let Some((_, r)) = self.imm.pending.prefolded.iter().find(|&&(x, _)| x == c) {
            return Some(r.as_ref().map(|&v| v).map_err(|_| ()));
        }
        let r = self.eval_immediate(c);
        let v = r.as_ref().map(|&v| v).map_err(|_| ());
        self.imm.pending.prefolded.push((c, r));
        Some(v)
    }

    /// The value of `e` if it is the call of an immediate invocation that
    /// [`Sema::evaluate_immediates_early`] evaluated (a scalar prvalue):
    /// the trial folds of the full-expression's completion checks read it
    /// instead of evaluating the call again.
    pub(crate) fn early_immediate_value(&self, e: ExprId) -> Option<ConstValueId> {
        if self.imm.early_values.is_empty() {
            return None;
        }
        self.imm.early_values.get(&e).copied()
    }

    /// Evaluates the outermost immediate invocations of full-expression
    /// `e` before the checks of its completion that fold it (the
    /// implicit-conversion and overflow warnings, clang's
    /// `CheckCompletedExpr`), storing each successful value, so those
    /// trial folds read the value as a leaf (spec/oven.md "Valued
    /// immediate invocations") instead of running the call themselves:
    /// each invocation is evaluated once ([expr.const]/16, WP-1129). The
    /// results are reported by [`Sema::finish_immediate_invocations`], in
    /// the same order as before.
    ///
    /// So are those of the default arguments and default member
    /// initializers it uses, which are also reported here (clang
    /// evaluates and reports them as it builds each use,
    /// `BuildCXXDefaultArgExpr`, before the full-expression's checks and
    /// its own invocations; WP-1171): a successful value is stored for the
    /// use (`set_default_immediate_value`), which the overflow trial's fold
    /// of a call reads as a leaf, as clang's reads the valued
    /// `ConstantExpr` of the rebuilt default argument. In an
    /// immediate-escalating function a failure escalates it instead, at
    /// the end of the full-expression as before: only the results are
    /// kept for then.
    pub(crate) fn evaluate_immediates_early(&mut self, e: ExprId) {
        let p = &self.imm.pending;
        if (p.candidates.is_empty() && p.default_uses.is_empty()) || p.default_init {
            return;
        }
        let candidates = std::mem::take(&mut self.imm.pending.candidates);
        let uses = std::mem::take(&mut self.imm.pending.default_uses);
        let (outer, _, _, live) = self.classify_immediate(e, &candidates, &[], &uses);
        self.imm.pending.candidates = candidates;
        self.imm.pending.default_uses = uses;
        let escalating =
            self.func.as_ref().map(|s| s.decl).filter(|&f| self.is_immediate_escalating(f));
        for u in live {
            if self.imm.early_defaults.iter().any(|&(x, _)| x == u.expr) {
                continue;
            }
            let mut found = Vec::new();
            if let Some(root) = self.default_use_root(u.expr, u.decl) {
                self.default_invocations(root, u.decl, &mut found);
            }
            let rebuilt = !found.is_empty() || self.ast.exprs.source_loc_values(u.expr).is_some();
            let scope = self.default_use_scope(u.expr);
            let mut results = Vec::with_capacity(found.len());
            for inv in found {
                let c = inv.c;
                let r = self.eval_immediate_at(c, scope);
                let pure = self.imm.last_pure;
                let failed = match r {
                    Ok(v) => {
                        if pure {
                            self.keep_default_value(u.expr, scope, c, v);
                        }
                        false
                    }
                    Err(_) => true,
                };
                results.push((c, r));
                // The rest wait for the check: one that fails may make
                // the enclosing function immediate, which stops it.
                if failed {
                    break;
                }
            }
            // A default argument clang rebuilds at the use is completed
            // again there, its invocations unvalued (so evaluated again by
            // clang's trial; read as leaves here).
            if rebuilt && let Some(root) = self.ast.decls.param(u.decl).and_then(|p| p.default_arg)
            {
                self.check_default_arg_overflow(u.expr, root);
            }
            if escalating.is_none() {
                // A consteval-only result is a leaf of the full-expression.
                let check_refs = !(self.reflection
                    && self.imm.pending.var_init.is_some_and(|v| self.is_constexpr_var(v)));
                if self
                    .check_default_use_with(u.expr, u.decl, u.loc, None, false, check_refs, results)
                {
                    self.note_pending_ref(u.expr);
                }
                self.imm.early_defaults.push((u.expr, None));
            } else {
                self.imm.early_defaults.push((u.expr, Some(results)));
            }
        }
        for (c, _) in outer {
            if self.ast.exprs.constant_value(c).is_some()
                || self.imm.early.iter().any(|&(x, _)| x == c)
            {
                continue;
            }
            let r = self.prefolded_or_eval(c);
            if let Ok(v) = r
                && !self.imm.point_dependent.contains(&c)
            {
                let _ = self.ast.exprs.set_constant_value(c, v);
                let op = self.ast.exprs.operand(c);
                if !self.ast.exprs.get(op).value_category().is_glvalue()
                    && self.ast.consts.scalar(v).is_some()
                {
                    self.imm.early_values.insert(op, v);
                }
            }
            self.imm.early.push((c, r));
        }
    }

    /// Whether `v` is constexpr or constinit: its initializer is checked as
    /// a whole before its immediate invocations are reported (WP-465).
    fn checked_var(&self, v: DeclId) -> bool {
        self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr())
            || self.constinit_of(v).is_some()
            || self.require_constant_init_of(v).is_some()
    }

    /// A default argument's or default member initializer's
    /// full-expression `e`: its invocations are evaluated where it is
    /// used, and so are those of the default arguments and initializers
    /// it uses, at each use of `e`'s, in its context (CWG 2631,
    /// [expr.const]/16: an invocation in a default argument or
    /// initializer is evaluated at each use; clang 19 checks none of
    /// them here, clang 22 the member initializers'): where each of those
    /// is used is kept for the report.
    fn finish_default_init(
        &mut self,
        e: ExprId,
        candidates: Vec<(ExprId, DeclId)>,
        uses: &[DefaultUse],
    ) {
        let (_, _, _, uses) = self.classify_immediate(e, &candidates, &[], uses);
        for (c, _) in candidates {
            self.ast.exprs.set_constant_elided(c);
        }
        for u in uses {
            self.imm.nested_use_locs.insert(u.expr, u.loc);
        }
        self.imm.pending.prefolded.clear();
    }

    /// The invocations among `outer` whose result is a consteval-only
    /// value: each is an immediate constant expression
    /// ([expr.const.imm]/2.1, P4101R1), so a leaf.
    fn consteval_only_results(
        &self,
        outer: &[(ExprId, DeclId)],
        results: &[Result<ConstValueId, EvalFailure>],
    ) -> Vec<ExprId> {
        if !self.reflection {
            return Vec::new();
        }
        outer
            .iter()
            .zip(results)
            .filter(|(_, r)| r.as_ref().is_ok_and(|&v| self.ast.has_consteval_only_value(v)))
            .map(|(&(c, _), _)| c)
            .collect()
    }

    /// Marks instantiation-dependent each invocation of `targets`, its
    /// call, and every node of full-expression `root` above one, so an
    /// instantiation rebuilds the call (a fresh immediate invocation
    /// evaluated at its own point) instead of sharing the pattern's
    /// non-dependent node. The parents were built before the evaluation
    /// found the value point-dependent, so their bits are set here, not
    /// copied (`Exprs::mark_instantiation_dependent`).
    fn mark_point_dependent(&mut self, root: ExprId, targets: &[ExprId]) {
        // The tree in breadth-first order, each node with its parent's
        // index.
        let mut nodes: Vec<(ExprId, usize)> = vec![(root, usize::MAX)];
        let mut kids = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            kids.clear();
            self.ast.exprs.children_into(nodes[i].0, &self.ast.lists, &mut kids);
            nodes.extend(kids.iter().map(|&k| (k, i)));
            i += 1;
        }
        let mut hit = vec![false; nodes.len()];
        for (j, &(x, _)) in nodes.iter().enumerate() {
            if !targets.contains(&x) {
                continue;
            }
            let mut p = j;
            while p != usize::MAX && !hit[p] {
                hit[p] = true;
                p = nodes[p].1;
            }
        }
        for (&(x, _), h) in nodes.iter().zip(hit) {
            if h {
                self.ast.exprs.mark_instantiation_dependent(x);
            }
        }
        for &c in targets {
            let call = self.ast.exprs.operand(c);
            self.ast.exprs.mark_instantiation_dependent(call);
        }
    }

    /// The point-dependent invocations among `outer` (a nested
    /// full-expression finished during an evaluation leaves the
    /// enclosing one's).
    fn take_point_dependent(&mut self, outer: &[(ExprId, DeclId)]) -> Vec<ExprId> {
        let mut ours = Vec::new();
        if !self.imm.point_dependent.is_empty() {
            self.imm.point_dependent.retain(|c| {
                let hit = outer.iter().any(|&(x, _)| x == *c);
                if hit {
                    ours.push(*c);
                }
                !hit
            });
        }
        ours
    }

    /// The end of full-expression `e` (from [`Sema::act_on_full_expr`]):
    /// evaluates its immediate invocations and checks the references to
    /// immediate functions ([expr.const]/16-19).
    pub(crate) fn finish_immediate_invocations(&mut self, e: ExprId) {
        let var = self.imm.pending.var_init.take();
        let var_defer = std::mem::take(&mut self.imm.pending.var_defer);
        let member_init = self.imm.pending.member_init.take();
        let default_init = std::mem::take(&mut self.imm.pending.default_init);
        let uses = std::mem::take(&mut self.imm.pending.default_uses);
        if self.imm.pending.candidates.is_empty()
            && self.imm.pending.refs.is_empty()
            && uses.is_empty()
        {
            return;
        }
        let candidates = std::mem::take(&mut self.imm.pending.candidates);
        let refs = std::mem::take(&mut self.imm.pending.refs);
        let shared_refs = std::mem::take(&mut self.imm.pending.shared_refs);
        if default_init {
            self.finish_default_init(e, candidates, &uses);
            return;
        }
        let (outer, nested, bad_refs, uses) = self.classify_immediate(e, &candidates, &refs, &uses);
        // An escalating function's body is not an immediate function
        // context even once it has escalated: later invocations are still
        // evaluated (and wrapped) individually.
        let escalating =
            self.func.as_ref().map(|s| s.decl).filter(|&f| self.is_immediate_escalating(f));
        let report_after =
            var.filter(|&v| var_defer && escalating.is_none() && self.checked_var(v));
        // A template's invocation whose value depends on where it is
        // evaluated (`access_context::current()` in a class template's
        // member initializer; spec/reflection.md §3.3) is not stored: the
        // instantiations share the wrapper and evaluate it at their own
        // point, in their own scope (WP-1482). A pure one is stored, and
        // shared, as below.
        let results: Vec<_> = outer.iter().map(|&(c, _)| self.immediate_result(c)).collect();
        let point_dependent = self.take_point_dependent(&outer);
        let imm_results = self.consteval_only_results(&outer, &results);
        // Each invocation is evaluated once (WP-1140): its value is
        // stored before the initializer is folded below, so that fold,
        // the variable's own constant-initialization check and codegen
        // read it as a leaf (spec/oven.md "Valued immediate invocations")
        // instead of running the call again.
        for (&(c, _), r) in outer.iter().zip(&results) {
            if let Ok(v) = *r
                && !point_dependent.contains(&c)
            {
                let _ = self.ast.exprs.set_constant_value(c, v);
            }
        }
        if !point_dependent.is_empty() {
            self.mark_point_dependent(e, &point_dependent);
        }
        // A constant-initialized variable's initializer (clang evaluates
        // it as a whole): its invocations keep their wrappers, unvalued
        // in clang's dump. One that is not a permitted result of its own
        // (a prvalue owning heap the full-expression frees) is validated
        // by that check instead: a constexpr or constinit variable's
        // after it ([`Sema::report_deferred_immediates`]), another's here.
        // The initializer is folded at most once for both.
        let all_ok = results.iter().all(Result::is_ok);
        let folded = (all_ok || (report_after.is_none() && escalating.is_none()))
            .then(|| self.fold_immediate_init(e, var, !all_ok))
            .flatten();
        let deferred = folded.is_some() && all_ok;
        let validated = folded.is_some() && !all_ok;
        for (&(c, callee), r) in outer.iter().zip(results) {
            match r {
                Ok(_) => {
                    if deferred {
                        self.ast.exprs.set_constant_value_hidden(c);
                    }
                }
                Err(fail) => match escalating {
                    Some(g) => {
                        self.ast.exprs.set_constant_elided(c);
                        self.mark_immediate_escalating(self.ast.exprs.operand(c));
                        let (loc, field, written) = match member_init {
                            Some((f, w)) => (self.ast.decls.get(g).loc(), Some(f), w),
                            None => (self.escalation_call_loc(c), None, false),
                        };
                        let why = Escalation {
                            loc,
                            callee,
                            call: !self.is_operator_call_expr(c),
                            default_init: field,
                            written,
                            consteval_only: None,
                        };
                        self.escalate(g, why);
                    }
                    None => match report_after {
                        Some(v) => self.imm.after_var.push((v, c, callee, false)),
                        None if validated => {}
                        None => self.report_immediate_call(c, callee, fail, None, false),
                    },
                },
            }
        }
        if !deferred {
            for c in nested {
                self.ast.exprs.set_constant_elided(c);
            }
        }
        // Consteval-only values (spec/reflection-repr.md §6): the leaves,
        // and each invocation whose result is consteval-only (an immediate
        // constant expression, [expr.const.imm]/2.1, P4101R1).
        let mut bad_refs = bad_refs;
        bad_refs.extend(imm_results);
        // A default argument or member initializer is reported where it
        // is used, whichever check reaches it.
        for u in &uses {
            self.imm.default_use_locs.insert(u.expr, u.loc);
        }
        let (mut bad_refs, reported) =
            self.check_consteval_only_leaves_reported(bad_refs, e, var, escalating);
        // One error per full-expression: a leaf reported (a substituted
        // template argument naming an immediate function is both a leaf
        // and a reference to that function) silences the references.
        if reported {
            bad_refs.clear();
        }
        if self.init_suppresses_immediate_refs(var, folded) {
            bad_refs.clear();
        }
        self.check_immediate_refs(bad_refs, &shared_refs, escalating, member_init);
        self.check_default_uses(uses, e, var, escalating);
        self.imm.default_use_locs.clear();
        self.imm.early_defaults.clear();
        // Those of nested invocations, not evaluated on their own.
        self.imm.pending.prefolded.clear();
    }

    /// Whether a variable's initializer is a manifestly constant-evaluated
    /// context that suppresses immediate-function address diagnostics: a
    /// `constexpr` variable under the consteval-only value model
    /// ([expr.const.imm]/1.2, /3.1, P4101R1), or any variable whose
    /// initializer folded to a non-consteval-only constant initializer
    /// ([expr.const]/15, /17).
    fn init_suppresses_immediate_refs(
        &self,
        var: Option<DeclId>,
        folded: Option<ConstValueId>,
    ) -> bool {
        (self.reflection && var.is_some_and(|v| self.is_constexpr_var(v)))
            || folded
                .is_some_and(|val| !(self.reflection && self.ast.has_consteval_only_value(val)))
    }

    /// Tests constant initialization with the completed immediate calls.
    /// A call that could not fold on its own supplies no consteval-only
    /// leaf. If the whole initializer validates it, check the variable's
    /// final value once its initializer has been installed.
    fn fold_immediate_init(
        &mut self,
        e: ExprId,
        var: Option<DeclId>,
        validates: bool,
    ) -> Option<ConstValueId> {
        let v = var?;
        if !self.checks_constant_init(v) {
            return None;
        }
        let val = self.fold_constant_init(e, v)?;
        if self.reflection && validates {
            self.consteval_only_inits.insert(v);
        }
        Some(val)
    }

    /// The uses whose default argument or member initializer has a
    /// consteval-only leaf or result: each is a leaf of full-expression
    /// `e` (of variable `var`'s initializer, if any).
    fn check_default_uses(
        &mut self,
        uses: Vec<DefaultUse>,
        e: ExprId,
        var: Option<DeclId>,
        escalating: Option<DeclId>,
    ) {
        let check_refs = !(self.reflection && var.is_some_and(|v| self.is_constexpr_var(v)));
        let mut default_leaves = Vec::new();
        for u in uses {
            let early = match self.imm.early_defaults.iter().position(|&(x, _)| x == u.expr) {
                Some(i) => match self.imm.early_defaults.swap_remove(i).1 {
                    Some(r) => r,
                    // Checked early; a consteval-only leaf or result rode
                    // the references.
                    None => continue,
                },
                None => Vec::new(),
            };
            if self
                .check_default_use_with(u.expr, u.decl, u.loc, escalating, false, check_refs, early)
            {
                default_leaves.push(u.expr);
            }
        }
        if !default_leaves.is_empty() {
            let _ = self.check_consteval_only_leaves(default_leaves, e, var, escalating);
        }
    }

    /// The references to immediate functions outside every immediate
    /// invocation ([expr.const]/18): each escalates `escalating`, or is
    /// an error.
    fn check_immediate_refs(
        &mut self,
        bad_refs: Vec<ExprId>,
        shared_refs: &[ExprId],
        escalating: Option<DeclId>,
        member_init: Option<(DeclId, bool)>,
    ) {
        for r in bad_refs {
            // Already immediate-escalating (an instantiation's copy of a
            // pattern's reference): clang skips it.
            if self.ast.exprs.get(r).has(ExprFlags::IMMEDIATE_ESCALATING) {
                continue;
            }
            let d = self.ast.exprs.decl(r);
            if let Some(g) = escalating {
                // Do not mutate a shared pattern node, or a template-id pattern
                // node at definition: instantiations share the node and must
                // escalate too (while plain non-template-id refs in a pattern
                // keep the flag for clang 19's `recheck_shared_ref` quirk;
                // WP-4844, WP-4872).
                let keep_unmarked = shared_refs.contains(&r)
                    || (self.in_template() && self.ovl.template_id_refs.contains_key(&r));
                if !keep_unmarked {
                    self.ast.exprs.set_immediate_escalating(r);
                }
                let (loc, default_init, written) = match member_init {
                    Some((f, w)) => (self.ast.decls.get(g).loc(), Some(f), w),
                    None => (self.begin_loc(r), None, false),
                };
                self.escalate(
                    g,
                    Escalation {
                        loc,
                        callee: d,
                        call: false,
                        default_init,
                        written,
                        consteval_only: None,
                    },
                );
                continue;
            }
            self.report_immediate_ref(r, shared_refs.contains(&r));
        }
    }

    /// Diagnoses `cannot take address of consteval|immediate function 'd'
    /// outside of an immediate invocation` at reference `r`.
    fn report_immediate_ref(&mut self, r: ExprId, allow_duplicate: bool) {
        let d = self.ast.exprs.decl(r);
        let loc = self.begin_loc(r);
        let consteval = self.is_consteval_kind(d);
        let mut msg = self
            .diag(DiagId::sema_immediate_address, loc)
            .arg(u8::from(consteval))
            .arg(self.unqualified_decl_name(d));
        if allow_duplicate {
            msg = msg.allow_duplicate();
        }
        // A builtin has no declaration to point at.
        if self.ast.decls.builtin_id(d).is_none() {
            msg = msg.with_note(self.diag(DiagId::note_declared_at, self.ast.decls.get(d).loc()));
        }
        if !consteval && let Some(note) = self.escalation_reason_note(d) {
            msg = msg.with_note(note);
        }
        self.emit(msg);
    }

    /// Splits the candidates of `e` into the outermost and the nested
    /// ones, and finds the references and the default uses outside every
    /// candidate (a use inside one is evaluated with it). A candidate,
    /// reference or use not reachable from `e` (built for a discarded
    /// expression) is left alone.
    #[allow(clippy::type_complexity)]
    fn classify_immediate(
        &self,
        e: ExprId,
        candidates: &[(ExprId, DeclId)],
        refs: &[ExprId],
        uses: &[DefaultUse],
    ) -> (Vec<(ExprId, DeclId)>, Vec<ExprId>, Vec<ExprId>, Vec<DefaultUse>) {
        let cset: HashMap<ExprId, DeclId> = candidates.iter().copied().collect();
        let rset: HashSet<ExprId> = refs.iter().copied().collect();
        let use_map: HashMap<ExprId, DefaultUse> = uses.iter().map(|u| (u.expr, *u)).collect();
        let (mut outer, mut nested, mut bad) = (Vec::new(), Vec::new(), Vec::new());
        let mut live = Vec::new();
        let mut stack = vec![(e, false)];
        let mut seen = 0usize;
        while let Some((x, inside)) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                break;
            }
            let callee = cset.get(&x).copied();
            let is_c = callee.is_some();
            if let Some(f) = callee {
                if inside { nested.push(x) } else { outer.push((x, f)) }
            } else if !inside && rset.contains(&x) {
                bad.push(x);
            }
            if !inside && let Some(&u) = use_map.get(&x) {
                live.push(u);
            }
            let kids = self.ast.exprs.children(x, &self.ast.lists);
            stack.extend(kids.into_iter().rev().map(|k| (k, inside || is_c)));
        }
        (outer, nested, bad, live)
    }

    /// Marks the immediate invocation `e` that made the enclosing
    /// function immediate (clang's `MarkExpressionAsImmediateEscalating`):
    /// a construction itself, a call's callee `DeclRefExpr`.
    fn mark_immediate_escalating(&mut self, e: ExprId) {
        let e = self.ignore_implicit_for_imm(e);
        match self.ast.exprs.get(e).kind() {
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.ast.exprs.set_immediate_escalating(e);
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr => {
                if let Some(r) = self.call_callee_ref(e) {
                    self.ast.exprs.set_immediate_escalating(r);
                }
            }
            _ => {}
        }
    }

    /// `e` without the implicit nodes around it (clang's `IgnoreImplicit`
    /// plus parentheses).
    fn ignore_implicit_for_imm(&self, mut e: ExprId) -> ExprId {
        loop {
            let n = self.ast.exprs.get(e);
            match n.kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::ParenExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups => e = self.ast.exprs.operand(e),
                _ => return e,
            }
        }
    }

    pub(crate) fn is_consteval_kind(&self, f: DeclId) -> bool {
        self.ast
            .decls
            .function(f)
            .is_some_and(|x| x.spec.constexpr_kind() == ConstexprKind::Consteval)
    }

    /// Makes the immediate-escalating function `g` an immediate function
    /// ([expr.const]/20) for `why`; the first reason is kept.
    /// The consteval-only expression `r` in immediate-escalating function
    /// `g` makes `g` immediate ([expr.const.imm]/2), with the reason note
    /// `note_immediate_function_reason_consteval_only`
    /// (`consteval_only.rs`, spec/reflection-repr.md §6).
    pub(crate) fn escalate_consteval_only(&mut self, g: DeclId, r: ExprId) {
        let why = Escalation {
            loc: self.begin_loc(r),
            callee: g,
            call: false,
            default_init: None,
            written: false,
            consteval_only: Some(self.ast.exprs.get(r).ty()),
        };
        self.escalate(g, why);
    }

    /// Whether `e` (or the expression under its `ConstantExpr` wrapper) is
    /// a `CXXOperatorCallExpr`: clang `DiagnoseImmediateEscalatingReason`
    /// finds an overloaded operator call (including lambda closure calls and
    /// synthesized `operator==` comparisons) through its `DeclRefExpr`
    /// callee and reports "evaluates the address of".
    fn is_operator_call_expr(&self, e: ExprId) -> bool {
        let inner = match self.ast.exprs.get(e).kind() {
            ExprKind::ConstantExpr => self.ast.exprs.operand(e),
            _ => e,
        };
        self.ast.exprs.get(inner).kind() == ExprKind::CXXOperatorCallExpr
    }

    /// Location of the escalation reason note for immediate invocation `c`:
    /// for a `CXXOperatorCallExpr` other than `operator()` / `operator[]`
    /// (which clang locates at the object expression's begin), clang points
    /// at the operator token.
    fn escalation_call_loc(&self, c: ExprId) -> Loc {
        let inner = match self.ast.exprs.get(c).kind() {
            ExprKind::ConstantExpr => self.ast.exprs.operand(c),
            _ => c,
        };
        if self.ast.exprs.get(inner).kind() == ExprKind::CXXOperatorCallExpr
            && !matches!(
                self.ast.exprs.operator_call_op(inner),
                kiln_ast::names::OverloadedOperator::Call
                    | kiln_ast::names::OverloadedOperator::Subscript
            )
        {
            return self.ast.exprs.get(inner).loc();
        }
        self.begin_loc(c)
    }

    fn escalate(&mut self, g: DeclId, why: Escalation) {
        let class = self.escalation_class(g);
        if class == EscClass::No {
            return;
        }
        let first = self.ast.first(g);
        self.imm.reasons.entry(g).or_insert(why);
        if first != g {
            self.imm.reasons.entry(first).or_insert(why);
        }
        if class == EscClass::Tolerate {
            return;
        }
        self.ast.decls.mark_function(g, FnSpec::new().with_escalated(true));
        if first != g {
            self.ast.decls.mark_function(first, FnSpec::new().with_escalated(true));
        }
    }

    /// [expr.const]/18, clang `CheckImmediateEscalatingFunctionDefinition`:
    /// an immediate-escalating function that was odr-used before it was
    /// defined and then escalates to an immediate function is ill-formed,
    /// reported at its first use with the definition and escalation reason
    /// (WP-4977).
    pub(crate) fn check_escalated_used_before_defined(&mut self, g: DeclId) {
        let first = self.ast.first(g);
        let escalated = self.fn_spec(g).escalated()
            || (self.escalation_class(g) == EscClass::Tolerate
                && self.imm.reasons.contains_key(&g));
        if !escalated
            || self.ast.described_template(first).is_some()
            || !self.undefined_used_seen.contains(&first)
            || !self.undefined_use_tracked(first)
        {
            return;
        }
        self.undefined_used_seen.remove(&first);
        let Some(&(_, use_loc)) = self.undefined_used.iter().find(|&&(d, _)| d == first) else {
            return;
        };
        let name = self.unqualified_decl_name(g);
        let def_loc = self.ast.decls.get(g).loc();
        let mut msg = self
            .diag(DiagId::sema_immediate_fn_used_before_defined, use_loc)
            .arg(name.clone())
            .with_note(
                self.diag(DiagId::note_entity_defined_here, def_loc).arg(format!("'{name}'")),
            );
        if let Some(note) = self.escalation_reason_note(g) {
            msg = msg.with_note(note);
        }
        self.emit(msg);
    }

    /// "call to consteval function 'f' is not a constant expression",
    /// with why an escalated function is immediate and the evaluation's
    /// notes (clang's `EvaluateAndDiagnoseImmediateInvocation`).
    /// A default argument or member initializer's invocation names it
    /// and its use `(decl, loc)`.
    fn report_immediate_call(
        &mut self,
        c: ExprId,
        f: DeclId,
        mut fail: EvalFailure,
        default_use: Option<(DeclId, Loc)>,
        again: bool,
    ) {
        let loc = self.begin_loc(c);
        let consteval = self.is_consteval_kind(f);
        let at = Self::fold_lone_invalid(&mut fail, loc);
        let mut msg = self
            .diag(DiagId::sema_immediate_call_non_constant, at)
            .arg(u8::from(consteval))
            .arg(self.qualified_decl_name(f));
        if again {
            msg = msg.allow_duplicate();
        }
        if let Some((d, used)) = default_use {
            let begin = self.ast.decls.cold.begin_loc.get(d).copied();
            let begin = begin.unwrap_or(self.ast.decls.get(d).loc());
            // Reported at the invocation once per use.
            msg = msg
                .allow_duplicate()
                .with_note(
                    self.diag(DiagId::note_in_default_initializer, used)
                        .arg(self.unqualified_decl_name(d)),
                )
                .with_note(self.diag(DiagId::note_declared_at, begin));
        }
        if !consteval && let Some(note) = self.escalation_reason_note(f) {
            msg = msg.with_note(note);
        }
        let msg = Self::with_failure_notes(msg, fail);
        self.emit(msg);
    }

    /// clang `DiagnoseImmediateEscalatingReason`: why the escalated
    /// function `f` is immediate, if it is one.
    pub(crate) fn escalation_reason_note(&self, f: DeclId) -> Option<kiln_diag::Diag> {
        // clang names the reason for a generic lambda's call operator
        // specialization, not for a non-template call operator.
        let plain_call_op = self.is_lambda_call_op(f)
            && !matches!(
                self.ast.templ_link(self.ast.first(f)).get(),
                Some((kiln_ast::decl::TemplLinkKind::Specialization, _))
            );
        if plain_call_op {
            return None;
        }
        let why = self.imm.reasons.get(&f).copied()?;
        let is_ctor = |d: DeclId| self.ast.decls.get(d).kind() == DeclKind::CXXConstructor;
        let name = self.unqualified_decl_name(f);
        if let Some(ty) = why.consteval_only {
            return Some(
                self.diag(DiagId::note_immediate_function_reason_consteval_only, why.loc)
                    .arg(name)
                    .arg(u8::from(is_ctor(f)))
                    .arg(self.ty_arg(ty)),
            );
        }
        Some(match why.default_init {
            Some(field) => self
                .diag(DiagId::note_immediate_default_init_reason, why.loc)
                .arg(name)
                .arg(u8::from(is_ctor(f)))
                .arg(self.unqualified_decl_name(field))
                .arg(u8::from(self.is_consteval_kind(why.callee)))
                .arg(self.unqualified_decl_name(why.callee))
                .arg(u8::from(is_ctor(why.callee)))
                .arg(u8::from(!why.written))
                .arg(u8::from(why.call && !self.is_lambda_call_op(why.callee))),
            None => self
                .diag(DiagId::note_immediate_function_reason, why.loc)
                .arg(name)
                // clang names the callee unqualified, and finds a
                // lambda's call operator through the `DeclRefExpr` of its
                // closure call, so it "evaluates the address of" it
                // (clang 19 and 22 `DiagnoseImmediateEscalatingReason`).
                .arg(u8::from(why.call && !self.is_lambda_call_op(why.callee)))
                .arg(u8::from(self.is_consteval_kind(why.callee)))
                .arg(self.unqualified_decl_name(why.callee))
                .arg(u8::from(is_ctor(f)))
                .arg(u8::from(is_ctor(why.callee))),
        })
    }

    /// Whether `v`'s initializer is checked for constant initialization
    /// when it is declared (clang's `CheckCompleteVariableDeclaration`):
    /// `constexpr`, static or thread storage duration, a reference, or a
    /// `const` non-volatile integral or enumeration local.
    pub(crate) fn checks_constant_init(&self, v: DeclId) -> bool {
        let Some(var) = self.ast.decls.var(v) else { return false };
        if var.spec.is_constexpr()
            || self.has_static_storage(v)
            || var.spec.tls() != kiln_ast::decl::TlsKind::None
        {
            return true;
        }
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        if self.ast.types.is_reference(ty) {
            return true;
        }
        let q = self.ast.types.effective_quals(ty);
        q.is_const() && !q.is_volatile() && self.is_integral_or_enum(ty)
    }
}

impl ImmState {
    /// The first per-full-expression part not at rest at a snapshot point
    /// (spec/sema.md "Snapshots"); `reasons` and `default_use_locs` are
    /// state.
    pub(crate) fn not_at_rest(&self) -> Option<&'static str> {
        let p = &self.pending;
        let open = [
            (
                "pending",
                !(p.candidates.is_empty()
                    && p.refs.is_empty()
                    && p.shared_refs.is_empty()
                    && p.const_eval == 0
                    && p.var_init.is_none()
                    && !p.var_defer
                    && p.shared_var.is_none()
                    && !p.default_init
                    && p.default_uses.is_empty()
                    && p.member_init.is_none()
                    && p.prefolded.is_empty()),
            ),
            ("after_var", !self.after_var.is_empty()),
            ("early", !self.early.is_empty()),
            ("early_values", !self.early_values.is_empty()),
            ("early_defaults", !self.early_defaults.is_empty()),
        ];
        open.iter().find(|o| o.1).map(|o| o.0)
    }
}
