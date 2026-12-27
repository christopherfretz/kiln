//! Which variables g++ initializes statically.
//!
//! clang's answer is no answer for g++: each folds expressions the other
//! runs code for. The list of forms is closed, and the differential test has
//! each of them.

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, TlsKind, VarStorage};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp};
use kiln_ast::ids::{DeclId, ExprId, QualType};
use kiln_ast::types::TypeView;

/// How deep an initializer is followed.
const DEPTH: u32 = 32;

/// Whether g++ is known to initialize variable `d`, defined by `definition`,
/// without code: it has no initializer, or one of literals, addresses and
/// braces of these. That it has no destructor to register is the caller's to
/// ask.
pub(super) fn is_static(ast: &Ast, d: DeclId, definition: DeclId) -> bool {
    let Some(ty) = ast.decls.get(d).ty() else { return false };
    let init = |d: DeclId| ast.decls.var(d).and_then(|v| v.init);
    match init(definition).or_else(|| ast.redecls_of(d).find_map(init)) {
        Some(e) => is_static_value(ast, e, DEPTH),
        None => !has_written_initializer(ast, d) && is_scalar(ast, ty),
    }
}

/// Whether what variable `d` is instantiated from has an initializer.
fn has_written_initializer(ast: &Ast, d: DeclId) -> bool {
    let mut at = d;
    for _ in 0..DEPTH {
        let pattern = ast
            .spec_info(ast.first(at))
            .and_then(|(_, s)| ast.template_info(s.template))
            .and_then(|i| i.pattern);
        let Some(from) = ast.instantiated_from(at).or(pattern).filter(|&f| f != at) else {
            return false;
        };
        if ast.redecls_of(from).any(|r| ast.decls.var(r).is_none_or(|v| v.init.is_some())) {
            return true;
        }
        at = from;
    }
    true
}

/// Whether an object of type `ty` without an initializer is zero.
fn is_scalar(ast: &Ast, mut ty: QualType) -> bool {
    while let Some(e) = ast.types.element(ty).filter(|_| ast.types.is_array(ty)) {
        ty = e;
    }
    ast.types.as_record(ty).is_none() && !ast.types.is_reference(ty)
}

/// Whether `e` is of a form of the list.
fn is_static_value(ast: &Ast, e: ExprId, depth: u32) -> bool {
    let Some(depth) = depth.checked_sub(1) else { return false };
    match ast.exprs.get(e).kind() {
        ExprKind::IntegerLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::FloatingLiteral
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::StringLiteral => true,
        ExprKind::ImplicitValueInitExpr => is_scalar(ast, ast.exprs.get(e).ty()),
        ExprKind::ParenExpr => is_static_value(ast, ast.exprs.operand(e), depth),
        ExprKind::UnaryOperator => {
            let of = ast.exprs.operand(e);
            match ast.exprs.unary_op(e) {
                UnaryOp::Minus => matches!(
                    ast.exprs.get(of).kind(),
                    ExprKind::IntegerLiteral | ExprKind::FloatingLiteral
                ),
                UnaryOp::AddrOf => is_static_entity(ast, of),
                _ => false,
            }
        }
        ExprKind::DeclRefExpr => {
            // The value of an enumerator, or what a reference is bound to.
            ast.decls.get(ast.exprs.decl(e)).kind() == DeclKind::EnumConstant
                || is_static_entity(ast, e)
        }
        ExprKind::ImplicitCastExpr => {
            let of = ast.exprs.operand(e);
            match ast.exprs.cast_kind(e) {
                CastKind::IntegralCast
                | CastKind::NullToPointer
                | CastKind::BitCast
                | CastKind::NoOp => is_static_value(ast, of, depth),
                CastKind::ArrayToPointerDecay => {
                    ast.exprs.get(of).kind() == ExprKind::StringLiteral || is_static_entity(ast, of)
                }
                CastKind::FunctionToPointerDecay => is_static_entity(ast, of),
                _ => false,
            }
        }
        ExprKind::InitListExpr => {
            let mut items = Vec::new();
            ast.exprs.children_into(e, &ast.lists, &mut items);
            has_elements(ast, ast.exprs.get(e).ty())
                && items.into_iter().all(|x| is_static_value(ast, x, depth))
        }
        _ => false,
    }
}

/// Whether the braces for a `ty` hold its elements or its one value: not
/// those of a complex number.
fn has_elements(ast: &Ast, ty: QualType) -> bool {
    matches!(
        ast.types.view(ast.types.canonical(ty).ty()),
        TypeView::Record(_)
            | TypeView::ConstantArray(_)
            | TypeView::IncompleteArray(_)
            | TypeView::Vector { .. }
            | TypeView::Builtin(_)
            | TypeView::Enum(_)
            | TypeView::Pointer(_)
            | TypeView::MemberPointer { .. }
    )
}

/// Whether `e` names a function or a variable of static storage duration,
/// whose address is a constant.
fn is_static_entity(ast: &Ast, e: ExprId) -> bool {
    if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
        return false;
    }
    let d = ast.exprs.decl(e);
    let n = ast.decls.get(d);
    match n.kind() {
        DeclKind::Function => true,
        DeclKind::Var => ast.decls.var(d).is_some_and(|v| {
            v.spec.tls() == TlsKind::None
                && (!ast.is_function_local(d) || v.spec.storage() == VarStorage::Static)
                && n.ty().is_some_and(|t| !ast.types.is_reference(t))
        }),
        _ => false,
    }
}
