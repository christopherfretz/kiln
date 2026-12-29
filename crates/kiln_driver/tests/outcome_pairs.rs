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
//!                              unknown, different, or `refused` and the
//!                              error that the move gives
//! unit refused StayInUnnamedNamespace   a rejected move instead of a verdict
//! different old::emit<int>     a row's verdict, by the entity's name, with
//! added app::put(int)          its parameters where the name is not enough
//! equal old::f
//! removed old::f
//! unknown NotCovered(class) A  an unknown row with its reason
//! equal-in-core old::g position name_text
//! not-live app::Box<int>
//! ```
//!
//! A pair is also compared from its end to its start, under the inverse of
//! the map. For stays with template arguments, an unnamed namespace in
//! the source or a removed row, the member list need not describe the
//! inverse. Compare those projected outcomes in both orders instead.
//!
//! A row that no line names must be equal; an `equal` line says that there
//! is such a row. In a pair of directories a row
//! of an entity written outside them, in a system header, may be unknown.
//! A name is the one before the edit; an added row has only the one after
//! it.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::outcome::{
    Comparison, Components, OutcomeMap, RowVerdict, UnitOutcome, UnitVerdict, compare, unit_outcome,
};
use kiln_driver::{
    DeclIdentityMove, DeclIdentityMoveError, DestinationCollisionKind, NamespaceRename,
};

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
    fn inverse(&self, before: &Side, comparison: &Comparison) -> Option<Self> {
        Some(match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names, stay, there: _ } => {
                // A retained specialization, an unnamed namespace that
                // would have to be split, or a missing partner for a stay
                // cannot be expressed by moving back the same member list.
                if !stay.is_empty()
                    && (stay.iter().any(|name| name.contains('<'))
                        || before.unnamed_in_source
                        || comparison.rows.iter().any(|row| row.verdict == RowVerdict::Removed))
                {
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
        "equal" | "different" | "added" | "removed" | "not-live" => line(word.to_owned(), rest),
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

fn parse_expect(text: &str) -> Expect {
    let mut e =
        Expect { map: Map::Identity, args: Vec::new(), unit: String::new(), lines: Vec::new() };
    let mut staying = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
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
            _ => e.lines.push(row_line(word, rest)),
        }
    }
    if let Map::Move { stay, .. } = &mut e.map {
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
    unnamed_in_source: bool,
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

    // Enumerating a namespace must not turn a friend carried by its
    // class into an explicit request to move the friend separately.
    // A name supplied by the pair itself still goes through named().
    fn independent(&self, d: DeclId) -> bool {
        DeclIdentityMove::owners_of(self.ast, d).is_some_and(|owners| {
            matches!(
                self.ast.decls.get(owners[0]).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            )
        })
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
                    && !n.flags().contains(DeclFlags::IMPLICIT)
                    && self.ast.spec_info(d).is_none()
                    && self.scope(d).is_some_and(|s| s == scope)
                    && self.independent(d)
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

    /// Selects a namespace as it is, also when the destination exists. The
    /// way back takes one apart again: it lists the members, because what
    /// was `there` stays.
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
            let is_function =
                |&&d: &&DeclId| self.ast.decls.get(d).kind().is_function() && self.independent(d);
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
                if there.is_empty() {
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
            if plain.contains(&d) || retained.contains(&d) {
                continue;
            }
            let path = self.names.decl_key(d);
            let inside = |&s: &DeclId| {
                self.scope(s).is_some_and(|s| {
                    s.strip_prefix(&path).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                })
            };
            let destination = || format!("{to}{}", path.strip_prefix(from).unwrap());
            // On the way back, declarations already in the destination
            // before the edit do not move. Open their enclosing namespaces
            // even if those namespaces have no counterpart at the other end.
            if !there.is_empty()
                && self.is_namespace(d)
                && (self.has_namespace(&destination()) || plain.iter().any(inside))
            {
                open.extend(self.of(&path));
            } else {
                // Only strict descendants of a selected namespace are
                // exceptions. A stayed member of a list was skipped above.
                if self.is_namespace(d) {
                    stays.extend(plain.iter().copied().filter(inside));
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
    parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap())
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
    // A closure's name holds its file's path.
    let main = Path::new(input.line.last().unwrap());
    let dir = format!("{}/", main.parent().unwrap().display());
    let mut options = FrontEndOptions::default();
    options.working_directory.clone_from(&input.directory);
    let report = run_front_end("kiln++", &input.line, options, |fe| {
        let outcome = outcome_of(fe, map)?;
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl).replace(&dir, "")))
            .collect();
        let (target, unnamed_in_source) = match map {
            Map::Move { from, to, names: _, stay, there: _ } => {
                let members = Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) };
                let unnamed = !stay.is_empty()
                    && members.firsts().any(|d| {
                        fe.ast.is_anonymous_namespace(d)
                            && members.scope(d).is_some_and(|s| {
                                s.strip_prefix(from)
                                    .is_some_and(|r| r.is_empty() || r.starts_with("::"))
                            })
                    });
                (members.held(to), unnamed)
            }
            Map::Identity | Map::Rename { from: _, to: _ } => (Vec::new(), false),
        };
        Ok(Side { outcome, names, target, unnamed_in_source, directory: input.directory.clone() })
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
    unit: UnitVerdict,
    rows: &[(String, String, bool)],
    foreign: &BTreeSet<&str>,
) -> String {
    let mut wrong = String::new();
    if e.unit != unit_text(unit) {
        let _ = writeln!(wrong, "unit {} ({unit:?}), expected {}", unit_text(unit), e.unit);
    }
    let mut used = vec![false; e.lines.len()];
    for (name, verdict, live) in rows {
        let may_be_unknown = verdict.starts_with("unknown ") && foreign.contains(name.as_str());
        let mut expected = if may_be_unknown { verdict } else { "equal" };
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
        let printed = format!("{error:?}");
        let variant = printed.split(['(', ' ', '{']).next().unwrap();
        assert_eq!(reason, variant, "expected {reason}, got {error:?}");
        if let DeclIdentityMoveError::DestinationCollision { kind, .. } = error {
            assert_eq!(kind, DestinationCollisionKind::Clash);
        }
        side(&q, &Map::Identity)?;
        return Ok(String::new());
    }
    let (before, after) = (side(&p, &e.map)?, side(&q, &Map::Identity)?);
    let forward = compare(&before.outcome, &after.outcome);
    let found = rows(&forward, &before, &after, false);
    let mut wrong = check(e, forward.unit, &found, &foreign(&before));
    let inverse = e.map.inverse(&before, &forward);
    let (first, second) = if dir.ends_with("move-stay-overload") {
        // Splitting one using-declaration is possible. The inverse makes
        // two with distinct sets repeat in the enclosing scope. Check the
        // refusal and still compare the original outcomes in both orders.
        assert!(matches!(
            try_side(&q, &inverse.expect("the split has an inverse plan"))?,
            Err(DeclIdentityMoveError::DestinationCollision {
                kind: DestinationCollisionKind::DifferentTargets,
                ..
            })
        ));
        (after, before)
    } else if let Some(inverse) = inverse {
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
    if unit_text(backward.unit) != unit_text(forward.unit) || mirrored != found {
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
        if verdict != "equal" && !verdict.starts_with("unknown ") {
            let _ = writeln!(wrong, "{verdict} {name}");
        }
    }
    if c.unit == UnitVerdict::Different {
        let _ = writeln!(wrong, "unit different");
    }
    Ok(wrong)
}

fn pairs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    dirs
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
fn each(run: impl Fn(&Path, &Expect) -> Result<String, Lacks>) {
    let (mut wrong, mut ran) = (String::new(), 0);
    for dir in pairs() {
        let both = ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"];
        let targets = if needs_the_host(&dir) { &[""][..] } else { &both };
        for target in targets {
            let name = format!("{} {target}", dir.file_name().unwrap().display());
            let mut e = expect_of(&dir);
            e.args.extend((!target.is_empty()).then(|| (*target).to_owned()));
            match run(&dir, &e) {
                Ok(w) => {
                    ran += 1;
                    if !w.is_empty() {
                        let _ = writeln!(wrong, "== {name}\n{w}");
                    }
                }
                // Past the capture of a passing test's output.
                Err(Lacks(header)) => {
                    let _ =
                        writeln!(std::io::stderr(), "SKIPPED {name}: the host lacks <{header}>");
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    assert!(ran > 0);
}

#[test]
fn every_pair_has_its_verdicts_in_both_orders() {
    each(pair);
}

#[test]
fn every_unit_equals_itself_and_two_runs_agree() {
    each(itself);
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
    let rows = "unit unknown\nunknown NotCovered(class) old::Stays\n\
                unknown NotCovered(class) old::Moves\n";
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
            let is_f = |d: DeclId| b.names[&d.index()].starts_with("f(");
            c.rows.iter().find(|r| r.before.is_some_and(is_f)).expect("a row of f").verdict
        })
        .collect()
}

fn all_are(cases: &[(&str, &str)], wanted: RowVerdict) {
    let mut wrong = String::new();
    for ((b, a), v) in cases.iter().zip(verdicts(cases)) {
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
            ("int f(int a) { return a; }", "int f(int a) noexcept { return a; }"),
            ("int f(int a) { return a; }", "inline int f(int a) { return a; }"),
            ("int f(int a) { return a; }", "constexpr int f(int a) { return a; }"),
            ("int f(int a) { return a; }", "[[noreturn]] int f(int a) { return a; }"),
            ("int f(int a) { return a; }", "__attribute__((noinline)) int f(int a) { return a; }"),
            (
                "__attribute__((aligned(16))) void f() {}",
                "__attribute__((aligned(32))) void f() {}",
            ),
            ("__attribute__((visibility(\"hidden\"))) void f() {}", "void f() {}"),
            ("void f() {}", "void f() asm(\"other\"); void f() {}"),
            ("void f() { [[likely]] g(1); }", "void f() { [[unlikely]] g(1); }"),
            ("int f(int a) { return a ?: 1; }", "int f(int a) { return a ?: 2; }"),
        ],
        RowVerdict::Different,
    );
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
        same("void *f() { return __builtin_operator_new(4); }"),
        same("double f() { return 1.0; }"),
        same("const char *f() { return \"a\"; }"),
        same("void f() { struct L {}; }"),
        same("void f() { enum L { l }; }"),
        same("void f() { [] {}; }"),
        same("__attribute__((annotate(\"a\"))) void f() { struct L {}; }"),
    ];
    for ((text, _), v) in cases.iter().zip(verdicts(&cases)) {
        assert!(
            match v {
                RowVerdict::Unknown(_) => true,
                RowVerdict::Equal
                | RowVerdict::EqualInCore(_)
                | RowVerdict::Different
                | RowVerdict::Added
                | RowVerdict::Removed => false,
            },
            "{v:?} {text}"
        );
    }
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

#[test]
#[should_panic(expected = "name one overload in stay f")]
fn an_overloaded_stay_needs_its_parameters() {
    let dir = scratch::scratch("outcome-ambiguous-stay");
    let p = dir.join("test.cpp");
    std::fs::write(&p, "namespace old { int f(int); int f(char); }").unwrap();
    let e = parse_expect("move old -> app\nstay f\nunit equal");
    side(&alone(&p, &[]), &e.map).unwrap();
}

#[test]
fn retained_arguments_preclude_an_inverse_even_without_a_removed_row() {
    let dir = scratch::scratch("outcome-stay-inverse");
    let path = dir.join("test.cpp");
    std::fs::write(
        &path,
        "namespace old { template<class T> int size(T v) { return v; } }
        int one() { return old::size(1); }",
    )
    .unwrap();
    let e = parse_expect("move old -> app: size\nstay size<int>\nunit equal");
    let before = side(&alone(&path, &[]), &e.map).unwrap();
    let same = compare(&before.outcome, &before.outcome);
    assert!(e.map.inverse(&before, &same).is_none());
}

#[test]
fn a_pair_can_expect_a_destination_collision_by_variant_name() {
    let dir = scratch::scratch("outcome-refused-name");
    let text = "namespace old { int x; } namespace app { int x; }";
    write_pair(&dir, &[("before.cpp", text), ("after.cpp", text)]);
    let e = parse_expect("move old -> app: x\nunit refused DestinationCollision");
    assert_eq!(pair(&dir, &e).unwrap(), "");
}

#[test]
fn an_explicit_stay_can_name_the_friends_of_two_classes() {
    let dir = scratch::scratch("outcome-friend-stays");
    let path = dir.join("test.cpp");
    std::fs::write(
        &path,
        "namespace old {
        struct S { friend int get(S) { return 1; } };
        struct T { friend int get(T) { return 2; } };
    }",
    )
    .unwrap();
    let e = parse_expect("move old -> app\nstay get\nunit different");
    let projected = side(&alone(&path, &[]), &e.map).unwrap();
    let rename = parse_expect("rename old -> app\nunit unknown");
    let all = side(&alone(&path, &[]), &rename.map).unwrap();
    let c = compare(&projected.outcome, &all.outcome);
    assert_eq!(c.rows.iter().filter(|r| r.verdict == RowVerdict::Removed).count(), 2);
    assert_eq!(c.rows.iter().filter(|r| r.verdict == RowVerdict::Added).count(), 2);
}

#[test]
fn alias_guides_in_a_namespace_move() {
    let dir = scratch::scratch("outcome-alias-guides");
    let path = dir.join("test.cpp");
    let text = "namespace lib { template<class T> struct W { W(T); }; }
              namespace old { template<class T> using Al=lib::W<T>;
              int g() { Al a(1); return 0; } }";
    std::fs::write(&path, text).unwrap();
    let input = alone(&path, &["-std=c++23"]);
    let select = |entry: &str| {
        let e = parse_expect(&format!("move old -> app{entry}\nunit unknown"));
        side(&input, &e.map).unwrap().outcome
    };
    assert_eq!(select(": Al, g"), select(""));
}
