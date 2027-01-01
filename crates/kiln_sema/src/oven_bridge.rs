//! Sema's side of constant evaluation (spec/sema.md §8, spec/oven.md
//! "Integration"): the [`SemaBridge`] the Oven calls back through, and the
//! `Sema` entry points every evaluation site uses.
//!
//! One [`Oven`] lives in each `Sema` (one per translation unit), so
//! compiled bytecode, resolved globals and the memoization cache are
//! shared by every evaluation of the TU. Manifestly constant-evaluated
//! contexts call [`Sema::eval_const`] with the [`EvalContext`] of the
//! construct (recorded in the Oven's statistics and the
//! `-fconstexpr-report`); warnings and other speculative folds call
//! [`Sema::try_fold`], which is silent and unrecorded.

use kiln_ast::consts::{ConstStore, PrintOptions, Scalar};
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::Diag;
use kiln_oven::{
    Budget, EvalContext, EvalFailure, FoldFlags, FoldPolicy, FoldValue, MetaCtx, MetaError, MetaOp,
    MetaOut, Oven, SemaBridge, Subobject, SubobjectId,
};
use kiln_source::{Loc, Span};

use crate::Sema;

mod sealed {
    pub trait Sealed {}
}

/// Trait sealing every return type of `Sema::with_oven` so no new constant
/// evaluator entry point can bypass exact-path answer recording
/// (`R-value`, spec/ast.md §4.3.3, WP-3994 r7).
///
/// Sealed via the private supertrait `sealed::Sealed`: external crates and
/// unauthorized types cannot implement `EvalAnswer`, and any type that does
/// not implement `EvalAnswer` fails to compile if returned through
/// `Sema::with_oven`:
///
/// ```compile_fail,E0277
/// struct Unrecorded(u32);
/// fn bypass(s: &mut kiln_sema::Sema<'_, '_>) -> Unrecorded {
///     kiln_sema::__eval_answer_with_oven_gate(s, || Unrecorded(1))
/// }
/// ```
///
/// ```compile_fail,E0277
/// struct Unrecorded(u32);
/// impl kiln_sema::EvalAnswer for Unrecorded {
///     fn record_eval_answer(&self, _out: &mut kiln_ast::exact_map::DeclAnswers) {}
/// }
/// ```
///
/// **Invariant for `()` and stub answers (`PreparedStub`, `FrameObject`):**
/// these record *only that a call happened* (a fixed tag byte, never an opaque
/// compilation index or frame slot). Every `with_oven` call returning one of
/// these MUST either be purely diagnostic/side-effect-free with respect to
/// declaration semantics (caught by the symmetric error gate on error) or have
/// its semantic outcome returned and recorded by a subsequent `with_oven` /
/// `EvalAnswer` call.
pub trait EvalAnswer: sealed::Sealed {
    /// Folds this constant-evaluation answer into the active reader's answer
    /// buffer (`val_digest` and/or `val_ids`).
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers);
}

impl sealed::Sealed for () {}
impl EvalAnswer for () {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_tag(0x01);
    }
}

impl sealed::Sealed for bool {}
impl EvalAnswer for bool {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_tag(if *self { 0x03 } else { 0x02 });
    }
}

impl sealed::Sealed for u64 {}
impl EvalAnswer for u64 {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_u64(0x04, *self);
    }
}

impl sealed::Sealed for i128 {}
impl EvalAnswer for i128 {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_u128(0x05, *self as u128);
    }
}

impl sealed::Sealed for ConstValueId {}
impl EvalAnswer for ConstValueId {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_tag(0x06);
        out.val_ids.push(*self);
    }
}

impl sealed::Sealed for EvalFailure {}
impl EvalAnswer for EvalFailure {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_u64(0x07, self.kind as u64);
    }
}

impl sealed::Sealed for FoldValue {}
impl EvalAnswer for FoldValue {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_u64(0x08, u64::from(self.flags.bits()));
        self.value.record_eval_answer(out);
    }
}

impl sealed::Sealed for kiln_oven::StaticInitEval {}
impl EvalAnswer for kiln_oven::StaticInitEval {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        match *self {
            Self::Constant(v) => {
                out.mix_val_tag(0x10);
                v.record_eval_answer(out);
            }
            Self::Folded(v) => {
                out.mix_val_tag(0x11);
                v.record_eval_answer(out);
            }
            Self::NotConstant(k) => {
                out.mix_val_u64(0x12, k as u64);
            }
            // No `FailKind` has this number.
            Self::Noted => out.mix_val_u64(0x12, u64::MAX),
        }
    }
}

impl sealed::Sealed for kiln_oven::Overflow {}
impl EvalAnswer for kiln_oven::Overflow {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        // Record only the wrapped value, never `loc` or `ExprId` (which shift
        // across edits).
        out.mix_val_u128(0x13, self.value as u128);
    }
}

impl sealed::Sealed for kiln_oven::FrameObject {}
impl EvalAnswer for kiln_oven::FrameObject {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        // Record presence only, never the opaque frame slot index.
        out.mix_val_tag(0x14);
    }
}

impl sealed::Sealed for Vec<u8> {}
impl EvalAnswer for Vec<u8> {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_bytes(0x15, self);
    }
}

impl sealed::Sealed for Vec<kiln_oven::Overflow> {}
impl EvalAnswer for Vec<kiln_oven::Overflow> {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_u64(0x16, self.len() as u64);
        for item in self {
            item.record_eval_answer(out);
        }
    }
}

impl<T: sealed::Sealed> sealed::Sealed for Option<T> {}
impl<T: EvalAnswer> EvalAnswer for Option<T> {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        match self {
            None => out.mix_val_tag(0x20),
            Some(v) => {
                out.mix_val_tag(0x21);
                v.record_eval_answer(out);
            }
        }
    }
}

impl<T: sealed::Sealed, E: sealed::Sealed> sealed::Sealed for Result<T, E> {}
impl<T: EvalAnswer, E: EvalAnswer> EvalAnswer for Result<T, E> {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        match self {
            Ok(v) => {
                out.mix_val_tag(0x22);
                v.record_eval_answer(out);
            }
            Err(e) => {
                out.mix_val_tag(0x23);
                e.record_eval_answer(out);
            }
        }
    }
}

impl<A: sealed::Sealed, B: sealed::Sealed> sealed::Sealed for (A, B) {}
impl<A: EvalAnswer, B: EvalAnswer> EvalAnswer for (A, B) {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        self.0.record_eval_answer(out);
        self.1.record_eval_answer(out);
    }
}

/// Wrapper for `Oven::prepare_int_eval`'s compiled stub handle so its raw
/// compilation index (which depends on how many functions compiled earlier in
/// the TU) is never hashed into `val_digest`.
struct PreparedStub(u32);

impl sealed::Sealed for PreparedStub {}
impl EvalAnswer for PreparedStub {
    #[inline]
    fn record_eval_answer(&self, out: &mut kiln_ast::exact_map::DeclAnswers) {
        out.mix_val_tag(0x24);
    }
}

/// Hidden test-only gate forwarding directly to the real `Sema::with_oven`
/// so `crates/kiln_sema/tests/eval_answer_compile_fail.rs` and doctests
/// exercise the real `Sema::with_oven<R: EvalAnswer>` bound (LOW-1).
/// Root of an Oven constant evaluation sealed into [`Sema::with_oven`]
/// (H5, spec/ast.md §18.14.11, WP-5026) so no evaluation entry can omit
/// extent accounting.
#[derive(Clone, Copy, Debug)]
enum EvalRoot {
    /// Expression root not yet passed to [`Sema::note_key_constexpr_eval`].
    Expr(ExprId),
    /// The same for the initializer of a variable. It is no constant of the
    /// instantiation around it ([`Sema::note_computed`]): what uses it names
    /// the variable.
    Init(ExprId),
    /// Required expression root already noted before a cache lookup.
    RequiredNoted,
    /// Variable initializer / destruction evaluation root.
    Var(DeclId),
    /// Function call evaluation root.
    Call(DeclId),
    /// Static initialization verdict of a variable (spec/ast.md §25): how
    /// it is initialized or destroyed when the program runs. No type, value
    /// or substitution key reads it, so no extent or key is charged for it
    /// (a read of the variable's value accounts its initializer itself) and
    /// it is no answer of the declaration for the exact map.
    Verdict,
    /// Sub-step or test gate with no standalone root expression.
    Continuation,
}

#[doc(hidden)]
pub fn __eval_answer_with_oven_gate<R: EvalAnswer>(
    sema: &mut Sema<'_, '_>,
    f: impl FnOnce() -> R,
) -> R {
    sema.with_oven(None, EvalRoot::Continuation, |_, _| f())
}

/// The bridge over a `Sema` (its `Oven` taken out) for the duration of
/// one evaluation, with an evaluation session's run state during a run
/// (spec/eval-session.md).
pub(crate) struct Bridge<'s, 'a, 'sm> {
    pub(crate) sema: &'s mut Sema<'a, 'sm>,
    pub(crate) run: Option<&'s mut crate::session::RunCtx<'s>>,
    pub(crate) required_eval: bool,
    /// The evaluation decides how a variable is initialized or destroyed
    /// ([`EvalRoot::Verdict`]).
    pub(crate) verdict: bool,
}

impl SemaBridge for Bridge<'_, '_, '_> {
    fn ast(&self) -> &Ast {
        &self.sema.ast
    }

    fn sources(&self) -> Option<&kiln_source::SourceManager> {
        Some(self.sema.diags.sm())
    }

    fn is_c(&self) -> bool {
        self.sema.is_c()
    }
    fn cxx_year(&self) -> u32 {
        use kiln_lex::Std;
        match self.sema.std {
            Std::Cxx98 => 1998,
            Std::Cxx03 => 2003,
            Std::Cxx11 => 2011,
            Std::Cxx14 => 2014,
            Std::Cxx17 => 2017,
            Std::Cxx20 => 2020,
            Std::Cxx23 => 2023,
            Std::Cxx26 => 2026,
        }
    }

    fn expansion_var(&self, d: DeclId) -> bool {
        self.sema.expansion_vars.contains(&d)
    }

    fn expansion_referenceable(&self, d: DeclId) -> bool {
        self.sema.expansion_element_init || self.expansion_var(d)
    }

    fn consteval_only_values(&self) -> bool {
        self.sema.reflection
    }
    fn contract_checks(&self) -> kiln_ast::stmt::ContractChecks {
        self.sema.contract_checks
    }

    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        // Write-once: a re-evaluation of the same initializer (a fold,
        // then the check) computes the same value. One that only the
        // static-initialization facts ask for changes no declaration
        // (spec/ast.md §25.3).
        if self.sema.is_static_init_temporary(t) {
            self.sema.ast.set_static_init_temporary(t, v);
            return;
        }
        let _ = self.sema.ast.decls.set_lifetime_extended_value(t, v);
    }

    fn srcloc_object_at(&mut self, own: ExprId, at: ExprId) -> Option<ConstValueId> {
        self.sema.srcloc_object_at(own, at)
    }

    fn unqualified_array(&mut self, t: QualType) -> Option<QualType> {
        Some(self.sema.ast.types.unqualified(t))
    }

    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        Some(self.sema.ast.types.lvalue_ref_to(t))
    }

    fn ensure_body(&mut self, f: DeclId, oven: &mut Oven) -> Option<StmtId> {
        // A body exists once its definition has been parsed or
        // instantiated (a later definition is picked up by the next
        // evaluation). Implicit and defaulted members are defined here on
        // demand from WP-067b.
        if let Some(b) = self.sema.defined_body(f) {
            // Order-independence (WP-4263): a constant evaluation that needs
            // `f`'s body records the request edge even if `f` was already
            // instantiated earlier in the TU.
            if self.sema.inst.anon_window.tracking
                && self.sema.inst.eval_loc.is_some()
                && self.sema.ast.instantiated_from(f).is_some()
            {
                self.sema.note_anon_request(f);
            }
            // Instantiated by other work (another function's
            // instantiation, in this run or an earlier one): this
            // compilation reaches it, so the function's compilation is
            // recorded with it and every later call replays and charges
            // it (spec/eval-session.md §5.1; WP-2072).
            if self.sema.eval_replay.is_some() && self.sema.ast.instantiated_from(f).is_some() {
                let key = crate::session::Key::Inst(self.sema.member_redecl_instance(f));
                if self.sema.sess_recorded(&key) {
                    let poi =
                        self.sema.inst.eval_loc.unwrap_or_else(|| self.sema.ast.decls.get(f).loc());
                    self.sema.lend_oven(oven, |s| s.sess_reach_at(&key, poi));
                }
            }
            return Some(b);
        }
        if let Some(b) = self.sema.define_virtual_dtor(f) {
            return Some(b);
        }
        if self.sema.is_defaulted_cmp(f) {
            // A defaulted comparison used only in a context the use did
            // not define it in (WP-082; spec/sema-class.md §8.3). Building
            // its body folds constants (the narrowing check of a
            // three-way comparison), so the Oven is lent back (WP-1738).
            let loc = self.sema.ast.decls.get(f).loc();
            self.sema.lend_oven(oven, |s| s.define_defaulted_comparison(f, loc));
            return self.sema.defined_body(f);
        }
        // A metafunction called indirectly (WP-1462), or given a range
        // read by iterating it (WP-1482): building its body may
        // instantiate and evaluate.
        if let Some(b) = self.sema.lend_oven(oven, |s| s.meta_intrinsic_thunk(f)) {
            return Some(b);
        }
        self.sema.instantiate_for_oven(f, oven, self.verdict)
    }

    fn body_done(&mut self, f: DeclId, body: StmtId) {
        self.sema.retire_meta_thunk(f, body);
    }

    fn observe_indirect_call(&mut self, f: DeclId) {
        self.sema.note_indirect_lambda_call(f, self.required_eval);
    }

    fn is_nothrow(&mut self, f: DeclId, oven: &mut Oven) -> bool {
        if let Some(n) = self.sema.known_nothrow(f) {
            // Resolved in an earlier run: that run's diagnostics and cost
            // are this one's too (spec/eval-session.md §5.1).
            let key = crate::session::Key::Nothrow(f);
            if self.sema.sess_recorded(&key) {
                let c = self.reach(&key);
                oven.mark_impure();
                oven.session_charge(c);
            }
            // Resolved by other work (a `noexcept` operator, a use): its
            // `Exc` unit is reached (WP-2075).
            if self.sema.eval_replay.is_some() {
                let key = crate::session::Key::Exc(self.sema.ast.first(f));
                if self.sema.sess_recorded(&key) {
                    let at =
                        self.sema.inst.eval_loc.unwrap_or_else(|| self.sema.ast.decls.get(f).loc());
                    self.sema.lend_oven(oven, |s| s.sess_reach_at(&key, at));
                }
            }
            return n;
        }
        let at = self.sema.inst.eval_loc.unwrap_or_else(|| self.sema.ast.decls.get(f).loc());
        self.tracked(crate::session::Key::Nothrow(f), oven, |b, oven| {
            b.sema.lend_oven(oven, |s| s.resolve_nothrow(f, at))
        })
    }

    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.sema.query_ensure_layout(record)
    }

    fn layout_behind_pointer(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.sema.query_layout_behind_pointer(record)
    }

    fn awaits_layout_use(&self, record: DeclId) -> bool {
        self.sema.opaque_enum_uses.is_new(self.sema.ast.first(record))
    }

    fn member_layout(
        &mut self,
        s1: QualType,
        s2: QualType,
        m1: DeclId,
        m2: Option<DeclId>,
    ) -> bool {
        self.sema.query_member_layout_compat(s1, s2, m1, m2)
    }

    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        let (size, align) = match self.sema.query_type_size_align(ty) {
            Some(answer) => answer,
            None => (0, self.sema.query_unbounded_array_align(ty).unwrap_or(1)),
        };
        (size, u32::try_from(align).unwrap_or(1))
    }

    // clang `getDeclAlign(D, /*ForAlignof=*/false)` (spec/abi.md §3.2).
    fn decl_align(&mut self, d: DeclId) -> u64 {
        self.sema.query_decl_align(d, false)
    }

    // clang `getDeclAlign(D, /*ForAlignof=*/true)`.
    fn alignof_decl(&mut self, d: DeclId) -> u64 {
        self.sema.query_decl_align(d, true)
    }

    // Final overriders and subobject graphs are computed on demand and
    // cached in `Ast::virtuals` (WP-078a; spec/sema-class.md §3.5).
    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        let ast = &mut self.sema.ast;
        let method = ast.first(method);
        crate::class::ensure_virtuals(ast, most_derived)?.final_overrider(at, method)
    }

    fn subobjects(&mut self, record: DeclId) -> &[Subobject] {
        crate::class::ensure_virtuals(&mut self.sema.ast, record).map_or(&[], |v| &v.subobjects)
    }

    fn consts(&mut self) -> &mut ConstStore {
        &mut self.sema.ast.consts
    }

    fn diag(&mut self, d: Diag) {
        d.emit(self.sema.diags);
    }

    // Reflection: sema's halves are in `meta/` (spec/reflection.md §3).
    fn meta_intrinsic(&self, f: DeclId) -> Option<MetaOp> {
        self.sema.meta_intrinsic_of(f)
    }

    fn meta(
        &mut self,
        op: MetaOp,
        args: &[u128],
        out: &mut MetaOut,
        ctx: &MetaCtx,
        oven: &mut Oven,
    ) -> Result<(), MetaError> {
        self.sema.ast.written_refs.note_instantiation_gap();
        // The one hook for every op that instantiates (WP-1248): an error
        // in an instantiation the op requires names the evaluation's call
        // frames (`Sema::meta_call_notes`).
        let depth = self.sema.inst.stack.len();
        self.sema.inst.meta_calls.push((depth, oven.frame_mark()));
        // Keyed by the operands' content, read after the call (§7): an
        // operand that is an address is an object of this run.
        let key = |b: &mut Self, oven: &mut Oven| {
            crate::session::Key::Meta(op, b.sema.meta_replay_key(op, args, ctx, oven))
        };
        let r = if self.sema.eval_replay.is_some() {
            self.tracked_by(Some(op), key, oven, |b, oven| b.sema.meta(op, args, out, ctx, oven))
        } else {
            self.sema.meta(op, args, out, ctx, oven)
        };
        self.sema.inst.meta_calls.pop();
        r
    }

    fn meta_shape(
        &mut self,
        op: MetaOp,
        param: Option<usize>,
        q: QualType,
    ) -> Result<Option<kiln_oven::Shape>, String> {
        self.sema.meta_shape(op, param, q)
    }

    fn meta_packed_elem(&mut self, arg: ExprId) -> Option<QualType> {
        if self.sema.meta_packed_elems.is_empty() {
            return None;
        }
        let e = self.sema.ignore_paren_imp_casts(arg);
        let x = self.sema.ast.exprs.get(e);
        if x.kind() != kiln_ast::expr::ExprKind::DeclRefExpr {
            return None;
        }
        let d = self.sema.ast.exprs.decl(e);
        self.sema.meta_packed_elems.get(&d).copied()
    }

    fn meta_exception(&mut self) -> Option<kiln_oven::ExcCtor> {
        self.sema.meta_exception_ctor()
    }

    fn meta_throw(
        &mut self,
        op: MetaOp,
        callee: DeclId,
        what: &str,
        loc: Loc,
    ) -> Option<kiln_oven::MetaThrow> {
        self.sema.meta_throw(op, callee, what, loc)
    }

    fn host_calls(&mut self) -> Option<&mut dyn kiln_oven::HostCalls> {
        let run = self.run.as_mut()?;
        Some(&mut *run.host)
    }

    fn session_window_begin(&mut self) -> usize {
        self.window_begin()
    }

    fn session_window_end(
        &mut self,
        unit: kiln_oven::SessUnit,
        mark: usize,
    ) -> (bool, kiln_oven::NestedCost) {
        self.window_end(unit.into(), mark)
    }

    fn session_reach(&mut self, unit: kiln_oven::SessUnit) -> kiln_oven::NestedCost {
        self.reach(&unit.into())
    }

    fn session_nested_cost(&mut self, c: kiln_oven::NestedCost) -> Option<kiln_oven::NestedCost> {
        self.nested_cost(c)
    }

    fn session_settle(&mut self) -> kiln_oven::NestedCost {
        self.settle()
    }

    fn session_result(
        &mut self,
        v: ConstValueId,
        mark: kiln_ast::consts::ConstMark,
    ) -> Result<(), kiln_oven::ResultReadError> {
        // Decoded before the store is truncated back to the mark: only
        // the freezer ran above it (spec/eval-session.md §4.1).
        let r = match self.run.as_deref() {
            Some(run) => {
                crate::session_value::decode(self.sema, v, run.open_decls, run.result_bytes)
                    .map(Some)
            }
            None => Ok(None),
        };
        self.sema.ast.consts.truncate(mark);
        let tree = r?;
        if let Some(run) = self.run.as_deref_mut() {
            *run.out = tree;
        }
        Ok(())
    }

    fn session_thrown(
        &mut self,
        v: Result<ConstValueId, String>,
        mark: kiln_ast::consts::ConstMark,
    ) {
        // Decoded before the store is truncated back to the mark, as a
        // result is (spec/eval-session.md §8, WP-2502).
        let tree = match (self.run.as_deref(), v) {
            (Some(run), Ok(v)) => Some(
                crate::session_value::decode(self.sema, v, run.open_decls, run.result_bytes)
                    .map_err(|e| match e {
                        kiln_oven::ResultReadError::TooLarge(cap) => format!(
                            "the value needs more than {cap} bytes on the host (the run's result budget)"
                        ),
                        kiln_oven::ResultReadError::Unreadable(why) => why,
                    }),
            ),
            (Some(_), Err(why)) => Some(Err(why)),
            (None, _) => None,
        };
        self.sema.ast.consts.truncate(mark);
        if let Some(run) = self.run.as_deref_mut() {
            *run.thrown = tree;
        }
    }

    fn session_destroys_result(&mut self, f: DeclId) -> bool {
        // A `constexpr` entry's result is destroyed as `constexpr R v =
        // f();`'s would be; an immediate invocation's is not (§4).
        !self.sema.is_immediate_fn(f)
    }
}

impl<'a, 'sm> Sema<'a, 'sm> {
    /// Runs `f` with a bridge over `self`, for an Oven call a reflection
    /// intrinsic makes on the running Oven (WP-479's freezes).
    pub(crate) fn bridge<R>(&mut self, f: impl FnOnce(&mut dyn SemaBridge) -> R) -> R {
        f(&mut Bridge { sema: self, run: None, required_eval: false, verdict: false })
    }

    /// Runs `f` with the running Oven (`oven`, from a bridge callback)
    /// lent back to sema, so the work can evaluate (nested, R-OVEN-1).
    pub(crate) fn lend_oven<R>(&mut self, oven: &mut Oven, f: impl FnOnce(&mut Self) -> R) -> R {
        debug_assert!(self.oven.is_none(), "lend_oven outside an evaluation");
        let mut lent = self.spare_oven.take().unwrap_or_else(|| Box::new(Oven::new(oven.budget())));
        std::mem::swap(oven, &mut *lent);
        self.oven = Some(lent);
        let const_eval_pushed = self.push_const_eval_stamp();
        let r = f(self);
        self.pop_const_eval_stamp(const_eval_pushed);
        if let Some(mut o) = self.oven.take() {
            std::mem::swap(oven, &mut *o);
            self.spare_oven = Some(o);
        }
        r
    }

    /// Records an [`EvalAnswer`] onto the active exact-path reader frame.
    #[inline]
    fn record_eval_answer<R: EvalAnswer>(&self, r: &R) {
        self.record_answer("value(with_oven)", |out| r.record_eval_answer(out));
    }

    /// Runs `f` with the Oven taken out of `self` and a bridge over the
    /// rest (spec/sema-templates.md §4.11, R-OVEN-1). `eval_loc` is the
    /// evaluation's location if it is manifestly constant-evaluated (the
    /// point of instantiation of what `ensure_body` instantiates), `None`
    /// for a speculative fold, which never instantiates.
    ///
    /// Sealed by `R: EvalAnswer`: every return value is recorded on the active
    /// reader frame (`R-value`, WP-3994 r7).
    fn with_oven<R: EvalAnswer>(
        &mut self,
        eval_loc: Option<Loc>,
        root: EvalRoot,
        f: impl FnOnce(&mut Oven, &mut Bridge<'_, 'a, 'sm>) -> R,
    ) -> R {
        match root {
            EvalRoot::Expr(e) => {
                self.note_key_constexpr_eval(e);
                self.note_computed(e, true);
            }
            EvalRoot::Init(e) => self.note_key_constexpr_eval(e),
            EvalRoot::RequiredNoted | EvalRoot::Verdict | EvalRoot::Continuation => {}
            EvalRoot::Var(v) => self.with_body_extents_hidden(|this| {
                this.reach_part(crate::written_keys::OnDemandPart::Initializer, v);
            }),
            EvalRoot::Call(func) => self.with_body_extents_hidden(|this| {
                this.reach_part(crate::written_keys::OnDemandPart::Body, func);
            }),
        }
        let Some(mut oven) = self.oven.take() else {
            unreachable!("sema evaluated a constant while its Oven was out (outside ensure_body)")
        };
        // The note wording follows sema's compatibility level (a field
        // set after the Oven is built).
        oven.set_clang_compat(self.clang_compat);
        // As is the language mode, for codegen's folds (WP-407).
        let required_eval = matches!(root, EvalRoot::RequiredNoted);
        let verdict = matches!(root, EvalRoot::Verdict);
        let year = Bridge { sema: self, run: None, required_eval, verdict }.cxx_year();
        oven.set_cxx_year(year);
        let observation = oven.set_indirect_call_observation(self.observe_indirect_lambda_calls());
        let saved = std::mem::replace(&mut self.inst.eval_loc, eval_loc);
        let r = self.with_sub_engine_frame(|s| {
            f(&mut oven, &mut Bridge { sema: s, run: None, required_eval, verdict })
        });
        self.inst.eval_loc = saved;
        let _ = oven.set_indirect_call_observation(observation);
        self.oven = Some(oven);
        if !verdict {
            self.record_eval_answer(&r);
        }
        r
    }

    /// The body of `f`'s definition, if it has one.
    pub(crate) fn defined_body(&self, f: DeclId) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }

    /// An implicitly defined virtual destructor reached only through a
    /// virtual call (WP-077): sema defines a destructor when it is
    /// odr-used by name, clang also when the class's vtable is used
    /// (`MarkVirtualMembersReferenced`); the Oven's dispatch is that use.
    fn define_virtual_dtor(&mut self, f: DeclId) -> Option<StmtId> {
        let first = self.ast.first(f);
        if self.special_kind_of(first) != Some(crate::class::SpecialKind::Dtor)
            || !crate::class::is_virtual(&self.ast, first)
        {
            return None;
        }
        let spec = self.ast.decls.function(first)?.spec;
        if spec.defaulted() == kiln_ast::decl::Defaulted::No || spec.is_deleted() {
            return None;
        }
        let loc = self.ast.decls.get(first).loc();
        self.define_implicit_special(first, crate::class::SpecialKind::Dtor, loc);
        self.defined_body(f)
    }

    /// `ensure_body` of a function sema has not defined
    /// (spec/sema-templates.md §4.11): a member of a class template
    /// specialization that no expression marked (one reached through a
    /// virtual call or a pointer) is instantiated now, the running
    /// evaluation's location its point of instantiation, with the Oven
    /// lent back to sema so the instantiation can evaluate (nested,
    /// R-OVEN-1). A constexpr specialization already marked but not
    /// instantiable then (its pattern was defined later, so it waits in
    /// the end-of-TU queue) is instantiated now if its pattern is defined
    /// by the point of this evaluation, as GCC does ([temp.inst]/8: it is
    /// needed for constant evaluation; WP-484 — clang 19/22 leave it
    /// undefined). A pattern still undefined here keeps "undefined
    /// function 'f' cannot be used in a constant expression"; a queued
    /// non-constexpr function stays queued. A fold without an evaluation
    /// location can force a held completeness check at its first request.
    /// A static variable's initializer (`verdict`) otherwise instantiates
    /// what clang has by then: [`Sema::instantiate_for_verdict`].
    fn instantiate_for_oven(
        &mut self,
        f: DeclId,
        oven: &mut Oven,
        verdict: bool,
    ) -> Option<StmtId> {
        let Some(poi) = self.held_constexpr_request(f).or(self.inst.eval_loc) else {
            return if verdict { self.instantiate_for_verdict(f, oven) } else { None };
        };
        let pattern = self.ast.instantiated_from(f)?;
        if self.inst.fatal {
            return None;
        }
        if self.inst.queued.contains(&f) {
            let constexpr =
                self.ast.decls.function(f).is_some_and(|x| {
                    x.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::None
                });
            if !constexpr || self.defined_body(pattern).is_none() {
                return None;
            }
        }
        self.key_scopes.constexpr_eval_instantiations += 1;
        self.lend_oven(oven, |s| {
            s.instantiate_function_definition(f, poi);
            s.note_part_key_use(f, kiln_ast::written_refs::SubstKind::ConstexprBody);
        });
        self.key_scopes.constexpr_eval_instantiations -= 1;
        self.defined_body(f)
    }

    /// A `constexpr` virtual member of a class template specialization that
    /// a static variable's initializer calls: clang instantiates it where
    /// the vtable that holds it is first used, kiln with the vtables at the
    /// end of the unit, or here. The point of instantiation is that use, and
    /// no key is charged, as at the end of the unit (spec/ast.md §25.1).
    fn instantiate_for_verdict(&mut self, f: DeclId, oven: &mut Oven) -> Option<StmtId> {
        let pattern = self.ast.instantiated_from(f)?;
        if self.inst.fatal || self.inst.queued.contains(&f) {
            return None;
        }
        let poi = self.vtable_use_after(pattern, f)?;
        self.lend_oven(oven, |s| s.instantiate_function_definition(f, poi));
        self.defined_body(f)
    }

    /// Reliance flag bits recorded by the most recent [`Sema::eval_const`],
    /// [`Sema::fold_constant_init`], or [`Sema::static_init_eval`] call
    /// (WP-3772).
    #[inline]
    pub(crate) fn last_eval_rejected(&self) -> u8 {
        self.oven.as_ref().map_or(0, |o| o.last_rejected().bits())
    }

    /// Clears `Oven::last_rejected` before early-return paths (such as
    /// `carried_lookup` hits) so a previous evaluation's flags never leak onto
    /// an unrelated declaration or expression (WP-3772).
    #[inline]
    fn clear_last_eval_rejected(&mut self) {
        if let Some(o) = self.oven.as_mut() {
            o.clear_last_rejected();
        }
    }

    /// Stamps `bits` onto pre-evaluated variable `v` in `Ast::eval_rejected`,
    /// strictly gated to `-fclang-compat < 22` so compat-22 TUs keep
    /// `Ast::eval_rejected == None` (WP-3772).
    #[inline]
    pub(crate) fn note_var_eval_rejected(&mut self, v: DeclId, bits: u8) {
        if self.clang_compat < 22 && bits != 0 {
            self.ast.note_var_eval_rejected(v, bits);
        }
    }

    /// Stamps `bits` onto pre-evaluated expression `e` in `Ast::eval_rejected`,
    /// strictly gated to `-fclang-compat < 22` so compat-22 TUs keep
    /// `Ast::eval_rejected == None` (WP-3772).
    #[inline]
    pub(crate) fn note_expr_eval_rejected(&mut self, e: ExprId, bits: u8) {
        if self.clang_compat < 22 && bits != 0 {
            self.ast.note_expr_eval_rejected(e, bits);
        }
    }

    /// Evaluates the constant expression `e` in a manifestly
    /// constant-evaluated context described by `ctx` (recorded in the
    /// statistics; diagnostics the evaluation itself reports, such as
    /// `-Wenum-constexpr-conversion`, are emitted).
    ///
    /// # Errors
    /// If `e` is not a constant expression or exceeds a limit; the
    /// failure's notes explain why ([`Sema::with_failure_notes`]).
    pub fn eval_const(&mut self, e: ExprId, ctx: EvalContext) -> Result<ConstValueId, EvalFailure> {
        // An initializer is found by the variable's name.
        self.eval_const_as(e, ctx, ctx.object.is_none())
    }

    /// [`Sema::eval_const`] of the initializer of a variable that `ctx` does
    /// not name.
    pub(crate) fn eval_const_initializer(
        &mut self,
        e: ExprId,
        ctx: EvalContext,
    ) -> Result<ConstValueId, EvalFailure> {
        self.eval_const_as(e, ctx, false)
    }

    /// `computed`: it is a constant of the instantiation around it
    /// ([`Sema::note_computed`]).
    #[inline]
    fn eval_const_as(
        &mut self,
        e: ExprId,
        ctx: EvalContext,
        computed: bool,
    ) -> Result<ConstValueId, EvalFailure> {
        self.clear_last_eval_rejected();
        if !self.eval_stack_ok(e) {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[e]);
        self.note_required_constexpr_eval(e);
        if computed {
            self.note_computed(e, ctx.kind == kiln_oven::EvalKind::Constraint);
        }
        // A carried value does not describe its indirect calls.
        if !self.observe_indirect_lambda_calls()
            && let Some(v) = self.carried_lookup(e, &ctx)
        {
            if self.clang_compat < 22 && self.ast.has_eval_rejected() {
                let mut bits = self.ast.expr_eval_rejected(e);
                if let Some(obj) = ctx.object {
                    bits |= self.ast.var_eval_rejected(obj);
                }
                if bits != 0
                    && let Some(o) = self.oven.as_mut()
                {
                    o.set_last_rejected_bits(bits);
                }
            }
            let r: Result<ConstValueId, EvalFailure> = Ok(v);
            self.record_eval_answer(&r);
            return r;
        }
        if let Some(f) = ctx.object.and_then(|v| self.host_failed_init(v)) {
            let r: Result<ConstValueId, EvalFailure> = Err(f);
            self.record_eval_answer(&r);
            return r;
        }
        let probe = self.carried_probe(e, &ctx);
        // No local lives across the evaluation for this: `eval_const`
        // recurses with instantiation, a frame per level (WP-2410).
        self.clear_host_call_failed();
        let r = self
            .with_oven(Some(ctx.loc), EvalRoot::RequiredNoted, |oven, b| oven.evaluate(b, e, ctx));
        if let Some(p) = probe {
            self.carried_record(&p, e, &r);
        }
        if r.is_err() && self.host_call_failed() {
            self.note_host_failure_in_sfinae();
        }
        r
    }

    /// [`Sema::eval_const`] of immediate invocation operand `e` of the
    /// default argument or default member initializer used by `at` (a use
    /// with source-location values), in the context of that use
    /// ([`Oven::evaluate_in`], CWG 2631). Not carried by a module's
    /// results: those are keyed without the use. `None` is
    /// [`Sema::eval_const`].
    pub(crate) fn eval_const_at(
        &mut self,
        e: ExprId,
        ctx: EvalContext,
        at: Option<ExprId>,
    ) -> Result<ConstValueId, EvalFailure> {
        let Some(at) = at else { return self.eval_const(e, ctx) };
        self.clear_last_eval_rejected();
        if !self.eval_stack_ok(e) {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[e]);
        self.note_required_constexpr_eval(e);
        // An initializer is found by the variable's name.
        if ctx.object.is_none() {
            self.note_computed(e, ctx.kind == kiln_oven::EvalKind::Constraint);
        }
        self.clear_host_call_failed();
        let r = self.with_oven(Some(ctx.loc), EvalRoot::RequiredNoted, |oven, b| {
            oven.evaluate_in(b, e, ctx, Some(at))
        });
        if r.is_err() && self.host_call_failed() {
            self.note_host_failure_in_sfinae();
        }
        r
    }

    /// Clears [`Oven::host_failed`] (with a handler, and the Oven in).
    fn clear_host_call_failed(&mut self) {
        if self.host_calls
            && let Some(o) = self.oven.as_mut()
        {
            o.clear_host_failed();
        }
    }

    /// Whether a host call failed or was refused since
    /// [`Sema::clear_host_call_failed`] ([`Oven::host_failed`]; never without
    /// a handler, or while the Oven is out).
    fn host_call_failed(&self) -> bool {
        self.host_calls && self.oven.as_ref().is_some_and(|o| o.host_failed())
    }

    /// A constant evaluation just failed at a host call the handler
    /// failed or that was refused (spec/host-calls.md §4, WP-2501): in a
    /// SFINAE context, the error the failure is reported with is no
    /// substitution failure but a hard error (`Sema::emit`). Whether the
    /// handler answers is no property of the template arguments, so it
    /// may not decide a requires-expression, a deduction or a partial
    /// specialization's match.
    fn note_host_failure_in_sfinae(&self) {
        if self.inst.stack.is_sfinae()
            && let Some(s) = self.inst.sfinae.borrow_mut().last_mut()
        {
            s.host_failure = true;
        }
    }

    /// The characters of a `static_assert` message: its `size` and
    /// `data` calls evaluated together ([`Oven::evaluate_chars`]): the
    /// characters read, and the evaluation's failure.
    pub fn eval_chars(
        &mut self,
        size: ExprId,
        data: ExprId,
        ctx: EvalContext,
    ) -> (Vec<u8>, Result<(), EvalFailure>) {
        if !self.eval_stack_ok(size) {
            return (Vec::new(), Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant)));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[size, data]);
        self.note_key_constexpr_eval(size);
        self.with_oven(Some(ctx.loc), EvalRoot::Expr(data), |oven, b| {
            oven.evaluate_chars(b, size, data, ctx)
        })
    }

    /// The value of `e` if it is a constant expression. Silent (no
    /// diagnostics, no notes) and not recorded in the statistics: for
    /// warnings and other speculative folds.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn try_fold(&mut self, e: ExprId) -> Option<ConstValueId> {
        #[cfg(feature = "op-stats")]
        let _caller =
            kiln_oven::trial_stats::CallerGuard::new("try_fold", std::panic::Location::caller());
        if let Some(v) = self.early_immediate_value(e) {
            self.note_key_constexpr_eval(e);
            let r = Some(v);
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.try_fold(b, e))
    }

    /// As [`Sema::try_fold`], delegating to [`Oven::try_fold_checked`]
    /// (spec/oven.md "Checked silent folds", WP-3772).
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn try_fold_checked(&mut self, e: ExprId, policy: FoldPolicy) -> Option<FoldValue> {
        #[cfg(feature = "op-stats")]
        let _caller = kiln_oven::trial_stats::CallerGuard::new(
            "try_fold_checked",
            std::panic::Location::caller(),
        );
        if self.ast.expr_eval_rejected(e) == 0
            && let Some(value) = self.early_immediate_value(e)
        {
            self.note_key_constexpr_eval(e);
            let r = Some(FoldValue { value, flags: FoldFlags::NONE });
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.try_fold_checked(b, e, policy))
    }

    /// The value of `e` if it is a constant expression evaluated in a
    /// manifestly constant-evaluated context ([`Oven::fold_manifest`]):
    /// for a note that shows the value of a subexpression of a constant
    /// expression evaluated so (WP-1943). Silent, not recorded.
    pub(crate) fn fold_manifest(&mut self, e: ExprId) -> Option<ConstValueId> {
        if let Some(v) = self.early_immediate_value(e) {
            self.note_key_constexpr_eval(e);
            let r = Some(v);
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.fold_manifest(b, e))
    }

    /// As [`Sema::fold_manifest`], delegating to [`Oven::fold_manifest_checked`]
    /// (spec/oven.md "Checked silent folds", WP-3772).
    pub fn fold_manifest_checked(&mut self, e: ExprId, policy: FoldPolicy) -> Option<FoldValue> {
        if self.ast.expr_eval_rejected(e) == 0
            && let Some(value) = self.early_immediate_value(e)
        {
            self.note_key_constexpr_eval(e);
            let r = Some(FoldValue { value, flags: FoldFlags::NONE });
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.fold_manifest_checked(b, e, policy))
    }

    /// [`Sema::fold_manifest`] of integral `e`, as an integer (clang
    /// `EvaluateAsInt(InConstantContext=true)`, `EvaluateKnownConstInt`).
    pub(crate) fn fold_int_manifest(&mut self, e: ExprId) -> Option<i128> {
        let v = self.fold_manifest(e)?;
        self.const_int(v)
    }

    /// The value of the initializer `e` of variable `var` as a constant
    /// initializer ([basic.start.static]/2; [`Oven::fold_constant_init`]):
    /// for a reference, the pointer to the object it binds. Silent.
    pub(crate) fn fold_constant_init(&mut self, e: ExprId, var: DeclId) -> Option<ConstValueId> {
        self.clear_last_eval_rejected();
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Init(e), |oven, b| oven.fold_constant_init(b, e, var))
    }

    /// How the initializer `e` of variable `var` of static or thread
    /// storage duration initializes it, as code generation decides
    /// ([`Oven::static_init`]; spec/ast.md §25). Silent.
    pub(crate) fn static_init_eval(
        &mut self,
        e: ExprId,
        var: DeclId,
        refolds: bool,
        fallback: bool,
    ) -> kiln_oven::StaticInitEval {
        self.clear_last_eval_rejected();
        self.with_oven(None, EvalRoot::Verdict, |oven, b| {
            oven.static_init(b, e, var, refolds, fallback)
        })
    }

    /// Code generation's fold of the scalar or initializer-list
    /// initializer `e` of static variable `var` that is not a constant initializer
    /// ([`Oven::fold_static_fallback`]; spec/ast.md §25). Silent.
    pub(crate) fn fold_static_fallback(&mut self, e: ExprId, var: DeclId) -> Option<ConstValueId> {
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Verdict, |oven, b| oven.fold_static_fallback(b, e, var))
    }

    /// Whether the native stack allows evaluating `e` (without the
    /// guard's diagnostic when it does).
    pub(crate) fn static_init_stack_ok(&self, e: ExprId) -> bool {
        self.eval_stack_ok(e)
    }

    /// Whether variable `var` has constant destruction ([expr.const]/7,
    /// [`Oven::has_constant_destruction`]): `value` is its initializer's
    /// constant value, `const_context` whether it is constant-initialized.
    /// Silent.
    pub(crate) fn has_constant_destruction(
        &mut self,
        var: DeclId,
        value: Option<ConstValueId>,
        const_context: bool,
    ) -> bool {
        self.with_oven(None, EvalRoot::Verdict, |oven, b| {
            oven.has_constant_destruction(b, var, value, const_context)
        })
    }

    /// [`Sema::try_fold`]'s two paths for `e` (`lax`: those of the lax
    /// fold, [`Oven::fold_rvalue`]), the Oven's trial-fold fast path
    /// (`None` where it declines, `Some(None)` for a definite failure) and
    /// its full path, as `(fast, full)`: the fast path's equivalence tests
    /// (`tests/trial_fold.rs`; test-only).
    #[doc(hidden)]
    pub fn trial_fold_paths(
        &mut self,
        e: ExprId,
        lax: bool,
    ) -> (Option<Option<ConstValueId>>, Option<ConstValueId>) {
        (self.trial_fold_fast(e), self.trial_fold_full(e, lax))
    }

    /// The fast path of [`Self::trial_fold_paths`] only (test-only).
    #[doc(hidden)]
    pub fn trial_fold_fast(&mut self, e: ExprId) -> Option<Option<ConstValueId>> {
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.try_fold_leaf(b, e))
    }

    /// The full path of [`Self::trial_fold_paths`] only (test-only).
    #[doc(hidden)]
    pub fn trial_fold_full(&mut self, e: ExprId, lax: bool) -> Option<ConstValueId> {
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| {
            if lax { oven.fold_rvalue_full(b, e) } else { oven.try_fold_full(b, e) }
        })
    }

    /// [`Self::is_constant_initialized`] by the Oven's full path only
    /// (`tests/trial_fold.rs`; test-only).
    #[doc(hidden)]
    pub fn is_constant_initialized_full(&mut self, var: DeclId) -> bool {
        self.with_oven(None, EvalRoot::Var(var), |oven, b| {
            oven.is_constant_initialized_full(b, var)
        })
    }

    /// `cond` (`None`: `true`) evaluated with each parameter of `binds`
    /// initialized from its argument ([`Oven::evaluate_with_params`]),
    /// silently; `loc` is the point of instantiation of what it needs.
    pub(crate) fn eval_with_params(
        &mut self,
        cond: Option<ExprId>,
        binds: &[(DeclId, ExprId)],
        at: ExprId,
        loc: Loc,
    ) -> Option<ConstValueId> {
        if !self.eval_stack_ok(at) {
            return None;
        }
        for &(_, arg) in binds {
            self.note_key_constexpr_eval(arg);
        }
        let root = cond.map_or(EvalRoot::Continuation, EvalRoot::Expr);
        self.with_oven(Some(loc), root, |oven, b| oven.evaluate_with_params(b, cond, binds, at))
    }

    /// [`Sema::try_fold`], laxly ([`Oven::fold_rvalue`], clang
    /// `EvaluateAsInt`): a `const` non-volatile variable with an
    /// initializer reads as its value even when it is not usable in
    /// constant expressions.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn fold_rvalue_int(&mut self, e: ExprId) -> Option<i128> {
        #[cfg(feature = "op-stats")]
        let _caller = kiln_oven::trial_stats::CallerGuard::new(
            "fold_rvalue_int",
            std::panic::Location::caller(),
        );
        // spec/driver.md "Time trace": clang's `EvaluateAsInt` event
        // (its inner evaluation records no `EvaluateAsRValue`).
        let _t = self.trace_fold("EvaluateAsInt", e);
        let v = self.fold_rvalue_untraced(e)?;
        self.const_int(v)
    }

    /// [`Sema::try_fold`], laxly ([`Oven::fold_rvalue`], clang
    /// `EvaluateAsRValue`), of an expression of any type.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn fold_rvalue(&mut self, e: ExprId) -> Option<ConstValueId> {
        #[cfg(feature = "op-stats")]
        let _caller =
            kiln_oven::trial_stats::CallerGuard::new("fold_rvalue", std::panic::Location::caller());
        let _t = self.trace_fold("EvaluateAsRValue", e);
        self.fold_rvalue_untraced(e)
    }

    /// As [`Sema::fold_rvalue`], delegating to [`Oven::fold_rvalue_checked`]
    /// (spec/oven.md "Checked silent folds", WP-3772).
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn fold_rvalue_checked(&mut self, e: ExprId, policy: FoldPolicy) -> Option<FoldValue> {
        #[cfg(feature = "op-stats")]
        let _caller = kiln_oven::trial_stats::CallerGuard::new(
            "fold_rvalue_checked",
            std::panic::Location::caller(),
        );
        let _t = self.trace_fold("EvaluateAsRValue", e);
        if self.ast.expr_eval_rejected(e) == 0
            && let Some(value) = self.early_immediate_value(e)
        {
            self.note_key_constexpr_eval(e);
            let r = Some(FoldValue { value, flags: FoldFlags::NONE });
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.fold_rvalue_checked(b, e, policy))
    }

    /// The time-trace span of a fold of `e` that clang traces as `name`
    /// (`ExprTimeTraceScope`: the detail is `e`'s range,
    /// `<t.cpp:3:7, col:12>`); one thread-local read when no trace runs
    /// (spec/driver.md "Time trace").
    #[inline]
    pub(crate) fn trace_fold(&self, name: &'static str, e: ExprId) -> kiln_source::trace::Scope {
        kiln_source::trace::Scope::with_detail(name, || {
            kiln_source::trace::range_detail(
                self.diags.sm(),
                self.ast.begin_loc(e),
                self.ast.end_loc(e),
            )
        })
    }

    /// Whether `e`, an element of a C static initializer, folds as
    /// clang's `Expr::isConstantInitializer` evaluates it (lax, as
    /// [`Sema::fold_rvalue`]), an address cast to an integer kept as one
    /// ([`Oven::set_fold_addr_int`]; only whether it folds is read).
    pub(crate) fn folds_as_static_init(&mut self, e: ExprId) -> bool {
        if self.early_immediate_value(e).is_some() {
            self.note_key_constexpr_eval(e);
            self.record_eval_answer(&true);
            return true;
        }
        if !self.eval_stack_ok(e) {
            return false;
        }
        // The same lax fold codegen runs for the initializer
        // (`kiln_codegen` `fold::prepass`): floating results that are NaN
        // or infinite stay IEEE values (C23 6.6p5, 6.7.11p4: a static's
        // floating initializer is evaluated as at translation time) and
        // leaks are not checked.
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| {
            oven.set_fold_addr_int(true);
            oven.set_fold_float_ub(true);
            oven.set_fold_leaks(true);
            oven.set_fold_c_static(true);
            let v = oven.fold_rvalue(b, e);
            oven.set_fold_c_static(false);
            oven.set_fold_addr_int(false);
            oven.set_fold_float_ub(false);
            oven.set_fold_leaks(false);
            v.is_some()
        })
    }

    /// [`Sema::fold_rvalue`] without its time-trace event: for a fold
    /// that is part of a traced evaluation (clang `EvaluateForOverflow`'s
    /// walk, `EvaluateAsInt`).
    pub(crate) fn fold_rvalue_untraced(&mut self, e: ExprId) -> Option<ConstValueId> {
        if let Some(v) = self.early_immediate_value(e) {
            self.note_key_constexpr_eval(e);
            let r = Some(v);
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return None;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.fold_rvalue(b, e))
    }

    /// [`Oven::fold_for_overflow`] of `e` (clang `EvaluateForOverflow`):
    /// its value, if it folds, and the signed integer operations that
    /// overflowed on the way, which yielded their wrapped values.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub(crate) fn fold_for_overflow(
        &mut self,
        e: ExprId,
    ) -> (Option<ConstValueId>, Vec<kiln_oven::Overflow>) {
        #[cfg(feature = "op-stats")]
        let _caller = kiln_oven::trial_stats::CallerGuard::new(
            "fold_for_overflow",
            std::panic::Location::caller(),
        );
        if let Some(v) = self.early_immediate_value(e) {
            self.note_key_constexpr_eval(e);
            let r = (Some(v), Vec::new());
            self.record_eval_answer(&r);
            return r;
        }
        if !self.eval_stack_ok(e) {
            return (None, Vec::new());
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.fold_for_overflow(b, e))
    }

    /// [`Oven::evaluate_call`] of `f` without arguments at `at`: the
    /// failure, with its notes, if the call is not a constant expression.
    pub(crate) fn evaluate_call(&mut self, f: DeclId, at: Loc) -> Result<(), EvalFailure> {
        if (self.stack_exhausted() || self.stack_low())
            && !self.stack_ok(crate::stack_guard::StackPhase::ConstantEvaluation, at)
        {
            return Ok(());
        }
        self.with_oven(Some(at), EvalRoot::Call(f), |oven, b| oven.evaluate_call(b, f, at))
    }

    /// [`Oven::evaluate_potential`] of `e` (a never-constant check of a
    /// `constexpr` function body), reported at `at`.
    pub(crate) fn eval_potential(
        &mut self,
        e: ExprId,
        at: Loc,
    ) -> Result<ConstValueId, EvalFailure> {
        if !self.eval_stack_ok(e) {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[e]);
        self.with_oven(Some(at), EvalRoot::Expr(e), |oven, b| oven.evaluate_potential(b, e))
    }

    /// [`Oven::frame_local`] of local variable `d` of a `constexpr`
    /// function body (its initializer `init`) in the never-constant
    /// walk's frame `frame` (WP-1150), reported at `at`.
    pub(crate) fn frame_local(
        &mut self,
        d: DeclId,
        init: Option<ExprId>,
        frame: &[(DeclId, kiln_oven::FrameObject)],
        at: Loc,
    ) -> Result<Option<kiln_oven::FrameObject>, EvalFailure> {
        if let Some(e) = init
            && !self.eval_stack_ok(e)
        {
            return Ok(None);
        }
        if self.oven.is_none() {
            return Ok(None);
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(init.as_slice());
        let root = init.map_or(EvalRoot::Continuation, EvalRoot::Expr);
        self.with_oven(Some(at), root, |oven, b| oven.frame_local(b, d, init, frame))
    }

    /// [`Oven::evaluate_in_frame`] of `e` in the never-constant walk's
    /// frame `frame` (WP-1150), reported at `at`.
    pub(crate) fn eval_in_frame(
        &mut self,
        e: ExprId,
        frame: &[(DeclId, kiln_oven::FrameObject)],
        how: kiln_oven::FrameEval,
        at: Loc,
    ) -> Result<ConstValueId, EvalFailure> {
        if !self.eval_stack_ok(e) || self.oven.is_none() {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[e]);
        self.with_oven(Some(at), EvalRoot::Expr(e), |oven, b| {
            oven.evaluate_in_frame(b, e, frame, how)
        })
    }

    /// [`Oven::evaluate_loop_in_frame`] of loop statement `s` (anchored
    /// at its expression `e`) in the never-constant walk's frame `frame`
    /// with at most `steps` steps (WP-1163), reported at `at`.
    pub(crate) fn eval_loop_in_frame(
        &mut self,
        s: StmtId,
        e: ExprId,
        frame: &[(DeclId, kiln_oven::FrameObject)],
        steps: u64,
        at: Loc,
    ) -> Result<u64, EvalFailure> {
        if !self.eval_stack_ok(e) || self.oven.is_none() {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[e]);
        self.with_oven(Some(at), EvalRoot::Expr(e), |oven, b| {
            oven.evaluate_loop_in_frame(b, s, e, frame, steps)
        })
    }

    /// [`Oven::frame_free`] of `o`; nothing without the Oven.
    pub(crate) fn frame_free(&mut self, o: kiln_oven::FrameObject) {
        if let Some(oven) = self.oven.as_mut() {
            oven.frame_free(o);
        }
    }

    /// [`Oven::frame_snapshot`] of `frame` (empty without the Oven).
    pub(crate) fn frame_snapshot(&self, frame: &[(DeclId, kiln_oven::FrameObject)]) -> Vec<u8> {
        self.oven.as_ref().map(|o| o.frame_snapshot(frame)).unwrap_or_default()
    }

    /// [`Oven::frame_end`]; nothing without the Oven.
    pub(crate) fn frame_end(&mut self) {
        if let Some(oven) = self.oven.as_mut() {
            oven.frame_end();
        }
    }

    /// The stack guard's check before entering the Oven (P4 (c)): the
    /// evaluation may instantiate, which re-enters sema.
    #[inline]
    fn eval_stack_ok(&self, e: ExprId) -> bool {
        if !self.stack_exhausted() && !self.stack_low() {
            return true;
        }
        let loc = self.ast.exprs.get(e).loc();
        self.stack_ok(crate::stack_guard::StackPhase::ConstantEvaluation, loc)
    }

    /// [`Sema::eval_const`] of an integral (or `bool`) expression.
    ///
    /// # Errors
    /// As [`Sema::eval_const`]; a value that is not an integer is a
    /// failure without notes.
    pub fn eval_int(&mut self, e: ExprId, ctx: EvalContext) -> Result<i128, EvalFailure> {
        let v = self.eval_const(e, ctx)?;
        self.const_int(v).ok_or_else(|| EvalFailure::silent(kiln_oven::FailKind::NotConstant))
    }

    /// Compiles `cond` once with scalar variable `var` as its parameter
    /// ([`kiln_oven::Oven::prepare_int_eval`]); `None` when the Oven is off
    /// or the stack is low.
    pub(crate) fn prepare_int_eval(&mut self, cond: ExprId, var: DeclId) -> Option<u32> {
        if !self.eval_stack_ok(cond) || self.oven.is_none() {
            return None;
        }
        self.flush_member_refs();
        self.flush_pending_deleted_in(&[cond]);
        Some(
            self.with_oven(None, EvalRoot::Expr(cond), |oven, b| {
                PreparedStub(oven.prepare_int_eval(b, cond, var))
            })
            .0,
        )
    }

    /// Evaluates a stub from [`Sema::prepare_int_eval`] with its integer
    /// variable bound to `val`, returning the integer result.
    pub(crate) fn eval_int_prepared(
        &mut self,
        func: u32,
        cond: ExprId,
        val: u128,
        ctx: EvalContext,
    ) -> Result<i128, EvalFailure> {
        if !self.eval_stack_ok(cond) || self.oven.is_none() {
            return Err(EvalFailure::silent(kiln_oven::FailKind::NotConstant));
        }
        self.clear_host_call_failed();
        let r = self.with_oven(Some(ctx.loc), EvalRoot::Expr(cond), |oven, b| {
            oven.evaluate_prepared_int(b, func, cond, val, ctx)
        });
        if r.is_err() && self.host_call_failed() {
            self.note_host_failure_in_sfinae();
        }
        let v = r?;
        self.const_int(v).ok_or_else(|| EvalFailure::silent(kiln_oven::FailKind::NotConstant))
    }

    /// [`Sema::try_fold`] of an integral (or `bool`) expression.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn fold_int(&mut self, e: ExprId) -> Option<i128> {
        #[cfg(feature = "op-stats")]
        let _caller =
            kiln_oven::trial_stats::CallerGuard::new("fold_int", std::panic::Location::caller());
        let v = self.try_fold(e)?;
        self.const_int(v)
    }

    /// Whether `var`'s initializer is a constant initializer
    /// ([basic.start.static]/2). Silent and not recorded.
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub fn is_constant_initialized(&mut self, var: DeclId) -> bool {
        #[cfg(feature = "op-stats")]
        let _caller = kiln_oven::trial_stats::CallerGuard::new(
            "is_constant_initialized",
            std::panic::Location::caller(),
        );
        if self.stack_exhausted() || self.stack_low() {
            let loc = self.ast.decls.get(var).loc();
            let _ = self.stack_ok(crate::stack_guard::StackPhase::ConstantEvaluation, loc);
            return false;
        }
        self.with_oven(None, EvalRoot::Var(var), |oven, b| oven.is_constant_initialized(b, var))
    }

    /// clang's `-Wconstant-evaluated` for the initializer `e` of variable
    /// `v` that is neither `constexpr` nor `constinit` (those report it
    /// when checked): `CheckCompleteVariableDeclaration` evaluates the
    /// initializer of every variable with static or thread storage, or
    /// that might be usable in constant expressions (a `const`
    /// non-volatile integral or enumeration variable, a reference), as a
    /// constant initializer, so `__builtin_is_constant_evaluated()` or
    /// `std::is_constant_evaluated()` called directly by it is always
    /// true there, whether or not the initialization succeeds
    /// ([`kiln_oven::Oven::warn_constant_evaluated`]; spec/sema.md
    /// "Constant initialization"). Only an initializer that names one
    /// of them is evaluated.
    pub(crate) fn warn_constant_evaluated_init(&mut self, v: DeclId, e: ExprId) {
        if !self.constant_init_candidate(v)
            || !self.calls_is_constant_evaluated(e)
            || !self.constant_init_evaluable(v, e)
        {
            return;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.warn_constant_evaluated(b, e, v));
    }

    /// The contract assertions of the initializer `e` of variable `v`
    /// that is neither `constexpr` nor `constinit` (those are checked as
    /// constant expressions): one whose initialization is
    /// constant-initialized is manifestly constant-evaluated
    /// ([expr.const.init]/4.1, [basic.contract.eval]/8;
    /// [`kiln_oven::Oven::check_contract_init`], spec/contracts.md §6.4).
    /// Only once the translation unit has contract assertions under a
    /// checking semantic.
    pub(crate) fn check_contract_init(&mut self, v: DeclId, e: ExprId) {
        if !self.has_contracts
            || !self.ast.contract_semantic.checks()
            || !self.constant_init_candidate(v)
            || !self.constant_init_evaluable(v, e)
        {
            return;
        }
        self.with_oven(None, EvalRoot::Expr(e), |oven, b| oven.check_contract_init(b, e, v));
    }

    /// Whether `v` is a variable neither `constexpr` nor `constinit`
    /// whose initializer clang's `CheckCompleteVariableDeclaration`
    /// evaluates as a constant initializer: one with static or thread
    /// storage, or that might be usable in constant expressions (a
    /// `const` non-volatile integral or enumeration variable, a
    /// reference).
    fn constant_init_candidate(&self, v: DeclId) -> bool {
        let n = *self.ast.decls.get(v);
        let Some(data) = self.ast.decls.var(v) else { return false };
        if n.kind() != kiln_ast::decl::DeclKind::Var
            || n.has(kiln_ast::decl::DeclFlags::INVALID)
            || data.spec.is_constexpr()
            || data.spec.is_constinit()
        {
            return false;
        }
        let ty = n.ty().unwrap_or(QualType::ERROR);
        self.has_static_storage(v)
            || data.spec.tls() != kiln_ast::decl::TlsKind::None
            || self.ast.types.is_reference(ty)
            || {
                let q = self.ast.types.effective_quals(ty);
                q.is_const() && !q.is_volatile() && self.is_integral_or_enum(ty)
            }
    }

    /// Whether the initializer `e` of `v` can be evaluated at all.
    fn constant_init_evaluable(&mut self, v: DeclId, e: ExprId) -> bool {
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        !self.is_dependent_type(ty)
            && !self.expr_is_value_dependent(e)
            && !self.has_errors_in(e)
            && self.eval_stack_ok(e)
    }

    /// Whether `e` calls `__builtin_is_constant_evaluated` or
    /// `std::is_constant_evaluated` directly (a bounded walk; a lambda's
    /// or a callee's body is not under `e`).
    fn calls_is_constant_evaluated(&self, e: ExprId) -> bool {
        use kiln_ast::expr::ExprKind;
        let mut stack = vec![e];
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            if self.ast.exprs.get(x).kind() == ExprKind::CallExpr
                && let Some(f) = self.callee_decl(x)
                && (self.ast.decls.builtin_id(f)
                    == Some(kiln_ast::decl::builtin::IS_CONSTANT_EVALUATED)
                    || self.is_std_is_constant_evaluated(f))
            {
                return true;
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// Whether function `f` is `std::is_constant_evaluated`.
    fn is_std_is_constant_evaluated(&self, f: DeclId) -> bool {
        self.ast
            .decls
            .get(f)
            .name()
            .as_ident()
            .is_some_and(|s| self.ast.symbols().as_str(s) == "is_constant_evaluated")
            && self.is_in_std_namespace(f)
    }

    /// The integer value of the scalar constant `v` (`bool` as 0/1), if
    /// it is one.
    pub fn const_int(&self, v: ConstValueId) -> Option<i128> {
        match self.ast.consts.scalar(v)? {
            Scalar::Int { bits, signed: true, .. } => bits.to_i128(),
            Scalar::Int { bits, .. } => bits.to_u128().and_then(|u| i128::try_from(u).ok()),
            Scalar::Bool { value, .. } => Some(i128::from(value)),
            _ => None,
        }
    }

    /// The truth value of the scalar constant `v` ([conv.bool]); `None`
    /// for an aggregate.
    pub fn const_truth(&self, v: ConstValueId) -> Option<bool> {
        match self.ast.consts.scalar(v)? {
            Scalar::Bool { value, .. } => Some(value),
            Scalar::Int { bits, .. } => Some(bits.to_u128() != Some(0)),
            Scalar::Float { kind, bits, .. } => Some(bits & !(1u128 << (kind.bits() - 1)) != 0),
            Scalar::Null { .. } => Some(false),
            _ => Some(true),
        }
    }

    /// `v` printed for a note ("expression evaluates to '…'").
    pub(crate) fn const_display(&self, v: ConstValueId) -> String {
        self.ast.consts.display(v, &self.ast.strings, &self.ast, &PrintOptions::DEFAULT)
    }

    /// The location of the diagnostic reporting the failed evaluation
    /// `f`, normally `loc`. As clang (`VerifyIntegerConstantExpression`,
    /// `CheckCompleteVariableDeclaration`, `CheckConvertedConstantExpression`),
    /// a lone "subexpression not valid" note adds nothing but a location:
    /// it is dropped and the diagnostic points where it did.
    pub(crate) fn fold_lone_invalid(f: &mut EvalFailure, loc: Loc) -> Loc {
        match &f.notes[..] {
            [n] if n.msg == "subexpression not valid in a constant expression" => {
                let at = n.loc;
                f.notes.clear();
                at
            }
            _ => loc,
        }
    }

    /// The failed integral constant expression `c` (evaluation failure
    /// `f`, diagnosed at `loc`) where clang's
    /// `VerifyIntegerConstantExpression` allows folding (an enumerator
    /// without a fixed underlying type, a bit-field width, an array
    /// designator): when `c` folds laxly ([`Sema::fold_rvalue_int`]) its
    /// value, with `expression is not an integral constant expression;
    /// folding it to a constant is a GNU extension`
    /// [-Wgnu-folding-constant, off unless -pedantic] and the notes; else
    /// `None` after the `expression is not an integral constant
    /// expression` error.
    pub(crate) fn fold_not_ice(&mut self, c: ExprId, mut f: EvalFailure, loc: Loc) -> Option<i128> {
        let at = Self::fold_lone_invalid(&mut f, loc);
        let folded = self.fold_rvalue_int(c);
        let id = if folded.is_some() {
            kiln_diag::DiagId::sema_expr_not_ice_folded
        } else {
            kiln_diag::DiagId::sema_expr_not_ice
        };
        let at = self.c_not_ice_at(c, at);
        let d = self.not_ice_diag(id, at);
        // C: clang's integer-constant-expression check gives no
        // evaluation notes (WP-1312).
        let d = if self.is_c() { d } else { Self::with_failure_notes(d, f) };
        self.emit(d);
        folded
    }

    /// Where a failed integer constant expression `e`, otherwise reported
    /// at `at`, is reported in C: at its first operand that may not appear
    /// in one, as clang's `CheckICE` locates it
    /// ([`c_assign::c_not_ice_operand`]; WP-1435).
    pub(crate) fn c_not_ice_at(&self, e: ExprId, at: Loc) -> Loc {
        if !self.is_c() {
            return at;
        }
        crate::conv::c_assign::c_not_ice_operand(self, e).map_or(at, |x| self.begin_loc(x))
    }

    /// `id` (`sema_expr_not_ice` or `sema_expr_not_ice_folded`) at `at`:
    /// clang's `err_expr_not_ice` says "integer" in C and "integral" in
    /// C++ (WP-1312).
    pub(crate) fn not_ice_diag(&self, id: kiln_diag::DiagId, at: Loc) -> Diag {
        self.diag(id, at).arg(i32::from(!self.is_c()))
    }

    /// `d` with the notes explaining the failed evaluation `f` (the
    /// reason, the call stack and supporting notes, in clang's order).
    /// The call frames are text notes: each says it is one
    /// ([`kiln_diag::NoteKind::InCallTo`]) and the diagnostic says whether
    /// the backtrace limit cut them (spec/diag.md §10.6).
    pub(crate) fn with_failure_notes(d: Diag, f: EvalFailure) -> Diag {
        let mut cut = false;
        let d = f.notes.into_iter().fold(d, |d, n| {
            let call = n.msg.starts_with("in call to '");
            cut |= n.msg.starts_with("(skipping ") && n.msg.ends_with(" to see all)");
            let d = if n.is_error() {
                d.error_note(n.msg, Span::empty(n.loc))
            } else {
                d.note(n.msg, Span::empty(n.loc))
            };
            if call { d.last_note_kind(kiln_diag::NoteKind::InCallTo) } else { d }
        });
        d.eval_frames(cut)
    }

    /// The constant evaluator of this translation unit.
    pub fn oven(&self) -> &Oven {
        let Some(o) = &self.oven else { unreachable!("the Oven is out during an evaluation") };
        o
    }

    /// Replaces the evaluator with one using `budget` and showing at most
    /// `backtrace_limit` call frames (0: all) in a failure's notes
    /// (`-fconstexpr-steps=` and friends). Call before parsing.
    pub fn set_constexpr_limits(&mut self, budget: Budget, backtrace_limit: usize) {
        let mut oven = Box::new(Oven::new(budget));
        oven.set_backtrace_limit(backtrace_limit);
        self.oven = Some(oven);
    }

    /// Registers `handler` as the Oven's host-call handler (`None`:
    /// removes it), returning the previous one, and declares
    /// `__builtin_kiln_host_call` exactly while one is registered
    /// (spec/host-calls.md §1, §3). Call before parsing.
    pub fn set_host_calls(
        &mut self,
        handler: Option<Box<dyn kiln_oven::HostCalls + Send>>,
    ) -> Option<Box<dyn kiln_oven::HostCalls + Send>> {
        self.host_calls = handler.is_some();
        let Some(o) = &mut self.oven else { unreachable!("the Oven is out during an evaluation") };
        o.set_host_calls(handler)
    }

    /// Records the constant-evaluation profile at `level`
    /// (`-fconstexpr-stats`, `-fconstexpr-profile`; spec/oven.md
    /// "Profile counters"). Call before parsing.
    pub fn set_constexpr_profile(&mut self, level: crate::ProfileLevel) {
        if let Some(o) = &mut self.oven {
            o.set_profile(level);
        }
    }

    /// Arms the evaluator's cost split (`-fconstexpr-profile-split`;
    /// spec/oven.md "Cost split"). Call before parsing.
    pub fn set_constexpr_profile_split(&mut self) {
        if let Some(o) = &mut self.oven {
            o.set_profile_split(true);
        }
    }

    /// The AST and the evaluator, at the end of the translation unit (the
    /// evaluator's [`Oven::stats`] are its `-fconstexpr-report=`).
    pub fn into_parts(mut self) -> (Ast, Oven) {
        let oven = self.finalize_parts();
        (self.ast, oven)
    }

    /// Separates the finished TU's roots and retains its semantic side
    /// tables, for lazy query snapshots when the state is at rest
    /// ([`crate::FinishedSema::is_at_rest`]) and for the start-up facts
    /// ([`crate::FinishedSema::record_static_init_facts`]); after a fatal
    /// error nothing is retained.
    pub fn into_parts_with_state(mut self) -> (Ast, Oven, Option<crate::FinishedSema<'a, 'sm>>) {
        let at_rest = self.end_unit();
        let oven = self.finalize_parts();
        if self.diags.has_fatal() {
            return (self.ast, oven, None);
        }
        let empty = Ast::new(self.ast.symbols_arc(), kiln_ast::types::TypeContext::default());
        let ast = std::mem::replace(&mut self.ast, empty);
        (ast, oven, Some(crate::FinishedSema { sema: self, at_rest }))
    }

    /// The state after the last work at the end of the unit: ready for
    /// ordinary lookups. Whether it is at rest.
    pub(crate) fn end_unit(&mut self) -> bool {
        // The end-of-unit drain can substitute closures after the last
        // top-level declaration has closed. No parser claim remains open.
        self.end_top_level_closures();
        // Queries run as ordinary lookups after the end-of-unit drain.
        self.inst.at_end_of_tu = false;
        // A snapshot leaves this flag out, so a query session never sees
        // it. It is cleared so that the state kept says what is true of it.
        self.inst.stack.drain_phase = false;
        self.snapshot_ready().is_ok()
    }

    /// The tables of the AST that are written once nothing is analysed any
    /// more.
    pub(crate) fn close_tables(&mut self) {
        // The parser flushes the failures before it takes the parts, so at
        // the end of a parse none is left. It stays for an evaluation after
        // the parse (`FinishedSema::record_static_init_facts`), which can
        // substitute.
        self.flush_subst_failed();
        self.ast.build_route_selection_keys();
    }

    fn finalize_parts(&mut self) -> Oven {
        self.close_tables();
        let Some(mut oven) = self.oven.take() else {
            unreachable!("the Oven is out during an evaluation")
        };
        // The splice fast path's count goes to the Oven's report: the
        // evaluations it saved (spec/reflection.md §5).
        oven.note_splice_fast(self.splice_fast);
        *oven
    }
}
