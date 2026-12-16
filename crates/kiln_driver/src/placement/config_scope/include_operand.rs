//! A live computed include can select a different, never-entered header
//! when a conditional changes the definition of an operand macro.
use kiln_lex::{Interner, Punct, TokKind};
use kiln_pp::{CondIx, CondOutcome, DefSource, IncIx, IncKind, PpRecord};
use kiln_source::{Loc, SourceManager, fx::FxHashSet};

use super::{A6Deps, CondArmMap, NeutralityIndex, condition_stack, short_range_tokens};

/// Collect the choices that keep a live definition available, including
/// conditionals around the directives that entered the defining file.
fn definition_path(
    sm: &SourceManager,
    pp: &PpRecord,
    mut at: Loc,
    chains: &mut FxHashSet<CondIx>,
) -> Result<(), ()> {
    loop {
        let (base, _) = sm.entry_bounds(at).ok_or(())?;
        for arm in condition_stack(sm, pp, base, at) {
            let row = pp.cond(arm);
            if row.outcome() != CondOutcome::Taken {
                return Err(());
            }
            chains.insert(row.opener().unwrap_or(arm));
        }
        at = sm.include_loc(base);
        if !at.is_valid() {
            return Ok(());
        }
    }
}

/// Inclusion reads record expansions but omit identifiers that did not
/// expand. Retain those spellings in both the written operand and every
/// expanded body. The two token sources use different interners.
fn operand_names<'a>(
    index: &NeutralityIndex<'a>,
    pp: &PpRecord,
    scratch: &'a Interner,
) -> Result<FxHashSet<&'a str>, ()> {
    let mut names = FxHashSet::default();
    let mut expanded = FxHashSet::default();
    for (i, inc) in pp.incs().iter().enumerate() {
        if inc.kind == IncKind::Embed || inc.name_exp().is_none() {
            continue;
        }
        let reads = pp.reads(IncIx::from_index(i));
        if reads.is_empty() {
            return Err(());
        }
        let tokens =
            short_range_tokens(index.sm, scratch, index.opts, inc.hash, inc.end, true).ok_or(())?;
        for token in tokens.iter().skip(2) {
            if let TokKind::Identifier(id) = token.kind {
                names.insert(scratch.as_str(id));
            }
        }
        for read in reads {
            let name = index.syms.as_str(read.name);
            names.insert(name);
            if !expanded.insert(name) {
                continue;
            }
            let def = &pp.def(read.def().ok_or(())?).def;
            for token in def.body() {
                match token.kind {
                    TokKind::Identifier(id) if !def.params().contains(&id) => {
                        names.insert(index.syms.as_str(id));
                    }
                    // A paste may synthesize a lookup absent from both sources.
                    TokKind::Punct(Punct::HashHash) => return Err(()),
                    _ => {}
                }
            }
        }
    }
    Ok(names)
}

/// Full records attach every expansion to the inclusion, including
/// argument pre-expansions and rescanned aliases. A stable operand needs
/// no waiver. All other accepted operands have exact non-live targets.
pub(super) fn check<'a>(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: impl FnOnce() -> &'a CondArmMap,
    a6: bool,
) -> Result<A6Deps, ()> {
    let scratch = Interner::new();
    let names = operand_names(index, pp, &scratch)?;
    let mut chains = FxHashSet::default();
    for name in &names {
        if index.push_pop_names.contains(name) {
            return Err(());
        }
        if let Some(defs) = index.defs_by_name.get(name) {
            let [def] = defs.as_slice() else { return Err(()) };
            if def.source == DefSource::Builtin {
                return Err(());
            }
            definition_path(index.sm, pp, def.hash, &mut chains)?;
        }
    }
    if names.is_empty() {
        return Ok(A6Deps::None);
    }
    if pp.undefs().iter().any(|u| names.contains(index.syms.as_str(u.name))) {
        return Err(());
    }
    // An alternative can be in a different chain from the live definition.
    // For nested dead groups, receipt the outer arm which kept them dead.
    let mut alternatives = FxHashSet::default();
    for row in pp.skipped_macros() {
        if !row.name().is_some_and(|name| names.contains(name)) {
            continue;
        }
        let (base, _) = index.sm.entry_bounds(row.hash).ok_or(())?;
        let arm = condition_stack(index.sm, pp, base, row.hash)
            .filter(|&arm| pp.cond(arm).outcome() != CondOutcome::Taken)
            .last()
            .ok_or(())?;
        alternatives.insert(arm);
    }
    if chains.is_empty() && alternatives.is_empty() {
        return Ok(A6Deps::None);
    }
    if !a6 {
        return Err(());
    }
    let arms = arms();
    let mut deps = A6Deps::None;
    for chain in chains {
        let targets = arms.non_live_arms_of_chain(index.sm, pp, chain);
        if !matches!(targets, A6Deps::Known(_)) {
            return Err(());
        }
        deps.merge(&targets);
    }
    for arm in alternatives {
        let chain = pp.cond(arm).opener().unwrap_or(arm);
        deps.insert_lookup(arms.arm_target(index.sm, pp, chain, arm));
    }
    if matches!(deps, A6Deps::Known(_)) { Ok(deps) } else { Err(()) }
}

/// A live computed include is open unless the normal Fixed check, or a
/// dominating file definition, fixes its lookup. Keep the spelling for
/// diagnostics even when the binding cannot be proved.
#[derive(Clone)]
pub(super) struct Operand {
    pub name: Option<String>,
    pub proof: Option<Binding>,
}

#[derive(Clone)]
pub(super) struct Binding {
    pub target: kiln_source::FileId,
    pub a5: super::A5Deps,
    pub a6: A6Deps,
}

impl Binding {
    pub fn admitted(&self, options: &super::PlacementOptions) -> bool {
        options.a6_observed_configurations && super::a5_policy_admits(options, &self.a5)
    }

    pub fn record(&self, evidence: &mut super::Step7Evidence, options: &super::PlacementOptions) {
        evidence.record_a5(&self.a5, options);
        evidence.record_a6(&self.a6);
    }
}

/// Full expansion evidence is necessary but not sufficient: a recovered
/// directive can still have a successful lookup followed by extra tokens.
fn single_header(body: &kiln_pp::MacroDef, angled: bool) -> bool {
    let mut tokens = body.body();
    let Some(first) = tokens.next() else { return false };
    if !angled {
        return matches!(first.kind, TokKind::StringLit(_)) && tokens.next().is_none();
    }
    if first.kind != TokKind::Punct(Punct::Less) || tokens.len() < 2 {
        return false;
    }
    while let Some(t) = tokens.next() {
        match t.kind {
            TokKind::Punct(Punct::Greater) => return tokens.len() == 0,
            TokKind::Punct(Punct::Hash | Punct::HashHash | Punct::Less) => return false,
            _ => {}
        }
    }
    false
}

/// Both points are live, so a shared opener (an instance-specific `CondIx`)
/// necessarily selects the same arm. Never use a receipt to manufacture
/// dominance when the provider could be bypassed.
fn dominates(
    sm: &SourceManager,
    pp: &PpRecord,
    guards: &FxHashSet<CondIx>,
    at: Loc,
    use_at: Loc,
) -> bool {
    let mut required = FxHashSet::default();
    let mut active = FxHashSet::default();
    kiln_ast::decl_order::tu_cmp(sm, at, use_at) == std::cmp::Ordering::Less
        && definition_path(sm, pp, at, &mut required).is_ok()
        && definition_path(sm, pp, use_at, &mut active).is_ok()
        && required.iter().all(|chain| active.contains(chain) || guards.contains(chain))
}

/// Reuse the macro's recorded skipped definitions and state changes, including
/// definitions in lexed but never-entered headers. Its *live* entry chains
/// were just proved common to definition and use, so credit no sibling of a
/// live chain unless it actually contains an alternative.
fn alternatives(
    sm: &SourceManager,
    pp: &PpRecord,
    arms: &CondArmMap,
    entry: &super::NameEntry,
) -> Option<A6Deps> {
    if entry.a6_macro_arm_unknown {
        return None;
    }
    let mut deps = A6Deps::None;
    for &(chain, arm) in &entry.a6_macro_arms {
        if let Some(arm) = arm {
            deps.insert_lookup(arms.arm_target(sm, pp, chain, arm));
        }
    }
    for &(chain, arm, hash) in &entry.a6_macro_skipped_incs {
        deps.insert_lookup(arms.skipped_include_target(sm, chain, arm, hash));
    }
    match deps {
        A6Deps::None | A6Deps::Known(_) => Some(deps),
        A6Deps::Unknown | A6Deps::LiveConflict => None,
    }
}

pub(super) struct Context<'a> {
    pub sm: &'a SourceManager,
    pub pp: &'a PpRecord,
    pub symbols: &'a Interner,
    pub scratch: &'a Interner,
    pub table: &'a super::NameTable,
    pub guards: &'a FxHashSet<CondIx>,
    pub arms: &'a CondArmMap,
    pub opts: kiln_lex::LexOptions,
}

impl Context<'_> {
    /// Only a single, directly expanded object-like name can use the
    /// dominance extension. The established Fixed path handles general
    /// operands. The site record owns the result of header search.
    pub fn binding(&self, i: usize, name: kiln_source::symbol::Symbol) -> Option<Binding> {
        let Self { sm, pp, symbols, scratch, table, guards, arms, opts } = *self;
        let inc = &pp.incs()[i];
        let entry = table.entries.get(&name)?;
        if inc.kind != IncKind::Include
            || !matches!(
                inc.outcome,
                kiln_pp::IncOutcome::Entered { .. }
                    | kiln_pp::IncOutcome::SkippedGuard { .. }
                    | kiln_pp::IncOutcome::SkippedOnce
            )
            || table.all_unstable
            || table.pragma_pushed_or_popped.contains(&name)
            || entry.cmdline
            || entry.defined_in_prefix
            || entry.platform_def
            || entry.live_unstable_evidence
            || entry.any_func_like
            || entry.has_paste
            || entry.live_paren_unbalanced
            || entry.live_breaks_b
            || !entry.live_user_def
            || super::is_fixed_builtin_macro(scratch.as_str(name))
            || entry
                .live_body_refs
                .iter()
                .any(|&r| table.is_unstable(r) || super::is_fixed_builtin_macro(scratch.as_str(r)))
        {
            return None;
        }
        let tokens = short_range_tokens(sm, scratch, opts, inc.hash, inc.end, true)?;
        if tokens.len() != 3 || tokens[2].kind != TokKind::Identifier(name) {
            return None;
        }
        let [read] = pp.reads(IncIx::from_index(i)) else { return None };
        if read.kind() != kiln_pp::ReadKind::Expanded(inc.name_exp()?)
            || symbols.as_str(read.name) != scratch.as_str(name)
            || pp.defs().iter().filter(|d| d.def.name() == read.name).take(2).count() != 1
        {
            return None;
        }
        let def = pp.def(read.def()?);
        if def.source != DefSource::File
            || def.def.is_function_like()
            || !matches!(def.ended, kiln_pp::DefEnd::Live)
            || !single_header(&def.def, inc.angled()?)
            || !dominates(sm, pp, guards, def.hash, inc.hash)
        {
            return None;
        }
        let a6 = alternatives(sm, pp, arms, entry)?;
        let a5 = if entry.is_open() {
            if !matches!(&entry.a5_deps, super::A5Deps::Known(names, None) if !names.is_empty())
                || a6.is_none()
            {
                return None;
            }
            entry.a5_deps.clone()
        } else {
            super::A5Deps::None
        };
        Some(Binding { target: inc.file?, a5, a6 })
    }
}

impl Binding {
    pub fn assumptions(&self) -> super::PlacementAssumptions {
        let a6 = super::PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS;
        if self.a5.is_none() {
            a6
        } else {
            a6.union(super::PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
        }
    }
}

/// The PP glues an expanded angle sequence into a scratch `HeaderName`
/// entry whose nominal "macro name" is the opening '<'. That is not a
/// second macro invocation. Never suppress the original name, other
/// synthetic entries, or a join whose directive still lacks a proof.
pub(super) struct HeaderNames<'a> {
    pp: &'a PpRecord,
    starts: FxHashSet<Loc>,
}

impl<'a> HeaderNames<'a> {
    pub fn new(pp: &'a PpRecord, open: &super::FxHashMap<Loc, Operand>) -> Self {
        let starts = pp
            .incs()
            .iter()
            .filter_map(|inc| {
                if inc.kind != IncKind::Include
                    || inc.angled() != Some(true)
                    || inc.file.is_none()
                    || open.get(&inc.hash).is_some_and(|op| op.proof.is_none())
                {
                    return None;
                }
                Some(pp.exp(inc.name_exp()?).entry)
            })
            .collect();
        Self { pp, starts }
    }

    pub fn is_join(&self, sm: &SourceManager, base: Loc, name: Loc) -> bool {
        self.starts.contains(&name)
            && matches!(
                self.pp.origin(sm, base),
                kiln_pp::Origin::Made { kind: kiln_pp::MadeKind::HeaderName, .. }
            )
    }
}
