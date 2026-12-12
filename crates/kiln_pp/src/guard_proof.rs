//! Read-only local Boolean `__has_include` / `__has_include_next` guard proof
//! for unevaluated `#if` / `#elif` directives (`CondOutcome::NotEvaluated` and
//! `CondOutcome::Dead`; spec/pp.md "Preprocessing record", WP-5183).
//!
//! Evaluated `#if` / `#elif` directives compute their exact `(must_true,
//! must_false)` guard sets inside [`crate::ifeval`] after macro expansion.
//! Unevaluated `#elif` directives (after an earlier taken branch) and nested
//! `#if` / `#elif` directives inside skipped groups are never macro-expanded
//! during preprocessing, so this module performs a strictly macro-free,
//! read-only syntactic Boolean proof directly on the directive's raw source
//! slice: any identifier other than `defined`, C++ alternative Boolean
//! operator names (`and`/`or`/`not`), and intact `__has_include` /
//! `__has_include_next` builtins fails closed so that an unexpanded macro
//! (e.g. `#define A 1 || 0` in `#if A && __has_include(<x.h>)`) can never
//! produce an unsound proof.

use std::borrow::Cow;

use kiln_source::FileId;

use crate::preprocessor::IncludeGuardAtom;

/// Recursion bound for parenthesized / negated unevaluated expressions.
const MAX_DEPTH: u32 = 128;

/// Maximum distinct `__has_include*` atoms tracked in one condition (`u64` mask).
const MAX_ATOMS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tok {
    And,
    Or,
    Not,
    LParen,
    RParen,
    Opaque,
    Guard(u8),
}

/// Removes C/C++ phase-2 line splices (`\\\n` and `\\\r\n`).
fn clean_line_splices(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
                i += 3;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    Cow::Owned(out)
}

struct Scanner<'a> {
    bytes: &'a [u8],
    pos: usize,
    cxx: bool,
    has_include_ok: bool,
    has_include_next_ok: bool,
    includer: Option<FileId>,
    lookup_from: Option<u32>,
    atoms: Vec<IncludeGuardAtom>,
}

impl<'a> Scanner<'a> {
    fn new(
        text: &'a str,
        cxx: bool,
        has_include_ok: bool,
        has_include_next_ok: bool,
        includer: Option<FileId>,
        lookup_from: Option<u32>,
    ) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
            cxx,
            has_include_ok,
            has_include_next_ok,
            includer,
            lookup_from,
            atoms: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek2(&self) -> Option<u8> {
        self.bytes.get(self.pos + 1).copied()
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), ()> {
        loop {
            while let Some(b) = self.peek() {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.peek() == Some(b'/') && self.peek2() == Some(b'/') {
                self.pos += 2;
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.peek() == Some(b'/') && self.peek2() == Some(b'*') {
                self.pos += 2;
                let mut closed = false;
                while self.pos + 1 < self.bytes.len() {
                    if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                        self.pos += 2;
                        closed = true;
                        break;
                    }
                    self.pos += 1;
                }
                if !closed {
                    return Err(());
                }
                continue;
            }
            return Ok(());
        }
    }

    fn scan_ident(&mut self) -> Result<&'a str, ()> {
        let start = self.pos;
        let Some(first) = self.peek() else { return Err(()) };
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return Err(());
        }
        self.pos += 1;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ())
    }

    fn scan_defined(&mut self) -> Result<Tok, ()> {
        self.skip_ws_and_comments()?;
        let has_paren = if self.peek() == Some(b'(') {
            self.pos += 1;
            self.skip_ws_and_comments()?;
            true
        } else {
            false
        };
        let name = self.scan_ident()?;
        if name == "defined" {
            return Err(());
        }
        if has_paren {
            self.skip_ws_and_comments()?;
            if self.peek() != Some(b')') {
                return Err(());
            }
            self.pos += 1;
        }
        Ok(Tok::Opaque)
    }

    fn scan_has_include(&mut self, next: bool) -> Result<Tok, ()> {
        self.skip_ws_and_comments()?;
        if self.peek() != Some(b'(') {
            return Err(());
        }
        self.pos += 1;
        self.skip_ws_and_comments()?;
        let start = self.pos;
        let close = match self.peek() {
            Some(b'<') => b'>',
            Some(b'"') => b'"',
            _ => return Err(()),
        };
        self.pos += 1;
        let mut found_close = false;
        while let Some(b) = self.peek() {
            if b == b'\n' || b == b'\r' {
                return Err(());
            }
            self.pos += 1;
            if b == close {
                found_close = true;
                break;
            }
        }
        if !found_close || self.pos - start < 3 {
            return Err(());
        }
        let written = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ())?;
        self.skip_ws_and_comments()?;
        if self.peek() != Some(b')') {
            return Err(());
        }
        self.pos += 1;
        let atom = IncludeGuardAtom {
            next,
            written: written.into(),
            includer: self.includer,
            lookup_from: if next { self.lookup_from } else { None },
        };
        let idx = if let Some(i) = self.atoms.iter().position(|a| a == &atom) {
            i
        } else {
            if self.atoms.len() >= MAX_ATOMS {
                return Err(());
            }
            let i = self.atoms.len();
            self.atoms.push(atom);
            i
        };
        Ok(Tok::Guard(idx as u8))
    }

    fn tokenize(&mut self) -> Result<Vec<Tok>, ()> {
        let mut toks = Vec::new();
        loop {
            self.skip_ws_and_comments()?;
            let Some(b) = self.peek() else {
                return Ok(toks);
            };
            match b {
                b'(' => {
                    self.pos += 1;
                    toks.push(Tok::LParen);
                }
                b')' => {
                    self.pos += 1;
                    toks.push(Tok::RParen);
                }
                b'!' if self.peek2() != Some(b'=') => {
                    self.pos += 1;
                    toks.push(Tok::Not);
                }
                b'&' if self.peek2() == Some(b'&') => {
                    self.pos += 2;
                    toks.push(Tok::And);
                }
                b'|' if self.peek2() == Some(b'|') => {
                    self.pos += 2;
                    toks.push(Tok::Or);
                }
                b'0'..=b'9' => {
                    self.pos += 1;
                    while let Some(c) = self.peek() {
                        if c.is_ascii_alphanumeric() || c == b'_' || c == b'\'' {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    if self.peek() == Some(b'.') {
                        return Err(());
                    }
                    toks.push(Tok::Opaque);
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    let ident = self.scan_ident()?;
                    let tok = match ident {
                        "defined" => self.scan_defined()?,
                        "and" if self.cxx => Tok::And,
                        "or" if self.cxx => Tok::Or,
                        "not" if self.cxx => Tok::Not,
                        "__has_include" if self.has_include_ok => self.scan_has_include(false)?,
                        "__has_include_next" if self.has_include_next_ok => {
                            self.scan_has_include(true)?
                        }
                        _ => return Err(()),
                    };
                    toks.push(tok);
                }
                _ => return Err(()),
            }
        }
    }
}

struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.pos).copied()
    }

    fn parse_or(&mut self, depth: u32) -> Result<(u64, u64), ()> {
        let (mut mt, mut mf) = self.parse_and(depth)?;
        while self.peek() == Some(Tok::Or) {
            self.pos += 1;
            let (rt, rf) = self.parse_and(depth)?;
            mt &= rt;
            mf |= rf;
        }
        Ok((mt, mf))
    }

    fn parse_and(&mut self, depth: u32) -> Result<(u64, u64), ()> {
        let (mut mt, mut mf) = self.parse_unary(depth)?;
        while self.peek() == Some(Tok::And) {
            self.pos += 1;
            let (rt, rf) = self.parse_unary(depth)?;
            mt |= rt;
            mf &= rf;
        }
        Ok((mt, mf))
    }

    fn parse_unary(&mut self, depth: u32) -> Result<(u64, u64), ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        if self.peek() == Some(Tok::Not) {
            self.pos += 1;
            let (t, f) = self.parse_unary(depth + 1)?;
            return Ok((f, t));
        }
        self.parse_primary(depth)
    }

    fn parse_primary(&mut self, depth: u32) -> Result<(u64, u64), ()> {
        match self.peek() {
            Some(Tok::LParen) => {
                if depth >= MAX_DEPTH {
                    return Err(());
                }
                self.pos += 1;
                let v = self.parse_or(depth + 1)?;
                if self.peek() != Some(Tok::RParen) {
                    return Err(());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(Tok::Opaque) => {
                self.pos += 1;
                Ok((0, 0))
            }
            Some(Tok::Guard(bit)) => {
                self.pos += 1;
                Ok((1u64 << bit, 0))
            }
            _ => Err(()),
        }
    }
}

/// Materializes `(must_true, must_false)` atom vectors from the bitmasks and
/// atom table.
pub(crate) fn materialize_guards(
    atoms: &[IncludeGuardAtom],
    must_true: u64,
    must_false: u64,
) -> (Vec<IncludeGuardAtom>, Vec<IncludeGuardAtom>) {
    let mut t = Vec::new();
    let mut f = Vec::new();
    for (i, atom) in atoms.iter().enumerate() {
        let bit = 1u64 << i;
        if must_true & bit != 0 {
            t.push(atom.clone());
        }
        if must_false & bit != 0 {
            f.push(atom.clone());
        }
    }
    (t, f)
}

/// Performs the read-only macro-free local Boolean guard proof on an
/// unevaluated `#if` / `#elif` condition slice. Returns `(must_true,
/// must_false)`, or empty vectors on any unsupported construct (fail closed).
pub(crate) fn parse_unevaluated_if_guards(
    text: &str,
    cxx: bool,
    has_include_ok: bool,
    has_include_next_ok: bool,
    includer: Option<FileId>,
    lookup_from: Option<u32>,
) -> (Vec<IncludeGuardAtom>, Vec<IncludeGuardAtom>) {
    if !text.contains("__has_include") && !text.contains('\\') {
        return (Vec::new(), Vec::new());
    }
    let cleaned = clean_line_splices(text);
    if !cleaned.contains("__has_include") {
        return (Vec::new(), Vec::new());
    }
    let mut scanner =
        Scanner::new(&cleaned, cxx, has_include_ok, has_include_next_ok, includer, lookup_from);
    let Ok(toks) = scanner.tokenize() else {
        return (Vec::new(), Vec::new());
    };
    if toks.is_empty() || scanner.atoms.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut parser = Parser { toks: &toks, pos: 0 };
    let Ok((mt, mf)) = parser.parse_or(0) else {
        return (Vec::new(), Vec::new());
    };
    if parser.pos != toks.len() || (mt == 0 && mf == 0) {
        return (Vec::new(), Vec::new());
    }
    materialize_guards(&scanner.atoms, mt, mf)
}

#[cfg(test)]
mod tests {
    use super::parse_unevaluated_if_guards;

    #[test]
    fn unevaluated_proof_sound_cases() {
        let (t, f) = parse_unevaluated_if_guards(
            " defined(FOO) && (__has_include(<a.h>) && !defined(BAR))",
            true,
            true,
            true,
            None,
            None,
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].written.as_ref(), "<a.h>");
        assert!(!t[0].next);
        assert!(f.is_empty());

        let (t, f) =
            parse_unevaluated_if_guards(" !__has_include(\"x.h\")", true, true, true, None, None);
        assert!(t.is_empty());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].written.as_ref(), "\"x.h\"");

        // Disjunction fails closed.
        let (t, f) = parse_unevaluated_if_guards(
            " defined(FOO) || __has_include(<a.h>)",
            true,
            true,
            true,
            None,
            None,
        );
        assert!(t.is_empty());
        assert!(f.is_empty());

        // Unknown identifier fails closed (could be `#define A 1 || 0`).
        let (t, f) =
            parse_unevaluated_if_guards(" A && __has_include(<a.h>)", true, true, true, None, None);
        assert!(t.is_empty());
        assert!(f.is_empty());

        // Macro-form operand fails closed.
        let (t, f) =
            parse_unevaluated_if_guards(" __has_include(HDR)", true, true, true, None, None);
        assert!(t.is_empty());
        assert!(f.is_empty());

        // Line splice in header name is cleaned.
        let (t, f) = parse_unevaluated_if_guards(
            " __has_include(<std\\\nint.h>)",
            true,
            true,
            true,
            None,
            None,
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].written.as_ref(), "<stdint.h>");
        assert!(f.is_empty());
    }
}
