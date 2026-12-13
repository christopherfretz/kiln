//! Token-level scope-neutrality scan for skipped conditional arms and
//! conditional scope-macro hazard detection (spec/pp.md "Preprocessing
//! record", WP-5217).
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
use crate::macros::{MacroDef, MacroTable, SymMap};

/// Fast read-only lookup for prior `SkippedScopeDef` entries (WP-5217).
#[derive(Clone, Copy)]
pub(crate) struct SkippedScopeLookup<'a> {
    pub(crate) sym_bits: &'a [u64],
    pub(crate) names: &'a FxHashMap<Box<str>, bool>,
}

impl SkippedScopeLookup<'_> {
    #[inline]
    pub(crate) fn has_sym(self, sym: Symbol) -> bool {
        let idx = sym.index() as usize;
        self.sym_bits.get(idx / 64).is_some_and(|&w| (w >> (idx % 64)) & 1 != 0)
    }

    #[inline]
    pub(crate) fn has_uninterned(self, name: &str) -> bool {
        !self.names.is_empty() && self.names.contains_key(name)
    }
}

/// Fast single-pass body scan used by `do_define` to maintain the tiny set of
/// live scope-hazardous macros (`live_hazardous_bits` / `live_hazardous_names`)
/// without recursion or hash lookups (WP-5217). Also marks every referenced
/// non-parameter identifier in `macro_body_ref_bits` for transitive propagation
/// when a referenced macro later becomes hazardous.
pub(crate) fn quick_def_is_scope_hazardous(
    def: &MacroDef,
    main_interner: &Interner,
    live_hazardous_bits: &[u64],
    skipped_scope_def_bits: &[u64],
    macro_body_ref_bits: &mut Vec<u64>,
) -> bool {
    if def.builtin.is_some() || def.body.is_empty() {
        return false;
    }
    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    let mut pending_scope_kw = false;
    let mut after_extern = false;
    let mut after_using = false;
    for pt in &def.body {
        match pt.kind() {
            TokKind::Punct(Punct::LBrace) => {
                brace_depth = brace_depth.saturating_add(1);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::RBrace) => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::Semi) => {
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::HashHash) => {
                hazardous = true;
                after_extern = false;
                after_using = false;
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                if after_extern {
                    pending_scope_kw = true;
                }
                after_extern = false;
                after_using = false;
            }
            TokKind::Identifier(id) if !def.params.contains(&id) => {
                set_sym_bit(macro_body_ref_bits, id);
                let idx = id.index() as usize;
                let word = idx / 64;
                let bit = 1u64 << (idx % 64);
                if live_hazardous_bits.get(word).is_some_and(|&w| (w & bit) != 0)
                    || skipped_scope_def_bits.get(word).is_some_and(|&w| (w & bit) != 0)
                {
                    hazardous = true;
                }
                let s = main_interner.as_str(id);
                let b0 = s.as_bytes().first().copied().unwrap_or(0);
                if b0 == b'n' && s == "namespace" && !after_using {
                    pending_scope_kw = true;
                }
                after_extern = b0 == b'e' && s == "extern";
                after_using = b0 == b'u' && s == "using";
            }
            _ => {
                after_extern = false;
                after_using = false;
            }
        }
    }
    hazardous || pending_scope_kw || brace_depth != 0 || min_depth < 0
}

/// Sets `sym`'s bit in `bits` (grows on demand).
#[inline]
pub(crate) fn set_sym_bit(bits: &mut Vec<u64>, sym: Symbol) {
    let idx = sym.index() as usize;
    let word = idx / 64;
    if word >= bits.len() {
        bits.resize(word + 1, 0);
    }
    bits[word] |= 1u64 << (idx % 64);
}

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

/// How a conditional arm altered a macro name in a way that may affect
/// enclosing namespace / linkage-specification scope (WP-5217).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Snap)]
pub(crate) enum CondScopeMacroKind {
    /// A skipped arm `#define`d this name with a scope-affecting replacement
    /// list (unbalanced braces, `##`, or chaining to a hazardous macro).
    SkippedScopeDef,
    /// A skipped arm `#undef`d or `#define`d this name with a non-hazardous
    /// replacement list (hazardous when expanded live with a scope-affecting
    /// live definition).
    SkippedRedefOrUndef,
    /// A live (`Taken`) conditional arm `#define`d a scope-affecting body or
    /// `#undef`d / replaced a previously scope-affecting definition (hazardous
    /// when expanded outside that arm unless its chain is an include guard).
    LiveScopeChange,
}

/// One macro name altered inside a conditional arm, stored on [`super::PpRecord`]
/// and carried across PCH snapshots in both `Full` and `Structure` scopes
/// (WP-5217).
#[derive(Clone, Debug, PartialEq, Eq, Snap)]
pub(crate) struct CondScopeMacro {
    /// Written macro name (never interned into the main `Interner`).
    pub(crate) name: Box<str>,
    /// The `#if` / `#ifdef` / `#ifndef` opener of the conditional chain.
    pub(crate) chain: CondIx,
    /// The arm directive within `chain` where the `#define` or `#undef` appeared.
    pub(crate) arm: CondIx,
    /// Classification of the alteration.
    pub(crate) kind: CondScopeMacroKind,
    /// Whether the macro definition is function-like (`#define M(...)`).
    pub(crate) function_like: bool,
}

/// One live macro expansion (or live identifier matching a skipped scope-macro
/// definition) whose expansion can change enclosing namespace or
/// linkage-specification scope across macro configurations (WP-5217).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct ScopeMacroHazard {
    /// File location where the macro was expanded or mentioned (resolved
    /// through `SourceManager::expansion_loc`).
    pub use_loc: Loc,
    /// The `#if` / `#ifdef` / `#ifndef` opener of the conditional chain whose
    /// arm altered the macro.
    pub chain: CondIx,
    /// The offending arm directive within `chain`.
    pub arm: CondIx,
}

/// Output of scanning one top-level skipped conditional arm (including any
/// nested `Dead` arms inside it).
pub(crate) struct ScanResult {
    /// Neutrality of every scanned arm (`(cond_ix, neutrality)`), including the
    /// outer skipped arm and any nested `Dead` arms, in ascending `CondIx`
    /// order.
    pub(crate) arms: Vec<(CondIx, ScopeNeutrality)>,
    /// Macro `#define` / `#undef` alterations met inside this skipped arm.
    pub(crate) new_macros: Vec<CondScopeMacro>,
}

#[derive(Default)]
pub(super) struct BranchState {
    depth: i32,
    min_depth: i32,
    first_close: Option<Span>,
    open_stack: Vec<Span>,
    pub(super) pending_scope_kw: Option<Span>,
    pub(super) unknown: bool,
    nested_non_neutral: Option<ScopeNeutrality>,
}

impl BranchState {
    pub(super) fn on_lbrace(&mut self, span: Span) {
        let at = self.pending_scope_kw.take().unwrap_or(span);
        self.depth = self.depth.saturating_add(1);
        self.open_stack.push(at);
    }

    pub(super) fn on_rbrace(&mut self, span: Span) {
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

    pub(super) fn finalize(&self) -> ScopeNeutrality {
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

pub(super) struct NestedCond {
    pub(super) current_arm: Option<CondIx>,
    pub(super) has_else: bool,
    pub(super) arms: Vec<ScopeNeutrality>,
}

/// Scans a completed top-level skipped conditional arm (`arm_ix`, opener
/// `chain_ix`) covering `lo..hi` in `file` (at file instance `base`).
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
    chain_ix: CondIx,
    arm_ix: CondIx,
    dead_rows: &[(CondIx, &Conditional)],
    macros: &MacroTable,
    main_interner: &Interner,
    scratch: &Interner,
    scratch_to_main: &mut Vec<u32>,
    skipped: SkippedScopeLookup<'_>,
    live_cache: &mut SymMap<bool>,
    cached_dep_bits: &mut Vec<u64>,
) -> ScanResult {
    if lo >= hi {
        return ScanResult {
            arms: vec![(arm_ix, ScopeNeutrality::Neutral)],
            new_macros: Vec::new(),
        };
    }

    lex_opts.keep_comments = false;
    let mut lexer = Lexer::new_in_range(sm, scratch, file, lo..hi, base, lex_opts);
    lexer.set_start_of_line(true);

    let main_len = u32::try_from(main_interner.len()).unwrap_or(u32::MAX);
    let mut branch_stack = vec![BranchState::default()];
    let mut cond_stack: Vec<NestedCond> = Vec::new();
    let mut arm_results: Vec<(CondIx, ScopeNeutrality)> = Vec::new();
    let mut dead_cursor = 0usize;
    let mut local_cache: SymMap<bool> = SymMap::default();
    let mut visiting: Vec<Symbol> = Vec::new();
    let mut local_hazardous: Vec<Box<str>> = Vec::new();
    let mut new_macros: Vec<CondScopeMacro> = Vec::new();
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
                    let (cache, deps): (&mut SymMap<bool>, Option<&mut Vec<u64>>) =
                        if local_hazardous.is_empty() {
                            (live_cache, Some(&mut *cached_dep_bits))
                        } else {
                            (&mut local_cache, None)
                        };
                    if let Some((macro_name, hazardous, function_like)) = scan_skipped_define(
                        &mut lexer,
                        scratch,
                        macros,
                        main_interner,
                        main_len,
                        scratch_to_main,
                        skipped,
                        &local_hazardous,
                        cache,
                        deps,
                        &mut visiting,
                    ) {
                        let boxed: Box<str> = macro_name.into_boxed_str();
                        let kind = if hazardous {
                            if !contains_name(&local_hazardous, &boxed) {
                                local_hazardous.push(boxed.clone());
                                local_cache.clear();
                            }
                            CondScopeMacroKind::SkippedScopeDef
                        } else {
                            CondScopeMacroKind::SkippedRedefOrUndef
                        };
                        new_macros.push(CondScopeMacro {
                            name: boxed,
                            chain: chain_ix,
                            arm: arm_ix,
                            kind,
                            function_like,
                        });
                    }
                }
                Some("undef") => {
                    let name_tok = lexer.next();
                    if let TokKind::Identifier(sym) = name_tok.kind {
                        let name: Box<str> = scratch.as_str(sym).into();
                        new_macros.push(CondScopeMacro {
                            name,
                            chain: chain_ix,
                            arm: arm_ix,
                            kind: CondScopeMacroKind::SkippedRedefOrUndef,
                            function_like: false,
                        });
                    }
                    consume_to_eod(&mut lexer, name_tok.kind);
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
                if !branch.unknown {
                    let main_sym =
                        resolve_main_sym(id, name, main_interner, main_len, scratch_to_main);
                    if skipped.has_uninterned(name)
                        || main_sym.is_some_and(|s| skipped.has_sym(s))
                        || contains_name(&local_hazardous, name)
                    {
                        branch.unknown = true;
                    } else if let Some(sym) = main_sym
                        && let Some(def) = macros.get(sym)
                    {
                        let (cache, deps): (&mut SymMap<bool>, Option<&mut Vec<u64>>) =
                            if local_hazardous.is_empty() {
                                (live_cache, Some(&mut *cached_dep_bits))
                            } else {
                                (&mut local_cache, None)
                            };
                        if macro_is_scope_hazardous(
                            sym,
                            macros,
                            main_interner,
                            skipped,
                            &local_hazardous,
                            cache,
                            deps,
                            &mut visiting,
                            0,
                        ) {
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

    ScanResult { arms: arm_results, new_macros }
}

/// Whether `def` itself can change enclosing namespace/linkage/brace scope
/// when expanded live (unbalanced braces, unclosed `namespace` / `extern "..."`
/// head, `##`, or referencing a hazardous macro; WP-5217).
#[allow(clippy::too_many_arguments)]
pub(crate) fn macro_def_is_scope_hazardous(
    def: &MacroDef,
    macros: &MacroTable,
    main_interner: &Interner,
    skipped: SkippedScopeLookup<'_>,
    cache: &mut SymMap<bool>,
    cached_dep_bits: Option<&mut Vec<u64>>,
    visiting: &mut Vec<Symbol>,
) -> bool {
    macro_def_is_scope_hazardous_inner(
        def,
        macros,
        main_interner,
        skipped,
        &[],
        cache,
        cached_dep_bits,
        visiting,
        0,
    )
}

pub(super) fn fold_nested_cond(parent: &mut BranchState, nested: &NestedCond) {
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

/// Resolves a `scratch` symbol against `main_interner`, caching hits
/// permanently and misses against `main_len` to avoid repeated mutex locks on
/// `main_interner.map` inside skipped arms (WP-5217).
const SCRATCH_MISS_BIT: u32 = 1 << 31;

#[inline]
fn resolve_main_sym(
    scratch_sym: Symbol,
    name: &str,
    main_interner: &Interner,
    main_len: u32,
    scratch_to_main: &mut Vec<u32>,
) -> Option<Symbol> {
    let idx = scratch_sym.index() as usize;
    if idx >= scratch_to_main.len() {
        scratch_to_main.resize(idx + 1, u32::MAX);
    }
    let entry = scratch_to_main[idx];
    if entry < SCRATCH_MISS_BIT {
        return Some(Symbol::from_index(entry));
    }
    if main_len < SCRATCH_MISS_BIT && entry == (SCRATCH_MISS_BIT | main_len) {
        return None;
    }
    if let Some(sym) = main_interner.get(name) {
        if sym.index() < SCRATCH_MISS_BIT {
            scratch_to_main[idx] = sym.index();
        }
        Some(sym)
    } else {
        if main_len < SCRATCH_MISS_BIT {
            scratch_to_main[idx] = SCRATCH_MISS_BIT | main_len;
        }
        None
    }
}

/// Scans a `#define` directive inside a skipped arm and returns
/// `Some((name, is_scope_hazardous, function_like))` when the macro name is a
/// valid identifier.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn scan_skipped_define(
    lexer: &mut Lexer<'_>,
    scratch: &Interner,
    macros: &MacroTable,
    main_interner: &Interner,
    main_len: u32,
    scratch_to_main: &mut Vec<u32>,
    skipped: SkippedScopeLookup<'_>,
    local_hazardous: &[Box<str>],
    cache: &mut SymMap<bool>,
    mut cached_dep_bits: Option<&mut Vec<u64>>,
    visiting: &mut Vec<Symbol>,
) -> Option<(String, bool, bool)> {
    let name_tok = lexer.next();
    let TokKind::Identifier(name_sym) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return None;
    };
    let macro_name = scratch.as_str(name_sym).to_owned();
    let mut tok = lexer.next();
    let mut params: Vec<Symbol> = Vec::new();
    let mut function_like = false;
    if tok.kind == TokKind::Punct(Punct::LParen) && !tok.flags.contains(TokFlags::LEADING_SPACE) {
        function_like = true;
        loop {
            let p = lexer.next();
            match p.kind {
                TokKind::Identifier(psym) => params.push(psym),
                TokKind::Punct(Punct::RParen) => {
                    tok = lexer.next();
                    break;
                }
                TokKind::Eod | TokKind::Eof => return Some((macro_name, false, true)),
                _ => {}
            }
        }
    }

    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    let mut pending_scope_kw = false;
    let mut after_extern = false;
    let mut after_using = false;
    loop {
        match tok.kind {
            TokKind::Eod | TokKind::Eof => break,
            TokKind::Punct(Punct::LBrace) => {
                brace_depth = brace_depth.saturating_add(1);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::RBrace) => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::Semi) => {
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::HashHash) => {
                hazardous = true;
                after_extern = false;
                after_using = false;
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                if after_extern {
                    pending_scope_kw = true;
                }
                after_extern = false;
                after_using = false;
            }
            TokKind::Identifier(id) if !params.contains(&id) => {
                let s = scratch.as_str(id);
                if s == "namespace" && !after_using {
                    pending_scope_kw = true;
                }
                after_extern = s == "extern";
                after_using = s == "using";
                if !hazardous {
                    let main_sym =
                        resolve_main_sym(id, s, main_interner, main_len, scratch_to_main);
                    if skipped.has_uninterned(s)
                        || main_sym.is_some_and(|m| skipped.has_sym(m))
                        || contains_name(local_hazardous, s)
                    {
                        hazardous = true;
                    } else if let Some(sym) = main_sym
                        && macros.get(sym).is_some()
                        && macro_is_scope_hazardous(
                            sym,
                            macros,
                            main_interner,
                            skipped,
                            local_hazardous,
                            cache,
                            cached_dep_bits.as_deref_mut(),
                            visiting,
                            0,
                        )
                    {
                        hazardous = true;
                    }
                }
            }
            _ => {
                after_extern = false;
                after_using = false;
            }
        }
        tok = lexer.next();
    }

    Some((
        macro_name,
        hazardous || pending_scope_kw || brace_depth != 0 || min_depth < 0,
        function_like,
    ))
}

#[allow(clippy::too_many_arguments)]
fn macro_is_scope_hazardous(
    sym: Symbol,
    macros: &MacroTable,
    main_interner: &Interner,
    skipped: SkippedScopeLookup<'_>,
    local_hazardous: &[Box<str>],
    cache: &mut SymMap<bool>,
    cached_dep_bits: Option<&mut Vec<u64>>,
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
    let res = macro_def_is_scope_hazardous_inner(
        def,
        macros,
        main_interner,
        skipped,
        local_hazardous,
        cache,
        cached_dep_bits,
        visiting,
        depth,
    );
    // Only cache top-level or non-cycle results (when visiting is empty, the
    // answer cannot depend on blue-painting context).
    if visiting.is_empty() {
        cache.insert(sym, res);
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn macro_def_is_scope_hazardous_inner(
    def: &MacroDef,
    macros: &MacroTable,
    main_interner: &Interner,
    skipped: SkippedScopeLookup<'_>,
    local_hazardous: &[Box<str>],
    cache: &mut SymMap<bool>,
    mut cached_dep_bits: Option<&mut Vec<u64>>,
    visiting: &mut Vec<Symbol>,
    depth: u8,
) -> bool {
    if def.builtin.is_some() {
        return false;
    }
    if depth >= 8 {
        return true;
    }
    visiting.push(def.name);
    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    let mut pending_scope_kw = false;
    let mut after_extern = false;
    let mut after_using = false;
    for pt in &def.body {
        match pt.kind() {
            TokKind::Punct(Punct::LBrace) => {
                brace_depth = brace_depth.saturating_add(1);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::RBrace) => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::Semi) => {
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
            }
            TokKind::Punct(Punct::HashHash) => {
                hazardous = true;
                break;
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                if after_extern {
                    pending_scope_kw = true;
                }
                after_extern = false;
                after_using = false;
            }
            TokKind::Identifier(id) if !def.params.contains(&id) => {
                if let Some(deps) = cached_dep_bits.as_deref_mut() {
                    set_sym_bit(deps, id);
                }
                let s = main_interner.as_str(id);
                if s == "namespace" && !after_using {
                    pending_scope_kw = true;
                }
                after_extern = s == "extern";
                after_using = s == "using";
                if skipped.has_sym(id)
                    || (!local_hazardous.is_empty() && contains_name(local_hazardous, s))
                {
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
                        skipped,
                        local_hazardous,
                        cache,
                        cached_dep_bits.as_deref_mut(),
                        visiting,
                        depth + 1,
                    )
                {
                    hazardous = true;
                    break;
                }
            }
            _ => {
                after_extern = false;
                after_using = false;
            }
        }
    }
    visiting.pop();
    hazardous || pending_scope_kw || brace_depth != 0 || min_depth < 0
}

fn drain_lex_error(lexer: &mut Lexer<'_>) -> bool {
    lexer.take_diagnostics().into_iter().any(|d| d.kind.severity() == LexSeverity::Error)
}

fn contains_name(list: &[Box<str>], name: &str) -> bool {
    list.iter().any(|s| s.as_ref() == name)
}
