//! Accounts of `Satisfaction` keys by the form that writes the constraint
//! (spec/ast.md §18.14, WP-5645; [dcl.fct]/22, [temp.constr.decl]): each form
//! beside a control that writes the same constraint in a template-head.
#![forbid(unsafe_code)]

mod record;
mod scratch;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use record::Record;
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
        // These name something, and the key has an edge to `D` (WP-5834).
        ("__is_empty(T) && requires(T t) { hit(t); }", 1, 0),
        ("!__is_empty(T) && __is_empty(T) && requires(T t) { hit(t); t.x; }", 2, 0),
        ("!__is_empty(T) || sizeof(T) == 1", 1, 1),
        // Nothing is asked of `int` that no token names.
        ("sizeof(T) == 1 && requires(T t) { hit(t); }", 1, 0),
    ];
    for (clause, places, misses) in forms {
        let arg = if clause.contains("__is_empty") { "D" } else { "int" };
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
/// function, and a cast to a reference to the operand's own type binds it. The
/// same forms count for a class, and so does a cast between pointers, which
/// can look at the bases of what they point to.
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
        ("requires(T &&t) { static_cast<T &&>(t); }", "X<int>", "", false),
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
                let mut lines = vec![
                    format!("key=sat:{alias}<{arg}> rows=0 unaccounted=1{outcome} cert=0\n"),
                    format!("key=sat:{reader}<{arg}> rows=0 unaccounted=0{outcome} cert=0\n"),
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
/// answer. The key keeps an edge to the class (WP-5834; until then the check
/// counted), also beside the name of the class template and in a written head,
/// whether the constraint forms the specialization (itself, through an alias,
/// as a base, a member type or an array) or has it as an argument. The
/// definition of a class written outside templates needs no such record.
#[test]
fn a_trait_that_completes_a_specialization_leads_to_it() {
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
    // The clause, the argument, whether it reads a class that
    // `Tr` has a say in, and whether it flips.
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
fn a_trait_that_converts_to_a_base_leads_to_the_class() {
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
        ("Any<T> && __is_convertible(T, T)", "D<X> &", true, false),
        ("Any<T> && __is_convertible(T, void *)", "D<X> *", false, false),
    ];
    trait_cases("converts", types, &cases, None);
}

/// The row of `type` names the member, not the class behind it: the trait
/// completes `D<X>`, whose base another definition of `Tr` changes.
#[test]
fn a_trait_that_completes_a_member_type_leads_to_the_class() {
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
        // `P` is not made from a template.
        ("__is_base_of(B, typename T::type)", "HoldsP", false, false),
        // The form of the type completes nothing.
        ("__is_class(typename T::type)", "HoldsD", false, false),
        ("__is_class(typename T::type)", "HoldsP", false, false),
    ];
    trait_cases("member", types, &cases, None);
}

/// A trait behind the name of a variable template or of a class template
/// completes the same class. The check itself reads nothing, but its key leads
/// to the class and to the `Tr` that flips the answer (WP-5834).
#[test]
fn a_trait_reached_through_a_name_is_recorded() {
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
/// definitions of `Tr`: every key is certified; it has an edge to a class
/// where it reads one that `Tr` has a say in; and it leads to `Tr`, on both
/// sides, where the other definition flips the answer. `partial` names a key of the types that does so too.
fn trait_cases(name: &str, types: &str, cases: &[(&str, &str, bool, bool)], partial: Option<&str>) {
    let dir = scratch(&format!("constraint-accounts-{name}"));
    let flips = [("-DHOLDS", false), ("-DFLIP", true)];
    for &(clause, arg, reads, answer_flips) in cases {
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
                assert!(verdict.contains(" unaccounted=0 "), "{clause}: {found:?}");
                assert!(verdict.ends_with(" cert=1"), "{clause}: {found:?}");
                let of = |l: &&str| l.starts_with("keys  key=sat:C@");
                let mut lines = text.lines().filter(of);
                let read = lines.any(|l| l.contains(" reads-class="));
                assert!(read || !reads, "{clause} of {arg} at {level}, {define}\n{text}");
                let record = Record::new(&text);
                let leads = |start: &str| {
                    let reached = record.reached(|key| key.starts_with(start));
                    reached.iter().any(|r| r.starts_with("Tr<X>@"))
                };
                assert!(!answer_flips || leads("sat:C@"), "{clause} of {arg}\n{text}");
                let Some(partial) = partial else { continue };
                let (kind, args) = partial.split_once('<').unwrap();
                assert!(leads(&format!("{kind}@")), "{partial} at level {level}\n{text}");
                let failed = if flip { " failed" } else { "" };
                let head = format!("key={kind}<{args} rows=0 unaccounted=0{failed} cert=1\n");
                let text = unplaced(&text);
                assert!(text.contains(&head), "{partial} at level {level}\n{text}");
            }
        }
    }
}

/// Each clause names nothing, or only a class or the member that `typename
/// T::type` finds, and what it selects depends on a definition that its key
/// does not name: another one flips the answer. The key of a clause that names
/// nothing counts a lookup on both sides (WP-5645). The others lead to the
/// class whose definition differs (WP-5834). Before, each of these keys and
/// every alias that asks for it was certified on both sides without a word.
#[test]
fn a_selection_that_another_definition_flips_is_not_certified() {
    let cases = [
        ("noexcept(T())", "Plain", 0, None),
        ("noexcept(T())", "Ctor<int>", 0, None),
        ("requires { { T() } noexcept; }", "Plain", 0, None),
        ("requires { { T() } noexcept; }", "Ctor<int>", 0, None),
        ("__is_layout_compatible(T, Two<int>)", "Two<char>", 0, Some("Two<char>@")),
        ("requires { T{{1, 2}, 3}; }", "Init<int>", 0, None),
        ("requires { false ? T() : C(); }", "int", 0, None),
        ("requires (T a) { false ? a : C(); }", "int", 0, None),
        ("__is_base_of(M, typename T::type)", "Member", 1, Some("Base<int>@")),
    ];
    for (clause, arg, rows, class) in cases {
        flips(clause, arg, |alias, concept, unsatisfied, text, dump| {
            let (count, cert) = if class.is_some() { (0, 1) } else { (1, 0) };
            assert_eq!(alias, format!("rows=0 unaccounted=0 cert={cert}"), "{clause}: {text}");
            let head = format!("rows={rows} unaccounted={count}{unsatisfied} cert={cert}");
            assert_eq!(concept, Some(&head[..]), "{clause}: {text}");
            assert!(text.contains("key=alias:F delegation=sat:K\n"), "{clause}: {text}");
            let reached = Record::new(dump).reached(|key| key.starts_with("alias:F@"));
            let leads = |class| reached.iter().any(|r| r.starts_with(class));
            assert!(class.is_none_or(leads), "{clause}: {dump}");
        });
    }
}

/// A class written outside templates counts where a base of it is made from a
/// template: a specialization of that template flips the answer. Before
/// WP-5645 the alias was certified on both sides. `constraint_closed_types.rs`
/// has the other types that are not closed.
#[test]
fn a_base_made_from_a_template_is_counted() {
    flips("__is_base_of(M, T)", "Derived", |alias, concept, unsatisfied, text, _| {
        assert_eq!(alias, "rows=0 unaccounted=0 cert=0", "{text}");
        let counted = format!("rows=0 unaccounted=1{unsatisfied} cert=0");
        assert_eq!(concept, Some(&counted[..]), "{text}");
    });
}

/// Asks the concept `K = clause` of `arg` through the alias `F`, with two sets
/// of definitions between which the answer flips (a static assertion checks
/// it), at both levels. `check` is given the head lines of the two keys, the
/// outcome that the concept's shows, the keys of the dump without places and
/// arguments, and the dump.
fn flips(clause: &str, arg: &str, check: impl Fn(&str, Option<&str>, &str, &str, &str)) {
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
            check(head("alias:F").expect(&lines), head("sat:K"), unsatisfied, &lines, &text);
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
    // The key names something: it has an edge to the class (WP-5834).
    let edge = certified;
    let cases = [
        (
            "m",
            "template<class T> struct S {\n\
             int m() requires (Any<T> && !__is_empty(X<T>)) { return 1; } };\n\
             int a = S<int>().m();\n",
            edge,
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
            edge,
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
            let text = dump(&dir, "c++20", level, &[], "a.cpp");
            let found = keys(&text, of);
            let heads = found.iter().map(|k| k.split(';').next().unwrap());
            let heads: Vec<_> = heads.filter(|h| h.ends_with(expected)).collect();
            let read = text.lines().any(|l| l.starts_with("keys") && l.contains(" reads-class=X<"));
            assert!(read || expected != edge, "{source}at level {level}: {text}");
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
/// up: another `Tr` gives `Y` another base and flips the answer. The key has an
/// edge to the class, which leads to `Tr` (WP-5834). A clause that names
/// nothing counts.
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
            let expected = [
                format!("<B, Y<char>> rows=0 unaccounted=0{outcome} cert=1"),
                format!("<Y<int>> rows=0 unaccounted=1{outcome} cert=0"),
                "<Y<long>> rows=0 unaccounted=0 cert=1".to_owned(),
                // The first operand is not completed.
                "<Y<short>, B> rows=0 unaccounted=0 cert=1".to_owned(),
            ];
            assert_eq!(heads, expected, "level {level}, {define}");
            for (concept, tr) in [("sat:C2@", "Tr<char>@"), ("sat:C3@", "Tr<long>@")] {
                let reached = Record::new(&text).reached(|key| key.starts_with(concept));
                assert!(reached.iter().any(|r| r.starts_with(tr)), "{concept} {define}\n{text}");
            }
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
