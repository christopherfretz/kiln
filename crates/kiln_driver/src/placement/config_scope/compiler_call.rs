//! Closed compiler-call replacements for A5 discovery and A6 neutrality.

use kiln_lex::{Interner, Punct, TokKind};
use kiln_pp::{CondKind, CondOutcome, DefSource, PpRecord};
use kiln_source::symbol::Symbol;

use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{A6Deps, ArmTargetLookup, CanonTok, CondArmMap, NeutralityIndex, condition_stack};

fn body(
    syms: &Interner,
    mut tokens: impl Iterator<Item = Option<TokKind>>,
    unbound: impl Fn(Symbol) -> bool,
) -> bool {
    let Some(Some(TokKind::Identifier(callee))) = tokens.next() else { return false };
    if tokens.next() != Some(Some(TokKind::Punct(Punct::LParen))) {
        return false;
    }
    let closed = match syms.as_str(callee) {
        "__builtin_unreachable" => tokens.next() == Some(Some(TokKind::Punct(Punct::RParen))),
        "__assume" => {
            matches!(tokens.next(), Some(Some(TokKind::Identifier(arg)))
                if syms.as_str(arg) == "false" && unbound(arg))
                && tokens.next() == Some(Some(TokKind::Punct(Punct::RParen)))
        }
        _ => false,
    };
    closed && tokens.next().is_none() && unbound(callee)
}

pub(super) fn canon_body(syms: &Interner, tokens: &[CanonTok]) -> bool {
    body(
        syms,
        tokens.iter().map(|token| match token {
            CanonTok::Ident(id) => Some(TokKind::Identifier(*id)),
            CanonTok::Punct(punct) => Some(TokKind::Punct(*punct)),
            _ => None,
        }),
        |_| true,
    )
}

/// A conditional can make a token externally open. The exact direct builtin
/// feature test for a compiler identifier checks availability, not its macro
/// definition. Require every recorded mention to have that form.
fn untested(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let syms = Interner::new();
    let operand = TokKind::Identifier(syms.intern(name));
    let builtin_test = TokKind::Identifier(syms.intern("__has_builtin"));
    let builtin_test_fixed = index
        .defs_by_name
        .get("__has_builtin")
        .is_none_or(|defs| defs.iter().all(|d| d.def.is_builtin()))
        && !index.skipped_define_names.contains("__has_builtin")
        && !macro_state_changes(pp, index.syms, "__has_builtin");
    pp.conds().iter().all(|row| {
        let Some(text) = index.sm.span_text(row.condition()) else { return false };
        let may_spell_operand = text.contains(name)
            || ((text.contains('\\') || index.opts.trigraphs && text.contains("??"))
                && (text.contains("\\u")
                    || text.contains("\\U")
                    || kiln_lex::clean(text, operand, index.opts.trigraphs).contains(name)));
        if !may_spell_operand {
            return true;
        }
        let Some(tokens) = range_tokens(index.sm, &syms, index.opts, row.cond, row.end, true)
        else {
            return false;
        };
        tokens.iter().enumerate().all(|(i, tok)| {
            tok.kind != operand
                || (builtin_test_fixed
                    && matches!(row.kind(), CondKind::If | CondKind::Elif)
                    && i >= 2
                    && tokens[i - 2].kind == builtin_test
                    && tokens[i - 1].kind == TokKind::Punct(Punct::LParen)
                    && tokens.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen)))
        })
    })
}

/// Reopen only a bare alias whose live and exactly relexed skipped definitions
/// are all closed compiler calls. Identify each skipped outer arm in the
/// full preprocessing record so another live inclusion defeats the proof.
pub(super) fn prove(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    let defs = index.defs_by_name.get(name)?;
    let available = |spelling: &str| {
        !index.all_macro_names.contains(spelling)
            && !macro_state_changes(pp, index.syms, spelling)
            && untested(index, pp, spelling)
    };
    if macro_state_changes(pp, index.syms, name)
        || defs.iter().any(|d| {
            d.source != DefSource::File
                || d.def.is_function_like()
                || d.def.is_builtin()
                || !body(index.syms, d.def.body().map(|t| Some(t.kind)), |id| {
                    available(index.syms.as_str(id))
                })
        })
    {
        return None;
    }

    let mut deps = A6Deps::None;
    let syms = Interner::new();
    let macro_name = TokKind::Identifier(syms.intern(name));
    let define = TokKind::Identifier(syms.intern("define"));
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if !row.is_define() || row.is_function_like() {
            return None;
        }
        let tokens = range_tokens(index.sm, &syms, index.opts, row.hash, row.end, true)?;
        let [hash, directive, name_token, replacement @ ..] = tokens.as_slice() else {
            return None;
        };
        if hash.kind != TokKind::Punct(Punct::Hash)
            || directive.kind != define
            || name_token.kind != macro_name
            || name_token.span != row.name_span
            || !body(&syms, replacement.iter().map(|t| Some(t.kind)), |id| {
                available(syms.as_str(id))
            })
        {
            return None;
        }
        let (base, _) = index.sm.entry_bounds(row.hash)?;
        let arm = condition_stack(index.sm, pp, base, row.hash)
            .filter(|&arm| pp.cond(arm).outcome() != CondOutcome::Taken)
            .last()?;
        let chain = pp.cond(arm).opener().unwrap_or(arm);
        let target @ ArmTargetLookup::Target(_) = arms.arm_target(index.sm, pp, chain, arm) else {
            return None;
        };
        deps.insert_lookup(target);
    }
    Some(deps)
}
