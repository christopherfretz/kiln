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
use crate::decl::TemplLink;
use crate::expr::{ExprKind, TraitKind, TypeTrait, TypeidOperand};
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
/// written declaration.
pub(super) fn constraints_can_select(ast: &Ast, d: DeclId, key: SubstDelegation) -> bool {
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
    let whole = ast.instantiated_from(key.template).is_none() && args_are_whole(ast, key.args, 0);
    let mut seen = 0;
    while let Some(e) = work.pop() {
        seen += 1;
        if seen > MAX_EXPRS || expr_can_select(ast, e, whole) {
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

/// Whether `e` itself, its operands aside, can make a token-less selection
/// that depends on the template arguments. `whole`: no argument can name a
/// class made from a template ([`args_are_whole`]).
fn expr_can_select(ast: &Ast, e: ExprId, whole: bool) -> bool {
    let ex = &ast.exprs;
    let n = ex.get(e);
    let dependent = |x: ExprId| ex.get(x).is_type_dependent();
    match n.kind() {
        // Their statements are not walked.
        ExprKind::LambdaExpr | ExprKind::StmtExpr => true,
        ExprKind::RequiresExpr => false,
        _ if !n.is_instantiation_dependent() => false,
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
            ex.trait_kind(e) == TraitKind::VecStep
                || !whole
                    && match ex.trait_type_arg(e) {
                        Some(t) => can_complete(ast, t),
                        None => ex
                            .children(e, &ast.lists)
                            .into_iter()
                            .any(|x| dependent(x) || can_complete(ast, ex.get(x).ty())),
                    }
        }
        ExprKind::CXXTypeidExpr => match ex.typeid_operand(e) {
            TypeidOperand::Type(t) => !whole && can_complete(ast, t),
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
