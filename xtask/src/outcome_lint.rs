//! The source lint of the outcome digest
//! (docs/design/wp-6891-outcome-digest.md, 5.2 and 5.4).
//!
//! 1. The walker (`crates/kiln_sema/src/outcome/`) names every variant and
//!    every field it meets, so that a new one does not compile until someone
//!    decides what it means for the digest. Forbidden there: a match arm
//!    that takes the rest (`_ =>`, or a new name for it, `other =>`), `..`
//!    in a pattern, and a `matches!` whose pattern has a wildcard. A line
//!    with the marker `// outcome: open ok: <reason>` may have them. Every
//!    token of every file is read, but for the inside of a `#[cfg(test)] mod`
//!    whose braces match.
//! 2. `xtask/outcome-derived-choices.txt` pins the places of code generation
//!    and of the evaluator that look a name up or read a declaration's name:
//!    what they choose by it is on no node, so the walker cannot see it.

#![cfg(test)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const WALKER_DIR: &str = "crates/kiln_sema/src/outcome";
const CONSUMERS: [&str; 2] = ["crates/kiln_codegen/src", "crates/kiln_oven/src"];
const PINNED_FILE: &str = "xtask/outcome-derived-choices.txt";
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
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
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

/// Whether the pattern takes every value: `_`, `(_, _)`, `name`,
/// `name @ _`.
fn takes_the_rest(pattern: &[Tok<'_>]) -> bool {
    let words: Vec<&str> = pattern
        .iter()
        .filter(|t| t.kind == Kind::Word && !["ref", "mut"].contains(&t.text))
        .map(|t| t.text)
        .collect();
    let lower = |w: &str| w.starts_with(|c: char| c.is_ascii_lowercase());
    let plain = pattern
        .iter()
        .all(|t| t.kind == Kind::Word || ["(", ")", ",", "@"].iter().any(|p| t.is(p)));
    plain
        && match words[..] {
            [] => false,
            [w] if w != "_" => lower(w) && !["true", "false"].contains(&w) && !pattern[0].is("("),
            [name, "_"] if pattern.iter().any(|t| t.is("@")) => lower(name),
            _ => words.iter().all(|w| *w == "_"),
        }
}

/// The open patterns of a file of the walker: the line, and what is there.
fn open_patterns(src: &str) -> Vec<(usize, String)> {
    let toks = tokens(src);
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.kind == Kind::Word && t.text == "match" {
            arms(&toks, i, &mut out);
        }
        if t.kind == Kind::Word
            && t.text == "matches"
            && toks.get(i + 1).is_some_and(|n| n.is("!"))
            && toks.get(i + 2).is_some_and(|n| n.is("("))
        {
            let group = &toks[i + 3..after_group(&toks, i + 2) - 1];
            let pattern = find_outside(group, 0, |t| t.is(",")).map_or(group.len(), |n| n + 1);
            let end = find_outside(group, pattern, |t| t.text == "if").unwrap_or(group.len());
            if let Some(w) = group[pattern..end].iter().find(|t| t.text == "_") {
                out.push((w.line, "a wildcard in `matches!`".to_owned()));
            }
        }
        // Also where no `match` is written: the arguments of a macro.
        if t.text == "_" && toks.get(i + 1).is_some_and(|n| n.is("=>")) {
            out.push((t.line, "the arm `_ =>`".to_owned()));
        }
        if t.is("..") && is_rest(&toks, i) {
            out.push((t.line, "`..` in a pattern".to_owned()));
        }
    }
    out.sort();
    out.dedup();
    out
}

fn arms(toks: &[Tok<'_>], at: usize, out: &mut Vec<(usize, String)>) {
    let Some(open) = find_outside(toks, at + 1, |t| t.is("{")) else { return };
    let end = after_group(toks, open).saturating_sub(1);
    let toks = &toks[..end];
    let mut i = open + 1;
    while let Some(arrow) = find_outside(toks, i, |t| t.is("=>")) {
        let guard = find_outside(toks, i, |t| t.kind == Kind::Word && t.text == "if");
        let pattern = &toks[i..guard.filter(|&g| g < arrow).unwrap_or(arrow)];
        let mut from = 0;
        while from < pattern.len() {
            let to = find_outside(pattern, from, |t| t.is("|")).unwrap_or(pattern.len());
            if takes_the_rest(&pattern[from..to]) {
                let text: Vec<&str> = pattern[from..to].iter().map(|t| t.text).collect();
                out.push((pattern[from].line, format!("the arm `{} =>`", text.concat())));
            }
            from = to + 1;
        }
        i = if toks.get(arrow + 1).is_some_and(|t| t.is("{")) {
            after_group(toks, arrow + 1)
        } else {
            find_outside(toks, arrow + 1, |t| t.is(",")).unwrap_or(end)
        };
        i += usize::from(toks.get(i).is_some_and(|t| t.is(",")));
    }
}

/// Whether the `..` at `i` stands for the rest of a pattern, and is not a
/// range: `{ a, .. }`, `Some(..)`, `[a, ..]`, `5.. =>`; not `x[..]`,
/// `v.drain(..)`, `a..b`.
fn is_rest(toks: &[Tok<'_>], i: usize) -> bool {
    let (Some(before), Some(after)) = (i.checked_sub(1).map(|p| toks[p]), toks.get(i + 1)) else {
        return false;
    };
    if after.is("=>") {
        return true;
    }
    if !["}", ")", "]", ","].iter().any(|p| after.is(p)) {
        return false;
    }
    let value = |n: usize| {
        i.checked_sub(n).is_some_and(|p| {
            toks[p].kind == Kind::Word && toks[p].text != "let"
                || toks[p].is(")")
                || toks[p].is("]")
        })
    };
    if before.is("[") {
        !value(2)
    } else if before.is("(") {
        !(value(2) && i >= 3 && toks[i - 3].is("."))
    } else {
        before.is("{") || before.is(",") || before.is("@")
    }
}

/// What the lint finds in one file of the walker.
fn scan_walker(rel: &str, src: &str) -> Vec<String> {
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
            out.push(format!("{rel}:{line}: {what}"));
        }
    }
    for (line, (reason, used)) in marked {
        if !reason {
            out.push(format!("{rel}:{line}: a marker without a reason"));
        }
        if !used {
            out.push(format!("{rel}:{line}: a marker where no pattern is open"));
        }
    }
    out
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
    let found: Vec<String> =
        all_sources(WALKER_DIR).iter().flat_map(|(rel, src)| scan_walker(rel, src)).collect();
    assert!(
        found.is_empty(),
        "The outcome digest names every variant and field ({PAGE}, 5.2). Name what is meant, \
         or put `{MARKER} <reason>` on the line:\n{}",
        found.join("\n")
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
    let _ = (&v[1..], &v[..], v.drain(..), 0..n, "_ => {}", '"');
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
    let found = scan_walker("w.rs", fixture);
    let expected = [
        "w.rs:17: `..` in a pattern",
        "w.rs:19: `..` in a pattern",
        "w.rs:22: the arm `other =>`",
        "w.rs:24: the arm `_ =>`",
        "w.rs:25: the arm `(_,_) =>`",
        "w.rs:26: `..` in a pattern",
        "w.rs:27: the arm `_ =>`",
        "w.rs:29: a wildcard in `matches!`",
        "w.rs:30: a marker without a reason",
        "w.rs:31: a marker where no pattern is open",
    ];
    assert_eq!(found, expected);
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
        assert_eq!(scan_walker("w.rs", &src), [""; 0], "{src}");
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
        format!("macro_rules! m {{ ($x:expr) => {{ match $x {{ _ => 1 }} }} }}"),
        "arms! { x, _ => 1 }".to_owned(),
        // Not delimited exactly, so it is read.
        format!("#[cfg(test)]\n#[allow(dead_code)]\nmod x {{ {OPEN} }}"),
        format!("#[cfg(test)]\nmod x {{ ( }}\n{OPEN}"),
    ];
    for src in one {
        assert_eq!(scan_walker("w.rs", &src).len(), 1, "{src}");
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
