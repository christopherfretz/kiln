//! Requests for class type descriptors that need no vtable of their own.
use kiln_ast::expr::{ExprKind, TypeidOperand};
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::FxHashSet;

/// Descriptors reached by a type operand, an exception, or a base in
/// another descriptor. A demand in an unused inline body is conditional.
pub(super) fn demands(
    ast: &Ast,
    rtti: bool,
    classes: impl Iterator<Item = DeclId>,
) -> FxHashSet<DeclId> {
    let mut found = FxHashSet::default();
    if ast.lang_c {
        return found;
    }
    let mut queue = Vec::new();
    if rtti {
        queue.extend(classes.filter(|&d| {
            ast.definition(d).and_then(|r| ast.decls.record(r)).is_some_and(|r| r.defn.is_dynamic())
        }));
    }
    let mut add = |mut q: QualType| {
        while let Some(p) = ast.types.pointee(q) {
            q = p;
        }
        if let Some(d) = ast.types.as_record(q) {
            queue.push(ast.first(d));
        }
    };
    let limit = u32::try_from(ast.exprs.len()).unwrap_or(u32::MAX);
    for e in (1..=limit).filter_map(ExprId::try_new) {
        match ast.exprs.get(e).kind() {
            ExprKind::CXXTypeidExpr if rtti => match ast.exprs.typeid_operand(e) {
                TypeidOperand::Type(q) => add(q),
                TypeidOperand::Expr(x) => add(ast.exprs.get(x).ty()),
            },
            ExprKind::CXXThrowExpr => {
                if let Some(x) = ast.exprs.throw_operand(e) {
                    add(ast.exprs.get(x).ty());
                }
            }
            _ => {}
        }
    }
    let limit = u32::try_from(ast.stmts.len()).unwrap_or(u32::MAX);
    for s in (1..=limit).filter_map(StmtId::try_new) {
        if ast.stmts.get(s).kind() == StmtKind::CXXCatchStmt
            && let Some(q) = ast.stmts.catch_var(s).and_then(|d| ast.decls.get(d).ty())
        {
            add(q);
        }
    }
    while let Some(d) = queue.pop() {
        if !found.insert(d) {
            continue;
        }
        if let Some(def) = ast.definition(d) {
            queue.extend(
                ast.decls
                    .bases(def, &ast.lists)
                    .filter_map(|b| ast.types.as_record(b.ty))
                    .map(|r| ast.first(r)),
            );
        }
    }
    found
}
