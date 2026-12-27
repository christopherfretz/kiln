//! WP-6501: a block-scope using-declaration of a function template, whose
//! qualifier is not dependent, has the same targets in the instantiation as
//! in the pattern ([temp.nondep]/1; spec/sema-templates.md §5.5), whether
//! the template is in the translation unit, in a precompiled header or in a
//! module, replayed or read back from the snapshot or declaration image.
//!
//! The targets are observed twice: `-fkiln-memory-report` counts the
//! shadows of every using-declaration, and with `-g` the debug information
//! names one target of each block-scope one, as clang 22 and clang 19 do:
//! the most recently declared in a function that is no template, the first
//! declared in an instantiated function, and the other end again for each
//! further one the declaration went through (spec/sema-templates.md §5.5).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";
const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];
const IMAGE: &str = "note: imported 'm' from its declaration image";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs kiln++ in `dir`; returns its exit code and stderr.
fn run(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "-w", TARGET])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (o.status.code(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// [`run`] of a command that succeeds.
fn ok(dir: &Path, args: &[&str]) -> String {
    let (code, stderr) = run(dir, args);
    assert_eq!(code, Some(0), "kiln++ {args:?}:\n{stderr}");
    stderr
}

/// The count of row `row` of a memory report.
fn count(report: &str, row: &str) -> u32 {
    let row = format!("memory: {row} count=");
    let n = report.lines().filter_map(|l| l.strip_prefix(&row)).next_back();
    n.unwrap_or_else(|| panic!("no {row}: {report}")).split(' ').next().unwrap().parse().unwrap()
}

/// Field `f` of metadata node `l`.
fn field(l: &str, f: &str) -> String {
    let at = l.find(f).unwrap_or_else(|| panic!("no {f} in {l}")) + f.len();
    l[at..].split([',', ')']).next().unwrap().trim_matches('"').to_owned()
}

/// The node field `f` of `l` names.
fn node<'a>(ir: &'a str, l: &str, f: &str) -> &'a str {
    let head = format!("{} = ", field(l, f));
    ir.lines().find(|l| l.starts_with(&head)).expect("the node")
}

/// The name and line of the entity of each `DIImportedEntity` of `ir` in a
/// function: those of a namespace are not repeated in an importer. A type of
/// the compiler's own has no line.
fn imported(ir: &str) -> Vec<String> {
    let mut out: Vec<String> = ir
        .lines()
        .filter(|l| l.contains("!DIImportedEntity("))
        .filter(|l| {
            let scope = node(ir, l, "scope: ");
            scope.contains("!DISubprogram(") || scope.contains("!DILexicalBlock(")
        })
        .map(|l| {
            let e = node(ir, l, "entity: ");
            let line = if e.contains(" line: ") { field(e, " line: ") } else { String::new() };
            format!("{}@{line}", field(e, "name: "))
        })
        .collect();
    out.sort();
    out
}

/// What compiling `u.cpp` with `args` shows: the number of shadows and the
/// imported entities; and the notes.
fn observe(d: &Path, args: &[&str]) -> ((u32, Vec<String>), String) {
    let run = ["-v", "-fkiln-memory-report", "-g", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"];
    let v = ok(d, &[args, &run[..]].concat());
    (
        (
            count(&v, "decls.cold.shadow_using"),
            imported(&std::fs::read_to_string(d.join("u.ll")).unwrap()),
        ),
        v,
    )
}

/// A template file's text after its first line, a use of it, the shadows
/// all using-declarations have, and the entities the debug information of
/// the instantiations names.
struct Case {
    name: &'static str,
    text: &'static str,
    used: &'static str,
    shadows: u32,
    entities: &'static [&'static str],
}

const CASES: &[Case] = &[
    // The pattern's one function; `g(long)` and `g(char)` come later.
    Case {
        name: "later",
        text: "namespace d { int g(int) { return 1; } }\n\
               export template <class T> int f(T t) { using d::g; return g(t); }\n\
               namespace d { int g(char) { return 2; } int g(long) { return 3; } }\n",
        used: "f(1)",
        shadows: 2,
        entities: &["g@2"],
    },
    // No expression names any of the targets.
    Case {
        name: "unused",
        text: "namespace d { int g(int) { return 1; } struct K {}; enum class E { a }; typedef int I; }\n\
               export template <class T> int f(T t) { using d::g; using d::K; using d::E; using d::I; using E::a; return 1; }\n\
               namespace d { int g(char) { return 2; } }\n",
        used: "f(1)",
        shadows: 10,
        entities: &["E@2", "I@2", "K@2", "g@2"],
    },
    // The same declarator twice in a block and once in an inner one.
    Case {
        name: "repeated",
        text: "namespace d { int g(int) { return 1; } }\n\
               export template <class T> int f(T t) { using d::g; using d::g; { using d::g; return g(t); } }\n\
               namespace d { int g(char) { return 2; } }\n",
        used: "f(1)",
        shadows: 6,
        entities: &["g@2", "g@2"],
    },
    // Function, variable, class and alias templates.
    Case {
        name: "templates",
        text: "namespace d { template <class U> int g(U) { return 1; } template <class U> int v = 5; template <class U> struct S { int m = 6; }; template <class U> using A = S<U>; }\n\
               export template <class T> int f(T t) { using d::g; using d::v; using d::S; using d::A; return g(t) + v<T> + S<T>().m + A<T>().m; }\n\
               namespace d { int g(int) { return 2; } }\n",
        used: "f(1)",
        shadows: 8,
        entities: &[],
    },
    // Found through another using-declaration, whose own shadow is one more.
    Case {
        name: "through",
        text: "namespace d { int g(int) { return 1; } } namespace n { using d::g; int g(int *); }\n\
               export template <class T> int f(T t) { using n::g; return g(t); }\n\
               namespace n { int g(char *); }\n",
        used: "f(1)",
        shadows: 5,
        entities: &["g@2"],
    },
    // Through a using-directive and an inline namespace.
    Case {
        name: "nominated",
        text: "namespace e { int g(int) { return 1; } } namespace d { using namespace e; inline namespace v { int h(int) { return 1; } } }\n\
               export template <class T> int f(T t) { using d::g; using d::h; return g(t) + h(t); }\n\
               namespace e { int g(char); } namespace d { int h(char); }\n",
        used: "f(1)",
        shadows: 4,
        entities: &["g@2", "h@2"],
    },
    // A lambda's body and a generic lambda's.
    Case {
        name: "lambda",
        text: "namespace d { int g(int) { return 1; } }\n\
               export template <class T> int f(T t) { auto l = [](auto x) { using d::g; return g(x); }; auto k = [&] { using d::g; return g(t); }; return l(t) + k(); }\n\
               namespace d { int g(char) { return 2; } }\n",
        used: "f(1)",
        shadows: 5,
        entities: &["g@2", "g@2"],
    },
    // Members of a class template.
    Case {
        name: "members",
        text: "namespace d { int g(int) { return 1; } }\n\
               export template <class T> struct S { int m(T t) { using d::g; return g(t); } template <class U> int n(U u) { using d::g; return g(u); } };\n\
               namespace d { int g(char) { return 2; } }\n",
        used: "S<int>().m(1) + S<int>().n(1)",
        shadows: 4,
        entities: &["g@2", "g@2"],
    },
    // `using enum`, also of an enumeration without enumerators.
    Case {
        name: "enumeration",
        text: "namespace d { enum class E { a = 3, b }; enum class Z {}; }\n\
               export template <class T> int f(T t) { using enum d::E; using enum d::Z; return (int)a + (int)b; }\n",
        used: "f(1)",
        shadows: 4,
        entities: &[],
    },
];

/// Every case in the translation unit, from a precompiled header and from a
/// module: the same shadows and the same entities.
#[test]
fn targets_are_the_patterns_however_the_template_is_read() {
    let mut wrong = Vec::new();
    for (c, level) in CASES.iter().flat_map(|c| LEVELS.map(|l| (c, l))) {
        let d = scratch(&format!("block-using-{}{level}", c.name));
        let header = format!("\n{}", c.text.replace("export ", ""));
        std::fs::write(d.join("t.h"), &header).unwrap();
        std::fs::write(d.join("m.cppm"), format!("export module m;\n{}", c.text)).unwrap();
        let mut check = |how: &str, args: &[&str], image: bool| {
            let (got, notes) = observe(&d, &[&[level][..], args].concat());
            assert_eq!(
                notes.lines().any(|l| l == IMAGE),
                image,
                "{} {level} {how}:\n{notes}",
                c.name
            );
            if got != (c.shadows, c.entities.iter().map(|&s| s.to_owned()).collect()) {
                wrong.push(format!("{} {level} {how}: {got:?}", c.name));
            }
        };
        let used = format!("int use() {{ return {}; }}\n", c.used);
        std::fs::write(d.join("u.cpp"), format!("#include \"t.h\"\n{used}")).unwrap();
        check("text", &[], false);
        std::fs::write(d.join("u.cpp"), &used).unwrap();
        ok(&d, &[level, "-g", "-x", "c++-header", "t.h", "-o", "t.pch"]);
        check("restored header", &["-include-pch", "t.pch"], false);
        check("replayed header", &["-fno-kiln-pch-snapshot", "-include-pch", "t.pch"], false);
        std::fs::write(d.join("u.cpp"), format!("import m;\n{used}")).unwrap();
        ok(&d, &[level, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let module = "-fmodule-file=m=m.pcm";
        check("replayed module", &["-fno-kiln-bmi-image", module], false);
        check("module from its image", &["-fkiln-bmi-image", module], true);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A using-declaration of the compiler's own `__int128_t`, which has no
/// record in a declaration image: the module still has its image, the pattern
/// read from it has no list, and the instantiation looks the name up, so it
/// names the type as in the replay.
#[test]
fn a_target_without_a_record_is_looked_up() {
    for level in LEVELS {
        let d = scratch(&format!("block-using-no-record{level}"));
        let text = "export module m;\n\
                    export template <class T> int f(T t) { using ::__int128_t; return sizeof(__int128_t); }\n";
        std::fs::write(d.join("m.cppm"), text).unwrap();
        let used = "import m;\nint use() { return f(1); }\n";
        std::fs::write(d.join("u.cpp"), used).unwrap();
        ok(&d, &[level, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let module = "-fmodule-file=m=m.pcm";
        let (replay, _) = observe(&d, &[level, "-fno-kiln-bmi-image", module]);
        let (image, notes) = observe(&d, &[level, "-fkiln-bmi-image", module]);
        assert!(notes.lines().any(|l| l == IMAGE), "{level}:\n{notes}");
        assert_eq!((replay.0, image.0), (2, 1), "{level}: the instantiation's alone");
        assert_eq!((&replay.1, &image.1), (&vec!["__int128_t@".to_owned()], &replay.1), "{level}");
    }
}

/// The shadows of a block are not found from outside it: after an import
/// from the image, `g` and `d::h` of the importer are its own.
#[test]
fn shadow_records_stay_behind_their_block() {
    let d = scratch("block-using-lookup");
    let text = "export module m;\n\
                namespace n { int g(int) { return 1; } int h(int) { return 1; } }\n\
                namespace d { template <class T> int k(T t) { using n::h; return h(t); } }\n\
                export template <class T> int f(T t) { using n::g; return g(t) + d::k(t); }\n";
    std::fs::write(d.join("m.cppm"), text).unwrap();
    let used = "import m;\n\
                char g(int); namespace d { char h(int); }\n\
                static_assert(sizeof(g(1)) == 1 && sizeof(d::h(1)) == 1);\n\
                int use() { return f(1); }\n";
    std::fs::write(d.join("u.cpp"), used).unwrap();
    ok(&d, &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let ((shadows, _), notes) = observe(&d, &["-fkiln-bmi-image", "-fmodule-file=m=m.pcm"]);
    assert!(notes.lines().any(|l| l == IMAGE), "{notes}");
    assert_eq!(shadows, 4);
}

/// Which of two targets the debug information names, by linkage name. clang
/// keeps the list of a using-declaration's shadows with the newest in front
/// and names the first one; an instantiation walks the list to make its own,
/// which reverses it. So the function counts how often a body is
/// instantiated: never (the last declared target), once (the first), or for
/// a generic lambda in an instantiated function twice (the last) and three
/// times (the first).
#[test]
fn debug_info_names_the_target_clang_names() {
    const FORMS: &[(&str, &str)] = &[
        ("int plain(int t) { using d::g; return g(t); }", "last"),
        ("template <class T> int once(T t) { using d::g; return g(t); }", "first"),
        ("template <> int once(long) { using d::g; return g(1); }", "last"),
        (
            "template <class T> int lambda(T t) { return [&] { using d::g; return g(t); }(); }",
            "first",
        ),
        ("int generic(int t) { return [](auto x) { using d::g; return g(x); }(t); }", "first"),
        (
            "template <class T> int twice(T t) { return [](auto x) { using d::g; return g(x); }(t); }",
            "last",
        ),
        (
            "template <class T> int thrice(T t) { return [](auto x) { return [](auto y) { using d::g; return g(y); }(x); }(t); }",
            "first",
        ),
        (
            "template <class T> int local(T t) { struct L { static int m(T x) { using d::g; return g(x); } }; return L::m(t); }",
            "first",
        ),
        (
            "template <class T> int in_generic(T t) { return [](auto x) { struct L { static int m(T y) { using d::g; return g(y); } }; return L::m(x); }(t); }",
            "last",
        ),
        (
            "template <class T> int in_local(T t) { struct L { static int m(T z) { return [](auto x) { using d::g; return g(x); }(z); } }; return L::m(t); }",
            "last",
        ),
        ("template <class T> struct S { int m(T t) { using d::g; return g(t); }", "first"),
        ("template <class U> int mt(U t) { using d::g; return g(t); }", "first"),
        ("struct N { int n(T t) { using d::g; return g(t); } }; int e(T); };", "first"),
        ("template <> int S<int>::e(int t) { using d::g; return g(t); }", "last"),
        (
            "template <class T> struct X { template <class U> int m(U) { return 0; } template <> int m(int t) { using d::g; return g(t); } };",
            "first",
        ),
    ];
    let mut text = "namespace d { int g(int); int g(char *); }\n".to_owned();
    for (f, _) in FORMS {
        text += f;
        text += "\n";
    }
    text += "namespace d { int g(long); }\n\
             int use() { S<int> s; return plain(1) + once(1) + once(1L) + lambda(1) + generic(1) + twice(1) + thrice(1) + local(1) + in_generic(1) + in_local(1) + s.m(1) + s.mt(1) + S<int>::N().n(1) + s.e(1) + X<int>().m(1); }\n";
    let d = scratch("block-using-entity");
    std::fs::write(d.join("u.cpp"), text).unwrap();
    for level in LEVELS {
        ok(&d, &[level, "-g", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        let ir = std::fs::read_to_string(d.join("u.ll")).unwrap();
        let mut got = vec![Vec::new(); FORMS.len()];
        for l in ir.lines().filter(|l| l.contains("!DIImportedEntity(")) {
            let mut scope = node(&ir, l, "scope: ");
            while scope.contains("!DILexicalBlock(") {
                scope = node(&ir, scope, "scope: ");
            }
            if scope.contains("!DISubprogram(") {
                let which = match &field(node(&ir, l, "entity: "), "linkageName: ")[..] {
                    "_ZN1d1gEi" => "first",
                    "_ZN1d1gEPc" => "last",
                    other => panic!("{level}: {other}"),
                };
                got[field(scope, " line: ").parse::<usize>().unwrap() - 2].push(which);
            }
        }
        for ((form, want), got) in FORMS.iter().zip(got) {
            assert_eq!(got, [*want], "{level}: {form}");
        }
    }
}

/// Targets of several namespaces are not in the order of declaration in
/// clang's list, and the most recently declared one is named, however often
/// the function is instantiated: what clang names in these functions. So it
/// is in a generic lambda in the instantiation of a class or a variable,
/// here with targets of one namespace.
#[test]
fn debug_info_names_the_last_declared_of_several_namespaces() {
    const IN: &str =
        "namespace q { int g(int); int g(char *); } namespace r { int g(short, int); }\n";
    const GENERIC: &str = "int f(int t0) { return [](auto t) { using d::g; return g(t); }(t0); }";
    let directives = "namespace d { using namespace q; using namespace r; }";
    let declarations = "namespace d { using r::g; using q::g; }";
    let own = "namespace d { int g(int); int g(char *); }";
    let cases = [
        (directives, GENERIC, "_ZN1r1gEsi"),
        (declarations, GENERIC, "_ZN1r1gEsi"),
        (
            directives,
            "template <class T> int f(T t) { using d::g; return g(t); } template int f(int);",
            "_ZN1r1gEsi",
        ),
        (
            own,
            "template <class T> struct S { int v = [](auto t) { using d::g; return g(t); }(1); }; int f() { return S<int>().v; }",
            "_ZN1d1gEPc",
        ),
        (
            own,
            "template <class T> int v = [](auto t) { using d::g; return g(t); }(1); int f() { return v<int>; }",
            "_ZN1d1gEPc",
        ),
    ];
    assert_function_targets("block-using-namespaces", IN, &cases);
}

/// A namespace declared in parts is one namespace: its first declared
/// function is named, although each target is in a part of its own.
#[test]
fn debug_info_takes_a_reopened_namespace_as_one() {
    let parts = "namespace d { int g(int); } namespace d { int g(char *); }";
    let function =
        "template <class T> int f(T t) { using d::g; return g(t); } int u() { return f(1); }";
    assert_function_targets("block-using-reopened", "", &[(parts, function, "_ZN1d1gEi")]);
}

/// A generic lambda outside functions in no specialization, in the default
/// member initializer of a class or the initializer of a variable: its call
/// operator is instantiated once, so the first declared target is named.
#[test]
fn debug_info_counts_a_lambda_outside_templates_once() {
    let own = "namespace d { int g(int); int g(char *); }";
    let cases = [
        (
            own,
            "struct S { int v = [](auto t) { using d::g; return g(t); }(1); }; int f() { return S().v; }",
            "_ZN1d1gEi",
        ),
        (own, "int v = [](auto t) { using d::g; return g(t); }(1);", "_ZN1d1gEi"),
    ];
    assert_function_targets("block-using-lambda-outside", "", &cases);
}

/// Compiles each case, its first two parts after `before`, and compares the
/// linkage names of the entities imported into functions with its last.
fn assert_function_targets(name: &str, before: &str, cases: &[(&str, &str, &str)]) {
    let d = scratch(name);
    for (names, function, want) in cases {
        std::fs::write(d.join("u.cpp"), format!("{before}{names}\n{function}\n")).unwrap();
        for level in LEVELS {
            ok(&d, &[level, "-g", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
            let ir = std::fs::read_to_string(d.join("u.ll")).unwrap();
            let entities = ir.lines().filter(|l| l.contains("!DIImportedEntity("));
            let got: Vec<String> = entities
                .filter(|l| !node(&ir, l, "scope: ").contains("Namespace("))
                .filter(|l| !node(&ir, l, "scope: ").contains("!DICompileUnit("))
                .map(|l| field(node(&ir, l, "entity: "), "linkageName: "))
                .collect();
            assert_eq!(got, [*want], "{level}: {names} {function}");
        }
    }
}

/// One declaration and its instantiation, each with one target, on every
/// route; without the later overload the address names a function template
/// alone and the `static_cast` is an error, at the same place on each.
#[test]
fn a_later_overload_is_no_target_on_any_route() {
    let text = "export namespace d { template <class T> char hv(const T &, int); }\n\
                export template <class T> int f(const T &t) { using ::d::hv; auto p = static_cast<int (*)(const T &)>(&hv); return p(t); }\n\
                export namespace d { struct L {}; int hv(const L &) { return 7; } }\n";
    for level in LEVELS {
        let d = scratch(&format!("block-using-routes{level}"));
        std::fs::write(d.join("t.h"), format!("\n{}", text.replace("export ", ""))).unwrap();
        std::fs::write(d.join("m.cppm"), format!("export module m;\n{text}")).unwrap();
        let used = "int main() { return f(d::L{}); }\n";
        std::fs::write(d.join("t.cpp"), format!("#include \"t.h\"\n{used}")).unwrap();
        std::fs::write(d.join("p.cpp"), used).unwrap();
        std::fs::write(d.join("i.cpp"), format!("import m;\n{used}")).unwrap();
        ok(&d, &[level, "-x", "c++-header", "t.h", "-o", "t.pch"]);
        for (kind, pcm) in [("1", "1.pcm"), ("2", "2.pcm")] {
            let kind = format!("-fkiln-bmi-kind={kind}");
            ok(&d, &[level, &kind, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", pcm]);
        }
        let routes: [(&str, &[&str], bool); 6] = [
            ("text", &["t.cpp"], false),
            ("restored header", &["-include-pch", "t.pch", "p.cpp"], false),
            (
                "replayed header",
                &["-fno-kiln-pch-snapshot", "-include-pch", "t.pch", "p.cpp"],
                false,
            ),
            ("module of kind 1", &["-fmodule-file=m=1.pcm", "i.cpp"], false),
            ("replayed module", &["-fno-kiln-bmi-image", "-fmodule-file=m=2.pcm", "i.cpp"], false),
            (
                "module from its image",
                &["-fkiln-bmi-image", "-fmodule-file=m=2.pcm", "i.cpp"],
                true,
            ),
        ];
        for (how, args, image) in routes {
            let args = [&[level, "-v", "-fkiln-memory-report", "-fsyntax-only"][..], args].concat();
            let (code, report) = run(&d, &args);
            assert_eq!(code, Some(1), "{level} {how}:\n{report}");
            assert_eq!(report.lines().any(|l| l == IMAGE), image, "{level} {how}:\n{report}");
            assert_eq!(report.matches(" error: ").count(), 1, "{level} {how}:\n{report}");
            let error = "error: address of overloaded function 'hv' cannot be static_cast to type";
            let at = report.lines().find(|l| l.contains(error)).unwrap_or(&report);
            assert_eq!(at.split(':').nth(1), Some("3"), "{level} {how}:\n{report}");
            assert_eq!(count(&report, "decls.cold.shadow_using"), 2, "{level} {how}:\n{report}");
        }
    }
}

/// The shadow a using-declaration's lookup went through is in the pattern
/// and in each of two instantiations.
#[test]
fn instantiations_keep_the_shadow_the_lookup_found() {
    let text = "namespace d { inline int g(int); } namespace n { using d::g; }\n\
                template <class T> int f(T t) { using n::g; return g(t); }\n\
                int z = f(1) + f(2L);\n";
    let d = scratch("block-using-named");
    std::fs::write(d.join("u.cpp"), text).unwrap();
    let report = ok(&d, &["-fkiln-memory-report", "-fsyntax-only", "u.cpp"]);
    assert_eq!(count(&report, "decls.cold.shadow_named"), 3);
}

/// A `using_if_exists` that names nothing has no list in a declaration
/// image; the instantiation's own lookup keeps the attribute and is no error.
#[test]
fn a_missing_name_is_no_error_from_the_image() {
    let text = "export module m;\nexport namespace n {}\n\
                export template <class T> int f(T t) { using n::later __attribute__((using_if_exists)); return 1; }\n";
    for level in LEVELS {
        let d = scratch(&format!("block-using-missing{level}"));
        std::fs::write(d.join("m.cppm"), text).unwrap();
        std::fs::write(d.join("u.cpp"), "import m;\nint z = f(1);\n").unwrap();
        ok(&d, &[level, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let args = ["-v", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "-fsyntax-only", "u.cpp"];
        let notes = ok(&d, &[&[level][..], &args].concat());
        assert!(notes.lines().any(|l| l == IMAGE), "{level}:\n{notes}");
    }
}
