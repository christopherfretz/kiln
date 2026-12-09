//! Written ranges (spec/pp.md "Written ranges", WP-4966): the file bytes
//! a token span is written as, and the place they are in (file text, the
//! argument text of an invocation, or a replacement list), or why there
//! are none.

use kiln_lex::Punct;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use kiln_source::fx::FxHashMap;

use super::{
    DefIx, EntryKind, ExpFlags, ExpIx, IX_MASK, IncContext, Origin, PpRecord, RecordFlags,
};
use crate::tok::PpTok;

mod lines;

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
    /// The first byte.
    pub lo: u32,
    /// The byte after the last.
    pub hi: u32,
    /// Where the bytes are.
    pub place: Place,
}

/// Why a token span has no [`Written`] range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWritten {
    /// The span's tokens are not all written in one place (a parameter
    /// next to body tokens, an invocation's result next to file text, two
    /// uses of an argument), or its bytes hold text that is none of its
    /// tokens (an invocation, `__VA_OPT__`).
    Mixed,
    /// A token of the span is spelled in scratch space (`#`, `##`, a
    /// builtin, `_Pragma` text, `#embed`), or the bytes hold a `#` or `##`
    /// operation of a replacement list.
    Made,
    /// The tokens are written outside every source file (the predefines,
    /// the command line, a declaration image, a buffer whose text is not
    /// the file's).
    NotAFile,
    /// The bytes hold a directive line, or the span is in a directive.
    Directive,
    /// The bytes are in an invocation whose arguments error recovery
    /// regrouped.
    Regrouped,
    /// The record does not know the span's tokens (not recorded, a gap,
    /// an invalid or empty span).
    Unknown,
}

/// The tables of [`PpRecord::written_range`], built on first use: every
/// expansion's name location (a span's bytes must not hold an
/// invocation), which expansions made a token in scratch space (theirs or
/// a nested one's), and the directive lines of each file queried.
#[derive(Debug, Default)]
pub(super) struct NameIndex {
    /// `exps.len()` and `entries.len()` when `names` and `made` were built.
    upto: (usize, usize),
    /// Name location and `ExpIx`, sorted.
    names: Vec<(u32, u32)>,
    /// One bit per expansion.
    made: Vec<u64>,
    lines: FxHashMap<FileId, lines::Lines>,
}

impl NameIndex {
    pub(super) fn bytes(&self) -> usize {
        self.names.capacity() * size_of::<(u32, u32)>()
            + self.made.capacity() * size_of::<u64>()
            + self.lines.capacity() * (size_of::<(FileId, lines::Lines)>() + 1)
            + self.lines.values().map(lines::Lines::bytes).sum::<usize>()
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
    /// of the last.
    pub fn written_range(&self, sm: &SourceManager, span: Span) -> Result<Written, NoWritten> {
        self.written(sm, span)
    }
}

impl PpRecord {
    fn written(&self, sm: &SourceManager, span: Span) -> Result<Written, NoWritten> {
        let gaps = RecordFlags::TRUNCATED.0 | RecordFlags::LOC_SPACE_EXHAUSTED.0;
        if !self.is_full() || self.flags.get().0 & gaps != 0 {
            return Err(NoWritten::Unknown);
        }
        let (mut lo, mut hi) = (span.lo, span.hi);
        if !lo.is_valid() || !hi.is_valid() || lo == hi {
            return Err(NoWritten::Unknown);
        }
        let mut arg = None;
        for _ in 0..MAX_HOPS {
            if lo > hi
                && sm.entry_bounds(lo).is_some()
                && sm.entry_bounds(lo) == sm.entry_bounds(hi)
            {
                // Inverted in one location space.
                return Err(NoWritten::Unknown);
            }
            match (sm.is_macro_loc(lo), sm.is_macro_loc(hi)) {
                (false, false) => return self.written_file(sm, lo, hi, arg),
                (true, true) => {}
                (true, false) => return Err(self.end_refusal(sm, lo, hi, lo)),
                (false, true) => return Err(self.end_refusal(sm, lo, hi, hi)),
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
                    self.check_exp(exp)?;
                    if a.base == b.base
                        && let Some(why) = self.invoked_in(lo, hi)
                    {
                        return Err(why);
                    }
                    lo = sm.immediate_spelling_loc(lo);
                    hi = sm.immediate_spelling_loc(hi);
                    arg = Some((exp, i));
                }
                (ExpansionKind::Macro { .. }, ExpansionKind::Macro { .. }) if a.base == b.base => {
                    return self.written_body(sm, a.base, lo, hi);
                }
                _ => return Err(self.mixed(sm, lo, hi)),
            }
        }
        Err(NoWritten::Unknown)
    }

    /// `Mixed`, or `Made` when an invocation written in the file wholly
    /// between the invocations holding `lo` and `hi` made a token in
    /// scratch space: those tokens are in the span. (Scratch tokens of the
    /// invocations holding the ends may be outside it, so they are not
    /// looked at.)
    fn mixed(&self, sm: &SourceManager, lo: Loc, hi: Loc) -> NoWritten {
        let flo = if lo.is_macro() { sm.expansion_span(lo).hi.with_offset(1) } else { lo };
        let fhi = sm.expansion_loc(hi);
        let made = flo.is_file()
            && fhi.is_file()
            && flo < fhi
            && sm.same_entry_distance(flo, fhi).is_some()
            && self.invoked_in(flo, fhi) == Some(NoWritten::Made);
        if made { NoWritten::Made } else { NoWritten::Mixed }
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

    /// Why the span `[lo, hi)` with one end at the macro location `at` and
    /// the other in a file has no range.
    fn end_refusal(&self, sm: &SourceManager, lo: Loc, hi: Loc, at: Loc) -> NoWritten {
        match sm.expansion_info(at) {
            None => NoWritten::Unknown,
            Some(i) => match self.plain_end(i.kind, i.base) {
                Err(why) => why,
                Ok(()) => self.mixed(sm, lo, hi),
            },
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
        if sm.is_snapshot_prefix_loc(lo) {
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
        let text = sm.text(file);
        if a >= b || text.len() < b as usize {
            return Err(NoWritten::Unknown);
        }
        self.written
            .borrow_mut()
            .lines
            .entry(file)
            .or_insert_with(|| lines::scan(text.as_bytes()))
            .check(a, b)?;
        if let Some(why) = self.invoked_in(lo, hi) {
            return Err(why);
        }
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
        match (self.body_markup(mac, first, last), self.invoked_in(lo, hi)) {
            (Some(NoWritten::Made), _) | (_, Some(NoWritten::Made)) => {
                return Err(NoWritten::Made);
            }
            (Some(why), _) | (_, Some(why)) => return Err(why),
            (None, None) => {}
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
        if !only_spliced_newlines(bytes.as_bytes()) {
            return Err(NoWritten::Directive);
        }
        let toks =
            (u32::try_from(first).unwrap_or(u32::MAX), u32::try_from(last).unwrap_or(u32::MAX));
        Ok(Written { file, lo: start, hi: end, place: Place::Body { def, toks } })
    }

    /// Why body tokens `first..=last` of `mac` are not written as themselves: a `#`
    /// or `##` operation (`Made`), a parameter or `__VA_OPT__` markup
    /// (`Mixed`); `Made` first.
    fn body_markup(
        &self,
        mac: &crate::macros::MacroDef,
        first: usize,
        last: usize,
    ) -> Option<NoWritten> {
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
                if paste(k) || (mac.function_like && tok.is_punct(Punct::Hash)) {
                    return Some(NoWritten::Made);
                }
                mixed |= closes || param(tok);
            }
            k += 1;
        }
        mixed.then_some(NoWritten::Mixed)
    }

    /// `Made` when an expansion whose name is in `[lo, hi)` (one location
    /// space) made a token in scratch space, or a nested one did; `Mixed`
    /// when there is one; else `None`.
    fn invoked_in(&self, lo: Loc, hi: Loc) -> Option<NoWritten> {
        let mut ix = self.written.borrow_mut();
        if ix.upto != (self.exps.len(), self.entries.len()) {
            let mut names: Vec<(u32, u32)> = (self.exps.iter().enumerate())
                .filter(|(_, x)| x.name.is_valid())
                .map(|(i, x)| (x.name.to_raw(), i as u32))
                .collect();
            names.sort_unstable();
            names.shrink_to_fit();
            let mut made = vec![0u64; self.exps.len().div_ceil(64)];
            for &(_, v) in &self.entries {
                if EntryKind::from_bits(v >> 28).made().is_none() {
                    continue;
                }
                let mut e = v & IX_MASK;
                for _ in 0..MAX_HOPS {
                    let (w, bit) = (e as usize / 64, 1u64 << (e % 64));
                    if e == IX_MASK || w >= made.len() || made[w] & bit != 0 {
                        break;
                    }
                    made[w] |= bit;
                    e = self.exps[e as usize].parent & IX_MASK;
                }
            }
            ix.names = names;
            ix.made = made;
            ix.upto = (self.exps.len(), self.entries.len());
        }
        let p = ix.names.partition_point(|&(n, _)| n < lo.to_raw());
        let mut why = None;
        for &(n, e) in &ix.names[p..] {
            if n >= hi.to_raw() {
                break;
            }
            if ix.made.get(e as usize / 64).is_some_and(|w| w & (1 << (e % 64)) != 0) {
                return Some(NoWritten::Made);
            }
            why = Some(NoWritten::Mixed);
        }
        why
    }
}

/// Whether every newline of a replacement list's bytes ends a line splice.
fn only_spliced_newlines(t: &[u8]) -> bool {
    let mut i = 0;
    while i < t.len() {
        let n = lines::splice_len(t, i);
        if n > 0 {
            i += n;
        } else if matches!(t[i], b'\n' | b'\r') {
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
        assert!(only_spliced_newlines(b"a::b \\\n ::c\\\r\nd\\ \n\re"));
        assert!(!only_spliced_newlines(b"a /*\n*/ b"));
        assert!(!only_spliced_newlines(b"a /*\r*/ b"));
        assert!(!only_spliced_newlines(b"a ??/\n b"));
    }
}
