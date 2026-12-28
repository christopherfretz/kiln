//! Accounts of `Satisfaction` keys by the form that writes the constraint
//! (spec/ast.md §18.14, WP-5645; [dcl.fct]/22, [temp.constr.decl]): each form
//! beside a control that writes the same constraint in a template-head.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const CONCEPT: &str = "template<class T> concept C = sizeof(T) > 0;\n";
const CONCEPT2: &str = "template<class T, class U> concept D = sizeof(T) == sizeof(U);\n\
    struct Y { using x = int; static constexpr bool v = true; static constexpr bool w = true; };\n\
    struct Z {};\n";
const ADL: &str = "namespace n { struct A {}; int hit(A); }\n";

/// The dump of `file`, each key's account without the skipped places
/// (spec/ast.md §18.14.15), which have tests of their own.
fn dump(dir: &Path, std: &str, level: &str, extra: &[&str], file: &str) -> String {
    without_skips(&run(dir, std, level, extra, file).0)
}

/// `text` with the skipped places taken out of each `unaccounted=<n>` that no
/// `unaccounted-silent=` line stands for. `cert=` stays as printed.
fn without_skips(text: &str) -> String {
    let silent: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|l| l.split_once(" unaccounted-silent="))
        .map(|(key, at)| (key, at.split(' ').next().unwrap()))
        .collect();
    let mut skipped: BTreeMap<&str, u32> = BTreeMap::new();
    for (key, at) in text.lines().filter_map(|l| l.split_once(" skipped-at=")) {
        let (at, reason) = at.split_once(" reason=").unwrap();
        if reason != "parameter-only" && !silent.contains(&(key, at)) {
            *skipped.entry(key).or_default() += 1;
        }
    }
    let mut out = String::new();
    for line in text.lines() {
        let split = line.split_once(" rows=").and_then(|(key, rest)| {
            let n = *skipped.get(key)?;
            let (rows, rest) = rest.split_once(" unaccounted=")?;
            let end = rest.find(' ')?;
            let all: u32 = rest[..end].parse().ok()?;
            Some(format!("{key} rows={rows} unaccounted={}{}", all.checked_sub(n)?, &rest[end..]))
        });
        out.push_str(split.as_deref().unwrap_or(line));
        out.push('\n');
    }
    out
}

/// The standard output and the standard error of a dump.
fn run(dir: &Path, std: &str, level: &str, extra: &[&str], file: &str) -> (String, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-fsyntax-only"])
        .args([format!("-std={std}"), format!("-fclang-compat={level}")])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .args(extra)
        .arg(file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{file} at {std}, level {level}:\n{stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr.into_owned())
}

/// The dump of `file` at C++20, level 22, and what `-v` says of the files that
/// the compiler read.
fn noted(dir: &Path, extra: &[&str], file: &str) -> (String, String) {
    run(dir, "c++20", "22", &[&["-v"], extra].concat(), file)
}

/// `text` without its `@line:column` and `@file:line:column` marks.
fn unplaced(text: &str) -> String {
    let mut parts = text.split('@');
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let mark = |c: char| c.is_ascii_alphanumeric() || "._:".contains(c);
        let end = part.find(|c| !mark(c)).unwrap_or(part.len());
        out.push_str(&part[part[..end].find("::").unwrap_or(end)..]);
    }
    out
}

/// The `Satisfaction` keys of the dump as
/// `<args> <rows, account, outcome, verdict>; <bindings>; <place>; <roots>`,
/// for the keys whose template's name has `of` in it.
fn keys(dump: &str, of: &str) -> Vec<String> {
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for line in dump.lines() {
        let Some(rest) = line.strip_prefix("keys").map(str::trim_start) else { continue };
        let Some(rest) = rest.strip_prefix("key=sat:") else { continue };
        let split = [" rows=", " place=", " made=", " root[", " unaccounted-silent=", " unlinked="]
            .iter()
            .filter_map(|f| rest.find(f))
            .min();
        let Some(split) = split else { continue };
        let (key, field) = rest.split_at(split);
        let field = field.trim_start();
        if field.starts_with("rows=") {
            out.push((key.to_owned(), field.to_owned(), Vec::new()));
        } else if let Some((_, _, fields)) = out.iter_mut().find(|(k, _, _)| k == key) {
            // A binding shows what it names, not where.
            let shown = match field.split_once('=') {
                Some((field @ ("made" | "unaccounted-silent"), row)) => {
                    let (_, row) = row.split_once(' ').unwrap();
                    format!("{field}={}", row.split(" spec=").next().unwrap())
                }
                _ => field.split(" in=").next().unwrap().to_owned(),
            };
            fields.push(unplaced(&shown));
        }
    }
    let mut found: Vec<String> = out
        .into_iter()
        .filter_map(|(key, mut text, mut fields)| {
            // The order of the bindings is the order the names are written in.
            fields.sort();
            for field in fields {
                text.push_str("; ");
                text.push_str(&field);
            }
            let at = key.rfind('@').unwrap_or(0);
            let args = at + key[at..].find('<').unwrap();
            unplaced(&key[..at]).contains(of).then(|| format!("{} {text}", unplaced(&key[args..])))
        })
        .collect();
    found.sort();
    found
}

/// Checks that `source` gives the keys `expected` for the templates named
/// like `of`, in every mode.
fn has_keys(name: &str, of: &str, source: &str, expected: &[&str]) {
    let dir = scratch(&format!("constraint-accounts-{name}"));
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for std in ["c++20", "c++23"] {
        for level in ["22", "19"] {
            let text = dump(&dir, std, level, &[], "a.cpp");
            assert_eq!(keys(&text, of), expected, "{name} at {std}, level {level}\n{text}");
        }
    }
}

/// `key` of a written template-head as an abbreviated template and a generic
/// lambda have it: the clause of these is not judged, which is one unaccounted
/// lookup more, and no certificate (WP-6101).
fn not_judged(key: &str) -> String {
    let (head, rest) = key.split_once(" unaccounted=").unwrap();
    let (count, rest) = rest.split_once(' ').unwrap();
    let count: usize = count.parse().unwrap();
    format!("{head} unaccounted={} {}", count + 1, rest.replace("cert=1", "cert=0"))
}

/// Checks that `control`, with a written template-head, gives the keys
/// `expected` for the templates named like `of`, in every mode, and `form` the
/// same keys, [`not_judged`]. Where the control needs no key, `form` has one
/// that only says so.
fn same_keys(name: &str, of: &str, before: &[&str], form: &str, control: &str, expected: &[&str]) {
    let before = before.concat();
    has_keys(&format!("{name}-control"), of, &format!("{before}{control}"), expected);
    if expected.is_empty() {
        let dir = scratch(&format!("constraint-accounts-{name}"));
        std::fs::write(dir.join("a.cpp"), format!("{before}{form}")).unwrap();
        for level in ["22", "19"] {
            let found = keys(&dump(&dir, "c++20", level, &[], "a.cpp"), of);
            let head = found.iter().map(|k| k.split(';').next().unwrap()).collect::<Vec<_>>();
            let only = matches!(head[..], [h] if h.contains("> rows=0 unaccounted=1 ") && h.ends_with(" cert=0"));
            assert!(only, "{name} at level {level}: {found:?}");
        }
        return;
    }
    let expected: Vec<String> = expected.iter().map(|k| not_judged(k)).collect();
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    has_keys(name, of, &format!("{before}{form}"), &expected);
}

/// `unaccounted=` as printed: each skipped place counts once, also an operand
/// without a name, and what is selected without a token counts beside them.
/// The other tests read the account through `without_skips`.
#[test]
fn a_skipped_place_and_a_miss_count_once_each() {
    let dir = scratch("constraint-accounts-full-count");
    let forms = [
        ("__is_empty(T)", 0, 1),
        ("__is_empty(T) && sizeof(T) == 1", 1, 1),
        ("__is_empty(T) && requires(T t) { hit(t); }", 1, 1),
        ("!__is_empty(T) && __is_empty(T) && requires(T t) { hit(t); t.x; }", 2, 1),
        ("!__is_empty(T) || sizeof(T) == 1", 1, 1),
        // Nothing is asked of `int` that no token names.
        ("sizeof(T) == 1 && requires(T t) { hit(t); }", 1, 0),
    ];
    for (clause, places, misses) in forms {
        let arg = if misses > 0 { "D" } else { "int" };
        let source = format!(
            "template<class T> struct Z {{ char c, d; }};\nstruct D : Z<int> {{}};\nint hit(...);\n\
             template<class T> concept K = {clause};\nbool b = K<{arg}>;\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let text = run(&dir, "c++20", level, &[], "a.cpp").0;
            let of = |field: &str| -> Vec<&str> {
                let lines = text.lines().filter(|l| l.starts_with("keys  key=sat:K@"));
                lines
                    .filter_map(|l| l.split_once(field))
                    .map(|(_, v)| v.split(' ').next().unwrap())
                    .collect()
            };
            assert_eq!(of(" skipped-at=").len(), places, "`{clause}` at {level}\n{text}");
            let missed = (misses > 0).then(|| misses.to_string());
            assert_eq!(of(" unaccounted-misses="), Vec::from_iter(missed.as_deref()), "`{clause}`");
            let all = (places + misses).to_string();
            assert_eq!(of(" unaccounted="), [all], "`{clause}` at {level}\n{text}");
        }
    }
}

/// An invented parameter's type-constraint ([dcl.fct]/22) is accounted as the
/// same constraint of a written parameter, and is not judged: `int f(C auto)`
/// is not certified although `template<C T> int f(T)` is. That is a stated
/// loss of this form (WP-6101); before WP-5645 it had no account at all.
#[test]
fn invented_parameters_account_as_a_written_head() {
    same_keys(
        "function",
        "f",
        &[CONCEPT],
        "int f(C auto) { return 7; }
int a = f(1);
",
        "template<C T> int f(T) { return 7; }
int a = f(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=C<int>"],
    );
    same_keys(
        "beside-a-head",
        "f",
        &[CONCEPT],
        "template<class U> int f(U, C auto) { return 7; }
int a = f(1, 2);
",
        "template<class U, C T> int f(U, T) { return 7; }
int a = f(1, 2);
",
        &["<int, int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=C<int>"],
    );
    same_keys(
        "constructor",
        "R",
        &[CONCEPT],
        "struct R { R(C auto) {} };
R r(1);
",
        "struct R { template<C T> R(T) {} };
R r(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:type; root[0]=C<int>"],
    );
    same_keys(
        "member-of-template",
        "c",
        &[CONCEPT, CONCEPT2],
        "template<class I> struct M { int c(D<I> auto, I) requires (sizeof(I) > 1) { return 1; } };
int a = M<int>().c(1, 2);
",
        "template<class I> struct M { template<D<I> T> int c(T, I) requires (sizeof(I) > 1) { return 1; } };
int a = M<int>().c(1, 2);
",
        &[
            "<int> rows=0 unaccounted=0 cert=1; place=written:member; root[0]=D<int, int>; root[1]=sizeof(int) > 1",
        ],
    );
    same_keys(
        "constructor-of-template",
        "R",
        &[CONCEPT, CONCEPT2],
        "template<class I> struct R { R(D<I> auto, I) requires (sizeof(I) > 1) {} };
R<int> r(1, 2);
",
        "template<class I> struct R { template<D<I> T> R(T, I) requires (sizeof(I) > 1) {} };
R<int> r(1, 2);
",
        &[
            "<int> rows=0 unaccounted=0 cert=1; place=written:template; root[0]=D<int, int>; root[1]=sizeof(int) > 1",
        ],
    );
    same_keys(
        "pack",
        "f",
        &[CONCEPT],
        "int f(C auto...) { return 7; }
int a = f(1, 'c');
",
        "template<C... T> int f(T...) { return 7; }
int a = f(1, 'c');
",
        &[
            "<pack<int, char>...> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=(C<int> && C<char>)",
        ],
    );
}

/// The names of an invented parameter's type-constraint, wherever the
/// declarator puts the parameter: in a pack without elements, a pointer, a
/// function type, a trailing return type, a friend and a deduction guide.
#[test]
fn the_names_of_an_invented_parameters_constraint_are_accounted() {
    same_keys(
        "empty-pack",
        "f",
        &[CONCEPT2],
        "template<class T> int f(T, D<typename T::x> auto...) { return 1; }
int a = f(Y());
",
        "template<class T, D<typename T::x>... A> int f(T, A...) { return 1; }
int a = f(Y());
",
        &["<Y, pack<>...> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=true"],
    );
    same_keys(
        "deduction-guide",
        "guide",
        &[CONCEPT],
        "template<class T> struct G { G(T); };
G(C auto) -> G<int>;
G g(1);
",
        "template<class T> struct G { G(T); };
template<C T> G(T) -> G<int>;
G g(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:template; root[0]=C<int>"],
    );
    same_keys(
        "declarator",
        "f",
        &[CONCEPT2],
        "template<class T> int f(T, D<typename T::x> auto *p, D<typename T::x> auto &&...q) { return 1; }
int i;
int a = f(Y(), &i, 1, 2);
",
        "template<class T, D<typename T::x> A, D<typename T::x>... B> int f(T, A *p, B &&...q) { return 1; }
int i;
int a = f(Y(), &i, 1, 2);
",
        &[
            "<Y, int, pack<int, int>...> rows=2 unaccounted=0 cert=1; made=type 'x' -> Y::x; made=type 'x' -> Y::x; place=written:expr; root[0]=D<int, typename Y::x>; root[1]=(D<int, typename Y::x> && D<int, typename Y::x>)",
        ],
    );
    same_keys(
        "function-pointer",
        "f",
        &[CONCEPT2],
        "int f(D<int> auto (*p)(int), D<int> auto (&r)[2]) { return 1; }
int g(int);
int arr[2];
int a = f(g, arr);
",
        "template<D<int> A, D<int> B> int f(A (*p)(int), B (&r)[2]) { return 1; }
int g(int);
int arr[2];
int a = f(g, arr);
",
        &[
            "<int, int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=D<int, int>; root[1]=D<int, int>",
        ],
    );
    same_keys(
        "trailing-return",
        "f",
        &[CONCEPT2],
        "int g(int);
int f(auto (*p)(int) -> D<int> auto) { return 1; }
int a = f(g);
",
        "int g(int);
template<D<int> A> int f(auto (*p)(int) -> A) { return 1; }
int a = f(g);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=D<int, int>"],
    );
    same_keys(
        "friend",
        "f",
        &[CONCEPT2],
        "template<class T> struct F { T t; friend int f(F, D<typename T::x> auto) requires (T::v) { return 1; } };
int a = f(F<Y>{}, 1);
",
        "template<class T> struct F { T t; template<D<typename T::x> A> friend int f(F, A) requires (T::v) { return 1; } };
int a = f(F<Y>{}, 1);
",
        &[
            "<int> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=type 'x' -> Y::x; place=written:expr; root[0]=D<int, typename Y::x>; root[1]=Y::v",
        ],
    );
}

/// A trailing requires-clause of an abbreviated function template
/// ([temp.constr.decl]/3.3) is accounted as a written template's, and is not
/// judged.
#[test]
fn trailing_clauses_of_abbreviated_templates_account() {
    same_keys(
        "requires-decltype",
        "f",
        &[CONCEPT],
        "int f(auto x) requires C<decltype(x)> { return 7; }
int a = f(1);
",
        "template<class T> int f(T x) requires C<decltype(x)> { return 7; }
int a = f(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=C<decltype(x)>"],
    );
    same_keys(
        "name-in-requires",
        "f",
        &[ADL],
        "int f(auto x) requires requires { hit(x); } { return 7; }
int a = f(n::A());
",
        "template<class T> int f(T x) requires requires { hit(x); } { return 7; }
int a = f(n::A());
",
        &[
            "<n::A> rows=1 unaccounted=0 cert=1; made=expr 'hit' -> n::hit; place=written:expr; root[0]=requires { }",
        ],
    );
    same_keys(
        "requires-true",
        "f",
        &[CONCEPT],
        "int f(auto) requires true { return 7; }
int a = f(1);
",
        "template<class T> int f(T) requires true { return 7; }
int a = f(1);
",
        &[],
    );
    same_keys(
        "both",
        "f",
        &[CONCEPT, CONCEPT2],
        "template<class T> requires (T::w) int f(T, D<typename T::x> auto x, C auto) requires (T::v && sizeof(x) > 1) { return 7; }
int a = f(Y(), 1, 2);
",
        "template<class T, D<typename T::x> A, C B> requires (T::w) int f(T, A x, B) requires (T::v && sizeof(x) > 1) { return 7; }
int a = f(Y(), 1, 2);
",
        &[
            "<Y, int, int> rows=3 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=expr 'w' -> Y::w; made=type 'x' -> Y::x; place=written:expr; root[0]=D<int, typename Y::x>; root[1]=C<int>; root[2]=Y::w; root[3]=Y::v; root[4]=sizeof (x) > 1",
        ],
    );
}

/// The outcome of an accounted key is the check's: `unsatisfied`, with the
/// constraint that failed as its last root, and later names not reached.
#[test]
fn a_failed_constraint_names_what_failed() {
    same_keys(
        "unsatisfied",
        "f",
        &[CONCEPT2],
        "int f(D<char> auto) { return 1; }
int f(...);
int a = f(1);
",
        "template<D<char> A> int f(A) { return 1; }
int f(...);
int a = f(1);
",
        &[
            "<int> rows=0 unaccounted=0 unsatisfied cert=1; place=written:expr; root[0]=D<int, char>",
        ],
    );
    same_keys(
        "unsatisfied-second",
        "f",
        &[CONCEPT2],
        "template<class T> int f(T, D<char> auto) requires (T::v) { return 1; }
int f(...);
int a = f(Y(), 1);
",
        "template<class T, D<char> A> int f(T, A) requires (T::v) { return 1; }
int f(...);
int a = f(Y(), 1);
",
        &[
            "<Y, int> rows=0 unaccounted=1 unsatisfied cert=0; place=written:expr; root[0]=D<int, char>; root[1]=-; unaccounted-silent=expr 'v'",
        ],
    );
    same_keys(
        "no-member",
        "f",
        &[CONCEPT2],
        "template<class T> int f(T, D<typename T::x> auto) { return 1; }
int f(...);
int a = f(Z(), 1);
",
        "template<class T, D<typename T::x> A> int f(T, A) { return 1; }
int f(...);
int a = f(Z(), 1);
",
        &["<Z, int> rows=1 unaccounted=0 unsatisfied cert=1; place=written:expr; root[0]=false"],
    );
}

/// A generic lambda's call operator template ([expr.prim.lambda.closure]/3) is
/// accounted as a class's member template, and its clause is not judged.
#[test]
fn generic_lambdas_account_as_member_templates() {
    same_keys(
        "lambda-parameter",
        "operator()",
        &[CONCEPT],
        "int a = [](C auto) { return 7; }(1);
",
        "struct L { template<C T> int operator()(T) const { return 7; } };
int a = L()(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:operator; root[0]=C<int>"],
    );
    same_keys(
        "lambda-head",
        "operator()",
        &[CONCEPT],
        "int a = []<C T>(T) { return 7; }(1);
",
        "struct L { template<C T> int operator()(T) const { return 7; } };
int a = L()(1);
",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:operator; root[0]=C<int>"],
    );
    same_keys(
        "lambda-pack",
        "operator()",
        &[CONCEPT2],
        "int a = [](D<int> auto... x) { return 1; }(1, 2u);
",
        "struct L { template<D<int>... T> int operator()(T... x) const { return 7; } };
int a = L()(1, 2u);
",
        &[
            "<pack<int, unsigned int>...> rows=0 unaccounted=0 cert=1; place=written:operator; root[0]=(D<int, int> && D<unsigned int, int>)",
        ],
    );
    same_keys(
        "lambda-all",
        "operator()",
        &[CONCEPT, CONCEPT2],
        "int a = []<class T> requires (T::w) (T, D<typename T::x> auto x) requires (T::v && sizeof(x) > 1) { return 7; }(Y(), 1);
",
        "struct L { template<class T, D<typename T::x> A> requires (T::w) int operator()(T, A x) const requires (T::v && sizeof(x) > 1) { return 7; } };
int a = L()(Y(), 1);
",
        &[
            "<Y, int> rows=3 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=expr 'w' -> Y::w; made=type 'x' -> Y::x; place=written:operator; root[0]=D<int, typename Y::x>; root[1]=Y::w; root[2]=Y::v; root[3]=sizeof (x) > 1",
        ],
    );
}

const GUIDES: &str = "template<class T, class U> concept D = sizeof(T) == sizeof(U);\n\
    struct Y { using x = int; static constexpr bool v = true; static constexpr bool w = true; };\n\
    struct Z { using x = char; static constexpr bool v = true; static constexpr bool w = false; };\n";

/// Checks that the guide written in `control` has the keys `expected`, and
/// that the implicit guides formed for `form` have the same ones but for the
/// miss that each of them counts.
fn guide_keys(name: &str, form: &str, control: &str, expected: &[&str]) {
    let of = "deduction guide";
    has_keys(&format!("{name}-control"), of, &format!("{GUIDES}{control}"), expected);
    let implicit: Vec<String> = expected.iter().map(|k| with_own_miss(k)).collect();
    let implicit: Vec<&str> = implicit.iter().map(String::as_str).collect();
    has_keys(name, of, &format!("{GUIDES}{form}"), &implicit);
}

/// The key of an implicit guide that is `key` in a written one: it counts a
/// miss of its own and is never certified (spec/ast.md §18.14.11).
fn with_own_miss(key: &str) -> String {
    let (before, rest) = key.split_once(" unaccounted=").unwrap();
    let (count, rest) = rest.split_once(' ').unwrap();
    let count: u32 = count.parse().unwrap();
    format!("{before} unaccounted={} {rest}", count + 1).replace("cert=1", "cert=0")
}

/// An implicit guide has the associated constraints of the class template and
/// of the constructor it is formed from ([over.match.class.deduct]/1), and
/// its key the names of both.
#[test]
fn implicit_guides_account_the_class_and_the_constructor() {
    guide_keys(
        "guide-constructor",
        "template<class T> requires (T::v) struct G { G(T) requires (T::w) {} };\nG g{Y()};\n",
        "template<class T> struct G { template<class U> G(U) {} };\n\
         template<class T> requires (T::v && T::w) G(T) -> G<T>;\nG g{Y()};\n",
        &["<Y> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=expr 'w' -> Y::w; \
           place=written:template; root[0]=Y::v; root[1]=Y::w"],
    );
    let template = "<Y, int> rows=3 unaccounted=0 cert=1; made=expr 'v' -> Y::v; \
         made=expr 'w' -> Y::w; made=type 'x' -> Y::x; place=written:template; \
         root[0]=D<int, typename Y::x>; root[1]=Y::v; root[2]=Y::w";
    let control = "template<class T> struct G { template<class... U> G(U...) {} };\n\
         template<class T, D<typename T::x> U> requires (T::v && T::w) G(T, U) -> G<T>;\n\
         G g{Y(), 1};\n";
    guide_keys(
        "guide-constructor-template",
        "template<class T> requires (T::v) struct G { template<D<typename T::x> U> G(T, U) requires (T::w) {} };\n\
         G g{Y(), 1};\n",
        control,
        &[template],
    );
    guide_keys(
        "guide-abbreviated-constructor",
        "template<class T> requires (T::v) struct G { G(T, D<typename T::x> auto) requires (T::w) {} };\n\
         G g{Y(), 1};\n",
        control,
        &[template],
    );
}

/// The guides that no constructor is behind have the class template's
/// constraints: the copy deduction candidate, the aggregate deduction
/// candidate and the guide of the hypothetical constructor `C()`.
#[test]
fn implicit_guides_without_a_constructor_account_the_class() {
    let class = "<Y> rows=1 unaccounted=0 cert=1; made=expr 'v' -> Y::v; \
         place=written:template; root[0]=Y::v";
    guide_keys(
        "guide-copy",
        "template<class T> requires (T::v) struct G { G(T, int) {} };\nG<Y> h{Y(), 1};\nG g(h);\n",
        "template<class T> struct G { template<class U> G(U, int) {} };\nG<Y> h{Y(), 1};\n\
         template<class T> requires (T::v) G(G<T>) -> G<T>;\nG g(h);\n",
        &[class],
    );
    guide_keys(
        "guide-aggregate",
        "template<class T> requires (T::v) struct G { T t; };\nG g{Y()};\n",
        "template<class T> struct G { T t; };\n\
         template<class T> requires (T::v) G(T) -> G<T>;\nG g{Y()};\n",
        &[class],
    );
    guide_keys(
        "guide-no-constructor",
        "template<class T = Y> requires (T::v) struct G {};\nG g;\n",
        "template<class T> struct G {};\ntemplate<class T = Y> requires (T::v) G() -> G<T>;\nG g;\n",
        &[class],
    );
}

/// What a guide's check decides is its key's outcome: here the constructor's
/// clause fails, and the guide is no candidate.
#[test]
fn an_implicit_guides_key_names_the_constraint_that_failed() {
    guide_keys(
        "guide-unsatisfied",
        "template<class T> requires (T::v) struct G { G(T) requires (T::w) {} G(...); };\n\
         template<class T> constexpr bool q = requires(T t) { G(t); };\nbool r = q<Z>;\n",
        "template<class T> struct G { template<class U> G(U) {} G(...); };\n\
         template<class T> requires (T::v && T::w) G(T) -> G<T>;\n\
         template<class T> constexpr bool q = requires(T t) { G(t); };\nbool r = q<Z>;\n",
        &["<Z> rows=2 unaccounted=0 unsatisfied cert=1; made=expr 'v' -> Z::v; \
           made=expr 'w' -> Z::w; place=spec-entry:template; root[0]=Z::v; root[1]=Z::w"],
    );
}

/// At level 22 a trailing requires-clause is checked after the parameter
/// types are substituted, by the same key. A name that fails there makes the
/// key unsatisfied, with every name of the constraints counted: a guide of a
/// constructor with a clause reads as a function template with one. Level 19
/// substitutes the signature first and checks no constraint: a function
/// template has a `Deduction` key that says so, and a guide, which has no
/// such key, the same satisfaction key as at level 22, without rows.
#[test]
fn an_implicit_guides_failed_signature_leaves_its_constraints_open() {
    let last =
        "template<class T> constexpr bool q = requires(T t) { G(t, 1, 1); };\nbool r = q<Y>;\n";
    let form = format!(
        "{GUIDES}template<class T> requires (T::v) struct G {{\n\
         G(T, typename T::x, typename T::q) requires (T::w) {{}} G(...); }};\n{last}"
    );
    let control = format!(
        "{GUIDES}template<class T> requires (T::v)\n\
         void G(T, typename T::x, typename T::q) requires (T::w);\n{last}"
    );
    let open =
        "root[0]=failed; root[1]=-; unaccounted-silent=expr 'v'; unaccounted-silent=expr 'w'";
    let first = |unaccounted: u32| {
        format!(
            "<Y> rows=2 unaccounted={unaccounted} foreign=2 unsatisfied cert=0; made=type 'x' -> Y::x"
        )
    };
    for (name, of, source, expected) in [
        (
            "guide",
            "deduction guide",
            form,
            [
                vec![format!("{}; place=spec-entry:template; {open}", first(3))],
                vec![format!(
                    "<Y> rows=0 unaccounted=3 unsatisfied cert=0; place=spec-entry:template; {open}"
                )],
            ],
        ),
        (
            "function",
            "G",
            control,
            [vec![format!("{}; place=spec-entry:expr; {open}", first(2))], vec![]],
        ),
    ] {
        let dir = scratch(&format!("constraint-accounts-signature-{name}"));
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for (level, expected) in ["22", "19"].into_iter().zip(expected) {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            assert_eq!(keys(&text, of), expected, "{name}, level {level}\n{text}");
        }
    }
}

/// Level 19 checks the class template's clause while it substitutes the type
/// that the guide returns: where it fails, the guide's own check does not
/// run. The guide has a key all the same, so that the concept that asked is
/// not certified: another `X::v` is another answer. Level 22 checks the
/// guide.
#[test]
fn a_guide_whose_class_clause_fails_at_level_19_has_a_key() {
    for (value, answer) in [("true", ""), ("false", "!")] {
        let source = format!(
            "struct X {{ static constexpr bool v = {value}; }};\n\
             template<class T> requires (T::v) struct G {{ G(T, int) {{}} }};\n\
             template<class T> concept KG = requires(T t) {{ G(t, 1); }};\n\
             static_assert({answer}KG<X>);\n\
             template<class T> concept Again = requires(T t) {{ G(t, 2); }};\n\
             static_assert({answer}Again<X>);\n"
        );
        let dir = scratch(&format!("constraint-accounts-class-clause-{value}"));
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let places = "place=subst:sat:Again<X>; place=subst:sat:KG<X>";
            let checked = format!("made=expr 'v' -> X::v; {places}; root[0]=X::v");
            let expected = match (value, level) {
                ("true", _) => format!("<X> rows=1 unaccounted=1 cert=0; {checked}"),
                (_, "22") => format!("<X> rows=1 unaccounted=1 unsatisfied cert=0; {checked}"),
                _ => format!(
                    "<X> rows=0 unaccounted=2 unsatisfied cert=0; {places}; root[0]=failed; \
                     unaccounted-silent=expr 'v'"
                ),
            };
            assert_eq!(
                keys(&text, "deduction guide"),
                [expected],
                "{value}, level {level}\n{text}"
            );
            // `Again` finds the key that `KG` made.
            let edge = "delegation=sat:<deduction guide for G>@2:";
            for name in ["KG", "Again"] {
                let reader = keys(&text, name);
                let key = format!("key=sat:{name}@");
                assert!(text.lines().any(|l| l.contains(&key) && l.contains(edge)), "{text}");
                assert!(reader.len() == 1 && reader[0].contains(" cert=0;"), "{reader:?}");
            }
        }
    }
}

/// The key that level 19 makes for such a guide leaves the reader's own key in
/// charge of what follows: here the signature of `h` reads the guide, then
/// the written guide (its `Deduction` key at level 19). Both are placed under
/// the key of `h`.
#[test]
fn an_unchecked_guide_leaves_its_reader_in_charge() {
    let dir = scratch("constraint-accounts-reader-in-charge");
    std::fs::write(
        dir.join("a.cpp"),
        "struct X { static constexpr bool v = false; };\n\
         template<class T> requires (T::v) struct G { G(T, int) {} };\n\
         template<class T> requires (T::v) G(T, int, ...) -> G<T>;\n\
         template<class T> auto h(T t) -> decltype(G(t, 1));\n\
         int h(...);\n\
         int x = h(X());\n",
    )
    .unwrap();
    for level in ["22", "19"] {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        let places: Vec<&str> = text
            .lines()
            .filter(|l| l.split(" place=").next().unwrap().contains("<deduction guide for G>"))
            .filter(|l| l.contains(" place="))
            .collect();
        assert_eq!(places.len(), 2, "level {level}\n{text}");
        for place in places {
            assert!(place.contains(" place=subst:deduce:h("), "level {level}: {place}\n{text}");
        }
    }
}

/// The constraints of such a guide are skipped by its own key at level 19 too,
/// for no known reason, and not by the constraint that reads it.
#[test]
fn an_unchecked_guide_skips_its_constraints_itself() {
    let dir = scratch("constraint-accounts-unchecked-skips");
    std::fs::write(
        dir.join("a.cpp"),
        "struct Z { using x = int; static constexpr bool v = true, w = true; };\n\
         template<class T> requires (T::v) struct G {\n\
         G(T, typename T::x, typename T::q) requires (T::w && (T::w || T::v)) {} };\n\
         template<class T> concept C = requires(T t) { G(t, 1, 1); };\n\
         bool r = C<Z>;\n",
    )
    .unwrap();
    for (level, guide) in
        [("22", &["conjunct-after-unsatisfied:2", "unknown:2"][..]), ("19", &["unknown:4"])]
    {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        let reasons = |key: &str| {
            let mut found: Vec<&str> = text
                .lines()
                .filter(|l| l.contains(key))
                .filter_map(|l| l.split_once(" skipped-reason=").map(|x| x.1))
                .collect();
            found.sort_unstable();
            found
        };
        assert_eq!(reasons("key=sat:<deduction guide for G>@"), guide, "level {level}\n{text}");
        assert_eq!(reasons("key=sat:C@"), ["unknown:1"], "level {level}\n{text}");
    }
}

/// The places of a guide whose signature failed, line by line: each counts once
/// under the guide's key, beside the miss that an implicit guide always has.
#[test]
fn a_guide_whose_signature_failed_lists_its_places() {
    let dir = scratch("constraint-accounts-unchecked-places");
    std::fs::write(
        dir.join("a.cpp"),
        "struct Z { static constexpr bool v = true, w = false; };\n\
         template<class T> struct G { G(T, typename T::q) requires\n\
         (T::v && T::w && sizeof(T) == 1) {} };\n\
         template<class T> concept C = requires(T t) { G(t, 1); };\n\
         bool r = C<Z>;\n",
    )
    .unwrap();
    // The second operand of the clause is the only one with a known reason, and
    // the third has no name that a missing place would show as silent.
    for (level, second) in
        [("22", "3:13 reason=conjunct-after-unsatisfied"), ("19", "3:13 reason=unknown")]
    {
        let text = run(&dir, "c++20", level, &[], "a.cpp").0;
        let of = |key: &str, field: &str| -> Vec<&str> {
            let start = format!("keys  key=sat:{key}@");
            let lines = text.lines().filter(|l| l.starts_with(&start));
            lines.filter_map(|l| l.split_once(field)).map(|(_, v)| v).collect()
        };
        let guide = "<deduction guide for G>";
        assert_eq!(
            of(guide, " skipped-at="),
            [second, "3:18 reason=unknown", "3:5 reason=unknown"],
            "level {level}\n{text}"
        );
        assert_eq!(of(guide, " unaccounted-misses="), ["1"], "level {level}\n{text}");
        for (key, account) in [(guide, "4 "), ("C", "1 ")] {
            let found = of(key, " unaccounted=");
            assert!(found.len() == 1 && found[0].starts_with(account), "{key} {level}\n{text}");
        }
        assert_eq!(
            of("C", " skipped-at="),
            ["4:47 reason=unknown after=4:47#1"],
            "level {level}\n{text}"
        );
    }
}

/// A guide has a key where its constraint has no lookup in substitution, and a
/// name in a parameter type of the constructor keeps its row, which says what
/// the guide selects: twins that differ in the class of `g`, or in its overload,
/// have rows with different targets.
#[test]
fn a_guide_keeps_the_rows_of_its_signature() {
    let twins = [
        (
            "own",
            "struct B { int g(int) const; };",
            "struct L : B { int g(int) const; };",
            "L::g@2:20",
        ),
        (
            "base",
            "struct B { int g(int) const; };",
            "struct L : B { int h(int) const; };",
            "B::g@1:16",
        ),
        ("int", "struct L { int g(int) const;", "int g(long) const; };", "L::g@1:16"),
        ("long", "struct L { int g(char *) const;", "int g(long) const; };", "L::g@2:5"),
    ];
    for (name, one, two, target) in twins {
        let dir = scratch(&format!("constraint-accounts-signature-row-{name}"));
        let source = format!(
            "{one}\n{two}\ntemplate<class X> struct O {{ template<class T> struct I {{\n\
             I(T t, X, int, decltype(t.g(1)) = 0) requires (sizeof(t) > 0) {{}} }}; }};\n\
             O<int>::I i{{L(), 1, 1}};\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let rows: Vec<&str> = text
                .lines()
                .filter(|l| !l.starts_with("keys ") && l.contains(" 'g' -> "))
                .filter(|l| l.contains(" spec=O<int>::<deduction guide for I>@"))
                .filter_map(|l| l.split(" -> ").nth(1)?.split(' ').next())
                .collect();
            assert_eq!(rows, [target], "{name}, level {level}\n{text}");
            let key = &keys(&text, "deduction guide")[..];
            assert!(
                key.len() == 1 && key[0].contains(" unaccounted=1 foreign=1 cert=0;"),
                "{key:?}"
            );
        }
    }
}

/// The guides of a member template of a specialization are formed with the
/// enclosing arguments already substituted into the constructor's
/// constraints. A name of those has no row on the guide's key and is counted.
#[test]
fn a_guides_name_that_was_substituted_before_is_unaccounted() {
    has_keys(
        "guide-member-template",
        "deduction guide",
        &format!(
            "{GUIDES}template<class O> struct M {{ template<class T> struct G {{\n\
         G(T, O) requires (T::w && O::v) {{}}\n\
         template<D<typename O::x> U> G(T, O, U) requires (T::w) {{}} }}; }};\n\
         M<Y>::G g{{Y(), Y()}};\nM<Y>::G h{{Y(), Y(), 1}};\n"
        ),
        &[
            "<Y, int> rows=1 unaccounted=2 cert=0; made=expr 'w' -> Y::w; place=written:template; \
             root[0]=D<int, typename Y::x>; root[1]=Y::w; unaccounted-silent=type 'x'",
            "<Y> rows=1 unaccounted=2 cert=0; made=expr 'w' -> Y::w; place=written:template; \
             root[0]=Y::w; root[1]=Y::v; unaccounted-silent=expr 'v'",
        ],
    );
}

/// The guides of class templates shaped like the ones of the standard
/// library: a pack in the head with fold expressions in the constructors'
/// clauses, as in a tuple, and a constrained head, as in a range adaptor. A
/// second deduction with the same arguments makes no second key.
#[test]
fn implicit_guides_of_library_shapes_are_accounted() {
    let uses = "const Y y{};\nP a{y}; P b{y}; P c{y, y}; P d{Y(), Y()};\n\
         W e{Y(), y}; W f{y, Y()}; W g{e}; W h{e};\n";
    let v = "made=expr 'v' -> Y::v";
    let once = "place=written:template";
    let twice = [once; 2].join("; ");
    let folded = format!("rows=2 unaccounted=0 cert=1; {v}; made=operator '&&' -> (builtin)");
    let size = "root[0]=sizeof...(E) > 0";
    // The sizes differ, so the fold was not evaluated: its names are counted.
    let failed = "rows=0 unaccounted=2 unsatisfied cert=0";
    let silent = "root[0]=sizeof...(E) == sizeof...(U); root[1]=-; \
         unaccounted-silent=expr 'v'; unaccounted-silent=operator '&&'";
    guide_keys(
        "guide-library",
        &format!(
            "{CONCEPT}template<class... E> struct P {{\n\
             P(const E &...) requires (sizeof...(E) > 0) && (E::v && ...) {{}}\n\
             template<class... U> requires (sizeof...(E) == sizeof...(U)) && (U::v && ...) P(U &&...) {{}} }};\n\
             template<C V, class F> requires (F::v) struct W {{ W(V, F) requires (V::w) {{}} }};\n{uses}"
        ),
        &format!(
            "{CONCEPT}template<class... E> struct P {{ template<class... A> P(A &&...) {{}} }};\n\
             template<class... E> requires (sizeof...(E) > 0) && (E::v && ...) P(const E &...) -> P<E...>;\n\
             template<class... E, class... U> requires (sizeof...(E) == sizeof...(U)) && (U::v && ...)\n\
             P(U &&...) -> P<E...>;\n\
             template<class V, class F> struct W {{ template<class... A> W(A &&...) {{}} }};\n\
             template<C V, class F> requires (F::v) && (V::w) W(V, F) -> W<V, F>;\n\
             template<C V, class F> requires (F::v) W(W<V, F>) -> W<V, F>;\n{uses}"
        ),
        &[
            &format!(
                "<Y, Y> rows=1 unaccounted=0 cert=1; {v}; {twice}; root[0]=C<Y>; root[1]=Y::v"
            ),
            &format!(
                "<Y, Y> rows=2 unaccounted=0 cert=1; {v}; made=expr 'w' -> Y::w; {twice}; \
                 root[0]=C<Y>; root[1]=Y::v; root[2]=Y::w"
            ),
            &format!("<pack<>..., pack<Y, Y>...> {failed}; {once}; {silent}"),
            &format!("<pack<>..., pack<const Y &, const Y &>...> {failed}; {once}; {silent}"),
            &format!("<pack<>..., pack<const Y &>...> {failed}; {twice}; {silent}"),
            &format!("<pack<Y, Y>...> {folded}; {twice}; {size}; root[1]=(Y::v && Y::v)"),
            &format!("<pack<Y>...> {folded}; {twice}; {size}; root[1]=(Y::v)"),
        ],
    );
}

/// The names and accounts of the keys of a closure's call operator for a
/// parameter of type `S` or `S *`, in the template that has `owner` in its
/// name.
fn closure_keys(text: &str, owner: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.strip_prefix("keys")?.trim_start().strip_prefix("key=sat:"))
        .filter_map(|l| l.split_once(" rows="))
        .filter(|(key, _)| key.starts_with(owner) && key.contains("(lambda #"))
        .filter(|(key, _)| key.ends_with("<S>") || key.ends_with("<S *>"))
        .map(|(key, account)| (key.to_owned(), account.to_owned()))
        .collect()
}

/// A closure written in an alias template or in a default template argument
/// has no account. Its number in the key counts the substitutions made
/// before (WP-5677): the same use of the same template has another key after
/// a use with another type, so a number there would certify a name that does
/// not hold still. When the names below are equal, the keys can be accounted;
/// until then a number here is a defect.
#[test]
fn closures_with_an_unstable_name_have_no_account() {
    for (i, closure) in [
        "[](auto *p) requires C<decltype(p)> { return 1; }",
        "[](C auto p) { return 1; }",
        "[]<class U>(U p) requires C<U> { return 1; }",
    ]
    .into_iter()
    .enumerate()
    {
        let templates = format!(
            "struct S {{ int x; }}; struct Q {{ int x; }};\n\
             template<class P> concept C = requires(P p) {{ p->x; }};\n\
             template<class T> using al = decltype({closure}((T *)nullptr));\n\
             template<class T> int f(al<T> *) {{ return 1; }}\n\
             template<class T, class V = decltype({closure}((T *)nullptr))> int d(int) {{ return 1; }}\n\
             template<class T, int V = {closure}((T *)nullptr)> int e(int) {{ return 1; }}\n"
        );
        let used = |t: &str| format!("int v{t} = f<{t}>(nullptr) + d<{t}>(0) + e<{t}>(0);\n");
        let dir = scratch(&format!("constraint-accounts-closure-{i}"));
        std::fs::write(dir.join("one.cpp"), format!("{templates}{}", used("S"))).unwrap();
        std::fs::write(dir.join("two.cpp"), format!("{templates}{}{}", used("Q"), used("S")))
            .unwrap();
        for (std, level) in [("c++20", "22"), ("c++20", "19"), ("c++23", "22"), ("c++23", "19")] {
            let one = dump(&dir, std, level, &[], "one.cpp");
            let two = dump(&dir, std, level, &[], "two.cpp");
            for owner in ["al::", "d(", "e("] {
                let (one, two) = (closure_keys(&one, owner), closure_keys(&two, owner));
                let names = |keys: &[(String, String)]| -> Vec<String> {
                    keys.iter().map(|(name, _)| name.clone()).collect()
                };
                assert!(!one.is_empty(), "{closure}, {owner} at {std}, level {level}");
                assert_ne!(names(&one), names(&two), "{closure}, {owner} at {std}, level {level}");
                for (name, account) in one.iter().chain(&two) {
                    assert_eq!(account, "0 unaccounted=? cert=0", "{name} at {std}, level {level}");
                }
            }
        }
    }
}

const OPERATORS: &str = "constexpr bool operator==(A, A) { return true; }\n\
    constexpr int operator<<(A, int) { return 1; }\n\
    constexpr bool operator+(A, A) { return true; }\n\
    constexpr int operator-(A) { return 1; }\n\
    constexpr int operator,(A, A) { return 1; }\n\
    constexpr void swap(A &, A &) {}\n";

/// Checks the keys of `g(arg)` for a `g` with the parameter `auto x`, and for
/// its control with a written head, both with `clause` after the declarator.
fn same_clause(name: &str, before: &[&str], clause: &str, arg: &str, expected: &[&str]) {
    let rest = format!("{clause} {{ return 1; }}\nint g(...) {{ return 2; }}\nint a = g({arg});\n");
    let form = format!("int g(auto x) {rest}");
    same_keys(name, "g", before, &form, &format!("template<class T> int g(T x) {rest}"), expected);
}

/// The operator and argument-dependent lookups of a constraint are lookups
/// of its key though no name is written: with the functions of the argument's
/// namespace, without them, and for `int`.
#[test]
fn a_constraint_that_only_looks_up_operators_has_a_key() {
    let nested = "requires { }";
    // The clause, the name found with and without the functions of `n`, for
    // `int` (empty: none), and the root when the clause is well-formed.
    let cases = [
        (
            "requires requires { x == x; }",
            "operator '=='",
            "n::operator==",
            "",
            "(builtin)",
            nested,
        ),
        (
            "requires requires { x << 1; }",
            "operator '<<'",
            "n::operator<<",
            "",
            "(builtin)",
            nested,
        ),
        ("requires requires { -x; }", "operator '-'", "n::operator-", "", "(builtin)", nested),
        (
            "requires requires { x, x; }",
            "operator ','",
            "n::operator,",
            "(builtin)",
            "(builtin)",
            nested,
        ),
        ("requires requires { swap(x, x); }", "expr 'swap'", "n::swap", "", "", nested),
        (
            "requires (sizeof(x == x) > 0)",
            "operator '=='",
            "n::operator==",
            "",
            "(builtin)",
            "sizeof (x == x) > 0",
        ),
        ("requires (bool(x + x))", "operator '+'", "n::operator+", "", "", "bool(x + x)"),
    ];
    for (i, (clause, what, with, without, int, root)) in cases.into_iter().enumerate() {
        let classes = [("n::A()", "<n::A>", OPERATORS, with), ("n::A()", "<n::A>", "", without)];
        for (arg, args, functions, found) in classes.into_iter().chain([("3", "<int>", "", int)]) {
            // `bool(3 + 3)` is ill-formed there: it is no constant expression.
            if arg == "3" && clause.contains("bool") {
                continue;
            }
            let expected = if found.is_empty() {
                let root = if root == nested { root } else { "failed" };
                format!(
                    "{args} rows=1 unaccounted=0 unsatisfied cert=1; place=written:expr; root[0]={root}"
                )
            } else {
                format!(
                    "{args} rows=1 unaccounted=0 cert=1; made={what} -> {found}; \
                     place=written:expr; root[0]={root}"
                )
            };
            let name = format!("lookup-{i}-{}{}", &args[1..2], functions.len().min(1));
            let before = ["namespace n { struct A {};\n", functions, "}\n"];
            // The conversion to `bool`, and the class a call's type can be,
            // are selected without a token: a written head does not count
            // that yet (WP-5788).
            same_clause(&name, &before, clause, arg, &[&expected]);
        }
    }
}

/// An operator in an operand of `noexcept` is looked up, whatever the
/// disjunction decides.
#[test]
fn a_failed_lookup_in_a_satisfied_disjunction_is_accounted() {
    let clause = "requires (noexcept(x == x) || true)";
    for (functions, expected) in [
        (
            OPERATORS,
            "<n::A> rows=1 unaccounted=0 cert=1; made=operator '==' -> n::operator==; \
             place=written:expr; root[0]=noexcept(x == x); root[1]=true",
        ),
        (
            "",
            "<n::A> rows=1 unaccounted=0 cert=1; place=written:expr; root[0]=failed; root[1]=true",
        ),
    ] {
        same_clause(
            &format!("disjunction-{}", functions.len().min(1)),
            &["namespace n { struct A {};\n", functions, "}\n"],
            clause,
            "n::A()",
            &[expected],
        );
    }
}

/// A constraint into which substitution performs no lookup and which can
/// select nothing records no key, be it dependent, satisfied or not. Its
/// non-dependent names are looked up where they are written, and have their
/// rows there.
#[test]
fn a_constraint_without_a_lookup_in_substitution_has_no_key() {
    let before = "constexpr int N = 4;\nconstexpr int F(int) { return 1; }\n\
        namespace n { struct A {}; constexpr bool operator==(A, A) { return true; }\n\
        extern A a; }\n";
    let cases = [
        ("requires (sizeof(x) == 4)", &[][..]),
        ("requires (sizeof(x) + 0 == 4 ? !false : bool(sizeof(x) - 1))", &[][..]),
        ("requires (__is_same(decltype(x), int))", &[][..]),
        ("requires requires { sizeof(x) > 1; }", &[][..]),
        ("requires (N > 0)", &["expr 'N' -> N in=g"]),
        ("requires (N > 4)", &["expr 'N' -> N in=g"]),
        ("requires (F(1) > 0)", &["expr 'F' -> F in=g"]),
        ("requires (sizeof(x) <= N)", &["expr 'N' -> N in=g"]),
        (
            "requires (n::a == n::a)",
            &["expr 'a' -> n::a", "operator '==' -> n::operator== in=g how=adl adl-ns=n"],
        ),
    ];
    for (i, (clause, rows)) in cases.into_iter().enumerate() {
        let name = format!("no-lookup-{i}");
        same_clause(&name, &[before], clause, "1", &[]);
        for name in [format!("{name}-control"), name] {
            let dir = scratch(&format!("constraint-accounts-{name}-rows"));
            let head = if name.ends_with("control") {
                "template<class T> int g(T x)"
            } else {
                "int g(auto x)"
            };
            let source = format!("{before}{head} {clause} {{ return 1; }}\n");
            std::fs::write(dir.join("a.cpp"), source).unwrap();
            let text = dump(&dir, "c++20", "22", &[], "a.cpp");
            for row in rows {
                let row = format!("  {} ", row.replacen(' ', "  ", 1));
                let found = text.lines().any(|l| unplaced(l).contains(&row));
                assert!(found, "{name}: no row `{row}`\n{text}");
            }
        }
    }
    same_clause(
        "lookup-beside-non-dependent",
        &[before, CONCEPT2],
        "requires (N > 0 && decltype(x)::v)",
        "Y()",
        &["<Y> rows=1 unaccounted=0 cert=1; made=expr 'v' -> Y::v; place=written:expr; \
           root[0]=N > 0; root[1]=decltype(x)::v"],
    );
    // A concept-id over concrete types delegates to the concept's key.
    same_clause(
        "concrete-concept-id",
        &[CONCEPT, CONCEPT2],
        "requires C<Y>",
        "1",
        &["<int> rows=0 unaccounted=0 cert=1; place=written:expr; root[0]=C<Y>"],
    );
}

/// The clause of an abbreviated template and of a generic lambda is not
/// judged, so its key says that something can be missing even where the clause
/// looks up nothing; the same clause in a written head needs no key. A
/// constraint of a parameter's own is a clause like any other, and a
/// parameter without one has none.
#[test]
fn a_clause_that_is_not_judged_has_a_key_without_a_lookup() {
    let types = "struct S { static constexpr bool v = true; };\n";
    for (i, clause) in ["true", "S::v", "(sizeof(int) == 4)"].into_iter().enumerate() {
        let written =
            format!("{types}template<class T> int f(T) requires {clause} {{ return 1; }}");
        has_keys(&format!("written-{i}"), "f", &format!("{written}\nint a = f(1);\n"), &[]);
        for (name, of, source) in [
            (
                "function",
                "f",
                format!("int f(auto) requires {clause} {{ return 1; }}\nint a = f(1);"),
            ),
            (
                "lambda",
                "operator()",
                format!("int a = [](auto) requires {clause} {{ return 1; }}(1);"),
            ),
            (
                "lambda-head",
                "operator()",
                format!("int a = []<class T>(T) requires {clause} {{ return 1; }}(1);"),
            ),
            (
                "constructor",
                "K::K",
                format!("struct K {{ K(auto) requires {clause} {{}} }};\nK a(1);"),
            ),
        ] {
            let place = if of == "operator()" { "operator" } else { "expr" };
            let place = if of == "K::K" { "type" } else { place };
            let root = clause.trim_matches(['(', ')']);
            has_keys(
                &format!("{name}-{i}"),
                of,
                &format!("{types}{source}\n"),
                &[&format!(
                    "<int> rows=0 unaccounted=1 cert=0; place=written:{place}; root[0]={root}"
                )],
            );
        }
    }
    let source = "int f(auto) { return 1; }\nint a = f(1);\n\
        int b = [](auto) { return 1; }(1);\nstruct K { K(auto) {} };\nK c(1);\n";
    has_keys("unconstrained", "", source, &[]);
}

/// The head lines of the satisfaction key of a function `f` constrained by
/// `requires <clause>`, and whether an alias that asks for it is certified,
/// with `U` in `clause` for the parameter's type: in a written template-head,
/// an abbreviated function template and a generic lambda with either head.
fn four_forms(name: &str, types: &str, clause: &str, arg: &str) -> [(String, bool); 4] {
    let (named, deduced) = (clause.replace('U', "V"), clause.replace('U', "decltype(u)"));
    let forms = [
        format!("template<class V> int f(V u) requires {named} {{ return 1; }}"),
        format!("int f(auto u) requires {deduced} {{ return 1; }}"),
        format!("struct O : decltype([](auto u) requires {deduced} {{ return 1; }}) {{}} f;"),
        format!("struct O : decltype([]<class V>(V u) requires {named} {{ return 1; }}) {{}} f;"),
    ];
    forms.map(|function| {
        let of = if function.starts_with("struct") { "operator()" } else { "f" };
        let dir = scratch(&format!("constraint-accounts-{name}"));
        let source = format!(
            "{types}{function}\n\
             template<class T> auto al(int) -> decltype(f(T{{}}));\n\
             template<class T> char al(...);\n\
             template<class T> using F = decltype(al<T>(0));\nF<{arg}> v;\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        let [new, old] = ["22", "19"].map(|level| {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let found = keys(&text, of);
            assert_eq!(found.len(), 1, "`{clause}`: {function}\n{text}");
            let alias = |l: &&str| l.starts_with("keys  key=alias:F@") && l.contains(" rows=");
            let alias = text.lines().find(alias).unwrap();
            let head = found[0].split_once("> ").unwrap().1.split(';').next().unwrap();
            (head.to_owned(), alias.ends_with(" cert=1"))
        });
        assert_eq!(new, old, "`{clause}`: {function}");
        new
    })
}

/// A constraint that names nothing and can still select a function or a
/// partial specialization (spec/ast.md §18.15) has a key with one unaccounted
/// lookup, satisfied or not, and an alias that asks for it is not certified.
#[test]
fn a_constraint_that_selects_without_a_token_is_not_certified() {
    let types = "namespace n { struct R { int d[2]; };\n\
        constexpr const int *begin(const R &r) { return r.d; }\n\
        constexpr const int *end(const R &r) { return r.d + 2; } }\n\
        struct Y { constexpr operator bool() const { return true; } }; struct Z {};\n\
        struct I { constexpr I() {} constexpr I(int) {} }; struct G { int a, b; };\n\
        struct N { constexpr operator int() const { return 3; } };\n\
        template<class T> struct X { char c; }; template<class T> struct X<T *> { char c[9]; };\n";
    // Clause, an argument that satisfies it, one that does not.
    let cases = [
        ("requires { [](U r) { for (int i : r) (void)i; }; }", "n::R", ""),
        ("requires { [](U z) { auto [a, b] = z; }; }", "G", ""),
        ("(bool(U{}))", "Y", "Z"),
        ("requires { bool(U{}); }", "Y", "Z"),
        ("(static_cast<bool>(U{}))", "Y", "Z"),
        ("requires { U{} ? 1 : 2; }", "Y", "Z"),
        ("requires { U(1); }", "I", "Z"),
        ("requires { U{1}; }", "I", "Z"),
        ("requires { (decltype(U(1)) *)nullptr; }", "I", "Z"),
        ("requires (int (*p)[sizeof(decltype(U(1)))]) { p; }", "I", "Z"),
        ("(__is_constructible(U, int))", "I", "Z"),
        ("(__is_convertible(U, bool))", "Y", "Z"),
        // A bound that converts a class.
        ("(sizeof(char[U{}]) == 3)", "N", "Z"),
        ("(sizeof(char[int(U{})]) == 3)", "N", "Z"),
        ("(sizeof(long[U{}]) == 24)", "N", "Z"),
        ("(sizeof(int[2][U{}]) == 24)", "N", "Z"),
        ("(sizeof(void (*)(char (&)[U{}])) == 8)", "N", "Z"),
        ("(sizeof(char (G::*)[U{}]) == 8)", "N", "Z"),
        ("(sizeof(U) > 1)", "X<int *>", "X<int>"),
        ("(alignof(U) == 1 && sizeof(U[2]) > 2)", "X<int *>", "X<int>"),
    ];
    for (i, (clause, good, bad)) in cases.into_iter().enumerate() {
        for (arg, unsatisfied) in [(good, ""), (bad, " unsatisfied")] {
            if arg.is_empty() {
                continue;
            }
            let head = format!("rows=0 unaccounted=1{unsatisfied} cert=0");
            for found in four_forms(&format!("token-less-{i}"), types, clause, arg) {
                assert_eq!(found, (head.clone(), false), "`{clause}` with {arg}");
            }
        }
    }
}

/// `sizeof` of a parameter of the class around the member selects a partial
/// specialization when that class's argument is a specialization.
#[test]
fn a_member_constraint_selects_with_the_arguments_of_its_class() {
    let dir = scratch("constraint-accounts-outer-argument");
    std::fs::write(
        dir.join("a.cpp"),
        "template<class T> struct X { char c; };\n\
         template<class T> struct X<T *> { char c[9]; };\n\
         template<class T> struct M {\n\
         static int f(auto) requires (sizeof(T) > 1);\n\
         template<class U> static int g(U) requires (sizeof(T) > 1); };\n\
         auto a = M<X<int *>>::f(1), b = M<X<int *>>::g(1);\n\
         auto c = M<int>::f(1), d = M<int>::g(1);\n",
    )
    .unwrap();
    for level in ["22", "19"] {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        for member in ["f", "g"] {
            let found = keys(&text, &format!("M<X<int *>>::{member}"));
            assert!(
                found.len() == 1 && found[0].starts_with("<int> rows=0 unaccounted=1 cert=0"),
                "{found:?}\n{text}"
            );
        }
        // The clause of `f` is not judged, whatever the argument is.
        let found = keys(&text, "M<int>::f");
        assert!(found.len() == 1 && found[0].starts_with("<int> rows=0 unaccounted=1 cert=0"));
        assert!(keys(&text, "M<int>::g").is_empty(), "{text}");
    }
}

/// Asserts that asking `C<args>` of `concept` (`template<...> concept C =
/// ...;`), satisfied, records a satisfaction key with one unaccounted lookup
/// (`selects`) or none at all, at both levels.
fn concept_selects(name: &str, types: &str, concept: &str, args: &str, selects: bool) {
    let dir = scratch(&format!("constraint-accounts-{name}"));
    let source = format!("{types}{concept}\nstatic_assert(C<{args}>);\n");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        let found = keys(&text, "C");
        assert_eq!(found.len(), usize::from(selects), "`{concept}` with {args}\n{text}");
        let counted = |k: &String| k.contains("> rows=0 unaccounted=1 cert=0");
        assert!(found.iter().all(counted), "`{concept}` with {args}: {found:?}");
    }
}

/// `sizeof` selects nothing for a class written outside templates, complete
/// as it is. A specialization, completed before or not, a member class of
/// one, a local class of a function template and an alias of any of these
/// count. Only the argument the clause reads decides.
#[test]
fn the_size_of_a_class_written_outside_templates_selects_nothing() {
    let types = "struct B {}; struct D : B {}; struct A {}; using DA = D;\n\
        namespace n { struct O { struct I : B {}; }; }\n\
        template<class T> struct X { char c; struct M : B {}; };\n\
        template<class T> struct X<T *> : B { char c[9]; struct M : B {}; };\n\
        template<class T> struct XB {}; struct DX : XB<int> {};\n\
        template<class T> auto local(T) { struct L : B {}; return L(); }\n\
        template<class T> auto closure(T) { return [] {}; }\n\
        using L = decltype(local(1)); using XA = X<int *>; using XM = X<int>::M;\n\
        using Z = decltype(closure(1));\n\
        template<class T> using I = T; inline X<char *> done;\n";
    let classes = [
        ("D", false),
        ("DA", false),
        ("n::O::I", false),
        ("I<D>", false),
        ("X<int *>", true),
        ("X<char *>", true),
        ("XA", true),
        ("I<XA>", true),
        ("X<int>::M", true),
        ("XM", true),
        ("L", true),
    ];
    let reads = [
        "sizeof(T) > 0",
        "sizeof(T[2]) > 0 && alignof(T &) > 0",
        "__is_base_of(B, T)",
        "__is_empty(T) || true",
        // An array whose bound depends on the parameter is one of its
        // element: the bound is an expression, which is looked at by itself.
        "sizeof(T[2][sizeof(T)]) > 0 && alignof(T[][sizeof(T)]) > 0",
        "!__is_empty(T[sizeof(T)])",
    ];
    for (i, read) in reads.into_iter().enumerate() {
        let concept = format!("template<class T> concept C = ({read});");
        for (class, selects) in classes {
            concept_selects(&format!("finished-{i}"), types, &concept, class, selects);
        }
    }
    let cases = [
        ("template<class T> concept C = sizeof(T) == 8;", "X<int *> *", false),
        ("template<class T> concept C = !__is_empty(T);", "X<int *> *", false),
        ("template<class T> concept C = sizeof(T) > 8;", "X<int *> &", true),
        ("template<class T> concept C = sizeof(T[2][sizeof(T)]) == 32;", "int", false),
        ("template<class T> concept C = sizeof(void (*)(T (&)[sizeof(T)])) == 8;", "D", false),
        ("template<class T> concept C = sizeof(void (*)(T (&)[sizeof(T)])) == 8;", "XA", true),
        ("template<class T> concept C = sizeof(char (A::*)[sizeof(T)]) == 8;", "D", false),
        ("template<class T> concept C = sizeof(char (A::*)[sizeof(T)]) == 8;", "XA", true),
        // A closure made in a function template: only its context says so.
        ("template<class T> concept C = sizeof(T) > 0;", "Z", true),
        // The second operand is the one that has to be complete.
        ("template<class T, class U> concept C = !__is_base_of(T, U);", "A, X<int *>", true),
        // `DX` has a base that is made from a template.
        ("template<class T, class U> concept C = __is_base_of(U, T);", "DX, XB<int>", true),
        ("template<class T, class U> concept C = __is_base_of(U, T);", "X<int *>, B", true),
        ("template<class T, class U> concept C = sizeof(T) > 0;", "D, X<int *>", false),
        ("template<class T, class U> concept C = sizeof(U) > 0;", "D, X<int *>", true),
        ("template<class... T> concept C = ((sizeof(T) > 0) && ...);", "D, D", false),
        ("template<class... T> concept C = ((sizeof(T) > 0) && ...);", "D, X<int *>", true),
        ("template<class... T> concept C = ((sizeof(char[sizeof(T)]) > 0) && ...);", "D, A", false),
        ("template<class... T> concept C = ((sizeof(char[sizeof(T)]) > 0) && ...);", "D, XA", true),
        (
            "template<class... T> concept C = sizeof(void (*)(char (&...p)[sizeof(T)])) == 8;",
            "D, A",
            false,
        ),
        (
            "template<class... T> concept C = sizeof(void (*)(char (&...p)[sizeof(T)])) == 8;",
            "D, XA",
            true,
        ),
    ];
    for (concept, args, selects) in cases {
        concept_selects("finished-one", types, concept, args, selects);
    }
}

/// Converting a number or a pointer to a number and destroying one select no
/// function. Binding a reference to the operand's own type can complete a
/// class made from a template. A cast between pointers can look at bases.
#[test]
fn a_conversion_or_a_destruction_selects_for_a_class_only() {
    let types = "struct D { operator int() const; }; struct F : D { F(int); }; enum E { e };\n\
        enum class S { s };\n\
        template<class T> struct X { enum M { m }; enum class N { n }; };\n\
        using XM = X<int>::M; using XN = X<int>::N; using P = decltype(nullptr);\n";
    let cases = [
        ("requires(T &t) { t.~T(); }", "int", "", false),
        ("requires(T &t) { t.~T(); }", "D *", "", false),
        ("requires(T &t) { t.~T(); }", "X<int> *", "", false),
        ("requires(T &t) { t.~T(); }", "E", "", false),
        ("requires(T &t) { t.~T(); }", "D", "", true),
        ("requires(T &t) { t.~T(); }", "X<int>", "", true),
        ("requires(T &t) { t.~T(); }", "XM", "", false),
        ("(requires(T &t) { t.~T(); } || true)", "D[2]", "", true),
        ("(requires(T t) { t.~T(); } || true)", "D &", "", true),
        // The operand of a cast that binds is looked at too.
        ("requires(T t) { static_cast<T &&>(static_cast<T>(t)); }", "D", "", true),
        ("requires(T *t) { t->~T(); }", "int", "", false),
        ("requires(T *t) { t->~T(); }", "D", "", true),
        ("requires(T &t) { { t.~T() } noexcept; }", "int", "", false),
        ("requires(T &t) { { t.~T() } noexcept; }", "D", "", true),
        ("requires(T t) { static_cast<U>(t); }", "int", "bool", false),
        ("requires(T t) { static_cast<U>(t); }", "S", "int", false),
        ("requires(T t) { static_cast<U>(t); }", "int", "E", false),
        ("requires(T t) { static_cast<U>(t); }", "XM", "int", false),
        ("requires(T t) { static_cast<U>(t); }", "int", "XM", false),
        ("requires(T t) { static_cast<U>(t); }", "XN", "int", false),
        ("requires(T t) { static_cast<U>(t); }", "int", "XN", false),
        ("requires(T t) { static_cast<U>(t); }", "D *", "bool", false),
        ("requires(T t) { static_cast<U>(t); }", "D &", "int", true),
        ("requires(T t) { static_cast<U &>(t); }", "F", "D", true),
        ("requires(T &t) { static_cast<U &>(t); }", "D", "F", true),
        ("requires(T t) { static_cast<U>(t); }", "D", "int", true),
        ("requires(T t) { static_cast<U>(t); }", "int", "F", true),
        ("requires(T t) { static_cast<U>(t); }", "F *", "D *", true),
        ("requires(T t) { (U)t; }", "int", "bool", false),
        ("requires(T t) { (U)t; }", "D", "int", true),
        ("requires(T t) { U(t); }", "int", "bool", false),
        ("requires(T t) { U(t); }", "int", "F", true),
        ("requires(T t) { bool(t); }", "int", "", false),
        ("requires(T t) { bool(t); }", "P", "", false),
        ("requires(T t) { bool(t); }", "D", "", true),
        // An array counts, although converting it selects no function.
        ("requires(T &t) { bool(t); }", "int[2]", "", true),
        ("requires(T t) { T(); }", "int", "", false),
        ("requires(T &&t) { static_cast<T &&>(t); }", "D", "", false),
        ("requires(T &&t) { static_cast<T &&>(t); }", "X<int>", "", true),
        ("requires(T &&t) { static_cast<T &&>(t); }", "X<int> &", "", true),
        ("requires(T &&t) { static_cast<T &&>(t); }", "X<int> &&", "", true),
        ("requires(T &&t) { static_cast<T &&>(t); }", "X<int> (&)[2]", "", true),
        ("requires(T &t) { static_cast<T &>(t); }", "X<int>", "", true),
        ("requires(T &t) { static_cast<T &>(t); }", "D", "", false),
        ("requires(T &t) { static_cast<T &>(t); }", "X<int> *", "", false),
        ("requires(T (&a)[2]) { static_cast<T (&)[2]>(a); }", "X<int>", "", true),
        ("requires(T (&a)[2]) { static_cast<T (&)[2]>(a); }", "D", "", false),
        ("requires(T &t) { noexcept(static_cast<T &>(t)); }", "X<int>", "", true),
        ("requires(T &t) { (T &)t; }", "X<int>", "", true),
        ("requires(T &t) { (T &)t; }", "D", "", false),
        ("requires(const T &t) { static_cast<T>(t); }", "D", "", true),
        ("(requires(const T &t) { static_cast<T &&>(t); } || true)", "D", "", true),
    ];
    for (clause, t, u, selects) in cases {
        let (head, args) = match u {
            "" => ("class T", t.to_owned()),
            _ => ("class T, class U", format!("{t}, {u}")),
        };
        let concept = format!("template<{head}> concept C = {clause};");
        concept_selects("built-in", types, &concept, &args, selects);
    }
    // A member function names a specialization, so L is not closed.
    concept_selects(
        "built-in-open",
        "template<class T> struct X { T *p; }; struct L { void f(X<int>); }; extern L l;\n",
        "template<class T, T &r> concept C = noexcept(static_cast<T &>(r));",
        "L, l",
        true,
    );
    // The operand of a cast that selects nothing keeps its own account.
    let source = "struct D {}; D &g(D &);\n\
        template<class T> concept C = requires(T &t) { static_cast<T &>(g(t)); };\n\
        static_assert(C<D>);\n";
    let operand = "<D> rows=1 unaccounted=0 cert=1; made=expr 'g' -> g; \
        place=written:concept; root[0]=requires (D &t) { }";
    has_keys("built-in-operand", "C", source, &[operand]);
}

/// The constraint of a partial specialization that names nothing decides which
/// specialization is chosen. Where it can select without a token, for a class
/// or for a specialization, no key of the partial specialization is
/// certified, refused (`failed`) or chosen.
#[test]
fn a_partial_specialization_chosen_without_a_token_is_not_certified() {
    let source = "struct X { X(); };\n\
        template<class T> struct Z { static constexpr int n = 1; };\n\
        template<class T> requires (noexcept(T())) struct Z<T *> { static constexpr int n = 2; };\n\
        int a[Z<X *>::n];\n\
        template<class T> constexpr int v = 1;\n\
        template<class T> requires (noexcept(T())) constexpr int v<T *> = 2;\n\
        int b[v<X *>];\n\
        static_assert(sizeof(a) == sizeof(int) && sizeof(b) == sizeof(int));\n";
    // The clause, and the verdict for an ordinary class and a specialization.
    let clauses = [
        ("noexcept(T())", " failed cert=0", " failed cert=0"),
        ("__is_complete_type(T)", " cert=0", " failed cert=0"),
        ("__is_convertible(T *, int *)", " failed cert=0", " failed cert=0"),
        ("__is_constructible(T, int)", " failed cert=0", " failed cert=0"),
        // The ordinary class is complete, and `int` is no base of any class.
        ("__is_base_of(int, T)", " failed cert=1", " failed cert=0"),
        ("requires (T *t) { *t; }", " cert=0", " cert=0"),
        ("requires (T &t) { sizeof(t); }", " cert=1", " cert=0"),
    ];
    let mut every = "struct X { X(); };\n".to_owned();
    for (i, (clause, ..)) in clauses.iter().enumerate() {
        write!(
            every,
            "template<class T> struct Y{i} {{ Y{i}(); }};\n\
             template<class T> struct Z{i} {{}};\n\
             template<class T> requires ({clause}) struct Z{i}<T *> {{}};\n\
             template<class T> constexpr int v{i} = 1;\n\
             template<class T> requires ({clause}) constexpr int v{i}<T *> = 2;\n\
             Z{i}<X *> a{i}; Z{i}<Y{i}<int> *> b{i};\n\
             int c{i} = v{i}<X *> + v{i}<Y{i}<char> *>;\n"
        )
        .unwrap();
    }
    let dir = scratch("constraint-accounts-chosen-partial");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    std::fs::write(dir.join("b.cpp"), every).unwrap();
    for level in ["22", "19"] {
        let text = unplaced(&dump(&dir, "c++20", level, &[], "a.cpp"));
        let has = |text: &str, name: &str, arg: &str, verdict: &str| {
            let key = format!("key=partial:{name}<{arg} *> rows=0 unaccounted=0{verdict}\n");
            assert!(text.contains(&key), "{key} at level {level}\n{text}");
        };
        has(&text, "Z", "X", " failed cert=0");
        has(&text, "v", "X", " failed cert=0");
        let text = unplaced(&dump(&dir, "c++20", level, &[], "b.cpp"));
        for (i, (_, class, specialization)) in clauses.iter().enumerate() {
            has(&text, &format!("Z{i}"), "X", class);
            has(&text, &format!("v{i}"), "X", class);
            has(&text, &format!("Z{i}"), &format!("Y{i}<int>"), specialization);
            has(&text, &format!("v{i}"), &format!("Y{i}<char>"), specialization);
        }
    }
}

/// The constraint of an alias template that names nothing has a key of its
/// own, and what uses the alias is not certified through it, whether the
/// constraint holds or not. The key of the alias speaks for its type alone.
#[test]
fn a_constrained_alias_template_is_not_certified_without_a_token() {
    let source = "template<class T> struct Box { using t = T; };\n\
        #ifdef HOLDS\n\
        struct F { int i; }; struct N { N() noexcept; };\n\
        #else\n\
        struct F; struct N { N(); };\n\
        #endif\n\
        template<class T> requires (__is_complete_type(T)) using A4 = Box<T>;\n\
        template<class T> requires (noexcept(T())) using A5 = Box<T>;\n\
        template<class T> concept C4 = requires { typename A4<T>; };\n\
        template<class T> concept C5 = requires { typename A5<T>; };\n\
        bool c4 = C4<F>, c5 = C5<N>;\n\
        #ifdef HOLDS\n\
        static_assert(C4<F> && C5<N>); using D4 = A4<F>; using D5 = A5<N>;\n\
        #else\n\
        static_assert(!C4<F> && !C5<N>);\n\
        #endif\n";
    let dir = scratch("constraint-accounts-alias");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        for (define, outcome) in [("-DHOLDS", ""), ("-DREFUSED", " unsatisfied")] {
            let text = unplaced(&dump(&dir, "c++20", level, &[define], "a.cpp"));
            for (reader, alias, arg) in [("C4", "A4", "F"), ("C5", "A5", "N")] {
                // The answer about `F` can change when `F` is completed.
                let read = usize::from(define == "-DREFUSED" && arg == "F");
                let mut lines = vec![
                    format!("key=sat:{alias}<{arg}> rows=0 unaccounted=1{outcome} cert=0\n"),
                    format!("key=sat:{reader}<{arg}> rows=0 unaccounted={read}{outcome} cert=0\n"),
                    format!("key=sat:{reader}<{arg}> delegation=sat:{alias}<{arg}>\n"),
                ];
                if outcome.is_empty() {
                    lines.push(format!("key=alias:{alias}<{arg}> rows=0 unaccounted=0 cert=1\n"));
                }
                for line in lines {
                    assert!(text.contains(&line), "{line} at level {level}, {define}\n{text}");
                }
            }
        }
    }
}

/// A trait that reads the definition of a specialization completes it, and
/// what the class is made of is looked up there: another `Tr` flips the
/// answer. No row or reached key stands for that, so the check counts it,
/// also beside the name of the class template and in a written head, whether
/// the constraint forms the specialization (itself, through an alias, as a
/// base, a member type or an array) or has it as an argument. The definition
/// of a class written outside templates needs no such record.
#[test]
fn a_trait_that_completes_a_specialization_counts() {
    let types = "struct E {}; struct X { int v; };\n\
        #ifdef FLIP\n\
        template<class T> struct Tr { using type = E; };\n\
        #else\n\
        template<class T> struct Tr { using type = int; };\n\
        #endif\n\
        template<class T> struct P1 { [[no_unique_address]] typename Tr<T>::type t; };\n\
        template<class T> struct P { struct M { [[no_unique_address]] typename Tr<T>::type t; }; };\n\
        template<class T> using I = T; template<class T> using A = P1<T>;\n\
        template<class T> concept Any = true; struct B {};\n\
        template<class T> struct Z { static constexpr int n = 0; };\n\
        template<class T> requires (!__is_empty(P1<T>)) struct Z<T *> {\n\
        static constexpr int n = 1; };\n\
        int z[Z<X *>::n + 1];\n";
    // The clause, the argument, whether it counts, and whether it flips.
    let cases = [
        ("!__is_empty(P1<T>)", "X", true, true),
        ("!__is_empty(A<T>)", "X", true, true),
        ("!__is_empty(I<P1<T>>)", "X", true, true),
        ("!__is_empty(typename P<T>::M)", "X", true, true),
        ("Any<T> && !__is_empty(T)", "P1<X>", true, true),
        ("Any<T> && !__is_empty(T)", "A<X>", true, true),
        ("Any<T> && !__is_empty(T)", "P<X>::M", true, true),
        ("Any<T> && !__is_empty(T)", "X", false, false),
        ("!__is_base_of(B, P1<T>)", "X", true, false),
        ("!__is_base_of(P1<T>, T)", "X", false, false),
        ("!__is_final(P1<T>)", "X", true, false),
        ("!__is_abstract(P1<T>)", "X", true, false),
        ("!__is_polymorphic(P1<T>)", "X", true, false),
        ("__is_aggregate(P1<T>[2])", "X", true, false),
        ("__is_standard_layout(P1<T>)", "X", true, false),
        ("__is_layout_compatible(P1<T>, P1<T>)", "X", true, false),
        ("!__is_pointer_interconvertible_base_of(B, P1<T>)", "X", true, false),
        ("__is_trivially_copyable(P1<T>)", "X", true, false),
        ("__is_constructible(P1<T>)", "X", true, false),
        ("!__is_same(P1<T>, T)", "X", false, false),
        // A pointer or a reference is no class: nothing is completed to say so.
        ("!__is_empty(P1<T> *)", "X", false, false),
        ("!__is_empty(P1<T> &)", "X", false, false),
        ("Any<T> && !__is_empty(T)", "P1<X> *", false, false),
        ("Any<T> && !__is_empty(T)", "P1<X> &", false, false),
        ("Any<T> && !__is_base_of(B, T)", "P1<X> &&", false, false),
        ("Any<T> && !__is_final(T)", "int P1<X>::*", false, false),
        // Nor is one trait asked of a reference alone.
        ("Any<T> && !__is_trivially_copyable(T)", "P1<X> &", false, false),
        ("Any<T> && __is_trivially_copyable(T)", "P1<X> *", false, false),
    ];
    let partial = Some("partial:Z<X *>");
    trait_cases("instantiates", types, &cases, partial);
}

/// A trait that converts one type to another looks for a base in the class
/// that a pointer or a reference names, so it completes that class.
#[test]
fn a_trait_that_converts_to_a_base_counts() {
    let types = "struct E {}; struct B {}; struct X {};\n\
        #ifdef FLIP\n\
        template<class T> struct Tr { using type = E; };\n\
        #else\n\
        template<class T> struct Tr { using type = B; };\n\
        #endif\n\
        template<class T> struct D : Tr<T>::type {};\n\
        template<class T> concept Any = true;\n";
    let cases = [
        ("Any<T> && __is_convertible(T, B &)", "D<X> &", true, true),
        ("Any<T> && __is_convertible(T, B *)", "D<X> *", true, true),
        ("__is_convertible(D<T> &, B &)", "X", true, true),
        ("__is_convertible(D<T> *, B *)", "X", true, true),
        ("__is_constructible(B *, D<T> *)", "X", true, true),
        ("__is_assignable(B *&, D<T> *)", "X", true, true),
        ("Any<T> && __is_convertible(int B::*, T)", "int D<X>::*", true, true),
        // The class is not made from a template.
        ("Any<T> && !__is_convertible(T, B *)", "X *", false, false),
        // These complete nothing and are counted all the same: the check
        // does not compare the two sides.
        ("Any<T> && __is_convertible(T, T)", "D<X> &", true, false),
        ("Any<T> && __is_convertible(T, void *)", "D<X> *", true, false),
    ];
    trait_cases("converts", types, &cases, None);
}

/// The row of `type` names the member, not the class behind it: the trait
/// completes `D<X>`, whose base another definition of `Tr` changes.
#[test]
fn a_trait_that_completes_a_member_type_counts() {
    let types = "struct E {}; struct B {}; struct X {};\n\
        #ifdef FLIP\n\
        template<class T> struct Tr { using type = E; };\n\
        #else\n\
        template<class T> struct Tr { using type = B; };\n\
        #endif\n\
        template<class T> struct D : Tr<T>::type {}; struct P : B {};\n\
        struct HoldsD { using type = D<X>; }; struct HoldsP { using type = P; };\n";
    let cases = [
        ("__is_base_of(B, typename T::type)", "HoldsD", true, true),
        ("__is_convertible(typename T::type *, B *)", "HoldsD", true, true),
        // This counts too much: `P` is not made from a template, but the
        // check does not look at the type that a member names.
        ("__is_base_of(B, typename T::type)", "HoldsP", true, false),
        // The form of the type completes nothing, but `HoldsD` names a type
        // made from a template, and `HoldsP` does not.
        ("__is_class(typename T::type)", "HoldsD", true, false),
        ("__is_class(typename T::type)", "HoldsP", false, false),
    ];
    trait_cases("member", types, &cases, None);
}

/// Known gap, WP-5834: only a trait written in the constraint itself counts.
/// One behind the name of a variable template or of a class template
/// completes the same class, and the key is still certified on both sides of
/// a flip.
#[test]
fn a_trait_reached_through_a_name_is_not_counted_yet() {
    let types = "struct E {}; struct B { int b; }; struct X {};\n\
        #ifdef FLIP\n\
        template<class T> struct Tr { using type = E; };\n\
        #else\n\
        template<class T> struct Tr { using type = B; };\n\
        #endif\n\
        template<class T> struct D : Tr<T>::type {};\n\
        template<bool b> struct K { static constexpr bool value = b; };\n\
        template<class T> constexpr bool empty_v = __is_empty(T);\n\
        template<class T> struct empty : K<__is_empty(T)> {};\n\
        template<class U, class T> constexpr bool base_v = __is_base_of(U, T);\n\
        template<class F, class T> constexpr bool conv_v = __is_convertible(F, T);\n";
    let cases = [
        ("!empty_v<T>", "D<X>", false, true),
        ("!empty<T>::value", "D<X>", false, true),
        ("base_v<B, T>", "D<X>", false, true),
        ("conv_v<T *, B *>", "D<X>", false, true),
        ("!empty_v<D<T>>", "X", false, true),
    ];
    trait_cases("named", types, &cases, None);
}

/// Checks each clause with its argument at both levels and with both
/// definitions of `Tr`: whether the key counts a lookup, and whether the
/// other definition flips the answer. `partial` names a key of the types.
fn trait_cases(name: &str, types: &str, cases: &[(&str, &str, bool, bool)], partial: Option<&str>) {
    let dir = scratch(&format!("constraint-accounts-{name}"));
    let flips = [("-DHOLDS", false), ("-DFLIP", true)];
    for &(clause, arg, counts, answer_flips) in cases {
        let source = format!(
            "{types}template<class T> concept C = {clause};\n\
             template<class T> int f(T) {{ return C<T>; }} bool c = C<{arg}>;\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            for (define, flip) in flips {
                let text = dump(&dir, "c++20", level, &[define], "a.cpp");
                let found = keys(&text, "C");
                assert_eq!(found.len(), 1, "{clause}: {found:?}");
                let verdict = |k: &String| k.split(';').next().unwrap().to_owned();
                let verdict = verdict(&found[0]);
                assert_eq!(verdict.contains(" unsatisfied"), flip && answer_flips, "{found:?}");
                assert_eq!(verdict.ends_with(" cert=0"), counts, "{clause}: {found:?}");
                assert_eq!(verdict.contains(" unaccounted=1"), counts, "{clause}: {found:?}");
                let Some(partial) = partial else { continue };
                let text = unplaced(&text);
                let failed = if flip { " failed" } else { "" };
                let partial = format!("key={partial} rows=0 unaccounted=0{failed} cert=0\n");
                assert!(text.contains(&partial), "{partial} at level {level}\n{text}");
            }
        }
    }
}

/// Each clause names nothing, or only the member that `typename T::type`
/// finds, and what it selects depends on a definition that its key does not
/// name: another one flips the answer, and the key counts a lookup on both
/// sides (WP-5645). Before, each of these keys and every alias that asks for
/// it was certified on both sides.
#[test]
fn a_selection_that_another_definition_flips_is_not_certified() {
    let cases = [
        ("noexcept(T())", "Plain", 0),
        ("noexcept(T())", "Ctor<int>", 0),
        ("requires { { T() } noexcept; }", "Plain", 0),
        ("requires { { T() } noexcept; }", "Ctor<int>", 0),
        ("__is_layout_compatible(T, Two<int>)", "Two<char>", 0),
        ("requires { T{{1, 2}, 3}; }", "Init<int>", 0),
        ("requires { false ? T() : C(); }", "int", 0),
        ("requires (T a) { false ? a : C(); }", "int", 0),
        ("__is_base_of(M, typename T::type)", "Member", 1),
    ];
    for (clause, arg, rows) in cases {
        flips(clause, arg, |alias, concept, unsatisfied, text| {
            assert_eq!(alias, "rows=0 unaccounted=0 cert=0", "{clause}: {text}");
            let counted = format!("rows={rows} unaccounted=1{unsatisfied} cert=0");
            assert_eq!(concept, Some(&counted[..]), "{clause}: {text}");
            assert!(text.contains("key=alias:F delegation=sat:K\n"), "{clause}: {text}");
        });
    }
}

/// A class written outside templates counts where a base of it is made from a
/// template: a specialization of that template flips the answer. Before
/// WP-5645 the alias was certified on both sides. `constraint_closed_types.rs`
/// has the other types that are not closed.
#[test]
fn a_base_made_from_a_template_is_counted() {
    flips("__is_base_of(M, T)", "Derived", |alias, concept, unsatisfied, text| {
        assert_eq!(alias, "rows=0 unaccounted=0 cert=0", "{text}");
        let counted = format!("rows=0 unaccounted=1{unsatisfied} cert=0");
        assert_eq!(concept, Some(&counted[..]), "{text}");
    });
}

/// Asks the concept `K = clause` of `arg` through the alias `F`, with two sets
/// of definitions between which the answer flips (a static assertion checks
/// it), at both levels. `check` is given the head lines of the two keys, the
/// outcome that the concept's shows, and the dump without places and
/// arguments.
fn flips(clause: &str, arg: &str, check: impl Fn(&str, Option<&str>, &str, &str)) {
    const TYPES: &str = "\
template<class T, T V> struct IC { static constexpr T value = V; };
struct M {}; struct O {};
template<class T> struct Two { int i, j; };
template<class T> struct Init { int a[2]; int b; };
template<class T> struct Base : M {};
#ifdef FLIP
template<class T> struct Ctor { int i; Ctor() {} };
template<> struct Two<char> { int i; char j; };
template<> struct Init<int> { int b; };
template<> struct Base<int> : O {};
#else
template<class T> struct Ctor { int i; };
#endif
struct Plain : Ctor<int> {}; struct Derived : Base<int> {}; struct Member { using type = Derived; };
struct C {
  template<class T, class = typename T::nope> C(T);
#ifdef FLIP
  C(int) = delete;
#else
  C(int);
#endif
  C() = default;
};
";
    let dir = scratch("constraint-accounts-flips");
    let source = format!(
        "{TYPES}template<class T> concept K = {clause};\n\
         template<class T> using F = IC<bool, K<T>>;\nstatic_assert(F<{arg}>::value == HOLDS);\n"
    );
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        for (defines, unsatisfied) in
            [(&["-DHOLDS=true"][..], ""), (&["-DHOLDS=false", "-DFLIP"], " unsatisfied")]
        {
            let text = dump(&dir, "c++20", level, defines, "a.cpp");
            // Without `<arguments>`: each of the two templates has one key.
            let mut lines = String::new();
            for line in unplaced(&text).lines().filter(|l| l.starts_with("keys  key=")) {
                let mut depth = 0;
                lines.extend(line.chars().filter(|&c| {
                    depth += i32::from(c == '<');
                    let kept = depth == 0;
                    depth -= i32::from(c == '>');
                    kept
                }));
                lines.push('\n');
            }
            let head = |key: &str| {
                let start = format!("keys  key={key} rows=");
                let mut found = lines.lines().filter(|l| l.starts_with(&start));
                let head = found.next().map(|l| &l[start.len() - "rows=".len()..]);
                assert_eq!(found.next(), None, "{clause}: {lines}");
                head
            };
            check(head("alias:F").expect(&lines), head("sat:K"), unsatisfied, &lines);
        }
    }
}

/// Each part of the walk over a constraint decides an account of its own: the
/// clause of a member that is no template, a statement expression, the object
/// type of a pseudo-destructor, `typeid`, the type of an expression, the
/// arguments of a class around a friend and of the outermost class, and the
/// template arguments that are no plain class.
#[test]
fn each_part_of_the_walk_has_its_account() {
    let before = "template<class T> struct X { char c; };\n\
        template<class T> concept Any = true;\n\
        struct D { int i; };\n\
        struct Q { using x = int; operator bool() const; };\n\
        namespace std { class type_info; }\n";
    let counted = "unaccounted=1 cert=0";
    let certified = "unaccounted=0 cert=1";
    let cases = [
        (
            "m",
            "template<class T> struct S {\n\
             int m() requires (Any<T> && !__is_empty(X<T>)) { return 1; } };\n\
             int a = S<int>().m();\n",
            counted,
        ),
        (
            "m",
            "template<class T> int g() { struct L { int m() requires requires {\n\
             typename T::x; ({ (bool)T(); }); } { return 1; } }; return L().m(); }\n\
             int a = g<Q>();\n",
            counted,
        ),
        (
            "K",
            "template<class A, class B> concept K = requires (A a) { a.~B(); };\n\
             bool a = K<X<int>, int>;\n",
            "unaccounted=1 unsatisfied cert=0",
        ),
        (
            "f",
            "template<class V> int f(V u) requires requires { typeid(V); };\n\
             int a = sizeof(f(X<int>()));\n",
            counted,
        ),
        (
            "f",
            "template<class V> int f(V &u) requires requires { typeid(u); };\n\
             extern X<int> xi; int a = sizeof(f(xi));\n",
            counted,
        ),
        (
            "f",
            "template<class V> int f(V u) requires (Any<V> && !__is_empty(decltype(V(u))));\n\
             int a = sizeof(f(X<int>()));\n",
            counted,
        ),
        (
            "fr",
            "template<class T> struct R {\n\
             template<class V> friend int fr(R, V x) requires (sizeof(T) == 1) { return 1; } };\n\
             int a = fr(R<X<int>>(), 1);\n",
            counted,
        ),
        (
            "m",
            "template<class T> struct O { template<class V> struct I {\n\
             template<class W> int m(W x) requires (sizeof(T) == 1) { return 1; } }; };\n\
             int a = O<X<int>>::I<int>().m(1);\n",
            counted,
        ),
        (
            "m",
            "template<template<class> class TT, class T> struct R {\n\
             int m() requires (sizeof(T) == 4) { return 1; } };\n\
             int a = R<X, int>().m();\n",
            counted,
        ),
    ];
    let dir = scratch("constraint-accounts-walk");
    for (of, source, expected) in cases {
        std::fs::write(dir.join("a.cpp"), format!("{before}{source}")).unwrap();
        for level in ["22", "19"] {
            let found = keys(&dump(&dir, "c++20", level, &[], "a.cpp"), of);
            let heads = found.iter().map(|k| k.split(';').next().unwrap());
            let heads: Vec<_> = heads.filter(|h| h.ends_with(expected)).collect();
            assert_eq!((found.len(), heads.len()), (1, 1), "{source}at level {level}: {found:?}");
        }
    }
    // Neither side of these conversions is completed.
    let source = format!(
        "{before}template<class T, class U> requires (Any<T> && !__is_convertible(T, U))\n\
         struct S {{}};\nS<X<int> *[2], D *> a; S<int D::*, int> b;\n"
    );
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let found = keys(&dump(&dir, "c++20", level, &[], "a.cpp"), "S");
        assert_eq!(found.len(), 2, "level {level}: {found:?}");
        let head = |k: &String| k.split(';').next().unwrap().ends_with(certified);
        assert!(found.iter().all(head), "level {level}: {found:?}");
    }
}

/// The arguments of a key name a specialization, not what completing it looks
/// up: another `Tr` gives `Y` another base and flips the answer, and the key
/// reaches no record of that lookup.
#[test]
fn a_trait_that_completes_an_argument_counts() {
    let source = "struct E {}; struct B {};\n\
        #ifdef FLIP\n\
        template<class T> struct Tr { using type = E; };\n\
        #else\n\
        template<class T> struct Tr { using type = B; };\n\
        #endif\n\
        template<class T> struct Y : Tr<T>::type {};\n\
        template<class T> concept Any = true;\n\
        template<class T> concept C1 = __is_base_of(B, T);\n\
        template<class U, class T> concept C2 = Any<T> && __is_base_of(U, T);\n\
        template<class T> concept C3 = Any<T> && __is_empty(T);\n\
        template<class U, class T> concept C4 = Any<T> && !__is_base_of(U, T);\n\
        bool a = C1<Y<int>>, b = C2<B, Y<char>>, c = C3<Y<long>>, d = C4<Y<short>, B>;\n";
    let dir = scratch("constraint-accounts-argument");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        for (define, outcome) in [("-DHOLDS", ""), ("-DFLIP", " unsatisfied")] {
            let text = dump(&dir, "c++20", level, &[define], "a.cpp");
            let found = keys(&text, "C");
            let heads: Vec<_> = found.iter().map(|k| k.split(';').next().unwrap()).collect();
            let counted = "rows=0 unaccounted=1";
            let expected = [
                format!("<B, Y<char>> {counted}{outcome} cert=0"),
                format!("<Y<int>> {counted}{outcome} cert=0"),
                format!("<Y<long>> {counted} cert=0"),
                // The first operand is not completed.
                "<Y<short>, B> rows=0 unaccounted=0 cert=1".to_owned(),
            ];
            assert_eq!(heads, expected, "level {level}, {define}");
        }
    }
}

/// Every type trait, asked of an ordinary class, of a specialization that is
/// not complete yet and of one that is. A trait counts for each of them
/// unless it is in one of the two lists: one that is let through without a
/// line here fails this test.
#[test]
fn a_type_trait_counts_unless_it_reads_no_function() {
    // They read the form of the type: they count for none.
    let form = "__is_same __is_same_as __is_arithmetic __is_array __is_bounded_array __is_class \
        __is_compound __is_const __is_enum __is_floating_point __is_function __is_fundamental \
        __is_integral __is_lvalue_reference __is_member_function_pointer \
        __is_member_object_pointer __is_member_pointer __is_nullptr __is_object __is_pointer \
        __is_reference __is_referenceable __is_rvalue_reference __is_scalar __is_scoped_enum \
        __is_signed __is_unbounded_array __is_union __is_unsigned __is_void __is_volatile";
    // They read the definition of the class: they count for a specialization.
    let definition = "__is_abstract __is_aggregate __is_base_of __builtin_is_virtual_base_of \
        __is_empty __is_final __is_layout_compatible __is_pointer_interconvertible_base_of \
        __is_polymorphic __is_standard_layout";
    let binary = "__is_base_of __builtin_is_virtual_base_of __is_same __is_same_as \
        __is_assignable __is_convertible __is_convertible_to __is_layout_compatible \
        __is_nothrow_assignable __is_nothrow_convertible __is_pointer_interconvertible_base_of \
        __is_trivially_assignable __reference_binds_to_temporary \
        __reference_constructs_from_temporary __reference_converts_from_temporary \
        __builtin_types_compatible_p __builtin_lt_synthesizes_from_spaceship \
        __builtin_le_synthesizes_from_spaceship __builtin_gt_synthesizes_from_spaceship \
        __builtin_ge_synthesizes_from_spaceship";
    // These take an expression and are no `TypeTraitExpr`, or are no word of
    // this language mode.
    let other = "__array_rank __array_extent __is_lvalue_expr __is_rvalue_expr \
        __is_referenceable __builtin_types_compatible_p";
    let has = |list: &str, name: &str| list.split_whitespace().any(|n| n == name);
    let traits = || kiln_ast::expr::TypeTrait::all().iter().map(|t| t.spelling());
    let listed = [form, definition, binary, other].map(|l| l.split_whitespace());
    assert!(listed.into_iter().flatten().all(|n| traits().any(|t| t == n)));
    let mut source = "struct D { int m; }; template<int> struct N;\n\
        template<class T> struct X { int m; };\n\
        template<class T> struct X<T *> { long m; };\n\
        inline X<char *> done;\n"
        .to_owned();
    let asked: Vec<_> = traits().filter(|t| !has(other, t)).collect();
    for (i, name) in asked.iter().enumerate() {
        let operands = if has(binary, name) { "T, T" } else { "T" };
        write!(
            source,
            "template<class T> concept C{i}_ = {name}({operands}) == 0 || true;\n\
             static_assert(C{i}_<D> && C{i}_<X<N<{i}> *>> && C{i}_<X<char *>>);\n"
        )
        .unwrap();
    }
    let dir = scratch("constraint-accounts-every-trait");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        for (i, name) in asked.iter().enumerate() {
            let expected = if has(form, name) {
                vec![]
            } else if has(definition, name) {
                vec![format!("<X<N<{i}> *>>"), "<X<char *>>".to_owned()]
            } else {
                vec!["<D>".to_owned(), format!("<X<N<{i}> *>>"), "<X<char *>>".to_owned()]
            };
            let mut found = keys(&text, &format!("C{i}_"));
            found.sort();
            let heads: Vec<_> = found.iter().map(|k| k.split(';').next().unwrap()).collect();
            let expected: Vec<_> =
                expected.iter().map(|c| format!("{c} rows=0 unaccounted=1 cert=0")).collect();
            assert_eq!(heads, expected, "`{name}` at level {level}");
        }
    }
}

/// The type of a constant template parameter can be computed from the other
/// parameters; its argument has a type of its own, and that one decides:
/// `sizeof` selects for a specialization, by value or by reference.
#[test]
fn the_size_of_a_constant_parameter_is_that_of_its_argument() {
    let types = "struct A {}; int size(A);\n\
        template<class T> struct X { char c; };\n\
        template<class T> struct X<T *> { char c[9]; };\n\
        extern X<int *> x; extern A a; constexpr X<int *> v{}; constexpr A w{};\n";
    let cases = [
        ("template<class T, decltype(size(T())) N> concept C = sizeof(N) == 4;", "A, 0", false),
        (
            "template<class T, decltype(size(T())) N> concept C = sizeof(decltype((N))) == 4;",
            "A, 0",
            false,
        ),
        ("template<class T, X<T> &N> concept C = sizeof(N) == 9;", "int *, x", true),
        ("template<class T, T &N> concept C = sizeof(N) == 1;", "A, a", false),
        ("template<class T, X<T> N> concept C = sizeof(N) == 9;", "int *, v", true),
        ("template<auto N> concept C = sizeof(N) == 9;", "v", true),
        ("template<auto N> concept C = sizeof(N) == 1;", "w", false),
        ("template<auto &N> concept C = sizeof(N) == 9;", "x", true),
        ("template<decltype(auto) N> concept C = sizeof(N) == 9;", "(x)", true),
        ("template<decltype(auto) N> concept C = sizeof(N) == 4;", "4", false),
        ("template<auto... N> concept C = ((sizeof(N) > 0) && ...);", "4, 'c'", false),
        ("template<auto... N> concept C = ((sizeof(N) > 0) && ...);", "4, v, 'c'", true),
        ("template<auto &... N> concept C = ((sizeof(N) > 0) && ...);", "a, x", true),
    ];
    for (concept, args, selects) in cases {
        concept_selects("constant-parameter", types, concept, args, selects);
    }
}

/// A constraint that also names something is accounted for its names alone in
/// a written template-head (WP-5788). An abbreviated function template and a
/// generic lambda have their one unaccounted lookup beside the names.
#[test]
fn a_name_beside_a_selection_without_a_token_does_not_certify_it() {
    let types = "template<class T> struct P; template<class T> struct P<T *> { char c[4]; };\n\
        struct Y { using x = int; operator bool() const;\n\
        Y() = default; Y(int); int f(int); static int s(int); };\n\
        struct Z { using x = int; int f(int); static int s(int); };\n\
        struct YP { using x = int; using y = P<int *>; };\n\
        struct ZP { using x = int; using y = P<int>; };\n\
        int takes(int); extern int arr[2], n;\n\
        struct M { int m(int); }; extern M o;\n\
        template<class T> struct X { using x = T; char c; };\n\
        template<class T> struct X<T *> { using x = T; char c[9]; };\n";
    let cases = [
        ("bool(U{});", "Y", "Z"),
        ("U{} ? 1 : 2;", "Y", "Z"),
        ("U(1);", "Y", "Z"),
        ("requires __is_constructible(U, int);", "Y", "Z"),
        ("requires sizeof(U) > 1;", "X<int *>", "X<int>"),
        // No partial specialization matches: the class is incomplete.
        ("requires sizeof(typename U::y) > 1;", "YP", "ZP"),
        // The function or array is known where the clause is written: only
        // the argument's conversion is left.
        ("::takes(u);", "Y", "Z"),
        ("(takes)(u);", "Y", "Z"),
        ("o.m(u);", "Y", "Z"),
        ("arr[u];", "Y", "Z"),
        // One member function of the argument's class: its name is found.
        ("u.f(u);", "Y", "Z"),
        ("(U::s)(u);", "Y", "Z"),
        // No `operator=` is looked up for these left operands.
        ("n = u;", "Y", "Z"),
        ("*arr = u;", "Y", "Z"),
    ];
    for (i, (requirement, good, bad)) in cases.into_iter().enumerate() {
        let clause = format!("requires {{ typename U::x; {requirement} }}");
        let member = ["U::y", "u.f", "U::s"].iter().any(|m| requirement.contains(m));
        let rows = 1 + usize::from(member);
        for (arg, unsatisfied) in [(good, ""), (bad, " unsatisfied")] {
            let name = format!("token-less-beside-{i}");
            let [written, forms @ ..] = four_forms(&name, types, &clause, arg);
            for found in forms {
                let head = format!("rows={rows} unaccounted=1{unsatisfied} cert=0");
                assert_eq!(found, (head, false), "`{clause}` with {arg}");
            }
            if !clause.contains("sizeof") {
                // `typename U::x` fails: the requirement behind it is a
                // skipped place.
                let cert = unsatisfied.is_empty();
                let head =
                    format!("rows={rows} unaccounted=0{unsatisfied} cert={}", u8::from(cert));
                assert_eq!(written, (head, cert), "`{clause}` with {arg}");
            }
        }
    }
}

/// `operator new` has a row, which is a name beside the conversion of the
/// bound. In a written template-head that conversion is not counted
/// (WP-5788), as before WP-5645; in the other forms it is.
#[test]
fn a_converted_bound_in_a_new_expression_is_counted_beside_operator_new() {
    let types = "struct N { constexpr operator int() const { return 3; } };\n";
    let clause = "requires { new char[2][U{}]; }";
    let [written, forms @ ..] = four_forms("new-bound", types, clause, "N");
    assert_eq!(written, ("rows=1 unaccounted=0 cert=1".to_owned(), true));
    for found in forms {
        assert_eq!(found, ("rows=1 unaccounted=1 cert=0".to_owned(), false));
    }
}

/// A selection at a written name or operator that fails has its row, and the
/// key counts nothing for it beside the one lookup that says that the clause
/// is not judged.
#[test]
fn a_failed_selection_at_a_token_has_its_row() {
    let types = "struct Z { using x = int; };\n\
        int takes(int); int over(int); int over(long); extern int n;\n\
        extern enum E {} e; template<class T> T id(T);\n";
    for (i, (requirement, token)) in [
        ("takes(u)", "takes"),
        ("::over(u)", "over"),
        ("id<int>(u)", "id"),
        ("u()", "("),
        ("u.y()", "y"),
        ("decltype(u)::y", "y"),
        ("u + u", "+"),
        ("!u", "!"),
        ("u += 1", "+="),
        ("u != u", "!="),
        ("u[1]", "["),
        ("n += u", "+="),
        ("n == u", "=="),
        ("e = u", "="),
        ("u = n", "="),
        ("(u + ... + 1)", "+"),
        ("(n = ... = u)", "="),
    ]
    .into_iter()
    .enumerate()
    {
        let fold = requirement.contains("...");
        let (parameter, first) = if fold { ("auto... u", "") } else { ("auto u", "decltype(u)") };
        let first = if fold { String::new() } else { format!("typename {first}::x; ") };
        let dir = scratch(&format!("constraint-accounts-token-{i}"));
        std::fs::write(
            dir.join("a.cpp"),
            format!(
                "{types}int f({parameter}) requires requires {{ {first}{requirement}; }} \
                 {{ return 1; }}\nchar f(...);\nauto v = f(Z());\n"
            ),
        )
        .unwrap();
        for level in ["22", "19"] {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let found = keys(&text, "f");
            assert!(
                found.len() == 1 && found[0].contains(" unaccounted=1 unsatisfied cert=0"),
                "`{requirement}`: {found:?}\n{text}"
            );
            let row = format!("'{token}' -> (unresolved) key=sat:f@");
            assert!(text.contains(&row), "`{requirement}`: no row `{row}`\n{text}");
        }
    }
}

/// A constrained `auto` in the trailing return type of a parameter that is
/// itself a parameter of a trailing return type keeps its constraint's region.
#[test]
fn a_nested_trailing_return_type_accounts_as_a_written_head() {
    let key = |place: &str| {
        format!("<int> rows=0 unaccounted=0 cert=1; place=written:{place}; root[0]=D<int, int>")
    };
    let head = "template<D<int> T> int f(auto (*)() -> auto (*)() -> T) { return 1; }\n";
    let use_f = "using P = auto (*)() -> auto (*)() -> int;\nint a = f(P(nullptr));\n";
    same_keys(
        "nested-trailing-return",
        "f",
        &[CONCEPT2],
        &format!("int f(auto (*)() -> auto (*)() -> D<int> auto) {{ return 1; }}\n{use_f}"),
        &format!("{head}{use_f}"),
        &[&key("expr")],
    );
    let lambda = not_judged(&key("operator"));
    has_keys(
        "nested-trailing-return-lambda",
        "operator()",
        &format!(
            "{CONCEPT2}struct O : decltype([](auto (*)() -> auto (*)() -> D<int> auto) \
             {{ return 1; }}) {{}} f;\n{use_f}"
        ),
        &[&lambda],
    );
}

/// A constrained `auto` that is no parameter's ([dcl.spec.auto]) makes no
/// template: its check is a key of the concept, with the concept's account.
#[test]
fn a_constrained_variable_or_return_type_has_the_concepts_account() {
    let concept = format!("{ADL}template<class T> concept C = requires(T t) {{ hit(t); }};\n");
    let key = "<n::A> rows=1 unaccounted=0 cert=1; made=expr 'hit' -> n::hit; ";
    let root = "; root[0]=requires (n::A t) { }";
    let written = format!("{key}place=written:concept{root}");
    has_keys(
        "variable-control",
        "C",
        &format!(
            "{concept}int f() {{ auto x = n::A(); static_assert(C<decltype(x)>); return 7; }}\n"
        ),
        &[&written],
    );
    let unswept = format!("{key}place=unplaced reason=unswept:hook{root}");
    for (name, source) in [
        ("variable", "int f() { C auto x = n::A(); return 7; }\n"),
        (
            "variable-in-template",
            "template<class T> int f(T t) { C auto x = t; return 7; }\nint a = f(n::A());\n",
        ),
        ("return-type", "C auto f() { return n::A(); }\n"),
        (
            "return-type-in-template",
            "template<class T> C auto f(T t) { return t; }\nn::A a = f(n::A());\n",
        ),
    ] {
        has_keys(name, "C", &format!("{concept}{source}"), &[&unswept]);
    }
}

/// The selection coverage of `source` (spec/ast.md §18.19), without the
/// census.
fn coverage(name: &str, std: &str, level: &str, source: &str) -> Vec<String> {
    let dir = scratch(&format!("constraint-coverage-{name}"));
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    dump(&dir, std, level, &["-fkiln-dump-selection-coverage"], "t.cpp")
        .lines()
        .filter_map(|l| l.strip_prefix("coverage  ").map(str::to_owned))
        .collect()
}

/// `C auto x` has one written extent for its type and its type-constraint:
/// the constraint's keys answer for the names in it, as in a written head,
/// so a key with an open account leaves them incomplete.
#[test]
fn coverage_of_an_invented_parameter_is_its_constraints() {
    for std in ["c++20", "c++23"] {
        for level in ["22", "19"] {
            let of = |name: &str, line: &str| {
                coverage(name, std, level, &format!("{CONCEPT}{CONCEPT2}{line}\n"))
            };
            assert_eq!(
                of(
                    "complete",
                    "template<class T> int f(T, D<typename T::x> auto) { return 1; }\nint a = f(Y(), 1);"
                ),
                ["5:42  incomplete(key-account#0) part=Constraint[0] rows=2"]
            );
            // `T::q` fails the signature. Level 22 substitutes it for the
            // key of the constraints, which leaves both of their names
            // silent; level 19 commits a failed deduction key instead, in
            // which they are skipped places.
            let open = "incomplete(key-account#0)";
            let failed = if level == "22" { "complete" } else { open };
            assert_eq!(
                of(
                    "open",
                    "template<class T> int f(T, D<typename T::x> auto, typename T::q = 0) requires (T::v) { return 1; }\n\
                     int f(...);\nint a = f(Y(), 1);"
                ),
                [
                    format!("5:42  {open} part=Constraint[0] rows=0"),
                    format!("5:63  {failed} part=ParamType[2] rows=1"),
                    format!("5:83  {open} part=Constraint[0] rows=0"),
                ]
            );
        }
    }
}

/// The region an implicit guide repeats is of no text of its own: each part
/// of the class template and its constructor keeps one line, with the rows
/// of the guide's check under it. The guide's key is open, so the names of
/// the constraints it repeats are not complete.
#[test]
fn coverage_has_no_part_of_an_implicit_guide() {
    for level in ["22", "19"] {
        let (rows, key) = if level == "22" { (7, 0) } else { (6, 1) };
        assert_eq!(
            coverage(
                "guide",
                "c++20",
                level,
                &format!(
                    "{GUIDES}template<class T> requires (T::v) struct G {{ G(T, typename T::x) requires (T::w) {{}} }};\n\
                     G g{{Y(), 1}};\n"
                )
            ),
            [
                format!("4:32  incomplete(key-account#{key}) part=Constraint[0] rows=3"),
                format!("4:63  complete part=ParamType[1] rows={rows}"),
                format!("4:79  incomplete(key-account#{key}) part=Constraint[0] rows=4"),
            ]
        );
    }
}

/// The states of the points in the first `clause` of `source`, and whether
/// one of its satisfaction keys has no account.
fn clause_coverage(name: &str, level: &str, source: &str, clause: &str) -> (Vec<String>, bool) {
    let dir = scratch(&format!("constraint-coverage-{name}"));
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    let text = dump(&dir, "c++23", level, &["-fkiln-dump-selection-coverage"], "t.cpp");
    let at = source.find(clause).unwrap();
    let line = source[..at].matches('\n').count() + 1;
    let col = at - source[..at].rfind('\n').map_or(0, |n| n + 1) + 1;
    let points = text
        .lines()
        .filter_map(|l| l.strip_prefix("coverage  ")?.split_once("  "))
        .filter(|(place, _)| {
            let (l, c) = place.split_once(':').unwrap();
            l == line.to_string() && (col..col + clause.len()).contains(&c.parse().unwrap())
        })
        .map(|(_, state)| state.split(" part=").next().unwrap())
        .map(|state| state.split('#').next().unwrap().to_owned())
        .collect();
    let open = text
        .lines()
        .any(|l| l.starts_with("keys ") && l.contains("key=sat:") && l.contains(" unaccounted=? "));
    (points, open)
}

const FAILS_FIRST: &str = "requires(!requires { typename U::type; typename S<T>::type; })";

/// The key of a closure's call operator in a template is one of the rebuilt
/// operator; the clause it checked is its pattern's. Without an account it
/// leaves the names of that clause incomplete, wherever the lambda is.
#[test]
fn a_closures_open_key_leaves_its_clause_incomplete() {
    let lambda = format!("[]<class U>(U u) {FAILS_FIRST} {{ return 0; }}");
    let places = [
        (
            "clause",
            "template<class T> requires ((LAMBDA)(0) == 0) int f(T) { return 1; }\nint a = f(1);",
        ),
        (
            "concept",
            "template<class T> concept C = ((LAMBDA)(0) == 0);\ntemplate<C T> int f(T) { return 1; }\nint a = f(1);",
        ),
        ("variable-type", "template<class T> decltype(LAMBDA) v{};\nint a = v<int>(0);"),
        ("body", "template<class T> auto f(T) { return LAMBDA; }\nint a = f(1)(0);"),
        (
            "return-type",
            "template<class T> auto f(T) -> decltype(LAMBDA) { return {}; }\nint a = f(1)(0);",
        ),
        (
            "noexcept",
            "template<class T> struct P { P() noexcept((LAMBDA)(0) == 0) {} };\nP<int> p;",
        ),
        ("member-initializer", "template<class T> struct P { int m = (LAMBDA)(0); };\nP<int> p;"),
        (
            "function-default",
            "template<class T> int f(T, int n = (LAMBDA)(0)) { return n; }\nint a = f(1);",
        ),
        (
            "static-member",
            "template<class T> struct P { static constexpr auto m = LAMBDA; };\nint a = P<int>::m(0);",
        ),
        ("variable", "template<class T> constexpr auto v = LAMBDA;\nint a = v<int>(0);"),
        (
            "friend",
            "template<class T> struct P { friend auto g(P) { return LAMBDA; } };\nint a = g(P<int>())(0);",
        ),
        ("generic-lambda", "int a = [](auto x) { using T = decltype(x); return LAMBDA; }(1)(0);"),
    ];
    let spliced = [
        ("alias", "template<class T> using A = decltype(LAMBDA);\nint a = A<int>()(0);"),
        (
            "default-argument",
            "template<class T, class F = decltype(LAMBDA)> struct D { F f; };\nint a = D<int>().f(0);",
        ),
    ];
    let source =
        |form: &str| format!("template<class T> struct S;\n{}\n", form.replace("LAMBDA", &lambda));
    for level in ["22", "19"] {
        for (name, form) in places {
            assert_eq!(
                clause_coverage(name, level, &source(form), FAILS_FIRST),
                (vec!["incomplete(key-account".to_owned(); 2], true),
                "{name}, level {level}"
            );
        }
        for (name, form) in spliced {
            assert_eq!(
                clause_coverage(name, level, &source(form), FAILS_FIRST),
                (vec!["incomplete(uncovered(spliced-pattern))".to_owned(); 2], true),
                "{name}, level {level}"
            );
        }
        // A key with no row for any name of the clause, and an init-capture
        // the clause names.
        for (name, clause, form) in [
            (
                "no-row",
                "requires(sizeof(U) > 0 || U::k > 0)",
                "template<class T> int f(T) { return []<class U>(U) CLAUSE { return 0; }(1); }\nint a = f(1);",
            ),
            (
                "init-capture",
                "requires requires { fn(s(a)...); }",
                "template<class F, class... B> auto f(F fn, B... s) {\n\
                 return [fn{fn}, ...s{s}](this auto &&, int a) CLAUSE { return 0; }; }\n\
                 struct A { template<class... V> int operator()(V...) const; };\nint a = f(A(), A())(1);",
            ),
        ] {
            let (points, open) =
                clause_coverage(name, level, &source(&form.replace("CLAUSE", clause)), clause);
            assert!(open && points.len() == 2, "{name}: {points:?}");
            assert!(points.iter().all(|p| p == "incomplete(key-account"), "{name}: {points:?}");
        }
    }
}

/// The conversion function to pointer of a generic lambda in a template has a
/// key of its own, which leaves the lambda's clause incomplete: the call
/// operator is not called.
#[test]
fn a_conversion_functions_open_key_leaves_the_lambdas_clause_incomplete() {
    let source = format!(
        "template<class T> struct S;\n\
         template<class T> int f(T) {{\n\
         int (*p)(int) = []<class U>(U) {FAILS_FIRST} {{ return 0; }}; return p(1); }}\n\
         int a = f(1);\n"
    );
    for level in ["22", "19"] {
        assert_eq!(
            clause_coverage("conversion", level, &source, FAILS_FIRST),
            (vec!["incomplete(key-account".to_owned(); 2], true)
        );
    }
}

/// So it does for a generic lambda that is not in a template, and so does the
/// guide of an abbreviated constructor for the constructor's clause.
#[test]
fn open_keys_of_a_conversion_and_a_guide_outside_a_template() {
    let conversion = "requires requires { typename U::type; u.m(); }";
    let guide = "requires (T::k > 0) && requires { typename T::type; }";
    let classes = "struct A { constexpr int m() const { return 1; } using type = int; static constexpr int k = 1; };\nstruct B {};\n";
    for (name, clause, points, open, source) in [
        (
            "namespace-conversion",
            conversion,
            2,
            true,
            format!(
                "auto l = []<class U>(U u) {conversion} {{ return u; }};\n\
                 template<class T> auto conv(int) -> decltype(static_cast<T (*)(T)>(l), 1) {{ return 1; }}\n\
                 template<class T> long conv(...) {{ return 2; }}\n\
                 auto a = conv<A>(0); auto b = conv<B>(0);\n"
            ),
        ),
        (
            "abbreviated-guide",
            guide,
            3,
            false,
            format!(
                "template<class T> struct G {{ G(T t, auto u) {guide} {{}} }};\n\
                 template<class T> concept CG = requires(T t) {{ G(t, 1); }};\n\
                 static_assert(CG<A> && !CG<B>);\n"
            ),
        ),
    ] {
        for level in ["22", "19"] {
            assert_eq!(
                clause_coverage(name, level, &format!("{classes}{source}"), clause),
                (vec!["incomplete(key-account".to_owned(); points], open),
                "{name}, level {level}"
            );
        }
    }
}

/// An explicit specialization of a member template writes the clause again
/// without a pair (spec/ast.md §18.19, WP-5691), so the member's group is open
/// before any key is asked. The key itself still names the primary, whose
/// clause was checked (WP-5685), which this program no longer shows, nor does
/// another form of such a specialization: the table of §18.19 opens them all.
#[test]
fn a_member_specialization_opens_the_primarys_clause() {
    let clause = FAILS_FIRST.replace("S<T>", "S<U>");
    let source = format!(
        "template<class T> struct S;\n\
         template<class T> struct M {{ template<class U> static int m(U) {clause}; }};\n\
         template<> template<class U> int M<int>::m(U) {clause} {{ return 0; }}\n\
         int a = M<int>::m(1);\n"
    );
    for level in ["22", "19"] {
        assert_eq!(
            clause_coverage("member-specialization", level, &source, &clause),
            (vec!["incomplete(open-group(no-region))".to_owned(); 2], true)
        );
    }
}

/// The same where the only key is closed: the check of `M<long>::m` says
/// nothing about the copy of the clause in `M<int>::m`, which an edit of the
/// name has to change too.
#[test]
fn a_member_specialization_nobody_calls_leaves_the_primarys_clause_incomplete() {
    let clause = "requires requires { typename U::type; }";
    let copy = format!("template<> template<class U> int M<int>::m(U) {clause} {{ return 0; }}\n");
    for (copy, state) in [(copy.as_str(), "incomplete(open-group(no-region))"), ("", "complete")] {
        let source = format!(
            "struct I {{ using type = int; }};\n\
             template<class T> struct M {{ template<class U> static int m(U) {clause} {{ return 1; }} }};\n\
             {copy}int a = M<long>::m(I{{}});\n"
        );
        for level in ["22", "19"] {
            assert_eq!(
                clause_coverage("member-specialization-closed", level, &source, clause),
                (vec![state.to_owned()], false),
                "level {level}, {source}"
            );
        }
    }
}

/// The key of an implicit guide answers for the clauses of the class
/// template and the constructor, whose text it is: open, it leaves their
/// names incomplete as a function template's does.
#[test]
fn an_open_key_of_a_repeated_clause_leaves_the_written_one_incomplete() {
    let last =
        "template<class T> constexpr bool q = requires(T t) { G(t, 1, 1); };\nbool r = q<Y>;\n";
    let head = "requires (T::v)";
    for (name, form) in [
        ("guide", "struct G {\nG(T, typename T::x, typename T::q) requires (T::w) {} G(...); };"),
        ("guide-function", "void G(T, typename T::x, typename T::q) requires (T::w);"),
    ] {
        let source = format!("{GUIDES}template<class T> {head} {form}\n{last}");
        for clause in [head, "requires (T::w)"] {
            let points = clause_coverage(name, "22", &source, clause).0;
            assert_eq!(points, ["incomplete(key-account"], "{name}: {clause}");
        }
    }
}

/// The key of the implicit `operator==` of a constrained `<=>` answers for the
/// clause as written, as that function's does ([class.compare.default]/4):
/// it has an account, and what it counts leaves the names incomplete (WP-6249).
#[test]
fn the_key_of_an_implicit_equality_answers_for_the_clause() {
    let ordering = "namespace std { struct strong_ordering { int v;\n\
         static const strong_ordering equal, less, greater;\n\
         friend constexpr bool operator==(strong_ordering, int) { return true; }\n\
         friend constexpr bool operator<(strong_ordering, int) { return false; } };\n\
         inline constexpr strong_ordering strong_ordering::equal{0}, strong_ordering::less{-1}, strong_ordering::greater{1}; }\n";
    for (clause, state) in [("(T::v)", "complete"), ("(true || T::v)", "incomplete(key-account")] {
        for (name, op) in [("implicit-equality", "=="), ("its-spaceship", "<=>")] {
            let source = format!(
                "{GUIDES}{ordering}template<class T> struct W {{ int v; std::strong_ordering operator<=>(const W&) const requires {clause} = default; }};\n\
                 auto b = W<Y>{{1}} {op} W<Y>{{1}};\n"
            );
            for level in ["22", "19"] {
                assert_eq!(
                    clause_coverage(name, level, &source, clause),
                    (vec![state.to_owned()], false),
                    "{name}, level {level}, {clause}"
                );
            }
        }
    }
}

/// The forms of open satisfaction keys that do not lead to the clause they
/// checked, whose names read complete all the same. Each names the package
/// that closes it, which has to turn its line here.
#[test]
fn open_keys_without_a_link_to_their_clause() {
    for (name, state, source) in [
        // WP-5686: the clause of a lambda that is not generic is no part of
        // its own, but of the body the lambda is in.
        (
            "lambda",
            "complete",
            "template<class T> int f(T t) { return [](T) requires (T::v) { return 0; }(t); }\nint a = f(Y());",
        ),
        // WP-5650: the guides of an alias template and of an inherited
        // constructor. Without a row in the clause the class's own key
        // counts the name. How to get from such a guide to the clause:
        // `alias_and_inherited_guides_name_their_constructor` (kiln_parse).
        (
            "alias-guide",
            "complete",
            "template<class T> requires (T::v) struct G { G(T) {} };\ntemplate<class V> using A = G<V>;\nA g{Y()};",
        ),
        (
            "alias-guide-without-rows",
            "incomplete(key-account",
            "template<class T> requires (true || T::v) struct G { G(T) {} };\ntemplate<class V> using A = G<V>;\nA g{Y()};",
        ),
        (
            "inherited-guide",
            "complete",
            "template<class T> struct B { B(T) requires (T::v) {} };\ntemplate<class V> struct H : B<V> { using B<V>::B; };\nH g{Y()};",
        ),
    ] {
        let clause = if source.contains("true ||") { "(true || T::v)" } else { "(T::v)" };
        for level in ["22", "19"] {
            assert_eq!(
                clause_coverage(name, level, &format!("{GUIDES}{source}\n"), clause),
                (vec![state.to_owned()], true),
                "{name}, level {level}"
            );
        }
    }
}

/// Runs kiln with selection coverage on `file`: the states of the names in
/// `Constraint` parts, and the notes of `-v`.
fn constraint_states(dir: &Path, args: &[&str], file: &str) -> (Vec<String>, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fclang-compat=22", "-v"])
        .args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg("-fkiln-dump-selection-coverage")
        .args(args)
        .arg(file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{file}, {args:?}\n{stderr}");
    let states = String::from_utf8(out.stdout).unwrap();
    let states = states
        .lines()
        .filter(|l| l.contains(" part=Constraint["))
        .map(|l| {
            let (_, state) = l.strip_prefix("coverage  ").unwrap().split_once("  ").unwrap();
            state.split_once(" part=").unwrap().0.split('#').next().unwrap().to_owned()
        })
        .collect();
    (states, stderr)
}

const OPEN_KEYS: &str = "template<class T> int f(T t) {\n\
    return []<class U>(U) requires (U::v || U::w) { return 0; }(t); }\n\
    template<class T> requires (T::v) struct G {\n\
    G(T, typename T::x, typename T::q) requires (T::w) {} G(...); };\n";
const OPEN_KEYS_USE: &str = "template<class T> constexpr bool q = requires(T t) { G(t, 1, 1); };\n\
                             int a = f(Y()) + q<Y>;\n";

/// Writes `m.cppm` with [`OPEN_KEYS`] and `import.cpp`, and builds the
/// module with its declaration image as `image.pcm`.
fn open_keys_module(dir: &Path) {
    let module = format!("export module m; export {{\n{GUIDES}{OPEN_KEYS}}}\n");
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{OPEN_KEYS_USE}")).unwrap();
    let on = ["-fkiln-written-ref-keys", "-fkiln-bmi-image", "--precompile"];
    build(dir, &[&on[..], &["m.cppm", "-o", "image.pcm"]].concat());
}

/// The states of the clauses of a closure and of an implicit guide are the
/// same where the template is written, over a PCH that has their keys, and
/// over both kinds of module.
#[test]
fn an_open_key_reaches_a_carried_clause() {
    let dir = scratch("constraint-coverage-carried");
    open_keys_module(&dir);
    let header = format!("{GUIDES}{OPEN_KEYS}{}", OPEN_KEYS_USE.replace("int a", "inline int b"));
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), "int a = b;\n").unwrap();
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    build(&dir, &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let expected = ["incomplete(key-account"; 4];
    assert_eq!(constraint_states(&dir, &["-include", "h.h"], "use.cpp").0, expected);
    let (states, notes) = constraint_states(&dir, &from_pch("on.pch"), "use.cpp");
    assert!(notes.contains("'on.pch': snapshot matches; restoring it"), "{notes}");
    assert_eq!(states, expected);
    let replayed = ["-fmodule-file=m=m.pcm"];
    assert_eq!(constraint_states(&dir, &replayed, "import.cpp").0, expected);
    let image = ["-fmodule-file=m=image.pcm", "-fkiln-bmi-image"];
    let (states, notes) = constraint_states(&dir, &image, "import.cpp");
    assert!(notes.contains("imported 'm' from its declaration image"), "{notes}");
    assert_eq!(states, expected);
}

/// An image of version 225, 231 or 264 can be from before WP-5645, when the
/// clause of a lambda was part of the function around it and read complete
/// while the lambda's key was open. It is not used: the module is replayed.
#[test]
fn an_image_without_the_lambdas_clause_is_replayed() {
    use kiln_pp::bmi;
    let dir = scratch("constraint-coverage-older-image");
    open_keys_module(&dir);
    for version in [225u32, 231, 264] {
        let mut module = bmi::read_file(&dir.join("image.pcm")).unwrap();
        let image = module.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&version.to_le_bytes());
        std::fs::write(dir.join("older.pcm"), bmi::write(&module)).unwrap();
        let older = ["-fmodule-file=m=older.pcm", "-fkiln-bmi-image"];
        let (states, notes) = constraint_states(&dir, &older, "import.cpp");
        let refused = format!("replayed 'm': its declaration image version is {version}");
        assert!(notes.contains(&refused), "{notes}");
        assert_eq!(states, ["incomplete(key-account"; 4], "version {version}");
    }
}

/// Every declaration of a redeclared abbreviated function template has a
/// part for each of its names, and the parts of two declarations pair
/// ([temp.over.link]); the verifier rejected a trailing requires-clause here.
#[test]
fn redeclared_abbreviated_templates_have_their_parts() {
    let cases = [
        (
            "member-type",
            "template<class T> struct M { void c(D<typename T::x> auto); };\n\
             template<class T> void M<T>::c(D<typename T::x> auto) {}",
            "5:51 6:46",
        ),
        (
            "member-both",
            "template<class T> struct M { void c(C auto) requires (T::v); };\n\
             template<class T> void M<T>::c(C auto) requires (T::v) {}",
            "5:58 6:53",
        ),
        (
            "member-trailing",
            "template<class T> struct M { void c(auto) requires (T::v); };\n\
             template<class T> void M<T>::c(auto) requires (T::v) {}",
            "5:56 6:51",
        ),
        (
            "function-trailing",
            "template<class T> int c(T, auto) requires (T::v);\n\
             template<class T> int c(T, auto) requires (T::v) { return 1; }",
            "5:47 6:47",
        ),
        (
            "then-head",
            "template<class T> int c(T, D<typename T::x> auto);\n\
             template<class T, D<typename T::x> A> int c(T, A) { return 1; }",
            "5:42 6:33",
        ),
        (
            "after-head",
            "template<class T, D<typename T::x> A> int c(T, A);\n\
             template<class T> int c(T, D<typename T::x> auto) { return 1; }",
            "5:33 6:42",
        ),
    ];
    for (name, source, sites) in cases {
        let (a, b) = sites.split_once(' ').unwrap();
        for level in ["22", "19"] {
            let source = format!("{CONCEPT}{CONCEPT2}{source}\n");
            let lines = coverage(name, "c++20", level, &source);
            assert_eq!(
                lines,
                [
                    format!("{a}  complete part=Constraint[0] twins={b} rows=0"),
                    format!("{b}  complete part=Constraint[0] twins={a} rows=0"),
                ],
                "{name}"
            );
        }
    }
}

/// The options that read `file` as the snapshot it is, not by parsing its
/// header again.
fn from_pch(file: &str) -> [&str; 3] {
    ["-fkiln-pch-snapshot=load", "-include-pch", file]
}

const CARRIED: &str = "template<class T> concept C = sizeof(T) > 0;\n\
    template<class T, class U> concept D = sizeof(T) == sizeof(U);\n\
    export struct Y { using x = int; static constexpr bool v = true; };\n\
    export int f(C auto) { return 1; }\n\
    export template<class T> int g(T, D<typename T::x> auto) requires (T::v) { return 1; }\n\
    export int h(D<char> auto) { return 1; }\n\
    export int h(...);\n\
    export inline constexpr auto l = [](C auto) { return 1; };\n";
const CARRIED_USE: &str = "int a = f(1) + g(Y(), 1) + h(1) + l(1);\n";

fn carried_keys(text: &str) -> Vec<String> {
    let found: Vec<String> =
        ["f", "g", "h", "operator()"].iter().flat_map(|n| keys(text, n)).collect();
    assert_eq!(found.len(), 4, "{text}");
    found
}

fn build(dir: &Path, args: &[&str]) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fclang-compat=22"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}\n{}", String::from_utf8_lossy(&out.stderr));
}

/// The region of an abbreviated function template is carried by a PCH and
/// by a module interface, replayed or as an image: its keys have the
/// accounts they have in one translation unit.
#[test]
fn accounts_are_carried_by_a_pch_and_a_module() {
    let dir = scratch("constraint-accounts-carried");
    let header = CARRIED.replace("export ", "");
    std::fs::write(dir.join("h.h"), &header).unwrap();
    std::fs::write(dir.join("use.cpp"), CARRIED_USE).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{CARRIED}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{CARRIED_USE}")).unwrap();
    let text = carried_keys(&dump(&dir, "c++20", "22", &["-include", "h.h"], "use.cpp"));
    let heads: Vec<&str> = text.iter().map(|k| k.split(';').next().unwrap()).collect();
    assert_eq!(
        heads,
        [
            "<int> rows=0 unaccounted=1 cert=0",
            "<Y, int> rows=2 unaccounted=1 cert=0",
            "<int> rows=0 unaccounted=1 unsatisfied cert=0",
            "<int> rows=0 unaccounted=1 cert=0",
        ]
    );
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    let (pch, notes) = noted(&dir, &from_pch("on.pch"), "use.cpp");
    assert!(notes.contains("'on.pch': snapshot matches; restoring it"), "{notes}");
    assert_eq!(carried_keys(&pch), text);
    build(&dir, &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    build(&dir, &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
    for (file, image) in [("m.pcm", None), ("image.pcm", Some("-fkiln-bmi-image"))] {
        let file = format!("-fmodule-file=m={file}");
        let extra: Vec<&str> = std::iter::once(file.as_str()).chain(image).collect();
        let (imported, notes) = noted(&dir, &extra, "import.cpp");
        let from_image = notes.contains("imported 'm' from its declaration image");
        assert_eq!(from_image, image.is_some(), "{file}: {notes}");
        assert_eq!(carried_keys(&imported), text, "{file}");
    }
}

/// What a type is made of is read from a PCH and from a module interface,
/// replayed or as an image, as in one translation unit: the bases, members
/// and values keep what is written for them. An imported enumerator counts
/// when no initializer is kept for it: there was none (`N`), or the interface
/// is read from its image (`W`).
#[test]
fn closed_types_are_read_from_a_pch_and_a_module() {
    const TYPES: &str = "template<class> struct Tr { using type = int; };\n\
        template<class T> struct Y {};\n\
        export struct D : Y<int> {};\n\
        export struct M { typename Tr<int>::type m; };\n\
        export enum G : typename Tr<int>::type { g };\n\
        export enum V { v = sizeof(typename Tr<int>::type) };\n\
        export struct B {}; export constexpr int n = 2;\n\
        export struct P : B { int a[n]; P *p; };\n\
        export enum F : short { f }; export enum W { w = n }; export enum N { z };\n\
        export template<class T> concept C = sizeof(T) > 0;\n";
    const USE: &str = "bool b = C<D> && C<M> && C<G> && C<V> && C<P> && C<F> && C<W> && C<N>;\n";
    let heads = |text: &str| -> Vec<String> {
        keys(text, "C").iter().map(|k| k.split(';').next().unwrap().to_owned()).collect()
    };
    let counted = |types: &[&str]| -> Vec<String> {
        types.iter().map(|t| format!("<{t}> rows=0 unaccounted=1 cert=0")).collect()
    };
    let dir = scratch("constraint-accounts-closed-carried");
    std::fs::write(dir.join("h.h"), TYPES.replace("export ", "")).unwrap();
    std::fs::write(dir.join("use.cpp"), USE).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{TYPES}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{USE}")).unwrap();
    let text = dump(&dir, "c++20", "22", &["-include", "h.h"], "use.cpp");
    assert_eq!(heads(&text), counted(&["D", "G", "M", "V"]));
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    let (pch, notes) = noted(&dir, &from_pch("on.pch"), "use.cpp");
    assert!(notes.contains("'on.pch': snapshot matches; restoring it"), "{notes}");
    assert_eq!(heads(&pch), counted(&["D", "G", "M", "V"]));
    build(&dir, &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    build(&dir, &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
    for (file, image) in [("m.pcm", None), ("image.pcm", Some("-fkiln-bmi-image"))] {
        let file = format!("-fmodule-file=m={file}");
        let extra: Vec<&str> = std::iter::once(file.as_str()).chain(image).collect();
        let (imported, notes) = noted(&dir, &extra, "import.cpp");
        let from_image = notes.contains("imported 'm' from its declaration image");
        assert_eq!(from_image, image.is_some(), "{file}: {notes}");
        let mut expected = vec!["D", "G", "M", "N", "V"];
        expected.extend(image.map(|_| "W"));
        assert_eq!(heads(&imported), counted(&expected), "{file}");
    }
}

/// A declaration without a region gives its keys no account rather than a
/// complete one: here a PCH built without the keys, as a file written
/// before its region was recorded.
#[test]
fn a_declaration_without_a_region_has_no_account() {
    let dir = scratch("constraint-accounts-no-region");
    std::fs::write(dir.join("h.h"), CARRIED.replace("export ", "")).unwrap();
    std::fs::write(dir.join("use.cpp"), CARRIED_USE).unwrap();
    build(&dir, &["-x", "c++-header", "h.h", "-o", "off.pch"]);
    let found = carried_keys(&dump(&dir, "c++20", "22", &from_pch("off.pch"), "use.cpp"));
    for key in found {
        assert!(key.contains(" unaccounted=? ") && key.contains(" cert=0"), "{key}");
    }
}

/// What a clause can read, `@` the class it reads: a concept without and with
/// a certified key, an alias, a variable template, a member of a class
/// template, a call, and the first one behind another name.
const READ: &str = "struct Y { static constexpr bool v = true, w = true; using t = int; };\n\
    template<class T> concept U = T::v || T::w;\ntemplate<class T> concept C = T::v;\n\
    template<class T, class S> concept P = U<S>;\n\
    template<class T> using A = typename T::t;\n\
    template<class T> constexpr bool V = T::v || T::w;\n\
    template<class T> struct R { static constexpr bool value = T::v || T::w; };\n\
    template<class T> constexpr bool N() { return T::v || T::w; }\n\
    template<bool B, class T = int> struct E { using type = T; };\n";
const CLAUSES: [&str; 12] = [
    "U<@>",
    "C<@>",
    "(sizeof(A<@>) > 0)",
    "(V<@>)",
    "(R<@>::value)",
    "(N<@>())",
    "P<int, @>",
    "requires { requires U<@>; }",
    "requires { typename A<@>; }",
    "(!U<@> || true)",
    "(sizeof(typename E<U<@>>::type) > 0)",
    "(@::v)",
];

/// For each clause of [`CLAUSES`] `cert` of an implicit guide's key, of the
/// key of a function template with the same clause, and of the class's or
/// constructor's own (`-`: no key).
fn verdicts(name: &str, level: &str, item: &str, scope: &str, uses: &str) -> Vec<String> {
    let outer = !scope.is_empty();
    let fill = |text: &str, i: usize, clause: &str| {
        text.replace("CLAUSE", &clause.replace('@', if outer { "O" } else { "Y" }))
            .replace('#', &i.to_string())
    };
    let every = |text: &str| -> String {
        CLAUSES.iter().enumerate().map(|(i, c)| fill(text, i, c)).collect()
    };
    let (open, close) = scope.split_once("...").unwrap_or_default();
    let source = format!("{READ}{open}{}{close}\n{}", every(item), every(uses));
    let dir = scratch(&format!("constraint-accounts-{name}-{level}"));
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let text = dump(&dir, "c++20", level, &[], "a.cpp");
    let cert = |of: &str| {
        let found = text.lines().find_map(|l| {
            let (name, rest) = l.strip_prefix("keys  key=sat:")?.split_once('@')?;
            let own = name.strip_prefix("M<Y>::").unwrap_or(name);
            let own = own.strip_prefix("K<int>::").unwrap_or(own);
            (own == of).then_some(rest)?.split_once(" cert=")
        });
        found.map_or("-", |(_, cert)| &cert[..1]).to_owned()
    };
    let own = if item.contains("CLAUSE struct") { "G#" } else { "G#<int>::G#" };
    let of = ["<deduction guide for G#>", "F#", own];
    (0..CLAUSES.len()).map(|i| of.map(|n| cert(&n.replace('#', &i.to_string()))).concat()).collect()
}

/// The key of an implicit guide that is deduced is there for every clause and
/// never certified, whatever the keys of a function template with the same clause
/// and of the constructor or class template say, which keep their verdicts.
#[test]
fn an_implicit_guide_has_a_key_that_is_not_certified() {
    let member = "template<class T> struct G# { G#(T) requires CLAUSE {} };\n\
                  template<class T> static void F#(T) requires CLAUSE {}\n";
    let plain = member.replace("static ", "");
    let class = "template<class T> requires CLAUSE struct G# { G#(T) {} };\n\
                 template<class T> requires CLAUSE void F#(T) {}\n";
    let head = "template<class T> struct G# { template<class S> requires CLAUSE G#(T, S) {} };\n\
                template<class T, class S> requires CLAUSE void F#(T, S) {}\n";
    let use_of =
        |q: &str, args: &str| format!("{q}G# g#{{{args}}}; void u#() {{ {q}F#({args}); }}\n");
    let one = "template<class O> struct M { ...};";
    let two = "template<class O> struct M { template<class I> struct K { ...}; };";
    let cases = [
        (
            "member",
            member,
            one,
            use_of("M<Y>::", "1"),
            "000 011 011 000 000 000 000 000 011 000 000 011",
        ),
        (
            "two-levels",
            member,
            two,
            use_of("M<Y>::K<int>::", "1"),
            "000 011 011 000 000 000 000 000 011 000 000 011",
        ),
        (
            "constructor",
            &plain,
            "",
            use_of("", "1"),
            "000 011 011 000 000 00- 000 000 010 000 000 0--",
        ),
        ("class", class, "", use_of("", "1"), "000 011 011 000 000 000 000 000 011 000 000 0--"),
        ("head", head, "", use_of("", "1, 2"), "000 011 011 000 000 000 000 000 010 000 000 0--"),
    ];
    for level in ["22", "19"] {
        for (name, item, scope, uses, expected) in &cases {
            let found = verdicts(&format!("guide-{name}"), level, item, scope, uses);
            assert!(found.iter().all(|v| v.starts_with('0')), "{name} {level}: {found:?}");
            assert_eq!(found.join(" "), *expected, "{name}, level {level}");
        }
    }
}

const GUIDED: &str = "export template<class T> concept V = T::v;\n\
    export struct Y { static constexpr bool v = true; static constexpr bool w = true; };\n\
    export struct Z { static constexpr bool v = true; static constexpr bool w = false; };\n\
    export template<V T> requires (T::w) struct A { T t; };\n\
    export template<class T> requires (T::v) struct G {\n\
    G(T) requires (T::w) {} template<V U> G(T, U) {} G(...) requires (T::v && !T::w) {} };\n\
    export template<class T> int in(T t) { G g{t}; return 1; }\n";

const GUIDED_USE: &str = "int use() { G a{Y()}; G b{Y(), Y()}; G c(a); A d{Y()}; return in(Y()); }\n\
    template<class T> constexpr bool q = requires(T t) { G(t); };\nbool r = q<Z>;\n";

/// Checks that the implicit guides of `declared`, in use in `uses`, have the
/// keys `heads` in one translation unit, and the same ones when the class
/// templates come from a PCH, a replayed module and a declaration image that
/// were built with the keys. A PCH or an image built without has nothing of
/// what the clauses read: there no key has an account.
fn carried_guides(name: &str, declared: &str, uses: &str, heads: &[&str]) {
    let dir = scratch(&format!("constraint-accounts-{name}"));
    std::fs::write(dir.join("h.h"), declared.replace("export ", "")).unwrap();
    std::fs::write(dir.join("use.cpp"), uses).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{declared}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{uses}")).unwrap();
    let guides = |extra: &[&str], file: &str| {
        keys(&dump(&dir, "c++20", "22", extra, file), "deduction guide")
    };
    let text = guides(&["-include", "h.h"], "use.cpp");
    let found: Vec<&str> = text.iter().map(|k| k.split(';').next().unwrap()).collect();
    assert_eq!(found, heads, "{name}");
    let same = |found: Vec<String>, file: &str| assert_eq!(found, text, "{name}: {file}");
    let open = |found: Vec<String>, file: &str| {
        assert_eq!(found.len(), text.len(), "{name}: {file}");
        for key in found {
            let no_account = key.contains(" unaccounted=? ") && key.contains(" cert=0");
            assert!(no_account, "{name}: {file}: {key}");
        }
    };
    let from_snapshot = |file: &str| {
        let (text, notes) = noted(&dir, &from_pch(file), "use.cpp");
        let restored = format!("'{file}': snapshot matches; restoring it");
        assert!(notes.contains(&restored), "{name}: {notes}");
        keys(&text, "deduction guide")
    };
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    same(from_snapshot("on.pch"), "on.pch");
    build(&dir, &["-x", "c++-header", "h.h", "-o", "off.pch"]);
    open(from_snapshot("off.pch"), "off.pch");
    let image = "-fkiln-bmi-image";
    for (file, with, imaged) in [
        ("on.pcm", &[on][..], false),
        ("off.pcm", &[], false),
        ("on-image.pcm", &[on, image], true),
        ("off-image.pcm", &[image], true),
    ] {
        build(&dir, &[with, &["--precompile", "m.cppm", "-o", file]].concat());
        let module = format!("-fmodule-file=m={file}");
        let mut extra = vec![module.as_str()];
        extra.extend(imaged.then_some(image));
        let notes = constraint_states(&dir, &extra, "import.cpp").1;
        // Without the note the module was parsed again, here with the keys.
        let taken = notes.contains("imported 'm' from its declaration image");
        assert_eq!(taken, imaged, "{name}: {file}\n{notes}");
        let found = guides(&extra, "import.cpp");
        if file == "off-image.pcm" { open(found, file) } else { same(found, file) }
    }
}

/// An implicit guide formed in a PCH, or in a translation unit that takes
/// its class template from a PCH or a module, has the account it has in one
/// translation unit; with a class template that has no region it has none.
#[test]
fn guides_account_over_a_pch_and_a_module() {
    carried_guides(
        "guides-carried",
        GUIDED,
        GUIDED_USE,
        &[
            "<G<Y>> rows=1 unaccounted=2 unsatisfied cert=0",
            "<Y, Y> rows=1 unaccounted=1 cert=0",
            "<Y> rows=1 unaccounted=1 cert=0",
            "<Y> rows=1 unaccounted=1 cert=0",
            "<Y> rows=2 unaccounted=1 cert=0",
            "<Z> rows=2 unaccounted=1 unsatisfied cert=0",
        ],
    );
}

/// The guide of a carried class template has a key where its clause names
/// nothing that is looked up in substitution, in each form. `A` is an
/// aggregate, `h` takes the copy deduction candidate, `E` has no constructor
/// and no member.
#[test]
fn a_guide_of_a_carried_class_has_a_key_in_each_form() {
    let declared = "export struct Y { static constexpr bool v = true, w = true; };\n\
        export template<class T> constexpr bool V = T::v || T::w;\n\
        export template<class T> struct B { B(T) requires (V<Y>) {} };\n\
        export template<class T> struct C { template<class S> requires (V<Y>) C(T, S) {} };\n\
        export template<class T> requires (V<Y>) struct D { D(T) {} };\n\
        export template<class T> requires (V<Y>) struct A { T t; };\n\
        export template<class T = char> requires (V<Y>) struct E {};\n";
    let missed = |args: &str| format!("<{args}> rows=0 unaccounted=1 cert=0");
    let uses = |of: &str| format!("{of}\n");
    for (name, of, args) in [
        ("bit-constructor", "B e{1};", &["int"][..]),
        ("bit-constructor-template", "C f{1L, 1};", &["long, int"]),
        ("bit-class", "D g{1};", &["int"]),
        ("bit-aggregate", "A i{1};", &["int"]),
        ("bit-no-constructor", "E j{};", &["char"]),
    ] {
        let heads: Vec<String> = args.iter().map(|a| missed(a)).collect();
        let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
        carried_guides(name, declared, &uses(of), &heads);
    }
    carried_guides(
        "bit-copy",
        declared,
        "D g{1}; D h(g);\n",
        &[&missed("D<int>")[..], &missed("int"), &missed("int")],
    );
}

/// The clause of a constructor of a member class template is checked with the
/// arguments of the enclosing classes: `n` tells which constructor's guide
/// was selected. A name that those arguments took has no row and is counted
/// beside the guide's own miss, over a PCH and a module as in one unit.
#[test]
fn a_member_templates_guide_reads_the_enclosing_arguments() {
    let head = "export struct Y { static constexpr bool v = true; };\n\
        export struct X { static constexpr bool v = false; };\n\
        export template<class T, class U> concept Q = U::v;\n";
    let class = |constructor: &str| {
        format!(
            "template<class T = char[7]> struct G {{ {constructor} {{}}\n\
             template<class S> G(S, long) {{}} static constexpr int n = sizeof(T); }};"
        )
    };
    let one = |c: &str| format!("{head}export template<class O> struct M {{ {} }};\n", class(c));
    let two = |c: &str| {
        format!(
            "{head}export template<class O> struct M {{ template<class N> struct K {{ {} }}; }};\n",
            class(c)
        )
    };
    let plain = one("G(T, int) requires (O::v)");
    for (name, declared, of, n, expected) in [
        ("outer-true", &plain, "M<Y>::G g{X(), 1}", 1, "<X> rows=0 unaccounted=2 cert=0"),
        (
            "outer-false",
            &plain,
            "M<X>::G g{Y(), 1}",
            7,
            "<Y> rows=0 unaccounted=2 unsatisfied cert=0",
        ),
        (
            "outer-template",
            &one("template<Q<O> S> G(T, S) requires (O::v)"),
            "M<Y>::G g{X(), X()}",
            1,
            "<X, X> rows=0 unaccounted=2 cert=0",
        ),
        (
            "outer-two-levels",
            &two("G(T, int) requires (O::v && !N::v)"),
            "M<Y>::K<X>::G g{X(), 1}",
            1,
            "<X> rows=0 unaccounted=4 cert=0",
        ),
    ] {
        let uses = format!("{of};\nstatic_assert(decltype(g)::n == {n});\n");
        carried_guides(name, declared, &uses, &[expected]);
    }
}

/// The head of a class template at namespace scope.
const OPEN_CLASS: &str = "template<class T> struct G {";

/// A program in two versions with two answers.
struct Unshown {
    name: &'static str,
    /// The types, with `@` for the edit.
    types: &'static str,
    /// The text in front of a constructor and behind it.
    around: [&'static str; 2],
    clause: &'static str,
    arg: &'static str,
    /// The clause holds with the first one.
    edits: [&'static str; 2],
}

const UNSHOWN: [Unshown; 7] = [
    // The type-constraint of a requirement whose expression names no
    // parameter is not checked for the guide (WP-6022), only when the
    // constructor is called.
    Unshown {
        name: "return-type",
        types: "struct X { static constexpr bool v = @; };\ntemplate<class T, class S> concept P = S::v;",
        around: [OPEN_CLASS, "};"],
        clause: "requires { { 0 } -> P<T>; }",
        arg: "X",
        edits: ["true", "false"],
    },
    Unshown {
        name: "noexcept",
        types: "struct X { static constexpr bool v = @; };\ntemplate<class T, class S> concept P = S::v;",
        around: [OPEN_CLASS, "};"],
        clause: "requires { { 1 } noexcept -> P<T>; }",
        arg: "X",
        edits: ["true", "false"],
    },
    // A name in a requirement behind the one that fails.
    Unshown {
        name: "requires-parameter",
        types: "struct X { static constexpr bool v = true; @ };",
        around: [OPEN_CLASS, "};"],
        clause: "requires(T y) { y.f(); requires T::v; }",
        arg: "X",
        edits: ["int f() const;", ""],
    },
    // The enclosing class template's argument.
    Unshown {
        name: "enclosing",
        types: "struct Y { constexpr explicit operator bool() const { return @; } };\nstruct X {};",
        around: [
            "template<class O> struct M { template<class T> struct G {",
            "}; };\ntemplate<class T> using A = M<Y>;",
        ],
        clause: "(bool(O()))",
        arg: "X",
        edits: ["true", "false"],
    },
    // What an argument written outside templates is made of.
    Unshown {
        name: "underlying-type",
        types: "template<class> struct R { using type = @; };\nenum X : typename R<int>::type {};",
        around: [OPEN_CLASS, "};"],
        clause: "(sizeof(T) == 4)",
        arg: "X",
        edits: ["int", "char"],
    },
    Unshown {
        name: "base",
        types: "struct B {}; struct N {};\ntemplate<class> struct R : @ {};\nstruct X : R<int> {};",
        around: [OPEN_CLASS, "};"],
        clause: "(__is_base_of(B, T))",
        arg: "X",
        edits: ["B", "N"],
    },
    Unshown {
        name: "member",
        types: "template<class> struct R { @ i; };\nstruct X { R<int> r; };",
        around: [OPEN_CLASS, "};"],
        clause: "(sizeof(T) == 4)",
        arg: "X",
        edits: ["int", "char"],
    },
];

/// Programs in two versions that differ where the guide's key shows nothing:
/// each version has another answer. The guide's key is there, counts a miss
/// and is not certified, nor is the concept that asked for the deduction.
#[test]
fn a_guides_key_does_not_vouch_for_what_it_does_not_show() {
    for Unshown { name, types, around: [before, after], clause, arg, edits } in UNSHOWN {
        let class = if name == "enclosing" { "M<Y>::G" } else { "G" };
        // The clause on the constructor, and on the class template.
        for on_class in [false, true] {
            // WP-5676: the class template's own clause is checked without
            // the enclosing arguments.
            if on_class && name == "enclosing" {
                continue;
            }
            for (edit, answer) in edits.into_iter().zip(["", "!"]) {
                let text = if on_class {
                    let class = before.replace("struct G", &format!("requires {clause} struct G"));
                    format!("{class} G(T, int) {{}} {after}")
                } else {
                    format!("{before} G(T, int) requires {clause} {{}} {after}")
                };
                let source = format!(
                    "{}\n{text}\n\
                     template<class T> concept KG = requires(T t) {{ {class}(t, 1); }};\n\
                     static_assert({answer}KG<{arg}>);\n",
                    types.replace('@', edit)
                );
                let dir = scratch("constraint-accounts-guide-shows");
                std::fs::write(dir.join("a.cpp"), source).unwrap();
                for level in ["22", "19"] {
                    let what = format!("{name}, on the class {on_class}, `{edit}`, level {level}");
                    let text = dump(&dir, "c++20", level, &[], "a.cpp");
                    let guide = keys(&text, "deduction guide");
                    assert_eq!(guide.len(), 1, "{what}\n{text}");
                    let counted = !guide[0].contains(" unaccounted=0 ");
                    assert!(counted && guide[0].contains(" cert=0;"), "{what}: {guide:?}");
                    let reader = keys(&text, "KG");
                    assert!(
                        reader.len() == 1 && reader[0].contains(" cert=0;"),
                        "{what}: {reader:?}"
                    );
                }
            }
        }
    }
}

/// Two guides that kiln checks otherwise than their constructors: a
/// type-constraint that names a parameter behind an expression that names
/// none is not checked (WP-6022), and a constructor template's nested
/// requirement is checked with the class's argument (WP-5676). Both keys
/// say `satisfied` where the constructor's says `unsatisfied`; they do not
/// vouch for it, nor does the concept that read the deduced type.
#[test]
fn a_guide_checked_otherwise_than_its_constructor_is_not_certified() {
    let rest = "G(...) {} static constexpr int n = sizeof(T); };\n\
        template<class T, class S> G(T, S, long) -> G<char[7]>;\n\
        template<class T, class S> concept K = requires(T t, S s) {\n\
        requires decltype(G(t, s, 1))::n == 7; };\nconstexpr bool k = K<F, N>;\n";
    let types = "struct F { static constexpr bool v = true; int f() const; };\n\
        struct N { static constexpr bool v = false; };\n\
        template<class T, class S> concept P = S::v;\n";
    for (name, constructor, args) in [
        (
            "return-type",
            "template<class T> struct G { template<class S> G(T, S, int) \
             requires requires { { 0 } -> P<S>; } {}\n",
            "<F, N>",
        ),
        (
            "class-argument",
            "template<class T> struct G { template<class S> \
             requires (requires(S y) { y.f(); requires S::v; }) G(T, S, int) {}\n",
            "<F, N>",
        ),
    ] {
        let dir = scratch(&format!("constraint-accounts-guide-otherwise-{name}"));
        std::fs::write(dir.join("a.cpp"), format!("{types}{constructor}{rest}")).unwrap();
        for level in ["22", "19"] {
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let guide = keys(&text, "deduction guide");
            assert_eq!(guide.len(), 1, "{name}, level {level}\n{text}");
            assert!(guide[0].starts_with(args), "{name}, level {level}: {guide:?}");
            assert!(!guide[0].contains(" unaccounted=0 "), "{name}, level {level}: {guide:?}");
            assert!(guide[0].contains(" cert=0;"), "{name}, level {level}: {guide:?}");
            let reader = keys(&text, "K");
            assert!(reader.len() == 1 && reader[0].contains(" cert=0;"), "{name}: {reader:?}");
            // The constructor's own key has the right outcome.
            let own = text.lines().find(|l| l.contains("key=sat:G<F>::G@") && l.contains(" rows="));
            assert!(own.is_some_and(|l| l.contains(" unsatisfied ")), "{name}: {own:?}\n{text}");
        }
    }
}

/// The side of a `||` that is not evaluated has no row and is counted, in a
/// guide's key as in the constructor's own key and a function template's:
/// the output names it. The guide's key counts its own miss as well.
#[test]
fn a_guides_key_counts_the_side_that_is_not_evaluated() {
    let source = "struct Y { static constexpr bool k = true; };\n\
        struct N { static constexpr bool k = false; };\n\
        template<class T> struct S { template<class U> S(T, U) requires (T::k || U::k) {} };\n\
        template<class T, class U> void Fn(T, U) requires (T::k || U::k) {}\n\
        S a{Y(), Y()}; S b{N(), Y()};\nvoid g() { Fn(Y(), Y()); Fn(N(), Y()); }\n";
    let dir = scratch("constraint-accounts-guide-side");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let skipped = "rows=1 unaccounted=1 cert=0";
    let both = "rows=2 unaccounted=0 cert=1";
    for level in ["22", "19"] {
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        for (of, args, expected) in [
            ("deduction guide", "<Y, Y>", "rows=1 unaccounted=2 cert=0"),
            ("S<Y>::S", "<Y>", skipped),
            ("Fn", "<Y, Y>", skipped),
            ("deduction guide", "<N, Y>", "rows=2 unaccounted=1 cert=0"),
            ("S<N>::S", "<Y>", both),
            ("Fn", "<N, Y>", both),
        ] {
            let head = format!("{args} {expected};");
            let found = keys(&text, of);
            let key = found.iter().find(|k| k.starts_with(&head));
            let key = key.unwrap_or_else(|| panic!("{of}, level {level}: no `{head}`\n{text}"));
            let named = key.matches("unaccounted-silent=expr 'k'").count();
            assert_eq!(
                named,
                usize::from(expected.starts_with("rows=1")),
                "{of}, level {level}: {key}"
            );
        }
    }
}

/// The guide of a member class template that is itself constrained checks
/// that clause without the enclosing arguments (WP-5676, which has to turn
/// this). Its key counts a miss like any other guide's and the clause is not
/// complete. Where such a check ends in an error, valid programs that they
/// are, no key is committed: the concept that asked names the check it has no
/// record of.
#[test]
fn a_constrained_member_class_templates_guide_is_not_certified() {
    let source = "struct Y { static constexpr bool v = true; };\n\
        struct X { static constexpr bool v = false; };\n\
        template<class O> struct M { template<class T> requires (O::v) struct G {\n\
        G(T, int) {} G(...) {} static constexpr int n = sizeof(T); };\n\
        template<class T> G(T, long) -> G<char[7]>; };\n\
        M<Y>::G g{X(), 1};\n";
    let failing = "struct A {};\ntemplate<class O> struct M {\n\
        template<class T> requires (__is_class(T)) struct G { G(T, int) {} }; };\n\
        template<class T> concept KG = requires(T t) { M<A>::G(t, 1); };\n\
        constexpr bool kg = KG<A>;\n";
    let dir = scratch("constraint-accounts-member-class");
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    std::fs::write(dir.join("b.cpp"), failing).unwrap();
    for level in ["22", "19"] {
        let found = keys(&dump(&dir, "c++20", level, &[], "a.cpp"), "deduction guide");
        assert!(!found.is_empty());
        for key in found {
            assert!(!key.contains(" unaccounted=0 ") && key.contains(" cert=0"), "{level}: {key}");
        }
        assert_eq!(
            clause_coverage("member-class", level, source, "requires (O::v)").0,
            ["incomplete(key-account"],
            "level {level}"
        );
        let text = dump(&dir, "c++20", level, &[], "b.cpp");
        let reader = keys(&text, "KG");
        assert!(reader.len() == 1 && reader[0].contains(" unaccounted=1 "), "{level}: {reader:?}");
        let named = "unaccounted-delegation=sat:M<A>::<deduction guide for G>@";
        assert!(text.contains(named), "level {level}\n{text}");
    }
}
