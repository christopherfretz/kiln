//! Objects of kiln linked with objects of another compiler that define the
//! same variable (WP-6826; [basic.def.odr], [basic.start.static]): an inline
//! variable, a static member of a template, a variable template
//! specialization, a `weak` variable or a static local of an inline function,
//! and each temporary that one of them extends, have one storage in the
//! program. Both objects have to agree on whether it is data or is started at
//! run time. The programs are generated: a cell is one choice on each axis,
//! `kind/shape/when/place/opt/partner/role`, such as
//! `k1/s04/w2/ns/O2/clang22/kiln-exe`.
//!
//! Each program prints three reads of the variable: the executable's, the
//! library's, and one that an initializer of the library made. A cell is right
//! when they are `5 5 5`. `mixed_grid/known-<arch>.txt` has one sorted line
//! for every wrong cell, `cell | printed | class`. The class is `partner` when
//! the partner alone, in both roles, is wrong too, else `kiln`. The test fails
//! when a cell differs from the list in either direction. For an architecture
//! without a list, only the `w0` cells have to be right.
//!
//! - `KILN_MIXED_GRID=full` runs every cell. Without it the test runs every
//!   listed cell, every `w0` cell at `-O0`, and one cell in eight of the rest.
//! - `KILN_MIXED_GRID=<part of a cell>` runs the cells with that text in their
//!   name, prints their programs and results, and compares nothing.
//! - `KILN_MIXED_GRID_BLESS=1` rewrites the lines of the cells that ran.
//!
//! To add a value to an axis, add a row to its table: [`KINDS`], [`SHAPES`],
//! [`WHENS`], [`PLACES`], [`OPTS`], [`PARTNERS`] (a compiler also needs its arm
//! in [`Compiler`]) or [`ROLES`]. The tables say what a row holds. Names of
//! rows are part of the cells' names, so do not reuse or renumber them. Then
//! run once with `KILN_MIXED_GRID=full KILN_MIXED_GRID_BLESS=1`, read the new
//! lines of the list, and commit it.
#![forbid(unsafe_code)]

mod scratch;
mod toolchain;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use scratch::scratch;

/// How the variable is shared: name, definition, read. In every table `$`
/// becomes `_` and the name of the shape, which keeps the shapes of one source apart
/// at file scope too. `T$` is the type of the variable, `@I` its initializer.
const KINDS: [(&str, &str, &str); 9] = [
    ("k1", "inline T$ m$ = @I;", "m$"),
    ("k2", "struct C$ { static inline T$ m = @I; };", "C$::m"),
    (
        "k3",
        "template <class X> struct C$ { static T$ m; };\ntemplate <class X> T$ C$<X>::m = @I;",
        "C$<int>::m",
    ),
    ("k4", "template <class X> T$ m$ = @I;", "m$<int>"),
    // `extern`: a const variable that is not inline has internal linkage.
    ("k5", "extern __attribute__((weak)) T$ m$ = @I;", "m$"),
    ("k6", "inline T$ &g$() { static T$ m = @I; return m; }", "g$()"),
    ("k7", "template <class X> T$ &g$() { static T$ m = @I; return m; }", "g$<int>()"),
    ("k8", "inline thread_local T$ m$ = @I;", "m$"),
    ("k9", "inline T$ &g$() { static thread_local T$ m = @I; return m; }", "g$()"),
];

struct Shape {
    name: &'static str,
    /// The classes that the shape needs.
    types: &'static str,
    /// The type of the variable.
    ty: &'static str,
    /// The initializer. `@E` is the expression of [`WHENS`], also in `types`.
    init: &'static str,
    /// An `int` expression that is 5; `@M` is the variable.
    read: &'static str,
}

const fn shape(
    name: &'static str,
    types: &'static str,
    ty: &'static str,
    init: &'static str,
    read: &'static str,
) -> Shape {
    Shape { name, types, ty, init, read }
}

const LITERAL: &str = "struct P$ { int n; constexpr P$(int x) : n(x) {} };";
const REFERENCE: &str = "struct R$ { const int &r; int k; };";

const SHAPES: [Shape; 18] = [
    shape("s01", "", "const int", "@E", "@M"),
    shape("s02", "", "int", "@E", "@M"),
    shape("s03", "", "const double", "@E", "(int)@M"),
    shape("s04", "", "const int &", "@E", "@M"),
    shape("s05", "", "int &&", "@E", "@M"),
    shape("s06", LITERAL, "const P$", "P$(@E)", "@M.n"),
    shape(
        "s07",
        "struct P$ { int n; constexpr P$(int x) : n(x) {} ~P$() {} };",
        "const P$",
        "P$(@E)",
        "@M.n",
    ),
    shape("s08", LITERAL, "const P$ &", "P$(@E)", "@M.n"),
    shape(
        "s09",
        "struct S$ { const char *p; int n; };",
        "const S$ &",
        "{\"abc\", @E}",
        "@M.n + (@M.p[0] - 'a')",
    ),
    shape("s10", "", "const std::initializer_list<int>", "{@E, 2}", "@M.begin()[0]"),
    shape("s11", REFERENCE, "const R$", "{@E, 7}", "@M.r + @M.k - 7"),
    shape(
        "s12",
        "struct A$ { int n; int o; };\nstruct R$ { const int &r; int k; };",
        "const R$",
        "{A${@E, 2}.n, 7}",
        "@M.r + @M.k - 7",
    ),
    shape(
        "s13",
        "using Arr$ = int[2];\nstruct R$ { const int &r; int k; };",
        "const R$",
        "{Arr${@E, 2}[0], 7}",
        "@M.r + @M.k - 7",
    ),
    shape("s14", "struct R$ { const int &&r; int k; };", "const R$", "{@E, 7}", "@M.r + @M.k - 7"),
    shape("s15", "struct M$ { mutable int n; };", "const M$ &", "M${@E}", "@M.n"),
    shape(
        "s16",
        "struct R$ { const int &r; int k; };\ninline int h$() { return 7; }",
        "R$",
        "{@E, h$()}",
        "@M.r + @M.k - 7",
    ),
    shape(
        "s17",
        "struct R$ { const int &r; int k; };\nstruct N$ { const R$ &s; int n; };",
        "const N$ &",
        "{{@E, 1}, 2}",
        "@M.s.r + @M.s.k + @M.n - 3",
    ),
    shape(
        UNEXTENDED_19,
        "struct D$ { int k; const int &r = @E; };",
        "const D$",
        "{7}",
        "@M.r + @M.k - 7",
    ),
];

/// Clang 19 does not extend a temporary that a default member initializer
/// binds in aggregate initialization (CWG1815; clang 20 does). The reference
/// dangles, so a program with an object of clang 19 has no defined value.
const UNEXTENDED_19: &str = "s18";

struct When {
    name: &'static str,
    /// The expression that initializes the variable; it is 5.
    expr: &'static str,
    /// Before the definition of the variable.
    before: &'static str,
    /// After it. `@R` is the read, `@U` differs per unit.
    after: &'static str,
}

const WHENS: [When; 7] = [
    When { name: "w0", expr: "4 + 1", before: "", after: "" },
    When {
        name: "w1",
        expr: "v$ + 1",
        before: "namespace { extern const int v$; }",
        after: "namespace { extern const int v$ = 4; }",
    },
    When {
        name: "w2",
        expr: "v$ + 1",
        before: "namespace { extern const int v$; }",
        after: "static int q$ = @R;\nnamespace { extern const int v$ = 4; }",
    },
    When {
        name: "w3",
        expr: "v$ + 1",
        before: "namespace { extern const int v$; }",
        after: "int between_@U$() { return @R; }\nnamespace { extern const int v$ = 4; }",
    },
    When {
        name: "w4",
        expr: "f$() + 1",
        before: "constexpr int f$();",
        after: "constexpr int f$() { return 4; }",
    },
    When {
        name: "w5",
        expr: "a$[1] + 1",
        before: "namespace { extern const int a$[]; }",
        after: "namespace { extern const int a$[] = {1, 4}; }",
    },
    // A value at the declaration, by an evaluation that is not constant.
    When {
        name: "w6",
        expr: "at$(1) + 1",
        before: "constexpr int a$[2] = {3, 4};\n\
                 constexpr const int &at$(double x) { return a$[x / 0.0 > 0]; }",
        after: "",
    },
];

/// Where the declarations of a shape are: name, what opens it, what closes it.
const PLACES: [(&str, &str, &str); 2] =
    [("file", "", ""), ("ns", "namespace N$ {\n", "} // namespace N$\n")];

const OPTS: [&str; 2] = ["O0", "O2"];

/// The other compiler: name, itself, the kiln that is linked with it.
const PARTNERS: [(&str, Compiler, Compiler); 3] = [
    ("clang22", Compiler::Clang22, Compiler::Kiln22),
    ("clang19", Compiler::Clang19, Compiler::Kiln19),
    ("g++", Compiler::Gcc, Compiler::Kiln22),
];

/// Name, whether kiln compiles the executable's source, whether it compiles
/// the library's, whether the library is linked statically. In a static link
/// the object of the executable comes first.
const ROLES: [(&str, bool, bool, bool); 5] = [
    ("kiln-exe", true, false, false),
    ("kiln-lib", false, true, false),
    (BOTH, true, true, false),
    ("kiln-first", true, false, true),
    ("partner-first", false, true, true),
];

/// The role without a partner: it is never wrong.
const BOTH: &str = "kiln-both";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Compiler {
    Kiln22,
    Kiln19,
    Clang22,
    Clang19,
    Gcc,
}

impl Compiler {
    fn name(self) -> &'static str {
        match self {
            Compiler::Kiln22 => "kiln22",
            Compiler::Kiln19 => "kiln19",
            Compiler::Clang22 => "clang22",
            Compiler::Clang19 => "clang19",
            Compiler::Gcc => "gcc",
        }
    }

    fn command(self) -> Command {
        let kiln = || Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let mut c = match self {
            Compiler::Kiln22 | Compiler::Kiln19 => Command::new(kiln()),
            Compiler::Clang22 => Command::new("clang++-22"),
            Compiler::Clang19 => Command::new("clang++-19"),
            Compiler::Gcc => Command::new(toolchain::configured_gcc().0),
        };
        match self {
            Compiler::Kiln22 => c.arg("-fclang-compat=22"),
            Compiler::Kiln19 => c.arg("-fclang-compat=19"),
            _ => &mut c,
        };
        c
    }

    /// Whether it can be a partner here; says so when not.
    fn installed(self) -> bool {
        const TEST: &str = "mixed_grid";
        match self {
            // The list is for one release of GCC, the one the suite requires.
            Compiler::Gcc => toolchain::gcc16(TEST).is_some(),
            Compiler::Kiln22 | Compiler::Kiln19 => true,
            Compiler::Clang22 | Compiler::Clang19 => {
                let runs = self
                    .command()
                    .arg("--version")
                    .stdout(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !runs {
                    let why = format!("{} does not run", self.name());
                    toolchain::missing(toolchain::REQUIRE_LLVM, TEST, &why);
                }
                runs
            }
        }
    }
}

/// An index into each table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    kind: usize,
    when: usize,
    place: usize,
    opt: usize,
    shape: usize,
    partner: usize,
    role: usize,
}

impl Cell {
    fn all() -> Vec<Cell> {
        let mut cells = Vec::new();
        for kind in 0..KINDS.len() {
            for when in 0..WHENS.len() {
                for place in 0..PLACES.len() {
                    for opt in 0..OPTS.len() {
                        for shape in 0..SHAPES.len() {
                            for partner in 0..PARTNERS.len() {
                                cells.extend(
                                    (0..ROLES.len())
                                        .map(|role| Cell {
                                            kind,
                                            when,
                                            place,
                                            opt,
                                            shape,
                                            partner,
                                            role,
                                        })
                                        .filter(|c| c.has_value()),
                                );
                            }
                        }
                    }
                }
            }
        }
        cells
    }

    fn has_value(self) -> bool {
        SHAPES[self.shape].name != UNEXTENDED_19
            || PARTNERS[self.partner].1 != Compiler::Clang19
            || ROLES[self.role].0 == BOTH
    }

    fn id(self) -> String {
        [
            KINDS[self.kind].0,
            SHAPES[self.shape].name,
            WHENS[self.when].name,
            PLACES[self.place].0,
            OPTS[self.opt],
            PARTNERS[self.partner].0,
            ROLES[self.role].0,
        ]
        .join("/")
    }

    /// The cells with the same group are shapes of one pair of sources.
    fn group(self) -> (usize, usize, usize, usize) {
        (self.kind, self.when, self.place, self.opt)
    }

    /// `w0`, and kiln in both roles: never wrong.
    fn is_control(self) -> bool {
        self.when == 0 || ROLES[self.role].0 == BOTH
    }

    /// Whether the short run has the cell although no list names it.
    fn in_slice(self) -> bool {
        // FNV-1a: the choice depends on the name alone.
        let hash = self.id().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        (self.when == 0 && self.opt == 0) || (hash >> 32) % 8 == 0
    }
}

const RIGHT: &str = "5 5 5";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Right,
    /// The partner rejects a source.
    Skipped,
    /// What the program prints or how it ends, and the class.
    Wrong(String, &'static str),
}

/// The source of the executable or of the library, for some shapes.
fn source(cell: Cell, shapes: &BTreeSet<usize>, library: bool) -> String {
    let (_, definition, name) = KINDS[cell.kind];
    let when = &WHENS[cell.when];
    let (_, open, close) = PLACES[cell.place];
    let mut text = String::from("#include <initializer_list>\n");
    let mut calls = String::new();
    for &s in shapes {
        let shape = &SHAPES[s];
        let own = if library {
            "static int early$ = @R;\nint library$() { return @R; }\n\
             int library_early$() { return early$; }\n"
        } else {
            "int library$();\nint library_early$();\nint executable$() { return @R; }\n"
        };
        let part = format!(
            "{open}{}\n{}\nusing T$ = {};\n{definition}\n{}\n{own}{close}",
            when.before, shape.types, shape.ty, when.after
        );
        let part = part
            .replace("@R", shape.read)
            .replace("@M", name)
            .replace("@I", shape.init)
            .replace("@E", when.expr)
            .replace("@U", if library { "library" } else { "executable" })
            .replace('$', &format!("_{}", shape.name));
        text.push_str(&part);
        let n = shape.name;
        let within = if open.is_empty() { String::new() } else { format!("N_{n}::") };
        writeln!(
            calls,
            "  {{ int x = {within}executable_{n}(), l = {within}library_{n}(), \
             e = {within}library_early_{n}(); printf(\"{n} %d %d %d\\n\", x, l, e); }}"
        )
        .unwrap();
    }
    if !library {
        write!(text, "extern \"C\" int printf(const char *, ...);\nint main() {{\n{calls}}}\n")
            .unwrap();
    }
    text
}

/// Runs a command to its end, or kills it: how it ended when that is not
/// success, and its standard output.
fn run(command: &mut Command, dir: &Path, limit: Duration) -> (Option<String>, String) {
    let out = dir.join("stdout");
    let mut child = command
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(File::create(&out).unwrap())
        .stderr(File::create(dir.join("stderr")).unwrap())
        .spawn()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let start = Instant::now();
    let mut pause = Duration::from_micros(200);
    let ended = loop {
        if let Some(status) = child.try_wait().unwrap() {
            #[cfg(unix)]
            let signal = std::os::unix::process::ExitStatusExt::signal(&status);
            #[cfg(not(unix))]
            let signal: Option<i32> = None;
            break match (signal, status.code()) {
                (_, Some(0)) => None,
                (Some(signal), _) => Some(format!("signal {signal}")),
                (None, code) => Some(format!("exit {}", code.unwrap_or(-1))),
            };
        }
        if start.elapsed() > limit {
            child.kill().unwrap();
            child.wait().unwrap();
            break Some("no end".to_owned());
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(5));
    };
    (ended, String::from_utf8_lossy(&std::fs::read(out).unwrap()).into_owned())
}

/// One pair of sources in a directory, and what was made of them so far.
struct Pair<'a> {
    dir: &'a Path,
    opt: &'static str,
    /// The file made by a compiler from the library's (`true`) or the
    /// executable's source, or how the compiler failed.
    made: BTreeMap<(Compiler, bool, bool), Result<String, String>>,
}

impl Pair<'_> {
    /// The object file, or the shared library (`shared`).
    fn make(&mut self, by: Compiler, library: bool, shared: bool) -> Result<String, String> {
        if let Some(made) = self.made.get(&(by, library, shared)) {
            return made.clone();
        }
        let unit = if library { "library" } else { "executable" };
        let mut c = by.command();
        let made = if shared {
            self.make(by, library, false).map(|object| {
                let file = format!("./lib{}.so", by.name());
                c.args(["-shared", &object, "-o", &file]);
                file
            })
        } else {
            let file = format!("{unit}-{}.o", by.name());
            c.args(["-std=c++20", "-w", &format!("-{}", self.opt), "-c"]);
            c.args(library.then_some("-fPIC")).args([&format!("{unit}.cpp"), "-o", &file]);
            Ok(file)
        };
        let made = made.and_then(|file| match run(&mut c, self.dir, Duration::from_mins(2)).0 {
            None => Ok(file),
            Some(ended) if ended == "exit 1" => Err("rejected".to_owned()),
            Some(ended) => Err(format!("compiler: {ended}")),
        });
        self.made.insert((by, library, shared), made.clone());
        made
    }

    /// Links and runs a program: a line for each shape, or how it failed.
    fn result(&mut self, exe: Compiler, lib: Compiler, fixed: bool) -> Result<String, String> {
        let object = self.make(exe, false, false)?;
        let library = self.make(lib, true, !fixed)?;
        let mut link = exe.command();
        // The library is found by its path, which has a slash.
        link.args([&object, &library, "-o", "program"]);
        if let Some(ended) = run(&mut link, self.dir, Duration::from_mins(2)).0 {
            return Err(format!("link: {ended}"));
        }
        let program = self.dir.join("program");
        let (ended, out) = run(&mut Command::new(program), self.dir, Duration::from_secs(20));
        ended.map_or(Ok(out), Err)
    }
}

/// Runs cells of one group with all their shapes in one pair of sources. A
/// cell that is not right is run again with fewer shapes, down to one.
fn solve(dir: &Path, cells: &[Cell], found: &mut Vec<(Cell, Outcome)>) {
    let Some(&first) = cells.first() else { return };
    let shapes: BTreeSet<usize> = cells.iter().map(|c| c.shape).collect();
    for (library, name) in [(false, "executable.cpp"), (true, "library.cpp")] {
        std::fs::write(dir.join(name), source(first, &shapes, library)).unwrap();
    }
    let mut pair = Pair { dir, opt: OPTS[first.opt], made: BTreeMap::new() };
    let mut programs: BTreeMap<(usize, usize), Vec<Cell>> = BTreeMap::new();
    for &c in cells {
        programs.entry((c.partner, c.role)).or_default().push(c);
    }
    let (mut halves, mut singles) = (Vec::new(), Vec::new());
    for ((partner, role), cells) in programs {
        let (_, partner, kiln) = PARTNERS[partner];
        let (_, kiln_exe, kiln_lib, fixed) = ROLES[role];
        let by = |is_kiln| if is_kiln { kiln } else { partner };
        let alone = shapes.len() == 1;
        if [false, true].into_iter().any(|library| pair.make(partner, library, false).is_err()) {
            if alone {
                found.extend(cells.into_iter().map(|c| (c, Outcome::Skipped)));
            } else {
                halves.extend(cells);
            }
            continue;
        }
        let printed = pair.result(by(kiln_exe), by(kiln_lib), fixed);
        let right = |out: &Result<String, String>, c: Cell| {
            let line = format!("{} {RIGHT}", SHAPES[c.shape].name);
            out.as_ref().is_ok_and(|out| out.lines().any(|l| l == line))
        };
        for c in cells {
            if right(&printed, c) {
                found.push((c, Outcome::Right));
            } else if alone {
                let class = if right(&pair.result(partner, partner, fixed), c) {
                    "kiln"
                } else {
                    "partner"
                };
                let printed = match &printed {
                    Ok(out) => out.trim().trim_start_matches(SHAPES[c.shape].name).trim(),
                    Err(ended) => ended,
                };
                found.push((c, Outcome::Wrong(printed.to_owned(), class)));
            } else if printed.is_ok() {
                singles.push(c);
            } else {
                halves.push(c);
            }
        }
    }
    let shapes: Vec<usize> =
        halves.iter().map(|c| c.shape).collect::<BTreeSet<_>>().into_iter().collect();
    let (low, high) = shapes.split_at(shapes.len() / 2);
    for half in [low, high] {
        let half: Vec<Cell> = halves.iter().copied().filter(|c| half.contains(&c.shape)).collect();
        solve(dir, &half, found);
    }
    solve_alone(dir, &singles, found);
}

/// [`solve`] for each shape by itself.
fn solve_alone(dir: &Path, cells: &[Cell], found: &mut Vec<(Cell, Outcome)>) {
    for shape in cells.iter().map(|c| c.shape).collect::<BTreeSet<_>>() {
        let one: Vec<Cell> = cells.iter().copied().filter(|c| c.shape == shape).collect();
        solve(dir, &one, found);
    }
}

/// The results of `cells`. Those of `listed` are expected to be wrong, so
/// each of their shapes is a program of its own from the start.
fn solve_all(cells: &[Cell], listed: &BTreeSet<Cell>) -> BTreeMap<Cell, Outcome> {
    let mut groups: BTreeMap<_, (Vec<Cell>, Vec<Cell>)> = BTreeMap::new();
    for &c in cells {
        let (rest, alone) = groups.entry(c.group()).or_default();
        if listed.contains(&c) { alone.push(c) } else { rest.push(c) }
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    // The long ones first, so that no worker ends with one of them.
    groups.sort_by_key(|(_, alone)| Reverse(alone.len()));
    let threads = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .or_else(|| std::thread::available_parallelism().ok().map(usize::from))
        .unwrap_or(1);
    let next = AtomicUsize::new(0);
    let found = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let dir = scratch("mixed_grid");
                while let Some((rest, alone)) = groups.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut out = Vec::new();
                    solve(&dir, rest, &mut out);
                    solve_alone(&dir, alone, &mut out);
                    found.lock().unwrap().extend(out);
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// How many cells of each [`WHENS`] and [`ROLES`] ran, and their results.
fn table(found: &BTreeMap<Cell, Outcome>) -> String {
    let mut text = String::from("when | role | run | right | kiln | partner | skipped\n");
    for (w, when) in WHENS.iter().enumerate() {
        for (r, role) in ROLES.iter().enumerate() {
            let of = || found.iter().filter(|(c, _)| (c.when, c.role) == (w, r)).map(|(_, o)| o);
            let class = |name: &str| {
                of().filter(|o| matches!(o, Outcome::Wrong(_, c) if *c == name)).count()
            };
            let skipped = of().filter(|o| **o == Outcome::Skipped).count();
            writeln!(
                text,
                "{} | {} | {} | {} | {} | {} | {skipped}",
                when.name,
                role.0,
                of().count() - skipped,
                of().filter(|o| **o == Outcome::Right).count(),
                class("kiln"),
                class("partner"),
            )
            .unwrap();
        }
    }
    text
}

/// Writes past the capture of the test harness.
fn say(text: &str) {
    let _ = std::io::stderr().write_all(text.as_bytes());
}

#[test]
fn mixed_links_agree_on_shared_variables() {
    if !cfg!(target_os = "linux") {
        toolchain::skipped("mixed_grid", "its links are written for ELF");
        return;
    }
    let mode = std::env::var("KILN_MIXED_GRID").unwrap_or_default();
    let installed: Vec<bool> = PARTNERS.iter().map(|p| p.1.installed()).collect();
    let cells = Cell::all();
    let by_name: BTreeMap<String, Cell> = cells.iter().map(|&c| (c.id(), c)).collect();

    let list = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/mixed_grid/known-{}.txt", std::env::consts::ARCH));
    let text = std::fs::read_to_string(&list).ok();
    // Cell to its line.
    let mut known: BTreeMap<Cell, String> = BTreeMap::new();
    for line in text.iter().flat_map(|t| t.lines()) {
        let cell = line.split(" | ").next().and_then(|id| by_name.get(id));
        let cell = *cell.unwrap_or_else(|| panic!("{}: no such cell: {line}", list.display()));
        assert!(!cell.is_control(), "{}: may not be listed: {line}", list.display());
        assert!(known.insert(cell, line.to_owned()).is_none(), "listed twice: {line}");
    }

    let listed: BTreeSet<Cell> = known.keys().copied().collect();
    let chosen: Vec<Cell> = cells
        .into_iter()
        .filter(|c| installed[c.partner])
        .filter(|c| match &*mode {
            "full" => true,
            "" => listed.contains(c) || c.in_slice(),
            part => c.id().contains(part),
        })
        .collect();
    let start = Instant::now();
    let found = solve_all(&chosen, &listed);
    assert_eq!(found.len(), chosen.len(), "every cell has a result");
    let lines: BTreeMap<Cell, String> = found
        .iter()
        .filter_map(|(c, o)| match o {
            Outcome::Wrong(printed, class) => {
                Some((*c, format!("{} | {printed} | {class}", c.id())))
            }
            _ => None,
        })
        .collect();

    if !matches!(&*mode, "" | "full") {
        for (&c, o) in &found {
            let one = BTreeSet::from([c.shape]);
            say(&format!(
                "==== {}: {o:?}\n---- executable.cpp\n{}---- library.cpp\n{}",
                c.id(),
                source(c, &one, false),
                source(c, &one, true)
            ));
        }
        return;
    }

    say(&format!(
        "mixed_grid: {} cells, {} wrong, {} s\n{}",
        found.len(),
        lines.len(),
        start.elapsed().as_secs(),
        table(&found)
    ));
    let bad = |cells: &mut dyn Iterator<Item = &String>| cells.cloned().collect::<Vec<_>>();
    let controls = bad(&mut lines.iter().filter(|(c, _)| c.is_control()).map(|(_, l)| l));
    assert!(controls.is_empty(), "wrong and may not be listed:\n{}", controls.join("\n"));

    if std::env::var("KILN_MIXED_GRID_BLESS").is_ok_and(|v| v == "1") {
        known.retain(|c, _| !found.contains_key(c));
        known.extend(lines);
        let mut all: Vec<String> = known.into_values().collect();
        all.sort();
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(&list, all.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        return;
    }
    if text.is_none() {
        say(&format!("mixed_grid: no {}: compared nothing\n", list.display()));
        return;
    }
    let mut differ = Vec::new();
    for c in found.keys() {
        match (known.get(c), lines.get(c)) {
            (Some(k), Some(l)) if k != l => differ.push(format!("listed:  {k}\n  is now: {l}")),
            (Some(k), None) => differ.push(format!("listed, but {:?}: {k}", found[c])),
            (None, Some(l)) => differ.push(format!("not listed: {l}")),
            _ => {}
        }
    }
    assert!(
        differ.is_empty(),
        "{} cells differ from {}; KILN_MIXED_GRID=<cell> prints a program, \
         KILN_MIXED_GRID_BLESS=1 rewrites the list:\n{}",
        differ.len(),
        list.display(),
        differ.join("\n")
    );
}
