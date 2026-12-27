//! The types other than classes whose type descriptors a unit asks for.
//!
//! A class has its rows where it is declared. Any other type has a
//! descriptor (`_ZTI`, `_ZTS`) only where an expression, a handler or an
//! exception specification asks for one, or the descriptor of a pointer or
//! pointer to member refers to it.

use kiln_ast::Ast;
use kiln_ast::expr::{ExprKind, TypeidOperand};
use kiln_ast::ids::{ExprId, QualType, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{ExcSpec, TypeView};
use kiln_source::fx::FxHashSet;

/// The types without a class definition whose descriptors `ast` asks for,
/// canonical and without qualifiers, in the order they are found. Dependent
/// types are left out: the instantiations ask for theirs.
pub(super) fn asked_for(ast: &Ast) -> Vec<QualType> {
    let mut found = Found { ast, seen: FxHashSet::default(), out: Vec::new() };
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
        match ast.exprs.get(e).kind() {
            ExprKind::CXXTypeidExpr => found.operand(match ast.exprs.typeid_operand(e) {
                TypeidOperand::Type(t) => t,
                TypeidOperand::Expr(x) => ast.exprs.get(x).ty(),
            }),
            ExprKind::CXXThrowExpr => {
                if let Some(x) = ast.exprs.throw_operand(e) {
                    found.operand(ast.exprs.get(x).ty());
                }
            }
            _ => {}
        }
    }
    for i in 1..=ast.stmts.len() {
        let s = StmtId::new(u32::try_from(i).unwrap_or(u32::MAX));
        if ast.stmts.get(s).kind() == StmtKind::CXXCatchStmt
            && let Some(t) = ast.stmts.catch_var(s).and_then(|v| ast.decls.get(v).ty())
        {
            found.operand(t);
        }
    }
    for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind().is_function()) {
        if let Some(p) = ast.decls.get(d).ty().and_then(|t| ast.types.proto(t))
            && let ExcSpec::Dynamic(types) = ast.types.exc_spec(p)
        {
            for &t in ast.types.type_list_types(types) {
                found.operand(t);
            }
        }
    }
    found.out
}

struct Found<'a> {
    ast: &'a Ast,
    seen: FxHashSet<QualType>,
    out: Vec<QualType>,
}

impl Found<'_> {
    /// The descriptor of an operand is that of the type a reference refers
    /// to.
    fn operand(&mut self, t: QualType) {
        let types = &self.ast.types;
        self.add(if types.is_reference(t) { types.pointee(t).unwrap_or(t) } else { t });
    }

    /// Adds `t` and the types its descriptor refers to.
    fn add(&mut self, t: QualType) {
        let types = &self.ast.types;
        let mut next = Some(t);
        while let Some(t) = next.take() {
            let t = QualType::unqual(types.canonical(t).ty());
            if types.is_dependent(t) || !self.seen.insert(t) {
                return;
            }
            match types.canonical_view(t) {
                TypeView::Record(d) if self.ast.definition(d).is_some() => return,
                TypeView::Builtin(b) if b.is_placeholder() => return,
                TypeView::Pointer(p) => next = Some(p),
                TypeView::MemberPointer { pointee, class } => {
                    self.add(QualType::unqual(class));
                    next = Some(pointee);
                }
                _ => {}
            }
            self.out.push(t);
        }
    }
}
