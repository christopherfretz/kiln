//! D2 ([over.match.oper], [ostream.inserters.character]). Prove the
//! selected narrow stream inserter and exclude non-library overloads.
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind};
use kiln_ast::expr::{CastKind, ExprKind, ValueCategory};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, Quals, TemplateArg, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType, TypeId};
use kiln_source::SourceManager;

use super::RequalSession;

pub(super) fn accepts(session: &RequalSession<'_, '_>, call: ExprId) -> bool {
    let ast = session.ast;
    let sm = session.sm;
    let exprs = &ast.exprs;
    // The index walks only non-template runtime bodies. Explicit template
    // arguments require call syntax and cannot occur on an infix operator.
    if exprs.get(call).kind() != ExprKind::CXXOperatorCallExpr {
        return false;
    }
    let op = exprs.operator_call_op(call);
    if op != OverloadedOperator::LessLess {
        return false;
    }
    let name = DeclName::operator(op);
    let mut args = ast.lists.iter::<ExprId>(exprs.call_args(call));
    let (Some(lhs), Some(rhs), None) = (args.next(), args.next(), args.next()) else {
        return false;
    };
    let callee = exprs.callee(call);
    // `FunctionToPointerDecay` is defensive behind `DeclRefExpr` + `inserter`
    // (member `operator<<` uses `MemberExpr` and takes 1 parameter, never 2).
    if exprs.get(callee).kind() != ExprKind::ImplicitCastExpr
        || exprs.cast_kind(callee) != CastKind::FunctionToPointerDecay
    {
        return false;
    }
    let target = exprs.operand(callee);
    // decayed_literal already proved ordinary string decay. The immediate
    // literal operand excludes parentheses and intervening conversions.
    // Cross-check the outer cast before accessing that operand.
    if exprs.get(target).kind() != ExprKind::DeclRefExpr
        || exprs.get(rhs).kind() != ExprKind::ImplicitCastExpr
        || exprs.cast_kind(rhs) != CastKind::ArrayToPointerDecay
    {
        return false;
    }
    let literal = exprs.operand(rhs);
    if exprs.get(literal).kind() != ExprKind::StringLiteral
        || !inserter(ast, sm, exprs.decl(target), lhs, name)
    {
        return false;
    }

    // The selected route alone cannot exclude a losing array-reference
    // template. Check a superset of member, ordinary and ADL candidates,
    // including uninstantiated patterns and hidden friends. This may refuse
    // unrelated overloads elsewhere in the TU. Also refuse when any `Friend`
    // declaration that is not under top-level `::std` in a system header (both
    // expansion and spelling locations) names `operator<<` (WP-5580).
    ast.decls.ids().all(|d| ast.decls.get(d).name() != name || system_std(ast, sm, d, false))
        && !super::friends::index(session).refuses_non_system_std_stream(name)
}

fn inserter(ast: &Ast, sm: &SourceManager, function: DeclId, lhs: ExprId, name: DeclName) -> bool {
    let decl = ast.decls.get(function);
    let Some(data) = ast.decls.function(function) else { return false };
    let Some((_, spec)) = ast.spec_info(function) else { return false };
    // The token selects the operation. Cross-check the resolved name and
    // template origin. `decl.kind() == Function` is defensive behind the
    // `DeclRefExpr` + 2-parameter non-member `FunctionTemplate` checks below.
    // `constexpr_kind` covers consteval, and only constexpr function templates
    // can escalate among nonmember inserters.
    if decl.kind() != DeclKind::Function
        || decl.name() != name
        || data.spec.constexpr_kind() != ConstexprKind::None
        || spec.kind == SpecKind::ExplicitSpecialization
        || ast.decls.get(spec.template).kind() != DeclKind::FunctionTemplate
        || ![function, spec.template].into_iter().all(|d| system_std(ast, sm, d, true))
    {
        return false;
    }
    let Some(ty) = decl.ty() else { return false };
    let TypeView::Function(proto) = ast.types.canonical_view(ty) else { return false };
    let &[stream, text] = ast.types.params(&proto) else { return false };
    let TypeView::LValueRef(os) = ast.types.canonical_view(stream) else { return false };
    let TypeView::Pointer(pointee) = ast.types.canonical_view(text) else { return false };
    let object = ast.exprs.get(lhs);
    // [over.oper]/8 forbids variadic operator functions, so `proto.variadic()`
    // is impossible. The direct decay above fixes the argument type; also
    // verify the declared pointee defensively. The lvalue reference and the
    // standard receiver type are primary. The converted argument's category
    // and canonical type cross-check that binding, including derived objects.
    if proto.ret() != stream
        || pointee != QualType::new(TypeId::CHAR, Quals::CONST.bits())
        || object.value_category() != ValueCategory::LValue
        || ast.types.canonical(object.ty()) != os
    {
        return false;
    }
    // Do not certify an arbitrary proxy that converted to ostream&. For
    // derived objects sema records the standard derived-to-base conversion.
    if object.kind() == ExprKind::ImplicitCastExpr
        && (ast.exprs.cast_kind(lhs) != CastKind::DerivedToBase
            || ast.exprs.get(ast.exprs.operand(lhs)).kind() == ExprKind::ImplicitCastExpr)
    {
        return false;
    }
    let Some([ch, traits]) = class_args(ast, sm, os, "basic_ostream") else { return false };
    let ArgView::Type(traits) = traits.view() else { return false };
    *ch == TemplateArg::ty(QualType::CHAR)
        && class_args(ast, sm, traits, "char_traits")
            == Some(&[TemplateArg::ty(QualType::CHAR)][..])
}

fn class_args<'a>(
    ast: &'a Ast,
    sm: &SourceManager,
    ty: QualType,
    name: &str,
) -> Option<&'a [TemplateArg]> {
    let TypeView::Record(record) = ast.types.canonical_view(ty) else { return None };
    let (_, spec) = ast.spec_info(record)?;
    let primary = ast.decls.get(spec.template);
    // `spec_info` on a `TypeView::Record` always names its `ClassTemplate`.
    if ty.quals() != Quals::NONE
        || ast.symbols().as_str(primary.name().as_ident()?) != name
        || ![record, spec.template, spec.from]
            .into_iter()
            .all(|d| ast.redecls_of(d).all(|r| system_std(ast, sm, r, true)))
    {
        return None;
    }
    Some(ast.types.args(ast.types.canonical_args(spec.args)))
}

// The standard signature must be in ::std (or an inline namespace). The
// overload screen also covers members in classes and implementation namespaces.
pub(super) fn system_std(ast: &Ast, sm: &SourceManager, d: DeclId, direct: bool) -> bool {
    let decl = ast.decls.get(d);
    let loc = decl.loc();
    // Failed substitutions may mark losing library specializations invalid.
    // The TU screen checks their provenance too. The selected path alone
    // must name a direct std declaration. INVALID is a defensive check for
    // a recovered AST. A successful call selects a valid declaration.
    if (direct && decl.has(DeclFlags::INVALID))
        || !loc.is_valid()
        || !sm.is_in_system_header(loc)
        || !sm.is_in_system_header(sm.spelling_loc(loc))
    {
        return false;
    }
    let mut next = decl.ctx();
    while let Some(id) = next {
        let ctx = ast.decls.get(id);
        next = ctx.ctx();
        if ctx.kind() == DeclKind::Namespace {
            if next.is_some_and(|p| ast.decls.get(p).kind() == DeclKind::TranslationUnit) {
                return ctx.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == "std");
            }
            if direct && !ast.is_inline_namespace(id) {
                return false;
            }
        } else if direct && !matches!(ctx.kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            return false;
        }
    }
    false
}
