//! The names of LLVM IR under the map of an edit that moves a namespace.
//!
//! A move changes which parts of an Itanium name are written out and which
//! are substitutions (`_ZN3old1fEN3app1XE` becomes `_ZN3app1fENS_1XE`), so
//! no replacement of bytes gives the new name. A name is read here, every
//! substitution is replaced by what it stands for, and in the full paths
//! that this gives the map's paths become others. Nothing else is left out.
//! A name that cannot be read is compared as it is written:
//! two sides can then differ that agree, and never the other way round.

use std::fmt::Write as _;
use std::rc::Rc;

use super::fnv;

/// What a path becomes: a full one, from the global namespace on, and of a
/// function also its types as they are compared (`ci` for `(char, int)`,
/// after the type that a template returns).
pub type PathMap = dyn Fn(&str, Option<&str>) -> String;

/// The map of the names of one side.
#[derive(Clone)]
pub struct Moved(pub Rc<PathMap>);

impl std::fmt::Debug for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Moved")
    }
}

impl Moved {
    /// What follows `prefix` in `path` when `path` is that entity or in it:
    /// nothing, or a text that starts with `::`, with the `{` of arguments or
    /// with the `[` of a mark.
    pub fn below<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
        if prefix.is_empty() {
            return Some(path);
        }
        let rest = path.strip_prefix(prefix)?;
        (rest.is_empty() || rest.starts_with([':', '{', '['])).then_some(rest)
    }

    /// Everything below either path as if it were below `from`, for a map
    /// that is used for both sides.
    pub fn new(from: &[String], to: &[String]) -> Self {
        let (from, to) = (from.join("::"), to.join("::"));
        Self(Rc::new(move |path, _| {
            // Of `a` and `a::b` it is the longer one that a name is below.
            let (long, short) = if from.len() > to.len() { (&from, &to) } else { (&to, &from) };
            let rest = Self::below(path, long).or_else(|| Self::below(path, short));
            let Some(rest) = rest else { return path.to_owned() };
            join(&from, rest.strip_prefix("::").unwrap_or(rest), rest)
        }))
    }

    fn path(&self, path: &str) -> String {
        (self.0)(path, None)
    }

    /// The name of a type, `%struct.old::S`: the path after its kind, and
    /// those among template arguments.
    fn type_text(&self, name: &str) -> String {
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
        // As in a mangled name, so that it is one component.
        let name = name.replace("(anonymous namespace)", "_GLOBAL__N_1");
        let (kind, rest) = name.split_once('.').unwrap_or(("", &name));
        let mut out = format!("{kind}.");
        for part in rest.split_inclusive(|c| !word(c)) {
            let path = part.trim_end_matches(|c| !word(c));
            if path.contains("::") || part.len() == rest.len() {
                out.push_str(&self.path(path));
            } else {
                out.push_str(path);
            }
            out.push_str(&part[path.len()..]);
        }
        out
    }
}

/// `rest` below `scope`; `raw` is `rest` with the `::` or the bracket that it
/// began with.
fn join(scope: &str, rest: &str, raw: &str) -> String {
    if scope.is_empty() {
        rest.to_owned()
    } else if raw.is_empty() || raw.starts_with(['{', '[']) {
        format!("{scope}{raw}")
    } else {
        format!("{scope}::{rest}")
    }
}

/// `name`, with its sigil, as it is compared. Without `numbers` the ones of
/// the closures and unnamed types that have no mangling number (`$_1`) are
/// left out.
pub fn compared(name: &str, map: &Moved, numbers: bool) -> String {
    let Some(rest) = name.strip_prefix(['@', '$']) else {
        return if name.starts_with('%') { map.type_text(name) } else { name.to_owned() };
    };
    let sigil = &name[..1];
    // `__const._Z1fv.x`, `_Z1fv.cold`.
    for (at, _) in rest.match_indices("_Z") {
        let mut r = Reader::new(&rest[at + 2..], map, numbers);
        if let Some(text) = r.encoding()
            && (r.peek(0) == 0 || r.peek(0) == b'.')
        {
            return format!("{sigil}{}{text}{}", &rest[..at], &rest[at + 2 + r.at..]);
        }
    }
    format!("{sigil}<{}>", map.path(rest))
}

/// `name`, the mangled type that a `type_info` name holds, as it is compared.
pub fn compared_type(name: &str, map: &Moved) -> String {
    let mut r = Reader::new(name.strip_prefix('*').unwrap_or(name), map, true);
    let text = r.ty().filter(|_| r.peek(0) == 0);
    text.unwrap_or_else(|| name.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// A namespace, a class or a template: a path from the global one on.
    Path,
    Type,
    Module,
}

/// What a substitution can stand for.
#[derive(Clone, Debug)]
struct Sub {
    text: String,
    what: What,
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
    subs: Vec<Sub>,
    map: &'a Moved,
    numbers: bool,
    /// An `I` after a type is its arguments; not in `cvT_IiE`.
    args_follow: bool,
}

/// A long text by its hash: what a substitution stands for can hold others,
/// and written out it is then of any length.
fn short(text: String) -> String {
    if text.len() > 160 { format!("#{:016x}", fnv(text.as_bytes())) } else { text }
}

fn below(scope: &str, name: &str) -> String {
    if scope.is_empty() { name.to_owned() } else { format!("{scope}::{name}") }
}

/// The dummy templates of two vendor types: not substitutions.
const DUMMIES: [&str; 2] = ["__SVE_VLS", "__SME_ATTRS"];

/// The ABI of a parameter, which its type does not have.
const PARAMETER_ABI: [&str; 4] =
    ["swift_context", "swift_async_context", "swift_error_result", "swift_indirect_result"];

impl<'a> Reader<'a> {
    const fn new(s: &'a str, map: &'a Moved, numbers: bool) -> Self {
        Self { s: s.as_bytes(), at: 0, subs: Vec::new(), map, numbers, args_follow: true }
    }

    fn peek(&self, n: usize) -> u8 {
        self.s.get(self.at + n).copied().unwrap_or(0)
    }

    fn eat(&mut self, code: &str) -> bool {
        let found = self.s[self.at..].starts_with(code.as_bytes());
        self.at += if found { code.len() } else { 0 };
        found
    }

    fn need(&mut self, code: &str) -> Option<()> {
        self.eat(code).then_some(())
    }

    /// The bytes from `from` on that were read.
    fn since(&self, from: usize) -> String {
        String::from_utf8_lossy(&self.s[from..self.at]).into_owned()
    }

    fn digits(&mut self) -> String {
        let from = self.at;
        while self.peek(0).is_ascii_digit() {
            self.at += 1;
        }
        self.since(from)
    }

    fn push(&mut self, text: &str, what: What) {
        self.subs.push(Sub { text: text.to_owned(), what });
    }

    /// `sub` as a type or as the name of an encoding.
    fn whole(&self, sub: &Sub) -> String {
        match sub.what {
            What::Path => format!("<{}>", self.map.path(&sub.text)),
            What::Type | What::Module => sub.text.clone(),
        }
    }

    fn bracket(&self, path: &str) -> String {
        format!("<{}>", self.map.path(path))
    }

    /// `item`s up to the `E`, which is read too.
    fn list(&mut self, item: fn(&mut Self) -> Option<String>) -> Option<String> {
        let mut out = Vec::new();
        while !self.eat("E") {
            out.push(item(self)?);
        }
        Some(out.join(","))
    }

    // ---- names -----------------------------------------------------------

    fn encoding(&mut self) -> Option<String> {
        if matches!(self.peek(0), b'T' | b'G') {
            return self.special();
        }
        let path = self.name("")?;
        let mut types = String::new();
        loop {
            match self.peek(0) {
                0 | b'E' | b'.' => break,
                b'Q' => {
                    self.at += 1;
                    let _ = write!(types, "Q({})", self.expr()?);
                }
                _ => types.push_str(&self.ty()?),
            }
        }
        // A variable has none.
        let of = (!types.is_empty()).then_some(types.as_str());
        Some(format!("<{}>{types}", (self.map.0)(&path, of)))
    }

    fn special(&mut self) -> Option<String> {
        let from = self.at;
        self.at += 2;
        let rest = match self.s.get(from..from + 2)? {
            b"TV" | b"TT" | b"TI" | b"TS" => self.ty()?,
            b"TA" => self.arg()?,
            b"TC" => {
                let derived = self.ty()?;
                let offset = self.digits();
                self.need("_")?;
                format!("{derived}{offset}_{}", self.ty()?)
            }
            b"TW" | b"TH" | b"GV" => self.path()?,
            b"GR" => {
                let name = self.path()?;
                let number = self.at;
                while self.peek(0).is_ascii_digit() || self.peek(0).is_ascii_uppercase() {
                    self.at += 1;
                }
                self.need("_")?;
                format!("{name}{}", self.since(number))
            }
            b"GI" => {
                let mut module = None;
                self.module(&mut module)?;
                format!("{module:?}")
            }
            b"GA" => self.encoding()?,
            b"Th" | b"Tv" | b"Tc" => {
                self.at = from + 1;
                let two = self.eat("c");
                self.offset()?;
                if two {
                    self.offset()?;
                }
                let offsets = self.since(from + 2);
                return Some(format!("'T{offsets} {}", self.encoding()?));
            }
            _ => return None,
        };
        Some(format!("'{}{}{rest}", char::from(self.s[from]), char::from(self.s[from + 1])))
    }

    /// `h <number> _` or `v <number> _ <number> _`.
    fn offset(&mut self) -> Option<()> {
        let numbers = if self.eat("h") { 1 } else { self.need("v").map(|()| 2)? };
        for _ in 0..numbers {
            self.eat("n");
            self.digits();
            self.need("_")?;
        }
        Some(())
    }

    fn path(&mut self) -> Option<String> {
        let path = self.name("")?;
        Some(self.bracket(&path))
    }

    /// The path of a `<name>` in `scope`, the function of a local entity.
    fn name(&mut self, scope: &str) -> Option<String> {
        let mut path = match self.peek(0) {
            b'N' => return self.nested(scope),
            b'Z' => return self.local(),
            b'S' if self.peek(1) != b't' => {
                let sub = self.substitution()?;
                if sub.what == What::Module {
                    let name = self.unqualified(Some(sub.text))?;
                    let path = below(scope, &name);
                    if self.peek(0) == b'I' {
                        self.push(&path, What::Path);
                    }
                    path
                } else if self.peek(0) == b'I' {
                    sub.text
                } else {
                    return None;
                }
            }
            _ => {
                let scope = if self.eat("St") { "std" } else { scope };
                let name = self.unqualified(None)?;
                let path = below(scope, &name);
                if self.peek(0) == b'I' && !DUMMIES.contains(&path.as_str()) {
                    self.push(&path, What::Path);
                }
                path
            }
        };
        if self.peek(0) == b'I' {
            path.push_str(&self.args()?);
        }
        Some(path)
    }

    /// `N [qualifiers] <prefix> <unqualified-name> [arguments] E`. Each
    /// prefix is a substitution, the whole name is not: it is one for the
    /// type that it names.
    fn nested(&mut self, scope: &str) -> Option<String> {
        self.need("N")?;
        let from = self.at;
        while matches!(self.peek(0), b'r' | b'V' | b'K' | b'H') {
            self.at += 1;
        }
        if matches!(self.peek(0), b'R' | b'O') {
            self.at += 1;
        }
        let qualifiers = self.since(from);
        let mut path = scope.to_owned();
        let mut module = None;
        if self.eat("St") {
            "std".clone_into(&mut path);
        } else {
            self.first(&mut path, &mut module)?;
        }
        // Whether `path` becomes a substitution when something follows.
        let mut pending = false;
        while !self.eat("E") {
            // The prefix of a closure: its variable, with an `M`.
            if pending && self.eat("M") {
                path.push_str("[M]");
                continue;
            }
            if std::mem::take(&mut pending) {
                self.push(&path, What::Path);
            }
            if self.peek(0) == b'S' {
                let sub = self.substitution()?;
                (sub.what == What::Module).then_some(())?;
                module = Some(sub.text);
                continue;
            }
            if self.peek(0) == b'I' {
                path.push_str(&self.args()?);
            } else {
                let name = self.unqualified(module.take())?;
                path = below(&path, &name);
            }
            pending = true;
        }
        if !qualifiers.is_empty() {
            let _ = write!(path, "[{qualifiers}]");
        }
        Some(path)
    }

    /// The first prefix of a nested name when it is one by itself: a
    /// substitution, or a type.
    fn first(&mut self, path: &mut String, module: &mut Option<String>) -> Option<()> {
        let sub = match self.peek(0) {
            b'S' => self.substitution()?,
            b'T' => {
                let param = self.template_param()?;
                self.push(&param, What::Type);
                self.subs.last()?.clone()
            }
            b'D' if matches!(self.peek(1), b't' | b'T') => {
                self.ty()?;
                self.subs.last()?.clone()
            }
            b'N' | b'Z' => {
                self.ty()?;
                self.subs.last()?.clone()
            }
            _ => return Some(()),
        };
        match sub.what {
            What::Path => *path = sub.text,
            What::Type => *path = format!("({})", sub.text),
            What::Module => *module = Some(sub.text),
        }
        Some(())
    }

    /// `Z <encoding> E <name> [discriminator]`.
    fn local(&mut self) -> Option<String> {
        self.need("Z")?;
        let function = short(self.encoding()?);
        self.need("E")?;
        let mut scope = format!("'Z({function})");
        let mut path = if self.eat("s") {
            below(&scope, "'s")
        } else {
            if self.eat("d") {
                let _ = write!(scope, "[d{}]", self.digits());
                self.need("_")?;
            }
            self.name(&scope)?
        };
        let from = self.at;
        if self.peek(0) == b'_' && self.peek(1).is_ascii_digit() {
            self.at += 2;
        } else if self.eat("__") {
            self.digits();
            self.need("_")?;
        }
        path.push_str(&self.since(from));
        Some(path)
    }

    /// `[W <source-name>]+`, after `module`; every prefix is a substitution.
    fn module(&mut self, module: &mut Option<String>) -> Option<()> {
        while self.eat("W") {
            let separator = if self.eat("P") { ":" } else { "." };
            let part = self.source_name()?;
            let name =
                module.take().map_or_else(|| part.clone(), |m| format!("{m}{separator}{part}"));
            self.push(&name, What::Module);
            *module = Some(name);
        }
        Some(())
    }

    /// One component of a path. What marks it (internal, a friend, its
    /// module, its tags) follows its name in brackets, and what is not an
    /// identifier starts with `'`.
    fn unqualified(&mut self, mut module: Option<String>) -> Option<String> {
        let mut marks = String::new();
        if self.eat("L") {
            marks.push_str("[L]");
        }
        self.module(&mut module)?;
        if let Some(module) = module {
            let _ = write!(marks, "[W{module}]");
        }
        if self.eat("F") {
            marks.push_str("[F]");
        }
        let mut name = match (self.peek(0), self.peek(1)) {
            (b'0'..=b'9', _) => self.source_name()?,
            (b'U', b'l') => self.closure()?,
            (b'U', b't') => {
                self.at += 2;
                let number = self.digits();
                self.need("_")?;
                format!("'Ut{number}_")
            }
            (b'D', b'C') => {
                self.at += 2;
                format!("'DC({})", self.list(Self::source_name)?)
            }
            (b'C', b'I') => {
                self.at += 3;
                let variant = char::from(self.s.get(self.at - 1).copied()?);
                format!("'CI{variant}({})", self.path()?)
            }
            (kind @ (b'C' | b'D'), variant @ b'0'..=b'9') => {
                self.at += 2;
                format!("'{}{}", char::from(kind), char::from(variant))
            }
            (b'a'..=b'z', _) => format!("'{}", self.operator()?),
            _ => return None,
        };
        name.push_str(&marks);
        while self.eat("B") {
            let _ = write!(name, "[B{}]", self.source_name()?);
        }
        Some(name)
    }

    fn source_name(&mut self) -> Option<String> {
        let length: usize = self.digits().parse().ok()?;
        let from = self.at;
        let id = std::str::from_utf8(self.s.get(from..from.checked_add(length)?)?).ok()?;
        self.at += length;
        if id.is_empty() {
            return None;
        }
        if !self.numbers && id.starts_with("$_") {
            return Some("$_".to_owned());
        }
        // The name of an object that is itself a mangled name.
        if let Some(inner) = id.strip_prefix("_Z") {
            let mut r = Reader::new(inner, self.map, self.numbers);
            if let Some(text) = r.encoding().filter(|_| r.at == inner.len()) {
                return Some(format!("'({text})"));
            }
        }
        Some(id.to_owned())
    }

    fn closure(&mut self) -> Option<String> {
        self.need("Ul")?;
        let mut out = String::new();
        while self.at_param_decl() {
            out.push_str(&self.param_decl()?);
        }
        if self.eat("Q") {
            let _ = write!(out, "Q({})", self.expr()?);
        }
        let types = self.list(Self::ty)?;
        let number = self.digits();
        self.need("_")?;
        Some(format!("'Ul{}{number}_", short(format!("({out};{types})"))))
    }

    /// The code of an operator, with the type of a conversion.
    fn operator(&mut self) -> Option<String> {
        if self.eat("cv") {
            return Some(format!("cv({})", self.converted()?));
        }
        if self.eat("li") {
            return Some(format!("li({})", self.source_name()?));
        }
        if self.peek(0) == b'v' && self.peek(1).is_ascii_digit() {
            self.at += 2;
            let operands = char::from(self.s[self.at - 1]);
            return Some(format!("v{operands}({})", self.source_name()?));
        }
        let from = self.at;
        let code = self.peek(0).is_ascii_lowercase() && self.peek(1).is_ascii_alphabetic();
        self.at += 2;
        code.then(|| self.since(from))
    }

    /// The type of a conversion: what follows it are not its arguments.
    fn converted(&mut self) -> Option<String> {
        let saved = std::mem::replace(&mut self.args_follow, false);
        let ty = self.ty();
        self.args_follow = saved;
        ty
    }

    /// `S_`, `S1_`, `Sa`; not `St`.
    fn substitution(&mut self) -> Option<Sub> {
        self.need("S")?;
        let from = self.at;
        self.at += 1;
        let name = match self.s.get(from)? {
            b'_' => return self.subs.first().cloned(),
            b'0'..=b'9' | b'A'..=b'Z' => {
                while self.peek(0) != b'_' {
                    (self.peek(0).is_ascii_digit() || self.peek(0).is_ascii_uppercase())
                        .then_some(())?;
                    self.at += 1;
                }
                let index = usize::from_str_radix(&self.since(from), 36).ok()?;
                self.at += 1;
                return self.subs.get(index.checked_add(1)?).cloned();
            }
            b'a' => "allocator",
            b'b' => "basic_string",
            b's' => "string",
            b'i' => "istream",
            b'o' => "ostream",
            b'd' => "iostream",
            _ => return None,
        };
        Some(Sub { text: format!("std::{name}"), what: What::Path })
    }

    // ---- template arguments and parameters -------------------------------

    fn args(&mut self) -> Option<String> {
        self.need("I")?;
        let saved = std::mem::replace(&mut self.args_follow, true);
        let args = self.list(Self::arg);
        self.args_follow = saved;
        Some(format!("{{{}}}", short(args?)))
    }

    fn arg(&mut self) -> Option<String> {
        match self.peek(0) {
            b'X' => {
                self.at += 1;
                let e = self.expr()?;
                self.need("E")?;
                Some(format!("X({e})"))
            }
            b'L' => self.literal(),
            b'J' => {
                self.at += 1;
                Some(format!("[{}]", self.list(Self::arg)?))
            }
            b'T' if self.at_param_decl() => self.param_decl(),
            // The requires-clause of the template's head, after the last one.
            b'Q' => {
                self.at += 1;
                Some(format!("Q({})", self.expr()?))
            }
            // A dependent template; `sr` before anything else is a `short`
            // and a qualified type.
            b's' if self.peek(1) == b'r'
                && matches!(self.peek(2), b'0'..=b'9' | b'T' | b'N' | b'D') =>
            {
                let e = self.expr()?;
                self.push(&e, What::Type);
                Some(e)
            }
            _ => self.ty(),
        }
    }

    fn at_param_decl(&self) -> bool {
        self.peek(0) == b'T' && matches!(self.peek(1), b'y' | b'k' | b'n' | b't' | b'p')
    }

    fn param_decl(&mut self) -> Option<String> {
        self.need("T")?;
        self.at += 1;
        Some(match self.s.get(self.at - 1)? {
            b'y' => "Ty".to_owned(),
            b'k' => format!("Tk{}", self.path()?),
            b'n' => format!("Tn({})", self.ty()?),
            b'p' => format!("Tp{}", self.param_decl()?),
            b't' => {
                let mut out = Vec::new();
                while self.at_param_decl() {
                    out.push(self.param_decl()?);
                }
                if self.eat("Q") {
                    out.push(format!("Q({})", self.expr()?));
                }
                self.need("E")?;
                format!("Tt({})", out.join(","))
            }
            _ => return None,
        })
    }

    /// `T_`, `T0_`, `TL0__`.
    fn template_param(&mut self) -> Option<String> {
        let from = self.at;
        self.need("T")?;
        if self.eat("L") {
            self.digits();
            self.need("_")?;
        }
        self.digits();
        self.need("_")?;
        Some(self.since(from))
    }

    /// `L <type> <value> E` or `L _Z <encoding> E`.
    fn literal(&mut self) -> Option<String> {
        self.need("L")?;
        if self.eat("_Z") {
            let e = self.encoding()?;
            self.need("E")?;
            return Some(format!("L({e})"));
        }
        if self.peek(0) == b'D' && self.peek(1) == b'm' {
            // A reflection of a function, a variable or a type; the grammar
            // of the others is not read.
            self.at += 4;
            let of = match self.s.get(self.at - 2..self.at)? {
                b"fn" => format!("fn{}", self.encoding()?),
                b"vr" => format!("vr{}", self.path()?),
                b"ty" => format!("ty({})", self.ty()?),
                _ => return None,
            };
            self.need("E")?;
            return Some(format!("L(Dm,{of})"));
        }
        let ty = self.ty()?;
        let from = self.at;
        while !matches!(self.peek(0), b'E' | 0) {
            // A reflection has a grammar of its own.
            matches!(self.peek(0), b'0'..=b'9' | b'a'..=b'f' | b'n' | b'_').then_some(())?;
            self.at += 1;
        }
        let value = self.since(from);
        self.need("E")?;
        (value.is_empty() || !["Dm", "u(__info)"].contains(&ty.as_str())).then_some(())?;
        Some(format!("L({ty},{value})"))
    }

    // ---- types -----------------------------------------------------------

    fn ty(&mut self) -> Option<String> {
        let first = self.peek(0);
        let text = match (first, self.peek(1)) {
            (b'r' | b'V' | b'K', _) => {
                let qualifiers = self.qualifiers();
                format!("{qualifiers}{}", self.unpushed_function()?)
            }
            (b'U', b'l' | b't') | (b'N' | b'Z' | b'W' | b'L' | b'0'..=b'9', _) | (b'S', b't') => {
                return self.named(None);
            }
            (b'U', _) => return self.vendor_qualified(),
            (b'P' | b'R' | b'O' | b'C' | b'G', _) => {
                self.at += 1;
                format!("{}{}", char::from(first), self.ty()?)
            }
            (b'M', _) => {
                self.at += 1;
                format!("M{},{}", self.ty()?, self.ty()?)
            }
            (b'A', _) => {
                self.at += 1;
                format!("A{}_{}", self.bound()?, self.ty()?)
            }
            (b'F', _) | (b'D', b'o' | b'O' | b'w' | b'x') => self.function()?,
            (b'D', _) => return self.d_type(),
            (b'T', b's' | b'u' | b'e') => {
                self.at += 2;
                let kind = char::from(self.s[self.at - 1]);
                format!("T{kind}{}", self.path()?)
            }
            (b'T', _) => {
                let param = self.template_param()?;
                return self.with_args(&Sub { text: param, what: What::Type }, true);
            }
            (b'S', _) => {
                let sub = self.substitution()?;
                if sub.what == What::Module {
                    return self.named(Some(sub.text));
                }
                return self.with_args(&sub, false);
            }
            (b'u', _) => {
                self.at += 1;
                let name = self.source_name()?;
                let args = if self.peek(0) == b'I' { self.args()? } else { String::new() };
                let text = format!("u({name}){args}");
                if name == "__mfp8" {
                    return Some(text);
                }
                text
            }
            (b'_', _) => {
                self.need("_SUBSTPACK_")?;
                "_SUBSTPACK_".to_owned()
            }
            (b'a'..=b'z', _) if !matches!(first, b'k' | b'p' | b'q') => {
                self.at += 1;
                return Some(char::from(first).to_string());
            }
            _ => return None,
        };
        let text = short(text);
        self.push(&text, What::Type);
        Some(text)
    }

    /// The type that a `<name>` names, in `module` when that was read.
    fn named(&mut self, module: Option<String>) -> Option<String> {
        let path = if module.is_some() {
            let name = self.unqualified(module)?;
            if self.peek(0) == b'I' {
                self.push(&name, What::Path);
                format!("{name}{}", self.args()?)
            } else {
                name
            }
        } else {
            self.name("")?
        };
        self.push(&path, What::Path);
        Some(self.bracket(&path))
    }

    /// `sub`, which becomes a substitution when it is `new`, and with
    /// arguments the specialization.
    fn with_args(&mut self, sub: &Sub, new: bool) -> Option<String> {
        if new {
            self.subs.push(sub.clone());
        }
        if self.peek(0) != b'I' || !self.args_follow {
            return Some(self.whole(sub));
        }
        let text = format!("{}{}", sub.text, self.args()?);
        let sub = Sub { text, what: sub.what };
        self.subs.push(sub.clone());
        Some(self.whole(&sub))
    }

    fn qualifiers(&mut self) -> String {
        let from = self.at;
        while matches!(self.peek(0), b'r' | b'V' | b'K') {
            self.at += 1;
        }
        self.since(from)
    }

    /// A type after its qualifiers. A function type is one with them.
    fn unpushed_function(&mut self) -> Option<String> {
        match (self.peek(0), self.peek(1)) {
            (b'F', _) | (b'D', b'o' | b'O' | b'w' | b'x') => self.function(),
            _ => self.ty(),
        }
    }

    /// `U <source-name> [arguments] <type>`.
    fn vendor_qualified(&mut self) -> Option<String> {
        self.need("U")?;
        let name = self.source_name()?;
        let mut head = format!("U({name})");
        if name == "AS" && self.eat("I") {
            let _ = write!(head, "({})", self.expr()?);
            self.need("E")?;
        } else if self.peek(0) == b'I' {
            head.push_str(&self.args()?);
        }
        if PARAMETER_ABI.contains(&name.as_str()) {
            return Some(format!("{head}{}", self.ty()?));
        }
        let inner = if name == "_Atomic" {
            self.ty()?
        } else {
            let qualifiers = self.qualifiers();
            format!("{qualifiers}{}", self.unpushed_function()?)
        };
        let text = short(format!("{head}{inner}"));
        self.push(&text, What::Type);
        Some(text)
    }

    /// `[exception specification] F [Y] <type>+ [reference qualifier] E`.
    fn function(&mut self) -> Option<String> {
        let mut out = String::new();
        if self.eat("DO") {
            out = format!("DO({})", self.expr()?);
            self.need("E")?;
        } else if self.eat("Dw") {
            out = format!("Dw({})", self.list(Self::ty)?);
        } else if self.eat("Do") {
            out.push_str("Do");
        } else if self.eat("Dx") {
            out.push_str("Dx");
        }
        self.need("F")?;
        if self.eat("Y") {
            out.push('Y');
        }
        let mut types = Vec::new();
        while !self.eat("E") {
            if matches!(self.peek(0), b'R' | b'O') && self.peek(1) == b'E' {
                types.push(char::from(self.peek(0)).to_string());
                self.at += 1;
            } else {
                types.push(self.ty()?);
            }
        }
        Some(format!("{out}F({})", types.join(",")))
    }

    /// `[<number> | <expression>] _`.
    fn bound(&mut self) -> Option<String> {
        let bound = match self.peek(0) {
            b'_' => String::new(),
            b'0'..=b'9' => self.digits(),
            _ => format!("({})", self.expr()?),
        };
        self.need("_")?;
        Some(bound)
    }

    fn d_type(&mut self) -> Option<String> {
        let from = self.at;
        self.at += 2;
        let code = self.s.get(from + 1).copied()?;
        let text = match code {
            b'p' => format!("Dp({})", self.ty()?),
            b't' | b'T' => {
                let e = self.expr()?;
                self.need("E")?;
                format!("D{}({e})", char::from(code))
            }
            b'v' => format!("Dv{}_{}", self.bound()?, self.ty()?),
            b'B' | b'U' => format!("D{}{}_", char::from(code), self.bound()?),
            b'k' | b'K' => return Some(format!("D{}{}", char::from(code), self.path()?)),
            b'F' => {
                self.digits();
                matches!(self.peek(0), b'_' | b'b' | b'x').then_some(())?;
                self.at += 1;
                return Some(self.since(from));
            }
            b'a' | b'c' | b'n' | b'u' | b's' | b'i' | b'h' | b'd' | b'e' | b'f' | b'm' => {
                return Some(self.since(from));
            }
            _ => return None,
        };
        let text = short(text);
        self.push(&text, What::Type);
        Some(text)
    }

    // ---- expressions -----------------------------------------------------

    fn expr(&mut self) -> Option<String> {
        match self.peek(0) {
            b'L' => return self.literal(),
            b'T' => return self.template_param(),
            b'0'..=b'9' => {
                let name = self.source_name()?;
                return self.id_args(&name);
            }
            b'v' if self.peek(1).is_ascii_digit() => {
                let operands = usize::from(self.peek(1) - b'0');
                let name = self.operator()?;
                return self.operands(&name, operands);
            }
            b'u' => {
                self.at += 1;
                let name = self.source_name()?;
                return Some(format!("u({name},{})", self.list(Self::arg)?));
            }
            _ => {}
        }
        let from = self.at;
        self.at += 2;
        let code = std::str::from_utf8(self.s.get(from..from + 2)?).ok()?;
        let text = match code {
            "fp" => return self.function_param(from),
            "fL" if self.peek(0).is_ascii_digit() => {
                self.digits();
                self.need("p")?;
                return self.function_param(from);
            }
            "fl" | "fr" | "fL" | "fR" => {
                let operator = self.operator()?;
                let operands = if code.ends_with(['L', 'R']) { 2 } else { 1 };
                return self.operands(&format!("{code}{operator}"), operands);
            }
            "sr" => self.unresolved()?,
            "on" => {
                let name = format!("on({})", self.operator()?);
                return self.id_args(&name);
            }
            "dn" if !self.peek(0).is_ascii_digit() => self.ty()?,
            "cv" => {
                let ty = self.converted()?;
                if self.eat("_") {
                    format!("{ty};{}", self.list(Self::expr)?)
                } else {
                    format!("{ty},{}", self.expr()?)
                }
            }
            "tl" => format!("{};{}", self.ty()?, self.list(Self::expr)?),
            "il" | "cl" | "cp" => self.list(Self::expr)?,
            "sP" => self.list(Self::arg)?,
            "nw" | "na" => self.new_expr()?,
            "sc" | "cc" | "dc" | "rc" => format!("{},{}", self.ty()?, self.expr()?),
            "ti" | "st" | "at" => self.ty()?,
            "di" => format!("{},{}", self.source_name()?, self.expr()?),
            // A subobject: the rest are its offset and its selectors.
            "so" | "mc" => {
                let object = format!("{},{}", self.ty()?, self.expr()?);
                let rest = self.at;
                while matches!(self.peek(0), b'0'..=b'9' | b'_' | b'n' | b'p') {
                    self.at += 1;
                }
                let rest = self.since(rest);
                self.need("E")?;
                format!("{object},{rest}")
            }
            "rq" => self.list(Self::requirement)?,
            "rQ" => {
                let mut types = Vec::new();
                while !self.eat("_") {
                    types.push(self.ty()?);
                }
                format!("{};{}", types.join(","), self.list(Self::requirement)?)
            }
            _ => {
                if matches!(code, "pp" | "mm") {
                    self.eat("_");
                }
                return self.operands(code, operands_of(code)?);
            }
        };
        Some(short(format!("{code}({text})")))
    }

    fn operands(&mut self, code: &str, count: usize) -> Option<String> {
        let operands: Option<Vec<String>> = (0..count).map(|_| self.expr()).collect();
        Some(short(format!("{code}({})", operands?.join(","))))
    }

    fn id_args(&mut self, name: &str) -> Option<String> {
        let args = if self.peek(0) == b'I' { self.args()? } else { String::new() };
        Some(format!("{name}{args}"))
    }

    /// `fp` or `fL0p` is read; `T` for `this`, else `[qualifiers] [number] _`.
    fn function_param(&mut self, from: usize) -> Option<String> {
        if !self.eat("T") {
            self.qualifiers();
            self.digits();
            self.need("_")?;
        }
        Some(self.since(from))
    }

    /// After `sr`: a type or the names of the scopes, and the name in them.
    fn unresolved(&mut self) -> Option<String> {
        let mut scopes = Vec::new();
        let mut levels = self.peek(0).is_ascii_digit();
        if self.peek(0) == b'N' && !self.peek(1).is_ascii_digit() {
            self.at += 1;
            levels = true;
        }
        if !self.peek(0).is_ascii_digit() {
            scopes.push(self.ty()?);
        }
        if levels {
            scopes.push(self.list(Self::level)?);
        }
        Some(format!("{};{}", scopes.join(","), self.expr()?))
    }

    fn level(&mut self) -> Option<String> {
        let name = self.source_name()?;
        self.id_args(&name)
    }

    fn new_expr(&mut self) -> Option<String> {
        let mut placement = Vec::new();
        while !self.eat("_") {
            placement.push(self.expr()?);
        }
        let ty = self.ty()?;
        let init = if self.eat("pi") {
            format!("pi({})", self.list(Self::expr)?)
        } else if self.eat("il") {
            format!("il({})", self.list(Self::expr)?)
        } else {
            self.need("E")?;
            String::new()
        };
        Some(format!("{};{ty};{init}", placement.join(",")))
    }

    fn requirement(&mut self) -> Option<String> {
        self.at += 1;
        Some(match self.s.get(self.at - 1)? {
            b'X' => {
                let mut out = format!("X({})", self.expr()?);
                if self.eat("N") {
                    out.push('N');
                }
                if self.eat("R") {
                    let _ = write!(out, "R{}", self.path()?);
                }
                out
            }
            b'T' => format!("T({})", self.ty()?),
            b'Q' => format!("Q({})", self.expr()?),
            _ => return None,
        })
    }
}

/// The operands of an expression that has nothing else.
fn operands_of(code: &str) -> Option<usize> {
    Some(match code {
        "tr" => 0,
        "gs" | "dl" | "da" | "te" | "sz" | "az" | "nx" | "sp" | "sZ" | "tw" | "aw" | "pp"
        | "mm" | "ps" | "ng" | "ad" | "de" | "co" | "nt" | "dn" => 1,
        "dt" | "pt" | "ds" | "ix" | "dx" | "pl" | "mi" | "ml" | "dv" | "rm" | "an" | "or"
        | "eo" | "aS" | "pL" | "mI" | "mL" | "dV" | "rM" | "aN" | "oR" | "eO" | "ls" | "rs"
        | "lS" | "rS" | "lt" | "gt" | "le" | "ge" | "ss" | "eq" | "ne" | "aa" | "oo" | "cm"
        | "pm" => 2,
        "qu" | "dX" => 3,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(from: &str, to: &str) -> Moved {
        let path = |p: &str| -> Vec<String> {
            p.split("::").filter(|c| !c.is_empty()).map(str::to_owned).collect()
        };
        Moved::new(&path(from), &path(to))
    }

    fn one(name: &str) -> String {
        compared(name, &moved("old", "app"), true)
    }

    #[test]
    fn a_moved_name_is_compared_by_what_it_stands_for() {
        let same = |a: &str, b: &str| one(a) == one(b);
        assert!(same("@_ZN3old1fEN3app1XE", "@_ZN3app1fENS_1XE"));
        assert!(same("@_ZN3old1fEN3app1XES1_", "@_ZN3app1fENS_1XES0_"));
        assert!(!same("@_ZN3old1fEN3app1XES1_", "@_ZN3app1fENS_1XE"));
        assert!(same("@_Z1fIN3old1SEEvT_", "@_Z1fIN3app1SEEvT_"));
        assert!(!same("@_Z1fi", "@_Z1fl"));
        assert!(!same("@_Z1fILi3EEvv", "@_Z1fILi4EEvv"));
        assert!(same("%struct.old::S", "%struct.app::S"));
        assert!(!same("%struct.old::S", "%struct.app::T"));
    }

    #[test]
    fn a_name_moves_into_a_further_namespace() {
        let deeper = moved("old", "old::app");
        let same = |a: &str, b: &str| compared(a, &deeper, true) == compared(b, &deeper, true);
        assert!(same("@_ZN1GIN3old1SEEC2ES1_", "@_ZN1GIN3old3app1SEEC2ES2_"));
        assert!(same("@_Z1fIcLN3old1OE0EEvv", "@_Z1fIcLN3old3app1OE0EEvv"));
        assert!(!same("@_Z1fIcLN3old1OE0EEvv", "@_Z1fIcLN3old3app1OE1EEvv"));
        assert!(same("@_Z1fRA3_KN3old1SES2_", "@_Z1fRA3_KN3old3app1SES3_"));
        // Digits after a nested name's `N`, not a substitution `SN10_`.
        assert!(same("@_ZTSN3old10_long_nameE", "@_ZTSN3old3app10_long_nameE"));
        let global = moved("", "app");
        let same = |a: &str, b: &str| compared(a, &global, true) == compared(b, &global, true);
        assert!(same("@_Z1fv", "@_ZN3app1fEv"));
        assert!(same("@x", "@_ZN3app1xE"));
        assert!(same("%struct.S", "%struct.app::S"));
        assert!(!same("@_Z1fi", "@_ZN3app1fEl"));
    }

    /// Two overloads whose names differ in the index of a substitution only.
    #[test]
    fn another_substitution_is_another_name() {
        for (a, b) in [
            ("@_Z1fN1a1XEN1b1YES0_", "@_Z1fN1a1XEN1b1YES2_"),
            ("@_ZN3old1fEN1a1XEN1b1YES1_", "@_ZN3old1fEN1a1XEN1b1YES3_"),
            ("@_Z1fIL1O2EEvv", "@_Z1fIL1O3EEvv"),
        ] {
            assert_ne!(one(a), one(b), "{a} {b}");
        }
    }

    #[test]
    fn a_name_moves_in_a_constraint_and_in_a_reflection() {
        for (a, b, other) in [
            (
                "@_Z1hIN3old1SEQ1CIT_EEiS2_",
                "@_Z1hIN3app1SEQ1CIT_EEiS2_",
                "@_Z1hIN3app1SEQ1DIT_EEiS2_",
            ),
            ("@_Z1hILDmfnN3old1sEiEEiv", "@_Z1hILDmfnN3app1sEiEEiv", "@_Z1hILDmfnN3app1sElEEiv"),
            ("@_Z1hILDmvrN3old1xEEEiv", "@_Z1hILDmvrN3app1xEEEiv", "@_Z1hILDmvrN3app1yEEEiv"),
            ("@_Z1hILDmtyN3old1SEEEiv", "@_Z1hILDmtyN3app1SEEEiv", "@_Z1hILDmtyN3new1SEEEiv"),
        ] {
            assert_eq!(one(a), one(b));
            assert_ne!(one(a), one(other));
        }
    }

    /// Only the path of the map is another: any other name stays, and so
    /// does an identifier like the map's in another place.
    #[test]
    fn no_other_namespace_is_left_out() {
        for (a, b) in [
            ("@_ZN1a1gEv", "@_ZN1b1gEv"),
            ("@_ZN1a1gEv", "@_Z1gv"),
            ("@_ZN3old1gEv", "@_Z1gv"),
            ("@_ZN1a3old1gEv", "@_ZN1a3app1gEv"),
            ("@_Z1fv", "@_ZN3app1fEv"),
            ("@x", "@_ZN3app1xE"),
            ("%struct.a::S", "%struct.b::S"),
            ("%struct.S", "%struct.app::S"),
        ] {
            assert_ne!(one(a), one(b), "{a} {b}");
        }
    }
}
