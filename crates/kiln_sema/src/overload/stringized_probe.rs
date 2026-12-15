//! Overload-resolution and CTAD array-type sensitivity checks for macro-spelled
//! string-literal arguments (spec/ast.md "Namespace qualifier edits at a
//! written site", WP-5330).
//!
//! Respelling a macro argument that is also stringized (`#param`) changes the
//! length of the resulting string literal (`const CharT[N]` -> `const CharT[M]`).
//! Rather than sampling a finite set of lengths or rebuilding overload sets
//! outside sema, we capture sema's recorded candidate sets for calls, member
//! calls, overloaded operators, constructors, and CTAD deduction guides
//! (`[over.match.class.deduct]`) when written-reference recording is active.
//!
//! A call, operator, constructor, or CTAD landing certifies `Decays` only when:
//! 1. The selected candidate's conversion sequence decays the literal to a
//!    pointer (`[conv.array]`), and
//! 2. No candidate in sema's recorded set (viable or non-viable) can deduce or
//!    bind from the literal's array type (`const CharT(&)[M]`, `const T(&)[N]`,
//!    `const T&`, `T&&`, parameter packs of references, UDC converting
//!    constructors, or unrecognized dependent parameter types).
//!
//! When the selected candidate itself observes the array bound, the verdict is
//! `LengthObserved`. When any competing candidate (or braced/unrecorded form)
//! could observe the array type, the verdict fails closed as `Unknown`.

use kiln_ast::StringizedCallCheck;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::names::OverloadedOperator as OO;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, QualType};

use super::{Ics, OverloadCandidateSet, OvlOutcome};
use crate::Sema;
use crate::conv::FirstStep;
use crate::init::{InitList, InitValue};

/// Sentinel argument index in `ast.stringized_call_checks` recording a CTAD
/// deduction-guide verdict keyed by the macro-spelled `StringLiteral` `ExprId`.
pub const CTAD_CHECK_SLOT: u32 = u32::MAX;

/// One macro-spelled string-literal argument (or conditional arm carrying one)
/// recorded in a resolved call, operator, or constructor.
#[derive(Clone, Debug)]
pub(crate) struct ProbedArg {
    /// Index in the final AST call/construct expression's argument list
    /// (`ast.exprs.call_args(expr)` or `ast.exprs.construct_args(expr)`).
    pub ast_arg_idx: u32,
    /// Index in the candidate set's operands (`0` = first operand for
    /// `Operator`; `k` = argument `k` for `Call`/`MemberCall`/`Construct`/
    /// `FnProto`).
    pub set_arg_idx: usize,
    /// True when the expression passed to the call/ctor was a conditional
    /// operator whose pre-edit type had already decayed to a pointer (so its
    /// post-edit type could flip back to `const CharT(&)[M]` if both arms
    /// match length).
    pub from_cond_op: bool,
}

/// Complete candidate-set metadata captured at the original sema resolution
/// site for end-of-TU array-type sensitivity verification.
#[derive(Clone, Debug)]
pub(crate) enum PendingProbeKind {
    /// Non-member / ADL / qualified / single-function call (`call.rs`, `expr.rs`).
    Call {
        cands: Vec<DeclId>,
        num_args: usize,
        /// `None` on the single-candidate fast path (checked via parameter type).
        winner_ics: Option<Vec<Ics>>,
    },
    /// Member function call (`member.rs`, `member_expr.rs`).
    MemberCall {
        cands: Vec<DeclId>,
        num_args: usize,
        /// `set.ics_of(best)` (slot 0 is object, slot `k + 1` is arg `k`).
        winner_ics: Vec<Ics>,
    },
    /// Overloaded operator or functor `operator()` call (`oper.rs`).
    Operator {
        op: OO,
        extra: Option<OO>,
        reversible: bool,
        ops: Vec<ExprId>,
        num_operands: usize,
        nonmember_cands: Vec<DeclId>,
        /// `set.ics_of(best)` (slot 0 is LHS/object, slot `k` is operand `k`).
        winner_ics: Vec<Ics>,
    },
    /// Constructor selection (`ctor_select.rs`, `construct.rs`).
    Construct { class: DeclId, num_args: usize, winner_ics: Vec<Ics> },
    /// Indirect call through a function pointer or pointer-to-member function.
    FnProto { fn_ty: QualType },
}

/// Transient per-TU scratch holding queued array-type sensitivity checks for
/// macro-spelled string-literal arguments (not serialized in PCH/BMI snapshots).
#[derive(Default, Debug)]
pub(crate) struct StringizedProbeScratch {
    pub probes: Vec<PendingStringizedCall>,
    pub pending_call: Option<PendingStringizedCall>,
    pub pending_ctor: Option<PendingStringizedCall>,
}

/// One resolved call, operator, or constructor queued for end-of-TU inspection.
#[derive(Clone, Debug)]
pub(crate) struct PendingStringizedCall {
    pub call_expr: Option<ExprId>,
    pub probed_args: Vec<ProbedArg>,
    pub kind: PendingProbeKind,
}

impl Sema<'_, '_> {
    /// Returns all `(lit_expr, from_cond_op)` pairs when `e` is a macro-spelled
    /// `StringLiteral` (through transparent wrappers) or a conditional operator
    /// with one or more macro-spelled `StringLiteral` arms.
    pub(crate) fn macro_string_literal_lits(&self, mut e: ExprId) -> Vec<(ExprId, bool)> {
        for _ in 0..16 {
            let node = self.ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral => {
                    if node.loc().is_macro()
                        && matches!(
                            self.ast.types.canonical_view(node.ty()),
                            TypeView::ConstantArray(_)
                        )
                    {
                        return vec![(e, false)];
                    }
                    return Vec::new();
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
                    let mut out = Vec::new();
                    for arm in [t, f] {
                        if let Some(lit) = self.macro_string_arm_lit(arm) {
                            out.push((lit, true));
                        }
                    }
                    return out;
                }
                ExprKind::BinaryConditionalOperator => {
                    let [common, _, t, f] =
                        self.ast.exprs.binary_conditional_operands(e, &self.ast.lists);
                    let mut out = Vec::new();
                    for arm in [common, t, f] {
                        if let Some(lit) = self.macro_string_arm_lit(arm)
                            && !out.iter().any(|&(l, _)| l == lit)
                        {
                            out.push((lit, true));
                        }
                    }
                    return out;
                }
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    fn macro_string_arm_lit(&self, mut e: ExprId) -> Option<ExprId> {
        for _ in 0..16 {
            let node = self.ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral if node.loc().is_macro() => {
                    return matches!(
                        self.ast.types.canonical_view(node.ty()),
                        TypeView::ConstantArray(_)
                    )
                    .then_some(e);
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
            let lits = self.macro_string_literal_lits(arg);
            if let Some(&(_, from_cond_op)) = lits.first() {
                out.push(ProbedArg {
                    ast_arg_idx: ast_offset + u32::try_from(i).unwrap_or(u32::MAX),
                    set_arg_idx: set_offset + i,
                    from_cond_op,
                });
            }
        }
        out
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

    /// Records a CTAD deduction-guide check (`[over.match.class.deduct]`) for
    /// any macro-spelled string literal participating in `args` / `braced`.
    pub(crate) fn record_ctad_stringized_check(
        &mut self,
        args: &[ExprId],
        braced: &[Option<InitList>],
        guides: &[DeclId],
        set: &OverloadCandidateSet,
        out: OvlOutcome,
    ) {
        if !self.records_written_refs() {
            return;
        }
        let has_braced = braced.iter().any(Option::is_some);
        for (i, &arg) in args.iter().enumerate() {
            let lits = self.macro_string_literal_lits(arg);
            if lits.is_empty() {
                continue;
            }
            let check = if has_braced {
                StringizedCallCheck::Unknown
            } else {
                let winner_observes = matches!(out, OvlOutcome::Success(b)
                    if !set.ics_of(b).get(i).is_some_and(ics_decays_array));
                let any_from_cond = lits.iter().any(|&(_, c)| c);
                if !any_from_cond && winner_observes {
                    StringizedCallCheck::LengthObserved
                } else if guides
                    .iter()
                    .any(|&g| self.cand_is_array_type_sensitive(g, i, args.len(), false, false))
                {
                    StringizedCallCheck::Unknown
                } else {
                    StringizedCallCheck::Decays
                }
            };
            if check != StringizedCallCheck::Decays {
                for (lit, _) in lits {
                    self.record_stringized_check(lit, CTAD_CHECK_SLOT, check);
                }
            }
        }
        // Any macro-spelled string literal inside a braced CTAD sub-argument
        // fails closed as `Unknown`.
        for list in braced.iter().flatten() {
            self.record_ctad_init_list_unknown(list);
        }
    }

    /// Records `Unknown` for any macro-spelled string literal inside a
    /// phase-1 `std::initializer_list` CTAD deduction (`[over.match.list]/1.1`).
    pub(crate) fn record_ctad_init_list_unknown(&mut self, list: &InitList) {
        if !self.records_written_refs() {
            return;
        }
        let mut stack = vec![list];
        while let Some(cur) = stack.pop() {
            for item in &cur.items {
                match &item.value {
                    InitValue::Expr(e) => {
                        for (lit, _) in self.macro_string_literal_lits(*e) {
                            self.record_stringized_check(
                                lit,
                                CTAD_CHECK_SLOT,
                                StringizedCallCheck::Unknown,
                            );
                        }
                    }
                    InitValue::List(sub) => stack.push(sub),
                }
            }
        }
    }

    fn record_stringized_check(&mut self, expr: ExprId, slot: u32, check: StringizedCallCheck) {
        self.ast
            .stringized_call_checks
            .entry((expr, slot))
            .and_modify(|cur| *cur = join_call_check(*cur, check))
            .or_insert(check);
    }

    /// Evaluates every queued macro-spelled string-literal call, member call,
    /// operator, constructor, and function-pointer probe and stores verdicts in
    /// `self.ast.stringized_call_checks` (WP-5330).
    pub fn finalize_stringized_call_checks(&mut self) {
        if self.written_walk_prov.stringized_probes.probes.is_empty() {
            return;
        }
        let probes = std::mem::take(&mut self.written_walk_prov.stringized_probes.probes);
        for probe in probes {
            let Some(call_expr) = probe.call_expr else { continue };
            for arg in &probe.probed_args {
                let check = self.evaluate_stringized_probe(&probe.kind, arg);
                self.record_stringized_check(call_expr, arg.ast_arg_idx, check);
            }
        }
    }

    fn evaluate_stringized_probe(
        &self,
        kind: &PendingProbeKind,
        probed: &ProbedArg,
    ) -> StringizedCallCheck {
        match kind {
            PendingProbeKind::Call { cands, num_args, winner_ics } => {
                if let Some(ics) = winner_ics {
                    if !probed.from_cond_op
                        && !ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
                    {
                        return StringizedCallCheck::LengthObserved;
                    }
                } else if !probed.from_cond_op
                    && cands.len() == 1
                    && self.single_cand_binds_array(cands[0], probed.set_arg_idx)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                if cands.iter().any(|&d| {
                    self.cand_is_array_type_sensitive(
                        d,
                        probed.set_arg_idx,
                        *num_args,
                        false,
                        false,
                    )
                }) {
                    return StringizedCallCheck::Unknown;
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::MemberCall { cands, num_args, winner_ics } => {
                // `add_candidate_body` pushes the object ICS at slot 0 whenever
                // `set.object.is_some()`, so argument `k` sits at slot `k + 1`.
                let ics_slot = probed.set_arg_idx + 1;
                if !probed.from_cond_op && !winner_ics.get(ics_slot).is_some_and(ics_decays_array) {
                    return StringizedCallCheck::LengthObserved;
                }
                if cands.iter().any(|&d| {
                    self.cand_is_array_type_sensitive(
                        d,
                        probed.set_arg_idx,
                        *num_args,
                        false,
                        false,
                    )
                }) {
                    return StringizedCallCheck::Unknown;
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::Operator {
                op,
                extra,
                reversible,
                ops,
                num_operands,
                nonmember_cands,
                winner_ics,
            } => self.evaluate_operator_probe(
                *op,
                *extra,
                *reversible,
                ops,
                *num_operands,
                nonmember_cands,
                winner_ics,
                probed,
            ),
            PendingProbeKind::Construct { class, num_args, winner_ics } => {
                if !probed.from_cond_op
                    && !winner_ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
                {
                    return StringizedCallCheck::LengthObserved;
                }
                let def = self.ast.definition(*class).unwrap_or(*class);
                if self.ast.constructors(def).iter().any(|d| {
                    self.cand_is_array_type_sensitive(
                        d,
                        probed.set_arg_idx,
                        *num_args,
                        false,
                        false,
                    )
                }) {
                    return StringizedCallCheck::Unknown;
                }
                StringizedCallCheck::Decays
            }
            PendingProbeKind::FnProto { fn_ty } => self.evaluate_fn_proto_probe(*fn_ty, probed),
        }
    }

    fn evaluate_fn_proto_probe(&self, fn_ty: QualType, probed: &ProbedArg) -> StringizedCallCheck {
        let Some(proto) = self.ast.types.proto(fn_ty) else {
            return StringizedCallCheck::Unknown;
        };
        if proto.info().no_proto() {
            return StringizedCallCheck::Unknown;
        }
        let params = self.ast.types.params(proto);
        let Some(&param_ty) = params.get(probed.set_arg_idx) else {
            return if proto.info().variadic() {
                StringizedCallCheck::Decays
            } else {
                StringizedCallCheck::Unknown
            };
        };
        if !probed.from_cond_op && self.param_binds_array_ref(param_ty) {
            return StringizedCallCheck::LengthObserved;
        }
        if self.param_ty_is_array_type_sensitive(param_ty, false, true) {
            return StringizedCallCheck::Unknown;
        }
        StringizedCallCheck::Decays
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "unpacks PendingProbeKind::Operator fields without extra wrapper struct"
    )]
    fn evaluate_operator_probe(
        &self,
        op: OO,
        extra: Option<OO>,
        reversible: bool,
        ops: &[ExprId],
        num_operands: usize,
        nonmember_cands: &[DeclId],
        winner_ics: &[Ics],
        probed: &ProbedArg,
    ) -> StringizedCallCheck {
        if !probed.from_cond_op && !winner_ics.get(probed.set_arg_idx).is_some_and(ics_decays_array)
        {
            return StringizedCallCheck::LengthObserved;
        }
        if nonmember_cands.iter().any(|&d| {
            self.cand_is_array_type_sensitive(d, probed.set_arg_idx, num_operands, true, reversible)
        }) {
            return StringizedCallCheck::Unknown;
        }
        if self.member_operator_cands_sensitive(
            ops.first().copied(),
            op,
            extra,
            probed.set_arg_idx,
            num_operands,
            reversible,
        ) {
            return StringizedCallCheck::Unknown;
        }
        if reversible
            && self.member_operator_cands_sensitive(
                ops.get(1).copied(),
                op,
                extra,
                probed.set_arg_idx,
                num_operands,
                true,
            )
        {
            return StringizedCallCheck::Unknown;
        }
        StringizedCallCheck::Decays
    }

    fn member_operator_cands_sensitive(
        &self,
        operand: Option<ExprId>,
        op: OO,
        extra: Option<OO>,
        set_arg_idx: usize,
        num_operands: usize,
        reversible: bool,
    ) -> bool {
        let Some(expr) = operand else { return false };
        let Some(class) = self.operand_class(expr) else { return false };
        let Some(def) = self.ast.definition(class) else { return false };
        for name in [Some(op), extra].into_iter().flatten() {
            let found = self.lookup_in_class_dn(
                def,
                kiln_ast::names::DeclName::operator(name),
                crate::lookup::LookupKind::Ordinary,
            );
            if found.decls.iter().any(|&d| {
                self.cand_is_array_type_sensitive(d, set_arg_idx, num_operands, true, reversible)
            }) {
                return true;
            }
        }
        if op == OO::Call && self.surrogate_call_sensitive(expr, set_arg_idx) {
            return true;
        }
        false
    }

    /// Checks surrogate call functions (`operator Ret(*)(...)` / reference to
    /// function) on `expr` for functor call `obj(args...)` where `set_arg_idx >= 1`.
    fn surrogate_call_sensitive(&self, expr: ExprId, set_arg_idx: usize) -> bool {
        let Some(arg_idx) = set_arg_idx.checked_sub(1) else { return false };
        for (_, conv) in self.conversion_functions(self.ety(expr)) {
            let (resolved, is_tmpl) = self.unwrap_probe_cand(conv);
            if is_tmpl {
                return true;
            }
            let Some(ty) = self.ast.decls.get(resolved).ty() else { return true };
            let Some(proto) = self.ast.types.proto(ty) else { return true };
            let (TypeView::Pointer(ret) | TypeView::LValueRef(ret) | TypeView::RValueRef(ret)) =
                self.ast.types.canonical_view(proto.ret())
            else {
                continue;
            };
            let Some(fn_proto) = self.ast.types.proto(ret) else { continue };
            if fn_proto.info().no_proto() {
                return true;
            }
            if let Some(&pty) = self.ast.types.params(fn_proto).get(arg_idx)
                && self.param_ty_is_array_type_sensitive(pty, false, true)
            {
                return true;
            }
        }
        false
    }

    fn single_cand_binds_array(&self, d: DeclId, set_arg_idx: usize) -> bool {
        let (resolved, _) = self.unwrap_probe_cand(d);
        let Some(ty) = self.ast.decls.get(resolved).ty() else { return false };
        let Some(proto) = self.ast.types.proto(ty) else { return false };
        let param_idx =
            if self.has_explicit_object(resolved) { set_arg_idx + 1 } else { set_arg_idx };
        self.ast
            .types
            .params(proto)
            .get(param_idx)
            .is_some_and(|&pty| self.param_binds_array_ref(pty))
    }

    /// Returns `true` if `cand` (viable or non-viable) can accept the call's
    /// arity and deduce or bind from a string literal's array type at the
    /// probed operand slot.
    fn cand_is_array_type_sensitive(
        &self,
        cand: DeclId,
        set_arg_idx: usize,
        num_args: usize,
        is_oper: bool,
        reversible: bool,
    ) -> bool {
        let (resolved, is_tmpl) = self.unwrap_probe_cand(cand);
        let Some(ty) = self.ast.decls.get(resolved).ty() else { return true };
        let Some(proto) = self.ast.types.proto(ty) else { return true };
        if proto.info().no_proto() {
            return true;
        }
        let params = self.ast.types.params(proto);
        let is_implicit_obj_member = is_oper
            && self.kind_of(resolved) == DeclKind::CXXMethod
            && !self.has_explicit_object(resolved);
        let explicit_arg_count = if is_implicit_obj_member {
            let Some(n) = num_args.checked_sub(1) else { return false };
            n
        } else if !is_oper && self.has_explicit_object(resolved) {
            num_args + 1
        } else {
            num_args
        };
        if !self.cand_accepts_arity(resolved, params, proto.info().variadic(), explicit_arg_count) {
            return false;
        }
        if is_oper && reversible && num_args == 2 {
            // C++20 rewritten/reversed comparisons may pass the probed string
            // literal to either explicit parameter slot.
            return params
                .iter()
                .any(|&pty| self.param_ty_is_array_type_sensitive(pty, is_tmpl, true));
        }
        let param_idx = if is_implicit_obj_member {
            let Some(idx) = set_arg_idx.checked_sub(1) else { return false };
            idx
        } else if !is_oper && self.has_explicit_object(resolved) {
            set_arg_idx + 1
        } else {
            set_arg_idx
        };
        if let Some(&pty) = params.get(param_idx)
            && self.param_ty_is_array_type_sensitive(pty, is_tmpl, true)
        {
            return true;
        }
        // Any parameter pack at or before `param_idx` can absorb `param_idx`.
        for &pty in params.iter().take(param_idx + 1) {
            if matches!(self.ast.types.view(pty.ty()), TypeView::PackExpansion { .. })
                && self.param_ty_is_array_type_sensitive(pty, is_tmpl, true)
            {
                return true;
            }
        }
        false
    }

    fn cand_accepts_arity(
        &self,
        resolved: DeclId,
        params: &[QualType],
        is_variadic: bool,
        num_explicit_args: usize,
    ) -> bool {
        let has_pack = params
            .iter()
            .any(|&p| matches!(self.ast.types.view(p.ty()), TypeView::PackExpansion { .. }));
        if !is_variadic && !has_pack && num_explicit_args > params.len() {
            return false;
        }
        if !has_pack
            && let Some(min) = self.ast.decls.min_args(resolved)
            && num_explicit_args < min
        {
            return false;
        }
        true
    }

    /// Unwraps using-shadows and `FunctionTemplate`s to the underlying function
    /// pattern, returning `(decl, is_template)`.
    fn unwrap_probe_cand(&self, mut d: DeclId) -> (DeclId, bool) {
        let mut is_tmpl = false;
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
                    is_tmpl = true;
                    if let Some(p) = self.ast.template_info(d).and_then(|ti| ti.pattern) {
                        d = p;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        (d, is_tmpl)
    }

    fn param_binds_array_ref(&self, param_ty: QualType) -> bool {
        match self.ast.types.canonical_view(param_ty) {
            TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => matches!(
                self.ast.types.canonical_view(inner),
                TypeView::ConstantArray(_)
                    | TypeView::IncompleteArray(_)
                    | TypeView::VariableArray { .. }
                    | TypeView::DependentSizedArray { .. }
            ),
            _ => false,
        }
    }

    /// Returns `true` if a parameter of type `param_ty` can deduce or bind from
    /// a string literal's array type (`const CharT[N]`), directly or through a
    /// user-defined converting constructor when `allow_udc` is true.
    fn param_ty_is_array_type_sensitive(
        &self,
        param_ty: QualType,
        is_template: bool,
        allow_udc: bool,
    ) -> bool {
        match self.ast.types.canonical_view(param_ty) {
            TypeView::PackExpansion { pattern, .. } => {
                self.param_ty_is_array_type_sensitive(pattern, is_template, allow_udc)
            }
            TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => {
                match self.ast.types.canonical_view(inner) {
                    TypeView::Pointer(_)
                    | TypeView::Builtin(_)
                    | TypeView::BitInt { .. }
                    | TypeView::Enum(_)
                    | TypeView::MemberPointer { .. }
                    | TypeView::Function(_)
                    | TypeView::Complex(_)
                    | TypeView::Atomic(_)
                    | TypeView::Vector { .. } => false,
                    TypeView::TemplateSpecialization { name, alias: false, .. }
                        if is_template
                            && self
                                .ast
                                .types
                                .template_decl(name)
                                .is_some_and(|d| self.kind_of(d) == DeclKind::ClassTemplate) =>
                    {
                        // A deduced class-template specialization parameter
                        // cannot match an array argument (`[temp.deduct.call]/4`).
                        false
                    }
                    TypeView::InjectedClassName { .. } if is_template => false,
                    TypeView::Record(rec) => allow_udc && self.record_has_array_sensitive_ctor(rec),
                    // Array refs (`const char(&)[N]`, `const char(&)[M]`),
                    // reference-to-template-param (`const T&`, `T&&`, `auto&&`),
                    // dependent aliases, and any other dependent types.
                    _ => true,
                }
            }
            TypeView::Record(rec) => allow_udc && self.record_has_array_sensitive_ctor(rec),
            // Non-reference pointers, scalars, and by-value deduced template
            // parameters (`template<class T> void f(T)`) always decay arrays
            // before binding or deduction (`[temp.deduct.call]/2`).
            TypeView::Pointer(_)
            | TypeView::Builtin(_)
            | TypeView::BitInt { .. }
            | TypeView::Enum(_)
            | TypeView::MemberPointer { .. }
            | TypeView::Function(_)
            | TypeView::Complex(_)
            | TypeView::Atomic(_)
            | TypeView::Vector { .. }
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::Auto { .. } => false,
            TypeView::TemplateSpecialization { name, alias: false, .. }
                if is_template
                    && self
                        .ast
                        .types
                        .template_decl(name)
                        .is_some_and(|d| self.kind_of(d) == DeclKind::ClassTemplate) =>
            {
                false
            }
            TypeView::InjectedClassName { .. } if is_template => false,
            _ => true,
        }
    }

    /// Returns `true` if any constructor (including templates and inherited
    /// constructors) of `rec` can accept one argument and deduce or bind from
    /// a string literal's array type.
    fn record_has_array_sensitive_ctor(&self, rec: DeclId) -> bool {
        let def = self.ast.definition(rec).unwrap_or(rec);
        for cand in self.ast.constructors(def).iter() {
            let (ctor, is_tmpl) = self.unwrap_probe_cand(cand);
            let Some(ty) = self.ast.decls.get(ctor).ty() else { return true };
            let Some(proto) = self.ast.types.proto(ty) else { return true };
            if proto.info().no_proto() {
                return true;
            }
            let params = self.ast.types.params(proto);
            if !self.cand_accepts_arity(ctor, params, proto.info().variadic(), 1) {
                continue;
            }
            if let Some(&p0) = params.first()
                && self.param_ty_is_array_type_sensitive(p0, is_tmpl, false)
            {
                return true;
            }
        }
        false
    }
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
