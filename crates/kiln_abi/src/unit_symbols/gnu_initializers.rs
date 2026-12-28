//! The variables g++ is known to initialize or destroy by code, so that they
//! have a guard or thread-local functions, under the names kiln spells.
//!
//! Which initializers fold is each family's own, and g++ folds more than
//! clang does: `x * 0`, `x == x`, the call of a `[[gnu::const]]` or library
//! function. And the guard of a variable that extends the lifetime of a
//! temporary is not named as others are (`_ZGV1w_`). So the answer is given
//! for a closed list of forms, judged over the whole initializer, each of
//! which the pairing gate proves (`kiln_codegen`'s `unit_symbols` tests,
//! generator "variables").

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{ConstexprKind, DeclKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind};
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::side_effects::callee_decl;
use kiln_ast::static_init::StaticDestruction;
use kiln_ast::stmt::StmtKind;
use kiln_source::fx::FxHashSet;

use crate::mangle;

/// The variables (first declarations) that extend the lifetime of a
/// temporary.
pub(super) fn extending(ast: &Ast) -> FxHashSet<DeclId> {
    let of = |d| ast.decls.lifetime_extended(d).map(|t| ast.first(t.extending));
    ast.decls.ids().filter_map(of).collect()
}

/// Whether g++ runs code for defined variable `d`, whose initializer or
/// destructor kiln knows to run: its initializer has a listed form, and its
/// own destructor or something in the initializer can not be folded.
pub(super) fn runs(ast: &Ast, d: DeclId) -> bool {
    let init = ast.redecls_of(d).find_map(|r| ast.decls.var(r)?.init);
    if !init.is_none_or(|e| is_listed(ast, e)) {
        return false;
    }
    let destroyed = ast
        .static_init_fact(d)
        .is_some_and(|f| f.destruction == Some(StaticDestruction::Registered));
    destroyed || init.is_some_and(|e| reads_a_variable(ast, e) || calls(ast, e))
}

/// Whether all of initializer `e` has a listed form. The body of a lambda is
/// not of the initializer; a default argument or default member initializer
/// it uses is.
fn is_listed(ast: &Ast, e: ExprId) -> bool {
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        match ast.exprs.get(e).kind() {
            ExprKind::CXXDefaultArgExpr => match ast.default_arg_expr(e) {
                Some(x) => stack.push(x),
                None => return false,
            },
            ExprKind::CXXDefaultInitExpr => match ast.default_init_expr(e) {
                Some(x) => stack.push(x),
                None => return false,
            },
            ExprKind::MaterializeTemporaryExpr
                if ast.exprs.lifetime_extended_temporary(e).is_some() =>
            {
                return false;
            }
            ExprKind::UnaryExprOrTypeTraitExpr if ast.exprs.get(e).has(ExprFlags::ARG_IS_TYPE) => {}
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::DeclRefExpr
            | ExprKind::CXXThisExpr
            | ExprKind::MemberExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::ParenExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::ConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::InitListExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXNewExpr
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::LambdaExpr => ast.exprs.children_into(e, &ast.lists, &mut stack),
            _ => return false,
        }
    }
    true
}

/// Whether initializer `e` is the value of a variable, or of a member of one,
/// that is not `const`. More than converting it g++ may fold.
fn reads_a_variable(ast: &Ast, mut e: ExprId) -> bool {
    let is_const = |e| ast.types.canonical(ast.exprs.get(e).ty()).quals().is_const();
    let mut read = false;
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr => {
                let v = ast.exprs.decl(e);
                let is_variable = ast.decls.get(v).kind() == DeclKind::ParmVar
                    || ast.decls.var(v).is_some_and(|v| !v.spec.is_constexpr());
                return read && !is_const(e) && is_variable;
            }
            ExprKind::MemberExpr if read && !is_const(e) => {
                if ast.decls.get(ast.exprs.decl(e)).kind() != DeclKind::Field {
                    return false;
                }
            }
            ExprKind::ImplicitCastExpr if !read => {
                read = ast.exprs.cast_kind(e) == CastKind::LValueToRValue;
            }
            ExprKind::ParenExpr => {}
            _ => return false,
        }
        let Some(of) = ast.exprs.first_child(e, &ast.lists) else { return false };
        e = of;
    }
}

/// Whether the evaluation of initializer `e` is sure to call a function that
/// neither family can fold.
fn calls(ast: &Ast, e: ExprId) -> bool {
    let mut w =
        Evaluation { ast, exprs: vec![e], stmts: Vec::new(), entered: FxHashSet::default() };
    // `new` itself, unless what it makes may be deleted again.
    if ast.exprs.get(e).kind() == ExprKind::CXXNewExpr {
        return true;
    }
    loop {
        if let Some(e) = w.exprs.pop() {
            if w.expr(e) {
                return true;
            }
        } else if let Some(s) = w.stmts.pop() {
            w.stmt(s);
        } else {
            return false;
        }
    }
}

/// What is evaluated whatever the operands are.
struct Evaluation<'a> {
    ast: &'a Ast,
    exprs: Vec<ExprId>,
    /// The statements to come, the next one last.
    stmts: Vec<StmtId>,
    /// The `constexpr` functions whose bodies are walked.
    entered: FxHashSet<DeclId>,
}

impl Evaluation<'_> {
    /// Whether `e` itself is a call that is not folded; adds the operands
    /// that are evaluated in any case.
    fn expr(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let called = match ast.exprs.get(e).kind() {
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                callee_decl(ast, e)
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                Some(ast.exprs.constructor(e))
            }
            ExprKind::CXXDefaultArgExpr => {
                self.exprs.extend(ast.default_arg_expr(e));
                return false;
            }
            ExprKind::CXXDefaultInitExpr => {
                self.exprs.extend(ast.default_init_expr(e));
                return false;
            }
            ExprKind::ConditionalOperator => {
                self.exprs.extend(ast.exprs.first_child(e, &ast.lists));
                return false;
            }
            ExprKind::BinaryOperator
                if matches!(ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                self.exprs.extend(ast.exprs.first_child(e, &ast.lists));
                return false;
            }
            ExprKind::MemberExpr
            | ExprKind::ParenExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::InitListExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::LambdaExpr => None,
            _ => return false,
        };
        if called.is_some_and(|f| self.enter(f)) {
            return true;
        }
        ast.exprs.children_into(e, &ast.lists, &mut self.exprs);
        false
    }

    /// Whether the call of function `f` is not folded; adds what a
    /// `constexpr` one is sure to evaluate.
    fn enter(&mut self, f: DeclId) -> bool {
        let ast = self.ast;
        if ast.decls.function(f).is_none() {
            return false;
        }
        let f = ast.first(f);
        let any = |is: &dyn Fn(kiln_ast::decl::FnSpec) -> bool| {
            ast.redecls_of(f).any(|r| ast.decls.function(r).is_some_and(|x| is(x.spec)))
        };
        if any(&|s| s.constexpr_kind() != ConstexprKind::None) {
            if self.entered.insert(f) {
                for r in ast.redecls_of(f) {
                    self.stmts.extend(ast.decls.function(r).and_then(|x| x.body));
                    if ast.decls.get(r).kind() == DeclKind::CXXConstructor {
                        self.exprs.extend(ast.ctor_inits(r).map(|i| i.init));
                    }
                }
            }
            return false;
        }
        // g++ knows library functions by their names, with C linkage.
        !any(&|s| s.is_trivial())
            && !mangle::is_extern_c(ast, f)
            && ast.decls.builtin_id(f).is_none()
            && ast.inherited_attr(f, AttrKind::CONST).is_none()
            && ast.inherited_attr(f, AttrKind::PURE).is_none()
    }

    /// Adds what `s` evaluates. After a statement that may go elsewhere
    /// nothing is sure.
    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        match ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let at = self.stmts.len();
                self.stmts.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
                self.stmts[at..].reverse();
            }
            StmtKind::ExprStmt => self.exprs.push(ast.stmts.expr_stmt_expr(s)),
            StmtKind::DeclStmt => {
                let of = |d| ast.decls.var(d).and_then(|v| v.init);
                let declared = ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s));
                self.exprs.extend(declared.filter_map(of));
            }
            StmtKind::ReturnStmt => {
                self.exprs.extend(ast.stmts.return_value(s));
                self.stmts.clear();
            }
            _ => self.stmts.clear(),
        }
    }
}
