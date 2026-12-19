//! Written namespace introductions and positional qualified lookup (WP-5266).

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind};
use kiln_ast::decl_order::tu_position;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError};
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_source::{FileId, Loc, SourceManager};

/// The declaration represented by an introduction row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceIntroductionKind {
    /// An ordinary function declaration, including a written specialization.
    Function,
    /// A function template declaration, represented by its template wrapper.
    FunctionTemplate,
    /// A namespace using-declaration, represented by the declaration itself.
    Using,
}

/// Whether the written declaration can be found by rooted qualified lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceIntroductionVisibility {
    /// Unambiguous positional lookup finds this declaration or its using-shadow.
    Member,
    /// This declaration is written as a friend, even if an earlier declaration
    /// already made the entity visible.
    FriendOnly,
    /// A block-scope function declaration targeting the namespace.
    BlockScope,
    /// The name or a declaration boundary is delivered by a macro.
    MacroSpelled,
    /// Qualified lookup answered without an unambiguous match for this declaration.
    NotVisible,
    /// Exact lookup could not establish the answer at this site.
    Unproven,
    /// An explicit specialization is reached by naming its primary.
    ExplicitSpecialization {
        /// Canonical declaration of the primary function template.
        primary: DeclId,
        /// Whether rooted lookup finds the primary at this declaration's end.
        primary_visible: NamespacePrimaryVisibility,
    },
}

/// Positional lookup of a function template's primary at a specialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespacePrimaryVisibility {
    /// The lookup finds a redeclaration of the primary.
    Visible,
    /// The lookup answered without an unambiguous match for the primary.
    NotVisible,
    /// There is no exact lookup answer at the site.
    Unproven,
}

/// One written introduction or redeclaration in the queried translation unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamespaceIntroduction {
    /// Canonical redeclaration identity. For a using-declaration this is the
    /// using-declaration's identity, with its shadows still distinguishable.
    pub entity: DeclId,
    /// This particular written redeclaration.
    pub decl: DeclId,
    /// The primary namespace the declaration targets.
    pub namespace: DeclId,
    /// The AST name, including operator and literal-operator names.
    pub name: DeclName,
    /// The kind of declaration written here.
    pub kind: NamespaceIntroductionKind,
    /// The file holding the start of the declaration.
    pub file: FileId,
    /// The start of the full written declaration, at the invocation for a
    /// macro-delivered start. The location retains the inclusion instance.
    pub begin: Loc,
    /// The exclusive end of the written declaration. Absent for macro spelling.
    pub end: Option<Loc>,
    /// The exact lookup verdict at the end of the declaration.
    pub visible: NamespaceIntroductionVisibility,
    /// Whether this is the first confirmed member introduction of the entity
    /// in this namespace and translation unit.
    pub first_in_unit: bool,
    /// Kinds found by positional lookup without tag hiding, in declaration-kind
    /// order. Using-shadows contribute the target's kind. Absent if there is
    /// no exact lookup answer at this site.
    pub name_kinds: Option<Vec<DeclKind>>,
}

/// Missing evidence needed to enumerate namespace introductions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceIntroductionsError {
    /// The translation unit did not record declaration extents.
    MissingExtents,
    /// A recorded declaration lacks a source boundary in the unit.
    MissingSource(DeclId),
    /// The positional lookup view could not be initialized.
    Lookup(NsViewError),
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

/// Enumerates written function, function-template and using-declaration rows
/// targeting a named namespace, in translation-unit source order.
///
/// The query's unit is the main translation unit, including textual headers
/// and its PCH prefix. Declarations owned by other module units stay outside
/// the result, while the positional lookup still accounts for their visibility.
///
/// # Errors
/// Declaration extents must be enabled and their source locations available.
pub fn namespace_introductions(
    ast: &Ast,
    sm: &SourceManager,
) -> Result<Vec<NamespaceIntroduction>, NamespaceIntroductionsError> {
    use NamespaceIntroductionVisibility as Visibility;

    if ast.written_refs.ns_layout_declined() {
        return Err(NamespaceIntroductionsError::LayoutNotRecorded);
    }
    if !ast.decl_extents.is_on() {
        return Err(NamespaceIntroductionsError::MissingExtents);
    }
    let lookup = NamespaceLookupAt::new(ast, sm, &NsCounterfactual::NONE)
        .map_err(NamespaceIntroductionsError::Lookup)?;
    let mut paths = HashMap::new();
    let mut rows = Vec::new();
    for (decl, extent) in ast.decl_extents.iter() {
        let node = ast.decls.get(decl);
        let kind = match node.kind() {
            DeclKind::Function if ast.described_template(decl).is_none() => {
                NamespaceIntroductionKind::Function
            }
            DeclKind::FunctionTemplate if node.name().kind() != DeclNameKind::DeductionGuide => {
                NamespaceIntroductionKind::FunctionTemplate
            }
            DeclKind::Using => NamespaceIntroductionKind::Using,
            _ => continue,
        };
        if ast.modules.owner(decl).unit != 0
            || node.has(DeclFlags::IMPLICIT)
            || node.name().is_empty()
        {
            continue;
        }

        let block = ast.is_block_scope_extern(decl);
        if !block && !ast.is_file_context(decl) {
            continue;
        }
        let namespace = ast.enclosing_namespace_by_ctx(decl);
        if namespace == ast.tu || ast.is_anonymous_namespace(namespace) {
            continue;
        }

        let begin = sm.expansion_loc(extent.full.lo);
        let (file, _) =
            sm.offset_of(begin).ok_or(NamespaceIntroductionsError::MissingSource(decl))?;
        let macro_spelled =
            [extent.full.lo, extent.full.hi, extent.name.lo, extent.name.hi, extent.qual]
                .into_iter()
                .any(Loc::is_macro);
        let end = (!macro_spelled).then_some(extent.full.hi);
        if end.is_some_and(|loc| sm.offset_of(loc).is_none()) {
            return Err(NamespaceIntroductionsError::MissingSource(decl));
        }
        let path = paths
            .entry(namespace)
            .or_insert_with(|| lookup.path(NsRef::Real(namespace)).ok().flatten());
        let find = |lookup_kind| {
            lookup
                .lookup(end?, decl, path.as_deref()?, true, node.name(), lookup_kind)
                .ok()
                .flatten()
                .filter(|answer| answer.namespace == Some(NsRef::Real(namespace)))
                .map(|answer| answer.found)
        };

        let all = find(LookupKind::All);
        let visible = if macro_spelled {
            Visibility::MacroSpelled
        } else if block {
            Visibility::BlockScope
        } else if node.misc().friend() != FriendKind::None {
            Visibility::FriendOnly
        } else {
            lookup_visibility(ast, decl, kind, all.as_ref(), || find(LookupKind::Ordinary))
        };
        let name_kinds = all.map(|answer| {
            let mut kinds: Vec<_> =
                answer.entries().iter().map(|entry| ast.decls.get(entry.decl).kind()).collect();
            kinds.sort_unstable_by_key(|kind| *kind as u8);
            kinds.dedup();
            kinds
        });
        rows.push(NamespaceIntroduction {
            entity: ast.first(decl),
            decl,
            namespace,
            name: node.name(),
            kind,
            file,
            begin,
            end,
            visible,
            first_in_unit: false,
            name_kinds,
        });
    }
    rows.sort_by_cached_key(|row| tu_position(sm, row.begin));
    let mut introduced = HashSet::new();
    for row in &mut rows {
        row.first_in_unit =
            row.visible == Visibility::Member && introduced.insert((row.entity, row.namespace));
    }
    Ok(rows)
}

fn lookup_visibility(
    ast: &Ast,
    decl: DeclId,
    kind: NamespaceIntroductionKind,
    all: Option<&NsLookupResult>,
    find_ordinary: impl FnOnce() -> Option<NsLookupResult>,
) -> NamespaceIntroductionVisibility {
    use NamespaceIntroductionVisibility as Visibility;

    let ordinary = (kind != NamespaceIntroductionKind::Using).then(find_ordinary).flatten();
    if let Some((_, spec)) = ast.spec_info(decl)
        && spec.kind == SpecKind::ExplicitSpecialization
        && !ast.decls.get(decl).misc().expl_inst_directive()
    {
        let primary = spec.template;
        let primary_visible = match ordinary.as_ref() {
            Some(NsLookupResult::Found(entries))
                if entries.iter().any(|entry| ast.first(entry.decl) == primary) =>
            {
                NamespacePrimaryVisibility::Visible
            }
            Some(_) => NamespacePrimaryVisibility::NotVisible,
            None => NamespacePrimaryVisibility::Unproven,
        };
        return Visibility::ExplicitSpecialization { primary, primary_visible };
    }

    let found = if kind == NamespaceIntroductionKind::Using { all } else { ordinary.as_ref() };
    match found {
        Some(NsLookupResult::Found(entries))
            if entries.iter().any(|entry| {
                entry.found == decl || ast.shadow_using(entry.found) == Some(decl)
            }) =>
        {
            Visibility::Member
        }
        Some(_) => Visibility::NotVisible,
        None => Visibility::Unproven,
    }
}
