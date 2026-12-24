//! The parser's token source (spec/parse.md §2): the preprocessor's
//! phase-4 output behind a sliding lookahead window.
//!
//! [`TokenSource`] pulls tokens from [`Preprocessor::next_item`] on demand.
//! Lookahead is by absolute token index (the parser's `tok_at(i)`): the
//! window holds every token from a little behind the parser's position to
//! the furthest token looked at, and consumed tokens are dropped as the
//! parser advances ([`TokenSource::release`]). Alternative tokens
//! ([lex.digraph]/2: `and`, `bitor`, ...) become their punctuators here;
//! other keywords stay identifiers for the parser to classify.
//!
//! Pragmas are checked as they are read (`crate::pragma`); those with a
//! semantic effect become [`Event`]s keyed by the index of the token they
//! precede, which the parser acts on when it reaches that token
//! (spec/parse.md §2.3). A `module` / `import` directive is
//! reported and its tokens through the `;` dropped. After a fatal error
//! (`fatal error: 'x' file not found`) the source ends: clang stops
//! parsing there too.

use std::collections::VecDeque;

use kiln_ast::ns_lookup::{NsTokenAction, NsTokenRewrites};
use kiln_diag::DiagEngine;
use kiln_lex::{LexOptions, Punct, TokFlags, TokKind, Token};
use kiln_pp::{Marker, PpItem, Preprocessor};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

use crate::keywords::ALTERNATIVE_TOKENS;
use crate::pragma::{PragmaCx, classify};
use crate::token_table::TokenRow;

/// A preprocessor event the parser acts on when it reaches the token
/// after it (clang's pragma annotation tokens).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `#pragma pack(...)` (clang's `PragmaPackHandler`).
    PragmaPack {
        /// The `pack` token.
        loc: Loc,
        /// What it does.
        action: kiln_sema::pragma_pack::PackAction,
        /// The label of `push` / `pop`.
        label: Option<String>,
        /// The alignment token, if one is given.
        align: Option<Token>,
    },
    /// `#pragma options align=k` / `#pragma align=k`.
    PragmaOptionsAlign {
        /// The `options` / `align` token.
        loc: Loc,
        /// `k`.
        kind: kiln_sema::pragma_pack::OptionsAlign,
    },
    /// `#pragma ms_struct on` (`on`) or `off` / `reset`.
    PragmaMsStruct {
        /// The `ms_struct` token.
        loc: Loc,
        /// `on`.
        on: bool,
    },
    /// `#pragma GCC visibility push(v)` / `pop`.
    Visibility {
        /// The `visibility` token.
        loc: Loc,
        /// The pushed visibility (`None` for `pop`).
        push: Option<String>,
    },
    /// End of a replayed PCH prefix (`-fno-kiln-pch-snapshot`, WP-4099):
    /// resets per-TU pragma state that clang does not carry across a PCH
    /// boundary (the `#pragma GCC visibility` stack).
    EndPchPrefix,
    /// `#pragma weak name` or `#pragma weak name = target`.
    PragmaWeak {
        /// The name.
        name: Symbol,
        /// Its token.
        loc: Loc,
        /// The target of the alias form and its token.
        target: Option<(Symbol, Loc)>,
    },
    /// `#pragma redefine_extname old new`.
    RedefineExtname {
        /// `old` and its token.
        old: (Symbol, Loc),
        /// `new` and its token.
        new: (Symbol, Loc),
    },
    /// `#pragma clang attribute ...` (clang's `annot_pragma_attribute`).
    PragmaAttribute(AttrPragma),
    /// `#pragma clang section kind="name" ...`: each kind with its kind
    /// token and name (empty: `""`, which clears it), up to the first
    /// error.
    PragmaClangSection(Vec<(kiln_sema::section::ClangSectionKind, Loc, Box<[u8]>)>),
    /// `#pragma clang optimize off` / `on` (clang's `PragmaOptimizeHandler`,
    /// WP-4111).
    PragmaClangOptimize {
        /// The `optimize` token.
        loc: Loc,
        /// `true` for `off`, `false` for `on`.
        off: bool,
    },
    /// `#pragma comment(lib, "...")` (ELF; WP-4111).
    PragmaCommentLib(Box<[u8]>),
    /// `#pragma unused(id1, id2, ...)` (clang's `PragmaUnusedHandler`,
    /// WP-4111), applied at the token `before`.
    PragmaUnused {
        /// The token the pragma precedes (filled in when it is read).
        before: Loc,
        /// The `unused` token.
        loc: Loc,
        /// The identifier arguments and their token locations.
        idents: Vec<(Symbol, Loc)>,
    },
    /// A `#pragma unused` syntax warning (WP-4162): queued so warnings emit in
    /// Clang's order after any preceding `PragmaUnused` at the same token,
    /// while executing eagerly during complete-class token capture.
    PragmaUnusedDiag {
        /// The token the pragma precedes (filled in when it is read).
        before: Loc,
        /// The diagnostic id.
        id: kiln_diag::DiagId,
        /// Where the warning is reported.
        loc: Loc,
        /// Optional pragma-name argument for diagnostics that take `{0}`.
        what: Option<&'static str>,
    },
    /// A module directive the preprocessor parsed (modules enabled,
    /// spec/modules.md §3); its tokens never reach the parser.
    ModuleDirective(kiln_pp::ModuleDirective),
    /// The tokens of an imported unit start here (spec/modules.md §3).
    UnitBegin {
        /// The unit's key (module name, `M:P`, or `"` + header path).
        key: String,
        /// A header unit.
        header: bool,
        /// The import that started it.
        span: Span,
        /// The carried constant results of a kind-2 module file
        /// (spec/modules.md §11.11).
        carried: Option<std::rc::Rc<kiln_pp::bmi::CarriedSection>>,
        /// The unit's declaration image, built in place of its tokens
        /// (spec/modules.md §11.11 "Part 2a").
        image: Option<std::rc::Rc<kiln_pp::bmi::ImageSection>>,
    },
    /// The tokens of the imported unit `key` ended.
    UnitEnd {
        /// The unit's key.
        key: String,
        /// The unit's declaration image, built after its preamble's
        /// tokens (S6, spec/modules.md §11.11 "Imports, partitions and
        /// using-declarations"), and the import's span.
        image: Option<(std::rc::Rc<kiln_pp::bmi::ImageSection>, Span)>,
    },
    /// A loop-hint pragma (`#pragma unroll`, `#pragma clang loop`, ...;
    /// clang's `annot_pragma_loop_hint` tokens, spec/parse.md §2.3),
    /// applied to the statement starting at `before`.
    LoopHints {
        /// The token the pragma precedes (filled in when it is read).
        before: Loc,
        /// The hints, in source order.
        hints: Vec<LoopHintInfo>,
    },
    /// A floating-point pragma (`#pragma STDC FP_CONTRACT`, `#pragma
    /// clang fp`, `#pragma float_control`, ...; clang's
    /// `annot_pragma_fp*` tokens, spec/parse.md §2.3), applied at the file
    /// scope or compound-statement start at `before`.
    FpPragma {
        /// The token the pragma precedes (filled in when it is read).
        before: Loc,
        /// The pragma.
        pragma: FpPragma,
    },
}

impl Event {
    /// Whether this event behaves as a parser annotation token in clang
    /// (deferred with buffered tokens in complete-class contexts and
    /// replayed when those tokens are parsed), rather than taking effect
    /// eagerly when lexed/preprocessed.
    ///
    /// Matches Clang 19/22: `#pragma clang section`, `#pragma clang optimize`,
    /// `#pragma comment(lib, ...)`, and `#pragma unused` syntax warnings
    /// execute eagerly at lex/capture time without emitting a parser
    /// annotation token; module events are also non-deferred. Every other
    /// parser pragma (`pack`, `options align`/`align`, `ms_struct`,
    /// `GCC visibility`, `weak`, `redefine_extname`, `clang attribute`,
    /// `unused(...)`, loop hints, and FP pragmas) travels with the buffered
    /// token stream as an annotation token.
    pub(crate) fn is_deferred(&self) -> bool {
        !matches!(
            self,
            Event::PragmaClangSection(_)
                | Event::PragmaClangOptimize { .. }
                | Event::PragmaCommentLib(_)
                | Event::PragmaUnusedDiag { .. }
                | Event::ModuleDirective(_)
                | Event::UnitBegin { .. }
                | Event::UnitEnd { .. }
        )
    }

    /// Identifiers in pragma payloads that can enter name lookup without
    /// appearing in the ordinary token stream.
    fn append_pragma_identifiers(&self, out: &mut Vec<(Symbol, Loc)>) {
        let mut append = |tokens: &[Token]| {
            out.extend(tokens.iter().filter_map(|t| match t.kind {
                TokKind::Identifier(symbol) => Some((symbol, t.span.lo)),
                _ => None,
            }));
        };
        match self {
            Event::PragmaAttribute(p) => append(&p.tokens),
            Event::LoopHints { hints, .. } => {
                for hint in hints {
                    append(hint.value.as_deref().unwrap_or_default());
                }
            }
            Event::PragmaUnused { idents, .. } => out.extend_from_slice(idents),
            Event::PragmaWeak { name, loc, target } => {
                out.push((*name, *loc));
                out.extend(*target);
            }
            Event::RedefineExtname { old, new } => out.extend([*old, *new]),
            // Fixed options, a numeric pack alignment, and string payloads
            // do not enter name lookup.
            Event::PragmaPack { .. }
            | Event::PragmaOptionsAlign { .. }
            | Event::PragmaMsStruct { .. }
            | Event::Visibility { .. }
            | Event::EndPchPrefix
            | Event::PragmaClangSection(_)
            | Event::PragmaClangOptimize { .. }
            | Event::PragmaCommentLib(_)
            | Event::PragmaUnusedDiag { .. }
            | Event::ModuleDirective(_)
            | Event::UnitBegin { .. }
            | Event::UnitEnd { .. }
            | Event::FpPragma { .. } => {}
        }
    }
}

/// A floating-point pragma ([`Event::FpPragma`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FpPragma {
    /// Where clang reports it: the pragma-name token (`FENV_ROUND`: the
    /// end of the pragma).
    pub loc: Loc,
    /// Its name in the placement errors (`fp_contract`, `clang fp`,
    /// `float_control`, `STDC FENV_ACCESS`, ...).
    pub what: &'static str,
    /// What it does, in order (`#pragma clang fp` takes several options).
    pub actions: Vec<FpAction>,
}

/// One effect of a floating-point pragma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpAction {
    /// `STDC FP_CONTRACT` / `clang fp contract` (`None`: `DEFAULT`).
    Contract(Option<kiln_ast::fp::FpContract>),
    /// `clang fp reassociate(on|off)`.
    Reassociate(bool),
    /// `clang fp reciprocal(on|off)`.
    Reciprocal(bool),
    /// `clang fp exceptions(ignore|maytrap|strict)`.
    Exceptions(&'static str),
    /// `clang fp eval_method(source|double|extended)`.
    EvalMethod(&'static str),
    /// `STDC FENV_ACCESS` (`DEFAULT` is `OFF`).
    FenvAccess(bool),
    /// `STDC FENV_ROUND` and its mode.
    FenvRound(&'static str),
    /// `STDC CX_LIMITED_RANGE` (`None`: `DEFAULT`).
    CxLimitedRange(Option<bool>),
    /// `float_control(precise|except, on|off [, push])`.
    FloatControl {
        /// `precise` (else `except`).
        precise: bool,
        /// `on`.
        on: bool,
        /// `, push`: the state is pushed first.
        push: bool,
    },
    /// `float_control(push)`.
    FloatControlPush,
    /// `float_control(pop)`.
    FloatControlPop,
}

/// One hint of a loop-hint pragma (clang's `PragmaLoopHintInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopHintInfo {
    /// The `#` of the directive or the `_Pragma` token.
    pub start: Loc,
    /// The pragma name: `unroll`, `nounroll`, `unroll_and_jam`,
    /// `nounroll_and_jam` (also for `GCC unroll` / `GCC nounroll`), or
    /// `loop` for `#pragma clang loop`.
    pub name: &'static str,
    /// The pragma-name token.
    pub name_loc: Loc,
    /// The `#pragma clang loop` option and its location.
    pub option: Option<(&'static str, Loc)>,
    /// The value tokens: `None` for a valueless `#pragma unroll`,
    /// `Some(empty)` for an empty `(...)`.
    pub value: Option<Vec<Token>>,
    /// Where the value ends (clang's `eof` terminator): the token after
    /// the value or its `)`.
    pub value_end: Loc,
}

/// A `#pragma clang attribute` (clang's `PragmaAttributeInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttrPragma {
    /// The `attribute` token (clang's pragma location).
    pub loc: Loc,
    /// The namespace of `NS.push` / `NS.pop`.
    pub namespace: Option<Symbol>,
    /// What the pragma does.
    pub action: AttrPragmaAction,
    /// The tokens between the parentheses of `push (...)` or `(...)`
    /// (empty for an empty `push` and for `pop`).
    pub tokens: Vec<Token>,
    /// Where the attribute tokens end (the closing `)`).
    pub end: Loc,
}

/// [`AttrPragma::action`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrPragmaAction {
    /// `push`, with or without an attribute.
    Push,
    /// `pop`.
    Pop,
    /// `(attribute, apply_to = ...)` after an empty `push`.
    Attribute,
}

/// How many consumed tokens the window keeps behind the parser's position
/// (the parser reads at most one token back: `prev_end`, the string of a
/// linkage specification).
pub const KEEP_BEHIND: usize = 8;

/// Consumed tokens accumulate up to this many before the window drops
/// them (in one `drain`, so the cost is amortized).
const RELEASE_BATCH: usize = 256;

/// Pre-interned namespace token rewrites for one [`TokenSource`]
/// ([`crate::ParseOptions::ns_token_rewrites`], spec/parse.md §2.7).
struct CompiledRewrites {
    actions: FxHashMap<Loc, CompiledAction>,
    kw_inline: Symbol,
    kw_namespace: Symbol,
}

enum CompiledAction {
    /// Replace an identifier with one symbol in place.
    Swap(Symbol),
    /// Replace an identifier with `s0 :: ... :: sk` (or `... :: inline sk`).
    Path { symbols: Box<[Symbol]>, inline_last: bool },
    /// Drop the token from the parser's stream.
    Drop,
    /// Prepend `namespace w0 :: ... {` before the token.
    WrapOpen(Box<[Symbol]>),
    /// Append `}` after the token.
    WrapClose,
}

enum RewriteOutcome {
    Untouched(Token),
    Pushed,
    Dropped,
}

/// The parser's view of the preprocessed token stream.
pub struct TokenSource<'a, 'sm> {
    pp: Preprocessor<'sm, 'a>,
    diags: &'a DiagEngine<'sm>,
    /// Tokens `base..base + toks.len()`.
    toks: Vec<Token>,
    base: usize,
    /// The index of the `Eof` token, once read.
    eof: Option<usize>,
    /// Pending events, by the index of the token they precede.
    events: VecDeque<(usize, Event)>,
    /// The alternative-token spellings' symbols and their punctuators.
    alternatives: Vec<(Symbol, Punct)>,
    /// Never drop consumed tokens ([`crate::ParseOptions::keep_tokens`]).
    keep_all: bool,
    /// The delivered tokens' rows ([`crate::ParseOptions::token_table`]);
    /// `None` when the option is off.
    rows: Option<Vec<TokenRow>>,
    pragma_identifiers: Vec<(Symbol, Loc)>,
    /// In-place namespace token rewrites
    /// ([`crate::ParseOptions::ns_token_rewrites`]); `None` when off.
    ns_rewrites: Option<Box<CompiledRewrites>>,
    /// Sorted byte offsets inside `<built-in>` right after each `#include`
    /// ending a replayed PCH prefix in a single or chained PCH (WP-4099);
    /// each offset is popped once [`Event::EndPchPrefix`] has been queued
    /// for it.
    pch_replay_end_offsets: VecDeque<u32>,
    /// THROWAWAY (WP-5893): prefix hashes, parallel to `toks` when on.
    sums: Vec<u64>,
    sum: u64,
    pub(crate) sums_on: bool,
    /// THROWAWAY: every identifier token so far; its length before each token.
    pub(crate) ids: Vec<Symbol>,
    idpos: Vec<u32>,
    ids_on: bool,
    /// THROWAWAY: tokens from here on are kept (the declaration being parsed).
    pub(crate) hold: usize,
}

pub(crate) const MULT: u64 = 0xff51_afd7_ed55_8ccd;
pub(crate) fn digest(a: u64, b: u64, n: u32) -> u64 {
    b.wrapping_sub(a.wrapping_mul(MULT.wrapping_pow(n)))
}
/// THROWAWAY: 1 digest, 2 purview and linkage, 4 bindings, 128 counts.
pub(crate) fn mode() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| std::env::var("KILN_P").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

impl std::fmt::Debug for TokenSource<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSource")
            .field("base", &self.base)
            .field("window", &self.toks.len())
            .field("eof", &self.eof)
            .finish_non_exhaustive()
    }
}

impl<'a, 'sm> TokenSource<'a, 'sm> {
    /// A source reading `pp` (whose main file is entered), whose
    /// diagnostics go to `diags`.
    pub fn new(pp: Preprocessor<'sm, 'a>, diags: &'a DiagEngine<'sm>) -> Self {
        let interner = pp.interner();
        // C has no alternative tokens: `and` is an identifier
        // (`<iso646.h>` defines it as a macro; [C17 7.9]).
        let alternatives = if pp.lex_options().c.is_some() {
            Vec::new()
        } else {
            ALTERNATIVE_TOKENS.iter().map(|&(s, p)| (interner.intern(s), p)).collect()
        };
        let pch_replay_end_offsets = pp.options().pch_replay_end_offsets.iter().copied().collect();
        TokenSource {
            sums: Vec::new(),
            sum: 0,
            sums_on: mode() & 1 != 0,
            ids: Vec::new(),
            idpos: Vec::new(),
            ids_on: mode() & 1024 != 0 && mode() & 4096 == 0,
            hold: usize::MAX,
            pp,
            diags,
            toks: Vec::with_capacity(RELEASE_BATCH + 64),
            base: 0,
            eof: None,
            events: VecDeque::new(),
            alternatives,
            keep_all: false,
            rows: None,
            pragma_identifiers: Vec::new(),
            ns_rewrites: None,
            pch_replay_end_offsets,
        }
    }

    /// A single C++ fragment lexed without a macro table or directives.
    pub(crate) fn from_fragment(
        pp: Preprocessor<'sm, 'a>,
        diags: &'a DiagEngine<'sm>,
        file: FileId,
    ) -> Option<Self> {
        let mut src = Self::new(pp, diags);
        let sm = diags.sm();
        let mut lexer =
            kiln_lex::Lexer::new(sm, src.pp.interner(), file, sm.loc(file, 0), src.lex_options());
        loop {
            let mut token = lexer.next();
            if !lexer.diagnostics().is_empty() {
                return None;
            }
            match token.kind {
                TokKind::Eof => {
                    src.eof = Some(src.toks.len());
                    src.toks.push(token);
                    return Some(src);
                }
                TokKind::Comment => continue,
                TokKind::Punct(Punct::Hash | Punct::HashHash) | TokKind::Unknown => return None,
                TokKind::Identifier(symbol) => {
                    if let Some(&(_, punct)) = src.alternatives.iter().find(|(s, _)| *s == symbol) {
                        token.kind = TokKind::Punct(punct);
                    }
                }
                _ => {}
            }
            src.toks.push(token);
        }
    }

    /// Whether a fully lexed fragment can contain a source declaration.
    pub(crate) fn fragment_may_declare(&self) -> bool {
        self.toks.iter().any(|token| match token.kind {
            TokKind::Punct(Punct::LBrace | Punct::Semi) => true,
            TokKind::Identifier(symbol) => {
                matches!(self.pp.interner().as_str(symbol), "class" | "struct" | "union" | "enum")
            }
            _ => false,
        })
    }

    /// Records a row for every token delivered from now on
    /// ([`crate::ParseOptions::token_table`], spec/parse.md §2.6).
    pub fn record_tokens(&mut self, on: bool) {
        self.rows = on.then(Vec::new);
    }

    /// The rows recorded so far ([`Self::record_tokens`]), taken.
    pub fn take_token_rows(&mut self) -> Option<Vec<TokenRow>> {
        self.rows.take()
    }

    pub(crate) fn take_pragma_identifiers(&mut self) -> Box<[(Symbol, Loc)]> {
        std::mem::take(&mut self.pragma_identifiers).into_boxed_slice()
    }

    /// Keeps every token (the whole-file buffer the parser used before
    /// WP-055), for measurements.
    pub fn keep_all(&mut self, keep: bool) {
        self.keep_all = keep;
    }

    /// Installs in-place namespace token rewrites
    /// ([`crate::ParseOptions::ns_token_rewrites`], spec/parse.md §2.7).
    /// Spellings are interned once into this source's interner; an empty
    /// rewrite set leaves the hot path disabled.
    pub fn set_ns_token_rewrites(&mut self, rewrites: &NsTokenRewrites) {
        if rewrites.is_empty() {
            self.ns_rewrites = None;
            return;
        }
        let interner = self.pp.interner();
        let kw_inline = interner.intern("inline");
        let kw_namespace = interner.intern("namespace");
        let mut actions = FxHashMap::with_capacity_and_hasher(
            rewrites.len(),
            std::hash::BuildHasherDefault::default(),
        );
        for (loc, action) in rewrites.iter() {
            let compiled = match action {
                NsTokenAction::Replace { symbols, inline_last } => {
                    if symbols.len() == 1 && !inline_last {
                        CompiledAction::Swap(interner.intern(&symbols[0]))
                    } else {
                        let syms: Box<[Symbol]> =
                            symbols.iter().map(|s| interner.intern(s)).collect();
                        CompiledAction::Path { symbols: syms, inline_last: *inline_last }
                    }
                }
                NsTokenAction::Drop => CompiledAction::Drop,
                NsTokenAction::WrapOpen { wrappers } => {
                    let syms: Box<[Symbol]> = wrappers.iter().map(|s| interner.intern(s)).collect();
                    CompiledAction::WrapOpen(syms)
                }
                NsTokenAction::WrapClose => CompiledAction::WrapClose,
            };
            actions.insert(loc, compiled);
        }
        self.ns_rewrites = Some(Box::new(CompiledRewrites { actions, kw_inline, kw_namespace }));
    }

    /// The lexer options of the stream (for spellings).
    pub fn lex_options(&self) -> LexOptions {
        *self.pp.lex_options()
    }

    /// Whether module directives are recognised (spec/modules.md §2).
    pub fn module_lines(&self) -> bool {
        self.pp.module_lines()
    }

    /// The source manager.
    pub fn source_manager(&self) -> &'sm kiln_source::SourceManager {
        self.pp.source_manager()
    }

    /// The preprocessor (for its macro table and callbacks after parsing).
    pub fn preprocessor(&mut self) -> &mut Preprocessor<'sm, 'a> {
        &mut self.pp
    }

    /// The number of tokens the preprocessor has delivered so far, the
    /// `Eof` token not counted: once `Eof` is read (at the end of the
    /// input, or pushed after a fatal error), the tokens before it.
    /// Deterministic for a given input and options.
    pub fn token_count(&self) -> u64 {
        let n = self.eof.unwrap_or(self.base + self.toks.len());
        u64::try_from(n).unwrap_or(u64::MAX)
    }

    /// Returns the preprocessor.
    pub fn into_preprocessor(self) -> Preprocessor<'sm, 'a> {
        self.pp
    }

    /// The token at absolute index `i` (`Eof` past the end). An index
    /// already released reads as the oldest token kept.
    #[inline]
    pub fn get(&mut self, i: usize) -> Token {
        // The window holds it (the lookahead's usual case; the `Eof`
        // token, when read, is the window's last).
        if let Some(&t) = self.toks.get(i.wrapping_sub(self.base)) {
            return t;
        }
        self.get_slow(i)
    }

    /// [`TokenSource::get`] past the window: reads on, or the oldest
    /// token kept.
    #[inline(never)]
    fn get_slow(&mut self, i: usize) -> Token {
        if let Some(e) = self.eof
            && i >= e
        {
            return self.toks[self.toks.len() - 1];
        }
        while i >= self.base + self.toks.len() {
            self.read();
            if let Some(e) = self.eof
                && i >= e
            {
                return self.toks[self.toks.len() - 1];
            }
        }
        // `i < base` only if the parser looks further back than
        // [`KEEP_BEHIND`], which it never does.
        debug_assert!(i >= self.base, "token {i} was released");
        self.toks[i.saturating_sub(self.base)]
    }

    /// Drops the tokens before `pos - KEEP_BEHIND` (the parser is at
    /// `pos` and never rewinds).
    pub fn release(&mut self, pos: usize) {
        if self.keep_all {
            return;
        }
        let keep_from = pos.saturating_sub(KEEP_BEHIND).min(self.hold);
        let n = keep_from.saturating_sub(self.base);
        if n >= RELEASE_BATCH && n < self.toks.len() {
            self.toks.drain(..n);
            if self.sums_on {
                self.sums.drain(..n);
            }
            if self.ids_on {
                self.idpos.drain(..n);
            }
            self.base += n;
        }
    }

    /// The next pending event if it precedes token `pos` or an earlier one.
    pub fn take_event(&mut self, pos: usize) -> Option<Event> {
        self.take_event_at(pos).map(|(_, e)| e)
    }

    /// The next pending `(token_index, event)` if it precedes token `pos` or
    /// an earlier one.
    pub(crate) fn take_event_at(&mut self, pos: usize) -> Option<(usize, Event)> {
        match self.events.front() {
            Some((at, _)) if *at <= pos => self.events.pop_front(),
            _ => None,
        }
    }

    /// Puts a deferred `(token_index, event)` back at the front of the queue.
    pub(crate) fn push_front_event(&mut self, at: usize, e: Event) {
        self.events.push_front((at, e));
    }

    /// True if an event precedes token `pos` or an earlier one.
    pub fn has_event(&self, pos: usize) -> bool {
        self.events.front().is_some_and(|(at, _)| *at <= pos)
    }

    /// Reads one token from the preprocessor into the window.
    fn read(&mut self) {
        let next = self.base + self.toks.len();
        loop {
            if self.diags.has_fatal() {
                // The preprocessor has not delivered `Eof` yet: the rest
                // of the input is never preprocessed (WP-5422).
                self.pp.note_stopped_early();
                self.push_eof();
                return;
            }
            match self.pp.next_item() {
                PpItem::Token(mut t) => {
                    if let TokKind::Identifier(s) = t.kind
                        && let Some(&(_, p)) = self.alternatives.iter().find(|(a, _)| *a == s)
                    {
                        t.kind = TokKind::Punct(p);
                    }
                    if t.kind == TokKind::Eof {
                        self.eof = Some(next);
                    } else if self.ns_rewrites.is_some() {
                        match self.apply_ns_rewrite(t, next) {
                            RewriteOutcome::Untouched(orig) => t = orig,
                            RewriteOutcome::Pushed => return,
                            RewriteOutcome::Dropped => continue,
                        }
                    }
                    self.stamp_events(next, t.span.lo);
                    self.push_delivered(t);
                    return;
                }
                PpItem::Marker(m) => self.marker(m, next),
            }
        }
    }

    #[inline]
    fn stamp_events(&mut self, next: usize, lo: Loc) {
        // A loop hint applies to the statement this token starts, an FP
        // pragma at it.
        for (at, e) in self.events.iter_mut().rev() {
            if *at != next {
                break;
            }
            if let Event::LoopHints { before, .. }
            | Event::FpPragma { before, .. }
            | Event::PragmaUnused { before, .. }
            | Event::PragmaUnusedDiag { before, .. } = e
                && *before == Loc::INVALID
            {
                *before = lo;
            }
        }
    }

    #[inline]
    fn push_delivered(&mut self, t: Token) {
        // The token table: one branch per token when off.
        if let Some(rows) = &mut self.rows
            && t.kind != TokKind::Eof
        {
            rows.push(TokenRow::of(&t));
        }
        if self.sums_on {
            self.push_sum(&t);
        }
        if self.ids_on {
            self.push_id(&t);
        }
        self.toks.push(t);
    }

    fn push_id(&mut self, t: &Token) {
        self.idpos.push(self.ids.len() as u32);
        if let TokKind::Identifier(s) = t.kind {
            self.ids.push(s);
        }
    }

    /// The number of identifiers before token `i`.
    pub(crate) fn ids_at(&mut self, i: usize) -> u32 {
        if !self.ids_on {
            return 0;
        }
        let _ = self.get(i);
        self.idpos.get(i.wrapping_sub(self.base)).copied().unwrap_or(self.ids.len() as u32)
    }

    /// THROWAWAY: the hash of the kept tokens `a..b`; `None`: not kept.
    pub(crate) fn hash_of(&self, a: usize, b: usize) -> Option<u64> {
        let v = self.toks.get(a.checked_sub(self.base)?..b.checked_sub(self.base)?)?;
        Some(v.iter().fold(0u64, |h, t| {
            let v = self.value_of(t);
            h.wrapping_mul(MULT).wrapping_add(v.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (v >> 7))
        }))
    }

    /// THROWAWAY: appends the identifiers of the kept tokens `a..b`; false: not kept.
    pub(crate) fn idents_of(&self, a: usize, b: usize, out: &mut Vec<Symbol>) -> bool {
        let (Some(a), Some(b)) = (a.checked_sub(self.base), b.checked_sub(self.base)) else { return false };
        let Some(v) = self.toks.get(a..b) else { return false };
        out.extend(v.iter().filter_map(|t| if let TokKind::Identifier(s) = t.kind { Some(s) } else { None }));
        true
    }

    fn push_sum(&mut self, t: &Token) {
        let v = self.value_of(t);
        self.sums.push(self.sum);
        self.sum = self.sum.wrapping_mul(MULT).wrapping_add(v.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (v >> 7));
    }

    fn value_of(&self, t: &Token) -> u64 {
        match t.kind {
            TokKind::Identifier(s) => 0x1_0000_0000 | u64::from(s.index() as u32),
            TokKind::Punct(p) => 0x2_0000_0000 | p as u64,
            _ => {
                use std::hash::{Hash, Hasher};
                let mut h = kiln_source::fx::FxHasher::default();
                std::mem::discriminant(&t.kind).hash(&mut h);
                self.pp.source_manager().span_text(t.span).unwrap_or("").hash(&mut h);
                h.finish()
            }
        }
    }

    /// The hash of the tokens before `i`.
    pub(crate) fn sum_at(&mut self, i: usize) -> u64 {
        let _ = self.get(i);
        self.sums.get(i.wrapping_sub(self.base)).copied().unwrap_or(self.sum)
    }

    /// Cold path for [`crate::ParseOptions::ns_token_rewrites`] (spec/parse.md
    /// §2.7): swaps or splices tokens while preserving `t.span`.
    #[cold]
    #[inline(never)]
    fn apply_ns_rewrite(&mut self, mut t: Token, next: usize) -> RewriteOutcome {
        let Some(rewrites) = self.ns_rewrites.as_deref() else {
            return RewriteOutcome::Untouched(t);
        };
        let Some(action) = rewrites.actions.get(&t.span.lo) else {
            return RewriteOutcome::Untouched(t);
        };
        match action {
            CompiledAction::Swap(sym) => {
                t.kind = TokKind::Identifier(*sym);
                self.stamp_events(next, t.span.lo);
                self.push_delivered(t);
                RewriteOutcome::Pushed
            }
            CompiledAction::Drop => RewriteOutcome::Dropped,
            CompiledAction::Path { symbols, inline_last } => {
                let syms = symbols.clone();
                let inline_last = *inline_last;
                let kw_inline = rewrites.kw_inline;
                let span = t.span;
                let first_flags = t.flags;
                self.stamp_events(next, span.lo);
                for (i, &sym) in syms.iter().enumerate() {
                    if i > 0 {
                        self.push_delivered(Token {
                            kind: TokKind::Punct(Punct::ColonColon),
                            span,
                            flags: TokFlags::empty(),
                        });
                        if inline_last && i + 1 == syms.len() {
                            self.push_delivered(Token {
                                kind: TokKind::Identifier(kw_inline),
                                span,
                                flags: TokFlags::empty(),
                            });
                        }
                    }
                    self.push_delivered(Token {
                        kind: TokKind::Identifier(sym),
                        span,
                        flags: if i == 0 { first_flags } else { TokFlags::empty() },
                    });
                }
                RewriteOutcome::Pushed
            }
            CompiledAction::WrapOpen(wrappers) => {
                let wrappers = wrappers.clone();
                let kw_namespace = rewrites.kw_namespace;
                let span = t.span;
                let first_flags = t.flags;
                self.stamp_events(next, span.lo);
                self.push_delivered(Token {
                    kind: TokKind::Identifier(kw_namespace),
                    span,
                    flags: first_flags,
                });
                for (i, &sym) in wrappers.iter().enumerate() {
                    if i > 0 {
                        self.push_delivered(Token {
                            kind: TokKind::Punct(Punct::ColonColon),
                            span,
                            flags: TokFlags::empty(),
                        });
                    }
                    self.push_delivered(Token {
                        kind: TokKind::Identifier(sym),
                        span,
                        flags: TokFlags::empty(),
                    });
                }
                self.push_delivered(Token {
                    kind: TokKind::Punct(Punct::LBrace),
                    span,
                    flags: TokFlags::empty(),
                });
                t.flags = TokFlags::empty();
                self.push_delivered(t);
                RewriteOutcome::Pushed
            }
            CompiledAction::WrapClose => {
                let span = t.span;
                self.stamp_events(next, span.lo);
                self.push_delivered(t);
                self.push_delivered(Token {
                    kind: TokKind::Punct(Punct::RBrace),
                    span,
                    flags: TokFlags::empty(),
                });
                RewriteOutcome::Pushed
            }
        }
    }

    fn marker(&mut self, m: Marker, next: usize) {
        match m {
            Marker::Pragma { span, start, eod, tokens, .. } => {
                let cx = PragmaCx {
                    diags: self.diags,
                    interner: self.pp.interner(),
                    sm: self.pp.source_manager(),
                    lex_opts: self.pp.lex_options(),
                };
                if let Some(e) = classify(&cx, span, start, eod, &tokens) {
                    if self.rows.is_some() {
                        e.append_pragma_identifiers(&mut self.pragma_identifiers);
                    }
                    self.events.push_back((next, e));
                }
            }
            Marker::Module { directive: Some(d), .. } => {
                self.events.push_back((next, Event::ModuleDirective(d)));
            }
            Marker::UnitBegin { key, header, span, carried, image } => {
                let e = Event::UnitBegin { key, header, span, carried, image };
                self.events.push_back((next, e));
            }
            Marker::UnitEnd { key, image } => {
                self.events.push_back((next, Event::UnitEnd { key, image }));
            }
            Marker::FileChange(fc) => {
                if !self.pch_replay_end_offsets.is_empty()
                    && let Some(predef) = self.pp.predefines_file()
                {
                    let sm = self.pp.source_manager();
                    let at_or_past = |loc: Loc, end_off: u32| {
                        sm.offset_of(loc).is_some_and(|(f, off)| f == predef && off >= end_off)
                    };
                    let mut fired = false;
                    while let Some(&end_off) = self.pch_replay_end_offsets.front() {
                        let crossed = match fc {
                            kiln_pp::FileChange::Exit { file, exited, resume, .. } => {
                                exited == predef || (file == predef && at_or_past(resume, end_off))
                            }
                            kiln_pp::FileChange::Enter { from: Some(from), .. } => {
                                at_or_past(from, end_off)
                            }
                            kiln_pp::FileChange::Rename { file, at, .. } => {
                                file == predef && at_or_past(at, end_off)
                            }
                            kiln_pp::FileChange::Enter { from: None, .. }
                            | kiln_pp::FileChange::SystemHeader { .. } => false,
                        };
                        if !crossed {
                            break;
                        }
                        self.pch_replay_end_offsets.pop_front();
                        fired = true;
                    }
                    if fired {
                        self.events.push_back((next, Event::EndPchPrefix));
                    }
                }
            }
            // Already reported by the preprocessor, or no effect on
            // phase 7 (the `#embed` bytes are ordinary literals). A module
            // directive left as text: only a preprocessing-only run
            // (`ModuleOptions::text`) queues one, and it has no parser;
            // before C++20 none is recognised (spec/modules.md §2).
            Marker::Module { directive: None, .. }
            | Marker::PragmaMessage { .. }
            | Marker::Ident { .. }
            | Marker::Embed { .. }
            | Marker::Define { .. }
            | Marker::Undef { .. }
            | Marker::Include { .. } => {}
        }
    }

    /// Ends the stream (after a fatal error).
    fn push_eof(&mut self) {
        let next = self.base + self.toks.len();
        let span = self.toks.last().map_or(Span::INVALID, |t| Span::new(t.span.hi, t.span.hi));
        let mut t = self.toks.last().copied().unwrap_or_else(|| self.pp.next());
        t.kind = TokKind::Eof;
        t.span = span;
        if self.sums_on {
            self.push_sum(&t);
        }
        if self.ids_on {
            self.push_id(&t);
        }
        self.toks.push(t);
        self.eof = Some(next);
    }
}
