//! Operation-name push/pop pragma analysis for external macro neutrality
//! (spec/ast.md §4.3.1, binding closure).
//!
//! Keys push/pop binding-stack hazards directly to `push_macro` and `pop_macro`
//! rather than to transitive `_Pragma` wrappers:
//! - Spelled operations: identifiers equal to `push_macro`/`pop_macro`, string
//!   or raw-string literals whose splice-cleaned pragma payload begins with an
//!   operation followed by `(` (or an escape/UCN spelling one), and identifiers
//!   with UCNs or stray `\` tokens.
//! - Formed operations: proper-substring piece bitmasks over `push_macro` (54
//!   substrings) and `pop_macro` (44 substrings), split between live
//!   replacement lists (`B`), per-arm skipped replacement lists (`B_A`), and
//!   each expansion site (`P_S`).
//! - Expansion sites: raw parenthesis groups (and chained `)(` groups) whose
//!   head is a macro name, open name, or unknown directive boundary, plus
//!   macro-expanded directive lines; live paren-unbalanced definitions fall
//!   back to one live site per file.

use kiln_lex::{
    Encoding, Interner, LexOptions, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token,
};
use kiln_pp::{CondIx, CondKind, CondOutcome, IncOutcome, PpRecord, SkippedMacro};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager};

use super::general_attribute::ParenHead;
use super::{
    A6Deps, ArmTargetLookup, CondArmMap, NeutralityIndex, condition_stack, text_shape,
    unescape_c_string,
};

const PUSH_MACRO: &[u8] = b"push_macro";
const POP_MACRO: &[u8] = b"pop_macro";

/// Proper non-empty substring bitmask for `push_macro` (54 substrings) and
/// `pop_macro` (44 substrings). Two `u64`s make set union O(1) and segmentation
/// a 10-iteration bitmask DP.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct OpPieces {
    push: u64,
    pop: u64,
}

impl OpPieces {
    fn insert_ident(&mut self, spelling: &str) {
        let n = spelling.len();
        if n == 0 || n >= PUSH_MACRO.len() {
            return;
        }
        let bytes = spelling.as_bytes();
        self.push |= target_bits(PUSH_MACRO, bytes);
        if n < POP_MACRO.len() {
            self.pop |= target_bits(POP_MACRO, bytes);
        }
    }

    const fn union(self, other: Self) -> Self {
        Self { push: self.push | other.push, pop: self.pop | other.pop }
    }

    const fn has_new_over(self, base: Self) -> bool {
        (self.push & !base.push) != 0 || (self.pop & !base.pop) != 0
    }

    fn forms(self) -> bool {
        forms_target(self.push, PUSH_MACRO.len()) || forms_target(self.pop, POP_MACRO.len())
    }
}

fn target_bits(target: &[u8], piece: &[u8]) -> u64 {
    let n = piece.len();
    let len = target.len();
    let mut bits = 0_u64;
    let mut row_base = 0_usize;
    for start in 0..len {
        let rem = len - start;
        if start + n <= len && &target[start..start + n] == piece {
            bits |= 1_u64 << (row_base + n - 1);
        }
        row_base += rem;
    }
    bits
}

fn forms_target(bits: u64, len: usize) -> bool {
    let mut reachable = 1_u16;
    let mut row_base = 0_usize;
    for start in 0..len {
        let rem = len - start;
        if reachable & (1_u16 << start) != 0 {
            let row = ((bits >> row_base) & ((1_u64 << rem) - 1)) as u16;
            reachable |= row << (start + 1);
        }
        row_base += rem;
    }
    reachable & (1_u16 << len) != 0
}

#[derive(Clone, Debug)]
enum SkippedPragmaTarget {
    Named(String),
    All,
}

/// Push/pop binding-stack hazards outside live executed `pp.stack_events()`.
#[derive(Default)]
pub(super) struct SkippedPragmaState {
    unconditional_names: FxHashSet<String>,
    unconditional_all: bool,
    skipped_all: Vec<CondIx>,
    skipped_all_seen: FxHashSet<CondIx>,
    skipped_named: FxHashMap<String, Vec<CondIx>>,
}

impl SkippedPragmaState {
    fn record_unconditional(&mut self, target: SkippedPragmaTarget) {
        match target {
            SkippedPragmaTarget::All => self.unconditional_all = true,
            SkippedPragmaTarget::Named(name) => {
                self.unconditional_names.insert(name);
            }
        }
    }

    fn record_skipped(&mut self, arm: CondIx, target: SkippedPragmaTarget) {
        match target {
            SkippedPragmaTarget::All => {
                if self.skipped_all_seen.insert(arm) {
                    self.skipped_all.push(arm);
                }
            }
            SkippedPragmaTarget::Named(name) => {
                let list = self.skipped_named.entry(name).or_default();
                if !list.contains(&arm) {
                    list.push(arm);
                }
            }
        }
    }

    pub(super) fn has_unconditional(&self, name: &str) -> bool {
        self.unconditional_all || self.unconditional_names.contains(name)
    }

    pub(super) fn has_named_skipped(&self, name: &str) -> bool {
        self.skipped_named.contains_key(name)
    }

    pub(super) fn has_any_for(&self, name: &str) -> bool {
        self.has_unconditional(name)
            || !self.skipped_all.is_empty()
            || self.skipped_named.contains_key(name)
    }

    pub(super) fn receipt_for(
        &self,
        index: &NeutralityIndex<'_>,
        pp: &PpRecord,
        arms: &CondArmMap,
        name: &str,
        deps: &mut A6Deps,
    ) -> Option<()> {
        if self.has_unconditional(name) {
            return None;
        }
        for &arm in &self.skipped_all {
            receipt_cond(index, pp, arms, arm, deps)?;
        }
        if let Some(named_arms) = self.skipped_named.get(name) {
            for &arm in named_arms {
                receipt_cond(index, pp, arms, arm, deps)?;
            }
        }
        Some(())
    }
}

fn receipt_cond(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    arm: CondIx,
    deps: &mut A6Deps,
) -> Option<()> {
    let chain = pp.cond(arm).opener().unwrap_or(arm);
    let target @ ArmTargetLookup::Target(_) = arms.arm_target(index.sm, pp, chain, arm) else {
        return None;
    };
    deps.insert_lookup(target);
    Some(())
}

/// Removes physical line splices (`\\\r\n`, `\\\n`, and `??/` trigraphs when
/// enabled). Returns `(cleaned, had_splice)`.
fn strip_phase2_splices(raw: &str, trigraphs: bool) -> (String, bool) {
    let pre;
    let src = if trigraphs && raw.contains("??/") {
        pre = raw.replace("??/", "\\");
        pre.as_str()
    } else {
        raw
    };
    let mut out = String::with_capacity(src.len());
    let mut had_splice = false;
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if bytes.get(i + 1) == Some(&b'\n') {
                had_splice = true;
                i += 2;
                continue;
            }
            if bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') {
                had_splice = true;
                i += 3;
                continue;
            }
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, had_splice)
}

/// Destringizes a `_Pragma` ordinary string literal body per [cpp.pragma.op]
/// (`\"` -> `"`, `\\` -> `\`, preserving other `\c`), then removes any physical
/// line splices introduced by the destringized text.
fn destringize_pragma(inner: &str) -> String {
    let mut destringed = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => destringed.push('"'),
                Some('\\') | None => destringed.push('\\'),
                Some(other) => {
                    destringed.push('\\');
                    destringed.push(other);
                }
            }
        } else {
            destringed.push(c);
        }
    }
    let (cleaned, _) = strip_phase2_splices(&destringed, false);
    cleaned
}

fn skip_ws_and_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("/*") {
            if let Some(end) = rest.find("*/") {
                s = &rest[end + 2..];
                continue;
            }
            return "";
        }
        if let Some(rest) = s.strip_prefix("//") {
            if let Some(nl) = rest.find('\n') {
                s = &rest[nl + 1..];
                continue;
            }
            return "";
        }
        return s;
    }
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn starts_with_ucn(s: &str) -> bool {
    s.starts_with("\\u") || s.starts_with("\\U") || s.starts_with("\\N")
}

/// Parses a strict `push_macro("NAME")` / `pop_macro("NAME")` pragma payload
/// where `"NAME"` is a single ordinary string literal free of backslashes.
fn parse_strict_payload_target(after_lparen: &str) -> Option<String> {
    let rest = skip_ws_and_comments(after_lparen);
    let rest = rest.strip_prefix('"')?;
    let end_quote = rest.find('"')?;
    let inner = &rest[..end_quote];
    if inner.is_empty() || inner.contains('\\') {
        return None;
    }
    let tail = skip_ws_and_comments(&rest[end_quote + 1..]);
    let tail = tail.strip_prefix(')')?;
    if !skip_ws_and_comments(tail).is_empty() {
        return None;
    }
    Some(inner.to_owned())
}

/// Classifies pragma text decoded from a string or raw-string literal:
/// returns `Some(...)` when the first token is `push_macro` or `pop_macro`
/// followed by `(`, or is an identifier containing a universal character name.
fn classify_pragma_payload(text: &str, allow_strict: bool) -> Option<SkippedPragmaTarget> {
    let s = skip_ws_and_comments(text);
    if s.is_empty() {
        return None;
    }
    if starts_with_ucn(s) {
        return Some(SkippedPragmaTarget::All);
    }
    let bytes = s.as_bytes();
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' || bytes[0] == b'$') {
        return None;
    }
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_continue(bytes[i]) {
            i += 1;
        } else if starts_with_ucn(&s[i..]) {
            return Some(SkippedPragmaTarget::All);
        } else {
            break;
        }
    }
    let head = &s[..i];
    if head != "push_macro" && head != "pop_macro" {
        return None;
    }
    let after = skip_ws_and_comments(&s[i..]);
    let after_lparen = after.strip_prefix('(')?;
    if allow_strict && let Some(name) = parse_strict_payload_target(after_lparen) {
        return Some(SkippedPragmaTarget::Named(name));
    }
    Some(SkippedPragmaTarget::All)
}

fn extract_raw_string_payload(cleaned: &str) -> Option<&str> {
    let first_q = cleaned.find('"')?;
    let last_q = cleaned.rfind('"')?;
    if last_q <= first_q {
        return None;
    }
    let inside_quotes = &cleaned[first_q + 1..last_q];
    let open = inside_quotes.find('(')?;
    let delim = &inside_quotes[..open];
    let rest = &inside_quotes[open + 1..];
    let close_suffix = format!("){delim}");
    rest.strip_suffix(&close_suffix)
}

fn classify_string_literal_op(
    sm: &SourceManager,
    tok: Token,
    enc: Encoding,
    opts: LexOptions,
) -> Option<SkippedPragmaTarget> {
    let Some(raw) = sm.span_text(tok.span) else {
        return Some(SkippedPragmaTarget::All);
    };
    if !(raw.contains('\\')
        || raw.contains("push_macro")
        || raw.contains("pop_macro")
        || (opts.trigraphs && raw.contains("??/")))
    {
        return None;
    }
    let (cleaned, had_splice) = strip_phase2_splices(raw, opts.trigraphs);
    if matches!(tok.kind, TokKind::RawStringLit(_)) {
        let Some(payload) = extract_raw_string_payload(&cleaned) else {
            return Some(SkippedPragmaTarget::All);
        };
        return classify_pragma_payload(payload, false);
    }
    let Some(first_q) = cleaned.find('"') else {
        return Some(SkippedPragmaTarget::All);
    };
    let Some(last_q) = cleaned.rfind('"') else {
        return Some(SkippedPragmaTarget::All);
    };
    if last_q <= first_q {
        return Some(SkippedPragmaTarget::All);
    }
    let inner = &cleaned[first_q + 1..last_q];
    let destringized = destringize_pragma(inner);
    let allow_strict = enc == Encoding::Ordinary && !had_splice && !tok.has(TokFlags::UD_SUFFIX);
    if let Some(target) = classify_pragma_payload(&destringized, allow_strict) {
        return Some(target);
    }
    if inner.contains('\\')
        && let Some(unesc) = unescape_c_string(inner)
        && classify_pragma_payload(&unesc, false).is_some()
    {
        return Some(SkippedPragmaTarget::All);
    }
    None
}

fn strict_token_run_target(
    sm: &SourceManager,
    after_op: &[Token],
    opts: LexOptions,
    require_end: bool,
) -> Option<String> {
    let [open, lit, close, rest @ ..] = after_op else { return None };
    if require_end && !rest.is_empty() {
        return None;
    }
    if open.kind != TokKind::Punct(Punct::LParen) || close.kind != TokKind::Punct(Punct::RParen) {
        return None;
    }
    if lit.kind != TokKind::StringLit(Encoding::Ordinary) || lit.has(TokFlags::UD_SUFFIX) {
        return None;
    }
    let raw = sm.span_text(lit.span)?;
    if !raw.starts_with('"')
        || !raw.ends_with('"')
        || raw.len() <= 2
        || raw.contains('\\')
        || (opts.trigraphs && raw.contains("??/"))
    {
        return None;
    }
    Some(raw[1..raw.len() - 1].to_owned())
}

fn is_live_strict_pragma_push_pop(
    sm: &SourceManager,
    syms: &Interner,
    rest: &[Token],
    opts: LexOptions,
    kw_push: Symbol,
    kw_pop: Symbol,
) -> bool {
    let Some(first) = rest.first() else { return false };
    let TokKind::Identifier(sym) = first.kind else { return false };
    if first.has(TokFlags::HAS_UCN) || (sym != kw_push && sym != kw_pop) {
        return false;
    }
    let _ = syms;
    strict_token_run_target(sm, &rest[1..], opts, true).is_some()
}

/// Scans a token slice for spelled push/pop operations (identifiers equal to an
/// op, string/raw-string literals whose pragma payload starts with `op (`, UCN
/// identifiers, or stray `\` tokens).
fn scan_spelled_ops(
    sm: &SourceManager,
    syms: &Interner,
    toks: &[Token],
    opts: LexOptions,
    is_pragma_line: bool,
    skip_params: Option<&[Symbol]>,
    mut emit: impl FnMut(SkippedPragmaTarget),
) {
    for (i, &tok) in toks.iter().enumerate() {
        match tok.kind {
            TokKind::Identifier(sym) => {
                if skip_params.is_some_and(|params| params.contains(&sym)) {
                    continue;
                }
                if tok.has(TokFlags::HAS_UCN) {
                    emit(SkippedPragmaTarget::All);
                    continue;
                }
                let name = syms.as_str(sym);
                if name == "push_macro" || name == "pop_macro" {
                    let target =
                        strict_token_run_target(sm, &toks[i + 1..], opts, is_pragma_line && i == 0)
                            .map_or(SkippedPragmaTarget::All, SkippedPragmaTarget::Named);
                    emit(target);
                }
            }
            TokKind::Other('\\') => {
                emit(SkippedPragmaTarget::All);
            }
            TokKind::Unknown => {
                if sm.span_text(tok.span).is_none_or(|raw| raw.contains('\\')) {
                    emit(SkippedPragmaTarget::All);
                }
            }
            TokKind::StringLit(enc) | TokKind::RawStringLit(enc) => {
                if let Some(target) = classify_string_literal_op(sm, tok, enc, opts) {
                    emit(target);
                }
            }
            _ => {}
        }
    }
}

fn is_paren_balanced(toks: &[Token]) -> bool {
    let mut depth = 0_i32;
    for tok in toks {
        match tok.kind {
            TokKind::Punct(Punct::LParen) => depth += 1,
            TokKind::Punct(Punct::RParen) => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn find_matching_rparen(toks: &[Token], open_idx: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (i, tok) in toks.iter().enumerate().skip(open_idx) {
        match tok.kind {
            TokKind::Punct(Punct::LParen) => depth += 1,
            TokKind::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits a relexed skipped `#define NAME[(params...)] body` token slice into
/// `(param_syms, body_slice)`. Returns `None` if a function-like `#define` has
/// an unclosed parameter list.
fn split_skipped_define(tokens: &[Token], is_func_like: bool) -> Option<(Vec<Symbol>, &[Token])> {
    let mut body = tokens.get(3..).unwrap_or(&[]);
    let mut params = Vec::new();
    if is_func_like {
        if !body.first().is_some_and(|t| {
            t.kind == TokKind::Punct(Punct::LParen) && !t.has(TokFlags::LEADING_SPACE)
        }) {
            return None;
        }
        let close = find_matching_rparen(body, 0)?;
        for t in &body[1..close] {
            if let TokKind::Identifier(id) = t.kind {
                params.push(id);
            }
        }
        body = &body[close + 1..];
    }
    Some((params, body))
}

fn outermost_non_live_for_skipped_macro(
    sm: &SourceManager,
    pp: &PpRecord,
    row: &SkippedMacro,
) -> Option<CondIx> {
    if let Some(arm) = std::iter::successors(row.cond(), |&c| pp.enclosing(c))
        .filter(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
        .last()
    {
        return Some(arm);
    }
    let (base, _) = sm.entry_bounds(row.hash)?;
    condition_stack(sm, pp, base, row.hash)
        .filter(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
        .last()
}

/// Lexes a directive line range `lo..hi` without a token-count cap and without
/// failing on non-error diagnostics (such as ignored-trigraph or line-splice
/// warnings).
fn lex_directive_range(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    lo: Loc,
    hi: Loc,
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
    lexer.set_in_directive(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next();
        if token.is_eof() || token.kind == TokKind::Eod {
            let has_error =
                lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error);
            return (!has_error).then_some(tokens);
        }
        tokens.push(token);
    }
}

fn collect_open_names(
    sm: &SourceManager,
    local_syms: &Interner,
    pp: &PpRecord,
    opts: LexOptions,
    site_heads: &mut FxHashSet<Symbol>,
) {
    let kw_defined = local_syms.intern("defined");
    for row in pp.conds() {
        if matches!(row.kind(), CondKind::Else | CondKind::Endif) {
            continue;
        }
        let Some(toks) = lex_directive_range(sm, local_syms, opts, row.cond, row.end) else {
            continue;
        };
        for tok in toks {
            if let TokKind::Identifier(sym) = tok.kind
                && sym != kw_defined
            {
                site_heads.insert(sym);
            }
        }
    }
}

fn is_non_site_directive(name: &str) -> bool {
    matches!(
        name,
        "define"
            | "undef"
            | "ifdef"
            | "ifndef"
            | "elifdef"
            | "elifndef"
            | "else"
            | "endif"
            | "error"
            | "warning"
    )
}

fn is_non_computed_include(name: &str, rest: &[Token]) -> bool {
    if !matches!(name, "include" | "include_next" | "import" | "embed") {
        return false;
    }
    match rest.first().map(|t| t.kind) {
        Some(TokKind::StringLit(_)) => rest.len() == 1,
        Some(TokKind::Punct(Punct::Less)) => {
            rest.last().is_some_and(|t| t.kind == TokKind::Punct(Punct::Greater))
        }
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OpenParen {
    head: ParenHead,
    cond_depth: usize,
    crossed_arm: bool,
}

#[allow(clippy::struct_excessive_bools)]
struct ArmFrame {
    outermost_non_live: Option<CondIx>,
    arm_taken: bool,
    incoming_boundary: bool,
    all_boundaries: bool,
    has_else: bool,
    incoming_parens: Vec<OpenParen>,
    exit_parens: Vec<OpenParen>,
    live_exit_parens: Option<Vec<OpenParen>>,
    incoming_site_depth: Option<usize>,
}

struct ActiveSite {
    depth: usize,
    arm_depth: usize,
    non_live_arm: Option<CondIx>,
}

fn diff_open_parens(exit: &mut [OpenParen], arm: &[OpenParen]) {
    for (slot, entry) in exit.iter_mut().zip(arm) {
        if slot.head != entry.head {
            slot.head = ParenHead::Unknown;
        }
    }
}

struct ScanCtx<'a> {
    sm: &'a SourceManager,
    local_syms: &'a Interner,
    opts: LexOptions,
    b_live: OpPieces,
    b_star: OpPieces,
    extra_piece_arms: &'a [CondIx],
    site_heads: &'a FxHashSet<Symbol>,
    unapplied_pragma_macros: &'a FxHashSet<Symbol>,
    fn_pragma_wrappers: &'a FxHashSet<Symbol>,
    conditions: &'a FxHashMap<Loc, (CondIx, CondKind, CondOutcome)>,
    kw_push: Symbol,
    kw_pop: Symbol,
    kw_u_pragma: Symbol,
    kw_ms_pragma: Symbol,
    state: &'a mut SkippedPragmaState,
}

impl ScanCtx<'_> {
    fn is_pragma_op(&self, sym: Symbol) -> bool {
        sym == self.kw_u_pragma || sym == self.kw_ms_pragma
    }

    fn is_unapplied_pragma_ref(&self, sym: Symbol) -> bool {
        self.is_pragma_op(sym) || self.unapplied_pragma_macros.contains(&sym)
    }

    fn is_site_head(&self, head: ParenHead) -> bool {
        match head {
            ParenHead::None => false,
            ParenHead::Unknown => true,
            ParenHead::Ident(sym) => self.site_heads.contains(&sym),
        }
    }

    fn pieces_of(&self, toks: &[Token]) -> OpPieces {
        let mut pieces = OpPieces::default();
        for tok in toks {
            if let TokKind::Identifier(sym) = tok.kind {
                pieces.insert_ident(self.local_syms.as_str(sym));
            }
        }
        pieces
    }

    fn receipt_extra_arms(&mut self) {
        for &arm in self.extra_piece_arms {
            self.state.record_skipped(arm, SkippedPragmaTarget::All);
        }
    }

    fn eval_site(&mut self, non_live_arm: Option<CondIx>, toks: &[Token], is_pragma_line: bool) {
        let p_s = self.pieces_of(toks);
        if let Some(arm) = non_live_arm {
            scan_spelled_ops(
                self.sm,
                self.local_syms,
                toks,
                self.opts,
                is_pragma_line,
                None,
                |target| self.state.record_skipped(arm, target),
            );
            if self.b_star.union(p_s).forms() {
                self.state.record_skipped(arm, SkippedPragmaTarget::All);
            }
        } else {
            let skip_spelled = is_pragma_line
                && is_live_strict_pragma_push_pop(
                    self.sm,
                    self.local_syms,
                    toks,
                    self.opts,
                    self.kw_push,
                    self.kw_pop,
                );
            if !skip_spelled {
                scan_spelled_ops(
                    self.sm,
                    self.local_syms,
                    toks,
                    self.opts,
                    is_pragma_line,
                    None,
                    |target| self.state.record_unconditional(target),
                );
            }
            if self.b_live.union(p_s).forms() {
                self.state.record_unconditional(SkippedPragmaTarget::All);
            } else if self.b_star.union(p_s).forms() {
                self.receipt_extra_arms();
            }
        }
    }

    fn flush_skipped_run(&mut self, arm: Option<CondIx>, toks: &mut Vec<Token>) {
        if toks.is_empty() {
            return;
        }
        if let Some(arm_ix) = arm {
            scan_spelled_ops(self.sm, self.local_syms, toks, self.opts, false, None, |target| {
                self.state.record_skipped(arm_ix, target);
            });
        }
        toks.clear();
    }

    fn flush_cross_arm_live(&mut self, toks: &mut Vec<Token>) {
        if toks.is_empty() {
            return;
        }
        self.eval_site(None, toks, false);
        toks.clear();
    }

    fn flush_site(&mut self, slot: &mut Option<ActiveSite>, site_toks: &mut Vec<Token>) {
        if let Some(site) = slot.take() {
            self.eval_site(site.non_live_arm, site_toks, false);
            site_toks.clear();
        }
    }

    #[allow(clippy::too_many_lines)]
    fn scan_file(&mut self, file: FileId, base: Loc, is_included: bool) {
        use TokKind::Punct as P;
        let mut lex = Lexer::new(self.sm, self.local_syms, file, base, self.opts);
        lex.set_keep_comments(false);
        lex.set_record_comments(false);

        let mut cond_stack: Vec<ArmFrame> = Vec::new();
        let mut open_parens: Vec<OpenParen> = Vec::new();
        let mut last_closed: Option<ParenHead> = None;
        // Start each entered file (and the main file after `-include` prefixes)
        // as an unknown boundary so a leading `(` with no preceding token in
        // this file opens an expansion site (`ParenHead::Unknown`).
        let mut prev_kind: Option<TokKind> = Some(TokKind::Eod);
        let mut boundary = false;
        let mut pending_fn_wrapper: Option<CondIx> = None;

        let mut active_site: Option<ActiveSite> = None;
        let mut just_closed_site: Option<ActiveSite> = None;
        let mut site_toks: Vec<Token> = Vec::new();
        let mut skipped_run_toks: Vec<Token> = Vec::new();
        let mut cross_arm_live_toks: Vec<Token> = Vec::new();
        let mut dir_toks: Vec<Token> = Vec::new();

        loop {
            if self.state.unconditional_all {
                return;
            }
            let tok = lex.next();
            if tok.is_eof() {
                // Any pending dangling wrapper can only be set inside an open
                // non-live arm, which the open-arm EOF check below already
                // refuses unconditionally.
                let cur_arm = cond_stack.last().and_then(|f| f.outermost_non_live);
                self.flush_skipped_run(cur_arm, &mut skipped_run_toks);
                self.flush_cross_arm_live(&mut cross_arm_live_toks);
                self.flush_site(&mut just_closed_site, &mut site_toks);
                self.flush_site(&mut active_site, &mut site_toks);
                if !cond_stack.is_empty() || (is_included && !open_parens.is_empty()) {
                    self.state.record_unconditional(SkippedPragmaTarget::All);
                }
                return;
            }
            if tok.kind == P(Punct::Hash) && tok.has(TokFlags::START_OF_LINE) {
                if let Some(arm) = pending_fn_wrapper.take() {
                    self.state.record_skipped(arm, SkippedPragmaTarget::All);
                }
                let cur_arm = cond_stack.last().and_then(|f| f.outermost_non_live);
                self.flush_skipped_run(cur_arm, &mut skipped_run_toks);
                self.flush_cross_arm_live(&mut cross_arm_live_toks);
                self.flush_site(&mut just_closed_site, &mut site_toks);

                lex.set_in_directive(true);
                dir_toks.clear();
                loop {
                    let t = lex.next();
                    if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                        break;
                    }
                    dir_toks.push(t);
                }
                lex.set_in_directive(false);

                let hash_loc = tok.span.lo;
                let dir_name = match dir_toks.first().map(|t| t.kind) {
                    Some(TokKind::Identifier(sym)) => Some(self.local_syms.as_str(sym)),
                    _ => None,
                };
                let cond_row = self.conditions.get(&hash_loc).copied();
                let dir_non_live = if cond_row.is_some_and(|(_, k, _)| !k.is_opener()) {
                    cond_stack
                        .get(..cond_stack.len().saturating_sub(1))
                        .and_then(|s| s.last())
                        .and_then(|f| f.outermost_non_live)
                } else {
                    cur_arm
                };

                // Backstop: any non-live directive line (other than `#define`,
                // handled in Pass 1b) naming `_Pragma`/`__pragma`, a transitive
                // unapplied pragma macro, or a dangling function-like pragma
                // wrapper not followed by `(` receipts its outermost non-live
                // arm unconditionally.
                if let Some(arm) = dir_non_live
                    && dir_name != Some("define")
                {
                    let tail = &dir_toks[1..];
                    let hits_pragma = tail.iter().enumerate().any(|(i, t)| {
                        let TokKind::Identifier(s) = t.kind else {
                            return false;
                        };
                        if self.is_unapplied_pragma_ref(s) {
                            return true;
                        }
                        self.fn_pragma_wrappers.contains(&s)
                            && tail.get(i + 1).is_none_or(|next| next.kind != P(Punct::LParen))
                    });
                    if hits_pragma {
                        self.state.record_skipped(arm, SkippedPragmaTarget::All);
                    }
                }

                // Evaluate macro-expanded directive site and spelled operations.
                if let Some(name) = dir_name
                    && !is_non_site_directive(name)
                    && !is_non_computed_include(name, &dir_toks[1..])
                {
                    self.eval_site(dir_non_live, &dir_toks[1..], name == "pragma");
                }

                // Update conditional stack and paren-head tracking across arms.
                if let Some((cond_ix, kind, outcome)) = cond_row {
                    let is_taken = outcome == CondOutcome::Taken;
                    if kind.is_opener() {
                        let outer_non_live = cur_arm.or_else(|| (!is_taken).then_some(cond_ix));
                        let incoming_parens = open_parens.clone();
                        let exit_parens = incoming_parens.clone();
                        let incoming_site_depth = active_site.as_ref().map(|s| s.depth);
                        cond_stack.push(ArmFrame {
                            outermost_non_live: outer_non_live,
                            arm_taken: is_taken && cur_arm.is_none(),
                            incoming_boundary: boundary,
                            all_boundaries: true,
                            has_else: false,
                            incoming_parens,
                            exit_parens,
                            live_exit_parens: None,
                            incoming_site_depth,
                        });
                    } else if !cond_stack.is_empty() {
                        let stack_len = cond_stack.len();
                        let outer_non_live = cond_stack
                            .get(..stack_len - 1)
                            .and_then(|s| s.last())
                            .and_then(|f| f.outermost_non_live);
                        // Backstop (b): any expansion site (including `_Pragma(` /
                        // `__pragma(`) opened in this arm and cut by
                        // `#else`/`#elif`/`#endif` receipts the arm when non-live.
                        let site_cut =
                            active_site.as_ref().is_some_and(|s| s.arm_depth >= stack_len);
                        if site_cut && let Some(arm) = cur_arm {
                            self.state.record_skipped(arm, SkippedPragmaTarget::All);
                        }
                        let frame = cond_stack.last_mut().unwrap();
                        if frame.arm_taken {
                            frame.live_exit_parens = Some(open_parens.clone());
                        }
                        frame.all_boundaries &= boundary && open_parens.is_empty();
                        if kind == CondKind::Endif {
                            boundary = frame.all_boundaries
                                && (frame.has_else
                                    || (frame.incoming_boundary
                                        && frame.incoming_parens.is_empty()));
                            let mut popped = cond_stack.pop().unwrap();
                            diff_open_parens(&mut popped.exit_parens, &open_parens);
                            let mut merged = popped.live_exit_parens.unwrap_or(open_parens);
                            let incoming_len = popped.incoming_parens.len();
                            for (idx, slot) in merged.iter_mut().enumerate() {
                                if let Some(prev) = popped.exit_parens.get(idx)
                                    && prev.head != slot.head
                                {
                                    slot.head = ParenHead::Unknown;
                                }
                                if idx >= incoming_len || slot.cond_depth >= stack_len {
                                    slot.crossed_arm = true;
                                    slot.cond_depth = cond_stack.len();
                                }
                            }
                            open_parens = merged;
                            if let Some(site) = active_site.as_mut()
                                && site.arm_depth >= stack_len
                            {
                                site.arm_depth = cond_stack.len();
                                site.non_live_arm = outer_non_live;
                            }
                        } else {
                            // `#elif` / `#elifdef` / `#elifndef` / `#else`:
                            // if an active site opened inside the arm we are leaving,
                            // flush it when live (non-live arms are already receipted
                            // by backstop (b)); if opened before this chain, restore
                            // its depth.
                            if active_site.as_ref().is_some_and(|s| s.arm_depth >= stack_len) {
                                if cur_arm.is_none() {
                                    self.flush_site(&mut active_site, &mut site_toks);
                                } else {
                                    active_site = None;
                                    site_toks.clear();
                                }
                            } else if let Some(site) = active_site.as_mut()
                                && let Some(saved) = frame.incoming_site_depth
                            {
                                site.depth = saved;
                            }
                            boundary = frame.incoming_boundary;
                            diff_open_parens(&mut frame.exit_parens, &open_parens);
                            open_parens.clone_from(&frame.incoming_parens);
                            frame.has_else = kind == CondKind::Else;
                            frame.outermost_non_live =
                                outer_non_live.or_else(|| (!is_taken).then_some(cond_ix));
                            frame.arm_taken = is_taken && outer_non_live.is_none();
                        }
                    } else {
                        self.state.record_unconditional(SkippedPragmaTarget::All);
                        return;
                    }
                } else if let Some(name) = dir_name
                    && text_shape::conditional(name).is_some()
                {
                    // Unrecorded conditional directive in an entered file: fail closed.
                    self.state.record_unconditional(SkippedPragmaTarget::All);
                    return;
                } else if dir_name
                    .is_some_and(|n| matches!(n, "include" | "include_next" | "import" | "embed"))
                {
                    boundary = false;
                }

                last_closed = None;
                prev_kind = if boundary { None } else { Some(TokKind::Eod) };
                continue;
            }

            // Running token outside directives.
            if let Some(arm) = pending_fn_wrapper.take()
                && tok.kind != P(Punct::LParen)
            {
                self.state.record_skipped(arm, SkippedPragmaTarget::All);
            }
            let cur_arm = cond_stack.last().and_then(|f| f.outermost_non_live);
            // Backstop: in a non-live arm, receipt the outermost non-live arm on
            // `_Pragma`/`__pragma`, any transitive unapplied pragma macro, or
            // any dangling function-like pragma wrapper not followed by `(`.
            if let Some(arm) = cur_arm
                && let TokKind::Identifier(sym) = tok.kind
            {
                if self.is_unapplied_pragma_ref(sym) {
                    self.state.record_skipped(arm, SkippedPragmaTarget::All);
                } else if self.fn_pragma_wrappers.contains(&sym) {
                    pending_fn_wrapper = Some(arm);
                }
            }

            let in_cross_arm_before = open_parens.iter().any(|p| p.crossed_arm);
            let head_for_lparen = if tok.kind == P(Punct::LParen) {
                let head = match prev_kind {
                    Some(TokKind::Identifier(id)) => ParenHead::Ident(id),
                    Some(P(Punct::RParen)) => last_closed.unwrap_or(ParenHead::Unknown),
                    Some(TokKind::Eod) => ParenHead::Unknown,
                    _ => ParenHead::None,
                };
                open_parens.push(OpenParen {
                    head,
                    cond_depth: cond_stack.len(),
                    crossed_arm: false,
                });
                last_closed = None;
                Some(head)
            } else if tok.kind == P(Punct::RParen) {
                last_closed = open_parens.pop().map(|p| p.head);
                None
            } else {
                last_closed = None;
                None
            };
            let in_cross_arm_after = open_parens.iter().any(|p| p.crossed_arm);

            if let Some(site) = active_site.as_mut() {
                site_toks.push(tok);
                if tok.kind == P(Punct::LParen) {
                    site.depth += 1;
                } else if tok.kind == P(Punct::RParen) {
                    site.depth -= 1;
                    if site.depth == 0 {
                        just_closed_site = active_site.take();
                    }
                }
            } else if tok.kind == P(Punct::LParen) {
                if let Some(mut chained) = just_closed_site.take() {
                    chained.depth = 1;
                    active_site = Some(chained);
                    site_toks.push(tok);
                } else if let Some(head) = head_for_lparen
                    && self.is_site_head(head)
                {
                    self.flush_skipped_run(cur_arm, &mut skipped_run_toks);
                    self.flush_cross_arm_live(&mut cross_arm_live_toks);
                    site_toks.clear();
                    site_toks.push(tok);
                    active_site = Some(ActiveSite {
                        depth: 1,
                        arm_depth: cond_stack.len(),
                        non_live_arm: cur_arm,
                    });
                } else if cur_arm.is_some() {
                    skipped_run_toks.push(tok);
                } else if in_cross_arm_before {
                    cross_arm_live_toks.push(tok);
                }
            } else {
                self.flush_site(&mut just_closed_site, &mut site_toks);
                if cur_arm.is_some() {
                    skipped_run_toks.push(tok);
                } else if in_cross_arm_before {
                    cross_arm_live_toks.push(tok);
                    if !in_cross_arm_after {
                        self.flush_cross_arm_live(&mut cross_arm_live_toks);
                    }
                }
            }

            boundary = matches!(tok.kind, P(Punct::Semi | Punct::LBrace | Punct::RBrace));
            prev_kind = Some(tok.kind);
        }
    }

    /// Per-file fallback when a live or command-line definition has unbalanced
    /// parentheses: treats the entire file's tokens as one live site.
    fn scan_file_unbalanced(&mut self, file: FileId, base: Loc) {
        use TokKind::Punct as P;
        let mut lex = Lexer::new(self.sm, self.local_syms, file, base, self.opts);
        lex.set_keep_comments(false);
        lex.set_record_comments(false);

        let mut file_pieces = OpPieces::default();
        let mut run_toks: Vec<Token> = Vec::new();
        let mut dir_toks: Vec<Token> = Vec::new();

        loop {
            if self.state.unconditional_all {
                return;
            }
            let tok = lex.next();
            if tok.is_eof() {
                break;
            }
            if tok.kind == P(Punct::Hash) && tok.has(TokFlags::START_OF_LINE) {
                if !run_toks.is_empty() {
                    scan_spelled_ops(
                        self.sm,
                        self.local_syms,
                        &run_toks,
                        self.opts,
                        false,
                        None,
                        |target| self.state.record_unconditional(target),
                    );
                    run_toks.clear();
                }
                lex.set_in_directive(true);
                dir_toks.clear();
                loop {
                    let t = lex.next();
                    if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                        break;
                    }
                    dir_toks.push(t);
                }
                lex.set_in_directive(false);
                let dir_name = match dir_toks.first().map(|t| t.kind) {
                    Some(TokKind::Identifier(sym)) => Some(self.local_syms.as_str(sym)),
                    _ => None,
                };
                if let Some(name) = dir_name
                    && !is_non_site_directive(name)
                    && !is_non_computed_include(name, &dir_toks[1..])
                {
                    let rest = &dir_toks[1..];
                    file_pieces = file_pieces.union(self.pieces_of(rest));
                    let skip_spelled = name == "pragma"
                        && is_live_strict_pragma_push_pop(
                            self.sm,
                            self.local_syms,
                            rest,
                            self.opts,
                            self.kw_push,
                            self.kw_pop,
                        );
                    if !skip_spelled {
                        scan_spelled_ops(
                            self.sm,
                            self.local_syms,
                            rest,
                            self.opts,
                            name == "pragma",
                            None,
                            |target| self.state.record_unconditional(target),
                        );
                    }
                }
                continue;
            }
            if let TokKind::Identifier(sym) = tok.kind {
                file_pieces.insert_ident(self.local_syms.as_str(sym));
            }
            run_toks.push(tok);
        }
        if !run_toks.is_empty() {
            scan_spelled_ops(
                self.sm,
                self.local_syms,
                &run_toks,
                self.opts,
                false,
                None,
                |target| self.state.record_unconditional(target),
            );
        }
        if self.b_live.union(file_pieces).forms() {
            self.state.record_unconditional(SkippedPragmaTarget::All);
        } else if self.b_star.union(file_pieces).forms() {
            self.receipt_extra_arms();
        }
    }
}

#[cfg(test)]
std::thread_local! {
    static COLLECT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_collect_calls() -> usize {
    COLLECT_CALLS.with(|c| c.replace(0))
}

#[allow(clippy::too_many_lines)]
pub(super) fn collect(
    sm: &SourceManager,
    syms: &Interner,
    pp: &PpRecord,
    opts: LexOptions,
    all_macro_names: &FxHashSet<&str>,
) -> SkippedPragmaState {
    struct DefPragmaMeta {
        name: Symbol,
        is_fn: bool,
    }

    #[cfg(test)]
    COLLECT_CALLS.with(|c| c.set(c.get() + 1));

    let mut state = SkippedPragmaState::default();
    let mut b_live = OpPieces::default();
    let mut any_live_unbalanced = false;
    let mut body_buf: Vec<Token> = Vec::new();
    let local_syms = Interner::new();
    let kw_u_pragma = local_syms.intern("_Pragma");
    let kw_ms_pragma = local_syms.intern("__pragma");
    let mut def_metas: Vec<DefPragmaMeta> = Vec::new();
    let mut rev_refs: FxHashMap<Symbol, Vec<(usize, bool)>> = FxHashMap::default();
    let mut reaches_pragma: FxHashSet<Symbol> = FxHashSet::default();
    let mut unapplied_pragma_macros: FxHashSet<Symbol> = FxHashSet::default();

    // Pass 1a: live replacement lists (including command-line definitions).
    for d in pp.defs() {
        if d.def.is_builtin() {
            continue;
        }
        body_buf.clear();
        body_buf.extend(d.def.body());
        if !is_paren_balanced(&body_buf) {
            any_live_unbalanced = true;
        }
        let params = d.def.params();
        scan_spelled_ops(sm, syms, &body_buf, opts, false, Some(params), |target| {
            state.record_unconditional(target);
        });
        if state.unconditional_all {
            return state;
        }
        let def_idx = def_metas.len();
        let def_name = local_syms.intern(syms.as_str(d.def.name()));
        def_metas.push(DefPragmaMeta { name: def_name, is_fn: d.def.is_function_like() });
        let mut has_any_pragma = false;
        let mut has_unapplied_pragma = false;
        for (i, tok) in body_buf.iter().enumerate() {
            if let TokKind::Identifier(sym) = tok.kind
                && !params.contains(&sym)
            {
                let ident = syms.as_str(sym);
                let followed_by_lparen =
                    body_buf.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen));
                if matches!(ident, "_Pragma" | "__pragma") {
                    has_any_pragma = true;
                    if !followed_by_lparen {
                        has_unapplied_pragma = true;
                    }
                } else {
                    rev_refs
                        .entry(local_syms.intern(ident))
                        .or_default()
                        .push((def_idx, followed_by_lparen));
                }
                b_live.insert_ident(ident);
            }
        }
        if has_any_pragma {
            reaches_pragma.insert(def_name);
        }
        if has_unapplied_pragma {
            unapplied_pragma_macros.insert(def_name);
        }
    }
    if b_live.forms() {
        state.record_unconditional(SkippedPragmaTarget::All);
        return state;
    }

    // Pass 1b: skipped `#define` replacement lists, grouped per outermost
    // non-live conditional arm.
    let mut arm_pieces: FxHashMap<CondIx, OpPieces> = FxHashMap::default();
    let mut skipped_def_refs: Vec<(CondIx, Vec<(Symbol, bool)>)> = Vec::new();
    for row in pp.skipped_macros() {
        if !row.is_define() {
            continue;
        }
        let Some(arm) = outermost_non_live_for_skipped_macro(sm, pp, row) else {
            state.record_unconditional(SkippedPragmaTarget::All);
            return state;
        };
        let Some(toks) = lex_directive_range(sm, &local_syms, opts, row.hash, row.end) else {
            state.record_skipped(arm, SkippedPragmaTarget::All);
            continue;
        };
        let Some((params, body)) = split_skipped_define(&toks, row.is_function_like()) else {
            state.record_skipped(arm, SkippedPragmaTarget::All);
            continue;
        };
        if !is_paren_balanced(body) {
            state.record_skipped(arm, SkippedPragmaTarget::All);
        }
        scan_spelled_ops(sm, &local_syms, body, opts, false, Some(&params), |target| {
            state.record_skipped(arm, target);
        });
        let entry = arm_pieces.entry(arm).or_default();
        let def_idx = row.name().map(|name| {
            let idx = def_metas.len();
            def_metas.push(DefPragmaMeta {
                name: local_syms.intern(name),
                is_fn: row.is_function_like(),
            });
            idx
        });
        let mut has_any_pragma = false;
        let mut has_unapplied_pragma = false;
        let mut refs: Vec<(Symbol, bool)> = Vec::new();
        for (i, tok) in body.iter().enumerate() {
            if let TokKind::Identifier(sym) = tok.kind
                && !params.contains(&sym)
            {
                let followed_by_lparen =
                    body.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen));
                if sym == kw_u_pragma || sym == kw_ms_pragma {
                    has_any_pragma = true;
                    if !followed_by_lparen {
                        has_unapplied_pragma = true;
                    }
                } else {
                    if let Some(idx) = def_idx {
                        rev_refs.entry(sym).or_default().push((idx, followed_by_lparen));
                    }
                    refs.push((sym, followed_by_lparen));
                }
                entry.insert_ident(local_syms.as_str(sym));
            }
        }
        if has_unapplied_pragma {
            state.record_skipped(arm, SkippedPragmaTarget::All);
        }
        if let Some(idx) = def_idx {
            let def_name = def_metas[idx].name;
            if has_any_pragma {
                reaches_pragma.insert(def_name);
            }
            if has_unapplied_pragma {
                unapplied_pragma_macros.insert(def_name);
            }
        }
        if !refs.is_empty() {
            skipped_def_refs.push((arm, refs));
        }
    }

    // Close `reaches_pragma` transitively over live and skipped `#define` bodies.
    let mut worklist: Vec<Symbol> = reaches_pragma.iter().copied().collect();
    while let Some(sym) = worklist.pop() {
        if let Some(users) = rev_refs.get(&sym) {
            for &(def_idx, _) in users {
                let user = def_metas[def_idx].name;
                if reaches_pragma.insert(user) {
                    worklist.push(user);
                }
            }
        }
    }

    // Seed function-like pragma wrappers and close both `unapplied_pragma_macros`
    // and `fn_pragma_wrappers` transitively.
    let mut fn_pragma_wrappers: FxHashSet<Symbol> = def_metas
        .iter()
        .filter(|m| m.is_fn && reaches_pragma.contains(&m.name))
        .map(|m| m.name)
        .collect();
    let mut unapplied_wl: Vec<Symbol> = unapplied_pragma_macros.iter().copied().collect();
    let mut fn_wl: Vec<Symbol> = fn_pragma_wrappers.iter().copied().collect();
    while !unapplied_wl.is_empty() || !fn_wl.is_empty() {
        while let Some(sym) = unapplied_wl.pop() {
            if let Some(users) = rev_refs.get(&sym) {
                for &(def_idx, _) in users {
                    let user = def_metas[def_idx].name;
                    if unapplied_pragma_macros.insert(user) {
                        unapplied_wl.push(user);
                    }
                }
            }
        }
        while let Some(sym) = fn_wl.pop() {
            if let Some(users) = rev_refs.get(&sym) {
                for &(def_idx, followed_by_lparen) in users {
                    if followed_by_lparen {
                        continue;
                    }
                    let meta = &def_metas[def_idx];
                    if meta.is_fn {
                        if unapplied_pragma_macros.insert(meta.name) {
                            unapplied_wl.push(meta.name);
                        }
                    } else if fn_pragma_wrappers.insert(meta.name) {
                        fn_wl.push(meta.name);
                    }
                }
            }
        }
    }

    if !unapplied_pragma_macros.is_empty() || !fn_pragma_wrappers.is_empty() {
        for (arm, refs) in &skipped_def_refs {
            let hits = refs.iter().any(|&(sym, followed_by_lparen)| {
                unapplied_pragma_macros.contains(&sym)
                    || (!followed_by_lparen && fn_pragma_wrappers.contains(&sym))
            });
            if hits {
                state.record_skipped(*arm, SkippedPragmaTarget::All);
            }
        }
    }

    let mut b_star = b_live;
    let mut extra_piece_arms: Vec<CondIx> = Vec::new();
    for (&arm, &pieces) in &arm_pieces {
        b_star = b_star.union(pieces);
        if pieces.has_new_over(b_live) {
            extra_piece_arms.push(arm);
        }
    }
    if b_star.forms() {
        for &arm in &extra_piece_arms {
            state.record_skipped(arm, SkippedPragmaTarget::All);
        }
    }

    // Build the site-head set: every macro name in read text (defined live or
    // skipped, pushed, undef'd live or skipped) plus every open name in
    // conditional directives. Every executed live `_Pragma(...)` records
    // `Builtin::Pragma` in `pp.defs()` (and hence `all_macro_names`), while
    // non-live `_Pragma` mentions are receipted unconditionally by the
    // non-live backstop; `__pragma` is inserted explicitly because it is not a
    // registered built-in macro.
    let mut site_heads: FxHashSet<Symbol> = FxHashSet::default();
    for &name in all_macro_names {
        site_heads.insert(local_syms.intern(name));
    }
    for u in pp.undefs() {
        site_heads.insert(local_syms.intern(syms.as_str(u.name)));
    }
    for row in pp.skipped_macros() {
        if let Some(name) = row.name() {
            site_heads.insert(local_syms.intern(name));
        }
    }
    collect_open_names(sm, &local_syms, pp, opts, &mut site_heads);
    site_heads.insert(kw_ms_pragma);

    let conditions: FxHashMap<Loc, (CondIx, CondKind, CondOutcome)> = pp
        .conds()
        .iter()
        .enumerate()
        .map(|(i, row)| (row.hash, (CondIx::from_index(i), row.kind(), row.outcome())))
        .collect();

    let kw_push = local_syms.intern("push_macro");
    let kw_pop = local_syms.intern("pop_macro");

    let mut ctx = ScanCtx {
        sm,
        local_syms: &local_syms,
        opts,
        b_live,
        b_star,
        extra_piece_arms: &extra_piece_arms,
        site_heads: &site_heads,
        unapplied_pragma_macros: &unapplied_pragma_macros,
        fn_pragma_wrappers: &fn_pragma_wrappers,
        conditions: &conditions,
        kw_push,
        kw_pop,
        kw_u_pragma,
        kw_ms_pragma,
        state: &mut state,
    };

    let main_entry = pp.main_file().into_iter().map(|f| (f, sm.loc(f, 0), false));
    let prefix_entries = pp.prefix_main_files().iter().copied().map(|f| (f, sm.loc(f, 0), true));
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base, true)),
        _ => None,
    });
    for (file, base, is_included) in main_entry.chain(prefix_entries).chain(includes) {
        if any_live_unbalanced {
            ctx.scan_file_unbalanced(file, base);
        } else {
            ctx.scan_file(file, base, is_included);
        }
        if ctx.state.unconditional_all {
            break;
        }
    }

    state
}
