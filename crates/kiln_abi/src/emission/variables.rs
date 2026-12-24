//! Variable linkage decisions shared with object generation.
use kiln_ast::decl::{DeclKind, TemplLinkKind, TlsKind};
use kiln_ast::expr::{CastKind, ExprKind, ValueCategory};
use kiln_ast::modules::UnitKind;
use kiln_ast::side_effects;
use kiln_ast::templates::SpecKind;
use kiln_ast::{DeclId, ExprId};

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

    /// Whether other object files can define variable `d` too: this unit
    /// emits its storage with `linkonce_odr`, `weak_odr` or `weak` linkage.
    /// An inline or instantiated variable, one that is GNU `weak`, and a
    /// static local of a function that is any of them; not one with internal
    /// linkage or in a function with internal linkage. The linker keeps one
    /// of the objects, whoever wrote it, so its initialization has to agree
    /// with the others' (spec/ast.md §25.1).
    pub fn shared_storage(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut local = false;
        let mut c = ast.decls.get(d).ctx();
        while let Some(x) = c {
            let n = ast.decls.get(x);
            if n.kind().is_function() {
                local = true;
                if self.shared_function(x) {
                    return true;
                }
            }
            c = n.ctx();
        }
        let first = ast.first(d);
        !local
            && !mangle::is_internal_symbol(ast, d)
            && (self.var_is_inline(d)
                || self.var_instantiation_linkage(first).is_some()
                || ast.is_weak_decl(first))
    }

    /// Whether other object files can define function `x` too.
    fn shared_function(&self, x: DeclId) -> bool {
        use super::{Always, Emission, OnUse};
        matches!(
            self.definition(x),
            Emission::OnUse(OnUse::Inline | OnUse::NotUserProvided | OnUse::ImplicitInstantiation)
                | Emission::Always(Always::WeakOdr | Always::Weak)
        )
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

    /// Whether evaluating initializer `e` may have a side effect, before any
    /// constant folding: whether the variable is emitted though nothing uses
    /// it. Calls of `const` and `pure` functions count, unlike in
    /// [`Self::may_have_side_effects_in_clang`].
    pub fn may_have_side_effects(&self, e: ExprId) -> bool {
        self.side_effects(e, false)
    }

    /// clang's `Expr::HasSideEffects` with its possible effects, which
    /// decides where clang emits the variable (spec/ast.md §25.1). It differs
    /// from [`Self::may_have_side_effects`] where clang sees no effect: a call
    /// of a function declared `const` or `pure`, whose arguments count all
    /// the same, an operand that `_Generic` or `__builtin_choose_expr` does
    /// not select, and the index of an `offsetof`. Neither looks at a
    /// default member initializer, where clang does (WP-5909).
    pub fn may_have_side_effects_in_clang(&self, e: ExprId) -> bool {
        self.side_effects(e, true)
    }

    fn side_effects(&self, e: ExprId, clang: bool) -> bool {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match exprs.get(x).kind() {
                ExprKind::UnaryOperator if exprs.unary_op(x).is_inc_dec() => return true,
                ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator
                    if exprs.binary_op(x).is_assignment() =>
                {
                    return true;
                }
                ExprKind::CallExpr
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
                ExprKind::CXXTypeidExpr if exprs.typeid_potentially_evaluated(x) => return true,
                // A `dynamic_cast` to a reference can throw.
                ExprKind::CXXDynamicCastExpr
                    if exprs.cast_kind(x) == CastKind::Dynamic
                        && exprs.get(x).value_category() != ValueCategory::PRValue =>
                {
                    return true;
                }
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr if clang => {
                    stack.extend(exprs.selected_operand(x));
                }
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
                // Operands that are not evaluated. The captures of a lambda
                // are: they are its children.
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::RequiresExpr => {}
                _ => exprs.children_into(x, &ast.lists, &mut stack),
            }
        }
        false
    }
}
