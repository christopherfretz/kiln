//! WP-5379. Prove a runtime use from a function body down to a direct
//! argument. A decay cast alone does not rule out a size-aware builtin,
//! a different overload, or a constant-expression observer.
use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind as D, FnStorage, ParamData, TemplLinkKind, TlsKind,
    VarStorage,
};
use kiln_ast::expr::{
    BinaryOp, CastKind, ExprKind as E, OffsetofComponent, OffsetofStep, StringKind, TraitKind,
};
use kiln_ast::ids::{AttrId, LambdaId, ListId};
use kiln_ast::stmt::{IfKind, StmtKind as S};
use kiln_ast::templates::Requirement;
use kiln_ast::types::{BuiltinType, Nns, Quals, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, RawId, StmtId};
use kiln_source::Loc;

use super::RequalSession;
mod call_op;
mod friends;
mod holders;
mod stream;
pub(super) use call_op::CallOpFound;
pub(super) use friends::FriendIndex;
pub(super) use holders::LiteralHoldersIndex;
pub use holders::{
    HoldersInexactReason, StringizedHolder, StringizedHolders, stringized_literal_holders,
    stringized_literal_holders_at,
};

/// What the receiving expression proves about a stringized token.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StringizedKind {
    /// Direct runtime pointer decay under WP-5379 D1, D2 or D3.
    Decays,
    /// The expression observes the array type or bound.
    LengthObserved,
    /// In a template pattern (a holder that is itself a template pattern), the
    /// literal is only a direct argument of a call whose resolution is deferred
    /// to instantiation. Proves only that the pattern holds no observer; every
    /// instantiation must be judged on its own. Never answered for a
    /// non-pattern holder.
    Deferred,
    /// No proof, including a literal not in the queried holder, a missing or
    /// ambiguous expression, or an unproved call shape.
    Unknown,
}

/// Classify the delivered location of a stringized token, including a
/// constituent of a concatenation. This does not certify the other
/// landings of an edit. Use [`super::stringized_argument_certificate`]
/// for the entire site.
pub fn stringized_literal_kind(session: &RequalSession<'_, '_>, at: Loc) -> StringizedKind {
    let ast = session.ast;
    let index = session.landing.literals.get_or_init(|| Index::new(ast));
    let Some(Some(site)) = index.sites.get(&at) else { return StringizedKind::Unknown };
    match *site {
        Use::Bound => StringizedKind::LengthObserved,
        Use::Argument(call, i) => classify_argument(session, call, i),
        Use::Ambiguous => StringizedKind::Unknown,
    }
}

/// Classify `literal` within a single enclosing function-like `holder`
/// (WP-5503): an ordinary function, a template pattern, a concrete
/// specialization, an explicit specialization, or a lambda call operator
/// (or an enclosing function lexically containing that lambda).
///
/// Unlike [`stringized_literal_kind`], this judges pattern and each
/// instantiation apart even when they share one `StringLiteral` `ExprId`.
/// [`StringizedKind::Deferred`] is answered only when `holder` itself is a
/// template pattern and proves only that the pattern holds no observer; a
/// non-pattern holder that reaches `literal` only through a generic lambda's
/// call-operator pattern answers [`StringizedKind::Unknown`].
/// [`StringizedKind::Unknown`] covers both a literal absent from `holder` and
/// one present with no proof. To enumerate every direct holder of a literal in
/// the unit together with exactness and the aggregate verdict, use
/// [`stringized_literal_holders`] (or [`stringized_literal_holders_at`]).
pub fn stringized_literal_kind_in(
    session: &RequalSession<'_, '_>,
    holder: DeclId,
    literal: ExprId,
) -> StringizedKind {
    let ast = session.ast;
    // The expression arena is append-only, so every recorded use (decay cast,
    // deferred call, `sizeof`, or resolved call) is a parent pushed after its
    // literal child; a literal with a use is never the last expression.
    if u32::try_from(ast.decls.len()).is_ok_and(|n| holder.index() > n)
        || u32::try_from(ast.exprs.len()).is_ok_and(|n| literal.index() > n)
    {
        return StringizedKind::Unknown;
    }
    if ast.exprs.get(literal).kind() != E::StringLiteral {
        return StringizedKind::Unknown;
    }
    let Some(def) = normalize_function_holder(ast, holder) else {
        return StringizedKind::Unknown;
    };
    let Some(root_mode) = ensure_holder_index(session, def) else {
        return StringizedKind::Unknown;
    };
    let root_is_pattern =
        matches!(root_mode, HolderMode::PatternRuntime | HolderMode::PatternLambda);
    let mut visited_holders = HashSet::new();
    let mut hits = Vec::new();
    collect_holder_hits(session, def, literal, &mut visited_holders, &mut hits);
    if hits.contains(&StringizedKind::LengthObserved) {
        return StringizedKind::LengthObserved;
    }
    match hits.as_slice() {
        [StringizedKind::Deferred] if !root_is_pattern => StringizedKind::Unknown,
        [only] => *only,
        _ => StringizedKind::Unknown,
    }
}

fn classify_argument(session: &RequalSession<'_, '_>, call: ExprId, i: usize) -> StringizedKind {
    let ast = session.ast;
    let ok = match ast.exprs.get(call).kind() {
        E::CXXOperatorCallExpr => {
            (i == 1 && stream::accepts(session, call)) || call_op::accepts(session, call, i)
        }
        E::CallExpr => {
            free_call(ast, call).is_some_and(|d| parameter(ast, d, i, true))
                || static_member_call(session, call, i)
        }
        E::CXXTemporaryObjectExpr | E::CXXConstructExpr => {
            constructor(session, call).is_some_and(|d| parameter(ast, d, i, false))
        }
        _ => false,
    };
    if ok { StringizedKind::Decays } else { StringizedKind::Unknown }
}

/// WP-5520 R1: eligible block-scope automatic local variable whose initializer
/// becomes an evaluated expression root (excludes `constexpr`, `constinit`,
/// `static`, `extern`, `thread_local`, structured bindings, and `INVALID`).
pub(super) fn is_r1_local_var(ast: &Ast, d: DeclId) -> bool {
    let node = ast.decls.get(d);
    if node.kind() != D::Var
        || node.has(DeclFlags::INVALID)
        || ast.decls.decomp_bindings(d).is_some()
    {
        return false;
    }
    let Some(v) = ast.decls.var(d) else {
        return false;
    };
    !v.spec.is_constexpr()
        && !v.spec.is_constinit()
        && matches!(v.spec.storage(), VarStorage::None | VarStorage::Register)
        && v.spec.tls() == TlsKind::None
}

#[derive(Clone, Copy)]
enum Use {
    Bound,
    Argument(ExprId, usize),
    Ambiguous,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HolderMode {
    ConcreteRuntime,
    PatternRuntime,
    ConcreteLambda,
    PatternLambda,
}

#[derive(Clone, Copy)]
enum HolderUse {
    Bound,
    Argument(ExprId, usize),
    Deferred,
    Ambiguous,
}

pub(super) struct HolderIndex {
    mode: HolderMode,
    own_uses: HashMap<ExprId, HolderUse>,
    child_lambdas: Vec<DeclId>,
}

fn is_function_holder_kind(k: D) -> bool {
    matches!(
        k,
        D::Function | D::CXXMethod | D::CXXConstructor | D::CXXDestructor | D::CXXConversion
    )
}

fn normalize_function_holder(ast: &Ast, holder: DeclId) -> Option<DeclId> {
    if !is_function_holder_kind(ast.decls.get(holder).kind()) {
        return None;
    }
    ast.redecls_of(holder).find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()))
}

fn is_disallowed_non_lambda_fn(ast: &Ast, d: DeclId) -> bool {
    ast.redecls_of(d).any(|r| {
        ast.decls.get(r).has(DeclFlags::INVALID)
            || ast.decls.function(r).is_some_and(|f| {
                f.spec.constexpr_kind() != ConstexprKind::None
                    || f.spec.is_immediate()
                    // Defensive: sema does not currently set FnSpec's immediate-escalating bit,
                    // though module image restore preserves it.
                    || f.spec.immediate_escalating()
            })
    })
}

fn classify_holder(session: &RequalSession<'_, '_>, def: DeclId) -> Option<HolderMode> {
    let ast = session.ast;
    let f = ast.decls.function(def)?;
    f.body?;
    let is_own_pattern = matches!(
        f.templ.get(),
        Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
    );

    if let Some(lam_id) = ast.call_op_lambda(def) {
        if ast.decls.get(def).has(DeclFlags::INVALID)
            || f.spec.constexpr_kind() == ConstexprKind::Consteval
            || f.spec.is_immediate()
        {
            return None;
        }
        let closure = ast.decls.get(def).ctx()?;
        // Defensive: lambdas inside a requires-expression are already excluded from
        // `child_lambdas` because neither `inspect` nor `find_lambdas_in_expr` enters
        // `RequiresExpr`.
        if ast
            .decls
            .get(closure)
            .ctx()
            .is_some_and(|c| ast.decls.get(c).kind() == D::RequiresExprBody)
        {
            return None;
        }
        let lexical_op = ast.exprs.lambdas.get(lam_id).call_op?;
        let owner = ast.closure_owner(closure)?;
        let owner_kind = ast.decls.get(owner).kind();
        let owner_is_pattern = if is_function_holder_kind(owner_kind) {
            let owner_def = normalize_function_holder(ast, owner)?;
            let owner_mode = ensure_holder_index(session, owner_def)?;
            let found = {
                let map = session.landing.per_holder.borrow();
                map.get(&owner_def)
                    .is_some_and(|idx| idx.child_lambdas.contains(&ast.first(lexical_op)))
            };
            if !found {
                return None;
            }
            matches!(owner_mode, HolderMode::PatternRuntime | HolderMode::PatternLambda)
        } else if owner_kind == D::Var {
            let v = ast.decls.var(owner)?;
            if v.spec.is_constexpr() || ast.decls.get(owner).has(DeclFlags::INVALID) {
                return None;
            }
            if !matches!(
                ast.decls.get(owner).ctx().map(|c| ast.decls.get(c).kind()),
                Some(D::TranslationUnit | D::Namespace | D::LinkageSpec | D::Export)
            ) {
                return None;
            }
            false
        } else {
            return None;
        };
        let is_pattern = is_own_pattern || owner_is_pattern;
        return Some(if is_pattern {
            HolderMode::PatternLambda
        } else {
            HolderMode::ConcreteLambda
        });
    }

    if is_disallowed_non_lambda_fn(ast, def) {
        return None;
    }
    let mut is_pattern = is_own_pattern;
    let mut ctx = ast.decls.get(def).ctx();
    while let Some(c) = ctx {
        match ast.decls.get(c).kind() {
            D::TranslationUnit => {
                return Some(if is_pattern {
                    HolderMode::PatternRuntime
                } else {
                    HolderMode::ConcreteRuntime
                });
            }
            D::Namespace | D::LinkageSpec | D::Export => {}
            D::CXXRecord
            | D::ClassTemplateSpecialization
            | D::ClassTemplatePartialSpecialization => {
                let r = ast.decls.record(c)?;
                if r.lambda.is_some() {
                    return None;
                }
                if ast.decls.get(c).kind() == D::ClassTemplatePartialSpecialization
                    || matches!(
                        r.templ.get(),
                        Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                    )
                {
                    is_pattern = true;
                }
            }
            _ => return None,
        }
        ctx = ast.decls.get(c).ctx();
    }
    None
}

fn ensure_holder_index(session: &RequalSession<'_, '_>, def: DeclId) -> Option<HolderMode> {
    if let Some(existing) = session.landing.per_holder.borrow().get(&def) {
        return Some(existing.mode);
    }
    let mode = classify_holder(session, def)?;
    let built = build_holder_index(session.ast, def, mode);
    session.landing.per_holder.borrow_mut().insert(def, built);
    Some(mode)
}

fn evaluate_holder_use(
    session: &RequalSession<'_, '_>,
    mode: HolderMode,
    own: Option<HolderUse>,
) -> StringizedKind {
    match own {
        Some(HolderUse::Bound) => StringizedKind::LengthObserved,
        Some(HolderUse::Deferred) => {
            if matches!(mode, HolderMode::PatternRuntime | HolderMode::PatternLambda) {
                StringizedKind::Deferred
            } else {
                StringizedKind::Unknown
            }
        }
        Some(HolderUse::Argument(call, i)) => {
            if matches!(mode, HolderMode::ConcreteLambda | HolderMode::PatternLambda) {
                StringizedKind::Unknown
            } else {
                classify_argument(session, call, i)
            }
        }
        Some(HolderUse::Ambiguous) | None => StringizedKind::Unknown,
    }
}

fn collect_holder_hits(
    session: &RequalSession<'_, '_>,
    def: DeclId,
    literal: ExprId,
    visited: &mut HashSet<DeclId>,
    hits: &mut Vec<StringizedKind>,
) {
    if !visited.insert(def) {
        return;
    }
    let Some(mode) = ensure_holder_index(session, def) else {
        return;
    };
    let (own, children) = {
        let map = session.landing.per_holder.borrow();
        let idx = &map[&def];
        (idx.own_uses.get(&literal).copied(), idx.child_lambdas.clone())
    };
    if own.is_some() {
        hits.push(evaluate_holder_use(session, mode, own));
    }
    for child in children {
        if let Some(child_def) = normalize_function_holder(session.ast, child) {
            collect_holder_hits(session, child_def, literal, visited, hits);
        }
    }
}

struct HolderWalker<'a> {
    ast: &'a Ast,
    in_pattern: bool,
    own_uses: HashMap<ExprId, HolderUse>,
    classified_pairs: HashSet<(ExprId, ExprId)>,
    classified_nodes: HashSet<ExprId>,
    work: Vec<ExprId>,
    lambda_roots: Vec<ExprId>,
    child_lambdas: Vec<DeclId>,
    seen_lambdas: HashSet<DeclId>,
}

impl<'a> HolderWalker<'a> {
    fn new(ast: &'a Ast, in_pattern: bool) -> Self {
        Self {
            ast,
            in_pattern,
            own_uses: HashMap::new(),
            classified_pairs: HashSet::new(),
            classified_nodes: HashSet::new(),
            work: Vec::new(),
            lambda_roots: Vec::new(),
            child_lambdas: Vec::new(),
            seen_lambdas: HashSet::new(),
        }
    }

    fn record_resolved_args(&mut self, call: ExprId, args: ListId) {
        for (i, a) in self.ast.lists.iter::<ExprId>(args).enumerate() {
            if let Some(lit) = decayed_literal(self.ast, a) {
                record_holder_use(&mut self.own_uses, lit, HolderUse::Argument(call, i));
                self.classified_pairs.insert((call, lit));
                self.classified_nodes.insert(call);
            } else if let Some(lit) = literal(self.ast, a) {
                record_holder_use(&mut self.own_uses, lit, HolderUse::Bound);
            }
        }
    }

    fn record_deferred_args(&mut self, call: ExprId, args: ListId) {
        for a in self.ast.lists.iter::<ExprId>(args) {
            if let Some(lit) = ordinary_literal(self.ast, a) {
                record_holder_use(&mut self.own_uses, lit, HolderUse::Deferred);
                self.classified_pairs.insert((call, lit));
                self.classified_nodes.insert(call);
            }
        }
    }

    fn inspect(&mut self, e: ExprId) {
        let ast = self.ast;
        let x = &ast.exprs;
        let explicit = x.get(e).kind() == E::CXXFunctionalCastExpr
            && x.get(x.operand(e)).kind() == E::CXXConstructExpr
            && !x.construct_info(x.operand(e)).list
            && !x.construct_info(x.operand(e)).std_init_list;
        let e = if explicit { x.operand(e) } else { e };
        match x.get(e).kind() {
            E::LambdaExpr => {
                push_lambda_call_op(
                    ast,
                    e,
                    &mut self.lambda_roots,
                    &mut self.child_lambdas,
                    &mut self.seen_lambdas,
                );
                return;
            }
            E::CallExpr if self.in_pattern && is_deferred_call(ast, e) => {
                self.record_deferred_args(e, x.call_args(e));
            }
            E::CallExpr if direct_function(ast, e).is_some() => {
                self.record_resolved_args(e, x.call_args(e));
            }
            E::CallExpr if is_lambda_callee(ast, e) => {
                self.lambda_roots.push(x.callee(e));
                return;
            }
            E::CXXMemberCallExpr => {
                for a in ast.lists.iter::<ExprId>(x.call_args(e)) {
                    if decayed_literal(ast, a).is_none()
                        && let Some(lit) = literal(ast, a)
                    {
                        record_holder_use(&mut self.own_uses, lit, HolderUse::Bound);
                    }
                }
            }
            E::CXXOperatorCallExpr => self.record_resolved_args(e, x.call_args(e)),
            E::CXXConstructExpr if explicit => self.record_resolved_args(e, x.construct_args(e)),
            E::CXXTemporaryObjectExpr
                if !x.construct_info(e).list && !x.construct_info(e).std_init_list =>
            {
                self.record_resolved_args(e, x.construct_args(e));
            }
            E::CXXUnresolvedConstructExpr if self.in_pattern && x.get(e).aux() == 0 => {
                self.record_deferred_args(e, ListId::new(x.get(e).a()));
            }
            E::BinaryOperator if self.in_pattern && x.binary_op(e) == BinaryOp::Shl => {
                let [lhs, rhs] = x.operands(e);
                if x.get(lhs).is_type_dependent()
                    && x.get(rhs).kind() == E::StringLiteral
                    && x.string_kind(rhs) == StringKind::Ordinary
                {
                    record_holder_use(&mut self.own_uses, rhs, HolderUse::Deferred);
                    self.classified_pairs.insert((e, rhs));
                    self.classified_nodes.insert(e);
                }
            }
            E::UnaryExprOrTypeTraitExpr if x.trait_kind(e) == TraitKind::SizeOf => {
                if let Some(child) = x.first_child(e, &ast.lists)
                    && let Some(lit) = literal(ast, child)
                {
                    record_holder_use(&mut self.own_uses, lit, HolderUse::Bound);
                }
                return;
            }
            E::ParenExpr
            | E::ImplicitCastExpr
            | E::ExprWithCleanups
            | E::CXXBindTemporaryExpr
            | E::MaterializeTemporaryExpr
            | E::UnaryOperator
            | E::BinaryOperator
            | E::ConditionalOperator
            | E::CStyleCastExpr
            | E::CXXStaticCastExpr
            | E::CXXFunctionalCastExpr
            | E::MemberExpr => {}
            E::CXXDependentScopeMemberExpr if self.in_pattern => {}
            _ => return,
        }
        x.children_into(e, &ast.lists, &mut self.work);
    }
}

fn is_stripped_literal_wrapper(ast: &Ast, e: ExprId) -> bool {
    match ast.exprs.get(e).kind() {
        E::ParenExpr => true,
        E::ImplicitCastExpr => matches!(
            ast.exprs.cast_kind(e),
            CastKind::ArrayToPointerDecay | CastKind::NoOp | CastKind::BitCast
        ),
        _ => false,
    }
}

/// Exhaustive path-coverage check over a function-like body (WP-5527).
///
/// Carries `(outside_eval, cover)` along every path in the direct body (never
/// entering nested `LambdaExpr` bodies or `CXXDefaultArgExpr` /
/// `CXXDefaultInitExpr` defaults):
/// - `outside_eval` is sticky (`true` at every statement position skipped by
///   `statements_for_holder`, unevaluated operands, lambda capture
///   initializers, `StmtExpr`, and non-body roots attached to expressions).
/// - `cover` is `Some(N)` for the last classifying node `N` on the path,
///   preserved only through [`is_stripped_literal_wrapper`] (the forms
///   `literal()` and `decayed_literal()` strip) and reset to `None` everywhere
///   else.
///
/// The visited set is keyed by the full state `(node, outside_eval, cover)`, so
/// shared AST nodes (such as a non-dependent `ParenExpr` or `CallExpr` shared
/// across pack elements) are visited once per distinct state with neither path
/// explosion nor undercounting. Calls `on_uncovered(lit)` for every path
/// reaching a `StringLiteral` without `!outside_eval && cover == Some(N)` with
/// `(N, lit) in classified_pairs`.
#[allow(
    clippy::too_many_lines,
    reason = "exhaustive path-coverage walk over StmtKind and ExprKind"
)]
fn check_body_coverage(
    ast: &Ast,
    body: StmtId,
    classified_pairs: &HashSet<(ExprId, ExprId)>,
    classified_nodes: &HashSet<ExprId>,
    mut on_uncovered: impl FnMut(ExprId),
) {
    let mut stmt_stack: Vec<(StmtId, bool)> = vec![(body, false)];
    let mut expr_stack: Vec<(ExprId, bool, Option<ExprId>)> = Vec::new();
    let mut seen_stmts: HashSet<(StmtId, bool)> = HashSet::new();
    let mut seen_exprs: HashSet<(ExprId, bool, Option<ExprId>)> = HashSet::new();
    let mut kids: Vec<ExprId> = Vec::new();
    let mut written: Vec<ExprId> = Vec::new();

    let stmts = &ast.stmts;
    let lists = &ast.lists;

    while !stmt_stack.is_empty() || !expr_stack.is_empty() {
        while let Some((s, outside_eval)) = stmt_stack.pop() {
            if !seen_stmts.insert((s, outside_eval)) {
                continue;
            }
            match stmts.get(s).kind() {
                S::CompoundStmt => {
                    for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                        stmt_stack.push((c, outside_eval));
                    }
                }
                S::ExprStmt => expr_stack.push((stmts.expr_stmt_expr(s), outside_eval, None)),
                S::ReturnStmt => {
                    if let Some(e) = stmts.return_value(s) {
                        expr_stack.push((e, outside_eval, None));
                    }
                }
                S::IfStmt => {
                    let i = *stmts.if_data(s);
                    let branch_outside = outside_eval || stmts.if_kind(s) != IfKind::Ordinary;
                    if let Some(st) = i.init {
                        stmt_stack.push((st, branch_outside));
                    }
                    // Defence in depth: walkers never enter non-R1 initializers, and
                    // `is_r1_local_var` is fixed per VarDecl, so no program's answer
                    // depends on this outside-eval mark today; one representative mark
                    // per group is pinned by hand-built AST unit test.
                    if let Some(cv) = i.cond_var
                        && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                    {
                        expr_stack.push((init, branch_outside || !is_r1_local_var(ast, cv), None));
                    }
                    if let Some(e) = i.cond {
                        expr_stack.push((e, branch_outside, None));
                    }
                    if let Some(st) = i.then {
                        stmt_stack.push((st, branch_outside));
                    }
                    if let Some(st) = i.els {
                        stmt_stack.push((st, branch_outside));
                    }
                }
                S::SwitchStmt => {
                    let w = *stmts.switch_data(s);
                    if let Some(st) = w.init {
                        stmt_stack.push((st, outside_eval));
                    }
                    if let Some(cv) = w.cond_var
                        && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                    {
                        expr_stack.push((init, outside_eval || !is_r1_local_var(ast, cv), None));
                    }
                    expr_stack.push((w.cond, outside_eval, None));
                    stmt_stack.push((w.body, outside_eval));
                }
                // Defence in depth: `statements_for_holder` and `statements` never enter
                // case labels, labels, attributed/range-for/expansion/try/asm/coroutine
                // statements, and each position is fixed by syntax, so no program's answer
                // depends on these outside-eval marks today; one representative mark per
                // group is pinned by hand-built AST unit test.
                S::CaseStmt => {
                    let c = *stmts.case_data(s);
                    expr_stack.push((c.lhs, true, None));
                    if let Some(e) = c.rhs {
                        expr_stack.push((e, true, None));
                    }
                    stmt_stack.push((c.sub, outside_eval));
                }
                S::DefaultStmt => stmt_stack.push((stmts.default_sub(s), outside_eval)),
                S::LabelStmt => stmt_stack.push((stmts.sub_stmt(s), true)),
                S::AttributedStmt => {
                    written.clear();
                    for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                        ast.attr_written_exprs(a, &mut written);
                    }
                    for &e in &written {
                        expr_stack.push((e, true, None));
                    }
                    stmt_stack.push((stmts.sub_stmt(s), true));
                }
                S::WhileStmt | S::ForStmt | S::DoStmt => {
                    let l = *stmts.loop_data(s);
                    if let Some(st) = l.init {
                        stmt_stack.push((st, outside_eval));
                    }
                    if let Some(cv) = l.cond_var
                        && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                    {
                        expr_stack.push((init, outside_eval || !is_r1_local_var(ast, cv), None));
                    }
                    if let Some(e) = l.cond {
                        expr_stack.push((e, outside_eval, None));
                    }
                    if let Some(e) = l.inc {
                        expr_stack.push((e, outside_eval, None));
                    }
                    if let Some(st) = l.body {
                        stmt_stack.push((st, outside_eval));
                    }
                }
                S::DeclStmt => {
                    for decl in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                        if let Some(init) = ast.decls.var(decl).and_then(|v| v.init) {
                            expr_stack.push((
                                init,
                                outside_eval || !is_r1_local_var(ast, decl),
                                None,
                            ));
                        }
                    }
                }
                S::CXXForRangeStmt => {
                    let r = *stmts.range_for_data(s);
                    if let Some(st) = r.init {
                        stmt_stack.push((st, true));
                    }
                    if let Some(e) = r.cond {
                        expr_stack.push((e, true, None));
                    }
                    if let Some(e) = r.inc {
                        expr_stack.push((e, true, None));
                    }
                    stmt_stack.push((r.body, true));
                }
                S::CXXExpansionStmt => {
                    let x = *stmts.expansion_data(s);
                    if let Some(st) = x.init {
                        stmt_stack.push((st, true));
                    }
                    for e in lists.iter::<ExprId>(x.exprs) {
                        expr_stack.push((e, true, None));
                    }
                    if let Some(e) = x.range_init {
                        expr_stack.push((e, true, None));
                    }
                    stmt_stack.push((x.body, true));
                    for st in lists.iter::<StmtId>(x.prelude) {
                        stmt_stack.push((st, true));
                    }
                    for st in lists.iter::<StmtId>(x.expansions) {
                        stmt_stack.push((st, true));
                    }
                }
                S::IndirectGotoStmt => {
                    expr_stack.push((stmts.indirect_goto_target(s), true, None));
                }
                S::ContractAssertStmt => expr_stack.push((stmts.contract_cond(s), true, None)),
                S::CoreturnStmt => {
                    if let Some(e) = stmts.coreturn_operand(s) {
                        expr_stack.push((e, true, None));
                    }
                    if let Some(e) = stmts.coreturn_promise_call(s) {
                        expr_stack.push((e, true, None));
                    }
                }
                S::CoroutineBodyStmt => {
                    let c = *stmts.coroutine_body(s);
                    stmt_stack.push((c.body, true));
                    stmt_stack.push((c.promise_stmt, true));
                    expr_stack.push((c.init_suspend, true, None));
                    expr_stack.push((c.final_suspend, true, None));
                    if let Some(st) = c.on_exception {
                        stmt_stack.push((st, true));
                    }
                    if let Some(st) = c.on_fallthrough {
                        stmt_stack.push((st, true));
                    }
                    expr_stack.push((c.allocate, true, None));
                    expr_stack.push((c.deallocate, true, None));
                    expr_stack.push((c.return_value, true, None));
                    if let Some(st) = c.return_stmt {
                        stmt_stack.push((st, true));
                    }
                    if let Some(st) = c.return_on_alloc_failure {
                        stmt_stack.push((st, true));
                    }
                    for m in lists.iter::<StmtId>(c.param_moves) {
                        stmt_stack.push((m, true));
                    }
                }
                S::GCCAsmStmt => {
                    for op in stmts.asm_operands(s) {
                        expr_stack.push((op.expr, true, None));
                    }
                }
                S::CXXTryStmt => {
                    stmt_stack.push((stmts.try_block(s), true));
                    for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                        stmt_stack.push((h, true));
                    }
                }
                S::CXXCatchStmt => stmt_stack.push((stmts.catch_block(s), true)),
                S::NullStmt | S::BreakStmt | S::ContinueStmt | S::GotoStmt => {}
            }
        }

        while let Some((e, outside_eval, cover)) = expr_stack.pop() {
            if !seen_exprs.insert((e, outside_eval, cover)) {
                continue;
            }
            let n = *ast.exprs.get(e);
            if n.kind() == E::StringLiteral {
                let covered = !outside_eval
                    && cover.is_some_and(|node| classified_pairs.contains(&(node, e)));
                if !covered {
                    on_uncovered(e);
                }
                continue;
            }
            written.clear();
            holders::push_expr_type_non_body_roots(ast, e, &mut written);
            for &we in &written {
                expr_stack.push((we, true, None));
            }
            match n.kind() {
                E::CXXDefaultArgExpr | E::CXXDefaultInitExpr => continue,
                // Defence in depth: `inspect` and `HolderWalker::inspect` never enter
                // lambda bodies or unevaluated expression operands, and each position is
                // fixed by syntax, so no program's answer depends on these outside-eval
                // marks today; one representative mark per group is pinned by hand-built
                // AST unit test.
                E::LambdaExpr
                | E::CXXNoexceptExpr
                | E::CXXTypeidExpr
                | E::UnaryExprOrTypeTraitExpr => {
                    kids.clear();
                    ast.exprs.children_into(e, lists, &mut kids);
                    for &k in &kids {
                        expr_stack.push((k, true, None));
                    }
                    continue;
                }
                E::RequiresExpr => {
                    if let Some(rd) = ast.requires_of(e) {
                        for &req in ast.templates.requirements(rd) {
                            match req {
                                Requirement::Simple(x) | Requirement::Nested(x) => {
                                    expr_stack.push((x, true, None));
                                }
                                Requirement::Type(t, _) => {
                                    written.clear();
                                    ast.types.written_exprs(t, &mut written);
                                    for &we in &written {
                                        expr_stack.push((we, true, None));
                                    }
                                }
                                Requirement::Compound { expr, constraint, .. } => {
                                    expr_stack.push((expr, true, None));
                                    if let Some(c) = constraint {
                                        expr_stack.push((c, true, None));
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                E::StmtExpr => {
                    stmt_stack.push((ast.exprs.stmt_expr_body(e), true));
                }
                E::PackIndexingExpr => {
                    if let Some(a) = ExprId::from_raw(n.a()) {
                        expr_stack.push((a, true, None));
                    }
                    if let Some(b) = ExprId::from_raw(n.b()) {
                        expr_stack.push((b, true, None));
                    }
                }
                E::OpaqueValueExpr => {
                    if let Some(src) = ast.exprs.opaque_source(e) {
                        expr_stack.push((src, outside_eval, None));
                    }
                }
                E::CXXRewrittenBinaryOperator => {
                    let (_, w) = ast.exprs.rewritten_written(e);
                    for item in lists.iter::<ExprId>(w) {
                        expr_stack.push((item, outside_eval, None));
                    }
                }
                E::CoawaitExpr | E::CoyieldExpr => {
                    for item in lists.iter::<ExprId>(ListId::new(n.a())) {
                        expr_stack.push((item, true, None));
                    }
                }
                E::InitListExpr => {
                    if let Some(syn) = ast.exprs.syntactic_list(e) {
                        expr_stack.push((syn, outside_eval, None));
                    }
                }
                E::ArrayTypeTraitExpr => {
                    if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                        && let Some(dim) = extra.dim
                    {
                        expr_stack.push((dim, true, None));
                    }
                }
                E::GenericSelectionExpr => {
                    for assoc in ast.exprs.generic_assocs(e, lists) {
                        expr_stack.push((assoc.expr, true, None));
                    }
                }
                _ => {}
            }
            if let Some((_, comps)) = ast.exprs.offsetof_pattern(e) {
                for comp in comps {
                    if let OffsetofComponent::Index { index, .. } = *comp {
                        expr_stack.push((index, true, None));
                    }
                }
            }
            if let Some(steps) = ast.exprs.offsetof_layout(e) {
                for step in steps {
                    if let OffsetofStep::Index { index, .. } = *step {
                        expr_stack.push((index, true, None));
                    }
                }
            }
            if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
                expr_stack.push((orig, true, None));
            }
            if let Some(&w) = ast.templates.pack_index_written.get(e) {
                expr_stack.push((w, true, None));
            }
            let child_cover = if classified_nodes.contains(&e) {
                Some(e)
            } else if is_stripped_literal_wrapper(ast, e) {
                cover
            } else {
                None
            };
            kids.clear();
            ast.exprs.children_into(e, lists, &mut kids);
            for &k in &kids {
                expr_stack.push((k, outside_eval, child_cover));
            }
        }
    }
}

fn build_holder_index(ast: &Ast, def: DeclId, mode: HolderMode) -> HolderIndex {
    let body = ast.decls.function(def).and_then(|f| f.body).expect("holder has body");
    let in_pattern = matches!(mode, HolderMode::PatternRuntime | HolderMode::PatternLambda);
    let mut w = HolderWalker::new(ast, in_pattern);
    statements_for_holder(ast, body, &mut w.work, &mut w.lambda_roots);

    let mut visited = HashSet::new();
    while let Some(e) = w.work.pop() {
        if visited.insert(e) {
            w.inspect(e);
        }
    }
    if w.own_uses.values().any(|u| matches!(u, HolderUse::Argument(..) | HolderUse::Deferred)) {
        check_body_coverage(ast, body, &w.classified_pairs, &w.classified_nodes, |lit| {
            if let Some(u) = w.own_uses.get_mut(&lit)
                && !matches!(*u, HolderUse::Bound)
            {
                *u = HolderUse::Ambiguous;
            }
        });
    }
    let mut seen_lam_exprs = HashSet::new();
    while let Some(e) = w.lambda_roots.pop() {
        if seen_lam_exprs.insert(e) {
            find_lambdas_in_expr(
                ast,
                e,
                &mut w.lambda_roots,
                &mut w.child_lambdas,
                &mut w.seen_lambdas,
            );
        }
    }
    HolderIndex { mode, own_uses: w.own_uses, child_lambdas: w.child_lambdas }
}

fn record_holder_use(uses: &mut HashMap<ExprId, HolderUse>, lit: ExprId, u: HolderUse) {
    uses.entry(lit)
        .and_modify(|prev| {
            *prev = if matches!(*prev, HolderUse::Bound) || matches!(u, HolderUse::Bound) {
                HolderUse::Bound
            } else {
                HolderUse::Ambiguous
            };
        })
        .or_insert(u);
}

fn statements_for_holder(
    ast: &Ast,
    body: StmtId,
    roots: &mut Vec<ExprId>,
    lambda_roots: &mut Vec<ExprId>,
) {
    let mut stack = vec![body];
    let stmts = &ast.stmts;
    while let Some(s) = stack.pop() {
        match stmts.get(s).kind() {
            S::CompoundStmt => stack.extend(ast.lists.iter::<StmtId>(stmts.compound_body(s))),
            S::ExprStmt => roots.push(stmts.expr_stmt_expr(s)),
            S::ReturnStmt => roots.extend(stmts.return_value(s)),
            S::IfStmt if stmts.if_kind(s) == IfKind::Ordinary => {
                let x = stmts.if_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && let Some(v) = ast.decls.var(cv)
                    && let Some(init) = v.init
                {
                    if is_r1_local_var(ast, cv) {
                        roots.push(init);
                    }
                    if !v.spec.is_constexpr() {
                        lambda_roots.push(init);
                    }
                }
                roots.extend(x.cond);
                stack.extend(x.then);
                stack.extend(x.els);
            }
            S::SwitchStmt => {
                let x = stmts.switch_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && let Some(v) = ast.decls.var(cv)
                    && let Some(init) = v.init
                {
                    if is_r1_local_var(ast, cv) {
                        roots.push(init);
                    }
                    if !v.spec.is_constexpr() {
                        lambda_roots.push(init);
                    }
                }
                roots.push(x.cond);
                stack.push(x.body);
            }
            S::CaseStmt => stack.push(stmts.case_data(s).sub),
            S::DefaultStmt => stack.push(stmts.default_sub(s)),
            S::WhileStmt | S::ForStmt | S::DoStmt => {
                let x = stmts.loop_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && let Some(v) = ast.decls.var(cv)
                    && let Some(init) = v.init
                {
                    if is_r1_local_var(ast, cv) {
                        roots.push(init);
                    }
                    if !v.spec.is_constexpr() {
                        lambda_roots.push(init);
                    }
                }
                roots.extend(x.cond);
                roots.extend(x.inc);
                stack.extend(x.body);
            }
            // Range-for statements never supply R1 `roots`, but a C++20
            // range-for init-statement's non-constexpr locals (and expression
            // init-statement) feed `lambda_roots` so constructor-wrapped
            // lambdas there match their `DeclStmt` twins.
            S::CXXForRangeStmt => {
                if let Some(init_stmt) = stmts.range_for_data(s).init {
                    match stmts.get(init_stmt).kind() {
                        S::DeclStmt => {
                            for d in ast.lists.iter::<DeclId>(stmts.decl_stmt_decls(init_stmt)) {
                                if let Some(v) = ast.decls.var(d)
                                    && !v.spec.is_constexpr()
                                    && let Some(init) = v.init
                                {
                                    lambda_roots.push(init);
                                }
                            }
                        }
                        S::ExprStmt => lambda_roots.push(stmts.expr_stmt_expr(init_stmt)),
                        _ => {}
                    }
                }
            }
            // WP-5520 R1: eligible automatic local initializers enter `roots`
            // (so only a literal inside a proven call or bound observer is
            // classified; `const char* p = #x`, `T v(#x)`, `auto& r = #x`,
            // `char a[] = #x`, and structured bindings stay excluded). Every
            // non-constexpr local (including R1 locals) also feeds
            // `lambda_roots` so a lambda wrapped in a constructor or list
            // initializer (`Fn g = [&]{...};`) stays a discovered child lambda.
            S::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    if let Some(v) = ast.decls.var(d)
                        && let Some(init) = v.init
                    {
                        if is_r1_local_var(ast, d) {
                            roots.push(init);
                        }
                        if !v.spec.is_constexpr() {
                            lambda_roots.push(init);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn push_lambda_call_op(
    ast: &Ast,
    e: ExprId,
    lambda_roots: &mut Vec<ExprId>,
    child_lambdas: &mut Vec<DeclId>,
    seen_lambdas: &mut HashSet<DeclId>,
) {
    let lam = ast.exprs.lambdas.get(LambdaId::new(ast.exprs.get(e).a()));
    if let Some(op) = lam.call_op {
        let first = ast.first(op);
        if seen_lambdas.insert(first) {
            child_lambdas.push(first);
        }
    }
    if let Some(inits) = lam.inits {
        lambda_roots.extend(ast.lists.iter::<ExprId>(inits));
    }
}

fn is_builtin_call(ast: &Ast, call: ExprId) -> bool {
    let x = &ast.exprs;
    let mut c = x.callee(call);
    while matches!(x.get(c).kind(), E::ParenExpr | E::ImplicitCastExpr) {
        c = x.operand(c);
    }
    if x.get(c).kind() == E::DeclRefExpr {
        let d = x.decl(c);
        return ast.decls.builtin_id(d).is_some() || ast.builtin_alias(d).is_some();
    }
    false
}

fn is_lambda_callee(ast: &Ast, call: ExprId) -> bool {
    let x = &ast.exprs;
    let mut c = x.callee(call);
    while x.get(c).kind() == E::ParenExpr {
        c = x.operand(c);
    }
    x.get(c).kind() == E::LambdaExpr
}

fn find_lambdas_in_expr(
    ast: &Ast,
    e: ExprId,
    work: &mut Vec<ExprId>,
    child_lambdas: &mut Vec<DeclId>,
    seen_lambdas: &mut HashSet<DeclId>,
) {
    let x = &ast.exprs;
    match x.get(e).kind() {
        E::LambdaExpr => {
            push_lambda_call_op(ast, e, work, child_lambdas, seen_lambdas);
        }
        E::CallExpr if is_builtin_call(ast, e) => {}
        // Only descend through evaluated expression forms, never unevaluated
        // operands, requirements, default args/inits, or constant expressions.
        E::ParenExpr
        | E::ImplicitCastExpr
        | E::ExprWithCleanups
        | E::CXXBindTemporaryExpr
        | E::MaterializeTemporaryExpr
        | E::UnaryOperator
        | E::BinaryOperator
        | E::ConditionalOperator
        | E::CStyleCastExpr
        | E::CXXStaticCastExpr
        | E::CXXFunctionalCastExpr
        | E::CallExpr
        | E::CXXOperatorCallExpr
        | E::CXXMemberCallExpr
        | E::CXXConstructExpr
        | E::CXXTemporaryObjectExpr
        | E::CXXUnresolvedConstructExpr
        | E::MemberExpr
        | E::CXXDependentScopeMemberExpr
        | E::InitListExpr => {
            x.children_into(e, &ast.lists, work);
        }
        _ => {}
    }
}

fn ordinary_literal(ast: &Ast, e: ExprId) -> Option<ExprId> {
    let lit = literal(ast, e)?;
    (ast.exprs.string_kind(lit) == StringKind::Ordinary).then_some(lit)
}

fn is_deferred_call(ast: &Ast, call: ExprId) -> bool {
    let x = &ast.exprs;
    let mut c = x.callee(call);
    while x.get(c).kind() == E::ParenExpr {
        c = x.operand(c);
    }
    let cn = x.get(c);
    if cn.kind() == E::LambdaExpr {
        return false;
    }
    if cn.kind() == E::DeclRefExpr {
        let d = x.decl(c);
        if ast.decls.builtin_id(d).is_some() || ast.builtin_alias(d).is_some() {
            return false;
        }
    }
    if x.get(call).is_type_dependent() || cn.is_type_dependent() {
        return true;
    }
    if matches!(
        cn.kind(),
        E::UnresolvedLookupExpr | E::DependentScopeDeclRefExpr | E::CXXDependentScopeMemberExpr
    ) {
        return true;
    }
    // Defensive: sema already builds calls with a type-dependent argument as
    // `QualType::DEPENDENT`, so `is_type_dependent()` above already holds today.
    ast.lists.iter::<ExprId>(x.call_args(call)).any(|a| x.get(a).is_type_dependent())
}

pub(super) struct Index {
    sites: HashMap<Loc, Option<Use>>,
}

impl Index {
    fn new(ast: &Ast) -> Self {
        let mut uses = HashMap::new();
        let mut work = Vec::new();
        let mut body_uses = HashMap::new();
        let mut classified_pairs = HashSet::new();
        let mut classified_nodes = HashSet::new();
        let mut visited = HashSet::new();
        // constexpr_kind also excludes consteval. Escalating templates
        // and lambdas are outside the ordinary-function walk.
        for d in ast.decls.ids() {
            let Some(f) = ast.decls.function(d) else { continue };
            if let Some(body) = f.body
                && f.spec.constexpr_kind() == ConstexprKind::None
                && f.templ.is_none()
                && ordinary_context(ast, d)
            {
                work.clear();
                body_uses.clear();
                classified_pairs.clear();
                classified_nodes.clear();
                visited.clear();
                statements(ast, body, &mut work);
                while let Some(e) = work.pop() {
                    if visited.insert(e) {
                        inspect(
                            ast,
                            e,
                            &mut body_uses,
                            &mut classified_pairs,
                            &mut classified_nodes,
                            &mut work,
                        );
                    }
                }
                if body_uses.values().any(|u| matches!(u, Use::Argument(..))) {
                    check_body_coverage(ast, body, &classified_pairs, &classified_nodes, |lit| {
                        if let Some(u) = body_uses.get_mut(&lit)
                            && !matches!(*u, Use::Bound)
                        {
                            *u = Use::Ambiguous;
                        }
                    });
                }
                for (lit, u) in body_uses.drain() {
                    record_ordinary_use(&mut uses, lit, u);
                }
            }
        }

        // Require a unique AST literal at a delivered location. In particular
        // never credit one instantiation on behalf of a template pattern.
        let mut index = Self { sites: HashMap::new() };
        for idx in 1..=ast.exprs.len() {
            let Ok(raw) = u32::try_from(idx) else { break };
            let lit = ExprId::new(raw);
            if ast.exprs.get(lit).kind() == E::StringLiteral {
                for loc in ast.string_token_locs(lit).filter(|l| !l.is_file()) {
                    index.record(loc, uses.get(&lit).copied());
                }
            }
        }
        index
    }

    fn record(&mut self, loc: Loc, site: Option<Use>) {
        self.sites.entry(loc).and_modify(|v| *v = None).or_insert(site);
    }
}

fn record_ordinary_use(uses: &mut HashMap<ExprId, Use>, lit: ExprId, u: Use) {
    uses.entry(lit)
        .and_modify(|prev| {
            *prev = if matches!(*prev, Use::Bound) || matches!(u, Use::Bound) {
                Use::Bound
            } else {
                Use::Ambiguous
            };
        })
        .or_insert(u);
}

// Exclude lambda bodies, local classes, and template contexts, including
// a nested member whose own function has no template link.
fn ordinary_context(ast: &Ast, d: DeclId) -> bool {
    let mut ctx = ast.decls.get(d).ctx();
    while let Some(c) = ctx {
        match ast.decls.get(c).kind() {
            D::TranslationUnit => return true,
            D::Namespace | D::LinkageSpec | D::Export => {}
            D::CXXRecord
                if ast.decls.record(c).is_some_and(|r| r.lambda.is_none() && r.templ.is_none()) => {
            }
            _ => return false,
        }
        ctx = ast.decls.get(c).ctx();
    }
    false
}

fn statements(ast: &Ast, body: StmtId, roots: &mut Vec<ExprId>) {
    let mut stack = vec![body];
    let stmts = &ast.stmts;
    while let Some(s) = stack.pop() {
        match stmts.get(s).kind() {
            S::CompoundStmt => stack.extend(ast.lists.iter::<StmtId>(stmts.compound_body(s))),
            S::ExprStmt => roots.push(stmts.expr_stmt_expr(s)),
            S::ReturnStmt => roots.extend(stmts.return_value(s)),
            S::IfStmt if stmts.if_kind(s) == IfKind::Ordinary => {
                let x = stmts.if_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && is_r1_local_var(ast, cv)
                    && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                {
                    roots.push(init);
                }
                roots.extend(x.cond);
                stack.extend(x.then);
                stack.extend(x.els);
            }
            S::SwitchStmt => {
                let x = stmts.switch_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && is_r1_local_var(ast, cv)
                    && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                {
                    roots.push(init);
                }
                roots.push(x.cond);
                stack.push(x.body);
            }
            S::CaseStmt => stack.push(stmts.case_data(s).sub),
            S::DefaultStmt => stack.push(stmts.default_sub(s)),
            S::WhileStmt | S::ForStmt | S::DoStmt => {
                let x = stmts.loop_data(s);
                stack.extend(x.init);
                if let Some(cv) = x.cond_var
                    && is_r1_local_var(ast, cv)
                    && let Some(init) = ast.decls.var(cv).and_then(|v| v.init)
                {
                    roots.push(init);
                }
                roots.extend(x.cond);
                roots.extend(x.inc);
                stack.extend(x.body);
            }
            S::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    if is_r1_local_var(ast, d)
                        && let Some(init) = ast.decls.var(d).and_then(|v| v.init)
                    {
                        roots.push(init);
                    }
                }
            }
            _ => {}
        }
    }
}

fn inspect(
    ast: &Ast,
    e: ExprId,
    uses: &mut HashMap<ExprId, Use>,
    classified_pairs: &mut HashSet<(ExprId, ExprId)>,
    classified_nodes: &mut HashSet<ExprId>,
    work: &mut Vec<ExprId>,
) {
    let x = &ast.exprs;
    // A written temporary can have a functional cast around its
    // constructor. Do not traverse implicit converting constructors.
    // `std_init_list` is defensive behind `!list` (for `T{#expr}`) and
    // `decayed_literal` (which rejects `InitListExpr` in `T({#expr})`).
    let explicit = x.get(e).kind() == E::CXXFunctionalCastExpr
        && x.get(x.operand(e)).kind() == E::CXXConstructExpr
        && !x.construct_info(x.operand(e)).list
        && !x.construct_info(x.operand(e)).std_init_list;
    let e = if explicit { x.operand(e) } else { e };
    let args = match x.get(e).kind() {
        // A builtin can inspect an unevaluated operand. Require an
        // ordinary function call even on the path to a nested argument.
        E::CallExpr if direct_function(ast, e).is_some() => Some(x.call_args(e)),
        E::CXXOperatorCallExpr => Some(x.call_args(e)),
        E::CXXConstructExpr if explicit => Some(x.construct_args(e)),
        E::CXXTemporaryObjectExpr
            if !x.construct_info(e).list && !x.construct_info(e).std_init_list =>
        {
            Some(x.construct_args(e))
        }
        E::UnaryExprOrTypeTraitExpr if x.trait_kind(e) == TraitKind::SizeOf => {
            if let Some(child) = x.first_child(e, &ast.lists)
                && let Some(lit) = literal(ast, child)
            {
                record_ordinary_use(uses, lit, Use::Bound);
            }
            return;
        }
        // Positive list of evaluated expression edges. In particular, no
        // default arguments, default member initializers, lambda bodies,
        // requirements, constant expressions or unevaluated operands.
        E::ParenExpr
        | E::ImplicitCastExpr
        | E::ExprWithCleanups
        | E::CXXBindTemporaryExpr
        | E::MaterializeTemporaryExpr
        | E::UnaryOperator
        | E::BinaryOperator
        | E::ConditionalOperator
        | E::CStyleCastExpr
        | E::CXXStaticCastExpr
        | E::CXXFunctionalCastExpr
        | E::CXXMemberCallExpr
        | E::MemberExpr => None,
        _ => return,
    };
    if let Some(args) = args {
        for (i, a) in ast.lists.iter::<ExprId>(args).enumerate() {
            if let Some(lit) = decayed_literal(ast, a) {
                record_ordinary_use(uses, lit, Use::Argument(e, i));
                classified_pairs.insert((e, lit));
                classified_nodes.insert(e);
            } else if let Some(lit) = literal(ast, a) {
                // Direct binding of the array without [conv.array].
                record_ordinary_use(uses, lit, Use::Bound);
            }
        }
    }
    x.children_into(e, &ast.lists, work);
}

fn literal(ast: &Ast, mut e: ExprId) -> Option<ExprId> {
    while ast.exprs.get(e).kind() == E::ParenExpr {
        e = ast.exprs.operand(e);
    }
    (ast.exprs.get(e).kind() == E::StringLiteral).then_some(e)
}

fn decayed_literal(ast: &Ast, mut e: ExprId) -> Option<ExprId> {
    let x = &ast.exprs;
    while x.get(e).kind() == E::ImplicitCastExpr {
        match x.cast_kind(e) {
            CastKind::ArrayToPointerDecay => {
                let lit = literal(ast, x.operand(e))?;
                return (x.string_kind(lit) == StringKind::Ordinary).then_some(lit);
            }
            CastKind::NoOp | CastKind::BitCast => e = x.operand(e),
            _ => break,
        }
    }
    None
}

fn direct_function(ast: &Ast, call: ExprId) -> Option<ExprId> {
    let x = &ast.exprs;
    let callee = x.callee(call);
    if x.get(callee).kind() != E::ImplicitCastExpr
        || x.cast_kind(callee) != CastKind::FunctionToPointerDecay
    {
        return None;
    }
    let target = x.operand(callee);
    if x.get(target).kind() != E::DeclRefExpr {
        return None;
    }
    let d = x.decl(target);
    // BuiltinFnToFnPtr normally fails the decay check above. Keep the
    // identity check for aliases that look like ordinary function calls.
    (ast.decls.builtin_id(d).is_none() && ast.builtin_alias(d).is_none()).then_some(target)
}

// [basic.lookup.unqual], [basic.lookup.argdep]. Rather than reconstruct
// overload resolution, require a single free function of this name in
// the whole unit. Even an invisible overload may prevent certification.
fn free_call(ast: &Ast, call: ExprId) -> Option<DeclId> {
    let x = &ast.exprs;
    let target = direct_function(ast, call)?;
    let extra = x.decl_ref_extra(target);
    if extra.is_some_and(|e| e.template_args.is_some() || e.found_decl.is_some()) {
        return None;
    }
    let d = x.decl(target);
    let decl = ast.decls.get(d);
    let name = decl.name();
    if decl.kind() != D::Function
        || name.as_ident().is_none()
        || !ordinary_context(ast, d)
        || ast.decls.lib_builtin(d).is_some() && !ast.decls.function(d)?.spec.is_variadic()
    {
        return None;
    }
    if extra.is_none_or(|e| e.qualifier.is_none())
        && ast.lists.iter::<ExprId>(x.call_args(call)).any(|a| !plain_argument(ast, a))
    {
        return None;
    }
    let first = ast.first(d);
    ast.decls
        .ids()
        .all(|id| {
            let other = ast.decls.get(id);
            other.name() != name
                || match other.kind() {
                    D::Function => ast.first(id) == first,
                    D::UsingShadow | D::FunctionTemplate | D::UnresolvedUsingValue => false,
                    _ => true,
                }
        })
        .then_some(d)
}

fn plain_argument(ast: &Ast, mut a: ExprId) -> bool {
    let x = &ast.exprs;
    while matches!(x.get(a).kind(), E::ImplicitCastExpr | E::ParenExpr) {
        if x.get(a).kind() == E::ImplicitCastExpr
            && x.cast_kind(a) == CastKind::UserDefinedConversion
        {
            return false;
        }
        a = x.operand(a);
    }
    let mut ty = x.get(a).ty();
    while ast.types.is_array(ty) || ast.types.is_pointer(ty) {
        let Some(inner) = ast.types.element(ty).or_else(|| ast.types.pointee(ty)) else {
            return false;
        };
        ty = inner;
    }
    // Walked bodies are non-template ordinary functions, so no dependent types appear.
    ast.types.builtin(ty).is_some()
}

// [over.match.ctor]. A direct temporary only. An implicit conversion of
// an argument into a class would leave the enclosing call unproved.
fn constructor(session: &RequalSession<'_, '_>, call: ExprId) -> Option<DeclId> {
    let ast = session.ast;
    let d = ast.exprs.constructor(call);
    let owner = ast.definition(ast.decls.get(d).ctx()?)?;
    if !ordinary_context(ast, d) || ast.decls.get(d).has(DeclFlags::IMPLICIT) {
        return None;
    }
    let ok = ast.members(owner).all(|m| {
        let decl = ast.decls.get(m);
        match decl.kind() {
            D::CXXConstructor => decl.has(DeclFlags::IMPLICIT) || ast.first(m) == ast.first(d),
            D::ConstructorUsingShadow | D::FunctionTemplate
                if decl.name() == ast.decls.get(d).name() =>
            {
                false
            }
            _ => true,
        }
    });
    (ok && !friends::index(session).refuses(ast, owner, ast.decls.get(d).name())).then_some(d)
}

fn parameter(ast: &Ast, d: DeclId, i: usize, free: bool) -> bool {
    use kiln_ast::{attr::AttrKind, ids::AttrId};
    // Any written attribute outside `{visibility, format}` (including attributes
    // dropped by triage/sema) refuses on both sole declarations and chains. On a
    // chain, even `visibility` or `format` refuses. A `format`-annotated or
    // printf-family library builtin certifies only at a `...` argument position.
    let single = ast.first(d) == ast.latest(d);
    ast.redecls_of(d).all(|r| {
        let Some(f) = ast.decls.function(r) else { return false };
        // Implicit printf/scanf-family library builtins also carry `AttrKind::FORMAT`.
        let mut has_format = false;
        // `DeclFlags::INVALID` is defensive for error-recovery ASTs; well-formed
        // calls select valid declarations.
        if !f.templ.is_none()
            || f.spec.constexpr_kind() != ConstexprKind::None
            || ast.decls.get(r).has(DeclFlags::INVALID)
            || f.spec.has_other_written_attrs()
            || (!single && f.spec.has_written_attrs())
            || ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)).any(|id| {
                let kind = ast.attrs.get(id).kind;
                if kind == AttrKind::FORMAT {
                    has_format = true;
                }
                !single || !matches!(kind, AttrKind::VISIBILITY | AttrKind::FORMAT)
            })
            || ast
                .lists
                .iter::<DeclId>(f.params)
                .any(|p| ast.decls.get(p).has(DeclFlags::HAS_ATTRS))
        {
            return false;
        }
        let Some(p) = ast.lists.iter::<DeclId>(f.params).nth(i) else {
            // An argument past `f.params` only occurs on a variadic call (`[expr.call]`);
            // D3 requires a fixed `const char*` parameter, so only free calls qualify.
            return free;
        };
        if has_format {
            return false;
        }
        let Some(ty) = ast.decls.get(p).ty() else { return false };
        let TypeView::Pointer(pointee) = ast.types.canonical_view(ty) else { return false };
        (ast.types.builtin(pointee) == Some(BuiltinType::Char)
            || free && ast.types.builtin(pointee) == Some(BuiltinType::Void))
            && ast.types.effective_quals(pointee) == Quals::CONST
    })
}

/// WP-5543: qualified call to a static member function (or specialization of a
/// static member function template) of an ordinary non-template class `C` whose
/// entire overload set for that name in `C` takes exactly `const char*` (non-
/// dependent, no pack at or before `i`, no explicit object parameter) at
/// position `i`.
#[allow(clippy::too_many_lines)]
fn static_member_call(session: &RequalSession<'_, '_>, call: ExprId, i: usize) -> bool {
    let ast = session.ast;
    let x = &ast.exprs;
    let Some(target) = direct_function(ast, call) else {
        return false;
    };
    let Some(extra) = x.decl_ref_extra(target) else {
        return false;
    };
    let Some(qualifier) = extra.qualifier else {
        return false;
    };
    if extra.template_args.is_some() {
        return false;
    }
    let d = x.decl(target);
    let decl = ast.decls.get(d);
    let name = decl.name();
    if decl.kind() != D::CXXMethod || name.as_ident().is_none() || !ordinary_context(ast, d) {
        return false;
    }
    let Some(f) = ast.decls.function(d) else {
        return false;
    };
    if f.spec.storage() != FnStorage::Static {
        return false;
    }
    let primary = match f.templ.get() {
        None => None,
        Some((TemplLinkKind::Specialization, _)) => {
            let Some((_, spec)) = ast.spec_info(d) else {
                return false;
            };
            if ast.decls.get(spec.template).kind() != D::FunctionTemplate
                || spec.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
            {
                return false;
            }
            Some(spec.template)
        }
        _ => return false,
    };
    if let Some(found) = extra.found_decl {
        let ok = match primary {
            Some(prim) => {
                ast.decls.get(found).kind() == D::FunctionTemplate
                    && ast.first(found) == ast.first(prim)
            }
            None => ast.decls.get(found).kind() == D::CXXMethod && ast.first(found) == ast.first(d),
        };
        if !ok {
            return false;
        }
    }
    let Some(class_decl) = decl.ctx() else {
        return false;
    };
    if ast.decls.get(class_decl).kind() != D::CXXRecord {
        return false;
    }
    let Some(def) = ast.definition(class_decl) else {
        return false;
    };
    let Nns::Type { ty: qual_ty, .. } = ast.types.nns_view(qualifier) else {
        return false;
    };
    let TypeView::Record(qual_rec) = ast.types.canonical_view(qual_ty) else {
        return false;
    };
    if ast.first(qual_rec) != ast.first(def) {
        return false;
    }
    if let Some(prim) = primary
        && ast.decls.get(prim).ctx().is_none_or(|c| ast.first(c) != ast.first(def))
    {
        return false;
    }

    // Condition 2: every member of `C` with this name must be a function or
    // function template whose declarations all have exact non-dependent
    // `const char*` at position `i`, no pack at or before `i`, no explicit
    // object parameter, and pass the attribute checks (so no non-selected
    // overload can carry `enable_if` or another disallowed/dropped attribute),
    // and no member template of this name may have any explicit specialization.
    // A friend declaration in `C` that declares a namespace-scope function or
    // function template of this name (or any using-declaration/shadow or
    // non-function member of this name in `C`) refuses; any function-targeting
    // friend declaration anywhere in the unit that names `C::name` (or has a
    // dependent/unresolvable qualifier) refuses the whole name via
    // `friends::index` at the end of this function (WP-5580).
    let mut saw_member = false;
    for m in ast.members(def) {
        let m_node = ast.decls.get(m);
        if m_node.name() != name {
            continue;
        }
        saw_member = true;
        match m_node.kind() {
            D::CXXMethod => {
                if !uniform_exact_const_char_ptr(ast, m, i) || !static_member_attrs_ok(ast, m) {
                    return false;
                }
            }
            D::FunctionTemplate => {
                if !template_decl_attrs_ok(ast, m) {
                    return false;
                }
                if ast.templates.specs_of(ast.first(m)).iter().any(|&s| {
                    ast.spec_info(s).is_none_or(|(_, info)| {
                        info.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                    })
                }) {
                    return false;
                }
                let ok = ast.redecls_of(m).all(|tr| {
                    let Some(pat) = ast.template_info(tr).and_then(|info| info.pattern) else {
                        return false;
                    };
                    ast.decls.get(pat).kind() == D::CXXMethod
                        && uniform_exact_const_char_ptr(ast, pat, i)
                        && static_member_attrs_ok(ast, pat)
                });
                if !ok {
                    return false;
                }
            }
            _ => return false,
        }
    }
    if !saw_member {
        return false;
    }

    // Condition 3: selected function (and its template pattern, if specialized)
    // must pass the constant-evaluation, non-deleted, and attribute checks.
    if !static_member_eval_and_attrs_ok(ast, d) {
        return false;
    }
    if let Some(prim) = primary {
        // Defence, cannot change an answer: `prim` is already checked as a
        // member of `C` in the loop above.
        if !template_decl_attrs_ok(ast, prim) {
            return false;
        }
        // Defence, cannot change an answer: pattern attributes are already
        // checked in the loop above and specializations inherit constexpr /
        // consteval / deleted bits from the pattern.
        let ok = ast.redecls_of(prim).all(|tr| {
            let Some(pat) = ast.template_info(tr).and_then(|info| info.pattern) else {
                return false;
            };
            static_member_eval_and_attrs_ok(ast, pat)
        });
        if !ok {
            return false;
        }
    }
    !friends::index(session).refuses(ast, def, name)
}

fn uniform_exact_const_char_ptr(ast: &Ast, method: DeclId, i: usize) -> bool {
    ast.redecls_of(method).all(|r| {
        let Some(f) = ast.decls.function(r) else {
            return false;
        };
        if f.spec.has_explicit_object() {
            return false;
        }
        let mut target_param = None;
        for (idx, p) in ast.lists.iter::<DeclId>(f.params).enumerate() {
            let Some(ty) = ast.decls.get(p).ty() else {
                return false;
            };
            let is_pack = ast.decls.param(p).is_some_and(|pd| pd.flags & ParamData::PACK != 0)
                || matches!(ast.types.canonical_view(ty), TypeView::PackExpansion { .. });
            if idx <= i && is_pack {
                return false;
            }
            if idx == i {
                target_param = Some((p, ty));
                break;
            }
        }
        let Some((p, ty)) = target_param else {
            return false;
        };
        if ast.types.is_dependent(ty)
            || ast.decls.param(p).is_some_and(|pd| pd.original_ty.is_some())
            || !ast.types.effective_quals(ty).is_empty()
        {
            return false;
        }
        let TypeView::Pointer(pointee) = ast.types.canonical_view(ty) else {
            return false;
        };
        ast.types.builtin(pointee) == Some(BuiltinType::Char)
            && ast.types.effective_quals(pointee) == Quals::CONST
    })
}

fn template_decl_attrs_ok(ast: &Ast, tmpl: DeclId) -> bool {
    let single = ast.first(tmpl) == ast.latest(tmpl);
    ast.redecls_of(tmpl).all(|tr| {
        !ast.decls.get(tr).has(DeclFlags::INVALID)
            && !ast
                .lists
                .iter::<AttrId>(ast.attrs.of_decl(tr))
                .any(|id| !single || ast.attrs.get(id).kind != kiln_ast::attr::AttrKind::VISIBILITY)
    })
}

fn static_member_attrs_ok(ast: &Ast, d: DeclId) -> bool {
    use kiln_ast::attr::AttrKind;
    let single = ast.first(d) == ast.latest(d);
    ast.redecls_of(d).all(|r| {
        let Some(f) = ast.decls.function(r) else {
            return false;
        };
        if ast.decls.get(r).has(DeclFlags::INVALID)
            || f.spec.has_other_written_attrs()
            || (!single && f.spec.has_written_attrs())
            || ast
                .lists
                .iter::<AttrId>(ast.attrs.of_decl(r))
                .any(|id| !single || ast.attrs.get(id).kind != AttrKind::VISIBILITY)
            || ast
                .lists
                .iter::<DeclId>(f.params)
                .any(|p| ast.decls.get(p).has(DeclFlags::HAS_ATTRS))
        {
            return false;
        }
        true
    })
}

fn static_member_eval_and_attrs_ok(ast: &Ast, d: DeclId) -> bool {
    static_member_attrs_ok(ast, d)
        // Defence, cannot change an answer: redeclarations cannot change
        // constexpr kind and `= delete` is only valid on the first declaration.
        && ast.redecls_of(d).all(|r| {
            let Some(f) = ast.decls.function(r) else {
                return false;
            };
            f.spec.constexpr_kind() == ConstexprKind::None
                && !f.spec.is_immediate()
                && !f.spec.immediate_escalating()
                && !f.spec.is_deleted()
        })
}

#[test]
fn duplicate_delivery_never_inherits_the_first_literals_proof() {
    // Template substitution normally shares a literal node. Exercise the
    // collision directly, including a third delivery at the same location.
    let at = Loc::from_raw(1 << 31);
    let mut index = Index { sites: HashMap::new() };
    let arg = Some(Use::Argument(ExprId::new(1), 0));
    index.record(at, arg);
    assert!(index.sites[&at].is_some());
    index.record(at, None);
    assert!(index.sites[&at].is_none());
    index.record(at, arg);
    assert!(index.sites[&at].is_none());
}

#[test]
fn duplicate_holder_use_preserves_bound_and_otherwise_ambiguates() {
    let lit = ExprId::new(7);
    let mut uses = HashMap::new();
    record_holder_use(&mut uses, lit, HolderUse::Deferred);
    assert!(matches!(uses[&lit], HolderUse::Deferred));
    record_holder_use(&mut uses, lit, HolderUse::Deferred);
    assert!(matches!(uses[&lit], HolderUse::Ambiguous));

    let mut bound_second = HashMap::new();
    record_holder_use(&mut bound_second, lit, HolderUse::Deferred);
    record_holder_use(&mut bound_second, lit, HolderUse::Bound);
    assert!(matches!(bound_second[&lit], HolderUse::Bound));

    let mut bound_first = HashMap::new();
    record_holder_use(&mut bound_first, lit, HolderUse::Bound);
    record_holder_use(&mut bound_first, lit, HolderUse::Deferred);
    assert!(matches!(bound_first[&lit], HolderUse::Bound));

    let mut dup_arg = HashMap::new();
    record_holder_use(&mut dup_arg, lit, HolderUse::Argument(ExprId::new(1), 0));
    record_holder_use(&mut dup_arg, lit, HolderUse::Argument(ExprId::new(2), 0));
    assert!(matches!(dup_arg[&lit], HolderUse::Ambiguous));
}

#[test]
fn coverage_cover_reset_catches_non_stripped_child_under_classifier() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::AstBuilder;
    use kiln_ast::expr::{ExprFlags, ValueCategory};
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
    let s = ast.strings.intern(StringEncoding::Ordinary, b"x");
    let mut b = AstBuilder::new(&mut ast);
    let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
    let decayed =
        b.implicit_cast(CastKind::ArrayToPointerDecay, lit, QualType::INT, ValueCategory::PRValue);
    let cast = b.cast(
        E::CStyleCastExpr,
        CastKind::NoOp,
        lit,
        QualType::INT,
        ValueCategory::PRValue,
        None,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    let callee = b.bool_literal(QualType::BOOL, true, Loc::INVALID);
    let call = b.call(
        callee,
        &[decayed, cast],
        QualType::INT,
        ValueCategory::PRValue,
        Loc::INVALID,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    let stmt = b.expr_stmt(call);
    let body = b.compound(&[stmt], Loc::INVALID, Loc::INVALID);

    let mut pairs = HashSet::new();
    pairs.insert((call, lit));
    let mut nodes = HashSet::new();
    nodes.insert(call);
    let mut uncovered = Vec::new();
    check_body_coverage(&ast, body, &pairs, &nodes, |l| uncovered.push(l));
    assert_eq!(uncovered, vec![lit], "CStyleCastExpr under classifier must reset cover");
}

#[test]
fn coverage_sticky_outside_eval_catches_shared_call_in_if_constexpr() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::AstBuilder;
    use kiln_ast::expr::{ExprFlags, ValueCategory};
    use kiln_ast::stmt::IfData;
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
    let s = ast.strings.intern(StringEncoding::Ordinary, b"x");
    let mut b = AstBuilder::new(&mut ast);
    let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
    let decayed =
        b.implicit_cast(CastKind::ArrayToPointerDecay, lit, QualType::INT, ValueCategory::PRValue);
    let callee = b.bool_literal(QualType::BOOL, true, Loc::INVALID);
    let call = b.call(
        callee,
        &[decayed],
        QualType::INT,
        ValueCategory::PRValue,
        Loc::INVALID,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    let eval_stmt = b.expr_stmt(call);
    let ce_then = b.expr_stmt(call);
    let inner_if = b.if_stmt(
        IfKind::Ordinary,
        IfData { init: None, cond_var: None, cond: None, then: Some(ce_then), els: None },
        Loc::INVALID,
    );
    let if_ce = b.if_stmt(
        IfKind::Constexpr,
        IfData { init: None, cond_var: None, cond: None, then: Some(inner_if), els: None },
        Loc::INVALID,
    );
    let body = b.compound(&[eval_stmt, if_ce], Loc::INVALID, Loc::INVALID);

    let mut pairs = HashSet::new();
    pairs.insert((call, lit));
    let mut nodes = HashSet::new();
    nodes.insert(call);
    let mut uncovered = Vec::new();
    check_body_coverage(&ast, body, &pairs, &nodes, |l| uncovered.push(l));
    assert_eq!(
        uncovered,
        vec![lit],
        "sticky outside_eval must flag shared call inside if constexpr"
    );
}

#[test]
fn ordinary_index_merges_bound_and_ambiguates_duplicate_uses() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::FnSpec;
    use kiln_ast::expr::{ExprFlags, NonOdrUse, ValueCategory};
    use kiln_ast::names::DeclName;
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    let lit = ExprId::new(11);
    let mut uses = HashMap::new();
    record_ordinary_use(&mut uses, lit, Use::Bound);
    record_ordinary_use(&mut uses, lit, Use::Argument(ExprId::new(2), 0));
    assert!(matches!(uses[&lit], Use::Bound), "Bound must not be overwritten by Argument");

    let mut dup = HashMap::new();
    record_ordinary_use(&mut dup, lit, Use::Argument(ExprId::new(2), 0));
    record_ordinary_use(&mut dup, lit, Use::Argument(ExprId::new(3), 0));
    assert!(matches!(dup[&lit], Use::Ambiguous), "two Arguments must ambiguate");

    // End-to-end through `inspect`: sizeof(lit) followed by direct call(lit) preserves Bound.
    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
    let sym = ast.symbols().intern("rep_unit");
    let s = ast.strings.intern(StringEncoding::Ordinary, b"z");
    let tu = ast.tu;
    let mut b = AstBuilder::new(&mut ast);
    let rep_fn = b.function(
        DeclHead::new(tu, DeclName::ident(sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let lit_e = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
    let sz = b.trait_of_expr(TraitKind::SizeOf, lit_e, QualType::INT, Loc::INVALID);
    let dref =
        b.decl_ref(rep_fn, QualType::INT, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
    let fn_ptr = b.implicit_cast(
        CastKind::FunctionToPointerDecay,
        dref,
        QualType::INT,
        ValueCategory::PRValue,
    );
    let decayed = b.implicit_cast(
        CastKind::ArrayToPointerDecay,
        lit_e,
        QualType::INT,
        ValueCategory::PRValue,
    );
    let call = b.call(
        fn_ptr,
        &[decayed],
        QualType::INT,
        ValueCategory::PRValue,
        Loc::INVALID,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    let mut u = HashMap::new();
    let mut pairs = HashSet::new();
    let mut nodes = HashSet::new();
    let mut work = Vec::new();
    inspect(&ast, sz, &mut u, &mut pairs, &mut nodes, &mut work);
    inspect(&ast, call, &mut u, &mut pairs, &mut nodes, &mut work);
    assert!(matches!(u[&lit_e], Use::Bound), "inspect must preserve Bound over later Argument");
}

#[test]
fn ordinary_index_new_merges_uses_across_functions() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::FnSpec;
    use kiln_ast::expr::{ExprFlags, NonOdrUse, ValueCategory};
    use kiln_ast::names::DeclName;
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
    let rep_sym = ast.symbols().intern("rep_idx");
    let first_fn_sym = ast.symbols().intern("fn_a");
    let second_fn_sym = ast.symbols().intern("fn_b");
    let s1 = ast.strings.intern(StringEncoding::Ordinary, b"b");
    let s2 = ast.strings.intern(StringEncoding::Ordinary, b"d");
    let tu = ast.tu;
    let loc_bound = Loc::from_raw(1 << 31);
    let loc_dup = Loc::from_raw((1 << 31) | 1);

    let mut b = AstBuilder::new(&mut ast);
    let rep_fn = b.function(
        DeclHead::new(tu, DeclName::ident(rep_sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let lit_bound = b.string_literal(QualType::INT, StringKind::Ordinary, s1, loc_bound);
    let lit_dup = b.string_literal(QualType::INT, StringKind::Ordinary, s2, loc_dup);

    let make_call = |b: &mut AstBuilder<'_>, lit: ExprId| {
        let dref =
            b.decl_ref(rep_fn, QualType::INT, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
        let fn_ptr = b.implicit_cast(
            CastKind::FunctionToPointerDecay,
            dref,
            QualType::INT,
            ValueCategory::PRValue,
        );
        let decayed = b.implicit_cast(
            CastKind::ArrayToPointerDecay,
            lit,
            QualType::INT,
            ValueCategory::PRValue,
        );
        b.call(
            fn_ptr,
            &[decayed],
            QualType::INT,
            ValueCategory::PRValue,
            Loc::INVALID,
            Loc::INVALID,
            ExprFlags::NONE,
        )
    };

    // fn_a records Bound for lit_bound and Argument for lit_dup.
    let first_fn = b.function(
        DeclHead::new(tu, DeclName::ident(first_fn_sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let sz = b.trait_of_expr(TraitKind::SizeOf, lit_bound, QualType::INT, Loc::INVALID);
    let first_dup_call = make_call(&mut b, lit_dup);
    let first_stmt = b.expr_stmt(sz);
    let first_dup_stmt = b.expr_stmt(first_dup_call);
    let body_first = b.compound(&[first_stmt, first_dup_stmt], Loc::INVALID, Loc::INVALID);
    b.set_body(first_fn, body_first).unwrap();

    // fn_b records Argument for both lit_bound and lit_dup (sharing ExprIds).
    let second_fn = b.function(
        DeclHead::new(tu, DeclName::ident(second_fn_sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let second_bound_call = make_call(&mut b, lit_bound);
    let second_dup_call = make_call(&mut b, lit_dup);
    let second_bound_stmt = b.expr_stmt(second_bound_call);
    let second_dup_stmt = b.expr_stmt(second_dup_call);
    let body_second = b.compound(&[second_bound_stmt, second_dup_stmt], Loc::INVALID, Loc::INVALID);
    b.set_body(second_fn, body_second).unwrap();

    let index = Index::new(&ast);
    assert!(
        matches!(index.sites.get(&loc_bound), Some(Some(Use::Bound))),
        "Index::new drain must preserve Bound when a later function records Argument"
    );
    assert!(
        matches!(index.sites.get(&loc_dup), Some(Some(Use::Ambiguous))),
        "Index::new drain must ambiguate when two functions record Argument for the same literal"
    );
}

#[test]
fn ordinary_index_new_runs_coverage_pass() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::FnSpec;
    use kiln_ast::expr::{ExprFlags, NonOdrUse, ValueCategory};
    use kiln_ast::names::DeclName;
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
    let rep_sym = ast.symbols().intern("rep_cov");
    let fn_sym = ast.symbols().intern("fn_cov");
    let s = ast.strings.intern(StringEncoding::Ordinary, b"u");
    let tu = ast.tu;
    let loc = Loc::from_raw(1 << 31);

    let mut b = AstBuilder::new(&mut ast);
    let rep_fn = b.function(
        DeclHead::new(tu, DeclName::ident(rep_sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, loc);
    let dref =
        b.decl_ref(rep_fn, QualType::INT, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
    let fn_ptr = b.implicit_cast(
        CastKind::FunctionToPointerDecay,
        dref,
        QualType::INT,
        ValueCategory::PRValue,
    );
    let decayed =
        b.implicit_cast(CastKind::ArrayToPointerDecay, lit, QualType::INT, ValueCategory::PRValue);
    let call = b.call(
        fn_ptr,
        &[decayed],
        QualType::INT,
        ValueCategory::PRValue,
        Loc::INVALID,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    // Uncovered second path to the same `lit` inside the same ordinary function.
    let cast = b.cast(
        E::CStyleCastExpr,
        CastKind::NoOp,
        lit,
        QualType::INT,
        ValueCategory::PRValue,
        None,
        Loc::INVALID,
        ExprFlags::NONE,
    );
    let f = b.function(
        DeclHead::new(tu, DeclName::ident(fn_sym), Loc::INVALID),
        D::Function,
        QualType::INT,
        FnSpec::default(),
        None,
    );
    let s1 = b.expr_stmt(call);
    let s2 = b.expr_stmt(cast);
    let body = b.compound(&[s1, s2], Loc::INVALID, Loc::INVALID);
    b.set_body(f, body).unwrap();

    let index = Index::new(&ast);
    assert!(
        matches!(index.sites.get(&loc), Some(Some(Use::Ambiguous))),
        "Index::new coverage pass must downgrade an ordinary literal with an uncovered second path"
    );
}

#[allow(
    clippy::too_many_lines,
    reason = "pins all three defence-in-depth outside_eval marks on hand-built ASTs"
)]
#[test]
fn coverage_outside_eval_marks_skipped_stmt_non_r1_init_and_unevaluated_expr() {
    use std::sync::Arc;

    use kiln_ast::QualType;
    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::VarSpec;
    use kiln_ast::expr::{ExprFlags, ValueCategory};
    use kiln_ast::names::DeclName;
    use kiln_ast::strings::StringEncoding;
    use kiln_ast::types::TypeContext;
    use kiln_source::symbol::Interner;

    // 1. Skipped statement position (CXXTryStmt) sharing a classified call.
    {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let s = ast.strings.intern(StringEncoding::Ordinary, b"t");
        let mut b = AstBuilder::new(&mut ast);
        let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
        let decayed = b.implicit_cast(
            CastKind::ArrayToPointerDecay,
            lit,
            QualType::INT,
            ValueCategory::PRValue,
        );
        let callee = b.bool_literal(QualType::BOOL, true, Loc::INVALID);
        let call = b.call(
            callee,
            &[decayed],
            QualType::INT,
            ValueCategory::PRValue,
            Loc::INVALID,
            Loc::INVALID,
            ExprFlags::NONE,
        );
        let eval_stmt = b.expr_stmt(call);
        let try_inner = b.expr_stmt(call);
        let try_block = b.compound(&[try_inner], Loc::INVALID, Loc::INVALID);
        let try_stmt = b.try_stmt(try_block, &[], Loc::INVALID);
        let body = b.compound(&[eval_stmt, try_stmt], Loc::INVALID, Loc::INVALID);

        let pairs = HashSet::from([(call, lit)]);
        let nodes = HashSet::from([call]);
        let mut uncovered = Vec::new();
        check_body_coverage(&ast, body, &pairs, &nodes, |l| uncovered.push(l));
        assert_eq!(
            uncovered,
            vec![lit],
            "skipped statement position (CXXTryStmt) must mark shared call outside_eval"
        );
    }

    // 2. Non-R1 initializer (static local DeclStmt) sharing a classified call.
    {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let var_sym = ast.symbols().intern("static_v");
        let s = ast.strings.intern(StringEncoding::Ordinary, b"s");
        let tu = ast.tu;
        let mut b = AstBuilder::new(&mut ast);
        let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
        let decayed = b.implicit_cast(
            CastKind::ArrayToPointerDecay,
            lit,
            QualType::INT,
            ValueCategory::PRValue,
        );
        let callee = b.bool_literal(QualType::BOOL, true, Loc::INVALID);
        let call = b.call(
            callee,
            &[decayed],
            QualType::INT,
            ValueCategory::PRValue,
            Loc::INVALID,
            Loc::INVALID,
            ExprFlags::NONE,
        );
        let eval_stmt = b.expr_stmt(call);
        let static_var = b.var(
            DeclHead::new(tu, DeclName::ident(var_sym), Loc::INVALID),
            QualType::INT,
            VarSpec::new().with_storage(VarStorage::Static),
            None,
        );
        b.set_var_init(static_var, call).unwrap();
        let decl_stmt = b.decl_stmt(&[static_var], Loc::INVALID);
        let body = b.compound(&[eval_stmt, decl_stmt], Loc::INVALID, Loc::INVALID);

        let pairs = HashSet::from([(call, lit)]);
        let nodes = HashSet::from([call]);
        let mut uncovered = Vec::new();
        check_body_coverage(&ast, body, &pairs, &nodes, |l| uncovered.push(l));
        assert_eq!(
            uncovered,
            vec![lit],
            "non-R1 local initializer must mark shared call outside_eval"
        );
    }

    // 3. Unevaluated expression position (CXXNoexceptExpr) sharing a classified call.
    {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let s = ast.strings.intern(StringEncoding::Ordinary, b"e");
        let mut b = AstBuilder::new(&mut ast);
        let lit = b.string_literal(QualType::INT, StringKind::Ordinary, s, Loc::INVALID);
        let decayed = b.implicit_cast(
            CastKind::ArrayToPointerDecay,
            lit,
            QualType::INT,
            ValueCategory::PRValue,
        );
        let callee = b.bool_literal(QualType::BOOL, true, Loc::INVALID);
        let call = b.call(
            callee,
            &[decayed],
            QualType::INT,
            ValueCategory::PRValue,
            Loc::INVALID,
            Loc::INVALID,
            ExprFlags::NONE,
        );
        let eval_stmt = b.expr_stmt(call);
        let noex = b.noexcept_expr(call, true, QualType::BOOL, Loc::INVALID, Loc::INVALID);
        let noex_stmt = b.expr_stmt(noex);
        let body = b.compound(&[eval_stmt, noex_stmt], Loc::INVALID, Loc::INVALID);

        let pairs = HashSet::from([(call, lit)]);
        let nodes = HashSet::from([call]);
        let mut uncovered = Vec::new();
        check_body_coverage(&ast, body, &pairs, &nodes, |l| uncovered.push(l));
        assert_eq!(
            uncovered,
            vec![lit],
            "unevaluated expression position (CXXNoexceptExpr) must mark shared call outside_eval"
        );
    }
}
