//! Stage 4 of the written-reference table (spec/ast.md §18.9, WP-1933):
//! per-specialization entries for the dependent names a template
//! instantiation resolves. The substituter calls these where it rebuilds
//! a dependent name; the pattern's entry is found from the pattern node
//! (`WrittenRefs::pattern_entry`), which the parse-time recording sites
//! remember only while recording is on, so with the switch off every site
//! is one branch on an empty map.

use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_ast::types::{Nns, TypeFlags};
use kiln_ast::written_refs::{
    AdlSet, PatternNode, PendingSpec, QualLink, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED,
    RefLookup, RefRole, RouteSetId, SPEC_BUILTIN, ScopeRef, SpecMiss, SpecMissFrame, SpecRef,
    SpecRefId, SpecUnkeyedKind, SubstKeyId, SubstKind, SubstOutcome, SubstRef, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, NnsId, QualType};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use crate::Sema;
use crate::templ::stack::{FrameKind, InstFrame};
use crate::templ::written::WrittenKey;
use crate::written_keys::{
    DeducedRecord, RowKeys, attempt_rows_cover, deduction_key_covers_occurrence,
};
use crate::written_refs::Target;

/// What [`Sema::push_written_spec_with`] recorded: the per-specialization
/// row and the key scope's buffered row (scope, index), either or both.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WrittenPush {
    pub(crate) spec: Option<SpecRefId>,
    pub(crate) key: Option<(ScopeRef, u32)>,
}

#[derive(Clone, Copy, Debug)]
enum WrittenSpecContext {
    Rows(DeclId, Option<SpecUnkeyedKind>),
    GuideMiss(DeclId),
}

/// Snapshot of an active attempt's bound/recorded/charged lookup counters taken
/// before substituting a carried occurrence so still-dependent carries fail
/// closed by construction whenever any lookup bound without recording a concrete
/// row (WP-4670 PR 5 F7, WP-4761 F8).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CarryLookupMark {
    attempt_len: usize,
    node_id: u32,
    bound: u32,
    recorded: u32,
    charged: u32,
    /// Verifier-only snapshot of effective concrete rows from the row store
    /// (`attempt_store_concrete_rows - verifier_surplus_rows`), independent of
    /// `recorded_lookups` and `charged_lookups` (WP-4761 F1).
    store_recorded: u32,
}

/// A written deduction's provisional lookup evidence. A failed attempt
/// retains the reached occurrences and charges the key that used it.
#[derive(Debug)]
pub(crate) struct WrittenLookupAttempt {
    owner: DeclId,
    depth: usize,
    pub(crate) occurrences: Vec<WrittenRefId>,
    /// Verifier-only record of occurrences covered by nested keys and removed
    /// from `occurrences` (empty unless verification is enabled; WP-4670 PR 5).
    pub(crate) covered: Vec<(SubstKeyId, WrittenRefId)>,
    pub(crate) missed_locs: Vec<Loc>,
    /// Verifier-only record of dependent qualifier entries whose substituted
    /// prefix bound during a still-dependent carry (empty unless verification
    /// is enabled; WP-4670 PR 5 F6).
    pub(crate) carried_bound_quals: Vec<WrittenRefId>,
    /// Count of name lookups that bound in a concrete scope while directly
    /// executing inside this attempt's frames (WP-4670 PR 5 F7).
    bound_lookups: std::cell::Cell<u32>,
    /// Count of actual concrete (non-`SUBST_DEPENDENT`) keyed rows pushed onto
    /// committing key scopes inside this attempt's frames (never inflated by an
    /// unrecorded deficit; WP-4761 F8).
    pub(crate) recorded_lookups: u32,
    /// Unrecorded bound lookups already charged (kept reached) by completed
    /// child nodes inside this attempt (settled only in `finish_carry_node`
    /// after all sibling carries on the node have run; WP-4761 F8).
    pub(crate) charged_lookups: u32,
    /// Verifier-only pre-order counter for `CarryLookupMark::node_id` so
    /// Check 5 distinguishes same-node sibling carries from strictly nested
    /// child carries without consulting `charged_lookups` or `kept_reached`
    /// (WP-4761 F1).
    next_carry_node_id: std::cell::Cell<u32>,
    /// Verifier-only count of concrete non-dependent qualifying keyed rows
    /// committed to `WrittenRefs` during this attempt's dependent frames
    /// (independent of `recorded_lookups` / `charged_lookups`; WP-4761 F1).
    pub(crate) verifier_committed_rows: u32,
    /// Verifier-only clamped surplus concrete rows from completed child nodes
    /// (such as definition-time calls that pushed a row without bumping
    /// `bound_lookups`; WP-4761 F1).
    pub(crate) verifier_surplus_rows: u32,
    /// Verifier-only record of still-dependent carry `(node_id, bound,
    /// recorded)` counts (empty unless verification is enabled; WP-4670 PR 5
    /// F7, WP-4761).
    pub(crate) carried_lookups: Vec<crate::written_keys::CarriedLookupCheck>,
    caller: Option<crate::written_keys::KeyScopeMark>,
    has_child_attempt: bool,
}

/// The only covered substitutions that can finish without a resolution row
/// or a miss. An unresolved recovery row may still exist for a hard error.
#[derive(Clone, Copy, Debug)]
enum SpecExemption {
    FailedSubstitution,
    DiscardedTrial,
    PartialSpecDeductionWithoutKeys,
}

#[derive(Clone, Copy, Debug)]
enum MissingSpecRow {
    Miss(DeclId, SpecMissFrame),
    Exempt(SpecExemption),
}

/// Where a SFINAE frame or a deduction began in the tables of
/// per-specialization and token-less rows and in the check's
/// [`crate::written_keys::KeyScopes::deduced_records`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpecRowsMark {
    pub(crate) specs: u32,
    pub(crate) token_less: u32,
    deduced: u32,
}

/// The specialization key override and its made-by kind, as
/// [`Sema::set_prior_arg_spec_key`] found them.
#[derive(Clone, Copy)]
pub(crate) struct SpecKeySave {
    key: Option<(u32, DeclId)>,
    kind: Option<((u32, DeclId), SpecUnkeyedKind)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AliasGuideScope {
    depth: usize,
    owner: DeclId,
}

#[derive(Debug)]
pub(crate) struct CurrentInstantiationRefs {
    depth: usize,
    class: DeclId,
    entries: std::ops::Range<usize>,
    leading_return: bool,
    next_type: FxHashMap<QualType, usize>,
    /// The link for a type rewritten once, or None once that type repeats.
    relinked_types: FxHashMap<QualType, Option<(Loc, WrittenRefId)>>,
    /// Resolved overload rows waiting for their call's ADL facts.
    calls: FxHashMap<ExprId, WrittenRefId>,
}

impl Sema<'_, '_> {
    /// The specialization the lookups running now resolve names for
    /// (spec/ast.md §18.9.2): the innermost instantiation frame's entity
    /// (an alias template's or a default template argument's frame: the
    /// template), the specialization a function template's signature is
    /// substituted for, the declaration whose constraints are being
    /// satisfied, or `None` outside an instantiation and inside a check
    /// that is not one (default-argument checking).
    pub(crate) fn written_spec_key(&self) -> Option<DeclId> {
        self.written_spec_row().map(|(spec, _)| spec)
    }

    pub(crate) fn written_spec_row(&self) -> Option<(DeclId, Option<SpecUnkeyedKind>)> {
        match self.written_spec_context()? {
            WrittenSpecContext::Rows(spec, kind) => Some((spec, kind)),
            WrittenSpecContext::GuideMiss(_) => None,
        }
    }

    pub(crate) fn with_written_alias_guide<T>(
        &mut self,
        alias: DeclId,
        spec: Option<DeclId>,
        check: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if !self.records_written_refs() {
            return check(self);
        }
        let scope = AliasGuideScope {
            depth: self.inst.stack.frames.len(),
            owner: spec.unwrap_or_else(|| self.written_template_owner(alias).unwrap_or(alias)),
        };
        let previous = self.alias_guide_scope.replace(scope);
        let result = check(self);
        self.alias_guide_scope = previous;
        result
    }

    /// Rebuilding an out-of-line member's type in the current instantiation
    /// works on its definition-time pattern. A separate instantiation started
    /// by the rebuild still records as it does outside this scope.
    pub(crate) fn with_written_current_instantiation_rebuild<T>(
        &mut self,
        class: DeclId,
        entries: std::ops::Range<usize>,
        leading_return: bool,
        rebuild: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if !self.records_written_refs() {
            return rebuild(self);
        }
        let depth = self.inst.stack.len();
        let previous =
            self.key_scopes.current_instantiation_rebuild.replace(CurrentInstantiationRefs {
                depth,
                class,
                entries,
                leading_return,
                next_type: FxHashMap::default(),
                relinked_types: FxHashMap::default(),
                calls: FxHashMap::default(),
            });
        let result = rebuild(self);
        self.key_scopes.current_instantiation_rebuild = previous;
        result
    }

    pub(crate) fn in_written_current_instantiation_rebuild(&self) -> bool {
        self.written_current_instantiation_rebuild().is_some()
    }

    fn written_current_instantiation_rebuild(&self) -> Option<&CurrentInstantiationRefs> {
        self.key_scopes
            .current_instantiation_rebuild
            .as_ref()
            .filter(|scope| scope.depth == self.inst.stack.len())
    }

    /// Find the exact written occurrence of an interned type. The rebuild
    /// walks types in their written order, including types inside expressions.
    /// Its cursor is shared by the nested rebuilds and confined to the
    /// decl-specifiers, so a suffix using the same type cannot supply a row.
    fn ci_type_occurrence(&mut self, ty: QualType) -> Option<(Loc, WrittenRefId)> {
        let scope = self.key_scopes.current_instantiation_rebuild.as_mut()?;
        if scope.depth != self.inst.stack.len() {
            return None;
        }
        let ty = ty.without_quals();
        let next = scope.next_type.entry(ty).or_insert(scope.entries.start);
        let refs = &self.ast.written_refs;
        let matched = refs.iter_range(*next..scope.entries.end).find_map(|(id, _)| {
            let at = refs.name_lo(id);
            (refs.pattern_entry(PatternNode::Type(ty, at)) == Some(id)).then_some((at, id))
        });
        *next = matched.map_or(scope.entries.end, |(_, id)| id.index() + 1);
        matched
    }

    pub(crate) fn note_ci_type(&mut self, ty: QualType, found: &crate::lookup::Found) {
        let &[entity] = found.decls.as_slice() else { return };
        if found.ambiguity.is_none()
            && let Some((at, id)) = self.ci_type_occurrence(ty)
        {
            self.resolve_written_ci_name(
                id,
                Some(PatternNode::Type(ty.without_quals(), at)),
                entity,
                found.found.first().copied(),
                None,
            );
        }
    }

    /// Substitution of the rebuilt dependent type must use the same token
    /// as the written type, even if another declaration used the rebuilt
    /// type before this out-of-line definition.
    pub(crate) fn relink_ci_type(&mut self, original: QualType, rebuilt: QualType) -> bool {
        use std::collections::hash_map::Entry;

        let rebuilt = rebuilt.without_quals();
        if rebuilt == original.without_quals() {
            return false;
        }
        let Some((at, id)) = self.ci_type_occurrence(original) else { return false };
        self.note_written_loc(WrittenKey::Type(rebuilt), at);
        let Some(scope) = self.key_scopes.current_instantiation_rebuild.as_mut() else {
            return true;
        };
        let refs = &mut self.ast.written_refs;
        if scope.leading_return {
            refs.note_pattern_node(PatternNode::Type(rebuilt, at), id);
            return true;
        }
        match scope.relinked_types.entry(rebuilt) {
            Entry::Vacant(link) => {
                link.insert(Some((at, id)));
                refs.note_pattern_node(PatternNode::Type(rebuilt, at), id);
            }
            Entry::Occupied(mut link) => {
                // The leading type's Before scope can locate only its last
                // occurrence of an identical type. Keep the written
                // locations so substitution reports a miss at the
                // definition instead of selecting an earlier declaration.
                if let Some((previous, id)) = link.get_mut().take() {
                    refs.forget_pattern_node(PatternNode::Type(rebuilt, previous), id);
                }
            }
        }
        true
    }

    /// A dependent qualifier has a written location but no type pattern
    /// node. For a template-id, its type key gives the name's location.
    pub(crate) fn note_ci_qualifier(&mut self, key: WrittenKey, found: &crate::lookup::Found) {
        let &[entity] = found.decls.as_slice() else { return };
        if found.ambiguity.is_some() || !self.in_written_current_instantiation_rebuild() {
            return;
        }
        let Some(scope) = self.key_scopes.current_instantiation_rebuild.as_ref() else { return };
        let Some(locs) = self.templ.written_locs.get(&key) else { return };
        let refs = &self.ast.written_refs;
        let id = refs.iter_range(scope.entries.clone()).find_map(|(id, r)| {
            (r.role == RefRole::Nns
                && r.flags & REF_DEPENDENT != 0
                && locs.binary_search(&refs.name_lo(id)).is_ok())
            .then_some(id)
        });
        if let Some(id) = id {
            self.resolve_written_ci_name(id, None, entity, found.found.first().copied(), None);
        }
    }

    /// Whether a name substituted now has its row under a specialization,
    /// not under a key.
    pub(crate) fn rows_go_to_a_specialization(&self) -> bool {
        matches!(self.written_spec_context(), Some(WrittenSpecContext::Rows(_, None)))
    }

    fn written_spec_context(&self) -> Option<WrittenSpecContext> {
        if self.in_written_current_instantiation_rebuild() {
            return None;
        }
        self.written_spec_context_with(self.alias_guide_scope)
    }

    fn written_spec_context_with(
        &self,
        guide: Option<AliasGuideScope>,
    ) -> Option<WrittenSpecContext> {
        use WrittenSpecContext::{GuideMiss, Rows};

        let over = self.ast.written_refs.spec_key();
        let frames = &self.inst.stack.frames;
        for (i, f) in frames.iter().enumerate().rev() {
            if let Some(scope) = guide
                && (i < scope.depth
                    || (self.alias_guide_frame(f)
                        && frames[scope.depth..i].iter().all(|f| self.direct_alias_frame(f))))
            {
                return Some(Rows(scope.owner, self.alias_guide_row_kind(scope.owner)));
            }
            if let Some((depth, s)) = over
                && i < depth as usize
            {
                return Some(Rows(s, self.spec_key_row_kind(depth, s)));
            }
            match f.kind {
                // Parts of the instantiation around them; a
                // requires-expression's requirements are part of what
                // contains the requires-expression (§18.9.2).
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation => {}
                FrameKind::AliasTemplate => {
                    // A dependent expansion can bind a name without
                    // producing an Alias key (WP-4658).
                    return Some(Rows(f.template, Some(SpecUnkeyedKind::Alias)));
                }
                FrameKind::DefaultTemplateArg => {
                    return Some(Rows(f.template, Some(SpecUnkeyedKind::DefaultArg)));
                }
                FrameKind::PriorArgSubstitution => {
                    let (spec, kind) = self.prior_arg_spec_row(f.entity, f.template);
                    return Some(Rows(spec, Some(kind)));
                }
                k if k.is_constraint_substitution() || k.is_satisfaction_check() => {
                    match self.kind_of(f.entity) {
                        DeclKind::RequiresExprBody => {}
                        // A builtin trait's own check (`__is_invocable`).
                        DeclKind::TranslationUnit => return None,
                        _ => {
                            return Some(Rows(
                                self.constraint_spec_key(f.entity),
                                Some(SpecUnkeyedKind::Satisfaction),
                            ));
                        }
                    }
                }
                FrameKind::BuildingDeductionGuides => {
                    if self.kind_of(f.template) == DeclKind::TypeAliasTemplate {
                        let alias = self.written_template_owner(f.template).unwrap_or(f.template);
                        return Some(Rows(alias, self.alias_guide_row_kind(alias)));
                    }
                    return frames[..=i]
                        .iter()
                        .rev()
                        .find_map(|f| self.written_template_owner(f.template))
                        .map(GuideMiss);
                }
                k if k.is_instantiation() => return Some(Rows(f.entity, None)),
                _ => return None,
            }
        }
        guide
            .map(|scope| Rows(scope.owner, self.alias_guide_row_kind(scope.owner)))
            .or_else(|| over.map(|(depth, s)| Rows(s, self.spec_key_row_kind(depth, s))))
    }

    /// The made-by kind of a row an alias template's deduction guides
    /// record under `owner`: `Alias` when `owner` is the alias template
    /// itself (a template-keyed row no key scope makes, §18.14.12), none
    /// for a specialization.
    pub(crate) fn alias_guide_row_kind(&self, owner: DeclId) -> Option<SpecUnkeyedKind> {
        kiln_ast::templates::is_template_kind(self.kind_of(owner)).then_some(SpecUnkeyedKind::Alias)
    }

    /// A cached alias lookup has the same write-time owner it would have
    /// outside the deduction check.
    pub(crate) fn natural_written_spec_owner(&self) -> Option<DeclId> {
        match self.written_spec_context_with(None)? {
            WrittenSpecContext::Rows(spec, _) | WrittenSpecContext::GuideMiss(spec) => Some(spec),
        }
    }

    /// [`Self::natural_written_spec_owner`] with the made-by kind a row has
    /// under that owner (§18.14.12); none for a guide miss.
    pub(crate) fn natural_written_spec_row(&self) -> Option<(DeclId, Option<SpecUnkeyedKind>)> {
        match self.written_spec_context_with(None)? {
            WrittenSpecContext::Rows(spec, kind) => Some((spec, kind)),
            WrittenSpecContext::GuideMiss(spec) => Some((spec, None)),
        }
    }

    pub(crate) fn direct_written_alias_guide(&self) -> Option<DeclId> {
        let scope = self.alias_guide_scope?;
        self.direct_alias_frames_since(scope.depth).then_some(scope.owner)
    }

    pub(crate) fn direct_alias_frames_since(&self, depth: usize) -> bool {
        self.inst
            .stack
            .frames
            .get(depth..)
            .is_some_and(|frames| frames.iter().all(|f| self.direct_alias_frame(f)))
    }

    fn direct_alias_frame(&self, f: &InstFrame) -> bool {
        self.alias_guide_frame(f)
            || matches!(
                f.kind,
                FrameKind::LambdaSubstitution
                    | FrameKind::BindingInit
                    | FrameKind::RequirementInstantiation
            )
            || (f.kind.is_constraint_substitution()
                && self.kind_of(f.entity) == DeclKind::RequiresExprBody)
    }

    fn written_template_owner(&self, mut template: DeclId) -> Option<DeclId> {
        loop {
            let pattern = self.pattern_of(template)?;
            if self.ast.decls.get(template).has(DeclFlags::IMPLICIT)
                || self.ast.decls.get(pattern).has(DeclFlags::IMPLICIT)
                || (self.kind_of(pattern) == DeclKind::CXXDeductionGuide
                    && self.ast.instantiated_from(pattern).is_some())
            {
                return None;
            }
            let source = self
                .ast
                .instantiated_from(template)
                .or_else(|| self.ast.instantiated_from(pattern))
                .and_then(|d| self.template_of(d));
            // An instantiated member template can stand in for the
            // declaration whose template-head was actually written.
            match source {
                Some(source) if source != template => template = source,
                _ => return Some(template),
            }
        }
    }

    /// A nested alias check belongs to the guide until a separate
    /// instantiation or constraint owner intervenes.
    fn alias_guide_frame(&self, f: &InstFrame) -> bool {
        match f.kind {
            FrameKind::AliasTemplate
            | FrameKind::DefaultTemplateArg
            | FrameKind::DefaultArgChecking
            | FrameKind::PriorArgSubstitution => {
                self.kind_of(f.template) == DeclKind::TypeAliasTemplate
            }
            k if k.is_constraint_substitution() || k.is_satisfaction_check() => {
                matches!(self.kind_of(f.entity), DeclKind::TypeAliasTemplate | DeclKind::TypeAlias)
            }
            _ => false,
        }
    }

    /// The key of a name in the constraints of `entity` being satisfied
    /// (§18.9.2): the declaration they belong to, a concept, a
    /// constrained declaration or a member of a class template
    /// specialization; a function or class template's templated
    /// declaration, so the template's deduction frame does not drop the
    /// rows as its own (§18.9.3).
    fn constraint_spec_key(&self, entity: DeclId) -> DeclId {
        match self.kind_of(entity) {
            DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::VarTemplate => {
                self.pattern_of(entity).unwrap_or(entity)
            }
            _ => entity,
        }
    }

    /// Keys the names resolved while substituting prior template
    /// arguments into non-type parameter `parm`'s type for `template` (no
    /// template: no key) as a `PriorArgSubstitution` frame would
    /// (§18.9.2): a constrained placeholder parameter's type-constraint is
    /// an associated constraint of `template`, so it uses the constraint key
    /// (matching `ConstraintsCheck`); any other non-type parameter's type
    /// uses `template` (re-keyed to the formed specialization by
    /// `deduce_spec` for a function template, as for a default template
    /// argument). The rows are made-by rows of that kind (§18.14.12).
    /// Returns what
    /// [`Self::restore_spec_key`] puts back.
    pub(crate) fn set_prior_arg_spec_key(
        &mut self,
        parm: DeclId,
        template: Option<DeclId>,
    ) -> SpecKeySave {
        let depth = self.inst.stack.len() as u32;
        let row = template.map(|t| self.prior_arg_spec_row(parm, t));
        let kind =
            std::mem::replace(&mut self.spec_key_kind, row.map(|(k, kind)| ((depth, k), kind)));
        SpecKeySave { key: self.ast.written_refs.set_spec_key(row.map(|(k, _)| (depth, k))), kind }
    }

    /// Undoes [`Self::set_prior_arg_spec_key`].
    pub(crate) fn restore_spec_key(&mut self, save: SpecKeySave) {
        self.ast.written_refs.set_spec_key(save.key);
        self.spec_key_kind = save.kind;
    }

    /// The made-by kind of a row under the specialization key override
    /// `(depth, s)`: the kind it was set with, none for an override set
    /// without one (§18.14.12).
    fn spec_key_row_kind(&self, depth: u32, s: DeclId) -> Option<SpecUnkeyedKind> {
        self.spec_key_kind.and_then(|(key, kind)| (key == (depth, s)).then_some(kind))
    }

    fn prior_arg_spec_row(&self, parm: DeclId, template: DeclId) -> (DeclId, SpecUnkeyedKind) {
        if self.ast.template_parm(parm).is_some_and(|i| i.constraint.is_some()) {
            (self.constraint_spec_key(template), SpecUnkeyedKind::Satisfaction)
        } else {
            (template, SpecUnkeyedKind::NttpType)
        }
    }

    /// The substituter rebuilt the pattern expression `pattern` as
    /// `rebuilt`: when `pattern` is a dependent name's node, records what
    /// it resolved to in the current specialization (§18.9.4). Callers
    /// test `WrittenRefs::has_pattern_nodes` first.
    pub(crate) fn note_written_spec_expr(
        &mut self,
        pattern: ExprId,
        rebuilt: ExprId,
        fallback_nns: Option<NnsId>,
        carry_mark: CarryLookupMark,
    ) -> bool {
        if rebuilt == pattern {
            return false;
        }
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) else {
            self.maybe_note_expr_spec_miss(pattern, Some(rebuilt));
            return false;
        };
        let r = *self.ast.written_refs.get(w);
        // Resolved at the definition (a non-dependent overload set
        // patched by overload resolution), except the destructor name of
        // `x.S::F::~F()` whose `S` the object's class supplied
        // (`Substituter::pseudo_destructor_relooked`).
        let relooked_dtor = fallback_nns.is_some() && self.dtor_keeps_qualifier(pattern);
        if r.flags & REF_DEPENDENT == 0 && !relooked_dtor {
            return false;
        }
        let target = self.written_target(rebuilt);
        let nns = if relooked_dtor { fallback_nns } else { self.written_expr_qualifier(rebuilt) };
        self.note_written_spec_target(w, pattern, rebuilt, target, nns, fallback_nns, carry_mark)
    }

    /// Records that the dependent name of entry `w`, whose node is
    /// `pattern`, was rebuilt as `rebuilt` with qualifier `nns` and names
    /// `target` in the current specialization
    /// ([`Self::note_written_spec_expr`]).
    #[allow(clippy::too_many_arguments, reason = "the parts of one rebuilt name")]
    pub(crate) fn note_written_spec_target(
        &mut self,
        w: WrittenRefId,
        pattern: ExprId,
        rebuilt: ExprId,
        target: Target,
        nns: Option<NnsId>,
        fallback_nns: Option<NnsId>,
        carry_mark: CarryLookupMark,
    ) -> bool {
        let r = *self.ast.written_refs.get(w);
        let relooked_dtor = fallback_nns.is_some() && self.dtor_keeps_qualifier(pattern);
        let node = PatternNode::Expr(pattern);
        let peeled = self.written_target_peeled(rebuilt);
        if self
            .written_current_instantiation_rebuild()
            .is_some_and(|scope| scope.entries.contains(&w.index()))
            && let Target::Decl(entity, found) = target
        {
            self.resolve_written_ci_name(w, Some(node), entity, found, Some(rebuilt));
            return false;
        }
        if let Some(kept) = self.carry_still_dependent_expr(
            w,
            node,
            rebuilt,
            peeled,
            target,
            fallback_nns,
            carry_mark,
        ) {
            return kept;
        }
        if matches!(target, Target::Decl(..) | Target::Concept(_) | Target::Type(_)) {
            self.note_resolved_name(w, self.written_spec_key());
        }
        let keys = self.written_row_keys(w, Some(node));
        let last_naming = self.ast.written_refs.take_last_naming(rebuilt, peeled);
        let last_found = self.ast.written_refs.take_last_found(rebuilt, peeled);
        let nns_class = nns.and_then(|n| self.written_nns_class(n));
        let scope_of = if relooked_dtor { self.written_dtor_scope_entry(w, pattern) } else { w };
        match target {
            Target::Dependent(_) => unreachable!("handled above"),
            // An overload set awaits its use: the call that resolves it
            // records the row, whether by ordinary or by argument-dependent
            // lookup, also in a context that is itself a pattern (a
            // constraint satisfied with the template as context, a generic
            // lambda's body). There the set stands for the entry in the
            // next instantiation until it resolves, and does so for good
            // when its call stays dependent
            // ([`Sema::written_spec_call_dependent`]).
            Target::Overloaded(x) => {
                self.defer_written_spec(w, keys, x);
            }
            Target::Decl(d, f) => {
                let naming = last_naming.filter(|_| !relooked_dtor).or(nns_class);
                self.push_written_spec_decl(w, &r, keys, d, f, naming, peeled);
            }
            Target::Concept(c) => {
                self.push_written_spec(w, keys, Some(c), None, nns_class);
            }
            Target::Type(t) => {
                let e = self.written_type_entity(t, 0);
                self.push_written_spec(
                    w,
                    keys,
                    e.map(|x| x.0),
                    e.and_then(|x| x.1),
                    last_naming.or(nns_class),
                );
            }
            // `~Q` of a relooked destructor name has its row from the lookup
            // of the type `Q`, whether found or not; an attempt can still
            // fail here, if the object has another type.
            Target::Unresolved if relooked_dtor && self.inst.stack.is_sfinae() => {
                self.note_written_relooked_failure(w);
                if let Some(k) = keys.key {
                    self.key_scope_repeat_row(k, w);
                    let keys = RowKeys { spec: None, miss: None, template_kind: None, ..keys };
                    self.note_written_spec_qualifiers(scope_of, keys, nns);
                }
                return false;
            }
            // A substitution failure records nothing in `specs()` (§18.9.3);
            // inside a requirement of a `requires`-expression it records an
            // `(unresolved)` keyed row instead of poisoning the key scope
            // (WP-4254, §18.14.2).
            Target::Unresolved if self.inst.stack.is_sfinae() => {
                if let Some(k) = keys.key {
                    let qualifier = nns.or(fallback_nns);
                    let naming =
                        last_naming.or_else(|| qualifier.and_then(|n| self.written_nns_class(n)));
                    if let Some(i) = self.key_scope_unresolved_lookup(w, k, naming, last_found)
                        && naming.is_none()
                        && let Some(rs) = self.failed_pattern_expr_routes(w, pattern)
                    {
                        let _ = self.key_scope_update(k, i, |row| row.routes = Some(rs));
                    }
                    if self.records_unresolved_prefix(k) {
                        self.note_written_spec_qualifiers(
                            scope_of,
                            RowKeys { spec: None, key: Some(k), miss: None, template_kind: None },
                            qualifier,
                        );
                    }
                } else {
                    self.note_skip_failed_lookup(w);
                }
                return false;
            }
            Target::Unresolved if relooked_dtor => {}
            Target::Unresolved => self.push_written_spec_unresolved(w, keys, pattern),
        }
        self.note_written_spec_qualifiers(scope_of, keys, nns);
        false
    }

    /// Notes for the table's check that the substitution resolved the name of
    /// entry `w` for `spec`, before anything is recorded for it
    /// ([`crate::written_keys::KeyScopes::resolved_names`]).
    #[inline]
    fn note_resolved_name(&mut self, w: WrittenRefId, spec: Option<DeclId>) {
        if self.key_scopes.resolved_names.is_some()
            && let Some(spec) = self.verified_row_owner(spec, DeducedRecord::Name(w))
            && let Some(names) = &mut self.key_scopes.resolved_names
        {
            names.insert((w, spec));
        }
    }

    /// The entry written after `S` in `p->S::F::~Q()`, the pseudo-destructor
    /// `pattern` with the destructor name's entry `w`: `w` itself, unless `~Q`
    /// follows `F` in the table (`p->N::W<int>::~W<int>()`, a template-id
    /// that is not dependent); then `F`'s entry (WP-6189).
    fn written_dtor_scope_entry(&self, w: WrittenRefId, pattern: ExprId) -> WrittenRefId {
        let first = || {
            let &nns = self.ast.templates.expr_nns.get(pattern)?;
            let Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else { return None };
            let node = PatternNode::Type(ty.without_quals(), self.dtor_first_loc(pattern, nns));
            self.ast.written_refs.pattern_entry(node)
        };
        match self.ast.written_refs.get(w).qualifier.link() {
            QualLink::Entry(q) if first() == Some(q) => q,
            _ => w,
        }
    }

    /// Records a resolved `Target::Decl` expression row and, for a direct
    /// unqualified member function, remembers its spec/subst row on `peeled`
    /// so [`Sema::note_written_direct_call`] can attach its route set when
    /// called (WP-4789).
    #[allow(clippy::too_many_arguments, reason = "forwards Target::Decl fields")]
    fn push_written_spec_decl(
        &mut self,
        w: WrittenRefId,
        r: &kiln_ast::written_refs::WrittenRef,
        keys: RowKeys,
        d: DeclId,
        f: Option<DeclId>,
        naming: Option<DeclId>,
        peeled: ExprId,
    ) {
        if r.role == RefRole::Type
            && self.kind_of(d) == DeclKind::CXXDestructor
            && let Some(dt) = self.ast.exprs.dtor_written_type(peeled)
        {
            let e = self.written_type_entity(dt, 0);
            self.push_written_spec(w, keys, e.map(|x| x.0), e.and_then(|x| x.1), naming);
            return;
        }
        let p = self.push_written_spec(w, keys, Some(d), f, naming);
        if (p.spec.is_some() || p.key.is_some()) && self.ovl.template_id_refs.contains_key(&peeled)
        {
            self.written_walk_prov.spec_repoints.insert(peeled, (w, p, naming));
        }
        if r.role == RefRole::Expr
            && r.qualifier.link() == QualLink::None
            && r.flags & REF_MEMBER == 0
            && self.kind_of(d).is_function()
            && self.is_member_or_builtin_fn(d)
        {
            if let Some(id) = p.spec {
                self.ast.written_refs.set_spec_last(peeled, id);
            }
            if let Some((k, i)) = p.key {
                self.ast.written_refs.set_subst_last(peeled, k, i);
            }
        }
    }

    /// Still-dependent expression carry (generic lambda body, outer-only
    /// member template substitution, or explicit-arg deduction step): carries
    /// the pattern node forward without recording an attempted lookup for `w`,
    /// while recording any qualifier components that actually bound during this
    /// step (WP-4670 PR 5 F6). Returns `Some(kept_reached)` when carried.
    #[allow(clippy::too_many_arguments, reason = "carries pattern, rebuilt, nns, and lookup mark")]
    fn carry_still_dependent_expr(
        &mut self,
        w: WrittenRefId,
        node: PatternNode,
        rebuilt: ExprId,
        peeled: ExprId,
        target: Target,
        fallback_nns: Option<NnsId>,
        carry_mark: CarryLookupMark,
    ) -> Option<bool> {
        let carried = match target {
            Target::Dependent(x) => x,
            Target::Type(t)
                if self.ast.types.is_dependent(t)
                    || self.ast.templates.pseudo_dtor_name.contains(peeled) =>
            {
                peeled
            }
            _ => return None,
        };
        let key = self.written_row_keys_still_dependent(w, Some(node)).key;
        let next = PatternNode::Expr(carried);
        self.ast.written_refs.note_pattern_node(next, w);
        if let Some(head) = self.ast.written_refs.pattern_head(node) {
            self.ast.written_refs.note_pattern_head(next, head);
        }
        self.note_keyed_still_dependent(w, key, node, next);
        let nns = self.written_expr_qualifier(rebuilt).or(fallback_nns);
        self.note_written_spec_still_dependent_nns(w, key, nns);
        Some(self.finish_still_dependent_carry(w, carry_mark))
    }

    fn failed_pattern_expr_routes(
        &mut self,
        w: WrittenRefId,
        pattern: ExprId,
    ) -> Option<RouteSetId> {
        if self.ast.exprs.get(pattern).kind() != ExprKind::UnresolvedLookupExpr {
            return None;
        }
        let name = self.ast.unresolved_name(pattern);
        self.failed_pattern_call_routes(w, name, None)
    }

    fn push_written_spec_unresolved(&mut self, w: WrittenRefId, keys: RowKeys, pattern: ExprId) {
        if let Some(rs) = self.failed_pattern_expr_routes(w, pattern) {
            self.push_written_spec_with(w, keys, None, None, 0, None, None, None, Some(rs));
        } else {
            self.push_written_spec(w, keys, None, None, None);
        }
    }

    /// Records the instantiation-time resolution (or failure) of the dependent
    /// field designator at `loc` (WP-4256): a `SpecRef` and/or `SubstRef` row
    /// when `field` is resolved, an unresolved row when `field` is `None` (in
    /// SFINAE, an unresolved row in the failed attempt's key, so the attempt
    /// commits rather than being dropped; WP-4979), or a `SpecMiss` when the
    /// pattern entry is missing.
    pub(crate) fn note_written_spec_designator(
        &mut self,
        loc: Loc,
        field: Option<DeclId>,
        naming_class: Option<DeclId>,
    ) {
        if !self.records_written_refs() || self.inst.stack.is_empty() {
            return;
        }
        let Some(w) = self.ast.written_refs.designator_at(loc) else {
            if self.ast.written_refs.records_pattern_nodes()
                && loc.is_valid()
                && (!self.inst.stack.is_sfinae() || field.is_some())
            {
                self.note_written_spec_miss(loc, field.is_some());
            }
            return;
        };
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return;
        }
        if self
            .written_current_instantiation_rebuild()
            .is_some_and(|scope| scope.entries.contains(&w.index()))
            && let Some(d) = field
        {
            self.resolve_written_ci_name(w, None, d, None, None);
            return;
        }
        let keys = self.written_row_keys(w, None);
        match field {
            Some(d) => {
                self.push_written_spec(w, keys, Some(d), None, naming_class);
            }
            None if self.inst.stack.is_sfinae() => {
                if let Some(k) = keys.key {
                    let _ = self.key_scope_unresolved_lookup(w, k, naming_class, None);
                }
            }
            None => {
                self.push_written_spec(w, keys, None, None, None);
            }
        }
    }

    /// Marks the dependent field designator at `loc` as still dependent after
    /// substitution (or not-reached during an `EmptySweep`; WP-4256).
    pub(crate) fn note_written_spec_designator_dependent(&mut self, loc: Loc) {
        if !self.records_written_refs() || self.inst.stack.is_empty() {
            return;
        }
        let Some(w) = self.ast.written_refs.designator_at(loc) else { return };
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return;
        }
        let keys = self.written_row_keys_still_dependent(w, None);
        self.note_keyed_designator_still_dependent(w, keys.key);
    }

    /// Notes failure for every field designator in `ds` (WP-4256).
    pub(crate) fn note_written_spec_designators_failed(&mut self, ds: &[crate::init::Designator]) {
        if !self.records_written_refs() || self.inst.stack.is_empty() {
            return;
        }
        for d in ds {
            if let crate::init::Designator::Field(_, dloc, _) = *d {
                self.note_written_spec_designator(dloc, None, None);
            }
        }
    }

    /// Notes failure for every field designator in `l` and its nested braced
    /// lists (WP-4256).
    pub(crate) fn note_written_spec_init_list_designators_failed(
        &mut self,
        l: &crate::init::InitList,
    ) {
        if !self.records_written_refs() || self.inst.stack.is_empty() {
            return;
        }
        for item in &l.items {
            self.note_written_spec_designators_failed(&item.designator);
            if let crate::init::InitValue::List(nested) = &item.value {
                self.note_written_spec_init_list_designators_failed(nested);
            }
        }
    }

    /// Notes every field designator in a still-dependent `InitListExpr` `e` as
    /// still dependent (WP-4256).
    pub(crate) fn note_written_spec_init_list_expr_dependent(&mut self, e: ExprId) {
        if !self.records_written_refs() || self.inst.stack.is_empty() {
            return;
        }
        if self.ast.exprs.get(e).kind() != ExprKind::InitListExpr {
            return;
        }
        let inits: Vec<ExprId> =
            self.ast.lists.iter::<ExprId>(self.ast.exprs.init_list_inits(e)).collect();
        for x in inits {
            let mut cur = x;
            if self.ast.exprs.get(cur).kind() == ExprKind::PackExpansionExpr {
                cur = self.ast.exprs.operand(cur);
            }
            if self.ast.exprs.get(cur).kind() == ExprKind::DesignatedInitExpr {
                let ds: Vec<kiln_ast::expr::Designator> = self.ast.exprs.designators(cur).to_vec();
                for d in ds {
                    if let kiln_ast::expr::Designator::Field { loc, .. } = d {
                        self.note_written_spec_designator_dependent(loc);
                    }
                }
                let inner = self.ast.exprs.designated_init(cur);
                self.note_written_spec_init_list_expr_dependent(inner);
            } else if self.ast.exprs.get(cur).kind() == ExprKind::InitListExpr {
                self.note_written_spec_init_list_expr_dependent(cur);
            }
        }
    }

    fn defer_written_spec(&mut self, w: WrittenRefId, keys: RowKeys, x: ExprId) {
        if (keys.spec.is_none() && keys.key.is_none()) || self.written_ctx_dependent(keys) {
            self.ast.written_refs.note_pattern_node(PatternNode::Expr(x), w);
        } else if let Some(k) = keys.key {
            self.ast.written_refs.defer_subst(x, w, k);
            self.key_scope_note_deferred(k, w, x);
        }
        let pending = if let Some(spec) = keys.spec {
            Some(PendingSpec::Row(spec, keys.template_kind))
        } else if keys.key.is_none() {
            match self.missing_spec_row(Some(w), true) {
                MissingSpecRow::Miss(owner, frame) => Some(PendingSpec::Miss(owner, frame)),
                MissingSpecRow::Exempt(_) => None,
            }
        } else {
            None
        };
        if let Some(target) = pending {
            self.ast.written_refs.defer_spec_outcome(x, w, target);
        }
    }

    /// Before the substituter rebuilds a pattern expression: the errors
    /// reported so far when per-specialization entries are recorded
    /// (`None`, after one branch, when not).
    #[inline]
    pub(crate) fn written_spec_errors(&self) -> Option<u32> {
        if self.ast.written_refs.is_on() { Some(self.diags.error_count()) } else { None }
    }

    /// The substituter failed to rebuild the pattern expression
    /// `pattern`, `errors` having been reported before it started: when
    /// it is a dependent name's node and the failure is an error
    /// reported since, outside a SFINAE context, its name stays
    /// unresolved in the current specialization (§18.9.3). A substitution
    /// failure, or a rebuild given up without a diagnostic (a trial
    /// substitution), records nothing.
    pub(crate) fn note_written_spec_failed(&mut self, pattern: ExprId, errors: u32) {
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) else {
            if !self.inst.stack.is_sfinae() && self.diags.error_count() > errors {
                self.maybe_note_expr_spec_miss(pattern, None);
            }
            return;
        };
        if self.inst.stack.is_sfinae() || self.diags.error_count() <= errors {
            return;
        }
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return;
        }
        let keys = self.written_row_keys(w, Some(PatternNode::Expr(pattern)));
        self.push_written_spec_unresolved(w, keys, pattern);
    }

    /// Records an `(unresolved)` keyed row for a dependent expression `pattern`
    /// whose OWN qualified lookup failed under SFINAE inside a requirement of a
    /// `requires`-expression, plus resolved rows for its qualifier `nns`
    /// (WP-4254). Never touches `specs()`.
    pub(crate) fn note_written_spec_expr_unresolved(
        &mut self,
        pattern: ExprId,
        nns: Option<NnsId>,
        found: Option<DeclId>,
    ) {
        if !self.inst.stack.is_sfinae() || !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) else {
            self.note_failed_sfinae_lookup_miss(self.ast.exprs.get(pattern).loc());
            return;
        };
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return;
        }
        let keys = self.written_row_keys(w, Some(PatternNode::Expr(pattern)));
        if let Some(k) = keys.key
            && self.records_unresolved_prefix(k)
        {
            let _ = self.key_scope_unresolved_lookup(
                w,
                k,
                nns.and_then(|n| self.written_nns_class(n)),
                found,
            );
            self.note_written_spec_qualifiers(
                w,
                RowKeys { spec: None, key: Some(k), miss: None, template_kind: None },
                nns,
            );
        } else if keys.key.is_none() {
            self.note_skip_failed_lookup(w);
        }
    }

    /// Records bound prefix qualifier rows (and optionally an `(unresolved)`
    /// row on the failing component or terminal entry) when substitution of a
    /// dependent type or expression fails under SFINAE inside a requirement of
    /// a `requires`-expression (WP-4254).
    ///
    /// - `stop_loc = Some(loc)`: locates the dependent qualifier entry at `loc`
    ///   (`mark_unresolved = true` marks that component `(unresolved)` and
    ///   records `prefix` to its left; `mark_unresolved = false` leaves that
    ///   component rowless — e.g. when its template arguments failed — and
    ///   records only `prefix` to its left).
    /// - `stop_loc = None`: operates on `node`'s own entry `w`, recording
    ///   `prefix` to its left (and marking `w` `(unresolved)` iff
    ///   `mark_unresolved`).
    ///
    /// Fail-closed: if `prefix` still contains an unsubstituted/dependent
    /// component (such as a member-rooted qualifier before relook, H5) or the
    /// target entry cannot be located, poisons the active requirement key
    /// scope instead of committing a key missing its prefix rows. Never
    /// touches `specs()`.
    pub(crate) fn note_written_spec_nns_failed(
        &mut self,
        node: PatternNode,
        stop_loc: Option<Loc>,
        prefix: Option<NnsId>,
        mark_unresolved: bool,
        found_decl: Option<DeclId>,
    ) {
        if !self.inst.stack.is_sfinae() || !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        if self.nns_has_unsubstituted(prefix) {
            self.poison_failed_lookup_prefix();
            return;
        }
        let Some(w) = self.ast.written_refs.pattern_entry(node) else {
            self.poison_failed_lookup_prefix();
            return;
        };
        let target = if let Some(fail_loc) = stop_loc {
            let mut link = self.ast.written_refs.get(w).qualifier;
            let mut found = None;
            for _ in 0..64 {
                let QualLink::Entry(qid) = link.link() else { break };
                let q = *self.ast.written_refs.get(qid);
                // The definition may have found the first name itself (`N` of
                // `t.N::M::~B()` with a namespace `N::M`).
                let looked_up = q.flags & REF_DEPENDENT != 0 || self.relooked_root(qid).is_some();
                if q.range.lo == fail_loc && looked_up {
                    found = Some(qid);
                    break;
                }
                link = q.qualifier;
            }
            found
        } else {
            (self.ast.written_refs.get(w).flags & REF_DEPENDENT != 0).then_some(w)
        };
        let Some(qid) = target else {
            // The template arguments of a component the definition already
            // bound failed (`::lib::id<typename C::iterator>::type`,
            // `O::In<...>::type`, `decltype(mk())::template In<...>::type`):
            // that component and every one to its left name what they named
            // at the definition, so the attempt owes no prefix row, and the
            // failure is the argument's own lookup row. Poisoning here dropped
            // the attempt's key (WP-4979, WP-5007).
            if stop_loc.is_some() && !mark_unresolved && self.qualifier_chain_bound(w, prefix) {
                return;
            }
            self.poison_failed_lookup_prefix();
            return;
        };
        let key = if mark_unresolved {
            self.written_row_keys(qid, Some(node)).key
        } else {
            self.written_key_scope().map(|id| self.key_scope_ref(id, qid, Some(node)))
        };
        if let Some(k) = key
            && self.records_unresolved_prefix(k)
        {
            if mark_unresolved {
                let _ = self.key_scope_unresolved_lookup(
                    qid,
                    k,
                    match prefix {
                        Some(n) => self.written_nns_class(n),
                        None => self.relooked_root(qid).map(|r| r.class),
                    },
                    found_decl,
                );
            }
            self.note_written_spec_qualifiers(
                qid,
                RowKeys { spec: None, key: Some(k), miss: None, template_kind: None },
                prefix,
            );
        } else if key.is_none() && mark_unresolved {
            self.note_skip_failed_lookup(qid);
        }
    }

    /// True when the failing qualifier component (immediately after `prefix`)
    /// and every component to its left in `w`'s qualifier chain were bound at
    /// the definition and none of `prefix` was relooked, so
    /// [`Self::note_written_spec_qualifiers`] owes no row for the failed
    /// component or its prefix (WP-4979, WP-5007). A `decltype(...)::` or
    /// splice head is accepted only when the leftmost component of `prefix` is
    /// a non-dependent, resolved scope specifier.
    fn qualifier_chain_bound(&self, w: WrittenRefId, prefix: Option<NnsId>) -> bool {
        let refs = &self.ast.written_refs;
        let mut entries = [None; 64];
        let mut n_entries = 0usize;
        let mut link = refs.get(w).qualifier;
        while let QualLink::Entry(qid) = link.link() {
            if n_entries == entries.len() {
                return false;
            }
            entries[n_entries] = Some(qid);
            n_entries += 1;
            link = refs.get(qid).qualifier;
        }
        let mut cur = prefix;
        let mut n_prefix = 0usize;
        let mut prefix_head = None;
        while let Some(c) = cur {
            if n_prefix == 64 || self.templ.relooked_nns.contains(&c) {
                return false;
            }
            prefix_head = Some(c);
            n_prefix += 1;
            cur = self.ast.types.nns_prefix(c);
        }
        let prefix_entries = match link.link() {
            QualLink::None => {
                if prefix_head.is_some_and(|h| matches!(self.ast.types.nns_view(h), Nns::Global)) {
                    return false;
                }
                n_prefix
            }
            QualLink::Global => {
                let Some(h) = prefix_head else { return false };
                if !matches!(self.ast.types.nns_view(h), Nns::Global) {
                    return false;
                }
                n_prefix - 1
            }
            QualLink::Specifier => {
                let Some(h) = prefix_head else { return false };
                if !self.specifier_nns_head_bound(h) {
                    return false;
                }
                n_prefix - 1
            }
            QualLink::Entry(_) => return false,
        };
        let bound_needed = prefix_entries + 1;
        if bound_needed > n_entries {
            return false;
        }
        // `entries` is ordered right-to-left, so the leftmost `bound_needed`
        // entries are the `prefix_entries` components to the left of the
        // failing template-id plus that failing template-id itself.
        entries[n_entries - bound_needed..n_entries].iter().all(|slot| {
            let q = refs.get(slot.expect("populated entry"));
            q.entity.is_some() && q.flags & REF_DEPENDENT == 0
        })
    }

    /// True when `nns` is the leftmost component of a nested-name-specifier
    /// whose head is a `QualLink::Specifier` (`decltype(...)::` or splice)
    /// that already resolved to a non-dependent scope at definition time
    /// (WP-5007).
    fn specifier_nns_head_bound(&self, nns: NnsId) -> bool {
        let types = &self.ast.types;
        let unresolvable = TypeFlags::DEPENDENT_INSTANTIATION
            | TypeFlags::UNEXPANDED_PACK
            | TypeFlags::CONTAINS_ERROR
            | TypeFlags::UNDEDUCED;
        if types.nns_flags(nns).intersects(unresolvable) {
            return false;
        }
        match types.nns_view(nns) {
            Nns::Type { prefix: None, ty, .. } => {
                !types.flags(ty.ty()).intersects(unresolvable)
                    && (types.as_record(ty).is_some() || types.as_enum(ty).is_some())
            }
            Nns::Namespace { prefix: None, .. } | Nns::NamespaceAlias { prefix: None, .. } => true,
            _ => false,
        }
    }

    /// True when `nns` contains any still-dependent or unsubstituted
    /// component (e.g. a member-rooted `Nns::Identifier` that `nns()` left
    /// unsubstituted for `member_nns`, WP-4254 H5).
    fn nns_has_unsubstituted(&self, nns: Option<NnsId>) -> bool {
        let mut cur = nns;
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            match self.ast.types.nns_view(c) {
                Nns::Identifier { .. } | Nns::Splice(_) => return true,
                Nns::Type { ty, .. } if self.ast.types.is_dependent(ty) => return true,
                _ => {}
            }
            cur = self.ast.types.nns_prefix(c);
        }
        false
    }

    /// Fail-closed backstop for expression recording sites (spec/ast.md
    /// §18.9.4 "Misses", WP-3933): when a substituted dependent-lookup name
    /// expression (`DependentScopeDeclRefExpr`, `CXXDependentScopeMemberExpr`,
    /// `UnresolvedLookupExpr`, `UnresolvedMemberExpr`, or overloaded
    /// `MemberExpr`) has no pattern entry in `spec_nodes`, notes a
    /// [`kiln_ast::written_refs::SpecMiss`] instead of silently dropping the
    /// row. Definition-resolved entries (`DeclRefExpr`, non-overloaded
    /// `MemberExpr`, variable templates resolved at definition) and
    /// Sema-synthesized non-written lookup nodes (UDL suffixes, multi-arg
    /// subscript `operator[]`) are excluded, as is a failure inside a SFINAE
    /// context (§18.9.3).
    pub(crate) fn maybe_note_expr_spec_miss(&mut self, pattern: ExprId, rebuilt: Option<ExprId>) {
        if !self.ast.written_refs.records_pattern_nodes() || self.key_scopes.image_builds != 0 {
            return;
        }
        let n = *self.ast.exprs.get(pattern);
        let is_dep_name = match n.kind() {
            ExprKind::DependentScopeDeclRefExpr
            | ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::UnresolvedMemberExpr => true,
            ExprKind::UnresolvedLookupExpr => {
                let dn = self.ast.unresolved_name(pattern);
                let synthesized = matches!(
                    self.ast.names.view(dn),
                    kiln_ast::names::DeclNameView::LiteralOperator(_)
                        | kiln_ast::names::DeclNameView::Operator(
                            kiln_ast::names::OverloadedOperator::Subscript
                        )
                );
                !synthesized && self.written_var_template(pattern).is_none()
            }
            ExprKind::MemberExpr => {
                n.ty() == QualType::OVERLOAD && self.ovl.members.contains_key(&pattern)
            }
            _ => false,
        };
        if !is_dep_name {
            return;
        }
        if self.inst.stack.is_sfinae() {
            match rebuilt {
                None => return,
                Some(r) if matches!(self.written_target(r), Target::Unresolved) => return,
                Some(_) => {}
            }
        }
        let resolved = rebuilt.is_some_and(|r| {
            matches!(
                self.written_target(r),
                Target::Decl(..) | Target::Concept(_) | Target::Type(_)
            )
        });
        self.note_written_spec_miss(n.loc(), resolved);
    }

    /// A recording site could not find the pattern node of the dependent
    /// name it substituted at `at` (§18.9.4 "Misses"): the row it would
    /// have recorded for the current specialization is counted instead of
    /// dropped, so a client can tell an incomplete table from a name never
    /// substituted. A key counts its own concrete miss. A partial match
    /// without a specialization-row owner only needs the keyed count.
    /// A guide transform can record a miss before a specialization forms.
    pub(crate) fn note_written_spec_miss(&mut self, at: Loc, concrete: bool) {
        if !self.records_written_refs() || self.key_scopes.replaying_alias_root.is_some() {
            return;
        }
        let key = concrete.then(|| self.note_key_scope_miss()).flatten();
        if concrete && (key.is_none() || key == Some(SubstKind::Deduction)) {
            self.note_deduced_default_miss();
        }
        let partial_match = key == Some(SubstKind::PartialMatch);
        match self.written_spec_context() {
            Some(WrittenSpecContext::Rows(spec, _) | WrittenSpecContext::GuideMiss(spec)) => {
                let frame = self.classify_active_spec_miss_frame();
                self.record_written_spec_miss(spec, at, frame);
            }
            None if partial_match => {}
            None if concrete && let Some(miss) = self.partial_occurrence_miss() => {
                // Matching substituted a written argument, but the nearest
                // occurrence of its interned type can be in the body. Use the
                // partial's template-id as the anchor for an unkeyed miss.
                if let Some((_, pending)) = self.key_scopes.partial_misses.last_mut() {
                    *pending = Some(miss);
                }
            }
            None => self.finish_missing_spec_row(None, at, concrete),
        }
    }

    /// Starts a partial match's provisional occurrence recording. Record
    /// only on a completed match, also when substitution keys are off.
    pub(crate) fn begin_written_partial_attempt(&mut self) -> bool {
        if !self.records_written_refs() {
            return false;
        }
        self.key_scopes.partial_misses.push((self.inst.stack.len(), None));
        true
    }

    pub(crate) fn end_written_partial_attempt(&mut self, active: bool, matched: bool) {
        if active
            && let Some((_, pending)) = self.key_scopes.partial_misses.pop()
            && matched
            && let Some(miss) = pending
        {
            // An independent partial match is not part of a caller's alias
            // lookup memo, even though its frame has already been popped.
            self.note_verifier_non_attempt_spec_miss(miss.spec, miss.at);
            self.ast.written_refs.note_spec_miss(miss);
        }
    }

    /// Starts a deduction that may reach a written lookup without producing
    /// a specialization or a successful match key.
    pub(crate) fn begin_written_substitution_attempt(
        &mut self,
        template: DeclId,
        caller: Option<crate::written_keys::KeyScopeMark>,
    ) -> bool {
        if !self.records_written_refs() {
            return false;
        }
        let owner = self
            .written_partial_pattern(template)
            .or_else(|| self.written_template_owner(template).map(|d| self.ast.first(d)));
        let Some(owner) = owner else { return false };
        let depth = self.inst.stack.len();
        self.key_scopes.substitution_attempts.push(WrittenLookupAttempt {
            owner,
            depth,
            occurrences: Vec::new(),
            covered: Vec::new(),
            missed_locs: Vec::new(),
            carried_bound_quals: Vec::new(),
            bound_lookups: std::cell::Cell::new(0),
            recorded_lookups: 0,
            charged_lookups: 0,
            next_carry_node_id: std::cell::Cell::new(1),
            verifier_committed_rows: 0,
            verifier_surplus_rows: 0,
            carried_lookups: Vec::new(),
            caller,
            has_child_attempt: false,
        });
        true
    }

    #[cfg(test)]
    pub(crate) fn push_test_written_attempt(&mut self, owner: DeclId) {
        self.key_scopes.substitution_attempts.push(WrittenLookupAttempt {
            owner,
            depth: self.inst.stack.len(),
            occurrences: Vec::new(),
            covered: Vec::new(),
            missed_locs: Vec::new(),
            carried_bound_quals: Vec::new(),
            bound_lookups: std::cell::Cell::new(0),
            recorded_lookups: 0,
            charged_lookups: 0,
            next_carry_node_id: std::cell::Cell::new(1),
            verifier_committed_rows: 0,
            verifier_surplus_rows: 0,
            carried_lookups: Vec::new(),
            caller: None,
            has_child_attempt: false,
        });
    }

    /// Snapshot of the innermost active substitution attempt's occurrences so
    /// a nested alias or default-argument substitution can strip the
    /// occurrences its committed key already covers.
    pub(crate) fn written_substitution_attempt_mark(&self) -> Option<(usize, usize)> {
        self.key_scopes
            .substitution_attempts
            .last()
            .map(|a| (self.key_scopes.substitution_attempts.len(), a.occurrences.len()))
    }

    /// Removes occurrences recorded since `mark` that committed key `key`
    /// covers, while remembering that a child substitution ran so an unkeyed
    /// enclosing deduction still notifies its caller on failure.
    pub(crate) fn cover_attempt_occurrences_with_key(
        &mut self,
        mark: Option<(usize, usize)>,
        key: SubstKeyId,
    ) {
        let Some((len, from)) = mark else { return };
        if self.key_scopes.substitution_attempts.len() != len {
            return;
        }
        let record_covered = self.key_scopes.failed_attempts.is_some();
        let Some(attempt) = self.key_scopes.substitution_attempts.last_mut() else { return };
        if from > attempt.occurrences.len() {
            return;
        }
        let refs = &self.ast.written_refs;
        let rows = refs.subst_rows(key);
        let outcome = refs.subst_key(key).outcome;
        let mut i = from;
        let mut removed = false;
        while i < attempt.occurrences.len() {
            let w = attempt.occurrences[i];
            if attempt_rows_cover(rows, w) {
                attempt.occurrences.remove(i);
                if record_covered {
                    attempt.covered.push((key, w));
                }
                removed = true;
            } else {
                i += 1;
            }
        }
        if removed || outcome == SubstOutcome::Failed {
            attempt.has_child_attempt = true;
        }
    }

    pub(crate) fn end_written_substitution_attempt(
        &mut self,
        active: bool,
    ) -> Option<WrittenLookupAttempt> {
        active.then(|| self.key_scopes.substitution_attempts.pop()).flatten()
    }

    /// Replace the caller's miss with an edge to an actual key and keep the
    /// per-occurrence misses for any lookup that key does not cover.
    pub(crate) fn record_discarded_partial(
        &mut self,
        attempt: Option<WrittenLookupAttempt>,
        key: Option<SubstKeyId>,
        caller: Option<crate::written_keys::KeyScopeMark>,
        was_repeat: bool,
    ) {
        self.record_discarded_attempt(attempt, key, caller, false, was_repeat);
    }

    /// Replace the caller's miss with an edge to an actual attempt key
    /// (`PartialMatch` or `Deduction`, `Failed` or `Rejected`) and keep
    /// per-occurrence misses for any lookup that key does not cover.
    pub(crate) fn record_discarded_attempt(
        &mut self,
        attempt: Option<WrittenLookupAttempt>,
        key: Option<SubstKeyId>,
        caller: Option<crate::written_keys::KeyScopeMark>,
        memo_hit: bool,
        was_repeat: bool,
    ) {
        if let Some(key) = key {
            let k = *self.ast.written_refs.subst_key(key);
            self.note_attempt_edge(caller, k.kind, k.template, k.args, k.extra);
        }
        let Some(WrittenLookupAttempt {
            owner: spec,
            occurrences,
            covered,
            missed_locs,
            carried_bound_quals,
            carried_lookups,
            caller,
            has_child_attempt,
            ..
        }) = attempt
        else {
            return;
        };
        if let Some(checks) = &mut self.key_scopes.failed_attempts
            && (!occurrences.is_empty()
                || !covered.is_empty()
                || !missed_locs.is_empty()
                || !carried_bound_quals.is_empty()
                || !carried_lookups.is_empty())
        {
            checks.push(crate::written_keys::FailedAttemptCheck {
                owner: spec,
                key,
                occurrences: occurrences.clone(),
                covered,
                missed_locs: missed_locs.clone(),
                carried_bound_quals,
                carried_lookups,
            });
        }
        let memo_missed = memo_hit
            && key.is_none()
            && self.ast.redecls_of(spec).any(|d| self.ast.written_refs.has_spec_miss_for(d));
        if key.is_none()
            && (!occurrences.is_empty()
                || has_child_attempt
                || !missed_locs.is_empty()
                || memo_missed)
        {
            self.note_rejected_deduction_miss(caller);
        }
        let frame = if memo_hit || was_repeat {
            SpecMissFrame::CommittedRepeat
        } else {
            SpecMissFrame::DiscardedNoKey
        };
        let refs = &mut self.ast.written_refs;
        for &w in &occurrences {
            if key.is_some_and(|k| {
                let sk = refs.subst_key(k);
                matches!(sk.outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
                    && if sk.kind == SubstKind::Deduction {
                        deduction_key_covers_occurrence(
                            refs,
                            sk.template,
                            sk.args,
                            refs.subst_rows(k),
                            refs.subst_delegations(k),
                            w,
                        )
                    } else {
                        attempt_rows_cover(refs.subst_rows(k), w)
                    }
            }) {
                continue;
            }
            refs.note_spec_miss(SpecMiss { spec, at: refs.get(w).range.lo, frame });
        }
        if key.is_none() && occurrences.is_empty() {
            for at in missed_locs {
                refs.note_spec_miss(SpecMiss { spec, at, frame });
            }
        }
    }

    /// Reusing a completed selection bypasses deduction of its partials. A
    /// compatible, unselected partial with an ordinary miss can affect this
    /// choice. A selection completed in unrecorded source can have lost
    /// those misses entirely. Preserve the caller's conservative account
    /// without rerunning selection or attaching new occurrence misses.
    pub(crate) fn note_reused_partial_selection(&mut self, spec: DeclId) {
        use kiln_ast::templates::SpecKind;
        use kiln_ast::written_refs::Unrecorded;

        let caller = self.deduction_caller_mark();
        if caller.is_none() && !self.has_inst_caller_target() {
            return;
        }
        let Some((_, info)) = self.ast.spec_info(spec) else { return };
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let candidates = ast.templates.partials_of(info.template);
        if info.kind == SpecKind::ExplicitSpecialization
            || candidates.is_empty()
            || (refs.spec_misses().is_empty()
                && refs.unrecorded().is_empty()
                && !refs.subst_keys_on())
        {
            return;
        }

        let sm = self.diags.sm();
        let at = if info.point_of_instantiation.is_valid() {
            info.point_of_instantiation
        } else {
            ast.decls.get(spec).loc()
        };
        let unrecorded = sm.offset_of(sm.expansion_loc(at)).is_some_and(|(file, _)| {
            refs.unrecorded().iter().any(|u| match u {
                Unrecorded::Prefix { files } | Unrecorded::PrefixKeys { files } => {
                    file.index() < *files as usize
                }
                Unrecorded::Module { files, .. } | Unrecorded::ModuleKeys { files, .. } => {
                    files.contains(&file)
                }
                Unrecorded::ModuleKeysLeftOut { .. } => false,
            })
        });
        let selected = self.written_partial_pattern(info.from).map(|p| ast.first(p));
        let canonical = ast.types.canonical_args(info.args);
        let args = ast.types.args(canonical);
        let mut may_have_missed = false;
        let mut keys = Vec::new();
        for &id in candidates {
            let Some(p) = ast.templates.partial(id) else { continue };
            let owner = self.written_partial_pattern(p.partial).unwrap_or(p.partial);
            if selected == Some(ast.first(owner)) {
                continue;
            }
            let partial = ast.first(p.partial);
            let keyed = refs.subst_key_of(SubstKind::PartialMatch, partial, canonical, 0).is_some();
            let missed = unrecorded || ast.redecls_of(owner).any(|d| refs.has_spec_miss_for(d));
            if !keyed && !missed {
                continue;
            }
            let shapes = ast.templates.partial_shapes(p);
            if shapes.len() != args.len()
                || !shapes.iter().zip(args).all(|(s, &a)| s.admits(&ast.types, a))
            {
                continue;
            }
            if keyed {
                keys.push(partial);
            } else {
                may_have_missed = true;
            }
        }
        for partial in keys {
            self.note_partial_attempt_edge(caller, partial, canonical);
        }
        if may_have_missed {
            self.note_cached_deduction_miss(caller);
        }
    }

    fn should_record_attempt_occurrence(&self, w: WrittenRefId) -> bool {
        let Some(&WrittenLookupAttempt { owner, depth, .. }) =
            self.key_scopes.substitution_attempts.last()
        else {
            return false;
        };
        let r = self.ast.written_refs.get(w);
        let at = r.range.lo;
        let Some(frames) = self.inst.stack.frames.get(depth..) else { return false };
        r.flags & REF_DEPENDENT != 0
            && at.is_valid()
            && !self.in_written_resolution_trial()
            && !frames.iter().any(|f| f.kind.is_satisfaction_check())
            && (self
                .lexical_written_template(w)
                .is_some_and(|d| self.ast.first(d) == self.ast.first(owner))
                || Self::attempt_dependent_lookup(frames))
    }

    /// Keep each actual dependent occurrence as an anchor if the attempt's
    /// rows are later discarded. Nested instantiations own their own names.
    pub(crate) fn note_attempted_written_lookup(&mut self, w: WrittenRefId) {
        if self.should_record_attempt_occurrence(w) {
            let occurrences = &mut self
                .key_scopes
                .substitution_attempts
                .last_mut()
                .expect("active attempt")
                .occurrences;
            if occurrences.last() != Some(&w) {
                occurrences.push(w);
            }
        }
    }

    fn note_verifier_carried_bound_qual(&mut self, w: WrittenRefId) {
        if self.key_scopes.failed_attempts.is_some() && self.should_record_attempt_occurrence(w) {
            let quals = &mut self
                .key_scopes
                .substitution_attempts
                .last_mut()
                .expect("active attempt")
                .carried_bound_quals;
            if quals.last() != Some(&w) {
                quals.push(w);
            }
        }
    }

    /// Verifier-only count of concrete (non-`SUBST_DEPENDENT`) qualifying keyed
    /// rows stored for `attempt`'s frames, summed directly from the row store
    /// (committed `WrittenRefs` rows + open committing `KeyScope` buffers),
    /// completely independent of `recorded_lookups` and `charged_lookups`
    /// (WP-4761 F1).
    fn attempt_store_concrete_rows(&self, attempt: &WrittenLookupAttempt) -> u32 {
        let mut total = attempt.verifier_committed_rows;
        for s in &self.key_scopes.scopes {
            let c = s.concrete_row_count();
            if c == 0 {
                continue;
            }
            if s.frame != u32::MAX && (s.frame as usize) >= attempt.depth {
                let end = (s.frame as usize + 1).min(self.inst.stack.frames.len());
                if let Some(frames) = self.inst.stack.frames.get(attempt.depth..end)
                    && (frames.iter().any(|f| f.kind.is_satisfaction_check())
                        || (!frames.is_empty() && !Self::attempt_dependent_lookup(frames)))
                {
                    continue;
                }
            }
            total = total.saturating_add(c);
        }
        total
    }

    /// Verifier-only hook called by `commit_recorded_key` when a committing
    /// non-satisfaction key transfers its concrete rows into `WrittenRefs`
    /// during the active attempt (WP-4761 F1).
    pub(crate) fn note_attempt_committed_rows(&mut self, count: u32) {
        if count == 0 || self.in_written_resolution_trial() {
            return;
        }
        let Some(attempt) = self.key_scopes.substitution_attempts.last() else { return };
        let Some(frames) = self.inst.stack.frames.get(attempt.depth..) else { return };
        if !frames.iter().any(|f| f.kind.is_satisfaction_check())
            && (frames.is_empty() || Self::attempt_dependent_lookup(frames))
        {
            let a = self.key_scopes.substitution_attempts.last_mut().expect("active attempt");
            a.verifier_committed_rows = a.verifier_committed_rows.saturating_add(count);
        }
    }

    /// Snapshots the active attempt's bound/recorded/charged lookup counters
    /// before substituting a potentially carried occurrence (one branch when
    /// outside any attempt).
    #[inline]
    pub(crate) fn attempt_carry_mark(&self) -> CarryLookupMark {
        if !self.records_written_refs() || self.key_scopes.replaying_alias_root.is_some() {
            return CarryLookupMark::default();
        }
        let len = self.key_scopes.substitution_attempts.len();
        match self.key_scopes.substitution_attempts.last() {
            Some(a) => {
                let (node_id, store_recorded) = if self.key_scopes.failed_attempts.is_some() {
                    let id = a.next_carry_node_id.get();
                    a.next_carry_node_id.set(id.saturating_add(1));
                    let store =
                        self.attempt_store_concrete_rows(a).saturating_sub(a.verifier_surplus_rows);
                    (id, store)
                } else {
                    (0, 0)
                };
                CarryLookupMark {
                    attempt_len: len,
                    node_id,
                    bound: a.bound_lookups.get(),
                    recorded: a.recorded_lookups,
                    charged: a.charged_lookups,
                    store_recorded,
                }
            }
            None => CarryLookupMark::default(),
        }
    }

    /// Notes that a semantic name lookup bound in a concrete scope (one branch
    /// outside an active substitution attempt).
    #[inline]
    pub(crate) fn note_attempt_bound_lookup(&self) {
        if !self.key_scopes.substitution_attempts.is_empty()
            && self.key_scopes.lookup_count_suspended.get() == 0
        {
            self.note_attempt_bound_lookup_slow();
        }
    }

    #[cold]
    fn note_attempt_bound_lookup_slow(&self) {
        if self.in_written_resolution_trial() {
            return;
        }
        let Some(attempt) = self.key_scopes.substitution_attempts.last() else { return };
        let Some(frames) = self.inst.stack.frames.get(attempt.depth..) else { return };
        if !frames.iter().any(|f| f.kind.is_satisfaction_check())
            && (frames.is_empty() || Self::attempt_dependent_lookup(frames))
        {
            attempt.bound_lookups.set(attempt.bound_lookups.get().saturating_add(1));
        }
    }

    /// Notes that a concrete (non-`SUBST_DEPENDENT`) qualifying keyed row was
    /// pushed onto a committing key scope during the active attempt.
    #[inline]
    pub(crate) fn note_attempt_recorded_lookup(&mut self) {
        if !self.key_scopes.substitution_attempts.is_empty() {
            self.note_attempt_recorded_lookup_slow();
        }
    }

    #[cold]
    fn note_attempt_recorded_lookup_slow(&mut self) {
        if self.in_written_resolution_trial() {
            return;
        }
        let Some(attempt) = self.key_scopes.substitution_attempts.last() else { return };
        let Some(frames) = self.inst.stack.frames.get(attempt.depth..) else { return };
        if !frames.iter().any(|f| f.kind.is_satisfaction_check())
            && (frames.is_empty() || Self::attempt_dependent_lookup(frames))
        {
            let a = self.key_scopes.substitution_attempts.last_mut().expect("active attempt");
            a.recorded_lookups = a.recorded_lookups.saturating_add(1).min(a.bound_lookups.get());
        }
    }

    /// Finalizes a substituted AST node after all of its sibling carries (for
    /// example both `note_written_spec_expr` and `note_written_spec_oper`) have
    /// run:
    /// 1. Clamps surplus `recorded_lookups` so a definition-time call like
    ///    `dv<Mem&>()` cannot bank credit beyond its own `bound_lookups` delta.
    /// 2. When `kept_reached` is true, settles the node's unrecorded lookup
    ///    deficit on `charged_lookups` (NEVER `recorded_lookups`) so an
    ///    enclosing parent node does not double-charge a completed child's
    ///    miss while sibling carries on the same node stay independent
    ///    (WP-4761 F8).
    #[inline]
    pub(crate) fn finish_carry_node(&mut self, mark: CarryLookupMark, kept_reached: bool) {
        if mark.attempt_len == 0 || self.key_scopes.substitution_attempts.len() != mark.attempt_len
        {
            return;
        }
        if let Some(a) = self.key_scopes.substitution_attempts.last_mut() {
            let delta_bound = a.bound_lookups.get().saturating_sub(mark.bound);
            let max_recorded = mark.recorded.saturating_add(delta_bound);
            if a.recorded_lookups > max_recorded {
                a.recorded_lookups = max_recorded;
            }
            if kept_reached {
                let delta_recorded = a.recorded_lookups.saturating_sub(mark.recorded);
                let delta_charged = a.charged_lookups.saturating_sub(mark.charged);
                let accounted = delta_recorded.saturating_add(delta_charged);
                if accounted < delta_bound {
                    a.charged_lookups = a.charged_lookups.saturating_add(delta_bound - accounted);
                }
            }
        }
        if self.key_scopes.failed_attempts.is_some() {
            let now_store = self.attempt_store_concrete_rows(
                self.key_scopes.substitution_attempts.last().expect("active attempt"),
            );
            let a = self.key_scopes.substitution_attempts.last_mut().expect("active attempt");
            let delta_bound = a.bound_lookups.get().saturating_sub(mark.bound);
            let delta_store = now_store
                .saturating_sub(a.verifier_surplus_rows)
                .saturating_sub(mark.store_recorded);
            if delta_store > delta_bound {
                a.verifier_surplus_rows =
                    a.verifier_surplus_rows.saturating_add(delta_store - delta_bound);
            }
        }
    }

    /// By-construction fail-closed check for a still-dependent carry
    /// (`SUBST_DEPENDENT`; WP-4670 PR 5 F7, WP-4761 F8): drops `w` from the
    /// active attempt's reached set ONLY if every name lookup that bound while
    /// substituting `w` was recorded as a concrete row under a committing key
    /// or already charged by a completed child node
    /// (`delta_recorded + delta_charged >= delta_bound`). Otherwise keeps `w`
    /// reached so the key charges `unaccounted` and preserves its `SpecMiss`.
    /// Never mutates `recorded_lookups` or `charged_lookups` here so sibling
    /// carries sharing `mark` on the same node remain independent; callers
    /// settle `charged_lookups` via [`Sema::finish_carry_node`] once all
    /// siblings finish.
    pub(crate) fn finish_still_dependent_carry(
        &mut self,
        w: WrittenRefId,
        mark: CarryLookupMark,
    ) -> bool {
        if mark.attempt_len == 0 || self.key_scopes.substitution_attempts.len() != mark.attempt_len
        {
            return false;
        }
        let Some(attempt) = self.key_scopes.substitution_attempts.last() else { return false };
        let delta_bound = attempt.bound_lookups.get().saturating_sub(mark.bound);
        let delta_recorded = attempt.recorded_lookups.saturating_sub(mark.recorded);
        let delta_charged = attempt.charged_lookups.saturating_sub(mark.charged);
        let kept_reached = delta_recorded.saturating_add(delta_charged) < delta_bound;
        if kept_reached {
            self.note_attempted_written_lookup(w);
        }
        if self.key_scopes.failed_attempts.is_some() && self.should_record_attempt_occurrence(w) {
            let attempt = self.key_scopes.substitution_attempts.last().expect("active attempt");
            let now_store = self.attempt_store_concrete_rows(attempt);
            let store_recorded = now_store
                .saturating_sub(attempt.verifier_surplus_rows)
                .saturating_sub(mark.store_recorded)
                .min(delta_bound);
            let checks = &mut self
                .key_scopes
                .substitution_attempts
                .last_mut()
                .expect("active attempt")
                .carried_lookups;
            checks.push(crate::written_keys::CarriedLookupCheck {
                entry: w,
                node_id: mark.node_id,
                bound: delta_bound,
                recorded: store_recorded,
            });
        }
        kept_reached
    }

    /// Keep an unattributed SFINAE failure location on the active deduction
    /// attempt so a discarded partial or function deduction cannot fail open
    /// without charging its caller (WP-4704).
    pub(crate) fn note_attempted_written_miss(&mut self, at: Loc) {
        let Some(&WrittenLookupAttempt { owner, depth, .. }) =
            self.key_scopes.substitution_attempts.last()
        else {
            return;
        };
        let Some(frames) = self.inst.stack.frames.get(depth..) else { return };
        if !self.in_written_resolution_trial()
            && !frames.iter().any(|f| f.kind.is_satisfaction_check())
            && (frames.is_empty() || Self::attempt_dependent_lookup(frames))
        {
            let at = if at.is_valid() { at } else { self.ast.decls.get(owner).loc() };
            if at.is_valid() {
                let misses = &mut self
                    .key_scopes
                    .substitution_attempts
                    .last_mut()
                    .expect("active attempt")
                    .missed_locs;
                if misses.last() != Some(&at) {
                    misses.push(at);
                }
            }
        }
    }

    /// Fail-closed backstop when a SFINAE dependent lookup fails without a
    /// matching pattern entry (or at a distance-guessed occurrence): counts a
    /// miss on the active key scope and marks any active deduction attempt so
    /// the caller never reports `unaccounted=0` without evidence (WP-4704).
    pub(crate) fn note_failed_sfinae_lookup_miss(&mut self, at: Loc) {
        if !self.records_written_refs() || self.in_written_resolution_trial() {
            return;
        }
        let _ = self.note_key_scope_miss();
        self.note_attempted_written_miss(at);
    }

    /// Aliases and default arguments can perform lookups on behalf of
    /// the enclosing deduction. Ordinary instantiations and satisfaction
    /// checks record their own lookup evidence.
    fn attempt_dependent_lookup(frames: &[InstFrame]) -> bool {
        !frames.is_empty()
            && frames.iter().all(|f| {
                matches!(
                    f.kind,
                    FrameKind::AliasTemplate
                        | FrameKind::DefaultTemplateArg
                        | FrameKind::DefaultArgChecking
                        | FrameKind::PriorArgSubstitution
                        | FrameKind::DeducedArgSubstitution
                        | FrameKind::ExplicitArgSubstitution
                        | FrameKind::RequirementInstantiation
                )
            })
    }

    /// The miss of a completed partial match, at the partial's template-id. A
    /// name in a requirement of the match counts like one outside (WP-5613).
    fn partial_occurrence_miss(&self) -> Option<SpecMiss> {
        let (depth, pending) = self.key_scopes.partial_misses.last()?;
        if *depth == 0
            || *depth > self.inst.stack.len()
            || !self.inst.stack.frames[*depth..].iter().all(|f| {
                matches!(
                    f.kind,
                    FrameKind::PartialOrderingTtp | FrameKind::RequirementInstantiation
                )
            })
            || self.in_written_resolution_trial()
        {
            return None;
        }
        let frame = self.inst.stack.frames.get(*depth - 1)?;
        if frame.kind != FrameKind::PartialSpecDeduction {
            return None;
        }
        if pending.is_some() {
            return *pending;
        }
        let partial = self.written_partial_pattern(frame.entity)?;
        let at = self.ast.decls.get(partial).loc();
        let miss_frame = if self.is_active_committed_repeat_key() {
            SpecMissFrame::CommittedRepeat
        } else if self.written_key_scope().is_some() || frame.key_scope != 0 {
            SpecMissFrame::Instantiation
        } else {
            SpecMissFrame::KeylessFrame
        };
        at.is_valid().then_some(SpecMiss { spec: partial, at, frame: miss_frame })
    }

    /// Classifies the active substitution frame for a [`SpecMiss`] (WP-4788).
    ///
    /// - A repeat of an already-committed key (`KeyMode::Skip` with a
    ///   committed identity in `WrittenRefs`) is [`SpecMissFrame::CommittedRepeat`].
    /// - A current-instantiation rebuild is [`SpecMissFrame::KeylessFrame`].
    /// - Any active non-repeat key scope (`written_key_scope()` or a frame with
    ///   `f.key_scope != 0`) or concrete specialization instantiation is
    ///   [`SpecMissFrame::Instantiation`]; when uncertain, fail closed to
    ///   [`SpecMissFrame::Instantiation`].
    /// - A non-instantiation frame with no active key scope
    ///   (`BuildingDeductionGuides` for class guides, `DefaultArgChecking`,
    ///   `PartialSpecDeduction`, `DeducedArgSubstitution`,
    ///   `ExplicitArgSubstitution`, `PartialOrderingTtp`, `MetaSubstitution`,
    ///   or builtin `TranslationUnit` constraint checks) is
    ///   [`SpecMissFrame::KeylessFrame`].
    /// - An empty stack with no active override is [`SpecMissFrame::Unknown`].
    fn classify_active_spec_miss_frame(&self) -> SpecMissFrame {
        if self.is_active_committed_repeat_key() {
            return SpecMissFrame::CommittedRepeat;
        }
        if self.in_written_current_instantiation_rebuild() {
            return SpecMissFrame::KeylessFrame;
        }
        if self.written_key_scope().is_some() {
            return SpecMissFrame::Instantiation;
        }
        let over = self.ast.written_refs.spec_key();
        let guide = self.alias_guide_scope;
        let frames = &self.inst.stack.frames;
        for (i, f) in frames.iter().enumerate().rev() {
            if let Some(scope) = guide
                && (i < scope.depth
                    || (self.alias_guide_frame(f)
                        && frames[scope.depth..i].iter().all(|f| self.direct_alias_frame(f))))
            {
                return SpecMissFrame::Instantiation;
            }
            if let Some((depth, _)) = over
                && i < depth as usize
            {
                return SpecMissFrame::Instantiation;
            }
            if f.key_scope != 0 {
                return SpecMissFrame::Instantiation;
            }
            match f.kind {
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation => {}
                FrameKind::ClassInstantiation
                | FrameKind::MemberClass
                | FrameKind::MemberFunction
                | FrameKind::ExceptionSpec
                | FrameKind::Annotation
                | FrameKind::FunctionSpec
                | FrameKind::StaticDataMember
                | FrameKind::AliasTemplate
                | FrameKind::Enum
                | FrameKind::Nsdmi
                | FrameKind::DefaultTemplateArg
                | FrameKind::DefaultFunctionArg
                | FrameKind::VarTemplateInstantiation
                | FrameKind::VarTemplateInit
                | FrameKind::PriorArgSubstitution => return SpecMissFrame::Instantiation,
                FrameKind::ConstraintsCheck
                | FrameKind::ConceptCheck
                | FrameKind::ConstraintSubstitution => match self.kind_of(f.entity) {
                    DeclKind::RequiresExprBody => {}
                    DeclKind::TranslationUnit => return SpecMissFrame::KeylessFrame,
                    _ => return SpecMissFrame::Instantiation,
                },
                FrameKind::BuildingDeductionGuides => {
                    return if self.kind_of(f.template) == DeclKind::TypeAliasTemplate {
                        SpecMissFrame::Instantiation
                    } else {
                        SpecMissFrame::KeylessFrame
                    };
                }
                FrameKind::DefaultArgChecking
                | FrameKind::PartialSpecDeduction
                | FrameKind::DeducedArgSubstitution
                | FrameKind::ExplicitArgSubstitution
                | FrameKind::PartialOrderingTtp
                | FrameKind::MetaSubstitution => return SpecMissFrame::KeylessFrame,
            }
        }
        if guide.is_some() || over.is_some() {
            SpecMissFrame::Instantiation
        } else {
            SpecMissFrame::Unknown
        }
    }

    /// The written partial that an instantiated member partial came from.
    fn written_partial_pattern(&self, mut partial: DeclId) -> Option<DeclId> {
        self.ast.partial_spec_info(partial)?;
        while let Some(source) = self.ast.instantiated_from(partial) {
            if self.ast.partial_spec_info(source).is_none() {
                break;
            }
            partial = source;
        }
        Some(partial)
    }

    fn record_written_spec_miss(&mut self, owner: DeclId, at: Loc, frame: SpecMissFrame) {
        let at = if owner == self.ast.tu && !at.is_valid() {
            self.inst
                .stack
                .frames
                .iter()
                .rev()
                .map(|f| f.poi)
                .find(|at| at.is_valid())
                .unwrap_or(at)
        } else {
            at
        };
        self.note_verifier_non_attempt_spec_miss(owner, at);
        self.ast.written_refs.note_spec_miss(SpecMiss { spec: owner, at, frame });
        self.capture_written_memo_miss(at, frame);
    }

    fn missing_spec_row(&self, w: Option<WrittenRefId>, concrete: bool) -> MissingSpecRow {
        if !concrete {
            return MissingSpecRow::Exempt(SpecExemption::FailedSubstitution);
        }
        if self.in_written_resolution_trial() {
            return MissingSpecRow::Exempt(SpecExemption::DiscardedTrial);
        }
        let rebuild = self.written_current_instantiation_rebuild();
        if !self.ast.written_refs.subst_keys_on() && self.in_partial_spec_deduction() {
            return MissingSpecRow::Exempt(SpecExemption::PartialSpecDeductionWithoutKeys);
        }
        let owner = self
            .inst
            .stack
            .frames
            .iter()
            .rev()
            .find_map(|f| self.written_template_owner(f.template))
            .or_else(|| w.and_then(|w| self.lexical_written_template(w)))
            .or_else(|| rebuild.and_then(|s| self.enclosing_written_template(Some(s.class))))
            .unwrap_or(self.ast.tu);
        MissingSpecRow::Miss(owner, self.classify_active_spec_miss_frame())
    }

    fn lexical_written_template(&self, w: WrittenRefId) -> Option<DeclId> {
        self.enclosing_written_template(self.ast.written_refs.get(w).enclosing)
    }

    fn enclosing_written_template(&self, mut decl: Option<DeclId>) -> Option<DeclId> {
        while let Some(d) = decl {
            if let Some(partial) = self.written_partial_pattern(d)
                && !self.ast.decls.get(partial).has(DeclFlags::IMPLICIT)
            {
                return Some(partial);
            }
            let template =
                self.template_of(d).or_else(|| self.ast.spec_info(d).map(|(_, i)| i.template));
            if let Some(owner) = template.and_then(|t| self.written_template_owner(t)) {
                return Some(owner);
            }
            decl = self.ast.decls.get(d).ctx();
        }
        None
    }

    fn finish_missing_spec_row(&mut self, w: Option<WrittenRefId>, at: Loc, concrete: bool) {
        match self.missing_spec_row(w, concrete) {
            MissingSpecRow::Miss(owner, frame) => self.record_written_spec_miss(owner, at, frame),
            MissingSpecRow::Exempt(
                SpecExemption::FailedSubstitution
                | SpecExemption::DiscardedTrial
                | SpecExemption::PartialSpecDeductionWithoutKeys,
            ) => {}
        }
    }

    /// The substituter resolved the dependent type or template name of
    /// pattern node `node` (`PatternNode::Type` with §5.8's occurrence of
    /// its name, or `PatternNode::Template`) as naming `entity` (found as
    /// `found`) after the substituted qualifier `nns` (§18.9.4). `relooked`:
    /// this access looked `nns` up again in the class of its object.
    pub(crate) fn note_written_spec_node(
        &mut self,
        node: PatternNode,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        nns: Option<NnsId>,
        naming: Option<DeclId>,
        relooked: bool,
    ) {
        let Some(w) = self.ast.written_refs.pattern_entry(node) else {
            let (PatternNode::Type(_, loc) | PatternNode::Template(_, loc)) = node else { return };
            // Failed SFINAE lookups have no specialization row (§18.9.3),
            // but an unattributed failure must still mark the active key scope
            // and deduction attempt fail-closed (WP-4704).
            if entity.is_some() || !self.inst.stack.is_sfinae() {
                self.note_written_spec_miss(loc, entity.is_some());
            } else {
                self.note_failed_sfinae_lookup_miss(loc);
            }
            return;
        };
        if entity.is_some() {
            self.note_resolved_name(w, self.written_spec_key());
        }
        let keys = self.written_row_keys(w, Some(node));
        let naming = naming.or_else(|| nns.and_then(|n| self.written_nns_class(n)));
        // A substitution failure records nothing in `specs()` (§18.9.3).
        // A requirement or a failed partial can retain the negative lookup
        // in its key (§18.14.2, §18.14.12).
        if entity.is_none() && self.inst.stack.is_sfinae() {
            if let Some(k) = keys.key {
                let _ = self.key_scope_unresolved_lookup(w, k, naming, found);
                // A name that the definition looked up elsewhere is looked up
                // in `S` only because the object's class has the qualifier's
                // first name: the key says so, a constraint's too (WP-6274).
                // `TemplState::relooked_nns` does not tell: it holds the
                // qualifiers of every access of the unit so far.
                if relooked || self.records_unresolved_prefix(k) {
                    self.note_written_spec_qualifiers(
                        w,
                        RowKeys { spec: None, key: Some(k), miss: None, template_kind: None },
                        nns,
                    );
                }
            } else {
                self.note_skip_failed_lookup(w);
            }
            return;
        }
        self.push_written_spec(w, keys, entity, found, naming);
        self.note_written_spec_qualifiers(w, keys, nns);
    }

    /// The class template specialization's instantiation redid the
    /// pattern's dependent using-declarator `pattern` (§18.9.4) with the
    /// substituted qualifier `nns` (naming the class `ctx`) and the name
    /// `name`: `inst` is the using-declaration it made (`None`: it failed
    /// with an error since `errors`), an `UnresolvedUsing*` member while
    /// the qualifier is still dependent. The row's entity is the
    /// declaration the main table would record for the declarator written
    /// with that qualifier (§18.4): the first it introduced, else the
    /// first qualified lookup finds.
    pub(crate) fn note_written_spec_using(
        &mut self,
        pattern: DeclId,
        inst: Option<DeclId>,
        scope: Option<(NnsId, DeclId, DeclName)>,
        errors: u32,
    ) {
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Decl(pattern)) else {
            // A dependent using-declarator the parse made no node for
            // (§18.9.4 "Misses"); a resolved one has no node by design.
            if matches!(
                self.kind_of(pattern),
                DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename
            ) && !self.inst.stack.is_sfinae()
            {
                self.note_written_spec_miss(
                    self.ast.decls.get(pattern).loc(),
                    inst.is_some_and(|d| {
                        !matches!(
                            self.kind_of(d),
                            DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename
                        )
                    }),
                );
            }
            return;
        };
        let entity = match inst.map(|i| (i, self.kind_of(i))) {
            Some((i, DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename)) => {
                if i != pattern {
                    self.ast.written_refs.note_pattern_node(PatternNode::Decl(i), w);
                }
                return;
            }
            Some((i, _)) => {
                let first = self.ast.using_shadows(i).next().map(|s| self.ast.strip_shadow(s));
                first.or_else(|| {
                    let (_, ctx, name) = scope?;
                    self.suspend_attempt_lookup_count(true);
                    let f = self.lookup_using_target(ctx, name);
                    self.suspend_attempt_lookup_count(false);
                    f.decls.first().map(|&x| self.ast.strip_shadow(x))
                })
            }
            None if self.inst.stack.is_sfinae() || self.diags.error_count() <= errors => return,
            None => None,
        };
        let keys = self.written_row_keys(w, Some(PatternNode::Decl(pattern)));
        self.push_written_spec(w, keys, entity, None, scope.map(|s| s.1));
        self.note_written_spec_qualifiers(w, keys, scope.map(|s| s.0));
    }

    /// The friend function template specialization `pattern` of a class
    /// template pattern (a `FriendDecl` whose entry is `DEPENDENT`,
    /// §18.4) was instantiated as `inst`, `errors` having been reported
    /// before: its entry's row for the class template specialization
    /// names the specialization befriended, found as its template
    /// (§18.9.4). `None` matched no template: unresolved when an error
    /// was reported since (§18.9.3).
    pub(crate) fn note_written_spec_friend(
        &mut self,
        pattern: DeclId,
        inst: Option<DeclId>,
        errors: u32,
    ) {
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Decl(pattern)) else {
            // A dependent friend specialization (identifier,
            // operator-function-id, or literal-operator-id) the parse
            // made no node for (§18.9.4 "Misses"); one the pattern
            // matched (`f<int>(int)`) has its target there.
            if let Some(row) = self.ast.decls.friend_form_row(pattern).copied()
                && row.flags.contains(kiln_ast::friend_form::FriendFormFlags::DEPENDENT)
                && (row.name.as_ident().is_some()
                    || matches!(
                        row.name.kind(),
                        kiln_ast::names::DeclNameKind::Operator
                            | kiln_ast::names::DeclNameKind::LiteralOperator
                    ))
                && !self.inst.stack.is_sfinae()
            {
                self.note_written_spec_miss(
                    row.name_loc,
                    inst.is_some_and(|d| {
                        matches!(self.ast.decls.friend_target(d), FriendTarget::Decl(_))
                    }),
                );
            }
            return;
        };
        let (entity, found) = match inst.map(|f| self.ast.decls.friend_target(f)) {
            Some(FriendTarget::Decl(s)) => {
                let t = self.ast.spec_info(s).map(|(_, i)| self.ast.first(i.template));
                (Some(s), t)
            }
            Some(FriendTarget::Type { .. }) => return,
            None if self.inst.stack.is_sfinae() || self.diags.error_count() <= errors => return,
            None => (None, None),
        };
        let keys = self.written_row_keys(w, Some(PatternNode::Decl(pattern)));
        self.push_written_spec(w, keys, entity, found, None);
    }

    /// The dependent friend function `pattern` of a class template
    /// (`friend int N::f(S &);`) was instantiated as `inst`: where its
    /// type deduced a function template specialization, its row, as for
    /// a friend with a template argument list
    /// ([`Self::note_written_spec_friend`]).
    pub(crate) fn note_written_spec_deduced_friend(&mut self, pattern: DeclId, inst: DeclId) {
        if Self::deduced_friend_rows().1
            && let Some(errors) = self.written_spec_errors()
            && self.ast.written_refs.pattern_entry(PatternNode::Decl(pattern)).is_some()
            && matches!(self.ast.decls.friend_target(inst), FriendTarget::Decl(f)
                if self.is_function_spec(f))
        {
            self.note_written_spec_friend(pattern, Some(inst), errors);
        }
    }

    /// Overload resolution chose `d` (found as `found`; `None`: it failed)
    /// for the rebuilt overload set `x` of an instantiation: its
    /// per-specialization entry (§18.9.4) and its key scope's row
    /// (§18.14.3; dropped when the scope closed meanwhile).
    pub(crate) fn resolve_written_spec(
        &mut self,
        x: ExprId,
        d: Option<DeclId>,
        found: Option<DeclId>,
        naming: Option<DeclId>,
    ) -> Option<WrittenPush> {
        let spec = self.ast.written_refs.take_spec_outcome(x);
        let key = self.ast.written_refs.take_subst_pending(x);
        let w = spec.map(|p| p.0).or(key.map(|p| p.0))?;
        if let Some(scope) = self.key_scopes.current_instantiation_rebuild.as_mut()
            && scope.depth == self.inst.stack.len()
            && scope.entries.contains(&w.index())
            && let Some(d) = d
        {
            scope.calls.insert(x, w);
            self.resolve_written_ci_name(w, Some(PatternNode::Expr(x)), d, found, Some(x));
            return Some(WrittenPush::default());
        }
        // Resolved in a context that is itself a pattern: a row, not a
        // further node.
        self.ast.written_refs.forget_pattern_node(PatternNode::Expr(x), w);
        let keys = RowKeys {
            spec: spec.and_then(|p| match p.1 {
                PendingSpec::Row(owner, _) => Some(owner),
                PendingSpec::Miss(..) => None,
            }),
            key: key.map(|p| p.1).filter(|&k| self.key_scopes.records(k)),
            template_kind: spec.and_then(|p| match p.1 {
                PendingSpec::Row(_, kind) => kind,
                PendingSpec::Miss(..) => None,
            }),
            miss: spec.and_then(|p| match p.1 {
                PendingSpec::Miss(owner, frame) => Some((owner, frame)),
                PendingSpec::Row(..) => None,
            }),
        };
        let naming = naming
            .or_else(|| self.written_expr_qualifier(x).and_then(|n| self.written_nns_class(n)));
        if d.is_some() {
            self.note_resolved_name(w, keys.spec);
        }
        let p = self.push_written_spec(w, keys, d, found, naming);
        if let Some(id) = p.spec {
            self.ast.written_refs.set_spec_last(x, id);
        }
        if let Some((k, i)) = p.key {
            self.ast.written_refs.set_subst_last(x, k, i);
        }
        Some(p)
    }

    /// The pending rows of the rebuilt overload set `x` are dropped: a
    /// substitution failure records nothing (§18.9.3), and fails the
    /// substitution a key scope records.
    fn drop_written_spec_pending(
        &mut self,
        x: ExprId,
        name: DeclName,
        facts: Option<&crate::overload::adl::AdlFacts>,
    ) {
        self.drop_written_spec_pending_with(x, name, facts, false);
    }

    fn drop_written_spec_pending_with(
        &mut self,
        x: ExprId,
        name: DeclName,
        facts: Option<&crate::overload::adl::AdlFacts>,
        unqual_implicit_member: bool,
    ) {
        let spec_outcome = self.ast.written_refs.take_spec_outcome(x);
        if let Some((w, k)) = self.ast.written_refs.take_subst_pending(x) {
            let pat = *self.ast.written_refs.get(w);
            let unqual_nonmember_syntax =
                pat.qualifier.link() == QualLink::None && pat.flags & REF_MEMBER == 0;
            // The overload resolver can already have consumed the live set.
            // Unqualified implicit-`this` calls use unqualified syntax, not
            // `.`/`->` or class-qualified lookup.
            let naming = if unqual_nonmember_syntax {
                None
            } else {
                self.ast.exprs.member_overload(x).map(|m| m.naming_class).or_else(|| {
                    self.written_expr_qualifier(x).and_then(|n| self.written_nns_class(n))
                })
            };
            let found = self.ast.written_refs.take_last_found(x, x);
            if let Some(i) = self.key_scope_unresolved_lookup(w, k, naming, found) {
                let adl = facts.map(|f| {
                    let set = self.adl_set_of_facts(f);
                    self.ast.written_refs.intern_adl(set)
                });
                let routes = if naming.is_none() {
                    if unqual_implicit_member && unqual_nonmember_syntax && name != DeclName::EMPTY
                    {
                        self.ast.written_refs.note_failed_unqual_member_call(w);
                        Some(self.implicit_member_pattern_routes(w, name))
                    } else {
                        self.failed_pattern_call_routes(w, name, facts)
                    }
                } else {
                    None
                };
                let failed_attempt = self.records_failed_attempt_lookup(k);
                let _ = self.key_scope_update(k, i, |row| {
                    if let Some(adl) = adl {
                        row.adl = Some(adl);
                        if failed_attempt {
                            row.how = RefLookup::Adl;
                        }
                    }
                    if let Some(rs) = routes {
                        row.routes = Some(rs);
                    }
                });
            }
        } else if let Some((w, _)) = spec_outcome {
            self.note_skip_failed_lookup(w);
        }
    }

    /// The call of the rebuilt overload set `callee` (possibly
    /// parenthesized) stays dependent, in a context that is itself a
    /// pattern or a substitution key scope: the set stands for its entry in
    /// the next instantiation (a further node), records a `SUBST_DEPENDENT`
    /// row when the parked outcome carries a key, and records no
    /// specialization row here (§18.9.4, §18.14.2).
    pub(crate) fn written_spec_call_dependent(&mut self, callee: ExprId) {
        let x = self.addr_operand(callee);
        let spec = self.ast.written_refs.take_spec_outcome(x);
        let key = self.ast.written_refs.take_subst_pending(x);
        let Some(w) = spec.map(|p| p.0).or(key.map(|p| p.0)) else {
            return;
        };
        let node = PatternNode::Expr(x);
        self.ast.written_refs.note_pattern_node(node, w);
        self.note_keyed_still_dependent(w, key.map(|p| p.1), node, node);
    }

    /// The main row of the call named `x` that the current instantiation
    /// rebuilds, when its row is a main one ([`Self::note_written_spec_call`]).
    pub(crate) fn written_current_instantiation_call(&self, x: ExprId) -> Option<WrittenRefId> {
        let scope = self.key_scopes.current_instantiation_rebuild.as_ref()?;
        if scope.depth != self.inst.stack.len() {
            return None;
        }
        scope.calls.get(&x).copied()
    }

    /// The call whose rebuilt callee `x` stands for pattern entry `w` in
    /// `spec` was resolved (or failed), after argument-dependent lookup
    /// saw `facts`: the entry gets `Adl`/`Both`, the associated set
    /// (§18.7.4, §18.9.4) and its lookup routes (§18.16, WP-3885), in its
    /// key scope's row as well.
    #[allow(
        clippy::too_many_lines,
        reason = "shared lookup facts for pattern, specialization and keyed calls"
    )]
    pub(crate) fn note_written_spec_call(
        &mut self,
        x: ExprId,
        name: DeclName,
        facts: Option<&crate::overload::adl::AdlFacts>,
    ) {
        let head = self.ast.exprs.get(x).loc();
        let attempts = self.take_expr_attempts(x);
        if let Some(scope) = self.key_scopes.current_instantiation_rebuild.as_mut()
            && scope.depth == self.inst.stack.len()
            && let Some(w) = scope.calls.remove(&x)
        {
            self.note_written_call_lookup(w, x, name, facts);
            self.attach_selection_attempts(
                crate::performer::Performer::written_expr(w, head),
                attempts,
            );
            return;
        }
        let mut p = WrittenPush {
            spec: self.ast.written_refs.take_spec_last(x),
            key: self.ast.written_refs.take_subst_last(x),
        };
        if p.spec.is_none() && p.key.is_none() {
            // Overload resolution failed: the name stays unresolved, but
            // a substitution failure records nothing (§18.9.3).
            if self.inst.stack.is_sfinae() {
                self.drop_written_spec_pending(x, name, facts);
                self.propagate_selection_attempts(attempts);
                return;
            }
            let Some(q) = self.resolve_written_spec(x, None, None, None) else {
                self.propagate_selection_attempts(attempts);
                return;
            };
            let _ = self.ast.written_refs.take_spec_last(x);
            let _ = self.ast.written_refs.take_subst_last(x);
            p = q;
        }
        if let Some(id) = p.spec {
            self.attach_selection_attempts(
                crate::performer::Performer::spec_expr(id, head),
                attempts,
            );
        } else {
            self.propagate_selection_attempts(attempts);
        }
        let (entry, entity, found, cur_how) = match (p.spec, p.key) {
            (Some(id), _) => {
                let r = self.ast.written_refs.spec(id);
                (r.entry, r.entity, r.found, r.how)
            }
            (None, Some((k, i))) => match self.key_scopes.row(k, i) {
                Some(r) => (r.entry, r.entity, r.found, r.how),
                None => return,
            },
            (None, None) => return,
        };
        let (how, set) = match facts.and_then(|f| self.written_call_lookup(entity, found, f)) {
            Some((h, s)) => (h, Some(self.ast.written_refs.intern_adl(s))),
            None => (None, None),
        };
        let eff_how = how.unwrap_or(cur_how);
        let pat = *self.ast.written_refs.get(entry);
        let routes = if pat.qualifier.link() == QualLink::None
            && pat.flags & REF_MEMBER == 0
            && name != DeclName::EMPTY
        {
            if let Some(e) = entity {
                if self.is_member_or_builtin_fn(e) {
                    if self.ast.decls.builtin_id(e).is_some() {
                        Some(self.intern_empty_complete_routes(&[name]))
                    } else {
                        Some(self.implicit_member_pattern_routes(entry, name))
                    }
                } else if self.kind_of(e).is_function() {
                    let winner_key = self.winner_lookup_key(e);
                    let (ord_routes, ord_ok) =
                        if matches!(eff_how, RefLookup::Unqualified | RefLookup::Both) {
                            match self.ast.written_refs.pattern_ord_routes(entry, winner_key) {
                                Some(routes) => (routes.to_vec(), true),
                                None => (Vec::new(), false),
                            }
                        } else {
                            (Vec::new(), true)
                        };
                    let adl_routes = if matches!(eff_how, RefLookup::Adl | RefLookup::Both) {
                        facts
                            .map(|f| self.collect_adl_routes(name, winner_key, &f.assoc))
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    Some(self.intern_nonmember_routes(
                        eff_how,
                        &[name],
                        ord_routes,
                        ord_ok,
                        adl_routes,
                    ))
                } else {
                    None
                }
            } else {
                self.failed_pattern_call_routes(entry, name, facts)
            }
        } else {
            None
        };
        if how.is_none() && set.is_none() && routes.is_none() {
            return;
        }
        if let Some(old) = p.spec {
            let id = self.ast.written_refs.update_spec(old, |r| {
                if let Some(h) = how {
                    r.how = h;
                    // Found only by argument-dependent lookup, which
                    // ignores using-directives ([basic.lookup.argdep]/4).
                    if h == RefLookup::Adl {
                        r.udir = None;
                    }
                }
                if let Some(s) = set {
                    r.adl = Some(s);
                }
                if let Some(rs) = routes {
                    r.routes = Some(rs);
                }
            });
            self.rekey_scope_twin(old, id);
            // The argument-dependent lookup ran at the instantiation
            // (spec/ast.md §18.17.1 case (b)).
            self.set_written_adl_mark(id, facts.map(|f| f.decls));
            self.capture_written_memo_row(id);
        }
        if let Some((k, i)) = p.key {
            let _ = self.key_scope_update(k, i, |r| {
                if let Some(h) = how {
                    r.how = h;
                    if h == RefLookup::Adl {
                        r.udir = None;
                    }
                }
                if let Some(s) = set {
                    r.adl = Some(s);
                }
                if let Some(rs) = routes {
                    r.routes = Some(rs);
                }
            });
        }
    }

    /// The one-candidate call whose callee became `callee` was checked:
    /// `viable`, its arguments converted to the candidate's parameters,
    /// and the row parked for it names the candidate; otherwise the call
    /// failed as a candidate set would, so its name stays unresolved, and
    /// a substitution failure records nothing (§18.9.3, §18.9.4).
    pub(crate) fn finish_single_written_spec(&mut self, callee: ExprId, viable: bool) {
        let Some(i) = self.ovl.single_specs.iter().rposition(|s| s.callee == callee) else {
            return;
        };
        let s = self.ovl.single_specs.remove(i);
        if let Some(target) = s.target {
            self.ast.written_refs.defer_spec_outcome(s.set, s.entry, target);
        }
        if let Some(subst) = s.subst {
            self.ast.written_refs.defer_subst(s.set, s.entry, subst);
        }
        if viable {
            let _ = self.resolve_written_spec(s.set, Some(s.func), Some(s.found), s.naming);
        }
        self.note_written_spec_call(s.set, s.name, s.facts.as_ref());
    }

    /// The calls built since the parked rows numbered `mark` are done:
    /// a row still parked (its call ended before its arguments were
    /// converted, a builtin's or an implicit member call's) names its
    /// candidate (§18.9.4).
    pub(crate) fn finish_single_written_specs(&mut self, mark: usize) {
        while self.ovl.single_specs.len() > mark {
            let Some(s) = self.ovl.single_specs.last() else { return };
            let callee = s.callee;
            self.finish_single_written_spec(callee, true);
        }
    }

    /// The member call of the overloaded member access `x` (named `name`)
    /// succeeded, selecting `d` (found as `f`, naming class `naming`): patches
    /// the entry/spec/subst row, and for an unqualified implicit-`this` call
    /// records its route set (`Complete` when final, `Incomplete` when a
    /// dependent base may affect lookup; spec/ast.md §18.16.1, WP-4789).
    pub(crate) fn resolve_written_member_call(
        &mut self,
        x: ExprId,
        d: DeclId,
        f: DeclId,
        naming: DeclId,
        name: DeclName,
        unqual_implicit: bool,
    ) -> Option<crate::performer::Performer> {
        let head = self.ast.exprs.get(x).loc();
        let pending_entry = self.pending_written_ref(x);
        self.resolve_written_ref(x, d, Some(f), Some(naming));
        if let Some(w) = pending_entry {
            if unqual_implicit && name != DeclName::EMPTY {
                let r = *self.ast.written_refs.get(w);
                if r.role == RefRole::Expr
                    && r.qualifier.link() == QualLink::None
                    && r.flags & REF_MEMBER == 0
                    && r.entity.is_some()
                    && self.ast.written_refs.route_set_id(w).is_none()
                {
                    let rs = self.implicit_member_entry_routes(d, Some(f), name);
                    self.ast.written_refs.set_routes(w, rs);
                }
            }
            return Some(crate::performer::Performer::written_expr(w, head));
        }
        if unqual_implicit
            && name != DeclName::EMPTY
            && let Some(scope) = self.key_scopes.current_instantiation_rebuild.as_mut()
            && scope.depth == self.inst.stack.len()
            && let Some(w) = scope.calls.remove(&x)
        {
            let r = *self.ast.written_refs.get(w);
            if r.role == RefRole::Expr
                && r.qualifier.link() == QualLink::None
                && r.flags & REF_MEMBER == 0
                && r.entity.is_some()
                && self.ast.written_refs.route_set_id(w).is_none()
            {
                let rs = self.implicit_member_entry_routes(d, Some(f), name);
                self.ast.written_refs.set_routes(w, rs);
            }
            return Some(crate::performer::Performer::written_expr(w, head));
        }
        let spec = self.ast.written_refs.take_spec_last(x);
        let key = self.ast.written_refs.take_subst_last(x);
        let spec = if unqual_implicit && name != DeclName::EMPTY {
            self.attach_implicit_member_spec_routes(spec, key, name)
        } else {
            spec
        };
        spec.map(|id| crate::performer::Performer::spec_expr(id, head))
    }

    /// Attaches the implicit-`this` member-call route set to a resolved
    /// specialization and/or substitution-key row when its pattern entry uses
    /// unqualified non-member syntax (spec/ast.md §18.16.1, WP-4789).
    pub(crate) fn attach_implicit_member_spec_routes(
        &mut self,
        spec: Option<SpecRefId>,
        key: Option<(ScopeRef, u32)>,
        name: DeclName,
    ) -> Option<SpecRefId> {
        let entry = match (spec, key) {
            (Some(id), _) => Some(self.ast.written_refs.spec(id).entry),
            (None, Some((k, i))) => self.key_scopes.row(k, i).map(|r| r.entry),
            (None, None) => None,
        };
        let Some(entry) = entry else { return spec };
        let pat = *self.ast.written_refs.get(entry);
        if pat.role != RefRole::Expr
            || pat.qualifier.link() != QualLink::None
            || pat.flags & REF_MEMBER != 0
        {
            return spec;
        }
        let rs = self.implicit_member_pattern_routes(entry, name);
        let mut out_spec = spec;
        if let Some(old) = spec
            && self.ast.written_refs.spec(old).routes.is_none()
        {
            let id = self.ast.written_refs.update_spec(old, |r| {
                r.routes = Some(rs);
            });
            let updated = *self.ast.written_refs.spec(id);
            self.note_spec_row_for_entry(updated.spec, updated.entry, id);
            self.rekey_scope_twin(old, id);
            self.capture_written_memo_row(id);
            out_spec = Some(id);
        }
        if let Some((k, i)) = key
            && self.key_scopes.row(k, i).is_some_and(|r| r.routes.is_none())
        {
            let _ = self.key_scope_update(k, i, |r| {
                r.routes = Some(rs);
            });
        }
        out_spec
    }

    /// The member call of the overloaded member access `x` (named `name`)
    /// failed: its entry stays unresolved, and an unqualified implicit-`this`
    /// member call records an empty `Complete` route set (or `Incomplete` when
    /// a dependent base may affect lookup; spec/ast.md §18.16.1, C1).
    /// The function template-id `x` of a `^^` operand that names no
    /// specialization is failed here too: unqualified, a row of its
    /// substitution has the routes of the pattern's lookup.
    pub(crate) fn fail_written_member_call(
        &mut self,
        x: ExprId,
        name: DeclName,
        unqual_implicit: bool,
    ) {
        let head = self.ast.exprs.get(x).loc();
        let attempts = self.take_expr_attempts(x);
        if let Some(w) = self.pending_written_ref(x) {
            self.written_call_failed(w);
            if unqual_implicit && name != DeclName::EMPTY {
                let r = *self.ast.written_refs.get(w);
                if r.qualifier.link() == QualLink::None && r.flags & REF_MEMBER == 0 {
                    self.ast.written_refs.note_failed_unqual_member_call(w);
                    let rs = if self.has_enclosing_dependent_base() {
                        self.ast.written_refs.intern_routes(&[name], &[], 0)
                    } else {
                        self.intern_empty_complete_routes(&[name])
                    };
                    self.ast.written_refs.set_routes(w, rs);
                }
            }
            self.attach_selection_attempts(
                crate::performer::Performer::written_expr(w, head),
                attempts,
            );
            return;
        }
        if !self.ast.written_refs.has_spec_pending() {
            self.propagate_selection_attempts(attempts);
            return;
        }
        if self.inst.stack.is_sfinae() {
            self.drop_written_spec_pending_with(x, name, None, unqual_implicit);
            self.propagate_selection_attempts(attempts);
            return;
        }
        if let Some(p) = self.resolve_written_spec(x, None, None, None) {
            let _ = self.ast.written_refs.take_spec_last(x);
            let _ = self.ast.written_refs.take_subst_last(x);
            if let Some(id) = p.spec {
                self.attach_selection_attempts(
                    crate::performer::Performer::spec_expr(id, head),
                    attempts,
                );
            } else {
                self.propagate_selection_attempts(attempts);
            }
            if name != DeclName::EMPTY {
                let entry = match (p.spec, p.key) {
                    (Some(id), _) => Some(self.ast.written_refs.spec(id).entry),
                    (None, Some((k, i))) => self.key_scopes.row(k, i).map(|r| r.entry),
                    (None, None) => None,
                };
                if let Some(entry) = entry {
                    let pat = *self.ast.written_refs.get(entry);
                    if pat.qualifier.link() == QualLink::None && pat.flags & REF_MEMBER == 0 {
                        let routes = if unqual_implicit {
                            self.ast.written_refs.note_failed_unqual_member_call(entry);
                            Some(self.implicit_member_pattern_routes(entry, name))
                        } else {
                            self.failed_pattern_call_routes(entry, name, None)
                        };
                        if let Some(old) = p.spec {
                            let id = self.ast.written_refs.update_spec(old, |r| {
                                r.routes = routes;
                            });
                            self.rekey_scope_twin(old, id);
                            self.capture_written_memo_row(id);
                        }
                        if let Some((k, i)) = p.key {
                            let _ = self.key_scope_update(k, i, |r| {
                                r.routes = routes;
                            });
                        }
                    }
                }
            }
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    fn spec_routes_for_entity(
        &mut self,
        w: WrittenRefId,
        r: &kiln_ast::written_refs::WrittenRef,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        naming_class: Option<DeclId>,
    ) -> Option<RouteSetId> {
        // An object-dependent qualifier can name a namespace in the
        // pattern but resolve to a class in this instantiation.
        let routes = match naming_class {
            Some(class) => self.specifier_member_pattern_routes(r, class, entity, found),
            None => self.qualified_pattern_routes(w, entity),
        };
        routes.or_else(|| {
            entity.and_then(|d| {
                if let Some(name) = self.unqualified_function_name(r, d) {
                    Some(self.pattern_function_name_routes(w, self.winner_lookup_key(d), name))
                } else if r.role == RefRole::Expr
                    && r.qualifier.link() == QualLink::None
                    && r.flags & REF_MEMBER == 0
                    && self.is_class_member_fn(d)
                {
                    let name = self.ast.decls.get(self.winner_lookup_key(d)).name();
                    if name == DeclName::EMPTY {
                        None
                    } else {
                        Some(self.implicit_member_pattern_routes(w, name))
                    }
                } else {
                    None
                }
            })
        })
    }

    /// Finds the pattern `WrittenRefId` for an early-resolved template-id
    /// expression `early` (with early target `old`), using the O(1) cache in
    /// `written_walk_prov.early_tid_entries` before scanning `entries`.
    fn pattern_written_ref_for_early_tid(
        &mut self,
        early: ExprId,
        old: DeclId,
    ) -> Option<WrittenRefId> {
        let id = self.cached_primary_written_ref_for_early_tid(early, old, true)?;
        (self.ast.written_refs.get(id).entity == Some(old)).then_some(id)
    }

    fn apply_pattern_udir_to_push(&mut self, w: WrittenRefId, target: DeclId, p: &mut WrittenPush) {
        let udir_key = self.ast.first(self.ast.strip_shadow(target));
        let Some(ud) = self.ast.written_refs.pattern_udir(w, udir_key) else {
            return;
        };
        if let Some(old_id) = p.spec
            && old_id.index() < self.ast.written_refs.spec_len_raw()
        {
            let new_id = self.ast.written_refs.update_spec(old_id, |row| {
                if matches!(
                    row.how,
                    RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified
                ) {
                    row.udir = Some(ud);
                }
            });
            self.rekey_scope_twin(old_id, new_id);
            self.capture_written_memo_row(new_id);
            p.spec = Some(new_id);
        }
        if let Some((k, i)) = p.key {
            let _ = self.key_scope_update(k, i, |row| {
                if matches!(
                    row.how,
                    RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified
                ) {
                    row.udir = Some(ud);
                }
            });
        }
    }

    /// Marks the pattern `WrittenRef` entry of an early-resolved function
    /// template-id default argument `expr` as `REF_DEPENDENT` when attached to
    /// a dependent-typed non-type template parameter, so its per-instantiation
    /// `SubstRef` rows satisfy PCH/BMI key invariants (WP-5027).
    pub(crate) fn mark_retargetable_default_dependent(&mut self, expr: ExprId) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let early = self.addr_operand(expr);
        let Target::Decl(old, _) = self.written_target(early) else {
            return;
        };
        if let Some(w) = self.pattern_written_ref_for_early_tid(early, old) {
            self.ast.written_refs.mark_entry_dependent(w);
        }
    }

    /// Re-arms `spec_pending` for a substituted `UnresolvedLookupExpr` default
    /// argument of an instantiated member template parameter `p` (whose
    /// enclosing class template specialization was instantiated in a PCH
    /// prefix or imported BMI, where transient `spec_pending` is not carried,
    /// WP-5037). Returns `Some(sub_ule)` when it armed `spec_pending` so the
    /// caller can clean up any unconsumed entry on failure.
    pub(crate) fn rearm_carried_member_default_spec(
        &mut self,
        tmpl: DeclId,
        p: DeclId,
        orig_p: DeclId,
        expr: ExprId,
    ) -> Option<ExprId> {
        if !self.records_written_refs() || orig_p == p {
            return None;
        }
        let sub_ule = self.addr_operand(expr);
        if self.ast.exprs.get(sub_ule).kind() != ExprKind::UnresolvedLookupExpr {
            return None;
        }
        if self.ast.written_refs.pending_for(sub_ule).is_some()
            || self.ast.written_refs.pattern_entry(PatternNode::Expr(sub_ule)).is_some()
            || self.ast.written_refs.is_spec_pending(sub_ule)
        {
            return None;
        }
        let kiln_ast::types::ArgView::Expr { expr: pat_expr, .. } =
            self.ast.templates.defaults.get(orig_p)?.view()
        else {
            return None;
        };
        let pat_ule = self.addr_operand(pat_expr);
        let w = self.ast.written_refs.pattern_entry(PatternNode::Expr(pat_ule))?;
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return None;
        }
        let owner = self.ast.written_refs.member_default_spec_owner(p).or_else(|| {
            let idx = self.ast.template_parm(p)?.index;
            let first_t = self.ast.first(tmpl);
            self.ast.redecls_of(first_t).find_map(|r| {
                let info = self.ast.template_info(r)?;
                let plist = self.ast.templates.param_list(info.params);
                let rp = self.ast.lists.iter::<DeclId>(plist.params).nth(idx as usize)?;
                self.ast.written_refs.member_default_spec_owner(rp)
            })
        })?;
        self.ast.written_refs.defer_spec_outcome(sub_ule, w, PendingSpec::Row(owner, None));
        Some(sub_ule)
    }

    /// Records the specialization and keyed rows for a deferred
    /// `UnresolvedLookupExpr` multi-template function template-id default
    /// argument (`ule`) whose parameter type is dependent once `[over.over]`
    /// resolves it to `(d, found)` for a concrete specialization (WP-5035).
    pub(crate) fn note_retargetable_default_resolved(
        &mut self,
        ule: ExprId,
        d: DeclId,
        found: Option<DeclId>,
        naming: Option<DeclId>,
    ) {
        if !self.records_written_refs() {
            return;
        }
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(ule)) else {
            return;
        };
        let mut keys = self.written_row_keys(w, Some(PatternNode::Expr(ule)));
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            keys.key = None;
        }
        if keys.spec.is_none() && keys.key.is_none() {
            return;
        }
        let naming_class = naming.or_else(|| {
            self.ast.templates.expr_nns.get(ule).copied().and_then(|n| self.written_nns_class(n))
        });
        let found = found.filter(|&f| f != d);
        let mut p = self.push_written_spec(w, keys, Some(d), found, naming_class);
        self.apply_pattern_udir_to_push(w, found.unwrap_or(d), &mut p);
    }

    /// Records the specialization and keyed rows for a non-dependent
    /// early-resolved template-id default argument (`expr`) whose parameter
    /// type is dependent when `[over.over]` kept the early specialization
    /// without retargeting (WP-5027).
    pub(crate) fn note_retargetable_default_spec(&mut self, expr: ExprId) {
        if !self.records_written_refs() {
            return;
        }
        let early = self.addr_operand(expr);
        let Target::Decl(old, found) = self.written_target(early) else {
            return;
        };
        let Some(w) = self.pattern_written_ref_for_early_tid(early, old) else {
            return;
        };
        let mut keys = self.written_row_keys(w, Some(PatternNode::Expr(early)));
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            keys.key = None;
        }
        if keys.spec.is_none() && keys.key.is_none() {
            return;
        }
        let naming_class = self
            .ast
            .exprs
            .decl_ref_extra(early)
            .and_then(|x| x.qualifier)
            .and_then(|n| self.written_nns_class(n));
        let old_found = found.filter(|&f| f != old);
        let mut p = self.push_written_spec(w, keys, Some(old), old_found, naming_class);
        self.apply_pattern_udir_to_push(w, old_found.unwrap_or(old), &mut p);
    }

    /// Updates the specialization and keyed rows recorded for early-resolved
    /// template-id `early` when [`Self::retarget_template_id`] resolves it
    /// against its target type to `to` during instantiation (WP-4964, WP-5027).
    pub(crate) fn repoint_written_spec(&mut self, early: ExprId, to: ExprId) {
        let early_peeled = self.written_target_peeled(early);
        let to_operand = self.addr_operand(to);
        let Target::Decl(new, found) = self.written_target(to_operand) else {
            return;
        };
        let new_found = found.filter(|&f| f != new);
        if let Some((w, mut p, naming_class)) =
            self.written_walk_prov.spec_repoints.remove(&early_peeled)
        {
            let r = *self.ast.written_refs.get(w);
            let new_routes = self.spec_routes_for_entity(w, &r, Some(new), new_found, naming_class);
            let udir_key = self.ast.first(self.ast.strip_shadow(new_found.unwrap_or(new)));
            let new_udir = self.ast.written_refs.pattern_udir(w, udir_key);
            if let Some(old_id) = p.spec
                && old_id.index() < self.ast.written_refs.spec_len_raw()
            {
                let new_id = self.ast.written_refs.update_spec(old_id, |row| {
                    row.entity = Some(new);
                    row.found = new_found;
                    row.routes = new_routes;
                    if matches!(
                        row.how,
                        RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified
                    ) {
                        row.udir = new_udir;
                    }
                });
                self.rekey_scope_twin(old_id, new_id);
                self.capture_written_memo_row(new_id);
                p.spec = Some(new_id);
            }
            if let Some((k, i)) = p.key {
                let _ = self.key_scope_update(k, i, |row| {
                    row.entity = Some(new);
                    row.found = new_found;
                    row.routes = new_routes;
                    if matches!(
                        row.how,
                        RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified
                    ) {
                        row.udir = new_udir;
                    }
                });
            }
            let to_peeled = self.written_target_peeled(to_operand);
            if self.ovl.template_id_refs.contains_key(&to_peeled) {
                self.written_walk_prov.spec_repoints.insert(to_peeled, (w, p, naming_class));
            }
            return;
        }
        // A shared non-dependent early-resolved template-id inside a template
        // body retargeted by a dependent target type (e.g. a dependent NTTP
        // argument or variable initializer) has no prior `spec_repoints` row;
        // record the specialization / keyed row now when it differs (WP-5027).
        let Target::Decl(old, _) = self.written_target(early) else {
            return;
        };
        if old == new {
            return;
        }
        let Some(w) = self.pattern_written_ref_for_early_tid(early, old) else {
            return;
        };
        if let Some(cap) = self.nttp_resolve.capture.last_mut()
            && self.inst.stack.len() == cap.inst_depth
        {
            cap.retargeted_spec = true;
        }
        let mut keys = self.written_row_keys(w, Some(PatternNode::Expr(early)));
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            keys.key = None;
        }
        if keys.spec.is_none() && keys.key.is_none() {
            return;
        }
        let naming_class = self
            .ast
            .exprs
            .decl_ref_extra(early)
            .and_then(|x| x.qualifier)
            .and_then(|n| self.written_nns_class(n));
        let mut p = self.push_written_spec(w, keys, Some(new), new_found, naming_class);
        self.apply_pattern_udir_to_push(w, new_found.unwrap_or(new), &mut p);
        let to_peeled = self.written_target_peeled(to_operand);
        if self.ovl.template_id_refs.contains_key(&to_peeled) {
            self.written_walk_prov.spec_repoints.insert(to_peeled, (w, p, naming_class));
        }
    }

    /// Records that pattern entry `w` named `entity` (found as `found`)
    /// for `keys`.
    fn push_written_spec(
        &mut self,
        w: WrittenRefId,
        keys: RowKeys,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        naming_class: Option<DeclId>,
    ) -> WrittenPush {
        let r = *self.ast.written_refs.get(w);
        let routes = self.spec_routes_for_entity(w, &r, entity, found, naming_class);
        self.push_written_spec_with(w, keys, entity, found, 0, None, naming_class, None, routes)
    }

    /// [`Self::push_written_spec`] with a dependent operator's facts
    /// (spec/ast.md §18.13.6): `flags` (`REWRITTEN`, `REVERSED`,
    /// `SPEC_BUILTIN`, which makes the row entity-less and `how`
    /// `Builtin`), `how` (`Member` for a member function, `Adl` or `Both`
    /// from ADL; `None`: as for a name), `naming_class` for member/qualified
    /// class lookups, `adl` (the associated set when ADL ran), and `routes`
    /// (looked-up names and routes; §18.16, WP-3885). The row
    /// goes to the per-specialization table under `keys.spec` and to the key
    /// scope `keys.key` (spec/ast.md §18.14.3), where an unresolved name
    /// fails the substitution instead.
    #[allow(clippy::too_many_arguments, reason = "row fields")]
    pub(crate) fn push_written_spec_with(
        &mut self,
        w: WrittenRefId,
        keys: RowKeys,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        flags: u8,
        how: Option<RefLookup>,
        naming_class: Option<DeclId>,
        adl: Option<AdlSet>,
        routes: Option<RouteSetId>,
    ) -> WrittenPush {
        self.push_written_spec_with_credit(
            w,
            keys,
            entity,
            found,
            flags,
            how,
            naming_class,
            adl,
            routes,
            true,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "row fields plus provenance, routes, and attempt links"
    )]
    pub(crate) fn push_written_spec_with_credit(
        &mut self,
        w: WrittenRefId,
        keys: RowKeys,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        flags: u8,
        how: Option<RefLookup>,
        naming_class: Option<DeclId>,
        adl: Option<AdlSet>,
        routes: Option<RouteSetId>,
        credit: bool,
    ) -> WrittenPush {
        let r = *self.ast.written_refs.get(w);
        let builtin = flags & SPEC_BUILTIN != 0;
        let (entity, found) = if builtin { (None, None) } else { (entity, found) };
        let found = found.filter(|&d| Some(d) != entity);
        if keys.key.is_none()
            && let Some(set) = &adl
        {
            self.note_skip_repeat_candidates(w, |_| set.clone());
        }
        if keys.spec.is_none() && keys.key.is_none() {
            let concrete = entity.is_some() || builtin;
            if concrete && self.has_covered_written_row(w, entity, found, builtin) {
                return WrittenPush::default();
            }
            if concrete {
                self.note_skip_uncovered_binding(w, entity, found, builtin);
            }
            if concrete && let Some((owner, frame)) = keys.miss {
                self.record_written_spec_miss(owner, r.range.lo, frame);
            } else {
                self.finish_missing_spec_row(Some(w), r.range.lo, concrete);
            }
            return WrittenPush::default();
        }
        let flags = (r.flags & REF_MEMBER)
            | flags
            | if entity.is_none() && !builtin { REF_UNRESOLVED } else { 0 };
        let adl_id = adl.map(|set| self.ast.written_refs.intern_adl(set));
        let mut row = SpecRef {
            entry: w,
            // A keyed row alone drops the specialization (`SubstRef::of_spec`).
            spec: keys.spec.unwrap_or(self.ast.tu),
            entity,
            found,
            adl: adl_id,
            routes,
            udir: None,
            naming_class: None,
            flags,
            how: RefLookup::None,
            unkeyed: 0,
        };
        row.how = if builtin { RefLookup::Builtin } else { row.default_how(&r) };
        if let Some(h) = how
            && entity.is_some()
        {
            row.how = h;
        }
        if let Some(e) = entity
            && self.ast.decls.builtin_id(e).is_some()
            && matches!(row.how, RefLookup::Unqualified | RefLookup::Qualified)
        {
            row.how = RefLookup::Builtin;
        }
        if entity.is_some()
            && !builtin
            && matches!(row.how, RefLookup::Member | RefLookup::Qualified)
            && let Some(nc) = naming_class
            && matches!(
                self.kind_of(nc),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        {
            row.naming_class = Some(self.ast.first(nc));
        }
        // The using-directive ordinary lookup at the definition found the
        // selected declaration through (§18.9.1).
        if let Some(e) = entity
            && matches!(row.how, RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified)
        {
            let key = self.ast.first(self.ast.strip_shadow(row.found.unwrap_or(e)));
            row.udir = self.ast.written_refs.pattern_udir(w, key);
        }
        let key = match keys.key {
            Some(k) if entity.is_none() && !builtin && !self.key_scope_accepts_unresolved(k) => {
                self.key_scope_poison(k);
                None
            }
            Some(k) => {
                self.key_scope_push_credit(k, SubstRef::of_spec(&row), credit).map(|i| (k, i))
            }
            None => None,
        };
        #[cfg(debug_assertions)]
        if let Some(d) = entity
            && !builtin
            && !matches!(
                r.role,
                RefRole::Redecl
                    | RefRole::SpecTarget
                    | RefRole::UsingDecl
                    | RefRole::UsingDirective
                    | RefRole::NamespaceAlias
                    | RefRole::Label
                    | RefRole::Elaborated
            )
        {
            self.audit_named_row_target(d, r.range.lo);
        }
        if key.is_none() && (entity.is_some() || builtin) {
            self.note_skip_uncovered_binding(w, entity, found, builtin);
        }
        let spec = keys.spec.map(|_| {
            // A `Skip` repeat records no key: a row it adds (one a
            // redeclaration since the first run makes visible) keeps its
            // unkeyed mark and is also linked, at close, to the key it
            // repeats (§18.14.12).
            let skip_owner = key.is_none()
                && self.written_key_scope().is_none()
                && self.written_key_owner().is_some();
            if let Some(kind) = keys.template_kind
                && key.is_none()
                && !self.has_covered_written_row(w, entity, found, builtin)
            {
                row.unkeyed = kind.bit();
            }
            let id = self.ast.written_refs.push_spec(row);
            self.note_spec_row_for_entry(row.spec, row.entry, id);
            if let Some(kind) = keys.template_kind
                && (entity.is_some() || builtin)
            {
                // A made-by row (§18.14.12): linked to the key its run
                // commits, else marked.
                self.ast.written_refs.note_template_keyed_spec(id, kind);
                if row.unkeyed == 0 || skip_owner {
                    self.note_key_scope_twin(key.map(|(scope, _)| scope), id, kind);
                }
            }
            self.capture_written_memo_row(id);
            id
        });
        WrittenPush { spec, key }
    }

    /// Records keyed rows (and active-attempt reach) for any dependent
    /// qualifier component of still-dependent rebuilt type `r` whose prefix
    /// actually bound during this substitution step (e.g., `Sel<0>::Inner` or
    /// `Sel<0>::Mem::Tm` in `Sel<I>::Mem::template Tm<U>::type` during
    /// explicit-argument substitution; WP-4670 PR 5 F6).
    pub(crate) fn note_written_spec_still_dependent_qualifiers(
        &mut self,
        w: WrittenRefId,
        key: Option<ScopeRef>,
        r: QualType,
    ) {
        use kiln_ast::types::TypeView;
        let nns = match self.ast.types.view(r.ty()) {
            TypeView::DependentName { nns, .. }
            | TypeView::DependentTemplateSpecialization { nns, .. } => Some(nns),
            _ => None,
        };
        self.note_written_spec_still_dependent_nns(w, key, nns);
    }

    /// Walks `(w.qualifier, nns)` from right to left and records each dependent
    /// qualifier component during a still-dependent carry:
    /// - if the substituted NNS component bound during this step, marks it as a
    ///   reached attempt lookup (fail-closed if no key records it) and pushes
    ///   its concrete keyed row when `key` is recording;
    /// - if the substituted NNS component remains dependent, pushes a
    ///   `SUBST_DEPENDENT` keyed row when `key` is recording (spec/ast.md
    ///   §18.14.2, WP-4843).
    pub(crate) fn note_written_spec_still_dependent_nns(
        &mut self,
        w: WrittenRefId,
        key: Option<ScopeRef>,
        nns: Option<NnsId>,
    ) {
        let mut link = self.last_component_entry(w, nns);
        let mut cur = nns;
        for _ in 0..64 {
            let (QualLink::Entry(qid), Some(c)) = (link.link(), cur) else { return };
            let q = *self.ast.written_refs.get(qid);
            let relooked = self.templ.relooked_nns.contains(&c);
            if (q.entity.is_none() && q.flags & REF_DEPENDENT != 0) || relooked {
                let root = self.relooked_root(qid).filter(|_| relooked);
                let prefix_cls =
                    self.ast.types.nns_prefix(c).and_then(|p| self.written_nns_class(p));
                let bound = match self.ast.types.nns_view(c) {
                    Nns::Namespace { ns, .. } => Some((Some(ns), None)),
                    Nns::NamespaceAlias { alias, .. } => Some((Some(alias), None)),
                    Nns::Type { ty, .. } => match self.written_type_entity(ty, 0) {
                        Some((d, f)) => {
                            let f =
                                f.or_else(|| self.nns_using_shadow_for(&q, d, prefix_cls, None));
                            Some((Some(d), f))
                        }
                        None if self.ast.types.is_dependent(ty) => None,
                        None => Some((None, None)),
                    },
                    Nns::Identifier { .. } | Nns::Splice(_) => None,
                    Nns::Global => Some((None, None)),
                };
                if let Some((entity, found)) = bound {
                    if !relooked || q.flags & REF_DEPENDENT != 0 || entity != q.entity {
                        self.note_attempted_written_lookup(qid);
                        self.note_verifier_carried_bound_qual(qid);
                        if let Some(k) = key {
                            let qual_keys = RowKeys {
                                spec: None,
                                key: Some(k),
                                miss: None,
                                template_kind: None,
                            };
                            match root {
                                Some(r) => {
                                    self.push_written_spec_root(r, qual_keys, entity, found);
                                }
                                None => {
                                    self.push_written_spec(
                                        qid, qual_keys, entity, found, prefix_cls,
                                    );
                                }
                            }
                        }
                    }
                } else if q.entity.is_none()
                    && q.flags & REF_DEPENDENT != 0
                    && let Some(k) = key
                {
                    self.push_keyed_still_dependent(qid, k);
                }
            }
            link = q.qualifier;
            cur = self.ast.types.nns_prefix(c);
        }
    }

    /// Recovers the `UsingShadow` through which an unqualified dependent
    /// qualifier component (`using typename T::In;` followed by `In::k`,
    /// WP-4825, WP-4837) resolved to `entity`.
    ///
    /// Walks enclosing class specializations from innermost outward starting
    /// at `spec` (if present), and—only if no enclosing class on that chain
    /// declares `entity`'s name locally—falls back through active instantiation
    /// frames (`inst.stack.frames`, innermost first, checking `f.entity` then
    /// `f.template`) for callers where `spec` is `None` (such as
    /// `note_written_spec_still_dependent_nns`).
    ///
    /// Lookup is tri-state (`Found` / `BlockedByLocalDecl` / `NotDeclared`):
    /// encountering any class that declares `entity`'s name locally stops the
    /// search immediately—returning `Some(shadow)` if a local `UsingShadow`
    /// targets `entity`, or `None` without continuing to outer instantiation
    /// frames if the local declaration is a non-shadow or shadows a different
    /// target (`[basic.lookup.unqual]`, `[namespace.udecl]`). Direct, PCH, and
    /// BMI replays therefore agree without transient side maps.
    pub(crate) fn nns_using_shadow_for(
        &self,
        q: &kiln_ast::written_refs::WrittenRef,
        entity: DeclId,
        prefix_cls: Option<DeclId>,
        spec: Option<DeclId>,
    ) -> Option<DeclId> {
        #[derive(Clone, Copy)]
        enum ChainLookup {
            Found(DeclId),
            BlockedByLocalDecl,
            NotDeclared,
        }

        if prefix_cls.is_some()
            || q.qualifier.link() != QualLink::None
            || q.flags & REF_MEMBER != 0
            || q.is_pack_index_qualifier()
        {
            return None;
        }
        let name = self.ast.decls.get(entity).name();
        if name == DeclName::EMPTY {
            return None;
        }
        let target = self.ast.first(entity);
        let lookup_chain = |start: DeclId| -> ChainLookup {
            let mut cur = Some(start);
            for _ in 0..16 {
                let Some(d) = cur else { break };
                if kiln_ast::assoc::is_class_kind(self.kind_of(d)) {
                    let cls = self.ast.definition(d).unwrap_or(d);
                    let local = self.ast.lookup_local(cls, name);
                    if !local.is_empty() {
                        return match local.iter().find(|&s| {
                            self.kind_of(s) == DeclKind::UsingShadow
                                && self.ast.first(self.ast.strip_shadow(s)) == target
                        }) {
                            Some(shadow) => ChainLookup::Found(shadow),
                            None => ChainLookup::BlockedByLocalDecl,
                        };
                    }
                }
                cur = self.ast.decls.get(d).ctx();
            }
            ChainLookup::NotDeclared
        };
        if let Some(s) = spec {
            match lookup_chain(s) {
                ChainLookup::Found(shadow) => return Some(shadow),
                ChainLookup::BlockedByLocalDecl => return None,
                ChainLookup::NotDeclared => {}
            }
        }
        for f in self.inst.stack.frames.iter().rev() {
            for start in [f.entity, f.template] {
                match lookup_chain(start) {
                    ChainLookup::Found(shadow) => return Some(shadow),
                    ChainLookup::BlockedByLocalDecl => return None,
                    ChainLookup::NotDeclared => {}
                }
            }
        }
        None
    }

    /// What the substituted qualifier component `c` names: the entity and
    /// the declaration found for it. `None` while it is still dependent.
    fn written_nns_entity(&self, c: NnsId) -> Option<(Option<DeclId>, Option<DeclId>)> {
        Some(match self.ast.types.nns_view(c) {
            Nns::Namespace { ns, .. } => (Some(ns), None),
            Nns::NamespaceAlias { alias, .. } => (Some(alias), None),
            Nns::Type { ty, .. } => match self.written_type_entity(ty, 0) {
                Some((d, f)) => (Some(d), f),
                None if self.ast.types.is_dependent(ty) => return None,
                None => (None, None),
            },
            // Still dependent: resolved by a later instantiation.
            Nns::Identifier { .. } | Nns::Splice(_) => return None,
            Nns::Global => (None, None),
        })
    }

    /// Records the row of the template-id `F<A>` of `p->S::F<A>::~Q()` (type
    /// `was` at `at` in the pattern) in this instantiation, as component `n`
    /// names it in the `S` of the object's class (WP-5792). Nothing in a quiet
    /// window ([`Self::replay_alias_key_root`]): no deduction gives its row to a
    /// specialization there (WP-6274).
    pub(crate) fn note_written_spec_dtor_template_id(&mut self, was: QualType, at: Loc, n: NnsId) {
        if !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let node = PatternNode::Type(was.without_quals(), at);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else { return };
        let Some((entity, found)) = self.written_nns_entity(n) else { return };
        let keys = self.written_row_keys(w, Some(node));
        let naming = self.ast.types.nns_prefix(n).and_then(|p| self.written_nns_class(p));
        self.push_written_spec(w, keys, entity, found, naming);
    }

    /// A lookup of the pseudo-destructor `pattern`, `p->S::F::~Q()`, failed
    /// in the class of the object ([`Self::note_written_dtor_qualifier_stop`]
    /// for a component of `S`): the template-id `F<A>` or `~Q<A>` (type `was`
    /// at `at` in the pattern) in `S`, which names `done` there. `found`: the
    /// template, if only its specialization cannot be used (WP-6274).
    pub(crate) fn note_written_dtor_template_id_stop(
        &mut self,
        pattern: ExprId,
        (was, at): (QualType, Loc),
        done: NnsId,
        found: Option<DeclId>,
    ) {
        let node = PatternNode::Type(was.without_quals(), at);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else { return };
        let last = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) == Some(w);
        let scope_of = if last { self.written_dtor_scope_entry(w, pattern) } else { w };
        self.note_written_relook_stop(w, scope_of, node, Some(done), found);
    }

    /// The lookup of a component of `S` in the pseudo-destructor `pattern`,
    /// `p->S::F::~Q()`, failed in the class of the object, after the
    /// components `done` (`None`: the first one failed); `found`: what it
    /// found and cannot use. The definition resolved these names, so their
    /// entries are not dependent and no account of a key misses their rows
    /// (WP-6274).
    pub(crate) fn note_written_dtor_qualifier_stop(
        &mut self,
        pattern: ExprId,
        done: Option<NnsId>,
        found: Option<DeclId>,
    ) {
        let node = PatternNode::Expr(pattern);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else { return };
        let mut entries = Vec::new();
        let mut link =
            self.ast.written_refs.get(self.written_dtor_scope_entry(w, pattern)).qualifier;
        while let QualLink::Entry(q) = link.link() {
            entries.push(q);
            link = self.ast.written_refs.get(q).qualifier;
        }
        let mut formed = 0;
        let mut cur = done;
        while let Some(c) = cur {
            formed += 1;
            cur = self.ast.types.nns_prefix(c);
        }
        if let Some(&stop) = entries.iter().rev().nth(formed) {
            self.note_written_relook_stop(stop, stop, node, done, found);
        }
    }

    /// The key rows of a failed lookup of entry `w` in what the object's
    /// class has for its qualifier: `w` unresolved, and the components
    /// `done` before `scope_of`. Outside a key a failed substitution has no
    /// rows (§18.9.3).
    fn note_written_relook_stop(
        &mut self,
        w: WrittenRefId,
        scope_of: WrittenRefId,
        node: PatternNode,
        done: Option<NnsId>,
        found: Option<DeclId>,
    ) {
        if !self.inst.stack.is_sfinae() {
            return;
        }
        let keys = self.written_row_keys(w, Some(node));
        let Some(k) = keys.key else {
            self.note_skip_failed_lookup(w);
            return;
        };
        let naming = match done {
            Some(n) => self.written_nns_class(n),
            None => self.relooked_root(w).map(|r| r.class),
        };
        let _ = self.key_scope_unresolved_lookup(w, k, naming, found);
        let keys = RowKeys { spec: None, key: Some(k), miss: None, template_kind: None };
        self.note_written_spec_qualifiers(scope_of, keys, done);
    }

    /// Records the row of the first qualifier component of the member access
    /// `pattern` in this instantiation, when the object's class has the name
    /// too and it names what the definition found (`c`). The name was not found
    /// where the expression is, so the row has no route and no
    /// using-directive ([basic.lookup.qual.general]/2-3; spec/ast.md
    /// §18.9.1, WP-5792).
    pub(crate) fn note_written_spec_root_in_class(&mut self, pattern: ExprId, c: NnsId) {
        let node = PatternNode::Expr(pattern);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else { return };
        let (Some(root), Some((Some(entity), f))) =
            (self.written_walk_prov.relooked_root, self.written_nns_entity(c))
        else {
            return;
        };
        let keys = self.written_row_keys(w, Some(node));
        if keys.spec.is_none() && keys.key.is_none() {
            return;
        }
        self.push_written_spec_root(root, keys, Some(entity), f);
    }

    /// Remembers that the first name of the qualifier written before the name
    /// of `node`, of a member access or a destructor name, was looked up in
    /// `class`, the class of the object
    /// ([`crate::lookup::RelookedRootName`]).
    pub(crate) fn note_relooked_root(&mut self, node: PatternNode, class: Option<DeclId>) {
        if !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let refs = &self.ast.written_refs;
        let mut root = None;
        let mut link = refs.pattern_entry(node).map(|w| refs.get(w).qualifier.link());
        while let Some(QualLink::Entry(q)) = link {
            root = Some(q);
            link = Some(refs.get(q).qualifier.link());
        }
        self.written_walk_prov.relooked_root = root.zip(class).map(|(entry, class)| {
            crate::lookup::RelookedRootName { entry, class: self.ast.first(class) }
        });
    }

    /// The name of [`Self::note_relooked_root`] was found and cannot be used.
    pub(crate) fn note_relooked_root_failure(&mut self) {
        if let Some(r) = self.written_walk_prov.relooked_root {
            self.note_written_relooked_failure(r.entry);
        }
    }

    /// The entry that names the last component of `nns`, the qualifier of entry
    /// `w`. That is the one written before `w`, but for the `~W` of
    /// `t.N::template W<int>::~W()`: the `W` before it is no part of `nns`, which
    /// has the names from the first one of the access on.
    fn last_component_entry(
        &self,
        w: WrittenRefId,
        nns: Option<NnsId>,
    ) -> kiln_ast::written_refs::RefQualifier {
        let refs = &self.ast.written_refs;
        let last = refs.get(w).qualifier;
        let Some(root) = self.written_walk_prov.relooked_root else { return last };
        let mut entries = 0;
        let (mut link, mut first) = (last, None);
        while let QualLink::Entry(q) = link.link() {
            entries += 1;
            first = Some(q);
            link = refs.get(q).qualifier;
        }
        let mut cur = nns;
        while let Some(c) = cur {
            entries -= 1;
            cur = self.ast.types.nns_prefix(c);
        }
        match last.link() {
            QualLink::Entry(q) if first == Some(root.entry) && entries == 1 => {
                refs.get(q).qualifier
            }
            _ => last,
        }
    }

    /// What the access being rebuilt looked up for `w`, if `w` is the first
    /// name of its qualifier and the class of the object was searched.
    fn relooked_root(&self, w: WrittenRefId) -> Option<crate::lookup::RelookedRootName> {
        self.written_walk_prov.relooked_root.filter(|r| r.entry == w)
    }

    /// Records that the first name of a member access's qualifier named
    /// `entity` in the class of the object: `how=member`, and that class is
    /// the naming class, also where a base has the name. No route leads to
    /// it.
    fn push_written_spec_root(
        &mut self,
        r: crate::lookup::RelookedRootName,
        keys: RowKeys,
        entity: Option<DeclId>,
        found: Option<DeclId>,
    ) {
        self.push_written_spec_with(
            r.entry,
            keys,
            entity,
            found,
            0,
            Some(RefLookup::Member),
            Some(r.class),
            None,
            None,
        );
    }

    /// The dependent components of entry `w`'s qualifier, paired from the
    /// right with the components of the substituted `nns`: each names
    /// what its substituted component names (§18.9.4).
    fn note_written_spec_qualifiers(&mut self, w: WrittenRefId, keys: RowKeys, nns: Option<NnsId>) {
        let mut link = self.last_component_entry(w, nns);
        let mut cur = nns;
        for _ in 0..64 {
            let (QualLink::Entry(qid), Some(c)) = (link.link(), cur) else { return };
            let q = *self.ast.written_refs.get(qid);
            // A component formed again from the object's class (`acme` of
            // `t.acme::B::f()`, resolved at the definition): a row when it
            // names something else now (§18.9.1).
            let relooked = self.templ.relooked_nns.contains(&c);
            if (q.entity.is_none() && q.flags & REF_DEPENDENT != 0) || relooked {
                let root = self.relooked_root(qid).filter(|_| relooked);
                let prefix_cls =
                    self.ast.types.nns_prefix(c).and_then(|p| self.written_nns_class(p));
                let Some((entity, mut found)) = self.written_nns_entity(c) else { return };
                if let Some(d) = entity
                    && found.is_none()
                    && root.is_none()
                    && matches!(self.ast.types.nns_view(c), Nns::Type { .. })
                {
                    found = self.nns_using_shadow_for(&q, d, prefix_cls, keys.spec);
                }
                if !relooked || q.flags & REF_DEPENDENT != 0 || entity != q.entity {
                    match root {
                        Some(r) => self.push_written_spec_root(r, keys, entity, found),
                        None => {
                            self.push_written_spec(qid, keys, entity, found, prefix_cls);
                        }
                    }
                }
            }
            link = q.qualifier;
            cur = self.ast.types.nns_prefix(c);
        }
    }

    /// Remembers the naming class of the non-overloaded member or
    /// qualified-member expression `e` when pattern nodes are recorded
    /// (one branch when recording is off).
    #[inline]
    pub(crate) fn note_last_naming(&mut self, e: ExprId, naming: DeclId) {
        if self.ast.written_refs.has_pattern_nodes() {
            let first = self.ast.first(naming);
            self.ast.written_refs.set_last_naming(e, first);
        }
    }

    /// Remembers the found-but-unusable declaration of recovery or overload
    /// expression `e` when pattern nodes are recorded (WP-4704, WP-4705).
    #[inline]
    pub(crate) fn note_last_found(&mut self, e: ExprId, found: DeclId) {
        if self.ast.written_refs.has_pattern_nodes() {
            let first = self.ast.first(found);
            self.ast.written_refs.set_last_found(e, first);
        }
    }

    /// Builds a recovery expression and records `found` on it when inside a
    /// failed-attempt key scope so its `(unresolved)` row carries `found=`.
    pub(crate) fn recover_unusable_decl(
        &mut self,
        kids: &[ExprId],
        loc: Loc,
        found: DeclId,
    ) -> ExprId {
        let r = self.recover_err(kids, loc);
        if self.ast.written_refs.subst_keys_on() && self.in_failed_attempt_scope() {
            self.note_last_found(r, found);
        }
        r
    }

    /// Records a failure position on the active failed-attempt key scope for
    /// pattern expression `pattern` (`PatternNode::Expr`).
    #[inline]
    pub(crate) fn note_written_expr_attempt_failure(&mut self, pattern: ExprId) {
        if !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        if let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) {
            self.note_written_attempt_failure(w);
        }
    }

    /// Records a failure position on the active failed-attempt key scope for
    /// pattern operator expression `pattern` (`PatternNode::Oper`).
    #[inline]
    pub(crate) fn note_written_oper_attempt_failure(&mut self, pattern: ExprId) {
        if !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        if let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Oper(pattern, 0)) {
            self.note_written_attempt_failure(w);
        }
    }

    /// Records a failure position on the active failed-attempt key scope for
    /// pattern call `call` with pattern callee `pat_callee`. Prefers the
    /// callee's dependent entry (`f(...)`, `T::f(...)`, `t.f(...)`), falling
    /// back to the call's dependent `operator()` entry (`t(...)`).
    #[inline]
    pub(crate) fn note_written_call_attempt_failure(&mut self, call: ExprId, pat_callee: ExprId) {
        if !self.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let inner = self.ignore_parens(pat_callee);
        if let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(inner)) {
            self.note_written_attempt_failure(w);
        } else if let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Oper(call, 0)) {
            self.note_written_attempt_failure(w);
        }
    }

    /// True when `note_written_spec_expr` will record a failed-attempt
    /// `(unresolved)` row for `pattern` with at least a `naming_class` or
    /// `found` declaration (WP-4704 fail-closed backstop).
    pub(crate) fn has_unresolved_expr_evidence(
        &self,
        pattern: ExprId,
        rebuilt: ExprId,
        fallback_nns: Option<NnsId>,
    ) -> bool {
        if !self.ast.written_refs.has_pattern_nodes() || !self.in_failed_attempt_scope() {
            return false;
        }
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(pattern)) else {
            return false;
        };
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return false;
        }
        let peeled = self.written_target_peeled(rebuilt);
        if self.ast.written_refs.peek_last_found(rebuilt, peeled).is_some() {
            return true;
        }
        let nns = self.written_expr_qualifier(rebuilt).or(fallback_nns);
        let naming = self
            .ast
            .written_refs
            .peek_last_naming(rebuilt, peeled)
            .or_else(|| nns.and_then(|n| self.written_nns_class(n)));
        naming.is_some_and(|d| {
            matches!(
                self.kind_of(d),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        })
    }

    /// The class named by `nns` when it is a type specifier naming a class.
    pub(crate) fn written_nns_class(&self, nns: NnsId) -> Option<DeclId> {
        match self.ast.types.nns_view(nns) {
            Nns::Type { ty, .. } => self.ast.types.as_record(ty),
            _ => None,
        }
    }

    /// Peels implicit casts, constant wrappers and parens around `e` as
    /// [`Sema::written_target`] does, to match [`WrittenRefs::take_last_naming`].
    pub(crate) fn written_target_peeled(&self, mut e: ExprId) -> ExprId {
        let exprs = &self.ast.exprs;
        for _ in 0..16 {
            match exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr | ExprKind::ParenExpr => {
                    e = exprs.operand(e);
                }
                _ => return e,
            }
        }
        e
    }

    /// The nested-name-specifier of a rebuilt name expression `e`.
    pub(crate) fn written_expr_qualifier(&self, mut e: ExprId) -> Option<NnsId> {
        let exprs = &self.ast.exprs;
        for _ in 0..16 {
            match exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr | ExprKind::ParenExpr => {
                    e = exprs.operand(e);
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    return exprs
                        .decl_ref_extra(e)
                        .and_then(|x| x.qualifier)
                        .or_else(|| self.ast.templates.expr_nns.get(e).copied());
                }
                _ => return self.ast.templates.expr_nns.get(e).copied(),
            }
        }
        None
    }

    /// True when the context being built is itself a template pattern (a
    /// generic lambda's call operator rebuilt inside an instantiation),
    /// whose overload sets are resolved by its own instantiations. For a
    /// key scope alone or a concrete alias, the context the scope opened in
    /// is the substitution's own (spec/ast.md §18.14.3).
    fn written_ctx_dependent(&self, keys: RowKeys) -> bool {
        let c = self.ctx;
        if keys.key.is_some_and(|k| self.key_scopes.records_in_home_ctx(k, c, keys.spec.is_some()))
        {
            return false;
        }
        self.ast.decls.get(c).flags().contains(DeclFlags::DEPENDENT_CTX)
            || self.ast.described_template(c).is_some()
            || matches!(self.kind_of(c), DeclKind::FunctionTemplate)
    }

    /// The per-specialization and token-less tables' mark at the start of a
    /// SFINAE frame (`None` when nothing is recorded).
    #[inline]
    pub(crate) fn written_spec_mark(&self) -> Option<SpecRowsMark> {
        self.records_written_refs().then(|| SpecRowsMark {
            specs: self.ast.written_refs.spec_mark(),
            token_less: self.ast.written_refs.token_less_mark(),
            deduced: self.key_scopes.deduced_records.len() as u32,
        })
    }

    /// A SFINAE frame of template `ft` ended (`failed`: with a
    /// substitution failure): the entries it recorded for `ft` itself
    /// are dropped, and on failure those for the specializations of `ft`
    /// it formed; what nested instantiations recorded stays (§18.9.3).
    /// A deduction's default template argument keeps its own on success
    /// until the deduction ends ([`Self::end_written_spec_deduction`]).
    pub(crate) fn end_written_spec_sfinae(&mut self, mark: SpecRowsMark, ft: DeclId, failed: bool) {
        let SpecRowsMark { specs: smark, token_less: tlmark, deduced } = mark;
        let ft = self.ast.first(ft);
        self.settle_deduced_records(deduced, ft, None);
        let should_drop = |k: DeclId| {
            self.ast.first(k) == ft
                || (failed
                    && self.ast.spec_info(k).is_some_and(|(_, i)| self.ast.first(i.template) == ft))
        };
        let drop: Vec<DeclId> = self
            .ast
            .written_refs
            .spec_keys_since(smark)
            .into_iter()
            .filter(|&k| should_drop(k))
            .collect();
        let tl_drop: Vec<DeclId> = self
            .ast
            .written_refs
            .token_less_keys_since(tlmark)
            .into_iter()
            .filter(|&k| should_drop(k))
            .collect();
        if !drop.is_empty() {
            self.ast.written_refs.drop_specs_since(smark, |k| drop.contains(&k));
        }
        if !tl_drop.is_empty() {
            self.ast.written_refs.drop_token_less_since(tlmark, |k| tl_drop.contains(&k));
        }
    }

    /// The deduction of function template `ft` that began at `mark`
    /// ended, forming `spec` (`None`: it failed). The rows its default
    /// template arguments recorded, keyed by `ft` while the
    /// specialization did not exist yet, become `spec`'s. A failed
    /// deduction's rows are dropped and its attempt can report a miss
    /// (§18.9.3).
    pub(crate) fn end_written_spec_deduction(
        &mut self,
        mark: SpecRowsMark,
        ft: DeclId,
        spec: Option<DeclId>,
    ) {
        let SpecRowsMark { specs: smark, token_less: tlmark, deduced } = mark;
        let ft = self.ast.first(ft);
        self.settle_deduced_records(deduced, ft, spec);
        if spec.is_some() {
            self.note_accepted_default_miss(ft, smark);
        }
        let own: Vec<DeclId> = self
            .ast
            .written_refs
            .spec_keys_since(smark)
            .into_iter()
            .filter(|&k| self.ast.first(k) == ft)
            .collect();
        if !own.is_empty() {
            match spec {
                Some(s) => {
                    for k in own {
                        self.ast.written_refs.rekey_specs_since(smark, k, s);
                    }
                }
                None => self.ast.written_refs.drop_specs_since(smark, |k| own.contains(&k)),
            }
        }
        let tl_own: Vec<DeclId> = self
            .ast
            .written_refs
            .token_less_keys_since(tlmark)
            .into_iter()
            .filter(|&k| self.ast.first(k) == ft)
            .collect();
        if !tl_own.is_empty() {
            match spec {
                Some(s) => {
                    for k in tl_own {
                        self.ast.written_refs.rekey_token_less_since(tlmark, k, s);
                    }
                }
                None => {
                    self.ast.written_refs.drop_token_less_since(tlmark, |k| tl_own.contains(&k));
                }
            }
        }
    }
}
