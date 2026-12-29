//! The source lint of the outcome digest
//! (docs/design/wp-6891-outcome-digest.md, 5.2 and 5.4).
//!
//! 1. The walker (`crates/kiln_sema/src/outcome/`) names every variant and
//!    every field it meets, so that a new one does not compile until someone
//!    decides what it means for the digest. Forbidden there:
//!    - an arm that takes the rest: its pattern, or one alternative of it, is
//!      `_` or a name (`other`, `_other`, `n @ _`), or has one of these where
//!      the same place of another arm names a variant (`(_, K::A)` after
//!      `(K::B, K::A)`, `Some(_)` after `Some(K::A)`). Everything with `=>`
//!      is read as arms, also the arguments of a macro;
//!    - a `matches!`, with any brackets, whose pattern has a `_`, a name that
//!      starts with it, or takes the rest as above;
//!    - `..`, but for a range that has an operand on one side, and for the
//!      base of a struct (`..base`). `x[..]` and `v.drain(..)` look like
//!      patterns, so they are forbidden too;
//!    - a pattern that this lint cannot read, such as one that the call of a
//!      macro gives (`$p =>`).
//!
//!    A line with the marker `// outcome: open ok: <reason>` may have them.
//!    `xtask/outcome-open-patterns.txt` lists the lines that owe a marker or
//!    another text to the unit that wrote them. Every token of every file is
//!    read, but for the inside of a `#[cfg(test)] mod` whose braces match.
//! 2. `xtask/outcome-derived-choices.txt` pins the places of code generation
//!    and of the evaluator that look a name up or read a declaration's name:
//!    what they choose by it is on no node, so the walker cannot see it.
//!
//! Rules 3 and 4, on options and visibility, are in [`options`].

#![cfg(test)]

mod options;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const WALKER_DIR: &str = "crates/kiln_sema/src/outcome";
const CONSUMERS: [&str; 2] = ["crates/kiln_codegen/src", "crates/kiln_oven/src"];
const PINNED_FILE: &str = "xtask/outcome-derived-choices.txt";
const OPEN_FILE: &str = "xtask/outcome-open-patterns.txt";
const PAGE: &str = "docs/design/wp-6891-outcome-digest.md";
const MARKER: &str = "// outcome: open ok:";

/// Functions that find a declaration by its name or its arguments.
const LOOKUPS: &[&str] = &[
    "adl_lookup",
    "adl_lookup_at_end",
    "builtin_allocation_function",
    "direct_namespace_lookup",
    "find_constructor",
    "find_deduction_guide",
    "find_destructor",
    "find_member",
    "find_partial",
    "find_spec",
    "lookup_at_end",
    "lookup_in_class_core",
    "lookup_in_namespace",
    "lookup_local",
    "lookup_name",
    "lookup_ns_path",
    "lookup_ns_qualified",
    "lookup_ns_qualified_name",
    "lookup_ns_qualified_with_edges",
    "lookup_operator_unqualified",
];

/// Functions that ask for the name of a declaration.
const NAME_TESTS: &[&str] = &[
    "decl_name",
    "decl_named",
    "in_std",
    "in_std_namespace",
    "is_named",
    "is_std_enum",
    "is_std_function",
    "is_std_named",
    "is_std_record",
    "named",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("a source directory")
        .map(|e| e.expect("an entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// The sources below `dir`: path from the root, text.
fn all_sources(dir: &str) -> Vec<(String, String)> {
    let root = crate::util::repo_root();
    let mut files = Vec::new();
    rust_files(&root.join(dir), &mut files);
    assert!(!files.is_empty(), "no Rust source under {dir}");
    files
        .iter()
        .map(|f| {
            let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
            (rel, std::fs::read_to_string(f).expect("a readable source"))
        })
        .collect()
}

/// [`all_sources`] without the files that are tests by their name.
fn sources(dir: &str) -> Vec<(String, String)> {
    let mut files = all_sources(dir);
    files.retain(|(rel, _)| {
        !rel.contains("/tests/") && !rel.ends_with("/tests.rs") && !rel.ends_with("_tests.rs")
    });
    files
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    /// A string literal, without its quotes.
    Text,
    /// A number, a character or a lifetime.
    Other,
    Punct,
}

#[derive(Clone, Copy, Debug)]
struct Tok<'a> {
    kind: Kind,
    text: &'a str,
    line: usize,
}

impl Tok<'_> {
    fn is(&self, punct: &str) -> bool {
        self.kind == Kind::Punct && self.text == punct
    }
}

/// The tokens of `src` without comments and without its test modules.
fn tokens(src: &str) -> Vec<Tok<'_>> {
    let mut toks = all_tokens(src);
    let mut i = 0;
    while i < toks.len() {
        if let Some(end) = test_module(&toks, i) {
            toks.drain(i..end);
        } else {
            i += 1;
        }
    }
    toks
}

/// The index after the module that starts at `at` with exactly
/// `#[cfg(test)] mod <name> {`. None for `mod <name>;`, for a module with
/// something else before it, and when its brackets do not match: what is
/// after them would be left out too.
fn test_module(toks: &[Tok<'_>], at: usize) -> Option<usize> {
    let head = toks.get(at..at + 10)?;
    let text: Vec<&str> = head.iter().map(|t| t.text).collect();
    let starts = text[..8] == ["#", "[", "cfg", "(", "test", ")", "]", "mod"]
        && head[8].kind == Kind::Word
        && head[9].is("{");
    let mut open = Vec::new();
    for (i, t) in toks.iter().enumerate().skip(at + 9).take_while(|_| starts) {
        if let Some(n) = ["(", "[", "{"].iter().position(|p| t.is(p)) {
            open.push(n);
        } else if let Some(n) = [")", "]", "}"].iter().position(|p| t.is(p)) {
            if open.pop() != Some(n) {
                return None;
            }
            if open.is_empty() {
                return Some(i + 1);
            }
        }
    }
    None
}

fn all_tokens(src: &str) -> Vec<Tok<'_>> {
    let b = src.as_bytes();
    // Outside a literal and a comment, what is not ASCII is in a name.
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || !c.is_ascii();
    let mut out: Vec<Tok<'_>> = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < b.len() {
        let start = i;
        let rest = &src[i..];
        let mut kind = Kind::Punct;
        let mut inner = None;
        if b[i].is_ascii_whitespace() {
            line += usize::from(b[i] == b'\n');
            i += 1;
            continue;
        } else if rest.starts_with("//") {
            i += rest.find('\n').unwrap_or(rest.len());
            continue;
        } else if rest.starts_with("/*") {
            let mut depth = 0;
            loop {
                if src[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if src[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
                if depth == 0 || i >= b.len() {
                    break;
                }
                while !src.is_char_boundary(i) {
                    i += 1;
                }
            }
            line += src[start..i].matches('\n').count();
            continue;
        } else if let Some(hashes) = raw_string(rest) {
            kind = Kind::Text;
            let from = i + rest.find('"').expect("a quote") + 1;
            let close = format!("\"{}", "#".repeat(hashes));
            let to = src[from..].find(&close).map_or(src.len(), |n| from + n);
            inner = Some((from, to));
            i = (to + close.len()).min(src.len());
        } else if b[i] == b'"' {
            kind = Kind::Text;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += 1 + usize::from(b[i] == b'\\');
            }
            inner = Some((start + 1, i.min(b.len())));
            i += 1;
        } else if b[i] == b'\'' {
            kind = Kind::Other;
            let mut chars = rest[1..].char_indices();
            let first = chars.next().map_or(' ', |(_, c)| c);
            let next = chars.next();
            i += if first == '\\' {
                // `'\''` and `'\u{..}'`.
                3 + rest.get(3..).and_then(|r| r.find('\'')).unwrap_or_default() + 1
            } else if let Some((n, '\'')) = next {
                n + 2
            } else {
                1 + rest[1..].bytes().take_while(|&c| word(c)).count()
            };
        } else if word(b[i]) {
            kind = if b[i].is_ascii_digit() { Kind::Other } else { Kind::Word };
            i += rest.bytes().take_while(|&c| word(c)).count();
        } else {
            let long = ["..=", "=>", "..", "::", "->", "||"].iter().find(|p| rest.starts_with(**p));
            i += long.map_or_else(|| rest.chars().next().map_or(1, char::len_utf8), |p| p.len());
        }
        let (from, to) = inner.unwrap_or((start, i));
        out.push(Tok { kind, text: &src[from..to], line });
        line += src[start..i.min(src.len())].matches('\n').count();
    }
    out
}

/// The number of `#` of the raw string literal that `rest` starts with.
fn raw_string(rest: &str) -> Option<usize> {
    let r = rest.strip_prefix("br").or_else(|| rest.strip_prefix('r'))?;
    let hashes = r.bytes().take_while(|&c| c == b'#').count();
    r[hashes..].starts_with('"').then_some(hashes)
}

/// The index after the group that opens at `open`.
fn after_group(toks: &[Tok<'_>], open: usize) -> usize {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(open) {
        if ["(", "[", "{"].iter().any(|p| t.is(p)) {
            depth += 1;
        } else if [")", "]", "}"].iter().any(|p| t.is(p)) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i + 1;
            }
        }
    }
    toks.len()
}

/// The first index from `from` on, outside every group, where `stop` holds.
fn find_outside(toks: &[Tok<'_>], from: usize, stop: impl Fn(&Tok<'_>) -> bool) -> Option<usize> {
    let mut i = from;
    while i < toks.len() {
        if stop(&toks[i]) {
            return Some(i);
        }
        i = if ["(", "[", "{"].iter().any(|p| toks[i].is(p)) {
            after_group(toks, i)
        } else {
            i + 1
        };
    }
    None
}

/// A pattern, as far as it matters what it leaves open.
#[derive(Debug)]
enum Pat<'a> {
    /// `_` or a name, at this line: it takes every value.
    Any(usize),
    /// A literal, a range or `..`, which has a rule of its own.
    Value,
    /// A variant or a constant, and what is in it by field or by place.
    /// Without a name a tuple or a slice.
    Named(Option<&'a str>, Vec<(String, Self)>),
    Or(Vec<Self>),
    /// What this reader does not know, at this line.
    Unread(usize),
}

impl Pat<'_> {
    fn names_a_variant(&self) -> bool {
        match self {
            Pat::Any(_) | Pat::Value | Pat::Unread(_) => false,
            Pat::Named(name, inner) => {
                name.is_some() || inner.iter().any(|(_, p)| p.names_a_variant())
            }
            Pat::Or(all) => all.iter().any(Pat::names_a_variant),
        }
    }

    /// Whether every value matches: `_`, `(_, other)`.
    fn takes_all(&self) -> Option<usize> {
        match self {
            Pat::Any(line) => Some(*line),
            Pat::Named(None, inner) => {
                let lines: Option<Vec<usize>> = inner.iter().map(|(_, p)| p.takes_all()).collect();
                lines?.first().copied()
            }
            Pat::Or(all) => all.iter().find_map(Pat::takes_all),
            Pat::Value | Pat::Named(..) | Pat::Unread(_) => None,
        }
    }

    fn unread(&self, out: &mut Vec<usize>) {
        match self {
            Pat::Unread(line) => out.push(*line),
            Pat::Named(_, inner) => inner.iter().for_each(|(_, p)| p.unread(out)),
            Pat::Or(all) => all.iter().for_each(|p| p.unread(out)),
            Pat::Any(_) | Pat::Value => {}
        }
    }

    /// What stands at each place below `at`: whether a variant is named
    /// there, and the lines that take any value.
    fn places(&self, at: &str, out: &mut BTreeMap<String, (bool, Vec<usize>)>) {
        let place = out.entry(at.to_owned()).or_default();
        place.0 |= self.names_a_variant();
        match self {
            Pat::Any(line) => place.1.push(*line),
            Pat::Named(name, inner) => {
                for (field, p) in inner {
                    p.places(&format!("{at}/{}.{field}", name.unwrap_or_default()), out);
                }
            }
            Pat::Or(all) => all.iter().for_each(|p| p.places(at, out)),
            Pat::Value | Pat::Unread(_) => {}
        }
    }
}

/// The parts of `toks` between the `by` outside every group.
fn split_at<'t, 'a>(toks: &'t [Tok<'a>], by: &str) -> Vec<&'t [Tok<'a>]> {
    let (mut out, mut from) = (Vec::new(), 0);
    while let Some(to) = find_outside(toks, from, |t| t.is(by)) {
        out.push(&toks[from..to]);
        from = to + 1;
    }
    out.push(&toks[from..]);
    out
}

/// The macros of a file that stand for a pattern of paths only,
/// `K::$first $(| K::$kind)*`, in each of their definitions.
fn pattern_macros<'a>(toks: &[Tok<'a>]) -> Vec<&'a str> {
    let (mut out, mut open) = (Vec::new(), Vec::new());
    for (name, rules) in macro_rules(toks) {
        let bodies = split_at(&toks[rules], ";").into_iter().filter(|r| !r.is_empty()).map(|r| {
            let arrow = find_outside(r, 0, |t| t.is("=>"))?;
            r.get(arrow + 2..r.len() - 1)
        });
        let paths = |body: &[Tok<'_>]| {
            let left: Vec<Tok<'_>> = body
                .iter()
                .filter(|t| !["$", "(", ")", "*", "+"].iter().any(|p| t.is(p)))
                .copied()
                .collect();
            split_at(&left, "|").iter().all(|p| {
                let pairs = p.iter().enumerate();
                p.len() >= 3
                    && p.len() % 2 == 1
                    && pairs.into_iter().all(|(i, t)| match i % 2 {
                        0 => t.kind == Kind::Word && t.text != "_",
                        _ => t.is("::"),
                    })
            })
        };
        let closed = bodies.into_iter().all(|b| b.is_some_and(paths));
        if closed { &mut out } else { &mut open }.push(name);
    }
    out.retain(|name| !open.contains(name));
    out
}

/// Each `macro_rules!`: its name, and where its rules are.
fn macro_rules<'a>(toks: &[Tok<'a>]) -> Vec<(&'a str, std::ops::Range<usize>)> {
    let at = |i: usize| {
        let [m, bang, name, open, ..] = toks.get(i..)? else { return None };
        (m.text == "macro_rules" && bang.is("!") && is_open(open))
            .then(|| (name.text, i + 4..after_group(toks, i + 3).saturating_sub(1)))
    };
    (0..toks.len()).filter_map(at).collect()
}

fn is_open(t: &Tok<'_>) -> bool {
    ["(", "[", "{"].iter().any(|p| t.is(p))
}

/// `toks` without the attributes at its start.
fn without_attributes<'t, 'a>(mut toks: &'t [Tok<'a>]) -> &'t [Tok<'a>] {
    while let [hash, open, ..] = toks
        && hash.is("#")
        && open.is("[")
    {
        toks = &toks[after_group(toks, 1)..];
    }
    toks
}

/// Reads one pattern, without its guard.
fn pattern<'a>(toks: &[Tok<'a>], line: usize, macros: &[&str]) -> Pat<'a> {
    let mut toks = without_attributes(toks);
    if toks.first().is_some_and(|t| t.is("|")) {
        toks = &toks[1..];
    }
    let line = toks.first().map_or(line, |t| t.line);
    let all = split_at(toks, "|");
    if all.len() > 1 {
        return Pat::Or(all.into_iter().map(|p| pattern(p, line, macros)).collect());
    }
    while let [first, rest @ ..] = toks
        && (first.is("&") || first.kind == Kind::Word && ["ref", "mut"].contains(&first.text))
    {
        toks = rest;
    }
    if let [r, hash, _, ..] = toks
        && r.text == "r"
        && hash.is("#")
    {
        toks = &toks[2..];
    }
    let unread = Pat::Unread(line);
    let Some((first, rest)) = toks.split_first() else { return unread };
    let whole_group = is_open(first) && after_group(toks, 0) == toks.len();
    if find_outside(toks, 0, |t| t.is("..") || t.is("..=")).is_some() {
        return Pat::Value;
    }
    match (first.kind, rest) {
        (Kind::Word, []) if ["true", "false"].contains(&first.text) => Pat::Value,
        (Kind::Word, []) if first.text.starts_with(char::is_uppercase) => {
            Pat::Named(Some(first.text), Vec::new())
        }
        (Kind::Word, []) => Pat::Any(first.line),
        (Kind::Word, [at, inner @ ..]) if at.is("@") => pattern(inner, line, macros),
        (Kind::Text | Kind::Other, []) => Pat::Value,
        // `b'a'`, `c"x"`, `-1`.
        (Kind::Word, [t]) if matches!(t.kind, Kind::Text | Kind::Other) => Pat::Value,
        (Kind::Punct, [t]) if first.is("-") && t.kind == Kind::Other => Pat::Value,
        (Kind::Punct, _) if whole_group && !first.is("{") => {
            let inner = &toks[1..toks.len() - 1];
            let parts = split_at(inner, ",");
            if first.is("(") && parts.len() == 1 {
                return if inner.is_empty() { Pat::Value } else { pattern(inner, line, macros) };
            }
            Pat::Named(None, by_place(&parts, line, macros))
        }
        (Kind::Word | Kind::Punct, _) => path_pattern(toks, line, macros).unwrap_or(unread),
        (Kind::Text | Kind::Other, _) => unread,
    }
}

fn by_place<'a>(parts: &[&[Tok<'a>]], line: usize, macros: &[&str]) -> Vec<(String, Pat<'a>)> {
    let parts = parts.iter().enumerate().filter(|(_, p)| !p.is_empty());
    parts.map(|(i, p)| (i.to_string(), pattern(p, line, macros))).collect()
}

/// `K::A`, `K::$x`, `<T as U>::A`, `Some(..)`, `S { a, b: _ }`, `kinds![..]`.
fn path_pattern<'a>(toks: &[Tok<'a>], line: usize, macros: &[&str]) -> Option<Pat<'a>> {
    let (mut i, mut name, mut scoped) = (0, None, false);
    loop {
        let t = toks.get(i)?;
        if t.is("<") {
            // Arguments, or the type of `<T as U>::A`.
            let mut depth = 0;
            loop {
                let t = toks.get(i)?;
                depth += i32::from(t.is("<")) - i32::from(t.is(">"));
                i += 1;
                if depth == 0 {
                    break;
                }
            }
        } else {
            i += usize::from(t.is("$"));
            let t = toks.get(i).filter(|t| t.kind == Kind::Word)?;
            // What a macro's parameter alone is, its call says.
            name = Some(t.text).filter(|_| i == 0 || scoped || !toks[i - 1].is("$"));
            i += 1;
        }
        if !toks.get(i).is_some_and(|t| t.is("::")) {
            break;
        }
        scoped = true;
        i += 1;
    }
    let rest = &toks[i..];
    let Some(open) = rest.first() else {
        return scoped.then(|| Pat::Named(name.or(Some("")), Vec::new()));
    };
    if open.is("!") {
        let call = rest.get(1).is_some_and(is_open) && after_group(rest, 1) == rest.len();
        let known = call && !scoped && macros.contains(&name?);
        return known.then(|| Pat::Named(name, Vec::new()));
    }
    if after_group(rest, 0) != rest.len() {
        return None;
    }
    let name = Some(name?);
    let parts = split_at(&rest[1..rest.len() - 1], ",");
    if open.is("(") {
        return Some(Pat::Named(name, by_place(&parts, line, macros)));
    }
    if !open.is("{") {
        return None;
    }
    let mut fields = Vec::new();
    for part in parts.into_iter().map(without_attributes).filter(|p| !p.is_empty()) {
        if part[0].is("..") {
            continue;
        }
        let (field, inner) = match part {
            [field, colon, inner @ ..] if colon.is(":") => (field, inner),
            _ => (part.last()?, part),
        };
        fields.push((field.text.to_owned(), pattern(inner, field.line, macros)));
    }
    Some(Pat::Named(name, fields))
}

/// The tokens up to the guard.
fn without_guard<'t, 'a>(toks: &'t [Tok<'a>]) -> &'t [Tok<'a>] {
    let guard = find_outside(toks, 0, |t| t.kind == Kind::Word && t.text == "if");
    &toks[..guard.unwrap_or(toks.len())]
}

/// The lines where the alternatives of the arms of one match are open, and
/// the text of the alternative.
fn open_arms(arms: &[&[Tok<'_>]], macros: &[&str]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut places = BTreeMap::new();
    let mut read = Vec::new();
    for arm in arms {
        let arm = without_attributes(arm);
        let line = arm.first().map_or(0, |t| t.line);
        let mut all = split_at(arm, "|");
        if all.len() > 1 && all[0].is_empty() {
            all.remove(0);
        }
        for one in all {
            let text: String = one.iter().map(|t| t.text).collect();
            let p = pattern(one, line, macros);
            p.places("", &mut places);
            read.push((text, p));
        }
    }
    for (text, p) in &read {
        let mut lines = Vec::new();
        p.unread(&mut lines);
        out.extend(lines.iter().map(|&l| (l, format!("a pattern the lint cannot read, `{text}`"))));
        let mut own = BTreeMap::new();
        p.places("", &mut own);
        let mut lines: Vec<usize> = p.takes_all().into_iter().collect();
        for (_, (_, any)) in own.into_iter().filter(|(at, _)| places[at].0) {
            lines.extend(any);
        }
        out.extend(lines.into_iter().map(|l| (l, format!("the arm `{text} =>`"))));
    }
    out
}

/// The open patterns of a file of the walker: the line, and what is there.
fn open_patterns(src: &str) -> Vec<(usize, String)> {
    let toks = tokens(src);
    let rules = macro_rules(&toks);
    let macros = pattern_macros(&toks);
    let mut out = Vec::new();
    // What a rule of a macro matches is no pattern.
    let mut skipped = vec![false; toks.len()];
    for (_, range) in &rules {
        let mut i = range.start;
        while i < range.end {
            let end = after_group(&toks, i);
            skipped[i..end].fill(true);
            i = find_outside(&toks[..range.end], end, |t| t.is(";")).map_or(range.end, |n| n + 1);
        }
    }
    for (i, t) in toks.iter().enumerate() {
        let of_rules = rules.iter().any(|(_, r)| r.start == i + 1);
        if is_open(t) && !of_rules && !skipped[i] {
            let inside = &toks[i + 1..after_group(&toks, i).saturating_sub(1).max(i + 1)];
            out.extend(open_arms(&arms(inside), &macros));
        }
        if t.kind == Kind::Word
            && ["matches", "assert_matches", "debug_assert_matches"].contains(&t.text)
            && toks.get(i + 1).is_some_and(|n| n.is("!"))
            && toks.get(i + 2).is_some_and(is_open)
        {
            open_matches(&toks[i + 3..after_group(&toks, i + 2) - 1], &macros, &mut out);
        }
        if t.is("..") && is_rest(&toks, i, rules.iter().any(|(_, r)| r.contains(&i))) {
            out.push((t.line, "`..` in a pattern".to_owned()));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The patterns before each `=>` of a group, without their guards. Empty
/// when it has none.
fn arms<'t, 'a>(toks: &'t [Tok<'a>]) -> Vec<&'t [Tok<'a>]> {
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(arrow) = find_outside(toks, i, |t| t.is("=>")) {
        out.push(without_guard(&toks[i..arrow]));
        let body = arrow + 1;
        i = if toks.get(body).is_some_and(|t| t.is("{")) {
            after_group(toks, body)
        } else {
            // `match y { .. }` and the like need no comma after them.
            let comma = find_outside(toks, body, |t| t.is(",")).unwrap_or(toks.len());
            let next = find_outside(toks, body, |t| t.is("=>")).filter(|&n| n < comma);
            next.map_or(comma, |next| {
                let mut at = body;
                while let Some(open) = find_outside(&toks[..next], at, |t| t.is("{")) {
                    at = after_group(toks, open);
                    if !["else", "|", "if", "=>"].contains(&toks[at].text) {
                        break;
                    }
                }
                at
            })
        };
        i += usize::from(toks.get(i).is_some_and(|t| t.is(",")));
    }
    out
}

/// The inside of a `matches!`: a value, a comma, the pattern.
fn open_matches(group: &[Tok<'_>], macros: &[&str], out: &mut Vec<(usize, String)>) {
    // A comma among the arguments of a type in the value begins a part too.
    for part in split_at(group, ",").into_iter().skip(1).filter(|p| !p.is_empty()) {
        let part = without_guard(part);
        let any = part.iter().find(|t| t.kind == Kind::Word && t.text.starts_with('_'));
        let mut lines: Vec<usize> = any.map(|t| t.line).into_iter().collect();
        if lines.is_empty() {
            lines.extend(open_arms(&[part], macros).into_iter().map(|(line, _)| line));
        }
        out.extend(lines.first().map(|&l| (l, "a wildcard in `matches!`".to_owned())));
    }
}

/// Whether the `..` at `i` can stand for the rest of a pattern. It does not
/// when it has an operand: a name, a literal or a bracket that closes before
/// it, a name, a literal or a bracket that opens after it.
///
/// No operand is a keyword, a parameter of a macro (it can hold any token),
/// the end of an attribute, and in a macro's rules a `)`, which can end a
/// repetition. `5.. =>` is a range that takes the rest.
fn is_rest(toks: &[Tok<'_>], i: usize, in_rules: bool) -> bool {
    const KEYWORDS: [&str; 14] = [
        "box", "break", "else", "for", "if", "in", "let", "match", "move", "mut", "ref", "return",
        "while", "yield",
    ];
    let name = |t: &Tok<'_>| t.kind == Kind::Word && !KEYWORDS.contains(&t.text);
    let literal = |t: &Tok<'_>| match t.kind {
        Kind::Text => true,
        // Not a lifetime.
        Kind::Other => !t.text.starts_with('\'') || t.text.len() > 2 && t.text.ends_with('\''),
        Kind::Word | Kind::Punct => false,
    };
    let after = toks.get(i + 1);
    if after.is_some_and(|t| t.is("=>") || t.is("|") || t.text == "if" && t.kind == Kind::Word) {
        return true;
    }
    let before = i.checked_sub(1).map(|p| &toks[p]);
    let parameter = i >= 2 && toks[i - 2].is("$");
    let operand_before = before.is_some_and(|t| {
        name(t) && !parameter
            || literal(t)
            || t.is(")") && !in_rules
            || t.is("]") && !ends_attribute(toks, i - 1)
    });
    let operand_after = after.is_some_and(|t| name(t) || literal(t) || is_open(t));
    !operand_before && !operand_after
}

/// Whether the `]` at `close` ends a `#[..]`.
fn ends_attribute(toks: &[Tok<'_>], close: usize) -> bool {
    let mut opens = (1..close).filter(|&i| toks[i].is("[") && toks[i - 1].is("#"));
    opens.any(|i| after_group(toks, i) == close + 1)
}

/// What the lint finds in one file of the walker: the line, and the text.
fn scan_walker(src: &str) -> Vec<(usize, String)> {
    let mut marked: BTreeMap<usize, (bool, bool)> = BTreeMap::new();
    for (i, l) in src.lines().enumerate() {
        if let Some((_, reason)) = l.split_once(MARKER) {
            marked.insert(i + 1, (!reason.trim().is_empty(), false));
        }
    }
    let mut out = Vec::new();
    for (line, what) in open_patterns(src) {
        if let Some((_, used)) = marked.get_mut(&line) {
            *used = true;
        } else {
            out.push((line, what));
        }
    }
    for (line, (reason, used)) in marked {
        if !reason {
            out.push((line, "a marker without a reason".to_owned()));
        }
        if !used {
            out.push((line, "a marker where no pattern is open".to_owned()));
        }
    }
    out
}

/// What is found outside the `listed` lines (`<file> <text of the line>`),
/// and the listed ones where nothing is found. One of the list stands for
/// one line of the file.
fn unlisted(
    files: &[(String, String)],
    listed: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut left: Vec<&String> = listed.keys().collect();
    let mut new = Vec::new();
    for (rel, src) in files {
        let mut by_line: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (line, what) in scan_walker(src) {
            by_line.entry(line).or_default().push(what);
        }
        for (line, what) in by_line {
            let text = src.lines().nth(line - 1).unwrap_or_default().trim();
            let place = format!("{rel} {text}");
            if let Some(n) = left.iter().position(|l| **l == place) {
                left.remove(n);
            } else {
                new.extend(what.iter().map(|w| format!("{rel}:{line}: {w}")));
            }
        }
    }
    (new, left.into_iter().cloned().collect())
}

/// The places of a file that look a name up or read one:
/// `<function> <what> <string literals>`.
fn derived_choices(src: &str) -> Vec<String> {
    let toks = tokens(src);
    let mut out = Vec::new();
    // The functions around the token: the name, the index of its end.
    let mut around: Vec<(&str, usize)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        around.retain(|&(_, end)| i < end);
        if t.kind != Kind::Word {
            continue;
        }
        let next = |n: usize, p: &str| toks.get(i + n).is_some_and(|t| t.is(p));
        let before = |n: usize| i.checked_sub(n).map_or("", |p| toks[p].text);
        if t.text == "fn"
            && let Some(name) = toks.get(i + 1).filter(|n| n.kind == Kind::Word)
            && let Some(body) = find_outside(&toks, i + 2, |t| t.is("{") || t.is(";"))
            && toks[body].is("{")
        {
            around.push((name.text, after_group(&toks, body)));
            continue;
        }
        if before(1) == "fn" {
            continue;
        }
        let call = next(1, "(");
        let read = ["as_ident", "as_operator"].contains(&t.text) && before(1) == ".";
        // Not the kind of a module unit, `is_named()`.
        let test = NAME_TESTS.contains(&t.text) && !next(2, ")");
        // `match names.view(n) { DeclNameView::Identifier(s) => .. }`.
        if before(1) == "::" && before(2) == "DeclNameView" {
            let function = around.last().map_or("-", |f| f.0);
            out.push(format!("{function} DeclNameView::{}", t.text));
        }
        if !call || !(read || test || LOOKUPS.contains(&t.text)) {
            continue;
        }
        let args = &toks[i + 2..after_group(&toks, i + 1) - 1];
        let mut what = vec![around.last().map_or("-", |f| f.0).to_owned(), t.text.to_owned()];
        what.extend(args.iter().filter(|t| t.kind == Kind::Text).map(|t| format!("{:?}", t.text)));
        // The literals it is compared with: in the calls on its result,
        // `.starts_with("x")` and `.is_some_and(|s| s == "x")`, or after it.
        let mut after = after_group(&toks, i + 1);
        while let [dot, method, open, ..] = &toks[after..]
            && dot.is(".")
            && open.is("(")
        {
            let end = after_group(&toks, after + 2);
            let texts =
                toks[after + 3..end].iter().filter(|t| t.kind == Kind::Text && !t.text.is_empty());
            if !["expect", "unwrap_or"].contains(&method.text) {
                what.extend(texts.map(|t| format!("{:?}", t.text)));
            }
            after = end;
        }
        if let [e, eq, lit, ..] = &toks[after..]
            && (e.is("=") || e.is("!"))
            && eq.is("=")
            && lit.kind == Kind::Text
        {
            what.push(format!("{:?}", lit.text));
        }
        out.push(what.join(" "));
    }
    out.sort();
    out.dedup();
    out
}

/// The pinned places: `<file> <function> <what> # <what covers it>`.
fn pinned(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for l in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (place, reason) = l.split_once(" # ").unwrap_or_else(|| panic!("no reason: `{l}`"));
        assert!(!reason.trim().is_empty(), "no reason: `{l}`");
        let old = out.insert(place.trim().to_owned(), reason.trim().to_owned());
        assert!(old.is_none(), "listed twice: `{l}`");
    }
    out
}

#[test]
fn the_walker_has_no_open_pattern() {
    let text = std::fs::read_to_string(crate::util::repo_root().join(OPEN_FILE))
        .expect("a readable pinned list");
    let (new, gone) = unlisted(&all_sources(WALKER_DIR), &pinned(&text));
    assert!(
        new.is_empty() && gone.is_empty(),
        "The outcome digest names every variant and field ({PAGE}, 5.2). Name what is meant, \
         or put `{MARKER} <reason>` on the line:\n{}\nno longer open, remove from {OPEN_FILE}:\n{}",
        new.join("\n"),
        gone.join("\n")
    );
}

#[test]
fn the_choices_by_name_are_pinned() {
    let text = std::fs::read_to_string(crate::util::repo_root().join(PINNED_FILE))
        .expect("a readable pinned list");
    let pinned = pinned(&text);
    let found: Vec<String> = CONSUMERS
        .iter()
        .flat_map(|dir| sources(dir))
        .flat_map(|(rel, src)| {
            derived_choices(&src).into_iter().map(move |c| format!("{rel} {c}")).collect::<Vec<_>>()
        })
        .collect();
    let new: Vec<&str> =
        found.iter().filter(|f| !pinned.contains_key(*f)).map(String::as_str).collect();
    let gone: Vec<&str> =
        pinned.keys().filter(|p| !found.contains(p)).map(String::as_str).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "A choice by a name is on no node, and the outcome digest cannot see it. Say in \
         {PINNED_FILE} what covers it; one that changes the output also needs a line in the \
         table of {PAGE}, 5.4.\nnew:\n{}\nno longer there:\n{}",
        new.join("\n"),
        gone.join("\n")
    );
}

#[test]
fn a_planted_open_pattern_is_found() {
    let fixture = r#"
fn closed(x: K, v: &mut Vec<u8>) -> bool {
    // _ => in a comment
    let _ = (&v[1..], &v[..n], v.drain(n..), 0..n, "_ => {}", '"');
    let D { a: _, b } = d;
    match x {
        K::A(_) | K::B { c: _ } => matches!(x, K::A | K::B),
        K::C if n => f(|_| 1),
        true => {}
        K::D => {
            match y { L::A => 1, L::B => 2 }
        }
        _ => todo(), // outcome: open ok: a number
    }
}
fn open(x: K) {
    let D { a, .. } = d;
    match x {
        K::A(..) => 1,
        K::C => match y {
            L::A => 1,
            other => 2,
        },
        K::B | _ if n => 3,
        (_, _) => 4,
        5.. => 5,
        _ => 6,
    }
    matches!(x, K::A(_));
    let [first, ..] = v; // outcome: open ok:
    f(); // outcome: open ok: nothing here
}
#[cfg(test)]
mod tests { fn f() { match x { _ => 1 } } }
"#;
    let expected = [
        (17, "`..` in a pattern"),
        (19, "`..` in a pattern"),
        (22, "the arm `other =>`"),
        (24, "the arm `_ =>`"),
        (25, "the arm `(_,_) =>`"),
        (26, "`..` in a pattern"),
        (27, "the arm `_ =>`"),
        (29, "a wildcard in `matches!`"),
        (30, "a marker without a reason"),
        (31, "a marker where no pattern is open"),
    ];
    let found = scan_walker(fixture);
    let found: Vec<(usize, &str)> = found.iter().map(|(l, w)| (*l, w.as_str())).collect();
    assert_eq!(found, expected);
}

/// `code` as it is, in a nested module, and in the rules of a macro.
fn in_every_place(code: &str) -> [String; 3] {
    [
        code.to_owned(),
        format!("mod a {{ mod b {{ {code} }} }}"),
        format!("macro_rules! m {{ ($x:expr, $t:ty) => {{ {code} }}; }}"),
    ]
}

/// Each rule of the lint has patterns that it refuses wherever they stand.
#[test]
fn every_open_pattern_is_found_in_every_place() {
    let arms = [
        "_ => 2",
        "_other => 2",
        "_ if n => 2",
        "other => 2",
        "r#other => 2",
        "\u{e9}l => 2",
        "ref other => 2",
        "ref mut other => 2",
        "&other => 2",
        "&&_ => 2",
        "(other) => 2",
        "other @ _ => 2",
        "other @ (K::B | _) => 2",
        "K::B | other => 2",
        "| other => 2",
        "K::B | _other if n => 2",
        "(K::B | other) => 2",
        "#[cfg(x)] other => 2",
        "K::B => if n { 1 } else { 2 } other => 3",
        "K::B => match y { L::A => 1 } _other => 3",
        "K::B => { 1 } other => 3",
        // A pattern that the reader does not know.
        "$p => 2",
        "K::B | rest!() => 2",
        "K::B(..) => 2",
        "K::B { a, .. } => 2",
        "K::B { #[cfg(x)] .. } => 2",
        "K::B { a, #[cfg(x)] .. } => 2",
        "K::B(a, ..) => 2",
        "[a, ..] => 2",
        "[.., a] => 2",
        "[a, b @ .., c] => 2",
        "[a, ref b @ ..] => 2",
        "5.. => 2",
        "5.. if n => 2",
        "K::B { $($f,)* .. } => 2",
        "K::B { $($f),+ .. } => 2",
        "K::B { $f .. } => 2",
    ];
    let matches = |body: &str| format!("fn f() {{ match x {{ K::A => 1, {body} }} }}");
    // The place that another arm names a variant at.
    let inner = [
        ("(K::A, L::A) => 1", "(K::B, _) => 2"),
        ("(K::A, L::A) => 1", "(K::B, other) => 2"),
        ("(K::A, L::A) => 1", "(_other, L::B) => 2"),
        ("&(K::A, L::A) => 1", "&(K::B, _) => 2"),
        ("(K::A, L::A) | (K::B, _) => 1", "(K::B, L::B) => 2"),
        ("(0, 1) => 1", "(a, b) => 2"),
        ("[K::A, L::A] => 1", "[K::B, _] => 2"),
        ("Some(K::A) => 1", "Some(other) | None => 2"),
        ("Some(K::A | _) => 1", "None => 2"),
        ("Some((K::A, n)) => 1", "Some((_, n)) => 2"),
        ("Some((K::A, n)) => 1", "Some(_) => 2"),
        ("S { kind: K::A, n } => 1", "S { kind: _, n } => 2"),
        ("S { kind: K::A, n } => 1", "S { kind, n } => 2"),
        ("S { kind: K::A, n } => 1", "S { ref kind, n } => 2"),
        ("S { kind: K::A, n } => 1", "a::S { n, kind: other } => 2"),
    ];
    let others = [
        "fn f() { matches!(x, K::A | _); }",
        "fn f() { matches![x, K::A | _]; }",
        "fn f() { matches!{x, K::A | _} }",
        "fn f() { matches![x, K::A | _other]; }",
        "fn f() { matches!{x, K::A | other} }",
        "fn f() { matches!(x, other if other.is_a()); }",
        "fn f() { matches!(x, K::A(_)); }",
        "fn f() { matches!(x, K::A(_n),); }",
        "fn f() { matches!(x, (K::A, L::A) | (K::B, l)); }",
        "fn f() { matches!(g::<A, B>(x), K::A | _); }",
        "fn f() { std::matches!(x, $p); }",
        "fn f() { assert_matches!(x, K::A | _); }",
        "fn f() { debug_assert_matches![x, K::A | _]; }",
        "fn f() { matches!(x, K::A(..)); }",
        "fn f() { match { x } { K::A => 1, other => 2 } }",
        "fn f() { arms! { x, K::A => 1, other => 2 } }",
        "fn f() { let S { a, .. } = x; }",
        "fn f() { let S { $($f,)* .. } = x; }",
        "fn f() { let Some(..) = x else { return }; }",
        "fn f(S { a, .. }: S) {}",
        "fn f() { g(|S { a, .. }| a); }",
        "fn f() { let [..] = x; }",
        // These are none, but look like one.
        "fn f() { g(&v[..]); }",
        "fn f() { v.drain(..); }",
    ];
    let all = arms.iter().map(|a| matches(a)).chain(others.map(str::to_owned));
    let inner = inner.iter().map(|(a, b)| format!("fn f() {{ match x {{ {a}, {b} }} }}"));
    for code in all.chain(inner) {
        for src in in_every_place(&code) {
            assert!(!scan_walker(&src).is_empty(), "{src}");
        }
    }
}

/// A macro that stands for a pattern is closed when it gives paths only.
#[test]
fn an_open_pattern_of_a_macro_is_found() {
    for rule in ["() => { _ }", "($a:ident) => { K::$a | _ }", "($a:pat) => { $a }", "() => { K }"]
    {
        let src = format!(
            "macro_rules! m {{ {rule}; }} fn f() {{ match x {{ K::A => 1, m!(B) => 2 }} }}"
        );
        assert_eq!(scan_walker(&src).len(), 1, "{src}");
    }
    let twice = "macro_rules! m { () => { K::B }; } macro_rules! m { () => { _ }; }\n\
                 fn f() { match x { K::A => 1, m!() => 2 } }";
    assert_eq!(scan_walker(twice).len(), 1);
    // Both parts of `$($p)|+`.
    assert_eq!(scan_walker("fn f() { match x { K::A => 1, $($p)|+ => 2 } }").len(), 2);
    // In rules, a `)` can end a repetition.
    let src = "macro_rules! m { () => { let S { $(a,) .. } = x; } }";
    assert_eq!(scan_walker(src).len(), 1);
}

#[test]
fn a_closed_pattern_is_not_found() {
    let arms = [
        "K::B => 2",
        "Self::B | K::C => 2",
        "K::B(_) | K::C(_, n) => 2",
        "K::B { a: _, b, ref c } => 2",
        "&K::B => 2",
        "n @ (K::B | K::C) => 2",
        "n @ K::B(_) => 2",
        "<T as U>::B => 2",
        "K::<T>::B(a) => 2",
        "Some(_) | None => 2",
        "Some(n) if n > 3 => 2",
        "(K::B, n) | (K::C, n) => 2",
        "K::B => S { a, ..b }",
        "K::B => S { a, ..S::default() }",
        "K::B => S { a, ..(b) }",
        "K::B => v[1..].len() + v[..n].len() + v[a..=b].len()",
        "K::B => v[f(x)..g(y)].len()",
        "K::B => (0..n).chain('a'..='z').chain(b'a'..c)",
        "K::B(5..=9) | K::B(-1) | K::B(\"x\") => 2",
        "K::B => if n { 1 } else { 2 } K::C => 3",
        "K::B => match y { L::A => 1 } K::C => 3",
        "K::B if match n { L::A => true } => S { a }.b(), K::C => 3",
        "K::B => matches!(x, K::A | K::B(L::A | L::B))",
        "K::B => matches![x, K::A(n) if n > 3]",
        "K::B => f(|_| 1, |(a, _)| a)",
        "K::$x => 2",
        "$k::B => 2",
    ];
    for arm in arms {
        for src in in_every_place(&format!("fn f() {{ match x {{ K::A => 1, {arm} }} }}")) {
            assert_eq!(scan_walker(&src), [], "{src}");
        }
    }
    let src = "macro_rules! kinds { ($a:ident $($b:ident)*) => { K::$a $(| K::$b)* }; }\n\
               fn f() { match x { kinds![A B] => 1, K::C => 2 } }";
    assert_eq!(scan_walker(src), []);
}

/// A line of the list stands for one place, and only while it is open.
#[test]
fn a_listed_open_pattern_is_for_one_line() {
    const DRAIN: &str = "    v.drain(..);\n";
    let listed = pinned("w.rs v.drain(..); # owed by its unit\n");
    let check = |src: String| {
        let (new, gone) = unlisted(&[("w.rs".to_owned(), src)], &listed);
        (new.join("; "), gone.join("; "))
    };
    let of = |new: &str, gone: &str| (new.to_owned(), gone.to_owned());
    assert_eq!(check(format!("fn f() {{\n{DRAIN}}}")), of("", ""));
    let twice = format!("fn f() {{\n{DRAIN}{DRAIN}}}");
    assert_eq!(check(twice), of("w.rs:3: `..` in a pattern", ""));
    let other = check("fn f() {\n    w.drain(..);\n}".to_owned());
    assert_eq!(other, of("w.rs:2: `..` in a pattern", "w.rs v.drain(..);"));
    assert_eq!(check("fn f() {}".to_owned()), of("", "w.rs v.drain(..);"));
}

/// A test module is left out, and nothing else is: not what follows it, not
/// what follows a `#[cfg(test)]` on something else.
#[test]
fn only_the_inside_of_a_test_module_is_left_out() {
    const OPEN: &str = "fn f(x: K) { match x { _ => 1 } }";
    const TESTS: &str = "#[cfg(test)]\nmod tests { fn t() { match x { _ => 1 } } }";
    let none = [
        TESTS.to_owned(),
        format!("{TESTS}\n#[cfg(test)] mod more {{ {OPEN} }}"),
        format!("mod inner {{ {TESTS} }}"),
        // A bracket in a literal or a comment is none.
        format!(
            "#[cfg(test)]\nmod t {{ const A: (&str, char) = (\"}}\", '}}'); /* }} */ {OPEN} }}"
        ),
    ];
    for src in none {
        assert_eq!(scan_walker(&src), [], "{src}");
    }
    let one = [
        format!("{TESTS}\n{OPEN}"),
        format!("mod inner {{ {TESTS}\n{OPEN} }}"),
        format!("mod inner {{ {OPEN} }}"),
        format!("#[cfg(test)]\nmod x;\n{OPEN}"),
        format!("#[cfg(test)]\n#[path = \"x.rs\"]\nmod x;\n{OPEN}"),
        format!("#[cfg(test)]\nuse a::b;\n{OPEN}\n{TESTS}"),
        format!("impl A {{\n#[cfg(test)]\npub fn len(&self) -> usize {{ 1 }}\n{OPEN} }}"),
        format!("#[cfg(feature = \"x\")]\nmod x {{ {OPEN} }}"),
        "macro_rules! m { ($x:expr) => { match $x { _ => 1 } } }".to_owned(),
        "arms! { x, _ => 1 }".to_owned(),
        // Not delimited exactly, so it is read.
        format!("#[cfg(test)]\n#[allow(dead_code)]\nmod x {{ {OPEN} }}"),
        format!("#[cfg(test)]\nmod x {{ ( }}\n{OPEN}"),
    ];
    for src in one {
        assert_eq!(scan_walker(&src).len(), 1, "{src}");
    }
    let named = "fn f(d: D) { is_named(d, \"main\"); }";
    let found = derived_choices(&format!("#[cfg(test)]\nmod x;\n{TESTS}\n{named}"));
    assert_eq!(found, ["f is_named \"main\""]);
}

#[test]
fn a_planted_choice_by_name_is_found() {
    let fixture = r#"
fn named(d: D) -> bool { d.name().as_ident().is_some_and(|s| s == n) }
fn local(d: D) { let n = d.name(); n.as_ident().map(|s| text(s)).expect("a name") == "x" }
fn viewed(n: N) -> bool {
    match view(n) { DeclNameView::Identifier(s) if as_str(s) == "x" => true, _ => false }
}
fn prefix(d: D) -> bool { decl_name(ast, d).starts_with("p_") || d.as_ident().is_some_and(|s| s == "q") }
fn outer(d: D) {
    // is_named(d, "comment")
    fn inner(d: D) { is_named(ast, d, "main"); u.kind.is_named(); }
    let x = ast.lookup_local(d, n);
    if decl_name(ast, d) == "vfork" {}
}
"#;
    let expected = [
        "inner is_named \"main\"",
        "local as_ident \"x\"",
        "named as_ident",
        "outer decl_name \"vfork\"",
        "outer lookup_local",
        "prefix as_ident \"q\"",
        "prefix decl_name \"p_\"",
        "viewed DeclNameView::Identifier",
    ];
    assert_eq!(derived_choices(fixture), expected);
}
