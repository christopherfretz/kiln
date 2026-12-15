//! Classification of where a stringized macro argument (`#param`) lands in the
//! AST (spec/ast.md "Namespace qualifier edits at a written site", WP-5330).
//!
//! Respelling a macro argument changes the spelling—and therefore potentially
//! the length—of any `#param` string literal made from it. A stringized copy
//! is admissible only when every AST landing of the delivered string literal
//! is proved [`StringizedLandingKind::Decays`].

use std::collections::{HashMap, HashSet};

use kiln_ast::Ast;
use kiln_ast::decl::{CtorInitKind, DeclKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprKind, UnaryOp};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, QualType, StmtId, TypeId};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{ArgView, ExprOperand, TypeOfOperand, TypeView};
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

    fn add_template_args(&mut self, ast: &Ast, args: ArgListId) {
        let mut stack = vec![args];
        while let Some(list) = stack.pop() {
            for &arg in ast.types.args(list) {
                match arg.view() {
                    ArgView::Expr { expr, profile } => {
                        self.add_parent(expr, Parent::TemplateArg);
                        if let Some(p) = profile
                            && let Some(e) = ast.types.profile_expr(p)
                        {
                            self.add_parent(e, Parent::TemplateArg);
                        }
                    }
                    ArgView::Profile(p) => {
                        if let Some(e) = ast.types.profile_expr(p) {
                            self.add_parent(e, Parent::TemplateArg);
                        }
                    }
                    ArgView::Pack(inner) => stack.push(inner),
                    ArgView::Type(_)
                    | ArgView::Value { .. }
                    | ArgView::Template(_)
                    | ArgView::TemplateExpansion { .. }
                    | ArgView::Null => {}
                }
            }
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
        let mut stack = vec![root];
        while let Some(s) = stack.pop() {
            match ast.stmts.get(s).kind() {
                StmtKind::ReturnStmt => {
                    self.return_fn.insert(s, func);
                }
                StmtKind::CompoundStmt => {
                    stack.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
                }
                StmtKind::IfStmt => {
                    let d = ast.stmts.if_data(s);
                    stack.extend(d.init);
                    stack.extend(d.then);
                    stack.extend(d.els);
                }
                StmtKind::SwitchStmt => {
                    let d = ast.stmts.switch_data(s);
                    stack.extend(d.init);
                    stack.push(d.body);
                }
                StmtKind::CaseStmt => stack.push(ast.stmts.case_data(s).sub),
                StmtKind::DefaultStmt => stack.push(ast.stmts.default_sub(s)),
                StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                    stack.push(ast.stmts.sub_stmt(s));
                }
                StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                    let d = ast.stmts.loop_data(s);
                    stack.extend(d.init);
                    stack.extend(d.body);
                }
                StmtKind::CXXForRangeStmt => {
                    let d = ast.stmts.range_for_data(s);
                    stack.extend(d.init);
                    stack.push(d.body);
                }
                StmtKind::CXXExpansionStmt => {
                    let d = ast.stmts.expansion_data(s);
                    stack.extend(d.init);
                    stack.push(d.body);
                }
                StmtKind::CXXTryStmt => {
                    stack.push(ast.stmts.try_block(s));
                    stack.extend(ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)));
                }
                StmtKind::CXXCatchStmt => stack.push(ast.stmts.catch_block(s)),
                StmtKind::CoroutineBodyStmt => stack.push(ast.stmts.coroutine_body(s).body),
                StmtKind::DeclStmt
                | StmtKind::ExprStmt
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
        let kind = classify_undecayed(ast, index, lit, 0);
        overall = overall.join(kind);
        if overall == StringizedLandingKind::LengthObserved {
            return overall;
        }
    }
    overall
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
        StmtKind::CXXForRangeStmt | StmtKind::CXXExpansionStmt => K::LengthObserved,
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
            CastKind::ArrayToPointerDecay => classify_decayed(ast, index, p, false, depth),
            CastKind::NoOp if is_array_type(ast, pnode.ty()) => {
                classify_undecayed(ast, index, p, depth)
            }
            CastKind::ToVoid => K::Decays,
            _ => K::Unknown,
        },
        k if k.is_explicit_cast() => match ast.exprs.cast_kind(p) {
            CastKind::ArrayToPointerDecay => classify_decayed(ast, index, p, false, depth),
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
            if is_dependent_expr(ast, p) || resolve_call_callee(ast, p).is_none() {
                K::Unknown
            } else {
                // Resolved call receiving an un-decayed string literal binds
                // the literal directly as an array reference (`const char(&)[N]`).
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
            Parent::Expr(p) => {
                classify_decayed_expr(ast, index, p, cur, through_cond_op, depth + 1)
            }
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
        | ExprKind::CXXBindTemporaryExpr => classify_decayed(ast, index, p, through_cond_op, depth),
        ExprKind::ImplicitCastExpr => match ast.exprs.cast_kind(p) {
            CastKind::NoOp
            | CastKind::BitCast
            | CastKind::PointerToBoolean
            | CastKind::AddressSpaceConversion
            | CastKind::ConstructorConversion => {
                classify_decayed(ast, index, p, through_cond_op, depth)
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
                classify_decayed(ast, index, p, false, depth)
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
            UnaryOp::Extension => classify_decayed(ast, index, p, through_cond_op, depth),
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
                    classify_decayed(ast, index, p, through_cond_op, depth)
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
                classify_decayed(ast, index, p, true, depth)
            } else {
                // Condition operand (`#expr ? a : b`): pointer-to-bool only.
                K::Decays
            }
        }
        ExprKind::BinaryConditionalOperator => {
            let [common, _cond, true_arm, false_arm] =
                ast.exprs.binary_conditional_operands(p, &ast.lists);
            if child == common || child == true_arm || child == false_arm {
                classify_decayed(ast, index, p, true, depth)
            } else {
                K::Decays
            }
        }
        ExprKind::InitListExpr => {
            if is_dependent_expr(ast, p) {
                return K::Unknown;
            }
            classify_decayed_wrapper_parents(ast, index, p, through_cond_op, depth, K::Unknown)
        }
        ExprKind::CXXThrowExpr => K::Decays,
        ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
            classify_decayed_call(ast, p, child)
        }
        ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
            let ctor_kind = classify_decayed_construct(ast, p, child);
            if ctor_kind != K::Decays {
                return ctor_kind;
            }
            // Also walk upward in case this converting constructor was selected
            // as an argument conversion to an overloaded outer call that has a
            // competing `const char(&)[N]` sibling.
            classify_decayed_wrapper_parents(ast, index, p, through_cond_op, depth, K::Decays)
        }
        _ => K::Unknown,
    }
}

fn classify_decayed_wrapper_parents(
    ast: &Ast,
    index: &StringizedIndex,
    p: ExprId,
    through_cond_op: bool,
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
            Parent::Expr(ep) => {
                classify_decayed_expr(ast, index, ep, p, through_cond_op, depth + 1)
            }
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

/// Checks a resolved call receiving a decayed string literal as `arg_expr`.
fn classify_decayed_call(ast: &Ast, call: ExprId, arg_expr: ExprId) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if is_dependent_expr(ast, call) {
        return K::Unknown;
    }
    let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.call_args(call)).collect();
    let Some(arg_idx) = args.iter().position(|&a| a == arg_expr) else {
        // `arg_expr` is the callee itself (e.g. invalid/non-argument slot).
        return K::Unknown;
    };
    let Some(target) = resolve_call_callee(ast, call) else {
        // Indirect call through a function pointer (`fp(#expr)`): single
        // concrete prototype, no overload set.
        let callee_ty = ast.exprs.get(ast.exprs.callee(call)).ty();
        return match ast.types.canonical_view(callee_ty) {
            TypeView::Pointer(pointee) => match ast.types.proto(pointee) {
                Some(proto) => {
                    let params = ast.types.params(proto);
                    if let Some(&pty) = params.get(arg_idx) {
                        if param_may_observe_array_length(ast, pty, true) {
                            K::LengthObserved
                        } else {
                            K::Decays
                        }
                    } else if proto.variadic() {
                        K::Decays
                    } else {
                        K::Unknown
                    }
                }
                None => K::Unknown,
            },
            _ => K::Unknown,
        };
    };

    let callee_decl = target.decl;
    let callee_name = ast.decls.get(callee_decl).name();
    // String user-defined literal (`#expr ""_sv` passes `(ptr, len)`):
    // length is explicitly synthesized and observed!
    if callee_name.kind() == DeclNameKind::LiteralOperator {
        return K::LengthObserved;
    }

    let is_operator_call = ast.exprs.get(call).kind() == ExprKind::CXXOperatorCallExpr;
    let Some(callee_param_idx) = call_param_index(ast, callee_decl, arg_idx, is_operator_call)
    else {
        return K::Unknown;
    };

    // Check the selected callee's own parameter type first.
    if fn_param_observes_length(ast, callee_decl, callee_param_idx) {
        return K::LengthObserved;
    }

    // Collect every candidate sibling in the overload set that could compete if
    // `#expr`'s array length changes.
    let mut visited_ctxs = HashSet::new();
    let mut candidates = Vec::new();
    if let Some(ctx) = ast.decls.get(callee_decl).ctx() {
        collect_overloads_in_ctx(ast, ctx, callee_name, &mut visited_ctxs, &mut candidates);
    }
    if let Some(found) = target.found_decl
        && let Some(found_ctx) = ast.decls.get(found).ctx()
    {
        collect_overloads_in_ctx(ast, found_ctx, callee_name, &mut visited_ctxs, &mut candidates);
    }
    if is_operator_call {
        // Operator calls may combine member candidates on arg 0's class and
        // non-member candidates in its enclosing namespace or TU.
        if let Some(&lhs) = args.first()
            && let Some(rec) = record_of_expr(ast, lhs)
        {
            collect_overloads_in_ctx(ast, rec, callee_name, &mut visited_ctxs, &mut candidates);
            if let Some(ns_ctx) = ast.decls.get(rec).ctx() {
                collect_overloads_in_ctx(
                    ast,
                    ns_ctx,
                    callee_name,
                    &mut visited_ctxs,
                    &mut candidates,
                );
            }
        }
        collect_overloads_in_ctx(ast, ast.tu, callee_name, &mut visited_ctxs, &mut candidates);
    }

    for cand in candidates {
        let Some(c_idx) = call_param_index(ast, cand, arg_idx, is_operator_call) else {
            continue;
        };
        if fn_param_observes_length(ast, cand, c_idx) {
            return K::LengthObserved;
        }
    }

    K::Decays
}

/// Checks a constructor invocation receiving a decayed string literal.
fn classify_decayed_construct(ast: &Ast, expr: ExprId, arg_expr: ExprId) -> StringizedLandingKind {
    use StringizedLandingKind as K;
    if is_dependent_expr(ast, expr) {
        return K::Unknown;
    }
    let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.construct_args(expr)).collect();
    let Some(arg_idx) = args.iter().position(|&a| a == arg_expr) else {
        return K::Unknown;
    };
    let ctor = ast.exprs.constructor(expr);
    if fn_param_observes_length(ast, ctor, arg_idx) {
        return K::LengthObserved;
    }
    if let Some(record) = ast.decls.get(ctor).ctx() {
        let def = ast.definition(record).unwrap_or(record);
        for cand in ast.constructors(def).iter() {
            let resolved = unwrap_candidate(ast, cand);
            if fn_param_observes_length(ast, resolved, arg_idx) {
                return K::LengthObserved;
            }
        }
    }
    K::Decays
}

struct CalleeTarget {
    decl: DeclId,
    found_decl: Option<DeclId>,
}

fn resolve_call_callee(ast: &Ast, call: ExprId) -> Option<CalleeTarget> {
    let mut e = ast.exprs.callee(call);
    for _ in 0..16 {
        let node = ast.exprs.get(e);
        match node.kind() {
            ExprKind::DeclRefExpr => {
                let d = ast.exprs.decl(e);
                if !is_callable_decl(ast, d) {
                    return None;
                }
                let found_decl = ast.exprs.decl_ref_extra(e).and_then(|x| x.found_decl);
                return Some(CalleeTarget { decl: d, found_decl });
            }
            ExprKind::MemberExpr => {
                let d = ast.exprs.decl(e);
                if !is_callable_decl(ast, d) {
                    return None;
                }
                return Some(CalleeTarget { decl: d, found_decl: None });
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

fn unwrap_candidate(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..8 {
        match ast.decls.get(d).kind() {
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                if let Some(target) = ast.using_target(d) {
                    d = target;
                } else {
                    break;
                }
            }
            DeclKind::FunctionTemplate => {
                if let Some(pattern) = ast.template_info(d).and_then(|ti| ti.pattern) {
                    d = pattern;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    d
}

fn call_param_index(
    ast: &Ast,
    cand: DeclId,
    arg_idx: usize,
    is_operator_call: bool,
) -> Option<usize> {
    let decl = ast.decls.get(cand);
    if is_operator_call
        && decl.kind() == DeclKind::CXXMethod
        && ast.decls.function(cand).is_some_and(|f| !f.spec.has_explicit_object())
    {
        arg_idx.checked_sub(1)
    } else {
        Some(arg_idx)
    }
}

fn collect_overloads_in_ctx(
    ast: &Ast,
    ctx: DeclId,
    name: DeclName,
    visited_ctxs: &mut HashSet<DeclId>,
    out: &mut Vec<DeclId>,
) {
    let primary = ast.first(ctx);
    if !visited_ctxs.insert(primary) {
        return;
    }
    for d in ast.lookup_local(primary, name).iter() {
        let resolved = unwrap_candidate(ast, d);
        if is_callable_decl(ast, resolved) {
            out.push(resolved);
        }
    }
    if matches!(
        ast.decls.get(primary).kind(),
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    ) {
        let def = ast.definition(primary).unwrap_or(primary);
        for base in ast.decls.bases(def, &ast.lists) {
            if let Some(base_rec) = ast.types.as_record(base.ty) {
                collect_overloads_in_ctx(ast, base_rec, name, visited_ctxs, out);
            }
        }
    }
}

fn fn_param_observes_length(ast: &Ast, fn_decl: DeclId, param_idx: usize) -> bool {
    let Some(ty) = ast.decls.get(fn_decl).ty() else { return false };
    let Some(proto) = ast.types.proto(ty) else { return false };
    let params = ast.types.params(proto);
    if let Some(&param_ty) = params.get(param_idx) {
        return param_may_observe_array_length(ast, param_ty, true);
    }
    // Check for a trailing parameter pack in a function template pattern
    // (e.g. `template <class... Ts> void f(const Ts&...)`).
    if let Some(&last_ty) = params.last()
        && matches!(ast.types.canonical_view(last_ty), TypeView::PackExpansion { pattern, .. }
            if param_may_observe_array_length(ast, pattern, true))
    {
        return true;
    }
    false
}

/// Returns `true` if a parameter of type `param_ty` can bind an array
/// reference, deduce a template type/bound from `const char[N]`, or (when
/// `allow_user_conv` is `true`, per `[over.ics.user]`) implicitly construct a
/// class whose non-explicit converting constructor observes `const char[N]`.
fn param_may_observe_array_length(ast: &Ast, param_ty: QualType, allow_user_conv: bool) -> bool {
    match ast.types.canonical_view(param_ty) {
        TypeView::ConstantArray(_)
        | TypeView::DependentSizedArray { .. }
        | TypeView::IncompleteArray(_)
        | TypeView::VariableArray { .. } => true,
        TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => {
            match ast.types.canonical_view(inner) {
                TypeView::ConstantArray(_)
                | TypeView::DependentSizedArray { .. }
                | TypeView::IncompleteArray(_)
                | TypeView::VariableArray { .. }
                | TypeView::TemplateTypeParm(_)
                | TypeView::CanonTemplateTypeParm { .. }
                | TypeView::Auto { .. }
                | TypeView::DependentName { .. }
                | TypeView::DependentTemplateSpecialization { .. } => true,
                TypeView::Record(rec) if allow_user_conv => {
                    record_has_length_observing_converting_ctor(ast, rec)
                }
                _ => false,
            }
        }
        TypeView::PackExpansion { pattern, .. } => {
            param_may_observe_array_length(ast, pattern, allow_user_conv)
        }
        TypeView::Record(rec) if allow_user_conv => {
            record_has_length_observing_converting_ctor(ast, rec)
        }
        TypeView::Auto { deduced: Some(d), .. } => {
            param_may_observe_array_length(ast, d, allow_user_conv)
        }
        // Pointers, builtins, enums, member pointers, and by-value template
        // parameters (`template <class T> void f(T)`, which decays
        // `const char[N]` to `const char *` per `[temp.deduct.call]/2`) do not
        // observe the array bound.
        _ => false,
    }
}

fn record_has_length_observing_converting_ctor(ast: &Ast, rec: DeclId) -> bool {
    let def = ast.definition(rec).unwrap_or(rec);
    for cand in ast.constructors(def).iter() {
        let ctor = unwrap_candidate(ast, cand);
        if ast.decls.function(ctor).is_some_and(|f| f.spec.is_explicit()) {
            continue;
        }
        let Some(ty) = ast.decls.get(ctor).ty() else { continue };
        let Some(proto) = ast.types.proto(ty) else { continue };
        let Some(&p0) = ast.types.params(proto).first() else { continue };
        // At most one user-defined conversion is allowed in an implicit
        // conversion sequence (`[over.ics.user]`), so `p0` cannot chain into a
        // second converting constructor (including copy/move constructors).
        if param_may_observe_array_length(ast, p0, false) {
            return true;
        }
    }
    false
}

fn record_of_expr(ast: &Ast, expr: ExprId) -> Option<DeclId> {
    let ty = ast.exprs.get(expr).ty();
    match ast.types.canonical_view(ty) {
        TypeView::Record(rec) => Some(rec),
        TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => ast.types.as_record(inner),
        _ => None,
    }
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
