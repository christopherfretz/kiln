//! What a failed substitution key takes for substituted (spec/ast.md
//! §18.14.15, "What was reached", WP-5745). Every program here holds one
//! template whose instantiation is a hard error, next to the place that
//! fails. A program that compiles shows that kiln did not reach it, and then
//! the key must say so: `cert=0` and `unaccounted` above 0. The forms for
//! which it does not are named there under "Known false certificates".

#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;

use scratch::scratch;

/// `A<T>` is a hard error (`TRAP`). `C<T>` is `int`. `B` has no member `x`.
const COMMON: &str = "\
template <class T> struct Trap { static_assert(sizeof(T) == 0, \"TRAP\"); using type = int; };
template <class T> struct Fine { using type = int; };
template <class T> using A = typename Trap<T>::type;
template <class T> using C = typename Fine<T>::type;
template <class T, class U> concept Same = __is_same(T, U);
template <class...> struct H {};
template <class T, int N> struct Arr {};
struct B { static constexpr int n = 1; static int *p; using y = int; template <class> using z = int; };
struct R { using x = int; static constexpr int v = 1; };
namespace adl { struct S { using y = int; }; int plus(S); }
template <class T, class... U> int f(U...);
#define ARROW ->
int f(...);
";

struct Out {
    ok: bool,
    dump: String,
    err: String,
}

fn kiln(dir: &Path, level: u32, args: &[&str]) -> Out {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    Out {
        ok: out.status.success(),
        dump: String::from_utf8(out.stdout).unwrap(),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// The account and the certificate of each key by its text.
fn keys(dump: &str) -> BTreeMap<String, (String, String)> {
    let word = |line: &str, name: &str| {
        line.rsplit_once(name).map(|(_, v)| v.split(' ').next().unwrap().to_owned())
    };
    dump.lines()
        .filter_map(|l| l.strip_prefix("keys  key="))
        .filter_map(|l| Some((l, l.split_once(" rows=")?.0)))
        .map(|(l, k)| {
            (k.to_owned(), (word(l, " unaccounted=").unwrap(), word(l, " cert=").unwrap()))
        })
        .collect()
}

fn text(dir: &Path, level: u32, source: &str) -> Out {
    fs::write(dir.join("u.cpp"), source).unwrap();
    kiln(dir, level, &["-fsyntax-only", "-fkiln-dump-written-refs", "u.cpp"])
}

/// What the one key that starts with `name` selected without a token.
fn misses(dump: &str, name: &str) -> u32 {
    let start = format!("keys  key={name}");
    let mut of = dump
        .lines()
        .filter(|l| l.starts_with(&start))
        .filter_map(|l| l.split_once(" unaccounted-misses="))
        .map(|(_, n)| n.parse().unwrap());
    let found = of.next().unwrap_or(0);
    assert!(of.next().is_none(), "{name}: {dump}");
    found
}

/// The account and certificate of the one failed key that starts with `name`.
fn state(out: &Out, name: &str, tag: &str) -> (u32, bool) {
    assert!(out.ok, "{tag}: {}", out.err);
    let keys = keys(&out.dump);
    let of: Vec<_> = keys.iter().filter(|(k, _)| k.starts_with(name)).collect();
    assert_eq!(of.len(), 1, "{tag}: {name}: {keys:?}");
    let (n, cert) = of[0].1;
    (n.parse().unwrap(), cert == "1")
}

/// How the text of a form becomes a key: a requirement of a concept, a
/// deduction from the call, one with a given argument, and the same with a
/// leading return type.
const KINDS: [(&str, &str, &str); 4] = [
    (
        "sat:K@",
        "template <class T, class... U> concept K = requires { ",
        "; };\nbool b = K<B, R, B, R>;\n",
    ),
    (
        "deduce:q(",
        "template <class T, class... U> auto q(T, H<U...>) -> decltype((",
        "), 0);\nlong q(...);\nlong b = sizeof(q(B(), H<R, B, R>()));\n",
    ),
    (
        "deduce:q(",
        "template <class T, class... U> auto q(int) -> decltype((",
        "), 0);\ntemplate <class...> long q(...);\nlong b = sizeof(q<B, R, B, R>(0));\n",
    ),
    (
        "deduce:q(",
        "template <class T, class... U> decltype((",
        "), 0) q(int);\ntemplate <class...> long q(...);\nlong b = sizeof(q<B, R, B, R>(0));\n",
    ),
];

/// Compiles every form in every kind; each program either reaches the trap or
/// has a key that counts it. Returns how many did not reach it.
fn check(tag: &str, forms: &[&str], kinds: &[(&str, &str, &str)]) -> usize {
    let mut work: Vec<(usize, u32, &str, String)> = Vec::new();
    for form in forms {
        for (name, before, after) in kinds {
            for level in [19, 22] {
                work.push((work.len(), level, name, format!("{COMMON}{before}{form}{after}")));
            }
        }
    }
    let run = |part: &[(usize, u32, &str, String)]| {
        let mut skipped = 0;
        for (n, level, name, source) in part {
            let tag = format!("reached-{tag}-{n}");
            let out = text(&scratch(&tag), *level, source);
            // A deduction that made a closure type commits no key.
            let closure = source.contains("[](") || source.contains("[]<");
            if out.ok && closure && !keys(&out.dump).keys().any(|k| k.starts_with(name)) {
                skipped += 1;
            } else if out.ok {
                let (count, cert) = state(&out, name, &tag);
                assert!(count > 0 && !cert, "{tag}, level {level}: {count} {cert}\n{source}");
                skipped += 1;
            } else {
                assert!(out.err.contains("TRAP"), "{tag}, level {level}: {}\n{source}", out.err);
            }
        }
        skipped
    };
    thread::scope(|s| {
        let parts: Vec<_> =
            work.chunks(work.len().div_ceil(6)).map(|p| s.spawn(move || run(p))).collect();
        parts.into_iter().map(|p| p.join().unwrap()).sum()
    })
}

/// In each of these forms a key reads `cert=0` when text next to the failure
/// was not substituted. Where it can, a form has the trap in front of the failure and
/// something behind that was not substituted either.
#[test]
fn an_unreached_place_is_counted_in_every_form() {
    let skipped = check("forms", FORMS, &KINDS);
    assert!(skipped > 100, "{skipped}");
}

const FORMS: &[&str] = &[
    "new (T::q) A<T>[T::m]{C<T>()}",
    "new A<T>(T::x)",
    "new (A<T>()) C<T>[T::x]{A<T>()}",
    "delete (A<T> *)T::x",
    "(delete T().x, A<T>())",
    "f<sizeof...(U)>(T::x, A<T>())",
    "T::template x<sizeof...(U)>(A<T>())",
    "A<T>(T::x)",
    "(A<T>)T::x",
    "static_cast<A<T>>(T::x)",
    "reinterpret_cast<A<T> *>(T::x)",
    "typename T::x(A<T>())",
    "A<T>{T::x}",
    "H<A<T>>{T::x}",
    "typename T::x{A<T>()}",
    "f<A<T>>(T::x)",
    "nofn<A<T>>(T())",
    "nofn(T(), T::x, A<T>())",
    "T::template x<A<T>>",
    "T::template x<A<T>>()",
    "T::x(A<T>())",
    "T().x(A<T>())",
    "T().template x<A<T>>()",
    "T().template x<A<T>>(T::x)",
    "T()(T::x, A<T>())",
    "T()()(A<T>())",
    "f(T::x)(A<T>())",
    "f(U::x..., A<T>())",
    "f(H<typename U::x, A<U>>()...)",
    "(U::x + ...) + sizeof(A<T>)",
    "(... + (U::x, sizeof(A<U>)))",
    "(sizeof(A<T>) + ... + U::x)",
    "(... + sizeof(A<U>)) + T::x",
    "[a = T::x] { A<T> b; }",
    "[a = T::x, b = A<T>()] {}",
    "[](typename T::x, A<T>) {}",
    "[](A<T>, typename T::x) {}",
    "[](A<T>) -> typename T::x { return 0; }",
    "[](int) -> typename T::x { A<T> b; }",
    "[]<class V = typename T::x>(A<T>) {}",
    "noexcept(T::x) && noexcept(A<T>())",
    "noexcept(A<T>(T::x))",
    "T::x ? A<T>() : C<T>()",
    "true ? T::x : A<T>()",
    "true ? A<T>() : T::x",
    "A<T>() ? T::x : C<T>()",
    "(T::x, A<T>())",
    "(A<T>(), T::x)",
    "T() % T() + A<T>()",
    "A<T>() + T() % T()",
    "T() % A<T>()",
    "T()[T::x, A<T>()]",
    "T().y + A<T>()",
    "sizeof(typename T::x (*)(A<T>))",
    "sizeof(A<T> (*)(typename T::x))",
    "sizeof(A<T> (T::*)(typename T::x))",
    "sizeof(typename H<typename T::x, A<T>>::y)",
    "Arr<A<T>, T::x>()",
    "Arr<typename T::x, sizeof(A<T>)>()",
];

/// Whole constraints: the return type requirement, requirements that follow
/// each other or nest, the parameters of a requires-expression.
#[test]
fn an_unreached_place_is_counted_in_every_constraint() {
    let whole =
        ("sat:K@", "template <class T, class... U> concept K = ", ";\nbool b = K<B, R, B, R>;\n");
    let skipped = check("atoms", ATOMS, &[whole]);
    assert!(skipped >= 30, "{skipped}");
}

const ATOMS: &[&str] = &[
    "requires { { A<T>() } -> Same<typename T::x>; }",
    "requires { { T::x } -> Same<A<T>>; }",
    "requires { { T() } -> Same<A<T>>; }",
    "requires { { T() % T() } noexcept -> Same<A<T>>; }",
    "requires { requires sizeof(A<T>) > 0; requires T::x; }",
    "requires { requires T::x; requires sizeof(A<T>) > 0; }",
    "requires { requires T::n == 2; requires sizeof(A<T>) > 0; }",
    "requires { requires sizeof(A<T>) == T::x; }",
    "requires { requires requires { T::x; A<T>(); }; }",
    "requires { requires requires { T::x; }; A<T>(); }",
    "requires { requires !requires { T::x + A<T>(); }; T().x; }",
    "requires { requires !requires { T::x; A<T>(); }; T().x; }",
    "requires { requires requires { T::x; } || requires { A<T>(); }; T::x; }",
    "requires { requires !requires { T::x; }; T().x(A<T>()); }",
    "requires { typename H<typename T::x, A<T>>; }",
    "requires { typename T::template x<A<T>>; }",
    "requires { typename T::x::template z<A<T>>; }",
    "requires (T t, typename T::x x, A<T> a) { C<T>(); }",
    "requires (typename T::x x, H<A<T>> *a) { C<T>(); }",
    "requires (T t, H<A<T>> *a) { t.x; }",
    "requires (T t, int a[sizeof(A<T>)][T::x]) { C<T>(); }",
    "requires (T t, C<T> c = T::x) { A<T>(); }",
    "!requires { T::x; } && !requires { T::x; A<T>(); } && T::x",
    "!requires { T::x + sizeof(A<T>); }",
];

/// The forms that are not substituted in the order they are written in, each
/// with the trap in front of the failure and behind it. One of the two is not
/// reached, and it is the one in front. A comment, a macro and a template
/// argument in between change nothing.
#[test]
fn a_form_substituted_out_of_order_is_counted() {
    for (n, (front, behind)) in TWINS.iter().enumerate() {
        for kind in KINDS {
            let one = |which, form| check(&format!("twin-{which}-{n}"), &[form], &[kind]);
            assert_eq!(one("front", front), 2, "{front}: {kind:?}");
            assert_eq!(one("behind", behind), 0, "{behind}: {kind:?}");
        }
    }
}

const TWINS: &[(&str, &str)] = &[
    ("sizeof(auto (*)(A<T>) -> typename T::x)", "sizeof(auto (*)(typename T::x) -> A<T>)"),
    ("sizeof(int[sizeof(A<T>)][T::x])", "sizeof(int[T::x][sizeof(A<T>)])"),
    ("(sizeof(A<U>) + ... + T::x)", "(U::x + ... + sizeof(A<T>))"),
    ("__builtin_convertvector(A<T>(), typename T::x)", "__builtin_convertvector(T::x, A<T>)"),
    (
        "sizeof(auto (*)(A<T>) /* > */ -> typename T::x)",
        "sizeof(auto (*)(typename T::x) /* > */ -> A<T>)",
    ),
    ("sizeof(auto (*)(A<T>) ARROW typename T::x)", "sizeof(auto (*)(typename T::x) ARROW A<T>)"),
    ("H<auto (*)(A<T>) -> typename T::x>()", "H<auto (*)(typename T::x) -> A<T>>()"),
    ("H<int (*)[sizeof(A<T>)][T::x]>()", "H<int (*)[T::x][sizeof(A<T>)]>()"),
];

/// `args` as the partial specialization of a class template and of a variable
/// template, both with two parameters, used with `B` and `given`.
fn partials(args: &str, given: &str) -> [String; 2] {
    let class = format!(
        "{COMMON}{PARTIAL}template <class, class> struct S {{ static constexpr int v = 0; }};\n\
         template <class T> struct S<{args}> {{ static constexpr int v = 1; }};\n\
         int b = S<{given}>::v;\n"
    );
    let variable = format!(
        "{COMMON}{PARTIAL}template <class, class> constexpr int S = 0;\n\
         template <class T> constexpr int S<{args}> = 1;\n\
         int b = S<{given}>;\n"
    );
    [class, variable]
}

const PARTIAL: &str = "\
template <class...> using Void = void;
template <class T> using Miss = typename T::x;
template <class T> using No = typename H<T>::x;
";

/// The arguments of a partial specialization of a variable template that
/// stand in front of the failure were substituted, as those of a class
/// template were (WP-6640). A place behind the failure counts for both.
#[test]
fn a_variable_partial_specialization_is_accounted_as_a_class_one() {
    // The arguments, what they are used with, and whether all is accounted.
    let forms = [
        ("T, Void<typename T::x>", "B, void", true),
        ("T, Void<decltype(T::x)>", "B, void", true),
        ("T, Void<Miss<T>>", "B, void", true),
        ("T, No<T>", "B, void", true),
        ("H<T, C<T>>, Void<typename T::x>", "H<B, int>, void", true),
        ("Arr<T, sizeof(C<T>)>, Void<typename T::x>", "Arr<B, 4>, void", true),
        ("Arr<T, T::n>, Void<typename T::x>", "Arr<B, 1>, void", true),
        ("T *, Void<C<T>, typename T::x>", "B *, void", true),
        ("T, Void<typename T::x, A<T>>", "B, void", false),
        ("T, Void<typename T::x, T>", "B, void", false),
        ("Void<typename T::x>, T", "void, B", false),
        ("Void<typename T::x>, H<T, C<T>>", "void, H<B, int>", false),
        ("T, H<int[sizeof(A<T>)][T::x]>", "B, H<int[1][1]>", false),
    ];
    for (n, (args, given, accounted)) in forms.into_iter().enumerate() {
        for (which, source) in partials(args, given).iter().enumerate() {
            for level in [19, 22] {
                let tag = format!("reached-partial-{n}-{which}-{level}");
                let (count, cert) = state(&text(&scratch(&tag), level, source), "partial:S@", &tag);
                assert_eq!((count == 0, cert), (accounted, accounted), "{tag}: {args}");
            }
        }
    }
}

/// An argument that is a hard error in front of the failure is reached for
/// both, so nothing there is taken for substituted that was not.
#[test]
fn an_argument_in_front_of_the_failure_is_substituted() {
    for (n, (args, given)) in [
        ("Arr<T, sizeof(A<T>)>, Void<typename T::x>", "Arr<B, 1>, void"),
        ("H<T, A<T>>, Void<typename T::x>", "H<B, int>, void"),
        ("T, Void<A<T>, typename T::x>", "B, void"),
    ]
    .into_iter()
    .enumerate()
    {
        for (which, source) in partials(args, given).iter().enumerate() {
            for level in [19, 22] {
                let tag = format!("reached-partial-front-{n}-{which}-{level}");
                let out = text(&scratch(&tag), level, source);
                assert!(!out.ok && out.err.contains("TRAP"), "{tag}: {}\n{source}", out.err);
            }
        }
    }
}

/// Text that is written in front of the failure and is not substituted before
/// it counts: a declarator written inside out, a vector of dependent size.
/// g++ substitutes `A<T>` in the first four.
#[test]
fn a_partial_specialization_has_no_order_that_is_not_known() {
    let of_t = [
        ("T, int (Arr<T, sizeof(A<T>)>::*)(typename T::x)", "B, int (Arr<B, 1>::*)(int)"),
        ("T, H<int (Arr<T, sizeof(A<T>)>::*)(typename T::x)>", "B, H<int (Arr<B, 1>::*)(int)>"),
        (
            "T, int (Arr<T, sizeof(A<T>)>::*)(typename T::x) const",
            "B, int (Arr<B, 1>::*)(int) const",
        ),
        ("T, Arr<T, sizeof(int (Arr<T, sizeof(A<T>)>::*)(typename T::x))>", "B, Arr<B, 16>"),
        ("T, int (*Arr<T, sizeof(A<T>)>::*)(typename T::x)", "B, int (*Arr<B, 1>::*)(int)"),
        ("T, int (Arr<T, sizeof(A<T>)>::*)[T::x]", "B, int (Arr<B, 1>::*)[1]"),
        ("T, int (*(*)(Arr<T, sizeof(A<T>)>))(typename T::x)", "B, int (*(*)(Arr<B, 1>))(int)"),
        ("T, int (*(*)(Arr<T, sizeof(A<T>)>))[T::x]", "B, int (*(*)(Arr<B, 1>))[1]"),
        ("T, int (*[sizeof(Arr<T, sizeof(A<T>)>)])(typename T::x)", "B, int (*[1])(int)"),
        (
            "T, H<__attribute__((vector_size(sizeof(Arr<T, sizeof(A<T>)>) * 16))) typename T::x>",
            "B, H<__attribute__((vector_size(16))) int>",
        ),
    ];
    for (n, (args, given)) in of_t.into_iter().enumerate() {
        for (which, source) in partials(args, given).iter().enumerate() {
            for level in [19, 22] {
                let tag = format!("reached-order-{n}-{which}-{level}");
                let (count, cert) = state(&text(&scratch(&tag), level, source), "partial:S@", &tag);
                assert!(count > 0 && !cert, "{tag}: {count} {cert}\n{source}");
            }
        }
    }
}

/// The failure of another template whose place is a guess: the template that
/// failed is named in the pattern, and in front of that name stands a use of
/// a template that is not known before the substitution, a template template
/// parameter or a member template of a dependent type. That use can be the
/// one that failed, so the text between the two counts in a partial
/// specialization of a variable template. g++ substitutes `A<T>` in each. For
/// the other patterns see "Known false certificates", point 3.
#[test]
fn a_guessed_failure_behind_an_open_template_takes_nothing_for_substituted() {
    let mut sources = vec![format!(
        "{COMMON}{PARTIAL}template <template <class> class> struct Q {{}};\n\
         template <class, class, class> constexpr int S = 0;\n\
         template <template <class> class TT, class T, class R> constexpr int\n\
         S<Q<TT>, H<T, R>, Arr<T, sizeof(TT<T>) + (sizeof(A<T>) + sizeof(Miss<R>))>> = 1;\n\
         int b = S<Q<Miss>, H<B, R>, Arr<B, 1>>;\n"
    )];
    for args in [
        "decltype(sizeof(typename T::template M<B>) + sizeof(A<T>) + sizeof(typename Y::template M<H<T>>))",
        "typename T::template M<B>, A<T>, typename Y::template M<H<T>>",
        "H<typename T::template M<B>>, H<A<T>, typename Y::template M<H<T>>>",
        "typename T::Self::template M<B>, A<T>, Y::M<H<T>>",
    ] {
        sources.push(format!(
            "{COMMON}{PARTIAL}struct Y {{ using Self = Y; template <class U> using M = typename U::x; }};\n\
             template <class, class> constexpr int S = 0;\n\
             template <class T> constexpr int S<T, Void<{args}>> = 1;\n\
             int b = S<Y, void>;\n"
        ));
    }
    for (n, source) in sources.iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("reached-guess-{n}-{level}");
            let (count, cert) = state(&text(&scratch(&tag), level, source), "partial:S@", &tag);
            assert!(count > 0 && !cert, "{tag}: {count} {cert}\n{source}");
        }
    }
}

/// Where a template template parameter in the pattern costs a key nothing: in
/// a class template, in front of a failure whose name is known, and behind
/// the guessed place, where only the parameter itself counts.
#[test]
fn an_open_template_counts_only_in_front_of_a_guess() {
    const OPEN: &str = "\
template <class...> using Void = void; template <class T> struct H {}; struct X {};
template <class T> using Miss = typename T::missing; template <template <class> class> struct Q {};
";
    let programs: [(&str, Option<&str>); 3] = [
        (
            "template <class, class, class> struct S {};\n\
             template <template <class> class TT, class T> struct S<Q<TT>, T, Void<Miss<T>>> {};\n\
             S<Q<H>, X, void> s;\n",
            None,
        ),
        (
            "template <class, class, class> constexpr int S = 0;\n\
             template <template <class> class TT, class T> constexpr int S<Q<TT>, T, Void<typename T::missing>> = 1;\n\
             int s = S<Q<H>, X, void>;\n",
            None,
        ),
        (
            "template <class, class, class> constexpr int S = 0;\n\
             template <class T, template <class> class TT> constexpr int S<T, Void<decltype(sizeof(T) + sizeof(Miss<T>))>, Q<TT>> = 1;\n\
             int s = S<X, void, Q<H>>;\n",
            Some("Q<TT>> = 1"),
        ),
    ];
    for (n, (program, skipped)) in programs.into_iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("reached-open-{n}-{level}");
            let source = format!("{OPEN}{program}");
            let out = text(&scratch(&tag), level, &source);
            let (count, cert) = state(&out, "partial:S@", &tag);
            assert_eq!((count, cert), (u32::from(skipped.is_some()), skipped.is_none()), "{tag}");
            let at: Vec<String> = key_lines(&out, "partial:S@", &tag)
                .iter()
                .filter_map(|l| Some(l.split_once(" skipped-at=")?.1.to_owned()))
                .collect();
            let want = skipped.map(|text| {
                let col = source.lines().nth(4 - 1).unwrap().find(text).unwrap() + 1;
                format!("4:{col} reason=unknown")
            });
            assert_eq!(at, Vec::from_iter(want), "{tag}");
        }
    }
}

/// The lines of the keys that start with `name`.
fn key_lines(out: &Out, name: &str, tag: &str) -> Vec<String> {
    assert!(out.ok, "{tag}: {}", out.err);
    let start = format!("keys  key={name}");
    let plain = |l: &str| l.replace("m.cppm:", "");
    out.dump.lines().filter(|l| l.starts_with(&start)).map(plain).collect()
}

/// The two forms of a detector, for a class and a variable template: the
/// failure behind a plain argument, and a name behind the failure. The second
/// has no certificate. It is withheld: what an alias drops in front of the
/// failure is not substituted; see spec/ast.md §18.14.15, "Known false
/// certificates", point 4.
const DETECTORS: &str = "\
template <class...> using Void = void;
struct Z { int z; };
struct X { int i; };
template <class, class = void> struct C1 { static constexpr int v = 0; };
template <class T> struct C1<T, Void<typename T::missing>> { static constexpr int v = 1; };
template <class, class = void> constexpr int V1 = 0;
template <class T> constexpr int V1<T, Void<typename T::missing>> = 1;
template <class, class = void> struct C2 { static constexpr int v = 0; };
template <class T> struct C2<T, Void<typename T::missing::type>> { static constexpr int v = 1; };
template <class, class = void> constexpr int V2 = 0;
template <class T> constexpr int V2<T, Void<typename T::missing::type>> = 1;
";
const DETECT: &str = "int a = C1<X>::v + V1<X> + C2<X>::v + V2<X>;\n";
/// Each key with its count and its certificate.
const DETECTED: [(&str, (u32, bool)); 4] = [
    ("partial:C1@", (0, true)),
    ("partial:V1@", (0, true)),
    ("partial:C2@", (1, false)),
    ("partial:V2@", (1, false)),
];

/// The certificate of the first two keys is right: an edit that gives `X` the
/// member moves the key, another edit does not. The same edits do the same to
/// the two keys without one.
#[test]
fn an_edit_that_gives_the_member_moves_the_key() {
    let with = |x: &str, z: &str| {
        DETECTORS
            .replace("struct X { int i; };", &format!("struct X {{ int i; {x}}};"))
            .replace("struct Z { int z; };", &format!("struct Z {{ int z; {z}}};"))
            + DETECT
    };
    let member = "struct missing { using type = int; }; ";
    for level in [19, 22] {
        let dump = |which: &str, source: &str| {
            text(&scratch(&format!("reached-flip-{which}-{level}")), level, source)
        };
        let before = dump("before", &with("", ""));
        let given = dump("given", &with(member, ""));
        let other = dump("other", &with("", member));
        let unrelated = dump("unrelated", &with("struct missed { using type = int; }; ", ""));
        for (name, want) in DETECTED {
            assert_eq!(state(&before, name, name), want, "{name}, level {level}");
            let lines = key_lines(&before, name, name);
            assert_ne!(lines, key_lines(&given, name, name), "{name}, level {level}");
            assert_eq!(lines, key_lines(&other, name, name), "{name}, level {level}");
            assert_eq!(lines, key_lines(&unrelated, name, name), "{name}, level {level}");
        }
    }
}

/// A program, the key asked for, an edit that moves it and one that does not.
type Flip = (&'static str, &'static str, [&'static str; 2], [&'static str; 2]);

/// The same, by what fails: a call, a type behind one that exists, in an
/// alias, a default argument and the type of a non-type parameter, a pointer
/// to member; then, without a certificate because a name stands behind the
/// failed qualifier, the operand in a qualifier and a missing enumerator.
#[test]
fn an_edit_that_mends_the_failure_moves_the_key() {
    let flips: [Flip; 8] = [
        (
            "namespace n { struct X {}; }\n\
             template <class T, class> constexpr bool P = false;\n\
             template <class T> constexpr bool P<T, Void<decltype(pick(T{}))>> = true;\n\
             bool b = P<n::X, void>;\n",
            "partial:P@",
            ["struct X {};", "struct X {}; int pick(X);"],
            ["struct X {};", "struct X {}; int puck(X);"],
        ),
        (
            "template <class T> using Try = Void<typename T::first, typename T::first::missing>;\n\
             template <class T, class = void> constexpr bool P = false;\n\
             template <class T> constexpr bool P<T, Try<T>> = true;\nbool b = P<S>;\n",
            "partial:P@",
            ["struct S : L {};", "struct S : M {};"],
            ["struct M { ", "struct M { int m; "],
        ),
        (
            "template <class T, class U = Void<typename T::first, typename T::first::missing>>\n\
             struct Try {};\n\
             template <class T, class = void> constexpr bool P = false;\n\
             template <class T> constexpr bool P<T, Void<Try<T>>> = true;\nbool b = P<S>;\n",
            "partial:P@",
            ["struct first { };", "struct first { struct missing {}; };"],
            ["struct M { ", "struct M { int m; "],
        ),
        (
            "template <class T, Void<typename T::first, typename T::first::missing> *N>\n\
             struct Try {};\n\
             template <class T, class = void> constexpr bool P = false;\n\
             template <class T> constexpr bool P<T, Void<Try<T, nullptr>>> = true;\n\
             bool b = P<S>;\n",
            "partial:P@",
            ["struct S : L {};", "struct S : M {};"],
            ["struct M { ", "struct M { int m; "],
        ),
        (
            "template <class T, class U> constexpr bool P = false;\n\
             template <class T> constexpr bool P<T, decltype(void(sizeof(int T::Y::*)))> = true;\n\
             bool b = P<S, void>;\n",
            "partial:P@",
            ["struct S : L {};", "struct S : L { struct Y {}; };"],
            ["struct M { ", "struct M { struct Y {}; "],
        ),
        (
            "template <class T> struct V { using type = void; };\n\
             template <class T, class U = void> struct P { static constexpr int v = 7; };\n\
             template <class T> struct P<T, typename V<decltype(miss(T()))>::type> {};\n\
             P<S> b;\n",
            "partial:P@",
            ["struct S : L {};", "struct S : L {}; int miss(S);"],
            ["struct S : L {};", "struct S : L {}; int hit(S);"],
        ),
        (
            "template <class T> struct V { using type = void; };\n\
             template <class T, class U = void> constexpr int P = 7;\n\
             template <class T> constexpr int P<T, typename V<decltype(miss(T()))>::type> = 9;\n\
             int b = P<S>;\n",
            "partial:P@",
            ["struct S : L {};", "struct S : L {}; int miss(S);"],
            ["struct S : L {};", "struct S : L {}; int hit(S);"],
        ),
        (
            "enum E { SMALL };\n\
             template <bool, class = void> struct If {};\n\
             template <class T> struct If<true, T> { using type = T; };\n\
             template <class T, class = void> struct P { static constexpr int v = 7; };\n\
             template <class T> struct P<T, typename If<(sizeof(T::LARGEST) >= 0)>::type> {};\n\
             P<E> b;\n",
            "partial:P@",
            ["SMALL }", "SMALL, LARGEST }"],
            ["struct M { ", "struct M { int m; "],
        ),
    ];
    for (n, (program, name, mends, other)) in flips.into_iter().enumerate() {
        let source = format!(
            "template <class...> using Void = void;\nstruct L {{ struct first {{ }}; }};\n\
             struct M {{ struct first {{ struct missing {{}}; }}; }};\nstruct S : L {{}};\n{program}"
        );
        for level in [19, 22] {
            let lines = |which: &str, [from, to]: [&str; 2]| {
                assert!(source.contains(from), "{n}: {from}");
                let tag = format!("reached-mends-{n}-{which}-{level}");
                let out = text(&scratch(&tag), level, &source.replacen(from, to, 1));
                if which == "before" {
                    let want = if program.contains(">::type") { (1, false) } else { (0, true) };
                    assert_eq!(state(&out, name, &tag), want, "{tag}\n{source}");
                }
                key_lines(&out, name, &tag)
            };
            let before = lines("before", ["", ""]);
            assert_ne!(before, lines("mended", mends), "{n}, level {level}");
            assert_eq!(before, lines("other", other), "{n}, level {level}");
        }
    }
}

/// The four keys are the same from the text, a precompiled header, a module
/// file and a module file with a declaration image.
#[test]
fn the_detector_keys_are_carried() {
    let used = format!("inline {DETECT}");
    let read = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    for level in [19, 22] {
        let dir = scratch(&format!("reached-detector-routes-{level}"));
        fs::write(dir.join("h.h"), format!("\n\n{DETECTORS}{used}")).unwrap();
        fs::write(
            dir.join("m.cppm"),
            format!("export module m;\nexport {{\n{DETECTORS}{used}}}\n"),
        )
        .unwrap();
        fs::write(dir.join("t.cpp"), format!("\n\n{DETECTORS}{used}int c = a;\n")).unwrap();
        fs::write(dir.join("p.cpp"), "int c = a;\n").unwrap();
        fs::write(dir.join("u.cpp"), "import m;\nint c = a;\n").unwrap();
        let run = |args: &[&str]| {
            let out = kiln(&dir, level, args);
            assert!(out.ok, "{args:?}: {}", out.err);
            out
        };
        let source = run(&[&read[..], &["t.cpp"]].concat());
        let _ = run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let _ = run(&["--precompile", "m.cppm", "-o", "plain.pcm"]);
        let _ = run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
        let routes = [
            ("header", run(&[&read[..], &["-include-pch", "h.pch", "p.cpp"]].concat())),
            ("module", run(&[&read[..], &["-fmodule-file=m=plain.pcm", "u.cpp"]].concat())),
            (
                "image",
                run(&[&read[..], &["-fkiln-bmi-image", "-fmodule-file=m=image.pcm", "u.cpp"]]
                    .concat()),
            ),
        ];
        for (name, want) in DETECTED {
            assert_eq!(state(&source, name, name), want, "{name}, level {level}");
            let account = |out: &Out| -> Vec<String> {
                let words = [" rows=", " skipped"];
                let of = |l: &String| words.iter().any(|w| l.contains(w));
                key_lines(out, name, name)
                    .into_iter()
                    .filter(of)
                    .map(|l| l.replace("h.h:", ""))
                    .collect()
            };
            let lines = account(&source);
            assert!(!lines.is_empty(), "{name}");
            for (route, out) in &routes {
                assert_eq!(lines, account(out), "{name}, {route}, level {level}");
            }
        }
    }
}

/// The two programs of a wrong certificate: kiln read `unaccounted=0 cert=1`
/// for both before this account existed. The given argument is not
/// substituted into `sizeof(A<T>)`: g++ goes on there and rejects the
/// program, clang does not.
#[test]
fn an_operand_behind_the_failure_is_counted_in_both_return_types() {
    let trailing =
        "template <class T> auto q(int) -> decltype(sizeof(typename T::x) + sizeof(A<T>));";
    let leading = "template <class T> decltype(sizeof(typename T::x) + sizeof(A<T>)) q(int);";
    for (n, form) in [trailing, leading].into_iter().enumerate() {
        for level in [19, 22] {
            let source = format!(
                "{COMMON}{form}\ntemplate <class T> long q(...);\nlong b = sizeof(q<B>(0));\n"
            );
            let tag = format!("reached-return-{n}-{level}");
            let out = text(&scratch(&tag), level, &source);
            assert_eq!(state(&out, "deduce:q(", &tag), (1, false), "{tag}: {source}");
        }
    }
}

/// What a lookup needed was substituted before it, and the `,` around the
/// operand is behind the failure: the key keeps its certificate when nothing
/// else is left out.
#[test]
fn text_a_lookup_needed_is_not_counted() {
    const ALL: &[&str] = &[
        "T::x",
        "typename T::x()",
        "typename H<T>::x()",
        "typename Fine<T>::x()",
        "T().x",
        "H<T>().x",
        "T() % T()",
        "H<T>() % sizeof(T)",
        "nofn(T())",
        "nofn(sizeof(H<T>), T())",
        "del(T())",
    ];
    for (n, form) in ALL.iter().enumerate() {
        for (k, (name, before, after)) in KINDS.iter().enumerate() {
            for level in [19, 22] {
                let tag = format!("reached-needed-{n}-{k}-{level}");
                let source = format!("{COMMON}{before}{form}{after}");
                let out = text(&scratch(&tag), level, &source);
                // The key of a constraint also counts what it selects without
                // a token, as a miss.
                let found = state(&out, name, &tag);
                let missed = if *name == "sat:K@" { misses(&out.dump, name) } else { 0 };
                assert_eq!(found, (missed, missed == 0), "{tag}: {source}");
            }
        }
    }
}

/// A member the class declares itself is found without its bases, so the key
/// that reads it says nothing about the choice of the base and keeps its
/// certificate when that choice changes. A member read through the base is
/// not certified: the choice looked something up that has no record.
#[test]
fn an_own_member_does_not_depend_on_the_choice_of_a_base() {
    let source = |size: u32, read: &str| {
        format!(
            "struct Meta {{}};\nstruct Other {{ using y = int; }};\n\
             template <class T> struct W {{ W() noexcept(sizeof(T) == {size}); }};\n\
             template <bool B, class A, class C> struct Pick {{ using type = A; }};\n\
             template <class A, class C> struct Pick<false, A, C> {{ using type = C; }};\n\
             template <class T> struct Tr {{\n  \
             using type = typename Pick<noexcept(W<T>()), Meta, Other>::type;\n}};\n\
             template <class T> struct V : Tr<T>::type {{ using own = T; }};\n\
             template <class X> using Own = typename X::own;\n\
             template <class X> using Base = typename X::y;\n\
             using a = Own<V<long>>;\n{read}"
        )
    };
    for level in [19, 22] {
        let dump = |size: u32, read: &str| {
            let tag = format!("reached-base-{size}-{}-{level}", read.len());
            let out = text(&scratch(&tag), level, &source(size, read));
            assert!(out.ok, "{tag}: {}", out.err);
            out
        };
        let lines = |out: &Out| -> Vec<String> {
            let own = |l: &&str| l.starts_with("keys  key=alias:Own");
            out.dump.lines().filter(own).map(str::to_owned).collect()
        };
        let (meta, other) = (dump(8, ""), dump(4, ""));
        assert_eq!(state(&meta, "alias:Own", "own member"), (0, true));
        assert_eq!(lines(&meta), lines(&other), "level {level}");
        let through = dump(4, "using b = Base<V<long>>;\n");
        assert!(!state(&through, "alias:Base", "member of the base").1, "level {level}");
    }
}

/// A module file that writes a declaration image carries the account, the
/// skipped places and what the certificates of its keys leave out, and the
/// importer reads them from the image. Both sides say that it was the image.
#[test]
fn carried_through_a_declaration_image() {
    let text = "\
template <class T> struct Box {};
template <class T> auto q(T) -> Box<typename T::missing[sizeof(Box<T>)]>;
inline long q(...) { return 0; }
struct Empty {};
inline long in_module() { return q(Empty{}); }
template <bool V> struct Bool { static constexpr bool value = V; using type = Bool; };
template <class T> struct P : Bool<__is_complete_type(T)> {};
template <class T> struct SA { static_assert(P<T>::value, \"\"); using type = int; };
template <class T> struct UM { using type = int; using other = typename P<T>::type; };
template <class T> using Assert = typename SA<T>::type;
template <class T> using Member = typename UM<T>::type;
inline Assert<Empty> i;
struct Other {};
inline Member<Other> j;
";
    let user = "long c() { return q(Empty{}); }\nAssert<Empty> k;\nMember<Other> l;\n";
    for level in [19, 22] {
        let dir = scratch(&format!("reached-image-{level}"));
        fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{text}}}\n")).unwrap();
        fs::write(dir.join("t.cpp"), format!("\n\n{text}\n{user}")).unwrap();
        fs::write(dir.join("u.cpp"), format!("import m;\n{user}")).unwrap();
        let made =
            kiln(&dir, level, &["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert!(made.err.contains("with a declaration image of"), "{}", made.err);
        let read = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        let image = [&read[..], &["-v", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "u.cpp"]];
        let image = kiln(&dir, level, &image.concat());
        assert!(image.err.contains("imported 'm' from its declaration image"), "{}", image.err);
        let source = kiln(&dir, level, &[&read[..], &["t.cpp"]].concat());
        let of = |out: &Out| -> Vec<String> {
            assert!(out.ok, "{}", out.err);
            let line = |l: &&str| {
                let words = [" rows=", " skipped=", " skipped-reason=", " skipped-at=", " exempt="];
                ["deduce:q(", "alias:Assert@", "alias:Member@"]
                    .iter()
                    .any(|k| l.starts_with(&format!("keys  key={k}")))
                    && words.iter().any(|w| l.contains(w))
            };
            let plain = |l: &str| l.replace("m.cppm:", "");
            out.dump.lines().filter(line).map(plain).collect()
        };
        let lines = of(&image);
        assert_eq!(lines.len(), 8, "{lines:?}");
        for end in
            [" unaccounted=1 failed cert=0", " exempt=static-assert:1", " exempt=unread-member:1"]
        {
            assert!(lines.iter().any(|l| l.ends_with(end)), "{end}: {lines:?}");
        }
        assert_eq!(lines, of(&source), "level {level}");
    }
}

/// The arguments of a call that failed were substituted for it, also when
/// they are written as the plain name of a function parameter: these keys
/// have a certificate, and a reader that answers from the records can use
/// them.
#[test]
fn the_arguments_of_a_failed_call_are_not_counted() {
    let pick = "template <class T> auto pick(T t, int) -> decltype(g(t, 0), 1) { return 1; }\n\
                template <class T> int pick(T, long) { return 9; }\n\
                int b = pick(X{}, 0);\n";
    let clause = "template <class T> concept HasG = requires(T t) { g(t); };\nbool b = HasG<X>;\n";
    let programs = [
        ("deduce:pick(", "int g(X, long); int g(X, char);", pick),
        ("deduce:pick(", "int g(X, int) = delete;", pick),
        ("deduce:pick(", "int g(int, int);", pick),
        ("deduce:pick(", "", pick),
        ("sat:HasG@", "int g(X, int);", clause),
        ("sat:HasG@", "int g(X) = delete;", clause),
        ("sat:HasG@", "", clause),
    ];
    for (n, (name, g, rest)) in programs.into_iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("reached-call-{n}-{level}");
            let out = text(&scratch(&tag), level, &format!("struct X {{}};\n{g}\n{rest}"));
            assert_eq!(state(&out, name, &tag), (0, true), "{tag}: {}", out.dump);
        }
    }
}

/// A dependent use of an alias whose substitution succeeds can be left
/// without a key and without an edge from its reader. What it skipped is then
/// on the reader's account, and nowhere else.
#[test]
fn a_skip_of_an_alias_without_a_key_is_counted_by_its_reader() {
    let source = format!(
        "{COMMON}template <class T, class U> using L =\n    \
         Arr<U, requires {{ T::none; sizeof(C<T>); }} || sizeof(U)>;\n\
         template <class T> concept K = requires {{ [](auto a) -> L<T, decltype(a)> {{ return {{}}; }}; }};\n\
         bool b = K<R>;\n"
    );
    for level in [19, 22] {
        let tag = format!("reached-alias-{level}");
        let out = text(&scratch(&tag), level, &source);
        // The other one is the lambda's return value, selected without a token.
        assert_eq!(state(&out, "sat:K@", &tag), (2, false), "{tag}: {}", out.dump);
        assert!(!out.dump.contains("key=alias:L@"), "{tag}: {}", out.dump);
    }
}

/// `pack-element-after-failed` speaks of the expansion a deduction does. The
/// element an alias leaves out is not proved for every compiler.
#[test]
fn a_pack_element_outside_a_deduction_has_no_word() {
    let source = format!(
        "{COMMON}template <class... U> using M = H<typename U::x...>;\n\
         template <class... U> M<U...> *q(U...);\nlong q(...);\nlong b = sizeof(q(R(), B(), R()));\n"
    );
    for level in [19, 22] {
        let tag = format!("reached-pack-{level}");
        let out = text(&scratch(&tag), level, &source);
        assert!(out.ok, "{tag}: {}", out.err);
        let of = |l: &&str| l.starts_with("keys  key=alias:M@") && l.contains(" skipped-reason=");
        let words: Vec<&str> = out.dump.lines().filter(of).collect();
        assert_eq!(words.len(), 1, "{tag}: {}", out.dump);
        assert!(words[0].ends_with(" skipped-reason=unknown:1"), "{tag}: {words:?}");
    }
}

/// The condition of a `static_assert` can reach a substitution through
/// others that leave no key: a call, its default template argument, a
/// variable template. It is left out of the certificate, and said, as if the
/// condition named it itself (§18.14.11).
#[test]
fn a_static_assert_says_what_it_reached_without_a_key() {
    let forms = [
        ("P<T>::value", ""),
        ("ok(Fine<T>{})", "template <class T> constexpr bool ok(Fine<T>) { return P<T>::value; }"),
        (
            "ok(Fine<T>{})",
            "template <class T, bool V = P<T>::value> constexpr bool ok(Fine<T>) { return V; }",
        ),
        (
            "ok(Fine<T>{})",
            "template <class T> constexpr Bool<P<T>::value> ok(Fine<T>) { return {}; }",
        ),
        (
            "ok(Fine<T>{})",
            "template <class T> constexpr bool tv = P<T>::value;\n\
             template <class T> constexpr bool ok(Fine<T>) { return tv<T>; }",
        ),
    ];
    for (n, (condition, helper)) in forms.into_iter().enumerate() {
        for level in [19, 22] {
            let source = format!(
                "{COMMON}template <bool V> struct Bool {{\n  static constexpr bool value = V;\n  \
                 constexpr operator bool() const {{ return V; }}\n}};\n\
                 template <class T> struct P : Bool<__is_complete_type(T)> {{}};\n{helper}\n\
                 template <class T> struct SA {{\n  static_assert({condition}, \"\");\n  \
                 static constexpr int n = 1;\n}};\n\
                 template <class T> concept First = SA<T>::n == 1;\nbool b = First<R>;\n"
            );
            let tag = format!("reached-assert-{n}-{level}");
            let out = text(&scratch(&tag), level, &source);
            assert_eq!(state(&out, "sat:First@", &tag), (0, true), "{tag}: {}", out.dump);
            let of = |l: &&str| l.starts_with("keys  key=sat:First@") && l.contains(" exempt=");
            let said: Vec<&str> = out.dump.lines().filter(of).collect();
            assert_eq!(said.len(), 1, "{tag}: {}", out.dump);
            assert!(said[0].ends_with(" exempt=static-assert:1"), "{tag}: {said:?}");
        }
    }
}
