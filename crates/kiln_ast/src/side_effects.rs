//! Conservative expression side-effect query over a finished [`Ast`]
//! (spec/ast.md §28, WP-3708).
//!
//! Two entry points share one walker:
//! - [`has_side_effects`] — the public client query (re-exported as
//!   `kiln_parse::has_side_effects`) meeting the conservative contract in
//!   spec/ast.md §28.
//! - [`has_possible_side_effects_clang`] — clang's
//!   `Expr::HasSideEffects(Ctx, /*IncludePossibleEffects=*/true)` used by
//!   sema for `-Wassume` and `-Wpotentially-evaluated-expression`
//!   (`typeid`).
//!
//! `kiln_oven`'s `compile/builtins.rs::has_side_effects` (for
//! `__builtin_constant_p`) has a different contract — calls are evaluated
//! there rather than treated as opaque side effects — and stays separate.
#![warn(missing_docs)]

use crate::Ast;
use crate::attr::AttrKind;
use crate::decl::{DefinitionBits, builtin};
use crate::expr::{CastKind, ExprDeps, ExprFlags, ExprKind, ValueCategory};
use crate::ids::{AttrId, DeclId, ExprId, RawId};
use crate::types::{ExcSpec, NoexceptValue, Quals};

/// Maximum AST nodes visited before answering conservatively `true`.
const WALK_LIMIT: usize = 1_000_000;

/// Conservative side-effect query for tooling clients (spec/ast.md §28).
///
/// Returns `false` **only if** evaluating `e` (outside nested unevaluated
/// operands and lambda bodies):
/// - writes no object: no assignment, compound assignment,
///   increment/decrement, or modifying call;
/// - calls no function unless the call is visibly effect-free:
///   `__attribute__((const))`/`__attribute__((pure))`, a trivial special
///   member, or a builtin known to be pure;
/// - cannot throw: no `throw`, no `dynamic_cast` to a reference, no `new`,
///   and no call that may throw;
/// - reads no `volatile` object.
///
/// `true` is always permitted: any dependent, erroneous, or unknown node
/// answers `true`. Macro expansions are not exempt. Constructors and
/// destructors of temporaries, default arguments and default member
/// initializers used by `e`, and lambda capture initializers all count.
///
/// Works on a finished [`Ast`] after parsing, without a live `Sema`.
pub fn has_side_effects(ast: &Ast, e: ExprId) -> bool {
    walk(ast, e, true)
}

/// clang's `Expr::HasSideEffects(Ctx, /*IncludePossibleEffects=*/true)`:
/// used by sema for `-Wassume`, evaluated `typeid`, unused capture checks,
/// and initializer override warnings.
pub fn has_possible_side_effects_clang(ast: &Ast, e: ExprId) -> bool {
    walk(ast, e, false)
}

/// The function declaration a call expression names directly, if any.
pub fn callee_decl(ast: &Ast, call: ExprId) -> Option<DeclId> {
    let exprs = &ast.exprs;
    let mut r = exprs.callee(call);
    for _ in 0..64 {
        match exprs.get(r).kind() {
            ExprKind::ImplicitCastExpr | ExprKind::ParenExpr => {
                r = exprs.first_child(r, &ast.lists)?;
            }
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => return Some(exprs.decl(r)),
            _ => return None,
        }
    }
    None
}

/// Walks `e` iteratively; when `strict` is true, enforces the conservative
/// public contract (spec/ast.md §28) wherever clang's predicate is looser.
fn walk(ast: &Ast, e: ExprId, strict: bool) -> bool {
    let exprs = &ast.exprs;
    let dependent = ExprDeps::TYPE | ExprDeps::VALUE | ExprDeps::UNEXPANDED_PACK;
    let mut stack = vec![e];
    let mut seen_opaques: Vec<ExprId> = Vec::new();
    let mut seen = 0usize;

    while let Some(x) = stack.pop() {
        seen += 1;
        if seen > WALK_LIMIT {
            return true;
        }
        let n = exprs.get(x);
        if n.deps().intersects(dependent | ExprDeps::ERROR) {
            return true;
        }
        if step(ast, x, strict, &mut stack, &mut seen_opaques) {
            return true;
        }
    }
    false
}

/// Checks one node `x`, pushing its evaluated children onto `stack`.
/// Returns `true` if `x` itself has (or may have) side effects.
#[allow(clippy::too_many_lines, reason = "exhaustive match over every ExprKind")]
fn step(
    ast: &Ast,
    x: ExprId,
    strict: bool,
    stack: &mut Vec<ExprId>,
    seen_opaques: &mut Vec<ExprId>,
) -> bool {
    let exprs = &ast.exprs;
    let n = exprs.get(x);
    match n.kind() {
        ExprKind::UnaryOperator => {
            if exprs.unary_op(x).is_inc_dec() {
                return true;
            }
            exprs.children_into(x, &ast.lists, stack);
        }
        ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator => {
            if exprs.binary_op(x).is_assignment() {
                return true;
            }
            exprs.children_into(x, &ast.lists, stack);
        }
        // Always effectful, mutating, allocating, throwing, dependent, or
        // recovery nodes.
        ExprKind::CXXNewExpr
        | ExprKind::CXXDeleteExpr
        | ExprKind::AtomicExpr
        | ExprKind::VAArgExpr
        | ExprKind::CXXThrowExpr
        | ExprKind::CoawaitExpr
        | ExprKind::DependentCoawaitExpr
        | ExprKind::CoyieldExpr
        | ExprKind::CXXBindTemporaryExpr
        | ExprKind::UnresolvedLookupExpr
        | ExprKind::UnresolvedMemberExpr
        | ExprKind::DependentScopeDeclRefExpr
        | ExprKind::CXXDependentScopeMemberExpr
        | ExprKind::CXXUnresolvedConstructExpr
        | ExprKind::PackExpansionExpr
        | ExprKind::SubstNonTypeTemplateParmPackExpr
        | ExprKind::FunctionParmPackExpr
        | ExprKind::CXXFoldExpr
        | ExprKind::RecoveryExpr => return true,
        // Statement expressions and template-only/unlowered forms:
        // conservatively `true` under the public contract; clang's warning
        // predicate walked `children_into` (which is empty for `StmtExpr`).
        ExprKind::StmtExpr
        | ExprKind::ParenListExpr
        | ExprKind::PackIndexingExpr
        | ExprKind::CXXSpliceExpr
        | ExprKind::CXXExpansionSelectExpr
        | ExprKind::IntegerPackExpr
        | ExprKind::DesignatedInitExpr => {
            if strict {
                return true;
            }
            exprs.children_into(x, &ast.lists, stack);
        }
        ExprKind::CXXTypeidExpr => {
            if exprs.typeid_potentially_evaluated(x) {
                return true;
            }
        }
        ExprKind::CallExpr
        | ExprKind::CXXMemberCallExpr
        | ExprKind::CXXOperatorCallExpr
        | ExprKind::UserDefinedLiteral => {
            if !call_is_effect_free(ast, x, strict) {
                return true;
            }
            exprs.children_into(x, &ast.lists, stack);
        }
        ExprKind::ImplicitCastExpr
        | ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr
        | ExprKind::CXXConstCastExpr
        | ExprKind::CXXReinterpretCastExpr
        | ExprKind::CXXDynamicCastExpr
        | ExprKind::BuiltinBitCastExpr => {
            if cast_has_side_effects(ast, x, strict, stack) {
                return true;
            }
        }
        ExprKind::CXXConstructExpr
        | ExprKind::CXXTemporaryObjectExpr
        | ExprKind::CXXInheritedCtorInitExpr => {
            let c = exprs.constructor(x);
            if !ast.decls.function(c).is_some_and(|f| f.spec.is_trivial()) {
                return true;
            }
            exprs.children_into(x, &ast.lists, stack);
        }
        ExprKind::CXXDefaultArgExpr => {
            let p = exprs.default_arg_param(x);
            match ast.decls.param(p).and_then(|p| p.default_arg) {
                Some(def) => stack.push(def),
                None if strict => return true,
                None => {}
            }
        }
        ExprKind::CXXDefaultInitExpr => {
            let f = exprs.default_init_field(x);
            match ast.decls.field(f).and_then(|f| f.init) {
                Some(init) => stack.push(init),
                None if strict => return true,
                None => {}
            }
        }
        ExprKind::LambdaExpr => {
            // Body is not evaluated; capture initializers are.
            if let Some(l) = exprs.lambda(x).inits {
                stack.extend(ast.lists.get(l).iter().filter_map(|&r| ExprId::from_raw(r)));
            }
        }
        ExprKind::OpaqueValueExpr => {
            if strict && !seen_opaques.contains(&x) {
                seen_opaques.push(x);
                match exprs.opaque_source(x) {
                    Some(src) => stack.push(src),
                    None => return true,
                }
            }
        }
        ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
            if strict {
                match exprs.selected_operand(x) {
                    Some(chosen) => stack.push(chosen),
                    None => return true,
                }
            } else {
                exprs.children_into(x, &ast.lists, stack);
            }
        }
        // Unevaluated operands (children are never evaluated) and pure leaf /
        // compile-time trait nodes (no evaluated expression children).
        ExprKind::UnaryExprOrTypeTraitExpr
        | ExprKind::CXXNoexceptExpr
        | ExprKind::RequiresExpr
        | ExprKind::ExpressionTraitExpr
        | ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::EmbedExpr
        | ExprKind::GNUNullExpr
        | ExprKind::DeclRefExpr
        | ExprKind::CXXThisExpr
        | ExprKind::SourceLocExpr
        | ExprKind::ImplicitValueInitExpr
        | ExprKind::CXXScalarValueInitExpr
        | ExprKind::ArrayInitIndexExpr
        | ExprKind::NoInitExpr
        | ExprKind::TypeTraitExpr
        | ExprKind::ArrayTypeTraitExpr
        | ExprKind::SizeOfPackExpr
        | ExprKind::ConceptSpecializationExpr
        | ExprKind::AddrLabelExpr
        | ExprKind::CXXReflectExpr => {}
        // Non-effectful composite nodes: effects come solely from their
        // evaluated children.
        ExprKind::ImaginaryLiteral
        | ExprKind::MemberExpr
        | ExprKind::PredefinedExpr
        | ExprKind::SubstNonTypeTemplateParmExpr
        | ExprKind::ConditionalOperator
        | ExprKind::BinaryConditionalOperator
        | ExprKind::ArraySubscriptExpr
        | ExprKind::ParenExpr
        | ExprKind::CXXRewrittenBinaryOperator
        | ExprKind::InitListExpr
        | ExprKind::CXXParenListInitExpr
        | ExprKind::ArrayInitLoopExpr
        | ExprKind::CXXStdInitializerListExpr
        | ExprKind::CompoundLiteralExpr
        | ExprKind::DesignatedInitUpdateExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::ExprWithCleanups
        | ExprKind::CXXPseudoDestructorExpr
        | ExprKind::OffsetOfExpr
        | ExprKind::ConstantExpr
        | ExprKind::ShuffleVectorExpr
        | ExprKind::ConvertVectorExpr
        | ExprKind::ExtVectorElementExpr
        | ExprKind::PseudoObjectExpr => {
            exprs.children_into(x, &ast.lists, stack);
        }
    }
    false
}

/// Checks a cast node `x` for reference `dynamic_cast` and `volatile` reads,
/// pushing its operand onto `stack`.
fn cast_has_side_effects(ast: &Ast, x: ExprId, strict: bool, stack: &mut Vec<ExprId>) -> bool {
    let exprs = &ast.exprs;
    let n = exprs.get(x);
    let ck = exprs.cast_kind(x);
    if n.kind() == ExprKind::CXXDynamicCastExpr
        && n.value_category() != ValueCategory::PRValue
        && ck == CastKind::Dynamic
    {
        return true;
    }
    let Some(child) = exprs.first_child(x, &ast.lists) else {
        return strict;
    };
    let reads_object =
        ck == CastKind::LValueToRValue || (strict && ck == CastKind::LValueToRValueBitCast);
    if reads_object && ast.types.effective_quals(exprs.get(child).ty()).contains(Quals::VOLATILE) {
        return true;
    }
    stack.push(child);
    false
}

/// Whether call expression `call` invokes a visibly effect-free callee.
fn call_is_effect_free(ast: &Ast, call: ExprId, strict: bool) -> bool {
    let Some(f) = callee_decl(ast, call) else {
        return false;
    };
    let is_pure_builtin = strict && ast.decls.builtin_id(f) == Some(builtin::IS_CONSTANT_EVALUATED);
    if !is_pure_builtin && !has_const_or_pure_attr(ast, f) {
        return false;
    }
    if !strict {
        return true;
    }
    // Under the strict contract, a `const`/`pure` function explicitly marked
    // potentially-throwing (`noexcept(false)`, `throw(T)`, or unresolved
    // dependent noexcept) is not guaranteed non-throwing. Plain `ExcSpec::None`
    // on a `const`/`pure` function is allowed (GCC and clang define `const`/
    // `pure` functions as non-throwing / `nounwind`).
    if explicitly_may_throw(ast, f) {
        return false;
    }
    // An unqualified virtual dispatch to a `const`/`pure` method (including
    // a virtual overloaded operator) can reach a derived override that is
    // neither `const` nor `pure`, unless the method or receiver class is
    // `final` or the call is qualified.
    if matches!(
        ast.exprs.get(call).kind(),
        ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
    ) && may_dispatch_virtually(ast, call, f)
    {
        return false;
    }
    true
}

/// Whether call expression `call` names a function declared `const` or
/// `pure`: clang's `Expr::HasSideEffects` then looks at its operands only.
pub fn calls_const_or_pure(ast: &Ast, call: ExprId) -> bool {
    callee_decl(ast, call).is_some_and(|f| has_const_or_pure_attr(ast, f))
}

/// Whether any declaration in `f`'s redeclaration group carries `ConstAttr`
/// or `PureAttr`.
fn has_const_or_pure_attr(ast: &Ast, f: DeclId) -> bool {
    ast.redecls_of(f).any(|r| {
        ast.lists
            .iter::<AttrId>(ast.attrs.of_decl(r))
            .any(|a| matches!(ast.attrs.get(a).kind, AttrKind::CONST | AttrKind::PURE))
    })
}

/// Whether any declaration in `f`'s redeclaration group explicitly declares
/// that it may throw (`noexcept(false)`, `throw(T)`, or an unresolved
/// dependent exception specification). Checks the written prototype before
/// canonicalization (since C++17 canonicalizes `noexcept(false)` to
/// `ExcSpec::None`).
fn explicitly_may_throw(ast: &Ast, f: DeclId) -> bool {
    let is_explicit_throw = |exc: ExcSpec| {
        matches!(
            exc,
            ExcSpec::NoexceptExpr { value: NoexceptValue::False | NoexceptValue::Dependent(_), .. }
                | ExcSpec::Dynamic(_)
                | ExcSpec::DependentNoexcept(_)
        )
    };
    ast.redecls_of(f).any(|r| {
        let Some(mut ty) = ast.decls.get(r).ty() else {
            return true;
        };
        for _ in 0..64 {
            if let Some(p) = ast.types.proto_of(ty.ty()) {
                if is_explicit_throw(ast.types.exc_spec(p)) {
                    return true;
                }
                break;
            }
            if ast.types.is_canonical(ty.ty()) {
                break;
            }
            let next = ast.types.desugar_once(ty);
            if next.ty() == ty.ty() {
                break;
            }
            ty = next;
        }
        ast.types.proto(ty).is_some_and(|p| is_explicit_throw(ast.types.exc_spec(p)))
    })
}

/// Whether `CXXMemberCallExpr` `call` to `f` may perform virtual dispatch to
/// an unknown override.
fn may_dispatch_virtually(ast: &Ast, call: ExprId, f: DeclId) -> bool {
    let is_virtual =
        ast.redecls_of(f).any(|r| ast.decls.function(r).is_some_and(|fd| fd.spec.is_virtual()));
    if !is_virtual {
        return false;
    }
    if ast.redecls_of(f).any(|r| ast.decls.function(r).is_some_and(|fd| fd.spec.is_final())) {
        return false;
    }
    // Unwrap parentheses around the `MemberExpr` callee.
    let exprs = &ast.exprs;
    let mut m = exprs.callee(call);
    for _ in 0..64 {
        if exprs.get(m).kind() == ExprKind::ParenExpr {
            let Some(inner) = exprs.first_child(m, &ast.lists) else { break };
            m = inner;
        } else {
            break;
        }
    }
    if exprs.get(m).kind() != ExprKind::MemberExpr {
        return true;
    }
    // Qualified call (`b.Base::f()`) suppresses virtual dispatch.
    if exprs.decl_ref_extra(m).and_then(|x| x.qualifier).is_some() {
        return false;
    }
    // A call through an object (or pointer) whose static class is `final`
    // cannot be overridden.
    if let Some(base) = exprs.first_child(m, &ast.lists) {
        let mut ty = exprs.get(base).ty();
        if exprs.get(m).has(ExprFlags::ARROW) {
            ty = ast.types.pointee(ty).unwrap_or(ty);
        }
        if let Some(rec) = ast.types.as_record(ty).and_then(|r| ast.definition(r))
            && ast.decls.record(rec).is_some_and(|rd| rd.defn.contains(DefinitionBits::FINAL))
        {
            return false;
        }
    }
    true
}
