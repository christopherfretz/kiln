//! A block-scope variable initialized from something defined later in the
//! unit (WP-5606, spec/ast.md §9.2, §29.8): whether its initializer is a
//! constant expression is decided where it is declared, for an
//! instantiation where it is instantiated, and a later definition never
//! revises it. The programs run with the answers of clang 19 and 22; the
//! verdict is read through `Ast::init_verdict` and `-fdump-ast=verdicts`,
//! and is the same through a precompiled header and a module.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_ast::init_verdict::InitVerdict;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// The exit code, stdout and stderr of `kiln++ <args>` in `dir`.
fn kiln(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .env("KILN_SNAP_TIMING", "1")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!err.contains("panicked"), "kiln++ {args:?} panicked:\n{err}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), err)
}

fn ok(dir: &Path, args: &[&str]) -> (String, String) {
    let (code, out, err) = kiln(dir, args);
    assert_eq!(code, 0, "kiln++ {args:?}:\n{err}");
    (out, err)
}

/// One program of `late_definition_locals/programs.txt`.
struct Program {
    name: &'static str,
    /// What kiln answers at `-O0` and at `-O2`: the oracles' answer, or
    /// today's other one.
    want: [&'static str; 2],
    source: &'static str,
}

fn programs() -> Vec<Program> {
    let text = include_str!("late_definition_locals/programs.txt");
    let list: Vec<Program> = text
        .split("\n==== ")
        .skip(1)
        .map(|p| {
            let (head, source) = p.split_once('\n').unwrap();
            let mut w = head.split(' ');
            let name = w.next().unwrap();
            let oracle = w.next().unwrap();
            let want = match (w.next(), w.next()) {
                (Some("kiln"), Some(today)) => today,
                (None, None) => oracle,
                other => panic!("{head}: {other:?}"),
            };
            let (o0, o2) = want.split_once('/').unwrap_or((want, want));
            Program { name, want: [o0, o2], source }
        })
        .collect();
    assert_eq!(list.len(), 132, "programs in the file");
    list
}

/// The exit code of `p` built with `flags`, or `reject` for one that
/// fails with an error.
fn answer(p: &Program, flags: &[&str]) -> String {
    let d = scratch(p.name);
    std::fs::write(d.join("t.cpp"), p.source).unwrap();
    let args = [&["-std=c++20", "-w", "t.cpp", "-o", "t.exe"], flags].concat();
    let (code, _, err) = kiln(&d, &args);
    if code != 0 {
        assert!(err.contains("error: "), "{} {flags:?}: {code}\n{err}", p.name);
        return "reject".to_owned();
    }
    let o = Command::new(d.join("t.exe")).output().unwrap();
    o.status.code().map_or_else(|| format!("{:?}", o.status), |c| c.to_string())
}

/// Every program gives the recorded answer at both compat levels, with
/// and without optimization.
#[test]
fn programs_answer_as_the_oracles() {
    let programs = programs();
    let modes = [
        ["-fclang-compat=22", "-O0"],
        ["-fclang-compat=22", "-O2"],
        ["-fclang-compat=19", "-O0"],
        ["-fclang-compat=19", "-O2"],
    ];
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut wrong = Vec::new();
                    while let Some(i) = Some(next.fetch_add(1, Ordering::Relaxed))
                        && let Some(p) = programs.get(i / modes.len())
                    {
                        let mode = &modes[i % modes.len()];
                        let want = p.want[usize::from(mode[1] == "-O2")];
                        let got = answer(p, mode);
                        if got != want {
                            wrong.push(format!("{} {mode:?}: {got}, not {want}", p.name));
                        }
                    }
                    wrong
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What clang does not call constant (WP-5584): an infinity or a NaN at both
/// levels, an enumeration value out of range at 22 only. Each program
/// computes one in a function defined later, in the variable's own
/// initializer, or in a `const` variable that the initializer reads.
#[test]
fn a_value_that_is_not_constant_at_the_level() {
    const S: &str = "(__builtin_is_constant_evaluated() ? 30 : 55)";
    let programs = [
        (
            "late_inf",
            "constexpr double f(int); int g() { const int v = f(0) > 1 ? S : 1; return v; } constexpr double f(int n) { return 1.0 / n; }",
            ["55", "55"],
        ),
        (
            "late_nan",
            "constexpr double f(int); inline int g() { const int v = f(0) != 0 ? S : 1; return +v; } constexpr double f(int n) { return 0.0 / n; }",
            ["55", "55"],
        ),
        (
            "late_enum",
            "enum E { A, B = 3 }; constexpr int f(int); int g() { const int v = f(5) == 5 ? S : 1; return v; } constexpr int f(int n) { return (int)E(n); }",
            ["55", "55"],
        ),
        (
            "own_inf",
            "constexpr double z = 0; int g() { const int v = 1.0 / z > 1 ? S : 1; return v; }",
            ["55", "55"],
        ),
        (
            "own_enum",
            "enum E { A, B = 3 }; int g() { const int v = (int)E(5) == 5 ? S : 1; return +v; }",
            ["55", "30"],
        ),
        (
            "read_inf",
            "constexpr double z = 0; const double k = 1.0 / z; double r = k; int g() { const int v = k > 1 ? S : 1; return r > 1 ? v : 2; }",
            ["55", "55"],
        ),
        (
            "read_enum",
            "enum E { A, B = 3 }; const int k = (int)E(5); int g() { const int v = k == 5 ? S : 1; return v; }",
            ["55", "30"],
        ),
        (
            "read_late_inf",
            "constexpr double z = 0; extern const double k; int g() { const int v = k > 1 ? S : 1; return v; } const double k = 1.0 / z;",
            ["55", "55"],
        ),
    ];
    for (name, source, want) in programs {
        let source = format!("{}\nint main() {{ return g(); }}\n", source.replace('S', S)).leak();
        let p = Program { name, want: ["", ""], source };
        for o in ["-O0", "-O2"] {
            for (compat, want) in ["-fclang-compat=22", "-fclang-compat=19"].iter().zip(want) {
                assert_eq!(answer(&p, &[compat, o]), want, "{name} {compat} {o}");
            }
        }
    }
}

/// The verdicts of the variables called `name`, in declaration order.
fn verdicts(src: &str, flags: &[&str], name: &str) -> Vec<&'static str> {
    let d = scratch("verdict");
    let main = d.join(if flags.contains(&"c") { "t.c" } else { "t.cpp" });
    std::fs::write(&main, src).unwrap();
    let mut cl = vec!["-fsyntax-only".to_owned(), "-w".to_owned()];
    cl.extend(flags.iter().filter(|&&f| f != "c").map(|&f| f.to_owned()));
    cl.push(main.to_str().unwrap().to_owned());
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ident =
            |d| fe.ast.decls.get(d).name().as_ident().map_or("", |s| fe.ast.symbols().as_str(s));
        fe.ast
            .decls
            .ids()
            .filter(|&d| ident(d) == name)
            .filter_map(|d| fe.ast.init_verdict(d))
            .map(InitVerdict::name)
            .collect()
    })
    .unwrap();
    r.value.unwrap()
}

/// `f` and `pick` are defined after [`BODY`]'s variables.
const HEAD: &str = "constexpr int f(int); constexpr int now(int) { return 1; }\n\
    extern int obj; constexpr int &pick(int);\n";
const TAIL: &str = "\nconstexpr int f(int) { return 2; }\n\
    constexpr int &pick(int) { return obj; } int obj;\n";

/// The word of each kind of variable, for an initializer that is constant
/// at the declaration and for one that is only after the later
/// definitions.
#[test]
fn verdict_of_each_kind_of_variable() {
    let cases: &[(&str, &[&str])] = &[
        ("int g() { const int v = now(0); return v; }", &["constant"]),
        ("int g() { const int v = f(0); return v; }", &["not-constant"]),
        ("int g() { const int v = f(0); const int *p = &v; return *p; }", &["not-constant"]),
        ("int g() { const int v = f(0); return 0; }", &["not-constant"]),
        ("int g(int n) { const int v = n; return v; }", &["not-constant"]),
        ("enum E { e }; int g() { const E v = E(f(0)); return v; }", &["not-constant"]),
        ("int g() { int &v = obj; return v; }", &["constant"]),
        ("int g() { int &v = pick(0); return v; }", &["not-constant"]),
        ("int g() { constexpr int v = now(0); return v; }", &["constant"]),
        ("int g() { static const int v = now(0); return v; }", &["constant"]),
        ("int g() { static const int v = f(0); return v; }", &["not-constant"]),
        ("const int v = f(0);", &["not-constant"]),
        ("extern const int v; const int v = now(0);", &["constant", "constant"]),
        ("struct S { static const int v = 3; }; const int S::v;", &["constant", "constant"]),
        // No verdict: not `const`, volatile, not integral, no initializer.
        ("int g() { int v = now(0); return v; }", &["none"]),
        ("int g() { const volatile int v = now(0); return v; }", &["none"]),
        ("int g() { const double v = now(0); return v; }", &["none"]),
        ("struct A { int a; }; int g() { const A v{now(0)}; return v.a; }", &["none"]),
        ("extern const int v;", &["none"]),
        // A parameter is not a variable with an initializer.
        ("int g(const int v) { return v; }", &[]),
    ];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (body, want) in cases {
            let src = format!("{HEAD}{body}{TAIL}");
            assert_eq!(verdicts(&src, &["-std=c++20", level], "v"), *want, "{level}: {body}");
        }
    }
    let c = "int g(void) { const int v = 1; return v; }\n";
    assert_eq!(verdicts(c, &["c", "-xc"], "v"), ["none"], "C has no such constants");
}

/// One non-dependent initializer, shared by the pattern and two
/// instantiations, one before and one after the definition: each
/// instantiation has its own answer and the pattern none.
#[test]
fn verdict_of_a_pattern_and_of_each_instantiation() {
    let t = "template <class T> auto t() { const int v = f(0); return v; }\n\
             int early = sizeof(t<int>());";
    let late = "int late = sizeof(t<long>());";
    let cases = [
        (t.to_owned(), late.to_owned()),
        (t.replace("{ const", "{ return [] { const").replace("; }", "; }(); }"), late.to_owned()),
        (
            "template <class T> struct S { static auto t() { const int v = f(0); return v; } };\n\
             int early = sizeof(S<int>::t());"
                .to_owned(),
            "int late = sizeof(S<long>::t());".to_owned(),
        ),
    ];
    for (before, after) in &cases {
        let src = format!("{HEAD}{before}{TAIL}{after}\n");
        let got = verdicts(&src, &["-std=c++20"], "v");
        assert_eq!(got, ["pattern", "not-constant", "constant"], "{src}");
    }
    // A member of a partial specialization is a pattern too.
    let src = "template <class T> struct S;\n\
               template <class T> struct S<T *> { int g() { const int v = 1; return v; } };\n\
               int u = S<int *>().g();\n";
    assert_eq!(verdicts(src, &["-std=c++20"], "v"), ["pattern", "constant"]);
}

/// `-fdump-ast=verdicts` prints the word after a variable's initializer
/// style, and the default dump has none.
#[test]
fn dump_words() {
    let d = scratch("dump");
    let src = format!(
        "{HEAD}int g() {{ const int a = f(0); const int b = now(0); int c = b; return a + c; }}\n\
         template <class T> int t() {{ const int p = 1; return p; }}{TAIL}"
    );
    std::fs::write(d.join("t.cpp"), src).unwrap();
    let dump = |opt: &str| ok(&d, &["-std=c++20", "-fsyntax-only", opt, "t.cpp"]).0;
    let (plain, words) = (dump("-fdump-ast"), dump("-fdump-ast=verdicts"));
    let line = |name: &str| {
        let key = format!(" {name} 'const int' cinit init-verdict=");
        let l = words.lines().find(|l| l.contains(&key)).unwrap_or_else(|| panic!("{words}"));
        l.split_once("init-verdict=").unwrap().1
    };
    assert_eq!(
        (line("a"), line("b"), line("p")),
        ("not-constant", "constant", "pattern"),
        "{words}"
    );
    assert!(words.contains(" c 'int' cinit init-verdict=none\n"), "{words}");
    let stripped: String = words
        .lines()
        .map(|l| l.split_once(" init-verdict=").map_or(l, |(a, _)| a).to_owned() + "\n")
        .collect();
    assert_eq!(stripped, plain, "the option adds the words and nothing else");
}

/// The prefix (a header, or a module's interface): `f` is defined at its
/// end, or in the main file.
const PREFIX: &str = "constexpr int f(int);\n\
    inline int g() { const int v = f(0); return v; }\n\
    template <class T> auto t() { const int v = f(0); return +v; }\n\
    inline int early = sizeof(t<int>());\n";
const DEF: &str = "constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }\n";
const MAIN: &str =
    "int main() { return g() == 55 && t<int>() == 55 && t<long>() == 30 ? 0 : 1; }\n";

/// A precompiled header carries the verdicts of its variables: the unit
/// that includes it answers as with the header as text, whether the
/// definition is in the header or after it.
#[test]
fn a_precompiled_header_carries_the_verdict() {
    for (prefix, main) in
        [(PREFIX.to_owned() + DEF, MAIN.to_owned()), (PREFIX.to_owned(), DEF.to_owned() + MAIN)]
    {
        let d = scratch("pch");
        std::fs::write(d.join("h.h"), prefix).unwrap();
        std::fs::write(d.join("main.cpp"), main).unwrap();
        ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let run = |by: &[&str]| {
            let dump = [&["-std=c++20", "-fsyntax-only", "-fdump-ast=verdicts,all-files"], by];
            let (dump, err) = ok(&d, &[&dump.concat()[..], &["main.cpp"]].concat());
            let ir = [&["-std=c++20", "-S", "-emit-llvm", "-o", "-"], by, &["main.cpp"]];
            let ir = ok(&d, &ir.concat()).0;
            ok(&d, &[&["-std=c++20", "-o", "a.exe"], by, &["main.cpp"]].concat());
            let code = Command::new(d.join("a.exe")).status().unwrap().code();
            assert_eq!(code, Some(0), "{by:?}");
            (dump, ir, err.contains("snapshot-timing: restore "))
        };
        let text = run(&["-include", "./h.h"]);
        let pch = run(&["-include-pch", "h.pch"]);
        assert!(pch.2 && !text.2, "the snapshot is restored");
        assert!(text.0.contains("init-verdict=not-constant"), "{}", text.0);
        assert_eq!(text.0, pch.0, "the dumps");
        assert_eq!(text.1, pch.1, "the IR");
    }
}

/// The `-v` note of an importer that read the declaration image.
const FROM_IMAGE: &str = "imported 'm' from its declaration image";

/// So does a module: its functions and templates answer in an importer as
/// where they are written.
#[test]
fn a_module_carries_the_verdict() {
    let d = scratch("module");
    let unit = PREFIX
        .replace("inline int g", "export inline int g")
        .replace("template <class T> auto t", "export template <class T> auto t");
    std::fs::write(d.join("m.cppm"), format!("export module m;\n{unit}{DEF}")).unwrap();
    // An image does not carry the instantiation `t<int>` made in the module: the
    // importer instantiates it with `f` defined and gets 30, for a `static`
    // variable too. Clang gives 55.
    let from_image = MAIN.replace("t<int>() == 55", "t<int>() == 30");
    assert_ne!(from_image, MAIN);
    for (image, main) in [(&[][..], MAIN), (&["-fkiln-bmi-image"], from_image.as_str())] {
        std::fs::write(d.join("main.cpp"), format!("import m;\n{main}")).unwrap();
        let pre = [&["-std=c++20", "--precompile", "m.cppm", "-o", "m.pcm"], image].concat();
        ok(&d, &pre);
        ok(&d, &["-std=c++20", "-c", "m.cppm", "-o", "m.o"]);
        let link = ["-std=c++20", "-v", "-fmodule-file=m=m.pcm", "main.cpp", "m.o", "-o", "a.exe"];
        let (_, err) = ok(&d, &[&link[..], image].concat());
        assert_eq!(err.contains(FROM_IMAGE), !image.is_empty(), "{image:?}:\n{err}");
        let code = Command::new(d.join("a.exe")).status().unwrap().code();
        assert_eq!(code, Some(0), "{image:?}");
    }
}

/// The run-time value, not the constant 30 of the later definition, in the
/// module's text, in an importer and through a precompiled header; `f` is
/// exported or not. Clang 22 and 19 give the same numbers but for `bcp` at
/// `-O0` in the importer and through the header: they fold a failed
/// initializer again there, so that it is 30 (spec/ast.md §9.2), and so does
/// kiln for a function of a declaration image. At `-O2` every compiler's
/// optimizer knows `v`. `t<int>`, instantiated in the module, is not in an
/// image: the importer's own instantiation gives 30.
#[test]
fn an_importer_answers_as_the_text() {
    let main = "extern \"C\" int printf(const char *, ...);\n\
        int main() { printf(\"%d %d %d %d %d %d\", ret(), stat(), plus(), bcp(), t<int>(), t<long>()); }\n";
    let d = scratch("importer");
    for export_f in ["", "export "] {
        let unit = format!(
            "{export_f}constexpr int f(int);\n\
            export inline int ret() {{ const int v = f(0); return v; }}\n\
            export inline int stat() {{ static const int v = f(0); return v; }}\n\
            export inline int plus() {{ const int v = f(0); return +v; }}\n\
            export inline int bcp() {{ const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }}\n\
            export template <class T> auto t() {{ const int v = f(0); return +v; }}\n\
            int early = sizeof(t<int>());\n\
            {export_f}constexpr int f(int) {{ return __builtin_is_constant_evaluated() ? 30 : 55; }}\n"
        );
        let text = unit.replace("export ", "");
        std::fs::write(d.join("text.cpp"), format!("{text}{main}")).unwrap();
        std::fs::write(d.join("p.hpp"), &text).unwrap();
        std::fs::write(d.join("uses.cpp"), main).unwrap();
        std::fs::write(d.join("m.cppm"), format!("export module m;\n{unit}")).unwrap();
        std::fs::write(d.join("main.cpp"), format!("import m;\n{main}")).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            for o in ["-O0", "-O2"] {
                let flags = ["-std=c++20", compat, o];
                let run = |how: &str, args: &[&str]| {
                    let (_, err) = ok(&d, &[&flags[..], &["-v", "-o", "a.exe"], args].concat());
                    let image = how == "image";
                    assert_eq!(err.contains(FROM_IMAGE), image, "{how}:\n{err}");
                    let out = Command::new(d.join("a.exe")).output().unwrap().stdout;
                    let got = String::from_utf8(out).unwrap();
                    let bcp = if o == "-O0" && !image { 55 } else { 30 };
                    let t_int = if image { 30 } else { 55 };
                    let want = format!("55 55 55 {bcp} {t_int} 30");
                    assert_eq!(got, want, "{how} {flags:?} {export_f:?}");
                };
                run("text", &["text.cpp"]);
                ok(&d, &[&flags[..], &["-x", "c++-header", "p.hpp", "-o", "p.pch"]].concat());
                run("header", &["-include-pch", "p.pch", "uses.cpp"]);
                ok(&d, &[&flags[..], &["-c", "m.cppm", "-o", "m.o"]].concat());
                for (how, image) in [("importer", &[][..]), ("image", &["-fkiln-bmi-image"])] {
                    let pcm = ["--precompile", "m.cppm", "-o", "m.pcm"];
                    ok(&d, &[&flags[..], &pcm, image].concat());
                    let args = ["-fmodule-file=m=m.pcm", "main.cpp", "m.o"];
                    run(how, &[&args[..], image].concat());
                }
            }
        }
    }
}

/// An evaluation that a host call or a limit ends gives no verdict, and
/// the function that holds the variable compiles as before.
#[test]
fn no_verdict_from_a_host_call_or_a_limit() {
    let host = "constexpr unsigned long long hc(unsigned op) {\n\
          return __builtin_kiln_host_call(op, nullptr, 0, nullptr, 0, nullptr, 0, nullptr, 0); }\n\
        consteval int g() { const unsigned long long v = hc(1); return v ? 1 : 2; }\n\
        constexpr int r = g();\n";
    let flags = ["-std=c++26", "-fkiln-host-call-test-handler"];
    assert_eq!(verdicts(host, &flags, "v"), ["none"]);
    let steps = "constexpr int spin(int n) { int s = 0; while (n--) ++s; return s; }\n\
        int g() { const int v = spin(1000000); return v; }\n";
    let flags = ["-std=c++20", "-fconstexpr-steps=1000"];
    assert_eq!(verdicts(steps, &flags, "v"), ["none"]);
    assert_eq!(verdicts(steps, &["-std=c++20", "-fconstexpr-steps=100000000"], "v"), ["constant"]);
}
