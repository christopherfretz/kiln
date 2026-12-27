//! Which of clang's `$_N` names the unit settles.
//!
//! clang numbers the closure types and unnamed classes without a mangling
//! number as it first writes each into a name: those of a function among
//! themselves, any other by how many it has numbered in the whole unit.
//! When a closure type is first written depends on the optimization level
//! and on debug information: at its lambda-expression, at its first call,
//! or in between. An id is settled where all of these give the same one.

use kiln_ast::Ast;
use kiln_ast::decl::{ConstexprKind, DeclKind};
use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::names::DeclNameView;
use kiln_ast::side_effects::callee_decl;
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{ArgView, FuncProto, TypeView};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::emission::{Emission, Emit};
use crate::mangle::{self, AnonIds};

/// The settled ids of the unit's unnumbered classes.
pub(super) fn settled_ids(ast: &Ast, emit: &Emit<'_>) -> FxHashMap<DeclId, u32> {
    let mut of_functions: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    let mut others = Vec::new();
    for d in ast.decls.ids() {
        if ast.first(d) != d || !is_unnumbered(ast, d) || emit.is_templated(d) {
            continue;
        }
        match function_of(ast, d) {
            Some(f) => of_functions.entry(ast.first(f)).or_default().push(d),
            None => others.push(d),
        }
    }
    let mut out = FxHashMap::default();
    if let [only] = others[..]
        && of_functions.is_empty()
    {
        out.insert(only, 0);
    }
    let several = of_functions.values().filter(|c| c.len() > 1).flatten().copied().collect();
    let early = named_early(ast, emit, &several);
    for (f, classes) in of_functions {
        if let [only] = classes[..] {
            out.insert(only, 0);
        } else if classes.iter().all(|&c| {
            !early.contains(&c) && ast.closure_owner(c).is_some_and(|o| ast.first(o) == f)
        }) {
            Order::settle(ast, f, &classes, &mut out);
        }
    }
    out
}

/// Those of `classes` in whose name order a declaration may come first that
/// is not generated where it is called: clang instantiates, and names, a
/// function with a deduced return type or one a constant expression calls
/// while it still parses the function that uses it (the call operator of a
/// generic lambda is one), and a member of a class with its class. What is
/// left are the calls of the closure types themselves and of specializations
/// of function templates that are neither.
fn named_early(ast: &Ast, emit: &Emit<'_>, classes: &FxHashSet<DeclId>) -> FxHashSet<DeclId> {
    let mut out = FxHashSet::default();
    if classes.is_empty() {
        return out;
    }
    let mut anon = AnonIds::new();
    for d in ast.decls.ids() {
        let kind = ast.decls.get(d).kind();
        let named = mangle::is_function_kind(kind)
            || (matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
                && !ast.is_function_local(d));
        if ast.first(d) != d
            || !named
            || emit.is_templated(d)
            || matches!(emit.function(d), Emission::NoSymbol(_))
        {
            continue;
        }
        let late = match (ast.spec_info(d), ast.decls.function(d)) {
            (None, Some(_)) => {
                ast.decls.get(d).ctx().is_some_and(|c| classes.contains(&ast.first(c)))
            }
            (Some((_, s)), Some(f)) => {
                kind == DeclKind::Function
                    && f.spec.constexpr_kind() == ConstexprKind::None
                    && ast
                        .template_info(s.template)
                        .and_then(|i| i.pattern)
                        .is_some_and(|p| !has_deduced_return(ast, p))
            }
            _ => false,
        };
        if late {
            continue;
        }
        anon.enable_name_trace();
        mangle::mangle_decl(ast, &mut anon, d);
        if let Some(trace) = anon.take_name_trace() {
            let named = trace.declarations.iter().map(|&(x, _)| ast.first(x));
            out.extend(named.filter(|x| classes.contains(x)));
        }
    }
    out
}

/// The numbered closure types of each function in which one stands in the
/// trailing return type or requires-clause of another: clang gives that one
/// no number there. The source tells: both belong to the function, and the
/// inner one is written between the `]` of the outer and its body. What a
/// macro writes is taken to stand there.
pub(super) fn counted_apart(ast: &Ast) -> FxHashSet<DeclId> {
    #[derive(Default)]
    struct Group {
        closures: Vec<DeclId>,
        /// Where those not in a parameter start.
        starts: Vec<Loc>,
        /// The declarators of those an inner one may stand in.
        declarators: Vec<(Loc, Loc)>,
    }
    let mut of_functions: FxHashMap<DeclId, Group> = FxHashMap::default();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        let Some(l) = ast.closure_lambda(d) else { continue };
        let data = ast.exprs.lambdas.get(l);
        if data.mangling.number == 0 || data.mangling.context.is_some() {
            continue;
        }
        let Some(f) = function_of(ast, d) else { continue };
        let group = of_functions.entry(ast.first(f)).or_default();
        group.closures.push(d);
        if ast.closure_owner(d).is_none_or(|o| ast.first(o) == ast.first(f)) {
            group.starts.push(data.lbracket);
        }
        if data.explicit_result
            || data.call_op.is_some_and(|o| mangle::has_trailing_requires(ast, o))
        {
            let body = data.body.map_or(Loc::INVALID, |b| ast.stmts.get(b).loc());
            group.declarators.push((data.rbracket, body));
        }
    }
    let mut out = FxHashSet::default();
    for (_, mut group) in of_functions {
        group.starts.sort_unstable();
        let macros = group.starts.iter().any(|l| l.is_macro());
        let holds_one = |&(from, to): &(Loc, Loc)| {
            let next = group.starts.partition_point(|&l| l <= from);
            macros
                || from.is_macro()
                || to.is_macro()
                || to == Loc::INVALID
                || group.starts.get(next).is_some_and(|&l| l < to)
        };
        if group.closures.len() > 1 && group.declarators.iter().any(holds_one) {
            out.extend(group.closures);
        }
    }
    out
}

/// The closure types of each scope that holds one written in a
/// requires-expression, that one included. Whether that one gets a number
/// depends on the compiler, its version and the kind of scope, and kiln
/// agrees with none of them everywhere.
///
/// A scope is what the closure type belongs to (a function, a variable, a
/// member, a parameter) and what it is numbered in (the class, for a member
/// of an instantiated one). What is so in a pattern is so in what is made of
/// it. An instantiated closure type is not in the requires-expression any
/// more, but starts at the same place as the one it is made of.
pub(super) fn beside_requirements(ast: &Ast) -> FxHashSet<DeclId> {
    let closures: Vec<(DeclId, Loc)> = ast
        .decls
        .ids()
        .filter(|&d| ast.first(d) == d)
        .filter_map(|d| Some((d, ast.exprs.lambdas.get(ast.closure_lambda(d)?).lbracket)))
        .collect();
    let written: FxHashSet<Loc> = closures
        .iter()
        .filter(|&&(d, _)| {
            let ctx = ast.decls.get(d).ctx();
            ctx.is_some_and(|c| ast.decls.get(c).kind() == DeclKind::RequiresExprBody)
        })
        .map(|&(_, at)| at)
        .collect();
    let holds: FxHashSet<DeclId> = closures
        .iter()
        .filter(|(_, at)| written.contains(at))
        .flat_map(|&(d, _)| numbering_scopes(ast, d))
        .collect();
    closures
        .into_iter()
        .map(|(d, _)| d)
        .filter(|&d| numbering_scopes(ast, d).any(|s| patterns(ast, s).any(|p| holds.contains(&p))))
        .collect()
}

/// Scope `s` and the patterns it was instantiated from.
fn patterns(ast: &Ast, s: DeclId) -> impl Iterator<Item = DeclId> {
    std::iter::successors(Some(s), |&s| ast.instantiated_from(s).map(|p| ast.first(p))).take(64)
}

/// What closure type `d` belongs to, and what it is numbered in.
fn numbering_scopes(ast: &Ast, d: DeclId) -> impl Iterator<Item = DeclId> {
    let mangling = ast.closure_lambda(d).map(|l| ast.exprs.lambdas.get(l).mangling);
    let numbered = mangling
        .filter(|m| m.number != 0)
        .and_then(|m| m.context.map(|c| ast.first(c)).or_else(|| scope_of(ast, d)));
    ast.closure_owner(d).map(|o| ast.first(o)).into_iter().chain(numbered)
}

/// The function, class or namespace closure type `d` is written in.
fn scope_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut c = ast.decls.get(d).ctx()?;
    while matches!(
        ast.decls.get(c).kind(),
        DeclKind::RequiresExprBody | DeclKind::LinkageSpec | DeclKind::Export
    ) {
        c = ast.decls.get(c).ctx()?;
    }
    Some(ast.first(c))
}

/// Whether the mangler names class or enumeration `d` `$_N`.
fn is_unnumbered(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    if !matches!(n.kind(), DeclKind::CXXRecord | DeclKind::Enum) {
        return false;
    }
    match ast.closure_lambda(d) {
        Some(l) => ast.exprs.lambdas.get(l).mangling.number == 0,
        None => {
            matches!(ast.names.view(n.name()), DeclNameView::Empty)
                && !mangle::tag_externally_visible(ast, d)
        }
    }
}

/// The function `d` is declared directly in, as the mangler sees it.
fn function_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut c = mangle::effective_ctx(ast, d)?;
    while matches!(ast.decls.get(c).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
        c = ast.decls.get(c).ctx()?;
    }
    mangle::is_function_kind(ast.decls.get(c).kind()).then_some(c)
}

/// Whether the return type of function `f` is written with a placeholder.
fn has_deduced_return(ast: &Ast, f: DeclId) -> bool {
    ast.redecls_of(f).any(|r| {
        let Some(p) = ast.decls.get(r).ty().and_then(|t| ast.types.proto(t)) else { return true };
        let mut q = p.ret();
        for _ in 0..64 {
            q = match ast.types.view(q.ty()) {
                TypeView::Auto { .. } | TypeView::DeducedTemplateSpecialization { .. } => {
                    return true;
                }
                TypeView::Pointer(t) | TypeView::LValueRef(t) | TypeView::RValueRef(t) => t,
                _ => match ast.types.desugar_once(q) {
                    t if t == q => return false,
                    t => t,
                },
            };
        }
        true
    })
}

/// The walk of a function whose statements run one after the other: a
/// closure type is settled when a call certainly writes its name before
/// the next lambda-expression is evaluated.
struct Order<'a> {
    ast: &'a Ast,
    /// The closure types met.
    seen: FxHashSet<DeclId>,
    /// The last closure type met, until a call names it.
    pending: Option<DeclId>,
    settled: Vec<DeclId>,
    /// Two closure types were pending at once: none after is settled.
    lost: bool,
}

impl<'a> Order<'a> {
    fn settle(ast: &'a Ast, f: DeclId, classes: &[DeclId], out: &mut FxHashMap<DeclId, u32>) {
        let Some(body) = ast.redecls_of(f).find_map(|r| ast.decls.function(r)?.body) else {
            return;
        };
        // A deduced return type can take a closure type out of the function.
        let leaves = has_deduced_return(ast, f)
            || ast.redecls_of(f).any(|r| {
                let ret =
                    ast.decls.get(r).ty().and_then(|t| ast.types.proto(t)).map(FuncProto::ret);
                ret.is_none_or(|q| {
                    ast.types.as_record(q).is_some_and(|c| classes.contains(&ast.first(c)))
                })
            });
        let mut o = Order {
            ast,
            seen: FxHashSet::default(),
            pending: None,
            settled: Vec::new(),
            lost: false,
        };
        // Each class must be the closure type of a lambda-expression the
        // walk saw: one it did not see may be named at any time.
        if leaves
            || o.stmt(body).is_none()
            || o.seen.len() != classes.len()
            || !classes.iter().all(|c| o.seen.contains(c))
        {
            return;
        }
        if !o.lost
            && let Some(last) = o.pending
        {
            o.settled.push(last);
        }
        out.extend(o.settled.into_iter().zip(0..));
    }

    /// `None` for a statement whose parts need not all run, in order.
    fn stmt(&mut self, s: StmtId) -> Option<()> {
        let ast = self.ast;
        match ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let body: Vec<StmtId> = ast.lists.iter(ast.stmts.compound_body(s)).collect();
                for (i, &x) in body.iter().enumerate() {
                    if ast.stmts.get(x).kind() == StmtKind::ReturnStmt && i + 1 != body.len() {
                        return None;
                    }
                    self.stmt(x)?;
                }
                Some(())
            }
            StmtKind::NullStmt => Some(()),
            StmtKind::ExprStmt => self.expr(ast.stmts.expr_stmt_expr(s)),
            StmtKind::ReturnStmt => match ast.stmts.return_value(s) {
                Some(e) => self.expr(e),
                None => Some(()),
            },
            StmtKind::DeclStmt => ast
                .lists
                .iter::<DeclId>(ast.stmts.decl_stmt_decls(s))
                .try_for_each(|d| self.local(d)),
            _ => None,
        }
    }

    fn local(&mut self, d: DeclId) -> Option<()> {
        let ast = self.ast;
        let v = ast.decls.var(d)?;
        if ast.is_static_local(d) {
            return None;
        }
        let Some(init) = v.init else { return Some(()) };
        // The value of a constant is computed, not called for.
        let ty = ast.decls.get(d).ty()?;
        if v.spec.is_constexpr() || ast.types.effective_quals(ty).is_const() {
            return match self.lambda_of(init) {
                Some(l) => self.expr(l),
                None => self.without_lambda(init),
            };
        }
        self.expr(init)
    }

    /// The lambda-expression `e` is, but for conversions.
    fn lambda_of(&self, mut e: ExprId) -> Option<ExprId> {
        let ast = self.ast;
        loop {
            match ast.exprs.get(e).kind() {
                ExprKind::LambdaExpr => return Some(e),
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr => e = ast.exprs.first_child(e, &ast.lists)?,
                _ => return None,
            }
        }
    }

    /// An expression with nothing to order; `None` if it holds a lambda.
    fn without_lambda(&self, e: ExprId) -> Option<()> {
        let ast = self.ast;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if matches!(ast.exprs.get(x).kind(), ExprKind::LambdaExpr | ExprKind::StmtExpr) {
                return None;
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
        Some(())
    }

    /// The lambda-expressions and calls of `e`, in evaluation order.
    fn expr(&mut self, e: ExprId) -> Option<()> {
        let ast = self.ast;
        match ast.exprs.get(e).kind() {
            ExprKind::LambdaExpr => self.lambda(e),
            ExprKind::ParenExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::CXXConstructExpr => self.children(e),
            ExprKind::BinaryOperator
                if matches!(
                    ast.exprs.binary_op(e),
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Rem
                        | BinaryOp::Comma
                ) =>
            {
                self.children(e)
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr => {
                self.without_lambda(ast.exprs.callee(e))?;
                let args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(e)).collect();
                args.into_iter().try_for_each(|a| self.expr(a))?;
                if let Some(f) = callee_decl(ast, e) {
                    self.called(f);
                }
                Some(())
            }
            _ => self.without_lambda(e),
        }
    }

    fn children(&mut self, e: ExprId) -> Option<()> {
        let kids = self.ast.exprs.children(e, &self.ast.lists);
        kids.into_iter().try_for_each(|k| self.expr(k))
    }

    fn lambda(&mut self, e: ExprId) -> Option<()> {
        let ast = self.ast;
        let l = ast.exprs.lambda(e);
        if l.captures.iter().any(|c| c.init) {
            return None;
        }
        let c = ast.first(l.closure);
        self.seen.insert(c);
        self.lost |= self.pending.is_some();
        self.pending = Some(c);
        Some(())
    }

    /// `f` is called: its name is written, here at the latest.
    fn called(&mut self, f: DeclId) {
        let ast = self.ast;
        let Some(c) = self.pending.filter(|_| !self.lost) else { return };
        let first = ast.first(f);
        // clang names neither a builtin (`std::move` is one) nor a call it
        // evaluates.
        if ast.decls.builtin_id(first).is_some()
            || ast.decls.function(first).is_none_or(|x| x.spec.is_immediate())
            || in_std(ast, first)
        {
            return;
        }
        let member = ast.decls.get(first).ctx().is_some_and(|x| ast.first(x) == c);
        let argument = ast.spec_info(first).is_some_and(|(_, s)| {
            ast.types.args(s.args).iter().any(|a| match a.view() {
                ArgView::Type(t) => ast.types.as_record(t).is_some_and(|r| ast.first(r) == c),
                _ => false,
            })
        });
        if member || argument {
            self.settled.push(c);
            self.pending = None;
        }
    }
}

/// Whether `d` is (in) a namespace `std`.
fn in_std(ast: &Ast, d: DeclId) -> bool {
    let mut c = ast.decls.get(d).ctx();
    while let Some(x) = c {
        if ast.decls.get(x).kind() == DeclKind::Namespace && mangle::decl_name(ast, x) == "std" {
            return true;
        }
        c = ast.decls.get(x).ctx();
    }
    false
}
