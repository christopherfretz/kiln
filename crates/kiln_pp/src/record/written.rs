//! Written ranges (spec/pp.md "Written ranges", WP-4966): the file bytes
//! a token span is written as, and the place they are in (file text, the
//! argument text of an invocation, or a replacement list), or why there
//! are none.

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

/// The name locations of every expansion, sorted, built on first use (a
/// span's bytes must not hold an invocation).
#[derive(Debug, Default)]
pub(super) struct NameIndex {
    /// `exps.len()` when built.
    upto: usize,
    names: Vec<u32>,
}

impl NameIndex {
    pub(super) fn bytes(&self) -> usize {
        self.names.capacity() * size_of::<u32>()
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
                    if a.base == b.base && self.named_in(lo, hi) {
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
        let Some(bytes) = text.get(a as usize..b as usize) else {
            return Err(NoWritten::Unknown);
        };
        if on_directive_line(text, a as usize) || holds_directive(bytes.as_bytes()) {
            return Err(NoWritten::Directive);
        }
        if self.named_in(lo, hi) {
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
        if let Some(why) = self.body_markup(mac, first, last) {
            return Err(why);
        }
        if self.named_in(lo, hi) {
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

    /// Whether an expansion's name is in `[lo, hi)` (one location space).
    fn named_in(&self, lo: Loc, hi: Loc) -> bool {
        let mut ix = self.written.borrow_mut();
        if ix.upto != self.exps.len() {
            let mut names: Vec<u32> =
                self.exps.iter().filter(|x| x.name.is_valid()).map(|x| x.name.to_raw()).collect();
            names.sort_unstable();
            names.shrink_to_fit();
            *ix = NameIndex { upto: self.exps.len(), names };
        }
        let p = ix.names.partition_point(|&n| n < lo.to_raw());
        ix.names.get(p).is_some_and(|&n| n < hi.to_raw())
    }
}

/// The length of a line splice at `i` (`\`, horizontal white space, a
/// newline), or 0.
fn splice_len(t: &[u8], i: usize) -> usize {
    if t.get(i) != Some(&b'\\') {
        return 0;
    }
    let mut k = i + 1;
    while matches!(t.get(k), Some(b' ' | b'\t' | 0x0b | 0x0c)) {
        k += 1;
    }
    match (t.get(k), t.get(k + 1)) {
        (Some(b'\r'), Some(b'\n')) => k + 2 - i,
        (Some(b'\n' | b'\r'), _) => k + 1 - i,
        _ => 0,
    }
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

/// Whether the logical line holding byte `at` of `text` starts with `#`
/// or `%:` after blanks (white space, splices, comments ending on the
/// line): `at` is in a directive.
fn on_directive_line(text: &str, at: usize) -> bool {
    let t = text.as_bytes();
    let mut end = at.min(t.len());
    let start = loop {
        let Some(n) = t[..end].iter().rposition(|&c| c == b'\n') else { break 0 };
        // A newline that ends a splice continues the line.
        let mut k = n;
        if k > 0 && t[k - 1] == b'\r' {
            k -= 1;
        }
        while k > 0 && matches!(t[k - 1], b' ' | b'\t' | 0x0b | 0x0c) {
            k -= 1;
        }
        if k > 0 && t[k - 1] == b'\\' {
            end = k - 1;
        } else {
            break n + 1;
        }
    };
    let line = &t[start..at.min(t.len())];
    let mut i = 0;
    loop {
        let n = splice_len(line, i);
        match line.get(i) {
            _ if n > 0 => i += n,
            Some(b' ' | b'\t' | 0x0b | 0x0c | b'\r') => i += 1,
            Some(b'/') if line.get(i + 1) == Some(&b'*') => {
                match line[i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(p) => i += p + 4,
                    None => return false,
                }
            }
            Some(b'#') => return true,
            Some(b'%') => return line.get(i + 1) == Some(&b':'),
            _ => return false,
        }
    }
}

/// Whether bytes that start at a token hold a directive: a `#` or `%:`
/// after white space (comments included) holding a newline. String and
/// character literals and comments are skipped; a raw string literal that
/// does not end in the bytes counts as a directive (fails closed).
fn holds_directive(t: &[u8]) -> bool {
    let ident = |ch: u8| ch.is_ascii_alphanumeric() || ch == b'_' || ch >= 0x80;
    let mut i = 0;
    // A newline since the last token.
    let mut nl = false;
    while i < t.len() {
        let splice = splice_len(t, i);
        if splice > 0 {
            i += splice;
            continue;
        }
        let byte = t[i];
        match byte {
            b'\n' => {
                nl = true;
                i += 1;
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => i += 1,
            b'/' if t.get(i + 1) == Some(&b'*') => {
                match t[i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(p) => {
                        nl |= t[i + 2..i + 2 + p].contains(&b'\n');
                        i += p + 4;
                    }
                    None => return true,
                }
            }
            b'/' if t.get(i + 1) == Some(&b'/') => {
                // To the newline that ends it (a splice continues it).
                i += 2;
                while i < t.len() && t[i] != b'\n' {
                    i += splice_len(t, i).max(1);
                }
            }
            b'#' => {
                if nl {
                    return true;
                }
                i += 1;
            }
            b'%' if t.get(i + 1) == Some(&b':') => {
                if nl {
                    return true;
                }
                i += 2;
            }
            b'"' | b'\'' => {
                nl = false;
                let run = t[..i].iter().rev().take_while(|&&ch| ident(ch)).count();
                let prefix = &t[i - run..i];
                if byte == b'\'' && prefix.first().is_some_and(u8::is_ascii_digit) {
                    // A digit separator.
                    i += 1;
                    continue;
                }
                if byte == b'"' && matches!(prefix, b"R" | b"u8R" | b"uR" | b"UR" | b"LR") {
                    let Some(open) = t[i + 1..].iter().position(|&ch| ch == b'(') else {
                        return true;
                    };
                    let delim = &t[i + 1..i + 1 + open];
                    let body = i + 2 + open;
                    let found = t[body..].windows(delim.len() + 2).position(|w| {
                        w[0] == b')' && &w[1..=delim.len()] == delim && w[delim.len() + 1] == b'"'
                    });
                    match found {
                        Some(at) => i = body + at + delim.len() + 2,
                        None => return true,
                    }
                    continue;
                }
                i += 1;
                while i < t.len() && t[i] != byte && t[i] != b'\n' {
                    i += if t[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            _ => {
                nl = false;
                i += 1;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{holds_directive, on_directive_line, only_spliced_newlines};

    #[test]
    fn directive_lines() {
        assert!(!holds_directive(b"a::b"));
        assert!(!holds_directive(b"a # b"));
        assert!(holds_directive(b"a\n#if 1\nb"));
        assert!(holds_directive(b"a\n  %: if 1\nb"));
        assert!(holds_directive(b"a /*\n*/ #define X\nb"));
        assert!(!holds_directive(b"a \\\n#b"));
        assert!(!holds_directive(b"a \"\n#\" b"));
        assert!(!holds_directive(b"a // x \n b"));
        assert!(holds_directive(b"a // x \\\n y\n#if 1\n"));
        assert!(!holds_directive(b"a R\"x(\n#)x\" b"));
        assert!(holds_directive(b"a R\"x(\n# b"));
        assert!(!holds_directive(b"1'000 '\\'' b"));
        let text = "int a;\n  # if X\n#define Y \\\n Z\n/* c */ #x\nq";
        assert!(on_directive_line(text, text.find('X').unwrap()));
        assert!(on_directive_line(text, text.find('Z').unwrap()));
        assert!(on_directive_line(text, text.find('x').unwrap()));
        assert!(!on_directive_line(text, text.find('a').unwrap()));
        assert!(!on_directive_line(text, text.find('q').unwrap()));
        assert!(only_spliced_newlines(b"a::b \\\n ::c\\\r\nd"));
        assert!(!only_spliced_newlines(b"a /*\n*/ b"));
    }
}
