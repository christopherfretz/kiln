//! Accounts of `Satisfaction` keys by the form that writes the constraint
//! (spec/ast.md §18.14, WP-5645; [dcl.fct]/22, [temp.constr.decl]): each form
//! beside a control that writes the same constraint in a template-head.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

const CONCEPT: &str = "template<class T> concept C = sizeof(T) > 0;\n";
const CONCEPT2: &str = "template<class T, class U> concept D = sizeof(T) == sizeof(U);\n\
    struct Y { using x = int; static constexpr bool v = true; static constexpr bool w = true; };\n\
    struct Z {};\n";
const ADL: &str = "namespace n { struct A {}; int hit(A); }\n";

fn dump(dir: &Path, std: &str, level: &str, extra: &[&str], file: &str) -> String {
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
    String::from_utf8(out.stdout).unwrap()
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

/// Checks that `form` and `control` give the keys `expected` for the
/// templates named like `of`, in every mode.
fn same_keys(name: &str, of: &str, before: &[&str], form: &str, control: &str, expected: &[&str]) {
    let before = before.concat();
    has_keys(&format!("{name}-control"), of, &format!("{before}{control}"), expected);
    has_keys(name, of, &format!("{before}{form}"), expected);
}

/// An invented parameter's type-constraint ([dcl.fct]/22) is accounted as the
/// same constraint of a written parameter.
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
/// ([temp.constr.decl]/3.3) is accounted as a written template's.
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
/// accounted as a class's member template.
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

/// A lambda written in a template ([expr.prim.lambda.closure]/3-4) is checked
/// with its pattern's constraints and accounted as a class's member function.
#[test]
fn lambdas_in_templates_account_as_members() {
    same_keys(
        "lambda-not-generic",
        "operator()",
        &[CONCEPT, CONCEPT2],
        "template<class T> int w(T t) { return [](T) requires (T::v) { return 7; }(t); }
int a = w(Y());
",
        "template<class T> struct L { int operator()(T) const requires (T::v) { return 7; } };
template<class T> int w(T t) { return L<T>()(t); }
int a = w(Y());
",
        &[
            "<Y> rows=1 unaccounted=0 cert=1; made=expr 'v' -> Y::v; place=spec:operator; root[0]=Y::v",
        ],
    );
    same_keys(
        "lambda-capture",
        "operator()",
        &[CONCEPT, CONCEPT2],
        "template<class T> int w(T t) { return [t](T) requires (T::v) && D<int, typename T::x> { return 7; }(t); }
int a = w(Y());
",
        "template<class T> struct L { int operator()(T) const requires (T::v) && D<int, typename T::x> { return 7; } };
template<class T> int w(T t) { return L<T>()(t); }
int a = w(Y());
",
        &[
            "<Y> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=type 'x' -> Y::x; place=spec:operator; root[0]=Y::v; root[1]=D<int, typename Y::x>",
        ],
    );
    same_keys(
        "lambda-generic-in-template",
        "operator()",
        &[CONCEPT, CONCEPT2],
        "template<class T> int w(T t) { return [](T, D<typename T::x> auto) requires (T::v) { return 7; }(t, 1); }
int a = w(Y());
",
        "template<class T> struct L { template<D<typename T::x> U> int operator()(T, U) const requires (T::v) { return 7; } };
template<class T> int w(T t) { return L<T>()(t, 1); }
int a = w(Y());
",
        &[
            "<int> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=type 'x' -> Y::x; place=spec:operator; root[0]=D<int, typename Y::x>; root[1]=Y::v",
        ],
    );
    same_keys(
        "lambda-unsatisfied",
        "operator()",
        &[CONCEPT, CONCEPT2],
        "template<class T> constexpr bool w(T t) { auto l = [](T) requires (T::v) && D<T, int> && C<T> { return 7; }; return requires { l(t); }; }
static_assert(!w(Y()));
",
        "template<class T> struct L { int operator()(T) const requires (T::v) && D<T, int> && C<T> { return 7; } };
template<class T> constexpr bool w(T t) { L<T> l; return requires { l(t); }; }
static_assert(!w(Y()));
",
        &[
            "<Y> rows=1 unaccounted=0 unsatisfied cert=1; made=expr 'v' -> Y::v; place=spec-entry:operator; root[0]=Y::v; root[1]=D<Y, int>; root[2]=-",
        ],
    );
}

/// Each expansion of an expansion statement ([stmt.expand]) has a lambda of
/// its own, so its keys have the answer of that expansion. (g++ 16 rejects
/// the use of `x` in the clause; clang 22 has no expansion statements.)
#[test]
fn lambdas_in_an_expansion_statement_account_for_each_expansion() {
    let forms = [
        (
            "template",
            "template<class T> int f(T)",
            "[](auto y) requires (decltype(y)::v && decltype(x)::v)",
        ),
        ("function", "int f(Y)", "[](auto y) requires (decltype(y)::v && decltype(x)::v)"),
        ("not-generic", "template<class T> int f(T)", "[](Y) requires (T::v && decltype(x)::v)"),
    ];
    for (name, function, lambda) in forms {
        let source = format!(
            "struct Y {{ static constexpr bool v = true; }}; struct N {{ static constexpr bool v = false; }};\n\
             {function} {{\ntemplate for (constexpr auto x : {{Y(), N()}}) {{ auto l =\n\
             {lambda} {{ return 1; }};\n\
             (void)requires {{ l(Y()); }}; (void)requires(int (*p)(Y)) {{ p = l; }}; }}\n\
             return 0; }}\nint a = f(Y());\n"
        );
        let args = if name == "not-generic" { "" } else { "Y" };
        for level in ["22", "19"] {
            let dir = scratch(&format!("constraint-accounts-expansion-{name}-{level}"));
            std::fs::write(dir.join("t.cpp"), &source).unwrap();
            let text = dump(&dir, "c++26", level, &["-fkiln-dump-selection-coverage"], "t.cpp");
            for of in ["operator()", if args.is_empty() { "operator int" } else { "operator auto" }]
            {
                let found = keys(&text, of);
                let [holds, fails] = &found[..] else { panic!("{name}, {of}: {found:?}\n{text}") };
                let holds_v = format!(
                    "<{args}> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=expr 'v' -> Y::v; "
                );
                let fails_v = format!(
                    "<{args}> rows=2 unaccounted=0 unsatisfied cert=1; made=expr 'v' -> N::v; made=expr 'v' -> Y::v; "
                );
                assert!(holds.starts_with(&holds_v), "{name}, {of}, level {level}: {holds}");
                assert!(fails.starts_with(&fails_v), "{name}, {of}, level {level}: {fails}");
            }
            let points = text.lines().filter_map(|l| l.strip_prefix("coverage  4:"));
            let states: Vec<&str> = points.map(|l| l.split_whitespace().nth(1).unwrap()).collect();
            assert_eq!(states, ["complete"; 2], "{name}, level {level}");
        }
    }
}

/// The conversion function of a lambda has its call operator's associated
/// constraints ([expr.prim.lambda.closure]/9), and its key their names.
#[test]
fn conversion_functions_of_lambdas_account_the_call_operators_constraints() {
    let written = format!("{CONCEPT}{CONCEPT2}");
    let value = "<Y> rows=1 unaccounted=0 cert=1; made=expr 'v' -> Y::v; ";
    has_keys(
        "conversion-not-generic",
        "operator int",
        &format!(
            "{written}template<class T> int w(T t) {{ int (*p)(T) = [](T) requires (T::v) {{ return 7; }}; return p(t); }}\n\
             int a = w(Y());\n"
        ),
        &[&format!("{value}place=tokenless:conversion-function; root[0]=Y::v")],
    );
    let type_name = "<Y, int> rows=1 unaccounted=0 cert=1; made=type 'x' -> Y::x; ";
    has_keys(
        "conversion-generic",
        "operator auto",
        &format!(
            "{written}int (*p)(Y, int) = [](auto y, D<typename decltype(y)::x> auto) {{ return 7; }};\n"
        ),
        &[&format!(
            "{type_name}place=tokenless:conversion-function; root[0]=D<int, typename decltype(y)::x>"
        )],
    );
}

/// The `Satisfaction` keys of the closures in the instantiations for `S` of
/// `place`, a template with `LAMBDA` where a lambda-expression is called and
/// then `|` and a use of it for `TYPE`: once alone, and once after uses for
/// other types. A key is `<name><args> rows=...`.
fn closure_place_keys(name: &str, level: &str, place: &str) -> [Vec<String>; 2] {
    let (template, usage) = place.split_once('|').unwrap();
    let template = template
        .replace("LAMBDA", "[](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)");
    let using =
        |ty: &str, n: &str| usage.replace("TYPE", ty).replace("NAME", &format!("u{n}")) + "\n";
    let once = using("S", "1");
    let after = using("Y", "2") + &using("Y", "3") + &using("Z", "4") + &once;
    let dir = scratch(&format!("constraint-accounts-{name}-{level}"));
    [once, after].map(|uses| {
        let source =
            format!("{CONCEPT}struct S {{}}; struct Y {{}}; struct Z {{}};\n{template}\n{uses}");
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        let text = dump(&dir, "c++20", level, &[], "a.cpp");
        let mut keys: Vec<String> = text
            .lines()
            .filter_map(|l| l.strip_prefix("keys")?.trim_start().strip_prefix("key=sat:"))
            .filter(|l| l.contains("(lambda #") && l.contains(" rows="))
            .map(unplaced)
            .filter(|l| l.contains("<S> rows=") || l.contains("<int> rows="))
            .collect();
        keys.sort();
        assert!(!keys.is_empty(), "{name}, level {level}: no key\n{text}");
        keys
    })
}

/// A closure in a template itself, not in a specialization, has no account.
///
/// Its key must not read a number: the ordinal in the key's name counts
/// the substitutions into the template before it. `(lambda #2)` of `al<S>` is
/// `(lambda #5)` when `al<Y>` was used before, so the account of one program
/// could be taken for another closure's in the next. When the names are
/// fixed (WP-5677), both checks fail together and the exclusion can go.
#[test]
fn a_closure_whose_ordinal_counts_substitutions_has_no_account() {
    let places = [
        ("alias", "template<class T> using al = decltype(LAMBDA);|al<TYPE> NAME;"),
        (
            "alias-parameter",
            "template<class T> using al = decltype(LAMBDA);\n\
             template<class T> constexpr int f(al<T> *) { return 1; }|int NAME = f<TYPE>(nullptr);",
        ),
        (
            "default-type",
            "template<class T, class V = decltype(LAMBDA)> int d(int) { return 1; }|int NAME = d<TYPE>(0);",
        ),
        (
            "default-type-class",
            "template<class T, class V = decltype(LAMBDA)> struct d {};|d<TYPE> NAME;",
        ),
        (
            "default-value",
            "template<class T, int V = LAMBDA> int d(int) { return 1; }|int NAME = d<TYPE>(0);",
        ),
        ("default-value-class", "template<class T, int V = LAMBDA> struct d {};|d<TYPE> NAME;"),
        ("concept", "template<class T> concept E = (LAMBDA == 1);|bool NAME = E<TYPE>;"),
        ("class-clause", "template<class T> requires (LAMBDA == 1) struct d {};|d<TYPE> NAME;"),
        ("alias-clause", "template<class T> requires (LAMBDA == 1) using d = T;|d<TYPE> NAME;"),
        (
            "function-clause",
            "template<class T> int d(T *) requires (LAMBDA == 1) { return 1; }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "guide-clause",
            "template<class T> struct M { M(T *) {} };\n\
             template<class T> requires (LAMBDA == 1) M(T *) -> M<T>;|M NAME((TYPE *)nullptr);",
        ),
        (
            "partial-clause",
            "template<class T> struct M {};\n\
             template<class T> requires (LAMBDA == 1) struct M<T> { int z; };|M<TYPE> NAME;",
        ),
        (
            "variable-type",
            "template<class T> constexpr decltype(LAMBDA) d = 1;|int NAME = d<TYPE>;",
        ),
    ];
    for (name, place) in places {
        for level in ["22", "19"] {
            let [once, after] = closure_place_keys(&format!("ordinal-{name}"), level, place);
            for key in once.iter().chain(&after) {
                assert!(key.contains(" unaccounted=? cert=0"), "{name}, level {level}: {key}");
            }
            assert_ne!(once, after, "{name}, level {level}: the ordinal is stable now");
        }
    }
}

/// A closure that a function specialization or a class member claims after
/// its key is closed has one name too, but the key keeps no account
/// (spec/ast.md §18.14.11 says what one takes).
#[test]
fn a_closure_claimed_after_its_key_has_no_account() {
    let places = [
        (
            "return-type",
            "template<class T> decltype(LAMBDA) d(T *) { return 1; }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "parameter-type",
            "template<class T> int d(T *, decltype(LAMBDA) = 1) { return 1; }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "member-alias",
            "template<class T> struct d { using A = decltype(LAMBDA); };|d<TYPE>::A NAME;",
        ),
        (
            "enumerator",
            "template<class T> struct d { enum { A = LAMBDA }; };|int NAME = d<TYPE>::A;",
        ),
        (
            "guide-target",
            "template<class T, int N> struct M { M(T *) {} };\n\
             template<class T> M(T *) -> M<T, LAMBDA>;|M NAME((TYPE *)nullptr);",
        ),
        (
            "conversion-type",
            "template<class T> struct d { operator decltype(LAMBDA)() { return 1; } };|int NAME = d<TYPE>();",
        ),
    ];
    for (name, place) in places {
        for level in ["22", "19"] {
            let [once, after] = closure_place_keys(&format!("claimed-{name}"), level, place);
            assert_eq!(once, after, "{name}, level {level}");
            for key in &once {
                assert!(key.contains(" unaccounted=? cert=0"), "{name}, level {level}: {key}");
            }
        }
    }
}

/// A closure in a specialization has one name whatever was substituted
/// before, and its key an account.
#[test]
fn a_closure_of_a_specialization_is_accounted() {
    let places = [
        ("body", "template<class T> int d(T *) { return LAMBDA; }|int NAME = d((TYPE *)nullptr);"),
        (
            "body-alias",
            "template<class T> int d(T *) { using A = decltype(LAMBDA); return A(); }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "nested",
            "template<class T> int d(T *) { return [](auto) { return LAMBDA; }(1); }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "init-capture",
            "template<class T> int d(T *) { return [v = LAMBDA] { return v; }(); }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "function-default",
            "template<class T> int d(T *, int v = LAMBDA) { return v; }|int NAME = d((TYPE *)nullptr);",
        ),
        (
            "noexcept",
            "template<class T> int d(T *) noexcept(LAMBDA == 1) { return 1; }|bool NAME = noexcept(d((TYPE *)nullptr));",
        ),
        (
            "member-body",
            "template<class T> struct M { int d() { return LAMBDA; } };|int NAME = M<TYPE>().d();",
        ),
        ("member-initializer", "template<class T> struct M { int v = LAMBDA; };|M<TYPE> NAME;"),
        (
            "base",
            "template<int> struct B {}; template<class T> struct M : B<LAMBDA> {};|M<TYPE> NAME;",
        ),
        ("variable", "template<class T> constexpr int d = LAMBDA;|int NAME = d<TYPE>;"),
    ];
    for (name, place) in places {
        for level in ["22", "19"] {
            let [once, after] = closure_place_keys(&format!("closure-{name}"), level, place);
            assert_eq!(once, after, "{name}, level {level}");
            for key in &once {
                assert!(key.contains(" unaccounted=0 cert=1"), "{name}, level {level}: {key}");
            }
        }
    }
}

const GUIDES: &str = "template<class T, class U> concept D = sizeof(T) == sizeof(U);\n\
    struct Y { using x = int; static constexpr bool v = true; static constexpr bool w = true; };\n\
    struct Z { using x = char; static constexpr bool v = true; static constexpr bool w = false; };\n";

/// Checks that the implicit deduction guides formed for `form` have the keys
/// `expected`, the ones of the guide written in `control`.
fn guide_keys(name: &str, form: &str, control: &str, expected: &[&str]) {
    same_keys(name, "deduction guide", &[GUIDES], form, control, expected);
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
/// constructor with a clause reads as a function template with one.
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
    for (name, of, place, source) in
        [("guide", "deduction guide", "template", form), ("function", "G", "expr", control)]
    {
        let dir = scratch(&format!("constraint-accounts-signature-{name}"));
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        assert_eq!(
            keys(&dump(&dir, "c++20", "22", &[], "a.cpp"), of),
            [format!(
                "<Y> rows=2 unaccounted=2 foreign=2 unsatisfied cert=0; made=type 'x' -> Y::x; \
                 place=spec-entry:{place}; root[0]=failed; root[1]=-; \
                 unaccounted-silent=expr 'v'; unaccounted-silent=expr 'w'"
            )],
            "{name}"
        );
        let text = dump(&dir, "c++20", "19", &[], "a.cpp");
        assert_eq!(keys(&text, of), [""; 0], "{name}");
    }
}

/// A constraint without a lookup in substitution records no key, and a name
/// in a parameter type of the constructor keeps its row, which says what the
/// guide selects: twins that differ in the class of `g`, or in its overload,
/// have rows with different targets.
#[test]
fn a_guide_without_a_key_keeps_the_rows_of_its_signature() {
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
                .filter(|l| l.contains(" 'g' -> "))
                .filter(|l| l.contains(" spec=O<int>::<deduction guide for I>@"))
                .filter_map(|l| l.split(" -> ").nth(1)?.split(' ').next())
                .collect();
            assert_eq!(rows, [target], "{name}, level {level}\n{text}");
            assert_eq!(keys(&text, "deduction guide"), [""; 0], "{name}, level {level}");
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
            "<Y, int> rows=1 unaccounted=1 cert=0; made=expr 'w' -> Y::w; place=written:template; \
             root[0]=D<int, typename Y::x>; root[1]=Y::w; unaccounted-silent=type 'x'",
            "<Y> rows=1 unaccounted=1 cert=0; made=expr 'w' -> Y::w; place=written:template; \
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
            same_clause(
                &format!("lookup-{i}-{}{}", &args[1..2], functions.len().min(1)),
                &["namespace n { struct A {};\n", functions, "}\n"],
                clause,
                arg,
                &[&expected],
            );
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

/// A constraint into which substitution performs no lookup records no key,
/// be it dependent, satisfied or not. Its non-dependent names are looked up
/// where they are written, and have their rows there.
#[test]
fn a_constraint_without_a_lookup_in_substitution_has_no_key() {
    let before = "constexpr int N = 4;\nconstexpr int F(int) { return 1; }\n\
        namespace n { struct A {}; constexpr bool operator==(A, A) { return true; }\n\
        inline constexpr A a{}; }\n";
    let cases = [
        ("requires (sizeof(x) == 4)", &[][..]),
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
                ["5:42  complete part=Constraint[0] rows=2"]
            );
            // `T::q` fails the signature. Level 22 substitutes it for the
            // key of the constraints, which leaves both of their names
            // silent; level 19 commits a failed deduction key instead.
            let open = if level == "22" { "incomplete(key-account#0)" } else { "complete" };
            assert_eq!(
                of(
                    "open",
                    "template<class T> int f(T, D<typename T::x> auto, typename T::q = 0) requires (T::v) { return 1; }\n\
                     int f(...);\nint a = f(Y(), 1);"
                ),
                [
                    format!("5:42  {open} part=Constraint[0] rows=0"),
                    "5:63  complete part=ParamType[2] rows=1".to_owned(),
                    format!("5:83  {open} part=Constraint[0] rows=0"),
                ]
            );
        }
    }
}

/// The key of a lambda's clause counts an enumerator of a local class that a
/// qualifier reaches (`H::HE`), which has no row, so the names of the clause
/// are incomplete, as in a member template. WP-5744 gives that name its row:
/// the points below, two of them in the conformance corpus, are then complete.
#[test]
fn a_local_classes_enumerator_leaves_a_lambdas_clause_incomplete() {
    const CORPUS: &str =
        include_str!("../../../tests/conformance/expr.prim.lambda/requires-enclosing-local.cpp");
    let clause = "requires (E > 0 && H::HE > 0)";
    let lambda = format!(
        "template<int N> void f() {{ enum {{ E = N }}; struct H {{ enum {{ HE = N }}; }};\n\
         auto l = []<class T>(T) {clause} {{}};\nl(1); }}\ntemplate void f<3>();\n"
    );
    let line = 1 + CORPUS.lines().position(|l| l.contains("auto l_enum = ")).unwrap();
    assert!(CORPUS.lines().nth(line - 1).unwrap().contains(clause));
    for level in ["22", "19"] {
        for (name, source, line) in [("lambda", lambda.as_str(), 2), ("corpus", CORPUS, line)] {
            let found: Vec<String> = coverage(name, "c++26", level, source)
                .into_iter()
                .filter_map(|l| l.strip_prefix(&format!("{line}:")).map(str::to_owned))
                .collect();
            assert_eq!(found.len(), 2, "{name}: {found:?}");
            for point in found {
                let (_, state) = point.split_once("  ").unwrap();
                assert!(state.starts_with("incomplete(key-account#"), "{name}: {point}");
                assert!(state.ends_with(" part=Constraint[0] rows=2"), "{name}: {point}");
            }
        }
        let dir = scratch("constraint-coverage-lambda-keys");
        std::fs::write(dir.join("t.cpp"), &lambda).unwrap();
        assert_eq!(
            keys(&dump(&dir, "c++26", level, &[], "t.cpp"), "operator()"),
            [
                "<int> rows=2 unaccounted=1 cert=0; made= builtin-conversion -> (builtin) in=f()::(lambda)::operator(); made= builtin-conversion -> (builtin) in=f()::(lambda)::operator(); made=operator '>' -> (builtin); made=operator '>' -> (builtin); place=spec:operator; root[0]=E > 0; root[1]=H::HE > 0; unaccounted-silent=expr 'HE'"
            ]
        );
    }
}

/// The points of `source` on line `line`, without the number of the key that
/// leaves one incomplete.
fn points(name: &str, level: &str, source: &str, line: usize) -> Vec<String> {
    let found = coverage(name, "c++20", level, source);
    let of_line = found.iter().filter_map(|l| l.strip_prefix(&format!("{line}:")));
    of_line
        .map(|l| {
            let (column, state) = l.split_once("  ").unwrap();
            let state = state.split(" part=").next().unwrap();
            let state = state.split('#').next().unwrap();
            format!("{column} {state}")
        })
        .collect()
}

/// A declaration that no one wrote has the constraints of a written one, and
/// its key can be the only one that checks them. When that key leaves a name
/// open, the written clause is not complete.
#[test]
fn an_open_key_of_a_derived_declaration_leaves_the_written_clause_incomplete() {
    let guide = "struct A { static constexpr int k = 1; using type = int; }; struct B {};\n\
         template<class T> struct G { template<class U> G(T t, U u)\n\
         requires (T::k > 0) && requires { typename T::type; } {} };\n\
         template<class T> concept CG = requires(T t) { G(t, 1); };\n\
         static_assert(CG<A>);\n";
    let equality = format!(
        "{ORDERING}struct A {{ constexpr int m() const {{ return 1; }} using type = int; }}; struct B {{}};\n\
         template<class T> struct W {{ int v; T t() const; std::strong_ordering operator<=>(const W &w) const\n\
         requires requires {{ typename T::type; w.t().m(); }} = default; }};\n\
         template<class T> auto mk(int) -> decltype(W<T>{{1}} == W<T>{{1}}, 1) {{ return 1; }}\n\
         template<class T> long mk(...) {{ return 2; }}\n"
    );
    let conversion = "struct A { static constexpr bool v = true; using type = int; }; struct B {};\n\
         auto l = [](auto x)\n\
         requires (decltype(x)::v) && requires { typename decltype(x)::type; } { return 1; };\n\
         template<class T> concept P = requires(int (*p)(T)) { p = l; };\n\
         static_assert(P<A>);\n";
    // (name, program, a use whose check fails, its key, the clause's line)
    let cases = [
        ("guide", guide.to_owned(), "static_assert(!CG<B>);\n", "deduction guide", "<B, int> ", 3),
        ("equality", equality, "auto b = mk<B>(0);\n", "operator==", "<B> ", 8),
        (
            "conversion",
            conversion.to_owned(),
            "static_assert(!P<B>);\n",
            "operator auto",
            "<B> ",
            3,
        ),
    ];
    for (name, program, fails, of, args, line) in cases {
        for level in ["22", "19"] {
            let states = |source: &str| -> Vec<String> {
                let found = points(name, level, source, line);
                assert!(!found.is_empty(), "{name}, level {level}");
                found.iter().map(|p| p.split_once(' ').unwrap().1.to_owned()).collect()
            };
            assert!(states(&program).iter().all(|s| s == "complete"), "{name}, level {level}");
            let source = format!("{program}{fails}");
            assert!(
                states(&source).iter().all(|s| s == "incomplete(key-account"),
                "{name}, level {level}"
            );
            let dir = scratch(&format!("constraint-coverage-{name}-keys"));
            std::fs::write(dir.join("t.cpp"), &source).unwrap();
            let found = keys(&dump(&dir, "c++20", level, &[], "t.cpp"), of);
            assert!(!found.iter().any(|k| k.contains(" unaccounted=? ")), "{name}: {found:?}");
            let key = found.iter().find(|k| k.starts_with(args)).unwrap();
            assert!(key.contains(" unsatisfied cert=0"), "{name}, level {level}: {key}");
        }
    }
}

/// The names of a lambda's clause are complete only with an account of the
/// lambda's own key: not where that key has none, and not where the clause
/// is never checked and the key around it counts its name.
#[test]
fn a_lambda_without_an_account_leaves_its_clause_incomplete() {
    const LAMBDA: &str = "[](T *p)\nrequires (T::v)\n{ return 1; }((T *)nullptr)";
    let open = [
        (
            "return-type",
            "template<class T> decltype(LAMBDA) d(T *) { return 1; }\nint a = d((S *)nullptr);",
        ),
        (
            "parameter-type",
            "template<class T> int d(T *, decltype(LAMBDA) = 1) { return 1; }\nint a = d((S *)nullptr);",
        ),
        ("member-alias", "template<class T> struct d { using A = decltype(LAMBDA); };\nd<S>::A a;"),
        ("enumerator", "template<class T> struct d { enum { A = LAMBDA }; };\nint a = d<S>::A;"),
        ("concept", "template<class T> concept E = (LAMBDA == 1);\nbool a = E<S>;"),
        ("class-clause", "template<class T> requires (LAMBDA == 1) struct d {};\nd<S> a;"),
        (
            "function-clause",
            "template<class T> int d(T *) requires (LAMBDA == 1) { return 1; }\nint a = d((S *)nullptr);",
        ),
    ];
    let accounted = [
        ("body", "template<class T> int d(T *) { return LAMBDA; }\nint a = d((S *)nullptr);"),
        ("variable", "template<class T> constexpr int d = LAMBDA;\nint a = d<S>;"),
    ];
    let cases = open.map(|c| (c, "incomplete(key-account")).into_iter();
    for ((name, place), state) in cases.chain(accounted.map(|c| (c, "complete"))) {
        let source = format!(
            "struct S {{ static constexpr bool v = true; }};\n{}\n",
            place.replace("LAMBDA", LAMBDA)
        );
        for level in ["22", "19"] {
            let found = points(&format!("lambda-{name}"), level, &source, 3);
            assert_eq!(found, [format!("14 {state}")], "{name}, level {level}");
        }
    }
}

/// The region an implicit guide repeats is of no text of its own: each part
/// of the class template and its constructor keeps one line, with the rows
/// of the guide's check under it.
#[test]
fn coverage_has_no_part_of_an_implicit_guide() {
    for level in ["22", "19"] {
        let rows = if level == "22" { 7 } else { 6 };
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
                "4:32  complete part=Constraint[0] rows=3".to_owned(),
                format!("4:63  complete part=ParamType[1] rows={rows}"),
                "4:79  complete part=Constraint[0] rows=4".to_owned(),
            ]
        );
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
            "<int> rows=0 unaccounted=0 cert=1",
            "<Y, int> rows=2 unaccounted=0 cert=1",
            "<int> rows=0 unaccounted=0 unsatisfied cert=1",
            "<int> rows=0 unaccounted=0 cert=1",
        ]
    );
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    assert_eq!(carried_keys(&dump(&dir, "c++20", "22", &from_pch("on.pch"), "use.cpp")), text);
    build(&dir, &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    build(&dir, &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
    for (file, image) in [("m.pcm", None), ("image.pcm", Some("-fkiln-bmi-image"))] {
        let file = format!("-fmodule-file=m={file}");
        let extra: Vec<&str> = std::iter::once(file.as_str()).chain(image).collect();
        assert_eq!(carried_keys(&dump(&dir, "c++20", "22", &extra, "import.cpp")), text, "{file}");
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

const GUIDED: &str = "export template<class T> concept V = T::v;\n\
    export struct Y { static constexpr bool v = true; static constexpr bool w = true; };\n\
    export struct Z { static constexpr bool v = true; static constexpr bool w = false; };\n\
    export template<V T> requires (T::w) struct A { T t; };\n\
    export template<class T> requires (T::v) struct G {\n\
    G(T) requires (T::w) {} template<V U> G(T, U) {} G(...) requires (T::v && !T::w) {} };\n\
    export template<class T> int in(T t) { G g{t}; return 1; }\n\
    inline int here = in(Y());\n";

const GUIDED_USE: &str = "int use() { G a{Y()}; G b{Y(), Y()}; G c(a); A d{Y()}; return in(Y()); }\n\
    template<class T> constexpr bool q = requires(T t) { G(t); };\nbool r = q<Z>;\n";

/// Checks that the keys `of` finds in `usage` are the same with the text of
/// `exported`, over its PCH and over both kinds of module, and that a PCH
/// built without keys gives them no account, or no key for the `made_there`
/// that are made while it is built. Returns the keys' first parts.
fn over_a_pch_and_a_module(
    name: &str,
    exported: &str,
    usage: &str,
    made_there: usize,
    of: impl Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let dir = scratch(&format!("constraint-accounts-{name}-carried"));
    std::fs::write(dir.join("h.h"), exported.replace("export ", "")).unwrap();
    std::fs::write(dir.join("use.cpp"), usage).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{exported}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{usage}")).unwrap();
    let found = |extra: &[&str], file: &str| of(&dump(&dir, "c++20", "22", extra, file));
    let text = found(&["-include", "h.h"], "use.cpp");
    let on = "-fkiln-written-ref-keys";
    build(&dir, &[on, "-x", "c++-header", "h.h", "-o", "on.pch"]);
    assert_eq!(found(&from_pch("on.pch"), "use.cpp"), text);
    build(&dir, &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    build(&dir, &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
    for (file, image) in [("m.pcm", None), ("image.pcm", Some("-fkiln-bmi-image"))] {
        let file = format!("-fmodule-file=m={file}");
        let extra: Vec<&str> = std::iter::once(file.as_str()).chain(image).collect();
        assert_eq!(found(&extra, "import.cpp"), text, "{file}");
    }
    build(&dir, &["-x", "c++-header", "h.h", "-o", "off.pch"]);
    let off = found(&from_pch("off.pch"), "use.cpp");
    assert_eq!(off.len() + made_there, text.len());
    for key in off {
        assert!(key.contains(" unaccounted=? ") && key.contains(" cert=0"), "{key}");
    }
    text.iter().map(|k| k.split(';').next().unwrap().to_owned()).collect()
}

/// An implicit guide formed in a PCH, or in a translation unit that takes
/// its class template from a PCH or a module, has the account it has in one
/// translation unit; with a class template that has no region it has none.
#[test]
fn guides_account_over_a_pch_and_a_module() {
    let heads = over_a_pch_and_a_module("guides", GUIDED, GUIDED_USE, 0, |text| {
        keys(text, "deduction guide")
    });
    assert_eq!(
        heads,
        [
            "<G<Y>> rows=1 unaccounted=1 unsatisfied cert=0",
            "<Y, Y> rows=1 unaccounted=0 cert=1",
            "<Y> rows=1 unaccounted=0 cert=1",
            "<Y> rows=1 unaccounted=0 cert=1",
            "<Y> rows=2 unaccounted=0 cert=1",
            "<Z> rows=2 unaccounted=0 unsatisfied cert=1",
        ]
    );
}

const CLOSURES: &str = "export struct Y { static constexpr bool v = true; };
export struct V { static constexpr bool v = true; };
export template<class T> int f(T t) { return [](T) requires (T::v) { return 7; }(t); }
export template<class T> int g(T t) { return [](auto x) requires (decltype(x)::v) && (T::v) { return 7; }(t); }
export template<class T> int h(T t) { int (*p)(T) = [](T) requires (T::v) { return 7; }; return p(t); }
export template<class T> struct W { int v; std::strong_ordering operator<=>(const W&) const requires (T::v) = default; };
inline int here = f(V()) + g(V()) + h(V()) + (W<V>{1} == W<V>{1});
";

/// The same for the keys of lambdas, their conversion functions and the
/// implicit `operator==`, those of `V` made for the header or the interface
/// itself. Only the comparison there is checked before its end.
#[test]
fn lambdas_and_equality_account_over_a_pch_and_a_module() {
    let usage = "int a = f(Y()) + g(Y()) + h(Y()) + (W<Y>{1} == W<Y>{1});\n";
    let heads = over_a_pch_and_a_module(
        "closures",
        &format!("export {ORDERING}{CLOSURES}"),
        usage,
        1,
        |text| {
            ["operator()", "operator int", "operator=="]
                .iter()
                .flat_map(|name| keys(text, name))
                .collect()
        },
    );
    let of = |ty: &str, rows: u32| format!("<{ty}> rows={rows} unaccounted=0 cert=1");
    let expected = [
        [of("V", 1), of("V", 2), of("Y", 1), of("Y", 2)].to_vec(), // the call operators
        [of("V", 1), of("V", 1), of("Y", 1), of("Y", 1)].to_vec(),
        [of("V", 1), of("Y", 1)].to_vec(),
    ];
    assert_eq!(heads, expected.concat());
}

const ORDERING: &str = "namespace std { struct strong_ordering { int v;\n\
    static const strong_ordering equal, less, greater;\n\
    friend constexpr bool operator==(strong_ordering, int) { return true; }\n\
    friend constexpr bool operator<(strong_ordering, int) { return false; } };\n\
    inline constexpr strong_ordering strong_ordering::equal{0}, strong_ordering::less{-1}, strong_ordering::greater{1}; }\n";

/// Checks that the `operator==` implicitly declared for a defaulted
/// `operator<=>` ([class.compare.default]/5) has the key of the same
/// `operator==` written: `class` has `OP` where the function's type and name
/// belong.
fn same_equality(name: &str, class: &str, expected: &str) {
    let program = |op: &str| {
        format!(
            "{ORDERING}{CONCEPT2}struct N {{ static constexpr bool w = false; }};\n{}",
            class.replace("OP", op)
        )
    };
    let form = program("std::strong_ordering operator<=>");
    same_keys(name, "operator==", &[], &form, &program("bool operator=="), &[expected]);
}

/// The implicit `operator==` is declared with the trailing requires-clause of
/// the `operator<=>`, so its key accounts the names of that clause.
#[test]
fn implicit_equality_accounts_the_clause_of_the_three_way_comparison() {
    let value = "rows=1 unaccounted=0 cert=1; made=expr 'v' -> Y::v; ";
    let spec = format!("<Y> {value}place=written:operator; root[0]=Y::v");
    same_equality(
        "equality-member",
        "template<class T> struct W { int v; OP(const W&) const requires (T::v) = default; };\n\
         bool e = W<Y>{1} == W<Y>{1};\n",
        &spec,
    );
    // The rewritten candidates of `!=` and of the reversed operands
    // ([over.match.oper]/3.4) are the same function.
    for (name, usage) in [
        ("equality-not", "bool e = W<Y>{1} != W<Y>{1};"),
        (
            "equality-reversed",
            "struct I { operator W<Y>() const { return {1}; } }; bool e = I() == W<Y>{1};",
        ),
    ] {
        same_equality(
            name,
            &format!(
                "template<class T> struct W {{ int v; OP(const W&) const requires (T::v) = default; }};\n{usage}\n"
            ),
            &spec,
        );
    }
    same_equality(
        "equality-friend",
        "template<class T> struct W { int v; friend OP(const W&, const W&) requires (T::v) = default; };\n\
         bool e = W<Y>{1} == W<Y>{1};\n",
        &spec,
    );
    same_equality(
        "equality-local-class",
        "template<class T> int f(T) { struct W { int v; OP(const W&) const requires (T::v) = default; };\n\
         return W{1} == W{1}; }\nint a = f(Y());\n",
        &spec.replace("written:", "spec:"),
    );
    same_equality(
        "equality-member-template",
        "template<class T> struct M { template<class U> struct W { int v;\n\
         OP(const W&) const requires (T::v && U::w) = default; }; };\n\
         bool e = M<Y>::W<Y>{1} == M<Y>::W<Y>{1};\n",
        "<Y> rows=2 unaccounted=0 cert=1; made=expr 'v' -> Y::v; made=expr 'w' -> Y::w; \
         place=written:operator; root[0]=Y::v; root[1]=Y::w",
    );
    same_equality(
        "equality-unsatisfied",
        "template<class T> struct W { int v; OP(const W&) const requires (T::w) = default; };\n\
         template<class T> constexpr bool q = requires(W<T> z) { z == z; };\nstatic_assert(!q<N>);\n",
        "<N> rows=1 unaccounted=0 unsatisfied cert=1; made=expr 'w' -> N::w; \
         place=spec-entry:operator; root[0]=N::w",
    );
}

/// A clause with a dependent name and with a selection that has no token
/// (here the conversion function that `bool(q)` calls) is not certified in
/// any of the forms of a lambda or of an implicit `operator==`: the region of
/// the clause has no entry that asks for the row of the selected function.
#[test]
fn a_selection_without_a_token_leaves_a_lambda_or_an_equality_uncertified() {
    const LAMBDA: &str = "requires (requires { typename decltype(u)::x; bool(u); }) { return 1; }";
    const EQUALITY: &str = "requires (requires(T q) { typename T::x; bool(q); }) = default;";
    let forms = [
        ("lambda", "operator()", "template<class T> int f(T t) { return [](T u) LAMBDA(t); }", 1),
        (
            "generic",
            "operator()",
            "template<class T> int f(T t) { return [](auto u) LAMBDA(t); }",
            1,
        ),
        (
            "conversion",
            "operator int",
            "template<class T> int f(T) { int (*p)(T) = [](T u) LAMBDA; return 0; }",
            1,
        ),
        (
            "conversion-generic",
            "operator auto",
            "template<class T> int f(T) { int (*p)(T) = [](auto u) LAMBDA; return 0; }",
            1,
        ),
        (
            "expansion",
            "operator()",
            "template<class T> int f(T t) { template for (auto x : {t, t}) { [](auto u) LAMBDA(t); } return 0; }",
            2,
        ),
        (
            "expansion-conversion",
            "operator auto",
            "template<class T> int f(T t) { template for (auto x : {t, t}) { int (*p)(T) = [](auto u) LAMBDA; } return 0; }",
            2,
        ),
        (
            "equality",
            "operator==",
            "template<class T> struct W { int v; std::strong_ordering operator<=>(const W&) const EQUALITY };\n\
             template<class T> int f(T) { return W<T>{1} == W<T>{1}; }",
            1,
        ),
        (
            "equality-friend",
            "operator==",
            "template<class T> struct W { int v; friend std::strong_ordering operator<=>(const W&, const W&) EQUALITY };\n\
             template<class T> int f(T) { return W<T>{1} == W<T>{1}; }",
            1,
        ),
    ];
    let mut certified = Vec::new();
    for (name, of, form, count) in forms {
        let form = form.replace("LAMBDA", LAMBDA).replace("EQUALITY", EQUALITY);
        let source = format!(
            "{ORDERING}struct V {{ using x = int; constexpr operator bool() const {{ return true; }} }};\n\
             {form}\nint a = f(V());\n"
        );
        for level in ["22", "19"] {
            let dir = scratch(&format!("constraint-accounts-mixed-{name}-{level}"));
            std::fs::write(dir.join("t.cpp"), &source).unwrap();
            let found = keys(&dump(&dir, "c++26", level, &[], "t.cpp"), of);
            assert_eq!(found.len(), count, "{name}, level {level}: {found:?}");
            certified.extend(
                found
                    .into_iter()
                    .filter(|k| !k.contains(" cert=0"))
                    .map(|k| format!("{name}, level {level}: {k}")),
            );
        }
    }
    assert!(certified.is_empty(), "{certified:#?}");
}
