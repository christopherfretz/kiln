//! WP-5379. Prove a runtime use from a function body down to a direct
//! argument. A decay cast alone does not rule out a size-aware builtin,
//! a different overload, or a constant-expression observer.
use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind as D};
use kiln_ast::expr::{CastKind, ExprKind as E, StringKind, TraitKind};
use kiln_ast::stmt::{IfKind, StmtKind as S};
use kiln_ast::types::{BuiltinType, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, StmtId};
use kiln_source::Loc;

use super::RequalSession;
mod stream;

/// What the receiving expression proves about a stringized token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StringizedKind {
    /// Direct runtime pointer decay under WP-5379 D1, D2 or D3.
    Decays,
    /// The expression observes the array type or bound.
    LengthObserved,
    /// No proof, including a missing or ambiguous expression.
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
        Use::Argument(call, i) => {
            let ok = match ast.exprs.get(call).kind() {
                E::CXXOperatorCallExpr => i == 1 && stream::accepts(ast, session.sm, call),
                E::CallExpr => free_call(ast, call).is_some_and(|d| parameter(ast, d, i, true)),
                E::CXXTemporaryObjectExpr | E::CXXConstructExpr => {
                    constructor(ast, call).is_some_and(|d| parameter(ast, d, i, false))
                }
                _ => false,
            };
            if ok { StringizedKind::Decays } else { StringizedKind::Unknown }
        }
    }
}

#[derive(Clone, Copy)]
enum Use {
    Bound,
    Argument(ExprId, usize),
}

pub(super) struct Index {
    sites: HashMap<Loc, Option<Use>>,
}

impl Index {
    fn new(ast: &Ast) -> Self {
        let mut uses = HashMap::new();
        let mut work = Vec::new();
        // constexpr_kind also excludes consteval. Escalating templates
        // and lambdas are outside the ordinary-function walk.
        for d in ast.decls.ids() {
            let Some(f) = ast.decls.function(d) else { continue };
            if let Some(body) = f.body
                && f.spec.constexpr_kind() == ConstexprKind::None
                && f.templ.is_none()
                && ordinary_context(ast, d)
            {
                statements(ast, body, &mut work);
            }
        }
        let mut visited = HashSet::new();
        while let Some(e) = work.pop() {
            if visited.insert(e) {
                inspect(ast, e, &mut uses, &mut work);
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
                roots.extend(x.cond);
                stack.extend(x.then);
                stack.extend(x.els);
            }
            S::SwitchStmt => stack.push(stmts.switch_data(s).body),
            S::CaseStmt => stack.push(stmts.case_data(s).sub),
            S::DefaultStmt => stack.push(stmts.default_sub(s)),
            S::WhileStmt | S::ForStmt | S::DoStmt => {
                let x = stmts.loop_data(s);
                roots.extend(x.cond);
                roots.extend(x.inc);
                stack.extend(x.body);
            }
            _ => {}
        }
    }
}

fn inspect(ast: &Ast, e: ExprId, uses: &mut HashMap<ExprId, Use>, work: &mut Vec<ExprId>) {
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
                uses.insert(lit, Use::Bound);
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
                uses.insert(lit, Use::Argument(e, i));
            } else if let Some(lit) = literal(ast, a) {
                // Direct binding of the array without [conv.array].
                uses.insert(lit, Use::Bound);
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
fn constructor(ast: &Ast, call: ExprId) -> Option<DeclId> {
    let d = ast.exprs.constructor(call);
    let owner = ast.definition(ast.decls.get(d).ctx()?)?;
    if !ordinary_context(ast, d) || ast.decls.get(d).has(DeclFlags::IMPLICIT) {
        return None;
    }
    ast.members(owner)
        .all(|m| {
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
        })
        .then_some(d)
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
            && ast.types.effective_quals(pointee) == kiln_ast::types::Quals::CONST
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
