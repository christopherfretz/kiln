//! WP-6892: the outcome digest over pairs of programs (spec/sema.md
//! "Outcome digest"). Each directory of `tests/outcome/`, at the root of
//! the repository, holds a unit before and after an edit: the files
//! `before.cpp` and `after.cpp`, or the directories `before/` and `after/`
//! with the same layout, where the file `main` beside them names the main
//! file in each (`src/a.cpp`) and an optional file `args` holds the command
//! line (`-std=c++23` without it; relative paths are those of the side's
//! directory). A pair of directories may include system headers. It is
//! skipped, with a line printed, on a host that lacks one.
//!
//! The file `expect` says what the comparison must find:
//!
//! ```text
//! # a comment
//! rename old -> app            the map: this (or `rename old app`), or
//! move old -> app: Pt, f(int)  these declarations of a namespace, or
//! move old -> app              all of them, or
//! identity                     no name changes
//! stay Pt, detail::Q, f(char)  with a move: what does not move. It can be
//!                              any declaration of the namespace or of one
//!                              inside it, and a specialization whose
//!                              template moves, such as `Box<int>`
//! args -std=c++23              more command line
//! unit unknown                 the unit verdict: equal, equal-in-core,
//!                              unknown, different
//! unit refused StayInUnnamedNamespace   a rejected move instead of a verdict
//! different old::emit<int>     a row's verdict, by the entity's name, with
//! added app::put(int)          its parameters where the name is not enough
//! equal old::f
//! removed old::f
//! unknown NotCovered(class) A  an unknown row with its reason
//! equal-in-core old::g position name_text
//! live-on-one-side old::g      not compared, and the unit is different
//! not-live app::Box<int>       live on neither side
//! non-live-unequal 1           how many such pairs are known not to be
//!                              equal, without the line none
//! init-order different         the order the unit starts its variables in,
//!                              without the line equal
//! ```
//!
//! Every pair runs without the builtin-macro literal table and with it. A
//! line after `plain` holds only without the table, one after `table` only
//! with it (`table equal-in-core old::g position`).
//!
//! A pair is also compared from its end to its start, under the inverse of
//! the map. A move with stays can split a namespace: its inverse would
//! have to merge namespaces. Compare those sides in the forward map's
//! common key space in both orders.
//!
//! Of a pair whose unit is equal the LLVM IR is compared too, item by item
//! at `-O0`. In the names of the first side the map is applied to full
//! paths, and only to what moves: a rename to what is below the namespace, a
//! move to the declarations that it names, or to all but the ones that stay,
//! with what is in them. No other name is changed, none of the second side
//! is, and two symbols of one side must not get one name by that.
//!
//! A row that no line names must be equal, or live on neither side and not
//! compared; an `equal` line says that there is such a live row. In a pair
//! of directories a row of an entity written outside them, in a system
//! header, may be unknown. A name is the one before the edit; an added row
//! has only the one after it.
#![forbid(unsafe_code)]

#[path = "../../../xtask/outcome-diff/src/ir.rs"]
mod ir;
mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::outcome::{
    Comparison, Components, OutcomeMap, RowVerdict, UnitOutcome, UnitVerdict, UnknownReason,
    compare, unit_outcome,
};
use kiln_driver::templ_opts::stack_size_of;
use kiln_driver::{DeclIdentityMove, DeclIdentityMoveError, Io, NamespaceRename, SharedWriter};

/// The name map of an `expect` file.
#[derive(Clone, Debug)]
enum Map {
    Identity,
    Rename {
        from: String,
        to: String,
    },
    /// `names` is `None` for all of the namespace.
    Move {
        from: String,
        to: String,
        names: Option<Vec<String>>,
        stay: Vec<String>,
        /// The full names of what does not move because it was in `from`
        /// before the edit, for the way back.
        there: Vec<String>,
    },
}

impl Map {
    /// The map of the reversed edit; `before` is the side of the edit's
    /// own. What stayed is not in the namespace that moves back, and what
    /// was there already stays.
    fn inverse(&self, before: &Side) -> Option<Self> {
        Some(match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names, stay, there: _ } => {
                if !stay.is_empty() {
                    return None;
                }
                Self::Move {
                    from: to.clone(),
                    to: from.clone(),
                    names: names.clone(),
                    stay: Vec::new(),
                    there: before.target.clone(),
                }
            }
        })
    }
}

/// What a line says about the rows of one name.
#[derive(Debug)]
struct Line {
    verdict: String,
    name: String,
}

#[derive(Debug)]
struct Expect {
    map: Map,
    args: Vec<String>,
    unit: String,
    init_order: String,
    non_live_unequal: usize,
    lines: Vec<Line>,
}

/// `A -> B`, or `A B`.
fn arrow(text: &str) -> (String, String) {
    let (from, to) = text
        .split_once(" -> ")
        .or_else(|| text.split_once(' '))
        .unwrap_or_else(|| panic!("no two names in {text:?}"));
    (from.trim().to_owned(), to.trim().to_owned())
}

/// Splits at the commas outside parentheses and angle brackets.
fn names(text: &str) -> Vec<String> {
    let (mut out, mut depth) = (vec![String::new()], 0);
    for c in text.chars() {
        match c {
            '(' | '<' => depth += 1,
            ')' | '>' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out.iter().map(|s| s.trim().to_owned()).collect()
}

/// The length of the reason at the start of `text`: a word, with what it
/// holds in parentheses.
fn reason_len(text: &str) -> usize {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ' ' if depth == 0 => return i,
            _ => {}
        }
    }
    text.len()
}

fn row_line(word: &str, rest: &str) -> Line {
    let line = |verdict: String, name: &str| Line { verdict, name: name.trim().to_owned() };
    match word {
        "equal" | "different" | "added" | "removed" | "live-on-one-side" | "not-live" => {
            line(word.to_owned(), rest)
        }
        "unknown" => {
            let (reason, name) = rest.split_at(reason_len(rest));
            line(format!("unknown {reason}"), name)
        }
        "equal-in-core" => {
            let mut name = rest;
            let mut parts = Vec::new();
            while let Some((head, last)) = name.rsplit_once(' ')
                && ["position", "name_text", "spelled_text"].contains(&last)
            {
                parts.insert(0, last);
                name = head;
            }
            line(format!("equal-in-core {}", parts.join(" ")), name)
        }
        other => panic!("unknown line {other:?} {rest:?}"),
    }
}

/// The command-line flag that keeps the builtin-macro literal table.
const TABLE: &str = "-fkiln-builtin-literals";

/// `line` in the mode with the literal table or without it, if it holds
/// there.
fn in_mode(line: &str, table: bool) -> Option<&str> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "plain" => (!table).then_some(rest),
        "table" => table.then_some(rest),
        _ => Some(line),
    }
}

fn parse_expect(text: &str, table: bool) -> Expect {
    let mut e = Expect {
        map: Map::Identity,
        args: Vec::new(),
        unit: String::new(),
        init_order: "equal".to_owned(),
        non_live_unequal: 0,
        lines: Vec::new(),
    };
    let mut staying = Vec::new();
    if table {
        e.args.push(TABLE.to_owned());
    }
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    for l in lines.filter_map(|l| in_mode(l, table)) {
        let (word, rest) = l.split_once(' ').unwrap_or((l, ""));
        match word {
            "identity" => e.map = Map::Identity,
            "rename" => {
                let (from, to) = arrow(rest);
                e.map = Map::Rename { from, to };
            }
            "move" => {
                let (from, rest) = arrow(rest);
                let (to, list) = match rest.split_once(": ") {
                    Some((to, list)) => (to.trim().to_owned(), Some(names(list))),
                    None => (rest, None),
                };
                e.map = Map::Move { from, to, names: list, stay: Vec::new(), there: Vec::new() };
            }
            "stay" => staying.extend(names(rest)),
            "args" => e.args.extend(rest.split_whitespace().map(str::to_owned)),
            "unit" => rest.clone_into(&mut e.unit),
            "init-order" => rest.clone_into(&mut e.init_order),
            "non-live-unequal" => e.non_live_unequal = rest.parse().expect("a number"),
            _ => e.lines.push(row_line(word, rest)),
        }
    }
    if let Map::Move { from: _, to: _, names: _, stay, there: _ } = &mut e.map {
        *stay = staying;
    } else {
        assert!(staying.is_empty(), "`stay` without a move");
    }
    e
}

/// The outcome of one file and the names of its rows' entities.
#[derive(Debug)]
struct Side {
    outcome: UnitOutcome,
    names: BTreeMap<u32, String>,
    /// What the namespace a move goes to holds.
    target: Vec<String>,
    directory: Option<PathBuf>,
}

impl Side {
    /// Whether `d` is written outside the directory of the side.
    fn is_foreign(&self, d: DeclId) -> bool {
        let place = self.outcome.entity(d).and_then(|e| e.place.as_ref());
        self.directory.as_ref().is_some_and(|dir| {
            place.is_none_or(|p| {
                let file = Path::new(&*p.file);
                file.is_absolute() && !file.starts_with(dir)
            })
        })
    }
}

/// The name of an entity: whole scope, a class with its arguments, a
/// function with its parameters.
fn name_of(names: &AstNames<'_>, ast: &Ast, d: DeclId) -> String {
    let n = ast.decls.get(d);
    match (n.kind(), n.ty()) {
        (DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization | DeclKind::Enum, Some(t)) => {
            names.type_key(t)
        }
        _ => names.decl_key(d),
    }
}

/// Whether `text` names the entity whose full name is `full`: all of it, or
/// all before the parameters.
fn is_named(full: &str, text: &str) -> bool {
    let Some(rest) = full.strip_prefix(text) else { return false };
    let mut depth = 0;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return c == ')' && !rest[i + 1..].starts_with("::");
        }
    }
    rest.is_empty()
}

/// The declarations of a namespace that a move names, by the path of the
/// namespace.
struct Members<'a> {
    ast: &'a Ast,
    names: AstNames<'a>,
}

impl Members<'_> {
    fn is_namespace(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).kind() == DeclKind::Namespace
    }

    fn has_namespace(&self, path: &str) -> bool {
        self.firsts().any(|d| self.is_namespace(d) && self.names.decl_key(d) == path)
    }

    /// The path of the namespace that `d` is declared in.
    fn scope(&self, d: DeclId) -> Option<String> {
        let mut c = self.ast.decls.get(d).ctx()?;
        while [DeclKind::LinkageSpec, DeclKind::Export].contains(&self.ast.decls.get(c).kind()) {
            c = self.ast.decls.get(c).ctx()?;
        }
        self.is_namespace(c).then(|| self.names.decl_key(c))
    }

    /// What the namespace `scope` declares, specializations aside.
    fn of(&self, scope: &str) -> Vec<DeclId> {
        self.firsts()
            .filter(|&d| {
                let n = self.ast.decls.get(d);
                let entity = matches!(
                    n.kind(),
                    DeclKind::Namespace
                        | DeclKind::CXXRecord
                        | DeclKind::Enum
                        | DeclKind::Function
                        | DeclKind::Var
                        | DeclKind::Typedef
                        | DeclKind::TypeAlias
                        | DeclKind::ClassTemplate
                        | DeclKind::FunctionTemplate
                        | DeclKind::VarTemplate
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::Concept
                );
                entity
                    && self.ast.spec_info(d).is_none()
                    && self.scope(d).is_some_and(|s| s == scope)
            })
            .collect()
    }

    /// What is declared in the namespace `scope` and in those inside it,
    /// without the namespaces.
    fn below(&self, scope: &str) -> Vec<DeclId> {
        let (mut open, mut found) = (self.of(scope), Vec::new());
        while let Some(d) = open.pop() {
            if self.is_namespace(d) {
                open.extend(self.of(&self.names.decl_key(d)));
            } else {
                found.push(d);
            }
        }
        found
    }

    /// The names of [`Self::below`].
    fn held(&self, scope: &str) -> Vec<String> {
        let below = self.below(scope);
        below.into_iter().map(|d| name_of(&self.names, self.ast, d)).collect()
    }

    fn firsts(&self) -> impl Iterator<Item = DeclId> {
        self.ast.decls.ids().filter(|&d| self.ast.first(d) == d)
    }

    /// The declarations that `text` names from inside the namespace
    /// `from`: also specializations when it has arguments.
    fn named(&self, from: &str, text: &str) -> Vec<DeclId> {
        let found: Vec<DeclId> = self
            .firsts()
            .filter(|&d| {
                let in_from = self.scope(d).is_some_and(|s| {
                    s.strip_prefix(from).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                });
                let full = name_of(&self.names, self.ast, d);
                let own = full.strip_prefix(from).and_then(|s| s.strip_prefix("::"));
                in_from
                    && own.is_some_and(|own| {
                        is_named(own, text)
                            || self.ast.spec_info(d).is_none()
                                && own.strip_prefix(text).is_some_and(|r| r.starts_with('<'))
                    })
            })
            .collect();
        assert!(!found.is_empty(), "{text} in {from}");
        found
    }

    /// Select a namespace intact, including its unnamed members. Only a
    /// pre-existing destination requires selecting individual members:
    /// the move itself does not merge two namespaces.
    fn moved(
        &self,
        from: &str,
        to: &str,
        names: Option<&[String]>,
        stay: &[String],
        there: &[String],
    ) -> (Vec<DeclId>, Vec<DeclId>, Vec<DeclId>) {
        let exceptions = stay.iter().flat_map(|n| {
            let ids = self.named(from, n);
            let is_function = |&&d: &&DeclId| self.ast.decls.get(d).kind().is_function();
            assert!(ids.iter().filter(is_function).count() <= 1, "name one overload in stay {n}");
            ids
        });
        let (retained, mut plain): (Vec<_>, Vec<_>) = exceptions.partition(|&d| {
            self.ast.spec_info(d).is_some() || self.ast.partial_spec_info(d).is_some()
        });
        if !there.is_empty() {
            plain.extend(
                self.below(from)
                    .into_iter()
                    .filter(|&d| there.contains(&name_of(&self.names, self.ast, d))),
            );
        }
        let mut open = names.map_or_else(
            || {
                if !stay.is_empty() && !self.has_namespace(to) {
                    self.firsts()
                        .filter(|&d| self.is_namespace(d) && self.names.decl_key(d) == from)
                        .collect()
                } else {
                    self.of(from)
                }
            },
            |names| names.iter().flat_map(|n| self.named(from, n)).collect(),
        );
        let mut picked = Vec::new();
        let mut stays = Vec::new();
        while let Some(d) = open.pop() {
            if (names.is_none() || !there.is_empty()) && plain.contains(&d) {
                continue;
            }
            let path = self.names.decl_key(d);
            let inside = |&s: &DeclId| {
                self.scope(s).is_some_and(|s| {
                    s.strip_prefix(&path).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                })
            };
            let there = || format!("{to}{}", path.strip_prefix(from).unwrap());
            if self.is_namespace(d) && self.has_namespace(&there()) {
                open.extend(self.of(&path));
            } else {
                // An explicit list can also mention a stay that was
                // already left out. Only send actual exceptions to the
                // constructor, including any direct selection conflict.
                if self.is_namespace(d) {
                    stays.extend(plain.iter().copied().filter(inside));
                }
                if plain.contains(&d) {
                    stays.push(d);
                }
                picked.push(d);
            }
        }
        picked.sort_unstable();
        picked.dedup();
        (picked, stays, retained)
    }
}

fn outcome_of(fe: &FrontEnd<'_, '_>, map: &Map) -> Result<UnitOutcome, DeclIdentityMoveError> {
    let path = |s: &'static str| -> Vec<&'static str> { s.split("::").collect() };
    // The paths live as long as the test.
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    Ok(match map {
        Map::Identity => unit_outcome(fe, OutcomeMap::Identity),
        Map::Rename { from, to } => {
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            unit_outcome(fe, OutcomeMap::Namespace(rename))
        }
        Map::Move { from, to, names, stay, there } => {
            let members = Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) };
            let (picked, stays, retained) = members.moved(from, to, names.as_deref(), stay, there);
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            let m =
                DeclIdentityMove::with_stays(fe.ast, fe.sm, rename, &picked, &stays, &retained)?;
            unit_outcome(fe, OutcomeMap::Move(&m))
        }
    })
}

/// One side of a pair as a command line. Without a `directory` the main
/// file is an absolute path.
#[derive(Clone, Debug)]
struct Input {
    line: Vec<String>,
    directory: Option<PathBuf>,
}

/// The two inputs of the pair `dir`, whose `expect` file is `e`.
fn inputs(dir: &Path, e: &Expect) -> (Input, Input) {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let main = read("main");
    let args = match (&main, read("args")) {
        (Some(_), Some(args)) => args.split_whitespace().map(str::to_owned).collect(),
        (Some(_), None) => vec!["-std=c++23".to_owned()],
        (None, _) => vec!["-std=c++20".to_owned()],
    };
    let input = |name: &str| {
        let mut line = vec!["-fsyntax-only".to_owned()];
        line.extend(args.iter().chain(&e.args).cloned());
        let directory = main.is_some().then(|| dir.join(name));
        line.push(match &main {
            Some(main) => main.trim().to_owned(),
            None => dir.join(name).with_extension("cpp").to_str().unwrap().to_owned(),
        });
        Input { line, directory }
    };
    (input("before"), input("after"))
}

fn expect_of(dir: &Path) -> Expect {
    parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap(), false)
}

/// A system header that the host lacks: the pair says nothing here.
#[derive(Debug)]
struct Lacks(String);

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { out.extend(files(&p)) } else { out.push(p) }
    }
    out
}

/// The header the message says is not found, when a file of the side
/// includes it as `<...>` and no file of the side can be meant.
fn system_header(message: &str, dir: &Path) -> Option<String> {
    let name = message.strip_prefix('\'')?.split_once("' file not found")?.0;
    let files = files(dir);
    let written = format!("<{name}>");
    let included = files.iter().any(|f| {
        std::fs::read_to_string(f).unwrap().lines().any(|l| {
            let l = l.trim_start();
            l.starts_with('#') && l.contains("include") && l.contains(&written)
        })
    });
    (included && !files.iter().any(|f| f.ends_with(name))).then(|| name.to_owned())
}

fn side(input: &Input, map: &Map) -> Result<Side, Lacks> {
    Ok(try_side(input, map)?.unwrap_or_else(|e| panic!("the move is refused: {e:?}")))
}

fn try_side(input: &Input, map: &Map) -> Result<Result<Side, DeclIdentityMoveError>, Lacks> {
    let mut options = FrontEndOptions::default();
    options.working_directory.clone_from(&input.directory);
    // A closure's name holds its file's path.
    let main = Path::new(input.line.last().unwrap()).parent().unwrap();
    let dir = format!("{}/", input.directory.as_deref().unwrap_or(main).display());
    let report = run_front_end("kiln++", &input.line, options, |fe| {
        let outcome = outcome_of(fe, map)?;
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl).replace(&dir, "")))
            .collect();
        let target = match map {
            Map::Move { from: _, to, names: _, stay: _, there: _ } => {
                Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) }.held(to)
            }
            Map::Identity | Map::Rename { from: _, to: _ } => Vec::new(),
        };
        Ok(Side { outcome, names, target, directory: input.directory.clone() })
    })
    .unwrap();
    if let (Some(e), Some(dir)) = (&report.first_error, &input.directory)
        && let Some(header) = system_header(&e.message, dir)
    {
        return Err(Lacks(header));
    }
    assert_eq!(report.errors, 0, "{:?} in {input:?}", report.first_error);
    Ok(report.value.unwrap())
}

fn verdict_text(v: RowVerdict) -> String {
    match v {
        RowVerdict::Equal => "equal".to_owned(),
        RowVerdict::EqualInCore(Components { position, name_text, spelled_text }) => {
            let mut s = "equal-in-core".to_owned();
            for (differs, name) in
                [(position, "position"), (name_text, "name_text"), (spelled_text, "spelled_text")]
            {
                if differs {
                    let _ = write!(s, " {name}");
                }
            }
            s
        }
        RowVerdict::Different => "different".to_owned(),
        RowVerdict::Unknown(r) => format!("unknown {r}"),
        RowVerdict::Added => "added".to_owned(),
        RowVerdict::Removed => "removed".to_owned(),
        RowVerdict::LiveOnOneSide => "live-on-one-side".to_owned(),
        RowVerdict::NotCompared => "not-compared".to_owned(),
    }
}

const fn unit_text(v: UnitVerdict) -> &'static str {
    match v {
        UnitVerdict::Equal => "equal",
        UnitVerdict::EqualInCore => "equal-in-core",
        UnitVerdict::Unknown(_) => "unknown",
        UnitVerdict::Different => "different",
    }
}

/// The rows of a comparison as (name, verdict, live), sorted. `swap` reads
/// a comparison made in the other order.
fn rows(c: &Comparison, before: &Side, after: &Side, swap: bool) -> Vec<(String, String, bool)> {
    let mut out: Vec<_> = c
        .rows
        .iter()
        .map(|p| {
            let (b, a) = if swap { (p.after, p.before) } else { (p.before, p.after) };
            let name = match (b, a) {
                (Some(b), _) => &before.names[&b.index()],
                (None, Some(a)) => &after.names[&a.index()],
                (None, None) => unreachable!("a row of neither side"),
            };
            let verdict = match p.verdict {
                RowVerdict::Added if swap => RowVerdict::Removed,
                RowVerdict::Removed if swap => RowVerdict::Added,
                v => v,
            };
            (name.clone(), verdict_text(verdict), p.live)
        })
        .collect();
    out.sort();
    out
}

/// The names of the entities that `before` has from outside its directory.
fn foreign(before: &Side) -> BTreeSet<&str> {
    let rows = before.outcome.rows.values().chain(&before.outcome.unkeyed);
    rows.filter(|r| before.is_foreign(r.decl))
        .map(|r| before.names[&r.decl.index()].as_str())
        .collect()
}

/// What differs from the `expect` file, one line each.
fn check(
    e: &Expect,
    c: &Comparison,
    rows: &[(String, String, bool)],
    foreign: &BTreeSet<&str>,
) -> String {
    let mut wrong = String::new();
    let unit = c.unit;
    let order = verdict_text(c.init_order);
    if e.init_order != order {
        let _ = writeln!(wrong, "init-order {order}, expected {}", e.init_order);
    }
    if e.non_live_unequal != c.non_live_unequal {
        let _ = writeln!(wrong, "non-live-unequal {}", c.non_live_unequal);
    }
    if e.unit != unit_text(unit) {
        let _ = writeln!(wrong, "unit {} ({unit:?}), expected {}", unit_text(unit), e.unit);
    }
    let mut used = vec![false; e.lines.len()];
    for (name, verdict, live) in rows {
        let may_be_unknown = verdict.starts_with("unknown ") && foreign.contains(name.as_str());
        let as_found = may_be_unknown || verdict == "not-compared";
        let mut expected = if as_found { verdict } else { "equal" };
        for (l, used) in e.lines.iter().zip(&mut used).filter(|(l, _)| is_named(name, &l.name)) {
            *used = true;
            if l.verdict == "not-live" {
                expected = verdict;
                if *live {
                    let _ = writeln!(wrong, "live {name}");
                }
            } else {
                expected = &l.verdict;
            }
        }
        if expected != verdict {
            let _ = writeln!(wrong, "{verdict} {name}\n    expected {expected}");
        }
    }
    for (l, _) in e.lines.iter().zip(used).filter(|(_, used)| !used) {
        let _ = writeln!(wrong, "no row for: {} {}", l.verdict, l.name);
    }
    wrong
}

/// (P, P') as the file says, and (P', P) under the inverse map mirrored.
/// The reason of an unknown pair is the earlier side's, so the mirrored
/// one can carry another.
fn pair(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    let (p, q) = inputs(dir, e);
    if let Some(reason) = e.unit.strip_prefix("refused ") {
        assert!(e.lines.is_empty(), "a refused move has no rows");
        let error = try_side(&p, &e.map)?.expect_err("expected a refused move");
        eprintln!("{}: {error:?}", dir.display());
        assert!(
            matches!(
                (reason, error),
                ("StayInUnnamedNamespace", DeclIdentityMoveError::StayInUnnamedNamespace(_))
            ),
            "expected {reason}, got {error:?}"
        );
        side(&q, &Map::Identity)?;
        return Ok(String::new());
    }
    let (before, after) = (side(&p, &e.map)?, side(&q, &Map::Identity)?);
    let forward = compare(&before.outcome, &after.outcome);
    let found = rows(&forward, &before, &after, false);
    let mut wrong = check(e, &forward, &found, &foreign(&before));
    let (first, second) = if let Some(inverse) = e.map.inverse(&before) {
        (side(&q, &inverse)?, side(&p, &Map::Identity)?)
    } else {
        (after, before)
    };
    let backward = compare(&first.outcome, &second.outcome);
    let plain = |rows: Vec<(String, String, bool)>| -> Vec<(String, String, bool)> {
        let word = |v: String| if v.starts_with("unknown") { "unknown".to_owned() } else { v };
        rows.into_iter().map(|(n, v, l)| (n, word(v), l)).collect()
    };
    let mirrored = plain(rows(&backward, &second, &first, true));
    let found = plain(found);
    let same_unit = unit_text(backward.unit) == unit_text(forward.unit)
        && backward.init_order == forward.init_order
        && backward.non_live_unequal == forward.non_live_unequal;
    if !same_unit || mirrored != found {
        let _ = writeln!(wrong, "the other order: {:?}", backward.unit);
        for r in mirrored.iter().filter(|r| !found.contains(r)) {
            let _ = writeln!(wrong, "    only there: {r:?}");
        }
        for r in found.iter().filter(|r| !mirrored.contains(r)) {
            let _ = writeln!(wrong, "    only here: {r:?}");
        }
    }
    Ok(wrong)
}

/// (P, P) is equal wherever it is known, and two runs give the same bytes.
fn itself(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    let (p, _) = inputs(dir, e);
    let (one, two) = (side(&p, &Map::Identity)?, side(&p, &Map::Identity)?);
    let mut wrong = String::new();
    if one.outcome.to_bytes() != two.outcome.to_bytes() {
        let _ = writeln!(wrong, "two runs differ");
    }
    let c = compare(&one.outcome, &two.outcome);
    for (name, verdict, _) in rows(&c, &one, &two, false) {
        if !["equal", "not-compared"].contains(&verdict.as_str())
            && !verdict.starts_with("unknown ")
        {
            let _ = writeln!(wrong, "{verdict} {name}");
        }
    }
    if c.unit == UnitVerdict::Different {
        let _ = writeln!(wrong, "unit different");
    }
    Ok(wrong)
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The LLVM IR of a side at `-O0`, before any pass, without debug
/// information. The name of the side is not in it.
fn ir_of(input: &Input) -> Result<String, Lacks> {
    let (_, unit) = input.line.split_first().unwrap();
    let mut line: Vec<String> =
        ["-S", "-emit-llvm", "-O0", "-Xclang", "-disable-llvm-passes", "-w", "-o", "-"]
            .map(str::to_owned)
            .to_vec();
    if let Some(dir) = &input.directory {
        line.push(format!("-working-directory={}", dir.display()));
    }
    line.extend(unit.iter().cloned());
    let (out, err) = (Captured::default(), Captured::default());
    let status = std::thread::scope(|s| {
        let run = || {
            let io = Io {
                stdout: Box::new(out.clone()),
                stderr: SharedWriter::new(err.clone()),
                stdin: Box::new(std::io::empty()),
            };
            kiln_driver::run(&line, io)
        };
        let thread = std::thread::Builder::new().stack_size(stack_size_of(&line));
        thread.spawn_scoped(s, run).unwrap().join().unwrap()
    });
    let text = |c: &Captured| String::from_utf8_lossy(&c.0.lock().unwrap()).into_owned();
    if status != 0 {
        let message = text(&err);
        let lacks = message.lines().find_map(|l| {
            let (_, m) = l.split_once("error: ")?;
            system_header(m, input.directory.as_deref()?)
        });
        return lacks.map_or_else(|| panic!("no IR for {line:?}\n{message}"), |h| Err(Lacks(h)));
    }
    let main = Path::new(input.line.last().unwrap());
    let ir = text(&out);
    Ok(match &input.directory {
        Some(dir) => ir.replace(dir.to_str().unwrap(), "side"),
        None => ir.replace(main.file_name().unwrap().to_str().unwrap(), "side.cpp"),
    })
}

/// The unit of a pair that is equal has equal LLVM IR under the map. One
/// that is equal in core has a position or a spelling in its IR that
/// changed: it is not compared.
fn ir_agrees(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    if e.unit != "equal" {
        if e.unit == "equal-in-core" {
            let _ = writeln!(
                std::io::stderr(),
                "IR not compared: {} is equal in core only",
                dir.file_name().unwrap().display()
            );
        }
        return Ok(String::new());
    }
    let (p, q) = inputs(dir, e);
    Ok(ir_difference(&ir_of(&p)?, &ir_of(&q)?, &e.map))
}

/// What differs in two IR texts when the names of the first are changed as
/// the map says. Two symbols of one side that this gives one name could
/// stand for each other, so that is a difference too.
fn ir_difference(before: &str, after: &str, map: &Map) -> String {
    let (names, as_it_is) = path_map(map).map_or((ir::Names::Same, ir::Names::Same), |moved| {
        let same = ir::Moved(Rc::new(|path, _| path.to_owned()));
        (ir::Names::Moved(moved), ir::Names::Moved(same))
    });
    let (before, after) = (ir::items(before, &names), ir::items(after, &as_it_is));
    let mut out = String::new();
    for (side, items) in [("before", &before), ("after", &after)] {
        let mut by_name: BTreeMap<&str, &str> = BTreeMap::new();
        for i in items.iter().filter(|i| !i.unnamed && i.name.starts_with(['@', '$', '%'])) {
            if let Some(other) = by_name.insert(&i.compared_name, &i.name) {
                let _ = writeln!(out, "IR: {other} and {} are one name {side} the edit", i.name);
            }
        }
    }
    if let Some(d) = ir::difference(&before, &after) {
        let _ = writeln!(out, "IR: {d}");
    }
    out
}

/// What the map of an `expect` file makes of a full path in the IR of the
/// first side.
fn path_map(map: &Map) -> Option<ir::Moved> {
    let (from, to, names, stay) = match map {
        Map::Identity => return None,
        Map::Rename { from, to } => (from, to, None, &[][..]),
        Map::Move { from, to, names, stay, there: _ } => (from, to, names.as_deref(), &stay[..]),
    };
    assert!(!from.is_empty() && !to.is_empty(), "a map of the global namespace");
    let read = |list: &[String]| -> Vec<Named> {
        list.iter().flat_map(|text| Named::read(from, text)).collect()
    };
    let (names, stay) = (names.map(read), read(stay));
    let (from, to) = (from.clone(), to.clone());
    Some(ir::Moved(Rc::new(move |path, types| {
        let is_in = |list: &[Named]| list.iter().any(|n| n.holds(path, types));
        match ir::rest_below(path, &from) {
            Some(rest) if names.as_deref().is_none_or(is_in) && !is_in(&stay) => {
                format!("{to}{rest}")
            }
            Some(_) | None => path.to_owned(),
        }
    })))
}

/// A declaration that a move names, as a path of a mangled name.
#[derive(Debug)]
struct Named {
    path: String,
    /// The codes of the parameters' types, when the name has parameters.
    parameters: Option<String>,
}

impl Named {
    /// What `text` names in `from`. An operator with one symbol and two
    /// codes gives both. What cannot be told apart in a mangled name by this
    /// reading is refused: a guess could hide a difference.
    fn read(from: &str, text: &str) -> Vec<Self> {
        let text = text.replace("(anonymous namespace)", "_GLOBAL__N_1");
        let word = |s: &str| {
            !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        let (scope, last) = text.rsplit_once("::").map_or(("", &*text), |(s, l)| (s, l));
        let (last, parameters) = match last.split_once('(') {
            Some((name, list)) if word(name) && name != "operator" => {
                let list = list.strip_suffix(')').unwrap_or_else(|| panic!("{text:?}"));
                (name, Some(parameter_codes(list)))
            }
            Some(_) | None => (last, None),
        };
        let components = match last.strip_prefix("operator") {
            Some(symbol) if !word(last) => operator_codes(symbol),
            Some(_) | None => vec![last.to_owned()],
        };
        let read = scope.split("::").all(|c| scope.is_empty() || word(c))
            && components.iter().all(|c| word(c.trim_start_matches('\'')));
        assert!(read, "the IR check cannot read the name {text:?} of a move");
        let scope = if scope.is_empty() { from.to_owned() } else { format!("{from}::{scope}") };
        let one = |c| Self { path: format!("{scope}::{c}"), parameters: parameters.clone() };
        components.into_iter().map(one).collect()
    }

    /// Whether `path` is this declaration or in it; `types` are those of a
    /// function.
    fn holds(&self, path: &str, types: Option<&str>) -> bool {
        let Some(rest) = ir::rest_below(path, &self.path) else { return false };
        let Some(parameters) = &self.parameters else { return true };
        let plain = types.filter(|_| rest.is_empty() || rest.starts_with('['));
        plain.unwrap_or_else(|| panic!("the IR check cannot tell which overload {path} is of"))
            == parameters
    }
}

/// The codes of a parameter list of builtin types.
fn parameter_codes(list: &str) -> String {
    let code = |t: &str| match t {
        "" | "void" => "v",
        "bool" => "b",
        "char" => "c",
        "signed char" => "a",
        "unsigned char" => "h",
        "short" => "s",
        "unsigned short" => "t",
        "int" => "i",
        "unsigned int" => "j",
        "long" => "l",
        "unsigned long" => "m",
        "float" => "f",
        "double" => "d",
        other => panic!("the IR check cannot read the parameter type {other:?} of a move"),
    };
    list.split(',').map(|t| code(t.trim())).collect()
}

/// The components of a mangled name that `operator<symbol>` can be.
fn operator_codes(symbol: &str) -> Vec<String> {
    let codes: &[&str] = match symbol {
        "+" => &["pl", "ps"],
        "-" => &["mi", "ng"],
        "*" => &["ml", "de"],
        "&" => &["an", "ad"],
        "/" => &["dv"],
        "|" => &["or"],
        "<<" => &["ls"],
        ">>" => &["rs"],
        "==" => &["eq"],
        "!=" => &["ne"],
        "<" => &["lt"],
        ">" => &["gt"],
        "<=" => &["le"],
        ">=" => &["ge"],
        "<=>" => &["ss"],
        other => panic!("the IR check cannot read `operator{other}` of a move"),
    };
    codes.iter().map(|c| format!("'{c}")).collect()
}

fn pairs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    dirs
}

/// The exceptions apply only to the before/after verdicts. Self-comparison
/// and repeatability remain mandatory even for a listed pair.
fn not_yet(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in std::fs::read_to_string(root.join("not-yet.txt")).unwrap().lines() {
        let (name, reason) = line.split_once(" # ").expect("pair # reason");
        assert!(!reason.trim().is_empty(), "missing reason for {name}");
        assert!(names.insert(name.to_owned()), "duplicate {name} in not-yet.txt");
    }
    names
}

/// Whether a file of `dir` includes a header as `<...>` that is not in it.
fn needs_the_host(dir: &Path) -> bool {
    let files = files(dir);
    let includes = |f: &PathBuf| {
        std::fs::read_to_string(f).unwrap().lines().any(|l| {
            let name = l.trim_start().strip_prefix("#include <").and_then(|l| l.split_once('>'));
            name.is_some_and(|(name, _)| !files.iter().any(|f| f.ends_with(name)))
        })
    };
    files.iter().any(includes)
}

/// Runs every pair for both targets: what the compiler predeclares is not
/// the same, and no `expect` file says for which it is. The system headers
/// are the host's, and so is the target of a pair that includes them.
fn each(run: fn(&Path, &Expect) -> Result<String, Lacks>, check_expect: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    let dirs = pairs(&root);
    let listed = if check_expect { not_yet(&root) } else { BTreeSet::new() };
    let mut wrong = String::new();
    for name in &listed {
        if !dirs.iter().any(|d| d.file_name().unwrap() == name.as_str()) {
            let _ = writeln!(wrong, "no pair directory for {name} in not-yet.txt");
        }
    }
    let one = |target| for_target(target, &dirs, &listed, run, check_expect);
    std::thread::scope(|s| {
        let targets = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];
        for t in targets.map(|target| s.spawn(move || one(target))) {
            wrong.push_str(&t.join().unwrap());
        }
    });
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Runs every pair for `target`, without the literal table and with it, and
/// gives what is wrong. A pair gives its verdict when it does in both modes.
fn for_target(
    target: &str,
    dirs: &[PathBuf],
    listed: &BTreeSet<String>,
    run: fn(&Path, &Expect) -> Result<String, Lacks>,
    check_expect: bool,
) -> String {
    let mut wrong = String::new();
    let mut results = Vec::new();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(dir.join("expect")).unwrap();
        let pending = listed.contains(name);
        let (host, mut met) = (needs_the_host(dir), true);
        for (mode, table) in [("plain", false), ("table", true)] {
            let mut e = parse_expect(&text, table);
            if !host {
                e.args.push(format!("--target={target}"));
            }
            match caught(run, dir, &e) {
                Ok(w) if w.is_empty() => {}
                Ok(w) => {
                    met = false;
                    if pending {
                        eprintln!("== {name} {target} {mode} (not yet)\n{w}");
                    } else {
                        let _ = writeln!(wrong, "== {name} {target} {mode}\n{w}");
                    }
                }
                Err(Lacks(header)) => {
                    met = false;
                    let _ = writeln!(
                        std::io::stderr(),
                        "SKIPPED {name} {target} {mode}: the host lacks <{header}>"
                    );
                }
            }
        }
        if met && pending {
            let _ = writeln!(wrong, "{target}: remove {name} from not-yet.txt");
        }
        results.push((name, met, pending));
    }
    if check_expect {
        for (label, prefix) in [("real", "real"), ("all", "")] {
            let group = results.iter().filter(|(name, _, _)| name.starts_with(prefix));
            let total = group.clone().count();
            let passed = group.clone().filter(|(_, ok, _)| *ok).count();
            let pending = group.filter(|(_, _, listed)| *listed).count();
            let _ = writeln!(
                std::io::stderr(),
                "{target} {label} pairs: {passed} of {total} give their expected verdict ({pending} listed as not yet)"
            );
        }
    }
    assert!(results.iter().any(|(_, met, _)| *met));
    wrong
}

/// What `run` finds, or its panic.
fn caught(
    run: fn(&Path, &Expect) -> Result<String, Lacks>,
    dir: &Path,
    e: &Expect,
) -> Result<String, Lacks> {
    std::panic::catch_unwind(|| run(dir, e)).unwrap_or_else(|p| {
        let message = p
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| p.downcast_ref::<&str>().copied())
            .unwrap_or("non-string payload");
        Ok(format!("panic: {message}"))
    })
}

#[test]
fn every_pair_has_its_verdicts_in_both_orders() {
    each(pair, true);
}

#[test]
fn every_unit_equals_itself_and_two_runs_agree() {
    each(itself, false);
}

#[test]
fn every_equal_pair_has_equal_ir() {
    each(ir_agrees, false);
}

/// The IR check itself: a move of `old::k` that also exchanges two
/// functions of namespaces that the map does not name.
#[test]
fn the_ir_check_keeps_the_other_namespaces() {
    let s = scratch::scratch("outcome-pair-namespaces");
    let unit = |f: &str, k: &str, call: &str| {
        format!(
            "namespace a {{ inline int g() {{ return 1; }} }}\n\
             namespace b {{ inline int g() {{ return 2; }} }}\n\
             namespace old {{ inline int f() {{ return {f}; }} }}\n\
             namespace {k} {{ inline void k() {{}} }}\n\
             int use() {{ {call}::k(); return old::f(); }}\n"
        )
    };
    let expect = "move old -> app: k\nunit equal\n";
    let write = |f: &str| {
        let before = unit("a::g() - b::g()", "old", "old");
        let after = unit(f, "app", "app");
        write_pair(&s, &[("expect", expect), ("before.cpp", &before), ("after.cpp", &after)]);
        ir_agrees(&s, &expect_of(&s)).unwrap()
    };
    assert_eq!(write("a::g() - b::g()"), "");
    assert!(write("b::g() - a::g()").contains("@_ZN3old1fEv: "));
}

/// What the IR check says of a pair of these texts, and whether the digest
/// has the verdicts of `expect` for it.
fn ir_check(name: &str, expect: &str, before: &str, after: &str) -> (String, bool) {
    let s = scratch::scratch(name);
    write_pair(&s, &[("expect", expect), ("before.cpp", before), ("after.cpp", after)]);
    let e = expect_of(&s);
    (ir_agrees(&s, &e).unwrap(), pair(&s, &e).unwrap().is_empty())
}

/// A move with a list of names moves those. What the edit makes of another
/// name of the two namespaces is a difference, and one that stays is none.
#[test]
fn the_ir_check_moves_only_the_names_of_a_list() {
    // `k` moves, and `use` names another entity: `old`'s, then `app`'s.
    let retargeted = |app: &str, old: &str, use_of: &str| {
        let unit = |k: &str, of: &str| {
            format!(
                "namespace app {{ {app} }}\nnamespace old {{ {old} }}\n\
                 namespace {k} {{ inline void k() {{}} }}\n{}\n",
                use_of.replace("K", k).replace("OF", of)
            )
        };
        (unit("old", "old"), unit("app", "app"))
    };
    let expect = "move old -> app: k\nunit equal\n";
    for (what, declared, use_of, symbol) in [
        ("call", "int g();", "int use() { K::k(); return OF::g(); }", "1gEv"),
        ("variable", "extern int v;", "int use() { K::k(); return OF::v; }", "1vE"),
        ("parameter", "struct S;", "void use(OF::S*) { K::k(); }", "@_Z3useP"),
        ("type", "struct S { int i; };", "OF::S s; void use() { K::k(); }", "::S"),
    ] {
        let (before, after) = retargeted(declared, declared, use_of);
        let (found, as_expected) = ir_check("outcome-pair-list", expect, &before, &after);
        assert!(found.starts_with("IR: ") && found.contains(symbol), "{what}: {found}");
        assert!(!as_expected, "{what}: the digest says equal");
    }
    // Both namespaces keep an `f`, and only `k` moves.
    let unit = |k: &str| {
        format!(
            "namespace old {{ inline int f() {{ return 1; }} }}\n\
             namespace app {{ inline int f() {{ return 2; }} }}\n\
             namespace {k} {{ inline void k() {{ static int n; ++n; }} }}\n\
             int use() {{ {k}::k(); return old::f() - app::f(); }}\n"
        )
    };
    let kept = ir_check("outcome-pair-list", expect, &unit("old"), &unit("app"));
    assert_eq!(kept, (String::new(), true));
    let crossed = unit("app").replace("old::f() - app::f()", "app::f() - old::f()");
    let (found, as_expected) = ir_check("outcome-pair-list", expect, &unit("old"), &crossed);
    assert!(found.contains("@_Z3usev: ") && !as_expected, "{found}");
}

/// A rename changes the prefix of a full path: a component of the same name
/// in another namespace is another one, whatever the lengths are.
#[test]
fn the_ir_check_renames_a_full_path() {
    for to in ["app", "newer"] {
        let unit = |a: &str, b: &str| {
            format!(
                "namespace a {{ namespace {a} {{ inline void k() {{}} }} }}\n\
                 namespace b {{ namespace old {{ int g(); }} namespace {to} {{ int g(); }} }}\n\
                 int use() {{ a::{a}::k(); return b::{b}::g(); }}\n"
            )
        };
        let expect = format!("rename a::old -> a::{to}\nunit equal\n");
        let check = |b| ir_check("outcome-pair-path", &expect, &unit("old", "old"), &unit(to, b));
        assert_eq!(check("old"), (String::new(), true), "{to}");
        let (found, as_expected) = check(to);
        assert!(found.contains("@_Z3usev: ") && !as_expected, "{to}: {found}");
    }
}

/// What a move leaves behind keeps its path, also one overload of several
/// and one in a nested namespace.
#[test]
fn the_ir_check_keeps_what_stays() {
    for (stay, declared, call, symbol) in [
        ("g", "int g();", "g()", "1gEv"),
        ("f(char)", "int f(char); int f(int);", "f('a')", "1fEc"),
        ("in::g()", "namespace in { int g(); }", "in::g()", "2in1gEv"),
    ] {
        let unit = |k: &str, of: &str| {
            format!(
                "namespace old {{ {declared} }}\nnamespace app {{ {declared} }}\n\
                 namespace {k} {{ inline void k() {{}} }}\n\
                 int use() {{ {k}::k(); return {of}::{call}; }}\n"
            )
        };
        let expect = format!("move old -> app\nstay {stay}\nunit equal\n");
        let s = scratch::scratch("outcome-pair-stays");
        let check = |of: &str| {
            let (before, after) = (unit("old", "old"), unit("app", of));
            write_pair(&s, &[("expect", &expect), ("before.cpp", &before), ("after.cpp", &after)]);
            ir_agrees(&s, &expect_of(&s)).unwrap()
        };
        assert_eq!(check("old"), "", "{stay}");
        let found = check("app");
        assert!(found.starts_with("IR: ") && found.contains(symbol), "{stay}: {found}");
    }
}

/// A name that the check cannot read or place is an error, not a guess.
#[test]
fn the_ir_check_refuses_a_name_it_cannot_read() {
    let map = |stay: &str| Map::Move {
        from: "old".to_owned(),
        to: "app".to_owned(),
        names: None,
        stay: vec![stay.to_owned()],
        there: Vec::new(),
    };
    let refused = |stay: &str, ir: &str| {
        let run = || ir_difference(ir, ir, &map(stay));
        std::panic::catch_unwind(run).is_err()
    };
    let plain = "declare void @_ZN3old1fEc()\n";
    for stay in ["Box<int>", "f(Box)", "operator()", "f(char", ""] {
        assert!(refused(stay, plain), "{stay}");
    }
    assert!(!refused("f(char)", plain));
    // The parameters of a template's specialization follow its result, and
    // a type has none.
    assert!(refused("f(char)", "declare void @_ZN3old1fIiEEvc()\n"));
    assert!(refused("f(char)", "%\"struct.old::f\" = type { i8 }\n"));
}

#[test]
fn the_ir_check_refuses_two_symbols_with_one_name() {
    let ir = "define void @_ZN3old1fEv() {\n  ret void\n}\n\
              define void @_ZN3app1fEv() {\n  ret void\n}\n";
    let map = |to: &str| Map::Move {
        from: "old".to_owned(),
        to: to.to_owned(),
        names: None,
        stay: Vec::new(),
        there: Vec::new(),
    };
    assert_eq!(ir_difference(ir, &ir.replace("3old", "5other"), &map("other")), "");
    let one = "@_ZN3old1fEv and @_ZN3app1fEv are one name before the edit";
    assert!(ir_difference(ir, ir, &map("app")).contains(one));
    let rename = Map::Rename { from: "old".to_owned(), to: "app".to_owned() };
    assert!(ir_difference(ir, ir, &rename).contains("are one name before the edit"));
}

/// Writes the files of a pair of directories.
fn write_pair(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

/// A pair is skipped for a system header that the host lacks, and for no
/// other header.
#[test]
fn a_pair_without_its_system_header_is_skipped() {
    let s = scratch::scratch("outcome-pair-lacks");
    let text = "#include <no-host-has-this.h>\nint f() { return 1; }\n";
    let expect = "identity\nunit equal\n";
    let pair_of = |text| {
        [("main", "a.cpp"), ("expect", expect), ("before/a.cpp", text), ("after/a.cpp", text)]
    };
    write_pair(&s, &pair_of(text));
    assert_eq!(pair(&s, &expect_of(&s)).unwrap_err().0, "no-host-has-this.h");
    // The pair's own mistake: a header it has, in a place not searched.
    write_pair(&s, &[("before/ro/no-host-has-this.h", "")]);
    assert!(std::panic::catch_unwind(|| pair(&s, &expect_of(&s))).is_err());
    let own = "#include \"no-host-has-this-either.h\"\nint f() { return 1; }\n";
    write_pair(&s, &pair_of(own));
    assert!(std::panic::catch_unwind(|| pair(&s, &expect_of(&s))).is_err());
}

/// A specialization that stays keeps its name under the map, so it has no
/// partner where the template moved with it.
#[test]
fn a_move_can_leave_a_specialization_behind() {
    let s = scratch::scratch("outcome-pair-stay");
    let text = "namespace old { template<class T> int size(T v) { return v; } }\n\
                int one() { return old::size(1); }\nint two() { return old::size('c'); }\n";
    let after = text.replace("old", "app");
    let files = [("main", "a.cpp"), ("before/a.cpp", text), ("after/a.cpp", &after)];
    write_pair(&s, &files);
    write_pair(&s, &[("expect", "move old -> app: size\nunit equal\n")]);
    assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "");
    let expect = "move old -> app: size\nstay size<int>\nunit different\ndifferent one\n\
                  removed old::size<int>\nadded app::size<int>\n";
    write_pair(&s, &[("expect", expect)]);
    assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "");
}

/// Plain declarations can stay while the rest of their namespace moves,
/// also one inside a nested namespace.
#[test]
fn a_move_can_leave_plain_declarations_behind() {
    let s = scratch::scratch("outcome-pair-stay-plain");
    let text = "namespace old {\nstruct Stays { int a; };\nstruct Moves { int b; };\n\
                int f(Stays s) { return s.a; }\nint f(Moves m) { return m.b; }\n\
                namespace detail { int g() { return 1; } int h() { return 2; } }\n}\n\
                int use(old::Stays s, old::Moves m) \
                { return old::f(s) + old::f(m) + old::detail::g() + old::detail::h(); }\n";
    let after = "namespace old {\nstruct Stays { int a; };\n\
                 namespace detail { int g() { return 1; } }\n}\n\
                 namespace app {\nstruct Moves { int b; };\n\
                 int f(old::Stays s) { return s.a; }\nint f(Moves m) { return m.b; }\n\
                 namespace detail { int h() { return 2; } }\n}\n\
                 int use(old::Stays s, app::Moves m) \
                 { return app::f(s) + app::f(m) + old::detail::g() + app::detail::h(); }\n";
    write_pair(&s, &[("main", "a.cpp"), ("before/a.cpp", text), ("after/a.cpp", after)]);
    let rows = "unit equal\nequal old::Stays\nequal old::Moves\n";
    for (map, rows) in [
        ("move old -> app\nstay Stays, detail::g", rows),
        ("move old -> app: Moves, f, detail::h\nstay Stays", rows),
        ("move old -> app: Moves, f, detail\nstay detail::g()", rows),
    ] {
        write_pair(&s, &[("expect", &format!("{map}\n{rows}"))]);
        assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "", "{map}");
    }
}

const COMMON: &str = "
struct A { int x; int y; A(int); ~A(); int m(); static int s; };
struct B { virtual int v(); };
struct D : B { int v() override; };
struct R { int *begin(); int *end(); };
enum E { e0, e1 = 4 };
void g(int); void g(long); int h(int); extern int n; extern long l; void *p();
template<int N> int t() { return N; }
";

/// The file `p` as an input, in C++20 unless `args` say otherwise.
fn alone(p: &Path, args: &[&str]) -> Input {
    let line = [&["-fsyntax-only", "-std=c++20"], args, &[p.to_str().unwrap()]].concat();
    Input { line: line.into_iter().map(str::to_owned).collect(), directory: None }
}

/// The verdict on the row of `f` in two units that share [`COMMON`].
fn verdicts(cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    verdicts_of("f", cases)
}

/// The same for the row of `entity`.
fn verdicts_of(entity: &str, cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    let dir = scratch::scratch("outcome-pairs");
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{COMMON}{text}\n")).unwrap();
        side(&alone(&p, &["-Wno-everything"]), &Map::Identity).unwrap()
    };
    cases
        .iter()
        .map(|(before, after)| {
            let (b, a) = (write("before.cpp", before), write("after.cpp", after));
            let c = compare(&b.outcome, &a.outcome);
            let is_it = |d: DeclId| is_named(&b.names[&d.index()], entity);
            let row = c.rows.iter().find(|r| r.before.is_some_and(is_it));
            row.unwrap_or_else(|| panic!("no row of {entity} in {before}")).verdict
        })
        .collect()
}

fn all_are(cases: &[(&str, &str)], wanted: RowVerdict) {
    all_of("f", cases, wanted);
}

fn all_of(entity: &str, cases: &[(&str, &str)], wanted: RowVerdict) {
    let mut wrong = String::new();
    for ((b, a), v) in cases.iter().zip(verdicts_of(entity, cases)) {
        if v != wanted {
            let _ = writeln!(wrong, "{v:?}\n    {b}\n    {a}");
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// One fact of a function changes and its row is different.
#[test]
fn a_changed_fact_changes_the_row() {
    all_are(
        &[
            ("void f() { g(1); }", "void f() { g(2); }"),
            ("void f() { g(1); }", "void f() { g(1L); }"),
            ("void f() { g(n); }", "void f() { g(l); }"),
            ("void f() { ; }", "void f() { ; ; }"),
            ("void f() { { g(1); } g(2); }", "void f() { { g(1); g(2); } }"),
            ("int f(int a, int b) { return a; }", "int f(int a, int b) { return b; }"),
            ("int f(int a, int b) { return a - b; }", "int f(int a, int b) { return b - a; }"),
            ("int f(int a) { return a + 1; }", "int f(int a) { return a - 1; }"),
            ("int f(int a) { return ++a; }", "int f(int a) { return a++; }"),
            ("int f(int a) { return -a; }", "int f(int a) { return ~a; }"),
            ("bool f() { return true; }", "bool f() { return false; }"),
            ("int f(int a) { if (a) g(1); }", "int f(int a) { if (a) g(1); else g(1); }"),
            ("void f(int a) { if (a) g(1); g(2); }", "void f(int a) { if (a) { g(1); g(2); } }"),
            ("void f() { if constexpr (true) g(1); }", "void f() { if (true) g(1); }"),
            ("void f(int a) { while (a) g(1); }", "void f(int a) { do g(1); while (a); }"),
            ("void f(int a) { for (; a;) g(1); }", "void f(int a) { for (; a; --a) g(1); }"),
            ("void f(int a) { for (; a;) break; }", "void f(int a) { for (; a;) continue; }"),
            (
                "void f(int a) { switch (a) { case 1: g(1); } }",
                "void f(int a) { switch (a) { case 2: g(1); } }",
            ),
            (
                "void f(int a) { switch (a) { case 1: g(1); } }",
                "void f(int a) { switch (a) { default: g(1); } }",
            ),
            (
                "void f(int a) { switch (a) { case 1 ... 3: g(1); } }",
                "void f(int a) { switch (a) { case 1 ... 4: g(1); } }",
            ),
            ("void f() { a: g(1); b: g(2); goto a; }", "void f() { a: g(1); b: g(2); goto b; }"),
            ("void f(R &r) { for (int i : r) g(i); }", "void f(R &r) { for (long i : r) g(i); }"),
            (
                "void f() { try { g(1); } catch (int) {} }",
                "void f() { try { g(1); } catch (long) {} }",
            ),
            (
                "void f() { try { g(1); } catch (int) {} }",
                "void f() { try { g(1); } catch (...) {} }",
            ),
            ("void f() { throw 1; }", "void f() { throw; }"),
            ("void f() { asm(\"nop\"); }", "void f() { asm(\"hlt\"); }"),
            ("void f() { asm(\"nop\"); }", "void f() { asm volatile(\"nop\" : ); }"),
            (
                "void f(int a) { asm(\"\" : \"=r\"(a)); }",
                "void f(int a) { asm(\"\" : \"=m\"(a)); }",
            ),
            ("void f() { asm(\"\" : : : \"memory\"); }", "void f() { asm(\"\" : : : \"cc\"); }"),
            ("void f() { int a = 1; }", "void f() { long a = 1; }"),
            ("void f() { int a; }", "void f() { int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { static int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { const int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { alignas(16) int a = 1; }"),
            ("void f() { alignas(8) int a = 1; }", "void f() { alignas(16) int a = 1; }"),
            ("void f() { A a(1); }", "void f() { A(1); }"),
            ("void f(A &a) { g(a.x); }", "void f(A &a) { g(a.y); }"),
            ("void f(A *a) { a->m(); }", "void f(A *a) { a->x; }"),
            ("int f(D &d) { return d.v(); }", "int f(D &d) { return d.D::v(); }"),
            ("int f(D &d) { return d.v(); }", "int f(D &d) { return d.B::v(); }"),
            ("int f() { return e0; }", "int f() { return e1; }"),
            ("int f() { return t<1>(); }", "int f() { return t<2>(); }"),
            ("void f(A *a) { delete a; }", "void f(A *a) { ::delete a; }"),
            ("void f(A *a) { delete a; }", "void f(A *a) { delete[] a; }"),
            (
                "unsigned long f() { return sizeof(int); }",
                "unsigned long f() { return sizeof(long); }",
            ),
            (
                "unsigned long f() { return sizeof(int); }",
                "unsigned long f() { return alignof(int); }",
            ),
            ("unsigned long f() { return sizeof n; }", "unsigned long f() { return sizeof l; }"),
            ("bool f() { return noexcept(h(1)); }", "bool f() { return noexcept(1); }"),
            (
                "bool f() { return __is_same(int, int); }",
                "bool f() { return __is_same(int, long); }",
            ),
            ("bool f() { return requires { h(1); }; }", "bool f() { return !requires { h(1); }; }"),
            ("int f(long a) { return (int)a; }", "int f(long a) { return (short)a; }"),
            ("void *f(int *a) { return a; }", "void *f(int *a) { return a + 1; }"),
            ("int f(int *a) { return a[1]; }", "int f(int *a) { return a[2]; }"),
            ("void f() { [[likely]] g(1); }", "void f() { [[unlikely]] g(1); }"),
            ("int f(int a) { return a ?: 1; }", "int f(int a) { return a ?: 2; }"),
        ],
        RowVerdict::Different,
    );
}

/// So does a specifier or an attribute of the function.
#[test]
fn a_changed_specifier_changes_the_row() {
    all_are(
        &[
            ("int f(int a) { return a; }", "int f(int a) noexcept { return a; }"),
            ("int f(int a) { return a; }", "[[noreturn]] int f(int a) { return a; }"),
            ("int f(int a) { return a; }", "__attribute__((noinline)) int f(int a) { return a; }"),
            (
                "__attribute__((aligned(16))) void f() {}",
                "__attribute__((aligned(32))) void f() {}",
            ),
            ("__attribute__((visibility(\"hidden\"))) void f() {}", "void f() {}"),
            ("void f() {}", "void f() asm(\"other\"); void f() {}"),
        ],
        RowVerdict::Different,
    );
}

/// So does the text of an attribute.
#[test]
fn a_changed_annotation_changes_the_row() {
    all_are(
        &[(
            "__attribute__((annotate(\"a\"))) void f() {}",
            "__attribute__((annotate(\"b\"))) void f() {}",
        )],
        RowVerdict::Different,
    );
}

/// How a function is emitted is in its row.
#[test]
fn a_changed_emission_changes_the_row() {
    let f = |s: &str| format!("{s} int f(int a) {{ return a; }} int g1() {{ return f(1); }}");
    let plain = f("");
    let texts = ["inline", "constexpr"].map(f);
    all_are(&texts.each_ref().map(|t| (plain.as_str(), t.as_str())), RowVerdict::Different);
}

/// One fact of a class changes and its row is different. Every class is
/// live by `f`.
#[test]
fn a_changed_fact_changes_the_class_row() {
    let live = |s: &str| format!("{s} int f(C &c) {{ return sizeof(c); }}");
    let cases = [
        ("struct C { int x; };", "struct C { long x; };"),
        ("struct C { int x; };", "struct C { int y; };"),
        ("struct C { int x, y; };", "struct C { int y, x; };"),
        ("struct C { int x; };", "class C { public: int x; };"),
        ("struct C { int x; };", "struct C { mutable int x; };"),
        ("struct C { int x : 3; };", "struct C { int x : 4; };"),
        ("struct C { int x : 3; };", "struct C { int x; };"),
        ("struct C { int : 3; int x; };", "struct C { int : 0; int x; };"),
        ("struct C { int x; };", "struct alignas(16) C { int x; };"),
        ("struct C { alignas(8) int x; };", "struct C { alignas(16) int x; };"),
        ("struct C { char a; int x; };", "struct __attribute__((packed)) C { char a; int x; };"),
        ("struct C { char a; int x; };", "#pragma pack(2)\nstruct C { char a; int x; };"),
        (
            "struct M {}; struct C { M m; int x; };",
            "struct M {}; struct C { [[no_unique_address]] M m; int x; };",
        ),
        ("struct C { int x; };", "struct C { int x = 1; };"),
        ("struct C { union { int x; long y; }; };", "struct C { union { int x; short y; }; };"),
        ("struct C { union { int x; long y; }; };", "struct C { struct { int x; long y; }; };"),
        ("struct C : B {};", "struct C : virtual B {};"),
        ("struct C : B {};", "struct C : private B {};"),
        ("struct M {}; struct C : B, M {};", "struct M {}; struct C : M, B {};"),
        ("struct C { ~C(); };", "struct C { virtual ~C(); };"),
        ("struct C { ~C(); };", "struct C { ~C() = default; };"),
        ("struct C { C(const C &); };", "struct C { C(const C &) = delete; };"),
        ("struct C { C(const C &); };", "struct C { C(const C &) noexcept; };"),
        ("struct C { C(); };", "struct C { template<class T> C(T); C(); };"),
        ("struct C : B { int v(); };", "struct C : B { int v() final; };"),
        ("struct C : B { int v(); };", "struct C : B { int v(int); };"),
        // `C::v` overrides one function in both, and only which one differs.
        (
            "struct P { virtual int a(); virtual int v(); }; struct Q { virtual int b(); int v(); };
             struct C : P, Q { int v(); };",
            "struct P { virtual int a(); int v(); }; struct Q { virtual int b(); virtual int v(); };
             struct C : P, Q { int v(); };",
        ),
        ("struct C { virtual int w(); };", "struct C { virtual int w() = 0; };"),
        ("struct C { virtual int w(); int z(); };", "struct C { virtual int w(), z(); };"),
        ("struct C { virtual int w(); };", "struct C { virtual int w() noexcept; };"),
        ("struct C { int w(); };", "struct C { static int w(); };"),
        ("struct C { int x; };", "struct C final { int x; };"),
    ];
    let texts = cases.map(|(b, a)| (live(b), live(a)));
    let cases: Vec<_> = texts.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_of("C", &cases, RowVerdict::Different);
}

/// What sema completes on demand, and what says nothing about objects of
/// the class, is not in its row.
#[test]
fn a_use_of_a_class_does_not_change_its_row() {
    let live = |s: &str| format!("{s} int f(C &c) {{ return sizeof(c); }}");
    let cases = [
        ("struct C { int x; };", "struct C { int x; }; void g1(C c) { C d = c; d = c; }"),
        (
            "struct C { template<class T> void t(T) noexcept(sizeof(T) > 1); };",
            "struct C { template<class T> void t(T) noexcept(sizeof(T) > 1); };\
             bool b1 = noexcept(C().t(1));",
        ),
        (
            "template<class T> struct Q { void m() noexcept(T(1)); }; using C = Q<int>;",
            "template<class T> struct Q { void m() noexcept(T(1)); }; using C = Q<int>;\
             bool b1 = noexcept(C().m());",
        ),
        ("struct C { int x; };", "struct C { int x; typedef int T; friend void g(int); };"),
        ("struct C { int x; };", "struct C;\nstruct C { public: int x; };"),
    ];
    let texts = cases.map(|(b, a)| (live(b), live(a)));
    let cases: Vec<_> = texts.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    let (instance, plain): (Vec<_>, Vec<_>) =
        cases.into_iter().partition(|(b, _)| b.contains("struct Q"));
    all_of("C", &plain, RowVerdict::Equal);
    all_of("Q<int>", &instance, RowVerdict::Equal);
}

/// The same for an enumeration and a variable.
#[test]
fn a_changed_fact_changes_the_other_rows() {
    let cases = [
        ("enum F { k0, k1 };", "enum F { k0, k1 = 5 };"),
        ("enum F { k0, k1 };", "enum F { k0, k2 };"),
        ("enum F { k0, k1 };", "enum F : int { k0, k1 };"),
        ("enum F : int { k0, k1 };", "enum F : char { k0, k1 };"),
        ("enum F : int { k0, k1 };", "enum class F : int { k0, k1 };"),
        ("enum F : int;", "enum F : char;"),
    ];
    let texts =
        cases.map(|(b, a)| [b, a].map(|s| format!("{s} int f(F *e) {{ return e != nullptr; }}")));
    let cases: Vec<_> = texts.iter().map(|[b, a]| (b.as_str(), a.as_str())).collect();
    all_of("F", &cases, RowVerdict::Different);
    all_of(
        "v",
        &[
            ("int v = 1;", "int v = 2;"),
            ("int v = 1;", "long v = 1;"),
            ("int v = 1;", "int v;"),
            ("int v = 1;", "thread_local int v = 1;"),
            ("int v;", "thread_local int v;"),
            ("int v = 1;", "constinit int v = 1;"),
            ("int v = 1;", "alignas(16) int v = 1;"),
            ("int v = 1;", "__attribute__((section(\"s\"))) int v = 1;"),
            ("int v = 1;", "extern int v asm(\"w\"); int v = 1;"),
            ("int v = 1;", "__attribute__((weak)) int v = 1;"),
            ("int v = 1;", "__attribute__((visibility(\"hidden\"))) int v = 1;"),
            ("int v = h(1);", "int v = h(2);"),
            ("extern const int v; const int v = 1;", "extern const int v; const int v = 2;"),
            ("extern int v; int f() { return v; }", "extern long v; int f() { return v; }"),
            (
                "extern int v; int f() { return v; }",
                "extern thread_local int v; int f() { return v; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The same for a function without a definition and for a default member
/// initializer.
#[test]
fn a_changed_fact_changes_a_declared_row() {
    all_of(
        "u",
        &[
            ("int u(); int f() { return u(); }", "int u() noexcept; int f() { return u(); }"),
            ("int u(); int f() { return u(); }", "[[noreturn]] int u(); int f() { return u(); }"),
            (
                "int u(); int f() { return u(); }",
                "int u() __attribute__((pure)); int f() { return u(); }",
            ),
            ("int u(); int f() { return u(); }", "int u() asm(\"w\"); int f() { return u(); }"),
            ("int u(int); int f() { return u(1); }", "int u(int = 2); int f() { return u(1); }"),
        ],
        RowVerdict::Different,
    );
    all_of(
        "S::m",
        &[(
            "struct S { int m = 1; }; int f(S &s) { return s.m; }",
            "struct S { int m = 2; }; int f(S &s) { return s.m; }",
        )],
        RowVerdict::Different,
    );
}

/// What the row of `x` says when it is not in the unit's code.
#[test]
fn a_row_is_live_when_the_unit_can_emit_it_or_refers_to_it() {
    let not_live = |s: &'static str| (s, s);
    all_of(
        "x",
        &[
            not_live("inline int x() { return 1; }"),
            not_live("inline int x() { return 1; } int f() { return sizeof(x()); }"),
            not_live("static_assert(sizeof(int)); inline int x = 1;"),
            not_live("struct x { int m(); };"),
            not_live("inline int x() { return 1; } void f() { if constexpr (false) x(); }"),
            not_live("inline int x() { return 1; } void f() { if constexpr (true); else x(); }"),
            not_live(
                "struct Q { int m() { return x(); } static inline int x() { return 1; } };\
                      inline int x() { return 1; } int f(Q &q) { return sizeof(q); }",
            ),
        ],
        RowVerdict::NotCompared,
    );
    let live = |s: &'static str| (s, s);
    all_of(
        "x",
        &[
            live("int x() { return 1; }"),
            live("__attribute__((used)) inline int x() { return 1; }"),
            live("inline int x() { return 1; } int f() { return x(); }"),
            live("inline int x() { return 1; } int n1 = x();"),
            live("int x;"),
            live("thread_local int x;"),
            live("struct Q { static int m; }; int x = 1, Q::m = x;"),
            live("inline int x() { return 1; } int f() { static int s = x(); return s; }"),
            live("inline int x() { return 1; } void f() { if constexpr (true) x(); else g(1); }"),
            live("inline int x() { return 1; } void f() { if (false) x(); }"),
            live(
                "inline int x() { return 1; } constexpr int c() { if consteval { return x(); }\
                  return 2; } int f() { return c(); }",
            ),
            live("inline int x = h(1);"),
            live("int o; extern int x __attribute__((alias(\"o\")));"),
            live("extern \"C\" int o() { return 1; } int x() __attribute__((alias(\"o\")));"),
            live("inline int x = 1; extern int o __attribute__((alias(\"x\")));"),
            live("__attribute__((cpu_specific(generic))) void x() {}"),
            live("inline int x = 1; int f() { return x; }"),
            live("struct x { int m; }; int f(x *(*p)[2]) { return 1; }"),
            live("struct x { int m; }; struct Q { x a[2]; }; Q q1;"),
            live("struct x { virtual int m(); }; int x::m() { return 1; }"),
            live(
                "inline int x() { return 1; } struct Q { virtual int m() { return x(); } };\
                  void f() { Q q; }",
            ),
            live(
                "inline int x() { return 1; } struct Q { ~Q() { x(); } }; struct P1 { Q q; };\
                  void f() { P1 p; }",
            ),
            live(
                "inline void x(void *) {} struct Q { virtual ~Q() {}\
                  void operator delete(void *p) { ::x(p); } }; void f() { Q q; }",
            ),
        ],
        RowVerdict::Equal,
    );
}

/// A dispatcher has code and no body: it is in the outcome.
#[test]
fn a_dispatcher_is_live() {
    let dir = scratch::scratch("outcome-pairs");
    let outcome = |name: &str, cpus: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("__attribute__((cpu_dispatch({cpus}))) void f();\n")).unwrap();
        side(&alone(&p, &["--target=x86_64-unknown-linux-gnu"]), &Map::Identity).unwrap().outcome
    };
    let c = compare(&outcome("before.cpp", "generic"), &outcome("after.cpp", "atom, generic"));
    assert!(matches!(c.unit, UnitVerdict::Different | UnitVerdict::Unknown(_)), "{c:?}");
    assert!(c.rows.iter().any(|r| r.live), "{c:?}");
}

/// An allocation builtin writes the global function it calls.
#[test]
fn an_allocation_builtin_names_its_function() {
    let new = "void *f() { return __builtin_operator_new(4); }";
    let delete = "void f(void *p) { __builtin_operator_delete(p); }";
    let hidden = "__attribute__((noinline)) void operator delete(void *) noexcept;";
    all_are(&[(new, new), (delete, delete)], RowVerdict::Equal);
    all_of("operator delete", &[(delete, &format!("{hidden} {delete}"))], RowVerdict::Different);
}

/// Members of an anonymous union or struct are written by their place.
#[test]
fn members_of_anonymous_classes_have_a_place() {
    let two = "struct S { int a; union { int b; struct { int c, d; }; }; union { int e; }; };";
    let f = |body: &str| format!("{two} int f(S &s) {{ return {body}; }}");
    let texts = ["s.b", "s.c", "s.d", "s.e"].map(f);
    let same: Vec<_> = texts.iter().map(|t| (t.as_str(), t.as_str())).collect();
    all_are(&same, RowVerdict::Equal);
    let changed: Vec<_> = texts.windows(2).map(|w| (w[0].as_str(), w[1].as_str())).collect();
    all_are(&changed, RowVerdict::Different);
}

/// What does not change the typed tree does not change the row.
#[test]
fn spelling_does_not_change_the_row() {
    all_are(
        &[
            ("void f() { g(1); }", "\n\nvoid f()\n{\n  g(1);\n}"),
            ("void f() { g(1); }", "void f() { ::g((1)); }"),
            ("int f(int a) { return a; }", "int f(int); int f(int other) { return other; }"),
            ("int f(A &a) { return a.x; }", "int f(A &a) { return a.A::x; }"),
            ("int f(A &a) { return a.m(); }", "int f(A &a) { return a.A::m(); }"),
            ("bool f() { return noexcept(h(1)); }", "bool f() { return noexcept(h(2)); }"),
            (
                "__attribute__((noinline)) void f() {}",
                "__attribute__((noinline)) void f(); void f() {}",
            ),
        ],
        RowVerdict::Equal,
    );
}

/// What the walk cannot see is unknown.
#[test]
fn what_is_not_covered_is_unknown() {
    let same = |s: &'static str| (s, s);
    let cases = [
        same("void f(int a) { typedef int T[a]; }"),
        same("void f(int a) { int b[a]; }"),
        same("unsigned long f(int a) { return sizeof(int[a]); }"),
        same("unsigned long f(int a) { alignas(16) int b; return __alignof__(b); }"),
        same("int f() __attribute__((alias(\"no_such_symbol\")));"),
        same("extern int f __attribute__((alias(\"no_such_symbol\")));"),
    ];
    for ((text, _), v) in cases.iter().zip(verdicts(&cases)) {
        assert!(
            match v {
                RowVerdict::Unknown(_) => true,
                RowVerdict::Equal
                | RowVerdict::EqualInCore(_)
                | RowVerdict::Different
                | RowVerdict::Added
                | RowVerdict::Removed
                | RowVerdict::LiveOnOneSide
                | RowVerdict::NotCompared => false,
            },
            "{v:?} {text}"
        );
    }
}

/// A name for a symbol that the unit does not have. A use of the name is a
/// use of its key, and the name's own row is unknown.
#[test]
fn a_weakref_to_another_unit_is_unknown() {
    let same = |s: &'static str| (s, s);
    all_of(
        "g1",
        &[
            same("static int g1() __attribute__((weakref(\"o\"))); int f() { return g1(); }"),
            same("static int g1 __attribute__((weakref(\"o\"))); int f() { return g1; }"),
        ],
        RowVerdict::Unknown(UnknownReason::SymbolNameString),
    );
}

/// A unit or a map that the comparison says nothing about, and why.
#[test]
fn unit_level_unknowns_have_their_reason() {
    let dir = scratch::scratch("outcome-unit");
    let text = "namespace old { void put(double); inline void f() { put(1); } }\n\
                namespace app { inline void put(double) {} }\n";
    let cpp = dir.join("a.cpp");
    std::fs::write(&cpp, text).unwrap();
    let rename = |from: &str, to: &str| Map::Rename { from: from.into(), to: to.into() };
    let reason = |p: &Path, args: &[&str], map: &Map| {
        let s = side(&alone(p, args), map).unwrap();
        let c = compare(&s.outcome, &s.outcome);
        match (s.outcome.unknown, c.unit) {
            (Some(r), UnitVerdict::Unknown(Some(q))) if r == q && c.rows.is_empty() => {
                r.to_string()
            }
            other => panic!("{map:?} {other:?}"),
        }
    };
    assert_eq!(reason(&cpp, &[], &rename("old", "app")), "MapRejected(RenameCollision)");
    assert_eq!(reason(&cpp, &[], &rename("old", "std")), "ReservedNamespace");
    assert_eq!(reason(&cpp, &[], &rename("std::x", "app")), "ReservedNamespace");
    let c = dir.join("a.c");
    std::fs::write(&c, "int f(void) { return 1; }\n").unwrap();
    assert_eq!(reason(&c, &["-x", "c", "-std=c17"], &Map::Identity), "CMode");
}
