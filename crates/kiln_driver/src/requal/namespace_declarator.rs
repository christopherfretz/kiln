//! Forms for a qualified namespace function or variable declarator.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{RefRole, WrittenRef, WrittenRefId};

use super::in_place::namespace_parent;
use super::member::{check_return_type, declarator_edit};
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
