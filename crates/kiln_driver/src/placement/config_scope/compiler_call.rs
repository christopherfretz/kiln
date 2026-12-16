//! Closed compiler-call replacements and direct function specifiers for placement.

use super::defined_pieces::Pieces;
use kiln_lex::{Interner, Lexer, Punct, TokKind, Token};
use kiln_pp::{CondIx, CondKind, CondOutcome, DefSource, PpRecord, Read, SkippedMacro};
use kiln_source::Span;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{
    A6Deps, ArmTargetLookup, CanonDef, CanonTok, CondArmMap, NameEntry, NameTable, NeutralityIndex,
    NormArmCond, NormTok, ScanEvent, condition_stack,
};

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

pub(super) fn skipped_define_tokens(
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
pub(super) fn definition_tests_operand(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
) -> bool {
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

pub(super) fn may_spell(index: &NeutralityIndex<'_>, text: &str, name: &str) -> bool {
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
pub(super) fn untested(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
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

/// With no evaluated reads, conservatively follow all possible definitions.
/// Keep the scratch symbols separate from those of the parsed unit.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Summary {
    pieces: Pieces,
    paste: bool,
}

impl Summary {
    fn extend(&mut self, other: Self) {
        self.pieces.extend(other.pieces);
        self.paste |= other.paste;
    }
}

#[derive(Default)]
struct ConditionReach {
    summary: Summary,
    names: FxHashSet<Symbol>,
}

impl ConditionReach {
    fn token(
        &mut self,
        index: &NeutralityIndex<'_>,
        syms: &Interner,
        t: Token,
        params: Option<&[Symbol]>,
    ) -> Option<()> {
        match t.kind {
            TokKind::Punct(Punct::HashHash) if params.is_some() => self.summary.paste = true,
            TokKind::Identifier(id) => {
                let name = syms.as_str(id);
                if params.is_some() && name == "defined" {
                    return None;
                }
                if !params.is_some_and(|p| p.contains(&id)) && self.names.insert(id) {
                    self.summary.pieces.insert(name);
                }
            }
            TokKind::PpNumber => self.summary.pieces.insert(index.sm.span_text(t.span)?),
            _ => {}
        }
        Some(())
    }

    /// Read the whole logical line. Real skipped conditions can be much
    /// longer than the bounded compiler-call replacement templates.
    fn scan(
        &mut self,
        index: &NeutralityIndex<'_>,
        syms: &Interner,
        span: Span,
        definition: Option<&SkippedMacro>,
    ) -> Option<()> {
        let sm = index.sm;
        let (file, start) = sm.offset_of(span.lo)?;
        let (_, end) = sm.offset_of(span.hi)?;
        let (base, _) = sm.entry_bounds(span.lo)?;
        sm.span_text(span)?;
        if sm.same_entry_distance(span.lo, span.hi)? != end.checked_sub(start)? {
            return None;
        }
        let mut lexer = Lexer::new_in_range(sm, syms, file, start..end, base, index.opts);
        lexer.set_in_directive(true);
        lexer.set_keep_comments(false);
        let mut params = Vec::new();
        if definition.is_some_and(SkippedMacro::is_function_like) {
            if lexer.next().kind != TokKind::Punct(Punct::LParen) {
                return None;
            }
            loop {
                let token = lexer.next();
                match token.kind {
                    TokKind::Punct(Punct::RParen) => break,
                    TokKind::Identifier(id) => params.push(id),
                    TokKind::Punct(Punct::Ellipsis) => params.push(syms.intern("__VA_ARGS__")),
                    TokKind::Punct(Punct::Comma) => {}
                    _ => return None,
                }
            }
        }
        loop {
            let token = lexer.next();
            if token.is_eof() || token.kind == TokKind::Eod {
                return (lexer.offset() == end && lexer.diagnostics().is_empty()).then_some(());
            }
            self.token(index, syms, token, definition.map(|_| params.as_slice()))?;
        }
    }
}

/// Parse each reached name once. A reached spelling of `defined` or
/// unreadable body rejects the whole record immediately. Neither result
/// depends on the condition that first led to the name.
fn definition_summary(
    index: &NeutralityIndex<'_>,
    syms: &Interner,
    skipped: &FxHashMap<&str, Vec<&SkippedMacro>>,
    id: Symbol,
) -> Option<ConditionReach> {
    let mut reach = ConditionReach::default();
    let name = syms.as_str(id);
    if let Some(defs) = index.defs_by_name.get(name) {
        let intern = |id| syms.intern(index.syms.as_str(id));
        for def in defs {
            let params: Vec<_> = def.def.params().iter().copied().map(intern).collect();
            for mut token in def.def.body() {
                if let TokKind::Identifier(id) = token.kind {
                    token.kind = TokKind::Identifier(intern(id));
                }
                reach.token(index, syms, token, Some(&params))?;
            }
        }
    }
    if let Some(rows) = skipped.get(name) {
        for def in rows {
            reach.scan(index, syms, Span::new(def.name_span.hi, def.end), Some(def))?;
        }
    }
    Some(reach)
}

#[derive(Default)]
struct Node {
    summary: Summary,
    users: Vec<Symbol>,
}

/// Propagate only new bits back to callers. Cycles converge without
/// recursion: each edge can transmit at most one change per summary bit.
fn close_names(graph: &mut FxHashMap<Symbol, Node>) {
    let mut changed: Vec<_> = graph
        .iter()
        .filter_map(|(&id, node)| (node.summary != Summary::default()).then_some(id))
        .collect();
    while let Some(id) = changed.pop() {
        let summary = graph[&id].summary;
        for i in 0..graph[&id].users.len() {
            let user = graph[&id].users[i];
            let node = graph.get_mut(&user).expect("reachable caller");
            let old = node.summary;
            node.summary.extend(summary);
            if old != node.summary {
                changed.push(user);
            }
        }
    }
}

pub(super) struct ResultForUnit {
    source: usize,
    opts: kiln_lex::LexOptions,
    result: Option<()>,
}

pub(super) fn cached_unevaluated(index: &NeutralityIndex<'_>, pp: &PpRecord) -> Option<()> {
    let source = std::ptr::from_ref(index.sm).addr();
    if let Some(facts) = super::record_facts(pp) {
        let unit = facts.reach.get_or_init(|| ResultForUnit {
            source,
            opts: index.opts,
            result: check_unevaluated(index, pp),
        });
        if unit.source == source && unit.opts == index.opts {
            return unit.result;
        }
    }
    check_unevaluated(index, pp)
}

fn check_unevaluated(index: &NeutralityIndex<'_>, pp: &PpRecord) -> Option<()> {
    let syms = Interner::new();
    let mut skipped = FxHashMap::<_, Vec<_>>::default();
    for row in pp.skipped_macros().iter().filter(|r| r.is_define()) {
        if let Some(name) = row.name() {
            skipped.entry(name).or_default().push(row);
        }
    }
    let mut conditions = Vec::new();
    let mut graph = FxHashMap::<Symbol, Node>::default();
    let mut pending = Vec::new();
    for row in pp.conds() {
        if !matches!(row.outcome(), CondOutcome::Dead | CondOutcome::NotEvaluated)
            || !matches!(row.kind(), CondKind::If | CondKind::Elif)
        {
            continue;
        }
        let mut reach = ConditionReach::default();
        reach.scan(index, &syms, row.condition(), None)?;
        for &id in &reach.names {
            graph.entry(id).or_insert_with(|| {
                pending.push(id);
                Node::default()
            });
        }
        conditions.push(reach);
    }
    while let Some(id) = pending.pop() {
        let reach = definition_summary(index, &syms, &skipped, id)?;
        graph.get_mut(&id)?.summary = reach.summary;
        for dep in reach.names {
            graph
                .entry(dep)
                .or_insert_with(|| {
                    pending.push(dep);
                    Node::default()
                })
                .users
                .push(id);
        }
    }
    close_names(&mut graph);
    for reach in conditions {
        let mut summary = reach.summary;
        for name in reach.names {
            summary.extend(graph[&name].summary);
        }
        if summary.paste && summary.pieces.can_form_defined() {
            return None;
        }
    }
    Some(())
}

/// Refuses when any evaluated condition obtained a `defined` operator from
/// macro expansion, or when any unevaluated `#if` or `#elif` can reach
/// `defined` (directly or via token pasting) through live or skipped
/// definitions.
pub(super) fn check_expanded_defined(index: &NeutralityIndex<'_>, pp: &PpRecord) -> Option<()> {
    // Expansion can assemble the operator and its operand in different
    // macros, even pasting the operand. Spelling checks alone cannot prove
    // that such a condition leaves the call identifiers untested.
    if (0..pp.conds().len())
        .any(|i| pp.reads(CondIx::from_index(i)).iter().any(Read::is_expanded_defined))
    {
        return None;
    }

    cached_unevaluated(index, pp)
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

    check_expanded_defined(index, pp)?;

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

fn is_closed_specifier_ident(syms: &Interner, table: &NameTable, id: Symbol) -> bool {
    let literal = !super::is_fixed_builtin_macro(syms.as_str(id))
        && table
            .entries
            .get(&id)
            .is_none_or(|e| !e.is_open() && !e.has_def() && !e.unstable_evidence);
    literal
        // Some system headers suppress GNU attributes for other compilers.
        // Only a one-argument eraser can replace this exact balanced group.
        || (syms.as_str(id) == "__attribute__"
            && !table.opaque_platform_attribute
            && table
                .entries
                .get(&id)
                .is_some_and(|e| e.is_platform() && !e.unstable_evidence))
}

/// True iff every read definition of `sym` in the unit satisfies
/// [`specifier_body`] with closed identifiers, has a live user file
/// definition, and cannot be altered by external openings, platform or prefix
/// definitions, `#undef`, conflicting live definitions, pragma macro-stack
/// operations, or unread skipped inclusions.
pub(super) fn proved_specifier_macro(
    syms: &Interner,
    table: &NameTable,
    sym: Symbol,
    entry: &NameEntry,
    any_unread_skipped_include: bool,
) -> bool {
    if any_unread_skipped_include
        || entry.non_specifier_def
        || !entry.live_user_def
        || entry.is_open()
        || entry.platform_def
        || entry.has_undef
        || entry.defined_in_prefix
        || entry.live_unstable_evidence
        || table.pragma_pushed_or_popped.contains(&sym)
    {
        return false;
    }
    entry.body_refs.iter().all(|&id| is_closed_specifier_ident(syms, table, id))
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
    entry.body_refs.iter().all(|&id| is_closed_specifier_ident(syms, table, id))
}
