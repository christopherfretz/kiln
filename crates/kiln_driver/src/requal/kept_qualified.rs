//! Per-file batch certification for kept qualified written references
//! (`spec/ast.md` §4.3.1, WP-5403).

use kiln_ast::DeclId;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{LookupProbeCandidate, NsRef, QualifierStepProbe};
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_source::FileId;
use kiln_source::symbol::Symbol;

use super::scopes::scope_set;
use super::{
    RequalReason, RequalSession, check_row_spelling, is_elaborated_tag_use,
    is_qualified_selected_route_ref, lookup_kind, member_declarator_class,
    namespace_forward_class_head, namespace_matches_original, respell_admissible, written_name,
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
    /// Closed refusal reason matching [`respell_admissible`] on
    /// `(row, 0, NsRef::Real(ast.tu), false)`.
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
}

pub(super) fn check_kept_qualified_refs_in_file(
    session: &RequalSession<'_, '_>,
    file: FileId,
) -> Vec<KeptQualifiedRefCheck> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let tu = NsRef::Real(ast.tu);
    let mut results = Vec::new();
    for (id, row) in refs.iter() {
        if row.qualifier.link() == QualLink::None {
            continue;
        }
        let exp = session.sm.expansion_loc(row.range.lo);
        if session.sm.offset_of(exp).is_none_or(|(f, _)| f != file) {
            continue;
        }
        let verdict = match respell_admissible(session, id, 0, tu, false) {
            Ok(_) => Ok(()),
            Err(reason) => {
                let witness = (reason == RequalReason::QualifierUnstable)
                    .then(|| diagnose_qualifier_unstable(session, id))
                    .flatten();
                Err(KeptQualifiedRefRefusal { reason, witness })
            }
        };
        results.push(KeptQualifiedRefCheck { row: id, verdict });
    }
    results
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
    if original.qualifier.is_empty() && !original.rooted {
        return None;
    }
    let (mut kind, _) = lookup_kind(ast, id, row, true).ok()?;
    let edited = session.edited_lookup().ok()?;
    if row.role == RefRole::Type
        && (edited.is_elaborated_at(row.range.lo).ok() == Some(true)
            || is_elaborated_tag_use(session, row, &original))
    {
        kind = LookupKind::Tag;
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
    let expected_qualifiers = expected_qualifier_candidates(session, id);
    let allow_block = !original.qualifier.is_empty() && !original.rooted;
    let mut fallback_terminal = None;
    for enclosing in scopes.iter() {
        let Ok(probe) = edited.probe_qualified_lookup(
            original.start,
            enclosing,
            &original.qualifier,
            original.rooted,
            original.name,
            kind,
            allow_block,
        ) else {
            continue;
        };
        if let Some(witness) =
            classify_probe_witness(edited, &probe, &expected_qualifiers, &mut fallback_terminal)
        {
            return Some(witness);
        }
    }
    fallback_terminal
}

fn classify_probe_witness(
    edited: &kiln_ast::ns_lookup::NamespaceLookupAt<'_, '_>,
    probe: &kiln_ast::ns_lookup::QualifiedLookupProbe,
    expected_qualifiers: &[Option<KeptLookupCandidate>],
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
                return Some(KeptQualifiedRefWitness::ReboundQualifier {
                    component_index: index,
                    component,
                    expected: expected_qualifiers.get(index).copied().flatten(),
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
