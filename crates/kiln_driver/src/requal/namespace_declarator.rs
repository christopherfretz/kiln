//! Forms for a qualified namespace function or variable declarator, and
//! unchanged certificates for unqualified C-language-linkage declarations.

#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashSet;

use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::expr::{CastKind, ExprFlags, ExprKind, TraitKind};
use kiln_ast::ids::{
    ArgListId, ExprId, NnsId, QualType, TemplateNameId, TemplateParamListId, TypeId,
};
use kiln_ast::linkage::LanguageLinkageRecord;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef};
use kiln_ast::types::{ArgView, ExcSpec, Nns, TemplateName, TypeFlags, TypeView};
use kiln_ast::written_ref_coverage::{
    LocSource, in_strict_body, in_strict_default_arg, tripwire_canon,
};
use kiln_ast::written_refs::{
    QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED,
    REF_WOULD_BE_DEPENDENT, RefLookup, RefRole, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::Span;

use super::in_place::namespace_parent;
use super::member::{UnchangedDeclarator, check_return_type, declarator_edit};
use super::position::contains;
use super::{
    MemberDeclaratorEdit, MemberDeclaratorForm, NamespaceSpelling, RequalReason, RequalSession,
    WrittenName, check_namespace_spelling_impl, lookup_refusal, written_name,
};

/// Certifies one form of a kept namespace function or variable declarator
/// under a counterfactual. Supply the terminal declarator-id row and the
/// number of prefix components to replace, as for [`crate::respell_admissible`].
/// A trailing return rechecks every relocated type name after re-entry.
/// An operator-function-id or literal-operator-id takes both rooted forms
/// (WP-4963), since `R ::ns::operator+(...)` glues onto `R`. Ptr-operators
/// before the declarator-id stay outside the parentheses or move into the
/// trailing return type (`auto ::ns::f(...) -> R &`; WP-4968).
///
/// An unqualified function or variable declaration whose declaration and every
/// redeclaration it pairs with individually carry C language linkage
/// (`[dcl.link]/6-7`) returns an unchanged edit carrying
/// [`UnchangedDeclarator::CLanguageLinkage`] when the counterfactual introduces
/// no conflicting or ambiguous same-name declaration.
///
/// # Errors
/// The source shape, original owner, proposed namespace path, C-linkage
/// conflict check, or return-type bindings cannot be certified.
pub fn respell_namespace_declarator_admissible(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    form: MemberDeclaratorForm,
) -> Result<MemberDeclaratorEdit, RequalReason> {
    use RequalReason as R;
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;

    // KM-3: only the unrooted form edits nothing but the namespace prefix.
    let _certified = if form == MemberDeclaratorForm::Unrooted {
        super::landing::certify(session, id, (replaced, target, false, true), None)?
    } else {
        None
    };
    if let Some((cert, declarator_id)) =
        try_unchanged_c_language_linkage(session, id, replaced, target)?
    {
        return Ok(MemberDeclaratorEdit {
            namespace_prefix: Vec::new(),
            declarator_id,
            trailing_return: None,
            unchanged: Some(cert),
        });
    }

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
                None,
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
                .filter(|found| found.new_namespaces.is_empty())
                .and_then(|found| found.namespace)
                .ok_or(R::TrailingReturnLookup)?;
            check_return_type(session, extent, at, |name, expected| {
                name.verify_reentry(session, (declarator.declaration, owner), at, expected)
            })
        },
    )
}

pub(super) struct UnqualifiedCLinkage {
    pub(super) declaration: DeclId,
    pub(super) entity: DeclId,
    pub(super) lexical: DeclId,
    pub(super) extent: DeclExtent,
    pub(super) original: WrittenName,
    pub(super) record: LanguageLinkageRecord,
}

/// Validates an unqualified `RefRole::Redecl` of a function or variable that
/// qualifies for the `"unchanged: C language linkage"` certificate
/// (`[dcl.link]/6-7`), independent of the counterfactual lookup.
///
/// Returns `Ok(None)` when the row is qualified (so the caller falls through to
/// the normal qualified declarator path) or does not have an all-C-linkage
/// redeclaration chain (so the caller returns its normal refusal).
pub(super) fn inspect_unqualified_c_linkage(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<Option<UnqualifiedCLinkage>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let Some(row) = refs.slice(id.index()..id.index() + 1).first() else {
        return Ok(None);
    };
    if row.role != RefRole::Redecl {
        return Ok(None);
    }
    let Some(declaration) = refs.declared(id) else {
        return Ok(None);
    };
    let decl = ast.decls.get(declaration);
    if decl.kind() == DeclKind::Friend
        || decl.misc().friend() != FriendKind::None
        || !matches!(decl.kind(), DeclKind::Function | DeclKind::Var)
    {
        return Ok(None);
    }
    let Some(&extent) = ast.decl_extent(declaration) else {
        return Ok(None);
    };
    if extent.qual.is_valid() {
        return Ok(None);
    }
    let record = ast.language_linkage_record(declaration);
    if !record.all_redecls_c_linkage {
        return Ok(None);
    }
    let original = written_name(session, id, row)?;
    if original.rooted || !original.qualifier.is_empty() {
        return Err(R::DeclaratorId);
    }
    if extent.name.lo != row.range.lo || extent.name.hi != row.range.hi {
        return Err(R::NoEvidence);
    }
    if decl.name().as_ident().is_none() || original.name != decl.name() {
        return Err(R::DeclaratorId);
    }
    if super::macro_state(ast, original.terminal, original.start)?.is_none() {
        return Err(R::NoEvidence);
    }
    let lexical = namespace_parent(ast, declaration, true).ok_or(R::DeclaratorId)?;
    let entity = ast.first(declaration);
    if row.entity.is_some_and(|e| ast.first(ast.strip_shadow(e)) != entity) {
        return Err(R::NoEvidence);
    }
    Ok(Some(UnqualifiedCLinkage { declaration, entity, lexical, extent, original, record }))
}

/// Checks whether an unqualified `RefRole::Redecl` of a function or variable
/// earns the typed positive certificate `"unchanged: C language linkage"`
/// (`[dcl.link]/6-7`) under `session`'s counterfactual or split projection.
pub(super) fn try_unchanged_c_language_linkage(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
) -> Result<Option<(UnchangedDeclarator, Span)>, RequalReason> {
    use RequalReason as R;
    let Some(info) = inspect_unqualified_c_linkage(session, id)? else {
        return Ok(None);
    };
    if replaced != 0 {
        return Err(R::UnsupportedForm);
    }
    if session.cf.remove.iter().any(|&(_, d)| d == info.declaration) {
        return Err(R::UnsupportedForm);
    }
    let lookup = session.edited_lookup()?;
    if lookup.edit_site(info.original.start, info.lexical).map_err(|_| R::NoEvidence)?
        != info.original.start
    {
        return Err(R::UnsupportedForm);
    }
    let conflict_free = lookup
        .c_language_linkage_conflict_free(
            info.original.start,
            info.lexical,
            target,
            info.entity,
            info.original.name,
        )
        .map_err(lookup_refusal)?;
    if !conflict_free {
        return Err(R::QualifierUnstable);
    }
    lookup.check_added_conflicts().map_err(lookup_refusal)?;
    Ok(Some((UnchangedDeclarator::CLanguageLinkage(info.record), info.extent.name)))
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

#[cfg(test)]
thread_local! {
    /// Test hook: drops a single `WrittenRefId` from `rows_covering` in
    /// `check_sig_written_refs` / `check_sig_var_stable_inner` to pin the
    /// coverage tripwire.
    static TEST_DROP_SIG_ROW: Cell<Option<WrittenRefId>> = const { Cell::new(None) };
}

/// Per-query cycle guard and verified-type set for one signature check.
#[derive(Default)]
struct SigActive {
    vars: HashSet<DeclId>,
    aliases: HashSet<DeclId>,
    class_defaults: HashSet<(DeclId, Option<usize>)>,
    verified_types: HashSet<(DeclId, Option<DeclId>, TypeId, bool)>,
}

#[derive(Clone, Copy)]
struct SigCtx<'s, 'a, 'b> {
    session: &'s RequalSession<'a, 'b>,
    lookup: &'s NamespaceLookupAt<'a, 'b>,
    active: &'s RefCell<SigActive>,
    declared: DeclId,
    template: Option<DeclId>,
    /// Name-bearing leaf entities walked for the current declaration's written
    /// signature (`None` when walking materialized/defaulted template arguments
    /// or pre-front pattern definitions that have no written rows in `declared`).
    leaves: Option<&'s RefCell<HashSet<DeclId>>>,
}

fn record_leaf(ctx: SigCtx<'_, '_, '_>, decl: DeclId) {
    let Some(leaves) = ctx.leaves else { return };
    let ast = ctx.session.ast;
    if local_to(ast, decl, ctx.declared, ctx.template) {
        return;
    }
    leaves.borrow_mut().insert(tripwire_canon(ast, decl));
}

fn record_checked_row(ast: &Ast, row_id: WrittenRefId, checked: &mut HashSet<DeclId>) {
    let refs = &ast.written_refs;
    let mut cur = row_id;
    for _ in 0..SIG_DEPTH_LIMIT {
        let r = refs.get(cur);
        if let Some(e) = r.entity {
            checked.insert(tripwire_canon(ast, e));
        }
        match r.qualifier.link() {
            QualLink::Entry(q) if q.index() < cur.index() => cur = q,
            _ => break,
        }
    }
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
    let leaves = RefCell::new(HashSet::new());
    let ctx =
        SigCtx { session, lookup, active: &active, declared, template, leaves: Some(&leaves) };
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

    check_sig_written_refs(ctx, id, *extent, &leaves)
}

fn check_sig_written_refs(
    ctx: SigCtx<'_, '_, '_>,
    declarator_id: WrittenRefId,
    extent: DeclExtent,
    leaves: &RefCell<HashSet<DeclId>>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let sm = ctx.session.sm;
    let loc_src = LocSource::Sm(sm);
    let refs = &ast.written_refs;

    #[cfg_attr(not(test), allow(unused_mut))]
    let mut rows =
        ctx.session.rows_covering(ctx.declared, extent.full).ok_or(R::SignatureUnstable)?;
    #[cfg(test)]
    if let Some(drop_id) = TEST_DROP_SIG_ROW.with(Cell::get) {
        rows.retain(|&(_, id)| id != drop_id);
    }

    let mut checked_entities: HashSet<DeclId> = HashSet::new();
    for (at, row_id) in rows {
        let wref = refs.get(row_id);
        if in_strict_body(loc_src, extent.body, at)
            || wref.enclosing.is_some_and(|enc| in_strict_default_arg(ast, loc_src, enc, at))
        {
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
            record_checked_row(ast, row_id, &mut checked_entities);
            continue;
        }
        check_sig_row_binding(ctx, row_id, wref, 0)?;
        check_sig_entity_stable(ctx, entity, 0)?;
        record_checked_row(ast, row_id, &mut checked_entities);
    }
    for &leaf in leaves.borrow().iter() {
        if !checked_entities.contains(&leaf) {
            return Err(R::SignatureUnstable);
        }
    }
    Ok(())
}

/// True when `row_id` or any component in its qualifier chain lacks file
/// locations (i.e., is macro-located and has no editable file spelling).
fn row_chain_has_macro_loc(ast: &Ast, row_id: WrittenRefId) -> bool {
    let refs = &ast.written_refs;
    let mut cur = row_id;
    for _ in 0..SIG_DEPTH_LIMIT {
        let r = refs.get(cur);
        if !r.range.lo.is_file() || !r.range.hi.is_file() {
            return true;
        }
        match r.qualifier.link() {
            QualLink::None => return false,
            QualLink::Global => {
                return refs.global_colon(cur).is_none_or(|c| !c.is_file());
            }
            QualLink::Entry(q) if q.index() < cur.index() => cur = q,
            QualLink::Specifier | QualLink::Entry(_) => return true,
        }
    }
    true
}

/// Checks that a signature written-reference row keeps its binding under the
/// counterfactual. File-located rows use exact-site spelling verification;
/// macro-located rows (which have no editable file position) are evaluated at
/// their expansion point and refuse only when any component's name is in
/// `ΔNames` (or `ΔNames` is unknown), tag lookup is unstable, or a post-front
/// namespace alias appears in the qualifier chain.
fn check_sig_row_binding(
    ctx: SigCtx<'_, '_, '_>,
    row_id: WrittenRefId,
    wref: &WrittenRef,
    _depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    if !row_chain_has_macro_loc(ast, row_id) {
        let tu = NsRef::Real(ast.tu);
        check_namespace_spelling_impl(
            ctx.session,
            row_id,
            0,
            tu,
            false,
            NamespaceSpelling::Ordinary { declarative: true },
            None,
        )
        .map_err(|_| R::SignatureUnstable)?;
        return Ok(());
    }
    // Macro-located row: evaluate at the row's expansion point via `ΔNames`.
    let refs = &ast.written_refs;
    if matches!(wref.how, RefLookup::None | RefLookup::Adl | RefLookup::Both | RefLookup::Member) {
        return Err(R::SignatureUnstable);
    }
    let mut cur = row_id;
    for _ in 0..SIG_DEPTH_LIMIT {
        let r = refs.get(cur);
        if r.flags & (REF_UNRESOLVED | REF_INEXACT | REF_DEPENDENT | REF_MEMBER) != 0
            || r.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        {
            return Err(R::SignatureUnstable);
        }
        let exp = ctx.session.sm.expansion_loc(r.range.lo);
        if !exp.is_file() || ctx.session.sm.entry_bounds(exp).is_none() {
            return Err(R::SignatureUnstable);
        }
        let entity = r.entity.ok_or(R::SignatureUnstable)?;
        let name = ast.decls.get(r.found.unwrap_or(entity)).name();
        if ctx.lookup.name_in_delta(name) || !ctx.lookup.tag_name_stable(name) {
            return Err(R::SignatureUnstable);
        }
        let target = ast.strip_shadow(entity);
        if ast.decls.get(target).kind() == DeclKind::NamespaceAlias
            && !all_redecls_before_edit_front(ast, ctx.lookup, target)
        {
            return Err(R::SignatureUnstable);
        }
        match r.qualifier.link() {
            QualLink::None | QualLink::Global => return Ok(()),
            QualLink::Entry(q) if q.index() < cur.index() => cur = q,
            QualLink::Specifier | QualLink::Entry(_) => return Err(R::SignatureUnstable),
        }
    }
    Err(R::SignatureUnstable)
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
    check_sig_row_binding(ctx, cur, lead, depth + 1)?;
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
        DeclKind::VarTemplate
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => Err(R::SignatureUnstable),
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
        let var_leaves = RefCell::new(HashSet::new());
        let var_ctx = SigCtx { declared: r, template: None, leaves: Some(&var_leaves), ..ctx };
        let ty = ast
            .decls
            .written_decl_type(r)
            .or_else(|| ast.decls.get(r).ty())
            .ok_or(R::SignatureUnstable)?;
        check_sig_type(var_ctx, ty, depth + 1)?;
        check_sig_type_content(var_ctx, ty, depth + 1)?;
        if let Some(init) = ast.decls.var(r).and_then(|v| v.init) {
            check_sig_expr(var_ctx, init, depth + 1)?;
        }
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut rows = ctx.session.rows_covering(r, ext.full).ok_or(R::SignatureUnstable)?;
        #[cfg(test)]
        if let Some(drop_id) = TEST_DROP_SIG_ROW.with(Cell::get) {
            rows.retain(|&(_, id)| id != drop_id);
        }
        let mut checked_entities: HashSet<DeclId> = HashSet::new();
        for (_, row_id) in rows {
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
                record_checked_row(ast, row_id, &mut checked_entities);
                continue;
            }
            check_sig_row_binding(var_ctx, row_id, wref, depth + 1)?;
            check_sig_entity_stable(var_ctx, entity, depth + 1)?;
            record_checked_row(ast, row_id, &mut checked_entities);
        }
        for &leaf in var_leaves.borrow().iter() {
            if !checked_entities.contains(&leaf) {
                return Err(R::SignatureUnstable);
            }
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
    let key = (ctx.declared, ctx.template, qt.ty(), ctx.leaves.is_some());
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
        TypeView::Builtin(_) | TypeView::TemplateTypeParm(_) => Ok(()),
        TypeView::Typedef { decl, .. } => {
            record_leaf(ctx, decl);
            Ok(())
        }
        TypeView::Record(d) | TypeView::Enum(d) => {
            record_leaf(ctx, d);
            Ok(())
        }
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::IncompleteArray(p)
        | TypeView::Paren(p)
        | TypeView::ExtQual { base: p, .. }
        | TypeView::Using { underlying: p, .. }
        | TypeView::Attributed { modified: p, .. }
        | TypeView::Decayed { original: p, .. }
        | TypeView::SubstTemplateTypeParm { replacement: p, .. }
        | TypeView::PackExpansion { pattern: p, .. } => check_sig_type(ctx, p, next),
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
            record_leaf(ctx, tmpl);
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
        // Materialized specialization arguments may contain synthesized default
        // arguments (e.g. `std::allocator<int>`) that have no written rows in
        // `ctx.declared`; verify their shape without requiring written rows.
        let mat_ctx = SigCtx { leaves: None, ..ctx };
        check_sig_args(mat_ctx, spec.args, depth)?;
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
            record_leaf(ctx, tmpl);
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
        Nns::Namespace { ns, prefix } => {
            record_leaf(ctx, ns);
            prefix.map_or(Ok(()), |p| check_sig_nns(ctx, p, depth + 1))
        }
        Nns::NamespaceAlias { alias, prefix, .. } => {
            record_leaf(ctx, alias);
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

/// Content rule (F10): in value/expression contexts (`sizeof`, `alignof`,
/// casts, expression node types, and post-front variable types/initializers),
/// desugar `qt` to its canonical type and require every class or enumeration in
/// it to have its definition before the edit front and untouched by the
/// counterfactual.
fn check_sig_type_content(
    ctx: SigCtx<'_, '_, '_>,
    qt: QualType,
    depth: u32,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let canon = ast.types.canonical(qt);
    let next = depth + 1;
    match ast.types.view(canon.ty()) {
        TypeView::Builtin(_) => Ok(()),
        TypeView::TemplateTypeParm(p) => {
            local_to(ast, p, ctx.declared, ctx.template).then_some(()).ok_or(R::SignatureUnstable)
        }
        TypeView::Record(d) | TypeView::Enum(d) => check_sig_tag_content(ctx, d),
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::IncompleteArray(p)
        | TypeView::PackExpansion { pattern: p, .. } => check_sig_type_content(ctx, p, next),
        TypeView::ConstantArray(a) => check_sig_type_content(ctx, a.elem, next),
        TypeView::QualifiedArray { base, .. } => {
            check_sig_type_content(ctx, QualType::new(base, 0), next)
        }
        TypeView::MemberPointer { pointee, class } => {
            check_sig_type_content(ctx, pointee, next)?;
            check_sig_type_content(ctx, QualType::new(class, 0), next)
        }
        TypeView::Function(p) => {
            check_sig_type_content(ctx, p.ret(), next)?;
            for &param in ast.types.params(&p) {
                check_sig_type_content(ctx, param, next)?;
            }
            Ok(())
        }
        _ => Err(R::SignatureUnstable),
    }
}

fn check_sig_tag_content(ctx: SigCtx<'_, '_, '_>, d: DeclId) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = ctx.session.ast;
    let lookup = ctx.lookup;
    let d = ast.strip_shadow(d);
    if is_in_specialization(ast, d)
        || cf_touches_decl(ast, ctx.session.cf, d)
        || lookup.is_decl_moved(d)
    {
        return Err(R::SignatureUnstable);
    }
    let Some(def) = ast.definition(d) else {
        return Err(R::SignatureUnstable);
    };
    if ast.decls.get(def).misc().is_definition() {
        if !lookup.before_edit_front(def)
            || cf_touches_decl(ast, ctx.session.cf, def)
            || lookup.is_decl_moved(def)
        {
            return Err(R::SignatureUnstable);
        }
        Ok(())
    } else if ast.decls.get(d).kind() == DeclKind::Enum
        && all_redecls_before_edit_front(ast, lookup, d)
    {
        Ok(())
    } else {
        Err(R::SignatureUnstable)
    }
}

/// True iff `qt`'s canonical type is a built-in arithmetic type
/// (`[basic.fundamental]/14`), strictly excluding enumerations, classes,
/// pointers, `_BitInt`, and dependent types.
fn is_builtin_arithmetic_type(ast: &Ast, qt: QualType) -> bool {
    let canon = ast.types.canonical(qt);
    matches!(
        ast.types.view(canon.ty()),
        TypeView::Builtin(b) if b.is_integral() || b.is_floating()
    )
}

/// Unwraps transparent `ParenExpr`, `ConstantExpr`, and `ImplicitCastExpr`
/// wrappers around an operator operand so the written operand's type is
/// inspected before implicit promotions (for example, an unscoped enumeration
/// promoted to `int` via `IntegralCast` still triggers `[over.match.oper]/3`
/// and `[basic.lookup.argdep]` operator lookup).
fn unwrap_operator_operand(ast: &Ast, mut expr: ExprId) -> ExprId {
    for _ in 0..64 {
        let node = ast.exprs.get(expr);
        match node.kind() {
            ExprKind::ParenExpr | ExprKind::ConstantExpr | ExprKind::ImplicitCastExpr => {
                let mut children = Vec::new();
                ast.exprs.children_into(expr, &ast.lists, &mut children);
                if children.len() == 1 {
                    expr = children[0];
                    continue;
                }
                break;
            }
            _ => break,
        }
    }
    expr
}

/// Pure built-in scalar conversions that cannot trigger user-defined
/// conversion lookup or overloaded operators (`[conv]`).
fn is_safe_implicit_cast(kind: CastKind) -> bool {
    matches!(
        kind,
        CastKind::NoOp
            | CastKind::LValueToRValue
            | CastKind::IntegralCast
            | CastKind::IntegralToBoolean
            | CastKind::IntegralToFloating
            | CastKind::FloatingToIntegral
            | CastKind::FloatingToBoolean
            | CastKind::FloatingCast
            | CastKind::BooleanToSignedIntegral
    )
}

/// Explicit safe-list expression walk for own-signature value contexts
/// (`[expr.sizeof]`, `[expr.alignof]`, `[over.match.oper]/3`,
/// `[basic.lookup.argdep]`, `[temp.constr.atomic]`). Admits ONLY:
/// - literals and non-type template parameter substitutions,
/// - checked `DeclRefExpr`s (discharged through the coverage tripwire),
/// - transparent grouping/constant wrappers and pure built-in scalar
///   `ImplicitCastExpr`s,
/// - built-in unary, binary, and conditional operators whose result and
///   pre-promotion operands are all built-in arithmetic (non-enum, non-class)
///   types, and
/// - `sizeof` / `alignof` under the canonical-type content rule.
///
/// Every [`ExprKind`] admitted by [`check_sig_expr`].
///
/// `check_sig_expr` gates dispatch on this table, so adding a new admitted arm
/// to `check_sig_expr` requires listing it here; `crates/kiln_driver/tests/requal_diff.rs`
/// inspects the parsed AST of every certified signature expression and asserts
/// that every listed [`ExprKind`] is exercised in at least one certified edit.
#[doc(hidden)]
pub const CHECK_SIG_EXPR_ADMITTED_KINDS: &[ExprKind] = &[
    ExprKind::IntegerLiteral,
    ExprKind::FloatingLiteral,
    ExprKind::CharacterLiteral,
    ExprKind::StringLiteral,
    ExprKind::CXXBoolLiteralExpr,
    ExprKind::CXXNullPtrLiteralExpr,
    ExprKind::GNUNullExpr,
    ExprKind::SubstNonTypeTemplateParmExpr,
    ExprKind::DeclRefExpr,
    ExprKind::ParenExpr,
    ExprKind::ConstantExpr,
    ExprKind::ImplicitCastExpr,
    ExprKind::UnaryOperator,
    ExprKind::BinaryOperator,
    ExprKind::ConditionalOperator,
    ExprKind::UnaryExprOrTypeTraitExpr,
];

/// Every other expression kind refuses with `SignatureUnstable` (including
/// enum/class operator operands, concept-ids, explicit casts, calls,
/// `decltype`, and pack/fold expressions).
///
/// Gate (WP-4744): `check_sig_expr` checks [`CHECK_SIG_EXPR_ADMITTED_KINDS`]
/// before matching; before admitting any additional `ExprKind`, list it in
/// [`CHECK_SIG_EXPR_ADMITTED_KINDS`], add the corresponding matrix rows (plain,
/// macro, included, benign, and rebinding) to
/// `crates/kiln_driver/tests/requal_diff.rs`, and verify `certified => same
/// entity` against both Kiln re-elaboration and `clang++-19`/`clang++-22`.
fn check_sig_expr(ctx: SigCtx<'_, '_, '_>, expr: ExprId, depth: u32) -> Result<(), RequalReason> {
    use RequalReason as R;
    if depth >= SIG_DEPTH_LIMIT {
        return Err(R::SignatureUnstable);
    }
    let ast = ctx.session.ast;
    let next = depth + 1;
    let node = ast.exprs.get(expr);
    let kind = node.kind();
    if !CHECK_SIG_EXPR_ADMITTED_KINDS.contains(&kind) {
        return Err(R::SignatureUnstable);
    }
    check_sig_type_content(ctx, node.ty(), next)?;
    match kind {
        ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::GNUNullExpr
        | ExprKind::SubstNonTypeTemplateParmExpr => Ok(()),
        ExprKind::DeclRefExpr => {
            let target = ast.exprs.decl(expr);
            record_leaf(ctx, target);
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
        ExprKind::ParenExpr | ExprKind::ConstantExpr => check_sig_expr_children(ctx, expr, next),
        ExprKind::ImplicitCastExpr => {
            if !is_safe_implicit_cast(ast.exprs.cast_kind(expr)) {
                return Err(R::SignatureUnstable);
            }
            check_sig_expr_children(ctx, expr, next)
        }
        ExprKind::UnaryOperator | ExprKind::BinaryOperator | ExprKind::ConditionalOperator => {
            if !is_builtin_arithmetic_type(ast, node.ty()) {
                return Err(R::SignatureUnstable);
            }
            let mut children = Vec::new();
            ast.exprs.children_into(expr, &ast.lists, &mut children);
            if children.is_empty() {
                return Err(R::SignatureUnstable);
            }
            for child in children {
                let written = unwrap_operator_operand(ast, child);
                if !is_builtin_arithmetic_type(ast, ast.exprs.get(child).ty())
                    || !is_builtin_arithmetic_type(ast, ast.exprs.get(written).ty())
                {
                    return Err(R::SignatureUnstable);
                }
                check_sig_expr(ctx, child, next)?;
            }
            Ok(())
        }
        ExprKind::UnaryExprOrTypeTraitExpr
            if matches!(ast.exprs.trait_kind(expr), TraitKind::SizeOf | TraitKind::AlignOf) =>
        {
            if node.has(ExprFlags::ARG_IS_TYPE) {
                let ty = QualType::from_raw(node.a()).ok_or(R::SignatureUnstable)?;
                check_sig_type(ctx, ty, next)?;
                check_sig_type_content(ctx, ty, next)
            } else {
                check_sig_expr_children(ctx, expr, next)
            }
        }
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

#[cfg(test)]
mod tests {
    use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
    use kiln_ast::written_refs::RefRole;

    use super::*;
    use crate::front_end::{FrontEndOptions, run_front_end};
    use crate::requal::respell_admissible;

    /// WP-4707 (`[dcl.meaning.general]`, `[basic.lookup.general]`,
    /// `[lex.phases]`, `[cpp.replace]`): dropping a signature or post-front
    /// variable written-reference row triggers the coverage tripwire and fails
    /// closed with `SignatureUnstable`.
    #[test]
    fn coverage_tripwire_refuses_when_signature_or_var_row_is_dropped() {
        let src = concat!(
            "int g;\n",
            "using T = int;\n",
            "constexpr int V = 4;\n",
            "namespace P {\n",
            "  namespace plan_ok { using U = long; }\n",
            "  namespace N {\n",
            "    void f(int);\n",
            "    void h(int (&)[4]);\n",
            "  }\n",
            "  /*Q*/\n",
            "  constexpr int K = V;\n",
            "}\n",
            "void P::N::f(T x) { g = x; }\n",
            "void P::N::h(int (&a)[P::K]) { g = a[0]; }\n",
        );
        let dir = std::env::temp_dir().join(format!("kiln-requal-tripwire-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.cpp");
        std::fs::write(&path, src).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            ..FrontEndOptions::default()
        };
        let rep = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let p_ns = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Namespace
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "P")
                })
                .expect("namespace P");
            let u_alias = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::TypeAlias
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "U")
                })
                .expect("using U");
            let q = u32::try_from(src.find("/*Q*/").unwrap()).unwrap();
            let q_loc = fe.sm.loc(fe.main_file.unwrap(), q);
            let cf =
                NsCounterfactual { add: &[(NsRef::Real(p_ns), u_alias)], ..NsCounterfactual::NONE };
            let places = [(u_alias, q_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();

            let row_at = |needle: &str, offset_in_needle: usize, role: RefRole| {
                let off = u32::try_from(src.find(needle).unwrap() + offset_in_needle).unwrap();
                let loc = fe.sm.loc(fe.main_file.unwrap(), off);
                ast.written_refs
                    .iter()
                    .find(|(_, r)| r.range.lo == loc && r.role == role)
                    .map_or_else(|| panic!("missing {role:?} row for {needle}"), |(id, _)| id)
            };

            let f_id = row_at("P::N::f(T", 6, RefRole::Redecl);
            let t_row = row_at("P::N::f(T", 8, RefRole::Type);
            let h_id = row_at("P::N::h(int", 6, RefRole::Redecl);
            let v_row = row_at("K = V;", 4, RefRole::Expr);

            // 1. Direct signature: baseline certifies; dropping `T` row triggers tripwire.
            assert!(respell_admissible(&session, f_id, 0, tu, false).is_ok());
            TEST_DROP_SIG_ROW.with(|slot| slot.set(Some(t_row)));
            let f_res = respell_admissible(&session, f_id, 0, tu, false);
            TEST_DROP_SIG_ROW.with(|slot| slot.set(None));
            assert_eq!(f_res, Err(RequalReason::SignatureUnstable));

            // 2. Post-front variable: baseline certifies; dropping `V` row triggers tripwire.
            assert!(respell_admissible(&session, h_id, 0, tu, false).is_ok());
            session.sig_memo.borrow_mut().vars.clear();
            TEST_DROP_SIG_ROW.with(|slot| slot.set(Some(v_row)));
            let h_res = respell_admissible(&session, h_id, 0, tu, false);
            TEST_DROP_SIG_ROW.with(|slot| slot.set(None));
            assert_eq!(h_res, Err(RequalReason::SignatureUnstable));
        });
        assert!(rep.is_ok(), "front end failed: {rep:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
