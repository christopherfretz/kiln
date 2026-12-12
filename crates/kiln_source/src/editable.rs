//! Editable file ranges (spec/source.md "Editable file ranges"): which
//! characters of a file a source range written through macro expansions
//! stands for, when editing them edits exactly that range (clang
//! `Lexer::makeFileCharRange`, `Lexer::isAtStartOfMacroExpansion`,
//! `Lexer::isAtEndOfMacroExpansion`, `edit::Commit::canInsert`).
//!
//! Spans end exclusively, so "the last token ends its expansion" is "the
//! end is the last location of the entry", and the file location it maps
//! to is the (exclusive) end of the invocation. Every query is read-only
//! and safe on any location: unknown and invalid locations give `None`.

use crate::loc::{FileId, Loc, Span};
use crate::manager::{ExpansionInfo, ExpansionKind, SourceManager};

/// Bound on expansion-chain walks, and on the steps a walk takes. Every
/// step moves to an older entry (`add_expansion` only links to
/// locations already allocated), so a chain is finite; the bound only
/// guards a malformed table.
const MAX_DEPTH: u32 = 4096;

/// Bound on the steps the argument edge checks of one walk take, in
/// total: each check walks a token's spelling out to its invocation's
/// space, and its steps may check further edges. The walk's own steps
/// are bounded by [`MAX_DEPTH`] instead. Running out fails closed: no
/// range.
const WALK_BUDGET: u32 = 256;

/// `text` after the line splices it starts with (`\`, horizontal
/// whitespace, a newline).
fn skip_splices(mut text: &str) -> &str {
    while let Some(r) = text.strip_prefix('\\') {
        let r = r.trim_start_matches([' ', '\t', '\u{b}', '\u{c}']);
        match r.strip_prefix("\r\n").or_else(|| r.strip_prefix(['\n', '\r'])) {
            Some(r) => text = r,
            None => break,
        }
    }
    text
}

/// What follows a comment's introducer at the start of `text`: `Some((true,
/// rest))` after `/*`, `Some((false, rest))` after `//`, either written
/// with line splices between its two characters (`/\` newline `*`).
fn comment_start(text: &str) -> Option<(bool, &str)> {
    let r = skip_splices(text.strip_prefix('/')?);
    if let Some(r) = r.strip_prefix('*') {
        Some((true, r))
    } else {
        r.strip_prefix('/').map(|r| (false, r))
    }
}

/// `text` after the `*/` that ends a block comment whose body starts it
/// (the two characters may have line splices between them); `None` when
/// the comment does not end.
fn block_comment_end(mut text: &str) -> Option<&str> {
    loop {
        let i = text.find('*')?;
        text = &text[i + 1..];
        if let Some(r) = skip_splices(text).strip_prefix('/') {
            return Some(r);
        }
    }
}

/// `text` from its first character that is not blank: whitespace, a line
/// splice, a comment (also one with splices inside its `/*`, `*/` or
/// `//`). An unterminated block comment counts as text (callers fail
/// closed).
fn skip_blank(mut text: &str) -> &str {
    loop {
        let t = text.trim_start_matches(char::is_whitespace);
        let comment = comment_start(t);
        if let Some((true, r)) = comment {
            match block_comment_end(r) {
                Some(r) => text = r,
                None => return t,
            }
        } else if let Some((false, r)) = comment {
            // A spliced line continues the comment.
            let mut rest = r;
            text = loop {
                match rest.find('\n') {
                    Some(i) if rest[..i].trim_end_matches(char::is_whitespace).ends_with('\\') => {
                        rest = &rest[i + 1..];
                    }
                    Some(i) => break &rest[i..],
                    None => break "",
                }
            };
        } else if let Some(r) = t.strip_prefix('\\')
            && r.trim_start_matches([' ', '\t', '\u{b}', '\u{c}']).starts_with(['\n', '\r'])
        {
            text = r;
        } else {
            return t;
        }
    }
}

/// Whether `text`, from a function-like macro invocation's name, is the
/// name and `(` followed by blanks only: the argument after it is the
/// first.
fn first_arg_blank(text: &str) -> bool {
    let after_name =
        text.trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '\\'));
    skip_blank(after_name).strip_prefix('(').is_some_and(|r| skip_blank(r).is_empty())
}

/// A macro argument a step left for its parameter: the base of the
/// expansion entry the parameter use is in (one per invocation) and the
/// parameter use's location there.
type ArgLeft = (Loc, Loc);

/// What one side's steps left: the macro arguments (for their parameter
/// uses), and the macro bodies (for their invocations) as the base of
/// the body's expansion entry and the invocation's span.
#[derive(Default)]
struct Left {
    args: Vec<ArgLeft>,
    bodies: Vec<(Loc, Span)>,
}

impl Left {
    /// How much has been left so far, for [`Left::upto`].
    fn mark(&self) -> (usize, usize) {
        (self.args.len(), self.bodies.len())
    }

    /// What had been left at `mark`.
    fn upto(&self, (a, b): (usize, usize)) -> (&[ArgLeft], &[(Loc, Span)]) {
        (&self.args[..a], &self.bodies[..b])
    }
}

/// The arguments of a function-like macro invocation's text (`NAME(a,
/// b)`), split at the commas outside parentheses: `Some(vec![])` for an
/// object-like invocation (the name alone), `None` when the text is not
/// read as an invocation or holds a character or string literal (whose
/// commas and parentheses the split would misread).
fn invocation_args(text: &str) -> Option<Vec<&str>> {
    let after_name =
        text.trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '\\'));
    let rest = skip_blank(after_name);
    if rest.is_empty() {
        return Some(Vec::new());
    }
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let (mut args, mut depth, mut from, mut i) = (Vec::new(), 0u32, 0, 0);
    while i < inner.len() {
        let r = &inner[i..];
        if comment_start(r).is_some() {
            // A comment's commas and parentheses are not the list's.
            let after = skip_blank(r);
            if after.len() == r.len() {
                return None;
            }
            i = inner.len() - after.len();
            continue;
        }
        let c = r.chars().next()?;
        match c {
            '"' | '\'' => return None,
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                args.push(&inner[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += c.len_utf8();
    }
    if depth != 0 {
        return None;
    }
    args.push(&inner[from..]);
    Some(args)
}

/// Whether two sides left different parameter uses of one invocation:
/// their tokens come from two arguments (or two uses of one), and the
/// invocation spells the text between them.
fn two_args(a: &[ArgLeft], b: &[ArgLeft]) -> bool {
    a.iter().any(|&(inv, p)| b.iter().any(|&(inv_b, q)| inv == inv_b && p != q))
}

impl SourceManager {
    /// clang `SourceManager::isAtStartOfImmediateMacroExpansion`: the start
    /// of the invocation (or parameter) `loc`'s entry replaced, when `loc`
    /// is the first location of the entry and, for an argument, the
    /// argument does not continue from the previous entry.
    fn at_immediate_start(&self, loc: Loc) -> Option<Loc> {
        let e = self.expansion_info(loc)?;
        if loc != e.base {
            return None;
        }
        if e.kind == ExpansionKind::MacroArg && e.base.to_raw() > 0 {
            // The argument continues from the previous entry.
            let prev = Loc::from_raw(e.base.to_raw() - 1);
            if self.expansion_info(prev).is_some_and(|p| p.expansion.lo == e.expansion.lo) {
                return None;
            }
        }
        // A function-like builtin macro's result (`__has_builtin(x)`)
        // takes the location of its `)`, as in clang, but the invocation
        // begins at the name.
        if let ExpansionKind::Macro { name } = e.kind
            && name.lo.is_file()
            && e.expansion.lo.is_file()
            && name.lo != e.expansion.lo
            && self.same_entry_distance(name.lo, e.expansion.lo).is_some()
        {
            return Some(name.lo);
        }
        Some(e.expansion.lo)
    }

    /// clang `SourceManager::isAtEndOfImmediateMacroExpansion`, on an
    /// exclusive token end.
    fn at_immediate_end(&self, end: Loc) -> Option<Loc> {
        let e = self.expansion_info(end)?;
        let last = e.base.with_offset(e.len);
        if end != last {
            return None;
        }
        if e.kind == ExpansionKind::MacroArg {
            // The argument continues in the next entry (the last entry
            // of a full location space has none).
            let next = last.to_raw().checked_add(1).map(Loc::from_raw);
            if next
                .and_then(|n| self.expansion_info(n))
                .is_some_and(|n| n.expansion.lo == e.expansion.lo)
            {
                return None;
            }
        }
        Some(e.expansion.hi)
    }

    /// clang `Lexer::isAtStartOfMacroExpansion`: the file location of the
    /// outermost invocation that `loc` begins, when `loc` is the first
    /// location of every expansion it is in (an argument begins its
    /// parameter's expansion unless it continues from the previous entry).
    /// Identity for a file location; `None` when some expansion starts
    /// before `loc`, and for unknown macro locations.
    pub fn file_loc_at_macro_start(&self, mut loc: Loc) -> Option<Loc> {
        for _ in 0..MAX_DEPTH {
            if !loc.is_macro() {
                return Some(loc);
            }
            loc = self.at_immediate_start(loc)?;
        }
        None
    }

    /// clang `Lexer::isAtEndOfMacroExpansion` on an exclusive end: the file
    /// end of the outermost invocation whose last token ends at `end`,
    /// when `end` is the last location of every expansion it is in.
    /// Identity for a file location; `None` when some expansion continues
    /// after `end`, and for unknown macro locations.
    pub fn file_loc_at_macro_end(&self, mut end: Loc) -> Option<Loc> {
        for _ in 0..MAX_DEPTH {
            if !end.is_macro() {
                return Some(end);
            }
            end = self.at_immediate_end(end)?;
        }
        None
    }

    /// clang `edit::Commit::canInsert`: where an insertion at `at` goes in
    /// the file. A start of an expansion maps to the invocation, a
    /// macro-argument location to where the argument is written.
    fn insert_file_loc(&self, at: Loc) -> Option<Loc> {
        let mut loc = self.file_loc_at_macro_start(at).unwrap_or(at);
        for _ in 0..MAX_DEPTH {
            match self.expansion_info(loc) {
                Some(ExpansionInfo { kind: ExpansionKind::MacroArg, .. }) => {
                    loc = self.immediate_spelling_loc(loc);
                }
                _ => break,
            }
        }
        self.file_loc_at_macro_start(loc)
    }

    /// clang `Lexer::makeFileCharRange` on the character range `[lo, hi)`,
    /// before the final same-file check.
    fn file_char_range(&self, mut lo: Loc, mut hi: Loc) -> Option<Span> {
        for _ in 0..MAX_DEPTH {
            match (lo.is_macro(), hi.is_macro()) {
                (false, false) => return Some(Span::new(lo, hi)),
                (true, false) => return Some(Span::new(self.file_loc_at_macro_start(lo)?, hi)),
                (false, true) => return Some(Span::new(lo, self.file_loc_at_macro_end(hi)?)),
                (true, true) => {}
            }
            if let (Some(a), Some(b)) =
                (self.file_loc_at_macro_start(lo), self.file_loc_at_macro_end(hi))
            {
                return Some(Span::new(a, b));
            }
            // A range inside one macro argument is its spelling.
            let (b, e) = (self.expansion_info(lo)?, self.expansion_info(hi)?);
            if b.kind != ExpansionKind::MacroArg
                || e.kind != ExpansionKind::MacroArg
                || b.expansion.lo != e.expansion.lo
            {
                return None;
            }
            (lo, hi) = (self.immediate_spelling_loc(lo), self.immediate_spelling_loc(hi));
        }
        None
    }

    /// [`Self::editable_range`] before the volatile-event (`_Pragma` /
    /// `__COUNTER__`) check (rules 1–5 only), for callers that apply their own
    /// typed refusal checks (`PpRecord::written_range`) or match clang's
    /// diagnostic fix-it mapping (`Sema::file_fixits`, spec/sema.md §7.10.1).
    #[doc(hidden)]
    pub fn editable_range_raw(&self, range: Span) -> Option<Span> {
        let span = if range.lo == range.hi {
            Span::empty(self.insert_file_loc(range.lo)?)
        } else {
            self.file_char_range(range.lo, range.hi)?
        };
        // clang `makeRangeFromFileLocs`: one file, begin before end.
        self.same_entry_distance(span.lo, span.hi)?;
        (span.lo.is_file() && self.offset_of(span.lo).is_some()).then_some(span)
    }

    /// The file characters that editing `range` edits, as a span of file
    /// locations in one buffer range (an inclusion range for an included
    /// file), or `None` when the range is not editable as one file range
    /// (spec/source.md "Editable file ranges").
    ///
    /// A non-empty range maps by clang's `makeFileCharRange`: a macro begin
    /// must be the first location of every expansion it is in and maps to
    /// the start of the outermost invocation, a macro end must be the last
    /// location of every expansion it is in and maps to the end of the
    /// outermost invocation, and failing that a range whose two ends lie
    /// in one use of one macro argument maps to where the argument is
    /// spelled (and is mapped again). An empty range is an insertion point
    /// (clang `edit::Commit::canInsert`). The result must then lie in one
    /// buffer range, in order, and for a non-empty range must not take in a
    /// `_Pragma` that ran or a `__COUNTER__` that was expanded
    /// ([`Self::record_volatile_locs`]).
    pub fn editable_range(&self, range: Span) -> Option<Span> {
        let span = self.editable_range_raw(range)?;
        (!self.has_volatile_in(span.lo, span.hi)).then_some(span)
    }

    /// `range` in one location space, covering exactly the characters
    /// it stands for: itself when `lo <= hi` in one buffer range or
    /// expansion entry; else its file characters when clang's
    /// `makeFileCharRange` rules map it to an ordered file range (a name
    /// whose first token comes from a macro and whose last is written in
    /// the file, `OP==` with `#define OP operator`, covers the invocation
    /// `OP` through `==`); else the first level where the same rules,
    /// applied one expansion at a time, put the ends in one space in order
    /// (the begin steps out of an expansion only from its first location,
    /// the end only from its last, so the result never takes in a token
    /// the range does not: such a name inside a macro body stays in the
    /// body). A step that leaves a macro argument checks the argument's
    /// edge ([`Self::step_out`]). `None` when no level does (ends in
    /// different files, a begin inside a macro argument whose invocation
    /// holds other tokens before it, unknown locations); when the two ends
    /// left different parameter uses of one invocation (`PK(operator,
    /// int)` with `#define PK(a, b) a const b`: the invocation spells the
    /// comma between the arguments); and when the level is a macro body
    /// that one end reached by leaving an argument, so that the range
    /// covers a parameter (`o.operator x` for `M2(R{}, ==)` with
    /// `#define M2(o, x) o.operator x`: the body's text is shared by every
    /// use of the macro, and `x` is not `==`); and when a function-like
    /// macro body either end stepped out of has an invocation with other
    /// argument text ([`Self::bodies_blank`]: `OPN(junk) ==` with
    /// `#define OPN(z) operator`). Spec: spec/source.md
    /// "Ranges in one location space".
    pub fn one_space_range(&self, range: Span) -> Option<Span> {
        if self.same_entry_distance(range.lo, range.hi).is_some() {
            return Some(range);
        }
        if let Some(r) = self.file_char_range(range.lo, range.hi)
            && self.same_entry_distance(r.lo, r.hi).is_some()
            && let Some(lo_left) = self.walk_out_to(range.lo, r.lo, false)
            && let Some(hi_left) = self.walk_out_to(range.hi, r.hi, true)
        {
            // Every level holds the two arguments' invocation too.
            let (lo_args, lo_bodies) = lo_left.upto(lo_left.mark());
            let (hi_args, hi_bodies) = hi_left.upto(hi_left.mark());
            let exact = !two_args(lo_args, hi_args)
                && self.bodies_blank(lo_args, lo_bodies, hi_args, hi_bodies);
            return exact.then_some(r);
        }
        let mut budget = WALK_BUDGET;
        // The end's chain: each location, what the end had left to get
        // there, and whether the step there left an argument.
        let mut hi_left = Left::default();
        let mut his = vec![(range.hi, hi_left.mark(), false)];
        let mut hi = range.hi;
        while his.len() < MAX_DEPTH as usize
            && let Some((h, arg)) = self.step_out(hi, true, false, &mut budget, &mut hi_left)
        {
            his.push((h, hi_left.mark(), arg));
            hi = h;
        }
        let (mut lo, mut lo_left, mut lo_param) = (range.lo, Left::default(), false);
        for _ in 0..MAX_DEPTH {
            if let Some(&(h, m, hi_param)) =
                his.iter().find(|&&(h, _, _)| self.same_entry_distance(lo, h).is_some())
            {
                let (lo_args, lo_bodies) = lo_left.upto(lo_left.mark());
                let (hi_args, hi_bodies) = hi_left.upto(m);
                let exact = !two_args(lo_args, hi_args)
                    && !lo_param
                    && !hi_param
                    && self.bodies_blank(lo_args, lo_bodies, hi_args, hi_bodies);
                return exact.then_some(Span::new(lo, h));
            }
            (lo, lo_param) = self.step_out(lo, false, false, &mut budget, &mut lo_left)?;
        }
        None
    }

    /// Whether the invocations of the macro bodies the two sides stepped
    /// out of (`lo_bodies`, `hi_bodies`) have only blank arguments
    /// (whitespace, line splices, comments), apart from the arguments the
    /// sides left through their edges: the first argument of an
    /// invocation the begin left (`lo_args`; its edge check made it the
    /// first), the last of one the end left (`hi_args`). A step out of a
    /// body takes in the whole invocation, so any other argument text is
    /// text the range does not stand for: `OPN(junk) ==` with
    /// `#define OPN(z) operator`, `operator EQF(junk)`, a directive
    /// between the parentheses. False when an invocation's text cannot be
    /// read or split ([`invocation_args`]).
    fn bodies_blank(
        &self,
        lo_args: &[ArgLeft],
        lo_bodies: &[(Loc, Span)],
        hi_args: &[ArgLeft],
        hi_bodies: &[(Loc, Span)],
    ) -> bool {
        lo_bodies.iter().chain(hi_bodies).all(|&(base, inv)| {
            let Some(args) = self.span_text(inv).and_then(invocation_args) else {
                return false;
            };
            let first = lo_args.iter().any(|&(b, _)| b == base);
            let last = hi_args.iter().any(|&(b, _)| b == base);
            let n = args.len();
            args.iter()
                .enumerate()
                .all(|(i, a)| (i == 0 && first) || (i + 1 == n && last) || skip_blank(a).is_empty())
        })
    }

    /// The source text between two consecutive tokens, the end of one at
    /// `end` and the start of the next at `start`, in the first location
    /// space both reach in order when `end` steps out of an expansion
    /// only from its last location and `start` only from its first (the
    /// steps of [`Self::one_space_range`], including their check of a
    /// macro argument's edges); a location inside a macro argument that
    /// cannot step out (the argument continues in the neighbouring entry,
    /// as a pre-expanded `OP INT` does) steps to its spelling, where the
    /// argument's tokens were written, as clang's `getFileLoc` does.
    /// Itself when the two are ordered in one space. `None` when no level
    /// does (the tokens are in different files, an `#include` between
    /// them, or out of order), and when the two sides left different
    /// parameter uses of one invocation on their way to that space,
    /// directly or through a nested macro: the tokens come from two
    /// arguments (`P(operator, ==)` with `#define P(a, b) a b`, or
    /// `#define P(a, b) I(a) b`), whose invocation also spells the text
    /// between them. Arguments of different invocations are fine
    /// (`I(operator) I(==)`), as is one parameter use (`I(I(operator)
    /// ==)`). Spec: spec/source.md "Ranges in one location space".
    pub fn gap_range(&self, end: Loc, start: Loc) -> Option<Span> {
        let mut budget = WALK_BUDGET;
        // The end's chain, with what it had left to get there.
        let mut e_left = Left::default();
        let mut ends = vec![(end, e_left.mark())];
        let mut e = end;
        while ends.len() < MAX_DEPTH as usize
            && let Some((h, _)) = self.step_out(e, true, true, &mut budget, &mut e_left)
        {
            ends.push((h, e_left.mark()));
            e = h;
        }
        let (mut s, mut s_left) = (start, Left::default());
        for _ in 0..MAX_DEPTH {
            if let Some(&(e, m)) =
                ends.iter().find(|&&(e, _)| self.same_entry_distance(e, s).is_some())
            {
                let (e_args, _) = e_left.upto(m);
                return (!two_args(e_args, &s_left.args)).then_some(Span::new(e, s));
            }
            (s, _) = self.step_out(s, false, true, &mut budget, &mut s_left)?;
        }
        None
    }

    /// One step out of the expansion `loc` is in: from the entry's first
    /// location to the start of what it replaced (`at_end` false), or from
    /// its last location to the end (`at_end` true), and whether the step
    /// left a macro argument for its parameter. Such a step also needs
    /// the argument's written text to hold nothing but blanks between the
    /// token and the argument's edge ([`Self::arg_edge_blank`]); `None`
    /// when it does not. Every argument left, by the step or by the walk
    /// that checks its edge (the token's spelling may itself be an
    /// argument of an enclosing invocation), is pushed onto `left.args`,
    /// and every macro body stepped out of onto `left.bodies` (with its
    /// invocation, whose arguments [`Self::bodies_blank`] checks once the
    /// level the walk ends at is known). With `to_spelling`, an argument location that cannot step out (the
    /// argument continues in the neighbouring entry) steps to its
    /// immediate spelling instead, which leaves no argument.
    fn step_out(
        &self,
        loc: Loc,
        at_end: bool,
        to_spelling: bool,
        budget: &mut u32,
        left: &mut Left,
    ) -> Option<(Loc, bool)> {
        let e = self.expansion_info(loc)?;
        let arg = e.kind == ExpansionKind::MacroArg;
        let out = if at_end { self.at_immediate_end(loc) } else { self.at_immediate_start(loc) };
        match out {
            Some(o) if arg => {
                let param = self.expansion_info(e.expansion.lo)?;
                if !self.arg_edge_blank(loc, param, at_end, budget, left) {
                    return None;
                }
                left.args.push((param.base, e.expansion.lo));
                Some((o, true))
            }
            Some(o) => {
                if let ExpansionKind::Macro { name } = e.kind {
                    // A function-like builtin's invocation begins at its
                    // name ([`Self::at_immediate_start`]).
                    let lo = if name.lo != e.expansion.lo
                        && self.same_entry_distance(name.lo, e.expansion.lo).is_some()
                    {
                        name.lo
                    } else {
                        e.expansion.lo
                    };
                    left.bodies.push((e.base, Span::new(lo, e.expansion.hi)));
                }
                Some((o, false))
            }
            None if arg && to_spelling => {
                let s = self.immediate_spelling_loc(loc);
                s.is_valid().then_some((s, false))
            }
            None => None,
        }
    }

    /// Whether `from` reaches `to` by [`Self::step_out`] steps on one
    /// side (stepping to the spelling inside a continued argument): the
    /// walk [`Self::file_char_range`] took, with its argument edges
    /// checked. What it left, or `None`.
    fn walk_out_to(&self, mut from: Loc, to: Loc, at_end: bool) -> Option<Left> {
        let mut budget = WALK_BUDGET;
        let mut left = Left::default();
        for _ in 0..MAX_DEPTH {
            if from == to {
                return Some(left);
            }
            (from, _) = self.step_out(from, at_end, true, &mut budget, &mut left)?;
        }
        None
    }

    /// Whether the argument holding `loc`, the end of its last token
    /// (`at_end`) or the start of its first, whose parameter use is in the
    /// expansion entry `param`, is written with only blanks (whitespace,
    /// line splices, comments) between that token and the invocation's
    /// edge: on the end side only blanks and the closing `)` follow the
    /// token, so the argument is the last; on the start side only `NAME`,
    /// blanks and `(` come before it, so the argument is the first. The
    /// invocation's text is what a step out of the macro body takes in, so
    /// anything else there is text the token does not stand for: an empty
    /// expansion (`W(operator EF(junk))`) or another argument
    /// (`W(SEL(junk, operator))` with `#define SEL(a, b) b`). (A step whose
    /// range stays in the body instead covers a parameter, which
    /// [`Self::one_space_range`] refuses too.) The token's spelling is
    /// walked out to the invocation's location space first (a pre-expanded
    /// `W(OP)`), each step checked the same way and what it left pushed
    /// onto `left`; false when it does not get there, and when the budget
    /// of steps runs out.
    fn arg_edge_blank(
        &self,
        loc: Loc,
        param: ExpansionInfo,
        at_end: bool,
        budget: &mut u32,
        left: &mut Left,
    ) -> bool {
        let ExpansionInfo { kind: ExpansionKind::Macro { .. }, expansion: inv, .. } = param else {
            return false;
        };
        let mut s = self.immediate_spelling_loc(loc);
        loop {
            if *budget == 0 || !s.is_valid() {
                return false;
            }
            *budget -= 1;
            if self.same_entry_distance(inv.lo, s).is_some()
                && self.same_entry_distance(s, inv.hi).is_some()
            {
                let span = if at_end { Span::new(s, inv.hi) } else { Span::new(inv.lo, s) };
                let Some(text) = self.span_text(span) else { return false };
                return if at_end { skip_blank(text) == ")" } else { first_arg_blank(text) };
            }
            match self.step_out(s, at_end, false, budget, left) {
                Some((next, _)) => s = next,
                None => return false,
            }
        }
    }

    /// [`Self::editable_range`] as `(file, begin, end)` byte offsets in
    /// the buffer's text (`begin <= end`; equal for an insertion point).
    pub fn editable_file_range(&self, range: Span) -> Option<(FileId, u32, u32)> {
        let span = self.editable_range(range)?;
        let (file, lo) = self.offset_of(span.lo)?;
        let (_, hi) = self.offset_of(span.hi)?;
        Some((file, lo, hi))
    }
}

#[cfg(test)]
mod tests {
    use super::{first_arg_blank, invocation_args, skip_blank};

    #[test]
    fn blanks_and_the_first_argument() {
        assert_eq!(skip_blank(" /* ) */ // ,\n)"), ")");
        assert_eq!(skip_blank(" // a \\\n b\n,"), ",");
        assert_eq!(skip_blank(" \\\n )"), ")");
        assert_eq!(skip_blank(" EF(j))"), "EF(j))");
        assert!(first_arg_blank("W( /* c */ "));
        assert!(first_arg_blank("W /**/ (\n"));
        assert!(!first_arg_blank("W(EF(j) "));
        assert!(!first_arg_blank("M2(R{}, "));
        assert!(!first_arg_blank("W(EF(junk) // (\n"));
        assert!(!first_arg_blank("W(\n#define Z (\n"));
        assert_eq!(skip_blank("/\\\n* ) *\\ \n/)"), ")");
        assert_eq!(skip_blank("/\\\n/ ,\n)"), ")");
        assert_eq!(skip_blank("/\\\n* )"), "/\\\n* )");
        assert_eq!(skip_blank("/ \\\n* )"), "/ \\\n* )");
    }

    #[test]
    fn invocation_arguments() {
        assert_eq!(invocation_args("OP"), Some(vec![]));
        assert_eq!(invocation_args("OPN()"), Some(vec![""]));
        assert_eq!(invocation_args("OPN /**/ ( junk )"), Some(vec![" junk "]));
        assert_eq!(invocation_args("SEL(f(a, b), c)"), Some(vec!["f(a, b)", " c"]));
        assert_eq!(invocation_args("SEL(/* , ) */ a, b)"), Some(vec!["/* , ) */ a", " b"]));
        assert_eq!(invocation_args("SEL(a // ,\n, b)"), Some(vec!["a // ,\n", " b"]));
        assert_eq!(invocation_args("OPN(\n#if 1\n#endif\n)"), Some(vec!["\n#if 1\n#endif\n"]));
        assert_eq!(invocation_args("Q(\",\", x)"), None);
        assert_eq!(invocation_args("Q(a /* x)"), None);
        assert_eq!(invocation_args("Q(a))"), None);
        assert_eq!(invocation_args("Q(a"), None);
        assert_eq!(invocation_args("Q((a, b)"), None);
        assert_eq!(invocation_args("Q(/\\\n* ( *\\\n/, b)"), Some(vec!["/\\\n* ( *\\\n/", " b"]));
    }
}
