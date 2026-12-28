//! Template argument deduction from a function call
//! ([temp.deduct.call]; spec/sema-templates.md §6.1): explicit
//! arguments first, then each `(P, A)` pair with the call adjustments,
//! then defaults, then the substitution of the deduced arguments into
//! the signature in a SFINAE context. A failure is a
//! [`DeductionFailure`] the overload candidate keeps for its note
//! (§10.4).

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprKind, ValueCategory};
use kiln_ast::ids::{ArgListId, NnsId, TemplateNameId};
use kiln_ast::types::{ArgView, ExcSpec, RefQual, TemplateArg, TemplateName, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    DeduceRegion, DeduceRegions, DeductionStep, FailReason, SkipReason, SubstKind,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::overload::{ArgInfo, CandidateKind, IcsOptions, OverloadCandidateSet, Rewrite};
use crate::templ::args::ConvertedArgs;
use crate::templ::deduce::{
    ActiveDeduceSource, DeducedArgs, DeductionProvenance, NamedPacks, OuterLen, TdfFlags, Tdk,
};
use crate::templ::order::ObjectParam;
use crate::templ::stack::FrameKind;
use crate::templ::subst::{OwnFnPart, Substituter};
use crate::written_keys::{DeductionClose, KeyScopeId, LostAttempt};

/// A failed deduction (clang's `DeductionFailureInfo`).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct DeductionFailure {
    /// Why.
    pub tdk: Tdk,
    /// The arguments deduced so far and the failure detail.
    pub deduced: DeducedArgs,
    /// `SubstitutionFailure`: the arguments substituted.
    pub args: Option<ArgListId>,
    /// `SubstitutionFailure`: the first error captured.
    pub diag: Option<Diag>,
    /// `ConstraintsNotSatisfied`: why (§8.7).
    pub sat: Option<super::concepts::SatId>,
    /// `NonDependentConversionFailure`: the call argument's index and
    /// its bad conversion sequence.
    pub(crate) bad: Option<(usize, crate::overload::Ics)>,
}

/// What a deduction without call arguments matches the template
/// against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DeduceTarget {
    /// Nothing: every argument explicit or defaulted.
    None,
    /// The function type of the address target ([temp.deduct.funcaddr]).
    FuncAddr(QualType),
    /// The type of an explicit instantiation or specialization
    /// ([temp.deduct.decl]): compared without either top-level exception
    /// specification, which is checked against the specialization's
    /// afterwards (clang `adjustCCAndNoReturn(..., AdjustExceptionSpec)`).
    Decl(QualType),
    /// The type a conversion function template converts to
    /// ([temp.deduct.conv]).
    Conversion(QualType),
}

impl DeductionFailure {
    fn new(tdk: Tdk, mut deduced: DeducedArgs) -> Box<DeductionFailure> {
        deduced.deferred_nttp_types = None;
        deduced.deferred_nttp_bounds = None;
        Box::new(DeductionFailure { tdk, deduced, args: None, diag: None, sat: None, bad: None })
    }
}

/// Lazy `Deduction` key scope state threaded across one function template
/// deduction's SFINAE frames (spec/ast.md §18.14.12).
struct DeductionScope {
    ft: DeclId,
    eligible: bool,
    scope: Option<KeyScopeId>,
    explicit_count: usize,
    lambdas: usize,
    outcome: Option<DeductionScopeOutcome>,
    /// The steps that substituted without failure, as the `(args, step,
    /// index)` a failure there would have closed the key with (§18.14.12,
    /// WP-5001); recorded at close by [`Sema::note_deduction_passes`].
    passes: Vec<(ArgListId, DeductionStep, usize)>,
    /// Whether [`Self::pass`] records: `eligible` but for resolution
    /// trials, whose substitutions are real evidence too.
    passes_on: bool,
    /// The regions of the function type this attempt's explicit arguments
    /// substituted into P (§18.14.12, WP-5001), carried by its
    /// `Deduce`-step passes: a pass contradicts a failure in one of them.
    regions: DeduceRegions,
    /// Where the `Deduce`-step failure was, when the substitution knows
    /// (§18.14.12, WP-5001): the part of the function type it failed in,
    /// or `Neutral` for the associated constraints.
    fail_region: Option<DeduceRegion>,
    /// Whether deduction-input provenance is tracked for this attempt
    /// (spec/ast.md §18.14.12, WP-5232; always `false` when keys are off).
    track_provenance: bool,
    /// Provenance moved out of `DeducedArgs` on successful deduction.
    provenance: Option<Box<DeductionProvenance>>,
}

enum DeductionScopeOutcome {
    Aborted,
    /// The associated constraints failed and the scope holds no evidence:
    /// closed like `Aborted` (nothing committed), but the attempt ran to
    /// its end, so the use graph keeps the scope a conduit (spec/ast.md
    /// §18.14.14).
    Unrecorded,
    Failed {
        args: ArgListId,
        step: DeductionStep,
        index: usize,
        reason: FailReason,
        memo_spec: Option<DeclId>,
    },
    Rejected {
        args: ArgListId,
        step: DeductionStep,
        index: usize,
        memo_spec: Option<DeclId>,
    },
}

impl DeductionScope {
    fn fail(
        &mut self,
        args: ArgListId,
        step: DeductionStep,
        index: usize,
        reason: FailReason,
        memo_spec: Option<DeclId>,
    ) {
        self.outcome = Some(DeductionScopeOutcome::Failed { args, step, index, reason, memo_spec });
    }

    fn reject(&mut self, args: ArgListId, step: DeductionStep, index: usize) {
        self.outcome = Some(DeductionScopeOutcome::Rejected { args, step, index, memo_spec: None });
    }

    fn reject_cached(
        &mut self,
        args: ArgListId,
        step: DeductionStep,
        index: usize,
        memo_spec: Option<DeclId>,
    ) {
        self.outcome = Some(DeductionScopeOutcome::Rejected { args, step, index, memo_spec });
    }

    fn abort(&mut self) {
        self.outcome = Some(DeductionScopeOutcome::Aborted);
    }

    fn end_unrecorded(&mut self) {
        self.outcome = Some(DeductionScopeOutcome::Unrecorded);
    }

    /// The step `(args, step, index)` substituted without failure
    /// (§18.14.12, WP-5001): a committed key it contradicts is `diverged`.
    fn pass(&mut self, args: ArgListId, step: DeductionStep, index: usize) {
        if self.passes_on {
            self.passes.push((args, step, index));
        }
    }

    /// The identity this attempt ends at, when it failed or was rejected.
    fn end(&self) -> Option<(ArgListId, DeductionStep, usize)> {
        match self.outcome {
            Some(
                DeductionScopeOutcome::Failed { args, step, index, .. }
                | DeductionScopeOutcome::Rejected { args, step, index, .. },
            ) => Some((args, step, index)),
            Some(DeductionScopeOutcome::Aborted | DeductionScopeOutcome::Unrecorded) | None => None,
        }
    }

    /// Whether this attempt failed at the `Deduce` step.
    fn failed_deduce(&self) -> bool {
        matches!(
            self.outcome,
            Some(DeductionScopeOutcome::Failed { step: DeductionStep::Deduce, .. })
        )
    }
}

fn diag_fail_reason(diag: Option<&Diag>) -> FailReason {
    diag.and_then(Diag::id).map_or(FailReason::MISMATCH, FailReason::diagnostic)
}

/// Notes that a `Deduce`-step substitution failed in `region` (WP-5001),
/// for `map_err`: nothing is written while it succeeds.
fn failed_in(
    at: &mut Option<DeduceRegion>,
    region: DeduceRegion,
) -> impl FnOnce(crate::templ::subst::SubstFail) -> crate::templ::subst::SubstFail + '_ {
    move |e| {
        *at = Some(region);
        e
    }
}

/// Where a whole-function-type substitution failed (WP-5001): a return
/// type is leading or trailing as written; a part not known is left to the
/// failing entry.
#[cold]
fn whole_fail_region(
    s: &Sema<'_, '_>,
    pfn: QualType,
    part: Option<OwnFnPart>,
) -> Option<DeduceRegion> {
    let trailing = || s.ast.types.proto_of(pfn.ty()).is_some_and(|p| p.info().trailing_return());
    part.map(|part| match part {
        OwnFnPart::Return if trailing() => DeduceRegion::TrailingReturn,
        OwnFnPart::Return => DeduceRegion::LeadingReturn,
        OwnFnPart::Params => DeduceRegion::Params,
        OwnFnPart::ExcSpec => DeduceRegion::ExceptionSpec,
    })
}

/// Marks the deduction step reached (feature `op-stats`).
macro_rules! stat_step {
    ($s:literal) => {
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::step($s);
    };
}

impl Sema<'_, '_> {
    /// The explicitly given pack (index, length) that the trailing
    /// function parameter pack with pattern `pat` expands
    /// ([temp.arg.explicit]/9): only the
    /// first template parameter pack takes explicit arguments (it takes
    /// the rest of them), so none when the pattern (`U`, `U&&`, `U*`)
    /// expands another pack (`f<int>(tys<int>, 'a')` for
    /// `template<class... T, class... U> f(tys<T...>, U...)`). A pattern
    /// of another shape is taken to expand the first pack.
    fn trailing_pack_skip(
        &self,
        pat: QualType,
        params: &[DeclId],
        d: &DeducedArgs,
    ) -> Option<(u16, usize)> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("trailing_pack_skip");
        let types = &self.ast.types;
        let mut q = types.canonical(pat);
        while let Some(p) = types.pointee(q) {
            q = types.canonical(p);
        }
        let first = params.iter().position(|&p| self.ast.template_parm(p).is_some_and(|x| x.pack));
        if let TypeView::CanonTemplateTypeParm { depth, index, .. } = types.view(q.ty())
            && depth == u32::from(d.depth)
            && first.is_some_and(|f| f != index as usize)
        {
            return None;
        }
        self.explicit_pack(params, d)
    }

    /// The function parameter packs whose pattern also expands the
    /// explicitly specified pack (the last explicit argument, when a
    /// pack: [temp.arg.explicit]/9) against the other packs of the
    /// pattern, and the leading return type `ret` and the parameter
    /// types that name the pack in a nested expansion (`Z<TTs<Us>...>`,
    /// `TTs` an enclosing class's pack): one shorter than the explicit
    /// pack can never match (clang reports it substituting the explicit
    /// arguments, with the pack partially substituted: "at least 3 vs.
    /// 2"). The failure, if any.
    #[allow(clippy::too_many_arguments, reason = "the step's inputs")]
    fn check_partial_pack_lengths(
        &mut self,
        ft: DeclId,
        d: &DeducedArgs,
        levels: &crate::templ::args::MultiLevelArgs,
        ret: Option<QualType>,
        tys: &[QualType],
        shown: ArgListId,
        loc: Loc,
        dscope: &mut DeductionScope,
    ) -> Option<Box<DeductionFailure>> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("check_partial_pack_lengths");
        let n = self.ast.types.args(shown).len();
        let last = n.checked_sub(1)?;
        if !matches!(d.args.get(last).map(TemplateArg::view), Some(ArgView::Pack(_))) {
            return None;
        }
        let partial = (d.depth, u16::try_from(last).ok()?);
        let names_partial = |s: &Self, t: QualType| {
            let mut used = vec![false; last + 1];
            s.mark_used_type(t, u32::from(partial.0), &mut used, 0);
            used[last]
        };
        let types: Vec<(QualType, bool)> = ret
            .into_iter()
            .chain(tys.iter().copied())
            .map(|t| {
                let pat = crate::templ::pack::type_pattern(self, t);
                (pat.unwrap_or(t), pat.is_some())
            })
            .collect();
        for (t, expansion) in types {
            // Another type names the pack only in a nested expansion;
            // one that does not name it cannot fail this way.
            if !expansion && !names_partial(self, t) {
                continue;
            }
            let r = self.in_deduction_sfinae_frame(
                FrameKind::ExplicitArgSubstitution,
                Some(ft),
                Some(shown),
                loc,
                &mut Vec::new(),
                false,
                Some(dscope),
                |s| {
                    s.in_template_context(ft, |s| {
                        let mut sub = Substituter::new(s, levels);
                        sub.partial_pack = Some(partial);
                        if expansion {
                            let _ =
                                sub.expand_type_pattern(t, loc, None, false, |sub| sub.ty(t, loc));
                        } else {
                            let _ = sub.ty(t, loc);
                        }
                    });
                },
            );
            if let Some(((), Err(Some(diag)))) = r
                && diag.id() == Some(DiagId::sema_pack_length_mismatch_partial)
            {
                let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d.clone());
                f.args = Some(shown);
                f.diag = Some(diag);
                return Some(f);
            }
        }
        None
    }

    /// Runs `f` in a SFINAE frame of `kind` for template `ft` showing
    /// `args`: its result, and the first error captured (`Some` when
    /// substitution failed). `None` when the instantiation depth limit
    /// stops it.
    pub(crate) fn in_sfinae<R>(
        &mut self,
        kind: FrameKind,
        ft: DeclId,
        args: Option<ArgListId>,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        self.in_sfinae_held(kind, ft, args, loc, &mut Vec::new(), f)
    }

    /// Probes a conversion or overload set under SFINAE without using
    /// the TU sentinel as the owner of a template substitution.
    pub(crate) fn in_constraint_trial<R>(
        &mut self,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        self.in_constraint_trial_held(loc, &mut Vec::new(), f)
    }

    /// [`Self::in_constraint_trial`], the warnings the frame held back
    /// appended to `held`.
    pub(crate) fn in_constraint_trial_held<R>(
        &mut self,
        loc: Loc,
        held: &mut Vec<Diag>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        self.in_deduction_sfinae_frame(
            FrameKind::ConstraintSubstitution,
            None,
            None,
            loc,
            held,
            false,
            None,
            f,
        )
    }

    /// [`Self::in_sfinae`], the warnings the frame held back (and nothing
    /// took) appended to `held`: one deduction's phases share them, as
    /// clang's `TemplateDeductionInfo` does (§5.7).
    pub(crate) fn in_sfinae_held<R>(
        &mut self,
        kind: FrameKind,
        ft: DeclId,
        args: Option<ArgListId>,
        loc: Loc,
        held: &mut Vec<Diag>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        // `std::meta::substitute` forms a template-id whose alias,
        // default template arguments and constraints record rows keyed by
        // the template itself: a substitution that succeeds keeps them
        // (spec/ast.md §18.9.2).
        // A non-template guide's alias check also keeps its written
        // alias template as the owner because there is no specialization.
        let keep_own = kind == FrameKind::MetaSubstitution
            || (kind == FrameKind::DeducedArgSubstitution
                && self.kind_of(ft) == DeclKind::TypeAliasTemplate);
        self.in_sfinae_frame(kind, ft, args, loc, held, keep_own, f)
    }

    /// [`Self::in_sfinae_held`]; `keep_own`: the written-reference rows
    /// recorded for `ft` itself survive a frame that ends without a
    /// substitution failure (a default template argument's, re-keyed to
    /// the specialization when the deduction forms it, spec/ast.md
    /// §18.9.3).
    #[allow(clippy::too_many_arguments, reason = "the frame's parts")]
    fn in_sfinae_frame<R>(
        &mut self,
        kind: FrameKind,
        ft: DeclId,
        args: Option<ArgListId>,
        loc: Loc,
        held: &mut Vec<Diag>,
        keep_own: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        self.in_deduction_sfinae_frame(kind, Some(ft), args, loc, held, keep_own, None, f)
    }

    #[allow(clippy::too_many_arguments, reason = "the frame's parts and optional deduction scope")]
    fn in_deduction_sfinae_frame<R>(
        &mut self,
        kind: FrameKind,
        owner: Option<DeclId>,
        args: Option<ArgListId>,
        loc: Loc,
        held: &mut Vec<Diag>,
        keep_own: bool,
        deduction: Option<&mut DeductionScope>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("in_sfinae_held");
        let ft = owner.unwrap_or(self.ast.tu);
        let pushed = if owner.is_some() {
            self.push_inst_frame(kind, ft, ft, loc)
        } else {
            self.push_constraint_trial(loc)
        };
        if !pushed {
            return None;
        }
        if let Some(fr) = self.inst.stack.frames.last_mut() {
            fr.sfinae = Some(true);
        }
        if let Some(a) = args {
            self.set_frame_args(a);
        }
        let attached = if let Some(ds) = deduction
            && ds.eligible
        {
            if let Some(id) = ds.scope {
                self.key_scope_attach_frame(id);
                Some(id)
            } else {
                let id = self.key_scope_open_deduction(ds.ft);
                ds.scope = id;
                id
            }
        } else {
            None
        };
        self.push_sfinae_state();
        let mark = self.ast.exprs.len();
        let wmark = self.written_spec_mark();
        let r = f(self);
        // A non-static member named without an object in the substituted
        // signature (`decltype(sizeof(C::f))`) is a substitution failure
        // ([temp.deduct.general]/8), not an error at the end of the
        // enclosing full-expression.
        if !self.member_refs.is_empty() {
            self.flush_member_refs_since(mark);
        }
        let mut st = self.pop_sfinae_state();
        if let Some(id) = attached {
            self.key_scope_detach_frame(id);
        }
        self.pop_inst_frame();
        held.append(&mut st.warnings);
        let failed = if st.errors > 0 { Err(st.first) } else { Ok(()) };
        // A constraint's names are recorded for the declaration whose
        // constraints they are, satisfied or not (spec/ast.md §18.9.3).
        if let Some(m) = wmark
            && !kind.is_constraint_substitution()
            && !(keep_own && failed.is_ok())
        {
            self.end_written_spec_sfinae(m, ft, failed.is_err());
        }
        Some((r, failed))
    }

    /// The function declaration a function template declares (its
    /// pattern, instantiated for a member template of a class template
    /// specialization).
    pub(crate) fn templated_function(&self, ft: DeclId) -> Option<DeclId> {
        self.pattern_of(ft).filter(|&f| self.ast.decls.get(f).kind().is_function())
    }

    /// Deduces the template arguments of function template `ft` for a
    /// call with arguments `args` (`explicit` the explicitly-specified
    /// template arguments, as written) and forms the specialization
    /// (§6.1). `object`: `args` has no slot for an object argument the
    /// template's implicit object parameter takes. `opts[i]`: the
    /// options of `args[i]`'s conversion sequence, for the
    /// non-dependent parameters checked before the function type is
    /// substituted ([temp.deduct.call]/10, CWG1391).
    pub(crate) fn deduce_call(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        args: &[ArgInfo],
        opts: &[IcsOptions],
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("deduce_call");
        self.deduce_spec(ft, explicit, Some((args, opts)), DeduceTarget::None, loc)
    }

    /// The specialization of `ft` whose type matches the function type
    /// `target` (the address of an overload set, [temp.deduct.funcaddr]):
    /// P is the template's function type, A `target`.
    pub(crate) fn deduce_funcaddr(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        target: QualType,
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        self.deduce_spec(ft, explicit, None, DeduceTarget::FuncAddr(target), loc)
    }

    /// The specialization of `ft` an explicit instantiation or
    /// specialization of type `target` names ([temp.deduct.decl]): as
    /// [`Self::deduce_funcaddr`], but neither top-level exception
    /// specification takes part (nothing is deduced from it, and the
    /// template's is not substituted).
    pub(crate) fn deduce_decl(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        target: QualType,
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        self.deduce_spec(ft, explicit, None, DeduceTarget::Decl(target), loc)
    }

    /// The specialization of conversion function template `ft` that
    /// converts to `to` ([temp.deduct.conv]): P is the template's
    /// conversion type, A `to` (a reference type for a reference
    /// binding).
    pub(crate) fn deduce_conversion(
        &mut self,
        ft: DeclId,
        to: QualType,
        obj: Option<ArgInfo>,
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        // An explicit object parameter is deduced from the object
        // argument too (clang's `DeduceTemplateArguments` for a
        // conversion function template, [temp.deduct.call]).
        let objs: Vec<ArgInfo> = obj.into_iter().collect();
        let opts = [IcsOptions::NONE];
        let call = (!objs.is_empty()).then_some((&objs[..], &opts[..]));
        let spec = self.deduce_spec(ft, None, call, DeduceTarget::Conversion(to), loc)?;
        if !self.specialize_lambda_conversion(ft, spec, loc) {
            let n = self.template_params(ft).len();
            let d = DeducedArgs::new(self.template_param_depth(ft), n);
            return Err(DeductionFailure::new(Tdk::NonDeducedMismatch, d));
        }
        Ok(spec)
    }

    /// Function type `f` returning `ret`.
    fn with_return_type(&mut self, f: QualType, ret: QualType) -> QualType {
        let Some(p) = self.ast.types.proto(f).copied() else { return f };
        let ps = self.ast.types.params(&p).to_vec();
        let exc = self.written_exc_spec(f);
        self.ast.types.function(ret, &ps, p.info(), exc)
    }

    /// The address of specialization `spec` of a function template with
    /// a deduced return type, taken for function type `target`: its
    /// return type is deduced from its definition (clang
    /// `DeduceReturnType` in `DeduceTemplateArguments`) and must be
    /// `target`'s. `Some(spec's type)` when it is not; `None` also while
    /// it stays undeduced (the use reports that).
    fn deduced_return_mismatch(
        &mut self,
        spec: DeclId,
        target: QualType,
        loc: Loc,
    ) -> Option<QualType> {
        let ret_of =
            |s: &Self, t: QualType| s.ast.types.proto(t).map(kiln_ast::types::FuncProto::ret);
        let _ = self.ast.decls.get(spec).ty()?;
        let _ = self.try_deduce_return_type(spec, loc);
        let sty = self.ast.decls.get(spec).ty()?;
        let (sret, tret) = (ret_of(self, sty)?, ret_of(self, target)?);
        if self.contains_undeduced_auto(sret) || self.ast.types.same_type(sret, tret) {
            return None;
        }
        Some(sty)
    }

    /// The specialization of `ft` a template-id with the explicit
    /// arguments `explicit` names without a call or a target type
    /// ([over.over]/3, [temp.arg.explicit]/4): every argument explicit
    /// or defaulted.
    pub(crate) fn deduce_explicit_only(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        self.deduce_spec(ft, explicit, None, DeduceTarget::None, loc)
    }

    /// [`Self::deduce_call`]; `call` `None` for no call (no arity
    /// check, nothing deduced from arguments).
    fn deduce_spec(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        call: Option<(&[ArgInfo], &[IcsOptions])>,
        target: DeduceTarget,
        loc: Loc,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        #[cfg(feature = "op-stats")]
        let (entry, key, outer) = {
            let entry = match target {
                DeduceTarget::None if call.is_some() => "call",
                DeduceTarget::None => "explicit",
                DeduceTarget::FuncAddr(_) => "funcaddr",
                DeduceTarget::Decl(_) => "decl",
                DeduceTarget::Conversion(_) => "conv",
            };
            let key = call.map(|(a, _)| {
                let v: Vec<_> = a.iter().map(|x| (x.ty, x.vk as u8, x.list.is_some())).collect();
                crate::templ::deduce_stats::key(
                    self.ast.first(ft).index(),
                    explicit.map(ArgListId::index),
                    &v,
                )
            });
            let outer = crate::templ::deduce_stats::begin(self.ast.first(ft).index());
            (entry, key, outer)
        };
        let mut params = self.deduce_scratch.pop().unwrap_or_default();
        // A lambda in the signature is numbered in the template's
        // pattern (spec/sema-lambda.md §3.5, WP-1077).
        let site = self.templated_function(ft).map(|p| self.begin_signature_mangling(ft, p));
        let wmark = self.written_spec_mark();
        let converted = call.and_then(|(args, _)| args.iter().find_map(|a| a.expr));
        let trait_mark = self.begin_trait_oper_watch(loc, converted);
        let caller = self.deduction_caller_mark();
        let written_lookup = self.begin_written_substitution_attempt(ft, caller);
        let default_attempt = self.begin_deduced_default_attempt();
        let ft_first = self.ast.first(ft);
        let mut dscope = self.new_deduction_scope(ft_first, written_lookup);
        let mut r =
            self.deduce_spec_steps(ft, explicit, call, target, loc, &mut params, &mut dscope);
        let provenance = dscope
            .provenance
            .take()
            .or_else(|| r.as_mut().err().and_then(|f| f.deduced.provenance.take()));
        if let Err(ref mut f) = r {
            f.deduced.provenance = None;
        }
        let signature_missed = self.deduced_signature_missed(ft, &r);
        self.end_deduced_default_attempt(default_attempt, r.is_ok(), signature_missed);
        let lookup = self.end_written_substitution_attempt(written_lookup);
        let keys_before = self.ast.written_refs.subst_key_len();
        let (key, memo_hit, lost) =
            self.finish_deduction_scope(&dscope, r.is_ok(), lookup.as_ref());
        if let Some(k) = key
            && dscope.failed_deduce()
        {
            self.note_deduce_fail_regions(k, dscope.fail_region);
        }
        if !dscope.passes.is_empty() {
            let end = if r.is_ok() { None } else { dscope.end() };
            let (ft, count) = (dscope.ft, dscope.explicit_count);
            self.note_deduction_passes(ft, count, dscope.regions, &dscope.passes, end);
        }
        if let Some(k) = key {
            self.note_selection_attempt_key(k);
        }
        if let Some(prov) = provenance {
            let spec = r.as_ref().ok().copied().map(|s| self.ast.first(s));
            self.note_deduction_input_provenance(ft_first, key, spec, *prov);
        }
        if r.is_err() {
            let was_repeat = key.is_some_and(|k| k.index() < keys_before);
            self.record_discarded_attempt(lookup, key, caller, memo_hit, was_repeat);
            if key.is_none() {
                self.charge_lost_attempt(lost, SubstKind::Deduction, ft_first, caller, loc);
            }
        }
        if let Some(m) = wmark {
            self.end_written_spec_deduction(m, ft, r.as_ref().ok().copied());
        }
        self.end_trait_oper_watch(trait_mark, r.is_err());
        if let Some(site) = site {
            self.end_signature_mangling(site);
        }
        self.deduce_scratch.push(params);
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::tally(
            "template",
            format!(
                "{} {:?} explicit={}",
                self.decl_name_str(self.ast.decls.get(ft).name()),
                r.as_ref().map_or_else(|f| f.tdk, |_| Tdk::Success),
                explicit.is_some()
            ),
        );
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::end(
            entry,
            r.as_ref().map_or_else(|f| f.tdk, |_| Tdk::Success),
            key,
            &outer,
        );
        r
    }

    /// Builds the per-attempt deduction bookkeeping scope.
    fn new_deduction_scope(&self, ft: DeclId, written_lookup: bool) -> DeductionScope {
        let is_ft = self.ast.written_refs.subst_keys_on()
            && self.kind_of(ft) == DeclKind::FunctionTemplate
            && self.key_scopes.image_builds == 0;
        let passes_on = is_ft && written_lookup;
        let eligible = passes_on && !self.in_written_resolution_trial();
        let track_provenance = is_ft
            && !self.in_written_resolution_trial()
            && self.key_scopes.shadow_alias_replays == 0;
        DeductionScope {
            ft,
            eligible,
            scope: None,
            explicit_count: 0,
            lambdas: self.ast.exprs.lambdas.len(),
            outcome: None,
            passes: Vec::new(),
            passes_on,
            regions: DeduceRegions::CALL,
            fail_region: None,
            track_provenance,
            provenance: None,
        }
    }

    /// Closes the deduction's key scope: the key it committed or matched,
    /// whether that was a memoised repeat, and what a failure without a key
    /// owes its caller ([`Sema::key_scope_lost_attempt`]).
    fn finish_deduction_scope(
        &mut self,
        dscope: &DeductionScope,
        succeeded: bool,
        lookup: Option<&crate::written_specs::WrittenLookupAttempt>,
    ) -> (Option<kiln_ast::written_refs::SubstKeyId>, bool, LostAttempt) {
        let Some(id) = dscope.scope else {
            return (None, false, LostAttempt::Unfit);
        };
        if succeeded {
            let _ = self.close_deduction_key(id, DeductionClose::Succeeded);
            return (None, false, LostAttempt::Unfit);
        }
        let reached = lookup.map_or(&[][..], |a| a.occurrences.as_slice());
        let args = match dscope.outcome {
            Some(
                DeductionScopeOutcome::Failed { args, .. }
                | DeductionScopeOutcome::Rejected { args, .. },
            ) => Some(args),
            Some(DeductionScopeOutcome::Aborted | DeductionScopeOutcome::Unrecorded) | None => None,
        };
        let stable = self.key_scope_stable(id, dscope.lambdas, args);
        let lost = if args.is_some() {
            self.key_scope_lost_attempt(id, stable, args)
        } else {
            LostAttempt::Unfit
        };
        match dscope.outcome {
            Some(DeductionScopeOutcome::Failed { args, step, index, reason, memo_spec }) => (
                self.close_deduction_key(
                    id,
                    DeductionClose::Failed {
                        args,
                        step,
                        explicit_count: dscope.explicit_count,
                        index,
                        reason,
                        reached,
                        stable,
                        memo_spec,
                    },
                ),
                memo_spec.is_some(),
                lost,
            ),
            Some(DeductionScopeOutcome::Rejected { args, step, index, memo_spec }) => (
                self.close_deduction_key(
                    id,
                    DeductionClose::Rejected {
                        args,
                        step,
                        explicit_count: dscope.explicit_count,
                        index,
                        reached,
                        stable,
                        memo_spec,
                    },
                ),
                memo_spec.is_some(),
                lost,
            ),
            Some(DeductionScopeOutcome::Aborted) | None => {
                let _ = self.close_deduction_key(id, DeductionClose::Aborted);
                (None, false, LostAttempt::Unfit)
            }
            Some(DeductionScopeOutcome::Unrecorded) => {
                self.close_deduction_key_unrecorded(id);
                (None, false, LostAttempt::Unfit)
            }
        }
    }

    /// The checks of §6.1 that need nothing substituted or allocated, in
    /// the full path's order: `ft` (its first declaration) declares a
    /// function (else `MiscellaneousDeductionFailure`), is valid (else
    /// `Invalid`), and a call of `nargs` arguments has at least the
    /// parameters without a default ([temp.deduct.call]/1; else
    /// `TooFewArguments`). `Ok` the template's function.
    fn deduce_head(&self, ft: DeclId, nargs: Option<usize>) -> Result<DeclId, Tdk> {
        stat_step!("invalid");
        let Some(templated) = self.templated_function(ft) else {
            return Err(Tdk::MiscellaneousDeductionFailure);
        };
        // clang `DeduceTemplateArguments`: an invalid template (its
        // function has an invalid parameter or return type, already
        // reported) deduces nothing.
        if (self.ast.decls.get(templated).has(DeclFlags::INVALID)
            && !self.templ.body_invalid.contains(&templated))
            || self.ast.decls.get(ft).has(DeclFlags::INVALID)
        {
            return Err(Tdk::Invalid);
        }
        // [temp.deduct.call]/1: clang checks the call's arity against
        // the written parameters before substituting the explicit
        // arguments (the maximum is checked once the parameter types are
        // known, below).
        stat_step!("arity-pre");
        if nargs.is_some_and(|k| k < self.fn_min_args(templated)) {
            return Err(Tdk::TooFewArguments);
        }
        Ok(templated)
    }

    /// §6.1 step 1, the substitution: `ft`'s function parameter types
    /// `tys` with the explicit arguments `levels` substituted (a function
    /// parameter pack keeps its pattern; a non-trailing one expands to its
    /// explicit elements, counted in the third result), and, for `whole`
    /// (`Some` the template's function type), the whole function type.
    /// `ret`: the return type, substituted and only checked (clang
    /// `SubstituteExplicitTemplateArguments` substitutes the return type
    /// for a call too, so `enable_if_t<C<A>, R> f(const S<A>&)` with `A`
    /// explicit fails before the conversion to `S<A>` instantiates it,
    /// CWG1391): first when written before the parameters, after them
    /// when trailing ([`ExplicitRet`]).
    /// Runs under the caller's `ExplicitArgSubstitution` frame.
    #[inline(never)]
    #[allow(clippy::too_many_arguments, reason = "the step's inputs")]
    fn subst_explicit_param_types(
        &mut self,
        ft: DeclId,
        levels: &crate::templ::args::MultiLevelArgs,
        tys: &[QualType],
        whole: Option<QualType>,
        ret: Option<ExplicitRet<'_>>,
        partial: Option<(u16, u16)>,
        (name_loc, loc): (Loc, Loc),
        fail_at: &mut Option<DeduceRegion>,
    ) -> Result<(Vec<QualType>, Option<QualType>, usize), crate::templ::subst::SubstFail> {
        // A parameter whose type deduces the explicitly given pack `Ts`
        // keeps it unsubstituted, so deduction may extend it: clang
        // retains the expansion, `tuple<Ts...>` with `Ts = {int}` given
        // being `tuple<int, Ts...>` (`f<int>(tuple<int, float>)`).
        let names_partial = |s: &Self, t: QualType| {
            partial.is_some_and(|(depth, i)| {
                let mut used = vec![false; usize::from(i) + 1];
                s.mark_used_type(t, u32::from(depth), &mut used, 0);
                used[usize::from(i)]
            })
        };
        // Access is checked from the template's own declaration, as in
        // the final substitution (`friend_template_access_ctx`): a class
        // befriending the template grants its signature access
        // ([temp.friend]/1, WP-1493).
        let at = self.templated_or_self(ft);
        self.in_template_context(ft, |s| {
            s.access_ctx = Some(at);
            let mut sub = Substituter::new(s, levels);
            sub.final_subst = true;
            // Each type at its own written occurrence, as in the final
            // substitution (spec/sema-templates.md §5.8): not the one
            // nearest the call.
            if let Some(ExplicitRet::Leading(r)) = ret {
                let scope = sub.signature_scope(at, None, loc);
                sub.with_written_scope(scope, |sub| sub.ty(r, loc))
                    .map_err(failed_in(fail_at, DeduceRegion::LeadingReturn))?;
            }
            // A function parameter pack keeps its pattern: the
            // explicitly given prefix may be extended by deduction.
            // A non-trailing one is a non-deduced context
            // ([temp.deduct.type]/5.7): its explicit elements are
            // all of it (clang keeps the expansion, unexpanded, in
            // the parameter count).
            let params = DeduceRegion::Params;
            let mut v = Vec::with_capacity(tys.len());
            let mut kept = 0usize;
            for (j, &t) in tys.iter().enumerate() {
                let scope = sub.signature_scope(at, Some(j), loc);
                let Some(pat) = crate::templ::pack::type_pattern(sub.sema, t) else {
                    if names_partial(sub.sema, t) {
                        // Kept for deduction, but checked with the
                        // explicit arguments, the given pack retained:
                        // `tup<Ts..., L<Us, typename T::type>...>` fails
                        // with `T = int` even when `Us` deduces empty
                        // (WP-3380).
                        sub.partial_pack = partial;
                        let r = sub.with_written_scope(scope, |sub| sub.ty(t, loc));
                        sub.partial_pack = None;
                        r.map_err(failed_in(fail_at, params))?;
                        v.push(t);
                        continue;
                    }
                    let t = sub.with_written_scope(scope, |sub| sub.ty(t, loc));
                    let t = t.and_then(|t| sub.param_type(t, loc));
                    v.push(t.map_err(failed_in(fail_at, params))?);
                    continue;
                };
                if j + 1 == tys.len() {
                    // The trailing pack keeps its pattern for deduction,
                    // but the explicit arguments are substituted into it
                    // all the same ([temp.deduct.general]/2-3): with
                    // `T = int`, `L<Ts, typename T::type>...` fails here
                    // whatever `Ts` turns out to be, also empty, where
                    // the final substitution never forms the pattern
                    // (§7.2's sweep; WP-3380). The explicitly given pack
                    // is a lower bound ([temp.arg.explicit]/9), so the
                    // expansion is retained, not a length conflict.
                    sub.partial_pack = partial;
                    let r = sub.with_written_scope(scope, |sub| {
                        sub.pack.cut_reason = SkipReason::PackElement;
                        sub.expand_type_pattern(pat, loc, None, false, |sub| sub.ty(pat, loc))
                    });
                    sub.partial_pack = None;
                    r.map_err(failed_in(fail_at, params))?;
                    v.push(t);
                    continue;
                }
                let e = sub.with_written_scope(scope, |sub| {
                    sub.pack.cut_reason = SkipReason::PackElement;
                    sub.expand_type_pattern(pat, loc, None, false, |sub| sub.ty(pat, loc))
                });
                match e.map_err(failed_in(fail_at, params))? {
                    crate::templ::pack::Expansion::Elements(e) => {
                        for t in e {
                            v.push(sub.param_type(t, loc).map_err(failed_in(fail_at, params))?);
                        }
                        kept += 1;
                    }
                    crate::templ::pack::Expansion::Unexpanded(_) => v.push(t),
                }
            }
            // clang `BuildFunctionType` reports at the function's
            // name (`Function->getLocation()`).
            let f = match whole {
                Some(pfn) => {
                    sub.type_begin = Some(name_loc);
                    sub.own_fn_type = true;
                    sub.own_fn_decl = Some(at);
                    let f = sub.ty(pfn, loc);
                    sub.own_fn_type = false;
                    sub.own_fn_decl = None;
                    sub.type_begin = None;
                    if f.is_err() {
                        *fail_at = whole_fail_region(sub.sema, pfn, sub.own_fn_failed);
                    }
                    Some(f?)
                }
                None => None,
            };
            // The written parameters' Swift ABIs against their substituted
            // types (clang `SubstParmVarDecl` instantiates the ABI
            // attributes: "'swift_context' parameter must have pointer
            // type", a substitution failure; WP-1857).
            if let Some(fty) = f
                && let Some(p) = sub.sema.ast.types.proto(fty).copied()
                && p.info().param_abis() != 0
            {
                let params = sub.sema.ast.types.params(&p).to_vec();
                for (i, &t) in params.iter().enumerate() {
                    let abi = sub.sema.ast.types.param_abi(p.info(), i);
                    if !sub.sema.param_abi_type_ok(abi, t, name_loc) {
                        *fail_at = Some(DeduceRegion::Params);
                        return Err(crate::templ::subst::SubstFail);
                    }
                }
            }
            // A trailing return type, after the parameters (clang
            // substitutes in lexical order).
            if let Some(ExplicitRet::Trailing(r, levels)) = ret {
                let mut sub = Substituter::new(s, levels);
                sub.final_subst = true;
                let scope = sub.signature_scope(at, None, loc);
                sub.with_written_scope(scope, |sub| sub.ty(r, loc))
                    .map_err(failed_in(fail_at, DeduceRegion::TrailingReturn))?;
            }
            Ok((v, f, kept))
        })
    }

    /// The failure [`Self::deduce_head`]'s `tdk` is: nothing deduced, at
    /// `loc`.
    pub(crate) fn deduce_head_failure(
        &self,
        ft: DeclId,
        tdk: Tdk,
        loc: Loc,
    ) -> Box<DeductionFailure> {
        let mut d = DeducedArgs::new(self.template_param_depth(ft), self.template_param_count(ft));
        d.loc = loc;
        DeductionFailure::new(tdk, d)
    }

    /// The pre-filter of a call candidate (WP-657; spec/sema-templates.md §6.1):
    /// the `Tdk` [`Self::deduce_call`] of `ft` with `nargs` arguments
    /// fails with before it substitutes or allocates anything, found
    /// without the argument lists; its failure is
    /// [`Self::deduce_head_failure`] of the first declaration. `None`
    /// when the full deduction is needed, and always under
    /// [`crate::Sema::full_deduction`].
    pub(crate) fn deduce_call_prefail(&self, ft: DeclId, nargs: usize) -> Option<Tdk> {
        if self.full_deduction {
            return None;
        }
        self.deduce_head(self.ast.first(ft), Some(nargs)).err()
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the steps of §6.1 in order"
    )]
    fn deduce_spec_steps(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        call: Option<(&[ArgInfo], &[IcsOptions])>,
        target: DeduceTarget,
        loc: Loc,
        params_buf: &mut Vec<DeclId>,
        dscope: &mut DeductionScope,
    ) -> Result<DeclId, Box<DeductionFailure>> {
        let (args, arg_opts) = call.unwrap_or((&[], &[]));
        let ft = self.ast.first(ft);
        let templated = match self.deduce_head(ft, call.map(|(a, _)| a.len())) {
            Ok(t) => t,
            Err(tdk) => return Err(self.deduce_head_failure(ft, tdk, loc)),
        };
        self.template_params_into(ft, params_buf);
        let params: &[DeclId] = params_buf;
        self.note_nttp_deduction_gap(params);
        let depth = self.template_param_depth(ft);
        let n = params.len();
        let mut d = DeducedArgs::new(depth, n);
        d.loc = loc;
        d.params =
            self.ast.template_info(ft).map(|i| self.ast.templates.param_list(i.params).params);
        if dscope.track_provenance {
            d.provenance = Some(Box::new(DeductionProvenance::new(n)));
        }
        d.nttp_types = true;
        d.deferred_nttp_types = Some(Vec::new());
        d.deferred_nttp_bounds = Some(Vec::new());
        d.aggregate = self.templ.ctad_origin.get(&ft) == Some(&super::ctad::GuideOrigin::Aggregate);
        d.class_params = self.templ.ctad_class_params.get(&ft).copied().unwrap_or(0);
        let name_loc = self.ast.decls.get(templated).loc();
        // The warnings the phases before the specialization is formed
        // hold back (§5.7): kept with it on success, else dropped.
        let mut held: Vec<Diag> = Vec::new();
        let is_pack = |s: &Self, p: DeclId| s.ast.template_parm(p).is_some_and(|x| x.pack);
        // [temp.arg.explicit]/9: a template parameter pack anywhere in the
        // list (`template <class... A, class T>`) takes every remaining
        // explicit argument; only a list without one has a maximum arity.
        // An expanded parameter pack takes exactly its element count
        // ([temp.variadic]/5).
        let mut max_written = 0usize;
        let mut has_pack = false;
        for &p in params {
            match self.expanded_pack_types(p) {
                Some(t) => max_written += t.len(),
                None if is_pack(self, p) => has_pack = true,
                None => max_written += 1,
            }
        }
        // §6.1 step 1: the explicitly-specified arguments.
        let (mut ptys, variadic) = self.proto_param_types(templated);
        // CWG1391: the parameters the explicit arguments make
        // non-dependent (published on success; nested deductions in
        // between overwrite the field).
        let mut nondep = 0u64;
        // [temp.deduct.funcaddr]: P is the function type, with the
        // explicit arguments substituted below.
        let mut pfn = self.ast.decls.get(templated).ty().unwrap_or(QualType::ERROR);
        // [temp.deduct.decl], [temp.inst]/14: a declaration's match leaves
        // the template's exception specification alone (it is instantiated
        // when the specialization's is checked, not substituted here, so
        // `noexcept(T::value)` is no substitution failure); a non-dependent
        // one is kept for the mismatch note.
        let pexc = self.written_exc_spec(pfn);
        if matches!(target, DeduceTarget::Decl(_)) {
            pfn = self.with_exc_spec(pfn, ExcSpec::None);
        }
        // Expanded non-trailing function parameter packs.
        let mut retained = 0usize;
        let written: Vec<TemplateArg> =
            explicit.map(|l| self.ast.types.args(l).to_vec()).unwrap_or_default();
        dscope.explicit_count = written.len();
        // [temp.deduct.call]/1: clang checks the call's arity against
        // the written parameters before substituting the explicit
        // arguments, so `f<void>()` of `f(T&)` is "requires 1 argument"
        // rather than a substitution failure. A function parameter pack
        // anywhere leaves the maximum to the check after substitution.
        stat_step!("arity-pre");
        if let Some((a, _)) = call {
            let any_pack =
                ptys.iter().any(|&t| crate::templ::pack::type_pattern(self, t).is_some());
            if a.len() > ptys.len() && !variadic && !any_pack {
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                return Err(DeductionFailure::new(Tdk::TooManyArguments, d));
            }
        }
        stat_step!("explicit");
        let mut explicit_cap = crate::templ::NttpCapture::default();
        let mut explicit_checked = 0usize;
        if !written.is_empty() {
            #[cfg(feature = "op-stats")]
            let _te = crate::templ::deduce_stats::timer("step-explicit");
            if written.len() > max_written && !has_pack {
                // clang: a substitution failure with the arity message.
                let msg = self
                    .diag(DiagId::sema_template_arg_list_different_arity, loc)
                    .arg(1u8)
                    .arg(1u8)
                    .arg(self.decl_name(ft));
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                f.diag = Some(msg);
                return Err(f);
            }
            let mut bad = None;
            // Written-reference rows from substituting prior arguments into
            // a parameter's type or TTP head are re-keyed to the formed
            // specialization once deduction succeeds (`deduce_spec`;
            // spec/ast.md §18.9.2, §18.9.3).
            // `in_sfinae_frame` pushes one `ExplicitArgSubstitution` frame.
            let cap_frame =
                crate::templ::NttpCapture::for_args(&self.ast, &written, self.inst.stack.len() + 1);
            let pushed_cap = !cap_frame.owned_exprs.is_empty();
            if pushed_cap {
                self.nttp_resolve.capture.push(cap_frame);
            }
            // The `NttpType` keys the explicit arguments open spell their
            // prior arguments as these (spec/ast.md §18.14.13): written at
            // the call, or formed when an enclosing substitution formed
            // the call.
            let formed = self.inst.stack.in_instantiation_record();
            let r = self.in_deduction_sfinae_frame(
                FrameKind::ExplicitArgSubstitution,
                Some(ft),
                None,
                loc,
                &mut held,
                true,
                Some(dscope),
                |s| {
                    s.with_conv_spelling(ft, formed, |s| {
                        let mut wi = 0usize;
                        for (i, &parm) in params.iter().enumerate() {
                            let Some(&w) = written.get(wi) else { break };
                            explicit_checked = i + 1;
                            let prior: Vec<TemplateArg> = d.args[..i].to_vec();
                            // An expanded parameter pack takes one argument per
                            // element type ([temp.variadic]/5).
                            if let Some(tys) = s.expanded_pack_types(parm) {
                                let mut v = Vec::new();
                                while let Some(&w) = written.get(wi).filter(|_| v.len() < tys.len())
                                {
                                    let ty = Some(tys[v.len()]);
                                    let Ok(a) = s.check_expanded_pack_arg(
                                        ft, depth, parm, w, loc, &prior, ty,
                                    ) else {
                                        bad = Some(i);
                                        return;
                                    };
                                    v.push(a.for_deduction(s, ft, loc));
                                    wi += 1;
                                }
                                let l = s.ast.types.arg_list(&v);
                                d.args[i] = TemplateArg::pack(l);
                                if let Some(prov) = d.provenance.as_deref_mut() {
                                    prov.mark_pack(i);
                                }
                                continue;
                            }
                            wi += 1;
                            if is_pack(s, parm) {
                                // [temp.arg.explicit]/9: the rest form a pack,
                                // which deduction may extend.
                                let mut v = Vec::new();
                                for &w in &written[wi - 1..] {
                                    let Ok(a) =
                                        s.check_template_arg(ft, depth, parm, w, loc, &prior)
                                    else {
                                        bad = Some(i);
                                        return;
                                    };
                                    v.push(a.for_deduction(s, ft, loc));
                                }
                                let l = s.ast.types.arg_list(&v);
                                d.args[i] = TemplateArg::pack(l);
                                if let Some(prov) = d.provenance.as_deref_mut() {
                                    prov.mark_pack(i);
                                }
                                wi = written.len();
                                break;
                            }
                            let Ok(a) = s.check_template_arg(ft, depth, parm, w, loc, &prior)
                            else {
                                bad = Some(i);
                                return;
                            };
                            let a = a.for_deduction(s, ft, loc);
                            d.args[i] = match a.view() {
                                ArgView::Type(q) => TemplateArg::ty(s.written_bare(q)),
                                _ => a,
                            };
                            if let Some(prov) = d.provenance.as_deref_mut() {
                                prov.mark_explicit(i);
                            }
                        }
                        // More arguments than an expanded pack and the parameters
                        // after it take.
                        if wi < written.len() {
                            bad = Some(params.len().saturating_sub(1));
                        }
                    });
                },
            );
            if pushed_cap && let Some(cap) = self.nttp_resolve.capture.pop() {
                explicit_cap = cap;
            }
            let Some(((), failed)) = r else {
                dscope.abort();
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
            };
            if let Some(i) = bad.or_else(|| failed.is_err().then_some(written.len() - 1)) {
                let diag = failed.err().flatten();
                let prior_args = self.ast.types.arg_list(&d.args[..i.min(d.args.len())]);
                dscope.fail(
                    prior_args,
                    DeductionStep::Explicit,
                    i,
                    diag_fail_reason(diag.as_ref()),
                    None,
                );
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                d.info.param = u16::try_from(i).ok();
                return Err(DeductionFailure::new(Tdk::InvalidExplicitArguments, d));
            }
            // P with the explicit arguments substituted ([temp.deduct]/2).
            let levels = self.prior_levels(ft, depth, &d.args);
            let shown = self.ast.types.arg_list(&d.args[..written.len().min(n)]);
            let tys = ptys.clone();
            let fn_has_pack =
                tys.iter().any(|&t| crate::templ::pack::type_pattern(self, t).is_some());
            // clang substitutes the whole function type for a target type
            // and for a template-id naming one specialization without a
            // call (`ResolveSingleFunctionTemplateSpecialization` takes the
            // `ArgFunctionType`-less funcaddr deduction).
            let whole = match target {
                DeduceTarget::FuncAddr(_) | DeduceTarget::Decl(_) => true,
                DeduceTarget::None => call.is_none(),
                DeduceTarget::Conversion(_) => false,
            } && !fn_has_pack;
            dscope.regions = match target {
                _ if !whole => DeduceRegions::CALL,
                DeduceTarget::Decl(_) => DeduceRegions::WHOLE_NO_EXC,
                _ => DeduceRegions::WHOLE,
            };
            // A call substitutes the leading return type too. clang
            // substitutes a trailing one as well, after the parameter
            // types. Check the closures it numbers (§3.5, WP-1086) and
            // type-only argument expansions, whose packs may still be
            // open even when they ultimately deduce empty (§7.2).
            let ret = if whole {
                None
            } else {
                self.ast.types.proto_of(pfn.ty()).and_then(|p| {
                    let r = p.ret();
                    if p.info().trailing_return() {
                        (self.trailing_return_has_lambda(r) || self.trailing_type_pack_expansion(r))
                            .then_some((r, true))
                    } else {
                        self.is_dependent_type(r).then_some((r, false))
                    }
                })
            };
            // clang substitutes the explicit arguments as written
            // (`SubstituteExplicitTemplateArguments` is `Final`): a
            // parameter they make non-dependent keeps their sugar, so
            // `f<s::string>(1, 2)` of `f(W<T>, int)` notes
            // `'W<s::string>' (aka 'W<basic_string<char>>')`.
            let mut sugared = d.args.clone();
            for (a, &w) in sugared.iter_mut().zip(&written) {
                if let (ArgView::Type(c), ArgView::Type(wt)) = (a.view(), w.view())
                    && self.ast.types.canonical(c) == self.ast.types.canonical(wt)
                {
                    *a = TemplateArg::ty(self.ast.types.without_exc_sugar(wt));
                }
            }
            let sugared_levels = self.prior_levels(ft, depth, &sugared);
            #[cfg(feature = "op-stats")]
            let _te2 = crate::templ::deduce_stats::timer("step-explicit-subst");
            #[cfg(feature = "op-stats")]
            let stat_key = crate::templ::deduce_stats::key_of(&(
                ft,
                &sugared_levels,
                whole.then_some(pfn),
                held.len(),
            ));
            #[cfg(feature = "op-stats")]
            let stat_nodes = (self.ast.node_count(), self.ast.node_live_bytes(), held.len());
            // The memo (WP-661, `explicit_memo.rs`): a repeat of a
            // substitution that only computed types is answered in the
            // same frame. Disabled whenever substitution keys are on so a
            // `Deduction` scope always observes explicit-substitution rows
            // and runs completion links (X3) and extent accounting in full
            // (WP-5094 audit: the memo's "created no node" check proves value
            // reuse only, never account conservation, so keeping it off under
            // `subst_keys_on()` closes the gap).
            let memo_key = if self.full_deduction || self.ast.written_refs.subst_keys_on() {
                None
            } else {
                let args = sugared_levels.levels.last().map_or(ArgListId::EMPTY, |l| l.args);
                crate::templ::explicit_memo::ExplicitKey::new(
                    ft,
                    depth,
                    args,
                    whole.then_some(pfn),
                    &tys,
                )
            };
            let before = (
                self.ast.node_count(),
                self.ast.node_live_bytes(),
                self.ast.instantiation_count(),
                held.len(),
                self.diags.error_count(),
                self.diags.warning_count(),
            );
            let mut answered = false;
            // [temp.arg.explicit]/9: the explicitly given pack deduction
            // may extend (clang's partially substituted pack).
            let partial = self.explicit_pack(params, &d).map(|(i, _)| (d.depth, i));
            // A trailing return type sees an explicitly given pack that
            // deduction may extend as still open (clang keeps the
            // partially substituted pack's expansions): kiln leaves the
            // pack unsubstituted there.
            let trailing_levels = match (ret, partial) {
                (Some((_, true)), Some((_, i))) => {
                    let mut a = sugared.clone();
                    a[usize::from(i)] = TemplateArg::NULL;
                    Some(self.prior_levels(ft, depth, &a))
                }
                _ => None,
            };
            let leading_ret = ret.and_then(|(r, trailing)| (!trailing).then_some(r));
            // A call that checks the trailing return type substitutes it
            // too (WP-5001).
            if ret.is_some_and(|(_, trailing)| trailing) {
                dscope.regions = dscope.regions.with(DeduceRegion::TrailingReturn);
            }
            let mut fail_at = None;
            let ret = ret.map(|(r, trailing)| match (trailing, &trailing_levels) {
                (false, _) => ExplicitRet::Leading(r),
                (true, l) => ExplicitRet::Trailing(r, l.as_ref().unwrap_or(&sugared_levels)),
            });
            let r = self.in_deduction_sfinae_frame(
                FrameKind::ExplicitArgSubstitution,
                Some(ft),
                Some(shown),
                loc,
                &mut held,
                false,
                Some(dscope),
                |s| {
                    if let Some(hit) = memo_key.as_ref().and_then(|k| s.explicit_memo.get(k)) {
                        answered = true;
                        return Ok(hit);
                    }
                    s.subst_explicit_param_types(
                        ft,
                        &sugared_levels,
                        &tys,
                        whole.then_some(pfn),
                        ret,
                        partial,
                        (name_loc, loc),
                        &mut fail_at,
                    )
                },
            );
            if let (Some(k), false, Some((Ok((t, f, kept)), Ok(())))) = (memo_key, answered, &r)
                && before
                    == (
                        self.ast.node_count(),
                        self.ast.node_live_bytes(),
                        self.ast.instantiation_count() - 1,
                        held.len(),
                        self.diags.error_count(),
                        self.diags.warning_count(),
                    )
                && !self.decl_in_local_scope(ft)
            {
                self.explicit_memo.put(k, t, *f, *kept);
            }
            #[cfg(feature = "op-stats")]
            crate::templ::deduce_stats::explicit_answered(answered);
            #[cfg(feature = "op-stats")]
            crate::templ::deduce_stats::explicit_subst(
                stat_key,
                matches!(r, Some((Ok(_), Ok(())))) && held.len() == stat_nodes.2,
                self.ast.node_count() - stat_nodes.0
                    + u64::from(self.ast.node_live_bytes() != stat_nodes.1),
            );
            match r {
                None => {
                    dscope.abort();
                    if let Some(prov) = d.provenance.as_deref_mut() {
                        prov.incomplete = true;
                    }
                    return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                }
                Some((Ok((t, f, kept)), Ok(()))) => {
                    retained = kept;
                    if let Some(f) = self
                        .check_partial_pack_lengths(ft, &d, &levels, None, &tys, shown, loc, dscope)
                    {
                        let explicit_args = self.ast.types.arg_list(&d.args[..explicit_checked]);
                        dscope.fail(
                            explicit_args,
                            DeductionStep::Deduce,
                            0,
                            diag_fail_reason(f.diag.as_ref()),
                            None,
                        );
                        // Only the parameter types are checked again.
                        dscope.fail_region = Some(DeduceRegion::Params);
                        return Err(f);
                    }
                    // With every argument explicit, the early constraint
                    // check shares this identity: it records the pass
                    // once it holds (WP-5001).
                    if dscope.passes_on
                        && !(self.clang_compat >= 22 && explicit_checked == d.args.len())
                    {
                        let explicit_args = self.ast.types.arg_list(&d.args[..explicit_checked]);
                        dscope.pass(explicit_args, DeductionStep::Deduce, 0);
                    }
                    if t.len() == tys.len() {
                        nondep = t
                            .iter()
                            .take(64)
                            .enumerate()
                            .filter(|&(_, &x)| !self.is_dependent_type(x))
                            .fold(0, |m, (j, _)| m | 1 << j);
                    }
                    ptys = t;
                    if let Some(f) = f {
                        pfn = f;
                    }
                }
                Some((_, failed)) => {
                    // A leading return type (or a parameter) expanding the
                    // explicitly given pack with a shorter one fails as
                    // partially substituted ("at least N vs. M"), not with
                    // the pack's explicit length.
                    let failed = failed.err().flatten();
                    if failed.as_ref().is_some_and(|x| {
                        matches!(
                            x.id(),
                            Some(
                                DiagId::sema_pack_length_mismatch
                                    | DiagId::sema_pack_length_mismatch_outer
                            )
                        )
                    }) && let Some(f) = self.check_partial_pack_lengths(
                        ft,
                        &d,
                        &levels,
                        leading_ret,
                        &tys,
                        shown,
                        loc,
                        dscope,
                    ) {
                        let explicit_args = self.ast.types.arg_list(&d.args[..explicit_checked]);
                        dscope.fail(
                            explicit_args,
                            DeductionStep::Deduce,
                            0,
                            diag_fail_reason(f.diag.as_ref()),
                            None,
                        );
                        // The substitution's own failing part.
                        dscope.fail_region = fail_at;
                        return Err(f);
                    }
                    let explicit_args = self.ast.types.arg_list(&d.args[..explicit_checked]);
                    dscope.fail(
                        explicit_args,
                        DeductionStep::Deduce,
                        0,
                        diag_fail_reason(failed.as_ref()),
                        None,
                    );
                    dscope.fail_region = fail_at;
                    let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                    f.args = Some(shown);
                    f.diag = failed;
                    return Err(f);
                }
            }
        }
        let explicit_args = if dscope.scope.is_some() {
            self.ast.types.arg_list(&d.args[..explicit_checked])
        } else {
            ArgListId::EMPTY
        };
        // Arity ([temp.deduct.call]/1: a parameter without an argument
        // is not deduced from). A function parameter pack anywhere (clang
        // `isTemplateVariadic`) leaves the check to the specialization's
        // viability: a non-trailing one is a non-deduced context, deduced
        // empty, so `f(1, 2, 3)` of `f(T..., U)` is `f<int>` with "requires
        // 1 argument".
        stat_step!("arity");
        let nargs = args.len();
        let fn_pack = ptys.last().and_then(|&t| crate::templ::pack::type_pattern(self, t));
        let any_pack = ptys.iter().any(|&t| crate::templ::pack::type_pattern(self, t).is_some());
        if call.is_some() && nargs > ptys.len() + retained && !variadic && !any_pack {
            dscope.reject(explicit_args, DeductionStep::Deduce, 0);
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.incomplete = true;
            }
            return Err(DeductionFailure::new(Tdk::TooManyArguments, d));
        }
        if call.is_some() && nargs < self.fn_min_args(templated) {
            dscope.reject(explicit_args, DeductionStep::Deduce, 0);
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.incomplete = true;
            }
            return Err(DeductionFailure::new(Tdk::TooFewArguments, d));
        }
        // [temp.deduct.funcaddr]: the function type against the target.
        // clang `DeduceTemplateArguments` (C++14): a deduced return type
        // is a non-deduced context (`SubstAutoTypeDependent`); a
        // declaration's must then be the same placeholder (the caller
        // compares the types), the address of a function deduces it from
        // the specialization's definition and compares it below.
        stat_step!("target");
        let placeholder_ret = matches!(target, DeduceTarget::FuncAddr(_) | DeduceTarget::Decl(_))
            && self.ast.types.proto(pfn).is_some_and(|p| self.contains_placeholder(p.ret()));
        if let DeduceTarget::FuncAddr(a) | DeduceTarget::Decl(a) = target {
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.source = ActiveDeduceSource::Other;
                prov.incomplete = true;
            }
            let decl = matches!(target, DeduceTarget::Decl(_));
            let pfn = if placeholder_ret
                && let Some(aret) = self.ast.types.proto(a).map(kiln_ast::types::FuncProto::ret)
            {
                self.with_return_type(pfn, aret)
            } else {
                pfn
            };
            let (p0, a0, tdf) = if decl {
                let p0 = self.with_exc_spec(pfn, ExcSpec::None);
                // A declaration's type adopts the template's GNU
                // `noreturn` and calling convention (clang
                // `adjustCCAndNoReturn`; spec/types.md §5.4): the
                // specialization merges them like a redeclaration, so a
                // different written convention is `function declared 'X'
                // here was previously declared ...` (WP-808, WP-1843). The
                // other function type attributes (`no_caller_saved_registers`,
                // `regparm`, the SME ones) must match.
                let pi = self.ast.types.proto(p0).map(kiln_ast::types::FuncProto::info);
                let nr = pi.is_some_and(kiln_ast::types::FuncInfo::noreturn);
                let a0 = self.with_exc_spec(a, ExcSpec::None);
                let a0 = self.with_fn_noreturn(a0, nr, false).unwrap_or(a0);
                let adopt = move |i: kiln_ast::types::FuncInfo| match pi {
                    Some(p) => i.with_cc(p.cc()),
                    None => i,
                };
                let a0 = self.with_fn_info(a0, &adopt, false).unwrap_or(a0);
                (p0, a0, TdfFlags::TOP_LEVEL_PARAMETER_TYPE_LIST)
            } else {
                let tdf = TdfFlags::IGNORE_NONDEDUCED_NOEXCEPT
                    .union(TdfFlags::TOP_LEVEL_PARAMETER_TYPE_LIST);
                (pfn, a, tdf)
            };
            let r = self.deduce(p0, a0, tdf, &mut d);
            if r != Tdk::Success {
                // clang shows the whole types with their specifications.
                let whole_p = d.info.first.is_some_and(|f| match f.view() {
                    ArgView::Type(t) => self.ast.types.same_type(t, p0),
                    _ => false,
                });
                if decl && whole_p {
                    let dependent = matches!(
                        pexc,
                        ExcSpec::DependentNoexcept(_)
                            | ExcSpec::Deferred(_)
                            | ExcSpec::NoexceptExpr {
                                value: kiln_ast::types::NoexceptValue::Dependent(_),
                                ..
                            }
                    );
                    let shown = if dependent { pfn } else { self.with_exc_spec(pfn, pexc) };
                    d.info.first = Some(TemplateArg::ty(shown));
                    d.info.second = Some(TemplateArg::ty(a));
                }
                self.resugar_fn_mismatch(pfn, &mut d);
                dscope.reject(explicit_args, DeductionStep::Deduce, 0);
                return Err(DeductionFailure::new(r, d));
            }
        }
        if let DeduceTarget::Conversion(to) = target {
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.source = ActiveDeduceSource::Other;
                prov.incomplete = true;
            }
            let ret =
                self.ast.types.proto(pfn).map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret);
            let (p, a, tdf) = self.conversion_deduction_pair(ret, to);
            let p = self.lambda_conversion_p(ft, p, a);
            let r = self.deduce(p, a, tdf, &mut d);
            if r != Tdk::Success {
                // clang shows the written `cv T` of an underqualified
                // result; clang 19 the canonical type of a mismatch,
                // clang 22 the written one (`T *`, not
                // `type-parameter-0-0 *`).
                let mismatch = r == Tdk::NonDeducedMismatch && self.clang_compat >= 22;
                if (r == Tdk::Underqualified || mismatch)
                    && let TypeView::Function(f) =
                        self.ast.types.view(self.ast.types.desugar_top(pfn).ty())
                {
                    let written = self.non_reference(f.ret());
                    self.resugar_mismatch(written, &mut d);
                }
                dscope.reject(explicit_args, DeductionStep::Deduce, 0);
                return Err(DeductionFailure::new(r, d));
            }
        }
        // §6.1 step 2: each (P, A). The explicitly given prefix of a
        // pack is fixed before any deduction: a pack deduced from an
        // earlier parameter (`tys<Tf...>`) is not a prefix of the
        // trailing function parameter pack.
        stat_step!("deduce");
        let skip = fn_pack.and_then(|pat| self.trailing_pack_skip(pat, params, &d));
        // [temp.deduct.call]/4: the (argument index, P, adjusted A) of
        // each deduced-from argument, checked against the deduced A.
        let mut originals: Vec<(usize, QualType, QualType)> = Vec::new();
        // The parameters still to be deduced (not given explicitly): a
        // deduction from a call argument takes the argument's sugar.
        let undeduced: Vec<bool> =
            d.args.iter().map(|x| matches!(x.view(), ArgView::Null)).collect();
        // [temp.deduct.call]/5: the bases of an argument's class are
        // matched from the explicit arguments alone (`deduce_from_bases`).
        if undeduced.iter().any(|&u| !u) {
            d.call_seed = Some(d.args.as_slice().into());
        }
        // [temp.deduct.call]/10: the (argument index, P) of each P that
        // takes no part in deduction, checked before substitution.
        let mut nondeduced: Vec<(usize, QualType)> = Vec::new();
        // The packs of the trailing function parameter pack with an
        // element that nothing deduces.
        let mut incomplete: Vec<(u16, TemplateArg)> = Vec::new();
        let mut pi = 0;
        for (i, a) in args.iter().enumerate() {
            // [temp.deduct.type]/5.7: a non-trailing function parameter
            // pack is a non-deduced context and takes no argument.
            while pi + 1 < ptys.len() && crate::templ::pack::type_pattern(self, ptys[pi]).is_some()
            {
                pi += 1;
            }
            let Some(&p) = ptys.get(pi) else { break };
            pi += 1;
            if pi == ptys.len()
                && let Some(pat) = fn_pack
            {
                // [temp.deduct.call]/1: the trailing function parameter
                // pack's pattern against each remaining argument; the
                // elements given explicitly are not deduced.
                let before = &ptys[..pi - 1];
                let variadic =
                    self.ast.types.proto(pfn).is_some_and(kiln_ast::types::FuncProto::variadic);
                let mut rest = &args[i..];
                if variadic {
                    rest = &rest[..self.args_before_ellipsis(pat, before, rest.len(), &mut d)];
                }
                let r = self.deduce_trailing_pack(pat, before, skip, rest, &mut d);
                let named = match r {
                    Ok(named) => named,
                    Err(r) => {
                        self.resugar_mismatch(pat, &mut d);
                        dscope.reject(explicit_args, DeductionStep::Deduce, 0);
                        if let Some(prov) = d.provenance.as_deref_mut() {
                            prov.incomplete = true;
                        }
                        return Err(DeductionFailure::new(r, d));
                    }
                };
                // Checked like a parameter that is not a pack.
                nondeduced.extend(named.fixed.iter().map(|&(k, p)| (i + k, p)));
                incomplete = named.incomplete;
                if self.has_deducible_params(pat, &d, true) {
                    // The explicit elements of a pack the pattern alone
                    // names are not deduced, so not checked.
                    let fixed = match skip {
                        Some((ep, m)) if self.pattern_packs(pat, &d).iter().all(|&x| x == ep) => m,
                        _ => 0,
                    };
                    for (k, a) in rest.iter().enumerate().skip(named.first + fixed) {
                        if self.is_original_arg(a) {
                            originals.push((i + k, pat, self.adjusted_call_arg(pat, a, d.depth)));
                        }
                    }
                }
                break;
            }
            if !self.is_dependent_type(p) {
                nondeduced.push((i, p));
                continue;
            }
            let r = self.deduce_call_arg(p, a, &mut d);
            // [temp.deduct.call]/1 (CWG1391): a P with no template
            // parameter in a deduced context takes no part in deduction
            // (`basic_format_string<char, type_identity_t<Args>...>`
            // against `const char*`); the argument is checked by the
            // conversion to the substituted P. Asked only on failure:
            // otherwise skipping and deducing agree.
            if r != Tdk::Success
                && (self.has_deducible_params(p, &d, false)
                    || self.has_deducible_pack_expansion(p, &d))
            {
                self.resugar_mismatch(p, &mut d);
                self.resugar_arg_mismatch(a.ty, &mut d);
                dscope.reject(explicit_args, DeductionStep::Deduce, 0);
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                return Err(DeductionFailure::new(r, d));
            }
            if r == Tdk::Success {
                self.resugar_call_deduction(p, a, &undeduced, &mut d);
            }
            // A parameter deducing only through a template argument pack
            // expansion (`Z<TTs<Us>...>`) is an original call argument
            // too (clang `hasDeducibleTemplateParameters`).
            if r == Tdk::Success
                && (self.has_deducible_params(p, &d, false)
                    || self.has_deducible_pack_expansion(p, &d))
                && self.is_original_arg(a)
            {
                originals.push((i, p, self.adjusted_call_arg(p, a, d.depth)));
            }
        }
        // No argument is left for the trailing pack and the packs before
        // it: a pack they name that an earlier parameter deduced must be
        // empty too.
        if call.is_some()
            && pi < ptys.len()
            && ptys[pi..].iter().all(|&t| crate::templ::pack::type_pattern(self, t).is_some())
            && let Some((&last, before)) = ptys.split_last()
            && let Some(pat) = crate::templ::pack::type_pattern(self, last)
            && let Err(r) = self.deduce_trailing_pack(pat, before, skip, &[], &mut d)
        {
            dscope.reject(explicit_args, DeductionStep::Deduce, 0);
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.incomplete = true;
            }
            return Err(DeductionFailure::new(r, d));
        }
        // [temp.deduct.type]/20: a fixed-type non-type parameter deduced
        // from a template-id's argument of another type (clang
        // `ConvertDeducedTemplateArgument`).
        if let Some((at, pt)) = d.nttp_mismatch {
            let (x, y) = self.ty_diff(at, pt);
            let diag = self.diag(DiagId::sema_deduced_nttp_type_mismatch, loc).arg(x).arg(y);
            dscope.reject(explicit_args, DeductionStep::Deduce, 0);
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.incomplete = true;
            }
            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
            f.diag = Some(diag);
            return Err(f);
        }
        if let Some((n, ty)) = d.nttp_narrowed {
            let diag = self.deduced_bound_narrowing_diag(n, ty, loc);
            dscope.reject(explicit_args, DeductionStep::Deduce, 0);
            if let Some(prov) = d.provenance.as_deref_mut() {
                prov.incomplete = true;
            }
            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
            f.diag = Some(diag);
            return Err(f);
        }
        stat_step!("defaults");
        // §6.1 step 3: defaults, then completeness.
        // Clang's `FinishTemplateArgumentDeduction` opens one
        // `DeducedTemplateArgumentSubstitution` frame before filling defaults,
        // carrying the pre-default `Deduced` list (with `Null` printed as
        // `(no value)`), and locates default template argument instantiation at
        // the function template declaration (`FunctionTemplate->getLocation()`).
        let deduced_frame_args = self.ast.types.arg_list(&d.args);
        let ft_loc = self.decl_loc(self.ast.latest(ft));
        let mut defaulted = false;
        for (j, &p) in params.iter().enumerate() {
            // An expanded parameter pack needs one argument per element
            // type ([temp.variadic]/5; clang's `TDK_IncompletePack`).
            if let Some(tys) = self.expanded_pack_types(p) {
                let have = match d.args[j].view() {
                    ArgView::Pack(l) => self.ast.types.args(l).len(),
                    _ => 0,
                };
                if have < tys.len() {
                    if dscope.scope.is_some() {
                        let prior_args = self.ast.types.arg_list(&d.args[..j]);
                        dscope.reject(prior_args, DeductionStep::Default, j);
                    }
                    if matches!(d.args[j].view(), ArgView::Null) {
                        d.args[j] = TemplateArg::pack(self.ast.types.arg_list(&[]));
                    }
                    if let Some(prov) = d.provenance.as_deref_mut() {
                        prov.mark_pack(j);
                    }
                    d.info.param = u16::try_from(j).ok();
                    d.info.first = Some(d.args[j]);
                    return Err(DeductionFailure::new(Tdk::IncompletePack, d));
                }
            }
            // An element of the pack occurs in non-deduced contexts only
            // ([temp.deduct.type]/4; clang `ConvertDeducedTemplateArgument`,
            // `err_template_arg_deduced_incomplete_pack`).
            if let Some(&(_, pack)) = incomplete.iter().find(|x| usize::from(x.0) == j) {
                let diag = self
                    .diag(DiagId::sema_deduced_incomplete_pack, loc)
                    .arg(self.deduced_arg_str(pack))
                    .arg(self.decl_name(p));
                if dscope.scope.is_some() {
                    let prior_args = self.ast.types.arg_list(&d.args[..j]);
                    dscope.reject(prior_args, DeductionStep::Default, j);
                }
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                f.diag = Some(diag);
                return Err(f);
            }
            if !matches!(d.args[j].view(), ArgView::Null) {
                // [temp.arg.template]/3: a deduced template template
                // argument must match its parameter (clang
                // `ConvertDeducedTemplateArgument`).
                if self.kind_of(p) == DeclKind::TemplateTemplateParm {
                    let prior: Vec<TemplateArg> = d.args[..=j].to_vec();
                    let shown = self.ast.types.arg_list(&prior);
                    let r = self.in_deduction_sfinae_frame(
                        FrameKind::DeducedArgSubstitution,
                        Some(ft),
                        Some(deduced_frame_args),
                        loc,
                        &mut held,
                        true,
                        Some(dscope),
                        |s| s.check_deduced_template_template_arg(ft, depth, p, j, &prior, loc),
                    );
                    match r {
                        None => {
                            dscope.abort();
                            return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                        }
                        Some((true, Ok(()))) => dscope.pass(shown, DeductionStep::Default, j),
                        Some((_, failed)) => {
                            // Shown without the deduced arguments, as
                            // clang does.
                            let diag = failed.err().flatten();
                            dscope.fail(
                                shown,
                                DeductionStep::Default,
                                j,
                                FailReason::MISMATCH,
                                None,
                            );
                            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                            f.diag = diag;
                            return Err(f);
                        }
                    }
                }
                // [temp.deduct.general]/5: a deduced non-type argument
                // whose parameter's type is dependent or instantiation-
                // dependent (`template<class T = void, typename T::type M>`,
                // `template<class T, void_t<typename T::Nope> *P>`; CWG
                // 1558, WP-1471, WP-4191) has its parameter type
                // substituted once prior arguments are known (clang
                // `ConvertDeducedTemplateArgument`). A template-id argument
                // must then have the substituted type ([temp.deduct.type]/20),
                // and a bound must fit it.
                let deferred = d.deferred_nttp_types.as_deref().unwrap_or_default();
                let bounds = d.deferred_nttp_bounds.as_deref().unwrap_or_default();
                if (defaulted || j >= explicit_checked)
                    && self.kind_of(p) == DeclKind::NonTypeTemplateParm
                    && let Some(t) = self.ast.decls.get(p).ty()
                    && self.is_instantiation_dependent_type(t)
                    && !matches!(
                        self.ast.types.view(self.ast.types.desugar_top(t).ty()),
                        TypeView::Auto { .. }
                    )
                    && (!self.ast.types.qflags(t).contains(TypeFlags::UNEXPANDED_PACK)
                        || deferred.iter().any(|x| usize::from(x.param) == j)
                        || bounds.iter().any(|x| usize::from(x.param) == j))
                {
                    let prior: Vec<TemplateArg> = d.args[..j].to_vec();
                    let shown = self.ast.types.arg_list(&prior);
                    let r = self.in_deduction_sfinae_frame(
                        FrameKind::DeducedArgSubstitution,
                        Some(ft),
                        Some(deduced_frame_args),
                        loc,
                        &mut held,
                        true,
                        Some(dscope),
                        |s| s.check_dependent_nttp_deduction(ft, depth, p, &prior, &d, loc),
                    );
                    match r {
                        None => {
                            dscope.abort();
                            return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                        }
                        Some((Ok(()), Ok(()))) => {
                            if dscope.passes_on {
                                let with_j = self.ast.types.arg_list(&d.args[..=j]);
                                dscope.pass(with_j, DeductionStep::Default, j);
                            }
                        }
                        Some((_, failed)) => {
                            let diag = failed.err().flatten();
                            let with_j = self.ast.types.arg_list(&d.args[..=j]);
                            dscope.fail(
                                with_j,
                                DeductionStep::Default,
                                j,
                                diag_fail_reason(diag.as_ref()),
                                None,
                            );
                            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                            f.args = Some(shown);
                            f.diag = diag;
                            return Err(f);
                        }
                    }
                }
                continue;
            }
            if let Some(t) = self.bound_value_type(params, j, depth, &d) {
                d.args[j] = TemplateArg::ty(t);
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.mark_other(j);
                }
                continue;
            }
            if is_pack(self, p) {
                // [temp.arg.explicit]/4: a trailing pack not otherwise
                // deduced is deduced as empty.
                let l = self.ast.types.arg_list(&[]);
                d.args[j] = TemplateArg::pack(l);
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.mark_pack(j);
                }
                // [temp.deduct.general]/5, CWG 1558 (WP-4191): an empty
                // non-type parameter pack whose declared type is dependent
                // or instantiation-dependent (`template<class T,
                // void_t<typename T::Nope> *...Ps> int f(T)`) still has
                // its type substituted during deduction (clang
                // `SubstTemplateParameterList`).
                if self.kind_of(p) == DeclKind::NonTypeTemplateParm
                    && self.ast.decls.get(p).ty().is_some_and(|t| {
                        self.is_instantiation_dependent_type(t)
                            && !self.ast.types.qflags(t).contains(TypeFlags::UNEXPANDED_PACK)
                    })
                {
                    let prior: Vec<TemplateArg> = d.args[..j].to_vec();
                    let shown = self.ast.types.arg_list(&prior);
                    let r = self.in_deduction_sfinae_frame(
                        FrameKind::DeducedArgSubstitution,
                        Some(ft),
                        Some(deduced_frame_args),
                        loc,
                        &mut held,
                        true,
                        Some(dscope),
                        |s| s.nttp_type(ft, depth, p, &prior, loc),
                    );
                    match r {
                        None => {
                            dscope.abort();
                            return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                        }
                        Some((Ok(_), Ok(()))) => dscope.pass(shown, DeductionStep::Default, j),
                        Some((_, failed)) => {
                            let diag = failed.err().flatten();
                            dscope.fail(
                                shown,
                                DeductionStep::Default,
                                j,
                                diag_fail_reason(diag.as_ref()),
                                None,
                            );
                            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                            f.args = Some(shown);
                            f.diag = diag;
                            return Err(f);
                        }
                    }
                }
                continue;
            }
            let Some(def) = self.template_default(p) else {
                if dscope.scope.is_some() {
                    let prior_args = self.ast.types.arg_list(&d.args[..j]);
                    dscope.reject(prior_args, DeductionStep::Default, j);
                }
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                d.info.param = u16::try_from(j).ok();
                return Err(DeductionFailure::new(Tdk::Incomplete, d));
            };
            #[cfg(feature = "op-stats")]
            let _td = crate::templ::deduce_stats::timer("step-defaults");
            let prior: Vec<TemplateArg> = d.args[..j].to_vec();
            let shown = self.ast.types.arg_list(&prior);
            // Its written-reference rows are the specialization's once
            // the deduction forms it (`deduce_spec`; spec/ast.md §18.9.3).
            let r = self.in_deduction_sfinae_frame(
                FrameKind::DeducedArgSubstitution,
                Some(ft),
                Some(deduced_frame_args),
                loc,
                &mut held,
                true,
                Some(dscope),
                |s| s.default_template_arg(ft, depth, p, def, ft_loc, &prior),
            );
            match r {
                None => {
                    dscope.abort();
                    if let Some(prov) = d.provenance.as_deref_mut() {
                        prov.mark_default(j);
                    }
                    return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                }
                Some((Ok(a), Ok(()))) => {
                    dscope.pass(shown, DeductionStep::Default, j);
                    d.args[j] = a;
                    if let Some(prov) = d.provenance.as_deref_mut() {
                        prov.mark_default(j);
                    }
                    defaulted = true;
                }
                Some((formed, failed)) => {
                    let diag = failed.err().flatten();
                    dscope.fail(
                        shown,
                        DeductionStep::Default,
                        j,
                        diag_fail_reason(diag.as_ref()),
                        None,
                    );
                    if let Some(prov) = d.provenance.as_deref_mut() {
                        prov.mark_default(j);
                    }
                    // A default that was formed but diagnosed (an
                    // inaccessible `typename T::P`) is shown with the
                    // failure, as clang keeps it in the deduced list.
                    let shown = match formed {
                        Ok(a) => {
                            let mut with = prior.clone();
                            with.push(a);
                            self.ast.types.arg_list(&with)
                        }
                        Err(()) => shown,
                    };
                    let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                    f.args = Some(shown);
                    f.diag = diag;
                    return Err(f);
                }
            }
        }
        let sugared = self.ast.types.arg_list(&d.args);
        // [temp.deduct.call]/10 (CWG1391): an argument that does not
        // convert to its non-dependent P fails deduction before the
        // function type is substituted, so a later parameter's
        // substitution (libc++ `shared_ptr(nullptr_t, D, enable_if_t<
        // __well_formed_deleter<D, nullptr_t>>)` for an `int*`
        // argument) is not instantiated (clang `CheckNonDependent`).
        // [temp.deduct.general]/5 (CWG2369): the associated constraints
        // are checked once the deduced and explicit arguments are known,
        // before the function type is substituted. clang 22 checks them
        // between two passes over the non-dependent parameters: first
        // the conversions that cannot use a user-defined conversion,
        // then the constraints, then the rest, so an unsatisfied
        // constraint stops a conversion through a converting
        // constructor or a conversion function template that would be
        // a hard error (spec/sema-templates.md §6.1). clang 19 checks
        // all conversions, then substitutes, then checks the
        // constraints (below).
        stat_step!("nondep");
        let early = self.clang_compat >= 22;
        let mut deferred = false;
        for &(i, p) in &nondeduced {
            if early && self.nondep_may_use_udc(&args[i], p) {
                deferred = true;
                continue;
            }
            let x = self.nondep_conversion(&args[i], p, arg_opts.get(i).copied());
            if x.is_bad() {
                // clang then reports the first bad conversion of all.
                let mut bad = (i, x);
                for &(k, q) in nondeduced.iter().take_while(|&&(k, _)| k < i) {
                    if deferred && self.nondep_may_use_udc(&args[k], q) {
                        let y = self.nondep_conversion(&args[k], q, arg_opts.get(k).copied());
                        if y.is_bad() {
                            bad = (k, y);
                            break;
                        }
                    }
                }
                dscope.reject(sugared, DeductionStep::Deduce, 0);
                let mut f = DeductionFailure::new(Tdk::NonDependentConversionFailure, d);
                f.args = Some(sugared);
                f.bad = Some(bad);
                return Err(f);
            }
        }
        stat_step!("constraints");
        if early && let Err(f) = self.deduced_constraints(ft, depth, &d, sugared, loc) {
            if let Some(id) = dscope.scope
                && self.key_scope_has_evidence(id)
            {
                let canonical = self.ast.types.canonical_args(sugared);
                self.key_scope_delegate_to(id, SubstKind::Satisfaction, ft, canonical, 0);
                dscope.fail(sugared, DeductionStep::Deduce, 0, FailReason::CONSTRAINT, None);
                dscope.fail_region = Some(DeduceRegion::Neutral);
            } else {
                dscope.end_unrecorded();
            }
            // Under clang 22, constraints fail before signature substitution
            // reaches `link_template_extent(ft)` (WP-5095): still charge the
            // caller when `ft`'s own declaration extent missed.
            self.link_template_extent(ft);
            return Err(f);
        }
        if early {
            dscope.pass(sugared, DeductionStep::Deduce, 0);
        }
        if deferred {
            for &(i, p) in &nondeduced {
                if !self.nondep_may_use_udc(&args[i], p) {
                    continue;
                }
                let x = self.nondep_conversion(&args[i], p, arg_opts.get(i).copied());
                if x.is_bad() {
                    dscope.reject(sugared, DeductionStep::Deduce, 0);
                    let mut f = DeductionFailure::new(Tdk::NonDependentConversionFailure, d);
                    f.args = Some(sugared);
                    f.bad = Some((i, x));
                    return Err(f);
                }
            }
        }
        stat_step!("signature");
        // §6.1 step 4: the specialization, its signature substituted.
        let canonical = self.ast.types.canonical_args(sugared);
        let conv = ConvertedArgs { sugared, canonical, by_address: false };
        // Whether this deduction forms the specialization (its own
        // held-back warnings then stored with it, `get_function_spec_signature`).
        let spec_cached = self.has_live_function_spec(ft, canonical);
        let fresh = held.is_empty() || !spec_cached;
        let r = self.in_deduction_sfinae_frame(
            FrameKind::DeducedArgSubstitution,
            Some(ft),
            Some(sugared),
            loc,
            &mut Vec::new(),
            false,
            Some(dscope),
            |s| s.get_function_spec_signature(ft, conv, loc),
        );
        match r {
            None => {
                dscope.abort();
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                Err(DeductionFailure::new(Tdk::InstantiationDepth, d))
            }
            Some((Ok(_), Ok(()))) if self.templ.body_invalid.contains(&templated) => {
                // The specialization of a function whose body broke a
                // rule is invalid: a substitution failure without a
                // reason (clang `FinishTemplateArgumentDeduction`).
                dscope.abort();
                if let Some(prov) = d.provenance.as_deref_mut() {
                    prov.incomplete = true;
                }
                let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                f.args = Some(sugared);
                Err(f)
            }
            Some((Ok(spec), Ok(()))) => {
                dscope.pass(sugared, DeductionStep::Signature, 0);
                // [temp.deduct.general]/5: the associated constraints
                // ([temp.constr.decl]/3) are checked once the function
                // type has been substituted without failure, so a
                // candidate failing both reports the substitution failure
                // (clang 19 `FinishTemplateArgumentDeduction`; §6.1, §8.3).
                stat_step!("constraints");
                if !early && let Err(f) = self.deduced_constraints(ft, depth, &d, sugared, loc) {
                    if let Some(id) = dscope.scope
                        && self.key_scope_has_evidence(id)
                    {
                        self.key_scope_delegate_to(id, SubstKind::Satisfaction, ft, canonical, 0);
                        dscope.fail(
                            sugared,
                            DeductionStep::Post,
                            0,
                            FailReason::CONSTRAINT,
                            spec_cached.then_some(spec),
                        );
                    } else if spec_cached && dscope.scope.is_some() {
                        dscope.fail(
                            sugared,
                            DeductionStep::Post,
                            0,
                            FailReason::CONSTRAINT,
                            Some(spec),
                        );
                    } else {
                        dscope.end_unrecorded();
                    }
                    return Err(f);
                }
                stat_step!("post");
                // The explicit-specifier, once the constraints are
                // satisfied (clang `instantiateExplicitSpecifierDeferred`).
                let explicit_ran = self.templ.explicit_pending.contains(&spec);
                let cached_post = (spec_cached && !explicit_ran).then_some(spec);
                if explicit_ran {
                    let r = self.in_deduction_sfinae_frame(
                        FrameKind::DeducedArgSubstitution,
                        Some(ft),
                        Some(sugared),
                        loc,
                        &mut Vec::new(),
                        false,
                        Some(dscope),
                        |s| s.finish_function_spec_explicit(spec),
                    );
                    match r {
                        None => {
                            dscope.abort();
                            if let Some(prov) = d.provenance.as_deref_mut() {
                                prov.incomplete = true;
                            }
                            return Err(DeductionFailure::new(Tdk::InstantiationDepth, d));
                        }
                        Some((Ok(()), Ok(()))) => {}
                        Some((_, failed)) => {
                            let diag = failed.err().flatten();
                            if let Some(x) = &diag {
                                self.templ
                                    .fn_spec_failures
                                    .entry(spec)
                                    .or_insert_with(|| x.clone());
                            }
                            dscope.fail(
                                sugared,
                                DeductionStep::Post,
                                0,
                                diag_fail_reason(diag.as_ref()),
                                None,
                            );
                            let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                            f.args = Some(sugared);
                            f.diag = diag;
                            return Err(f);
                        }
                    }
                }
                if let Some((i, deduced_a, a)) = self.original_arg_mismatch(spec, &originals) {
                    dscope.reject_cached(sugared, DeductionStep::Post, 0, cached_post);
                    d.info.param = u16::try_from(i).ok();
                    d.info.first = Some(TemplateArg::ty(deduced_a));
                    d.info.second = Some(TemplateArg::ty(a));
                    let mut f = DeductionFailure::new(Tdk::DeducedMismatch, d);
                    f.args = Some(sugared);
                    return Err(f);
                }
                // [over.match.class.deduct]/3: check the inherited and
                // current alias deducibility constraints in that order.
                if self.templ.ctad_alias.contains_key(&ft) {
                    let ty = self.ast.decls.get(spec).ty().unwrap_or(QualType::ERROR);
                    let ret = self
                        .ast
                        .types
                        .proto(ty)
                        .map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret);
                    for (alias, rhs) in self.alias_guide_constraints(ft) {
                        let Err(failure) =
                            self.check_alias_guide_deducibility(alias, rhs, ret, Some(spec), loc)
                        else {
                            continue;
                        };
                        let at = self.alias_guide_loc(alias);
                        let (tdk, diag) = if let Some(error) = failure {
                            if self.clang_compat < 22 {
                                (Tdk::SubstitutionFailure, *error)
                            } else {
                                let message = format!(": {}", error.message_at(self.clang_compat));
                                let why = self
                                    .diag(DiagId::note_substituted_constraint_ill_formed, at)
                                    .arg(message);
                                (Tdk::ConstraintsNotSatisfied, why)
                            }
                        } else {
                            let n = self.decl_name_str(self.ast.decls.get(alias).name());
                            let why = self
                                .diag(DiagId::note_alias_not_deducible, at)
                                .arg(n)
                                .arg(self.alias_guide_failed_type(alias, ret));
                            (Tdk::ConstraintsNotSatisfied, why)
                        };
                        if tdk == Tdk::SubstitutionFailure {
                            dscope.fail(
                                sugared,
                                DeductionStep::Post,
                                0,
                                diag_fail_reason(Some(&diag)),
                                None,
                            );
                        } else {
                            dscope.reject_cached(sugared, DeductionStep::Post, 0, cached_post);
                        }
                        let mut f = DeductionFailure::new(tdk, d);
                        f.args = (!self.ast.types.args(sugared).is_empty()).then_some(sugared);
                        f.diag = Some(diag);
                        return Err(f);
                    }
                }
                if placeholder_ret
                    && let DeduceTarget::FuncAddr(a) = target
                    && let Some(m) = self.deduced_return_mismatch(spec, a, loc)
                {
                    dscope.reject_cached(sugared, DeductionStep::Post, 0, cached_post);
                    d.info.first = Some(TemplateArg::ty(m));
                    d.info.second = Some(TemplateArg::ty(a));
                    let mut f = DeductionFailure::new(Tdk::NonDeducedMismatch, d);
                    f.args = Some(sugared);
                    return Err(f);
                }
                dscope.pass(sugared, DeductionStep::Post, 0);
                self.keep_deduction_warnings(spec, fresh, held);
                self.templ.explicit_nondep = nondep;
                if let Some(el) = explicit
                    && !explicit_cap.is_empty()
                {
                    self.nttp_resolve.deduced_explicit.insert((el, spec), explicit_cap);
                }
                dscope.provenance = d.provenance.take();
                Ok(spec)
            }
            Some((_, failed)) => {
                self.record_unchecked_guide(ft, canonical);
                let mut diag = failed.err().flatten();
                let spec = self.ast.templates.find_spec(ft, canonical);
                let mut memo = false;
                if let Some(spec) = spec {
                    if let Some(x) = &diag {
                        self.templ.fn_spec_failures.entry(spec).or_insert_with(|| x.clone());
                    } else {
                        diag = self.templ.fn_spec_failures.get(&spec).cloned();
                        memo = true;
                    }
                }
                let abi = diag.as_ref().is_some_and(|x| x.id().is_some_and(is_param_abi_failure));
                let unformed = spec.is_some_and(|s| self.templ.fn_spec_unformed.contains(&s));
                if abi && memo && !unformed {
                    // clang instantiates the declaration, then fails on
                    // its parameters' ABIs: a later deduction finds it
                    // invalid, a substitution failure without a reason.
                    let reason = diag
                        .as_ref()
                        .and_then(Diag::id)
                        .map_or(FailReason::MEMO, FailReason::diagnostic);
                    dscope.fail(sugared, DeductionStep::Signature, 0, reason, spec);
                    let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                    f.args = Some(sugared);
                    return Err(f);
                }
                if abi && let Some((p, a)) = self.abi_mismatch_first(ft, pfn, &d, sugared, target) {
                    if let Some(s) = spec {
                        self.templ.fn_spec_unformed.insert(s);
                    }
                    dscope.reject(sugared, DeductionStep::Signature, 0);
                    d.info.first = Some(TemplateArg::ty(p));
                    d.info.second = Some(TemplateArg::ty(a));
                    return Err(DeductionFailure::new(Tdk::NonDeducedMismatch, d));
                }
                // A call, or a match the type comparison passes, forms it
                // (not kiln's own resolution of an explicit
                // specialization, `DeduceTarget::None` without a call).
                if let Some(s) = spec {
                    if call.is_some()
                        || matches!(target, DeduceTarget::FuncAddr(_) | DeduceTarget::Decl(_))
                    {
                        self.templ.fn_spec_unformed.remove(&s);
                        // A Swift parameter-ABI failure after formation keeps
                        // the formed declaration permanently invalid as in clang.
                        if abi {
                            self.templ.fn_spec_failed_gen.remove(&s);
                        }
                    } else if abi {
                        self.templ.fn_spec_unformed.insert(s);
                    }
                }
                let reason = if memo {
                    diag.as_ref()
                        .and_then(Diag::id)
                        .map_or(FailReason::MEMO, FailReason::diagnostic)
                } else {
                    diag_fail_reason(diag.as_ref())
                };
                dscope.fail(
                    sugared,
                    DeductionStep::Signature,
                    0,
                    reason,
                    memo.then_some(spec).flatten(),
                );
                let mut f = DeductionFailure::new(Tdk::SubstitutionFailure, d);
                f.args = Some(sugared);
                f.diag = diag;
                Err(f)
            }
        }
    }

    /// Check the arguments against a deduced parameter's substituted type.
    /// Template-id arguments must have that type, and bounds must fit it.
    fn check_dependent_nttp_deduction(
        &mut self,
        ft: DeclId,
        depth: u16,
        p: DeclId,
        prior: &[TemplateArg],
        d: &DeducedArgs,
        loc: Loc,
    ) -> Result<(), ()> {
        let declared = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        let checks = d
            .deferred_nttp_types
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|x| usize::from(x.param) == prior.len());
        let bounds = d
            .deferred_nttp_bounds
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|x| usize::from(x.param) == prior.len());
        let expands = (self.ast.types.qflags(declared).contains(TypeFlags::UNEXPANDED_PACK)
            || matches!(self.ast.types.canonical_view(declared), TypeView::PackExpansion { .. }))
            && (checks.clone().any(|x| x.element.is_some())
                || bounds.clone().any(|x| x.element.is_some()));
        let common = if expands { None } else { Some(self.nttp_type(ft, depth, p, prior, loc)?) };
        for check in checks {
            let aty = check.ty;
            if self.is_dependent_type(aty) {
                continue;
            }
            let pty = if let Some(t) = common {
                t
            } else if check.element.is_some() {
                self.nttp_type_at_element(ft, depth, p, prior, loc, check.element)?
            } else {
                continue;
            };
            if !self.substituted_nttp_type_matches(pty, aty) {
                let (x, y) = self.ty_diff(aty, pty);
                let diag = self.diag(DiagId::sema_deduced_nttp_type_mismatch, loc).arg(x).arg(y);
                self.emit(diag);
                return Err(());
            }
        }
        for bound in bounds {
            let pty = if let Some(t) = common {
                t
            } else if bound.element.is_some() {
                self.nttp_type_at_element(ft, depth, p, prior, loc, bound.element)?
            } else {
                continue;
            };
            if self.is_dependent_type(pty) || self.is_error_type(pty) {
                continue;
            }
            if !self.ast.types.is_integral(pty) {
                let id = if self.ast.types.is_floating(pty) {
                    DiagId::sema_cce_conversion_not_allowed
                } else {
                    DiagId::sema_cce_not_implicitly_convertible
                };
                let diag = self.diag(id, loc).arg(self.ty_arg(bound.ty)).arg(self.ty_arg(pty));
                self.emit(diag);
                return Err(());
            }
            if !self.int_fits(pty, i128::from(bound.value)) {
                let diag = self.deduced_bound_narrowing_diag(bound.value, pty, loc);
                self.emit(diag);
                return Err(());
            }
        }
        Ok(())
    }

    fn deduced_bound_narrowing_diag(&self, bound: u64, ty: QualType, loc: Loc) -> Diag {
        self.diag(DiagId::sema_cce_narrowing_value, loc)
            .arg("non-type template argument")
            .arg(bound.to_string())
            .arg(self.ty_arg(ty))
    }

    /// clang 22 compares the deduced function type of a declaration's or
    /// an address's match with the target type ([temp.deduct.decl],
    /// [temp.deduct.funcaddr]) before the specialization's parameters are
    /// checked: a specialization failing only on its Swift parameter ABIs
    /// (`'swift_error_result' parameter must follow 'swift_context'
    /// parameter`, a `swift_context` of non-pointer type) against a valid
    /// target, whose ABIs then differ, is "could not match" the
    /// substituted type (unchecked) against the target, not a
    /// substitution failure as in clang 19 (WP-1857). `pfn`: the
    /// template's function type (its explicit arguments substituted).
    /// The pair to note, or None.
    fn abi_mismatch_first(
        &mut self,
        ft: DeclId,
        pfn: QualType,
        d: &DeducedArgs,
        sugared: ArgListId,
        target: DeduceTarget,
    ) -> Option<(QualType, QualType)> {
        let (DeduceTarget::FuncAddr(a) | DeduceTarget::Decl(a)) = target else { return None };
        if self.clang_compat < 22 {
            return None;
        }
        // A declaration's type adopts the template's convention and GNU
        // `noreturn` (as matched above).
        let a = if matches!(target, DeduceTarget::Decl(_)) {
            let pi = self.ast.types.proto(pfn).map(kiln_ast::types::FuncProto::info)?;
            let a0 = self.with_exc_spec(a, ExcSpec::None);
            let a0 = self.with_fn_noreturn(a0, pi.noreturn(), false).unwrap_or(a0);
            let adopt = move |i: kiln_ast::types::FuncInfo| i.with_cc(pi.cc());
            self.with_fn_info(a0, &adopt, false).unwrap_or(a0)
        } else {
            a
        };
        let depth = self.template_param_depth(ft);
        let levels = self.prior_levels(ft, depth, &d.args);
        let loc = d.loc;
        let r = self.in_sfinae(FrameKind::DeducedArgSubstitution, ft, Some(sugared), loc, |s| {
            s.in_template_context(ft, |s| {
                let mut sub = Substituter::new(s, &levels);
                sub.final_subst = true;
                sub.own_fn_type = true;
                sub.skip_param_abis = true;
                sub.ty(pfn, loc)
            })
        });
        let Some((Ok(p), Ok(()))) = r else { return None };
        let (pn, an) = (self.with_exc_spec(p, ExcSpec::None), self.with_exc_spec(a, ExcSpec::None));
        let t = &self.ast.types;
        (t.canonical(pn) != t.canonical(an)).then_some((p, a))
    }

    /// Whether `p` names a template parameter of `d.depth` in a deduced
    /// context (clang's `hasDeducibleTemplateParameters`): only such a
    /// parameter's argument is an original call argument checked by
    /// [temp.deduct.call]/4. Probed by deducing `p` from itself.
    /// The implicit conversion of a call argument to its non-dependent
    /// parameter type `p` (CWG1391). A function template-id argument of
    /// a candidate is resolved here once and the candidate reuses the
    /// sequence (spec/sema-lambda.md §3.5); one still an overload set is
    /// resolved by the conversion.
    fn nondep_conversion(
        &mut self,
        a: &ArgInfo,
        p: QualType,
        o: Option<IcsOptions>,
    ) -> crate::overload::Ics {
        let o = o.unwrap_or(IcsOptions::NONE);
        let tid = a
            .expr
            .filter(|_| o.contains(IcsOptions::CANDIDATE_ARG))
            .and_then(|e| self.template_id_arg(e).map(|set| (e, set)));
        if let Some((e, false)) = tid
            && self.mismatched_template_id(e, p).is_none()
        {
            self.rerun_template_id_resolution(e, p);
        }
        let x = self.try_implicit_conversion(a, p, o);
        if let Some((e, _)) = tid {
            self.ovl.nondep_ics.push((e, x));
        }
        x
    }

    /// Whether converting `a` to the non-dependent parameter type `p`
    /// may use a user-defined conversion, which clang 22 checks after
    /// the associated constraints (CWG2369, `CheckNonDependentConversions`'
    /// second pass). As GCC's `conversion_may_instantiate_p` (the PR99599
    /// heuristic), through references and then through one level of
    /// pointers on both sides: the target is a defined class with a
    /// constructor other than a copy or move constructor that can take
    /// one argument (explicit and template ones count), or the source is
    /// a class with a visible conversion function. A class without
    /// converting constructors (`struct bar_tag {}`, one whose only
    /// user-declared constructor is the default one) is checked first.
    fn nondep_may_use_udc(&self, a: &ArgInfo, p: QualType) -> bool {
        let t = &self.ast.types;
        let (mut to, mut from) = (self.non_reference(p), self.non_reference(a.ty));
        if t.is_pointer(to) && t.is_pointer(from) {
            to = t.pointee(to).unwrap_or(to);
            from = t.pointee(from).unwrap_or(from);
        }
        t.as_record(to).is_some_and(|r| self.has_converting_ctor(r))
            || (t.as_record(from).is_some() && crate::conv::has_conversion_functions(self, from))
    }

    /// Whether the definition of class `r` has a constructor, own or
    /// inherited, that is not a copy or move constructor and is callable
    /// with one argument ([class.conv.ctor]; explicit ones included).
    fn has_converting_ctor(&self, r: DeclId) -> bool {
        // Which pass checks the conversion reads the class (trait read
        // sets, spec/ast.md §18.14.11).
        self.note_class_read(r);
        let Some(def) = self.ast.definition(r) else { return false };
        let one_arg = |fd: DeclId| {
            let mut f = fd;
            if self.kind_of(f) == DeclKind::ConstructorUsingShadow {
                let Some(x) = self.ast.using_target(f) else { return false };
                f = x;
            }
            if self.kind_of(f) == DeclKind::FunctionTemplate {
                let Some(x) = self.pattern_of(f) else { return false };
                f = x;
            }
            let Some(fun) = self.ast.decls.function(f) else { return false };
            let first = self.ast.lists.iter::<DeclId>(fun.params).next();
            let variadic = self
                .ast
                .decls
                .get(f)
                .ty()
                .and_then(|q| self.ast.types.proto(q))
                .is_some_and(kiln_ast::types::FuncProto::variadic);
            let Some(first) = first else { return variadic };
            if self.fn_min_args(f) > 1 {
                return false;
            }
            // [class.copy.ctor]/1-3: the first parameter is (a reference
            // to) cv `def`.
            let first = self.ast.decls.get(first).ty().map(|q| self.non_reference(q));
            !first.is_some_and(|q| {
                self.ast
                    .types
                    .as_record(self.ast.types.canonical(q))
                    .is_some_and(|c| self.ast.first(c) == self.ast.first(def))
            })
        };
        self.ast.constructors(def).iter().any(one_arg)
            || self.ctor_shadows(def).into_iter().any(one_arg)
    }

    /// [temp.deduct.general]/5: the associated constraints of `ft`
    /// ([temp.constr.decl]/3) with the deduced arguments `sugared`.
    fn deduced_constraints(
        &mut self,
        ft: DeclId,
        depth: u16,
        d: &DeducedArgs,
        sugared: ArgListId,
        loc: Loc,
    ) -> Result<(), Box<DeductionFailure>> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("deduced_constraints");
        let constraints = self.associated_constraints(ft);
        if constraints.is_empty() {
            return Ok(());
        }
        let levels = self.prior_levels(ft, depth, &d.args);
        let sp =
            Self::sat_spelling_of(sugared, 0, false, kiln_ast::written_refs::SpellingRest::Deduced);
        let sat = self.with_sat_spelling(sp, |s| {
            s.check_constraints(ft, &constraints, &levels, sugared, loc)
        });
        if self.sat_ok(sat) {
            return Ok(());
        }
        let mut f = DeductionFailure::new(Tdk::ConstraintsNotSatisfied, d.clone());
        f.args = Some(sugared);
        f.sat = Some(sat);
        Err(f)
    }

    pub(crate) fn has_deducible_params(
        &mut self,
        p: QualType,
        d: &DeducedArgs,
        pattern: bool,
    ) -> bool {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("has_deducible_params");
        let mut probe = DeducedArgs::new(d.depth, d.args.len());
        probe.loc = d.loc;
        probe.params = d.params;
        // The packs a pack expansion's pattern names, element-wise.
        if pattern {
            probe.pack_cur = Some(Vec::new());
        }
        self.deduce(p, p, TdfFlags::NONE, &mut probe);
        probe.args.iter().any(|a| !matches!(a.view(), ArgView::Null))
            || probe.pack_cur.is_some_and(|c| !c.is_empty())
    }

    /// Whether `p` holds a template-argument pack expansion whose
    /// pattern is deducible (`Tup<int, Us...>`): deducing `p` against
    /// itself matches the expansion as a whole, so
    /// [`Self::has_deducible_params`] does not see its packs.
    pub(crate) fn has_deducible_pack_expansion(&mut self, p: QualType, d: &DeducedArgs) -> bool {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("has_deducible_pack_expansion");
        let args = match self.ast.types.canonical_view(p) {
            TypeView::Pointer(i) | TypeView::LValueRef(i) | TypeView::RValueRef(i) => {
                return self.has_deducible_pack_expansion(i, d);
            }
            TypeView::TemplateSpecialization { args, .. } => args,
            _ => return false,
        };
        let list = self.ast.types.args(args).to_vec();
        list.into_iter().any(|a| match self.arg_expansion_pattern(a).map(|x| x.view()) {
            Some(ArgView::Type(q)) => {
                self.has_deducible_params(q, d, true) || self.has_deducible_pack_expansion(q, d)
            }
            // [temp.deduct.type]/5.3: a non-type pattern deduces only as
            // a bare parameter of the deduced depth (`N...`); any other
            // expression (`conv<Args>()...`, `sizeof(Args)...`) is a
            // non-deduced context.
            Some(ArgView::Expr { expr, .. }) => self.nttp_of_expr_at(Some(expr), d.depth),
            Some(ArgView::Profile(pr)) => {
                let e = self.ast.types.profile_expr(pr);
                self.nttp_of_expr_at(e, d.depth)
            }
            Some(_) => true,
            None => matches!(a.view(), ArgView::Type(q) if self.has_deducible_pack_expansion(q, d)),
        })
    }

    /// [temp.deduct.call]/1: the pattern `pat` of the trailing function
    /// parameter pack against each argument of `rest`, after the
    /// parameters `before`; `explicit` as for
    /// [`Self::deduce_pack_elements_from`]. A pattern with no template
    /// parameter in a deduced context takes no part in deduction, as for a
    /// parameter that is not a pack (`typename Box<P>::type *...` against
    /// `nullptr`): the conversion to each substituted element type checks
    /// the argument. That holds only when `rest` is known to have as many
    /// arguments as `pat` has elements ([`NamedPacks::proved`]): with
    /// another number no function type may be formed, so without the proof
    /// the mismatch is the result. Gives the packs `pat` names.
    fn deduce_trailing_pack(
        &mut self,
        pat: QualType,
        before: &[QualType],
        explicit: Option<(u16, usize)>,
        rest: &[ArgInfo],
        d: &mut DeducedArgs,
    ) -> Result<NamedPacks, Tdk> {
        let depth = d.depth;
        let n = rest.len();
        let (packs, outer) = self.pattern_packs_named(TemplateArg::ty(pat), depth);
        let earlier = explicit.is_some_and(|(i, _)| {
            before.iter().any(|&t| {
                let mut used = vec![false; usize::from(i) + 1];
                self.mark_used_type(t, u32::from(depth), &mut used, 0);
                used[usize::from(i)]
            })
        });
        // The arguments of `rest` include those of a pack before this one
        // that is not expanded yet: which are whose is known only if the
        // parameters before both deduced every length.
        let first_pack =
            before.iter().position(|&t| crate::templ::pack::type_pattern(self, t).is_some());
        let after_pack = first_pack.is_some();
        let lens = first_pack.and_then(|k| self.pack_lens(&before[k..], pat, explicit, d));
        let total = lens.iter().flatten().map(|x| x.1).sum::<usize>();
        // The packs would take another number of arguments than the call
        // has (clang gives each pack before the trailing one its arguments
        // and compares what is left).
        if let Some(&(_, last)) = lens.as_ref().and_then(|x| x.last())
            && !d.aggregate
            && n != total
        {
            let others = total - last;
            let left = vec![TemplateArg::NULL; n.saturating_sub(others)];
            let left = self.ast.types.arg_list(&left);
            let first = packs.first().and_then(|&idx| self.deduced_pack(idx, d));
            let first = self.ast.types.arg_list(&first.unwrap_or_default());
            d.info.param = packs.first().copied();
            d.info.first = Some(TemplateArg::pack(first));
            d.info.second = Some(TemplateArg::pack(left));
            return Err(Tdk::Inconsistent);
        }
        let mut named = NamedPacks {
            packs,
            earlier,
            proved: outer.allows(n) && !after_pack,
            first: 0,
            fixed: Vec::new(),
            incomplete: Vec::new(),
        };
        if let Some(k) = first_pack
            && let Some(lens) = lens
            && total == n
        {
            // Each pack takes as many arguments as it has elements, and is
            // then like a trailing one. A pack before the last that also
            // expands one substituted already (of the enclosing class
            // template specialization) deduces nothing, as in clang: the
            // conversions check its arguments.
            let mut at = 0;
            let trailing = lens.len() - 1;
            for (i, (p, len)) in lens.into_iter().enumerate() {
                let outer = self.pattern_packs_named(TemplateArg::ty(p), depth).1;
                if i < trailing && matches!(outer, OuterLen::Fixed(_)) {
                    at += len;
                    continue;
                }
                let own = &rest[at..at + len];
                let x = self.deduce_trailing_pack(p, &before[..k], explicit, own, d)?;
                named.fixed.extend(x.fixed.iter().map(|&(k, p)| (at + k, p)));
                named.incomplete.extend(x.incomplete);
                named.first = at;
                at += len;
            }
            return Ok(named);
        }
        let dependent = self.is_dependent_type(pat);
        if !dependent && !after_pack {
            // The elements given explicitly are left to the candidate.
            let given = explicit.filter(|x| named.packs == [x.0]).map_or(0, |x| x.1);
            named.fixed.extend((given..n).map(|k| (k, pat)));
        }
        let mut deducible = None;
        // The first argument that does not match a pattern that deduces
        // nothing.
        let mut held = None;
        let check = (!after_pack).then_some(&mut named);
        let r = self.deduce_pack_elements_from(explicit, check, n, d, |s, k, d| {
            let r = s.deduce_call_arg(pat, &rest[k], d);
            // Asked only on failure, as for a parameter that is not a pack.
            if r != Tdk::Success
                && !*deducible.get_or_insert_with(|| dependent && s.pattern_deduces(pat, d))
            {
                held.get_or_insert((r, d.info));
                return Tdk::Success;
            }
            r
        });
        if r != Tdk::Success {
            return Err(r);
        }
        if let Some((r, info)) = held
            && !named.proved
        {
            d.info = info;
            return Err(r);
        }
        Ok(named)
    }

    /// Whether pattern `pat` of the trailing function parameter pack names
    /// a template parameter in a deduced context.
    fn pattern_deduces(&mut self, pat: QualType, d: &DeducedArgs) -> bool {
        self.has_deducible_params(pat, d, true) || self.has_deducible_pack_expansion(pat, d)
    }

    /// The number of the `n` arguments left for the trailing function
    /// parameter pack of pattern `pat` and the packs in a row before it that
    /// these packs take, in a function with an ellipsis. A pack that deduces
    /// nothing has the length its packs have without it
    /// ([temp.deduct.call]/1, [temp.deduct.type]/4), and an argument more
    /// matches the ellipsis ([over.match.viable]/2.2). It is `n` when a
    /// length is not known, when there are not more arguments than elements,
    /// or when `pat` deduces: one argument more is then one element more. A
    /// pack that is not last never deduces ([temp.deduct.type]/5.10).
    ///
    /// No parameter is left that deduces: a pack given explicitly keeps the
    /// elements given, and one that nothing deduced is empty
    /// ([temp.arg.explicit]/4), which is recorded in `d`.
    fn args_before_ellipsis(
        &mut self,
        pat: QualType,
        before: &[QualType],
        n: usize,
        d: &mut DeducedArgs,
    ) -> usize {
        if self.pattern_deduces(pat, d) {
            return n;
        }
        let pattern = |t| crate::templ::pack::type_pattern(self, t);
        let row: Vec<QualType> =
            before.iter().copied().skip_while(|&t| pattern(t).is_none()).collect();
        let patterns: Vec<QualType> = row.iter().filter_map(|&t| pattern(t)).chain([pat]).collect();
        let recorded = d.empty_packs.len();
        for p in patterns {
            for idx in self.pattern_packs_named(TemplateArg::ty(p), d.depth).0 {
                if self.deduced_pack(idx, d).is_none() {
                    d.empty_packs.push(idx);
                }
            }
        }
        let Some(lens) = self.pack_lens(&row, pat, None, d) else {
            d.empty_packs.truncate(recorded);
            return n;
        };
        n.min(lens.iter().map(|x| x.1).sum())
    }

    /// The pattern of each of the function parameter packs `packs` and of
    /// the trailing one after them, `last`, with the number of arguments it
    /// takes, when the length of every pack the patterns name is known
    /// ([`Self::deduced_pack`]). `None` when one is not, also of the pack
    /// `explicit` that was given explicitly and may be longer, or when a
    /// parameter that is no pack stands between them.
    fn pack_lens(
        &self,
        packs: &[QualType],
        last: QualType,
        explicit: Option<(u16, usize)>,
        d: &DeducedArgs,
    ) -> Option<Vec<(QualType, usize)>> {
        let mut lens = Vec::with_capacity(packs.len() + 1);
        for &t in packs {
            let p = crate::templ::pack::type_pattern(self, t)?;
            lens.push((p, self.pattern_len(p, explicit, d)?));
        }
        lens.push((last, self.pattern_len(last, explicit, d)?));
        Some(lens)
    }

    /// The number of elements of pack expansion pattern `pat`, for
    /// [`Self::pack_lens`].
    fn pattern_len(
        &self,
        pat: QualType,
        explicit: Option<(u16, usize)>,
        d: &DeducedArgs,
    ) -> Option<usize> {
        let (packs, outer) = self.pattern_packs_named(TemplateArg::ty(pat), d.depth);
        let mut len = None;
        for idx in packs {
            let n = self.deduced_pack(idx, d)?.len();
            if explicit == Some((idx, n)) || len.is_some_and(|len| len != n) {
                return None;
            }
            len = Some(n);
        }
        len.filter(|&len| outer.allows(len))
    }

    /// The template parameter packs pack expansion pattern `p` names.
    fn pattern_packs(&mut self, p: QualType, d: &DeducedArgs) -> Vec<u16> {
        let mut probe = DeducedArgs::new(d.depth, d.args.len());
        probe.loc = d.loc;
        probe.params = d.params;
        probe.pack_cur = Some(Vec::new());
        self.deduce(p, p, TdfFlags::NONE, &mut probe);
        probe.pack_cur.unwrap_or_default().into_iter().map(|x| x.0).collect()
    }

    /// Whether call argument `a` is checked against its deduced `A`
    /// ([temp.deduct.call]/4): not a braced list or an overload set (a
    /// function template-id resolved early is one, as for clang).
    fn is_original_arg(&self, a: &ArgInfo) -> bool {
        a.list.is_none()
            && a.ty != QualType::OVERLOAD
            && a.expr.is_none_or(|e| {
                matches!(self.overload_set_arg(e), OverloadArg::NotASet)
                    && self.template_id_ref_set(e).is_none()
            })
    }

    /// The argument type `A` of `a` adjusted for deduction against
    /// parameter `p` ([temp.deduct.call]/2-3, as written): a forwarding
    /// reference's lvalue is `A&`; a non-reference `P` decays `A` and
    /// drops its top-level cv.
    fn adjusted_call_arg(&mut self, p: QualType, a: &ArgInfo, depth: u16) -> QualType {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("adjusted_call_arg");
        let t = &mut self.ast.types;
        match t.canonical_view(p) {
            TypeView::RValueRef(inner)
                if a.vk == ValueCategory::LValue
                    && inner.quals().is_empty()
                    && t.addr_space(inner) == kiln_ast::types::AddrSpace::DEFAULT
                    && matches!(t.canonical_view(inner),
                        TypeView::CanonTemplateTypeParm { depth: x, .. } if x as u16 == depth) =>
            {
                t.lvalue_ref_to(a.ty)
            }
            TypeView::LValueRef(_) | TypeView::RValueRef(_) => a.ty,
            _ => {
                if t.is_array(a.ty) {
                    let e = t.element(a.ty).unwrap_or(QualType::ERROR);
                    t.pointer_to(e)
                } else if t.is_function(a.ty) {
                    t.pointer_to(a.ty)
                } else {
                    crate::conv::strip_cv(self, a.ty)
                }
            }
        }
    }

    /// [temp.deduct.call]/4 (clang `CheckOriginalCallArgDeduction`): the
    /// first recorded argument whose deduced `A` (the parameter type of
    /// specialization `spec`) differs from its adjusted `A` other than
    /// by the allowed differences: `(index, deduced A, A)`, the deduced
    /// `A` as clang reports it (without the reference or pointer the
    /// comparison stripped).
    fn original_arg_mismatch(
        &mut self,
        spec: DeclId,
        originals: &[(usize, QualType, QualType)],
    ) -> Option<(usize, QualType, QualType)> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("original_arg_mismatch");
        if originals.is_empty() {
            return None;
        }
        let (ptys, _) = self.proto_param_types(spec);
        for &(i, orig_p, orig_a) in originals {
            let Some(&deduced) = ptys.get(i) else { continue };
            if self.is_dependent_type(deduced)
                || self.ast.types.canonical(deduced) == QualType::ERROR
            {
                continue;
            }
            if let Some(deduced_a) = self.deduced_a_mismatch(orig_p, deduced, orig_a) {
                return Some((i, deduced_a, orig_a));
            }
        }
        None
    }

    /// The deduced `A` to report when `deduced` (for original `P`
    /// `orig_p`) does not match adjusted `A` `a`; `None` when it does.
    fn deduced_a_mismatch(
        &mut self,
        orig_p: QualType,
        deduced: QualType,
        a: QualType,
    ) -> Option<QualType> {
        let unq = |s: &mut Self, q: QualType| {
            let c = s.ast.types.canonical(q);
            s.ast.types.unqualified(c)
        };
        if unq(self, a) == unq(self, deduced) {
            return None;
        }
        let strip_ref =
            |s: &Self, q: QualType| match s.ast.types.view(s.ast.types.canonical(q).ty()) {
                TypeView::LValueRef(x) | TypeView::RValueRef(x) => s.ast.types.canonical(x),
                _ => s.ast.types.canonical(q),
            };
        let mut deduced_a = match self.ast.types.canonical_view(deduced) {
            TypeView::LValueRef(_) | TypeView::RValueRef(_) => self.non_reference(deduced),
            _ => deduced,
        };
        let mut ca = strip_ref(self, a);
        let mut cd = self.ast.types.canonical(deduced_a);
        let mut op = self.ast.types.canonical(orig_p);
        if let TypeView::LValueRef(x) | TypeView::RValueRef(x) = self.ast.types.canonical_view(op) {
            op = self.ast.types.canonical(x);
            // /4.1: the referred-to deduced A may be more cv-qualified.
            let (aq, dq) = (self.ast.types.effective_quals(ca), self.ast.types.effective_quals(cd));
            if aq != dq {
                if !dq.contains(aq) {
                    return Some(deduced_a);
                }
                let u = self.ast.types.unqualified(ca);
                ca = self.ast.types.qualify(u, dq);
            }
        }
        // /4.2: a qualification or function pointer conversion.
        let types = &self.ast.types;
        let ptr_like = matches!(
            types.canonical_view(ca),
            TypeView::Pointer(_) | TypeView::MemberPointer { .. }
        );
        if ptr_like
            && (crate::conv::is_qualification_convertible(self, ca, cd)
                || crate::conv::is_function_pointer_conversion(self, ca, cd))
        {
            return None;
        }
        // A function lvalue binds a reference to the function type without
        // `noexcept` ([dcl.init.ref]/4, reference-compatible).
        if self.ast.types.is_function(ca) {
            let (pa, pd) = (self.ast.types.pointer_to(ca), self.ast.types.pointer_to(cd));
            if crate::conv::is_function_pointer_conversion(self, pa, pd) {
                return None;
            }
        }
        // /4.3: a derived class (or pointer to one) of a simple-template-id.
        if let TypeView::Pointer(pp) = self.ast.types.canonical_view(op) {
            op = self.ast.types.canonical(pp);
            // clang strips the pointers only to a class (`A`'s pointee).
            if let (TypeView::Pointer(x), TypeView::Pointer(y)) =
                (self.ast.types.canonical_view(ca), self.ast.types.canonical_view(cd))
                && self.ast.types.as_record(x).is_some()
            {
                ca = self.ast.types.canonical(x);
                cd = self.ast.types.canonical(y);
                deduced_a = self.pointee_sugared(deduced_a).unwrap_or(cd);
            }
        }
        if unq(self, ca) == unq(self, cd) {
            return None;
        }
        let simple_template_id =
            matches!(self.ast.types.canonical_view(op), TypeView::TemplateSpecialization { .. });
        if simple_template_id
            && let (Some(x), Some(y)) = (self.ast.types.as_record(ca), self.ast.types.as_record(cd))
            && crate::conv::is_derived_from(self, x, y)
        {
            return None;
        }
        Some(deduced_a)
    }

    /// [temp.deduct.conv]/2–6: the `(P, A)` pair and flags for a
    /// conversion function template returning `ret` converting to `to`
    /// (clang `DeduceTemplateArguments` for a conversion).
    fn conversion_deduction_pair(
        &mut self,
        ret: QualType,
        to: QualType,
    ) -> (QualType, QualType, TdfFlags) {
        let mut p = self.non_reference(ret);
        let a_ref = match self.ast.types.canonical_view(to) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => Some(x),
            _ => None,
        };
        let a = if let Some(x) = a_ref {
            // /4: A reference type: its referee, whose cv /5 lets be
            // more than the deduced A's. A result that is not a
            // reference drops the cv of both (clang's workaround of a
            // defect in /4): `operator T const &()` deduces `T = U` for
            // `U const &`, `operator T()` deduces `T = U` too.
            if self.ast.types.is_reference(ret) {
                x
            } else {
                p = crate::conv::strip_cv(self, p);
                crate::conv::strip_cv(self, x)
            }
        } else {
            // /3: A not a reference: decay P, else drop its top-level cv
            // and address space.
            let t = &mut self.ast.types;
            if t.is_array(p) {
                let e = t.element(p).unwrap_or(QualType::ERROR);
                p = t.pointer_to(e);
            } else if t.is_function(p) {
                p = t.pointer_to(p);
            } else {
                p = crate::conv::strip_cv(self, p);
            }
            crate::conv::strip_cv(self, to)
        };
        let mut tdf = TdfFlags::NONE;
        if a_ref.is_some() {
            tdf = tdf.union(TdfFlags::ARG_WITH_REFERENCE_TYPE);
        }
        let ptr =
            |s: &Self, t: QualType| matches!(s.ast.types.canonical_view(t), TypeView::Pointer(_));
        let mptr = |s: &Self, t: QualType| {
            matches!(s.ast.types.canonical_view(t), TypeView::MemberPointer { .. })
        };
        if (ptr(self, p) && ptr(self, a)) || (mptr(self, p) && mptr(self, a)) {
            // /5: a pointer to (member) function `A` may be the deduced
            // pointer to `noexcept` function, through a function pointer
            // conversion (clang `TDF_AllowCompatibleFunctionType`).
            tdf = tdf
                .union(TdfFlags::IGNORE_QUALIFIERS)
                .union(TdfFlags::ALLOW_COMPATIBLE_FUNCTION_TYPE);
        }
        (p, a, tdf)
    }

    /// Deduces from one call argument `a` for parameter type `p`
    /// ([temp.deduct.call]/2–5).
    fn deduce_call_arg(&mut self, p: QualType, a: &ArgInfo, d: &mut DeducedArgs) -> Tdk {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("deduce_call_arg");
        let prev_source = d.provenance.as_ref().map(|prov| prov.source);
        let t = &self.ast.types;
        let mut p = t.canonical(p);
        let mut flags = TdfFlags::NONE;
        // [temp.deduct.call]/1: a braced-init-list.
        if let Some(li) = a.list {
            set_deduce_call_source(d, a.expr, false);
            let items: Vec<crate::init::InitValue> = self
                .ovl
                .lists
                .get(li as usize)
                .map(|l| l.items.iter().map(|x| x.value.clone()).collect())
                .unwrap_or_default();
            let r = self.deduce_from_init_list(p, items, d);
            restore_deduce_source(d, prev_source);
            return r;
        }
        let mut at = a.ty;
        let mut from_overload_set = false;
        // An overload set ([temp.deduct.call]/6): the type of the one
        // member it resolves to, else a non-deduced context.
        if let Some(e) = a.expr
            && let OverloadArg::Set(set) = self.overload_set_arg(e)
        {
            match self.resolve_overload_for_deduction(p, &set, d) {
                Some(t) => {
                    at = t;
                    from_overload_set = true;
                }
                None => return Tdk::Success,
            }
        } else if let Some(set) = a.expr.and_then(|e| self.template_id_ref_set(e)) {
            // A function template-id resolved early: clang keeps it a
            // set and resolves it for the deduction (spec/sema-lambda.md
            // §3.5). Against a function-like `P` its trial may differ from
            // the early resolution: `foo<int>` with `foo(T*)` and
            // `foo(T*, U)` against `void (*)(int*, U)` matches no member
            // (the second's `U` is not deduced from the explicit
            // arguments), so the argument is a non-deduced context and the
            // conversion re-resolves it once `U` is deduced from another
            // argument ([temp.deduct.call]/6, [over.over]/3).
            match self.holding_pending_uses(|s| s.resolve_overload_for_deduction(p, &set, d)) {
                Some(t) => {
                    at = t;
                    from_overload_set = true;
                }
                None => return Tdk::Success,
            }
        }
        set_deduce_call_source(d, a.expr, from_overload_set);
        let t = &mut self.ast.types;
        let mut at = t.canonical(at);
        match t.canonical_view(p) {
            TypeView::RValueRef(inner)
                if a.vk == ValueCategory::LValue
                    && inner.quals().is_empty()
                    && t.addr_space(inner) == kiln_ast::types::AddrSpace::DEFAULT
                    && matches!(t.canonical_view(inner),
                        TypeView::CanonTemplateTypeParm { depth, index, .. }
                            if depth as u16 == d.depth && index >= d.class_params) =>
            {
                // A forwarding reference with an lvalue: `A&` (not one
                // naming a class template's parameter in an implicit
                // guide, [temp.deduct.call]/3).
                p = t.canonical(inner);
                at = t.lvalue_ref_to(at);
            }
            TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => {
                p = t.canonical(inner);
                flags = flags.union(TdfFlags::PARAM_WITH_REFERENCE_TYPE);
            }
            _ => {
                // /2: P's top-level cv and address space are ignored
                // (`void f(const T t)`; the written prototype keeps them,
                // clang `AdjustFunctionParmAndArgTypesForDeduction`; WP-231,
                // WP-3800).
                p = t.without_addr_space(p);
                p = t.unqualified(p);
                if t.is_array(at) {
                    let e = t.element(at).unwrap_or(QualType::ERROR);
                    at = t.pointer_to(e);
                } else if t.is_function(at) {
                    at = t.pointer_to(at);
                } else {
                    at = t.without_addr_space(at);
                    at = t.unqualified(at);
                }
                at = t.canonical(at);
            }
        }
        if flags.contains(TdfFlags::PARAM_WITH_REFERENCE_TYPE) {
            // clang: P's top-level cv is intersected with A's.
            // clang: P's top-level cv is intersected with A's (an
            // array's are its element's).
            let aq = t.effective_quals(at).bits();
            p = QualType::new(p.ty(), p.quals_bits() & aq);
        }
        if matches!(t.canonical_view(at), TypeView::Pointer(_) | TypeView::MemberPointer { .. }) {
            flags = flags.union(TdfFlags::IGNORE_QUALIFIERS);
        }
        // /4.2: a (pointer to a, reference to a) function type deduces
        // regardless of `noexcept`, as clang's type match does; the
        // function pointer conversion is checked on the deduced `A`
        // (`deduced_a_mismatch`).
        // /4.3 applies to a class template-id `P` or a pointer to one,
        // not through a second pointer: `F<T>**` against `X<A,B>**`
        // never looks at (or instantiates) `X<A,B>`'s bases (clang's
        // `isSimpleTemplateIdType` test in `getTDF`).
        flags = flags.union(TdfFlags::ALLOW_COMPATIBLE_FUNCTION_TYPE);
        let multi_ptr = t.pointee(p).is_some_and(|pe| t.is_pointer(pe)) && t.is_pointer(p);
        if !multi_ptr {
            flags = flags.union(TdfFlags::DERIVED_CLASS);
        }
        let r = self.deduce(p, at, flags, d);
        restore_deduce_source(d, prev_source);
        r
    }

    /// [temp.deduct.call]/1: deduction from a braced-init-list argument
    /// with elements `items` against `p`: for `std::initializer_list<P'>`
    /// or `P'[N]` (references and cv removed) each element deduces `P'`
    /// on its own, a nested braced list recursively (`T (&&)[3][2]`
    /// against `{{1, 2}, {3, 4}, {5, 6}}`: each inner list against
    /// `T[2]`), and the list's length deduces a dependent `N`; any other
    /// `P` is a non-deduced context.
    fn deduce_from_init_list(
        &mut self,
        p: QualType,
        items: Vec<crate::init::InitValue>,
        d: &mut DeducedArgs,
    ) -> Tdk {
        let t = &self.ast.types;
        let p = t.canonical(p);
        let inner = match t.canonical_view(p) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => t.canonical(x),
            _ => p,
        };
        // `P'[N]` with a non-empty list: each element deduces `P'`,
        // and the list's length deduces `N` (WP-134: the aggregate
        // deduction candidate's `T(&&)[N]` parameters).
        let array = match t.canonical_view(inner) {
            TypeView::ConstantArray(pa) if !items.is_empty() => Some((pa.elem, None)),
            TypeView::DependentSizedArray { elem, size } if !items.is_empty() => {
                Some((elem, Some(size)))
            }
            _ => None,
        };
        let Some(elem) = array.map(|x| x.0).or_else(|| self.initializer_list_param(inner)) else {
            // A non-deduced context.
            return Tdk::Success;
        };
        let n = u64::try_from(items.len()).unwrap_or(u64::MAX);
        // clang `DeduceFromInitializerList`: a non-dependent `P'`
        // (`to_array<long>({1, 2})`) deduces nothing from the elements.
        // A pack expansion `P'` (`std::initializer_list<B...>`) deduces
        // nothing either: clang's `DeduceTemplateArgumentsByTypeMatch`
        // does no deduction for a `PackExpansionType`, so `B` is the
        // empty pack and the substitution `initializer_list<>` fails
        // (GCC agrees; WP-3846).
        let deducible = self.ast.types.is_dependent(elem)
            && !matches!(self.ast.types.canonical_view(elem), TypeView::PackExpansion { .. });
        let items = if deducible { items } else { Vec::new() };
        for v in items {
            let r = match v {
                crate::init::InitValue::Expr(e) => {
                    let info = self.arg_info(e);
                    self.deduce_call_arg(elem, &info, d)
                }
                crate::init::InitValue::List(l) => {
                    let nested = l.items.into_iter().map(|x| x.value).collect();
                    self.deduce_from_init_list(elem, nested, d)
                }
            };
            if r != Tdk::Success {
                return r;
            }
        }
        if let Some((_, Some(size))) = array {
            return self.deduce_array_bound(size, Some(Ok(n)), d);
        }
        Tdk::Success
    }

    /// [temp.deduct.call]/2-3 as clang deduces over sugared types: a `P`
    /// that is a template type parameter `cv T` (or a reference to one,
    /// or a forwarding reference) deduces `T` as the argument type as
    /// written (`N::H<int>`, not the canonical `H<int>` the canonical
    /// deduction recorded), so `[with T = ...]` bindings and the
    /// specialization's type print as clang prints them. Applied only to
    /// a parameter not given explicitly whose recorded deduction is the
    /// canonical form of the sugared candidate; the first argument's
    /// sugar is kept (clang takes the common sugar of all of them).
    fn resugar_call_deduction(
        &mut self,
        p: QualType,
        a: &ArgInfo,
        undeduced: &[bool],
        d: &mut DeducedArgs,
    ) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("resugar_call_deduction");
        if a.list.is_some()
            || a.expr.is_some_and(|e| !matches!(self.overload_set_arg(e), OverloadArg::NotASet))
        {
            return;
        }
        let depth = u32::from(d.depth);
        let t = &mut self.ast.types;
        let parm = |t: &kiln_ast::types::TypeContext, q: QualType| match t.view(q.ty()) {
            TypeView::CanonTemplateTypeParm { depth: x, index, pack: false } if x == depth => {
                Some(index as usize)
            }
            _ => None,
        };
        let cp = t.canonical(p);
        let (index, cand) = match t.canonical_view(cp) {
            TypeView::RValueRef(inner)
                if a.vk == ValueCategory::LValue
                    && inner.quals().is_empty()
                    && t.addr_space(inner) == kiln_ast::types::AddrSpace::DEFAULT =>
            {
                let Some(i) = parm(t, t.canonical(inner)) else { return };
                (i, t.lvalue_ref_to(a.ty))
            }
            TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => {
                let inner = t.canonical(inner);
                let Some(i) = parm(t, inner) else { return };
                if t.is_array(a.ty) && !inner.quals().is_empty() {
                    return;
                }
                let aq = t.effective_quals(a.ty).bits() & !inner.quals_bits();
                let u = t.unqualified(a.ty);
                (i, t.qualify(u, kiln_ast::types::Quals::from_bits(aq)))
            }
            _ => {
                let Some(i) = parm(t, cp.without_quals()) else { return };
                if t.is_array(a.ty) || t.is_function(a.ty) {
                    return;
                }
                let u = t.without_addr_space(a.ty);
                (i, t.unqualified(u))
            }
        };
        if !undeduced.get(index).copied().unwrap_or(false) {
            return;
        }
        let Some(&cur) = d.args.get(index) else { return };
        let ArgView::Type(cq) = cur.view() else { return };
        if t.canonical(cq) != cq || t.canonical(cand) != cq {
            return;
        }
        // A class or enumeration named bare is canonical in kiln
        // (spec/types.md R4); marked as written, so the binding prints it
        // unscoped (clang's `ElaboratedType` without a qualifier).
        let cand = if cand == cq { self.written_bare(cand) } else { cand };
        // Before C++17 without the argument's exception specification
        // (spec/types.md §5.4).
        let cand = self.ast.types.without_exc_sugar(cand);
        if cand != cq {
            d.args[index] = TemplateArg::ty(cand);
        }
    }

    /// `q` marked as written, if it is a bare (canonical) class or
    /// enumeration type, `cv`-qualified or not: an `Elaborated` node with
    /// neither keyword nor qualifier, which deduced bindings print
    /// unscoped where they print a canonical class scoped
    /// ([`Sema::deduced_args_desc`]).
    pub(crate) fn written_bare(&mut self, q: QualType) -> QualType {
        let t = &mut self.ast.types;
        let u = t.unqualified(q);
        if t.canonical(u) != u || !matches!(t.view(u.ty()), TypeView::Record(_) | TypeView::Enum(_))
        {
            return q;
        }
        let cv = t.effective_quals(q);
        let w = t.elaborated(kiln_ast::types::TagKeyword::None, None, u);
        t.qualify(w, cv)
    }

    /// A mismatch in parameter type `p` is noted with the mismatched part
    /// as written (`T *`, not the canonical `type-parameter-0-0 *`): `p`,
    /// or what it refers or points to or the element of an array, at any
    /// depth (`S<T>` in `S<T> (&)[3]`).
    fn resugar_mismatch(&mut self, p: QualType, d: &mut DeducedArgs) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("resugar_mismatch");
        let Some(first) = d.info.first else { return };
        if let ArgView::Template(n) = first.view() {
            if let Some(w) = self.written_template_in(p, n) {
                d.info.first = Some(TemplateArg::template(w));
            }
            return;
        }
        let ArgView::Type(fq) = first.view() else { return };
        let want = self.ast.types.canonical(fq);
        let mut cur = p;
        for _ in 0..64 {
            let bare = self.ast.types.unqualified(cur);
            for cand in [cur, bare] {
                if self.ast.types.canonical(cand) == want {
                    d.info.first = Some(TemplateArg::ty(cand));
                    return;
                }
            }
            // The element of a `std::initializer_list<E>` parameter
            // ([temp.deduct.call]/1), as written (`value_type`).
            if let TypeView::TemplateSpecialization { args, .. } = self.ast.types.view(cur.ty())
                && self.initializer_list_param(cur).is_some()
                && let Some(ArgView::Type(e)) =
                    self.ast.types.args(args).first().map(TemplateArg::view)
            {
                cur = e;
                continue;
            }
            let t = &mut self.ast.types;
            cur = match t.view(cur.ty()) {
                TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::Pointer(x) => x,
                TypeView::ConstantArray(a) => a.elem,
                TypeView::IncompleteArray(e) => e,
                _ => {
                    let next = t.desugar_once(cur);
                    if next == cur {
                        return;
                    }
                    next
                }
            };
        }
    }

    /// The `A` of a mismatch as the argument's type spells it (`I`, not
    /// the canonical `int`, so the note adds `(aka 'int')`): the
    /// argument type, unqualified, or what it refers or points to or its
    /// element, at any depth, as [`Self::resugar_mismatch`] does for `P`.
    fn resugar_arg_mismatch(&mut self, a: QualType, d: &mut DeducedArgs) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("resugar_arg_mismatch");
        let Some(second) = d.info.second else { return };
        if let ArgView::Template(n) = second.view() {
            if let Some(w) = self.written_template_in(a, n) {
                d.info.second = Some(TemplateArg::template(w));
                d.info.second_from_decl = false;
            }
            return;
        }
        let t = &mut self.ast.types;
        let ArgView::Type(sq) = second.view() else { return };
        let want = t.canonical(sq);
        let mut starts = vec![a];
        // An array argument decays for a non-reference `P` (`I *` from
        // `I[3]`).
        let mut x = t.unqualified(a);
        for _ in 0..64 {
            match t.view(x.ty()) {
                TypeView::ConstantArray(arr) => starts.push(arr.elem),
                TypeView::IncompleteArray(e) => starts.push(e),
                _ => {
                    let next = t.desugar_once(x);
                    if next != x {
                        x = next;
                        continue;
                    }
                }
            }
            break;
        }
        if let Some(&e) = starts.get(1) {
            starts[1] = t.pointer_to(e);
        }
        for mut cur in starts {
            for _ in 0..64 {
                let bare = t.unqualified(cur);
                for cand in [cur, bare] {
                    if t.canonical(cand) == want {
                        d.info.second = Some(TemplateArg::ty(cand));
                        return;
                    }
                }
                cur = match t.view(cur.ty()) {
                    TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::Pointer(x) => x,
                    TypeView::ConstantArray(a) => a.elem,
                    TypeView::IncompleteArray(e) => e,
                    _ => {
                        let next = t.desugar_once(cur);
                        if next == cur {
                            break;
                        }
                        next
                    }
                };
            }
        }
    }

    /// The template name of `n`'s template as the first template-id
    /// naming it in `q`'s sugar spells it (clang deduces over sugared
    /// types and reports the `TemplateName`s as written): `N::A` for a
    /// template-id under an `N::` qualifier, else the template-id's own
    /// name. Searches pointees, elements, function parts and type
    /// template arguments, depth first, a bounded number of nodes.
    fn written_template_in(&mut self, q: QualType, n: TemplateNameId) -> Option<TemplateNameId> {
        let t = &self.ast.types;
        let want = t.template_decl(n).map(|x| self.ast.first(x))?;
        let mut stack = vec![(q, None::<NnsId>, false)];
        let mut found = None;
        for _ in 0..256 {
            let Some((cur, nns, aliased)) = stack.pop() else { break };
            let t = &self.ast.types;
            match t.view(cur.ty()) {
                TypeView::TemplateSpecialization { name, args, .. } => {
                    if t.template_decl(name).map(|x| self.ast.first(x)) == Some(want) {
                        found = Some((name, nns));
                        break;
                    }
                    for a in t.args(args).iter().rev() {
                        if let ArgView::Type(x) = a.view() {
                            stack.push((x, None, false));
                        }
                    }
                }
                // A deduced class template placeholder: clang takes the
                // specialized template, qualified only by the elaborated
                // qualifier around the placeholder (`s::pr` for
                // `s::pr{1, 2}`, `pr` for `pr{1, 2}`).
                TypeView::DeducedTemplateSpecialization { name, deduced: Some(_) }
                    if t.template_decl(name).map(|x| self.ast.first(x)) == Some(want) =>
                {
                    let d = t.template_decl(name)?;
                    // kiln keeps the placeholder's qualifier in its name.
                    let written = match t.template_name_view(name) {
                        TemplateName::Qualified { nns, .. } => Some(nns),
                        _ => None,
                    };
                    found = Some((self.template_name_for(d), written.or(nns)));
                    break;
                }
                // Below an alias the qualifier is the one written on the
                // alias's own name (clang's outermost `ElaboratedType`,
                // which has none for an unqualified name): `pair` for `P`
                // and `t::pair` for `t::Q`, both naming `std::pair<...>`.
                TypeView::Elaborated { nns: written, named, .. } => {
                    stack.push((named, if aliased { nns } else { written }, aliased));
                }
                TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::Pointer(x) => {
                    stack.push((x, None, false));
                }
                TypeView::ConstantArray(a) => stack.push((a.elem, None, false)),
                TypeView::IncompleteArray(e) => stack.push((e, None, false)),
                TypeView::Function(f) => {
                    for &x in t.params(&f).iter().rev() {
                        stack.push((x, None, false));
                    }
                    stack.push((f.ret(), None, false));
                }
                _ => {
                    let next = t.desugar_once(cur);
                    if next != cur {
                        stack.push((next, nns, true));
                    }
                }
            }
        }
        let (name, nns) = found?;
        let t = &mut self.ast.types;
        Some(match (nns, t.template_name_view(name)) {
            (Some(nns), TemplateName::Template(_)) => t.template_name(TemplateName::Qualified {
                nns,
                template_kw: false,
                underlying: name,
            }),
            _ => name,
        })
    }

    /// [`Self::resugar_mismatch`] for a function type P: the mismatched
    /// component as written in P's return or parameter types (`T *`, not
    /// `type-parameter-0-0 *`), or P itself.
    fn resugar_fn_mismatch(&mut self, p: QualType, d: &mut DeducedArgs) {
        let Some(first) = d.info.first else { return };
        let ArgView::Type(fq) = first.view() else { return };
        let t = &self.ast.types;
        let mut parts = vec![p];
        if let TypeView::Function(f) = t.view(p.ty()) {
            parts.push(f.ret());
            parts.extend(t.params(&f).iter().copied());
        }
        let want = t.canonical(fq);
        for cand in parts {
            let inner = match t.view(cand.ty()) {
                TypeView::LValueRef(x) | TypeView::RValueRef(x) => x,
                _ => cand,
            };
            for c in [cand, inner] {
                if t.canonical(c) == want {
                    d.info.first = Some(TemplateArg::ty(c));
                    return;
                }
            }
        }
    }

    /// `E` when `p` is `std::initializer_list<E>` (dependent or not).
    pub(crate) fn initializer_list_param(&mut self, p: QualType) -> Option<QualType> {
        if let TypeView::TemplateSpecialization { name, args, .. } =
            self.ast.types.canonical_view(p)
        {
            let tmpl = self.ast.types.template_decl(name)?;
            if Some(self.ast.first(tmpl)) != self.std_initializer_list().map(|x| self.ast.first(x))
            {
                return None;
            }
            return match self.ast.types.args(args).first()?.view() {
                ArgView::Type(t) => Some(t),
                _ => None,
            };
        }
        self.initializer_list_element(p)
    }

    /// For an argument naming an overload set (possibly `&set`, clang
    /// `OverloadExpr::find`): the set and its form; `NotASet` when it is
    /// not one.
    fn overload_set_arg(&self, e: ExprId) -> OverloadArg {
        let mut e = self.ignore_parens(e);
        let mut addr = false;
        let mut member_form = false;
        if self.ast.exprs.get(e).kind() == ExprKind::UnaryOperator {
            if self.ast.exprs.unary_op(e) != kiln_ast::expr::UnaryOp::AddrOf {
                return OverloadArg::NotASet;
            }
            let operand = self.ast.exprs.operand(e);
            e = self.ignore_parens(operand);
            addr = true;
            // [expr.unary.op]/4: only `&X::f`, unparenthesized, forms a
            // pointer to member.
            member_form = operand == e && self.ast.templates.expr_nns.get(e).is_some();
        }
        if self.ast.exprs.get(e).kind() != ExprKind::UnresolvedLookupExpr {
            // An overloaded member access (`o.f<K>`, clang's
            // `UnresolvedMemberExpr`) is a set too: its static members
            // give their function types (`GetTypeOfFunction`).
            if !addr && let Some(x) = self.member_overload(e) {
                return OverloadArg::Set(OverloadSetArg { ule: x, addr, member_form });
            }
            return OverloadArg::NotASet;
        }
        OverloadArg::Set(OverloadSetArg { ule: e, addr, member_form })
    }

    /// The type of the value deduced for a non-type parameter whose type
    /// is the still undeduced type parameter `params[j]`: only an array
    /// bound deduces such a value, and its type is `std::size_t`
    /// ([temp.deduct.type]/20, its example `template<class T, T i> void
    /// f(int (&)[i])`). Taken after every argument, so a deduction of `T`
    /// from another argument wins (clang `DeducedFromArrayBound`). An
    /// array bound gives the value `std::size_t` while `T` is undeduced
    /// ([`Sema::deduce_array_bound`]); a value of another type came from a
    /// template-id's argument (`A<N>` given `A<0>`), which before C++17
    /// does not deduce `T` (from C++17 `deduce_nttp_type` has already
    /// deduced it from that argument's type). A template-id argument of
    /// type `std::size_t` is not told apart from a bound.
    fn bound_value_type(
        &self,
        params: &[DeclId],
        j: usize,
        depth: u16,
        d: &DeducedArgs,
    ) -> Option<QualType> {
        if self.kind_of(params[j]) != DeclKind::TemplateTypeParm {
            return None;
        }
        let t = &self.ast.types;
        params.iter().zip(&d.args).skip(j + 1).find_map(|(&q, a)| {
            let ArgView::Value { ty, .. } = a.view() else { return None };
            if !t.same_type(ty, self.size_type()) {
                return None;
            }
            let pt = self.ast.decls.get(q).ty()?;
            match t.canonical_view(pt) {
                TypeView::CanonTemplateTypeParm { depth: pd, index, .. }
                    if pd as u16 == depth && index as usize == j =>
                {
                    Some(ty)
                }
                _ => None,
            }
        })
    }

    /// The overload set a function template-id resolved early
    /// ([`Sema::resolve_single_template_id`]) still is for clang, possibly
    /// parenthesized and under `&`.
    fn template_id_ref_set(&self, e: ExprId) -> Option<OverloadSetArg> {
        if self.ovl.template_id_refs.is_empty() {
            return None;
        }
        let x = self.ignore_parens(e);
        let addr = self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == kiln_ast::expr::UnaryOp::AddrOf;
        let r = if addr { self.ignore_parens(self.ast.exprs.operand(x)) } else { x };
        let &ule = self.ovl.template_id_refs.get(&r)?;
        let member_form = addr
            && self.ast.exprs.operand(x) == r
            && self.ast.exprs.get(r).kind() != ExprKind::MemberExpr
            && self.ast.templates.expr_nns.get(ule).is_some();
        Some(OverloadSetArg { ule, addr, member_form })
    }

    /// The argument type `A` the overload set `set` gives call parameter
    /// `p` ([temp.deduct.call]/6, clang `ResolveOverloadForDeduction`),
    /// or `None` for a non-deduced context. For a `P` that is a function
    /// type, a pointer to function or a pointer to member function
    /// (after the reference and its top-level cv are dropped), deduction
    /// is tried against each member: a set with a function template is
    /// non-deduced (unless the set is a template-id, whose templates
    /// each contribute the specialization the explicit arguments name),
    /// and the type of the only member deduction succeeds for is `A`
    /// (several succeeding: non-deduced). Each trial starts from nothing
    /// deduced ([temp.deduct.type]/2: the pairs are deduced
    /// independently); the explicit template arguments are already
    /// substituted into `p`. For any other `P`, the one non-template
    /// function the set names, if it names one.
    fn resolve_overload_for_deduction(
        &mut self,
        p: QualType,
        set: &OverloadSetArg,
        d: &DeducedArgs,
    ) -> Option<QualType> {
        let t = &mut self.ast.types;
        let c = t.canonical(p);
        let mut p = t.unqualified(c);
        let mut by_ref = false;
        if let TypeView::LValueRef(x) | TypeView::RValueRef(x) = t.canonical_view(p) {
            p = t.canonical(x);
            by_ref = true;
        }
        let fn_like = match t.canonical_view(p) {
            TypeView::Function(_) => true,
            TypeView::Pointer(x) => t.is_function(x),
            TypeView::MemberPointer { pointee, .. } => t.is_function(pointee),
            _ => false,
        };
        let member = self.ovl.members.get(&set.ule);
        let decls: Vec<DeclId> = member
            .map_or_else(|| self.ast.unresolved_decls(set.ule), |m| m.decls.clone())
            .into_iter()
            .filter(|&x| !self.ast.decls.get(x).has(DeclFlags::INVALID))
            .collect();
        if !fn_like {
            // A template-id naming one specialization (clang
            // `ResolveSingleFunctionTemplateSpecialization`).
            if let Some(l) = self.set_explicit_args(set) {
                let loc = self.ast.exprs.get(set.ule).loc();
                let mut one = None;
                for &f in &decls {
                    if self.kind_of(f) != DeclKind::FunctionTemplate {
                        continue;
                    }
                    let Ok(spec) = self.deduce_explicit_only(f, Some(l), loc) else { continue };
                    if one.replace(spec).is_some() {
                        self.discard_explicit_nttp_resolutions(Some(l));
                        return None;
                    }
                }
                self.discard_explicit_nttp_resolutions(Some(l));
                return self.overload_member_type(one?, set);
            }
            // clang `resolveAddressOfSingleOverloadCandidate`.
            let [f] = decls[..] else { return None };
            if self.kind_of(f) == DeclKind::FunctionTemplate {
                return None;
            }
            return self.overload_member_type(f, set);
        }
        let explicit = self.set_explicit_args(set);
        if explicit.is_some_and(|l| {
            self.ast.types.arg_list_flags(l).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        }) {
            return None;
        }
        let loc = self.ast.exprs.get(set.ule).loc();
        let is_ptr = matches!(self.ast.types.canonical_view(p), TypeView::Pointer(_));
        // clang's trial flags; `noexcept` is not compared (clang's type
        // match ignores a non-deduced mismatch).
        let mut flags = TdfFlags::ALLOW_COMPATIBLE_FUNCTION_TYPE;
        if by_ref {
            flags = flags.union(TdfFlags::PARAM_WITH_REFERENCE_TYPE);
        }
        if set.addr {
            flags = flags.union(TdfFlags::IGNORE_QUALIFIERS);
        }
        let mut found: Option<QualType> = None;
        for f in decls {
            let f = if self.kind_of(f) == DeclKind::FunctionTemplate {
                // /6.1: a function template makes the set non-deduced;
                // a template-id's names the specialization its explicit
                // arguments (and defaults) give.
                let l = explicit?;
                let r = self.deduce_explicit_only(f, Some(l), loc);
                self.discard_explicit_nttp_resolutions(Some(l));
                let Ok(spec) = r else { continue };
                spec
            } else {
                f
            };
            let Some(mut at) = self.overload_member_type(f, set) else { continue };
            // Function-to-pointer conversion.
            if !by_ref && is_ptr && self.ast.types.is_function(at) {
                at = self.ast.types.pointer_to(at);
            }
            let at = self.ast.types.canonical(at);
            let mut trial = DeducedArgs::new(d.depth, d.args.len());
            trial.loc = d.loc;
            trial.params = d.params;
            trial.expansions = d.expansions;
            trial.pack_elem = d.pack_elem;
            trial.pack_cur = d.pack_cur.as_ref().map(|_| Vec::new());
            if self.deduce(p, at, flags, &mut trial) != Tdk::Success {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(at);
        }
        found
    }

    /// The explicit template arguments of the overload set `set`.
    fn set_explicit_args(&self, set: &OverloadSetArg) -> Option<ArgListId> {
        match self.ovl.members.get(&set.ule) {
            Some(m) => m.targs,
            None => self.ast.templates.expr_targs.get(set.ule).copied(),
        }
    }

    /// The type of overload set member `f` as the argument `set` names
    /// it (clang `GetTypeOfFunction`): a pointer to member function for a
    /// non-static member named `&X::f` (none for any other form), else
    /// the function type, or a pointer to it under `&`. `None` too while
    /// its return type stays undeduced.
    fn overload_member_type(&mut self, f: DeclId, set: &OverloadSetArg) -> Option<QualType> {
        let ret_of =
            |s: &Self, q: QualType| s.ast.types.proto(q).map(kiln_ast::types::FuncProto::ret);
        let _ = self.ast.decls.get(f).ty()?;
        let loc = self.ast.exprs.get(set.ule).loc();
        let _ = self.try_deduce_return_type(f, loc);
        let ft = self.ast.decls.get(f).ty()?;
        if ret_of(self, ft).is_some_and(|r| self.contains_undeduced_auto(r)) {
            return None;
        }
        if self.is_implicit_object_member(f) {
            if !set.member_form {
                return None;
            }
            let class = self.declaring_class(f)?;
            let ct = self.tag_type(class).ty();
            return Some(self.ast.types.member_pointer(ft, ct));
        }
        Some(if set.addr { self.ast.types.pointer_to(ft) } else { ft })
    }

    /// The candidate note of a function template whose deduction failed
    /// (spec/sema-overload.md §10.4, clang `DiagnoseBadDeduction`).
    pub(crate) fn deduction_note(&self, candidate: DeclId, f: &DeductionFailure, loc: Loc) -> Diag {
        let ft = self.ast.first(candidate);
        if let Some(n) = self.deduction_failure_note(ft, f.tdk, &f.deduced, loc) {
            return n;
        }
        let param_name = |i: u16| {
            self.template_params(ft).get(i as usize).map(|&p| self.decl_name(p)).unwrap_or_default()
        };
        match f.tdk {
            Tdk::ConstraintsNotSatisfied => {
                let with = f.args.map(|l| format!(" {}", self.deduced_args_desc(ft, l)));
                let d = self
                    .diag(DiagId::note_ovl_candidate_unsatisfied_constraints, loc)
                    .arg(with.unwrap_or_default());
                match (f.sat, &f.diag) {
                    (Some(id), _) => self.with_sat_notes(d, id),
                    // An alias template guide's deducibility constraint.
                    (None, Some(why)) => d.with_note(why.clone()),
                    (None, None) => d,
                }
            }
            Tdk::SubstitutionFailure => {
                let bindings = if candidate != ft
                    && self
                        .templated_function(candidate)
                        .is_some_and(|d| self.is_recovered_deleted_redeclaration(d))
                {
                    // The note points at the rejected definition, whose
                    // template parameters can have different names.
                    candidate
                } else {
                    ft
                };
                let with = f.args.map(|l| format!(" {}", self.deduced_args_desc(bindings, l)));
                // clang names a failed `enable_if` instead of quoting the
                // error (spec/sema-templates.md §5.7.1): at the condition
                // when only the `enable_if` is known, at the template when
                // the failed requirement is.
                match f.diag.as_ref().and_then(|x| x.id().map(|id| (id, x))) {
                    Some((DiagId::sema_typename_nested_not_found_enable_if, x)) => {
                        return self
                            .diag(DiagId::note_ovl_candidate_disabled_by_enable_if, x.loc())
                            .arg("'enable_if'")
                            .arg(with.unwrap_or_default());
                    }
                    Some((DiagId::sema_typename_nested_not_found_requirement, x)) => {
                        return self
                            .diag(DiagId::note_ovl_candidate_disabled_by_requirement, loc)
                            .arg(x.arg_at(0).unwrap_or_default())
                            .arg(with.unwrap_or_default());
                    }
                    _ => {}
                }
                let level = self.diags.clang_compat();
                let msg = f.diag.as_ref().map(|x| format!(": {}", x.message_at(level)));
                self.diag(DiagId::note_ovl_candidate_substitution_failure, loc)
                    .arg(with.unwrap_or_default())
                    .arg(msg.unwrap_or_default())
            }
            Tdk::DeducedMismatch => {
                let with = f.args.map(|l| format!(" {}", self.deduced_args_desc(ft, l)));
                let ty = |x: Option<TemplateArg>| match x.map(|a| a.view()) {
                    Some(ArgView::Type(q)) => Some(q),
                    _ => None,
                };
                // A `%diff` pair in clang.
                let (da, aa) = match (ty(f.deduced.info.first), ty(f.deduced.info.second)) {
                    (Some(x), Some(y)) => self.ty_diff(x, y),
                    (x, y) => (
                        x.map(|q| self.ty_arg(q)).unwrap_or_default(),
                        y.map(|q| self.ty_arg(q)).unwrap_or_default(),
                    ),
                };
                self.diag(DiagId::note_ovl_candidate_deduced_mismatch, loc)
                    .arg(da)
                    .arg(ordinal(u32::from(f.deduced.info.param.unwrap_or(0)) + 1))
                    .arg(aa)
                    .arg(with.unwrap_or_default())
            }
            Tdk::InvalidExplicitArguments => {
                let i = f.deduced.info.param.unwrap_or(0);
                let name = param_name(i);
                if name.is_empty() {
                    self.diag(DiagId::note_ovl_candidate_explicit_arg_mismatch_unnamed, loc)
                        .arg(ordinal(u32::from(i) + 1))
                } else {
                    self.diag(DiagId::note_ovl_candidate_explicit_arg_mismatch_named, loc).arg(name)
                }
            }
            Tdk::InstantiationDepth => {
                self.diag(DiagId::note_ovl_candidate_instantiation_depth, loc)
            }
            Tdk::MiscellaneousDeductionFailure => {
                self.diag(DiagId::note_ovl_candidate_bad_deduction, loc)
            }
            _ => self.diag(DiagId::note_ovl_candidate, loc).arg("function template"),
        }
    }

    /// Whether the template of candidate `c1` of `set` is more
    /// specialized than that of `c2` ([over.match.best]/2.5) in a call
    /// with `nargs` arguments; for an operator, each candidate counts its
    /// own explicit arguments and reversal ([temp.func.order]/3).
    pub(crate) fn more_specialized_candidate(
        &mut self,
        set: &OverloadCandidateSet,
        c1: u32,
        c2: u32,
        nargs: usize,
    ) -> bool {
        let (x, y) = (set.cand(c1), set.cand(c2));
        let (Some(t1), Some(t2)) = (x.template, y.template) else { return false };
        // An explicit object parameter takes the object argument
        // ([over.match.funcs.general]/4), so it is compared like any
        // parameter; the other template's object parameter follows
        // [`Self::object_params`].
        let explicit =
            |s: &Self, t: DeclId| s.templated_function(t).is_some_and(|f| s.has_explicit_object(f));
        let (e1, e2) = (explicit(self, t1), explicit(self, t2));
        // Conversion function templates order by their return types
        // ([temp.deduct.partial]/3.2); one never orders against a
        // constructor template.
        if x.kind == CandidateKind::ConvFn || y.kind == CandidateKind::ConvFn {
            if x.kind != y.kind {
                return false;
            }
            if e1 != e2
                && let Some((o1, o2)) = self.object_params(t1, e1, t2, e2)
            {
                return self.more_specialized_conversion_objects(t1, o1, t2, o2);
            }
            return self.more_specialized_conversion(t1, t2);
        }
        // So do they in an explicit call `x.operator const char *()`
        // (clang `TPOC_Conversion` for a `CXXConversionDecl` candidate).
        let conv = |s: &Self, t: DeclId| {
            s.templated_function(t).is_some_and(|f| s.kind_of(f) == DeclKind::CXXConversion)
        };
        if conv(self, t1) && conv(self, t2) {
            if e1 != e2
                && let Some((o1, o2)) = self.object_params(t1, e1, t2, e2)
            {
                return self.more_specialized_conversion_objects(t1, o1, t2, o2);
            }
            return self.more_specialized_conversion(t1, t2);
        }
        if !set.oper {
            if set.object.is_none() || !(e1 || e2) {
                return self.more_specialized(t1, t2, nargs);
            }
            let n = |o: ObjectParam, e: bool| nargs + usize::from(e && o == ObjectParam::None);
            let (o1, o2) = self
                .object_params(t1, e1, t2, e2)
                .unwrap_or((ObjectParam::None, ObjectParam::None));
            return self.more_specialized_objects(t1, o1, n(o1, e1), t2, o2, n(o2, e2), false);
        }
        // An operator: a non-member candidate takes the object operand as
        // its first parameter.
        let reversed = x.rewrite.is_reversed() != y.rewrite.is_reversed();
        if set.object.is_some()
            && let Some((o1, o2)) = self.object_params(t1, e1, t2, e2)
        {
            let n = |k: CandidateKind, o: ObjectParam, e: bool| {
                nargs + usize::from((k == CandidateKind::Function || e) && o == ObjectParam::None)
            };
            let (n1, n2) = (n(x.kind, o1, e1), n(y.kind, o2, e2));
            return self.more_specialized_objects(t1, o1, n1, t2, o2, n2, reversed);
        }
        let n = |k: CandidateKind, e: bool| {
            nargs + usize::from((k == CandidateKind::Function || e) && set.object.is_some())
        };
        self.more_specialized_operator(t1, n(x.kind, e1), t2, n(y.kind, e2), reversed)
    }

    /// The object parameters partial ordering gives function templates
    /// `t1` and `t2` (`e1`, `e2`: which has an explicit object
    /// parameter) in a member call or an operator ([temp.func.order]/3
    /// as CWG2834 reads it; spec/sema-templates.md §6.7), for the pairs
    /// it decides: an implicit object member against an explicit object
    /// member or a non-member gets X(M), a reference to its class, an
    /// rvalue one for a `&&` member or for one without a ref-qualifier
    /// against an rvalue reference first parameter, and the other
    /// template's parameters are compared as declared; a static member
    /// against an explicit object member gets none and the explicit
    /// object parameter is not compared by deduction. `None` for any
    /// other pair (two implicit object members, two explicit object
    /// members, a static member against an implicit object one or a
    /// non-member): their rules are unchanged. Decided from what the
    /// declarations carry: no type is built here.
    fn object_params(
        &self,
        t1: DeclId,
        e1: bool,
        t2: DeclId,
        e2: bool,
    ) -> Option<(ObjectParam, ObjectParam)> {
        if e1 && e2 {
            return None;
        }
        let (f1, f2) = (self.templated_function(t1)?, self.templated_function(t2)?);
        let iobj = |s: &Self, f: DeclId| s.is_implicit_object_member(f);
        let nonmember = |s: &Self, f: DeclId| s.kind_of(f) == DeclKind::Function;
        // `m` against `other`: the pair of object parameters, `m`'s first.
        let pair = |s: &Self, m: DeclId, mx: bool, other: DeclId, ox: bool| {
            if iobj(s, m) && (ox || nonmember(s, other)) {
                let rvalue = match s.method_object_quals(m).1 {
                    RefQual::RValue => true,
                    RefQual::None => s.first_param_is_rvalue_ref(other),
                    RefQual::LValue => false,
                };
                return Some((ObjectParam::Ref(rvalue), ObjectParam::None));
            }
            (ox && !mx && s.is_static_method(m))
                .then_some((ObjectParam::StaticClass, ObjectParam::Skip))
        };
        pair(self, f1, e1, f2, e2).or_else(|| pair(self, f2, e2, f1, e1).map(|(a, b)| (b, a)))
    }

    /// Whether the first declared parameter of function `f` is an rvalue
    /// reference ([temp.func.order]/3.1, X(M) of the other template).
    fn first_param_is_rvalue_ref(&self, f: DeclId) -> bool {
        let Some(p) = self.ast.decls.get(f).ty().and_then(|t| self.ast.types.proto(t)) else {
            return false;
        };
        self.ast
            .types
            .params(p)
            .first()
            .is_some_and(|&q| matches!(self.ast.types.canonical_view(q), TypeView::RValueRef(_)))
    }

    /// A rewritten or reversed operator function template candidate
    /// ([over.match.oper]/3.4, [temp.deduct.call]): deduction runs
    /// against the operands in the candidate's parameter order (swapped
    /// for a reversed `rewrite`); the hook `add_member_opers` and
    /// `add_nonmember_oper` call for templates (spec/sema-overload.md
    /// §10, WP-106).
    pub(crate) fn add_rewritten_template(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        kind: CandidateKind,
        rewrite: Rewrite,
        ops: &[ExprId],
    ) {
        if rewrite.is_reversed() {
            if ops.len() == 2 && self.should_add_reversed(ft, ops[1]) {
                self.add_reversed(set, ft, found, kind, rewrite);
            }
            return;
        }
        let loc = ops.first().map_or(set.loc, |&e| self.ast.exprs.get(e).loc());
        self.add_template_candidate(set, ft, found, None, kind, IcsOptions::NONE, loc);
        if let Some(c) = set.cands.last_mut() {
            c.rewrite = rewrite;
        }
    }
}

/// Whether a call argument names an overload set ([temp.deduct.call]/6).
enum OverloadArg {
    /// Not an overload set.
    NotASet,
    /// An overload set.
    Set(OverloadSetArg),
}

/// A call argument naming an overload set (clang's
/// `OverloadExpr::FindResult`).
struct OverloadSetArg {
    /// The `UnresolvedLookupExpr`, or the overloaded member access.
    ule: ExprId,
    /// It is the operand of `&`.
    addr: bool,
    /// It is `&X::f` (unparenthesized and qualified): the form of a
    /// pointer to member.
    member_form: bool,
}

/// `1st`, `2nd`, `3rd`, `4th`, …
fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, x) if x != 11 => "st",
        (2, x) if x != 12 => "nd",
        (3, x) if x != 13 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The return type the explicit-argument step (§6.1 step 1) substitutes
/// for a call, besides the parameter types.
#[derive(Clone, Copy)]
enum ExplicitRet<'a> {
    /// Written before the parameters: substituted first.
    Leading(QualType),
    /// A trailing return type holding a lambda-expression: substituted
    /// after the parameters with these arguments, only for the closures
    /// it numbers (WP-1086).
    Trailing(QualType, &'a crate::templ::args::MultiLevelArgs),
}

/// A substitution failure on the Swift parameter ABIs of the
/// specialization's parameters (clang reports these as it instantiates
/// the declaration, WP-1857).
fn is_param_abi_failure(id: DiagId) -> bool {
    matches!(
        id,
        DiagId::sema_swift_error_result_not_after_swift_context
            | DiagId::sema_swift_indirect_result_not_first
            | DiagId::sema_swift_abi_parameter_wrong_type
            | DiagId::sema_swift_param_attr_not_swiftcall
    )
}

/// Sets the active operand source for one call argument in [`DeducedArgs`].
fn set_deduce_call_source(d: &mut DeducedArgs, expr: Option<ExprId>, from_overload_set: bool) {
    if let Some(prov) = d.provenance.as_deref_mut() {
        prov.source = if from_overload_set {
            prov.incomplete = true;
            ActiveDeduceSource::Other
        } else {
            expr.map_or(ActiveDeduceSource::Other, ActiveDeduceSource::Operand)
        };
    }
}

/// Restores the saved active operand source in [`DeducedArgs`].
fn restore_deduce_source(d: &mut DeducedArgs, prev: Option<ActiveDeduceSource>) {
    if let (Some(prov), Some(prev)) = (d.provenance.as_deref_mut(), prev) {
        prov.source = prev;
    }
}
