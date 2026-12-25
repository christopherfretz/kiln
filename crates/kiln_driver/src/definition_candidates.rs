//! Definition-time lookup evidence for independently parsed images.

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    FOUND_ADL, FOUND_DEPENDENT_BASE, FOUND_UNRESOLVED_USING, REF_INEXACT, RefLookup, RefRole,
    WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_sema::{DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, decl_identity_key};
use kiln_source::{SourceManager, Span};

/// One definition-time candidate with both its target and its lookup origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionCandidate {
    /// The declaration denoted.
    pub decl: DeclId,
    /// The visible declaration or using-shadow lookup found.
    pub found: DeclId,
    /// How lookup reached the candidate.
    pub how: RefLookup,
    /// The target declaration's parse-independent identity.
    pub decl_key: Box<[u8]>,
    /// The parse-independent identity of the found declaration. A
    /// using-declaration for a member of its own namespace, or of an
    /// inline namespace of it, is transparent here: the key is that of the
    /// member (WP-6524).
    pub found_key: Box<[u8]>,
}

/// Ways new candidates can enter the lookup at instantiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenDefinitionLookup {
    /// Argument-dependent lookup can add candidates.
    pub adl: bool,
    /// A dependent base can add candidates.
    pub dependent_base: bool,
    /// A dependent using-declaration can add candidates.
    pub unresolved_using: bool,
}

/// Definition-time lookup evidence for one written expression name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefinitionCandidates {
    /// A qualified function name with a resolved definition-time binding.
    Resolved(DefinitionCandidate),
    /// All candidates are known at definition time. Compare them as a set.
    Closed(Vec<DefinitionCandidate>),
    /// Instantiation can contribute candidates.
    Open(OpenDefinitionLookup),
    /// There is no supported definition-time lookup evidence for the entry.
    None,
}

/// Evidence that could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefinitionCandidatesError {
    /// A recorded candidate has no parse-independent identity under the rule.
    Unkeyable(DeclId),
    /// More than one expression row has the same written range.
    AmbiguousRange,
}

/// Find the expression-name row with exactly this token range in this
/// parse. The range is in kiln token locations.
pub fn definition_candidate_row(
    ast: &Ast,
    range: Span,
) -> Result<Option<WrittenRefId>, DefinitionCandidatesError> {
    let mut rows =
        ast.written_refs.iter().filter(|(_, r)| r.range == range && r.role == RefRole::Expr);
    let id = rows.next().map(|(id, _)| id);
    if rows.next().is_some() {
        return Err(DefinitionCandidatesError::AmbiguousRange);
    }
    Ok(id)
}

/// Read definition-time candidates from an ordinary parse with written
/// references enabled. This query performs no lookup or instantiation.
pub fn definition_candidates(
    ast: &Ast,
    sm: &SourceManager,
    id: WrittenRefId,
    rename: Option<NamespaceRename<'_>>,
) -> Result<DefinitionCandidates, DefinitionCandidatesError> {
    let key =
        |d| decl_identity_key(ast, sm, d, rename).ok_or(DefinitionCandidatesError::Unkeyable(d));
    collect_candidates(ast, id, |decl, found, how| {
        let decl_key = key(decl)?;
        let introduced = introduction(ast, found, |_, _| None);
        let found_key = if decl == introduced { decl_key.clone() } else { key(introduced)? };
        Ok(DefinitionCandidate { decl, found, how, decl_key, found_key })
    })
}

/// Read definition-time candidates from the pre-edit parse, with their
/// identities encoded under a checked selective namespace move.
///
/// # Errors
///
/// Returns `Unkeyable` when a candidate target or lookup origin has no key.
pub fn definition_candidates_after_move(
    movement: &DeclIdentityMove<'_>,
    id: WrittenRefId,
) -> Result<DefinitionCandidates, DeclIdentityMoveError> {
    let ast = movement.ast();
    collect_candidates(ast, id, |decl, found, how| {
        let decl_key = movement.entity_key(decl)?;
        let introduced = introduction(ast, found, |d, ns| movement.namespace_path_for(d, ns));
        let found_key = movement.declaration_key(introduced)?;
        Ok(DefinitionCandidate { decl, found, how, decl_key, found_key })
    })
}

/// What `found` stands for in `found_key`. A using-declaration for a member
/// of the namespace it is in, or of an inline namespace of that one at any
/// depth, adds no route: whether lookup finds the member or its shadow
/// depends only on which was declared before the use. A target that lookup
/// reaches there only through a using-directive is no such member: the
/// using-declaration hides what else the directive brings.
///
/// `path` is the path of a namespace for a member after an edit; without
/// one, namespaces compare as entities. A namespace-wide rename needs no
/// paths: it makes one namespace of two only at its destination, whose own
/// declarations have no key under it.
fn introduction<'a>(
    ast: &'a Ast,
    found: DeclId,
    path: impl Fn(DeclId, DeclId) -> Option<Vec<&'a str>>,
) -> DeclId {
    let mut at = found;
    let mut seen = Vec::new();
    while let Some(using) = ast.shadow_using(at)
        && !seen.contains(&at)
        && let Some(home) = ast.semantic_parent(using).map(|ns| ast.first(ns))
        && matches!(ast.decls.get(home).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
    {
        let member = ast.shadow_named(at).unwrap_or_else(|| ast.strip_shadow(at));
        let home_path = path(using, home);
        let mut ns = ast.semantic_parent(member).map(|ns| ast.first(ns));
        while let Some(n) = ns {
            let own = match (&home_path, path(member, n)) {
                (Some(home), Some(n)) => *home == n,
                _ => home == n,
            };
            if own {
                break;
            }
            let inline = ast.is_inline_namespace(n);
            ns = ast.semantic_parent(n).filter(|_| inline).map(|ns| ast.first(ns));
        }
        if ns.is_none() {
            break;
        }
        seen.push(at);
        at = member;
    }
    at
}

fn collect_candidates<E>(
    ast: &Ast,
    id: WrittenRefId,
    candidate: impl Fn(DeclId, DeclId, RefLookup) -> Result<DefinitionCandidate, E>,
) -> Result<DefinitionCandidates, E> {
    let refs = &ast.written_refs;
    let Some((_, row)) = refs.entry_id_at(id.index()) else {
        return Ok(DefinitionCandidates::None);
    };
    if row.role != RefRole::Expr || row.flags & REF_INEXACT != 0 {
        return Ok(DefinitionCandidates::None);
    }
    if let Some(set) = refs.found_at_definition(id) {
        if !set.is_closed() {
            return Ok(DefinitionCandidates::Open(OpenDefinitionLookup {
                adl: set.flags & FOUND_ADL != 0,
                dependent_base: set.flags & FOUND_DEPENDENT_BASE != 0,
                unresolved_using: set.flags & FOUND_UNRESOLVED_USING != 0,
            }));
        }
        if row.held_by_mangled_type().is_none() || set.is_empty() {
            return Ok(DefinitionCandidates::None);
        }
        let candidates = set
            .decls
            .iter()
            .map(|d| candidate(d.decl, d.found, set.how))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(DefinitionCandidates::Closed(candidates));
    }

    // A singleton qualified, non-template callee resolved at definition
    // has no found set or dependent-call marker. Do not infer a closed
    // set from a resolved unqualified call, where ADL may participate.
    if let Some(entity) = row.entity
        && row.how == RefLookup::Qualified
        && ast.decls.get(entity).kind().is_function()
    {
        return Ok(DefinitionCandidates::Resolved(candidate(
            entity,
            row.found.unwrap_or(entity),
            row.how,
        )?));
    }
    Ok(DefinitionCandidates::None)
}
