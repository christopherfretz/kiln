//! Match each expansion to one checked spelling and invocation. A discarded
//! argument has a spelling but no expansion. A paste can have the opposite.
use kiln_lex::{Interner, Punct, TokKind};
use kiln_pp::{DefSource, ExpIx, PpRecord};
use kiln_source::{
    Loc,
    fx::{FxHashMap, FxHashSet},
};

use super::export_annotation::receipt;
use super::macro_closure::{Flags, MacroClosure};
use super::{A6Deps, CondArmMap, NeutralityIndex};

#[derive(Default)]
pub(super) struct Uses {
    pub(super) direct: FxHashSet<Loc>,
    pub(super) calls: FxHashSet<Loc>,
    pub(super) wrappers: FxHashSet<TokKind>,
    pub(super) bases: FxHashSet<Loc>,
    pub(super) pasted: FxHashSet<TokKind>,
    pub(super) products: FxHashMap<Loc, String>,
    pub(super) bodies: FxHashSet<Loc>,
}

fn pasted_wrapper_prefix<'a>(
    index: &NeutralityIndex<'a>,
    def: &kiln_pp::MacroDef,
) -> Option<(&'a str, usize, usize)> {
    let params = def.params();
    if params.is_empty() || def.is_variadic() {
        return None;
    }
    let mut body = def.body().map(|t| t.kind);
    let prefix = body.by_ref().take_while(|&t| t != TokKind::Punct(Punct::HashHash)).last()?;
    let TokKind::Identifier(id) = prefix else { return None };
    let Some(TokKind::Identifier(suffix)) = body.next() else { return None };
    let param_ix = params.iter().position(|&p| p == suffix)?;
    if params.contains(&id) || body.any(|t| t == TokKind::Punct(Punct::HashHash)) {
        return None;
    }
    Some((index.syms.as_str(id), param_ix, params.len()))
}

impl Uses {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read(
        index: &NeutralityIndex<'_>,
        pp: &PpRecord,
        name: &str,
        syms: &Interner,
        arms: &CondArmMap,
        deps: &mut A6Deps,
        closure: &MacroClosure,
        allow_skipped_undef: bool,
    ) -> Option<Self> {
        let sm = index.sm;
        let mut result = Self::default();
        // A skipped-only definition has no expansion row. Its callers
        // still need a boundary check, and a second layer of forwarding
        // would leave no direct call spelling for this proof to inspect.
        for &id in closure.spellers(name) {
            let outer = closure.name(id);
            let bad_state = if allow_skipped_undef {
                super::numeric_fallback::live_macro_state_changes(index, pp, outer)
            } else {
                closure.own(id).contains(Flags::STATE_CHANGE)
            };
            if !closure.spellers(outer).is_empty() || bad_state {
                return None;
            }
            result.wrappers.insert(TokKind::Identifier(syms.intern(outer)));
        }
        let mut wrappers = FxHashMap::default();
        let mut prefixes = FxHashMap::default();
        // A repeated expansion of one body spelling needs a distinct
        // checked caller for every occurrence.
        for def in pp.defs() {
            let mut sites = def.def.body().filter(|t| {
                matches!(t.kind, TokKind::Identifier(id) if index.syms.as_str(id) == name && !def.def.params().contains(&id))
            });
            let Some(site) = sites.next() else { continue };
            let outer = index.syms.as_str(def.def.name());
            if sites.next().is_some()
                || def.source != DefSource::File
                || index.defs_by_name.get(outer)?.len() != 1
                || !result.wrappers.contains(&TokKind::Identifier(syms.intern(outer)))
            {
                return None;
            }
            for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(outer)) {
                receipt(index, pp, arms, row.hash, deps)?;
            }
            if def.def.body().any(|t| t.kind == TokKind::Punct(Punct::HashHash)) {
                prefixes.insert(def.def.name(), pasted_wrapper_prefix(index, &def.def)?);
                result.pasted.insert(TokKind::Identifier(syms.intern(outer)));
            }
            result.bodies.insert(site.span.lo);
            wrappers.insert(def.def.name(), site.span.lo);
        }
        let mut expected = FxHashMap::default();
        let mut observed = FxHashMap::default();
        for (i, e) in pp.exps().iter().enumerate() {
            let id = pp.def(e.def).def.name();
            if let Some(&site) = wrappers.get(&id) {
                if !e.name.is_file() || !result.calls.insert(e.name) {
                    return None;
                }
                if let Some(&(prefix, param_ix, param_count)) = prefixes.get(&id) {
                    let args: Vec<_> = pp.args(ExpIx::from_index(i)).collect();
                    if args.len() != param_count {
                        return None;
                    }
                    let arg = &args[param_ix];
                    if arg.toks.len() != 1 {
                        return None;
                    }
                    let suffix = sm.span_text(arg.span)?;
                    if !suffix.is_ascii()
                        || !suffix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        return None;
                    }
                    result.products.insert(e.name, format!("{prefix}{suffix}"));
                }
                result.bases.insert(sm.entry_bounds(e.name)?.0);
                expected.insert(e.name, site);
            } else if index.syms.as_str(id) == name {
                if e.name.is_file() {
                    if !result.direct.insert(e.name) {
                        return None;
                    }
                } else if observed
                    .insert(sm.expansion_loc(e.name), sm.spelling_loc(e.name))
                    .is_some()
                {
                    return None;
                }
            }
        }
        if expected != observed {
            return None;
        }
        // Collected argument tokens also cover replacement-list openers,
        // stringification and arguments expanded before substitution.
        for i in 0..pp.exps().len() {
            for arg in pp.args(ExpIx::from_index(i)) {
                if arg.toks.iter().any(|at| result.direct.contains(at) || result.calls.contains(at))
                {
                    return None;
                }
            }
        }
        Some(result)
    }

    pub(super) fn complete(&self) -> bool {
        self.direct.is_empty() && self.calls.is_empty() && self.bodies.is_empty()
    }
}

/// An empty warning-control call can preserve a preceding boundary. Check
/// even the unselected spellings: a switch to a declaration specifier
/// such as `static` would make the next declaration a continuation.
pub(super) fn empty_control(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    numeric: bool,
    closure: &MacroClosure,
) -> bool {
    use kiln_lex::{
        Punct::{LParen as L, RParen as R},
        TokKind::{Identifier as Id, Punct as P},
    };
    if closure.id(name).is_none_or(|id| closure.own(id).contains(Flags::STATE_CHANGE))
        || index.defs_by_name.get(name).is_none_or(|defs| defs.len() != 1)
    {
        return false;
    }
    let syms = Interner::new();
    pp.skipped_macros().iter().filter(|r| r.name() == Some(name)).all(|row| {
        let Some(tokens) = super::compiler_call::skipped_define_tokens(index, &syms, row, name)
        else {
            return false;
        };
        let kinds: Vec<_> = tokens.iter().skip(3).map(|t| t.kind).collect();
        row.is_function_like()
            && match kinds.as_slice() {
                [P(L), P(R)] => !numeric,
                [P(L), Id(_), P(R)] => numeric,
                [
                    P(L),
                    Id(param),
                    P(R),
                    Id(op),
                    P(L),
                    Id(warning),
                    P(L),
                    Id(push),
                    P(R),
                    P(R),
                    Id(op2),
                    P(L),
                    Id(warning2),
                    P(L),
                    Id(disable),
                    P(Punct::Colon),
                    Id(arg),
                    P(R),
                    P(R),
                ] => {
                    numeric
                        && op == op2
                        && warning == warning2
                        && param == arg
                        && syms.as_str(*op) == "__pragma"
                        && syms.as_str(*warning) == "warning"
                        && syms.as_str(*push) == "push"
                        && syms.as_str(*disable) == "disable"
                        && [*op, *warning, *push, *disable].into_iter().all(|id| {
                            id != *param && !index.all_macro_names.contains(syms.as_str(id))
                        })
                }
                [P(L), P(R), Id(op), P(L), Id(warning), P(L), Id(pop), P(R), P(R)] => {
                    !numeric
                        && syms.as_str(*op) == "__pragma"
                        && syms.as_str(*warning) == "warning"
                        && syms.as_str(*pop) == "pop"
                        && [*op, *warning, *pop]
                            .into_iter()
                            .all(|id| !index.all_macro_names.contains(syms.as_str(id)))
                }
                _ => false,
            }
    })
}

/// With no alternative definitions, a call producing a complete braced
/// declaration may supply its final literal brace before a directive.
pub(super) fn closes_declaration(index: &NeutralityIndex<'_>, def: &kiln_pp::Definition) -> bool {
    use kiln_lex::{
        Punct::{LBrace, LParen, LSquare, RBrace, RParen, RSquare},
        TokKind::Punct as P,
    };
    let name = index.syms.as_str(def.def.name());
    if def.source != DefSource::File
        || !def.def.is_function_like()
        || !matches!(def.def.body().last().map(|t| t.kind), Some(P(RBrace)))
        || index.skipped_defines.contains_key(name)
        || index.push_pop_names.contains(name)
        || index.defs_by_name.get(name).is_none_or(|defs| defs.len() != 1)
    {
        return false;
    }
    let mut closers = Vec::new();
    for token in def.def.body() {
        match token.kind {
            P(LParen) => closers.push(RParen),
            P(LSquare) => closers.push(RSquare),
            P(LBrace) => closers.push(RBrace),
            P(p @ (RParen | RSquare | RBrace)) if closers.pop() != Some(p) => return false,
            _ => {}
        }
    }
    closers.is_empty()
}
