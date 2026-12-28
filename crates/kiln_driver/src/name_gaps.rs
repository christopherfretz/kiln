//! What a written qualified name holds between its component tokens
//! (spec/ast.md "Between the components of a written name", WP-6867).

use kiln_ast::Ast;
use kiln_lex::{Lexer, Punct, TokKind, line_splice_end, skip_line_splices};
use kiln_pp::{DefIx, ExpIx, Fate, IncOutcome, NoWritten, Place, PpRecord};
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::placement::{check_record_flags, is_live, precedes_line_splice};

/// What lies between two neighbouring components of a written qualified
/// name, beside the one `::` that joins them ([`qualified_name_gaps`]).
///
/// A gap that fits several descriptions has the first of `Macro`, `Other`,
/// `Splice`, `Comment`, `WhiteSpace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameGap {
    /// Nothing, or only ASCII space, tab, vertical tab, form feed, CR or LF.
    WhiteSpace,
    /// Block or line comments and optional ASCII white space, with no splice.
    Comment,
    /// At least one phase-two line splice ([lex.phases]/2): a backslash, or
    /// `??/` where trigraphs are on, and a line break, with only horizontal
    /// white space between them. It may stand in a comment, in the `::`, or
    /// directly before the next component.
    Splice,
    /// The two components and the gap are not one range of the file as
    /// written: a component is a macro invocation, a macro parameter or an
    /// operand of `##`, only a part of the name is in one macro argument or
    /// replacement list, or a macro invocation or an inclusion stands
    /// between the components.
    Macro,
    /// An extra token, a missing `::`, or a byte outside the separator,
    /// comments and splices that is not ASCII white space.
    Other,
}

/// The classification and separator of one gap in a written qualified name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NameGapInfo {
    /// What the gap holds beside its separator.
    pub kind: NameGap,
    /// The lexer's `::` token as a half-open byte range in the loaded text.
    /// Present exactly for [`NameGap::WhiteSpace`] and [`NameGap::Comment`].
    pub colons: Option<(u32, u32)>,
}

/// Why [`qualified_name_gaps`] has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameGapError {
    /// The unit has no [`kiln_pp::PpRecordScope::Full`] preprocessing
    /// record, or the record has a gap at the name, so a macro cannot be
    /// excluded. Also when preprocessing stopped at a fatal error, a record
    /// table filled up, source locations ran out, or a precompiled header or module
    /// restored the text.
    NoRecord,
    /// No instance of the file in this unit read the text at the extent's
    /// start (the file was not entered here, or a conditional skipped it).
    NotRead,
    /// The extent is empty or reversed, ends after the file's text, or cuts
    /// a character.
    Extent,
    /// The list of components is empty.
    NoComponents,
    /// The component with this index is empty or reversed, leaves the
    /// extent, starts before the end of the one before it, or does not
    /// start and end where tokens of the extent do. Also component 0 when
    /// it does not start at the extent's start although the name has no
    /// leading `::`.
    Component(usize),
}

/// A token of the extent, by byte offsets in the file.
struct Tok {
    /// The token's start as the lexer gives it: a line splice directly
    /// before the token belongs to it.
    lo: u32,
    /// The token's first byte after such line splices.
    text: u32,
    hi: u32,
    colon_colon: bool,
}

/// The text a token is written in: two tokens with equal values are in one
/// run of file text, one macro argument or one replacement list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Home {
    File,
    Arg(ExpIx, u32),
    Body(DefIx),
}

/// Tells for each gap between the component tokens of a written qualified
/// name what the source text holds there, beside the `::` (WP-6867).
///
/// `extent` is the name's byte range `[lo, hi)` in `file`. `components` has
/// the byte range of each component in source order: from the component's
/// name to its end, with its template arguments through the closing `>`.
/// The `::` tokens are not passed. `leading_colons` says that the name
/// starts with `::`. All offsets, including the returned separator ranges,
/// count bytes in the file's text as kiln loaded it ([`SourceManager::text`]).
/// Each maximal invalid UTF-8 sequence of one, two or three bytes becomes
/// one three-byte U+FFFD, adding two, one or zero bytes respectively.
/// For example, in `offsets_are_in_the_loaded_text` the first `::` after
/// `E2 82` is at byte 70 on disk and 71 in memory. After `F0 9F 98` it
/// is at byte 71 in both.
///
/// The answer has one element for each pair of neighbouring components, in
/// source order, so `n - 1` for `n` components. With `leading_colons` one
/// more comes first: the gap from the extent's start to the first
/// component. Each [`NameGapInfo`] gives the kind of the gap and the range
/// of its one `::` token. For [`NameGap::WhiteSpace`] and [`NameGap::Comment`],
/// `colons` is `Some((lo, hi))` with `hi == lo + 2` and `::` at `[lo, hi)` in the
/// loaded text. The range starts at or after the previous component's end
/// (the extent's start for a leading gap) and ends at or before the next
/// component's start. It comes from the lexer, so a `::` in a comment
/// cannot supply it. For every other kind `colons` is `None`.
///
/// Only ASCII space, tab, vertical tab, form feed, CR and LF count as
/// white space outside comments and line splices. Even a Unicode space
/// skipped by the lexer gives [`NameGap::Other`]. The keyword
/// `template` before a component is a token like any other
/// ([`NameGap::Other`]), unless the caller's component starts with it. What
/// lies inside a component is not reported, and nothing is said about the
/// text after the last one.
///
/// A name written whole in one macro argument or in one replacement list
/// is read as text. Line splices just before the extent are outside the
/// gaps, even if the first token is a leading `::`.
/// If the unit read the text several times (a header without a guard), a gap that
/// is [`NameGap::Macro`] in one of the readings is `Macro`.
///
/// # Errors
/// These are checked, in this order, and never panic: the extent is a
/// nonempty range of the file's text on character boundaries; there is a
/// component; each component is nonempty, inside the extent and not before
/// the end of the one before it; without `leading_colons` the first starts
/// at the extent's start; the unit's record can tell macros; the unit read
/// the text; each component starts and ends with a token of the extent's
/// own lexing. The extent itself may cut a token of the file. See [`NameGapError`].
///
/// Tests cover the two flags in the shared check only, since reaching
/// `TRUNCATED` here requires `0x0FFF_FFFF` entries in a record table and
/// `LOC_SPACE_EXHAUSTED` requires a full source location space.
pub fn qualified_name_gaps(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    extent: (u32, u32),
    components: &[(u32, u32)],
    leading_colons: bool,
) -> Result<Vec<NameGapInfo>, NameGapError> {
    let text = sm.text(file);
    check_ranges(text, extent, components, leading_colons)?;
    let opts = ast.placement_lex_options.ok_or(NameGapError::NoRecord)?;
    if !pp.scope().is_full() || pp.stopped_early() {
        return Err(NameGapError::NoRecord);
    }
    check_record_flags(pp.gaps()).map_err(|_| NameGapError::NoRecord)?;
    let bases = live_instances(sm, pp, file, extent.0);
    let &base = bases.first().ok_or(NameGapError::NotRead)?;
    // What a precompiled part restores of its preprocessing can be partial.
    if bases.iter().any(|&b| sm.is_snapshot_prefix_loc(b) || sm.is_partial_entry(b)) {
        return Err(NameGapError::NoRecord);
    }

    let mut lexer = Lexer::new_in_range(sm, ast.symbols(), file, extent.0..extent.1, base, opts);
    lexer.set_start_of_line(false);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(true);
    let offset = |loc: Loc| loc.to_raw() - base.to_raw();
    let mut toks = Vec::new();
    loop {
        let token = lexer.next();
        if token.is_eof() {
            break;
        }
        let (lo, hi) = (offset(token.span.lo), offset(token.span.hi));
        let start = skip_line_splices(text, lo as usize, opts.trigraphs);
        toks.push(Tok {
            lo,
            text: u32::try_from(start).map_or(hi, |start| start.min(hi)),
            hi,
            colon_colon: token.kind == TokKind::Punct(Punct::ColonColon),
        });
    }
    let comments: Vec<_> =
        lexer.take_comments().iter().map(|c| (offset(c.lo), offset(c.hi))).collect();
    let owned = component_tokens(&toks, components)?;
    // The preprocessor includes preceding splices in the first token,
    // which may be a leading `::`. Match its recorded start only after
    // validating the components. Keep the spelling inside the extent.
    let first = &mut toks[0];
    first.lo = offset(sm.before_splices(base.with_offset(first.lo), opts.trigraphs));

    let mut out = Vec::with_capacity(components.len());
    let first = usize::from(!leading_colons);
    for next in first..components.len() {
        let previous = next.checked_sub(1).map(|i| owned[i]);
        let (from, start) = match previous {
            Some((_, last)) => (last + 1, toks[last].hi),
            None => (0, extent.0),
        };
        let between = &toks[from..owned[next].0];
        let end = toks[owned[next].0].text;
        let sides = previous.into_iter().chain([owned[next]]);
        let ends: Vec<&Tok> = sides.flat_map(|(a, b)| [&toks[a], &toks[b]]).collect();
        let mut gap = text_gap(text, (start, end), between, &comments, opts.trigraphs);
        for &base in &bases {
            if is_macro_gap(sm, pp, base, (start, end), &ends, between)? {
                gap = NameGapInfo { kind: NameGap::Macro, colons: None };
            }
        }
        out.push(gap);
    }
    Ok(out)
}

/// The checks of [`qualified_name_gaps`] that need only the numbers and the
/// file's text.
fn check_ranges(
    text: &str,
    (lo, hi): (u32, u32),
    components: &[(u32, u32)],
    leading_colons: bool,
) -> Result<(), NameGapError> {
    // Also false for an offset after the end of the text.
    let boundary = |at: u32| text.is_char_boundary(at as usize);
    if lo >= hi || !boundary(lo) || !boundary(hi) {
        return Err(NameGapError::Extent);
    }
    let &(first, _) = components.first().ok_or(NameGapError::NoComponents)?;
    let mut end = lo;
    for (i, &(a, b)) in components.iter().enumerate() {
        if a < end || a >= b || b > hi {
            return Err(NameGapError::Component(i));
        }
        end = b;
    }
    if !leading_colons && first != lo {
        return Err(NameGapError::Component(0));
    }
    Ok(())
}

/// The starts of the instances of `file` that the unit read at `offset`.
fn live_instances(sm: &SourceManager, pp: &PpRecord, file: FileId, offset: u32) -> Vec<Loc> {
    let main = (pp.main_file() == Some(file)).then(|| sm.loc(file, 0));
    let entered = pp.instances_of(file).filter_map(|i| match pp.inc(i).outcome {
        IncOutcome::Entered { base } => Some(base),
        _ => None,
    });
    main.into_iter()
        .chain(entered)
        .filter(|&base| is_live(sm, pp, base, base.with_offset(offset)))
        .collect()
}

/// The first and the last token of each component. A component may start at
/// a line splice before its first token or after it.
fn component_tokens(
    toks: &[Tok],
    components: &[(u32, u32)],
) -> Result<Vec<(usize, usize)>, NameGapError> {
    let bounds = |&(lo, hi): &(u32, u32)| {
        let first = toks.partition_point(|t| t.text < lo);
        let last = toks.partition_point(|t| t.hi < hi);
        let starts = toks.get(first).is_some_and(|t| lo == t.lo || lo == t.text);
        let ends = toks.get(last).is_some_and(|t| t.hi == hi);
        (starts && ends && first <= last).then_some((first, last))
    };
    let find = |(i, c)| bounds(c).ok_or(NameGapError::Component(i));
    components.iter().enumerate().map(find).collect()
}

/// The gap `[start, end)` by its text alone.
fn text_gap(
    text: &str,
    (start, end): (u32, u32),
    between: &[Tok],
    comments: &[(u32, u32)],
    trigraphs: bool,
) -> NameGapInfo {
    let other = NameGapInfo { kind: NameGap::Other, colons: None };
    let [token @ Tok { colon_colon: true, .. }] = between else {
        return other;
    };
    // A lexer outside directive mode may skip a byte that the
    // preprocessor kept. Check everything the caller would copy, except
    // the separator and the full spans of comments.
    let mut at = start as usize;
    let mut next = comments.partition_point(|&(lo, _)| lo < start);
    let mut kind = NameGap::WhiteSpace;
    while at < end as usize {
        if at == token.text as usize {
            at = token.hi as usize;
        } else if let Some(&(lo, hi)) = comments.get(next)
            && at == lo as usize
        {
            kind = NameGap::Comment;
            at = hi as usize;
            next += 1;
        } else if matches!(text.as_bytes()[at], b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r' | b'\n') {
            at += 1;
        } else if let Some(after) = line_splice_end(text, at, trigraphs) {
            at = after;
        } else {
            return other;
        }
    }
    // Splices inside a comment or the separator count as well.
    let gap = &text[start as usize..end as usize];
    if gap.match_indices(['\r', '\n']).any(|(o, _)| precedes_line_splice(gap, o, trigraphs)) {
        return NameGapInfo { kind: NameGap::Splice, colons: None };
    }
    NameGapInfo { kind, colons: Some((token.text, token.hi)) }
}

/// Whether the components around a gap and the gap are not one range of
/// the file in the instance at `base`. `ends` has the first and the last
/// token of each component.
fn is_macro_gap(
    sm: &SourceManager,
    pp: &PpRecord,
    base: Loc,
    (start, end): (u32, u32),
    ends: &[&Tok],
    between: &[Tok],
) -> Result<bool, NameGapError> {
    if sm.has_inclusion_or_embed_in(base.with_offset(start), base.with_offset(end)) {
        return Ok(true);
    }
    let mut homes = Vec::with_capacity(ends.len());
    for tok in ends {
        match home(sm, pp, base, tok)? {
            Some(home) => homes.push(home),
            None => return Ok(true),
        }
    }
    if homes.windows(2).any(|w| w[0] != w[1]) {
        return Ok(true);
    }
    for tok in between {
        if is_consumed(sm, pp, base.with_offset(tok.lo))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Where a component's token is written, or `None` when the unit did not
/// receive it as written there.
fn home(
    sm: &SourceManager,
    pp: &PpRecord,
    base: Loc,
    tok: &Tok,
) -> Result<Option<Home>, NameGapError> {
    let at = base.with_offset(tok.lo);
    if is_consumed(sm, pp, at)? {
        return Ok(None);
    }
    match pp.written_macro_token(sm, Span::new(at, base.with_offset(tok.hi))) {
        Ok(Some(written)) => Ok(match written.place {
            Place::File => Some(Home::File),
            Place::Arg { exp, arg } => Some(Home::Arg(exp, arg)),
            // `##` joins the token whether or not the macro is expanded.
            Place::Body { def, toks: (i, _) } => {
                (pp.paste_chain(def, i) == Some((i, i))).then_some(Home::Body(def))
            }
        }),
        // Plain file text has a fate; a parameter in a replacement list
        // has none.
        Ok(None) => Ok((pp.fates(sm, at).len() > 0).then_some(Home::File)),
        Err(NoWritten::Unknown) => Err(NameGapError::NoRecord),
        Err(_) => Ok(None),
    }
}

/// Whether the token at `at` is part of a macro invocation (its name or
/// punctuation) or an operand of `##`.
fn is_consumed(sm: &SourceManager, pp: &PpRecord, at: Loc) -> Result<bool, NameGapError> {
    let mut consumed = false;
    for (_, fate) in pp.fates(sm, at) {
        match fate {
            Fate::Invoked { .. } | Fate::Pasted { .. } => consumed = true,
            Fate::Unrecorded => return Err(NameGapError::NoRecord),
            _ => {}
        }
    }
    Ok(consumed)
}

impl crate::front_end::FrontEnd<'_, '_> {
    /// [`qualified_name_gaps`] with the unit's source and preprocessing
    /// record.
    ///
    /// # Errors
    /// See [`qualified_name_gaps`]. [`NameGapError::NoRecord`] also when
    /// the front-end run did not request the preprocessing record.
    pub fn qualified_name_gaps(
        &self,
        file: FileId,
        extent: (u32, u32),
        components: &[(u32, u32)],
        leading_colons: bool,
    ) -> Result<Vec<NameGapInfo>, NameGapError> {
        let pp = self.pp.record().ok_or(NameGapError::NoRecord)?;
        qualified_name_gaps(self.ast, self.sm, pp, file, extent, components, leading_colons)
    }
}
