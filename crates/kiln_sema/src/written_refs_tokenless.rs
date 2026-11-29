//! Token-less selections in the written-reference table (spec/ast.md §18.15,
//! WP-3706): compiler-initiated lookups and calls that have no written token
//! of their own (range-for iterator operations, structured bindings, implicit
//! conversions, `new`/`delete` allocators and destructors, coroutine awaiter
//! and promise hooks, and defaulted comparison bodies).
//!
//! Every entry point is guarded at the call site by `self.records_written_refs()`
//! (one branch when recording is off; zero allocations).

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind};
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::written_refs::{
    AdlSet, AdlSetId, REF_REVERSED, REF_REWRITTEN, RefLookup, TokenLessCause, TokenLessRole,
    TokenLessSelection,
};
use kiln_ast::{DeclId, ExprId, StmtId};
use kiln_source::Loc;

use crate::Sema;
use crate::overload::Rewrite;

/// True for implicit cast kinds that perform a value or type conversion
/// ([conv.prom], [conv.integral], [conv.fpprom], [conv.double], [conv.fpint],
/// [conv.bool], [conv.ptr], [conv.mem], derived-to-base, complex/vector/atomic
/// conversions), excluding lvalue-to-rvalue, no-op qualification, decays,
/// discard-to-void, and user-defined/constructor casts (which have their own
/// roles).
#[inline]
pub(crate) fn is_builtin_conversion_cast(ck: CastKind) -> bool {
    !matches!(
        ck,
        CastKind::Dependent
            | CastKind::NoOp
            | CastKind::LValueToRValue
            | CastKind::ArrayToPointerDecay
            | CastKind::FunctionToPointerDecay
            | CastKind::BuiltinFnToFnPtr
            | CastKind::ToVoid
            | CastKind::UserDefinedConversion
            | CastKind::ConstructorConversion
    )
}

enum TokenLessSpec {
    Skip,
    Pattern,
    Spec(DeclId),
}

impl Sema<'_, '_> {
    /// Resolves the specialization key for a token-less selection row.
    /// Returns:
    /// - `TokenLessSpec::Pattern`: top-level / template pattern (not inside
    ///   an instantiation).
    /// - `TokenLessSpec::Skip`: inside an instantiation, either suppressed
    ///   (not a real instantiation, §18.9.2) or already recorded in the
    ///   pattern at `(loc, role, index)` (§18.15.3).
    /// - `TokenLessSpec::Spec(spec)`: per-specialization row keyed by `spec`.
    fn token_less_spec(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        override_spec: Option<DeclId>,
    ) -> TokenLessSpec {
        if let Some(s) = override_spec {
            return TokenLessSpec::Spec(s);
        }
        let non_transparent = self.inst.stack.frames.iter().any(|f| {
            !matches!(
                f.kind,
                crate::templ::stack::FrameKind::BindingInit
                    | crate::templ::stack::FrameKind::LambdaSubstitution
            )
        });
        if !non_transparent && self.ast.written_refs.spec_key().is_none() {
            return TokenLessSpec::Pattern;
        }
        let Some(spec) = self.written_spec_key() else {
            return TokenLessSpec::Skip;
        };
        if self.ast.written_refs.has_pattern_token_less(loc, role, index) {
            return TokenLessSpec::Skip;
        }
        TokenLessSpec::Spec(spec)
    }

    /// Interns an `AdlSet` from `adl_associated_set` over `args` at `loc`.
    fn token_less_adl_set(&mut self, args: &[ExprId], loc: Loc) -> AdlSetId {
        let a = self.adl_associated_set(args, loc);
        self.ast.written_refs.intern_adl(AdlSet::new(&a.namespaces, &a.classes, &a.enums))
    }

    /// Pushes one token-less selection row after applying template/pattern
    /// deduplication rules.
    #[allow(clippy::too_many_arguments, reason = "fields of one TokenLessSelection row")]
    pub(crate) fn push_token_less_row(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        how: RefLookup,
        udir: Option<DeclId>,
        adl: Option<AdlSetId>,
        flags: u8,
        override_spec: Option<DeclId>,
    ) {
        if !loc.is_valid() {
            return;
        }
        let spec = match self.token_less_spec(loc, role, index, override_spec) {
            TokenLessSpec::Skip => return,
            TokenLessSpec::Pattern => None,
            TokenLessSpec::Spec(s) => Some(s),
        };
        let entity = entity.map(|d| self.ast.first(d));
        let found = found.filter(|&f| Some(self.ast.first(f)) != entity);
        let _ = self.ast.written_refs.push_token_less(TokenLessSelection {
            cause,
            loc,
            spec,
            entity,
            found,
            udir,
            adl,
            index,
            role,
            how,
            flags,
        });
    }

    /// Computes `(how, udir, adl)` for a non-member operator `dn` selected as
    /// `(entity, found)` over unconverted operands `args` at `loc`, with
    /// `ord_fns` the ordinary lookup candidates (or `None` to query
    /// `lookup_operator_name_provenance` from the current scopes).
    #[allow(clippy::too_many_arguments, reason = "operator provenance inputs")]
    fn token_less_nonmember_oper_prov(
        &mut self,
        dn: DeclName,
        entity: DeclId,
        found: Option<DeclId>,
        args: &[ExprId],
        loc: Loc,
        adl_only: bool,
        ord_override: Option<&[(DeclId, DeclId)]>,
    ) -> (RefLookup, Option<DeclId>, Option<AdlSetId>) {
        if self.is_c() {
            return (RefLookup::Unqualified, None, None);
        }
        let mut prov_walk = None;
        let mut fns: Vec<(DeclId, DeclId)> = if adl_only {
            Vec::new()
        } else if let Some(ov) = ord_override {
            if self.any_using_directive() {
                prov_walk = Some(self.lookup_operator_name_provenance(dn));
            }
            ov.to_vec()
        } else {
            let (f, p) = self.lookup_operator_name_provenance(dn);
            let list: Vec<(DeclId, DeclId)> =
                f.decls.iter().copied().zip(f.found.iter().copied()).collect();
            prov_walk = Some((f, p));
            list
        };
        let Some(facts) = self.adl_lookup_explained(dn, args, loc, &mut fns, true) else {
            let how = if adl_only { RefLookup::Adl } else { RefLookup::Unqualified };
            return (how, None, None);
        };
        let Some((refined, set)) = self.written_call_lookup(Some(entity), found, &facts) else {
            let how = if adl_only { RefLookup::Adl } else { RefLookup::Unqualified };
            return (how, None, None);
        };
        let adl_id = Some(self.ast.written_refs.intern_adl(set));
        let how = if adl_only { RefLookup::Adl } else { refined.unwrap_or(RefLookup::Unqualified) };
        let udir = if matches!(how, RefLookup::Unqualified | RefLookup::Both)
            && self.any_using_directive()
        {
            let target = self.ast.first(self.ast.strip_shadow(found.unwrap_or(entity)));
            if self.in_namespace_scope(target) {
                prov_walk.as_ref().and_then(|(f, p)| {
                    if f.decls.iter().any(|&d| self.ast.first(self.ast.strip_shadow(d)) == target) {
                        self.written_udir_of(target, dn, p)
                    } else {
                        None
                    }
                })
            } else {
                None
            }
        } else {
            None
        };
        (how, udir, adl_id)
    }

    /// Records a resolved `CXXOperatorCallExpr` `call` for `cause`/`role`.
    #[allow(
        clippy::too_many_arguments,
        reason = "token-less row fields plus call expr and ADL override"
    )]
    fn record_token_less_oper_call(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        call: ExprId,
        flags: u8,
        adl_override: Option<&[ExprId]>,
    ) {
        let n = *self.ast.exprs.get(call);
        if n.is_type_dependent() {
            return;
        }
        let Some((d, found)) = self.written_callee(self.ast.exprs.callee(call)) else {
            return;
        };
        if matches!(self.kind_of(d), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            self.push_token_less_row(
                cause,
                loc,
                role,
                index,
                Some(d),
                found,
                RefLookup::Member,
                None,
                None,
                flags,
                None,
            );
            return;
        }
        let op = self.ast.exprs.operator_call_op(call);
        let dn = DeclName::operator(op);
        let owned;
        let args: &[ExprId] = if let Some(a) = adl_override {
            a
        } else {
            owned = self.written_call_unconverted_args(call);
            &owned
        };
        let adl_only = n.has(ExprFlags::ADL);
        let (how, udir, adl) =
            self.token_less_nonmember_oper_prov(dn, d, found, args, n.loc(), adl_only, None);
        self.push_token_less_row(
            cause,
            loc,
            role,
            index,
            Some(d),
            found,
            how,
            udir,
            adl,
            flags,
            None,
        );
    }

    /// Records an operator expression `e` (overloaded call, rewritten
    /// comparison, or built-in on a class/enum operand) for `cause`/`role`.
    fn record_token_less_oper_expr(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        e: ExprId,
    ) {
        let x = self.written_oper_peel(e);
        let n = *self.ast.exprs.get(x);
        if n.is_type_dependent() || self.is_err_expr(x) {
            return;
        }
        match n.kind() {
            ExprKind::CXXOperatorCallExpr => {
                self.record_token_less_oper_call(cause, loc, role, 0, x, 0, None);
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                if let Some((first, second, reversed, written)) =
                    self.written_rewritten_calls(x, n.loc())
                {
                    let flags = REF_REWRITTEN | if reversed { REF_REVERSED } else { 0 };
                    self.record_token_less_oper_call(
                        cause,
                        loc,
                        role,
                        0,
                        first,
                        flags,
                        Some(&written),
                    );
                    if let Some(c) = second {
                        self.record_token_less_oper_call(
                            cause,
                            loc,
                            role,
                            0,
                            c,
                            REF_REWRITTEN,
                            None,
                        );
                    }
                }
            }
            ExprKind::BinaryOperator => {
                let bop = self.ast.exprs.binary_op(x);
                if matches!(bop, BinaryOp::PtrMemD | BinaryOp::Assign) {
                    return;
                }
                let l = self.written_oper_unconverted(ExprId::new(n.a()));
                let r = self.written_oper_unconverted(ExprId::new(n.b()));
                if self.overloadable_operand(l) || self.overloadable_operand(r) {
                    let adl = (!self.is_c()).then(|| self.token_less_adl_set(&[l, r], n.loc()));
                    self.push_token_less_row(
                        cause,
                        loc,
                        role,
                        0,
                        None,
                        None,
                        RefLookup::Builtin,
                        None,
                        adl,
                        0,
                        None,
                    );
                }
            }
            ExprKind::UnaryOperator => {
                let uop = self.ast.exprs.unary_op(x);
                if crate::overload::oper::unary_oper(uop).is_none() {
                    return;
                }
                let o = self.written_oper_unconverted(self.ast.exprs.operand(x));
                if self.overloadable_operand(o) {
                    let adl = (!self.is_c()).then(|| self.token_less_adl_set(&[o], n.loc()));
                    self.push_token_less_row(
                        cause,
                        loc,
                        role,
                        0,
                        None,
                        None,
                        RefLookup::Builtin,
                        None,
                        adl,
                        0,
                        None,
                    );
                }
            }
            _ => {}
        }
    }

    // -- 1. Range-for (§18.15.2) ---------------------------------------------

    /// Records the token-less selections of the range-for statement `stmt`:
    /// `RangeBegin` / `RangeEnd` (member, ADL with associated set, or array
    /// built-in) and overloaded/class-enum iterator operations (`RangeNe`,
    /// `RangeInc`, `RangeDeref`).
    #[allow(clippy::too_many_arguments, reason = "the parts of one range-for head")]
    pub(crate) fn note_token_less_range_for(
        &mut self,
        stmt: StmtId,
        loc: Loc,
        colon: Loc,
        is_array: bool,
        begin_call: Option<ExprId>,
        end_call: Option<ExprId>,
        cond: Option<ExprId>,
        inc: Option<ExprId>,
        deref: Option<ExprId>,
    ) {
        let cause = TokenLessCause::Stmt(stmt);
        if is_array {
            self.push_token_less_row(
                cause,
                loc,
                TokenLessRole::RangeBegin,
                0,
                None,
                None,
                RefLookup::Builtin,
                None,
                None,
                0,
                None,
            );
            self.push_token_less_row(
                cause,
                loc,
                TokenLessRole::RangeEnd,
                0,
                None,
                None,
                RefLookup::Builtin,
                None,
                None,
                0,
                None,
            );
        } else {
            for (role, call) in
                [(TokenLessRole::RangeBegin, begin_call), (TokenLessRole::RangeEnd, end_call)]
            {
                let Some(call) = call else { continue };
                let c = self.written_oper_peel(call);
                let ck = self.ast.exprs.get(c).kind();
                if !matches!(ck, ExprKind::CallExpr | ExprKind::CXXMemberCallExpr) {
                    continue;
                }
                let Some((d, found)) = self.written_callee(self.ast.exprs.callee(c)) else {
                    continue;
                };
                if ck == ExprKind::CXXMemberCallExpr
                    || matches!(self.kind_of(d), DeclKind::CXXMethod)
                {
                    self.push_token_less_row(
                        cause,
                        loc,
                        role,
                        0,
                        Some(d),
                        found,
                        RefLookup::Member,
                        None,
                        None,
                        0,
                        None,
                    );
                } else {
                    let args: Vec<ExprId> = self
                        .ast
                        .lists
                        .iter::<ExprId>(self.ast.exprs.call_args(c))
                        .map(|a| self.written_oper_unconverted(a))
                        .collect();
                    let adl = (!self.is_c()).then(|| self.token_less_adl_set(&args, colon));
                    self.push_token_less_row(
                        cause,
                        loc,
                        role,
                        0,
                        Some(d),
                        found,
                        RefLookup::Adl,
                        None,
                        adl,
                        0,
                        None,
                    );
                }
            }
        }
        if let Some(cond) = cond {
            self.record_token_less_oper_expr(cause, loc, TokenLessRole::RangeNe, cond);
        }
        if let Some(inc) = inc {
            self.record_token_less_oper_expr(cause, loc, TokenLessRole::RangeInc, inc);
        }
        if let Some(deref) = deref {
            self.record_token_less_oper_expr(cause, loc, TokenLessRole::RangeDeref, deref);
        }
    }

    // -- 2. Structured bindings (§18.15.2) -----------------------------------

    /// Records `std::tuple_size<E>` for structured binding `v`.
    pub(crate) fn note_token_less_tuple_size(&mut self, v: DeclId, spec_class: DeclId) {
        let loc = self.ast.decls.get(v).loc();
        let entity = self.ast.first(spec_class);
        let found = self
            .ast
            .spec_info(spec_class)
            .map(|(_, i)| self.ast.first(i.template))
            .filter(|&t| t != entity);
        self.push_token_less_row(
            TokenLessCause::Decl(v),
            loc,
            TokenLessRole::TupleSize,
            0,
            Some(entity),
            found,
            RefLookup::Qualified,
            None,
            None,
            0,
            None,
        );
    }

    /// Records `std::tuple_element<I, E>` for structured binding `v` at index `i`.
    pub(crate) fn note_token_less_tuple_element(&mut self, v: DeclId, i: u32, spec_class: DeclId) {
        let loc = self.ast.decls.get(v).loc();
        let entity = self.ast.first(spec_class);
        let found = self
            .ast
            .spec_info(spec_class)
            .map(|(_, info)| self.ast.first(info.template))
            .filter(|&t| t != entity);
        self.push_token_less_row(
            TokenLessCause::Decl(v),
            loc,
            TokenLessRole::TupleElement,
            i,
            Some(entity),
            found,
            RefLookup::Qualified,
            None,
            None,
            0,
            None,
        );
    }

    /// Records `get<I>` (member or ADL) for structured binding `v` at index `i`.
    pub(crate) fn note_token_less_struct_bind_get(
        &mut self,
        v: DeclId,
        i: u32,
        call: ExprId,
        member_get: bool,
        arg: ExprId,
        arg_loc: Loc,
    ) {
        let loc = self.ast.decls.get(v).loc();
        let c = self.written_oper_peel(call);
        if !matches!(self.ast.exprs.get(c).kind(), ExprKind::CallExpr | ExprKind::CXXMemberCallExpr)
        {
            return;
        }
        let Some((d, found)) = self.written_callee(self.ast.exprs.callee(c)) else {
            return;
        };
        let (how, adl) = if member_get {
            (RefLookup::Member, None)
        } else {
            let a = self.written_oper_unconverted(arg);
            let set = (!self.is_c()).then(|| self.token_less_adl_set(&[a], arg_loc));
            (RefLookup::Adl, set)
        };
        self.push_token_less_row(
            TokenLessCause::Decl(v),
            loc,
            TokenLessRole::Get,
            i,
            Some(d),
            found,
            how,
            None,
            adl,
            0,
            None,
        );
    }

    /// Records built-in structured binding (array, vector, complex, aggregate)
    /// for `v` with `count` bindings.
    pub(crate) fn note_token_less_struct_bind_builtin(&mut self, v: DeclId, count: usize) {
        let loc = self.ast.decls.get(v).loc();
        if count == 0 {
            self.push_token_less_row(
                TokenLessCause::Decl(v),
                loc,
                TokenLessRole::TupleSize,
                0,
                None,
                None,
                RefLookup::Builtin,
                None,
                None,
                0,
                None,
            );
            return;
        }
        for i in 0..count {
            self.push_token_less_row(
                TokenLessCause::Decl(v),
                loc,
                TokenLessRole::Get,
                i as u32,
                None,
                None,
                RefLookup::Builtin,
                None,
                None,
                0,
                None,
            );
        }
    }

    // -- 3. Implicit conversions (§18.15.2) ----------------------------------

    /// Records an implicit conversion function call (`operator T`) wrapped in
    /// `UserDefinedConversion` cast `cast`.
    pub(crate) fn note_token_less_conv_fn(&mut self, cast: ExprId, f: DeclId, found: DeclId) {
        let loc = self.ast.exprs.get(cast).loc();
        let entity = self.ast.first(f);
        let found = if found != f && self.kind_of(found) == DeclKind::UsingShadow {
            Some(found)
        } else {
            self.ast.spec_info(f).map(|(_, i)| self.ast.first(i.template)).filter(|&t| t != entity)
        };
        self.push_token_less_row(
            TokenLessCause::Expr(cast),
            loc,
            TokenLessRole::ConversionFunction,
            0,
            Some(entity),
            found,
            RefLookup::Member,
            None,
            None,
            0,
            None,
        );
    }

    /// Records an implicit converting constructor call (`cause` is either the
    /// wrapping `ImplicitCastExpr(ConstructorConversion)` or the
    /// `CXXConstructExpr` `ctor_expr`).
    pub(crate) fn note_token_less_converting_ctor(
        &mut self,
        cause_expr: ExprId,
        ctor_expr: ExprId,
    ) {
        if self.ast.exprs.get(ctor_expr).kind() != ExprKind::CXXConstructExpr {
            return;
        }
        let ctor = self.ast.exprs.constructor(ctor_expr);
        let loc = self.ast.exprs.get(cause_expr).loc();
        let (entity, found) = self.written_fn_found(ctor);
        self.push_token_less_row(
            TokenLessCause::Expr(cause_expr),
            loc,
            TokenLessRole::ConvertingCtor,
            0,
            Some(entity),
            found,
            RefLookup::Member,
            None,
            None,
            0,
            None,
        );
    }

    /// Records a built-in implicit standard conversion `cast` at `loc`.
    pub(crate) fn note_token_less_builtin_conv(&mut self, cast: ExprId, loc: Loc) {
        if !self.special.cmp.defining.is_empty() {
            return;
        }
        self.push_token_less_row(
            TokenLessCause::Expr(cast),
            loc,
            TokenLessRole::BuiltinConversion,
            0,
            None,
            None,
            RefLookup::Builtin,
            None,
            None,
            0,
            None,
        );
    }

    // -- 4. new / delete (§18.15.2) ------------------------------------------

    /// Records `OperatorNew` (and placement `OperatorDelete` when present) on
    /// `CXXNewExpr` `expr`.
    pub(crate) fn note_token_less_new(
        &mut self,
        expr: ExprId,
        loc: Loc,
        op_new: DeclId,
        op_delete: Option<DeclId>,
    ) {
        let (d, found) = self.written_fn_found(op_new);
        let how = if self.kind_of(d) == DeclKind::CXXMethod {
            RefLookup::Member
        } else {
            RefLookup::Qualified
        };
        self.push_token_less_row(
            TokenLessCause::Expr(expr),
            loc,
            TokenLessRole::OperatorNew,
            0,
            Some(d),
            found,
            how,
            None,
            None,
            0,
            None,
        );
        if let Some(del) = op_delete {
            let (dd, dfound) = self.written_fn_found(del);
            let dhow = if self.kind_of(dd) == DeclKind::CXXMethod {
                RefLookup::Member
            } else {
                RefLookup::Qualified
            };
            self.push_token_less_row(
                TokenLessCause::Expr(expr),
                loc,
                TokenLessRole::OperatorDelete,
                0,
                Some(dd),
                dfound,
                dhow,
                None,
                None,
                0,
                None,
            );
        }
    }

    /// Records `OperatorDelete` and `Destructor` on `CXXDeleteExpr` `expr`.
    pub(crate) fn note_token_less_delete(
        &mut self,
        expr: ExprId,
        loc: Loc,
        op_delete: Option<DeclId>,
        dtor: Option<DeclId>,
    ) {
        if let Some(del) = op_delete {
            let (dd, dfound) = self.written_fn_found(del);
            let dhow = if self.kind_of(dd) == DeclKind::CXXMethod {
                RefLookup::Member
            } else {
                RefLookup::Qualified
            };
            self.push_token_less_row(
                TokenLessCause::Expr(expr),
                loc,
                TokenLessRole::OperatorDelete,
                0,
                Some(dd),
                dfound,
                dhow,
                None,
                None,
                0,
                None,
            );
        }
        match dtor {
            Some(d) => {
                self.push_token_less_row(
                    TokenLessCause::Expr(expr),
                    loc,
                    TokenLessRole::Destructor,
                    0,
                    Some(d),
                    None,
                    RefLookup::Member,
                    None,
                    None,
                    0,
                    None,
                );
            }
            None => {
                self.push_token_less_row(
                    TokenLessCause::Expr(expr),
                    loc,
                    TokenLessRole::Destructor,
                    0,
                    None,
                    None,
                    RefLookup::Builtin,
                    None,
                    None,
                    0,
                    None,
                );
            }
        }
    }

    // -- 5. Coroutines (§18.15.2) --------------------------------------------

    /// Extracts `(entity, found)` from a coroutine helper call expression.
    fn coro_call_target(&self, call: ExprId) -> Option<(DeclId, Option<DeclId>)> {
        let mut x = call;
        for _ in 0..32 {
            match self.ast.exprs.get(x).kind() {
                ExprKind::ExprWithCleanups
                | ExprKind::ImplicitCastExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ConstantExpr => {
                    x = self.ast.exprs.operand(x);
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr => {
                    return self.written_callee(self.ast.exprs.callee(x));
                }
                _ => return None,
            }
        }
        None
    }

    /// Records a promise/awaiter member call for `cause`/`role`.
    pub(crate) fn note_token_less_coro_member(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        call: ExprId,
    ) {
        if let Some((d, found)) = self.coro_call_target(call) {
            self.push_token_less_row(
                cause,
                loc,
                role,
                0,
                Some(d),
                found,
                RefLookup::Member,
                None,
                None,
                0,
                None,
            );
        }
    }

    /// Records `OperatorCoAwait` (or built-in when none applies) plus
    /// `AwaitReady`, `AwaitSuspend`, and `AwaitResume` on `coawait_expr`.
    #[allow(clippy::too_many_arguments, reason = "the parts of one await/yield expression")]
    pub(crate) fn note_token_less_coawait_parts(
        &mut self,
        coawait_expr: ExprId,
        loc: Loc,
        awaitable: ExprId,
        awaiter: ExprId,
        ready: ExprId,
        suspend: ExprId,
        resume: ExprId,
    ) {
        let cause = TokenLessCause::Expr(coawait_expr);
        let aw = self.written_oper_peel(awaiter);
        if self.ast.exprs.get(aw).kind() == ExprKind::CXXOperatorCallExpr
            && self.ast.exprs.operator_call_op(aw) == OO::Coawait
            && self.ast.exprs.get(aw).loc() == loc
        {
            self.record_token_less_oper_call(
                cause,
                loc,
                TokenLessRole::OperatorCoAwait,
                0,
                aw,
                0,
                None,
            );
        } else {
            let a = self.written_oper_unconverted(awaitable);
            let adl = (!self.is_c() && self.overloadable_operand(a))
                .then(|| self.token_less_adl_set(&[a], loc));
            self.push_token_less_row(
                cause,
                loc,
                TokenLessRole::OperatorCoAwait,
                0,
                None,
                None,
                RefLookup::Builtin,
                None,
                adl,
                0,
                None,
            );
        }
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitReady, ready);
        // `suspend` may wrap `await_suspend(h).address()` for symmetric transfer;
        // unwrap `.address()` to reach `await_suspend`.
        let mut susp = self.written_oper_peel(suspend);
        if self.ast.exprs.get(susp).kind() == ExprKind::CXXMemberCallExpr {
            let callee = self.written_oper_peel(self.ast.exprs.callee(susp));
            if self.ast.exprs.get(callee).kind() == ExprKind::MemberExpr {
                let name = self.ast.decls.get(self.ast.exprs.decl(callee)).name();
                if name.as_ident().is_some_and(|s| s == self.intern("address")) {
                    susp = self.ast.exprs.operand(callee);
                }
            }
        }
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitSuspend, susp);
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitResume, resume);
    }

    /// Records the promise lifecycle hooks and frame allocation/deallocation
    /// on `CoroutineBodyStmt` `body_stmt`.
    #[allow(clippy::too_many_arguments, reason = "fields of CoroutineBodyData")]
    pub(crate) fn note_token_less_coro_body(
        &mut self,
        body_stmt: StmtId,
        floc: Loc,
        gro: ExprId,
        init_suspend: ExprId,
        final_suspend: ExprId,
        on_exception: Option<StmtId>,
        on_fallthrough: Option<StmtId>,
        alloc_fail: Option<DeclId>,
        allocate: ExprId,
        deallocate: ExprId,
    ) {
        let cause = TokenLessCause::Stmt(body_stmt);
        self.note_token_less_coro_member(cause, floc, TokenLessRole::PromiseGetReturnObject, gro);
        let init_aw = self.written_oper_peel(init_suspend);
        if let Some(parts) = self.ast.exprs.coawait_parts(init_aw, &self.ast.lists) {
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseInitialSuspend,
                parts.operand,
            );
        }
        let fin_aw = self.written_oper_peel(final_suspend);
        if let Some(parts) = self.ast.exprs.coawait_parts(fin_aw, &self.ast.lists) {
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseFinalSuspend,
                parts.operand,
            );
        }
        if let Some(exc) = on_exception
            && self.ast.stmts.get(exc).kind() == kiln_ast::stmt::StmtKind::ExprStmt
        {
            let e = self.ast.stmts.expr_stmt_expr(exc);
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseUnhandledException,
                e,
            );
        }
        if let Some(ft) = on_fallthrough
            && self.ast.stmts.get(ft).kind() == kiln_ast::stmt::StmtKind::CoreturnStmt
            && let Some(c) = self.ast.stmts.coreturn_promise_call(ft)
        {
            self.note_token_less_coro_member(cause, floc, TokenLessRole::PromiseReturnVoid, c);
        }
        if let Some(m) = alloc_fail {
            let (d, found) = self.written_fn_found(m);
            self.push_token_less_row(
                cause,
                floc,
                TokenLessRole::PromiseGetReturnObjectOnAllocFailure,
                0,
                Some(d),
                found,
                RefLookup::Member,
                None,
                None,
                0,
                None,
            );
        }
        for (role, call) in
            [(TokenLessRole::OperatorNew, allocate), (TokenLessRole::OperatorDelete, deallocate)]
        {
            if let Some((d, found)) = self.coro_call_target(call) {
                let how = if self.kind_of(d) == DeclKind::CXXMethod {
                    RefLookup::Member
                } else {
                    RefLookup::Qualified
                };
                self.push_token_less_row(
                    cause,
                    floc,
                    role,
                    0,
                    Some(d),
                    found,
                    how,
                    None,
                    None,
                    0,
                    None,
                );
            }
        }
    }

    // -- 6. Defaulted comparisons (§18.15.2) ---------------------------------

    /// Builds one `TokenLessSelection` row for a subobject comparison in
    /// defaulted comparison `f` at `index` (buffered in `analyze_cmp` and
    /// committed only if `f` is not deleted).
    #[allow(clippy::too_many_arguments, reason = "candidate facts from analyze_cmp")]
    pub(crate) fn make_token_less_defaulted_cmp(
        &mut self,
        f: DeclId,
        index: u32,
        op: OO,
        xi: ExprId,
        overloadable: bool,
        decl: Option<DeclId>,
        found: DeclId,
        rewrite: Rewrite,
        adl_only: bool,
    ) -> Option<TokenLessSelection> {
        let first_f = self.ast.first(f);
        let loc = self.ast.decls.get(f).loc();
        if !loc.is_valid() {
            return None;
        }
        let override_spec = if self.inst.stack.is_empty() && self.ast.instantiated_from(f).is_some()
        {
            self.ast.decls.get(f).ctx().map(|c| self.ast.first(c))
        } else {
            None
        };
        let spec = match self.token_less_spec(
            loc,
            TokenLessRole::DefaultedCmpMember,
            index,
            override_spec,
        ) {
            TokenLessSpec::Skip => return None,
            TokenLessSpec::Pattern => None,
            TokenLessSpec::Spec(s) => Some(s),
        };
        let flags = match rewrite {
            Rewrite::None => 0,
            Rewrite::Different => REF_REWRITTEN,
            Rewrite::Reversed | Rewrite::DifferentReversed => REF_REWRITTEN | REF_REVERSED,
        };
        let (entity, found, how, udir, adl) = if let Some(fd) = decl {
            let entity = self.ast.first(fd);
            let found_decl = if found != fd && self.kind_of(found) == DeclKind::UsingShadow {
                Some(found)
            } else {
                self.ast
                    .spec_info(fd)
                    .map(|(_, i)| self.ast.first(i.template))
                    .filter(|&t| t != entity)
            };
            if matches!(self.kind_of(fd), DeclKind::CXXMethod | DeclKind::CXXConversion) {
                (Some(entity), found_decl, RefLookup::Member, None, None)
            } else {
                let looked_op = if rewrite == Rewrite::None {
                    op
                } else {
                    match op {
                        OO::ExclaimEqual => OO::EqualEqual,
                        OO::Less | OO::LessEqual | OO::Greater | OO::GreaterEqual => OO::Spaceship,
                        _ => op,
                    }
                };
                let dn = DeclName::operator(looked_op);
                let ord: Option<Vec<(DeclId, DeclId)>> =
                    self.special.cmp.lookups.get(&first_f).map(|v| {
                        v.iter()
                            .copied()
                            .filter(|&(d, _)| {
                                self.ast.decls.get(self.ast.strip_shadow(d)).name() == dn
                            })
                            .collect()
                    });
                let (how, udir, adl) = self.token_less_nonmember_oper_prov(
                    dn,
                    entity,
                    found_decl,
                    &[xi, xi],
                    loc,
                    adl_only,
                    ord.as_deref(),
                );
                (Some(entity), found_decl, how, udir, adl)
            }
        } else {
            let adl =
                (!self.is_c() && overloadable).then(|| self.token_less_adl_set(&[xi, xi], loc));
            (None, None, RefLookup::Builtin, None, adl)
        };
        Some(TokenLessSelection {
            cause: TokenLessCause::Decl(first_f),
            loc,
            spec,
            entity,
            found,
            udir,
            adl,
            index,
            role: TokenLessRole::DefaultedCmpMember,
            how,
            flags,
        })
    }
}
