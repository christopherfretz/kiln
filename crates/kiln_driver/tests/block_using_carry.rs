//! WP-6501: a block-scope using-declaration of a function template, whose
//! qualifier is not dependent, has the same targets in the instantiation as
//! in the pattern ([temp.nondep]/1; spec/sema-templates.md §5.5), whether
//! the template is in the translation unit, in a precompiled header or in a
//! module, replayed or read back from the snapshot or declaration image.
//!
//! The targets are observed twice: `-fkiln-memory-report` counts the
//! shadows of every using-declaration, and with `-g` the debug information
//! names the most recently declared target of each block-scope one, as clang
//! 22 and clang 19 do.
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

/// Runs kiln++ in `dir`; asserts success; returns stderr.
fn ok(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "-w", TARGET])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(0), "kiln++ {args:?}:\n{stderr}");
    stderr
}

/// The name and line of the entity of each `DIImportedEntity` of `ir` in a
/// function: those of a namespace are not repeated in an importer. A type of
/// the compiler's own has no line.
fn imported(ir: &str) -> Vec<String> {
    let field = |l: &str, f: &str| {
        let at = l.find(f).unwrap_or_else(|| panic!("no {f} in {l}")) + f.len();
        l[at..].split([',', ')']).next().unwrap().trim_matches('"').to_owned()
    };
    let node = |l: &str, f: &str| {
        let head = format!("{} = ", field(l, f));
        ir.lines().find(|l| l.starts_with(&head)).expect("the node")
    };
    let mut out: Vec<String> = ir
        .lines()
        .filter(|l| l.contains("!DIImportedEntity("))
        .filter(|l| {
            let scope = node(l, "scope: ");
            scope.contains("!DISubprogram(") || scope.contains("!DILexicalBlock(")
        })
        .map(|l| {
            let e = node(l, "entity: ");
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
    let row = "memory: decls.cold.shadow_using count=";
    let count = v.lines().filter_map(|l| l.strip_prefix(row)).next_back().expect("the row");
    let count = count.split(' ').next().unwrap().parse().unwrap();
    ((count, imported(&std::fs::read_to_string(d.join("u.ll")).unwrap())), v)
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
