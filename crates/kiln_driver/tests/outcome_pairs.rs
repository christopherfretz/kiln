//! WP-6892: the outcome digest over pairs of programs (spec/sema.md
//! "Outcome digest"). Each directory of `tests/outcome/` holds a unit
//! before and after an edit and what the comparison must say:
//!
//! ```text
//! # a comment
//! rename old -> app            the map: this, or
//! move old -> app: Pt, f(int)  these declarations of a namespace, or
//! identity                     no name changes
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
//! Every pair runs without the builtin-macro literal table and with it. A
//! line after `plain` holds only without the table, one after `table` only
//! with it (`table equal-in-core old::g position`).
//!
//! A row that no line names must be equal. A name is the one before the
//! edit; an added row has only the one after it.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{DeclIdentityMove, NamespaceRename};
use kiln_sema::outcome::{
    Comparison, Components, OutcomeConfig, OutcomeMap, RowVerdict, UnitOutcome, UnitVerdict,
    compare, unit_outcome,
};

/// The name map of an `expect` file.
#[derive(Clone, Debug)]
enum Map {
    Identity,
    Rename { from: String, to: String },
    Move { from: String, to: String, names: Vec<String> },
}

impl Map {
    fn inverse(&self) -> Self {
        match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names } => {
                Self::Move { from: to.clone(), to: from.clone(), names: names.clone() }
            }
        }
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

/// `A -> B`.
fn arrow(text: &str) -> (String, String) {
    let (from, to) = text.split_once(" -> ").unwrap_or_else(|| panic!("no arrow in {text:?}"));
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
    let mut e =
        Expect { map: Map::Identity, args: Vec::new(), unit: String::new(), lines: Vec::new() };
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
                let (to, list) = rest.split_once(": ").expect("the moved declarations");
                e.map = Map::Move { from, to: to.trim().to_owned(), names: names(list) };
            }
            "args" => e.args.extend(rest.split_whitespace().map(str::to_owned)),
            "unit" => rest.clone_into(&mut e.unit),
            _ => e.lines.push(row_line(word, rest)),
        }
    }
    e
}

/// The outcome of one file and the names of its rows' entities.
#[derive(Debug)]
struct Side {
    outcome: UnitOutcome,
    names: BTreeMap<u32, String>,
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

/// The declarations of namespace `from` that `text` names.
fn moved(fe: &FrontEnd<'_, '_>, from: &str, text: &str) -> Vec<DeclId> {
    let (ast, names) = (fe.ast, AstNames::for_keys(fe.ast, fe.sm));
    let in_from = |d: DeclId| {
        let n = ast.decls.get(d);
        n.ctx().is_some_and(|c| {
            ast.decls.get(c).kind() == DeclKind::Namespace && names.decl_key(c) == from
        }) && ast.spec_info(d).is_none()
    };
    let found: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| ast.first(d) == d && in_from(d))
        .filter(|&d| {
            let full = name_of(&names, ast, d);
            let own = full.strip_prefix(from).and_then(|s| s.strip_prefix("::"));
            own.is_some_and(|own| {
                is_named(own, text) || own.strip_prefix(text).is_some_and(|r| r.starts_with('<'))
            })
        })
        .collect();
    assert!(!found.is_empty(), "{text} in {from}");
    found
}

fn outcome_of(fe: &FrontEnd<'_, '_>, map: &Map, cfg: OutcomeConfig) -> UnitOutcome {
    let path = |s: &'static str| -> Vec<&'static str> { s.split("::").collect() };
    // The paths live as long as the test.
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    match map {
        Map::Identity => unit_outcome(fe.ast, fe.sm, &cfg, OutcomeMap::Identity),
        Map::Rename { from, to } => {
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            unit_outcome(fe.ast, fe.sm, &cfg, OutcomeMap::Namespace(rename))
        }
        Map::Move { from, to, names } => {
            let picked: Vec<DeclId> = names.iter().flat_map(|n| moved(fe, from, n)).collect();
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            let m = DeclIdentityMove::new(fe.ast, fe.sm, rename, &picked, &[])
                .unwrap_or_else(|e| panic!("the move is refused: {e:?}"));
            unit_outcome(fe.ast, fe.sm, &cfg, OutcomeMap::Move(&m))
        }
    }
}

fn side(path: &Path, args: &[String], map: &Map) -> Side {
    let mut line = vec!["-fsyntax-only".to_owned(), "-std=c++20".to_owned()];
    line.extend(args.iter().cloned());
    line.push(path.to_str().unwrap().to_owned());
    let cfg = OutcomeConfig { literal_table: args.iter().any(|a| a == TABLE) };
    let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
        let outcome = outcome_of(fe, map, cfg);
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl)))
            .collect();
        Side { outcome, names }
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    report.value.unwrap()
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

/// What differs from the `expect` file, one line each.
fn check(e: &Expect, unit: UnitVerdict, rows: &[(String, String, bool)]) -> String {
    let mut wrong = String::new();
    if e.unit != unit_text(unit) {
        let _ = writeln!(wrong, "unit {} ({unit:?}), expected {}", unit_text(unit), e.unit);
    }
    let mut used = vec![false; e.lines.len()];
    for (name, verdict, live) in rows {
        let mut expected = "equal";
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
fn pair(dir: &Path, e: &Expect) -> String {
    let (p, q) = (dir.join("before.cpp"), dir.join("after.cpp"));
    let (before, after) = (side(&p, &e.args, &e.map), side(&q, &e.args, &Map::Identity));
    let forward = compare(&before.outcome, &after.outcome);
    let found = rows(&forward, &before, &after, false);
    let mut wrong = check(e, forward.unit, &found);
    let (first, second) = (side(&q, &e.args, &e.map.inverse()), side(&p, &e.args, &Map::Identity));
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
    wrong
}

/// (P, P) is equal wherever it is known, and two runs give the same bytes.
fn itself(dir: &Path, e: &Expect) -> String {
    let p = dir.join("before.cpp");
    let (one, two) = (side(&p, &e.args, &Map::Identity), side(&p, &e.args, &Map::Identity));
    let mut wrong = String::new();
    if one.outcome != two.outcome {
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
    wrong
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

fn each(run: impl Fn(&Path, &Expect) -> String) {
    let mut wrong = String::new();
    for dir in pairs() {
        let text = std::fs::read_to_string(dir.join("expect")).unwrap();
        for (mode, table) in [("plain", false), ("table", true)] {
            let w = run(&dir, &parse_expect(&text, table));
            if !w.is_empty() {
                let _ = writeln!(wrong, "== {} {mode}\n{w}", dir.file_name().unwrap().display());
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn every_pair_has_its_verdicts_in_both_orders() {
    each(pair);
}

#[test]
fn every_unit_equals_itself_and_two_runs_agree() {
    each(itself);
}
