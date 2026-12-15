//! Counterfactual overload-resolution checks for macro-spelled string-literal
//! arguments (spec/ast.md "Namespace qualifier edits at a written site",
//! WP-5330).
//!
//! Respelling a macro argument that is also stringized (`#param`) changes the
//! length of the resulting string literal (`const CharT[N]` -> `const CharT[M]`).
//! Rather than rebuilding overload sets outside sema, we record the exact
//! candidate sets resolved for calls, member calls, overloaded operators, and
//! constructors that receive a macro-spelled string literal when written-
//! reference recording is active, and re-run sema's own overload resolution at
//! end-of-TU with counterfactual array lengths `M != N` (in both directions,
//! plus every concrete array bound present in the candidate set).

use kiln_ast::StringizedCallCheck;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{CastKind, ExprKind, ValueCategory};
use kiln_ast::ids::ArgListId;
use kiln_ast::names::OverloadedOperator as OO;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;

use super::oper::OperForm;
use super::{
    ArgInfo, CandidateKind, Ics, IcsOptions, OverloadCandidateSet, OvlOutcome, Rewrite, SetKind,
};
use crate::Sema;
use crate::class::InitStyle;
use crate::conv::{FirstStep, StandardConversion};

/// One macro-spelled string-literal argument (or conditional arm carrying one)
/// to verify counterfactually in a resolved call, operator, or constructor.
#[derive(Clone, Debug)]
pub(crate) struct ProbedArg {
    /// Index in the final AST call/construct expression's argument list
    /// (`ast.exprs.call_args(expr)` or `ast.exprs.construct_args(expr)`).
    pub ast_arg_idx: u32,
    /// Index in the candidate set's operands (for `Operator`: `0` = `object`,
    /// `k >= 1` = `args[k - 1]`; for `Call`/`MemberCall`/`Construct`/`FnProto`:
    /// `k` = `args[k]`).
    pub set_arg_idx: usize,
    /// Element type of the string literal (`const char`, `const wchar_t`, ...).
    pub elem_ty: QualType,
    /// Original array bound `N` (including the terminating NUL).
    pub orig_len: u64,
    /// Extra concrete length(s) to probe (for example, the sibling arm length
    /// of a conditional operator `cond ? #expr : "alt"`).
    pub extra_len: Option<u64>,
    /// True when the expression passed to the call/ctor was a conditional
    /// operator whose pre-edit type had already decayed to a pointer (so its
    /// counterfactual type when arms match length becomes `const CharT[M]`).
    pub from_cond_op: bool,
}

/// Captured winning candidate + conversion sequence snapshot from the real
/// resolution.
#[derive(Clone, Debug)]
pub(crate) struct WinnerSnapshot {
    pub decl: Option<DeclId>,
    pub kind: CandidateKind,
    pub rewrite: Rewrite,
    pub ics: Vec<Ics>,
}

/// Exact candidate-set inputs captured at the original resolution site so
/// sema can re-resolve the call with counterfactual `const CharT[M]` argument
/// types after parsing finishes.
#[derive(Clone, Debug)]
pub(crate) enum PendingProbeKind {
    /// Non-member / ADL / qualified / single-function call (`call.rs`, `expr.rs`).
    Call {
        cands: Vec<(DeclId, DeclId)>,
        adl_found: Vec<DeclId>,
        explicit: Option<ArgListId>,
        args: Vec<ArgInfo>,
        winner: WinnerSnapshot,
        loc: Loc,
        poi: Loc,
    },
    /// Member function call (`member.rs`, `member_expr.rs`).
    MemberCall {
        object: ArgInfo,
        cands: Vec<(DeclId, DeclId)>,
        explicit: Option<ArgListId>,
        args: Vec<ArgInfo>,
        winner: WinnerSnapshot,
        loc: Loc,
        poi: Option<Loc>,
    },
    /// Overloaded operator or functor `operator()` call (`oper.rs`).
    Operator {
        form: OperForm,
        op: OO,
        extra: Option<OO>,
        reversible: bool,
        overloadable: bool,
        member_only: bool,
        ops: Vec<ExprId>,
        object: ArgInfo,
        args: Vec<ArgInfo>,
        nonmember_cands: Vec<(DeclId, DeclId, bool)>,
        winner: WinnerSnapshot,
        loc: Loc,
    },
    /// Constructor selection (`ctor_select.rs`, `construct.rs`).
    Construct {
        class: DeclId,
        style: InitStyle,
        actual_ctor: bool,
        no_udc: bool,
        args: Vec<ArgInfo>,
        winner: WinnerSnapshot,
        loc: Loc,
    },
    /// Indirect call through a function pointer or pointer-to-member function
    /// (single concrete `FunctionProto`, no overload set).
    FnProto { fn_ty: QualType, args: Vec<ArgInfo> },
}

/// Transient per-TU scratch holding queued counterfactual overload probes for
/// macro-spelled string-literal arguments (not serialized in PCH/BMI snapshots).
#[derive(Default, Debug)]
pub(crate) struct StringizedProbeScratch {
    pub probes: Vec<PendingStringizedCall>,
    pub pending_call: Option<PendingStringizedCall>,
    pub pending_ctor: Option<PendingStringizedCall>,
}

/// One resolved call, operator, or constructor queued for end-of-TU
/// counterfactual re-resolution.
#[derive(Clone, Debug)]
pub(crate) struct PendingStringizedCall {
    pub call_expr: Option<ExprId>,
    pub probed_args: Vec<ProbedArg>,
    pub kind: PendingProbeKind,
}

impl Sema<'_, '_> {
    /// Returns `(elem_ty, len, extra_len, from_cond_op)` when `e` is a
    /// macro-spelled `StringLiteral` (through transparent wrappers) or a
    /// conditional operator with a macro-spelled `StringLiteral` arm.
    pub(crate) fn macro_string_literal_arg(
        &self,
        mut e: ExprId,
    ) -> Option<(QualType, u64, Option<u64>, bool)> {
        for _ in 0..16 {
            let node = self.ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral => {
                    if !node.loc().is_macro() {
                        return None;
                    }
                    let TypeView::ConstantArray(arr) = self.ast.types.canonical_view(node.ty())
                    else {
                        return None;
                    };
                    return Some((arr.elem, arr.size, None, false));
                }
                ExprKind::ParenExpr | ExprKind::ExprWithCleanups => {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::UnaryOperator
                    if self.ast.exprs.unary_op(e) == kiln_ast::expr::UnaryOp::Extension =>
                {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::BinaryOperator
                    if self.ast.exprs.binary_op(e) == kiln_ast::expr::BinaryOp::Comma =>
                {
                    e = self.ast.exprs.operands(e)[1];
                }
                ExprKind::ImplicitCastExpr
                    if self.ast.exprs.cast_kind(e) == CastKind::NoOp
                        && matches!(
                            self.ast.types.canonical_view(node.ty()),
                            TypeView::ConstantArray(_)
                        ) =>
                {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::ConditionalOperator => {
                    let [t, f] = self.ast.exprs.cond_arms(e);
                    if let Some((elem, len)) = self.macro_string_arm(t) {
                        let other = self.string_arm_len(f);
                        return Some((elem, len, other, true));
                    }
                    if let Some((elem, len)) = self.macro_string_arm(f) {
                        let other = self.string_arm_len(t);
                        return Some((elem, len, other, true));
                    }
                    return None;
                }
                ExprKind::BinaryConditionalOperator => {
                    let [common, _, t, f] =
                        self.ast.exprs.binary_conditional_operands(e, &self.ast.lists);
                    for (arm, sib) in [(common, f), (t, f), (f, t)] {
                        if let Some((elem, len)) = self.macro_string_arm(arm) {
                            let other = self.string_arm_len(sib);
                            return Some((elem, len, other, true));
                        }
                    }
                    return None;
                }
                _ => return None,
            }
        }
        None
    }

    fn macro_string_arm(&self, mut e: ExprId) -> Option<(QualType, u64)> {
        for _ in 0..16 {
            let node = self.ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral if node.loc().is_macro() => {
                    let TypeView::ConstantArray(arr) = self.ast.types.canonical_view(node.ty())
                    else {
                        return None;
                    };
                    return Some((arr.elem, arr.size));
                }
                ExprKind::ParenExpr | ExprKind::ExprWithCleanups | ExprKind::ImplicitCastExpr => {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::UnaryOperator
                    if self.ast.exprs.unary_op(e) == kiln_ast::expr::UnaryOp::Extension =>
                {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::BinaryOperator
                    if self.ast.exprs.binary_op(e) == kiln_ast::expr::BinaryOp::Comma =>
                {
                    e = self.ast.exprs.operands(e)[1];
                }
                _ => return None,
            }
        }
        None
    }

    fn string_arm_len(&self, mut e: ExprId) -> Option<u64> {
        for _ in 0..16 {
            let node = self.ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral => {
                    let TypeView::ConstantArray(arr) = self.ast.types.canonical_view(node.ty())
                    else {
                        return None;
                    };
                    return Some(arr.size);
                }
                ExprKind::ParenExpr | ExprKind::ExprWithCleanups | ExprKind::ImplicitCastExpr => {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::UnaryOperator
                    if self.ast.exprs.unary_op(e) == kiln_ast::expr::UnaryOp::Extension =>
                {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::BinaryOperator
                    if self.ast.exprs.binary_op(e) == kiln_ast::expr::BinaryOp::Comma =>
                {
                    e = self.ast.exprs.operands(e)[1];
                }
                _ => return None,
            }
        }
        None
    }

    /// Collects probed arguments from `args` (with `ast_offset` added to
    /// `ast_arg_idx`, and `set_offset` added to `set_arg_idx`).
    pub(crate) fn collect_probed_args(
        &self,
        args: &[ExprId],
        ast_offset: u32,
        set_offset: usize,
    ) -> Vec<ProbedArg> {
        let mut out = Vec::new();
        for (i, &arg) in args.iter().enumerate() {
            if let Some((elem_ty, orig_len, extra_len, from_cond_op)) =
                self.macro_string_literal_arg(arg)
            {
                out.push(ProbedArg {
                    ast_arg_idx: ast_offset + u32::try_from(i).unwrap_or(u32::MAX),
                    set_arg_idx: set_offset + i,
                    elem_ty,
                    orig_len,
                    extra_len,
                    from_cond_op,
                });
            }
        }
        out
    }

    /// Captures a [`WinnerSnapshot`] from candidate `best` in `set`.
    pub(crate) fn snapshot_winner(set: &OverloadCandidateSet, best: u32) -> WinnerSnapshot {
        let c = set.cand(best);
        WinnerSnapshot {
            decl: c.decl,
            kind: c.kind,
            rewrite: c.rewrite,
            ics: set.ics_of(best).to_vec(),
        }
    }

    /// Attaches a pending call/member/ctor probe to its final AST `ExprId`.
    pub(crate) fn attach_stringized_probe(
        &mut self,
        mut probe: PendingStringizedCall,
        call_expr: ExprId,
    ) {
        probe.call_expr = Some(call_expr);
        self.written_walk_prov.stringized_probes.probes.push(probe);
    }

    /// Runs sema's own counterfactual overload resolution for every recorded
    /// macro-spelled string-literal call/operator/constructor and stores the
    /// verdicts in `self.ast.stringized_call_checks` (WP-5330).
    ///
    /// Called from `finish_tu` after written-ref verification and module/PCH
    /// extraction, with written-ref recording off and diagnostics + pending
    /// ODR uses discarded.
    pub fn finalize_stringized_call_checks(&mut self) {
        if self.written_walk_prov.stringized_probes.probes.is_empty() {
            return;
        }
        let probes = std::mem::take(&mut self.written_walk_prov.stringized_probes.probes);
        let was_on = self.ast.written_refs.is_on();
        let was_ext = self.ast.decl_extents.is_on();
        let was_clause = self.ast.clause_extents.is_on();
        self.ast.written_refs.set_on(false);
        self.ast.decl_extents.set_on(false);
        self.ast.clause_extents.set_on(false);
        self.discarding_pending_uses(|s| {
            let ((), _stash) = s.capturing(|s| {
                for probe in probes {
                    let Some(call_expr) = probe.call_expr else { continue };
                    for arg in &probe.probed_args {
                        let check = s.evaluate_stringized_probe(&probe.kind, arg);
                        s.ast
                            .stringized_call_checks
                            .entry((call_expr, arg.ast_arg_idx))
                            .and_modify(|cur| *cur = join_call_check(*cur, check))
                            .or_insert(check);
                    }
                }
            });
        });
        self.ast.written_refs.set_on(was_on);
        self.ast.decl_extents.set_on(was_ext);
        self.ast.clause_extents.set_on(was_clause);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "dispatches counterfactual overload probes across call, member, operator, ctor, and fn-proto forms"
    )]
    fn evaluate_stringized_probe(
        &mut self,
        kind: &PendingProbeKind,
        probed: &ProbedArg,
    ) -> StringizedCallCheck {
        match kind {
            PendingProbeKind::Call { cands, adl_found, explicit, args, winner, loc, poi } => {
                if args.iter().any(|a| a.list.is_some()) {
                    return StringizedCallCheck::Unknown;
                }
                let orig_winner = if winner.ics.is_empty() {
                    // Single-candidate fast path: resolve original once to get its exact ICS.
                    let Some(w) =
                        self.probe_call_once(cands, adl_found, *explicit, args, *loc, *poi)
                    else {
                        return StringizedCallCheck::Unknown;
                    };
                    w
                } else {
                    winner.clone()
                };
                if !probed.from_cond_op
                    && !orig_winner.ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                let lengths = self.collect_probe_lengths(
                    probed,
                    cands.iter().map(|&(d, _)| d),
                    probed.set_arg_idx,
                    false,
                );
                let mut probe_args = args.clone();
                for len in lengths {
                    let probe_ty = self.ast.types.constant_array(probed.elem_ty, len, None);
                    probe_args[probed.set_arg_idx] =
                        ArgInfo::of_type(probe_ty, ValueCategory::LValue);
                    let Some(probe_win) =
                        self.probe_call_once(cands, adl_found, *explicit, &probe_args, *loc, *poi)
                    else {
                        return StringizedCallCheck::LengthObserved;
                    };
                    if !self.winners_equivalent(
                        &orig_winner,
                        &probe_win,
                        probed.set_arg_idx,
                        probed.from_cond_op,
                    ) {
                        return StringizedCallCheck::LengthObserved;
                    }
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::MemberCall { object, cands, explicit, args, winner, loc, poi } => {
                if args.iter().any(|a| a.list.is_some()) {
                    return StringizedCallCheck::Unknown;
                }
                let orig_winner = if winner.ics.is_empty() {
                    let Some(w) =
                        self.probe_member_once(*object, cands, *explicit, args, *loc, *poi)
                    else {
                        return StringizedCallCheck::Unknown;
                    };
                    w
                } else {
                    winner.clone()
                };
                // `add_candidate_body` always pushes an object ICS at slot 0
                // whenever `set.object.is_some()` (including static and
                // explicit-object methods), so argument `k` sits at slot `k + 1`.
                let ics_slot = probed.set_arg_idx + 1;
                if !probed.from_cond_op
                    && !orig_winner.ics.get(ics_slot).is_some_and(ics_decays_array)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                let lengths = self.collect_probe_lengths(
                    probed,
                    cands.iter().map(|&(d, _)| d),
                    probed.set_arg_idx,
                    false,
                );
                let mut probe_args = args.clone();
                for len in lengths {
                    let probe_ty = self.ast.types.constant_array(probed.elem_ty, len, None);
                    probe_args[probed.set_arg_idx] =
                        ArgInfo::of_type(probe_ty, ValueCategory::LValue);
                    let Some(probe_win) =
                        self.probe_member_once(*object, cands, *explicit, &probe_args, *loc, *poi)
                    else {
                        return StringizedCallCheck::LengthObserved;
                    };
                    if !self.winners_equivalent(
                        &orig_winner,
                        &probe_win,
                        ics_slot,
                        probed.from_cond_op,
                    ) {
                        return StringizedCallCheck::LengthObserved;
                    }
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::Operator {
                form,
                op,
                extra,
                reversible,
                overloadable,
                member_only,
                ops,
                object,
                args,
                nonmember_cands,
                winner,
                loc,
            } => {
                if args.iter().any(|a| a.list.is_some()) {
                    return StringizedCallCheck::Unknown;
                }
                if !probed.from_cond_op
                    && !winner.ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                let mut all_cands: Vec<DeclId> =
                    nonmember_cands.iter().map(|&(d, _, _)| d).collect();
                if *overloadable
                    && let Some(&first_op) = ops.first()
                    && let Some(c) = self.operand_class(first_op)
                    && let Some(def) = self.ast.definition(c)
                {
                    for name in [Some(*op), *extra].into_iter().flatten() {
                        let found = self.lookup_in_class_dn(
                            def,
                            kiln_ast::names::DeclName::operator(name),
                            crate::lookup::LookupKind::Ordinary,
                        );
                        all_cands.extend(found.decls);
                    }
                }
                let lengths = self.collect_probe_lengths(
                    probed,
                    all_cands.into_iter(),
                    probed.set_arg_idx,
                    true,
                );
                for len in lengths {
                    let probe_ty = self.ast.types.constant_array(probed.elem_ty, len, None);
                    let probe_info = ArgInfo::of_type(probe_ty, ValueCategory::LValue);
                    let (mut probe_obj, mut probe_args) = (*object, args.clone());
                    if probed.set_arg_idx == 0 {
                        probe_obj = probe_info;
                    } else {
                        probe_args[probed.set_arg_idx - 1] = probe_info;
                    }
                    let Some(probe_win) = self.probe_oper_once(
                        *form,
                        *op,
                        *extra,
                        *reversible,
                        *overloadable,
                        *member_only,
                        ops,
                        probe_obj,
                        &probe_args,
                        nonmember_cands,
                        *loc,
                    ) else {
                        return StringizedCallCheck::LengthObserved;
                    };
                    if !self.winners_equivalent(
                        winner,
                        &probe_win,
                        probed.set_arg_idx,
                        probed.from_cond_op,
                    ) {
                        return StringizedCallCheck::LengthObserved;
                    }
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::Construct {
                class,
                style,
                actual_ctor,
                no_udc,
                args,
                winner,
                loc,
            } => {
                if args.iter().any(|a| a.list.is_some()) {
                    return StringizedCallCheck::Unknown;
                }
                if !probed.from_cond_op
                    && !winner.ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                let def = self.ast.definition(*class).unwrap_or(*class);
                let ctors: Vec<DeclId> = self.ast.constructors(def).iter().collect();
                let lengths = self.collect_probe_lengths(
                    probed,
                    ctors.into_iter(),
                    probed.set_arg_idx,
                    false,
                );
                let mut probe_args = args.clone();
                for len in lengths {
                    let probe_ty = self.ast.types.constant_array(probed.elem_ty, len, None);
                    probe_args[probed.set_arg_idx] =
                        ArgInfo::of_type(probe_ty, ValueCategory::LValue);
                    let (probe_set, probe_out) = self.probe_ctor_overload(
                        *class,
                        &probe_args,
                        *style,
                        *actual_ctor,
                        *no_udc,
                        *loc,
                    );
                    let probe_win = match probe_out {
                        OvlOutcome::Success(b) => Some(Self::snapshot_winner(&probe_set, b)),
                        _ => None,
                    };
                    self.end_set(probe_set);
                    let Some(probe_win) = probe_win else {
                        return StringizedCallCheck::LengthObserved;
                    };
                    if !self.winners_equivalent(
                        winner,
                        &probe_win,
                        probed.set_arg_idx,
                        probed.from_cond_op,
                    ) {
                        return StringizedCallCheck::LengthObserved;
                    }
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::FnProto { fn_ty, args } => {
                let Some(proto) = self.ast.types.proto(*fn_ty) else {
                    return StringizedCallCheck::Unknown;
                };
                if proto.info().no_proto() {
                    return StringizedCallCheck::Unknown;
                }
                let params: Vec<QualType> = self.ast.types.params(proto).to_vec();
                let Some(&param_ty) = params.get(probed.set_arg_idx) else {
                    return if proto.info().variadic() {
                        StringizedCallCheck::Decays
                    } else {
                        StringizedCallCheck::Unknown
                    };
                };
                let orig_arg = args[probed.set_arg_idx];
                let orig_ics = self.try_implicit_conversion(&orig_arg, param_ty, IcsOptions::NONE);
                if orig_ics.is_bad() {
                    return StringizedCallCheck::Unknown;
                }
                if !probed.from_cond_op && !ics_decays_array(&orig_ics) {
                    return StringizedCallCheck::LengthObserved;
                }
                let mut lengths = base_probe_lengths(probed);
                self.collect_param_array_bounds(param_ty, true, &mut lengths);
                dedup_lengths(&mut lengths, probed.orig_len, probed.from_cond_op);
                for len in lengths {
                    let probe_ty = self.ast.types.constant_array(probed.elem_ty, len, None);
                    let probe_arg = ArgInfo::of_type(probe_ty, ValueCategory::LValue);
                    let probe_ics =
                        self.try_implicit_conversion(&probe_arg, param_ty, IcsOptions::NONE);
                    if probe_ics.is_bad()
                        || !ics_decays_array(&probe_ics)
                        || !same_ics_ranking(
                            &self.ast,
                            &orig_ics,
                            &probe_ics,
                            true,
                            probed.from_cond_op,
                        )
                    {
                        return StringizedCallCheck::LengthObserved;
                    }
                }
                StringizedCallCheck::Decays
            }
        }
    }

    fn probe_call_once(
        &mut self,
        cands: &[(DeclId, DeclId)],
        adl_found: &[DeclId],
        explicit: Option<ArgListId>,
        args: &[ArgInfo],
        loc: Loc,
        poi: Loc,
    ) -> Option<WinnerSnapshot> {
        let mut set = self.begin_set(SetKind::Normal, loc);
        self.defer_templates(&mut set);
        set.args.extend_from_slice(args);
        for &(d, f) in cands {
            if self.kind_of(d) == DeclKind::FunctionTemplate {
                if set.two_phase && explicit.is_none() {
                    set.deferred.push(super::defer::Deferred::Template {
                        ft: d,
                        found: f,
                        kind: CandidateKind::Function,
                        first_opts: IcsOptions::NONE,
                        loc,
                        poi: Some(poi),
                        adl_only: adl_found.contains(&d),
                    });
                    continue;
                }
                let saved_poi = self.templ.deduce_poi.replace(poi);
                self.add_template_candidate(
                    &mut set,
                    d,
                    f,
                    explicit,
                    CandidateKind::Function,
                    IcsOptions::NONE,
                    loc,
                );
                self.templ.deduce_poi = saved_poi;
            } else {
                self.add_candidate(&mut set, d, f, CandidateKind::Function, IcsOptions::NONE);
            }
            if adl_found.contains(&d)
                && let Some(c) = set.cands.last_mut()
            {
                c.adl_only = true;
            }
        }
        let out = self.resolve_set(&mut set);
        let win = match out {
            OvlOutcome::Success(b) => Some(Self::snapshot_winner(&set, b)),
            _ => None,
        };
        self.end_set(set);
        win
    }

    fn probe_member_once(
        &mut self,
        object: ArgInfo,
        cands: &[(DeclId, DeclId)],
        explicit: Option<ArgListId>,
        args: &[ArgInfo],
        loc: Loc,
        poi: Option<Loc>,
    ) -> Option<WinnerSnapshot> {
        let mut set = self.begin_set(SetKind::Normal, loc);
        self.defer_templates(&mut set);
        set.object = Some(object);
        set.args.extend_from_slice(args);
        for &(d, f) in cands {
            if self.is_invalid_candidate(d) {
                continue;
            }
            if self.kind_of(d) == DeclKind::FunctionTemplate {
                if set.two_phase && explicit.is_none() {
                    set.deferred.push(super::defer::Deferred::Template {
                        ft: d,
                        found: f,
                        kind: CandidateKind::Method,
                        first_opts: IcsOptions::NONE,
                        loc,
                        poi,
                        adl_only: false,
                    });
                    continue;
                }
                let saved_poi = std::mem::replace(&mut self.templ.deduce_poi, poi);
                self.add_template_candidate(
                    &mut set,
                    d,
                    f,
                    explicit,
                    CandidateKind::Method,
                    IcsOptions::NONE,
                    loc,
                );
                self.templ.deduce_poi = saved_poi;
                continue;
            }
            if explicit.is_some() {
                continue;
            }
            let n = set.cands.len();
            self.add_candidate(&mut set, d, f, CandidateKind::Method, IcsOptions::NONE);
            if self.kind_of(d) == DeclKind::CXXConversion
                && let Some((_, info)) = self.ast.spec_info(d)
                && let Some(c) = set.cands.get_mut(n)
            {
                c.template = Some(info.template);
            }
        }
        let out = self.resolve_set(&mut set);
        let win = match out {
            OvlOutcome::Success(b) => Some(Self::snapshot_winner(&set, b)),
            _ => None,
        };
        self.end_set(set);
        win
    }

    fn winners_equivalent(
        &self,
        orig: &WinnerSnapshot,
        probe: &WinnerSnapshot,
        probed_ics_slot: usize,
        from_cond_op: bool,
    ) -> bool {
        if orig.kind != probe.kind || orig.rewrite != probe.rewrite {
            return false;
        }
        match (orig.decl, probe.decl) {
            (Some(a), Some(b)) => {
                if self.ast.first(a) != self.ast.first(b) {
                    return false;
                }
            }
            (None, None) => {}
            _ => return false,
        }
        if orig.ics.len() != probe.ics.len() {
            return false;
        }
        let Some(p_ics) = probe.ics.get(probed_ics_slot) else {
            return false;
        };
        if !ics_decays_array(p_ics) {
            return false;
        }
        for (i, (a, b)) in orig.ics.iter().zip(&probe.ics).enumerate() {
            let is_probed = i == probed_ics_slot;
            if !same_ics_ranking(&self.ast, a, b, is_probed, is_probed && from_cond_op) {
                return false;
            }
        }
        true
    }

    fn collect_probe_lengths(
        &self,
        probed: &ProbedArg,
        cands: impl Iterator<Item = DeclId>,
        set_arg_idx: usize,
        is_oper: bool,
    ) -> Vec<u64> {
        let mut lengths = base_probe_lengths(probed);
        for d in cands {
            let resolved = self.unwrap_probe_cand(d);
            let Some(ty) = self.ast.decls.get(resolved).ty() else { continue };
            let Some(proto) = self.ast.types.proto(ty) else { continue };
            let params = self.ast.types.params(proto);
            let param_idx = if is_oper {
                if self.kind_of(resolved) == DeclKind::CXXMethod
                    && !self.has_explicit_object(resolved)
                {
                    let Some(idx) = set_arg_idx.checked_sub(1) else { continue };
                    idx
                } else {
                    set_arg_idx
                }
            } else if self.has_explicit_object(resolved) {
                set_arg_idx + 1
            } else {
                set_arg_idx
            };
            if let Some(&pty) = params.get(param_idx) {
                self.collect_param_array_bounds(pty, true, &mut lengths);
            }
            if is_oper && params.len() == 2 {
                // Reversed C++20 comparison operators swap operands 0 and 1.
                for &pty in params {
                    self.collect_param_array_bounds(pty, true, &mut lengths);
                }
            }
        }
        dedup_lengths(&mut lengths, probed.orig_len, probed.from_cond_op);
        lengths
    }

    fn unwrap_probe_cand(&self, mut d: DeclId) -> DeclId {
        for _ in 0..8 {
            match self.kind_of(d) {
                DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                    if let Some(t) = self.ast.using_target(d) {
                        d = t;
                    } else {
                        break;
                    }
                }
                DeclKind::FunctionTemplate => {
                    if let Some(p) = self.ast.template_info(d).and_then(|ti| ti.pattern) {
                        d = p;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        d
    }

    fn collect_param_array_bounds(
        &self,
        param_ty: QualType,
        allow_user_conv: bool,
        out: &mut Vec<u64>,
    ) {
        match self.ast.types.canonical_view(param_ty) {
            TypeView::ConstantArray(arr) => out.push(arr.size),
            TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => {
                match self.ast.types.canonical_view(inner) {
                    TypeView::ConstantArray(arr) => out.push(arr.size),
                    TypeView::Record(rec) if allow_user_conv => {
                        self.collect_ctor_array_bounds(rec, out);
                    }
                    _ => {}
                }
            }
            TypeView::Record(rec) if allow_user_conv => {
                self.collect_ctor_array_bounds(rec, out);
            }
            _ => {}
        }
    }

    fn collect_ctor_array_bounds(&self, rec: DeclId, out: &mut Vec<u64>) {
        let def = self.ast.definition(rec).unwrap_or(rec);
        for cand in self.ast.constructors(def).iter() {
            let ctor = self.unwrap_probe_cand(cand);
            if self.ast.decls.function(ctor).is_some_and(|f| f.spec.is_explicit()) {
                continue;
            }
            let Some(ty) = self.ast.decls.get(ctor).ty() else { continue };
            let Some(proto) = self.ast.types.proto(ty) else { continue };
            if let Some(&p0) = self.ast.types.params(proto).first() {
                self.collect_param_array_bounds(p0, false, out);
            }
        }
    }
}

fn base_probe_lengths(probed: &ProbedArg) -> Vec<u64> {
    let n = probed.orig_len;
    let mut lengths = vec![
        1,
        n.saturating_sub(1).max(1),
        n.saturating_add(1),
        n.saturating_add(7),
        n.saturating_add(64),
    ];
    if let Some(extra) = probed.extra_len {
        lengths.push(extra);
    }
    lengths
}

fn dedup_lengths(lengths: &mut Vec<u64>, orig_len: u64, keep_orig: bool) {
    lengths.retain(|&m| m > 0 && (keep_orig || m != orig_len));
    lengths.sort_unstable();
    lengths.dedup();
}

const fn join_call_check(a: StringizedCallCheck, b: StringizedCallCheck) -> StringizedCallCheck {
    match (a, b) {
        (StringizedCallCheck::LengthObserved, _) | (_, StringizedCallCheck::LengthObserved) => {
            StringizedCallCheck::LengthObserved
        }
        (StringizedCallCheck::Unknown, _) | (_, StringizedCallCheck::Unknown) => {
            StringizedCallCheck::Unknown
        }
        (StringizedCallCheck::Decays, StringizedCallCheck::Decays) => StringizedCallCheck::Decays,
    }
}

fn ics_decays_array(ics: &Ics) -> bool {
    match ics {
        Ics::Standard(sc) => sc.first == FirstStep::ArrayToPointer,
        Ics::UserDefined(uc) => uc.before.first == FirstStep::ArrayToPointer,
        Ics::Ellipsis => true,
        Ics::Ambiguous { .. } | Ics::Bad(_) => false,
    }
}

fn same_scs_ranking(
    a: &StandardConversion,
    b: &StandardConversion,
    is_probed: bool,
    allow_pointer_to_array_first_step: bool,
) -> bool {
    let first_ok = a.first == b.first
        || (allow_pointer_to_array_first_step
            && a.first == FirstStep::Identity
            && b.first == FirstStep::ArrayToPointer);
    let from_ok = is_probed || a.from == b.from;
    first_ok
        && from_ok
        && a.second == b.second
        && a.third == b.third
        && a.to_types == b.to_types
        && a.null_pointer == b.null_pointer
        && a.fixed_enum == b.fixed_enum
        && a.rb == b.rb
        && a.std_init_list == b.std_init_list
        && a.list_array == b.list_array
        && a.deprecated_string == b.deprecated_string
}

fn same_ics_ranking(
    ast: &kiln_ast::Ast,
    a: &Ics,
    b: &Ics,
    is_probed: bool,
    allow_pointer_to_array_first_step: bool,
) -> bool {
    match (a, b) {
        (Ics::Standard(sa), Ics::Standard(sb)) => {
            same_scs_ranking(sa, sb, is_probed, allow_pointer_to_array_first_step)
        }
        (Ics::UserDefined(ua), Ics::UserDefined(ub)) => {
            ua.via == ub.via
                && ua.func.map(|d| ast.first(d)) == ub.func.map(|d| ast.first(d))
                && same_scs_ranking(
                    &ua.before,
                    &ub.before,
                    is_probed,
                    allow_pointer_to_array_first_step,
                )
                && same_scs_ranking(&ua.after, &ub.after, false, false)
        }
        (Ics::Ellipsis, Ics::Ellipsis) => true,
        _ => false,
    }
}
