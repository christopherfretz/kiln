//! Performing user-defined conversions (spec/sema-overload.md §6.4):
//! the conversion sequence [`Sema::try_implicit_conversion`] chose is
//! applied to an expression, as clang's `PerformImplicitConversion` /
//! `InitializationSequence` do: a conversion function call wrapped in a
//! `UserDefinedConversion` cast, or a converting constructor call
//! wrapped in a `ConstructorConversion` cast, followed by the second
//! standard conversion (or reference binding).

use kiln_ast::expr::{CastKind, ValueCategory};
use kiln_ast::types::TypeView;
use kiln_ast::{ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use super::ics::{UdcVia, UserConv};
use super::{ArgInfo, Ics, IcsOptions, OverloadCandidateSet, SetKind};
use crate::Sema;
use crate::class::{ConstructSite, DeletedAs, DiagSites, InitStyle};
use crate::conv::{self, ConvCtx, ConvError};

/// How deeply user-defined conversions may nest while one is applied
/// (the second standard conversion never needs another; this only
/// guards against a disagreement between the two layers).
const MAX_UDC_DEPTH: u8 = 2;

/// The options of a user-defined conversion in context `ctx`: explicit
/// constructors and conversion functions are candidates in a
/// direct-initialization ([over.match.copy]/1.2, [over.match.conv]/1.2,
/// [over.match.ref]/1.1; a condition and a cast are ones).
pub(crate) fn udc_options(ctx: ConvCtx) -> IcsOptions {
    match ctx {
        ConvCtx::DirectInitialization
        | ConvCtx::Condition
        | ConvCtx::Cast
        | ConvCtx::CStyleCast => IcsOptions::ALLOW_EXPLICIT,
        _ => IcsOptions::NONE,
    }
}

impl Sema<'_, '_> {
    /// Converts `e` to `to` (a type or a reference type) by the
    /// user-defined conversion its implicit conversion sequence names
    /// ([over.best.ics]); `at` is where clang reports the access and
    /// deletion errors (the variable of an initialization, else `e`).
    /// `None` when that sequence is not user-defined (nor ambiguous): the
    /// caller reports its own error.
    pub(crate) fn user_convert(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        at: Loc,
    ) -> Option<Result<ExprId, ConvError>> {
        self.user_convert_with(e, to, ctx, udc_options(ctx), at)
    }

    /// [`Sema::user_convert`] with the conversion's options `opts`.
    pub(crate) fn user_convert_with(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        opts: IcsOptions,
        at: Loc,
    ) -> Option<Result<ExprId, ConvError>> {
        if self.ovl.udc_depth >= MAX_UDC_DEPTH {
            return None;
        }
        let collecting = self.push_attempt_collector();
        let a = self.arg_info(e);
        let out = match self.try_implicit_conversion(&a, to, opts) {
            // An aggregate's [over.ics.list]/8 conversion is a list
            // argument's: `arg_info` of an expression carries no list, so
            // the sequence names a constructor or a conversion function.
            Ics::UserDefined(u) if u.via != UdcVia::Aggregate => {
                self.ovl.udc_depth += 1;
                let r = self.apply_udc(e, &u, to, ctx, at);
                self.ovl.udc_depth -= 1;
                Some(r)
            }
            Ics::Ambiguous { .. } => Some(Err(self.ambiguous_conversion(&a, to, opts))),
            _ => None,
        };
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if !attempts.is_unused() {
            let perf = out
                .as_ref()
                .and_then(|r| r.as_ref().ok().copied())
                .and_then(|res| self.udc_performer_of_expr(res, e));
            if let Some(perf) = perf {
                self.attach_selection_attempts_held(perf, attempts);
            } else {
                self.propagate_selection_attempts(attempts);
            }
        }
        out
    }

    /// Applies the user-defined conversion `u` of `e` to `to`.
    fn apply_udc(
        &mut self,
        e: ExprId,
        u: &UserConv,
        to: QualType,
        ctx: ConvCtx,
        at: Loc,
    ) -> Result<ExprId, ConvError> {
        // A constructor or conversion function sequence names its function
        // (only the aggregate one, filtered out by the caller, has none).
        let (Some(f), Some(found)) = (u.func, u.found) else {
            return Err(no_conversion(self, e, to));
        };
        let x = match u.via {
            UdcVia::Aggregate => return Err(no_conversion(self, e, to)),
            UdcVia::ConvFn => {
                let target = self.non_reference(to);
                self.conversion_function_call(e, f, found, target, at)?
            }
            UdcVia::Ctor => {
                let referee = self.non_reference(to);
                if self.ast.types.is_reference(to) {
                    // [dcl.init.ref]/5.4.1: the temporary is constructed
                    // as cv1 T1 directly (clang's `CXXConstructExpr
                    // 'const A'`).
                    let site = ConstructSite::at(self.begin_loc(e));
                    let site = ConstructSite {
                        sites: DiagSites {
                            access: at,
                            deleted: at,
                            deleted_as: if self.ast.types.as_record(self.ety(e)).is_some() {
                                DeletedAs::Conversion(None)
                            } else {
                                DeletedAs::Use
                            },
                        },
                        ..site
                    };
                    // The temporary is destroyed (at the end of the
                    // full-expression, or with the extending reference):
                    // clang's `CXXBindTemporaryExpr` under the
                    // materialization.
                    match self.construct_class(referee, &[e], InitStyle::Copy, site) {
                        Some(c) if self.is_err_expr(c) => c,
                        Some(c) => {
                            if self.records_written_refs() {
                                self.note_token_less_converting_ctor(c, c);
                            }
                            self.maybe_bind_temporary(c)
                        }
                        None => return Err(no_conversion(self, e, to)),
                    }
                } else {
                    match self.construct_converted(
                        e,
                        conv::strip_cv(self, referee),
                        ctx,
                        at,
                        DeletedAs::Call,
                    ) {
                        Some(c) => c,
                        None => return Err(no_conversion(self, e, to)),
                    }
                }
            }
        };
        if self.is_err_expr(x) {
            return Ok(x);
        }
        if self.ast.types.is_reference(to)
            && u.via == UdcVia::Ctor
            && self.ast.exprs.get(x).value_category() == ValueCategory::PRValue
        {
            let rvalue = matches!(self.ast.types.canonical_view(to), TypeView::RValueRef(_));
            let ty = self.ety(x);
            return Ok(self.materialize_temporary(x, ty, !rvalue));
        }
        // The temporary's copy into a class object (C++11/14) takes no
        // second user-defined conversion ([`Sema::check_temp_copy`]).
        let class_temp = !self.ast.types.is_reference(to)
            && self.ast.exprs.get(x).value_category() == ValueCategory::PRValue
            && self.ast.types.as_record(to).is_some()
            && self.ast.types.same_unqualified(self.ety(x), to);
        if class_temp && self.std < kiln_lex::Std::Cxx17 {
            return Ok(self.check_temp_copy(x, to, ctx, at, DeletedAs::Call).unwrap_or(x));
        }
        conv::implicit_convert(self, x, to, ctx)
    }

    /// `e.operator T()` for the conversion function `f` (found as
    /// `found`), wrapped in a `UserDefinedConversion` cast of the call's
    /// type and category: access and deletion are checked at `at`.
    pub(crate) fn call_conversion_function(
        &mut self,
        e: ExprId,
        f: kiln_ast::DeclId,
        found: kiln_ast::DeclId,
        at: Loc,
    ) -> ExprId {
        let target = self.conversion_result_type(f);
        let target = self.non_reference(target);
        match self.conversion_function_call(e, f, found, target, at) {
            Ok(x) => x,
            Err(err) => {
                let msg = err.diag_at(self, at);
                self.emit(msg);
                let loc = self.eloc(e);
                self.recover_err(&[e], loc)
            }
        }
    }

    /// [`Sema::call_conversion_function`], a deleted function's error
    /// returned (for the caller's notes) rather than emitted.
    pub(crate) fn conversion_function_call(
        &mut self,
        e: ExprId,
        f: kiln_ast::DeclId,
        found: kiln_ast::DeclId,
        target: QualType,
        at: Loc,
    ) -> Result<ExprId, ConvError> {
        // The call is a use the source does not write (spec/ast.md
        // §29.6.4).
        self.odr_implicit(|s| s.conversion_function_call_inner(e, f, found, target, at))
    }

    fn conversion_function_call_inner(
        &mut self,
        e: ExprId,
        f: kiln_ast::DeclId,
        found: kiln_ast::DeclId,
        target: QualType,
        at: Loc,
    ) -> Result<ExprId, ConvError> {
        let loc = self.eloc(e);
        let src = self.ety(e);
        let class = self.ast.types.as_record(src).and_then(|r| self.ast.definition(r)).unwrap_or(f);
        self.check_member_access(found, class, Some(class), at);
        // clang `BuildCXXCastArgument`'s `DiagnoseUseOfDecl`: a deprecated
        // or unavailable conversion function (WP-1552).
        self.warn_deprecated_use(found, at);
        if self.ovl_deleted(f) {
            let mut err = ConvError::new(DiagId::sema_conv_deleted_ctor, {
                let (a, b) = self.ty_diff(src, target);
                vec![a, b]
            });
            err.notes = self.deleted_function_notes(f, 0);
            return Err(err);
        }
        // clang's `PerformImplicitObjectArgumentInitialization`
        // materializes a prvalue object as an lvalue unless the function
        // is `&&`-qualified.
        // An explicit object parameter is initialized by the call.
        let e = if self.ast.exprs.get(e).value_category() == ValueCategory::PRValue
            && !self.has_explicit_object(f)
        {
            let (_, rq) = self.method_object_quals(f);
            self.materialize_temporary(e, src, rq != kiln_ast::types::RefQual::RValue)
        } else {
            e
        };
        let shadow = (found != f).then_some(found);
        let mem = self.member_of_object(e, src, class, false, f, shadow, None, loc);
        if self.is_err_expr(mem) {
            return Ok(mem);
        }
        let Some(call) = self.try_member_call(mem, &[], &mut [], loc, loc) else {
            return Ok(self.recover_err(&[mem], loc));
        };
        if self.is_err_expr(call) {
            return Ok(call);
        }
        let n = *self.ast.exprs.get(call);
        // [basic.lval], [class.abstract]/3: the result of a function that
        // returns an abstract class is a prvalue of it, so the conversion
        // is ill-formed whatever it initializes (clang's
        // `checkAbstractType` after a user-defined conversion). It is no
        // operand of `decltype` itself, so nothing is exempt. A function
        // that returns a reference creates no object.
        if n.value_category() == ValueCategory::PRValue
            && self.require_non_abstract_alloc(at, n.ty())
        {
            return Ok(self.recover_err(&[call], loc));
        }
        let cast = conv::raw_cast(
            self,
            CastKind::UserDefinedConversion,
            call,
            n.ty(),
            n.value_category(),
            None,
        );
        if self.records_written_refs() {
            self.note_token_less_conv_fn(cast, f, found);
        }
        Ok(cast)
    }

    /// The declared result type of conversion function `f` (`T` of
    /// `operator T`).
    pub(crate) fn conversion_result_type(&self, f: kiln_ast::DeclId) -> QualType {
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.ast.types.proto(fty).map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret)
    }

    /// Whether conversion function (template) `f` is a candidate for
    /// binding a non-const lvalue reference ([over.match.ref]/1.1):
    /// declared to yield an lvalue reference, and not explicit unless
    /// `opts` allows it (clang `TryRefInitWithConversionFunction`).
    pub(crate) fn lvalue_ref_conversion_candidate(
        &self,
        f: kiln_ast::DeclId,
        opts: IcsOptions,
    ) -> bool {
        let f = if self.kind_of(f) == kiln_ast::decl::DeclKind::FunctionTemplate {
            match self.templated_function(f) {
                Some(p) => p,
                None => return false,
            }
        } else {
            f
        };
        let ret = self.conversion_result_type(f);
        matches!(self.ast.types.canonical_view(ret), TypeView::LValueRef(_))
            && (opts.contains(IcsOptions::ALLOW_EXPLICIT) || !self.fn_spec(f).is_explicit())
    }

    /// Whether a non-const lvalue reference binding from class type `ty`
    /// has conversion function candidates (clang reports their failure
    /// as "no viable conversion" rather than a temporary binding).
    pub(crate) fn has_lvalue_ref_conversion_candidates(
        &mut self,
        ty: QualType,
        opts: IcsOptions,
    ) -> bool {
        if !self.require_complete_silent(ty, Loc::INVALID) {
            return false;
        }
        self.conversion_functions_all(ty)
            .into_iter()
            .any(|(_, f)| self.lvalue_ref_conversion_candidate(f, opts))
    }

    /// clang's ambiguity error for converting `a` to `to`, with a note
    /// per ambiguous candidate.
    pub(crate) fn ambiguous_conversion(
        &mut self,
        a: &ArgInfo,
        to: QualType,
        opts: IcsOptions,
    ) -> ConvError {
        let mut err = if self.ast.types.is_reference(to) {
            ConvError::new(
                DiagId::sema_ref_init_ambiguous,
                vec![self.ty_arg(to), self.ty_arg(a.ty)],
            )
        } else {
            ConvError::new(DiagId::sema_ovl_ambiguous_conversion, {
                let (f, t) = self.ty_diff(a.ty, to);
                vec![f, t]
            })
        };
        err.notes = self.udc_notes_of(a, to, opts, true);
        err
    }

    /// The candidate notes of a failed user-defined conversion of `e` to
    /// `to` in context `ctx` (clang's "no viable conversion" notes):
    /// empty when neither type is a class.
    pub(crate) fn udc_failure_notes(&mut self, e: ExprId, to: QualType, ctx: ConvCtx) -> Vec<Diag> {
        self.udc_failure_notes_with(e, to, udc_options(ctx))
    }

    /// [`Sema::udc_failure_notes`] with the conversion's options `opts`.
    pub(crate) fn udc_failure_notes_with(
        &mut self,
        e: ExprId,
        to: QualType,
        opts: IcsOptions,
    ) -> Vec<Diag> {
        let a = self.arg_info(e);
        self.udc_notes_of(&a, to, opts, false)
    }

    /// The notes of a failed cast's user-defined conversion of `a` to
    /// `to` (explicit functions are candidates): with `viable_only` the
    /// viable candidates (ambiguous or deleted best), else every one.
    pub(crate) fn udc_cast_notes(
        &mut self,
        a: &ArgInfo,
        to: QualType,
        viable_only: bool,
    ) -> Vec<Diag> {
        let Some(mut set) = self.udc_set(a, to, IcsOptions::ALLOW_EXPLICIT) else {
            return Vec::new();
        };
        let _ = self.best_viable(&mut set);
        let notes = if viable_only {
            let mut order: Vec<u32> = (0..u32::try_from(set.cands.len()).unwrap_or(u32::MAX))
                .filter(|&c| set.cand(c).viable)
                .collect();
            order.sort_by_key(|&c| self.ast.decls.get(set.cand(c).func()).loc());
            order.into_iter().map(|c| self.ovl_note(&set, c)).collect()
        } else {
            self.ovl_notes(&set, false)
        };
        self.end_set(set);
        notes
    }

    pub(crate) fn udc_notes_of(
        &mut self,
        a: &ArgInfo,
        to: QualType,
        opts: IcsOptions,
        ambiguous: bool,
    ) -> Vec<Diag> {
        let Some(mut set) = self.udc_set(a, to, opts) else { return Vec::new() };
        let _ = self.best_viable(&mut set);
        let notes = self.ovl_notes(&set, ambiguous);
        self.end_set(set);
        notes
    }

    /// The candidate set a user-defined conversion of `a` to `to`
    /// resolves (the one [`Sema::try_implicit_conversion`] decided by),
    /// for its notes; `None` when there is none.
    fn udc_set(
        &mut self,
        a: &ArgInfo,
        to: QualType,
        opts: IcsOptions,
    ) -> Option<OverloadCandidateSet> {
        let class_src = self.ast.types.as_record(a.ty).is_some()
            && self.require_complete_silent(a.ty, Loc::INVALID);
        let (lref, referee) = match self.ast.types.canonical_view(to) {
            TypeView::LValueRef(p) => (Some(true), p),
            TypeView::RValueRef(p) => (Some(false), p),
            _ => (None, to),
        };
        // [over.match.ref]/1.1: explicit conversion functions, also for
        // a non-class temporary (as `ref_ics`).
        let ref_opts = if lref.is_some() && opts.contains(IcsOptions::EXPLICIT_REF_CONV) {
            opts.with(IcsOptions::ALLOW_EXPLICIT)
        } else {
            opts
        };
        if let Some(lref) = lref {
            let opts = ref_opts;
            let q1 = self.ast.types.effective_quals(referee);
            let plain = lref && (!q1.is_const() || q1.is_volatile());
            if class_src {
                for lvalue in [true, false] {
                    if (lvalue && !lref) || (!lvalue && plain) {
                        continue;
                    }
                    let mut set = self.begin_set(SetKind::ConvToRef { lvalue }, Loc::INVALID);
                    set.target = to;
                    set.args.push(*a);
                    for (found, f) in self.conversion_functions_all(a.ty) {
                        if plain && !self.lvalue_ref_conversion_candidate(f, opts) {
                            continue;
                        }
                        self.add_conversion_candidate(&mut set, f, found, to, opts);
                    }
                    self.order_conversion_templates(&mut set);
                    // clang `FK_ReferenceInitOverloadFailed`: a non-const
                    // lvalue reference keeps the failed set for its notes.
                    if set.viable().next().is_some() || (plain && !set.cands.is_empty()) {
                        return Some(set);
                    }
                    self.end_set(set);
                }
            }
            if plain {
                return None;
            }
        }
        let target = if lref.is_some() { conv::strip_cv(self, referee) } else { to };
        let class_dst = self.ast.types.as_record(target).is_some();
        if !class_src && !class_dst {
            return None;
        }
        let kind = if class_dst { SetKind::CopyInit } else { SetKind::ConvToNonClass };
        let opts = if class_dst { opts } else { ref_opts };
        let mut set = self.begin_set(kind, Loc::INVALID);
        let enable_if_loc = a.expr.map_or(Loc::INVALID, |e| self.begin_loc(e));
        set.target = target;
        self.with_enable_if_loc(enable_if_loc, |s| {
            s.build_conversion_set(&mut set, a, target, opts);
        });
        self.order_template_candidates(&mut set);
        Some(set)
    }
}

fn no_conversion(s: &mut Sema<'_, '_>, e: ExprId, to: QualType) -> ConvError {
    let (fa, ta) = s.ty_diff(s.ety(e), to);
    ConvError::new(DiagId::sema_no_viable_conversion, vec![fa, ta])
}
