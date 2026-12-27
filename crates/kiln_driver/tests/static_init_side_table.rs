//! The static-initialization facts change no declaration and reach no
//! stored format (spec/ast.md §25.3, §25.5, WP-6796): a unit parsed with
//! `-fkiln-static-init-facts` has the stored data of every declaration, of
//! every kind, of the same unit parsed without it, bit for bit, and a PCH
//! or a module image made with the option equals the one made without it.
//! What the facts' evaluation adds outside the side table does not disturb
//! what was there: the constants of the unit without the option are the
//! first ones of the unit with it, and a class layout or an overrider table
//! computed for a fact is the one computed on a later demand.
//!
//! The fixed programs always run. Three environment variables add more, and
//! a fourth counts what else the option changes:
//!
//! - `KILN_STATIC_INIT_CORPUS=1`: the single-file C++ tests of
//!   `tests/codegen` and `tests/conformance`, with their `std:` and `args:`;
//! - `KILN_STATIC_INIT_LEVEL=<level>`: the `-fclang-compat=` level of those
//!   tests (22). A variable of this file, not the oracle's: this is none
//!   of the tests that the level 19 job runs a second time;
//! - `KILN_STATIC_INIT_LIST=<file>`: one unit per line, its directory and
//!   its compiler arguments, separated by tabs;
//! - `KILN_STATIC_INIT_REPORT=<file>`: writes, for each of those units, a
//!   line per kind of difference outside the side table, with its size and
//!   an example, and prints the totals. The count compares the common
//!   declarations' whole stored data (header, payload of every kind, bases,
//!   constructor initializers, cold data), the size of every arena and table
//!   of the memory report, the AST dump of the whole unit (implicit
//!   declarations and headers included, the facts' own words taken out), the
//!   written-reference dump, the odr-use dump and the diagnostics. It does
//!   not see a change in place of an expression, statement or type node that
//!   the dump does not print, nor sema's and the evaluator's own state.
//!
//! `KILN_STATIC_INIT_JOBS` is the number of units at a time (4).
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_ast::Ast;
use kiln_ast::consts::{ConstValue, Scalar};
use kiln_ast::decl::{DeclKind, PayloadClass};
use kiln_ast::dump::{DumpOptions, dump_to_string};
use kiln_ast::ids::{ConstValueId, DeclId};
use kiln_driver::front_end::{FrontEndError, FrontEndOptions, run_front_end};

/// One declaration: its kind, its name, its flags, and all else that is
/// stored of it.
#[derive(PartialEq, Eq)]
struct Decl {
    kind: DeclKind,
    name: String,
    flags: u8,
    data: String,
}

/// What one parse of a unit left, as far as the comparison looks.
#[derive(Default)]
struct Unit {
    /// Every declaration, in the order of the arena.
    decls: Vec<Decl>,
    /// The cold data of all declarations.
    cold: String,
    /// The constant arena, entry by entry: type and value.
    consts: Vec<String>,
    /// The class layouts and the overrider tables computed so far, by the
    /// class's first declaration.
    layouts: BTreeMap<DeclId, String>,
    virtuals: BTreeMap<DeclId, String>,
    /// Classes whose table differs from the one computed on demand now that
    /// the unit ended. Some do without the option: a class laid out while a
    /// type it needs was not complete keeps that layout. A fact's evaluation,
    /// after the end of the unit, must add none.
    late: Vec<String>,
    /// Initializers the evaluator ran because something read the variable.
    read_inits: u64,
    /// Everything else, only for the count.
    rest: Option<Rest>,
}

#[derive(Default)]
struct Rest {
    /// Elements of each arena and table.
    sizes: BTreeMap<String, u64>,
    dump: String,
    refs: String,
    odr: String,
    diags: Vec<String>,
}

fn name_of(ast: &Ast, d: DeclId) -> String {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s)).to_owned()
}

/// All that is stored of declaration `d` but its flags. The match is
/// exhaustive: a new kind of payload has to be added.
fn data_of(ast: &Ast, d: DeclId) -> String {
    let (n, a) = (ast.decls.get(d), &ast.decls);
    let mut s = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} #{} ",
        n.misc(),
        n.name(),
        n.ctx(),
        n.next(),
        n.loc(),
        n.ty(),
        n.data()
    );
    let _ = match n.kind().payload() {
        PayloadClass::None => Ok(()),
        PayloadClass::Function => {
            let inits: Vec<_> = a.ctor_inits(d, &ast.lists).collect();
            write!(s, "{:?} {:?} {inits:?}", a.function(d), a.min_args(d))
        }
        PayloadClass::Var => write!(s, "{:?}", a.var(d)),
        PayloadClass::Record => {
            let bases: Vec<_> = a.bases(d, &ast.lists).collect();
            write!(s, "{:?} {bases:?}", a.record(d))
        }
        PayloadClass::Field => write!(s, "{:?}", a.field(d)),
        PayloadClass::Enum => write!(s, "{:?}", a.enumeration(d)),
        PayloadClass::Enumerator => write!(s, "{:?}", a.enumerator(d)),
        PayloadClass::Param => write!(s, "{:?}", a.param(d)),
        PayloadClass::Typedef => write!(s, "{:?}", a.typedef(d)),
        PayloadClass::Namespace => write!(s, "{:?}", a.namespace(d)),
        PayloadClass::Scope => write!(s, "{:?}", a.scope(d)),
        PayloadClass::StaticAssert => write!(s, "{:?}", a.static_assert(d)),
        PayloadClass::Let => write!(s, "{:?}", a.lifetime_extended(d)),
    };
    s
}

/// Constant `c`: its type, its value and the union members its paths name.
fn const_of(ast: &Ast, c: ConstValueId) -> String {
    let v = ast.consts.get(c);
    let mut s = format!("{:?} {v:?}", ast.consts.ty(c));
    if let ConstValue::Scalar(Scalar::Pointer { unions, .. }) = v {
        let _ = write!(s, " {:?}", ast.consts.union_path(unions));
    }
    s
}

/// The dump without the words the facts themselves add to a variable.
fn without_fact_words(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for line in dump.lines() {
        if line.contains(" static-init=") {
            let words = line
                .split(' ')
                .filter(|w| !w.starts_with("static-init=") && !w.starts_with("static-destroy="));
            for (i, w) in words.enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                out.push_str(w);
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Parses the unit of `args` in `dir`, or `None` when it has no AST (a
/// command line that is not one syntax-only unit, or that the driver
/// refuses).
fn parse(dir: &Path, args: &[String], facts: bool, count: bool) -> Option<Unit> {
    let mut o = FrontEndOptions::default();
    o.static_init_facts = facts;
    o.working_directory = Some(dir.to_owned());
    o.call_on_cut_short = true;
    if count {
        o.written_refs = true;
        o.written_ref_keys = true;
        o.written_ref_marks = true;
        o.odr_uses = true;
    }
    let r = run_front_end("kiln++", args, o, |fe| {
        let ast = fe.ast;
        let decls = ast.decls.ids().map(|d| {
            let n = ast.decls.get(d);
            let (kind, flags) = (n.kind(), n.flags().bits());
            Decl { kind, name: name_of(ast, d), flags, data: data_of(ast, d) }
        });
        let mut unit = Unit {
            decls: decls.collect(),
            cold: format!("{:?}", ast.decls.cold),
            consts: ast.consts.ids().map(|c| const_of(ast, c)).collect(),
            read_inits: fe.oven.stats().read_inits(),
            ..Unit::default()
        };
        let classes = ast.decls.ids().filter(|&d| {
            ast.first(d) == d && ast.decls.get(d).kind().payload() == PayloadClass::Record
        });
        for d in classes {
            if let Some(early) = ast.layouts.get(d) {
                if *early != kiln_abi::layout::record_layout(ast, d, fe.target) {
                    unit.late.push(format!("layout of {} ({d:?})", name_of(ast, d)));
                }
                unit.layouts.insert(d, format!("{early:?}"));
            }
            if let Some(early) = ast.virtuals.get(d) {
                if kiln_sema::class::compute_virtuals(ast, d).as_ref() != Some(early) {
                    unit.late.push(format!("overriders of {} ({d:?})", name_of(ast, d)));
                }
                unit.virtuals.insert(d, format!("{early:?}"));
            }
        }
        if count {
            let mut rest = Rest::default();
            for row in ast.memory().rows {
                // The table under test, and two rows that measure other rows.
                if !row.name.starts_with("static_init_records")
                    && !row.name.starts_with("journal.")
                    && !row.name.starts_with("instantiation.")
                {
                    rest.sizes.insert(row.name, row.count);
                }
            }
            let opts = DumpOptions {
                implicit: true,
                all_files: true,
                sources: Some(fe.sm),
                main_file: fe.main_file,
                ..DumpOptions::default()
            };
            rest.dump = without_fact_words(&dump_to_string(ast, &opts));
            rest.refs = ast.written_refs.dump(ast, fe.sm, fe.main_file);
            rest.odr = kiln_ast::odr_uses::dump(ast, fe.sm, fe.main_file);
            unit.rest = Some(rest);
        }
        unit
    });
    let r = match r {
        Ok(r) => r,
        Err(FrontEndError::NotSyntaxOnly | FrontEndError::NotOneInput) => return None,
        Err(e) => panic!("{args:?}: {e}"),
    };
    let mut unit = r.value?;
    if let Some(rest) = &mut unit.rest {
        rest.diags =
            r.diagnostics.iter().map(|d| format!("{:?}: {}", d.level, d.message)).collect();
    }
    Some(unit)
}

/// What the option must leave as it is, of `off` in `on`, one line for each
/// difference: the kind of difference first, then an example.
fn promise_differences(off: &Unit, on: &Unit) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let clip = |s: String| s.chars().take(600).collect::<String>();
    for (a, b) in off.decls.iter().zip(&on.decls) {
        if a.flags != b.flags {
            let what = format!("{}: {:#04x} -> {:#04x}", a.name, a.flags, b.flags);
            out.push((format!("declaration flags changed: {:?}", a.kind), what));
        }
        if a.kind != b.kind || a.data != b.data {
            let what = clip(format!("{}: {} -> {}", a.name, a.data, b.data));
            out.push((format!("declaration data changed: {:?}", a.kind), what));
        }
    }
    for b in on.decls.iter().skip(off.decls.len()) {
        out.push((format!("declaration added: {:?}", b.kind), b.name.clone()));
    }
    for a in off.decls.iter().skip(on.decls.len()) {
        out.push((format!("declaration missing: {:?}", a.kind), a.name.clone()));
    }
    if off.cold != on.cold {
        let lines = |s: &str| s.replace("}, ", "},\n").replace("), ", "),\n");
        let example = line_differences(&lines(&off.cold), &lines(&on.cold));
        out.push((
            "cold declaration data changed".to_owned(),
            example.map_or_else(String::new, |e| e.1),
        ));
    }
    // The constants of `off` come first, each with its id: whatever refers
    // to one there refers to the same one in `on`.
    for (i, a) in off.consts.iter().enumerate() {
        if on.consts.get(i) != Some(a) {
            let what = format!("{i}: {a} -> {:?}", on.consts.get(i));
            out.push(("constant renumbered".to_owned(), clip(what)));
        }
    }
    for (kind, a, b) in [
        ("layout changed", &off.layouts, &on.layouts),
        ("overrider table changed", &off.virtuals, &on.virtuals),
    ] {
        for (d, l) in a {
            if b.get(d) != Some(l) {
                out.push((kind.to_owned(), clip(format!("{d:?}: {l} -> {:?}", b.get(d)))));
            }
        }
    }
    for l in on.late.iter().filter(|l| !off.late.contains(l)) {
        out.push(("table differs from a later one".to_owned(), l.clone()));
    }
    out
}

/// The lines of `on` that `off` lacks and the reverse (as multisets), and
/// one of them.
fn line_differences(off: &str, on: &str) -> Option<(u64, String)> {
    if off == on {
        return None;
    }
    let mut lines: BTreeMap<&str, i64> = BTreeMap::new();
    for l in on.lines() {
        *lines.entry(l.trim_start_matches([' ', '|', '`', '-'])).or_default() += 1;
    }
    for l in off.lines() {
        *lines.entry(l.trim_start_matches([' ', '|', '`', '-'])).or_default() -= 1;
    }
    let n = lines.values().map(|v| v.unsigned_abs()).sum::<u64>();
    let example = lines.iter().find(|(_, v)| **v != 0).map_or_else(
        || "the same lines in another order".to_owned(),
        |(l, v)| format!("{} {l}", if *v > 0 { '+' } else { '-' }),
    );
    Some((n.max(1), example.chars().take(200).collect()))
}

/// Every kind of difference outside the side table: kind, size, example.
fn count_differences(off: &Unit, on: &Unit) -> Vec<(String, u64, String)> {
    let mut out: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut add = |kind: String, n: u64, example: &dyn Fn() -> String| {
        out.entry(kind).or_insert_with(|| (0, example())).0 += n;
    };
    for (kind, example) in promise_differences(off, on) {
        add(kind, 1, &|| example.clone());
    }
    let (Some(off), Some(on)) = (&off.rest, &on.rest) else { panic!("not counted") };
    for (name, n) in &on.sizes {
        let was = off.sizes.get(name).copied().unwrap_or(0);
        if *n != was {
            add(format!("size: {name}"), n.abs_diff(was), &|| format!("{was} -> {n}"));
        }
    }
    for (kind, a, b) in [
        ("AST dump lines", &off.dump, &on.dump),
        ("written-reference dump lines", &off.refs, &on.refs),
        ("odr-use dump lines", &off.odr, &on.odr),
        ("diagnostics", &off.diags.join("\n"), &on.diags.join("\n")),
    ] {
        if let Some((n, example)) = line_differences(a, b) {
            add(kind.to_owned(), n, &|| example.clone());
        }
    }
    out.into_iter().map(|(k, (n, e))| (k, n, e)).collect()
}

/// A tooling client's program first, then one variable or more of each
/// kind the facts distinguish.
const PROGRAMS: [(&str, &str); 14] = [
    ("static local", "int g(); int f() { static int s = 3 * 7; return s + g(); }\n"),
    (
        "namespace-scope const class object",
        "struct P { int a, b; constexpr P(int x) : a(x), b(x + 1) {} };\nconst P p(4);\n\
         int use() { return p.a; }\n",
    ),
    ("dynamic thread_local", "int g(); thread_local int t = g();\nint use() { return t; }\n"),
    (
        "inline variable of a class template specialization",
        "template <class T> struct H { static inline T v = T(6) * 7; };\n\
         int use() { return H<int>::v; }\n",
    ),
    (
        "out-of-line member of a class template",
        "template <class T> struct Tr { int v; static Tr r; };\n\
         template <class T> Tr<T> Tr<T>::r{1};\nint use() { return Tr<int>::r.v; }\n",
    ),
    (
        "references to temporaries",
        "struct A { int a; };\nstatic const int &r = 5;\nconst A &ra = A{3};\n\
         int g();\nconst int &rd = g();\nint use() { static const A &l = A{r}; return l.a; }\n",
    ),
    (
        "destruction",
        "struct D { int x; constexpr D(int v) : x(v) {} constexpr ~D() {} };\n\
         struct R { int x; constexpr R(int v) : x(v) {} ~R(); };\nD d(1); R r(2);\n\
         static const D cd(3);\n",
    ),
    (
        "constant and early static",
        "constexpr int c = 3; const int n = c + 1; constinit int ci = n; int z; int m = n * 2;\n\
         extern const int e; int early = e; const int e = 9; double q = 1.0 / 4; int *pz = &z;\n",
    ),
    (
        "variable templates",
        "template <class T> T vt = T(3); template <class T> inline T ivt = vt<T> + 1;\n\
         template <> int vt<char> = 8;\nint use() { return vt<int> + ivt<long> + vt<char>; }\n",
    ),
    (
        "functions the evaluation needs",
        "template <class T> constexpr T twice(T t) { return t + t; }\n\
         template <class T> struct W { T t; constexpr W(T u) : t(twice(u)) {} };\n\
         W<int> w(5); int s = twice(4L);\nint use() { static W<char> l('a'); return l.t + s; }\n",
    ),
    (
        "arrays and pointers",
        "int a[] = {1, 2, 3}; const char *s = \"xy\"; struct S { int a[2]; const char *n; };\n\
         S t[] = {{{1, 2}, \"a\"}, {{3}, \"b\"}}; int f(); int (*fp)() = f; int *end = a + 3;\n",
    ),
    (
        "reliance on an enumerator range",
        "enum E { A, B };\ninline int id(int n) { return n; }\nstatic int v = (int)(E)1;\n\
         static union { int bu; };\nint use() { static const int k = id(v) + bu; return k; }\n",
    ),
    (
        "temporaries of extended lifetime",
        "struct A { int a; };\nconst A &l = A{6};\nA &&m = A{7};\nconst int &n = l.a;\n\
         struct L { const A &r; int i; };\nL ag{A{8}, 9};\nconstexpr const A &c = A{10};\n\
         int use() { static const A &s = A{11}; return s.a + m.a + n + c.a; }\n",
    ),
    (
        "layouts and overrider tables",
        "struct B { virtual int f() const { return 1; } int b = 2; };\n\
         struct V : virtual B { int f() const override { return 3; } char c = 4; };\n\
         struct C : B { constexpr C() {} int f() const override { return 5; } long l = 6; };\n\
         struct E {}; struct F : E { E e; int x; };\nC cs[2]; V v; static F ff[3];\n\
         const B &rb = cs[1]; int i = cs[0].f();\nint use() { return rb.f() + v.f() + ff[1].x; }\n",
    ),
];

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|&s| s.to_owned()).collect()
}

fn program_args(level: &str) -> Vec<String> {
    let compat = format!("-fclang-compat={level}");
    words(&["-fsyntax-only", "-std=c++23", "-w", &compat, "main.cpp"])
}

/// With the option every declaration is what it is without it, every
/// constant keeps its id, and the class tables are the same.
#[test]
fn a_declaration_is_the_same_with_the_facts() {
    let dir = scratch::scratch("side-table");
    let mut bad = String::new();
    let (mut constants, mut layouts, mut virtuals) = (0, 0, 0);
    for level in ["22", "19"] {
        for (name, src) in PROGRAMS {
            std::fs::write(dir.join("main.cpp"), src).unwrap();
            let args = program_args(level);
            let off = parse(&dir, &args, false, false).expect("parsed");
            let on = parse(&dir, &args, true, false).expect("parsed");
            assert!(off.decls.iter().any(|d| d.kind == DeclKind::Var), "{name}");
            for (kind, example) in promise_differences(&off, &on) {
                let _ = writeln!(bad, "level {level}, {name}: {kind}: {example}");
            }
            constants += on.consts.len() - off.consts.len();
            layouts += on.layouts.len() - off.layouts.len();
            virtuals += on.virtuals.len() - off.virtuals.len();
        }
    }
    assert!(bad.is_empty(), "the unit differs with the option:\n{bad}");
    // The facts did intern constants and compute class layouts here.
    assert!(constants > 0 && layouts > 0, "{constants} {layouts} {virtuals}");
}

/// A class layout and an overrider table that a fact's evaluation computed
/// are those a later demand computes in the unit without the option.
#[test]
fn a_table_computed_for_a_fact_is_the_later_one() {
    let dir = scratch::scratch("side-table-early");
    let src = "struct E {};\nstruct F : E { E e; int x; constexpr F(int i) : x(i) {} };\n\
               struct B { virtual int f() const { return 1; } int b = 2; };\n\
               struct C : B { constexpr C() {} int f() const override { return 5; } char c = 6; };\n\
               struct V : virtual B { int f() const override { return 7; } };\n\
               struct P { virtual int f() const; int x; constexpr P(int x) : x(x) {} }; P p(3);\n\
               F f(3); C c; const B &r = c; V v; int i = c.f();\n";
    std::fs::write(dir.join("main.cpp"), src).unwrap();
    for level in ["22", "19"] {
        let run = |facts: bool| {
            let mut o = FrontEndOptions::default();
            o.static_init_facts = facts;
            o.working_directory = Some(dir.clone());
            run_front_end("kiln++", &program_args(level), o, |fe| {
                let ast = fe.ast;
                let first = |n: &str| {
                    let is = |d: &DeclId| {
                        ast.decls.get(*d).kind().payload() == PayloadClass::Record
                            && name_of(ast, *d) == n
                    };
                    ast.first(ast.decls.ids().find(is).expect("declared"))
                };
                let classes = ["E", "F", "B", "C", "V", "P"].map(first);
                classes.map(|d| {
                    let virtuals = kiln_sema::class::compute_virtuals(ast, d);
                    (
                        ast.layouts.get(d).cloned(),
                        ast.virtuals.get(d).cloned(),
                        kiln_abi::layout::record_layout(ast, d, fe.target),
                        virtuals.expect("complete"),
                    )
                })
            })
            .unwrap()
            .value
            .expect("parsed")
        };
        let (off, on) = (run(false), run(true));
        let mut early_layouts = 0;
        let mut early_virtuals = 0;
        for (off, on) in off.iter().zip(&on) {
            if let Some(l) = &on.0 {
                early_layouts += usize::from(off.0.is_none());
                assert_eq!(*l, off.2, "level {level}");
            }
            if let Some(v) = &on.1 {
                early_virtuals += usize::from(off.1.is_none());
                assert_eq!(*v, off.3, "level {level}");
            }
            assert_eq!((&on.2, &on.3), (&off.2, &off.3), "level {level}");
        }
        assert!(early_layouts > 0, "level {level}: no fact computed a layout");
        assert!(early_virtuals > 0, "level {level}: no fact computed an overrider table");
    }
}

/// Here each constant variable is declared before its readers, so they
/// reuse its recorded value (spec/ast.md §25.2). A later definition or
/// a specialization instantiated by a read can be evaluated for that read
/// and again for its own fact.
/// For a non-constant initializer the first reader folds it and the
/// evaluator keeps the result for the others.
#[test]
fn a_variable_is_evaluated_once_for_the_facts() {
    let dir = scratch::scratch("side-table-once");
    let head = "struct W { double s; constexpr W(int n) : s(0) {\n\
                for (int i = 0; i < n; ++i) s += i * 0.5; } };\nint g();\n";
    let constant = "const W a(100), b(200); const double c = 1.5;\n\
                    double r0 = a.s, r1 = a.s + b.s, r2 = c, r3 = b.s + c;\n\
                    int use() { static double l = b.s + c; return l > 0; }\n";
    let folded = "const W a(100); const double c = a.s + 1, d = g() + 0.5;\n\
                  double r0 = c, r1 = d, r2 = c + d, r3 = c, r4 = d;\n";
    for level in ["22", "19"] {
        for (src, runs) in [(constant, 0), (folded, 2)] {
            std::fs::write(dir.join("main.cpp"), format!("{head}{src}")).unwrap();
            let reads = |facts: bool| {
                parse(&dir, &program_args(level), facts, false).expect("parsed").read_inits
            };
            assert_eq!((reads(false), reads(true)), (0, runs), "level {level}: {src}");
        }
    }
}

fn cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            cpp_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "cpp") {
            out.push(p);
        }
    }
}

/// The single-file tests of the corpus: a test with modules or further
/// units, or whose arguments name a toolchain file, is left out.
fn corpus() -> Vec<(PathBuf, Vec<String>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let mut files = Vec::new();
    cpp_files(&root.join("tests/codegen"), &mut files);
    cpp_files(&root.join("tests/conformance"), &mut files);
    let mut out = Vec::new();
    for p in files {
        let Ok(src) = std::fs::read_to_string(&p) else { continue };
        let header = || src.lines().filter_map(|l| l.strip_prefix("//@ "));
        if header().any(|l| {
            ["module:", "header-unit:", "unit:", "expect: pp", "expect: ice"]
                .iter()
                .any(|k| l.starts_with(k))
        }) {
            continue;
        }
        let test_dir = p.parent().unwrap().to_str().unwrap();
        let mut args = words(&["-fsyntax-only", "-w"]);
        let std = header().find_map(|l| l.strip_prefix("std:")).map_or("c++26", str::trim);
        args.push(format!("-std={std}"));
        if let Ok(level) = std::env::var("KILN_STATIC_INIT_LEVEL") {
            args.push(format!("-fclang-compat={level}"));
        }
        for l in header().filter_map(|l| l.strip_prefix("args:")) {
            args.extend(l.split_whitespace().map(|w| w.replace("%{test_dir}", test_dir)));
        }
        if args.iter().any(|a| a.contains("%{") || a.contains(['"', '\'', '\\'])) {
            continue;
        }
        args.push(p.to_str().unwrap().to_owned());
        out.push((root.clone(), args));
    }
    out
}

/// The count is not blind: two units, one with a further instantiation, a
/// further use and a further diagnostic, differ in every kind it compares.
#[test]
fn the_count_sees_what_differs() {
    let dir = scratch::scratch("side-table-count");
    let unit = |last: &str| {
        let src = format!(
            "template <class T> constexpr T twice(T t) {{ return t + t; }}\n\
             struct Q {{ int q = 1; }};\nint only;\nint f(int);\nint g() {{ return f(1); }}\n{last}\n"
        );
        std::fs::write(dir.join("main.cpp"), src).unwrap();
        let args = words(&["-fsyntax-only", "-std=c++23", "-Wunused-value", "main.cpp"]);
        parse(&dir, &args, false, true).expect("parsed")
    };
    let (a, b) = (unit(""), unit("void h() { static double k = twice(2.5); Q q; f(only); k; }"));
    let same = count_differences(&a, &a);
    assert!(same.is_empty(), "{same:?}");
    let got = count_differences(&a, &b);
    for kind in [
        "declaration added: Function",
        "declaration added: Var",
        "declaration data changed: CXXRecord",
        "declaration flags changed: Var",
        "size: exprs.nodes",
        "size: stmts.nodes",
        "size: consts.nodes",
        "AST dump lines",
        "written-reference dump lines",
        "odr-use dump lines",
        "diagnostics",
    ] {
        assert!(got.iter().any(|(k, n, _)| k == kind && *n > 0), "{kind}: {got:#?}");
    }
    // A change in place, of kinds of declarations with a payload of their
    // own: the same declarations at the same places in both units.
    let unit = |src: &str| {
        std::fs::write(dir.join("main.cpp"), src).unwrap();
        parse(&dir, &program_args("22"), false, true).expect("parsed")
    };
    let of = |init: &str, n: &str, under: &str| {
        unit(&format!(
            "struct A {{ int a; int b : {n}; }};\n{init} const A &l = A{{6}};\n\
             enum E : {under} {{ e = {n} }};\nvoid f(int = {n});\ntypedef int T[{n}];\ntypedef {under} U;\n"
        ))
    };
    let got = count_differences(&of("         ", "3", "int "), &of("constinit", "4", "long"));
    for kind in [
        "declaration data changed: LifetimeExtendedTemporary",
        "declaration data changed: Var",
        "declaration data changed: Enum",
        "declaration data changed: Typedef",
        "constant renumbered",
    ] {
        assert!(got.iter().any(|(k, n, _)| k == kind && *n > 0), "{kind}: {got:#?}");
    }
}

/// One listed unit: its index, whether it parsed, what the option must
/// leave and did not, the count.
type Row = (usize, bool, Vec<(String, String)>, Vec<(String, u64, String)>);

/// The same over the units the environment names (the module comment).
#[test]
fn listed_units_are_the_same_with_the_facts() {
    let mut units = Vec::new();
    if std::env::var_os("KILN_STATIC_INIT_CORPUS").is_some() {
        units.extend(corpus());
    }
    if let Some(list) = std::env::var_os("KILN_STATIC_INIT_LIST") {
        for l in std::fs::read_to_string(list).unwrap().lines() {
            let mut w = l.split('\t').map(str::to_owned);
            let dir = PathBuf::from(w.next().unwrap());
            units.push((dir, w.collect()));
        }
    }
    let report = std::env::var_os("KILN_STATIC_INIT_REPORT");
    let jobs = std::env::var("KILN_STATIC_INIT_JOBS").map_or(4, |n| n.parse().unwrap());
    let next = AtomicUsize::new(0);
    let rows: Mutex<Vec<Row>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((dir, args)) = units.get(i) else { break };
                    let count = report.is_some();
                    let row = match (parse(dir, args, false, count), parse(dir, args, true, count))
                    {
                        (Some(off), Some(on)) => {
                            let diffs =
                                if count { count_differences(&off, &on) } else { Vec::new() };
                            (i, true, promise_differences(&off, &on), diffs)
                        }
                        (None, None) => (i, false, Vec::new(), Vec::new()),
                        _ => panic!("{args:?}: the option decides whether there is an AST"),
                    };
                    rows.lock().unwrap().push(row);
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by_key(|r| r.0);
    let parsed = rows.iter().filter(|r| r.1).count();
    let differ = rows.iter().filter(|r| !r.3.is_empty()).count();
    println!(
        "units {}, parsed {parsed}, a declaration, a constant id or a class table differs in {}",
        units.len(),
        { rows.iter().filter(|r| !r.2.is_empty()).count() }
    );
    if let Some(report) = report {
        let mut text = String::new();
        let mut totals: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for (i, _, _, diffs) in &rows {
            let unit = units[*i].1.last().unwrap();
            for (kind, n, example) in diffs {
                let _ = writeln!(text, "{unit}\t{kind}\t{n}\t{example}");
                let t = totals.entry(kind).or_default();
                *t = (t.0 + 1, t.1 + n);
            }
        }
        std::fs::write(report, text).unwrap();
        println!("units that differ outside the side table: {differ}");
        for (kind, (units, n)) in totals {
            println!("{units:6} units {n:8}  {kind}");
        }
    }
    let bad: BTreeSet<String> = rows
        .iter()
        .flat_map(|r| {
            r.2.iter().map(|(k, e)| format!("{}: {k}: {e}", units[r.0].1.last().unwrap()))
        })
        .collect();
    let first: Vec<&String> = bad.iter().take(40).collect();
    assert!(bad.is_empty(), "{} differences with the option: {first:#?}", bad.len());
}

/// Declarations every one of which an image carries, with a variable of
/// each kind whose fact has a value.
const STORED: &str = "\
struct P { int a, b; constexpr P(int x) : a(x), b(x + 1) {} };
struct D { int x; constexpr D(int v) : x(v) {} constexpr ~D() {} };
template <class T> constexpr T twice(T t) { return t + t; }
template <class T> struct H { static inline T v = T(6) * 7; };
enum E { A, B };
int g();
const P p(4);
D d(1);
int plain = 3 * 7;
int called = twice(4);
int ranged = (int)(E)1;
inline int in = 5;
thread_local int t = g();
double q = 1.0 / 4;
const char *s = \"xy\";
inline int f() { static int l = 3 * 7; return l + H<int>::v; }
";

fn kiln(dir: &Path, args: &[&str]) -> String {
    let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe).current_dir(dir).args(args).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{args:?}: {err}");
    err + &String::from_utf8_lossy(&o.stdout)
}

/// A PCH and a module file with a declaration image are byte for byte the
/// same with the option.
#[test]
fn a_stored_unit_is_the_same_with_the_facts() {
    let dir = scratch::scratch("side-table-stores");
    std::fs::write(dir.join("h.h"), STORED).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{STORED}}}\n"))
        .unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let store = |out: &str, input: &[&str]| {
            let made = |facts: &[&str]| {
                let head = ["-std=c++23", "-w", level];
                let log = kiln(&dir, &[&head, facts, input, &["-o", out]].concat());
                (std::fs::read(dir.join(out)).unwrap(), log)
            };
            let (off, log) = made(&[]);
            let (on, _) = made(&["-fkiln-static-init-facts"]);
            assert!(off == on, "{level} {out}: {} bytes, {} with the option", off.len(), on.len());
            log
        };
        store("h.pch", &["-x", "c++-header", "h.h"]);
        let log = store(
            "m.pcm",
            &["-fkiln-bmi-image", "-fkiln-bmi-image-census", "--precompile", "m.cppm"],
        );
        // The module file has its image: nothing kept it from being made.
        assert!(log.contains(" carried, 0 not"), "{level}: {log}");
    }
}
