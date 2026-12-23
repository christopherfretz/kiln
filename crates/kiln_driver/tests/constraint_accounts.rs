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
fn closure_keys(name: &str, level: &str, place: &str) -> [Vec<String>; 2] {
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
            let [once, after] = closure_keys(&format!("ordinal-{name}"), level, place);
            for key in once.iter().chain(&after) {
                assert!(key.contains(" unaccounted=? cert=0"), "{name}, level {level}: {key}");
            }
            assert_ne!(once, after, "{name}, level {level}: the ordinal is stable now");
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
            let [once, after] = closure_keys(&format!("closure-{name}"), level, place);
            assert_eq!(once, after, "{name}, level {level}");
            for key in &once {
                assert!(key.contains(" unaccounted=0 cert=1"), "{name}, level {level}: {key}");
            }
        }
    }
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
