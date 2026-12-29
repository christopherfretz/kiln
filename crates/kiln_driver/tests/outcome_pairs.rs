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
//! stay Pt, detail::Q, Box<int> with a move: what does not move. It can be
//!                              any declaration of the namespace or of one
//!                              inside it, and a specialization whose
//!                              template moves
//! args -std=c++23              more command line
//! unit unknown                 the unit verdict: equal, equal-in-core,
//!                              unknown, different
//! different old::emit<int>     a row's verdict, by the entity's name, with
//! added app::put(int)          its parameters where the name is not enough
//! removed old::f
//! unknown NotCovered(class) A  an unknown row with its reason
//! equal-in-core old::g position name_text
//! not-live app::Box<int>
//! ```
//!
//! A pair is also compared from its end to its start, under the inverse of
//! the map, unless the map has none that this file can state: a move of
//! all, and one that leaves a specialization behind.
//!
//! A row that no line names must be equal. In a pair of directories a row
//! of an entity written outside them, in a system header, may be unknown.
//! A name is the one before the edit; an added row has only the one after
//! it.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::outcome::{
    Comparison, Components, OutcomeMap, RowVerdict, UnitOutcome, UnitVerdict, compare, unit_outcome,
};
use kiln_driver::{DeclIdentityMove, NamespaceRename};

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
    },
}

impl Map {
    /// The map from the names after the edit to those before it. A plain
    /// declaration that stayed is not in the namespace that moves back.
    fn inverse(&self) -> Option<Self> {
        Some(match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names, stay } => {
                if stay.iter().any(|s| s.contains('<')) {
                    return None;
                }
                let (from, to) = (to.clone(), from.clone());
                Self::Move { from, to, names: Some(names.clone()?), stay: Vec::new() }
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
        "different" | "added" | "removed" | "not-live" => line(word.to_owned(), rest),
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
                e.map = Map::Move { from, to, names: list, stay: Vec::new() };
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

/// Whether `text` names the entity whose full name is `full`.
fn is_named(full: &str, text: &str) -> bool {
    full == text || full.strip_prefix(text).is_some_and(|rest| rest.starts_with('('))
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

    /// The selection of a move: `names` of the namespace `from`, or all of
    /// it, without `stay`; and the specializations that stay. A namespace is
    /// taken apart when a declaration in it stays, or when `to` has one of
    /// that name already: a move does not merge two namespaces by itself.
    fn moved(
        &self,
        from: &str,
        to: &str,
        names: Option<&[String]>,
        stay: &[String],
    ) -> (Vec<DeclId>, Vec<DeclId>) {
        let stay = stay.iter().flat_map(|n| self.named(from, n));
        let (retained, plain): (Vec<_>, Vec<_>) =
            stay.partition(|&d| self.ast.spec_info(d).is_some());
        let mut open = names.map_or_else(
            || self.of(from),
            |names| names.iter().flat_map(|n| self.named(from, n)).collect(),
        );
        let mut picked = Vec::new();
        while let Some(d) = open.pop() {
            if plain.contains(&d) {
                continue;
            }
            let path = self.names.decl_key(d);
            let inside = |&s: &DeclId| {
                self.scope(s).is_some_and(|s| {
                    s.strip_prefix(&path).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                })
            };
            let there = || format!("{to}{}", path.strip_prefix(from).unwrap());
            if self.is_namespace(d) && (plain.iter().any(inside) || self.has_namespace(&there())) {
                open.extend(self.of(&path));
            } else {
                picked.push(d);
            }
        }
        picked.sort_unstable();
        picked.dedup();
        (picked, retained)
    }
}

fn outcome_of(fe: &FrontEnd<'_, '_>, map: &Map) -> UnitOutcome {
    let path = |s: &'static str| -> Vec<&'static str> { s.split("::").collect() };
    // The paths live as long as the test.
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    match map {
        Map::Identity => unit_outcome(fe, OutcomeMap::Identity),
        Map::Rename { from, to } => {
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            unit_outcome(fe, OutcomeMap::Namespace(rename))
        }
        Map::Move { from, to, names, stay } => {
            let members = Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) };
            let (picked, retained) = members.moved(from, to, names.as_deref(), stay);
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            let m = DeclIdentityMove::new(fe.ast, fe.sm, rename, &picked, &retained)
                .unwrap_or_else(|e| panic!("the move is refused: {e:?}"));
            unit_outcome(fe, OutcomeMap::Move(&m))
        }
    }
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
    let mut options = FrontEndOptions::default();
    options.working_directory.clone_from(&input.directory);
    let report = run_front_end("kiln++", &input.line, options, |fe| {
        let outcome = outcome_of(fe, map);
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl)))
            .collect();
        Side { outcome, names, directory: input.directory.clone() }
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
fn pair(dir: &Path) -> Result<String, Lacks> {
    let e = parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap());
    let (p, q) = inputs(dir, &e);
    let (before, after) = (side(&p, &e.map)?, side(&q, &Map::Identity)?);
    let forward = compare(&before.outcome, &after.outcome);
    let found = rows(&forward, &before, &after, false);
    let mut wrong = check(&e, forward.unit, &found, &foreign(&before));
    let Some(inverse) = e.map.inverse() else { return Ok(wrong) };
    let (first, second) = (side(&q, &inverse)?, side(&p, &Map::Identity)?);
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
fn itself(dir: &Path) -> Result<String, Lacks> {
    let e = parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap());
    let (p, _) = inputs(dir, &e);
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

fn each(run: impl Fn(&Path) -> Result<String, Lacks>) {
    let (mut wrong, mut ran) = (String::new(), 0);
    for dir in pairs() {
        let name = dir.file_name().unwrap().display();
        match run(&dir) {
            Ok(w) => {
                ran += 1;
                if !w.is_empty() {
                    let _ = writeln!(wrong, "== {name}\n{w}");
                }
            }
            // Past the capture of a passing test's output.
            Err(Lacks(header)) => {
                let _ = writeln!(std::io::stderr(), "SKIPPED {name}: the host lacks <{header}>");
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
    assert_eq!(pair(&s).unwrap_err().0, "no-host-has-this.h");
    // The pair's own mistake: a header it has, in a place not searched.
    write_pair(&s, &[("before/ro/no-host-has-this.h", "")]);
    assert!(std::panic::catch_unwind(|| pair(&s)).is_err());
    let own = "#include \"no-host-has-this-either.h\"\nint f() { return 1; }\n";
    write_pair(&s, &pair_of(own));
    assert!(std::panic::catch_unwind(|| pair(&s)).is_err());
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
    assert_eq!(pair(&s).unwrap(), "");
    let expect = "move old -> app: size\nstay size<int>\nunit different\ndifferent one\n\
                  removed old::size<int>\nadded app::size<int>\n";
    write_pair(&s, &[("expect", expect)]);
    assert_eq!(pair(&s).unwrap(), "");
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
        assert_eq!(pair(&s).unwrap(), "", "{map}");
    }
}
