//! A6 credit for nonexecuted macro directives (WP-5319).
//! Keep the full table authoritative. Only a blocked use can ask for the
//! same checks over live replacement lists with identical external marks.

use super::{
    A5Deps, A6Deps, ArmTargetLookup, CondArmMap, CondWitness, Interner, Loc, NameEntry, NameTable,
    PlacementIndex, PpRecord, SourceManager, Symbol, WaivedArmTarget, all_defs_precede_use,
    directive_line_trimmed_end,
};
use crate::SkippedDefinitionKind;

/// Ordinary uses must account for non-live siblings of the live binding.
/// A computed include can instead prove the binding dominates that site.
/// Every skipped directive still requires the same definition credit.
#[derive(Clone, Copy)]
pub(super) enum LiveDefinition {
    CheckArms,
    DominatesUse,
}

pub(super) struct Directive {
    arm: CondWitness,
    location: Option<(String, (u32, u32))>,
    kind: SkippedDefinitionKind,
    phase_sensitive: bool,
}

impl NameTable {
    pub(super) fn reduced_directive(
        &mut self,
        sm: &SourceManager,
        hash: Loc,
        name: Symbol,
        define: bool,
        arm: Option<CondWitness>,
    ) {
        let Some(arm) = arm else { return };
        let mut phase_sensitive = false;
        let location = sm.offset_of(hash).and_then(|(file, start)| {
            let path = sm.file_name(file);
            if !CondArmMap::has_stable_file_name(path) {
                return None;
            }
            let end = directive_line_trimmed_end(sm.text(file), start as usize)?;
            let written = sm.text(file).get(start as usize..end)?;
            // The physical line need not be the directive after trigraph
            // replacement, splicing or a multiline comment ([lex.phases]).
            phase_sensitive = written.contains("??") || written.contains(['\n', '\r']);
            Some((path.to_owned(), (start, u32::try_from(end).ok()?)))
        });
        let kind =
            if define { SkippedDefinitionKind::Define } else { SkippedDefinitionKind::Undef };
        self.entries.entry(name).or_default().reduced.push(Directive {
            arm,
            location,
            kind,
            phase_sensitive,
        });
    }
}

impl NameEntry {
    // The live annotation still needs the declaration-position and operand
    // checks of WP-5309. Dropping alternate definitions cannot prove either.
    fn needs_annotation_proof(&self, syms: &Interner) -> bool {
        self.deprecation_candidate
            || self.is_open()
                && !self.reduced.is_empty()
                && self.live_first_canon.as_ref().is_some_and(|def| {
                    !def.tokens.is_empty() && super::export_annotation::recognized(syms, def)
                })
    }

    // WP-5317 owns guarded fallbacks for an open literal. Dropping
    // another definition cannot establish the guard or audit its body.
    // A sibling selector, unlike a fallback, also controls the live row.
    fn independent_literal_fallback(&self, sm: &SourceManager, pp: &PpRecord) -> bool {
        self.is_open()
            && self.live_first_canon.as_ref().is_some_and(|d| {
                !d.func_like && matches!(d.tokens.as_slice(), [super::CanonTok::PpNumber(_)])
            })
            && self.reduced.iter().any(|row| {
                !self.executed.iter().any(|&(_, hash)| {
                    pp.cond_at(sm, hash).and_then(|c| pp.cond(c).opener()) == Some(row.arm.0)
                })
            })
    }

    pub(super) fn definition_credit(
        &self,
        sm: &SourceManager,
        pp: &PpRecord,
        arms: &CondArmMap,
        name: &str,
        live: LiveDefinition,
    ) -> A6Deps {
        // The ordinary table can also use a skipped definition without
        // a retry. It needs the same whole-command preprocessing check.
        if !self.reduced.is_empty() && (pp.has_preprocessing_error() || pp.stopped_early()) {
            return A6Deps::Conflict;
        }
        // WP-5313 does not credit phase-sensitive directive text.
        if self.reduced.iter().any(|row| row.phase_sensitive) {
            return A6Deps::Conflict;
        }
        // WP-5325 checks the order, source and arm of every skipped
        // undefinition of an object. Keep the function-wrapper retry.
        if self.reduced.iter().any(|row| row.kind == SkippedDefinitionKind::Undef) {
            if self.live_first_canon.as_ref().is_some_and(|d| !d.func_like) {
                return A6Deps::Conflict;
            }
        } else if self.independent_literal_fallback(sm, pp) {
            return A6Deps::Conflict;
        }
        let mut deps = if self.a6_macro_arm_unknown { A6Deps::Unknown } else { A6Deps::None };
        for &(chain, arm) in &self.a6_macro_arms {
            if let Some(arm) = arm {
                deps.insert_lookup(arms.arm_target(sm, pp, chain, arm));
            } else if matches!(live, LiveDefinition::CheckArms) {
                deps.merge(&arms.non_live_arms_of_chain(sm, pp, chain));
            }
        }
        for &(chain, arm, hash) in &self.a6_macro_skipped_incs {
            deps.insert_lookup(arms.skipped_include_target(sm, chain, arm, hash));
        }
        for directive in &self.reduced {
            let (chain, arm) = directive.arm;
            let target = arms.arm_target(sm, pp, chain, arm);
            deps.insert_lookup(target.clone());
            if let ArmTargetLookup::Target(WaivedArmTarget::ConditionalArm {
                file: arm_file,
                chain_id,
                arm_index,
                ..
            }) = target
            {
                let Some((file, byte_range)) = &directive.location else {
                    deps.insert_lookup(ArmTargetLookup::Unidentifiable);
                    continue;
                };
                deps.insert_lookup(ArmTargetLookup::Target(WaivedArmTarget::SkippedDefinition {
                    arm_file,
                    chain_id,
                    arm_index,
                    file: file.clone(),
                    byte_range: *byte_range,
                    macro_name: name.to_owned(),
                    kind: directive.kind,
                }));
            }
        }
        deps
    }
}

impl NameTable {
    /// Start from the live lists accumulated during pass one. A missing
    /// replacement is still an entry, including for A7 absence checks.
    pub(super) fn retain_marks(&mut self, full: &Self) {
        self.defined_in_macro = full.defined_in_macro;
        self.all_unstable = full.all_unstable;
        self.all_unstable_witness = full.all_unstable_witness;
        // Only directives are reduced. Conditional tests, including their
        // still-unwritten paste products, retain the full read vocabulary.
        self.paste_sites.clone_from(&full.paste_sites);
        self.feature_test_exempted.clone_from(&full.feature_test_exempted);
        self.observed_ft_arms.clone_from(&full.observed_ft_arms);
        self.pragma_pushed_or_popped.clone_from(&full.pragma_pushed_or_popped);
        for (&name, original) in &full.entries {
            let e = self.entries.entry(name).or_default();
            e.tested = original.tested;
            e.tested_witness = original.tested_witness;
            e.cmdline = original.cmdline;
            e.unstable_evidence |= self.pragma_pushed_or_popped.contains(&name);
            if let A5Deps::Known(_, Some(_)) = &original.a5_deps {
                e.annotation_deps = Some(Box::new(original.a5_deps.clone()));
                e.has_alias_def = false;
            }
        }
    }
}

pub(super) struct Use<'a> {
    pub sm: &'a SourceManager,
    pub pp: &'a PpRecord,
    pub arms: &'a CondArmMap,
    pub index: &'a PlacementIndex,
    pub prefix: &'a [Loc],
    pub syms: &'a Interner,
    pub table: &'a NameTable,
    pub base: Loc,
    pub at: Loc,
}

impl Use<'_> {
    fn closure(&self, live: &NameTable, mut work: Vec<Symbol>) -> Option<A6Deps> {
        let mut seen = super::FxHashSet::default();
        let mut credit = A6Deps::None;
        while let Some(sym) = work.pop() {
            if !seen.insert(sym) {
                continue;
            }
            let Some(e) = self.table.entries.get(&sym) else { continue };
            let actual = live.entries.get(&sym)?;
            if self.table.pragma_pushed_or_popped.contains(&sym)
                || e.live_unstable_evidence
                || (e.needs_annotation_proof(self.syms)
                    && !matches!(e.a5_deps, A5Deps::Known(_, Some(_))))
                || (e.platform_def && (!e.reduced.is_empty() || e.live_user_def))
                || !all_defs_precede_use(
                    self.sm,
                    self.index,
                    self.prefix,
                    &e.executed,
                    self.base,
                    self.at,
                )
            {
                return None;
            }
            // A live definition of an already open name stays conditional
            // from A5's point of view. Its unchanged facts cost no arm.
            if !e.reduced.is_empty() || e.unstable_local != actual.unstable_local {
                credit.merge(&e.definition_credit(
                    self.sm,
                    self.pp,
                    self.arms,
                    self.syms.as_str(sym),
                    LiveDefinition::CheckArms,
                ));
            }
            work.extend(&actual.body_refs);
        }
        credit.into_waiver()
    }

    pub(super) fn prove(
        &self,
        events: &[super::ScanEvent],
        first: usize,
        end: usize,
        conditions: &[super::CondFrame],
        va_opt: Symbol,
    ) -> Option<(A5Deps, A6Deps)> {
        use super::ScanEvent;
        let live = self.table.observed.as_deref()?;
        if live.all_unstable {
            return None;
        }
        let ScanEvent::Ident { sym, .. } = events[first] else { return None };
        let e = live.entries.get(&sym)?;
        if e.hot_a5
            || e.breaks_b()
            || e.paren_unbalanced
            || e.bracket_unbalanced
            || (e.paste_star && !e.a7_closed)
            || e.has_non_inert_pragma
        {
            return None;
        }
        let mut roots = Vec::new();
        for event in &events[first..end] {
            if let ScanEvent::Ident { sym, .. } = *event {
                roots.push(sym);
            }
        }
        // A live #elif needs every earlier test to be false. A live
        // #else depends on all of them. Pass 2 has saved the preceding
        // conditions in source order and has not scanned later arms.
        for frame in conditions.iter().filter(|frame| !frame.is_guard) {
            let previous = frame.chain_arms.iter().map(|arm| &arm.cond);
            for condition in previous.chain([&frame.cur_cond]) {
                if let Some(super::NormArmCond::Expr { deps, .. }) = condition {
                    roots.extend(deps);
                }
            }
        }
        let credit = self.closure(live, roots)?;
        let mut a5 = if e.hot { e.a5_deps.clone() } else { A5Deps::None };
        let mut i = first + 1;
        if e.any_func_like && i == end && e.unstable {
            return None;
        }
        while i < end {
            let args = super::scan_macro_group(
                events, i, self.syms, live, va_opt, false, None, None, false, None,
            );
            if args.stopped_early
                || args.end_i <= i
                || args.end_i > end
                || args.hot_a5_cause.is_some()
                || args.has_scope_keyword
                || args.bracket_unbalanced
            {
                return None;
            }
            a5.merge(&args.a5_deps);
            i = args.end_i;
        }
        if e.a7_closed && !live.a7.as_ref()?.use_site(false, self.at) {
            return None;
        }
        Some((a5, credit))
    }
}

/// The local neutrality walker has already checked every live definition
/// before returning `SkippedDefine`. Only allow this last obstacle to be
/// removed when the table also records an executed user definition.
pub(super) fn neutrality(
    ast: &super::Ast,
    macro_index: &super::NeutralityIndex<'_>,
    name: &str,
    options: &super::PlacementOptions,
) -> Option<A6Deps> {
    let (sm, pp) = (macro_index.sm, macro_index.pp);
    let defs = macro_index.defs_by_name.get(name)?;
    // WP-5318 proves the live enumerator target only. A skipped
    // definition of the alias itself still blocks this route.
    if defs.iter().any(|d| super::enum_alias::prove_def(macro_index, name, d)) {
        return None;
    }
    // Push/pop binding-stack hazards and WP-5309/WP-5324 annotation macros
    // require full use-site and binding-closure verification; dropping
    // alternate definitions cannot discharge them.
    if macro_index.has_push_pop(name)
        || defs.iter().any(|d| {
            !d.def.is_function_like()
                && super::general_attribute::replacement_with_parts(
                    sm,
                    macro_index.syms,
                    d.def.body(),
                    &mut std::collections::BTreeSet::new(),
                )
                .is_some_and(|kind| kind != super::general_attribute::Annotation::Empty)
        })
    {
        return None;
    }
    if pp.has_preprocessing_error() || pp.stopped_early() {
        return None;
    }
    let index = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    })?;
    let paste = !matches!(options.a7, crate::A7PasteProductPolicy::Off);
    let scope = super::a7::scope(ast, sm, pp, index, paste, true);
    if scope.has_bmi_image || scope.defined_in_macro != super::DefinedInMacro::Absent {
        return None;
    }
    let mut credit = scope.definition_credits.get(name)?.clone();
    if !scope.hosted_stdint_a6_deps.is_none() {
        if !scope.hosted_stdint_a6_deps.is_admissible() {
            return None;
        }
        credit.merge(&scope.hosted_stdint_a6_deps);
    }
    Some(credit)
}

impl NameTable {
    pub(super) fn definition_credits(
        &self,
        sm: &SourceManager,
        pp: &PpRecord,
        syms: &Interner,
        arms: &CondArmMap,
    ) -> super::FxHashMap<String, A6Deps> {
        let mut out = super::FxHashMap::default();
        if self.observed.is_none() || self.all_unstable {
            return out;
        }
        for (&sym, e) in &self.entries {
            if e.reduced.is_empty()
                || !e.live_user_def
                || e.needs_annotation_proof(syms)
                || e.live_unstable_evidence
                || e.platform_def
                || e.cmdline
                || e.defined_in_prefix
                || self.pragma_pushed_or_popped.contains(&sym)
            {
                continue;
            }
            let name = syms.as_str(sym);
            if let Some(credit) =
                e.definition_credit(sm, pp, arms, name, LiveDefinition::CheckArms).into_waiver()
            {
                out.insert(name.to_owned(), credit);
            }
        }
        out
    }
}
