//! Which lambda-expressions stand in a holder: the body of a function (with
//! its mem-initializers), or the initializer of a variable or of a
//! non-static data member.
//!
//! g++ counts the closure types of a holder in the order it parses them, and
//! it parses more than the syntax tree has at hand: the lambda-expressions of
//! types, template arguments, default arguments and signatures. So the walk
//! from a holder follows a written list of edges, each of which the pairing
//! gate proves (`kiln_codegen`'s `unit_symbols` tests, generator "closures"),
//! and nothing else. A closure type that no walk reaches is a stray: which
//! holder it is counted in is not known, and everything it may be counted in
//! is unsettled.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::PatternMemInitArgs;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::gnu_templates;
use crate::mangle;

/// The closure types of the unit by what holds them.
pub(super) struct Holders {
    /// The closure types each holder's walk reaches.
    reached: FxHashMap<DeclId, FxHashSet<DeclId>>,
    /// What lies around a stray: functions, and the scopes whose variables
    /// and members are unsettled.
    around: FxHashSet<DeclId>,
    /// The holders of a lambda with an explicit object parameter.
    beside_explicit: FxHashSet<DeclId>,
    /// A stray is not in the translation unit as far as is known.
    lost: bool,
}

impl Holders {
    /// Walks everything that owns a closure type. Those of `apart` count as
    /// strays wherever they stand.
    pub(super) fn of(ast: &Ast, apart: &FxHashSet<DeclId>) -> Self {
        let mut holders = Holders {
            reached: FxHashMap::default(),
            around: FxHashSet::default(),
            beside_explicit: FxHashSet::default(),
            lost: false,
        };
        for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
            let Some(l) = ast.closure_lambda(d) else { continue };
            let op = ast.exprs.lambdas.get(l).call_op.and_then(|op| ast.decls.function(op));
            if op.into_iter().any(|f| f.spec.has_explicit_object()) {
                holders.beside_explicit.extend(ast.closure_owner(d).map(|o| ast.first(o)));
            }
            let reached = ast.closure_owner(d).is_some_and(|o| {
                let o = ast.first(o);
                holders.reached.entry(o).or_insert_with(|| Walk::of(ast, o)).contains(&d)
            });
            if !reached || apart.contains(&d) {
                holders.stray(ast, d);
            }
        }
        holders
    }

    /// Whether every closure type that may be counted in `holder` is one its
    /// walk reaches, in what it was instantiated from too: an instantiation
    /// need not have the lambda-expressions the walk of its pattern misses.
    /// A holder of a lambda with an explicit object parameter is not settled:
    /// g++ 14 counts it by its other parameters (`[](this S)` with `[]`), or,
    /// when it is generic, apart from those it shares its signature with.
    /// Nor is a specialization no g++ defines: it has no closure types there.
    pub(super) fn is_settled(&self, ast: &Ast, holder: DeclId) -> bool {
        let patterns = std::iter::successors(Some(holder), |&h| {
            ast.instantiated_from(h).map(|p| ast.first(p)).filter(|&p| p != h)
        });
        !self.lost
            && !gnu_templates::is_first_declared_extern(ast, holder)
            && patterns.take(64).all(|h| {
                if self.beside_explicit.contains(&h) {
                    return false;
                }
                if mangle::is_function_kind(ast.decls.get(h).kind()) {
                    return !self.around.contains(&h);
                }
                let scopes = [ast.decls.get(h).ctx(), mangle::effective_ctx(ast, h)];
                scopes.into_iter().all(|c| c.is_some_and(|c| !self.around.contains(&ast.first(c))))
            })
    }

    /// Unsettles what is on the chain of stray `d`: at every step both what
    /// the closure type belongs to and the context it is declared in.
    fn stray(&mut self, ast: &Ast, d: DeclId) {
        let mut next = vec![d];
        let mut seen = FxHashSet::default();
        while let Some(x) = next.pop() {
            let x = ast.first(x);
            if !seen.insert(x) {
                continue;
            }
            let before = next.len();
            next.extend(ast.closure_owner(x));
            next.extend(ast.decls.get(x).ctx());
            let end = next.len() == before;
            self.lost |= end && ast.decls.get(x).kind() != DeclKind::TranslationUnit;
        }
        self.around.extend(seen);
    }
}

/// The walk of one holder.
struct Walk<'a> {
    ast: &'a Ast,
    exprs: Vec<ExprId>,
    stmts: Vec<StmtId>,
    closures: FxHashSet<DeclId>,
    /// Where the lambda-expressions met start.
    starts: FxHashSet<Loc>,
    /// One lambda-expression was met as two closure types.
    twice: bool,
}

impl<'a> Walk<'a> {
    /// The closure types whose lambda-expressions stand in `holder`.
    fn of(ast: &'a Ast, holder: DeclId) -> FxHashSet<DeclId> {
        let mut w = Walk {
            ast,
            exprs: Vec::new(),
            stmts: Vec::new(),
            closures: FxHashSet::default(),
            starts: FxHashSet::default(),
            twice: false,
        };
        match ast.decls.get(holder).kind() {
            k if mangle::is_function_kind(k) => {
                for r in ast.redecls_of(holder) {
                    w.stmts.extend(ast.decls.function(r).and_then(|f| f.body));
                    w.mem_initializers(r);
                }
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                w.exprs.extend(ast.redecls_of(holder).filter_map(|r| ast.decls.var(r)?.init));
            }
            DeclKind::Field => w.exprs.extend(ast.decls.field(holder).and_then(|f| f.init)),
            _ => {}
        }
        loop {
            if let Some(e) = w.exprs.pop() {
                w.expr(e);
            } else if let Some(s) = w.stmts.pop() {
                w.stmt(s);
            } else {
                break;
            }
        }
        if w.twice { FxHashSet::default() } else { w.closures }
    }

    fn mem_initializers(&mut self, constructor: DeclId) {
        let ast = self.ast;
        if ast.decls.get(constructor).kind() != DeclKind::CXXConstructor {
            return;
        }
        self.exprs.extend(ast.ctor_inits(constructor).filter(|i| i.is_written()).map(|i| i.init));
        for i in ast.pattern_mem_inits(constructor).into_iter().flat_map(|p| p.inits.iter()) {
            match &i.init {
                PatternMemInitArgs::Paren { args, .. } => self.exprs.extend(args.iter().copied()),
                PatternMemInitArgs::List(e) => self.exprs.push(*e),
            }
        }
    }

    /// The edges out of an expression. What a type or a template argument
    /// holds is no edge, nor is a default argument or default member
    /// initializer that is used.
    fn expr(&mut self, e: ExprId) {
        let ast = self.ast;
        match ast.exprs.get(e).kind() {
            // Its captures' initializers; the body belongs to its call
            // operator.
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                self.twice |= !self.starts.insert(l.lbracket);
                self.closures.insert(ast.first(l.closure));
            }
            ExprKind::StmtExpr => {
                self.stmts.push(ast.exprs.stmt_expr_body(e));
                return;
            }
            ExprKind::UnaryExprOrTypeTraitExpr | ExprKind::CXXTypeidExpr
                if ast.exprs.get(e).has(ExprFlags::ARG_IS_TYPE) =>
            {
                return;
            }
            // g++ instantiates the initializer of an array before its size:
            // with both, neither is an edge.
            ExprKind::CXXNewExpr => {
                let x = ast.exprs.new_extra(e);
                if x.array_size.is_none() || x.init.is_none() {
                    self.exprs.extend(x.array_size.or(x.init));
                }
                return;
            }
            ExprKind::ParenExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::MemberExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::InitListExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::ParenListExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::CXXTypeidExpr => {}
            _ => return,
        }
        ast.exprs.children_into(e, &ast.lists, &mut self.exprs);
    }

    /// The edges out of a statement.
    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let stmts = &ast.stmts;
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                self.stmts.extend(ast.lists.iter::<StmtId>(stmts.compound_body(s)));
            }
            StmtKind::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    self.variable(Some(d));
                }
            }
            StmtKind::ExprStmt => self.exprs.push(stmts.expr_stmt_expr(s)),
            StmtKind::ReturnStmt => self.exprs.extend(stmts.return_value(s)),
            StmtKind::IfStmt => {
                let x = stmts.if_data(s);
                self.variable(x.cond_var);
                self.exprs.extend(x.cond);
                self.stmts.extend([x.init, x.then, x.els].into_iter().flatten());
            }
            StmtKind::SwitchStmt => {
                let x = stmts.switch_data(s);
                self.variable(x.cond_var);
                self.exprs.push(x.cond);
                self.stmts.extend(x.init);
                self.stmts.push(x.body);
            }
            // Not the label's value.
            StmtKind::CaseStmt => self.stmts.push(stmts.case_data(s).sub),
            StmtKind::DefaultStmt => self.stmts.push(stmts.default_sub(s)),
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let x = stmts.loop_data(s);
                self.variable(x.cond_var);
                self.exprs.extend([x.cond, x.inc].into_iter().flatten());
                self.stmts.extend([x.init, x.body].into_iter().flatten());
            }
            StmtKind::CXXForRangeStmt => {
                let x = stmts.range_for_data(s);
                self.variable(Some(x.range));
                self.stmts.extend(x.init);
                self.stmts.push(x.body);
            }
            StmtKind::CXXTryStmt => {
                self.stmts.push(stmts.try_block(s));
                self.stmts.extend(ast.lists.iter::<StmtId>(stmts.try_handlers(s)));
            }
            StmtKind::CXXCatchStmt => self.stmts.push(stmts.catch_block(s)),
            StmtKind::LabelStmt | StmtKind::AttributedStmt => self.stmts.push(stmts.sub_stmt(s)),
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::CXXExpansionStmt
            | StmtKind::CoroutineBodyStmt
            | StmtKind::CoreturnStmt
            | StmtKind::GCCAsmStmt
            | StmtKind::ContractAssertStmt => {}
        }
    }

    /// The initializer of a variable of a block.
    fn variable(&mut self, d: Option<DeclId>) {
        self.exprs.extend(d.and_then(|d| self.ast.decls.var(d)).and_then(|v| v.init));
    }
}
