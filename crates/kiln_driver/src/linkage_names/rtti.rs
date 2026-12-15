//! Requests for class type descriptors that need no vtable of their own.
use kiln_ast::expr::{ExprKind, TypeidOperand};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::{FxHashMap, FxHashSet};

#[derive(Default)]
pub(super) struct Demands {
    pub(super) classes: FxHashSet<DeclId>,
    pub(super) descriptors: FxHashMap<DeclId, Vec<QualType>>,
    pub(super) unsupported: FxHashSet<DeclId>,
}

impl Demands {
    fn demand(&mut self, ast: &Ast, mut q: QualType, queue: &mut Vec<DeclId>) {
        let mut pointers = Vec::new();
        loop {
            // Cg::rtti strips only top-level cv at each descriptor. Preserve
            // the pointee qualifiers inside a pointer's own mangled name.
            q = QualType::unqual(ast.types.canonical(q).ty());
            match ast.types.canonical_view(q) {
                TypeView::Pointer(p) => {
                    pointers.push(q);
                    q = p;
                }
                TypeView::LValueRef(p) | TypeView::RValueRef(p) => q = p,
                TypeView::Record(d) | TypeView::Enum(d) => {
                    let d = ast.first(d);
                    if ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::Enum {
                        pointers.push(q);
                    } else {
                        queue.push(d);
                    }
                    if !pointers.is_empty() {
                        let list = self.descriptors.entry(d).or_default();
                        for ty in pointers {
                            if !list.contains(&ty) {
                                list.push(ty);
                            }
                        }
                    }
                    break;
                }
                TypeView::MemberPointer { .. }
                | TypeView::Function(_)
                | TypeView::ConstantArray(_)
                | TypeView::IncompleteArray(_) => {
                    self.unsupported_shape(ast, q);
                    break;
                }
                _ => break,
            }
        }
    }

    // A member pointer or composite signature can name multiple entities.
    // Do not attribute part of the descriptor to an arbitrary one of them.
    fn unsupported_shape(&mut self, ast: &Ast, q: QualType) {
        let mut stack = vec![q];
        let mut seen = FxHashSet::default();
        while let Some(q) = stack.pop() {
            if !seen.insert(q) {
                continue;
            }
            match ast.types.canonical_view(q) {
                TypeView::MemberPointer { class, pointee } => {
                    stack.extend([QualType::unqual(class), pointee]);
                }
                TypeView::Pointer(p)
                | TypeView::LValueRef(p)
                | TypeView::RValueRef(p)
                | TypeView::IncompleteArray(p) => stack.push(p),
                TypeView::ConstantArray(a) => stack.push(a.elem),
                TypeView::Function(f) => {
                    stack.push(f.ret());
                    stack.extend(ast.types.params(&f));
                }
                TypeView::Record(d) | TypeView::Enum(d) => {
                    self.unsupported.insert(ast.first(d));
                }
                _ => {}
            }
        }
    }
}

/// Descriptors reached by a type operand, an exception, or a base in
/// another descriptor. A demand in an unused inline body is conditional.
pub(super) fn demands(ast: &Ast, rtti: bool, classes: impl Iterator<Item = DeclId>) -> Demands {
    let mut found = Demands::default();
    if ast.lang_c {
        return found;
    }
    let mut queue = Vec::new();
    if rtti {
        queue.extend(classes.filter(|&d| {
            ast.definition(d).and_then(|r| ast.decls.record(r)).is_some_and(|r| r.defn.is_dynamic())
        }));
    }
    let mut add = |q| found.demand(ast, q, &mut queue);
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
        if !found.classes.insert(d) {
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
