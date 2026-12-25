//! Closed-world instantiation verdicts for written operators (spec/ast.md §18.20).

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use super::super::{REF_INEXACT, RefRole, SPEC_DEAD, WrittenRefId, WrittenRefs};
use super::{SelectionCoverageIndex, lift_parm};
use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::DeclId;
use crate::templates::SpecKind;

/// The canonical source pattern and the verdict for this translation unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstantiationVerdict {
    /// The first declaration of the written template or member pattern.
    pub pattern: Option<DeclId>,
    /// What the finished unit can establish about that pattern.
    pub status: InstantiationStatus,
}

/// Whether a written operator belongs to a pattern used in this unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstantiationStatus {
    /// A complete local observer found neither work nor a concrete witness.
    NeverInstantiated,
    /// There is a concrete AST or selection witness for this pattern.
    Instantiated {
        /// The site or a proved twin has a selection row.
        resolved: bool,
        /// An instantiated definition explicitly discarded this written site.
        discarded: bool,
    },
    /// A negative verdict cannot be established.
    Unknown(InstantiationUnknown),
}

/// A missing condition for an instantiation verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstantiationUnknown {
    /// The operator or its written owner is outside the supported scope.
    UnsupportedOwner,
    /// The unit did not record the required evidence.
    RecordingOff,
    /// Semantic work did not finish successfully.
    OpenUnit,
    /// The pattern depends on a carried prefix, or the run used modules,
    /// produced a prefix or header unit, recorded an image, or produced
    /// or consumed carried constants.
    Artifact,
    /// A parsed extern template declaration can suppress work for this pattern.
    ExternDeclaration,
    /// Some evidence lacks complete provenance or coverage.
    IncompleteEvidence,
    /// Work was observed but it left no positive witness for this pattern.
    SubstitutionSeen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    Open,
    Gap(InstantiationUnknown),
    Sealed,
}

/// Frontend facts for this unit only. Kept out of both artifact encodings.
#[derive(Clone, Debug, Default)]
pub(in crate::written_refs) struct InstantiationRecord {
    state: State,
    /// Last declaration already present when continuation recording began.
    prefix_decls: usize,
    touched: FxHashSet<DeclId>,
    externs: FxHashSet<DeclId>,
    discards: FxHashMap<DeclId, Vec<Span>>,
}

impl InstantiationRecord {
    pub(in crate::written_refs) fn carried() -> Self {
        Self { state: State::Gap(InstantiationUnknown::Artifact), ..Self::default() }
    }
}

/// Query index built from the record and normalized against the final AST.
#[derive(Clone, Debug, Default)]
pub(super) struct InstantiationIndex {
    keyed_sites: FxHashSet<WrittenRefId>,
}

impl WrittenRefs {
    /// Starts recording before parsing an ordinary translation unit.
    pub fn begin_instantiation_record(&mut self) {
        if self.subst_keys_on() && self.instantiation.state == State::Off {
            self.instantiation.state = State::Open;
        }
    }

    /// A prefix or module observer does not carry the instantiation record.
    pub fn note_instantiation_artifact(&mut self) {
        self.instantiation.state = State::Gap(InstantiationUnknown::Artifact);
    }

    /// Marks that the current observer cannot establish closed-world absence.
    pub fn note_instantiation_gap(&mut self) {
        if self.instantiation.state == State::Open {
            self.instantiation.state = State::Gap(InstantiationUnknown::IncompleteEvidence);
        }
    }

    /// Records an accepted frame or a committed semantic cache fill.
    pub fn note_instantiation_touch(&mut self, entity: DeclId, template: DeclId) {
        if self.instantiation.state == State::Open && !self.in_quiet_window() {
            self.instantiation.touched.extend([entity, template]);
        }
    }

    /// Records the resolved subject of a parsed `extern template`.
    pub fn note_instantiation_extern(&mut self, target: DeclId) {
        if self.instantiation.state == State::Open {
            self.instantiation.externs.insert(target);
        }
    }

    /// Records concrete discarded branch spans from a function definition.
    pub fn note_instantiation_discards(
        &mut self,
        pattern: DeclId,
        branches: &[(Loc, Loc)],
        sm: &kiln_source::SourceManager,
    ) {
        if self.instantiation.state != State::Open || self.in_quiet_window() {
            return;
        }
        let mut valid = branches
            .iter()
            .copied()
            .filter(|&(lo, hi)| {
                lo.is_file()
                    && hi.is_file()
                    && lo <= hi
                    && sm.entry_bounds(lo).is_some_and(|bounds| sm.entry_bounds(hi) == Some(bounds))
            })
            .map(|(lo, hi)| Span::new(lo, hi))
            .peekable();
        if valid.peek().is_some() {
            self.instantiation.discards.entry(pattern).or_default().extend(valid);
        }
    }

    // The chain includes canonical first declarations, enclosing patterns
    // and primary templates. A suffix definition alone cannot establish
    // that no work was performed for an earlier declaration in the prefix.
    fn observes_chain(&self, chain: &[DeclId]) -> bool {
        chain.iter().all(|d| d.index() as usize > self.instantiation.prefix_decls)
    }

    /// The independent instantiation verdict for one written operator.
    #[must_use]
    pub fn instantiation_verdict(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        site: WrittenRefId,
    ) -> InstantiationVerdict {
        use InstantiationStatus as Status;
        use InstantiationUnknown as Unknown;

        let Some(owner) = self.instantiation_site_owner(ast, site) else {
            return InstantiationVerdict {
                pattern: None,
                status: Status::Unknown(Unknown::UnsupportedOwner),
            };
        };
        let pattern = Some(owner);
        let status = match self.instantiation.state {
            State::Off => Status::Unknown(Unknown::RecordingOff),
            State::Open => Status::Unknown(Unknown::OpenUnit),
            State::Gap(why) => Status::Unknown(why),
            State::Sealed => {
                let chain = pattern_chain(self, ast, owner);
                if self.instantiation.prefix_decls != 0
                    && !chain.as_deref().is_some_and(|ids| self.observes_chain(ids))
                {
                    return InstantiationVerdict {
                        pattern,
                        status: Status::Unknown(Unknown::Artifact),
                    };
                }
                let external = chain.as_ref().is_some_and(|chain| {
                    chain.iter().any(|d| self.instantiation.externs.contains(d))
                });
                let evidence = self.instantiation_site_evidence(ast, ix, site, owner, external);
                if evidence.positive {
                    let range = self.get(site).range;
                    let textual = range.lo.is_file() && range.hi.is_file();
                    Status::Instantiated {
                        resolved: textual && evidence.resolved,
                        discarded: evidence.discarded,
                    }
                } else if external {
                    Status::Unknown(Unknown::ExternDeclaration)
                } else if let Some(chain) = chain {
                    if ix.evidence.verdict_gap(&chain) {
                        Status::Unknown(Unknown::IncompleteEvidence)
                    } else if chain.iter().any(|d| {
                        self.instantiation.touched.contains(d)
                            || ix.evidence.verdict_witness(ast, *d)
                    }) {
                        Status::Unknown(Unknown::SubstitutionSeen)
                    } else {
                        Status::NeverInstantiated
                    }
                } else {
                    Status::Unknown(Unknown::IncompleteEvidence)
                }
            }
        };
        InstantiationVerdict { pattern, status }
    }

    fn instantiation_site_owner(&self, ast: &Ast, site: WrittenRefId) -> Option<DeclId> {
        if site.index() >= self.len() {
            return None;
        }
        let row = self.get(site);
        if row.role != RefRole::Operator || row.flags & REF_INEXACT != 0 {
            return None;
        }
        let mut written = lift_parm(self, ast, row.enclosing?);
        // A requires-expression body is a scope of its written declaration.
        if ast.decls.get(written).kind() == DeclKind::RequiresExprBody {
            written = ast.decls.get(written).ctx()?;
        }
        let pattern = super::entity_of(self, ast, written);
        if ast.decls.get(pattern).kind() == DeclKind::FunctionTemplate {
            let function = ast.template_info(pattern)?.pattern?;
            return (ast.decls.get(function).kind() != DeclKind::CXXDeductionGuide
                && supported_closure_ancestry(ast, function))
            .then_some(pattern);
        }
        let class = ast.decls.get(pattern).ctx()?;
        if ast.decls.get(pattern).kind().is_function()
            && ast.decls.record(class).is_some_and(|r| r.lambda.is_none())
            && (ast.described_template(class).is_some() || ast.partial_spec_info(class).is_some())
            && supported_closure_ancestry(ast, pattern)
        {
            return Some(pattern);
        }
        None
    }

    fn instantiation_site_evidence(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        site: WrittenRefId,
        owner: DeclId,
        external: bool,
    ) -> SiteEvidence {
        let group = self.selection_group(ast, ix, site);
        let sites = || {
            std::iter::once(site)
                .chain(group.as_ref().ok().into_iter().flat_map(|g| g.twins.iter().copied()))
        };
        let has_spec_row = |id| self.specs_of(id).any(|(_, row)| row.flags & SPEC_DEAD == 0);
        let resolved =
            sites().any(|id| ix.instantiation.keyed_sites.contains(&id) || has_spec_row(id));
        // The rows of a repeated class head are the class's: they are no
        // witness for the member.
        let repeated =
            group.as_ref().is_ok_and(|g| g.part.is_some_and(|p| p.span.part.is_enclosing()));
        let range = self.get(site).range;
        let discarded = range.lo.is_file()
            && range.hi.is_file()
            && self.instantiation.discards.get(&owner).is_some_and(|ranges| {
                ranges.iter().any(|span| span.lo <= range.lo && range.hi <= span.hi)
            });
        // Signature matching for an extern can produce rows on its own.
        // A keyed row has no specialization DeclId to distinguish that case.
        let independent_row = resolved
            && !repeated
            && (!external
                || sites().any(|id| {
                    self.specs_of(id).any(|(_, row)| {
                        row.flags & SPEC_DEAD == 0 && is_local_specialization(ast, row.spec)
                    })
                }));
        let positive = discarded || independent_row || ix.evidence.verdict_witness(ast, owner);
        SiteEvidence { resolved, discarded, positive }
    }

    /// Checks that every independent positive witness has a corresponding
    /// touch in the sealed unit. An artifact has no such contract.
    pub fn instantiation_verdict_faults(&self, ast: &Ast, ix: &SelectionCoverageIndex) -> Vec<Loc> {
        if self.instantiation.state != State::Sealed {
            return Vec::new();
        }
        self.iter()
            .filter_map(|(id, row)| {
                let owner = self.instantiation_site_owner(ast, id)?;
                let chain = pattern_chain(self, ast, owner)?;
                if !self.observes_chain(&chain) {
                    return None;
                }
                let external = chain.iter().any(|d| self.instantiation.externs.contains(d));
                let evidence = self.instantiation_site_evidence(ast, ix, id, owner, external);
                (evidence.positive && !chain.iter().any(|d| self.instantiation.touched.contains(d)))
                    .then_some(row.range.lo)
            })
            .collect()
    }
}

/// A closure's written owner can differ from its declaration context. The
/// v1 observer does not attribute rebuilding a closure in these regions
/// to its original call operator. Walk through enclosing closures as well.
fn supported_closure_ancestry(ast: &Ast, mut current: DeclId) -> bool {
    for _ in 0..64 {
        let next = if let Some(owner) = ast.closure_owner(current) {
            let decl = ast.decls.get(owner);
            if matches!(
                decl.kind(),
                DeclKind::VarTemplate
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::TemplateTypeParm
                    | DeclKind::NonTypeTemplateParm
                    | DeclKind::TemplateTemplateParm
            ) || (matches!(decl.kind(), DeclKind::Var | DeclKind::TypeAlias)
                && ast.described_template(owner).is_some())
            {
                return false;
            }
            Some(owner)
        } else {
            ast.decls.get(current).ctx()
        };
        let Some(parent) = next else { return true };
        if parent == current {
            return false;
        }
        current = parent;
    }
    false
}

struct SiteEvidence {
    resolved: bool,
    discarded: bool,
    positive: bool,
}

pub(super) fn is_local_specialization(ast: &Ast, d: DeclId) -> bool {
    ast.spec_info(d)
        .map(|(_, spec)| spec.kind)
        .or_else(|| ast.member_spec_info(d).map(|(_, spec)| spec.kind))
        .is_some_and(|kind| kind != SpecKind::ExplicitInstantiationDeclaration)
}

impl Ast {
    /// Start a fresh observer before parsing any continuation declarations.
    /// The declaration arena is append-only across the prefix boundary.
    pub fn begin_instantiation_continuation(&mut self) {
        self.written_refs.instantiation = InstantiationRecord {
            prefix_decls: self.decls.len(),
            ..InstantiationRecord::default()
        };
        self.written_refs.begin_instantiation_record();
    }

    /// Closes the recorder once all semantic instantiation work is finished.
    pub fn seal_instantiation_record(&mut self, complete: bool) {
        use InstantiationUnknown as Unknown;

        let refs = &self.written_refs;
        if refs.instantiation.state != State::Open {
            return;
        }
        if !complete {
            self.written_refs.instantiation.state = State::Gap(Unknown::OpenUnit);
            return;
        }
        if !refs.is_on()
            || !refs.subst_keys_on()
            || !refs.unrecorded().is_empty()
            || refs.suspended_instantiations() != 0
            || refs.in_quiet_window()
        {
            self.written_refs.note_instantiation_gap();
            return;
        }

        let normalize = |ids: &FxHashSet<DeclId>| {
            let mut patterns = FxHashSet::default();
            for &d in ids {
                patterns.extend(pattern_chain(refs, self, d)?);
            }
            Some(patterns)
        };
        let (Some(touched), Some(externs)) =
            (normalize(&refs.instantiation.touched), normalize(&refs.instantiation.externs))
        else {
            self.written_refs.note_instantiation_gap();
            return;
        };
        let mut discards = FxHashMap::<DeclId, Vec<Span>>::default();
        for (&id, ranges) in &refs.instantiation.discards {
            let written = WrittenRefs::subst_written_decl(self, id);
            discards.entry(super::entity_of(refs, self, written)).or_default().extend(ranges);
        }
        self.written_refs.instantiation = InstantiationRecord {
            state: State::Sealed,
            prefix_decls: refs.instantiation.prefix_decls,
            touched,
            externs,
            discards,
        };
    }
}

impl InstantiationIndex {
    pub(super) fn heap_bytes(&self) -> usize {
        self.keyed_sites.capacity() * size_of::<WrittenRefId>()
    }

    pub(super) fn build(refs: &WrittenRefs) -> Self {
        if refs.instantiation.state != State::Sealed {
            return Self::default();
        }
        let mut result = Self::default();
        for (key, _) in refs.subst_keys() {
            result.keyed_sites.extend(refs.subst_rows(key).iter().map(|row| row.entry));
        }
        result
    }
}

/// Source owners and family fallbacks, for evidence that can block absence.
fn pattern_chain(refs: &WrittenRefs, ast: &Ast, start: DeclId) -> Option<Vec<DeclId>> {
    let mut result = Vec::new();
    let mut current = start;
    let mut selected_partial = None;
    for _ in 0..64 {
        if current.index() as usize > ast.decls.len() {
            return None;
        }
        if current == ast.tu || ast.decls.get(current).kind() == DeclKind::Namespace {
            return (!result.is_empty()).then_some(result);
        }
        let first = ast.first(current);
        let id = super::entity_of(refs, ast, current);
        if !result.contains(&id) {
            result.push(id);
        }
        if Some(first) != selected_partial
            && let Some((_, partial)) = ast.partial_spec_info(first)
        {
            let primary = ast.first(partial.template);
            if !result.contains(&primary) {
                result.push(primary);
            }
        }
        let selected = ast
            .spec_info(current)
            .or_else(|| ast.spec_info(first))
            .map(|(_, info)| ast.first(info.from))
            .filter(|&from| from != first && ast.partial_spec_info(from).is_some());
        selected_partial = selected.or(selected_partial);
        let origin = selected.or_else(|| super::evidence::origin_of(ast, current)).or_else(|| {
            (first != current).then(|| super::evidence::origin_of(ast, first)).flatten()
        });
        // Closures in a constraint can have namespace scope as their DeclCtx
        // while a concept or function template owns the written expression.
        let Some(next) =
            origin.or_else(|| ast.closure_owner(current)).or_else(|| ast.decls.get(current).ctx())
        else {
            return Some(result);
        };
        if next == current {
            return None;
        }
        current = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use crate::DeclHead;
    use crate::decl::FnSpec;
    use crate::ids::QualType;
    use crate::names::DeclName;
    use crate::types::TypeContext;
    use crate::written_refs::{REF_DEPENDENT, RefLookup, RefQualifier, WrittenRef};

    use super::*;

    #[test]
    fn deleted_touch_exposes_the_independent_discard_witness() {
        let sm = SourceManager::new();
        let file = sm.add_virtual("site.cpp", "x == x".into()).unwrap();
        let site = Span::new(sm.loc(file, 2), sm.loc(file, 4));
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let head = DeclHead::new(ast.tu, DeclName::EMPTY, site.lo);
        let mut builder = ast.builder();
        let param = builder.template_type_parm(head, 0, 0, false, false);
        let function =
            builder.function(head, DeclKind::Function, QualType::ERROR, FnSpec::new(), None);
        let params = builder.template_param_list(site.lo, site.lo, site.lo, 0, &[param], None);
        let template = builder.template_decl(DeclKind::FunctionTemplate, function, params, None);

        let refs = &mut ast.written_refs;
        refs.set_on(true);
        refs.set_keys_on(true);
        refs.begin_instantiation_record();
        let id = refs
            .push(WrittenRef {
                range: site,
                entity: None,
                found: None,
                enclosing: Some(function),
                qualifier: RefQualifier::NONE,
                role: RefRole::Operator,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap();
        refs.note_instantiation_touch(template, template);
        refs.note_instantiation_discards(function, &[(sm.loc(file, 0), sm.loc(file, 5))], &sm);
        ast.seal_instantiation_record(true);

        let refs = &ast.written_refs;
        let index = refs.selection_coverage_index(&ast, &sm);
        assert_eq!(
            refs.instantiation_verdict(&ast, &index, id),
            InstantiationVerdict {
                pattern: Some(template),
                status: InstantiationStatus::Instantiated { resolved: false, discarded: true },
            },
        );
        assert!(refs.instantiation_verdict_faults(&ast, &index).is_empty());

        ast.written_refs.instantiation.touched.remove(&template);
        let refs = &ast.written_refs;
        let index = refs.selection_coverage_index(&ast, &sm);
        assert_eq!(refs.instantiation_verdict_faults(&ast, &index), [site.lo]);
    }
}
