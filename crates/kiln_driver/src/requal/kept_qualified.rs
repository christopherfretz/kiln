//! Per-file batch certification for kept qualified written references
//! (`spec/ast.md` §4.3.1, WP-5403).

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{LookupProbeCandidate, NsRef, QualifierStepProbe};
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, RefRole,
    WrittenRefId,
};
use kiln_source::FileId;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::scopes::scope_set;
use super::{
    RequalReason, RequalSession, check_row_spelling, is_elaborated_tag_use,
    is_qualified_selected_route_ref, lookup_kind, member_declarator_class,
    namespace_forward_class_head, namespace_matches_original, object_lookup, respell_admissible,
    written_name,
};

/// Result of certifying one kept qualified written reference in a file via
/// [`RequalSession::check_kept_qualified_refs_in_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptQualifiedRefCheck {
    /// Written reference row inspected.
    pub row: WrittenRefId,
    /// `Ok(())` when the spelling as written still binds to the same entity in
    /// the post-edit session; `Err(refusal)` otherwise.
    pub verdict: Result<(), KeptQualifiedRefRefusal>,
}

/// Why a kept qualified written reference could not be certified as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptQualifiedRefRefusal {
    /// Closed refusal reason from [`respell_admissible`] on
    /// `(row, 0, NsRef::Real(ast.tu), false)` (or, for a kept non-declarative,
    /// non-dependent member/nested-entity row reached through a class, enum,
    /// type-alias, or template-id qualifier step, from its first non-namespace
    /// qualifier step or an unstable nested template argument).
    pub reason: RequalReason,
    /// Post-edit lookup witness when lookup of a qualifier component or
    /// terminal name failed, became ambiguous, or changed target.
    pub witness: Option<KeptQualifiedRefWitness>,
}

/// A candidate returned by post-edit lookup in a [`KeptQualifiedRefWitness`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeptLookupCandidate {
    /// A canonical real or synthesized projected namespace (`NsRef::Real` or
    /// `NsRef::New`).
    Namespace(NsRef),
    /// A canonical non-namespace declaration (or entity) found by lookup.
    Decl(DeclId),
}

/// Post-edit lookup witness explaining why a kept qualified written reference
/// failed certification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptQualifiedRefWitness {
    /// Post-edit lookup of qualifier component `component` (at 0-based index
    /// `component_index` in the written qualifier) was ambiguous, naming every
    /// matched candidate (including real and synthesized namespaces and any
    /// competing non-namespace declarations).
    AmbiguousQualifier {
        /// 0-based index of the failing component in the written qualifier.
        component_index: usize,
        /// Written identifier of the failing qualifier component.
        component: Symbol,
        /// All distinct candidates matched by post-edit lookup.
        candidates: Vec<KeptLookupCandidate>,
    },
    /// Post-edit lookup of qualifier component `component` found no matching
    /// declaration or namespace.
    MissingQualifier {
        /// 0-based index of the failing component in the written qualifier.
        component_index: usize,
        /// Written identifier of the failing qualifier component.
        component: Symbol,
    },
    /// Post-edit lookup of qualifier component `component` resolved
    /// unambiguously, but to a different namespace or a hiding non-namespace
    /// declaration than in the original program.
    ReboundQualifier {
        /// 0-based index of the failing component in the written qualifier.
        component_index: usize,
        /// Written identifier of the failing qualifier component.
        component: Symbol,
        /// Pre-edit candidate denoted by this qualifier component, if known.
        expected: Option<KeptLookupCandidate>,
        /// Post-edit candidate resolved by lookup.
        actual: KeptLookupCandidate,
    },
    /// Every qualifier component resolved to a single namespace, but lookup of
    /// the terminal name in that namespace was ambiguous.
    AmbiguousTerminal {
        /// All distinct candidates matched by post-edit lookup.
        candidates: Vec<KeptLookupCandidate>,
    },
    /// Every qualifier component resolved to a single namespace, but the
    /// terminal name was not found there in the post-edit view.
    MissingTerminal {
        /// Namespace searched for the terminal name.
        namespace: NsRef,
    },
    /// Every qualifier component resolved to a single namespace, but the
    /// terminal lookup found a different candidate set or failed declarative
    /// ownership in the post-edit view.
    ReboundTerminal {
        /// Namespace searched for the terminal name.
        namespace: NsRef,
        /// Post-edit candidates found in `namespace`.
        found: Vec<KeptLookupCandidate>,
    },
    /// A nested template argument inside an intermediate template-id qualifier
    /// step (type or non-type) failed post-edit certification. Names the
    /// failing argument's written reference (or the failing written reference
    /// inside a compound argument expression), not a qualifier component of
    /// the outer row.
    TemplateArgument {
        /// Written reference row of the nested template argument that refused.
        argument_row: WrittenRefId,
    },
}

pub(super) fn check_kept_qualified_refs_in_file(
    session: &RequalSession<'_, '_>,
    file: FileId,
) -> Vec<KeptQualifiedRefCheck> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let mut file_rows: Vec<(u32, WrittenRefId)> = Vec::new();
    let mut qualified_rows: Vec<WrittenRefId> = Vec::new();
    for (id, row) in refs.iter() {
        let exp = session.sm.expansion_loc(row.range.lo);
        let Some((f, off)) = session.sm.offset_of(exp) else {
            continue;
        };
        if f != file {
            continue;
        }
        file_rows.push((off, id));
        if row.qualifier.link() != QualLink::None {
            qualified_rows.push(id);
        }
    }
    file_rows.sort_unstable_by_key(|&(off, id)| (off, id.index()));

    let (mut results, with) = object_lookup::both(session, || {
        let mut memo: FxHashMap<WrittenRefId, Result<(), KeptQualifiedRefRefusal>> =
            FxHashMap::default();
        let mut visiting: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut results = Vec::with_capacity(qualified_rows.len());
        for &id in &qualified_rows {
            let verdict = check_kept_row(session, file, id, &file_rows, &mut memo, &mut visiting);
            results.push(KeptQualifiedRefCheck { row: id, verdict });
        }
        results
    });
    for (result, with) in results.iter_mut().zip(with.into_iter().flatten()) {
        if result.verdict.is_ok() {
            *result = with;
        }
    }
    results
}

fn check_kept_row(
    session: &RequalSession<'_, '_>,
    file: FileId,
    id: WrittenRefId,
    file_rows: &[(u32, WrittenRefId)],
    memo: &mut FxHashMap<WrittenRefId, Result<(), KeptQualifiedRefRefusal>>,
    visiting: &mut FxHashSet<WrittenRefId>,
) -> Result<(), KeptQualifiedRefRefusal> {
    if let Some(cached) = memo.get(&id) {
        return cached.clone();
    }
    if !visiting.insert(id) {
        return Err(KeptQualifiedRefRefusal { reason: RequalReason::NoEvidence, witness: None });
    }
    let verdict = check_kept_row_uncached(session, file, id, file_rows, memo, visiting);
    visiting.remove(&id);
    memo.insert(id, verdict.clone());
    verdict
}

fn check_kept_row_uncached(
    session: &RequalSession<'_, '_>,
    file: FileId,
    id: WrittenRefId,
    file_rows: &[(u32, WrittenRefId)],
    memo: &mut FxHashMap<WrittenRefId, Result<(), KeptQualifiedRefRefusal>>,
    visiting: &mut FxHashSet<WrittenRefId>,
) -> Result<(), KeptQualifiedRefRefusal> {
    let tu = NsRef::Real(session.ast.tu);
    if let Some((step, chain, has_template_step)) = first_non_namespace_step(session, id) {
        let step_row = session.ast.written_refs.get(step);
        let row = session.ast.written_refs.get(id);
        let can_check_nested_args = if has_template_step {
            row.range.lo.is_file()
                && step_row.range.lo.is_file()
                && session.sm.offset_of(step_row.range.lo).is_some_and(|(f, _)| f == file)
                && session.sm.offset_of(row.range.lo).is_some_and(|(f, _)| f == file)
        } else {
            true
        };
        if can_check_nested_args {
            check_kept_step(session, step, memo)?;
            if has_template_step
                && let Some((_, step_lo)) = session.sm.offset_of(step_row.range.lo)
                && let Some((_, row_lo)) = session.sm.offset_of(row.range.lo)
            {
                check_nested_template_arg_refs(
                    session, file, id, &chain, step_lo, row_lo, file_rows, memo, visiting,
                )?;
            }
            return Ok(());
        }
    }
    check_direct_row(session, id, tu, false)
}

fn check_kept_step(
    session: &RequalSession<'_, '_>,
    step: WrittenRefId,
    memo: &mut FxHashMap<WrittenRefId, Result<(), KeptQualifiedRefRefusal>>,
) -> Result<(), KeptQualifiedRefRefusal> {
    if let Some(cached) = memo.get(&step) {
        return cached.clone();
    }
    let tu = NsRef::Real(session.ast.tu);
    let allow_unqualified = session.ast.written_refs.get(step).qualifier.link() == QualLink::None;
    let verdict = check_direct_row(session, step, tu, allow_unqualified);
    memo.insert(step, verdict.clone());
    verdict
}

fn check_direct_row(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    tu: NsRef,
    allow_unqualified_witness: bool,
) -> Result<(), KeptQualifiedRefRefusal> {
    match respell_admissible(session, id, 0, tu, false) {
        Ok(_) => Ok(()),
        Err(reason) => {
            let witness = (reason == RequalReason::QualifierUnstable)
                .then(|| diagnose_qualifier_unstable(session, id, allow_unqualified_witness))
                .flatten();
            Err(KeptQualifiedRefRefusal { reason, witness })
        }
    }
}

/// For a kept non-declarative, non-dependent member/nested-entity written
/// reference reached through a class, enum, type-alias, or template-id
/// qualifier step (e.g. `detail::S::x`, `detail::S::T`, `detail::Col::Red`,
/// `detail::Box<int>::v`, `detail::S::Inner::y`, `S::x`), returns
/// `(first_non_namespace_step, non_namespace_chain, has_template_step)`.
fn first_non_namespace_step(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Option<(WrittenRefId, Vec<WrittenRefId>, bool)> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let row = refs.get(id);
    if refs.declared(id).is_some()
        || refs.tilde(id).is_some()
        || matches!(
            row.role,
            RefRole::Redecl
                | RefRole::SpecTarget
                | RefRole::UsingDirective
                | RefRole::NamespaceAlias
                | RefRole::Operator
                | RefRole::UdSuffix
        )
    {
        return None;
    }
    if row.flags & (REF_UNRESOLVED | REF_INEXACT | REF_DEPENDENT) != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
    {
        return None;
    }
    let terminal_entity = ast.strip_shadow(row.entity?);
    let terminal_owner = ast.semantic_parent(terminal_entity)?;
    if !matches!(
        ast.decls.get(terminal_owner).kind(),
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum
    ) {
        return None;
    }
    let QualLink::Entry(q) = row.qualifier.link() else {
        return None;
    };
    let q_ent = ast.strip_shadow(refs.get(q).entity?);
    if matches!(ast.decls.get(q_ent).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias) {
        return None;
    }

    let mut chain = Vec::new();
    let mut has_template_step = false;
    let mut cur = q;
    loop {
        let cur_row = refs.get(cur);
        if cur_row.flags & (REF_UNRESOLVED | REF_INEXACT | REF_DEPENDENT) != 0
            || cur_row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        {
            return None;
        }
        let cur_ent = ast.strip_shadow(cur_row.entity?);
        let cur_kind = ast.decls.get(cur_ent).kind();
        let is_template = matches!(
            cur_kind,
            DeclKind::ClassTemplate
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::TypeAliasTemplate
        );
        if !is_template
            && !matches!(
                cur_kind,
                DeclKind::CXXRecord | DeclKind::Enum | DeclKind::TypeAlias | DeclKind::Typedef
            )
        {
            return None;
        }
        has_template_step |= is_template;
        chain.push(cur);
        match cur_row.qualifier.link() {
            QualLink::Entry(parent) => {
                if parent.index() >= cur.index() {
                    return None;
                }
                let parent_ent = ast.strip_shadow(refs.get(parent).entity?);
                if matches!(
                    ast.decls.get(parent_ent).kind(),
                    DeclKind::Namespace | DeclKind::NamespaceAlias
                ) {
                    return Some((cur, chain, has_template_step));
                }
                cur = parent;
            }
            QualLink::Global | QualLink::None => return Some((cur, chain, has_template_step)),
            QualLink::Specifier => return None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_nested_template_arg_refs(
    session: &RequalSession<'_, '_>,
    file: FileId,
    terminal_id: WrittenRefId,
    chain: &[WrittenRefId],
    step_lo: u32,
    row_lo: u32,
    file_rows: &[(u32, WrittenRefId)],
    memo: &mut FxHashMap<WrittenRefId, Result<(), KeptQualifiedRefRefusal>>,
    visiting: &mut FxHashSet<WrittenRefId>,
) -> Result<(), KeptQualifiedRefRefusal> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);
    let successors = session.qualifier_successors();
    let start = file_rows.partition_point(|&(off, _)| off < step_lo);
    let end = file_rows.partition_point(|&(off, _)| off < row_lo);
    for &(_, arg_id) in &file_rows[start..end] {
        if arg_id == terminal_id || chain.contains(&arg_id) {
            continue;
        }
        let arg_row = refs.get(arg_id);
        if arg_row.role == RefRole::Nns
            && let Some(succ) = successors[arg_id.index()]
            && let Some((f, succ_off)) =
                session.sm.offset_of(session.sm.expansion_loc(refs.get(succ).range.lo))
            && f == file
            && succ_off >= step_lo
            && succ_off < row_lo
        {
            continue;
        }
        if arg_row.qualifier.link() != QualLink::None {
            if let Err(err) = check_kept_row(session, file, arg_id, file_rows, memo, visiting) {
                return Err(KeptQualifiedRefRefusal {
                    reason: err.reason,
                    witness: Some(KeptQualifiedRefWitness::TemplateArgument {
                        argument_row: arg_id,
                    }),
                });
            }
            continue;
        }
        let is_ns_scoped = arg_row.entity.is_none_or(|e| {
            let target = ast.strip_shadow(e);
            ast.semantic_parent(target).is_some_and(|p| {
                matches!(ast.decls.get(p).kind(), DeclKind::TranslationUnit | DeclKind::Namespace)
            })
        });
        if is_ns_scoped && let Err(reason) = respell_admissible(session, arg_id, 0, tu, false) {
            return Err(KeptQualifiedRefRefusal {
                reason,
                witness: Some(KeptQualifiedRefWitness::TemplateArgument { argument_row: arg_id }),
            });
        }
    }
    Ok(())
}

fn map_candidate(candidate: LookupProbeCandidate) -> KeptLookupCandidate {
    match candidate {
        LookupProbeCandidate::Namespace(ns) => KeptLookupCandidate::Namespace(ns),
        LookupProbeCandidate::Decl(d) => KeptLookupCandidate::Decl(d),
    }
}

fn map_candidates(candidates: &[LookupProbeCandidate]) -> Vec<KeptLookupCandidate> {
    candidates.iter().copied().map(map_candidate).collect()
}

fn expected_qualifier_candidates(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Vec<Option<KeptLookupCandidate>> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let orig_lookup = session.original_lookup().ok();
    let mut out = Vec::new();
    let mut cur = id;
    while let QualLink::Entry(q) = refs.get(cur).qualifier.link() {
        if q.index() >= cur.index() {
            break;
        }
        let candidate = refs.get(q).entity.map(|entity| {
            if let Some(lookup) = orig_lookup
                && let Ok(ns) = lookup.namespace(NsRef::Real(entity))
            {
                KeptLookupCandidate::Namespace(ns)
            } else {
                KeptLookupCandidate::Decl(ast.first(ast.strip_shadow(entity)))
            }
        });
        out.push(candidate);
        cur = q;
    }
    out.reverse();
    out
}

fn diagnose_qualifier_unstable(
    session: &RequalSession<'_, '_>,
    mut id: WrittenRefId,
    allow_unqualified: bool,
) -> Option<KeptQualifiedRefWitness> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);
    if let Some(member_step) = session.namespace_nns_member_step(id)
        && (session.opening_split
            || is_qualified_selected_route_ref(session, member_step, refs.get(member_step))
            || check_row_spelling(session, id, 0, tu, false, true, None).is_ok())
    {
        id = member_step;
    }
    let terminal = session.written_terminal(id);
    let terminal_row = refs.get(terminal);
    if let Ok(Some(class)) = member_declarator_class(session, terminal, terminal_row)
        && id.index() >= class.index()
    {
        id = class;
    }
    let row = refs.get(id);
    let original = written_name(session, id, row).ok()?;
    let unqualified_probe = original.qualifier.is_empty() && !original.rooted;
    if unqualified_probe && !allow_unqualified {
        return None;
    }
    let (mut kind, _) = lookup_kind(ast, id, row, true).ok()?;
    let edited = session.edited_lookup().ok()?;
    if row.role == RefRole::Type
        && (edited.is_elaborated_at(row.range.lo).ok() == Some(true)
            || is_elaborated_tag_use(session, row, &original))
    {
        kind = LookupKind::Elaborated;
    }
    let forward_class = namespace_forward_class_head(ast, id, row);
    let declared_head = matches!(row.role, RefRole::SpecTarget | RefRole::Redecl)
        .then(|| refs.declared(id))
        .flatten()
        .or(forward_class.map(|(decl, _)| decl));
    let first = original.qualifier.first().copied().unwrap_or(original.terminal);
    let leader = (!original.rooted).then_some(first);
    let scopes = scope_set(
        session,
        row,
        declared_head,
        original.written,
        original.rooted,
        &[leader, leader],
    )
    .ok()?;
    let expected_qualifiers = if unqualified_probe {
        vec![row.entity.map(|e| KeptLookupCandidate::Decl(ast.first(ast.strip_shadow(e))))]
    } else {
        expected_qualifier_candidates(session, id)
    };
    let probe_qualifier: &[Symbol] = if unqualified_probe {
        std::slice::from_ref(&original.terminal)
    } else {
        &original.qualifier
    };
    let allow_block = !original.qualifier.is_empty() && !original.rooted;
    let mut fallback_terminal = None;
    for enclosing in scopes.iter() {
        let Ok(probe) = edited.probe_qualified_lookup(
            original.start,
            enclosing,
            probe_qualifier,
            original.rooted,
            original.name,
            kind,
            allow_block,
        ) else {
            continue;
        };
        if let Some(witness) = classify_probe_witness(
            edited,
            &probe,
            &expected_qualifiers,
            unqualified_probe,
            &mut fallback_terminal,
        ) {
            return Some(witness);
        }
    }
    fallback_terminal
}

fn classify_probe_witness(
    edited: &kiln_ast::ns_lookup::NamespaceLookupAt<'_, '_>,
    probe: &kiln_ast::ns_lookup::QualifiedLookupProbe,
    expected_qualifiers: &[Option<KeptLookupCandidate>],
    unqualified_probe: bool,
    fallback_terminal: &mut Option<KeptQualifiedRefWitness>,
) -> Option<KeptQualifiedRefWitness> {
    for (index, &(component, ref step)) in probe.qualifier_steps.iter().enumerate() {
        match step {
            QualifierStepProbe::Ambiguous(candidates) => {
                return Some(KeptQualifiedRefWitness::AmbiguousQualifier {
                    component_index: index,
                    component,
                    candidates: map_candidates(candidates),
                });
            }
            QualifierStepProbe::NotFound => {
                return Some(KeptQualifiedRefWitness::MissingQualifier {
                    component_index: index,
                    component,
                });
            }
            QualifierStepProbe::NotNamespace(decl) => {
                let expected = expected_qualifiers.get(index).copied().flatten();
                if unqualified_probe && expected == Some(KeptLookupCandidate::Decl(*decl)) {
                    continue;
                }
                return Some(KeptQualifiedRefWitness::ReboundQualifier {
                    component_index: index,
                    component,
                    expected,
                    actual: KeptLookupCandidate::Decl(*decl),
                });
            }
            QualifierStepProbe::Resolved(ns) => {
                if let Some(Some(KeptLookupCandidate::Namespace(NsRef::Real(orig_ns)))) =
                    expected_qualifiers.get(index)
                    && !namespace_matches_original(edited, *orig_ns, *ns)
                {
                    return Some(KeptQualifiedRefWitness::ReboundQualifier {
                        component_index: index,
                        component,
                        expected: Some(KeptLookupCandidate::Namespace(NsRef::Real(*orig_ns))),
                        actual: KeptLookupCandidate::Namespace(*ns),
                    });
                }
            }
        }
    }
    if unqualified_probe {
        return None;
    }
    if let Some(term) = &probe.terminal {
        if term.candidates.is_empty() {
            return Some(KeptQualifiedRefWitness::MissingTerminal { namespace: term.namespace });
        }
        if term.ambiguous {
            return Some(KeptQualifiedRefWitness::AmbiguousTerminal {
                candidates: map_candidates(&term.candidates),
            });
        }
        fallback_terminal.get_or_insert_with(|| KeptQualifiedRefWitness::ReboundTerminal {
            namespace: term.namespace,
            found: map_candidates(&term.candidates),
        });
    }
    None
}
