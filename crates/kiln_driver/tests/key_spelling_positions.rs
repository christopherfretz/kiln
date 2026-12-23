//! The `order_dependent` mark of a substitution key's spelling record
//! (`spec/ast.md` §18.14.13, WP-5693): a later run of the key is compared
//! with the record with every template parameter read as its position
//! (depth, index, pack-ness), so runs that differ only in the names of
//! template parameters leave the record unmarked, and runs that differ in
//! anything else mark it.
//!
//! The tables are read through [`FrontEndOptions`] with `written_refs` and
//! `written_ref_keys` alone, as a tooling client reads them: at compat 19
//! the dump and the verifier run a cached alias substitution again, which
//! sets marks that a parse with keys only does not have. A PCH cannot be read
//! through that entry; its records come from a keys-only parse too.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::types::TypeNames;
use kiln_ast::written_refs::SubstKind;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// `bs<X>` is one alias key per canonical `X`; `first` drops an argument,
/// so that two argument lists of one key can differ in what they write.
const HEAD: &str = "\
template <class T> using iter = decltype(T() + 1);
template <class A> concept C = sizeof(A) == 8;
template <class I, bool K = C<I>> struct sub { };
template <class T> using bs = sub<iter<T>>;
template <class T, class U> using first = T;
";

/// Pairs of runs that differ only in the names of template parameters.
const NAME_ONLY: &[(&str, &str)] = &[
    (
        "type parameter",
        "template <class A> bs<A> f(A &&);
         template <class R> bs<R> g(R &&);",
    ),
    (
        "the alias's own parameter",
        "template <class R> bs<R> f(R &&);
         template <class R> bs<R> g(R &&);",
    ),
    (
        "constant parameter in an expression",
        "template <int N> struct ic { };
         template <class A, int N> bs<ic<N + 1>> f(A &&);
         template <class A, int M> bs<ic<M + 1>> g(A &&);",
    ),
    (
        "pack expansion",
        "template <class... T> struct tup { };
         template <class... T> using pb = sub<iter<tup<T *...>>>;
         template <class... A> pb<A...> f(A &&...);
         template <class... R> pb<R...> g(R &&...);",
    ),
    (
        "sizeof...",
        "template <int N> struct ic { };
         template <class... A> bs<ic<sizeof...(A)>> f(A &&...);
         template <class... R> bs<ic<sizeof...(R)>> g(R &&...);",
    ),
    (
        "nested-name-specifier",
        "template <class T> struct tr { typedef T type; };
         template <class A> bs<typename A::type> f(A &&);
         template <class R> bs<typename R::type> g(R &&);
         template <class A> bs<typename tr<A>::type> h(A &&);
         template <class R> bs<typename tr<R>::type> i(R &&);",
    ),
    (
        "enclosing template's parameter",
        "template <class T> struct O { template <class U> bs<U> f(U &&, T); bs<T> h(); };
         template <class X> struct P { template <class V> bs<V> f(V &&, X); bs<X> h(); };
         template <class R> bs<R> g(R &&);",
    ),
    (
        "lambda's template parameter",
        "auto l1 = []<class Q>(Q z) { return sizeof(bs<Q>); };
         auto l2 = []<class R>(R z) { return sizeof(bs<R>); };",
    ),
];

/// Pairs of runs of one key that differ in more than such names.
const REAL: &[(&str, &str)] = &[
    (
        "index",
        "template <class A, class B, class D> bs<first<A, B>> f(A &&, B &&, D &&);
         template <class A, class B, class D> bs<first<A, D>> g(A &&, B &&, D &&);",
    ),
    (
        "two parameters swapped",
        "template <class T, class U, class V> using of3 = T;
         template <class A, class B, class D> bs<of3<A, B, D>> f(A &&, B &&, D &&);
         template <class A, class B, class D> bs<of3<A, D, B>> g(A &&, B &&, D &&);",
    ),
    (
        "depth",
        "template <class O> struct S {
           template <class A> bs<first<O, O>> f(A &&);
           template <class A> bs<first<O, A>> g(A &&);
         };",
    ),
    (
        "type",
        "template <class A> bs<first<A, int>> f(A &&);
         template <class A> bs<first<A, long>> g(A &&);",
    ),
    (
        "expression",
        "template <class T, int N> using firstn = T;
         template <class A, int N> bs<firstn<A, N + 1>> f(A &&);
         template <class A, int N> bs<firstn<A, N + 2>> g(A &&);",
    ),
    (
        "another declaration in a decltype operand",
        "namespace p { template <class T> T h(T); template <class A> bs<decltype(h(A()))> f(A &&); }
         namespace q { template <class T> T h(T); template <class R> bs<decltype(h(R()))> g(R &&); }",
    ),
    (
        "function parameter, which has no template position",
        "template <class A> auto f(A a) -> bs<decltype(a + 1)>;
         template <class A> auto g(A b) -> bs<decltype(b + 1)>;",
    ),
];

/// Pairs that differ in more than names although they print the same with
/// names: a comparison by name leaves them unmarked.
const REAL_WITH_THE_SAME_NAMES: &[(&str, &str)] = &[
    (
        "index",
        "template <class A, class B, class D> bs<first<A, B>> f(A &&, B &&, D &&);
         template <class A, class D, class B> bs<first<A, B>> g(A &&, B &&, D &&);",
    ),
    (
        "constant parameter's type",
        "template <class T, auto N> using firsta = T;
         template <class A, int N> bs<firsta<A, N>> f(A &&);
         template <class A, long N> bs<firsta<A, N>> g(A &&);",
    ),
    (
        "template template parameter's list",
        "template <class T, template <class...> class X> using firstx = T;
         template <class A, template <class> class X> bs<firstx<A, X>> f(A &&);
         template <class A, template <class...> class X> bs<firstx<A, X>> g(A &&);",
    ),
];

/// Every key that has a spelling record: `<kind>:<template>`, its first
/// argument as the record holds it, and its mark.
fn records(ast: &Ast) -> Vec<(String, String, bool)> {
    let refs = &ast.written_refs;
    let mut out = Vec::new();
    for (id, k) in refs.subst_keys() {
        let Some(s) = refs.subst_spelling(id) else { continue };
        let mut key = match k.kind {
            SubstKind::Alias => "alias:".to_owned(),
            SubstKind::DefaultArg => "default:".to_owned(),
            k => format!("{k:?}:"),
        };
        TypeNames::write_decl_name(ast, k.template, true, &mut key);
        let mut arg = String::new();
        if let Some(&a) = ast.types.args(s.args).first() {
            kiln_ast::types::write_template_arg(&ast.types, ast, a, &mut arg);
        }
        out.push((key, arg, s.order_dependent));
    }
    out
}

/// The records of a unit parsed as a tooling client parses it: keys only,
/// neither the dump nor the verifier.
fn parse(args: &[&str]) -> Vec<(String, String, bool)> {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
    let mut out = Vec::new();
    let report = run_front_end("kiln++", &args, opts, |fe| out = records(fe.ast))
        .unwrap_or_else(|e| panic!("{args:?}: {e:?}"));
    assert_eq!(report.errors, 0, "{args:?}: {report:?}");
    out
}

/// [`parse`] of `HEAD` and `body` at C++20.
fn unit(dir: &Path, compat: u32, body: &str) -> Vec<(String, String, bool)> {
    let file = dir.join("t.cpp");
    std::fs::write(&file, format!("{HEAD}{body}\n")).unwrap();
    let compat = format!("-fclang-compat={compat}");
    parse(&["-std=c++20", TARGET, &compat, "-fsyntax-only", file.to_str().unwrap()])
}

fn marked(records: &[(String, String, bool)]) -> Vec<&str> {
    records.iter().filter(|r| r.2).map(|r| r.0.as_str()).collect()
}

/// The one record of `key`, or a panic naming `what`.
fn one<'a>(
    records: &'a [(String, String, bool)],
    key: &str,
    what: &str,
) -> &'a (String, String, bool) {
    let mut it = records.iter().filter(|r| r.0 == key);
    let r = it.next().unwrap_or_else(|| panic!("{what}: no record of {key}: {records:?}"));
    assert!(it.next().is_none(), "{what}: more than one {key}: {records:?}");
    r
}

#[test]
fn a_parameter_name_does_not_mark_a_record() {
    let dir = scratch("spelling-names");
    for compat in [22, 19] {
        for (what, body) in NAME_ONLY {
            let r = unit(&dir, compat, body);
            assert!(r.iter().any(|r| r.0.starts_with("alias:")), "{what} at {compat}: {r:?}");
            assert_eq!(marked(&r), [""; 0], "{what} at {compat}: {r:?}");
        }
    }
    // The record keeps the first run's own forms.
    let r = unit(&dir, 22, NAME_ONLY[0].1);
    assert_eq!(one(&r, "alias:bs", "forms").1, "A");
}

/// A template template parameter's name does not mark a record at compat
/// 22. At 19 the default argument key's later run converts canonical
/// arguments, and a canonical template template parameter does not say what
/// its own list is, so the record is marked (a known limit).
#[test]
fn a_template_template_parameter_name_does_not_mark_a_record() {
    let dir = scratch("spelling-ttp");
    let body = "template <class T> struct box { T t; };
        template <template <class> class X> using tb = sub<iter<X<int>>>;
        template <template <class> class A> tb<A> f(A<int> &&);
        template <template <class> class R> tb<R> g(R<int> &&);";
    assert_eq!(marked(&unit(&dir, 22, body)), [""; 0]);
    assert_eq!(marked(&unit(&dir, 19, body)), ["default:sub"]);
}

#[test]
fn a_real_difference_marks_the_record() {
    let dir = scratch("spelling-real");
    for (what, body) in REAL.iter().chain(REAL_WITH_THE_SAME_NAMES) {
        let r = unit(&dir, 22, body);
        assert!(one(&r, "alias:bs", what).2, "{what}: {r:?}");
    }
}

/// WP-5709: at compat 19 a parse with keys only runs an alias substitution
/// once per canonical argument list, so nothing compares the second use and
/// the record of a key whose uses really differ is unmarked. THIS ANSWER IS
/// WRONG: the record holds whichever use came first, as the two orders below
/// show, and only the verifier or the dump (which run the substitution
/// again) mark it. WP-5709 changes it: both must then be marked, as at 22.
#[test]
fn wp5709_compat19_real_difference_is_unmarked_with_keys_only() {
    let dir = scratch("spelling-wp5709");
    let f = "template <class A, class B, class D> bs<first<A, B>> f(A &&, B &&, D &&);\n";
    let g = "template <class A, class B, class D> bs<first<A, D>> g(A &&, B &&, D &&);\n";
    for (body, holds) in [(format!("{f}{g}"), "first<A, B>"), (format!("{g}{f}"), "first<A, D>")] {
        for (compat, mark) in [(22, true), (19, false)] {
            let r = unit(&dir, compat, &body);
            let alias = one(&r, "alias:bs", "wp5709");
            assert_eq!((alias.1.as_str(), alias.2), (holds, mark), "{compat}: {r:?}");
        }
    }
}

/// `<algorithm>` of the host's libstdc++: three keys that range algorithms
/// and constrained classes share under different parameter names. A host
/// without one of the templates has nothing to check for it.
#[test]
fn algorithm_keys_are_not_marked_for_parameter_names() {
    let dir = scratch("spelling-algorithm");
    let file = dir.join("a.cpp");
    std::fs::write(&file, "#include <algorithm>\n").unwrap();
    for std in ["-std=c++20", "-std=c++23"] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let r = parse(&[std, compat, "-fsyntax-only", file.to_str().unwrap()]);
            for key in [
                "alias:std::ranges::borrowed_subrange_t",
                "default:std::__inv_unwrap",
                "default:std::ranges::subrange",
            ] {
                let bad: Vec<_> = r.iter().filter(|r| r.0 == key && r.2).collect();
                assert!(bad.is_empty(), "{std} {compat}: {bad:?}");
            }
        }
    }
}

struct Out {
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let bin: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(bin).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}: {}\n{stderr}", o.status);
    Out { stdout: String::from_utf8_lossy(&o.stdout).into_owned(), stderr }
}

/// A default argument key that a header or a module shares with its user.
const SHARED: &str = "\
template <class T> struct Id { using type = T; };
template <class T, class U = Id<T *>> using bs = Id<void (*)(T, U)>;
template <class T, class U> using first = T;
";
/// The prefix's use, the user's use, and whether they really differ.
const SHARED_USES: &[(&str, &str, bool)] = &[
    ("template <class A> using f1 = bs<A>;", "template <class R> using f2 = bs<R>;", false),
    (
        "template <class A, class B, class D> using f1 = bs<first<A, B>>;",
        "template <class A, class B, class D> using f2 = bs<first<A, D>>;",
        true,
    ),
];

/// The record of a restored PCH against a later run of the unit that uses
/// it, and two runs inside the PCH: the answers of one textual unit.
#[test]
fn a_record_of_a_pch_is_compared_by_position() {
    let dir = scratch("spelling-pch");
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for &(a, b, real) in SHARED_USES {
            std::fs::write(dir.join("one.h"), format!("{SHARED}{a}\n")).unwrap();
            std::fs::write(dir.join("both.h"), format!("{SHARED}{a}\n{b}\n")).unwrap();
            std::fs::write(dir.join("use.cpp"), format!("{b}\n")).unwrap();
            for (header, user) in [("one.h", "use.cpp"), ("both.h", "empty.cpp")] {
                let base = ["-std=c++20", TARGET, compat];
                let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", header, "-o", "p.pch"];
                kiln(&dir, &[&base[..], &mk].concat());
                let read = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v"];
                let read = [&base[..], &read, &["-include-pch", "p.pch", user]].concat();
                let o = kiln(&dir, &read);
                assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
                let l: Vec<_> = o
                    .stdout
                    .lines()
                    .filter(|l| l.contains("key=default:bs@") && l.contains(" arg[0]="))
                    .collect();
                assert_eq!(l.len(), 1, "{compat} {header} {b}:\n{}", o.stdout);
                assert_eq!(
                    l[0].contains(" order-dependent "),
                    real,
                    "{compat} {header} {b}: {l:?}"
                );
            }
        }
    }
}

/// The record of a module's declaration image against a later run of the
/// importer, and two runs inside the image.
#[test]
fn a_record_of_a_module_image_is_compared_by_position() {
    let dir = scratch("spelling-image");
    let image = "-fkiln-bmi-image";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for &(a, b, real) in SHARED_USES {
            let both = format!("{a}\n{b}");
            for (unit, user) in [(a, b), (both.as_str(), "")] {
                let m = format!("export module m;\nexport {{\n{SHARED}{unit}\n}}\n");
                std::fs::write(dir.join("m.cppm"), m).unwrap();
                std::fs::write(dir.join("u.cpp"), format!("import m;\n{user}\n")).unwrap();
                let base = ["-std=c++20", TARGET, compat, image];
                let mk = ["-fkiln-written-ref-keys", "--precompile", "m.cppm", "-o", "m.pcm"];
                kiln(&dir, &[&base[..], &mk].concat());
                let v = ["-v", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"];
                let v = kiln(&dir, &[&base[..], &["-fkiln-written-ref-keys"], &v].concat());
                assert!(
                    v.stderr.contains("imported 'm' from its declaration image"),
                    "{}",
                    v.stderr
                );
                let pcm = format!("-fmodule-file=m={}", dir.join("m.pcm").display());
                let user_file = dir.join("u.cpp");
                let args = ["-fsyntax-only", pcm.as_str(), user_file.to_str().unwrap()];
                let r = parse(&[&base[..], &args].concat());
                let what = format!("{compat} {unit} | {user}");
                assert_eq!(one(&r, "default:bs", &what).2, real, "{what}: {r:?}");
            }
        }
    }
}

const MEMBERS: &str = "\
template <int N> struct c { };
template <class T> struct d { };
template <class T, class V = d<T>> struct w { };
template <class T> using pw = w<T>;
";
/// Parameters of member templates, which are written once and have one
/// position in the class template and another in its specializations and
/// deduction guides: the
/// declarations, a first and a later run of one `pw` key, and whether they
/// spell it with different parameters (then with the same name).
const MEMBER_USES: &[(&str, &str, &str, bool)] = &[
    // The default argument was instantiated with `S<int>`, the body is
    // instantiated from the pattern: one parameter `U` at two depths.
    (
        "template <class T> struct S {
           template <class... U, class X = pw<c<sizeof...(U)>>> void m(U...) { pw<c<sizeof...(U)>> x; }
         };",
        "using t1 = decltype(S<int>().m(1, 2));",
        "inline void h(S<int> s) { s.m(1, 2); }",
        false,
    ),
    (
        "template <class T> struct S {
           template <T... N, class X = pw<c<sizeof...(N)>>> void m() { pw<c<sizeof...(N)>> x; }
         };",
        "using t1 = decltype(S<int>().m<1, 2>());",
        "inline void h(S<int> s) { s.m<1, 2>(); }",
        false,
    ),
    // A constructor's parameter and the implicit deduction guide's copy.
    (
        "template <class T> struct G {
           template <class U, class... V, class X = pw<c<sizeof...(V)>>> G(T, U, V...);
         };",
        "using t1 = decltype(G(1, 2, 3, 4));",
        "inline G<long> g(1L, 2, 3, 4);",
        false,
    ),
    // Two constructors, as in libc++'s `tuple`.
    (
        "template <class... T> struct tup {
           template <class... U, class = pw<c<sizeof...(U) == sizeof...(T)>>> tup(U &&...);
           template <class L, class... U, class = pw<c<sizeof...(U) == sizeof...(T)>>>
           tup(char *, const L &, U &&...);
         };",
        "inline tup<int> a;",
        "inline tup<int> b((char *)0, 2);",
        true,
    ),
    // One token of a macro, two expansions.
    (
        "#define ONE(NAME, ...) \\
           template <__VA_ARGS__ class... U, class X = pw<c<sizeof...(U)>>> void NAME(U...) { }
         struct R { ONE(p) ONE(q, class L,) };",
        "using t1 = decltype(R().p(1, 2));",
        "using t2 = decltype(R().q<char>(1, 2));",
        true,
    ),
];

/// The same with function and alias templates, which a declaration image
/// carries.
const FREE_USES: &[(&str, &str, &str, bool)] = &[
    (
        "template <class... U, class X = pw<c<sizeof...(U)>>> X p(U...);
         template <class L, class... U, class X = pw<c<sizeof...(U)>>> X q(L, U...);",
        "using t1 = decltype(p(1, 2));",
        "using t2 = decltype(q(1, 2, 3));",
        true,
    ),
    (
        "#define ONE(NAME, ...) \\
           template <__VA_ARGS__ class... U, class X = pw<c<sizeof...(U)>>> X NAME(U...);
         ONE(p) ONE(q, class L,)",
        "using t1 = decltype(p(1, 2));",
        "using t2 = decltype(q<char>(1, 2));",
        true,
    ),
    // One macro argument, and one inner macro, used twice in one expansion.
    (
        "#define TWO(D) \\
           template <D, class X = pw<c<sizeof...(U)>>> X p(U...); \\
           template <class L, D, class X = pw<c<sizeof...(U)>>> X q(L, U...);
         TWO(class... U)",
        "using t1 = decltype(p(1, 2));",
        "using t2 = decltype(q(1, 2, 3));",
        true,
    ),
    (
        "#define PK class... U
         #define TWO() \\
           template <PK, class X = pw<c<sizeof...(U)>>> X p(U...); \\
           template <class L, PK, class X = pw<c<sizeof...(U)>>> X q(L, U...);
         TWO()",
        "using t1 = decltype(p(1, 2));",
        "using t2 = decltype(q(1, 2, 3));",
        true,
    ),
    // Two alias templates.
    (
        "template <class... U> using n1 = pw<c<sizeof...(U)>>;
         template <class L, class... U> using n2 = pw<c<sizeof...(U)>>;",
        "using t1 = n1<int, int>;",
        "using t2 = n2<char, int, int>;",
        true,
    ),
    (
        "template <class... U, class X = pw<c<sizeof...(U)>>> X p(U...);
         template <class... R, class X = pw<c<sizeof...(R)>>> X q(R...);",
        "using t1 = decltype(p(1, 2));",
        "using t2 = decltype(q(1, 2));",
        false,
    ),
];

fn check_member_uses(what: &str, compat: &str, r: &[(String, String, bool)], real: bool) {
    assert!(r.iter().any(|r| r.0 == "alias:pw"), "{what} at {compat}: {r:?}");
    // At compat 19 nothing compares the second use of an alias key (WP-5709).
    let real = real && compat.ends_with("22");
    let alias = r.iter().any(|r| r.0 == "alias:pw" && r.2);
    assert_eq!(alias, real, "{what} at {compat}: {r:?}");
}

#[test]
fn a_member_templates_parameter_is_one_parameter_at_two_positions() {
    let dir = scratch("spelling-members");
    let file = dir.join("t.cpp");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for &(decls, a, b, real) in MEMBER_USES.iter().chain(FREE_USES) {
            for (a, b) in [(a, b), (b, a)] {
                std::fs::write(&file, format!("{MEMBERS}{decls}\n{a}\n{b}\n")).unwrap();
                let r =
                    parse(&["-std=c++20", TARGET, compat, "-fsyntax-only", file.to_str().unwrap()]);
                check_member_uses(a, compat, &r, real);
            }
        }
    }
}

/// One header included twice: one text, two parameters.
#[test]
fn a_header_included_twice_writes_two_parameters() {
    let dir = scratch("spelling-twice");
    let h = "template <EXTRA class... U, class X = pw<c<sizeof...(U)>>> void m(U...);\n";
    std::fs::write(dir.join("h.inc"), h).unwrap();
    let file = dir.join("t.cpp");
    for (extra, m, real) in [("", "m", false), ("class L,", "m<char>", true)] {
        let text = format!(
            "{MEMBERS}#define EXTRA\nnamespace a {{\n#include \"h.inc\"\n}}\n#undef EXTRA\n\
             #define EXTRA {extra}\nnamespace b {{\n#include \"h.inc\"\n}}\n\
             using t1 = decltype(a::m(1, 2));\nusing t2 = decltype(b::{m}(1, 2));\n"
        );
        std::fs::write(&file, text).unwrap();
        let compat = "-fclang-compat=22";
        let r = parse(&["-std=c++20", TARGET, compat, "-fsyntax-only", file.to_str().unwrap()]);
        check_member_uses(extra, compat, &r, real);
    }
}

/// The same with the first run, or both, restored from a PCH.
#[test]
fn a_member_templates_parameter_survives_a_pch() {
    let dir = scratch("spelling-members-pch");
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    for &(decls, a, b, real) in MEMBER_USES.iter().chain(FREE_USES) {
        std::fs::write(dir.join("one.h"), format!("{MEMBERS}{decls}\n{a}\n")).unwrap();
        std::fs::write(dir.join("both.h"), format!("{MEMBERS}{decls}\n{a}\n{b}\n")).unwrap();
        std::fs::write(dir.join("use.cpp"), format!("{b}\n")).unwrap();
        for (header, user) in [("one.h", "use.cpp"), ("both.h", "empty.cpp")] {
            let base = ["-std=c++20", TARGET, "-fclang-compat=22"];
            let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", header, "-o", "p.pch"];
            kiln(&dir, &[&base[..], &mk].concat());
            let read = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v"];
            let o = kiln(&dir, &[&base[..], &read, &["-include-pch", "p.pch", user]].concat());
            assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
            let l: Vec<_> = o.stdout.lines().filter(|l| l.contains("key=alias:pw@")).collect();
            assert!(!l.is_empty(), "{header} {b}:\n{}", o.stdout);
            let mark = l.iter().any(|l| l.contains(" order-dependent "));
            assert_eq!(mark, real, "{header} {b}: {l:#?}");
        }
    }
}

/// The same with the first run, or both, in a module. A class template with
/// such a member gets no declaration image and is replayed; the function
/// templates are read from the image.
#[test]
fn a_member_templates_parameter_survives_a_module() {
    let dir = scratch("spelling-members-module");
    let base = ["-std=c++20", TARGET, "-fclang-compat=22", "-fkiln-bmi-image"];
    let cases = MEMBER_USES.iter().map(|c| (c, false)).chain(FREE_USES.iter().map(|c| (c, true)));
    for (&(decls, a, b, real), image) in cases {
        for (unit, user) in [(a.to_owned(), b), (format!("{a}\n{b}"), "")] {
            let m = format!("export module m;\nexport {{\n{MEMBERS}{decls}\n{unit}\n}}\n");
            std::fs::write(dir.join("m.cppm"), m).unwrap();
            std::fs::write(dir.join("u.cpp"), format!("import m;\n{user}\n")).unwrap();
            let mk = ["-fkiln-written-ref-keys", "--precompile", "m.cppm", "-o", "m.pcm"];
            kiln(&dir, &[&base[..], &mk].concat());
            let v = ["-fkiln-written-ref-keys", "-v", "-fsyntax-only", "-fmodule-file=m=m.pcm"];
            let v = kiln(&dir, &[&base[..], &v, &["u.cpp"]].concat());
            let note = "imported 'm' from its declaration image";
            assert!(v.stderr.contains(note) || !image, "{decls}: {}", v.stderr);
            let pcm = format!("-fmodule-file=m={}", dir.join("m.pcm").display());
            let user_file = dir.join("u.cpp");
            let args = ["-fsyntax-only", pcm.as_str(), user_file.to_str().unwrap()];
            let r = parse(&[&base[..], &args].concat());
            check_member_uses(&format!("{decls} {unit} | {user}"), "22", &r, real);
        }
    }
}

/// An image from before the comparison by identity (versions 225 and 231)
/// can lack the flag: it is refused and the module is replayed, which sets
/// it.
#[test]
fn an_image_that_can_lack_the_flag_is_replayed() {
    use kiln_pp::bmi;
    let dir = scratch("spelling-old-image");
    let (decls, first, second, real) = FREE_USES[0];
    assert!(real);
    let m = format!("export module m;\nexport {{\n{MEMBERS}{decls}\n{first}\n{second}\n}}\n");
    std::fs::write(dir.join("m.cppm"), m).unwrap();
    std::fs::write(dir.join("u.cpp"), "import m;\n").unwrap();
    let base =
        ["-std=c++20", TARGET, "-fclang-compat=22", "-fkiln-bmi-image", "-fkiln-written-ref-keys"];
    kiln(&dir, &[&base[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
    let mut capsule = bmi::read_file(&dir.join("m.pcm")).unwrap();
    for old in [225u32, 231] {
        let image = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&old.to_le_bytes());
        std::fs::write(dir.join(format!("old{old}.pcm")), bmi::write(&capsule)).unwrap();
    }
    for (pcm, note) in [
        ("m.pcm", "imported 'm' from its declaration image"),
        ("old225.pcm", "replayed 'm': its declaration image version is 225, expected "),
        ("old231.pcm", "replayed 'm': its declaration image version is 231, expected "),
    ] {
        let import = format!("-fmodule-file=m={pcm}");
        let flags = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v", &import, "u.cpp"];
        let o = kiln(&dir, &[&base[..], &flags].concat());
        assert!(o.stderr.contains(note), "{pcm}: {}", o.stderr);
        let marked = |l: &str| l.contains("key=alias:pw@") && l.contains(" order-dependent ");
        assert!(o.stdout.lines().any(marked), "{pcm}:\n{}", o.stdout);
    }
}
