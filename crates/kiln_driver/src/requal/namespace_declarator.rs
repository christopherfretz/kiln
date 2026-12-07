//! Forms for a qualified namespace function or variable declarator, and
//! unchanged certificates for unqualified C-language-linkage declarations.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::linkage::LanguageLinkageRecord;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{RefRole, WrittenRef, WrittenRefId};
use kiln_source::Span;

use super::in_place::namespace_parent;
use super::member::{UnchangedDeclarator, check_return_type, declarator_edit};
use super::{
    MemberDeclaratorEdit, MemberDeclaratorForm, NamespaceSpelling, RequalReason, RequalSession,
    WrittenName, check_namespace_spelling_impl, lookup_refusal, written_name,
};

/// Certifies one form of a kept namespace function or variable declarator
/// under a counterfactual. Supply the terminal declarator-id row and the
/// number of prefix components to replace, as for [`crate::respell_admissible`].
/// A trailing return rechecks every relocated type name after re-entry.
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
    if ast.macro_state_at(original.terminal, original.start).is_none() {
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
