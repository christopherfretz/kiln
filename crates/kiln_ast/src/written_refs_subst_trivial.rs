//! Whether a constraint can make a selection that has no token
//! (spec/ast.md §18.14.4, §18.15): the half of
//! [`WrittenRefs::is_delegation_trivial`](crate::written_refs::WrittenRefs::is_delegation_trivial)
//! that the written names and operators of a region do not answer.
//!
//! A range-based `for`, a conversion to `bool`, an initialisation, a
//! new-expression or a coroutine selects functions where nothing is
//! written, so no region entry stands for them, and a lookup that fails
//! leaves no record either. The walk is a list of what can NOT select:
//! any other form counts as one that can, so an expression kind added
//! later fails closed (the wildcard arm of [`expr_can_select`]).

use super::SubstDelegation;
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, TemplLink};
use crate::expr::{BinaryOp, ExprKind, TraitKind, TypeTrait, TypeidOperand};
use crate::ids::{ArgListId, DeclId, ExprId, QualType};
use crate::types::{ArgView, TypeFlags, TypeView};

/// How many expressions the walk reads before it gives up (and reports
/// that the constraint can select).
const MAX_EXPRS: usize = 4096;

/// Whether the constraints of `d` (a template, a partial specialization or
/// a function: its parameters' constraints, its head's requires-clause, its
/// trailing requires-clause; a concept's constraint-expression) can make a
/// token-less selection that depends on the template arguments. True also
/// when no constraint is found. `key` is the check asked about; `d` its
/// written declaration; `named`: what a form with a token of its own counts
/// for.
pub(super) fn constraints_can_select(
    ast: &Ast,
    d: DeclId,
    key: SubstDelegation,
    named: Named,
) -> bool {
    let mut work: Vec<ExprId> = Vec::new();
    let mut lists = Vec::new();
    if let Some(info) = ast.template_info(d) {
        work.extend(info.constraint);
        lists.push(info.params);
        if let Some(p) = info.pattern {
            work.extend(ast.templates.trailing_requires.get(p).copied());
        }
    }
    if let Some((_, partial)) = ast.partial_spec_info(d) {
        lists.push(partial.params);
    }
    for l in lists {
        let l = ast.templates.param_list(l);
        let params = ast.lists.iter::<DeclId>(l.params);
        work.extend(params.filter_map(|p| ast.template_parm(p).and_then(|i| i.constraint)));
        work.extend(l.requires);
    }
    work.extend(ast.templates.trailing_requires.get(d).copied());
    if work.is_empty() {
        return true;
    }
    let whole = args_are_whole(ast, key.args, 0) && outer_args_are_whole(ast, key.template);
    let mut seen = 0;
    while let Some(e) = work.pop() {
        seen += 1;
        if seen > MAX_EXPRS || expr_can_select(ast, e, whole, named) {
            return true;
        }
        ast.exprs.children_into(e, &ast.lists, &mut work);
        ast.expr_written_exprs(e, &mut work);
        if let Some(r) = ast.requires_of(e) {
            for p in ast.lists.iter::<DeclId>(r.params) {
                ast.decl_written_exprs(p, &mut work);
            }
        }
    }
    false
}

/// How the walk takes a form whose own selection is made at a token (a
/// name, an operator, a concept-id).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    /// As one that can select: the region has no entry, so none is expected.
    Selects,
    /// As one that cannot where a region entry answers for the selection,
    /// found or failed ([`selects_at_a_token`]). Its operands are still read.
    Accounted,
}

/// Whether the selection of `e` itself is made at a written name or
/// operator that substitution looks up, so that a region entry answers for
/// it, found or failed.
///
/// These have no such entry, and only the conversions of the operands are
/// left to select, of which a failed one leaves no row:
/// - a call of a function, or a subscript of an array, that is known where
///   the constraint is written;
/// - a call with arguments of what the template arguments name (`x.f(1)`,
///   `T::f(x)`): it can be one function, or a pointer to one, and the entry
///   of `f` is found all the same;
/// - an assignment to a known operand that is no class or enumeration, for
///   which no `operator=` is looked up ([over.match.oper]/1, /3).
///
/// The test `a_failed_selection_at_a_token_has_its_row` has the forms.
fn selects_at_a_token(ast: &Ast, e: ExprId) -> bool {
    let ex = &ast.exprs;
    let first = || {
        let mut x = ex.first_child(e, &ast.lists)?;
        while ex.get(x).kind() == ExprKind::ParenExpr {
            x = ex.operand(x);
        }
        Some(ex.get(x))
    };
    let view = |t: QualType| ast.types.view(ast.types.canonical(t).ty());
    match ex.get(e).kind() {
        ExprKind::MemberExpr
        | ExprKind::UnresolvedLookupExpr
        | ExprKind::UnresolvedMemberExpr
        | ExprKind::DependentScopeDeclRefExpr
        | ExprKind::CXXDependentScopeMemberExpr
        | ExprKind::CXXPseudoDestructorExpr
        | ExprKind::ConceptSpecializationExpr
        | ExprKind::UnaryOperator
        | ExprKind::CompoundAssignOperator
        | ExprKind::CXXOperatorCallExpr
        | ExprKind::CXXRewrittenBinaryOperator
        | ExprKind::CXXFoldExpr => true,
        ExprKind::BinaryOperator => {
            ex.binary_op(e) != BinaryOp::Assign
                || first().is_some_and(|n| {
                    n.is_type_dependent()
                        || matches!(view(n.ty()), TypeView::Record(_) | TypeView::Enum(_))
                })
        }
        ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => {
            let alone = ex.children(e, &ast.lists).len() == 1;
            first().is_some_and(|n| match n.kind() {
                ExprKind::UnresolvedLookupExpr | ExprKind::UnresolvedMemberExpr => true,
                _ if n.is_type_dependent() => alone,
                _ => matches!(view(n.ty()), TypeView::Record(_)),
            })
        }
        ExprKind::ArraySubscriptExpr => first()
            .is_some_and(|n| n.is_type_dependent() || matches!(view(n.ty()), TypeView::Record(_))),
        _ => false,
    }
}

/// Whether the satisfaction of `d` got its account with the forms of
/// spec/ast.md §18.14.11 that write a constraint outside a template-head:
/// an abbreviated function template ([dcl.fct]/22) or the call operator of
/// a generic lambda, whatever its head.
pub(super) fn is_abbreviated_or_lambda(ast: &Ast, d: DeclId) -> bool {
    let invented = |p: DeclId| ast.decls.get(p).flags().contains(DeclFlags::IMPLICIT);
    ast.decls.get(d).ctx().is_some_and(|c| ast.closure_lambda(c).is_some())
        || ast.template_info(d).is_some_and(|i| {
            ast.lists.iter::<DeclId>(ast.templates.param_list(i.params).params).any(invented)
        })
}

/// Whether `d` is the template of an implicit deduction guide
/// ([over.match.class.deduct]/1), whose account is as new as those of
/// [`is_abbreviated_or_lambda`] (WP-5685).
pub(super) fn is_implicit_guide(ast: &Ast, d: DeclId) -> bool {
    ast.template_info(d).and_then(|i| i.pattern).is_some_and(|p| {
        let p = ast.decls.get(p);
        p.kind() == DeclKind::CXXDeductionGuide && p.flags().contains(DeclFlags::IMPLICIT)
    })
}

/// Whether `e` itself, its operands aside, can make a token-less selection
/// that depends on the template arguments. `whole`: no argument can name a
/// class made from a template ([`args_are_whole`]).
fn expr_can_select(ast: &Ast, e: ExprId, whole: bool, named: Named) -> bool {
    let ex = &ast.exprs;
    let n = ex.get(e);
    let dependent = |x: ExprId| ex.get(x).is_type_dependent();
    match n.kind() {
        // Their statements are not walked.
        ExprKind::LambdaExpr | ExprKind::StmtExpr => true,
        ExprKind::RequiresExpr => false,
        _ if !n.is_instantiation_dependent() => false,
        _ if named == Named::Accounted && selects_at_a_token(ast, e) => false,
        ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::DeclRefExpr
        | ExprKind::CXXThisExpr
        | ExprKind::PredefinedExpr
        | ExprKind::SizeOfPackExpr
        | ExprKind::ParenExpr
        | ExprKind::ConstantExpr
        | ExprKind::ImplicitCastExpr
        | ExprKind::PackExpansionExpr
        | ExprKind::CXXNoexceptExpr => false,
        // Between operands of known type an operator, a conditional and a
        // cast are the built-in ones.
        ExprKind::UnaryOperator => dependent(ex.operand(e)),
        ExprKind::BinaryOperator => ex.operands(e).into_iter().any(dependent),
        ExprKind::ConditionalOperator
        | ExprKind::CXXFoldExpr
        | ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr => {
            n.is_type_dependent() || ex.children(e, &ast.lists).into_iter().any(dependent)
        }
        ExprKind::UnaryExprOrTypeTraitExpr => {
            let sized = |t| can_complete(ast, t) && !(whole && is_parameter_type(ast, t));
            ex.trait_kind(e) == TraitKind::VecStep
                || match ex.trait_type_arg(e) {
                    Some(t) => sized(t),
                    None => ex
                        .children(e, &ast.lists)
                        .into_iter()
                        .any(|x| ex.get(x).is_type_dependent() && sized(ex.get(x).ty())),
                }
        }
        ExprKind::CXXTypeidExpr => match ex.typeid_operand(e) {
            TypeidOperand::Type(t) => can_complete(ast, t) && !(whole && is_parameter_type(ast, t)),
            TypeidOperand::Expr(_) => true,
        },
        ExprKind::TypeTraitExpr => !is_shape_trait(ex.type_trait(e)),
        // A form not proven to select nothing, and any kind added later.
        _ => true,
    }
}

/// Whether asking for the size of `t` can complete a class that depends on
/// the template arguments, which selects a partial specialization
/// ([`TokenLessRole::TypeQuery`](crate::written_refs::TokenLessRole::TypeQuery)).
fn can_complete(ast: &Ast, mut t: QualType) -> bool {
    let types = &ast.types;
    for _ in 0..64 {
        if !types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return false;
        }
        t = match types.view(types.canonical(t).ty()) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::IncompleteArray(x) => x,
            TypeView::ConstantArray(a) => a.elem,
            TypeView::DependentSizedArray { elem, .. } => elem,
            TypeView::Pointer(_) => return false,
            _ => return true,
        };
    }
    true
}

/// Whether `t` is a type parameter, an array of or a reference to one, or
/// the `decltype` of a variable declared with one: its argument says which
/// class it is. Any other dependent type (`X<T>`, `typename T::type`, that of
/// a call) can be a specialization whatever the arguments are.
fn is_parameter_type(ast: &Ast, mut t: QualType) -> bool {
    for _ in 0..64 {
        t = match ast.types.view(t.ty()) {
            TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. } => return true,
            TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::IncompleteArray(x) => x,
            TypeView::ConstantArray(a) => a.elem,
            // The guide of a member class template names its own parameter
            // where the constructor names the class template's.
            TypeView::SubstTemplateTypeParm { replacement, .. } => replacement,
            TypeView::Decltype { expr, .. } => {
                let mut e = expr;
                while ast.exprs.get(e).kind() == ExprKind::ParenExpr {
                    e = ast.exprs.operand(e);
                }
                if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
                    return false;
                }
                let Some(declared) = ast.decls.get(ast.exprs.decl(e)).ty() else { return false };
                declared
            }
            _ => return false,
        };
    }
    false
}

/// Whether the same holds for the arguments of the class templates around
/// `t`, which a member's or friend's constraint can also depend on
/// ([`args_are_whole`]). False when they are not found.
fn outer_args_are_whole(ast: &Ast, t: DeclId) -> bool {
    if ast.instantiated_from(t).is_none() {
        return true;
    }
    let mut found = false;
    let mut d = t;
    for _ in 0..64 {
        match ast.decls.get(d).ctx() {
            Some(up) if up != d => d = up,
            _ => return found,
        }
        if let Some((_, s)) = ast.spec_info(d) {
            if !args_are_whole(ast, s.args, 0) {
                return false;
            }
            found = true;
        }
    }
    false
}

/// Whether no argument of `args` is, or is made of, a class whose
/// completion selects a template's definition: built-in types, enumerations
/// and classes written outside templates, and what points, refers to or is
/// an array of these.
fn args_are_whole(ast: &Ast, args: ArgListId, depth: u32) -> bool {
    ast.types.args(args).iter().all(|a| match a.view() {
        ArgView::Type(t) => type_is_whole(ast, t),
        // An argument whose own substitution failed (`(no value)`) names no
        // class.
        ArgView::Value { .. } | ArgView::Null => true,
        ArgView::Pack(p) => depth < 4 && args_are_whole(ast, p, depth + 1),
        _ => false,
    })
}

fn type_is_whole(ast: &Ast, mut t: QualType) -> bool {
    for _ in 0..64 {
        t = match ast.types.view(ast.types.canonical(t).ty()) {
            TypeView::Builtin(_) => return true,
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x) => x,
            TypeView::ConstantArray(a) => a.elem,
            TypeView::Record(d) | TypeView::Enum(d) => return written_outside_templates(ast, d),
            _ => return false,
        };
    }
    false
}

/// Whether neither `d` nor a declaration around it is a template's pattern,
/// a specialization or a member of one.
fn written_outside_templates(ast: &Ast, mut d: DeclId) -> bool {
    for _ in 0..64 {
        if ast.templ_link(d) != TemplLink::NONE || ast.instantiated_from(d).is_some() {
            return false;
        }
        match ast.decls.get(d).ctx() {
            Some(up) if up != d => d = up,
            _ => return true,
        }
    }
    false
}

/// A trait that reads the shape of its type operands only: it completes no
/// class and selects no function.
fn is_shape_trait(t: TypeTrait) -> bool {
    matches!(
        t,
        TypeTrait::IsSame
            | TypeTrait::IsSameAs
            | TypeTrait::IsArithmetic
            | TypeTrait::IsArray
            | TypeTrait::IsBoundedArray
            | TypeTrait::IsClass
            | TypeTrait::IsCompound
            | TypeTrait::IsConst
            | TypeTrait::IsEnum
            | TypeTrait::IsFloatingPoint
            | TypeTrait::IsFunction
            | TypeTrait::IsFundamental
            | TypeTrait::IsIntegral
            | TypeTrait::IsLvalueReference
            | TypeTrait::IsMemberFunctionPointer
            | TypeTrait::IsMemberObjectPointer
            | TypeTrait::IsMemberPointer
            | TypeTrait::IsNullptr
            | TypeTrait::IsObject
            | TypeTrait::IsPointer
            | TypeTrait::IsReference
            | TypeTrait::IsReferenceable
            | TypeTrait::IsRvalueReference
            | TypeTrait::IsScalar
            | TypeTrait::IsUnboundedArray
            | TypeTrait::IsUnion
            | TypeTrait::IsVoid
            | TypeTrait::IsVolatile
    )
}
