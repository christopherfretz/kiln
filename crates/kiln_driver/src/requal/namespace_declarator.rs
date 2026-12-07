//! Forms for a qualified namespace function or variable declarator.

use std::cell::RefCell;
use std::collections::HashSet;

use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{
    ArgListId, ExprId, NnsId, QualType, TemplateNameId, TemplateParamListId, TypeId,
};
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef};
use kiln_ast::types::{ArgView, ExcSpec, Nns, TemplateName, TypeFlags, TypeOfOperand, TypeView};
use kiln_ast::written_refs::{
    QualLink, REF_BUILTIN, REF_DEPENDENT, RefLookup, RefRole, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::{Loc, SourceManager};

use super::in_place::namespace_parent;
use super::member::{check_return_type, declarator_edit};
use super::position::contains;
use super::{
    MemberDeclaratorEdit, MemberDeclaratorForm, NamespaceSpelling, RequalReason, RequalSession,
    check_namespace_spelling_impl, written_name,
};

/// Certifies one form of a kept, qualified namespace function or variable
/// declarator under a counterfactual. Supply the terminal declarator-id row
/// and the number of prefix components to replace, as for [`crate::respell_admissible`].
/// A trailing return rechecks every relocated type name after re-entry.
///
/// # Errors
/// The source shape, original owner, proposed namespace path or return-type
/// bindings cannot be certified.
pub fn respell_namespace_declarator_admissible(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    form: MemberDeclaratorForm,
) -> Result<MemberDeclaratorEdit, RequalReason> {
    use RequalReason as R;

    let declarator = NamespaceDeclarator::new(session, id)?;
    let extent = declarator.extent(session)?;
    let original = written_name(session, id, declarator.row)?;
    let lookup = session.edited_lookup()?;
    if lookup.edit_site(original.start, declarator.lexical).map_err(|_| R::NoEvidence)?
        != original.start
    {
        return Err(R::UnsupportedForm);
    }

    declarator_edit(
        session,
        (declarator.declaration, declarator.row, extent),
        form,
        || {
            let rooted = form != MemberDeclaratorForm::Unrooted;
            check_namespace_spelling_impl(
                session,
                id,
                replaced,
                target,
                rooted,
                NamespaceSpelling::ShapedNamespace { boundary: !rooted },
            )
        },
        |at| {
            let mut qualifier = lookup
                .path(target)
                .map_err(|_| R::TrailingReturnLookup)?
                .ok_or(R::TrailingReturnLookup)?;
            qualifier.extend_from_slice(&original.qualifier[usize::from(replaced)..]);
            let owner = lookup
                .lookup(
                    original.start,
                    declarator.lexical,
                    &qualifier,
                    true,
                    original.name,
                    LookupKind::Ordinary,
                )
                .map_err(|_| R::TrailingReturnLookup)?
                .and_then(|found| found.namespace)
                .ok_or(R::TrailingReturnLookup)?;
            check_return_type(session, extent, at, |name, expected| {
                name.verify_reentry(session, (declarator.declaration, owner), at, expected)
            })
        },
    )
}

pub(super) struct NamespaceDeclarator<'a> {
    pub(super) declaration: DeclId,
    pub(super) owner: DeclId,
    pub(super) lexical: DeclId,
    pub(super) row: &'a WrittenRef,
}

impl<'a> NamespaceDeclarator<'a> {
    pub(super) fn new(
        session: &RequalSession<'a, '_>,
        id: WrittenRefId,
    ) -> Result<Self, RequalReason> {
        use RequalReason as R;
        let ast = session.ast;
        let refs = &ast.written_refs;
        let row = refs.slice(id.index()..id.index() + 1).first().ok_or(R::NoNameToken)?;
        if row.role != RefRole::Redecl {
            return Err(R::DeclarativeRow);
        }
        let declaration = refs.declared(id).ok_or(R::DeclaratorId)?;
        let decl = ast.decls.get(declaration);
        if decl.kind() == DeclKind::Friend || decl.misc().friend() != FriendKind::None {
            return Err(R::FriendMemberDeclarator);
        }
        if !matches!(decl.kind(), DeclKind::Function | DeclKind::Var) {
            return Err(R::UnsupportedForm);
        }
        let owner = namespace_parent(ast, declaration, false).ok_or(R::NotNamespaceMember)?;
        let lexical = namespace_parent(ast, declaration, true).ok_or(R::DeclaratorId)?;
        if owner == ast.tu {
            return Err(R::DeclaratorId);
        }
        Ok(Self { declaration, owner, lexical, row })
    }

    pub(super) fn extent(
        &self,
        session: &RequalSession<'_, '_>,
    ) -> Result<DeclExtent, RequalReason> {
        let extent = *session.ast.decl_extent(self.declaration).ok_or(RequalReason::NoEvidence)?;
        extent.qual.is_valid().then_some(extent).ok_or(RequalReason::DeclaratorId)
    }
}

const SIG_DEPTH_LIMIT: u32 = 64;

/// Session-wide positive memoization for own-signature verification so DAG
/// references (such as chained `constexpr` constants or repeated templates)
/// verify in linear time instead of exponential tree traversals.
#[derive(Default)]
pub(super) struct SigMemo {
    vars: HashSet<DeclId>,
    alias_templates: HashSet<DeclId>,
    class_defaults: HashSet<(DeclId, Option<usize>)>,
}

/// Per-query cycle guard and verified-type set for one signature check.
#[derive(Default)]
struct SigActive {
    vars: HashSet<DeclId>,
    aliases: HashSet<DeclId>,
    class_defaults: HashSet<(DeclId, Option<usize>)>,
    verified_types: HashSet<(DeclId, Option<DeclId>, TypeId)>,
}

#[derive(Clone, Copy)]
struct SigCtx<'s, 'a, 'b> {
    session: &'s RequalSession<'a, 'b>,
    lookup: &'s NamespaceLookupAt<'a, 'b>,
    active: &'s RefCell<SigActive>,
    declared: DeclId,
    template: Option<DeclId>,
}

/// Verifies that a kept namespace-scope function or function-template
/// declarator's own signature keeps its exact meaning under the active
/// counterfactual (`[dcl.meaning.general]`, `[basic.lookup.general]`,
/// `[basic.lookup.argdep]`, `[temp.dep.candidate]`).
pub(super) fn check_declarator_own_signature<'a, 'b>(
    session: &RequalSession<'a, 'b>,
    lookup: &NamespaceLookupAt<'a, 'b>,
    member: Option<DeclId>,
    id: WrittenRefId,
    row: &WrittenRef,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if session.cf.is_empty()
        || member.is_some()
        || !matches!(row.role, RefRole::Redecl | RefRole::SpecTarget)
    {
        return Ok(());
    }
    let ast = session.ast;
    let sm = session.sm;
    let refs = &ast.written_refs;
    let declared = refs.declared(id).ok_or(R::NoEvidence)?;
    let template = ast.described_template(declared);
    let is_fn =
        matches!(ast.decls.get(declared).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
            || template.is_some_and(|t| {
                matches!(ast.decls.get(t).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
            });
    if !is_fn {
        return Ok(());
    }

    let extent = ast
        .decl_extents
        .rows_of(declared)
        .find(|e| e.name.lo == row.range.lo)
        .or_else(|| ast.decl_extents.rows_of(declared).find(|e| contains(sm, e.name, row.range.lo)))
        .ok_or(R::NoEvidence)?;
    if !extent.full.is_valid() {
        return Err(R::NoEvidence);
    }

    let sig_end = if extent.body.is_valid() { extent.body.lo } else { extent.full.hi };
    if lookup.ends_before_edit_front(sig_end) {
        return Ok(());
    }

    if ast.decls.function(declared).is_some_and(|f| f.spec.return_deduced()) {
        return Err(R::SignatureUnstable);
    }

    let active = RefCell::new(SigActive::default());
    let ctx = SigCtx { session, lookup, active: &active, declared, template };
    let fn_ty = ast
        .decls
        .written_decl_type(declared)
        .or_else(|| ast.decls.get(declared).ty())
        .ok_or(R::SignatureUnstable)?;
    check_sig_type(ctx, fn_ty, 0)?;

    if let Some(t) = template
        && let Some(info) = ast.template_info(t)
    {
        check_sig_template_params(ctx, info.params, 0)?;
    }
    if let Some(&req) = ast.templates.trailing_requires.get(declared) {
        check_sig_expr(ctx, req, 0)?;
    }

    check_sig_written_refs(ctx, id, *extent)
}

fn check_sig_written_refs(
    ctx: SigCtx<'_, '_, '_>,
    declarator_id: WrittenRefId,
    extent: DeclExtent,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let sm = ctx.session.sm;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);

    if (extent.own.is_valid() && (!extent.own.lo.is_file() || !extent.own.hi.is_file()))
        || (extent.body.is_valid() && (!extent.body.lo.is_file() || !extent.body.hi.is_file()))
        || (extent.specs_end.is_valid() && !extent.specs_end.is_file())
    {
        return Err(R::SignatureUnstable);
    }
    let Some(refs_in_span) = ctx.session.written_refs_in(extent.full) else {
        return Err(R::SignatureUnstable);
    };

    for &(at, row_id) in refs_in_span {
        let wref = refs.get(row_id);
        if !in_signature_span(sm, extent, at) || in_default_arg(ast, sm, wref, at) {
            continue;
        }
        if row_id == declarator_id || ctx.session.written_terminal(row_id) == declarator_id {
            continue;
        }
        let Some(entity) = wref.entity else {
            if wref.flags & REF_BUILTIN != 0
                || (wref.flags & REF_DEPENDENT != 0
                    && qualifier_rooted_in_local_tparam(ast, row_id, ctx.declared, ctx.template))
            {
                continue;
            }
            return Err(R::SignatureUnstable);
        };
        if local_to(ast, entity, ctx.declared, ctx.template) {
            continue;
        }
        if matches!(wref.role, RefRole::Redecl | RefRole::SpecTarget) {
            return Err(R::SignatureUnstable);
        }
        if wref.role == RefRole::Nns {
            let term_id = ctx.session.written_terminal(row_id);
            let term = refs.get(term_id);
            if term_id != row_id && term.flags & REF_DEPENDENT == 0 {
                continue;
            }
        }
        if wref.how == RefLookup::Member || is_class_qualified(ast, wref) {
            check_sig_member_ref(ctx, row_id, wref, entity, 0)?;
            continue;
        }
        check_namespace_spelling_impl(
            ctx.session,
            row_id,
            0,
            tu,
            false,
            NamespaceSpelling::Ordinary { declarative: true },
        )
        .map_err(|_| R::SignatureUnstable)?;
        check_sig_entity_stable(ctx, entity, 0)?;
    }
    Ok(())
}

fn is_class_qualified(ast: &Ast, wref: &WrittenRef) -> bool {
    let QualLink::Entry(prev) = wref.qualifier.link() else {
        return false;
    };
    let Some(entity) = ast.written_refs.get(prev).entity else {
        return false;
    };
    let target = ast.strip_shadow(entity);
    !matches!(ast.decls.get(target).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
}

fn check_sig_member_ref(
    ctx: SigCtx<'_, '_, '_>,
    row_id: WrittenRefId,
    wref: &WrittenRef,
    entity: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);

    let mut cur = row_id;
    let mut steps = 0u32;
    while refs.get(cur).how == RefLookup::Member || is_class_qualified(ast, refs.get(cur)) {
        steps += 1;
        if steps > SIG_DEPTH_LIMIT {
            return Err(R::SignatureUnstable);
        }
        let QualLink::Entry(prev) = refs.get(cur).qualifier.link() else {
            return Err(R::SignatureUnstable);
        };
        if prev.index() >= cur.index() {
            return Err(R::SignatureUnstable);
        }
        cur = prev;
    }

    let lead = refs.get(cur);
    let Some(lead_entity) = lead.entity else {
        return Err(R::SignatureUnstable);
    };
    if local_to(ast, lead_entity, ctx.declared, ctx.template) {
        return Ok(());
    }
    check_namespace_spelling_impl(
        ctx.session,
        cur,
        0,
        tu,
        false,
        NamespaceSpelling::Ordinary { declarative: true },
    )
    .map_err(|_| R::SignatureUnstable)?;
    check_sig_entity_stable(ctx, lead_entity, depth + 1)?;

    let owner = ast.decls.get(entity).ctx().ok_or(R::SignatureUnstable)?;
    if is_in_specialization(ast, owner) {
        return Err(R::SignatureUnstable);
    }
    let owner_def = ast.definition(owner).unwrap_or(owner);
    if !ctx.lookup.before_edit_front(owner_def) || !ctx.lookup.before_edit_front(entity) {
        return Err(R::SignatureUnstable);
    }
    if wref.flags & REF_DEPENDENT != 0 {
        return Err(R::SignatureUnstable);
    }
    check_sig_entity_stable(ctx, entity, depth + 1)
}

fn check_sig_entity_stable(
    ctx: SigCtx<'_, '_, '_>,
    entity: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let lookup = ctx.lookup;
    let target = ast.strip_shadow(entity);
    match ast.decls.get(target).kind() {
        DeclKind::CXXRecord | DeclKind::Enum => {
            (!is_in_specialization(ast, target)).then_some(()).ok_or(R::SignatureUnstable)
        }
        DeclKind::Namespace | DeclKind::NamespaceAlias => Ok(()),
        DeclKind::ClassTemplate => {
            if template_has_constraints(ast, target) {
                return Err(R::SignatureUnstable);
            }
            if !all_redecls_before_edit_front(ast, lookup, target)
                && (template_has_defaults(ast, target) || template_has_non_type_params(ast, target))
            {
                Err(R::SignatureUnstable)
            } else {
                Ok(())
            }
        }
        DeclKind::TypeAliasTemplate => check_identity_only_alias_template(ctx, target, depth + 1),
        DeclKind::Typedef | DeclKind::TypeAlias => {
            lookup.decl_stable(target).then_some(()).ok_or(R::SignatureUnstable)
        }
        DeclKind::Var => check_sig_var_stable(ctx, target, depth),
        _ => all_redecls_before_edit_front(ast, lookup, target)
            .then_some(())
            .ok_or(R::SignatureUnstable),
    }
}

fn all_redecls_before_edit_front(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    target: DeclId,
) -> bool {
    ast.redecls_of(target).all(|r| lookup.before_edit_front(r))
}

fn is_namespace_scope(ast: &Ast, decl: DeclId) -> bool {
    ast.decls.lexical_ctx(decl).is_some_and(|c| {
        matches!(
            ast.decls.get(c).kind(),
            DeclKind::Namespace
                | DeclKind::TranslationUnit
                | DeclKind::LinkageSpec
                | DeclKind::Export
        )
    })
}

fn is_in_specialization(ast: &Ast, decl: DeclId) -> bool {
    let mut cur = Some(decl);
    for _ in 0..SIG_DEPTH_LIMIT {
        let Some(c) = cur else { return false };
        if ast.described_template(c).is_some() {
            return true;
        }
        match ast.decls.get(c).kind() {
            DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization => return true,
            DeclKind::Namespace | DeclKind::TranslationUnit => return false,
            _ => {}
        }
        cur = ast.decls.get(c).ctx();
    }
    true
}

fn cf_touches_decl(
    ast: &Ast,
    cf: &kiln_ast::ns_lookup::NsCounterfactual<'_>,
    decl: DeclId,
) -> bool {
    let first = ast.first(decl);
    cf.add.iter().any(|&(_, item)| ast.first(item) == first)
        || cf.remove.iter().any(|&(_, item)| ast.first(item) == first)
}

fn check_sig_var_stable(
    ctx: SigCtx<'_, '_, '_>,
    target: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let first = ctx.session.ast.first(target);
    if ctx.session.sig_memo.borrow().vars.contains(&first) {
        return Ok(());
    }
    if !ctx.active.borrow_mut().vars.insert(first) {
        return Err(R::SignatureUnstable);
    }
    let res = check_sig_var_stable_inner(ctx, target, depth);
    ctx.active.borrow_mut().vars.remove(&first);
    if res.is_ok() {
        ctx.session.sig_memo.borrow_mut().vars.insert(first);
    }
    res
}

fn check_sig_var_stable_inner(
    ctx: SigCtx<'_, '_, '_>,
    target: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);

    if cf_touches_decl(ast, ctx.session.cf, target) {
        return Err(R::SignatureUnstable);
    }
    if all_redecls_before_edit_front(ast, ctx.lookup, target) {
        return Ok(());
    }
    if ast.described_template(target).is_some() {
        return Err(R::SignatureUnstable);
    }

    for r in ast.redecls_of(target) {
        if ctx.lookup.before_edit_front(r) {
            continue;
        }
        if !is_namespace_scope(ast, r) || ctx.lookup.in_renamed_opening(r).unwrap_or(true) {
            return Err(R::SignatureUnstable);
        }
        let ext = *ast.decl_extent(r).ok_or(R::SignatureUnstable)?;
        if !ext.full.is_valid() || ext.qual.is_valid() {
            return Err(R::SignatureUnstable);
        }
        let var_ctx = SigCtx { declared: r, template: None, ..ctx };
        let ty = ast
            .decls
            .written_decl_type(r)
            .or_else(|| ast.decls.get(r).ty())
            .ok_or(R::SignatureUnstable)?;
        check_sig_type(var_ctx, ty, depth + 1)?;
        if let Some(init) = ast.decls.var(r).and_then(|v| v.init) {
            check_sig_expr(var_ctx, init, depth + 1)?;
        }
        let Some(refs_in_span) = ctx.session.written_refs_in(ext.full) else {
            return Err(R::SignatureUnstable);
        };
        for &(_, row_id) in refs_in_span {
            let wref = refs.get(row_id);
            if wref.role == RefRole::Redecl && refs.declared(row_id) == Some(r) {
                continue;
            }
            let Some(entity) = wref.entity else {
                if wref.flags & REF_BUILTIN != 0 {
                    continue;
                }
                return Err(R::SignatureUnstable);
            };
            if matches!(wref.role, RefRole::Redecl | RefRole::SpecTarget) {
                return Err(R::SignatureUnstable);
            }
            if wref.role == RefRole::Nns {
                let term_id = ctx.session.written_terminal(row_id);
                let term = refs.get(term_id);
                if term_id != row_id && term.flags & REF_DEPENDENT == 0 {
                    continue;
                }
            }
            if wref.how == RefLookup::Member || is_class_qualified(ast, wref) {
                check_sig_member_ref(var_ctx, row_id, wref, entity, depth + 1)?;
                continue;
            }
            check_namespace_spelling_impl(
                ctx.session,
                row_id,
                0,
                tu,
                false,
                NamespaceSpelling::Ordinary { declarative: true },
            )
            .map_err(|_| R::SignatureUnstable)?;
            check_sig_entity_stable(var_ctx, entity, depth + 1)?;
        }
    }
    Ok(())
}

fn template_has_defaults(ast: &Ast, target: DeclId) -> bool {
    ast.redecls_of(target).any(|d| {
        let Some(info) = ast.template_info(d) else { return false };
        let params = ast.templates.param_list(info.params);
        ast.lists.iter::<DeclId>(params.params).any(|p| {
            ast.templates.defaults.contains(p) || ast.templates.inherited_defaults.contains(p)
        })
    })
}

fn template_has_constraints(ast: &Ast, target: DeclId) -> bool {
    ast.redecls_of(target).any(|d| {
        let Some(info) = ast.template_info(d) else { return false };
        param_list_has_constraints(ast, info.params)
    })
}

fn template_has_non_type_params(ast: &Ast, target: DeclId) -> bool {
    ast.redecls_of(target).any(|d| {
        let Some(info) = ast.template_info(d) else { return false };
        let params = ast.templates.param_list(info.params);
        ast.lists
            .iter::<DeclId>(params.params)
            .any(|p| ast.decls.get(p).kind() != DeclKind::TemplateTypeParm)
    })
}

fn param_list_has_constraints(ast: &Ast, params: TemplateParamListId) -> bool {
    let list = ast.templates.param_list(params);
    list.requires.is_some()
        || ast
            .lists
            .iter::<DeclId>(list.params)
            .any(|p| ast.template_parm(p).is_some_and(|pi| pi.constraint.is_some()))
}

fn param_list_has_defaults_or_constraints(ast: &Ast, params: TemplateParamListId) -> bool {
    if param_list_has_constraints(ast, params) {
        return true;
    }
    let list = ast.templates.param_list(params);
    ast.lists
        .iter::<DeclId>(list.params)
        .any(|p| ast.templates.defaults.contains(p) || ast.templates.inherited_defaults.contains(p))
}

fn args_has_pack_or_expansion(ast: &Ast, args: ArgListId) -> bool {
    if ast.types.arg_list_flags(args).contains(TypeFlags::UNEXPANDED_PACK) {
        return true;
    }
    ast.types.args(args).iter().any(|arg| match arg.view() {
        ArgView::Pack(_) | ArgView::TemplateExpansion { .. } => true,
        ArgView::Type(t) => matches!(ast.types.view(t.ty()), TypeView::PackExpansion { .. }),
        ArgView::Expr { expr, .. } => ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr,
        _ => false,
    })
}

fn check_all_params_explicit_no_packs(
    ast: &Ast,
    tmpl: DeclId,
    args: ArgListId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if args_has_pack_or_expansion(ast, args) {
        return Err(R::SignatureUnstable);
    }
    let info = ast.template_info(tmpl).ok_or(R::SignatureUnstable)?;
    let list = ast.templates.param_list(info.params);
    let mut param_count = 0usize;
    for p in ast.lists.iter::<DeclId>(list.params) {
        if ast.template_parm(p).is_none_or(|pi| pi.pack) {
            return Err(R::SignatureUnstable);
        }
        param_count += 1;
    }
    (ast.types.args(args).len() == param_count).then_some(()).ok_or(R::SignatureUnstable)
}

fn check_all_non_pack_params_explicit(
    ast: &Ast,
    tmpl: DeclId,
    args: ArgListId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if args_has_pack_or_expansion(ast, args) {
        return Err(R::SignatureUnstable);
    }
    let info = ast.template_info(tmpl).ok_or(R::SignatureUnstable)?;
    let list = ast.templates.param_list(info.params);
    let mut non_pack_count = 0usize;
    for p in ast.lists.iter::<DeclId>(list.params) {
        if !ast.template_parm(p).is_some_and(|pi| pi.pack) {
            non_pack_count += 1;
        }
    }
    (ast.types.args(args).len() >= non_pack_count).then_some(()).ok_or(R::SignatureUnstable)
}

fn unwrap_template_name(
    ast: &Ast,
    mut name: TemplateNameId,
    check_nns: &mut impl FnMut(NnsId) -> Result<(), RequalReason>,
) -> Result<TemplateName, RequalReason> {
    use RequalReason as R;
    for _ in 0..SIG_DEPTH_LIMIT {
        match ast.types.template_name_view(name) {
            TemplateName::Qualified { nns, underlying, .. } => {
                check_nns(nns)?;
                name = underlying;
            }
            TemplateName::Using { underlying, .. } => {
                name = underlying;
            }
            other => return Ok(other),
        }
    }
    Err(R::SignatureUnstable)
}

fn check_namespace_only_nns(ast: &Ast, mut nns: NnsId, depth: u32) -> Result<(), RequalReason> {
    use RequalReason as R;
    let mut d = depth;
    while d < SIG_DEPTH_LIMIT {
        d += 1;
        match ast.types.nns_view(nns) {
            Nns::Global => return Ok(()),
            Nns::Namespace { prefix: None, .. } | Nns::NamespaceAlias { prefix: None, .. } => {
                return Ok(());
            }
            Nns::Namespace { prefix: Some(p), .. }
            | Nns::NamespaceAlias { prefix: Some(p), .. } => nns = p,
            Nns::Type { .. } | Nns::Identifier { .. } | Nns::Splice(_) => {
                return Err(R::SignatureUnstable);
            }
        }
    }
    Err(R::SignatureUnstable)
}

/// Allows an alias template only when it is frozen before the edit front,
/// unconstrained, has only non-pack type parameters with no defaults, and
/// expands strictly to an identity-only type (no `decltype`, expressions,
/// dependent members, or instantiation-time ADL/operator lookup:
/// `[temp.dep.candidate]`, `[basic.lookup.argdep]`).
fn check_identity_only_alias_template(
    ctx: SigCtx<'_, '_, '_>,
    tmpl: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let first = ctx.session.ast.first(tmpl);
    if ctx.session.sig_memo.borrow().alias_templates.contains(&first) {
        return Ok(());
    }
    if !ctx.active.borrow_mut().aliases.insert(first) {
        return Err(R::SignatureUnstable);
    }
    let res = check_identity_only_alias_template_inner(ctx, tmpl, depth);
    ctx.active.borrow_mut().aliases.remove(&first);
    if res.is_ok() {
        ctx.session.sig_memo.borrow_mut().alias_templates.insert(first);
    }
    res
}

fn check_identity_only_alias_template_inner(
    ctx: SigCtx<'_, '_, '_>,
    tmpl: DeclId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let lookup = ctx.lookup;
    if ast.decls.get(tmpl).kind() != DeclKind::TypeAliasTemplate
        || !all_redecls_before_edit_front(ast, lookup, tmpl)
        || !is_namespace_scope(ast, tmpl)
    {
        return Err(R::SignatureUnstable);
    }
    let info = ast.template_info(tmpl).ok_or(R::SignatureUnstable)?;
    let list = ast.templates.param_list(info.params);
    if list.requires.is_some() {
        return Err(R::SignatureUnstable);
    }
    for p in ast.lists.iter::<DeclId>(list.params) {
        if ast.decls.get(p).kind() != DeclKind::TemplateTypeParm
            || ast.templates.defaults.contains(p)
            || ast.templates.inherited_defaults.contains(p)
            || ast.template_parm(p).is_none_or(|pi| pi.pack || pi.constraint.is_some())
        {
            return Err(R::SignatureUnstable);
        }
    }
    let pattern = info.pattern.ok_or(R::SignatureUnstable)?;
    let underlying = ast.decls.typedef(pattern).ok_or(R::SignatureUnstable)?.underlying;
    check_identity_only_type_pattern(ctx, underlying, info.params, None, depth + 1)
}

/// Verifies that every used default template argument of a pre-front,
/// namespace-scope, unconstrained class template is strictly identity-only
/// (e.g. `std::allocator<T>`, `std::default_delete<T>`, `std::less<K>`,
/// `std::allocator<std::pair<const K, V>>`, or an identity-only alias
/// template), free of `decltype`, expressions, member lookup, or
/// instantiation-time ADL (`[temp.dep.candidate]`, `[basic.lookup.argdep]`).
///
/// When `omitted_from` is `Some(n)`, every non-pack parameter at index `>= n`
/// must supply an identity-only type default. When `None` (pack expansion or
/// template-template argument), every parameter with a default must do so.
fn check_class_template_defaults_identity_only(
    ctx: SigCtx<'_, '_, '_>,
    tmpl: DeclId,
    omitted_from: Option<usize>,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let first = ctx.session.ast.first(tmpl);
    let key = (first, omitted_from);
    if ctx.session.sig_memo.borrow().class_defaults.contains(&key) {
        return Ok(());
    }
    if !ctx.active.borrow_mut().class_defaults.insert(key) {
        return Err(R::SignatureUnstable);
    }
    let res = check_class_template_defaults_identity_only_inner(ctx, tmpl, omitted_from, depth);
    ctx.active.borrow_mut().class_defaults.remove(&key);
    if res.is_ok() {
        ctx.session.sig_memo.borrow_mut().class_defaults.insert(key);
    }
    res
}

fn check_class_template_defaults_identity_only_inner(
    ctx: SigCtx<'_, '_, '_>,
    tmpl: DeclId,
    omitted_from: Option<usize>,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let lookup = ctx.lookup;
    if ast.decls.get(tmpl).kind() != DeclKind::ClassTemplate
        || !all_redecls_before_edit_front(ast, lookup, tmpl)
        || !is_namespace_scope(ast, tmpl)
        || template_has_constraints(ast, tmpl)
    {
        return Err(R::SignatureUnstable);
    }
    let info = ast.template_info(tmpl).ok_or(R::SignatureUnstable)?;
    let list = ast.templates.param_list(info.params);
    for (idx, p) in ast.lists.iter::<DeclId>(list.params).enumerate() {
        let is_pack = ast.template_parm(p).is_none_or(|pi| pi.pack);
        let mut has_any_default = false;
        for redecl in ast.redecls_of(tmpl) {
            let rinfo = ast.template_info(redecl).ok_or(R::SignatureUnstable)?;
            let rlist = ast.templates.param_list(rinfo.params);
            let rp = ast.lists.iter::<DeclId>(rlist.params).nth(idx).ok_or(R::SignatureUnstable)?;
            if ast.templates.defaults.contains(rp) || ast.templates.inherited_defaults.contains(rp)
            {
                has_any_default = true;
            }
        }
        if is_pack {
            if has_any_default {
                return Err(R::SignatureUnstable);
            }
            continue;
        }
        let need_check = match omitted_from {
            Some(n) => idx >= n,
            None => has_any_default,
        };
        if !need_check {
            continue;
        }
        if ast.decls.get(p).kind() != DeclKind::TemplateTypeParm {
            return Err(R::SignatureUnstable);
        }
        let mut found_default = false;
        for redecl in ast.redecls_of(tmpl) {
            let rinfo = ast.template_info(redecl).ok_or(R::SignatureUnstable)?;
            let rlist = ast.templates.param_list(rinfo.params);
            let rp = ast.lists.iter::<DeclId>(rlist.params).nth(idx).ok_or(R::SignatureUnstable)?;
            let Some(&def_arg) = ast.templates.defaults.get(rp) else {
                continue;
            };
            if ast.decls.get(rp).kind() != DeclKind::TemplateTypeParm {
                return Err(R::SignatureUnstable);
            }
            let ArgView::Type(def_ty) = def_arg.view() else {
                return Err(R::SignatureUnstable);
            };
            check_identity_only_type_pattern(ctx, def_ty, rinfo.params, Some(idx), depth + 1)?;
            found_default = true;
        }
        if !found_default {
            return Err(R::SignatureUnstable);
        }
    }
    Ok(())
}

fn check_identity_only_type_pattern(
    ctx: SigCtx<'_, '_, '_>,
    qt: QualType,
    params: TemplateParamListId,
    max_param_idx: Option<usize>,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let lookup = ctx.lookup;
    let next = depth + 1;
    match ast.types.view(qt.ty()) {
        TypeView::Builtin(_) => Ok(()),
        TypeView::TemplateTypeParm(p) => {
            let list = ast.templates.param_list(params);
            ast.lists
                .iter::<DeclId>(list.params)
                .enumerate()
                .any(|(i, param)| param == p && max_param_idx.is_none_or(|limit| i < limit))
                .then_some(())
                .ok_or(R::SignatureUnstable)
        }
        TypeView::Record(d) | TypeView::Enum(d) => (all_redecls_before_edit_front(ast, lookup, d)
            && !is_in_specialization(ast, d))
        .then_some(())
        .ok_or(R::SignatureUnstable),
        TypeView::Typedef { decl, underlying } => {
            if !all_redecls_before_edit_front(ast, lookup, decl) || is_in_specialization(ast, decl)
            {
                return Err(R::SignatureUnstable);
            }
            check_identity_only_type_pattern(ctx, underlying, params, max_param_idx, next)
        }
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::Paren(p)
        | TypeView::ExtQual { base: p, .. }
        | TypeView::Attributed { modified: p, .. }
        | TypeView::Using { underlying: p, .. } => {
            check_identity_only_type_pattern(ctx, p, params, max_param_idx, next)
        }
        TypeView::Elaborated { nns, named, .. } => {
            if let Some(nns) = nns {
                check_namespace_only_nns(ast, nns, next)?;
            }
            check_identity_only_type_pattern(ctx, named, params, max_param_idx, next)
        }
        TypeView::TemplateSpecialization { name, args, alias, .. } => {
            let resolved = unwrap_template_name(ast, name, &mut |nns| {
                check_namespace_only_nns(ast, nns, next)
            })?;
            let TemplateName::Template(tmpl) = resolved else {
                return Err(R::SignatureUnstable);
            };
            let tmpl = ast.strip_shadow(tmpl);
            match ast.decls.get(tmpl).kind() {
                DeclKind::ClassTemplate if !alias => {
                    if !all_redecls_before_edit_front(ast, lookup, tmpl)
                        || !is_namespace_scope(ast, tmpl)
                        || template_has_constraints(ast, tmpl)
                    {
                        return Err(R::SignatureUnstable);
                    }
                    if args_has_pack_or_expansion(ast, args) {
                        return Err(R::SignatureUnstable);
                    }
                    if check_all_non_pack_params_explicit(ast, tmpl, args).is_err() {
                        check_class_template_defaults_identity_only(
                            ctx,
                            tmpl,
                            Some(ast.types.args(args).len()),
                            next,
                        )?;
                    }
                }
                DeclKind::TypeAliasTemplate => {
                    check_identity_only_alias_template(ctx, tmpl, next)?;
                    check_all_params_explicit_no_packs(ast, tmpl, args)?;
                }
                _ => return Err(R::SignatureUnstable),
            }
            for arg in ast.types.args(args) {
                let ArgView::Type(t) = arg.view() else {
                    return Err(R::SignatureUnstable);
                };
                check_identity_only_type_pattern(ctx, t, params, max_param_idx, next)?;
            }
            Ok(())
        }
        _ => Err(R::SignatureUnstable),
    }
}

fn in_signature_span(sm: &SourceManager, extent: DeclExtent, at: Loc) -> bool {
    if !contains(sm, extent.full, at) {
        return false;
    }
    if extent.specs_end.is_valid()
        && !is_before_in_tu(sm, at, extent.specs_end)
        && !contains(sm, extent.own, at)
    {
        return false;
    }
    if extent.body.is_valid() && contains(sm, extent.body, at) {
        return false;
    }
    true
}

fn in_default_arg(ast: &Ast, sm: &SourceManager, wref: &WrittenRef, at: Loc) -> bool {
    let mut cur = wref.enclosing;
    for _ in 0..SIG_DEPTH_LIMIT {
        let Some(enc) = cur else { return false };
        let kind = ast.decls.get(enc).kind();
        if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return false;
        }
        if kind == DeclKind::ParmVar
            && let Some(arg) = ast.decls.param(enc).and_then(|p| p.default_arg)
            && let Some(ext) = ast.decl_extent(enc)
            && ext.own.is_valid()
        {
            let raw_begin = ast.begin_loc(arg);
            let raw_end = ext.own.hi;
            if raw_begin.is_file()
                && raw_end.is_file()
                && !is_before_in_tu(sm, at, raw_begin)
                && is_before_in_tu(sm, at, raw_end)
            {
                return true;
            }
        }
        cur = ast.decls.lexical_ctx(enc);
    }
    false
}

fn local_to(ast: &Ast, entity: DeclId, declared: DeclId, template: Option<DeclId>) -> bool {
    let kind = ast.decls.get(entity).kind();
    if matches!(
        kind,
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    ) && let Some(t) = template
        && let Some(info) = ast.template_info(t)
        && param_in_template_list(ast, entity, info.params, 0)
    {
        return true;
    }
    if kind == DeclKind::ParmVar
        && ast
            .decls
            .function(declared)
            .is_some_and(|f| ast.lists.iter::<DeclId>(f.params).any(|p| p == entity))
    {
        return true;
    }
    if !matches!(
        kind,
        DeclKind::ParmVar
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
    ) {
        return false;
    }
    let mut cur = ast.decls.lexical_ctx(entity);
    for _ in 0..SIG_DEPTH_LIMIT {
        let Some(c) = cur else { return false };
        if c == declared || template == Some(c) {
            return true;
        }
        if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return false;
        }
        cur = ast.decls.lexical_ctx(c);
    }
    false
}

fn param_in_template_list(
    ast: &Ast,
    target: DeclId,
    params: TemplateParamListId,
    depth: u32,
) -> bool {
    if depth >= SIG_DEPTH_LIMIT {
        return false;
    }
    let list = ast.templates.param_list(params);
    for p in ast.lists.iter::<DeclId>(list.params) {
        if p == target {
            return true;
        }
        if let Some(info) = ast.template_parm(p)
            && let Some(inner) = info.params
            && param_in_template_list(ast, target, inner, depth + 1)
        {
            return true;
        }
    }
    false
}

fn qualifier_rooted_in_local_tparam(
    ast: &Ast,
    mut row_id: WrittenRefId,
    declared: DeclId,
    template: Option<DeclId>,
) -> bool {
    let refs = &ast.written_refs;
    for _ in 0..SIG_DEPTH_LIMIT {
        let QualLink::Entry(prev) = refs.get(row_id).qualifier.link() else {
            return false;
        };
        if prev.index() >= row_id.index() {
            return false;
        }
        if let Some(entity) = refs.get(prev).entity
            && local_to(ast, entity, declared, template)
        {
            return true;
        }
        row_id = prev;
    }
    false
}

fn check_sig_template_params(
    ctx: SigCtx<'_, '_, '_>,
    params: TemplateParamListId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let list = ast.templates.param_list(params);
    if let Some(req) = list.requires {
        check_sig_expr(ctx, req, depth + 1)?;
    }
    for p in ast.lists.iter::<DeclId>(list.params) {
        if let Some(info) = ast.template_parm(p) {
            if let Some(constraint) = info.constraint {
                check_sig_expr(ctx, constraint, depth + 1)?;
            }
            if let Some(inner) = info.params {
                check_sig_template_params(ctx, inner, depth + 1)?;
            }
        }
        let decl = ast.decls.get(p);
        if decl.kind() == DeclKind::NonTypeTemplateParm {
            let ty = decl.ty().ok_or(R::SignatureUnstable)?;
            check_sig_type(ctx, ty, depth + 1)?;
        }
    }
    Ok(())
}

fn check_sig_type(ctx: SigCtx<'_, '_, '_>, qt: QualType, depth: u32) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let key = (ctx.declared, ctx.template, qt.ty());
    if ctx.active.borrow().verified_types.contains(&key) {
        return Ok(());
    }
    let res = check_sig_type_inner(ctx, qt, depth);
    if res.is_ok() {
        ctx.active.borrow_mut().verified_types.insert(key);
    }
    res
}

fn check_sig_type_inner(
    ctx: SigCtx<'_, '_, '_>,
    qt: QualType,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let next = depth + 1;
    match ast.types.view(qt.ty()) {
        TypeView::Builtin(_)
        | TypeView::TemplateTypeParm(_)
        | TypeView::Typedef { .. }
        | TypeView::Record(_)
        | TypeView::Enum(_) => Ok(()),
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::IncompleteArray(p)
        | TypeView::Paren(p)
        | TypeView::Complex(p)
        | TypeView::Atomic(p)
        | TypeView::ExtQual { base: p, .. }
        | TypeView::Using { underlying: p, .. }
        | TypeView::Attributed { modified: p, .. }
        | TypeView::Decayed { original: p, .. }
        | TypeView::SubstTemplateTypeParm { replacement: p, .. }
        | TypeView::UnaryTransform { base: p, .. }
        | TypeView::PackExpansion { pattern: p, .. }
        | TypeView::TypeOf { operand: TypeOfOperand::Type(p), .. } => check_sig_type(ctx, p, next),
        TypeView::QualifiedArray { base, .. } => check_sig_type(ctx, QualType::new(base, 0), next),
        TypeView::MemberPointer { pointee, class } => {
            check_sig_type(ctx, pointee, next)?;
            check_sig_type(ctx, QualType::new(class, 0), next)
        }
        TypeView::ConstantArray(a) => {
            check_sig_type(ctx, a.elem, next)?;
            if let Some(expr) = a.size_expr {
                check_sig_expr(ctx, expr, next)?;
            }
            Ok(())
        }
        TypeView::Elaborated { nns, named, .. } => {
            if let Some(nns) = nns {
                check_sig_nns(ctx, nns, next)?;
            }
            check_sig_type(ctx, named, next)
        }
        TypeView::Function(p) => {
            match ast.types.exc_spec(&p) {
                ExcSpec::None
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
                | ExcSpec::BasicNoexcept => {}
                ExcSpec::NoexceptExpr { expr, .. } => {
                    check_sig_expr(ctx, expr, next)?;
                }
                _ => return Err(R::SignatureUnstable),
            }
            check_sig_type(ctx, p.ret(), next)?;
            for &param in ast.types.params(&p) {
                check_sig_type(ctx, param, next)?;
            }
            Ok(())
        }
        TypeView::TemplateSpecialization { name, args, underlying, alias } => {
            check_sig_template_spec(ctx, name, args, underlying, alias, next)
        }
        TypeView::DependentName { nns, .. } => {
            nns_rooted_in_local_tparam(ast, nns, ctx.declared, ctx.template, next)
                .then_some(())
                .ok_or(R::SignatureUnstable)
        }
        _ => Err(R::SignatureUnstable),
    }
}

fn check_sig_template_spec(
    ctx: SigCtx<'_, '_, '_>,
    name: TemplateNameId,
    args: ArgListId,
    underlying: Option<QualType>,
    alias: bool,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let resolved = unwrap_template_name(ast, name, &mut |nns| check_sig_nns(ctx, nns, depth))?;
    match resolved {
        TemplateName::Template(tmpl) => {
            let tmpl = ast.strip_shadow(tmpl);
            match ast.decls.get(tmpl).kind() {
                DeclKind::TypeAliasTemplate => {
                    check_identity_only_alias_template(ctx, tmpl, depth)?;
                    check_all_params_explicit_no_packs(ast, tmpl, args)?;
                }
                DeclKind::ClassTemplate if !alias => {
                    if template_has_constraints(ast, tmpl) {
                        return Err(R::SignatureUnstable);
                    }
                    if template_has_defaults(ast, tmpl)
                        && check_all_non_pack_params_explicit(ast, tmpl, args).is_err()
                    {
                        let omitted_from = (!args_has_pack_or_expansion(ast, args))
                            .then(|| ast.types.args(args).len());
                        check_class_template_defaults_identity_only(
                            ctx,
                            tmpl,
                            omitted_from,
                            depth,
                        )?;
                    }
                }
                _ => return Err(R::SignatureUnstable),
            }
        }
        TemplateName::TemplateTemplateParm { decl, .. } if !alias => {
            if !local_to(ast, decl, ctx.declared, ctx.template) {
                return Err(R::SignatureUnstable);
            }
            if let Some(info) = ast.template_parm(decl)
                && let Some(inner) = info.params
                && param_list_has_defaults_or_constraints(ast, inner)
            {
                return Err(R::SignatureUnstable);
            }
        }
        _ => return Err(R::SignatureUnstable),
    }
    check_sig_args(ctx, args, depth)?;
    if !alias
        && let Some(u) = underlying
        && let TypeView::Record(spec_decl) = ast.types.view(u.ty())
        && let Some((_, spec)) = ast.spec_info(spec_decl)
    {
        check_sig_args(ctx, spec.args, depth)?;
    }
    Ok(())
}

fn check_sig_template_arg_name(
    ctx: SigCtx<'_, '_, '_>,
    name: TemplateNameId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let resolved = unwrap_template_name(ast, name, &mut |nns| check_sig_nns(ctx, nns, depth))?;
    match resolved {
        TemplateName::Template(tmpl) => {
            let tmpl = ast.strip_shadow(tmpl);
            match ast.decls.get(tmpl).kind() {
                DeclKind::ClassTemplate => {
                    if template_has_constraints(ast, tmpl) {
                        return Err(R::SignatureUnstable);
                    }
                    if template_has_defaults(ast, tmpl) {
                        check_class_template_defaults_identity_only(ctx, tmpl, None, depth)?;
                    }
                    Ok(())
                }
                DeclKind::TypeAliasTemplate => check_identity_only_alias_template(ctx, tmpl, depth),
                _ => Err(R::SignatureUnstable),
            }
        }
        TemplateName::TemplateTemplateParm { decl, .. } => {
            local_to(ast, decl, ctx.declared, ctx.template)
                .then_some(())
                .ok_or(R::SignatureUnstable)
        }
        _ => Err(R::SignatureUnstable),
    }
}

fn check_sig_nns(ctx: SigCtx<'_, '_, '_>, nns: NnsId, depth: u32) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    match ctx.session.ast.types.nns_view(nns) {
        Nns::Global => Ok(()),
        Nns::Namespace { prefix, .. } | Nns::NamespaceAlias { prefix, .. } => {
            prefix.map_or(Ok(()), |p| check_sig_nns(ctx, p, depth + 1))
        }
        Nns::Type { prefix, ty, .. } => {
            if let Some(p) = prefix {
                check_sig_nns(ctx, p, depth + 1)?;
            }
            check_sig_type(ctx, ty, depth + 1)
        }
        Nns::Identifier { .. } | Nns::Splice(_) => Err(R::SignatureUnstable),
    }
}

fn nns_rooted_in_local_tparam(
    ast: &Ast,
    mut nns: NnsId,
    declared: DeclId,
    template: Option<DeclId>,
    depth: u32,
) -> bool {
    let mut d = depth;
    while d < SIG_DEPTH_LIMIT {
        d += 1;
        match ast.types.nns_view(nns) {
            Nns::Type { prefix: None, ty, .. } => {
                if let TypeView::TemplateTypeParm(parm) = ast.types.view(ty.ty()) {
                    return local_to(ast, parm, declared, template);
                }
                return false;
            }
            Nns::Identifier { prefix: Some(p), .. } | Nns::Type { prefix: Some(p), .. } => nns = p,
            _ => return false,
        }
    }
    false
}

fn check_sig_args(
    ctx: SigCtx<'_, '_, '_>,
    args: ArgListId,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let next = depth + 1;
    for arg in ctx.session.ast.types.args(args) {
        match arg.view() {
            ArgView::Type(t) | ArgView::Value { ty: t, .. } => {
                check_sig_type(ctx, t, next)?;
            }
            ArgView::Expr { expr, .. } => {
                check_sig_expr(ctx, expr, next)?;
            }
            ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                check_sig_template_arg_name(ctx, tn, next)?;
            }
            ArgView::Pack(pack) => {
                check_sig_args(ctx, pack, next)?;
            }
            ArgView::Null | ArgView::Profile(_) => return Err(R::SignatureUnstable),
        }
    }
    Ok(())
}

fn check_sig_expr(ctx: SigCtx<'_, '_, '_>, expr: ExprId, depth: u32) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let next = depth + 1;
    let node = ast.exprs.get(expr);
    match node.kind() {
        ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::GNUNullExpr
        | ExprKind::SubstNonTypeTemplateParmExpr => Ok(()),
        ExprKind::DeclRefExpr => {
            if let Some(extra) = ast.exprs.decl_ref_extra(expr) {
                if let Some(q) = extra.qualifier {
                    check_sig_nns(ctx, q, next)?;
                }
                if let Some(args) = extra.template_args {
                    check_sig_args(ctx, args, next)?;
                }
            }
            Ok(())
        }
        ExprKind::ConceptSpecializationExpr => {
            if let Some(args) = ArgListId::try_new(node.b()) {
                check_sig_args(ctx, args, next)?;
            }
            Ok(())
        }
        ExprKind::UnaryExprOrTypeTraitExpr if node.has(ExprFlags::ARG_IS_TYPE) => {
            let ty = QualType::from_raw(node.a()).ok_or(R::SignatureUnstable)?;
            check_sig_type(ctx, ty, next)
        }
        ExprKind::CStyleCastExpr
        | ExprKind::CXXStaticCastExpr
        | ExprKind::CXXConstCastExpr
        | ExprKind::CXXReinterpretCastExpr => {
            check_sig_type(ctx, node.ty(), next)?;
            check_sig_expr_children(ctx, expr, next)
        }
        ExprKind::ParenExpr
        | ExprKind::ImplicitCastExpr
        | ExprKind::ConstantExpr
        | ExprKind::UnaryOperator
        | ExprKind::BinaryOperator
        | ExprKind::ConditionalOperator
        | ExprKind::PackExpansionExpr
        | ExprKind::CXXFoldExpr
        | ExprKind::UnaryExprOrTypeTraitExpr => check_sig_expr_children(ctx, expr, next),
        _ => Err(R::SignatureUnstable),
    }
}

fn check_sig_expr_children(
    ctx: SigCtx<'_, '_, '_>,
    expr: ExprId,
    depth: u32,
) -> Result<(), RequalReason> {
    let ast = ctx.session.ast;
    let mut children = Vec::new();
    ast.exprs.children_into(expr, &ast.lists, &mut children);
    for child in children {
        check_sig_expr(ctx, child, depth)?;
    }
    Ok(())
}
