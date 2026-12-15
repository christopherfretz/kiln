//! Variable linkage decisions shared with object generation.
use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::expr::{CastKind, ExprKind};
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

    /// Whether the initializer has a possible side effect before constant folding.
    pub fn may_have_side_effects(&self, e: ExprId) -> bool {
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
                | ExprKind::UserDefinedLiteral
                | ExprKind::CXXNewExpr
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
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::LambdaExpr
                | ExprKind::RequiresExpr => {}
                _ => exprs.children_into(x, &ast.lists, &mut stack),
            }
        }
        false
    }
}
