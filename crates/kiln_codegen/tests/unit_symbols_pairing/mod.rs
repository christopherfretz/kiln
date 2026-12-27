//! The pairing gate (spec/abi.md "Unit symbols"): an `Ok` row for g++ is the
//! symbol g++ defines for THAT entity, not only a symbol of the object.
//!
//! The evidence is the line: a program is compiled with debug information,
//! and `nm -l` says at which line the entity of each defined symbol is
//! declared. The test owns the source manager, so it knows the line of each
//! row's subject. A line that ends in `//@` declares one subject, and the
//! program makes g++ define it:
//!
//! - an `Ok` row of a subject there is among the symbols defined at the line
//!   (g++ adds the names of its older versions as aliases, so there can be
//!   several);
//! - a guard, a TLS wrapper or a TLS initialization function has no line of
//!   its own: the variable's own row is paired, and the name is defined and
//!   is the one that follows from the variable's symbol ([`derived`]);
//! - an implicit member of a closure type (its conversion function, the
//!   function that one returns, its structors) is a member of the closure
//!   type whose call operator is paired, and of the kind the row speaks of.
//!   It is defined at the line, unless g++ makes no such member, which is
//!   counted;
//! - what answers `NoSymbol` has none.
//!
//! The programs are generated ([`closures`], [`variables`], [`tags`]) or pinned
//! ([`pinned`]). There is no list of exceptions. `KILN_REQUIRE_GNU="13 14 16"`
//! makes a listed version that is missing a failure;
//! `KILN_PAIRING_FULL=1` takes every program of [`tags`], not one in four;
//! `KILN_UNIT_SYMBOLS_DUMP=1` prints what each cell answers.
//! [`count`] judges nothing: asked to, it counts what real units leave
//! unanswered.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_abi::mangle::{Structor, decl_name};
use kiln_abi::unit_symbols::{Compiler, Family, Reason, Role, Subject, UnitSymbol, unit_symbols};
use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_lex::Std;
use kiln_parse::{ParseOptions, ParsedTu};
use kiln_source::SourceManager;

use super::{Real, compilers, text, try_parse_in};

mod closures;
mod count;
mod pinned;
mod tags;
mod variables;

/// Declares an enum and the list of all its variants.
macro_rules! every {
    ($(#[$meta:meta])* enum $name:ident { $($(#[$vmeta:meta])* $variant:ident,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum $name { $($(#[$vmeta])* $variant,)* }
        impl $name {
            const ALL: &[$name] = &[$($name::$variant,)*];
        }
    };
}
use every;

/// [`every!`] with the text of each variant.
macro_rules! every_text {
    ($(#[$meta:meta])* enum $name:ident: $ty:ty {
        $($(#[$vmeta:meta])* $variant:ident => $text:expr,)*
    }) => {
        every! { $(#[$meta])* enum $name { $($(#[$vmeta])* $variant,)* } }
        impl $name {
            /// What is written in the program.
            fn text(self) -> $ty {
                match self { $($name::$variant => $text,)* }
            }
        }
    };
}
use every_text;

/// What ends a line that declares a subject.
const MARK: &str = "//@";

/// A generated program.
struct Cell {
    name: String,
    src: String,
    /// No g++ defines the variable of the program: its object refers to it.
    undefined: bool,
}

/// What g++ says of a program.
#[derive(Default)]
struct Evidence {
    defined: BTreeSet<String>,
    /// The defined symbols by the line their entity is declared at.
    at: BTreeMap<u32, BTreeSet<String>>,
    /// The functions of each comdat group.
    groups: BTreeMap<String, BTreeSet<String>>,
    /// The thread-local symbols with their lines.
    thread_local: Vec<(String, u32)>,
}

/// The rows of a program's marked lines, and what is wrong with them.
#[derive(Default)]
struct Verdict {
    ok: u32,
    paired: u32,
    /// Those of the paired that are implicit members g++ does not make.
    unmade: u32,
    reasons: BTreeMap<String, u32>,
    /// g++ defines something at each marked line, or, where it is said to
    /// define nothing, does not.
    witnessed: bool,
    bad: Vec<String>,
    /// The `Ok` rows, for `KILN_UNIT_SYMBOLS_DUMP`.
    names: Vec<String>,
}

/// Compiles the programs and reads what is defined where; an error for one
/// g++ rejects. `nm` and `readelf` run once for all of them.
fn evidence(gnu: &Real, cells: &[Cell]) -> Vec<Result<Evidence, String>> {
    // The tests run side by side, and two generators can give one name.
    static BATCHES: AtomicUsize = AtomicUsize::new(0);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unit_symbols_pairing");
    std::fs::create_dir_all(&dir).expect("create the directory");
    let batch = BATCHES.fetch_add(1, Ordering::Relaxed);
    let files = |c: &Cell| {
        let stem = format!("{}-{}-{batch}", c.name, std::process::id());
        ["cpp", "s", "o"].map(|x| dir.join(format!("{stem}.{x}")))
    };
    let mut out: Vec<_> = cells.iter().map(|c| compile(gnu, &c.src, &files(c))).collect();
    let compiled = cells.iter().zip(&mut out).filter_map(|(c, e)| {
        let [.., o] = files(c);
        Some((o.display().to_string(), e.as_mut().ok()?))
    });
    read_objects(&mut compiled.collect());
    for (c, e) in cells.iter().zip(&mut out) {
        if let Ok(e) = e {
            for (symbol, line) in std::mem::take(&mut e.thread_local) {
                if e.defined.contains(&symbol) {
                    e.at.entry(line).or_default().insert(symbol);
                }
            }
        }
        for f in files(c) {
            let _ = std::fs::remove_file(f);
        }
    }
    out
}

/// Adds what each object defines, by the path of the object.
fn read_objects(objects: &mut BTreeMap<String, &mut Evidence>) {
    let Some(mut object) = objects.keys().next().cloned() else { return };
    let read = |tool: &str, args: &[&str]| {
        let x = Command::new(tool).args(args).args(objects.keys()).output().expect(tool);
        assert!(x.status.success(), "{tool}: {}", String::from_utf8_lossy(&x.stderr));
        String::from_utf8_lossy(&x.stdout).into_owned()
    };
    let symbols = read("nm", &["-A", "-l", "--defined-only"]);
    let groups = read("readelf", &["-gW"]);
    for l in symbols.lines() {
        // `<object>:<address> <type> <name>[<tab><file>:<line>]`.
        let (symbol, place) = l.split_once('\t').unwrap_or((l, ""));
        let (o, symbol) = symbol.rsplit_once(".o:").expect("an object's path");
        let Some(symbol) = symbol.get(19..) else { continue };
        let e = objects.get_mut(&format!("{o}.o")).expect("a compiled program");
        e.defined.insert(symbol.to_owned());
        if let Some(line) = place.rsplit_once(':').and_then(|(_, n)| n.parse().ok()) {
            e.at.entry(line).or_default().insert(symbol.to_owned());
        }
    }
    let mut group = String::new();
    for l in groups.lines() {
        // "File: <object>" when there is more than one, then
        // "COMDAT group section [ 1] `.group' [<name>] contains 2 sections:"
        // and "   [ 9]   .text.<function>".
        if let Some(o) = l.strip_prefix("File: ") {
            o.clone_into(&mut object);
        } else if l.starts_with("COMDAT") {
            let name = l.split("' [").nth(1).and_then(|n| n.split(']').next());
            name.expect("a group's name").clone_into(&mut group);
        } else if let Some((_, f)) = l.split_once(".text.") {
            let e = objects.get_mut(&object).expect("a compiled program");
            e.groups.entry(group.clone()).or_default().insert(f.trim().to_owned());
        }
    }
}

/// Compiles `src` to the last of `files`.
fn compile(gnu: &Real, src: &str, files: &[PathBuf; 3]) -> Result<Evidence, String> {
    let [cpp, asm, o] = files;
    std::fs::write(cpp, src).expect("write the program");
    let run = |args: &[&str], from: &Path, to: &Path| {
        let mut c = Command::new(&gnu.command);
        c.args(["-std=gnu++23", "-g", "-O0", "-w"]).args(args).arg(from).arg("-o").arg(to);
        let out = c.output().expect("run g++");
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        if out.status.success() { Ok(()) } else { Err(error) }
    };
    let mut e = Evidence::default();
    // `nm` finds no line for a thread-local symbol. The debug information
    // has it, which g++ writes with comments.
    if src.contains("thread_local") {
        run(&["-S", "-dA"], cpp, asm)?;
        run(&["-c"], asm, o)?;
        let text = std::fs::read_to_string(asm).expect("read the assembly");
        e.thread_local = thread_locals(&text);
    } else {
        run(&["-c"], cpp, o)?;
    }
    Ok(e)
}

/// The thread-local symbols of commented assembly, each with the line of its
/// debug information entry, or of the declaration the entry completes.
fn thread_locals(asm: &str) -> Vec<(String, u32)> {
    let hex = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    let mut lines: BTreeMap<u32, u32> = BTreeMap::new();
    let mut found = Vec::new();
    let (mut entry, mut of) = (0, None);
    for l in asm.lines() {
        let value = l.split('#').next().and_then(|v| v.split_whitespace().nth(1)).unwrap_or("");
        if let Some((_, at)) = l.split_once("(DIE (") {
            (entry, of) = (at.split(')').next().and_then(hex).unwrap_or(0), None);
        } else if l.ends_with("# DW_AT_decl_line") {
            // The line of the first declaration, whatever completes it.
            if let Some(n) = hex(value) {
                lines.insert(entry, n);
            }
        } else if l.ends_with("# DW_AT_specification") {
            of = hex(value);
        } else if let Some((symbol, _)) = value.split_once("@dtpoff") {
            found.push((symbol.to_owned(), of.unwrap_or(entry)));
        }
    }
    found.into_iter().filter_map(|(s, d)| Some((s, *lines.get(&d)?))).collect()
}

/// A row with the lines its subject is declared at, in templates too.
type Row = (BTreeSet<u32>, UnitSymbol);

/// The rows for `gnu` of `src`.
fn rows(src: &str, gnu: Compiler) -> Result<(ParsedTu, Vec<Row>), Vec<String>> {
    let sm = SourceManager::new();
    let opts = ParseOptions {
        std: Std::Cxx23,
        gnu: true,
        clang_compat: 22,
        static_init_facts: true,
        ..ParseOptions::default()
    };
    let tu = try_parse_in(&sm, src, &opts)?;
    #[expect(clippy::disallowed_methods, reason = "position: compared with the lines of nm")]
    let line = |d: DeclId| Some(sm.line_col(tu.ast.decls.get(d).loc())?.line);
    // Its declarations, and those of what it is instantiated from.
    let lines = |s: &Subject| match s {
        Subject::Decl(d) => std::iter::successors(Some(*d), |&d| tu.ast.instantiated_from(d))
            .take(8)
            .flat_map(|d| tu.ast.redecls_of(d))
            .filter_map(line)
            .collect(),
        Subject::Type(_) => BTreeSet::new(),
    };
    let rows = unit_symbols(&tu.ast, gnu).into_iter().map(|r| (lines(&r.0), r)).collect();
    Ok((tu, rows))
}

/// The start of a name in `role` when the role has no line of its own.
fn derived_prefix(role: &Role) -> Option<&'static str> {
    match role {
        Role::Guard => Some("_ZGV"),
        Role::TlsWrapper => Some("_ZTW"),
        Role::TlsInit => Some("_ZTH"),
        _ => None,
    }
}

/// The name of the guard or the TLS function that starts with `prefix`, of
/// the variable whose symbol is `variable`: `_ZGV1vIiE` of `_Z1vIiE`, and
/// `_ZGV1v` of `v`.
fn derived(prefix: &str, variable: &str) -> String {
    match variable.strip_prefix("_Z") {
        Some(encoding) => format!("{prefix}{encoding}"),
        None => format!("{prefix}{}{variable}", variable.len()),
    }
}

/// The closure type that `d` is a member of, and whether it is the call
/// operator (which is what the source writes) or an implicit member.
fn closure_member(ast: &Ast, d: DeclId) -> Option<(DeclId, bool)> {
    let closure = ast.first(ast.decls.get(d).ctx()?);
    ast.closure_lambda(closure)?;
    Some((closure, decl_name(ast, d) == "operator()"))
}

/// What follows the closure type in symbol `member`, if that is a member of
/// the closure type whose call operator is named `op`: `cvPFivEEv`.
fn in_closure(member: &str, op: &str) -> Option<String> {
    let plain = |n: &str| n.replace("NK", "N");
    let op = plain(op);
    Some(plain(member).strip_prefix(&op[..=op.rfind("_cl")?])?.to_owned())
}

/// What the name of implicit member `d` of a closure type has after the
/// closure type, in `role`.
fn member_kind(ast: &Ast, d: DeclId, role: &Role) -> Option<&'static str> {
    let is_constructor = match ast.decls.get(d).kind() {
        DeclKind::CXXConversion => return Some("cv"),
        DeclKind::CXXMethod if decl_name(ast, d) == "__invoke" => return Some("4_FUN"),
        DeclKind::CXXConstructor => true,
        DeclKind::CXXDestructor => false,
        _ => return None,
    };
    Some(match (role, is_constructor) {
        (Role::StructorVariant(Structor::Complete), true) => "C1",
        (Role::StructorVariant(Structor::Base), true) => "C2",
        (Role::StructorComdat, true) => "C",
        (Role::StructorVariant(Structor::Complete), false) => "D1",
        (Role::StructorVariant(Structor::Base), false) => "D2",
        (Role::StructorComdat, false) => "D",
        _ => return None,
    })
}

/// Whether an implicit member of the closure type whose call operator is
/// named `op` is paired by name `n`; `Some(false)` when g++ makes no such
/// member. `kind` is that of [`member_kind`].
fn implicit_is_paired(
    n: &str,
    op: &str,
    kind: &str,
    role: &Role,
    e: &Evidence,
    here: &BTreeSet<String>,
) -> Option<bool> {
    let is_one = |s: &String| in_closure(s, op).is_some_and(|m| m.starts_with(kind));
    if !is_one(&n.to_owned()) {
        return None;
    }
    if *role == Role::StructorComdat {
        return match e.groups.get(n) {
            Some(g) => (!g.is_disjoint(here)).then_some(true),
            None => (!e.groups.keys().any(is_one)).then_some(false),
        };
    }
    if here.contains(n) {
        return Some(true);
    }
    (!e.defined.iter().any(is_one)).then_some(false)
}

/// Judges the rows of the marked lines of `src` by what g++ defines.
fn judge(ast: &Ast, cell: &Cell, rows: &[Row], e: &Evidence) -> Verdict {
    let marked: BTreeSet<u32> =
        (1..).zip(cell.src.lines()).filter(|(_, l)| l.ends_with(MARK)).map(|(n, _)| n).collect();
    // The wrapper of a `thread_local` variable is made by each user.
    let is_defined = |l: &u32| match e.at.get(l) {
        Some(at) if cell.undefined => at.iter().any(|s| !s.starts_with("_ZTW")),
        at => at.is_some(),
    };
    let witnessed = marked.iter().all(|l| is_defined(l) != cell.undefined);
    let mut v = Verdict { witnessed, ..Verdict::default() };
    let none = BTreeSet::new();
    let of_marked = || {
        rows.iter().filter_map(|(lines, (s, role, n))| {
            let Subject::Decl(d) = *s else { return None };
            let line = lines.iter().find(|&l| marked.contains(l))?;
            Some((*line, d, role, n, e.at.get(line).unwrap_or(&none)))
        })
    };
    let implicit = |d: DeclId| closure_member(ast, d).filter(|&(_, call)| !call).map(|(c, _)| c);
    // What has a line of its own, and the call operators by closure type.
    let mut own: BTreeMap<DeclId, String> = BTreeMap::new();
    let mut calls: BTreeMap<DeclId, String> = BTreeMap::new();
    for (_, d, role, name, here) in of_marked() {
        if let Ok(n) = name
            && derived_prefix(role).is_none()
            && implicit(d).is_none()
            && here.contains(&text(n))
        {
            calls.extend(closure_member(ast, d).map(|(c, _)| (c, text(n))));
            own.insert(d, text(n));
        }
    }
    for (line, d, role, name, here) in of_marked() {
        let prefix = derived_prefix(role);
        match name {
            Ok(n) => {
                v.ok += 1;
                let n = text(n);
                v.names.push(format!("{line} {role:?} {n}"));
                let paired = match (prefix, implicit(d)) {
                    (Some(p), _) => {
                        own.get(&d).is_some_and(|v| derived(p, v) == n) && e.defined.contains(&n)
                    }
                    (None, Some(c)) => {
                        let made = calls
                            .get(&c)
                            .zip(member_kind(ast, d, role))
                            .and_then(|(op, kind)| implicit_is_paired(&n, op, kind, role, e, here));
                        v.unmade += u32::from(made == Some(false));
                        made.is_some()
                    }
                    (None, None) if *role == Role::StructorComdat => {
                        // Its group holds what is defined at the line.
                        e.groups.get(&n).is_some_and(|g| !g.is_disjoint(here))
                    }
                    (None, None) => here.contains(&n),
                };
                if paired {
                    v.paired += 1;
                } else {
                    v.bad.push(format!("line {line}: {role:?} is Ok({n}), g++ has {here:?}"));
                }
            }
            Err(reason) => {
                *v.reasons.entry(format!("{reason:?}")).or_default() += 1;
                let defined: Vec<&String> = match (reason, prefix, own.get(&d)) {
                    (Reason::NoSymbol, Some(p), Some(n)) => {
                        let stem = derived(p, n);
                        e.defined.iter().filter(|s| s.starts_with(&stem)).collect()
                    }
                    (Reason::NoSymbol, None, _) if *role == Role::StructorComdat => {
                        // A group of one function has its name.
                        let of_variants = |(g, f): &(&String, &BTreeSet<String>)| {
                            !f.is_disjoint(here) && !f.contains(*g)
                        };
                        e.groups.iter().filter(of_variants).map(|(g, _)| g).collect()
                    }
                    (Reason::NoSymbol, None, _) if implicit(d).is_none() => here.iter().collect(),
                    _ => Vec::new(),
                };
                if !defined.is_empty() {
                    v.bad.push(format!("line {line}: {role:?} is NoSymbol, g++ has {defined:?}"));
                }
            }
        }
    }
    v
}

/// The installed g++, after a failure for each version `KILN_REQUIRE_GNU`
/// lists that is missing.
fn gnus() -> Vec<Real> {
    let (real, missing) = compilers();
    let missing: Vec<_> = missing.into_iter().filter(|m| m.starts_with("g++")).collect();
    eprintln!("pairing: {} g++ missing: {missing:?}", missing.len());
    real.into_iter().filter(|r| r.compiler.family == Family::Gnu).collect()
}

/// Judges every cell with every g++, prints the counts, and fails with what
/// is not paired.
fn gate(what: &str, cells: &[Cell]) {
    let gnus = gnus();
    // Two threads for each version.
    let next: Vec<AtomicUsize> = gnus.iter().map(|_| AtomicUsize::new(0)).collect();
    let run = &|i: usize| {
        let g: &Real = &gnus[i];
        let mut out = Vec::new();
        while let Some(batch) = cells.chunks(16).nth(next[i].fetch_add(1, Ordering::Relaxed)) {
            let verdicts = verdicts(g, batch);
            out.extend(batch.iter().zip(verdicts).map(|(c, v)| (g.compiler.version, c, v)));
        }
        out
    };
    let results = std::thread::scope(|s| {
        let threads: Vec<_> = (0..2 * gnus.len()).map(|t| s.spawn(move || run(t / 2))).collect();
        let joined = threads.into_iter().map(|t| t.join().expect("a cell"));
        joined.collect::<Vec<Vec<(u32, &Cell, Verdict)>>>()
    });
    let dump = std::env::var_os("KILN_UNIT_SYMBOLS_DUMP").is_some();
    let mut bad = Vec::new();
    let mut witnessed = BTreeSet::new();
    for g in &gnus {
        let version = g.compiler.version;
        let mut all = Verdict::default();
        let (mut count, mut unwitnessed) = (0, 0);
        for (_, c, v) in results.iter().flatten().filter(|r| r.0 == version) {
            count += 1;
            unwitnessed += u32::from(!v.witnessed);
            if v.witnessed {
                witnessed.insert(&c.name);
            }
            all.ok += v.ok;
            all.paired += v.paired;
            all.unmade += v.unmade;
            for (r, n) in &v.reasons {
                *all.reasons.entry(r.clone()).or_default() += n;
            }
            if dump {
                eprintln!("cell g++-{version} {}: {} {} {:?}", c.name, v.ok, v.paired, v.reasons);
                for n in &v.names {
                    eprintln!("ok g++-{version} {}: {n}", c.name);
                }
            }
            bad.extend(v.bad.iter().map(|b| format!("g++-{version} {}: {b}", c.name)));
        }
        eprintln!(
            "pairing: {what}, g++ {version}: {count} cells ({unwitnessed} not compiled in full), {} Ok, {} paired ({} by the closure type alone), Reasons {:?}",
            all.ok, all.paired, all.unmade, all.reasons
        );
    }
    // A version may fail to compile a program or lose a lambda of it. That no
    // version shows the subjects is a fault of the generator.
    if gnus.len() == 3 {
        let dark = cells.iter().filter(|c| !witnessed.contains(&c.name));
        let what = |c: &Cell| if c.undefined { "a g++ defines" } else { "no g++ defines each" };
        bad.extend(dark.map(|c| format!("{}: {} subject\n{}", c.name, what(c), c.src)));
    }
    assert!(bad.is_empty(), "{} not paired:\n{}", bad.len(), bad.join("\n"));
}

/// The cells with one g++.
fn verdicts(gnu: &Real, cells: &[Cell]) -> Vec<Verdict> {
    let judged = cells.iter().zip(evidence(gnu, cells)).map(|(c, e)| {
        match (rows(&c.src, gnu.compiler), e) {
            (Ok((tu, rows)), Ok(e)) => judge(&tu.ast, c, &rows, &e),
            (Err(e), _) => {
                let bad = vec![format!("rejected by kiln: {e:?}\n{}", c.src)];
                Verdict { bad, ..Verdict::default() }
            }
            // Nothing to pair: not witnessed.
            (_, Err(_)) => Verdict::default(),
        }
    });
    judged.collect()
}

#[test]
fn every_closure_is_paired() {
    gate("closures", &closures::cells());
}

#[test]
fn every_variable_is_paired() {
    gate("variables", &variables::cells());
}

#[test]
fn every_tag_is_paired() {
    // A quarter of the programs takes about a minute.
    gate("tags", &tags::cells(std::env::var_os("KILN_PAIRING_FULL").is_some()));
}
