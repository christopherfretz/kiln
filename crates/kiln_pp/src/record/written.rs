//! Written ranges (spec/pp.md "Written ranges", WP-4966): the file bytes
//! a token span is written as, and the place they are in (file text, the
//! argument text of an invocation, or a replacement list), or why there
//! are none.

use kiln_lex::{Punct, line_splice_end, skip_line_splices};
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use super::lazy::IndexRef;
use super::{DefIx, ExpFlags, ExpIx, IncContext, Origin, PpRecord, RecordFlags};
use crate::tok::PpTok;

/// Where the bytes of a [`Written`] range are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Directly in a main or included source file.
    File,
    /// In the text of argument `arg` of invocation `exp`, written in that
    /// file: the innermost such invocation whose argument holds the bytes.
    Arg {
        /// The invocation.
        exp: ExpIx,
        /// The argument's index.
        arg: u32,
    },
    /// In the replacement list of `def`: body tokens `toks.0..=toks.1`.
    Body {
        /// The definition.
        def: DefIx,
        /// The first and last body token indices (inclusive).
        toks: (u32, u32),
    },
}

/// The bytes `[lo, hi)` of `file`'s text that a token span is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    /// The file whose text holds the bytes.
    pub file: FileId,
    /// The first byte of the first token, after the line splices directly
    /// before it (which are inside `Token::span`).
    pub lo: u32,
    /// The byte after the last.
    pub hi: u32,
    /// Where the bytes are.
    pub place: Place,
}

/// Why a token span has no [`Written`] range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWritten {
    /// The span's tokens are not written as one run of file bytes: part of
    /// an invocation's result next to file text, body tokens next to a
    /// parameter's, part of a replacement list holding an invocation or
    /// markup, and no end in scratch space.
    Mixed,
    /// Not written as one run of file bytes, and its first or last token
    /// is spelled in scratch space (`#`, `##`, a builtin, `_Pragma` text,
    /// `#embed`); or the bytes take in a `__COUNTER__` that was expanded.
    Made,
    /// The tokens are written outside every source file (the predefines,
    /// the command line, a declaration image, a buffer whose text is not
    /// the file's).
    NotAFile,
    /// The bytes meet a directive's (or a skipped group's), or take in a
    /// `_Pragma` that ran, or the span is in a directive.
    Directive,
    /// The bytes are in an invocation whose arguments error recovery
    /// regrouped.
    Regrouped,
    /// The record does not know the span's tokens (not recorded, a gap,
    /// an invalid or empty span).
    Unknown,
}

/// The tables of [`PpRecord::written_range`], built on first use (once,
/// whatever the threads, [`super::lazy::LazyIndex`]) and again after the
/// record grew: every expansion's name location (a replacement-list range
/// must not hold an invocation), and the directive bytes sorted and
/// joined.
#[derive(Debug, Default)]
pub(super) struct NameIndex {
    names: Vec<u32>,
    /// `(lo, hi)` raw file locations, sorted, disjoint.
    dirs: Vec<(u32, u32)>,
}

impl NameIndex {
    pub(super) fn bytes(&self) -> usize {
        self.names.capacity() * size_of::<u32>() + self.dirs.capacity() * size_of::<(u32, u32)>()
    }
}

/// Bound on the argument hops of one query (every hop moves to an older
/// entry, so a chain is finite; the bound only guards a malformed table).
const MAX_HOPS: u32 = 4096;

record_methods! {
    /// The bytes `span`'s tokens are written as, with their place (spec/pp.md
    /// "Written ranges"). `Ok` means that replacing those bytes replaces
    /// exactly the span's tokens, at every landing of them, and nothing
    /// else. `span` is half-open, from the first token's location to the end
    /// of the last. Line splices directly before the first token are not in
    /// the bytes, although the token's location is at the first of them; the
    /// splices after its first byte are.
    pub fn written_range(&self, sm: &SourceManager, span: Span) -> Result<Written, NoWritten> {
        self.written(sm, span)
    }

    /// Identifies one already lexed file token as a macro argument or a
    /// replacement-list token, including a token that is never delivered.
    /// The caller supplies the full span of the file token.
    ///
    /// `Ok(None)` denotes plain file text or an operator or parameter of
    /// a replacement list. `Err` denotes missing or unusable evidence.
    ///
    /// # Errors
    /// The record is incomplete, the token does not have a usable span,
    /// or its argument was collected across an unsupported directive.
    pub fn written_macro_token(
        &self,
        sm: &SourceManager,
        token: Span,
    ) -> Result<Option<Written>, NoWritten> {
        self.written_macro_token_inner(sm, token)
    }

    /// The source bytes `[lo, hi)` of body tokens `first..=last` (inclusive)
    /// in macro definition `def`'s replacement list, with
    /// `place = Place::Body { def, toks: (first, last) }` (spec/pp.md
    /// "Written ranges", WP-5023).
    ///
    /// Returns `None` if the record is not [`super::PpRecordScope::Full`],
    /// `def` is out of range, `first > last`, `last` is past the end of
    /// `def`'s replacement list, the record hit `LOC_SPACE_EXHAUSTED`, or
    /// `def` was not defined in a current source file (builtins, predefines,
    /// `-D`, or a file buffer without current source text). Unlike
    /// [`Self::written_range`], this returns the direct replacement-list
    /// bytes even when the range includes `#`, `##`, parameters, or
    /// `__VA_OPT__` tokens. As there, line splices directly before the
    /// first token are not in the bytes.
    pub fn body_tokens(
        &self,
        sm: &SourceManager,
        def: DefIx,
        first: u32,
        last: u32,
    ) -> Option<Written> {
        self.body_tokens_inner(sm, def, first, last)
    }
}

impl PpRecord {
    fn written_macro_token_inner(
        &self,
        sm: &SourceManager,
        token: Span,
    ) -> Result<Option<Written>, NoWritten> {
        use super::fates::{DIR, OPERATOR, TOP, body_classes};
        let Span { lo, hi } = token;
        let gaps = RecordFlags::TRUNCATED.0 | RecordFlags::LOC_SPACE_EXHAUSTED.0;
        if !self.is_full()
            || self.flags.get().0 & gaps != 0
            || !lo.is_file()
            || !hi.is_file()
            || lo >= hi
        {
            return Err(NoWritten::Unknown);
        }
        let ix = self.fate_index(sm);
        if let Some(d) = ix.def_at(lo) {
            let def = DefIx::from_index(d as usize);
            let body = &self.def(def).def;
            let off = lo.to_raw() - body.def_start.to_raw();
            let Ok(i) = body.rel.binary_search_by_key(&off, |&(start, _)| start) else {
                return Ok(None);
            };
            if body_classes(body, self.va_opt)[i] & OPERATOR != 0 {
                return Ok(None);
            }
            if body.body[i].tok.span != token {
                return Err(NoWritten::Unknown);
            }
            let i = u32::try_from(i).map_err(|_| NoWritten::Unknown)?;
            return self.body_tokens_inner(sm, def, i, i).map(Some).ok_or(NoWritten::NotAFile);
        }
        let Some((e, a)) = ix.collector(lo, TOP).or_else(|| ix.collector(lo, DIR)) else {
            return Ok(None);
        };
        let exp = ExpIx(e);
        self.check_exp(exp)?;
        self.written_file(sm, lo, hi, Some((exp, a))).map(Some)
    }

    fn body_tokens_inner(
        &self,
        sm: &SourceManager,
        def: DefIx,
        first: u32,
        last: u32,
    ) -> Option<Written> {
        if !self.is_full()
            || self.flags.get().0 & RecordFlags::LOC_SPACE_EXHAUSTED.0 != 0
            || first > last
        {
            return None;
        }
        let definition = self.defs.get(def.index())?;
        if !definition.source.is_file() || !self.spelling_has_current_source(sm, definition.hash) {
            return None;
        }
        let body = &definition.def.body;
        let first_tok = body.get(first as usize)?;
        let last_tok = body.get(last as usize)?;
        let lo = first_tok.tok.span.lo;
        let hi = last_tok.tok.span.hi;
        if !lo.is_file()
            || !hi.is_file()
            || sm.is_written_in_scratch_space(lo)
            || sm.same_entry_distance(lo, hi).is_none()
        {
            return None;
        }
        let (file, start) = sm.offset_of(lo)?;
        let (f2, end) = sm.offset_of(hi)?;
        if f2 != file || start >= end {
            return None;
        }
        let start = self.first_byte(sm.text(file), start, end)?;
        Some(Written { file, lo: start, hi: end, place: Place::Body { def, toks: (first, last) } })
    }

    /// The first byte of the token at `[lo, hi)`'s start: `lo` after the
    /// line splices there, as the unit's lexer has them. `None` when that
    /// leaves no byte of `text`.
    fn first_byte(&self, text: &str, lo: u32, hi: u32) -> Option<u32> {
        text.get(lo as usize..hi as usize)?;
        let first = skip_line_splices(text, lo as usize, self.trigraphs());
        u32::try_from(first).ok().filter(|&first| first < hi)
    }

    fn written(&self, sm: &SourceManager, span: Span) -> Result<Written, NoWritten> {
        let gaps = RecordFlags::TRUNCATED.0 | RecordFlags::LOC_SPACE_EXHAUSTED.0;
        if !self.is_full() || self.flags.get().0 & gaps != 0 {
            return Err(NoWritten::Unknown);
        }
        if !span.lo.is_valid() || !span.hi.is_valid() || span.lo == span.hi {
            return Err(NoWritten::Unknown);
        }
        // W1 step 1: where the tokens are written (an argument's text, a
        // part of a replacement list, file text).
        let (mut levels, mut hops) = (Vec::new(), Vec::new());
        let e = match self.place(sm, span.lo, span.hi, &mut levels, &mut hops) {
            Ok(w) => return Ok(w),
            Err(e) => e,
        };
        // Step 2: the file bytes `editable_range` gives (taking in whole
        // invocations) at the innermost level that has some, so a whole
        // expansion of one argument gives the argument's bytes. Uses the raw
        // mapping so `written_file` reports `Directive` / `Made` for volatile
        // events instead of falling back to `Mixed`.
        for (k, &(lo, hi)) in levels.iter().enumerate().rev() {
            if let Some(f) = sm.editable_range_raw(Span::new(lo, hi)) {
                return self.written_file(sm, f.lo, f.hi, self.arg_holding(&hops[..k], f));
            }
        }
        match e {
            NoWritten::Mixed if end_made(sm, span.lo, span.hi) => Err(NoWritten::Made),
            e => Err(e),
        }
    }

    /// Step 1 of the written range of `[lo, hi)`: while both ends are in
    /// one argument use they move to their immediate spelling
    /// (`editable_file_range` rule 4), level by level, to file text or a
    /// replacement list, or a refusal (`Mixed` standing for `Made` too).
    /// `levels` gets each level's ends and `hops` each move's invocation
    /// and argument; a move through an expansion that is refused
    /// (`Regrouped`, `IN_DIRECTIVE`) leaves no level.
    fn place(
        &self,
        sm: &SourceManager,
        mut lo: Loc,
        mut hi: Loc,
        levels: &mut Vec<(Loc, Loc)>,
        hops: &mut Vec<(ExpIx, u32)>,
    ) -> Result<Written, NoWritten> {
        for _ in 0..MAX_HOPS {
            if lo > hi
                && sm.entry_bounds(lo).is_some()
                && sm.entry_bounds(lo) == sm.entry_bounds(hi)
            {
                // Inverted in one location space.
                return Err(NoWritten::Unknown);
            }
            levels.push((lo, hi));
            match (sm.is_macro_loc(lo), sm.is_macro_loc(hi)) {
                (false, false) => return self.written_file(sm, lo, hi, hops.last().copied()),
                (true, true) => {}
                (true, false) => return Err(self.end_refusal(sm, lo)),
                (false, true) => return Err(self.end_refusal(sm, hi)),
            }
            let (Some(a), Some(b)) = (sm.expansion_info(lo), sm.expansion_info(hi)) else {
                return Err(NoWritten::Unknown);
            };
            self.plain_end(a.kind, a.base)?;
            self.plain_end(b.kind, b.base)?;
            match (a.kind, b.kind) {
                // `editable_file_range` rule 4: one use of one parameter.
                (ExpansionKind::MacroArg, ExpansionKind::MacroArg)
                    if a.expansion.lo == b.expansion.lo =>
                {
                    let Origin::Arg { exp, arg: i, .. } = self.origin_seen::<false>(sm, lo) else {
                        return Err(NoWritten::Unknown);
                    };
                    if let Err(e) = self.check_exp(exp) {
                        levels.clear();
                        return Err(e);
                    }
                    lo = sm.immediate_spelling_loc(lo);
                    hi = sm.immediate_spelling_loc(hi);
                    hops.push((exp, i));
                }
                (ExpansionKind::Macro { .. }, ExpansionKind::Macro { .. }) if a.base == b.base => {
                    return self.written_body(sm, a.base, lo, hi);
                }
                _ => return Err(NoWritten::Mixed),
            }
        }
        Err(NoWritten::Unknown)
    }

    /// W3: the innermost of the invocations `hops` went through whose
    /// argument, written in the file, holds the bytes `f`.
    fn arg_holding(&self, hops: &[(ExpIx, u32)], f: Span) -> Option<(ExpIx, u32)> {
        hops.iter().rev().copied().find(|&(exp, i)| {
            self.args(exp)
                .nth(i as usize)
                .is_some_and(|a| a.span.lo.is_file() && a.span.lo <= f.lo && f.hi <= a.span.hi)
        })
    }

    /// `Made` or `Unknown` for an end in a made or unrecorded entry.
    fn plain_end(&self, kind: ExpansionKind, base: Loc) -> Result<(), NoWritten> {
        match kind {
            ExpansionKind::Embed => Err(NoWritten::Made),
            ExpansionKind::MacroArg => Ok(()),
            ExpansionKind::Macro { .. } => match self.row(base) {
                None | Some((_, None)) => Err(NoWritten::Unknown),
                Some((k, _)) if k.made().is_some() => Err(NoWritten::Made),
                Some(_) => Ok(()),
            },
        }
    }

    /// Why a span with one end at the macro location `at` and the other in
    /// a file has no range.
    fn end_refusal(&self, sm: &SourceManager, at: Loc) -> NoWritten {
        match sm.expansion_info(at) {
            None => NoWritten::Unknown,
            Some(i) => self.plain_end(i.kind, i.base).err().unwrap_or(NoWritten::Mixed),
        }
    }

    /// `Regrouped` or `Directive` for an expansion the bytes are in.
    fn check_exp(&self, e: ExpIx) -> Result<(), NoWritten> {
        let flags = self.exps.get(e.index()).map_or(0, |x| (x.parent >> 28) as u8);
        if flags & ExpFlags::REGROUPED.bits() != 0 {
            Err(NoWritten::Regrouped)
        } else if flags & ExpFlags::IN_DIRECTIVE.bits() != 0 {
            Err(NoWritten::Directive)
        } else {
            Ok(())
        }
    }

    /// `[lo, hi)` in one file: `File`, or `Arg` after argument hops.
    fn written_file(
        &self,
        sm: &SourceManager,
        lo: Loc,
        hi: Loc,
        arg: Option<(ExpIx, u32)>,
    ) -> Result<Written, NoWritten> {
        if sm.is_written_in_scratch_space(lo) {
            return Err(NoWritten::Made);
        }
        if sm.same_entry_distance(lo, hi).is_none() {
            return Err(NoWritten::Mixed);
        }
        if self.meets_directive(lo, hi) {
            return Err(NoWritten::Directive);
        }
        if self.counter_in(lo, hi) {
            return Err(NoWritten::Made);
        }
        // A restored prefix is known when its record was carried (WP-5043);
        // under `RESTORED` its rows may be absent.
        if sm.is_snapshot_prefix_loc(lo) && self.flags.get().contains(RecordFlags::RESTORED) {
            return Err(NoWritten::Unknown);
        }
        if !matches!(self.inclusion_of(sm, lo), IncContext::Main | IncContext::Inclusion(_))
            || !self.spelling_has_current_source(sm, lo)
        {
            return Err(NoWritten::NotAFile);
        }
        let (Some((file, a)), Some((_, b))) = (sm.offset_of(lo), sm.offset_of(hi)) else {
            return Err(NoWritten::Unknown);
        };
        let Some(a) = self.first_byte(sm.text(file), a, b) else {
            return Err(NoWritten::Unknown);
        };
        let place = match arg {
            None => Place::File,
            Some((exp, arg)) => Place::Arg { exp, arg },
        };
        Ok(Written { file, lo: a, hi: b, place })
    }

    /// `[lo, hi)` in the replacement-list entry based at `base`.
    fn written_body(
        &self,
        sm: &SourceManager,
        base: Loc,
        lo: Loc,
        hi: Loc,
    ) -> Result<Written, NoWritten> {
        let Some((_, Some(exp))) = self.row(base) else { return Err(NoWritten::Unknown) };
        self.check_exp(exp)?;
        let def = self.exps[exp.index()].def;
        let definition = &self.defs[def.index()];
        if !definition.source.is_file() || !self.spelling_has_current_source(sm, definition.hash) {
            return Err(NoWritten::NotAFile);
        }
        let mac = &definition.def;
        let (Some(off_lo), Some(off_hi)) =
            (lo.to_raw().checked_sub(base.to_raw()), hi.to_raw().checked_sub(base.to_raw()))
        else {
            return Err(NoWritten::Unknown);
        };
        let first = mac.rel.partition_point(|&(_, tok_hi)| tok_hi <= off_lo);
        let Some(last) = mac.rel.partition_point(|&(tok_lo, _)| tok_lo < off_hi).checked_sub(1)
        else {
            return Err(NoWritten::Unknown);
        };
        if first > last || last >= mac.body.len() {
            return Err(NoWritten::Unknown);
        }
        if self.body_markup(mac, first, last) || self.invoked_in(lo, hi) {
            return Err(NoWritten::Mixed);
        }
        let (Some((file, start)), Some((f2, end))) =
            (sm.offset_of(sm.spelling_loc(lo)), sm.offset_of(sm.spelling_loc(hi)))
        else {
            return Err(NoWritten::Unknown);
        };
        let Some(bytes) = sm.text(file).get(start as usize..end as usize).filter(|_| f2 == file)
        else {
            return Err(NoWritten::Unknown);
        };
        if !only_spliced_newlines(bytes, self.trigraphs()) {
            return Err(NoWritten::Directive);
        }
        let Some(start) = self.first_byte(sm.text(file), start, end) else {
            return Err(NoWritten::Unknown);
        };
        let toks =
            (u32::try_from(first).unwrap_or(u32::MAX), u32::try_from(last).unwrap_or(u32::MAX));
        Ok(Written { file, lo: start, hi: end, place: Place::Body { def, toks } })
    }

    /// Whether body tokens `first..=last` of `mac` hold text that is not
    /// output as itself: a `#` or `##` operation, a parameter, `__VA_OPT__`
    /// markup.
    fn body_markup(&self, mac: &crate::macros::MacroDef, first: usize, last: usize) -> bool {
        let body = &mac.body;
        let param = |tok: &PpTok| {
            mac.function_like && tok.ident().is_some_and(|s| mac.param_index(s).is_some())
        };
        let paste = |k: usize| {
            body[k].is_paste_op()
                || (k > 0 && body[k - 1].is_paste_op())
                || body.get(k + 1).is_some_and(PpTok::is_paste_op)
        };
        let mut mixed = false;
        // Unmatched `(` of the open `__VA_OPT__` (0: none).
        let mut va_parens = 0u32;
        let mut k = 0;
        while k <= last {
            let tok = &body[k];
            if mac.variadic
                && va_parens == 0
                && tok.ident() == Some(self.va_opt)
                && body.get(k + 1).is_some_and(|n| n.is_punct(Punct::LParen))
            {
                mixed |= k + 1 >= first;
                va_parens = 1;
                k += 2;
                continue;
            }
            let closes = va_parens > 0 && {
                if tok.is_punct(Punct::LParen) {
                    va_parens += 1;
                } else if tok.is_punct(Punct::RParen) {
                    va_parens -= 1;
                }
                va_parens == 0
            };
            if k >= first {
                mixed |= closes
                    || param(tok)
                    || paste(k)
                    || (mac.function_like && tok.is_punct(Punct::Hash));
            }
            k += 1;
        }
        mixed
    }

    /// While recording: a `_Pragma` ran (`pragma`) or a `__COUNTER__` was
    /// expanded, written or taken in at the locations `points`; the file
    /// locations are kept (a pragma's first byte as directive bytes).
    pub(crate) fn push_volatile(&mut self, points: &[Loc], pragma: bool) {
        for &p in points.iter().filter(|p| p.is_file()) {
            if pragma {
                self.push_directive_bytes(p, p.with_offset(1));
            } else {
                let at = self.counter_at.partition_point(|&c| c < p);
                if self.counter_at.get(at) != Some(&p) {
                    self.counter_at.insert(at, p);
                }
            }
        }
    }

    /// Whether the file bytes `[lo, hi)` take in a `__COUNTER__`.
    fn counter_in(&self, lo: Loc, hi: Loc) -> bool {
        let at = self.counter_at.partition_point(|&c| c < lo);
        self.counter_at.get(at).is_some_and(|&c| c < hi)
    }

    /// While recording: the bytes `[lo, hi)` of one file are a directive's
    /// or a skipped group's.
    pub(crate) fn push_directive_bytes(&mut self, lo: Loc, hi: Loc) {
        if !self.is_full() || !lo.is_file() || !hi.is_file() || lo >= hi {
            return;
        }
        self.written.reset();
        match self.dir_bytes.last_mut() {
            Some(last) if last.0 <= lo && lo <= last.1 => last.1 = last.1.max(hi),
            _ => self.dir_bytes.push((lo, hi)),
        }
    }

    /// The tables, built on first use.
    fn index(&self) -> IndexRef<'_, NameIndex> {
        self.written.get((self.exps.len(), self.dir_bytes.len()), || {
            let mut names: Vec<u32> =
                self.exps.iter().filter(|x| x.name.is_valid()).map(|x| x.name.to_raw()).collect();
            names.sort_unstable();
            names.shrink_to_fit();
            let mut v: Vec<(u32, u32)> =
                self.dir_bytes.iter().map(|&(lo, hi)| (lo.to_raw(), hi.to_raw())).collect();
            v.sort_unstable();
            let mut dirs: Vec<(u32, u32)> = Vec::with_capacity(v.len());
            for (lo, hi) in v {
                match dirs.last_mut() {
                    Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
                    _ => dirs.push((lo, hi)),
                }
            }
            dirs.shrink_to_fit();
            NameIndex { names, dirs }
        })
    }

    /// Whether an expansion's name is in `[lo, hi)` (one location space).
    fn invoked_in(&self, lo: Loc, hi: Loc) -> bool {
        let ix = self.index();
        let p = ix.names.partition_point(|&n| n < lo.to_raw());
        ix.names.get(p).is_some_and(|&n| n < hi.to_raw())
    }

    /// Whether the file bytes `[lo, hi)` meet a directive's or a skipped
    /// group's.
    fn meets_directive(&self, lo: Loc, hi: Loc) -> bool {
        let ix = self.index();
        let p = ix.dirs.partition_point(|&(_, end)| end <= lo.to_raw());
        ix.dirs.get(p).is_some_and(|&(start, _)| start < hi.to_raw())
    }
}

/// Whether the first or the last token of `[lo, hi)` is spelled in scratch
/// space.
fn end_made(sm: &SourceManager, lo: Loc, hi: Loc) -> bool {
    // A location in the last token: its start is not known.
    let last = Loc::from_raw(hi.to_raw().wrapping_sub(1));
    [lo, last].into_iter().any(|l| sm.is_written_in_scratch_space(sm.spelling_loc(l)))
}

/// Whether every newline of a replacement list's bytes ends a line splice.
fn only_spliced_newlines(text: &str, trigraphs: bool) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end) = line_splice_end(text, i, trigraphs) {
            i = end;
        } else if matches!(bytes[i], b'\n' | b'\r') {
            return false;
        } else {
            i += 1;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::only_spliced_newlines;

    #[test]
    fn body_newlines() {
        for trigraphs in [false, true] {
            assert!(only_spliced_newlines("a::b \\\n ::c\\\r\nd\\ \n\re", trigraphs));
            assert!(!only_spliced_newlines("a /*\n*/ b", trigraphs));
            assert!(!only_spliced_newlines("a /*\r*/ b", trigraphs));
            assert_eq!(only_spliced_newlines("a ??/\n b", trigraphs), trigraphs);
        }
    }
}
