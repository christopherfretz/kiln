//! Closed compiler-call replacements and direct function specifiers for placement.

use kiln_lex::{Interner, Punct, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, DefSource, PpRecord, SkippedMacro};
use kiln_source::symbol::Symbol;

use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{
    A6Deps, ArmTargetLookup, CanonDef, CanonTok, CondArmMap, NameEntry, NameTable, NeutralityIndex,
    NormArmCond, NormTok, ScanEvent, condition_stack,
};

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
    let available = |spelling: &str| {
        !index.all_macro_names.contains(spelling)
            && !macro_state_changes(pp, index.syms, spelling)
            && untested(index, pp, spelling)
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

/// Restrict the exception to direct feature-test chains. Their values need not
/// be predicted: every replacement, including the other arms, is checked.
pub(super) fn specifier_test(syms: &Interner, condition: Option<&NormArmCond>) -> bool {
    let Some(NormArmCond::Expr { tokens, .. }) = condition else { return false };
    matches!(tokens.as_slice(),
        [NormTok::Ident(test), NormTok::Punct(Punct::LParen), ..]
            if matches!(syms.as_str(*test),
                "__has_attribute" | "__has_cpp_attribute" | "__has_feature" | "__has_extension"))
}

/// Recognize the *whole* object-like replacement. Prove identifiers closed
/// separately once the table includes skipped text and later definitions.
pub(super) fn specifier_body(syms: &Interner, def: &CanonDef) -> bool {
    use CanonTok::{Ident, Punct as P};
    use kiln_lex::Punct::{ColonColon, LParen, LSquare, RParen, RSquare};

    if def.func_like {
        return false;
    }
    let inline = |id| matches!(syms.as_str(id), "inline" | "__forceinline");
    let attribute = |id| !super::is_scope_keyword(syms.as_str(id));
    let tokens = match def.tokens.as_slice() {
        [Ident(id), rest @ ..] | [rest @ .., Ident(id)] if inline(*id) => rest,
        tokens => tokens,
    };
    match tokens {
        [] => true,
        [Ident(head), P(LParen), P(LParen), Ident(attr), P(RParen), P(RParen)] => {
            syms.as_str(*head) == "__attribute__" && attribute(*attr)
        }
        [Ident(head), P(LParen), Ident(attr), P(RParen)] => {
            syms.as_str(*head) == "__declspec" && attribute(*attr)
        }
        [P(LSquare), P(LSquare), Ident(attr), P(RSquare), P(RSquare)] => attribute(*attr),
        [P(LSquare), P(LSquare), Ident(ns), P(ColonColon), Ident(attr), P(RSquare), P(RSquare)] => {
            attribute(*ns) && attribute(*attr)
        }
        _ => false,
    }
}

/// `inline` can alter a namespace head ([namespace.def]). Only discharge a
/// direct mention starting a declaration, followed by a literal identifier
/// other than a scope keyword or by the tilde of a destructor. In particular
/// this proof must never propagate to a forwarding macro or an R4 gap.
pub(super) fn specifier_mention(
    syms: &Interner,
    table: &NameTable,
    entry: &NameEntry,
    events: &[ScanEvent],
    i: usize,
    at_boundary: bool,
) -> bool {
    if entry.non_specifier_def
        || !entry.live_user_def
        || entry.is_open()
        || entry.platform_def
        || entry.has_undef
        || entry.live_unstable_evidence
        || entry.breaks_b()
        || table.all_unstable
        || !entry.a6_macro_arms.iter().any(|(chain, _)| table.specifier_chains.contains(chain))
    {
        return false;
    }
    let literal = |sym| {
        !super::is_fixed_builtin_macro(syms.as_str(sym))
            && table
                .entries
                .get(&sym)
                .is_none_or(|e| !e.is_open() && !e.has_def() && !e.unstable_evidence)
    };
    if !at_boundary
        && !matches!(&events[..i],
        [.., ScanEvent::Ident { sym, .. }, ScanEvent::Punct { punct: Punct::Colon, .. }]
            if matches!(syms.as_str(*sym), "private" | "protected" | "public") && literal(*sym))
    {
        return false;
    }
    match events.get(i + 1) {
        Some(ScanEvent::Ident { sym, .. })
            if !super::is_scope_keyword(syms.as_str(*sym)) && literal(*sym) => {}
        Some(ScanEvent::Punct { punct: Punct::Tilde, .. }) => {}
        _ => return false,
    }
    entry.body_refs.iter().all(|&id| {
        literal(id)
            // Some system headers suppress GNU attributes for other compilers.
            // Only a one-argument eraser can replace this exact balanced group.
            || (syms.as_str(id) == "__attribute__" && !table.opaque_platform_attribute
                && table.entries.get(&id).is_some_and(|e| e.is_platform() && !e.unstable_evidence))
    })
}
