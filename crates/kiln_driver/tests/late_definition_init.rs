//! Variables of static and thread storage whose initializer uses something
//! that is only defined after them (spec/ast.md §25.1, WP-5584): a
//! `constexpr` function, a `const` object, a friend defined by a later
//! instantiation. Whether such a variable is constant-initialized is
//! decided where it is declared, not with the later definitions visible,
//! and once per variable where the instantiations of a template share one
//! initializer. The same holds for whether its destruction is constant.
//!
//! `late_definition_init/*.cpp` are the programs and
//! `late_definition_init/table.txt` the answers, one line per program:
//!
//! ```text
//! name | exit code | static data | static-init words
//! ```
//!
//! A name with `@22` or `@19` is the program's row at that compatibility level
//! only. The exit code and the static data (each variable's initial value, the
//! number of dynamic initializer functions and of guard variables) are
//! those of clang 19 and 22, which agree on every program here. A line
//! `name ! static data ! why`, or `name ! exit code ! static data ! why`,
//! lists a program whose static data, or both, kiln gives differently. The
//! `late_const_*` and `i3_nested_*` rows of that kind are WP-5804: clang
//! keeps the failure of an evaluation that a use asked for before the
//! constant was defined. The words are the recorded facts
//! (`-fkiln-static-init-facts`) in the order of the dump; `constant-late` is
//! a `constant` with the mark `static-init-late`.
//!
//! The rows under `# The limit` hold today's answer for a variable that is
//! instantiated at the end of the unit: its verdict is taken there, where
//! another point of instantiation gives another one (spec/ast.md §25.1).
//!
//! The `btw_*` rows are two instantiations that share a non-dependent
//! initializer, with something it needs defined between them, in both
//! orders: each has its own answer. One answer for both would be wrong
//! (WP-5712). In the `cdef_*` rows it is the definition of a constant of a
//! template that comes between them, in the `bound_*` rows the bound of an
//! array.
//!
//! The `trivial_object_*` rows pin the objects whose initializer is a
//! trivial default constructor: the answers are those an evaluation gives,
//! though none is made at the declaration.
//!
//! The `depth_limit*` rows are evaluations that reach the depth limit at the
//! declaration. That leaves no verdict, and the evaluation at the end of the
//! unit decides. The two `depth_limit*_late` rows are a known gap (WP-5891):
//! something defined in between changes that answer. `depth_limit_late`
//! exits with 1 where 6 is right.
//!
//! The `member_default_*` rows call a function in a default member
//! initializer. kiln does not see that call as a side effect (WP-5909), so
//! it drops the unused variables, whose recorded word `dynamic` is right,
//! and records `early-static` for the others where `dynamic` is right. The
//! two `*_extern` programs, whose variable is always emitted, are right.
//!
//! The `waiting_*` rows are objects of each kind of type that wait for the end
//! of the unit, the `effect_*` rows what counts as a side effect, which keeps
//! a variable from waiting, the `override_*` rows virtual members of class
//! template specializations, the `array_later_*` rows reads of an array
//! whose bound comes later (`array_never_*`: never), and the `mark_by_*` rows the ways to reach a
//! function without naming it in an expression.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const TRIPLE: &str = "--target=x86_64-unknown-linux-gnu";
const FACTS: &str = "-fkiln-static-init-facts";

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

struct Row {
    /// The program, with `@22` or `@19` for a row of that level only.
    name: String,
    exit: i32,
    data: String,
    words: String,
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/late_definition_init")
}

fn rows() -> Vec<Row> {
    let table = std::fs::read_to_string(dir().join("table.txt")).unwrap();
    let mut rows = Vec::new();
    let mut deviations = BTreeMap::new();
    for l in table.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match l.split(" ! ").collect::<Vec<_>>()[..] {
            [name, data, _why] => {
                deviations.insert(name.to_owned(), (None, data.to_owned()));
                continue;
            }
            [name, exit, data, _why] => {
                let exit = Some(exit.parse().unwrap());
                deviations.insert(name.to_owned(), (exit, data.to_owned()));
                continue;
            }
            _ => {}
        }
        let [name, exit, data, words] = l.split(" | ").collect::<Vec<_>>()[..] else {
            panic!("table.txt: {l}")
        };
        rows.push(Row {
            name: name.to_owned(),
            exit: exit.parse().unwrap(),
            data: data.to_owned(),
            words: words.to_owned(),
        });
    }
    for r in &mut rows {
        if let Some((exit, data)) = deviations.remove(&r.name) {
            let exit = exit.unwrap_or(r.exit);
            assert!((r.exit, &r.data) != (exit, &data), "{}: a deviation that is none", r.name);
            (r.exit, r.data) = (exit, data);
        }
    }
    assert!(deviations.is_empty(), "deviations without a program: {deviations:?}");
    rows
}

/// Runs `f` on every row, in parallel, and reports what each returned.
fn each(f: impl Fn(&Row) -> Vec<String> + Sync) {
    let rows = rows();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut bad: Vec<String> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while let Some(r) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
                        out.extend(f(r).into_iter().map(|e| format!("{}: {e}", r.name)));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    bad.sort();
    assert!(bad.is_empty(), "{} wrong answers:\n{}", bad.len(), bad.join("\n"));
}

impl Row {
    fn program(&self) -> &str {
        self.name.split('@').next().unwrap()
    }

    /// Whether the row holds at `level`.
    fn at(&self, level: &str) -> bool {
        self.name.split_once('@').is_none_or(|(_, l)| level.ends_with(l))
    }
}

fn source(r: &Row) -> String {
    dir().join(format!("{}.cpp", r.program())).to_str().unwrap().to_owned()
}

fn kiln(args: &[&str]) -> Command {
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.args(["-std=c++20", "-w"]).args(args);
    c
}

fn output(args: &[&str]) -> String {
    let o = kiln(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

/// The static data of `ir`: each variable's initial value, sorted, then the
/// numbers of dynamic initializer functions and of guard variables.
fn data(ir: &str) -> String {
    let mut out = Vec::new();
    let (mut dynamic, mut guards) = (0, 0);
    for l in ir.lines() {
        if l.starts_with("define") && l.contains("@__cxx_global_var_init") {
            dynamic += 1;
        }
        let Some((name, rest)) = l.strip_prefix('@').and_then(|l| l.split_once(" = ")) else {
            continue;
        };
        if name.starts_with("_ZGV") {
            guards += 1;
        }
        if [".str", "_ZT", "_ZGV", "__", "llvm."].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let end = [", align", ", comdat", ", section"].iter().filter_map(|c| rest.find(c)).min();
        let rest = &rest[..end.unwrap_or(rest.len())];
        let start = ["global ", "constant "].iter().filter_map(|k| rest.find(k)).min();
        out.push(format!("{name}={}", &rest[start.unwrap_or(rest.len())..]));
    }
    out.sort();
    out.push(format!("init {dynamic}"));
    out.push(format!("guard {guards}"));
    out.join("; ")
}

#[test]
fn every_program_has_a_row() {
    let mut files: Vec<_> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    files.sort();
    let rows = rows();
    for level in LEVELS {
        let at = rows.iter().filter(|r| r.at(level));
        let mut names: Vec<_> = at.map(|r| r.program().to_owned()).collect();
        names.sort();
        assert_eq!(names, files, "{level}");
    }
}

/// The emitted static data is clang's, at both compatibility levels, with
/// the facts recorded or not.
#[test]
fn static_data() {
    each(|r| {
        let mut bad = Vec::new();
        for level in LEVELS.into_iter().filter(|l| r.at(l)) {
            for facts in [None, Some(FACTS)] {
                let mut a = vec![TRIPLE, level, "-S", "-emit-llvm", "-o", "-"];
                a.extend(facts);
                let src = source(r);
                a.push(&src);
                let got = data(&output(&a));
                if got != r.data {
                    bad.push(format!("{level} {facts:?}\n  want {}\n  got  {got}", r.data));
                }
            }
        }
        bad
    });
}

/// The programs run to clang's exit code, optimized or not.
#[test]
fn exit_codes() {
    let dir = scratch::scratch("late_definition_init");
    each(|r| {
        let mut bad = Vec::new();
        for (i, a) in [
            ["-fclang-compat=22", "-O0"].as_slice(),
            &["-fclang-compat=22", "-O2"],
            &["-fclang-compat=22", "-O2", FACTS],
            &["-fclang-compat=19", "-O0", FACTS],
            &["-fclang-compat=19", "-O2"],
        ]
        .into_iter()
        .enumerate()
        .filter(|(_, a)| r.at(a[0]))
        {
            let exe = dir.join(format!("{}.{i}", r.name));
            let src = source(r);
            let mut args = a.to_vec();
            args.extend([src.as_str(), "-o", exe.to_str().unwrap()]);
            output(&args);
            let got = Command::new(&exe).status().unwrap().code();
            if got != Some(r.exit) {
                bad.push(format!("{a:?}: exit {got:?}, want {}", r.exit));
            }
            std::fs::remove_file(&exe).unwrap();
        }
        bad
    });
}

/// The check for a warning on `m + 1` evaluates `m` where that is not
/// constant yet, and the failure is kept, as in clang: `k` starts as 0.
/// With `-w`, as in the table, kiln does not check and `k` is 6 at once
/// (WP-5804): `-w` must not change a program, today it does.
#[test]
fn asked_by_a_warning() {
    let src = dir().join("late_const_asked_later.cpp");
    let src = src.to_str().unwrap();
    let tmp = scratch::scratch("late_definition_init_warning");
    let exe = tmp.join("a.exe");
    for level in LEVELS {
        for facts in [None, Some(FACTS)] {
            let run = |args: &[&str]| {
                let mut c =
                    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
                let o = c.args(["-std=c++20", level, src]).args(facts).args(args).output();
                let o = o.unwrap();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                String::from_utf8(o.stdout).unwrap()
            };
            let ir = data(&run(&[TRIPLE, "-S", "-emit-llvm", "-o", "-"]));
            assert!(ir.contains("; k=global i32 0;"), "{level} {facts:?}: {ir}");
            run(&["-O0", "-o", exe.to_str().unwrap()]);
            let got = Command::new(&exe).status().unwrap().code();
            assert_eq!(got, Some(0), "{level} {facts:?}");
        }
    }
    // Nor does kiln check in a system header: 6 without any flag.
    let text = std::fs::read_to_string(src).unwrap();
    let (header, rest) = text.split_once("extern const int v = 4;\n").unwrap();
    let system = exe.with_file_name("system.cpp");
    std::fs::write(
        &system,
        format!("# 1 \"sys.h\" 1 3\n{header}# 1 \"a.cpp\" 2\nextern const int v = 4;\n{rest}"),
    )
    .unwrap();
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    let o = c.args(["-std=c++20", TRIPLE, "-S", "-emit-llvm", "-o", "-"]).arg(&system).output();
    let ir = data(&String::from_utf8(o.unwrap().stdout).unwrap());
    assert!(ir.contains("; k=global i32 6;"), "{ir}");

    // `constinit` rejects `k` for the same reason; accepted with `-w`.
    let checked = exe.with_file_name("constinit.cpp");
    std::fs::write(&checked, text.replace("int k = ", "constinit int k = ")).unwrap();
    let checked = checked.to_str().unwrap();
    for level in LEVELS {
        output(&[level, "-fsyntax-only", checked]);
        let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
        let o = c.args(["-std=c++20", level, "-fsyntax-only", checked]).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success(), "{level}: accepted");
        assert!(err.contains("variable does not have a constant initializer"), "{level}: {err}");
    }
}

/// The recorded words, at both compatibility levels.
#[test]
fn recorded_words() {
    each(|r| {
        let mut bad = Vec::new();
        for level in LEVELS.into_iter().filter(|l| r.at(l)) {
            let src = source(r);
            let dump = output(&[TRIPLE, level, "-fsyntax-only", FACTS, "-fdump-ast", &src]);
            let word = |l: &str, key: &str| {
                l.split_once(key).map(|(_, x)| x.split(' ').next().unwrap().to_owned())
            };
            let got: Vec<_> = dump
                .lines()
                .filter_map(|l| {
                    let init = word(l, " static-init=")?;
                    let destroy = word(l, " static-destroy=").unwrap_or_else(|| "-".to_owned());
                    let name = if l.contains("DecompositionDecl ") {
                        "[]"
                    } else {
                        l.split(" '").next()?.rsplit(' ').next()?
                    };
                    let late = if l.contains(" static-init-late") { "-late" } else { "" };
                    Some(format!("{name} {init}{late}/{destroy}"))
                })
                .collect();
            let got = got.join(", ");
            if got != r.words {
                bad.push(format!("{level}\n  want {}\n  got  {got}", r.words));
            }
        }
        bad
    });
}

/// The variables of `args`' dump whose *constant* has the mark
/// `static-init-late`, and those whose *constant* has none.
fn marks(args: &[&str]) -> [Vec<String>; 2] {
    let mut a = vec![TRIPLE, "-fsyntax-only", FACTS, "-fdump-ast=all-files"];
    a.extend(args);
    let dump = if args.contains(&"-v") {
        let o = kiln(&a).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.success() && err.contains("snapshot matches; restoring it"),
            "{a:?}: {err}"
        );
        String::from_utf8(o.stdout).unwrap()
    } else {
        output(&a)
    };
    let mut out = [vec![], vec![]];
    for l in dump.lines().filter(|l| l.contains(" static-init=constant")) {
        let name = l.split(" '").next().unwrap().rsplit(' ').next().unwrap();
        out[usize::from(!l.contains(" static-init-late"))].push(name.to_owned());
    }
    for v in &mut out {
        v.sort();
        v.dedup();
    }
    out
}

/// Code generation reads a reference that is not constant only because of what
/// clang notes through the value of the fold, as clang does. A constant
/// expression does not read it, but may name it (P2280R4), before and after
/// such a fold.
#[test]
fn reads_of_a_noted_reference() {
    let dir = scratch::scratch("late_definition_init_reference");
    let src = dir.join("a.cpp").to_str().unwrap().to_owned();
    let text = "constexpr int a[2] = {3, 4};\nconst int &r = a[1.0 / 0.0 > 0];\n\
                static_assert((&r, true));\nint f() { return r; }\n\
                static_assert(__builtin_constant_p(r) < 2 && (&r, true));\n\
                int g() { static const int *p = &r; return *p; }\n";
    for level in LEVELS {
        std::fs::write(&src, text).unwrap();
        for facts in [&[][..], &[FACTS]] {
            let mut args = vec![TRIPLE, level, "-S", "-emit-llvm", "-o", "-", &src];
            args.extend(facts);
            let ir = output(&args);
            assert_eq!(ir.lines().filter(|l| *l == "  ret i32 4").count(), 1, "{level}\n{ir}");
            assert!(!ir.contains("__cxa_guard_acquire"), "{level}\n{ir}");
        }
        std::fs::write(&src, format!("{text}static_assert(r == 4);\n")).unwrap();
        let o = kiln(&[level, "-fsyntax-only", &src]).output().unwrap();
        assert!(!o.status.success(), "{level}: accepted");
    }
}

/// A constant expression does not divide by zero, whatever a
/// `__builtin_constant_p` beside the division answers.
#[test]
fn noted_values_in_constant_expressions() {
    let dir = scratch::scratch("late_definition_init_noted");
    let src = dir.join("a.cpp").to_str().unwrap().to_owned();
    for text in [
        "constexpr int c = __builtin_constant_p(1.0 / 0.0) + (1.0 / 0.0 > 1 ? 3 : 4);\n",
        "constexpr int f(double x) {\n  int r = __builtin_constant_p(x / 0.0);\n  \
         double y = x / 0.0;\n  return r + (y > 1);\n}\nconstexpr int d = f(1);\n",
    ] {
        std::fs::write(&src, text).unwrap();
        for level in LEVELS {
            let o = kiln(&[level, "-fsyntax-only", &src]).output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(err.contains("must be initialized by a constant expression"), "{text}{err}");
        }
    }
}

/// The two members of `shared_init_two_members` share an initializer. A read
/// of the first through an object, which is not constant-initialized, loads
/// it as in clang; the second reads as its value.
#[test]
fn reads_through_an_object() {
    let src = dir().join("shared_init_two_members.cpp").to_str().unwrap().to_owned();
    for level in LEVELS {
        for facts in [&[][..], &[FACTS]] {
            let mut args = vec![TRIPLE, level, "-S", "-emit-llvm", "-o", "-", &src];
            args.extend(facts);
            let ir = output(&args);
            let body = |name: &str| {
                let start = ir.find(&format!("@{name}(")).unwrap();
                ir[start..].split("\n}").next().unwrap().to_owned()
            };
            let (first, second) = (body("_Z1uv"), body("_Z1wv"));
            assert!(first.contains("load i32, ptr @_ZN1XIiE1mE"), "{level}\n{first}");
            assert!(second.contains("ret i32 10"), "{level}\n{second}");
        }
    }
}

/// Links kiln's object of `a` with clang's of `b`, at each level, in both
/// orders, and runs the program, which exits with `want`.
fn linked(name: &str, a: &str, b: &str, want: i32) {
    let dir = scratch::scratch(name);
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (a_src, b_src, x) = (file("a.cpp"), file("b.cpp"), file("x"));
    std::fs::write(&a_src, a).unwrap();
    std::fs::write(&b_src, b).unwrap();
    for (level, clang) in LEVELS.into_iter().zip(["clang++-22", "clang++-19"]) {
        if Command::new(clang).arg("--version").output().is_err() {
            eprintln!("skipping: {clang} not found");
            continue;
        }
        let (ours, theirs) = (file("a.o"), file("b.o"));
        output(&[level, "-O1", "-c", &a_src, "-o", &ours]);
        let ok = |args: &[&str]| {
            assert!(Command::new(clang).args(args).status().unwrap().success(), "{clang} {args:?}");
        };
        ok(&["-std=c++20", "-w", "-O1", "-c", &b_src, "-o", &theirs]);
        for order in [[&ours, &theirs], [&theirs, &ours]] {
            ok(&[order[0], order[1], "-o", &x]);
            let got = Command::new(&x).status().unwrap().code();
            assert_eq!(got, Some(want), "{level} {order:?}");
        }
    }
}

/// The clang of each level inlines `g` and reads the constant `p` without a
/// guard; either object file can give the program its `p`, so kiln's holds
/// the constant too.
#[test]
fn linked_with_an_object_of_clang() {
    let class = "constexpr int f();\nstruct P { int n; };\n\
                 inline P *g() { static P p = P{f()}; return &p; }\n\
                 constexpr int f() { return 10; }\n";
    linked(
        "late_definition_init_link",
        &format!("{class}int side() {{ return 0; }}\nP *(*keep)() = g;\n"),
        &format!("{class}int side();\nint main() {{ return g()->n + side(); }}\n"),
        10,
    );
}

/// The same for objects of other types that wait for the end of the unit:
/// arrays of class objects, complex, atomic and vector scalars. Each way
/// round: kiln's object only uses them, or has the `main` that reads them.
#[test]
fn waiting_objects_linked_with_an_object_of_clang() {
    let header = "constexpr int f();\n\
                  struct F { int d; constexpr F() : d(f()) {} };\n\
                  typedef int V __attribute__((vector_size(16)));\n\
                  inline F *g() { static F a[2]; return a; }\n\
                  inline _Complex double *gz() { static _Complex double a = f(); return &a; }\n\
                  inline int *ga() { static _Atomic int a = f(); return (int *)&a; }\n\
                  inline V *gv() { static V a = {1, f()}; return &a; }\n\
                  constexpr int f() { return 10; }\n\
                  #define SUM (g()[1].d + (int)__real__ *gz() + *ga() + (*gv())[1])\n";
    let uses = format!("{header}int use() {{ return SUM; }}\n");
    let main = format!("{header}int use();\nint main() {{ return SUM + use(); }}\n");
    linked("late_definition_init_link_uses", &uses, &main, 80);
    linked("late_definition_init_link_main", &main, &uses, 80);
}

/// An initializer the walk gives up on has the mark: one with a reflection,
/// whose queries it does not follow, and one with too many nodes.
#[test]
fn mark_in_doubt() {
    let dir = scratch::scratch("late_definition_init_doubt");
    let src = dir.join("a.cpp").to_str().unwrap().to_owned();
    let get = |text: &str, flags: &[&str]| {
        std::fs::write(&src, text).unwrap();
        let mut a = flags.to_vec();
        a.push(&src);
        marks(&a)
    };
    let text = "template <class T> int v = sizeof(T) + (^^T == ^^int);\n\
                template <class T> int w = sizeof(T);\n\
                int g() { return v<int> + w<int>; }\n";
    assert_eq!(get(text, &["-std=c++26", "-freflection"]), [vec!["v"], vec!["w"]]);
    for (n, want) in [(1000, [vec![], vec!["big", "v"]]), (200_000, [vec!["v"], vec!["big"]])] {
        let text = format!(
            "constexpr char big[] = {{{}}};\ntemplate <class T> int v = big[sizeof(T)];\n\
             int g() {{ return v<int>; }}\n",
            vec!["1"; n].join(",")
        );
        assert_eq!(get(&text, &[]), want, "{n} elements");
    }
}

/// A use in a precompiled header is the first need of what the unit
/// instantiates at its end, a vtable's too; what the header defines before
/// it is not late.
#[test]
fn mark_with_precompiled_header() {
    let dir = scratch::scratch("late_definition_init_mark_pch");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (header, pch, main) = (file("a.h"), file("a.pch"), file("a.cpp"));
    std::fs::write(
        &header,
        "constexpr int late(int);\n\
         constexpr int early(int x) { return x; }\n\
         template <class T> int v = late(T());\n\
         template <class T> int w = early(T());\n\
         template <class T> int through = late(T());\n\
         extern const int defined_after;\n\
         template <class T> int reads = defined_after + early(T());\n\
         template <class T> int function() { return through<T>; }\n\
         struct S { int n = 1; };\n\
         template <class T> int implicit = T().n;\n\
         template <class T> struct V { virtual int g() { return m; } static int m; };\n\
         template <class T> int V<T>::m = late(T());\n\
         V<int> object;\n\
         inline int g() { return v<int> + w<int> + reads<int> + function<int>(); }\n\
         constexpr int between(int);\n\
         template <class T> int first_in_unit = between(T());\n\
         constexpr int between(int x) { return x; }\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "template <class T> int own = early(T());\n\
         constexpr int late(int) { return 5; }\n\
         const int defined_after = 5;\n\
         template <class T> int after = late(T());\n\
         int h() { return g() + v<int> + w<int> + w<long> + own<int> + after<int> + through<int> + implicit<S> \
         + first_in_unit<int>; }\n",
    )
    .unwrap();
    output(&[TRIPLE, "-x", "c++-header", &header, "-o", &pch]);
    let want = [
        vec!["m", "reads", "through", "v"],
        vec!["after", "defined_after", "first_in_unit", "implicit", "object", "own", "w"],
    ];
    assert_eq!(marks(&["-include", &header, &main]), want);
    assert_eq!(marks(&["-include-pch", &pch, &main]), want);
}

/// Precompiles `header` with the facts on; the snapshot must be written.
fn precompile_with_facts(level: &str, header: &str, pch: &str) {
    let o = kiln(&[TRIPLE, level, FACTS, "-v", "-x", "c++-header", header, "-o", pch]).output();
    let o = o.unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("': snapshot written"), "{level}: {err}");
}

/// The option does not keep a header from its snapshot, whatever the header
/// needs an instantiation of. The unit that goes on from it marks what the
/// unit marks with the header as text, and more.
#[test]
fn snapshot_with_the_facts() {
    let dir = scratch::scratch("late_definition_init_facts_snapshot");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (header, pch, main) = (file("h.h"), file("h.pch"), file("a.cpp"));
    std::fs::write(
        &header,
        "constexpr int late(int);\n\
         template <class T> struct V { virtual int f() { return 1; } };\n\
         inline V<int> v;\n\
         inline int use() { V<long> q; return q.f(); }\n\
         template <class T> int needed = late(T());\n\
         template <class T> int open = sizeof(T);\n\
         struct S { static constexpr int *use = &open<S>; int x[2]; };\n\
         struct Q {\n\
           template <class T> static inline int inside = sizeof(T);\n\
           static constexpr int *use = &inside<Q>; int x[2];\n\
         };\n\
         constexpr int between();\n\
         template <class T> int more = between();\n\
         constexpr int between() { return 1; }\n\
         inline int g() { return needed<int> + more<int>; }\n",
    )
    .unwrap();
    std::fs::write(&main, "constexpr int late(int) { return 5; }\nint main() { return g(); }\n")
        .unwrap();
    for level in LEVELS {
        precompile_with_facts(level, &header, &pch);
        // `open` and `inside` are needed while their class is incomplete,
        // `more` only after `between` is defined: no such place is in the
        // snapshot.
        let [text, _] = marks(&[level, "-include", &header, &main]);
        assert_eq!(text, ["inside", "needed", "open"], "{level}");
        let [snapshot, _] = marks(&[level, "-include-pch", &pch, &main]);
        assert_eq!(snapshot, ["inside", "more", "needed", "open"], "{level}");
    }
}

/// A snapshot does not hold where the header needed a variable first. What
/// goes on from it marks every variable that the unit marks with the header
/// as text, wherever it is split; it marks more, never less.
#[test]
fn precompiled_prefix_keeps_the_marks() {
    let dir = scratch::scratch("late_definition_init_mark_splits");
    let mut splits = 0;
    let programs = std::fs::read_dir(self::dir()).unwrap().map(|f| f.unwrap().path());
    let mut programs: Vec<PathBuf> = programs
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("mark_"))
        .collect();
    programs.sort();
    for p in programs {
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
        let (header, pch, main) = (file("h.h"), file("h.pch"), file("a.cpp"));
        for n in 1..lines.len() {
            let head = lines[..n].concat();
            if head.matches('{').count() != head.matches('}').count() {
                continue;
            }
            std::fs::write(&header, head).unwrap();
            std::fs::write(&main, lines[n..].concat()).unwrap();
            let unit = kiln(&[TRIPLE, "-fsyntax-only", "-x", "c++-header", &header]).output();
            if !unit.unwrap().status.success() {
                continue;
            }
            precompile_with_facts(LEVELS[0], &header, &pch);
            let [text, _] = marks(&[LEVELS[0], "-include", &header, &main]);
            let [snapshot, _] = marks(&[LEVELS[0], "-v", "-include-pch", &pch, &main]);
            let missing: Vec<&String> = text.iter().filter(|v| !snapshot.contains(v)).collect();
            assert!(missing.is_empty(), "{}, {n} lines precompiled: {missing:?}", p.display());
            splits += 1;
        }
    }
    assert!(splits > 100, "{splits}");
}

/// `X<int>::m` is decided where it is used first: the unit's constant is
/// then none, for the array bound as for the start-up (the row
/// `first_use_static_member`). g++ rejects the program too, clang takes the
/// value of the end of the unit (docs/status/deviations.md).
#[test]
fn first_use_settles_a_static_member() {
    let dir = scratch::scratch("late_definition_init_first_use");
    let src = dir.join("a.cpp").to_str().unwrap().to_owned();
    let text = std::fs::read_to_string(self::dir().join("first_use_static_member.cpp")).unwrap();
    let (text, _) = text.split_once("int main").unwrap();
    std::fs::write(&src, format!("{text}int arr[X<int>::m];\n")).unwrap();
    for level in LEVELS {
        let o = kiln(&[level, "-fsyntax-only", &src]).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success(), "{level}: accepted");
        assert!(err.contains("variable length array declaration not allowed"), "{level}: {err}");
    }
}

/// A program split after any of its declarations into a precompiled header and
/// the rest compiles as it does with the header included as text: what was
/// decided at a declaration of the prefix is kept in the snapshot.
#[test]
fn precompiled_prefix() {
    let dir = scratch::scratch("late_definition_init_pch");
    each(|r| {
        let mut bad = Vec::new();
        // One pass per program.
        if !r.at(LEVELS[0]) {
            return bad;
        }
        let text = std::fs::read_to_string(source(r)).unwrap();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let file = |ext: &str| dir.join(format!("{}.{ext}", r.name)).to_str().unwrap().to_owned();
        let (header, pch, main) = (file("h"), file("pch"), file("cpp"));
        for n in 1..lines.len() {
            // Between declarations only.
            let head = lines[..n].concat();
            if head.matches('{').count() != head.matches('}').count() {
                continue;
            }
            std::fs::write(&header, head).unwrap();
            std::fs::write(&main, lines[n..].concat()).unwrap();
            // No unit of its own: what is instantiated at its end needs a
            // class or a function that only the rest defines.
            let unit = kiln(&[TRIPLE, "-fsyntax-only", "-x", "c++", &header]).output().unwrap();
            if !unit.status.success() {
                continue;
            }
            output(&[TRIPLE, "-x", "c++-header", &header, "-o", &pch]);
            let ir = |how: &str, prefix: &str| {
                output(&[TRIPLE, how, prefix, "-S", "-emit-llvm", "-o", "-", &main])
            };
            let (as_text, as_pch) = (ir("-include", &header), ir("-include-pch", &pch));
            if as_text != as_pch {
                bad.push(format!(
                    "{n} lines precompiled\n  text {}\n  pch  {}",
                    data(&as_text),
                    data(&as_pch)
                ));
            }
        }
        bad
    });
}

/// The IR of `text` as module unit `name`, and what variable `v` starts as.
fn module_value(src: &Path, text: &str, flags: &[&str]) -> (String, String) {
    std::fs::write(src, text).unwrap();
    let mut args = vec![TRIPLE, "-S", "-emit-llvm", "-o", "-"];
    args.extend(flags);
    args.push(src.to_str().unwrap());
    let got = data(&output(&args));
    let v = got
        .split("; ")
        .find(|v| v.starts_with("v=") || v.contains("1v"))
        .unwrap_or_else(|| panic!("no `v`: {got}"));
    (got.clone(), v.rsplit(' ').next().unwrap().to_owned())
}

/// In a unit of a named module clang emits the variables that must be
/// emitted at the end of the unit, where the later definition is seen (55).
/// One emitted only for its initializer's side effects (internal or inline
/// linkage) and a static local are dynamic (0) at level 22; an interface
/// unit has none at level 19. A static local in an `export` block waits for
/// the end of the block.
#[test]
fn module_units() {
    let dir = scratch::scratch("late_definition_init_module");
    let late = "constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }";
    for (name, form, use_, at_22) in [
        ("ext-const", "extern const int v; const int v=f(0);", "&v", 55),
        ("ext", "int v=f(0);", "&v", 55),
        ("internal-const", "static const int v=f(0);", "&v", 0),
        ("internal", "static int v=f(0);", "&v", 0),
        ("inline-const", "inline const int v=f(0);", "&v", 0),
        ("inline", "inline int v=f(0);", "&v", 0),
        ("tls", "thread_local int v=f(0);", "&v", 55),
        ("static-tls", "static thread_local int v=f(0);", "&v", 0),
        ("member-const", "struct S{ static const int v; }; const int S::v=f(0);", "&S::v", 55),
        ("member", "struct S{ static int v; }; int S::v=f(0);", "&S::v", 55),
        ("member-inline", "struct S{ static inline int v=f(0); };", "&S::v", 0),
        ("local-const", "const int*g(){ static const int v=f(0); return &v; }", "g()", 0),
        ("local", "int*g(){ static int v=f(0); return &v; }", "g()", 0),
        ("local-inline", "inline int*g(){ static int v=f(0); return &v; }", "g()", 55),
    ] {
        // Not `*&v`: clang evaluates `v` for such a read and keeps the
        // failure (spec/ast.md §25.1, the known differences).
        let decl = format!("constexpr int f(int); {form}");
        let use_ = format!("int use(){{ const int*p={use_}; return *p; }}");
        for (unit, text) in [
            ("purview", format!("export module A;\n{decl}\n{use_}\n{late}\n")),
            (
                "global",
                format!(
                    "module;\n# 1 \"h.h\" 1\n{decl}\n{late}\n# 4 \"m.cppm\" 2\nexport module A;\n\
                     export {use_}\n"
                ),
            ),
        ] {
            let src = dir.join(format!("{name}-{unit}.cppm"));
            for (level, want) in [("-fclang-compat=22", at_22), ("-fclang-compat=19", 55)] {
                let (all, got) = module_value(&src, &text, &[level]);
                assert_eq!(got, want.to_string(), "{name} {unit} {level}: {all}");
            }
        }
    }
    let local = "int*g(){ static int v=f(0); return &v; }";
    for (name, text, at_22) in [
        ("export", format!("constexpr int f(int);\nexport {local}\n{late}\n"), 0),
        ("block", format!("export {{ constexpr int f(int);\n{local} }}\n{late}\n"), 0),
        ("block-late", format!("export {{ constexpr int f(int);\n{local}\n{late} }}\n"), 55),
    ] {
        let src = dir.join(format!("{name}.cppm"));
        for (level, want) in [("-fclang-compat=22", at_22), ("-fclang-compat=19", 55)] {
            let (all, got) = module_value(&src, &format!("export module A;\n{text}"), &[level]);
            assert_eq!(got, want.to_string(), "{name} {level}: {all}");
        }
    }
}

/// An importer emits an inline variable of the module with clang's value,
/// from the module's declaration image and from its text: the failed
/// evaluation of the module unit is not carried, and the importer folds the
/// initializer at the end of its unit.
#[test]
fn imported_inline_variable() {
    let dir = scratch::scratch("late_definition_init_import");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (interface, pcm, main) = (file("M.cppm"), file("M.pcm"), file("main.cpp"));
    for ty in ["int", "const int"] {
        std::fs::write(
            &interface,
            format!(
                "export module M;\nconstexpr int f();\nexport inline {ty} v = f();\n\
                 constexpr int f() {{ return __builtin_is_constant_evaluated() ? 30 : 55; }}\n"
            ),
        )
        .unwrap();
        let import = format!("-fmodule-file=M={pcm}");
        for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            output(&[TRIPLE, image, "-x", "c++-module", "--precompile", &interface, "-o", &pcm]);
            let text = "import M;\nint main() { const int *p = &v; return *p; }\n";
            let (all, got) = module_value(Path::new(&main), text, &[image, &import]);
            assert_eq!(got, "55", "{ty} {image}: {all}");
        }
    }
}

/// A module file whose declaration image has version 238, the last one before
/// variables got their verdict at the declaration: such an image can hold 30
/// for `v`, so an importer refuses it and replays the source the file holds.
/// The number is written out so that the test fails if the version goes back.
#[test]
fn image_from_before_the_verdict_is_refused() {
    use kiln_pp::bmi;
    let dir = scratch::scratch("late_definition_init_old_image");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (interface, pcm, main) = (file("M.cppm"), file("M.pcm"), file("main.cpp"));
    std::fs::write(
        &interface,
        "export module M;\nconstexpr int f();\nexport inline int v = f();\n\
         constexpr int f() { return __builtin_is_constant_evaluated() ? 30 : 55; }\n",
    )
    .unwrap();
    let image = "-fkiln-bmi-image";
    output(&[TRIPLE, image, "-x", "c++-module", "--precompile", &interface, "-o", &pcm]);
    let mut capsule = bmi::read_file(Path::new(&pcm)).unwrap();
    let section = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
    section.bytes[..4].copy_from_slice(&238u32.to_le_bytes());
    std::fs::write(&pcm, bmi::write(&capsule)).unwrap();

    let text = "import M;\nint main() { const int *p = &v; return *p; }\n";
    let import = format!("-fmodule-file=M={pcm}");
    let (all, got) = module_value(Path::new(&main), text, &[image, &import]);
    assert_eq!(got, "55", "{all}");
    let o = kiln(&[TRIPLE, image, "-v", "-fsyntax-only", &import, &main]).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    let want = format!(
        "replayed 'M': its declaration image version is 238, expected {}",
        kiln_sema::MODULE_IMAGE_VERSION
    );
    assert!(err.contains(&want), "{err}");
}

/// An assignment or call can depend on the explicit specifier of a
/// converting constructor in the candidate's parameter type. Test the
/// traits separately so that one instantiation cannot supply both marks.
#[test]
fn late_conversion_in_trait_candidate() {
    let dir = scratch::scratch("late_trait_candidate");
    let src = dir.join("a.cpp").to_str().unwrap().to_owned();
    for (member, query) in [
        ("F &operator=(Th<int>);", "__is_assignable(F &, T)"),
        // kiln only: clang lacks this trait.
        ("int operator()(Th<int>);", "__is_invocable(F, T)"),
    ] {
        let text = format!(
            r#"
constexpr int f();
template <class T> struct Th {{
  explicit(__builtin_constant_p(f() + 0 * sizeof(T)) != 0) Th(int) {{}}
}};
struct F {{ {member} }};
template <class T> struct X {{ static int m; }};
template <class T> int X<T>::m = {query};
int r = X<int>::m;
constexpr int f() {{ return 7; }}
int other = sizeof(Th<int>);
"#
        );
        std::fs::write(&src, text).unwrap();
        for level in LEVELS {
            let [late, _] = marks(&[level, &src]);
            assert_eq!(late, ["m"], "{level}: {query}");
        }
    }
}
