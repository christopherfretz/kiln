//! LLVM IR text as a set of top-level items, for the differential test of
//! the outcome digest (docs/design/wp-6891-outcome-digest.md, 5.5).
//!
//! Two units with the same entities in another order number their string
//! literals, attribute groups, metadata and unnamed types differently. An
//! item is therefore written with every number replaced by a hash of what
//! it stands for, and two units are compared as sets of such texts.
//!
//! This file is also a module of `crates/kiln_driver/tests/outcome_pairs.rs`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

/// How the symbol and type names of the two texts are compared.
#[derive(Clone, Debug)]
pub enum Names {
    /// As they are.
    Same,
    /// By the identifiers in them, without these: the components of the
    /// namespace paths that a map changes. A move changes which parts of a
    /// mangled name are substitutions, so that no byte substitution gives
    /// the new name. Two overloads can then have one name; their items are
    /// still both compared.
    Without(Vec<String>),
}

/// One top-level item.
#[derive(Clone, Debug)]
pub struct Item {
    /// The symbol, type or comdat with its sigil, else the item's first
    /// word.
    pub name: String,
    /// The name as it is compared.
    pub compared_name: String,
    /// The item as it is compared.
    pub compared: String,
    /// The item as it is in the text.
    pub text: String,
    /// The symbols it names, also through what has a number for a name.
    pub symbols: BTreeSet<String>,
    /// It has no name of its own, and is part of what refers to it.
    pub unnamed: bool,
    /// The unit holds it only when something in it needs it.
    pub discardable: bool,
}

/// The first item that one text has and the other lacks.
#[derive(Clone, Debug)]
pub struct Difference {
    pub name: String,
    pub before: Option<Item>,
    pub after: Option<Item>,
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Some(before), Some(after)) = (&self.before, &self.after) else {
            let side = if self.before.is_some() { "before" } else { "after" };
            let item = self.before.as_ref().or(self.after.as_ref());
            let why = if item.is_some_and(|i| i.discardable) { ", held for its use" } else { "" };
            return write!(f, "{} only {side} the edit{why}", self.name);
        };
        write!(f, "{}: ", self.name)?;
        // The lines of an item stay lines in what is compared.
        let (mut left, mut right) = (before.compared.lines(), after.compared.lines());
        let same = std::iter::from_fn(|| match (left.next(), right.next()) {
            (Some(l), Some(r)) if l == r => Some(()),
            _ => None,
        });
        let at = same.count();
        let line = |i: &Item| i.text.lines().nth(at).unwrap_or("(end)").trim().to_owned();
        let (was, is) = (line(before), line(after));
        if was == is {
            write!(f, "what `{was}` refers to differs")?;
            let differ: Vec<&str> =
                before.symbols.symmetric_difference(&after.symbols).map(String::as_str).collect();
            if differ.is_empty() { Ok(()) } else { write!(f, ": {}", differ.join(" ")) }
        } else {
            write!(f, "`{was}` became `{is}`")
        }
    }
}

/// The items of `after` that `before` lacks and the other way round, the
/// first of them by name.
pub fn difference(before: &[Item], after: &[Item]) -> Option<Difference> {
    let mut count: BTreeMap<&str, i64> = BTreeMap::new();
    for i in before {
        *count.entry(&i.compared).or_default() += 1;
    }
    for i in after {
        *count.entry(&i.compared).or_default() -= 1;
    }
    let only = |items: &'_ [Item], sign: i64| -> Vec<Item> {
        let mut v: Vec<_> =
            items.iter().filter(|i| count[i.compared.as_str()] * sign > 0).cloned().collect();
        // What has a name says more than what has none.
        v.sort_by(|a, b| (a.unnamed, &a.compared_name).cmp(&(b.unnamed, &b.compared_name)));
        v
    };
    let (left, right) = (only(before, 1), only(after, -1));
    let both = left.iter().find_map(|b| {
        let a = right.iter().find(|a| a.compared_name == b.compared_name)?;
        Some((Some(b), Some(a)))
    });
    let (b, a) = both.unwrap_or((left.first(), if left.is_empty() { right.first() } else { None }));
    let name = b.or(a)?.name.clone();
    Some(Difference { name, before: b.cloned(), after: a.cloned() })
}

/// `ir` with the identifier `from` replaced by `to`, of the same length,
/// where it is a component of a mangled name or of a type's name.
pub fn renamed(ir: &str, from: &str, to: &str) -> String {
    assert_eq!(from.len(), to.len());
    let bytes = ir.as_bytes();
    let length = from.len().to_string();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::with_capacity(ir.len());
    let mut done = 0;
    for (at, _) in ir.match_indices(from) {
        let end = at + from.len();
        let mangled = ir[..at].ends_with(&length) && {
            let start = at - length.len();
            !ir[..start].ends_with(|c: char| c.is_ascii_digit()) || ends_identifier(&ir[..start])
        };
        let qualified =
            ir[end..].starts_with("::") && !at.checked_sub(1).is_some_and(|p| word(bytes[p]));
        if at >= done && (mangled || qualified) {
            out.push_str(&ir[done..at]);
            out.push_str(to);
            done = end;
        }
    }
    out.push_str(&ir[done..]);
    out
}

/// Whether an identifier of a mangled name, its length and itself, ends
/// the text: `2v1` in `_ZN2v11wE` before the `1w`.
fn ends_identifier(s: &str) -> bool {
    (1..s.len()).any(|n| {
        let Some((before, id)) = s.split_at_checked(s.len() - n) else { return false };
        !id.starts_with(|c: char| c.is_ascii_digit()) && before.ends_with(&n.to_string())
    })
}

/// The function attributes that differ, when nothing else does: the same
/// texts without the attribute groups have the same items.
pub fn only_attributes(before: &str, after: &str, names: &Names) -> Option<BTreeSet<String>> {
    let ((x, b), (y, a)) = (attributes_apart(before), attributes_apart(after));
    if difference(&items(&x, names), &items(&y, names)).is_some() {
        return None;
    }
    let raw = (split(&x), split(&y));
    let modules = (Module::new(&raw.0, names), Module::new(&raw.1, names));
    // Every place of every item: its compared name, the line in the item.
    let places = |raw: &[Raw], m: &Module<'_>, of: &[(String, usize, BTreeSet<String>)]| {
        let compared: HashMap<&str, String> =
            raw.iter().map(|r| (r.name.as_str(), m.name_of(r))).collect();
        let mut out: BTreeMap<(String, usize), BTreeSet<String>> = BTreeMap::new();
        for (item, line, set) in of {
            let name = compared.get(item.as_str()).cloned().unwrap_or_default();
            out.entry((name, *line)).or_default().extend(set.iter().cloned());
        }
        out
    };
    let (b, a) = (places(&raw.0, &modules.0, &b), places(&raw.1, &modules.1, &a));
    let none = BTreeSet::new();
    let mut out = BTreeSet::new();
    for k in b.keys().chain(a.keys()) {
        let (b, a) = (b.get(k).unwrap_or(&none), a.get(k).unwrap_or(&none));
        out.extend(b.symmetric_difference(a).cloned());
    }
    Some(out)
}

/// The text without its attribute groups, and the attributes of each
/// reference to one: the function, the line in it, the attributes.
fn attributes_apart(ir: &str) -> (String, Vec<(String, usize, BTreeSet<String>)>) {
    let mut groups: HashMap<&str, BTreeSet<String>> = HashMap::new();
    for l in ir.lines() {
        if let Some((n, rest)) = l.strip_prefix("attributes #").and_then(|r| r.split_once(" = {")) {
            groups.insert(n, words(rest.trim_end().trim_end_matches('}')));
        }
    }
    let (mut text, mut places) = (String::with_capacity(ir.len()), Vec::new());
    for r in split(ir) {
        if r.sigil == '#' {
            continue;
        }
        for (line, l) in r.text.lines().enumerate() {
            for t in tokens(l) {
                match t {
                    Token::Name('#', n) if groups.contains_key(n.as_str()) => {
                        places.push((r.name.clone(), line, groups[n.as_str()].clone()));
                        text.truncate(text.trim_end_matches(' ').len());
                    }
                    Token::Name(s, n) if s == '#' || s == '!' => {
                        text.push(s);
                        text.push_str(&n);
                    }
                    Token::Name(s, n) => {
                        let _ = write!(text, "{s}\"{n}\"");
                    }
                    Token::Text(t) => text.push_str(t),
                }
            }
            text.push('\n');
        }
    }
    (text, places)
}

/// The attributes of a group: words, `"key"="value"`, `memory(...)`.
fn words(text: &str) -> BTreeSet<String> {
    let (mut out, mut word) = (BTreeSet::new(), String::new());
    let (mut quoted, mut depth) = (false, 0);
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            _ => {}
        }
        if c == ' ' && !quoted && depth == 0 {
            out.insert(std::mem::take(&mut word));
        } else {
            word.push(c);
        }
    }
    out.insert(word);
    out.remove("");
    out
}

/// The top-level items of the text `ir`.
pub fn items(ir: &str, names: &Names) -> Vec<Item> {
    let raw = split(ir);
    let module = Module::new(&raw, names);
    let mut out = Vec::new();
    for r in &raw {
        // Attribute groups and numbered metadata are parts of what refers
        // to them.
        if matches!(r.sigil, '#' | '!') && r.name[1..].bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let unnamed = module.is_unnamed(r);
        let mut symbols = BTreeSet::new();
        module.symbols(r, &mut symbols);
        out.push(Item {
            name: r.name.clone(),
            compared_name: module.name_of(r),
            compared: module.written(r),
            text: r.text.clone(),
            symbols,
            unnamed,
            discardable: r.local || r.text.starts_with("define linkonce"),
        });
    }
    out
}

/// One item of the text. The name has its sigil and no quotes.
#[derive(Debug)]
struct Raw {
    name: String,
    sigil: char,
    text: String,
    /// `private` or `internal`.
    local: bool,
    private: bool,
}

fn split(ir: &str) -> Vec<Raw> {
    let mut out = Vec::new();
    let mut lines = ir.lines();
    while let Some(line) = lines.next() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with(';') || line.starts_with("source_filename") {
            continue;
        }
        let mut text = without_comment(line).to_owned();
        let function = line.starts_with("define ") || line.starts_with("declare ");
        if line.starts_with("define ") {
            for l in lines.by_ref() {
                let l = without_comment(l);
                if !l.is_empty() {
                    text.push('\n');
                    text.push_str(l);
                }
                if l == "}" {
                    break;
                }
            }
        }
        let head = text.lines().next().unwrap_or_default();
        let first = tokens(head).into_iter().find_map(|t| match t {
            Token::Name(s, n) if !function || s == '@' => Some((s, n)),
            Token::Name(..) | Token::Text(_) => None,
        });
        let named = first.filter(|_| {
            function || line.starts_with(['@', '%', '$', '!']) || line.starts_with("attributes #")
        });
        let linkage = match line.split_once(" = ") {
            Some((_, rest)) if !function => rest,
            Some(_) | None => line.strip_prefix("define ").unwrap_or_default(),
        };
        let private = linkage.starts_with("private ");
        let (sigil, name) = named.map_or_else(
            || (' ', line.split([' ', '=']).next().unwrap_or_default().to_owned()),
            |(s, n)| (s, format!("{s}{n}")),
        );
        out.push(Raw {
            name,
            sigil,
            text,
            local: private || linkage.starts_with("internal "),
            private,
        });
    }
    out
}

/// The line without the comment at its end.
fn without_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b';' if !quoted => return line[..i].trim_end(),
            _ => {}
        }
    }
    line.trim_end()
}

#[derive(Debug)]
enum Token<'a> {
    /// A name after its sigil `@`, `%`, `$`, `#` or `!`.
    Name(char, String),
    Text(&'a str),
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut start) = (0, 0);
    let is_name = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'$' | b'.' | b'_');
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                i += 1;
            }
            c @ (b'@' | b'%' | b'$' | b'#' | b'!') => {
                let numbered = matches!(c, b'#' | b'!');
                let quoted = !numbered && b.get(i + 1) == Some(&b'"');
                let from = i + 1 + usize::from(quoted);
                let mut end = from;
                while end < b.len()
                    && if quoted { b[end] != b'"' } else { is_name(b[end]) || b[end] == b'\\' }
                {
                    end += 1;
                }
                if end == from {
                    i += 1;
                    continue;
                }
                if start < i {
                    out.push(Token::Text(&text[start..i]));
                }
                out.push(Token::Name(char::from(c), text[from..end].to_owned()));
                i = end + usize::from(quoted);
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < b.len() {
        out.push(Token::Text(&text[start..]));
    }
    out
}

/// The name without the numbers the compiler counted: `x.12` as `x`, the
/// closure `$_1` in a mangled name as `$_`, and the global `@12` as `@`.
/// And whether it had one.
fn base(name: &str) -> (String, bool) {
    if let Some(n) = name.strip_prefix('@')
        && !n.is_empty()
        && n.bytes().all(|c| c.is_ascii_digit())
    {
        return ("@".to_owned(), true);
    }
    let (stem, mut numbered) = match name.rsplit_once('.') {
        Some((b, n)) if !b.is_empty() && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => {
            (b, true)
        }
        Some(_) | None => (name, false),
    };
    let mut parts = stem.split("$_");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        let rest = p.trim_start_matches(|c: char| c.is_ascii_digit());
        numbered |= rest.len() < p.len();
        out.push_str("$_");
        out.push_str(rest);
    }
    (out, numbered)
}

/// Whether the order of the elements of the array `name` says nothing:
/// that of the declarations in the unit, which no one can observe.
fn is_unordered(name: &str) -> bool {
    ["@llvm.used", "@llvm.compiler.used", "@llvm.global.annotations"].contains(&name)
}

/// `text`, an array's definition, with its elements sorted.
fn sorted_elements(text: &str) -> String {
    // After the array's type.
    let Some(open) = text.find("] [").map(|n| n + 3) else { return text.to_owned() };
    let Some(close) = text.rfind(']').filter(|&c| c > open) else { return text.to_owned() };
    let (mut elements, mut depth) = (vec![String::new()], 0);
    for c in text[open..close].chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            elements.push(String::new());
        } else {
            elements.last_mut().expect("one").push(c);
        }
    }
    let mut elements: Vec<&str> = elements.iter().map(|e| e.trim()).collect();
    elements.sort_unstable();
    format!("{}{}{}", &text[..open], elements.join(", "), &text[close..])
}

struct Module<'a> {
    names: &'a Names,
    by_name: HashMap<&'a str, &'a Raw>,
    /// The names, without number, that also occur with one. Of the types:
    /// that several have. A type alone in the text can have a number too,
    /// when the one that has the name without it is not printed.
    repeated: BTreeSet<String>,
    hashes: RefCell<HashMap<&'a str, u64>>,
    open: RefCell<Vec<&'a str>>,
}

impl<'a> Module<'a> {
    fn new(raw: &'a [Raw], names: &'a Names) -> Self {
        let by_name = raw.iter().filter(|r| r.sigil != ' ').map(|r| (r.name.as_str(), r)).collect();
        let mut types = BTreeSet::new();
        let shared: Vec<String> = raw
            .iter()
            .filter(|r| r.sigil == '%')
            .map(|r| base(&r.name).0)
            .filter(|b| !types.insert(b.clone()))
            .collect();
        let repeated = raw
            .iter()
            .filter(|r| r.local)
            .filter_map(|r| {
                let (b, numbered) = base(&r.name);
                numbered.then_some(b)
            })
            .chain(shared)
            .collect();
        Self {
            names,
            by_name,
            repeated,
            hashes: RefCell::new(HashMap::new()),
            open: RefCell::new(Vec::new()),
        }
    }

    /// Whether the name of `r` was made by counting, so that it is its
    /// content that identifies it.
    fn is_unnamed(&self, r: &Raw) -> bool {
        match r.sigil {
            '@' => {
                r.private
                    || r.local
                        && (self.repeated.contains(&base(&r.name).0)
                            || r.name.starts_with("@__cxx_global_"))
            }
            '%' => self.repeated.contains(&base(&r.name).0),
            '#' | '!' => r.name[1..].bytes().all(|b| b.is_ascii_digit()),
            _ => false,
        }
    }

    fn plain(&self, name: &str) -> String {
        match self.names {
            Names::Same => name.to_owned(),
            Names::Without(words) => identifiers(name, words),
        }
    }

    /// The name of `r` as it is compared, without what tells two of the
    /// same name apart.
    fn name_of(&self, r: &Raw) -> String {
        if self.is_unnamed(r) && matches!(r.sigil, '#' | '!') {
            r.sigil.to_string()
        } else if r.sigil == '%' || self.is_unnamed(r) {
            self.plain(&base(&r.name).0)
        } else {
            self.plain(&r.name)
        }
    }

    fn hash(&self, r: &'a Raw) -> String {
        if let Some(h) = self.hashes.borrow().get(r.name.as_str()) {
            return format!("{h:016x}");
        }
        if let Some(depth) = self.open.borrow().iter().rev().position(|n| *n == r.name) {
            return format!("up{depth}");
        }
        self.open.borrow_mut().push(&r.name);
        let text = self.written(r);
        self.open.borrow_mut().pop();
        let h = fnv(text.as_bytes());
        // Inside a cycle the text depends on where it was entered.
        if self.open.borrow().is_empty() || !text.contains("<up") {
            self.hashes.borrow_mut().insert(&r.name, h);
        }
        format!("{h:016x}")
    }

    /// The text of `r` as it is compared.
    fn written(&self, r: &'a Raw) -> String {
        let mut out = String::with_capacity(r.text.len());
        let own = r.name.get(1..).unwrap_or_default();
        let type_name = r.name.starts_with("@_ZTS") && matches!(self.names, Names::Without(_));
        for t in tokens(&r.text) {
            match t {
                Token::Text(t) if type_name => out.push_str(&self.type_name(t)),
                Token::Text(t) => out.push_str(t),
                Token::Name(s, n) => {
                    let full = format!("{s}{n}");
                    let Some(&def) = self.by_name.get(full.as_str()) else {
                        // A local value, or a symbol of the back end's.
                        if s == '%' {
                            out.push_str(&full);
                        } else {
                            out.push_str(&self.plain(&full));
                        }
                        continue;
                    };
                    out.push_str(&self.name_of(def));
                    if self.is_unnamed(def) && !(s == r.sigil && n == own) {
                        out.push('<');
                        out.push_str(&self.hash(def));
                        out.push('>');
                    }
                }
            }
        }
        if is_unordered(&r.name) { sorted_elements(&out) } else { out }
    }

    /// The string of a type's name, `[7 x i8] c"N1a1XE\00"`.
    fn type_name(&self, text: &str) -> String {
        let Some((head, rest)) = text.split_once(" c\"") else { return text.to_owned() };
        let Some((name, tail)) = rest.split_once('"') else { return text.to_owned() };
        let head = head.rsplit_once('[').map_or(head, |(h, _)| h);
        format!("{head}{}{tail}", self.plain(&format!("_Z{name}")))
    }

    fn symbols(&self, r: &'a Raw, into: &mut BTreeSet<String>) {
        for t in tokens(&r.text) {
            if let Token::Name('@', n) = t
                && into.insert(n.clone())
                && let Some(&def) = self.by_name.get(format!("@{n}").as_str())
                && self.is_unnamed(def)
            {
                self.symbols(def, into);
            }
        }
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// `name` by its identifiers, without `words`: a mangled part from its
/// `_Z` on, else the components of a qualified name.
fn identifiers(name: &str, words: &[String]) -> String {
    if let Some(at) = name.find("_Z") {
        return format!("{}{}", &name[..at], mangled(&name.as_bytes()[at + 2..], words));
    }
    let (kind, rest) = match name.split_once('.') {
        Some((k, r)) if name.starts_with('%') => (k, r),
        Some(_) | None => name.split_at(1),
    };
    let kept: Vec<&str> = rest.split("::").filter(|c| !words.iter().any(|w| w == c)).collect();
    format!("{kind}<{}>", kept.join("><"))
}

/// The identifiers and the codes of an Itanium name. What says only how a
/// scope is written (`N`, `E`, the `L` of an internal name, a substitution
/// that is a scope) is left out.
fn mangled(s: &[u8], words: &[String]) -> String {
    let mut out = String::new();
    let (mut i, mut scope) = (0, false);
    // What the next `E` ends.
    let mut open: Vec<u8> = Vec::new();
    while i < s.len() {
        let c = s[i];
        let in_scope = std::mem::take(&mut scope);
        match c {
            b'0'..=b'9' => {
                let end = i + s[i..].iter().take_while(|b| b.is_ascii_digit()).count();
                let digits = std::str::from_utf8(&s[i..end]).unwrap_or_default();
                let n = digits.parse::<usize>().unwrap_or(0);
                let id = s.get(end..end.saturating_add(n)).unwrap_or_default();
                let value = open.last() == Some(&b'L') && s[i - 1] != b'L';
                // The bound of an array or a vector, the number of a
                // parameter or an unnamed type.
                let number = s.get(end) == Some(&b'_')
                    && i > 0
                    && matches!(s[i - 1], b'A' | b'v' | b'T' | b't' | b'p');
                if value || number || n == 0 || id.first().is_none_or(|b| !is_letter(*b)) {
                    out.push_str(digits);
                    i = end;
                    continue;
                }
                let id = String::from_utf8_lossy(id);
                if !words.iter().any(|w| *w == id) {
                    out.push('<');
                    out.push_str(&id);
                    out.push('>');
                }
                i = end + n;
            }
            b'N' => {
                scope = true;
                open.push(c);
                i += 1;
            }
            b'K' | b'V' | b'r' if in_scope => {
                scope = true;
                out.push(char::from(c));
                i += 1;
            }
            b'E' => {
                open.pop();
                i += 1;
            }
            // A constructor or a destructor.
            b'C' | b'D' if s.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                out.push(char::from(c));
                out.push(char::from(s[i + 1]));
                i += 2;
            }
            b'C' if s.get(i + 1) == Some(&b'I') && s.get(i + 2).is_some_and(u8::is_ascii_digit) => {
                out.push_str("CI");
                out.push(char::from(s[i + 2]));
                i += 3;
            }
            // An internal name, but among template arguments a literal.
            b'L' if s.get(i + 1).is_some_and(u8::is_ascii_digit)
                && !matches!(open.last(), Some(b'I' | b'J' | b'X')) =>
            {
                i += 1;
            }
            b'L' if s.get(i + 1).is_some_and(u8::is_ascii_lowercase) => {
                // The value of a fundamental type, to its `E`.
                let end = s[i..].iter().position(|&b| b == b'E').map_or(s.len(), |n| i + n);
                out.push_str(&String::from_utf8_lossy(&s[i..end]));
                i = end + 1;
            }
            b'L' | b'I' | b'J' | b'X' | b'Z' | b'F' => {
                open.push(c);
                out.push(char::from(c));
                i += 1;
            }
            b'U' | b'D' if matches!(s.get(i + 1), Some(b'l' | b't' | b'T')) => {
                // A closure's parameters, or `decltype`. An unnamed type's
                // number has no end.
                if s[i..].starts_with(b"Ut") {
                    out.push_str("Ut");
                } else {
                    open.push(c);
                    out.push(char::from(c));
                    out.push(char::from(s[i + 1]));
                }
                i += 2;
            }
            b'S' => {
                let n = s[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
                    .count();
                if s.get(i + 1 + n) == Some(&b'_') {
                    if !in_scope {
                        out.push('S');
                    }
                    i += n + 2;
                } else {
                    out.push('S');
                    i += 1;
                }
            }
            _ => {
                out.push(char::from(c));
                i += 1;
            }
        }
    }
    out
}

const fn is_letter(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differ(before: &str, after: &str, names: &Names) -> Option<String> {
        difference(&items(before, names), &items(after, names)).map(|d| d.to_string())
    }

    const TWO: &str = "\
@.str = private constant [2 x i8] c\"a\\00\"
@.str.1 = private constant [2 x i8] c\"b\\00\"

define ptr @_Z1fv() #0 {
  ret ptr @.str
}

; a comment
define ptr @_Z1gv() #1 {
  ret ptr @.str.1 ; here
}

attributes #0 = { nounwind }
attributes #1 = { noinline }
";

    #[test]
    fn the_numbers_of_what_has_no_name_do_not_count() {
        let swapped = "\
@.str = private constant [2 x i8] c\"b\\00\"
@.str.1 = private constant [2 x i8] c\"a\\00\"
define ptr @_Z1gv() #0 {
  ret ptr @.str
}
define ptr @_Z1fv() #1 {
  ret ptr @.str.1
}
attributes #0 = { noinline }
attributes #1 = { nounwind }
";
        assert_eq!(differ(TWO, swapped, &Names::Same), None);
        // Each function now returns the other's string.
        let crossed = TWO.replace("ret ptr @.str\n", "ret ptr @.tmp\n");
        let crossed = crossed.replace("@.str.1 ;", "@.str ;").replace("@.tmp", "@.str.1");
        let found = differ(TWO, &crossed, &Names::Same).unwrap();
        assert!(found.starts_with("@_Z1fv: "), "{found}");
        let attribute = TWO.replace("{ noinline }", "{ optnone }");
        let found = differ(TWO, &attribute, &Names::Same).unwrap();
        assert_eq!(found, "@_Z1gv: what `define ptr @_Z1gv() #1 {` refers to differs");
    }

    #[test]
    fn attributes_that_alone_differ_have_names() {
        let ir = |f: &str, call: &str| {
            format!(
                "define void @f() #0 {{\n  call void @g() #1\n  ret void\n}}\ndeclare void @g()\n\
                 attributes #0 = {{ {f} }}\nattributes #1 = {{ {call} }}\n"
            )
        };
        let (x, y) = (ir("noinline nounwind \"a\"=\"b c\"", "cold"), ir("noinline", "cold"));
        let names: Vec<String> =
            only_attributes(&x, &y, &Names::Same).expect("only those").into_iter().collect();
        assert_eq!(names, ["\"a\"=\"b c\"", "nounwind"]);
        let other = y.replace("ret void", "unreachable");
        assert_eq!(only_attributes(&x, &other, &Names::Same), None);
    }

    #[test]
    fn the_order_of_a_list_of_used_symbols_does_not_count() {
        let used = "@llvm.used = appending global [2 x ptr] [ptr @f, ptr @g], section \"m\"\n";
        assert_eq!(differ(used, &used.replace("@f, ptr @g", "@g, ptr @f"), &Names::Same), None);
        assert!(differ(used, &used.replace("@g", "@h"), &Names::Same).is_some());
    }

    #[test]
    fn the_number_of_a_closure_does_not_count() {
        let two = "define internal i32 @\"_ZNK3$_0clEv\"() {\n  ret i32 0\n}\n\
                   define internal i32 @\"_ZNK3$_1clEv\"() {\n  ret i32 1\n}\n\
                   define i32 @f() {\n  %1 = call i32 @\"_ZNK3$_0clEv\"()\n}\n";
        let other = two.replace("$_0", "$_2").replace("$_1", "$_0").replace("$_2", "$_1");
        assert_eq!(differ(two, &other, &Names::Same), None);
        let wrong = two.replace("call i32 @\"_ZNK3$_0", "call i32 @\"_ZNK3$_1");
        assert!(differ(two, &wrong, &Names::Same).unwrap().starts_with("@f: "));
    }

    #[test]
    fn metadata_that_names_itself_has_a_hash() {
        let loops = "define void @f() {\n  br label %1, !llvm.loop !3\n}\n!3 = distinct !{!3, !4}\n!4 = !{!\"x\"}\n";
        let renumbered = loops.replace("!3", "!7").replace("!4", "!9");
        assert_eq!(differ(loops, &renumbered, &Names::Same), None);
        assert!(differ(loops, &loops.replace("\"x\"", "\"y\""), &Names::Same).is_some());
    }

    #[test]
    fn a_global_without_a_name_is_its_content() {
        let one = "@0 = private unnamed_addr constant i32 7\n@x = global ptr @0\n";
        let two = "@0 = private unnamed_addr constant i32 8\n\
                   @1 = private unnamed_addr constant i32 7\n@x = global ptr @1\n";
        let found = differ(one, two, &Names::Same).unwrap();
        assert!(found.starts_with("@0 only after"), "{found}");
        assert!(
            differ(one, &two.replace("ptr @1", "ptr @0"), &Names::Same).unwrap().contains("@x")
        );
    }

    #[test]
    fn a_type_alone_has_its_name_without_a_number() {
        let alone = "%struct.S = type { i8 }\n@x = global %struct.S zeroinitializer\n";
        let numbered = alone.replace("%struct.S", "%struct.S.0");
        assert_eq!(differ(alone, &numbered, &Names::Same), None);
        let two = "%struct.S = type { i8 }\n%struct.S.0 = type { i32 }\n\
                   @x = global %struct.S zeroinitializer\n\
                   @y = global %struct.S.0 zeroinitializer\n";
        let other = two.replace("@x = global %struct.S ", "@x = global %struct.S.0 ");
        assert!(differ(two, &other, &Names::Same).unwrap().starts_with("@x: "));
    }

    #[test]
    fn a_rename_is_a_substitution_of_whole_identifiers() {
        let ir = "@_ZN3old3oldE = global %\"struct.old::S\" ; bold::x 13old 3older";
        assert_eq!(
            renamed(ir, "old", "qqq"),
            "@_ZN3qqq3qqqE = global %\"struct.qqq::S\" ; bold::x 13old 3qqqer"
        );
        // The digit before the length ends the name before it.
        assert_eq!(renamed("@_Z1PIN1n2v11w1eEEvv", "w", "q"), "@_Z1PIN1n2v11q1eEEvv");
    }

    #[test]
    fn a_moved_name_is_compared_by_its_identifiers() {
        let words = ["old".to_owned(), "app".to_owned()];
        let same = |a: &str, b: &str| identifiers(a, &words) == identifiers(b, &words);
        assert!(same("@_ZN3old1fEN3app1XE", "@_ZN3app1fENS_1XE"));
        assert!(same("@_ZN3old1fEN3app1XES1_", "@_ZN3app1fENS_1XES0_"));
        assert!(!same("@_ZN3old1fEN3app1XES1_", "@_ZN3app1fENS_1XE"));
        assert!(same("@_Z1fv", "@_ZN3app1fEv"));
        assert!(same("@x", "@_ZN3app1xE"));
        assert!(same("@_ZN1GIN3old1SEEC2ES1_", "@_ZN1GIN3old3app1SEEC2ES2_"));
        assert!(same("@_Z1fIcLN3old1OE0EEvv", "@_Z1fIcLN3old3app1OE0EEvv"));
        assert!(!same("@_Z1fIcLN3old1OE0EEvv", "@_Z1fIcLN3old3app1OE1EEvv"));
        assert!(!same("@_Z1fIL1O2EEvv", "@_Z1fIL1O3EEvv"));
        assert!(same("@_Z1fRA3_KN3old1SES2_", "@_Z1fRA3_KN3old3app1SES3_"));
        assert!(!same("@_Z1fi", "@_ZN3app1fEl"));
        assert!(!same("@_Z1fILi3EEvv", "@_Z1fILi4EEvv"));
        assert!(same("%struct.S", "%struct.app::S"));
        assert!(same("%struct.old::S", "%struct.app::S"));
        assert!(!same("%struct.old::S", "%struct.app::T"));
    }
}
