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
//! equal old::f
//! removed old::f
//! unknown NotCovered(class) A  an unknown row with its reason
//! equal-in-core old::g position name_text
//! not-live app::Box<int>
//! ```
//!
//! A row that no line names must be equal; an `equal` line says that there
//! is such a row. A name is the one before the
//! edit; an added row has only the one after it.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{DeclIdentityMove, NamespaceRename};
use kiln_sema::outcome::{
    Comparison, Components, OutcomeConfig, OutcomeMap, RowState, RowVerdict, UnitOutcome,
    UnitVerdict, UnknownReason, compare, unit_outcome,
};

mod scratch;

/// The name map of an `expect` file.
#[derive(Clone, Debug)]
enum Map {
    Identity,
    Rename {
        from: String,
        to: String,
    },
    /// `stay`: what `to` held before the edit, for the way back.
    Move {
        from: String,
        to: String,
        names: Vec<String>,
        stay: Vec<String>,
    },
}

impl Map {
    /// The map of the reversed edit; `before` is the side of the edit's own.
    fn inverse(&self, before: &Side) -> Self {
        match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names, stay: _ } => Self::Move {
                from: to.clone(),
                to: from.clone(),
                names: names.clone(),
                stay: before.target.clone(),
            },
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
                let (to, list) = rest.split_once(": ").expect("the moved declarations");
                e.map = Map::Move {
                    from,
                    to: to.trim().to_owned(),
                    names: names(list),
                    stay: Vec::new(),
                };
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
    /// The members of the namespace a move goes to.
    target: Vec<String>,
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

/// The first declarations of the entities of namespace `ns`, named.
fn members(fe: &FrontEnd<'_, '_>, ns: &str) -> Vec<(DeclId, String)> {
    let (ast, names) = (fe.ast, AstNames::for_keys(fe.ast, fe.sm));
    let in_ns = |d: DeclId| {
        ast.decls.get(d).ctx().is_some_and(|c| {
            ast.decls.get(c).kind() == DeclKind::Namespace && names.decl_key(c) == ns
        }) && ast.spec_info(d).is_none()
    };
    ast.decls
        .ids()
        .filter(|&d| ast.first(d) == d && in_ns(d))
        .map(|d| (d, name_of(&names, ast, d)))
        .collect()
}

/// The declarations of namespace `from` that `text` names, without those
/// of `stay`.
fn moved(fe: &FrontEnd<'_, '_>, from: &str, text: &str, stay: &[String]) -> Vec<DeclId> {
    let found: Vec<DeclId> = members(fe, from)
        .into_iter()
        .filter(|(_, full)| {
            let own = full.strip_prefix(from).and_then(|s| s.strip_prefix("::"));
            !stay.contains(full)
                && own.is_some_and(|own| {
                    is_named(own, text)
                        || own.strip_prefix(text).is_some_and(|r| r.starts_with('<'))
                })
        })
        .map(|(d, _)| d)
        .collect();
    assert!(!found.is_empty(), "{text} in {from}");
    found
}

fn outcome_of(fe: &FrontEnd<'_, '_>, map: &Map) -> UnitOutcome {
    let cfg = OutcomeConfig::default();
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
        Map::Move { from, to, names, stay } => {
            let picked: Vec<DeclId> = names.iter().flat_map(|n| moved(fe, from, n, stay)).collect();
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
    // A closure's name holds its file's path.
    let dir = format!("{}/", path.parent().unwrap().display());
    let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
        let outcome = outcome_of(fe, map);
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl).replace(&dir, "")))
            .collect();
        let target = match map {
            Map::Move { from: _, to, names: _, stay: _ } => {
                members(fe, to).into_iter().map(|(_, name)| name).collect()
            }
            Map::Identity | Map::Rename { from: _, to: _ } => Vec::new(),
        };
        Side { outcome, names, target }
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
    let (first, second) =
        (side(&q, &e.args, &e.map.inverse(&before)), side(&p, &e.args, &Map::Identity));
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

/// Runs every pair for both targets: what the compiler predeclares is not
/// the same, and no `expect` file says for which it is.
fn each(run: impl Fn(&Path, &Expect) -> String) {
    let mut wrong = String::new();
    for dir in pairs() {
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let mut e = parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap());
            e.args.push(format!("--target={target}"));
            let w = run(&dir, &e);
            if !w.is_empty() {
                let name = dir.file_name().unwrap().display();
                let _ = writeln!(wrong, "== {name} {target}\n{w}");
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

const COMMON: &str = "
struct A { int x; int y; A(int); ~A(); int m(); static int s; };
struct B { virtual int v(); };
struct D : B { int v() override; };
struct R { int *begin(); int *end(); };
enum E { e0, e1 = 4 };
void g(int); void g(long); int h(int); extern int n; extern long l; void *p();
template<int N> int t() { return N; }
";

/// The verdict on the row of `f` in two units that share [`COMMON`].
fn verdicts(cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    row_verdicts("f", &[], cases)
}

/// The verdict on the row that `row` names, in units that share
/// [`COMMON`].
fn row_verdicts(row: &str, args: &[&str], cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    let dir = scratch::scratch("outcome-pairs");
    let mut line = vec!["-Wno-everything".to_owned()];
    line.extend(args.iter().map(|&a| a.to_owned()));
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{COMMON}{text}\n")).unwrap();
        side(&p, &line, &Map::Identity)
    };
    cases
        .iter()
        .map(|(before, after)| {
            let (b, a) = (write("before.cpp", before), write("after.cpp", after));
            let c = compare(&b.outcome, &a.outcome);
            let is_row = |d: DeclId| is_named(&b.names[&d.index()], row);
            let found = c.rows.iter().find(|r| r.before.is_some_and(is_row));
            found.unwrap_or_else(|| panic!("no row of {row}: {:?}", b.names)).verdict
        })
        .collect()
}

fn all_are(cases: &[(&str, &str)], wanted: RowVerdict) {
    rows_are("f", &[], cases, wanted);
}

fn rows_are(row: &str, args: &[&str], cases: &[(&str, &str)], wanted: RowVerdict) {
    let mut wrong = String::new();
    for ((b, a), v) in cases.iter().zip(row_verdicts(row, args, cases)) {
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

/// The declaration an `alignof` names and the string of an attribute.
#[test]
fn a_changed_declaration_or_string_changes_the_row() {
    all_are(
        &[
            (
                "unsigned long f() { return __alignof__(n); }",
                "unsigned long f() { return __alignof__(l); }",
            ),
            (
                "__attribute__((annotate(\"a\"))) void f() {}",
                "__attribute__((annotate(\"b\"))) void f() {}",
            ),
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
            ("int f() { return 16; }", "int f() { return 0x10; }"),
            // The candidates that a call's lookup found beside the callee.
            (
                "namespace old { int o(unsigned char); int o(char); } int f(char x) { return old::o(x); }",
                "namespace old { int o(char); } int f(char x) { return old::o(x); }",
            ),
            (
                "namespace old { template<class T> int o(T *); int o(char); } int f(char x) { return old::o(x); }",
                "namespace old { int o(char); } int f(char x) { return old::o(x); }",
            ),
            ("int f() { return 16; }", "int f() { return 020; }"),
            // A designator that names the member whose turn it is.
            (
                "struct D2 { int a, b; }; int f() { D2 d = {1, 2}; return d.a; }",
                "struct D2 { int a, b; }; int f() { D2 d = {.a = 1, .b = 2}; return d.a; }",
            ),
            // The list that a nested designator opens has a flag of its own.
            (
                "struct D2 { int a, b; }; struct D3 { D2 d; }; int f() { D3 d = {1}; return d.d.a; }",
                "struct D2 { int a, b; }; struct D3 { D2 d; }; int f() { D3 d = {.d.a = 1}; return d.d.a; }",
            ),
            ("int f(int *p) { return *p; }", "typedef int U; int f(U *p) { return *p; }"),
            (
                "typedef int U; int f(U *p) { return *p; }",
                "typedef int U __attribute__((unused)); int f(U *p) { return *p; }",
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
        same("void f(int a, int b[a++]) {}"),
        same("unsigned long f(int a) { return sizeof(int[a]); }"),
        same("void *f() { return __builtin_operator_new(4); }"),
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
        let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
        let s = side(p, &args, map);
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
    let (m, pcm, user) = (dir.join("m.cppm"), dir.join("m.pcm"), dir.join("user.cpp"));
    std::fs::write(&m, "export module m;\nexport int f() { return 41; }\n").unwrap();
    std::fs::write(&user, "import m;\nint g() { return f(); }\n").unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let built = Command::new(kilnpp)
        .args(["-std=c++20", "--precompile", "-o"])
        .args([&pcm, &m])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let import = format!("-fmodule-file=m={}", pcm.display());
    assert_eq!(reason(&user, &[&import], &Map::Identity), "UnitImportsModule");
}

/// What code generation reads from a type as it is written, and the
/// canonical type does not hold.
#[test]
fn a_fact_of_the_written_type_changes_the_row() {
    // The same function `f` over two meanings of the name `U`.
    let over = |plain: &str, other: &str, f: &str| (format!("{plain} {f}"), format!("{other} {f}"));
    let int = "typedef int U;";
    let wide = "typedef int U __attribute__((aligned(16)));";
    let narrow = "typedef int U __attribute__((aligned(1)));";
    let alias = "typedef int __attribute__((may_alias)) U;";
    let cases = [
        over(int, wide, "unsigned long f() { return alignof(U); }"),
        over(int, wide, "unsigned long f() { return alignof(const U); }"),
        over(int, narrow, "unsigned long f() { return alignof(U[2]); }"),
        over(int, narrow, "int f(const char *p) { return *(const U *)p; }"),
        over(int, wide, "void f() { U a; }"),
        over(int, wide, "void f() { U a = 1; g(a); }"),
        over(int, narrow, "void f() { U a[2]; }"),
        over(int, wide, "void f(U a) {}"),
        over(int, wide, "U f() { return 1; }"),
        over(int, narrow, "int f(U **p) { return **p; }"),
        over(int, narrow, "int f(U &p) { return p; }"),
        over(int, narrow, "typedef U V; int f(V *p) { return *p; }"),
        over(int, narrow, "using P = U *; int f(P p) { return *p; }"),
        over(int, narrow, "template <class T> using P = T *; int f(P<U> p) { return *p; }"),
        over(int, narrow, "bool f(U *p) { return __atomic_is_lock_free(sizeof(U), p); }"),
        over(int, alias, "int f(int *i, float *p) { *i = 1; *(U *)p = 0; return *i; }"),
        over(int, alias, "int f(U *p) { return *p; }"),
        over(int, alias, "void f(U (*p)[2]) { (*p)[0] = 1; }"),
        // On the first typedef-name, even where a class's own alignment is
        // the same.
        over(
            "typedef A U;",
            "typedef A U __attribute__((aligned(4)));",
            "void f(U *p) { p->m(); }",
        ),
        over(
            "typedef int *U __attribute__((align_value(32)));",
            "typedef int *U __attribute__((align_value(64)));",
            "int f(U p) { return *p; }",
        ),
        over(
            "typedef int *U;",
            "typedef int *U __attribute__((align_value(64)));",
            "int f(U p) { return *p; }",
        ),
    ];
    let cases: Vec<(&str, &str)> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_are(&cases, RowVerdict::Different);
    // The same facts, of another parameter.
    let call = |types: &str| {
        format!(
            "typedef __int128 W __attribute__((aligned(64)));
             void f(void (*p)(long, long, long, long, long, long, long, {types}), __int128 a) {{ p(1, 2, 3, 4, 5, 6, 7, a, 8, a); }}"
        )
    };
    all_are(&[(&call("W, long, __int128"), &call("__int128, long, W"))], RowVerdict::Different);
    // Before C++17 the canonical type does not say what a call through a
    // pointer can throw.
    let cases = [
        ("void f(void (*p)()) { p(); }", "void f(void (*p)() noexcept) { p(); }"),
        ("void f(void (*p)()) { p(); }", "void f(void (*p)() throw()) { p(); }"),
        (
            "void f(void (A::*p)(), A *a) { (a->*p)(); }",
            "void f(void (A::*p)() noexcept, A *a) { (a->*p)(); }",
        ),
        (
            "void k(); void f(decltype(&k) p) { p(); }",
            "void k() noexcept; void f(decltype(&k) p) { p(); }",
        ),
    ];
    rows_are("f", &["-std=c++14"], &cases, RowVerdict::Different);
}

/// How a specialization came to be decides its linkage.
#[test]
fn the_origin_of_a_specialization_changes_its_row() {
    let used = "template<class T> int f(T x) { return x; } int g() { return f(1); }";
    let member =
        "template<class T> struct S { int f() { return 1; } }; int g(S<int> &s) { return s.f(); }";
    let with = |base: &str, more: &str| format!("{base} {more}");
    let special = "template<class T> int f(T x) { return x; } template<> int f<int>(int x) { return x; } int g() { return f(1); }";
    rows_are(
        "f<int>",
        &[],
        &[
            (used, special),
            (used, &with(used, "template int f<int>(int);")),
            (special, &with(used, "template int f<int>(int);")),
            (
                "template<class T> inline int f(T x) { return x; } template<> inline int f<int>(int x) { return x; } int g() { return f(1); }",
                "template<class T> inline int f(T x) { return x; } int g() { return f(1); }",
            ),
        ],
        RowVerdict::Different,
    );
    // Nothing is emitted for either.
    let immediate = "template<class T> consteval int f(T x) { return x; } int g() { return f(1); }";
    rows_are(
        "f<int>",
        &[],
        &[(immediate, &with(immediate, "template int f<int>(int);"))],
        RowVerdict::Different,
    );
    let consteval = "template<class T> struct S { consteval int f() const { return 1; } };";
    let declared = "template<class T> struct S { __attribute__((visibility(\"default\"))) consteval int f() const; };";
    let defined = "template<class T> consteval int S<T>::f() const { return 1; }";
    let call = "int g() { S<int> s; return s.f(); }";
    rows_are(
        "S<int>::f",
        &[],
        &[
            (
                &format!("{consteval} {call}"),
                &format!(
                    "{consteval} template<> consteval int S<int>::f() const {{ return 1; }} {call}"
                ),
            ),
            (
                &format!("{consteval} {call}"),
                &format!("{consteval} {call} template struct S<int>;"),
            ),
            // The class covers the member, whose own kind stays implicit
            // and whose visibility is written.
            (
                &format!("{declared} {defined} {call}"),
                &format!("{declared} template struct S<int>; {defined} {call}"),
            ),
        ],
        RowVerdict::Different,
    );
    // Without a definition of its own the function has no row.
    rows_are(
        "f<int>",
        &[],
        &[(used, &with(used, "extern template int f<int>(int);"))],
        RowVerdict::Removed,
    );
    rows_are(
        "S<int>::f",
        &[],
        &[
            (member, &with(member, "template struct S<int>;")),
            (member, &with(member, "extern template struct S<int>;")),
            (member, &with(member, "template int S<int>::f();")),
        ],
        RowVerdict::Different,
    );
}

/// What `expect` says of two units, in both orders: what is wrong.
fn inline_pair(before: &str, after: &str, expect: &str) -> String {
    let dir = scratch::scratch("outcome-inline");
    std::fs::write(dir.join("before.cpp"), before).unwrap();
    std::fs::write(dir.join("after.cpp"), after).unwrap();
    let mut e = parse_expect(expect);
    e.args.push("-Wno-everything".to_owned());
    let wrong = pair(&dir, &e);
    if wrong.is_empty() { wrong } else { format!("{before}\n{after}\n{wrong}\n") }
}

/// All declarations of a variable or function decide whether it has a row,
/// not the first alone.
#[test]
fn an_entity_first_declared_in_a_block_has_a_row() {
    let mut wrong = String::new();
    // A row is named by the first declaration of its entity.
    for (before, after, name) in [
        (
            "void g() { extern int v; }\nint v = 1;",
            "void g() { extern int v; }\nint v = 2;",
            "g()::v",
        ),
        (
            "extern \"C\" { void g() { extern int w; } }\nextern \"C\" int w = 1;",
            "extern \"C\" { void g() { extern int w; } }\nextern \"C\" int w = 2;",
            "g()::w",
        ),
        (
            "template<class T> void g() { extern int v; }\nint v = 1;",
            "template<class T> void g() { extern int v; }\nint v = 2;",
            "v",
        ),
    ] {
        let expect = |name: &str| {
            let g = name.rsplit_once("()::").map_or(String::new(), |(g, _)| format!("equal {g}\n"));
            format!("unit unknown\nunknown NotCovered(variable) {name}\n{g}")
        };
        wrong += &inline_pair(before, after, &expect(name));
        let inside = |text: &str| format!("namespace n {{\n{text}\n}}");
        wrong += &inline_pair(&inside(before), &inside(after), &expect(&format!("n::{name}")));
    }
    for (g, name) in [
        ("void g() { int k(); }", "g()::k"),
        ("template<class T> void g() { int k(); }", "k"),
        ("int k(); template<class T> void g() { int k(); }", "k"),
        ("struct S; template<class T> struct Q { void g() { int k(); } friend int k(); };", "k"),
    ] {
        wrong += &inline_pair(
            &format!("{g}\nint k() {{ return 1; }}"),
            &format!("{g}\nint k() {{ return 2; }}"),
            &format!("unit different\ndifferent {name}"),
        );
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    // In the block it names the entity, also when that was declared before.
    all_are(
        &[(
            "int v, w; int f() { extern int v; return v; }",
            "int v, w; int f() { extern int w; return w; }",
        )],
        RowVerdict::Different,
    );
}

/// A function that a class template defines as a friend is a pattern, with
/// all that is in it. Its instantiation has a row.
#[test]
fn a_friend_that_a_class_template_defines_is_a_pattern() {
    let mut wrong = String::new();
    for (before, after, expect) in [
        (
            "template <class T> struct A { friend int k() { return 1; } };\nint f() { return 1; }",
            "template <class T> struct A { friend int k() { return 9; } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend int k() { struct L { int m() { return 1; } int i = 1; }; enum E { e }; return L().m(); } };\nint f() { return 1; }",
            "template <class T> struct A { friend int k() { struct L { int m() { return 2; } int i = 2; }; enum E { e, d }; return L().m(); } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend bool eq(const A &a, const A &b) { return &a == &b; } };\nint f() { return 1; }",
            "template <class T> struct A { friend bool eq(const A &a, const A &b) { return &b == &a; } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend int k(A) { return 1; } };\nint f() { return k(A<int>()); }",
            "template <class T> struct A { friend int k(A) { return 9; } };\nint f() { return k(A<int>()); }",
            "unit different\ndifferent k\nequal f\nunknown NotCovered(class) A<int>\nunknown NotCovered(declared) A<int>::A",
        ),
        (
            "int k(); template <class T> struct A { friend int k() { return 1; } };\nA<int> a; int f() { return k(); }",
            "int k(); template <class T> struct A { friend int k() { return 9; } };\nA<int> a; int f() { return k(); }",
            "unit different\ndifferent k\nequal f\nunknown NotCovered(class) A<int>\nunknown NotCovered(variable) a",
        ),
    ] {
        wrong += &inline_pair(before, after, expect);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// What sema adds to a constructor or destructor, and how a definition is
/// emitted: facts of the function that its body does not show.
#[test]
fn a_fact_beside_the_body_changes_the_row() {
    let different = |row: &str, cases: &[(&str, &str)]| {
        rows_are(row, &[], cases, RowVerdict::Different);
    };
    different(
        "V::V",
        &[
            (
                "struct V { int a; V(); }; V::V() : a(1) {}",
                "struct V { int a; V(); }; V::V() : a(2) {}",
            ),
            ("struct V { int a; V(); }; V::V() : a(1) {}", "struct V { int a; V(); }; V::V() {}"),
            (
                "struct V { int a, b; V(); }; V::V() : a(1) {}",
                "struct V { int a, b; V(); }; V::V() : b(1) {}",
            ),
            ("struct V : A { V(); }; V::V() : A(1) {}", "struct V : A { V(); }; V::V() : A(2) {}"),
        ],
    );
    // The deallocation function that the deleting destructor calls.
    different(
        "V::~V",
        &[(
            "struct V { virtual ~V(); void operator delete(void *); }; V::~V() {}",
            "struct V { virtual ~V(); void operator delete(void *, unsigned long); }; V::~V() {}",
        )],
    );
    // With its key function defined here a class's table is emitted, and its
    // virtual functions with it.
    different(
        "V::f",
        &[(
            "struct V { virtual void f(); }; inline void V::f() {}",
            "struct V { virtual void o(); virtual void f(); }; inline void V::f() {}",
        )],
    );
    // What the deallocation function is given: the conversion of `this`.
    let destroying = |v: &str| {
        format!(
            "namespace std {{ struct destroying_delete_t {{}}; }}
             struct Q {{ void operator delete(Q *, std::destroying_delete_t); }};
             struct M : Q {{}}; struct V : {v} {{ virtual ~V(); }}; V::~V() {{}}"
        )
    };
    different("V::~V", &[(&destroying("Q"), &destroying("M"))]);
    // The constructor that an inherited one stands for, where the base's
    // own is an inherited one too. It has that constructor's name.
    let inherits = |from: &str| {
        format!(
            "struct A1 {{ A1(); A1(int); }}; struct A2 {{ A2(); A2(int); }};
             struct V0 : A1, A2 {{ using {from}; }}; struct V : V0 {{ using V0::V0; }}; V v(1);"
        )
    };
    different("V::A1", &[(&inherits("A1::A1"), &inherits("A2::A2"))]);
    // An explicit object parameter is in the function's key.
    let (object, none) = (
        "struct V { int f(this V v) { return 1; } };",
        "struct V { static int f(V v) { return 1; } };",
    );
    rows_are("V::f", &["-std=c++23"], &[(object, none), (none, object)], RowVerdict::Removed);
}

/// The settings and the format of an outcome are compared before its rows.
#[test]
fn outcomes_of_other_settings_are_not_compared() {
    let dir = scratch::scratch("outcome-config");
    let p = dir.join("a.cpp");
    std::fs::write(&p, "int f() { return 1; }\n").unwrap();
    let outcome = |literal_table: bool| {
        let line = ["-fsyntax-only".to_owned(), p.to_str().unwrap().to_owned()];
        run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
            unit_outcome(fe.ast, fe.sm, &OutcomeConfig { literal_table }, OutcomeMap::Identity)
        })
        .unwrap()
        .value
        .unwrap()
    };
    let (plain, table) = (outcome(false), outcome(true));
    let is_unknown = |b: &UnitOutcome, a: &UnitOutcome| {
        let c = compare(b, a);
        assert!(c.rows.is_empty());
        assert_eq!(c.unit, UnitVerdict::Unknown(None));
    };
    assert_eq!(compare(&plain, &outcome(false)).unit, UnitVerdict::Equal);
    is_unknown(&plain, &table);
    is_unknown(&table, &plain);
    let mut other = plain.clone();
    other.scheme = "another";
    is_unknown(&plain, &other);
    is_unknown(&other, &plain);
}

/// A unit whose items without an entity are not covered: its rows are
/// compared and it is never equal.
#[test]
fn items_without_an_entity_make_the_unit_unknown() {
    let mut wrong = String::new();
    for (item, reason) in [
        ("asm(\"nop\");", "NotCovered(FileScopeAsm)"),
        ("#pragma comment(lib, \"m\")", "NotCovered(#pragma comment(lib))"),
    ] {
        let text = format!("{item}\nint f() {{ return 1; }}\n");
        let dir = scratch::scratch("outcome-items");
        let p = dir.join("a.cpp");
        std::fs::write(&p, &text).unwrap();
        let s = side(&p, &[], &Map::Identity);
        let c = compare(&s.outcome, &s.outcome);
        let got = match s.outcome.unit {
            RowState::Unknown(r) => r.to_string(),
            RowState::Digest(_) => "a digest".to_owned(),
        };
        if got != reason
            || c.unit != UnitVerdict::Unknown(None)
            || c.rows.iter().any(|r| r.verdict != RowVerdict::Equal)
        {
            let _ = writeln!(wrong, "{text}{got} {c:?}");
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Two definitions with one key: the versions of a multiversioned function.
#[test]
fn two_entities_with_one_key_are_unknown() {
    let of = |avx2: &str| {
        format!(
            "__attribute__((target(\"default\"))) int f() {{ return 1; }}
             __attribute__((target(\"avx2\"))) int f() {{ return {avx2}; }}"
        )
    };
    let args = &["--target=x86_64-unknown-linux-gnu"];
    let unknown = RowVerdict::Unknown(UnknownReason::DuplicateKey);
    rows_are("f", args, &[(&of("2"), &of("2")), (&of("2"), &of("3"))], unknown);
}

/// A template's definition has no row, however it was declared before.
#[test]
fn a_pattern_has_no_row() {
    let text = "template<class T> int f(T); template<class T> int f(T x) { return x; }
        template<class T> struct S; template<class T> struct S {
            int m(); static int s; struct N; enum E : int; template<class U> int t(U);
            int d = 1; S(); friend int r(S) { return 1; }
        };
        template<class T> int S<T>::m() { return 1; }
        template<class T> S<T>::S() : d(2) {}
        template<class T> int S<T>::s = 1;
        template<class T> struct S<T>::N { int i = 1; void n() {} };
        template<class T> enum S<T>::E : int { e };
        template<class T> template<class U> int S<T>::t(U) { return 1; }
        template<class T> struct S<T *> { int i = 1; void p() {} };
        template<class T> extern const int v; template<class T> const int v = 1;
        template<class T> const int v<T *> = 2;
        struct O { template<class T> void o() { struct L { int i = 1; void l() {} }; } };
        void a() { auto g = [](auto x) { struct L { void l() {} }; return x; }; }";
    let dir = scratch::scratch("outcome-patterns");
    let p = dir.join("a.cpp");
    std::fs::write(&p, text).unwrap();
    let s = side(&p, &[], &Map::Identity);
    let mut found: Vec<&str> = s.names.values().map(String::as_str).collect();
    found.sort_unstable();
    // The complete generic closure belongs to the enclosing function.
    assert_eq!(found, ["O", "a()"]);
}

/// The class facts of a local class: its tag, its definition bits, the
/// `#pragma pack` it was defined under, its attributes. The class is not
/// used, so nothing else in the row can tell the two apart.
#[test]
fn a_local_class_writes_its_own_facts() {
    all_are(
        &[
            (
                "void f() { struct C { public: int a; }; }",
                "void f() { class C { public: int a; }; }",
            ),
            ("void f() { struct C { int a; int b; }; }", "void f() { union C { int a; int b; }; }"),
            ("void f() { struct C { int a; }; }", "void f() { struct C final { int a; }; }"),
            (
                "void f() {\n#pragma pack(1)\nstruct C { char a; int b; };\n#pragma pack()\n}",
                "void f() {\n#pragma pack(2)\nstruct C { char a; int b; };\n#pragma pack()\n}",
            ),
            (
                "void f() { struct C { char a; int b; }; }",
                "void f() { struct __attribute__((packed)) C { char a; int b; }; }",
            ),
            (
                "void f() { struct alignas(8) C { int a; }; }",
                "void f() { struct alignas(16) C { int a; }; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// How many bases, which, and for each `virtual` and the access.
#[test]
fn a_local_class_writes_its_bases() {
    const B: &str = "struct P { int p; }; struct Q { int p; };";
    let pair = |before: &str, after: &str| {
        let one = |bases: &str| format!("{B} void f() {{ struct C {bases} {{ int a; }}; }}");
        (one(before), one(after))
    };
    let cases = [
        pair(": P", ": Q"),
        pair(": P, Q", ": Q, P"),
        pair(": virtual P, virtual Q", ": virtual P, Q"),
        pair(": private P", ": protected P"),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_are(&cases, RowVerdict::Different);
}

/// What a member function's declaration says beside its type.
#[test]
fn a_member_of_a_local_class_writes_its_specifiers() {
    all_are(
        &[
            (
                "void f() { struct C { int g() { return 1; } }; }",
                "void f() { struct C { constexpr int g() { return 1; } }; }",
            ),
            (
                "void f() { struct C { C(int) {} }; }",
                "void f() { struct C { explicit C(int) {} }; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The deallocation function of a virtual destructor: a using-declaration
/// chooses it, and writes nothing itself.
#[test]
fn a_virtual_destructor_of_a_local_class_writes_its_deallocation_function() {
    const B: &str = "struct P { void operator delete(void *); };
                     struct Q { void operator delete(void *); };";
    let one = |from: &str| {
        format!(
            "{B} void f() {{ struct C : P, Q {{ using {from}::operator delete; \
             virtual ~C() {{}} }}; }}"
        )
    };
    all_are(&[(&one("P"), &one("Q"))], RowVerdict::Different);
}

/// `mutable` and the width of a bit-field.
#[test]
fn a_field_of_a_local_class_writes_its_flags_and_width() {
    all_are(
        &[
            (
                "void f() { struct C { mutable int a; int b; }; }",
                "void f() { struct C { int a; mutable int b; }; }",
            ),
            (
                "int f(int v) { struct C { int a : 3; }; C c; c.a = v; return c.a; }",
                "int f(int v) { struct C { int a : 4; }; C c; c.a = v; return c.a; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The underlying type, the promotion type, whether the first is fixed,
/// whether the enumeration is scoped. The enumerations are empty: a value
/// would have the type too. A `mode` replaces the underlying type and leaves
/// the promotion type of the written one.
#[test]
fn a_local_enumeration_writes_its_types_and_flags() {
    all_are(
        &[
            ("void f() { enum E : short {}; }", "void f() { enum E : signed char {}; }"),
            (
                "void f() { enum __attribute__((mode(HI))) E : int {}; }",
                "void f() { enum __attribute__((mode(HI))) E : long {}; }",
            ),
            ("void f() { enum E {}; }", "void f() { enum E : unsigned {}; }"),
            ("void f() { enum E : int {}; }", "void f() { enum class E : int {}; }"),
        ],
        RowVerdict::Different,
    );
}

/// A closure in a constructor initializer is counted among the types of the
/// constructor, and so has a key.
#[test]
fn a_closure_in_a_constructor_initializer_has_an_ordinal() {
    let one = "int f(int n) { struct C { int x; C(int v) : x([](int a) { return a + 1; }(v)) {} }; \
               C c(n); return c.x; }";
    let other = "int f(int n) { struct C { int x; C(int v) : x([](int a) { return a + 2; }(v)) {} }; \
                 C c(n); return c.x; }";
    all_are(&[(one, one)], RowVerdict::Equal);
    all_are(&[(one, other)], RowVerdict::Different);
}

/// A class first declared by an elaborated-type-specifier in a declaration
/// is not among the declarations of that statement, only in its lexical
/// list.
#[test]
fn a_class_first_named_in_a_declaration_has_an_ordinal() {
    let one = "bool f() { struct T *p = 0; return p == 0; }";
    let other = "bool f() { union T *p = 0; return p == 0; }";
    all_are(&[(one, one)], RowVerdict::Equal);
    all_are(&[(one, other)], RowVerdict::Different);
}

/// A member splice names a capture's field itself: the closure and the
/// position of the capture.
#[test]
fn a_splice_of_a_capture_writes_its_position() {
    let support = concat!("-I", env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let one = |closure: &str, i: u32| {
        format!(
            "#include \"kiln_meta.h\"
             constexpr auto all = std::meta::access_context::unchecked();
             int f(int v, int w) {{
               auto a = [v, w] {{ return v + w; }};
               auto b = [v, w] {{ return v + w; }};
               return {closure}.[:nonstatic_data_members_of(^^decltype({closure}), all)[{i}]:];
             }}"
        )
    };
    let args = ["-std=c++26", "-freflection", support];
    let (a0, a1, b0) = (one("a", 0), one("a", 1), one("b", 0));
    assert_eq!(
        row_verdicts("f", &args, &[(&a0, &a0), (&a0, &a1), (&a0, &b0)]),
        [RowVerdict::Equal, RowVerdict::Different, RowVerdict::Different]
    );
}

/// What the walk that numbers block-scope types does not meet has no key
/// (spec/sema.md, "Which entities get an ordinal"). A key alone does not
/// replace the definition.
#[test]
fn a_block_scope_entity_without_an_ordinal_is_unknown() {
    const LOCAL: &str = "unknown RefersToUnkeyable(Local)";
    let cases = [
        ("int f() { decltype([] { return 1; }) x; return x(); }", LOCAL),
        ("int f() { struct C : decltype([] { return 1; }) {}; C c; return c(); }", LOCAL),
        (
            "template<auto L> int u() { return L(); } int f() { return u<[] { return 1; }>(); }",
            LOCAL,
        ),
        ("bool f(void *p) { return static_cast<struct Tag *>(p) == 0; }", LOCAL),
        ("int f() { if (struct T *q = 0) return 1; return 0; }", LOCAL),
        (
            "int f() { int s = 0; template for (constexpr int v : {1, 2}) { \
             struct C { int g() { return 1; } }; C c; s = s + c.g(); } return s; }",
            LOCAL,
        ),
        (
            "int f() { struct C { friend struct D; int a; }; C c; c.a = 1; return c.a; }",
            "unknown Unkeyable(Local)",
        ),
        (
            "int f() { struct C { union { int a; int b; }; }; C c; c.a = 1; return c.a; }",
            "unknown Unkeyable(UnnamedClass)",
        ),
        ("bool f() { return requires { [] { return 1; }(); }; }", "equal"),
        (
            "unsigned long f() { return sizeof([] { return 1; }); }",
            "unknown NotCovered(unwritten block-scope definition)",
        ),
        (
            "int f() { int s = 0; template for (constexpr int v : {1, 2}) { \
             enum E { e = 1 }; s = s + e + [] { return 1; }(); } return s; }",
            "equal",
        ),
    ];
    for (text, wanted) in cases {
        let v = row_verdicts("f", &["-std=c++26"], &[(text, text)]);
        assert_eq!(verdict_text(v[0]), wanted, "{text}");
    }
}

/// A type key alone says nothing about the definition in a skipped operand.
#[test]
fn an_unwritten_local_definition_prevents_equality() {
    let cases = [
        (
            "int f() { int a = 1, b = 2; return sizeof([a] { return a; }) + b; }",
            "int f() { int a = 1, b = 2; return sizeof([a,b] { return a+b; }) + b; }",
        ),
        (
            "int f() { return sizeof([] { struct L { int a; }; return L{}; }()); }",
            "int f() { return sizeof([] { struct L { int a; int b; }; return L{}; }()); }",
        ),
        (
            "int f() { return sizeof([x=1] { return x; }); }",
            "int f() { return sizeof([x=1L] { return x; }); }",
        ),
        (
            "int f(int a) { return sizeof([a] { return a; }); }",
            "int f(int a) { return sizeof([&a] { return a; }); }",
        ),
        (
            "int f() { int a=1,b=2; return __datasizeof([a] { return a; }) + b; }",
            "int f() { int a=1,b=2; return __datasizeof([a,b] { return a+b; }) + b; }",
        ),
        (
            "int f() { return sizeof([] { enum E : char { x }; return x; }()); }",
            "int f() { return sizeof([] { enum E : long { x }; return x; }()); }",
        ),
        (
            "struct P { int p; }; struct Q { int p; }; namespace std { class type_info; }
             const void *f() { return &typeid([] { struct L : P {}; return L{}; }()); }",
            "struct P { int p; }; struct Q { int p; }; namespace std { class type_info; }
             const void *f() { return &typeid([] { struct L : Q {}; return L{}; }()); }",
        ),
        (
            "int f() { return [] { return sizeof([x=1] { return x; }); }(); }",
            "int f() { return [] { return sizeof([x=1L] { return x; }); }(); }",
        ),
        (
            "int f() { return sizeof(({ struct L { int i; }; L{}; })); }",
            "int f() { return sizeof(({ struct L { long i; }; L{}; })); }",
        ),
        (
            "int f() { return sizeof(({ enum E : char { x }; x; })); }",
            "int f() { return sizeof(({ enum E : long { x }; x; })); }",
        ),
        (
            "bool f() { return noexcept([x=1] { return x; }); }",
            "bool f() { return noexcept([x=1L] { return x; }); }",
        ),
        (
            "void f() { struct L { int a = sizeof([x=1] { return x; }); }; }",
            "void f() { struct L { int a = sizeof([x=1L] { return x; }); }; }",
        ),
    ];
    let missing = RowVerdict::Unknown(UnknownReason::NotCovered(
        kiln_sema::outcome::Uncovered::Fact("unwritten block-scope definition"),
    ));
    all_are(&cases, missing);
    all_are(&cases.map(|(a, b)| (b, a)), missing);
}

/// Kiln accepts a non-static member without an object in an evaluated
/// typeid operand today. If that becomes an error, this pair needs a
/// different form. The walked glvalue has type P, and neither an object
/// nor a pointer-to-member names the closure.
#[test]
fn a_capture_field_reference_writes_its_closure() {
    let support = concat!("-I", env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let one = |closure: &str| {
        format!(
            "#include \"kiln_meta.h\"
             constexpr auto all = std::meta::access_context::unchecked();
             namespace std {{ class type_info; }}
             struct P {{ virtual int g(); }};
             const void *f(P v) {{
               auto a = [v] {{}};
               auto b = [v] {{}};
               return &typeid([:nonstatic_data_members_of(^^decltype({closure}), all)[0]:]);
             }}"
        )
    };
    let args = ["-std=c++26", "-freflection", support];
    let (a, b) = (one("a"), one("b"));
    assert_eq!(
        row_verdicts("f", &args, &[(&a, &a), (&a, &b), (&b, &a)]),
        [RowVerdict::Equal, RowVerdict::Different, RowVerdict::Different]
    );
}

/// Compare the two spellings in both orders. A default can have no
/// caller, so an unknown in a particular row matters as well as the unit.
fn unknown_pair(a: &str, b: &str, name: &str, reason: &str) {
    let dir = scratch::scratch("default-sites");
    let read = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap();
        side(&p, &["-std=c++23".into(), "-Wno-everything".into()], &Map::Identity)
    };
    let (one, two) = (read("before.cpp", a), read("after.cpp", b));
    for (left, right) in [(&one, &two), (&two, &one)] {
        let c = compare(&left.outcome, &right.outcome);
        let found = rows(&c, left, right, false);
        assert_eq!(c.unit, UnitVerdict::Unknown(None), "{a}\n{found:?}");
        assert!(
            found.iter().any(|(n, v, live)| *live && n.contains(name) && v == reason),
            "{a}\n{found:?}"
        );
    }
}

#[test]
fn a_default_argument_does_not_define_its_closure_in_a_specialization() {
    let h = "template<class T> auto h(T t) { return sizeof(t); } ";
    let why = "unknown NotCovered(unwritten default-argument type)";
    for code in [
        "void g(int x = h([a=1]{return a;})) {} void f() { g(); }",
        "struct S { void m(int x = h([a=1]{return a;})); }; void S::m(int) {} void f(S& s){ s.m(); }",
        "int f() { int k(int x = h([a=1]{return a;})); return k(); }",
    ] {
        let a = format!("{h}{code}");
        unknown_pair(&a, &a.replace("a=1", "a=1L"), "h<", why);
    }
    // Only the key of k<T> names the closure. It was requested already
    // while walking h, so a cache hit must carry the same information.
    let a = "template<class T> int k() { return 0; }
             template<class T> int h(T) { return k<T>(); }
             void g(int x = h([a=1]{return a;})) {} void f() { g(); }";
    unknown_pair(a, &a.replace("a=1", "a=1L"), "k<", why);

    let a = "template<class T> struct V { V(T a): t(a) {} virtual ~V() {} T t; };
             template<class T> V<T>* mk(T t) { return new V<T>(t); }
             void g(void* x = mk([a=1] { return a; })) {} void f() { g(); }";
    let b = a.replace("a=1", "a=1L");
    unknown_pair(a, &b, "V<", "unknown NotCovered(class)");
    unknown_pair(a, &b, "::~V()", why);
}

const USED_MEMBER: &str = "struct L { __attribute__((used)) static int k() { return 1; } };";

#[test]
fn unused_defaults_can_still_emit_a_definition() {
    let why = "unknown NotCovered(unwritten default-argument definition)";
    for (text, row) in [
        ("void g(int x = @) {}", "g(int)"),
        ("void g(int x = @);", "g(int)"),
        ("void g(int x = @); void g(int) {}", "g(int)"),
        ("struct S { void m(int x = @); }; void S::m(int) {}", "S::m(int)"),
        ("int f() { int k(int x = @); return 0; }", "f()::k(int)"),
        ("void g() { auto a = [](int x = @) {}; }", "::operator()(int)"),
        ("void g(int x = [] { return @; }()) {}", "g(int)"),
        ("void g(int x = [](int y = @) { return y; }()) {}", "g(int)"),
    ] {
        let a = text.replace('@', &format!("[] {{ {USED_MEMBER} return L::k(); }}()"));
        unknown_pair(&a, &a.replace("return 1;", "return 2;"), row, why);
    }
    for text in [
        "void g(int x = [] { enum E { n = 1 }; return n; }()) {}",
        "void g(int x = []() __attribute__((used)) { return 1; }()) {}",
    ] {
        unknown_pair(text, &text.replace('1', "2"), "g(int)", why);
    }
}

#[test]
fn plain_default_closures_keep_their_existing_verdicts() {
    let a = "void g(int v = []{return 1;}()) {} void f() { g(); } void z() { g(); }";
    let b = a.replace("return 1;", "return 2;");
    let wrong = inline_pair(
        a,
        &b,
        "identity
        unit unknown
        equal g
        unknown NotCovered(CXXDefaultArgExpr) f
        unknown NotCovered(CXXDefaultArgExpr) z",
    );
    assert!(wrong.is_empty(), "{wrong}");
    let unused = "void g(int v = []{return 1;}());";
    assert!(inline_pair(unused, unused, "identity\nunit equal").is_empty());
}

#[test]
fn a_forced_local_member_outside_a_numbered_body_is_not_equal() {
    for text in [
        "template<class T = decltype([] { @ return 0; })> struct S {};",
        "auto f() -> decltype([] { @ return 0; }) { return {}; }",
        "void f() noexcept([] { @ return true; }()) {}",
        "struct S { int b : [] { @ return 3; }(); };",
        "enum E { a = [] { @ return 1; }() };",
        "using T = decltype([] { @ return 0; });",
        "template<auto> struct S {}; void f() { S<[] { @ }> s; }",
    ] {
        let a = text.replace('@', USED_MEMBER);
        unknown_pair(
            &a,
            &a.replacen("return 1;", "return 2;", 1),
            "L::k()",
            "unknown NotCovered(emitted member outside a numbered scope)",
        );
    }
}

const DEFAULT_WITH_CLOSURE: &str = "template<class T> auto h(T t) { return sizeof(t); }
    void g(int x = h([a=1]{return a;})) {}";

#[test]
fn unwritten_default_type_changes_the_keyed_specialization_row() {
    let dir = scratch::scratch("default-specialization");
    let read = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap();
        side(&p, &["-std=c++23".into()], &Map::Identity)
    };
    let a = format!("{DEFAULT_WITH_CLOSURE} int f() {{ g(); return 0; }}");
    let one = read("before.cpp", &a);
    let two = read("after.cpp", &a.replace("a=1", "a=1L"));
    for (left, right) in [(&one, &two), (&two, &one)] {
        let c = compare(&left.outcome, &right.outcome);
        // A second, unkeyed diagnostic for h cannot stand in for the
        // specialization itself. Its key must pair the two declarations.
        let mut paired = c.rows.iter().filter(|r| {
            r.before.is_some_and(|d| left.names[&d.index()].starts_with("h<"))
                && r.after.is_some_and(|d| right.names[&d.index()].starts_with("h<"))
        });
        let row = paired.next().expect("paired specialization of h");
        assert!(row.live && paired.next().is_none());
        assert_eq!(
            verdict_text(row.verdict),
            "unknown NotCovered(unwritten default-argument type)"
        );
    }
}

#[test]
fn an_unrelated_row_does_not_inherit_default_types() {
    let text = format!("{DEFAULT_WITH_CLOSURE} int plain(int v) {{ return v; }}");
    rows_are("plain", &["-std=c++23"], &[(&text, &text)], RowVerdict::Equal);
}

fn forced_in_alias(attr: &str) {
    let a = format!(
        "int gv; using T = decltype([] {{
        struct L {{ __attribute__(({attr})) static void k() {{ gv=1; }} }};
        return 0;
    }});"
    );
    unknown_pair(
        &a,
        &a.replace("gv=1", "gv=2"),
        "L::k()",
        "unknown NotCovered(emitted member outside a numbered scope)",
    );
}

#[test]
fn a_constructor_in_an_alias_forces_emission() {
    forced_in_alias("constructor");
}

#[test]
fn a_destructor_in_an_alias_forces_emission() {
    forced_in_alias("destructor");
}

#[test]
fn a_numbered_inner_closure_can_have_an_unnumbered_owner() {
    let a = format!("using T = decltype([] {{ return [] {{ {USED_MEMBER} return 0; }}; }});");
    unknown_pair(
        &a,
        &a.replace("return 1;", "return 2;"),
        "L::k()",
        "unknown NotCovered(emitted member outside a numbered scope)",
    );
}

#[test]
fn a_numbered_closure_in_a_body_needs_no_extra_diagnostic() {
    let a = format!("inline void f() {{ auto l = [] {{ {USED_MEMBER} return 0; }}; }}");
    let b = a.replace("return 1;", "return 2;");
    let wrong = inline_pair(&a, &b, "identity\nunit different\ndifferent f");
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_parameter_bound_is_not_a_default_argument() {
    let text = "void g(int (&a)[sizeof([]{ enum E{n=1}; return 0; }())]) {}";
    let wrong = inline_pair(text, text, "identity\nunit equal\nequal g");
    assert!(wrong.is_empty(), "{wrong}");
}

/// The unit verdicts of `cases` in both orders that are not among
/// `allowed`.
fn units_beside(allowed: &[&str], args: &[&str], cases: &[(&str, &str)]) -> String {
    let dir = scratch::scratch("outcome-units");
    let mut line = vec!["-Wno-everything".to_owned()];
    line.extend(args.iter().map(|&a| a.to_owned()));
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        side(&p, &line, &Map::Identity).outcome
    };
    let mut wrong = String::new();
    for (before, after) in cases {
        let (b, a) = (write("before.cpp", before), write("after.cpp", after));
        for c in [compare(&b, &a), compare(&a, &b)] {
            let unit = match c.unit {
                UnitVerdict::Equal => "equal",
                UnitVerdict::EqualInCore => "equal-in-core",
                UnitVerdict::Unknown(_) => "unknown",
                UnitVerdict::Different => "different",
            };
            if !allowed.contains(&unit) {
                let _ = writeln!(wrong, "{unit} {args:?}\n    {before}\n    {after}");
            }
        }
    }
    wrong
}

/// Code generation emits something else for the two units.
fn never_equal(args: &[&str], cases: &[(&str, &str)]) {
    let wrong = units_beside(&["unknown", "different"], args, cases);
    assert!(wrong.is_empty(), "\n{wrong}");
}

fn units_equal(args: &[&str], cases: &[(&str, &str)]) {
    let wrong = units_beside(&["equal"], args, cases);
    assert!(wrong.is_empty(), "\n{wrong}");
}

const X86: &str = "--target=x86_64-unknown-linux-gnu";

/// A variable is emitted when a declaration of it is a definition, with an
/// initializer or without.
#[test]
fn a_variable_without_an_initializer_has_a_row() {
    let mut wrong = String::new();
    for (before, after, expect) in [
        (
            "void g() { extern int v; }",
            "void g() { extern int v; } int v;",
            "unit different\nequal f\nequal g\nadded g()::v",
        ),
        ("", "int v;", "unit different\nequal f\nadded v"),
        ("int v;", "long v;", "unit unknown\nequal f\nunknown NotCovered(variable) v"),
        (
            "char buf[4096];",
            "char buf[8];",
            "unit unknown\nequal f\nunknown NotCovered(variable) buf",
        ),
        (
            "template<class T> T v;",
            "template<class T> T v; template int v<int>;",
            "unit different\nequal f\nadded v<int>",
        ),
        (
            "__attribute__((section(\"set\"), used)) int a;",
            "__attribute__((section(\"set\"), used)) int a; __attribute__((section(\"set\"), used)) int b;",
            "unit different\nequal f\nunknown NotCovered(variable) a\nadded b",
        ),
    ] {
        let unit = |text: &str| format!("{text}\nint f() {{ return 0; }}");
        wrong += &inline_pair(&unit(before), &unit(after), expect);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    never_equal(
        &[],
        &[
            ("", "thread_local int v;"),
            ("", "__attribute__((weak)) int v;"),
            ("", "alignas(64) int v;"),
            ("", "namespace n { int v; }"),
            ("", "extern \"C\" { int v; }"),
            ("", "extern int v = 1;"),
            ("", "extern const int v; const int v = 1;"),
            ("", "__attribute__((used)) inline int v;"),
            ("", "__attribute__((used)) static int v;"),
            ("", "template<class T> T v; template<> int v<int>;"),
            ("struct S { static int v; };", "struct S { static int v; }; int S::v;"),
            ("int v;", "int v; extern __attribute__((visibility(\"hidden\"))) int v;"),
            ("extern \"C\" int f() { return 1; }", "extern \"C\" { int f() { return 1; } int v; }"),
        ],
    );
    // These define nothing.
    units_equal(
        &[],
        &[
            ("int f() { return 1; }", "extern int v; int f() { return 1; }"),
            ("int f() { return 1; }", "template<class T> T v; int f() { return 1; }"),
        ],
    );
}

/// What code generation emits without a body or a `}`.
#[test]
fn what_is_emitted_without_a_definition_has_a_row() {
    never_equal(
        &[X86],
        &[
            ("", "__attribute__((cpu_dispatch(ivybridge, atom))) void d(void);"),
            (
                "__attribute__((cpu_dispatch(ivybridge, atom))) void d(void);",
                "__attribute__((cpu_dispatch(generic, atom))) void d(void);",
            ),
            (
                "extern \"C\" int f() { return 1; } extern \"C\" int g();",
                "extern \"C\" int f() { return 1; } extern \"C\" int g() __attribute__((alias(\"f\")));",
            ),
            (
                "extern \"C\" void *f() { return 0; } extern \"C\" int g();",
                "extern \"C\" void *f() { return 0; } extern \"C\" int g() __attribute__((ifunc(\"f\")));",
            ),
        ],
    );
    // An enumeration with a fixed type is complete where it is declared.
    never_equal(
        &[],
        &[
            ("enum E : int; void f(E) {}", "enum E : long; void f(E) {}"),
            ("enum class E; void f(E) {}", "enum class E : char; void f(E) {}"),
            (
                "enum E : int; int f(E *p) { return *p; }",
                "enum __attribute__((may_alias)) E : int; int f(E *p) { return *p; }",
            ),
        ],
    );
}

/// Code generation reads some facts of a function from another declaration
/// than its definition, or from any of them.
#[test]
fn a_fact_of_another_declaration_changes_the_row() {
    let later = |a: &str| format!("int f(int *p) {{ return *p; }} {a} int f(int *p);");
    let first = |a: &str| format!("{a} int f(int *p); int f(int *p) {{ return *p; }}");
    let attr = |a: &str| format!("__attribute__(({a}))");
    for a in ["cold", "section(\"x\")", "visibility(\"hidden\")", "weak", "used", "target(\"avx\")"]
    {
        never_equal(&[X86], &[(&first(""), &first(&attr(a)))]);
    }
    // It makes another version of the function.
    never_equal(&[X86], &[(&later(""), &later(&attr("target(\"avx\")")))]);
    // Sema drops these after the definition.
    for a in ["cold", "section(\"x\")", "visibility(\"hidden\")", "weak", "used"] {
        units_equal(&[X86], &[(&later(""), &later(&attr(a)))]);
    }
    never_equal(
        &[],
        &[
            // The label.
            ("int f() { return 1; }", "int f() asm(\"x\"); int f() { return 1; }"),
            // The linkage.
            ("int f() { return 1; }", "extern \"C\" int f(); int f() { return 1; }"),
            ("int f() { return 1; }", "static int f(); int f() { return 1; }"),
            ("int f() { return 1; }", "inline int f(); int f() { return 1; }"),
            // The exception specification.
            ("int f() { return 1; }", "int f() noexcept; int f() noexcept { return 1; }"),
            // `maybe_undef` counts on the declaration that a call names.
            (
                "void m(int x); void m(int x); void g(int a) { m(a); }",
                "void m(int x __attribute__((maybe_undef))); void m(int x); void g(int a) { m(a); }",
            ),
            (
                "void m(int x) {} void m(int x); void g(int a) { m(a); }",
                "void m(int x) {} void m(int x __attribute__((maybe_undef))); void g(int a) { m(a); }",
            ),
            (
                "void m(int x) {} void g(int a) { m(a); } void m(int x __attribute__((maybe_undef)));",
                "void m(int x) {} void m(int x __attribute__((maybe_undef))); void g(int a) { m(a); }",
            ),
        ],
    );
    // The first declaration of a system header can say more than the
    // definition, and the symbol has the argument of its attribute.
    let header = |spec: &str| {
        format!(
            "# 1 \"h.h\" 1 3\nextern \"C\" int f(int) {spec};\n# 2 \"a.cpp\" 2\nvoid x(); extern \"C\" int f(int a) {{ x(); return a; }}"
        )
    };
    rows_are("f", &[], &[(&header(""), &header("noexcept"))], RowVerdict::Different);
    let sized = |n: &str| {
        let p = |n: &str| format!("int m(void *const p __attribute__((pass_object_size({n}))))");
        format!("{}; {} {{ return 1; }}", p(n), p("0"))
    };
    never_equal(&[], &[(&sized("0"), &sized("1"))]);
    // The pattern gets the attribute after the function was instantiated.
    let pattern = |a: &str| {
        format!(
            "template<class T> int f(T x); int g() {{ return f(1); }} template<class T> {a} int f(T x) {{ return x; }}"
        )
    };
    units_equal(&[X86], &[(&pattern(""), &pattern("[[maybe_unused]]"))]);
    for a in ["used", "retain", "returns_twice"] {
        rows_are("f<int>", &[X86], &[(&pattern(""), &pattern(&attr(a)))], RowVerdict::Different);
    }
    for a in ["weak", "visibility(\"hidden\")"] {
        never_equal(&[X86], &[(&pattern(""), &pattern(&attr(a)))]);
    }
    // A call passes the size that the attribute's argument asks for.
    let size = |n: &str| {
        format!(
            "int m(void *const p __attribute__((pass_object_size({n})))); int f() {{ char b[4]; return m(b); }}"
        )
    };
    rows_are("f", &[], &[(&size("0"), &size("1"))], RowVerdict::Different);
    let dynamic = size("0").replace("pass_object_size", "pass_dynamic_object_size");
    rows_are("f", &[], &[(&size("0"), &dynamic)], RowVerdict::Different);
    let contract = (
        "int f(int a); int f(int a) { return a; }",
        "int f(int a) pre(a > 0); int f(int a) { return a; }",
    );
    never_equal(&["-std=c++26", "-fcontracts"], &[contract]);
    // `inline` on any declaration makes a constexpr function's hint.
    rows_are(
        "f",
        &[],
        &[(
            "constexpr int f(); constexpr int f() { return 1; }",
            "inline constexpr int f(); constexpr int f() { return 1; }",
        )],
        RowVerdict::Different,
    );
    // Visibility that is written stays under `-fvisibility=hidden`.
    let shown = "__attribute__((visibility(\"default\")))";
    never_equal(
        &["-fvisibility=hidden"],
        &[
            ("int f() { return 1; }", &format!("{shown} int f(); int f() {{ return 1; }}")),
            (
                "namespace n { int f() { return 1; } }",
                &format!("namespace n {shown} {{ int f() {{ return 1; }} }}"),
            ),
        ],
    );
}

#[test]
fn a_declaration_that_adds_no_fact_changes_nothing() {
    units_equal(
        &[],
        &[
            ("int f(int x) { return x; }", "int f(int); int f(int x) { return x; }"),
            ("int f(int x) { return x; }", "extern int f(int); int f(int x) { return x; }"),
            (
                "inline int f(int x) { return x; }",
                "inline int f(int); inline int f(int x) { return x; }",
            ),
            ("inline int f(int x) { return x; }", "inline int f(int); int f(int x) { return x; }"),
            (
                "constexpr int f(int x) { return x; }",
                "constexpr int f(int); constexpr int f(int x) { return x; }",
            ),
            (
                "__attribute__((cold)) int f(int x) { return x; }",
                "__attribute__((cold)) int f(int); int f(int x) { return x; }",
            ),
            (
                "namespace n { int f(int x) { return x; } }",
                "namespace n { int f(int); } int n::f(int x) { return x; }",
            ),
        ],
    );
}

/// The symbol of a function holds facts that its key does not.
#[test]
fn a_fact_of_the_linkage_name_alone_changes_the_row() {
    let tag = "__attribute__((abi_tag(\"t\")))";
    let tagged = |text: &str| (text.replace('@', ""), text.replace('@', tag));
    for text in [
        "struct @ S; void f(S *) {}",
        "struct @ S; S *f() { return 0; }",
        "enum @ E : int; void f(E) {}",
        "template<class T> struct @ S; void f(S<int> *) {}",
        "template<class> struct @ X; template<template<class> class> struct Y; void f(Y<X> *) {}",
        "inline namespace n @ { struct S; } S *f() { return 0; }",
        "extern int v @; template<int *> void f() {} void g() { f<&v>(); }",
    ] {
        let (before, after) = tagged(text);
        never_equal(&[], &[(&before, &after)]);
    }
    let pointer = |spec: &str| {
        format!("template<class T> void f(void (*)() {spec}) {{}} void g() {{ f<int>(0); }}")
    };
    let boxed = |spec: &str| {
        format!(
            "template<class T> struct Box; template<class T> void f(Box<void() {spec}> *) {{}} void g() {{ f<int>(0); }}"
        )
    };
    let (zero, one) = ("noexcept(sizeof(T) > 0)", "noexcept(sizeof(T) > 1)");
    never_equal(
        &["-std=c++11"],
        &[
            (&pointer(one), &pointer(zero)),
            (&pointer(""), &pointer("throw(T)")),
            (&boxed(""), &boxed(zero)),
        ],
    );
}

/// A caller is `nounwind` when its callees are known not to throw, which a
/// body says once it is emitted; start-up functions run in order.
#[test]
fn the_order_of_emission_changes_the_unit() {
    let t = "template<class T> int t(T) { return 1; }";
    let chain = "inline int h() { return 1; } inline int n() noexcept { return h(); }";
    let with = |base: &str, more: &str| format!("{base} {more}");
    let listed = |a: &str| {
        let f = |name: &str| format!("__attribute__(({a})) void {name}() {{}}");
        (with(&f("a"), &f("b")), with(&f("b"), &f("a")))
    };
    never_equal(
        &[],
        &[
            (
                "int f() { return 1; } int u() { return f(); }",
                "int f(); int u() { return f(); } int f() { return 1; }",
            ),
            (
                "namespace n { int f() { return 1; } } int u() { return n::f(); }",
                "namespace n { int f(); } int u() { return n::f(); } int n::f() { return 1; }",
            ),
            (
                &with(chain, "int a() { return n(); } int b() { return h(); }"),
                &with(chain, "int b() { return h(); } int a() { return n(); }"),
            ),
            (
                &with(t, "template int t<int>(int); int a() { return t(1); }"),
                &with(t, "int a() { return t(1); } template int t<int>(int);"),
            ),
            (
                &with(t, "template<> int t<int>(int) { return 2; } int a() { return t(1); }"),
                &with(
                    t,
                    "template<> int t<int>(int); int a() { return t(1); } template<> int t<int>(int) { return 2; }",
                ),
            ),
            (
                "template<class T> __attribute__((used)) void t(T) {} void a() { t(1); } void b() { t(1L); }",
                "template<class T> __attribute__((used)) void t(T) {} void b() { t(1L); } void a() { t(1); }",
            ),
        ],
    );
    for a in ["constructor", "destructor", "used", "used, retain", "constructor(200)"] {
        let (before, after) = listed(a);
        never_equal(&[], &[(&before, &after)]);
        units_equal(&[], &[(&before, &before), (&after, &after)]);
    }
    // Nothing depends on the order of these.
    units_equal(
        &[],
        &[
            (
                "int a() { return 1; } int b() { return 2; }",
                "int b() { return 2; } int a() { return 1; }",
            ),
            (
                "int g() { return 1; } int a() { return g(); } int b() { return g(); }",
                "int g() { return 1; } int b() { return g(); } int a() { return g(); }",
            ),
            (
                "int f() noexcept { return 1; } int u() { return f(); }",
                "int f() noexcept; int u() { return f(); } int f() noexcept { return 1; }",
            ),
            (
                &with(t, "int a() { return t(1); } int b() { return t(1); }"),
                &with(t, "int b() { return t(1); } int a() { return t(1); }"),
            ),
        ],
    );
}

/// A specialization that is written with a pack names another spelling of
/// itself.
#[test]
fn a_specialization_written_with_a_pack_has_its_facts() {
    let ints = |of: &str, ns: &str| {
        format!(
            "template <class T, T... I> struct Seq {{ }};
             template <class... T> using For = __make_integer_seq<Seq, {of}, sizeof...(T)>;
             namespace {ns} {{ template <class... T> int g() {{ return For<T...>(), 7; }} }}
             int main() {{ return {ns}::g<int>() - 7; }}"
        )
    };
    let rest = |of: &str| {
        format!(
            "unknown NotCovered(class) Seq<{of}, 0>\nunknown NotCovered(declared) Seq<{of}, 0>::Seq"
        )
    };
    let same = format!("unit unknown\nequal legacy::g<int>\nequal main\n{}", rest("int"));
    let mut wrong = inline_pair(&ints("int", "legacy"), &ints("int", "legacy"), &same);
    wrong += &inline_pair(
        &ints("int", "legacy"),
        &ints("int", "acme"),
        &format!("move legacy -> acme: g\n{same}"),
    );
    assert!(wrong.is_empty(), "\n{wrong}");
    rows_are(
        "legacy::g<int>",
        &[],
        &[(&ints("int", "legacy"), &ints("long", "legacy"))],
        RowVerdict::Different,
    );
    // The constructor that `std::pair` has for `std::piecewise_construct`.
    let pair = |arg: &str| {
        format!(
            "template<class... A> struct Tup {{}}; struct P {{ int v; template<class... A, class... B> P(int, Tup<A...>, Tup<B...>) : v(1) {{}} }};
             typedef int I __attribute__((aligned(64))); int f(I *p) {{ P q(1, Tup<{arg} &&>(), Tup<>()); return q.v; }}"
        )
    };
    rows_are("f", &[], &[(&pair("int"), &pair("int"))], RowVerdict::Equal);
    rows_are("f", &[], &[(&pair("int"), &pair("long"))], RowVerdict::Different);
}
