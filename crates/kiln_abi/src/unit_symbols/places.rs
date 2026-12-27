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
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::mangle;

/// The closure types (first declarations) that stand in a proven place.
///
/// The closure types of a function share their numbers. One that is not
/// found in its body, wherever in the function it is, leaves none of them
/// proven, nor those of a function around it. `shifted` are the variables of
/// [`shifted`].
pub(super) fn proven(ast: &Ast, shifted: &FxHashSet<DeclId>) -> FxHashSet<DeclId> {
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
    let mut unsettled = shifted.clone();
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

/// The variables and data members (first declarations) whose initializer
/// holds a lambda-expression in a parameter or template parameter: of a
/// lambda, or of a function type in a cast, `sizeof` or a template argument.
///
/// g++ counts that closure type among those of the initializer, and none of
/// the walks here does. The AST does not lead from it to the variable: a
/// parameter of a function type and a template parameter have the namespace
/// or class as their context. So the place is taken from the order of the
/// declarations: such a closure type counts for every variable declared
/// before it, back to the last declaration that ends an initializer.
pub(super) fn shifted(ast: &Ast) -> FxHashSet<DeclId> {
    let mut out = FxHashSet::default();
    if !ast.decls.ids().any(|d| ast.closure_owner(d).is_some_and(|o| is_parameter(ast, o))) {
        return out;
    }
    // Those whose initializer may not have ended, and whether a function is
    // around them.
    let mut open: Vec<(DeclId, bool)> = Vec::new();
    for d in ast.decls.ids() {
        let kind = ast.decls.get(d).kind();
        if ends_initializers(ast, d) {
            open.clear();
        }
        if matches!(kind, DeclKind::Field | DeclKind::Var | DeclKind::VarTemplateSpecialization) {
            open.push((d, mangle::enclosing_function(ast, d).is_some()));
        }
        if ast.first(d) != d || ast.closure_lambda(d).is_none() {
            continue;
        }
        let Some(o) = ast.closure_owner(d).filter(|&o| is_parameter(ast, o)) else { continue };
        match around(ast, o) {
            Around::Variable(v) => {
                out.insert(ast.first(v));
            }
            // That of a specialization is written in the pattern.
            _ if ast.instantiated_from(d).is_some() => {}
            place => {
                let local = matches!(place, Around::Function);
                open.retain(|&(v, in_function)| {
                    let holds = in_function || !local;
                    if holds {
                        out.insert(ast.first(v));
                    }
                    !holds
                });
            }
        }
    }
    let patterns = out.clone();
    if !patterns.is_empty() {
        // An explicit specialization is its own pattern.
        let from = |d: DeclId| ast.instantiated_from(d).filter(|&p| p != d);
        out.extend(ast.decls.ids().filter(|&d| {
            matches!(
                ast.decls.get(d).kind(),
                DeclKind::Field | DeclKind::Var | DeclKind::VarTemplateSpecialization
            ) && std::iter::successors(from(d), |&p| from(p))
                .any(|p| patterns.contains(&ast.first(p)))
        }));
        out = out.into_iter().map(|d| ast.first(d)).collect();
    }
    out
}

/// What a parameter stands in, as far as the AST leads.
enum Around {
    /// The initializer of this variable or data member.
    Variable(DeclId),
    /// A function: its parameters or its body.
    Function,
    /// A namespace or class.
    Scope,
}

fn around(ast: &Ast, parameter: DeclId) -> Around {
    let mut at = Some(parameter);
    while let Some(d) = at {
        let kind = ast.decls.get(d).kind();
        match kind {
            DeclKind::Var | DeclKind::VarTemplateSpecialization | DeclKind::Field => {
                return Around::Variable(d);
            }
            _ => {}
        }
        let closure = ast.closure_lambda(d).is_some();
        let call = ast.decls.get(d).ctx().is_some_and(|c| ast.closure_lambda(c).is_some());
        if mangle::is_function_kind(kind) && !call {
            return Around::Function;
        }
        at = if closure { ast.closure_owner(d) } else { ast.decls.get(d).ctx() };
    }
    Around::Scope
}

fn is_parameter(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(d).kind(),
        DeclKind::ParmVar
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
    )
}

/// Whether what is declared before `d` has its initializer before `d`: `d`
/// is a variable or function written in a namespace.
fn ends_initializers(ast: &Ast, d: DeclId) -> bool {
    let decl = ast.decls.get(d);
    let kind = decl.kind();
    if !(kind == DeclKind::Var || mangle::is_function_kind(kind))
        || decl.has(DeclFlags::IMPLICIT)
        || ast.spec_info(d).is_some()
        || ast.instantiated_from(d).is_some()
    {
        return false;
    }
    let mut at = ast.decls.lexical_ctx(d);
    while let Some(c) = at {
        match ast.decls.get(c).kind() {
            DeclKind::LinkageSpec | DeclKind::Export => at = ast.decls.lexical_ctx(c),
            k => return matches!(k, DeclKind::TranslationUnit | DeclKind::Namespace),
        }
    }
    false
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
/// evaluated. What it does not follow leaves them unfound; the
/// expression of a default argument or default member initializer is no
/// child of its use.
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
                | ExprKind::CXXTypeidExpr => continue,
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
