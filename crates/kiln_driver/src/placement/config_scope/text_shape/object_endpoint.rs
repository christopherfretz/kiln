//! File exit effects of stable object macros. A skipped token has no
//! expansion row, so its binding also needs a definition-path proof.
use super::super::compiler_call::{may_spell, skipped_define_tokens};
use super::super::macro_closure::{Flags, MacroClosure};
use super::super::{A6Deps, CondArmMap, NeutralityIndex, condition_stack};
use super::{
    Exit, FxHashMap, FxHashSet, Interner, Loc, PpRecord, Punct, SourceManager, TokKind, Token,
};
use kiln_pp::{CondIx, CondOutcome, DefSource};

pub(super) struct Objects<'a> {
    index: &'a NeutralityIndex<'a>,
    expansions: FxHashSet<Loc>,
    by_name: FxHashMap<String, Option<Binding>>,
}

struct Binding {
    at: Loc,
    open: bool,
    effect: Effect,
    path: Option<A6Deps>,
}

enum Effect {
    Preserve,
    Close,
    /// All empty lists are in alternatives to a live closing brace.
    CloseWithPath,
}

impl<'a> Objects<'a> {
    pub(super) fn new(index: &'a NeutralityIndex<'a>, pp: &PpRecord) -> Self {
        let expansions = pp
            .exps()
            .iter()
            .filter_map(|e| {
                (e.name.is_file() && !pp.def(e.def).def.is_function_like()).then_some(e.name)
            })
            .collect();
        Self { index, expansions, by_name: FxHashMap::default() }
    }

    pub(super) fn apply(
        &mut self,
        scan: &mut super::TextShape,
        graph: &MacroClosure,
        pp: &PpRecord,
        arms: &CondArmMap,
        name: &str,
        tail: Tail,
    ) -> (Exit, A6Deps) {
        let index = self.index;
        let Some(b) = self
            .by_name
            .entry(name.to_owned())
            .or_insert_with(|| binding(index, pp, graph, name, arms))
        else {
            return (Exit::Dirty, A6Deps::None);
        };
        let mut deps = tail.before_deps;
        if tail.skipped {
            if b.open || !kiln_ast::decl_order::tu_cmp(index.sm, b.at, tail.at).is_lt() {
                return (Exit::Dirty, A6Deps::None);
            }
            let Some(path) = &b.path else { return (Exit::Dirty, A6Deps::None) };
            scan.exclusions.merge(path);
            deps.merge(path);
        } else if !self.expansions.contains(&tail.at) {
            return (Exit::Dirty, A6Deps::None);
        } else if b.open {
            scan.external.insert(name.to_owned());
        }
        match b.effect {
            Effect::Close => (
                Exit::Clean,
                if tail.skipped { b.path.clone().unwrap_or_default() } else { A6Deps::None },
            ),
            Effect::CloseWithPath if !b.open && !tail.skipped && tail.before != Exit::Clean => {
                let Some(path @ A6Deps::Known(_)) = &b.path else {
                    return (tail.before, deps);
                };
                scan.exclusions.merge(path);
                (Exit::Clean, path.clone())
            }
            _ => (tail.before, if tail.before == Exit::Dirty { A6Deps::None } else { deps }),
        }
    }
}

pub(super) struct Tail {
    pub(super) at: Loc,
    pub(super) before: Exit,
    pub(super) before_deps: A6Deps,
    pub(super) skipped: bool,
    pub(super) id: super::Symbol,
}

fn body(mut tokens: impl Iterator<Item = Token>) -> Option<bool> {
    match (tokens.next().map(|t| t.kind), tokens.next()) {
        (None, None) => Some(true),
        (Some(TokKind::Punct(Punct::RBrace)), None) => Some(false),
        _ => None,
    }
}

fn binding(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    graph: &MacroClosure,
    name: &str,
    arms: &CondArmMap,
) -> Option<Binding> {
    if graph.own(graph.id(name)?).intersects(Flags::STATE_CHANGE | Flags::FUNC | Flags::NONFILE) {
        return None;
    }
    let [row] = index.defs_by_name.get(name)?.as_slice() else { return None };
    if row.source != DefSource::File || row.def.is_function_like() {
        return None;
    }
    let at = row.hash;
    let mut chains = FxHashSet::default();
    let path = definition_path(index.sm, pp, at, arms, &mut chains);
    let mut effect = if body(row.def.body())? { Effect::Preserve } else { Effect::Close };
    let syms = Interner::new();
    for skipped in pp.skipped_macros().iter().filter(|s| s.name() == Some(name)) {
        if skipped.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, skipped, name)?;
        if body(tokens.into_iter().skip(3))? && !matches!(effect, Effect::Preserve) {
            // An independent skipped redefinition remains possible even if the
            // entire path to the live definition stays selected.
            let excluded =
                std::iter::successors(skipped.cond(), |&arm| pp.enclosing(arm)).any(|arm| {
                    let c = pp.cond(arm);
                    c.outcome() != CondOutcome::Taken && chains.contains(&c.opener().unwrap_or(arm))
                });
            effect = if excluded { Effect::CloseWithPath } else { Effect::Preserve };
        }
    }
    // Only user tests open a name. Treat even ambiguous written mentions
    // as open, so an outside definition cannot supply a boundary.
    let open = pp.conds().iter().any(|c| {
        !index.sm.is_in_system_header(c.hash)
            && index.sm.span_text(c.condition()).is_none_or(|s| may_spell(index, s, name))
    });
    Some(Binding { at, open, effect, path })
}

/// Collect the choices that keep a live definition available, including
/// conditionals around the directives that entered the defining file.
fn definition_path(
    sm: &SourceManager,
    pp: &PpRecord,
    mut at: Loc,
    arms: &CondArmMap,
    chains: &mut FxHashSet<CondIx>,
) -> Option<A6Deps> {
    loop {
        let (base, _) = sm.entry_bounds(at)?;
        for arm in condition_stack(sm, pp, base, at) {
            let row = pp.cond(arm);
            if row.outcome() != CondOutcome::Taken {
                return None;
            }
            chains.insert(row.opener().unwrap_or(arm));
        }
        at = sm.include_loc(base);
        if !at.is_valid() {
            break;
        }
    }
    let mut deps = A6Deps::None;
    for &chain in chains.iter() {
        let targets = arms.non_live_arms_of_chain(sm, pp, chain);
        if !matches!(targets, A6Deps::Known(_)) {
            return None;
        }
        deps.merge(&targets);
    }
    Some(deps)
}
