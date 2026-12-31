//! `cargo xtask outcome-diff`: the outcome digest against the LLVM IR over
//! the conformance corpus (docs/VALIDATION.md "Outcome differential",
//! docs/design/wp-6891-outcome-digest.md, 5.5). Five generators edit each
//! file. A worker process per file, `xtask/outcome-diff`, makes the pairs
//! and holds the digest's verdicts against the IR of both sides. A sixth
//! pass, `touched`, edits nothing: it holds what code generation touched in
//! each file against the digest's live rows. This module picks the files and
//! judges the findings by four pinned lists.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::test::Shard;
use crate::test::directives::{self, Expect, Lang, TestSpec};
use crate::util::{CompilerKind, Profile, process};

const USAGE: &str = "\
usage: cargo xtask outcome-diff [options] [paths...]

Edits every test file under [paths...] (default: tests/conformance) that is
one valid C++ unit, and compares the verdict of the outcome digest on each
edit with the LLVM IR of both sides. The pass \"touched\" edits nothing: each
entity that code generation touched has to be in a live row of the digest
(docs/VALIDATION.md \"Outcome differential\").

options:
  --generator <name>     shift, rename, swap, literal, wrap or touched
                         (default: all)
  --shard K/N            only the files of shard K of N
  --filter <substr>      only the files whose path contains <substr>
  --worker <program>     the worker to run (default: build kiln_outcome_diff)
  --plain                do not add the builtin literal table to the file's options
  --computed <file>      pairs with a value computed from a component
                         (default: xtask/outcome-diff-computed.txt)
  --known <file>         the known violations (default: xtask/outcome-diff-known.txt)
  --misses <file>        the shift and rename pairs known not to be equal
                         (default: xtask/outcome-diff-misses.txt)
  --touched <file>       the touched entities known to be in no live row
                         (default: xtask/outcome-diff-touched.txt)
  -j, --jobs <n>         files run at once (default: the CPUs)
  -v, --verbose          list every pair
";

/// The pass that edits nothing.
const TOUCHED_PASS: &str = "touched";
const GENERATORS: [&str; 6] = ["shift", "rename", "swap", "literal", "wrap", TOUCHED_PASS];
const DEFAULT_INPUT: &str = "tests/conformance";
const KNOWN: &str = "xtask/outcome-diff-known.txt";
const COMPUTED: &str = "xtask/outcome-diff-computed.txt";
const MISSES: &str = "xtask/outcome-diff-misses.txt";
const TOUCHED: &str = "xtask/outcome-diff-touched.txt";
/// What is wrong with an exception specification in that list.
const DEFERRED: &str = "read while it is deferred";
/// In place of a row in the known list: the worker does not end well on the
/// file, which leaves out the pairs after the one that stopped it.
const WORKER: &str = "(worker)";
/// The time for all pairs of one file.
const FILE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, Default, PartialEq)]
struct Options {
    generator: Option<String>,
    shard: Option<Shard>,
    filter: Option<String>,
    worker: Option<PathBuf>,
    plain: bool,
    computed: Option<PathBuf>,
    known: Option<PathBuf>,
    misses: Option<PathBuf>,
    touched: Option<PathBuf>,
    jobs: Option<usize>,
    verbose: bool,
    paths: Vec<PathBuf>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (a.clone(), None),
        };
        let mut value = || -> Result<String, String> {
            inline.clone().or_else(|| it.next()).ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--generator" => {
                let g = value()?;
                if !GENERATORS.contains(&g.as_str()) {
                    return Err(format!("no generator `{g}` (known: {})", GENERATORS.join(", ")));
                }
                o.generator = Some(g);
            }
            "--shard" => o.shard = Some(Shard::parse(&value()?)?),
            "--filter" => o.filter = Some(value()?),
            "--worker" => o.worker = Some(value()?.into()),
            "--known" => o.known = Some(value()?.into()),
            "--misses" => o.misses = Some(value()?.into()),
            "--plain" => o.plain = true,
            "--computed" => o.computed = Some(value()?.into()),
            "--touched" => o.touched = Some(value()?.into()),
            "-j" | "--jobs" => {
                let v = value()?;
                let n = v.parse().ok().filter(|&n| n > 0);
                o.jobs = Some(n.ok_or_else(|| format!("--jobs {v}: not a count"))?);
            }
            "-v" | "--verbose" => o.verbose = true,
            f if f.starts_with('-') => return Err(format!("unknown option `{f}`")),
            _ => o.paths.push(a.into()),
        }
    }
    Ok(Some(o))
}

pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("xtask outcome-diff: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match execute(&crate::util::repo_root(), &opts) {
        Ok(r) => {
            print!("{}", r.text);
            if r.failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        Err(e) => {
            eprintln!("xtask outcome-diff: {e}");
            ExitCode::from(2)
        }
    }
}

fn build_worker(root: &Path) -> Result<PathBuf, String> {
    eprintln!("xtask outcome-diff: building the worker (kiln_outcome_diff)");
    let profile = Profile::Harness;
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["build", "--quiet", "-p", "kiln_outcome_diff", "--profile", profile.cargo_name()])
        .current_dir(root);
    let (status, _) =
        process::run_step(&mut cmd, false).map_err(|e| format!("cannot run cargo build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build -p kiln_outcome_diff failed ({status})"));
    }
    let name = format!("kiln-outcome-diff{}", std::env::consts::EXE_SUFFIX);
    Ok(crate::util::target_dir(root)?.join(profile.dir()).join(name))
}

// ---------------------------------------------------------------------------
// The files.

/// Why the test is not one valid C++ unit that can be edited by itself.
fn not_a_unit(source: &str, spec: &TestSpec) -> Option<&'static str> {
    if matches!(spec.expect, Expect::CompileFail | Expect::Pp | Expect::Ice) {
        return Some("expects an error, a preprocessed output or a crash");
    }
    if !spec.modules.is_empty()
        || !spec.units.is_empty()
        || !spec.header_units.is_empty()
        || spec.pch.is_some()
        || spec.as_header_unit
    {
        return Some("more than one unit");
    }
    if spec.skip_reason(CompilerKind::Kiln).is_some() {
        return Some("skipped for kiln");
    }
    if spec.args.iter().any(|a| a.contains("%{")) {
        return Some("placeholders");
    }
    // An edit of it changes what it includes.
    if source.contains("__FILE__") && source.contains("#include __FILE__") {
        return Some("includes itself");
    }
    None
}

/// The arguments of the test that say what the program means. What the
/// compiler writes, how far it optimizes and whether it writes debug
/// information are the worker's to say.
fn arguments(spec: &TestSpec) -> Vec<String> {
    let mut out = vec![format!("-std={}", spec.std)];
    let mut args = spec.args.iter().map(String::as_str).peekable();
    while let Some(a) = args.next() {
        let dropped = match a {
            "-S" | "-c" | "-emit-llvm" | "-fsyntax-only" | "-E" => true,
            "-o" => {
                args.next();
                true
            }
            "-Xclang" if args.peek() == Some(&"-disable-llvm-passes") => {
                args.next();
                true
            }
            _ => ["-O", "-g", "-fkiln-dump", "-fkiln-instantiation-report", "-fdump-", "-W"]
                .iter()
                .any(|p| a.starts_with(p)),
        };
        if !dropped {
            out.push(a.to_owned());
        }
    }
    out
}

#[derive(Debug)]
struct Unit {
    /// The path from the root of the repository.
    name: String,
    args: Vec<String>,
}

fn units(
    root: &Path,
    inputs: &[PathBuf],
) -> Result<(Vec<Unit>, BTreeMap<&'static str, usize>), String> {
    let mut out = Vec::new();
    let mut left_out = BTreeMap::new();
    for c in crate::test::discover::discover(root, inputs, None)? {
        if c.lang != Lang::Cxx || c.is_header {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&c.path) else {
            *left_out.entry("not UTF-8").or_default() += 1;
            continue;
        };
        let Ok(spec) = directives::parse(&source, Lang::Cxx) else {
            *left_out.entry("no valid directives").or_default() += 1;
            continue;
        };
        if let Some(why) = not_a_unit(&source, &spec) {
            *left_out.entry(why).or_default() += 1;
            continue;
        }
        out.push(Unit { name: c.name.clone(), args: arguments(&spec) });
    }
    Ok((out, left_out))
}

// ---------------------------------------------------------------------------
// The pinned lists.

/// A finding: the file, the generator, and the row or the edit. The
/// generator of a known violation can have the assertion, `swap:4`.
type Key = (String, String, String);

/// `<file> <generator>[:<assertion>] <row or edit> # <cause>` per line; a
/// line that starts with `#` is a comment.
fn parse_list(name: &str, text: &str) -> Result<BTreeMap<Key, String>, String> {
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| format!("{name}:{}: {what}", i + 1);
        let (finding, cause) =
            line.rsplit_once(" # ").ok_or_else(|| bad("`<file> <generator> <row> # <cause>`"))?;
        let mut words = finding.splitn(3, ' ');
        let (Some(file), Some(generator), Some(row)) = (words.next(), words.next(), words.next())
        else {
            return Err(bad("`<file> <generator> <row> # <cause>`"));
        };
        let (name, assertion) = generator.split_once(':').unwrap_or((generator, "2"));
        if !GENERATORS.contains(&name) || !["1", "2", "4", "7"].contains(&assertion) {
            return Err(bad(&format!("no generator `{generator}`")));
        }
        let key = (file.to_owned(), generator.to_owned(), row.trim().to_owned());
        if out.insert(key, cause.trim().to_owned()).is_some() {
            return Err(bad("listed twice"));
        }
    }
    Ok(out)
}

fn read_list(
    root: &Path,
    given: Option<&PathBuf>,
    name: &str,
) -> Result<BTreeMap<Key, String>, String> {
    let path = given.cloned().unwrap_or_else(|| root.join(name));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_list(&path.display().to_string(), &text)
}

// ---------------------------------------------------------------------------
// The findings.

#[derive(Clone, Debug, PartialEq, Eq)]
struct Violation {
    assertion: String,
    row: String,
    edit: String,
    detail: String,
}

/// What a worker said of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Findings {
    /// Why the file has no pairs.
    no_pairs: Option<String>,
    pairs: Vec<Pair>,
    violations: Vec<Violation>,
    computed: Vec<String>,
    /// Shift and rename pairs that are not equal: the edit, and its first
    /// rows.
    misses: Vec<(String, String)>,
    /// The pairs whose IR differs in function attributes only: the edit, the
    /// verdict, the attributes.
    attributes: Vec<(String, String, Vec<String>)>,
    /// What the pass `touched` counted.
    counts: Vec<(String, usize)>,
    faults: Vec<Fault>,
    /// The functions whose exception specification code generation read while
    /// it was deferred.
    deferred: Vec<String>,
    /// How the worker ended, when not well.
    ended: Option<String>,
}

/// An entity that code generation touched and that is in no live row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Fault {
    /// What was done with it, its kind and its name.
    entity: String,
    /// What is missing for it to be in one.
    gap: String,
    /// The entity whose code needed it first, or nothing.
    reader: String,
}

impl Fault {
    /// What the pinned list says before the cause: the entity and the edge
    /// that is missing. `nth` counts the faults of the file that are the
    /// same in all of it (two entities can have one name), so that one more
    /// of them is another fault.
    fn row(&self, nth: usize) -> String {
        let Self { entity, gap, reader } = self;
        let mut row = format!("{entity}: {gap}");
        if !reader.is_empty() {
            let _ = write!(row, ", for {reader}");
        }
        if nth > 1 {
            let _ = write!(row, " (number {nth})");
        }
        row
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pair {
    edit: String,
    verdict: String,
    reasons: String,
    ir_differs: bool,
    functions: usize,
    undecided: usize,
}

fn parse_findings(text: &str) -> Result<Findings, String> {
    let mut out = Findings::default();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["unit", why] => out.no_pairs = Some(why.to_owned()),
            ["pair", edit, verdict, reasons, ir, functions, undecided] => {
                let count = |n: &str| n.parse().map_err(|_| format!("bad count in `{line}`"));
                out.pairs.push(Pair {
                    edit: edit.to_owned(),
                    verdict: verdict.to_owned(),
                    reasons: reasons.to_owned(),
                    ir_differs: ir == "differs",
                    functions: count(functions)?,
                    undecided: count(undecided)?,
                });
            }
            ["computed", edit] => out.computed.push(edit.to_owned()),
            ["violation", assertion, row, edit, detail] => out.violations.push(Violation {
                assertion: assertion.to_owned(),
                row: row.to_owned(),
                edit: edit.to_owned(),
                detail: detail.to_owned(),
            }),
            ["attributes", edit, verdict, ref names @ ..] => {
                let names = names.iter().map(|&n| n.to_owned()).collect();
                out.attributes.push((edit.to_owned(), verdict.to_owned(), names));
            }
            ["unequal", edit, ref rows @ ..] => {
                out.misses.push((edit.to_owned(), rows.join("; ")));
            }
            ["count", what, n] => {
                let n = n.parse().map_err(|_| format!("bad count in `{line}`"))?;
                out.counts.push((what.to_owned(), n));
            }
            ["fault", what, entity, gap, reader] => out.faults.push(Fault {
                entity: format!("{what} {entity}"),
                gap: gap.to_owned(),
                reader: reader.to_owned(),
            }),
            ["deferred", function] => out.deferred.push(function.to_owned()),
            _ => return Err(format!("the worker said `{line}`")),
        }
    }
    Ok(out)
}

fn run_file(worker: &Path, root: &Path, scratch: &Path, generator: &str, unit: &Unit) -> Findings {
    let mut cmd = Command::new(worker);
    cmd.arg(generator).arg(&unit.name).arg(scratch).args(&unit.args).current_dir(root);
    let cmd = process::MemLimit::from_mib(process::DEFAULT_MEM_LIMIT_MIB)
        .map(|l| l.with_kiln_stack(&unit.args).wrap(&cmd));
    let mut cmd = cmd.expect("a limit");
    let ended = |why: String| Findings { ended: Some(why), ..Findings::default() };
    let out = match process::run(&mut cmd, FILE_TIMEOUT) {
        Ok(o) => o,
        Err(e) => return ended(format!("cannot run the worker: {e}")),
    };
    // What it said before it crashed counts.
    let mut found = parse_findings(&out.stdout_str()).unwrap_or_else(ended);
    if !out.success() {
        let text = out.stderr_str();
        let why = text.lines().find(|l| l.contains("panicked at") || l.contains("outcome-diff:"));
        found.ended = Some(format!("{} {}", out.describe_end(), why.unwrap_or_default()));
    }
    found
}

#[derive(Debug, Default)]
struct Totals {
    files: usize,
    no_pairs: BTreeMap<String, usize>,
    verdicts: BTreeMap<String, usize>,
    unknown: BTreeMap<String, usize>,
    pairs: usize,
    ir_differs: usize,
    functions: usize,
    undecided: usize,
    /// By verdict, the pairs whose IR differs in function attributes only,
    /// and by verdict and attribute.
    attributes: BTreeMap<String, usize>,
    attribute_names: BTreeMap<(String, String), usize>,
    computed: usize,
    violations: usize,
    known: usize,
    misses: usize,
    counts: BTreeMap<String, usize>,
    /// The faults by what is missing, and how many of them are listed.
    faults: BTreeMap<String, usize>,
    known_faults: usize,
    deferred: usize,
    ended: usize,
}

#[derive(Debug)]
struct Report {
    text: String,
    failed: bool,
}

/// The verdicts that a pair is skipped with.
const SKIPPED: [&str; 3] = ["errors", "no-ir", "map-refused"];

/// The pinned lists.
#[derive(Debug, Default)]
struct Lists {
    computed: BTreeMap<Key, String>,
    known: BTreeMap<Key, String>,
    misses: BTreeMap<Key, String>,
    touched: BTreeMap<Key, String>,
}

/// The report on what the workers found, and whether it fails the run: on a
/// violation, a miss or a touched entity outside the lists, on a listed one
/// that a file of the run no longer has, and on a worker that did not end
/// well.
fn judge(
    results: &[(&str, &str, Findings)],
    Lists { known, misses, computed, touched }: &Lists,
    verbose: bool,
) -> Report {
    let mut totals: BTreeMap<&str, Totals> = BTreeMap::new();
    let (mut bad, mut notes) = (Vec::new(), Vec::new());
    let mut met: BTreeSet<Key> = BTreeSet::new();
    let mut values = BTreeSet::new();
    let mut seen: BTreeSet<Key> = BTreeSet::new();
    let mut unreached: BTreeSet<Key> = BTreeSet::new();
    let mut ran: BTreeSet<(&str, &str)> = BTreeSet::new();
    for (file, generator, f) in results {
        let t = totals.entry(generator).or_default();
        let place = (*file, *generator);
        let key = |row: &str| key_of(place, row);
        t.files += 1;
        if let Some(why) = &f.no_pairs {
            *t.no_pairs.entry(why.clone()).or_default() += 1;
        }
        count_pairs(place, f, t, verbose, &mut notes);
        for v in &f.violations {
            let Violation { assertion, row, edit, detail } = v;
            t.violations += 1;
            // A line with an assertion is for that one only.
            let mut exact = key(row);
            exact.1 = format!("{generator}:{assertion}");
            let listed = known.get_key_value(&exact).or_else(|| known.get_key_value(&key(row)));
            if let Some((k, cause)) = listed {
                t.known += 1;
                met.insert(k.clone());
                notes.push(format!("known {file} {} {row} # {cause}", k.1));
                continue;
            }
            bad.push(format!(
                "violation of assertion {assertion}: {file} {} {row}\n    edit: {edit}\n    {detail}",
                exact.1
            ));
        }
        for edit in &f.computed {
            t.computed += 1;
            values.insert(key(edit));
            if !computed.contains_key(&key(edit)) {
                bad.push(format!(
                    "computed: {file} {generator} {edit} # value computed from a component"
                ));
            }
        }
        for (edit, rows) in &f.misses {
            t.misses += 1;
            seen.insert(key(edit));
            if !misses.contains_key(&key(edit)) {
                bad.push(format!("miss: {file} {generator} {edit} # {rows}"));
            }
        }
        for (what, n) in &f.counts {
            *t.counts.entry(what.clone()).or_default() += n;
        }
        for row in judge_touched(place, f, touched, t, &mut bad, &mut notes) {
            unreached.insert(key(&row));
        }
        if let Some(why) = &f.ended {
            t.ended += 1;
            met.insert(key(WORKER));
            if let Some(cause) = known.get(&key(WORKER)) {
                notes.push(format!("known {file} {generator} {WORKER} # {cause}"));
            } else {
                bad.push(format!("worker: {file} {generator} {WORKER} # {why}"));
            }
        } else {
            ran.insert((file, generator));
        }
    }
    let in_run = |k: &Key| ran.contains(&(k.0.as_str(), k.1.split(':').next().unwrap_or(&k.1)));
    for (file, generator, row) in known.keys().filter(|k| in_run(k) && !met.contains(*k)) {
        bad.push(format!("no longer: {file} {generator} {row}: remove it from {KNOWN}"));
    }
    for (file, generator, edit) in computed.keys().filter(|k| in_run(k) && !values.contains(*k)) {
        bad.push(format!("no longer: {file} {generator} {edit}: remove it from {COMPUTED}"));
    }
    for (file, generator, edit) in misses.keys().filter(|k| in_run(k) && !seen.contains(*k)) {
        bad.push(format!("no longer: {file} {generator} {edit}: remove it from {MISSES}"));
    }
    for (file, generator, row) in touched.keys().filter(|k| in_run(k) && !unreached.contains(*k)) {
        bad.push(format!("no longer: {file} {generator} {row}: remove it from {TOUCHED}"));
    }
    let mut text = String::new();
    for (generator, t) in &totals {
        if *generator == TOUCHED_PASS {
            write_touched(&mut text, t);
        } else {
            write_totals(&mut text, generator, t);
        }
    }
    notes.sort();
    notes.dedup();
    bad.sort();
    for l in notes.iter().chain(&bad) {
        let _ = writeln!(text, "{l}");
    }
    let verdict = if bad.is_empty() { "ok" } else { "FAILED" };
    let _ = writeln!(text, "outcome-diff: {verdict}, {} problems", bad.len());
    Report { text, failed: !bad.is_empty() }
}

fn count_pairs(
    place: (&str, &str),
    f: &Findings,
    t: &mut Totals,
    verbose: bool,
    notes: &mut Vec<String>,
) {
    let (file, generator) = place;
    for p in &f.pairs {
        t.pairs += 1;
        *t.verdicts.entry(p.verdict.clone()).or_default() += 1;
        for r in p.reasons.split(';').filter(|_| p.verdict == "unknown") {
            *t.unknown.entry(r.to_owned()).or_default() += 1;
        }
        t.ir_differs += usize::from(p.ir_differs);
        t.functions += p.functions;
        t.undecided += p.undecided;
        if verbose {
            let ir = if p.ir_differs { ", other IR" } else { "" };
            notes.push(format!("pair {file} {generator} {}: {}{ir}", p.edit, p.verdict));
        }
    }
    count_attributes(place, f, t, verbose.then_some(notes));
}

fn key_of((file, generator): (&str, &str), row: &str) -> Key {
    (file.to_owned(), generator.to_owned(), row.to_owned())
}

/// Counts the pairs of a file whose function attributes alone differ.
fn count_attributes(
    (file, generator): (&str, &str),
    f: &Findings,
    t: &mut Totals,
    mut notes: Option<&mut Vec<String>>,
) {
    for (edit, verdict, names) in &f.attributes {
        *t.attributes.entry(verdict.clone()).or_default() += 1;
        for n in names {
            *t.attribute_names.entry((verdict.clone(), n.clone())).or_default() += 1;
        }
        if let Some(notes) = &mut notes {
            let names = names.join(" ");
            notes.push(format!("attributes {file} {generator} {edit}: {verdict}: {names}"));
        }
    }
}

/// Judges the touched entities of a file and its deferred exception
/// specifications. Returns the rows ([`Fault::row`]) of all faults.
fn judge_touched(
    place: (&str, &str),
    f: &Findings,
    touched: &BTreeMap<Key, String>,
    t: &mut Totals,
    bad: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> BTreeSet<String> {
    let (file, generator) = place;
    let mut rows = BTreeSet::new();
    let mut same: BTreeMap<Fault, usize> = BTreeMap::new();
    let deferred = f.deferred.iter().map(|function| Fault {
        entity: format!("exception specification of {function}"),
        gap: DEFERRED.to_owned(),
        reader: String::new(),
    });
    t.deferred += f.deferred.len();
    for fault in f.faults.iter().cloned().chain(deferred) {
        *t.faults.entry(fault.gap.clone()).or_default() += 1;
        let nth = same.entry(fault.clone()).or_default();
        *nth += 1;
        let row = fault.row(*nth);
        if let Some(cause) = touched.get(&key_of(place, &row)) {
            t.known_faults += 1;
            notes.push(format!("known {file} {generator} {row} # {cause}"));
        } else {
            bad.push(format!("touched: {file} {generator} {row}"));
        }
        rows.insert(row);
    }
    rows
}

fn write_totals(text: &mut String, generator: &str, t: &Totals) {
    let verdict = |v: &str| t.verdicts.get(v).copied().unwrap_or_default();
    let skipped: usize = SKIPPED.iter().map(|v| verdict(v)).sum();
    let _ = writeln!(
        text,
        "{generator}: {} files, {} pairs made, {skipped} skipped ({} with errors, {} without IR, \
         {} whose map is refused), {} equal, {} equal in core, {} different, {} unknown",
        t.files,
        t.pairs,
        verdict("errors"),
        verdict("no-ir"),
        verdict("map-refused"),
        verdict("equal"),
        verdict("equal-in-core"),
        verdict("different"),
        verdict("unknown"),
    );
    let _ =
        writeln!(text, "{generator}: {} pairs with a value computed from a component", t.computed);
    for (why, n) in &t.no_pairs {
        let _ = writeln!(text, "{generator}: no pair of {n} files: {why}");
    }
    for (reason, n) in &t.unknown {
        let _ = writeln!(text, "{generator}: unknown {n}: {reason}");
    }
    let _ = writeln!(
        text,
        "{generator}: the IR of {} pairs differs; {} functions with an equal row compared, \
         {} left out beside a row that is not equal",
        t.ir_differs, t.functions, t.undecided
    );
    for (verdict, n) in &t.attributes {
        let names: Vec<String> = t
            .attribute_names
            .iter()
            .filter(|((v, _), _)| v == verdict)
            .map(|((_, name), n)| format!("{name} {n}"))
            .collect();
        let _ = writeln!(
            text,
            "{generator}: {n} pairs that are {verdict} differ in function attributes only: {}",
            names.join(", ")
        );
    }
    // What "no false equal" was measured on.
    let _ = writeln!(
        text,
        "{generator}: {} pairs have the verdict equal, and their IR was compared",
        verdict("equal")
    );
    if matches!(generator, "shift" | "rename") {
        let compared = t.pairs - skipped;
        // In hundredths of a percent.
        let share = (t.misses * 10_000).checked_div(compared).unwrap_or_default();
        let _ = writeln!(
            text,
            "{generator}: {} of {compared} pairs are not equal ({}.{:02}%)",
            t.misses,
            share / 100,
            share % 100
        );
    }
    let _ = writeln!(
        text,
        "{generator}: {} violations, {} of them known; {} files whose worker did not end well",
        t.violations, t.known, t.ended
    );
}

fn write_touched(text: &mut String, t: &Totals) {
    let _ = writeln!(text, "touched: {} files", t.files);
    for (why, n) in &t.no_pairs {
        let _ = writeln!(text, "touched: nothing of {n} files: {why}");
    }
    for (what, n) in &t.counts {
        let _ = writeln!(text, "touched: {n} {what}");
    }
    for (gap, n) in &t.faults {
        let _ = writeln!(text, "touched: {n} faults: {gap}");
    }
    let _ = writeln!(
        text,
        "touched: {} faults, {} of them known; {} exception specifications read while deferred; \
         {} files whose worker did not end well",
        t.faults.values().sum::<usize>(),
        t.known_faults,
        t.deferred,
        t.ended
    );
}

/// Plain mode leaves the file's own choice of literal table intact. The
/// computed list is exact only for files that run with the table.
fn configure(units: &mut [Unit], plain: bool, computed: &mut BTreeMap<Key, String>) {
    const TABLE: &str = "-fkiln-builtin-literals";
    let mut with_table = BTreeSet::new();
    for unit in units {
        unit.args.push("-fkiln-reproducible-time".to_owned());
        let requested = unit.args.iter().any(|arg| arg == TABLE);
        if !requested && !plain {
            unit.args.push(TABLE.to_owned());
        }
        if requested || !plain {
            with_table.insert(unit.name.as_str());
        }
    }
    computed.retain(|(file, _, _), _| with_table.contains(file.as_str()));
}

fn execute(root: &Path, opts: &Options) -> Result<Report, String> {
    let mut lists = Lists {
        computed: read_list(root, opts.computed.as_ref(), COMPUTED)?,
        known: read_list(root, opts.known.as_ref(), KNOWN)?,
        misses: read_list(root, opts.misses.as_ref(), MISSES)?,
        touched: read_list(root, opts.touched.as_ref(), TOUCHED)?,
    };
    let inputs: Vec<PathBuf> = if opts.paths.is_empty() {
        vec![root.join(DEFAULT_INPUT)]
    } else {
        opts.paths.iter().map(|p| root.join(p)).collect()
    };
    let (mut units, left_out) = units(root, &inputs)?;
    if let Some(f) = &opts.filter {
        units.retain(|u| u.name.contains(f.as_str()));
    }
    if let Some(s) = opts.shard {
        units = s.select(units);
    }
    if units.is_empty() {
        return Err("no file to edit".to_owned());
    }
    configure(&mut units, opts.plain, &mut lists.computed);
    let worker = match &opts.worker {
        // A relative path is the caller's; the worker runs in the root.
        Some(w) => std::path::absolute(w).map_err(|e| format!("{}: {e}", w.display()))?,
        None => build_worker(root)?,
    };
    let generators: Vec<&str> = match &opts.generator {
        Some(g) => vec![g],
        None => GENERATORS.to_vec(),
    };
    let work: Vec<(&Unit, &str)> =
        generators.iter().flat_map(|g| units.iter().map(move |u| (u, *g))).collect();
    let results: Vec<Mutex<Findings>> = work.iter().map(|_| Mutex::default()).collect();
    let next = AtomicUsize::new(0);
    let threads = opts
        .jobs
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, std::num::NonZero::get))
        .min(work.len());
    let scratch = Scratch::new()?;
    std::thread::scope(|s| {
        for n in 0..threads {
            let (work, results, next, worker) = (&work, &results, &next, &worker);
            // The names of the texts are the same for every thread's file
            // but for this number, and it is in no pair's difference.
            let dir = scratch.0.join(n.to_string());
            s.spawn(move || {
                if std::fs::create_dir_all(&dir).is_err() {
                    return;
                }
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((unit, generator)) = work.get(i) else { break };
                    let found = run_file(worker, root, &dir, generator, unit);
                    let _ = std::fs::remove_file(
                        dir.join(Path::new(&unit.name).file_name().unwrap_or_default()),
                    );
                    *results[i].lock().unwrap_or_else(PoisonError::into_inner) = found;
                }
            });
        }
    });
    let results: Vec<(&str, &str, Findings)> = work
        .iter()
        .zip(results)
        .map(|((u, g), f)| {
            (u.name.as_str(), *g, f.into_inner().unwrap_or_else(PoisonError::into_inner))
        })
        .collect();
    let mut report = judge(&results, &lists, opts.verbose);
    let mut head = String::new();
    for (why, n) in left_out {
        let _ = writeln!(head, "left out, {n} files of the corpus: {why}");
    }
    report.text.insert_str(0, &head);
    Ok(report)
}

/// A directory of this process, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("kiln-outcome-diff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "\
pair\tN\tequal\t\tdiffers\t3\t1
violation\t1\t@_Z1fv\tN\t`a` became `b`
pair\tM\tunknown\tNoKey;Lossy\tsame\t0\t0
unequal\tM\tunknown NoKey function f
";

    fn list(text: &str) -> BTreeMap<Key, String> {
        parse_list("list", text).unwrap()
    }

    fn lists(known: &str, misses: &str, touched: &str) -> Lists {
        Lists {
            computed: BTreeMap::new(),
            known: list(known),
            misses: list(misses),
            touched: list(touched),
        }
    }

    fn judged(said: &str, known: &str, misses: &str) -> Report {
        let results = [("a.cpp", "rename", parse_findings(said).unwrap())];
        judge(&results, &lists(known, misses, ""), false)
    }

    #[test]
    fn plain_respects_the_literal_table_in_the_files_own_arguments() {
        let table = "-fkiln-builtin-literals".to_owned();
        for plain in [true, false] {
            let mut units = [
                Unit { name: "a.cpp".into(), args: vec![table.clone()] },
                Unit { name: "b.cpp".into(), args: vec![] },
            ];
            let mut computed = list("a.cpp literal A # length\nb.cpp literal B # length\n");
            configure(&mut units, plain, &mut computed);
            assert!(units.iter().all(|u| u.args.iter().any(|a| a == "-fkiln-reproducible-time")));
            assert_eq!(units[0].args.iter().filter(|&a| a == &table).count(), 1);
            assert_eq!(units[1].args.contains(&table), !plain);
            assert!(computed.keys().any(|k| k.0 == "a.cpp"));
            assert_eq!(computed.keys().any(|k| k.0 == "b.cpp"), !plain);
        }
    }

    #[test]
    fn a_component_finding_is_for_its_assertion_only() {
        let problem = "violation\t7\t@f\tN\tcallee changed\n";
        let line = "a.cpp rename:7 @f # measured\n";
        assert!(!judged(problem, line, "").failed);
        assert!(judged(&problem.replace('7', "2"), line, "").failed);
        assert!(judged("", line, "").failed);
    }

    #[test]
    fn computed_text_is_listed_by_pair_in_both_directions() {
        let mut lists = lists("", "", "");
        let said = [("a.cpp", "literal", parse_findings("computed\t2 #1\n").unwrap())];
        assert!(judge(&said, &lists, false).failed);
        lists.computed = list("a.cpp literal 2 #1 # folded length\n");
        let r = judge(&said, &lists, false);
        assert!(!r.failed && r.text.contains("1 pairs with a value computed"), "{}", r.text);
        assert!(judge(&[("a.cpp", "literal", Findings::default())], &lists, false).failed);
    }

    #[test]
    fn a_finding_outside_the_lists_fails() {
        let known = "a.cpp rename @_Z1fv # a cause\n";
        let misses = "a.cpp rename M # another\n";
        let r = judged(SAID, known, misses);
        assert!(!r.failed, "{}", r.text);
        assert!(r.text.contains("rename: 1 files, 2 pairs made"), "{}", r.text);
        assert!(r.text.contains("rename: 1 of 2 pairs are not equal (50.00%)"), "{}", r.text);
        assert!(r.text.contains("rename: unknown 1: Lossy"), "{}", r.text);
        assert!(judged(SAID, "", misses).text.contains("violation of assertion 1: a.cpp rename"));
        assert!(judged(SAID, "", misses).failed);
        assert!(judged(SAID, known, "").text.contains("miss: a.cpp rename M # unknown NoKey"));
        assert!(judged(SAID, known, "").failed);
    }

    #[test]
    fn a_line_with_an_assertion_is_for_that_one() {
        let row = "violation\t2\t@_Z1fv\tM\tlisted\n";
        let equal = "violation\t1\t@_Z1fv\tM\ta new false equal\n";
        let known = "a.cpp rename:2 @_Z1fv # listed for assertion 2\n";
        assert!(!judged(row, known, "").failed);
        let r = judged(&format!("{row}{equal}"), known, "");
        assert!(r.failed && r.text.contains("1: a.cpp rename:1 @_Z1fv"), "{}", r.text);
        assert!(r.text.contains("2 violations, 1 of them known"), "{}", r.text);
        assert!(judged(equal, known, "").text.contains("no longer: a.cpp rename:2 @_Z1fv"));
        // Without one it is for every assertion.
        assert!(!judged(&format!("{row}{equal}"), "a.cpp rename @_Z1fv # c\n", "").failed);
    }

    #[test]
    fn a_listed_finding_that_is_gone_fails_when_its_file_ran() {
        let known = "a.cpp rename @_Z1fv # a cause\n";
        assert!(judged("", known, "").text.contains("no longer: a.cpp rename @_Z1fv"));
        assert!(judged("", "", "a.cpp rename M # x\n").failed);
        // Another file, and another generator.
        assert!(!judged("", "b.cpp rename @f # c\na.cpp swap @f # c\n", "").failed);
        // A worker that crashed says nothing about what is gone.
        let ended = Findings { ended: Some("signal 11".to_owned()), ..Findings::default() };
        let r = judge(&[("a.cpp", "rename", ended)], &lists(known, "", ""), false);
        assert!(r.failed && !r.text.contains("no longer"), "{}", r.text);
        assert!(r.text.contains("worker: a.cpp rename (worker) # signal 11"), "{}", r.text);
    }

    const TOUCHED_SAID: &str = "\
count\tin a live row\t7
fault\tlayout\tCXXRecord A\tno live row refers to its class row\tf()
fault\tvtable\tCXXRecord B\tno live row refers to its class row\t
";

    fn judged_touched(said: &str, touched: &str) -> Report {
        let results = [("a.cpp", TOUCHED_PASS, parse_findings(said).unwrap())];
        judge(&results, &lists("", "", touched), false)
    }

    #[test]
    fn a_touched_entity_outside_the_list_fails() {
        let gap = "no live row refers to its class row";
        let one = &format!("a.cpp touched layout CXXRecord A: {gap}, for f() # a cause\n");
        let two = &format!("a.cpp touched vtable CXXRecord B: {gap} # another\n");
        let r = judged_touched(TOUCHED_SAID, &format!("{one}{two}"));
        assert!(!r.failed, "{}", r.text);
        assert!(r.text.contains("touched: 7 in a live row"), "{}", r.text);
        assert!(r.text.contains("touched: 2 faults, 2 of them known"), "{}", r.text);
        let r = judged_touched(TOUCHED_SAID, two);
        let says = format!("touched: a.cpp touched layout CXXRecord A: {gap}, for f()\n");
        assert!(r.failed && r.text.contains(&says), "{}", r.text);
        assert!(r.text.contains("FAILED, 1 problems"), "{}", r.text);
    }

    /// One line of the list is one fault, also when another entity of the
    /// file has the same name.
    #[test]
    fn a_second_entity_of_a_listed_name_fails() {
        let fault = |gap: &str, reader: &str| format!("fault\tvariable\tVar x\t{gap}\t{reader}\n");
        let line = |row: &str| format!("a.cpp touched variable Var x: {row} # a cause\n");
        let listed = line("no row, for f()");
        assert!(!judged_touched(&fault("no row", "f()"), &listed).failed);
        // With another gap, for another entity, and the same in all.
        for (gap, reader, row) in [
            ("no edge", "f()", "no edge, for f()"),
            ("no row", "g()", "no row, for g()"),
            ("no row", "f()", "no row, for f() (number 2)"),
        ] {
            let both = fault("no row", "f()") + &fault(gap, reader);
            let r = judged_touched(&both, &listed);
            let says = format!("touched: a.cpp touched variable Var x: {row}\n");
            assert!(r.failed && r.text.contains(&says), "{}", r.text);
            assert!(r.text.contains("touched: 2 faults, 1 of them known"), "{}", r.text);
            let all = listed.clone() + &line(row);
            assert!(!judged_touched(&both, &all).failed);
            // Either one that is gone fails too.
            let r = judged_touched(&fault("no row", "f()"), &all);
            let says = format!("no longer: a.cpp touched variable Var x: {row}: remove it");
            assert!(r.failed && r.text.contains(&says), "{}", r.text);
        }
    }

    #[test]
    fn a_listed_touched_entity_that_is_gone_fails() {
        let r = judged_touched("", "a.cpp touched layout CXXRecord A # a cause\n");
        assert!(r.failed, "{}", r.text);
        assert!(r.text.contains("no longer: a.cpp touched layout CXXRecord A"), "{}", r.text);
        assert!(!judged_touched("", "b.cpp touched layout CXXRecord A # c\n").failed);
    }

    #[test]
    fn a_deferred_exception_specification_outside_the_list_fails() {
        let one = "a.cpp touched exception specification of S::~S(): read while it is deferred \
                   # a cause\n";
        let r = judged_touched("deferred\tS::~S()\n", one);
        assert!(!r.failed, "{}", r.text);
        assert!(r.text.contains("1 exception specifications read while deferred"), "{}", r.text);
        let r = judged_touched("deferred\tS::~S()\ndeferred\tf()\n", one);
        let says = "touched: a.cpp touched exception specification of f(): read while it is";
        assert!(r.failed && r.text.contains(says), "{}", r.text);
        assert!(judged_touched("", one).failed);
    }

    /// What an unknown row needs is a count.
    #[test]
    fn an_entity_that_an_unknown_row_needs_does_not_fail() {
        let count = "in no live row, needed by an unknown one, ErrorNode";
        let r = judged_touched(&format!("count\t{count}\t2\n"), "");
        assert!(!r.failed && r.text.contains(&format!("touched: 2 {count}")), "{}", r.text);
    }

    #[test]
    fn a_worker_that_does_not_end_well_can_be_listed() {
        let known = "a.cpp rename (worker) # a crash\n";
        let ended = Findings { ended: Some("signal 11".to_owned()), ..Findings::default() };
        let r = judge(&[("a.cpp", "rename", ended)], &lists(known, "", ""), false);
        assert!(!r.failed && r.text.contains("known a.cpp rename (worker)"), "{}", r.text);
        assert!(judged("", known, "").text.contains("no longer: a.cpp rename (worker)"));
    }

    #[test]
    fn a_list_line_has_a_cause_and_a_generator() {
        assert_eq!(
            list("# text\n\nd/a.cpp wrap %\"struct.A<int, 1>\" # why\n").into_iter().next(),
            Some((
                ("d/a.cpp".to_owned(), "wrap".to_owned(), "%\"struct.A<int, 1>\"".to_owned()),
                "why".to_owned()
            ))
        );
        for bad in [
            "a.cpp wrap x",
            "a.cpp turn x # y",
            "a.cpp swap:3 x # y",
            "a.cpp wrap # y",
            "a.cpp swap x # y\na.cpp swap x # z",
        ] {
            assert!(parse_list("list", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_arguments_that_ask_for_an_output_are_dropped() {
        let source = "//@ expect: compile-ok\n//@ args: -O2 -S -emit-llvm -Xclang -disable-llvm-passes -o - -fno-rtti -g\n";
        let spec = directives::parse(source, Lang::Cxx).unwrap();
        assert_eq!(arguments(&spec)[1..], ["-fno-rtti"]);
    }

    #[test]
    fn the_pinned_lists_are_well_formed() {
        let root = crate::util::repo_root();
        for name in [KNOWN, MISSES, TOUCHED] {
            let l = read_list(&root, None, name).unwrap();
            for (file, _, _) in l.keys() {
                assert!(root.join(file).is_file(), "{name}: no file {file}");
            }
        }
    }

    #[test]
    fn options() {
        let args = ["--generator=swap", "--shard", "2/5", "x"].map(str::to_owned);
        let o = parse_args(args).unwrap().unwrap();
        assert_eq!(o.generator.as_deref(), Some("swap"));
        assert_eq!(o.shard, Some(Shard { index: 2, count: 5 }));
        assert_eq!(o.paths, [PathBuf::from("x")]);
        assert!(parse_args(["--generator=turn".to_owned()]).is_err());
    }
}
