//! The arguments of a call that a failed constraint left out, or that kiln
//! did substitute although the call failed (spec/ast.md §18.14.15, "What was
//! reached" and `parameter-only`, WP-6247). An argument that is nothing but a
//! parameter is listed and does not count; any other one counts. g++ 13, 14
//! and 16.1 go on into the arguments of a member call whose name is not
//! found, so `static_cast<U &&>(u)` with a class type completes that class
//! there, while clang 19, 22 and kiln stop at the name.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const COMMON: &str = "\
template <class T> struct X { T *p; };
template <class T> struct Y { using type = T; };
template <class T> using Same = T;
enum class E { a };
namespace n {
int f(char *, float);
int f(char *, double);
int f3(char *, float);
template <class T> int f3(T, int, int, int = 0);
int f2(char *, float);
template <class T> int f2(T, int);
int fd(char *, float);
template <class T> int fd(T, int, int = 0);
int fv(char *, float);
template <class T> int fv(T *, T, ...);
int fp(char *, float);
template <class T, class... R> int fp(T *, T, R...);
template <class T> int g(T, float);
int z1(char *, float);
template <class T> int z1(Y<T>, int, int, int);
int z2(char *, float);
template <class T> int z2(const Y<T> &);
int z3(char *, float);
template <class T> int z3(int, int, Y<T> *);
int z4(char *, float);
template <class T> int z4(T *, const T &, T &&, Y<int>);
int z5(char *, float);
template <class T> int z5(Same<T> *);
struct M { static int s(float); static int s(double); template <class T> static int t(T, float, int); };
}
namespace u { using n::f; using n::f2; }
";

/// What the dump says of a key: its account, its certificate, and the words
/// of the places it left out.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    unaccounted: String,
    cert: bool,
    words: Vec<String>,
}

/// A place that counts.
const COUNTS: (bool, &[&str]) = (false, &["unknown"]);
/// The place and the nested requirement around it.
const COUNT_TWICE: (bool, &[&str]) = (false, &["unknown", "unknown"]);
/// A place that is listed and does not count.
const LISTED: (bool, &[&str]) = (true, &["parameter-only"]);
/// Nothing was left out.
const NONE: (bool, &[&str]) = (true, &[]);

/// A concept over `T` and `U`, its arguments, and what its key says.
type Form = (&'static str, &'static str, (bool, &'static [&'static str]));

/// `T` has no member `foo`: the arguments are left out.
const NO_SUCH_MEMBER: &[Form] = &[
    ("requires(T &&t, U &&u) { static_cast<T &&>(t).foo(u); }", "int *, X<int>", LISTED),
    ("requires(T &&t, U &&u) { static_cast<T &&>(t).foo((u)); }", "int *, X<int>", LISTED),
    ("requires(T t, U u) { t.foo(u); }", "int *, X<int>", LISTED),
    ("requires(T t, U u) { t.foo(6, u, u); }", "int *, X<int>", LISTED),
    ("requires(T t, U u) { { t.foo(u) } noexcept; }", "int *, X<int>", LISTED),
    ("requires(T t, U u) { t; t.foo(u); }", "int *, X<int>", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> *", LISTED),
    ("requires(T t, U &&u) { t.foo((static_cast<U &&>((u)))); }", "int *, X<int> *", LISTED),
    ("requires(T t, U u) { t.foo(static_cast<U &>(u)); }", "int *, X<int> **", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> *&", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> (*)(X<int>)", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, int", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, const double", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, E", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, decltype(nullptr)", LISTED),
    // A cast of a class, a reference to one and a pointer to member can
    // complete a class. g++ does, and a definition of it is seen.
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int>", COUNTS),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> &", COUNTS),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, int X<int>::*", COUNTS),
    ("requires(T t, U u) { t.foo(sizeof(u)); }", "int *, X<int>", COUNTS),
    // No parameter alone, or not of this requires-expression.
    ("requires(T t, U u) { t.foo(u, sizeof(u)); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { t.foo(U()); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { t.foo((U)u); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<U>(u)); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<Same<U> &>(u)); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<const U &>(u)); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(X<U>()); }", "int *, X<int>", COUNTS),
    ("requires(U u) { requires requires(T t) { t.foo(u); }; }", "int *, X<int>", COUNT_TWICE),
    // A place outside the arguments of the failed call.
    ("requires(T t, U u) { t.foo(u); sizeof(X<U>); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { t.foo(u); t.foo(u); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { t.foo(u), sizeof(X<U>); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { sizeof(t.foo(u)) + sizeof(X<U>); }", "int *, X<int>", COUNTS),
];

/// The candidates were found, none fits, and every argument was substituted
/// before that: nothing is left out. A template that can take that number of
/// arguments can have a constraint that a level checks and another does not.
const NO_CANDIDATE_FITS: &[Form] = &[
    ("requires(T t, U u) { n::f(u, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { ::n::f(u, sizeof(X<T>), t); }", "int *, char *", NONE),
    ("requires(T t, U u) { u::f(u, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { n::f3(u, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { n::f3(u, t, t, t, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { n::f3(u, t, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::f3(u, t, t, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::f2(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { u::f2(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::fd(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::fv(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::fp(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::g(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::g<U>(u, t, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::M::t(u, t); }", "int *, char *", COUNTS),
    // g++ 13 deduces from the arguments before it counts them: a parameter
    // that names a class template completes the class of an argument.
    ("requires(T t, U u) { n::z1(u, t); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { n::z2(u, t); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { n::z3(u, t); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { n::z4(u, t); }", "int *, X<int>", NONE),
    ("requires(T t, U u) { n::z5(u, t); }", "int *, X<int>", COUNTS),
    // The row of a failed call of a class member does not say what was found.
    ("requires(T t, U u) { n::M::s(t); }", "int *, char *", COUNTS),
    // The failure is another one.
    ("requires(T t, U u) { T::f(u, sizeof(X<U>)); }", "int *, char *", COUNTS),
    (
        "requires(T t, U u) { n::f(u, sizeof(typename T::x), sizeof(X<U>)); }",
        "int *, char *",
        COUNTS,
    ),
    ("requires(T t, U u) { n::f(u, t); sizeof(X<U>); }", "int *, char *", COUNTS),
];

fn kiln(dir: &Path, level: u32, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// What the dump says of the one key of concept `name`.
fn said(dump: &str, name: &str) -> Said {
    let of = format!("keys  key=sat:{name}@");
    let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with(&of)).collect();
    let word =
        |l: &str, w: &str| l.rsplit_once(w).map(|(_, v)| v.split(' ').next().unwrap().to_owned());
    let account: Vec<&&str> = lines.iter().filter(|l| l.contains(" cert=")).collect();
    assert_eq!(account.len(), 1, "{name}: {lines:?}");
    Said {
        unaccounted: word(account[0], " unaccounted=").unwrap(),
        cert: word(account[0], " cert=").unwrap() == "1",
        words: lines
            .iter()
            .filter(|l| l.contains(" skipped-at="))
            .map(|l| word(l, " reason=").unwrap())
            .collect(),
    }
}

fn unit(forms: &[Form]) -> (String, String) {
    let mut concepts = COMMON.to_owned();
    let mut uses = String::new();
    for (i, (body, args, _)) in forms.iter().enumerate() {
        writeln!(concepts, "template <class T, class U> concept C{i} = {body};").unwrap();
        writeln!(uses, "static_assert(!C{i}<{args}>);").unwrap();
    }
    (concepts, uses)
}

fn check(dump: &str, forms: &[Form], tag: &str) {
    for (i, (body, args, (cert, words))) in forms.iter().enumerate() {
        let is = said(dump, &format!("C{i}"));
        let tag = format!("{tag}: <{args}> {body}: {is:?}");
        assert_eq!(
            (is.cert, is.words.iter().map(String::as_str).collect::<Vec<_>>().as_slice()),
            (*cert, *words),
            "{tag}"
        );
        assert_eq!(is.unaccounted == "0", *cert, "{tag}");
    }
    assert!(!dump.contains("later-requirement"), "{tag}");
}

/// Each form by itself, in the text of the unit.
#[test]
fn one_form_at_a_time() {
    for (tag, forms) in [("member", NO_SUCH_MEMBER), ("fits", NO_CANDIDATE_FITS)] {
        for level in [19, 22] {
            for (i, &form) in forms.iter().enumerate() {
                let dir = scratch(&format!("left-{tag}-{level}-{i}"));
                let (concepts, uses) = unit(&[form]);
                fs::write(dir.join("u.cpp"), concepts + &uses).unwrap();
                let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
                check(&dump, &[form], &format!("{tag} {i}, level {level}"));
            }
        }
    }
}

/// The concepts in a precompiled header and in a module file, checked there
/// or in the unit.
#[test]
fn carried_through_a_header_and_a_module() {
    let forms = [NO_SUCH_MEMBER, NO_CANDIDATE_FITS].concat();
    let (concepts, uses) = unit(&forms);
    for level in [19, 22] {
        for (tag, inner, outer) in [("there", &uses[..], ""), ("here", "", &uses[..])] {
            let dir = scratch(&format!("left-carried-{tag}-{level}"));
            let file = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
            let tag = format!("{tag}, level {level}");
            file("h.h", format!("{concepts}{inner}"));
            file("u.cpp", format!("{outer}int z;\n"));
            let dump = |args: &[&str]| kiln(&dir, level, &[&DUMP[..], args].concat());
            let text = dump(&["-include", "h.h", "u.cpp"]);
            check(&text, &forms, &tag);
            let _ = kiln(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
            check(&dump(&["-include-pch", "h.pch", "u.cpp"]), &forms, &format!("{tag}, header"));
            file("m.cppm", format!("export module m;\nexport {{\n{concepts}{inner}}}\n"));
            file("t.cpp", format!("import m;\n{outer}int z;\n"));
            let image = "-fkiln-bmi-image";
            let _ = kiln(&dir, level, &[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let module = dump(&[image, "-fmodule-file=m=m.pcm", "t.cpp"]);
            check(&module, &forms, &format!("{tag}, module"));
        }
    }
}

/// The two programs that lost a true certificate (WP-6247), as a client
/// writes them: a pointer type without its own `<=>`, and the overloads of a
/// conversion.
#[test]
fn as_a_standard_library_writes_them() {
    const PLAIN: &str = "\
namespace std { struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1}; }
template <class T> concept Plain =
    requires(T &&t) { static_cast<T &&>(t) <=> static_cast<T &&>(t); } &&
    !requires(T &&t) { operator<=>(static_cast<T &&>(t), static_cast<T &&>(t)); } &&
    !requires(T &&t) { static_cast<T &&>(t).operator<=>(static_cast<T &&>(t)); };
static_assert(Plain<int *>);
";
    const FLOAT: &str = "\
namespace fmt {
enum class form { fixed };
int to_chars(char *, char *, float);
int to_chars(char *, char *, double, form, int);
template <class I> int to_chars(char *, char *, I, int = 10);
template <class T> concept Float =
    requires(T t, char *p) { fmt::to_chars(p, p, t, fmt::form::fixed, 6); };
}
static_assert(!fmt::Float<char *>);
";
    for level in [19, 22] {
        let dir = scratch(&format!("left-library-{level}"));
        for (name, text, words) in [("Plain", PLAIN, LISTED.1), ("fmt::Float", FLOAT, NONE.1)] {
            fs::write(dir.join("u.cpp"), text).unwrap();
            let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
            let is = said(&dump, name);
            assert_eq!(
                (is.cert, &is.words.iter().map(String::as_str).collect::<Vec<_>>()[..]),
                (true, words),
                "{name}, {level}: {is:?}"
            );
        }
    }
}
