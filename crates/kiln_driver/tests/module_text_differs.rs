//! WP-5893: one header text that a module and its importer expand to
//! different tokens of the same number (spec/modules.md §6).
//!
//! The programs of `tests/conformance/module.global.frag/text-differs-*`
//! print what each declaration means; here they are compiled against the
//! module file (a replay of its source) and against its declaration image,
//! at `-fclang-compat=19` and `22`, and the import is checked to be the one
//! meant. The tables below hold more such programs: [`runs`] compiles each
//! with the header in the module's fragment and in its purview, before and
//! after the import, links it and compares what both units print.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kiln(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .env("KILN_VERIFY_HELD_VARS", "1")
        .args(["-v", "-std=c++20", "--target=aarch64-unknown-linux-gnu"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code(), stderr)
}

/// Compiles `modules` and then each of `programs` against them, on both
/// routes and at both levels; every one must be accepted. (A module with a
/// global module fragment has no declaration image, and none is used after
/// other declarations: only `text-differs-helper-after-run.cpp` uses one.)
fn accepted(name: &str, modules: &[(&str, &str)], programs: &[&str]) {
    let dir = scratch(&format!("module-text-differs-{name}"));
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/module.global.frag");
    let mut bad = Vec::new();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            let mut args = vec![level.to_owned(), image.to_owned()];
            for (m, file) in modules {
                let file = src.join("Inputs").join(file);
                let pre = ["--precompile", file.to_str().unwrap(), "-o", &format!("{m}.pcm")]
                    .map(str::to_owned);
                let all: Vec<&str> = args.iter().chain(&pre).map(String::as_str).collect();
                let (code, err) = kiln(&dir, &all);
                assert_eq!(code, Some(0), "{level} {image} {m}:\n{err}");
                args.push(format!("-fmodule-file={m}={m}.pcm"));
            }
            for p in programs {
                let file = src.join(p);
                let mut all: Vec<&str> = args.iter().map(String::as_str).collect();
                all.extend(["-fsyntax-only", file.to_str().unwrap()]);
                let (code, err) = kiln(&dir, &all);
                if code != Some(0) {
                    bad.push(format!("{level} {image} {p}: rejected\n{err}"));
                }
                let uses = image == "-fkiln-bmi-image" && *p == "text-differs-helper-after-run.cpp";
                for (m, _) in modules {
                    let from_image =
                        err.contains(&format!("imported '{m}' from its declaration image"));
                    if from_image != uses {
                        bad.push(format!(
                            "{level} {image} {p}: '{m}' from its image: {from_image}"
                        ));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Another entity in each unit: internal linkage, another name, other
/// parameters. (Each program calls what only its own
/// expansion declares, or is run by the conformance corpus.)
#[test]
fn own_entities() {
    for (m, name) in [("td_own", "own"), ("td_helper", "helper"), ("td_name", "name")] {
        let programs =
            ["after", "before"].map(|order| format!("text-differs-{name}-{order}-run.cpp"));
        accepted(
            name,
            &[(m, &format!("{}.cppm", m.replace('_', "-")))],
            &[&programs[0], &programs[1]],
        );
    }
}

/// A description, a header, what the module and the importer declare or
/// define before it, an expression of each, and the two values.
type Program = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Writes `programs`, each header in a namespace of its own, as a module
/// (the headers in its global module fragment, or in its purview) and an
/// importer with the headers after or before the import. Runs them for
/// every kind of module file at both levels.
fn runs(name: &str, programs: &[Program]) {
    let dir = scratch(&format!("module-text-differs-{name}"));
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    let mut texts = [String::new(), String::new()];
    let (mut exports, mut uses, mut want) = (String::new(), String::new(), String::new());
    for (i, (what, header, module, importer, of_module, of_importer, values)) in
        programs.iter().enumerate()
    {
        write(&format!("h{i}.h"), &format!("{header}\n"));
        for (text, before) in texts.iter_mut().zip([module, importer]) {
            let _ = writeln!(text, "namespace p{i} {{\n{before}\n#include \"h{i}.h\"\n}}");
            for d in before.lines().filter_map(|l| l.strip_prefix("#define ")) {
                let _ = writeln!(text, "#undef {}", d.split(' ').next().unwrap());
            }
        }
        let _ =
            writeln!(exports, "export int m{i}() {{ using namespace p{i}; return {of_module}; }}");
        let _ = writeln!(
            uses,
            "{{ using namespace p{i}; printf(\"{what}: %d %d\\n\", m{i}(), (int)({of_importer})); }}"
        );
        let _ = writeln!(want, "{what}: {values}");
    }
    write("std.h", STD);
    let [module, importer] = texts.map(|t| format!("#include \"std.h\"\n{t}"));
    write("fragment.cppm", &format!("module;\n{module}export module m;\n{exports}"));
    write("purview.cppm", &format!("export module m;\n{module}{exports}"));
    let main = format!("extern \"C\" int printf(const char *, ...);\nint main() {{\n{uses}}}\n");
    write("after.cpp", &format!("import m;\n{importer}{main}"));
    write("before.cpp", &format!("{importer}import m;\n{main}"));
    let mut bad = Vec::new();
    each_program(&dir, &["fragment.cppm", "purview.cppm"], |of, got| {
        for (g, w) in got.lines().zip(want.lines()).filter(|(g, w)| g != w) {
            bad.push(format!("{of}: {g}, want {w}"));
        }
        assert_eq!(got.lines().count(), programs.len(), "{of}:\n{got}");
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Builds each of `modules` as `m`, and `after.cpp` and `before.cpp`, which
/// import it, at both levels and with each kind of module file; `check` has
/// what each program prints.
fn each_program(dir: &Path, modules: &[&str], mut check: impl FnMut(&str, &str)) {
    let run = |args: &[&[&str]]| {
        let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .env("KILN_VERIFY_HELD_VARS", "1")
            .args(["-std=c++20", "-w"])
            .args(args.concat())
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}:\n{}", String::from_utf8_lossy(&o.stderr));
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in [
            &["-fkiln-bmi-kind=1"][..],
            &["-fkiln-bmi-kind=2"],
            &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"],
        ] {
            for module in modules {
                run(&[&[level], kind, &["--precompile", module, "-o", "m.pcm"]]);
                run(&[&[level], kind, &["-c", module, "-o", "m.o"]]);
                for file in ["after.cpp", "before.cpp"] {
                    let link = ["-fmodule-file=m=m.pcm", file, "m.o", "-o", "program"];
                    run(&[&[level], kind, &link]);
                    let o = Command::new(dir.join("program")).output().unwrap();
                    let of = format!("{level} {kind:?} {module} {file}");
                    check(&of, &String::from_utf8_lossy(&o.stdout));
                }
            }
        }
    }
}

/// What has internal linkage, or uses it, is each unit's own.
const INTERNAL: &[Program] = &[
    (
        "internal through a template",
        "template <class T> T id(T t) { return t; }\n\
         static int f() { return id(V); }",
        "#define V 1",
        "#define V 2",
        "f()",
        "f()",
        "1 2",
    ),
    (
        "specialization for an internal class",
        "template <class T> struct tr { static constexpr int v = 0; };\n\
         namespace { struct S { char c[N]; }; }\n\
         template <> struct tr<S> { static constexpr int v = 1; };\n\
         static int f() { return (int)sizeof(S) + tr<S>::v; }",
        "#define N 1",
        "#define N 8",
        "f()",
        "f()",
        "2 9",
    ),
    (
        "unnamed type before the text",
        "static int f() { return (int)sizeof(T); }",
        "namespace { using T = char; }",
        "namespace { using T = long; }",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "constant before the text",
        "static int f() { return N; }",
        "const int N = 1;",
        "const int N = 8;",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "punctuator",
        "static int f() { return 5 TOK 3; }",
        "#define TOK +",
        "#define TOK -",
        "f()",
        "f()",
        "8 2",
    ),
    (
        "order of tokens",
        "static int f(int a, int b) { return E; }",
        "#define E a - b",
        "#define E b - a",
        "f(5,3)",
        "f(5,3)",
        "2 -2",
    ),
    (
        "constant and its user",
        "const int v = V;\n\
         static int g() { return v; }",
        "#define V 1",
        "#define V 2",
        "g()",
        "g()",
        "1 2",
    ),
    (
        "internal class member",
        "namespace { struct S { int a = V; }; }\n\
         static int f(S s) { return s.a; }",
        "#define V 1",
        "#define V 2",
        "f(S())",
        "f(S())",
        "1 2",
    ),
    (
        "nested unnamed namespace",
        "static int b() { return V; }\n\
         inline namespace q { namespace { int c() { return b(); } } }\n\
         static int d() { return c(); }",
        "#define V 1",
        "#define V 2",
        "d()",
        "d()",
        "1 2",
    ),
    (
        "declared and defined",
        "static int f();\n\
         static int f() { return V; }",
        "#define V 1",
        "#define V 2",
        "f()",
        "f()",
        "1 2",
    ),
    (
        "static assertion",
        "namespace { struct S { char c[N]; }; }\n\
         static_assert(sizeof(S) == N);\n\
         static int f() { return (int)sizeof(S); }",
        "#define N 1",
        "#define N 8",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "exception specification",
        "static int f() noexcept(NE) { return noexcept(f()); }",
        "#define NE true",
        "#define NE false",
        "f()",
        "f()",
        "1 0",
    ),
    (
        "internal of each kind",
        r#"static int f(int x = V) { return x; }
static const int sc = V;
static int arr[V];
extern "C" { static int cf() { return V; } }"#,
        "#define V 1",
        "#define V 2",
        "f() + sc + (int)sizeof(arr) + cf()",
        "f() + sc + (int)sizeof(arr) + cf()",
        "7 14",
    ),
    (
        "alias of an internal class",
        "typedef struct { int a; } TS;\n\
         using U = S;\n\
         static int f() { return (int)sizeof(U); }",
        "namespace { struct S { char c[1]; }; }",
        "namespace { struct S { char c[8]; }; }",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "namespace alias",
        "namespace a { inline int g() { return 1; } }\n\
         namespace b { inline int g() { return 2; } }\n\
         namespace al = NS;\n\
         static int f() { return al::g(); }",
        "#define NS a",
        "#define NS b",
        "f()",
        "f()",
        "1 2",
    ),
    (
        "alias template",
        "template <class T> struct A { char c[1]; };\n\
         template <class T> struct B { char c[8]; };\n\
         template <class T> using Al = X<T>;\n\
         static int f() { return (int)sizeof(Al<int>); }",
        "#define X A",
        "#define X B",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "declared before its user",
        "static int f();\n\
         static int g() { return f(); }\n\
         static int f() { return V; }",
        "#define V 1",
        "#define V 2",
        "g()",
        "g()",
        "1 2",
    ),
    (
        "internal template",
        "static int f() { return V; }\n\
         template <class T> static int t(T) { return f(); }\n\
         static int g() { return t(0); }",
        "#define V 1",
        "#define V 2",
        "g()",
        "g()",
        "1 2",
    ),
    (
        "internal with C linkage",
        r#"extern "C" { static int f() { return V; } }
static int g() { return f(); }"#,
        "#define V 1",
        "#define V 2",
        "g()",
        "g()",
        "1 2",
    ),
    (
        "anonymous union",
        "static struct { int a; } s = { V };\n\
         static union { int u1; };\n\
         static int f() { int r = s.a * 100 + u1 * 10; u1 = V; return r + u1; }",
        "#define V 1",
        "#define V 2",
        "f()",
        "f()",
        "101 202",
    ),
    (
        "using-directive",
        "namespace a { inline int g() { return 1; } }\n\
         namespace b { inline int g() { return 2; } }\n\
         using namespace NS;",
        "#define NS a",
        "#define NS b",
        "g()",
        "g()",
        "1 2",
    ),
    (
        "using-declaration",
        "namespace a { inline int g() { return 1; } }\n\
         namespace b { inline int g() { return 2; } }\n\
         using NS::g;\n\
         static int f() { return g(); }",
        "#define NS a",
        "#define NS b",
        "f()",
        "f()",
        "1 2",
    ),
    (
        "using-declaration of a class",
        "namespace a { struct T { char c[1]; }; }\n\
         namespace b { struct T { char c[8]; }; }\n\
         using NS::T;\n\
         static int f() { return (int)sizeof(T); }",
        "#define NS a",
        "#define NS b",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "name qualified by a namespace with a using-directive",
        "namespace a { inline int g() { return 1; } }\n\
         namespace b { inline int g() { return 2; } }\n\
         namespace q { inline namespace v { using namespace NS; } }\n\
         static int f() { return q::g(); }",
        "#define NS a",
        "#define NS b",
        "f()",
        "f()",
        "1 2",
    ),
];

/// Another name, other parameters or constraints: another entity.
const NAMES_AND_OVERLOADS: &[Program] = &[
    (
        "name and a template",
        "template <class T> struct X { T t; };\n\
         inline int NAME() { X<int> x = {V}; return x.t; }",
        "#define NAME a\n\
         #define V 1",
        "#define NAME b\n\
         #define V 2",
        "a()",
        "b()",
        "1 2",
    ),
    (
        "parameter and a template",
        "template <class T> struct X { T t; };\n\
         inline int f(TY, X<int> *) { return V; }",
        "#define TY char\n\
         #define V 1",
        "#define TY long\n\
         #define V 2",
        "f((char)0,0)",
        "f(0L,0)",
        "1 2",
    ),
    (
        "overload with a default argument",
        "inline int f(TY, int x = 0) { return V + x; }",
        "#define TY char\n\
         #define V 1",
        "#define TY long\n\
         #define V 2",
        "f((char)0)",
        "f(0L)",
        "1 2",
    ),
    (
        "enable_if and a default argument",
        "template <bool B, class T = void> struct en {};\n\
         template <class T> struct en<true, T> { using type = T; };\n\
         template <class T, typename en<sizeof(T) == N, int>::type = 0> int f(T) { return N; }",
        "#define N 1",
        "#define N 8",
        "f('a')",
        "f(0L)",
        "1 8",
    ),
    (
        "parenthesized name",
        "inline int (f)(TY) { return V; }",
        "#define TY char\n\
         #define V 1",
        "#define TY long\n\
         #define V 2",
        "f((char)0)",
        "f(0L)",
        "1 2",
    ),
    (
        "constrained template declared first",
        "template <class T> requires (sizeof(T) == N) int f(T);\n\
         template <class T> requires (sizeof(T) == N) int f(T) { return N; }",
        "#define N 1",
        "#define N 8",
        "f('a')",
        "f(0L)",
        "1 8",
    ),
    (
        "overload template declared first",
        "template <class T> int f(T, TY);\n\
         template <class T> int f(T, TY) { return V; }",
        "#define TY char\n\
         #define V 1",
        "#define TY long\n\
         #define V 2",
        "f(0,(char)0)",
        "f(0,0L)",
        "1 2",
    ),
    (
        "member named as an overload",
        "inline int size(TY, int x = 0) { return x; }\n\
         struct Box { int size; };\n\
         static int f() { return Box{3}.size + V; }",
        "#define TY char\n\
         #define V 1",
        "#define TY long\n\
         #define V 2",
        "f()",
        "f()",
        "4 5",
    ),
    (
        "internal naming a shared body",
        "inline int base_fn(int n) { return n + 0 * LOG; }\n\
         static int f() { return base_fn(0) + V; }",
        "#define LOG 0\n\
         #define V 1",
        "#define LOG 1\n\
         #define V 2",
        "f()",
        "f()",
        "1 2",
    ),
    (
        "name with a shared body",
        "inline int base_fn() { return LOG; }\n\
         inline int NAME() { return base_fn() * 0 + V; }",
        "#define LOG 0\n\
         #define V 1\n\
         #define NAME get_a",
        "#define LOG 1\n\
         #define V 2\n\
         #define NAME get_b",
        "get_a()",
        "get_b()",
        "1 2",
    ),
    (
        "operator",
        "struct P { int v; };\n\
         inline int operator OP(P a, P b) { return a.v * 10 + b.v; }",
        "#define OP +",
        "#define OP -",
        "P{1} + P{2}",
        "P{3} - P{4}",
        "12 34",
    ),
    (
        "literal operator",
        "inline int OPN(unsigned long long v) { return (int)v; }",
        r#"#define OPN operator""_a"#,
        r#"#define OPN operator""_b"#,
        "1_a",
        "2_b",
        "1 2",
    ),
    (
        "enumerators",
        "enum { NAME = V };",
        "#define NAME n1\n\
         #define V 1",
        "#define NAME n2\n\
         #define V 2",
        "n1",
        "n2",
        "1 2",
    ),
    (
        "constraint",
        "template <class T> requires (sizeof(T) == N) int f(T) { return N; }",
        "#define N 1",
        "#define N 8",
        "f('a')",
        "f(0L)",
        "1 8",
    ),
];

/// Specializations and members of what the two share, and definitions of
/// one entity, which are merged.
const SPECIALIZATIONS_AND_MERGES: &[Program] = &[
    (
        "inline namespace",
        "namespace lib { inline namespace VER { inline int f(int) { return 1; } } }",
        "#define VER v1",
        "#define VER v2",
        "lib::f(0)",
        "lib::v2::f(0)",
        "1 1",
    ),
    (
        "explicit specialization",
        "template <class T> struct is_known { static constexpr int value = -1; };\n\
         template <> struct is_known<TY> { static constexpr int value = sizeof(TY); };",
        "#define TY int",
        "#define TY long",
        "is_known<int>::value",
        "is_known<long>::value",
        "4 8",
    ),
    (
        "member defined outside its class",
        "struct A { static int a(); static int b(); };\n\
         inline int A::NAME() { return V; }",
        "#define NAME a\n\
         #define V 1",
        "#define NAME b\n\
         #define V 2",
        "A::a()",
        "A::b()",
        "1 2",
    ),
    (
        "structured binding",
        "struct P { int a, b; };\n\
         static auto [x, y] = P{V, 5};",
        "#define V 1",
        "#define V 2",
        "x",
        "x",
        "1 2",
    ),
    (
        "partial specialization",
        "template <class T> struct S { static constexpr int v = 0; };\n\
         template <class T> requires (sizeof(T) == N) struct S<T*> { static constexpr int v = N; };",
        "#define N 1",
        "#define N 8",
        "S<char*>::v",
        "S<long*>::v",
        "1 8",
    ),
    (
        "variable partial specialization",
        "template <class T> constexpr int S = 0;\n\
         template <class T> requires (sizeof(T) == N) constexpr int S<T*> = N;",
        "#define N 1",
        "#define N 8",
        "S<char*>",
        "S<long*>",
        "1 8",
    ),
    (
        "constexpr in one unit",
        "template <class T> CX int f(T) { return 3; }",
        "#define CX constexpr",
        "#define CX inline",
        "f(0)",
        "f(0)",
        "3 3",
    ),
    (
        "shared function with a default argument",
        "inline int f(int x = V) { return x; }",
        "#define V 1",
        "#define V 2",
        "f(1)",
        "f(2)",
        "1 2",
    ),
    (
        "shared class",
        "struct Q { int a VV; int g() { return a; } };\n\
         inline int f() { return 1 * W; }",
        "#define VV = 1\n\
         #define W 1",
        "#define VV = 2\n\
         #define W 2",
        "Q().g() > 0",
        "Q().g() > 0",
        "1 1",
    ),
    (
        "shared entities",
        "enum E { e0 = V };\n\
         inline int iv = V;\n\
         template <class T> int t(T) { return V; }\n\
         template <class T> struct K { int k = V; };\n\
         template <class T> concept Co = sizeof(T) >= V;\n\
         using AA = int;",
        "#define V 1",
        "#define V 2",
        "Co<int> && iv > 0 && t(0) > 0 && K<int>().k > 0",
        "Co<int> && iv > 0 && t(0) > 0 && K<int>().k > 0 && e0 > 0",
        "1 1",
    ),
    (
        "structured binding and its user",
        "struct P { int a, b; };\n\
         static auto [x, y] = P{V, 5};\n\
         inline int NAME() { return x; }",
        "#define V 1\n\
         #define NAME a1",
        "#define V 2\n\
         #define NAME a2",
        "a1()",
        "a2()",
        "1 2",
    ),
    (
        "definitions merged",
        "template <class T> struct A { int m(); static int s; };\n\
         template <class T> int A<T>::m() { return V; }\n\
         template <class T> int A<T>::s = 1;\n\
         template <class T> A(T) -> A<T>;\n\
         template <class T = int> struct Da;\n\
         template <class T> struct Da { };\n\
         inline int g(int = 3);\n\
         inline int g(int x) { return x; }\n\
         int del() = delete;",
        "#define V 1",
        "#define V 1 * 1",
        "A<int>().m() + A<int>::s + g()",
        "A<int>().m() + A<int>::s + g() + (int)sizeof(Da<>)",
        "5 6",
    ),
    (
        "token count",
        "inline int f() { return V; }",
        "#define V 1",
        "#define V 1 + 0",
        "f()",
        "f()",
        "1 1",
    ),
    (
        "friend",
        "struct S { friend int fr(S) { return 3; } int a = V; };\n\
         static int f() { return fr(S()) * 10 + S().a; }",
        "#define V 1",
        "#define V 1 + 0",
        "f()",
        "f()",
        "31 31",
    ),
    (
        "declarators of a merged definition",
        "typedef struct T { int a; } TT;\n\
         static struct U { int b; } u1;\n\
         enum E { e1, e2 } ;\n\
         typedef enum Q { q1, q2 } QQ;\n\
         static int f() { TT t = { V }; T w = t; u1.b = V; QQ q = q2; return t.a + w.a + u1.b + q; }",
        "#define V 1",
        "#define V 2",
        "f()",
        "f()",
        "4 7",
    ),
    (
        "attributes of a merged definition",
        "struct T { int a; int VAR; } __attribute__((aligned(16)));\n\
         typedef struct W { int a; int VAR; } WW;\n\
         template <class T> struct P;\n\
         typedef P<int> PI;\n\
         template <class T> struct __attribute__((__preferred_name__(PI))) P { T VAR; };\n\
         static int f() { WW t = { V }; return t.a + (int)(alignof(T) + sizeof(PI) - 4); }",
        "#define VAR b\n\
         #define V 1",
        "#define VAR c\n\
         #define V 2",
        "f()",
        "f()",
        "17 18",
    ),
    (
        "variables of merged bodies",
        "inline int g() {\n\
           static int n = V;\n\
           struct L { int h() { int x = 2; return x; } };\n\
           int a[2] = { 1, 2 }, s = 0;\n\
           for (int i : a) s += i;\n\
           auto [p, q] = a;\n\
           if (int c = L().h()) s += c;\n\
           auto l = [k = p + q] { int z = k; return z; };\n\
           return s + l() + n;\n\
         }\n\
         struct M { int m() { int y = V; return y; } static int t(); };\n\
         inline int M::t() { int w = V; return w; }\n\
         template <class T> inline T tg(T v) { static T r = V; return r + v; }\n\
         static int f() { return g() * 1000 + M().m() * 100 + M::t() * 10 + tg(1); }",
        "#define V 1",
        "#define V 1 + 0",
        "f()",
        "f()",
        "9112 9112",
    ),
];

/// The same tokens, but a name among them is something else in each unit:
/// two entities, or two declarations of one that add something else.
const NAMES_THAT_DIFFER: &[Program] = &[
    ("typedef", "typedef T U;", "typedef char T;", "typedef long T;", "sizeof(U)", "sizeof(U)", "1 8"),
    ("alias", "using U = T;", "typedef char T;", "typedef long T;", "sizeof(U)", "sizeof(U)", "1 8"),
    (
        "parameter",
        "inline int f(T) { return sizeof(T); }",
        "typedef char T;",
        "typedef long T;",
        "f(T())",
        "f(T())",
        "1 8",
    ),
    (
        "parameter of a template",
        "template <class V> int f(V, T) { return sizeof(T); }",
        "typedef char T;",
        "typedef long T;",
        "f(1, T())",
        "f(1, T())",
        "1 8",
    ),
    (
        "bound of an array",
        "inline int f(int (&a)[sizeof(T)]) { return sizeof a / 4; }",
        "typedef char T;",
        "typedef long T;",
        "[] { int a[sizeof(T)]; return f(a); }()",
        "[] { int a[sizeof(T)]; return f(a); }()",
        "1 8",
    ),
    (
        "class of a using-declaration",
        "using C::X; typedef X U;",
        "namespace na { struct X { char c[1]; }; } namespace C = na;",
        "namespace nb { struct X { char c[8]; }; } namespace C = nb;",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "function of a using-declaration",
        "using C::f;",
        "namespace na { inline int f() { return 1; } } namespace C = na;",
        "namespace nb { inline int f() { return 8; } } namespace C = nb;",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "namespace of a using-directive",
        "using namespace C;",
        "namespace na { inline int f() { return 1; } } namespace C = na;",
        "namespace nb { inline int f() { return 8; } } namespace C = nb;",
        "f()",
        "f()",
        "1 8",
    ),
    (
        "namespace of a directive before the text",
        "typedef T U;",
        "namespace na { typedef char T; } namespace nb { typedef long T; } using namespace na;",
        "namespace na { typedef char T; } namespace nb { typedef long T; } using namespace nb;",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "name of an inner namespace",
        "namespace q { typedef T U; }",
        "typedef char T; namespace q {}",
        "typedef char T; namespace q { typedef long T; }",
        "sizeof(q::U)",
        "sizeof(q::U)",
        "1 8",
    ),
    (
        "name of an inline namespace",
        "namespace q { typedef T U; }",
        "typedef char T; namespace q { inline namespace w {} }",
        "typedef char T; namespace q { inline namespace w { typedef long T; } }",
        "sizeof(q::U)",
        "sizeof(q::U)",
        "1 8",
    ),
    (
        "overload before the text",
        "typedef decltype(g(1)) U;",
        "char g(...);",
        "char g(...); long g(int);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "default argument before the text",
        "typedef decltype(g(1)) U;",
        "char g(long); long g(int, int);",
        "char g(long); long g(int, int = 1);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "default argument",
        "int f(int = sizeof(T)); inline int g() { typedef T U; return sizeof(U); }",
        "typedef char T;",
        "typedef long T;",
        "sizeof(T) + 0 * sizeof(f())",
        "sizeof(T) + 0 * sizeof(f())",
        "1 8",
    ),
    (
        "specialization before the text",
        "typedef char U[X<int>::v];",
        "template <class V> struct X { static constexpr int v = 1; };",
        "template <class V> struct X { static constexpr int v = 1; };\n\
         template <> struct X<int> { static constexpr int v = 8; };",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "partial specialization",
        "template <class A> struct Y<A, T> { static constexpr int v = sizeof(T); };",
        "typedef char T; template <class A, class B> struct Y;",
        "typedef long T; template <class A, class B> struct Y;",
        "Y<int, T>::v",
        "Y<int, T>::v",
        "1 8",
    ),
    (
        "explicit instantiation",
        "template <class V> int f(V) { return sizeof(V); }\n\
         extern template int f(T); template int f(T);",
        "typedef char T;",
        "typedef long T;",
        "f(T())",
        "f(T())",
        "1 8",
    ),
    (
        "member function",
        "inline int M::f(T) { return sizeof(T); }",
        "typedef char T; struct M { int f(char); int f(long); };",
        "typedef long T; struct M { int f(char); int f(long); };",
        "M().f(T())",
        "M().f(T())",
        "1 8",
    ),
    (
        "class that is not complete",
        "typedef decltype(g<S>(0)) U;",
        "struct S;\n\
         template <class V> char g(...); template <class V, int = sizeof(V)> long g(int);",
        "struct S { int i; };\n\
         template <class V> char g(...); template <class V, int = sizeof(V)> long g(int);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
];

/// The same, but what differs is looked up without its name among the
/// tokens (the list of spec/modules.md §6).
const NAMES_WITHOUT_A_TOKEN: &[Program] = &[
    (
        "binary operator",
        "typedef decltype(s + s) U;",
        "struct S {}; extern S s; template <class X> char operator+(X, X);",
        "struct S {}; extern S s; template <class X> char operator+(X, X); long operator+(S, S);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "comma",
        "typedef decltype((s, s)) U;",
        "struct S {}; extern S s; template <class X> char operator,(X, X);",
        "struct S {}; extern S s; template <class X> char operator,(X, X); long operator,(S, S);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "unary operator",
        "typedef decltype(&s) U;",
        "struct S {}; extern S s; template <class X> char operator&(X);",
        "struct S {}; extern S s; template <class X> char operator&(X); long operator&(S);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "operator== for !=",
        "typedef char U[noexcept(s != s) ? 1 : 8];",
        "struct S {}; extern S s; template <class X> bool operator!=(X, X) noexcept;",
        "struct S {}; extern S s; template <class X> bool operator!=(X, X) noexcept;\n\
         bool operator==(S, S);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "operator<=> for <",
        "typedef char U[noexcept(s < s) ? 1 : 8];",
        "struct S {}; extern S s; template <class X> bool operator<(X, X) noexcept;",
        "struct S {}; extern S s; template <class X> bool operator<(X, X) noexcept;\n\
         int operator<=>(S, S);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "literal operator",
        "typedef decltype(1_x) U; typedef decltype('a'_y) V; typedef decltype(\"a\"_z) W;",
        "namespace na { char operator\"\"_x(unsigned long long); char operator\"\"_y(char);\n\
         char operator\"\"_z(const char *, decltype(sizeof 0)); } using namespace na;",
        "namespace nb { long operator\"\"_x(unsigned long long); long operator\"\"_y(char);\n\
         long operator\"\"_z(const char *, decltype(sizeof 0)); } using namespace nb;",
        "sizeof(U) + sizeof(V) + sizeof(W)",
        "sizeof(U) + sizeof(V) + sizeof(W)",
        "3 24",
    ),
    (
        "range of a for statement",
        "typedef char U[([] { int n = 0; for (auto x : R()) n += sizeof x; return n; }())];",
        "struct R {}; constexpr char a[8] = {}; constexpr long b[8] = {};\n\
         template <class X> constexpr const char *begin(X) { return a; }\n\
         template <class X> constexpr const char *end(X) { return a + 1; }",
        "struct R {}; constexpr char a[8] = {}; constexpr long b[8] = {};\n\
         template <class X> constexpr const char *begin(X) { return a; }\n\
         template <class X> constexpr const char *end(X) { return a + 1; }\n\
         constexpr const long *begin(R) { return b; } constexpr const long *end(R) { return b + 1; }",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "structured binding",
        "typedef char U[([] { auto [x] = B(); return x; }())];",
        "template <int, class X> constexpr int get(X) { return 1; }",
        "template <int, class X> constexpr int get(X) { return 1; }\n\
         template <int> constexpr int get(B) { return 8; }",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "class of typeid",
        "typedef decltype(g(typeid(int))) U;",
        "char g(...);",
        "char g(...); long g(const std::type_info &);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
    (
        "class of a braced list",
        "typedef decltype(g({1, 2})) U;",
        "template <class X> char g(std::initializer_list<X>);",
        "template <class X> char g(std::initializer_list<X>); long g(std::initializer_list<int>);",
        "sizeof(U)",
        "sizeof(U)",
        "1 8",
    ),
];

/// Asks whether `V` is a complete class: each unit has its own answer.
macro_rules! asked {
    ($rest:literal) => {
        (concat!("struct S; ", asked!(), $rest), concat!("struct S { int i; }; ", asked!(), $rest))
    };
    () => {
        "typedef S A; template <class V> constexpr char g(...) { return 1; }\n\
         template <class V, int = sizeof(V)> constexpr long g(int) { return 8; }\n"
    };
}

/// A description, a header, what both units declare before it, and an
/// expression, which is 1 in the module and 8 in the importer.
type Asks = (&'static str, &'static str, (&'static str, &'static str), &'static str);

/// Each unit names the same declarations, but the class `S` is complete in
/// the importer only: a declaration that asks may mean two things. What
/// asks, here or in a template that is named.
const ASKS: &[Asks] = &[
    ("alias template", "typedef AA<A> U;", asked!("template <class V> using AA = decltype(g<V>(0));"), "sizeof(U)"),
    ("alias of an alias", "typedef BB<A> U;", asked!("template <class V> using AA = decltype(g<V>(0)); template <class V> using BB = AA<V>;"), "sizeof(U)"),
    ("parameter that is an alias", "inline int over(AA<A>) { return sizeof(AA<A>); }", asked!("template <class V> using AA = decltype(g<V>(0));"), "over(AA<A>())"),
    ("alias that is an argument", "typedef TT<AA, A> U;", asked!("template <class V> using AA = decltype(g<V>(0)); template <template <class> class T, class V> using TT = T<V>;"), "sizeof(U)"),
    ("member alias", "typedef HM::MA<A> U;", asked!("struct HM { int f() { return 0; } template <class V> using MA = decltype(g<V>(0)); };"), "sizeof(U)"),
    ("alias of a using-declaration", "namespace k { using q::AA; } typedef k::AA<A> U;", asked!("namespace q { template <class V> using AA = decltype(g<V>(0)); }"), "sizeof(U)"),
    ("default template argument", "typedef W<A> U;", asked!("template <class V, class R = decltype(g<V>(0))> struct W { R r; };"), "sizeof(U)"),
    ("default argument of a member template", "typedef HW::W<A> U;", asked!("struct HW { template <class V, class R = decltype(g<V>(0))> struct W { R r; }; };"), "sizeof(U)"),
    ("function template as an argument", "typedef F<ft<A>> U;", asked!("template <class V> decltype(g<V>(0)) ft(); template <char (*P)()> constexpr int k(int) { return 1; } template <long (*P)()> constexpr int k(int) { return 8; } template <int N> struct I { char c[N]; }; template <auto P> struct F { char c[sizeof(P())]; };"), "sizeof(U)"),
    ("default argument", "int dn(int i = sizeof(g<A>(0)));", asked!(""), "(sizeof(g<A>(0)) + 0 * sizeof(dn()))"),
    ("class object as a bound", "typedef char U[cv];", asked!("struct CV { constexpr operator int() const { return 1; }\ntemplate <class T, class U = S, int = sizeof(U)> requires (sizeof(T) == 8) constexpr operator T() const { return 8; } }; constexpr CV cv{};"), "sizeof(U)"),
    ("exception specification", "typedef int (*U)() noexcept(sizeof(g<A>(0)) == 1);", asked!(""), "(noexcept(U()()) ? 1 : 8)"),
    ("constrained parameter", "inline int ca(Big auto) { return 1; } typedef AA<A> U;", asked!("template <class V> concept Big = sizeof(V) > 2; template <class V> using AA = decltype(g<V>(0));"), "sizeof(U)"),
    ("sizeof in a bound", "typedef char U[sizeof(g<A>(0))];", asked!(""), "sizeof(U)"),
    ("call in a bound", "typedef char U[(int)g<A>(0)];", asked!(""), "sizeof(U)"),
    ("call in a template argument", "typedef I<g<A>(0)> U;", asked!("template <int N> struct I { char c[N]; };"), "sizeof(U)"),
    ("__typeof__", "typedef __typeof__(g<A>(0)) U;", asked!(""), "sizeof(U)"),
    ("__decltype", "typedef __decltype(g<A>(0)) U;", asked!(""), "sizeof(U)"),
    ("__alignof__", "typedef char U[__alignof__(decltype(g<A>(0)))];", asked!(""), "sizeof(U)"),
    ("alignof of an alias", "typedef char U[alignof(AA<A>)];", asked!("template <class V> using AA = decltype(g<V>(0));"), "sizeof(U)"),
    ("__builtin_constant_p", "typedef char U[__builtin_constant_p(sizeof(g<A>(0)) == 8 ? 1 : *(int *)0) ? 8 : 1];", asked!(""), "(sizeof(g<A>(0)) + 0 * sizeof(U))"),
    ("__is_same", "typedef I<__is_same(AA<A>, long)> U;", asked!("template <class V> using AA = decltype(g<V>(0)); template <bool B> struct I { char c[1]; }; template <> struct I<true> { char c[8]; };"), "sizeof(U)"),
    ("__underlying_type", "typedef __underlying_type(E<AA<A>>::T) U;", asked!("template <class V> using AA = decltype(g<V>(0)); template <class X> struct E { enum T : X {}; };"), "sizeof(U)"),
    ("__datasizeof", "typedef char U[__datasizeof(g<A>(0))];", asked!(""), "sizeof(U)"),
    ("noexcept of a function", "inline int ne() noexcept(sizeof(g<A>(0)) == 1);", asked!(""), "(sizeof(g<A>(0)) + 0 * sizeof(ne()))"),
    ("alignas", "struct alignas(sizeof(g<A>(0))) Al; typedef decltype(g<A>(0)) U;", asked!(""), "sizeof(U)"),
    ("requires", "typedef I<requires { typename AA<A>; requires sizeof(AA<A>) == 8; }> U;", asked!("template <class V> using AA = decltype(g<V>(0)); template <bool B> struct I { char c[1]; }; template <> struct I<true> { char c[8]; };"), "sizeof(U)"),
    ("function of an explicit specialization", "template <> inline int s<A>(AA<A>) { return sizeof(AA<A>); }", asked!("template <class V> using AA = decltype(g<V>(0)); template <class V> int s(char); template <class V> int s(long);"), "s<A>(AA<A>())"),
];

/// What the programs above use of the library.
const STD: &str = "
namespace std {
class type_info { public: virtual ~type_info(); };
template <class E> class initializer_list { const E *b; decltype(sizeof 0) n; };
template <class T> struct tuple_size;
template <int I, class T> struct tuple_element;
}
struct B {};
template <> struct std::tuple_size<B> { static constexpr int value = 1; };
template <> struct std::tuple_element<0, B> { using type = int; };
";

#[test]
fn internal() {
    runs("internal", INTERNAL);
}

#[test]
fn a_declaration_that_asks() {
    let programs: Vec<Program> = ASKS
        .iter()
        .map(|&(what, header, (module, importer), e)| {
            (what, header, module, importer, e, e, "1 8")
        })
        .collect();
    runs("asks", &programs);
}

#[test]
fn names_that_differ() {
    runs("mean", NAMES_THAT_DIFFER);
}

#[test]
fn names_without_a_token() {
    runs("token", NAMES_WITHOUT_A_TOKEN);
}

#[test]
fn names_and_overloads() {
    runs("names", NAMES_AND_OVERLOADS);
}

#[test]
fn specializations_and_merges() {
    runs("merges", SPECIALIZATIONS_AND_MERGES);
}

/// The same entity in each unit, with another body: no redefinition of it
/// or of its default arguments.
#[test]
fn shared_entities() {
    for (m, name) in [("td_shared", "shared"), ("td_assert", "ndebug")] {
        let [a, b] = ["a", "b"].map(|u| format!("{m}_{u}"));
        let [file_a, file_b] = [&a, &b].map(|u| format!("{}.cppm", u.replace('_', "-")));
        let [after, before, modules] = ["after", "before", "modules"]
            .map(|order| format!("text-differs-{name}-{order}-run.cpp"));
        accepted(name, &[(&a, &file_a)], &[&after, &before]);
        accepted(&format!("{name}-modules"), &[(&a, &file_a), (&b, &file_b)], &[&modules]);
    }
}

/// An internal declaration of a header unit gives way to the importer's own
/// of that name before the import.
#[test]
fn a_header_unit_and_an_earlier_constant() {
    let dir = scratch("module-text-differs-header-unit");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "const int v = VALUE;\nstatic constexpr int f() { return VALUE; }\n\
         namespace n { struct S { }; static constexpr int g(S) { return VALUE; } }\n",
    );
    let (code, err) =
        kiln(&dir, &["-DVALUE=1", "-xc++-user-header", "--precompile", "h.h", "-o", "h.pcm"]);
    assert_eq!(code, Some(0), "{err}");
    for value in ["2", "(2)"] {
        write(
            "u.cpp",
            &format!(
                "#define VALUE {value}\n#include \"h.h\"\nimport \"h.h\";\n\
                 static_assert(v == 2 && ::v == 2 && f() == 2 && ::f() == 2);\n\
                 static_assert(n::g({{}}) == 2 && g(n::S{{}}) == 2);\n"
            ),
        );
        let (code, err) = kiln(&dir, &["-fmodule-file=h.pcm", "-fsyntax-only", "u.cpp"]);
        assert_eq!(code, Some(0), "{value}:\n{err}");
    }
}

/// A text with a header unit's tokens, whose class `S` is complete in one of
/// the two only: what has internal linkage, and an overload, is the
/// importer's own, whichever comes first. The unit's own answers stay.
#[test]
fn a_header_unit_and_its_text() {
    let dir = scratch("module-text-differs-header-text");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "g.h",
        "#pragma once\ntemplate <class V> constexpr char g(...) { return 1; }\n\
         template <class V, int = sizeof(V)> constexpr long g(int) { return 8; }\n\
         template <class V> using AA = decltype(g<V>(0));\n",
    );
    write(
        "h.h",
        "const int n = sizeof(g<A>(0));\nstatic int f() { return sizeof(g<A>(0)); }\n\
         inline int over(AA<A>) { return sizeof(AA<A>); }\nstatic int same() { return 3; }\n",
    );
    let sum = "n + 10 * f() + 100 * over(AA<A>()) + 1000 * same()";
    write(
        "u.h",
        &format!(
            "struct S; typedef S A;\n#include \"g.h\"\n#include \"h.h\"\n\
             inline int of_unit() {{ return {sum}; }}\n"
        ),
    );
    let main = format!(
        "extern \"C\" int printf(const char *, ...);\n\
         int main() {{ printf(\"%d %d\\n\", of_unit(), {sum}); }}\n"
    );
    let text = "struct S { int i; }; typedef S A;\n#include \"g.h\"\n#include \"h.h\"\n";
    write("after.cpp", &format!("import \"u.h\";\n{text}{main}"));
    write("before.cpp", &format!("{text}import \"u.h\";\n{main}"));
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2"] {
            let run = |args: &[&str]| {
                let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                    .args(["-std=c++20", "-w", level, kind])
                    .args(args)
                    .current_dir(&dir)
                    .output()
                    .unwrap();
                assert!(o.status.success(), "{args:?}:\n{}", String::from_utf8_lossy(&o.stderr));
            };
            run(&["-xc++-user-header", "--precompile", "u.h", "-o", "u.pcm"]);
            for file in ["after.cpp", "before.cpp"] {
                run(&["-fmodule-file=u.pcm", file, "-o", "program"]);
                let o = Command::new(dir.join("program")).output().unwrap();
                let got = String::from_utf8_lossy(&o.stdout).into_owned();
                assert_eq!(got, "3111 3888\n", "{level} {kind} {file}");
            }
        }
    }
}

/// Where one entity has other tokens in the importer, as many or not, the
/// importer's own text after the import is told so: not what is another
/// entity, nor what comes before the import.
#[test]
fn the_importer_is_told() {
    let dir = scratch("module-text-differs-warning");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "inline int defined() { return VALUE; }\n\
         static int own() { return VALUE; }\n\
         struct S { int a; };\n\
         inline S operator+(S, S) { return S{VALUE}; }\n",
    );
    write(
        "m.cppm",
        "module;\n#define VALUE 1\n#include \"h.h\"\nexport module m;\n\
         export int from_module() { return defined() + own(); }\n",
    );
    let text = "#define VALUE 2\n#include \"h.h\"\n";
    let use_ = "int use = defined() + own() + from_module();\n";
    write("after.cpp", &format!("import m;\n{text}{use_}"));
    write("longer.cpp", &format!("import m;\n#define VALUE (2)\n#include \"h.h\"\n{use_}"));
    write("before.cpp", &format!("{text}import m;\n{use_}"));
    write("same.cpp", &format!("import m;\n#define VALUE 1\n#include \"h.h\"\n{use_}"));
    let warnings = [("1:1", "defined"), ("4:1", "operator+")].map(|(at, name)| {
        format!(
            "h.h:{at}: warning: '{name}' has different tokens here than in module m; it is one \
             entity with two definitions [-Wmodule-text-mismatch]"
        )
    });
    let (code, err) = kiln(&dir, &["--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(code, Some(0), "{err}");
    for (file, flags, n) in [
        ("after.cpp", &["-Wmodule-text-mismatch"][..], 1),
        ("longer.cpp", &["-Wmodule-text-mismatch"][..], 1),
        ("after.cpp", &[][..], 0),
        ("before.cpp", &["-Wmodule-text-mismatch"][..], 0),
        ("same.cpp", &["-Wmodule-text-mismatch"][..], 0),
    ] {
        let args = [&["-fmodule-file=m=m.pcm", "-fsyntax-only", file], flags].concat();
        let (code, err) = kiln(&dir, &args);
        assert_eq!(code, Some(0), "{file} {flags:?}:\n{err}");
        for warning in &warnings {
            assert_eq!(err.matches(warning).count(), n, "{file} {flags:?}:\n{err}");
        }
        assert_eq!(err.matches("warning: ").count(), 2 * n, "{file} {flags:?}:\n{err}");
    }
}

/// The errors of `file`, one per line, without the path.
fn errors(dir: &Path, args: &[&str], file: &str) -> Vec<String> {
    let all = [args, &["-fsyntax-only", file]].concat();
    let (_, err) = kiln(dir, &all);
    err.lines()
        .filter_map(|l| {
            let (at, what) = l.split_once(" error: ")?;
            Some(format!("{} {what}", at.rsplit('/').next().unwrap()))
        })
        .collect()
}

/// A declaration attached to a module and one of the global module for the
/// same name are an error whatever their texts ([basic.link]), except for a
/// typedef-name of the same type, which is no entity; in a linkage
/// specification, and for a namespace, both are of the global module. Two
/// units of one module may share a text.
#[test]
fn one_text_in_two_modules() {
    let dir = scratch("module-text-differs-attachment");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "inline int g(int) { return 1; }\nstruct S { int a; };\nextern int x;\nint y;\n\
         namespace n { inline int h() { return 5; } }\ntemplate <class T> struct TT { };\n\
         template <class T> int tf(T) { return 1; }\nenum E { e };\n\
         template <class T> int tv = 1;\nusing A = int;\nstruct D;\n",
    );
    write("m.cppm", "export module m;\nexport {\n#include \"h.h\"\n}\n");
    write("l.cppm", "export module l;\nexport extern \"C++\" {\n#include \"c.h\"\n}\n");
    write("c.h", "inline int g(int) { return 1; }\nstruct S { int a; };\nextern int x;\n");
    write("n.cppm", "export module n;\nexport {\n#include \"n.h\"\nnamespace n { int h(); }\n}\n");
    write(
        "n.h",
        "namespace n { }\nextern \"C\" { struct Q { int a; }; inline int q() { return 1; } }\n",
    );
    write("p.cppm", "export module w:p;\n#include \"c.h\"\nexport int fp() { return g(0); }\n");
    write(
        "w.cppm",
        "export module w;\nimport :p;\n#include \"c.h\"\nexport int fw() { return g(0); }\n",
    );
    write("w.cpp", "module w;\n#include \"c.h\"\nint fi() { return g(0) + S{1}.a; }\n");
    write("m.cpp", "import m;\n#include \"h.h\"\n");
    write("a.cpp", "import m;\nusing A = long;\n");
    write(
        "l1.cpp",
        "import l;\nextern \"C++\" {\n#include \"c.h\"\n}\nint i = g(0) + S{1}.a + x;\n",
    );
    write("l2.cpp", "import l;\n#include \"c.h\"\nint i = g(0) + S{1}.a + x;\n");
    write(
        "l3.cpp",
        "module;\nexport module k;\nimport l;\nextern \"C++\" {\n#include \"c.h\"\n}\n\
         int i = g(0) + S{1}.a + x;\n",
    );
    write("n.cpp", "import n;\n#include \"n.h\"\nint i = n::h() + q() + Q{1}.a;\n");
    let follows = |at: &str, name: &str| {
        format!(
            "h.h:{at}: declaration of '{name}' in the global module follows declaration in module m"
        )
    };
    let want = [
        ("1:12", "g"),
        ("2:8", "S"),
        ("3:12", "x"),
        ("4:5", "y"),
        ("5:26", "h"),
        ("6:27", "TT"),
        ("7:24", "tf"),
        ("8:6", "E"),
        ("9:24", "tv"),
        ("11:8", "D"),
    ]
    .map(|(at, name)| follows(at, name));
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            let mut args = vec![level, kind];
            for (module, file, flag) in [
                ("m", "m.cppm", "-fmodule-file=m=m.pcm"),
                ("l", "l.cppm", "-fmodule-file=l=l.pcm"),
                ("n", "n.cppm", "-fmodule-file=n=n.pcm"),
                ("p", "p.cppm", "-fmodule-file=w:p=p.pcm"),
                ("w", "w.cppm", "-fmodule-file=w=w.pcm"),
            ] {
                // An image holds no tokens to compare: parsed again (as are
                // the programs below).
                if kind == "-fkiln-bmi-image" && file == "w.cppm" {
                    continue;
                }
                let out = format!("{module}.pcm");
                let all = [&args[..], &["--precompile", file, "-o", &out]].concat();
                let (code, err) = kiln(&dir, &all);
                assert_eq!(code, Some(0), "{level} {kind} {file}:\n{err}");
                args.push(flag);
            }
            assert_eq!(errors(&dir, &args, "m.cpp"), want, "{level} {kind}");
            for file in ["l1.cpp", "l2.cpp", "l3.cpp", "n.cpp", "w.cpp"] {
                if kind == "-fkiln-bmi-image" {
                    continue;
                }
                assert_eq!(errors(&dir, &args, file), [""; 0], "{level} {kind} {file}");
            }
            let want = "a.cpp:2:7: type alias redefinition with different types ('long' vs 'int')";
            assert_eq!(errors(&dir, &args, "a.cpp"), [want], "{level} {kind}");
        }
    }
}

/// A header in a module's purview, and again in the importer, with a macro of
/// another value: each name is the importer's own, also one whose tokens are
/// the same and whose meaning is not.
#[test]
fn names_of_a_purview() {
    let dir = scratch("module-text-differs-purview-names");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "template <class T> struct P { static constexpr int v = V; };\n\
         typedef P<int> PI;\n\
         using PU = P<char>;\n\
         template <class T> using PT = P<T>;\n\
         template <class T> constexpr int pv = P<T>::v;\n\
         enum class E { a = V };\n\
         using enum E;\n\
         enum U { u = V };\n\
         struct S { static constexpr int v = V; };\n\
         typedef S ST;\n\
         namespace in { struct Q { static constexpr int v = V; }; }\n\
         namespace ia = in;\n\
         using in::Q;\n\
         inline int f() { return S::v; }\n",
    );
    write("m.cppm", "export module m;\n#define V 1\n#include \"h.h\"\n");
    let uses = [
        "PI::v",
        "PU::v",
        "PT<int>::v",
        "pv<int>",
        "(int)a",
        "(int)u",
        "ST::v",
        "ia::Q::v",
        "Q::v",
        "f()",
    ];
    let main = format!(
        "extern \"C\" int printf(const char *, ...);\nint main() {{ printf(\"{}\\n\", {}); }}\n",
        "%d ".repeat(uses.len()),
        uses.join(", ")
    );
    let include = "#define V 2\n#include \"h.h\"\n";
    write("after.cpp", &format!("import m;\n{include}{main}"));
    write("before.cpp", &format!("{include}import m;\n{main}"));
    each_program(&dir, &["m.cppm"], |of, got| {
        assert_eq!(got.trim_end(), ["2"; 10].join(" "), "{of}: {uses:?}");
    });
}

/// One text in two namespaces, `q` of the module and `w` of the importer:
/// each has its own entities, whatever is declared around them.
#[test]
fn one_text_in_two_scopes() {
    let dir = scratch("module-text-differs-scopes");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    let text = |n: u32| {
        format!(
            "inline int va = {n};\n\
             struct C {{ static constexpr int v = {n}; }};\n\
             template <class T> struct CT {{ static constexpr int v = {n}; }};\n\
             inline int f() {{ return {n}; }}\n\
             template <class T> int ft(T) {{ return {n}; }}\n\
             template <class T> constexpr int vt = {n};\n\
             template <class T> using at = char[{n}];\n\
             template <class T> concept co = sizeof(T) == {n};\n\
             enum E {{ e = {n} }};\n"
        )
    };
    let uses = |scope: &str| {
        let s = scope;
        format!(
            "{s}va, (int){s}C::v, (int){s}CT<int>::v, {s}f(), {s}ft(0), {s}vt<int>, \
             (int)sizeof({s}at<int>), {s}co<char[4]> ? 4 : 1, (int){s}e"
        )
    };
    write("h.h", &text(4));
    // Not the exporting module's, nor the ones of the scope around: 4 each.
    let q = "namespace q {\n#include \"h.h\"\n}\n";
    let exports = format!(
        "export inline int of_module(int i) {{ int a[] = {{ {} }}; return a[i]; }}\n",
        uses("q::")
    );
    write("fragment.cppm", &format!("module;\n{q}export module m;\n{exports}"));
    write("purview.cppm", &format!("export module m;\n{q}{exports}"));
    let w = format!(
        "{}namespace w {{\n#include \"h.h\"\n\
         int of_importer(int i) {{ int a[] = {{ {} }}; return a[i]; }}\n}}\n",
        text(1),
        uses("")
    );
    let main = "extern \"C\" int printf(const char *, ...);\n\
                int main() { for (int i = 0; i < 9; ++i) printf(\"%d %d\\n\", of_module(i), \
                w::of_importer(i)); }\n";
    write("after.cpp", &format!("import m;\n{w}{main}"));
    write("before.cpp", &format!("{w}import m;\n{main}"));
    each_program(&dir, &["fragment.cppm", "purview.cppm"], |of, got| {
        assert_eq!(got, "4 4\n".repeat(9), "{of}");
    });
}

/// A using-declaration that is repeated in one unit, or in two, still counts
/// in each unit that has one of them (libc++'s `using ::size_t;`).
#[test]
fn a_repeated_using_declaration() {
    let dir = scratch("module-text-differs-using");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "a.h",
        "#pragma once\ntypedef unsigned long sz;\nint f();\nnamespace n { using ::sz; using ::f; }\n",
    );
    write("b.h", "#pragma once\n#include \"a.h\"\nnamespace n { using ::sz; using ::f; }\n");
    for header in ["a.h", "b.h"] {
        write(
            &format!("m{header}.cppm"),
            &format!(
                "module;\n#include \"{header}\"\nexport module m;\n\
                 export inline n::sz g(n::sz x) {{ return x + n::f(); }}\n"
            ),
        );
        let import = "import m;\n";
        let include = format!("#include \"{header}\"\n");
        let own = "int f() { return 3; }\nint main() { return g(n::sz(4)) + n::f() - 10; }\n";
        write(&format!("before{header}.cpp"), &format!("{include}{import}{own}"));
        write(&format!("after{header}.cpp"), &format!("{import}{include}{own}"));
    }
    let run = |args: &[&str]| {
        let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .env("KILN_VERIFY_HELD_VARS", "1")
            .arg("-std=c++20")
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}:\n{}", String::from_utf8_lossy(&o.stderr));
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            for (module, own) in [("a.h", "a.h"), ("a.h", "b.h"), ("b.h", "a.h"), ("b.h", "b.h")] {
                let source = format!("m{module}.cppm");
                run(&[level, kind, "--precompile", &source, "-o", "m.pcm"]);
                run(&[level, kind, "-c", &source, "-o", "m.o"]);
                for order in ["before", "after"] {
                    let user = format!("{order}{own}.cpp");
                    run(&[level, kind, "-fmodule-file=m=m.pcm", &user, "m.o", "-o", "program"]);
                    let ran = Command::new(dir.join("program")).status().unwrap();
                    assert_eq!(ran.code(), Some(0), "{level} {kind} {module} {user}");
                }
            }
        }
    }
}

/// A using-directive in a module's purview counts for the importer only if it
/// is exported, one in its global module fragment never does.
#[test]
fn a_using_directive_of_a_module() {
    let dir = scratch("module-text-differs-directive");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "m.cppm",
        "module;\nnamespace f { }\nusing namespace f;\nexport module m;\n\
         namespace p { export int g(); }\nusing namespace p;\n\
         namespace e { export int k(); }\nexport using namespace e;\n",
    );
    write(
        "u.cpp",
        "import m;\nnamespace f { int h(); }\nint i = k();\nint j = g();\nint l = h();\n",
    );
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            let args = [level, kind, "--precompile", "m.cppm", "-o", "m.pcm"];
            let (code, err) = kiln(&dir, &args);
            assert_eq!(code, Some(0), "{level} {kind}:\n{err}");
            let want = [("4:9", "g"), ("5:9", "h")]
                .map(|(at, name)| format!("u.cpp:{at}: use of undeclared identifier '{name}'"));
            let args = [level, kind, "-fmodule-file=m=m.pcm"];
            assert_eq!(errors(&dir, &args, "u.cpp"), want, "{level} {kind}");
        }
    }
}

/// After `import "h.h"`, a definition with other tokens is a redefinition;
/// the same tokens are taken for the header unit's.
#[test]
fn a_header_unit_defined_again() {
    let dir = scratch("module-text-differs-header-again");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "#ifndef V\n#define V 1\n#endif\ninline int f() { return V; }\nstruct S { int a = V; };\n\
         inline int v = V;\nstatic int s() { return V; }\nstatic int t(char (*)[V]) { return V; }\n\
         struct Same { };\nstatic int same() { return 3; }\n",
    );
    write("same.cpp", "import \"h.h\";\n#include \"h.h\"\nint i = f() + s() + same();\n");
    let text = "#undef V\n#define V 2\n#include \"h.h\"\n";
    let use_ = "int i = t((char (*)[1])0) + t((char (*)[2])0) + same();\nSame o;\n";
    write("other.cpp", &format!("import \"h.h\";\n{text}{use_}"));
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            let args = [level, kind, "-xc++-user-header", "--precompile", "h.h", "-o", "h.pcm"];
            let (code, err) = kiln(&dir, &args);
            assert_eq!(code, Some(0), "{level} {kind}:\n{err}");
            let args = [level, kind, "-fmodule-file=h.pcm"];
            assert_eq!(errors(&dir, &args, "same.cpp"), [""; 0], "{level} {kind}");
            let want = [("4:12", "f"), ("5:8", "S"), ("6:12", "v"), ("7:12", "s")]
                .map(|(at, name)| format!("h.h:{at}: redefinition of '{name}'"));
            assert_eq!(errors(&dir, &args, "other.cpp"), want, "{level} {kind}");
        }
    }
}
