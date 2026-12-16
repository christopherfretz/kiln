//! Prove skipped sibling definitions from their written tokens ([cpp.cond],
//! [cpp.replace]). This is a per-command query, never a placement waiver.

use kiln_lex::{Interner, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondOutcome, DefSource, MacroDef, SkippedMacro};
use kiln_source::symbol::Symbol;

use super::compiler_call::skipped_define_tokens;
use super::numeric_fallback::live_macro_state_changes;
use super::{NeutralityIndex, analyze_replacement, is_non_alias_cpp_keyword};

/// Match the exact, non-variadic parameter list, including parameter names.
/// Use the relexer's symbols for the shared replacement-list analysis.
fn replacement<'a>(
    tokens: &'a [Token],
    params: &[Symbol],
    function_like: bool,
) -> Option<&'a [Token]> {
    let mut body = &tokens[3..];
    let adjacent_open = body.first().is_some_and(|token| {
        token.kind == TokKind::Punct(Punct::LParen) && !token.has(TokFlags::LEADING_SPACE)
    });
    if adjacent_open != function_like {
        return None;
    }
    if function_like {
        body = &body[1..];
        for (i, &param) in params.iter().enumerate() {
            if i != 0 && body.split_off_first()?.kind != TokKind::Punct(Punct::Comma) {
                return None;
            }
            if body.split_off_first()?.kind != TokKind::Identifier(param) {
                return None;
            }
        }
        if body.split_off_first()?.kind != TokKind::Punct(Punct::RParen) {
            return None;
        }
    }
    Some(body)
}

pub(super) fn prove(index: &NeutralityIndex<'_>, name: &str, rows: &[&SkippedMacro]) -> bool {
    let Some(defs) = index.defs_by_name.get(name) else { return false };
    let live: &MacroDef = &defs[0].def;
    if defs.iter().any(|d| {
        d.source != DefSource::File
            || d.def.is_variadic()
            || d.def.is_function_like() != live.is_function_like()
            || d.def.params() != live.params()
    }) || live_macro_state_changes(index, index.pp, name)
        || index.pp.skipped_macros().iter().any(|row| row.is_undef() && row.name() == Some(name))
    {
        return false;
    }
    let syms = Interner::new();
    let params: Vec<_> = live.params().iter().map(|&p| syms.intern(index.syms.as_str(p))).collect();
    rows.iter().all(|row| {
        // A separate guard (in particular, a later #ifndef fallback) is
        // not a sibling. Keep its existing proof and receipt obligations.
        let Some(arm) = row.cond().map(|c| index.pp.cond(c)) else { return false };
        let Some(chain) = arm.opener() else { return false };
        if row.is_function_like() != live.is_function_like()
            || arm.outcome() == CondOutcome::Taken
            || index.pp.cond(chain).is_unterminated()
            || !defs.iter().any(|d| {
                index.pp.cond_at(index.sm, d.hash).is_some_and(|c| {
                    let other = index.pp.cond(c);
                    other.outcome() == CondOutcome::Taken && other.opener() == Some(chain)
                })
            })
        {
            return false;
        }
        let Some(tokens) = skipped_define_tokens(index, &syms, row, name) else { return false };
        let Some(body) = replacement(&tokens, &params, row.is_function_like()) else {
            return false;
        };
        // Do not rescan skipped references in the live environment. Only
        // parameters and unbound language keywords may occur as identifiers.
        // The name set covers all definitions, including later, skipped and
        // command-line definitions, even for keyword spellings.
        if body.iter().any(|t| match t.kind {
            TokKind::Unknown
            | TokKind::Other(_)
            | TokKind::Punct(Punct::Hash | Punct::HashHash) => true,
            TokKind::Identifier(id) if !params.contains(&id) => {
                let word = syms.as_str(id);
                word.starts_with("__")
                    || !is_non_alias_cpp_keyword(word)
                    || index.all_macro_names.contains(word)
            }
            _ => false,
        }) {
            return false;
        }
        let (bad, unknown, refs) =
            analyze_replacement(index, &syms, name, &params, None, body, || false);
        bad.is_none() && unknown.is_none() && refs.is_empty()
    })
}
