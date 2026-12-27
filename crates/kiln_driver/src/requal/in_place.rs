//! Qualifier admission for a definition whose namespace opening changes in place.

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, LinkageLang, NamespaceData};
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{NnsId, QualType, TemplateNameId};
use kiln_ast::lookup::{LookupFlags, LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind, OverloadedOperator};
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{Nns, TemplateName, TypeView};
use kiln_ast::written_refs::{
    AdlSet, PatternNode, QualLink, QualStep, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER,
    REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, RefLookup, RefRole, Route, RouteState, SEARCH_ADL,
    WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_pp::Place;
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use super::landing::{
    self, HeaderPlan, LandingReason, MacroMode, RenamedHeader, placement_certificate,
};
use super::member::{
    MemberDeclarator, ReturnName, UnchangedDeclarator, check_return_type, declarator_edit,
};
use super::namespace_declarator::{
    NamespaceDeclarator, UnqualifiedCLinkage, inspect_unqualified_c_linkage,
    try_unchanged_c_language_linkage,
};
use super::{
    FoundKey, MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason, RequalSession, WrittenName,
    check_edit_site_with_boundary, check_namespace_token, check_original_namespace_found,
    check_spelling, found_set, is_local_var_or_param, lex_written_name, lookup_kind,
    lookup_refusal, original_found_set, positioned_found_set, reflects_type_id,
    written_builtin_conversion_type, written_name,
};

/// Checks a qualified out-of-line namespace definition at its written site
/// when selected openings of its outermost namespace change to `new_root`.
/// Each selected ID identifies a lexical opening, including a component of
/// a nested-namespace-definition. Note that passing a nested opening
/// selects its enclosing top-level opening and renames the outermost
/// namespace, not the nested namespace itself; to rename a namespace below
/// the top level, build a split session with
/// [`RequalSession::with_nested_split_segments`] and query it with
/// [`super::respell_admissible`], [`super::respell_admissible_projected`],
/// or [`super::respell_admissible_written`]. The caller replaces the
/// outermost name token of that opening and writes the returned path with a
/// leading `::` in the definition's declarator-id. Neither edit moves text.
///
/// This query checks the namespace and the complete declarator lookup set
/// at the original position, including a prior owning declaration. It
/// uses the unit's declaration identities and types. The caller checks
/// other uses and edits independently, including names in the definition's
/// signature and body. The destination root is new in the unit, or names an
/// ordinary namespace at translation-unit scope, which the edit reopens
/// (WP-6068): the path must then also be admissible where the members of both
/// are joined.
///
/// An unqualified C-language-linkage definition outside the selected openings
/// whose name binds in its own namespace scope has no rooted spelling: it
/// names the same entity whatever namespace encloses the other declarations
/// (`[dcl.link]/6-7`), and a qualified declarator-id would remove its own
/// binding. The query then returns [`RequalReason::Unchanged`] carrying
/// [`UnchangedDeclarator::CLanguageLinkage`]: keep the declaration as written
/// (WP-5408).
///
/// # Errors
/// The unit lacks applicable source or lookup evidence, the edit is
/// spelled through a macro, or the projected namespace does not provide
/// the same lookup set and ownership. [`RequalReason::Unchanged`] is the
/// keep-as-written verdict above, not a refusal.
pub fn respell_out_of_line_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
) -> Result<Vec<Symbol>, RequalReason> {
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    respell_qualified_out_of_line_in_place(session, id, openings, new_root).map_err(|reason| {
        retained_c_linkage_in_place(session, id, openings, new_root)
            .map_or(reason, RequalReason::Unchanged)
    })
}

fn respell_qualified_out_of_line_in_place(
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
    verify_retained_use_sites(session, &definition.selected)?;
    verify_reopened_root(
        session,
        openings,
        (&definition.original, id),
        &definition.path,
        |split, replaced, target| {
            let form = MemberDeclaratorForm::ParenthesizedRooted;
            super::respell_namespace_declarator_admissible(split, id, replaced, target, form)
        },
    )?;
    Ok(definition.path)
}

/// Certifies one form of a qualified namespace function or variable
/// definition (or an unchanged unqualified C-language-linkage definition,
/// `[dcl.link]/6-7`) when selected outermost namespace openings are renamed in
/// place. Passing a nested opening selects its enclosing top-level opening and
/// renames the outermost namespace, not the nested namespace itself; to rename
/// a namespace below the top level, build a split session with
/// [`RequalSession::with_nested_split_segments`] and query the session
/// directly. Apply the opening name edits and replace the returned namespace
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
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;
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
    verify_retained_use_sites(session, &definition.selected)?;
    verify_reopened_root(
        session,
        openings,
        (&definition.original, id),
        &definition.path,
        |split, replaced, target| {
            super::respell_namespace_declarator_admissible(split, id, replaced, target, form)
        },
    )?;
    Ok(InPlaceMemberDeclaratorEdit {
        declarator,
        replace_namespace,
        renamed_headers: definition.renamed_headers,
        macro_argument_edits: Vec::new(),
    })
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
    let SelectedOpenings { selected, renamed_headers, .. } =
        selected_openings_inner(session, openings, old_root, new_root, false)?;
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
    verify_retained_use_sites(session, &selected)?;
    let declarator = MemberDeclaratorEdit {
        namespace_prefix: Vec::new(),
        declarator_id: info.extent.name,
        trailing_return: None,
        unchanged: Some(UnchangedDeclarator::CLanguageLinkage(info.record)),
    };
    let replace_namespace = Span::new(info.extent.name.lo, info.extent.name.lo);
    Ok(Some(InPlaceMemberDeclaratorEdit {
        declarator,
        replace_namespace,
        renamed_headers,
        macro_argument_edits: Vec::new(),
    }))
}

/// WP-5408: the keep-as-written verdict for an unqualified C-language-linkage
/// definition (`[dcl.link]/6-7`) outside the selected openings whose name
/// binds in its own namespace scope, under the plain in-place session. Any
/// missing evidence gives `None`, so the caller keeps its own refusal.
fn retained_c_linkage_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
) -> Option<UnchangedDeclarator> {
    let ast = session.ast;
    let info = inspect_unqualified_c_linkage(session, id).ok()??;
    if !binds_in_own_namespace(ast, &info) {
        return None;
    }
    let mut selected = HashSet::new();
    for &opening in openings {
        selected.insert(outer_opening(ast, opening).ok()?.decl);
    }
    if under_opening_any_linkage(ast, info.lexical, &selected) {
        return None;
    }
    let edit =
        try_unchanged_c_language_linkage_in_place(session, id, openings, new_root).ok()??;
    edit.declarator.unchanged
}

/// WP-5408: the same verdict under an in-place opening split
/// ([`RequalSession::with_retained_openings`] or
/// [`RequalSession::with_split_segments`]) for a definition that the split
/// leaves outside every moved opening or segment, checked against `replaced`
/// and `target` as [`super::respell_namespace_declarator_admissible`] checks
/// them (only `replaced == 0` can qualify).
pub(super) fn retained_c_linkage_split(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
) -> Option<UnchangedDeclarator> {
    let ast = session.ast;
    if !session.opening_split || !session.cf.is_empty() {
        return None;
    }
    session.require_forwarder_admission().ok()?;
    let info = inspect_unqualified_c_linkage(session, id).ok()??;
    let decl = ast.decls.get(info.declaration);
    let is_definition = if decl.kind() == DeclKind::Var {
        ast.is_var_definition(info.declaration)
    } else {
        decl.misc().is_definition()
    };
    if !is_definition || !binds_in_own_namespace(ast, &info) {
        return None;
    }
    if session.edited_lookup().ok()?.in_renamed_opening(info.declaration).ok()? {
        return None;
    }
    let (unchanged, _) = try_unchanged_c_language_linkage(session, id, replaced, target).ok()??;
    Some(unchanged)
}

/// The unqualified declarator-id binds in the namespace scope that lexically
/// encloses it (through linkage specifications), not in another namespace.
fn binds_in_own_namespace(ast: &Ast, info: &UnqualifiedCLinkage) -> bool {
    namespace_parent(ast, info.declaration, false) == Some(ast.primary_context(info.lexical))
}

/// The split session that answers for the openings of the last in-place query
/// whose new root reopens a namespace of the unit.
pub(super) struct ReopenedRoot<'a, 'c> {
    openings: Vec<DeclId>,
    new_root: Symbol,
    split: Result<RequalSession<'a, 'c>, RequalReason>,
}

/// Where the renamed openings reopen a namespace of the unit, asks the split
/// projection for the same spelling: only it joins the members of the reopened
/// namespace with the moved ones. `owner` is the row whose qualifier names the
/// owning namespace. The queries of one plan share one split session.
fn verify_reopened_root(
    session: &RequalSession<'_, '_>,
    openings: &[DeclId],
    (original, owner): (&WrittenName, WrittenRefId),
    path: &[Symbol],
    respell: impl FnOnce(
        &RequalSession<'_, '_>,
        u8,
        NsRef,
    ) -> Result<MemberDeclaratorEdit, RequalReason>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let &new_root = path.first().ok_or(R::NotNamespaceMember)?;
    if ast.lookup_local(ast.tu, DeclName::ident(new_root)).iter().next().is_none() {
        return Ok(());
    }
    let mut kept = session.reopened_root.borrow_mut();
    if !kept.as_ref().is_some_and(|k| k.new_root == new_root && k.openings == openings) {
        let split = RequalSession::with_retained_openings(
            ast,
            session.sm,
            session.pp,
            openings,
            new_root,
            &[],
        );
        #[cfg(test)]
        session.reopened_root_builds.set(session.reopened_root_builds.get() + 1);
        *kept = Some(Box::new(ReopenedRoot { openings: openings.to_vec(), new_root, split }));
    }
    let split = match kept.as_ref().map(|k| &k.split) {
        Some(Ok(split)) => split,
        Some(&Err(reason)) => return Err(reason),
        None => return Err(R::NoEvidence),
    };
    let replaced = u8::try_from(original.qualifier.len()).map_err(|_| R::UnsupportedForm)?;
    let target = super::projected_respell_target(split, owner, replaced)?;
    // The caller checks the names in the definition's body.
    split.checking_ool_body.set(true);
    let edit = respell(split, replaced, target)?;
    // `path` is the path of the row's owner with the new root in front, and
    // `target` the same owner in the projection.
    debug_assert_eq!(edit.namespace_prefix, path, "both roads name one namespace");
    (edit.namespace_prefix == path).then_some(()).ok_or(R::QualifierUnstable)
}

fn semantic_parent_is_tu(ast: &Ast, namespace: DeclId) -> bool {
    namespace_parent(ast, ast.primary_context(namespace), false) == Some(ast.tu)
}

struct NamespaceDefinition<'a> {
    declarator: NamespaceDeclarator<'a>,
    original: WrittenName,
    path: Vec<Symbol>,
    selected: HashSet<DeclId>,
    renamed_headers: Vec<RenamedHeader>,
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
        let SelectedOpenings { selected, renamed_headers, .. } =
            selected_openings_inner(session, openings, old_root, new_root, false)?;
        verify_owner_path(ast, declarator.owner, &selected)?;
        Ok(Self { declarator, original, path, selected, renamed_headers })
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
            Some(declaration),
            row,
            &self.original,
            &self.path,
            &self.path,
            rooted,
            boundary,
        )?;
        let Some(scope) = scopes.single().map(|s| skip_cxx_linkage(ast, s)) else {
            return Err(R::NoEvidence);
        };
        if scope != lexical && scope != ast.primary_context(lexical) {
            return Err(R::NoEvidence);
        }
        if lexical != ast.tu
            && (!under_opening(ast, lexical, &self.selected) || !encloses(ast, lexical, owner))
        {
            return Err(R::QualifierUnstable);
        }
        let projection = self.projection(session);
        if !rooted {
            projection.verify_destination_root(self.original.start, scopes.first, self.path[0])?;
        }
        let lookup = session.original_lookup()?;
        let expected = original_found_set(session, id, row, &self.original, (scopes.first, kind))?;
        let found = projection.find(owner, self.original.name, kind)?;
        let keys = found_set(ast, lookup, kind, &found).ok_or(R::QualifierUnstable)?;
        if keys != expected
            || !keys.iter().any(|key| key.entity_decl() == Some(ast.first(declaration)))
        {
            return Err(R::QualifierUnstable);
        }
        Ok(())
    }
}

/// One macro-argument namespace qualifier respelling certified for a
/// macro-delivered opening in [`respell_member_declarator_in_place`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroArgumentEdit {
    /// File span of the original namespace prefix (including a written root
    /// when present) in the macro invocation's argument text to replace.
    pub replace: Span,
    /// Whether the replacement path carries a leading `::`.
    pub rooted: bool,
    /// New namespace prefix components to write before the retained terminal.
    pub namespace_prefix: Vec<Symbol>,
}

/// Source edits for one independently checked class or namespace member form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InPlaceMemberDeclaratorEdit {
    /// The declarator-id, replacement path and optional trailing-return edit.
    pub declarator: MemberDeclaratorEdit,
    /// Replace this original namespace prefix, including a written root,
    /// with the new prefix. An empty span inserts it before the retained name.
    pub replace_namespace: Span,
    /// Exact file edit site for each selected root opening whose header is
    /// renamed (file text or Rule H macro site; deduplicate by `site` before
    /// editing when openings share a macro).
    pub renamed_headers: Vec<RenamedHeader>,
    /// Macro-argument qualifier respellings certified for invocations of
    /// selected macro-delivered openings, in deterministic source order.
    pub macro_argument_edits: Vec<MacroArgumentEdit>,
}

/// Certifies a kept member definition when selected outermost namespace
/// openings are renamed in place. The opening IDs and destination root follow
/// [`respell_out_of_line_in_place`]: passing a nested opening selects its
/// enclosing top-level opening and renames the outermost namespace, not the
/// nested namespace itself; for a split session or a rename below the top
/// level, build a session with [`RequalSession::with_nested_split_segments`]
/// and query the session directly. A macro-delivered root opening uses Rule H
/// (`[cpp.replace]`, `[cpp.subst]`, `[cpp.rescan]`, `[namespace.def]`) and
/// checks macro-argument respellings and macro-body references. Use a session
/// with an empty counterfactual. The caller applies the opening name edits,
/// macro-argument edits and declarator edit, and checks other references in the
/// signature, body and other translation units separately.
/// # Errors
/// The exact opening partition, macro header or argument certificate,
/// declarator binding or requested spelling cannot be certified at the original
/// source position.
pub fn respell_member_declarator_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
    form: MemberDeclaratorForm,
) -> Result<InPlaceMemberDeclaratorEdit, RequalReason> {
    use RequalReason as R;
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;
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
    let owner = owning_class(session, member.owner, class_row.range.lo, false)?;
    let lookup = session.original_lookup()?;
    let mut path = lookup
        .path(NsRef::Real(owner.namespace))
        .map_err(|_| R::NoEvidence)?
        .ok_or(R::UnsupportedForm)?;
    let old_root = *path.first().ok_or(R::NotNamespaceMember)?;
    path[0] = new_root;
    let SelectedOpenings { selected, renamed_headers, macro_roots } =
        selected_openings_inner(session, openings, old_root, new_root, true)?;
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
            Ok(path.clone())
        },
        |at| {
            check_return_type(session, member.extent, at, |name, expected| {
                projection.verify_return_type(member.member, owner.namespace, at, name, expected)
            })
        },
    )?;
    let replace_namespace = Span::new(original.start, class_row.range.lo);
    verify_retained_use_sites(session, &selected)?;
    verify_reopened_root(
        session,
        openings,
        (&original, member.class),
        &path,
        |split, replaced, target| {
            super::respell_member_declarator_admissible(split, id, replaced, target, form)
        },
    )?;
    let macro_argument_edits = if macro_roots.is_empty() {
        Vec::new()
    } else {
        let old_root_primary =
            ast.primary_context(renamed_headers.first().ok_or(R::UnsupportedForm)?.opening);
        verify_macro_opening_contents(session, openings, &macro_roots, old_root_primary, new_root)?
    };
    Ok(InPlaceMemberDeclaratorEdit {
        declarator,
        replace_namespace,
        renamed_headers,
        macro_argument_edits,
    })
}

pub(super) struct MemberOwner {
    pub(super) namespace: DeclId,
    pub(super) declaration: DeclId,
    pub(super) definitions: Vec<DeclId>,
}

/// Follow a concrete class instantiation back to its primary. The edit
/// needs each enclosing class definition to stay in the selected text,
/// including an enclosing class defined out of line. A split query can request
/// the exact namespace-scope specialization for its qualifier proof.
pub(super) fn owning_class(
    session: &RequalSession<'_, '_>,
    mut record: DeclId,
    at: Loc,
    split_specialization: bool,
) -> Result<MemberOwner, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let mut definitions = Vec::new();
    loop {
        let pattern = match ast.spec_info(record) {
            None if split_specialization
                && ast.partial_spec_info(record).is_some()
                && namespace_parent(ast, record, false).is_none() =>
            {
                return Err(R::MemberSpecialization);
            }
            None => record,
            Some((_, s))
                if matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                    && s.from_args.is_none() =>
            {
                ast.template_info(s.template)
                    .and_then(|t| t.pattern)
                    .ok_or(R::MemberSpecialization)?
            }
            Some((_, s))
                if split_specialization
                    && s.kind == SpecKind::ExplicitSpecialization
                    && namespace_parent(ast, record, false).is_some() =>
            {
                record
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

struct SelectedOpenings {
    selected: HashSet<DeclId>,
    renamed_headers: Vec<RenamedHeader>,
    macro_roots: HashSet<DeclId>,
}

fn selected_openings_inner(
    session: &RequalSession<'_, '_>,
    openings: &[DeclId],
    old_root: Symbol,
    new_root: Symbol,
    allow_macro_headers: bool,
) -> Result<SelectedOpenings, RequalReason> {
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
    // At TU scope the new name may only name an ordinary namespace, as in
    // `validate_new_root`. `verify_reopened_root` then checks the spelling.
    if !super::split::new_root_is_free(ast, ast.tu, new_root)
        || super::split::has_block_scope_extern_collision(ast, ast.tu, new_root)
    {
        return Err(R::QualifierUnstable);
    }
    let mut selected = HashSet::new();
    let mut roots = Vec::new();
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
        if selected.insert(root.decl) {
            roots.push(root);
        }
    }
    let headers = allow_macro_headers
        .then(|| {
            roots.first().map(|r| {
                HeaderPlan::new(
                    ast.primary_context(r.decl),
                    old_root,
                    new_root,
                    selected.iter().copied(),
                    selected.iter().copied(),
                )
            })
        })
        .flatten();
    let mut renamed_headers = Vec::with_capacity(roots.len());
    let mut macro_roots = HashSet::new();
    for root in roots {
        let name = root.name.ok_or(R::UnsupportedForm)?;
        let is_macro_name = name.lo.is_macro() || name.hi.is_macro();
        let site = if is_macro_name && let Some(plan) = &headers {
            plan.certify_name(session, name).map_err(|failure| failure.reason)?
        } else {
            let raw = lex_written_name(session, name, name.hi)?;
            if !matches!(raw.as_slice(), [token] if token.kind == TokKind::Identifier(old_root) && token.span == name)
            {
                return Err(R::UnsupportedForm);
            }
            match super::macro_state(ast, new_root, name.lo)? {
                Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(new_root)),
                Some(MacroState::Undefined) => name.lo,
                None => return Err(R::NoEvidence),
            }
        };
        let definition = headers.as_ref().and_then(|plan| plan.definition_at(site));
        renamed_headers.push(RenamedHeader { opening: root.decl, site, definition });
        if allow_macro_headers
            && (is_macro_name
                || root.namespace_kw.is_macro()
                || root.lbrace.is_macro()
                || root.rbrace.is_some_and(Loc::is_macro))
        {
            macro_roots.insert(root.decl);
        }
    }
    Ok(SelectedOpenings { selected, renamed_headers, macro_roots })
}

fn verify_macro_opening_contents(
    session: &RequalSession<'_, '_>,
    openings: &[DeclId],
    macro_roots: &HashSet<DeclId>,
    old_root_primary: DeclId,
    new_root: Symbol,
) -> Result<Vec<MacroArgumentEdit>, RequalReason> {
    let (ast, sm) = (session.ast, session.sm);
    let split =
        RequalSession::with_retained_openings(ast, sm, session.pp, openings, new_root, &[])?;
    super::object_lookup::settled(&split, || {
        macro_opening_contents(&split, macro_roots, old_root_primary)
    })
}

fn macro_opening_contents(
    split: &RequalSession<'_, '_>,
    macro_roots: &HashSet<DeclId>,
    old_root_primary: DeclId,
) -> Result<Vec<MacroArgumentEdit>, RequalReason> {
    use RequalReason as R;
    let (ast, sm) = (split.ast, split.sm);
    let refs = &ast.written_refs;
    let mut nns_consumed = HashSet::new();
    for (_, row) in refs.iter() {
        if let QualLink::Entry(q) = row.qualifier.link() {
            nns_consumed.insert(q);
        }
    }

    let mut arg_edits: HashMap<Span, MacroArgumentEdit> = HashMap::new();
    for (id, row) in refs.iter() {
        if row.flags & REF_BUILTIN != 0
            || refs.is_dtor_companion(id)
            || (row.role == RefRole::Nns && nns_consumed.contains(&id))
            || !enclosing_in_openings(ast, row.enclosing, macro_roots)
        {
            continue;
        }
        let (qual_rows, orig_rooted) = written_qual_chain(ast, id)?;
        let has_macro_tok = !row.range.lo.is_file()
            || !row.range.hi.is_file()
            || qual_rows.iter().any(|&q| {
                let qr = refs.get(q);
                !qr.range.lo.is_file() || !qr.range.hi.is_file()
            });
        if !has_macro_tok {
            continue;
        }
        if qual_rows.is_empty() && !orig_rooted && skip_unqualified_macro_row(ast, id, row) {
            continue;
        }
        if let Some(edit) =
            try_macro_arg_respell(split, id, &qual_rows, orig_rooted, old_root_primary)?
        {
            match arg_edits.get(&edit.replace) {
                Some(prev) if prev != &edit => {
                    return Err(R::Landing(LandingReason::LandingDiffers));
                }
                Some(_) => {}
                None => {
                    arg_edits.insert(edit.replace, edit);
                }
            }
            continue;
        }
        verify_macro_body_ref_as_written(split, id, row)?;
    }

    let mut edits: Vec<MacroArgumentEdit> = arg_edits.into_values().collect();
    edits.sort_by(|a, b| tu_cmp(sm, a.replace.lo, b.replace.lo));
    Ok(edits)
}

fn enclosing_in_openings(ast: &Ast, mut cur: Option<DeclId>, roots: &HashSet<DeclId>) -> bool {
    while let Some(d) = cur {
        match ast.decls.get(d).kind() {
            DeclKind::Namespace => return under_opening(ast, d, roots),
            DeclKind::TranslationUnit => return false,
            _ => cur = ast.decls.lexical_ctx(d),
        }
    }
    false
}

fn written_qual_chain(
    ast: &Ast,
    id: WrittenRefId,
) -> Result<(Vec<WrittenRefId>, bool), RequalReason> {
    let refs = &ast.written_refs;
    let mut qual_rows = Vec::new();
    let mut cur = id;
    let rooted = loop {
        match refs.get(cur).qualifier.link() {
            QualLink::None | QualLink::Specifier => break false,
            QualLink::Global => break true,
            QualLink::Entry(q) if q.index() < cur.index() && qual_rows.len() < 256 => {
                qual_rows.push(q);
                cur = q;
            }
            QualLink::Entry(_) => return Err(RequalReason::NoEvidence),
        }
    };
    qual_rows.reverse();
    Ok((qual_rows, rooted))
}

fn skip_unqualified_macro_row(ast: &Ast, id: WrittenRefId, row: &WrittenRef) -> bool {
    if row.flags & REF_MEMBER != 0 || matches!(row.how, RefLookup::Member | RefLookup::Injected) {
        return true;
    }
    if matches!(row.role, RefRole::Redecl | RefRole::Elaborated)
        && ast.written_refs.declared(id).is_some_and(|d| d == ast.first(d))
    {
        return true;
    }
    row.entity.is_some_and(|e| {
        is_local_var_or_param(ast, e)
            || matches!(
                ast.decls.get(ast.strip_shadow(e)).kind(),
                DeclKind::TemplateTypeParm
                    | DeclKind::NonTypeTemplateParm
                    | DeclKind::TemplateTemplateParm
            )
    })
}

fn try_macro_arg_respell(
    split: &RequalSession<'_, '_>,
    id: WrittenRefId,
    qual_rows: &[WrittenRefId],
    orig_rooted: bool,
    old_root_primary: DeclId,
) -> Result<Option<MacroArgumentEdit>, RequalReason> {
    use RequalReason as R;
    let ast = split.ast;
    let sm = split.sm;
    let refs = &ast.written_refs;
    let ns_prefix_len = qual_rows
        .iter()
        .take_while(|&&q| {
            refs.get(q).entity.is_some_and(|e| {
                matches!(
                    ast.decls.get(ast.strip_shadow(e)).kind(),
                    DeclKind::Namespace | DeclKind::NamespaceAlias
                )
            })
        })
        .count();
    if ns_prefix_len == 0 {
        return Ok(None);
    }
    let first_is_old_root = refs.get(qual_rows[0]).entity.is_some_and(|e| {
        let stripped = ast.strip_shadow(e);
        ast.decls.get(stripped).kind() == DeclKind::Namespace
            && ast.primary_context(stripped) == old_root_primary
    });
    if !first_is_old_root {
        return Ok(None);
    }
    let kept_row = qual_rows.get(ns_prefix_len).copied().unwrap_or(id);
    let target = split.projected_ref_owner(kept_row)?;
    if !matches!(target, NsRef::New(_)) {
        return Ok(None);
    }
    let replaced = u8::try_from(ns_prefix_len).map_err(|_| R::UnsupportedForm)?;
    let edit = landing::edit_extent(split, id, replaced).ok_or(R::UnsupportedForm)?;
    if edit.span.lo.is_file() || refs.get(id).range.lo.is_file() || refs.get(id).range.hi.is_file()
    {
        return Err(R::InsideMacroInvocation);
    }
    let site = split.pp.written_range(sm, edit.span).map_err(landing::written_refusal)?;
    if !matches!(site.place, Place::Arg { .. }) {
        // Written inside the `#define` body rather than an invocation argument;
        // leave to the body as-written check (which refuses `QualifierUnstable`).
        return Ok(None);
    }
    let cert = placement_certificate(split, id, replaced, target, orig_rooted)?;
    cert.admissible()?;
    let namespace_prefix =
        split.edited_lookup()?.path(target).map_err(lookup_refusal)?.ok_or(R::UnsupportedForm)?;
    let replace_lo = sm.spelling_loc(edit.span.lo);
    let replace_hi = sm.spelling_loc(refs.get(kept_row).range.lo);
    if !replace_lo.is_file()
        || !replace_hi.is_file()
        || sm.same_entry_distance(replace_lo, replace_hi).is_none()
    {
        return Err(R::NoEvidence);
    }
    Ok(Some(MacroArgumentEdit {
        replace: Span::new(replace_lo, replace_hi),
        rooted: orig_rooted,
        namespace_prefix,
    }))
}

fn verify_macro_body_ref_as_written(
    split: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
) -> Result<(), RequalReason> {
    let _mode = MacroMode::enter(split);
    match check_spelling(split, id, 0, NsRef::Real(split.ast.tu), false, true, None) {
        Ok(_) => Ok(()),
        // Pure local, member, or injected names have no namespace lookup to shift.
        Err(RequalReason::NotNamespaceMember | RequalReason::InjectedClassName)
            if row.qualifier.link() == QualLink::None =>
        {
            Ok(())
        }
        Err(reason) => Err(reason),
    }
}

/// Unwraps enclosing `extern "C++"` linkage specifications (`[dcl.link]/4`).
/// Stops at `extern "C"`, `export`, namespaces, classes, and the translation
/// unit so C-linkage and module-export blocks are never traversed.
pub(super) fn skip_cxx_linkage(ast: &Ast, mut d: DeclId) -> DeclId {
    while ast.decls.get(d).kind() == DeclKind::LinkageSpec
        && ast.decls.scope(d).is_some_and(|s| s.linkage_lang() == Some(LinkageLang::Cxx))
    {
        let Some(parent) = ast.decls.lexical_ctx(d) else { break };
        if parent == d {
            break;
        }
        d = parent;
    }
    d
}

pub(super) fn outer_opening(
    ast: &Ast,
    opening: DeclId,
) -> Result<kiln_ast::decl_extents::NamespaceDef, RequalReason> {
    let mut root = ast.namespace_def(opening).ok_or(RequalReason::UnsupportedForm)?;
    loop {
        let parent = skip_cxx_linkage(ast, root.parent);
        if parent == ast.tu {
            return Ok(root);
        }
        root = ast.namespace_def(parent).ok_or(RequalReason::UnsupportedForm)?;
    }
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
    loop {
        at = skip_cxx_linkage(ast, at);
        let Some(opening) = ast.namespace_def(at) else { return false };
        if selected.contains(&opening.decl) || selected.contains(&opening.first_decl) {
            return true;
        }
        at = opening.parent;
    }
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
            session, None, row, original, path, path, rooted, !rooted,
        )?;
        let lookup = session.original_lookup()?;
        let kind = LookupKind::Nested;
        let expected =
            original_found_set(session, member.class, row, original, (scopes.first, kind))?;
        let found = self.find(owner.namespace, original.name, kind)?;
        if found_set(ast, lookup, kind, &found).as_ref() != Some(&expected)
            || expected.as_slice() != [FoundKey::Decl(owner.declaration, owner.declaration)]
        {
            return Err(R::QualifierUnstable);
        }

        let recorded_scope = scopes.is_only(row.enclosing.unwrap_or(ast.tu));
        for (i, enclosing) in scopes.iter().enumerate() {
            if !recorded_scope && (i == 0 || !original.rooted) {
                check_original_namespace_found(ast, lookup, original, enclosing, kind, &expected)?;
            }
            if !rooted {
                self.verify_destination_root(original.start, enclosing, path[0])?;
            }
        }
        Ok(())
    }

    fn verify_destination_root(
        &self,
        at: Loc,
        enclosing: DeclId,
        root: Symbol,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        // Another candidate can shadow the destination root or join its
        // lookup set through a using-directive.
        let competing = self
            .session
            .original_lookup()?
            .lookup(at, enclosing, &[], false, DeclName::ident(root), LookupKind::Nested)
            .map_err(|_| R::NoEvidence)?
            .ok_or(R::QualifierUnstable)?;
        // `verify_reopened_root` checks the spelling where the renamed openings
        // reopen a namespace that already has the new name.
        let ast = self.session.ast;
        let reopened = matches!(&competing.found, NsLookupResult::Found(entries)
        if !entries.is_empty() && entries.iter().all(|entry| {
            ast.decls.get(entry.decl).kind() == DeclKind::Namespace
                && semantic_parent_is_tu(ast, entry.decl)
        }));
        ((competing.found.is_not_found() || reopened) && competing.new_namespaces.is_empty())
            .then_some(())
            .ok_or(R::QualifierUnstable)
    }

    fn verify_return_type(
        &self,
        declaration: DeclId,
        mut owner: DeclId,
        at: Loc,
        name: &ReturnName,
        expected: &[FoundKey],
    ) -> Result<(), RequalReason> {
        let session = self.session;
        let ast = session.ast;
        let lookup = session.original_lookup()?;
        let refusal = RequalReason::TrailingReturnLookup;
        if let Some(NsRef::Real(scope)) = name.scope {
            // Every written prefix component is checked separately. For
            // the qualified step require direct ownership in an unchanged
            // namespace, so a retained reopening cannot supply the name.
            let [key] = expected else { return Err(refusal) };
            let Some(decl) = key.direct_real() else { return Err(refusal) };
            return (namespace_parent(ast, decl, false) == Some(scope)
                && !self.namespace_changes(scope)
                && !self.namespace_changes(decl))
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
        if !matches!(expected, [key] if key.direct_real().is_some_and(|decl| {
            namespace_parent(ast, decl, false) == Some(ast.tu)
                && !self.namespace_changes(decl)
        })) {
            return Err(refusal);
        }
        let candidates = lookup
            .lookup(at, ast.tu, &[], false, name, kind)
            .map_err(|_| refusal)?
            .ok_or(refusal)?;
        (positioned_found_set(ast, lookup, kind, &candidates).as_deref() == Some(expected))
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
            let mut carried_any = false;
            let mut kept = false;
            for raw in ast.redecls_of(entry) {
                let decl = ast.decls.get(raw);
                let is_friend = decl.misc().friend() != FriendKind::None;
                let carried = if raw == self.definition {
                    true
                } else if is_friend {
                    self.carried_friend(raw, owner)?
                } else {
                    namespace_parent(ast, raw, true).is_some_and(|ns| {
                        ast.primary_context(ns) == owner && under_opening(ast, ns, self.selected)
                    })
                };
                if !carried {
                    kept = true;
                    continue;
                }
                carried_any = true;
                if ast.modules.owner(raw).unit != 0
                    || decl.has(DeclFlags::INVALID)
                    || decl.misc().local_extern()
                    || self
                        .session
                        .sm
                        .offset_of(self.session.sm.expansion_loc(decl.loc()))
                        .is_none()
                {
                    return Err(R::NoEvidence);
                }
                // [namespace.memdef]/3: a friend declaration does not make
                // the function visible to ordinary qualified lookup.
                if !is_friend
                    && raw != self.definition
                    && is_before_in_tu(self.session.sm, decl.loc(), self.at)
                {
                    earlier.push(raw);
                }
            }
            if carried_any && kept {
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

    /// Whether a friend declaration in `owner`'s redeclaration chain moves
    /// intact with `self.selected` and still names the same function in the
    /// projected namespace ([class.friend], [namespace.memdef]/3).
    fn carried_friend(&self, raw: DeclId, owner: DeclId) -> Result<bool, RequalReason> {
        let ast = self.session.ast;
        let decl = ast.decls.get(raw);
        if decl.kind() != DeclKind::Function
            || decl.misc().local_extern()
            || ast.described_template(raw).is_some()
            || ast.spec_info(raw).is_some()
        {
            return Ok(false);
        }
        let mut written = raw;
        while let Some(pat) = ast.instantiated_from(written) {
            if pat == written {
                break;
            }
            written = pat;
        }
        if ast.decl_qualifier(raw).is_some() || ast.decl_qualifier(written).is_some() {
            return Ok(false);
        }
        if !self.friend_class_carried(raw, owner)? {
            return Ok(false);
        }
        if written != raw && !self.friend_class_carried(written, owner)? {
            return Ok(false);
        }
        Ok(true)
    }

    fn friend_class_carried(
        &self,
        friend_decl: DeclId,
        owner: DeclId,
    ) -> Result<bool, RequalReason> {
        let ast = self.session.ast;
        let mut scope = ast.decls.lexical_ctx(friend_decl);
        let mut saw_class = false;
        while let Some(c) = scope {
            let c = skip_cxx_linkage(ast, c);
            if ast.decls.record(c).is_some() {
                saw_class = true;
                let (record, primary_template) = match ast.spec_info(c) {
                    None => {
                        let mut pat = c;
                        while let Some(from) = ast.instantiated_from(pat) {
                            if from == pat {
                                break;
                            }
                            pat = from;
                        }
                        let tmpl = ast.partial_spec_info(pat).map(|(_, p)| p.template);
                        (pat, tmpl)
                    }
                    Some((_, s))
                        if matches!(
                            s.kind,
                            SpecKind::Undeclared | SpecKind::ImplicitInstantiation
                        ) =>
                    {
                        let pat = if s.from_args.is_some() {
                            s.from
                        } else {
                            let Some(pat) = ast.template_info(s.template).and_then(|t| t.pattern)
                            else {
                                return Ok(false);
                            };
                            pat
                        };
                        (pat, Some(s.template))
                    }
                    Some((_, s)) if s.kind == SpecKind::ExplicitSpecialization => {
                        (c, Some(s.template))
                    }
                    Some(_) => return Ok(false),
                };
                let class_decl = ast.described_template(record).unwrap_or(record);
                if !self.carries_class(class_decl)? {
                    return Ok(false);
                }
                if let Some(tmpl) = primary_template
                    && ast.first(tmpl) != ast.first(class_decl)
                    && !self.carries_class(tmpl)?
                {
                    return Ok(false);
                }
                scope = ast.decls.lexical_ctx(record);
                continue;
            }
            if saw_class && ast.decls.get(c).kind() == DeclKind::Namespace {
                return Ok(ast.primary_context(c) == owner && under_opening(ast, c, self.selected));
            }
            return Ok(false);
        }
        Ok(false)
    }

    fn carries_class(&self, class_decl: DeclId) -> Result<bool, RequalReason> {
        let ast = self.session.ast;
        if !ast.redecls_of(class_decl).all(|d| self.carries_without_c_linkage(d)) {
            return Ok(false);
        }
        if self
            .session
            .original_lookup()?
            .keeps_template_move_declaration(class_decl, |d| self.carries_without_c_linkage(d))
            .map_err(|_| RequalReason::NoEvidence)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    fn carries_without_c_linkage(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        let mut scope = ast.decls.lexical_ctx(d);
        while let Some(c) = scope {
            let c = skip_cxx_linkage(ast, c);
            match ast.decls.get(c).kind() {
                DeclKind::Namespace => return under_opening(ast, c, self.selected),
                DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization => {
                    scope = ast.decls.lexical_ctx(c);
                }
                _ => return false,
            }
        }
        false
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

/// Checks that renaming `selected` openings of the split root in place does
/// not silently break or alter uses in retained scopes or selected scopes
/// (`[basic.scope.namespace]`, `[basic.lookup.unqual]`, `[namespace.memdef]`,
/// `[basic.lookup.qual]`) or ADL / operator lookups across the translation unit
/// (`[basic.lookup.argdep]`, `[over.match.oper]`, `[temp.dep.candidate]`,
/// `[dcl.link]`) (WP-4653, WP-4780).
///
/// The verdict depends only on `(old_root, selected)` within `session` and is
/// memoized in `session.retained_use_memo` so repeated in-place queries on the
/// same split reuse the first TU scan in O(|selected| log |selected|) time.
fn verify_retained_use_sites(
    session: &RequalSession<'_, '_>,
    selected: &HashSet<DeclId>,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let Some(&first_sel) = selected.iter().next() else {
        return Ok(());
    };
    let old_root = ast.primary_context(first_sel);
    let mut key_selected: Vec<DeclId> = selected.iter().copied().collect();
    key_selected.sort_unstable();
    let cache_key = (old_root, key_selected);
    if let Some(&cached) = session.retained_use_memo.borrow().get(&cache_key) {
        return cached;
    }
    #[cfg(test)]
    session.retained_use_scans.set(session.retained_use_scans.get() + 1);
    let verdict = verify_retained_use_sites_uncached(session, old_root, selected);
    session.retained_use_memo.borrow_mut().insert(cache_key, verdict);
    verdict
}

fn verify_retained_use_sites_uncached(
    session: &RequalSession<'_, '_>,
    old_root: DeclId,
    selected: &HashSet<DeclId>,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let has_retained = ast
        .redecls_of(old_root)
        .any(|op| !ast.decls.get(op).has(DeclFlags::IMPLICIT) && !selected.contains(&op));
    if !has_retained {
        return Ok(());
    }
    let mut checker = RetainedUseChecker::new(session, old_root, selected);
    checker.check_all()
}

#[derive(Debug, PartialEq, Eq)]
enum NameProbe {
    Known(Vec<DeclName>),
    NonAdl,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeSide {
    Retained,
    Selected,
    Both,
    Outside,
}

struct RetainedNameSet {
    names: HashSet<DeclName>,
    has_ops: bool,
    udir_locs: Vec<Loc>,
    has_unpositioned_udir: bool,
}

impl RetainedNameSet {
    /// True when any non-implicit retained `using namespace` directive could
    /// affect lookup at `at` (`[namespace.udir]/2`): a directive written later
    /// in translation-unit order does not apply to an earlier use.
    fn has_udir_before(&self, sm: &SourceManager, at: Loc) -> bool {
        if self.has_unpositioned_udir {
            return true;
        }
        if self.udir_locs.is_empty() {
            return false;
        }
        let site = sm.expansion_loc(at);
        if !site.is_valid() || sm.entry_bounds(site).is_none() {
            return true;
        }
        self.udir_locs.iter().any(|&u_loc| !is_before_in_tu(sm, site, u_loc))
    }
}

struct RetainedUseChecker<'a, 'b, 'c> {
    session: &'a RequalSession<'b, 'c>,
    old_root: DeclId,
    selected: &'a HashSet<DeclId>,
    split_adl_names: HashSet<DeclName>,
    split_adl_has_ops: bool,
    selected_names: Option<HashSet<DeclName>>,
    retained_names: Option<RetainedNameSet>,
    pattern_names: Option<HashMap<WrittenRefId, DeclName>>,
    declared_type_ns_names: Option<DeclaredTypeNsNames>,
    scope_side_memo: HashMap<DeclId, ScopeSide>,
    moved_ool_memo: HashMap<DeclId, Option<(DeclId, DeclId)>>,
    non_moved_qual_ns: HashMap<DeclId, Vec<Option<Loc>>>,
    non_moved_udir_targets: HashSet<DeclId>,
    retained_ool_decls: Option<Vec<(DeclId, Loc)>>,
}

impl<'a, 'b, 'c> RetainedUseChecker<'a, 'b, 'c> {
    fn new(
        session: &'a RequalSession<'b, 'c>,
        old_root: DeclId,
        selected: &'a HashSet<DeclId>,
    ) -> Self {
        let mut checker = Self {
            session,
            old_root,
            selected,
            split_adl_names: HashSet::new(),
            split_adl_has_ops: false,
            selected_names: None,
            retained_names: None,
            pattern_names: None,
            declared_type_ns_names: None,
            scope_side_memo: HashMap::new(),
            moved_ool_memo: HashMap::new(),
            non_moved_qual_ns: HashMap::new(),
            non_moved_udir_targets: HashSet::new(),
            retained_ool_decls: None,
        };
        let split_adl_names = checker.collect_split_adl_names();
        checker.split_adl_has_ops =
            split_adl_names.iter().any(|n| n.kind() == DeclNameKind::Operator);
        checker.split_adl_names = split_adl_names;
        checker
    }

    fn check_all(&mut self) -> Result<(), RequalReason> {
        self.check_all_written_refs()?;
        self.check_all_specs()?;
        self.check_all_token_less()?;
        self.check_using_decls()?;
        Ok(())
    }

    fn check_all_written_refs(&mut self) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        let mut nns_candidates: Vec<(WrittenRefId, DeclId)> = Vec::new();
        let mut nns_consumed: HashSet<WrittenRefId> = HashSet::new();
        for (id, row) in refs.iter() {
            if row.flags & REF_BUILTIN != 0 {
                continue;
            }
            let side = self.scope_side(row.enclosing);
            let row_moves_with_opening =
                side == ScopeSide::Selected && !self.row_qual_starts_outside_moved_scope(id);
            if let QualLink::Entry(q) = row.qualifier.link() {
                // The operand of a `^^` that is no type-id leaves its
                // qualifier unconsumed: which declarations are read of the
                // reflected entity, no entry says (§18.4.1, WP-5560).
                if !refs.is_reflect_operand(id) || reflects_type_id(self.session, row) {
                    nns_consumed.insert(q);
                }
                if !row_moves_with_opening
                    && (is_dependent_or_uncertain(row)
                        || row.entity.is_none()
                        || refs.route_state(id) != RouteState::Complete)
                {
                    self.record_qual_chain_ns(id);
                }
            }
            if row_moves_with_opening {
                if let Some(scope_ns) = row.enclosing.and_then(|e| self.moved_scope_ns(e)) {
                    self.check_row_broken_moved_inline(id, row, scope_ns)?;
                }
            } else {
                self.check_row_uses_moved_using(id, row)?;
                if let Some(ns) = self.non_moved_nns_target(row) {
                    nns_candidates.push((id, ns));
                }
            }
            match side {
                ScopeSide::Retained => self.check_row_in_retained(id, row)?,
                ScopeSide::Selected => self.check_row_in_selected(id, row)?,
                ScopeSide::Both => {
                    self.check_row_in_retained(id, row)?;
                    self.check_row_in_selected(id, row)?;
                }
                ScopeSide::Outside => {
                    if is_dependent_or_uncertain(row) {
                        self.check_dependent_tu_wide(id, row)?;
                    }
                }
            }
            if row.role == RefRole::UsingDecl {
                self.check_using_written_ref(row)?;
            }
            if let Some(adl) = refs.adl_set(id).filter(|s| adl_non_empty(s)) {
                let routes = if refs.route_state(id) == RouteState::Complete {
                    Some(refs.routes(id))
                } else {
                    None
                };
                self.check_adl_use(adl, row.entity, routes)?;
            }
            if let Some(search) = refs.search(id)
                && let Some(ne_id) = search.ne_scopes
            {
                let ne_set = refs.adl_set_of(ne_id);
                if ne_set.namespaces().iter().any(|&ns| self.ns_group_is_split(ns)) {
                    return Err(RequalReason::HiddenEntity);
                }
            }
        }
        for (nns_id, primary_ns) in nns_candidates {
            if !nns_consumed.contains(&nns_id) {
                self.non_moved_qual_ns.entry(primary_ns).or_default().push(None);
            }
        }
        Ok(())
    }

    fn check_all_specs(&mut self) -> Result<(), RequalReason> {
        let refs = &self.session.ast.written_refs;
        for (_, spec) in refs.specs() {
            let entry_row = refs.get(spec.entry);
            let entry_side = self.scope_side(entry_row.enclosing);
            let spec_moves_with_opening = entry_side == ScopeSide::Selected
                && !self.row_qual_starts_outside_moved_scope(spec.entry);
            if spec_moves_with_opening {
                if let Some(scope_ns) = entry_row.enclosing.and_then(|e| self.moved_scope_ns(e)) {
                    self.check_spec_broken_moved_inline(spec, scope_ns)?;
                }
            } else {
                self.check_spec_uses_moved_using(spec)?;
            }
            if let Some(adl) = refs.spec_adl_set(spec).filter(|s| adl_non_empty(s)) {
                let routes = if refs.spec_route_state(spec) == RouteState::Complete {
                    Some(refs.spec_routes(spec))
                } else {
                    None
                };
                self.check_adl_use(adl, spec.entity, routes)?;
            }
            if matches!(entry_side, ScopeSide::Selected | ScopeSide::Both)
                && !matches!(spec.how, RefLookup::Adl | RefLookup::Member | RefLookup::Injected)
                && entry_row.flags & REF_MEMBER == 0
                && self.uses_enclosing_old_root_lookup(spec.entry)
                && (spec.entity.is_some_and(|e| self.entity_stayed_behind(e))
                    || spec.found.is_some_and(|f| self.route_decl_stayed_behind(f)))
            {
                return Err(RequalReason::DependentName);
            }
        }
        Ok(())
    }

    fn check_all_token_less(&mut self) -> Result<(), RequalReason> {
        let refs = &self.session.ast.written_refs;
        for sel in refs.token_less_selections() {
            let side = self.scope_side(sel.holder);
            if side == ScopeSide::Selected {
                if let Some(scope_ns) = sel.holder.and_then(|e| self.moved_scope_ns(e))
                    && (sel
                        .found
                        .is_some_and(|f| self.moved_using_shadow_breaks_inline(f, scope_ns))
                        || sel.udir.is_some_and(|u| self.moved_udir_breaks_inline(u, scope_ns))
                        || refs
                            .token_less_routes(sel)
                            .iter()
                            .any(|r| self.route_breaks_moved_inline(r, scope_ns)))
                {
                    return Err(RequalReason::QualifierUnstable);
                }
            } else if sel.found.is_some_and(|f| self.is_moved_using_shadow(f))
                || sel.udir.is_some_and(|u| self.decl_in_moved_opening(u))
                || refs.token_less_routes(sel).iter().any(|r| self.route_uses_moved_using(r))
            {
                return Err(RequalReason::QualifierUnstable);
            }
            if let Some(adl) = refs.token_less_adl_set(sel).filter(|s| adl_non_empty(s)) {
                let routes = refs.token_less_routes(sel);
                self.check_adl_use(adl, sel.entity, Some(routes))?;
            }
            if matches!(side, ScopeSide::Retained | ScopeSide::Both)
                && sel.entity.is_some_and(|e| self.entity_moved_away(e))
            {
                return Err(RequalReason::HiddenEntity);
            }
            if matches!(side, ScopeSide::Selected | ScopeSide::Both)
                && !matches!(sel.how, RefLookup::Adl | RefLookup::Member | RefLookup::Injected)
                && (sel.entity.is_some_and(|e| self.entity_stayed_behind(e))
                    || sel.found.is_some_and(|f| self.route_decl_stayed_behind(f))
                    || sel.udir.is_some_and(|u| self.decl_lexically_in_retained_opening(u)))
            {
                return Err(RequalReason::HiddenEntity);
            }
        }
        Ok(())
    }

    fn check_row_in_retained(
        &mut self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if row.flags & REF_MEMBER != 0 || matches!(row.how, RefLookup::Member | RefLookup::Injected)
        {
            return Ok(());
        }
        if row.role == RefRole::UsingDirective {
            if row.entity.is_some_and(|ns| {
                let (moved, retained) = self.ns_sides(ns);
                moved && !retained
            }) {
                return Err(R::QualifierUnstable);
            }
            return Ok(());
        }
        if row.role == RefRole::Nns
            && row
                .entity
                .is_some_and(|e| ast.decls.get(ast.strip_shadow(e)).kind() == DeclKind::Namespace)
        {
            return Ok(());
        }
        if is_dependent_or_uncertain(row) {
            return self.check_dependent_in_retained(id, row);
        }
        let is_adl_or_op = matches!(row.how, RefLookup::Adl | RefLookup::Both)
            || row.role == RefRole::Operator
            || refs.adl_set(id).is_some_and(adl_non_empty);
        let refusal = if is_adl_or_op { R::HiddenEntity } else { R::QualifierUnstable };
        if let Some(entity) = row.entity
            && self.entity_moved_away(entity)
        {
            return Err(refusal);
        }
        if refs.route_state(id) == RouteState::Complete {
            for route in refs.routes(id) {
                if self.route_decl_moved_away(route.found) {
                    return Err(refusal);
                }
            }
        }
        if self.route_uses_moved(id) {
            return Err(refusal);
        }
        Ok(())
    }

    /// Checks a use inside a selected opening of `old_root` (or inside an
    /// out-of-line definition of a moved member owned under `old_root`,
    /// `[basic.lookup.unqual]`, `[namespace.memdef]/2`). Renaming the selected
    /// opening in place moves unqualified lookup from `old_root` to `new_root`,
    /// so any use whose lookup starts in `old_root` and touches a retained
    /// declaration, using-declaration, using-directive, namespace alias, or
    /// retained-only nested namespace must refuse (WP-4780).
    fn check_row_in_selected(
        &mut self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if row.flags & REF_MEMBER != 0 || matches!(row.how, RefLookup::Member | RefLookup::Injected)
        {
            return Ok(());
        }
        if !self.uses_enclosing_old_root_lookup(id) {
            return Ok(());
        }
        if matches!(row.role, RefRole::UsingDirective | RefRole::NamespaceAlias) {
            if row.entity.is_some_and(|ns| {
                let (moved, retained) = self.ns_sides(ns);
                retained && !moved
            }) || self.route_via_retained_alias_or_udir(id)
            {
                return Err(R::QualifierUnstable);
            }
            return Ok(());
        }
        if row.role == RefRole::Nns
            && let Some(e) = row.entity
            && ast.decls.get(ast.strip_shadow(e)).kind() == DeclKind::Namespace
        {
            if self.route_via_retained_alias_or_udir(id) {
                return Err(R::QualifierUnstable);
            }
            let primary = ast.primary_context(ast.strip_shadow(e));
            if primary != self.old_root && self.ns_under_old_root(primary) {
                let (moved, retained) = self.ns_sides(primary);
                if retained && !moved {
                    return Err(R::QualifierUnstable);
                }
            }
            return Ok(());
        }
        if is_dependent_or_uncertain(row) {
            return self.check_dependent_in_selected(id, row);
        }
        // Pure ADL (`RefLookup::Adl`, with no ordinary lookup in `old_root`)
        // does not depend on the enclosing namespace changing; split-ADL
        // parity is verified separately by `check_adl_use`.
        if row.how == RefLookup::Adl && !self.route_uses_retained(id) {
            return Ok(());
        }
        let is_adl_or_op = matches!(row.how, RefLookup::Adl | RefLookup::Both)
            || row.role == RefRole::Operator
            || refs.adl_set(id).is_some_and(adl_non_empty);
        let refusal = if is_adl_or_op { R::HiddenEntity } else { R::QualifierUnstable };
        if let Some(entity) = row.entity
            && self.entity_stayed_behind(entity)
        {
            return Err(refusal);
        }
        if self.route_uses_retained(id) {
            return Err(refusal);
        }
        Ok(())
    }

    fn check_dependent_in_selected(
        &mut self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let refs = &self.session.ast.written_refs;
        if self.found_at_def_stayed_behind(id) {
            return Err(R::DependentName);
        }
        if self.retained_names.is_none() {
            self.retained_names = Some(self.collect_retained_names());
        }
        if row.role == RefRole::Operator {
            let ret = self.retained_names.as_ref().expect("populated above");
            if ret.has_udir_before(self.session.sm, row.range.lo) {
                return Err(R::DependentName);
            }
            if !ret.has_ops && !self.split_adl_has_ops {
                return Ok(());
            }
            if let Some(search) = refs.search(id) {
                for (op_oo, bits, _) in search.names() {
                    let op_name = DeclName::operator(op_oo);
                    if ret.names.contains(&op_name)
                        || (bits & SEARCH_ADL != 0 && self.split_adl_names.contains(&op_name))
                    {
                        return Err(R::DependentName);
                    }
                }
                return Ok(());
            }
            if self.is_alloc_operator_spelling(row) {
                return Ok(());
            }
            let lookup_names = refs.lookup_names(id);
            if lookup_names.is_empty()
                || lookup_names
                    .iter()
                    .any(|n| ret.names.contains(n) || self.split_adl_names.contains(n))
            {
                return Err(R::DependentName);
            }
            return Ok(());
        }
        if !matches!(
            row.role,
            RefRole::Expr
                | RefRole::Type
                | RefRole::Template
                | RefRole::Concept
                | RefRole::Base
                | RefRole::UsingDecl
                | RefRole::Elaborated
        ) {
            return Ok(());
        }
        let probe = self.probe_written_names(id, row);
        match probe {
            NameProbe::Unknown => return Err(R::DependentName),
            NameProbe::NonAdl => {}
            NameProbe::Known(names) => {
                let ret = self.retained_names.as_ref().expect("populated above");
                if ret.has_udir_before(self.session.sm, row.range.lo)
                    || names.iter().any(|n| {
                        ret.names.contains(n)
                            || (row.qualifier.link() == QualLink::None
                                && self.split_adl_names.contains(n))
                    })
                {
                    return Err(R::DependentName);
                }
            }
        }
        if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0
            && row.entity.is_some_and(|e| self.entity_stayed_behind(e))
        {
            return Err(R::QualifierUnstable);
        }
        if self.route_uses_retained(id) {
            return Err(R::QualifierUnstable);
        }
        Ok(())
    }

    fn check_dependent_in_retained(
        &mut self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        let refs = &self.session.ast.written_refs;
        if self.qualifier_touches_moved_ns(id) {
            return Err(R::QualifierUnstable);
        }
        if row.role == RefRole::Operator {
            return Err(R::DependentName);
        }
        if self.found_at_def_moved_away(id) {
            return Err(R::DependentName);
        }
        if !matches!(
            row.role,
            RefRole::Expr | RefRole::Type | RefRole::Template | RefRole::Concept | RefRole::Base
        ) {
            return Ok(());
        }
        if self.selected_names.is_none() {
            self.selected_names = Some(self.collect_selected_names());
        }
        let probe = self.probe_written_names(id, row);
        match probe {
            NameProbe::Unknown => return Err(R::DependentName),
            NameProbe::NonAdl => {}
            NameProbe::Known(names) => {
                let selected_names = self.selected_names.as_ref().expect("populated above");
                if names.iter().any(|n| {
                    selected_names.contains(n)
                        || (row.qualifier.link() == QualLink::None
                            && self.split_adl_names.contains(n))
                }) {
                    return Err(R::DependentName);
                }
            }
        }
        if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0
            && row.entity.is_some_and(|e| self.entity_moved_away(e))
        {
            return Err(R::QualifierUnstable);
        }
        if refs.route_state(id) == RouteState::Complete
            && refs.routes(id).iter().any(|r| self.entity_moved_away(r.found))
        {
            return Err(R::QualifierUnstable);
        }
        Ok(())
    }

    /// Checks a dependent unqualified call or overloaded operator outside
    /// retained scopes (`[temp.dep.candidate]`, `[basic.lookup.argdep]`,
    /// `[over.match.oper]/3-4`): if a split ADL-associated namespace group
    /// under `old_root` declares a matching function or operator, or a
    /// definition-time candidate moved away, fail closed.
    fn check_dependent_tu_wide(
        &mut self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        use RequalReason as R;
        if row.qualifier.link() != QualLink::None
            || row.flags & REF_MEMBER != 0
            || matches!(row.how, RefLookup::Member | RefLookup::Injected)
        {
            return Ok(());
        }
        if row.role == RefRole::Operator {
            if self.found_at_def_moved_away(id) {
                return Err(R::DependentName);
            }
            if !self.split_adl_has_ops {
                return Ok(());
            }
            let refs = &self.session.ast.written_refs;
            if let Some(search) = refs.search(id) {
                for (op_oo, bits, _) in search.names() {
                    if bits & SEARCH_ADL != 0
                        && self.split_adl_names.contains(&DeclName::operator(op_oo))
                    {
                        return Err(R::DependentName);
                    }
                }
                return Ok(());
            }
            if self.is_alloc_operator_spelling(row) {
                return Ok(());
            }
            let lookup_names = refs.lookup_names(id);
            if lookup_names.is_empty()
                || lookup_names.iter().any(|n| self.split_adl_names.contains(n))
            {
                return Err(R::DependentName);
            }
            return Ok(());
        }
        if !matches!(row.role, RefRole::Expr | RefRole::Template) {
            return Ok(());
        }
        if self.found_at_def_moved_away(id) {
            return Err(R::DependentName);
        }
        if self.split_adl_names.is_empty() {
            return Ok(());
        }
        match self.probe_written_names(id, row) {
            NameProbe::Unknown => Err(R::DependentName),
            NameProbe::NonAdl => Ok(()),
            NameProbe::Known(names) => {
                if names.iter().any(|n| self.split_adl_names.contains(n)) {
                    Err(R::DependentName)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn found_at_def_moved_away(&self, id: WrittenRefId) -> bool {
        let refs = &self.session.ast.written_refs;
        refs.found_at_definition(id).is_some_and(|set| {
            set.decls
                .iter()
                .any(|f| self.entity_moved_away(f.decl) || self.route_decl_moved_away(f.found))
        })
    }

    fn found_at_def_stayed_behind(&self, id: WrittenRefId) -> bool {
        let refs = &self.session.ast.written_refs;
        refs.found_at_definition(id).is_some_and(|set| {
            set.decls.iter().any(|f| {
                self.entity_stayed_behind(f.decl) || self.route_decl_stayed_behind(f.found)
            })
        })
    }

    fn check_adl_use(
        &self,
        adl: &AdlSet,
        entity: Option<DeclId>,
        routes: Option<&[Route]>,
    ) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let mut touches_old_root = false;
        let mut assoc_moved = false;
        let mut assoc_retained = false;
        for &d in adl.classes().iter().chain(adl.enums()) {
            let (m, r) = self.decl_sides(d);
            if m || r {
                touches_old_root = true;
                assoc_moved |= m;
                assoc_retained |= r;
            }
        }
        for &ns in adl.namespaces() {
            if self.ns_under_old_root(ns) {
                touches_old_root = true;
                if !assoc_moved && !assoc_retained {
                    let (m, r) = self.ns_sides(ns);
                    assoc_moved |= m;
                    assoc_retained |= r;
                }
            }
        }
        if !touches_old_root {
            return Ok(());
        }
        if let Some(e) = entity {
            let (em, er) = self.decl_sides(e);
            if (assoc_retained && em) || (assoc_moved && er) {
                return Err(RequalReason::HiddenEntity);
            }
        } else if assoc_moved || assoc_retained {
            return Err(RequalReason::HiddenEntity);
        }
        if let Some(routes) = routes {
            for route in routes {
                let (rm, rr) = self.decl_sides(route.found);
                if (assoc_retained && rm) || (assoc_moved && rr) {
                    return Err(RequalReason::HiddenEntity);
                }
            }
        }
        if let Some(e) = entity {
            let callee_name = ast.decls.get(ast.strip_shadow(e)).name();
            for &ns in adl.namespaces() {
                if !self.ns_under_old_root(ns) {
                    continue;
                }
                let (nm, nr) = self.ns_sides(ns);
                if !(nm && nr) {
                    continue;
                }
                for (cand, _) in
                    ast.lookup_local(ast.primary_context(ns), callee_name).iter_with_flags()
                {
                    let (cm, cr) = self.decl_sides(cand);
                    if (assoc_retained && cm) || (assoc_moved && cr) {
                        return Err(RequalReason::HiddenEntity);
                    }
                }
            }
        }
        Ok(())
    }

    /// Classifies which side of the split `enclosing` performs unqualified
    /// lookup in, either lexically inside a namespace opening under `old_root`
    /// or as an out-of-line definition of an entity semantically owned under
    /// `old_root` (`[basic.scope.namespace]`, `[namespace.memdef]/2`).
    fn scope_side(&mut self, enclosing: Option<DeclId>) -> ScopeSide {
        let Some(start) = enclosing else {
            return ScopeSide::Outside;
        };
        if let Some(&cached) = self.scope_side_memo.get(&start) {
            return cached;
        }
        let result = self.compute_scope_side(start);
        self.scope_side_memo.insert(start, result);
        result
    }

    fn compute_scope_side(&self, start: DeclId) -> ScopeSide {
        let ast = self.session.ast;
        let mut cur = Some(start);
        while let Some(c) = cur {
            let c = skip_any_linkage_or_export(ast, c);
            match ast.decls.get(c).kind() {
                DeclKind::Namespace => {
                    if !self.ns_under_old_root(c) {
                        return ScopeSide::Outside;
                    }
                    return if under_opening_any_linkage(ast, c, self.selected) {
                        ScopeSide::Selected
                    } else {
                        ScopeSide::Retained
                    };
                }
                DeclKind::TranslationUnit => break,
                _ => cur = ast.decls.lexical_ctx(c),
            }
        }
        let mut sem = Some(start);
        while let Some(c) = sem {
            let c = skip_any_linkage_or_export(ast, c);
            if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return ScopeSide::Outside;
            }
            let Some(parent) = ast.decls.get(c).ctx() else {
                return ScopeSide::Outside;
            };
            let parent = skip_any_linkage_or_export(ast, parent);
            if ast.decls.get(parent).kind() == DeclKind::Namespace {
                if !self.ns_under_old_root(parent) {
                    return ScopeSide::Outside;
                }
                return match self.decl_sides(c) {
                    (true, true) => ScopeSide::Both,
                    (true, false) => ScopeSide::Selected,
                    (false, true) => ScopeSide::Retained,
                    (false, false) => ScopeSide::Outside,
                };
            }
            sem = Some(parent);
        }
        ScopeSide::Outside
    }

    fn ns_under_old_root(&self, ns: DeclId) -> bool {
        let ast = self.session.ast;
        let mut cur = ast.primary_context(ns);
        loop {
            if cur == self.old_root {
                return true;
            }
            if cur == ast.tu {
                return false;
            }
            let Some(parent) = namespace_parent(ast, cur, false) else {
                return false;
            };
            cur = parent;
        }
    }

    fn adl_group_root(&self, ns: DeclId) -> DeclId {
        let ast = self.session.ast;
        let mut cur = ast.primary_context(ns);
        while cur != self.old_root && ast.decls.namespace(cur).is_some_and(NamespaceData::is_inline)
        {
            let Some(parent) = namespace_parent(ast, cur, false) else {
                break;
            };
            if parent == ast.tu {
                break;
            }
            cur = parent;
        }
        cur
    }

    fn ns_sides(&self, ns: DeclId) -> (bool, bool) {
        let ast = self.session.ast;
        let primary = ast.primary_context(ns);
        if !self.ns_under_old_root(primary) {
            return (false, false);
        }
        let mut moved = false;
        let mut retained = false;
        for op in ast.redecls_of(primary) {
            if ast.decls.get(op).has(DeclFlags::IMPLICIT) {
                continue;
            }
            if under_opening_any_linkage(ast, op, self.selected) {
                moved = true;
            } else {
                retained = true;
            }
        }
        (moved, retained)
    }

    fn ns_group_is_split(&self, ns: DeclId) -> bool {
        if !self.ns_under_old_root(ns) {
            return false;
        }
        let (m, r) = self.ns_sides(ns);
        if m && r {
            return true;
        }
        let root = self.adl_group_root(ns);
        let (rm, rr) = self.ns_sides(root);
        (m || rm) && (r || rr)
    }

    fn decl_sides(&self, d: DeclId) -> (bool, bool) {
        let ast = self.session.ast;
        let d = ast.strip_shadow(d);
        if ast.decls.get(d).kind() == DeclKind::Namespace {
            return self.ns_sides(d);
        }
        let spec_tpl = ast.spec_info(d).map(|(_, s)| (s.kind, s.template));
        let target = match spec_tpl {
            Some((SpecKind::Undeclared | SpecKind::ImplicitInstantiation, tpl)) => ast.first(tpl),
            _ => ast.first(ast.described_template(d).unwrap_or(d)),
        };
        let (mut moved, mut retained) = self.redecls_sides(target);
        if !moved && !retained {
            // Explicit/implicit specializations and out-of-line class-template
            // or variable-template partial specializations inherit the split
            // side of their primary template (walking iteratively for nested
            // or member partial specializations).
            let mut cur = d;
            for _ in 0..16 {
                let first = ast.first(cur);
                let next = ast
                    .spec_info(cur)
                    .or_else(|| ast.spec_info(first))
                    .map(|(_, s)| ast.first(s.template))
                    .or_else(|| {
                        ast.partial_spec_info(cur)
                            .or_else(|| ast.partial_spec_info(first))
                            .map(|(_, p)| ast.first(p.template))
                    });
                let Some(primary) = next else {
                    break;
                };
                let (pm, pr) = self.redecls_sides(primary);
                if pm || pr {
                    moved |= pm;
                    retained |= pr;
                    break;
                }
                if primary == cur {
                    break;
                }
                cur = primary;
            }
        }
        (moved, retained)
    }

    fn redecls_sides(&self, first: DeclId) -> (bool, bool) {
        let ast = self.session.ast;
        let mut moved = false;
        let mut retained = false;
        for r in ast.redecls_of(first) {
            let decl = ast.decls.get(r);
            if decl.has(DeclFlags::INVALID) || decl.misc().local_extern() {
                continue;
            }
            if let Some(lex) = enclosing_lexical_namespace(ast, r)
                && self.ns_under_old_root(lex)
            {
                if under_opening_any_linkage(ast, lex, self.selected) {
                    moved = true;
                } else {
                    retained = true;
                }
            }
        }
        (moved, retained)
    }

    fn entity_moved_away(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        let d = ast.strip_shadow(d);
        let (moved, retained) = self.decl_sides(d);
        if !moved {
            return false;
        }
        if retained && ast.all_redecls_c_language_linkage(d) {
            return false;
        }
        true
    }

    fn entity_stayed_behind(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        let d = ast.strip_shadow(d);
        let (moved, retained) = self.decl_sides(d);
        if !retained {
            return false;
        }
        if moved && ast.all_redecls_c_language_linkage(d) {
            return false;
        }
        true
    }

    fn decl_lexically_in_retained_opening(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        enclosing_lexical_namespace(ast, d).is_some_and(|lex| {
            self.ns_under_old_root(lex) && !under_opening_any_linkage(ast, lex, self.selected)
        })
    }

    fn decl_lexically_in_selected_opening(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        enclosing_lexical_namespace(ast, d).is_some_and(|lex| {
            self.ns_under_old_root(lex) && under_opening_any_linkage(ast, lex, self.selected)
        })
    }

    fn route_decl_moved_away(&self, found: DeclId) -> bool {
        let ast = self.session.ast;
        if matches!(
            ast.decls.get(found).kind(),
            DeclKind::UsingShadow | DeclKind::NamespaceAlias | DeclKind::UsingDirective
        ) && self.decl_lexically_in_selected_opening(found)
        {
            return true;
        }
        self.entity_moved_away(found)
    }

    fn route_decl_stayed_behind(&self, found: DeclId) -> bool {
        let ast = self.session.ast;
        if matches!(
            ast.decls.get(found).kind(),
            DeclKind::UsingShadow | DeclKind::NamespaceAlias | DeclKind::UsingDirective
        ) && self.decl_lexically_in_retained_opening(found)
        {
            return true;
        }
        self.entity_stayed_behind(found)
    }

    fn route_uses_moved(&self, id: WrittenRefId) -> bool {
        let refs = &self.session.ast.written_refs;
        if refs.ref_udir_path(id).iter().any(|&u| self.decl_lexically_in_selected_opening(u)) {
            return true;
        }
        if refs.route_state(id) == RouteState::Complete {
            for route in refs.routes(id) {
                if self.route_decl_moved_away(route.found) {
                    return true;
                }
                for step in refs.qual_steps(route) {
                    match *step {
                        QualStep::Udir(ud) if self.decl_lexically_in_selected_opening(ud) => {
                            return true;
                        }
                        QualStep::Inline(inl) => {
                            let (m, r) = self.ns_sides(inl);
                            if m && !r {
                                return true;
                            }
                        }
                        QualStep::Udir(_) | QualStep::AnonRecord(_) => {}
                    }
                }
            }
        }
        false
    }

    fn route_via_retained_alias_or_udir(&self, id: WrittenRefId) -> bool {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if refs.ref_udir_path(id).iter().any(|&u| self.decl_lexically_in_retained_opening(u)) {
            return true;
        }
        if refs.route_state(id) == RouteState::Complete {
            for route in refs.routes(id) {
                if matches!(
                    ast.decls.get(route.found).kind(),
                    DeclKind::UsingShadow | DeclKind::NamespaceAlias | DeclKind::UsingDirective
                ) && self.decl_lexically_in_retained_opening(route.found)
                {
                    return true;
                }
                for step in refs.qual_steps(route) {
                    match *step {
                        QualStep::Udir(ud) if self.decl_lexically_in_retained_opening(ud) => {
                            return true;
                        }
                        QualStep::Inline(inl) => {
                            let (m, r) = self.ns_sides(inl);
                            if r && !m {
                                return true;
                            }
                        }
                        QualStep::Udir(_) | QualStep::AnonRecord(_) => {}
                    }
                }
            }
        }
        false
    }

    fn route_uses_retained(&self, id: WrittenRefId) -> bool {
        if self.route_via_retained_alias_or_udir(id) {
            return true;
        }
        let refs = &self.session.ast.written_refs;
        refs.route_state(id) == RouteState::Complete
            && refs.routes(id).iter().any(|route| self.route_decl_stayed_behind(route.found))
    }

    /// True if lookup for `id` starts unqualified in the enclosing selected
    /// namespace scope under `old_root` (either `id` itself is unqualified, or
    /// its leftmost qualifier component is unqualified and names a namespace
    /// strictly inside `old_root` or a retained entity/alias/using-directive).
    ///
    /// Rooted (`::legacy::...`) and `old_root`-led (`legacy::detail::Kept`)
    /// qualifiers still resolve outside `old_root` after the selected opening
    /// is renamed to `new_root`.
    fn uses_enclosing_old_root_lookup(&self, id: WrittenRefId) -> bool {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        let mut cur = id;
        let mut is_qualified = false;
        while let QualLink::Entry(q) = refs.get(cur).qualifier.link() {
            if q.index() >= cur.index() {
                return true;
            }
            cur = q;
            is_qualified = true;
        }
        if !is_qualified {
            return refs.get(id).qualifier.link() == QualLink::None;
        }
        match refs.get(cur).qualifier.link() {
            QualLink::Global | QualLink::Specifier => false,
            QualLink::Entry(_) => true,
            QualLink::None => {
                let Some(e) = refs.get(cur).entity else {
                    return true;
                };
                let stripped = ast.strip_shadow(e);
                if ast.decls.get(stripped).kind() == DeclKind::Namespace {
                    let primary = ast.primary_context(stripped);
                    if primary == self.old_root {
                        return false;
                    }
                    if self.ns_under_old_root(primary) {
                        return true;
                    }
                    return self.route_via_retained_alias_or_udir(cur);
                }
                self.entity_stayed_behind(e) || self.route_uses_retained(cur)
            }
        }
    }

    fn qualifier_touches_moved_ns(&self, mut id: WrittenRefId) -> bool {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        while let QualLink::Entry(q) = refs.get(id).qualifier.link() {
            if q.index() >= id.index() {
                break;
            }
            if let Some(e) = refs.get(q).entity
                && self.decl_sides(e).0
            {
                return true;
            }
            id = q;
        }
        false
    }

    fn collect_openings_under_old_root(&self) -> Vec<DeclId> {
        let ast = self.session.ast;
        let mut openings = Vec::new();
        let mut stack: Vec<DeclId> = ast
            .redecls_of(self.old_root)
            .filter(|&op| !ast.decls.get(op).has(DeclFlags::IMPLICIT))
            .collect();
        while let Some(ctx) = stack.pop() {
            if ast.decls.get(ctx).kind() == DeclKind::Namespace {
                openings.push(ctx);
            }
            for m in ast.members(ctx) {
                if matches!(
                    ast.decls.get(m).kind(),
                    DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export
                ) {
                    stack.push(m);
                }
            }
        }
        openings
    }

    /// Collects all callable/operator names declared in any opening (moved or
    /// retained) of an ADL-associated namespace group under `old_root` that
    /// spans both moved and retained openings (`[basic.lookup.argdep]`).
    fn collect_split_adl_names(&self) -> HashSet<DeclName> {
        let ast = self.session.ast;
        let openings = self.collect_openings_under_old_root();
        let mut group_sides: HashMap<DeclId, (bool, bool)> = HashMap::new();
        let mut opening_groups = Vec::with_capacity(openings.len());
        for &op in &openings {
            let group = self.adl_group_root(op);
            let moved = under_opening_any_linkage(ast, op, self.selected);
            let entry = group_sides.entry(group).or_insert((false, false));
            if moved {
                entry.0 = true;
            } else {
                entry.1 = true;
            }
            opening_groups.push((op, group));
        }
        let mut names = HashSet::new();
        let mut stack = Vec::new();
        for (op, group) in opening_groups {
            if group_sides.get(&group).is_some_and(|&(m, r)| m && r) {
                stack.push(op);
            }
        }
        while let Some(ctx) = stack.pop() {
            for m in ast.members(ctx) {
                let d = ast.decls.get(m);
                match d.kind() {
                    DeclKind::LinkageSpec | DeclKind::Export => stack.push(m),
                    DeclKind::Function | DeclKind::FunctionTemplate | DeclKind::UsingShadow => {
                        names.insert(d.name());
                    }
                    DeclKind::Using => {
                        names.insert(d.name());
                        for s in ast.using_shadows(m) {
                            names.insert(ast.decls.get(s).name());
                        }
                    }
                    DeclKind::Friend => {
                        if let kiln_ast::decl::FriendTarget::Decl(fd) = ast.decls.friend_target(m) {
                            names.insert(ast.decls.get(fd).name());
                        }
                    }
                    DeclKind::CXXRecord => collect_record_friends(ast, m, &mut names),
                    DeclKind::ClassTemplate => {
                        if let Some(pat) = ast.template_info(m).and_then(|t| t.pattern) {
                            collect_record_friends(ast, pat, &mut names);
                        }
                    }
                    _ => {}
                }
            }
        }
        names
    }

    fn collect_selected_names(&self) -> HashSet<DeclName> {
        let ast = self.session.ast;
        let mut names = HashSet::new();
        let mut stack: Vec<DeclId> = self
            .collect_openings_under_old_root()
            .into_iter()
            .filter(|&op| under_opening_any_linkage(ast, op, self.selected))
            .collect();
        while let Some(ctx) = stack.pop() {
            for m in ast.members(ctx) {
                let d = ast.decls.get(m);
                match d.kind() {
                    DeclKind::LinkageSpec | DeclKind::Export => stack.push(m),
                    DeclKind::Namespace => {}
                    DeclKind::Enum => {
                        names.insert(d.name());
                        if ast.decls.enumeration(m).is_some_and(|e| !e.is_scoped()) {
                            stack.push(m);
                        }
                    }
                    DeclKind::CXXRecord => {
                        names.insert(d.name());
                        collect_record_friends(ast, m, &mut names);
                    }
                    DeclKind::ClassTemplate => {
                        names.insert(d.name());
                        if let Some(pat) = ast.template_info(m).and_then(|t| t.pattern) {
                            collect_record_friends(ast, pat, &mut names);
                        }
                    }
                    DeclKind::Friend => {
                        if let kiln_ast::decl::FriendTarget::Decl(fd) = ast.decls.friend_target(m) {
                            names.insert(ast.decls.get(fd).name());
                        }
                    }
                    _ => {
                        names.insert(d.name());
                    }
                }
            }
        }
        names
    }

    fn collect_retained_names(&self) -> RetainedNameSet {
        let ast = self.session.ast;
        let sm = self.session.sm;
        let mut names = HashSet::new();
        let mut udir_locs = Vec::new();
        let mut has_unpositioned_udir = false;
        let mut stack: Vec<DeclId> = self
            .collect_openings_under_old_root()
            .into_iter()
            .filter(|&op| !under_opening_any_linkage(ast, op, self.selected))
            .collect();
        while let Some(ctx) = stack.pop() {
            for m in ast.members(ctx) {
                let d = ast.decls.get(m);
                match d.kind() {
                    DeclKind::LinkageSpec | DeclKind::Export => stack.push(m),
                    DeclKind::UsingDirective => {
                        if !d.has(DeclFlags::IMPLICIT) {
                            let loc = ast.decl_extent(m).map_or(d.loc(), |e| e.full.lo);
                            let exp = sm.expansion_loc(loc);
                            if exp.is_valid()
                                && sm.entry_bounds(exp).is_some()
                                && ast.modules.owner(m).unit == 0
                            {
                                udir_locs.push(exp);
                            } else {
                                has_unpositioned_udir = true;
                            }
                        }
                    }
                    DeclKind::Namespace => {
                        if !d.name().is_empty() {
                            names.insert(d.name());
                        }
                    }
                    DeclKind::Enum => {
                        names.insert(d.name());
                        if ast.decls.enumeration(m).is_some_and(|e| !e.is_scoped()) {
                            stack.push(m);
                        }
                    }
                    DeclKind::CXXRecord => {
                        names.insert(d.name());
                        collect_record_friends(ast, m, &mut names);
                    }
                    DeclKind::ClassTemplate => {
                        names.insert(d.name());
                        if let Some(pat) = ast.template_info(m).and_then(|t| t.pattern) {
                            collect_record_friends(ast, pat, &mut names);
                        }
                    }
                    DeclKind::Using => {
                        names.insert(d.name());
                        for s in ast.using_shadows(m) {
                            names.insert(ast.decls.get(s).name());
                        }
                    }
                    DeclKind::Friend => {
                        if let kiln_ast::decl::FriendTarget::Decl(fd) = ast.decls.friend_target(m) {
                            names.insert(ast.decls.get(fd).name());
                        }
                    }
                    _ => {
                        if self.entity_stayed_behind(m) {
                            names.insert(d.name());
                        }
                    }
                }
            }
        }
        let has_ops = names.iter().any(|n| n.kind() == DeclNameKind::Operator);
        RetainedNameSet { names, has_ops, udir_locs, has_unpositioned_udir }
    }

    fn probe_written_names(&mut self, id: WrittenRefId, row: &WrittenRef) -> NameProbe {
        let ast = self.session.ast;
        let lookup_names = ast.written_refs.lookup_names(id);
        if !lookup_names.is_empty() {
            return NameProbe::Known(lookup_names.to_vec());
        }
        if let Some(dn) = self.pattern_expr_name(id) {
            return match dn.kind() {
                DeclNameKind::Constructor
                | DeclNameKind::Destructor
                | DeclNameKind::Conversion
                | DeclNameKind::DeductionGuide => NameProbe::NonAdl,
                DeclNameKind::Identifier
                | DeclNameKind::Operator
                | DeclNameKind::LiteralOperator => NameProbe::Known(vec![dn]),
            };
        }
        let Some(text) = self.session.sm.span_text(row.range) else {
            return NameProbe::Unknown;
        };
        parse_written_name_text(ast, &mut self.declared_type_ns_names, text)
    }

    fn pattern_expr_name(&mut self, id: WrittenRefId) -> Option<DeclName> {
        let ast = self.session.ast;
        let map = self.pattern_names.get_or_insert_with(|| {
            let mut out = HashMap::new();
            for (node, ref_id) in ast.written_refs.pattern_nodes() {
                let PatternNode::Expr(expr) = node else {
                    continue;
                };
                let dn = match ast.exprs.get(expr).kind() {
                    ExprKind::UnresolvedLookupExpr => ast.unresolved_name(expr),
                    ExprKind::CXXDependentScopeMemberExpr => ast.dependent_member_name(expr),
                    ExprKind::DependentScopeDeclRefExpr => ast.dependent_scope_ref_name(expr),
                    _ => DeclName::EMPTY,
                };
                if !dn.is_empty() {
                    out.insert(ref_id, dn);
                }
            }
            out
        });
        map.get(&id).copied()
    }

    fn is_alloc_operator_spelling(&self, row: &WrittenRef) -> bool {
        self.session.sm.span_text(row.range).is_some_and(|t| matches!(t, "new" | "delete"))
    }

    /// Checks every `using`-declaration, `using enum`, and `using`-directive
    /// across the translation unit (`[namespace.udecl]`, `[namespace.udir]`,
    /// `[over.match]`, `[enum.udecl]`, `[basic.lookup.qual]`). A split in-place
    /// rename must refuse when any `using` names an overload set split across
    /// moved and retained openings, names a target/qualifier that moved away
    /// while the `using` itself is not carried intact into the new namespace,
    /// or sits at namespace scope inside a moved opening where a later retained
    /// opening, later retained out-of-line declaration, non-moved
    /// `using namespace`, or old-path qualified use can observe it.
    fn check_using_decls(&mut self) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        for u in ast.decls.ids() {
            let decl = ast.decls.get(u);
            if decl.has(DeclFlags::INVALID) || decl.has(DeclFlags::IMPLICIT) {
                continue;
            }
            if decl.kind() == DeclKind::UsingDirective
                && !self.decl_in_moved_opening(u)
                && let Some(t) = ast.using_target(u)
            {
                let t = ast.resolve_alias(ast.strip_shadow(t));
                if ast.decls.get(t).kind() == DeclKind::Namespace {
                    self.non_moved_udir_targets.insert(ast.primary_context(t));
                }
            }
        }
        for u in ast.decls.ids() {
            let decl = ast.decls.get(u);
            if decl.has(DeclFlags::INVALID) || decl.has(DeclFlags::IMPLICIT) {
                continue;
            }
            match decl.kind() {
                DeclKind::Using => self.check_one_using_decl(u)?,
                DeclKind::UsingEnum => self.check_one_using_enum(u)?,
                DeclKind::UsingDirective => self.check_one_using_directive(u)?,
                DeclKind::UnresolvedUsingValue
                | DeclKind::UnresolvedUsingTypename
                | DeclKind::UnresolvedUsingIfExists
                | DeclKind::UsingPack => self.check_one_unresolved_using(u)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn check_one_using_decl(&mut self, u: DeclId) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let in_moved = self.decl_in_moved_opening(u);
        let mut info = NnsInfo::default();
        if let Some(q) = ast.using_qualifier(u).or_else(|| ast.decl_qualifier(u)) {
            self.inspect_nns(q, &mut info, 0);
        }

        let mut any_shadow = false;
        let mut any_moved = false;
        let mut any_retained = false;
        for s in ast.using_shadows(u) {
            any_shadow = true;
            let (sm, sr) = self.shadow_effective_sides(s);
            any_moved |= sm;
            any_retained |= sr;
        }

        if in_moved {
            if info.has_splice
                || info.explicit_old_root
                || info.touches_retained_entity
                || any_retained
            {
                return Err(RequalReason::QualifierUnstable);
            }
            return self.check_moved_ns_scope_using_leak(u);
        }

        if any_moved
            || info.has_splice
            || info.touches_moved_entity
            || info.touches_moved_only_ns
            || (!any_shadow && info.touches_moved_or_split_ns)
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_one_using_enum(&mut self, u: DeclId) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let in_moved = self.decl_in_moved_opening(u);
        let mut info = NnsInfo::default();
        if let Some(q) = ast.decl_qualifier(u).or_else(|| ast.using_qualifier(u)) {
            self.inspect_nns(q, &mut info, 0);
        }

        let mut any_moved = false;
        let mut any_retained = false;
        if let Some(target) = ast.using_target(u) {
            let (tm, tr) = self.using_target_sides(target);
            any_moved |= tm;
            any_retained |= tr;
        }
        for s in ast.using_shadows(u) {
            let (sm, sr) = self.shadow_effective_sides(s);
            any_moved |= sm;
            any_retained |= sr;
        }

        if in_moved {
            if info.has_splice
                || info.explicit_old_root
                || info.touches_retained_entity
                || any_retained
            {
                return Err(RequalReason::QualifierUnstable);
            }
            return self.check_moved_ns_scope_using_leak(u);
        }

        if any_moved
            || info.has_splice
            || info.touches_moved_entity
            || info.touches_moved_only_ns
            || (ast.using_target(u).is_none() && info.touches_moved_or_split_ns)
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_one_unresolved_using(&mut self, u: DeclId) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let in_moved = self.decl_in_moved_opening(u);
        let mut info = NnsInfo::default();
        if let Some(q) = ast.using_qualifier(u).or_else(|| ast.decl_qualifier(u)) {
            self.inspect_nns(q, &mut info, 0);
        }

        if in_moved {
            if info.has_splice || info.explicit_old_root || info.touches_retained_entity {
                return Err(RequalReason::QualifierUnstable);
            }
            return self.check_moved_ns_scope_using_leak(u);
        }

        if info.has_splice
            || info.touches_moved_entity
            || info.touches_moved_only_ns
            || (info.has_unresolved_member && info.touches_old_root)
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_one_using_directive(&mut self, u: DeclId) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let in_moved = self.decl_in_moved_opening(u);
        let mut info = NnsInfo::default();
        if let Some(q) = ast.decl_qualifier(u).or_else(|| ast.using_qualifier(u)) {
            self.inspect_nns(q, &mut info, 0);
        }
        let target = ast.using_target(u).and_then(|t| {
            let t = ast.resolve_alias(ast.strip_shadow(t));
            (ast.decls.get(t).kind() == DeclKind::Namespace).then(|| ast.primary_context(t))
        });

        if in_moved {
            if info.has_splice
                || info.explicit_old_root
                || info.touches_retained_entity
                || target.is_some_and(|t| self.ns_sides(t).1)
            {
                return Err(RequalReason::QualifierUnstable);
            }
            return self.check_moved_ns_scope_using_leak(u);
        }

        if info.has_splice
            || info.touches_moved_entity
            || info.touches_moved_only_ns
            || target.is_some_and(|t| {
                let (m, r) = self.ns_sides(t);
                m && !r
            })
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_moved_ns_scope_using_leak(&mut self, u: DeclId) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let sm = self.session.sm;
        let Some(raw_ctx) = ast.decls.get(u).ctx() else {
            return Ok(());
        };
        let opening = skip_any_linkage_or_export(ast, raw_ctx);
        if ast.decls.get(opening).kind() != DeclKind::Namespace {
            return Ok(());
        }
        let u_loc = ast.decls.get(u).loc();
        let chain = self.moved_using_visibility_namespaces(opening);
        let mut need_ool = false;

        for &target_ns in &chain {
            let qual_can_observe = self.non_moved_qual_ns.get(&target_ns).is_some_and(|locs| {
                locs.iter().any(|loc| {
                    !u_loc.is_valid()
                        || loc.is_none_or(|use_loc| !is_before_in_tu(sm, use_loc, u_loc))
                })
            });
            if qual_can_observe || self.non_moved_udir_targets.contains(&target_ns) {
                return Err(RequalReason::QualifierUnstable);
            }
            for op in ast.redecls_of(target_ns) {
                let d = ast.decls.get(op);
                if d.has(DeclFlags::IMPLICIT) || d.has(DeclFlags::INVALID) {
                    continue;
                }
                if under_opening_any_linkage(ast, op, self.selected) {
                    continue;
                }
                if !u_loc.is_valid() || !d.loc().is_valid() || !is_before_in_tu(sm, d.loc(), u_loc)
                {
                    return Err(RequalReason::QualifierUnstable);
                }
                need_ool = true;
            }
        }

        if need_ool {
            let ool = self.collect_retained_ool_decls();
            for &(sem_ns, d_loc) in ool {
                if chain.iter().any(|&t| ns_is_same_or_nested_under(ast, sem_ns, t))
                    && (!u_loc.is_valid()
                        || !d_loc.is_valid()
                        || !is_before_in_tu(sm, d_loc, u_loc))
                {
                    return Err(RequalReason::QualifierUnstable);
                }
            }
        }
        Ok(())
    }

    fn moved_using_visibility_namespaces(&self, opening: DeclId) -> Vec<DeclId> {
        let ast = self.session.ast;
        let mut chain = Vec::new();
        let mut cur = ast.primary_context(opening);
        for _ in 0..32 {
            chain.push(cur);
            if !ast.decls.namespace(cur).is_some_and(NamespaceData::is_inline) {
                break;
            }
            let Some(parent) = ast.decls.get(cur).ctx() else {
                break;
            };
            let parent = skip_any_linkage_or_export(ast, parent);
            if ast.decls.get(parent).kind() != DeclKind::Namespace {
                break;
            }
            cur = ast.primary_context(parent);
        }
        chain
    }

    fn collect_retained_ool_decls(&mut self) -> &[(DeclId, Loc)] {
        let ast = self.session.ast;
        if self.retained_ool_decls.is_none() {
            let mut out = Vec::new();
            for d in ast.decls.ids() {
                let decl = ast.decls.get(d);
                if decl.has(DeclFlags::INVALID)
                    || decl.has(DeclFlags::IMPLICIT)
                    || matches!(
                        decl.kind(),
                        DeclKind::Namespace
                            | DeclKind::LinkageSpec
                            | DeclKind::Export
                            | DeclKind::TranslationUnit
                            | DeclKind::Using
                            | DeclKind::UsingEnum
                            | DeclKind::UsingDirective
                            | DeclKind::UsingShadow
                    )
                {
                    continue;
                }
                if self.compute_scope_side(d) == ScopeSide::Selected {
                    continue;
                }
                // Out-of-line declaration whose lexical context is outside the
                // namespace (or in a different opening) while its semantic
                // parent namespace is under `old_root`, and the entity is not
                // moving exclusively with `selected`.
                let Some(sem_ns) = enclosing_semantic_namespace(ast, d) else {
                    continue;
                };
                if !self.ns_under_old_root(sem_ns) {
                    continue;
                }
                if enclosing_lexical_namespace(ast, d).map(|l| ast.primary_context(l))
                    != Some(ast.primary_context(sem_ns))
                {
                    out.push((ast.primary_context(sem_ns), decl.loc()));
                }
            }
            self.retained_ool_decls = Some(out);
        }
        self.retained_ool_decls.as_deref().unwrap_or(&[])
    }

    fn is_moved_using_shadow(&self, mut d: DeclId) -> bool {
        let ast = self.session.ast;
        for _ in 0..64 {
            if ast.decls.get(d).kind() != DeclKind::UsingShadow {
                break;
            }
            if self.decl_in_moved_opening(d) {
                return true;
            }
            let Some(next) = ast.shadow_named(d) else {
                break;
            };
            d = next;
        }
        false
    }

    fn route_uses_moved_using(&self, route: &Route) -> bool {
        let ast = self.session.ast;
        if self.is_moved_using_shadow(route.found) {
            return true;
        }
        ast.written_refs.qual_steps(route).iter().any(|&step| {
            matches!(step, QualStep::Udir(u) if !ast.decls.get(u).has(DeclFlags::IMPLICIT) && self.decl_in_moved_opening(u))
        })
    }

    fn check_row_uses_moved_using(
        &self,
        id: WrittenRefId,
        row: &WrittenRef,
    ) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if row.found.is_some_and(|f| self.is_moved_using_shadow(f))
            || refs.using_directive(id).is_some_and(|u| self.decl_in_moved_opening(u))
            || ast.udir_path(id).iter().any(|&u| self.decl_in_moved_opening(u))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        if refs.route_state(id) == RouteState::Complete
            && refs.routes(id).iter().any(|r| self.route_uses_moved_using(r))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_spec_uses_moved_using(
        &self,
        spec: &kiln_ast::written_refs::SpecRef,
    ) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if spec.found.is_some_and(|f| self.is_moved_using_shadow(f))
            || spec.udir.is_some_and(|u| self.decl_in_moved_opening(u))
            || ast.spec_udir_path(spec).iter().any(|&u| self.decl_in_moved_opening(u))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        if refs.spec_route_state(spec) == RouteState::Complete
            && refs.spec_routes(spec).iter().any(|r| self.route_uses_moved_using(r))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn non_moved_nns_target(&mut self, row: &WrittenRef) -> Option<DeclId> {
        if row.role != RefRole::Nns {
            return None;
        }
        let ast = self.session.ast;
        let entity = row.entity?;
        let ns = ast.resolve_alias(ast.strip_shadow(entity));
        if ast.decls.get(ns).kind() != DeclKind::Namespace {
            return None;
        }
        if self.is_moved_only_decl_qualifier(row) {
            return None;
        }
        Some(ast.primary_context(ns))
    }

    fn record_qual_chain_ns(&mut self, mut id: WrittenRefId) {
        let refs = &self.session.ast.written_refs;
        let sm = self.session.sm;
        let use_exp = sm.expansion_loc(refs.get(id).range.lo);
        let use_loc = (use_exp.is_valid() && sm.entry_bounds(use_exp).is_some()).then_some(use_exp);
        let mut chain = Vec::new();
        while let QualLink::Entry(q) = refs.get(id).qualifier.link() {
            if q.index() >= id.index() {
                break;
            }
            chain.push(q);
            id = q;
        }
        for q in chain {
            let qrow = *self.session.ast.written_refs.get(q);
            if let Some(ns) = self.non_moved_nns_target(&qrow) {
                self.non_moved_qual_ns.entry(ns).or_default().push(use_loc);
            }
        }
    }

    fn is_moved_only_decl_qualifier(&mut self, row: &WrittenRef) -> bool {
        let ast = self.session.ast;
        let Some(enc) = row.enclosing else {
            return false;
        };
        let decl = ast.decls.get(enc);
        if self.moved_ool_semantic_owner(enc).is_none() {
            return false;
        }
        decl.loc().is_valid()
            && row.range.lo.is_valid()
            && is_before_in_tu(self.session.sm, row.range.lo, decl.loc())
    }

    /// If `d` is lexically inside a moved opening under `old_root`, returns the
    /// primary context of that enclosing namespace.
    fn moved_opening_ns(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.session.ast;
        let d = skip_any_linkage_or_export(ast, d);
        let ns = if ast.decls.get(d).kind() == DeclKind::Namespace {
            Some(d)
        } else {
            enclosing_lexical_namespace(ast, d)
        }?;
        (self.ns_under_old_root(ns) && under_opening_any_linkage(ast, ns, self.selected))
            .then(|| ast.primary_context(ns))
    }

    /// If `d` sits inside an out-of-line definition at translation-unit scope
    /// whose semantic namespace-owned entity under `old_root` moves exclusively
    /// with `selected` (`moved && !retained`, `[namespace.memdef]/2`, WP-4800),
    /// returns `Some((ns_member, sem_ns))`.
    fn moved_ool_semantic_owner(&mut self, d: DeclId) -> Option<(DeclId, DeclId)> {
        if let Some(&cached) = self.moved_ool_memo.get(&d) {
            return cached;
        }
        let result = self.compute_moved_ool_semantic_owner(d);
        self.moved_ool_memo.insert(d, result);
        result
    }

    fn compute_moved_ool_semantic_owner(&self, start: DeclId) -> Option<(DeclId, DeclId)> {
        let ast = self.session.ast;
        let mut lex = Some(start);
        while let Some(c) = lex {
            let c = skip_any_linkage_or_export(ast, c);
            match ast.decls.get(c).kind() {
                DeclKind::Namespace => return None,
                DeclKind::TranslationUnit => break,
                _ => lex = ast.decls.lexical_ctx(c),
            }
        }
        if self.decl_sides(start).1 {
            return None;
        }
        let mut sem = Some(start);
        while let Some(c) = sem {
            let c = skip_any_linkage_or_export(ast, c);
            if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return None;
            }
            let parent = skip_any_linkage_or_export(ast, ast.decls.get(c).ctx()?);
            if ast.decls.get(parent).kind() == DeclKind::Namespace {
                if !self.ns_under_old_root(parent) {
                    return None;
                }
                if matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::NamespaceAlias
                        | DeclKind::Using
                        | DeclKind::UsingEnum
                        | DeclKind::UsingDirective
                        | DeclKind::UnresolvedUsingValue
                        | DeclKind::UnresolvedUsingTypename
                        | DeclKind::UnresolvedUsingIfExists
                        | DeclKind::UsingPack
                ) {
                    return None;
                }
                let (moved, retained) = self.decl_sides(c);
                if !moved || retained {
                    return None;
                }
                return Some((c, ast.primary_context(parent)));
            }
            sem = Some(parent);
        }
        None
    }

    /// Returns the primary namespace context of `d` when `d` is lexically inside
    /// a moved opening or sits inside an out-of-line definition of a moved-only
    /// entity semantically owned under `old_root` (`[namespace.memdef]/2`,
    /// WP-4800).
    fn moved_scope_ns(&mut self, d: DeclId) -> Option<DeclId> {
        self.moved_opening_ns(d).or_else(|| self.moved_ool_semantic_owner(d).map(|(_, ns)| ns))
    }

    fn row_qual_starts_outside_moved_scope(&self, id: WrittenRefId) -> bool {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        let mut cur = id;
        let mut is_qualified = false;
        while let QualLink::Entry(q) = refs.get(cur).qualifier.link() {
            if q.index() >= cur.index() {
                return true;
            }
            cur = q;
            is_qualified = true;
        }
        if !is_qualified && refs.get(id).role != RefRole::Nns {
            return refs.get(id).qualifier.link() != QualLink::None;
        }
        match refs.get(cur).qualifier.link() {
            QualLink::Global | QualLink::Entry(_) => true,
            QualLink::Specifier => false,
            QualLink::None => {
                let Some(e) = refs.get(cur).entity else {
                    return true;
                };
                let stripped = ast.strip_shadow(e);
                match ast.decls.get(stripped).kind() {
                    DeclKind::Namespace => {
                        let primary = ast.primary_context(stripped);
                        primary == self.old_root
                            || !self.ns_under_old_root(primary)
                            || !self.ns_sides(primary).0
                    }
                    DeclKind::NamespaceAlias => true,
                    _ => false,
                }
            }
        }
    }

    /// True if inline namespace `ns` under `old_root` preserves its `inline`
    /// status in `new_root`: its earliest selected opening in TU order must
    /// itself carry the `inline` keyword (`[namespace.def]/8`).
    fn moved_inline_ns_preserves_inline(&self, ns: DeclId) -> bool {
        let ast = self.session.ast;
        let sm = self.session.sm;
        let primary = ast.primary_context(ns);
        let mut earliest: Option<(DeclId, Loc)> = None;
        for op in ast.redecls_of(primary) {
            let d = ast.decls.get(op);
            if d.has(DeclFlags::IMPLICIT) || d.has(DeclFlags::INVALID) {
                continue;
            }
            if !under_opening_any_linkage(ast, op, self.selected) {
                continue;
            }
            let loc = d.loc();
            if !loc.is_valid() {
                return false;
            }
            if earliest.is_none_or(|(_, best)| is_before_in_tu(sm, loc, best)) {
                earliest = Some((op, loc));
            }
        }
        earliest
            .is_some_and(|(op, _)| ast.namespace_def(op).is_some_and(|nd| nd.inline_kw.is_some()))
    }

    fn moved_using_chain_breaks_inline(&self, using_decl: DeclId, scope_ns: DeclId) -> bool {
        let ast = self.session.ast;
        let Some(u_ns) = self.moved_opening_ns(using_decl) else {
            return false;
        };
        let mut cur = u_ns;
        for _ in 0..32 {
            if cur == scope_ns {
                return false;
            }
            if !ast.decls.namespace(cur).is_some_and(NamespaceData::is_inline) {
                return false;
            }
            if self.ns_under_old_root(cur) && !self.moved_inline_ns_preserves_inline(cur) {
                return true;
            }
            let Some(parent) = ast.decls.get(cur).ctx() else {
                break;
            };
            let parent = skip_any_linkage_or_export(ast, parent);
            if ast.decls.get(parent).kind() != DeclKind::Namespace {
                break;
            }
            cur = ast.primary_context(parent);
        }
        false
    }

    fn moved_using_shadow_breaks_inline(&self, mut d: DeclId, scope_ns: DeclId) -> bool {
        let ast = self.session.ast;
        for _ in 0..64 {
            if ast.decls.get(d).kind() != DeclKind::UsingShadow {
                break;
            }
            if self.moved_using_chain_breaks_inline(d, scope_ns) {
                return true;
            }
            let Some(next) = ast.shadow_named(d) else {
                break;
            };
            d = next;
        }
        false
    }

    fn moved_udir_breaks_inline(&self, u: DeclId, scope_ns: DeclId) -> bool {
        !self.session.ast.decls.get(u).has(DeclFlags::IMPLICIT)
            && self.moved_using_chain_breaks_inline(u, scope_ns)
    }

    fn route_breaks_moved_inline(&self, route: &Route, scope_ns: DeclId) -> bool {
        let ast = self.session.ast;
        if self.moved_using_shadow_breaks_inline(route.found, scope_ns) {
            return true;
        }
        ast.written_refs.qual_steps(route).iter().any(|&step| match step {
            QualStep::Inline(inl) => {
                self.ns_under_old_root(inl) && !self.moved_inline_ns_preserves_inline(inl)
            }
            QualStep::Udir(u) => self.moved_udir_breaks_inline(u, scope_ns),
            QualStep::AnonRecord(_) => false,
        })
    }

    fn check_row_broken_moved_inline(
        &self,
        id: WrittenRefId,
        row: &WrittenRef,
        scope_ns: DeclId,
    ) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if row.found.is_some_and(|f| self.moved_using_shadow_breaks_inline(f, scope_ns))
            || refs.using_directive(id).is_some_and(|u| self.moved_udir_breaks_inline(u, scope_ns))
            || ast.udir_path(id).iter().any(|&u| self.moved_udir_breaks_inline(u, scope_ns))
            || (refs.route_state(id) == RouteState::Complete
                && refs.routes(id).iter().any(|r| self.route_breaks_moved_inline(r, scope_ns)))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_spec_broken_moved_inline(
        &self,
        spec: &kiln_ast::written_refs::SpecRef,
        scope_ns: DeclId,
    ) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let refs = &ast.written_refs;
        if spec.found.is_some_and(|f| self.moved_using_shadow_breaks_inline(f, scope_ns))
            || spec.udir.is_some_and(|u| self.moved_udir_breaks_inline(u, scope_ns))
            || ast.spec_udir_path(spec).iter().any(|&u| self.moved_udir_breaks_inline(u, scope_ns))
            || (refs.spec_route_state(spec) == RouteState::Complete
                && refs
                    .spec_routes(spec)
                    .iter()
                    .any(|r| self.route_breaks_moved_inline(r, scope_ns)))
        {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn check_using_written_ref(&self, row: &WrittenRef) -> Result<(), RequalReason> {
        let ast = self.session.ast;
        let Some(entity) = row.entity else {
            return Ok(());
        };
        let in_moved = row.enclosing.is_some_and(|d| self.decl_in_moved_opening(d));
        let stripped = strip_all_shadows(ast, entity);
        let (m, r) = self.using_target_sides(stripped);
        let moved_away = m && !(r && ast.all_redecls_c_language_linkage(stripped));
        if in_moved {
            if r {
                return Err(RequalReason::QualifierUnstable);
            }
        } else if moved_away {
            return Err(RequalReason::QualifierUnstable);
        }
        Ok(())
    }

    fn decl_in_moved_opening(&self, d: DeclId) -> bool {
        let ast = self.session.ast;
        let d = skip_any_linkage_or_export(ast, d);
        let ns = if ast.decls.get(d).kind() == DeclKind::Namespace {
            Some(d)
        } else {
            enclosing_lexical_namespace(ast, d)
        };
        ns.is_some_and(|lex| {
            self.ns_under_old_root(lex) && under_opening_any_linkage(ast, lex, self.selected)
        })
    }

    fn using_target_sides(&self, d: DeclId) -> (bool, bool) {
        let ast = self.session.ast;
        let d = strip_all_shadows(ast, d);
        let mut in_implicit_spec = false;
        let mut moved = false;
        let mut retained = false;

        let mut ctx = ast.decls.get(d).ctx();
        while let Some(c) = ctx {
            let c = skip_any_linkage_or_export(ast, c);
            match ast.decls.get(c).kind() {
                DeclKind::Namespace | DeclKind::TranslationUnit => break,
                DeclKind::CXXRecord | DeclKind::Enum => {
                    if ast.spec_info(c).is_some_and(|(_, s)| {
                        matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                    }) {
                        in_implicit_spec = true;
                    }
                    let (cm, cr) = self.decl_sides(c);
                    moved |= cm;
                    retained |= cr;
                }
                _ => {}
            }
            ctx = ast.decls.get(c).ctx();
        }

        if let Some(pat) = ast.instantiated_from(d) {
            let (pm, pr) = self.decl_sides(pat);
            moved |= pm;
            retained |= pr;
            if !in_implicit_spec {
                let (dm, dr) = self.decl_sides(d);
                moved |= dm;
                retained |= dr;
            }
        } else if !in_implicit_spec {
            let (dm, dr) = self.decl_sides(d);
            moved |= dm;
            retained |= dr;
        }
        (moved, retained)
    }

    fn shadow_effective_sides(&self, shadow: DeclId) -> (bool, bool) {
        let ast = self.session.ast;
        let target = strip_all_shadows(ast, shadow);
        let (tm, tr) = self.using_target_sides(target);
        let mut moved = tm && !(tr && ast.all_redecls_c_language_linkage(target));
        let mut retained = tr;

        let mut cur = ast.shadow_named(shadow);
        for _ in 0..64 {
            let Some(inter) = cur else { break };
            if let Some(lex) = enclosing_lexical_namespace(ast, inter)
                && self.ns_under_old_root(lex)
            {
                if under_opening_any_linkage(ast, lex, self.selected) {
                    moved = true;
                } else {
                    retained = true;
                }
            }
            let mut ctx = ast.decls.get(inter).ctx();
            while let Some(c) = ctx {
                let c = skip_any_linkage_or_export(ast, c);
                match ast.decls.get(c).kind() {
                    DeclKind::Namespace | DeclKind::TranslationUnit => break,
                    DeclKind::CXXRecord | DeclKind::Enum => {
                        let (cm, cr) = self.decl_sides(c);
                        moved |= cm;
                        retained |= cr;
                    }
                    _ => {}
                }
                ctx = ast.decls.get(c).ctx();
            }
            cur = ast.shadow_named(inter);
        }
        (moved, retained)
    }

    fn inspect_nns(&self, nns: NnsId, info: &mut NnsInfo, depth: u8) {
        if depth >= 32 {
            return;
        }
        let ast = self.session.ast;
        match ast.types.nns_view(nns) {
            Nns::Global => {}
            Nns::Namespace { prefix, ns } => {
                if let Some(p) = prefix {
                    self.inspect_nns(p, info, depth + 1);
                }
                if self.ns_under_old_root(ns) {
                    info.touches_old_root = true;
                    let (m, r) = self.ns_sides(ns);
                    if ast.primary_context(ns) == self.old_root || r {
                        info.explicit_old_root = true;
                    }
                    if m {
                        info.touches_moved_or_split_ns = true;
                    }
                    if m && !r {
                        info.touches_moved_only_ns = true;
                    }
                }
            }
            Nns::NamespaceAlias { prefix, alias, ns } => {
                if let Some(p) = prefix {
                    self.inspect_nns(p, info, depth + 1);
                }
                let (am, ar) = self.decl_sides(alias);
                if am {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if ar {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
                if self.ns_under_old_root(ns) {
                    info.touches_old_root = true;
                    let (m, r) = self.ns_sides(ns);
                    if !am || ar || r {
                        info.explicit_old_root = true;
                    }
                    if m {
                        info.touches_moved_or_split_ns = true;
                    }
                    if m && !r {
                        info.touches_moved_only_ns = true;
                    }
                }
            }
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.inspect_nns(p, info, depth + 1);
                }
                self.inspect_nns_type(ty, info, depth + 1);
            }
            Nns::Identifier { prefix, .. } => {
                if let Some(p) = prefix {
                    self.inspect_nns(p, info, depth + 1);
                }
                info.has_unresolved_member = true;
            }
            Nns::Splice(_) => {
                info.has_splice = true;
            }
        }
    }

    fn inspect_nns_type(&self, ty: QualType, info: &mut NnsInfo, depth: u8) {
        if depth >= 32 {
            return;
        }
        let ast = self.session.ast;
        match ast.types.view(ty.ty()) {
            TypeView::Record(d)
            | TypeView::Enum(d)
            | TypeView::InjectedClassName { pattern: d, .. } => {
                let (m, r) = self.using_target_sides(d);
                if m {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if r {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
            }
            TypeView::Typedef { decl, underlying } => {
                let (m, r) = self.using_target_sides(decl);
                if m {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if r {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
                self.inspect_nns_type(underlying, info, depth + 1);
            }
            TypeView::Using { shadow, underlying } => {
                let (m, r) = self.shadow_effective_sides(shadow);
                if m {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if r {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
                self.inspect_nns_type(underlying, info, depth + 1);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(q) = nns {
                    self.inspect_nns(q, info, depth + 1);
                }
                self.inspect_nns_type(named, info, depth + 1);
            }
            TypeView::TemplateSpecialization { name, underlying, .. } => {
                self.inspect_template_name(name, info, depth + 1);
                if let Some(u) = underlying {
                    self.inspect_nns_type(u, info, depth + 1);
                }
            }
            TypeView::DependentName { nns, .. }
            | TypeView::DependentTemplateSpecialization { nns, .. } => {
                self.inspect_nns(nns, info, depth + 1);
                info.has_unresolved_member = true;
            }
            TypeView::SubstTemplateTypeParm { replacement, .. } => {
                self.inspect_nns_type(replacement, info, depth + 1);
            }
            TypeView::Paren(inner)
            | TypeView::PackExpansion { pattern: inner, .. }
            | TypeView::Attributed { modified: inner, .. }
            | TypeView::Decayed { adjusted: inner, .. }
            | TypeView::Decltype { underlying: inner, .. }
            | TypeView::TypeOf { underlying: Some(inner), .. }
            | TypeView::UnaryTransform { result: Some(inner), .. }
            | TypeView::PackIndexing { selected: Some(inner), .. } => {
                self.inspect_nns_type(inner, info, depth + 1);
            }
            TypeView::UnresolvedUsing(d) => {
                info.has_unresolved_member = true;
                if let Some(q) = ast.using_qualifier(d).or_else(|| ast.decl_qualifier(d)) {
                    self.inspect_nns(q, info, depth + 1);
                }
            }
            TypeView::Splice { designated, .. } => {
                info.has_splice = true;
                if let Some(u) = designated {
                    self.inspect_nns_type(u, info, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn inspect_template_name(&self, name: TemplateNameId, info: &mut NnsInfo, depth: u8) {
        if depth >= 32 {
            return;
        }
        let ast = self.session.ast;
        match ast.types.template_name_view(name) {
            TemplateName::Template(d) => {
                let (m, r) = self.using_target_sides(d);
                if m {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if r {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                self.inspect_nns(nns, info, depth + 1);
                self.inspect_template_name(underlying, info, depth + 1);
            }
            TemplateName::Using { shadow, underlying } => {
                let (m, r) = self.shadow_effective_sides(shadow);
                if m {
                    info.touches_moved_entity = true;
                    info.touches_old_root = true;
                }
                if r {
                    info.touches_retained_entity = true;
                    info.touches_old_root = true;
                }
                self.inspect_template_name(underlying, info, depth + 1);
            }
            TemplateName::SubstTemplateTemplateParm { replacement, .. } => {
                self.inspect_template_name(replacement, info, depth + 1);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.inspect_nns(nns, info, depth + 1);
                info.has_unresolved_member = true;
            }
            TemplateName::Splice { .. } | TemplateName::SpliceProfile(_) => {
                info.has_splice = true;
            }
            TemplateName::Overloaded(_)
            | TemplateName::TemplateTemplateParm { .. }
            | TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. } => {}
        }
    }
}

fn parse_written_name_text(
    ast: &Ast,
    cache: &mut Option<DeclaredTypeNsNames>,
    raw: &str,
) -> NameProbe {
    let text = raw.trim();
    if text.is_empty() {
        return NameProbe::Unknown;
    }
    if let Some(probe) = parse_non_template_name_text(ast, cache, text) {
        return probe;
    }
    if let Some(base) = strip_trailing_template_args(text)
        && let Some(probe) = parse_non_template_name_text(ast, cache, base.trim_end())
    {
        return probe;
    }
    NameProbe::Unknown
}

fn parse_non_template_name_text(
    ast: &Ast,
    cache: &mut Option<DeclaredTypeNsNames>,
    text: &str,
) -> Option<NameProbe> {
    if is_identifier(text) {
        let names = ast.symbols().get(text).map(DeclName::ident).into_iter().collect();
        return Some(NameProbe::Known(names));
    }
    if let Some(after_op) = text.strip_prefix("operator")
        && after_op.bytes().next().is_some_and(|b| !b.is_ascii_alphanumeric() && b != b'_')
    {
        let rest = after_op.trim_start();
        if rest.is_empty() {
            return None;
        }
        if let Some(after_quotes) = rest.strip_prefix("\"\"") {
            let suffix = after_quotes.trim_start();
            if is_identifier(suffix) {
                let names =
                    ast.symbols().get(suffix).map(DeclName::literal_operator).into_iter().collect();
                return Some(NameProbe::Known(names));
            }
            return None;
        }
        if let Some(op) = parse_operator_spelling(rest) {
            return Some(NameProbe::Known(vec![DeclName::operator(op)]));
        }
        if after_op.bytes().next().is_some_and(|b| b.is_ascii_whitespace())
            && is_conversion_type_id(ast, cache, rest)
        {
            return Some(NameProbe::NonAdl);
        }
        return None;
    }
    if let Some(dtor) = text.strip_prefix('~')
        && is_identifier(dtor.trim_start())
    {
        return Some(NameProbe::NonAdl);
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvTok<'a> {
    Ident(&'a str),
    ColonColon,
    TemplateArgs,
    Star,
    Amp,
    AmpAmp,
}

fn tokenize_conversion_type_id(rest: &str) -> Option<Vec<ConvTok<'_>>> {
    if rest.contains("/*") || rest.contains("//") {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(ConvTok::Ident(&rest[start..i]));
            continue;
        }
        if rest[i..].starts_with("::") {
            out.push(ConvTok::ColonColon);
            i += 2;
            continue;
        }
        if rest[i..].starts_with("&&") {
            out.push(ConvTok::AmpAmp);
            i += 2;
            continue;
        }
        match bytes[i] {
            b'*' => {
                out.push(ConvTok::Star);
                i += 1;
            }
            b'&' => {
                out.push(ConvTok::Amp);
                i += 1;
            }
            b'<' => {
                if !matches!(out.last(), Some(ConvTok::Ident(_))) {
                    return None;
                }
                let mut depth = 0usize;
                while i < bytes.len() {
                    match bytes[i] {
                        b'<' => depth += 1,
                        b'>' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if depth != 0 {
                    return None;
                }
                out.push(ConvTok::TemplateArgs);
            }
            _ => return None,
        }
    }
    Some(out)
}

fn is_cv_or_restrict_kw(s: &str) -> bool {
    matches!(s, "const" | "volatile" | "restrict" | "__restrict" | "__restrict__")
}

fn is_builtin_type_kw(s: &str) -> bool {
    matches!(
        s,
        "void"
            | "bool"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "wchar_t"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "auto"
            | "__int128"
            | "__float128"
            | "_Float16"
            | "_Float32"
            | "_Float64"
            | "_Float128"
            | "_Bool"
            | "_Complex"
    )
}

fn is_elaborated_or_typename_kw(s: &str) -> bool {
    matches!(s, "typename" | "struct" | "class" | "union" | "enum")
}

/// Lazily cached sets of identifier symbols declared as types or namespaces
/// anywhere in the TU, so `is_conversion_type_id` checks each segment in O(1)
/// instead of rescanning `ast.decls` per identifier.
struct DeclaredTypeNsNames {
    types: HashSet<Symbol>,
    namespaces: HashSet<Symbol>,
}

impl DeclaredTypeNsNames {
    fn build(ast: &Ast) -> Self {
        let mut types = HashSet::new();
        let mut namespaces = HashSet::new();
        for d in ast.decls.ids() {
            let decl = ast.decls.get(d);
            let Some(sym) = decl.name().as_ident() else {
                continue;
            };
            match decl.kind() {
                DeclKind::CXXRecord
                | DeclKind::ClassTemplate
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::TypeAliasTemplate
                | DeclKind::Enum
                | DeclKind::TemplateTypeParm
                | DeclKind::TemplateTemplateParm => {
                    types.insert(sym);
                }
                DeclKind::Namespace | DeclKind::NamespaceAlias => {
                    namespaces.insert(sym);
                }
                _ => {}
            }
        }
        Self { types, namespaces }
    }
}

/// True when any type declaration (or, if `allow_namespace`, namespace /
/// namespace-alias declaration) in the TU bears the identifier `name`; stays
/// fail-closed (`false`) for undeclared macro tokens.
fn is_declared_type_or_ns(
    ast: &Ast,
    cache: &mut Option<DeclaredTypeNsNames>,
    name: &str,
    allow_namespace: bool,
) -> bool {
    let Some(sym) = ast.symbols().get(name) else {
        return false;
    };
    let set = cache.get_or_insert_with(|| DeclaredTypeNsNames::build(ast));
    set.types.contains(&sym) || (allow_namespace && set.namespaces.contains(&sym))
}

/// True only when `rest` (the text after `operator` + whitespace) parses as a
/// C++ `conversion-type-id` (`[class.conv.fct]/1`: `type-specifier-seq`
/// followed by an optional `conversion-declarator` of `*`/`&`/`&&`/cv tokens)
/// with no comments, arbitrary operator tokens, or unknown macro identifiers
/// (WP-4780).
fn is_conversion_type_id(ast: &Ast, cache: &mut Option<DeclaredTypeNsNames>, rest: &str) -> bool {
    let Some(toks) = tokenize_conversion_type_id(rest) else {
        return false;
    };
    let mut i = 0usize;
    let mut seen_builtin = false;
    let mut seen_named = false;
    let mut pending_type_kw = false;
    let mut saw_typename = false;

    while i < toks.len() {
        match toks[i] {
            ConvTok::Star | ConvTok::Amp | ConvTok::AmpAmp => break,
            ConvTok::Ident(s) if is_cv_or_restrict_kw(s) => {
                if pending_type_kw {
                    return false;
                }
                i += 1;
            }
            ConvTok::Ident(s) if is_elaborated_or_typename_kw(s) => {
                if seen_builtin || seen_named || pending_type_kw {
                    return false;
                }
                pending_type_kw = true;
                saw_typename = s == "typename";
                i += 1;
            }
            ConvTok::Ident(s) if is_builtin_type_kw(s) => {
                if seen_named || pending_type_kw {
                    return false;
                }
                seen_builtin = true;
                i += 1;
            }
            ConvTok::ColonColon | ConvTok::Ident(_) => {
                if seen_builtin || seen_named {
                    // May be a pointer-to-member declarator `Qual::*`.
                    break;
                }
                let Some(next) = consume_qualified_type_name(ast, cache, &toks, i, saw_typename)
                else {
                    return false;
                };
                seen_named = true;
                pending_type_kw = false;
                i = next;
            }
            ConvTok::TemplateArgs => return false,
        }
    }
    if !(seen_builtin || seen_named) || pending_type_kw {
        return false;
    }
    consume_conversion_declarator(ast, cache, &toks, i)
}

fn consume_qualified_type_name(
    ast: &Ast,
    cache: &mut Option<DeclaredTypeNsNames>,
    toks: &[ConvTok<'_>],
    mut i: usize,
    saw_typename: bool,
) -> Option<usize> {
    let mut has_qual = false;
    if matches!(toks.get(i), Some(ConvTok::ColonColon)) {
        has_qual = true;
        i += 1;
    }
    let mut segs: Vec<&str> = Vec::new();
    loop {
        let ConvTok::Ident(name) = *toks.get(i)? else {
            return None;
        };
        if is_cv_or_restrict_kw(name)
            || is_builtin_type_kw(name)
            || is_elaborated_or_typename_kw(name)
        {
            return None;
        }
        segs.push(name);
        i += 1;
        if matches!(toks.get(i), Some(ConvTok::TemplateArgs)) {
            i += 1;
        }
        if matches!(toks.get(i), Some(ConvTok::ColonColon)) {
            has_qual = true;
            i += 1;
            continue;
        }
        break;
    }
    let (&last, prefix) = segs.split_last()?;
    for &seg in prefix {
        if !is_declared_type_or_ns(ast, cache, seg, true) {
            return None;
        }
    }
    if !(is_declared_type_or_ns(ast, cache, last, false) || (saw_typename && has_qual)) {
        return None;
    }
    Some(i)
}

fn consume_conversion_declarator(
    ast: &Ast,
    cache: &mut Option<DeclaredTypeNsNames>,
    toks: &[ConvTok<'_>],
    mut i: usize,
) -> bool {
    let mut saw_ref = false;
    while i < toks.len() {
        if saw_ref {
            return false;
        }
        match toks[i] {
            ConvTok::Star => {
                i += 1;
                while matches!(toks.get(i), Some(ConvTok::Ident(s)) if is_cv_or_restrict_kw(s)) {
                    i += 1;
                }
            }
            ConvTok::Amp | ConvTok::AmpAmp => {
                saw_ref = true;
                i += 1;
            }
            ConvTok::ColonColon | ConvTok::Ident(_) => {
                // Pointer-to-member `Qual::* [cv]`.
                if matches!(toks.get(i), Some(ConvTok::ColonColon)) {
                    i += 1;
                }
                loop {
                    let Some(ConvTok::Ident(name)) = toks.get(i) else {
                        return false;
                    };
                    if !is_declared_type_or_ns(ast, cache, name, true) {
                        return false;
                    }
                    i += 1;
                    if matches!(toks.get(i), Some(ConvTok::TemplateArgs)) {
                        i += 1;
                    }
                    if !matches!(toks.get(i), Some(ConvTok::ColonColon)) {
                        return false;
                    }
                    i += 1;
                    if matches!(toks.get(i), Some(ConvTok::Star)) {
                        i += 1;
                        while matches!(toks.get(i), Some(ConvTok::Ident(s)) if is_cv_or_restrict_kw(s))
                        {
                            i += 1;
                        }
                        break;
                    }
                }
            }
            ConvTok::TemplateArgs => return false,
        }
    }
    true
}

fn strip_trailing_template_args(text: &str) -> Option<&str> {
    if !text.ends_with('>') {
        return None;
    }
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().rev() {
        match b {
            b'>' => depth += 1,
            b'<' => {
                depth -= 1;
                if depth == 0 {
                    return (idx > 0).then_some(&text[..idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_operator_spelling(raw: &str) -> Option<OverloadedOperator> {
    use OverloadedOperator as O;
    if let Some(after_new) = raw.strip_prefix("new") {
        let rest = after_new.trim_start();
        if rest.is_empty() {
            return Some(O::New);
        }
        if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
            && inner.trim().is_empty()
        {
            return Some(O::ArrayNew);
        }
        return None;
    }
    if let Some(after_del) = raw.strip_prefix("delete") {
        let rest = after_del.trim_start();
        if rest.is_empty() {
            return Some(O::Delete);
        }
        if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
            && inner.trim().is_empty()
        {
            return Some(O::ArrayDelete);
        }
        return None;
    }
    if let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
        && inner.trim().is_empty()
    {
        return Some(O::Call);
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && inner.trim().is_empty()
    {
        return Some(O::Subscript);
    }
    let op = match raw {
        "+" => O::Plus,
        "-" => O::Minus,
        "*" => O::Star,
        "/" => O::Slash,
        "%" => O::Percent,
        "^" | "xor" => O::Caret,
        "&" | "bitand" => O::Amp,
        "|" | "bitor" => O::Pipe,
        "~" | "compl" => O::Tilde,
        "!" | "not" => O::Exclaim,
        "=" => O::Equal,
        "<" => O::Less,
        ">" => O::Greater,
        "+=" => O::PlusEqual,
        "-=" => O::MinusEqual,
        "*=" => O::StarEqual,
        "/=" => O::SlashEqual,
        "%=" => O::PercentEqual,
        "^=" | "xor_eq" => O::CaretEqual,
        "&=" | "and_eq" => O::AmpEqual,
        "|=" | "or_eq" => O::PipeEqual,
        "<<" => O::LessLess,
        ">>" => O::GreaterGreater,
        "<<=" => O::LessLessEqual,
        ">>=" => O::GreaterGreaterEqual,
        "==" => O::EqualEqual,
        "!=" | "not_eq" => O::ExclaimEqual,
        "<=" => O::LessEqual,
        ">=" => O::GreaterEqual,
        "<=>" => O::Spaceship,
        "&&" | "and" => O::AmpAmp,
        "||" | "or" => O::PipePipe,
        "++" => O::PlusPlus,
        "--" => O::MinusMinus,
        "," => O::Comma,
        "->*" => O::ArrowStar,
        "->" => O::Arrow,
        "co_await" => O::Coawait,
        _ => return None,
    };
    Some(op)
}

fn collect_record_friends(ast: &Ast, record: DeclId, names: &mut HashSet<DeclName>) {
    for cm in ast.members(record) {
        match ast.decls.get(cm).kind() {
            DeclKind::Friend => {
                if let kiln_ast::decl::FriendTarget::Decl(fd) = ast.decls.friend_target(cm) {
                    names.insert(ast.decls.get(fd).name());
                }
            }
            DeclKind::CXXRecord => collect_record_friends(ast, cm, names),
            DeclKind::ClassTemplate => {
                if let Some(pat) = ast.template_info(cm).and_then(|t| t.pattern) {
                    collect_record_friends(ast, pat, names);
                }
            }
            _ => {}
        }
    }
}

fn is_dependent_or_uncertain(row: &WrittenRef) -> bool {
    row.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
}

fn adl_non_empty(set: &AdlSet) -> bool {
    !set.namespaces().is_empty() || !set.classes().is_empty() || !set.enums().is_empty()
}

fn skip_any_linkage_or_export(ast: &Ast, mut d: DeclId) -> DeclId {
    while matches!(ast.decls.get(d).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
        let Some(parent) = ast.decls.lexical_ctx(d) else {
            break;
        };
        d = parent;
    }
    d
}

fn under_opening_any_linkage(ast: &Ast, mut at: DeclId, selected: &HashSet<DeclId>) -> bool {
    loop {
        at = skip_any_linkage_or_export(ast, at);
        let Some(opening) = ast.namespace_def(at) else { return false };
        if selected.contains(&opening.decl) || selected.contains(&opening.first_decl) {
            return true;
        }
        at = opening.parent;
    }
}

#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent qualifier properties accumulated in one pass"
)]
struct NnsInfo {
    explicit_old_root: bool,
    touches_moved_only_ns: bool,
    touches_moved_or_split_ns: bool,
    touches_moved_entity: bool,
    touches_retained_entity: bool,
    touches_old_root: bool,
    has_unresolved_member: bool,
    has_splice: bool,
}

fn strip_all_shadows(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..64 {
        let next = ast.strip_shadow(d);
        if next == d {
            break;
        }
        d = next;
    }
    d
}

fn enclosing_lexical_namespace(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut cur = ast.decls.lexical_ctx(d);
    while let Some(c) = cur {
        let c = skip_any_linkage_or_export(ast, c);
        match ast.decls.get(c).kind() {
            DeclKind::Namespace => return Some(c),
            DeclKind::TranslationUnit => return None,
            _ => cur = ast.decls.lexical_ctx(c),
        }
    }
    None
}

fn enclosing_semantic_namespace(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut cur = ast.decls.get(d).ctx();
    while let Some(c) = cur {
        let c = skip_any_linkage_or_export(ast, c);
        match ast.decls.get(c).kind() {
            DeclKind::Namespace => return Some(c),
            DeclKind::TranslationUnit => return None,
            _ => cur = ast.decls.get(c).ctx(),
        }
    }
    None
}

fn ns_is_same_or_nested_under(ast: &Ast, ns: DeclId, ancestor: DeclId) -> bool {
    let ancestor = ast.primary_context(ancestor);
    let mut cur = Some(ast.primary_context(ns));
    for _ in 0..32 {
        let Some(c) = cur else {
            break;
        };
        let c = skip_any_linkage_or_export(ast, c);
        if ast.decls.get(c).kind() != DeclKind::Namespace {
            break;
        }
        let primary = ast.primary_context(c);
        if primary == ancestor {
            return true;
        }
        cur = ast.decls.get(primary).ctx();
    }
    false
}

#[cfg(test)]
mod tests {
    use kiln_ast::ns_lookup::NsCounterfactual;
    use kiln_ast::written_refs::RefRole;

    use super::*;
    use crate::front_end::{FrontEndOptions, run_front_end};

    #[test]
    fn retained_use_check_memoizes_per_selection_without_aliasing() {
        let source = "\
namespace legacy_a::detail { int moved(); }
int legacy_a::detail::moved() { return 1; }
namespace legacy_a::detail { int kept() { return legacy_a::detail::moved(); } }
namespace legacy_a::detail { int solo(); }
int legacy_a::detail::solo() { return 2; }
namespace legacy_b::detail { int b0(); }
int legacy_b::detail::b0() { return 3; }
namespace legacy_b::detail { int b1() { return 4; } }
";
        let dir = std::env::temp_dir().join(format!("kiln-wp4653-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("memo.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            record_lookups: true,
            ..Default::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let acme = ast.symbols().intern("acme");
            let find_redecl = |needle: &str| -> WrittenRefId {
                let off = source.find(needle).unwrap() + needle.rfind("::").unwrap() + 2;
                let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
                ast.written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id)
                    })
                    .unwrap()
            };
            let detail_openings: Vec<DeclId> = ast
                .namespace_defs()
                .filter(|n| {
                    ast.decls
                        .get(n.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "detail")
                })
                .map(|n| n.decl)
                .collect();
            let a_moved = find_redecl("legacy_a::detail::moved");
            let a_solo = find_redecl("legacy_a::detail::solo");
            let b0 = find_redecl("legacy_b::detail::b0");

            // Selection 1 (legacy_a opening 0): refuses because kept() calls legacy_a::detail::moved().
            for _ in 0..20 {
                assert_eq!(
                    respell_out_of_line_in_place(&session, a_moved, &[detail_openings[0]], acme),
                    Err(RequalReason::QualifierUnstable)
                );
            }
            assert_eq!(session.retained_use_scans.get(), 1);

            // Selection 2 (legacy_a opening 2, distinct selection on same old_root): certifies!
            for _ in 0..20 {
                assert!(
                    respell_out_of_line_in_place(&session, a_solo, &[detail_openings[2]], acme)
                        .is_ok()
                );
            }
            assert_eq!(session.retained_use_scans.get(), 2);

            // Selection 3 (legacy_b opening 0, distinct old_root): certifies!
            for _ in 0..20 {
                assert!(
                    respell_out_of_line_in_place(&session, b0, &[detail_openings[3]], acme).is_ok()
                );
            }
            assert_eq!(session.retained_use_scans.get(), 3);
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }

    /// The in-place queries of one plan build one split session where the new
    /// root reopens a namespace, and none where it is new (WP-6068).
    #[test]
    fn a_reopened_root_builds_one_split_session_per_plan() {
        let source = "\
namespace acme { int k1(); }
namespace legacy { int k0(); int k1(); int k2(); }
int legacy::k0() { return 0; }
int legacy::k1() { return 1; }
int legacy::k2() { return 2; }
";
        let dir = std::env::temp_dir().join(format!("kiln-wp6068-memo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("reopened.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            record_lookups: true,
            ..Default::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let legacy = ast.symbols().intern("legacy");
            let openings: Vec<DeclId> = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .map(|n| n.decl)
                .collect();
            let rows: Vec<WrittenRefId> = ast
                .written_refs
                .iter()
                .filter_map(|(id, r)| (r.role == RefRole::Redecl).then_some(id))
                .collect();
            assert_eq!(rows.len(), 3);
            for (root, k1, builds) in [("fresh", true, 0), ("acme", false, 1), ("fresh", true, 1)] {
                let root = ast.symbols().intern(root);
                for _ in 0..2 {
                    let answers: Vec<_> = rows
                        .iter()
                        .map(|&row| respell_out_of_line_in_place(&session, row, &openings, root))
                        .map(|answer| answer.is_ok())
                        .collect();
                    assert_eq!(answers, [true, k1, true]);
                }
                assert_eq!(session.reopened_root_builds.get(), builds);
            }
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }

    #[test]
    fn using_decl_check_memoizes_per_selection() {
        let source = "\
namespace legacy::detail { int f(int) { return 1; } }
namespace legacy::detail { int f(long); int anchor(); }
int legacy::detail::f(long) { return 0; }
int legacy::detail::anchor() { return 0; }
using legacy::detail::f;
";
        let dir = std::env::temp_dir().join(format!("kiln-wp4781-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("memo.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            record_lookups: true,
            ..Default::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let acme = ast.symbols().intern("acme");
            let off = source.rfind("legacy::detail::anchor").unwrap()
                + "legacy::detail::anchor".rfind("::").unwrap()
                + 2;
            let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
            let anchor = ast
                .written_refs
                .iter()
                .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
                .unwrap();
            let detail_openings: Vec<DeclId> = ast
                .namespace_defs()
                .filter(|n| {
                    ast.decls
                        .get(n.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "detail")
                })
                .map(|n| n.decl)
                .collect();
            for _ in 0..20 {
                assert_eq!(
                    respell_out_of_line_in_place(&session, anchor, &[detail_openings[1]], acme),
                    Err(RequalReason::QualifierUnstable)
                );
            }
            assert_eq!(session.retained_use_scans.get(), 1);
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }

    #[test]
    fn selected_side_use_check_memoizes_per_selection() {
        let source = "\
namespace legacy_s::detail { int kept_helper(int x) { return x; } }
namespace legacy_s::detail { int bad_sel() { return kept_helper(1); } int a1(); }
int legacy_s::detail::a1() { return 0; }
namespace legacy_s::detail { int ok_sel(); }
int legacy_s::detail::ok_sel() { return 2; }
";
        let dir = std::env::temp_dir().join(format!("kiln-wp4780-sel-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sel_memo.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            record_lookups: true,
            ..Default::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let acme = ast.symbols().intern("acme");
            let find_redecl = |needle: &str| -> WrittenRefId {
                let off = source.find(needle).unwrap() + needle.rfind("::").unwrap() + 2;
                let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
                ast.written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id)
                    })
                    .unwrap()
            };
            let detail_openings: Vec<DeclId> = ast
                .namespace_defs()
                .filter(|n| {
                    ast.decls
                        .get(n.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "detail")
                })
                .map(|n| n.decl)
                .collect();
            let a1 = find_redecl("legacy_s::detail::a1");
            let ok_sel = find_redecl("legacy_s::detail::ok_sel");
            for _ in 0..20 {
                assert_eq!(
                    respell_out_of_line_in_place(&session, a1, &[detail_openings[1]], acme),
                    Err(RequalReason::QualifierUnstable)
                );
            }
            assert_eq!(session.retained_use_scans.get(), 1);
            for _ in 0..20 {
                assert!(
                    respell_out_of_line_in_place(&session, ok_sel, &[detail_openings[2]], acme)
                        .is_ok()
                );
            }
            assert_eq!(session.retained_use_scans.get(), 2);
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }

    /// WP-4780: `parse_non_template_name_text` must fail closed to
    /// `NameProbe::Unknown` for `operator` followed by comments or macro
    /// identifiers (`operator /*c*/ ==`, `operator EQ`) while keeping genuine
    /// `conversion-function-id`s (`operator int`, `operator const S&`, etc.)
    /// as `NameProbe::NonAdl`.
    #[test]
    fn parse_written_name_text_rejects_comments_and_macro_operators_as_unknown() {
        let source = "\
#define EQ ==
namespace ns { struct S { int v; }; }
struct Host {
  int v;
  operator int() const { return v; }
  operator const ns::S&() const;
};
template<class T> struct Box { operator T() const; };
";
        let dir = std::env::temp_dir().join(format!("kiln-wp4780-op-parse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("op_parse.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let mut cache = None;
            // Fail-closed Unknown on comments, unknown macro names, and malformed spellings.
            for bad in [
                "operator /*c*/ ==",
                "operator //c\n==",
                "operator EQ",
                "operator const",
                "operator const*",
                "operator int +",
                "operator int()",
                "operator int[4]",
                "operator UnknownMacro&",
            ] {
                assert_eq!(
                    parse_written_name_text(ast, &mut cache, bad),
                    NameProbe::Unknown,
                    "expected Unknown for `{bad}`"
                );
            }
            // Genuine conversion-function-ids stay NonAdl.
            for conv in [
                "operator int",
                "operator bool",
                "operator unsigned long long",
                "operator const int*",
                "operator const Host&",
                "operator const ns::S&",
                "operator ns::S&&",
                "operator int Host::*",
                "operator T",
                "operator typename T::type",
                "~Host",
            ] {
                assert_eq!(
                    parse_written_name_text(ast, &mut cache, conv),
                    NameProbe::NonAdl,
                    "expected NonAdl for `{conv}`"
                );
            }
            // Operators and literal operators still resolve to Known.
            assert_eq!(
                parse_written_name_text(ast, &mut cache, "operator =="),
                NameProbe::Known(vec![DeclName::operator(OverloadedOperator::EqualEqual)])
            );
            assert_eq!(
                parse_written_name_text(ast, &mut cache, "operator<=>"),
                NameProbe::Known(vec![DeclName::operator(OverloadedOperator::Spaceship)])
            );
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }

    /// WP-4811: fail-closed unit control for the unconsumed-NNS fallback in
    /// `RetainedUseChecker::check_all_written_refs`. Source-level C++26
    /// reflection operands (`^^legacy::detail::anchor` and the reflection
    /// operand `^^legacy::detail::sub` inside `[: ^^legacy::detail::sub :]::x`)
    /// leave the `detail` `RefRole::Nns` row unconsumed, as `detail` itself
    /// is in `[: ^^legacy::detail :]::x`, and are covered in
    /// `ns_requal_in_place::wp4800`;
    /// this unit test directly injects an unconsumed non-moved `RefRole::Nns`
    /// row targeting `legacy::detail` onto a certifying C++20 TU and verifies
    /// that in-place admission flips from `Ok` to
    /// `Err(RequalReason::QualifierUnstable)` at both `-fclang-compat=19` and
    /// `22`.
    #[test]
    fn wp4811_unconsumed_namespace_nns_row_refuses_moved_using() {
        use std::sync::Arc;

        use kiln_ast::written_refs::{RefLookup, RefQualifier, RefRole, WrittenRef};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
        use kiln_pp::{PpOptions, Preprocessor};
        use kiln_sema::target::{Arch, Target};
        use kiln_source::symbol::Interner;
        use kiln_source::{SourceManager, Span};

        let source = "\
namespace other_ns { int helper(long) { return 0; } }
int helper(int) { return 1; }
namespace legacy::detail { int keep(); }
namespace legacy::detail { using other_ns::helper; int anchor(); }
int legacy::detail::anchor() { return helper(42L); }
";
        let forms = [
            MemberDeclaratorForm::Unrooted,
            MemberDeclaratorForm::ParenthesizedRooted,
            MemberDeclaratorForm::TrailingReturn,
        ];
        for compat in [19u32, 22u32] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("unconsumed_nns.cpp", source.to_owned()).unwrap();
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let opts = ParseOptions {
                std: Std::Cxx20,
                clang_compat: compat,
                written_refs: true,
                decl_extents: true,
                ..ParseOptions::default()
            };
            let mut ppo = PpOptions::new(opts.std);
            ppo.pp_record = true;
            let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
            pp.enter_main_file(file);
            let (mut tu, pp) = parse_preprocessed(
                pp,
                Arc::clone(&interner),
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            assert!(sink.take().is_empty(), "compat {compat}: unexpected diagnostics");

            let acme = tu.ast.symbols().intern("acme");
            let detail_sym = tu.ast.symbols().intern("detail");
            let openings: Vec<DeclId> = tu
                .ast
                .namespace_defs()
                .filter(|n| tu.ast.decls.get(n.decl).name().as_ident() == Some(detail_sym))
                .map(|n| n.decl)
                .collect();
            let (chosen, detail_primary) = (openings[1], tu.ast.primary_context(openings[0]));
            let off = source.rfind("legacy::detail::anchor").unwrap() + "legacy::detail::".len();
            let anchor_loc = sm.loc(file, u32::try_from(off).unwrap());
            let anchor = tu
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Redecl && r.range.lo == anchor_loc).then_some(id)
                })
                .unwrap();
            let pp_rec = pp.record().unwrap();

            let check = |ast: &Ast, expect_ok: bool| {
                let s = RequalSession::new(ast, &sm, pp_rec, &NsCounterfactual::NONE);
                let exp = if expect_ok {
                    Ok(vec![acme, detail_sym])
                } else {
                    Err(RequalReason::QualifierUnstable)
                };
                assert_eq!(respell_out_of_line_in_place(&s, anchor, &[chosen], acme), exp);
                for form in forms {
                    let res =
                        respell_namespace_declarator_in_place(&s, anchor, &[chosen], acme, form);
                    assert_eq!(res.is_ok(), expect_ok, "compat {compat} {form:?}: {res:?}");
                    if !expect_ok {
                        assert_eq!(res, Err(RequalReason::QualifierUnstable));
                    }
                }
            };
            // Control: before injecting an unconsumed namespace NNS row, the TU certifies.
            check(&tu.ast, true);

            // Inject an unconsumed non-moved `RefRole::Nns` row naming `legacy::detail`.
            let end_loc = sm.loc(file, u32::try_from(source.len().saturating_sub(1)).unwrap());
            let row = WrittenRef {
                range: Span::new(end_loc, end_loc),
                entity: Some(detail_primary),
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Nns,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::None,
            };
            tu.ast.written_refs.push(row).expect("push unconsumed NNS row");
            check(&tu.ast, false);
        }
    }
}
