//! Definition-time lookup evidence for independently parsed images.

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    FOUND_ADL, FOUND_DEPENDENT_BASE, FOUND_UNRESOLVED_USING, QualLink, REF_DEPENDENT, REF_INEXACT,
    RefLookup, RefRole, WrittenRef, WrittenRefId,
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
    /// The found declaration's parse-independent identity.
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
    /// There is no definition-time candidate set for the entry, for this
    /// reason.
    Unknown(UnknownCandidates),
}

/// Why an entry has no definition-time candidate set (spec/ast.md §18.12.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownCandidates {
    /// The entry is not an expression name, or its range is inexact.
    NotExpressionName,
    /// The qualifier names a class or another type (`S::f(t)`, `C<int>::f(t)`,
    /// `decltype(x)::f(t)`): class member lookup, not a namespace's overload set.
    ClassQualifier,
    /// The qualifier is dependent (`T::f(t)`, `B<T>::f(t)`): no lookup runs at
    /// the definition.
    DependentQualifier,
    /// The name is not the callee of a dependent call: a dependent name outside
    /// a call (`&N::f<T>`), a resolved unqualified call (argument-dependent
    /// lookup may add to it), or a resolved name that is not a function.
    NotDependentCallee,
    /// Lookup ran at the definition and found no declaration.
    NoCandidates,
    /// The name is dependent and no lookup ran at its definition, such as a
    /// member of an unknown specialization (`t.m(t)`).
    NoDefinitionLookup,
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
        let found_key = if decl == found { decl_key.clone() } else { key(found)? };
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
    collect_candidates(movement.ast(), id, |decl, found, how| {
        let decl_key = movement.entity_key(decl)?;
        let found_key = movement.declaration_key(found)?;
        Ok(DefinitionCandidate { decl, found, how, decl_key, found_key })
    })
}

fn collect_candidates<E>(
    ast: &Ast,
    id: WrittenRefId,
    candidate: impl Fn(DeclId, DeclId, RefLookup) -> Result<DefinitionCandidate, E>,
) -> Result<DefinitionCandidates, E> {
    let unknown = |reason| Ok(DefinitionCandidates::Unknown(reason));
    let refs = &ast.written_refs;
    let Some((_, row)) = refs.entry_id_at(id.index()) else {
        return unknown(UnknownCandidates::NotExpressionName);
    };
    if row.role != RefRole::Expr || row.flags & REF_INEXACT != 0 {
        return unknown(UnknownCandidates::NotExpressionName);
    }
    let set = refs.found_at_definition(id);
    // A class qualifier gives class member lookup, and a dependent one gives
    // none at the definition (§18.12.2). Neither names a namespace's set.
    if qualifier_names_type(ast, row) {
        return unknown(if set.is_none() && row.entity.is_none() {
            UnknownCandidates::DependentQualifier
        } else {
            UnknownCandidates::ClassQualifier
        });
    }
    if let Some(set) = set {
        if !set.is_closed() {
            return Ok(DefinitionCandidates::Open(OpenDefinitionLookup {
                adl: set.flags & FOUND_ADL != 0,
                dependent_base: set.flags & FOUND_DEPENDENT_BASE != 0,
                unresolved_using: set.flags & FOUND_UNRESOLVED_USING != 0,
            }));
        }
        if row.held_by_mangled_type().is_none() {
            return unknown(UnknownCandidates::NotDependentCallee);
        }
        if set.is_empty() {
            return unknown(UnknownCandidates::NoCandidates);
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
    unknown(if row.flags & REF_DEPENDENT != 0 && row.entity.is_none() {
        UnknownCandidates::NoDefinitionLookup
    } else {
        UnknownCandidates::NotDependentCallee
    })
}

/// Whether the name's qualifier, the component to its left, is a type
/// rather than a namespace, a namespace alias or `::`: a class, a
/// dependent type, a `decltype` or splice specifier, or a component with
/// no recorded entity. A splice specifier is counted whatever it names
/// (fail closed: its scope has no entry to read).
fn qualifier_names_type(ast: &Ast, row: &WrittenRef) -> bool {
    match row.qualifier.link() {
        QualLink::None | QualLink::Global => false,
        QualLink::Specifier => true,
        QualLink::Entry(q) => !ast.written_refs.get(q).entity.is_some_and(|d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
        }),
    }
}
