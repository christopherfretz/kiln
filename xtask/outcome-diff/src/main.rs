//! The worker of `cargo xtask outcome-diff` (docs/VALIDATION.md "Outcome
//! differential"): the pairs that one generator makes of one file, and the
//! assertions of docs/design/wp-6891-outcome-digest.md, 5.5, on each.
//!
//! ```text
//! kiln-outcome-diff <generator> <source> <scratch directory> <argument>...
//! ```
//!
//! It is a program of its own so that `xtask` does not link the compiler,
//! and so that a crash of the compiler ends the work on one file only. It
//! prints a line per finding, its fields separated by tabs:
//!
//! ```text
//! pair <label> <verdict> <reasons> <ir> <functions> <undecided>
//! accounted <label> <owned> <reached> <undecided>
//! violation <assertion> <row> <label> <detail>
//! unequal <label> <verdict and row>...
//! ```
//!
//! With `touched` for the generator it edits nothing. It generates the code
//! of the file and holds what that touched against the live rows:
//!
//! ```text
//! count <what> <number>
//! fault <use> <kind and entity> <gap> <reader>
//! deferred <function>
//! ```
#![forbid(unsafe_code)]

mod components;
mod generate;
mod ir;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use kiln_abi::mangle::{AnonIds, Structor, mangle_structor};
use kiln_ast::decl::ConstexprKind;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end, run_front_end_unit};
use kiln_driver::outcome::{
    Comparison, OutcomeMap, RowKind, RowPair, RowVerdict, TouchedReport, UnitOutcome, UnitVerdict,
    compare, unit_outcome,
};
use kiln_driver::{DeclIdentityMove, Io, NamespaceRename, SharedWriter};

use generate::{Edit, Generator, Map};
use ir::{Item, Moved, Names};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [generator, source, scratch, rest @ ..] = &args[..] else {
        eprintln!("usage: kiln-outcome-diff <generator> <source> <scratch> <argument>...");
        return ExitCode::from(2);
    };
    if generator == "touched" {
        return exit(source, touched(Path::new(source), rest));
    }
    let Some(generator) = Generator::parse(generator) else {
        eprintln!("kiln-outcome-diff: no generator `{generator}`");
        return ExitCode::from(2);
    };
    exit(source, run(generator, Path::new(source), Path::new(scratch), rest))
}

fn exit(source: &str, r: Result<(), String>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kiln-outcome-diff: {source}: {e}");
            ExitCode::from(2)
        }
    }
}

/// The unit as a command line. Both texts of a pair are written to one
/// path in turn, so that no name of a file differs.
struct Unit {
    path: PathBuf,
    args: Vec<String>,
}

impl Unit {
    fn write(&self, text: &str) -> Result<(), String> {
        std::fs::write(&self.path, text).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// `f` over the parse of what was written last; `None` when it has an
    /// error or is not complete.
    fn parse<R: Send>(
        &self,
        decl_extents: bool,
        f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
    ) -> Result<Option<R>, String> {
        let mut line = vec!["-fsyntax-only".to_owned()];
        line.extend(self.args.iter().cloned());
        line.push(self.path.display().to_string());
        let mut options = FrontEndOptions::default();
        options.decl_extents = decl_extents;
        let report = run_front_end("kiln++", &line, options, f).map_err(|e| format!("{e:?}"))?;
        Ok(report.value.filter(|_| report.errors == 0 && report.unit_end.is_complete()))
    }

    /// The LLVM IR of what was written last, at `-O0`, without debug
    /// information and before any pass of the back end.
    fn ir(&self) -> Option<String> {
        let mut line: Vec<String> = self.args.clone();
        line.extend(
            ["-S", "-emit-llvm", "-O0", "-Xclang", "-disable-llvm-passes", "-w", "-o", "-"]
                .map(str::to_owned),
        );
        line.push(self.path.display().to_string());
        let out = Captured::default();
        // On a stack as large as the executable gives its own thread.
        let size = kiln_driver::templ_opts::stack_size_of(&line);
        let status = std::thread::scope(|s| {
            let run = || {
                let io = Io {
                    stdout: Box::new(out.clone()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                };
                kiln_driver::run(&line, io)
            };
            std::thread::Builder::new().stack_size(size).spawn_scoped(s, run).ok()?.join().ok()
        });
        let bytes = std::mem::take(&mut *out.0.lock().unwrap_or_else(PoisonError::into_inner));
        (status == Some(0)).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What assertion 2 has to know of an entity, by its id in one parse.
#[derive(Clone, Debug)]
struct Facts {
    symbols: Vec<String>,
    /// Its row can matter to a function that does not name its symbol: a
    /// type, or what the constant evaluator can read.
    anywhere: bool,
}

struct Side {
    outcome: UnitOutcome,
    facts: HashMap<DeclId, Facts>,
    table: bool,
}

fn side(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> Side {
    let outcome = unit_outcome(fe, map);
    let mut ids = AnonIds::new().with_clang_compat(fe.parse_options.clang_compat);
    let rows = outcome.rows.values().chain(&outcome.unkeyed);
    let facts = rows
        .filter(|r| r.live)
        .map(|r| (r.decl, facts(fe.ast, &mut ids, r.kind, r.decl)))
        .collect();
    Side { outcome, facts, table: kiln_driver::outcome::walker_config_of(fe).literal_table }
}

fn facts(ast: &Ast, ids: &mut AnonIds, kind: RowKind, d: DeclId) -> Facts {
    let function = ast.redecls_of(d).any(|r| {
        ast.decls.function(r).is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
    });
    let constant = ast.redecls_of(d).any(|r| {
        ast.decls.var(r).is_some_and(|v| v.spec.is_constexpr() || v.spec.is_constinit())
            || ast.decls.var(r).is_some()
                && ast.decls.get(r).ty().is_some_and(|t| {
                    ast.types.effective_quals(t).is_const() || ast.types.is_reference(t)
                })
    });
    let has_symbol = ast.decls.function(d).is_some() || ast.decls.var(d).is_some();
    let anywhere = match kind {
        RowKind::Class | RowKind::Enumeration | RowKind::MemberInit => true,
        RowKind::Function | RowKind::Variable | RowKind::Declared => function || constant,
    };
    let symbols = if has_symbol {
        let all = [Structor::Complete, Structor::Base, Structor::Deleting];
        let names: BTreeSet<String> =
            all.into_iter().map(|v| mangle_structor(ast, ids, d, v)).collect();
        names.into_iter().collect()
    } else {
        Vec::new()
    };
    Facts { symbols, anywhere }
}

/// The side before the edit, under its map.
fn before(fe: &FrontEnd<'_, '_>, map: &Map) -> Result<Side, String> {
    fn path(p: &[String]) -> Vec<&str> {
        p.iter().map(String::as_str).collect()
    }
    Ok(match map {
        Map::Identity => side(fe, OutcomeMap::Identity),
        Map::Rename { from, to } => {
            let (from, to) = (path(from), path(to));
            side(fe, OutcomeMap::Namespace(NamespaceRename { from: &from, to: &to }))
        }
        Map::Move { from, to, name, kind, symbol: _ } => {
            let moved = generate::named_at(fe, *name, *kind).ok_or("the declaration is gone")?;
            let (from, to) = (path(from), path(to));
            let rename = NamespaceRename { from: &from, to: &to };
            let m = DeclIdentityMove::new(fe.ast, fe.sm, rename, &[moved], &[])
                .map_err(|e| format!("{e:?}"))?;
            side(fe, OutcomeMap::Move(&m))
        }
    })
}

fn run(generator: Generator, source: &Path, scratch: &Path, args: &[String]) -> Result<(), String> {
    let text = std::fs::read_to_string(source).map_err(|e| e.to_string())?;
    let name = source.file_name().ok_or("no file name")?;
    let directory = source.parent().unwrap_or(Path::new("."));
    let mut args = args.to_vec();
    args.extend(["-iquote".to_owned(), directory.display().to_string()]);
    let unit = Unit { path: scratch.join(name), args };
    unit.write(&text)?;
    let mut failed = None;
    let edits = generate::edits(generator, &text, |f| match unit.parse(true, |fe| f(fe)) {
        Ok(Some(())) => {}
        Ok(None) => failed = Some("errors".to_owned()),
        Err(e) => failed = Some(e),
    });
    if let Some(why) = failed {
        // The unit itself is no pair.
        return report(&[&["unit", &why]]);
    }
    if edits.is_empty() {
        return report(&[&["unit", "nothing to edit"]]);
    }
    let sides =
        unit.parse(false, |fe| edits.iter().map(|e| before(fe, &e.map)).collect::<Vec<_>>())?;
    let Some(sides) = sides else { return report(&[&["unit", "errors"]]) };
    let Some(first) = unit.ir() else { return report(&[&["unit", "no IR"]]) };
    for (edit, side) in edits.iter().zip(sides) {
        let label = edit.label.replace(['\t', '\n'], " ");
        match side {
            Err(why) => report(&[&["pair", &label, "map-refused", &why, "-", "0", "0"]])?,
            Ok(b) => pair(&unit, generator, edit, &label, &b, (&text, &first), report)?,
        }
    }
    Ok(())
}

/// `name` with the file name alone where it says where a closure or an
/// unnamed class is written (`(lambda at <path>:<line>:<column>)`), so that
/// it is the same wherever the headers are.
fn without_directories(name: &str) -> String {
    let mut parts = name.split(" at ");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let path = part.split(':').next().unwrap_or_default();
        out.push_str(" at ");
        out.push_str(&part[path.rfind('/').map_or(0, |i| i + 1)..]);
    }
    out
}

/// The entities that code generation touches in the file as it is, against
/// the live rows of its outcome.
fn touched(source: &Path, args: &[String]) -> Result<(), String> {
    let mut line = vec!["-fsyntax-only".to_owned()];
    line.extend(args.iter().cloned());
    line.push(source.display().to_string());
    let set =
        run_front_end_unit("kiln++", &line, FrontEndOptions::default(), |mut u| u.touched_set());
    let set = match set.map_err(|e| format!("{e:?}"))?.value {
        Some(Ok(Some(set))) => set,
        Some(Err(why)) => return report(&[&["unit", &format!("no code: {why}")]]),
        Some(Ok(None)) | None => return report(&[&["unit", "errors"]]),
    };
    let mut lines: Vec<Vec<String>> = Vec::new();
    let mut count = |what: String, n: usize| {
        lines.push(vec!["count".to_owned(), what, n.to_string()]);
    };
    for (what, n) in &set.touched {
        count(format!("touched {what}"), *n);
    }
    for (kind, n) in &set.own {
        count(format!("symbol of no entity, {kind}"), *n);
    }
    let TouchedReport { live, held, shared, unknown_rows, exempt, masked, faults } = &set.report;
    if let Some(why) = set.unknown {
        count(format!("unit without rows, {why}"), 1);
    } else {
        count("in a live row".to_owned(), *live);
        count("inside a live row".to_owned(), *held);
        count("in a live row of two entities".to_owned(), *shared);
        count("live rows unknown".to_owned(), *unknown_rows);
    }
    for (kind, n) in exempt {
        count(format!("exempt, {kind}"), *n);
    }
    for (why, n) in masked {
        count(format!("in no live row, needed by an unknown one, {why}"), *n);
    }
    for f in faults {
        lines.push(vec![
            "fault".to_owned(),
            f.what.to_string(),
            // A line of the pinned list cannot end in an empty name.
            match without_directories(&f.name) {
                n if n.is_empty() => format!("{} (unnamed)", f.kind),
                n => format!("{} {n}", f.kind),
            },
            f.gap.to_string(),
            without_directories(f.reader.as_deref().unwrap_or_default()),
        ]);
    }
    for symbol in &set.unaccounted {
        let kind = "created past the recording".to_owned();
        lines.push(vec![
            "fault".to_owned(),
            "symbol".to_owned(),
            symbol.clone(),
            kind,
            String::new(),
        ]);
    }
    lines.extend(set.deferred_specs.iter().map(|d| vec!["deferred".to_owned(), d.clone()]));
    let fields: Vec<Vec<&str>> =
        lines.iter().map(|l| l.iter().map(String::as_str).collect()).collect();
    report(&fields.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// Prints the lines at once: a later crash loses none.
fn report(lines: &[&[&str]]) -> Result<(), String> {
    let mut text = String::new();
    for l in lines {
        let fields: Vec<String> = l.iter().map(|f| f.replace(['\t', '\n'], " ")).collect();
        let _ = writeln!(text, "{}", fields.join("\t"));
    }
    let mut out = std::io::stdout();
    out.write_all(text.as_bytes()).and_then(|()| out.flush()).map_err(|e| e.to_string())
}

fn fixed(generator: Generator, source: &str, edited: &str) -> bool {
    matches!(generator, Generator::Rename)
        || matches!(generator, Generator::Literal) && source.len() == edited.len()
}

fn pair(
    unit: &Unit,
    generator: Generator,
    edit: &Edit,
    label: &str,
    before: &Side,
    (source, before_ir): (&str, &str),
    mut report: impl FnMut(&[&[&str]]) -> Result<(), String>,
) -> Result<(), String> {
    unit.write(&edit.text)?;
    let mut skipped = |why: &str| report(&[&["pair", label, why, "", "-", "0", "0"]]);
    let Some(after) = unit.parse(false, |fe| side(fe, OutcomeMap::Identity))? else {
        return skipped("errors");
    };
    let c = compare(&before.outcome, &after.outcome);
    let Some(after_ir) = unit.ir() else { return skipped("no-ir") };
    let (names, before_ir) = match &edit.map {
        Map::Identity => (Names::Same, before_ir.to_owned()),
        Map::Rename { from, to } => {
            let last = |p: &[String]| p.last().cloned().unwrap_or_default();
            (Names::Same, ir::renamed(before_ir, &last(from), &last(to)))
        }
        Map::Move { from, to, symbol, .. } => {
            let moved = [symbol, &to[from.len()..]].concat();
            (Names::Moved(Moved::new(symbol, &moved)), before_ir.to_owned())
        }
    };
    let (items, new_items) = (ir::items(&before_ir, &names), ir::items(&after_ir, &names));
    let whole = matches!(generator, Generator::Shift | Generator::Rename);
    let found =
        if whole && before_ir == after_ir { None } else { ir::difference(&items, &new_items) };
    // For these two the whole text: also the order of the items.
    let differs = found.is_some() || whole && before_ir != after_ir;
    let mut violations = Vec::new();
    if c.unit == UnitVerdict::Equal && differs {
        let assertion = if whole { "1" } else { "4" };
        let (row, detail) = found.map_or_else(
            || ("(text)".to_owned(), first_line(&before_ir, &after_ir)),
            |d| (d.name.clone(), d.to_string()),
        );
        violations.push([assertion.to_owned(), row, detail]);
    }
    let f = functions(&c, before, &after, &edit.map, (&items, &new_items));
    if c.unit == UnitVerdict::EqualInCore {
        let result = components::check(
            &c,
            unit,
            source,
            &edit.map,
            (before, &after),
            (&items, &new_items),
            (f.judged, fixed(generator, source, &edit.text)),
        )?;
        report(&[&[
            "accounted",
            label,
            &result.owned.to_string(),
            &result.reached.to_string(),
            &result.undecided.to_string(),
        ]])?;
        violations
            .extend(result.violations.into_iter().map(|(row, why)| ["7".to_owned(), row, why]));
    }
    violations.extend(f.wrong.into_iter().map(|(row, detail)| ["2".to_owned(), row, detail]));
    let (verdict, reasons) = verdict(&c);
    let ir = if differs { "differs" } else { "same" };
    let (checked, undecided) = (f.checked.to_string(), f.undecided.to_string());
    report(&[&["pair", label, verdict, &reasons, ir, &checked, &undecided]])?;
    if differs && let Some(set) = ir::only_attributes(&before_ir, &after_ir, &names) {
        let mut line = vec!["attributes", label, verdict];
        line.extend(set.iter().map(String::as_str));
        report(&[&line])?;
    }
    for [assertion, row, detail] in &violations {
        report(&[&["violation", assertion, row, label, detail]])?;
    }
    if whole && !matches!(c.unit, UnitVerdict::Equal | UnitVerdict::EqualInCore) {
        let mut line = vec!["unequal".to_owned(), label.to_owned()];
        line.extend(unequal(&c, before, &after));
        report(&[&line.iter().map(String::as_str).collect::<Vec<_>>()])?;
    }
    Ok(())
}

fn first_line(b: &str, a: &str) -> String {
    let found = b.lines().zip(a.lines()).find(|(b, a)| b != a);
    found.map_or_else(|| "one text goes on".to_owned(), |(b, a)| format!("`{b}` became `{a}`"))
}

/// The unit verdict, and for an unknown one its reasons.
fn verdict(c: &Comparison) -> (&'static str, String) {
    match c.unit {
        UnitVerdict::Equal => ("equal", String::new()),
        UnitVerdict::EqualInCore => ("equal-in-core", String::new()),
        UnitVerdict::Different => ("different", String::new()),
        UnitVerdict::Unknown(Some((_, r))) => ("unknown", r.to_string()),
        UnitVerdict::Unknown(None) => {
            let rows = c.rows.iter().filter(|r| r.live).map(|r| r.verdict);
            let reasons: BTreeSet<String> = rows
                .chain([c.init_order])
                .filter_map(|v| match v {
                    RowVerdict::Unknown(_, r) => Some(r.to_string()),
                    RowVerdict::Equal
                    | RowVerdict::EqualInCore(_)
                    | RowVerdict::Different
                    | RowVerdict::Added
                    | RowVerdict::Removed
                    | RowVerdict::LiveOnOneSide
                    | RowVerdict::NotCompared => None,
                })
                .collect();
            let reasons: Vec<String> = reasons.into_iter().collect();
            ("unknown", if reasons.is_empty() { "unit".to_owned() } else { reasons.join(";") })
        }
    }
}

const fn is_equal(p: &RowPair) -> bool {
    matches!(p.verdict, RowVerdict::Equal)
}

/// The first live rows that are not equal.
fn unequal(c: &Comparison, before: &Side, after: &Side) -> Vec<String> {
    let mut rows: Vec<String> = c
        .rows
        .iter()
        .filter(|p| p.live && !is_equal(p) && !matches!(p.verdict, RowVerdict::EqualInCore(_)))
        .map(|p| {
            let e = p
                .before
                .and_then(|d| before.outcome.entity(d))
                .or_else(|| p.after.and_then(|d| after.outcome.entity(d)));
            let name = e.map_or("?", |e| e.name.as_str());
            let verdict = match p.verdict {
                RowVerdict::Unknown(_, r) => format!("unknown {r}"),
                v => format!("{v:?}").to_lowercase(),
            };
            format!("{verdict} {} {name}", p.kind)
        })
        .collect();
    rows.sort();
    rows.truncate(3);
    if rows.is_empty() {
        rows.push(format!("init order {:?}", c.init_order));
    }
    rows
}

#[derive(Default)]
struct Functions {
    judged: BTreeSet<String>,
    checked: usize,
    /// An item differs under an equal row, beside a row that is not equal
    /// and that the function may refer to.
    undecided: usize,
    wrong: Vec<(String, String)>,
}

/// Assertion 2. The library does not say what a row refers to. An item
/// names the symbols the function refers to; a type or a constant that is
/// not equal may be one of its references wherever it is.
fn functions(
    c: &Comparison,
    before: &Side,
    after: &Side,
    map: &Map,
    (items, new_items): (&[Item], &[Item]),
) -> Functions {
    // The IR of the first side has the new names already.
    let new_name = |s: &str| match map {
        Map::Rename { from, to } => {
            ir::renamed(s, from.last().map_or("", |f| f), to.last().map_or("", |t| t))
        }
        Map::Identity | Map::Move { .. } => s.to_owned(),
    };
    let mut anywhere = false;
    let mut unequal: BTreeSet<String> = BTreeSet::new();
    for p in c.rows.iter().filter(|p| p.live && !is_equal(p)) {
        let old = p.before.and_then(|d| before.facts.get(&d));
        for f in old.into_iter().chain(p.after.and_then(|d| after.facts.get(&d))) {
            anywhere |= f.anywhere;
            unequal.extend(f.symbols.iter().map(|s| new_name(s)));
        }
        unequal.extend(
            p.after.and_then(|d| after.facts.get(&d)).into_iter().flat_map(|f| f.symbols.clone()),
        );
    }
    let by_symbol: HashMap<&str, &Item> = items.iter().map(|i| (i.name.as_str(), i)).collect();
    let mut by_name: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in new_items {
        by_name.entry(&i.compared_name).or_default().push(i);
    }
    let mut out = Functions::default();
    for p in c.rows.iter().filter(|p| p.live && is_equal(p) && p.kind == RowKind::Function) {
        let Some(f) = p.before.and_then(|d| before.facts.get(&d)) else { continue };
        for s in &f.symbols {
            let Some(&item) = by_symbol.get(format!("@{}", new_name(s)).as_str()) else { continue };
            out.judged.insert(item.compared_name.clone());
            let same = by_name.get(item.compared_name.as_str()).unwrap_or(&NONE);
            if same.iter().any(|a| a.compared == item.compared) {
                out.checked += 1;
            } else if anywhere
                || item.symbols.iter().any(|s| unequal.contains(s))
                // A closure is in the row of its function, whose name an
                // internal symbol does not have.
                || c.rows.iter().any(|p| p.live && !is_equal(p))
                    && item.symbols.iter().any(|s| s.contains("$_"))
                // Another function no longer needs it.
                || same.is_empty() && item.discardable && c.unit != UnitVerdict::Equal
            {
                out.undecided += 1;
            } else {
                out.checked += 1;
                let one = |i: &Item| vec![i.clone()];
                let other = same.first().map_or_else(Vec::new, |a| one(a));
                let detail =
                    ir::difference(&one(item), &other).map_or_else(String::new, |d| d.to_string());
                out.wrong.push((item.name.clone(), detail));
            }
        }
    }
    out
}

static NONE: Vec<&Item> = Vec::new();

#[cfg(test)]
mod tests {
    use super::without_directories;

    #[test]
    fn a_name_has_no_directory() {
        let long = "f<(lambda at /a/b.h:1:2)>(S::(anonymous union at c/d.h:3:4))::at (int)";
        let short = "f<(lambda at b.h:1:2)>(S::(anonymous union at d.h:3:4))::at (int)";
        assert_eq!(without_directories(long), short);
        assert_eq!(without_directories(short), short);
    }
}
