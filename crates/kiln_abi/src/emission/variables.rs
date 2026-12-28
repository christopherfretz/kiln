//! Variable linkage decisions shared with object generation.
use super::const_or_pure::ConstOrPure;
use kiln_ast::decl::{DeclFlags, DeclKind, TemplLinkKind, TlsKind};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp, ValueCategory};
use kiln_ast::modules::UnitKind;
use kiln_ast::side_effects;
use kiln_ast::templates::SpecKind;
use kiln_ast::{DeclId, ExprId, StmtId};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;

use super::Emit;
use crate::mangle;

/// How a variable instantiation is emitted, before considering an extern
/// template declaration or an imported owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableInstantiation {
    /// An explicit instantiation definition (`weak_odr`).
    Explicit,
    /// An implicit instantiation (`linkonce_odr`).
    Implicit,
}

/// What [`Emit::side_effects`] takes for the operand of
/// `__builtin_constant_p`: see [`Emit::may_have_side_effects_outside_bodies`].
struct ConstantPOperand<'a> {
    bodies: &'a mut Vec<StmtId>,
    const_or_pure: &'a mut ConstOrPure,
    sm: Option<&'a SourceManager>,
    std_builtin: &'a dyn Fn(DeclId) -> bool,
}

impl Emit<'_> {
    /// For the extending variable `vfirst` of a lifetime-extended
    /// temporary: `Some(true)` when an imported named-module unit defines
    /// it, `Some(false)` when this unit, a module unit other units can
    /// import, does; then the temporary is one external symbol rather than
    /// a copy per unit (clang 22 makes it `internal` in the module unit and
    /// `available_externally` in an importer, which then fails to link;
    /// WP-1653). `None` otherwise, and for an internal, inline, templated
    /// or `thread_local` variable.
    pub fn module_shared_temporary(&self, vfirst: DeclId, static_local: bool) -> Option<bool> {
        let ast = self.ast;
        let mt = &ast.modules;
        if !mt.active {
            return None;
        }
        let owner = mt.owner(vfirst);
        if !owner.purview
            || static_local
            || mangle::is_internal_symbol(ast, vfirst)
            || self.var_is_inline(vfirst)
            || self.var_instantiation_linkage(vfirst).is_some()
            || ast.decls.var(vfirst).is_some_and(|v| v.spec.tls() != TlsKind::None)
        {
            return None;
        }
        if mt.is_imported_named_unit(owner.unit) {
            return Some(true);
        }
        let importable = owner.unit == 0
            && mt.units.first().is_some_and(|u| {
                u.kind.is_interface() || u.kind == UnitKind::PartitionImplementation
            });
        importable.then_some(false)
    }

    /// Any redeclaration with an inline specifier, including an implied one.
    pub fn var_is_inline(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.is_inline()))
    }

    /// An inline variable with a redundant out-of-class constexpr definition.
    pub fn var_strong_inline(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        let spec = |r: DeclId| ast.decls.var(r).map(|x| x.spec).unwrap_or_default();
        let written = |r: DeclId| spec(r).is_inline() && !spec(r).is_inline_implied();
        let record =
            |c: DeclId| ast.decls.get(c).kind().payload() == kiln_ast::decl::PayloadClass::Record;
        if !self.var_is_inline(d)
            || written(first)
            || !ast.decls.get(first).ctx().is_some_and(record)
        {
            return false;
        }
        let constexpr_first = spec(first).is_constexpr();
        ast.redecls_of(d).any(|r| {
            let file = ast.decls.lexical_ctx(r).is_some_and(|l| {
                matches!(
                    ast.decls.get(l).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            });
            file && !written(r) && (spec(r).is_constexpr() || constexpr_first)
        })
    }

    /// Whether emission is deferred absent a use, initializer side effect or retention.
    pub fn discardable_var(&self, d: DeclId) -> bool {
        // clang `DeclMustBeEmitted`: a `Strong` inline variable is
        // emitted where it is defined, internal or not. An instantiated
        // out-of-class redeclaration (`template<class T> constexpr int B<T>::n;`)
        // stays discardable until odr-used, whereas a user-written top-level
        // redundant redeclaration (`constexpr int O<char>::I<int>::c;`) is emitted.
        let first = self.ast.first(d);
        let written_redecl = self.ast.redecls_of(first).any(|r| {
            r != first && !self.ast.is_in_class_static(r) && self.ast.instantiated_from(r).is_none()
        });
        if self.var_strong_inline(d)
            && (self.var_instantiation_linkage(first).is_none() || written_redecl)
        {
            return false;
        }
        // An explicit instantiation definition is emitted, inline or internal
        // (clang `DeclMustBeEmitted`: `TSK_ExplicitInstantiationDefinition`).
        let inst = self.var_instantiation_linkage(first);
        if inst == Some(VariableInstantiation::Explicit) {
            return false;
        }
        if mangle::is_internal_symbol(self.ast, d) {
            return true;
        }
        self.var_is_inline(d) || inst == Some(VariableInstantiation::Implicit)
    }

    /// Whether code generation's walk of the translation unit reaches a
    /// definition of variable `d` (`Cg::emit_members`,
    /// `Cg::emit_class_members`), used or not. An implicit specialization of
    /// a class template is in no member list, so its members are reached
    /// only where they are defined outside it.
    pub fn walk_reaches_var(&self, d: DeclId) -> bool {
        self.ast.redecls_of(d).any(|r| self.ast.is_var_definition(r) && self.listed(r))
    }

    /// Whether `d` and each context around it is in its context's member
    /// list, up to the translation unit.
    fn listed(&self, d: DeclId) -> bool {
        let decls = &self.ast.decls;
        let mut at = d;
        while let Some(ctx) = decls.lexical_ctx(at) {
            let n = decls.get(at);
            if n.has(DeclFlags::INVALID)
                || n.has(DeclFlags::DEPENDENT_CTX)
                || n.next().is_none()
                    && decls.member_list(ctx).and_then(|members| members.last) != Some(at)
            {
                return false;
            }
            at = ctx;
        }
        true
    }

    /// The variable instantiation kind used to choose object linkage.
    pub fn var_instantiation_linkage(&self, first: DeclId) -> Option<VariableInstantiation> {
        let ast = self.ast;
        let explicit = |k: SpecKind| k == SpecKind::ExplicitInstantiationDefinition;
        match ast.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                let m = ast.templates.member_spec(i)?;
                if m.kind == SpecKind::ExplicitSpecialization
                    || ast.has_written_out_of_class_member_def(first)
                {
                    return None;
                }
                if explicit(m.kind)
                    || self.ast.governing_explicit_inst_kind_compat(first, self.o.clang_compat)
                        == Some(SpecKind::ExplicitInstantiationDefinition)
                {
                    Some(VariableInstantiation::Explicit)
                } else {
                    Some(VariableInstantiation::Implicit)
                }
            }
            Some((TemplLinkKind::Specialization, _)) => match ast.spec_info(first)?.1.kind {
                SpecKind::ExplicitSpecialization
                    if ast.class_scope_specialization_pattern(first).is_some() =>
                {
                    Some(VariableInstantiation::Implicit)
                }
                SpecKind::ExplicitSpecialization => None,
                k if explicit(k) => Some(VariableInstantiation::Explicit),
                _ => Some(VariableInstantiation::Implicit),
            },
            _ => None,
        }
    }

    /// Whether the initializer has a possible side effect before constant
    /// folding (clang `Expr::HasSideEffects` with possible effects). A
    /// default member initializer, a default argument and a lambda's
    /// captures are evaluated where they are used, although the using
    /// expression does not own them ([`kiln_ast::expr::ExprArena::children`]).
    pub fn may_have_side_effects(&self, e: ExprId) -> bool {
        self.side_effects(e, false, None)
    }

    /// [`Emit::may_have_side_effects`] of the operand of
    /// `__builtin_constant_p`: a call to a `const` or `pure` function is no
    /// effect by itself, its arguments may be (clang `Expr::HasSideEffects`),
    /// and the caller looks at the bodies of statement expressions, which
    /// are added to `bodies`. `const_or_pure` is kept for the unit,
    /// and `sm` places the tokens of macros for it;
    /// `std_builtin` says whether a function is one of the standard library
    /// clang has as a `const` builtin.
    pub fn may_have_side_effects_outside_bodies(
        &self,
        e: ExprId,
        bodies: &mut Vec<StmtId>,
        const_or_pure: &mut ConstOrPure,
        sm: Option<&SourceManager>,
        std_builtin: &dyn Fn(DeclId) -> bool,
    ) -> bool {
        self.side_effects(
            e,
            false,
            Some(ConstantPOperand { bodies, const_or_pure, sm, std_builtin }),
        )
    }

    /// Whether `x` is a call that names a function that is `const` or `pure`
    /// by a declaration visible there, or by clang's table for a builtin
    /// (sema gives a builtin's declaration the attributes).
    fn calls_const_or_pure(&self, x: ExprId, operand: &mut ConstantPOperand<'_>) -> bool {
        let ast = self.ast;
        let exprs = &ast.exprs;
        if !matches!(
            exprs.get(x).kind(),
            ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral
        ) {
            return false;
        }
        // clang `Expr::getReferencedDeclOfCallee`.
        let mut c = exprs.callee(x);
        let f = loop {
            c = match exprs.get(c).kind() {
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => exprs.operand(c),
                ExprKind::SubstNonTypeTemplateParmExpr => exprs.subst_replacement(c),
                ExprKind::UnaryOperator
                    if matches!(
                        exprs.unary_op(c),
                        UnaryOp::Deref | UnaryOp::AddrOf | UnaryOp::Plus | UnaryOp::Extension
                    ) =>
                {
                    exprs.operand(c)
                }
                ExprKind::GenericSelectionExpr | ExprKind::ChooseExpr => {
                    let Some(e) = exprs.selected_operand(c) else { return false };
                    e
                }
                ExprKind::BinaryOperator if exprs.binary_op(c).is_ptr_mem() => exprs.operands(c)[1],
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => break exprs.decl(c),
                _ => return false,
            }
        };
        (operand.std_builtin)(f) || operand.const_or_pure.contains(ast, operand.sm, f)
    }

    /// Whether clang sees a possible side effect when deciding where it
    /// emits the variable (spec/ast.md §25.1). A const or pure function
    /// counts only through its arguments. An offsetof index is ignored.
    pub fn may_have_side_effects_in_clang(&self, e: ExprId) -> bool {
        self.side_effects(e, true, None)
    }

    /// Without `operand` a statement expression is an effect, and outside clang mode so is a
    /// call to a `const` or `pure` function.
    fn side_effects(
        &self,
        e: ExprId,
        clang: bool,
        mut operand: Option<ConstantPOperand<'_>>,
    ) -> bool {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let mut stack = vec![e];
        // A field's initializer is shared by its uses: looked at once.
        let mut fields: FxHashSet<DeclId> = FxHashSet::default();
        while let Some(x) = stack.pop() {
            match exprs.get(x).kind() {
                ExprKind::UnaryOperator if exprs.unary_op(x).is_inc_dec() => return true,
                ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator
                    if exprs.binary_op(x).is_assignment() =>
                {
                    return true;
                }
                ExprKind::CXXDefaultInitExpr => {
                    let field = exprs.default_init_field(x);
                    if !fields.insert(field) {
                        continue;
                    }
                    match ast.decls.field(field).and_then(|f| f.init) {
                        Some(init) => stack.push(init),
                        None => return true,
                    }
                }
                ExprKind::CXXDefaultArgExpr => {
                    match ast.decls.param(exprs.default_arg_param(x)).and_then(|p| p.default_arg) {
                        Some(arg) => stack.push(arg),
                        None => return true,
                    }
                }
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                    let Some(chosen) = exprs.selected_operand(x) else { return true };
                    stack.push(chosen);
                }
                // [expr.dynamic.cast]/9: a failed cast to a reference throws.
                ExprKind::CXXDynamicCastExpr
                    if exprs.cast_kind(x) == CastKind::Dynamic
                        && exprs.get(x).value_category() != ValueCategory::PRValue =>
                {
                    return true;
                }
                ExprKind::StmtExpr => match &mut operand {
                    Some(o) => o.bodies.push(exprs.stmt_expr_body(x)),
                    None => return true,
                },
                _ if operand.as_mut().is_some_and(|o| self.calls_const_or_pure(x, o)) => {
                    exprs.children_into(x, &ast.lists, &mut stack);
                }
                // Without `operand` every call, also one to a `const` or
                // `pure` function: clang drops a variable initialized by
                // one, but which declaration the attribute is from is not
                // decided well enough here to lose an initialization over it.
                // The destructor of a temporary bound here is one too.
                ExprKind::CXXBindTemporaryExpr
                | ExprKind::VAArgExpr
                | ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral => {
                    if !clang || !side_effects::calls_const_or_pure(ast, x) {
                        return true;
                    }
                    exprs.children_into(x, &ast.lists, &mut stack);
                }
                ExprKind::CXXNewExpr
                | ExprKind::CXXDeleteExpr
                | ExprKind::AtomicExpr
                | ExprKind::CXXThrowExpr
                | ExprKind::CoawaitExpr
                | ExprKind::CoyieldExpr => return true,
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    let ctor = exprs.constructor(x);
                    if ast.decls.function(ctor).is_none_or(|f| !f.spec.is_trivial()) {
                        return true;
                    }
                    exprs.children_into(x, &ast.lists, &mut stack);
                }
                ExprKind::ExprWithCleanups if exprs.cleanups_have_side_effects(x) => return true,
                // An array compound literal is destroyed too, though no
                // temporary is bound to it (clang binds one).
                ExprKind::CompoundLiteralExpr
                    if exprs.get(x).value_category() == ValueCategory::PRValue
                        && ast.needs_destruction(exprs.get(x).ty()) =>
                {
                    return true;
                }
                ExprKind::CXXTypeidExpr if exprs.typeid_potentially_evaluated(x) => return true,
                // A volatile read is a side effect ([intro.execution]/7):
                // `static int d = src;` with `extern volatile int src;`
                // is emitted (LLVM's anchor idiom pulls in an archive
                // member through it).
                ExprKind::ImplicitCastExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXReinterpretCastExpr
                    if exprs.cast_kind(x) == CastKind::LValueToRValue
                        && ast
                            .types
                            .effective_quals(exprs.get(exprs.operand(x)).ty())
                            .is_volatile() =>
                {
                    return true;
                }
                ExprKind::OffsetOfExpr if clang => {}
                // Not evaluated (a `CXXTypeidExpr` here is not potentially
                // evaluated); the body of a lambda is not either.
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::RequiresExpr => {}
                _ => exprs.children_into(x, &ast.lists, &mut stack),
            }
        }
        false
    }
}
