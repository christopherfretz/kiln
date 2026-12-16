//! D2 ([over.match.oper], [ostream.inserters.character]). Prove the
//! selected narrow stream inserter and exclude non-library overloads.
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind};
use kiln_ast::expr::{CastKind, ExprKind, StringKind, ValueCategory};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, Quals, TemplateArg, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType, TypeId};
use kiln_source::SourceManager;

pub(super) fn accepts(ast: &Ast, sm: &SourceManager, call: ExprId) -> bool {
    let exprs = &ast.exprs;
    let node = exprs.get(call);
    if node.kind() != ExprKind::CXXOperatorCallExpr
        || node.is_instantiation_dependent()
        || exprs.operator_call_op(call) != OverloadedOperator::LessLess
    {
        return false;
    }
    let mut args = ast.lists.iter::<ExprId>(exprs.call_args(call));
    let (Some(lhs), Some(rhs), None) = (args.next(), args.next(), args.next()) else {
        return false;
    };
    let callee = exprs.callee(call);
    if exprs.get(callee).kind() != ExprKind::ImplicitCastExpr
        || exprs.cast_kind(callee) != CastKind::FunctionToPointerDecay
    {
        return false;
    }
    let target = exprs.operand(callee);
    if exprs.get(target).kind() != ExprKind::DeclRefExpr
        || exprs.decl_ref_extra(target).is_some_and(|e| e.template_args.is_some())
        || exprs.get(rhs).kind() != ExprKind::ImplicitCastExpr
        || exprs.cast_kind(rhs) != CastKind::ArrayToPointerDecay
    {
        return false;
    }
    let literal = exprs.operand(rhs);
    if exprs.get(literal).kind() != ExprKind::StringLiteral
        || exprs.string_kind(literal) != StringKind::Ordinary
        || !inserter(ast, sm, exprs.decl(target), lhs)
    {
        return false;
    }

    // The selected route alone cannot exclude a losing array-reference
    // template. Check a superset of member, ordinary and ADL candidates,
    // including uninstantiated patterns and hidden friends. This may refuse
    // unrelated overloads elsewhere in the TU.
    let name = DeclName::operator(OverloadedOperator::LessLess);
    ast.decls.ids().all(|d| ast.decls.get(d).name() != name || system_std(ast, sm, d, false))
}

fn inserter(ast: &Ast, sm: &SourceManager, function: DeclId, lhs: ExprId) -> bool {
    let decl = ast.decls.get(function);
    let Some(data) = ast.decls.function(function) else { return false };
    let Some((_, spec)) = ast.spec_info(function) else { return false };
    if decl.kind() != DeclKind::Function
        || decl.name() != DeclName::operator(OverloadedOperator::LessLess)
        || data.spec.constexpr_kind() != ConstexprKind::None
        || data.spec.is_immediate()
        || spec.kind == SpecKind::ExplicitSpecialization
        || ast.decls.get(spec.template).kind() != DeclKind::FunctionTemplate
        || !system_std(ast, sm, function, true)
        || !system_std(ast, sm, spec.template, true)
    {
        return false;
    }
    let Some(ty) = decl.ty() else { return false };
    let TypeView::Function(proto) = ast.types.canonical_view(ty) else { return false };
    let &[stream, text] = ast.types.params(&proto) else { return false };
    let TypeView::LValueRef(os) = ast.types.canonical_view(stream) else { return false };
    let TypeView::Pointer(pointee) = ast.types.canonical_view(text) else { return false };
    let object = ast.exprs.get(lhs);
    if proto.variadic()
        || proto.ret() != stream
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
    if ty.quals() != Quals::NONE
        || primary.kind() != DeclKind::ClassTemplate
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
fn system_std(ast: &Ast, sm: &SourceManager, d: DeclId, direct: bool) -> bool {
    let decl = ast.decls.get(d);
    let loc = decl.loc();
    // Failed substitutions may mark losing library specializations invalid.
    // Their provenance still matters, but only the selected path must be valid.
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
