//! A class made from no template is on a list where its reader does not name
//! it (spec/ast.md §18.14.11, WP-6465). `-DEDIT` adds a constructor to such a
//! class and changes the answer of the key.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

fn dump(dir: &Path, level: &str, edit: bool, source: &str) -> String {
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fsyntax-only"])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .args(edit.then_some("-DEDIT"))
        .arg("a.cpp")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "level {level}, edit {edit}:\n{source}{stderr}");
    String::from_utf8(out.stdout).unwrap()
}

/// Whether the one key whose text starts with `of` is certified.
fn certified(dump: &str, of: &str) -> bool {
    let start = format!("keys  key={of}@");
    let line = dump.lines().find(|l| l.starts_with(&start) && l.contains(" rows="));
    line.unwrap_or_else(|| panic!("no key {of}:\n{dump}")).ends_with(" cert=1")
}

/// The readers with a line for the class `class`: `key` or `in=...`. The
/// class's own members and those of `SC` do not count: nothing leads to them.
fn readers<'a>(dump: &'a str, class: &str) -> Vec<&'a str> {
    let line = format!("{class}@");
    let of = |l: &'a str| {
        let (head, read) = l.split_once(" reads-class=").or_else(|| l.split_once(" class="))?;
        let own = [format!("in={class}::"), "in=SC::".to_string()];
        let head = head.strip_prefix("keys  ").or_else(|| head.strip_prefix("reads-class  "))?;
        (read.starts_with(&line) && !own.iter().any(|o| head.starts_with(o.as_str())))
            .then_some(head)
    };
    dump.lines().filter_map(of).collect()
}

/// `X` can be made from an `SC` through `Meta *`, and with the edit directly.
/// `Hid::pick` asks for that conversion and does not name `X` at the call.
const HOLDERS: &str = "struct Meta { }; struct Other { };\n\
    struct SC { constexpr operator Meta *() const { return nullptr; } };\n\
    struct X {\n  int v;\n  constexpr X(Meta *) : v(1) { }\n  constexpr X(Other *) : v(2) { }\n\
    #ifdef EDIT\n  constexpr X(const SC &) : v(7) { }\n#endif\n};\n\
    struct Hid {\n  static constexpr int pick(X x) { return x.v; }\n\
    \x20 static constexpr int pick(...) { return 3; }\n};\n\
    template<class T, T v> struct IC { static constexpr T value = v; };\n";

/// What the key relies on: a name, the declarations, and the expression the
/// key asks about. In the first program of a pair the part that the key
/// relies on writes `X`; in the second only another part does.
const PROGRAMS: [(&str, [(&str, &str); 2]); 14] = [
    (
        "function body",
        [
            ("constexpr int f(int) { return X(SC{}).v; }", "f(1) + 0 * sizeof(T)"),
            (
                "constexpr int f(X *, int) { return Hid::pick(SC{}); }\n\
                 constexpr int f(int i) { return f(nullptr, i); }",
                "f(1) + 0 * sizeof(T)",
            ),
        ],
    ),
    (
        "function body, X in the declaration",
        [
            ("constexpr int f(X *) { return X(SC{}).v; }", "f(nullptr) + 0 * sizeof(T)"),
            ("constexpr int f(X *) { return Hid::pick(SC{}); }", "f(nullptr) + 0 * sizeof(T)"),
        ],
    ),
    (
        "class",
        [
            ("struct A { char a[X(SC{}).v]; };", "sizeof(A) + 0 * sizeof(T)"),
            ("struct A { char a[Hid::pick(SC{})]; static X *p; };", "sizeof(A) + 0 * sizeof(T)"),
        ],
    ),
    (
        "constructor",
        [
            ("struct A { int m; constexpr A(int) : m(X(SC{}).v) { } };", "A(1).m + 0 * sizeof(T)"),
            (
                "struct A { int m; constexpr A(int, X * = nullptr) : m(Hid::pick(SC{})) { } };",
                "A(1).m + 0 * sizeof(T)",
            ),
        ],
    ),
    (
        "default argument",
        [
            ("constexpr int f(int x = X(SC{}).v) { return x; }", "f() + 0 * sizeof(T)"),
            (
                "constexpr int f(int x = Hid::pick(SC{})) { return x + 0 * sizeof(X); }",
                "f() + 0 * sizeof(T)",
            ),
        ],
    ),
    (
        "enumerator",
        [
            ("enum E { e = X(SC{}).v };", "e + 0 * sizeof(T)"),
            ("enum E { e = Hid::pick(SC{}), e2 = X(SC{}).v };", "e + 0 * sizeof(T)"),
        ],
    ),
    (
        "member initializer",
        [
            ("struct A { int m = X(SC{}).v; };", "A{}.m + 0 * sizeof(T)"),
            ("struct A { int m = Hid::pick(SC{}); X *p = nullptr; };", "A{}.m + 0 * sizeof(T)"),
        ],
    ),
    (
        "exception specification",
        [
            ("int f(int) noexcept(X(SC{}).v == 1);", "noexcept(f(1)) + 0 * sizeof(T)"),
            (
                "int f(int, X * = nullptr) noexcept(Hid::pick(SC{}) == 3);",
                "noexcept(f(1)) + 0 * sizeof(T)",
            ),
        ],
    ),
    (
        "body of a template",
        [
            ("template<class U> constexpr int f(U) { return X(SC{}).v; }", "f(T{})"),
            (
                "template<class U> constexpr int f(U, X * = nullptr) { return Hid::pick(SC{}); }",
                "f(T{})",
            ),
        ],
    ),
    (
        "default argument of a template",
        [
            ("template<class U> constexpr int f(U, int x = X(SC{}).v) { return x; }", "f(T{})"),
            (
                "template<class U> constexpr int f(U, int x = Hid::pick(SC{})) {\n\
                 \x20 return x + 0 * sizeof(X);\n}",
                "f(T{})",
            ),
        ],
    ),
    (
        "member initializer of a template",
        [
            ("template<class U> struct A { int m = X(SC{}).v; };", "A<T>{}.m"),
            (
                "template<class U> struct A { int m = Hid::pick(SC{}); X *p = nullptr; };",
                "A<T>{}.m",
            ),
        ],
    ),
    (
        "variable template",
        [
            ("template<class U> constexpr int d = X(SC{}).v;", "d<T>"),
            ("template<class U> constexpr int d = Hid::pick(SC{});", "d<T>"),
        ],
    ),
    (
        "variable",
        [
            ("constexpr int d = X(SC{}).v;", "d + 0 * sizeof(T)"),
            (
                "constexpr int d = Hid::pick(SC{});\nconstexpr int other = X(SC{}).v;",
                "d + 0 * sizeof(T)",
            ),
        ],
    ),
    (
        "variable, X in the initializer or nowhere",
        [
            ("constexpr int d = sizeof(X) + Hid::pick(SC{});", "d + 0 * sizeof(T)"),
            ("constexpr int d = Hid::pick(SC{});", "d + 0 * sizeof(T)"),
        ],
    ),
];

/// The answer of the key depends on `X`. Where the reached part does not
/// write `X`, a certified key has a line for it: a name in another part of
/// the declaration is none.
#[test]
fn a_class_written_in_another_part_is_listed() {
    let dir = scratch("unnamed-class-parts");
    let mut faults = Vec::new();
    for (name, pair) in PROGRAMS {
        for (elsewhere, (declarations, asks)) in [(false, pair[0]), (true, pair[1])] {
            // The edit changes the answer.
            let (old, new) = match (name, elsewhere) {
                ("exception specification", _) => (1, 0),
                ("variable, X in the initializer or nowhere", false) => (7, 11),
                (_, false) => (1, 7),
                (_, true) => (3, 7),
            };
            let source = format!(
                "{HOLDERS}{declarations}\ntemplate<class T> using K = IC<int, {asks}>;\n\
                 #ifdef EDIT\nstatic_assert(K<int>::value == {new});\n\
                 #else\nstatic_assert(K<int>::value == {old});\n#endif\n"
            );
            for level in ["22", "19"] {
                let [before, after] = [false, true].map(|edit| dump(&dir, level, edit, &source));
                // `Hid::pick` reads `X` in its own body, too: that line does not
                // say what the key relies on. After the edit a row for the
                // constructor names `X`.
                let other = |r: &&str| !r.starts_with("in=Hid::");
                if elsewhere && certified(&before, "alias:K") {
                    if !readers(&before, "X").iter().any(other) {
                        faults.push(format!("{name}, level {level}: certified, X on no list"));
                    }
                    if readers(&after, "X").is_empty() {
                        faults.push(format!("{name}, level {level}, after the edit: no list"));
                    }
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// The default argument of a function template's parameter asks for a
/// conversion to `Tag`, the parameter of an overload that loses. Each concept
/// or base clause that calls the template lists the class.
#[test]
fn a_default_argument_of_a_function_template_lists_the_class_it_read() {
    let dir = scratch("unnamed-class-default");
    let source = "struct A { };\n\
        struct Tag {\n  Tag() = default;\n#ifdef EDIT\n  Tag(const A &);\n#endif\n};\n\
        struct Loser {\n  static char pick(Tag, int);\n  static char (&pick(...))[2];\n};\n\
        template<class T, int N = sizeof(Loser::pick(T{}, 0))> constexpr int fd() { return N; }\n\
        template<int N> struct IC { static constexpr int v = N; };\n\
        template<class T> concept CF = fd<T>() == 2;\n\
        template<class T> struct B0 : IC<fd<T>()> { };\n\
        #ifdef EDIT\nstatic_assert(!CF<A> && B0<A>::v == 1);\n\
        #else\nstatic_assert(CF<A> && B0<A>::v == 2);\n#endif\n";
    for level in ["22", "19"] {
        for edit in [false, true] {
            let text = dump(&dir, level, edit, source);
            for of in ["sat:CF", "base-clause:B0"] {
                assert!(certified(&text, of), "{of}, level {level}, edit {edit}:\n{text}");
                let at = format!("key={of}@");
                let listed = readers(&text, "Tag").iter().any(|r| r.starts_with(&at));
                assert!(listed, "{of}, level {level}, edit {edit}:\n{text}");
            }
        }
    }
}

/// The key asks for the return type of `g`, which reads `X`. The body of `g`
/// has a row for a constructor of `X`, and no row leads from the key to the
/// body: that name does not stand for the line of the declaration.
#[test]
#[ignore = "WP-6465: the rows without a token are not told apart by part yet"]
fn a_row_of_another_part_is_no_name() {
    let dir = scratch("unnamed-class-row-part");
    let source = format!(
        "{HOLDERS}struct Take {{ static constexpr int f(X x) {{ return x.v; }} }};\n\
         constexpr Meta *meta = nullptr;\n\
         constexpr IC<int, Hid::pick(SC{{}})> g() {{ Take::f(meta); return {{ }}; }}\n\
         template<class T> using K = IC<int, decltype(g())::value + 0 * sizeof(T)>;\n\
         #ifdef EDIT\nstatic_assert(K<int>::value == 7);\n\
         #else\nstatic_assert(K<int>::value == 3);\n#endif\n"
    );
    for level in ["22", "19"] {
        let text = dump(&dir, level, false, &source);
        let listed = readers(&text, "X");
        let listed = listed.iter().any(|r| r.starts_with("in=g@") && r.ends_with("declaration"));
        assert!(!certified(&text, "alias:K") || listed, "level {level}:\n{text}");
    }
}
