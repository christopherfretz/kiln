//! WP-5520 R2 and R3 ([over.call.object]). Prove a direct runtime decay at a
//! `CXXOperatorCallExpr` for `operator()` on a complete non-dependent class
//! type: either a sole non-template `operator()` (R2) or a sole member-template
//! `operator()` whose literal parameter is non-dependent `const char*` in the
//! template's own declaration (R3).
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind as D, DefinitionBits, FnStorage, TemplLinkKind,
};
use kiln_ast::expr::{CastKind, ExprKind as E};
use kiln_ast::ids::AttrId;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{BuiltinType, Quals, TypeView};
use kiln_ast::{Ast, DeclId, ExprId};

use super::RequalSession;

/// Memoized summary of `operator()` and surrogate conversion functions across a
/// complete class definition and all of its transitive base classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::requal::landing) enum CallOpFound {
    /// Neither this class nor any base declares `operator()` or a surrogate.
    None,
    /// Exactly one canonical `operator()` declaration exists across this class
    /// and all bases, with no surrogate conversion functions or templates.
    /// `virt_root` is `Some(v)` when every path to that declaration passes
    /// through virtual base definition `v` (so diamond inheritance shares one
    /// subobject).
    One { decl: DeclId, is_template: bool, virt_root: Option<DeclId> },
    /// Overloaded/hidden/ambiguous `operator()`, duplicate non-virtual base
    /// subobjects, surrogate conversion function/template, incomplete/dependent
    /// base, or unresolved using-declaration.
    Rejected,
}

pub(super) fn accepts(session: &RequalSession<'_, '_>, call: ExprId, i: usize) -> bool {
    let ast = session.ast;
    let x = &ast.exprs;
    if i == 0
        || x.get(call).kind() != E::CXXOperatorCallExpr
        || x.operator_call_op(call) != OverloadedOperator::Call
    {
        return false;
    }
    let param_idx = i - 1;

    let callee = x.callee(call);
    if x.get(callee).kind() != E::ImplicitCastExpr
        || x.cast_kind(callee) != CastKind::FunctionToPointerDecay
    {
        return false;
    }
    let target = x.operand(callee);
    if x.get(target).kind() != E::DeclRefExpr {
        return false;
    }
    let extra = x.decl_ref_extra(target);
    if extra.is_some_and(|e| e.template_args.is_some()) {
        return false;
    }
    let d = x.decl(target);
    let call_op_name = DeclName::operator(OverloadedOperator::Call);
    if ast.decls.get(d).kind() != D::CXXMethod || ast.decls.get(d).name() != call_op_name {
        return false;
    }

    let Some(obj) = ast.lists.at::<ExprId>(x.call_args(call), 0) else {
        return false;
    };
    let obj_ty = x.get(obj).ty();
    if ast.types.is_dependent(obj_ty) {
        return false;
    }
    let TypeView::Record(record) = ast.types.canonical_view(obj_ty) else {
        return false;
    };
    let Some(def) = ast.definition(record) else {
        return false;
    };
    if !eligible_class_context(ast, def) {
        return false;
    }

    let CallOpFound::One { decl: sole, is_template, .. } = call_op_class_summary(session, def)
    else {
        return false;
    };

    if let Some(found) = extra.and_then(|e| e.found_decl)
        && (ast.decls.get(found).kind() != D::UsingShadow
            || ast.using_target(found).is_none_or(|t| ast.first(t) != sole))
    {
        return false;
    }

    if is_template {
        // R3: sole member-template `operator()` with non-dependent `const char*`
        // parameter in the template's own declaration.
        let Some((_, spec)) = ast.spec_info(d) else {
            return false;
        };
        if ast.first(spec.template) != sole || spec.kind == SpecKind::ExplicitSpecialization {
            return false;
        }
        if has_template_constraints(ast, sole) {
            return false;
        }
        let Some(pat) = ast.template_info(sole).and_then(|info| info.pattern) else {
            return false;
        };
        call_op_method_ok(ast, pat, param_idx, true) && call_op_method_ok(ast, d, param_idx, false)
    } else {
        // R2: sole non-template `operator()` member function.
        if ast.first(d) != sole {
            return false;
        }
        if ast
            .spec_info(d)
            .is_some_and(|(_, spec)| ast.decls.get(spec.template).kind() == D::FunctionTemplate)
        {
            return false;
        }
        call_op_method_ok(ast, d, param_idx, false)
    }
}

/// Complete, non-lambda, non-local, non-pattern class context (allows concrete
/// class template specializations).
fn eligible_class_context(ast: &Ast, def: DeclId) -> bool {
    let Some(rec) = ast.decls.record(def) else {
        return false;
    };
    if !rec.defn.contains(DefinitionBits::COMPLETE)
        || rec.defn.contains(DefinitionBits::LAMBDA)
        || rec.lambda.is_some()
    {
        return false;
    }
    let mut ctx = Some(def);
    while let Some(c) = ctx {
        match ast.decls.get(c).kind() {
            D::TranslationUnit => return true,
            D::Namespace | D::LinkageSpec | D::Export => {}
            D::CXXRecord | D::ClassTemplateSpecialization => {
                let Some(r) = ast.decls.record(c) else {
                    return false;
                };
                if r.lambda.is_some()
                    || r.defn.contains(DefinitionBits::LAMBDA)
                    || matches!(
                        r.templ.get(),
                        Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                    )
                {
                    return false;
                }
            }
            _ => return false,
        }
        ctx = ast.decls.get(c).ctx();
    }
    false
}

fn call_op_class_summary(session: &RequalSession<'_, '_>, def: DeclId) -> CallOpFound {
    let ast = session.ast;
    let key = ast.first(def);
    if let Some(&cached) = session.landing.call_op_classes.borrow().get(&key) {
        return cached;
    }
    let summary = compute_call_op_class_summary(session, def);
    session.landing.call_op_classes.borrow_mut().insert(key, summary);
    summary
}

fn merge_found(acc: CallOpFound, next: CallOpFound) -> CallOpFound {
    match (acc, next) {
        (CallOpFound::Rejected, _) | (_, CallOpFound::Rejected) => CallOpFound::Rejected,
        (CallOpFound::None, other) | (other, CallOpFound::None) => other,
        (
            CallOpFound::One { decl: d1, is_template: t1, virt_root: v1 },
            CallOpFound::One { decl: d2, is_template: t2, virt_root: v2 },
        ) => {
            // Defense in depth: `v1.is_some()` only decides ill-formed
            // non-virtual diamonds where ambiguous derived-to-base conversion
            // is diagnosed first.
            if d1 == d2 && t1 == t2 && v1.is_some() && v1 == v2 {
                CallOpFound::One { decl: d1, is_template: t1, virt_root: v1 }
            } else {
                CallOpFound::Rejected
            }
        }
    }
}

fn compute_call_op_class_summary(session: &RequalSession<'_, '_>, def: DeclId) -> CallOpFound {
    let ast = session.ast;
    let Some(rec) = ast.decls.record(def) else {
        return CallOpFound::Rejected;
    };
    if !rec.defn.contains(DefinitionBits::COMPLETE)
        || rec.defn.contains(DefinitionBits::LAMBDA)
        || rec.lambda.is_some()
    {
        return CallOpFound::Rejected;
    }
    if super::friends::index(session).refuses(
        ast,
        def,
        DeclName::operator(OverloadedOperator::Call),
    ) {
        return CallOpFound::Rejected;
    }

    let mut found = CallOpFound::None;

    for base in ast.decls.bases(def, &ast.lists) {
        if base.pack_expansion || ast.types.is_dependent(base.ty) {
            return CallOpFound::Rejected;
        }
        let TypeView::Record(base_rec) = ast.types.canonical_view(base.ty) else {
            return CallOpFound::Rejected;
        };
        let Some(base_def) = ast.definition(base_rec) else {
            return CallOpFound::Rejected;
        };
        let sub = call_op_class_summary(session, base_def);
        let lifted = match sub {
            CallOpFound::None => CallOpFound::None,
            CallOpFound::Rejected => return CallOpFound::Rejected,
            CallOpFound::One { decl, is_template, virt_root } => CallOpFound::One {
                decl,
                is_template,
                virt_root: virt_root.or_else(|| base.is_virtual.then_some(ast.first(base_def))),
            },
        };
        found = merge_found(found, lifted);
        if found == CallOpFound::Rejected {
            return CallOpFound::Rejected;
        }
    }

    scan_class_members(ast, def, found)
}

fn scan_class_members(ast: &Ast, def: DeclId, mut found: CallOpFound) -> CallOpFound {
    let call_op_name = DeclName::operator(OverloadedOperator::Call);
    let mut using_targets: Vec<DeclId> = Vec::new();
    let mut own_seen: Option<DeclId> = None;

    for m in ast.members(def) {
        let node = ast.decls.get(m);
        let kind = node.kind();
        match kind {
            D::CXXConversion => {
                if is_surrogate_conversion(ast, m) {
                    return CallOpFound::Rejected;
                }
            }
            D::FunctionTemplate => {
                if ast
                    .template_info(m)
                    .and_then(|info| info.pattern)
                    .is_some_and(|pat| ast.decls.get(pat).kind() == D::CXXConversion)
                {
                    return CallOpFound::Rejected;
                }
                if node.name() == call_op_name {
                    let first = ast.first(m);
                    if own_seen != Some(first) {
                        own_seen = Some(first);
                        found = merge_found(
                            found,
                            CallOpFound::One { decl: first, is_template: true, virt_root: None },
                        );
                        if found == CallOpFound::Rejected {
                            return CallOpFound::Rejected;
                        }
                    }
                }
            }
            D::CXXMethod if node.name() == call_op_name => {
                let first = ast.first(m);
                if own_seen != Some(first) {
                    own_seen = Some(first);
                    found = merge_found(
                        found,
                        CallOpFound::One { decl: first, is_template: false, virt_root: None },
                    );
                    if found == CallOpFound::Rejected {
                        return CallOpFound::Rejected;
                    }
                }
            }
            D::UnresolvedUsingValue if node.name() == call_op_name => {
                return CallOpFound::Rejected;
            }
            D::Using if node.name() == call_op_name => {
                if ast.using_shadows(m).len() == 0 {
                    return CallOpFound::Rejected;
                }
            }
            D::UsingShadow if node.name() == call_op_name => {
                let Some(t) = ast.using_target(m) else {
                    return CallOpFound::Rejected;
                };
                using_targets.push(ast.first(t));
            }
            _ => {}
        }
    }

    if !using_targets.is_empty() {
        let CallOpFound::One { decl, .. } = found else {
            return CallOpFound::Rejected;
        };
        if using_targets.iter().any(|&t| t != decl) {
            return CallOpFound::Rejected;
        }
    }

    found
}

/// True if conversion function `m` converts to a pointer or reference to a
/// function (or a reference to pointer to function, or dependent type), which
/// could form a surrogate call function ([over.call.object]/2).
fn is_surrogate_conversion(ast: &Ast, m: DeclId) -> bool {
    let Some(ty) = ast.decls.get(m).ty() else {
        return true;
    };
    let TypeView::Function(proto) = ast.types.canonical_view(ty) else {
        return true;
    };
    let mut ret = proto.ret();
    if ast.types.is_dependent(ret) {
        return true;
    }
    match ast.types.canonical_view(ret) {
        TypeView::LValueRef(inner) | TypeView::RValueRef(inner) => ret = inner,
        _ => {}
    }
    if let TypeView::Pointer(inner) = ast.types.canonical_view(ret) {
        ret = inner;
    }
    matches!(ast.types.canonical_view(ret), TypeView::Function(_))
}

fn has_template_constraints(ast: &Ast, tmpl: DeclId) -> bool {
    ast.redecls_of(tmpl).any(|tr| {
        let Some(info) = ast.template_info(tr) else {
            return true;
        };
        if info.constraint.is_some() {
            return true;
        }
        let pl = ast.templates.param_list(info.params);
        if pl.requires.is_some() {
            return true;
        }
        ast.lists.iter::<DeclId>(pl.params).any(|tp| {
            let Some(parm) = ast.template_parm(tp) else {
                return true;
            };
            if parm.constraint.is_some()
                || parm.params.is_some_and(|sub| ast.templates.param_list(sub).requires.is_some())
            {
                return true;
            }
            ast.decls.get(tp).ty().is_some_and(|ty| {
                matches!(ast.types.canonical_view(ty), TypeView::Auto { concept: Some(_), .. })
            })
        })
    })
}

fn call_op_method_ok(ast: &Ast, d: DeclId, param_idx: usize, require_non_dependent: bool) -> bool {
    let single = ast.first(d) == ast.latest(d);
    ast.redecls_of(d).all(|r| {
        let Some(f) = ast.decls.function(r) else {
            return false;
        };
        let mut has_format = false;
        if f.spec.has_explicit_object()
            || f.spec.storage() == FnStorage::Static
            || f.spec.is_deleted()
            || f.spec.constexpr_kind() != ConstexprKind::None
            || f.spec.is_immediate()
            || f.spec.immediate_escalating()
            || ast.decls.get(r).has(DeclFlags::INVALID)
            || ast.templates.trailing_requires.get(r).is_some()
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
        if has_format {
            return false;
        }
        let mut target_param = None;
        for (idx, p) in ast.lists.iter::<DeclId>(f.params).enumerate() {
            let Some(ty) = ast.decls.get(p).ty() else {
                return false;
            };
            if idx < param_idx {
                if matches!(ast.types.canonical_view(ty), TypeView::PackExpansion { .. }) {
                    return false;
                }
            } else if idx == param_idx {
                target_param = Some(ty);
                break;
            }
        }
        let Some(ty) = target_param else {
            return false;
        };
        // Defense in depth: implied by the canonical `const char*` check below
        // because no dependent pattern type canonicalizes to `const char*`.
        if require_non_dependent && ast.types.is_dependent(ty) {
            return false;
        }
        let TypeView::Pointer(pointee) = ast.types.canonical_view(ty) else {
            return false;
        };
        ast.types.builtin(pointee) == Some(BuiltinType::Char)
            && ast.types.effective_quals(pointee) == Quals::CONST
    })
}
