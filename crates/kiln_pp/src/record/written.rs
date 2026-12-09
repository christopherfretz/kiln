//! Written ranges (spec/pp.md "Written ranges", WP-4966): the file bytes
//! a token span is written as, and the place they are in (file text, the
//! argument text of an invocation, or a replacement list), or why there
//! are none.

use std::cell::RefMut;
use std::cmp::Ordering;

use kiln_lex::Punct;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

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
    /// builtin, `_Pragma` text, `#embed`).
    Made,
    /// The tokens are written outside every source file (the predefines,
    /// the command line, a declaration image, a buffer whose text is not
    /// the file's).
    NotAFile,
    /// The bytes meet a directive's (or a skipped group's), or the span is
    /// in a directive.
    Directive,
    /// The bytes are in an invocation whose arguments error recovery
    /// regrouped.
    Regrouped,
    /// The record does not know the span's tokens (not recorded, a gap,
    /// an invalid or empty span).
    Unknown,
}

/// The tables of [`PpRecord::written_range`], built on first use and
/// rebuilt when the record grew: every expansion's name location (a span's
/// bytes must not hold an invocation), the directive bytes sorted and
/// joined, and the output tokens spelled in scratch space by where they
/// were expanded.
#[derive(Debug, Default)]
pub(super) struct NameIndex {
    /// `exps`, `dir_bytes` and `made_out` lengths when built.
    upto: (usize, usize, usize),
    names: Vec<u32>,
    /// `(lo, hi)` raw file locations, sorted, disjoint.
    dirs: Vec<(u32, u32)>,
    /// `(expansion location, token location)` raw, sorted.
    made: Vec<(u32, u32)>,
}

impl NameIndex {
    pub(super) fn bytes(&self) -> usize {
        self.names.capacity() * size_of::<u32>()
            + (self.dirs.capacity() + self.made.capacity()) * size_of::<(u32, u32)>()
    }
}

/// Bound on the argument hops of one query (every hop moves to an older
/// entry, so a chain is finite; the bound only guards a malformed table).
const MAX_HOPS: u32 = 4096;

/// Bound on the output tokens spelled in scratch space looked at for one
/// query (beyond it `Made` is not found and the answer stays `Mixed`).
const MAX_MADE: usize = 1 << 16;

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
        if !span.lo.is_valid() || !span.hi.is_valid() || span.lo == span.hi {
            return Err(NoWritten::Unknown);
        }
        match self.hops(sm, span.lo, span.hi) {
            Err(NoWritten::Mixed) if self.made_in(sm, span.lo, span.hi) => Err(NoWritten::Made),
            r => r,
        }
    }

    /// The written range of `[lo, hi)`, or why there is none, `Mixed`
    /// standing for `Made` too when a token of the span is in scratch
    /// space and no end is.
    fn hops(&self, sm: &SourceManager, mut lo: Loc, mut hi: Loc) -> Result<Written, NoWritten> {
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
                    self.check_exp(exp)?;
                    if a.base == b.base && self.invoked_in(lo, hi) {
                        return Err(NoWritten::Mixed);
                    }
                    lo = sm.immediate_spelling_loc(lo);
                    hi = sm.immediate_spelling_loc(hi);
                    arg = Some((exp, i));
                }
                (ExpansionKind::Macro { .. }, ExpansionKind::Macro { .. }) if a.base == b.base => {
                    return self.written_body(sm, a.base, lo, hi);
                }
                _ => return Err(NoWritten::Mixed),
            }
        }
        Err(NoWritten::Unknown)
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
        if a >= b || sm.text(file).len() < b as usize {
            return Err(NoWritten::Unknown);
        }
        if self.invoked_in(lo, hi) {
            return Err(NoWritten::Mixed);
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
        if !only_spliced_newlines(bytes.as_bytes()) {
            return Err(NoWritten::Directive);
        }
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

    /// While recording: the bytes `[lo, hi)` of one file are a directive's
    /// or a skipped group's.
    pub(crate) fn push_directive_bytes(&mut self, lo: Loc, hi: Loc) {
        if !self.is_full() || !lo.is_file() || !hi.is_file() || lo >= hi {
            return;
        }
        match self.dir_bytes.last_mut() {
            Some(last) if last.0 <= lo && lo <= last.1 => last.1 = last.1.max(hi),
            _ => self.dir_bytes.push((lo, hi)),
        }
    }

    /// While recording: the token at `at`, expanded at the file location
    /// `top`, is output and spelled in scratch space.
    pub(crate) fn push_made_out(&mut self, top: Loc, at: Loc) {
        if self.is_full() && top.is_file() {
            self.made_out.push((top, at));
        }
    }

    /// The tables, brought up to date.
    fn index(&self) -> RefMut<'_, NameIndex> {
        let mut ix = self.written.borrow_mut();
        let now = (self.exps.len(), self.dir_bytes.len(), self.made_out.len());
        if ix.upto.0 != now.0 {
            let mut names: Vec<u32> =
                self.exps.iter().filter(|x| x.name.is_valid()).map(|x| x.name.to_raw()).collect();
            names.sort_unstable();
            names.shrink_to_fit();
            ix.names = names;
        }
        if ix.upto.1 != now.1 {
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
            ix.dirs = dirs;
        }
        if ix.upto.2 != now.2 {
            let mut made: Vec<(u32, u32)> =
                self.made_out.iter().map(|&(at, t)| (at.to_raw(), t.to_raw())).collect();
            made.sort_unstable();
            made.shrink_to_fit();
            ix.made = made;
        }
        ix.upto = now;
        ix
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

    /// Whether a token output between the first token of `[lo, hi)` and
    /// its last (both included) is spelled in scratch space. The output
    /// order of two tokens is the order of their locations in the first
    /// entry where the chains of locations they were expanded at part.
    /// Where that is not known (they part in two entries), the token is
    /// not counted.
    fn made_in(&self, sm: &SourceManager, lo: Loc, hi: Loc) -> bool {
        // A location in the last token: its start is not known.
        let last = Loc::from_raw(hi.to_raw().wrapping_sub(1));
        let (Some(lc), Some(hc)) = (chain(sm, lo), chain(sm, last)) else { return false };
        let (top_lo, top_hi) = (lc[0].to_raw(), hc[0].to_raw());
        let ix = self.index();
        let p = ix.made.partition_point(|&(at, _)| at < top_lo);
        for &(at, tok) in ix.made[p..].iter().take(MAX_MADE) {
            if at > top_hi {
                break;
            }
            let Some(tc) = chain(sm, Loc::from_raw(tok)) else { continue };
            if matches!(order(sm, &tc, &lc), Some(Ordering::Greater | Ordering::Equal))
                && matches!(order(sm, &tc, &hc), Some(Ordering::Less | Ordering::Equal))
            {
                return true;
            }
        }
        false
    }
}

/// `at` and the locations it was expanded at (the invocation of a
/// replacement list, the parameter of an argument), outermost (a file
/// location) first.
fn chain(sm: &SourceManager, mut at: Loc) -> Option<Vec<Loc>> {
    let mut v = vec![at];
    while at.is_macro() {
        if v.len() > MAX_HOPS as usize {
            return None;
        }
        at = sm.expansion_info(at)?.expansion.lo;
        if !at.is_valid() {
            return None;
        }
        v.push(at);
    }
    v.reverse();
    Some(v)
}

/// The output order of two tokens by their [`chain`]s: at the first
/// location where they differ, when both are in one entry; `Equal` when one
/// chain starts the other.
fn order(sm: &SourceManager, x: &[Loc], y: &[Loc]) -> Option<Ordering> {
    for (&a, &b) in x.iter().zip(y) {
        if a != b {
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            return sm.same_entry_distance(lo, hi).map(|_| a.cmp(&b));
        }
    }
    Some(Ordering::Equal)
}

/// Whether every newline of a replacement list's bytes ends a line splice.
fn only_spliced_newlines(t: &[u8]) -> bool {
    let mut i = 0;
    while i < t.len() {
        let n = splice_len(t, i);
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

/// The length of a line splice at `i` (`\`, horizontal white space, a
/// line terminator: LF, CR, and in a splice LF CR and CR LF), or 0.
fn splice_len(t: &[u8], i: usize) -> usize {
    if t.get(i) != Some(&b'\\') {
        return 0;
    }
    let mut k = i + 1;
    while matches!(t.get(k), Some(b' ' | b'\t' | 0x0b | 0x0c)) {
        k += 1;
    }
    match (t.get(k), t.get(k + 1)) {
        (Some(b'\r'), Some(b'\n')) | (Some(b'\n'), Some(b'\r')) => k + 2 - i,
        (Some(b'\n' | b'\r'), _) => k + 1 - i,
        _ => 0,
    }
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
