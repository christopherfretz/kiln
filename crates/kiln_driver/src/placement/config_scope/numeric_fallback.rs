//! Evidence for a skipped, single-definition integer fallback.

use kiln_lex::literal::{IntSize, NumberClass, classify_number_in};
use kiln_lex::{Interner, LexOptions, Lexer, Punct, TokKind, Token};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, DefSource, IncContext, IncKind, IncOutcome, PpRecord,
    SkippedMacro,
};
use kiln_source::{Loc, SourceManager};

use super::{
    A6Deps, ArmTargetLookup, CondArmMap, NeutralityIndex, PlacementOptions,
    check_skipped_inclusions_for_neutrality, collect_entered_files, has_live_never_entered_header,
    short_range_tokens,
};

/// Extracts the integer value from a plain pp-number after an optional paste.
/// The pasted spelling itself must still lex as an ordinary integer.
fn integer(sm: &SourceManager, opts: LexOptions, token: Token, suffix: &str) -> Option<u128> {
    if token.kind != TokKind::PpNumber {
        return None;
    }
    let spelling = sm.span_text(token.span)?;
    let mut spelling = kiln_lex::clean(spelling, token.kind, opts.trigraphs);
    spelling.push_str(suffix);
    let number = classify_number_in(&spelling, opts.std, opts.c);
    let NumberClass::Integer(lit) = number.class else { return None };
    if number.has_error
        || lit.imaginary
        || lit.ud_suffix.is_some()
        || !matches!(lit.suffix.size, IntSize::None | IntSize::Long | IntSize::LongLong)
    {
        return None;
    }
    lit.value()
}

fn unparenthesized(mut tokens: &[Token]) -> &[Token] {
    while let [first, middle @ .., last] = tokens {
        if first.kind != TokKind::Punct(Punct::LParen) || last.kind != TokKind::Punct(Punct::RParen)
        {
            break;
        }
        tokens = middle;
    }
    tokens
}

pub(super) fn macro_state_changes(pp: &PpRecord, syms: &Interner, name: &str) -> bool {
    pp.undefs().iter().any(|row| syms.as_str(row.name) == name)
        || pp.stack_events().iter().any(|row| syms.as_str(row.name) == name)
        || pp.skipped_macros().iter().any(|row| row.is_undef() && row.name() == Some(name))
}

fn live_integer(index: &NeutralityIndex<'_>, pp: &PpRecord, tokens: &[Token]) -> Option<u128> {
    match unparenthesized(tokens) {
        [number] => integer(index.sm, index.opts, *number, ""),
        [name, open, number, close]
            if open.kind == TokKind::Punct(Punct::LParen)
                && close.kind == TokKind::Punct(Punct::RParen) =>
        {
            let TokKind::Identifier(sym) = name.kind else { return None };
            let name = index.syms.as_str(sym);
            if !index.literal_suffix_helpers.contains(name)
                || macro_state_changes(pp, index.syms, name)
            {
                return None;
            }
            let mut value = None;
            for definition in index.defs_by_name.get(name)? {
                if !matches!(definition.source, DefSource::File | DefSource::Predefined) {
                    return None;
                }
                let TokKind::Identifier(suffix) = definition.def.body().nth(2)?.kind else {
                    return None;
                };
                let pasted = integer(index.sm, index.opts, *number, index.syms.as_str(suffix))?;
                if value.is_some_and(|v| v != pasted) {
                    return None;
                }
                value = Some(pasted);
            }
            value
        }
        _ => None,
    }
}

pub(super) fn range_tokens(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    lo: Loc,
    hi: Loc,
    directive: bool,
) -> Option<Vec<Token>> {
    let (file, start) = sm.offset_of(lo)?;
    let (end_file, end) = sm.offset_of(hi)?;
    let (base, _) = sm.entry_bounds(lo)?;
    if end_file != file
        || Some(end.checked_sub(start)?) != sm.same_entry_distance(lo, hi)
        || sm.is_macro_loc(lo)
        || sm.is_macro_loc(hi)
        || sm.text(file).get(start as usize..end as usize).is_none()
    {
        return None;
    }
    let mut lexer = Lexer::new_in_range(sm, syms, file, start..end, base, opts);
    lexer.set_in_directive(directive);
    lexer.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next();
        if token.is_eof() || token.kind == TokKind::Eod {
            return (lexer.offset() == end && lexer.diagnostics().is_empty()).then_some(tokens);
        }
        // The longest accepted condition or replacement is only a few
        // tokens; keep scanning unrelated skipped text bounded.
        if tokens.len() == 32 {
            return None;
        }
        tokens.push(token);
    }
}

fn fallback_guard(
    sm: &SourceManager,
    pp: &PpRecord,
    opts: LexOptions,
    row: &SkippedMacro,
    name: &str,
) -> Option<CondIx> {
    let arm = row.cond()?;
    let cond = pp.cond(arm);
    let endif = pp.cond(cond.next()?);
    if cond.outcome() != CondOutcome::NotTaken
        || endif.kind() != CondKind::Endif
        || endif.outcome() != CondOutcome::Closes
    {
        return None;
    }
    match (row.parent(), pp.inclusion_of(sm, row.hash)) {
        (None, IncContext::Main) => {}
        (Some(parent), IncContext::Inclusion(actual)) if parent == actual => {
            let inc = pp.inc(parent);
            if !matches!(inc.kind, IncKind::Include | IncKind::IncludeNext)
                || !matches!(inc.outcome, IncOutcome::Entered { .. })
            {
                return None;
            }
        }
        _ => return None,
    }
    let syms = Interner::new();
    let toks = short_range_tokens(sm, &syms, opts, cond.cond, cond.end, true)?;
    let name_kind = TokKind::Identifier(syms.intern(name));
    let defined = TokKind::Identifier(syms.intern("defined"));
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    match (cond.kind(), kinds.as_slice()) {
        (CondKind::Ifndef, [id]) if *id == name_kind => {}
        (CondKind::If, [TokKind::Punct(Punct::Exclaim), d, id])
            if *d == defined && *id == name_kind => {}
        (
            CondKind::If,
            [
                TokKind::Punct(Punct::Exclaim),
                d,
                TokKind::Punct(Punct::LParen),
                id,
                TokKind::Punct(Punct::RParen),
            ],
        ) if *d == defined && *id == name_kind => {}
        _ => return None,
    }
    // This excludes other directives, ordinary tokens and scope changes.
    if !short_range_tokens(sm, &syms, opts, cond.end, row.hash, false)?.is_empty()
        || !short_range_tokens(sm, &syms, opts, row.end, endif.hash, false)?.is_empty()
    {
        return None;
    }
    Some(arm)
}

fn skipped_integer(
    sm: &SourceManager,
    opts: LexOptions,
    row: &SkippedMacro,
    name: &str,
) -> Option<u128> {
    let syms = Interner::new();
    let toks = short_range_tokens(sm, &syms, opts, row.hash, row.end, true)?;
    let [hash, directive, macro_name, replacement @ ..] = toks.as_slice() else { return None };
    if hash.kind != TokKind::Punct(Punct::Hash)
        || directive.kind != TokKind::Identifier(syms.intern("define"))
        || macro_name.kind != TokKind::Identifier(syms.intern(name))
        || macro_name.span != row.name_span
    {
        return None;
    }
    let [number] = unparenthesized(replacement) else { return None };
    integer(sm, opts, *number, "")
}

const RESOURCE_MAXIMA: &[(&str, u128, &str)] = &[
    ("UINT64_MAX", u64::MAX as u128, "UINT64_C(18446744073709551615)"),
    ("UINT32_MAX", u32::MAX as u128, "UINT32_C(4294967295)"),
];

/// The shipped resource wrapper has its own alternative integer definitions.
/// Bind this exception to the audited header contents and the inactive hosted
/// dispatch arm. A system search path or basename alone cannot establish it.
fn resource_stdint_alternative(
    sm: &SourceManager,
    pp: &PpRecord,
    row: &SkippedMacro,
    name: &str,
    value: u128,
) -> Option<(CondIx, CondIx)> {
    let &(_, _, replacement) =
        RESOURCE_MAXIMA.iter().find(|&&(n, v, _)| n == name && v == value)?;
    let inc = pp.inc(row.parent()?);
    let file = inc.file?;
    if !inc.resolved_system
        || file != sm.offset_of(row.hash)?.0
        || sm.text(file) != include_str!("../../../../../resource/include/stdint.h")
        || !sm.span_text(row.directive())?.split_whitespace().eq(["#", "define", name, replacement])
    {
        return None;
    }
    // A skipped directive already records its innermost group. Follow
    // those links instead of building the unit-wide location index.
    let arm = std::iter::successors(row.cond(), |&c| pp.enclosing(c))
        .find(|&c| pp.cond(c).outcome() == CondOutcome::NotTaken)?;
    let alt = pp.cond(arm);
    let chain = alt.opener()?;
    let hosted = pp.cond(chain);
    if alt.kind() != CondKind::Else
        || hosted.outcome() != CondOutcome::Taken
        || sm.span_text(hosted.condition())?.trim()
            != "__STDC_HOSTED__ && __has_include_next(<stdint.h>)"
    {
        return None;
    }
    Some((chain, arm))
}

pub(super) fn prove<'a>(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: impl FnOnce() -> &'a CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    let sm = index.sm;
    if macro_state_changes(pp, index.syms, name) {
        return None;
    }
    let [live] = index.defs_by_name.get(name)?.as_slice() else { return None };
    if live.source != DefSource::File || live.def.is_function_like() || live.def.is_builtin() {
        return None;
    }
    let body: Vec<_> = live.def.body().collect();
    let value = live_integer(index, pp, &body)?;
    let mut targets = Vec::new();
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if !row.is_define() || row.function_like {
            return None;
        }
        let target = if let Some(arm) = fallback_guard(sm, pp, index.opts, row, name) {
            if kiln_ast::decl_order::tu_cmp(sm, live.hash, pp.cond(arm).hash)
                != std::cmp::Ordering::Less
                || skipped_integer(sm, index.opts, row, name)? != value
            {
                return None;
            }
            (arm, arm)
        } else {
            resource_stdint_alternative(sm, pp, row, name, value)?
        };
        targets.push(target);
    }
    // A matching literal fallback may be in the main file or an entered
    // header. The audited resource stdint.h alternative can also be the
    // sole target. None of these cases bypasses the shared checks below
    // for computed operands, their definition paths and skipped includes.
    if targets.is_empty() {
        return None;
    }
    let entered = collect_entered_files(pp);
    if has_live_never_entered_header(pp, &entered) {
        return None;
    }
    // Keep the map lazy until both the fallback shape and the cheap
    // inclusion conflicts have been checked, even for a resource-only row.
    let arms = std::cell::LazyCell::new(arms);
    let mut deps = check_skipped_inclusions_for_neutrality(
        || *arms,
        index,
        pp,
        &entered,
        &PlacementOptions::with_a6(),
    )
    .ok()?;
    for (chain, arm) in targets {
        let target @ ArmTargetLookup::Target(_) = arms.arm_target(sm, pp, chain, arm) else {
            return None;
        };
        deps.insert_lookup(target);
    }
    matches!(&deps, A6Deps::Known(_)).then_some(deps)
}

/// A direct mention can ignore the paste reached through the resource arm
/// only after accounting for every definition. Keep this evidence out of
/// the name closure: a caller or alias of the macro has no such proof.
pub(super) fn index_mentions(
    ast: &super::Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    arms: &CondArmMap,
    interner: &Interner,
    skipped: &super::SkippedHeaderCache,
    table: &mut super::NameTable,
) {
    if table.all_unstable
        || pp.scope() != kiln_pp::PpRecordScope::Full
        || !super::macro_neutrality_record_complete(pp)
    {
        return;
    }
    let index = std::cell::LazyCell::new(|| NeutralityIndex::new(ast, sm, pp));
    for &(name, _, _) in RESOURCE_MAXIMA {
        let sym = interner.intern(name);
        let Some(entry) = table.entries.get(&sym) else { continue };
        if !entry.is_effective_open()
            || !entry.hot_a5
            || !entry.paste_star
            // DEFENSIVE fast rejects for properties also checked on the rows.
            // prove rejects live and skipped function-like definitions. The
            // literal check below and the skipped-body checks in prove exclude
            // a local ## or _Pragma. Stack operations are checked separately
            // by pragma_pushed_or_popped and macro_state_changes.
            || entry.any_func_like
            || entry.has_paste
            || entry.has_non_inert_pragma
            // DEFENSIVE: ordinary_file walks prefix ancestry below. In prove,
            // DefSource::File excludes -D and forced definitions, while
            // macro_state_changes catches -U and live or skipped #undef.
            || entry.defined_in_prefix
            || entry.has_undef
            || entry.cmdline
            || table.pragma_pushed_or_popped.contains(&sym)
            || skipped.files.values().any(|file| file.macro_ops.iter().any(|&(n, _)| n == sym))
        {
            continue;
        }
        let Some([live]) = index.defs_by_name.get(name).map(Vec::as_slice) else { continue };
        // The command query also admits suffix helpers. Here the live body
        // must be a literal, and no prefix may supply even a system row.
        let body: Vec<_> = live.def.body().collect();
        let [number] = unparenthesized(&body) else { continue };
        if integer(sm, index.opts, *number, "").is_none()
            // DEFENSIVE for the live row: prove rejects ForcedInclude.
            // Skipped resource rows have no DefSource, so they need their
            // own ancestry check even when the live definition is ordinary.
            || !ordinary_file(sm, pp, live.hash)
            || pp
                .skipped_macros()
                .iter()
                .any(|row| row.name() == Some(name) && !ordinary_file(sm, pp, row.hash))
        {
            continue;
        }
        if let Some(arms) = prove(&index, pp, || arms, name) {
            table.numeric_mentions.insert(sym, arms);
        }
    }
}

fn ordinary_file(sm: &SourceManager, pp: &PpRecord, at: Loc) -> bool {
    match pp.inclusion_of(sm, at) {
        IncContext::Main => true,
        IncContext::Inclusion(i) => std::iter::successors(Some(i), |&j| pp.inc(j).parent())
            .all(|j| matches!(pp.inc(j).kind, IncKind::Include | IncKind::IncludeNext)),
        _ => false,
    }
}
