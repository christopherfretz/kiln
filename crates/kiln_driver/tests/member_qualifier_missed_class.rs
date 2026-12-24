//! The class that the first name of a member access's qualifier is looked up
//! in first (spec/ast.md §18.9.1, WP-5661): a row says that the object's class
//! does not have the name (`missed_class`), or that it has (`how` `Member` and
//! `naming_class`). Every test has two programs that differ only by a
//! declaration in that class, which changes the program's answer, so that a
//! reader that rechecks the recorded lookups of a certified key sees it.

#![forbid(unsafe_code)]

mod scratch;

use scratch::scratch;
use std::path::Path;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";
const LEVELS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const HEAD: &str = "\
template <class T> T dv() noexcept;
struct A { char size; int m(); int o(int); int o(char); template <class U> int f(); };
struct Z { int size; int m(); int o(int); int o(char); template <class U> int f(); };
template <class T> struct P { T *operator->() const; };
template <class T> struct PP { P<T> operator->() const; };
template <class...> using V = void;
template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
";

/// Runs kiln++ in `dir`: its standard output and error, and whether it
/// accepted the program.
fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

/// The dump of `src` with keys, which must be accepted.
fn dump(dir: &Path, level: &str, src: &str) -> String {
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let args = ["-std=c++20", TARGET, level, "-fsyntax-only", "-fkiln-written-ref-keys"];
    let (ok, out, err) = run(dir, &[&args[..], &["-fkiln-dump-written-refs", "t.cpp"]].concat());
    assert!(ok, "{level}: {err}\n{src}");
    out
}

/// The keys with a row on the line of `src` marked `/*P*/`, each with
/// whether it is certified and its rows of the first name of the qualifier
/// (`name`); `spec=` rows count as one key.
fn first_name_rows(src: &str, dump: &str, name: &str) -> Vec<(String, bool, Vec<String>)> {
    let line = 1 + src.lines().position(|l| l.contains("/*P*/")).unwrap();
    let rows: Vec<&str> = dump
        .lines()
        .filter(|l| l.starts_with(&format!("{line}:")) && !l.contains(" in="))
        .collect();
    let first = |l: &&&str| l.contains(&format!("  nns  '{name}' ")) && !l.contains(" q=");
    let mut keys = Vec::new();
    for l in dump.lines().filter_map(|l| l.strip_prefix("keys  key=")) {
        let key = l.split(" rows=").next().unwrap();
        let mark = format!(" key={key}");
        let has = |r: &&&str| {
            r.split_once(&mark).is_some_and(|(_, rest)| rest.is_empty() || rest.starts_with(' '))
        };
        if rows.iter().any(|r| has(&r)) {
            let mine = rows.iter().filter(has).filter(first).map(|r| (*r).to_owned()).collect();
            keys.push((key.to_owned(), l.contains(" cert=1"), mine));
        }
    }
    let spec: Vec<String> = rows
        .iter()
        .filter(|r| r.contains(" spec="))
        .filter(first)
        .map(|r| (*r).to_owned())
        .collect();
    if !spec.is_empty() {
        keys.push(("(spec)".to_owned(), true, spec));
    }
    keys
}

/// `program(class)` with `class` one of `without` and `with`, the class `S`
/// of the object without and with the name `name`: the answer `R` is `values`,
/// and every certified key with the access says that the name was missed in a
/// class, or found in one. `(count, at_least)` keys have a row.
fn pair(what: &str, name: &str, (without, with): (&str, &str), values: [i32; 2], program: &str) {
    let dir = scratch(&format!("missed_class_{what}"));
    for level in LEVELS {
        for (class, value, words) in [
            (without, values[0], [" missed=", " missed="]),
            (with, values[1], [" naming=", " how=member"]),
        ] {
            let src = format!("{HEAD}{class}\n{program}\nstatic_assert(R == {value});\n");
            let text = dump(&dir, level, &src);
            let keys = first_name_rows(&src, &text, name);
            let said = |r: &String| words.iter().any(|w| r.contains(w));
            assert!(keys.iter().any(|k| k.2.iter().any(said)), "{what} {level}: {keys:#?}\n{src}");
            for (key, certified, rows) in &keys {
                assert!(
                    !certified || rows.iter().any(said),
                    "{what} {level}: {key} {rows:#?}\n{src}"
                );
            }
        }
    }
}

/// Where the class has the name: in itself, in a base, in a base that
/// depends on its arguments, in one that a partial specialization of a base
/// has, and in a second base (ambiguous then).
const CLASSES: [(&str, &str, &str); 4] = [
    ("own", "struct S : Z {};", "struct S : Z { using A = ::Z; };"),
    (
        "base",
        "struct Y {}; struct S : Y, Z {};",
        "struct Y { using A = ::Z; }; struct S : Y, Z {};",
    ),
    (
        "dependent_base",
        "template <class W> struct Y {}; template <class W> struct SS : Y<W>, Z {}; using S = SS<int>;",
        "template <class W> struct Y { using A = ::Z; }; template <class W> struct SS : Y<W>, Z {}; using S = SS<int>;",
    ),
    (
        "partial_specialization",
        "template <class W> struct Y { using A = ::Z; }; template <class W> struct Y<W *> {}; template <class W> struct SS : Y<W *>, Z {}; using S = SS<int>;",
        "template <class W> struct Y {}; template <class W> struct Y<W *> { using A = ::Z; }; template <class W> struct SS : Y<W *>, Z {}; using S = SS<int>;",
    ),
];

/// The programs around an access `@`, whose answer is 4 when it is valid.
const HOSTS: [(&str, &str); 9] = [
    (
        "trailing_return",
        "template <class T> auto f(int) -> decltype(@);\ntemplate <class T> void f(...);\nconstexpr int R = same<decltype(f<S>(0)), void> ? 1 : 4;",
    ),
    (
        "leading_return",
        "template <class T> decltype(@) f(int);\ntemplate <class T> void f(...);\nconstexpr int R = same<decltype(f<S>(0)), void> ? 1 : 4;",
    ),
    ("concept", "template <class T> concept C = requires { @; };\nconstexpr int R = C<S> ? 4 : 1;"),
    (
        "partial_specialization",
        "template <class T, class = void> struct M { static constexpr int v = 1; };\ntemplate <class T> struct M<T, V<decltype(@)>> { static constexpr int v = 4; };\nconstexpr int R = M<S>::v;",
    ),
    (
        "noexcept_specifier",
        "template <class T> void k(T) noexcept(requires { @; });\nconstexpr int R = noexcept(k(dv<S>())) ? 4 : 1;",
    ),
    (
        "default_argument",
        "template <class T> constexpr int k(int n = requires { @; } ? 4 : 1) { return n; }\nconstexpr int R = k<S>();",
    ),
    (
        "default_template_argument",
        "template <class T, class = decltype(@)> constexpr int f(int) { return 4; }\ntemplate <class T> constexpr int f(...) { return 1; }\nconstexpr int R = f<S>(0);",
    ),
    (
        "alias",
        "template <class T> using W = decltype(@);\ntemplate <class T, class = W<T>> constexpr int f(int) { return 4; }\ntemplate <class T> constexpr int f(...) { return 1; }\nconstexpr int R = f<S>(0);",
    ),
    (
        "body",
        "template <class T> constexpr int k() { return requires { @; } ? 4 : 1; }\nconstexpr int R = k<S>();",
    ),
];

/// `program` of a host around `access`, on a line of its own.
fn host(program: &str, access: &str) -> String {
    program.replace('@', &format!("\n/*P*/ {access}\n"))
}

/// A definition that finds `::A`, whose class `S` does not have: the access
/// is invalid. With the name in `S`, it is valid.
#[test]
fn a_name_added_to_the_objects_class() {
    for (h, program) in HOSTS {
        for (c, without, with) in CLASSES {
            for (o, object) in [("pointer", "dv<T *>()->"), ("dot", "dv<T>().")] {
                let program = host(program, &format!("{object}A::size"));
                pair(&format!("{h}_{c}_{o}"), "A", (without, with), [1, 4], &program);
            }
        }
    }
}

/// The object: a reference, and what the last of one or two `operator->`
/// gives. The class searched is `S`, not a pointer class on the way.
#[test]
fn the_class_an_arrow_gives() {
    let class = ("struct S : Z {};", "struct S : Z { using A = ::Z; };");
    for (o, object) in
        [("reference", "dv<T &>()."), ("arrow", "dv<P<T>>()->"), ("two_arrows", "dv<PP<T>>()->")]
    {
        for (h, program) in [HOSTS[0], HOSTS[2], HOSTS[3]] {
            let program = host(program, &format!("{object}A::size"));
            pair(&format!("{o}_{h}"), "A", class, [1, 4], &program);
        }
    }
}

/// What the qualifier begins with (a namespace, a typedef, a name found
/// nowhere else) and what follows it (a function, an overload set, a member
/// template).
#[test]
fn every_first_name_and_member() {
    let names = "namespace N { struct A { char size; }; }\nusing AL = A;\n";
    for (what, name, access, added) in [
        ("namespace", "N", "N::A::size", "struct N { using A = ::Z; };"),
        ("typedef", "AL", "AL::size", "using AL = ::Z;"),
        ("nowhere", "Q", "Q::size", "using Q = ::Z;"),
        ("function", "A", "A::m()", "using A = ::Z;"),
        ("overload_set", "A", "A::o(1)", "using A = ::Z;"),
        ("member_template", "A", "A::template f<int>()", "using A = ::Z;"),
    ] {
        let class = (
            &*format!("{names}struct S : Z {{}};"),
            &*format!("{names}struct S : Z {{ {added} }};"),
        );
        for (h, program) in [HOSTS[0], HOSTS[2], HOSTS[3]] {
            for (o, object) in [("pointer", "dv<T *>()->"), ("dot", "dv<T>().")] {
                let program = host(program, &format!("{object}{access}"));
                pair(&format!("{what}_{h}_{o}"), name, class, [1, 4], &program);
            }
        }
    }
}

/// The definition finds `X::A` through the class the template is a member
/// of: the row has the class that does not have the name beside that route.
#[test]
fn a_name_of_the_enclosing_class() {
    let class = ("struct S : Z {};", "struct S : Z { struct A {}; };");
    let program = "struct X { using A = Z;\ntemplate <class T> static auto f(int) -> decltype(\n/*P*/ dv<T *>()->A::size\n);\ntemplate <class T> static void f(...); };\nconstexpr int R = same<decltype(X::f<S>(0)), void> ? 4 : 1;";
    pair("enclosing", "A", class, [1, 4], program);
}

/// A namespace renamed with every use of it (`legacy` to `acme`): a class the
/// object derives from has a member with the old name, which was found and is
/// missed after, or with the new one, which was missed and is found after.
#[test]
fn a_renamed_namespace() {
    let old = "namespace NS { struct B { constexpr int m() const { return 4; } }; struct OB { constexpr int m() const { return 50; } }; }
struct Hides : NS::OB { struct legacy { typedef ::NS::OB B; }; };";
    let new = "namespace NS { struct B { constexpr int m() const { return 1; } }; struct OB { constexpr int m() const { return 2; } }; typedef B Base; }
struct Hides { struct acme { typedef ::NS::OB Base; }; };";
    for (o, object) in [
        ("arrow", "h.p->"),
        ("parenthesized", "(h.p)->"),
        ("dereferenced", "(*h.p)."),
        ("pointer_to_member_class", "hp->p->"),
        ("array", "h.a[0]->"),
        ("reference", "h.r."),
        ("temporary", "H{this, *this, {this}}.p->"),
        ("local_class", "l.p->"),
    ] {
        for (what, names, bases, access, values) in [
            ("found", old, "T, ::NS::B", "NS::B::m()", [50, 4]),
            ("missed", new, "T, ::NS::B, ::NS::OB", "NS::Base::m()", [1, 2]),
        ] {
            let dir = scratch(&format!("missed_class_renamed_{what}_{o}"));
            for level in LEVELS {
                for (name, value) in [("legacy", values[0]), ("acme", values[1])] {
                    let src = format!(
                        "{HEAD}{names}
template <class T> struct C : {bases} {{
  struct H {{ C *p; C &r; C *a[1]; }};
  constexpr int g() {{ H h{{this, *this, {{this}}}}; H *hp = &h; struct L {{ C *p; }} l{{this}}; (void)hp; (void)l; return
/*P*/ {object}{access};
}} }};
constexpr int f() {{ C<Hides> c; return c.g(); }}
static_assert(f() == {value});
"
                    )
                    .replace("NS", name);
                    let rows = first_name_rows(&src, &dump(&dir, level, &src), name);
                    let found = value == 50 || value == 2;
                    let words = if found { " how=member" } else { " missed=" };
                    assert!(
                        rows.iter().any(|k| k.2.iter().any(|r| r.contains(words))),
                        "{what} {o} {level} {name}: {rows:#?}\n{src}"
                    );
                }
            }
        }
    }
}

/// The class travels with the rows: a PCH, a replayed module unit, a
/// declaration image and a header unit give those of the text.
#[test]
fn carried_like_the_text() {
    let dir = scratch("missed_class_carried");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let head = format!(
        "{HEAD}struct S : Z {{}};
struct F : Z {{ using A = ::Z; }};
template <class T> auto fn(int) -> decltype(dv<T *>()->A::size);
template <class T> void fn(...);
template <class T> concept C = requires {{ dv<T>().A::m(); }};
template <class T> int g(T *p) {{ return requires {{ p->A::size; }}; }}
inline int here() {{ return sizeof(decltype(fn<F>(0))) + C<S> + C<F> + same<decltype(fn<S>(0)), void> + g((S *)0) + g((F *)0); }}
"
    );
    let main = "int use() { return here(); }\n";
    write("h.h", &head);
    write("text.cpp", &format!("#include \"h.h\"\n{main}"));
    write("use.cpp", main);
    write("hu.cpp", &format!("import \"h.h\";\n{main}"));
    write("n.cppm", &format!("export module n; export {{ {head} }}"));
    write("imp.cpp", &format!("import n;\n{main}"));
    for level in LEVELS {
        let go = |args: &[&str]| {
            let common = ["-std=c++20", TARGET, level, "-fkiln-written-ref-keys"];
            let (ok, out, err) = run(&dir, &[&common, args].concat());
            assert!(ok, "{level} {args:?}: {err}");
            (out, err)
        };
        // What each row says of the class, by the key or specialization.
        let read = |args: &[&str], notice: &str| {
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
            let (out, err) = go(&[&dump, args].concat());
            assert!(err.contains(notice), "{level} {args:?}: no \"{notice}\" in {err}");
            let mut rows: Vec<String> = out
                .lines()
                .filter(|l| l.contains("  nns  'A' ") && !l.contains(" in="))
                .map(|l| l.split_once("  nns  ").unwrap().1.replace("h.h:", ""))
                .collect();
            rows.sort();
            rows
        };
        let text = read(&["text.cpp"], "");
        let count = |rows: &[String], w: &str| rows.iter().filter(|r| r.contains(w)).count();
        assert!(count(&text, " missed=S@") >= 3, "{level}: {text:#?}");
        assert!(count(&text, " how=member") >= 3, "{level}: {text:#?}");
        go(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = read(&["-include-pch", "h.pch", "use.cpp"], "snapshot matches; restoring it");
        assert_eq!(pch, text, "{level} PCH");
        go(&["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image", "--precompile", "n.cppm", "-o", "n.pcm"]);
        let replayed = read(&["-fno-kiln-bmi-image", "-fmodule-file=n=n.pcm", "imp.cpp"], "");
        assert_eq!(
            count(&replayed, " missed="),
            count(&text, " missed="),
            "{level}: {replayed:#?}"
        );
        go(&["-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "n.pcm"]);
        let used = "imported 'n' from its declaration image";
        let image = read(&["-fkiln-bmi-image", "-fmodule-file=n=n.pcm", "imp.cpp"], used);
        assert_eq!(image, replayed, "{level} image");
        go(&["-fkiln-bmi-image", "-fmodule-header", "h.h", "-o", "h.pcm"]);
        let unit = read(
            &["-fkiln-bmi-image", "-fmodule-file=h.pcm", "hu.cpp"],
            "from its declaration image",
        );
        assert_eq!(unit, text, "{level} header unit");
    }
}
