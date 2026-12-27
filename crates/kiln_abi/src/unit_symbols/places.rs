//! Which closure types g++ is proven to number as kiln does.
//!
//! The compilers number the closure types of a scope as they meet them, and
//! g++ meets those outside a body or an initializer at other times and in
//! other scopes: a default argument is `d0_` in it where it is `d_` in clang,
//! a default template argument counts on. A closure type is proven only when
//! its lambda-expression is found where the differential test has programs:
//! in the body of a function, or in the initializer of a variable of a
//! namespace or class.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::mangle;

/// The closure types (first declarations) that stand in a proven place.
///
/// The closure types of a function share their numbers. One that is not
/// found in its body, wherever in the function it is, leaves none of them
/// proven, nor those of a function around it.
pub(super) fn proven(ast: &Ast) -> FxHashSet<DeclId> {
    let mut groups: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    let mut stray = Vec::new();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        let Some(l) = ast.closure_lambda(d) else { continue };
        match home(ast, d, ast.exprs.lambdas.get(l).mangling.context) {
            Some(h) => groups.entry(ast.first(h)).or_default().push(d),
            None => stray.push(d),
        }
    }
    let mut out = FxHashSet::default();
    let mut unsettled = FxHashSet::default();
    for (&h, closures) in &groups {
        let mut walk = Walk { ast, found: FxHashSet::default() };
        for r in ast.redecls_of(h) {
            if let Some(body) = ast.decls.function(r).and_then(|f| f.body) {
                walk.stmt(body);
            }
            if let Some(init) = ast.decls.var(r).and_then(|v| v.init) {
                walk.expr(init);
            }
        }
        if closures.iter().all(|c| walk.found.contains(c)) {
            out.extend(closures);
        } else {
            unsettled.insert(h);
            stray.extend(closures.iter().copied().filter(|c| !walk.found.contains(c)));
        }
    }
    // What is around a closure type of no proven place.
    for d in stray {
        let mut at = ast.closure_owner(d).or_else(|| ast.decls.get(d).ctx());
        while let Some(c) = at {
            unsettled.insert(ast.first(c));
            at = ast.decls.get(c).ctx();
        }
    }
    for h in unsettled {
        for c in groups.get(&h).into_iter().flatten() {
            out.remove(c);
        }
    }
    out
}

/// The function or variable whose body or initializer closure type `d` has
/// to be found in; `context` is the declaration it is numbered in.
fn home(ast: &Ast, d: DeclId, context: Option<DeclId>) -> Option<DeclId> {
    if let Some(c) = context {
        let kind = ast.decls.get(c).kind();
        return matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization).then_some(c);
    }
    let mut c = mangle::effective_ctx(ast, d)?;
    while matches!(ast.decls.get(c).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
        c = ast.decls.get(c).ctx()?;
    }
    if mangle::is_function_kind(ast.decls.get(c).kind()) {
        return Some(c);
    }
    // Of a variable other units cannot name, which clang gives no number.
    ast.closure_owner(d).filter(|&o| ast.decls.var(o).is_some())
}

/// Collects the lambda-expressions of statements and expressions that are
/// evaluated. What it does not follow leaves them unfound.
struct Walk<'a> {
    ast: &'a Ast,
    found: FxHashSet<DeclId>,
}

impl Walk<'_> {
    fn expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match ast.exprs.get(x).kind() {
                ExprKind::LambdaExpr => {
                    self.found.insert(ast.first(ast.exprs.lambda(x).closure));
                }
                ExprKind::StmtExpr => {
                    self.stmt(ast.exprs.stmt_expr_body(x));
                    continue;
                }
                ExprKind::CXXNoexceptExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::GenericSelectionExpr
                | ExprKind::CXXDefaultArgExpr
                | ExprKind::CXXDefaultInitExpr => continue,
                _ => {}
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
    }

    /// The initializer of variable `d` of a function.
    fn local(&mut self, d: DeclId) {
        if let Some(init) = self.ast.decls.var(d).and_then(|v| v.init) {
            self.expr(init);
        }
    }

    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let mut stmts = vec![s];
        while let Some(s) = stmts.pop() {
            match ast.stmts.get(s).kind() {
                StmtKind::CompoundStmt => {
                    stmts.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
                }
                StmtKind::DeclStmt => {
                    for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)) {
                        self.local(d);
                    }
                }
                StmtKind::ExprStmt => self.expr(ast.stmts.expr_stmt_expr(s)),
                StmtKind::ReturnStmt => {
                    if let Some(e) = ast.stmts.return_value(s) {
                        self.expr(e);
                    }
                }
                StmtKind::IfStmt => {
                    let i = *ast.stmts.if_data(s);
                    stmts.extend([i.init, i.then, i.els].into_iter().flatten());
                    self.condition(i.cond_var, i.cond);
                }
                StmtKind::SwitchStmt => {
                    let w = *ast.stmts.switch_data(s);
                    stmts.extend(w.init);
                    stmts.push(w.body);
                    self.condition(w.cond_var, Some(w.cond));
                }
                StmtKind::CaseStmt => stmts.push(ast.stmts.case_data(s).sub),
                StmtKind::DefaultStmt => stmts.push(ast.stmts.default_sub(s)),
                StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                    stmts.push(ast.stmts.sub_stmt(s));
                }
                StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                    let l = *ast.stmts.loop_data(s);
                    stmts.extend([l.init, l.body].into_iter().flatten());
                    self.condition(l.cond_var, l.cond);
                    self.condition(None, l.inc);
                }
                StmtKind::CXXForRangeStmt => {
                    let r = *ast.stmts.range_for_data(s);
                    stmts.extend(r.init);
                    stmts.push(r.body);
                    self.local(r.range);
                }
                StmtKind::CXXTryStmt => {
                    stmts.push(ast.stmts.try_block(s));
                    stmts.extend(ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)));
                }
                StmtKind::CXXCatchStmt => stmts.push(ast.stmts.catch_block(s)),
                _ => {}
            }
        }
    }

    fn condition(&mut self, variable: Option<DeclId>, e: Option<ExprId>) {
        if let Some(d) = variable {
            self.local(d);
        }
        if let Some(e) = e {
            self.expr(e);
        }
    }
}
