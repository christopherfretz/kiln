//! Token-level scope-neutrality scan for skipped conditional arms
//! (spec/pp.md "Preprocessing record", WP-5217).
//!
//! Answers whether an unread conditional arm leaves the enclosing namespace
//! and linkage-specification scope unchanged at its end without parsing the
//! arm or interning any skipped identifiers into the main [`Interner`].

use kiln_lex::{
    Interner, LexMode, LexOptions, LexSeverity, Lexer, Punct, Symbol, TokFlags, TokKind, Token,
};
use kiln_snap::Snap;
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager, Span};

use super::{CondIx, Conditional};
use crate::macros::MacroTable;

/// Whether an unread (skipped) conditional arm, or every unread arm of a
/// conditional chain, leaves the enclosing namespace and linkage-specification
/// scope unchanged at its end (spec/pp.md "Preprocessing record", WP-5217).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Snap)]
pub enum ScopeNeutrality {
    /// Proven to leave the enclosing namespace and linkage-specification scope
    /// unchanged (including arms that open and cleanly close their own
    /// namespace or linkage-specification blocks with balanced braces).
    Neutral,
    /// Detected a namespace open, linkage-specification open, or brace
    /// imbalance crossing the arm boundary, or closing an enclosing scope even
    /// if another scope is opened later in the same arm.
    ChangesScope {
        /// Number of unclosed scope/brace openings remaining at the end of the
        /// arm (after accounting for any enclosing scopes closed).
        opens: u32,
        /// Number of enclosing scopes/braces closed by the arm (maximum brace
        /// depth dip below zero).
        closes: u32,
        /// Source span of the first offending token (the first unmatched `}`,
        /// or the first unclosed `namespace` / `extern` / `export` / `{`).
        at: Span,
    },
    /// The scan could not prove scope neutrality (for example: an active or
    /// skipped macro with unbalanced braces or `##`, an unread `#include` /
    /// `#include_next` / `#import`, an unterminated literal, raw string, or
    /// block comment, or an unterminated/malformed conditional). Consumers
    /// must fail closed.
    Unknown,
}

/// Output of scanning one top-level skipped conditional arm (including any
/// nested `Dead` arms inside it).
pub(crate) struct ScanResult {
    /// Neutrality of every scanned arm (`(cond_ix, neutrality)`), including the
    /// outer skipped arm and any nested `Dead` arms, in ascending `CondIx`
    /// order.
    pub(crate) arms: Vec<(CondIx, ScopeNeutrality)>,
    /// Macro names newly defined by a skipped `#define` whose replacement list
    /// contains scope-affecting tokens (unbalanced braces, `##`, or another
    /// hazardous macro).
    pub(crate) new_hazardous_macros: Vec<Box<str>>,
}

#[derive(Default)]
struct BranchState {
    depth: i32,
    min_depth: i32,
    first_close: Option<Span>,
    open_stack: Vec<Span>,
    pending_scope_kw: Option<Span>,
    unknown: bool,
    nested_non_neutral: Option<ScopeNeutrality>,
}

impl BranchState {
    fn on_lbrace(&mut self, span: Span) {
        let at = self.pending_scope_kw.take().unwrap_or(span);
        self.depth = self.depth.saturating_add(1);
        self.open_stack.push(at);
    }

    fn on_rbrace(&mut self, span: Span) {
        self.pending_scope_kw = None;
        self.depth = self.depth.saturating_sub(1);
        if self.open_stack.pop().is_none() {
            self.min_depth = self.min_depth.min(self.depth);
            if self.first_close.is_none() {
                self.first_close = Some(span);
            }
        }
    }

    fn apply_uniform_delta(&mut self, opens: u32, closes: u32, at: Span) {
        if opens == 0 && closes == 0 {
            return;
        }
        self.pending_scope_kw = None;
        for _ in 0..closes {
            self.depth = self.depth.saturating_sub(1);
            if self.open_stack.pop().is_none() {
                self.min_depth = self.min_depth.min(self.depth);
                if self.first_close.is_none() {
                    self.first_close = Some(at);
                }
            }
        }
        for _ in 0..opens {
            self.depth = self.depth.saturating_add(1);
            self.open_stack.push(at);
        }
    }

    fn record_nested_non_neutral(&mut self, neutrality: ScopeNeutrality) {
        match neutrality {
            ScopeNeutrality::Neutral => {}
            ScopeNeutrality::Unknown => {
                self.unknown = true;
            }
            cs @ ScopeNeutrality::ChangesScope { .. } => {
                if self.nested_non_neutral.is_none() {
                    self.nested_non_neutral = Some(cs);
                }
            }
        }
    }

    fn finalize(&self) -> ScopeNeutrality {
        if self.unknown {
            return ScopeNeutrality::Unknown;
        }
        let closes = u32::try_from(-self.min_depth).unwrap_or(u32::MAX);
        let opens = u32::try_from(self.depth - self.min_depth).unwrap_or(u32::MAX);
        let own = if closes == 0 && opens == 0 {
            None
        } else {
            let at = self
                .first_close
                .or_else(|| self.open_stack.first().copied())
                .unwrap_or(Span::INVALID);
            Some(ScopeNeutrality::ChangesScope { opens, closes, at })
        };
        match (own, self.nested_non_neutral) {
            (
                Some(a @ ScopeNeutrality::ChangesScope { at: a_at, .. }),
                Some(b @ ScopeNeutrality::ChangesScope { at: b_at, .. }),
            ) => {
                if a_at.lo <= b_at.lo {
                    a
                } else {
                    b
                }
            }
            (Some(a), _) => a,
            (None, Some(b)) => b,
            (None, None) => ScopeNeutrality::Neutral,
        }
    }
}

struct NestedCond {
    current_arm: Option<CondIx>,
    has_else: bool,
    arms: Vec<ScopeNeutrality>,
}

/// Scans a completed top-level skipped conditional arm (`arm_ix`) covering
/// `lo..hi` in `file` (at file instance `base`).
///
/// Uses `scratch` as a private interner so the main `main_interner` is never
/// mutated when recording is enabled.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn scan_skipped_arm(
    sm: &SourceManager,
    file: FileId,
    base: Loc,
    lo: u32,
    hi: u32,
    mut lex_opts: LexOptions,
    arm_ix: CondIx,
    dead_rows: &[(CondIx, &Conditional)],
    macros: &MacroTable,
    main_interner: &Interner,
    scratch: &Interner,
    prior_hazardous: &[Box<str>],
) -> ScanResult {
    if lo >= hi {
        return ScanResult {
            arms: vec![(arm_ix, ScopeNeutrality::Neutral)],
            new_hazardous_macros: Vec::new(),
        };
    }

    lex_opts.keep_comments = false;
    let mut lexer = Lexer::new_in_range(sm, scratch, file, lo..hi, base, lex_opts);
    lexer.set_start_of_line(true);

    let mut branch_stack = vec![BranchState::default()];
    let mut cond_stack: Vec<NestedCond> = Vec::new();
    let mut arm_results: Vec<(CondIx, ScopeNeutrality)> = Vec::new();
    let mut dead_cursor = 0usize;
    let mut macro_cache: FxHashMap<Symbol, bool> = FxHashMap::default();
    let mut visiting: Vec<Symbol> = Vec::new();
    let mut local_hazardous: Vec<Box<str>> = Vec::new();
    let mut peeked: Option<Token> = None;
    let mut prev_punct: Option<Punct> = None;

    let mut next_dead = |hash: Loc| -> Option<CondIx> {
        while dead_cursor < dead_rows.len() && dead_rows[dead_cursor].1.hash < hash {
            dead_cursor += 1;
        }
        if dead_cursor < dead_rows.len() && dead_rows[dead_cursor].1.hash == hash {
            let ix = dead_rows[dead_cursor].0;
            dead_cursor += 1;
            Some(ix)
        } else {
            None
        }
    };

    loop {
        let tok = match peeked.take() {
            Some(t) => t,
            None => lexer.next(),
        };
        if tok.kind == TokKind::Eof {
            break;
        }

        // Directive line inside the skipped arm.
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            prev_punct = None;
            let hash_loc = tok.span.lo;
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            let dir_name = match dir_tok.kind {
                TokKind::Identifier(sym) => Some(scratch.as_str(sym)),
                _ => None,
            };
            match dir_name {
                Some("if" | "ifdef" | "ifndef") => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    if drain_lex_error(&mut lexer)
                        && let Some(b) = branch_stack.last_mut()
                    {
                        b.unknown = true;
                    }
                    let dead_ix = next_dead(hash_loc);
                    cond_stack.push(NestedCond {
                        current_arm: dead_ix,
                        has_else: false,
                        arms: Vec::new(),
                    });
                    branch_stack.push(BranchState::default());
                }
                Some("elif" | "elifdef" | "elifndef") => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    let dead_ix = next_dead(hash_loc);
                    if let Some(nested) = cond_stack.last_mut() {
                        let mut b = branch_stack.pop().unwrap_or_default();
                        if drain_lex_error(&mut lexer) {
                            b.unknown = true;
                        }
                        let finished = b.finalize();
                        if let Some(prev_ix) = nested.current_arm {
                            arm_results.push((prev_ix, finished));
                        }
                        nested.arms.push(finished);
                        if nested.has_else {
                            nested.arms.push(ScopeNeutrality::Unknown);
                        }
                        nested.current_arm = dead_ix;
                        branch_stack.push(BranchState::default());
                    } else if let Some(b) = branch_stack.last_mut() {
                        b.unknown = true;
                    }
                }
                Some("else") => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    let dead_ix = next_dead(hash_loc);
                    if let Some(nested) = cond_stack.last_mut() {
                        let mut b = branch_stack.pop().unwrap_or_default();
                        if drain_lex_error(&mut lexer) {
                            b.unknown = true;
                        }
                        let finished = b.finalize();
                        if let Some(prev_ix) = nested.current_arm {
                            arm_results.push((prev_ix, finished));
                        }
                        nested.arms.push(finished);
                        if nested.has_else {
                            nested.arms.push(ScopeNeutrality::Unknown);
                        }
                        nested.has_else = true;
                        nested.current_arm = dead_ix;
                        branch_stack.push(BranchState::default());
                    } else if let Some(b) = branch_stack.last_mut() {
                        b.unknown = true;
                    }
                }
                Some("endif") => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    let _ = next_dead(hash_loc);
                    if let Some(mut nested) = cond_stack.pop() {
                        let mut b = branch_stack.pop().unwrap_or_default();
                        if drain_lex_error(&mut lexer) {
                            b.unknown = true;
                        }
                        let finished = b.finalize();
                        if let Some(prev_ix) = nested.current_arm {
                            arm_results.push((prev_ix, finished));
                        }
                        nested.arms.push(finished);
                        if let Some(parent) = branch_stack.last_mut() {
                            fold_nested_cond(parent, &nested);
                        }
                    } else if let Some(b) = branch_stack.last_mut() {
                        b.unknown = true;
                    }
                }
                Some("include" | "include_next" | "import") => {
                    lexer.set_mode(LexMode::HeaderName);
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    if let Some(b) = branch_stack.last_mut() {
                        b.unknown = true;
                    }
                }
                Some("embed") => {
                    lexer.set_mode(LexMode::HeaderName);
                    consume_to_eod(&mut lexer, dir_tok.kind);
                }
                Some("define") => {
                    if let Some(haz_name) = scan_skipped_define(
                        &mut lexer,
                        scratch,
                        macros,
                        main_interner,
                        prior_hazardous,
                        &local_hazardous,
                        &mut macro_cache,
                        &mut visiting,
                    ) && !contains_name(prior_hazardous, &haz_name)
                        && !contains_name(&local_hazardous, &haz_name)
                    {
                        local_hazardous.push(haz_name.into_boxed_str());
                        macro_cache.clear();
                    }
                }
                _ => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                }
            }
            lexer.set_in_directive(false);
            continue;
        }

        let branch = branch_stack.last_mut().expect("non-empty branch stack");
        match tok.kind {
            TokKind::Punct(Punct::LBrace) => {
                branch.on_lbrace(tok.span);
                prev_punct = Some(Punct::LBrace);
            }
            TokKind::Punct(Punct::RBrace) => {
                branch.on_rbrace(tok.span);
                prev_punct = Some(Punct::RBrace);
            }
            TokKind::Punct(p) => {
                if matches!(p, Punct::Semi | Punct::Equal | Punct::LParen | Punct::RParen) {
                    branch.pending_scope_kw = None;
                }
                prev_punct = Some(p);
            }
            TokKind::Identifier(id) => {
                let name = scratch.as_str(id);
                let after_member_op =
                    matches!(prev_punct, Some(Punct::Period | Punct::Arrow | Punct::ColonColon));
                if !after_member_op
                    && matches!(name, "namespace" | "extern" | "export")
                    && branch.pending_scope_kw.is_none()
                {
                    branch.pending_scope_kw = Some(tok.span);
                }
                prev_punct = None;

                // Check whether this identifier is a scope-hazardous macro.
                if contains_name(prior_hazardous, name) || contains_name(&local_hazardous, name) {
                    branch.unknown = true;
                } else if let Some(sym) = main_interner.get(name)
                    && let Some(def) = macros.get(sym)
                    && macro_is_scope_hazardous(
                        sym,
                        macros,
                        main_interner,
                        prior_hazardous,
                        &local_hazardous,
                        &mut macro_cache,
                        &mut visiting,
                        0,
                    )
                {
                    if def.function_like {
                        let next = lexer.next();
                        let invokes = next.kind == TokKind::Punct(Punct::LParen)
                            || (next.kind == TokKind::Punct(Punct::Hash)
                                && next.flags.contains(TokFlags::START_OF_LINE));
                        if invokes {
                            branch.unknown = true;
                        }
                        peeked = Some(next);
                    } else {
                        branch.unknown = true;
                    }
                }
            }
            _ => {
                prev_punct = None;
            }
        }
    }

    // Any remaining lexer error (unterminated raw string / string / char /
    // block comment, invalid raw string delimiter, etc.) fails closed to
    // `Unknown`.
    let lex_hazard = drain_lex_error(&mut lexer);

    // Unclosed nested conditionals inside this skipped arm also fail closed.
    let unclosed_nested = !cond_stack.is_empty();
    while let Some(mut nested) = cond_stack.pop() {
        let mut finished = branch_stack.pop().unwrap_or_default();
        finished.unknown = true;
        let res = finished.finalize();
        if let Some(ix) = nested.current_arm {
            arm_results.push((ix, res));
        }
        nested.arms.push(res);
        if let Some(parent) = branch_stack.last_mut() {
            parent.unknown = true;
        }
    }

    let mut outer = branch_stack.pop().unwrap_or_default();
    if lex_hazard || unclosed_nested {
        outer.unknown = true;
    }
    arm_results.push((arm_ix, outer.finalize()));
    arm_results.sort_unstable_by_key(|&(ix, _)| ix);

    ScanResult { arms: arm_results, new_hazardous_macros: local_hazardous }
}

fn fold_nested_cond(parent: &mut BranchState, nested: &NestedCond) {
    if nested.arms.is_empty() {
        return;
    }
    if nested.arms.contains(&ScopeNeutrality::Unknown) {
        parent.unknown = true;
        return;
    }
    let first = nested.arms[0];
    // If there is no `#else`, the implicit omitted arm is `Neutral`.
    let all_agree = nested.arms.iter().all(|&a| same_delta(a, first))
        && (nested.has_else || first == ScopeNeutrality::Neutral);
    if all_agree {
        if let ScopeNeutrality::ChangesScope { opens, closes, at } = first {
            parent.apply_uniform_delta(opens, closes, at);
        }
        return;
    }
    // Branches disagree on net scope delta: at least one path is non-neutral.
    if let Some(&offending) = nested.arms.iter().find(|&&a| a != ScopeNeutrality::Neutral) {
        parent.record_nested_non_neutral(offending);
    }
}

fn same_delta(a: ScopeNeutrality, b: ScopeNeutrality) -> bool {
    match (a, b) {
        (ScopeNeutrality::Neutral, ScopeNeutrality::Neutral) => true,
        (
            ScopeNeutrality::ChangesScope { opens: oa, closes: ca, .. },
            ScopeNeutrality::ChangesScope { opens: ob, closes: cb, .. },
        ) => oa == ob && ca == cb,
        _ => false,
    }
}

fn consume_to_eod(lexer: &mut Lexer<'_>, last: TokKind) {
    if matches!(last, TokKind::Eod | TokKind::Eof) {
        return;
    }
    loop {
        if matches!(lexer.next().kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_skipped_define(
    lexer: &mut Lexer<'_>,
    scratch: &Interner,
    macros: &MacroTable,
    main_interner: &Interner,
    prior_hazardous: &[Box<str>],
    local_hazardous: &[Box<str>],
    cache: &mut FxHashMap<Symbol, bool>,
    visiting: &mut Vec<Symbol>,
) -> Option<String> {
    let name_tok = lexer.next();
    let TokKind::Identifier(name_sym) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return None;
    };
    let macro_name = scratch.as_str(name_sym).to_owned();
    let mut tok = lexer.next();
    let mut params: Vec<Symbol> = Vec::new();
    if tok.kind == TokKind::Punct(Punct::LParen) && !tok.flags.contains(TokFlags::LEADING_SPACE) {
        loop {
            let p = lexer.next();
            match p.kind {
                TokKind::Identifier(psym) => params.push(psym),
                TokKind::Punct(Punct::RParen) => {
                    tok = lexer.next();
                    break;
                }
                TokKind::Eod | TokKind::Eof => return None,
                _ => {}
            }
        }
    }

    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    loop {
        match tok.kind {
            TokKind::Eod | TokKind::Eof => break,
            TokKind::Punct(Punct::LBrace) => brace_depth = brace_depth.saturating_add(1),
            TokKind::Punct(Punct::RBrace) => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
            }
            TokKind::Punct(Punct::HashHash) => hazardous = true,
            TokKind::Identifier(id) if !params.contains(&id) => {
                let s = scratch.as_str(id);
                if contains_name(prior_hazardous, s) || contains_name(local_hazardous, s) {
                    hazardous = true;
                } else if let Some(sym) = main_interner.get(s)
                    && macros.get(sym).is_some()
                    && macro_is_scope_hazardous(
                        sym,
                        macros,
                        main_interner,
                        prior_hazardous,
                        local_hazardous,
                        cache,
                        visiting,
                        0,
                    )
                {
                    hazardous = true;
                }
            }
            _ => {}
        }
        tok = lexer.next();
    }

    (hazardous || brace_depth != 0 || min_depth < 0).then_some(macro_name)
}

#[allow(clippy::too_many_arguments)]
fn macro_is_scope_hazardous(
    sym: Symbol,
    macros: &MacroTable,
    main_interner: &Interner,
    prior_hazardous: &[Box<str>],
    local_hazardous: &[Box<str>],
    cache: &mut FxHashMap<Symbol, bool>,
    visiting: &mut Vec<Symbol>,
    depth: u8,
) -> bool {
    if let Some(&res) = cache.get(&sym) {
        return res;
    }
    if depth >= 8 {
        return true;
    }
    let Some(def) = macros.get(sym) else {
        return false;
    };
    if def.builtin.is_some() {
        cache.insert(sym, false);
        return false;
    }
    visiting.push(sym);
    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    for pt in &def.body {
        match pt.kind() {
            TokKind::Punct(Punct::LBrace) => brace_depth = brace_depth.saturating_add(1),
            TokKind::Punct(Punct::RBrace) => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
            }
            TokKind::Punct(Punct::HashHash) => {
                hazardous = true;
                break;
            }
            TokKind::Identifier(id) if !def.params.contains(&id) => {
                let s = main_interner.as_str(id);
                if contains_name(prior_hazardous, s) || contains_name(local_hazardous, s) {
                    hazardous = true;
                    break;
                }
                // Blue-painted (already active in expansion stack) identifiers
                // do not re-expand in C++.
                if !visiting.contains(&id)
                    && macros.get(id).is_some()
                    && macro_is_scope_hazardous(
                        id,
                        macros,
                        main_interner,
                        prior_hazardous,
                        local_hazardous,
                        cache,
                        visiting,
                        depth + 1,
                    )
                {
                    hazardous = true;
                    break;
                }
            }
            _ => {}
        }
    }
    visiting.pop();
    let res = hazardous || brace_depth != 0 || min_depth < 0;
    // Only cache top-level or non-cycle results (when visiting is empty, the
    // answer cannot depend on blue-painting context).
    if visiting.is_empty() {
        cache.insert(sym, res);
    }
    res
}

fn drain_lex_error(lexer: &mut Lexer<'_>) -> bool {
    lexer.take_diagnostics().into_iter().any(|d| d.kind.severity() == LexSeverity::Error)
}

fn contains_name(list: &[Box<str>], name: &str) -> bool {
    list.iter().any(|s| s.as_ref() == name)
}
