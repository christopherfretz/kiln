//! Directive dispatch and the directives the core implements ([cpp.pre],
//! [cpp.replace], [cpp.cond] structure, [cpp.include] requests,
//! [cpp.line], [cpp.error], [cpp.null]). Pragmas live in `pragma.rs`.

use std::sync::Arc;

use kiln_diag::{Diag, DiagId, SCRATCH_BUFFER_NAME};
use kiln_lex::{Encoding, Interner, LexMode, Punct, Std, Symbol, TokFlags, TokKind, Token};
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use crate::builtin::OPERATOR_NAMES;
use crate::callbacks::FileChange;
use crate::cond::{IfContext, IfEvaluator};
use crate::include::{EmbedRequest, IncludeKind, IncludeRequest, ResolvedInclude};
use crate::macros::{Flag, MacroDef};
use crate::preprocessor::{
    Cond, CondGuards, Frame, IncludeGuardAtom, Marker, ObservedDirectiveKind, Preprocessor,
};
use crate::record::{
    CondIx, CondKind, CondOutcome, DefSource, IncKind, IncOutcome, ScopeNeutrality,
    SkippedIncOperandKind, SkippedIncResolution, SkippedMacroKind,
};
use crate::tok::{PpFlags, PpTok};

/// The directive names the core dispatches on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Dir {
    If,
    Ifdef,
    Ifndef,
    Elif,
    Elifdef,
    Elifndef,
    Else,
    Endif,
    Include,
    IncludeNext,
    Import,
    Embed,
    Define,
    Undef,
    Line,
    Error,
    Warning,
    Pragma,
    Ident,
    Sccs,
}

impl Dir {
    /// Every directive, in the order of [`Dir::NAMES`].
    const ALL: [Dir; 20] = [
        Dir::If,
        Dir::Ifdef,
        Dir::Ifndef,
        Dir::Elif,
        Dir::Elifdef,
        Dir::Elifndef,
        Dir::Else,
        Dir::Endif,
        Dir::Include,
        Dir::IncludeNext,
        Dir::Import,
        Dir::Embed,
        Dir::Define,
        Dir::Undef,
        Dir::Line,
        Dir::Error,
        Dir::Warning,
        Dir::Pragma,
        Dir::Ident,
        Dir::Sccs,
    ];
    /// The directive names, in the order of [`Dir::ALL`].
    const NAMES: [&'static str; 20] = [
        "if",
        "ifdef",
        "ifndef",
        "elif",
        "elifdef",
        "elifndef",
        "else",
        "endif",
        "include",
        "include_next",
        "import",
        "embed",
        "define",
        "undef",
        "line",
        "error",
        "warning",
        "pragma",
        "ident",
        "sccs",
    ];

    pub(crate) fn from_name(s: &str) -> Option<Dir> {
        Dir::NAMES.iter().position(|n| *n == s).map(|i| Dir::ALL[i])
    }
}

/// The preprocessing record's kind of the conditional directive `d`.
fn cond_kind(d: Dir) -> CondKind {
    match d {
        Dir::If => CondKind::If,
        Dir::Ifdef => CondKind::Ifdef,
        Dir::Ifndef => CondKind::Ifndef,
        Dir::Elif => CondKind::Elif,
        Dir::Elifdef => CondKind::Elifdef,
        Dir::Elifndef => CondKind::Elifndef,
        Dir::Else => CondKind::Else,
        _ => CondKind::Endif,
    }
}

impl<'a> Preprocessor<'a, '_> {
    /// The directive name of identifier token `t`, if it is one.
    pub(crate) fn dir_of(&self, t: &PpTok) -> Option<Dir> {
        t.ident().and_then(|s| self.dirs.get(s, self.interner))
    }

    /// `#` at the start of a line was lexed from the top file frame
    /// (clang `HandleDirective`).
    #[allow(clippy::too_many_lines)]
    pub(crate) fn handle_directive(&mut self, hash: Token) {
        crate::profile::time!(t_directive_ns);
        crate::profile::count!(directives);
        self.dir_hash = hash.span.lo;
        self.note_directive_site(hash.span.lo);
        self.start_directive(hash.span.lo);
        // For include-guard detection: were tokens read before this
        // directive? (Its own tokens count as read from here on.)
        let read_before = self.cur_file_ref().is_none_or(|f| f.mi.read_any);
        let name = self.lex_unexpanded();
        let dir = self.dir_of(&name);
        // `-imacros` (clang's `tok::pp___include_macros`); not in the
        // directive table, which every unit interns.
        let imacros = dir.is_none()
            && name.ident().is_some_and(|s| self.interner.as_str(s) == "__include_macros");
        if self.opts.record_directives {
            let kind = ObservedDirectiveKind::from_dir_token(&name, dir, imacros);
            self.pending_dir_obs = Some((hash.span.lo, kind, true));
        }
        if self.modules.is_some() && self.include_depth == 0 {
            let exempt = matches!(name.kind(), TokKind::Eod | TokKind::PpNumber);
            self.note_unit_directive(hash.span.lo, dir, exempt);
        }
        if let Some((mname, mspan)) = self.in_args {
            if matches!(
                dir,
                Some(Dir::Include | Dir::Import | Dir::IncludeNext | Dir::Pragma | Dir::Embed)
            ) {
                let n = self.spelling(&name.tok).into_owned();
                self.emit(Diag::new(DiagId::pp_embedded_directive, name.tok.span).arg(n));
                self.emit(
                    Diag::new(DiagId::note_macro_expansion_here, mspan)
                        .arg(self.interner.as_str(mname)),
                );
                // This directive was rejected as embedded in a macro argument
                // and was NOT executed: record it as inactive so exact-path
                // directive sequence verification catches it.
                if let Some((_, _, active)) = &mut self.pending_dir_obs {
                    *active = false;
                }
                self.finish_directive();
                self.shadow_dropped_directive();
                if self.record.is_some() && dir != Some(Dir::Pragma) {
                    let kind = match dir {
                        Some(Dir::IncludeNext) => IncKind::IncludeNext,
                        Some(Dir::Import) => IncKind::Import,
                        Some(Dir::Embed) => IncKind::Embed,
                        _ => IncKind::Include,
                    };
                    let at = Span::empty(name.tok.span.hi);
                    let parent = self.cur_file_ref().map_or(u32::MAX, |f| f.rec_inc);
                    self.rec_inc_row(kind, self.dir_hash, at, None, u32::MAX, parent, u32::MAX);
                    self.rec_inc_end();
                }
                return;
            }
            self.emit(Diag::new(DiagId::pp_embedded_directive_ext, name.tok.span));
        }
        if self.opts.asm && !imacros && self.asm_passthrough(&name, dir) {
            // Text, not a directive: its tokens are output.
            self.rec_dir_start = Loc::INVALID;
            self.pending_dir_obs = None;
            self.asm_reinject(hash, name);
            return;
        }
        let mut is_line = false;
        let mut line_exp0 = u32::MAX;
        match name.kind() {
            TokKind::Eod => {}
            TokKind::PpNumber => {
                is_line = true;
                line_exp0 = self.rec_line_exp0();
                self.do_line_marker(name);
                self.shadow_line();
            }
            _ => match dir {
                Some(Dir::If) => self.do_if(name, read_before),
                Some(d @ (Dir::Ifdef | Dir::Ifndef)) => {
                    self.do_ifdef(name, d == Dir::Ifndef, read_before);
                }
                Some(d @ (Dir::Elif | Dir::Elifdef | Dir::Elifndef)) => self.do_elif(name, d),
                Some(Dir::Else) => self.do_else(name),
                Some(Dir::Endif) => self.do_endif(name),
                Some(d @ (Dir::Include | Dir::IncludeNext | Dir::Import)) => {
                    self.do_include(name, d);
                }
                Some(Dir::Embed) => self.do_embed(name),
                Some(Dir::Define) => {
                    crate::profile::time!(t_define_ns);
                    self.do_define();
                }
                Some(Dir::Undef) => self.do_undef(),
                Some(Dir::Line) => {
                    is_line = true;
                    line_exp0 = self.rec_line_exp0();
                    self.do_line();
                    self.shadow_line();
                }
                Some(Dir::Error) => self.do_error_warning(name, true),
                Some(Dir::Warning) => self.do_error_warning(name, false),
                Some(Dir::Pragma) => self.handle_pragma_directive(hash.span.lo, name),
                Some(Dir::Ident | Dir::Sccs) => self.do_ident(name),
                None if imacros => self.do_include_macros(name),
                None => {
                    self.emit(Diag::new(DiagId::pp_invalid_directive, name.tok.span));
                }
            },
        }
        self.finish_directive();
        if is_line && self.record.is_some() {
            self.rec_line_end(line_exp0);
        }
        if self.rec_inc != u32::MAX {
            self.rec_inc_end();
        }
    }

    fn rec_line_exp0(&self) -> u32 {
        match self.record.as_deref() {
            Some(r) if r.is_full() => r.exp_count(),
            _ => u32::MAX,
        }
    }

    fn rec_line_end(&mut self, exp0: u32) {
        let (hash, end) = (self.dir_hash, self.dir_end);
        if let Some(r) = self.record.as_deref_mut() {
            let ix = r.push_line_directive(hash, end);
            r.attach_line_reads(ix, exp0);
        }
    }

    /// While recording: the inclusion row of the directive being read ends
    /// where it finished, and receives the `Expanded` reads entered while its
    /// operand (and any `#embed` parameters) was expanded. Returns the local
    /// provenance of those expansions relative to the active scope (WP-5182).
    fn rec_inc_end(&mut self) -> crate::record::Provenance {
        let i = std::mem::replace(&mut self.rec_inc, u32::MAX);
        let exp0 = std::mem::replace(&mut self.rec_inc_exp0, u32::MAX);
        let end = self.dir_end;
        let interner = self.interner;
        if let Some(r) = self.record.as_deref_mut() {
            r.set_inc_end(i, end);
            return r.attach_inc_reads(i, exp0, interner);
        }
        crate::record::Provenance::EMPTY
    }

    /// While recording: the file range of a header name at `span` (a
    /// macro-expanded name: its invocation).
    pub(crate) fn rec_file_span(&self, span: Span) -> Span {
        if self.sm.is_macro_loc(span.lo) { self.sm.expansion_span(span.lo) } else { span }
    }

    /// While recording: the row of the inclusion directive being read
    /// (`#` at `hash`), named at `name` (a file range) as `written`
    /// (`None`: malformed). `name_exp` is the first expansion entered
    /// while reading the name, `parent` the includer's instance. The
    /// predefines' `#include` lines are `-include`s. Its end is set when
    /// the directive finishes (a header-unit import's by
    /// `module_directive`).
    #[allow(clippy::too_many_arguments)]
    fn rec_inc_row(
        &mut self,
        kind: IncKind,
        hash: Loc,
        name: Span,
        written: Option<&str>,
        name_exp: u32,
        parent: u32,
        exp0: u32,
    ) -> u32 {
        if self.record.is_none() {
            return u32::MAX;
        }
        let source = self.rec_source(hash);
        let kind =
            if !source.is_file() && kind == IncKind::Include { IncKind::CommandLine } else { kind };
        let base_prov = self.cur_base_prov();
        let enclosing_cond =
            self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec);
        let Some(r) = self.record.as_deref_mut() else { return u32::MAX };
        let i = r.inclusion(
            kind,
            source,
            hash,
            name,
            written.unwrap_or(""),
            name_exp,
            parent,
            base_prov,
            enclosing_cond,
        );
        if kind == IncKind::HeaderImport {
            self.rec_hu = i;
        } else {
            self.rec_inc = i;
        }
        self.rec_inc_exp0 = if i == u32::MAX { u32::MAX } else { exp0 };
        i
    }

    /// While recording: what became of inclusion row `i`.
    pub(crate) fn rec_inc_outcome(
        &mut self,
        i: u32,
        outcome: IncOutcome,
        file: Option<FileId>,
        lookup: Option<u32>,
    ) {
        let interner = self.interner;
        if let Some(r) = self.record.as_deref_mut() {
            r.set_inc_outcome(i, outcome, file, lookup, interner);
        }
    }

    /// While recording: the expansion count, and the instance holding the
    /// directive being read (for [`Self::rec_inc_row`]).
    pub(crate) fn rec_inc_start(&self) -> (u32, u32) {
        match self.record.as_deref() {
            Some(r) => (
                if r.is_full() { r.exp_count() } else { u32::MAX },
                self.cur_file_ref().map_or(u32::MAX, |f| f.rec_inc),
            ),
            None => (u32::MAX, u32::MAX),
        }
    }

    /// While recording: the row of an inclusion directive whose header
    /// name `ft` was read (`ok`: usable), `exp0` the expansion count before
    /// it.
    pub(crate) fn rec_inc_name(
        &mut self,
        kind: IncKind,
        ft: &PpTok,
        ok: bool,
        start: (u32, u32),
    ) -> u32 {
        let Some(r) = self.record.as_deref() else { return u32::MAX };
        let name_exp = if r.exp_count() > start.0 { start.0 } else { u32::MAX };
        let name = self.rec_file_span(ft.tok.span);
        let written = if ok { Some(self.spelling(&ft.tok).into_owned()) } else { None };
        let hash = if kind == IncKind::HeaderImport { self.rec_import_at } else { self.dir_hash };
        self.rec_inc_row(kind, hash, name, written.as_deref(), name_exp, start.1, start.0)
    }

    /// Whether the directive line `# name ...` of an assembler-with-cpp
    /// input is text, not a directive (clang `HandleDirective` under
    /// `AsmPreprocessor`): `name` is no directive (and not the end of the
    /// line), or a number outside the predefines buffer (`# 4` may be an
    /// assembler comment).
    fn asm_passthrough(&self, name: &PpTok, dir: Option<Dir>) -> bool {
        match name.kind() {
            TokKind::Eod => false,
            TokKind::PpNumber => {
                !matches!(self.frames.last(), Some(Frame::File(f)) if Some(f.file) == self.predef_file)
            }
            _ => dir.is_none(),
        }
    }

    /// Returns the `#`, `name` and the rest of the line to the token
    /// stream, macro-expanded as ordinary text (clang re-enters `#` and
    /// the token after it with expansion enabled).
    fn asm_reinject(&mut self, hash: Token, name: PpTok) {
        let mut toks = self.take_buf();
        toks.push(PpTok::new(hash));
        toks.push(name);
        loop {
            let t = self.lex_unexpanded();
            if matches!(t.kind(), TokKind::Eod | TokKind::Eof) {
                break;
            }
            toks.push(t);
        }
        self.finish_directive();
        self.push_stream(toks, false);
    }

    /// Reads the macro name of `#define` / `#undef` / `#ifdef` / ...
    /// (clang `ReadMacroName` + `CheckMacroName`). On failure the line is
    /// discarded and `None` returned.
    pub(crate) fn read_macro_name(&mut self, def_undef: bool) -> Option<(Symbol, PpTok)> {
        let t = self.lex_unexpanded();
        let id = match t.kind() {
            TokKind::Eod => DiagId::pp_macro_name_missing,
            TokKind::Identifier(s) => {
                let name = self.interner.as_str(s);
                // C has no operator names: `#define and &&` is `<iso646.h>`.
                if self.opts.c.is_none()
                    && let Some((_, op)) = OPERATOR_NAMES.iter().find(|(n, _)| *n == name)
                {
                    self.emit(
                        Diag::new(DiagId::pp_operator_macro_name, t.tok.span).arg(name).arg(op),
                    );
                    return Some((s, t));
                }
                if def_undef && s == self.syms.defined {
                    DiagId::pp_defined_macro_name
                } else {
                    return Some((s, t));
                }
            }
            _ => DiagId::pp_macro_name_not_identifier,
        };
        self.emit(Diag::new(id, t.tok.span));
        self.finish_directive();
        None
    }

    /// Diagnoses extra tokens before the end of the directive (clang
    /// `CheckEndOfDirective`) and discards them. `expand`: lex with macro
    /// expansion (as clang does after `#include`).
    pub(crate) fn check_eod(&mut self, dir: &str, expand: bool) {
        let mut t = if expand { self.lex() } else { self.lex_unexpanded() };
        while t.kind() == TokKind::Comment {
            t = self.lex_unexpanded();
        }
        if !t.is_eod_or_eof() {
            self.emit(Diag::new(DiagId::pp_expected_eol, t.tok.span).arg(dir));
        }
        self.finish_directive();
    }

    /// The text of the rest of the directive line after `name`, with
    /// line splices removed and leading spaces trimmed (clang
    /// `ReadToEndOfLine` for `#error` / `#warning`). Consumes the line.
    pub(crate) fn rest_of_line_text(&mut self, name: &PpTok) -> String {
        let src: &'a str = match self.sm.offset_of(name.tok.span.hi) {
            Some((f, off)) => self.sm.text(f).get(off as usize..).unwrap_or(""),
            None => "",
        };
        let b = src.as_bytes();
        let mut out = String::new();
        let mut i = 0;
        let mut seg = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => {
                    // A splice: backslash, horizontal whitespace, newline.
                    let mut j = i + 1;
                    while j < b.len() && matches!(b[j], b' ' | b'\t' | b'\x0b' | b'\x0c') {
                        j += 1;
                    }
                    let nl = match b.get(j) {
                        Some(b'\n') => {
                            if b.get(j + 1) == Some(&b'\r') {
                                2
                            } else {
                                1
                            }
                        }
                        Some(b'\r') => {
                            if b.get(j + 1) == Some(&b'\n') {
                                2
                            } else {
                                1
                            }
                        }
                        _ => 0,
                    };
                    if nl == 0 {
                        i += 1;
                        continue;
                    }
                    out.push_str(&src[seg..i]);
                    i = j + nl;
                    seg = i;
                }
                b'\n' | b'\r' => break,
                _ => i += 1,
            }
        }
        out.push_str(&src[seg..i]);
        let old = std::mem::replace(&mut self.quiet_lex, true);
        self.finish_directive();
        self.quiet_lex = old;
        let trimmed = out.trim_start_matches(' ');
        if trimmed.len() == out.len() { out } else { trimmed.to_string() }
    }

    /// `#error` / `#warning` ([cpp.error]).
    fn do_error_warning(&mut self, name: PpTok, error: bool) {
        let msg = self.rest_of_line_text(&name);
        if self.modules.as_ref().is_some_and(|m| m.opts.scan) {
            // As clang-scan-deps, whose source minimizer drops `#error`
            // and `#warning` (spec/modules.md §11.9).
            return;
        }
        let id = if error { DiagId::pp_error_directive } else { DiagId::pp_warning_directive };
        self.emit(Diag::new(id, name.tok.span).arg(msg));
    }

    /// How clang prints a token kind in a diagnostic (`'+'`,
    /// `identifier`, `<numeric_constant>`, ...).
    pub(crate) fn tok_desc(t: &Token) -> String {
        let enc = |e: Encoding| match e {
            Encoding::Ordinary => "",
            Encoding::Wide => "wide_",
            Encoding::Utf8 => "utf8_",
            Encoding::Utf16 => "utf16_",
            Encoding::Utf32 => "utf32_",
        };
        match t.kind {
            TokKind::Punct(p) => format!("'{}'", p.as_str()),
            TokKind::Identifier(_) => "identifier".to_string(),
            TokKind::PpNumber => "<numeric_constant>".to_string(),
            TokKind::CharLit(e) => format!("<{}char_constant>", enc(e)),
            TokKind::StringLit(e) | TokKind::RawStringLit(e) => {
                format!("<{}string_literal>", enc(e))
            }
            TokKind::HeaderName => "<header_name>".to_string(),
            TokKind::Eod => "<eod>".to_string(),
            TokKind::Eof => "<eof>".to_string(),
            TokKind::Comment => "<comment>".to_string(),
            TokKind::Other(_) | TokKind::Unknown => "<unknown>".to_string(),
        }
    }

    /// `#define` ([cpp.replace], clang `HandleDefineDirective`).
    fn do_define(&mut self) {
        let Some((name, ntok)) = self.read_macro_name(true) else { return };
        let old_scope = self.va_scope;
        let def = self.read_definition(name, &ntok);
        self.va_scope = old_scope;
        let Some(def) = def else {
            if let Some(r) = self.record.as_deref_mut()
                && r.is_full()
            {
                r.pending_params.clear();
            }
            return;
        };
        // clang skips the redefinition checks in a system header when its
        // warnings are suppressed anyway (`-Wsystem-headers` keeps them).
        let in_system = self.cur_file_ref().is_some_and(|f| f.system);
        let check_redefinition = !(in_system && self.suppress_system_warnings());
        if check_redefinition && self.enabled(DiagId::pp_macro_redefined) {
            self.note_header_macro_read(name, true);
        }
        self.note_header_macro_write(name);
        if check_redefinition && let Some(old) = self.macros.get_rc(name).cloned() {
            if self.is_language_builtin(&old) {
                self.emit(Diag::new(DiagId::pp_builtin_macro_redefined, ntok.tok.span));
            } else if !old.allow_redef.get() && !self.identical(&old, &def) {
                self.emit(
                    Diag::new(DiagId::pp_macro_redefined, def.name_span)
                        .arg(self.interner.as_str(name))
                        .note(DiagId::note_previous_definition, old.name_span),
                );
            }
        }
        let def = Arc::new(def);
        self.callbacks.macro_defined(name, &def);
        if self.opts.dump_defines {
            self.queue(Marker::Define { def: Arc::clone(&def) });
        }
        self.note_macro_change(name, Some(&def), def.name_span.lo);
        self.record_macro_event(name, Some(&def), def.name_span.lo);
        if self.rec_full() {
            self.rec_define(&def);
        }
        let old = self.macros.map.insert(name, Arc::clone(&def));
        if self.record.is_some() {
            self.record_live_cond_scope_macro(name, old.as_deref(), Some(&def));
        }
        self.shadow_define(name, old);
    }

    /// Where the definition or `#undef` at `loc` came from (spec/pp.md
    /// "Preprocessing record").
    fn rec_source(&self, loc: Loc) -> DefSource {
        let Some((f, off)) = self.sm.offset_of(loc) else { return DefSource::File };
        if self.sm.file_name(f) != "<built-in>" || !self.sm.is_virtual(f) {
            return if self.cur_file_ref().is_some_and(|cf| cf.forced_include) {
                DefSource::ForcedInclude
            } else {
                DefSource::File
            };
        }
        let tail = self.record.as_deref().and_then(|r| r.predef_tail);
        if tail.is_some_and(|(b, t)| b == f && off >= t)
            || self.sm.presumed_line_col(loc).is_some_and(|p| p.file_name == "<command line>")
        {
            DefSource::CommandLine
        } else {
            DefSource::Predefined
        }
    }

    /// Inherited base provenance of the current file frame (HIGH-B).
    fn cur_base_prov(&self) -> crate::record::Provenance {
        self.cur_file_ref().map_or(crate::record::Provenance::EMPTY, |f| f.base_prov)
    }

    /// Records the definition `def` that the `#define` being read makes.
    fn rec_define(&mut self, def: &Arc<MacroDef>) {
        let mut source = self.rec_source(def.name_span.lo);
        let hash = self.dir_hash;
        let old = self.macros.get_rc(def.name).cloned();
        // WP-3963: an identical `-D` redefinition of an active predefined
        // macro preserves `DefSource::Predefined` provenance.
        if source == DefSource::CommandLine
            && let Some(prev) = old.as_ref()
            && self.record.as_deref().is_some_and(|r| {
                r.def_of(prev).is_some_and(|d| r.def(d).source == DefSource::Predefined)
            })
            && self.identical(prev, def)
        {
            source = DefSource::Predefined;
        }
        let base_prov = self.cur_base_prov();
        let enclosing_cond =
            self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec);
        let interner = self.interner;
        if let Some(r) = self.record.as_deref_mut() {
            let end = std::mem::take(&mut r.pending_end);
            r.define(def, old.as_ref(), source, hash, end, base_prov, enclosing_cond, interner);
        }
    }

    /// clang `isLanguageDefinedBuiltin`.
    fn is_language_builtin(&self, d: &MacroDef) -> bool {
        if d.builtin.is_some() {
            return true;
        }
        let in_builtin = self
            .sm
            .offset_of(d.name_span.lo)
            .is_some_and(|(f, _)| self.sm.file_name(f) == "<built-in>");
        if !in_builtin {
            return false;
        }
        let n = self.interner.as_str(d.name);
        n.starts_with("__STDC") || n == "__cplusplus" || n.starts_with("__cpp")
    }

    /// clang `MacroInfo::isIdenticalTo` (lexical): [cpp.replace]/2.
    fn identical(&self, a: &MacroDef, b: &MacroDef) -> bool {
        if a.body.len() != b.body.len()
            || a.params != b.params
            || a.function_like != b.function_like
            || a.variadic != b.variadic
            || a.named_variadic != b.named_variadic
        {
            return false;
        }
        for (i, (x, y)) in a.body.iter().zip(b.body.iter()).enumerate() {
            if x.tok.kind != y.tok.kind {
                return false;
            }
            if i != 0
                && (x.has(TokFlags::START_OF_LINE) != y.has(TokFlags::START_OF_LINE)
                    || x.has(TokFlags::LEADING_SPACE) != y.has(TokFlags::LEADING_SPACE))
            {
                return false;
            }
            if x.ident().is_some() {
                continue;
            }
            if self.spelling(&x.tok) != self.spelling(&y.tok) {
                return false;
            }
        }
        true
    }

    /// `#undef` ([cpp.scope], clang `HandleUndefDirective`).
    fn do_undef(&mut self) {
        let Some((name, ntok)) = self.read_macro_name(true) else { return };
        self.check_eod("undef", false);
        self.note_header_macro_write(name);
        let old = self.macros.get_rc(name).cloned();
        if self.rec_full() {
            let source = self.rec_source(ntok.tok.span.lo);
            let hash = self.dir_hash;
            let base_prov = self.cur_base_prov();
            let enclosing_cond =
                self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec);
            let interner = self.interner;
            if let Some(r) = self.record.as_deref_mut() {
                r.undef(
                    name,
                    hash,
                    ntok.tok.span.lo,
                    source,
                    old.as_ref(),
                    base_prov,
                    enclosing_cond,
                    interner,
                );
            }
        }
        self.callbacks.macro_undefined(name, ntok.tok.span, old.as_deref());
        if self.opts.dump_defines {
            self.queue(Marker::Undef { span: ntok.tok.span, name });
        }
        if let Some(old) = old {
            if self.is_language_builtin(&old) {
                self.emit(Diag::new(DiagId::pp_builtin_macro_undefined, ntok.tok.span));
            }
            self.macros.map.remove(&name);
            if self.record.is_some() {
                self.record_live_cond_scope_macro(name, Some(&old), None);
            }
            self.note_macro_change(name, None, ntok.tok.span.lo);
            self.record_macro_event(name, None, ntok.tok.span.lo);
            self.shadow_define(name, Some(old));
        } else {
            if self.record.is_some() {
                self.record_live_cond_scope_macro(name, None, None);
            }
            self.shadow_define(name, None);
        }
    }

    /// Reads a `#define`'s parameter list and replacement list (clang
    /// `ReadOptionalMacroParameterListAndBody`). `None`: an error was
    /// reported; the rest of the line is discarded by the caller.
    fn read_definition(&mut self, name: Symbol, ntok: &PpTok) -> Option<MacroDef> {
        let mut params: Vec<Symbol> = Vec::new();
        let mut function_like = false;
        let (mut variadic, mut named_variadic) = (false, false);
        let mut tok = self.lex_unexpanded();
        if tok.kind() == TokKind::Eod {
        } else if tok.has(TokFlags::LEADING_SPACE) {
            tok.set_flag(TokFlags::LEADING_SPACE, false);
        } else if tok.is_punct(Punct::LParen) {
            function_like = true;
            if !self.read_params(&mut params, &mut variadic, &mut named_variadic) {
                return None;
            }
            if variadic && !named_variadic {
                self.va_scope = true;
            }
            tok = self.lex_unexpanded();
        } else {
            self.emit(Diag::new(DiagId::pp_missing_whitespace_after_name, tok.tok.span));
        }
        // A pooled buffer: the definition keeps an exact-size copy, so the
        // growth of the buffer is paid once, not per `#define`.
        let mut body = self.take_buf();
        let mut has_comma_paste = false;
        let eol = if function_like {
            self.read_fn_body(tok, &params, &mut body, &mut has_comma_paste)?
        } else {
            while tok.kind() != TokKind::Eod {
                body.push(tok);
                tok = self.lex_unexpanded();
            }
            tok.tok.span.lo
        };
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
        {
            r.pending_end = eol;
        }
        if let Some(first) = body.first()
            && first.is_punct(Punct::HashHash)
        {
            self.emit(Diag::new(DiagId::pp_paste_at_edge, first.tok.span).arg(0));
            return None;
        }
        if let Some(last) = body.last()
            && last.is_punct(Punct::HashHash)
        {
            self.emit(Diag::new(DiagId::pp_paste_at_edge, last.tok.span).arg(1));
            return None;
        }
        let (def_start, def_len, rel) = match (body.first(), body.last()) {
            (Some(f), Some(l)) => {
                let start = f.tok.span.lo;
                let rel: Box<[(u32, u32)]> = body
                    .iter()
                    .map(|t| {
                        let lo = self.loc_diff(start, t.tok.span.lo).unwrap_or(0);
                        let hi = self.loc_diff(start, t.tok.span.hi).unwrap_or(lo);
                        (lo, hi)
                    })
                    .collect();
                (start, self.loc_diff(start, l.tok.span.hi).unwrap_or(0), rel)
            }
            _ => (ntok.tok.span.lo, 0, Box::default()),
        };
        let boxed: Box<[PpTok]> = body.as_slice().into();
        self.give_buf(body);
        Some(MacroDef {
            name,
            name_span: ntok.tok.span,
            params: params.into_boxed_slice(),
            function_like,
            variadic,
            named_variadic,
            body: boxed,
            rel,
            def_start,
            def_len,
            builtin: None,
            enabled: Flag::new(true),
            used: Flag::new(false),
            allow_redef: Flag::new(false),
        })
    }

    /// The parameter list after `(` (clang `ReadMacroParameterList`).
    fn read_params(
        &mut self,
        params: &mut Vec<Symbol>,
        variadic: &mut bool,
        named: &mut bool,
    ) -> bool {
        loop {
            let t = self.lex_unexpanded();
            match t.kind() {
                TokKind::Punct(Punct::RParen) => {
                    if params.is_empty() {
                        return true;
                    }
                    self.emit(Diag::new(DiagId::pp_expected_ident_in_params, t.tok.span));
                    return false;
                }
                TokKind::Punct(Punct::Ellipsis) => {
                    let r = self.lex_unexpanded();
                    if !r.is_punct(Punct::RParen) {
                        self.emit(Diag::new(DiagId::pp_missing_rparen_in_params, r.tok.span));
                        return false;
                    }
                    params.push(self.syms.va_args);
                    if let Some(r) = self.record.as_deref_mut()
                        && r.is_full()
                    {
                        r.pending_params.push(t.tok.span.lo);
                    }
                    *variadic = true;
                    return true;
                }
                TokKind::Eod => {
                    self.emit(Diag::new(DiagId::pp_missing_rparen_in_params, t.tok.span));
                    return false;
                }
                TokKind::Identifier(s) => {
                    if params.contains(&s) {
                        self.emit(
                            Diag::new(DiagId::pp_duplicate_param, t.tok.span)
                                .arg(self.interner.as_str(s)),
                        );
                        return false;
                    }
                    params.push(s);
                    if let Some(r) = self.record.as_deref_mut()
                        && r.is_full()
                    {
                        r.pending_params.push(t.tok.span.lo);
                    }
                    let n = self.lex_unexpanded();
                    match n.kind() {
                        TokKind::Punct(Punct::RParen) => return true,
                        TokKind::Punct(Punct::Comma) => {}
                        TokKind::Punct(Punct::Ellipsis) => {
                            self.emit(Diag::new(DiagId::pp_named_variadic, n.tok.span));
                            let r = self.lex_unexpanded();
                            if !r.is_punct(Punct::RParen) {
                                self.emit(Diag::new(
                                    DiagId::pp_missing_rparen_in_params,
                                    r.tok.span,
                                ));
                                return false;
                            }
                            *variadic = true;
                            *named = true;
                            return true;
                        }
                        _ => {
                            self.emit(Diag::new(DiagId::pp_expected_comma_in_params, n.tok.span));
                            return false;
                        }
                    }
                }
                _ => {
                    self.emit(Diag::new(DiagId::pp_invalid_token_in_params, t.tok.span));
                    return false;
                }
            }
        }
    }

    /// The replacement list of a function-like macro: `#` operands,
    /// `__VA_OPT__` structure, GNU comma pasting ([cpp.replace.general],
    /// [cpp.stringize], [cpp.subst]/3). Returns the end of the line.
    fn read_fn_body(
        &mut self,
        mut tok: PpTok,
        params: &[Symbol],
        body: &mut Vec<PpTok>,
        comma_paste: &mut bool,
    ) -> Option<Loc> {
        // Unmatched `(` of an open `__VA_OPT__` (innermost last).
        let mut va: Vec<Span> = Vec::new();
        let mut last = tok;
        while tok.kind() != TokKind::Eod {
            last = tok;
            if tok.is_punct(Punct::HashHash) {
                let next = self.lex_unexpanded();
                if next.kind() == TokKind::Eod {
                    body.push(tok);
                    tok = next;
                    break;
                }
                if next.ident() == Some(self.syms.va_args)
                    && body.last().is_some_and(|t| t.is_punct(Punct::Comma))
                {
                    *comma_paste = true;
                }
                body.push(tok);
                tok = next;
                continue;
            }
            if tok.is_punct(Punct::Hash) {
                let next = self.lex_unexpanded();
                let is_va_opt = next.ident() == Some(self.syms.va_opt);
                if !is_va_opt && !next.ident().is_some_and(|s| params.contains(&s)) {
                    // Assembler-with-cpp: `#` is often a comment or an
                    // immediate there; it stays an ordinary token (clang
                    // `ReadMacroDefinition`).
                    if self.opts.asm && next.kind() != TokKind::Eod {
                        // An unknown token, as clang's, so that the
                        // printer does not indent it as a `#`.
                        let mut hash = tok;
                        hash.tok.kind = TokKind::Unknown;
                        body.push(hash);
                        tok = next;
                        continue;
                    }
                    self.emit(Diag::new(DiagId::pp_hash_not_followed_by_param, next.tok.span));
                    return None;
                }
                body.push(tok);
                if is_va_opt {
                    tok = next;
                } else {
                    body.push(next);
                    tok = self.lex_unexpanded();
                }
                continue;
            }
            body.push(tok);
            if tok.ident() == Some(self.syms.va_opt) {
                if !va.is_empty() {
                    self.emit(Diag::new(DiagId::pp_va_opt_nested, tok.tok.span));
                    return None;
                }
                let lp = self.lex_unexpanded();
                if !lp.is_punct(Punct::LParen) {
                    self.emit(Diag::new(DiagId::pp_va_opt_missing_lparen, lp.tok.span));
                    return None;
                }
                body.push(lp);
                va.push(lp.tok.span);
                tok = self.lex_unexpanded();
                if tok.is_punct(Punct::HashHash) {
                    self.emit(Diag::new(DiagId::pp_paste_at_va_opt_edge, tok.tok.span).arg(0));
                    return None;
                }
                continue;
            }
            if !va.is_empty() {
                if tok.is_punct(Punct::RParen) {
                    va.pop();
                    if va.is_empty()
                        && body.len() >= 2
                        && body[body.len() - 2].is_punct(Punct::HashHash)
                    {
                        self.emit(Diag::new(DiagId::pp_paste_at_va_opt_edge, tok.tok.span).arg(1));
                        return None;
                    }
                } else if tok.is_punct(Punct::LParen) {
                    va.push(tok.tok.span);
                }
            }
            tok = self.lex_unexpanded();
        }
        if let Some(&open) = va.last() {
            self.emit(
                Diag::new(DiagId::pp_expected_after, tok.tok.span)
                    .arg(Self::tok_desc(&last.tok))
                    .arg("')'")
                    .with_note(Diag::new(DiagId::note_matching, open).arg("'('")),
            );
            return None;
        }
        Some(tok.tok.span.lo)
    }
}

/// How many leading `#if` tokens [`IfCx`] records for guard detection.
const IF_REC: usize = 8;

/// The [`IfContext`] the core hands to the [`IfEvaluator`].
struct IfCx<'p, 'a, 'd> {
    pp: &'p mut Preprocessor<'a, 'd>,
    /// For an `#embed` parameter expression: the parenthesis depth; the
    /// `)` closing depth 0 reads as `Eod`.
    paren: Option<u32>,
    /// The token that ended a parameter expression (`)` or `Eod`).
    end: Option<Token>,
    /// `defined` was evaluated.
    used_defined: bool,
    /// The first tokens read (for `#if !defined(X)` guard detection).
    rec: [Token; IF_REC],
    /// How many of `rec` are filled; `None` once more than
    /// [`IF_REC`] tokens were read.
    rec_len: Option<usize>,
    /// While recording: the end of the line was read.
    saw_end: bool,
    /// While recording: the last identifier `next_unexpanded` returned
    /// (the operand of `defined`).
    last_name: Loc,
    /// Local Boolean `__has_include*` guard proof masks reported by `IfEval`
    /// (WP-5183).
    guard_true: u64,
    guard_false: u64,
}

impl<'p, 'a, 'd> IfCx<'p, 'a, 'd> {
    fn new(pp: &'p mut Preprocessor<'a, 'd>, paren: bool) -> Self {
        IfCx {
            pp,
            paren: paren.then_some(0),
            end: None,
            used_defined: false,
            rec: [crate::preprocessor::eof_tok(Span::INVALID); IF_REC],
            rec_len: Some(0),
            saw_end: false,
            last_name: Loc::INVALID,
            guard_true: 0,
            guard_false: 0,
        }
    }

    /// While recording: the token `t` was read with expansion. An
    /// identifier other than `defined`, an operator name and `true` /
    /// `false` is left after expansion: a `Left` read.
    fn rec_next(&mut self, t: &Token) {
        match t.kind {
            TokKind::Eod | TokKind::Eof => self.saw_end = true,
            TokKind::Identifier(s) if s != self.pp.syms.defined => {
                let pp = &mut *self.pp;
                let name = pp.interner.as_str(s);
                let cxx = pp.opts.c.is_none();
                if cxx && OPERATOR_NAMES.iter().any(|(n, _)| *n == name) {
                    return;
                }
                if pp.opts.c.is_none_or(|c| c >= kiln_lex::CStd::C23)
                    && matches!(name, "true" | "false")
                {
                    return;
                }
                let d = pp.macros.get_rc(s).cloned();
                pp.shadow_read(s, t.span.lo, true);
                if let Some(r) = pp.record.as_deref_mut() {
                    r.read(true, t.span.lo, s, d.as_ref());
                }
            }
            _ => {}
        }
    }

    /// The `X` if the tokens read were exactly `!defined X` or
    /// `!defined(X)`, possibly parenthesized, none from a macro expansion
    /// (clang's `DefinedTracker::NotDefinedMacro` with no
    /// `DidMacroExpansion`).
    fn ifndef_macro(&self) -> Option<Symbol> {
        let rec = self.rec.get(..self.rec_len?)?;
        let (last, rest) = rec.split_last()?;
        if last.kind != TokKind::Eod || rest.iter().any(|t| self.pp.sm.is_macro_loc(t.span.lo)) {
            return None;
        }
        let mut depth = 0i32;
        let mut core = [TokKind::Eod; IF_REC];
        let mut n = 0;
        for t in rest {
            match t.kind {
                TokKind::Punct(Punct::LParen) => depth += 1,
                TokKind::Punct(Punct::RParen) => depth -= 1,
                k => {
                    core[n] = k;
                    n += 1;
                }
            }
            if depth < 0 {
                return None;
            }
        }
        match &core[..n] {
            [TokKind::Punct(Punct::Exclaim), TokKind::Identifier(d), TokKind::Identifier(x)]
                if depth == 0 && *d == self.pp.syms.defined =>
            {
                Some(*x)
            }
            _ => None,
        }
    }

    fn record(&mut self, t: Token) -> Token {
        if let Some(n) = self.rec_len {
            if let Some(slot) = self.rec.get_mut(n) {
                *slot = t;
                self.rec_len = Some(n + 1);
            } else {
                self.rec_len = None;
            }
        }
        t
    }

    fn filter(&mut self, t: Token) -> Token {
        let Some(depth) = self.paren.as_mut() else { return t };
        match t.kind {
            TokKind::Punct(Punct::LParen) => *depth += 1,
            TokKind::Punct(Punct::RParen) if *depth == 0 => {
                self.end = Some(t);
                return Token { kind: TokKind::Eod, span: t.span, flags: TokFlags::empty() };
            }
            TokKind::Punct(Punct::RParen) => *depth -= 1,
            TokKind::Eod | TokKind::Eof => self.end = Some(t),
            _ => {}
        }
        t
    }

    fn ended(&self) -> Option<Token> {
        self.end.map(|e| Token { kind: TokKind::Eod, span: e.span, flags: TokFlags::empty() })
    }
}

impl IfContext for IfCx<'_, '_, '_> {
    fn next(&mut self) -> Token {
        if let Some(e) = self.ended() {
            return e;
        }
        let t = self.pp.lex().tok;
        if self.pp.rec_full() {
            self.rec_next(&t);
        }
        let t = self.record(t);
        self.filter(t)
    }

    fn next_unexpanded(&mut self) -> Token {
        if let Some(e) = self.ended() {
            return e;
        }
        let t = self.pp.lex_unexpanded().tok;
        if self.pp.rec_full() {
            match t.kind {
                TokKind::Eod | TokKind::Eof => self.saw_end = true,
                TokKind::Identifier(_) => self.last_name = t.span.lo,
                _ => {}
            }
        }
        let t = self.record(t);
        self.filter(t)
    }

    fn is_defined(&mut self, name: Symbol) -> bool {
        self.pp.note_header_macro_read(name, false);
        if self.pp.rec_full() {
            let d = self.pp.macros.get_rc(name).cloned();
            let at = std::mem::replace(&mut self.last_name, Loc::INVALID);
            self.pp.shadow_read(name, at, false);
            if let Some(r) = self.pp.record.as_deref_mut() {
                r.read(false, at, name, d.as_ref());
            }
        }
        self.used_defined = true;
        match self.pp.macros.get(name) {
            Some(d) => {
                d.used.set(true);
                true
            }
            None => false,
        }
    }

    fn spelling(&self, tok: &Token) -> String {
        self.pp.spelling(tok).into_owned()
    }

    fn interner(&self) -> &Interner {
        self.pp.interner
    }

    fn source_manager(&self) -> &SourceManager {
        self.pp.sm
    }

    fn emit(&mut self, diag: Diag) {
        self.pp.emit(diag);
    }

    fn is_enabled(&self, id: DiagId) -> bool {
        self.pp.enabled(id)
    }

    fn std(&self) -> Std {
        self.pp.opts.std
    }

    fn char8(&self) -> bool {
        // C23's `u8'x'` is an `unsigned char` (C23 6.4.4.5): unsigned in
        // `#if` like a `char8_t`.
        let default = match self.pp.opts.c {
            Some(c) => c >= kiln_lex::CStd::C23,
            None => self.pp.opts.std >= Std::Cxx20,
        };
        self.pp.opts.char8.unwrap_or(default)
    }

    fn clang19_escapes(&self) -> bool {
        self.pp.opts.clang19_escapes
    }

    fn c(&self) -> Option<kiln_lex::CStd> {
        self.pp.opts.c
    }

    fn undef_prefixes(&self) -> &[String] {
        self.pp.diags.undef_prefixes()
    }

    fn has_include_guard(&self, tok: &Token) -> Option<u8> {
        if self.pp.if_guard_locs.is_empty() {
            return None;
        }
        let mut loc = tok.span.lo;
        while let Some(info) = self.pp.sm.expansion_info(loc) {
            if matches!(info.kind, ExpansionKind::MacroArg) {
                let off = loc.to_raw().saturating_sub(info.base.to_raw());
                loc = info.spelling.with_offset(off);
            } else {
                break;
            }
        }
        self.pp.if_guard_locs.iter().find_map(|&(l, idx)| (l == loc).then_some(idx))
    }

    fn report_include_guards(&mut self, must_true: u64, must_false: u64) {
        self.guard_true = must_true;
        self.guard_false = must_false;
    }
}

/// Folds a previous branch's `current_false` guards into its `prior_false` list
/// when moving to the next `#elif` or `#else` branch of the same conditional
/// (WP-5183).
fn fold_prior_false(prev: Option<Box<CondGuards>>) -> Vec<IncludeGuardAtom> {
    let Some(mut g) = prev else { return Vec::new() };
    for atom in g.current_false {
        if !g.prior_false.contains(&atom) {
            g.prior_false.push(atom);
        }
    }
    g.prior_false
}

impl Preprocessor<'_, '_> {
    /// Evaluates the rest of the directive line as a `#if` expression and
    /// finishes the directive (clang `EvaluateDirectiveExpression`; macro
    /// expansion is on even inside macro arguments).
    pub(crate) fn eval_if(&mut self) -> bool {
        crate::profile::time!(t_if_ns);
        crate::profile::count!(if_evals);
        let old_de = std::mem::replace(&mut self.disable_expand, false);
        let old_pi = std::mem::replace(&mut self.parsing_if, true);
        let old_q = std::mem::replace(&mut self.quiet_lex, false);
        let mut ev = self.evaluator.take();
        let mut nested = self.nested_eval;
        self.if_guard_atoms.clear();
        self.if_guard_locs.clear();
        self.if_guard_result = None;
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
        {
            r.begin_reads();
        }
        let v = {
            let mut cx = IfCx::new(self, false);
            let v = match ev.as_mut() {
                Some(e) => e.eval(&mut cx),
                // Only while the installed evaluator runs (it is taken):
                // an `#if` inside one cannot start, so this is a nested
                // expression's evaluator (see `embed_int`).
                None => nested.eval(&mut cx),
            };
            let ndef = cx.ifndef_macro();
            cx.pp.if_ndef = ndef;
            if cx.guard_true != 0 || cx.guard_false != 0 {
                let guards = crate::guard_proof::materialize_guards(
                    &cx.pp.if_guard_atoms,
                    cx.guard_true,
                    cx.guard_false,
                );
                if !guards.0.is_empty() || !guards.1.is_empty() {
                    cx.pp.if_guard_result = Some(guards);
                }
            }
            cx.pp.if_guard_atoms.clear();
            cx.pp.if_guard_locs.clear();
            // The evaluator returned before the end of the line: an error
            // cut the condition off.
            let partial = !cx.saw_end;
            if let Some(r) = cx.pp.record.as_deref_mut()
                && r.is_full()
            {
                r.end_reads(partial);
            }
            v
        };
        if self.evaluator.is_none() {
            self.evaluator = ev;
        }
        self.finish_directive();
        self.parsing_if = old_pi;
        self.disable_expand = old_de;
        self.quiet_lex = old_q;
        v
    }

    /// Registers a literal-operand `__has_include*` result token `loc` for the
    /// active `#if` / `#elif` expression (WP-5183).
    pub(crate) fn register_if_guard_atom(&mut self, loc: Loc, atom: IncludeGuardAtom) {
        if !self.parsing_if || self.record.is_none() {
            return;
        }
        let idx = if let Some(i) = self.if_guard_atoms.iter().position(|a| a == &atom) {
            i
        } else {
            if self.if_guard_atoms.len() >= 64 {
                return;
            }
            let i = self.if_guard_atoms.len();
            self.if_guard_atoms.push(atom);
            i
        };
        self.if_guard_locs.push((loc, idx as u8));
    }

    /// Runs the read-only macro-free syntactic guard proof on an unevaluated
    /// `#if` / `#elif` condition slice (WP-5183).
    fn unevaluated_if_guards(
        &self,
        cond_start: Loc,
    ) -> (Vec<IncludeGuardAtom>, Vec<IncludeGuardAtom>) {
        if !cond_start.is_valid() || !self.dir_end.is_valid() || self.dir_end <= cond_start {
            return (Vec::new(), Vec::new());
        }
        let Some(text) = self.sm.span_text(Span::new(cond_start, self.dir_end)) else {
            return (Vec::new(), Vec::new());
        };
        let has_inc_ok = self
            .interner
            .get("__has_include")
            .and_then(|s| self.macros.get(s))
            .is_some_and(MacroDef::is_builtin);
        let has_inc_next_ok = self
            .interner
            .get("__has_include_next")
            .and_then(|s| self.macros.get(s))
            .is_some_and(MacroDef::is_builtin);
        let includer = self.includer();
        let lookup_from = self.cur_file_ref().and_then(|f| f.lookup);
        crate::guard_proof::parse_unevaluated_if_guards(
            text,
            self.opts.c.is_none(),
            has_inc_ok,
            has_inc_next_ok,
            includer,
            lookup_from,
        )
    }

    /// True iff an enclosing open conditional in the current file locally
    /// requires a positive `__has_include` (for `#include`) or
    /// `__has_include_next` (for `#include_next`) with the exact same literal
    /// operand and search start (WP-5183).
    fn is_guarded_by_has_include(
        &self,
        kind: IncKind,
        written: &str,
        includer: Option<FileId>,
        lookup_from: Option<u32>,
    ) -> bool {
        let next = match kind {
            IncKind::Include => false,
            IncKind::IncludeNext => true,
            _ => return false,
        };
        let Some(f) = self.cur_file_ref() else { return false };
        let matches = |a: &IncludeGuardAtom| {
            a.next == next
                && a.includer == includer
                && a.lookup_from == lookup_from
                && a.written.as_ref() == written
        };
        f.cond_guards
            .iter()
            .flatten()
            .any(|cg| cg.current_required.iter().any(matches) || cg.prior_false.iter().any(matches))
    }

    fn push_cond(&mut self, c: Cond, guards: Option<Box<CondGuards>>) {
        if let Some(f) = self.cur_file() {
            f.conds.push(c);
            f.cond_guards.push(guards);
        }
    }

    fn pop_cond(&mut self) -> Option<(Cond, Option<Box<CondGuards>>)> {
        self.cur_file().and_then(|f| {
            let c = f.conds.pop()?;
            let g = f.cond_guards.pop().flatten();
            Some((c, g))
        })
    }

    /// Include-guard detection for a conditional directive at the top
    /// level of the file: `guard` is the controlling macro it may
    /// introduce (`#ifndef X` / `#if !defined(X)` with `X` undefined and
    /// no tokens before).
    /// `rec` is the opener's row in the preprocessing record.
    fn mi_enter(&mut self, guard: Option<Symbol>, rec: u32) {
        if let Some(f) = self.cur_file()
            && f.conds.is_empty()
        {
            match guard {
                Some(m) => f.mi.enter_ifndef(m, rec),
                None => f.mi.invalidate(),
            }
        }
    }

    fn pop_cond_scope(&mut self, scope: u32) {
        if scope != 0
            && let Some(r) = self.record.as_deref_mut()
        {
            r.pop_scope(scope);
        }
    }

    /// While recording: the row of the conditional directive just finished
    /// (its `#` at `hash`, its name `name`); `prev` is its conditional's
    /// latest row (`u32::MAX` for an opener or a stray directive). Returns
    /// `(row_ix, scope_id)` where `scope_id != 0` when `push_scope` is true
    /// and the row carries non-empty local provenance (WP-5182).
    fn rec_cond(
        &mut self,
        kind: CondKind,
        outcome: CondOutcome,
        hash: Loc,
        name: &PpTok,
        prev: u32,
        push_scope: bool,
    ) -> (u32, u32) {
        if self.record.is_none() {
            return (u32::MAX, 0);
        }
        let end = self.dir_end;
        // The innermost open conditional's latest row holds an opener.
        let outer = if kind.is_opener() {
            self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec)
        } else {
            u32::MAX
        };
        let base_prov = self.cur_base_prov();
        let interner = self.interner;
        let (c, scope) = match self.record.as_deref_mut() {
            Some(r) => r.push_cond(
                kind,
                outcome,
                hash,
                name.tok.span.hi,
                end,
                prev,
                outer,
                base_prov,
                push_scope,
                interner,
            ),
            None => (u32::MAX, 0),
        };
        self.shadow_cond_row(c, kind, prev);
        (c, scope)
    }

    /// Records the definedness test of an `#ifdef`-like directive.
    /// `None` marks a missing name after an error.
    fn rec_tested(&mut self, name: Option<(Symbol, Loc)>) {
        if let Some((symbol, _)) = name {
            self.note_header_macro_read(symbol, false);
        }
        if !self.rec_full() {
            return;
        }
        let d = name.and_then(|(s, _)| self.macros.get_rc(s).cloned());
        if let Some((s, at)) = name {
            self.shadow_read(s, at, false);
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.begin_reads();
            if let Some((s, at)) = name {
                r.read(false, at, s, d.as_ref());
            }
            r.end_reads(name.is_none());
        }
    }

    /// While recording: `rec` is now the innermost open conditional's
    /// latest row, with active provenance scope `scope`.
    fn rec_top_cond(&mut self, rec: u32, scope: u32) {
        if self.record.is_some()
            && let Some(f) = self.cur_file()
            && let Some(c) = f.conds.last_mut()
        {
            c.rec = rec;
            c.scope = scope;
        }
    }

    /// `#else` / `#elif` / `#endif` at the top level of the file.
    fn mi_exit(&mut self, endif: bool) {
        if let Some(f) = self.cur_file()
            && f.conds.is_empty()
        {
            if endif {
                f.mi.exit_top_level();
            } else {
                f.mi.invalidate();
            }
        }
    }

    /// `#if` ([cpp.cond]).
    fn do_if(&mut self, name: PpTok, read_before: bool) {
        let v = self.eval_if();
        let guards =
            self.if_guard_result.take().and_then(|(t, f)| CondGuards::from_parts(Vec::new(), t, f));
        if self.opts.record_directives
            && let Some(ev) = self.observed_directives.last_mut()
            && ev.kind == ObservedDirectiveKind::If
        {
            ev.taken = v;
        }
        let ndef = self.if_ndef.take();
        let outcome = if v { CondOutcome::Taken } else { CondOutcome::NotTaken };
        let (rec, scope) =
            self.rec_cond(CondKind::If, outcome, self.dir_hash, &name, u32::MAX, true);
        self.mi_enter(if v && !read_before { ndef } else { None }, rec);
        if v {
            self.push_cond(
                Cond {
                    span: name.tok.span,
                    found_non_skip: true,
                    found_else: false,
                    was_skipping: false,
                    rec,
                    scope,
                },
                guards,
            );
        } else {
            self.skip_excluded(name.tok.span, false, false, rec, scope, guards);
        }
    }

    /// `#ifdef` / `#ifndef`.
    fn do_ifdef(&mut self, name: PpTok, ndef: bool, read_before: bool) {
        let kind = if ndef { CondKind::Ifndef } else { CondKind::Ifdef };
        let obs_kind =
            if ndef { ObservedDirectiveKind::Ifndef } else { ObservedDirectiveKind::Ifdef };
        let Some((s, st)) = self.read_macro_name(false) else {
            if self.opts.record_directives
                && let Some(ev) = self.observed_directives.last_mut()
                && ev.kind == obs_kind
            {
                ev.taken = false;
            }
            self.rec_tested(None);
            let (rec, scope) =
                self.rec_cond(kind, CondOutcome::NotTaken, self.dir_hash, &name, u32::MAX, true);
            self.mi_enter(None, rec);
            self.skip_excluded(name.tok.span, false, false, rec, scope, None);
            return;
        };
        self.rec_tested(Some((s, st.tok.span.lo)));
        self.check_eod(if ndef { "ifndef" } else { "ifdef" }, false);
        let defined = match self.macros.get(s) {
            Some(d) => {
                d.used.set(true);
                true
            }
            None => false,
        };
        if self.opts.record_directives
            && let Some(ev) = self.observed_directives.last_mut()
            && ev.kind == obs_kind
        {
            ev.taken = defined != ndef;
        }
        let outcome = if defined == ndef { CondOutcome::NotTaken } else { CondOutcome::Taken };
        let (rec, scope) = self.rec_cond(kind, outcome, self.dir_hash, &name, u32::MAX, true);
        self.mi_enter((ndef && !defined && !read_before).then_some(s), rec);
        if defined == ndef {
            self.skip_excluded(name.tok.span, false, false, rec, scope, None);
        } else {
            self.push_cond(
                Cond {
                    span: name.tok.span,
                    found_non_skip: true,
                    found_else: false,
                    was_skipping: false,
                    rec,
                    scope,
                },
                None,
            );
        }
    }

    /// The `#elifdef` / `#elifndef` extension warning before C++23.
    fn elifdef_ext(&mut self, name: &PpTok, d: Dir) {
        if d != Dir::Elif && self.opts.std < Std::Cxx23 {
            let n = if d == Dir::Elifdef { "elifdef" } else { "elifndef" };
            self.emit(Diag::new(DiagId::pp_elifdef_ext, name.tok.span).arg(n));
        }
    }

    /// `#elif` / `#elifdef` / `#elifndef` after an included group: the
    /// rest of the conditional is skipped.
    fn do_elif(&mut self, name: PpTok, d: Dir) {
        let n = match d {
            Dir::Elifdef => "elifdef",
            Dir::Elifndef => "elifndef",
            _ => "elif",
        };
        self.elifdef_ext(&name, d);
        self.finish_directive();
        if self.opts.record_directives
            && let Some(ev) = self.observed_directives.last_mut()
            && matches!(
                ev.kind,
                ObservedDirectiveKind::Elif
                    | ObservedDirectiveKind::Elifdef
                    | ObservedDirectiveKind::Elifndef
            )
        {
            ev.taken = false;
        }
        let popped = self.pop_cond();
        if let Some((c, _)) = &popped {
            self.pop_cond_scope(c.scope);
        }
        let prev = popped.as_ref().map_or(u32::MAX, |(c, _)| c.rec);
        let (rec, scope) = self.rec_cond(
            cond_kind(d),
            CondOutcome::NotEvaluated,
            self.dir_hash,
            &name,
            prev,
            popped.is_some(),
        );
        let Some((c, prev_guards)) = popped else {
            if d == Dir::Elif {
                self.emit(Diag::new(DiagId::pp_elif_without_if, name.tok.span));
            } else {
                self.emit(Diag::new(DiagId::pp_elifdef_without_if, name.tok.span).arg(n));
            }
            return;
        };
        if c.found_else {
            self.emit(Diag::new(DiagId::pp_elif_after_else, name.tok.span).arg(n));
        }
        let next_guards = if c.found_else {
            None
        } else {
            let prior_false = fold_prior_false(prev_guards);
            let (cur_req, cur_false) = if d == Dir::Elif && self.record.is_some() {
                self.unevaluated_if_guards(name.tok.span.hi)
            } else {
                (Vec::new(), Vec::new())
            };
            CondGuards::from_parts(prior_false, cur_req, cur_false)
        };
        self.mi_exit(false);
        self.skip_excluded(c.span, true, c.found_else, rec, scope, next_guards);
    }

    /// `#else` after an included group.
    fn do_else(&mut self, name: PpTok) {
        self.check_eod("else", false);
        if self.opts.record_directives
            && let Some(ev) = self.observed_directives.last_mut()
            && ev.kind == ObservedDirectiveKind::Else
        {
            ev.taken = false;
        }
        let popped = self.pop_cond();
        if let Some((c, _)) = &popped {
            self.pop_cond_scope(c.scope);
        }
        let prev = popped.as_ref().map_or(u32::MAX, |(c, _)| c.rec);
        let (rec, scope) = self.rec_cond(
            CondKind::Else,
            CondOutcome::NotTaken,
            self.dir_hash,
            &name,
            prev,
            popped.is_some(),
        );
        let Some((c, prev_guards)) = popped else {
            self.emit(Diag::new(DiagId::pp_else_without_if, name.tok.span));
            return;
        };
        if c.found_else {
            self.emit(Diag::new(DiagId::pp_else_after_else, name.tok.span));
        }
        let next_guards = if c.found_else {
            None
        } else {
            CondGuards::from_parts(fold_prior_false(prev_guards), Vec::new(), Vec::new())
        };
        self.mi_exit(false);
        self.skip_excluded(c.span, true, true, rec, scope, next_guards);
    }

    /// `#endif`.
    fn do_endif(&mut self, name: PpTok) {
        self.check_eod("endif", false);
        let popped = self.pop_cond();
        if let Some((c, _)) = &popped {
            self.pop_cond_scope(c.scope);
        }
        let prev = popped.as_ref().map_or(u32::MAX, |(c, _)| c.rec);
        self.rec_cond(CondKind::Endif, CondOutcome::Closes, self.dir_hash, &name, prev, false);
        if popped.is_none() {
            self.emit(Diag::new(DiagId::pp_endif_without_if, name.tok.span));
        } else {
            self.mi_exit(true);
        }
    }

    /// An `#else` met while skipping: whether its group is entered (`None`:
    /// no open conditional).
    fn skipped_else(&mut self, name: &PpTok, hash: Loc) -> Option<bool> {
        let c = self.cur_file().and_then(|f| f.conds.last().copied())?;
        self.pop_cond_scope(c.scope);
        if c.found_else {
            self.emit(Diag::new(DiagId::pp_else_after_else, name.tok.span));
        }
        let enter = !c.was_skipping && !c.found_non_skip;
        if let Some(f) = self.cur_file() {
            if let Some(c_mut) = f.conds.last_mut() {
                c_mut.found_else = true;
                c_mut.found_non_skip |= enter;
                c_mut.scope = 0;
            }
            if let Some(slot) = f.cond_guards.last_mut() {
                if c.found_else {
                    *slot = None;
                } else {
                    let prior = fold_prior_false(slot.take());
                    *slot = CondGuards::from_parts(prior, Vec::new(), Vec::new());
                }
            }
        }
        if enter {
            self.quiet_lex = false;
            self.check_eod("else", false);
        } else {
            self.finish_directive();
        }
        if self.record.is_some() {
            let outcome = if c.was_skipping {
                CondOutcome::Dead
            } else if enter {
                CondOutcome::Taken
            } else {
                CondOutcome::NotTaken
            };
            let (rec, scope) =
                self.rec_cond(CondKind::Else, outcome, hash, name, c.rec, !c.was_skipping);
            if !c.was_skipping {
                self.scan_skipped_arm(c.rec, hash, rec);
            }
            self.rec_top_cond(rec, scope);
        }
        Some(enter)
    }

    pub(crate) fn note_directive_site(&mut self, at: Loc) {
        if let Some(sites) = &mut self.directive_sites {
            sites.push(self.sm.expansion_loc(at));
        }
    }

    /// Skips a group that is not included, up to the directive that ends
    /// it (clang `SkipExcludedConditionalBlock`). Tokens are lexed
    /// without diagnostics or macro lookups; nested conditionals are
    /// tracked; `#elif` conditions are evaluated only when they could
    /// select a group.
    /// `rec` is the preprocessing record's row of the directive that
    /// starts skipping, and `scope` is its active provenance scope ID.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn skip_excluded(
        &mut self,
        if_span: Span,
        found_non_skip: bool,
        found_else: bool,
        rec: u32,
        scope: u32,
        guards: Option<Box<CondGuards>>,
    ) {
        crate::profile::time!(t_skip_ns);
        self.push_cond(
            Cond { span: if_span, found_non_skip, found_else, was_skipping: false, rec, scope },
            guards,
        );
        self.shadow_skip();
        // clang reports the range from the `#` of the directive that
        // started skipping (`HashTokenLoc`).
        let start = if self.dir_hash.is_valid() { self.dir_hash } else { if_span.lo };
        let old_q = std::mem::replace(&mut self.quiet_lex, true);
        let mut ended_cleanly = false;
        loop {
            if !self.in_file() {
                break;
            }
            let top = self.frames.len() - 1;
            let t = self.lex_raw_from(top);
            crate::profile::count!(skip_tokens);
            match (t.kind, t.flags.contains(TokFlags::START_OF_LINE)) {
                (TokKind::Eof, _) => {
                    self.unlex_file_tok(t);
                    break;
                }
                (TokKind::Punct(Punct::Hash), true) => self.note_directive_site(t.span.lo),
                _ => {
                    // The rest of a non-directive line cannot matter
                    // unless it could open a comment or a literal.
                    if let Frame::File(f) = &mut self.frames[top]
                        && f.back.is_empty()
                    {
                        f.lx.skip_plain_line_rest();
                    }
                    continue;
                }
            }
            self.start_directive(t.span.lo);
            let name = PpTok::new(self.lex_raw_from(top));
            let dir = self.dir_of(&name);
            if self.opts.record_directives {
                let kind = ObservedDirectiveKind::from_dir_token(&name, dir, false);
                self.pending_dir_obs = Some((t.span.lo, kind, false));
            }
            let Some(d) = dir else {
                self.finish_directive();
                continue;
            };
            let hash = t.span.lo;
            let done = match d {
                Dir::If | Dir::Ifdef | Dir::Ifndef => {
                    self.finish_directive();
                    let (rec, scope) = self.rec_cond(
                        cond_kind(d),
                        CondOutcome::Dead,
                        hash,
                        &name,
                        u32::MAX,
                        false,
                    );
                    let nested_guards = if d == Dir::If && self.record.is_some() {
                        let (t, f) = self.unevaluated_if_guards(name.tok.span.hi);
                        CondGuards::from_parts(Vec::new(), t, f)
                    } else {
                        None
                    };
                    self.push_cond(
                        Cond {
                            span: name.tok.span,
                            found_non_skip: false,
                            found_else: false,
                            was_skipping: true,
                            rec,
                            scope,
                        },
                        nested_guards,
                    );
                    false
                }
                Dir::Endif => {
                    let popped = self.pop_cond();
                    if let Some((c, _)) = &popped {
                        self.pop_cond_scope(c.scope);
                    }
                    let prev = popped.as_ref().map_or(u32::MAX, |(c, _)| c.rec);
                    if popped.is_some_and(|(c, _)| !c.was_skipping) {
                        if let Some((_, _, active)) = &mut self.pending_dir_obs {
                            *active = true;
                        }
                        self.quiet_lex = false;
                        self.check_eod("endif", false);
                        let (endif_rec, _) = self.rec_cond(
                            CondKind::Endif,
                            CondOutcome::Closes,
                            hash,
                            &name,
                            prev,
                            false,
                        );
                        self.scan_skipped_arm(prev, hash, endif_rec);
                        true
                    } else {
                        self.finish_directive();
                        self.rec_cond(CondKind::Endif, CondOutcome::Dead, hash, &name, prev, false);
                        false
                    }
                }
                Dir::Else => {
                    let Some(enter) = self.skipped_else(&name, hash) else { break };
                    if enter
                        && self.opts.record_directives
                        && let Some(ev) = self.observed_directives.last_mut()
                        && ev.kind == ObservedDirectiveKind::Else
                    {
                        ev.active = true;
                        ev.taken = true;
                    }
                    enter
                }
                Dir::Elif | Dir::Elifdef | Dir::Elifndef => {
                    let enter = self.skipped_elif(&name, d, hash);
                    if enter
                        && self.opts.record_directives
                        && let Some(ev) = self.observed_directives.last_mut()
                        && matches!(
                            ev.kind,
                            ObservedDirectiveKind::Elif
                                | ObservedDirectiveKind::Elifdef
                                | ObservedDirectiveKind::Elifndef
                        )
                    {
                        ev.active = true;
                        ev.taken = true;
                    }
                    if !enter {
                        self.shadow_skip();
                    }
                    enter
                }
                Dir::Include | Dir::IncludeNext | Dir::Import | Dir::Embed
                    if self.record.is_some() =>
                {
                    self.record_skipped_inclusion(d, hash, &name, top);
                    false
                }
                Dir::Define | Dir::Undef if self.rec_full() => {
                    self.record_skipped_macro(d, hash, &name, top);
                    false
                }
                _ => {
                    self.finish_directive();
                    false
                }
            };
            if done {
                ended_cleanly = true;
                break;
            }
        }
        self.quiet_lex = old_q;
        if !ended_cleanly {
            self.mark_unterminated_skipped();
        }
        let end = self.cur_file_ref().map_or(start, |f| f.base.with_offset(f.lx.offset()));
        if self.rec_full() {
            // No token of a skipped group is output: its bytes are the
            // directives' (spec/pp.md "Written ranges").
            let hi = self.dir_line_end(start, end, false);
            if let Some(r) = self.record.as_deref_mut() {
                r.push_directive_bytes(start, hi);
            }
        }
        self.callbacks.source_range_skipped(Span::new(start, end));
    }

    /// Records an `#include`, `#include_next`, `#import`, or `#embed` directive
    /// met inside a skipped conditional group while preprocessing-record
    /// capture is enabled (spec/pp.md "Preprocessing record", WP-3728). Runs
    /// with `quiet_lex == true` so malformed operands never diagnose, and never
    /// expands macros or performs header lookup.
    fn record_skipped_inclusion(&mut self, d: Dir, hash: Loc, name: &PpTok, top: usize) {
        if self.dir_eod.is_none()
            && let Frame::File(f) = &mut self.frames[top]
            && f.back.is_empty()
        {
            f.lx.set_mode(LexMode::HeaderName);
        }
        let first = self.lex_raw_from(top);
        let (operand_kind, operand, written) = match first.kind {
            TokKind::Eod | TokKind::Eof => {
                (SkippedIncOperandKind::Malformed, Span::empty(name.tok.span.hi), String::new())
            }
            TokKind::HeaderName => {
                let sp = self.spelling(&first);
                if sp.len() >= 3 {
                    (SkippedIncOperandKind::HeaderName, first.span, sp.into_owned())
                } else {
                    (SkippedIncOperandKind::Malformed, first.span, String::new())
                }
            }
            TokKind::Identifier(_) => {
                let lo = first.span.lo;
                let mut hi = first.span.hi;
                let mut buf = self.spelling(&first).into_owned();
                loop {
                    let t = self.lex_raw_from(top);
                    if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                        break;
                    }
                    hi = t.span.hi;
                    if t.flags.contains(TokFlags::LEADING_SPACE) {
                        buf.push(' ');
                    }
                    buf.push_str(&self.spelling(&t));
                }
                (SkippedIncOperandKind::Macro, Span::new(lo, hi), buf)
            }
            _ => {
                let lo = first.span.lo;
                let mut hi = first.span.hi;
                loop {
                    let t = self.lex_raw_from(top);
                    if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                        break;
                    }
                    hi = t.span.hi;
                }
                (SkippedIncOperandKind::Malformed, Span::new(lo, hi), String::new())
            }
        };
        self.finish_directive();
        let kind = match d {
            Dir::IncludeNext => IncKind::IncludeNext,
            Dir::Import => IncKind::Import,
            Dir::Embed => IncKind::Embed,
            _ => IncKind::Include,
        };
        let end = self.dir_end;
        let cond = self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec);
        let parent = self.cur_file_ref().map_or(u32::MAX, |f| f.rec_inc);
        let includer = self.includer();
        let lookup_from = if kind == IncKind::IncludeNext {
            self.cur_file_ref().and_then(|f| f.lookup)
        } else {
            None
        };
        let guarded_by_has_include = operand_kind == SkippedIncOperandKind::HeaderName
            && matches!(kind, IncKind::Include | IncKind::IncludeNext)
            && self.is_guarded_by_has_include(kind, &written, includer, lookup_from);
        let resolution = if self.opts.pp_record_resolve_skipped
            && operand_kind == SkippedIncOperandKind::HeaderName
            && !self.in_module_replay()
        {
            let angled = written.starts_with('<');
            let inner = &written[1..written.len() - 1];
            self.resolver.probe_skipped(self.sm, kind, inner, angled, includer, lookup_from)
        } else {
            SkippedIncResolution::Unresolved
        };
        if let Some(r) = self.record.as_deref_mut() {
            r.push_skipped_inc(
                kind,
                hash,
                end,
                operand,
                written,
                operand_kind,
                guarded_by_has_include,
                resolution,
                cond,
                parent,
            );
        }
    }

    /// Records a `#define` or `#undef` directive met inside a skipped
    /// conditional group while full preprocessing-record capture is enabled
    /// (spec/pp.md "Preprocessing record", WP-3970). Uses `Lexer`'s read-only
    /// macro-name scanner without mutating the lexer or interning symbols into
    /// `Interner`, so skipped groups never perturb token streams, symbol
    /// numbering, or diagnostics when recording is enabled.
    fn record_skipped_macro(&mut self, d: Dir, hash: Loc, dir_name: &PpTok, top: usize) {
        let (mut name, name_span, mut function_like) = match &self.frames[top] {
            Frame::File(f) => f.lx.peek_macro_name_readonly(dir_name.tok.span.hi, d == Dir::Define),
            Frame::Macro(_) => (None, Span::empty(dir_name.tok.span.hi), false),
        };
        // `defined` cannot be used as a macro name (`read_macro_name(true)`).
        if name.as_deref() == Some("defined") {
            name = None;
            function_like = false;
        }
        self.finish_directive();
        let kind = match d {
            Dir::Undef => SkippedMacroKind::Undef,
            _ => SkippedMacroKind::Define,
        };
        let end = self.dir_end;
        let base_prov = self.cur_base_prov();
        let cond = self.cur_file_ref().and_then(|f| f.conds.last()).map_or(u32::MAX, |c| c.rec);
        let parent = self.cur_file_ref().map_or(u32::MAX, |f| f.rec_inc);
        // Read-only `Interner::get` check: never interns a skipped name.
        let is_defined = name
            .as_deref()
            .is_some_and(|n| self.interner.get(n).is_some_and(|s| self.macros.is_defined(s)));
        if let Some(r) = self.record.as_deref_mut() {
            r.push_skipped_macro(
                kind,
                hash,
                end,
                name_span,
                name,
                function_like,
                cond,
                parent,
                base_prov,
                is_defined,
            );
        }
    }

    /// `#elif*` inside a skipped group; true if its group is entered.
    fn skipped_elif(&mut self, name: &PpTok, d: Dir, hash: Loc) -> bool {
        let Some(c) = self.cur_file().and_then(|f| f.conds.last().copied()) else {
            self.finish_directive();
            return false;
        };
        // Pop the previous branch's scope BEFORE evaluating `#elif`'s condition
        // so its reads see the enclosing scope, not the previous branch.
        self.pop_cond_scope(c.scope);
        if let Some(f) = self.cur_file()
            && let Some(top) = f.conds.last_mut()
        {
            top.scope = 0;
        }
        let enter = self.skipped_elif_eval(name, d, c);
        let eval_guards = self.if_guard_result.take();
        if self.record.is_some() {
            let (cur_req, cur_false) = if c.found_else {
                (Vec::new(), Vec::new())
            } else if !c.was_skipping && !c.found_non_skip {
                if d == Dir::Elif {
                    eval_guards.unwrap_or_default()
                } else {
                    (Vec::new(), Vec::new())
                }
            } else if d == Dir::Elif {
                self.unevaluated_if_guards(name.tok.span.hi)
            } else {
                (Vec::new(), Vec::new())
            };
            if let Some(f) = self.cur_file()
                && let Some(slot) = f.cond_guards.last_mut()
            {
                if c.found_else {
                    *slot = None;
                } else {
                    let prior = fold_prior_false(slot.take());
                    *slot = CondGuards::from_parts(prior, cur_req, cur_false);
                }
            }
            let outcome = if c.was_skipping {
                CondOutcome::Dead
            } else if c.found_non_skip {
                CondOutcome::NotEvaluated
            } else if enter {
                CondOutcome::Taken
            } else {
                CondOutcome::NotTaken
            };
            let (rec, scope) =
                self.rec_cond(cond_kind(d), outcome, hash, name, c.rec, !c.was_skipping);
            if !c.was_skipping {
                self.scan_skipped_arm(c.rec, hash, rec);
            }
            self.rec_top_cond(rec, scope);
        }
        enter
    }

    /// Scans the completed top-level skipped conditional arm `arm_rec`
    /// (ending at `next_hash`, with any nested `Dead` rows in
    /// `(arm_rec + 1)..end_rec`) and records its [`ScopeNeutrality`] into
    /// `self.record` (WP-5217).
    #[allow(clippy::too_many_lines)]
    fn scan_skipped_arm(&mut self, arm_rec: u32, next_hash: Loc, end_rec: u32) {
        if arm_rec == u32::MAX || self.record.is_none() {
            return;
        }
        let Some(f) = self.cur_file_ref() else {
            return;
        };
        let (file, base, lex_opts) = (f.file, f.base, *f.lx.options());
        let arm_ix = CondIx::from_index(arm_rec as usize);
        let Some(r) = self.record.as_deref() else {
            return;
        };
        let Some(arm_row) = r.conds().get(arm_ix.index()) else {
            return;
        };
        if !arm_row.is_skipped_arm() {
            return;
        }
        let Some(chain_ix) = arm_row.opener() else {
            return;
        };
        let arm_end = arm_row.end;
        let Some((f1, lo)) = self.sm.offset_of(arm_end) else {
            if let Some(r) = self.record.as_deref_mut() {
                r.set_cond_scope_neutrality(arm_ix, ScopeNeutrality::Unknown);
            }
            return;
        };
        let Some((f2, hi)) = self.sm.offset_of(next_hash) else {
            if let Some(r) = self.record.as_deref_mut() {
                r.set_cond_scope_neutrality(arm_ix, ScopeNeutrality::Unknown);
            }
            return;
        };
        if f1 != file || f2 != file || lo > hi {
            if let Some(r) = self.record.as_deref_mut() {
                r.set_cond_scope_neutrality(arm_ix, ScopeNeutrality::Unknown);
            }
            return;
        }
        if let Some(t) = self.scope_tracker.as_deref()
            && t.uninterned_skipped_scope_defs != 0
            && self.interner.len() > t.synced_interner_len as usize
        {
            self.sync_uninterned_scope_macros();
        }
        let Some(r) = self.record.as_deref() else {
            return;
        };
        let dead_hi = if end_rec == u32::MAX {
            r.conds().len()
        } else {
            (end_rec as usize).min(r.conds().len())
        };
        let dead_lo = (arm_ix.index() + 1).min(dead_hi);
        let dead_rows: Vec<(CondIx, &crate::record::Conditional)> =
            (dead_lo..dead_hi).map(|i| (CondIx::from_index(i), &r.conds()[i])).collect();
        let bytes = &self.sm.text(file).as_bytes()[lo as usize..hi as usize];
        let fast = self.scope_tracker.as_deref().and_then(|t| {
            crate::record::fast_scan_skipped_arm(
                bytes,
                base,
                lo,
                lex_opts,
                chain_ix,
                arm_ix,
                &dead_rows,
                &t.live_hazardous_names,
                &t.skipped_scope_def_names,
                t.haz_first_bytes,
            )
        });
        let scan = if let Some(scan) = fast {
            scan
        } else {
            let t = self.scope_tracker.get_or_insert_with(Box::default);
            let scratch = t.fallback_interner.get_or_insert_with(Interner::new);
            let skipped = crate::record::SkippedScopeLookup {
                sym_bits: &t.skipped_scope_def_bits,
                names: &t.skipped_scope_def_names,
            };
            crate::record::scan_skipped_arm(
                self.sm,
                file,
                base,
                lo,
                hi,
                lex_opts,
                chain_ix,
                arm_ix,
                &dead_rows,
                &self.macros,
                self.interner,
                scratch,
                &mut t.fallback_main_sym,
                skipped,
                &mut t.live_macro_scope_cache,
                &mut t.cached_dep_bits,
            )
        };
        drop(dead_rows);
        if let Some(r) = self.record.as_deref_mut() {
            for (ix, n) in scan.arms {
                r.set_cond_scope_neutrality(ix, n);
            }
        }
        for entry in scan.new_macros {
            self.insert_skipped_cond_macro(entry);
        }
    }

    /// Records a live `#define`, `#undef`, or `#pragma pop_macro` executed
    /// inside any conditional on the active include stack, and updates the
    /// tiny live-hazardous macro set (WP-5217).
    ///
    /// Runs in both `Full` and `Structure` record scopes.
    pub(crate) fn record_live_cond_scope_macro(
        &mut self,
        name: Symbol,
        old: Option<&MacroDef>,
        new: Option<&MacroDef>,
    ) {
        if self.scope_tracker.is_none() {
            return;
        }
        let mut enclosing = [(CondIx::from_index(0), CondIx::from_index(0)); 16];
        let mut enclosing_len = 0usize;
        let mut overflow: Vec<(CondIx, CondIx)> = Vec::new();
        if let Some(r) = self.record.as_deref() {
            for frame in self.frames.iter().rev() {
                let Frame::File(f) = frame else { continue };
                if let Some(top) = f.conds.last()
                    && top.rec != u32::MAX
                {
                    let arm = CondIx::from_index(top.rec as usize);
                    if let Some(chain) =
                        r.conds().get(arm.index()).and_then(crate::record::Conditional::opener)
                    {
                        if enclosing_len < enclosing.len() {
                            enclosing[enclosing_len] = (chain, arm);
                            enclosing_len += 1;
                        } else {
                            overflow.push((chain, arm));
                        }
                    }
                    // Depth >= 2 inside a file can never be that file's include
                    // guard, so no outer conditional needs to be recorded.
                    if f.conds.len() >= 2 {
                        break;
                    }
                }
            }
        }
        let old_haz = self.update_live_hazardous_macro(name, new);
        if enclosing_len == 0 {
            return;
        }
        if old_haz {
            let old_fn = old.is_some_and(|d| d.function_like);
            for &(chain, arm) in enclosing[..enclosing_len].iter().chain(&overflow) {
                self.insert_cond_macro_sym(
                    name,
                    chain,
                    arm,
                    crate::record::CondScopeMacroKind::SkippedScopeDef,
                    old_fn,
                );
            }
        }
        if let Some(new_def) = new {
            for &(chain, arm) in enclosing[..enclosing_len].iter().chain(&overflow) {
                self.insert_cond_macro_sym(
                    name,
                    chain,
                    arm,
                    crate::record::CondScopeMacroKind::LiveScopeChange,
                    new_def.function_like,
                );
            }
        } else if !old_haz {
            for &(chain, arm) in enclosing[..enclosing_len].iter().chain(&overflow) {
                self.insert_cond_macro_sym(
                    name,
                    chain,
                    arm,
                    crate::record::CondScopeMacroKind::LiveScopeChange,
                    false,
                );
            }
        }
    }

    /// Marks the active outer skipped arm and any nested `Dead` skipped arms
    /// recorded inside it as [`ScopeNeutrality::Unknown`] when EOF terminates
    /// skipping before `#endif` (WP-5217).
    fn mark_unterminated_skipped(&mut self) {
        if self.record.is_none() {
            return;
        }
        let outer_rec = self
            .cur_file_ref()
            .and_then(|f| f.conds.iter().rev().find(|c| !c.was_skipping).map(|c| c.rec));
        let Some(outer_rec) = outer_rec.filter(|&r| r != u32::MAX) else {
            return;
        };
        if let Some(r) = self.record.as_deref_mut() {
            let start = outer_rec as usize;
            let len = r.conds().len();
            for i in start..len {
                let ix = CondIx::from_index(i);
                if r.conds()[i].is_skipped_arm() {
                    r.set_cond_scope_neutrality(ix, ScopeNeutrality::Unknown);
                }
            }
        }
    }

    /// [`Self::skipped_elif`] for the innermost open conditional `c`.
    #[allow(clippy::many_single_char_names)]
    fn skipped_elif_eval(&mut self, name: &PpTok, d: Dir, c: Cond) -> bool {
        let n = match d {
            Dir::Elifdef => "elifdef",
            Dir::Elifndef => "elifndef",
            _ => "elif",
        };
        self.elifdef_ext(name, d);
        if c.found_else {
            self.emit(Diag::new(DiagId::pp_elif_after_else, name.tok.span).arg(n));
        }
        if c.was_skipping || c.found_non_skip {
            self.finish_directive();
            return false;
        }
        let enter = if d == Dir::Elif {
            let v = self.eval_if();
            self.quiet_lex = true;
            v
        } else {
            self.quiet_lex = false;
            let r = self.read_macro_name(false);
            self.rec_tested(r.as_ref().map(|(s, t)| (*s, t.tok.span.lo)));
            let v = match r {
                Some((s, _)) => {
                    self.check_eod(n, false);
                    let def = match self.macros.get(s) {
                        Some(m) => {
                            m.used.set(true);
                            true
                        }
                        None => false,
                    };
                    def == (d == Dir::Elifdef)
                }
                None => false,
            };
            self.quiet_lex = true;
            v
        };
        if enter
            && let Some(f) = self.cur_file()
            && let Some(c) = f.conds.last_mut()
        {
            c.found_non_skip = true;
        }
        enter
    }
}

impl Preprocessor<'_, '_> {
    /// True if `loc` came from a macro argument, `#embed`, `<scratch space>`
    /// (e.g. token pasting or stringizing), or an unresolvable location: used
    /// to refuse macro-form operands inside `__has_include*` (WP-5183).
    fn tok_from_macro_arg_or_scratch(&self, mut loc: Loc) -> bool {
        while let Some(info) = self.sm.expansion_info(loc) {
            if matches!(info.kind, ExpansionKind::MacroArg | ExpansionKind::Embed) {
                return true;
            }
            loc = info.spelling;
        }
        self.sm.offset_of(loc).is_none_or(|(f, _)| self.sm.file_name(f) == SCRATCH_BUFFER_NAME)
    }

    /// Lexes a header name (clang `LexHeaderName`): from a file, the lexer
    /// tries header-name tokenization first; a macro-expanded `<` ... `>`
    /// sequence is glued into one header-name token (tokens joined by
    /// their spellings, a space where one had leading whitespace); an
    /// ordinary string literal `"..."` is retagged as a header name.
    /// `Err`: an error was reported, holding the token that ended it.
    pub(crate) fn lex_header_name(&mut self) -> Result<PpTok, PpTok> {
        self.lex_header_name_checked().map(|(t, _)| t)
    }

    /// Like [`Self::lex_header_name`], also returning whether every token that
    /// formed the header name came directly from source or an object-like
    /// macro body (never from a macro argument, paste, or scratch buffer;
    /// WP-5183).
    fn lex_header_name_checked(&mut self) -> Result<(PpTok, bool), PpTok> {
        if self.dir_eod.is_none()
            && let Some(Frame::File(f)) = self.frames.last_mut()
            && f.back.is_empty()
        {
            f.lx.set_mode(LexMode::HeaderName);
        }
        let mut t = self.lex();
        while t.kind() == TokKind::Comment {
            t = self.lex();
        }
        if t.is_punct(Punct::Less) {
            let start = t.tok.span;
            let mut literal = !self.tok_from_macro_arg_or_scratch(start.lo);
            let mut end;
            let mut buf = String::from("<");
            loop {
                let n = self.lex();
                if n.is_eod_or_eof() {
                    self.emit(
                        Diag::new(DiagId::pp_expected, n.tok.span)
                            .arg("'>'")
                            .with_note(Diag::new(DiagId::note_matching, start).arg("'<'")),
                    );
                    return Err(n);
                }
                if literal && self.tok_from_macro_arg_or_scratch(n.tok.span.lo) {
                    literal = false;
                }
                end = n.tok.span;
                if n.has(TokFlags::LEADING_SPACE) {
                    buf.push(' ');
                }
                buf.push_str(&self.spelling(&n.tok));
                if n.is_punct(Punct::Greater) {
                    break;
                }
            }
            let mut h = PpTok::new(self.scratch_tok(
                &buf,
                TokKind::HeaderName,
                Span::new(start.lo, end.hi),
                start,
                crate::record::EntryKind::HeaderName,
            ));
            h.set_flag(TokFlags::START_OF_LINE, t.has(TokFlags::START_OF_LINE));
            h.set_flag(TokFlags::LEADING_SPACE, t.has(TokFlags::LEADING_SPACE));
            return Ok((h, literal));
        }
        let literal = !self.tok_from_macro_arg_or_scratch(t.tok.span.lo);
        if t.kind() == TokKind::StringLit(Encoding::Ordinary) && !t.has(TokFlags::UD_SUFFIX) {
            let sp = self.spelling(&t.tok);
            if sp.len() >= 2 && sp.starts_with('"') && sp.ends_with('"') {
                t.tok.kind = TokKind::HeaderName;
            }
        }
        Ok((t, literal))
    }

    /// The name inside a header-name token and whether it is `<...>`
    /// (clang `GetIncludeFilenameSpelling`); diagnostics at `at`.
    pub(crate) fn include_name(&self, t: &Token, at: Span) -> Option<(String, bool)> {
        let sp = self.spelling(t);
        let angled = match sp.as_bytes().first() {
            Some(b'<') if sp.ends_with('>') => true,
            Some(b'"') if sp.len() >= 2 && sp.ends_with('"') => false,
            _ => {
                self.emit(Diag::new(DiagId::pp_include_expects_file, at));
                return None;
            }
        };
        if sp.len() <= 2 {
            self.emit(Diag::new(DiagId::pp_empty_filename, at));
            return None;
        }
        Some((sp[1..sp.len() - 1].to_string(), angled))
    }

    /// [`Self::include_name`] would accept `t` (no diagnostic).
    pub(crate) fn include_name_ok(&self, t: &Token) -> bool {
        let sp = self.spelling(t);
        let b = sp.as_bytes();
        b.len() > 2 && matches!((b[0], b[b.len() - 1]), (b'<', b'>') | (b'"', b'"'))
    }

    /// The physical file containing the current directive (`None` in the
    /// predefines buffer).
    pub(crate) fn includer(&self) -> Option<FileId> {
        let f = self.cur_file_ref()?.file;
        (self.sm.file_name(f) != "<built-in>").then_some(f)
    }

    /// Records GCC 16.1's spelling of the included file `r`
    /// (`-fkiln-source-path-style=gcc`, spec/reflection.md §3.9), as libcpp
    /// builds it: an absolute header name as written; a header found in a
    /// search directory by the directory as given joined with the name
    /// (the requested path, or `r.path` when the joins agree); one found
    /// relative to its includer by the includer's GCC spelling up to its
    /// last `/` followed by the name
    /// (`inc//a.h` includes `"../b.h"` as `inc//../b.h`). A header found in
    /// a system directory may be canonicalized
    /// ([`SourceManager::set_gcc_file_name`]); so may one found relative to
    /// its includer when that directory is a system one: libcpp makes it a
    /// system directory when the includer is a system header at the first
    /// `#include` looked up relative to that directory (`cur_sys`: found in
    /// a system directory, included from a system header, or after
    /// `#pragma GCC system_header`), and caches the answer by the
    /// directory's spelling. GCC keeps a doubled trailing slash in the
    /// requested search directory (`-I inc//` gives `inc//a.h`).
    fn record_gcc_file_name(
        &mut self,
        req: &IncludeRequest,
        r: &ResolvedInclude,
        requested_path: Option<&str>,
        cur_sys: bool,
    ) {
        let name = req.name.as_str();
        let relative = !name.starts_with('/') && r.lookup_index.is_none();
        let (path, system_dir) = match req.includer {
            Some(f) if relative && !req.angled => {
                let inc = self.sm.gcc_file_name(f);
                let dir = inc.rfind('/').map_or("", |i| &inc[..=i]);
                let sys = *self.gcc_dirs.entry(dir.into()).or_insert(cur_sys);
                (format!("{dir}{name}"), sys)
            }
            _ if name.starts_with('/') => (name.to_owned(), false),
            _ => match requested_path.or(r.path.as_deref()) {
                Some(p) => (p.to_owned(), r.system),
                None => return,
            },
        };
        self.sm.set_gcc_file_name(r.file, &path, system_dir);
    }

    /// Where `#include_next` / `__has_include_next` continue the search
    /// (clang `getIncludeNextStart`).
    fn include_next_start(&mut self, at: Span) -> Option<u32> {
        let f = self.cur_file_ref()?;
        if Some(f.file) == self.main_file {
            self.emit(Diag::new(DiagId::pp_include_next_in_primary, at));
            return None;
        }
        let l = f.lookup;
        if l.is_none() {
            self.emit(Diag::new(DiagId::pp_include_next_absolute_path, at));
        }
        l
    }

    /// `#include`, `#include_next`, `#import` ([cpp.include]): asks the
    /// [`IncludeResolver`] and enters the file.
    /// `d` (a missing include) with the note on where `<meta>` comes from
    /// when the request is `#include <meta>` and the driver set
    /// [`crate::PpOptions::meta_hint`] (C++26; WP-1210, spec/pp.md
    /// "Missing `<meta>`"). The `PATH` probe runs only here.
    fn meta_note(&self, d: Diag, req: &IncludeRequest) -> Diag {
        use crate::options::MetaHintLib;
        let Some(hint) = self.opts.meta_hint.as_ref().filter(|_| req.angled && req.name == "meta")
        else {
            return d;
        };
        let found = (hint.probe.0)().map_or_else(String::new, |(prefix, exe)| {
            format!("; a GCC 16 installation was found at '{prefix}' (from {exe} on PATH)")
        });
        let note = match &hint.lib {
            MetaHintLib::Gcc { dir, version } => {
                Diag::new(DiagId::note_pp_meta_gcc, Span::INVALID).arg(dir).arg(version)
            }
            MetaHintLib::LibCxx => Diag::new(DiagId::note_pp_meta_libcxx, Span::INVALID),
            MetaHintLib::NoGcc => Diag::new(DiagId::note_pp_meta_no_gcc, Span::INVALID),
        };
        d.with_note(note.arg(found))
    }

    /// `#__include_macros "file"`, which the predefines hold for each
    /// `-imacros` (clang `HandleIncludeMacrosDirective`): the file is
    /// included, and everything but its directives is discarded up to the
    /// `##` the predefines put after it ([`Self::next_item`]). Elsewhere
    /// it is an error.
    fn do_include_macros(&mut self, name: PpTok) {
        if !self.in_predefines() {
            self.emit(Diag::new(DiagId::pp_include_macros_out_of_predefines, name.tok.span));
            return;
        }
        self.imacros_discard = true;
        self.do_include(name, Dir::Include);
    }

    fn do_include(&mut self, name: PpTok, d: Dir) {
        crate::profile::time!(t_include_ns);
        if self.state_hooks.is_some() && self.in_predefines() {
            self.state_point(name.tok.span.lo);
        }
        let (dir, kind, rk) = match d {
            Dir::IncludeNext => ("include_next", IncludeKind::IncludeNext, IncKind::IncludeNext),
            Dir::Import => ("import", IncludeKind::Import, IncKind::Import),
            _ => ("include", IncludeKind::Include, IncKind::Include),
        };
        let mut lookup_from = None;
        match d {
            Dir::Import => self.emit(Diag::new(DiagId::pp_import_ext, name.tok.span)),
            Dir::IncludeNext => {
                self.emit(Diag::new(DiagId::pp_include_next_ext, name.tok.span));
                lookup_from = self.include_next_start(name.tok.span);
            }
            _ => {}
        }
        let start = self.rec_inc_start();
        let Some(ft) = self.include_header_name(rk, start) else { return };
        let ok = self.record.is_some() && self.include_name_ok(&ft.tok);
        let ri = self.rec_inc_name(rk, &ft, ok, start);
        self.check_eod(dir, true);
        // Finalize the inclusion row (end location + expanded-macro reads &
        // provenance, e.g. `#include HDR`) before `mark_import_once` and
        // `enter_included_file` read its provenance (HIGH-B, WP-5182).
        let inc_local_prov = if self.rec_inc == u32::MAX {
            crate::record::Provenance::EMPTY
        } else {
            self.rec_inc_end()
        };
        let Some((fname, angled)) = self.include_name(&ft.tok, ft.tok.span) else { return };
        let req = IncludeRequest {
            kind,
            name: fname,
            angled,
            includer: self.includer(),
            lookup_from,
            name_span: ft.tok.span,
            directive_span: name.tok.span,
        };
        let res = self.resolve_include(&req);
        self.callbacks.inclusion_directive(&req, res.as_ref().map(|(r, _)| r));
        if self.opts.dump_includes {
            self.queue(Marker::Include {
                span: name.tok.span,
                directive: dir,
                name: req.name.clone(),
                angled,
            });
        }
        let Some((r, requested_path)) = res else {
            self.rec_inc_outcome(ri, IncOutcome::NotFound, None, None);
            // `-MG`: a generated header; the dependency callbacks saw it.
            if !self.opts.suppress_include_not_found {
                let d = Diag::new(DiagId::pp_file_not_found, ft.tok.span).arg(&req.name);
                self.emit(self.meta_note(d, &req));
            }
            return;
        };
        // clang: the characteristic is the max of the directory's and the
        // includer's (user < system < extern "C" system).
        let (cur_sys, cur_c) =
            self.cur_file_ref().map_or((false, false), |f| (f.system, f.extern_c));
        let extern_c = r.extern_c || cur_c;
        let system = r.system || cur_sys || extern_c;
        if self.sm.source_path_style() == kiln_source::SourcePathStyle::Gcc {
            self.record_gcc_file_name(&req, &r, requested_path.as_deref(), cur_sys);
        }
        // clang `IncludeLimitReached`: after the depth limit was hit (an
        // include cycle), a file already entered is not entered again.
        if self.include_limit_reached && self.entered.contains(&r.file) {
            self.rec_inc_outcome(ri, IncOutcome::AfterDepthLimit, Some(r.file), r.lookup_index);
            self.shadow_depth_limit();
            return;
        }
        // The multiple-include optimization: re-including a guarded file
        // whose guard macro is defined has no effect. `#import` enters a file
        // at most once, counting prior `#include` entries (clang
        // `HeaderSearch::ShouldEnterIncludeFile`, WP-3863), and marks the file
        // imported so any subsequent `#include` skips it too.
        let import = d == Dir::Import;
        let was_once = self.once_files.contains(&r.file);
        let once = was_once || (import && self.import_entered.contains(&r.file));
        let guard = self.guards.get(&r.file).copied().filter(|_| !once);
        if let Some(name) = guard {
            self.note_header_macro_read(name, false);
        }
        let skip = once || guard.is_some_and(|name| self.macros.is_defined(name));
        self.shadow_include(&r, skip, import, system);
        if skip {
            if import {
                self.mark_import_once(r.file, ri, !was_once);
            }
            if self.record.is_some() {
                self.rec_skipped(ri, &r, once);
            }
            self.callbacks.file_skipped(&r, system);
            return;
        }
        // clang checks the depth only for a file it would enter.
        if self.include_depth + 1 >= self.opts.max_include_depth {
            self.emit(Diag::new(DiagId::pp_include_nested_too_deeply, ft.tok.span));
            self.include_limit_reached = true;
            self.rec_inc_outcome(ri, IncOutcome::DepthLimit, Some(r.file), r.lookup_index);
            self.shadow_depth_limit();
            return;
        }
        if import {
            self.mark_import_once(r.file, ri, false);
        }
        self.enter_included_file(&req, &r, system, extern_c, ri, inc_local_prov);
    }

    fn enter_included_file(
        &mut self,
        req: &IncludeRequest,
        r: &ResolvedInclude,
        system: bool,
        extern_c: bool,
        ri: u32,
        inc_local_prov: crate::record::Provenance,
    ) {
        let in_predefs = self.in_predefines();
        let forced_include = in_predefs || self.cur_file_ref().is_some_and(|f| f.forced_include);
        let parent_base = self.cur_base_prov();
        let inc_prov = self
            .record
            .as_deref()
            .map_or(crate::record::Provenance::EMPTY, |rec| rec.inc_prov_of_raw(ri));
        let child_base = parent_base
            | inc_prov
            | if forced_include {
                crate::record::Provenance::CMDLINE
            } else {
                crate::record::Provenance::EMPTY
            };
        let entry_local_prov = inc_local_prov
            | if in_predefs {
                crate::record::Provenance::CMDLINE
            } else {
                crate::record::Provenance::EMPTY
            };
        let scope = if self.rec_full()
            && let Some(rec) = self.record.as_deref_mut()
        {
            rec.push_scope(entry_local_prov)
        } else {
            0
        };
        self.include_depth += 1;
        let spelling = self.recorded_header_spelling(req, r.file);
        self.note_header_include_spelling(spelling.is_some());
        self.push_file_as(
            r.file,
            Some(req.directive_span.lo),
            Some(req.name_span.lo),
            r.lookup_index,
            (system, extern_c),
            spelling.as_ref(),
        );
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.forced_include = forced_include;
            f.base_prov = child_base;
            f.scope = scope;
        }
        if ri != u32::MAX {
            self.rec_entered(ri, r.file, r.lookup_index);
        }
    }

    /// Marks `file` as imported-once and records its provenance when full
    /// recording is active (MED-4).
    fn mark_import_once(&mut self, file: FileId, ri: u32, from_prior_enter: bool) {
        self.once_files.insert(file);
        if self.rec_full()
            && let Some(rec) = self.record.as_deref_mut()
        {
            rec.record_import_once_prov(file, ri, from_prior_enter);
        }
    }

    /// The header name of an `#include`-like directive (a `Malformed` row
    /// when there is none); `start` is [`Self::rec_inc_start`].
    fn include_header_name(&mut self, rk: IncKind, start: (u32, u32)) -> Option<PpTok> {
        let ft = match self.lex_header_name() {
            Ok(ft) => ft,
            Err(t) => {
                self.rec_inc_name(rk, &t, false, start);
                return None;
            }
        };
        if ft.kind() != TokKind::HeaderName {
            self.emit(Diag::new(DiagId::pp_include_expects_file, ft.tok.span));
            self.rec_inc_name(rk, &ft, false, start);
            return None;
        }
        Some(ft)
    }

    /// While recording: inclusion row `i` was skipped, by `#pragma once`
    /// (or `#import`) or by the guard of `r`'s file.
    fn rec_skipped(&mut self, i: u32, r: &ResolvedInclude, once: bool) {
        let guard = if once { None } else { self.guards.get(&r.file).copied() };
        let outcome = match guard {
            Some(m) => {
                let def = if self.rec_full() {
                    let d = self.macros.get_rc(m).cloned();
                    match (d, self.record.as_deref_mut()) {
                        (Some(def), Some(rec)) => Some(rec.lookup(&def)),
                        _ => None,
                    }
                } else {
                    None
                };
                IncOutcome::SkippedGuard { def }
            }
            None => IncOutcome::SkippedOnce,
        };
        self.rec_inc_outcome(i, outcome, Some(r.file), r.lookup_index);
    }

    /// While recording: inclusion row `i` entered `file`, now the top
    /// frame, which becomes its instance.
    pub(crate) fn rec_entered(&mut self, i: u32, file: FileId, lookup: Option<u32>) {
        let base = match self.frames.last_mut() {
            Some(Frame::File(f)) if f.file == file => {
                f.rec_inc = i;
                f.base
            }
            _ => return,
        };
        self.rec_inc_outcome(i, IncOutcome::Entered { base }, Some(file), lookup);
    }

    /// The module file's copy of header-unit import `i`'s header, just
    /// pushed, is replayed: it is the `Imported` row's instance.
    pub(crate) fn rec_replayed(&mut self, i: u32) {
        let base = match self.frames.last_mut() {
            Some(Frame::File(f)) => {
                f.rec_inc = i;
                f.base
            }
            _ => return,
        };
        if let Some(r) = self.record.as_deref_mut() {
            r.set_inc_base(i, base);
        }
    }

    /// The `(` of `__has_include` / `__has_embed` and the header name after
    /// it (clang `EvaluateHasIncludeCommon` / `EvaluateHasEmbed`, up to the
    /// header name). `Ok((lparen, header, header_is_literal))`.
    fn has_open(&mut self, t: PpTok, lenient: bool) -> Result<(Span, PpTok, bool), PpTok> {
        if !self.parsing_if {
            let name = self.spelling(&t.tok).into_owned();
            self.emit(Diag::new(DiagId::pp_has_include_outside_directive, t.tok.span).arg(&name));
            return Err(t);
        }
        let mut h = if lenient {
            self.lex_header_name()?
        } else {
            let mut n = self.lex_unexpanded();
            while n.kind() == TokKind::Comment {
                n = self.lex_unexpanded();
            }
            n
        };
        let (lparen, literal) = if h.is_punct(Punct::LParen) {
            let l = h.tok.span;
            let (hdr, lit) = self.lex_header_name_checked()?;
            h = hdr;
            (l, lit)
        } else {
            let at = if lenient { Span::new(t.tok.span.hi, t.tok.span.hi) } else { h.tok.span };
            let quoted = format!("'{}'", self.spelling(&t.tok));
            self.emit(Diag::new(DiagId::pp_expected_after, at).arg(&quoted).arg("'('"));
            if !lenient || h.kind() != TokKind::HeaderName {
                return Err(h);
            }
            (at, false)
        };
        if h.kind() != TokKind::HeaderName {
            self.emit(Diag::new(DiagId::pp_include_expects_file, h.tok.span));
            return Err(h);
        }
        Ok((lparen, h, literal))
    }

    /// `__has_include(header)` / `__has_include_next(header)`
    /// ([cpp.cond]/4): `Ok((exists, rparen, guard_atom))`; `Err(tok)` after an
    /// error, `tok` replacing the builtin.
    pub(crate) fn eval_has_include(
        &mut self,
        t: PpTok,
        next: bool,
    ) -> Result<(bool, Span, Option<IncludeGuardAtom>), PpTok> {
        let exp0 = self.macro_exp_count;
        let lookup_from = if next { self.include_next_start(t.tok.span) } else { None };
        let e0 =
            self.record.as_deref().filter(|r| r.is_full()).map(crate::record::PpRecord::exp_count);
        let (lparen, h, h_literal) = self.has_open(t, true)?;
        let mut close = self.lex();
        while close.kind() == TokKind::Comment {
            close = self.lex();
        }
        if !close.is_punct(Punct::RParen) {
            let name = format!("'{}'", self.spelling(&t.tok));
            self.emit(
                Diag::new(DiagId::pp_expected_after, Span::new(h.tok.span.hi, h.tok.span.hi))
                    .arg(name)
                    .arg("')'")
                    .with_note(Diag::new(DiagId::note_matching, lparen).arg("'('")),
            );
            return Err(close);
        }
        let Some((fname, angled)) = self.include_name(&h.tok, close.tok.span) else {
            return Ok((false, close.tok.span, None));
        };
        let includer = self.includer();
        let atom =
            (self.record.is_some() && h_literal && self.macro_exp_count == exp0).then(|| {
                let written = self.spelling(&h.tok).into_owned().into_boxed_str();
                IncludeGuardAtom { next, written, includer, lookup_from }
            });
        if let Some(e0) = e0 {
            let written = self.spelling(&h.tok).into_owned();
            let name = self.rec_file_span(h.tok.span);
            if let Some(r) = self.record.as_deref_mut() {
                let from_macro = r.exp_count() > e0;
                r.query_operand(&written, name);
                r.query_file(None, None, from_macro);
            }
        }
        let req = IncludeRequest {
            kind: if next { IncludeKind::HasIncludeNext } else { IncludeKind::HasInclude },
            name: fname,
            angled,
            includer,
            lookup_from,
            name_span: h.tok.span,
            directive_span: t.tok.span,
        };
        let found = {
            crate::profile::time!(t_has_include_ns);
            let r = self.resolve_include(&req);
            if let (Some(rec), Some((r, _))) = (self.record.as_deref_mut(), &r)
                && let Some(e0) = e0
            {
                let from_macro = rec.exp_count() > e0;
                rec.query_file(Some(r.file), r.lookup_index, from_macro);
            }
            r.is_some()
        };
        Ok((found, close.tok.span, atom))
    }
}

/// Parsed `#embed` / `__has_embed` parameters (clang
/// `LexEmbedParametersResult`).
#[derive(Default)]
struct EmbedParams {
    limit: Option<u64>,
    offset: Option<u64>,
    prefix: Option<Vec<PpTok>>,
    suffix: Option<Vec<PpTok>>,
    if_empty: Option<Vec<PpTok>>,
    unknown: u32,
}

fn bracket_desc(p: Punct) -> &'static str {
    match p {
        Punct::LParen => "'('",
        Punct::RParen => "')'",
        Punct::LSquare => "'['",
        Punct::RSquare => "']'",
        Punct::LBrace => "'{'",
        _ => "'}'",
    }
}

fn closer(p: Punct) -> Punct {
    match p {
        Punct::LParen => Punct::RParen,
        Punct::LSquare => Punct::RSquare,
        _ => Punct::RBrace,
    }
}

impl Preprocessor<'_, '_> {
    /// The next macro-expanded non-comment token (clang `LexNonComment`).
    fn lex_nc(&mut self) -> PpTok {
        loop {
            let t = self.lex();
            if t.kind() != TokKind::Comment {
                return t;
            }
        }
    }

    /// Reads to the end of the directive without ending it (clang
    /// `DiscardUntilEndOfDirective`); returns the `Eod`.
    fn discard_line(&mut self, cur: PpTok) -> PpTok {
        let mut t = cur;
        while !t.is_eod_or_eof() {
            t = self.lex_unexpanded();
        }
        t
    }

    /// `expected <what>` at `cur`, then discards the line.
    fn embed_expected(&mut self, cur: &mut PpTok, what: &str) {
        self.emit(Diag::new(DiagId::pp_expected, cur.tok.span).arg(what));
        *cur = self.discard_line(*cur);
    }

    /// `identifier` or `identifier :: identifier`.
    fn embed_param_name(&mut self, cur: &mut PpTok) -> Option<String> {
        let Some(a) = cur.ident() else {
            self.embed_expected(cur, "identifier");
            return None;
        };
        let mut name = self.interner.as_str(a).to_string();
        *cur = self.lex_nc();
        if cur.is_punct(Punct::ColonColon) {
            *cur = self.lex_nc();
            let Some(b) = cur.ident() else {
                self.embed_expected(cur, "identifier");
                return None;
            };
            name.push_str("::");
            name.push_str(self.interner.as_str(b));
            *cur = self.lex_nc();
        }
        Some(name)
    }

    /// `( constant-expression )` for `limit` / `clang::offset`.
    fn embed_int(&mut self, cur: &mut PpTok) -> Option<u64> {
        if !cur.is_punct(Punct::LParen) {
            self.embed_expected(cur, "'('");
            return None;
        }
        let old_pi = std::mem::replace(&mut self.parsing_if, true);
        let mut ev = self.evaluator.take();
        let mut nested = self.nested_eval;
        let (v, used_defined, end) = {
            let mut cx = IfCx::new(self, true);
            let v = match ev.as_mut() {
                Some(e) => e.eval_value(&mut cx),
                // `__has_embed(... limit(e))` inside `#if`: the installed
                // evaluator is running the `#if` ([cpp.cond]/5), and `e`
                // is evaluated by the same rules (clang's `PPExpressions`).
                None => nested.eval_value(&mut cx),
            };
            (v, cx.used_defined, cx.end)
        };
        if self.evaluator.is_none() {
            self.evaluator = ev;
        }
        self.parsing_if = old_pi;
        *cur = match end {
            Some(t) => PpTok::new(t),
            None => self.lex_nc(),
        };
        let Some(v) = v else {
            *cur = self.discard_line(*cur);
            return None;
        };
        if !cur.is_punct(Punct::RParen) {
            self.embed_expected(cur, "')'");
            return None;
        }
        *cur = self.lex_nc();
        if used_defined {
            self.emit(Diag::new(DiagId::pp_embed_defined, cur.tok.span));
            *cur = self.discard_line(*cur);
            return None;
        }
        if v < 0 {
            self.emit(Diag::new(DiagId::pp_embed_negative_value, cur.tok.span).arg(v));
            *cur = self.discard_line(*cur);
            return None;
        }
        Some(v.unsigned_abs())
    }

    /// `( balanced-token-sequence )` for `prefix` / `suffix` / `if_empty`
    /// (clang `LexParenthesizedBalancedTokenSoup`, including its quirk
    /// that the first `)` closing a nested `(` at depth > 0 does not end
    /// the loop but a later `)` while no `(` is open does).
    fn embed_soup(&mut self, cur: &mut PpTok) -> Option<Vec<PpTok>> {
        if !cur.is_punct(Punct::LParen) {
            self.embed_expected(cur, "'('");
            return None;
        }
        let open = cur.tok.span;
        *cur = self.lex_nc();
        let mut out = Vec::new();
        let mut stack: Vec<(Punct, Span)> = Vec::new();
        let mut waiting = false;
        while !cur.is_eod_or_eof() && (waiting || !cur.is_punct(Punct::RParen)) {
            if let TokKind::Punct(p) = cur.kind() {
                match p {
                    Punct::LParen | Punct::LSquare | Punct::LBrace => {
                        waiting |= p == Punct::LParen;
                        stack.push((p, cur.tok.span));
                    }
                    Punct::RParen | Punct::RSquare | Punct::RBrace => {
                        if p == Punct::RParen {
                            waiting = false;
                        }
                        // An unmatched closer: clang reads an empty stack
                        // (and crashes); kiln matches it against the `(`.
                        let (o, at) = stack.last().copied().unwrap_or((Punct::LParen, open));
                        let want = closer(o);
                        if stack.is_empty() || p != want {
                            self.emit(
                                Diag::new(DiagId::pp_expected, cur.tok.span)
                                    .arg(bracket_desc(want))
                                    .with_note(
                                        Diag::new(DiagId::note_matching, at).arg(bracket_desc(o)),
                                    ),
                            );
                            *cur = self.discard_line(*cur);
                            return None;
                        }
                        stack.pop();
                    }
                    _ => {}
                }
            }
            out.push(*cur);
            *cur = self.lex_nc();
        }
        if !cur.is_punct(Punct::RParen) {
            self.embed_expected(cur, "')'");
            return None;
        }
        *cur = self.lex_nc();
        Some(out)
    }

    /// The embed parameter sequence after the resource name (clang
    /// `LexEmbedParameters`), ending at `Eod` (or at `)` for
    /// `__has_embed`). Returns the parameters (or `None` after an error,
    /// with `cur` at the `Eod`) and the token that ended them.
    fn lex_embed_params(&mut self, for_has: bool) -> (Option<EmbedParams>, PpTok) {
        let mut r = EmbedParams::default();
        let mut cur = self.lex_nc();
        while !cur.is_eod_or_eof() && (!for_has || !cur.is_punct(Punct::RParen)) {
            let Some(raw) = self.embed_param_name(&mut cur) else { return (None, cur) };
            let p = if raw.len() > 4 && raw.starts_with("__") && raw.ends_with("__") {
                &raw[2..raw.len() - 2]
            } else {
                &raw[..]
            };
            let dup = |pp: &mut Self, cur: &PpTok, seen: bool| {
                if seen {
                    pp.emit(Diag::new(DiagId::pp_embed_duplicate_param, cur.tok.span).arg(p));
                }
            };
            match p {
                "limit" | "clang::offset" => {
                    let lim = p == "limit";
                    dup(self, &cur, if lim { r.limit.is_some() } else { r.offset.is_some() });
                    let Some(v) = self.embed_int(&mut cur) else { return (None, cur) };
                    if lim {
                        r.limit = Some(v);
                    } else {
                        r.offset = Some(v);
                    }
                }
                "prefix" | "suffix" | "if_empty" => {
                    let slot = match p {
                        "prefix" => &r.prefix,
                        "suffix" => &r.suffix,
                        _ => &r.if_empty,
                    };
                    dup(self, &cur, slot.is_some());
                    let Some(v) = self.embed_soup(&mut cur) else { return (None, cur) };
                    match p {
                        "prefix" => r.prefix = Some(v),
                        "suffix" => r.suffix = Some(v),
                        _ => r.if_empty = Some(v),
                    }
                }
                _ => {
                    r.unknown += 1;
                    if cur.is_punct(Punct::LParen) && self.embed_soup(&mut cur).is_none() {
                        return (None, cur);
                    }
                    if !for_has {
                        self.emit(Diag::new(DiagId::pp_embed_unknown_param, cur.tok.span).arg(p));
                        cur = self.discard_line(cur);
                        return (None, cur);
                    }
                }
            }
        }
        (Some(r), cur)
    }

    /// `__has_embed(resource params...)` (C23 6.10.2): `Ok((value,
    /// rparen))` with 0 = not found, 1 = found, 2 = empty.
    pub(crate) fn eval_has_embed(&mut self, t: PpTok) -> Result<(u32, Span), PpTok> {
        let (lparen, h, _) = self.has_open(t, false)?;
        let (params, cur) = self.lex_embed_params(true);
        let Some(params) = params else { return Err(cur) };
        if params.unknown > 0 {
            // clang turns the closing token into the value even when it is
            // the `Eod`; kiln's `Eod` is sticky, so it is still seen.
            return Ok((0, cur.tok.span));
        }
        if !cur.is_punct(Punct::RParen) {
            let name = format!("'{}'", self.spelling(&t.tok));
            self.emit(
                Diag::new(DiagId::pp_expected_after, Span::new(h.tok.span.hi, h.tok.span.hi))
                    .arg(name)
                    .arg("')'")
                    .with_note(Diag::new(DiagId::note_matching, lparen).arg("'('")),
            );
            let e = self.discard_line(cur);
            return Err(e);
        }
        let Some((name, angled)) = self.include_name(&h.tok, h.tok.span) else {
            return Err(cur);
        };
        if self.rec_full() {
            let written = self.spelling(&h.tok).into_owned();
            let span = self.rec_file_span(h.tok.span);
            if let Some(r) = self.record.as_deref_mut() {
                r.query_operand(&written, span);
            }
        }
        let req = EmbedRequest {
            name,
            angled,
            includer: self.includer(),
            limit: params.limit,
            offset: params.offset,
            name_span: h.tok.span,
            query_only: true,
            need_file: false,
        };
        let v = match self.resolve_embed_req(&req) {
            None => 0,
            Some(d) if d.bytes.is_empty() => 2,
            Some(_) => 1,
        };
        Ok((v, cur.tok.span))
    }

    /// `#embed` ([cpp.embed], a Clang extension in C++ at every standard,
    /// C23 6.10.4 in C: an extension before C23, a `-Wpre-c23-compat`
    /// warning from C23 on): the resource's bytes become `prefix` tokens,
    /// comma-separated integer literals and `suffix` tokens, or the
    /// `if_empty` tokens when it is empty.
    fn do_embed(&mut self, name: PpTok) {
        let id = match self.opts.c {
            None => DiagId::pp_embed_ext,
            Some(c) if c >= kiln_lex::CStd::C23 => DiagId::pp_embed_compat,
            Some(_) => DiagId::pp_embed_c23_ext,
        };
        self.emit(Diag::new(id, name.tok.span));
        let start = self.rec_inc_start();
        let ft = match self.lex_header_name() {
            Ok(ft) => ft,
            Err(t) => {
                self.rec_inc_name(IncKind::Embed, &t, false, start);
                return;
            }
        };
        if ft.kind() != TokKind::HeaderName {
            self.emit(Diag::new(DiagId::pp_include_expects_file, ft.tok.span));
            self.rec_inc_name(IncKind::Embed, &ft, false, start);
            return;
        }
        let ok = self.record.is_some() && self.include_name_ok(&ft.tok);
        let ri = self.rec_inc_name(IncKind::Embed, &ft, ok, start);
        let (params, _) = self.lex_embed_params(false);
        let Some(params) = params else { return };
        let Some((fname, angled)) = self.include_name(&ft.tok, ft.tok.span) else { return };
        let req = EmbedRequest {
            name: fname,
            angled,
            includer: self.includer(),
            limit: params.limit,
            offset: params.offset,
            name_span: ft.tok.span,
            query_only: false,
            need_file: self.record.is_some(),
        };
        let Some(data) = self.resolve_embed_req(&req) else {
            self.rec_inc_outcome(ri, IncOutcome::NotFound, None, None);
            self.emit(Diag::new(DiagId::pp_file_not_found, ft.tok.span).arg(&req.name));
            return;
        };
        self.rec_inc_outcome(ri, IncOutcome::Embedded, data.file, data.lookup);
        if let (Some(r), Some(p)) = (self.record.as_deref_mut(), data.path.as_deref()) {
            r.set_resource(ri, p);
        }
        self.finish_directive();
        let mut toks = self.take_buf();
        if data.bytes.is_empty() {
            toks.extend(params.if_empty.unwrap_or_default());
        } else {
            toks.extend(params.prefix.unwrap_or_default());
            self.embed_tokens(&data.bytes, &mut toks);
            toks.extend(params.suffix.unwrap_or_default());
        }
        if toks.is_empty() {
            self.give_buf(toks);
        } else {
            self.queue(Marker::Embed { span: name.tok.span });
            self.push_stream(toks, true);
        }
    }

    /// Appends `b0 , b1 , ...` as tokens spelled in one scratch buffer,
    /// behind an [`ExpansionKind::Embed`] entry whose expansion is the
    /// directive's `#` (WP-2544; spec/pp.md "`#embed`"): clang gives every
    /// byte the `#`'s location (one `annot_embed` token), kiln keeps the
    /// spelling for `-E` and the bytes' order in the unit, the way a
    /// `_Pragma` operand or a pasted token is a scratch buffer behind a
    /// macro expansion entry.
    fn embed_tokens(&mut self, bytes: &[u8], out: &mut Vec<PpTok>) {
        use std::fmt::Write as _;
        let mut text = String::with_capacity(bytes.len() * 5 + 1);
        for (i, b) in bytes.iter().enumerate() {
            if i > 0 {
                text.push_str(", ");
            }
            let _ = write!(text, "{b}");
        }
        // The entry ends where the last byte does (the newline is the
        // buffer's, past every token), so the whole run maps to the `#`.
        let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
        text.push('\n');
        let Ok(f) = self.sm.add_virtual(SCRATCH_BUFFER_NAME, text) else { return };
        self.embed_bufs.insert(f);
        let hash = self.dir_hash;
        let exp =
            if hash.is_valid() { Span::new(hash, hash.with_offset(1)) } else { Span::INVALID };
        let base = self.add_exp(self.sm.loc(f, 0), len, exp, ExpansionKind::Embed);
        let mut off = 0u32;
        out.reserve(bytes.len() * 2);
        for (i, b) in bytes.iter().enumerate() {
            if i > 0 {
                let mut c = PpTok::new(Token {
                    kind: TokKind::Punct(Punct::Comma),
                    span: Span::new(base.with_offset(off), base.with_offset(off + 1)),
                    flags: TokFlags::empty(),
                });
                c.pf.insert(PpFlags::EMBED);
                out.push(c);
                off += 2;
            }
            let len = if *b >= 100 {
                3
            } else if *b >= 10 {
                2
            } else {
                1
            };
            let mut n = PpTok::new(Token {
                kind: TokKind::PpNumber,
                span: Span::new(base.with_offset(off), base.with_offset(off + len)),
                flags: if i > 0 { TokFlags::LEADING_SPACE } else { TokFlags::empty() },
            });
            n.pf.insert(PpFlags::EMBED);
            out.push(n);
            off += len;
        }
    }
}

impl Preprocessor<'_, '_> {
    /// The value of a `#line` / line-marker digit sequence (clang
    /// `GetLineValue`); `None` after reporting `id` or a malformed number.
    fn line_value(&mut self, t: &PpTok, id: DiagId, gnu: bool) -> Option<u32> {
        if t.kind() != TokKind::PpNumber {
            self.emit(Diag::new(id, t.tok.span));
            return None;
        }
        let sp = self.spelling(&t.tok).into_owned();
        let mut v: u32 = 0;
        for (i, c) in sp.bytes().enumerate() {
            if c == b'\'' {
                continue;
            }
            if !c.is_ascii_digit() {
                let at = if t.tok.span.lo.is_macro() || t.has(TokFlags::NEEDS_CLEANING) {
                    t.tok.span
                } else {
                    let l = t.tok.span.lo.with_offset(u32::try_from(i).unwrap_or(0));
                    Span::new(l, l)
                };
                self.emit(Diag::new(DiagId::pp_line_digit_sequence, at).arg(i32::from(gnu)));
                return None;
            }
            let Some(n) = v.checked_mul(10).and_then(|n| n.checked_add(u32::from(c - b'0'))) else {
                self.emit(Diag::new(id, t.tok.span));
                return None;
            };
            v = n;
        }
        if sp.starts_with('0') && v != 0 {
            self.emit(Diag::new(DiagId::pp_line_decimal, t.tok.span).arg(i32::from(gnu)));
        }
        Some(v)
    }

    /// The file name operand of `#line` / a line marker: `Ok(None)` at the
    /// `Eod`, `Err(())` after an error.
    fn line_file_name(&mut self, s: &PpTok, gnu: bool) -> Result<Option<String>, ()> {
        match s.kind() {
            TokKind::Eod => Ok(None),
            TokKind::StringLit(Encoding::Ordinary) if s.has(TokFlags::UD_SUFFIX) => {
                self.emit(Diag::new(DiagId::pp_string_udl, s.tok.span));
                Err(())
            }
            TokKind::StringLit(Encoding::Ordinary) => {
                self.string_value(&[s.tok]).map(Some).ok_or(())
            }
            _ => {
                self.emit(
                    Diag::new(DiagId::pp_line_invalid_filename, s.tok.span).arg(i32::from(gnu)),
                );
                Err(())
            }
        }
    }

    /// Records a presumed-line change for the line after the current
    /// (finished) directive.
    fn add_line_note(
        &mut self,
        line: u32,
        name: Option<&str>,
        kind: Option<(bool, bool)>,
        flag: Option<u8>,
    ) {
        let Some(f) = self.cur_file() else { return };
        if let Some((system, extern_c)) = kind {
            // A line marker sets the characteristic of the rest of the
            // file (flags 3 and 4, or neither: user).
            f.system = system;
            f.extern_c = extern_c;
        }
        let (file, base, off, system, extern_c) =
            (f.file, f.base, f.lx.offset(), f.system, f.extern_c);
        let text = self.sm.text(file).as_bytes();
        let mut at = off as usize;
        if text.get(at) == Some(&b'\r') {
            at += 1;
        }
        if text.get(at) == Some(&b'\n') {
            at += 1;
        }
        let at = u32::try_from(at.min(text.len())).unwrap_or(off);
        self.sm.add_line_directive(file, at, line, name);
        let loc = base.with_offset(at);
        if self.in_args.is_none() && self.predef_file != Some(file) && !self.is_builtin_file(file) {
            self.record_macro_history_line_reset(self.dir_hash, loc);
        }
        if kind.is_some() {
            self.sm.set_file_kind(loc, crate::preprocessor::file_kind(system, extern_c));
        }
        self.file_change(FileChange::Rename { file, at: loc, system, extern_c, flag });
    }

    /// `#line digit-sequence "s-char-sequence"opt` ([cpp.line]; the
    /// operands are macro-expanded).
    fn do_line(&mut self) {
        let d = self.lex_nc();
        let Some(line) = self.line_value(&d, DiagId::pp_line_invalid_number, false) else { return };
        if line == 0 {
            self.emit(Diag::new(DiagId::pp_line_zero, d.tok.span));
        }
        if line >= 2_147_483_648 {
            self.emit(Diag::new(DiagId::pp_line_too_big, d.tok.span).arg(2_147_483_648u32));
        }
        let s = self.lex_nc();
        let Ok(name) = self.line_file_name(&s, false) else { return };
        if name.is_some() {
            self.check_eod("line", true);
        }
        self.finish_directive();
        self.add_line_note(line, name.as_deref(), None, None);
    }

    /// A GNU line marker `# 42 "file" flags...` (clang
    /// `HandleDigitDirective`). The include-stack effect of flags 1 and 2
    /// is not modeled (`kiln_source` has no presumed include stack); flag 3
    /// makes the rest of the file a system header.
    #[allow(clippy::many_single_char_names)]
    fn do_line_marker(&mut self, d: PpTok) {
        let Some(line) = self.line_value(&d, DiagId::pp_line_marker_invalid_number, true) else {
            return;
        };
        let s = self.lex_nc();
        if s.kind() == TokKind::Eod {
            self.emit(Diag::new(DiagId::pp_line_marker_ext, s.tok.span));
            self.finish_directive();
            self.add_line_note(line, None, None, None);
            return;
        }
        let Ok(name) = self.line_file_name(&s, true) else { return };
        let mut enter = false;
        let mut exit = false;
        let mut system = false;
        let mut extern_c = false;
        let mut want = [1u32, 2, 3, 4].as_slice();
        loop {
            let f = self.lex_nc();
            if f.kind() == TokKind::Eod {
                break;
            }
            let Some(v) = self.line_value(&f, DiagId::pp_line_marker_flag, true) else { return };
            let Some(i) = want.iter().position(|&w| w == v) else {
                self.emit(Diag::new(DiagId::pp_line_marker_flag, f.tok.span));
                return;
            };
            // 1 and 2 are exclusive (1 skips 2); 4 needs 3.
            if v == 4 && !system {
                self.emit(Diag::new(DiagId::pp_line_marker_flag, f.tok.span));
                return;
            }
            if v == 2 && self.cur_file_ref().is_some_and(|f| f.marker_depth == 0) {
                // clang: the presumed location has no include location in
                // this physical file.
                self.emit(Diag::new(DiagId::pp_line_marker_pop, f.tok.span));
                return;
            }
            enter |= v == 1;
            exit |= v == 2;
            system |= v >= 3;
            extern_c |= v == 4;
            want = &want[(i + if v == 1 { 2 } else { 1 })..];
        }
        let builtin =
            self.cur_file_ref().is_some_and(|f| self.sm.file_name(f.file) == "<built-in>");
        if !builtin {
            self.emit(Diag::new(DiagId::pp_line_marker_ext, s.tok.span));
        }
        let name = name.filter(|n| !(exit && n.is_empty()));
        if let Some(f) = self.cur_file() {
            if enter {
                f.marker_depth += 1;
            } else if exit {
                f.marker_depth -= 1;
            }
        }
        self.finish_directive();
        let flag = if enter { Some(1) } else { exit.then_some(2) };
        self.add_line_note(line, name.as_deref(), Some((system, extern_c)), flag);
    }

    /// `#ident "text"` / `#sccs "text"`.
    fn do_ident(&mut self, name: PpTok) {
        self.emit(Diag::new(DiagId::pp_ident_ext, name.tok.span));
        let s = self.lex();
        if !matches!(s.kind(), TokKind::StringLit(Encoding::Ordinary | Encoding::Wide)) {
            self.emit(Diag::new(DiagId::pp_malformed_ident, s.tok.span));
            return;
        }
        if s.has(TokFlags::UD_SUFFIX) {
            self.emit(Diag::new(DiagId::pp_string_udl, s.tok.span));
            return;
        }
        self.check_eod("ident", false);
        let text = self.spelling(&s.tok).into_owned();
        self.callbacks.ident(name.tok.span, &text);
        self.queue(Marker::Ident { span: name.tok.span, text });
    }

    /// A `module` / `import` / `export` identifier at the start of a line
    /// ([cpp.pre]/1): if the next tokens on the line make it a module or
    /// import directive, queues [`Marker::Module`]. The tokens themselves
    /// are then returned as normal text ([cpp.module]/3, [cpp.import]/4).
    /// With modules enabled the directive is consumed instead
    /// (`crate::modules`) and true is returned.
    pub(crate) fn maybe_module_directive(&mut self, t: Token, s: Symbol) -> bool {
        let top = self.frames.len() - 1;
        let same = |x: &Token| {
            !x.flags.contains(TokFlags::START_OF_LINE)
                && !matches!(x.kind, TokKind::Eod | TokKind::Eof)
        };
        let n1 = self.lex_raw_from(top);
        let mut n2 = None;
        let mut kw = s;
        let export = s == self.syms.export;
        let mut next = n1;
        if export {
            match n1.kind {
                TokKind::Identifier(k)
                    if same(&n1) && (k == self.syms.module || k == self.syms.import) =>
                {
                    let n = self.lex_raw_from(top);
                    n2 = Some(n);
                    kw = k;
                    next = n;
                }
                _ => {
                    self.unlex_file_tok(n1);
                    return false;
                }
            }
        }
        let import = kw == self.syms.import;
        let ok = same(&next)
            && match next.kind {
                TokKind::Identifier(_) | TokKind::Punct(Punct::Colon) => true,
                TokKind::Punct(Punct::Semi) => !import,
                TokKind::Punct(Punct::Less)
                | TokKind::StringLit(Encoding::Ordinary)
                | TokKind::HeaderName => import,
                _ => false,
            };
        if let Some(n) = n2 {
            self.unlex_file_tok(n);
        }
        self.unlex_file_tok(n1);
        if !ok {
            return false;
        }
        // Preprocessing only (`ModuleOptions::text`): a header-unit
        // import is performed, everything else stays text.
        let header =
            import && !matches!(next.kind, TokKind::Identifier(_) | TokKind::Punct(Punct::Colon));
        if self.modules.as_ref().is_some_and(|m| !m.opts.text || header) {
            self.module_directive(t, export, import);
            return true;
        }
        if let TokKind::Identifier(n) = next.kind
            && self.macros.get(n).is_some_and(|d| !d.function_like)
        {
            let sp = self.interner.as_str(n).to_string();
            self.emit(Diag::new(DiagId::pp_module_name_is_macro, next.span).arg(sp));
        }
        self.queue(Marker::Module { span: t.span, export, import, directive: None });
        false
    }
}

/// `Symbol -> Dir` for the directive names, interned once per
/// preprocessor: a table indexed by symbol index (offset by the smallest
/// directive symbol), so the per-directive lookup is one bounds check
/// instead of a string comparison.
pub(crate) struct DirTable {
    base: u32,
    /// `Dir::ALL` index + 1, or 0 for "not a directive name".
    slots: Box<[u8]>,
}

impl DirTable {
    /// Above this many slots the table falls back to string matching.
    const MAX_SLOTS: u32 = 1 << 16;

    pub(crate) fn new(interner: &Interner) -> Self {
        let syms = Dir::NAMES.map(|n| interner.intern(n).index());
        let base = syms.iter().copied().min().unwrap_or(0);
        let span = syms.iter().copied().max().unwrap_or(0) - base + 1;
        if span > Self::MAX_SLOTS {
            return DirTable { base: 0, slots: Box::new([]) };
        }
        let mut slots = vec![0u8; span as usize].into_boxed_slice();
        for (i, s) in syms.iter().enumerate() {
            slots[(s - base) as usize] = i as u8 + 1;
        }
        DirTable { base, slots }
    }

    pub(crate) fn get(&self, s: Symbol, interner: &Interner) -> Option<Dir> {
        if self.slots.is_empty() {
            return Dir::from_name(interner.as_str(s));
        }
        let slot = *self.slots.get(s.index().checked_sub(self.base)? as usize)?;
        Dir::ALL.get(usize::from(slot).checked_sub(1)?).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{Dir, DirTable};
    use kiln_lex::Interner;

    /// [cpp.pre]/1: the symbol table classifies exactly the directive
    /// names, also when the interner already held other strings (so the
    /// directive symbols are not contiguous).
    #[test]
    fn cpp_pre_dir_table_matches_names() {
        for warm in [0usize, 3, 300] {
            let interner = Interner::new();
            for i in 0..warm {
                interner.intern(&format!("w{i}"));
                if i == 1 {
                    interner.intern("endif");
                }
            }
            let table = DirTable::new(&interner);
            for (name, dir) in Dir::NAMES.iter().zip(Dir::ALL) {
                assert_eq!(Dir::from_name(name), Some(dir));
                assert_eq!(table.get(interner.intern(name), &interner), Some(dir), "{name}");
            }
            for other in ["w0", "IF", "defined", "include_nexts", "x"] {
                let s = interner.intern(other);
                assert_eq!(table.get(s, &interner), None, "{other}");
                assert_eq!(Dir::from_name(other), None);
            }
        }
    }
}
