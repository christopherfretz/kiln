//! Construction of class objects from expressions ([dcl.init.general]/16.6,
//! [class.copy.ctor]; spec/sema-class.md §5.2 and §5.6): copy and move
//! construction from a glvalue or prvalue of the same or a derived class.
//!
//! The constructor is chosen by overload resolution among the class's
//! constructors ([`Sema::select_special`], clang `LookupSpecialMember`).

use kiln_ast::expr::{CastKind, ConstructInfo, ConstructionKind, ValueCategory};
use kiln_ast::types::Quals;
use kiln_ast::{ExprId, QualType};
use kiln_source::Loc;

use super::ctor_select::InitStyle;
use super::special::{CtorCall, DeletedAs, DiagSites, InitEntity, Selected, SpecialKind};
use crate::Sema;
use crate::conv::{self, ConvCtx};

/// How a constructor call by [`Sema::construct_class`] is built and
/// diagnosed.
#[derive(Clone, Debug)]
pub(crate) struct ConstructSite {
    /// The `CXXConstructExpr`'s location (the variable's name, the
    /// type of `T(a, b)`, the argument of a conversion).
    pub loc: Loc,
    /// A `CXXTemporaryObjectExpr` ending here (`T(a, b)`, `T{...}`).
    pub temp_end: Option<Loc>,
    /// The `)` of a parenthesized initializer (the end of a
    /// `CXXParenListInitExpr`).
    pub rparen: Option<Loc>,
    /// The end of a parenthesized aggregate initialization (P0960) when
    /// it is neither `rparen` nor `temp_end`: the `)` of `S(x)` and
    /// `static_cast<S>(x)`, where clang's default member initializers
    /// take their source location (WP-160).
    pub agg_end: Option<Loc>,
    /// Where the access and deletion errors go, and their form.
    pub sites: DiagSites,
}

impl ConstructSite {
    /// The construction site of a variable (or other entity) at `at`:
    /// clang reports the access and deletion errors there.
    pub(crate) fn at(at: Loc) -> Self {
        ConstructSite {
            loc: at,
            temp_end: None,
            rparen: None,
            agg_end: None,
            sites: DiagSites { access: at, deleted: at, deleted_as: DeletedAs::Call },
        }
    }
}

impl Sema<'_, '_> {
    /// The initialization of an object of class type `to` from `e`, of
    /// the same class or a class derived from it ([dcl.init.general]/16.6:
    /// the constructors are considered; a prvalue of the same class
    /// initializes the object directly, /16.6.1). `None` when `e` is not
    /// of such a class. Errors are emitted here: a deleted constructor at
    /// `entity_at` for a variable (in the form `deleted_as`), an
    /// inaccessible one at the initializer of a copy-initialization and at
    /// `entity_at` for a direct-initialization; the result is then a
    /// recovery expression.
    pub(crate) fn construct_from_class(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        entity_at: Loc,
        deleted_as: DeletedAs,
    ) -> Option<ExprId> {
        self.construct_from_class_in(e, to, ctx, entity_at, deleted_as, None)
    }

    /// As [`Sema::construct_from_class`], for the parenthesized
    /// initializer `T x(e)` closed by `rparen`: the construction keeps its
    /// `)` so instantiation redoes it as written (without it, the
    /// pattern's `CXXConstructExpr` reads as a default-initialization).
    pub(crate) fn construct_from_class_in(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        entity_at: Loc,
        deleted_as: DeletedAs,
        rparen: Option<Loc>,
    ) -> Option<ExprId> {
        let target = self.ast.types.as_record(to)?;
        let source = self.ast.types.as_record(self.ety(e))?;
        self.instantiate_for_init(target, entity_at);
        self.instantiate_for_init(source, self.begin_loc(e));
        let class = self.ast.definition(target)?;
        // The class itself, complete; or a derived class
        // ([dcl.init.general]/16.6.2.1; clang `IsDerivedFrom` at the
        // initializer, so a derived class still being defined takes the
        // constructors too).
        let src = if conv::bases::same_class(self, source, class) {
            conv::bases::complete_class(self, source)?
        } else if self.derived_from_at(self.ety(e), to, self.begin_loc(e)) {
            self.ast.definition(source)?
        } else {
            return None;
        };
        let vk = self.ast.exprs.get(e).value_category();
        if vk == ValueCategory::PRValue && conv::bases::same_class(self, src, class) {
            // Not into a base subobject or a delegating constructor's
            // object (clang `TryConstructorInitialization`, per CWG2403:
            // a base may overlap other members): the object is
            // move-constructed from the materialized prvalue.
            let base_or_delegating = matches!(
                self.ctor_entity,
                Some((InitEntity::Base { .. }, _) | (_, ConstructionKind::Delegating))
            );
            if !base_or_delegating {
                // Before C++17 the object is copy- or move-constructed
                // from the temporary, a copy that may be elided
                // ([class.copy.elision]/1.3 in C++14): the constructor
                // must still be usable (clang `CXXConstructExpr` marked
                // elidable), and the copy is built; codegen and the Oven
                // elide it (`Ast::elidable_copy_source`) unless
                // `-fno-elide-constructors`.
                return Some(
                    self.check_elided_ctor(e, to, ctx, entity_at, deleted_as).unwrap_or(e),
                );
            }
        }
        let k =
            if vk == ValueCategory::LValue { SpecialKind::CopyCtor } else { SpecialKind::MoveCtor };
        let at = self.begin_loc(e);
        let (variable, direct) = match ctx {
            ConvCtx::Initialization => (true, false),
            ConvCtx::DirectInitialization
            | ConvCtx::Cast
            | ConvCtx::CStyleCast
            | ConvCtx::Condition => (true, true),
            _ => (false, false),
        };
        let sites = DiagSites {
            access: if direct { entity_at } else { at },
            deleted: if variable { entity_at } else { at },
            deleted_as,
        };
        let (entity, ck) = self.take_ctor_entity();
        // [dcl.init.general]/16.6.2.1: the constructors are candidates
        // for the source itself (a constructor template may beat the
        // copy constructor for a derived-class source), and a failure
        // lists them.
        let style = if direct { InitStyle::Direct } else { InitStyle::Copy };
        let collecting = self.push_attempt_collector();
        let sel = self.resolve_ctor_at(class, std::slice::from_ref(&e), style, sites.deleted);
        let loc = if direct { entity_at } else { at };
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let call = CtorCall {
            info: ConstructInfo { kind: ck, ..ConstructInfo::COMPLETE },
            rparen,
            ..CtorCall::new(std::slice::from_ref(&e))
        };
        let built = self.use_ctor(sel, to, class, k, call, loc, entity, sites);
        if variable {
            self.finish_selected_ctor_attempts(sel, built, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
        let Some(c) = built else {
            return Some(self.recover(to, &[e], at));
        };
        // [class.abstract]/3: a by-value parameter or a returned object of
        // an abstract class (of a specialization deduced from the argument,
        // of a deduced return type; clang's `checkAbstractType` at the
        // argument or operand).
        if matches!(ctx, ConvCtx::Argument | ConvCtx::Return)
            && self.require_non_abstract_alloc(at, to)
        {
            return Some(self.recover(to, &[c], at));
        }
        // A by-value argument is a temporary destroyed at the end of the
        // full-expression ([expr.call]/7, the Itanium ABI's caller-side
        // destruction).
        Some(if ctx == ConvCtx::Argument { self.maybe_bind_temporary(c) } else { c })
    }

    /// The initialization of an object of class type `ty` by a
    /// constructor called with `args` ([dcl.init.general]/16.6.2,
    /// [dcl.init.list]/3.7; spec/sema-class.md §5.2). `None` when `ty` is
    /// not a complete class (the caller diagnoses). Errors are emitted
    /// here and give a recovery expression.
    pub(crate) fn construct_class(
        &mut self,
        ty: QualType,
        args: &[ExprId],
        style: InitStyle,
        site: ConstructSite,
    ) -> Option<ExprId> {
        let target = self.ast.types.as_record(ty)?;
        self.instantiate_for_init(target, site.loc);
        let class = self.ast.definition(target)?;
        let class = conv::bases::complete_class(self, class)?;
        let (entity, ck) = self.take_ctor_entity();
        let diag_ty = self.ctor_diag_ty.take();
        let loc = site.loc;
        // [over.match.list]/1.1 (phase 1) was done by the caller
        // (`init_list_ctor_init`); this is phase 2.
        let actual = matches!(
            (entity, ck),
            (InitEntity::Base { .. }, _) | (_, ConstructionKind::Delegating)
        );
        let collecting = self.push_attempt_collector();
        let sel = self.resolve_ctor_ex_at(class, args, style, actual, site.sites.deleted);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if sel == Selected::Missing
            && style == InitStyle::Direct
            && !args.is_empty()
            && self.std >= kiln_lex::Std::Cxx20
            && self.is_aggregate(ty)
        {
            // [dcl.init.general]/16.6.2.2 (C++20, P0960): no constructor
            // is viable, so the aggregate is initialized from the
            // parenthesized list.
            self.propagate_selection_attempts(attempts);
            let rparen = site.rparen.or(site.temp_end).or(site.agg_end).unwrap_or(loc);
            if !matches!(site.sites.deleted_as, DeletedAs::Cast(..)) || args.len() != 1 {
                return Some(self.paren_aggregate_init(ty, args, loc, rparen));
            }
            // A cast `T(x)`, `(T)x`, `static_cast<T>(x)`: a failed
            // aggregate initialization (a fallback after the
            // constructors) is reported as the constructor overload
            // failure (clang `tryDiagnoseOverloadedCast`,
            // `FK_ParenthesizedListInitFailed`), its own errors dropped
            // and, being verify-only, its side effects never made.
            let failed = self.ovl.failed.take();
            let ok = self.verify_paren_aggregate_init(ty, args, loc, rparen);
            if let Some(old) = std::mem::replace(&mut self.ovl.failed, failed) {
                self.end_set(old);
            }
            if ok {
                if let Some(set) = self.ovl.failed.take() {
                    self.end_set(set);
                }
                return Some(self.paren_aggregate_init(ty, args, loc, rparen));
            }
            // Fall through to `use_ctor` to report the constructor failure
            // (attempts already attached above).
            let call = CtorCall {
                info: ConstructInfo { kind: ck, list: style.is_list(), ..ConstructInfo::COMPLETE },
                value_init: style.is_list() && args.is_empty(),
                temp_end: site.temp_end,
                rparen: site.rparen,
                narrowing: style.is_list(),
                reject_explicit: style == InitStyle::CopyList,
                direct: matches!(style, InitStyle::Direct | InitStyle::DirectList),
                udc: style == InitStyle::Copy,
                ..CtorCall::new(args)
            };
            let k = if args.is_empty() { SpecialKind::DefaultCtor } else { SpecialKind::CopyCtor };
            self.ctor_diag_ty = diag_ty;
            let built = self.use_ctor(sel, ty, class, k, call, loc, entity, site.sites);
            return Some(built.unwrap_or_else(|| self.recover(ty, args, loc)));
        }
        if let Selected::Found(f) | Selected::Deleted(f) = sel
            && let [arg] = args
            && self.kind_of(f) == kiln_ast::decl::DeclKind::CXXConversion
        {
            // CWG2327: the conversion function initializes the object.
            let res = self.call_conversion_function(*arg, f, f, site.sites.access);
            if !attempts.is_unused() {
                if let Some(perf) = self.udc_performer_of_expr(res, *arg) {
                    self.attach_selection_attempts_held(perf, attempts);
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
            return Some(res);
        }
        let call = CtorCall {
            info: ConstructInfo { kind: ck, list: style.is_list(), ..ConstructInfo::COMPLETE },
            value_init: style.is_list() && args.is_empty(),
            temp_end: site.temp_end,
            rparen: site.rparen,
            narrowing: style.is_list(),
            reject_explicit: style == InitStyle::CopyList,
            direct: matches!(style, InitStyle::Direct | InitStyle::DirectList),
            udc: style == InitStyle::Copy,
            ..CtorCall::new(args)
        };
        let k = if args.is_empty() { SpecialKind::DefaultCtor } else { SpecialKind::CopyCtor };
        self.ctor_diag_ty = diag_ty;
        let built = self.use_ctor(sel, ty, class, k, call, loc, entity, site.sites);
        if matches!(style, InitStyle::Direct | InitStyle::DirectList) {
            self.finish_selected_ctor_attempts(sel, built, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
        Some(built.unwrap_or_else(|| self.recover(ty, args, loc)))
    }

    /// The copy or move constructor call (C++98 to C++14) that
    /// copy-initializing a `to` object from prvalue `e` of the same class
    /// makes, a copy that may be elided ([class.copy.elision]/1.3 in
    /// C++14): resolved, checked and diagnosed as a construction, and
    /// built over the materialized `e` (spec/sema-class.md §5.5). `None`
    /// from C++17 on (guaranteed elision), for a dependent `e`, and when
    /// the constructor is not usable (diagnosed).
    pub(crate) fn check_elided_ctor(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        entity_at: Loc,
        deleted_as: DeletedAs,
    ) -> Option<ExprId> {
        let second_step = std::mem::take(&mut self.temp_copy_second_step);
        // Also in an unevaluated operand (clang builds the elidable
        // `CXXConstructExpr` there too): its access and deletion are
        // checked, and `noexcept` sees it.
        if self.std >= kiln_lex::Std::Cxx17 || self.expr_is_type_dependent(e) {
            return None;
        }
        let class = self.ast.types.as_record(to).and_then(|r| self.ast.definition(r))?;
        let at = self.begin_loc(e);
        let (variable, direct) = match ctx {
            ConvCtx::Initialization => (true, false),
            ConvCtx::DirectInitialization
            | ConvCtx::Cast
            | ConvCtx::CStyleCast
            | ConvCtx::Condition => (true, true),
            _ => (false, false),
        };
        let sites = DiagSites {
            access: if direct { entity_at } else { at },
            deleted: if variable { entity_at } else { at },
            deleted_as,
        };
        let entity = self.ctor_entity.map_or(InitEntity::Var, |(x, _)| x);
        // The second step of a copy-initialization by user-defined
        // conversion direct-initializes ([dcl.init]/17.6.3 in C++14):
        // an explicit copy constructor is a candidate.
        let style = if direct || second_step { InitStyle::Direct } else { InitStyle::Copy };
        let collecting = self.push_attempt_collector();
        let sel = self.resolve_ctor_opts_at(
            class,
            std::slice::from_ref(&e),
            style,
            false,
            second_step,
            sites.deleted,
        );
        let loc = if direct { entity_at } else { at };
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let temp_copy = second_step.then_some(match ctx {
            ConvCtx::Argument => 1,
            ConvCtx::Return => 3,
            _ => 0,
        });
        let call = CtorCall { temp_copy, ..CtorCall::new(std::slice::from_ref(&e)) };
        if let Selected::Found(c) | Selected::Deleted(c) = sel {
            let _ = self.elided_ctors.insert(e, c);
        }
        // A parameter's copy is a bound temporary, as a built one is
        // (clang `shouldBindAsTemporary`): the caller destroys it.
        let built = self.use_ctor(sel, to, class, SpecialKind::MoveCtor, call, loc, entity, sites);
        if variable {
            self.finish_selected_ctor_attempts(sel, built, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
        let c = built?;
        // [class.abstract]/3: before C++17 the call's result is copied into
        // the parameter or returned object, as in `construct_from_class_in`.
        if matches!(ctx, ConvCtx::Argument | ConvCtx::Return)
            && self.require_non_abstract_alloc(at, to)
        {
            return Some(self.recover(to, &[c], at));
        }
        Some(if ctx == ConvCtx::Argument { self.maybe_bind_temporary(c) } else { c })
    }

    /// The entity of the outermost constructor call being built: the
    /// subobject of a mem-initializer ([`Sema::ctor_entity`]), else a
    /// complete object.
    pub(crate) fn take_ctor_entity(&mut self) -> (InitEntity, ConstructionKind) {
        self.ctor_entity.take().unwrap_or((InitEntity::Var, ConstructionKind::Complete))
    }

    /// The value-initialization of an object of class type `ty`
    /// ([dcl.init.general]/9) by its default constructor, zero-initialized
    /// first unless that is user-provided: a `CXXConstructExpr` at `loc`.
    /// An array of classes is one `CXXConstructExpr` of the array type
    /// (each element value-initialized, [dcl.init.general]/9.2), as in
    /// clang. `None` when the (element) type is not a complete class.
    pub(crate) fn value_init_class(&mut self, ty: QualType, loc: Loc) -> Option<ExprId> {
        let target = self.ast.types.as_record(self.base_element(ty))?;
        self.instantiate_for_init(target, loc);
        let class = self.ast.definition(target)?;
        let class = conv::bases::complete_class(self, class)?;
        let (entity, kind) = self.take_ctor_entity();
        let collecting = self.push_attempt_collector();
        let sel = self.resolve_ctor_at(class, &[], InitStyle::Direct, loc);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let call = CtorCall {
            value_init: true,
            info: ConstructInfo { kind, ..ConstructInfo::COMPLETE },
            ..CtorCall::new(&[])
        };
        let sites = ConstructSite::at(loc).sites;
        let built =
            self.use_ctor(sel, ty, class, SpecialKind::DefaultCtor, call, loc, entity, sites);
        self.finish_selected_ctor_attempts(sel, built, attempts);
        Some(built.unwrap_or_else(|| self.recover(ty, &[], loc)))
    }

    /// The copy-initialization of an object of class type `to` from the
    /// non-class expression `e` by a converting constructor
    /// ([dcl.init.general]/16.6.3, [over.match.copy]): the call wrapped in
    /// an implicit `ConstructorConversion`; for an argument, a
    /// temporary destroyed at the end of the full-expression. Errors are
    /// reported at `at` (the variable, or `e`). `None` when `to` is not a
    /// complete class or `e` is of class type.
    pub(crate) fn convert_to_class(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        at: Loc,
        deleted_as: DeletedAs,
    ) -> Option<ExprId> {
        if self.ast.types.as_record(self.ety(e)).is_some() {
            return None;
        }
        let copy_as = if matches!(deleted_as, DeletedAs::Return) {
            DeletedAs::Return
        } else {
            DeletedAs::Call
        };
        let x = self.construct_converted(e, to, ctx, at, deleted_as)?;
        let perf = self.udc_performer_of_expr(x, e);
        Some(
            self.with_selection_place(perf, |s| s.check_temp_copy(x, to, ctx, at, copy_as))
                .unwrap_or(x),
        )
    }

    /// Before C++17, the copy that initializes the object of a
    /// copy-initialization by user-defined conversion from the temporary
    /// `x` the conversion made ([dcl.init]/17.6.3 in C++14: "the result
    /// ... is then used to direct-initialize"): checked as an elidable
    /// copy whose argument takes no user-defined conversion, so the
    /// temporary does not bind a copy constructor's non-const reference
    /// nor reach a constructor through a second conversion (the old
    /// `auto_ptr` idiom, [over.best.ics]/4). The copy is built over `x`
    /// as clang's elidable `CXXConstructExpr`, so codegen and the Oven
    /// elide it (`Ast::elidable_copy_source`) unless
    /// `-fno-elide-constructors`; `None` when nothing is built (C++17,
    /// another context, or the copy is not usable: diagnosed).
    pub(crate) fn check_temp_copy(
        &mut self,
        x: ExprId,
        to: QualType,
        ctx: ConvCtx,
        at: Loc,
        deleted_as: DeletedAs,
    ) -> Option<ExprId> {
        if self.std >= kiln_lex::Std::Cxx17
            || self.is_err_expr(x)
            || !matches!(ctx, ConvCtx::Return | ConvCtx::Argument | ConvCtx::Initialization)
        {
            return None;
        }
        // The temporary a converting constructor makes is of the
        // cv-unqualified destination type ([dcl.init]/17.6.3 in C++14: "a
        // temporary of the cv-unqualified version of the destination
        // type"), so `const T t = u;` copies a `T` prvalue (the move
        // constructor, not a `const T&&` template or a deleted copy
        // constructor). `x` is built at `to` (clang's `NoOp` to `const T`
        // folded in): the copy is checked from a `T` view of it, and
        // reported as a copy of a `T`, as clang does.
        let ty = self.ety(x);
        let unq = conv::strip_cv(self, ty);
        let arg = if unq == ty {
            x
        } else {
            conv::raw_cast(self, CastKind::NoOp, x, unq, ValueCategory::PRValue, None)
        };
        self.temp_copy_second_step = true;
        let to = conv::strip_cv(self, to);
        let copy = self.check_elided_ctor(arg, to, ctx, at, deleted_as);
        self.temp_copy_second_step = false;
        // The copy's constructor stays recorded on `x` (`noexcept`).
        if arg != x
            && let Some(c) = self.elided_ctors.remove(&arg)
        {
            let _ = self.elided_ctors.insert(x, c);
        }
        copy.filter(|&c| !self.is_err_expr(c))
    }

    /// [`Sema::convert_to_class`] for any source `e` (a class source of
    /// an unrelated class, when the user-defined conversion chose a
    /// converting constructor: [over.match.copy]/1.1).
    pub(crate) fn construct_converted(
        &mut self,
        e: ExprId,
        to: QualType,
        ctx: ConvCtx,
        at: Loc,
        deleted_as: DeletedAs,
    ) -> Option<ExprId> {
        let deleted_as = match deleted_as {
            DeletedAs::Param(n) => DeletedAs::Conversion(Some(n)),
            DeletedAs::Call if ctx == ConvCtx::Return => DeletedAs::Return,
            DeletedAs::Call => DeletedAs::Conversion(None),
            x => x,
        };
        let begin = self.begin_loc(e);
        let site = ConstructSite {
            loc: begin,
            temp_end: None,
            rparen: None,
            agg_end: None,
            sites: DiagSites { access: at, deleted: at, deleted_as },
        };
        let collecting = self.push_attempt_collector();
        let c = self.construct_class(to, &[e], InitStyle::Copy, site);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let Some(c) = c else {
            if !attempts.is_unused() {
                self.propagate_selection_attempts(attempts);
            }
            return None;
        };
        if self.is_err_expr(c) {
            if !attempts.is_unused() {
                self.propagate_selection_attempts(attempts);
            }
            return Some(c);
        }
        // [class.abstract]/3: a by-value parameter the constructor
        // initializes is an object of an abstract class.
        if ctx == ConvCtx::Argument && self.require_non_abstract_alloc(at, to) {
            if !attempts.is_unused() {
                self.propagate_selection_attempts(attempts);
            }
            return Some(self.recover(to, &[c], begin));
        }
        let x = conv::raw_cast(
            self,
            CastKind::ConstructorConversion,
            c,
            to,
            ValueCategory::PRValue,
            None,
        );
        let tl_id = if self.records_written_refs() {
            self.note_token_less_converting_ctor(x, c)
        } else {
            None
        };
        if !attempts.is_unused() {
            if let Some(id) = tl_id {
                let head = self.ast.exprs.get(x).loc();
                self.attach_selection_attempts_held(
                    crate::performer::Performer::conversion(id, head),
                    attempts,
                );
            } else {
                self.propagate_selection_attempts(attempts);
            }
        }
        if ctx == ConvCtx::Argument {
            return Some(self.maybe_bind_temporary(x));
        }
        // The object created for a variable, member or element outlasts
        // the full-expression, but its destructor is checked here (clang
        // `SK_UserConversion`, `shouldDestroyEntity`; WP-227).
        if self.converted_entity_destroyed(ctx) && self.check_element_dtor(to, begin) {
            return Some(self.recover(to, &[], begin));
        }
        Some(x)
    }

    /// `T()` for a class `T` ([expr.type.conv]/2, [dcl.init.general]/9):
    /// a value-initialized temporary, a `CXXTemporaryObjectExpr` calling
    /// the default constructor, zero-initialized first unless that
    /// constructor is user-provided (or deleted). `loc` is the type,
    /// `rparen` the `)`. `None` when `ty` is not a complete class.
    pub(crate) fn value_init_class_temporary(
        &mut self,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
    ) -> Option<ExprId> {
        let target = self.ast.types.as_record(ty)?;
        self.instantiate_for_init(target, loc);
        let class = self.ast.definition(target)?;
        let class = conv::bases::complete_class(self, class)?;
        let k = SpecialKind::DefaultCtor;
        let collecting = self.push_attempt_collector();
        let sel = self.select_special(class, k, Quals::NONE, Quals::NONE);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let call = CtorCall { value_init: true, temp_end: Some(rparen), ..CtorCall::new(&[]) };
        let sites = ConstructSite::at(loc).sites;
        let built = self.use_ctor(sel, ty, class, k, call, loc, InitEntity::Var, sites);
        self.finish_selected_ctor_attempts(sel, built, attempts);
        let Some(e) = built else {
            return Some(self.recover(ty, &[], loc));
        };
        Some(self.maybe_bind_temporary(e))
    }
}
