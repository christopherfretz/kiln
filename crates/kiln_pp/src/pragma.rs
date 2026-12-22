//! `#pragma` ([cpp.pragma]) and `_Pragma` ([cpp.pragma.op]): the pragmas
//! the core executes itself (clang's builtin pragma handlers), and the
//! pass-through of everything else as [`Marker::Pragma`].
//!
//! Both forms read the pragma's tokens through [`Preprocessor::lex`] /
//! [`Preprocessor::lex_unexpanded`] up to an `Eod`: a `#pragma` from the
//! directive line, a `_Pragma` from a token stream lexed out of the
//! destringized literal (one scratch buffer per distinct string, spelled
//! in an expansion of the `_Pragma ( ... )` range, like clang's pragma
//! lexer).

use kiln_diag::{Diag, DiagId, Severity};
use kiln_lex::{Encoding, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_source::{ExpansionKind, Loc, Span};

use crate::callbacks::{FileChange, PragmaInfo, PragmaIntroducer, PragmaMessageKind};
use crate::preprocessor::{Frame, Marker, Preprocessor};
use crate::record::StackKind;
use crate::tok::PpTok;

/// True for a token clang calls `tok::string_literal` (an ordinary,
/// non-raw string literal).
fn is_plain_string(t: &PpTok) -> bool {
    t.kind() == TokKind::StringLit(Encoding::Ordinary)
}

/// Any string literal (clang `tok::isStringLiteral`).
fn is_any_string(t: &PpTok) -> bool {
    matches!(t.kind(), TokKind::StringLit(_) | TokKind::RawStringLit(_))
}

/// Destringizes the spelling of a string literal ([cpp.pragma.op]/1;
/// clang `prepare_PragmaString`): drops the encoding prefix and the
/// quotes (and a raw string's delimiters), replaces `\\` and `\"` by the
/// character they escape, and puts a space in front (so the first token
/// has leading whitespace). The trailing newline is added by the scratch
/// buffer.
pub(crate) fn destringize(sp: &str) -> String {
    let mut s = sp;
    if let Some(r) = s.strip_prefix("u8") {
        s = r;
    } else if s.starts_with(['L', 'U', 'u']) {
        s = &s[1..];
    }
    let mut out = String::with_capacity(s.len());
    out.push(' ');
    if let Some(r) = s.strip_prefix('R') {
        // R"delim( ... )delim"
        let body = r.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(r);
        let open = body.find('(').unwrap_or(0);
        let delim = &body[..open];
        let inner = body.get(open + 1..body.len().saturating_sub(delim.len() + 1)).unwrap_or("");
        out.push_str(inner);
        return out;
    }
    let inner = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(s);
    let mut it = inner.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\'
            && let Some(&n) = it.peek()
            && (n == '\\' || n == '"')
        {
            out.push(n);
            it.next();
            continue;
        }
        out.push(c);
    }
    out
}

impl Preprocessor<'_, '_> {
    /// `_Pragma ( string-literal )` (clang `Handle_Pragma`); `t` is the
    /// `_Pragma` token. Returns the token to produce in its place: on a
    /// syntax error the token after the operand (already lexed with
    /// expansion, as clang does), during argument pre-expansion the
    /// `_Pragma` itself (the pragma is executed when the argument is
    /// rescanned, [cpp.pragma.op] as clang reads it), else `None` (the
    /// pragma ran; lexing continues after the `)`).
    /// `rec` is the preprocessing record's pending entry for this builtin
    /// (entered here when the pragma runs).
    #[allow(clippy::too_many_lines)]
    pub(crate) fn handle_pragma_op(
        &mut self,
        t: PpTok,
        rec: Option<(crate::preprocessor::Def, u32)>,
    ) -> Option<PpTok> {
        let at = t.tok.span;
        let seq0 = self.shadow_seq();
        let lp = self.lex();
        if !lp.is_punct(Punct::LParen) {
            self.emit(Diag::new(DiagId::pp_pragma_operator_malformed, at));
            return Some(lp);
        }
        let s = self.lex();
        if !is_any_string(&s) {
            self.emit(Diag::new(DiagId::pp_pragma_operator_malformed, at));
            let mut cur = s;
            if !cur.is_punct(Punct::RParen) && !cur.is_eod_or_eof() {
                cur = self.lex();
            }
            while !cur.is_punct(Punct::RParen)
                && !cur.has(TokFlags::START_OF_LINE)
                && !cur.is_eod_or_eof()
            {
                cur = self.lex();
            }
            if cur.is_punct(Punct::RParen) {
                cur = self.lex();
            }
            return Some(cur);
        }
        if s.has(TokFlags::UD_SUFFIX) {
            self.emit(Diag::new(DiagId::pp_string_udl, s.tok.span));
            let mut cur = self.lex();
            if cur.is_punct(Punct::RParen) {
                cur = self.lex();
            }
            return Some(cur);
        }
        let rp = self.lex();
        if !rp.is_punct(Punct::RParen) {
            self.emit(Diag::new(DiagId::pp_pragma_operator_malformed, at));
            return Some(rp);
        }
        if self.arg_preexpand > 0 {
            let mut v = self.take_buf();
            v.extend([lp, s, rp]);
            self.push_stream(v, true);
            return Some(t);
        }
        if self.is_position_literal(s.tok.span.lo) {
            self.macro_history_position_use(Span::new(at.lo, rp.tok.span.hi));
        }
        self.rec_volatile(at.lo, true);
        let text = destringize(&self.spelling(&s.tok));
        self.record_observed_pragma_op(at, rp.tok.span, &text);
        let old = self.rec_cur;
        let mut exp = u32::MAX;
        if let Some((def, parent)) = rec {
            let div = self.shadow_builtin(crate::Builtin::Pragma, seq0);
            exp = self.rec_builtin_expansion(&def, at.lo, rp.tok.span.lo, parent, div);
            if let Some(r) = self.record.as_deref_mut() {
                r.fate_puncts(exp, [lp.tok.span.lo, rp.tok.span.lo].into_iter());
                r.fate_pragma_op(exp, s.tok.span.lo);
            }
            self.rec_cur = exp;
        }
        let toks = self.lex_pragma_string(&text, Span::new(at.lo, rp.tok.span.hi), at);
        self.rec_cur = old;
        let old_pragma = std::mem::replace(&mut self.rec_pragma, exp);
        self.push_stream(toks, false);
        let depth = self.frames.len();
        let saved = (
            self.in_directive,
            self.dir_eod.take(),
            self.dir_pragma_disp,
            self.dir_unused_text,
            self.dir_check_trailing,
        );
        self.in_directive = true;
        self.dir_pragma_disp = crate::record::PragmaDisposition::None;
        self.dir_unused_text = false;
        self.dir_check_trailing = false;
        self.note_directive_site(at.lo);
        self.do_pragma(PragmaIntroducer::Operator, at, at.lo);
        self.rec_pragma = old_pragma;
        loop {
            let rem = self.lex_unexpanded();
            if rem.is_eod_or_eof() {
                break;
            }
            if self.dir_check_trailing && rem.kind() != TokKind::Comment {
                self.dir_unused_text = true;
            }
        }
        if exp != u32::MAX
            && let Some(r) = self.record.as_deref_mut()
        {
            r.fate_pragma_op_info(exp, self.dir_pragma_disp, self.dir_unused_text);
        }
        // Everything above the (exhausted) pragma stream was popped on
        // the way to its `Eod`; drop the stream without propagating its
        // flags to the next token.
        while self.frames.len() > depth {
            self.pop_macro();
        }
        if self.frames.len() == depth
            && let Some(Frame::Macro(m)) = self.frames.pop()
        {
            let rec_scratch = m.rec_scratch;
            self.give_buf(m.toks);
            if rec_scratch {
                self.rec_scratch_leave();
            }
        }
        (
            self.in_directive,
            self.dir_eod,
            self.dir_pragma_disp,
            self.dir_unused_text,
            self.dir_check_trailing,
        ) = saved;
        // clang's pragma buffer ends with a newline, so its end-of-file
        // token is at the start of a line and the next token inherits that
        // (`PropagateLineStartLeadingSpaceInfo`); it shows in `-E` output
        // only for the first line of a file (`IsFirstInFile`).
        self.propagate(true, false);
        None
    }

    /// Lexes `text` (destringized pragma text) as a directive line in a
    /// scratch buffer expanded at `exp` (clang `Create_PragmaLexer`): the
    /// tokens followed by an `Eod`.
    fn lex_pragma_string(&mut self, text: &str, exp: Span, name: Span) -> Vec<PpTok> {
        let mut out = self.take_buf();
        let len = u32::try_from(text.len() + 1).unwrap_or(u32::MAX);
        let eod = Token { kind: TokKind::Eod, span: exp, flags: TokFlags::empty() };
        let Some((file, loc)) = self.scratch_loc(text) else {
            out.push(PpTok::new(eod));
            return out;
        };
        let base = self.add_exp(loc, len, exp, ExpansionKind::Macro { name });
        self.rec_entry(base, loc, crate::record::EntryKind::PragmaText, self.rec_cur);
        let mut lx = Lexer::new_in_range(self.sm, self.interner, file, 0..len, base, self.lex_opts);
        lx.set_in_directive(true);
        lx.set_keep_comments(false);
        loop {
            let mut t = lx.next();
            for d in lx.take_diagnostics() {
                if let Some(diag) = crate::diag_map::lex_diag(self.sm, &d, &self.lex_opts) {
                    self.emit(diag);
                }
            }
            if t.kind == TokKind::Eof {
                t = eod;
            }
            t.flags.remove(TokFlags::START_OF_LINE);
            out.push(PpTok::new(t));
            if t.kind == TokKind::Eod {
                return out;
            }
        }
    }

    /// `#pragma` (clang `HandlePragmaDirective`); `name` is the `pragma`
    /// token. The caller discards the rest of the line.
    pub(crate) fn handle_pragma_directive(&mut self, hash: Loc, name: PpTok) {
        self.do_pragma(PragmaIntroducer::Directive, name.tok.span, hash);
    }
}

/// Every pragma handled directly by the preprocessor (not passed straight to
/// the parser). Adding a new variant forces an explicit exact-path
/// classification in [`PpBuiltinPragma::exact_class`] (zero wildcard arm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PpBuiltinPragma {
    Once,
    MarkRegion,
    PushMacro,
    PopMacro,
    Message,
    Poison,
    SystemHeader,
    Dependency,
    MacroAnnotation(&'static str),
    Diagnostic,
    GccMessage(PragmaMessageKind),
}

/// Exact-path classification of every preprocessor-handled pragma
/// (spec/ast.md §4.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PpPragmaExactClass {
    /// Position-independent or message-only; does not mutate ambient PP state.
    Inert,
    /// Mutates the active macro table or poison set (`push_macro`/`pop_macro`/`poison`).
    MacroState,
    /// Mutates active diagnostic severity mappings (`#pragma GCC/clang diagnostic`; Rule S-state).
    DiagState,
    /// Marks the rest of the file as a system header (`SourceManager::file_kind`),
    /// compared at source vs destination of every moved declaration.
    SystemHeaderState,
}

impl PpBuiltinPragma {
    /// Exhaustive exact-path classification (zero `_ =>` wildcard).
    const fn exact_class(self) -> PpPragmaExactClass {
        match self {
            Self::Once
            | Self::MarkRegion
            | Self::Message
            | Self::Dependency
            | Self::MacroAnnotation(_)
            | Self::GccMessage(_) => PpPragmaExactClass::Inert,
            Self::PushMacro | Self::PopMacro | Self::Poison => PpPragmaExactClass::MacroState,
            Self::Diagnostic => PpPragmaExactClass::DiagState,
            Self::SystemHeader => PpPragmaExactClass::SystemHeaderState,
        }
    }

    const ALL: &[Self] = &[
        Self::Once,
        Self::MarkRegion,
        Self::PushMacro,
        Self::PopMacro,
        Self::Message,
        Self::Poison,
        Self::SystemHeader,
        Self::Dependency,
        Self::MacroAnnotation("deprecated"),
        Self::Diagnostic,
        Self::GccMessage(PragmaMessageKind::Warning),
    ];

    /// Exhaustive `(label, open, close)` perturbation pair for every
    /// [`PpBuiltinPragma`] variant (zero `_ =>` wildcard; spec/ast.md §4.3.3
    /// wrap differential).
    const fn wrap_sample(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Once => ("pp:once", "#pragma once\n", ""),
            Self::MarkRegion => ("pp:mark_region", "#pragma region wrap\n", "#pragma endregion\n"),
            Self::PushMacro => (
                "pp:push_macro",
                "#pragma push_macro(\"WRAP_M\")\n#undef WRAP_M\n#define WRAP_M 99\n",
                "#pragma pop_macro(\"WRAP_M\")\n",
            ),
            Self::PopMacro => (
                "pp:pop_macro",
                "#pragma push_macro(\"WRAP_M\")\n#undef WRAP_M\n#define WRAP_M 77\n",
                "#pragma pop_macro(\"WRAP_M\")\n",
            ),
            Self::Message => ("pp:message", "#pragma message(\"wrap\")\n", ""),
            Self::Poison => ("pp:poison", "#pragma GCC poison WRAP_POISONED_UNUSED\n", ""),
            Self::SystemHeader => {
                ("pp:system_header", "# 1 \"<wrap-sys>\" 1 3\n", "# 1 \"t.cpp\" 2\n")
            }
            Self::Dependency => ("pp:dependency", "#pragma GCC dependency \"t.cpp\"\n", ""),
            Self::MacroAnnotation(_) => {
                ("pp:macro_annotation", "#pragma clang deprecated(WRAP_M)\n", "")
            }
            Self::Diagnostic => (
                "pp:diagnostic",
                "#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Weverything\"\n",
                "#pragma clang diagnostic pop\n",
            ),
            Self::GccMessage(_) => ("pp:gcc_message", "#pragma GCC warning \"wrap\"\n", ""),
        }
    }
}

/// Test-only exhaustive list of `(label, open, close)` perturbation pairs
/// covering every [`PpBuiltinPragma`] variant (zero wildcard arm).
#[doc(hidden)]
#[must_use]
pub fn wrap_differential_pp_pragmas() -> Vec<(&'static str, &'static str, &'static str)> {
    PpBuiltinPragma::ALL.iter().map(|p| p.wrap_sample()).collect()
}

impl<'a> Preprocessor<'a, '_> {
    /// Dispatches a pragma whose tokens are next in the stream (clang's
    /// `PragmaNamespace` tree with the builtin handlers, and the `-E`
    /// printer's catch-all handlers for the rest). `span` is the `pragma`
    /// / `_Pragma` token, `start` the `#` / `_Pragma` that begins it.
    fn do_pragma(&mut self, intro: PragmaIntroducer, span: Span, start: Loc) {
        let first = self.lex_unexpanded();
        let name = first.ident().map(|s| self.interner.as_str(s));
        let builtin = match name {
            Some("once") => Some((PpBuiltinPragma::Once, None)),
            Some("mark" | "region" | "endregion") => Some((PpBuiltinPragma::MarkRegion, None)),
            Some("push_macro") => Some((PpBuiltinPragma::PushMacro, None)),
            Some("pop_macro") => Some((PpBuiltinPragma::PopMacro, None)),
            Some("message") => Some((PpBuiltinPragma::Message, None)),
            Some(ns @ ("GCC" | "clang")) => {
                let second = self.lex_unexpanded();
                let sub = second.ident().map(|s| self.interner.as_str(s));
                let kind = match (ns, sub) {
                    (_, Some("poison")) => Some(PpBuiltinPragma::Poison),
                    (_, Some("system_header")) => Some(PpBuiltinPragma::SystemHeader),
                    (_, Some("dependency")) => Some(PpBuiltinPragma::Dependency),
                    ("clang", Some("deprecated")) => {
                        Some(PpBuiltinPragma::MacroAnnotation("deprecated"))
                    }
                    ("clang", Some("final")) => Some(PpBuiltinPragma::MacroAnnotation("final")),
                    ("clang", Some("restrict_expansion")) => {
                        Some(PpBuiltinPragma::MacroAnnotation("restrict_expansion"))
                    }
                    (_, Some("diagnostic")) => Some(PpBuiltinPragma::Diagnostic),
                    ("GCC", Some("warning")) => {
                        Some(PpBuiltinPragma::GccMessage(PragmaMessageKind::Warning))
                    }
                    ("GCC", Some("error")) => {
                        Some(PpBuiltinPragma::GccMessage(PragmaMessageKind::Error))
                    }
                    _ => None,
                };
                if let Some(k) = kind {
                    Some((k, Some(second)))
                } else {
                    let mut toks = vec![first.tok];
                    let eod = if second.is_eod_or_eof() {
                        second.tok.span.lo
                    } else {
                        toks.push(second.tok);
                        let (eod, expanded) = self.read_parser_pragma_ns(ns, sub, &mut toks);
                        if expanded && self.opts.record_directives {
                            self.note_expanded_pragma_digest(intro, &toks);
                        }
                        eod
                    };
                    self.dir_pragma_disp = crate::record::PragmaDisposition::PassedOn;
                    self.pass_pragma(intro, span, start, eod, toks);
                    return;
                }
            }
            Some("STDC") => {
                let second = self.lex_unexpanded();
                let sub = second.ident().map(|s| self.interner.as_str(s));
                let mut toks = vec![first.tok];
                let eod = if second.is_eod_or_eof() {
                    second.tok.span.lo
                } else {
                    toks.push(second.tok);
                    if self.opts.parser_pragmas && sub == Some("FENV_ROUND") {
                        let eod = self.lazy_stdc_fenv_round(&mut toks);
                        if self.opts.record_directives {
                            self.note_expanded_pragma_digest(intro, &toks);
                        }
                        eod
                    } else {
                        self.rest_of_pragma(&mut toks, false)
                    }
                };
                self.dir_pragma_disp = crate::record::PragmaDisposition::PassedOn;
                self.pass_pragma(intro, span, start, eod, toks);
                return;
            }
            _ => None,
        };
        if let Some((kind, second)) = builtin {
            self.run_builtin_pragma(kind, intro, span, start, &first, second.as_ref());
            return;
        }
        let mut toks = Vec::new();
        let eod = if first.is_eod_or_eof() {
            first.tok.span.lo
        } else {
            toks.push(first.tok);
            let (eod, expanded) = self.read_parser_pragma(name, &mut toks);
            if expanded && self.opts.record_directives {
                self.note_expanded_pragma_digest(intro, &toks);
            }
            eod
        };
        self.dir_pragma_disp = crate::record::PragmaDisposition::PassedOn;
        self.pass_pragma(intro, span, start, eod, toks);
    }

    fn run_builtin_pragma(
        &mut self,
        kind: PpBuiltinPragma,
        intro: PragmaIntroducer,
        span: Span,
        start: Loc,
        first: &PpTok,
        second: Option<&PpTok>,
    ) {
        #[cfg(debug_assertions)]
        let class = kind.exact_class();
        #[cfg(debug_assertions)]
        let (macros_len_before, pushed_len_before, poisoned_len_before, diag_pushes_before) =
            (self.macros.len(), self.pushed.len(), self.poisoned.len(), self.diag_pushes);
        #[cfg(not(debug_assertions))]
        let _ = kind.exact_class();
        self.dir_pragma_disp = match kind {
            PpBuiltinPragma::MarkRegion | PpBuiltinPragma::Dependency => {
                crate::record::PragmaDisposition::Discarded
            }
            _ => crate::record::PragmaDisposition::Executed,
        };
        let mut effective = true;
        match kind {
            PpBuiltinPragma::Once => {
                self.pragma_eod("pragma once");
                effective = self.pragma_once(first, start);
            }
            // Consumed without effect (`mark` is not even lexed by clang).
            PpBuiltinPragma::MarkRegion | PpBuiltinPragma::Dependency => {}
            PpBuiltinPragma::PushMacro => {
                effective = self.pragma_push_pop(first, true, start);
                self.dir_check_trailing = self.record.is_some();
            }
            PpBuiltinPragma::PopMacro => {
                effective = self.pragma_push_pop(first, false, start);
                self.dir_check_trailing = self.record.is_some();
            }
            PpBuiltinPragma::Message => {
                effective = self.pragma_message(first, None, PragmaMessageKind::Message);
            }
            PpBuiltinPragma::Poison => {
                effective = self.pragma_poison();
            }
            PpBuiltinPragma::SystemHeader => {
                let sec = second.unwrap_or(first);
                effective = self.pragma_system_header(sec);
                self.pragma_eod("pragma");
            }
            PpBuiltinPragma::MacroAnnotation(k) => {
                // Parsed and validated, not used by the preprocessor (WP-5533).
                self.dir_unused_text = true;
                effective = self.pragma_macro_annotation(k);
            }
            PpBuiltinPragma::Diagnostic => {
                self.dir_check_trailing = self.record.is_some();
                if let Some(rest) = self.pragma_diagnostic(span.lo) {
                    let sec = second.unwrap_or(first);
                    let mut toks = vec![first.tok, sec.tok];
                    toks.extend(rest);
                    let eod = self.dir_eod.map_or(Loc::INVALID, |t| t.span.lo);
                    self.pass_pragma(intro, span, start, eod, toks);
                } else {
                    effective = false;
                }
            }
            PpBuiltinPragma::GccMessage(mk) => {
                let sec = second.unwrap_or(first);
                effective = self.pragma_message(sec, Some("GCC"), mk);
            }
        }
        if !effective {
            self.dir_pragma_disp = crate::record::PragmaDisposition::None;
        }
        #[cfg(debug_assertions)]
        if class == PpPragmaExactClass::Inert {
            debug_assert_eq!(
                (self.macros.len(), self.pushed.len(), self.poisoned.len(), self.diag_pushes),
                (macros_len_before, pushed_len_before, poisoned_len_before, diag_pushes_before),
                "an INERT preprocessor pragma ({kind:?}) must not mutate ambient PP state"
            );
        }
    }

    fn note_expanded_pragma_digest(&mut self, intro: PragmaIntroducer, toks: &[Token]) {
        let digest = self.digest_tokens(toks);
        match intro {
            PragmaIntroducer::Directive => self.pending_dir_digest_override = Some(digest),
            PragmaIntroducer::Operator => {
                if let Some(ev) = self.observed_directives.last_mut()
                    && ev.kind == crate::ObservedDirectiveKind::PragmaOp
                {
                    ev.digest = digest;
                }
            }
        }
    }

    /// Reads the operands of `#pragma comment` under `parser_pragmas`
    /// (clang's `PragmaCommentHandler` on ELF): expands `(` and the comment
    /// kind, and expands the rest of the directive only for `lib` (on ELF,
    /// `linker`/`compiler`/`exestr`/`user` warn and return before lexing
    /// further arguments, so macros such as `__COUNTER__` after them are not
    /// expanded).
    fn rest_of_comment_pragma(&mut self, toks: &mut Vec<Token>) -> Loc {
        let lp = self.lex();
        if lp.is_eod_or_eof() {
            return lp.tok.span.lo;
        }
        toks.push(lp.tok);
        if !lp.is_punct(Punct::LParen) {
            return self.rest_of_pragma(toks, false);
        }
        let kind = self.lex();
        if kind.is_eod_or_eof() {
            return kind.tok.span.lo;
        }
        let is_lib = kind.ident().is_some_and(|s| self.interner.as_str(s) == "lib");
        toks.push(kind.tok);
        self.rest_of_pragma(toks, is_lib)
    }

    /// Reads the operands of `#pragma unused` under `parser_pragmas`
    /// (clang's `PragmaUnusedHandler`): expands `(` and, when present, the
    /// remaining tokens of the directive.
    fn rest_of_unused_pragma(&mut self, toks: &mut Vec<Token>) -> Loc {
        let lp = self.lex();
        if lp.is_eod_or_eof() {
            return lp.tok.span.lo;
        }
        toks.push(lp.tok);
        self.rest_of_pragma(toks, lp.is_punct(Punct::LParen))
    }

    /// Reads the operands of a `GCC` / `clang` namespace pragma passed to the
    /// parser: lazily macro-expanded under `parser_pragmas`, unexpanded under
    /// `-E`. Returns `(eod, expanded)`.
    fn read_parser_pragma_ns(
        &mut self,
        ns: &str,
        sub: Option<&str>,
        toks: &mut Vec<Token>,
    ) -> (Loc, bool) {
        if !self.opts.parser_pragmas {
            return (self.rest_of_pragma(toks, false), false);
        }
        match (ns, sub) {
            ("GCC", Some("unroll")) => (self.lazy_unroll_hint(toks, false), true),
            ("GCC", Some("nounroll")) => (self.lazy_unroll_hint(toks, true), true),
            ("clang", Some("loop")) => (self.lazy_clang_loop(toks), true),
            ("clang", Some("attribute")) => (self.lazy_clang_attribute(toks), true),
            ("clang", Some("fp")) => (self.lazy_clang_fp(toks), true),
            ("clang", Some("optimize")) => (self.lazy_clang_optimize(toks), true),
            ("clang", Some("max_tokens_here" | "max_tokens_total")) => {
                (self.lazy_clang_max_tokens(toks), true)
            }
            _ => (self.rest_of_pragma(toks, false), false),
        }
    }

    /// Reads the operands of a top-level pragma passed to the parser: `#pragma
    /// omp` expands only under `-E` (not during compilation without `-fopenmp`,
    /// WP-4111); parser pragmas expand lazily token-by-token under
    /// `parser_pragmas` and stay unexpanded under `-E`. Returns `(eod, expanded)`.
    fn read_parser_pragma(&mut self, name: Option<&str>, toks: &mut Vec<Token>) -> (Loc, bool) {
        if name == Some("omp") {
            let expand = !self.opts.parser_pragmas;
            return (self.rest_of_pragma(toks, expand), expand);
        }
        if !self.opts.parser_pragmas {
            return (self.rest_of_pragma(toks, false), false);
        }
        match name {
            Some("comment") => (self.rest_of_comment_pragma(toks), true),
            Some("unused") => (self.rest_of_unused_pragma(toks), true),
            Some("pack") => (self.lazy_pack(toks), true),
            Some("weak") => (self.lazy_weak(toks), true),
            Some("options") => (self.lazy_options_align(toks, true), true),
            Some("align") => (self.lazy_options_align(toks, false), true),
            Some("redefine_extname") => (self.lazy_redefine_extname(toks), true),
            Some("ms_struct") => (self.lazy_ms_struct(toks), true),
            Some("float_control") => (self.lazy_float_control(toks), true),
            Some("unroll" | "unroll_and_jam") => (self.lazy_unroll_hint(toks, false), true),
            Some("nounroll" | "nounroll_and_jam") => (self.lazy_unroll_hint(toks, true), true),
            _ => (self.rest_of_pragma(toks, false), false),
        }
    }

    /// Appends the pragma's remaining tokens (without the `Eod`) and returns
    /// the `Eod` token's location.
    fn rest_of_pragma(&mut self, toks: &mut Vec<Token>, expand: bool) -> Loc {
        loop {
            let t = if expand { self.lex() } else { self.lex_unexpanded() };
            if t.is_eod_or_eof() {
                return t.tok.span.lo;
            }
            toks.push(t.tok);
        }
    }

    /// Identifier spelling of `t`, if it is an identifier (keywords included).
    fn tok_word(&self, t: &PpTok) -> Option<&'a str> {
        t.ident().map(|s| self.interner.as_str(s))
    }

    /// Reads one macro-expanded pragma token; returns `None` (setting `*eod`)
    /// on `Eod` / `Eof`, otherwise appends it to `toks` and returns it.
    fn pragma_lex(&mut self, toks: &mut Vec<Token>, eod: &mut Loc) -> Option<PpTok> {
        let t = self.lex();
        if t.is_eod_or_eof() {
            *eod = t.tok.span.lo;
            None
        } else {
            toks.push(t.tok);
            Some(t)
        }
    }

    /// Reads the trailing token after a complete pragma: records `eod` on
    /// `Eod`/`Eof`, otherwise appends that one extra token and stops so the
    /// rest of the directive line is discarded unexpanded.
    fn pragma_expect_eod(&mut self, toks: &mut Vec<Token>, eod: &mut Loc) {
        let _ = self.pragma_lex(toks, eod);
    }

    /// Reads macro-expanded tokens up to and including the matching `)`
    /// (starting after `(`). Returns `false` on `Eod`/`Eof`.
    fn pragma_balanced_parens(&mut self, toks: &mut Vec<Token>, eod: &mut Loc) -> bool {
        let mut open = 1usize;
        while let Some(t) = self.pragma_lex(toks, eod) {
            if t.is_punct(Punct::LParen) {
                open += 1;
            } else if t.is_punct(Punct::RParen) {
                open -= 1;
                if open == 0 {
                    return true;
                }
            }
        }
        false
    }

    /// Lazy reader matching clang's `PragmaPackHandler`: expands tokens only
    /// as far as the handler consumes them before bailing out on a syntax error.
    fn lazy_pack(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(lp) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !lp.is_punct(Punct::LParen) {
            return eod;
        }
        let Some(mut cur) = self.pragma_lex(toks, &mut eod) else { return eod };
        if cur.tok.kind == TokKind::PpNumber {
            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
            cur = next;
        } else if let Some(word) = self.tok_word(&cur) {
            match word {
                "show" => {
                    let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                    cur = next;
                }
                "push" | "pop" => {
                    let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                    cur = next;
                    if cur.is_punct(Punct::Comma) {
                        let Some(arg) = self.pragma_lex(toks, &mut eod) else { return eod };
                        if arg.tok.kind == TokKind::PpNumber {
                            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                            cur = next;
                        } else if arg.ident().is_some() {
                            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                            cur = next;
                            if cur.is_punct(Punct::Comma) {
                                let Some(align) = self.pragma_lex(toks, &mut eod) else {
                                    return eod;
                                };
                                if align.tok.kind != TokKind::PpNumber {
                                    return eod;
                                }
                                let Some(next) = self.pragma_lex(toks, &mut eod) else {
                                    return eod;
                                };
                                cur = next;
                            }
                        } else {
                            return eod;
                        }
                    }
                }
                _ => return eod,
            }
        }
        if !cur.is_punct(Punct::RParen) {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaLoopHintHandler` (`#pragma clang loop`).
    fn lazy_clang_loop(&mut self, toks: &mut Vec<Token>) -> Loc {
        const LOOP_OPTIONS: &[&str] = &[
            "vectorize",
            "interleave",
            "unroll",
            "distribute",
            "vectorize_predicate",
            "vectorize_width",
            "interleave_count",
            "unroll_count",
            "pipeline",
            "pipeline_initiation_interval",
        ];
        let mut eod = Loc::INVALID;
        let Some(mut cur) = self.pragma_lex(toks, &mut eod) else { return eod };
        while let Some(word) = self.tok_word(&cur) {
            if !LOOP_OPTIONS.contains(&word) {
                return eod;
            }
            let Some(lp) = self.pragma_lex(toks, &mut eod) else { return eod };
            if !lp.is_punct(Punct::LParen) {
                return eod;
            }
            if !self.pragma_balanced_parens(toks, &mut eod) {
                return eod;
            }
            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
            cur = next;
        }
        eod
    }

    /// Lazy reader matching clang's `PragmaUnrollHintHandler`.
    fn lazy_unroll_hint(&mut self, toks: &mut Vec<Token>, no_arg: bool) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(first) = self.pragma_lex(toks, &mut eod) else { return eod };
        if no_arg {
            return eod;
        }
        if first.is_punct(Punct::LParen) {
            if self.pragma_balanced_parens(toks, &mut eod) {
                self.pragma_expect_eod(toks, &mut eod);
            }
            return eod;
        }
        self.rest_of_pragma(toks, true)
    }

    /// Lazy reader matching clang's `PragmaAttributeHandler`
    /// (`#pragma clang attribute`).
    fn lazy_clang_attribute(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(first) = self.pragma_lex(toks, &mut eod) else { return eod };
        let mut has_ns = false;
        let action = if let Some(w) = self.tok_word(&first)
            && w != "push"
            && w != "pop"
        {
            has_ns = true;
            let Some(dot) = self.pragma_lex(toks, &mut eod) else { return eod };
            if !dot.is_punct(Punct::Period) {
                return eod;
            }
            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
            next
        } else {
            first
        };
        if action.is_punct(Punct::LParen) {
            if has_ns {
                return eod;
            }
            let before = toks.len();
            if self.pragma_balanced_parens(toks, &mut eod) && toks.len() > before + 1 {
                self.pragma_expect_eod(toks, &mut eod);
            }
            return eod;
        }
        match self.tok_word(&action) {
            Some("push") => {
                let Some(lp) = self.pragma_lex(toks, &mut eod) else { return eod };
                if !lp.is_punct(Punct::LParen) {
                    return eod;
                }
                let before = toks.len();
                if self.pragma_balanced_parens(toks, &mut eod) && toks.len() > before + 1 {
                    self.pragma_expect_eod(toks, &mut eod);
                }
            }
            Some("pop") => {
                self.pragma_expect_eod(toks, &mut eod);
            }
            _ => {}
        }
        eod
    }

    /// Lazy reader matching clang's `PragmaWeakHandler` (`#pragma weak`).
    fn lazy_weak(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(name) = self.pragma_lex(toks, &mut eod) else { return eod };
        if name.ident().is_none() {
            return eod;
        }
        let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
        if next.is_punct(Punct::Equal) {
            let Some(target) = self.pragma_lex(toks, &mut eod) else { return eod };
            if target.ident().is_none() {
                return eod;
            }
            self.pragma_expect_eod(toks, &mut eod);
        }
        eod
    }

    /// Lazy reader matching clang's `ParseAlignPragma` (`#pragma options align`
    /// and `#pragma align`).
    fn lazy_options_align(&mut self, toks: &mut Vec<Token>, options: bool) -> Loc {
        let mut eod = Loc::INVALID;
        if options {
            let Some(t) = self.pragma_lex(toks, &mut eod) else { return eod };
            if self.tok_word(&t) != Some("align") {
                return eod;
            }
        }
        let Some(eq) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !eq.is_punct(Punct::Equal) {
            return eod;
        }
        let Some(opt) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !matches!(
            self.tok_word(&opt),
            Some("native" | "natural" | "packed" | "power" | "mac68k" | "reset")
        ) {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaOptimizeHandler`
    /// (`#pragma clang optimize`).
    fn lazy_clang_optimize(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(arg) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !matches!(self.tok_word(&arg), Some("on" | "off")) {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaMaxTokensHereHandler` /
    /// `PragmaMaxTokensTotalHandler`.
    fn lazy_clang_max_tokens(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(arg) = self.pragma_lex(toks, &mut eod) else { return eod };
        if arg.tok.kind != TokKind::PpNumber {
            return eod;
        }
        let sp = self.spelling(&arg.tok);
        let n = kiln_lex::literal::classify_number_in(&sp, self.lex_opts.std, self.lex_opts.c);
        let valid = !n.has_error
            && matches!(
                n.class,
                kiln_lex::literal::NumberClass::Integer(i)
                    if i.ud_suffix.is_none()
                        && i.value().and_then(|v| u64::try_from(v).ok()).is_some()
            );
        if !valid {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaRedefineExtnameHandler`.
    fn lazy_redefine_extname(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(old) = self.pragma_lex(toks, &mut eod) else { return eod };
        if old.ident().is_none() {
            return eod;
        }
        let Some(new) = self.pragma_lex(toks, &mut eod) else { return eod };
        if new.ident().is_none() {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaMSStructHandler`.
    fn lazy_ms_struct(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(arg) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !matches!(self.tok_word(&arg), Some("on" | "off" | "reset")) {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaFPHandler` (`#pragma clang fp`).
    fn lazy_clang_fp(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(mut cur) = self.pragma_lex(toks, &mut eod) else { return eod };
        while let Some(opt) = self.tok_word(&cur) {
            let valid_vals: &[&str] = match opt {
                "contract" => &["on", "off", "fast"],
                "reassociate" | "reciprocal" => &["on", "off"],
                "exceptions" => &["ignore", "maytrap", "strict"],
                "eval_method" => &["source", "double", "extended"],
                _ => return eod,
            };
            let Some(lp) = self.pragma_lex(toks, &mut eod) else { return eod };
            if !lp.is_punct(Punct::LParen) {
                return eod;
            }
            let Some(val) = self.pragma_lex(toks, &mut eod) else { return eod };
            if !self.tok_word(&val).is_some_and(|w| valid_vals.contains(&w)) {
                return eod;
            }
            let Some(rp) = self.pragma_lex(toks, &mut eod) else { return eod };
            if !rp.is_punct(Punct::RParen) {
                return eod;
            }
            let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
            cur = next;
        }
        eod
    }

    /// Lazy reader matching clang's `PragmaFloatControlHandler`.
    fn lazy_float_control(&mut self, toks: &mut Vec<Token>) -> Loc {
        let mut eod = Loc::INVALID;
        let Some(lp) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !lp.is_punct(Punct::LParen) {
            return eod;
        }
        let Some(kind_tok) = self.pragma_lex(toks, &mut eod) else { return eod };
        let Some(kind) = self.tok_word(&kind_tok) else {
            return eod;
        };
        // Clang lexes the token after the action identifier before checking
        // whether the action is recognized (so `float_control(bogus F(1))`
        // expands `F(1)` and reports malformed at it).
        let Some(mut cur) = self.pragma_lex(toks, &mut eod) else { return eod };
        match kind {
            "push" | "pop" => {
                if !cur.is_punct(Punct::RParen) {
                    return eod;
                }
            }
            "precise" | "except" => {
                if !cur.is_punct(Punct::RParen) {
                    if !cur.is_punct(Punct::Comma) {
                        return eod;
                    }
                    let Some(arg) = self.pragma_lex(toks, &mut eod) else { return eod };
                    if !matches!(self.tok_word(&arg), Some("on" | "off" | "push")) {
                        return eod;
                    }
                    let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                    cur = next;
                    if cur.is_punct(Punct::Comma) {
                        let Some(push_tok) = self.pragma_lex(toks, &mut eod) else { return eod };
                        if self.tok_word(&push_tok) != Some("push") {
                            return eod;
                        }
                        let Some(next) = self.pragma_lex(toks, &mut eod) else { return eod };
                        cur = next;
                    }
                    if !cur.is_punct(Punct::RParen) {
                        return eod;
                    }
                }
            }
            _ => return eod,
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Lazy reader matching clang's `PragmaSTDC_FENV_ROUNDHandler`.
    fn lazy_stdc_fenv_round(&mut self, toks: &mut Vec<Token>) -> Loc {
        const MODES: &[&str] = &[
            "FE_TOWARDZERO",
            "FE_TONEAREST",
            "FE_UPWARD",
            "FE_DOWNWARD",
            "FE_TONEARESTFROMZERO",
            "FE_DYNAMIC",
        ];
        let mut eod = Loc::INVALID;
        let Some(mode) = self.pragma_lex(toks, &mut eod) else { return eod };
        if !self.tok_word(&mode).is_some_and(|w| MODES.contains(&w)) {
            return eod;
        }
        self.pragma_expect_eod(toks, &mut eod);
        eod
    }

    /// Offers an unconsumed pragma to [`crate::PpCallbacks::pragma`];
    /// queues a [`Marker::Pragma`] unless the callback consumed it.
    fn pass_pragma(
        &mut self,
        introducer: PragmaIntroducer,
        span: Span,
        start: Loc,
        eod: Loc,
        tokens: Vec<Token>,
    ) {
        let info = PragmaInfo { introducer, span, tokens: &tokens };
        if !self.callbacks.pragma(&info) {
            self.queue(Marker::Pragma { introducer, span, start, eod, tokens });
        }
    }

    /// clang `HandleMacroAnnotationPragma` (`#pragma clang deprecated`,
    /// `final` and `restrict_expansion`): validates `( macro [, "msg"] )`
    /// and consumes the pragma (clang's `-E` does not print it). The
    /// annotations' effects on later uses of the macro are not
    /// implemented (spec/pp.md deviation 3).
    fn pragma_macro_annotation(&mut self, kind: &str) -> bool {
        let t = self.lex();
        if !t.is_punct(Punct::LParen) {
            self.emit(Diag::new(DiagId::pp_expected, t.tok.span).arg("("));
            return false;
        }
        let t = self.lex_unexpanded();
        let Some(name) = t.ident() else {
            self.emit(Diag::new(DiagId::pp_expected, t.tok.span).arg("identifier"));
            return false;
        };
        if !self.macros.is_defined(name) {
            let n = self.interner.as_str(name).to_owned();
            self.emit(Diag::new(DiagId::pp_pragma_non_macro, t.tok.span).arg(n));
            return false;
        }
        let mut t = self.lex();
        if kind != "final" && t.is_punct(Punct::Comma) {
            let first = self.lex();
            let tag = format!("#pragma clang {kind}");
            let mut strs = Vec::new();
            let Some((_, next)) = self.finish_string(first, &tag, true, &mut strs) else {
                return false;
            };
            t = next;
        }
        if !t.is_punct(Punct::RParen) {
            self.emit(Diag::new(DiagId::pp_expected, t.tok.span).arg(")"));
            return false;
        }
        true
    }

    /// clang `CheckEndOfDirective` inside a pragma (the rest of the line
    /// is discarded by the caller).
    fn pragma_eod(&mut self, what: &str) {
        let t = self.lex_unexpanded();
        if !t.is_eod_or_eof() {
            self.dir_unused_text = true;
            self.emit(Diag::new(DiagId::pp_expected_eol, t.tok.span).arg(what));
        }
    }

    /// clang `HandlePragmaOnce`; `start` is the `#` or `_Pragma`.
    /// Returns whether the pragma took effect.
    fn pragma_once(&mut self, t: &PpTok, start: Loc) -> bool {
        let Some(file) = self.cur_file_ref().map(|f| f.file) else { return false };
        if Some(file) == self.main_file && !self.opts.main_is_header {
            self.emit(Diag::new(DiagId::pp_pragma_once_in_main, t.tok.span));
            return false;
        }
        self.once_files.insert(file);
        self.shadow_once(file);
        if self.record.is_some() {
            let (base_prov, enclosing_cond, rec_inc) = self
                .cur_file_ref()
                .map_or((crate::record::Provenance::EMPTY, u32::MAX, u32::MAX), |f| {
                    (f.base_prov, f.conds.last().map_or(u32::MAX, |c| c.rec), f.rec_inc)
                });
            if let Some(r) = self.record.as_deref_mut() {
                r.once(start, file, base_prov, enclosing_cond, rec_inc);
            }
        }
        true
    }

    /// clang `HandlePragmaSystemHeader`: the rest of the current file is
    /// a system header. Returns whether the pragma took effect.
    fn pragma_system_header(&mut self, t: &PpTok) -> bool {
        let Some(file) = self.cur_file_ref().map(|f| f.file) else { return false };
        if Some(file) == self.main_file {
            self.emit(Diag::new(DiagId::pp_pragma_system_header_in_main, t.tok.span));
            return false;
        }
        if let Some(f) = self.cur_file() {
            f.system = true;
            f.extern_c = false;
        }
        self.sm.set_file_kind(self.sm.expansion_loc(t.tok.span.lo), kiln_source::FileKind::System);
        self.file_change(FileChange::SystemHeader { file, at: t.tok.span.lo });
        true
    }

    /// clang `HandlePragmaPoison` (`#pragma GCC poison` / `clang poison`).
    /// Returns whether at least one identifier was processed.
    fn pragma_poison(&mut self) -> bool {
        let mut saw_ident = false;
        loop {
            // Lexed "raw" (clang `LexingRawMode`) so that poisoning an
            // already poisoned identifier is not an error.
            let old = std::mem::replace(&mut self.quiet_lex, true);
            let t = self.lex_unexpanded();
            self.quiet_lex = old;
            if t.is_eod_or_eof() {
                return saw_ident;
            }
            let Some(s) = t.ident() else {
                self.dir_unused_text = true;
                self.emit(Diag::new(DiagId::pp_pragma_poison_malformed, t.tok.span));
                return saw_ident;
            };
            saw_ident = true;
            if self.poisoned.contains_key(&s) {
                continue;
            }
            if self.macros.is_defined(s) {
                self.emit(Diag::new(DiagId::pp_poisoning_existing_macro, t.tok.span));
            }
            self.poisoned.insert(s, t.tok.span);
        }
    }

    /// `#pragma push_macro("name")` / `pop_macro("name")` (clang
    /// `ParsePragmaPushOrPopMacro`, `HandlePragmaPushMacro`,
    /// `HandlePragmaPopMacro`). `start` is the `#` or the `_Pragma`.
    /// Returns whether the pragma took effect.
    fn pragma_push_pop(&mut self, t: &PpTok, push: bool, start: Loc) -> bool {
        let full = self.rec_full();
        if full {
            self.rec_scratch_enter();
        }
        let ok = self.pragma_push_pop_inner(t, push, start);
        if full {
            self.rec_scratch_leave();
        }
        ok
    }

    fn pragma_push_pop_inner(&mut self, t: &PpTok, push: bool, start: Loc) -> bool {
        let what = if push { "push_macro" } else { "pop_macro" };
        let malformed = DiagId::pp_pragma_push_pop_malformed;
        let lp = self.lex();
        if !lp.is_punct(Punct::LParen) {
            self.emit(Diag::new(malformed, t.tok.span).arg(what));
            return false;
        }
        let s = self.lex();
        if !is_plain_string(&s) {
            self.emit(Diag::new(malformed, t.tok.span).arg(what));
            return false;
        }
        if s.has(TokFlags::UD_SUFFIX) {
            self.emit(Diag::new(DiagId::pp_string_udl, s.tok.span));
            return false;
        }
        let sp = self.spelling(&s.tok);
        let rp = self.lex();
        if !rp.is_punct(Punct::RParen) {
            self.emit(Diag::new(malformed, t.tok.span).arg(what));
            return false;
        }
        let text = sp.get(1..sp.len().saturating_sub(1)).unwrap_or("");
        let name = self.interner.intern(text);
        let exp = self.rec_pragma;
        self.shadow_stack_event(name, push);
        if push {
            self.note_header_macro_read(name, true);
            let cur = self.macros.get_rc(name).cloned();
            if let Some(d) = &cur {
                // Allow the pushed definition to be redefined later.
                d.allow_redef.set(true);
            }
            if self.rec_full() {
                let (base_prov, enclosing_cond) =
                    self.cur_file_ref().map_or((crate::record::Provenance::EMPTY, u32::MAX), |f| {
                        (f.base_prov, f.conds.last().map_or(u32::MAX, |c| c.rec))
                    });
                let interner = self.interner;
                if let Some(r) = self.record.as_deref_mut() {
                    r.stack_event(start, name, StackKind::Push, cur.as_ref(), None, exp);
                    r.push_macro_prov(name, interner, base_prov, enclosing_cond);
                }
            }
            self.pushed.entry(name).or_default().push(cur);
            return true;
        }
        self.note_header_macro_stack_read(name);
        let Some(stack) = self.pushed.get_mut(&name) else {
            self.emit(Diag::new(DiagId::pp_pragma_pop_without_push, t.tok.span).arg(text));
            if let Some(r) = self.record.as_deref_mut()
                && r.is_full()
            {
                r.stack_event(start, name, StackKind::PopUnmatched, None, None, exp);
            }
            return false;
        };
        let def = stack.pop().flatten();
        if stack.is_empty() {
            self.pushed.remove(&name);
        }
        self.note_header_macro_write(name);
        self.note_macro_change(name, def.as_deref(), t.tok.span.lo);
        self.record_macro_event(name, def.as_deref(), t.tok.span.lo);
        if self.rec_full() {
            let cur = self.macros.get_rc(name).cloned();
            let (base_prov, enclosing_cond) =
                self.cur_file_ref().map_or((crate::record::Provenance::EMPTY, u32::MAX), |f| {
                    (f.base_prov, f.conds.last().map_or(u32::MAX, |c| c.rec))
                });
            let interner = self.interner;
            if let Some(r) = self.record.as_deref_mut() {
                r.stack_event(start, name, StackKind::Pop, def.as_ref(), cur.as_ref(), exp);
                r.pop(start, name, def.as_ref(), cur.as_ref(), base_prov, enclosing_cond, interner);
            }
        }
        match def {
            Some(d) => {
                self.macros.map.insert(name, d);
            }
            None => {
                self.macros.map.remove(&name);
            }
        }
        true
    }

    /// clang `PragmaMessageHandler`: `#pragma message`, `#pragma GCC
    /// warning`, `#pragma GCC error`, with the string in parentheses or
    /// not. `t` is the `message` / `warning` / `error` token.
    /// Returns whether the message was emitted.
    fn pragma_message(
        &mut self,
        t: &PpTok,
        namespace: Option<&str>,
        kind: PragmaMessageKind,
    ) -> bool {
        let (sel, tag) = match kind {
            PragmaMessageKind::Message => (0, "pragma message"),
            PragmaMessageKind::Warning => (1, "pragma warning"),
            PragmaMessageKind::Error => (2, "pragma error"),
        };
        let malformed = |pp: &Self, at: Span| {
            pp.emit(Diag::new(DiagId::pp_pragma_message_malformed, at).arg(sel));
        };
        let mut cur = self.lex();
        let paren = cur.is_punct(Punct::LParen);
        if paren {
            cur = self.lex();
        } else if !is_plain_string(&cur) {
            malformed(self, t.tok.span);
            return false;
        }
        let mut strs = Vec::new();
        let Some((text, next)) = self.finish_string(cur, tag, true, &mut strs) else {
            return false;
        };
        cur = next;
        if paren {
            if !cur.is_punct(Punct::RParen) {
                malformed(self, cur.tok.span);
                return false;
            }
            cur = self.lex();
        }
        if !cur.is_eod_or_eof() {
            self.dir_unused_text = true;
            malformed(self, cur.tok.span);
            return false;
        }
        let id = if kind == PragmaMessageKind::Error {
            DiagId::pp_pragma_gcc_error
        } else {
            DiagId::pp_pragma_message
        };
        self.emit(Diag::new(id, t.tok.span).arg(&text));
        self.callbacks.pragma_message(t.tok.span, namespace, kind, &text);
        self.queue(Marker::PragmaMessage {
            span: t.tok.span,
            namespace: namespace.map(str::to_owned),
            kind,
            text,
        });
        true
    }

    /// clang `FinishLexStringLiteral`: concatenates the ordinary string
    /// literals starting at `first` (appending their tokens to `out`);
    /// returns the value and the token after them.
    fn finish_string(
        &mut self,
        first: PpTok,
        tag: &str,
        expand: bool,
        out: &mut Vec<Token>,
    ) -> Option<(String, PpTok)> {
        if !is_plain_string(&first) {
            self.emit(Diag::new(DiagId::pp_expected_string_literal, first.tok.span).arg(tag));
            return None;
        }
        let start = out.len();
        let mut cur = first;
        while is_plain_string(&cur) {
            if cur.has(TokFlags::UD_SUFFIX) {
                self.emit(Diag::new(DiagId::pp_string_udl, cur.tok.span));
            }
            out.push(cur.tok);
            cur = if expand { self.lex() } else { self.lex_unexpanded() };
        }
        let s = self.string_value(&out[start..])?;
        Some((s, cur))
    }

    /// clang `PragmaDiagnosticHandler` (after `GCC diagnostic` / `clang
    /// diagnostic`). The pragma is validated, and `push` / `pop` and the
    /// severity changes are recorded at its location in the diagnostic
    /// engine, which applies them to every later diagnostic by location.
    /// Returns the tokens after `diagnostic` if the pragma is valid (it
    /// is then passed through).
    fn pragma_diagnostic(&mut self, at: Loc) -> Option<Vec<Token>> {
        let t = self.lex_unexpanded();
        let Some(s) = t.ident() else {
            self.emit(Diag::new(DiagId::pp_pragma_diagnostic_invalid, t.tok.span));
            return None;
        };
        let mut toks = vec![t.tok];
        let name = self.interner.as_str(s);
        let next = self.lex_unexpanded();
        if name == "push" || name == "pop" {
            let ok = if name == "push" {
                self.diag_pushes += 1;
                self.diags.pragma_push(at);
                true
            } else if self.diag_pushes == 0 {
                self.emit(Diag::new(DiagId::pp_pragma_diagnostic_cannot_pop, next.tok.span));
                false
            } else {
                self.diag_pushes -= 1;
                self.diags.pragma_pop(at);
                true
            };
            if !next.is_eod_or_eof() {
                self.dir_unused_text = true;
                self.emit(Diag::new(DiagId::pp_pragma_diagnostic_invalid_token, next.tok.span));
            }
            return ok.then_some(toks);
        }
        if !matches!(name, "ignored" | "warning" | "error" | "fatal") {
            self.emit(Diag::new(DiagId::pp_pragma_diagnostic_invalid, next.tok.span));
            return None;
        }
        let opt_at = next.tok.span;
        let (opt, end) = self.finish_string(next, "pragma diagnostic", false, &mut toks)?;
        if !end.is_eod_or_eof() {
            self.dir_unused_text = true;
            self.emit(Diag::new(DiagId::pp_pragma_diagnostic_invalid_token, end.tok.span));
            return None;
        }
        let b = opt.as_bytes();
        if b.len() < 3 || b[0] != b'-' || (b[1] != b'W' && b[1] != b'R') {
            self.emit(Diag::new(DiagId::pp_pragma_diagnostic_invalid_option, opt_at));
            return None;
        }
        let group = &opt[2..];
        let sev = match name {
            "ignored" => Severity::Ignored,
            "warning" => Severity::Warning,
            "error" => Severity::Error,
            _ => Severity::Fatal,
        };
        // clang `PragmaDiagnosticHandler`: `setSeverityForAll` or
        // `setSeverityForGroup` from the pragma's location on.
        if !self.diags.pragma_set(at, b[1] == b'R', group, sev) {
            self.emit(Diag::new(DiagId::pp_pragma_diagnostic_unknown_warning, opt_at).arg(&opt));
            return None;
        }
        Some(toks)
    }
}

#[cfg(test)]
mod tests {
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Std, spelling};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use super::destringize;
    use crate::{Marker, PpItem, PpOptions, Preprocessor};

    #[test]
    fn destringize_forms() {
        assert_eq!(destringize(r#""a \"b\" \\ c""#), r#" a "b" \ c"#);
        assert_eq!(destringize(r#"L"x""#), " x");
        assert_eq!(destringize(r#"u8"x""#), " x");
        assert_eq!(destringize(r#"R"d(a\"b)d""#), r#" a\"b"#);
        assert_eq!(destringize(r#"uR"(q)""#), " q");
    }

    fn pragma_run(src: &str, parser_pragmas: bool) -> (Vec<Vec<String>>, Vec<String>, usize) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let interner = Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.parser_pragmas = parser_pragmas;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(file);
        let mut pragmas = Vec::new();
        let mut tokens = Vec::new();
        loop {
            match pp.next_item() {
                PpItem::Token(t) if t.kind == kiln_lex::TokKind::Eof => break,
                PpItem::Token(t) => {
                    let lex_opts = *pp.lex_options();
                    let sm_ref = pp.source_manager();
                    tokens.push(spelling(sm_ref, &t, &lex_opts).into_owned());
                }
                PpItem::Marker(Marker::Pragma { tokens: ptoks, .. }) => {
                    let lex_opts = *pp.lex_options();
                    let sm_ref = pp.source_manager();
                    pragmas.push(
                        ptoks.iter().map(|t| spelling(sm_ref, t, &lex_opts).into_owned()).collect(),
                    );
                }
                PpItem::Marker(_) => {}
            }
        }
        let err_count = diags.error_count() as usize;
        (pragmas, tokens, err_count)
    }

    fn pragma_tokens(src: &str, parser_pragmas: bool) -> Vec<Vec<String>> {
        pragma_run(src, parser_pragmas).0
    }

    #[test]
    fn pack_expands_under_parser_pragmas_only() {
        let src = "\
#define P2 2
#define LBL my_lbl
#define PUSH_2 push, 2
#pragma pack(P2)
#pragma pack(push, LBL, P2)
#pragma pack(PUSH_2)
_Pragma(\"pack(P2)\")
";
        let expanded = pragma_tokens(src, true);
        assert_eq!(
            expanded,
            vec![
                vec!["pack", "(", "2", ")"],
                vec!["pack", "(", "push", ",", "my_lbl", ",", "2", ")"],
                vec!["pack", "(", "push", ",", "2", ")"],
                vec!["pack", "(", "2", ")"],
            ]
        );
        let raw = pragma_tokens(src, false);
        assert_eq!(
            raw,
            vec![
                vec!["pack", "(", "P2", ")"],
                vec!["pack", "(", "push", ",", "LBL", ",", "P2", ")"],
                vec!["pack", "(", "PUSH_2", ")"],
                vec!["pack", "(", "P2", ")"],
            ]
        );
    }

    #[test]
    fn lazy_pack_stops_without_expanding_tail() {
        let src = "\
#define F(a, b) a
#pragma pack(bogus F(1))
#pragma pack(bogus __COUNTER__ __COUNTER__)
#pragma pack bogus __COUNTER__
#pragma pack(push, __COUNTER__, bogus __COUNTER__)
#pragma pack(2) __COUNTER__ __COUNTER__
_Pragma(\"pack(bogus F(1))\")
_Pragma(\"pack(bogus __COUNTER__ __COUNTER__)\")
__COUNTER__
";
        let (pragmas, toks, errs) = pragma_run(src, true);
        assert_eq!(errs, 0, "unconsumed F(1) must not expand");
        assert_eq!(
            pragmas,
            vec![
                vec!["pack", "(", "bogus"],
                vec!["pack", "(", "bogus"],
                vec!["pack", "bogus"],
                vec!["pack", "(", "push", ",", "0", ","],
                vec!["pack", "(", "2", ")", "1"],
                vec!["pack", "(", "bogus"],
                vec!["pack", "(", "bogus"],
            ]
        );
        assert_eq!(toks, vec!["2"]);

        // `-E` keeps every pragma token unexpanded and leaves __COUNTER__ at 0.
        let (_, raw_toks, raw_errs) = pragma_run(src, false);
        assert_eq!(raw_errs, 0);
        assert_eq!(raw_toks, vec!["0"]);
    }

    #[test]
    fn lazy_other_pragmas_stop_without_expanding_tail() {
        let src = "\
#define F(a, b) a
#define NAME foo
#define ON on
#define LIM 100
#pragma clang loop bogus F(1)
#pragma clang loop unroll(enable) 123 __COUNTER__
#pragma nounroll __COUNTER__ __COUNTER__
#pragma unroll(4) __COUNTER__ __COUNTER__
#pragma clang attribute ns bogus F(1)
#pragma clang attribute ns.(F(1))
#pragma clang attribute push() F(1)
#pragma weak NAME
#pragma weak 123 F(1)
#pragma weak foo __COUNTER__ __COUNTER__
#pragma options align=bogus F(1)
#pragma align=native extra __COUNTER__
#pragma clang optimize ON
#pragma clang optimize bogus F(1)
#pragma clang max_tokens_here LIM
#pragma clang max_tokens_here bogus F(1)
#pragma clang max_tokens_total 100 __COUNTER__ __COUNTER__
#pragma redefine_extname 123 F(1)
#pragma ms_struct bogus F(1)
#pragma clang fp bogus F(1)
#pragma float_control(123 F(1))
#pragma STDC FENV_ROUND bogus F(1)
__COUNTER__
";
        let (pragmas, toks, errs) = pragma_run(src, true);
        assert_eq!(errs, 0, "unconsumed F(1) must not expand");
        assert_eq!(pragmas[7], vec!["weak", "foo"]);
        assert_eq!(pragmas[12], vec!["clang", "optimize", "on"]);
        assert_eq!(pragmas[14], vec!["clang", "max_tokens_here", "100"]);
        // Consumed __COUNTER__: nounroll(0), unroll(4)(1), weak(2), max_tokens_total(3) -> 4.
        assert_eq!(toks, vec!["4"]);

        let (raw_pragmas, raw_toks, raw_errs) = pragma_run(src, false);
        assert_eq!(raw_errs, 0);
        assert_eq!(raw_pragmas[7], vec!["weak", "NAME"]);
        assert_eq!(raw_pragmas[12], vec!["clang", "optimize", "ON"]);
        assert_eq!(raw_pragmas[14], vec!["clang", "max_tokens_here", "LIM"]);
        assert_eq!(raw_toks, vec!["0"]);
    }

    #[test]
    fn comment_unused_omp_optimize_expansion_modes() {
        let src = "\
#define LIBNAME \"mylib\"
#define KIND lib
#define LNK linker
#define VAR x
#define VARS a, b
#define EXPAND_X (x)
#define OFF off
#define ON on
#define N 4
#define STR(s) #s
#define XSTR(s) STR(s)
#define CNT __COUNTER__
#pragma comment(KIND, LIBNAME)
#pragma comment(LNK, XSTR(CNT))
#pragma comment(lib, XSTR(CNT))
_Pragma(\"comment(lib, LIBNAME)\")
#pragma unused(VAR)
#pragma unused(VARS)
#pragma unused EXPAND_X
_Pragma(\"unused(VAR)\")
#pragma omp parallel num_threads(N)
#pragma omp parallel num_threads(CNT)
_Pragma(\"omp parallel num_threads(CNT)\")
#pragma clang optimize OFF
_Pragma(\"clang optimize ON\")
";
        // Under compilation (`parser_pragmas = true`):
        // - `comment`: expands `(` and kind; expands rest for `lib` only (not `linker`, so CNT not bumped there).
        // - `unused`: expands operands.
        // - `omp`: NOT expanded without `-fopenmp` (CNT not bumped).
        // - `clang optimize`: expands operands.
        let expanded = pragma_tokens(src, true);
        assert_eq!(
            expanded,
            vec![
                vec!["comment", "(", "lib", ",", "\"mylib\"", ")"],
                vec!["comment", "(", "linker", ",", "XSTR", "(", "CNT", ")", ")"],
                vec!["comment", "(", "lib", ",", "\"0\"", ")"],
                vec!["comment", "(", "lib", ",", "\"mylib\"", ")"],
                vec!["unused", "(", "x", ")"],
                vec!["unused", "(", "a", ",", "b", ")"],
                vec!["unused", "(", "x", ")"],
                vec!["unused", "(", "x", ")"],
                vec!["omp", "parallel", "num_threads", "(", "N", ")"],
                vec!["omp", "parallel", "num_threads", "(", "CNT", ")"],
                vec!["omp", "parallel", "num_threads", "(", "CNT", ")"],
                vec!["clang", "optimize", "off"],
                vec!["clang", "optimize", "on"],
            ]
        );
        // Under standalone `-E` (`parser_pragmas = false`):
        // - `comment`, `unused`, `clang optimize`: unexpanded.
        // - `omp`: expanded (matching clang's `-E` printer).
        let raw = pragma_tokens(src, false);
        assert_eq!(
            raw,
            vec![
                vec!["comment", "(", "KIND", ",", "LIBNAME", ")"],
                vec!["comment", "(", "LNK", ",", "XSTR", "(", "CNT", ")", ")"],
                vec!["comment", "(", "lib", ",", "XSTR", "(", "CNT", ")", ")"],
                vec!["comment", "(", "lib", ",", "LIBNAME", ")"],
                vec!["unused", "(", "VAR", ")"],
                vec!["unused", "(", "VARS", ")"],
                vec!["unused", "EXPAND_X"],
                vec!["unused", "(", "VAR", ")"],
                vec!["omp", "parallel", "num_threads", "(", "4", ")"],
                vec!["omp", "parallel", "num_threads", "(", "0", ")"],
                vec!["omp", "parallel", "num_threads", "(", "1", ")"],
                vec!["clang", "optimize", "OFF"],
                vec!["clang", "optimize", "ON"],
            ]
        );
    }
}
