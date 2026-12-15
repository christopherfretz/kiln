//! Closed compiler-call replacements for A5 discovery and A6 neutrality.

use kiln_lex::{Interner, Punct, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, DefSource, PpRecord, SkippedMacro};
use kiln_source::symbol::Symbol;

use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{A6Deps, ArmTargetLookup, CanonTok, CondArmMap, NeutralityIndex, condition_stack};

fn body(
    syms: &Interner,
    mut tokens: impl Iterator<Item = Option<TokKind>>,
    mut closed_identifier: impl FnMut(Symbol) -> bool,
) -> bool {
    let Some(Some(TokKind::Identifier(callee))) = tokens.next() else { return false };
    if tokens.next() != Some(Some(TokKind::Punct(Punct::LParen))) {
        return false;
    }
    let closed = match syms.as_str(callee) {
        "__builtin_unreachable" => tokens.next() == Some(Some(TokKind::Punct(Punct::RParen))),
        "__assume" => {
            matches!(tokens.next(), Some(Some(TokKind::Identifier(arg)))
                if syms.as_str(arg) == "false" && closed_identifier(arg))
                && tokens.next() == Some(Some(TokKind::Punct(Punct::RParen)))
        }
        _ => false,
    };
    closed && tokens.next().is_none() && closed_identifier(callee)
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

fn skipped_define_tokens(
    index: &NeutralityIndex<'_>,
    syms: &Interner,
    row: &SkippedMacro,
    name: &str,
) -> Option<Vec<Token>> {
    if !row.is_define() {
        return None;
    }
    let tokens = range_tokens(index.sm, syms, index.opts, row.hash, row.end, true)?;
    let [hash, directive, name_token, ..] = tokens.as_slice() else { return None };
    (hash.kind == TokKind::Punct(Punct::Hash)
        && directive.kind == TokKind::Identifier(syms.intern("define"))
        && name_token.kind == TokKind::Identifier(syms.intern(name))
        && name_token.span == row.name_span)
        .then_some(tokens)
}

fn fixed_builtin_test(index: &NeutralityIndex<'_>, pp: &PpRecord) -> bool {
    let name = "__has_builtin";
    let zero = |token: &Token| {
        token.kind == TokKind::PpNumber && index.sm.span_text(token.span) == Some("0")
    };
    if macro_state_changes(pp, index.syms, name)
        || index.defs_by_name.get(name).is_some_and(|definitions| {
            definitions.iter().any(|d| {
                if d.def.is_builtin() {
                    return false;
                }
                let mut tokens = d.def.body();
                !(d.source == DefSource::File
                    && d.def.is_function_like()
                    && !d.def.is_variadic()
                    && d.def.params().len() == 1
                    && tokens.next().is_some_and(|token| zero(&token))
                    && tokens.next().is_none())
            })
        })
    {
        return false;
    }
    let syms = Interner::new();
    pp.skipped_macros().iter().filter(|row| row.name() == Some(name)).all(|row| {
        if !row.is_function_like() {
            return false;
        }
        let Some(tokens) = skipped_define_tokens(index, &syms, row, name) else { return false };
        let [open, parameter, close, value] = &tokens[3..] else { return false };
        open.kind == TokKind::Punct(Punct::LParen)
            && matches!(parameter.kind, TokKind::Identifier(_))
            && close.kind == TokKind::Punct(Punct::RParen)
            && zero(value)
    })
}

/// A replacement can manufacture a definedness test even when the
/// condition itself mentions only the wrapper macro ([cpp.cond]).
fn definition_tests_operand(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    fn mentions_both(
        (defined, operand): (TokKind, TokKind),
        mut tokens: impl Iterator<Item = Token>,
    ) -> bool {
        let mut seen_defined = false;
        let mut seen_operand = false;
        tokens.any(|t| {
            seen_defined |= t.kind == defined;
            seen_operand |= t.kind == operand;
            seen_defined && seen_operand
        })
    }
    let kinds = |syms: &Interner| {
        (TokKind::Identifier(syms.intern("defined")), TokKind::Identifier(syms.intern(name)))
    };
    let live = kinds(index.syms);
    if pp.defs().iter().any(|d| mentions_both(live, d.def.body())) {
        return true;
    }
    let syms = Interner::new();
    pp.skipped_macros().iter().filter(|row| row.is_define()).any(|row| {
        let Some(text) = index.sm.span_text(row.directive()) else { return true };
        if !may_spell(index, text, name) || !may_spell(index, text, "defined") {
            return false;
        }
        let Some(tokens) = range_tokens(index.sm, &syms, index.opts, row.hash, row.end, true)
        else {
            return true;
        };
        mentions_both(kinds(&syms), tokens.into_iter().skip(3))
    })
}

fn may_spell(index: &NeutralityIndex<'_>, text: &str, name: &str) -> bool {
    text.contains(name)
        || ((text.contains('\\') || index.opts.trigraphs && text.contains("??"))
            && (text.contains("\\u")
                || text.contains("\\U")
                || kiln_lex::clean(
                    text,
                    TokKind::Identifier(index.syms.intern(name)),
                    index.opts.trigraphs,
                )
                .contains(name)))
}

/// A conditional can make a token externally open. The exact direct builtin
/// feature test for a compiler identifier checks availability, not its macro
/// definition. Its one-argument zero fallback also ignores the operand.
/// Require every recorded mention to have that form.
fn untested(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let syms = Interner::new();
    let operand = TokKind::Identifier(syms.intern(name));
    let builtin_test = TokKind::Identifier(syms.intern("__has_builtin"));
    if definition_tests_operand(index, pp, name) {
        return false;
    }
    let builtin_test_fixed = fixed_builtin_test(index, pp);
    pp.conds().iter().all(|row| {
        let Some(text) = index.sm.span_text(row.condition()) else { return false };
        if !may_spell(index, text, name) {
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

fn skipped_target(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    row: &SkippedMacro,
) -> Option<ArmTargetLookup> {
    let (base, _) = index.sm.entry_bounds(row.hash)?;
    let arm = condition_stack(index.sm, pp, base, row.hash)
        .filter(|&arm| pp.cond(arm).outcome() != CondOutcome::Taken)
        .last()?;
    let chain = pp.cond(arm).opener().unwrap_or(arm);
    match arms.arm_target(index.sm, pp, chain, arm) {
        target @ ArmTargetLookup::Target(_) => Some(target),
        _ => None,
    }
}

/// A C boolean macro can supply the argument of `__assume(false)`. Require
/// a literal in every live definition. A skipped self-definition (as in
/// stdbool.h) must also be tied to an exact arm that was never live.
fn prove_boolean_argument(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    deps: &mut A6Deps,
) -> Option<()> {
    let name = "false";
    let literal = |t: &Token| {
        t.kind == TokKind::PpNumber && matches!(index.sm.span_text(t.span), Some("0" | "1"))
    };
    // C++ and C23 have a keyword even when stdbool.h supplies no live
    // macro. Earlier C modes still need the live literal as evidence.
    let live = index.defs_by_name.get(name);
    if live.is_none() && index.opts.c.is_some_and(|std| std < kiln_lex::CStd::C23) {
        return None;
    }
    for d in live.into_iter().flatten() {
        let mut tokens = d.def.body();
        if d.source != DefSource::File
            || d.def.is_function_like()
            || d.def.is_builtin()
            || !tokens.next().as_ref().is_some_and(literal)
            || tokens.next().is_some()
        {
            return None;
        }
    }
    let syms = Interner::new();
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        let [value] = &tokens[3..] else { return None };
        if row.is_function_like()
            || !(literal(value) || value.kind == TokKind::Identifier(syms.intern(name)))
        {
            return None;
        }
        deps.insert_lookup(skipped_target(index, pp, arms, row)?);
    }
    Some(())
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
    let live_definitions = index.defs_by_name.get(name)?;
    let mut bound_boolean = false;
    let mut available = |spelling: &str| {
        if index.all_macro_names.contains(spelling) {
            if spelling != "false" {
                return false;
            }
            bound_boolean = true;
        }
        !macro_state_changes(pp, index.syms, spelling) && untested(index, pp, spelling)
    };
    if macro_state_changes(pp, index.syms, name)
        || live_definitions.iter().any(|d| {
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
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        if !body(&syms, tokens[3..].iter().map(|t| Some(t.kind)), |id| available(syms.as_str(id))) {
            return None;
        }
        deps.insert_lookup(skipped_target(index, pp, arms, row)?);
    }
    if bound_boolean {
        prove_boolean_argument(index, pp, arms, &mut deps)?;
    }
    Some(deps)
}
