//! What `unit_symbols` leaves unanswered for real translation units, by cause.
//!
//! A count, not a gate, and off unless `KILN_UNIT_SYMBOLS_COUNT` names a
//! `compile_commands.json` whose units g++ compiles:
//!
//! ```text
//! KILN_UNIT_SYMBOLS_COUNT=<dir>/compile_commands.json \
//!     cargo test --release -p kiln_codegen --test unit_symbols the_units -- --nocapture
//! ```
//!
//! Each unit is compiled by its recorded command with `-g -O0 -w -c` behind
//! it, and parsed by kiln with the same options and the headers of the same
//! g++. `KILN_UNIT_SYMBOLS_COUNT_ONLY` takes the units whose file name has
//! that text and prints each symbol that has no row.
//!
//! What a name has in it is read from its demangled form ([`Family::of`],
//! [`form`]). It says where the unanswered names are, not which rule refused
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_abi::mangle::{self, AnonIds};
use kiln_abi::unit_symbols::{Compiler, Reason, Role, Subject, unit_symbols};
use kiln_ast::Ast;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

use super::{derived, derived_prefix, every, text};

every! {
    /// What a defined symbol is. The first that fits counts.
    enum Family {
        GuardOrTls,
        Closure,
        Tagged,
        Internal,
        /// Virtual tables, type descriptors and thunks.
        Table,
        Plain,
    }
}

impl Family {
    /// Of the symbol `name`, which demangles to `demangled`.
    fn of(name: &str, demangled: &str, is_internal: bool) -> Family {
        let starts = |ps: &[&str]| ps.iter().any(|p| name.starts_with(p));
        if starts(&["_ZGV", "_ZTH", "_ZTW", "_ZGR"]) {
            Family::GuardOrTls
        } else if demangled.contains("{lambda(") {
            Family::Closure
        } else if ["[abi:", "__cxx11"].iter().any(|t| demangled.contains(t)) {
            Family::Tagged
        } else if is_internal {
            Family::Internal
        } else if starts(&["_ZTV", "_ZTT", "_ZTC", "_ZTI", "_ZTS", "_ZTh", "_ZTv", "_ZTc"]) {
            Family::Table
        } else {
            Family::Plain
        }
    }
}

/// The first of some forms the demangled name `n` has.
fn form(n: &str) -> &'static str {
    let has = |ps: &[&str]| ps.iter().any(|p| n.contains(p));
    let bytes = n.as_bytes();
    let has_number = (1..bytes.len()).any(|i| {
        bytes[i].is_ascii_digit() && matches!(bytes[i - 1], b'<' | b')' | b'-')
            || bytes[i].is_ascii_digit() && n[..i].ends_with(", ")
    });
    if has(&["{unnamed type#"]) {
        "an unnamed type"
    } else if has(&["(*)(", "(&)(", "(&&)(", "::*)"]) {
        "a function or member pointer type"
    } else if has(&["(&) [", "(&&) [", "(*) ["]) {
        "an array type"
    } else if has(&[" requires "]) {
        "a constraint"
    } else if has(&["decltype", "sizeof", "::value)", "noexcept"]) {
        "an expression"
    } else if has(&["..."]) {
        "a pack expansion or C varargs"
    } else if has_number || has(&["<true", "<false", ", true", ", false"]) {
        "a value as template argument"
    } else if has(&["enable_if"]) {
        "enable_if"
    } else if has(&["operator "]) {
        "a conversion function"
    } else if n.contains('<') {
        "another specialization"
    } else {
        "no template argument"
    }
}

/// One command of the database.
struct Unit {
    directory: String,
    file: String,
    words: Vec<String>,
}

/// What became of one unit.
#[derive(Default)]
struct Count {
    /// Of each family, how many symbols are defined and how many of them no
    /// `Ok` row names.
    symbols: BTreeMap<String, (usize, usize)>,
    /// Families with an unnamed symbol.
    open: BTreeSet<String>,
    /// The symbols no `Ok` row names, by the family, the form and the answer
    /// of the row kiln has for that name.
    causes: BTreeMap<(String, &'static str, String), usize>,
    /// The rows with a reason: how many, and how many of them speak of a
    /// name the object defines.
    reasons: BTreeMap<(String, String, String), (usize, usize)>,
    /// The `Ok` names.
    ok: usize,
    unanswered: Vec<String>,
}

#[test]
fn the_units_of_a_database_are_counted() {
    let Some(path) = std::env::var_os("KILN_UNIT_SYMBOLS_COUNT") else {
        eprintln!("count: off, KILN_UNIT_SYMBOLS_COUNT is not set");
        return;
    };
    let only = std::env::var("KILN_UNIT_SYMBOLS_COUNT_ONLY").ok();
    let json = std::fs::read_to_string(&path).expect("read the database");
    let mut all = database(&json);
    all.retain(|u| only.as_ref().is_none_or(|o| u.file.contains(o)));
    assert!(!all.is_empty(), "the database has no such unit");
    let next = AtomicUsize::new(0);
    let threads = std::env::var("KILN_UNIT_SYMBOLS_COUNT_THREADS")
        .map_or(4, |n| n.parse().expect("a number of threads"));
    let work = || {
        let mut out = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(u) = all.get(i) else { return out };
            out.push((i, count(u, i)));
        }
    };
    let mut counts: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().expect("a unit")).collect()
    });
    counts.sort_by_key(|c| c.0);
    let done: Vec<&Count> = counts.iter().filter_map(|(_, c)| c.as_ref().ok()).collect();
    for (i, c) in &counts {
        let file = &all[*i].file;
        match c {
            Err(e) => println!("unit {file}: not counted: {e}"),
            Ok(c) => {
                let (defined, open) = sum(c.symbols.values());
                println!("unit {file}: {defined} defined, {open} without a row, {} Ok", c.ok);
                if only.is_some() {
                    c.unanswered.iter().for_each(|n| println!("  no row: {n}"));
                }
            }
        }
    }
    print_totals(&done, counts.len());
}

fn sum<'a>(pairs: impl Iterator<Item = &'a (usize, usize)>) -> (usize, usize) {
    pairs.fold((0, 0), |(a, b), (c, d)| (a + c, b + d))
}

fn print_totals(done: &[&Count], units: usize) {
    println!("\n{} of {units} units counted", done.len());
    println!("\ndefined symbols (of each object): family, defined, without a row");
    for f in Family::ALL {
        let f = format!("{f:?}");
        let (defined, open) = sum(done.iter().filter_map(|c| c.symbols.get(&f)));
        println!("  {f:12} {defined:8} {open:8}");
    }
    let (defined, open) = sum(done.iter().flat_map(|c| c.symbols.values()));
    println!("  {:12} {defined:8} {open:8}", "all");
    let mut causes: BTreeMap<_, usize> = BTreeMap::new();
    let mut reasons: BTreeMap<_, (usize, usize)> = BTreeMap::new();
    for c in done {
        for (k, n) in &c.causes {
            *causes.entry(k).or_default() += n;
        }
        for (k, (n, of)) in &c.reasons {
            let e = reasons.entry(k).or_default();
            (e.0, e.1) = (e.0 + n, e.1 + of);
        }
    }
    println!("\nsymbols without a row: family, the row of that name, what the name has, how many");
    let mut causes: Vec<_> = causes.into_iter().collect();
    causes.sort_by_key(|c| std::cmp::Reverse(c.1));
    for ((family, has, answer), n) in causes {
        println!("  {family:12} {answer:16} {has:36} {n:8}");
    }
    println!("\nrows with a reason: reason, role, family, rows, of a name the object defines");
    for ((reason, role, family), (n, of)) in reasons {
        println!("  {reason:16} {role:24} {family:12} {n:8} {of:8}");
    }
    let whole = done.iter().filter(|c| c.open.is_empty()).count();
    let alone: Vec<String> = Family::ALL
        .iter()
        .map(|f| {
            let f = format!("{f:?}");
            let with = done.iter().filter(|c| c.open.iter().all(|o| *o == f)).count();
            format!("{f} {with}")
        })
        .collect();
    println!(
        "\nobjects with every defined symbol Ok: {whole} of {}; if one family alone were all Ok: {}",
        done.len(),
        alone.join(", ")
    );
}

/// Compiles and counts `u`, the unit number `i`.
fn count(u: &Unit, i: usize) -> Result<Count, String> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unit_symbols_count");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let object = dir.join(format!("{}-{i}.o", std::process::id()));
    let gnu = u.words.first().ok_or("no command")?;
    let words = arguments(&u.words[1..]);
    let run = |c: &mut Command| {
        let out = c.current_dir(&u.directory).output().map_err(|e| e.to_string())?;
        let said = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        if out.status.success() { Ok(said(&out.stdout)) } else { Err(said(&out.stderr)) }
    };
    let first = |e: String| e.lines().find(|l| l.contains("error")).unwrap_or_default().to_owned();
    run(Command::new(gnu).args(&words).args(["-g", "-O0", "-w", "-c", "-o"]).arg(&object))
        .map_err(|e| format!("g++: {}", first(e)))?;
    let nm = run(Command::new("nm").args(["--defined-only", "-P"]).arg(&object));
    std::fs::remove_file(&object).map_err(|e| e.to_string())?;
    // The name and the letter. g++'s own functions (`_GLOBAL__sub_I_v`,
    // `f.cold`) are of no entity.
    let own = |n: &str| {
        n.contains('.')
            || ["_GLOBAL__", "__tcf_", "_Z41__static_initialization_and_destruction_0"]
                .iter()
                .any(|p| n.starts_with(p))
    };
    let nm = nm?;
    let defined: BTreeMap<&str, bool> = nm
        .lines()
        .filter_map(|l| l.split_once(' '))
        // A section group (`n`: `_ZN1SC5Ev`) is no symbol.
        .filter(|(n, rest)| !own(n) && !rest.starts_with('n'))
        .map(|(n, rest)| (n, rest.starts_with(['t', 'd', 'b', 'r'])))
        .collect();

    let version = run(Command::new(gnu).arg("-dumpversion"))?;
    let version = version.trim().split('.').next().and_then(|v| v.parse().ok());
    let compiler = Compiler::gnu(version.ok_or("no version")?);
    let library = run(Command::new(gnu).arg("-print-libgcc-file-name"))?;
    let library = Path::new(library.trim()).parent().ok_or("no library")?;
    let mut line = words;
    line.push("-fsyntax-only".to_owned());
    line.push(format!("--gcc-install-dir={}", library.display()));
    let mut options = FrontEndOptions::default();
    options.working_directory = Some(u.directory.clone().into());
    options.static_init_facts = true;
    let report = run_front_end("kiln++", &line, options, |fe| rows(fe.ast, compiler))
        .map_err(|e| format!("kiln: {e}"))?;
    if let Some(e) = report.first_error {
        return Err(format!("kiln: {} errors, first: {e:?}", report.errors));
    }
    let rows = report.value.ok_or("kiln: the unit was cut short")?;
    Ok(tally(&defined, &rows))
}

/// `words` without the output, the action and the dependency file.
fn arguments(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "-o" | "-MF" | "-MT" | "-MQ" => _ = words.next(),
            "-c" | "-MD" | "-MMD" => {}
            _ => out.push(w.clone()),
        }
    }
    out
}

/// A row: its role, the name kiln has for it, if any, and the answer.
type Row = (String, Option<String>, Result<String, Reason>);

fn rows(ast: &Ast, compiler: Compiler) -> Vec<Row> {
    let anon = &mut AnonIds::default();
    let rows = unit_symbols(ast, compiler);
    let row = |(s, role, answer): (Subject, Role, Result<_, Reason>)| {
        let named = !matches!(answer, Err(Reason::Dependent | Reason::NoSymbol));
        let name = match (&answer, s, &role) {
            (Ok(n), ..) => Some(text(n)),
            (_, Subject::Decl(d), Role::StructorVariant(v)) if named => {
                Some(mangle::mangle_structor(ast, anon, d, *v))
            }
            (_, Subject::Decl(d), Role::Declaration | Role::StaticLocal) if named => {
                Some(mangle::mangle_decl(ast, anon, d))
            }
            (_, Subject::Decl(d), r) if named => {
                derived_prefix(r).map(|p| derived(p, &mangle::mangle_decl(ast, anon, d)))
            }
            _ => None,
        };
        let role = format!("{role:?}");
        let role = role.split([' ', '(']).next().unwrap_or_default().to_owned();
        (role, name, answer.map(|n| text(&n)))
    };
    rows.into_iter().map(row).collect()
}

/// Compares the symbols of an object, each with whether it is internal, with
/// the rows of its unit.
fn tally(defined: &BTreeMap<&str, bool>, rows: &[Row]) -> Count {
    let names = rows.iter().filter_map(|r| r.1.as_deref()).chain(defined.keys().copied());
    let demangled = demangle(names.collect());
    let family = |n: &str| {
        let internal = defined.get(n).copied().unwrap_or(n.starts_with("_ZL"));
        format!("{:?}", Family::of(n, demangled.get(n).map_or(n, String::as_str), internal))
    };
    let mut c = Count::default();
    let mut ok = BTreeSet::new();
    let mut refused = BTreeMap::new();
    for (role, name, answer) in rows {
        let Err(r) = answer else {
            ok.extend(name.as_deref());
            continue;
        };
        let of = name.as_deref().filter(|n| defined.contains_key(n));
        refused.extend(of.map(|n| (n, format!("{r:?}"))));
        let family = name.as_deref().map_or_else(|| "-".to_owned(), family);
        let e = c.reasons.entry((format!("{r:?}"), role.clone(), family)).or_default();
        (e.0, e.1) = (e.0 + 1, e.1 + usize::from(of.is_some()));
    }
    c.ok = ok.len();
    for &n in defined.keys() {
        let family = family(n);
        let e = c.symbols.entry(family.clone()).or_default();
        e.0 += 1;
        if ok.contains(n) {
            continue;
        }
        e.1 += 1;
        c.open.insert(family.clone());
        let answer = refused.get(n).cloned().unwrap_or_else(|| "no such row".to_owned());
        let has = form(demangled.get(n).map_or(n, String::as_str));
        c.unanswered.push(format!("{n} ({family}, {answer}, {has})"));
        *c.causes.entry((family, has, answer)).or_default() += 1;
    }
    c
}

/// Each name with what `c++filt` makes of it.
fn demangle(names: BTreeSet<&str>) -> BTreeMap<&str, String> {
    let mut child = Command::new("c++filt")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run c++filt");
    let mut input = child.stdin.take().expect("its input");
    let lines: String = names.iter().flat_map(|n| [*n, "\n"]).collect();
    let writer = std::thread::spawn(move || input.write_all(lines.as_bytes()));
    let out = child.wait_with_output().expect("the names");
    writer.join().expect("the writer").expect("write the names");
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let out: Vec<String> = out.lines().map(str::to_owned).collect();
    assert_eq!(out.len(), names.len(), "a line for each name");
    names.into_iter().zip(out).collect()
}

/// The commands of a `compile_commands.json`: its objects have strings and
/// one list of strings.
fn database(json: &str) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut key: Option<String> = None;
    let mut is_value = false;
    let mut rest = json.chars();
    while let Some(c) = rest.next() {
        match c {
            '"' => {
                let s = string(&mut rest);
                match &key {
                    Some(k) if is_value => fields.entry(k.clone()).or_default().push(s),
                    _ => key = Some(s),
                }
            }
            ':' => is_value = true,
            '[' if is_value => {
                for s in std::iter::from_fn(|| {
                    rest.find(|c| matches!(c, '"' | ']')).filter(|&c| c == '"')?;
                    Some(string(&mut rest))
                }) {
                    fields.entry(key.clone().unwrap_or_default()).or_default().push(s);
                }
            }
            ',' => is_value = false,
            '}' => {
                is_value = false;
                let mut take = |k: &str| fields.remove(k).unwrap_or_default();
                let command = take("command").first().map(|c| split(c));
                out.push(Unit {
                    directory: take("directory").concat(),
                    file: take("file").concat(),
                    words: command.unwrap_or_else(|| take("arguments")),
                });
                fields.clear();
            }
            _ => {}
        }
    }
    out
}

/// The JSON string that starts here, after its quote.
fn string(rest: &mut std::str::Chars) -> String {
    let mut out = String::new();
    while let Some(c) = rest.next().filter(|&c| c != '"') {
        out.extend(match c {
            '\\' => match rest.next() {
                Some('n') => Some('\n'),
                Some('t') => Some('\t'),
                Some('u') => {
                    let code: String = rest.by_ref().take(4).collect();
                    u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)
                }
                other => other,
            },
            _ => Some(c),
        });
    }
    out
}

/// The words of a shell command without expansions.
fn split(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut rest = command.chars();
    while let Some(c) = rest.next() {
        match (c, quote) {
            (c, Some(q)) if c == q => quote = None,
            ('\\', None | Some('"')) => word.get_or_insert_default().extend(rest.next()),
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (' ' | '\t' | '\n', None) => out.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

#[test]
fn a_database_is_read() {
    let units = database(
        r#"[ { "directory": "/b", "command": "g++ -DA=\\\"x\\\" 'a b' -o o c.cpp", "file": "c.cpp" },
  { "file": "d.cpp", "arguments": ["g++", "-I", "a, \"b\""], "directory": "\u002fb" } ]"#,
    );
    let words: Vec<_> = units.iter().map(|u| (&*u.directory, &*u.file, u.words.clone())).collect();
    let owned = |w: &[&str]| w.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        words,
        [
            ("/b", "c.cpp", owned(&["g++", "-DA=\"x\"", "a b", "-o", "o", "c.cpp"])),
            ("/b", "d.cpp", owned(&["g++", "-I", "a, \"b\""])),
        ]
    );
}
