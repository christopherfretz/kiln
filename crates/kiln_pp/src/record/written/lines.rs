//! The directive lines of a source file, read as the lexer reads it
//! (spec/pp.md "Written ranges", "Directive lines"): one scan of the
//! whole file, so that a logical line is known from its true start even
//! when a block comment or a raw string literal carries it across line
//! terminators.
//!
//! Line terminators are LF, CR and CR LF; a splice is `\`, horizontal
//! white space and a terminator (LF CR and CR LF count as one); only a
//! block comment, a raw string literal and a splice carry a logical line
//! past a terminator. The lexer's reading depends on options the record
//! does not keep (raw string literals: C++11 and GNU C99; digit
//! separators: C++14 and C23; `//` in strict C89; header-names after
//! `include`, `import`, `embed` and `__has_include`; literals in
//! assembler-with-cpp), so where one of them could change what follows,
//! every reading is followed, and a byte is on a directive line when it
//! is in any reading. `%:` and `??=` count as `#`. A `??/` (a trigraph
//! `\` with trigraphs on), or a `??'` (`^`) outside comments, makes the
//! rest of the file, from the start of its logical line, unknown, as do
//! more than [`MAX_READINGS`] readings at once.

use super::NoWritten;

/// The readings followed at once before the rest of the file is unknown.
const MAX_READINGS: usize = 64;

/// A file's directive lines, each from its `#` (or `%:`, `??=`; from the
/// splices before it, where the lexer starts the token) to the terminator
/// that ends its logical line, and the parts the scan could
/// not tell. Both sorted and disjoint.
#[derive(Debug, Default)]
pub(in crate::record) struct Lines {
    dirs: Vec<(u32, u32)>,
    unsure: Vec<(u32, u32)>,
}

impl Lines {
    pub(in crate::record) fn bytes(&self) -> usize {
        (self.dirs.capacity() + self.unsure.capacity()) * size_of::<(u32, u32)>()
    }

    /// `Directive` when bytes `[a, b)` meet a directive line, `Unknown`
    /// when they meet a part the scan could not tell.
    pub(in crate::record) fn check(&self, a: u32, b: u32) -> Result<(), NoWritten> {
        let meets = |v: &[(u32, u32)]| {
            let k = v.partition_point(|&(_, end)| end <= a);
            v.get(k).is_some_and(|&(start, _)| start < b)
        };
        if meets(&self.dirs) {
            Err(NoWritten::Directive)
        } else if meets(&self.unsure) {
            Err(NoWritten::Unknown)
        } else {
            Ok(())
        }
    }
}

/// The length of a line splice at `i` (`\`, horizontal white space, then
/// LF, CR, LF CR or CR LF, as the lexer's phase 2), or 0.
pub(in crate::record) fn splice_len(t: &[u8], i: usize) -> usize {
    if t.get(i) != Some(&b'\\') {
        return 0;
    }
    let mut k = i + 1;
    while matches!(t.get(k), Some(b' ' | b'\t' | 0x0b | 0x0c)) {
        k += 1;
    }
    match (t.get(k), t.get(k + 1)) {
        (Some(b'\n'), Some(b'\r')) | (Some(b'\r'), Some(b'\n')) => k + 2 - i,
        (Some(b'\n' | b'\r'), _) => k + 1 - i,
        _ => 0,
    }
}

/// The byte after any splices at `i`, and where it is.
fn dec(t: &[u8], mut i: usize) -> (Option<u8>, usize) {
    loop {
        let n = splice_len(t, i);
        if n == 0 {
            return (t.get(i).copied(), i);
        }
        i += n;
    }
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// A byte that may or may not continue an identifier or a pp-number: `$`
/// (`-fdollars-in-identifiers`), a non-ASCII character (white space, or
/// an identifier character); non-ASCII continuation bytes follow theirs.
fn maybe_ident(c: u8) -> Option<bool> {
    match c {
        b'$' | 0xc0.. => Some(true),
        0x80..=0xbf => Some(false),
        _ => None,
    }
}

/// What is known of the logical line a reading is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    /// No token yet.
    Start,
    /// A directive, from its `#`.
    Dir(usize),
    /// Another token came first.
    Other,
}

impl First {
    fn token(self) -> First {
        if self == First::Start { First::Other } else { self }
    }

    fn hash(self, at: usize) -> First {
        if self == First::Start { First::Dir(at) } else { self }
    }

    fn same_kind(self, o: First) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&o)
    }
}

/// One reading: outside comments and literals at `pos`.
#[derive(Clone, Copy, Debug)]
struct Reading {
    pos: usize,
    /// The start of its logical line.
    line: usize,
    first: First,
    /// After `include`, `import` or `embed` (1, a `<` may start a
    /// header-name), or after `__has_include` or `__has_embed` (2, a `(`
    /// comes first).
    hdr: u8,
}

/// Where a comment or literal ends, or `None` at a `??/`.
type End = Option<usize>;

struct Scan<'a> {
    t: &'a [u8],
    readings: Vec<Reading>,
    dirs: Vec<(u32, u32)>,
    unsure: Vec<(u32, u32)>,
}

/// The directive lines of `t`.
pub(in crate::record) fn scan(t: &[u8]) -> Lines {
    let start = if t.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    let mut s = Scan {
        t,
        readings: vec![Reading { pos: start, line: 0, first: First::Start, hdr: 0 }],
        dirs: Vec::new(),
        unsure: Vec::new(),
    };
    while !s.readings.is_empty() {
        if s.readings.len() > MAX_READINGS {
            let line = s.readings.iter().map(|r| r.line).min().unwrap_or(0);
            s.unsure.push((line as u32, t.len() as u32));
            break;
        }
        let mut k = 0;
        for (i, r) in s.readings.iter().enumerate() {
            if r.pos < s.readings[k].pos {
                k = i;
            }
        }
        let r = s.readings.swap_remove(k);
        s.step(r);
    }
    Lines { dirs: merge(s.dirs), unsure: merge(s.unsure) }
}

/// Sorted, with overlapping and touching intervals joined.
fn merge(mut v: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    v.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(v.len());
    for (s, e) in v {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out.shrink_to_fit();
    out
}

impl Scan<'_> {
    /// Adds a reading, joined with one at the same place in the same
    /// state (keeping the earlier line start and `#`: a superset).
    fn push(&mut self, rd: Reading) {
        let same = self
            .readings
            .iter_mut()
            .find(|o| o.pos == rd.pos && o.hdr == rd.hdr && o.first.same_kind(rd.first));
        match same {
            Some(o) => {
                o.line = o.line.min(rd.line);
                if let (First::Dir(a), First::Dir(b)) = (o.first, rd.first) {
                    o.first = First::Dir(a.min(b));
                }
            }
            None => self.readings.push(rd),
        }
    }

    /// The reading continues at `pos` after a token.
    fn token(&mut self, rd: Reading, pos: usize) {
        self.push(Reading { pos, first: rd.first.token(), hdr: 0, ..rd });
    }

    /// The reading continues at `pos` after a comment or a literal, or
    /// its logical line on is unknown.
    fn after(&mut self, rd: Reading, end: End, token: bool) {
        match end {
            Some(pos) => {
                let first = if token { rd.first.token() } else { rd.first };
                let hdr = if token { 0 } else { rd.hdr };
                self.push(Reading { pos, first, hdr, ..rd });
            }
            None => self.unsure.push((rd.line as u32, self.t.len() as u32)),
        }
    }

    fn end_line(&mut self, rd: Reading, at: usize) {
        if let First::Dir(s) = rd.first {
            self.dirs.push((s as u32, at as u32));
        }
    }

    fn step(&mut self, mut rd: Reading) {
        let src = self.t;
        let (c, q) = dec(src, rd.pos);
        let Some(c) = c else {
            self.end_line(rd, src.len());
            return;
        };
        match c {
            b'\n' | b'\r' => {
                self.end_line(rd, q);
                let next = if c == b'\r' && src.get(q + 1) == Some(&b'\n') { q + 2 } else { q + 1 };
                self.push(Reading { pos: next, line: next, first: First::Start, hdr: 0 });
            }
            // A `\` that is no splice counts as a blank: a UCN may be
            // white space, and a blank only makes a `#` after it more
            // likely a directive. A non-ASCII character may be white space
            // or start an identifier: both are read.
            b' ' | b'\t' | 0x0b | 0x0c | 0 | b'\\' | 0x80.. => {
                if c >= 0xc0 {
                    self.ident(rd, q);
                }
                rd.pos = q + 1;
                self.push(rd);
            }
            b'$' => {
                self.ident(rd, q);
                self.token(rd, q + 1);
            }
            b'/' => {
                let (d, q2) = dec(src, q + 1);
                match d {
                    Some(b'*') => self.after(rd, self.block_end(q2 + 1), false),
                    Some(b'/') => {
                        let (end, slash_star) = self.line_comment_end(q2 + 1);
                        if slash_star || dec(src, q2 + 1).0 == Some(b'*') {
                            // Strict C89: `//*` is `/` and a comment, and in
                            // preprocessed output `//` is two `/`.
                            self.token(rd, q + 1);
                        }
                        self.after(rd, end, false);
                    }
                    _ => self.token(rd, q + 1),
                }
            }
            b'"' | b'\'' => {
                let (end, closed) = self.literal_end(q + 1, c);
                if !closed {
                    // Assembler-with-cpp: an unterminated or empty
                    // literal is its quote alone.
                    self.token(rd, q + 1);
                }
                self.after(rd, end, true);
            }
            b'#' => self.push(Reading { pos: q + 1, first: rd.first.hash(rd.pos), hdr: 0, ..rd }),
            b'%' => match dec(src, q + 1) {
                (Some(b':'), q2) => {
                    self.push(Reading { pos: q2 + 1, first: rd.first.hash(rd.pos), hdr: 0, ..rd });
                }
                _ => self.token(rd, q + 1),
            },
            b'?' if src[q..].starts_with(b"??/") || src[q..].starts_with(b"??'") => {
                self.after(rd, None, true);
            }
            b'?' if src[q..].starts_with(b"??=") => {
                self.push(Reading { pos: q + 3, first: rd.first.hash(rd.pos), hdr: 0, ..rd });
            }
            b'<' if rd.hdr == 1 => {
                self.after(rd, self.header_end(q + 1), true);
                self.token(rd, q + 1);
            }
            b'(' if rd.hdr == 2 => {
                self.push(Reading { pos: q + 1, first: rd.first.token(), hdr: 1, ..rd });
            }
            b'0'..=b'9' => self.number(rd, q),
            b'.' if dec(src, q + 1).0.is_some_and(|d| d.is_ascii_digit()) => self.number(rd, q),
            _ if is_ident(c) => self.ident(rd, q),
            _ => self.token(rd, q + 1),
        }
    }

    /// An identifier at `q`: a raw string literal's prefix, a keyword
    /// before a header-name, or another. A non-ASCII character in it may
    /// be white space (or not an identifier character) that ends it, so
    /// the identifier is also ended there.
    fn ident(&mut self, rd: Reading, q: usize) {
        let src = self.t;
        let mut name = [0u8; 20];
        let mut n = 0;
        let mut p = q;
        loop {
            match dec(src, p) {
                (Some(c), at) if is_ident(c) => {
                    if n < name.len() {
                        name[n] = c;
                    }
                    n += 1;
                    p = at + 1;
                }
                (Some(c), at) if let Some(starts) = maybe_ident(c) => {
                    if starts && at > q {
                        self.ident_end(rd, if n <= name.len() { &name[..n] } else { &[] }, at);
                    }
                    n = name.len() + 1;
                    p = at + 1;
                }
                _ => break,
            }
        }
        self.ident_end(rd, if n <= name.len() { &name[..n] } else { &[] }, p);
    }

    /// The reading after an identifier `name` that ends at `p`.
    fn ident_end(&mut self, rd: Reading, name: &[u8], p: usize) {
        let src = self.t;
        let first = rd.first.token();
        if let (Some(b'"'), quote) = dec(src, p)
            && matches!(name, b"R" | b"LR" | b"u8R" | b"uR" | b"UR")
        {
            // A raw string literal (C++11, GNU C99); else the quote starts
            // an ordinary literal, read from `p`.
            for end in raw_ends(src, quote + 1) {
                self.push(Reading { pos: end, first, hdr: 0, ..rd });
            }
        }
        let hdr = match name {
            b"include" | b"include_next" | b"import" | b"embed" => 1,
            b"__has_include" | b"__has_include_next" | b"__has_embed" => 2,
            _ => 0,
        };
        self.push(Reading { pos: p, first, hdr, ..rd });
    }

    /// A pp-number at `q`. A `'` before a digit or nondigit is a digit
    /// separator (C++14, C23) or starts a character literal.
    fn number(&mut self, rd: Reading, q: usize) {
        let src = self.t;
        let first = rd.first.token();
        let mut p = q + 1;
        loop {
            match dec(src, p) {
                (Some(b'e' | b'E' | b'p' | b'P'), at) => {
                    p = at + 1;
                    if let (Some(b'+' | b'-'), sign) = dec(src, p) {
                        p = sign + 1;
                    }
                }
                (Some(c), at) if is_ident(c) || c == b'.' => p = at + 1,
                (Some(c), at) if let Some(starts) = maybe_ident(c) => {
                    // An identifier character, or one that ends the number.
                    if starts {
                        self.push(Reading { pos: at, first, hdr: 0, ..rd });
                    }
                    p = at + 1;
                }
                (Some(b'\''), at)
                    if dec(src, at + 1).0.is_some_and(|d| is_ident(d) || d >= 0x80) =>
                {
                    self.push(Reading { pos: at, first, hdr: 0, ..rd });
                    p = at + 1;
                }
                _ => break,
            }
        }
        self.push(Reading { pos: p, first, hdr: 0, ..rd });
    }

    /// The end of a block comment whose text starts at `p` (the end of the
    /// file when it does not end).
    fn block_end(&self, mut p: usize) -> End {
        let src = self.t;
        loop {
            match dec(src, p) {
                (None, _) => return Some(src.len()),
                (Some(b'*'), at) => match dec(src, at + 1) {
                    (Some(b'/'), slash) => return Some(slash + 1),
                    _ => p = at + 1,
                },
                (Some(b'?'), at) if src[at..].starts_with(b"??/") => return None,
                (Some(_), at) => p = at + 1,
            }
        }
    }

    /// The terminator ending a line comment whose text starts at `p`, and
    /// whether the text holds a `/*`.
    fn line_comment_end(&self, mut p: usize) -> (End, bool) {
        let src = self.t;
        let mut slash_star = false;
        loop {
            match dec(src, p) {
                (None, _) => return (Some(src.len()), slash_star),
                (Some(b'\n' | b'\r'), at) => return (Some(at), slash_star),
                (Some(b'?'), at) if src[at..].starts_with(b"??/") => return (None, slash_star),
                (Some(b'/'), at) => {
                    slash_star |= dec(src, at + 1).0 == Some(b'*');
                    p = at + 1;
                }
                (Some(_), at) => p = at + 1,
            }
        }
    }

    /// The end of a string or character literal whose text starts at `p`,
    /// and whether it is closed and not empty.
    fn literal_end(&self, mut p: usize, quote: u8) -> (End, bool) {
        let src = self.t;
        let text = p;
        loop {
            match dec(src, p) {
                (None, _) => return (Some(src.len()), false),
                (Some(b'\n' | b'\r'), at) => return (Some(at), false),
                (Some(c), at) if c == quote => return (Some(at + 1), at > text),
                // An escape; a terminator after the `\` still ends the
                // literal.
                (Some(b'\\'), at) => match dec(src, at + 1) {
                    (Some(b'\n' | b'\r'), nl) => p = nl,
                    (_, next) => p = next + 1,
                },
                (Some(b'?'), at)
                    if src[at..].starts_with(b"??/") || src[at..].starts_with(b"??'") =>
                {
                    return (None, true);
                }
                (Some(_), at) => p = at + 1,
            }
        }
    }

    /// The end of a header-name whose text starts at `p`, at its `>` (or
    /// the terminator or end of file that ends it unclosed).
    fn header_end(&self, mut p: usize) -> End {
        let src = self.t;
        loop {
            match dec(src, p) {
                (None, _) => return Some(src.len()),
                (Some(b'\n' | b'\r'), at) => return Some(at),
                (Some(b'>'), at) => return Some(at + 1),
                (Some(b'?'), at) if src[at..].starts_with(b"??/") => return None,
                (Some(_), at) => p = at + 1,
            }
        }
    }
}

/// Where a raw string literal whose delimiter starts at `d0` ends, as
/// the lexer reads it (`lex_raw_string`): splices and trigraphs are not
/// read in it; a bad delimiter skips to the next `"`; one with `$`, `@`
/// or `` ` `` is bad before C++26, so both ends are given.
fn raw_ends(t: &[u8], d0: usize) -> Vec<usize> {
    let d_char = |b: u8| matches!(b, 0x21..=0x7e) && !matches!(b, b'(' | b')' | b'\\');
    let to_quote =
        || t[d0.min(t.len())..].iter().position(|&b| b == b'"').map_or(t.len(), |k| d0 + k + 1);
    let mut i = d0;
    while i < t.len() && i - d0 < 16 && d_char(t[i]) {
        i += 1;
    }
    if t.get(i) != Some(&b'(') {
        return vec![to_quote()];
    }
    let delim = &t[d0..i];
    let mut ends = Vec::with_capacity(2);
    if delim.iter().any(|b| matches!(b, b'$' | b'@' | b'`')) {
        ends.push(to_quote());
    }
    let mut k = i + 1;
    let end = loop {
        let Some(j) = t[k..].iter().position(|&b| b == b')') else { break t.len() };
        let close = k + j + 1;
        if t[close..].starts_with(delim) && t.get(close + delim.len()) == Some(&b'"') {
            break close + delim.len() + 1;
        }
        k = close;
    };
    ends.push(end);
    ends
}

#[cfg(test)]
mod tests {
    use super::{NoWritten, scan};

    /// The verdict for the bytes of the `n`th `needle` in `text`.
    fn at(text: &str, needle: &str, n: usize) -> Result<(), NoWritten> {
        let a = text.match_indices(needle).nth(n).expect("needle").0;
        scan(text.as_bytes()).check(a as u32, (a + needle.len()) as u32)
    }

    const DIR: Result<(), NoWritten> = Err(NoWritten::Directive);
    const UNK: Result<(), NoWritten> = Err(NoWritten::Unknown);

    #[test]
    fn terminators_and_splices() {
        assert_eq!(at("a::b\n", "a::b", 0), Ok(()));
        assert_eq!(at("a\n#if 1\nb", "a\n#if 1\nb", 0), DIR);
        assert_eq!(at("a\r#if 1\rb", "a\r#if 1\rb", 0), DIR);
        assert_eq!(at("a\r\n#if 1\r\nb", "a\r\n#if 1\r\nb", 0), DIR);
        assert_eq!(at("a\n\r#if 1\n\rb", "a\n\r#if 1\n\rb", 0), DIR);
        assert_eq!(at("a \\\n#b c", "a \\\n#b c", 0), Ok(()));
        assert_eq!(at("a \\  \n#b c", "a \\  \n#b c", 0), Ok(()));
        assert_eq!(at("a \\\r#b c", "a \\\r#b c", 0), Ok(()));
        assert_eq!(at("a \\\n\r#b c", "a \\\n\r#b c", 0), Ok(()));
        // A splice right before `#` joins it to the line before.
        assert_eq!(at("int a; \\\n#define X\nY", "Y", 0), Ok(()));
        assert_eq!(at("\\\n#define X\nY", "X", 0), DIR);
        // `\` with no newline after its blanks is no splice.
        assert_eq!(at("a \\ x\n#b c", "a \\ x\n#b c", 0), DIR);
        assert_eq!(at("\u{feff}#define X 1\n", "X", 0), DIR);
        assert_eq!(at("  %: define X\n", "X", 0), DIR);
        assert_eq!(at("  %\\\n: define X\n", "X", 0), DIR);
        assert_eq!(at("??= define X\n", "X", 0), DIR);
        assert_eq!(at("a ? b : c; # x\n", "c", 0), Ok(()));
    }

    #[test]
    fn literals() {
        // A splice with blanks or CR LF in a literal, and a lone CR.
        assert_eq!(at("f(\"a\\ \nb\"\n#define Q 1\n, c);\n", "\"a", 0), Ok(()));
        assert_eq!(at("f(\"a\\ \nb\"\n#define Q 1\n, c);\n", "Q", 0), DIR);
        let crlf = "f(\"a\\\r\nb\"\r\n#define Q 1\r\n, c);\r\n";
        assert_eq!(at(crlf, "Q", 0), DIR);
        assert_eq!(at(crlf, "\"a\\\r\nb\"\r\n#define Q 1\r\n, c", 0), DIR);
        assert_eq!(at("a::\r#define Q 1\rb;\r", "a::\r#define Q 1\rb", 0), DIR);
        // A literal ends at a terminator.
        assert_eq!(at("x = \"\n#\" b;", "b", 0), DIR);
        assert_eq!(at("x = '\\\\'\n#if 1\n", "1", 0), DIR);
        assert_eq!(at("x = \"\\\"#\"; y\n", "y", 0), Ok(()));
        // An escape before a terminator (after a splice) does not take it.
        assert_eq!(at("x = '\\\\\r\n\n%: if 1\n", "if", 0), DIR);
        // A non-ASCII character may end an identifier or be in one.
        assert_eq!(at("#define M x\u{a0}R\"(\n#if 1\n)\" /*\n*/ y\nz", "y", 0), DIR);
        assert_eq!(at("#define M \u{feff}0x1e+R\"\n)\" /*\n*/ y\nz", "y", 0), DIR);
        assert_eq!(at("#define M $0x1e+R\"\n)\" /*\n*/ y\nz", "y", 0), DIR);
        assert_eq!(at("u8\"a\" L'b' u'c' U\"d\" u8'e' x\n#if 1\n", "x\n#if", 0), DIR);
        assert_eq!(at("1'000 '\\'' b\n", "b", 0), Ok(()));
        // C++11: `'000 /*` is a literal to the line's end, so `#if` is
        // a directive; C++14: a comment, and `#if` is in it.
        assert_eq!(at("1'000 /*\n#if 1\n*/ x\n", "if", 0), DIR);
        // Assembler-with-cpp: the unterminated `'` is a token, and the
        // comment carries the `#define` line to `y`.
        assert_eq!(at("#define X ' /*\n*/ y\nz", "y", 0), DIR);
        assert_eq!(at("#define X ' /*\n*/ y\nz", "z", 0), Ok(()));
    }

    #[test]
    fn raw_strings() {
        let s = "a = R\"x(\n#define Q\n)x\" + b;\n#if 1\n";
        assert_eq!(at(s, "b", 0), Ok(()));
        // C: `R` and an unterminated literal; the `#define` is real.
        assert_eq!(at(s, "Q", 0), DIR);
        assert_eq!(at(s, "1", 0), DIR);
        assert_eq!(at("u8R\"(\n)\" LR\"(\n)\" uR\"(x)\" UR\"(y)\" z\n", "z", 0), Ok(()));
        // C++: the raw string hides the `/*`; C: the literal `"x(a"`
        // ends before it, and the comment carries the `#define` line.
        let s = "#define M R\"x(a\" /*)x\"\n#if 1\n*/ q\n";
        assert_eq!(at(s, "q", 0), DIR);
        assert_eq!(at(s.replace("/*", "/").as_str(), "q", 0), Ok(()));
        // A bad delimiter skips to the next `"`: here the `/*` after it
        // carries the `#define` line to `z`.
        let s = "#define M R\"x y(\n\" /*\n#if 1\n*/ z\n";
        assert_eq!(at(s, "z", 0), DIR);
        // Splices are not read in a raw string literal.
        assert_eq!(at("a = R\"(\\\n)\" b\n", "b", 0), Ok(()));
    }

    #[test]
    fn comments() {
        assert_eq!(at("/*\n*/ #ifdef FOO\n#endif\nint x;\n", "FOO", 0), DIR);
        assert_eq!(at("/*\n*/ #ifdef FOO\n#endif\nint x;\n", "x", 0), Ok(()));
        assert_eq!(at("int a;\r#ifdef FOO\r#endif\rint x;\r", "FOO", 0), DIR);
        assert_eq!(at("int a; /*\n*/ #x y\n", "y", 0), Ok(()));
        assert_eq!(at("#if A /*\n*/ && B\nC", "B", 0), DIR);
        assert_eq!(at("#if A /*\n*/ && B\nC", "C", 0), Ok(()));
        assert_eq!(at("a /* \r #x \r */ b", "b", 0), Ok(()));
        assert_eq!(at("a /* \r #x \r */ b", "a /* \r #x \r */ b", 0), Ok(()));
        assert_eq!(at("a /*\n*/ #define X\nb", "a /*\n*/ #define X\nb", 0), Ok(()));
        assert_eq!(at("a\n/*\n*/ #define X\nb", "a\n/*", 0), Ok(()));
        assert_eq!(at("a\n/*\n*/ #define X\nb", "a\n/*\n*/ #", 0), DIR);
        assert_eq!(at("x /\\\n* c\n#if *\\\n/ y\n", "y", 0), Ok(()));
        // A splice continues a line comment.
        assert_eq!(at("a // x \\\n#if 1\nb", "b", 0), Ok(()));
        assert_eq!(at("a // x \\ \r\n#if 1\nb", "b", 0), Ok(()));
        assert_eq!(at("a // x\n#if 1\nb", "a // x\n#if", 0), DIR);
        // Strict C89 `//*` and `-E`: `/` and a block comment.
        assert_eq!(at("#define X 1 //* c\n*/ + 2\nq", "2", 0), DIR);
        assert_eq!(at("#define X 1 // c /*\n*/ y\nq", "y", 0), DIR);
        assert_eq!(at("#define X 1 // c /*\n*/ y\nq", "q", 0), Ok(()));
    }

    #[test]
    fn header_names() {
        assert_eq!(at("#include <a/*b>\n#if 1\n*/ x\n", "if", 0), DIR);
        assert_eq!(at("#if __has_include(<a\"b>) /*\n*/ x\n", "x", 0), DIR);
        assert_eq!(at("import <a/*b>;\n#if 1\n*/ x\n", "if", 0), DIR);
    }

    #[test]
    fn trigraph_splice_is_unknown() {
        assert_eq!(at("a\nb ??/\n#define X\nc\n", "c", 0), UNK);
        assert_eq!(at("a\nb ??/\n#define X\nc\n", "a", 0), Ok(()));
        assert_eq!(at("a\n\"??/\"\" x\n", "x", 0), UNK);
        assert_eq!(at("'??'/*\n#if 1\n*/ x\n", "if", 0), UNK);
        assert_eq!(at("/* ??' */ x\n", "x", 0), Ok(()));
    }
}
