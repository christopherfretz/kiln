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
