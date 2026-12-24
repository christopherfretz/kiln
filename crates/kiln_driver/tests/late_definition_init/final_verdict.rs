//! The verdict on a variable's initializer is taken once, at its declaration
//! (spec/ast.md §25.1, WP-5804). A variable that is not constant there is
//! never usable in constant expressions later: no option, no earlier read
//! and no file kind changes that.

use std::path::Path;
use std::process::{Command, Output};

use super::{FACTS, TRIPLE, data, scratch};

pub(crate) const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

/// `kiln++` with exactly `args`, in `dir`.
pub(crate) fn kiln(dir: &Path, args: &[&str]) -> Output {
    let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    Command::new(exe).current_dir(dir).arg(TRIPLE).args(args).output().unwrap()
}

/// [`kiln`], which must succeed: what it writes to the two streams.
pub(crate) fn ok(dir: &Path, args: &[&str]) -> (String, String) {
    let o = kiln(dir, args);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{args:?}: {err}");
    (String::from_utf8(o.stdout).unwrap(), err)
}

pub(crate) fn exit(dir: &Path, args: &[&str]) -> i32 {
    ok(dir, &[args, &["-o", "a.exe"]].concat());
    Command::new(dir.join("a.exe")).status().unwrap().code().unwrap()
}

/// What can stand between `m`, which is not constant, and the definition of
/// `v`: nothing, or a read that a warning, the program or nothing evaluates.
const BETWEEN: [(&str, &str); 10] = [
    ("nothing", ""),
    ("arithmetic", "int h() { return m + 1; }"),
    ("value", "int h() { return m; }"),
    ("initializer", "int z = m;"),
    ("sizeof", "int h() { return sizeof(m); }"),
    ("conversion", "float h() { return m; }"),
    ("uninitialized", "int h(bool b) { int x; if (m) x = 1; return x; }"),
    ("condition", "void g(); void h() { if (m) g(); }\nvoid g() {}"),
    ("loop", "inline void h() { while (m) {} }"),
    ("address", "const int *q = &m;"),
];

const OPTIONS: [&[&str]; 10] = [
    &[],
    &["-Wall"],
    &["-Wall", "-Wextra"],
    &["-Weverything"],
    &["-w"],
    &["-Wno-everything"],
    &["-Wno-overflow"],
    &["-Wno-comma"],
    &["-Wno-integer-overflow"],
    &["-Wall", "-Wextra", "-w"],
];

/// The answer does not depend on which analysis reads the variable first:
/// `k` is initialized at start-up, with 7, as in g++ (13, 14, 16.1) in every
/// cell. clang says 6 where nothing evaluated `m` before `v` is defined
/// (docs/status/deviations.md).
#[test]
fn no_option_and_no_read_changes_the_verdict() {
    let cell = |name: &str, between: &str| {
        let dir = scratch::scratch(&format!("final_verdict_{name}"));
        let decls = format!("extern const int v;\nstatic const int m = v + 1;\n{between}\n");
        let rest = "extern const int v = 4;\nint k = __builtin_constant_p(m) ? 6 : run();\n\
                    int main() { return k; }\n";
        let run = "int run() { return 7; }\n";
        std::fs::write(dir.join("a.cpp"), format!("{run}{decls}{rest}")).unwrap();
        std::fs::write(
            dir.join("system.cpp"),
            format!("{run}# 1 \"sys.h\" 1 3\n{decls}# 1 \"a.cpp\" 2\n{rest}"),
        )
        .unwrap();
        for level in LEVELS {
            let ir = |options: &[&str], file: &str| {
                let base = ["-std=c++20", level, "-S", "-emit-llvm", "-o", "-", file];
                data(&ok(&dir, &[&base, options].concat()).0)
            };
            let plain = ir(&[], "a.cpp");
            assert!(plain.contains("; k=global i32 0;"), "{name} {level}: {plain}");
            for options in OPTIONS {
                assert_eq!(ir(options, "a.cpp"), plain, "{name} {level} {options:?}");
            }
            assert_eq!(ir(&[], "system.cpp"), plain, "{name} {level}, a system header");
            assert_eq!(ir(&[FACTS], "a.cpp"), plain, "{name} {level}, the facts recorded");
            for std in ["-std=c++17", "-std=c++20", "-std=c++26"] {
                assert_eq!(exit(&dir, &[std, level, "a.cpp"]), 7, "{name} {level} {std}");
            }
        }
    };
    std::thread::scope(|s| {
        for (name, between) in BETWEEN {
            s.spawn(move || cell(name, between));
        }
    });
}

/// `constinit` and `static_assert` give the same answer as code generation,
/// with every option: the variable is not constant.
#[test]
fn a_checked_read_is_rejected_with_every_option() {
    let dir = scratch::scratch("final_verdict_checked");
    for (name, read, message) in [
        ("constinit", "constinit int k = m;", "does not have a constant initializer"),
        ("assert", "static_assert(m == 5);", "is not an integral constant expression"),
        ("bound", "extern \"C\" int a[m]; int b[m == 5 ? 1 : -1];", "variable"),
    ] {
        let text = format!(
            "extern const int v;\nstatic const int m = v + 1;\nextern const int v = 4;\n{read}\n"
        );
        std::fs::write(dir.join(format!("{name}.cpp")), text).unwrap();
        for level in LEVELS {
            for options in OPTIONS {
                let base = ["-std=c++20", level, "-fsyntax-only", &format!("{name}.cpp")];
                let o = kiln(&dir, &[&base, options].concat());
                let err = String::from_utf8_lossy(&o.stderr);
                assert!(!o.status.success(), "{name} {level} {options:?}: accepted");
                assert!(err.contains(message), "{name} {level} {options:?}: {err}");
            }
        }
    }
}

/// A class object whose default member initializer calls a `constexpr`
/// function defined after it: the object is not constant, as in clang 22 and
/// 19 and in g++ 14. With the function defined before, clang accepts the read.
#[test]
fn a_member_initializer_that_calls_a_later_function() {
    let dir = scratch::scratch("final_verdict_member");
    let class = "struct G { int f = e(); };\nstatic const G a{};\n";
    let read = "static_assert(__builtin_constant_p(a.f));\n";
    let e = "constexpr int e() { return 7; }\n";
    std::fs::write(dir.join("late.cpp"), format!("constexpr int e();\n{class}{e}{read}")).unwrap();
    std::fs::write(dir.join("early.cpp"), format!("{e}{class}{read}")).unwrap();
    // The array bound is code generation's fold of `a`, 7 in every compiler.
    let run = "#include <stdio.h>
constexpr int e(); struct G { int f = e(); };
const int a = e();
static const G g{};
constexpr int e() { return 7; }
int main() {
  int arr[a];
  printf(\"%d %d %d\\n\", (int)sizeof(arr), __builtin_constant_p(a), __builtin_constant_p(g.f));
}
";
    std::fs::write(dir.join("run.cpp"), run).unwrap();
    for level in LEVELS {
        let check = |file: &str| kiln(&dir, &["-std=c++20", "-w", level, "-fsyntax-only", file]);
        let late = check("late.cpp");
        let err = String::from_utf8_lossy(&late.stderr);
        assert!(!late.status.success(), "{level}: accepted");
        assert!(err.contains("static assertion failed"), "{level}: {err}");
        assert!(check("early.cpp").status.success(), "{level}: the twin is rejected");
        ok(&dir, &["-std=c++20", "-w", level, "run.cpp", "-o", "a.exe"]);
        let out = Command::new(dir.join("a.exe")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "28 0 0\n", "{level}");
    }
}

/// A block-scope `const` variable, whose initializer a fold evaluates: the
/// static local `k`, declared after it, is initialized at run time (7) in each
/// form and with each read before it, as in clang 19 and 22 and in g++ 14.
#[test]
fn automatic_variables() {
    const FORMS: [(&str, &str, &str); 13] = [
        ("plain", "int g() { const int v2 = v; const int m = v2 + 1; @ }", "m"),
        ("if_condition", "int g() { if (const int m = v + 1) { @ } return 0; }", "m"),
        ("for_init", "int g() { for (const int m = v + 1;;) { @ } return 0; }", "m"),
        ("while", "int g() { while (const int m = v + 1) { @ } return 0; }", "m"),
        ("switch", "int g() { switch (const int m = v + 1) { default: { @ } } return 0; }", "m"),
        ("lambda", "int g() { return [] { const int m = v + 1; @ }(); }", "m"),
        ("braces", "int g() { const int m{v + 1}; @ }", "m"),
        ("aggregate", "struct A { int i, j; }; int g() { const A m = {v + 1, 2}; @ }", "m.i"),
        ("array", "int g() { const int m[2] = {v + 1, 2}; @ }", "m[0]"),
        ("binding", "int g() { const int a[1] = {v + 1}; const auto [m] = a; @ }", "m"),
        ("reference", "int g() { const int &m = v + 1; @ }", "m"),
        ("enumeration", "enum class E { a = 1 }; int g() { const E m = E(v); @ }", "(int)m"),
        (
            "template",
            "template <class U> auto gg() { const U m = v + 1; @ } int g() { return gg<int>(); }",
            "m",
        ),
    ];
    let dir = scratch::scratch("final_verdict_automatic");
    for (name, form, m) in FORMS {
        for (read, before) in [
            ("none", ""),
            ("sum", "int z = M + 1; (void)z;"),
            ("if", "int x; if (M) x = 1; (void)x;"),
        ] {
            let k = "static int k = __builtin_constant_p(M) ? 6 : run(); return k;";
            let body = format!("{before} {k}").replace('M', m);
            let text = format!(
                "int run() {{ return 7; }}\nextern const int v;\n{}\nextern const int v = 4;\n\
                 int main() {{ return g(); }}\n",
                form.replace('@', &body)
            );
            std::fs::write(dir.join("a.cpp"), text).unwrap();
            for level in LEVELS {
                for option in ["-Weverything", "-w"] {
                    let got = exit(&dir, &["-std=c++20", level, option, "a.cpp"]);
                    assert_eq!(got, 7, "{name}, read {read}, {level} {option}");
                }
            }
        }
    }
}

/// The evaluations that stop at a limit: a function, the option that lowers
/// the limit, and an argument that needs more than that.
const LIMITS: [(&str, &str, &str, u32); 4] = [
    ("steps", STEPS, "-fconstexpr-steps=20000", 100_000),
    ("ops", STEPS, "-fconstexpr-ops-limit=20000", 100_000),
    (
        "depth",
        "constexpr int g(int n) { return n ? g(n - 1) : 3; }\n\
         constexpr int f(int n) { return g(n); }",
        "-fconstexpr-depth=100",
        400,
    ),
    (
        "memory",
        "constexpr int f(int n) { int *p = new int[n]{}; delete[] p; return 3; }",
        "-fconstexpr-memory=4k",
        4000,
    ),
];
const STEPS: &str = "constexpr int f(int n) \
                     { int s = 0; for (int i = 0; i < n; ++i) s += i & 1; return s * 0 + 3; }";

/// An evaluation that stops at a step, depth or memory limit is a verdict
/// too: it does not go on when `v` is constant and the limit would not be
/// reached.
#[test]
fn a_limit_is_final() {
    let dir = scratch::scratch("final_verdict_limit");
    for (name, function, low, n) in LIMITS {
        let text = format!(
            "{function}\nint run() {{ return 7; }}\nextern const int v;\n\
             static const int m = __builtin_constant_p(v) ? 1 : f({n});\n\
             extern const int v = 4;\nint k = __builtin_constant_p(m) ? 6 : run();\n\
             int main() {{ return k; }}\n"
        );
        std::fs::write(dir.join("a.cpp"), text).unwrap();
        for level in LEVELS {
            for option in ["-Wall", "-w"] {
                let got = exit(&dir, &["-std=c++20", level, low, option, "a.cpp"]);
                assert_eq!(got, 7, "{name} {level} {option}");
            }
        }
    }
}

/// `m` as a header holds it, a use, and a variable defined after both.
struct Unit<'a> {
    header: String,
    user: &'a str,
}

/// The data of `user` after `header` as text and read back from a
/// precompiled header, a module file and a module file with a declaration
/// image, each written with `write` and read with `read`, and the `-v` notes.
fn file_kinds(
    dir: &Path,
    unit: &Unit<'_>,
    write: &[&str],
    read: &[&str],
) -> Vec<(&'static str, String, String)> {
    let export = |t: &str| {
        let lines = t.lines().map(|l| match l {
            "" => String::new(),
            l => format!("export {l}\n"),
        });
        format!("export module m;\n{}", lines.collect::<String>())
    };
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w("h.h", &unit.header);
    w("text.cpp", &format!("#include \"h.h\"\n{}", unit.user));
    w("use.cpp", unit.user);
    w("m.cppm", &export(&unit.header));
    w("import.cpp", &format!("import m;\n{}", unit.user));
    let image = ["-fkiln-bmi-kind=2", "-fkiln-bmi-image"];
    ok(dir, &[write, &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
    ok(dir, &[write, &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
    ok(dir, &[write, &image, &["--precompile", "m.cppm", "-o", "i.pcm"]].concat());
    [
        ("text", vec!["text.cpp"]),
        ("pch", vec!["-include-pch", "h.pch", "use.cpp"]),
        ("module", vec!["-fmodule-file=m=m.pcm", "import.cpp"]),
        ("image", vec![image[0], image[1], "-fmodule-file=m=i.pcm", "import.cpp"]),
    ]
    .into_iter()
    .map(|(kind, args)| {
        let base = ["-v", "-S", "-emit-llvm", "-o", "-"];
        let (ir, err) = ok(dir, &[read, &base, &args].concat());
        // What the user defines: an importer does not emit all the module does.
        let of_user =
            data(&ir).split("; ").filter(|v| v.starts_with("u_")).collect::<Vec<_>>().join("; ");
        (kind, of_user, err)
    })
    .collect()
}

/// A module file or precompiled header holds the verdicts: the reader, which
/// defines `v` first, does not take them again.
#[test]
fn every_file_kind_keeps_the_verdict() {
    let header = "extern \"C++\" extern const int v;\nstruct S { int x; };\nenum E { e0 = 0, e7 = 7 };\n\
        constexpr int late();\n\
        constexpr int gc() { return __builtin_is_constant_evaluated() ? 1 : 3; }\n\
        inline const int m = v + 1;\n\
        inline const double d = __builtin_constant_p(v) ? 1 : 3;\n\
        inline const S s = {__builtin_constant_p(v) ? 1 : 3};\n\
        inline const int a[2] = {__builtin_constant_p(v) ? 1 : 3, 4};\n\
        inline const int l = late();\n\
        inline int fold() { const int x = gc() + (1.0 / 0.0 > 0); return x; }\n\
        inline int scalar() { const int x = __builtin_constant_p(v) ? 1 : 3; return x; }\n\
        inline int range() { const E x = (E)(__builtin_constant_p(v) ? 1 : 3); return x; }\n\
        constexpr int late() { return 5; }\n";
    let user = "extern const int v = 4;\nint run();\n\
        int u_m = __builtin_constant_p(m) ? 6 : run();\n\
        int u_d = __builtin_constant_p(d) ? (int)d : run();\n\
        int u_s = __builtin_constant_p(s.x) ? s.x : run();\n\
        int u_l = __builtin_constant_p(l) ? 6 : run();\n";
    let dir = scratch::scratch("final_verdict_files");
    for level in LEVELS {
        let flags = ["-std=c++20", "-w", level];
        let unit = Unit { header: header.to_owned(), user };
        let all = file_kinds(&dir, &unit, &flags, &flags);
        for (kind, got, notes) in &all {
            // Open (WP-5857): an image does not hold a class object's value,
            // so its importer evaluates `s` again. 1 is wrong, 3 is right.
            let s = if *kind == "image" { 1 } else { 3 };
            assert_eq!(
                *got,
                format!("u_d=global i32 3; u_l=global i32 0; u_m=global i32 0; u_s=global i32 {s}"),
                "{level} {kind}"
            );
            let want = match *kind {
                "pch" => "snapshot matches; restoring it",
                "image" => "from its declaration image",
                _ => "",
            };
            assert!(notes.contains(want), "{level} {kind}: {notes}");
        }
    }
}

/// What the two tests of open cases read of a class, an array and a scalar.
const READ_THREE: &str = "int run();\nint u_a = __builtin_constant_p(a[0]) ? a[0] : run();\n\
    int u_n = __builtin_constant_p(n) ? n : run();\n\
    int u_s = __builtin_constant_p(s.x) ? s.x : run();\n";

fn three(a: i32, n: i32, s: i32) -> String {
    format!("u_a=global i32 {a}; u_n=global i32 {n}; u_s=global i32 {s}")
}

/// Open (WP-5857): the declaration image does not hold the value of a
/// constant of class or array type, so its importer evaluates `s` and `a`
/// again on use and sees the definition of `v` after the import. 3 is right
/// in every row; each 1 is wrong and pinned as it is today, on main too.
#[test]
fn a_class_or_an_array_from_an_image_is_evaluated_again() {
    let header = "extern \"C++\" extern const int v;\nstruct S { int x; };\n\
        inline const S s = {__builtin_constant_p(v) ? 1 : 3};\n\
        inline const int a[2] = {__builtin_constant_p(v) ? 1 : 3, 4};\n\
        inline const int n = __builtin_constant_p(v) ? 1 : 3;\n";
    let user = format!("extern const int v = 4;\n{READ_THREE}");
    let dir = scratch::scratch("final_verdict_image_aggregates");
    for level in LEVELS {
        let flags = ["-std=c++20", "-w", level];
        let unit = Unit { header: header.to_owned(), user: &user };
        for (kind, got, notes) in file_kinds(&dir, &unit, &flags, &flags) {
            let image = kind == "image";
            assert_eq!(got, if image { three(1, 3, 1) } else { three(3, 3, 3) }, "{level} {kind}");
            assert_eq!(
                notes.contains("from its declaration image"),
                image,
                "{level} {kind}: {notes}"
            );
        }
    }
}

/// The limit on nested evaluations (512). A variable folded at its
/// declaration needs none, but an image does not hold the value of a class
/// object, so its reader evaluates the whole chain. Reading `c0` stops at the
/// limit and is not constant; that must not stay with the variables it went
/// through, which are constant when they are read by themselves. Each reads the
/// next one twice, so evaluating them again at every read would not end.
///
/// Without the image `k` is 1, as in clang. It becomes 1 here too once an
/// image holds these values; the limit then needs another test.
#[test]
fn a_chain_past_the_nesting_limit_leaves_its_members_constant() {
    use std::fmt::Write;
    let dir = scratch::scratch("final_verdict_nesting");
    let mut m = String::from("export module m;\nexport extern \"C++\" {\nstruct W { int x; };\n");
    m.push_str("inline constexpr W c600 = {1};\n");
    for i in (0..600).rev() {
        let next = i + 1;
        writeln!(m, "inline constexpr W c{i} = {{(c{next}.x + c{next}.x) / 2 + 1}};").unwrap();
    }
    m.push_str("}\n");
    std::fs::write(dir.join("m.cppm"), m).unwrap();
    let importer = "import m;
int k = __builtin_constant_p(c0.x) ? 1 : 2;
static_assert(c600.x == 1);
static_assert(c300.x == 301);
static_assert(c100.x == 501);
int main() { return c0.x == 601 && c100.x == 501 ? k : 99; }
";
    std::fs::write(dir.join("i.cpp"), importer).unwrap();
    let write = ["-fkiln-bmi-kind=2", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"];
    for level in LEVELS {
        ok(&dir, &[&["-std=c++20", level][..], &write].concat());
        ok(&dir, &["-std=c++20", level, "-c", "m.pcm", "-o", "m.o"]);
        for (image, k) in [("-fkiln-bmi-image", 2), ("-fno-kiln-bmi-image", 1)] {
            let read = ["-std=c++20", level, "-v", image, "-fmodule-file=m=m.pcm", "i.cpp", "m.o"];
            let (_, err) = ok(&dir, &[&read[..], &["-o", "a.exe"]].concat());
            let image_read = err.contains("imported 'm' from its declaration image");
            assert_eq!(image_read, k == 2, "{level} {image}: {err}");
            let got = Command::new(dir.join("a.exe")).status().unwrap().code();
            assert_eq!(got, Some(k), "{level} {image}");
        }
    }
}

/// Open (WP-5946): a variable that is not usable in constant expressions but
/// whose initializer folds has that value from its declaration on, and an
/// image holds only integers, enumerators, `bool`, floating and null values.
/// With any other value the module file has no image at all, and an importer
/// replays the source, with the same result. Here is one module for each kind
/// of value, `(refused at 22, at 19)`, and some that keep the image: a row
/// that changes in either direction belongs in WP-5946.
#[test]
fn a_folded_value_that_an_image_does_not_hold() {
    const KINDS: [(&str, &str, (bool, bool)); 20] = [
        ("class", "inline int r() { const S c = {7}; return c.x; }", (true, true)),
        ("union", "inline int r() { const U c = {7}; return c.a; }", (true, true)),
        ("array", "inline int r() { const int c[2] = {1, 7}; return c[1]; }", (true, true)),
        ("lambda", "inline int r() { const auto c = [] { return 7; }; return c(); }", (true, true)),
        ("vector", "inline int r() { const V c = {1, 7}; return c[1]; }", (true, true)),
        ("binding", "inline int r() { const auto [a, b] = T{1, 7}; return b; }", (true, true)),
        ("object_address", "inline int r() { int *const c = &g; return *c; }", (true, true)),
        ("function_address", "inline int r() { int (*const c)() = h; return c(); }", (true, true)),
        (
            "data_member",
            "inline int r() { int S::*const c = &S::x; return S{7}.*c; }",
            (true, true),
        ),
        (
            "member_function",
            "inline int r() { int (S::*const c)() const = &S::f; return (S{7}.*c)(); }",
            (true, true),
        ),
        (
            "integer_from_address",
            "inline int r() { const long c = (long)&g; return *(int *)c; }",
            (true, true),
        ),
        (
            "static_local",
            "inline int r() { static char *c = (char *)&g; return *(int *)c; }",
            (true, true),
        ),
        (
            "cast",
            "inline char *c = (char *)&g;\ninline int r() { return *(int *)c; }",
            (true, true),
        ),
        (
            "pointer_from_integer",
            "inline int *c = (int *)7;\ninline int r() { return (int)(long)c; }",
            (true, true),
        ),
        // A constant at level 19, as in clang 19.
        (
            "function_cast",
            "inline void *c = (void *)h;\ninline int r() { return ((int (*)())c)(); }",
            (true, false),
        ),
        (
            "vector_copy",
            "const V a = {1, 7};\nV c = a;\ninline int r() { return 7; }",
            (true, true),
        ),
        ("constexpr", "inline int r() { constexpr S c = {7}; return c.x; }", (false, false)),
        ("not_const", "inline int r() { S c = {7}; return c.x; }", (false, false)),
        ("integer", "inline int r() { const int c = 7; return c; }", (false, false)),
        ("no_cast", "inline int *c = &g;\ninline int r() { return *c; }", (false, false)),
    ];
    const REASON: &str = "no declaration image: a folded initializer whose value the image does not \
                          carry)";
    let row = |name: &str, text: &str, refused: (bool, bool)| {
        let dir = scratch::scratch(&format!("final_verdict_no_image_{name}"));
        let module = format!(
            "export module m;\nexport {{\n\
             struct S {{ int x; constexpr int f() const {{ return x; }} }};\n\
             struct T {{ int x, y; }};\nunion U {{ int a; float b; }};\n\
             typedef int V __attribute__((vector_size(8)));\n\
             inline int g = 7;\ninline int h() {{ return 7; }}\n{text}\n}}\n"
        );
        std::fs::write(dir.join("m.cppm"), module).unwrap();
        std::fs::write(dir.join("i.cpp"), "import m;\nint main() { return r(); }\n").unwrap();
        for (level, refused) in LEVELS.into_iter().zip([refused.0, refused.1]) {
            let run =
                |args: &[&str]| ok(&dir, &[&["-std=c++20", "-w", "-v", level], args].concat());
            let image = "-fkiln-bmi-image";
            let write = ["-fkiln-bmi-kind=2", image, "--precompile", "m.cppm", "-o", "m.pcm"];
            let (_, err) = run(&write);
            assert_eq!(err.contains(REASON), refused, "{name} {level}: {err}");
            assert_eq!(err.contains("with a declaration image"), !refused, "{name} {level}: {err}");
            run(&["-c", "m.pcm", "-o", "m.o"]);
            let (_, err) = run(&[image, "-fmodule-file=m=m.pcm", "i.cpp", "m.o", "-o", "a.exe"]);
            let read = err.contains("imported 'm' from its declaration image");
            assert_eq!(read, !refused, "{name} {level}: {err}");
            let got = Command::new(dir.join("a.exe")).status().unwrap().code();
            assert_eq!(got, Some(7), "{name} {level}");
        }
    };
    std::thread::scope(|s| {
        for kinds in KINDS.chunks(5) {
            s.spawn(move || {
                for &(name, text, refused) in kinds {
                    row(name, text, refused);
                }
            });
        }
    });
}

/// Open (WP-5896): a variable that the importer defines before the import is
/// the module's too, and the initializers of the module, whose source is
/// replayed, see that definition. In the module `v` has none, so 3 is right
/// in every row, as g++ 16.1 gives; each 1 is wrong and pinned as it is today,
/// on main too. clang gives 1 for the class and the array and 3 for the
/// scalar in both rows. A module with a global module fragment has no
/// declaration image.
#[test]
fn a_definition_before_the_import_is_seen_by_the_module() {
    let dir = scratch::scratch("final_verdict_before_import");
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w("v.h", "extern const int v;\n");
    w(
        "m.cppm",
        "module;\n#include \"v.h\"\nexport module m;\nexport struct S { int x; };\n\
         export inline const S s = {__builtin_constant_p(v) ? 1 : 3};\n\
         export inline const int a[1] = {__builtin_constant_p(v) ? 1 : 3};\n\
         export inline const int n = __builtin_constant_p(v) ? 1 : 3;\n",
    );
    let define = "#include \"v.h\"\nconst int v = 4;\n";
    w("after.cpp", &format!("import m;\n{define}{READ_THREE}"));
    w("before.cpp", &format!("{define}import m;\n{READ_THREE}"));
    for level in LEVELS {
        let flags = ["-std=c++20", "-w", level];
        ok(&dir, &[&flags[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
        for (file, want) in [("after.cpp", three(3, 3, 3)), ("before.cpp", three(1, 1, 1))] {
            let args = ["-S", "-emit-llvm", "-o", "-", "-fmodule-file=m=m.pcm", file];
            let (ir, _) = ok(&dir, &[&flags[..], &args].concat());
            let all = data(&ir);
            let of_user = all.split("; ").filter(|v| v.starts_with("u_")).collect::<Vec<_>>();
            assert_eq!(of_user.join("; "), want, "{level} {file}");
        }
    }
}

/// The limits decide what is a constant, so what one compilation evaluated
/// is not used under other limits: a precompiled header is refused, and an
/// importer computes the constants of a module file and its declarations
/// again from the source the file holds. It gives what the text gives, not
/// some values of the writer's limits and some of its own. The verdict is
/// taken at the declaration then too: `n` is not constant though the
/// importer sees the later definition of `v`.
#[test]
fn a_file_written_under_other_limits() {
    let dir = scratch::scratch("final_verdict_file_limits");
    let user = "extern const int v = 4;\nint u_bound[bound];\n\
                int u_count[__builtin_constant_p(m) ? 6 : 7];\n\
                int run();\nint u_start = __builtin_constant_p(m) ? 6 : run();\n\
                int u_late = __builtin_constant_p(n) ? 6 : run();\nint u_agg = agg.y;\n\
                int u_elem = arr[1];\n";
    let default = "u_agg=global i32 3; u_bound=global [6 x i32] zeroinitializer; \
                   u_count=global [6 x i32] zeroinitializer; u_elem=global i32 3; \
                   u_late=global i32 0; u_start=global i32 6";
    let low_data = "u_agg=global i32 0; u_bound=global [7 x i32] zeroinitializer; \
                    u_count=global [7 x i32] zeroinitializer; u_elem=global i32 0; \
                    u_late=global i32 0; u_start=global i32 0";
    for (name, function, low, n) in LIMITS {
        let header = format!(
            "{function}\nextern \"C++\" extern const int v;\nstruct P {{ int x, y; }};\n\
             inline const int m = f({n});\n\
             constexpr int bound = __builtin_constant_p(m) ? 6 : 7;\n\
             inline const int n = v + 1;\n\
             inline const P agg = {{1, f({n})}};\ninline const int arr[2] = {{1, f({n})}};\n"
        );
        // A function of one line, as `export` is put before each.
        let unit = Unit { header, user };
        for level in LEVELS {
            let normal = ["-std=c++20", "-w", level];
            let lowered = ["-std=c++20", "-w", level, low];
            for (what, write, read, want) in [
                ("low, read with the default", &lowered[..], &normal[..], default),
                ("default, read with low", &normal, &lowered, low_data),
                ("default", &normal, &normal, default),
                ("low", &lowered, &lowered, low_data),
            ] {
                let same = write.len() == read.len();
                for (kind, got, notes) in file_kinds(&dir, &unit, write, read) {
                    let at = format!("{name} {level} written with {what}: {kind}");
                    assert_eq!(got, want, "{at}\n{notes}");
                    let replayed = "replayed 'm': it was evaluated with '-fconstexpr-steps=";
                    match kind {
                        "pch" => assert_eq!(
                            notes.contains("snapshot matches; restoring it"),
                            same,
                            "{at}: {notes}"
                        ),
                        "module" => assert_eq!(notes.contains(replayed), !same, "{at}: {notes}"),
                        "image" => {
                            assert_eq!(notes.contains(replayed), !same, "{at}: {notes}");
                            let restored = notes.contains("from its declaration image");
                            assert_eq!(restored, same, "{at}: {notes}");
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// The reference a tuple-like structured binding holds is not constant when
/// its initializer divides by zero, and `b` is 5000 at run time: the value
/// outside a constant context, as in clang 22 and 19.
#[test]
fn a_binding_is_no_constant_after_a_division_by_zero() {
    let dir = scratch::scratch("final_verdict_binding_value");
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w(
        "t.h",
        "namespace std { template <class T> struct tuple_size;\n\
         template <class T> struct tuple_size<const T> : tuple_size<T> {};\n\
         template <decltype(sizeof 0) I, class T> struct tuple_element;\n\
         template <decltype(sizeof 0) I, class T> struct tuple_element<I, const T> {\n\
           using type = const typename tuple_element<I, T>::type; }; }\n\
         struct T { int x; };\n\
         template <> struct std::tuple_size<T> { static constexpr int value = 2; };\n\
         template <decltype(sizeof 0) I> struct std::tuple_element<I, T> { using type = int; };\n\
         template <int I> constexpr int get(const T &) {\n\
           if constexpr (I == 0) return 7;\n\
           else return 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0; }\n\
         constexpr T t{1};\nconst auto &[a, b] = t;\n",
    );
    w("k.cpp", "#include \"t.h\"\nconstexpr int k = b;\n");
    w("run.cpp", "#include \"t.h\"\nint main() { return a == 7 && b == 5000 ? 6 : 5; }\n");
    for level in LEVELS {
        let flags = ["-std=c++20", "-w", level];
        let o = kiln(&dir, &[&flags[..], &["-fsyntax-only", "k.cpp"]].concat());
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success(), "{level}: accepted");
        assert!(err.contains("initializer of 'b' is not a constant expression"), "{level}: {err}");
        assert_eq!(exit(&dir, &[&flags[..], &["run.cpp"]].concat()), 6, "{level}");
    }
}

/// A structured binding's verdict is taken once the binding names it, so a
/// binding is usable in constant expressions by the next declaration as it
/// was before WP-5804. Per `-std=` (17, 20, 23, 26), accepted or rejected.
/// clang 22 says the same but for the bindings of an automatic tuple-like
/// object, which it rejects as clang 19 and g++ 14 do and g++ 16.1 accepts at
/// C++26, as kiln at every level.
#[test]
fn structured_bindings() {
    let dir = scratch::scratch("final_verdict_bindings");
    let prelude = "namespace std { template <class T> struct tuple_size;\n\
        template <decltype(sizeof 0) I, class T> struct tuple_element; }\n\
        struct X { template <decltype(sizeof 0) I> constexpr int get() const { return int(I) + 10; } };\n\
        template <> struct std::tuple_size<X> { static constexpr decltype(sizeof 0) value = 2; };\n\
        template <> struct std::tuple_size<const X> { static constexpr decltype(sizeof 0) value = 2; };\n\
        template <decltype(sizeof 0) I> struct std::tuple_element<I, X> { using type = int; };\n\
        template <decltype(sizeof 0) I> struct std::tuple_element<I, const X> { using type = const int; };\n\
        struct A { int a, b; };\ntypedef int R[2];\n";
    let uses = [
        "static_assert(c == 10 && d == 11);",
        "const int z = d + 1; static_assert(z == 12);",
        "static const int z = d + 1; extern int k[z];",
    ];
    let tuple = ("static constexpr X s{};", "X{}");
    let aggregate = ("static constexpr A s{10, 11};", "A{10, 11}");
    let array = ("static constexpr R s = {10, 11};", "s");
    let all = ["aaaa"; 3];
    let since_26 = ["rrra"; 3];
    // A member or element of a hidden object that is only `const`.
    let object = ["rrrr", "rrrr", "aaaa"];
    for ((constant, value), decl, want) in [
        (tuple, "const auto", all),
        (tuple, "static const auto", all),
        (tuple, "constexpr auto", since_26),
        (tuple, "static constexpr auto", since_26),
        (tuple, "const auto &", all),
        (tuple, "static const auto &", all),
        (aggregate, "const auto", object),
        (aggregate, "static const auto", object),
        (aggregate, "constexpr auto", since_26),
        (aggregate, "static constexpr auto", since_26),
        (aggregate, "const auto &", ["rrrr"; 3]),
        (aggregate, "static const auto &", all),
        (array, "const auto", object),
        (array, "static const auto", object),
        (array, "constexpr auto", since_26),
        (array, "static constexpr auto", since_26),
        (array, "const auto &", all),
        (array, "static const auto &", all),
    ] {
        for (use_, want) in uses.into_iter().zip(want) {
            let text = format!(
                "{prelude}{constant}\nvoid f() {{\n  {decl} [c, d] = {value};\n  {use_}\n}}\n"
            );
            std::fs::write(dir.join("a.cpp"), text).unwrap();
            for level in LEVELS {
                let got = ["-std=c++17", "-std=c++20", "-std=c++23", "-std=c++26"].map(|std| {
                    let o = kiln(&dir, &[std, level, "-w", "-fsyntax-only", "a.cpp"]);
                    if o.status.success() { 'a' } else { 'r' }
                });
                assert_eq!(String::from_iter(got), want, "{decl} = {value}; {use_} {level}");
            }
        }
    }
}
