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
//! live-on-one-side old::g      not compared, and the unit is different
//! not-live app::Box<int>       live on neither side
//! non-live-unequal 1           how many such pairs are known not to be
//!                              equal, without the line none
//! init-order different         the order the unit starts its variables in,
//!                              without the line equal
//! ```
//!
//! A row that no line names must be equal, or live on neither side and not
//! compared; an `equal` line says that there is such a live row. A name is the one before the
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
    init_order: String,
    non_live_unequal: usize,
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

fn parse_expect(text: &str) -> Expect {
    let mut e = Expect {
        map: Map::Identity,
        args: Vec::new(),
        unit: String::new(),
        init_order: "equal".to_owned(),
        non_live_unequal: 0,
        lines: Vec::new(),
    };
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
            "init-order" => rest.clone_into(&mut e.init_order),
            "non-live-unequal" => e.non_live_unequal = rest.parse().expect("a number"),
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

/// What differs from the `expect` file, one line each.
fn check(e: &Expect, c: &Comparison, rows: &[(String, String, bool)]) -> String {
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
        let mut expected = if verdict == "not-compared" { verdict } else { "equal" };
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
    let mut wrong = check(e, &forward, &found);
    let (first, second) =
        (side(&q, &e.args, &e.map.inverse(&before)), side(&p, &e.args, &Map::Identity));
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
        if !["equal", "not-compared"].contains(&verdict.as_str())
            && !verdict.starts_with("unknown ")
        {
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
    verdicts_of("f", cases)
}

/// The same for the row of `entity`.
fn verdicts_of(entity: &str, cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    let dir = scratch::scratch("outcome-pairs");
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{COMMON}{text}\n")).unwrap();
        side(&p, &["-Wno-everything".to_owned()], &Map::Identity)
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
            ("int f(int a) { return a; }", "int f(int a) noexcept { return a; }"),
            (
                "int f(int a) { return a; } int g1() { return f(1); }",
                "inline int f(int a) { return a; } int g1() { return f(1); }",
            ),
            (
                "int f(int a) { return a; } int g1() { return f(1); }",
                "constexpr int f(int a) { return a; } int g1() { return f(1); }",
            ),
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
    let args = ["--target=x86_64-unknown-linux-gnu".to_owned()];
    let outcome = |name: &str, cpus: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("__attribute__((cpu_dispatch({cpus}))) void f();\n")).unwrap();
        side(&p, &args, &Map::Identity).outcome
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
        same("double f() { return 1.0; }"),
        same("const char *f() { return \"a\"; }"),
        same("void f() { struct L {}; }"),
        same("void f() { enum L { l }; }"),
        same("void f() { [] {}; }"),
        same("int f() __attribute__((alias(\"no_such_symbol\")));"),
        same("extern int f __attribute__((alias(\"no_such_symbol\")));"),
        same("static int g1() __attribute__((weakref(\"o\"))); int f() { return g1(); }"),
        same("static int g1 __attribute__((weakref(\"o\"))); int f() { return g1; }"),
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
                | RowVerdict::Removed
                | RowVerdict::LiveOnOneSide
                | RowVerdict::NotCompared => false,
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
}
