//! Temporaries and cleanups ([class.temporary], [intro.execution]/5;
//! spec/sema-class.md §5.3-§5.5): temporary materialization, binding of
//! temporaries with non-trivial destructors, the `ExprWithCleanups` of a
//! full-expression, lifetime extension ([class.temporary]/6) and the
//! diagnostics of temporaries outliving their full-expression.
//!
//! Lifetime extension is decided after an initializer is built, as clang
//! does (`checkExprLifetime`): the `MaterializeTemporaryExpr`s a reference
//! (or an aggregate's reference members) binds are found by
//! [`Sema::temporaries_bound_by`] and extended in place
//! (`ExprArena::extend_temporary`, spec/sema-class.md §8.2).

use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind, Defaulted, DefinitionBits, InitStyle, TlsKind, VarStorage,
};
use kiln_ast::expr::{
    BinaryOp, CastKind, ExprDeps, ExprFlags, ExprKind, StorageDuration, UnaryOp, ValueCategory,
};
use kiln_ast::lambda::CaptureKind;
use kiln_ast::odr_uses::OdrUseKind;
use kiln_ast::types::Quals;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use super::special::SpecialKind;
use crate::Sema;

mod gsl;
mod lifetime;

impl Sema<'_, '_> {
    /// Temporary materialization ([conv.rval]) of the prvalue `e` as a
    /// glvalue of type `ty` (an lvalue if `lvalue_ref`): the
    /// full-expression needs cleanups (clang
    /// `CreateMaterializeTemporaryExpr`).
    pub(crate) fn materialize_temporary(
        &mut self,
        e: ExprId,
        ty: QualType,
        lvalue_ref: bool,
    ) -> ExprId {
        self.cleanup.needs = true;
        let m = self.builder().materialize_temporary(
            e,
            ty,
            lvalue_ref,
            StorageDuration::FullExpression,
            None,
        );
        // P2718: a temporary of a for-range-initializer is extended to
        // `__range` (spec/sema-class.md §5.4).
        if self.unevaluated == 0
            && let Some(c) = self.extend_collector.as_mut()
        {
            c.push(m);
        }
        m
    }

    /// The discarded-value expression `e` (the operand of a cast to
    /// `void`, the left operand of a comma) in a lifetime-extending
    /// context: a class prvalue undergoes the temporary materialization
    /// conversion ([expr.context]/2, [expr.static.cast]/6, C++17), so
    /// the temporary is one the enclosing declaration extends (clang
    /// `IgnoredValueConversions` under `isInLifetimeExtendingContext`).
    /// The contexts are those with a collector
    /// ([`Sema::begin_for_range_init`]): a for-range-initializer (P2718,
    /// [class.temporary]/7) and an enumerating expansion-init-list
    /// ([class.temporary]/8, CWG3043). Elsewhere the prvalue is only
    /// bound: a discarded temporary is destroyed with its
    /// full-expression ([class.temporary]/6 extends nothing it does not
    /// bind), so materializing it changes nothing. Only class types:
    /// a scalar temporary's lifetime is not observable.
    pub(crate) fn materialize_discarded(&mut self, e: ExprId) -> ExprId {
        // Before C++17 only `-frange-for-ext-temps` collects, and
        // GCC 16.1 extends the discarded temporary there too.
        if self.extend_collector.is_none() || self.unevaluated > 0 {
            return e;
        }
        let n = *self.ast.exprs.get(e);
        if n.value_category() != ValueCategory::PRValue
            || n.deps().contains(ExprDeps::TYPE)
            || self.ast.types.as_record(n.ty()).is_none()
        {
            return e;
        }
        self.materialize_temporary(e, n.ty(), false)
    }

    /// clang `MaybeBindToTemporary`: a class (or array of class) prvalue
    /// `e` whose class has a non-trivial destructor is bound to a temporary destroyed at the end
    /// of the full-expression ([class.temporary]/4). The destructor must be
    /// accessible and not deleted ([class.dtor]/15) and is odr-used.
    pub(crate) fn maybe_bind_temporary(&mut self, e: ExprId) -> ExprId {
        let n = *self.ast.exprs.get(e);
        if n.value_category() != ValueCategory::PRValue
            || n.deps().contains(ExprDeps::TYPE)
            || n.kind() == ExprKind::CXXBindTemporaryExpr
        {
            return e;
        }
        // The call of a conversion function is bound when it is built, so
        // its `UserDefinedConversion` cast (or a no-op cast of that) is
        // already a bound temporary: binding it again destroys the object
        // twice (`S{tl}` with `TL::operator S()`, CWG2327; WP-811).
        let mut inner = e;
        while self.ast.exprs.get(inner).kind() == ExprKind::ImplicitCastExpr
            && matches!(
                self.ast.exprs.cast_kind(inner),
                CastKind::UserDefinedConversion | CastKind::NoOp
            )
        {
            inner = self.ast.exprs.operand(inner);
            if self.ast.exprs.get(inner).kind() == ExprKind::CXXBindTemporaryExpr {
                return e;
            }
        }
        // An array temporary binds the destructor of its base element
        // class (clang searches through the array types).
        let mut base = n.ty();
        while self.ast.types.is_array(base) {
            base = self.ast.types.element(base).unwrap_or(QualType::ERROR);
        }
        let Some(r) = self.ast.types.as_record(base) else { return e };
        let Some(class) = self.ast.definition(r) else { return e };
        let flags = self.ast.decls.get(class).flags();
        if flags.contains(DeclFlags::INVALID) || flags.contains(DeclFlags::DEPENDENT_CTX) {
            return e;
        }
        // clang checks the destructor's access and deletion even when it
        // is trivial (then it binds nothing); an implicit trivial
        // destructor passes both.
        let bits = self.defn_bits(class);
        let trivial = bits.contains(DefinitionBits::TRIVIAL_DTOR);
        if trivial
            && !bits.contains(DefinitionBits::USER_DECLARED_DTOR)
            && !bits.contains(DefinitionBits::DEFAULTED_DTOR_DELETED)
        {
            return e;
        }
        // [dcl.type.decltype]/2: a call operand of `decltype` makes no
        // temporary; `exit_decltype` checks the destructor of every such
        // call but the operand itself (clang `DelayedDecltypeBinds`).
        if matches!(
            n.kind(),
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
        ) && self.decltype_calls.last().is_some_and(|x| x.0 == self.unevaluated)
        {
            return e;
        }
        let loc = self.begin_loc(e);
        let Some(dtor) = self.check_temporary_dtor(class, n.ty(), loc) else { return e };
        // clang's `DiagnoseUseOfDecl` of a deleted destructor makes the
        // expression an error, so nothing initialized from it is checked
        // again (`auto l = [x = B()] {};`, WP-834).
        if self.is_deleted_fn(dtor) {
            return self.recover_err(&[e], loc);
        }
        if trivial {
            return e;
        }
        self.cleanup.needs = true;
        self.cleanup.side_effects = true;
        self.builder().bind_temporary(e, dtor)
    }

    /// The destructor checks of a temporary of class `class` (type `ty`)
    /// at `loc`: accessible, not deleted, odr-used. The destructor, if
    /// one is selected.
    pub(crate) fn check_temporary_dtor(
        &mut self,
        class: DeclId,
        ty: QualType,
        loc: Loc,
    ) -> Option<DeclId> {
        let (super::special::Selected::Found(dtor) | super::special::Selected::Deleted(dtor)) =
            self.select_special(class, SpecialKind::Dtor, Quals::NONE, Quals::NONE)
        else {
            return None;
        };
        let msg = self.special_member_access(dtor, class, |s, prot| {
            s.diag(DiagId::sema_temp_dtor_access, loc).arg(s.ty_arg(ty)).arg(u8::from(prot))
        });
        if let Some(msg) = msg {
            self.emit(msg);
        }
        self.mark_function_referenced(dtor, loc);
        self.diagnose_deleted_use(dtor, loc);
        Some(dtor)
    }

    /// Records the selection of a constructor. Value-initialization
    /// references a trivial default constructor but performs only
    /// zero-initialization (clang `SK_ConstructorInitialization`).
    pub(crate) fn mark_constructor_referenced(&mut self, ctor: DeclId, loc: Loc, zeroing: bool) {
        if zeroing
            && self.special_kind_of(ctor) == Some(SpecialKind::DefaultCtor)
            && self.fn_spec(ctor).is_trivial()
        {
            self.note_function_reference(ctor, loc);
        } else {
            self.mark_function_referenced(ctor, loc);
        }
    }

    fn note_function_reference(&mut self, f: DeclId, loc: Loc) {
        self.ast.decls.set_flags(f, DeclFlags::REFERENCED);
        self.define_cmp_on_use(f, loc);
        self.exc_spec_needed(f, loc);
        self.require_annotations(f, loc);
    }

    /// clang `MarkFunctionReferenced` for a use of function `f` at `loc`
    /// ([basic.def.odr]/7): an implicitly defined (defaulted, not deleted)
    /// special member is defined now (spec/sema-class.md §4.5), except a
    /// trivial destructor. A default constructor's definition also
    /// references the selected constructors of its bases and members.
    ///
    /// In a template definition or discarded statement a nondependent
    /// constexpr defaulted special member can be defined and marked used
    /// for constant evaluation (clang's `NeededForConstantEvaluation`).
    pub(crate) fn mark_function_referenced(&mut self, f: DeclId, loc: Loc) {
        self.mark_function_referenced_as(f, loc, OdrUseKind::Implicit);
    }

    /// [`Sema::mark_function_referenced`] for a use that names `f` (an
    /// id-expression, a qualified name, a class member access, a
    /// template-id): the record's kind is `Named` (spec/sema.md §5.2).
    pub(crate) fn mark_function_named(&mut self, f: DeclId, loc: Loc) {
        let kind = self.odr_name_kind();
        self.mark_function_referenced_as(f, loc, kind);
    }

    /// [`Sema::mark_function_referenced`] with the kind of the odr-use
    /// record its mark makes.
    pub(crate) fn mark_function_referenced_as(&mut self, f: DeclId, loc: Loc, kind: OdrUseKind) {
        self.note_function_reference(f, loc);
        if self.unevaluated > 0 {
            return;
        }
        if self.in_template() {
            // A pattern witness (spec/sema.md §5.2): not an odr-use, but
            // an instantiation of the definition may keep the naming.
            if self.ast.odr_uses.is_on() && !self.in_discarded_statement() {
                self.note_odr_pattern(f, loc, kind);
            }
            self.define_constexpr_special_in_template(f, loc);
            return;
        }
        let first = self.ast.first(f);
        if self.func.as_ref().is_some_and(|s| self.ast.first(s.decl) == first) {
            // A recursive use from the function's own body: recorded,
            // `USED` stays as it is ([basic.def.odr]/4 still makes it an
            // odr-use).
            if self.ast.odr_uses.is_on() && !self.in_discarded_statement() {
                self.note_odr_use(first, Some(loc), OdrUseKind::Recursive);
            }
            return;
        }
        let discarded = self.in_discarded_statement();
        if discarded && !self.declared_constexpr(first) {
            return;
        }
        if self.inherited_ctor_base(first).is_some() {
            self.define_inheriting_ctor(first, loc);
        } else if let Some(kind) = self.special_kind_of(first) {
            let spec = self.ast.decls.function(first).map(|x| x.spec).unwrap_or_default();
            if spec.defaulted() != Defaulted::No && !spec.is_deleted() {
                if kind == SpecialKind::Dtor && spec.is_trivial() {
                    return;
                }
                self.define_implicit_special(first, kind, loc);
                if discarded
                    && self.ast.definition(first).is_some()
                    && !self.defer_default_use(f, loc)
                {
                    self.mark_used_as(f, Some(loc), OdrUseKind::ConstEvalDefinition);
                }
            }
        }
        self.define_lambda_conversion(first, loc);
        if discarded {
            // A constexpr function may be instantiated for evaluation.
            self.note_used_for_instantiation(f, loc);
            return;
        }
        // An imported function's body is read (WP-1832).
        self.note_imported_body_used(first);
        // A member function of a class template specialization is
        // instantiated ([temp.inst]/5).
        self.mark_used_at(f, loc, kind);
    }

    /// Defines and marks a constexpr defaulted special member of a
    /// nondependent class at its use in a template. Constant evaluation
    /// can need it while parsing the pattern (clang's
    /// `NeededForConstantEvaluation`).
    fn define_constexpr_special_in_template(&mut self, f: DeclId, loc: Loc) {
        let first = self.ast.first(f);
        let Some(kind) = self.special_kind_of(first) else { return };
        let spec = self.ast.decls.function(first).map(|x| x.spec).unwrap_or_default();
        if spec.defaulted() == Defaulted::No
            || spec.is_deleted()
            || !self.declared_constexpr(first)
            || kind == SpecialKind::Dtor && spec.is_trivial()
        {
            return;
        }
        // Define outside the template so calls to the special member's
        // own subobject constructors and destructors are treated as uses.
        let Some(class) = self.ast.decls.get(first).ctx() else { return };
        self.in_inst_context(class, |s| s.define_implicit_special(first, kind, loc));
        if self.ast.definition(first).is_some() && !self.defer_default_use(f, loc) {
            self.mark_used_as(f, Some(loc), OdrUseKind::ConstEvalDefinition);
        }
    }

    /// Whether some declaration of function `f` is `constexpr` or
    /// `consteval`.
    fn declared_constexpr(&self, f: DeclId) -> bool {
        self.ast.redecls_of(f).any(|r| self.fn_spec(r).constexpr_kind() != ConstexprKind::None)
    }

    /// The end of a full-expression: wraps `e` in an `ExprWithCleanups`
    /// if it materialized or bound a temporary, and resets the state.
    pub(crate) fn finish_cleanups(&mut self, e: ExprId) -> ExprId {
        let st = std::mem::take(&mut self.cleanup);
        if !st.needs || self.ast.exprs.get(e).kind() == ExprKind::ExprWithCleanups {
            return e;
        }
        self.builder().expr_with_cleanups(e, st.side_effects)
    }

    /// A subexpression `e` that template instantiation reuses unchanged
    /// (a non-dependent operand of a rebuilt full-expression): the
    /// temporaries it materializes or binds, and those of the default
    /// arguments it uses, outside a nested `ExprWithCleanups` or lambda,
    /// belong to the full-expression being built, as if `e` had been
    /// built again ([intro.execution]/5; clang's `TreeTransform` rebuilds
    /// the operand, and `MaybeBindToTemporary` and
    /// `CreateMaterializeTemporaryExpr` set `ExprNeedsCleanups`). Without
    /// this, `B b(S{42});` in a function template loses its
    /// `ExprWithCleanups`, and the `S` temporary outlives the declaration.
    pub(crate) fn note_shared_temporaries(&mut self, e: ExprId) {
        if self.unevaluated > 0 {
            return;
        }
        self.note_own_temporaries(e);
    }

    /// The cleanups of the temporaries `e` holds, outside a nested
    /// `ExprWithCleanups`, lambda or unevaluated operand, noted for the
    /// full-expression being built (for [`Sema::note_shared_temporaries`]
    /// and a constant-expression completed after its parse,
    /// [`Sema::end_constant_operand`]).
    pub(crate) fn note_own_temporaries(&mut self, e: ExprId) {
        if self.cleanup.needs && self.cleanup.side_effects {
            return;
        }
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::MaterializeTemporaryExpr => {
                    self.cleanup.needs = true;
                    self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
                }
                ExprKind::CXXBindTemporaryExpr => {
                    self.cleanup.needs = true;
                    self.cleanup.side_effects = true;
                    break;
                }
                // As `note_default_use` does for a default argument it
                // builds.
                ExprKind::CXXDefaultArgExpr => {
                    let p = self.ast.exprs.default_arg_param(x);
                    if let Some(d) = self.ast.decls.param(p).and_then(|p| p.default_arg)
                        && self.ast.exprs.get(d).kind() == ExprKind::ExprWithCleanups
                    {
                        self.cleanup.needs = true;
                        self.cleanup.side_effects |= self.ast.exprs.cleanups_have_side_effects(d);
                    }
                }
                // Unevaluated operands ([expr.context]/1) and lambda
                // bodies own no temporaries of this full-expression.
                ExprKind::ExprWithCleanups
                | ExprKind::LambdaExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr => {}
                ExprKind::CXXTypeidExpr if !self.ast.exprs.typeid_potentially_evaluated(x) => {}
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        self.put_walk_stack(stack);
    }

    /// Enters a context whose temporaries belong to no enclosing
    /// full-expression (an unevaluated operand).
    pub(crate) fn push_cleanups(&mut self) {
        let st = std::mem::take(&mut self.cleanup);
        self.cleanup_saved.push(st);
    }

    /// Leaves the context of [`Sema::push_cleanups`]: its temporaries are
    /// discarded (clang restores `ParentCleanup` for unevaluated contexts).
    pub(crate) fn pop_cleanups(&mut self) {
        self.cleanup = self.cleanup_saved.pop().unwrap_or_default();
    }

    /// The storage duration of variable `v` ([basic.stc]), the duration
    /// of the temporaries it extends.
    fn var_storage(&self, v: DeclId) -> StorageDuration {
        let Some(data) = self.ast.decls.var(v) else { return StorageDuration::Automatic };
        if data.spec.tls() != TlsKind::None {
            return StorageDuration::Thread;
        }
        let local = self.ast.decls.get(v).ctx().is_some_and(|c| self.kind_of(c).is_function());
        if !local || matches!(data.spec.storage(), VarStorage::Static | VarStorage::Extern) {
            StorageDuration::Static
        } else {
            StorageDuration::Automatic
        }
    }

    /// The initializer `init` of variable `v` was built: extends the
    /// temporaries bound to `v` (a reference) or to the reference members
    /// of the aggregate `v` ([class.temporary]/6).
    pub(crate) fn extend_temporaries(&mut self, v: DeclId, init: ExprId) {
        let vty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        let storage = self.var_storage(v);
        let context = ExtensionContext::written(storage);
        let mut found = Vec::new();
        if self.ast.types.is_reference(vty) {
            self.temporaries_bound_by(init, context, &mut found);
        } else if self.is_closure_type(vty)
            && self.ast.decls.var(v).is_some_and(|d| d.spec.init_style() == InitStyle::List)
        {
            // `auto l{[&z = ...] {}}`: a closure type is not an aggregate,
            // so the list goes through its move constructor
            // ([dcl.init.list]/3.7) and the closure that binds the
            // temporary is itself a temporary (clang extends nothing
            // either; GCC does).
        } else {
            self.temporaries_in_aggregate(init, context, &mut found);
        }
        if found.is_empty() {
            return;
        }
        for (i, mte) in found.into_iter().enumerate() {
            let n = *self.ast.exprs.get(mte);
            let index = u32::try_from(i).unwrap_or(u32::MAX);
            let let_decl = self.builder().lifetime_extended_temporary(v, index, n.ty(), n.loc());
            let _ = self.ast.exprs.extend_temporary(mte, let_decl, storage);
        }
    }

    /// [class.temporary]/8-9 (CWG3043): every temporary materialized in
    /// the initializer of the automatic variable `v` that would be
    /// destroyed at the end of its full-expression persists for `v`'s
    /// lifetime instead (an enumerating expansion statement's
    /// for-range-declaration and the element it is initialized from, a
    /// destructuring expansion statement's `auto&& [u...]` and its
    /// expansion-initializer; spec/sema.md §7.6a). Nested
    /// full-expressions (statement expressions, lambda bodies),
    /// immediate invocations and unevaluated operands keep theirs, and
    /// so does an object that is only bound (`CXXBindTemporaryExpr`)
    /// and never materialized, such as a by-value argument. A discarded
    /// class prvalue is materialized when built
    /// ([`Sema::materialize_discarded`]: the expansion-init-list and the
    /// expansion-initializer are lifetime-extending contexts), so it is
    /// extended here too. A default argument's temporaries are created
    /// in the full-expression of its call ([intro.execution]/5) and are
    /// extended as well, but its initializer is shared by every call:
    /// the use gets a copy of its own with fresh temporaries
    /// ([`Sema::fresh_temporaries`], clang's rewritten default argument
    /// in a lifetime-extending context). So does a default member
    /// initializer an aggregate initialization uses ([class.temporary]/7,
    /// WP-1177).
    pub(crate) fn extend_init_temporaries(&mut self, v: DeclId) {
        if self.var_storage(v) != StorageDuration::Automatic {
            return;
        }
        let Some(init) = self.ast.decls.var(v).and_then(|x| x.init) else { return };
        self.extend_walk(v, init, false, 0);
    }

    /// The default arguments used in `__range`'s for-range-initializer
    /// `init` (P2718R0, [class.temporary]/7): their temporaries, rebuilt
    /// for the use, persist with `__range` like the others (collected
    /// while parsing; the first `index` of them are numbered).
    pub(crate) fn extend_range_default_args(&mut self, range: DeclId, init: ExprId, index: u32) {
        self.extend_walk(range, init, true, index);
    }

    /// The walk of [`Sema::extend_init_temporaries`]: extends the
    /// full-expression temporaries of `init` to `v` (with `defaults_only`,
    /// only those its default arguments create).
    fn extend_walk(&mut self, v: DeclId, init: ExprId, defaults_only: bool, mut index: u32) {
        let mut root = init;
        {
            let ex = &self.ast.exprs;
            while matches!(ex.get(root).kind(), ExprKind::ExprWithCleanups | ExprKind::ConstantExpr)
            {
                root = ex.operand(root);
            }
        }
        let mut found = Vec::new();
        let mut uses = Vec::new();
        let mut defaults = Vec::new();
        let mut stack = self.take_walk_stack(root);
        // Inside a default argument every temporary is extended.
        let mut collect = !defaults_only;
        loop {
            let ex = &self.ast.exprs;
            while let Some(x) = stack.pop() {
                match ex.get(x).kind() {
                    ExprKind::MaterializeTemporaryExpr => {
                        if ex.temporary_storage(x) == StorageDuration::FullExpression {
                            if collect {
                                found.push(x);
                            }
                        } else if ex.lifetime_extended_temporary(x).is_some() {
                            index += 1;
                        }
                        ex.children_into(x, &self.ast.lists, &mut stack);
                    }
                    // A use rebuilt already (a shared pattern node, or a
                    // nested default argument) holds its own temporaries.
                    ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                        match self.rewritten_operand(x) {
                            Some(r) => defaults.push(r),
                            None => uses.push(x),
                        }
                    }
                    // An immediate invocation's temporaries end within its
                    // own constant evaluation ([expr.const]/16).
                    ExprKind::ExprWithCleanups
                    | ExprKind::ConstantExpr
                    | ExprKind::LambdaExpr
                    | ExprKind::StmtExpr
                    | ExprKind::UnaryExprOrTypeTraitExpr
                    | ExprKind::CXXNoexceptExpr
                    | ExprKind::ExpressionTraitExpr
                    | ExprKind::RequiresExpr
                    | ExprKind::ConceptSpecializationExpr => {}
                    ExprKind::CXXTypeidExpr if !ex.typeid_potentially_evaluated(x) => {}
                    _ => ex.children_into(x, &self.ast.lists, &mut stack),
                }
            }
            for u in std::mem::take(&mut uses) {
                let Some(d) = self.default_use_expr(u) else { continue };
                let Some(r) = self.fresh_temporaries(d, 0) else { continue };
                if self.ast.exprs.set_default_arg_rewritten(u, r).is_ok() {
                    defaults.push(r);
                }
            }
            if defaults.is_empty() {
                break;
            }
            stack.append(&mut defaults);
            collect = true;
        }
        self.put_walk_stack(stack);
        // Codegen and the Oven destroy them in reverse order of
        // construction, after `v`, as they do the temporaries `v` binds;
        // the index only numbers them (an automatic temporary is never
        // mangled).
        for mte in found {
            let n = *self.ast.exprs.get(mte);
            let let_decl = self.builder().lifetime_extended_temporary(v, index, n.ty(), n.loc());
            let _ = self.ast.exprs.extend_temporary(mte, let_decl, StorageDuration::Automatic);
            index = index.saturating_add(1);
        }
    }

    /// The shared expression a default argument or default member
    /// initializer use `u` stands for, as [`Sema::fresh_temporaries`]
    /// copies it: a default argument without its `ExprWithCleanups`
    /// ([`kiln_ast::Ast::default_arg_expr`]), a member initializer with
    /// its own stripped. A member initializer without one has no
    /// temporaries to rebuild (clang rebuilds one in a lifetime-extending
    /// context only when it is an `ExprWithCleanups`,
    /// `BuildCXXDefaultInitExpr`). A use rebuilt already gives its copy.
    fn default_use_expr(&self, u: ExprId) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        if ex.get(u).kind() == ExprKind::CXXDefaultArgExpr {
            return self.ast.default_arg_expr(u);
        }
        if let Some(r) = self.rewritten_operand(u) {
            return Some(r);
        }
        let init = self.ast.default_init_expr(u)?;
        (ex.get(init).kind() == ExprKind::ExprWithCleanups).then(|| ex.operand(init))
    }

    /// The default member initializer use `u` met by
    /// [`Sema::temporaries_bound_by`] or [`Sema::temporaries_in_aggregate`]
    /// (CWG1815, [class.temporary]/6): the temporaries a reference member
    /// binds in it are extended with the variable the aggregate
    /// initializes, so the use gets its own copy
    /// ([`Sema::fresh_temporaries`]; clang 20+). The temporaries it does
    /// not bind belong to the variable's full-expression
    /// ([intro.execution]/5). `None` when it has none or cannot be copied
    /// (its temporaries then stay with the shared initializer).
    ///
    /// The copy keeps the member initializer's `ExprWithCleanups` (as
    /// clang's does): the variable's own initializer has none when the
    /// shared one held every temporary, and the temporaries it does not
    /// extend are destroyed at the end of the copy.
    fn rebuilt_default_init(&mut self, u: ExprId) -> Option<ExprId> {
        if let Some(r) = self.ast.exprs.default_arg_rewritten(u) {
            return Some(r);
        }
        let d = self.default_use_expr(u)?;
        let r = self.fresh_temporaries(d, 0)?;
        let init = self.ast.default_init_expr(u)?;
        let r = self.ast.exprs.clone_with_children(init, &mut self.ast.lists, &[r])?;
        self.ast.exprs.set_default_arg_rewritten(u, r).ok()?;
        Some(r)
    }

    /// The copy a default argument or member initializer use `u` was
    /// rebuilt with, without the `ExprWithCleanups` a member initializer
    /// rebuilt for a variable keeps ([`Sema::rebuilt_default_init`]): a
    /// lifetime-extending context takes all its temporaries.
    fn rewritten_operand(&self, u: ExprId) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let r = ex.default_arg_rewritten(u)?;
        Some(if ex.get(r).kind() == ExprKind::ExprWithCleanups { ex.operand(r) } else { r })
    }

    /// A copy of the expression `e` of a default argument (or default
    /// member initializer), shared by every use, whose full-expression
    /// temporaries are fresh
    /// `MaterializeTemporaryExpr`s (and whose nested default arguments
    /// are rebuilt too), the nodes above them copied and the rest shared;
    /// `None` when it materializes none, or when a node on the way is of
    /// a kind [`kiln_ast::ExprArena::clone_with_children`] does not copy
    /// (its temporaries then stay with the call's full-expression).
    /// Nested full-expressions and unevaluated operands are not entered,
    /// as in [`Sema::extend_init_temporaries`].
    ///
    /// A `CXXDefaultInitExpr` on the way is rebuilt like a nested
    /// default argument (WP-1177): its member initializer, without its
    /// own `ExprWithCleanups`, gets fresh temporaries of the use's
    /// full-expression.
    ///
    /// Evaluated kinds left uncopied, whose temporaries stay with the
    /// call's full-expression: the vendor builtins `AtomicExpr`, `ShuffleVectorExpr`, `GenericSelectionExpr` and
    /// `PseudoObjectExpr`. The others cannot hold a temporary of a used
    /// default argument: C-only `DesignatedInitUpdateExpr`;
    /// `ArrayInitLoopExpr` and `CXXInheritedCtorInitExpr` (lambda
    /// captures, implicit members, bindings, inherited constructors);
    /// `CoawaitExpr` and `CoyieldExpr` (ill-formed there, [expr.await]/2,
    /// [expr.yield]/1); dependent and invalid kinds (never used); an
    /// `OpaqueValueExpr` (rebound with its owner).
    fn fresh_temporaries(&mut self, e: ExprId, depth: u32) -> Option<ExprId> {
        const MAX_DEPTH: u32 = 64;
        if depth > MAX_DEPTH {
            return None;
        }
        let ex = &self.ast.exprs;
        let kind = ex.get(e).kind();
        match kind {
            ExprKind::ExprWithCleanups
            | ExprKind::ConstantExpr
            | ExprKind::LambdaExpr
            | ExprKind::StmtExpr
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::RequiresExpr
            | ExprKind::ConceptSpecializationExpr => return None,
            ExprKind::CXXTypeidExpr if !ex.typeid_potentially_evaluated(e) => return None,
            ExprKind::MaterializeTemporaryExpr
                if ex.temporary_storage(e) != StorageDuration::FullExpression =>
            {
                return None;
            }
            ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                let inner = self.default_use_expr(e)?;
                let r = self.fresh_temporaries(inner, depth + 1)?;
                let u = self.ast.exprs.clone_with_children(e, &mut self.ast.lists, &[])?;
                let _ = self.ast.exprs.set_default_arg_rewritten(u, r);
                return Some(u);
            }
            // `a ?: b`: the condition and the true arm read the common
            // expression through `OpaqueValueExpr`s bound to it, rebound
            // to its copy.
            ExprKind::BinaryConditionalOperator => {
                let [common, cond, t, f] = ex.binary_conditional_operands(e, &self.ast.lists);
                let c2 = self.fresh_temporaries(common, depth + 1);
                let f2 = self.fresh_temporaries(f, depth + 1);
                let (cond, t) = match c2 {
                    Some(c2) => {
                        (self.rebind_opaque(cond, common, c2)?, self.rebind_opaque(t, common, c2)?)
                    }
                    None if f2.is_some() => (cond, t),
                    None => return None,
                };
                let kids = [c2.unwrap_or(common), cond, t, f2.unwrap_or(f)];
                return self.ast.exprs.clone_with_children(e, &mut self.ast.lists, &kids);
            }
            _ => {}
        }
        let kids = ex.children(e, &self.ast.lists);
        let mut changed = kind == ExprKind::MaterializeTemporaryExpr;
        let mut new = Vec::with_capacity(kids.len());
        for k in kids {
            match self.fresh_temporaries(k, depth + 1) {
                Some(r) => {
                    changed = true;
                    new.push(r);
                }
                None => new.push(k),
            }
        }
        if !changed {
            return None;
        }
        self.ast.exprs.clone_with_children(e, &mut self.ast.lists, &new)
    }

    /// `e` with the `OpaqueValueExpr`s bound to `old` bound to `new`
    /// instead (the nodes above them copied); `None` when a node on the
    /// way is of a kind [`kiln_ast::ExprArena::clone_with_children`] does
    /// not copy. The walk keeps its own stack (no depth limit).
    fn rebind_opaque(&mut self, e: ExprId, old: ExprId, new: ExprId) -> Option<ExprId> {
        enum Step {
            Enter(ExprId),
            /// A node whose children's results are on `out` from `base`.
            Exit(ExprId, Vec<ExprId>, usize),
        }
        let mut todo = vec![Step::Enter(e)];
        let mut out: Vec<ExprId> = Vec::new();
        while let Some(step) = todo.pop() {
            match step {
                Step::Enter(x) => {
                    let ex = &self.ast.exprs;
                    if ex.get(x).kind() == ExprKind::OpaqueValueExpr {
                        let r = match ex.opaque_source(x) {
                            Some(s) if s == old => self.ast.exprs.clone_opaque(x, new),
                            _ => x,
                        };
                        out.push(r);
                        continue;
                    }
                    let kids = ex.children(x, &self.ast.lists);
                    todo.push(Step::Exit(x, kids.clone(), out.len()));
                    todo.extend(kids.into_iter().rev().map(Step::Enter));
                }
                Step::Exit(x, kids, base) => {
                    let new_kids = out.split_off(base);
                    let r = if new_kids == kids {
                        x
                    } else {
                        self.ast.exprs.clone_with_children(x, &mut self.ast.lists, &new_kids)?
                    };
                    out.push(r);
                }
            }
        }
        out.pop()
    }

    /// A copy of `e`, a subexpression of a variable's initializer that
    /// template instantiation shares with its pattern (spec/sema-templates.md
    /// §5.4), in which every temporary the pattern's declaration extended
    /// is a fresh full-expression temporary again, so that the
    /// instantiated declaration extends temporaries of its own, as it does
    /// those of an initializer it built ([class.temporary]/6; clang's
    /// `TreeTransform` strips every `MaterializeTemporaryExpr` and forms
    /// it again; spec/ast.md "Lifetime-extended temporaries of
    /// instantiations", WP-3271). While a for-range-initializer collects
    /// its temporaries (P2718R0, [`Sema::begin_for_range_init`]) every
    /// temporary is copied and collected, in the order the parse
    /// materializes them (operands first): the pattern extended them to
    /// its own `__range`, or, when its range was type-dependent, to
    /// nothing. A default argument or default member initializer use
    /// rebuilt for the pattern's declaration ([`Sema::fresh_temporaries`])
    /// is copied without its rebuilt operand, which the instantiated
    /// declaration rebuilds; so is, while collecting, every such use, as
    /// the instantiation's extension would write its rebuilt operand onto
    /// the pattern's node. The nodes above them are copied, the rest is
    /// shared. `None` when `e` holds none, or when a node on the way is of
    /// a kind [`kiln_ast::ExprArena::clone_with_children`] does not copy
    /// (the pattern's temporaries then stay shared). Nested
    /// full-expressions and unevaluated operands are not entered, as in
    /// [`Sema::extend_init_temporaries`]; the `ExprWithCleanups` of the
    /// whole initializer is. The walk keeps its own stack, so a tree of
    /// any depth is copied (WP-3292: it stopped below 256 levels, whose
    /// temporaries stayed shared).
    pub(crate) fn unshare_temporaries(&mut self, e: ExprId) -> Option<ExprId> {
        let collect = self.extend_collector.is_some() && self.unevaluated == 0;
        if self.ast.exprs.get(e).kind() == ExprKind::ExprWithCleanups {
            let o = self.ast.exprs.operand(e);
            let r = self.unshare_walk(o, collect)?;
            return self.clone_expr_with_children(e, &[r]);
        }
        self.unshare_walk(e, collect)
    }

    /// Clones `e` with `kids` and carries over `templates.expr_begin` (in
    /// addition to `exprs.cold.*`, which `clone_with_children` copies; WP-3704).
    fn clone_expr_with_children(&mut self, e: ExprId, kids: &[ExprId]) -> Option<ExprId> {
        let id = self.ast.exprs.clone_with_children(e, &mut self.ast.lists, kids)?;
        if let Some(&b) = self.ast.templates.expr_begin.get(e) {
            let _ = self.ast.templates.expr_begin.insert(id, b);
        }
        Some(id)
    }

    /// The walk of [`Sema::unshare_temporaries`], in postorder (operands
    /// first, left to right, the order the collector records), on an
    /// explicit stack: each node's result is `Some(copy)` or `None`
    /// (shared: it holds no temporary to copy, or could not be copied).
    fn unshare_walk(&mut self, e: ExprId, collect: bool) -> Option<ExprId> {
        enum Step {
            Enter(ExprId),
            /// A `MaterializeTemporaryExpr`, its operand's result on top.
            Temporary(ExprId),
            /// `a ?: b`, the results of its common expression and arms
            /// on top.
            BinaryConditional(ExprId),
            /// Any other node, its children's results on `out` from `base`.
            Node(ExprId, Vec<ExprId>, usize),
        }
        let mut todo = vec![Step::Enter(e)];
        let mut out: Vec<Option<ExprId>> = Vec::new();
        while let Some(step) = todo.pop() {
            let r = match step {
                Step::Enter(x) => {
                    let ex = &self.ast.exprs;
                    match ex.get(x).kind() {
                        ExprKind::ExprWithCleanups
                        | ExprKind::ConstantExpr
                        | ExprKind::LambdaExpr
                        | ExprKind::StmtExpr
                        | ExprKind::UnaryExprOrTypeTraitExpr
                        | ExprKind::CXXNoexceptExpr
                        | ExprKind::ExpressionTraitExpr
                        | ExprKind::RequiresExpr
                        | ExprKind::ConceptSpecializationExpr => None,
                        ExprKind::CXXTypeidExpr if !ex.typeid_potentially_evaluated(x) => None,
                        ExprKind::MaterializeTemporaryExpr => {
                            let o = ex.operand(x);
                            todo.push(Step::Temporary(x));
                            todo.push(Step::Enter(o));
                            continue;
                        }
                        ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                            if !collect && ex.default_arg_rewritten(x).is_none() {
                                None
                            } else {
                                self.clone_expr_with_children(x, &[])
                            }
                        }
                        ExprKind::BinaryConditionalOperator => {
                            let [common, _, t, f] =
                                ex.binary_conditional_operands(x, &self.ast.lists);
                            todo.push(Step::BinaryConditional(x));
                            todo.extend([f, t, common].map(Step::Enter));
                            continue;
                        }
                        _ => {
                            let kids = ex.children(x, &self.ast.lists);
                            todo.push(Step::Node(x, kids.clone(), out.len()));
                            todo.extend(kids.into_iter().rev().map(Step::Enter));
                            continue;
                        }
                    }
                }
                Step::Temporary(x) => {
                    let inner = out.pop().flatten();
                    self.unshare_temporary(x, inner, collect)
                }
                Step::BinaryConditional(x) => {
                    let f2 = out.pop().flatten();
                    let t2 = out.pop().flatten();
                    let c2 = out.pop().flatten();
                    self.unshare_binary_conditional(x, c2, t2, f2)
                }
                Step::Node(x, kids, base) => {
                    let rs = out.split_off(base);
                    if rs.iter().all(Option::is_none) {
                        None
                    } else {
                        let new: Vec<ExprId> =
                            rs.iter().zip(&kids).map(|(r, &k)| r.unwrap_or(k)).collect();
                        self.clone_expr_with_children(x, &new)
                    }
                }
            };
            out.push(r);
        }
        out.pop().flatten()
    }

    /// [`Sema::unshare_walk`] at `MaterializeTemporaryExpr` `e`, whose
    /// operand's copy is `inner`: an extended temporary (every one while
    /// collecting) is a fresh unextended copy, collected; any other is
    /// copied only above a copy.
    fn unshare_temporary(
        &mut self,
        e: ExprId,
        inner: Option<ExprId>,
        collect: bool,
    ) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let extended = ex.lifetime_extended_temporary(e).is_some();
        let o = ex.operand(e);
        if !extended && !collect {
            let r = inner?;
            return self.clone_expr_with_children(e, &[r]);
        }
        let m = self.ast.exprs.clone_unextended(e, inner.unwrap_or(o));
        if let Some(c) = self.extend_collector.as_mut().filter(|_| collect) {
            c.push(m);
        }
        Some(m)
    }

    /// [`Sema::unshare_walk`] at `a ?: b` `e`, given the copies of its
    /// common expression and arms: the condition and the true arm read
    /// the common expression through `OpaqueValueExpr`s, rebound to its
    /// copy.
    fn unshare_binary_conditional(
        &mut self,
        e: ExprId,
        c2: Option<ExprId>,
        t2: Option<ExprId>,
        f2: Option<ExprId>,
    ) -> Option<ExprId> {
        let [common, cond, t, f] = self.ast.exprs.binary_conditional_operands(e, &self.ast.lists);
        let (cond, t) = match c2 {
            Some(c2) => (
                self.rebind_opaque(cond, common, c2)?,
                self.rebind_opaque(t2.unwrap_or(t), common, c2)?,
            ),
            None if t2.is_some() || f2.is_some() => (cond, t2.unwrap_or(t)),
            None => return None,
        };
        let kids = [c2.unwrap_or(common), cond, t, f2.unwrap_or(f)];
        self.clone_expr_with_children(e, &kids)
    }

    /// The returned-reference-to-temporary diagnostic: P2748R5 made it
    /// ill-formed in C++26 ([stmt.return]/6); clang warns
    /// (`-Wreturn-stack-address`) in earlier modes.
    pub(crate) fn return_temp_ref_id(&self) -> DiagId {
        if self.std >= kiln_lex::Std::Cxx26 {
            DiagId::sema_temp_return_local
        } else {
            DiagId::sema_return_local_temp_ref
        }
    }

    /// One step of the list of [class.temporary]/6: the operands of the
    /// glvalue `e` that, when they denote a temporary object (or one of
    /// these forms again), make `e` denote that temporary or a subobject
    /// of it, so that a reference bound to `e` extends it. Shared by
    /// lifetime extension ([`Sema::temporaries_bound_by`]) and nothing
    /// else decides it: codegen and the constant evaluator read the
    /// extension sema records on the `MaterializeTemporaryExpr`.
    ///
    /// - parentheses (and the full-expression wrappers sema adds);
    /// - subscripting of an array operand (either operand of `[]` may be
    ///   the array, [expr.sub]/2);
    /// - class member access with `.` naming a non-static data member of
    ///   non-reference type (a reference member denotes what it was
    ///   bound to);
    /// - a pointer-to-member operation `.*` whose right operand points
    ///   to a data member;
    /// - a `const_cast`, `static_cast`, `dynamic_cast` or
    ///   `reinterpret_cast` (or a cast notation performing one), and the
    ///   implicit glvalue conversions, that convert without a
    ///   user-defined conversion to a glvalue designating the operand's
    ///   object, its complete object or a subobject (no-op/qualification,
    ///   derived-to-base, base-to-derived, dynamic, and reference
    ///   reinterpretation);
    /// - both the second and third operands of a glvalue conditional
    ///   expression (only the GNU `a ?: b`'s third: its second is the
    ///   saved condition, which neither GCC nor clang extends);
    /// - the right operand of a glvalue comma expression.
    pub(crate) fn extension_operands(&self, e: ExprId) -> ExtensionOperands {
        let ex = &self.ast.exprs;
        let n = *ex.get(e);
        match n.kind() {
            ExprKind::ParenExpr | ExprKind::ExprWithCleanups | ExprKind::ConstantExpr => {
                ExtensionOperands::One(ex.operand(e))
            }
            k if k.is_cast() => {
                let s = ex.operand(e);
                let glvalue =
                    n.value_category().is_glvalue() && ex.get(s).value_category().is_glvalue();
                match ex.cast_kind(e) {
                    CastKind::NoOp | CastKind::DerivedToBase | CastKind::UncheckedDerivedToBase => {
                        ExtensionOperands::One(s)
                    }
                    CastKind::BaseToDerived | CastKind::Dynamic | CastKind::LValueBitCast
                        if glvalue =>
                    {
                        ExtensionOperands::One(s)
                    }
                    _ => ExtensionOperands::None,
                }
            }
            ExprKind::MemberExpr if !n.has(ExprFlags::ARROW) => {
                let m = ex.decl(e);
                let mty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                if self.kind_of(m) == DeclKind::Field && !self.ast.types.is_reference(mty) {
                    ExtensionOperands::One(ex.operand(e))
                } else {
                    ExtensionOperands::None
                }
            }
            ExprKind::ArraySubscriptExpr => {
                for side in ex.operands(e) {
                    let mut b = side;
                    while ex.get(b).kind() == ExprKind::ParenExpr {
                        b = ex.operand(b);
                    }
                    if ex.get(b).kind() == ExprKind::ImplicitCastExpr
                        && ex.cast_kind(b) == CastKind::ArrayToPointerDecay
                    {
                        return ExtensionOperands::One(ex.operand(b));
                    }
                }
                ExtensionOperands::None
            }
            ExprKind::BinaryOperator => match ex.binary_op(e) {
                BinaryOp::Comma => ExtensionOperands::One(ex.operands(e)[1]),
                // A `.*` with a pointer to member function is only ever
                // called, never bound.
                BinaryOp::PtrMemD if n.value_category().is_glvalue() => {
                    ExtensionOperands::One(ex.operands(e)[0])
                }
                _ => ExtensionOperands::None,
            },
            ExprKind::ConditionalOperator if n.value_category().is_glvalue() => {
                ExtensionOperands::Two(ex.cond_arms(e))
            }
            ExprKind::BinaryConditionalOperator if n.value_category().is_glvalue() => {
                let [_, _, _, f] = ex.binary_conditional_operands(e, &self.ast.lists);
                ExtensionOperands::One(f)
            }
            _ => ExtensionOperands::None,
        }
    }

    /// The temporaries a reference initialized by the glvalue `e` binds
    /// (through the forms of [`Sema::extension_operands`],
    /// [class.temporary]/6), followed by those bound by the reference
    /// members of an aggregate temporary.
    fn temporaries_bound_by(
        &mut self,
        e: ExprId,
        context: ExtensionContext,
        out: &mut Vec<ExprId>,
    ) {
        self.extension_walk(ExtensionStep::Bound(e), context, out);
    }

    /// The temporaries bound by the reference members of the aggregate
    /// prvalue `e` (an `InitListExpr` or parenthesized aggregate
    /// initialization, through no-op casts), or by the captures of a
    /// *lambda-expression*, recursively. [`ExtensionContext`] says which
    /// of them the variable extends.
    fn temporaries_in_aggregate(
        &mut self,
        e: ExprId,
        context: ExtensionContext,
        out: &mut Vec<ExprId>,
    ) {
        self.extension_walk(ExtensionStep::Aggregate(e), context, out);
    }

    /// The walk of [`Sema::temporaries_bound_by`] and
    /// [`Sema::temporaries_in_aggregate`], in preorder (a temporary
    /// before the ones its aggregate's reference members bind; operands
    /// left to right), on an explicit stack: a binding of any depth is
    /// followed to its temporaries (WP-3292: below 256 levels they were
    /// not extended).
    fn extension_walk(
        &mut self,
        root: ExtensionStep,
        context: ExtensionContext,
        out: &mut Vec<ExprId>,
    ) {
        use ExtensionStep::{Aggregate, Bound};
        let mut todo = vec![(root, context)];
        // Pushed in reverse, so that they are visited in order.
        let mut next: Vec<ExtensionStep> = Vec::new();
        while let Some((step, context)) = todo.pop() {
            let (Bound(e) | Aggregate(e)) = step;
            let n = *self.ast.exprs.get(e);
            let array = self.ast.types.is_array(n.ty());
            let context = context.reached_by(step);
            let context = if self.is_written_list(e) {
                context.within_written_list()
            } else {
                context.within(n.kind(), array, self.clang_compat)
            };
            match step {
                Bound(e) => self.bound_step(e, context, out, &mut next),
                Aggregate(e) => self.aggregate_step(e, context, &mut next),
            }
            todo.extend(next.drain(..).rev().map(|s| (s, context)));
        }
    }

    /// Whether `e` is a written `T{...}` or `T(...)` that initializes an
    /// aggregate. `T(c ? T{...} : T{...})` is none: its operand is the
    /// object.
    fn is_written_list(&self, e: ExprId) -> bool {
        if self.ast.exprs.get(e).kind() != ExprKind::CXXFunctionalCastExpr {
            return false;
        }
        let mut x = self.ast.exprs.operand(e);
        if self.ast.exprs.get(x).kind() == ExprKind::CXXBindTemporaryExpr {
            x = self.ast.exprs.operand(x);
        }
        matches!(
            self.ast.exprs.get(x).kind(),
            ExprKind::InitListExpr | ExprKind::CXXParenListInitExpr
        )
    }

    /// One node of [`Sema::temporaries_bound_by`]: `e`'s temporary
    /// recorded if `context` lets the variable extend it, the operands to
    /// visit (in order) on `next`.
    fn bound_step(
        &mut self,
        e: ExprId,
        context: ExtensionContext,
        out: &mut Vec<ExprId>,
        next: &mut Vec<ExtensionStep>,
    ) {
        match self.extension_operands(e) {
            ExtensionOperands::One(x) => return next.push(ExtensionStep::Bound(x)),
            ExtensionOperands::Two([t, f]) => {
                return next.extend([ExtensionStep::Bound(t), ExtensionStep::Bound(f)]);
            }
            ExtensionOperands::None => {}
        }
        match self.ast.exprs.get(e).kind() {
            ExprKind::MaterializeTemporaryExpr => {
                if context.extended && self.ast.exprs.lifetime_extended_temporary(e).is_none() {
                    out.push(e);
                }
                next.push(ExtensionStep::Aggregate(self.ast.exprs.operand(e)));
            }
            ExprKind::CXXDefaultInitExpr => {
                if let Some(r) = self.rebuilt_default_init(e) {
                    next.push(ExtensionStep::Bound(r));
                }
            }
            _ => {}
        }
    }

    /// The next steps of [`Sema::temporaries_in_aggregate`] at the
    /// *lambda-expression* `e`: what its captures bind lives as long as
    /// the closure object ([expr.prim.lambda.capture]/6: a reference
    /// init-capture declares a reference variable whose lifetime ends
    /// with the closure object's). A by-copy capture is a member like an
    /// aggregate's: `[z = Agg{mk()}]` holds what `Agg`'s reference
    /// member binds, a nested closure what its own captures bind.
    fn closure_steps(&self, e: ExprId, next: &mut Vec<ExtensionStep>) {
        let data = self.ast.exprs.lambda(e);
        let Some(inits) = data.inits else { return };
        let inits = self.ast.lists.iter::<ExprId>(inits);
        next.extend(data.captures.iter().zip(inits).filter(|(c, _)| c.init).map(|(c, i)| {
            if c.kind == CaptureKind::ByRef {
                ExtensionStep::Bound(i)
            } else {
                ExtensionStep::Aggregate(i)
            }
        }));
    }

    /// Whether `ty` is a closure type.
    fn is_closure_type(&self, ty: QualType) -> bool {
        self.ast.types.as_record(ty).is_some_and(|r| self.ast.closure_lambda(r).is_some())
    }

    /// One node of [`Sema::temporaries_in_aggregate`]: the operands to
    /// visit (in order) on `next`.
    fn aggregate_step(
        &mut self,
        e: ExprId,
        context: ExtensionContext,
        next: &mut Vec<ExtensionStep>,
    ) {
        use ExtensionStep::{Aggregate, Bound};
        let n = *self.ast.exprs.get(e);
        match n.kind() {
            ExprKind::LambdaExpr => self.closure_steps(e, next),
            // A prvalue that is the value of a comma expression,
            // `__extension__`, `_Generic` or `__builtin_choose_expr`
            // initializes the object itself ([basic.lval]/2). clang takes
            // it so for a closure and inside an init-capture, not for the
            // aggregate a variable is initialized from.
            ExprKind::BinaryOperator
                if self.ast.exprs.binary_op(e) == BinaryOp::Comma
                    && (context.captured || self.is_closure_type(n.ty())) =>
            {
                next.push(Aggregate(self.ast.exprs.operands(e)[1]));
            }
            ExprKind::UnaryOperator
                if self.ast.exprs.unary_op(e) == UnaryOp::Extension
                    && (context.captured || self.is_closure_type(n.ty())) =>
            {
                next.push(Aggregate(self.ast.exprs.operand(e)));
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if context.captured || self.is_closure_type(n.ty()) =>
            {
                next.extend(self.ast.exprs.selected_operand(e).map(Aggregate));
            }
            ExprKind::ParenExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ConstantExpr => {
                next.push(Aggregate(self.ast.exprs.operand(e)));
            }
            k if k.is_cast() && self.ast.exprs.cast_kind(e) == CastKind::NoOp => {
                next.push(Aggregate(self.ast.exprs.operand(e)));
            }
            // Both arms of a prvalue conditional (clang's
            // `visitLocalsRetainedByInitializer`).
            ExprKind::ConditionalOperator => {
                let [t, f] = self.ast.exprs.cond_arms(e);
                next.extend([Aggregate(t), Aggregate(f)]);
            }
            // The backing array of a `std::initializer_list` is extended
            // like a reference bound to it ([dcl.init.list]/6).
            ExprKind::CXXStdInitializerListExpr => {
                next.push(Bound(self.ast.exprs.operand(e)));
            }
            // Only an aggregate or a `std::initializer_list` member can
            // hold a temporary its initializer extends.
            ExprKind::CXXDefaultInitExpr
                if self.ast.types.as_record(n.ty()).is_some()
                    || self.ast.types.is_array(n.ty()) =>
            {
                if let Some(r) = self.rebuilt_default_init(e) {
                    next.push(Aggregate(r));
                }
            }
            ExprKind::InitListExpr | ExprKind::CXXParenListInitExpr => {
                let list = if n.kind() == ExprKind::InitListExpr {
                    self.ast.exprs.init_list_inits(e)
                } else {
                    self.ast.exprs.paren_list_inits(e)
                };
                let inits: Vec<ExprId> = self.ast.lists.iter::<ExprId>(list).collect();
                if self.ast.types.is_array(n.ty()) {
                    next.extend(inits.into_iter().map(Aggregate));
                    return;
                }
                let Some(r) = self.ast.types.as_record(n.ty()) else { return };
                // The initializers follow the bases, then the fields
                // ([dcl.init.aggr]/2); a union has one.
                let def = self.ast.definition(r).unwrap_or(r);
                let nbases = self.ast.decls.bases(def, &self.ast.lists).count();
                let mut fields = self.init_fields(r);
                if n.kind() == ExprKind::InitListExpr
                    && let Some(f) = self.ast.exprs.init_list(e).union_field
                {
                    fields = vec![f];
                }
                for (i, &init) in inits.iter().enumerate() {
                    if i < nbases {
                        next.push(Aggregate(init));
                        continue;
                    }
                    let Some(&f) = fields.get(i - nbases) else { break };
                    let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                    if self.ast.types.is_reference(fty) {
                        next.push(Bound(init));
                    } else {
                        next.push(Aggregate(init));
                    }
                }
            }
            _ => {}
        }
    }
}

/// A node of [`Sema::extension_walk`]: a glvalue a reference binds
/// ([`Sema::temporaries_bound_by`]) or an aggregate prvalue whose
/// reference members bind ([`Sema::temporaries_in_aggregate`]).
#[derive(Clone, Copy, Debug)]
enum ExtensionStep {
    Bound(ExprId),
    Aggregate(ExprId),
}

/// Where in an initializer [`Sema::extension_walk`] is, for the exception
/// of [class.temporary]/6: a temporary bound to a reference element of an
/// aggregate of class type initialized from a parenthesized
/// *expression-list* persists to the end of the full-expression.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts about the enclosing nodes")]
struct ExtensionContext {
    /// The variable has automatic storage duration.
    automatic: bool,
    /// The variable extends what is bound here: not in an element of a
    /// class's parenthesized list, at any depth, but again in a default
    /// member initializer such a list uses (as clang; GCC does not).
    extended: bool,
    /// Only the variable's own braces enclose this: no `T{...}` or
    /// `T(...)`, no class's parenthesized list. A `T{...}` where
    /// [`Self::arm`] holds counts as braces.
    own_braces: bool,
    /// In an array's parenthesized list, with neither a reference binding
    /// nor a conditional in between.
    paren_array: bool,
    /// A reference binds this or what encloses it.
    bound: bool,
    /// In an arm of a prvalue conditional or in an init-capture, of an
    /// object that no reference binds: clang visits a written `T{...}`
    /// there again, like a braced list.
    arm: bool,
    /// In a default member initializer.
    default_init: bool,
    /// In an init-capture.
    captured: bool,
}

impl ExtensionContext {
    /// The context of the initializer of a variable of storage duration
    /// `storage`.
    fn written(storage: StorageDuration) -> Self {
        Self {
            automatic: storage == StorageDuration::Automatic,
            extended: true,
            own_braces: true,
            paren_array: false,
            bound: false,
            arm: false,
            default_init: false,
            captured: false,
        }
    }

    /// The context of the node `step` leads to. What a reference binds in
    /// an element of an array's parenthesized list is no written element:
    /// `Agg x[1]({RY(mk())})`, `RA x[1]({Agg{mk()}, 1})` extend.
    fn reached_by(self, step: ExtensionStep) -> Self {
        match step {
            ExtensionStep::Bound(_) => Self { paren_array: false, bound: true, ..self },
            ExtensionStep::Aggregate(_) => self,
        }
    }

    /// The context inside a written `T{...}` or `T(...)`
    /// ([`Sema::is_written_list`]). `Agg x[2](Agg{mk()}, Agg{mk()})`: clang
    /// and GCC end the temporaries of such an element early, also inside an
    /// element's braces.
    fn within_written_list(self) -> Self {
        if self.default_init {
            return self;
        }
        Self {
            extended: self.extended && !self.paren_array,
            own_braces: self.own_braces && self.arm,
            ..self
        }
    }

    /// The context of the operands of a node of kind `kind` met in `self`,
    /// of array type if `array`.
    fn within(self, kind: ExprKind, array: bool, clang_compat: u32) -> Self {
        match kind {
            ExprKind::LambdaExpr => Self { captured: true, arm: self.arm || !self.bound, ..self },
            // A static closure captures `D(1)`, whose member initializer
            // binds a temporary: no compiler extends that one, and clang
            // extends `D{1}`'s from 20 on.
            ExprKind::CXXDefaultInitExpr if self.captured && !self.automatic => {
                Self { extended: self.extended && clang_compat >= 20, default_init: true, ..self }
            }
            ExprKind::CXXDefaultInitExpr => Self { extended: true, default_init: true, ..self },
            // clang extends through both arms, `Agg x[1](c ? Agg{mk()} :
            // Agg{mk()})` too.
            ExprKind::ConditionalOperator => {
                Self { paren_array: false, arm: self.arm || !self.bound, ..self }
            }
            // An array is no aggregate of class type: its braced elements'
            // temporaries are extended.
            ExprKind::CXXParenListInitExpr if array => Self { paren_array: true, ..self },
            // `struct S { int k; Agg a = Agg(mk()); }; S x{1};`: clang 20+
            // extends what the rebuilt member initializer binds.
            ExprKind::CXXParenListInitExpr
                if self.default_init && self.own_braces && clang_compat >= 20 =>
            {
                self
            }
            ExprKind::CXXParenListInitExpr => Self { extended: false, own_braces: false, ..self },
            _ => self,
        }
    }
}

/// What [`Sema::extension_operands`] passes lifetime extension on to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ExtensionOperands {
    /// Not one of the forms of [class.temporary]/6.
    None,
    /// The operand of parentheses, a member access, a subscript, a cast,
    /// a `.*` or a comma.
    One(ExprId),
    /// The second and third operands of a glvalue conditional.
    Two([ExprId; 2]),
}
