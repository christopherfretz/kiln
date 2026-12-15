//! Classification of where a stringized macro argument (`#param`) lands in the
//! AST (spec/ast.md "Namespace qualifier edits at a written site", WP-5330).
//!
//! Respelling a macro argument changes the spelling—and therefore potentially
//! the length—of any `#param` string literal made from it. A stringized copy
//! is admissible only when every AST landing of the delivered string literal
//! is proved [`StringizedLandingKind::Decays`].

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{ConstexprKind, CtorInitKind, DeclKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprKind, UnaryOp};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, QualType, StmtId, TypeId};
use kiln_ast::names::DeclNameKind;
use kiln_ast::stmt::{IfKind, StmtKind};
use kiln_ast::types::{ArgView, ExprOperand, TemplateArg, TypeOfOperand, TypeView};
use kiln_ast::{Ast, StringizedCallCheck};
use kiln_source::Loc;

use super::RequalSession;

/// How a delivered stringized macro argument (`#param`) is consumed in the AST
/// (spec/ast.md "Namespace qualifier edits at a written site", WP-5330).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StringizedLandingKind {
    /// Proved to undergo array-to-pointer decay (for example to `const char *`)
    /// with no overload, converting constructor, template deduction, type
    /// query, or array-length-observing operation observing the literal's array
    /// bound.
    Decays,
    /// The literal's array type or length is observed (for example by `sizeof`,
    /// `alignof`, `decltype`, `typeof`, `typeid`, `&#expr`, binding to an array
    /// reference or `auto&`, template deduction of the bound, an overload or
    /// constructor set sensitive to the array bound, array initialization,
    /// structured bindings, subscripting/pointer arithmetic, or a string
    /// user-defined literal).
    LengthObserved,
    /// The landing could not be proved either `Decays` or `LengthObserved` (for
    /// example inside an uninstantiated dependent template, a `static_assert`
    /// message, an `asm` template, or an unrecognized AST context); fails
    /// closed.
    Unknown,
}

impl StringizedLandingKind {
    /// Lattice join: `LengthObserved > Unknown > Decays`.
    const fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::LengthObserved, _) | (_, Self::LengthObserved) => Self::LengthObserved,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Decays, Self::Decays) => Self::Decays,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Parent {
    Expr(ExprId),
    Stmt(StmtId),
    Decl(DeclId),
    /// `decltype(expr)` / `DependentDecltype` / `typeof(expr)`.
    TypeQuery,
    /// Another type node carrying an expression operand.
    TypeExpr,
    /// A non-type template argument expression (`TemplateArg::Expr`/`Profile`).
    TemplateArg,
}

enum Parents {
    One(Parent),
    Many(Vec<Parent>),
}

impl Parents {
    fn push(&mut self, p: Parent) {
        match self {
            Self::One(first) if *first == p => {}
            Self::One(first) => *self = Self::Many(vec![*first, p]),
            Self::Many(list) => {
                if !list.contains(&p) {
                    list.push(p);
                }
            }
        }
    }

    fn as_slice(&self) -> &[Parent] {
        match self {
            Self::One(p) => std::slice::from_ref(p),
            Self::Many(list) => list.as_slice(),
        }
    }
}

/// Per-session lazily built index mapping each string-literal token location
/// to all `StringLiteral` AST nodes containing it and every expression's AST
/// parent(s).
pub(super) struct StringizedIndex {
    lit_by_token_loc: HashMap<Loc, Vec<ExprId>>,
    parents: HashMap<ExprId, Parents>,
    /// Enclosing function `DeclId` for each `ReturnStmt` (for checking direct
    /// non-decayed `return #expr;`).
    return_fn: HashMap<StmtId, DeclId>,
    /// Canonical call-operator `DeclId` -> enclosing `LambdaExpr`.
    call_op_lambda_expr: HashMap<DeclId, ExprId>,
    /// Statement inside a lambda body -> enclosing `LambdaExpr`.
    lambda_stmt_expr: HashMap<StmtId, ExprId>,
    /// Declaration inside a lambda body -> enclosing `LambdaExpr`.
    lambda_decl_expr: HashMap<DeclId, ExprId>,
    /// Statements inside a `constexpr`/`consteval` function body, `consteval`
    /// lambda body, or `if consteval` / `if !consteval` immediate branch.
    const_eval_stmts: HashSet<StmtId>,
    /// Declarations inside a `constexpr`/`consteval` function body, `consteval`
    /// lambda body, or `if consteval` / `if !consteval` immediate branch.
    const_eval_decls: HashSet<DeclId>,
}

impl StringizedIndex {
    fn add_parent(&mut self, child: ExprId, parent: Parent) {
        match self.parents.get_mut(&child) {
            Some(existing) => existing.push(parent),
            None => {
                self.parents.insert(child, Parents::One(parent));
            }
        }
    }

    fn add_expr_operand(&mut self, ast: &Ast, op: ExprOperand, parent: Parent) {
        match op {
            ExprOperand::Expr(e) => self.add_parent(e, parent),
            ExprOperand::Profile(p) => {
                if let Some(e) = ast.types.profile_expr(p) {
                    self.add_parent(e, parent);
                }
            }
        }
    }

    fn add_template_arg(&mut self, ast: &Ast, arg: TemplateArg, parent: Parent) {
        let mut stack = vec![arg];
        while let Some(cur) = stack.pop() {
            match cur.view() {
                ArgView::Expr { expr, profile } => {
                    self.add_parent(expr, parent);
                    if let Some(p) = profile
                        && let Some(e) = ast.types.profile_expr(p)
                    {
                        self.add_parent(e, parent);
                    }
                }
                ArgView::Profile(p) => {
                    if let Some(e) = ast.types.profile_expr(p) {
                        self.add_parent(e, parent);
                    }
                }
                ArgView::Pack(inner) => stack.extend_from_slice(ast.types.args(inner)),
                ArgView::Type(_)
                | ArgView::Value { .. }
                | ArgView::Template(_)
                | ArgView::TemplateExpansion { .. }
                | ArgView::Null => {}
            }
        }
    }

    fn add_template_args(&mut self, ast: &Ast, args: ArgListId) {
        for &arg in ast.types.args(args) {
            self.add_template_arg(ast, arg, Parent::TemplateArg);
        }
    }

    fn index_exprs(&mut self, ast: &Ast) {
        let mut children = Vec::new();
        for raw in 1..=u32::try_from(ast.exprs.len()).unwrap_or(0) {
            let e = ExprId::new(raw);
            let node = ast.exprs.get(e);
            match node.kind() {
                ExprKind::StringLiteral => {
                    for tok_loc in ast.exprs.string_token_locs(e, &ast.lists) {
                        self.lit_by_token_loc.entry(tok_loc).or_default().push(e);
                    }
                }
                ExprKind::OpaqueValueExpr => {
                    if let Some(src) = ast.exprs.opaque_source(e) {
                        self.add_parent(src, Parent::Expr(e));
                    }
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    if let Some(extra) = ast.exprs.decl_ref_extra(e)
                        && let Some(targs) = extra.template_args
                    {
                        self.add_template_args(ast, targs);
                    }
                }
                ExprKind::LambdaExpr => {
                    if let Some(call_op) = ast.exprs.lambda(e).call_op {
                        self.call_op_lambda_expr.insert(ast.first(call_op), e);
                    }
                }
                _ => {}
            }
            children.clear();
            ast.exprs.children_into(e, &ast.lists, &mut children);
            for &child in &children {
                self.add_parent(child, Parent::Expr(e));
            }
        }
    }

    fn index_stmts(&mut self, ast: &Ast) {
        for raw in 1..=u32::try_from(ast.stmts.len()).unwrap_or(0) {
            let s = StmtId::new(raw);
            let parent = Parent::Stmt(s);
            match ast.stmts.get(s).kind() {
                StmtKind::ExprStmt => self.add_parent(ast.stmts.expr_stmt_expr(s), parent),
                StmtKind::ReturnStmt => {
                    if let Some(val) = ast.stmts.return_value(s) {
                        self.add_parent(val, parent);
                    }
                }
                StmtKind::IfStmt => {
                    if let Some(cond) = ast.stmts.if_data(s).cond {
                        self.add_parent(cond, parent);
                    }
                }
                StmtKind::SwitchStmt => self.add_parent(ast.stmts.switch_data(s).cond, parent),
                StmtKind::CaseStmt => {
                    let data = ast.stmts.case_data(s);
                    self.add_parent(data.lhs, parent);
                    if let Some(rhs) = data.rhs {
                        self.add_parent(rhs, parent);
                    }
                }
                StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                    let data = ast.stmts.loop_data(s);
                    if let Some(cond) = data.cond {
                        self.add_parent(cond, parent);
                    }
                    if let Some(inc) = data.inc {
                        self.add_parent(inc, parent);
                    }
                }
                StmtKind::CXXForRangeStmt => {
                    let data = ast.stmts.range_for_data(s);
                    if let Some(cond) = data.cond {
                        self.add_parent(cond, parent);
                    }
                    if let Some(inc) = data.inc {
                        self.add_parent(inc, parent);
                    }
                }
                StmtKind::CXXExpansionStmt => {
                    let data = ast.stmts.expansion_data(s);
                    if let Some(init) = data.range_init {
                        self.add_parent(init, parent);
                    }
                    for expr in ast.lists.iter::<ExprId>(data.exprs) {
                        self.add_parent(expr, parent);
                    }
                }
                StmtKind::IndirectGotoStmt => {
                    self.add_parent(ast.stmts.indirect_goto_target(s), parent);
                }
                StmtKind::ContractAssertStmt => {
                    self.add_parent(ast.stmts.contract_cond(s), parent);
                }
                StmtKind::CoreturnStmt => {
                    if let Some(op) = ast.stmts.coreturn_operand(s) {
                        self.add_parent(op, parent);
                    }
                    if let Some(call) = ast.stmts.coreturn_promise_call(s) {
                        self.add_parent(call, parent);
                    }
                }
                StmtKind::CoroutineBodyStmt => {
                    let data = ast.stmts.coroutine_body(s);
                    for expr in [
                        data.init_suspend,
                        data.final_suspend,
                        data.allocate,
                        data.deallocate,
                        data.return_value,
                    ] {
                        self.add_parent(expr, parent);
                    }
                }
                StmtKind::GCCAsmStmt => {
                    for op in ast.stmts.asm_operands(s) {
                        self.add_parent(op.expr, parent);
                    }
                }
                StmtKind::CompoundStmt
                | StmtKind::DeclStmt
                | StmtKind::NullStmt
                | StmtKind::DefaultStmt
                | StmtKind::BreakStmt
                | StmtKind::ContinueStmt
                | StmtKind::LabelStmt
                | StmtKind::GotoStmt
                | StmtKind::AttributedStmt
                | StmtKind::CXXTryStmt
                | StmtKind::CXXCatchStmt => {}
            }
        }
    }

    fn index_decls(&mut self, ast: &Ast) {
        for d in ast.decls.ids() {
            let parent = Parent::Decl(d);
            if let Some(v) = ast.decls.var(d)
                && let Some(init) = v.init
            {
                self.add_parent(init, parent);
            }
            if let Some(p) = ast.decls.param(d)
                && let Some(default_arg) = p.default_arg
            {
                self.add_parent(default_arg, parent);
            }
            if let Some(f) = ast.decls.field(d) {
                if let Some(init) = f.init {
                    self.add_parent(init, parent);
                }
                if let Some(bw) = f.bit_width {
                    self.add_parent(bw, parent);
                }
            }
            if let Some(sa) = ast.decls.static_assert(d) {
                self.add_parent(sa.cond, parent);
                if let Some(msg) = sa.message {
                    self.add_parent(msg, parent);
                }
            }
            if ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm
                && let Some(&def) = ast.templates.defaults.get(d)
            {
                self.add_template_arg(ast, def, Parent::TemplateArg);
            }
            if let Some(en) = ast.decls.enumerator(d)
                && let Some(init) = en.init
            {
                self.add_parent(init, parent);
            }
            if let Some(asm_str) = ast.file_scope_asm_string(d) {
                self.add_parent(asm_str, parent);
            }
            for ci in ast.ctor_inits(d) {
                self.add_parent(ci.init, parent);
            }
            if let Some(func) = ast.decls.function(d)
                && let Some(body) = func.body
            {
                self.record_returns(ast, d, body);
            }
        }
    }

    fn record_returns(&mut self, ast: &Ast, func: DeclId, root: StmtId) {
        let lam_expr = self.call_op_lambda_expr.get(&ast.first(func)).copied();
        let fn_const_eval = ast.decls.function(func).is_some_and(|f| {
            if lam_expr.is_some() {
                f.spec.constexpr_kind() == ConstexprKind::Consteval || f.spec.escalated()
            } else {
                f.spec.constexpr_kind() != ConstexprKind::None || f.spec.escalated()
            }
        });
        let mut stack = vec![(root, fn_const_eval)];
        while let Some((s, in_ce)) = stack.pop() {
            if let Some(le) = lam_expr {
                self.lambda_stmt_expr.insert(s, le);
            }
            if in_ce {
                self.const_eval_stmts.insert(s);
            }
            match ast.stmts.get(s).kind() {
                StmtKind::ReturnStmt => {
                    self.return_fn.insert(s, func);
                }
                StmtKind::DeclStmt => {
                    for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)) {
                        if let Some(le) = lam_expr {
                            self.lambda_decl_expr.insert(d, le);
                        }
                        if in_ce {
                            self.const_eval_decls.insert(d);
                        }
                    }
                }
                StmtKind::CompoundStmt => {
                    stack.extend(
                        ast.lists
                            .iter::<StmtId>(ast.stmts.compound_body(s))
                            .map(|sub| (sub, in_ce)),
                    );
                }
                StmtKind::IfStmt => {
                    let aux = ast.stmts.get(s).aux();
                    let d = ast.stmts.if_data(s);
                    stack.extend(d.init.map(|x| (x, in_ce)));
                    stack.extend(d.then.map(|x| (x, in_ce || aux == IfKind::Consteval as u16)));
                    stack.extend(d.els.map(|x| (x, in_ce || aux == IfKind::NotConsteval as u16)));
                }
                StmtKind::SwitchStmt => {
                    let d = ast.stmts.switch_data(s);
                    stack.extend(d.init.map(|x| (x, in_ce)));
                    stack.push((d.body, in_ce));
                }
                StmtKind::CaseStmt => stack.push((ast.stmts.case_data(s).sub, in_ce)),
                StmtKind::DefaultStmt => stack.push((ast.stmts.default_sub(s), in_ce)),
                StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                    stack.push((ast.stmts.sub_stmt(s), in_ce));
                }
                StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                    let d = ast.stmts.loop_data(s);
                    stack.extend(d.init.map(|x| (x, in_ce)));
                    stack.extend(d.body.map(|x| (x, in_ce)));
                }
                StmtKind::CXXForRangeStmt => {
                    let d = ast.stmts.range_for_data(s);
                    stack.extend(d.init.map(|x| (x, in_ce)));
                    stack.push((d.body, in_ce));
                }
                StmtKind::CXXExpansionStmt => {
                    let d = ast.stmts.expansion_data(s);
                    stack.extend(d.init.map(|x| (x, in_ce)));
                    stack.push((d.body, in_ce));
                }
                StmtKind::CXXTryStmt => {
                    stack.push((ast.stmts.try_block(s), in_ce));
                    stack.extend(
                        ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)).map(|h| (h, in_ce)),
                    );
                }
                StmtKind::CXXCatchStmt => stack.push((ast.stmts.catch_block(s), in_ce)),
                StmtKind::CoroutineBodyStmt => {
                    stack.push((ast.stmts.coroutine_body(s).body, in_ce));
                }
                StmtKind::ExprStmt
                | StmtKind::NullStmt
                | StmtKind::BreakStmt
                | StmtKind::ContinueStmt
                | StmtKind::GotoStmt
                | StmtKind::IndirectGotoStmt
                | StmtKind::CoreturnStmt
                | StmtKind::GCCAsmStmt
                | StmtKind::ContractAssertStmt => {}
            }
        }
    }

    fn index_types(&mut self, ast: &Ast) {
        for raw in 1..=u32::try_from(ast.types.len()).unwrap_or(0) {
            let t = TypeId::new(raw);
            match ast.types.view(t) {
                TypeView::Decltype { expr, .. }
                | TypeView::TypeOf { operand: TypeOfOperand::Expr(expr), .. } => {
                    self.add_parent(expr, Parent::TypeQuery);
                }
                TypeView::DependentDecltype(prof)
                | TypeView::TypeOf { operand: TypeOfOperand::Profile(prof), .. } => {
                    if let Some(expr) = ast.types.profile_expr(prof) {
                        self.add_parent(expr, Parent::TypeQuery);
                    }
                }
                TypeView::ConstantArray(arr) => {
                    if let Some(size) = arr.size_expr {
                        self.add_parent(size, Parent::TypeExpr);
                    }
                }
                TypeView::VariableArray { size, .. } => self.add_parent(size, Parent::TypeExpr),
                TypeView::DependentSizedArray { size, .. } => {
                    self.add_expr_operand(ast, size, Parent::TypeExpr);
                }
                TypeView::BitInt { width_expr: Some(e), .. }
                | TypeView::Vector { size_expr: Some(e), .. } => {
                    self.add_parent(e, Parent::TypeExpr);
                }
                TypeView::DependentBitInt { width: op, .. }
                | TypeView::DependentVector { size: op, .. }
                | TypeView::PackIndexing { index: op, .. }
                | TypeView::Splice { operand: op, .. }
                | TypeView::DependentAddrSpace { space: op, .. } => {
                    self.add_expr_operand(ast, op, Parent::TypeExpr);
                }
                TypeView::TemplateSpecialization { args, .. }
                | TypeView::DependentTemplateSpecialization { args, .. } => {
                    self.add_template_args(ast, args);
                }
                _ => {}
            }
        }
    }

    pub(super) fn build(ast: &Ast) -> Self {
        let mut idx = Self {
            lit_by_token_loc: HashMap::new(),
            parents: HashMap::new(),
            return_fn: HashMap::new(),
            call_op_lambda_expr: HashMap::new(),
            lambda_stmt_expr: HashMap::new(),
            lambda_decl_expr: HashMap::new(),
            const_eval_stmts: HashSet::new(),
            const_eval_decls: HashSet::new(),
        };
        idx.index_exprs(ast);
        idx.index_stmts(ast);
        idx.index_decls(ast);
        idx.index_types(ast);
        idx
    }

    fn parents_of(&self, e: ExprId) -> &[Parent] {
        self.parents.get(&e).map_or(&[], Parents::as_slice)
    }
}

/// Classifies all AST landings of the delivered stringized literal token at
/// `at`, combining multiple nodes (e.g. template pattern + instantiations) with
/// the fail-closed lattice `LengthObserved > Unknown > Decays`.
pub(super) fn classify(session: &RequalSession<'_, '_>, at: Loc) -> StringizedLandingKind {
    let ast = session.ast;
    let index = session.landing.stringized_index.get_or_init(|| StringizedIndex::build(ast));
    let Some(lits) = index.lit_by_token_loc.get(&at) else {
        return StringizedLandingKind::Unknown;
    };
    if lits.is_empty() {
        return StringizedLandingKind::Unknown;
    }
    let mut overall = StringizedLandingKind::Decays;
    for &lit in lits {
        let mut kind = classify_undecayed(ast, index, lit, 0);
        if let Some(ctad_kind) = lookup_sema_ctad_check(ast, lit) {
            kind = kind.join(ctad_kind);
        }
        if kind == StringizedLandingKind::Decays
            && reaches_manifestly_constant_evaluated(ast, index, lit)
        {
            kind = StringizedLandingKind::Unknown;
        }
        overall = overall.join(kind);
        if overall == StringizedLandingKind::LengthObserved {
            return overall;
        }
    }
    overall
}

/// Returns `true` if `lit` reaches a manifestly constant-evaluated context
/// (`[expr.const]/19`: template argument, `static_assert`, `if constexpr`,
/// `constexpr`/`constinit` initializer, `case`, enumerator, bit-field width,
/// `ConstantExpr`, or type-level expression). In any such context, even a
/// decayed `const char *` can have its characters or length observed at compile
/// time through a `constexpr` call, so the landing fails closed as `Unknown`.
fn reaches_manifestly_constant_evaluated(ast: &Ast, index: &StringizedIndex, lit: ExprId) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![(lit, 0usize)];
    visited.insert(lit);
    while let Some((cur, depth)) = stack.pop() {
        if depth >= MAX_WALK_DEPTH {
            return true;
        }
        for &parent in index.parents_of(cur) {
            match parent {
                Parent::TemplateArg | Parent::TypeExpr => return true,
                Parent::TypeQuery => {}
                Parent::Expr(p) => {
                    if ast.exprs.get(p).kind() == ExprKind::ConstantExpr {
                        return true;
                    }
                    if visited.insert(p) {
                        stack.push((p, depth + 1));
                    }
                }
                Parent::Stmt(s) => {
                    if index.const_eval_stmts.contains(&s) {
                        return true;
                    }
                    let snode = ast.stmts.get(s);
                    match snode.kind() {
                        StmtKind::CaseStmt => return true,
                        StmtKind::IfStmt if snode.aux() == IfKind::Constexpr as u16 => {
                            return true;
                        }
                        _ => {}
                    }
                    if let Some(&le) = index.lambda_stmt_expr.get(&s)
                        && visited.insert(le)
                    {
                        stack.push((le, depth + 1));
                    }
                }
                Parent::Decl(d) => {
                    if index.const_eval_decls.contains(&d) {
                        return true;
                    }
                    match ast.decls.get(d).kind() {
                        DeclKind::StaticAssert
                        | DeclKind::EnumConstant
                        | DeclKind::NonTypeTemplateParm => return true,
                        DeclKind::Field
                            if ast.decls.field(d).is_some_and(|f| f.bit_width == Some(cur)) =>
                        {
                            return true;
                        }
                        DeclKind::CXXConstructor
                            if ast.decls.function(d).is_some_and(|f| {
                                f.spec.constexpr_kind() != ConstexprKind::None || f.spec.escalated()
                            }) =>
                        {
                            return true;
                        }
                        DeclKind::Var
                        | DeclKind::VarTemplateSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                            if ast.decls.var(d).is_some_and(|v| {
                                v.spec.is_constexpr() || v.spec.is_constinit()
                            }) || is_const_integral_or_enum_var(ast, d) =>
                        {
                            return true;
                        }
                        _ => {}
                    }
                    if let Some(&le) = index.lambda_decl_expr.get(&d)
                        && visited.insert(le)
                    {
                        stack.push((le, depth + 1));
                    }
                }
            }
        }
    }
    false
}

const MAX_WALK_DEPTH: usize = 64;

/// Classifies a string-literal expression `cur` that has NOT yet undergone
/// `ArrayToPointerDecay` (its type is still an array `const char[N]`).
fn classify_undecayed(
    ast: &Ast,
    index: &StringizedIndex,
    cur: ExprId,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if depth >= MAX_WALK_DEPTH {
        return K::Unknown;
    }
    let parents = index.parents_of(cur);
    if parents.is_empty() {
        return K::Unknown;
    }
    let mut overall = K::Decays;
    for &parent in parents {
        let k = match parent {
            Parent::TypeQuery | Parent::TemplateArg => K::LengthObserved,
            Parent::TypeExpr => K::Unknown,
            Parent::Decl(d) => classify_undecayed_decl(ast, d, cur),
            Parent::Stmt(s) => classify_undecayed_stmt(ast, index, s),
            Parent::Expr(p) => classify_undecayed_expr(ast, index, p, cur, depth + 1),
        };
        overall = overall.join(k);
        if overall == K::LengthObserved {
            return overall;
        }
    }
    overall
}

fn classify_undecayed_decl(ast: &Ast, d: DeclId, cur: ExprId) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let node = ast.decls.get(d);
    match node.kind() {
        DeclKind::Var
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => {
            if ast.decls.is_decomposition(d) {
                return K::LengthObserved;
            }
            let Some(ty) = node.ty() else { return K::Unknown };
            if is_array_or_ref_to_array(ast, ty) { K::LengthObserved } else { K::Unknown }
        }
        DeclKind::Field | DeclKind::ParmVar => {
            let Some(ty) = node.ty() else { return K::Unknown };
            if is_array_or_ref_to_array(ast, ty) { K::LengthObserved } else { K::Unknown }
        }
        DeclKind::CXXConstructor => {
            for ci in ast.ctor_inits(d) {
                if ci.init != cur {
                    continue;
                }
                if ci.kind == CtorInitKind::Field
                    && let Some(field_ty) = ast.decls.get(DeclId::new(ci.target)).ty()
                    && is_array_or_ref_to_array(ast, field_ty)
                {
                    return K::LengthObserved;
                }
            }
            K::Unknown
        }
        _ => K::Unknown,
    }
}

fn classify_undecayed_stmt(ast: &Ast, index: &StringizedIndex, s: StmtId) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    match ast.stmts.get(s).kind() {
        StmtKind::ReturnStmt => {
            if let Some(&func) = index.return_fn.get(&s)
                && let Some(fn_ty) = ast.decls.get(func).ty()
                && let Some(proto) = ast.types.proto(fn_ty)
                && is_array_or_ref_to_array(ast, proto.ret())
            {
                return K::LengthObserved;
            }
            K::Unknown
        }
        // C++11 range-for (`for (char c : #expr)`) desugars to a hidden
        // `auto&& __range = #expr` `VarDecl` handled in `classify_undecayed_decl`.
        StmtKind::CXXExpansionStmt => K::LengthObserved,
        _ => K::Unknown,
    }
}

fn classify_undecayed_expr(
    ast: &Ast,
    index: &StringizedIndex,
    p: ExprId,
    child: ExprId,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let pnode = ast.exprs.get(p);
    match pnode.kind() {
        ExprKind::ParenExpr
        | ExprKind::ConstantExpr
        | ExprKind::ExprWithCleanups
        | ExprKind::OpaqueValueExpr => classify_undecayed(ast, index, p, depth),
        ExprKind::UnaryOperator => match ast.exprs.unary_op(p) {
            UnaryOp::Extension => classify_undecayed(ast, index, p, depth),
            UnaryOp::AddrOf => K::LengthObserved,
            _ => K::Unknown,
        },
        ExprKind::ImplicitCastExpr => match ast.exprs.cast_kind(p) {
            CastKind::ArrayToPointerDecay => classify_decayed(ast, index, p, false, false, depth),
            CastKind::NoOp if is_array_type(ast, pnode.ty()) => {
                classify_undecayed(ast, index, p, depth)
            }
            CastKind::ToVoid => K::Decays,
            _ => K::Unknown,
        },
        k if k.is_explicit_cast() => match ast.exprs.cast_kind(p) {
            CastKind::ArrayToPointerDecay => classify_decayed(ast, index, p, false, true, depth),
            CastKind::ToVoid => K::Decays,
            _ if is_array_or_ref_to_array(ast, pnode.ty()) => K::LengthObserved,
            _ => K::Unknown,
        },
        ExprKind::UnaryExprOrTypeTraitExpr
        | ExprKind::CXXTypeidExpr
        | ExprKind::ArrayTypeTraitExpr
        | ExprKind::TypeTraitExpr
        | ExprKind::ExpressionTraitExpr
        | ExprKind::ArraySubscriptExpr => K::LengthObserved,
        ExprKind::ConditionalOperator
        | ExprKind::BinaryConditionalOperator
        | ExprKind::CXXConstructExpr
        | ExprKind::CXXTemporaryObjectExpr => {
            if is_dependent_expr(ast, p) {
                K::Unknown
            } else {
                K::LengthObserved
            }
        }
        ExprKind::BinaryOperator => match ast.exprs.binary_op(p) {
            BinaryOp::Comma => {
                let [lhs, rhs] = ast.exprs.operands(p);
                if child == rhs {
                    classify_undecayed(ast, index, p, depth)
                } else if child == lhs && !is_dependent_expr(ast, p) {
                    K::Decays
                } else {
                    K::Unknown
                }
            }
            _ => K::Unknown,
        },
        ExprKind::InitListExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::CXXBindTemporaryExpr => {
            if is_dependent_expr(ast, p) {
                K::Unknown
            } else if is_array_or_ref_to_array(ast, pnode.ty()) {
                K::LengthObserved
            } else if pnode.kind() == ExprKind::InitListExpr {
                // Non-dependent braced initialization containing an un-decayed
                // string literal initializes a `char[N]` array subobject
                // (pointers always receive an `ArrayToPointerDecay` cast).
                K::LengthObserved
            } else {
                classify_undecayed(ast, index, p, depth)
            }
        }
        ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
            if is_dependent_expr(ast, p) {
                K::Unknown
            } else {
                // Resolved call (direct, member, operator, or function-pointer)
                // receiving an un-decayed string literal binds the literal
                // directly as an array reference (`const char(&)[N]`).
                K::LengthObserved
            }
        }
        _ => K::Unknown,
    }
}

/// Classifies an expression `cur` that HAS undergone `ArrayToPointerDecay`
/// (pointer value). `through_cond_op` tracks whether `cur` passed through a
/// conditional operator (`cond ? #expr : other`) whose type could flip back to
/// an array reference if the rename makes both arms equal in length.
fn classify_decayed(
    ast: &Ast,
    index: &StringizedIndex,
    cur: ExprId,
    through_cond_op: bool,
    explicit_ptr_cast: bool,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if depth >= MAX_WALK_DEPTH {
        return K::Unknown;
    }
    let parents = index.parents_of(cur);
    if parents.is_empty() {
        return K::Unknown;
    }
    let mut overall = K::Decays;
    for &parent in parents {
        let k = match parent {
            Parent::TypeQuery => {
                if through_cond_op {
                    K::LengthObserved
                } else {
                    K::Decays
                }
            }
            Parent::TemplateArg => K::LengthObserved,
            Parent::TypeExpr => K::Unknown,
            Parent::Decl(d) => classify_decayed_decl(ast, d, through_cond_op),
            Parent::Stmt(s) => classify_decayed_stmt(ast, s, through_cond_op),
            Parent::Expr(p) => classify_decayed_expr(
                ast,
                index,
                p,
                cur,
                through_cond_op,
                explicit_ptr_cast,
                depth + 1,
            ),
        };
        overall = overall.join(k);
        if overall == K::LengthObserved {
            return overall;
        }
    }
    overall
}

fn classify_decayed_decl(ast: &Ast, d: DeclId, through_cond_op: bool) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let node = ast.decls.get(d);
    match node.kind() {
        DeclKind::Var
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => {
            if ast.decls.is_decomposition(d) {
                return K::LengthObserved;
            }
            let Some(ty) = node.ty() else { return K::Unknown };
            if is_array_or_ref_to_array(ast, ty) {
                return K::LengthObserved;
            }
            if through_cond_op
                && ast.decls.var(d).is_some_and(|v| {
                    matches!(v.spec.placeholder(), kiln_ast::decl::VarPlaceholder::DecltypeAuto)
                })
            {
                return K::LengthObserved;
            }
            if is_pointer_or_bool_type(ast, ty) { K::Decays } else { K::Unknown }
        }
        DeclKind::Field | DeclKind::ParmVar => {
            let Some(ty) = node.ty() else { return K::Unknown };
            if is_pointer_or_bool_type(ast, ty) { K::Decays } else { K::Unknown }
        }
        DeclKind::CXXConstructor => K::Decays,
        _ => K::Unknown,
    }
}

fn classify_decayed_stmt(ast: &Ast, s: StmtId, through_cond_op: bool) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    match ast.stmts.get(s).kind() {
        StmtKind::ExprStmt
        | StmtKind::IfStmt
        | StmtKind::WhileStmt
        | StmtKind::DoStmt
        | StmtKind::ForStmt => K::Decays,
        StmtKind::ReturnStmt => {
            if through_cond_op {
                K::Unknown
            } else {
                K::Decays
            }
        }
        _ => K::Unknown,
    }
}

#[allow(clippy::too_many_lines)]
fn classify_decayed_expr(
    ast: &Ast,
    index: &StringizedIndex,
    p: ExprId,
    child: ExprId,
    through_cond_op: bool,
    explicit_ptr_cast: bool,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let pnode = ast.exprs.get(p);
    match pnode.kind() {
        ExprKind::ParenExpr
        | ExprKind::ConstantExpr
        | ExprKind::ExprWithCleanups
        | ExprKind::OpaqueValueExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::CXXBindTemporaryExpr => {
            classify_decayed(ast, index, p, through_cond_op, explicit_ptr_cast, depth)
        }
        ExprKind::ImplicitCastExpr => match ast.exprs.cast_kind(p) {
            CastKind::NoOp
            | CastKind::BitCast
            | CastKind::PointerToBoolean
            | CastKind::AddressSpaceConversion
            | CastKind::ConstructorConversion => {
                classify_decayed(ast, index, p, through_cond_op, explicit_ptr_cast, depth)
            }
            CastKind::ToVoid => K::Decays,
            _ => K::Unknown,
        },
        k if k.is_explicit_cast() => match ast.exprs.cast_kind(p) {
            CastKind::ToVoid => K::Decays,
            CastKind::NoOp
            | CastKind::BitCast
            | CastKind::PointerToBoolean
            | CastKind::PointerToIntegral
            | CastKind::AddressSpaceConversion => {
                // An explicit cast fixes the result type independently of any
                // enclosing conditional operator's arm lengths.
                classify_decayed(ast, index, p, false, true, depth)
            }
            _ => K::Unknown,
        },
        ExprKind::UnaryExprOrTypeTraitExpr | ExprKind::CXXTypeidExpr => {
            if through_cond_op {
                K::LengthObserved
            } else {
                K::Decays
            }
        }
        ExprKind::ArraySubscriptExpr => K::LengthObserved,
        ExprKind::UnaryOperator => match ast.exprs.unary_op(p) {
            UnaryOp::LNot => K::Decays,
            UnaryOp::Extension => {
                classify_decayed(ast, index, p, through_cond_op, explicit_ptr_cast, depth)
            }
            _ => K::Unknown,
        },
        ExprKind::BinaryOperator => match ast.exprs.binary_op(p) {
            BinaryOp::Add | BinaryOp::Sub => K::LengthObserved,
            BinaryOp::Assign
            | BinaryOp::EQ
            | BinaryOp::NE
            | BinaryOp::LT
            | BinaryOp::GT
            | BinaryOp::LE
            | BinaryOp::GE
            | BinaryOp::LAnd
            | BinaryOp::LOr => K::Decays,
            BinaryOp::Comma => {
                let [lhs, rhs] = ast.exprs.operands(p);
                if child == rhs {
                    classify_decayed(ast, index, p, through_cond_op, explicit_ptr_cast, depth)
                } else if child == lhs {
                    K::Decays
                } else {
                    K::Unknown
                }
            }
            _ => K::Unknown,
        },
        ExprKind::ConditionalOperator => {
            let [then_arm, else_arm] = ast.exprs.cond_arms(p);
            if child == then_arm || child == else_arm {
                classify_decayed(ast, index, p, !explicit_ptr_cast, explicit_ptr_cast, depth)
            } else {
                // Condition operand (`#expr ? a : b`): pointer-to-bool only.
                K::Decays
            }
        }
        ExprKind::BinaryConditionalOperator => {
            let [common, _cond, true_arm, false_arm] =
                ast.exprs.binary_conditional_operands(p, &ast.lists);
            if child == common || child == true_arm || child == false_arm {
                classify_decayed(ast, index, p, !explicit_ptr_cast, explicit_ptr_cast, depth)
            } else {
                K::Decays
            }
        }
        ExprKind::InitListExpr => {
            if is_dependent_expr(ast, p) {
                return K::Unknown;
            }
            classify_decayed_wrapper_parents(
                ast,
                index,
                p,
                through_cond_op,
                explicit_ptr_cast,
                depth,
                K::Unknown,
            )
        }
        ExprKind::CXXThrowExpr => K::Decays,
        ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
            classify_decayed_call(ast, p, child, explicit_ptr_cast)
        }
        ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
            let ctor_kind = classify_decayed_construct(ast, p, child, explicit_ptr_cast);
            if ctor_kind != K::Decays {
                return ctor_kind;
            }
            if pnode.kind() == ExprKind::CXXConstructExpr {
                // Only an implicit converting constructor (`ConstructorConversion`)
                // can serve as an argument conversion to an enclosing call,
                // operator, or constructor whose overload set may have a
                // competing `const char(&)[N]` sibling.
                classify_after_converting_ctor(
                    ast,
                    index,
                    p,
                    through_cond_op,
                    explicit_ptr_cast,
                    depth,
                )
            } else {
                K::Decays
            }
        }
        _ => K::Unknown,
    }
}

fn classify_after_converting_ctor(
    ast: &Ast,
    index: &StringizedIndex,
    ctor_expr: ExprId,
    through_cond_op: bool,
    explicit_ptr_cast: bool,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let mut overall = K::Decays;
    for &parent in index.parents_of(ctor_expr) {
        if let Parent::Expr(conv) = parent
            && ast.exprs.get(conv).kind() == ExprKind::ImplicitCastExpr
            && ast.exprs.cast_kind(conv) == CastKind::ConstructorConversion
        {
            let k = classify_converting_ctor_consumer(
                ast,
                index,
                conv,
                through_cond_op,
                explicit_ptr_cast,
                depth + 1,
            );
            overall = overall.join(k);
            if overall == K::LengthObserved {
                return overall;
            }
        }
    }
    overall
}

fn classify_converting_ctor_consumer(
    ast: &Ast,
    index: &StringizedIndex,
    cur: ExprId,
    through_cond_op: bool,
    explicit_ptr_cast: bool,
    depth: usize,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if depth >= MAX_WALK_DEPTH {
        return K::Unknown;
    }
    let mut overall = K::Decays;
    for &parent in index.parents_of(cur) {
        let k = match parent {
            Parent::Decl(d) => {
                if ast.decls.is_decomposition(d) {
                    K::LengthObserved
                } else {
                    K::Decays
                }
            }
            Parent::Stmt(_) | Parent::TypeQuery => K::Decays,
            Parent::TemplateArg => K::LengthObserved,
            Parent::TypeExpr => K::Unknown,
            Parent::Expr(ep) => match ast.exprs.get(ep).kind() {
                ExprKind::ParenExpr
                | ExprKind::ConstantExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::OpaqueValueExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr => classify_converting_ctor_consumer(
                    ast,
                    index,
                    ep,
                    through_cond_op,
                    explicit_ptr_cast,
                    depth + 1,
                ),
                ExprKind::ImplicitCastExpr
                    if matches!(
                        ast.exprs.cast_kind(ep),
                        CastKind::NoOp | CastKind::ConstructorConversion
                    ) =>
                {
                    classify_converting_ctor_consumer(
                        ast,
                        index,
                        ep,
                        through_cond_op,
                        explicit_ptr_cast,
                        depth + 1,
                    )
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr => {
                    classify_decayed_call(ast, ep, cur, explicit_ptr_cast)
                }
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    classify_decayed_construct(ast, ep, cur, explicit_ptr_cast)
                }
                ExprKind::InitListExpr => {
                    if is_dependent_expr(ast, ep) {
                        K::Unknown
                    } else {
                        classify_decayed_wrapper_parents(
                            ast,
                            index,
                            ep,
                            through_cond_op,
                            explicit_ptr_cast,
                            depth + 1,
                            K::Decays,
                        )
                    }
                }
                _ => K::Decays,
            },
        };
        overall = overall.join(k);
        if overall == K::LengthObserved {
            return overall;
        }
    }
    overall
}

fn classify_decayed_wrapper_parents(
    ast: &Ast,
    index: &StringizedIndex,
    p: ExprId,
    through_cond_op: bool,
    explicit_ptr_cast: bool,
    depth: usize,
    empty_fallback: StringizedLandingKind,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    let parents = index.parents_of(p);
    if parents.is_empty() {
        return empty_fallback;
    }
    let mut overall = K::Decays;
    for &parent in parents {
        let k = match parent {
            Parent::Decl(d) => {
                if ast.decls.is_decomposition(d) {
                    K::LengthObserved
                } else {
                    K::Decays
                }
            }
            Parent::Stmt(_) => K::Decays,
            Parent::Expr(ep) => classify_decayed_expr(
                ast,
                index,
                ep,
                p,
                through_cond_op,
                explicit_ptr_cast,
                depth + 1,
            ),
            Parent::TypeQuery => {
                if through_cond_op {
                    K::LengthObserved
                } else {
                    K::Decays
                }
            }
            Parent::TemplateArg => K::LengthObserved,
            Parent::TypeExpr => K::Unknown,
        };
        overall = overall.join(k);
    }
    overall
}

/// Checks a resolved call receiving a decayed string literal as `arg_expr`,
/// certifying solely through sema's recorded candidate-set check in
/// `ast.stringized_call_checks`.
fn classify_decayed_call(
    ast: &Ast,
    call: ExprId,
    arg_expr: ExprId,
    explicit_ptr_cast: bool,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if is_dependent_expr(ast, call) {
        return K::Unknown;
    }
    let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.call_args(call)).collect();
    let Some(arg_idx) = args.iter().position(|&a| a == arg_expr) else {
        // `arg_expr` is the callee itself (e.g. invalid/non-argument slot).
        return K::Unknown;
    };
    if let Some(callee_decl) = resolve_call_callee(ast, call)
        && ast.decls.get(callee_decl).name().kind() == DeclNameKind::LiteralOperator
    {
        // String user-defined literal (`#expr ""_sv` passes `(ptr, len)`):
        // length is explicitly synthesized and observed.
        return K::LengthObserved;
    }
    if explicit_ptr_cast {
        // An explicit pointer cast (`static_cast<const char *>(#expr)`) already
        // fixed the argument type to a pointer before overload resolution, so
        // changing the literal's array bound cannot affect the call.
        return K::Decays;
    }
    lookup_sema_call_check(ast, call, arg_idx)
}

/// Checks a constructor invocation receiving a decayed string literal, certifying
/// solely through sema's recorded candidate-set check in
/// `ast.stringized_call_checks`.
fn classify_decayed_construct(
    ast: &Ast,
    expr: ExprId,
    arg_expr: ExprId,
    explicit_ptr_cast: bool,
) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if is_dependent_expr(ast, expr) {
        return K::Unknown;
    }
    let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.construct_args(expr)).collect();
    let Some(arg_idx) = args.iter().position(|&a| a == arg_expr) else {
        return K::Unknown;
    };
    if explicit_ptr_cast {
        return K::Decays;
    }
    lookup_sema_call_check(ast, expr, arg_idx)
}

fn lookup_sema_call_check(ast: &Ast, expr: ExprId, arg_idx: usize) -> StringizedLandingKind {
    let key = (expr, u32::try_from(arg_idx).unwrap_or(u32::MAX));
    match ast.stringized_call_checks.get(&key) {
        Some(StringizedCallCheck::Decays) => StringizedLandingKind::Decays,
        Some(StringizedCallCheck::LengthObserved) => StringizedLandingKind::LengthObserved,
        Some(StringizedCallCheck::Unknown) | None => StringizedLandingKind::Unknown,
    }
}

fn lookup_sema_ctad_check(ast: &Ast, lit: ExprId) -> Option<StringizedLandingKind> {
    match ast.stringized_call_checks.get(&(lit, u32::MAX)) {
        Some(StringizedCallCheck::LengthObserved) => Some(StringizedLandingKind::LengthObserved),
        Some(StringizedCallCheck::Unknown) => Some(StringizedLandingKind::Unknown),
        Some(StringizedCallCheck::Decays) | None => None,
    }
}

/// Returns `true` when `d` is a non-volatile `const` variable of integral or
/// enumeration type, whose initializer is usable in constant expressions
/// (`[expr.const]/3`).
fn is_const_integral_or_enum_var(ast: &Ast, d: DeclId) -> bool {
    let Some(ty) = ast.decls.get(d).ty() else { return false };
    let canon = ast.types.canonical(ty);
    canon.quals().is_const()
        && !canon.quals().is_volatile()
        && (ast.types.is_integral(canon) || matches!(ast.types.view(canon.ty()), TypeView::Enum(_)))
}

fn resolve_call_callee(ast: &Ast, call: ExprId) -> Option<DeclId> {
    let mut e = ast.exprs.callee(call);
    for _ in 0..16 {
        let node = ast.exprs.get(e);
        match node.kind() {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                let d = ast.exprs.decl(e);
                return is_callable_decl(ast, d).then_some(d);
            }
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => {
                e = ast.exprs.first_child(e, &ast.lists)?;
            }
            _ => return None,
        }
    }
    None
}

fn is_callable_decl(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(d).kind(),
        DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXConversion
            | DeclKind::FunctionTemplate
    )
}

fn is_dependent_expr(ast: &Ast, e: ExprId) -> bool {
    let deps = ast.exprs.get(e).deps();
    deps.contains(ExprDeps::TYPE)
        || deps.contains(ExprDeps::VALUE)
        || deps.contains(ExprDeps::INSTANTIATION)
}

fn is_array_type(ast: &Ast, ty: QualType) -> bool {
    matches!(
        ast.types.canonical_view(ty),
        TypeView::ConstantArray(_)
            | TypeView::DependentSizedArray { .. }
            | TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
    )
}

fn is_array_or_ref_to_array(ast: &Ast, ty: QualType) -> bool {
    match ast.types.canonical_view(ty) {
        TypeView::ConstantArray(_)
        | TypeView::DependentSizedArray { .. }
        | TypeView::IncompleteArray(_)
        | TypeView::VariableArray { .. } => true,
        TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => is_array_type(ast, inner),
        _ => false,
    }
}

fn is_pointer_or_bool_type(ast: &Ast, ty: QualType) -> bool {
    matches!(
        ast.types.canonical_view(ty),
        TypeView::Pointer(_) | TypeView::Builtin(kiln_ast::types::BuiltinType::Bool)
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::types::{TargetTypes, TypeContext};
    use kiln_lex::Interner;

    use super::*;

    #[test]
    fn unrecorded_sema_call_check_fails_closed_as_unknown() {
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(TargetTypes::default()));
        assert_eq!(lookup_sema_call_check(&ast, ExprId::new(1), 0), StringizedLandingKind::Unknown);
        assert_eq!(lookup_sema_ctad_check(&ast, ExprId::new(1)), None);
    }
}
