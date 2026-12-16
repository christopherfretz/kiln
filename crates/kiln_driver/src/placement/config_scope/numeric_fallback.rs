//! Evidence for skipped `#if !defined(NAME)` / `#ifndef NAME` fallback
//! definitions and skipped-arm `#undef NAME` directives under A6.

use kiln_lex::literal::{IntSize, NumberClass, classify_number_in};
use kiln_lex::{Interner, LexOptions, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, DefSource, IncContext, IncKind, IncOutcome, PpRecord,
    SkippedMacro,
};
use kiln_source::fx::FxHashSet;
use kiln_source::{Loc, SourceManager};

use super::{
    A2NeutralityMode, A6Deps, ArmTargetLookup, CondArmMap, NeutralityIndex, PlacementAssumptions,
    PlacementOptions, check_skipped_inclusions_for_neutrality, collect_entered_files,
    has_live_never_entered_header, is_scope_keyword, is_type_head_keyword, short_range_tokens,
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
    live_macro_state_changes(pp, syms, name)
        || pp.skipped_macros().iter().any(|row| row.is_undef() && row.name() == Some(name))
}

fn live_macro_state_changes(pp: &PpRecord, syms: &Interner, name: &str) -> bool {
    pp.undefs().iter().any(|row| syms.as_str(row.name) == name)
        || pp.stack_events().iter().any(|row| syms.as_str(row.name) == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveConstant {
    /// Plain non-negative integer literal (or literal-suffix helper call).
    Integer(u128),
    /// Signed-minimum idiom `(-X - 1)` where `X` is a live integer literal or helper call.
    SignedMin(u128),
}

fn live_constant(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    tokens: &[Token],
) -> Option<LiveConstant> {
    if let Some(value) = live_integer(index, pp, tokens) {
        return Some(LiveConstant::Integer(value));
    }
    let inner = unparenthesized(tokens);
    let [lhs @ .., minus, one] = inner else { return None };
    if minus.kind != TokKind::Punct(Punct::Minus)
        || integer(index.sm, index.opts, *one, "") != Some(1)
    {
        return None;
    }
    let [neg, operand @ ..] = unparenthesized(lhs) else { return None };
    if neg.kind != TokKind::Punct(Punct::Minus) {
        return None;
    }
    Some(LiveConstant::SignedMin(live_integer(index, pp, operand)?))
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

enum FallbackPolicy {
    HeadNeutral,
    EqualValue,
}

// Each audit applies to one live value under one policy. Never reuse an arm
// certified by a command or H3 query to prove a direct numeric mention.
struct FallbackAudit {
    expected: LiveConstant,
    policy: FallbackPolicy,
    arms: FxHashSet<CondIx>,
}

enum FallbackAtom {
    Integer(u128),
    PlainIdent,
}

fn classify_guarded_fallback_atom(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    tokens: &[Token],
) -> Option<FallbackAtom> {
    let [token] = unparenthesized(tokens) else { return None };
    if let Some(value) = integer(sm, opts, *token, "") {
        return Some(FallbackAtom::Integer(value));
    }
    if let TokKind::Identifier(id) = token.kind {
        let spelling = syms.as_str(id);
        if !matches!(spelling, "defined" | "_Pragma" | "__VA_ARGS__" | "__VA_OPT__")
            && !is_scope_keyword(spelling)
            && !is_type_head_keyword(spelling)
        {
            return Some(FallbackAtom::PlainIdent);
        }
    }
    None
}

fn is_guarded_fallback_replacement(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    replacement: &[Token],
    audit: &FallbackAudit,
) -> bool {
    let inner = unparenthesized(replacement);
    if let Some(atom) = classify_guarded_fallback_atom(sm, syms, opts, inner) {
        return match (audit.expected, atom) {
            (LiveConstant::Integer(v), FallbackAtom::Integer(n)) => n == v,
            (LiveConstant::Integer(_) | LiveConstant::SignedMin(_), FallbackAtom::PlainIdent) => {
                matches!(audit.policy, FallbackPolicy::HeadNeutral)
            }
            (LiveConstant::SignedMin(_), FallbackAtom::Integer(_)) => false,
        };
    }
    // Signed-minimum idiom such as `((-INT64_MAX)-1)` or `(-9223372036854775807LL - 1)`.
    let LiveConstant::SignedMin(expected_mag) = audit.expected else { return false };
    let [lhs @ .., minus, one] = inner else { return false };
    if minus.kind != TokKind::Punct(Punct::Minus) || integer(sm, opts, *one, "") != Some(1) {
        return false;
    }
    let [neg, atom @ ..] = unparenthesized(lhs) else { return false };
    if neg.kind != TokKind::Punct(Punct::Minus) {
        return false;
    }
    match classify_guarded_fallback_atom(sm, syms, opts, atom) {
        Some(FallbackAtom::Integer(n)) => n == expected_mag,
        Some(FallbackAtom::PlainIdent) => matches!(audit.policy, FallbackPolicy::HeadNeutral),
        None => false,
    }
}

/// Audits the full physical body `lo..hi` of a non-taken single-arm
/// `#if !defined(name)` / `#ifndef name` fallback guard.
///
/// Permits only balanced nested conditional directives (`#if*`/`#elif*`/`#else`/
/// `#endif`), null `#` directives, and object-like `#define name <replacement>`
/// directives whose replacements pass [`is_guarded_fallback_replacement`]. Any
/// running-text token, `#define` of another name, `#undef`, `#include`,
/// `#pragma`, unknown directive, lex error, or unbalanced nesting fails closed.
#[allow(clippy::too_many_lines)]
fn audit_guarded_fallback_body(
    sm: &SourceManager,
    opts: LexOptions,
    lo: Loc,
    hi: Loc,
    name: &str,
    audit: &FallbackAudit,
) -> bool {
    const MAX_BODY_TOKENS: usize = 512;
    const MAX_NESTING_DEPTH: u32 = 64;

    let (Some((file, start)), Some((end_file, end)), Some((base, _))) =
        (sm.offset_of(lo), sm.offset_of(hi), sm.entry_bounds(lo))
    else {
        return false;
    };
    let Some(distance) = end.checked_sub(start) else { return false };
    if end_file != file
        || Some(distance) != sm.same_entry_distance(lo, hi)
        || sm.is_macro_loc(lo)
        || sm.is_macro_loc(hi)
        || sm.text(file).get(start as usize..end as usize).is_none()
    {
        return false;
    }

    let syms = Interner::new();
    let mut lexer = Lexer::new_in_range(sm, &syms, file, start..end, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut depth = 0u32;
    let mut tokens_lexed = 0usize;
    let mut next_tok = |lexer: &mut Lexer<'_>| -> Option<Token> {
        let tok = lexer.next();
        if !lexer.diagnostics().is_empty() {
            return None;
        }
        tokens_lexed += 1;
        (tokens_lexed <= MAX_BODY_TOKENS).then_some(tok)
    };

    loop {
        let Some(tok) = next_tok(&mut lexer) else { return false };
        if tok.is_eof() {
            return depth == 0 && lexer.offset() == end && lexer.diagnostics().is_empty();
        }
        if tok.kind != TokKind::Punct(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE) {
            return false;
        }
        lexer.set_in_directive(true);
        let Some(dir_tok) = next_tok(&mut lexer) else { return false };
        let ok = match dir_tok.kind {
            TokKind::Eod | TokKind::Eof => true,
            TokKind::Identifier(id) => match syms.as_str(id) {
                "if" | "ifdef" | "ifndef" => {
                    depth += 1;
                    depth <= MAX_NESTING_DEPTH
                        && loop {
                            let Some(t) = next_tok(&mut lexer) else { break false };
                            if t.kind == TokKind::Eod || t.is_eof() {
                                break true;
                            }
                        }
                }
                "elif" | "elifdef" | "elifndef" | "else" => {
                    depth > 0
                        && loop {
                            let Some(t) = next_tok(&mut lexer) else { break false };
                            if t.kind == TokKind::Eod || t.is_eof() {
                                break true;
                            }
                        }
                }
                "endif" => {
                    if depth == 0 {
                        false
                    } else {
                        depth -= 1;
                        loop {
                            let Some(t) = next_tok(&mut lexer) else { break false };
                            if t.kind == TokKind::Eod || t.is_eof() {
                                break true;
                            }
                        }
                    }
                }
                "define" => {
                    let Some(name_tok) = next_tok(&mut lexer) else { return false };
                    let TokKind::Identifier(nid) = name_tok.kind else { return false };
                    if syms.as_str(nid) == name {
                        let mut repl = Vec::new();
                        let complete = loop {
                            let Some(t) = next_tok(&mut lexer) else { break false };
                            if t.kind == TokKind::Eod || t.is_eof() {
                                break true;
                            }
                            if repl.len() == 32 {
                                break false;
                            }
                            repl.push(t);
                        };
                        let func_like = repl.first().is_some_and(|t| {
                            t.kind == TokKind::Punct(Punct::LParen)
                                && !t.flags.contains(TokFlags::LEADING_SPACE)
                        });
                        complete
                            && !func_like
                            && is_guarded_fallback_replacement(sm, &syms, opts, &repl, audit)
                    } else {
                        false
                    }
                }
                _ => false,
            },
            _ => false,
        };
        lexer.set_in_directive(false);
        if !ok || !lexer.diagnostics().is_empty() {
            return false;
        }
    }
}

fn guarded_fallback_arm(
    sm: &SourceManager,
    pp: &PpRecord,
    opts: LexOptions,
    row: &SkippedMacro,
    name: &str,
    audit: &mut FallbackAudit,
) -> Option<CondIx> {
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
    let arm = std::iter::successors(row.cond(), |&c| pp.enclosing(c))
        .filter(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
        .last()?;
    if audit.arms.contains(&arm) {
        return Some(arm);
    }
    let cond = pp.cond(arm);
    let endif = pp.cond(cond.next()?);
    if cond.outcome() != CondOutcome::NotTaken
        || endif.kind() != CondKind::Endif
        || endif.outcome() != CondOutcome::Closes
    {
        return None;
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
    if !audit_guarded_fallback_body(sm, opts, cond.end, endif.hash, name, audit) {
        return None;
    }
    audit.arms.insert(arm);
    Some(arm)
}

fn skipped_undef_arm(
    sm: &SourceManager,
    pp: &PpRecord,
    row: &SkippedMacro,
) -> Option<(CondIx, CondIx)> {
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
    let arm = std::iter::successors(row.cond(), |&c| pp.enclosing(c))
        .filter(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
        .last()?;
    let cond = pp.cond(arm);
    if cond.outcome() != CondOutcome::NotTaken {
        return None;
    }
    let chain = cond.opener().unwrap_or(arm);
    Some((chain, arm))
}

/// Shipped clang resource `<stdint.h>` wrapper contents audited for hosted
/// `#include_next <stdint.h>` dispatch vs freestanding `#else` fallback.
pub(super) const RESOURCE_STDINT_TEXT: &str =
    include_str!("../../../../../resource/include/stdint.h");

const RESOURCE_STDINT_HOSTED_COND: &str = "__STDC_HOSTED__ && __has_include_next(<stdint.h>)";

/// Audited freestanding `#else` fallback definitions inside the shipped
/// resource `<stdint.h>` wrapper: `(macro_name, expected_value, verbatim_directive_line)`.
const RESOURCE_STDINT_ALTERNATIVES: &[(&str, LiveConstant, &str)] = &[
    (
        "INT64_MAX",
        LiveConstant::Integer(9_223_372_036_854_775_807),
        "# define INT64_MAX           INT64_C( 9223372036854775807)",
    ),
    (
        "INT64_MIN",
        LiveConstant::SignedMin(9_223_372_036_854_775_807),
        "# define INT64_MIN         (-INT64_C( 9223372036854775807)-1)",
    ),
    (
        "UINT32_MAX",
        LiveConstant::Integer(4_294_967_295),
        "# define UINT32_MAX         UINT32_C(4294967295)",
    ),
    (
        "UINT64_MAX",
        LiveConstant::Integer(18_446_744_073_709_551_615),
        "# define UINT64_MAX         UINT64_C(18446744073709551615)",
    ),
];

/// The shipped resource wrapper has its own alternative limit definitions in
/// its freestanding `#else` arm. Bind each exception to the audited header
/// contents, verbatim directive spelling, and inactive hosted dispatch arm. A
/// system search path or basename alone cannot establish it.
fn resource_stdint_alternative(
    sm: &SourceManager,
    pp: &PpRecord,
    row: &SkippedMacro,
    name: &str,
    value: LiveConstant,
) -> Option<(CondIx, CondIx)> {
    let &(_, expected_value, expected_directive) =
        RESOURCE_STDINT_ALTERNATIVES.iter().find(|&&(n, _, _)| n == name)?;
    if value != expected_value {
        return None;
    }
    let inc = pp.inc(row.parent()?);
    let file = inc.file?;
    if !inc.resolved_system
        || file != sm.offset_of(row.hash)?.0
        || sm.text(file) != RESOURCE_STDINT_TEXT
        || sm.span_text(row.directive())?.trim_end() != expected_directive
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
        || sm.span_text(hosted.condition())?.trim() != RESOURCE_STDINT_HOSTED_COND
    {
        return None;
    }
    Some((chain, arm))
}

/// Collects the non-live `(chain, arm)` targets proving every skipped `#define`
/// and skipped `#undef` of `name` is unreachable under those arms.
struct DefinitionTargets {
    live_hash: Loc,
    live_value: LiveConstant,
    watched_names: Vec<String>,
    targets: Vec<(CondIx, CondIx)>,
}

fn collect_definition_targets(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    policy: FallbackPolicy,
) -> Option<DefinitionTargets> {
    let sm = index.sm;
    if live_macro_state_changes(pp, index.syms, name) {
        return None;
    }
    let [live] = index.defs_by_name.get(name)?.as_slice() else { return None };
    if live.source != DefSource::File || live.def.is_function_like() || live.def.is_builtin() {
        return None;
    }
    let body: Vec<_> = live.def.body().collect();
    let value = live_constant(index, pp, &body)?;
    let mut watched_names = vec![name.to_owned()];
    for tok in &body {
        if let TokKind::Identifier(id) = tok.kind {
            let s = index.syms.as_str(id);
            if !watched_names.iter().any(|w| w == s) {
                watched_names.push(s.to_owned());
            }
        }
    }
    let mut targets = Vec::new();
    let mut audit = FallbackAudit { expected: value, policy, arms: FxHashSet::default() };
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        let target = if row.is_undef() {
            let (chain, arm) = skipped_undef_arm(sm, pp, row)?;
            if kiln_ast::decl_order::tu_cmp(sm, live.hash, pp.cond(arm).hash)
                != std::cmp::Ordering::Less
            {
                return None;
            }
            (chain, arm)
        } else if row.is_define() && !row.function_like {
            if let Some(arm) = guarded_fallback_arm(sm, pp, index.opts, row, name, &mut audit) {
                if kiln_ast::decl_order::tu_cmp(sm, live.hash, pp.cond(arm).hash)
                    != std::cmp::Ordering::Less
                {
                    return None;
                }
                (arm, arm)
            } else {
                resource_stdint_alternative(sm, pp, row, name, value)?
            }
        } else {
            return None;
        };
        targets.push(target);
    }
    (!targets.is_empty()).then_some(DefinitionTargets {
        live_hash: live.hash,
        live_value: value,
        watched_names,
        targets,
    })
}

/// Proves that every skipped `#define` and skipped `#undef` of `name` is
/// unreachable under the returned A6 conditional-arm receipts (without scanning
/// unrelated skipped `#include`s; callers layer their own skipped-include
/// receipts).
pub(super) fn prove_definitions(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    let dt = collect_definition_targets(index, pp, name, FallbackPolicy::HeadNeutral)?;
    let mut deps = A6Deps::None;
    for (chain, arm) in dt.targets {
        let target @ ArmTargetLookup::Target(_) = arms.arm_target(index.sm, pp, chain, arm) else {
            return None;
        };
        deps.insert_lookup(target);
    }
    matches!(&deps, A6Deps::Known(_)).then_some(deps)
}

/// Returns `true` iff `name` is one of the audited `<stdint.h>` integer-limit
/// macros in [`RESOURCE_STDINT_ALTERNATIVES`] eligible for the A2' platform
/// skipped-include exemption:
/// - its sole live definition (already checked by `collect_definition_targets`
///   for `DefSource::File`, non-function-like, non-builtin, and no live `#undef`
///   / `-U` / macro-stack event) has the expected standard integer constant
///   value in an entered system `<stdint.h>` (never shadowed by `-I`), AND
/// - either **A2'(i)** `name` has a non-system user read `#define` (e.g. a
///   user `#if !defined(UINT64_MAX)` fallback header, making `name` a user
///   macro left alone by platform headers), OR **A2'(ii)** `name` is not open
///   in the unit's cached `open_names` (failing closed if `open_names` fell
///   closed).
fn is_audited_platform_stdint_macro(
    sm: &SourceManager,
    pp: &PpRecord,
    name: &str,
    live_hash: Loc,
    live_value: LiveConstant,
    is_open: impl FnOnce() -> Option<bool>,
) -> bool {
    let Some(&(_, expected_value, _)) =
        RESOURCE_STDINT_ALTERNATIVES.iter().find(|&&(n, _, _)| n == name)
    else {
        return false;
    };
    if live_value != expected_value || !ordinary_file(sm, pp, live_hash) {
        return false;
    }
    let IncContext::Inclusion(live_inc_ix) = pp.inclusion_of(sm, live_hash) else {
        return false;
    };
    let in_stdint = std::iter::successors(Some(live_inc_ix), |&ix| pp.inc(ix).parent())
        .take_while(|&ix| pp.inc(ix).resolved_system)
        .any(|ix| &*pp.inc(ix).written == "<stdint.h>");
    if !in_stdint {
        return false;
    }
    let has_user_read_def = pp.skipped_macros().iter().any(|row| {
        row.is_define() && row.name() == Some(name) && !sm.is_in_system_header(row.hash)
    });
    has_user_read_def || is_open() == Some(false)
}

pub(super) fn prove<'a>(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: impl FnOnce() -> &'a CondArmMap,
    name: &str,
) -> Option<(A6Deps, PlacementAssumptions)> {
    prove_with_policy(index, pp, arms, name, FallbackPolicy::HeadNeutral, || {
        let pindex = index.ast.placement_index(index.sm, std::ptr::from_ref(pp).addr(), || {
            super::super::source_instances(index.sm, pp)
        })?;
        let cs = super::a7::any_observed_or_build(index.ast, index.sm, pp, pindex);
        cs.open_names.as_ref().map(|o| o.contains(name))
    })
}

fn prove_with_policy<'a>(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: impl FnOnce() -> &'a CondArmMap,
    name: &str,
    policy: FallbackPolicy,
    is_open: impl FnOnce() -> Option<bool>,
) -> Option<(A6Deps, PlacementAssumptions)> {
    // A matching fallback may be in the main file or an entered
    // header. The audited resource stdint.h alternative can also be the
    // sole target. None of these cases bypasses the shared checks below
    // for computed operands, their definition paths and skipped includes.
    let dt = collect_definition_targets(index, pp, name, policy)?;
    let entered = collect_entered_files(pp);
    if has_live_never_entered_header(pp, &entered) {
        return None;
    }
    let watched_refs: Vec<&str> = dt.watched_names.iter().map(String::as_str).collect();
    let a2_mode = if is_audited_platform_stdint_macro(
        index.sm,
        pp,
        name,
        dt.live_hash,
        dt.live_value,
        is_open,
    ) {
        A2NeutralityMode::AuditedStdint
    } else {
        A2NeutralityMode::StdintClosure(&watched_refs)
    };
    // Keep the map lazy until both the fallback shape and the cheap
    // inclusion conflicts have been checked, even for a resource-only row.
    let arms = std::cell::LazyCell::new(arms);
    let (mut deps, assumptions) = check_skipped_inclusions_for_neutrality(
        || *arms,
        index,
        pp,
        &entered,
        &PlacementOptions::with_a6(),
        a2_mode,
    )
    .ok()?;
    for (chain, arm) in dt.targets {
        let target @ ArmTargetLookup::Target(_) = arms.arm_target(index.sm, pp, chain, arm) else {
            return None;
        };
        deps.insert_lookup(target);
    }
    matches!(&deps, A6Deps::Known(_)).then_some((deps, assumptions))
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
    // `prove_with_policy` runs `check_skipped_inclusions_for_neutrality`, which
    // already charges every non-platform or opaque skipped `#include` directly
    // into `numeric_mentions` and fails closed on live-elsewhere conflicts.
    if table.all_unstable
        || pp.scope() != kiln_pp::PpRecordScope::Full
        || !super::macro_neutrality_record_complete(pp)
    {
        return;
    }
    let index = std::cell::LazyCell::new(|| NeutralityIndex::new(ast, sm, pp));
    for name in ["UINT64_MAX", "UINT32_MAX"] {
        let sym = interner.intern(name);
        let Some(entry) = table.entries.get(&sym) else { continue };
        if !entry.is_effective_open()
            || !entry.hot_a5
            || !entry.paste_star
            // DEFENSIVE fast rejects for properties also checked on the rows.
            // prove rejects live and skipped function-like definitions. The
            // literal check below and the skipped-body checks in prove exclude
            // a local ## or _Pragma. Stack operations are checked separately
            // by pragma_pushed_or_popped and live_macro_state_changes.
            || entry.any_func_like
            || entry.has_paste
            || entry.has_non_inert_pragma
            // DEFENSIVE. ordinary_file checks prefix ancestry below.
            || entry.defined_in_prefix
            // Only this check bars a skipped #undef from placement. The
            // command query can instead return the inactive arm's receipt.
            || entry.has_undef
            // DEFENSIVE. DefSource::File excludes -D, and
            // live_macro_state_changes catches -U.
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
            // This is the only check that excludes a live #import. Its
            // definition can pass the command proof as DefSource::File.
            || !ordinary_file(sm, pp, live.hash)
            // Skipped resource rows have no DefSource, so they need their
            // own ancestry check even when the live definition is ordinary.
            || pp
                .skipped_macros()
                .iter()
                .any(|row| row.name() == Some(name) && !ordinary_file(sm, pp, row.hash))
        {
            continue;
        }
        // An excluded identifier can be head-neutral without demonstrating
        // that every nested definition spells the same integer.
        // Pass `entry.is_open()` directly to avoid re-entering
        // `ConfigScopeIndex::build`'s `OnceLock`.
        let is_open = entry.is_open();
        if let Some(proof) = prove_with_policy(
            &index,
            pp,
            || arms,
            name,
            FallbackPolicy::EqualValue,
            || Some(is_open),
        ) {
            table.numeric_mentions.insert(sym, proof);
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

#[cfg(test)]
mod tests {
    use super::{RESOURCE_STDINT_ALTERNATIVES, RESOURCE_STDINT_HOSTED_COND, RESOURCE_STDINT_TEXT};

    #[test]
    fn resource_stdint_alternatives_appear_verbatim_under_else_arm() {
        let mut depth: Option<usize> = None;
        let mut in_else = false;
        let mut else_lines: Vec<&str> = Vec::new();
        for line in RESOURCE_STDINT_TEXT.lines() {
            let trimmed = line.trim();
            let dir = trimmed.strip_prefix('#').map(str::trim_start);
            if let Some(d) = depth {
                if let Some(rest) = dir {
                    if rest.starts_with("if") {
                        depth = Some(d + 1);
                    } else if rest.starts_with("endif") {
                        if d == 0 {
                            break;
                        }
                        depth = Some(d - 1);
                    } else if d == 0 && rest.starts_with("else") {
                        in_else = true;
                        continue;
                    }
                }
                if in_else {
                    else_lines.push(line.trim_end());
                }
            } else if let Some(rest) = dir
                && let Some(cond) = rest.strip_prefix("if")
                && cond.trim() == RESOURCE_STDINT_HOSTED_COND
            {
                depth = Some(0);
            }
        }
        assert!(in_else, "expected hosted dispatch #else arm in resource/include/stdint.h");
        assert!(!RESOURCE_STDINT_ALTERNATIVES.is_empty());
        for &(name, value, expected_directive) in RESOURCE_STDINT_ALTERNATIVES {
            assert!(
                else_lines.contains(&expected_directive),
                "audited resource <stdint.h> alternative for `{name}` not found verbatim under `#else`: {expected_directive:?}"
            );
            let i64_max = u128::from(i64::MAX.cast_unsigned());
            let expected = match name {
                "INT64_MAX" => super::LiveConstant::Integer(i64_max),
                "INT64_MIN" => super::LiveConstant::SignedMin(i64_max),
                "UINT32_MAX" => super::LiveConstant::Integer(u128::from(u32::MAX)),
                "UINT64_MAX" => super::LiveConstant::Integer(u128::from(u64::MAX)),
                _ => panic!("unaudited alternative {name}"),
            };
            assert_eq!(value, expected);
        }
    }
}
