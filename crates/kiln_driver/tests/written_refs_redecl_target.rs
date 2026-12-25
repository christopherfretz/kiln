//! WP-6068: a `redecl` row names the first declaration of its entity
//! (spec/ast.md §18.4), with its file and position. A client that moved one
//! declaration of an entity into another namespace sees with it that the
//! moved declaration and one it did not move are now one entity.
#![forbid(unsafe_code)]

mod scratch;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use scratch::scratch;

/// `where role target` of every `redecl` and `elaborated` row.
fn rows(name: &str, args: &[&str], headers: [&str; 2], main: &str) -> Vec<String> {
    let dir = scratch(name);
    fs::write(dir.join("a.h"), headers[0]).unwrap();
    fs::write(dir.join("b.h"), headers[1]).unwrap();
    // `main` starts on line 3.
    fs::write(dir.join("m.cpp"), format!("#include \"a.h\"\n#include \"b.h\"\n{main}")).unwrap();
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(args)
        .args(["-fsyntax-only", "-fkiln-dump-written-refs", "m.cpp"])
        .current_dir(&*dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (at, role) = (words.next()?, words.next()?);
            // `'g' -> n::g@a.h:1:19 in=...`; a name may hold a blank.
            let target = line.split_once(" -> ")?.1;
            let target = target.split(" in=").next()?.split(" q=").next()?;
            let start = at.rsplit_once('-')?.0;
            matches!(role, "redecl" | "elaborated").then(|| format!("{start} {role} {target}"))
        })
        .collect()
}

/// The text of `a.h`, of `b.h` and of the unit after both, and the rows.
type Case = (&'static str, [&'static str; 2], &'static str, &'static [&'static str]);

const CASES: &[Case] = &[
    (
        "one-file",
        ["namespace n { int g(int); }\nnamespace n { int g(int); }", ""],
        "namespace n { int g(int) { return 3; } }",
        &["a.h:2:19 redecl n::g@a.h:1:19", "3:19 redecl n::g@a.h:1:19"],
    ),
    (
        "two-files",
        ["namespace n { int g(int); }", "namespace n { int g(int); }"],
        "namespace n { int g(int) { return 3; } }",
        &["b.h:1:19 redecl n::g@a.h:1:19", "3:19 redecl n::g@a.h:1:19"],
    ),
    (
        "definition-between",
        ["namespace n { int g(int); }", "namespace n { int g(int) { return 3; } }"],
        "namespace n { int g(int); }",
        &["b.h:1:19 redecl n::g@a.h:1:19", "3:19 redecl n::g@a.h:1:19"],
    ),
    // The rows stand at the later declarations and point at the definition.
    (
        "definition-first",
        ["namespace n { int g(int) { return 3; } }", "namespace n { int g(int); }"],
        "namespace n { int g(int); }",
        &["b.h:1:19 redecl n::g@a.h:1:19", "3:19 redecl n::g@a.h:1:19"],
    ),
    ("overload", ["namespace n { int g(long); }", ""], "namespace n { int g(int); }", &[]),
    (
        "qualified",
        ["namespace n { int g(int); }", "namespace n { int g(int); }"],
        "int n::g(int) { return 3; }",
        &["b.h:1:19 redecl n::g@a.h:1:19", "3:8 redecl n::g@a.h:1:19"],
    ),
    (
        "function-template",
        ["template<class T> int g(T);", "template<class T> int g(T);"],
        "template<class T> int g(T) { return 3; }",
        &["b.h:1:23 redecl g@a.h:1:23", "3:23 redecl g@a.h:1:23"],
    ),
    (
        "variable",
        ["extern int v;", "extern int v;"],
        "int v = 3;",
        &["b.h:1:12 redecl v@a.h:1:12", "3:5 redecl v@a.h:1:12"],
    ),
    // A redeclaration that does not define the class is `elaborated`.
    (
        "class",
        ["struct S;", "struct S;"],
        "struct S { };\nstruct S;",
        &["b.h:1:8 elaborated S@a.h:1:8", "3:8 redecl S@a.h:1:8", "4:8 elaborated S@a.h:1:8"],
    ),
    // So is a friend; as the first declaration it is a target like any other.
    (
        "friend-first",
        ["struct F { friend int g(int); };", "int g(int);"],
        "int g(int) { return 3; }",
        &["b.h:1:5 redecl g@a.h:1:23", "3:5 redecl g@a.h:1:23"],
    ),
    (
        "friend-later",
        ["int g(int);", "struct F { friend int g(int); };"],
        "int g(int) { return 3; }",
        &["b.h:1:23 elaborated g@a.h:1:5", "3:5 redecl g@a.h:1:5"],
    ),
    (
        "block-scope-extern-first",
        ["namespace n { inline void h() { extern int g(int); } }", "namespace n { int g(int); }"],
        "namespace n { int g(int) { return 3; } }",
        &["b.h:1:19 redecl n::h()::g@a.h:1:44", "3:19 redecl n::h()::g@a.h:1:44"],
    ),
    // The one of a function template that is not instantiated declares nothing
    // yet.
    (
        "block-scope-extern-of-a-template",
        ["template<class T> void h() { extern int g(int); }", "int g(int);"],
        "int g(int) { return 3; }",
        &["3:5 redecl g@b.h:1:5"],
    ),
    // The predeclared declaration has no file.
    (
        "predeclared",
        ["void* operator new(decltype(sizeof 0));", ""],
        "void* operator new(decltype(sizeof 0));",
        &["a.h:1:7 redecl operator new@?", "3:7 redecl operator new@?"],
    ),
];

#[test]
fn a_redecl_row_names_the_first_declaration() {
    for (level, args) in
        [("22", ["-fclang-compat=22", "-std=c++20"]), ("19", ["-fclang-compat=19", "-std=c++17"])]
    {
        for (name, headers, main, expected) in CASES {
            let name = format!("redecl-target-{level}-{name}");
            assert_eq!(rows(&name, &args, *headers, main), *expected, "{name}");
        }
    }
}
