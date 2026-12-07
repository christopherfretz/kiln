//! Qualifier admission for a definition whose namespace opening changes in place.

use std::collections::HashSet;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, NamespaceData};
use kiln_ast::lookup::{LookupFlags, LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::WrittenRefId;
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::member::{
    MemberDeclarator, ReturnName, UnchangedDeclarator, check_return_type, declarator_edit,
};
use super::namespace_declarator::{NamespaceDeclarator, inspect_unqualified_c_linkage};
use super::{
    MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason, RequalSession, WrittenName,
    check_edit_site_with_boundary, check_namespace_token, check_original_namespace_found,
    found_set, lex_written_name, lookup_kind, lookup_refusal, original_found_set,
    written_builtin_conversion_type, written_name,
};
use kiln_ast::exact_map::is_before_in_tu;

/// Checks a qualified out-of-line namespace definition at its written site
/// when selected openings of its outermost namespace change to `new_root`.
/// Each selected ID identifies a lexical opening, including a component of
/// a nested-namespace-definition. The caller replaces the outermost name
/// token of that opening and writes the returned path with a leading `::`
/// in the definition's declarator-id. Neither edit moves text.
///
/// This query checks the namespace and the complete declarator lookup set
/// at the original position, including a prior owning declaration. It
/// uses the unit's declaration identities and types. The caller checks
/// other uses and edits independently, including names in the definition's
/// signature and body. The destination root must be new in the unit.
///
/// # Errors
/// The unit lacks applicable source or lookup evidence, the edit is
/// spelled through a macro, or the projected namespace does not provide
/// the same lookup set and ownership.
pub fn respell_out_of_line_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
) -> Result<Vec<Symbol>, RequalReason> {
    let definition =
        NamespaceDefinition::new(session, id, openings, new_root).map_err(|reason| {
            if reason == RequalReason::FriendMemberDeclarator {
                RequalReason::UnsupportedForm
            } else {
                reason
            }
        })?;
    definition.verify_spelling(session, id, true, true)?;
    Ok(definition.path)
}

/// Certifies one form of a qualified namespace function or variable
/// definition (or an unchanged unqualified C-language-linkage definition,
/// `[dcl.link]/6-7`) when selected outermost namespace openings are renamed in
/// place. Apply the opening name edits and replace the returned namespace
/// span with the new path using the requested form (or keep the declarator
/// verbatim when `declarator.unchanged` is `Some(...)`).
///
/// # Errors
/// The selected openings, declarator lookup, C-linkage conflict check, or
/// requested source shape do not give enough evidence at the original position.
pub fn respell_namespace_declarator_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
    form: MemberDeclaratorForm,
) -> Result<InPlaceMemberDeclaratorEdit, RequalReason> {
    if let Some(edit) = try_unchanged_c_language_linkage_in_place(session, id, openings, new_root)?
    {
        return Ok(edit);
    }
    let definition = NamespaceDefinition::new(session, id, openings, new_root)?;
    let decl = &definition.declarator;
    let extent = decl.extent(session)?;
    let projection = definition.projection(session);
    let rooted = form != MemberDeclaratorForm::Unrooted;
    let declarator = declarator_edit(
        session,
        (decl.declaration, decl.row, extent),
        form,
        || {
            definition.verify_spelling(session, id, rooted, !rooted)?;
            Ok(definition.path.clone())
        },
        |at| {
            check_return_type(session, extent, at, |name, expected| {
                projection.verify_return_type(decl.declaration, decl.owner, at, name, expected)
            })
        },
    )?;
    let replace_namespace = Span::new(definition.original.start, extent.name.lo);
    Ok(InPlaceMemberDeclaratorEdit { declarator, replace_namespace })
}

fn try_unchanged_c_language_linkage_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
) -> Result<Option<InPlaceMemberDeclaratorEdit>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    if session.opening_split || !session.cf.is_empty() || openings.is_empty() {
        return Ok(None);
    }
    let Some(info) = inspect_unqualified_c_linkage(session, id)? else {
        return Ok(None);
    };
    let decl = ast.decls.get(info.declaration);
    let is_definition = if decl.kind() == DeclKind::Var {
        ast.is_var_definition(info.declaration)
    } else {
        decl.misc().is_definition()
    };
    if !is_definition {
        return Err(R::UnsupportedForm);
    }
    let first_root = outer_opening(ast, openings[0])?;
    let old_root = ast.decls.get(first_root.decl).name().as_ident().ok_or(R::UnsupportedForm)?;
    let selected = selected_openings(session, openings, old_root, new_root)?;
    let touches_selected = ast.redecls_of(info.entity).any(|r| {
        namespace_parent(ast, r, true).is_some_and(|lex| under_opening(ast, lex, &selected))
    });
    if !touches_selected {
        return Err(R::QualifierUnstable);
    }
    let original = session.original_lookup()?;
    let conflict_free = original
        .c_language_linkage_conflict_free(
            info.original.start,
            info.lexical,
            NsRef::Real(ast.tu),
            info.entity,
            info.original.name,
        )
        .map_err(lookup_refusal)?;
    if !conflict_free {
        return Err(R::QualifierUnstable);
    }
    let declarator = MemberDeclaratorEdit {
        namespace_prefix: Vec::new(),
        declarator_id: info.extent.name,
        trailing_return: None,
        unchanged: Some(UnchangedDeclarator::CLanguageLinkage(info.record)),
    };
    let replace_namespace = Span::new(info.extent.name.lo, info.extent.name.lo);
    Ok(Some(InPlaceMemberDeclaratorEdit { declarator, replace_namespace }))
}

struct NamespaceDefinition<'a> {
    declarator: NamespaceDeclarator<'a>,
    original: WrittenName,
    path: Vec<Symbol>,
    selected: HashSet<DeclId>,
}

impl<'a> NamespaceDefinition<'a> {
    fn new(
        session: &RequalSession<'a, '_>,
        id: WrittenRefId,
        openings: &[DeclId],
        new_root: Symbol,
    ) -> Result<Self, RequalReason> {
        use RequalReason as R;
        let ast = session.ast;
        if session.opening_split || !session.cf.is_empty() || openings.is_empty() {
            return Err(R::UnsupportedForm);
        }
        let declarator = NamespaceDeclarator::new(session, id)?;
        let declaration = declarator.declaration;
        let decl = ast.decls.get(declaration);
        let is_definition = if decl.kind() == DeclKind::Var {
            ast.is_var_definition(declaration)
        } else {
            decl.misc().is_definition()
        };
        if !is_definition
            || ast.spec_info(declaration).is_some()
            || ast.described_template(declaration).is_some()
        {
            return Err(R::UnsupportedForm);
        }
        if ast.primary_context(declarator.lexical) == declarator.owner {
            return Err(R::DeclaratorId);
        }

        let original = written_name(session, id, declarator.row)?;
        if original.qualifier.is_empty() || original.name != decl.name() {
            return Err(R::DeclaratorId);
        }
        let lookup = session.original_lookup()?;
        let mut path = lookup
            .path(NsRef::Real(declarator.owner))
            .map_err(|_| R::NoEvidence)?
            .ok_or(R::UnsupportedForm)?;
        let first = path.first_mut().ok_or(R::NotNamespaceMember)?;
        let old_root = *first;
        *first = new_root;
        let selected = selected_openings(session, openings, old_root, new_root)?;
        verify_owner_path(ast, declarator.owner, &selected)?;
        Ok(Self { declarator, original, path, selected })
    }

    fn projection<'s, 'c>(
        &'s self,
        session: &'s RequalSession<'a, 'c>,
    ) -> OpeningLookup<'s, 'a, 'c> {
        OpeningLookup {
            session,
            selected: &self.selected,
            definition: self.declarator.declaration,
            at: self.declarator.row.range.lo,
        }
    }

    fn verify_spelling(
        &self,
        session: &RequalSession<'a, '_>,
        id: WrittenRefId,
        rooted: bool,
        boundary: bool,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let ast = session.ast;
        let NamespaceDeclarator { declaration, owner, lexical, row, .. } = self.declarator;
        let (kind, _) = lookup_kind(ast, id, row, true)?;
        let scopes = check_edit_site_with_boundary(
            session,
            id,
            row,
            &self.original,
            &self.path,
            &self.path,
            rooted,
            boundary,
        )?;
        if !scopes.is_only(lexical) && !scopes.is_only(ast.primary_context(lexical)) {
            return Err(R::NoEvidence);
        }
        if lexical != ast.tu
            && (!under_opening(ast, lexical, &self.selected) || !encloses(ast, lexical, owner))
        {
            return Err(R::QualifierUnstable);
        }
        let projection = self.projection(session);
        if !rooted {
            projection.verify_fresh_root(self.original.start, scopes.first, self.path[0])?;
        }
        let lookup = session.original_lookup()?;
        let expected = original_found_set(session, id, row, &self.original, (scopes.first, kind))?;
        let found = projection.find(owner, self.original.name, kind)?;
        let keys = found_set(ast, lookup, kind, &found).ok_or(R::QualifierUnstable)?;
        if keys != expected || !keys.iter().any(|&(d, _)| d == ast.first(declaration)) {
            return Err(R::QualifierUnstable);
        }
        Ok(())
    }
}

/// Source edits for one independently checked class or namespace member form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InPlaceMemberDeclaratorEdit {
    /// The declarator-id, replacement path and optional trailing-return edit.
    pub declarator: MemberDeclaratorEdit,
    /// Replace this original namespace prefix, including a written root,
    /// with the new prefix. An empty span inserts it before the retained name.
    pub replace_namespace: Span,
}

/// Certifies a kept member definition when selected outermost namespace
/// openings are renamed in place. The opening IDs and fresh root follow
/// [`respell_out_of_line_in_place`]. Use a session with an empty counterfactual.
/// The caller applies the opening name edits and checks other references in
/// the signature and body separately.
/// # Errors
/// The exact opening partition, declarator binding or requested spelling
/// cannot be certified at the original source position.
pub fn respell_member_declarator_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
    form: MemberDeclaratorForm,
) -> Result<InPlaceMemberDeclaratorEdit, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    if session.opening_split || !session.cf.is_empty() || openings.is_empty() {
        return Err(R::UnsupportedForm);
    }
    let member = MemberDeclarator::new(session, id)?;
    let declaration =
        ast.template_info(member.member).and_then(|i| i.pattern).unwrap_or(member.member);
    let node = ast.decls.get(declaration);
    if ast.member_spec_info(declaration).is_some_and(|(_, s)| {
        matches!(
            s.kind,
            SpecKind::ExplicitInstantiationDeclaration | SpecKind::ExplicitInstantiationDefinition
        )
    }) {
        return Err(R::MemberSpecialization);
    }
    let defined = if node.kind() == DeclKind::Var {
        ast.is_var_definition(declaration)
    } else {
        node.misc().is_definition()
    };
    if !defined {
        return Err(R::UnsupportedForm);
    }
    let class_row = ast.written_refs.get(member.class);
    let original = written_name(session, member.class, class_row)?;
    if original.start != member.extent.qual {
        return Err(R::NoEvidence);
    }
    if ast.decls.get(member.member).name().kind() == DeclNameKind::Conversion
        && !written_builtin_conversion_type(session, member.row)?
    {
        return Err(R::ConversionTypeLookup);
    }
    let owner = owning_class(session, member.owner, class_row.range.lo)?;
    let lookup = session.original_lookup()?;
    let mut path = lookup
        .path(NsRef::Real(owner.namespace))
        .map_err(|_| R::NoEvidence)?
        .ok_or(R::UnsupportedForm)?;
    let old_root = *path.first().ok_or(R::NotNamespaceMember)?;
    path[0] = new_root;
    let selected = selected_openings(session, openings, old_root, new_root)?;
    verify_owner_path(ast, owner.namespace, &selected)?;
    let projection = OpeningLookup {
        session,
        selected: &selected,
        definition: member.member,
        at: class_row.range.lo,
    };
    projection.verify_member_owner(&member, &owner)?;
    let declarator = member.edit(
        session,
        form,
        || {
            projection.verify_member_spelling(&member, &original, &owner, &path, form)?;
            Ok(path)
        },
        |at| {
            check_return_type(session, member.extent, at, |name, expected| {
                projection.verify_return_type(member.member, owner.namespace, at, name, expected)
            })
        },
    )?;
    let replace_namespace = Span::new(original.start, class_row.range.lo);
    Ok(InPlaceMemberDeclaratorEdit { declarator, replace_namespace })
}

pub(super) struct MemberOwner {
    pub(super) namespace: DeclId,
    pub(super) declaration: DeclId,
    pub(super) definitions: Vec<DeclId>,
}

/// Follow a concrete class instantiation back to its primary. The edit
/// needs each enclosing class definition to stay in the selected text,
/// including an enclosing class defined out of line.
pub(super) fn owning_class(
    session: &RequalSession<'_, '_>,
    mut record: DeclId,
    at: Loc,
) -> Result<MemberOwner, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let mut definitions = Vec::new();
    loop {
        let pattern = match ast.spec_info(record) {
            None => record,
            Some((_, s))
                if matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                    && s.from_args.is_none() =>
            {
                ast.template_info(s.template)
                    .and_then(|t| t.pattern)
                    .ok_or(R::MemberSpecialization)?
            }
            Some(_) => return Err(R::MemberSpecialization),
        };
        let definition = ast.definition(pattern).ok_or(R::NoEvidence)?;
        let start = ast.decl_extent(definition).ok_or(R::NoEvidence)?.full.lo;
        if !is_before_in_tu(session.sm, start, at) {
            return Err(R::QualifierUnstable);
        }
        definitions.push(definition);
        let parent = ast.decls.get(pattern).ctx().ok_or(R::DeclaratorId)?;
        if ast.decls.record(parent).is_some() {
            record = parent;
            continue;
        }
        let owner = namespace_parent(ast, pattern, false).ok_or(R::NotNamespaceMember)?;
        let class = ast.described_template(pattern).unwrap_or(pattern);
        return Ok(MemberOwner { namespace: owner, declaration: ast.first(class), definitions });
    }
}

pub(super) fn selected_openings(
    session: &RequalSession<'_, '_>,
    openings: &[DeclId],
    old_root: Symbol,
    new_root: Symbol,
) -> Result<HashSet<DeclId>, RequalReason> {
    use RequalReason as R;

    let ast = session.ast;
    let opts = ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let spelling = new_root.as_str(ast.symbols());
    let keywords = Keywords::with_std(
        ast.symbols(),
        opts.gnu,
        opts.std >= Std::Cxx11,
        opts.std >= Std::Cxx26,
        22,
    );
    if !is_identifier(spelling)
        || !keywords.is_ident(new_root)
        || alternative_token(spelling).is_some()
    {
        return Err(R::UnsupportedForm);
    }
    if ast.lookup_local(ast.tu, DeclName::ident(new_root)).iter().next().is_some() {
        return Err(R::QualifierUnstable);
    }
    let mut selected = HashSet::new();
    for &opening in openings {
        let root = outer_opening(ast, opening)?;
        if ast.decls.get(root.decl).name() != DeclName::ident(old_root)
            || ast
                .decls
                .namespace(ast.primary_context(root.decl))
                .is_some_and(NamespaceData::is_inline)
            || root.rbrace.is_none()
        {
            return Err(R::UnsupportedForm);
        }
        let name = root.name.ok_or(R::UnsupportedForm)?;
        let raw = lex_written_name(session, name, name.hi)?;
        if !matches!(raw.as_slice(), [token] if token.kind == TokKind::Identifier(old_root) && token.span == name)
        {
            return Err(R::UnsupportedForm);
        }
        match ast.macro_state_at(new_root, name.lo) {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(new_root)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
        selected.insert(root.decl);
    }
    Ok(selected)
}

pub(super) fn outer_opening(
    ast: &Ast,
    opening: DeclId,
) -> Result<kiln_ast::decl_extents::NamespaceDef, RequalReason> {
    let mut root = ast.namespace_def(opening).ok_or(RequalReason::UnsupportedForm)?;
    while root.parent != ast.tu {
        root = ast.namespace_def(root.parent).ok_or(RequalReason::UnsupportedForm)?;
    }
    Ok(root)
}

/// The innermost namespace on the declaration's ownership or lexical path.
/// A class or block instead of a namespace cannot host this edit.
pub(super) fn namespace_parent(ast: &Ast, d: DeclId, lexical: bool) -> Option<DeclId> {
    let mut at = if lexical { ast.decls.lexical_ctx(d) } else { ast.decls.get(d).ctx() };
    while let Some(ctx) = at {
        match ast.decls.get(ctx).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => {
                return Some(if lexical { ctx } else { ast.primary_context(ctx) });
            }
            DeclKind::LinkageSpec | DeclKind::Export => at = ast.decls.lexical_ctx(ctx),
            _ => return None,
        }
    }
    None
}

/// Each retained qualifier component must denote one directly nested
/// namespace. An alternate through an inline set can be invisible to the
/// original spelling (which might use an alias) and ambiguous in the new one.
fn verify_owner_path(
    ast: &Ast,
    mut child: DeclId,
    selected: &HashSet<DeclId>,
) -> Result<(), RequalReason> {
    use RequalReason as R;

    while child != ast.tu {
        let parent = namespace_parent(ast, child, false).ok_or(R::NoEvidence)?;
        if parent != ast.tu {
            let name = ast.decls.get(child).name();
            if ast.lookup_local(parent, name).iter_with_flags().any(|(d, flags)| {
                flags.contains(LookupFlags::VIA_INLINE)
                    || ast.decls.get(d).kind() != DeclKind::Namespace
                    || ast.primary_context(d) != child
            }) {
                return Err(R::QualifierUnstable);
            }
        }
        for opening in ast.redecls_of(child) {
            if under_opening(ast, opening, selected)
                && namespace_parent(ast, opening, true)
                    .is_none_or(|lexical| ast.primary_context(lexical) != parent)
            {
                return Err(R::NoEvidence);
            }
        }
        child = parent;
    }
    Ok(())
}

fn encloses(ast: &Ast, lexical: DeclId, mut owner: DeclId) -> bool {
    let parent = ast.primary_context(lexical);
    while let Some(upper) = namespace_parent(ast, owner, false) {
        if upper == parent {
            return true;
        }
        if upper == ast.tu {
            break;
        }
        owner = upper;
    }
    false
}

fn under_opening(ast: &Ast, mut at: DeclId, selected: &HashSet<DeclId>) -> bool {
    while let Some(opening) = ast.namespace_def(at) {
        if selected.contains(&opening.decl) || selected.contains(&opening.first_decl) {
            return true;
        }
        at = opening.parent;
    }
    false
}

#[derive(Clone, Copy)]
struct OpeningLookup<'a, 'b, 'c> {
    session: &'a RequalSession<'b, 'c>,
    selected: &'a HashSet<DeclId>,
    definition: DeclId,
    at: Loc,
}

impl OpeningLookup<'_, '_, '_> {
    fn carries(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        let mut scope = ast.decls.lexical_ctx(d);
        while let Some(c) = scope {
            match ast.decls.get(c).kind() {
                DeclKind::Namespace => return under_opening(ast, c, self.selected),
                DeclKind::TranslationUnit => return false,
                _ => scope = ast.decls.lexical_ctx(c),
            }
        }
        false
    }

    fn verify_member_owner(
        &self,
        member: &MemberDeclarator<'_>,
        owner: &MemberOwner,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let ast = self.session.ast;
        let lexical = namespace_parent(ast, member.member, true).ok_or(R::DeclaratorId)?;
        if lexical != ast.tu
            && (!under_opening(ast, lexical, self.selected)
                || ast.primary_context(lexical) != owner.namespace
                    && !encloses(ast, lexical, owner.namespace))
        {
            return Err(R::QualifierUnstable);
        }
        if !ast.redecls_of(owner.declaration).any(|d| self.carries(d)) {
            return Err(R::QualifierUnstable);
        }
        if ast.redecls_of(owner.declaration).any(|d| !self.carries(d)) {
            return Err(R::KeptClassRedeclaration);
        }
        if self
            .session
            .original_lookup()?
            .keeps_template_move_declaration(owner.declaration, |d| self.carries(d))
            .map_err(|_| R::NoEvidence)?
        {
            return Err(R::MemberSpecialization);
        }
        if owner.definitions.iter().any(|&d| !self.carries(d)) {
            return Err(R::KeptClassRedeclaration);
        }
        Ok(())
    }

    fn verify_member_spelling(
        &self,
        member: &MemberDeclarator<'_>,
        original: &WrittenName,
        owner: &MemberOwner,
        path: &[Symbol],
        form: MemberDeclaratorForm,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let session = self.session;
        let ast = session.ast;
        let row = ast.written_refs.get(member.class);
        let rooted = form != MemberDeclaratorForm::Unrooted;
        check_namespace_token(ast, original, true)?;
        let scopes = check_edit_site_with_boundary(
            session,
            member.class,
            row,
            original,
            path,
            path,
            rooted,
            !rooted,
        )?;
        let lookup = session.original_lookup()?;
        let kind = LookupKind::Nested;
        let expected =
            original_found_set(session, member.class, row, original, (scopes.first, kind))?;
        let found = self.find(owner.namespace, original.name, kind)?;
        if found_set(ast, lookup, kind, &found).as_ref() != Some(&expected)
            || expected.as_slice() != [(owner.declaration, owner.declaration)]
        {
            return Err(R::QualifierUnstable);
        }

        let recorded_scope = scopes.is_only(row.enclosing.unwrap_or(ast.tu));
        for (i, enclosing) in scopes.iter().enumerate() {
            if !recorded_scope && (i == 0 || !original.rooted) {
                check_original_namespace_found(ast, lookup, original, enclosing, kind, &expected)?;
            }
            if !rooted {
                self.verify_fresh_root(original.start, enclosing, path[0])?;
            }
        }
        Ok(())
    }

    fn verify_fresh_root(
        &self,
        at: Loc,
        enclosing: DeclId,
        root: Symbol,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        // A pre-existing candidate can shadow the fresh root or join its
        // lookup set through a using-directive.
        let competing = self
            .session
            .original_lookup()?
            .lookup(at, enclosing, &[], false, DeclName::ident(root), LookupKind::Nested)
            .map_err(|_| R::NoEvidence)?
            .ok_or(R::QualifierUnstable)?;
        competing.found.is_not_found().then_some(()).ok_or(R::QualifierUnstable)
    }

    fn verify_return_type(
        &self,
        declaration: DeclId,
        mut owner: DeclId,
        at: Loc,
        name: &ReturnName,
        expected: &[(DeclId, DeclId)],
    ) -> Result<(), RequalReason> {
        let session = self.session;
        let ast = session.ast;
        let lookup = session.original_lookup()?;
        let refusal = RequalReason::TrailingReturnLookup;
        if let Some(NsRef::Real(scope)) = name.scope {
            // Every written prefix component is checked separately. For
            // the qualified step require direct ownership in an unchanged
            // namespace, so a retained reopening cannot supply the name.
            let [(decl, found)] = expected else { return Err(refusal) };
            return (decl == found
                && namespace_parent(ast, *decl, false) == Some(scope)
                && !self.namespace_changes(scope)
                && !self.namespace_changes(*decl))
            .then_some(())
            .ok_or(refusal);
        }
        if name.rooted || !name.qualifier.is_empty() || name.scope.is_some() {
            return Err(refusal);
        }
        let kind = name.kind;
        let name = name.name;
        lookup.check_declarator_type_scope(at, declaration, name, kind).map_err(|_| refusal)?;
        let at_return = Self { at, ..*self };
        while owner != ast.tu {
            if at_return.has_using(owner, name, true) {
                return Err(refusal);
            }
            let candidates = at_return.find(owner, name, kind).map_err(|_| refusal)?;
            if !candidates.is_not_found() {
                return (found_set(ast, lookup, kind, &candidates).as_deref() == Some(expected))
                    .then_some(())
                    .ok_or(refusal);
            }
            owner = namespace_parent(ast, owner, false).ok_or(refusal)?;
        }
        // A type visible only through an old using-directive can disappear
        // from its nominated namespace. Require a direct global member.
        if !matches!(expected, [(decl, found)] if decl == found
            && namespace_parent(ast, *decl, false) == Some(ast.tu)
            && !self.namespace_changes(*decl))
        {
            return Err(refusal);
        }
        let candidates = lookup
            .lookup(at, ast.tu, &[], false, name, kind)
            .map_err(|_| refusal)?
            .ok_or(refusal)?;
        (found_set(ast, lookup, kind, &candidates.found).as_deref() == Some(expected))
            .then_some(())
            .ok_or(refusal)
    }

    fn namespace_changes(&self, namespace: DeclId) -> bool {
        let ast = self.session.ast;
        ast.decls.get(namespace).kind() == DeclKind::Namespace
            && ast.redecls_of(namespace).any(|d| under_opening(ast, d, self.selected))
    }

    fn find(
        &self,
        owner: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<NsLookupResult, RequalReason> {
        use RequalReason as R;
        let ast = self.session.ast;
        if self.has_using(owner, name, false) {
            return Err(R::NoEvidence);
        }
        let vis = ast.module_visibility();
        let mut direct = Vec::new();
        for (entry, flags) in ast.lookup_local(owner, name).iter_with_flags() {
            if flags.contains(LookupFlags::ADL_ONLY) {
                continue;
            }
            if flags.contains(LookupFlags::VIA_INLINE)
                || ast.shadow_using(entry).is_some()
                || ast.decls.get(entry).kind() == DeclKind::Using
            {
                // Projecting a using-declaration or an inline set can
                // change which declarations that entry stands for.
                return Err(R::NoEvidence);
            }
            let mut earlier = Vec::new();
            let mut kept = false;
            for raw in ast.redecls_of(entry) {
                let decl = ast.decls.get(raw);
                let carried = raw == self.definition
                    || namespace_parent(ast, raw, true).is_some_and(|ns| {
                        ast.primary_context(ns) == owner && under_opening(ast, ns, self.selected)
                    });
                if !carried {
                    kept = true;
                    continue;
                }
                if ast.modules.owner(raw).unit != 0
                    || decl.has(DeclFlags::INVALID)
                    || decl.misc().friend() != FriendKind::None
                    || decl.misc().local_extern()
                    || self
                        .session
                        .sm
                        .offset_of(self.session.sm.expansion_loc(decl.loc()))
                        .is_none()
                {
                    return Err(R::NoEvidence);
                }
                if raw != self.definition && is_before_in_tu(self.session.sm, decl.loc(), self.at) {
                    earlier.push(raw);
                }
            }
            if !earlier.is_empty() && kept {
                return Err(R::QualifierUnstable);
            }
            direct.extend(earlier);
        }
        // An own-set with a prior declaration of the definition stops the
        // qualified using-directive search. Keep normal name hiding, lookup
        // filtering and overload classification on the remaining candidates.
        let filtered = ast.filter_lookup(
            direct,
            kind,
            &mut |d| ast.accept_lookup(d, kind, ast.lang_c),
            &mut |d| ast.module_visible_redecl(d, &vis),
        );
        Ok(ast.classify_ns_lookup(&filtered, kind))
    }

    fn has_using(&self, owner: DeclId, name: DeclName, directives: bool) -> bool {
        let ast = self.session.ast;
        let mut contexts: Vec<_> = ast
            .redecls_of(owner)
            .filter(|&opening| under_opening(ast, opening, self.selected))
            .collect();
        while let Some(ctx) = contexts.pop() {
            for d in ast.members(ctx) {
                let decl = ast.decls.get(d);
                match decl.kind() {
                    DeclKind::Export | DeclKind::LinkageSpec => contexts.push(d),
                    DeclKind::Namespace
                        if directives
                            && ast
                                .decls
                                .namespace(ast.primary_context(d))
                                .is_some_and(NamespaceData::is_inline) =>
                    {
                        contexts.push(d);
                    }
                    DeclKind::UsingDirective
                        if directives
                            && (!decl.loc().is_valid()
                                || is_before_in_tu(self.session.sm, decl.loc(), self.at)) =>
                    {
                        return true;
                    }

                    DeclKind::Using | DeclKind::UsingEnum
                        if (decl.name() == name
                            || ast.using_shadows(d).any(|s| ast.decls.get(s).name() == name))
                            && is_before_in_tu(self.session.sm, decl.loc(), self.at) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }
}
